// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app adds to the system beside its launchers, the files it opens
//! and its settings (manifest.json(5), ADR 1291): `file_actions`, `start`,
//! `search`, `notices` and `shortcuts` of `entries`.
//!
//! Each is a fact that stands before the app is installed and goes with it:
//! nothing is added while an app runs. None of them gives a right by itself:
//! a start at sign-in and a key that works everywhere are off until the
//! person says so. Links of an app's own scheme are items of `opens`
//! ([`super::opens`]).

use super::launchers::{ARGUMENTS_MAX, Argument, LauncherId, LauncherName};
use super::opens::Opened;
use super::settings::{ActionName, SettingId};
use super::*;

/// The most lines an app adds to the menu of files.
pub const FILE_ACTIONS_MAX: usize = 4;

/// The most types of files one such line is for.
pub const ACTION_TYPES_MAX: usize = 32;

/// The most names of entries one such line looks for in folders.
pub const FOLDER_ENTRIES_MAX: usize = 4;

/// The most kinds of notices an app names.
pub const NOTICES_MAX: usize = 32;

/// The most keys that work everywhere an app asks for.
pub const SHORTCUTS_MAX: usize = 8;

text!(
    /// Keys pressed together, such as `Ctrl+Alt+N`.
    Keys,
    "Ctrl, Alt, Shift and Super with one key, such as Ctrl+Alt+N",
    @pattern "^((Ctrl|Alt|Super)\\+)(Shift\\+|Ctrl\\+|Alt\\+|Super\\+)*([A-Z0-9]|F([1-9]|1[0-9]|2[0-4])|Space|Print)$",
    check_keys
);

fn check_keys(text: &str) -> Result<(), String> {
    let wrong = || {
        Err("keys that work everywhere are Ctrl, Alt or Super, if wanted Shift, and one of a \
             letter, a digit, F1 to F24, Space or Print, such as Ctrl+Alt+N"
            .into())
    };
    let mut parts: Vec<&str> = text.split('+').take(6).collect();
    let Some(key) = parts.pop() else { return wrong() };
    let one = key.len() == 1 && key.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let function = key.strip_prefix('F').is_some_and(|n| {
        !n.starts_with('0') && n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))
    });
    if !(one || function || key == "Space" || key == "Print") {
        return wrong();
    }
    let mut seen = BTreeSet::new();
    let known = |m: &&str| matches!(*m, "Ctrl" | "Alt" | "Shift" | "Super");
    // Shift alone would take what a person types.
    if !parts.iter().all(|m| known(m) && seen.insert(*m)) || !parts.iter().any(|m| *m != "Shift") {
        return wrong();
    }
    Ok(())
}

/// Whether `name` is one name of an entry of a folder, which a line of the
/// menu of files may look for.
#[must_use]
pub fn is_entry_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name != "."
        && name != ".."
        && name.chars().all(|c| c != '/' && !c.is_control())
}

/// A line in the menu of files of the types it names. Picking it starts a
/// launcher's program with the arguments and then the files.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct FileAction {
    /// Its ID, unique among the app's.
    pub id: SettingId,
    /// What the line says, in English.
    pub name: LauncherName,
    /// The types of files it is for, at most [`ACTION_TYPES_MAX`]; none for
    /// a line for folders alone.
    #[serde(default)]
    pub types: Vec<Opened>,
    /// Names of entries, such as `.git`, at most [`FOLDER_ENTRIES_MAX`].
    /// With any, the line is only where a folder holds one of them, itself
    /// or a folder above it: it is in the menu of such a folder, and of the
    /// files of [`FileAction::types`] that lie in one.
    #[serde(default)]
    pub folders: Vec<String>,
    /// The launcher it starts; the first when left out.
    #[serde(default)]
    pub launcher: Option<LauncherId>,
    /// The arguments before the files' names.
    #[serde(default)]
    pub arguments: Vec<Argument>,
}

/// That the app can start when the person signs in.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AtSignIn {
    /// The launcher it starts; the first when left out.
    #[serde(default)]
    pub launcher: Option<LauncherId>,
    /// The arguments it is started with then.
    #[serde(default)]
    pub arguments: Vec<Argument>,
}

/// That the app answers in the search, asked for by a word.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Search {
    /// The word the person types first, at least two characters, so that no
    /// app is asked about every letter typed.
    pub word: SettingId,
    /// The ID of the app's query that answers.
    pub query: ActionName,
}

/// A kind of notice, which the person can turn off by itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Notice {
    /// Its ID, unique among the app's.
    pub id: SettingId,
    /// What it is called, in English.
    pub name: LauncherName,
}

