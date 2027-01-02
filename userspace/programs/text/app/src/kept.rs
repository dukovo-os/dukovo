// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the editor remembers from one day to the next: how each kind of file
//! is shown, what the person said of a file, and which files were open. It
//! is in `kept.toml` in the app's data folder. What a person chooses in
//! Preferences is in [`prefs`](crate::prefs).

use std::collections::BTreeMap;

use dukui::prelude::*;

use crate::kinds::Kind;
use crate::page::Sides;

/// The most files that something is remembered of. The one remembered
/// longest goes first.
const FILES_MOST: usize = 500;

/// How a kind of file is shown, where the person said so.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Whether the lines have numbers.
    pub numbers: Option<bool>,
    /// Whether long lines wrap.
    pub wrap: Option<bool>,
}

/// What the person said of one file.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// The file.
    pub path: String,
    /// What kind it is.
    pub kind: Option<Kind>,
    /// The schema that it is held to.
    pub schema: Option<FileToken>,
    /// Whether it is never checked.
    pub unchecked: bool,
}

/// What is remembered.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
#[stored(name = "kept")]
pub struct Kept {
    /// How each kind is shown, by the kind's key.
    pub kinds: BTreeMap<String, Shown>,
    /// What showed last of a Markdown text.
    pub sides: Sides,
    /// What was said of files, the latest last.
    pub files: Vec<Said>,
    /// The files that were open last.
    pub open: Vec<FileToken>,
}

/// What changes in what is remembered.
#[derive(Commands)]
#[commands(prefix = "text-kept", model = Kept)]
pub enum KeptCommand {
    /// The lines of files of this kind have numbers, or not.
    #[command(internal)]
    Numbers(Kind, bool),
    /// The lines of files of this kind wrap, or not.
    #[command(internal)]
    Wrap(Kind, bool),
    /// This shows of a Markdown text.
    #[command(internal)]
    Sides(Sides),
    /// This was said of a file.
    #[command(internal)]
    Said(Said),
    /// These files are open.
    #[command(internal)]
    Open(Vec<FileToken>),
}

impl Kept {
    /// Whether the lines of a file of `kind` have numbers. `is_settings` says
    /// that the file is one of the system's settings, whatever its kind.
    #[must_use]
    pub fn numbers(&self, kind: Kind, is_settings: bool) -> bool {
        let numbers = self.of(kind).and_then(|shown| shown.numbers);
        numbers.unwrap_or(is_settings || !kind.is_prose())
    }

    /// Whether the long lines of a file of `kind` wrap.
    #[must_use]
    pub fn wrap(&self, kind: Kind) -> bool {
        self.of(kind).and_then(|shown| shown.wrap).unwrap_or(kind.is_prose())
    }

    fn of(&self, kind: Kind) -> Option<&Shown> {
        self.kinds.get(kind.key())
    }

    /// What was said of `file`.
    #[must_use]
    pub fn said(&self, file: &FileRef) -> Said {
        let path = path_of(file);
        let known = self.files.iter().find(|said| said.path == path);
        known.cloned().unwrap_or_else(|| Said { path, ..Said::default() })
    }
}

/// How a file is named in what is remembered.
fn path_of(file: &FileRef) -> String {
    file.path().to_string_lossy().into_owned()
}

impl Model for Kept {
    type Command = KeptCommand;

    fn run(&mut self, command: KeptCommand, _cx: &mut ModelCx<Kept>) {
        match command {
            KeptCommand::Numbers(kind, numbers) => {
                self.kinds.entry(kind.key().into()).or_default().numbers = Some(numbers);
            }
            KeptCommand::Wrap(kind, wrap) => {
                self.kinds.entry(kind.key().into()).or_default().wrap = Some(wrap);
            }
            KeptCommand::Sides(sides) => self.sides = sides,
            KeptCommand::Said(said) => {
                self.files.retain(|known| known.path != said.path);
                if said != (Said { path: said.path.clone(), ..Said::default() }) {
                    self.files.push(said);
                }
                let over = self.files.len().saturating_sub(FILES_MOST);
                self.files.drain(..over);
            }
            KeptCommand::Open(files) => self.open = files,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{file_ref, run};

    use super::{FILES_MOST, Kept, KeptCommand, Said};
    use crate::kinds::Kind;

    #[test]
    fn numbers_and_wrapping_are_the_kinds_own_until_the_person_says_otherwise() {
        let mut kept = Kept::default();
        assert!(kept.numbers(Kind::Toml, false) && !kept.wrap(Kind::Toml));
        assert!(!kept.numbers(Kind::Text, false) && kept.numbers(Kind::Text, true));
        assert!(!kept.numbers(Kind::Markdown, false) && kept.wrap(Kind::Markdown));
        run(&mut kept, KeptCommand::Numbers(Kind::Markdown, true));
        assert!(kept.numbers(Kind::Markdown, false) && !kept.numbers(Kind::Text, false));
    }

    #[test]
    fn what_was_said_of_a_file_is_kept_for_the_last_five_hundred() {
        let mut kept = Kept::default();
        for number in 0..=FILES_MOST {
            let said = Said { kind: Some(Kind::Ini), ..kept.said(&file_ref(format!("/{number}"))) };
            run(&mut kept, KeptCommand::Said(said));
        }
        assert_eq!(kept.said(&file_ref("/0")).kind, None);
        assert_eq!(kept.said(&file_ref("/500")).kind, Some(Kind::Ini));
        let nothing = Said { kind: None, ..kept.said(&file_ref("/500")) };
        run(&mut kept, KeptCommand::Said(nothing));
        assert_eq!(kept.files.len(), FILES_MOST - 1, "nothing is kept of a file as it was found");
    }
}
