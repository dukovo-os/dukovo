// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can ask of the desktop (ADR 1271): the windows, desktops
//! and apps, the quick settings and the notifications.
//!
//! A client reaches nothing that the person did not say yes to on a card of
//! the window server's, or loosened before. So whatever a command does to a
//! window or an app goes to the window server as one request, `act`, with
//! the serial that came with the call: [`hands`] is the only place in this
//! module that asks the window server anything. desktopd has older requests
//! that act on windows without a serial, and nothing here reaches them.
//! What the window server leaves to the desktop ([`Acted::Yours`]) goes the
//! way of the person's own press in the power menu.
//!
//! When a command answers "The system does not allow this", look in the
//! window server's log: it says nothing more to the client, on purpose.

mod hands;
pub mod notes;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use dukui::prelude::*;
use dukui::shell::{self, Acted, ScreenId, ShellEvent, ShellWindow, state};
use dukui::{ActsOn, Arguments, DesktopAct, DesktopLayout, DesktopPlace, Origin, Stricter};
use notifications::{Asker, Change, Notification, Request, Switch};
use settings_file::lately::{self, Who};
use supplies::mode::{Mode, Now};

use crate::desk::{Desk, DeskCommand};
use crate::notes::{Notes, NotesCommand};
use crate::panels::ask_from_client;
use crate::preferences::set_dark;
use crate::quick::{self, Quick};
use crate::session::{self, Ask};
use crate::slot::Slot;

/// How strictly the person is asked about a quick setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Each time, until the person says not to.
    Changes,
    /// Each time.
    AlwaysAsked,
}

/// Each quick setting that a client can set, by the word of its command
/// (`desktop.set-<word>`), with how strictly it is asked about. A row of
/// Settings that sets the same has the same class, which a test holds against
/// the list of Settings' rows.
pub const QUICK: [(&str, Class); 5] = [
    ("volume", Class::Changes),
    ("brightness", Class::Changes),
    ("power-mode", Class::Changes),
    ("dark", Class::Changes),
    ("do-not-disturb", Class::AlwaysAsked),
];

/// The least brightness a client can set, so that the screen stays readable.
const DARKEST: u8 = 10;
/// A volume under this, while the screen reader speaks, is asked about each
/// time: the person may not hear it any more.
const QUIETEST: u8 = 10;
/// The most characters of a title.
const TITLE_MOST: usize = 200;
/// The most bytes of the reason why a client asks for a picture: as many as the
/// person's card takes.
const REASON_MOST: usize = 400;
/// The most bytes of a text for the clipboard: as many as the person's card
/// takes, which shows its beginning and has all of it under Details.
const CLIPBOARD_MOST: usize = 64 << 10;
/// The most characters of a notification's text.
const BODY_MOST: usize = 2000;
/// The most notifications of one answer, the newest.
const NOTES_MOST: usize = 50;

/// The window server's places for windows side by side, as a client names
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum ClientLayout {
    /// Two halves.
    Halves,
    /// Two thirds and one third.
    TwoThirds,
    /// Three columns.
    Columns,
    /// Four quarters.
    Quarters,
    /// One large, and two over each other beside it.
    Stacked,
    /// A quarter, a half and a quarter.
    Middle,
}

impl From<ClientLayout> for DesktopLayout {
    fn from(layout: ClientLayout) -> DesktopLayout {
        match layout {
            ClientLayout::Halves => DesktopLayout::Halves,
            ClientLayout::TwoThirds => DesktopLayout::TwoThirds,
            ClientLayout::Columns => DesktopLayout::Columns,
            ClientLayout::Quarters => DesktopLayout::Quarters,
            ClientLayout::Stacked => DesktopLayout::Stacked,
            ClientLayout::Middle => DesktopLayout::Middle,
        }
    }
}

/// A power mode, as a client names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum ClientMode {
    /// Save power.
    Saver,
    /// Balanced.
    Balanced,
    /// Full speed.
    Full,
}

impl From<ClientMode> for Mode {
    fn from(mode: ClientMode) -> Mode {
        match mode {
            ClientMode::Saver => Mode::Saver,
            ClientMode::Balanced => Mode::Balanced,
            ClientMode::Full => Mode::Full,
        }
    }
}