/// Keys that would run a command from anywhere, once the person allows it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    /// The command's ID.
    pub command: ActionName,
    /// What the command is called, in English: the person reads it beside
    /// the keys before the app ever ran.
    pub name: LauncherName,
    /// The keys it asks for.
    pub keys: Keys,
}

impl Manifest {
    /// The checks of these entries that need more than one field, and of
    /// their names in other languages.
    pub(super) fn adds_problems(&self, fail: &mut impl FnMut(&[Step<'_>], String)) {
        use Step::{Index, Key};
        let empty = super::launchers::Entries::default();
        let entries = self.entries.as_ref().unwrap_or(&empty);
        // Past a bound a list is not read further: the checks compare each
        // item with those before it.
        let mut bounded = |field: &'static str, count: usize, max: usize| {
            if count > max {
                fail(&[Key("entries"), Key(field)], format!("an app has at most {max} {field}"));
            }
            count <= max
        };
        let actions = bounded("file_actions", entries.file_actions.len(), FILE_ACTIONS_MAX);
        let notices = bounded("notices", entries.notices.len(), NOTICES_MAX);
        let shortcuts = bounded("shortcuts", entries.shortcuts.len(), SHORTCUTS_MAX);

        let launchers = self.launchers();
        let starts = |launcher: Option<&LauncherId>, arguments: &[Argument]| {
            if launchers.is_empty() {
                Some("it starts a launcher, and the bundle shows none".to_string())
            } else if let Some(id) = launcher
                && launchers.iter().all(|l| l.id != *id)
            {
                Some(format!("no launcher is {id}"))
            } else {
                (arguments.len() > ARGUMENTS_MAX)
                    .then(|| format!("it gives at most {ARGUMENTS_MAX} arguments"))
            }
        };
        if actions {
            for (i, action) in entries.file_actions.iter().enumerate() {
                let path = [Key("entries"), Key("file_actions"), Index(i)];
                if entries.file_actions[..i].iter().any(|a| a.id == action.id) {
                    fail(&path, format!("two file actions are {}", action.id));
                }
                let types = action.types.len();
                if types > ACTION_TYPES_MAX || types == 0 && action.folders.is_empty() {
                    fail(&path, format!("{} is for 1 to {ACTION_TYPES_MAX} types", action.id));
                }
                let folders = &action.folders;
                if folders.len() > FOLDER_ENTRIES_MAX
                    || !folders.iter().all(|name| is_entry_name(name))
                {
                    fail(
                        &path,
                        format!(
                            "{} looks for at most {FOLDER_ENTRIES_MAX} entries, each one name \
                             such as .git",
                            action.id
                        ),
                    );
                }
                if let Some(why) = starts(action.launcher.as_ref(), &action.arguments) {
                    fail(&path, format!("file action {}: {why}", action.id));
                }
            }
        }
        if let Some(start) = &entries.start
            && let Some(why) = starts(start.launcher.as_ref(), &start.arguments)
        {
            fail(&[Key("entries"), Key("start")], format!("start: {why}"));
        }
        if let Some(search) = &entries.search
            && search.word.0.len() < 2
        {
            fail(
                &[Key("entries"), Key("search")],
                "the word that asks has at least two characters".into(),
            );
        }
        if notices {
            for (i, notice) in entries.notices.iter().enumerate() {
                if entries.notices[..i].iter().any(|n| n.id == notice.id) {
                    fail(
                        &[Key("entries"), Key("notices"), Index(i)],
                        format!("two notices are {}", notice.id),
                    );
                }
            }
        }
        if shortcuts {
            for (i, shortcut) in entries.shortcuts.iter().enumerate() {
                let before = &entries.shortcuts[..i];
                if before.iter().any(|s| s.command == shortcut.command || s.keys == shortcut.keys) {
                    fail(
                        &[Key("entries"), Key("shortcuts"), Index(i)],
                        "each command and each set of keys stands once".into(),
                    );
                }
            }
        }

        if !(actions && notices && shortcuts) {
            return;
        }
        let named: BTreeSet<String> = entries
            .file_actions
            .iter()
            .map(|a| format!("file_actions.{}", a.id))
            .chain(entries.notices.iter().map(|n| format!("notices.{}", n.id)))
            .chain(entries.shortcuts.iter().map(|s| format!("shortcuts.{}", s.command)))
            .collect();
        for (language, translation) in self.translations.iter() {
            let path = [Key("translations"), Key(&language.0), Key("entries")];
            for (name, text) in translation.entries.iter() {
                if !named.contains(name.as_str()) {
                    fail(&path, format!("`{}` names no text", name.escape_debug()));
                } else if let Err(why) = super::launchers::check_name(&text.0) {
                    fail(&path, why);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
