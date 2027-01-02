// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's notifications, as notifyd(8) tells them over the connection
//! the window server hands over: what is kept, the settings, who listens,
//! and which banners show and for how much longer.
//!
//! A thread reads the connection and another writes to it, so that the
//! thread that draws never waits. When there is no connection, or it ends,
//! it is asked for again after a second, then after twice as long, up to a
//! minute.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use dukui::image::Image;
use dukui::prelude::*;
use dukui::shell::{self, ShellEvent, ShellRequest, ShellWindow, state};
use dukui::{Attributes, ModelCommands, Sender};
use notifications::{
    Action, Change, Client, Does, Group, Heard, KEPT, Notification, Request, Settings, Show,
    Switch, Told, Urgency,
};
use settings_file::files::Plugged;

use crate::apps::Apps;
use crate::desk::{Desk, DeskCommand};
use crate::desktop_files::DesktopFiles;
use crate::files::{Opens, phones, plugged, room, work};
use crate::log;
use crate::menus::Icon;
use crate::pictures::Portrait;
use crate::preferences::banner_seconds;
use crate::slot::Slot;
use crate::steady::Steady;
use crate::text::english;

/// How many banners show at once, as the design has it.
pub const BANNERS_MOST: usize = 3;

/// How many pictures are held, which is more than a screen shows.
pub const PICTURES_MOST: usize = 32;

/// How many apps that listen are remembered, as many as notifications are.
const LISTENING_MOST: usize = KEPT;

/// The most pixels across a notification's picture is kept at.
const PICTURE_SIDE: u16 = 256;

/// Who says that a picture of the screen was saved: windowd.
const SCREEN_PICTURES: &str = "Pictures of the screen";

/// How long a banner shows whose sender and person did not say.
const SHOWN: Duration = Duration::from_secs(6);

/// How many of the person's requests wait for a connection: more than
/// anyone makes by hand in the minute that the next may take.
const WAITING_MOST: usize = 64;

/// What the numbers have by which the window server is asked about presses,
/// and those of the desktop's other questions do not ([`Desk`]).
const NOTES_OWN: u32 = 1 << 31;

/// The longest wait between two asks for the connection.
const RETRY_MOST: Duration = Duration::from_secs(60);

/// A banner with less than this left goes with the wake that finds it so,
/// rather than asking for one more.
const SOON: Duration = Duration::from_millis(1);

/// Where notifyd's answer to one request is put: done, or why not.
pub type Answer = Slot<Result<(), Text>>;

/// What reaches the model.
#[derive(Clone, Debug, PartialEq)]
pub enum NotesCommand {
    /// Ask for the connection.
    Begin,
    /// The window server told something.
    Told(ShellEvent),
    /// The connection with this number told something.
    Heard(u64, Heard),
    /// The seconds the person has a banner show for, if they said so.
    Seconds(Option<u32>),
    /// The connection with this number ended.
    Ended(u64),
    /// Ask notifyd.
    Ask(Request),
    /// The person pressed this notification or the button of this name, and a
    /// window of its sender's may come in front for it.
    Press(u64, String),
    /// Ask notifyd, and put there what it answers, or why it cannot be asked.
    AskFor(Request, Answer),
    /// Time passed.
    Tick,
    /// The system told of a change.
    System(SystemEvent),
    /// The pointer or the keyboard is in the banner of this notification, or
    /// no longer.
    Held(u64, bool),
    /// The person put the banner of this notification away.
    Away(u64),
    /// The center opened.
    CenterOpened(WindowId),
    /// It closed.
    CenterClosed(WindowId),
    /// These show in the center and have a picture.
    Want(Vec<u64>),
    /// A picture was decoded, or was not, and why.
    Picture(u64, Result<Portrait, String>),
}

impl Commands for NotesCommand {
    fn id(&self) -> &'static str {
        match self {
            NotesCommand::Begin => "notes.begin",
            NotesCommand::Told(_) => "notes.told",
            NotesCommand::Heard(..) => "notes.heard",
            NotesCommand::Seconds(_) => "notes.seconds",
            NotesCommand::Ended(_) => "notes.ended",
            NotesCommand::Ask(_) => "notes.ask",
            NotesCommand::Press(..) => "notes.press",
            NotesCommand::AskFor(..) => "notes.ask-for",
            NotesCommand::Tick => "notes.tick",
            NotesCommand::System(_) => "notes.system",
            NotesCommand::Held(..) => "notes.held",
            NotesCommand::Away(_) => "notes.away",
            NotesCommand::CenterOpened(_) => "notes.center-opened",
            NotesCommand::CenterClosed(_) => "notes.center-closed",
            NotesCommand::Want(_) => "notes.want",
            NotesCommand::Picture(..) => "notes.picture",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for NotesCommand {
    type Model = Notes;
}

/// A banner that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Banner {
    /// The notification's number; 0 for the desktop's own word that do not
    /// disturb is over.
    pub id: u64,
    /// How much longer it shows; none until it is answered.
    pub left: Option<Duration>,
}

/// What a press on a notification, or on a button of one, asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// What notifyd is told, if anything.
    pub request: Option<Request>,
    /// What the desktop does by itself.
    pub does: Option<Does>,
    /// The launcher to start.
    pub start: Option<String>,
    /// Whether the sender hears of it, and may bring a window of its own in
    /// front.
    pub comes: bool,
    /// The window to bring forward.
    pub raise: Option<u64>,
}