/// What the desktop does itself once the window server said that it may.
#[derive(Clone, Debug, PartialEq)]
pub enum Own {
    /// Nothing: the window server did it all.
    Nothing,
    /// What the power menu asks of sessiond.
    Session(Ask),
    /// The name of a desktop, which the desktop keeps.
    Name(ScreenId, u32, String),
}

/// A window.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientWindow {
    /// Its number, by which the commands name it.
    pub window: u64,
    /// The app it belongs to.
    pub app: Quoted,
    /// The screen it is on.
    pub screen: String,
    /// The number of its desktop.
    pub desktop: u32,
    /// Its left edge, top edge, width and height on the screen.
    pub place: Vec<i64>,
    /// Whether it is minimized.
    pub minimized: bool,
    /// Whether the person works in it.
    pub in_front: bool,
}

/// A window's title.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientTitle {
    /// The window's number.
    pub window: u64,
    /// Its title; "A private window" for one that is not to be seen.
    pub title: Quoted,
}

/// An app that can be opened.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientApp {
    /// Its ID, for `open-app`.
    pub id: String,
    /// What it is called.
    pub name: Quoted,
}

/// How the quick settings stand.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientQuick {
    /// The volume in percent, if there is sound.
    pub volume: Option<u8>,
    /// Whether the sound is off.
    pub muted: bool,
    /// The brightness in percent, if the screen has a backlight.
    pub brightness: Option<u8>,
    /// The power mode, if it is known.
    pub power_mode: Option<String>,
    /// Whether the dark theme is on.
    pub dark: bool,
    /// Whether do not disturb is on.
    pub do_not_disturb: bool,
    /// How many desktops there are on all screens.
    pub desktops: u32,
    /// The layouts that the system has for windows side by side.
    pub layouts: Vec<String>,
}

/// The layouts of a screen.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientScreenLayouts {
    /// The screen's name.
    pub screen: String,
    /// Those that suit it.
    pub layouts: Vec<String>,
}

/// A desktop.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientDesktop {
    /// The screen's name.
    pub screen: String,
    /// Its number, which stays its own.
    pub desktop: u32,
    /// Its place in the screen's row, from 1.
    pub place: u32,
    /// What the person called it.
    pub name: Quoted,
    /// Whether the screen shows it.
    pub shown: bool,
}

/// A button of a notification.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientButton {
    /// Its ID, for `press-notification-button`.
    pub id: String,
    /// What it says.
    pub label: Quoted,
}

/// A notification.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub struct ClientNote {
    /// Its number.
    pub id: u64,
    /// Who sent it.
    pub from: Quoted,
    /// Its first line.
    pub title: Quoted,
    /// The rest.
    pub text: Quoted,
    /// Its buttons.
    pub buttons: Vec<ClientButton>,
    /// Whether it can be answered with a text.
    pub can_reply: bool,
}

/// The desktop, as AI clients can use it.
pub struct ForClients {
    desk: Shared<Desk>,
    notes: Shared<Notes>,
    quick: Shared<Quick>,
    /// The acts that the window server has yet to answer, by their serials.
    waiting: BTreeMap<u32, Slot<Acted>>,
}

