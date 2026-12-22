// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines a bundle's runner and the window server say to each other
//! when the runner brings a socket for its app (windowd(1), ADR 0841).
//!
//! A bundle's program runs in a sandbox that holds no path to the
//! desktop's socket. For a program that was given `display`, `bundle
//! run` binds a listening socket in a folder of its own, which the
//! sandbox sees, connects to the window server's socket for runners,
//! which is the desktop's with [`SUFFIX`] after its name, and writes
//! one [`Ask`] with the listening socket as a descriptor (SCM_RIGHTS).
//! The window server answers with an [`Answer`]. From [`Answer::Ok`]
//! on, a program that connects to the app's socket is that app to the
//! window server, with the grants the runner named.
//!
//! In a screen session the runner does not connect itself, as any
//! program of the person's could: authd(8), which started the runner,
//! connects as root, writes [`Noted`], the app it started that runner
//! for, and hands the connection to it (ADR 1098). What was written
//! first cannot be taken back, so the window server takes the runner's
//! word for that app alone.
//!
//! The runner keeps its connection open for as long as the app runs.
//! When it closes, the window server stops listening at the app's
//! socket; the programs that are connected stay until they end.
//!
//! Every line ends with a newline and is no longer than [`LINE_MAX`].
//!
//! [`socket_named`] is where a program's environment says the desktop's
//! socket is, for a runner and for anything else that hands a desktop
//! on to a program it starts.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// What follows the name of the desktop's socket in the name of its
/// socket for runners: `wayland-0.apps` beside `wayland-0`.
pub const SUFFIX: &str = ".apps";

/// The bytes of the longest line, with its newline.
pub const LINE_MAX: usize = 512;

/// The word for the grant that lets an app read the clipboard while
/// another program has the keyboard: the permission's own name.
pub const READS_CLIPBOARD: &str = "clipboard.read";

/// The word for an app that is not to come to the front as it opens.
const QUIET: &str = "quiet";

/// Where the desktop's socket is as a program's environment names it:
/// `named` is what WAYLAND_DISPLAY says, a whole path or a name in the
/// folder `folder`, which is what XDG_RUNTIME_DIR says. `None` when
/// they name none: no name, or a name with no folder that is a whole
/// path.
pub fn socket_named(named: Option<&OsStr>, folder: Option<&OsStr>) -> Option<PathBuf> {
    let named = Path::new(named.filter(|named| !named.is_empty())?);
    if named.is_absolute() {
        return Some(named.to_path_buf());
    }
    let folder = Path::new(folder?);
    folder.is_absolute().then(|| folder.join(named))
}

/// Whether `word` can stand in a line as one word: printable ASCII with
/// no space, so that a line has one reading.
fn one_word(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_graphic())
}

/// What authd writes on a runner's connection before it hands it over:
/// the ID of the app it started that runner for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noted(pub String);

impl Noted {
    /// The line that says it; `None` for an ID no line can hold, which is
    /// none a bundle has.
    pub fn line(&self) -> Option<String> {
        let line = format!("noted {}\n", self.0);
        (one_word(&self.0) && line.len() <= LINE_MAX).then_some(line)
    }

    /// What `line` notes, with or without its newline, if it does.
    pub fn parse(line: &str) -> Option<Noted> {
        let id = line.strip_suffix('\n').unwrap_or(line).strip_prefix("noted ")?;
        one_word(id).then(|| Noted(id.to_owned()))
    }
}

/// What a runner asks of the window server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The bundle's ID.
    pub id: String,
    /// Whether the app was given `clipboard.read`.
    pub reads_clipboard: bool,
    /// Whether the app was started for something that is not to bring it
    /// up, such as what an AI client asked of it: its first window opens
    /// behind the one in front.
    pub quiet: bool,
}

impl Ask {
    /// The line that says it, or `None` when the ID is not one word or
    /// the line would be longer than [`LINE_MAX`].
    pub fn line(&self) -> Option<String> {
        let mut line = format!("app {}", self.id);
        for (said, word) in [(self.reads_clipboard, READS_CLIPBOARD), (self.quiet, QUIET)] {
            if said {
                line.extend([" ", word]);
            }
        }
        line.push('\n');
        (one_word(&self.id) && line.len() <= LINE_MAX).then_some(line)
    }

    /// What `line` asks, with or without its newline, if it is a line a
    /// runner may send.
    pub fn parse(line: &str) -> Option<Ask> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let mut words = line.strip_prefix("app ")?.split(' ');
        let id = words.next().filter(|id| one_word(id))?;
        let mut ask = Ask { id: id.to_owned(), reads_clipboard: false, quiet: false };
        for word in words {
            let said = match word {
                READS_CLIPBOARD => &mut ask.reads_clipboard,
                QUIET => &mut ask.quiet,
                _ => return None,
            };
            // Each once.
            if core::mem::replace(said, true) {
                return None;
            }
        }
        Some(ask)
    }
}

