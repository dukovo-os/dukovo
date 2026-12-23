// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `dukovo` says and asks.
//!
//! News is a line with its state first, a word in color where the terminal
//! has color: `built    notes 0.1.0 in 14.2 s`. With `--json` the same news
//! is an object on standard output, one a line, with the state as `kind`
//! and what it is about as fields of their own, so that an editor or an
//! action reads no prose. `--quiet` leaves errors alone. Errors go to
//! standard error, each with what to do on the line below it.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use app_build::Error;
use serde_json::{Map, Value};

/// The width of the column the state of a line stands in.
const STATE_WIDTH: usize = 9;

/// How a word is shown where there is color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// It went well: green.
    Good,
    /// Look here: amber.
    Notice,
    /// It went wrong: red.
    Bad,
    /// A place in the code or on the disk: blue.
    Place,
    /// A heading: bold.
    Strong,
    /// By the way: gray.
    Faint,
}

impl Tone {
    /// The terminal's code, from the sixteen colors its owner chose.
    const fn code(self) -> &'static str {
        match self {
            Tone::Good => "32",
            Tone::Notice => "33",
            Tone::Bad => "31",
            Tone::Place => "34",
            Tone::Strong => "1",
            Tone::Faint => "90",
        }
    }
}

/// How much is said, and in what form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Lines for a person.
    Lines,
    /// Objects of JSON for a program.
    Json,
    /// Errors only.
    Quiet,
}

/// Says and asks.
#[derive(Clone, Copy, Debug)]
pub struct Say {
    form: Form,
    color: bool,
    /// What a question is answered with when nobody can: yes, when it was
    /// said beforehand.
    agreed: bool,
}

impl Say {
    /// As the options and the environment have it: color on a terminal
    /// unless `NO_COLOR` is set, and no questions with `--yes` or in a CI
    /// job.
    #[must_use]
    pub fn new(form: Form, yes: bool) -> Say {
        let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        let color = form == Form::Lines && std::io::stdout().is_terminal() && !set("NO_COLOR");
        Say { form, color, agreed: yes || (set("CI") && !std::io::stdin().is_terminal()) }
    }

    /// Whether a program reads the news.
    #[must_use]
    pub fn is_json(self) -> bool {
        self.form == Form::Json
    }

    /// `text` in `tone`, where there is color.
    #[must_use]
    pub fn tone(self, tone: Tone, text: &str) -> String {
        if self.color { format!("\x1b[{}m{text}\x1b[0m", tone.code()) } else { text.to_string() }
    }

    /// News: `state` in `tone`, then `text`. A program reads `fields`
    /// beside the two.
    pub fn news(self, tone: Tone, state: &str, text: &str, fields: &[(&str, Value)]) {
        match self.form {
            Form::Lines => {
                let space = " ".repeat(STATE_WIDTH.saturating_sub(state.chars().count()).max(1));
                Say::write(&format!("{}{space}{text}", self.tone(tone, state)));
            }
            Form::Json => {
                let mut object = Map::new();
                object.insert("kind".into(), state.into());
                object.insert("text".into(), text.into());
                object.extend(fields.iter().map(|(name, value)| ((*name).into(), value.clone())));
                Say::write(&Value::Object(object).to_string());
            }
            Form::Quiet => {}
        }
    }

    /// Something that is done, or goes well.
    pub fn done(self, state: &str, text: &str) {
        self.news(Tone::Good, state, text, &[]);
    }

    /// Lines for a person alone, which a program has no use for: a list, a
    /// heading, what to type next.
    pub fn lines(self, text: &str) {
        if self.form == Form::Lines {
            Say::write(text);
        }
    }

    /// An object for a program alone, where a person is shown a table.
    pub fn object(self, value: &Value) {
        if self.form == Form::Json {
            Say::write(&value.to_string());
        }
    }

    /// Shows how far a long step is, on one line of the terminal that each
    /// call writes over, and takes the line away when `text` is empty. A
    /// program and a file get none of it.
    pub fn progress(&self, text: &str) {
        let mut error = std::io::stderr().lock();
        if self.form == Form::Lines && error.is_terminal() {
            // Nobody reads it when standard error is gone.
            let _ = write!(error, "\r{text}\x1b[K");
            let _ = error.flush();
        }
    }

