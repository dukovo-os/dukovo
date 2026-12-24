// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening a place in the code in the person's own editor.
//!
//! `VISUAL` names it, then `EDITOR`, as for every program that opens one.
//! The windows of `dukovo` have no terminal, so an editor that needs one is
//! passed over, and one that is installed and has windows is taken in its
//! place.

use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use dukui::prelude::*;

/// A place in the code.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub struct Spot {
    /// The whole path of the file.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// The character in it, from 1.
    pub column: u32,
}

impl Spot {
    /// The character `column` of the line `line` of `file`.
    #[must_use]
    pub fn new(file: &Path, line: u32, column: u32) -> Spot {
        Spot { file: file.display().to_string(), line, column }
    }
}

/// Why no editor opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// None is named, and none that is known here is installed.
    NoEditor,
    /// The one of this name runs in a terminal, and none with windows is
    /// installed.
    NeedsTerminal(String),
    /// This program could not be started, and why.
    NotStarted {
        /// Its file.
        program: String,
        /// What the system says.
        reason: String,
    },
}

/// How an editor is told the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// `-g FILE:LINE:COLUMN`
    Goto,
    /// `FILE:LINE:COLUMN`
    Colons,
    /// `+LINE:COLUMN FILE`
    PlusBoth,
    /// `+LINE FILE`
    Plus,
    /// `--line LINE --column COLUMN FILE`
    Long,
    /// `-l LINE FILE`
    Line,
    /// `-nLINE -cCOLUMN FILE`
    Joined,
}

/// The editors that have windows of their own, by the names of their
/// programs, and how each is told the place. Those that a person of this
/// kind of app is likeliest to have are first.
const EDITORS: [(&str, Way); 28] = [
    ("code", Way::Goto),
    ("zed", Way::Colons),
    ("rustrover", Way::Long),
    ("codium", Way::Goto),
    ("vscodium", Way::Goto),
    ("code-insiders", Way::Goto),
    ("cursor", Way::Goto),
    ("windsurf", Way::Goto),
    ("zeditor", Way::Colons),
    ("subl", Way::Colons),
    ("sublime_text", Way::Colons),
    ("lapce", Way::Colons),
    ("idea", Way::Long),
    ("clion", Way::Long),
    ("kate", Way::Long),
    ("kwrite", Way::Long),
    ("gnome-text-editor", Way::Plus),
    ("gedit", Way::Plus),
    ("xed", Way::Plus),
    ("pluma", Way::Plus),
    ("geany", Way::Plus),
    ("gvim", Way::Plus),
    ("mvim", Way::Plus),
    ("bbedit", Way::Plus),
    ("mate", Way::Line),
    ("notepad++", Way::Joined),
    ("emacsclient", Way::PlusBoth),
    ("emacs", Way::PlusBoth),
];

/// The editors that run in a terminal.
const IN_A_TERMINAL: [&str; 15] = [
    "vi", "vim", "nvim", "nano", "pico", "micro", "hx", "helix", "kak", "joe", "jed", "mg", "ne",
    "ed", "mcedit",
];

/// Where macOS has the programs of editors whose folder is not in `PATH`.
const IN_APPLICATIONS: [(&str, &str); 3] = [
    ("code", "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"),
    ("zed", "/Applications/Zed.app/Contents/MacOS/cli"),
    ("subl", "/Applications/Sublime Text.app/Contents/SharedSupport/bin/subl"),
];

/// A program and what it is given.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Start {
    program: PathBuf,
    given: Vec<OsString>,
}

/// Opens `spot` in the person's editor.
///
/// # Errors
///
/// When there is none that can be opened.
pub fn open(spot: &Spot) -> Result<(), Trouble> {
    let start = start(spot, |name| env::var_os(name), installed)?;
    let program = start.program.display().to_string();
    run(start).map_err(|error| Trouble::NotStarted { program, reason: error.to_string() })
}

/// What opens `spot`, where `variable` gives the variables of the
/// environment, and `finds` the file of a program by its name.
fn start(
    spot: &Spot,
    variable: impl Fn(&str) -> Option<OsString>,
    finds: impl Fn(&str) -> Option<PathBuf>,
) -> Result<Start, Trouble> {
    let mut needs_a_terminal = None;
    for name in ["VISUAL", "EDITOR"] {
        let Some(command) = variable(name).and_then(|command| command.into_string().ok()) else {
            continue;
        };
        let Some((program, more)) = words(&command) else { continue };
        let known = stem(&program);
        // Emacs has windows unless it is told otherwise.
        let told = more.iter().any(|word| word == "-nw" || word == "-t" || word == "--tty");
        if IN_A_TERMINAL.contains(&known.as_str()) || told {
            needs_a_terminal.get_or_insert(program);
            continue;
        }
        let way = way(&known);
        let mut given: Vec<OsString> = more.into_iter().map(OsString::from).collect();
        given.extend(way.map_or_else(|| vec![spot.file.clone().into()], |way| way.words(spot)));
        let program = finds(&program).unwrap_or_else(|| program.into());
        return Ok(Start { program, given });
    }
    let first = EDITORS.iter().find_map(|(name, way)| Some((finds(name)?, *way)));
    match (first, needs_a_terminal) {
        (Some((program, way)), _) => Ok(Start { program, given: way.words(spot) }),
        (None, Some(program)) => Err(Trouble::NeedsTerminal(program)),
        (None, None) => Err(Trouble::NoEditor),
    }
}

