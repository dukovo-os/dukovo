// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Installing an app from its file (ADR 1228). bundled(8) unpacks and checks
//! it, and says what it is and what it may do ([`Offer`]); the program shows
//! that in a sheet of its own, and what the person answers goes back.
//!
//! What bundled does here takes a while, and each step of it is for a thread
//! that may wait.

use std::fs::File;
use std::io::{BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use dukui::{DateTime, Text};
use serde_json::Value;
use sysapi::deadline::Deadline;

use crate::bundled::{Told, as_administrator, away, next, sentence, unread};

/// How long bundled may take to unpack and check an app, or to put it in its
/// place.
const WAIT: Duration = Duration::from_mins(15);
/// The most things that bundled says before it is done.
const TOLD_MOST: usize = 64;
/// The most permissions that are shown.
const MAY_MOST: usize = 256;
/// The most of each kind of what an app adds that is shown: a manifest has no
/// more of any but the schemes of links, whose line would not end.
const ADDS_MOST: usize = 32;

/// What is in bundled's words for a file with other things in it than its
/// maker signed.
const CHANGED: [&str; 4] =
    ["damaged: ", "since it was signed", " its signed list", "the signature does not match"];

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
    /// What it adds to the system.
    pub adds: Adds,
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

/// What an app adds to the system (ADR 1291), in the app's own words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adds {
    /// The titles of its pages in Settings.
    pub settings: Vec<String>,
    /// Its lines in the menu of files.
    pub file_actions: Vec<String>,
    /// The schemes of the links it opens.
    pub links: Vec<String>,
    /// Whether it can start when the person signs in.
    pub start: bool,
    /// The word after which it answers in the search.
    pub search: Option<String>,
    /// Its kinds of notices.
    pub notices: Vec<String>,
    /// The keys that work everywhere, each with what it does.
    pub shortcuts: Vec<(String, String)>,
}