    /// Why the command failed, and what to do about it.
    pub fn error(self, error: &Error) {
        if self.form == Form::Json {
            let value = serde_json::json!({
                "kind": "error", "text": error.message, "hint": error.hint,
            });
            Say::write(&value.to_string());
            return;
        }
        let mut text = format!("{}: {}", self.tone(Tone::Bad, "error"), error.message);
        for line in error.hint.iter().flat_map(|hint| hint.lines()) {
            text.push_str("\n  ");
            text.push_str(line);
        }
        // Nobody reads it when standard error is closed.
        let _ = writeln!(std::io::stderr().lock(), "{text}");
    }

    /// Whether the person agrees to `question`, which Return does.
    ///
    /// # Errors
    ///
    /// If nobody is there to answer, and nothing was agreed beforehand.
    pub fn agree(self, question: &str) -> Result<bool, Error> {
        if self.agreed {
            return Ok(true);
        }
        let input = std::io::stdin();
        if self.form != Form::Lines || !input.is_terminal() {
            return Err(Error::new(format!("`{question}` was not answered"))
                .hint("Nobody is there to ask. `--yes` agrees to what is asked."));
        }
        let mut output = std::io::stdout().lock();
        loop {
            let _ = write!(output, "{question} [Y/n] ");
            let _ = output.flush();
            let mut line = String::new();
            let read = input.lock().read_line(&mut line);
            match (read, line.trim().to_lowercase().as_str()) {
                // The terminal is gone.
                (Ok(0) | Err(_), _) | (_, "n" | "no") => return Ok(false),
                (_, "" | "y" | "yes") => return Ok(true),
                _ => {}
            }
        }
    }

    /// The line a person types to answer `question`, or none where nobody
    /// is there to type it: no terminal, or output that a program reads.
    /// Agreeing beforehand answers no such question.
    #[must_use]
    pub fn ask(self, question: &str) -> Option<String> {
        let input = std::io::stdin();
        if self.form != Form::Lines || !input.is_terminal() {
            return None;
        }
        let mut output = std::io::stdout().lock();
        let _ = write!(output, "{question}\n> ");
        let _ = output.flush();
        let mut line = String::new();
        match input.lock().read_line(&mut line) {
            // The terminal is gone.
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim().to_string()),
        }
    }

    /// Writes a line. A reader that went away, as `head` does, wants no
    /// more of them.
    fn write(line: &str) {
        let _ = writeln!(std::io::stdout().lock(), "{line}");
    }
}

/// `text` from a file or a program as a terminal may show it: no control
/// character, which could move the cursor or recolor what follows, and no
/// more than `most` characters.
#[must_use]
pub fn printable(text: &str, most: usize) -> String {
    text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).take(most).collect()
}

/// `path` as a person writes it: from `~` when it is below `home`.
#[must_use]
pub fn shown_path(path: &Path, home: Option<&Path>) -> String {
    let below = home.and_then(|home| path.strip_prefix(home).ok());
    let shown = match below {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    };
    printable(&shown, PATH_SHOWN_MOST)
}

/// Longer than any path a person reads to the end.
const PATH_SHOWN_MOST: usize = 1024;

/// `text` in lines of at most `width` characters, broken at spaces and at
/// its own line ends. A word wider than a line stands alone.
#[must_use]
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let wide = line.chars().count() + 1 + word.chars().count();
            if !line.is_empty() && wide > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_outside_holds_no_control_character_and_is_cut() {
        assert_eq!(printable("a\x1b[31mb\nc", 100), "a [31mb c");
        assert_eq!(printable("abcdef", 3), "abc");
    }

    #[test]
    fn a_path_below_the_home_folder_is_shown_from_the_tilde() {
        let home = Path::new("/home/alex");
        assert_eq!(
            shown_path(&home.join("notes"), Some(home)),
            "~/notes".replace('/', std::path::MAIN_SEPARATOR_STR)
        );
        assert_eq!(shown_path(home, Some(home)), "~");
        assert_eq!(shown_path(Path::new("/srv/x"), Some(home)), "/srv/x");
    }

    #[test]
    fn lines_break_at_spaces_and_keep_their_own_ends() {
        assert_eq!(wrap("one two three\nfour", 8), ["one two", "three", "four"]);
        assert_eq!(wrap("abcdefghij k", 4), ["abcdefghij", "k"]);
    }
}
