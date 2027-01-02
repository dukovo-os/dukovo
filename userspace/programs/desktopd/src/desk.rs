// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one model behind the panels: what the window server tells, the apps,
//! the person's settings and the machine's state, and what is done with
//! them. A panel reads it to draw itself and sends it what was pressed.

use std::collections::{BTreeMap, HashMap};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Instant;
use std::{io, iter, mem, thread};

use desktop_keys::Table;
use dukui::prelude::*;
use dukui::shell::{
    self, EVERY_DESKTOP, How, Picture, ScreenId, ShellDesktops, ShellEvent, ShellKey, ShellKeyKind,
    ShellList, ShellLook, ShellRequest, ShellSession, state,
};
use dukui::{Attributes, Declare, ModelCommands, Sender};
use file_kit::list::Item;
use file_kit::work::{Docd, Jobs};
use file_work::apps::{Which, With};
use launchers::{Launcher, System, id_in};
use settings_file::Change;
use settings_file::desktop::{BarScreens, BarWindows, Desktop, Edge};
use settings_file::windows::{self, Windows};
use sysapi::memory::MemoryFile;
use sysapi::poll::{PollFd, poll};
use sysapi::time::monotonic_ns;
use uninstall::{Removal, bundle_of};

use window_protocols::shell::Progress;

use crate::apps::{self, Apps, Follow};
use crate::copies::Copies;
use crate::desktop_files::{DesktopFiles, DesktopFilesCommand};
use crate::desktop_icons::Id;
use crate::desktop_icons::edit::Change as IconChange;
use crate::desktop_icons::light::Light;
use crate::desktops::Names;
use crate::files::by_itself::ByItself;
use crate::files::recent::FileAct;
use crate::files::{self, ATLAS, Folders, Lists, Opens};
use crate::first_time::{self, Notice};
use crate::icons::{Icons, Made};
use crate::log;
use crate::machine::{AUDIO, Machine, POLL_EVERY};
use crate::menus::{Action, MenuName, RowAct, Rules, TERMINAL};
use crate::person::{Person, Places};
use crate::pictures::{Own, Pictures, Portrait};
use crate::preferences::{Pins, Preferences, set_dark};
use crate::previews::{Previews, Strip};
use crate::run::Runs;
use crate::search::{self, Index, Results};
use crate::session::{self, Ask};
use crate::settings_pages::{self, Page, page_and_row};
use crate::startup::{APPS_MOST, EVERY, RETURNS_WITHIN, Startup};
use crate::steady::Steady;
use crate::super_menu::UsedFile;
use crate::taskbar::ink::Ink;
use crate::taskbar::measure::{Free, Measures};
use crate::taskbar::{self, Button, Deed, History, Press};
use crate::text::{Language, english};
use crate::usage::Usage;
use crate::views::View;
use crate::wallpaper::behind::{Behind, Strips};
use crate::wallpaper::slides::Slides;
use crate::wallpaper::{self, Painter, Shown};

mod copies;
mod desktop_icons;
mod own;
mod papers;
mod phones;
mod previews;
mod slides;
mod startup;
mod views;
mod work;

pub use copies::CopiesCommand;
pub use desktop_icons::{DesktopCommand, DesktopItem};
pub use own::{Gone, OwnCommand};
use phones::AllPhones;
pub use phones::PhonesCommand;
pub use previews::PreviewCommand;
pub use slides::SlidesCommand;
pub use startup::StartupCommand;
pub use views::{SpreadInput, SwitcherInput, ViewCommand};
use work::Work;
pub use work::WorkCommand;

/// How often a button fills a little more while its app starts.
const FILLS_EVERY: Duration = Duration::from_millis(100);

/// How long the moving part of a busy button takes to cross it.
const BUSY_ROUND: Duration = Duration::from_secs(2);

/// How long after the window server closed the Super menu a press may come
/// that closed it, which is one press for the person.
const ONE_PRESS: Duration = Duration::from_millis(100);

/// How long a new picture behind the windows takes to come.
const FADE: Duration = Duration::from_millis(400);

/// How long the picture of a desktop's own takes to come as that desktop
/// first shows: as long as the desktops slide.
const SLIDE: Duration = Duration::from_millis(200);

/// How light the picture behind the windows is where something lies on it.
#[derive(Clone, Debug)]
struct Brightness {
    /// Along each edge, where a taskbar can be.
    strips: Strips,
    /// All over, for the names of the icons on the desktop.
    light: Light,
}

/// A picture for a screen, made.
#[derive(Clone, Debug)]
pub struct Hung {
    screen: ScreenId,
    /// The desktop it is for, or every one.
    desktop: u32,
    /// Whether it comes without a fade.
    still: bool,
    shown: Shown,
    scheme: Scheme,
    picture: Result<Picture, String>,
    brightness: Brightness,
    failed: bool,
}

impl PartialEq for Hung {
    fn eq(&self, other: &Hung) -> bool {
        // What is made of the same is the same.
        (self.screen, self.desktop, self.scheme) == (other.screen, other.desktop, other.scheme)
            && self.shown == other.shown
    }
}

/// The pictures of a screen: the scheme they are made for, and what goes on
/// every desktop and then on those with their own.
type Papers = (Scheme, Vec<(u32, Shown)>);

/// What the person is to be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// Something that they asked for was not done, and why.
    Refused(Text),
    /// What there is to know the first time.
    First(Notice),
    /// A launcher of theirs was removed, which can be undone for a moment.
    Removed(Box<Gone>),
    /// The session ended without a sign-out, or its window server did: whether
    /// these apps, which were open and have no window, are to be opened again.
    OpenAgain(Vec<String>),
}

/// The Super menu, while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open {
    /// Its window.
    pub window: WindowId,
    /// The screen it is on.
    pub screen: ScreenId,
    /// Which opening of it this is, from 1.
    pub number: u64,
}

/// What reaches the desk.
#[derive(Clone, Debug, PartialEq)]
pub enum DeskCommand {
    /// The desk begins to follow what is around it.
    Begin,
    /// The window server told something.
    Told(ShellEvent),
    /// bundled has had its time to list the apps.
    ListLate,
    /// bundled told the list of the apps, or why it does not.
    Apps(Result<Vec<Launcher>, String>),
    /// The pages of Settings were read, or were not, and why.
    Pages(Result<Vec<Page>, String>),
    /// Icons were drawn.
    Icons(Made),
    /// The person's own picture was read, or was not, and why.
    Portrait(Result<Portrait, String>),
    /// The settings' files are to be looked at.
    Settings,
    /// The folders of Atlas's list were read.
    Folders(Folders),
    /// Something of the work on files, or of the room for it.
    Work(WorkCommand),
    /// Something of the phones and cameras that are plugged in.
    Phones(PhonesCommand),
    /// A test has the files looked at as when their change was quiet.
    #[cfg(test)]
    SettingsOnceQuiet,
    /// Pictures for the screens were made.
    Wallpaper(Vec<Hung>),
    /// Something of the slide show.
    Slides(SlidesCommand),
    /// The machine's state is to be read.
    Look,
    /// The machine's state was read.
    Machine(Machine),
    /// The apps that start are looked at.
    Starting,
    /// What the person did is to be kept.
    Keep,
    /// It was, or was not, and why.
    Kept(Result<(), String>),
    /// A change of the settings was written, or was not, and why.
    Wrote(Result<Option<Change>, String>),
    /// A button of the taskbar was pressed.
    Press {
        /// Whose it is.
        key: taskbar::Key,
        /// How.
        how: Press,
        /// The screen of its taskbar.
        screen: ScreenId,
    },
    /// An app was dropped at a place of a taskbar.
    Drop {
        /// Whose button it is, or would be.
        key: taskbar::Key,
        /// Where it was dragged from.
        from: taskbar::From,
        /// The place, counted over the whole row.
        place: usize,
        /// The screen of its taskbar.
        screen: ScreenId,
    },
    /// Start an app from the search, which `typed` found, or from a list.
    Open {
        /// The launcher's ID.
        app: String,
        /// The task's ID.
        task: Option<String>,
        /// The folder to start it in, which only a program of the system's
        /// takes.
        folder: Option<PathBuf>,
        /// As whom.
        how: How,
        /// What was typed.
        typed: String,
    },
    /// Show a window.
    Show(u64),
    /// Call the desktop with this number of a screen by this name, or by
    /// its number alone for none.
    NameDesktop(ScreenId, u32, String),
    /// Do what a line of a menu asks. What opens a panel is the panels' own
    /// to do.
    Do(Action),
    /// Have Atlas open this for something that was plugged in, behind what
    /// the person works in.
    OpenByItself(Opens),
    /// Draw this app's icon large.
    Enlarge(String),
    /// The pins of a list are to be these.
    Pins(Pins, Vec<String>),
    /// A place of the Super menu goes where another is, the first of the
    /// two.
    Places(String, String),
    /// A line of a menu is taken out of it, or is put back.
    Hide {
        /// The menu.
        menu: MenuName,
        /// The line's word in `menus.hidden`.
        line: String,
        /// Whether it is taken out.
        hidden: bool,
    },
    /// Every line of this menu shows again.
    PutBack(MenuName),
    /// The dialog opened that removes the app with this bundle's ID: what
    /// came of one before is not its.
    AsksToRemove(String),
    /// Something of the Run box, or of the person's own launchers.
    Own(OwnCommand),
    /// Something of what was copied.
    Copies(CopiesCommand),
    /// Something of the starts at a sign-in.
    Startup(StartupCommand),
    /// Remove an app, whose windows have closed.
    Remove {
        /// Its bundle's ID, or its launcher's if another app added it.
        id: String,
        /// What goes, and how.
        how: Removal,
    },
    /// The app with this bundle's ID was removed, or was not, and why.
    Removed(String, Result<(), Text>),
    /// What was asked of another program was done, or was not, and why.
    Done(Result<(), Text>),
    /// Make the volume of this name safe to pull out.
    Eject(String),
    /// The person has read what was said.
    Read,
    /// It was kept that the first notice showed, or was not, and why.
    Marked(Result<(), String>),
    /// Turn the dark theme on, or off when it is on.
    DarkTheme,
    /// The Super menu opened.
    Opened(Open),
    /// The opening of it with this number closed. Another can be open by
    /// then.
    Closed(u64),
    /// Something was done in what lies over everything.
    View(ViewCommand),
    /// Something was done with a button's previews or the strip.
    Preview(PreviewCommand),
    /// Something was done with the icons on the desktop.
    Desktop(DesktopCommand),
}

