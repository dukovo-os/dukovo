// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What bundled(8) knows of an app, and removing one.
//!
//! bundled's protocol is private to the program that serves it, so the two
//! request lines and the answers read here are written again, and a test
//! holds them to that source. `log` shows what bundled did.
//!
//! bundled removes an app that is everyone's for an administrator alone, so
//! that goes by elevate(8), which asks for their password at the system's
//! own prompt.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use dukui::{CommandArg, Text, t};
use serde_json::Value;
use sysapi::deadline::Deadline;

/// How long bundled has to answer: removing an app stops its services and
/// deletes its files.
const WAIT: Duration = Duration::from_mins(1);

/// The longest line of an answer, as bundled's.
const LINE_MOST: u64 = 4096;

/// The most bytes of the facts of a bundle, far more than a manifest at its
/// longest gives.
const FACTS_MOST: u64 = 1024 * 1024;

/// The most characters of why something was not done.
const WHY_MOST: usize = 300;

/// Where bundled answers.
pub const SOCKET: &str = "/system/live/bundled/socket";

/// The command that runs another as an administrator, elevate(8).
pub const ELEVATE: &str = "/system/commands/elevate";

/// The most lines before the last of an answer.
const LINES_MOST: usize = 64;

/// What becomes of the person's settings and data of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub enum Data {
    /// They stay, for a later install from the same publisher.
    Keep,
    /// They are deleted.
    Delete,
}

/// The bundle of the launcher `id`, if it is one of a bundle's.
#[must_use]
pub fn bundle_of(id: &str) -> Option<&str> {
    let (bundle, _) = id.split_once('/')?;
    (!bundle.is_empty() && !bundle.chars().any(char::is_control)).then_some(bundle)
}

/// The request for the facts of `bundle`.
fn info_line(bundle: &str) -> String {
    format!("info\t{bundle}\tjson\n")
}

impl Data {
    /// bundled's word for it, and bundle(1)'s option.
    fn word(self) -> &'static str {
        match self {
            Data::Keep => "keep-data",
            Data::Delete => "purge",
        }
    }
}

/// The request to remove the asker's own `bundle`.
fn remove_line(bundle: &str, data: Data) -> String {
    format!("remove\t{bundle}\tme\t{}\n", data.word())
}

/// One thing that bundled says.
pub(crate) enum Told {
    /// It is done.
    Done,
    /// It is not done, and why.
    Refused(String),
    /// A document in JSON.
    Document(Vec<u8>),
    /// It asks whether to go on.
    Asks,
    /// Something for a program of the terminal.
    Else,
}

/// `why`, as bundled says it after the name of a command, as a sentence that
/// stands alone in a window. What begins with a path or an ID keeps its
/// letters.
pub(crate) fn sentence(why: &str) -> String {
    let (first, rest) = why.split_once(' ').unwrap_or((why, ""));
    let is_word = !rest.is_empty() && first.bytes().all(|byte| byte.is_ascii_lowercase());
    let mut said = why.to_owned();
    if is_word && let Some(letter) = said.get_mut(..1) {
        letter.make_ascii_uppercase();
    }
    if said.ends_with(char::is_alphanumeric) {
        said.push('.');
    }
    said
}

/// The next thing that bundled says in `input`.
pub(crate) fn next(input: &mut impl BufRead) -> Result<Told, Text> {
    let mut line = Vec::new();
    input.by_ref().take(LINE_MOST).read_until(b'\n', &mut line).map_err(away)?;
    let line = line.strip_suffix(b"\n").ok_or_else(unread)?;
    let line = String::from_utf8_lossy(line);
    let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
    Ok(match word {
        "ok" => Told::Done,
        "error" => {
            let why = rest.chars().filter(|c| !c.is_control()).take(WHY_MOST);
            Told::Refused(why.collect())
        }
        "question" => Told::Asks,
        "document" | "sheet" => {
            let length = rest.parse().ok().filter(|&length: &u64| length <= FACTS_MOST);
            let mut held = Vec::new();
            input.by_ref().take(length.ok_or_else(unread)?).read_to_end(&mut held).map_err(away)?;
            if word == "sheet" { Told::Else } else { Told::Document(held) }
        }
        _ => Told::Else,
    })
}

/// bundled does not answer.
#[expect(clippy::needless_pass_by_value, reason = "it is what `map_err` is given")]
pub(crate) fn away(why: io::Error) -> Text {
    t!("uninstall-silent", why = why.to_string())
}

/// bundled said something else than it does.
pub(crate) fn unread() -> Text {
    t!("uninstall-unread")
}