/// What a client can do with the desktop.
#[derive(Commands)]
#[commands(prefix = "desktop", model = ForClients)]
pub enum ClientCommand {
    /// Opens an app: an installed one or one of the system's.
    #[command(local, long, returns = String)]
    OpenApp {
        /// Its ID, as `apps` gives it.
        app: String,
    },
    /// Shows a window, in front of the others.
    #[command(local, long, returns = String)]
    ShowWindow {
        /// Its number.
        window: u64,
    },
    /// Minimizes a window.
    #[command(local, long, returns = String)]
    MinimizeWindow {
        /// Its number.
        window: u64,
    },
    /// Moves a window to a desktop.
    #[command(local, long, returns = String)]
    MoveWindow {
        /// Its number.
        window: u64,
        /// The number of the desktop.
        desktop: u32,
        /// The desktop's screen; the one in use if none.
        screen: Option<String>,
    },
    /// Lays windows side by side.
    #[command(local, long, returns = String)]
    ArrangeWindows {
        /// The places.
        layout: ClientLayout,
        /// The window of each place in turn.
        windows: Vec<u64>,
        /// The screen; the one in use if none.
        screen: Option<String>,
    },
    /// Adds a desktop.
    #[command(local, long, returns = String)]
    NewDesktop {
        /// The screen; the one in use if none.
        screen: Option<String>,
    },
    /// Goes to a desktop.
    #[command(local, long, returns = String)]
    SwitchDesktop {
        /// Its number.
        desktop: u32,
        /// Its screen; the one in use if none.
        screen: Option<String>,
    },
    /// Gives a desktop a name.
    #[command(local, long, returns = String)]
    NameDesktop {
        /// Its number.
        desktop: u32,
        /// The name; empty for none.
        name: String,
        /// Its screen; the one in use if none.
        screen: Option<String>,
    },
    /// Locks the screen.
    #[command(local, long, returns = String)]
    Lock,
    /// Closes a window, as its close button does.
    #[command(local, long, always_ask, returns = String)]
    CloseWindow {
        /// Its number.
        window: u64,
    },
    /// Restarts the computer.
    #[command(local, long, always_ask, returns = String)]
    Restart,
    /// Shuts the computer down.
    #[command(local, long, always_ask, returns = String)]
    ShutDown,
    /// Signs the person out.
    #[command(local, long, always_ask, returns = String)]
    SignOut,
    /// Asks the person to mark a picture of the screen and send it. No picture
    /// comes unless they do.
    #[command(local, long, always_ask, returns = String)]
    AskForPicture {
        /// What it is for, in a sentence that they read.
        reason: String,
    },
    /// Puts a text on the person's clipboard, in place of what is there, for
    /// them to paste.
    #[command(local, long, returns = String)]
    PutOnClipboard {
        /// The text.
        text: String,
    },
    /// Sets the volume.
    #[command(local, returns = String)]
    SetVolume {
        /// 0 to 100.
        percent: u8,
    },
    /// Sets the screen's brightness.
    #[command(local, returns = String)]
    SetBrightness {
        /// 10 to 100.
        percent: u8,
    },
    /// Sets the power mode.
    #[command(local, returns = String)]
    SetPowerMode {
        /// The mode.
        mode: ClientMode,
    },
    /// Turns the dark theme on or off.
    #[command(local, returns = String)]
    SetDark {
        /// On.
        on: bool,
    },
    /// Turns do not disturb on or off.
    #[command(local, long, always_ask, returns = String)]
    SetDoNotDisturb {
        /// On.
        on: bool,
    },
    /// Replies to a notification that takes a reply.
    #[command(long, always_ask, returns = String)]
    AnswerNotification {
        /// The notification's number.
        id: u64,
        /// The reply.
        text: String,
    },
    /// Presses a button of a notification.
    #[command(long, always_ask, returns = String)]
    PressNotificationButton {
        /// The notification's number.
        id: u64,
        /// The button's ID.
        button: String,
    },
    /// Removes notifications for good.
    #[command(local, long, always_ask, returns = String)]
    ClearNotifications {
        /// Their numbers.
        ids: Vec<u64>,
    },
    /// The window server told something.
    #[command(internal)]
    Told(ShellEvent),
    /// The window server answered an act.
    #[command(internal)]
    Acted(Own, Acted),
    /// A request elsewhere was answered.
    #[command(internal)]
    Answered(Result<(), Text>),
}

/// `text` in `most` characters at the most.
fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// The word of a layout.
fn layout_word(layout: shell::WindowLayout) -> String {
    format!("{layout:?}").to_lowercase()
}

impl ForClients {
    /// The model of the desktop's app.
    #[must_use]
    pub fn of_app() -> ForClients {
        ForClients {
            desk: Shared::of_app(),
            notes: Shared::of_app(),
            quick: Shared::of_app(),
            waiting: BTreeMap::new(),
        }
    }

    fn locked(&self) -> bool {
        self.desk.get().session().locked
    }

    fn not_locked(&self) -> Result<(), Text> {
        if self.locked() { Err(t!("for-clients-locked")) } else { Ok(()) }
    }

    /// The screen called `name`, or else the one in use.
    fn screen(&self, name: Option<&str>) -> Option<(ScreenId, String)> {
        let desk = self.desk.get();
        let screens = desk.screens();
        let found = match name {
            Some(name) => screens.iter().find(|screen| screen.name == name),
            None => {
                let front = desk.windows().iter().find(|window| window.active());
                let front = front.and_then(|window| window.screen);
                screens.iter().find(|screen| Some(screen.id) == front).or_else(|| screens.first())
            }
        }?;
        Some((found.id, found.name.clone()))
    }