impl DeskCommand {
    /// Runs the task `task` of the system's launcher for updates, as the
    /// administrator that the person is.
    #[must_use]
    pub fn update(task: &str) -> DeskCommand {
        DeskCommand::Open {
            app: "updates".to_owned(),
            task: Some(task.to_owned()),
            folder: None,
            how: How::Administrator,
            typed: String::new(),
        }
    }
}

impl Commands for DeskCommand {
    fn id(&self) -> &'static str {
        match self {
            DeskCommand::Begin => "desk.begin",
            DeskCommand::Told(_) => "desk.told",
            DeskCommand::Apps(_) => "desk.apps",
            DeskCommand::ListLate => "desk.list-late",
            DeskCommand::Pages(_) => "desk.pages",
            DeskCommand::Icons(_) => "desk.icons",
            DeskCommand::Portrait(_) => "desk.portrait",
            DeskCommand::Settings => "desk.settings",
            DeskCommand::Folders(_) => "desk.folders",
            DeskCommand::Work(_) => "desk.work",
            DeskCommand::Phones(_) => "desk.phones",
            #[cfg(test)]
            DeskCommand::SettingsOnceQuiet => "desk.settings-once-quiet",
            DeskCommand::Wallpaper(_) => "desk.wallpaper",
            DeskCommand::Slides(_) => "desk.slides",
            DeskCommand::Look => "desk.look",
            DeskCommand::Machine(_) => "desk.machine",
            DeskCommand::Starting => "desk.starting",
            DeskCommand::Keep => "desk.keep",
            DeskCommand::Kept(_) => "desk.kept",
            DeskCommand::Wrote(_) => "desk.wrote",
            DeskCommand::Press { .. } => "desk.press",
            DeskCommand::Drop { .. } => "desk.drop",
            DeskCommand::Open { .. } => "desk.open",
            DeskCommand::Show(_) => "desk.show",
            DeskCommand::NameDesktop(..) => "desk.name-desktop",
            DeskCommand::Do(_) => "desk.do",
            DeskCommand::OpenByItself(_) => "desk.open-by-itself",
            DeskCommand::Enlarge(_) => "desk.enlarge",
            DeskCommand::Pins(..) => "desk.pins",
            DeskCommand::Places(..) => "desk.places",
            DeskCommand::Hide { .. } => "desk.hide",
            DeskCommand::PutBack(_) => "desk.put-back",
            DeskCommand::AsksToRemove(_) => "desk.asks-to-remove",
            DeskCommand::Own(_) => "desk.own",
            DeskCommand::Copies(_) => "desk.copies",
            DeskCommand::Startup(_) => "desk.startup",
            DeskCommand::Remove { .. } => "desk.remove",
            DeskCommand::Removed(..) => "desk.removed",
            DeskCommand::Done(_) => "desk.done",
            DeskCommand::Eject(_) => "desk.eject",
            DeskCommand::Read => "desk.read",
            DeskCommand::Marked(_) => "desk.marked",
            DeskCommand::DarkTheme => "desk.dark-theme",
            DeskCommand::Opened(_) => "desk.opened",
            DeskCommand::Closed(_) => "desk.closed",
            DeskCommand::View(_) => "desk.view",
            DeskCommand::Preview(_) => "desk.preview",
            DeskCommand::Desktop(_) => "desk.desktop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for DeskCommand {
    type Model = Desk;
}

/// The two clocks of the desk. The models count on the steady one; a timer
/// is set on the wall one, by how the two stood at the last command.
#[derive(Clone, Copy, Debug)]
struct Clock {
    steady: Steady,
    began: Instant,
    /// What the wall clock showed at the last command.
    wall: DateTime,
}

impl Clock {
    /// The wall time at which the steady clock, `now` at the last command,
    /// reaches `at`.
    fn time_of(self, at: Instant, now: Instant) -> DateTime {
        self.wall.plus(at.saturating_duration_since(now))
    }
}

/// Whether the desk follows what changes outside the window server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Follows {
    /// bundled, the settings' files and the machine.
    TheSystem,
    /// Nothing, as in a test: the machine is always in this state.
    Nothing(Box<Machine>),
}

/// How long the sign-in waits for bundled's first list before it starts what
/// is known without it.
const LIST_WITHIN: Duration = Duration::from_secs(10);

/// What the panels show and act on.
#[derive(Debug)]
pub struct Desk {
    person: Person,
    places: Places,
    follows: Follows,
    /// Whether it does without the pictures of others.
    plain: bool,
    language: Language,
    clock: Clock,
    /// The follower of bundled's list, which ends with the desk.
    follow: Option<Follow>,
    /// Lets the thread that waits on the settings' files wait again.
    settings_looked: Option<mpsc::Sender<Waited>>,
    preferences: Preferences,
    /// Those of Atlas's list on the taskbar.
    lists: Lists,
    work: Work,
    phones: AllPhones,
    /// bundled's list, once it came, and the launchers of the person's own
    /// with what was wrong in their files.
    bundles: Option<Vec<Launcher>>,
    /// The system's launchers, read as the desktop starts: they are part of
    /// the system's image, which does not change under a session, and every
    /// joining of the apps would else wait for the disk.
    system: Vec<System>,
    own: Vec<launchers::own::Own>,
    own_wrong: Vec<String>,
    /// Whether they were read since the desktop started.
    own_listed: bool,
    runs: Runs,
    copies: Copies,
    startup: Startup,
    /// Whether bundled answered, with its list or without.
    apps_listed: bool,
    /// Whether the sign-in waits for that list no more.
    list_late: bool,
    /// The window server's settings, and the desktop's keys by them.
    windows: Windows,
    keys: Table,
    apps: Apps,
    index: Index,
    /// The pages of Settings, once read.
    pages: Vec<Page>,
    usage: Usage,
    icons: Icons,
    pictures: Pictures,
    portrait: Option<Portrait>,
    look: ShellLook,
    screens: Vec<shell::Screen>,
    session: ShellSession,
    list: Arc<ShellList>,
    by_itself: ByItself,
    history: History,
    /// Raised with whatever may change what shows under the windows.
    ground: u64,
    now: Instant,
    machine: Machine,
    /// The apps asked for, by the request's number.
    launches: HashMap<u32, String>,
    launched: u32,
    painter: Arc<Mutex<Painter>>,
    /// What each screen has or is being given.
    hung: HashMap<ScreenId, Papers>,
    /// The desktops of each screen whose own pictures the window server has
    /// ([`papers::kept`]).
    papered: HashMap<ScreenId, Vec<u32>>,
    /// How light that is, by desktop.
    brightness: HashMap<ScreenId, BTreeMap<u32, Brightness>>,
    slides: Slides,
    said: Option<Said>,
    /// The apps of the question what to open again, while another notice
    /// stands in its place.
    unanswered: Option<Vec<String>>,
    /// The bundles that the person removed and that are not there again.
    removed: Vec<String>,
    /// Whether a system update waits for a restart that the person may ask
    /// for.
    update_waits: bool,
    /// What came of removing a bundle or an added launcher, for the dialog that asked for it. The
    /// desk removes it, as the dialog goes when its screen does.
    removals: HashMap<String, Result<(), Text>>,
    /// The Super menu, or when it closed last.
    super_menu: Result<Open, Option<Instant>>,
    /// How often it opened.
    openings: u64,
    /// What the desktops are called.
    names: Names,
    /// What lies over everything.
    view: Option<View>,
    /// How many views opened.
    views: u64,
    /// How many steps on the choice of Alt+Tab is, while the window server
    /// says that it is held.
    held: Option<i32>,
    previews: Previews,
    strip: Strip,
    /// How often Escape left previews.
    escapes: u64,
    /// The button that Escape went back to last.
    escaped: Option<(ScreenId, taskbar::Which)>,
}

/// What the thread that waits on the settings' files waits for.
#[derive(Debug)]
struct Waited {
    file: OwnedFd,
    due: Option<u64>,
}

fn log_all(words: impl IntoIterator<Item = String>) {
    words.into_iter().for_each(|words| log::say(&words));
}

/// Where the moving part of a busy button is `since` the desk began, or
/// where it stands while nothing is to move.
fn busy_at(since: Duration, still: bool) -> f32 {
    if still {
        return 0.5;
    }
    let into = since.as_millis() % BUSY_ROUND.as_millis();
    into as f32 / BUSY_ROUND.as_millis() as f32
}

/// `now` in seconds since 1970.
fn seconds(now: DateTime) -> u64 {
    now.since(from_seconds(0)).as_secs()
}

/// The time `seconds` after 1970 began.
pub(crate) fn from_seconds(seconds: u64) -> DateTime {
    let epoch: DateTime = "1970-01-01T00:00:00Z".parse().expect("the epoch is a time");
    epoch.plus(Duration::from_secs(seconds))
}

