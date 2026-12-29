// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What runs of an app have shown about its permissions, kept in
//! `target/dukovo/advice.json` of the app's Cargo target folder.
//!
//! A run writes the file as it ends, as an [`Advice`] in JSON: what was
//! refused, and which permissions each of the last [`RUNS_KEPT`] runs asked
//! for and used.
//! `dukovo permissions` reads it.
//!
//! ```json
//! {"refusals": [{"permission": "network.outbound",
//!                "words": "connect to sync.example.org, port 443",
//!                "count": 1, "place": {"file": "src/sync.rs", "line": 41}}],
//!  "runs": [{"asked": ["display", "files.folder"], "used": ["display"]}]}
//! ```

use std::path::{Path, PathBuf};

use app_build::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::outside;
use crate::say::printable;

/// How many runs a permission may go unused before that is worth a word.
pub const RUNS_KEPT: usize = 5;

/// One app is not refused more different things than this in a run; a
/// file that says more is cut.
const REFUSALS_MOST: usize = 64;

/// There are fewer permissions than this.
const USED_MOST: usize = 128;

/// A line of a refusal or a path, as a terminal shows it.
pub const WORDS_MOST: usize = 200;

/// Room for [`REFUSALS_MOST`] refusals and [`RUNS_KEPT`] runs many times
/// over.
const FILE_MOST: u64 = 1 << 20;

/// What the runs have shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    /// What the system refused the app in its last run.
    #[serde(default)]
    pub refusals: Vec<Refusal>,
    /// The runs, the oldest first.
    #[serde(default)]
    pub runs: Vec<Run>,
}

/// Something the app was refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The permission that would have allowed it.
    pub permission: String,
    /// What was refused, such as `connect to sync.example.org, port 443`.
    pub words: String,
    /// How often.
    pub count: u32,
    /// The line of the app's own code that asked, if it is known.
    #[serde(default)]
    pub place: Option<Place>,
}

/// A line of the app's code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The file, below the app's folder, with `/` between its parts.
    pub file: String,
    /// The line, the first being 1.
    pub line: u32,
}

impl Place {
    /// Line `line`, or the first for a line of 0, of `file`, a path below the
    /// app's folder as this system writes one.
    #[must_use]
    pub fn new(file: &Path, line: usize) -> Place {
        let parts: Vec<_> = file.iter().map(|part| part.to_string_lossy()).collect();
        let line = u32::try_from(line).unwrap_or(u32::MAX).max(1);
        Place { file: parts.join("/"), line }
    }
}

/// One run of the app.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The permissions the app asked for then: a run says nothing about one
    /// that came later.
    #[serde(default)]
    pub asked: Vec<String>,
    /// The permissions it used, and those it has of which a run cannot
    /// tell whether they are used.
    #[serde(default)]
    pub used: Vec<String>,
}

/// The file below the Cargo target folder `target`.
#[must_use]
pub fn file(target: &Path) -> PathBuf {
    target.join("dukovo").join("advice.json")
}

impl Advice {
    /// What is kept for the app in `folder`, if a run has left anything.
    /// The target folder is Cargo's: `target_override` where
    /// `CARGO_TARGET_DIR` names one, else that of the app's workspace.
    ///
    /// # Errors
    ///
    /// If the file is there and is not what a run writes.
    pub fn read(folder: &Path, target_override: Option<&Path>) -> Result<Option<Advice>> {
        let target = match target_override {
            Some(target) => folder.join(target),
            None => {
                outside::workspace_of(folder).unwrap_or_else(|| folder.to_path_buf()).join("target")
            }
        };
        let path = file(&target);
        if !path.is_file() {
            return Ok(None);
        }
        let text = outside::read(&path, FILE_MOST)?;
        let advice: Advice = serde_json::from_str(&text)
            .context(|| format!("{} is not what a run writes", path.display()))?;
        Ok(Some(advice.bounded()))
    }

