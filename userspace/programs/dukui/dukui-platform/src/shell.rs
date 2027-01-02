// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's half of the platform (ADR 1202): what desktopd(8) is
//! given and asks beside what every app is and does.
//!
//! The window server offers it to the one program it starts as the
//! desktop. That program puts its panels on the screens
//! ([`Role::Panel`](crate::Role::Panel)), hears of the screens, the
//! windows and the keys that are its own ([`Event::Shell`](crate::Event)),
//! and asks for what [`ShellRequest`] names
//! ([`Platform::ask_shell`](crate::Platform::ask_shell)).

use std::io::{self, PipeWriter};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub use window_protocols::shell::held::{
    Capturing as ShellCapturing, Caret as ShellCaret, Copy as ShellCopy, Desktops as ShellDesktops,
    Lies as PanelPlace, List as ShellList, PictureOf, Pictured, SceneTold, Sees as ShellSees,
    Session as ShellSession, ShotChoice, ShotChoices, ShotTaken, Target as SceneTarget,
    Window as ShellWindow,
};
pub use window_protocols::shell::{
    Acted, BLUR_WHOLE, Backdrop, CopyState, EVERY_DESKTOP, FOLDER_MOST, How, Key as ShellKeyKind,
    Keyboard as PanelKeyboard, LENGTH_MOST, Layer, Layout as WindowLayout, MOVE_MOST_MS,
    PICTURES_MOST, Pasted, Phase as ShellKeyPhase, Progress, SHOT_BAR, SHOT_DELAYS, SHOT_TAKEN,
    SceneKind, ScreenId, Shot, WHOLE, copied, edge, state,
};

use crate::{Offer, PlatformError, Scheme, Size};

/// A screen of the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Names it while it stays plugged in.
    pub id: ScreenId,
    /// The name of the socket it is plugged into, such as `eDP-1`.
    pub name: String,
    /// Its corner among the screens, in points.
    pub place: (i32, i32),
    /// Its size in points.
    pub size: Size,
    /// Its size in the pixels it is drawn in.
    pub pixels: Size,
}

impl Screen {
    /// Pixels to a point, in the steps of a 120th that scales have: the
    /// size in points is rounded.
    #[must_use]
    pub fn scale(&self) -> f64 {
        let scale = f64::from(self.pixels.width) / f64::from(self.size.width.max(1));
        (scale * 120.0).round() / 120.0
    }
}

/// A surface of the desktop's own, fixed to a screen, of
/// [`Role::Panel`](crate::Role::Panel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    /// The screen it is on.
    pub screen: ScreenId,
    /// What it lies over.
    pub layer: Layer,
    /// What it is, for the window server's log.
    pub name: &'static str,
    /// Where on the screen it lies.
    pub place: PanelPlace,
    /// Whether it can have the keyboard.
    pub keyboard: PanelKeyboard,
    /// How what lies behind it shows.
    pub backdrop: Backdrop,
    /// Whether the app is told ([`Event::Dismissed`](crate::Event)) when the
    /// person presses elsewhere, presses Alt+F4, or goes on in a window.
    pub dismiss: bool,
    /// Whether a press on it only lends it the keyboard, which goes back to
    /// the window the person works in once the buttons are up, nothing that
    /// the press opened takes input and no field in the panel is typed in.
    pub lent: bool,
    /// Whether it is left out of what apps capture, for what it says is the
    /// person's alone, as a notification is: from its first frame on a plate
    /// stands there in its place (ADR 1274). The person's own pictures of
    /// the screen have it.
    pub unshared: bool,
}

/// What a panel can change of itself while it shows, beside its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelManner {
    /// How much of the blur there is behind a panel of glass, up to
    /// [`BLUR_WHOLE`].
    pub blur: u32,
    /// Whether it slides off the edge it lies along while nobody needs it,
    /// and comes back when the pointer rests there.
    pub hides: bool,
}

impl Default for PanelManner {
    fn default() -> PanelManner {
        PanelManner { blur: BLUR_WHOLE, hides: false }
    }
}