impl Adds {
    /// What bundled `said` of it, or nothing where it said nothing.
    fn read(said: &Value) -> Adds {
        let all = |key: &str| said[key].as_array().into_iter().flatten().take(ADDS_MOST);
        let words = |key: &str| all(key).filter_map(Value::as_str).map(shown).collect();
        let keys = |its: &Value| Some((shown(its["keys"].as_str()?), shown(its["name"].as_str()?)));
        Adds {
            settings: words("settings"),
            file_actions: all("file_actions")
                .filter_map(|its| its["name"].as_str().map(shown))
                .collect(),
            links: words("links"),
            start: said["start"] == true,
            search: said["search"].as_str().map(shown),
            notices: words("notices"),
            shortcuts: all("shortcuts").filter_map(keys).collect(),
        }
    }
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
            adds: Adds::read(&facts["adds"]),
            installed: words(&facts["installed"]),
            everyone_alone: facts["services_need_everyone"] == true,
            refusal: words(&facts["refusal"]).map(|why| sentence(&why).into()),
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

/// bundled's question whether the person wants an app that it looked at.
/// Letting go of it is a no.
#[derive(Clone, Debug)]
pub struct Question(Arc<UnixStream>);

impl PartialEq for Question {
    fn eq(&self, other: &Question) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Why an app cannot be installed.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// There are other things in its file than its maker signed: this, in the
    /// words of bundled for those who look closer.
    Changed(Text),
    /// For this reason, in words for the person.
    For(Text),
}

impl Refusal {
    fn of(why: &str) -> Refusal {
        if CHANGED.iter().any(|words| why.contains(words)) {
            Refusal::Changed(why.to_owned().into())
        } else {
            Refusal::For(sentence(why).into())
        }
    }
}

impl From<Text> for Refusal {
    fn from(why: Text) -> Refusal {
        Refusal::For(why)
    }
}

impl Question {
    /// Says yes, and waits until the app is installed.
    ///
    /// # Errors
    ///
    /// Why it was not, in words for the person.
    pub fn agree(self) -> Result<(), Text> {
        let mut asked = Deadline::each(&self.0, WAIT).map_err(away)?;
        asked.write_all(b"yes\n").map_err(away)?;
        let mut input = BufReader::new(asked);
        for _ in 0..TOLD_MOST {
            match next(&mut input)? {
                Told::Done => return Ok(()),
                Told::Refused(why) => return Err(sentence(&why).into()),
                Told::Document(_) | Told::Asks | Told::Else => {}
            }
        }
        Err(unread())
    }
}

/// Has bundled at `socket`, which is [`SOCKET`](crate::SOCKET) but in tests,
/// look at the app in `file`, to install it for the person who runs this. It
/// is installed once the person agrees, which one with an [`Offer::refusal`]
/// does not ask for.
///
/// # Errors
///
/// Why it cannot be installed.
pub fn offer(socket: &Path, file: &File) -> Result<(Offer, Option<Question>), Refusal> {
    let stream = UnixStream::connect(socket).map_err(away)?;
    let mut asked = Deadline::each(&stream, WAIT).map_err(away)?;
    asked.send_with_fds(REQUEST.as_bytes(), &[file.as_fd()]).map_err(away)?;
    let mut input = BufReader::new(asked);
    let mut offer: Option<Offer> = None;
    for _ in 0..TOLD_MOST {
        match (next(&mut input)?, offer.take()) {
            (Told::Document(facts), _) => offer = Some(Offer::read(&facts).ok_or_else(unread)?),
            (Told::Else, before) => offer = before,
            (Told::Asks, Some(offer)) => {
                return Ok((offer, Some(Question(Arc::new(stream)))));
            }
            (Told::Refused(_), Some(offer)) if offer.refusal.is_some() => return Ok((offer, None)),
            (Told::Refused(why), _) => return Err(Refusal::of(&why)),
            // Nothing is agreed to that was not shown.
            (Told::Asks | Told::Done, _) => break,
        }
    }
    Err(unread().into())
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
    fn bundled(
        name: &str,
        before: String,
        after: &'static str,
    ) -> (PathBuf, JoinHandle<Vec<String>>) {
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

    /// What bundled at `socket` says of an app's file.
    fn asked(socket: &Path) -> Result<(Offer, Option<Question>), Refusal> {
        offer(socket, &File::open("/dev/null").unwrap())
    }

    #[test]
    fn what_is_shown_is_what_the_person_says_yes_to() {
        for after in ["ok installed\n", "error the disk is full\n"] {
            let installs = after.starts_with("ok");
            let (socket, heard) = bundled(&format!("yes-{installs}"), offers(FACTS), after);
            let (shown, question) = asked(&socket).unwrap();
            assert_eq!(
                (shown.name.as_str(), shown.publisher.as_str()),
                ("Meander", "Example Inc.")
            );
            assert_eq!(shown.trust, Trust::Known("2026-10-09T08:00:00Z".parse().ok()));
            let why: Vec<_> = shown.may.iter().map(|may| may.why.as_deref()).collect();
            assert_eq!(why, [Some("To look for other players"), None]);
            let done = question.unwrap().agree().map_err(|why| english(&why));
            assert_eq!(done, if installs { Ok(()) } else { Err("The disk is full.".into()) });
            assert_eq!(heard.join().unwrap(), [REQUEST, "yes\n"]);
            std::fs::remove_file(socket).unwrap();
        }
    }

    #[test]
    fn what_an_app_adds_is_read_with_its_names_and_nothing_where_nothing_is_said() {
        let said = r#"{"settings": ["General"], "file_actions": [{"name": "Count\nwords",
            "types": ["text/*"]}], "links": ["words"], "start": true, "search": "wc",
            "notices": ["Done"], "shortcuts": [{"name": "Count", "keys": "Ctrl+Alt+C"}, 7]}"#;
        let adds = Adds::read(&serde_json::from_str(said).unwrap());
        let expected = Adds {
            settings: vec!["General".into()],
            file_actions: vec!["Count words".into()],
            links: vec!["words".into()],
            start: true,
            search: Some("wc".into()),
            notices: vec!["Done".into()],
            shortcuts: vec![("Ctrl+Alt+C".into(), "Count".into())],
        };
        assert_eq!(adds, expected);
        assert_eq!(Offer::read(FACTS.as_bytes()).unwrap().adds, Adds::default());
    }

    #[test]
    fn a_sheet_that_closed_says_no() {
        let (socket, heard) = bundled("closed", offers(FACTS), "");
        drop(asked(&socket).unwrap());
        assert_eq!(heard.join().unwrap()[1], "", "the connection ended");
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn nothing_is_agreed_to_that_was_not_shown() {
        for before in ["question\n", "ok installed\n"] {
            let (socket, heard) = bundled("unseen", before.into(), "");
            assert_eq!(asked(&socket).unwrap_err(), Refusal::For(unread()));
            assert_eq!(heard.join().unwrap()[0], REQUEST);
            std::fs::remove_file(socket).unwrap();
        }
    }

    #[test]
    fn an_app_that_cannot_be_installed_says_why() {
        let error = "error it asks for a newer Dukovo\n";
        let (socket, _heard) = bundled("newer", error.into(), "");
        let why = asked(&socket).unwrap_err();
        assert_eq!(why, Refusal::For("It asks for a newer Dukovo.".to_owned().into()));
        std::fs::remove_file(socket).unwrap();
        // What is known of it is shown with the reason.
        let facts = FACTS.replace(r#""refusal": null"#, r#""refusal": "A newer one is there""#);
        let told = format!("document {}\n{facts}{error}", facts.len());
        let (socket, _heard) = bundled("refused", told, "");
        let (offer, question) = asked(&socket).unwrap();
        assert_eq!((offer.name.as_str(), question), ("Meander", None));
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn a_file_with_other_things_in_it_than_its_maker_signed_is_known() {
        for why in [
            "bin/meander: damaged: fewer bytes than it says",
            "bundle.toml: changed since it was signed",
            "bin/more: not in its signed list: it was added after signing",
            "files.sha256.minisig: the signature does not match what it signs",
        ] {
            assert_eq!(Refusal::of(why), Refusal::Changed(why.to_owned().into()));
        }
        // They are the words of the crate that checks it.
        let checks = [
            include_str!("../../dkv/src/zip.rs"),
            include_str!("../../dkv/src/signed.rs"),
            include_str!("../../dkv/src/minisign.rs"),
        ];
        for words in CHANGED {
            assert!(checks.iter().any(|check| check.contains(words)), "{words}");
        }
        // An app's ID keeps its letters at the start of a sentence.
        let taken = "org.example.meander is somebody else's";
        assert_eq!(Refusal::of(taken), Refusal::For(format!("{taken}.").into()));
    }

    #[test]
    fn the_request_is_the_one_bundled_reads() {
        // bundled's side of the protocol.
        let protocol = include_str!("../../systools/src/bundles/protocol.rs");
        assert!(protocol.contains(r#"["install", place, answer, rest @ ..]"#));
        assert!(protocol.contains(r#"Answer::Question => b"question\n""#), "its word");
    }
}
