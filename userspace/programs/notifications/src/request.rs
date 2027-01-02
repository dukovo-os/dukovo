// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program asks notifyd for, and what notifyd tells it.

use serde::{Deserialize, Serialize};

use crate::note::Notification;
use crate::settings::{Change, Settings};
use crate::{ACTIONS_MAX, KEY_MAX, KIND_MAX, PICTURE_MAX};

/// A request to notifyd: a line of JSON with what it asks as `ask`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "kebab-case")]
pub enum Request {
    /// Shows a notification, or keeps it until its time. Answered with its
    /// number, [`Told::Id`]. The bytes of its picture follow the line.
    Send(Box<Send>),
    /// Takes back the sender's own notification of this key, shown or not
    /// yet.
    Withdraw {
        /// The key it was sent with.
        key: String,
    },
    /// The notifications kept, oldest first, each a line of its own
    /// ([`Notification`]).
    List(List),
    /// Keeps the connection open for further requests, and for what people
    /// answer to the sender's notifications ([`Told::Answer`]) and when
    /// they are gone ([`Told::Closed`]).
    Answers,

    /// Makes the connection the desktop's of session `session` of
    /// `account`: root's alone to ask. It is told the settings, what is
    /// kept, [`Told::Ready`], and then each thing as it happens.
    Desktop {
        /// Whose notifications it shows.
        account: u32,
        /// The number of their session, which answers to the system have.
        session: u64,
    },
    /// The desktop's: the person pressed the action `action` of a
    /// notification, or the notification itself, which is then done with.
    Press {
        /// The notification's number.
        id: u64,
        /// The action's ID.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        /// What the sender brings its window in front by
        /// ([`Answer::activation`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activation: Option<String>,
    },
    /// The desktop's: the person replied, and is done with it.
    Reply {
        /// The notification's number.
        id: u64,
        /// What they wrote.
        text: String,
    },
    /// The desktop's: these are done with.
    Clear {
        /// Their numbers.
        ids: Vec<u64>,
    },
    /// The desktop's: all that are kept are done with, but those that show
    /// how far something is.
    ClearAll,
    /// The desktop's: the person has the center open, and has seen what is
    /// kept.
    Seen,
    /// The desktop's: the picture of a notification ([`Told::Picture`]).
    Picture {
        /// The notification's number.
        id: u64,
    },
    /// The desktop's: whether a window fills a screen.
    FullScreen {
        /// One does.
        on: bool,
    },

    /// The account's settings ([`Told::Settings`]).
    Settings,
    /// The account's settings, and again each time that they change. The
    /// connection stays open for that and takes no other request.
    FollowSettings,
    /// Changes one of them. An app in a sandbox may not.
    Set {
        /// The change.
        change: Change,
    },
    /// Root's: the account is no more, or a guest left. What notifyd keeps
    /// of it goes.
    Forget {
        /// The account.
        account: u32,
    },
}

/// Which notifications a list has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    /// The newest this many of those kept; all if not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Then go on with each new one as it comes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
}

/// How urgent a notification is, as the freedesktop.org notification
/// specification's urgency levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    /// It is kept, and shows no banner.
    Low,
    /// It shows a banner for a while.
    #[default]
    Normal,
    /// Shown until it is answered, and through do not disturb. It counts
    /// from the system, and from an app the person lets.
    Critical,
}

impl Urgency {
    /// The urgency named `name`.
    pub fn parse(name: &str) -> Option<Urgency> {
        match name {
            "low" => Some(Urgency::Low),
            "normal" => Some(Urgency::Normal),
            "critical" => Some(Urgency::Critical),
            _ => None,
        }
    }
}