/// Sends `request` and reads to the answer's last line: the document that
/// came before it, or why it was refused.
fn ask(socket: &Path, request: &str) -> Result<Vec<u8>, Text> {
    let stream = UnixStream::connect(socket).map_err(away)?;
    let mut asked = Deadline::each(&stream, WAIT).map_err(away)?;
    asked.write_all(request.as_bytes()).map_err(away)?;
    let mut input = BufReader::new(asked);
    let mut document = Vec::new();
    for _ in 0..LINES_MOST {
        match next(&mut input)? {
            Told::Done => return Ok(document),
            Told::Refused(why) => return Err(sentence(&why).into()),
            Told::Document(facts) => document = facts,
            Told::Asks | Told::Else => {}
        }
    }
    Err(unread())
}

/// What bundled knows of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The bytes that it and the person's data of it take. The data counts
    /// as it was last measured.
    pub size: u64,
    /// The bytes that the person's data of it takes, if it was measured.
    pub data: Option<u64>,
    /// What each permission that it asks for lets it do.
    pub permissions: Vec<String>,
    /// Whether a catalog has it, which it can be installed from again.
    pub in_catalog: bool,
    /// Whether the person runs it now.
    pub running: bool,
}

/// What bundled at `socket`, which is [`SOCKET`] but in tests, knows of
/// `bundle`.
///
/// # Errors
///
/// Why that is not known.
pub fn facts(socket: &Path, bundle: &str) -> Result<Facts, Text> {
    let facts = ask(socket, &info_line(bundle))?;
    let facts: Value = serde_json::from_slice(&facts).map_err(|_| unread())?;
    let program = facts["bytes"].as_u64().ok_or_else(unread)?;
    let data = facts["data_size"]["bytes"].as_u64();
    let asked = facts["permissions"].as_array().map_or(&[][..], Vec::as_slice);
    Ok(Facts {
        size: program.saturating_add(data.unwrap_or(0)),
        data,
        permissions: asked.iter().filter_map(|p| p["lets"].as_str().map(str::to_owned)).collect(),
        in_catalog: facts["trust"]["kind"] == "catalog",
        running: facts["running"] == true,
    })
}

/// The request to remove the launcher `id`, which an app added.
fn remove_added_line(id: &str) -> String {
    format!("launcher-remove\t{id}\n")
}

/// What is removed, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// An app that is everyone's, which takes an administrator. Each
    /// person's settings and data of it stay.
    Everyones,
    /// The person's own app, and what becomes of their settings and data.
    Own(Data),
    /// A launcher that an app added (ADR 1408), which goes alone.
    Added,
}

impl Removal {
    /// Removes what has the ID `id`, a launcher's for one that was added and
    /// else a bundle's: asks bundled at `socket`, which is [`SOCKET`] but in
    /// tests, or runs [`ELEVATE`]. The app is to be closed first.
    ///
    /// # Errors
    ///
    /// Why it was not removed, in words for the person.
    pub fn remove(self, socket: &Path, id: &str) -> Result<(), Text> {
        match self {
            Removal::Everyones => remove_for_everyone(ELEVATE.as_ref(), id),
            Removal::Own(data) => remove(socket, id, data),
            Removal::Added => ask(socket, &remove_added_line(id)).map(|_| ()),
        }
    }
}

/// Asks bundled at `socket` to remove the person's own `bundle`. The app is
/// to be closed first.
///
/// # Errors
///
/// Why it was not removed, in words for the person.
pub fn remove(socket: &Path, bundle: &str, data: Data) -> Result<(), Text> {
    ask(socket, &remove_line(bundle, data)).map(|_| ())
}

/// Removes `bundle` for everyone, as an administrator, whom `elevate`,
/// which is [`ELEVATE`] but in tests, asks for their password. Each
/// person's settings and data of it stay.
///
/// # Errors
///
/// Why it was not removed, in words for the person.
pub fn remove_for_everyone(elevate: &Path, bundle: &str) -> Result<(), Text> {
    let mut remove = Command::new(elevate);
    remove.args(["bundle", "remove", bundle, "--for-everyone", "--keep-data"]);
    as_administrator(remove)
}

