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

use std::cell::RefCell;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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

/// Whether this is a step of a CI job, which agrees to what is asked: who
/// wrote the job did, and nobody is there.
#[must_use]
pub fn in_a_job() -> bool {
    is_set("CI") && !std::io::stdin().is_terminal()
}

/// Whether the environment has a value for `name`.
fn is_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// Says and asks.
#[derive(Clone, Copy, Debug)]
pub struct Say {
    form: Form,
    /// Whether standard output shows color.
    color: bool,
    /// Whether standard error does, which is where errors go.
    error_color: bool,
    /// What a question is answered with when nobody can: yes, when it was
    /// said beforehand.
    agreed: bool,
}

impl Say {
    /// Says in `form`, in color on a terminal that has it unless `NO_COLOR`
    /// is set, and asks nothing when all was agreed to beforehand.
    #[must_use]
    pub fn new(form: Form, agreed: bool) -> Say {
        let colored = |terminal: bool| terminal && !is_set("NO_COLOR") && terminal_has_color();
        Say {
            form,
            color: form == Form::Lines && colored(std::io::stdout().is_terminal()),
            error_color: form != Form::Json && colored(std::io::stderr().is_terminal()),
            agreed,
        }
    }

    /// Says in `form` without color, whatever the test's output is, and
    /// agrees to what is asked.
    #[cfg(test)]
    #[must_use]
    pub fn uncolored(form: Form) -> Say {
        Say { form, color: false, error_color: false, agreed: true }
    }

    /// Says in lines with color, whatever the test's output is.
    #[cfg(test)]
    #[must_use]
    pub fn colored() -> Say {
        Say { color: true, ..Say::uncolored(Form::Lines) }
    }

    /// Whether what would be asked is agreed to beforehand.
    #[must_use]
    pub fn is_agreed(self) -> bool {
        self.agreed
    }

    /// The columns a line may take: the terminal's, or 80 where the lines
    /// go to a file or a program.
    #[must_use]
    pub fn columns(self) -> usize {
        if self.form == Form::Lines && std::io::stdout().is_terminal() {
            terminal_columns()
        } else {
            USUAL_COLUMNS
        }
    }

    /// Whether a program reads the news.
    #[must_use]
    pub fn is_json(self) -> bool {
        self.form == Form::Json
    }

    /// Whether a tone is seen. Where none is, marks say what it would.
    #[must_use]
    pub fn has_color(self) -> bool {
        self.color
    }

