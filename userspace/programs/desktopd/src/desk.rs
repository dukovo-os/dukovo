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
use std::{io, iter, thread};

use desktop_keys::Table;
use dukui::prelude::*;
use dukui::shell::{
    self, EVERY_DESKTOP, How, Picture, ScreenId, ShellDesktops, ShellEvent, ShellKey, ShellKeyKind,
    ShellList, ShellLook, ShellRequest, ShellSession,
};
use dukui::{Attributes, ModelCommands, Sender};
use launchers::{Launcher, System};
use settings_file::Change;
use settings_file::desktop::{BarScreens, BarWindows, Desktop, Edge};
use settings_file::windows::{self, Windows};
use sysapi::memory::MemoryFile;
use sysapi::poll::{PollFd, poll};
use sysapi::time::monotonic_ns;

use crate::apps::{self, Apps, Follow};
use crate::copies::Copies;
use crate::files::ATLAS;
use crate::first_time::{self, Notice};
use crate::icons::{Icons, Made};
use crate::log;
use crate::machine::{AUDIO, Machine, POLL_EVERY};
use crate::menus::{Action, MenuName, Rules, TERMINAL};
use crate::person::{Person, Places};
use crate::pictures::{Own, Pictures, Portrait};
use crate::preferences::{Pins, Preferences, set_dark};
use crate::run::Runs;
use crate::search::{self, Index, Results};
use crate::session::{self, Ask};
use crate::settings_pages::{self, Page};
use crate::startup::{APPS_MOST, EVERY, Startup};
use crate::taskbar::ink::Ink;
use crate::taskbar::{self, Button, Deed, History, Press};
use crate::text::{Language, english};
use crate::uninstall::{self, Data, ELEVATE, bundle_of};
use crate::usage::Usage;
use crate::wallpaper::behind::{Behind, Strips};
use crate::wallpaper::slides::Slides;
use crate::wallpaper::{self, Painter, Shown};

mod copies;
mod own;
mod slides;
mod startup;
mod tray;

pub use copies::CopiesCommand;
pub use own::{Gone, OwnCommand};
pub use slides::SlidesCommand;
pub use startup::StartupCommand;

/// How often a button fills a little more while its app starts.
const FILLS_EVERY: Duration = Duration::from_millis(100);

/// How long after the window server closed the Super menu a press may come
/// that closed it, which is one press for the person.
const ONE_PRESS: Duration = Duration::from_millis(100);

/// How long a new picture behind the windows takes to come.
const FADE: Duration = Duration::from_millis(400);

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
    strips: Strips,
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
    Removed(Gone),
    /// The session ended without a sign-out: whether these apps, which were
    /// open, are to be opened again.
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
        /// As whom.
        how: How,
        /// What was typed.
        typed: String,
    },
    /// Show a window.
    Show(u64),
    /// Do what a line of a menu asks. What opens a panel is the panels' own
    /// to do.
    Do(Action),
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
        /// Its bundle's ID.
        bundle: String,
        /// Whether it is installed for everyone.
        everyones: bool,
        /// What becomes of the person's settings and data of it.
        data: Data,
    },
    /// The app with this bundle's ID was removed, or was not, and why.
    Removed(String, Result<(), Text>),
    /// What was asked of another program was done, or was not, and why.
    Done(Result<(), Text>),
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
    /// The panel of the hidden icons opened, or its opening with this number
    /// closed.
    Tray(Result<Open, u64>),
}