/// A notification to show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Send {
    /// Its first line.
    pub title: String,
    /// The text under the title, which may hold newlines.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// The name the program goes by, if not its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// How urgent it is; normal if not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urgency: Option<Urgency>,
    /// How many seconds to show it, 0 for until it is answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u32>,
    /// The terminal the sender runs on, as `pts/3`: consoled does not show
    /// the notification while that terminal's console is the one shown
    /// (ADR 0263).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// The accounts, by number, that alone are shown it, besides root.
    /// Root's to set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<u32>,

    /// The sender's own name for it: the next of the same key takes its
    /// place, and `withdraw` takes it back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The number of one of the sender's own that it takes the place of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<u64>,
    /// What it belongs to, such as a conversation: those of one thread are
    /// shown together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Which of the kinds of notices it is that the app's manifest names, by
    /// its ID there: the person turns each off by itself. One without a kind
    /// is held by what they chose for the app as a whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its buttons, [`ACTIONS_MAX`] at most.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// The ID of the action that a press on the notification itself is.
    /// Without one a press brings the sender's window forward.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// A field to reply in, with these words while it is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// How far what it tells of is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// A picture, whose bytes follow the line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    /// When it shows; at once if not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<When>,
    /// How often it shows again after `at`, until it is withdrawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
}

impl Send {
    /// Why notifyd refuses it, if it does: a part that is longer than
    /// notifyd keeps and that cutting would change the sense of, or parts
    /// that do not go together. Titles, bodies and labels are cut instead.
    ///
    /// # Errors
    ///
    /// The reason, for its sender's programmer.
    pub fn check(&self) -> Result<(), String> {
        let ids = self.actions.iter().map(|action| ("an action's ID", Some(&action.id)));
        let names = [("the key", self.key.as_ref()), ("the thread", self.thread.as_ref())];
        for (what, name) in names.into_iter().chain(ids).chain([("`open`", self.open.as_ref())]) {
            check_name(what, name)?;
        }
        self.kind.as_deref().map_or(Ok(()), check_kind)?;
        if self.actions.len() > ACTIONS_MAX {
            return Err(format!("a notification has {ACTIONS_MAX} buttons at most"));
        }
        for (i, action) in self.actions.iter().enumerate() {
            if self.actions[..i].iter().any(|before| before.id == action.id) {
                return Err(format!("two buttons have the ID {:?}", action.id));
            }
            if action.label.trim().is_empty() {
                return Err(format!("the button {:?} has no words", action.id));
            }
        }
        match self.picture {
            Some(picture) if picture.bytes == 0 || picture.bytes > PICTURE_MAX => {
                return Err(format!("a picture has 1 to {PICTURE_MAX} bytes"));
            }
            _ => {}
        }
        match &self.repeat {
            Some(_) if self.at.is_none() => {
                Err("a notification that repeats needs a first time".into())
            }
            Some(repeat) => repeat.check(),
            None => Ok(()),
        }
    }
}

/// Holds the ID of a kind of notices to what a manifest has for one.
///
/// # Errors
///
/// What such an ID is.
pub fn check_kind(kind: &str) -> Result<(), String> {
    let first = kind.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit());
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if first && kind.len() <= KIND_MAX && kind.chars().all(word) {
        return Ok(());
    }
    Err(format!(
        "a kind of notices is one word of lowercase letters, digits and '-', {KIND_MAX} \
         characters at most, that starts with a letter or a digit"
    ))
}

/// Holds a name a program gave to what notifyd takes.
fn check_name(what: &str, name: Option<&String>) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if name.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if name.chars().count() > KEY_MAX {
        return Err(format!("{what} has more than {KEY_MAX} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err(format!("{what} has a control character"));
    }
    Ok(())
}

/// A button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// The sender's name for it, which its answer has.
    pub id: String,
    /// Its words, [`LABEL_MAX`] characters at most.
    pub label: String,
    /// What the desktop does by itself at a press, in place of an answer to
    /// the sender. The system's alone to ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub does: Option<Does>,
}

/// What the desktop does at a press on one of the system's notifications.
/// It asks for it as the person, so nothing here gives a person what they
/// may not do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Does {
    /// Opens the folder.
    OpenFolder(String),
    /// Opens the folder with what takes the most room in it first.
    OpenBySize(String),
    /// Shows the photos on the phone or camera whose folder this is, the new
    /// ones chosen to be brought in.
    BringInPhotos(String),
    /// Asks whether to empty the Trash.
    EmptyTrash,
    /// Shows the work on files that runs, waits or ended (docd(8)).
    ShowWork,
    /// Goes on with the work of this number, which was cut off.
    GoOn(u64),
    /// Leaves the work of this number as it was cut off.
    LeaveIt(u64),
    /// Makes the volume of this name safe to pull out.
    Eject(String),
    /// Puts the updates that wait into place, and starts the computer again
    /// where they need that.
    UpdateNow,
    /// The same in the coming night's window.
    UpdateTonight,
}

