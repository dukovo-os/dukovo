// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a launch of the app asks for, and the one process that answers
//! (section 7.1 of the design).
//!
//! A launch reads its [`Request`] from the command line and from the token
//! of the program that started it. [`single::join`] then finds out whether
//! the app runs already. If it does, the request goes to that process and
//! this one ends; if not, this one is the app, and serves the launches
//! after it.

#[cfg_attr(not(any(target_os = "linux", target_os = "radix")), path = "launch/elsewhere.rs")]
pub(crate) mod single;
#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::path::Path;

use dukui_platform::Claim;

use file_work::apps::Sender;
pub(crate) use file_work::links::ACTIVATION_TOKEN;
use file_work::links::SENT_BY;

use crate::file::service::Service;
use crate::file::uri::path_of;
use crate::opened::Opened;
use crate::{FileRef, Origin, Url};

/// The environment variable that says for whom the app is started when it
/// is not for the person: `client`, from the runner of authd(8), for an AI
/// client whose call needs the app and no window of it.
pub(crate) const STARTED_FOR: &str = "DUKUI_STARTED_FOR";

/// Whether `started_for`, the value of [`STARTED_FOR`], names a client.
fn is_for_client(started_for: Option<&OsStr>) -> bool {
    started_for.is_some_and(|value| value == "client")
}

/// What a launch of the app asks for: its files and links, or with none a
/// window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Request {
    pub(crate) opened: Opened,
    /// The token of the program that started the app.
    pub(crate) token: Option<String>,
    /// Who asked: the person, the client in whose chain another app opened a
    /// link, or [`Origin::App`] for an app that opened one by itself.
    pub(crate) by: Origin,
    /// The number by which docd says who sent the link, until it was asked
    /// ([`Request::told`]).
    pub(crate) sent: Option<String>,
    /// It is for a client, which needs the app to run and no window of it.
    pub(crate) quiet: bool,
    /// The line that the files are to show, for an app that takes one
    /// (`App::opens_files_at`).
    pub(crate) line: Option<u32>,
    /// The launch ends once the windows of its files and links are closed.
    pub(crate) waits: bool,
}

impl Default for Request {
    fn default() -> Request {
        Request {
            opened: Opened::default(),
            token: None,
            by: Origin::Person,
            sent: None,
            quiet: false,
            line: None,
            waits: false,
        }
    }
}

impl Request {
    /// What this process was started with, whose app `takes_line` or not.
    /// Called while the process has one thread, for it takes what the
    /// environment says of this start alone out of it.
    pub(crate) fn of_this_process(takes_line: bool) -> Request {
        let token = std::env::var(ACTIVATION_TOKEN).ok().filter(|token| !token.is_empty());
        let quiet = is_for_client(std::env::var_os(STARTED_FOR).as_deref());
        // One that is no text is none of docd's, and the link not the
        // person's.
        let sent = std::env::var_os(SENT_BY).map(|sent| sent.to_string_lossy().into_owned());
        #[cfg(any(target_os = "linux", target_os = "radix"))]
        for name in [ACTIVATION_TOKEN, STARTED_FOR, SENT_BY] {
            if let Err(error) = sysapi::process::remove_env(name.as_ref()) {
                // What the app starts then comes in front in its place, opens
                // no window either, or takes a link for another's, if it is
                // made with DukUI.
                crate::log::debug(format_args!("{name} stays in the environment: {error}"));
            }
        }
        let mut arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
        let line = if takes_line { line_of(&mut arguments) } else { None };
        let opened = opened(arguments.into_iter());
        Request { opened, token, by: Origin::Person, sent, quiet, line, waits: false }
    }

    /// This request, for the process that opens its files: with where each
    /// is for the person, and whether the app may change it
    /// ([`FileRef::told`]), and with who sent its link, which docd alone says
    /// ([`Request::sent_by`]).
    pub(crate) fn told(mut self) -> Request {
        self.opened.files = FileRef::told(std::mem::take(&mut self.opened.files));
        let Some(sent) = self.sent.take() else { return self };
        let sender = Service::of_the_person().map(|docd| docd.sender(sent));
        self.sent_by(sender.and_then(|sender| {
            let none = |why| crate::log::info(format_args!("who sent a link is not known: {why}"));
            sender.map_err(none).ok()
        }))
    }

    /// This request, whose link `sender` sent, as docd says. It is the
    /// person's only where the window server found a press of theirs in the
    /// app that sent it. Where docd does not know the sender, any program may
    /// have written the number.
    fn sent_by(mut self, sender: Option<Sender>) -> Request {
        let Sender { app, client, pressed } = sender.unwrap_or_default();
        self.by = match client {
            Some(client) => Origin::client(&client),
            None if pressed => Origin::Person,
            None => Origin::App,
        };
        self.opened.sender = app;
        self
    }

    /// On whose behalf the app's window comes forward for it, if anyone
    /// said.
    pub(crate) fn claim(&self) -> Option<Claim> {
        if !self.by.is_person() {
            return Some(Claim::Nobody);
        }
        self.token.clone().map(Claim::Token)
    }
}

/// The arguments of this process that are the app's own to read: those
/// that name no file or link to open.
pub(crate) fn own_arguments() -> Vec<OsString> {
    let own =
        |argument: &OsString| argument.as_encoded_bytes().starts_with(b"-") && argument != "--";
    std::env::args_os().skip(1).take_while(|argument| argument != "--").filter(own).collect()
}

/// The number of `--line N`, which it takes out of `arguments`. What is no
/// number is taken out too, and names no line.
fn line_of(arguments: &mut Vec<OsString>) -> Option<u32> {
    let own = arguments.iter().take_while(|argument| *argument != "--");
    let at = own.into_iter().position(|argument| argument == "--line")?;
    let mut both = arguments.drain(at..arguments.len().min(at + 2));
    both.nth(1)?.to_str()?.parse().ok().filter(|line| *line > 0)
}

/// Whether `text` reads as a link and is one that no app is given: too long,
/// with characters that a person would not see, or of a scheme that holds
/// code.
pub(crate) fn is_refused_link(text: &str) -> bool {
    // What is longer than a link may be is no file's name either.
    let too_long = text.len() > file_work::links::LINK_MAX && text.contains(':');
    too_long || text.parse::<Url>().is_ok() && file_work::links::arriving(text).is_none()
}

/// The files and links of a command line's arguments. A name with a file
/// is that file, whatever it looks like; any other that reads as an address
/// is a link; and the rest are files that are not there, which the app
/// finds as it reads them, or makes. An argument that begins with `-` is
/// the app's own to read, up to a `--`.
pub(crate) fn opened(arguments: impl Iterator<Item = OsString>) -> Opened {
    let mut opened = Opened::default();
    let mut only_names = false;
    for argument in arguments {
        if !only_names && argument.as_encoded_bytes().starts_with(b"-") {
            only_names = argument == "--";
            continue;
        }
        // A link that no app is given opens nothing, and names no file.
        if argument.to_str().is_some_and(is_refused_link) && !Path::new(&argument).exists() {
            continue;
        }
        let named = argument.to_str().and_then(path_of);
        let path = named.unwrap_or_else(|| {
            std::path::absolute(&argument).unwrap_or_else(|_| argument.clone().into())
        });
        match argument.to_str().and_then(|text| text.parse::<Url>().ok()) {
            Some(link) if !path.exists() => opened.links.push(link),
            _ => opened.files.push(FileRef::chosen(path)),
        }
    }
    opened
}