impl Commands for DeskCommand {
    fn id(&self) -> &'static str {
        match self {
            DeskCommand::Begin => "desk.begin",
            DeskCommand::Told(_) => "desk.told",
            DeskCommand::Apps(_) => "desk.apps",
            DeskCommand::Pages(_) => "desk.pages",
            DeskCommand::Icons(_) => "desk.icons",
            DeskCommand::Portrait(_) => "desk.portrait",
            DeskCommand::Settings => "desk.settings",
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
            DeskCommand::Do(_) => "desk.do",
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
            DeskCommand::Read => "desk.read",
            DeskCommand::Marked(_) => "desk.marked",
            DeskCommand::DarkTheme => "desk.dark-theme",
            DeskCommand::Opened(_) => "desk.opened",
            DeskCommand::Closed(_) => "desk.closed",
            DeskCommand::Tray(_) => "desk.tray",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for DeskCommand {
    type Model = Desk;
}

/// The app's clock as the models count on it, from when the desk began.
#[derive(Clone, Copy, Debug)]
struct Clock {
    began: (Instant, DateTime),
}

impl Clock {
    fn at(self, now: DateTime) -> Instant {
        self.began.0 + now.since(self.began.1)
    }

    fn time_of(self, at: Instant) -> DateTime {
        self.began.1.plus(at.saturating_duration_since(self.began.0))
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
    tray: tray::Tray,
    runs: Runs,
    copies: Copies,
    startup: Startup,
    /// Whether bundled answered, with its list or without.
    apps_listed: bool,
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
    history: History,
    now: Instant,
    machine: Machine,
    /// The apps asked for, by the request's number.
    launches: HashMap<u32, String>,
    launched: u32,
    painter: Arc<Mutex<Painter>>,
    /// What each screen has or is being given.
    hung: HashMap<ScreenId, Papers>,
    /// How light that is along each edge, where a taskbar lies, by desktop.
    strips: HashMap<ScreenId, BTreeMap<u32, Strips>>,
    slides: Slides,
    said: Option<Said>,
    /// The apps of the question what to open again, while another notice
    /// stands in its place.
    unanswered: Option<Vec<String>>,
    /// The bundles that the person removed and that are not there again.
    removed: Vec<String>,
    /// What came of removing a bundle, for the dialog that asked for it. The
    /// desk removes it, as the dialog goes when its screen does.
    removals: HashMap<String, Result<(), Text>>,
    /// The Super menu, or when it closed last.
    super_menu: Result<Open, Option<Instant>>,
    /// How often it opened.
    openings: u64,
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
        let own = places.home.join(windows::PERSONAL);
        let (mut preferences, wrong) = Preferences::new(
            places.settings.clone(),
            personal,
            &[Path::new(AUDIO), &places.windows, &own],
        );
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
        let began = (Instant::now(), system::now());
        let said = first_time::due(&places.home).map(Said::First);
        let mut desk = Desk {
            index: Index::new(&Apps::default(), &language),
            person,
            places,
            follows,
            plain: false,
            language,
            clock: Clock { began },
            follow: None,
            settings_looked: None,
            preferences,
            bundles: None,
            system,
            own: Vec::new(),
            own_wrong: Vec::new(),
            own_listed: false,
            tray: tray::Tray::default(),
            runs,
            copies: Copies::default(),
            startup,
            apps_listed: false,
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
            history: History::default(),
            now: began.0,
            machine: Machine::default(),
            launches: HashMap::new(),
            launched: 0,
            removed: Vec::new(),
            removals: HashMap::new(),
            painter: Arc::new(Mutex::new(painter)),
            hung: HashMap::new(),
            strips: HashMap::new(),
            slides: Slides::default(),
            said,
            unanswered: None,
            super_menu: Err(None),
            openings: 0,
        };
        // The system's own apps are there before bundled answers.
        desk.join(&[]);
        desk
    }

    /// This desk without the pictures of others, the icons of bundles, the
    /// person's own picture and their wallpaper: one of them may have ended the desktop.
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
        self.apps = joined;
        self.index_anew();
        changes
    }

    /// Prepares the search of what there is now. The pages of Settings are
    /// found only where Settings is there to open them.
    fn index_anew(&mut self) {
        let settings = self.apps.get(crate::menus::SETTINGS).is_some();
        let pages = if settings { &self.pages[..] } else { &[] };
        self.index = Index::new(&self.apps, &self.language).with_pages(pages);
    }

    /// The page of Settings with the ID `id`.
    #[must_use]
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == id)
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
    #[must_use]
    pub fn said(&self) -> Option<&Said> {
        self.said.as_ref()
    }