    /// The name of a screen, for a client. An unknown one stays as it was
    /// said, so that the window server refuses it as it refuses the rest.
    fn place(&self, screen: Option<&str>, number: u32) -> DesktopPlace {
        let screen = self
            .screen(screen)
            .map_or_else(|| screen.unwrap_or_default().to_owned(), |(_, name)| name);
        DesktopPlace { screen, number }
    }

    /// Whether what a window holds is not for a client: a title says it too,
    /// so one that the person keeps out of recordings has none either.
    fn kept_from_clients(window: &ShellWindow) -> bool {
        window.elevated || window.is(state::PRIVATE) || window.is(state::KEPT_OUT)
    }

    fn app_of(desk: &Desk, window: &ShellWindow) -> String {
        let app = window.launcher.as_deref().and_then(|id| desk.apps().get(id));
        app.map_or_else(|| cut(&window.program, TITLE_MOST), |app| app.launcher.name.clone())
    }

    /// What the window server is to do for `command`, and what the desktop
    /// does of it.
    fn acts(&self, command: &ClientCommand) -> Option<(DesktopAct, Own)> {
        let screen_name = |screen: &Option<String>| {
            self.screen(screen.as_deref())
                .map_or_else(|| screen.clone().unwrap_or_default(), |(_, name)| name)
        };
        let session = |act, ask| Some((act, Own::Session(ask)));
        let done = |act| Some((act, Own::Nothing));
        match command {
            ClientCommand::OpenApp { app } => done(DesktopAct::OpenApp { launcher: app.clone() }),
            ClientCommand::ShowWindow { window } => done(DesktopAct::Show { window: *window }),
            ClientCommand::MinimizeWindow { window } => {
                done(DesktopAct::Minimize { window: *window })
            }
            ClientCommand::MoveWindow { window, desktop, screen } => {
                let to = self.place(screen.as_deref(), *desktop);
                done(DesktopAct::MoveToDesktop { window: *window, to })
            }
            ClientCommand::ArrangeWindows { layout, windows, screen } => {
                done(DesktopAct::Arrange {
                    screen: screen_name(screen),
                    layout: (*layout).into(),
                    windows: windows.clone(),
                })
            }
            ClientCommand::NewDesktop { screen } => {
                done(DesktopAct::NewDesktop { screen: screen_name(screen) })
            }
            ClientCommand::SwitchDesktop { desktop, screen } => {
                done(DesktopAct::SwitchDesktop { to: self.place(screen.as_deref(), *desktop) })
            }
            ClientCommand::NameDesktop { desktop, name, screen } => {
                let act = DesktopAct::NameDesktop {
                    desktop: self.place(screen.as_deref(), *desktop),
                    name: name.clone(),
                };
                let id = self.screen(screen.as_deref()).map_or(ScreenId(0), |(id, _)| id);
                Some((act, Own::Name(id, *desktop, name.clone())))
            }
            ClientCommand::Lock => session(DesktopAct::Lock, Ask::Lock),
            ClientCommand::CloseWindow { window } => done(DesktopAct::Close { window: *window }),
            ClientCommand::Restart => session(DesktopAct::Restart, Ask::Restart),
            ClientCommand::ShutDown => session(DesktopAct::ShutDown, Ask::ShutDown),
            ClientCommand::SignOut => session(DesktopAct::SignOut, Ask::SignOut),
            // The picture goes from the window server to the clients' service,
            // and is never here.
            ClientCommand::AskForPicture { reason } => {
                done(DesktopAct::ChoosePicture { reason: reason.clone() })
            }
            ClientCommand::PutOnClipboard { text } => {
                done(DesktopAct::PutOnClipboard { text: text.clone() })
            }
            _ => None,
        }
    }

