// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of Settings about AI assistants, as actionsd(8) tells it and does
//! what the person presses there.
//!
//! Settings runs `actions page`, which prints the page as lines of JSON for as
//! long as it runs: [`Reply::Page`] and then a [`Reply::Client`] for each
//! client, and all of it again whenever any of it is another. `actions page log
//! CLIENT` prints a [`Reply::Did`] for each thing that the log has of the client,
//! and `actions page ACT` has one [`Act`] done, also written as JSON.
//!
//! actionsd answers Settings alone, which it knows by the kernel's report of
//! the connection and not by what it says. What lets a client do more takes
//! the person's own press besides ([`Act::press`]), which the window server
//! vouches for. When Settings is told to type something in a terminal window,
//! look at `naming::is_settings` in actionsd.
//!
//! [`Reply::Page`]: crate::manage::Reply::Page
//! [`Reply::Client`]: crate::manage::Reply::Client
//! [`Reply::Did`]: crate::manage::Reply::Did

use serde::{Deserialize, Serialize};

/// Something the person does on the page. Each client is named by its key
/// ([`Client::key`]) and each app by its bundle's ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Act {
    /// Stops every client, as Super+Shift+Escape does.
    StopAll,
    /// Ends what a client does now, and has it ask about each change again.
    Stop {
        /// The client.
        client: String,
    },
    /// Takes back what a client may do, in one app or in all.
    TakeBack {
        /// The client.
        client: String,
        /// The app.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// Has the client ask again about what it does in the app.
    AskAgain {
        /// The client.
        client: String,
        /// The app.
        app: String,
        /// What of it.
        class: Class,
    },
    /// Has the client not ask about it again, for as long as [`Until`] says.
    Loosen {
        /// The client.
        client: String,
        /// The app.
        app: String,
        /// What of it: [`Class::Reads`] or [`Class::Changes`].
        class: Class,
        /// The serial of the event that Settings was told of the press by.
        press: u32,
    },
    /// Has every client ask about every change, also about those that the
    /// person said not to ask about.
    AskEach,
    /// Ends that.
    AskAsLoosened {
        /// The serial of the event that Settings was told of the press by.
        press: u32,
    },
}

impl Act {
    /// The press of the person's that it takes, if it lets clients do more.
    #[must_use]
    pub fn press(&self) -> Option<u32> {
        match self {
            Act::Loosen { press, .. } | Act::AskAsLoosened { press } => Some(*press),
            _ => None,
        }
    }
}

/// What the page says of all clients.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// Whether the person stopped every client.
    pub stopped: bool,
    /// Whether each change is asked about, also a loosened one.
    pub asks_each: bool,
    /// What the person took back that the disk has not taken yet, each in
    /// words: clients have it again once the desktop starts anew before it
    /// does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_kept: Vec<String>,
    /// How many clients come after it.
    pub clients: usize,
}

/// A client that may use the person's apps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    /// What tells it from every other for good, by which Settings' own notes
    /// of what it changed name it too.
    pub key: String,
    /// Its name, the same as another's if they are called the same.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// The name of the app it works in now, if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub works: Option<String>,
    /// How many actions it ran today.
    pub today: u32,
    /// When it last asked for anything, in seconds since 1970.
    pub used: u64,
    /// The apps it may use, in the order they were granted.
    pub apps: Vec<App>,
    /// What it did last, the last first.
    pub done: Vec<Done>,
}

/// What a client is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Kind {
    /// An app that says that it is a client.
    App {
        /// Its bundle's ID.
        id: String,
    },
    /// Code of others' that such an app runs.
    Plugin {
        /// The bundle's ID of the app.
        id: String,
        /// The app's name.
        app: String,
    },
    /// The person, typing `actions` in a terminal window.
    Terminal,
    /// A program that the person started, outside any box.
    Program,
    /// Whatever runs in this box.
    Boxed {
        /// Its folders.
        folders: Vec<String>,
        /// Its program and the arguments, none for a shell.
        program: Vec<String>,
    },
}

