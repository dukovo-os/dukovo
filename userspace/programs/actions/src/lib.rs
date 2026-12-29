// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the command `actions` and actionsd(8) say to each other on the
//! socket, which both take from here so that the two cannot differ.
//!
//! The first line says what a connection is ([`Greeting`]). After `mcp`,
//! `plugin` and `call` the connection speaks MCP; after `manage` it takes
//! one request of the person's and gets lines of JSON back ([`manage`]);
//! after `data` it gets the last of these lines alone, the answer; after
//! `box` it gets one line, [`BOX_KNOWN`] or why not.

#![forbid(unsafe_code)]

pub mod boxes;
pub mod manage;
pub mod page;

use boxes::{BOX_MOST, Boxed};

/// The socket actionsd listens on, in the folder of the window server's.
pub const SOCKET: &str = "actions-0";

/// The longest first line, without its newline: `box ` and a box.
pub const GREETING_MAX: usize = BOX_MOST + 4;

/// The longest name of a plug-in, in bytes: actionsd shows 64 characters of
/// one, and a character of UTF-8 takes at most four bytes.
pub const PLUGIN_NAME_MOST: usize = 256;

/// What a run that needs the person's yes is told where nobody can ask
/// them: it runs outside their desktop, or there is none.
pub const NO_CARD: &str = "no card can ask you here: run it in a terminal window of your desktop. \
     An administrator reaches the data of apps with elevate(8), in /users/.app-data.";

/// The first line of a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Greeting {
    /// `actions mcp`: a client that speaks MCP.
    Mcp,
    /// `actions mcp --as-plugin NAME`: the same, for a plug-in of an app's.
    Plugin(String),
    /// `actions call`.
    Call,
    /// nukesh's word that the person typed the line whose process this is.
    Typed(u64),
    /// A request of the person's own.
    Manage,
    /// `actions data NUMBER`: bundle(1) asks for a run that waits under
    /// this number at bundled(8), as it reaches an app's data.
    Data(u64),
    /// `actions box`: the process that connects becomes the runner of this
    /// box, and what it starts is in it. Answered with one line,
    /// [`BOX_KNOWN`] or why the box is not known.
    Box(Box<Boxed>),
}

/// What `actions box` hears when actionsd names clients in the box by it.
pub const BOX_KNOWN: &str = "box known";

/// Whether `name` can be a plug-in's: a card shows it, so it holds no
/// control character.
pub fn plugin_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= PLUGIN_NAME_MOST && !name.chars().any(char::is_control)
}

impl Greeting {
    /// The line, newline and all. A plug-in's name is percent-encoded, so
    /// that no name makes a second line or word.
    pub fn line(&self) -> String {
        match self {
            Greeting::Mcp => "mcp\n".into(),
            Greeting::Plugin(name) => format!("plugin {}\n", encoded(name)),
            Greeting::Call => "call\n".into(),
            Greeting::Typed(process) => format!("typed {process}\n"),
            Greeting::Manage => "manage\n".into(),
            Greeting::Data(run) => format!("data {run}\n"),
            // JSON writes a newline as two other characters. A box that
            // cannot be written is read as none.
            Greeting::Box(boxed) => format!("box {}\n", boxed.json().unwrap_or_default()),
        }
    }

    /// Reads a first line, without its newline. None for anything else
    /// than what [`Greeting::line`] writes.
    pub fn read(line: &[u8]) -> Option<Greeting> {
        if line.len() > GREETING_MAX {
            return None;
        }
        let line = std::str::from_utf8(line).ok()?;
        match line.split_once(' ') {
            None => match line {
                "mcp" => Some(Greeting::Mcp),
                "call" => Some(Greeting::Call),
                "manage" => Some(Greeting::Manage),
                _ => None,
            },
            Some(("plugin", name)) => {
                decoded(name).filter(|name| plugin_name_ok(name)).map(Greeting::Plugin)
            }
            Some(("typed", process)) => number(process).map(Greeting::Typed),
            Some(("data", run)) => number(run).map(Greeting::Data),
            Some(("box", json)) => {
                Boxed::read(json.as_bytes()).ok().map(|boxed| Greeting::Box(Box::new(boxed)))
            }
            Some(_) => None,
        }
    }
}

/// The number in `word`, which is digits alone: `parse` takes a sign, which
/// no number here has.
pub fn number(word: &str) -> Option<u64> {
    word.bytes().all(|byte| byte.is_ascii_digit()).then(|| word.parse().ok()).flatten()
}

/// Whether `byte` stands for itself in a percent-encoded word (RFC 3986's
/// unreserved characters).
fn unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)
}

/// `text`, percent-encoded.
fn encoded(text: &str) -> String {
    let mut word = String::new();
    for byte in text.bytes() {
        if unreserved(byte) {
            word.push(char::from(byte));
        } else {
            word.push_str(&format!("%{byte:02X}"));
        }
    }
    word
}

/// The text of the percent-encoded `word`, if it is one.
fn decoded(word: &str) -> Option<String> {
    let mut bytes = word.bytes();
    let mut text = Vec::new();
    while let Some(byte) = bytes.next() {
        match byte {
            b'%' => {
                let high = char::from(bytes.next()?).to_digit(16)?;
                let low = char::from(bytes.next()?).to_digit(16)?;
                text.push(u8::try_from(high * 16 + low).ok()?);
            }
            _ if unreserved(byte) => text.push(byte),
            _ => return None,
        }
    }
    String::from_utf8(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::Folder;

    fn code() -> Boxed {
        Boxed {
            name: "Code".into(),
            folders: vec![Folder { path: "/users/ada/My \"Code\"".into(), write: true }],
            program: vec!["sh".into(), "-c".into(), "echo a\nb".into()],
            internet: true,
        }
    }

    fn read(greeting: &Greeting) -> Option<Greeting> {
        let line = greeting.line();
        let line = line.strip_suffix('\n').expect("a newline");
        assert!(!line.contains('\n'), "{line:?}");
        Greeting::read(line.as_bytes())
    }

    #[test]
    fn each_greeting_is_read_as_it_was_written() {
        for greeting in [
            Greeting::Mcp,
            Greeting::Plugin("Web search: 100% é".into()),
            Greeting::Plugin("é".repeat(PLUGIN_NAME_MOST / 2)),
            Greeting::Call,
            Greeting::Typed(u64::MAX),
            Greeting::Manage,
            Greeting::Data(7),
            Greeting::Box(Box::new(code())),
        ] {
            assert_eq!(read(&greeting), Some(greeting.clone()), "{greeting:?}");
        }
    }

    #[test]
    fn anything_else_is_no_greeting() {
        let long = format!("plugin {}", "a".repeat(PLUGIN_NAME_MOST + 1));
        for line in [
            "",
            "MCP",
            "mcp ",
            "mcp x",
            "call a",
            "plugin",
            "plugin ",
            "plugin a b",
            "plugin %",
            "plugin %4",
            "plugin %zz",
            "plugin %FF",
            "plugin %0A",
            &long,
            "typed",
            "typed ",
            "typed +1",
            "typed -1",
            "typed 1 2",
            "typed 18446744073709551616",
            "manage\r",
            "data",
            "data +7",
            "data 7 8",
            "box",
            "box {}",
            "box Code",
        ] {
            assert_eq!(Greeting::read(line.as_bytes()), None, "{line:?}");
        }
        assert_eq!(Greeting::read(b"\xff"), None);
    }
}
