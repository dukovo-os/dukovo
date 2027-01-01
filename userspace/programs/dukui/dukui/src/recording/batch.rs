// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a recording holds: a head, which says what the app began with, and
//! then the batches it ran, each with what came into it from outside.
//!
//! Only what came from outside is written down: what the person and other
//! apps did, what tasks and subscriptions brought, and what the windows and
//! the system around them were. What the app's own commands sent from there
//! is made again as the recording is played.
//!
//! Nothing here has an address in memory or a number that another run gives
//! out otherwise: a window is known by its place in the order the app's
//! windows opened, a component or a model by its type and by how many of
//! that type there were before it ([`Name`]), and a task by the command
//! that spawned it.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

pub(crate) use super::around::Changes;
use super::kept::{Own, Unkept};
use crate::command::AnyCommand;
use crate::deferred::{Idiom, SizeClass};
use crate::inspector::record::Via;
use crate::origin::Origin;
use crate::runtime::EditBy;
use crate::{DateTime, Url};

/// The version of the file's form.
pub(crate) const FORMAT: u32 = 2;

/// A word of the app's code, which a recording that is read brings its own
/// copy of.
pub(crate) type Word = Cow<'static, str>;

/// What the app began with: the first line of a recording's file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Head {
    /// [`FORMAT`], under a name that tells the file from any other.
    #[serde(rename = "dukui-recording")]
    pub(crate) format: u32,
    /// The app's ID.
    pub(crate) app: String,
    /// The time by which its models started.
    #[serde(with = "own")]
    pub(crate) at: DateTime,
    /// The state of the app's random generator.
    pub(crate) random: String,
    /// The app's stored files as they were, each by its name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) stored: std::collections::BTreeMap<String, String>,
    /// The values of the system's that its models started with.
    #[serde(default, skip_serializing_if = "Changes::is_empty")]
    pub(crate) around: Changes,
}

/// A component or a model.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Name {
    /// Its type, without the modules it is in: moving it changes nothing.
    #[serde(rename = "type")]
    pub(crate) kind: Word,
    /// How many of that type the app had before it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) nth: u32,
}

/// A command, by its ID and what it carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Told {
    pub(crate) id: Word,
    #[serde(default, skip_serializing_if = "Json::is_null")]
    pub(crate) with: Json,
    /// The type of something it carries that no recording can hold: the
    /// playing ends before this command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) lost: Option<Word>,
}

impl Told {
    pub(crate) fn of(command: &dyn AnyCommand) -> Told {
        let id = Cow::Borrowed(command.id());
        match command.write_down() {
            Ok(with) => Told { id, with, lost: None },
            Err(Unkept(kind)) => Told { id, with: Json::Null, lost: Some(kind.into()) },
        }
    }
}

/// How a command came, as far as a recording tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum How {
    Control,
    Shortcut,
    Menu,
    Palette,
    Reader,
    Drop,
    Window,
    Timer,
    System,
    Frame,
    Stream,
    Task,
    App,
}

impl From<Via> for How {
    fn from(via: Via) -> How {
        match via {
            Via::Control(_) => How::Control,
            Via::Shortcut => How::Shortcut,
            Via::Menu => How::Menu,
            Via::Palette => How::Palette,
            Via::Reader => How::Reader,
            Via::Drop => How::Drop,
            Via::Window => How::Window,
            Via::Timer => How::Timer,
            Via::System => How::System,
            Via::Frame => How::Frame,
            Via::Stream => How::Stream,
            Via::Task => How::Task,
            _ => How::App,
        }
    }
}

impl From<How> for Via {
    fn from(how: How) -> Via {
        match how {
            // The kind of control is not told.
            How::Control => Via::Control("control"),
            How::Shortcut => Via::Shortcut,
            How::Menu => Via::Menu,
            How::Palette => Via::Palette,
            How::Reader => Via::Reader,
            How::Drop => Via::Drop,
            How::Window => Via::Window,
            How::Timer => Via::Timer,
            How::System => Via::System,
            How::Frame => Via::Frame,
            How::Stream => Via::Stream,
            How::Task => Via::Task,
            How::App => Via::App,
        }
    }
}

