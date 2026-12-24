// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How what is wrong with an app's code is said: each problem of the
//! compiler's with the line it is in, and the place there marked.

use std::path::Path;

use app_watch::{Level, Problem};
use serde_json::{Value, json};

use crate::say::{Say, Tone, printable};

/// The problems that are shown: a screen of them. Mending the first often
/// mends the rest.
pub const SHOWN: usize = 8;
/// The longest line that is shown of a file's.
const TEXT_MOST: usize = 400;

/// Says the first of `problems` of the app in `folder`, and how many more
/// there are.
pub fn say(say: Say, folder: &Path, problems: &[&Problem]) {
    problems.iter().take(SHOWN).for_each(|problem| say_one(say, folder, problem));
    if let Some(more @ 1..) = problems.len().checked_sub(SHOWN) {
        say.lines(&format!("and {more} more"));
    }
}

/// Says a problem: what is wrong, and below it the line it is in with
/// the place marked.
fn say_one(say: Say, folder: &Path, problem: &Problem) {
    say.object(&object_of(problem));
    let (word, tone) = match problem.level {
        Level::Error => ("error", Tone::Bad),
        Level::Warning => ("warning", Tone::Notice),
    };
    let mut message = problem.message.lines().map(|line| printable(line, TEXT_MOST));
    let first = message.next().unwrap_or_default();
    say.lines(&format!("{}: {first}", say.tone(tone, word)));
    message.for_each(|line| say.lines(&format!("  {line}")));
    let Some(file) = &problem.file else {
        // What Cargo says has its reasons in the lines after the first.
        let rest = problem.rendered.lines().skip(1).filter(|line| !line.trim().is_empty());
        rest.take(SHOWN).for_each(|line| say.lines(&format!("  {}", printable(line, TEXT_MOST))));
        return;
    };
    let place = format!("{}:{}", below(file, folder), problem.line);
    let (text, marks) = marked_text(problem);
    say.lines(&format!("  {}    {text}", say.tone(Tone::Place, &place)));
    if !marks.is_empty() {
        let left = " ".repeat(2 + place.chars().count() + 4);
        say.lines(&format!("{left}{}", say.tone(tone, &marks)));
    }
}

/// The line of code of `problem` without the space before it, and the marks
/// below the part it is about. A tab is one place wide in both.
fn marked_text(problem: &Problem) -> (String, String) {
    let text = printable(problem.text.trim_end(), TEXT_MOST);
    let space = text.chars().take_while(|letter| *letter == ' ').count();
    let end = text.chars().count();
    let at = |mark: u32| usize::try_from(mark).unwrap_or(end).clamp(space, end) - space;
    let (from, to) = (at(problem.marked.0), at(problem.marked.1));
    // One that ends where it begins is between two characters.
    let marks = if text.is_empty() { 0 } else { (to - from).max(1) };
    (text.chars().skip(space).collect(), " ".repeat(from) + &"^".repeat(marks))
}

/// A problem for a program.
fn object_of(problem: &Problem) -> Value {
    json!({
        "kind": match problem.level {
            Level::Error => "problem",
            Level::Warning => "warning",
        },
        "code": problem.code,
        "text": problem.message,
        "file": problem.file,
        "line": problem.line,
        "column": problem.column,
        "rendered": problem.rendered,
    })
}

/// The path of `file` from `folder`, or the whole of it.
pub fn below(file: &Path, folder: &Path) -> String {
    let path = file.strip_prefix(folder).unwrap_or(file).display().to_string();
    printable(&if cfg!(windows) { path.replace('\\', "/") } else { path }, TEXT_MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks_stand_below_what_they_are_about() {
        let problem = Problem {
            level: Level::Error,
            code: None,
            message: String::new(),
            file: None,
            line: 0,
            column: 0,
            text: String::new(),
            marked: (0, 0),
            rendered: String::new(),
        };
        let of = |text: &str, marked| {
            marked_text(&Problem { text: text.into(), marked, ..problem.clone() })
        };
        let say = |text: &str, marks: &str| (text.to_string(), marks.to_string());
        assert_eq!(of("    let x = y;", (12, 13)), say("let x = y;", "        ^"));
        assert_eq!(of("\t\tx", (2, 3)), say("x", "^"));
        assert_eq!(of("    x", (0, 90)), say("x", "^"));
        assert_eq!(of("x", (1, 1)), say("x", " ^"), "what is missing at the end");
        assert_eq!(of("", (0, 0)), say("", ""));
    }
}
