// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `entries.launchers` of a manifest (manifest.json(5), ADR 1203): how a
//! bundle's apps show on the desktop. Version 2 has it, and it is a
//! preview until 1.0.0. What the apps open is in [`opens`].
//!
//! [`Manifest::launchers`] gives a bundle's launchers with what each
//! leaves out filled in, and makes one for a bundle that shows windows
//! and names none. The launchers crate reads the system's own files with
//! [`Launcher`], so both take the same keys and bounds.

use super::adds::{AtSignIn, FileAction, Notice, Search, Shortcut};
use super::fonts::Fonts;
use super::opens::{Opens, OwnType};
use super::settings::SettingsPage;
use super::*;
use crate::unseen::{hides_characters, seen};

/// The most launchers a bundle has: a suite of apps has fewer, and a
/// menu shows no more of one bundle.
pub const LAUNCHERS_MAX: usize = 16;

/// The most tasks a launcher has: what fits in the menu beside it.
pub const TASKS_MAX: usize = 12;

/// The most keywords a launcher is found by.
pub const KEYWORDS_MAX: usize = 16;

/// The most arguments a launcher or a task gives its program: more than a
/// line of a menu's needs, and few enough to start it with.
pub const ARGUMENTS_MAX: usize = 16;

/// The most characters of an argument: a path or an option with its value.
pub const ARGUMENT_MAX: usize = 256;

/// The most characters of a launcher's ID, which is one word.
pub const ID_MAX: usize = 32;

/// The most characters of the ID of a launcher that an app adds itself: an
/// app names them after what they open, and has longer names for that.
pub const ADDED_ID_MAX: usize = 64;

/// What stands for the ID of the launcher in an argument of
/// [`AddedLaunchers`].
pub const ID_SLOT: &str = "{id}";

/// The most characters of a launcher's or a task's name, which a menu
/// shows on one line.
pub const NAME_MAX: usize = 40;

/// The most characters of a launcher's summary, as of a bundle's.
pub const SUMMARY_MAX: usize = 200;

/// The most characters of a keyword, which is a word or two.
pub const KEYWORD_MAX: usize = 32;

/// The most bytes of an icon's path, so that a list of launchers has
/// lines of a bounded length.
pub const ICON_PATH_MAX: usize = 255;

/// The ID of the launcher made for a bundle that names none.
pub const MADE_ID: &str = "main";

text!(
    /// The ID of a launcher or a task: one word.
    LauncherId,
    "One word of lowercase letters, digits and '-', at most 32 characters",
    @pattern "^[a-z0-9][a-z0-9-]{0,31}$",
    check_launcher_id
);

text!(
    /// The name of a launcher or a task, as a menu shows it.
    LauncherName,
    "A name of one line, at most 40 characters, none that does not show",
    @pattern "^[^\\n\\r]{1,40}$",
    check_name
);

text!(
    /// A word a launcher is found by.
    Keyword,
    "A word or two, at most 32 characters",
    @pattern "^[^\\n\\r]{1,32}$",
    |text| check_line(text, KEYWORD_MAX)
);

text!(
    /// An argument a program is started with.
    Argument,
    "An argument, at most 256 characters, without control characters",
    check_argument
);

/// Checks the ID of a launcher or a task.
///
/// # Errors
///
/// When `id` is not one word, saying what one is.
pub fn check_launcher_id(id: &str) -> Result<(), String> {
    if is_word(id, ID_MAX) {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a launcher's or a task's id: one word of lowercase letters, digits \
             and `-`, at most {ID_MAX}, starting with a letter or a digit",
            id.escape_debug()
        ))
    }
}

/// Checks the ID of a launcher that an app adds itself (ADR 1408), which has
/// the letters of any launcher's.
///
/// # Errors
///
/// When `id` is not one word, saying what one is.
pub fn check_added_id(id: &str) -> Result<(), String> {
    if is_word(id, ADDED_ID_MAX) {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not the id of a launcher that an app adds: one word of lowercase letters, \
             digits and `-`, at most {ADDED_ID_MAX}, starting with a letter or a digit",
            id.escape_debug()
        ))
    }
}

