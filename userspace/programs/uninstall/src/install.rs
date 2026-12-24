// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Installing an app from its file (ADR 1228). bundled(8) unpacks and checks
//! it, and says what it is and what it may do ([`Offer`]); the program shows
//! that in a sheet of its own, and what the person answers goes back.
//!
//! [`install`] and [`install_for_everyone`] wait, for the person too, and
//! each is for a thread of its own.

use std::fs::File;
use std::io::{BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use dukui::{DateTime, Text};
use serde_json::Value;
use sysapi::deadline::Deadline;

use crate::bundled::{Told, as_administrator, away, next, unread};

/// How long bundled may take to unpack and check an app, or to put it in its
/// place.
const WAIT: Duration = Duration::from_mins(15);
/// The most things that bundled says before it is done.
const TOLD_MOST: usize = 64;
/// The most permissions that are shown.
const MAY_MOST: usize = 256;

/// What the person says yes to.
const REQUEST: &str = "install\tme\task\tfacts\n";

/// An app that can be installed, and what it may do then.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// Its bundle's ID.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Who publishes it, by its own word.
    pub publisher: String,
    /// What is known of who signed it.
    pub trust: Trust,
    /// How much it takes on the disk, in bytes.
    pub size: u64,
    /// The SHA-256 of its file, in hex.
    pub sha256: String,
    /// What it may do.
    pub may: Vec<May>,
    /// The version that is installed now.
    pub installed: Option<String>,
    /// Whether it has services, which run for everyone or not at all.
    pub everyone_alone: bool,
    /// Why it cannot be installed for this person, if it cannot.
    pub refusal: Option<Text>,
}

/// What is known of who signed an app.
#[derive(Clone, Debug, PartialEq)]
pub enum Trust {
    /// A catalog that this computer trusts lists the very file.
    Catalog(String),
    /// It is signed with the person's own key.
    Own,
    /// Its key signed it before too, since then.
    Known(Option<DateTime>),
    /// Nobody here has seen its key.
    New,
    /// It had another key before, and says that it moved to this one, or a
    /// catalog says so.
    Other,
}

/// Something an app may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct May {
    /// The permission's name.
    pub name: String,
    /// What it lets the app do.
    pub lets: String,
    /// What for, in the app's own words.
    pub why: Option<String>,
}

impl Offer {
    /// The offer that bundled's document `facts` says.
    fn read(facts: &[u8]) -> Option<Offer> {
        let facts: Value = serde_json::from_slice(facts).ok()?;
        let words = |value: &Value| value.as_str().map(shown);
        let may = |asked: &Value| {
            let lets = words(&asked["lets"])?;
            Some(May { name: words(&asked["name"])?, lets, why: words(&asked["why"]) })
        };
        let asked = facts["permissions"].as_array().map_or(&[][..], Vec::as_slice);
        Some(Offer {
            id: words(&facts["id"])?,
            name: words(&facts["name"])?,
            version: words(&facts["version"])?,
            publisher: words(&facts["publisher"])?,
            trust: Trust::read(&facts["trust"])?,
            size: facts["bytes"].as_u64()?,
            sha256: words(&facts["sha256"])?,
            may: asked.iter().take(MAY_MOST).map(may).collect::<Option<_>>()?,
            installed: words(&facts["installed"]),
            everyone_alone: facts["services_need_everyone"] == true,
            refusal: words(&facts["refusal"]).map(Text::from),
        })
    }
}

impl Trust {
    fn read(said: &Value) -> Option<Trust> {
        let since = || said["since"].as_str().and_then(|since| since.parse().ok());
        Some(match said["kind"].as_str()? {
            "catalog" => Trust::Catalog(shown(said["catalog"].as_str()?)),
            "developer" => Trust::Own,
            "bound" | "bound_for_everyone" => Trust::Known(since()),
            "unknown" => Trust::New,
            "new_key" | "takes" => Trust::Other,
            _ => return None,
        })
    }
}