    /// `text` in `tone`, where there is color.
    #[must_use]
    pub fn tone(self, tone: Tone, text: &str) -> String {
        if self.color { in_tone(tone, text) } else { text.to_string() }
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
    pub fn progress(self, text: &str) {
        let mut error = std::io::stderr().lock();
        if self.form == Form::Lines && error.is_terminal() {
            // A line wider than the terminal would go on below, where the
            // next call does not write over it.
            let text = printable(text, terminal_columns().saturating_sub(1));
            // Nobody reads it when standard error is gone.
            let _ = write!(error, "\r{text}\x1b[K");
            let _ = error.flush();
        }
    }

    /// Lines for a person that say what is wrong: among the news, or, where
    /// only errors are written, on standard error.
    pub fn trouble(self, text: &str) {
        match self.form {
            Form::Lines => Say::write(text),
            // Nobody reads it when standard error is closed.
            Form::Quiet => drop(writeln!(std::io::stderr().lock(), "{text}")),
            Form::Json => {}
        }
    }

    /// Why the command failed, and what to do about it. Much of it may be a
    /// file's or another program's words, so it is shown without what would
    /// steer the terminal.
    pub fn error(self, error: &Error) {
        if self.form == Form::Json {
            let value = serde_json::json!({
                "kind": "error", "text": error.message, "hint": error.hint,
            });
            Say::write(&value.to_string());
            return;
        }
        let word = if self.error_color { in_tone(Tone::Bad, "error") } else { "error".to_string() };
        // Nobody reads it when standard error is closed.
        let _ = writeln!(std::io::stderr().lock(), "{word}: {}", error_text(error));
    }

    /// Whether the person agrees to `question`, which Return does.
    ///
    /// # Errors
    ///
    /// If nobody is there to answer, and nothing was agreed beforehand.
    pub fn agree(self, question: &str) -> Result<bool, Error> {
        self.yes_or_no(question, true)
    }

    /// Whether the person agrees to `question`, which takes a word: Return
    /// alone does not, since what follows cannot be taken back.
    ///
    /// # Errors
    ///
    /// As for [`Self::agree`].
    pub fn confirm(self, question: &str) -> Result<bool, Error> {
        self.yes_or_no(question, false)
    }

    /// Whether the person agrees to `question`, which neither Return nor
    /// `--yes` does, since it asks for what only a person can know. None
    /// where nobody is there to answer.
    #[must_use]
    pub fn insist(self, question: &str) -> Option<bool> {
        Say { agreed: false, ..self }.yes_or_no(question, false).ok()
    }

    /// The answer to `question`, which Return alone answers with `usual`.
    fn yes_or_no(self, question: &str, usual: bool) -> Result<bool, Error> {
        if self.agreed {
            return Ok(true);
        }
        let input = std::io::stdin();
        if self.form != Form::Lines || !input.is_terminal() {
            return Err(Error::new(format!("a question was not answered: {question}"))
                .hint("Nobody is there to ask. `--yes` agrees to what is asked."));
        }
        let mut output = std::io::stdout().lock();
        loop {
            let _ = write!(output, "{question} [{}] ", if usual { "Y/n" } else { "y/N" });
            let _ = output.flush();
            let mut line = String::new();
            let read = input.lock().read_line(&mut line);
            match (read, line.trim().to_lowercase().as_str()) {
                // The terminal is gone.
                (Ok(0) | Err(_), _) | (_, "n" | "no") => return Ok(false),
                (_, "") => return Ok(usual),
                (_, "y" | "yes") => return Ok(true),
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
        let kept = HELD.with_borrow(|held| held.as_ref().is_some_and(|held| held.keep(line)));
        if !kept {
            let _ = writeln!(std::io::stdout().lock(), "{line}");
        }
    }
}

/// `text` in `tone`, for a terminal.
fn in_tone(tone: Tone, text: &str) -> String {
    format!("\x1b[{}m{text}\x1b[0m", tone.code())
}

/// Whether the terminal reads the codes of color. Windows' own console does
/// once it is told to, which asking does.
fn terminal_has_color() -> bool {
    #[cfg(windows)]
    let has = crossterm::ansi_support::supports_ansi();
    #[cfg(not(windows))]
    let has = std::env::var_os("TERM").is_some_and(|term| term != "dumb");
    has
}

/// The columns of a terminal that does not say.
const USUAL_COLUMNS: usize = 80;

fn terminal_columns() -> usize {
    match crossterm::terminal::size() {
        Ok((columns, _)) if columns > 0 => usize::from(columns),
        _ => USUAL_COLUMNS,
    }
}

/// The message of `error`, and what to do about it in lines of their own
/// below it.
fn error_text(error: &Error) -> String {
    let mut lines = error.message.lines().map(|line| printable(line, usize::MAX));
    let mut text = lines.next().unwrap_or_default();
    for line in lines {
        text.push_str(&format!("\n{line}"));
    }
    for line in error.hint.iter().flat_map(|hint| hint.lines()) {
        text.push_str(&format!("\n  {}", printable(line, usize::MAX)));
    }
    text
}

/// Says a line of another program's on standard error, where that would have
/// said it itself.
pub fn pass_on(line: &str) {
    // Nobody reads it when standard error is closed.
    let _ = writeln!(std::io::stderr().lock(), "{}", printable(line, usize::MAX));
}

thread_local! {
    /// Where this thread's news is kept while [`Held::during`] runs.
    static HELD: RefCell<Option<Arc<Held>>> = const { RefCell::new(None) };
}

/// The news of one step that runs beside another, kept so that it does not
/// come in the middle of the other's: none once it is let go.
#[derive(Debug)]
pub struct Held(Mutex<Option<Vec<String>>>);

impl Held {
    /// Nothing yet.
    #[must_use]
    pub fn new() -> Arc<Held> {
        Arc::new(Held(Mutex::new(Some(Vec::new()))))
    }

    /// Does `work` and keeps what it says on standard output until
    /// [`Self::release`]. Only what this thread says is kept, and errors and
    /// questions are not.
    pub fn during<T>(self: &Arc<Held>, work: impl FnOnce() -> T) -> T {
        let before = HELD.replace(Some(Arc::clone(self)));
        let done = work();
        HELD.replace(before);
        done
    }

    /// Writes what was kept, and has what comes later written at once. Says
    /// whether there was any.
    pub fn release(&self) -> bool {
        // Held while the lines are written, so that a later one waits.
        let mut kept = self.lines();
        let lines = kept.take().unwrap_or_default();
        lines.iter().for_each(|line| Say::write(line));
        !lines.is_empty()
    }

    /// Keeps `line`, unless what is said is no longer kept.
    fn keep(&self, line: &str) -> bool {
        self.lines().as_mut().map(|lines| lines.push(line.to_string())).is_some()
    }

    fn lines(&self) -> MutexGuard<'_, Option<Vec<String>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Does `work` and gives what it said on standard output with what it gave.
#[cfg(test)]
pub fn hold<T>(work: impl FnOnce() -> T) -> (T, Vec<String>) {
    let held = Held::new();
    let done = held.during(work);
    let lines = held.lines().take().unwrap_or_default();
    (done, lines)
}

/// `text` from a file or a program as a terminal may show it: no control
/// character, which could move the cursor or recolor what follows, and no
/// more than `most` characters.
#[must_use]
pub fn printable(text: &str, most: usize) -> String {
    text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).take(most).collect()
}

/// `line` as a terminal may show it, with its tabs: the control characters
/// become spaces, as in [`printable`].
#[must_use]
pub fn printable_code(line: &str) -> String {
    line.chars().map(|c| if c.is_control() && c != '\t' { ' ' } else { c }).collect()
}

/// `bytes` as a person reads a size, in the units disks and downloads are
/// sold in: `999 B`, `52 kB`, `3.1 MB`, `450 MB`, `2.4 GB`.
#[must_use]
pub fn size_in_words(bytes: u64) -> String {
    const UNITS: [(u64, &str); 4] =
        [(1000, "kB"), (1_000_000, "MB"), (1_000_000_000, "GB"), (1_000_000_000_000, "TB")];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    for (unit, name) in UNITS {
        let whole = bytes.saturating_add(unit / 2) / unit;
        // Below ten of a unit the first place after the point says something.
        let tenths = bytes.saturating_add(unit / 20) / (unit / 10);
        if unit > 1000 && tenths < 100 {
            return format!("{}.{} {name}", tenths / 10, tenths % 10);
        }
        if whole < 1000 {
            return format!("{whole} {name}");
        }
    }
    let (unit, name) = UNITS[UNITS.len() - 1];
    format!("{} {name}", bytes / unit)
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
        assert_eq!(printable_code("\ta\x1b[31mb\r"), "\ta [31mb ");
    }

    #[test]
    fn an_error_keeps_its_lines_and_steers_no_terminal() {
        let error = Error::new("a\x1b]0;b\x07 is wrong:\n  1 | x").hint("Type\x1b[2J:\ndukovo new");
        assert_eq!(error_text(&error), "a ]0;b  is wrong:\n  1 | x\n  Type [2J:\n  dukovo new");
        assert_eq!(error_text(&Error::new("")), "");
    }

    #[test]
    fn a_line_is_as_wide_as_a_terminal_or_80_columns() {
        assert_eq!(Say::new(Form::Json, false).columns(), 80);
        assert_eq!(Say::new(Form::Quiet, false).columns(), 80);
    }

    #[test]
    fn a_size_is_said_in_the_units_of_disks() {
        for (bytes, said) in [
            (0, "0 B"),
            (999, "999 B"),
            (1500, "2 kB"),
            (52_000, "52 kB"),
            (999_600, "1.0 MB"),
            (3_149_000, "3.1 MB"),
            (3_150_000, "3.2 MB"),
            (96_000_000, "96 MB"),
            (450_000_000, "450 MB"),
            (2_400_000_000, "2.4 GB"),
            (25_000_000_000, "25 GB"),
            (3_000_000_000_000, "3.0 TB"),
        ] {
            assert_eq!(size_in_words(bytes), said, "{bytes}");
        }
    }

    #[test]
    fn what_is_said_while_held_is_kept_for_later() {
        let say = Say::new(Form::Lines, false);
        let (given, held) = hold(|| {
            say.lines("one");
            say.done("done", "two");
            5
        });
        assert_eq!(given, 5);
        assert_eq!(held, ["one", "done     two"]);
    }

    #[test]
    fn what_is_said_after_the_release_is_said_at_once() {
        let say = Say::new(Form::Lines, false);
        let step = Held::new();
        step.during(|| say.lines("one"));
        let (any, said) = hold(|| step.release());
        assert!(any);
        assert_eq!(said, ["one"]);
        assert!(!step.keep("two"), "it is written");
        assert!(!step.release());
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