/// What of the person's look the pictures that the desktop makes itself
/// follow; its panels follow the whole look as every window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellLook {
    /// The scheme that shows.
    pub scheme: Scheme,
    /// The text size, in percent, which everything in a panel is sized by.
    pub text_size: u32,
}

/// What the window server tells the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// The look, before anything else and at each change.
    Look(ShellLook),
    /// The screens there are, when the app starts and at each change.
    Screens(Vec<Screen>),
    /// How the session is, when the app starts and at each change.
    Session(ShellSession),
    /// The windows and the desktops, at each change of one.
    Windows(Arc<ShellList>),
    /// A key that is the desktop's own was pressed, or one that chooses
    /// was let go.
    Key(ShellKey),
    /// The window server asks for the icon of the app of a launcher, for
    /// the title bars of its windows: [`ShellRequest::Icon`] answers, and
    /// gives it again when the app has another.
    IconWanted {
        /// The launcher's ID.
        app: String,
        /// How many pixels it is to be wide and high, from 1 to 512.
        side: u32,
    },
    /// What became of the scene of a screen. One that is told
    /// [`SceneTold::Left`] or [`SceneTold::Closed`] is over.
    Scene(ScreenId, SceneTold),
    /// How what the desktop is about to start opens, for a
    /// [`ShellRequest::OpenFor`] or a [`ShellRequest::OpenHere`].
    OpensFor {
        /// What the request named it by.
        token: u32,
        /// Whether a press of the person's in that program, or in the desktop,
        /// led to it.
        pressed: bool,
        /// The activation token for the program that is started. Empty where
        /// no press in the desktop led to it.
        activation: String,
    },
    /// What became of a [`ShellRequest::Act`].
    Acted {
        /// The serial that it named.
        serial: u32,
        /// What came of the acts.
        outcome: Acted,
    },
    /// The connection that actionsd(8) calls the desktop's own commands
    /// over, for AI clients: when the app starts, and again when actionsd
    /// does.
    Calls(Handed),
    /// What became of a [`ShellRequest::Launch`] or a [`ShellRequest::Run`].
    Launched {
        /// The request's token.
        token: u32,
        /// Why it was not started, for the person, if it was not.
        refused: Option<String>,
    },
    /// What a program copied last, when the app starts and at each change.
    Copy(ShellCopy),
    /// What became of a [`ShellRequest::Paste`].
    Pasted(Pasted),
    /// Where the person types, before the key [`ShellKeyKind::Clipboard`]:
    /// none when the window does not say.
    Caret(Option<ShellCaret>),
    /// The answer to [`ShellRequest::Notifications`]: a connection to
    /// notifyd(8), or none while it does not run.
    Notifications(Option<Handed>),
    /// The AI clients that act for the person now, when the app starts and
    /// at each change.
    Acting {
        /// Their names, the one that began last first.
        names: Vec<String>,
        /// How many more there are than fit.
        more: u32,
    },
    /// The apps that stream what is on the screen, the one that began first
    /// first, at each change: none once nothing is captured any more.
    Captures(Vec<ShellCapturing>),
    /// The person marks a picture of the screen: the bar with these choices,
    /// a panel of the name [`SHOT_BAR`], shows on this screen. None once they
    /// mark no more.
    ShotBar(Option<(ScreenId, ShotChoices)>),
    /// A picture of the screen was taken: a panel of the name [`SHOT_TAKEN`]
    /// shows it small, in the place of the one before.
    ShotTaken(ShotTaken),
    /// The file of the picture with this number is at this path, or could not
    /// be written.
    ShotSaved(u32, Option<String>),
    /// The picture with this number shows no more.
    ShotPutAway(u32),
}

/// What a program and the window server hand each other open: a memory file,
/// a pipe's end or a connection.
#[cfg(unix)]
pub type OpenFile = std::os::fd::OwnedFd;
/// What a program and the window server hand each other open. No other
/// system has a window server that takes one.
#[cfg(not(unix))]
pub type OpenFile = std::fs::File;