/// `words`, which came from the app, as one line.
fn shown(words: &str) -> String {
    words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Has bundled at `socket`, which is [`SOCKET`](crate::SOCKET) but in tests,
/// install the app in `file` for the person who runs this.
///
/// `offered` hears what it is, and `agreed` says whether the person wants
/// it. When nobody can say so any more, they do not.
///
/// # Errors
///
/// Why it was not installed, in words for the person.
pub fn install(
    socket: &Path,
    file: &File,
    offered: impl FnOnce(Offer),
    agreed: &Receiver<bool>,
) -> Result<(), Text> {
    let stream = UnixStream::connect(socket).map_err(away)?;
    let mut asked = Deadline::each(&stream, WAIT).map_err(away)?;
    asked.send_with_fds(REQUEST.as_bytes(), &[file.as_fd()]).map_err(away)?;
    let mut input = BufReader::new(asked);
    let mut offered = Some(offered);
    for _ in 0..TOLD_MOST {
        match next(&mut input)? {
            Told::Done => return Ok(()),
            Told::Refused(why) => return Err(why),
            Told::Document(facts) => {
                let offer = Offer::read(&facts).ok_or_else(unread)?;
                if let Some(offered) = offered.take() {
                    offered(offer);
                }
            }
            Told::Asks => {
                // Nothing is agreed to that was not shown.
                let yes = offered.is_none() && agreed.recv().unwrap_or(false);
                let answer: &[u8] = if yes { b"yes\n" } else { b"no\n" };
                input.get_mut().write_all(answer).map_err(away)?;
            }
            Told::Else => {}
        }
    }
    Err(unread())
}

/// Installs the app in the file at `path` for everyone, as an administrator,
/// whom `elevate`, which is [`ELEVATE`](crate::ELEVATE) but in tests, asks
/// for their password. The person has seen what it may do, and nothing is
/// installed but the file with `sha256`, whose sheet that was.
///
/// # Errors
///
/// Why it was not installed, in words for the person.
pub fn install_for_everyone(elevate: &Path, path: &Path, sha256: &str) -> Result<(), Text> {
    let mut install = Command::new(elevate);
    install.args(["bundle", "install", "--for-everyone", "--yes", "--sha256", sha256]).arg(path);
    as_administrator(install)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, Read};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::thread::{self, JoinHandle};

    use super::*;

    const FACTS: &str = r#"{"id": "org.example.meander", "name": "Meander", "version": "1.3.0",
        "publisher": "Example\nInc.", "trust": {"kind": "bound", "since": "2026-10-09T08:00:00Z"},
        "bytes": 14000000, "sha256": "5e", "installed": null, "services_need_everyone": false,
        "permissions": [{"name": "network.outbound", "lets": "Connect to the internet",
            "why": "To look for other players"}, {"name": "audio.playback", "lets": "Play sound"}],
        "refusal": null}"#;

    /// A bundled that says `before` once it was asked, reads an answer if it
    /// asked for one, and says `after`. It gives the lines it read.
    fn bundled(name: &str, before: String, after: &'static str) -> (PathBuf, JoinHandle<Vec<String>>) {
        let name = format!("install-{name}-{}", std::process::id());
        let socket = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let heard = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut input = BufReader::new(stream.try_clone().unwrap());
            let mut lines = vec![String::new()];
            input.read_line(&mut lines[0]).unwrap();
            stream.write_all(before.as_bytes()).unwrap();
            if before.ends_with("question\n") {
                lines.push(String::new());
                input.read_line(&mut lines[1]).unwrap();
                stream.write_all(after.as_bytes()).unwrap();
            }
            stream.shutdown(std::net::Shutdown::Write).unwrap();
            let _ = input.read_to_end(&mut Vec::new());
            lines
        });
        (socket, heard)
    }

    fn offers(facts: &str) -> String {
        let sheet = "Meander 1.3.0, for yourself\n  question\n";
        format!("sheet {}\n{sheet}document {}\n{facts}question\n", sheet.len(), facts.len())
    }

    fn english(text: &Text) -> String {
        text.in_english().replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn what_is_shown_is_what_the_person_says_yes_to() {
        for (yes, after) in [(true, "ok installed\n"), (false, "error not installed\n")] {
            let (socket, heard) = bundled(&format!("yes-{yes}"), offers(FACTS), after);
            let (say, agreed) = mpsc::channel();
            let mut shown = None;
            let file = File::open("/dev/null").unwrap();
            let done = install(&socket, &file, |offer| {
                shown = Some(offer);
                say.send(yes).unwrap();
            }, &agreed);
            assert_eq!(done.is_ok(), yes);
            let answer = if yes { "yes\n" } else { "no\n" };
            assert_eq!(heard.join().unwrap(), [REQUEST, answer]);
            let shown = shown.unwrap();
            assert_eq!((shown.name.as_str(), shown.publisher.as_str()), ("Meander", "Example Inc."));
            assert_eq!(shown.trust, Trust::Known("2026-10-09T08:00:00Z".parse().ok()));
            let why: Vec<_> = shown.may.iter().map(|may| may.why.as_deref()).collect();
            assert_eq!(why, [Some("To look for other players"), None]);
            std::fs::remove_file(socket).unwrap();
        }
    }

    #[test]
    fn a_sheet_that_closed_says_no() {
        let (socket, heard) = bundled("closed", offers(FACTS), "error not installed, as you said\n");
        let (say, agreed) = mpsc::channel();
        let file = File::open("/dev/null").unwrap();
        let done = install(&socket, &file, |_| drop(say), &agreed);
        assert_eq!(english(&done.unwrap_err()), "not installed, as you said");
        assert_eq!(heard.join().unwrap()[1], "no\n");
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn nothing_is_agreed_to_that_was_not_shown() {
        let (socket, heard) = bundled("unseen", "question\n".into(), "error not installed\n");
        let (say, agreed) = mpsc::channel();
        say.send(true).unwrap();
        let file = File::open("/dev/null").unwrap();
        assert!(install(&socket, &file, |_| panic!("nothing was offered"), &agreed).is_err());
        assert_eq!(heard.join().unwrap()[1], "no\n");
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn an_app_that_is_damaged_says_why() {
        let (socket, heard) = bundled("damaged", "error its signature is wrong\n".into(), "");
        let (_say, agreed) = mpsc::channel();
        let file = File::open("/dev/null").unwrap();
        let done = install(&socket, &file, |_| panic!("nothing was offered"), &agreed);
        assert_eq!(english(&done.unwrap_err()), "its signature is wrong");
        assert_eq!(heard.join().unwrap(), [REQUEST]);
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn the_request_is_the_one_bundled_reads() {
        // bundled's side of the protocol.
        let protocol = include_str!("../../systools/src/bundles/protocol.rs");
        assert!(protocol.contains(r#"["install", place, answer, rest @ ..]"#));
        assert!(protocol.contains(r#"Answer::Question => b"question\n""#), "its word");
    }
}