impl Desk {
    /// The desk of `person`, whose things are at `places`.
    #[must_use]
    pub fn new(person: Person, places: Places, follows: Follows) -> Desk {
        let personal = places.home.join(settings_file::desktop::PERSONAL);
        let work = Work::new(match &places.docd {
            Some(socket) => Docd::new(socket),
            None => Docd::of(person.uid),
        });
        let phones = AllPhones::new(person.uid);
        let own = places.home.join(windows::PERSONAL);
        let [favorites, recent] = files::kept_in(&places.home);
        let beside = [Path::new(AUDIO), &places.windows, &own, &favorites, &recent];
        let (mut preferences, wrong) = Preferences::new(places.settings.clone(), personal, &beside);
        let windows = Windows::read(&places.windows, Some(&own));
        log_all(wrong);
        let own = places.home.join(launchers::own::PERSONAL);
        preferences.watch_folder(&own);
        log_all(preferences.trouble());
        let (mut runs, wrong) = Runs::new(&places.home, &places.commands);
        log_all(wrong);
        let (system, wrong) = launchers::system(&places.launchers);
        log_all(wrong);
        runs.list(&system);
        let (usage, wrong) = Usage::load(places.home.join(crate::usage::PERSONAL));
        log_all(wrong);
        let (startup, wrong) =
            Startup::begin(&places.home, places.runtime.as_deref(), places.started);
        log_all(wrong);
        let cache = Some(places.home.join(wallpaper::CACHE));
        let painter = Painter::new(places.wallpapers.clone(), cache);
        let language = Language::new(&system::locale().to_string());
        let steady = Steady::default();
        let now = steady.now();
        let clock = Clock { steady, began: now, wall: system::now() };
        let said = first_time::due(&places.home).map(Said::First);
        let mut desk = Desk {
            index: Index::new(&Apps::default(), &language),
            person,
            places,
            follows,
            plain: false,
            language,
            clock,
            follow: None,
            settings_looked: None,
            preferences,
            lists: Lists::default(),
            work,
            phones,
            bundles: None,
            system,
            own: Vec::new(),
            own_wrong: Vec::new(),
            own_listed: false,
            runs,
            copies: Copies::default(),
            startup,
            apps_listed: false,
            list_late: false,
            keys: windows.key_table(),
            windows,
            apps: Apps::default(),
            pages: Vec::new(),
            usage,
            icons: Icons::default(),
            pictures: Pictures::default(),
            portrait: None,
            look: ShellLook { scheme: Scheme::Dark, text_size: 100 },
            screens: Vec::new(),
            session: ShellSession::default(),
            list: Arc::default(),
            by_itself: ByItself::default(),
            history: History::default(),
            ground: 0,
            now,
            machine: Machine::default(),
            launches: HashMap::new(),
            launched: 0,
            removed: Vec::new(),
            update_waits: false,
            removals: HashMap::new(),
            painter: Arc::new(Mutex::new(painter)),
            hung: HashMap::new(),
            papered: HashMap::new(),
            brightness: HashMap::new(),
            slides: Slides::default(),
            said,
            unanswered: None,
            super_menu: Err(None),
            openings: 0,
            names: Names::default(),
            view: None,
            views: 0,
            held: None,
            previews: Previews::default(),
            strip: Strip::default(),
            escapes: 0,
            escaped: None,
        };
        // The system's own apps are there before bundled answers.
        desk.join(&[]);
        desk
    }

    /// This desk without the pictures of others, the icons of bundles, the
    /// person's own picture and their wallpaper: one of them may have ended the
    /// desktop.
    #[must_use]
    pub fn plain(mut self) -> Desk {
        log::say(
            "the icons of bundles, the person's picture and the wallpaper are left out: the desktop ended twice",
        );
        self.icons = Icons::plain();
        self.plain = true;
        self
    }

    /// Every app there is, with those of `bundles`.
    fn join(&mut self, bundles: &[Launcher]) -> apps::Changes {
        let joined = Apps::join(bundles, &self.system, &self.own, &self.language);
        let changes = apps::changes(&self.apps, &joined);
        let opened_before = self.opens_settings();
        self.apps = joined;
        self.index.set_apps(&self.apps);
        if self.opens_settings() != opened_before {
            self.index_pages();
        }
        changes
    }

    /// Whether Settings is there.
    fn opens_settings(&self) -> bool {
        self.apps.get(crate::menus::SETTINGS).is_some()
    }

    /// Prepares the search of the pages of Settings and their rows, which are
    /// found only where Settings is there to open them.
    fn index_pages(&mut self) {
        let pages = if self.opens_settings() { &self.pages[..] } else { &[] };
        self.index.set_pages(pages);
    }

    /// Where the page or the row of Settings is that `id` opens: the group of
    /// a page, and the page of a row.
    #[must_use]
    pub fn place_in_settings(&self, id: &str) -> Option<&str> {
        let (id, row) = page_and_row(id);
        let page = self.pages.iter().find(|page| page.id == id)?;
        Some(if row.is_some() { &page.title } else { &page.group })
    }

    /// The connection to docd(8).
    #[must_use]
    pub fn docd(&self) -> &Docd {
        self.work.docd()
    }

    /// The work that docd does.
    #[must_use]
    pub fn jobs(&self) -> &Jobs {
        self.work.jobs()
    }

    /// What it follows.
    #[must_use]
    pub fn follows(&self) -> &Follows {
        &self.follows
    }

    /// The person.
    #[must_use]
    pub fn person(&self) -> &Person {
        &self.person
    }

    /// Where their things are.
    #[must_use]
    pub fn places(&self) -> &Places {
        &self.places
    }

    /// The apps.
    #[must_use]
    pub fn apps(&self) -> &Apps {
        &self.apps
    }

    /// Their icons.
    #[must_use]
    pub fn icons(&self) -> &Icons {
        &self.icons
    }

    /// The desktop's own picture `own`.
    #[must_use]
    pub fn picture(&self, own: Own) -> Option<&Image> {
        self.pictures.get(own)
    }

    /// The mark `own` of the notification area in `ink`.
    #[must_use]
    pub fn mark(&self, own: Own, ink: Ink) -> Option<&Image> {
        self.pictures.in_ink(own, ink)
    }

    /// The person's own picture, if they have one and it was read.
    #[must_use]
    pub fn portrait(&self) -> Option<&Image> {
        self.portrait.as_ref().map(|portrait| &portrait.0)
    }

    /// The scheme of what lies on the taskbar and on the panels' frames,
    /// which are dark in both of the others.
    #[must_use]
    pub fn on_frame(&self) -> Scheme {
        match self.look.scheme {
            Scheme::HighContrast => Scheme::HighContrast,
            _ => Scheme::Dark,
        }
    }

    /// Whether the light theme is on.
    #[must_use]
    pub fn light(&self) -> bool {
        self.look.scheme == Scheme::Light
    }

    /// Whether the dark theme is on.
    #[must_use]
    pub fn dark(&self) -> bool {
        self.look.scheme == Scheme::Dark
    }

    /// Whether high contrast is on, which the dark and the light theme end.
    #[must_use]
    pub fn high_contrast(&self) -> bool {
        self.look.scheme == Scheme::HighContrast
    }

    /// The screens.
    #[must_use]
    pub fn screens(&self) -> &[shell::Screen] {
        &self.screens
    }

