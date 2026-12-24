// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the compiler or Cargo said of the code, for people to read.

use std::path::{Path, PathBuf};

use app_build::Error;
use serde_json::Value;

use crate::files::Followed;
use crate::inputs::real_path;

/// The most problems of each level of one build. A person mends the first
/// few, and the next build says what is left.
pub(crate) const PROBLEMS_MOST: usize = 50;

/// How much a problem matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The code does not build.
    Error,
    /// It builds, and there is something to look at.
    Warning,
}

/// What the compiler or Cargo said of the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// How much it matters.
    pub level: Level,
    /// The compiler's name for it, such as `E0425` or `unused_variables`.
    pub code: Option<String>,
    /// What is wrong, in a sentence.
    pub message: String,
    /// The whole path of the file it is in, if it is in one.
    pub file: Option<PathBuf>,
    /// The line in the file, from 1; 0 without a file.
    pub line: u32,
    /// The character in the line, from 1; 0 without a file.
    pub column: u32,
    /// The text of the line.
    pub text: String,
    /// Which characters of [`Self::text`] it is about, from 0, the first
    /// that is not after the last.
    pub marked: (u32, u32),
    /// All that was said of it, as a terminal shows it, without color.
    pub rendered: String,
}

impl Problem {
    /// What `message`, a `compiler-message` of Cargo's, says of code in the
    /// workspace `workspace`. None if it is a note, or only counts others.
    pub(crate) fn of(message: &Value, workspace: &Path, followed: &Followed) -> Option<Problem> {
        let message = message.get("message")?;
        let level = match message.get("level")?.as_str()? {
            "warning" => Level::Warning,
            level if level.starts_with("error") => Level::Error,
            _ => return None,
        };
        let text = message.get("message")?.as_str()?;
        let spans = message.get("spans").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        // Every other one that is of no place in the code is worth telling:
        // the linker's, or that there is no `main`.
        let counts = text.starts_with("aborting due to") || text.ends_with("emitted");
        if spans.is_empty() && counts {
            return None;
        }
        let place = place_of(spans, workspace, followed);
        Some(Problem {
            level,
            code: message.pointer("/code/code").and_then(Value::as_str).map(str::to_string),
            message: text.to_string(),
            file: place.as_ref().map(|(file, _)| file.clone()),
            line: place.as_ref().map_or(0, |(_, span)| number(span, "line_start")),
            column: place.as_ref().map_or(0, |(_, span)| number(span, "column_start")),
            text: place
                .as_ref()
                .and_then(|(_, span)| span.pointer("/text/0/text")?.as_str())
                .unwrap_or_default()
                .to_string(),
            marked: place.as_ref().and_then(|(_, span)| marked(span)).unwrap_or_default(),
            rendered: message
                .get("rendered")
                .and_then(Value::as_str)
                .unwrap_or(text)
                .trim_end()
                .to_string(),
        })
    }

    /// What Cargo said when it failed with no word of the compiler's, from
    /// the end of its standard error. It ran in `folder`.
    pub(crate) fn of_cargo(said: &str, folder: &Path) -> Problem {
        let from = said.lines().position(|line| line.starts_with("error"));
        let rendered = said.lines().skip(from.unwrap_or(0)).collect::<Vec<_>>().join("\n");
        let first = rendered.lines().next().unwrap_or_default();
        let message = first.strip_prefix("error: ").unwrap_or(first).trim();
        let message = if message.is_empty() { "Cargo failed" } else { message };
        let mut problem = Problem::whole(message.to_string(), rendered.trim_end().to_string());
        problem.place_from_rendered(folder);
        problem
    }

    /// What Cargo itself warns of, as of a word in `Cargo.toml` that it does
    /// not know, in its standard error. That it counts the compiler's, or
    /// ends for an error, is no warning.
    pub(crate) fn warnings_of_cargo(said: &str) -> Vec<Problem> {
        let counts = |text: &str| text.starts_with('`') && text.contains(" generated ");
        said.lines()
            .filter_map(|line| line.strip_prefix("warning: "))
            .filter(|text| !counts(text) && !text.starts_with("build failed"))
            .map(|text| Problem {
                level: Level::Warning,
                ..Problem::whole(text.to_string(), format!("warning: {text}"))
            })
            .collect()
    }

    /// The files that the problem names: the one it is in, and each
    /// `Cargo.toml` that Cargo says it could not read, which may be of a
    /// crate that the app takes only now.
    pub(crate) fn files(&self) -> impl Iterator<Item = PathBuf> {
        let named = self.rendered.split('`').skip(1).step_by(2).map(Path::new);
        let named = named.filter(|path| path.is_absolute() && path.ends_with("Cargo.toml"));
        self.file.clone().into_iter().chain(named.map(Into::into))
    }

