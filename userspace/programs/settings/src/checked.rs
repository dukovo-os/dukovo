// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What dukovo-check(8) found on this computer, point by point, and which of
//! its warnings the person keeps as they are.
//!
//! The service of that name looks once a day and keeps what it found in a file
//! that administrators can read ([`read`]). [`again`] has it look now, for
//! which the system asks for an administrator. Both wait, so they are not for
//! the thread that draws. `dukovo-check --last` prints what is read here.

use std::io;
use std::path::Path;

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands, Text, t};
use serde_json::Value;
use settings_file::read_within;

use crate::computer::{Computer, Outcome, as_administrator};

/// The version of the file that is read here. A later one may mean something
/// else by the same words.
const VERSION: u32 = 1;

/// The most bytes of the file: some hundred times what it has.
const FILE_MOST: u64 = 512 * 1024;

/// The most points of a file, and the most characters of a word of one.
const POINTS_MOST: usize = 200;
const WORDS_MOST: usize = 400;

/// The most points that a person keeps. The first kept are open again.
const KEPT_MOST: usize = 100;

/// How a point came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// It is in order.
    Passed,
    /// It should not be so.
    Warning,
    /// Something failed: a disk, or the last test of the hardware.
    Failed,
    /// It could not be looked at.
    Skipped,
}

/// One point.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Point {
    /// What it is about, such as `ssh`.
    pub area: String,
    /// The check's name there.
    pub check: String,
    /// How it came out.
    pub found: Found,
    /// What was found, in the program's own words.
    pub detail: String,
    /// The ID of the warning, such as `SEC-110`.
    pub id: Option<String>,
    /// What the program says there is to do.
    pub fix: Option<String>,
}

/// The warnings whose words count days or tries, and so are others each day
/// while the point is the same.
const COUNTING: [&str; 3] = ["SEC-131", "SEC-140", "SEC-170"];

impl Point {
    /// Whether it is to be told: a warning or a failure.
    pub(crate) fn is_open(&self) -> bool {
        matches!(self.found, Found::Warning | Found::Failed)
    }

    /// Whether the person may keep it as it is. What failed gets worse by
    /// itself, so it stays open.
    pub(crate) fn may_be_kept(&self) -> bool {
        self.found == Found::Warning
    }

    /// What tells it from every other for [`KeptPoints`]. What was found is
    /// part of it: who keeps one account without a password hears of a second.
    pub(crate) fn name(&self) -> String {
        match &self.id {
            Some(id) if COUNTING.contains(&id.as_str()) => id.clone(),
            Some(id) => format!("{id} {}", self.detail),
            None => format!("{} {} {}", self.area, self.check, self.detail),
        }
    }

    /// The point that `value` has, one of the file's results.
    fn of(value: &Value) -> Option<Point> {
        let words = |key: &str| {
            let words = value[key].as_str()?.chars().filter(|c| !c.is_control());
            Some(words.take(WORDS_MOST).collect())
        };
        let found = match value["result"].as_str()? {
            "passed" => Found::Passed,
            "warning" => Found::Warning,
            "failed" => Found::Failed,
            "skipped" => Found::Skipped,
            _ => return None,
        };
        Some(Point {
            area: words("area")?,
            check: words("check")?,
            found,
            detail: words("detail")?,
            id: words("id"),
            fix: words("fix"),
        })
    }
}

/// What the last look found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Checked {
    /// When it ended.
    pub at: DateTime,
    /// The points, in the program's order.
    pub points: Vec<Point>,
}

/// Why it is not known what a look found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NotKnown {
    /// There was no look yet.
    Never,
    /// Only an administrator may know.
    AdministratorsOnly,
    /// The file does not read, and why.
    Unread(Text),
}

/// What the last look found, as `file` has it.
///
/// # Errors
///
/// Why that is not known.
pub(crate) fn read(file: &Path) -> Result<Checked, NotKnown> {
    let text = match read_within(file, FILE_MOST) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(NotKnown::Never),
        Err(why) if why.kind() == io::ErrorKind::PermissionDenied => {
            return Err(NotKnown::AdministratorsOnly);
        }
        Err(why) => return Err(NotKnown::Unread(Text::data(&why.to_string()))),
    };
    of(&text).ok_or_else(|| NotKnown::Unread(t!("points-odd")))
}

/// What a look found, if `text` is a file of the version that is read here,
/// with every one of its points: one that is left out would be told of as if
/// there were nothing.
fn of(text: &str) -> Option<Checked> {
    let written: Value = serde_json::from_str(text).ok()?;
    if written["version"] != VERSION {
        return None;
    }
    let points = written["results"].as_array().filter(|all| all.len() <= POINTS_MOST)?;
    let points = points.iter().map(Point::of).collect::<Option<_>>()?;
    Some(Checked { at: written["checked"].as_str()?.parse().ok()?, points })
}