    /// Why `command` cannot be asked for at all, whatever the person says.
    fn cannot(&self, command: &ClientCommand) -> Result<(), Text> {
        match command {
            ClientCommand::Told(_) | ClientCommand::Acted(..) | ClientCommand::Answered(_) => {
                return Ok(());
            }
            _ => self.not_locked()?,
        }
        match command {
            // A launcher of the person's own holds any command line.
            ClientCommand::OpenApp { app } => {
                let own = launchers::own::file_of(app).is_some()
                    || self.desk.get().apps().get(app).is_some_and(|app| app.own.is_some());
                if own { Err(t!("for-clients-refused")) } else { Ok(()) }
            }
            ClientCommand::AskForPicture { reason }
                if reason.trim().is_empty() || reason.len() > REASON_MOST =>
            {
                Err(t!("for-clients-reason", most = REASON_MOST))
            }
            ClientCommand::PutOnClipboard { text }
                if text.is_empty() || text.len() > CLIPBOARD_MOST =>
            {
                Err(t!("for-clients-clipboard", most = CLIPBOARD_MOST))
            }
            ClientCommand::SetVolume { percent } if *percent > 100 => {
                Err(t!("for-clients-percent"))
            }
            ClientCommand::SetBrightness { percent } if !(DARKEST..=100).contains(percent) => {
                Err(t!("for-clients-brightness", least = DARKEST))
            }
            ClientCommand::AnswerNotification { id, text } => {
                let answers = self.note(*id).is_some_and(|note| note.reply.is_some());
                if answers && !text.is_empty() { Ok(()) } else { Err(t!("for-clients-no-note")) }
            }
            ClientCommand::PressNotificationButton { id, button } => {
                match self.note(*id).filter(|note| button_of(note, button).is_some()) {
                    Some(_) => Ok(()),
                    None => Err(t!("for-clients-no-note")),
                }
            }
            ClientCommand::ClearNotifications { ids } => {
                let all = !ids.is_empty() && ids.iter().all(|id| self.note(*id).is_some());
                if all { Ok(()) } else { Err(t!("for-clients-no-note")) }
            }
            _ => Ok(()),
        }
    }

    /// The notification with the number `id`, if a client may see it.
    fn note(&self, id: u64) -> Option<Notification> {
        self.notes.get().get(id).filter(|note| notes::may_tell(note)).cloned()
    }

    /// Whether the screen reader may speak: unless sessiond says that it is
    /// off.
    fn reader_may_speak(&self) -> bool {
        let socket = self.desk.get().places().sessiond.clone();
        quick::answer(&socket, "reader", t!("sound-volume")).map_or(true, |said| said != "off")
    }

    /// Has the window server do the acts that the person said yes to, and
    /// goes on with what it answers.
    fn act(&mut self, own: Own, cx: &mut ModelCx<ForClients>) {
        let Some(serial) = cx.may_act() else {
            cx.fail(t!("for-clients-refused"));
            return;
        };
        let slot = Slot::default();
        self.waiting.insert(serial.get(), slot.clone());
        hands::act(serial, cx);
        cx.spawn(slot.filled(), move |outcome| ClientCommand::Acted(own, outcome));
    }

    fn acted(&mut self, own: Own, outcome: Acted, cx: &mut ModelCx<ForClients>) {
        match (outcome, own) {
            (Acted::Refused, _) => return cx.fail(t!("for-clients-refused")),
            (Acted::NotOpened, _) => return cx.fail(t!("for-clients-not-opened")),
            (Acted::Declined, _) => return cx.fail(t!("for-clients-no-picture")),
            (Acted::Busy, _) => return cx.fail(t!("for-clients-busy")),
            (Acted::Done, _) | (Acted::Yours, Own::Nothing) => {}
            (Acted::Yours, Own::Name(screen, number, name)) => {
                cx.send(&self.desk, DeskCommand::NameDesktop(screen, number, name));
            }
            (Acted::Yours, Own::Session(ask @ (Ask::Restart | Ask::ShutDown))) => {
                let Some((screen, _)) = self.screen(None) else {
                    return cx.fail(t!("for-clients-refused"));
                };
                ask_from_client(ask, screen, &self.desk, cx);
                return cx.reply(t!("for-clients-asks-person").in_english());
            }
            // Not done before sessiond did it: a client that heard of a lock
            // would go on as if nobody saw the screen.
            (Acted::Yours, Own::Session(ask)) => {
                let socket = self.desk.get().places().sessiond.clone();
                cx.spawn_blocking(move || session::ask(&socket, ask), ClientCommand::Answered);
                return;
            }
        }
        cx.reply("Done".to_owned());
    }