/// Whether `id` is one word of at most `most` lowercase letters, digits and
/// '-'.
fn is_word(id: &str, most: usize) -> bool {
    (1..=most).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

/// Checks the name of a launcher. One with characters that nobody sees could
/// pass for another app's.
///
/// # Errors
///
/// When `text` is no such name, saying what is wrong.
pub fn check_name(text: &str) -> Result<(), String> {
    check_line(text, NAME_MAX)?;
    if hides_characters(text) {
        return Err(format!("`{}` holds a character that does not show", text.escape_debug()));
    }
    Ok(())
}

fn check_argument(text: &str) -> Result<(), String> {
    if text.chars().any(char::is_control) {
        Err(format!("the argument `{}` holds a control character", text.escape_debug()))
    } else if text.chars().count() > ARGUMENT_MAX {
        Err(format!("an argument has at most {ARGUMENT_MAX} characters"))
    } else {
        Ok(())
    }
}

/// What a bundle adds to the desktop, its `entries`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct Entries {
    /// The apps it shows, at most [`LAUNCHERS_MAX`].
    pub launchers: Vec<Launcher>,
    /// The files and links they open, at most
    /// [`OPENS_MAX`](opens::OPENS_MAX) items.
    pub opens: Vec<Opens>,
    /// The types of files it brings, at most
    /// [`TYPES_MAX`](opens::TYPES_MAX).
    pub types: Vec<OwnType>,
    /// The fonts it brings for every program (ADR 1313).
    pub fonts: Option<Fonts>,
    /// Its pages in Settings, at most
    /// [`PAGES_MAX`](super::settings::PAGES_MAX) (ADR 1273).
    pub settings: Vec<SettingsPage>,
    /// Its lines in the menu of files, at most
    /// [`FILE_ACTIONS_MAX`](super::adds::FILE_ACTIONS_MAX).
    pub file_actions: Vec<FileAction>,
    /// That it can start at sign-in.
    pub start: Option<AtSignIn>,
    /// That it answers in the search.
    pub search: Option<Search>,
    /// Its kinds of notices, at most
    /// [`NOTICES_MAX`](super::adds::NOTICES_MAX).
    pub notices: Vec<Notice>,
    /// The keys it asks to have everywhere, at most
    /// [`SHORTCUTS_MAX`](super::adds::SHORTCUTS_MAX).
    pub shortcuts: Vec<Shortcut>,
    /// How the launchers start that the app adds while it runs; an app
    /// without it adds none.
    pub added_launchers: Option<AddedLaunchers>,
}

/// How the launchers start that an app adds itself, each of which the
/// person agrees to (ADR 1408): a browser has one for each web app.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AddedLaunchers {
    /// The program they start, one of the bundle's by name.
    pub program: String,
    /// The arguments after the program's name. One of them holds `{id}`,
    /// where the launcher's ID goes.
    pub arguments: Vec<Argument>,
}

impl AddedLaunchers {
    /// The arguments that start the launcher `id`.
    #[must_use]
    pub fn arguments_of(&self, id: &str) -> Vec<String> {
        self.arguments.iter().map(|argument| argument.0.replacen(ID_SLOT, id, 1)).collect()
    }

    /// Each thing that is wrong, with the field it is in. `program` is one of
    /// the manifest's when `is_program` says so.
    fn problems(&self, is_program: bool) -> Vec<(&'static str, String)> {
        let mut errors = Vec::new();
        if !is_program {
            let program = &self.program;
            errors.push((
                "program",
                format!("added launchers run {program}, which programs does not name"),
            ));
        }
        if self.arguments.len() > ARGUMENTS_MAX {
            let most = format!("added launchers give at most {ARGUMENTS_MAX} arguments");
            errors.push(("arguments", most));
        }
        let slots: usize =
            self.arguments.iter().map(|argument| argument.0.matches(ID_SLOT).count()).sum();
        if slots != 1 {
            let once = format!("one argument of added launchers holds {ID_SLOT}, and once");
            errors.push(("arguments", once));
        }
        errors
    }
}

/// An app as the desktop's menus show it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Launcher {
    /// Its ID, unique in the bundle.
    pub id: LauncherId,
    /// Its name; the bundle's when left out.
    #[serde(default)]
    pub name: Option<LauncherName>,
    /// What it does, in one line; the bundle's summary when left out.
    #[serde(default)]
    pub summary: Option<Line>,
    /// The program it starts: in a manifest, one of the bundle's by name.
    pub program: String,
    /// The arguments after the program's name.
    #[serde(default)]
    pub arguments: Vec<Argument>,
    /// Its icon, an SVG file; the bundle's icon when left out.
    #[serde(default)]
    pub icon: Option<BundlePath>,
    /// The words it is found by besides its name.
    #[serde(default)]
    pub keywords: Vec<Keyword>,
    /// Whether it runs in a terminal window.
    #[serde(default)]
    pub terminal: bool,
    /// Other ways to start it, at most [`TASKS_MAX`].
    #[serde(default)]
    pub tasks: Vec<Task>,
}

/// Another way to start a launcher.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// Its ID, unique in its launcher.
    pub id: LauncherId,
    /// Its name.
    pub name: LauncherName,
    /// The arguments it starts the launcher's program with.
    #[serde(default)]
    pub arguments: Vec<Argument>,
}

impl Launcher {
    /// Checks what goes beyond each field's own form: the counts, the
    /// icon and the tasks' IDs. `program` is the caller's to check.
    ///
    /// # Errors
    ///
    /// The first thing wrong, in plain words.
    pub fn check(&self) -> Result<(), String> {
        self.problems().into_iter().next().map_or(Ok(()), |(_, why)| Err(why))
    }

