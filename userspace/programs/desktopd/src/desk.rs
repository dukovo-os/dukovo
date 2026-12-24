// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one model behind the panels: what the window server tells, the apps,
//! the person's settings and the machine's state, and what is done with
//! them. A panel reads it to draw itself and sends it what was pressed.

use std::collections::HashMap;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Instant;
use std::{io, thread};

use dukui::prelude::*;
use dukui::shell::{
    self, EVERY_DESKTOP, How, Picture, ScreenId, ShellDesktops, ShellEvent, ShellKey, ShellKeyKind,
    ShellList, ShellLook, ShellRequest, ShellSession,
};
use dukui::{Attributes, ModelCommands, Sender};
use launchers::Launcher;
use settings_file::Change;
use settings_file::desktop::Desktop;
use sysapi::memory::MemoryFile;
use sysapi::poll::{PollFd, poll};
use sysapi::time::monotonic_ns;
use uninstall::{Data, ELEVATE, bundle_of};

use window_protocols::shell::Progress;

use crate::apps::{self, Apps, Follow};
use crate::desktop_icons::edit::Change as IconChange;
use crate::desktop_icons::light::Light;
use crate::desktops::Names;
use crate::files::{self, ATLAS, Folders};
use crate::first_time::{self, Notice};
use crate::icons::{Icons, Made};
use crate::log;
use crate::machine::{AUDIO, Machine, POLL_EVERY};
use crate::menus::{Action, RowAct, Rules};
use crate::person::{Person, Places};
use crate::pictures::{Own, Pictures, Portrait};
use crate::preferences::{Pins, Preferences, set_dark};
use crate::previews::{Previews, Strip};
use crate::search::{self, Index, Results};
use crate::session::{self, Ask};
use crate::taskbar::{self, Button, Deed, History, Press};
use crate::text::{Language, english};
use crate::usage::Usage;
use crate::views::View;
use crate::wallpaper::{self, Painter, Shown};

mod desktop_icons;
mod previews;
mod views;
mod work;

pub use desktop_icons::{DesktopCommand, DesktopItem};
pub use previews::PreviewCommand;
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

/// A picture for a screen, made.
#[derive(Clone, Debug)]
pub struct Hung {
    screen: ScreenId,
    shown: Shown,
    scheme: Scheme,
    picture: Result<Picture, String>,
    /// Where the picture is bright.
    light: Option<Light>,
}

impl PartialEq for Hung {
    fn eq(&self, other: &Hung) -> bool {
        // What is made of the same is the same.
        (self.screen, self.scheme) == (other.screen, other.scheme) && self.shown == other.shown
    }
}