    /// The name that the person gave the desktop with the number `number` of
    /// `screen`; empty for none.
    #[must_use]
    pub fn given_name(&self, screen: ScreenId, number: u32) -> &str {
        self.names.name(screen, number)
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &Desktop {
        self.preferences.desktop()
    }

    /// The desktop's keys as the person has them.
    #[must_use]
    pub fn keys(&self) -> &Table {
        &self.keys
    }

    /// The machine's state.
    #[must_use]
    pub fn machine(&self) -> &Machine {
        &self.machine
    }

    /// How the session is.
    #[must_use]
    pub fn session(&self) -> ShellSession {
        self.session
    }

    /// The windows.
    #[must_use]
    pub fn windows(&self) -> &[shell::ShellWindow] {
        &self.list.windows
    }

    /// What the person is to be told, such as why an app did not start.
    /// What greets them waits while a scene covers the screen.
    #[must_use]
    pub fn said(&self) -> Option<&Said> {
        let covered = matches!(self.view, Some(View::Spread(_) | View::Overview(_)));
        self.said.as_ref().filter(|said| !covered || matches!(said, Said::Refused(_)))
    }

    /// The link that the person is asked an app for.
    #[must_use]
    pub fn which(&self) -> Option<&Arc<Which>> {
        self.work.which()
    }

    /// What came of removing the bundle or the added launcher `id`, once it
    /// is known.
    #[must_use]
    pub fn removal(&self, id: &str) -> Option<&Result<(), Text>> {
        self.removals.get(id)
    }

    /// The Super menu, while it is open.
    #[must_use]
    pub fn open(&self) -> Option<Open> {
        self.super_menu.ok()
    }

    /// The number of the next opening of the Super menu.
    #[must_use]
    pub fn next_opening(&self) -> u64 {
        self.openings + 1
    }

    /// Whether a press of the Super button only closes the menu,
    /// which the window server had closed as the button went down.
    #[must_use]
    pub fn just_closed(&self) -> bool {
        let closed = self.super_menu.err().flatten();
        let now = self.clock.steady.now();
        closed.is_some_and(|at| now.saturating_duration_since(at) < ONE_PRESS)
    }

    /// Whether the power menu offers "Update and restart": a system update
    /// waits, and the person is an administrator.
    #[must_use]
    pub fn update_waits(&self) -> bool {
        self.update_waits
    }

    /// Reads whether a system update waits. Whether that is news.
    fn look_for_update(&mut self) -> bool {
        let waits =
            self.person.administrator && settings_file::updates::waits(&self.places.updates);
        mem::replace(&mut self.update_waits, waits) != waits
    }

    /// A number that is another one when what shows under the windows may
    /// be: the wallpaper, and the icons with their pictures and places. A
    /// panel that shows only that need not follow each window and each key.
    #[must_use]
    pub fn ground(&self) -> u64 {
        self.ground
    }

    /// The clock that spans are measured on.
    #[must_use]
    pub fn steady(&self) -> Steady {
        self.clock.steady
    }

    /// Has the desk, which has run no command yet, count on the clock of a
    /// test's app, which starts at zero.
    #[cfg(test)]
    pub(crate) fn count_on(&mut self, steady: Steady) {
        let now = steady.zero();
        self.clock = Clock { steady, began: now, ..self.clock };
        self.now = now;
    }

    /// The screen `id`, while it is there.
    #[must_use]
    pub fn screen(&self, id: ScreenId) -> Option<&shell::Screen> {
        self.screens.iter().find(|screen| screen.id == id)
    }

    /// The screen that the notification area is on: the one the person
    /// chose, or the largest.
    #[must_use]
    pub fn main_screen(&self) -> Option<ScreenId> {
        let chosen = self.settings().main_screen.as_deref();
        let area = |s: &shell::Screen| u64::from(s.size.width) * u64::from(s.size.height);
        let largest = || self.screens.iter().rev().max_by_key(|screen| area(screen));
        let named = self.screens.iter().find(|s| chosen == Some(s.name.as_str()));
        named.or_else(largest).map(|screen| screen.id)
    }

    /// What the menus of the taskbar's buttons have of files.
    #[must_use]
    pub fn lists(&self) -> &Lists {
        &self.lists
    }

    /// What the menus go by.
    #[must_use]
    pub fn rules(&self) -> Rules {
        let (administrator, uninstall) = (self.person.administrator, !self.person.guest);
        let (settings, update) = (self.opens_settings(), self.update_waits);
        Rules { administrator, uninstall, settings, update }
    }

    /// Whether `screen` has a taskbar, which the person can have on the main
    /// one alone.
    #[must_use]
    pub fn has_bar(&self, screen: ScreenId) -> bool {
        self.settings().taskbar.screens == BarScreens::All || self.main_screen() == Some(screen)
    }

    /// How much of `screen` its taskbar covers, from its edge, at the text
    /// size `text` as a factor.
    #[must_use]
    pub fn covered(&self, screen: ScreenId, text: f64) -> u32 {
        if self.has_bar(screen) { Measures::of(&self.settings().taskbar, text).thick() } else { 0 }
    }

    /// What there is of `screen` beside its taskbar, whether that hides or
    /// not.
    #[must_use]
    pub fn beside_bar(&self, screen: ScreenId, text: f64) -> Free {
        self.free(screen, self.covered(screen, text))
    }

    /// What the taskbar of `screen` leaves to the windows: all of it where
    /// it hides.
    #[must_use]
    pub fn work_area(&self, screen: ScreenId, text: f64) -> Free {
        let hides = self.settings().taskbar.hide;
        self.free(screen, if hides { 0 } else { self.covered(screen, text) })
    }

    /// What is left of `screen` without `thick` at the taskbar's edge.
    fn free(&self, screen: ScreenId, thick: u32) -> Free {
        let size = self.screen(screen).map_or((0, 0), |its| (its.size.width, its.size.height));
        Free::of(size, self.settings().taskbar.edge, thick)
    }

    /// The picture behind the windows of `screen`, as far as `deep` points
    /// from `edge`.
    #[must_use]
    pub fn behind(&self, screen: ScreenId, edge: Edge, deep: u32) -> Behind {
        let brightness = self.brightness(screen);
        brightness.map_or_else(Behind::default, |its| its.strips.under(edge, deep))
    }

    /// How light the picture is that shows behind the windows of `screen`.
    fn brightness(&self, screen: ScreenId) -> Option<&Brightness> {
        let its = self.brightness.get(&screen)?;
        let own = self.shown_desktop(screen).and_then(|desktop| its.get(&desktop));
        own.or_else(|| its.get(&EVERY_DESKTOP))
    }

    /// The buttons of the taskbar on `screen`: of its own windows, or of
    /// every screen's where the person wants that or this is the only bar.
    #[must_use]
    pub fn buttons(&self, screen: ScreenId) -> Vec<Button> {
        let bar = &self.settings().taskbar;
        let every = bar.windows == BarWindows::Every || bar.screens == BarScreens::Main;
        let desktop = |screen: ScreenId| {
            let shown = |desktops: &&ShellDesktops| desktops.screen == screen;
            self.list.desktops.iter().find(shown).map_or(0, |desktops| desktops.shown)
        };
        let screens = self.screens.iter().map(|of| of.id).filter(|of| every && *of != screen);
        let shown: Vec<(ScreenId, u32)> =
            iter::once(screen).chain(screens).map(|of| (of, desktop(of))).collect();
        let inputs = taskbar::Inputs {
            pins: &self.settings().taskbar.pinned,
            apps: &self.apps,
            windows: &self.list.windows,
            history: &self.history,
            work: self.work.share(),
            administrator: self.person.administrator,
        };
        taskbar::buttons(&inputs, &shown)
    }

    /// How much of the button of an app is filled that is to be given up as
    /// starting at `until`.
    #[must_use]
    pub fn filled(&self, until: Instant) -> f32 {
        let left = until.saturating_duration_since(self.now);
        1.0 - left.div_duration_f32(taskbar::STARTING_FOR).min(1.0)
    }

    /// Where the moving part of a busy button is, up to 1; it stands still
    /// with reduced motion.
    #[must_use]
    pub fn busy_phase(&self) -> f32 {
        let since = self.now.saturating_duration_since(self.clock.began);
        busy_at(since, system::accessibility().reduce_motion())
    }

    /// Whether a button moves, as a window says that it is busy.
    fn moves(&self) -> bool {
        !system::accessibility().reduce_motion() && self.shows_busy()
    }

    /// Whether a taskbar that can be seen shows the button of a busy window.
    fn shows_busy(&self) -> bool {
        let busy: Vec<u64> = (self.list.windows.iter())
            .filter(|window| window.progress.0 == Progress::Busy)
            .map(|window| window.id)
            .collect();
        // Which buttons there are takes long to work out, and this is asked
        // after every command.
        if busy.is_empty() {
            return false;
        }
        // Only a button that can be seen: a bar that hides is taken as away,
        // as is one under a window that fills its screen.
        let filled = |screen: ScreenId| {
            self.list.windows.iter().any(|window| {
                let shown = |d: &ShellDesktops| {
                    Some(d.screen) == window.screen && d.shown == window.desktop
                };
                window.screen == Some(screen)
                    && window.is(state::FULLSCREEN)
                    && !window.is(state::MINIMIZED)
                    && (self.list.desktops.is_empty() || self.list.desktops.iter().any(shown))
            })
        };
        let seen = |screen: ScreenId| self.has_bar(screen) && !filled(screen);
        !self.settings().taskbar.hide
            && self.screens.iter().filter(|screen| seen(screen.id)).any(|screen| {
                let buttons = self.buttons(screen.id);
                buttons.iter().any(|button| button.windows.iter().any(|id| busy.contains(id)))
            })
    }

    /// What the person's folders are called, and where they are.
    #[must_use]
    pub fn home_folders(&self) -> file_kit::places::Places {
        // A home is called as its account is, which is always text.
        file_kit::places::Places::new(self.places.home.to_string_lossy())
    }

    /// What the Super menu shows at `now`.
    #[must_use]
    pub fn super_menu(&self, now: DateTime) -> crate::super_menu::Model {
        let used = self.lists.recent.last().iter();
        let used = used.map(|(item, at)| UsedFile { path: item.key.to_string(), at: *at });
        crate::super_menu::model(crate::super_menu::Inputs {
            apps: &self.apps,
            usage: &self.usage,
            files: used.collect(),
            settings: &self.settings().super_menu,
            person: &self.person.shown,
            folders: &self.home_folders(),
            language: &self.language,
            administrator: self.person.administrator,
            now: seconds(now),
        })
    }

    /// The file at `path` that was used last.
    #[must_use]
    pub fn recent_file(&self, path: &str) -> Option<&Arc<Item>> {
        let mut last = self.lists.recent.last().iter().map(|(item, _)| item);
        last.find(|item| *item.key == *path)
    }

    /// What `query` finds at `now`, in numbers with the point or comma
    /// `decimal`.
    #[must_use]
    pub fn search(&self, query: &str, now: DateTime, decimal: char) -> Results {
        let app = |window: &shell::ShellWindow| {
            let launcher = window.launcher.as_ref().and_then(|id| self.apps.get(id));
            launcher.map_or_else(|| window.program.clone(), |app| app.launcher.name.clone())
        };
        let windows: Vec<search::Window> = self
            .list
            .windows
            .iter()
            .map(|w| search::Window { id: w.id, title: w.title.clone(), app: app(w) })
            .collect();
        self.index.search(query, &windows, &self.usage, seconds(now), decimal)
    }

    /// Whether the desktop shows to its person: a clock on a screen that
    /// nobody sees wakes no one.
    fn shows(&self) -> bool {
        self.session.front && !self.session.locked
    }

    fn told(&mut self, event: ShellEvent, cx: &mut ModelCx<Desk>) {
        match event {
            ShellEvent::Look(look) => {
                self.look = look;
                self.draw_icons(&[], cx);
                self.hang(cx);
            }
            ShellEvent::Screens(screens) => {
                self.screens = screens;
                if self.open().is_some_and(|open| self.screen(open.screen).is_none()) {
                    self.super_menu = Err(None);
                }
                self.view_screens(cx);
                self.name_desktops(cx);
                self.draw_icons(&[], cx);
                self.hang(cx);
            }
            ShellEvent::Session(session) => {
                let shows = self.shows();
                self.session = session;
                self.session_leaves(session.signing_out);
                if self.shows() && !shows {
                    cx.run_next(DeskCommand::Look);
                }
            }
            ShellEvent::Windows(list) => {
                let list = self.by_itself.calls(list, self.now);
                self.history.windows(&list.windows, self.now);
                let showing = |list: &ShellList| {
                    list.desktops.iter().map(|d| (d.screen, d.shown)).collect::<Vec<_>>()
                };
                let turned = showing(&self.list) != showing(&list);
                let before = std::mem::replace(&mut self.list, list);
                let went = self.papers_go(&before.desktops, cx);
                // A desktop that comes to show may have a picture of its own.
                if turned || went {
                    self.ground += 1;
                    self.hang(cx);
                }
                self.note_open();
                self.answer_by_windows();
                // Who has a window open has begun, and it would lie over it.
                if !self.list.windows.is_empty()
                    && matches!(self.said, Some(Said::First(Notice::New)))
                {
                    self.read(cx);
                }
                self.name_desktops(cx);
                self.view_windows(cx);
                self.preview_windows(cx);
                self.look_at_work(cx);
            }
            ShellEvent::Key(key) => {
                self.view_key(key, cx);
                self.key(key, cx);
            }
            ShellEvent::IconWanted { app, side } => self.title_icon(&app, side, cx),
            ShellEvent::Scene(screen, told) => self.view_scene(screen, told),
            ShellEvent::Copy(copy) => self.copy_told(&copy, cx),
            ShellEvent::Pasted(how) => self.copy_pasted(how),
            ShellEvent::Caret(caret) => self.copies.caret = caret,
            // The notifications' model, the taskbar and what shows of the
            // pictures of the screen have these.
            ShellEvent::Notifications(_)
            | ShellEvent::Acting { .. }
            | ShellEvent::Captures(_)
            | ShellEvent::ShotBar(_)
            | ShellEvent::ShotTaken(_)
            | ShellEvent::ShotSaved(..)
            | ShellEvent::ShotPutAway(_)
            // The commands for AI clients hear what became of their acts
            // themselves, and DukUI takes the connection.
            | ShellEvent::Acted { .. }
            | ShellEvent::Calls(_) => {}
            ShellEvent::OpensFor { token, pressed, activation } => {
                self.opens_for(token, pressed, activation, cx);
            }
            ShellEvent::Launched { token, refused } => {
                if self.ran(token, refused.as_deref(), cx) {
                    return;
                }
                let app = self.launches.remove(&token);
                if let (Some(app), Some(why)) = (app, refused) {
                    self.history.failed(&app);
                    self.refused(why.into());
                }
            }
        }
    }

    /// Says `said`. A question that was to be answered comes back when it
    /// goes.
    fn say(&mut self, said: Said) {
        if let Some(Said::OpenAgain(open)) = self.said.replace(said) {
            self.unanswered = Some(open);
        }
    }

    fn refused(&mut self, why: Text) {
        self.say(Said::Refused(why));
    }

    /// The person read what was said.
    fn read(&mut self, cx: &mut ModelCx<Desk>) {
        if let Some(Said::First(_)) = self.said.take() {
            let home = self.places.home.clone();
            // The mark waits for the disk, which the thread that draws does
            // not.
            cx.spawn_blocking(
                move || first_time::shown(&home).map_err(|why| why.to_string()),
                DeskCommand::Marked,
            );
        }
        self.said = self.unanswered.take().map(Said::OpenAgain);
    }

    /// The keys that reach a taskbar's buttons by their number, the one that
    /// opens Atlas, and the person's own. The panels have the others.
    fn key(&mut self, key: ShellKey, cx: &mut ModelCx<Desk>) {
        let how = match key.kind {
            ShellKeyKind::App => Press::Plain,
            ShellKeyKind::NewWindow => Press::Another,
            ShellKeyKind::Files => {
                return self.start_app(ATLAS, None, None, How::Person, "", cx);
            }
            ShellKeyKind::Own => return self.own_key(key.number, cx),
            _ => return,
        };
        let numbered = |button: &Button| button.number.map(i32::from) == Some(key.number);
        if let Some(button) = self.buttons(key.screen).iter().find(|button| numbered(button)) {
            self.press(button, how, key.screen, true, cx);
        }
    }

    /// Starts what the person gave the key at `place` of their own to, from
    /// 1. The window server says why an app that is not there does not start.
    fn own_key(&mut self, place: i32, cx: &mut ModelCx<Desk>) {
        let at = usize::try_from(place).ok().and_then(|place| place.checked_sub(1));
        let own = at.and_then(|at| self.windows.keys().own().get(at)?.clone());
        if let Some(own) = own {
            self.start_app(&own.launcher, own.task, None, How::Person, "", cx);
        }
    }

    /// Does what the press `how` asks of `button` on `screen`, where
    /// `keyboard` says that a key pressed it.
    fn press(
        &mut self,
        button: &Button,
        how: Press,
        screen: ScreenId,
        keyboard: bool,
        cx: &mut ModelCx<Desk>,
    ) {
        match taskbar::press(button, how) {
            Deed::Start { app, how } => self.start_app(&app, None, None, how, "", cx),
            Deed::Show(window) => cx.ask_shell(ShellRequest::Activate(window)),
            Deed::Minimize(window) => cx.ask_shell(ShellRequest::Minimize(window)),
            Deed::Previews => self.open_previews(screen, button.key.clone().into(), keyboard, cx),
            Deed::Nothing => {}
        }
    }

    fn start_app(
        &mut self,
        app: &str,
        task: Option<String>,
        folder: Option<PathBuf>,
        how: How,
        typed: &str,
        cx: &mut ModelCx<Desk>,
    ) {
        self.history.starting(app, &self.list.windows, self.now);
        self.usage.opened(app, &self.index.typed(typed), seconds(cx.now()));
        self.launch(app, task, folder, how, cx);
    }

    /// Has Atlas open what `opens` says, which no press or key asked for.
    fn open_by_itself(&mut self, opens: Opens, cx: &mut ModelCx<Desk>) {
        let (task, folder) = opens.start();
        self.by_itself.starts(&self.list, self.now);
        self.history.starting(ATLAS, &self.list.windows, self.now);
        self.launch(ATLAS, task, folder, How::Quiet, cx);
    }

    /// Asks for `app` to be started, and tells the person if it is not.
    fn launch(
        &mut self,
        app: &str,
        task: Option<String>,
        folder: Option<PathBuf>,
        how: How,
        cx: &mut ModelCx<Desk>,
    ) {
        self.launched = self.launched.wrapping_add(1);
        self.launches.insert(self.launched, app.to_owned());
        match self.request(app, task, folder, how) {
            Ok(request) => cx.ask_shell(request),
            Err(why) => {
                self.launches.remove(&self.launched);
                self.history.failed(app);
                self.refused(why.to_string().into());
            }
        }
    }

    fn act(&mut self, action: Action, cx: &mut ModelCx<Desk>) {
        let done = match action {
            Action::Start { app, task, how } => {
                self.start_app(&app, task, None, how, "", cx);
                Ok(())
            }
            Action::Pin(pins, id) => self.preferences.pin(pins, &id),
            Action::Unpin(pins, id) => self.preferences.unpin(pins, &[id]),
            Action::Raise(window) => {
                cx.ask_shell(ShellRequest::Activate(window));
                Ok(())
            }
            Action::Close(windows) => {
                windows.into_iter().for_each(|id| cx.ask_shell(ShellRequest::Close(id)));
                Ok(())
            }
            Action::Forget(id) => {
                self.usage.forget_recent(&id);
                Ok(())
            }
            Action::ClearRecent => {
                self.usage.clear_recent();
                self.work_command(WorkCommand::Forget(None), cx);
                Ok(())
            }
            Action::Show(part, shown) => self.preferences.show(part, shown),
            Action::RemovePlace(place) => self.preferences.remove_place(place),
            Action::Bar(bar) => self.preferences.set_bar(bar),
            Action::Desktop => {
                cx.ask_shell(ShellRequest::Clear);
                Ok(())
            }
            Action::Session(ask) => self.ask(ask, cx),
            Action::Files(opens) => {
                let (task, folder) = opens.start();
                self.start_app(ATLAS, task, folder, How::Person, "", cx);
                Ok(())
            }
            Action::File(FileAct::Open(path, app)) => {
                self.work_command(WorkCommand::Open(vec![path], Some(With::of(&app))), cx);
                Ok(())
            }
            Action::File(FileAct::Forget(path)) => {
                self.work_command(WorkCommand::Forget(Some(path)), cx);
                Ok(())
            }
            Action::Terminal(folder) => {
                self.start_app(TERMINAL, None, Some(folder), How::Person, "", cx);
                Ok(())
            }
            Action::Startup(id, on) => self.preferences.start_at_sign_in(&id, on),
            Action::Remove(id) => {
                self.remove_own(&id, cx);
                Ok(())
            }
            Action::Settings(page) => {
                self.start_app("settings", Some(page), None, How::Person, "", cx);
                Ok(())
            }
            Action::Icons(act) => {
                if let Some(command) = DesktopCommand::of(act) {
                    self.desktop_command(command, cx);
                }
                Ok(())
            }
            Action::Arrange(screen, layout) => {
                cx.ask_shell(ShellRequest::Arrange(screen, layout));
                Ok(())
            }
            Action::Row(screen, act) => {
                Desk::change_row(screen, act, cx);
                Ok(())
            }
            // The panels open what shows these, and copy.
            Action::Details(_)
            | Action::Found(..)
            | Action::Uninstall(_)
            | Action::AllApps
            | Action::Search
            | Action::Run
            | Action::RunLine { .. }
            | Action::UpdateAndRestart
            | Action::CopyTime
            | Action::Edit(..)
            | Action::Notes(_)
            | Action::EveryWindow => Ok(()),
        };
        self.changed(done, cx);
    }

    /// Asks the window server what `act` asks of the desktops of `screen`.
    fn change_row(screen: ScreenId, act: RowAct, cx: &mut ModelCx<Desk>) {
        cx.ask_shell(match act {
            RowAct::Go(place) | RowAct::Show(place) => ShellRequest::ShowDesktop(screen, place),
            RowAct::Move(from, to) => ShellRequest::MoveDesktop(screen, from, to),
            RowAct::Close(place) | RowAct::CloseShown(place) => {
                ShellRequest::CloseDesktop(screen, place)
            }
            RowAct::New => ShellRequest::AddDesktop(screen),
            // The overview is the panels' to open.
            RowAct::Name(_) | RowAct::NameShown(_) | RowAct::EveryDesktop => return,
        });
    }

    /// The person asked for a change of the settings, or for something
    /// else, which was `done` or was not. What is to be written is.
    fn changed(&mut self, done: Result<(), Text>, cx: &mut ModelCx<Desk>) {
        if let Err(why) = done {
            self.refused(why);
        }
        if let Some(write) = self.preferences.next_write() {
            cx.spawn_blocking(|| write.write(), DeskCommand::Wrote);
        }
    }

    /// A change of the settings was written, or was not, and why.
    fn wrote(&mut self, done: Result<Option<Change>, String>, cx: &mut ModelCx<Desk>) {
        let (change, done) = match done {
            Ok(change) => (change, Ok(())),
            Err(why) => (None, Err(why.into())),
        };
        let (other, wrong) = self.preferences.wrote(change.as_ref());
        log_all(wrong);
        self.changed(done, cx);
        // The files were read again, with what another wrote meanwhile.
        if other {
            self.follow_change(cx);
        }
        self.name_desktops(cx);
    }

    /// Unpins `gone` and the apps of the bundles that the person removed.
    /// One that is still there is of the other of two places that a bundle
    /// can be installed in.
    fn unpin_gone(&mut self, mut gone: Vec<String>, cx: &mut ModelCx<Desk>) {
        let removed = |id: &&String| {
            let bundle = bundle_of(id).is_some_and(|its| self.removed.iter().any(|b| b == its));
            bundle && self.apps.get(id).is_none()
        };
        const LISTS: [Pins; 2] = [Pins::SuperMenu, Pins::Taskbar];
        let pinned = LISTS.iter().flat_map(|pins| pins.of(self.settings()));
        gone.extend(pinned.filter(removed).cloned());
        for pins in LISTS {
            // One that is fixed for everyone stays, and is not shown.
            if let Err(why) = self.preferences.unpin(pins, &gone) {
                log::say(&english(&why));
            }
        }
        let icons = self.icon_settings().items.iter().map(|item| &item.launcher);
        let off = icons.filter(|id| gone.contains(id) || removed(id)).cloned();
        let off: Vec<Id> = off.map(Id::App).collect();
        if !off.is_empty()
            && let Err(why) = self.preferences.change_icons(IconChange::Remove(off, Vec::new()))
        {
            log::say(&english(&why));
        }
        let starts: Vec<String> = self.settings().session.startup.clone();
        let off = self.settings().session.startup_off.clone();
        let is_gone = |said: &&String| {
            let id = id_in(said);
            gone.contains(&id) || removed(&&id)
        };
        for id in starts.iter().chain(&off).filter(is_gone) {
            // One that is fixed for everyone stays, and is not shown.
            if let Err(why) = self.preferences.start_at_sign_in(id, false) {
                log::say(&english(&why));
            }
        }
        self.changed(Ok(()), cx);
    }

    /// Removes what has the ID `id` as `how` says, which bundled does.
    fn remove(&mut self, id: String, how: Removal, cx: &mut ModelCx<Desk>) {
        self.removals.remove(&id);
        let (socket, goes) = (self.places.bundled.clone(), id.clone());
        cx.spawn_blocking(
            move || how.remove(&socket, &goes),
            move |done| DeskCommand::Removed(id, done),
        );
    }

    /// The bundle or the added launcher `id` was removed, or was not, and
    /// why.
    fn removed(&mut self, id: String, done: Result<(), Text>, cx: &mut ModelCx<Desk>) {
        match &done {
            // The next list has an added launcher no more, which unpins it.
            Ok(()) if bundle_of(&id).is_some() => {}
            Ok(()) => {
                self.removed.push(id.clone());
                self.unpin_gone(Vec::new(), cx);
            }
            Err(why) => log::say(&format!("{id} was not removed: {}", english(why))),
        }
        self.removals.insert(id, done);
    }

    fn ask(&mut self, ask: Ask, cx: &mut ModelCx<Desk>) -> Result<(), Text> {
        let sender = cx.sender();
        let heard = move |answer| {
            sender.send(DeskCommand::Done(answer));
        };
        session::start(self.places.sessiond.clone(), ask, heard)
            .map_err(|why| why.to_string().into())
    }

    /// Has the icons drawn that are not, or not at the size that the screens
    /// need; those of `updated` are read again.
    fn draw_icons(&mut self, updated: &[String], cx: &mut ModelCx<Desk>) {
        let scales =
            self.screens.iter().map(|s| f64::from(s.pixels.width) / f64::from(s.size.width.max(1)));
        let Some(most) = scales.reduce(f64::max) else { return };
        let scale = most * f64::from(self.look.text_size.max(1)) / 100.0;
        self.pictures.draw_at(scale);
        let work = self.icons.list(&self.apps, updated, scale, &self.places.bundled);
        if let Some(work) = work {
            cx.spawn_blocking(|| work.draw(), DeskCommand::Icons);
        }
        self.draw_desktop(cx);
    }

    /// Has the icon of `app` drawn for the title bars of its windows, `side`
    /// pixels wide and high.
    fn title_icon(&mut self, app: &str, side: u32, cx: &mut ModelCx<Desk>) {
        let side = u16::try_from(side).unwrap_or(u16::MAX);
        let work = self.icons.title(&self.apps, app, side, &self.places.bundled);
        if let Some(work) = work {
            cx.spawn_blocking(|| work.draw(), DeskCommand::Icons);
        }
    }

    /// Has the pictures behind the windows made that the screens do not
    /// have.
    fn hang(&mut self, cx: &mut ModelCx<Desk>) {
        // A slide show that the settings turned off has no picture from here on.
        self.follow_slides();
        let screens: Vec<wallpaper::Screen> = self
            .screens
            .iter()
            .map(|screen| wallpaper::Screen {
                key: screen.name.clone(),
                x: screen.place.0,
                y: screen.place.1,
                width: screen.pixels.width,
                height: screen.pixels.height,
                scale: f64::from(screen.pixels.width) / f64::from(screen.size.width.max(1)),
            })
            .collect();
        let there = |id: &ScreenId| self.screens.iter().any(|screen| screen.id == *id);
        self.hung.retain(|id, _| there(id));
        self.brightness.retain(|id, _| there(id));
        self.papered.retain(|id, _| there(id));
        let built_in = Desktop::default();
        let settings = if self.plain { &built_in } else { self.settings() };
        let mut wallpaper = settings.wallpaper.clone();
        // The person's own picture is kept for the next start; another of a
        // slide show's is not.
        let slide = self.slides.picture().filter(|slide| **slide != wallpaper.picture).cloned();
        if let Some(picture) = &slide {
            wallpaper.picture = picture.clone();
        }
        let mut shown = wallpaper::assign(&wallpaper, &screens);
        for shown in &mut shown {
            shown.passing = slide.as_ref() == Some(&shown.picture);
        }
        let mut wanted = Vec::new();
        for (screen, shown) in self.screens.iter().zip(shown) {
            // Only a picture with a side for each scheme is another then.
            let scheme = match self.look.scheme {
                Scheme::Light if !shown.match_theme => Scheme::Dark,
                scheme => scheme,
            };
            let own = wallpaper::desktops(&wallpaper, &shown);
            // Until the window server has told, a screen shows its first
            // desktop.
            let showing = self.shown_desktop(screen.id).unwrap_or(0);
            let kept = self.papered.entry(screen.id).or_default();
            let places: Vec<u32> = own.iter().map(|(desktop, _)| *desktop).collect();
            *kept = papers::kept(&places, showing, kept);
            let had = self.hung.get(&screen.id).filter(|(its, _)| *its == scheme);
            let has = |paper: &(u32, Shown)| had.is_some_and(|(_, had)| had.contains(paper));
            let had_one = |desktop| had.is_some_and(|(_, had)| had.iter().any(|p| p.0 == desktop));
            // The picture of every desktop takes the place of each one's
            // own, so all are given again when it changes or one is gone.
            let gone = had.is_some_and(|(_, had)| {
                let still = |desktop| own.iter().any(|(its, _)| *its == desktop);
                had.iter().any(|(desktop, _)| *desktop != EVERY_DESKTOP && !still(*desktop))
            });
            let every = (EVERY_DESKTOP, shown);
            let all = gone || !has(&every);
            // One that is no longer kept is given that of every desktop, which
            // the window server holds once however many desktops have it.
            let own = own.into_iter().filter_map(|(desktop, its)| {
                if kept.contains(&desktop) {
                    Some((desktop, its))
                } else {
                    (!all && had_one(desktop)).then(|| (desktop, every.1.clone()))
                }
            });
            let own: Vec<_> = own.collect();
            let papers: Vec<(u32, Shown)> = iter::once(every).chain(own).collect();
            for paper in papers.iter().filter(|paper| all || !has(paper)) {
                // Its own picture comes over that of every desktop at once,
                // or the desktop would show the other for a moment.
                let still = all && paper.0 != EVERY_DESKTOP;
                wanted.push((screen.id, scheme, still, paper.clone()));
            }
            self.hung.insert(screen.id, (scheme, papers));
        }
        if wanted.is_empty() {
            return;
        }
        let painter = Arc::clone(&self.painter);
        cx.spawn_compute(
            move || {
                let mut painter = painter.lock().unwrap_or_else(PoisonError::into_inner);
                paint(&mut painter, wanted)
            },
            DeskCommand::Wallpaper,
        );
    }

    fn hung(&mut self, hung: Vec<Hung>, cx: &mut ModelCx<Desk>) {
        for Hung { screen, desktop, still, shown, scheme, picture, brightness, failed } in hung {
            // Another may be on its way already.
            let paper = (desktop, shown);
            let wanted = |(its, papers): &Papers| *its == scheme && papers.contains(&paper);
            if !self.hung.get(&screen).is_some_and(wanted) {
                continue;
            }
            // The slide show goes on to the next instead of showing what
            // stands in for one that does not read.
            if failed && self.slides.failed(&paper.1.picture, self.now) {
                self.hung.remove(&screen);
                continue;
            }
            let its = self.brightness.entry(screen).or_default();
            if desktop == EVERY_DESKTOP {
                its.clear();
            }
            its.insert(desktop, brightness);
            match picture {
                Ok(picture) => cx.ask_shell(ShellRequest::Wallpaper {
                    screen,
                    desktop,
                    picture,
                    fade_ms: if still || system::accessibility().reduce_motion() {
                        0
                    } else if desktop == EVERY_DESKTOP {
                        FADE.as_millis() as u32
                    } else {
                        SLIDE.as_millis() as u32
                    },
                }),
                Err(why) => {
                    log::say(&format!("the picture behind the windows is not shown: {why}"));
                    self.hung.remove(&screen);
                }
            }
        }
    }

    /// Follows settings that another program wrote.
    fn follow_change(&mut self, cx: &mut ModelCx<Desk>) {
        self.draw_desktop(cx);
        self.hang(cx);
        // The views go by settings too.
        self.view_windows(cx);
    }

    /// The list of the apps is `bundles`, whole.
    fn listed(&mut self, bundles: Vec<Launcher>, cx: &mut ModelCx<Desk>) {
        let added = self.apps.all().filter(|app| app.launcher.added);
        let added: Vec<String> = added.map(|app| app.launcher.id.clone()).collect();
        let changes = self.join(&bundles);
        self.bundles = Some(bundles);
        let now = seconds(cx.now());
        let mut gone = self.usage.list(self.apps.all().map(|app| app.launcher.id.as_str()), now);
        let there = |id: &str| self.apps.all().any(|app| bundle_of(&app.launcher.id) == Some(id));
        // What an app added and is gone while the app is there does not come
        // back by itself. An app that is not there may, with all it added.
        gone.extend(
            added
                .into_iter()
                .filter(|id| self.apps.get(id).is_none() && bundle_of(id).is_some_and(there)),
        );
        self.removed.retain(|id| !there(id));
        self.unpin_gone(gone, cx);
        self.draw_icons(&changes.updated, cx);
    }

    /// Looks at the settings' files, and has the thread wait on them again.
    fn look_at_settings(&mut self, now_ns: u64, cx: &mut ModelCx<Desk>) {
        let (other, wrong) = self.preferences.changed(now_ns);
        log_all(wrong);
        log_all(self.preferences.trouble());
        // What the window server's have wrong is the window server's to say.
        let own = self.places.home.join(windows::PERSONAL);
        self.windows = Windows::read(&self.places.windows, Some(&own));
        self.keys = self.windows.key_table();
        if other {
            self.follow_change(cx);
        }
        if self.preferences.take_edited() {
            self.names.retry();
        }
        self.name_desktops(cx);
        // The volume is among the files, and so are Atlas's folders. The
        // folder of the person's own launchers is watched with them.
        if self.preferences.own_changed() {
            self.look_at_own(cx);
        }
        cx.run_next(DeskCommand::Look);
        self.read_folders(cx);
        self.wait_on_settings();
    }

    /// Reads the folders of Atlas's list, off the thread that draws: one may
    /// be on a drive that is slow to answer.
    fn read_folders(&self, cx: &mut ModelCx<Desk>) {
        let home = self.places.home.clone();
        cx.spawn_blocking(move || Folders::read(&home), DeskCommand::Folders).latest("folders");
    }

    /// Has the thread wait on the settings' files. It ends when they cannot
    /// be waited on.
    fn wait_on_settings(&mut self) {
        let Some(looked) = &self.settings_looked else { return };
        let waited = match self.preferences.waited_on().map(|fd| fd.try_clone_to_owned()) {
            Some(Ok(file)) => looked.send(Waited { file, due: self.preferences.due() }).is_ok(),
            Some(Err(why)) => {
                log::say(&format!("the settings are not watched: {why}"));
                false
            }
            None => false,
        };
        if !waited {
            self.settings_looked = None;
        }
    }

    /// Begins to follow bundled's list and the settings' files.
    fn begin(&mut self, cx: &mut ModelCx<Desk>) -> io::Result<()> {
        cx.run_next(DeskCommand::Look);
        if let Some(path) = self.person.shown.picture.clone().filter(|_| !self.plain) {
            cx.spawn_blocking(move || Portrait::read(&path), DeskCommand::Portrait);
        }
        self.read_folders(cx);
        let pages = self.places.pages.clone();
        cx.spawn_blocking(move || settings_pages::read(&pages), DeskCommand::Pages);
        self.look_at_own(cx);
        if self.follows != Follows::TheSystem {
            return Ok(());
        }
        cx.run_next(DeskCommand::Work(WorkCommand::Room));
        let sender = cx.sender();
        let heard = move |list| {
            sender.send(DeskCommand::Apps(list));
        };
        let socket = self.places.bundled.clone();
        self.follow = Some(Follow::start(socket, self.person.uid, heard)?);
        let (looked, waits) = mpsc::channel();
        let sender = cx.sender();
        thread::Builder::new()
            .name("settings".into())
            .spawn(move || tell_of_settings(&waits, &sender))?;
        self.settings_looked = Some(looked);
        self.wait_on_settings();
        Ok(())
    }

    fn keep(&mut self, cx: &mut ModelCx<Desk>) {
        match self.usage.save(self.now) {
            Ok(Some(save)) => {
                let write = || save.write().map_err(|why| why.to_string());
                cx.spawn_blocking(write, DeskCommand::Kept);
            }
            Ok(None) => {}
            Err(why) => self.kept(Err(why.to_string())),
        }
    }

    fn kept(&mut self, done: Result<(), String>) {
        // What was not written is tried again when it is next due.
        self.usage.saved(done.is_ok());
        if let Err(why) = done {
            log::say(&format!("what is opened often is not kept: {why}"));
        }
    }
}

/// Whether `command` may change what shows under the windows
/// ([`Desk::ground`]). Those that cannot are the ones that come with each
/// window, each key, each panel and each minute.
fn may_change_the_ground(command: &DeskCommand) -> bool {
    !matches!(
        command,
        DeskCommand::Told(ShellEvent::Windows(_) | ShellEvent::Key(_) | ShellEvent::Caret(_))
            | DeskCommand::View(_)
            | DeskCommand::Preview(_)
            | DeskCommand::Opened(_)
            | DeskCommand::Closed(_)
            | DeskCommand::Look
            | DeskCommand::Machine(_)
            | DeskCommand::Keep
            | DeskCommand::Kept(Ok(()))
    )
}

impl Model for Desk {
    type Command = DeskCommand;

