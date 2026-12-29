// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What notifyd(8) takes and gives (ADR 1205), for notifyd itself and for
//! every program that sends notifications, shows them or keeps their
//! settings.
//!
//! Each side writes lines of JSON: a [`Request`] to notifyd, and what it
//! [`Told`] back. A picture follows the line that names it, as many bytes as
//! the line says, so no descriptor passes and no sender can hold notifyd up
//! with one. [`Lines`] takes such a stream apart, and [`Client`] is a
//! program's end of a connection.
//!
//! A connection ends after its first answer, but where a request keeps it
//! open: [`Request::Answers`], [`Request::Desktop`] and a list that follows.
//!
//! What goes wrong shows in the system's log: notifyd names each program it
//! refuses, once for each flood, and gives the program the reason.

#![forbid(unsafe_code)]

#[cfg(any(target_os = "linux", target_os = "radix"))]
mod client;
mod lines;
mod note;
mod request;
mod settings;
#[cfg(test)]
mod tests;
mod text;

#[cfg(any(target_os = "linux", target_os = "radix"))]
pub use client::{Client, Heard, send};
pub use consent::Asker;
pub use lines::{Item, Lines};
pub use note::{Group, Notification};
pub use request::{
    Action, Answer, Does, Kind, List, Picture, Progress, Repeat, Request, Send, Told, Urgency,
    When, check_kind,
};
pub use settings::{
    App, Change, DoNotDisturb, History, Minute, Quiet, Schedule, Settings, Show, Switch, Turned,
    Why,
};
pub use text::clean;

/// The socket notifyd answers on.
pub const SOCKET: &str = "/system/live/notify/socket";

/// The folder an app's sandbox has in place of the one [`SOCKET`] is in, so
/// that an app sends as any other program does.
pub const APPS_FOLDER: &str = "/system/live/notify/apps";

/// The socket in [`APPS_FOLDER`].
pub const APPS_SOCKET: &str = "/system/live/notify/apps/socket";

/// Root's account, whose notifications are the system's.
pub const ROOT: u32 = 0;

/// The most characters of a title; the rest is cut.
pub const TITLE_MAX: usize = 120;
/// The most characters of a body; the rest is cut.
pub const BODY_MAX: usize = 1000;

/// The most characters of a name a program gives itself.
pub const NAME_MAX: usize = 64;
/// The most characters of a terminal's name.
pub const TERMINAL_MAX: usize = 32;

/// The most characters of a key, a thread and an action's ID, which are
/// refused when they are longer: a cut one would be another's.
pub const KEY_MAX: usize = 128;

/// The most buttons.
pub const ACTIONS_MAX: usize = 4;
/// The most characters of the ID of a kind of notices, as an app's manifest
/// has it (manifest.json(5)).
pub const KIND_MAX: usize = 32;
/// The most kinds of one app that a person turns off: a manifest has no more.
pub const KINDS_MAX: usize = 32;
/// The most characters of a button's words and of an empty reply field's.
pub const LABEL_MAX: usize = 40;

/// The most characters of a reply.
pub const REPLY_MAX: usize = 2000;

/// The most bytes of a picture.
pub const PICTURE_MAX: u32 = 1024 * 1024;

/// How long a notification is shown, unless it asks for another time, in
/// seconds.
pub const SECONDS_DEFAULT: u32 = 8;
/// The longest it may ask for, in seconds.
pub const SECONDS_MAX: u32 = 60;

/// notifyd takes [`BURST`] notifications of one sender in any [`WINDOW`],
/// and refuses more.
pub const BURST: usize = 10;
/// See [`BURST`].
pub const WINDOW: std::time::Duration = std::time::Duration::from_secs(10);

/// The notifications an account keeps of one sender.
pub const KEPT_EACH: usize = 50;
/// The notifications an account keeps in all.
pub const KEPT: usize = 200;

/// The notifications of one sender's that wait for a time.
pub const TIMED_EACH: usize = 64;
/// The notifications of an account's that wait for a time.
pub const TIMED: usize = 256;

/// The longest line either side writes.
pub const LINE_MAX: usize = 32 * 1024;
