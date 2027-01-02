// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the program that runs an app's previews is asked, and what it
//! answers: which previews there are, and how each looks in other themes,
//! languages and sizes. It answers in lines of its output, and its pictures
//! are files.
//!
//! The previews are tests of the app's test program, so its harness lists
//! them, runs one or runs all on every core. What such a test does is said
//! by the environment: with nothing set it checks that the preview opens,
//! and its golden pictures; [`MODE`] has it say what it is, run it alive,
//! or answer an [`Ask`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::shown::Shown;

/// The variable that says what a preview's test does: [`LIST`], [`LIVE`] or
/// the path of a file with an [`Ask`]. [`NO_WINDOW`] is for the app's own
/// program.
pub const MODE: &str = "DUKUI_PREVIEW";

/// The preview writes a line that begins with [`LISTED`] and is a
/// [`Listed`].
pub const LIST: &str = "list";

/// The preview runs and speaks over its pipe ([`crate::wire`]).
pub const LIVE: &str = "live";

/// The app's program runs where no window may open, as `dukovo check` tries
/// one that works in a terminal: launching a window writes
/// [`WINDOW_ASKED`] and fails.
pub const NO_WINDOW: &str = "none";

/// The line a program writes when it launches a window where
/// [`NO_WINDOW`] allows none.
pub const WINDOW_ASKED: &str = "dukovo-window: asked";

/// What a line of [`LIST`] begins with, before its JSON.
pub const LISTED: &str = "dukovo-preview: ";

/// What a line that answers an [`Ask`] begins with, before the JSON of its
/// [`Told`].
pub const TOLD: &str = "dukovo-answer: ";

/// The variable with the folder of Dukovo's own fonts, icons and time
/// zones, which an app finds in `/system/resources` there.
pub const RESOURCES: &str = "DUKUI_RESOURCES";

/// The variable with the program that fetches an app's pictures from the web
/// on a developer's computer, which `dukovo` answers as with the argument
/// `web-picture`.
pub const WEB_PICTURE: &str = "DUKUI_WEB_PICTURE";

/// The variable with the project's folder, whose words and pictures the app
/// shows. Without it, it is the one Cargo names to a test it runs.
pub const PROJECT: &str = "DUKUI_PREVIEW_PROJECT";

/// The variable with the folder that a live preview keeps its files in: one
/// of the window's that shows it, so that the app's next build goes on with
/// them. Without it the app makes one and removes it.
pub const HOME: &str = "DUKUI_PREVIEW_HOME";

/// The end of the name of every preview's test.
pub const TEST: &str = "::dukui_preview";

/// A preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// The name of its test, which runs it.
    pub test: String,
    /// Its name as the person reads it: "Long titles".
    pub name: String,
    /// The file it is in, as the compiler names it.
    pub file: PathBuf,
    /// Its line there.
    pub line: u32,
    /// Its pictures are kept.
    pub golden: bool,
    /// Its picture is on the page people get the app from.
    #[serde(default)]
    pub page: bool,
}

/// What a variant's preview is asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// A name with no spaces, which its picture's file is named with.
    pub name: String,
    /// What the preview is shown with.
    pub shown: Shown,
}

/// What the previews of a program are asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// The folder the pictures go to.
    pub out: PathBuf,
    /// The variants there are.
    pub variants: Vec<Variant>,
    /// Which previews are shown, by the names of their tests, each in which
    /// of `variants`, by their places. The others do nothing.
    pub previews: BTreeMap<String, Vec<usize>>,
    /// A picture of each is wanted, in its frame over the wallpaper.
    pub pictures: bool,
    /// What is wrong with each is wanted.
    pub findings: bool,
    /// How many variants of a preview are shown at a time.
    pub at_once: usize,
}

/// How bad a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Something a person would trip over in some variants.
    Advice,
    /// Something a person cannot use.
    Error,
}

/// Something that is wrong with a preview in one variant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The rule it breaks, by its name in dukovo-check(7).
    pub rule: String,
    /// How bad it is.
    pub level: Level,
    /// What is wrong, as a sentence.
    pub what: String,
    /// The same in a few words, for beneath a picture: "the button's words
    /// are cut".
    pub short: String,
    /// Where in the window: left, top, width and height in points.
    pub place: Option<[i32; 4]>,
    /// The file and the line where the app made the element, as the compiler
    /// names them.
    pub made: Option<(PathBuf, u32)>,
}

/// A variant's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The variant's name.
    pub variant: String,
    /// The file of its picture, below [`Ask::out`].
    pub picture: Option<PathBuf>,
    /// What is wrong with it.
    pub findings: Vec<Finding>,
    /// Why it could not be shown, if it could not.
    pub failed: Option<String>,
    /// How long it took from making the app until its window stood still and
    /// could be drawn.
    pub opened: Duration,
}

