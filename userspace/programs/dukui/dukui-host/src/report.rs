// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the program that runs an app's previews is asked, and what it
//! answers in files: which previews there are, and how each looks in other
//! themes, languages and sizes.
//!
//! The previews are tests of the app's test program, so its harness lists
//! them, runs one or runs all on every core. What such a test does is said
//! by the environment: with nothing set it checks that the preview opens,
//! and its golden pictures; [`MODE`] has it say what it is, run it alive,
//! or answer an [`Ask`].

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::shown::Shown;

/// The variable that says what a preview's test does: [`LIST`], [`LIVE`] or
/// the path of a file with an [`Ask`].
pub const MODE: &str = "DUKUI_PREVIEW";

/// The preview writes a line that begins with [`LISTED`] and is a
/// [`Listed`].
pub const LIST: &str = "list";

/// The preview runs and speaks over its pipe ([`crate::wire`]).
pub const LIVE: &str = "live";

/// What a line of [`LIST`] begins with, before its JSON.
pub const LISTED: &str = "dukovo-preview: ";

/// The variable with the folder of Dukovo's own fonts, icons and time
/// zones, which an app finds in `/system/resources` there.
pub const RESOURCES: &str = "DUKUI_RESOURCES";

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
}

/// What a variant's preview is asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// A name with no spaces, which its picture's file is named with.
    pub name: String,
    /// What the preview is shown with.
    pub shown: Shown,
}

/// What each preview that runs is asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// The folder the answers go to.
    pub out: PathBuf,
    /// The variants each preview is shown in.
    pub variants: Vec<Variant>,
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
}

/// A variant's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The variant's name.
    pub variant: String,
    /// The file of its picture, below the folder of the answers.
    pub picture: Option<PathBuf>,
    /// What is wrong with it.
    pub findings: Vec<Finding>,
    /// Why it could not be shown, if it could not.
    pub failed: Option<String>,
}

/// A preview's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// Which it is.
    pub preview: Listed,
    /// Each variant, in the order they were asked for.
    pub seen: Vec<Seen>,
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

impl Answer {
    /// Writes the answer into the folder `out`, whole or not at all: it is
    /// there once every picture of it is.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn write(&self, out: &Path) -> io::Result<()> {
        let stem = stem(&self.preview.test);
        let partial = out.join(format!("{stem}.partial"));
        fs::write(&partial, serde_json::to_vec(self)?)?;
        fs::rename(partial, out.join(format!("{stem}.json")))
    }

    /// The answer of the preview whose test is `test` in the folder `out`,
    /// if it is there.
    ///
    /// # Errors
    ///
    /// When it is there and does not read.
    pub fn read(out: &Path, test: &str) -> io::Result<Option<Answer>> {
        match fs::read(out.join(format!("{}.json", stem(test)))) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Listed {
    /// The preview that `line` of a test program's output names, if it names
    /// one. A line may begin with the harness's own words.
    #[must_use]
    pub fn read(line: &str) -> Option<Listed> {
        let (_, listed) = line.split_once(LISTED)?;
        serde_json::from_str(listed.trim_end()).ok()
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
    fn an_answer_is_found_by_its_preview_s_test() {
        let out = std::env::temp_dir().join(format!("dukui-host-report-{}", std::process::id()));
        fs::create_dir_all(&out).unwrap();
        let answer = Answer {
            preview: listed(),
            seen: vec![Seen {
                variant: "long-words".into(),
                picture: Some("editor-long_titles-long-words.png".into()),
                findings: vec![Finding {
                    rule: "cut-words".into(),
                    level: Level::Error,
                    what: "The words of the button \"New note\" are cut.".into(),
                    short: "the button's words are cut".into(),
                    place: Some([12, 8, 90, 28]),
                }],
                failed: None,
            }],
        };
        answer.write(&out).unwrap();
        assert!(out.join("editor-long_titles.json").is_file());
        assert_eq!(Answer::read(&out, &listed().test).unwrap(), Some(answer));
        assert_eq!(Answer::read(&out, "sync::signing_in::dukui_preview").unwrap(), None);
        fs::remove_dir_all(out).unwrap();
    }
}