/// A connection that the window server hands over, for the first who takes
/// it.
#[derive(Clone, Debug)]
pub struct Handed(Arc<Mutex<Option<OpenFile>>>);

impl Handed {
    /// Hands `connection` over.
    #[must_use]
    pub fn new(connection: OpenFile) -> Handed {
        Handed(Arc::new(Mutex::new(Some(connection))))
    }

    /// The connection, for the first who asks.
    #[must_use]
    pub fn take(&self) -> Option<OpenFile> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl PartialEq for Handed {
    /// Whether they are the same connection.
    fn eq(&self, other: &Handed) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Handed {}

/// A key of the desktop's own that was pressed, in whatever program has
/// the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellKey {
    /// Which it is.
    pub kind: ShellKeyKind,
    /// What became of it.
    pub phase: ShellKeyPhase,
    /// The number of the taskbar's button, from 1, for a kind that has one.
    /// For one that chooses among windows, how many steps from the present
    /// one the first choice is, below 0 for steps back.
    pub number: i32,
    /// The screen the person works on.
    pub screen: ScreenId,
}

/// How the windows of a scene are to lie, all of it anew each time: a
/// window it leaves out does not show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneStep {
    /// Where each window goes, on the screen.
    pub targets: Vec<SceneTarget>,
    /// The window over the others, as while the person drags it.
    pub front: Option<u64>,
    /// How much of the picture behind the windows shows, of [`WHOLE`].
    pub ground: u32,
    /// How long the windows take to get there, in milliseconds, at most
    /// [`MOVE_MOST_MS`].
    pub duration_ms: u32,
}