/// Who began a command's chain.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum By {
    #[default]
    Person,
    App,
    /// A client, by its name.
    Client(String),
    /// A web page, by its address.
    Page(String),
}

impl By {
    fn is_person(&self) -> bool {
        *self == By::Person
    }

    /// The origin it names, or none for an address that is none.
    pub(crate) fn origin(&self) -> Option<Origin> {
        Some(match self {
            By::Person => Origin::Person,
            By::App => Origin::App,
            By::Client(name) => Origin::client(name),
            By::Page(url) => Origin::page(&url.parse::<Url>().ok()?),
        })
    }
}

impl From<&Origin> for By {
    fn from(origin: &Origin) -> By {
        match origin {
            Origin::Person => By::Person,
            Origin::App => By::App,
            Origin::Client(client) => By::Client(client.name().to_owned()),
            Origin::Page(url) => By::Page(url.to_string()),
        }
    }
}

/// What a task brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Brought {
    /// Its result, as its work ended.
    Result,
    /// An item of its stream.
    Item,
    /// How far it is.
    Report,
    /// The end of its stream.
    End,
}

/// What the app had asked, and was answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Asked {
    /// The chooser of files over a window, with the folder the person was
    /// in as they answered.
    Files { window: usize, folder: Option<String> },
    /// The person's permission, by its kind.
    Permission(Json),
    /// To sign in on a page.
    SignIn,
    /// The emoji picker of a window.
    Emoji { window: usize },
    /// The sheet of Print over a window.
    Print { window: usize },
}

/// What a window opened with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Opened {
    /// A window of a kind the app describes in `main`.
    Own(OwnKind),
    /// The file at this path, which this one sent.
    File {
        path: Json,
        #[serde(default, skip_serializing_if = "By::is_person")]
        by: By,
    },
    /// This link, which this one sent.
    Link {
        link: Url,
        #[serde(default, skip_serializing_if = "By::is_person")]
        by: By,
    },
    /// All the files and links of one request, which this one sent.
    Together {
        opened: Json,
        #[serde(default, skip_serializing_if = "By::is_person")]
        by: By,
    },
    /// What the app's last run left of a window, as the file of its windows
    /// has it, with the window it belongs to.
    Again {
        window: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<usize>,
    },
}

/// One of the kinds of window an app describes in `main`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum OwnKind {
    /// The kind it opens with.
    First,
    Preferences,
    About,
}

/// Something that came from outside.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Input {
    /// A window opened that no command of the app's asked for.
    Open(Opened),
    /// The next window opened of those that commands of the app's had asked
    /// for: they open one after the other, with a batch after each.
    OpenAsked,
    /// A window closed that no command of the app's closed by itself.
    Close(usize),
    /// A window went out of sight, or came back.
    Hide {
        window: usize,
        hidden: bool,
    },
    /// A window has another size class or idiom, or went in or out of full
    /// screen.
    Class {
        window: usize,
        #[serde(with = "own")]
        size: SizeClass,
        #[serde(with = "own")]
        idiom: Idiom,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        full_screen: bool,
        #[serde(default, skip_serializing_if = "is_zero")]
        covered: u32,
    },
    /// The person used a window.
    Use(usize),
    /// The next edit is an undo step of its own.
    EndRun,
    /// A command that begins a chain, as of a control or a menu.
    Sent {
        to: Name,
        command: Told,
        how: How,
        #[serde(default, skip_serializing_if = "By::is_person")]
        by: By,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<usize>,
        /// The edit of the control that sent it, which may merge with the
        /// one before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edit: Option<Json>,
        /// It says what the app was opened with.
        #[serde(default, skip_serializing_if = "is_false")]
        opened: bool,
    },
    /// What a subscription or a sender of the app's brought.
    Heard {
        to: Name,
        command: Told,
        how: How,
        #[serde(default, skip_serializing_if = "is_false")]
        by_person: bool,
    },
    /// What a task brought to `to`, which spawned it with the command
    /// `spawned` as its `nth` with that command.
    Task {
        to: Name,
        spawned: Word,
        #[serde(default, skip_serializing_if = "is_zero")]
        nth: u32,
        brought: Brought,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<Told>,
    },
    Answer {
        asked: Asked,
        command: Told,
    },
    /// The person picked an emoji in a window, or closed the picker, for a
    /// command of theirs that asked: the one it makes is the next.
    Picked(usize),
    /// The person answered the `nth` of the cards that waited.
    Card {
        nth: usize,
        answer: dukui_actions_protocol::Answer,
    },
    /// Another program wrote the file of a stored model, which holds this
    /// from then on, as its file has it.
    Stored {
        model: Name,
        holds: String,
        /// Whether Settings wrote it for the person.
        #[serde(default, skip_serializing_if = "is_false")]
        by_person: bool,
    },
    /// The person undid a step, or did it again.
    Undo {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<usize>,
        #[serde(default, skip_serializing_if = "is_false")]
        redo: bool,
    },
}