    fn declare(d: &mut Declare<Desk>) {
        d.reports_touched();
    }

    fn start(&self, cx: &mut ModelCx<Desk>) {
        cx.run_next(DeskCommand::Begin);
    }

    fn run(&mut self, command: DeskCommand, cx: &mut ModelCx<Desk>) {
        // Most minutes the battery, the network and the volume are as they
        // were, and no panel is described again for that.
        if matches!(&command, DeskCommand::Machine(machine) if *machine == self.machine) {
            return;
        }
        self.now = self.clock.steady.now();
        if may_change_the_ground(&command) {
            self.ground += 1;
        }
        self.clock.wall = cx.now();
        if self.follow_copies(cx.now()) || !matches!(command, DeskCommand::Look) {
            cx.touched_all();
        }
        match command {
            DeskCommand::Begin => {
                if let Err(why) = self.begin(cx) {
                    log::say(&format!(
                        "the desktop does not follow the apps or the settings: {why}"
                    ));
                }
            }
            DeskCommand::Told(event) => self.told(event, cx),
            DeskCommand::Apps(list) => {
                self.apps_listed = true;
                match list {
                    Ok(list) => self.listed(list, cx),
                    Err(why) => log::say(&why),
                }
                cx.send(&Shared::<DesktopFiles>::of_app(), DesktopFilesCommand::AppsChanged);
            }
            DeskCommand::ListLate => self.list_late = true,
            DeskCommand::Pages(Ok(pages)) => {
                self.pages = pages;
                self.index_pages();
            }
            DeskCommand::Pages(Err(why)) => log::say(&why),
            DeskCommand::Icons(made) => {
                self.icons.made(&made);
                for (app, picture) in self.icons.titles(&made) {
                    cx.ask_shell(ShellRequest::Icon { app, picture });
                }
                log_all(made.failed);
            }
            DeskCommand::Portrait(Ok(portrait)) => self.portrait = Some(portrait),
            DeskCommand::Portrait(Err(why)) => log::say(&why),
            DeskCommand::Settings => self.look_at_settings(monotonic_ns(), cx),
            #[cfg(test)]
            DeskCommand::SettingsOnceQuiet => {
                // A test does not wait for the quiet: the look is as late.
                let later = monotonic_ns().saturating_add(60_000_000_000);
                self.look_at_settings(later, cx);
            }
            DeskCommand::Folders(folders) => self.lists.folders = folders,
            DeskCommand::Work(command) => self.work_command(command, cx),
            DeskCommand::Phones(command) => self.phones_command(command, cx),
            DeskCommand::Wallpaper(hung) => self.hung(hung, cx),
            DeskCommand::Slides(command) => self.slides_command(command, cx),
            DeskCommand::Look => {
                if self.look_for_update() {
                    cx.touched_all();
                }
                if let Follows::Nothing(machine) = &self.follows {
                    cx.run_next(DeskCommand::Machine(Machine::clone(machine)));
                } else {
                    cx.spawn_blocking(Machine::read, DeskCommand::Machine).latest("machine");
                }
            }
            DeskCommand::Machine(machine) => self.machine = machine,
            DeskCommand::Starting => self.history.windows(&self.list.windows, self.now),
            DeskCommand::Keep => self.keep(cx),
            DeskCommand::Kept(done) => self.kept(done),
            DeskCommand::Wrote(done) => self.wrote(done, cx),
            DeskCommand::Press { key, how, screen } => {
                if let Some(button) = self.buttons(screen).iter().find(|b| b.key == key) {
                    self.press(button, how, screen, false, cx);
                }
            }
            DeskCommand::Drop { key, from, place, screen } => {
                let (pins, buttons) = (&self.settings().taskbar.pinned, self.buttons(screen));
                if let Some(pins) = taskbar::drop_at(&buttons, &key, from, place, pins) {
                    let done = self.preferences.set_pins(Pins::Taskbar, pins);
                    self.changed(done, cx);
                }
            }
            DeskCommand::Open { app, task, folder, how, typed } => {
                self.start_app(&app, task, folder, how, &typed, cx);
            }
            DeskCommand::Show(window) => cx.ask_shell(ShellRequest::Activate(window)),
            DeskCommand::NameDesktop(screen, number, name) => {
                self.names.rename(screen, number, &name);
                self.name_desktops(cx);
                self.view_windows(cx);
            }
            DeskCommand::Do(action) => self.act(action, cx),
            DeskCommand::OpenByItself(opens) => self.open_by_itself(opens, cx),
            DeskCommand::Enlarge(id) => {
                if let Some(work) = self.icons.enlarge(&id, &self.places.bundled) {
                    cx.spawn_blocking(|| work.draw(), DeskCommand::Icons);
                }
            }
            DeskCommand::Places(moved, onto) => {
                let done = self.preferences.move_place(moved, onto);
                self.changed(done, cx);
            }
            DeskCommand::Hide { menu, line, hidden } => {
                let done = self.preferences.hide_line(menu, line, hidden);
                self.changed(done, cx);
            }
            DeskCommand::PutBack(menu) => {
                let done = self.preferences.put_back(menu);
                self.changed(done, cx);
            }
            DeskCommand::Pins(pins, list) => {
                let done = self.preferences.set_pins(pins, list);
                self.changed(done, cx);
            }
            DeskCommand::AsksToRemove(bundle) => {
                self.removals.remove(&bundle);
            }
            DeskCommand::Remove { id, how } => self.remove(id, how, cx),
            DeskCommand::Removed(bundle, done) => self.removed(bundle, done, cx),
            DeskCommand::Own(command) => self.own_command(command, cx),
            DeskCommand::Copies(command) => self.copies_command(command, cx),
            DeskCommand::Startup(command) => self.startup_command(command, cx),
            DeskCommand::Done(done) => {
                if let Err(why) = done {
                    self.refused(why);
                }
            }
            DeskCommand::Eject(name) => {
                let socket = self.places.sessiond.clone();
                cx.spawn_blocking(move || session::eject(&socket, &name), DeskCommand::Done);
            }
            DeskCommand::Read => self.read(cx),
            DeskCommand::Marked(Ok(())) => {}
            DeskCommand::Marked(Err(why)) => {
                log::say(&format!("the first notice will show again: {why}"));
            }
            DeskCommand::DarkTheme => {
                let (home, dark) = (self.places.home.clone(), !self.dark());
                if self.windows.is_fixed("look.theme") {
                    let file = self.places.windows.display().to_string();
                    self.refused(t!("setting-fixed", name = "look.theme", file = file));
                    return;
                }
                cx.spawn_blocking(
                    move || set_dark(&home, dark).map(drop).map_err(Text::from),
                    DeskCommand::Done,
                );
            }
            DeskCommand::Opened(open) => {
                self.openings = open.number;
                self.super_menu = Ok(open);
                // Who opens it knows the way. A question is still to be
                // answered.
                if !matches!(self.said, Some(Said::OpenAgain(_))) {
                    self.read(cx);
                }
                self.look_for_update();
            }
            DeskCommand::Closed(number) if number == self.openings => {
                self.super_menu = Err(Some(self.now));
            }
            DeskCommand::Closed(_) => {}
            DeskCommand::View(command) => self.view_command(command, cx),
            DeskCommand::Preview(command) => self.preview_command(command, cx),
            DeskCommand::Desktop(command) => self.desktop_command(command, cx),
        }
        if self.startup.finds() {
            self.sign_in();
        }
        self.write_startup(cx);
        self.follow_slides();
        self.follow_previews_settings(cx);
    }