/// What the window server answers a runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It listens at the app's socket.
    Ok,
    /// It does not, and why, for the person who ran the app to read.
    Refused(String),
}

impl Answer {
    /// The line that says it. A reason is cut where the line would grow
    /// past [`LINE_MAX`], and what it has that no line may hold is
    /// written as `?`.
    pub fn line(&self) -> String {
        match self {
            Answer::Ok => "ok\n".to_owned(),
            Answer::Refused(why) => {
                let room = LINE_MAX - "refused \n".len();
                let plain = |c: char| if c.is_ascii_graphic() || c == ' ' { c } else { '?' };
                let why: String = why.chars().map(plain).take(room).collect();
                format!("refused {why}\n")
            }
        }
    }

    /// The answer `line` is, with or without its newline, if it is one.
    pub fn parse(line: &str) -> Option<Answer> {
        match line.strip_suffix('\n').unwrap_or(line) {
            "ok" => Some(Answer::Ok),
            refused => refused.strip_prefix("refused ").map(|why| Answer::Refused(why.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: &str, reads_clipboard: bool) -> Ask {
        Ask { id: id.to_owned(), reads_clipboard, quiet: false }
    }

    #[test]
    fn every_line_is_read_as_what_it_was_written_for() {
        let quiet = Ask { quiet: true, ..ask("org.example.notes", true) };
        for asked in [ask("org.example.notes", false), ask("org.example.notes@2", true), quiet] {
            let line = asked.line().unwrap();
            assert!(line.ends_with('\n') && line.len() <= LINE_MAX, "{line:?}");
            assert_eq!(Ask::parse(&line), Some(asked.clone()));
            assert_eq!(Ask::parse(line.trim_end()), Some(asked));
        }
        for answer in [Answer::Ok, Answer::Refused("too many apps show windows".to_owned())] {
            let line = answer.line();
            assert!(line.ends_with('\n') && line.len() <= LINE_MAX, "{line:?}");
            assert_eq!(Answer::parse(&line), Some(answer));
        }
    }

    #[test]
    fn what_authd_notes_is_no_runner_s_line() {
        let noted = Noted("org.example.notes".to_owned());
        let line = noted.line().unwrap();
        assert_eq!((line.as_str(), Ask::parse(&line)), ("noted org.example.notes\n", None));
        assert_eq!(Noted::parse(&line), Some(noted));
        for line in ["", "noted", "noted ", "noted a b", "app a", "Noted a"] {
            assert_eq!(Noted::parse(line), None, "{line:?}");
        }
        for id in ["", "two words", "line\nbreak", &"a".repeat(LINE_MAX)] {
            assert_eq!(Noted(id.to_owned()).line(), None);
        }
    }

    #[test]
    fn a_line_that_is_none_of_them_is_nothing() {
        let lines = ["", "app", "app ", "app  x", "app a b", "app a clipboard.read b", "App a"];
        let more = ["app a\tb", "app a clipboard.write", "ok app a", "app a quiet quiet"];
        for line in lines.into_iter().chain(more) {
            assert_eq!(Ask::parse(line), None, "{line:?}");
        }
        for line in ["", "OK", "ok ", "refused", "lent 1"] {
            assert_eq!(Answer::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn an_id_no_line_can_hold_is_not_written() {
        assert_eq!(ask("", false).line(), None);
        assert_eq!(ask("two words", false).line(), None);
        assert_eq!(ask("line\nbreak", false).line(), None);
        assert_eq!(ask(&"a".repeat(LINE_MAX), false).line(), None);
    }

    #[test]
    fn the_desktop_s_socket_is_a_whole_path_or_a_name_in_the_runtime_folder() {
        let os = |text: &'static str| Some(OsStr::new(text));
        let named = socket_named(os("wayland-1"), os("/tmp/runtime-1000"));
        assert_eq!(named, Some("/tmp/runtime-1000/wayland-1".into()));
        // A whole path needs no folder, and is not looked for in one.
        let whole = "/system/live/authd/tmp/1000/runtime-1000/wayland-0";
        assert_eq!(socket_named(os(whole), None), Some(whole.into()));
        assert_eq!(socket_named(os(whole), os("/elsewhere")), Some(whole.into()));
        // No desktop, or a name with no folder to find it in.
        assert_eq!(socket_named(None, os("/tmp/runtime-1000")), None);
        assert_eq!(socket_named(os(""), os("/tmp/runtime-1000")), None);
        assert_eq!(socket_named(os("wayland-0"), None), None);
        assert_eq!(socket_named(os("wayland-0"), os("runtime")), None);
    }

    #[test]
    fn a_reason_is_one_line_however_it_was_given() {
        let line = Answer::Refused(format!("no\nroom\u{7f} {}", "x".repeat(LINE_MAX))).line();
        assert_eq!(line.len(), LINE_MAX);
        assert!(line.starts_with("refused no?room? xxx") && line.ends_with("x\n"));
        assert_eq!(line.matches('\n').count(), 1);
    }
}