/// One batch of the runtime's: a line of a recording's file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Batch {
    /// The time it began.
    #[serde(with = "own")]
    pub(crate) at: DateTime,
    /// What came since the batch before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) before: Vec<Input>,
    /// The values of the system's that are others as it began.
    #[serde(default, skip_serializing_if = "Changes::is_empty")]
    pub(crate) around: Changes,
    /// The state of the app's random generator as it began, when anything
    /// was drawn since the batch before began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) random: Option<String>,
    /// What it took in, before its first commands ran, and then after each
    /// time that views were built.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) rounds: Vec<Vec<Input>>,
    /// How many commands it ran.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) steps: u32,
    /// The check number after it, once every hundred commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) check: Option<u64>,
}

impl Batch {
    pub(crate) fn new(at: DateTime) -> Batch {
        Batch {
            at,
            before: Vec::new(),
            around: Changes::new(),
            random: None,
            rounds: Vec::new(),
            steps: 0,
            check: None,
        }
    }

    /// Whether playing it would change nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.before.is_empty()
            && self.around.is_empty()
            && self.random.is_none()
            && self.rounds.iter().all(Vec::is_empty)
            && self.steps == 0
    }
}

/// The form of what sent an edit.
impl Own for EditBy {
    fn keep(&self) -> Result<Json, Unkept> {
        match self {
            EditBy::Value => Ok("value".into()),
            EditBy::Text { control, mark } => Ok(serde_json::json!({
                "control": control,
                "kind": mark.kind.keep()?,
                "starts": mark.starts_new_step,
                "whole": mark.whole,
            })),
        }
    }

    fn back(from: &Json) -> Option<EditBy> {
        if from == "value" {
            return Some(EditBy::Value);
        }
        let mark = crate::element::RunMark {
            kind: Own::back(from.get("kind")?)?,
            starts_new_step: from.get("starts")?.as_bool()?,
            whole: from.get("whole")?.as_bool()?,
        };
        Some(EditBy::Text { control: from.get("control")?.as_u64()?, mark })
    }
}

/// A field by its [`Own`] form.
mod own {
    use serde::de::Error as _;
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value as Json;

    use crate::recording::kept::{Own, Unkept};

    pub(super) fn serialize<T: Own, S: Serializer>(value: &T, to: S) -> Result<S::Ok, S::Error> {
        let form = value.keep().map_err(|Unkept(kind)| S::Error::custom(kind))?;
        form.serialize(to)
    }

    pub(super) fn deserialize<'de, T: Own, D: Deserializer<'de>>(from: D) -> Result<T, D::Error> {
        let form = Json::deserialize(from)?;
        T::back(&form).ok_or_else(|| D::Error::custom(format!("no {}", std::any::type_name::<T>())))
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde calls it with a reference")]
fn is_zero(number: &u32) -> bool {
    *number == 0
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde calls it with a reference")]
pub(super) fn is_false(value: &bool) -> bool {
    !*value
}