/// How far something is: `{"percent":40}` or `"unknown"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Progress {
    /// This much of 100 is done; more counts as 100.
    Percent(u8),
    /// It goes on, and nobody knows how long.
    Unknown,
}

/// A picture that follows a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// The format of its file.
    pub kind: Kind,
    /// How many bytes follow, from 1 to [`PICTURE_MAX`].
    pub bytes: u32,
}

/// The format of a picture's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
}

impl Kind {
    /// The kind of the file `bytes` begins, if it is one.
    pub fn of(bytes: &[u8]) -> Option<Kind> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Kind::Png)
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            Some(Kind::Jpeg)
        } else {
            None
        }
    }
}

/// When a notification shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// At one instant, the same everywhere: in seconds since 1970, UTC.
    Instant(i64),
    /// At a date and time of the computer's zone, whatever that is then, as
    /// `2026-12-24T08:00`.
    Local(String),
}

/// How often a notification with a time shows again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    /// Each day.
    Daily,
    /// Each week, on each of these days, from 1 for Monday to 7.
    Weekly(Vec<u8>),
    /// Each month, on the first time's day of the month, or a shorter
    /// month's last day.
    Monthly,
    /// Each year on its date, or February 28 for February 29 in a year
    /// without one.
    Yearly,
    /// After each span of this many seconds, a minute at least.
    Every(u32),
}

/// The shortest span a notification repeats after, in seconds.
const EVERY_MIN: u32 = 60;

impl Repeat {
    fn check(&self) -> Result<(), String> {
        match self {
            Repeat::Weekly(days)
                if days.is_empty() || days.iter().any(|d| !(1..=7).contains(d)) =>
            {
                Err("a week's days are numbered from 1, Monday, to 7, and one is needed".into())
            }
            Repeat::Every(seconds) if *seconds < EVERY_MIN => {
                Err(format!("a notification repeats after {EVERY_MIN} seconds at the earliest"))
            }
            _ => Ok(()),
        }
    }
}

/// What notifyd tells a program: a line of JSON. A list's lines are
/// [`Notification`]s instead.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The number of the notification it was sent: `{"id":4}`.
    Id(u64),
    /// Why it does not do what it was asked: `{"error":"..."}`. A
    /// connection that was not kept open ends after it.
    Error(String),
    /// It did what it was asked: `"done"`.
    Done,

    /// A person answered one of the sender's notifications.
    Answer(Answer),
    /// One of the sender's notifications is gone: the person was done with
    /// it, or it made room.
    Closed {
        /// Its number.
        id: u64,
        /// The sender's key for it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },

    /// The account's settings, and again when they change.
    Settings(Box<Settings>),
    /// A notification, or what takes the place of the one with its number.
    Notification(Box<Notification>),
    /// These are gone.
    Gone(Vec<u64>),
    /// All that is kept was told.
    Ready,
    /// The apps, by their bundles' IDs, that are there to hear a person's
    /// answer: after the settings, and at each change. An answer for another
    /// waits a while for the app, which the desktop starts at the press.
    Listening(Vec<String>),
    /// The picture of a notification, whose bytes follow the line; 0 bytes
    /// for one that has none any more.
    Picture {
        /// The notification's number.
        id: u64,
        /// How many bytes follow.
        bytes: u32,
    },
    /// This many reminders came due while the person was away for more than
    /// a day, and are not shown.
    Missed(u32),
    /// Do not disturb is over, and this many came meanwhile.
    QuietOver(u32),
}

/// A person's answer to a notification.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// The notification's number.
    pub id: u64,
    /// The sender's key for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The ID of the action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// An activation token (`xdg-activation-v1`) of the press, by which a
    /// window of the sender's comes in front.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activation: Option<String>,
    /// What the person wrote, [`REPLY_MAX`] characters at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// Whose answer it is, for the system's programs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
    /// The number of the session they answered in, for the system's
    /// programs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<u64>,
}