    /// Asks sessiond for `line`, as a slider of the quick settings does.
    fn ask_session(&self, line: String, what: Text, cx: &mut ModelCx<ForClients>) {
        let socket = self.desk.get().places().sessiond.clone();
        cx.spawn_blocking(
            move || quick::answer(&socket, &line, what).map(drop),
            ClientCommand::Answered,
        );
    }

    /// Asks notifyd for `request`, and goes on with what it answers.
    fn ask_notes(&self, request: Request, cx: &mut ModelCx<ForClients>) {
        let slot = Slot::default();
        cx.send(&self.notes, NotesCommand::AskFor(request, slot.clone()));
        cx.spawn(slot.filled(), ClientCommand::Answered);
    }

    /// Turns the dark theme as the person would, and notes that the client
    /// did, for "Put back".
    fn dark(&self, on: bool, cx: &mut ModelCx<ForClients>) {
        let home: PathBuf = self.desk.get().places().home.clone();
        let name = match cx.origin() {
            Origin::Client(client) => client.name().to_owned(),
            _ => String::new(),
        };
        let key = cx.client_key().unwrap_or_default().to_owned();
        let who = Who::Client { key, name, call: Some(lately::call_number()) };
        cx.spawn_blocking(
            move || {
                // The texts are those of this very change, or what another
                // program writes at the same time would be the client's too.
                let Some(changed) = set_dark(&home, on).map_err(Text::from)? else {
                    return Ok(());
                };
                let settings_file::Change { before, after } = changed;
                let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                lately::note(&home, "windowd.json", &who, at, before.as_deref(), &after)
                    .map(drop)
                    .map_err(Text::from)
            },
            ClientCommand::Answered,
        );
    }
}

/// The client that has the command under way run, for a service that keeps who
/// changed its setting last.
fn asker(cx: &ModelCx<ForClients>) -> Option<Asker> {
    match (cx.client_key(), cx.origin()) {
        (Some(key), Origin::Client(client)) => Some(Asker::new(key, client.name())),
        _ => None,
    }
}

/// The button `id` of `note` that a client can press: one that only tells the
/// sender, not one by which the desktop itself does something.
fn button_of<'n>(note: &'n Notification, id: &str) -> Option<&'n notifications::Action> {
    note.actions.iter().find(|action| action.id == id && action.does.is_none())
}

impl Model for ForClients {
    type Command = ClientCommand;

    fn declare(d: &mut Declare<ForClients>) {
        d.queries();
    }

    fn command_state(&self, command: &ClientCommand) -> CommandState {
        match self.cannot(command) {
            Ok(()) => CommandState::available(),
            Err(why) => CommandState::unavailable(why),
        }
    }

    fn acts_on(&self, command: &ClientCommand, on: &mut ActsOn) {
        if let Some((act, _)) = self.acts(command) {
            on.act(act);
        }
        if let ClientCommand::SetVolume { .. } | ClientCommand::SetBrightness { .. } = command {
            on.text(t!("for-clients-card-back"), t!("for-clients-card-by-hand"));
        }
        match command {
            ClientCommand::SetVolume { percent }
                if *percent < QUIETEST && self.reader_may_speak() =>
            {
                on.stricter(Stricter::AlwaysAsked);
            }
            // The next question is drawn by it, as in Settings.
            ClientCommand::SetDark { .. } if self.desk.get().high_contrast() => {
                on.text(t!("high-contrast"), t!("for-clients-card-ends"));
                on.stricter(Stricter::AlwaysAsked);
            }
            ClientCommand::AnswerNotification { id, .. }
            | ClientCommand::PressNotificationButton { id, .. } => {
                if let Some(note) = self.note(*id) {
                    let desk = self.desk.get();
                    let from = Notes::sender(&note, desk.apps());
                    on.text(t!("for-clients-card-to"), Text::data(&from));
                    on.text(t!("for-clients-card-note"), Text::data(&note.title));
                    on.text(t!("for-clients-card-note-text"), Text::data(&note.body));
                    if let ClientCommand::PressNotificationButton { button, .. } = command
                        && let Some(button) = button_of(&note, button)
                    {
                        on.text(t!("for-clients-card-button"), Text::data(&button.label));
                        on.instead_of("button");
                    }
                    on.instead_of("id");
                }
            }
            ClientCommand::ClearNotifications { ids } => {
                let desk = self.desk.get();
                let titles = ids
                    .iter()
                    .filter_map(|id| self.note(*id))
                    .map(|note| format!("{}: {}", Notes::sender(&note, desk.apps()), note.title));
                let titles = titles.collect::<Vec<_>>().join("\n");
                on.text(t!("for-clients-card-notes"), Text::data(&titles));
                on.instead_of("ids");
            }
            _ => {}
        }
    }