/// The notifications and what shows of them.
#[derive(Debug, Default)]
pub struct Notes {
    /// The kept ones, the newest first.
    kept: Vec<Notification>,
    /// Those told before [`Told::Ready`], which then take the place of
    /// `kept` at once.
    loading: Option<Vec<Notification>>,
    settings: Settings,
    listening: Vec<String>,
    /// The banners, the newest first.
    banners: Vec<Banner>,
    /// How many came while do not disturb was on, until a banner says so.
    missed: u32,
    /// The requests go to the thread that writes.
    link: Option<mpsc::Sender<Request>>,
    /// What notifyd was asked on this connection and has not answered. It
    /// answers each request in its turn: a picture's with the picture, every
    /// other with "done" or an error. One that somebody waits for has them
    /// beside it.
    unanswered: VecDeque<Option<(Request, Answer)>>,
    /// The presses that wait for the token of their app's window, by the
    /// number that the window server was asked for it under.
    pressed: HashMap<u32, Request>,
    /// The last of these numbers.
    press: u32,
    /// What the person asked while there was no connection.
    waiting: Vec<Request>,
    /// Which connection this is, so that an old one is not heard.
    number: u64,
    /// How long until the next ask, once one failed.
    retry: Duration,
    retry_at: Option<DateTime>,
    /// The window server's settings files, for the time a banner shows.
    windows: Vec<PathBuf>,
    /// The notifyd to go to, in place of the window server's connection.
    notifyd: Option<PathBuf>,
    /// The seconds they say.
    seconds: Option<u32>,
    /// Whether the person may update the computer.
    updates: bool,
    /// The pictures decoded, and those asked for, which are none yet.
    pictures: HashMap<u64, Option<Portrait>>,
    /// The order in which the pictures were asked for.
    asked: Vec<u64>,
    /// The center, while it is open.
    center: Option<WindowId>,
    /// When it closed last.
    closed: Option<Instant>,
    /// The banners that the pointer or the keyboard is in.
    held: Vec<u64>,
    /// Since when the time of the banners runs, if it does.
    ticked: Option<Instant>,
    /// When the first of them is over, on the wall clock, for the timer.
    due: Option<DateTime>,
    /// The clock that the spans are measured on.
    pub(crate) steady: Steady,
    /// The reminders that passed while the person was away, until the
    /// center shows them or is cleared.
    passed: u32,
    front: bool,
    locked: bool,
    full_screen: bool,
    /// What notifyd was told last of a window that fills a screen, on this
    /// connection.
    told_full: Option<bool>,
}

impl Notes {
    /// No notification yet, for a person whose window server's settings are
    /// in `windows`, the system's before theirs, and who may update the
    /// computer if `updates`. They are told by the notifyd at the socket
    /// `notifyd`, or else over the connection the window server hands over.
    #[must_use]
    pub fn new(windows: Vec<PathBuf>, updates: bool, notifyd: Option<PathBuf>) -> Notes {
        Notes { windows, updates, notifyd, ..Notes::default() }
    }

    /// The kept notifications, the newest first.
    #[must_use]
    pub fn kept(&self) -> &[Notification] {
        &self.kept
    }

    /// The one with the number `id`.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&Notification> {
        self.kept.iter().find(|note| note.id == id)
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The banners, the newest first: none while the center is open.
    #[must_use]
    pub fn banners(&self) -> &[Banner] {
        if self.center().is_some() { &[] } else { &self.banners }
    }

    /// How many came while do not disturb was on, for the banner that says
    /// so.
    #[must_use]
    pub fn missed(&self) -> u32 {
        self.missed
    }

    /// How many reminders passed while the person was away, for the line
    /// in the center that says so.
    #[must_use]
    pub fn passed(&self) -> u32 {
        self.passed
    }

    /// Whether do not disturb is on.
    #[must_use]
    pub fn quiet(&self) -> bool {
        self.settings.do_not_disturb.now.is_some()
    }

    /// How many the person has not seen.
    #[must_use]
    pub fn unseen(&self) -> usize {
        self.kept.iter().filter(|note| !note.seen).count()
    }