/// Has an administrator look now, and gives what was found.
///
/// # Errors
///
/// Why nobody looked; none where the person closed the system's question.
pub(crate) fn again(computer: &Computer) -> Result<Checked, Option<Text>> {
    let before = read(&computer.checked).ok().map(|checked| checked.at);
    let outcome = as_administrator(&computer.elevate, &["dukovo-check".to_owned()]);
    // It ends with an error too if it found something, so what counts is
    // whether there is a newer look than before.
    match (read(&computer.checked), outcome) {
        (_, Outcome::Canceled) => Err(None),
        (Ok(checked), _) if Some(checked.at) != before => Ok(checked),
        (_, Outcome::Failed(why)) => Err(Some(why)),
        (_, Outcome::Done) => Err(Some(t!("points-odd"))),
    }
}

/// The warnings that the person keeps as they are.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "kept-points")]
pub struct KeptPoints {
    /// Their names, as `Point::name` gives them, the last kept last.
    pub points: Vec<String>,
}

impl KeptPoints {
    /// Whether `point` is kept.
    pub(crate) fn has(&self, point: &Point) -> bool {
        point.may_be_kept() && self.points.contains(&point.name())
    }
}

/// What is done with the points that are kept.
#[derive(Clone, Debug, PartialEq)]
pub enum Keeps {
    /// The point of this name stays as it is.
    Keep(String),
    /// It is open again.
    TakeUp(String),
}

impl Commands for Keeps {
    fn id(&self) -> &'static str {
        match self {
            Keeps::Keep(_) => "kept-points.keep",
            Keeps::TakeUp(_) => "kept-points.take-up",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for Keeps {
    type Model = KeptPoints;
}

impl Model for KeptPoints {
    type Command = Keeps;

    fn run(&mut self, command: Keeps, _cx: &mut ModelCx<KeptPoints>) {
        let (Keeps::Keep(name) | Keeps::TakeUp(name)) = &command;
        self.points.retain(|kept| kept != name);
        if let Keeps::Keep(name) = command {
            self.points.push(name);
            let over = self.points.len().saturating_sub(KEPT_MOST);
            self.points.drain(..over);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::computer::tests::{folder, program};

    fn point(id: Option<&str>, found: Found, detail: &str) -> Point {
        Point {
            area: "ssh".into(),
            check: "passwords".into(),
            found,
            detail: detail.into(),
            id: id.map(str::to_owned),
            fix: None,
        }
    }

    #[test]
    fn what_dukovo_check_writes_reads_as_its_points() {
        let folder = folder("checked");
        let file = folder.join("last.json");
        assert_eq!(read(&file), Err(NotKnown::Never));
        let written = json!({
            "version": 1, "checked": "2026-11-20T05:17:03Z", "release": "1.8.0", "later": true,
            "results": [
                {"area": "ssh", "check": "passwords", "result": "warning", "detail": "yes\u{7}",
                 "id": "SEC-110", "fix": "Add your key."},
                {"area": "time", "check": "clock", "result": "passed", "detail": "ok"},
            ],
            "counts": {"passed": 1, "warning": 1, "failed": 0, "skipped": 0},
        });
        fs::write(&file, written.to_string()).unwrap();
        let checked = read(&file).unwrap();
        assert_eq!(checked.at.to_string(), "2026-11-20T05:17:03Z");
        assert_eq!(checked.points.len(), 2);
        let first = &checked.points[0];
        assert_eq!((first.detail.as_str(), first.id.as_deref()), ("yes", Some("SEC-110")));
        assert!(first.is_open() && !checked.points[1].is_open());
        for odd in [r#"{"version": 2, "checked": "x", "results": []}"#, "{", r#"{"version": 1}"#] {
            fs::write(&file, odd).unwrap();
            assert!(matches!(read(&file), Err(NotKnown::Unread(_))), "{odd}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_look_that_found_something_ends_with_an_error_and_counts() {
        let folder = folder("again");
        let computer = Computer::below(&folder);
        let writes = |at: &str, status: u32| {
            format!(
                "[ \"$*\" = dukovo-check ] || exit 9\n\
                 echo '{{\"version\": 1, \"checked\": \"2026-11-20T05:17:{at}Z\", \"results\": []}}' > '{}'\n\
                 exit {status}",
                computer.checked.display()
            )
        };
        program(&computer.elevate, &writes("03", 2));
        assert!(again(&computer).is_ok(), "status 2 is a warning that was found");
        program(&computer.elevate, "echo 'it is locked' >&2; exit 3");
        assert_eq!(again(&computer), Err(Some(Text::data("it is locked"))), "that look is old");
        program(&computer.elevate, "echo 'elevate: no password was typed' >&2; exit 1");
        assert_eq!(again(&computer), Err(None));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_kept_is_what_was_found_then_and_no_failure() {
        let kept = |point: &Point| KeptPoints { points: vec![point.name()] };
        let one = point(Some("SEC-120"), Found::Warning, "bob has no password");
        let both = point(Some("SEC-120"), Found::Warning, "alice and bob have no password");
        assert!(kept(&one).has(&one));
        assert!(!kept(&one).has(&both), "a second account without a password is open");
        let days = |days| point(Some("SEC-140"), Found::Warning, days);
        assert!(kept(&days("1 day ago")).has(&days("5 days ago")), "it is the same clock");
        let failed = point(Some("HW-113"), Found::Failed, "a disk fails");
        assert!(!kept(&failed).has(&failed));
    }
}