/// What a program tells of the previews it was asked for, each in a line of
/// its own as it comes: what had begun when the program ended is what ended
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Told {
    /// The preview of `test` begins to be shown in `variant`.
    Begins {
        /// The name of the preview's test.
        test: String,
        /// The variant's name.
        variant: String,
    },
    /// It has been shown there.
    Seen {
        /// The name of the preview's test.
        test: String,
        /// What was seen.
        seen: Seen,
    },
}

impl Ask {
    /// The ask in the file `path`.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    pub fn read(path: &Path) -> io::Result<Ask> {
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }

    /// Writes the ask to the file `path`.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        fs::write(path, serde_json::to_vec(self)?)
    }
}

/// The name files of the preview whose test is `test` begin with: its
/// module and its function, `editor-long_titles`.
#[must_use]
pub fn stem(test: &str) -> String {
    test.strip_suffix(TEST).unwrap_or(test).replace("::", "-")
}

impl Told {
    /// What `line` of a test program's output tells, if it tells anything.
    #[must_use]
    pub fn read(line: &str) -> Option<Told> {
        read(line, TOLD)
    }

    /// The line that tells it.
    ///
    /// # Errors
    ///
    /// When a file's name is no text.
    pub fn line(&self) -> io::Result<String> {
        Ok(format!("{TOLD}{}", serde_json::to_string(self)?))
    }
}

/// The JSON after `begins` in `line`. What is before it is of the harness, or
/// of the app, which may write a part of a line.
fn read<T: DeserializeOwned>(line: &str, begins: &str) -> Option<T> {
    let (_, json) = line.split_once(begins)?;
    serde_json::from_str(json.trim_end()).ok()
}

/// Whether `path` is modules and a function as Rust names them, of which
/// some are as `r#type`.
fn is_path_of_code(path: &str) -> bool {
    let is_name = |name: &str| {
        let letter = |one: char| one.is_alphanumeric() || one == '_' || one == '#';
        !name.is_empty() && name.chars().all(letter)
    };
    path.split("::").all(is_name)
}

impl Listed {
    /// The preview that `line` of a test program's output names, if it names
    /// one. Its pictures' files are named with its test ([`stem`]), which is
    /// to lead to no other folder.
    #[must_use]
    pub fn read(line: &str) -> Option<Listed> {
        read(line, LISTED).filter(|listed: &Listed| is_path_of_code(&listed.test))
    }

    /// The line that names this preview.
    ///
    /// # Errors
    ///
    /// When its file's name is no text.
    pub fn line(&self) -> io::Result<String> {
        Ok(format!("{LISTED}{}", serde_json::to_string(self)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed() -> Listed {
        Listed {
            test: "editor::long_titles::dukui_preview".into(),
            name: "Long titles".into(),
            file: "src/editor.rs".into(),
            line: 12,
            golden: true,
            page: false,
        }
    }

    #[test]
    fn a_preview_is_read_from_its_line_among_a_harness_s() {
        let line = format!("test {} ... {}", listed().test, listed().line().unwrap());
        assert_eq!(Listed::read(&line), Some(listed()));
        assert_eq!(Listed::read("running 3 tests"), None);
        assert_eq!(Listed::read(&format!("{LISTED}{{}}")), None);
    }

    #[test]
    fn a_preview_whose_pictures_would_be_in_another_folder_is_none() {
        let read = |test: &str| {
            let listed = Listed { test: format!("{test}{TEST}"), ..listed() };
            Listed::read(&listed.line().unwrap()).is_some()
        };
        assert!(read("notes") && read("notes::r#type") && read("bücher::größe_2"));
        for test in ["../notes", "/notes", "a::../b", "C:\\notes", "a:b", "a\nb", "a::", ""] {
            assert!(!read(test), "{test}");
        }
    }

    #[test]
    fn what_a_program_tells_is_read_after_what_the_app_wrote_in_the_line() {
        let told = Told::Seen {
            test: listed().test,
            seen: Seen {
                variant: "long-words".into(),
                picture: Some("editor-long_titles-long-words.png".into()),
                findings: vec![Finding {
                    rule: "cut-words".into(),
                    level: Level::Error,
                    what: "The words of the button \"New note\" are cut.".into(),
                    short: "the button's words are cut".into(),
                    place: Some([12, 8, 90, 28]),
                    made: Some(("src/editor.rs".into(), 31)),
                }],
                failed: None,
                opened: Duration::from_millis(12),
            },
        };
        let line = told.line().unwrap();
        assert_eq!(Told::read(&line), Some(told.clone()));
        assert_eq!(Told::read(&format!("loading ... {line}\r")), Some(told));
        assert_eq!(Told::read(&listed().line().unwrap()), None);
        assert_eq!(Listed::read(&line), None);
    }
}