    fn subscriptions(&self) -> Subscriptions<DeskCommand> {
        let starting = self.shows() && (self.history.give_up_at().is_some() || self.moves());
        let keep = self.usage.save_at(self.now).map(|due| self.clock.time_of(due, self.now));
        let slide = self.slides_due();
        let times = [self.previews.due(), self.strip.due()];
        let previews =
            times.into_iter().flatten().min().map(|due| self.clock.time_of(due, self.now));
        let [work, starts, waits, room] = self.work_subscriptions();
        let [phones, told] = self.phones_subscriptions();
        subscriptions![
            work,
            starts,
            waits,
            room,
            phones,
            told,
            previews.map(|due| at(due, |_| DeskCommand::Preview(PreviewCommand::Due))),
            shell::events(DeskCommand::Told),
            system::events(|_| DeskCommand::Look),
            self.shows().then(|| every(POLL_EVERY, |_| DeskCommand::Look)),
            starting.then(|| every(FILLS_EVERY, |_| DeskCommand::Starting)),
            (self.startup.waiting() && self.shows())
                .then(|| every(EVERY, |_| DeskCommand::Startup(StartupCommand::Next))),
            (!self.apps_listed && !self.list_late && self.startup.finds()).then(|| {
                let by = self.clock.time_of(self.clock.began + LIST_WITHIN, self.now);
                at(by, |_| DeskCommand::ListLate).in_background().key("list-late")
            }),
            self.startup.returns().then(|| {
                let by = self.clock.time_of(self.clock.began + RETURNS_WITHIN, self.now);
                at(by, |_| DeskCommand::Startup(StartupCommand::Returned)).in_background()
            }),
            keep.map(|due| at(due, |_| DeskCommand::Keep).in_background()),
            self.copies_due().map(|due| {
                at(due, |_| DeskCommand::Copies(CopiesCommand::Late)).in_background()
            }),
            slide.map(|due| {
                at(due, |_| DeskCommand::Slides(SlidesCommand::Due)).in_background()
            }),
        ]
    }
}

/// Tells the desk each time that the files of `waits` changed or are due,
/// until there is none to wait on or no desk.
fn tell_of_settings(waits: &mpsc::Receiver<Waited>, sender: &Sender<DeskCommand>) {
    for Waited { file, due } in waits {
        let left = due.map(|due| Duration::from_nanos(due.saturating_sub(monotonic_ns())));
        match poll(&mut [PollFd::new(file.as_fd(), libc::POLLIN)], left) {
            Err(why) if why.kind() != io::ErrorKind::Interrupted => {
                log::say(&format!("the settings are not watched: {why}"));
                return;
            }
            _ if !sender.send(DeskCommand::Settings) => return,
            _ => {}
        }
    }
}

/// Paints the pictures `wanted`, each into memory for the window server.
fn paint(painter: &mut Painter, wanted: Vec<Wanted>) -> Vec<Hung> {
    let paint = |(screen, scheme, still, (desktop, shown)): Wanted| {
        let drawn = painter.paint(&shown, scheme);
        log_all(drawn.said);
        let picture = shared(&shown, &drawn.pixels).map_err(|why| why.to_string());
        let size = (shown.screen.width, shown.screen.height);
        let brightness = Brightness {
            strips: Strips::of(&drawn.pixels, size, shown.screen.scale),
            light: Light::of(&drawn.pixels, size.0, size.1),
        };
        let failed = drawn.failed;
        Hung { screen, desktop, still, shown, scheme, picture, brightness, failed }
    };
    wanted.into_iter().map(paint).collect()
}

/// A picture to paint: its screen, the scheme, whether it comes without a
/// fade, and what goes on which desktop.
type Wanted = (ScreenId, Scheme, bool, (u32, Shown));

/// `pixels`, those of the screen of `shown`, in memory that the window
/// server reads.
fn shared(shown: &Shown, pixels: &[u8]) -> io::Result<Picture> {
    let (width, height) = (shown.screen.width, shown.screen.height);
    if pixels.is_empty() {
        return Err(io::Error::other(format!("a screen of {width} by {height} takes none")));
    }
    let mut file = MemoryFile::new()?;
    file.set_len(pixels.len() as u64)?;
    let (mut mapping, file) = file.seal_and_give(pixels.len())?;
    mapping.bytes_mut().copy_from_slice(pixels);
    Ok(Picture { file: Arc::new(file), size: shell::Size { width, height }, stride: width * 4 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A desk whose home folder is `home`, where nothing else is.
    fn desk(home: &Path) -> Desk {
        let nowhere = home.join("nowhere");
        let places = Places {
            updates: home.join("updates-told"),
            home: home.to_owned(),
            settings: nowhere.clone(),
            windows: nowhere.clone(),
            launchers: nowhere.clone(),
            pages: nowhere.clone(),
            wallpapers: nowhere.clone(),
            bundled: nowhere.clone(),
            sessiond: nowhere.clone(),
            notifyd: None,
            docd: Some(nowhere.clone()),
            findd: None,
            drives: nowhere.clone(),
            programs: Vec::new(),
            commands: nowhere,
            runtime: None,
            started: crate::startup::Started { session: 1, server: 1 },
            start_app: |_, _| Ok(()),
        };
        let shown = crate::super_menu::Person::default();
        let uid = crate::scratch::NOBODY;
        let person = Person { uid, shown, administrator: false, guest: false };
        Desk::new(person, places, Follows::TheSystem)
    }

    #[test]
    fn a_busy_window_wakes_the_desk_only_while_a_taskbar_shows_it() {
        let home = crate::scratch::folder("busy-seen");
        let mut desk = desk(&home);
        desk.screens = vec![dukui::testing::screen(1)];
        let mut list = ShellList::default();
        let busy = shell::ShellWindow {
            id: 1,
            screen: Some(ScreenId(1)),
            program: "a".into(),
            progress: (Progress::Busy, 0),
            ..shell::ShellWindow::default()
        };
        list.windows = vec![busy.clone()];
        desk.history.windows(&list.windows, desk.now);
        desk.list = Arc::new(list.clone());
        assert!(desk.shows_busy());
        let over = shell::ShellWindow { id: 2, state: state::FULLSCREEN, ..busy };
        list.windows.push(over);
        desk.list = Arc::new(list);
        assert!(!desk.shows_busy(), "its taskbar is under a window");
    }

    #[test]
    fn a_minute_leaves_what_is_under_the_windows_as_it_is() {
        for command in [DeskCommand::Look, DeskCommand::Machine(Machine::default())] {
            assert!(!may_change_the_ground(&command), "{command:?}");
        }
        assert!(may_change_the_ground(&DeskCommand::Settings));
    }

    #[test]
    fn a_plain_desk_draws_no_icon_of_a_bundle() {
        let home = crate::scratch::folder("plain");
        let mut desk = desk(&home).plain();
        let bundle = Launcher {
            id: "a.b/main".into(),
            name: "B".into(),
            icon: "icon.svg".into(),
            ..Launcher::default()
        };
        desk.join(&[bundle]);
        assert!(desk.icons.list(&desk.apps, &[], 1.0, &home.join("nowhere")).is_none());
        assert!(desk.plain, "the wallpaper is the system's");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn joining_the_apps_does_not_go_back_to_the_disk_for_the_systems_launchers() {
        let home = crate::scratch::folder("launchers-once");
        let folder = home.join("nowhere");
        std::fs::create_dir_all(&folder).unwrap();
        let text = "id = \"t\"\nname = \"T\"\nsummary = \"T\"\n\
                    program = \"/system/commands/t\"\nicon = \"t.svg\"\n";
        std::fs::write(folder.join("t.toml"), text).unwrap();
        let mut desk = desk(&home);
        assert!(desk.apps.get("t").is_some());
        std::fs::remove_dir_all(&folder).unwrap();
        desk.join(&[]);
        assert!(desk.apps.get("t").is_some());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_busy_button_moves_in_rounds_and_stands_still_with_reduced_motion() {
        let at = |millis, still| busy_at(Duration::from_millis(millis), still);
        assert_eq!([at(0, false), at(500, false), at(2500, false)], [0.0, 0.25, 0.25]);
        assert_eq!([at(0, true), at(500, true)], [0.5, 0.5]);
    }

    #[test]
    fn a_press_of_the_super_button_only_closes_the_menu_it_closed() {
        let home = crate::scratch::folder("just-closed");
        let mut desk = desk(&home);
        assert!(!desk.just_closed(), "it never was open");
        desk.super_menu = Err(Some(desk.clock.steady.now()));
        assert!(desk.just_closed());
        desk.super_menu = Err(desk.clock.steady.now().checked_sub(ONE_PRESS));
        assert!(!desk.just_closed());
        std::fs::remove_dir_all(home).unwrap();
    }
}