/// What the desktop asks of the window server. A window is named by its
/// [`ShellWindow::id`].
#[derive(Clone, Debug)]
pub enum ShellRequest {
    /// Shows a window, and gives it the keyboard.
    Activate(u64),
    /// Minimizes a window.
    Minimize(u64),
    /// Maximizes a window, or with `false` puts it back.
    Maximize(u64, bool),
    /// Asks a window to close.
    Close(u64),
    /// Moves a window to a desktop of a screen.
    MoveTo(u64, ScreenId, u32),
    /// Has a window on every desktop of its screen, or on its own again.
    ShowEverywhere(u64, bool),
    /// Shows a window in its place and the others of its screen as
    /// outlines, or no more.
    Peek(u64, bool),
    /// Opens the window server's menu of a window at a place of a screen.
    OpenMenu(u64, ScreenId, (i32, i32)),
    /// Has every window that shows off its screen but for an edge, or
    /// brings them back.
    Clear,
    /// Shows every window of a screen as an outline, or no more.
    LookThrough(ScreenId, bool),
    /// Shows the windows of a group ([`ShellWindow::group`]).
    ShowGroup(u32),
    /// Lays the windows of a screen into a layout, or with none puts them
    /// back.
    Arrange(ScreenId, Option<WindowLayout>),
    /// Goes to a desktop of a screen.
    ShowDesktop(ScreenId, u32),
    /// Has one more desktop on a screen, behind the last one.
    AddDesktop(ScreenId),
    /// Closes a desktop of a screen.
    CloseDesktop(ScreenId, u32),
    /// Puts a desktop of a screen at another place of the row.
    MoveDesktop(ScreenId, u32, u32),
    /// Calls a desktop of a screen by a name, or by its number for an empty
    /// one.
    NameDesktop(ScreenId, u32, Box<str>),
    /// Moves the windows of a screen about for a view: the first begins the
    /// screen's scene, and each one after it is another step of the same.
    /// A scene of another kind takes the place of the one there is.
    Scene(ScreenId, SceneKind, SceneStep),
    /// Moves the windows of a scene back to their places in so many
    /// milliseconds, which [`SceneTold::Left`] answers.
    LeaveScene(ScreenId, u32),
    /// Has the windows of a scene in their places at once.
    EndScene(ScreenId),
    /// Has the window server do what the person let an AI client have done:
    /// the acts that go by this serial of its own, which came with the call
    /// and is good once. [`ShellEvent::Acted`] answers.
    Act(u32),
    /// Starts an app.
    Launch {
        /// What [`ShellEvent::Launched`] names it by.
        token: u32,
        /// The launcher's ID.
        launcher: String,
        /// The ID of the launcher's task, or none for the app itself.
        task: Option<String>,
        /// The folder that a program of the system's starts in, an absolute
        /// path of at most [`FOLDER_MOST`] bytes; an app starts in none.
        folder: Option<PathBuf>,
        /// As whom.
        how: How,
    },
    /// Asks how an app opens that the desktop is about to start itself, with
    /// a file or a link that another program has it open:
    /// [`ShellEvent::OpensFor`] answers.
    OpenFor {
        /// What [`ShellEvent::OpensFor`] names it by.
        token: u32,
        /// The launcher's ID.
        launcher: String,
        /// The ID of the app in a sandbox that asked for it, or none for a
        /// program outside one.
        app: Option<String>,
        /// The activation token that came with it, if one did.
        press: Option<String>,
    },
    /// Asks how an app opens that the desktop is about to start itself, with
    /// what the person chose in the desktop, or how the window of a program
    /// does that runs already: [`ShellEvent::OpensFor`] answers.
    OpenHere {
        /// What [`ShellEvent::OpensFor`] names it by.
        token: u32,
        /// The launcher's ID, or empty for a program that runs already.
        launcher: String,
    },
    /// Starts a command of the person's own.
    Run {
        /// What [`ShellEvent::Launched`] names it by.
        token: u32,
        /// The command, in a memory file sealed against every change.
        command: Arc<OpenFile>,
        /// The ID of the person's own launcher it is started for, or empty.
        launcher: String,
        /// Whether it runs in a terminal that stays once it ended.
        terminal: bool,
        /// As whom.
        how: How,
    },
    /// Has what a program copied written into a pipe, whose end is the end
    /// of the bytes. The program takes as long as it likes.
    ReadCopy {
        /// The copy, by its [`ShellCopy::number`].
        number: u32,
        /// What to read it as, one bit of [`copied`].
        kind: u32,
        /// The pipe's end to write to.
        into: Arc<PipeWriter>,
    },
    /// Holds a copy, as a program does that copied something.
    OfferCopy {
        /// The copy.
        offer: Arc<Offer>,
        /// The copy whose program ended, which this is in the place of, or
        /// none for one that the person chose.
        instead: Option<u32>,
    },
    /// Holds a copy as [`ShellRequest::OfferCopy`] does for the person, and
    /// presses Paste once in the window they work in, when the panel that
    /// has the keyboard gave it back. [`ShellEvent::Pasted`] answers it.
    Paste(Arc<Offer>),
    /// Lets go of the copy that the app holds, which leaves none. One that
    /// a program made since stays.
    DropCopy,
    /// Has the screen reader say this, whatever has the keyboard: the
    /// reader reads the window that does, which a panel may not.
    Say(String),
    /// Has the screen reader say this at once, in place of what waits to be
    /// said: what cannot wait, such as a battery that runs out.
    SayNow(String),
    /// Asks for a connection to notifyd(8) that speaks for the account and
    /// its session: [`ShellEvent::Notifications`] answers.
    Notifications,
    /// Says that the AI clients' mark shows in the panels of this name, or in
    /// none. While none of them is to be seen the window server shows its
    /// own.
    Mark(Option<&'static str>),
    /// Opens the window server's list of what the AI clients do.
    ShowClients,
    /// Ends all that the app of this ID streams
    /// ([`ShellCapturing::app`]).
    StopCapture(String),
    /// Has a picture of the screen taken, which the window server saves and
    /// says so in a notification.
    TakePicture(Shot),
    /// The person chose something on the bar of a picture of the screen:
    /// [`ShellEvent::ShotBar`] answers.
    ChooseShot(ShotChoice),
    /// Takes the picture that the person marks.
    TakeShot,
    /// Has the person mark no more, and takes none. The press that this is
    /// asked for is good for one [`ShellRequest::Launch`] after it as well:
    /// the bar's gear starts Settings, which shows only then.
    LeaveShot,
    /// Has the file of the picture with this number written now, as the person
    /// does something with it: [`ShellEvent::ShotSaved`] answers.
    SaveShot(u32),
    /// Gives the picture behind the windows.
    Wallpaper {
        /// The screen.
        screen: ScreenId,
        /// The desktop's number, or [`EVERY_DESKTOP`].
        desktop: u32,
        /// The picture.
        picture: Picture,
        /// How long it takes to come, in milliseconds, at most 1000.
        fade_ms: u32,
    },
    /// Gives the icon of an app at a size that the window server asked for
    /// ([`ShellEvent::IconWanted`]), or says that the app has none.
    Icon {
        /// The ID of the app's launcher.
        app: String,
        /// Its pixels, `0xAARRGGBB` with the colors multiplied by the alpha,
        /// as wide as they are high and with nothing between the rows.
        picture: Option<Picture>,
    },
}

impl ShellRequest {
    /// Why the request is refused without the person, if only they may ask
    /// for it: it takes the serial of something they did.
    pub(crate) fn only_theirs(&self) -> Option<&'static str> {
        match self {
            ShellRequest::Activate(_) | ShellRequest::Close(_) => {
                Some("only the person raises and closes windows")
            }
            ShellRequest::Clear | ShellRequest::ShowDesktop(..) | ShellRequest::ShowGroup(_) => {
                Some("only the person clears the desk, shows a group and goes to another desktop")
            }
            // What starts quietly takes no serial: the window server opens
            // it behind the windows.
            ShellRequest::Launch { how: How::Quiet, .. }
            | ShellRequest::Run { how: How::Quiet, .. } => None,
            ShellRequest::Launch { .. } | ShellRequest::Run { .. } => {
                Some("only the person starts apps from the desktop")
            }
            ShellRequest::Paste(_) | ShellRequest::OfferCopy { instead: None, .. } => {
                Some("only the person chooses what was copied last")
            }
            ShellRequest::OpenMenu(..) => Some("only the person opens a window's menu"),
            ShellRequest::ShowClients => Some("only the person opens the list of the AI clients"),
            ShellRequest::StopCapture(_) => Some("only the person stops what an app captures"),
            ShellRequest::TakePicture(_)
            | ShellRequest::ChooseShot(_)
            | ShellRequest::TakeShot
            | ShellRequest::LeaveShot
            | ShellRequest::SaveShot(_) => Some("only the person takes pictures of the screen"),
            _ => None,
        }
    }