    /// Each thing [`Launcher::check`] finds, with its path below the
    /// launcher.
    fn problems(&self) -> Vec<(Vec<Step<'static>>, String)> {
        use Step::{Index, Key};
        let mut errors = Vec::new();
        let id = &self.id;
        if let Some(icon) = &self.icon {
            if !is_svg(&icon.0) {
                errors.push((
                    vec![Key("icon")],
                    format!("launcher {id}'s icon is an SVG file, not {icon}"),
                ));
            }
            if icon.0.len() > ICON_PATH_MAX {
                errors.push((
                    vec![Key("icon")],
                    format!("launcher {id}'s icon has a path of at most {ICON_PATH_MAX} bytes"),
                ));
            }
        }
        if self.arguments.len() > ARGUMENTS_MAX {
            errors.push((
                vec![Key("arguments")],
                format!("launcher {id} gives at most {ARGUMENTS_MAX} arguments"),
            ));
        }
        if self.keywords.len() > KEYWORDS_MAX {
            errors.push((
                vec![Key("keywords")],
                format!("launcher {id} has at most {KEYWORDS_MAX} keywords"),
            ));
        }
        if self.tasks.len() > TASKS_MAX {
            errors
                .push((vec![Key("tasks")], format!("launcher {id} has at most {TASKS_MAX} tasks")));
        }
        for (i, task) in self.tasks.iter().enumerate() {
            if self.tasks[..i].iter().any(|t| t.id == task.id) {
                errors.push((
                    vec![Key("tasks"), Index(i)],
                    format!("launcher {id} has two tasks {}", task.id),
                ));
            }
            if task.arguments.len() > ARGUMENTS_MAX {
                errors.push((
                    vec![Key("tasks"), Index(i)],
                    format!("task {} gives at most {ARGUMENTS_MAX} arguments", task.id),
                ));
            }
        }
        errors
    }
}

/// Whether `path` names an SVG file.
pub(super) fn is_svg(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"))
}

impl Manifest {
    /// The checks of `entries` that need more than one field.
    pub(super) fn launcher_problems(&self, fail: &mut impl FnMut(&[Step<'_>], String)) {
        use Step::{Index, Key};
        let Some(entries) = &self.entries else { return };
        let list = [Key("entries"), Key("launchers")];
        if entries.launchers.len() > LAUNCHERS_MAX {
            fail(&list, format!("a bundle has at most {LAUNCHERS_MAX} launchers"));
        }
        for (i, launcher) in entries.launchers.iter().enumerate() {
            let here = |below: &[Step<'static>]| [&list[..], &[Index(i)], below].concat();
            if entries.launchers[..i].iter().any(|l| l.id == launcher.id) {
                fail(&here(&[Key("id")]), format!("two launchers are {}", launcher.id));
            }
            if !self.programs.iter().any(|(name, _)| *name == launcher.program) {
                fail(
                    &here(&[Key("program")]),
                    format!(
                        "launcher {} runs {}, which programs does not name",
                        launcher.id, launcher.program
                    ),
                );
            }
            for (below, why) in launcher.problems() {
                fail(&here(&below), why);
            }
        }
        if let Some(added) = &entries.added_launchers {
            let is_program = self.programs.iter().any(|(name, _)| *name == added.program);
            for (field, why) in added.problems(is_program) {
                fail(&[Key("entries"), Key("added_launchers"), Key(field)], why);
            }
        }
    }

    /// How the launchers start that the bundle's app adds itself, if it may
    /// add any (ADR 1408).
    #[must_use]
    pub fn added_launchers(&self) -> Option<&AddedLaunchers> {
        self.entries.as_ref()?.added_launchers.as_ref()
    }

    /// The bundle's launchers (ADR 1203), each with its name, summary and
    /// icon: those it names, or for one that asks for `display` and names
    /// none, one made from its first program, with the ID [`MADE_ID`].
    #[must_use]
    pub fn launchers(&self) -> Vec<Launcher> {
        let mut launchers = self.entries.as_ref().map_or_else(Vec::new, |e| e.launchers.clone());
        if launchers.is_empty()
            && self.permissions.get("display").is_some()
            && let Some((program, _)) = self.programs.iter().next()
        {
            launchers.push(Launcher {
                id: LauncherId(MADE_ID.into()),
                name: None,
                summary: None,
                program: program.0.clone(),
                arguments: Vec::new(),
                icon: None,
                keywords: Vec::new(),
                terminal: false,
                tasks: Vec::new(),
            });
        }
        let name: String = seen(&self.name.0).chars().take(NAME_MAX).collect();
        let icon = self.icon.clone().filter(|icon| icon.0.len() <= ICON_PATH_MAX);
        for launcher in &mut launchers {
            launcher.name.get_or_insert_with(|| match name.trim() {
                "" => LauncherName(launcher.program.chars().take(NAME_MAX).collect()),
                name => LauncherName(name.into()),
            });
            launcher.summary.get_or_insert_with(|| self.summary.clone());
            if launcher.icon.is_none() {
                launcher.icon.clone_from(&icon);
            }
        }
        launchers
    }
}