    /// The advice cut to its bounds, and its text made safe to show.
    fn bounded(mut self) -> Advice {
        let clean = |text: &mut String| *text = printable(text, WORDS_MOST);
        self.refusals.truncate(REFUSALS_MOST);
        for refusal in &mut self.refusals {
            clean(&mut refusal.permission);
            clean(&mut refusal.words);
            if let Some(place) = &mut refusal.place {
                clean(&mut place.file);
            }
        }
        self.runs.drain(..self.runs.len().saturating_sub(RUNS_KEPT));
        for run in &mut self.runs {
            run.asked.truncate(USED_MOST);
            run.used.truncate(USED_MOST);
        }
        self
    }

    /// Those of `asked` that no run used, each with the number of kept runs
    /// that asked for it. One that fewer than [`RUNS_KEPT`] asked for is not
    /// among them: a run seldom does all that the app can.
    #[must_use]
    pub fn unused<'a>(&self, asked: impl IntoIterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
        let has = |list: &[String], name: &str| list.iter().any(|one| one == name);
        asked
            .into_iter()
            .filter(|name| !self.runs.iter().any(|run| has(&run.used, name)))
            .map(|name| (name, self.runs.iter().filter(|run| has(&run.asked, name)).count()))
            .filter(|(_, runs)| *runs >= RUNS_KEPT)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    fn run(asked: &[&str], used: &[&str]) -> Run {
        let owned = |names: &[&str]| names.iter().map(ToString::to_string).collect();
        Run { asked: owned(asked), used: owned(used) }
    }

    #[test]
    fn a_permission_is_unused_when_none_of_the_runs_that_asked_for_it_used_it() {
        let both = ["display", "clipboard.read"];
        let mut runs = vec![run(&both, &["display"])];
        runs.extend((2..RUNS_KEPT).map(|_| run(&both, &[])));
        let mut advice = Advice { refusals: Vec::new(), runs };
        assert!(advice.unused(both).is_empty(), "too few runs to say so");
        advice.runs.push(run(&both, &[]));
        assert_eq!(advice.unused(both), [("clipboard.read", RUNS_KEPT)]);
        assert!(advice.unused(["files.home"]).is_empty(), "no run had it");
        assert!(Advice::default().unused(["display"]).is_empty(), "nothing has run");
    }

    #[test]
    fn what_a_run_writes_is_read_back_from_the_workspace_s_target() {
        let folder = Scratch::new("advice");
        folder.write("Cargo.toml", "[workspace]\nmembers = [\"app\"]\n");
        folder.write("app/Cargo.toml", "[package]\nname = \"app\"\n");
        let advice = Advice {
            refusals: vec![Refusal {
                permission: "notifications".into(),
                words: "1 notification not shown".into(),
                count: 1,
                place: Some(Place { file: "src/remind.rs".into(), line: 18 }),
            }],
            runs: vec![run(&["display"], &["display"])],
        };
        folder.write("target/dukovo/advice.json", &serde_json::to_string(&advice).unwrap());
        assert_eq!(Advice::read(&folder.0.join("app"), None).unwrap(), Some(advice));
        assert_eq!(Advice::read(&folder.0.join("app"), Some(Path::new("other"))).unwrap(), None);
    }

    #[test]
    fn only_the_last_runs_count_and_control_characters_are_taken_out() {
        let folder = Scratch::new("advice-bounds");
        let asked = ["clipboard.read"];
        let mut runs = vec![run(&asked, &asked)];
        runs.extend((0..RUNS_KEPT).map(|_| run(&asked, &[])));
        let refusal = Refusal {
            permission: "notifications".into(),
            words: "a\u{1b}[2J".into(),
            count: 1,
            place: None,
        };
        let advice = Advice { refusals: vec![refusal; REFUSALS_MOST + 1], runs };
        folder.write("target/dukovo/advice.json", &serde_json::to_string(&advice).unwrap());
        let read = Advice::read(&folder.0, None).unwrap().unwrap();
        assert_eq!(read.unused(asked), [("clipboard.read", RUNS_KEPT)]);
        assert_eq!(read.refusals.len(), REFUSALS_MOST);
        assert_eq!(read.refusals[0].words, "a [2J");
    }

    #[test]
    fn a_file_that_no_run_wrote_is_an_error_that_names_it() {
        let folder = Scratch::new("advice-broken");
        folder.write("target/dukovo/advice.json", "[1]");
        let why = Advice::read(&folder.0, None).unwrap_err();
        assert!(why.message.contains("advice.json is not what a run writes"), "{why}");
    }
}