    /// The center, while it is open. One whose screen went says nothing of
    /// its end.
    #[must_use]
    pub fn center(&self) -> Option<WindowId> {
        self.center.filter(|window| system::window_is_open(*window))
    }

    /// Whether the center has just closed, by the press that now
    /// asks to open it.
    #[must_use]
    pub fn just_closed(&self) -> bool {
        let now = self.steady.now();
        let since = |at| now.saturating_duration_since(at);
        self.closed.is_some_and(|at| since(at) < Duration::from_millis(100))
    }

    /// The picture of the notification `id`, once it is decoded.
    #[must_use]
    pub fn picture(&self, id: u64) -> Option<&Image> {
        self.pictures.get(&id)?.as_ref().map(|portrait| &portrait.0)
    }

    /// The launcher of the app that sent `note`: a bundle's, or the
    /// system's own of the program that the person runs.
    #[must_use]
    pub fn launcher<'a>(note: &Notification, apps: &'a Apps) -> Option<&'a str> {
        let mut all = apps.all();
        let app = match note.group() {
            Group::App(said) => all.find(|app| {
                !app.launcher.added && app.launcher.said_bundle().as_ref() == Some(&said)
            }),
            Group::Program(name) => apps.get(&name).filter(|app| app.systems),
            Group::System => None,
        };
        app.map(|app| app.launcher.id.as_str())
    }

    /// The name that `note` shows it is from. The system's programs say what
    /// they go by, such as "USB"; what any other says of itself stands after
    /// its own name.
    #[must_use]
    pub fn sender(note: &Notification, apps: &Apps) -> String {
        if let Some(app) = Notes::launcher(note, apps).and_then(|id| apps.get(id)) {
            return app.launcher.name.clone();
        }
        match &note.app {
            Some(app) if note.group() == Group::System => app.clone(),
            _ => note.from(),
        }
    }

    /// The icon beside that name; none for a program that is no app.
    #[must_use]
    pub fn icon(note: &Notification, apps: &Apps) -> Option<Icon> {
        if let Some(app) = Notes::launcher(note, apps) {
            return Some(Icon::App(app.to_owned()));
        }
        if note.group() != Group::System {
            return None;
        }
        let key = note.key.as_deref().unwrap_or_default();
        Some(Icon::Set(match note.app.as_deref().unwrap_or(&note.name) {
            // A stick that is still in use, which is ejected again.
            "USB" if key.starts_with("eject/") && !note.actions.is_empty() => "dialog-warning",
            "USB" | "volumed" => "drive-removable-media-usb",
            plugged::DISC => "media-optical",
            "Updates" | "updated" => "system-software-update",
            "Family" => "system-users",
            "Battery" => "battery",
            work::APP => "folder-copy",
            phones::PHONE => "phone",
            phones::CAMERA | SCREEN_PICTURES => "camera-photo",
            phones::PLAYER => "music",
            room::APP => "drive-harddisk-solidstate",
            _ if note.urgency == Urgency::Critical => "dialog-warning",
            _ => "dialog-information",
        }))
    }

    /// What tells the senders apart that show under a name of their own:
    /// each app, and of the system's programs each by itself, though the
    /// person chooses about all of these at once.
    #[must_use]
    pub fn sender_key(note: &Notification) -> String {
        let group = note.group();
        match (&group, &note.app) {
            (Group::System, app) => format!("{group}/{}", app.as_ref().unwrap_or(&note.name)),
            _ => group.to_string(),
        }
    }

    /// All that are kept of the sender of `note`.
    #[must_use]
    pub fn of_sender(&self, note: &Notification) -> Vec<u64> {
        let key = Notes::sender_key(note);
        let its = self.kept.iter().filter(|other| Notes::sender_key(other) == key);
        its.map(|other| other.id).collect()
    }

    /// How the notifications of the sender of `note` show.
    #[must_use]
    pub fn shows(&self, note: &Notification) -> Show {
        self.settings.apps.get(&note.group()).and_then(|app| app.show).unwrap_or(Show::Banner)
    }

    /// The newest window of the sender of `note`.
    fn window(note: &Notification, apps: &Apps, windows: &[ShellWindow]) -> Option<u64> {
        let said = |id: &str| apps.get(id)?.launcher.said_bundle();
        let its = |window: &&ShellWindow| match &note.bundle {
            Some(bundle) => window.launcher.as_deref().and_then(said).as_ref() == Some(bundle),
            None => window.program == note.name,
        };
        windows.iter().filter(its).max_by_key(|window| window.used).map(|window| window.id)
    }

    /// Whether what the notification `id` tells of takes a restart: it can
    /// be put off to the night.
    #[must_use]
    pub fn restarts(&self, id: u64) -> bool {
        let tonight = |action: &Action| action.does == Some(Does::UpdateTonight);
        self.get(id).is_some_and(|note| note.actions.iter().any(tonight))
    }

    /// `note` as this person is shown it: without the buttons that update
    /// the computer, unless they are an administrator.
    fn shown_to(&self, mut note: Notification) -> Notification {
        if !self.updates {
            let updates = |action: &mut Action| {
                matches!(action.does, Some(Does::UpdateNow | Does::UpdateTonight))
            };
            let taken: Vec<Action> = note.actions.extract_if(.., updates).collect();
            // A press on it asks for no more than its buttons do.
            note.open = note.open.filter(|open| taken.iter().all(|action| action.id != *open));
        }
        note
    }

    /// What a press on the notification `id` asks for: on the button
    /// `action`, or on the notification itself.
    #[must_use]
    pub fn plan(
        &self,
        id: u64,
        action: Option<&str>,
        apps: &Apps,
        windows: &[ShellWindow],
    ) -> Option<Plan> {
        let note = self.get(id)?;
        let action = action.or(note.open.as_deref());
        let mut plan = Plan { request: None, does: None, start: None, comes: false, raise: None };
        let Some(action) = action else {
            // One of work that was cut off, which has two answers.
            let is_work = note.key.as_ref().is_some_and(|key| key.starts_with(work::KEY));
            if note.group() == Group::System && is_work {
                plan.does = Some(Does::ShowWork);
                return Some(plan);
            }
            plan.raise = Notes::window(note, apps, windows);
            if plan.raise.is_none() {
                plan.start = Notes::launcher(note, apps).map(str::to_owned);
            }
            plan.request = Some(Request::Clear { ids: vec![id] });
            return Some(plan);
        };
        let found = note.actions.iter().find(|of| of.id == action);
        plan.does = found.and_then(|of| of.does.clone());
        let action = Some(action.to_owned());
        plan.request = Some(Request::Press { id, action, activation: None });
        // An app that does not listen is started by the person's own press:
        // notifyd keeps the answer until it does.
        let listens =
            note.bundle.as_ref().is_none_or(|bundle| self.listening.iter().any(|l| l == bundle));
        plan.comes = plan.does.is_none() && listens;
        if plan.does.is_none() && !listens {
            plan.start = Notes::launcher(note, apps).map(str::to_owned);
        }
        Some(plan)
    }

    /// Takes in what a connection told, at `now`, where a banner shows for
    /// `shown` unless its sender said how long. Returns what the screen
    /// reader is to say, and the pictures to ask for.
    pub fn hear(&mut self, heard: Heard, shown: Duration) -> (Vec<ShellRequest>, Vec<u64>) {
        let (mut says, mut wants) = (Vec::new(), Vec::new());
        match heard.told {
            Told::Settings(settings) => self.settings = *settings,
            Told::Listening(mut apps) => {
                apps.truncate(LISTENING_MOST);
                self.listening = apps;
            }
            Told::Notification(note) => {
                let note = self.shown_to(*note);
                match &mut self.loading {
                    Some(loading) => keep(loading, note),
                    None => self.came(note, shown, &mut says, &mut wants),
                }
            }
            Told::Ready => {
                if let Some(loading) = self.loading.take() {
                    self.kept = loading;
                    let kept = &self.kept;
                    self.banners.retain(|b| b.id == 0 || kept.iter().any(|n| n.id == b.id));
                }
            }
            Told::Gone(ids) => self.gone(&ids),
            Told::QuietOver(count) if count > 0 => {
                self.missed = count;
                self.show(0, Some(shown));
                says.push(ShellRequest::Say(english(&t!("quiet-over", count = count))));
            }
            Told::Missed(count) => self.passed = self.passed.saturating_add(count),
            Told::Picture { id, .. } if heard.picture.is_empty() => {
                self.pictures.remove(&id);
            }
            _ => {}
        }
        (says, wants)
    }

    /// What comes now of something that was plugged in, for which the person
    /// chose `chosen`. Nothing opens while they are away, behind a locked
    /// screen or over a window that fills it: they are told instead.
    #[must_use]
    pub fn now_for(&self, chosen: Plugged) -> Plugged {
        let is_free = self.front && !self.locked && !self.full_screen;
        match chosen {
            Plugged::Open | Plugged::Photos if !is_free => Plugged::Notice,
            chosen => chosen,
        }
    }

    /// Whether `told` is of a drive that was plugged in which the person
    /// wants not to be told of. It is taken back then, and Atlas opens the
    /// drive if they chose that.
    fn is_taken_back(&mut self, told: &Told, cx: &mut ModelCx<Notes>) -> bool {
        let Told::Notification(note) = told else { return false };
        let ready = {
            let files = Shared::<DesktopFiles>::of_app();
            plugged::ready(note, &files.get().settings().get().drives)
                .map(|(place, chosen)| (place.to_owned(), self.now_for(chosen)))
        };
        let Some((place, now)) = ready.filter(|_| self.loading.is_none()) else { return false };
        match now {
            Plugged::Notice | Plugged::Photos => return false,
            Plugged::Open => {
                let opens = Opens::Folder(place.into());
                cx.send(&Shared::<Desk>::of_app(), DeskCommand::OpenByItself(opens));
            }
            Plugged::Nothing => {}
        }
        self.ask(Request::Clear { ids: vec![note.id] });
        true
    }

    fn came(
        &mut self,
        note: Notification,
        shown: Duration,
        says: &mut Vec<ShellRequest>,
        wants: &mut Vec<u64>,
    ) {
        let (id, banner) = (note.id, note.banner);
        let urgent = note.urgency == Urgency::Critical;
        let seconds = if note.timed { patient(u64::from(note.seconds)) } else { shown };
        let endless = urgent || note.seconds == 0;
        let words = (!note.body.is_empty()).then(|| format!("{}. {}", note.title, note.body));
        let words = words.unwrap_or_else(|| note.title.clone());
        let pictured = note.picture.is_some();
        // Its picture may be another one.
        self.pictures.remove(&id);
        keep(&mut self.kept, note);
        let in_center = self.center().is_some();
        let shows = banner && !in_center;
        if shows {
            let new = !self.banners.iter().any(|b| b.id == id);
            self.show(id, (!endless).then_some(seconds));
            if new {
                let say = if urgent { ShellRequest::SayNow } else { ShellRequest::Say };
                says.push(say(words));
            }
        }
        if pictured && (shows || in_center) {
            wants.push(id);
        }
    }

    /// Puts the banner of `id` in front. Of too many the oldest goes, but
    /// one that the person is in, or that waits for an answer, only where
    /// there is no other.
    fn show(&mut self, id: u64, left: Option<Duration>) {
        self.banners.retain(|banner| banner.id != id);
        self.banners.insert(0, Banner { id, left });
        while self.banners.len() > BANNERS_MOST {
            let free = |b: &Banner| b.left.is_some() && !self.held.contains(&b.id);
            let oldest = self.banners.iter().rposition(free).filter(|&at| at > 0);
            self.banners.remove(oldest.unwrap_or(self.banners.len() - 1));
        }
    }

    fn gone(&mut self, ids: &[u64]) {
        self.kept.retain(|note| !ids.contains(&note.id));
        self.banners.retain(|banner| !ids.contains(&banner.id));
        self.pictures.retain(|id, _| !ids.contains(id));
        if let Some(loading) = &mut self.loading {
            loading.retain(|note| !ids.contains(&note.id));
        }
    }

    /// What shows of `request` before notifyd answers.
    pub fn asked(&mut self, request: &Request) {
        match request {
            Request::Press { id, .. } | Request::Reply { id, .. } => self.gone(&[*id]),
            Request::Clear { ids } => self.gone(ids),
            Request::ClearAll => {
                self.passed = 0;
                let ids = self.done();
                self.gone(&ids);
            }
            Request::Seen => self.kept.iter_mut().for_each(|note| note.seen = true),
            Request::Set { change: Change::Show { app, show } } => {
                let asked = self.kept.iter_mut().filter(|note| note.group() == *app);
                asked.for_each(|note| note.asks = false);
                self.settings.apps.entry(app.clone()).or_default().show = Some(*show);
                if *show != Show::Banner {
                    let kept = &self.kept;
                    self.banners.retain(|b| {
                        kept.iter().all(|note| note.id != b.id || note.group() != *app)
                    });
                }
            }
            _ => {}
        }
    }

    /// Counts `passed` off the banners' time, unless they are held.
    pub fn pass(&mut self, passed: Duration) {
        if !self.held.is_empty() {
            return;
        }
        self.banners.retain_mut(|banner| match &mut banner.left {
            None => true,
            Some(left) => {
                *left = left.saturating_sub(passed);
                *left >= SOON
            }
        });
    }

    /// How long until the first banner is over.
    fn next_over(&self) -> Option<Duration> {
        self.banners.iter().filter_map(|banner| banner.left).min()
    }

    /// Counts off the banners the time that ran since the last command.
    fn count_off(&mut self) {
        if let Some(since) = self.ticked.take() {
            self.pass(self.steady.now().saturating_duration_since(since));
        }
    }

    /// Has the time of the banners run from here on, if it is to, and sets
    /// the timer at `wall` for the first of them that is over.
    fn wake(&mut self, wall: DateTime) {
        let left = self.next_over().filter(|_| self.counts());
        self.ticked = left.map(|_| self.steady.now());
        self.due = left.map(|left| wall.plus(left));
    }

    /// Whether a banner's time runs.
    fn counts(&self) -> bool {
        self.held.is_empty()
            && self.center().is_none()
            && self.banners.iter().any(|b| b.left.is_some())
    }

    /// The pictures of `ids` that are not there nor asked for, of which no
    /// more than [`PICTURES_MOST`] are held.
    pub fn wanted(&mut self, ids: &[u64]) -> Vec<u64> {
        let mut wanted = Vec::new();
        for &id in ids.iter().take(PICTURES_MOST) {
            let pictured = self.get(id).is_some_and(|note| note.picture.is_some());
            if !pictured || self.pictures.contains_key(&id) {
                continue;
            }
            self.asked.retain(|asked| self.pictures.contains_key(asked));
            while self.asked.len() >= PICTURES_MOST {
                self.pictures.remove(&self.asked.remove(0));
            }
            self.asked.push(id);
            self.pictures.insert(id, None);
            wanted.push(id);
        }
        wanted
    }

    /// Uses `connection`, and has `heard` told what comes of it.
    fn link(&mut self, connection: OwnedFd, sender: Sender<NotesCommand>) -> io::Result<()> {
        let mut client = Client::new(UnixStream::from(connection))?;
        let writer = client.another()?;
        let (requests, asked) = mpsc::channel::<Request>();
        self.number += 1;
        let number = self.number;
        thread::Builder::new().name("notes-write".into()).spawn(move || {
            for request in asked {
                if let Err(why) = writer.ask(&request, &[]) {
                    log::say(&format!("notifyd was not asked: {why}"));
                    return;
                }
            }
        })?;
        let windows = self.windows.clone();
        thread::Builder::new().name("notes-read".into()).spawn(move || {
            loop {
                match client.read(None) {
                    Ok(Some(heard)) => {
                        // Read here, as a disk may keep the reader waiting.
                        if matches!(&heard.told, Told::QuietOver(_))
                            || matches!(&heard.told, Told::Notification(note) if note.banner)
                        {
                            sender.send(NotesCommand::Seconds(banner_seconds(&windows)));
                        }
                        if !sender.send(NotesCommand::Heard(number, heard)) {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(why) => {
                        log::say(&format!("the connection to notifyd ended: {why}"));
                        sender.send(NotesCommand::Ended(number));
                        return;
                    }
                }
            }
        })?;
        self.give_up();
        self.link = Some(requests);
        self.loading = Some(Vec::new());
        self.told_full = None;
        for request in std::mem::take(&mut self.waiting) {
            self.ask(request);
        }
        Ok(())
    }

    fn ask(&mut self, request: Request) {
        if let Some(link) = &self.link {
            // A connection that ended is asked for again by its reader.
            let _ = link.send(request);
            self.unanswered.push_back(None);
        }
    }

    /// Asks notifyd for `request`, whose answer goes to `slot`. Nothing shows of
    /// it before that, and nothing waits for a connection: whoever asks hears
    /// that it did not happen.
    fn ask_for(&mut self, request: Request, slot: Answer) {
        match &self.link {
            Some(link) if link.send(request.clone()).is_ok() => {
                self.unanswered.push_back(Some((request, slot)));
            }
            _ => slot.fill(Err(t!("notes-not-there"))),
        }
    }

    /// Takes in `told`, if it answers the request whose turn it is.
    fn answered(&mut self, told: &Told) {
        let answer = match told {
            Told::Done | Told::Picture { .. } => Ok(()),
            Told::Error(why) => Err(t!("notes-refused", why = Text::data(why))),
            _ => return,
        };
        let Some(Some((request, slot))) = self.unanswered.pop_front() else { return };
        if answer.is_ok() {
            self.asked(&request);
        }
        slot.fill(answer);
    }

    /// Asks what the person did, which waits for the next connection while
    /// there is none: a reply that was written is not lost.
    fn ask_or_wait(&mut self, request: Request) {
        // What comes by then is not among what the person cleared.
        let request = match request {
            Request::ClearAll if self.link.is_none() => Request::Clear { ids: self.done() },
            request => request,
        };
        self.asked(&request);
        if self.link.is_some() {
            self.ask(request);
        } else if self.waiting.len() < WAITING_MOST {
            self.waiting.push(request);
        }
    }

    /// Those that "Clear all" clears: what is still under way stays.
    fn done(&self) -> Vec<u64> {
        self.kept.iter().filter(|note| note.progress.is_none()).map(|note| note.id).collect()
    }

    /// Nothing answers any more what was asked on the last connection.
    fn give_up(&mut self) {
        for (_, slot) in self.unanswered.drain(..).flatten() {
            slot.fill(Err(t!("notes-no-answer")));
        }
    }

    /// Lets the connection go, and asks for another after a while.
    fn lost(&mut self, cx: &mut ModelCx<Notes>) {
        self.link = None;
        self.give_up();
        self.loading = None;
        self.number += 1;
        self.retry = (self.retry * 2).clamp(Duration::from_secs(1), RETRY_MOST);
        self.retry_at = Some(cx.now().plus(self.retry));
    }

    /// Follows the notifications over `connection`.
    fn follow(&mut self, connection: OwnedFd, cx: &mut ModelCx<Notes>) {
        if let Err(why) = self.link(connection, cx.sender()) {
            log::say(&format!("the notifications are not followed: {why}"));
            self.lost(cx);
        }
    }

    fn told(&mut self, event: ShellEvent, cx: &mut ModelCx<Notes>) {
        match event {
            ShellEvent::Notifications(Some(handed)) => {
                if let Some(connection) = handed.take() {
                    self.follow(connection, cx);
                }
            }
            ShellEvent::Notifications(None) => self.lost(cx),
            ShellEvent::OpensFor { token, activation: given, .. } => {
                let Some(mut press) = self.pressed.remove(&token) else { return };
                if let Request::Press { activation, .. } = &mut press {
                    *activation = Some(given).filter(|given| !given.is_empty());
                }
                self.ask_or_wait(press);
            }
            ShellEvent::Session(session) => {
                (self.front, self.locked) = (session.front, session.locked);
                self.tell_full_screen();
            }
            ShellEvent::Windows(list) => {
                let full = list.windows.iter().any(|window| {
                    let shown = list
                        .desktops
                        .iter()
                        .any(|d| Some(d.screen) == window.screen && d.shown == window.desktop);
                    window.is(state::FULLSCREEN)
                        && !window.is(state::MINIMIZED)
                        && (shown || list.desktops.is_empty())
                });
                self.fills(full);
            }
            _ => {}
        }
    }

    /// Takes in whether a window fills a screen. Which notification then
    /// shows as a banner is notifyd's word; of those that are up, only the
    /// critical ones stay, where the person has that switched on.
    pub fn fills(&mut self, full: bool) {
        if full == self.full_screen {
            return;
        }
        self.full_screen = full;
        if full && self.settings.do_not_disturb.full_screen {
            let critical =
                |b: &Banner| self.get(b.id).is_some_and(|n| n.urgency == Urgency::Critical);
            let kept: Vec<Banner> = self.banners.iter().copied().filter(critical).collect();
            self.banners = kept;
        }
        self.tell_full_screen();
    }

    /// Tells notifyd whether a window fills a screen, if it was told
    /// otherwise and the person is at this session.
    fn tell_full_screen(&mut self) {
        let ready = self.link.is_some() && self.loading.is_none();
        if self.front && ready && self.told_full != Some(self.full_screen) {
            self.told_full = Some(self.full_screen);
            self.ask(Request::FullScreen { on: self.full_screen });
        }
    }

    /// The person has all before them.
    fn see(&mut self) {
        self.asked(&Request::Seen);
        self.ask(Request::Seen);
    }

    fn fetch(&mut self, ids: &[u64]) {
        for id in self.wanted(ids) {
            self.ask(Request::Picture { id });
        }
    }
}

/// Puts `note` in front of `list`, in place of the one with its number.
fn keep(list: &mut Vec<Notification>, note: Notification) {
    list.retain(|old| old.id != note.id);
    list.insert(0, note);
    list.truncate(KEPT);
}

/// How long a banner shows whose sender did not say, for a person who set
/// `setting` seconds, grown with their text size and their wish for more
/// time.
#[must_use]
pub fn shown_for(setting: Option<u32>) -> Duration {
    patient(setting.map_or(SHOWN.as_secs(), u64::from))
}

/// `seconds`, grown with the person's text size and their wish for more
/// time.
fn patient(seconds: u64) -> Duration {
    let accessibility = system::accessibility();
    let base = accessibility.timeout(Duration::from_secs(seconds));
    base.mul_f64(accessibility.text_size().max(1.0))
}

/// Whether do not disturb is on.
#[must_use]
pub fn do_not_disturb<T: Component>(_cx: &mut Cx<T>) -> bool {
    Shared::<Notes>::of_app().get().quiet()
}

/// Turns do not disturb on or off.
pub fn set_do_not_disturb<T: Component>(cx: &mut Cx<T>, switch: Switch) {
    let change = Change::DoNotDisturb(switch);
    cx.send(&Shared::<Notes>::of_app(), NotesCommand::Ask(Request::Set { change }));
}

/// The choice about `app` as a request.
#[must_use]
pub fn choose(app: Group, show: Show) -> Request {
    Request::Set { change: Change::Show { app, show } }
}

impl Notes {
    /// Does what `command` asks, but for what each command does of the
    /// banners' time.
    fn take_in(&mut self, command: NotesCommand, cx: &mut ModelCx<Notes>) {
        match command {
            NotesCommand::Begin => {
                self.retry_at = None;
                if self.link.is_some() {
                    return;
                }
                match self.notifyd.as_deref().map(sysapi::net::connect_now) {
                    None => cx.ask_shell(ShellRequest::Notifications),
                    Some(Ok(connection)) => self.follow(connection.into(), cx),
                    Some(Err(_)) => self.lost(cx),
                }
            }
            NotesCommand::Told(event) => self.told(event, cx),
            NotesCommand::Heard(number, heard) if number == self.number => {
                self.retry = Duration::ZERO;
                self.answered(&heard.told);
                if let Told::Picture { id, .. } = heard.told
                    && !heard.picture.is_empty()
                    && self.pictures.contains_key(&id)
                {
                    let bytes = heard.picture;
                    cx.spawn_blocking(
                        move || {
                            Image::decode_within(&bytes, PICTURE_SIDE, PICTURE_SIDE)
                                .map(Portrait)
                                .map_err(|why| why.to_string())
                        },
                        move |picture| NotesCommand::Picture(id, picture),
                    );
                    return;
                }
                if self.is_taken_back(&heard.told, cx) {
                    return;
                }
                let came = matches!(heard.told, Told::Notification(_) | Told::Ready);
                let (says, wants) = self.hear(heard, shown_for(self.seconds));
                // What comes into the open center is seen there.
                if came && self.loading.is_none() && self.center().is_some() {
                    self.see();
                }
                says.into_iter().for_each(|says| cx.ask_shell(says));
                self.fetch(&wants);
                self.tell_full_screen();
            }
            NotesCommand::Heard(..) => {}
            NotesCommand::Seconds(seconds) => self.seconds = seconds,
            NotesCommand::Ended(number) => {
                if number == self.number {
                    self.lost(cx);
                }
            }
            NotesCommand::Ask(request) => self.ask_or_wait(request),
            NotesCommand::Press(id, action) => {
                let press = Request::Press { id, action: Some(action), activation: None };
                self.asked(&press);
                // The desktop's own numbers count up from one.
                self.press = self.press.wrapping_add(1) | NOTES_OWN;
                self.pressed.insert(self.press, press);
                // Any program of the person's may call itself what an app of
                // the system's is called, and is not to be taken for it.
                let launcher = String::new();
                cx.ask_shell(ShellRequest::OpenHere { token: self.press, launcher });
            }
            NotesCommand::AskFor(request, slot) => self.ask_for(request, slot),
            // The time was counted off above.
            NotesCommand::Tick => {}
            // The timer of a retry is one of the wall clock.
            NotesCommand::System(SystemEvent::ClockChanged) => {
                self.retry_at = self.retry_at.map(|_| cx.now().plus(self.retry));
            }
            NotesCommand::System(_) => {}
            NotesCommand::Held(id, held) => {
                self.held.retain(|other| *other != id);
                if held {
                    self.held.push(id);
                }
            }
            NotesCommand::Away(id) => self.banners.retain(|banner| banner.id != id),
            NotesCommand::CenterOpened(window) => {
                self.center = Some(window);
                self.banners.clear();
                self.see();
            }
            NotesCommand::CenterClosed(window) => {
                if self.center == Some(window) {
                    self.center = None;
                    self.passed = 0;
                    self.closed = Some(self.steady.now());
                }
            }
            NotesCommand::Want(ids) => self.fetch(&ids),
            NotesCommand::Picture(id, picture) => match picture {
                Ok(picture) => {
                    if let Some(held) = self.pictures.get_mut(&id) {
                        *held = Some(picture);
                    }
                }
                Err(why) => log::say(&format!("a notification's picture: {why}")),
            },
        }
    }
}

impl Model for Notes {
    type Command = NotesCommand;

    fn start(&self, cx: &mut ModelCx<Notes>) {
        cx.run_next(NotesCommand::Begin);
    }

    fn run(&mut self, command: NotesCommand, cx: &mut ModelCx<Notes>) {
        self.count_off();
        self.take_in(command, cx);
        // A banner that went never says that the person left it.
        self.held.retain(|id| self.banners.iter().any(|banner| banner.id == *id));
        self.wake(cx.now());
    }

    fn subscriptions(&self) -> Subscriptions<NotesCommand> {
        subscriptions![
            shell::events(NotesCommand::Told),
            self.due.map(|due| at(due, |_| NotesCommand::Tick)),
            system::events(NotesCommand::System),
            self.retry_at.map(|due| at(due, |_| NotesCommand::Begin).in_background()),
        ]
    }
}

#[cfg(test)]
mod tests;