    /// Refuses, when it is not for the person, what only they may ask for:
    /// the window server passes it over without their serial, and one of
    /// theirs is not to be spent on what they did not ask for.
    ///
    /// Refuses also a folder that no path of the protocol is: the window
    /// server ends the desktop for one, and a disk's name can hold anything.
    pub(crate) fn check(&self, by_person: bool) -> Result<(), PlatformError> {
        let refused = |kind, why| Err(PlatformError::Io(io::Error::new(kind, why)));
        if let Some(only) = self.only_theirs().filter(|_| !by_person) {
            return refused(io::ErrorKind::PermissionDenied, only);
        }
        match self {
            ShellRequest::Launch { folder: Some(folder), .. } if !is_folder(folder) => {
                refused(io::ErrorKind::InvalidInput, "no app starts in a folder of that name")
            }
            _ => Ok(()),
        }
    }
}

/// Whether the window server takes `folder` for one a program starts in.
fn is_folder(folder: &Path) -> bool {
    folder.is_absolute()
        && folder.to_str().is_some_and(|folder| {
            folder.len() <= FOLDER_MOST && !folder.chars().any(char::is_control)
        })
}

/// Refuses a place that the window server ends the desktop for: with a
/// length longer than a surface has, or with one from edge to edge where the
/// panel is not at both.
pub(crate) fn check_place(place: &PanelPlace) -> Result<(), PlatformError> {
    let at = |edges: u32| place.edges & edges == edges;
    let ((width, height), across, down) =
        (place.size, at(edge::LEFT | edge::RIGHT), at(edge::TOP | edge::BOTTOM));
    let why = if width.max(height) > LENGTH_MOST {
        "a panel is longer than a surface can be"
    } else if (width > 0 || across) && (height > 0 || down) {
        return Ok(());
    } else {
        "a panel with no size is not at both of its edges"
    };
    Err(PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why)))
}