impl Way {
    fn words(self, spot: &Spot) -> Vec<OsString> {
        let Spot { file, line, column } = spot;
        let words = match self {
            Way::Goto => vec!["-g".to_owned(), format!("{file}:{line}:{column}")],
            Way::Colons => vec![format!("{file}:{line}:{column}")],
            Way::PlusBoth => vec![format!("+{line}:{column}"), file.clone()],
            Way::Plus => vec![format!("+{line}"), file.clone()],
            Way::Long => vec![
                "--line".to_owned(),
                line.to_string(),
                "--column".to_owned(),
                column.to_string(),
                file.clone(),
            ],
            Way::Line => vec!["-l".to_owned(), line.to_string(), file.clone()],
            Way::Joined => vec![format!("-n{line}"), format!("-c{column}"), file.clone()],
        };
        words.into_iter().map(OsString::from).collect()
    }
}

/// How the editor of this name is told a place, if that is known.
fn way(name: &str) -> Option<Way> {
    EDITORS.iter().find(|(known, _)| *known == name).map(|(_, way)| *way)
}

/// The name of the program at `path`, as the lists here have it.
fn stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    match name.rsplit_once('.') {
        Some((stem, "exe" | "cmd" | "bat")) => stem.to_owned(),
        _ => name,
    }
}

/// The program of `command` and what it is given with it. A path with
/// spaces is in quotes, or is the whole of it.
fn words(command: &str) -> Option<(String, Vec<String>)> {
    let command = command.trim();
    if Path::new(command).is_file() {
        return Some((command.to_owned(), Vec::new()));
    }
    let mut words: Vec<String> = Vec::new();
    let (mut word, mut quote) = (String::new(), None);
    for letter in command.chars() {
        match quote {
            Some(end) if letter == end => quote = None,
            None if letter == '"' || letter == '\'' => quote = Some(letter),
            None if letter.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(letter),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    (!words.is_empty()).then(|| (words.remove(0), words))
}

/// The file of the program `name`: in a folder of `PATH`, or where macOS has
/// it.
fn installed(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat", ""] } else { &[""] };
    let path = env::var_os("PATH").unwrap_or_default();
    let found = env::split_paths(&path)
        .flat_map(|folder| endings.iter().map(move |end| folder.join(format!("{name}{end}"))))
        .find(|file| file.is_file());
    found.or_else(|| {
        let known = IN_APPLICATIONS.iter().find(|(known, _)| *known == name);
        let file = known.map(|(_, file)| PathBuf::from(file)).filter(|_| cfg!(target_os = "macos"));
        file.filter(|file| file.is_file())
    })
}

/// Starts it, and does not wait for it.
fn run(start: Start) -> io::Result<()> {
    let mut command = Command::new(&start.program);
    command.args(start.given).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It goes on when the window, and `dukovo` with it, is ended.
    app_watch::in_a_group(&mut command);
    let mut child = command.spawn()?;
    // A child that ended stays until somebody asked for it.
    thread::Builder::new().name("editor".into()).spawn(move || child.wait())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot() -> Spot {
        Spot { file: "/home/dana/My notes/src/editor.rs".into(), line: 52, column: 9 }
    }

    /// What is started for somebody with these variables and programs.
    fn started(variables: &[(&str, &str)], programs: &[&str]) -> Result<String, Trouble> {
        let variable = |name: &str| {
            let found = variables.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| OsString::from(value))
        };
        let finds = |name: &str| programs.contains(&name).then(|| Path::new("/usr/bin").join(name));
        let Start { program, given } = start(&spot(), variable, finds)?;
        let given: Vec<&str> = given.iter().filter_map(|word| word.to_str()).collect();
        Ok(format!("{} {}", program.display(), given.join("|")))
    }

    #[test]
    fn visual_goes_before_editor_and_before_what_is_installed() {
        let both = [("VISUAL", "kate"), ("EDITOR", "gedit")];
        assert_eq!(
            started(&both, &["code"]).unwrap(),
            "kate --line|52|--column|9|/home/dana/My notes/src/editor.rs"
        );
        let started = started(&both[1..], &["code"]).unwrap();
        assert_eq!(started, "gedit +52|/home/dana/My notes/src/editor.rs");
    }

    #[test]
    fn what_the_variable_gives_the_editor_stays() {
        let given = started(&[("VISUAL", "code --reuse-window")], &["code"]).unwrap();
        assert_eq!(given, "/usr/bin/code --reuse-window|-g|/home/dana/My notes/src/editor.rs:52:9");
        let quoted = r#""C:\Program Files\Notepad++\notepad++.exe" -multiInst"#;
        let given = started(&[("VISUAL", quoted)], &[]).unwrap();
        assert!(
            given.ends_with("notepad++.exe -multiInst|-n52|-c9|/home/dana/My notes/src/editor.rs")
        );
    }

    #[test]
    fn an_editor_of_a_name_not_known_is_given_the_file_alone() {
        let given = started(&[("EDITOR", "/opt/mine/edit")], &[]).unwrap();
        assert_eq!(given, "/opt/mine/edit /home/dana/My notes/src/editor.rs");
    }

    #[test]
    fn an_editor_that_needs_a_terminal_is_passed_over() {
        let nvim = [("VISUAL", "/usr/bin/nvim")];
        let given = started(&nvim, &["zed"]).unwrap();
        assert_eq!(given, "/usr/bin/zed /home/dana/My notes/src/editor.rs:52:9");
        let none = started(&nvim, &[]).unwrap_err();
        assert_eq!(none, Trouble::NeedsTerminal("/usr/bin/nvim".into()));
        let none = started(&[("EDITOR", "emacsclient -t")], &[]).unwrap_err();
        assert_eq!(none, Trouble::NeedsTerminal("emacsclient".into()));
    }

    #[test]
    fn without_any_editor_that_is_what_is_wrong() {
        assert_eq!(started(&[("VISUAL", "  ")], &[]).unwrap_err(), Trouble::NoEditor);
    }
}