/// An app that a client may use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// Its bundle's ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// When the person let the client use it, in seconds since 1970.
    pub since: u64,
    /// When the client last used it.
    pub used: u64,
    /// What there is to do in it, only what there is.
    pub classes: Vec<Actions>,
}

/// The actions of an app that a client is asked about in the same way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actions {
    /// How it is asked about them.
    pub class: Class,
    /// The titles of the first of them ([`TITLES_MOST`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<String>,
    /// How many there are.
    pub count: usize,
    /// What the person said not to ask about again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loosened: Option<Loosened>,
}

/// The most titles that name what a class has.
pub const TITLES_MOST: usize = 8;

/// How a client is asked about an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Class {
    /// Not at all: it shows, or tells nothing of the person.
    Looks,
    /// Each time, or not again if the person says so: it reads what is theirs.
    Reads,
    /// The same, for what changes something.
    Changes,
    /// In each of its conversations anew: it reads what the person never lets
    /// a client read for longer.
    EachConversation,
    /// Each time, whatever the person would choose.
    AlwaysAsked,
    /// It is not offered to clients at all.
    NeverOffered,
}

/// What a client does not ask about again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loosened {
    /// How many of the actions, all of them if as many as there are.
    pub count: usize,
    /// When the person said so of the first of them, in seconds since 1970.
    pub since: u64,
    /// Until when it holds.
    pub until: Until,
}

/// How long something stays loosened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Until {
    /// Until the person takes it back.
    TakenBack,
    /// Until the client ends.
    ClientEnds,
    /// Until the conversation of the client's ends that it was said in.
    ConversationEnds,
    /// Until the screen locks, and to this time at the most, in seconds since
    /// 1970.
    Locks {
        /// The time.
        at: u64,
    },
}

/// Something a client did, or was refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Done {
    /// When, in seconds since 1970.
    pub at: u64,
    /// The bundle's ID of the app it was in.
    pub app: String,
    /// The app's name.
    pub name: String,
    /// The action's ID.
    pub action: String,
    /// The action's title.
    pub title: String,
    /// Who said yes or no to it.
    pub answer: Answer,
    /// Whether it ran.
    pub ran: bool,
    /// How many more things that changed nothing it did within the same minute
    /// where this stands for those, of which nothing else is known; 0 for a
    /// thing of its own.
    #[serde(default, skip_serializing_if = "is_none")]
    pub more: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde calls it with a reference")]
fn is_none(more: &u32) -> bool {
    *more == 0
}

impl Done {
    /// What stands for `count` things at `at` that are not listed one by one.
    #[must_use]
    pub fn more(at: u64, count: u32) -> Done {
        let [app, name, action, title] = [const { String::new() }; 4];
        Done { at, app, name, action, title, answer: Answer::NotAsked, ran: true, more: count }
    }
}

/// Who decided about an action of a client's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// Nobody was asked.
    NotAsked,
    /// The person said yes on a card.
    Yes,
    /// The person said no.
    No,
    /// They were asked, and did not answer.
    Unanswered,
    /// The system does not allow it, or clients may not.
    NotAllowed,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_what_lets_clients_do_more_takes_a_press() {
        let (client, app) = ("0f".to_owned(), "org.example.notes".to_owned());
        let class = Class::Changes;
        let loosen = Act::Loosen { client: client.clone(), app: app.clone(), class, press: 7 };
        assert_eq!(loosen.press(), Some(7));
        assert_eq!(Act::AskAsLoosened { press: 8 }.press(), Some(8));
        for act in [
            Act::StopAll,
            Act::Stop { client: client.clone() },
            Act::TakeBack { client: client.clone(), app: None },
            Act::AskAgain { client, app, class },
            Act::AskEach,
        ] {
            assert_eq!(act.press(), None, "{act:?}");
        }
    }

    #[test]
    fn an_act_that_loosens_without_a_press_does_not_read() {
        let loosens = json!({
            "does": "loosen", "client": "0f", "app": "org.example.notes", "class": "changes",
        });
        assert!(serde_json::from_value::<Act>(loosens).is_err());
        assert!(serde_json::from_value::<Act>(json!({ "does": "ask-as-loosened" })).is_err());
    }
}