/// A picture in a memory file sealed against every change, with rows of
/// 32-bit pixels, `0xXXRRGGBB` for one behind the windows.
#[derive(Clone, Debug)]
pub struct Picture {
    /// The file.
    pub file: Arc<OpenFile>,
    /// Its size, which is the screen's [`Screen::pixels`] for one behind the
    /// windows.
    pub size: Size,
    /// The bytes from a row to the next.
    pub stride: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_s_scale_is_in_steps_of_a_120th() {
        let screen = |points: u32, pixels: u32| Screen {
            id: ScreenId(1),
            name: "DP-1".into(),
            place: (0, 0),
            size: Size { width: points, height: 1 },
            pixels: Size { width: pixels, height: 1 },
        };
        assert_eq!(screen(1920, 1920).scale(), 1.0);
        // 1280 pixels at 1.5 are 853 points, rounded.
        assert_eq!(screen(853, 1280).scale(), 1.5);
        assert_eq!(screen(0, 2).scale(), 2.0);
    }

    #[test]
    fn an_app_starts_in_no_folder_that_the_window_server_ends_the_desktop_for() {
        let starts_in = |folder: &str| {
            let launch = ShellRequest::Launch {
                token: 1,
                launcher: "terminal".into(),
                task: None,
                folder: Some(folder.into()),
                how: How::Person,
            };
            launch.check(true).is_ok()
        };
        let longest = "/f".repeat(FOLDER_MOST / 2);
        assert!(starts_in("/volumes/My stick") && starts_in("/") && starts_in(&longest));
        for folder in ["", "home", "/a\nb", "/a\u{1b}[2J", &format!("{longest}/")] {
            assert!(!starts_in(folder), "{folder:?}");
        }
    }

    #[test]
    fn only_what_is_for_the_person_raises_closes_and_starts() {
        let launch = ShellRequest::Launch {
            token: 1,
            launcher: "org.dukovo.notes".into(),
            task: None,
            folder: None,
            how: How::Person,
        };
        let run = ShellRequest::Run {
            token: 2,
            command: Arc::new(std::fs::File::open(sysapi::fd::NULL_DEVICE).unwrap().into()),
            launcher: String::new(),
            terminal: false,
            how: How::Person,
        };
        let theirs = [
            ShellRequest::Activate(1),
            ShellRequest::Close(1),
            ShellRequest::Clear,
            ShellRequest::ShowDesktop(ScreenId(1), 0),
            ShellRequest::ShowGroup(1),
            ShellRequest::OpenMenu(1, ScreenId(1), (0, 0)),
            launch,
            run,
            ShellRequest::Paste(Arc::default()),
            ShellRequest::OfferCopy { offer: Arc::default(), instead: None },
            ShellRequest::TakePicture(Shot::Part),
            ShellRequest::ChooseShot(ShotChoice::Delay(3)),
            ShellRequest::TakeShot,
            ShellRequest::LeaveShot,
            ShellRequest::SaveShot(1),
        ];
        for request in &theirs {
            assert!(request.check(true).is_ok(), "{request:?}");
            assert!(request.check(false).is_err(), "{request:?}");
        }
        let anyone = [
            ShellRequest::Minimize(1),
            ShellRequest::Maximize(1, true),
            ShellRequest::ShowEverywhere(1, true),
            ShellRequest::OfferCopy { offer: Arc::default(), instead: Some(1) },
            ShellRequest::DropCopy,
            ShellRequest::Peek(1, true),
            ShellRequest::Arrange(ScreenId(1), Some(WindowLayout::Halves)),
            ShellRequest::LeaveScene(ScreenId(1), 0),
        ];
        for request in &anyone {
            assert!(request.check(false).is_ok(), "{request:?}");
        }
    }
}
