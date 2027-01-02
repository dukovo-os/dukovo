// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A notification as notifyd keeps it and gives it.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ROOT;
use crate::request::{Action, Picture, Progress, Urgency};

/// A notification as notifyd keeps it and sends it to those who may read
/// it: a line of JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notification {
    /// Its number, which no other of the account's has. One that takes the
    /// place of another has the other's.
    pub id: u64,
    /// When notifyd took it, or when it was due, RFC 3339 in UTC.
    pub time: String,
    /// The process that sent it, as the kernel gives it.
    pub process: u64,
    /// That process's name, as the kernel gives it.
    pub name: String,
    /// The account the sender acted for when it connected, as the kernel
    /// gives it; none if the kernel did not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
    /// The bundle the sender is an app of, as bundled(8) knows it; none for
    /// a program that is no app in a sandbox, and for an app that bundled
    /// did not name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    /// The desktop of the account sent it, as *windowd*(1) does for a picture
    /// of the screen that was saved: it is the account's own, and shows as the
    /// system's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub desktop: bool,
    /// The name the program said it goes by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// How urgent it is. One whose sender may not send a critical one is
    /// normal.
    pub urgency: Urgency,
    /// Its first line.
    pub title: String,
    /// The text under the title, which may hold newlines.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// How long to show it in seconds; 0 for until it is answered.
    pub seconds: u32,
    /// The sender said how long. Where it did not, `seconds` is notifyd's
    /// own time, and a program that shows notifications may use its own
    /// instead.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub timed: bool,
    /// The terminal the sender said it runs on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// The accounts it is addressed to, if it is. Root alone is told: a
    /// reader does not learn who else has it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<u32>,

    /// The sender's own name for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// What it belongs to: those of one thread are shown together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Which of the kinds of notices it is that the app's manifest names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its buttons.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// The ID of the action that a press on the notification itself is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// A field to reply in, with these words while it is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// How far what it tells of is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// It has a picture, which the desktop asks for by its number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,

    /// Whether it shows as a banner, by the reader's settings, do not
    /// disturb and how many the sender sent lately. One that does not is in
    /// the center alone.
    pub banner: bool,
    /// How many of its sender's before it, and it, came too fast for a
    /// banner of their own: the last banner says so many more came.
    #[serde(skip_serializing_if = "is_zero")]
    pub crowded: u32,
    /// The person has not said yet whether they want this app's: a line
    /// under it asks.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// The person had the center open after it came.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde hands a reference")]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

impl Notification {
    /// Whose it is, for showing it with the others of the same sender and
    /// for the person's choice about them.
    pub fn group(&self) -> Group {
        match &self.bundle {
            Some(bundle) => Group::App(bundle.clone()),
            None if self.desktop || self.user == Some(ROOT) => Group::System,
            None => Group::Program(self.name.clone()),
        }
    }

    /// Who sent it, for showing: the program's name, then the name it said
    /// it goes by if that is another.
    pub fn from(&self) -> String {
        let name = self.bundle.as_deref().map_or(&*self.name, manifest::bundle::id_said);
        match &self.app {
            Some(app) if app != name => format!("{name} ({app})"),
            _ => name.to_owned(),
        }
    }

    /// Whether the account `reader` is sent it: root has every one, and
    /// another account its own, the system's and those addressed to it.
    pub fn is_for(&self, reader: Option<u32>) -> bool {
        match reader {
            None => false,
            Some(ROOT) => true,
            Some(_) if self.to.is_empty() => self.user == reader || self.user == Some(ROOT),
            Some(reader) => self.to.contains(&reader),
        }
    }

    /// It as the account `reader` is sent it, which [`Self::is_for`] says it
    /// may have: whom else it is addressed to is root's alone to know.
    #[must_use]
    pub fn told_to(mut self, reader: u32) -> Notification {
        if reader != ROOT {
            self.to.clear();
        }
        self
    }
}

/// Whose notifications a choice is about, as `settings` names them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Group {
    /// The system's own programs, and the desktop: `system`.
    System,
    /// The app of a bundle: its ID.
    App(String),
    /// A program that is no app, by its process's name: `program/NAME`.
    Program(String),
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Group::System => f.write_str("system"),
            Group::App(bundle) => f.write_str(bundle),
            Group::Program(name) => write!(f, "program/{name}"),
        }
    }
}

impl FromStr for Group {
    type Err = String;

    fn from_str(text: &str) -> Result<Group, String> {
        if text == "system" {
            return Ok(Group::System);
        }
        if let Some(name) = text.strip_prefix("program/") {
            let name = name.to_owned();
            return if name.is_empty() {
                Err("a program needs a name".into())
            } else {
                Ok(Group::Program(name))
            };
        }
        manifest::bundle::check_said(text)?;
        Ok(Group::App(text.to_owned()))
    }
}

impl TryFrom<String> for Group {
    type Error = String;

    fn try_from(text: String) -> Result<Group, String> {
        text.parse()
    }
}

impl From<Group> for String {
    fn from(group: Group) -> String {
        group.to_string()
    }
}