/// Runs `command`, for which an administrator is asked, to its end.
///
/// # Errors
///
/// Why it was not done, in the command's own last words.
pub fn as_administrator(mut command: Command) -> Result<(), Text> {
    let done = command.stdin(Stdio::null()).output();
    let done = done.map_err(|why| t!("uninstall-not-asked", why = why.to_string()))?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    let why = said.lines().map(str::trim).rfind(|line| !line.is_empty());
    Err(why.map_or_else(
        || t!("uninstall-refused"),
        |why| Text::from(why.chars().take(WHY_MOST).collect::<String>()),
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;

    fn english(text: &Text) -> String {
        text.in_english().replace(['\u{2068}', '\u{2069}'], "")
    }

    /// An empty folder that no other test has.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("uninstall-{name}-{}", std::process::id()));
        // One left by an earlier run of the same process number.
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// bundled's side of the protocol.
    const PROTOCOL: &str = include_str!("../../systools/src/bundles/protocol.rs");

    #[test]
    fn the_lines_are_the_ones_bundled_reads() {
        for written in [
            r#"format!("remove\t{id}\t{}\t{data}\n", whose(*everyone))"#,
            r#"let data = if *purge { "purge" } else { "keep-data" };"#,
            r#"if everyone { "everyone" } else { "me" }"#,
            r#"["remove", id, place, data] =>"#,
            r#"format!("info\t{id}\tjson\n")"#,
            r#"format!("document {}\n{text}", text.len())"#,
            r#"format!("ok {}\n", one_line(what))"#,
            r#"format!("error {}\n", one_line(why))"#,
        ] {
            assert!(PROTOCOL.contains(written), "{written}");
        }
        assert_eq!(remove_line("a.b", Data::Keep), "remove\ta.b\tme\tkeep-data\n");
        assert_eq!(remove_line("a.b", Data::Delete), "remove\ta.b\tme\tpurge\n");
        assert_eq!(info_line("a.b"), "info\ta.b\tjson\n");
    }

    /// Answers one request with `answer`; gives the request.
    fn served(answer: &str, asked: impl FnOnce(&Path)) -> String {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let folder = folder(&format!("socket-{}", CALLS.fetch_add(1, Ordering::Relaxed)));
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let answer = answer.to_owned();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            (&stream).write_all(answer.as_bytes()).unwrap();
            request
        });
        asked(&socket);
        let request = server.join().unwrap();
        fs::remove_dir_all(folder).unwrap();
        request
    }

    #[test]
    fn bundleds_answer_is_done_refused_or_the_facts() {
        served("ok removed a.b 1\n", |socket| {
            assert_eq!(remove(socket, "a.b", Data::Keep), Ok(()));
        });
        let request = served("ok removed the launcher a.b/maps\n", |socket| {
            assert_eq!(Removal::Added.remove(socket, "a.b/maps"), Ok(()));
        });
        assert_eq!(request, launchers::remove_request("a.b/maps"));
        served("error a.b is not installed\n", |socket| {
            let why = remove(socket, "a.b", Data::Keep).unwrap_err();
            assert_eq!(english(&why), "a.b is not installed.");
        });
        served("", |socket| assert!(remove(socket, "a.b", Data::Keep).is_err()));
        let known = r#"{"bytes": 1000, "data_size": {"bytes": 5},
            "permissions": [{"lets": "use the network"}, {}], "trust": {"kind": "catalog"},
            "running": true}"#;
        let known = format!("document {}\n{known}ok its facts\n", known.len());
        let request = served(&known, |socket| {
            let permissions = vec!["use the network".to_owned()];
            assert_eq!(
                facts(socket, "a.b"),
                Ok(Facts {
                    size: 1005,
                    data: Some(5),
                    permissions,
                    in_catalog: true,
                    running: true,
                })
            );
        });
        assert_eq!(request, "info\ta.b\tjson\n");
    }

    #[test]
    fn why_bundled_refuses_stands_in_a_window_as_a_sentence() {
        for (said, reads) in [
            ("it is not signed", "It is not signed."),
            ("bin/hello: changed since it was signed", "bin/hello: changed since it was signed."),
            ("Its key is another.", "Its key is another."),
            ("eof", "eof."),
            ("", ""),
        ] {
            assert_eq!(sentence(said), reads);
        }
    }

    #[test]
    fn an_app_of_everyones_is_removed_by_an_administrator() {
        let folder = folder("elevate");
        let elevate = folder.join("elevate");
        let run = |script: &str| {
            // A shell writes it: what this process has open for writing is
            // open for a moment in whatever another test starts just then,
            // and does not run (ETXTBSY).
            let write = r#"printf '#!/bin/sh\n%s\n' "$1" > "$0" && chmod 755 "$0""#;
            let mut shell = Command::new("/bin/sh");
            shell.args(["-c", write]).arg(&elevate).arg(script);
            assert!(shell.status().unwrap().success());
            remove_for_everyone(&elevate, "a.b")
        };
        let asked = r#"test "$*" = "bundle remove a.b --for-everyone --keep-data""#;
        assert_eq!(run(asked), Ok(()));
        let refused = "echo 'asked' >&2; echo 'elevate: Dana is not an administrator' >&2; exit 1";
        let why = |script| english(&run(script).unwrap_err());
        assert_eq!(why(refused), "elevate: Dana is not an administrator");
        assert_eq!(why("exit 1"), "The administrator did not allow it.");
        fs::remove_dir_all(folder).unwrap();
        assert!(remove_for_everyone(&elevate, "a.b").is_err(), "it is gone");
    }
}