    /// Finds the place that Cargo names of a mistake in a `Cargo.toml`, as
    /// ` --> notes/Cargo.toml:2:8` with the line itself, `2 | name = 5`,
    /// below it.
    fn place_from_rendered(&mut self, folder: &Path) {
        let mut lines = self.rendered.lines().map(str::trim_start);
        let Some(place) = lines.find_map(|line| line.strip_prefix("--> ")) else { return };
        let mut parts = place.rsplitn(3, ':');
        let mut number = || parts.next()?.parse().ok();
        let (Some(column), Some(line)) = (number(), number()) else { return };
        let Some(file) = parts.next() else { return };
        let before = format!("{line} | ");
        let text = lines.find_map(|text| text.strip_prefix(&before)).unwrap_or_default();
        self.text = text.to_string();
        self.file = Some(real_path(folder, Path::new(file)));
        (self.line, self.column) = (line, column);
        self.marked = (column.saturating_sub(1), column);
    }

    /// The problem that `why` is, which may hold what Cargo said when
    /// `app-build` ran it, in this process's folder.
    pub(crate) fn of_error(why: &Error) -> Problem {
        if why.message.lines().any(|line| line.starts_with("error: ")) {
            let folder = std::env::current_dir().unwrap_or_default();
            return Problem::of_cargo(&why.message, &folder);
        }
        let hint = why.hint.as_ref().map_or_else(String::new, |hint| format!("\n{hint}"));
        Problem::whole(why.message.clone(), format!("error: {}{hint}", why.message))
    }

    /// An error of no place in the code.
    fn whole(message: String, rendered: String) -> Problem {
        Problem {
            level: Level::Error,
            code: None,
            message,
            file: None,
            line: 0,
            column: 0,
            text: String::new(),
            marked: (0, 0),
            rendered,
        }
    }

    /// Whether both say the same of the same place: a file that is in two
    /// programs is compiled for each.
    pub(crate) fn is(&self, other: &Problem) -> bool {
        let of = |problem: &Problem| (problem.level, problem.line, problem.column);
        of(self) == of(other) && self.message == other.message && self.file == other.file
    }
}

/// The span that says where the problem is, with its file: the first that is
/// in the developer's own files, for one in a macro of another crate where
/// it is used.
fn place_of<'a>(
    spans: &'a [Value],
    workspace: &Path,
    followed: &Followed,
) -> Option<(PathBuf, &'a Value)> {
    let file =
        |span: &Value| Some(real_path(workspace, Path::new(span.get("file_name")?.as_str()?)));
    let primary = || spans.iter().filter(|span| span["is_primary"] == true);
    let used_at = |span: &'a Value| span.pointer("/expansion/span").filter(|used| used.is_object());
    primary()
        .flat_map(|span| std::iter::successors(Some(span), move |span| used_at(span)))
        .find(|span| file(span).is_some_and(|file| followed.holds(&file)))
        .or_else(|| primary().next())
        .and_then(|span| Some((file(span)?, span)))
}

/// The characters of its first line that `span` is about.
fn marked(span: &Value) -> Option<(u32, u32)> {
    let text = span.pointer("/text/0")?;
    let from = number(text, "highlight_start").checked_sub(1)?;
    Some((from, number(text, "highlight_end").saturating_sub(1).max(from)))
}