/// What the person is to be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// Something that they asked for was not done, and why.
    Refused(Text),
    /// What there is to know the first time.
    First(Notice),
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
    /// Pictures for the screens were made.
    Wallpaper(Vec<Hung>),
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
    /// Do what a line of a menu asks. What opens a panel is the panels' own
    /// to do.
    Do(Action),
    /// Draw this app's icon large.
    Enlarge(String),
    /// The pins of a list are to be these.
    Pins(Pins, Vec<String>),
    /// The dialog opened that removes the app with this bundle's ID: what
    /// came of one before is not its.
    AsksToRemove(String),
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
    /// Make the volume of this name safe to pull out.
    Eject(String),
    /// The person has read what was said.
    Read,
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
            DeskCommand::Icons(_) => "desk.icons",
            DeskCommand::Portrait(_) => "desk.portrait",
            DeskCommand::Settings => "desk.settings",
            DeskCommand::Folders(_) => "desk.folders",
            DeskCommand::Work(_) => "desk.work",
            DeskCommand::Wallpaper(_) => "desk.wallpaper",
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
            DeskCommand::AsksToRemove(_) => "desk.asks-to-remove",
            DeskCommand::Remove { .. } => "desk.remove",
            DeskCommand::Removed(..) => "desk.removed",
            DeskCommand::Done(_) => "desk.done",
            DeskCommand::Eject(_) => "desk.eject",
            DeskCommand::Read => "desk.read",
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
    /// Those of Atlas's list on the taskbar.
    folders: Folders,
    work: Work,
    apps: Apps,
    index: Index,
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
    hung: HashMap<ScreenId, (Shown, Scheme)>,
    /// Where each screen's picture is bright.
    lights: HashMap<ScreenId, Light>,
    said: Option<Said>,
    /// The bundles that the person removed and that are not there again.
    removed: Vec<String>,
    /// What came of removing a bundle, for the dialog that asked for it. The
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
    escaped: Option<(ScreenId, taskbar::Key)>,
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
        let work = Work::new(person.uid);
        let [favorites, recent] = files::kept_in(&places.home);
        let beside = [Path::new(AUDIO), &favorites, &recent];
        let (mut preferences, wrong) = Preferences::new(places.settings.clone(), personal, &beside);
        log_all(wrong);
        log_all(preferences.trouble());
        let (usage, wrong) = Usage::load(places.home.join(crate::usage::PERSONAL));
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
            folders: Folders::default(),
            work,
            apps: Apps::default(),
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
            lights: HashMap::new(),
            said,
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
        let (system, wrong) = launchers::system(&self.places.launchers);
        log_all(wrong);
        let joined = Apps::join(bundles, &system, &self.language);
        let changes = apps::changes(&self.apps, &joined);
        self.index = Index::new(&joined, &self.language);
        self.apps = joined;
        changes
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

    /// The folders of Atlas's list on the taskbar.
    #[must_use]
    pub fn folders(&self) -> &Folders {
        &self.folders
    }

    /// What the menus go by.
    #[must_use]
    pub fn rules(&self) -> Rules {
        Rules { administrator: self.person.administrator, uninstall: !self.person.guest }
    }

    /// The buttons of the taskbar on `screen`.
    #[must_use]
    pub fn buttons(&self, screen: ScreenId) -> Vec<Button> {
        let shown = |desktops: &&ShellDesktops| desktops.screen == screen;
        let desktop = self.list.desktops.iter().find(shown).map_or(0, |desktops| desktops.shown);
        let inputs = taskbar::Inputs {
            pins: &self.settings().taskbar.pinned,
            apps: &self.apps,
            windows: &self.list.windows,
            history: &self.history,
            work: self.work.share(),
            administrator: self.person.administrator,
        };
        taskbar::buttons(&inputs, screen, desktop)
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
        let since = self.now.saturating_duration_since(self.clock.began.0);
        busy_at(since, system::accessibility().reduce_motion())
    }

    /// Whether a button moves, as a window says that it is busy.
    fn moves(&self) -> bool {
        let busy = |window: &shell::ShellWindow| window.progress.0 == Progress::Busy;
        self.list.windows.iter().any(busy) && !system::accessibility().reduce_motion()
    }

    /// What the Super menu shows at `now`.
    #[must_use]
    pub fn super_menu(&self, now: DateTime) -> crate::super_menu::Model {
        crate::super_menu::model(&crate::super_menu::Inputs {
            apps: &self.apps,
            usage: &self.usage,
            settings: &self.settings().super_menu,
            person: &self.person.shown,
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
                self.view_screens(cx);
                self.name_desktops(cx);
                self.draw_icons(&[], cx);
                self.hang(cx);
            }
            ShellEvent::Session(session) => {
                let shows = self.shows();
                self.session = session;
                if self.shows() && !shows {
                    cx.run_next(DeskCommand::Look);
                }
            }
            ShellEvent::Windows(list) => {
                self.history.windows(&list.windows, self.now);
                self.list = list;
                // Who has a window open has begun, and it would lie over it.
                if !self.list.windows.is_empty()
                    && matches!(self.said, Some(Said::First(Notice::New)))
                {
                    self.read();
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
            // The notifications' model and the taskbar have these.
            ShellEvent::Notifications(_) | ShellEvent::Acting { .. } => {}
            ShellEvent::Launched { token, refused } => {
                let app = self.launches.remove(&token);
                if let (Some(app), Some(why)) = (app, refused) {
                    self.history.failed(&app);
                    self.refused(why.into());
                }
            }
        }
    }

    fn refused(&mut self, why: Text) {
        self.said = Some(Said::Refused(why));
    }

    /// The person read what was said.
    fn read(&mut self) {
        if let Some(Said::First(_)) = self.said.take()
            && let Err(why) = first_time::shown(&self.places.home)
        {
            log::say(&format!("the first notice will show again: {why}"));
        }
    }

    /// The keys that reach a taskbar's buttons by their number, and the one
    /// that opens Atlas. The panels have the others.
    fn key(&mut self, key: ShellKey, cx: &mut ModelCx<Desk>) {
        let how = match key.kind {
            ShellKeyKind::App => Press::Plain,
            ShellKeyKind::NewWindow => Press::Another,
            ShellKeyKind::Files => {
                return self.start_app(ATLAS, None, None, How::Person, "", cx);
            }
            _ => return,
        };
        let numbered = |button: &Button| button.number.map(i32::from) == Some(key.number);
        if let Some(button) = self.buttons(key.screen).iter().find(|button| numbered(button)) {
            self.press(button, how, key.screen, true, cx);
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
            Deed::Previews => self.open_previews(screen, button.key.clone(), keyboard, cx),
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
        self.launched = self.launched.wrapping_add(1);
        self.launches.insert(self.launched, app.to_owned());
        self.history.starting(app, &self.list.windows, self.now);
        self.usage.opened(app, &self.index.typed(typed), seconds(cx.now()));
        cx.ask_shell(ShellRequest::Launch {
            token: self.launched,
            launcher: app.to_owned(),
            task,
            folder,
            how,
        });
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
            // The panels open what shows these.
            Action::Details(_)
            | Action::Uninstall(_)
            | Action::AllApps
            | Action::Search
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
        log_all(self.preferences.wrote(change.as_ref()));
        self.changed(done, cx);
        // The files were read again, with what another wrote meanwhile.
        self.name_desktops(cx);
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
        let icons = self.icon_settings().items.iter().map(|item| &item.launcher);
        let off: Vec<String> =
            icons.filter(|id| gone.contains(id) || removed(id)).cloned().collect();
        if !off.is_empty()
            && let Err(why) = self.preferences.change_icons(IconChange::Remove(off, Vec::new()))
        {
            log::say(&english(&why));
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

    fn ask(&self, ask: Ask, cx: &mut ModelCx<Desk>) -> Result<(), Text> {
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
        self.lights.retain(|id, _| there(id));
        let built_in = Desktop::default();
        let settings = if self.plain { &built_in } else { self.settings() };
        let shown = wallpaper::assign(&settings.wallpaper, &screens);
        let mut wanted = Vec::new();
        for (screen, shown) in self.screens.iter().zip(shown) {
            // Only a picture with a side for each scheme is another then.
            let scheme = match self.look.scheme {
                Scheme::Light if !shown.match_theme => Scheme::Dark,
                scheme => scheme,
            };
            if self.hung.get(&screen.id) != Some(&(shown.clone(), scheme)) {
                wanted.push((screen.id, shown, scheme));
            }
        }
        for (id, shown, scheme) in &wanted {
            self.hung.insert(*id, (shown.clone(), *scheme));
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
        for Hung { screen, shown, scheme, picture, light } in hung {
            // Another may be on its way already.
            if self.hung.get(&screen) != Some(&(shown, scheme)) {
                continue;
            }
            if let Some(light) = light {
                self.lights.insert(screen, light);
            }
            match picture {
                Ok(picture) => cx.ask_shell(ShellRequest::Wallpaper {
                    screen,
                    desktop: EVERY_DESKTOP,
                    picture,
                    fade_ms: if system::accessibility().reduce_motion() {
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
    fn listed(&mut self, bundles: &[Launcher], cx: &mut ModelCx<Desk>) {
        let changes = self.join(bundles);
        let now = seconds(cx.now());
        let gone = self.usage.list(self.apps.all().map(|app| app.launcher.id.as_str()), now);
        self.unpin_gone(gone, cx);
        let there =
            |id: &String| self.apps.all().any(|app| bundle_of(&app.launcher.id) == Some(id));
        self.removed.retain(|id| !there(id));
        self.draw_icons(&changes.updated, cx);
    }

    /// Looks at the settings' files, and has the thread wait on them again.
    fn look_at_settings(&mut self, cx: &mut ModelCx<Desk>) {
        let (other, wrong) = self.preferences.changed(monotonic_ns());
        log_all(wrong);
        log_all(self.preferences.trouble());
        if other {
            self.draw_desktop(cx);
            self.hang(cx);
        }
        if self.preferences.take_edited() {
            self.names.retry();
        }
        self.name_desktops(cx);
        // The volume is among the files, and so are Atlas's folders.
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

impl Model for Desk {
    type Command = DeskCommand;

    fn start(&self, cx: &mut ModelCx<Desk>) {
        cx.run_next(DeskCommand::Begin);
    }

    fn run(&mut self, command: DeskCommand, cx: &mut ModelCx<Desk>) {
        self.now = self.clock.at(cx.now());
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
            DeskCommand::Apps(Ok(list)) => self.listed(&list, cx),
            DeskCommand::Apps(Err(why)) => log::say(&why),
            DeskCommand::Icons(made) => {
                self.icons.made(&made);
                for (app, picture) in self.icons.titles(&made) {
                    cx.ask_shell(ShellRequest::Icon { app, picture });
                }
                log_all(made.failed);
            }
            DeskCommand::Portrait(Ok(portrait)) => self.portrait = Some(portrait),
            DeskCommand::Portrait(Err(why)) => log::say(&why),
            DeskCommand::Settings => self.look_at_settings(cx),
            DeskCommand::Folders(folders) => self.folders = folders,
            DeskCommand::Work(command) => self.work_command(command, cx),
            DeskCommand::Wallpaper(hung) => self.hung(hung, cx),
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
            DeskCommand::Do(action) => self.act(action, cx),
            DeskCommand::Enlarge(id) => {
                if let Some(work) = self.icons.enlarge(&id, &self.places.bundled) {
                    cx.spawn_blocking(|| work.draw(), DeskCommand::Icons);
                }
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
            DeskCommand::Done(done) => {
                if let Err(why) = done {
                    self.refused(why);
                }
            }
            DeskCommand::Eject(name) => {
                let socket = self.places.sessiond.clone();
                cx.spawn_blocking(move || session::eject(&socket, &name), DeskCommand::Done);
            }
            DeskCommand::Read => self.read(),
            DeskCommand::DarkTheme => {
                let (home, dark) = (self.places.home.clone(), !self.dark());
                cx.spawn_blocking(
                    move || set_dark(&home, dark).map_err(Text::from),
                    DeskCommand::Done,
                );
            }
            DeskCommand::Opened(open) => {
                self.openings = open.number;
                self.super_menu = Ok(open);
                // Who opens it knows the way.
                self.read();
            }
            DeskCommand::Closed(number) if number == self.openings => {
                self.super_menu = Err(Some(self.now));
            }
            DeskCommand::Closed(_) => {}
            DeskCommand::View(command) => self.view_command(command, cx),
            DeskCommand::Preview(command) => self.preview_command(command, cx),
            DeskCommand::Desktop(command) => self.desktop_command(command, cx),
        }
    }

    fn subscriptions(&self) -> Subscriptions<DeskCommand> {
        let starting = self.shows() && (self.history.give_up_at().is_some() || self.moves());
        let keep = self.usage.save_at(self.now).map(|due| self.clock.time_of(due));
        let times = [self.previews.due(), self.strip.due()];
        let previews = times.into_iter().flatten().min().map(|due| self.clock.time_of(due));
        let [work, waits, room] = self.work_subscriptions();
        subscriptions![
            work,
            waits,
            room,
            previews.map(|due| at(due, |_| DeskCommand::Preview(PreviewCommand::Due))),
            shell::events(DeskCommand::Told),
            system::events(|_| DeskCommand::Look),
            self.shows().then(|| every(POLL_EVERY, |_| DeskCommand::Look)),
            starting.then(|| every(FILLS_EVERY, |_| DeskCommand::Starting)),
            keep.map(|due| at(due, |_| DeskCommand::Keep).in_background()),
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
fn paint(painter: &mut Painter, wanted: Vec<(ScreenId, Shown, Scheme)>) -> Vec<Hung> {
    let paint = |(screen, shown, scheme): (ScreenId, Shown, Scheme)| {
        let drawn = painter.paint(&shown, scheme);
        log_all(drawn.said);
        let picture = shared(&shown, &drawn.pixels).map_err(|why| why.to_string());
        let (width, height) = (shown.screen.width, shown.screen.height);
        let light = picture.is_ok().then(|| Light::of(&drawn.pixels, width, height));
        Hung { screen, shown, scheme, picture, light }
    };
    wanted.into_iter().map(paint).collect()
}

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
            launchers: nowhere.clone(),
            wallpapers: nowhere.clone(),
            bundled: nowhere.clone(),
            sessiond: nowhere,
            notifyd: None,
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
    fn a_busy_button_moves_in_rounds_and_stands_still_with_reduced_motion() {
        let at = |millis, still| busy_at(Duration::from_millis(millis), still);
        assert_eq!([at(0, false), at(500, false), at(2500, false)], [0.0, 0.25, 0.25]);
        assert_eq!([at(0, true), at(500, true)], [0.5, 0.5]);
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