    /// What came of removing `bundle`, once it is known.
    #[must_use]
    pub fn removal(&self, bundle: &str) -> Option<&Result<(), Text>> {
        self.removals.get(bundle)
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

    /// Whether a press of the Super button at `now` only closes the menu,
    /// which the window server had closed as the button went down.
    #[must_use]
    pub fn just_closed(&self, now: DateTime) -> bool {
        let closed = self.super_menu.err().flatten();
        closed.is_some_and(|at| self.clock.at(now).saturating_duration_since(at) < ONE_PRESS)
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

    /// What the menus go by.
    #[must_use]
    pub fn rules(&self) -> Rules {
        let (administrator, uninstall) = (self.person.administrator, !self.person.guest);
        Rules {
            administrator,
            uninstall,
            settings: self.apps.get(crate::menus::SETTINGS).is_some(),
        }
    }

    /// Whether `screen` has a taskbar, which the person can have on the main
    /// one alone.
    #[must_use]
    pub fn has_bar(&self, screen: ScreenId) -> bool {
        self.settings().taskbar.screens == BarScreens::All || self.main_screen() == Some(screen)
    }

    /// The picture behind the windows of `screen`, as far as `deep` points
    /// from `edge`.
    #[must_use]
    pub fn behind(&self, screen: ScreenId, edge: Edge, deep: u32) -> Behind {
        let shown = self.shown_desktop(screen);
        let strips = self.strips.get(&screen).and_then(|its| {
            shown.and_then(|desktop| its.get(&desktop)).or_else(|| its.get(&EVERY_DESKTOP))
        });
        strips.map_or_else(Behind::default, |strips| strips.under(edge, deep))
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

    /// What the person's folders are called, and where they are.
    #[must_use]
    pub fn home_folders(&self) -> file_kit::places::Places {
        // A home is called as its account is, which is always text.
        file_kit::places::Places::new(self.places.home.to_string_lossy())
    }

    /// What the Super menu shows at `now`.
    #[must_use]
    pub fn super_menu(&self, now: DateTime) -> crate::super_menu::Model {
        crate::super_menu::model(&crate::super_menu::Inputs {
            apps: &self.apps,
            usage: &self.usage,
            settings: &self.settings().super_menu,
            person: &self.person.shown,
            folders: &self.home_folders(),
            language: &self.language,
            administrator: self.person.administrator,
            now: seconds(now),
        })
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
                self.history.windows(&list.windows, self.now);
                self.list = list;
                self.note_open();
            }
            ShellEvent::Key(key) => self.key(key, cx),
            ShellEvent::Copy(copy) => self.copy_told(&copy, cx),
            ShellEvent::Pasted(how) => self.copy_pasted(how),
            ShellEvent::Caret(caret) => self.copies.caret = caret,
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

    /// The keys that reach a taskbar's buttons by their number, and the
    /// person's own. The panels have the others.
    fn key(&mut self, key: ShellKey, cx: &mut ModelCx<Desk>) {
        let how = match key.kind {
            ShellKeyKind::App => Press::Plain,
            ShellKeyKind::NewWindow => Press::Another,
            ShellKeyKind::Own => return self.own_key(key.number, cx),
            _ => return,
        };
        let numbered = |button: &Button| button.number.map(u32::from) == Some(key.number);
        if let Some(button) = self.buttons(key.screen).iter().find(|button| numbered(button)) {
            self.press(button, how, cx);
        }
    }

    /// Starts what the person gave the key at `place` of their own to, from
    /// 1. The window server says why an app that is not there does not start.
    fn own_key(&mut self, place: u32, cx: &mut ModelCx<Desk>) {
        let at = usize::try_from(place).ok().and_then(|place| place.checked_sub(1));
        let own = at.and_then(|at| self.windows.keys().own().get(at)?.clone());
        if let Some(own) = own {
            self.start_app(&own.launcher, own.task, None, How::Person, "", cx);
        }
    }

    fn press(&mut self, button: &Button, how: Press, cx: &mut ModelCx<Desk>) {
        match taskbar::press(button, how) {
            Deed::Start { app, how } => self.start_app(&app, None, None, how, "", cx),
            Deed::Show(window) => cx.ask_shell(ShellRequest::Activate(window)),
            Deed::Minimize(window) => cx.ask_shell(ShellRequest::Minimize(window)),
            Deed::Nothing => {}
        }
    }

    fn start_app(
        &mut self,
        app: &str,
        task: Option<String>,
        // The window server takes it in Phase 26's own version.
        _folder: Option<PathBuf>,
        how: How,
        typed: &str,
        cx: &mut ModelCx<Desk>,
    ) {
        self.launched = self.launched.wrapping_add(1);
        self.launches.insert(self.launched, app.to_owned());
        self.history.starting(app, &self.list.windows, self.now);
        self.usage.opened(app, &self.index.typed(typed), seconds(cx.now()));
        match self.request(app, task, how) {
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
            // The panels open what shows these, and copy.
            Action::Details(_)
            | Action::Uninstall(_)
            | Action::AllApps
            | Action::Search
            | Action::Run
            | Action::CopyTime
            | Action::Edit(..) => Ok(()),
        };
        self.changed(done, cx);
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
        log_all(self.preferences.wrote(change.as_ref()));
        self.changed(done, cx);
        // Another program may have changed the wallpaper meanwhile.
        self.hang(cx);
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
        self.changed(Ok(()), cx);
    }

    /// Removes `bundle`, which bundled does.
    fn remove(&mut self, bundle: String, everyones: bool, data: Data, cx: &mut ModelCx<Desk>) {
        self.removals.remove(&bundle);
        let (socket, id) = (self.places.bundled.clone(), bundle.clone());
        cx.spawn_blocking(
            move || {
                if everyones {
                    uninstall::remove_for_everyone(ELEVATE.as_ref(), &id)
                } else {
                    uninstall::remove(&socket, &id, data)
                }
            },
            move |done| DeskCommand::Removed(bundle, done),
        );
    }

    /// `bundle` was removed, or was not, and why.
    fn removed(&mut self, bundle: String, done: Result<(), Text>, cx: &mut ModelCx<Desk>) {
        match &done {
            Ok(()) => {
                self.removed.push(bundle.clone());
                self.unpin_gone(Vec::new(), cx);
            }
            Err(why) => log::say(&format!("{bundle} was not removed: {}", english(why))),
        }
        self.removals.insert(bundle, done);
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
        self.strips.retain(|id, _| there(id));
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
            let papers: Vec<(u32, Shown)> = iter::once((EVERY_DESKTOP, shown)).chain(own).collect();
            let had = self.hung.get(&screen.id).filter(|(its, _)| *its == scheme);
            let has = |paper: &(u32, Shown)| had.is_some_and(|(_, had)| had.contains(paper));
            // The picture of every desktop takes the place of each one's
            // own, so all are given again when it changes or one is gone.
            let gone = had.is_some_and(|(_, had)| {
                had.iter().any(|(desktop, _)| papers.iter().all(|(its, _)| its != desktop))
            });
            let all = gone || !has(&papers[0]);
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
        for Hung { screen, desktop, still, shown, scheme, picture, strips, failed } in hung {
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
            let its = self.strips.entry(screen).or_default();
            if desktop == EVERY_DESKTOP {
                its.clear();
            }
            its.insert(desktop, strips);
            match picture {
                Ok(picture) => cx.ask_shell(ShellRequest::Wallpaper {
                    screen,
                    desktop,
                    picture,
                    fade_ms: if still || system::accessibility().reduce_motion() {
                        0
                    } else {
                        FADE.as_millis() as u32
                    },
                }),
                Err(why) => {
                    log::say(&format!("the picture behind the windows is not shown: {why}"));
                    self.hung.remove(&screen);
                }
            }
        }
    }

    /// The list of the apps is `bundles`, whole.
    fn listed(&mut self, bundles: Vec<Launcher>, cx: &mut ModelCx<Desk>) {
        let changes = self.join(&bundles);
        self.bundles = Some(bundles);
        let now = seconds(cx.now());
        let gone = self.usage.list(self.apps.all().map(|app| app.launcher.id.as_str()), now);
        self.unpin_gone(gone, cx);
        let there =
            |id: &String| self.apps.all().any(|app| bundle_of(&app.launcher.id) == Some(id));
        self.removed.retain(|id| !there(id));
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
            self.hang(cx);
        }
        // The volume is among the files, and the folder of the person's own
        // launchers is watched with them.
        if self.preferences.own_changed() {
            self.look_at_own(cx);
        }
        cx.run_next(DeskCommand::Look);
        self.wait_on_settings();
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
        let pages = self.places.pages.clone();
        cx.spawn_blocking(move || settings_pages::read(&pages), DeskCommand::Pages);
        self.look_at_own(cx);
        if self.follows != Follows::TheSystem {
            return Ok(());
        }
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

impl Model for Desk {
    type Command = DeskCommand;

    fn start(&self, cx: &mut ModelCx<Desk>) {
        cx.run_next(DeskCommand::Begin);
    }

    fn run(&mut self, command: DeskCommand, cx: &mut ModelCx<Desk>) {
        self.now = self.clock.at(cx.now());
        self.follow_copies(cx.now());
        match command {
            DeskCommand::Begin => {
                self.clock.began = (self.now, cx.now());
                if let Err(why) = self.begin(cx) {
                    log::say(&format!(
                        "the desktop does not follow the apps or the settings: {why}"
                    ));
                }
            }
            DeskCommand::Told(event) => self.told(event, cx),
            DeskCommand::Apps(Ok(list)) => {
                self.apps_listed = true;
                self.listed(list, cx);
            }
            DeskCommand::Apps(Err(why)) => {
                self.apps_listed = true;
                log::say(&why);
            }
            DeskCommand::Pages(Ok(pages)) => {
                self.pages = pages;
                self.index_anew();
            }
            DeskCommand::Pages(Err(why)) => log::say(&why),
            DeskCommand::Icons(made) => {
                self.icons.made(&made);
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
            DeskCommand::Wallpaper(hung) => self.hung(hung, cx),
            DeskCommand::Slides(command) => self.slides_command(command, cx),
            DeskCommand::Look => {
                if let Follows::Nothing(machine) = &self.follows {
                    self.machine = Machine::clone(machine);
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
                    self.press(button, how, cx);
                }
            }
            DeskCommand::Drop { key, from, place, screen } => {
                let (pins, buttons) = (&self.settings().taskbar.pinned, self.buttons(screen));
                if let Some(pins) = taskbar::drop_at(&buttons, &key, from, place, pins) {
                    let done = self.preferences.set_pins(Pins::Taskbar, pins);
                    self.changed(done, cx);
                }
            }
            DeskCommand::Open { app, task, how, typed } => {
                self.start_app(&app, task, None, how, &typed, cx);
            }
            DeskCommand::Show(window) => cx.ask_shell(ShellRequest::Activate(window)),
            DeskCommand::Do(action) => self.act(action, cx),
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
            DeskCommand::Remove { bundle, everyones, data } => {
                self.remove(bundle, everyones, data, cx);
            }
            DeskCommand::Removed(bundle, done) => self.removed(bundle, done, cx),
            DeskCommand::Own(command) => self.own_command(command, cx),
            DeskCommand::Copies(command) => self.copies_command(command, cx),
            DeskCommand::Startup(command) => self.startup_command(command, cx),
            DeskCommand::Done(done) => {
                if let Err(why) = done {
                    self.refused(why);
                }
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
                    move || set_dark(&home, dark).map_err(Text::from),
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
            }
            DeskCommand::Closed(number) if number == self.openings => {
                self.super_menu = Err(Some(self.now));
            }
            DeskCommand::Closed(_) => {}
            DeskCommand::Tray(is) => self.tray_is(is),
        }
        if self.startup.finds() {
            self.sign_in();
        }
        self.write_startup(cx);
        self.follow_slides();
    }

    fn subscriptions(&self) -> Subscriptions<DeskCommand> {
        let starting = self.shows() && self.history.give_up_at().is_some();
        let keep = self.usage.save_at(self.now).map(|due| self.clock.time_of(due));
        let slide = self.slides_due();
        subscriptions![
            shell::events(DeskCommand::Told),
            system::events(|_| DeskCommand::Look),
            self.shows().then(|| every(POLL_EVERY, |_| DeskCommand::Look)),
            starting.then(|| every(FILLS_EVERY, |_| DeskCommand::Starting)),
            (self.startup.waiting() && self.shows())
                .then(|| every(EVERY, |_| DeskCommand::Startup(StartupCommand::Next))),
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
        let strips = Strips::of(&drawn.pixels, size, shown.screen.scale);
        let failed = drawn.failed;
        Hung { screen, desktop, still, shown, scheme, picture, strips, failed }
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
            home: home.to_owned(),
            settings: nowhere.clone(),
            windows: nowhere.clone(),
            launchers: nowhere.clone(),
            pages: nowhere.clone(),
            wallpapers: nowhere.clone(),
            bundled: nowhere.clone(),
            sessiond: nowhere.clone(),
            programs: Vec::new(),
            commands: nowhere,
            runtime: None,
            started: crate::startup::Started { session: 1, server: 1 },
        };
        let shown = crate::super_menu::Person::default();
        let person = Person { uid: 1000, shown, administrator: false, guest: false };
        Desk::new(person, places, Follows::TheSystem)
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
    fn a_press_of_the_super_button_only_closes_the_menu_it_closed() {
        let home = crate::scratch::folder("just-closed");
        let mut desk = desk(&home);
        let now = desk.clock.began.1.plus(Duration::from_secs(60));
        assert!(!desk.just_closed(now), "it never was open");
        desk.super_menu = Err(Some(desk.clock.at(now)));
        assert!(desk.just_closed(now));
        assert!(!desk.just_closed(now.plus(ONE_PRESS)));
        std::fs::remove_dir_all(home).unwrap();
    }
}
