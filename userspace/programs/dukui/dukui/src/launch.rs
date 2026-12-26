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

use dukui_platform::Claim;

use crate::file::uri::path_of;
use crate::opened::Opened;
use crate::{FileRef, Origin, Url};

/// The environment variable in which a program that starts another gives
/// it the token its window comes forward by (`xdg-activation-v1`).
const ACTIVATION_TOKEN: &str = "XDG_ACTIVATION_TOKEN";

/// The environment variable that says for whom the app is started when it
/// is not for the person: `client`, from the runner of authd(8), for an AI
/// client whose call needs the app and no window of it.
const STARTED_FOR: &str = "DUKUI_STARTED_FOR";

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
    /// Who asked: the person, or the client or page in whose chain another
    /// app followed a link.
    pub(crate) by: Origin,
    /// It is for a client, which needs the app to run and no window of it.
    pub(crate) quiet: bool,
}

impl Default for Request {
    fn default() -> Request {
        Request { opened: Opened::default(), token: None, by: Origin::Person, quiet: false }
    }
}

impl Request {
    /// What this process was started with. Called while the process has one
    /// thread, for it takes [`STARTED_FOR`] out of the environment.
    pub(crate) fn of_this_process() -> Request {
        let token = std::env::var(ACTIVATION_TOKEN).ok().filter(|token| !token.is_empty());
        let quiet = is_for_client(std::env::var_os(STARTED_FOR).as_deref());
        #[cfg(any(target_os = "linux", target_os = "radix"))]
        if let Err(error) = sysapi::process::remove_env(STARTED_FOR.as_ref()) {
            // What the app starts then opens no window either, if it is
            // made with DukUI.
            crate::log::debug(format_args!("{STARTED_FOR} stays in the environment: {error}"));
        }
        let opened = opened(std::env::args_os().skip(1));
        Request { opened, token, by: Origin::Person, quiet }
    }

    /// This request, for the process that opens its files: with where each
    /// is for the person, and whether the app may change it
    /// ([`FileRef::told`]).
    pub(crate) fn told(mut self) -> Request {
        self.opened.files = FileRef::told(std::mem::take(&mut self.opened.files));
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