fn number(value: &Value, name: &str) -> u32 {
    value.get(name).and_then(Value::as_u64).and_then(|n| n.try_into().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn span(file: &str, line: u32, expansion: &Value) -> Value {
        json!({
            "file_name": file, "is_primary": true, "line_start": line, "column_start": 9,
            "text": [{ "text": "    let x = y;", "highlight_start": 13, "highlight_end": 14 }],
            "expansion": expansion,
        })
    }

    fn message(level: &str, text: &str, spans: &[Value]) -> Value {
        json!({ "message": {
            "level": level, "message": text, "code": { "code": "E0425" }, "spans": spans,
            "rendered": format!("{level}: {text}\n\n"),
        }})
    }

    fn of(message: &Value) -> Option<Problem> {
        let folder = std::env::temp_dir().join("app");
        let followed = Followed { folders: vec![folder.clone()], ..Followed::default() };
        Problem::of(message, &folder, &followed)
    }

    #[test]
    fn a_problem_has_its_place_its_line_and_what_is_marked_in_it() {
        let problem = of(&message("error", "no y", &[span("src/a.rs", 7, &json!(null))])).unwrap();
        assert_eq!(problem.level, Level::Error);
        assert_eq!(problem.code.as_deref(), Some("E0425"));
        assert_eq!(
            problem.file.unwrap(),
            std::env::temp_dir().join("app").join("src").join("a.rs")
        );
        assert_eq!((problem.line, problem.column, problem.marked), (7, 9, (12, 13)));
        assert_eq!(&problem.text[12..13], "y");
        assert_eq!(problem.rendered, "error: no y");
    }

    #[test]
    fn a_problem_in_another_crates_macro_is_where_the_macro_is_used() {
        let used = json!({ "span": span("src/a.rs", 3, &json!(null)) });
        let inner = json!({ "span": span("/registry/other/src/lib.rs", 80, &used) });
        let deep = message("error", "no y", &[span("/registry/other/src/lib.rs", 90, &inner)]);
        assert_eq!(of(&deep).unwrap().line, 3);
        let foreign =
            message("error", "no y", &[span("/registry/other/src/lib.rs", 90, &json!(null))]);
        assert_eq!(of(&foreign).unwrap().line, 90, "there is no better place");
    }

    #[test]
    fn notes_and_counts_are_no_problems_and_a_linkers_word_is_one() {
        for (level, text) in [
            ("note", "of a kind"),
            ("failure-note", "For more information about this error, try `rustc --explain`"),
            ("error", "aborting due to 2 previous errors"),
            ("warning", "1 warning emitted"),
        ] {
            assert_eq!(of(&message(level, text, &[])), None, "{text}");
        }
        let linker = of(&message("error", "linking with `cc` failed: exit status: 1", &[]));
        assert_eq!(linker.unwrap().file, None);
        assert!(of(&json!({ "reason": "build-finished" })).is_none());
    }

    #[test]
    fn what_cargo_fails_with_is_told_from_its_first_error_on() {
        let said = "    Updating crates.io index\nerror: failed to parse manifest at `/n/Cargo.toml`\n\
                    \nCaused by:\n  no targets specified\n";
        let folder = std::env::temp_dir().join("app");
        let problem = Problem::of_cargo(said, &folder);
        assert_eq!(problem.message, "failed to parse manifest at `/n/Cargo.toml`");
        assert!(problem.rendered.starts_with("error: ") && problem.rendered.ends_with("specified"));
        assert_eq!(problem.file, None);
        assert_eq!(Problem::of_cargo("", &folder).message, "Cargo failed");
    }

    #[test]
    fn a_mistake_in_a_cargo_toml_has_its_place() {
        let folder = std::env::temp_dir().join("app");
        let said = "error: invalid type: integer `5`, expected a string\n --> store/Cargo.toml:2:8\n  \
                    |\n2 | name = 5\n  |        ^\n";
        let problem = Problem::of_cargo(said, &folder);
        assert_eq!(problem.file, Some(folder.join("store").join("Cargo.toml")));
        assert_eq!((problem.line, problem.column, problem.marked), (2, 8, (7, 8)));
        assert_eq!(problem.text, "name = 5");
    }

    #[test]
    fn what_cargo_warns_of_itself_is_told_and_what_it_counts_is_not() {
        let said = "warning: unused manifest key: dependecies\n   Compiling notes v0.1.0 (/n)\n\
                    warning: `notes` (bin \"notes\") generated 1 warning\n\
                    warning: build failed, waiting for other jobs to finish...\n";
        let warnings = Problem::warnings_of_cargo(said);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(warnings[0].message, "unused manifest key: dependecies");
        assert_eq!((warnings[0].level, warnings[0].file.as_ref()), (Level::Warning, None));
    }

    #[cfg(unix)]
    #[test]
    fn a_problem_names_the_files_that_may_mend_it() {
        let said = "error: failed to load source for dependency `store`\n\nCaused by:\n  \
                    unable to update /n/store\n\nCaused by:\n  failed to read \
                    `/n/store/Cargo.toml`";
        let files: Vec<_> = Problem::of_cargo(said, Path::new("/n")).files().collect();
        assert_eq!(files, [Path::new("/n/store/Cargo.toml")]);
        let placed =
            Problem { file: Some("/n/src/a.rs".into()), ..Problem::of_cargo("", "/".as_ref()) };
        assert_eq!(placed.files().collect::<Vec<_>>(), [Path::new("/n/src/a.rs")]);
    }

    #[test]
    fn an_error_that_holds_cargos_words_is_told_as_cargos() {
        let said = "`cargo` failed (exit status: 101):\nerror: unclosed table, expected `]`\n \
                    --> Cargo.toml:9:8\n  |\n9 | [broken\n  |        ^";
        let problem = Problem::of_error(&Error::new(said));
        assert_eq!(problem.message, "unclosed table, expected `]`");
        assert_eq!(problem.file, Some(std::env::current_dir().unwrap().join("Cargo.toml")));
        let other = Problem::of_error(&Error::new("no kit").hint("Fetch it."));
        assert_eq!((other.message.as_str(), other.file), ("no kit", None));
        assert_eq!(other.rendered, "error: no kit\nFetch it.");
    }

    #[test]
    fn the_same_word_of_one_place_is_one_problem() {
        let at = |line| of(&message("error", "no y", &[span("src/a.rs", line, &json!(null))]));
        assert!(at(7).unwrap().is(&at(7).unwrap()));
        assert!(!at(7).unwrap().is(&at(8).unwrap()));
    }
}