    fn reads(&self, query: &str, _: &Arguments, on: &mut ActsOn) {
        if query == "desktop.notifications" {
            // The person reads it on the card, and the client hears nothing of
            // it: it could tell by the number when a code came.
            let notes = self.notes.get();
            let left = notes.kept().iter().filter(|note| !notes::may_tell(note)).count();
            if left > 0 {
                let count = Text::message("for-clients-left-out").arg("count", left);
                on.text(t!("for-clients-left-out-label"), count);
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<ClientCommand> {
        subscriptions![shell::events(ClientCommand::Told)]
    }

    fn run(&mut self, command: ClientCommand, cx: &mut ModelCx<ForClients>) {
        if let Some((_, own)) = self.acts(&command) {
            return self.act(own, cx);
        }
        match command {
            ClientCommand::Told(ShellEvent::Acted { serial, outcome }) => {
                if let Some(slot) = self.waiting.remove(&serial) {
                    slot.fill(outcome);
                }
            }
            ClientCommand::Acted(own, outcome) => self.acted(own, outcome, cx),
            ClientCommand::SetVolume { percent } => {
                self.ask_session(format!("volume {percent}%"), t!("sound-volume"), cx);
            }
            ClientCommand::SetBrightness { percent } => {
                self.ask_session(format!("brightness {percent}%"), t!("brightness"), cx);
            }
            ClientCommand::SetPowerMode { mode } => {
                let by = asker(cx).map_or_else(String::new, |by| format!(" by {}", by.words()));
                let line = format!("power-mode {}{by}", Mode::from(mode).name());
                self.ask_session(line, t!("power-mode"), cx);
            }
            ClientCommand::SetDark { on } => self.dark(on, cx),
            ClientCommand::SetDoNotDisturb { on } => {
                let to = if on { Switch::On } else { Switch::Off };
                let change = match asker(cx) {
                    Some(client) => Change::DoNotDisturbFor { to, client },
                    None => Change::DoNotDisturb(to),
                };
                self.ask_notes(Request::Set { change }, cx);
            }
            ClientCommand::AnswerNotification { id, text } => {
                self.ask_notes(Request::Reply { id, text }, cx);
            }
            ClientCommand::PressNotificationButton { id, button } => {
                let press = Request::Press { id, action: Some(button), activation: None };
                self.ask_notes(press, cx);
            }
            ClientCommand::ClearNotifications { ids } => {
                self.ask_notes(Request::Clear { ids }, cx);
            }
            ClientCommand::Answered(Ok(())) => cx.reply("Done".to_owned()),
            ClientCommand::Answered(Err(why)) => cx.fail(why),
            // Those with acts were taken above; no other event is of use.
            _ => {}
        }
    }
}

#[queries]
impl ForClients {
    /// The open windows, without their titles: app, desktop, place, whether
    /// minimized, and which one is in front.
    #[query(sensitive, local)]
    fn windows(&self) -> Result<Vec<ClientWindow>, Text> {
        self.not_locked()?;
        let desk = self.desk.get();
        let screen_name = |id| desk.screen(id).map(|screen| screen.name.clone());
        let windows = desk.windows().iter().map(|window| {
            let (x, y, width, height) = window.place;
            ClientWindow {
                window: window.number,
                app: Quoted::new(ForClients::app_of(&desk, window)),
                screen: window.screen.and_then(screen_name).unwrap_or_default(),
                // The window server says the place in the screen's row.
                desktop: window
                    .screen
                    .and_then(|screen| desk.desktops(screen))
                    .and_then(|row| row.row.get(window.desktop as usize).copied())
                    .unwrap_or_default(),
                place: vec![x.into(), y.into(), width.into(), height.into()],
                minimized: window.is(state::MINIMIZED),
                in_front: window.active(),
            }
        });
        Ok(windows.collect())
    }

    /// The titles of the open windows.
    #[query(sensitive, local)]
    fn window_titles(&self) -> Result<Vec<ClientTitle>, Text> {
        self.not_locked()?;
        let desk = self.desk.get();
        let private = t!("for-clients-private").in_english();
        let titles = desk.windows().iter().map(|window| {
            let title = if ForClients::kept_from_clients(window) {
                private.clone()
            } else {
                cut(&window.title, TITLE_MOST)
            };
            ClientTitle { window: window.number, title: Quoted::new(title) }
        });
        Ok(titles.collect())
    }

    /// The apps that can be opened.
    #[query(sensitive, local)]
    fn apps(&self) -> Result<Vec<ClientApp>, Text> {
        self.not_locked()?;
        let desk = self.desk.get();
        let apps = desk.apps().listed().filter(|app| app.own.is_none()).map(|app| ClientApp {
            id: app.launcher.id.clone(),
            name: Quoted::new(app.launcher.name.clone()),
        });
        Ok(apps.collect())
    }

    /// How the quick settings stand, how many desktops there are, and which
    /// layouts there are for windows.
    #[query(local)]
    fn quick_settings(&self) -> ClientQuick {
        let desk = self.desk.get();
        let quick = self.quick.get();
        let sound = quick.sound();
        let rows = desk.screens().iter().filter_map(|screen| desk.desktops(screen.id));
        ClientQuick {
            volume: sound.map(|(percent, _)| percent),
            muted: sound.is_some_and(|(_, muted)| muted),
            brightness: quick.brightness(),
            power_mode: quick.power().and_then(Now::mode).map(Mode::name).map(str::to_owned),
            dark: desk.dark(),
            do_not_disturb: self.notes.get().quiet(),
            desktops: rows.map(shell::ShellDesktops::count).sum(),
            layouts: shell::WindowLayout::ALL.into_iter().map(layout_word).collect(),
        }
    }

    /// The layouts that suit each screen.
    #[query(sensitive, local)]
    fn layouts(&self) -> Result<Vec<ClientScreenLayouts>, Text> {
        self.not_locked()?;
        let desk = self.desk.get();
        let screens = desk.screens().iter().filter_map(|screen| {
            let row = desk.desktops(screen.id)?;
            let layouts = row.layouts.iter().copied().map(layout_word).collect();
            Some(ClientScreenLayouts { screen: screen.name.clone(), layouts })
        });
        Ok(screens.collect())
    }

    /// The desktops of each screen, with the names the person gave them.
    #[query(sensitive, local)]
    fn desktops(&self) -> Result<Vec<ClientDesktop>, Text> {
        self.not_locked()?;
        let desk = self.desk.get();
        let mut all = Vec::new();
        for screen in desk.screens() {
            let Some(row) = desk.desktops(screen.id) else { continue };
            for (place, &number) in (0u32..).zip(&row.row) {
                all.push(ClientDesktop {
                    screen: screen.name.clone(),
                    desktop: number,
                    place: place + 1,
                    name: Quoted::new(desk.given_name(screen.id, number).to_owned()),
                    shown: place == row.shown,
                });
            }
        }
        Ok(all)
    }

    /// The notifications that are kept, but for those with codes and those
    /// of passwords and permissions.
    #[query(sensitive, local)]
    fn notifications(&self) -> Result<Vec<ClientNote>, Text> {
        self.not_locked()?;
        let desk = self.desk.get();
        let notes = self.notes.get();
        let told: Vec<_> = notes.kept().iter().filter(|note| notes::may_tell(note)).collect();
        let newest = &told[told.len().saturating_sub(NOTES_MOST)..];
        let notifications = newest.iter().map(|note| ClientNote {
            id: note.id,
            from: Quoted::new(Notes::sender(note, desk.apps())),
            title: Quoted::new(cut(&note.title, TITLE_MOST)),
            text: Quoted::new(cut(&note.body, BODY_MOST)),
            buttons: note
                .actions
                .iter()
                .filter(|action| action.does.is_none())
                .map(|action| ClientButton {
                    id: action.id.clone(),
                    label: Quoted::new(cut(&action.label, TITLE_MOST)),
                })
                .collect(),
            can_reply: note.reply.is_some(),
        });
        Ok(notifications.collect())
    }
}
