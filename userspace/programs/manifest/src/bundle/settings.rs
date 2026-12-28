// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `entries.settings` of a manifest (manifest.json(5), ADR 1273): an app's
//! own pages in Settings as facts, so that Settings draws them without
//! starting the app and the app draws nothing inside Settings.
//!
//! The build writes them from `#[derive(Settings)]`. A manifest from
//! outside is taken for hostile: every count and text has a bound, a name
//! that says where a value is stored is one word and so cannot lead out of
//! the app's data folder, and no page is named after a page that the
//! system's safety hangs on. A value in the app's own file that the facts
//! do not allow is the reader's to leave for the default.

use super::launchers::{LauncherName, check_launcher_id};
use super::*;
use crate::unseen::hides_characters;

pub mod value;

/// The most pages an app has in Settings.
pub const PAGES_MAX: usize = 8;

/// The most rows of all of an app's pages together.
pub const ROWS_MAX: usize = 200;

/// The most choices of one setting: more is a list the app shows itself.
pub const CHOICES_MAX: usize = 50;

/// The most words a page is found by besides its own.
pub const SEARCH_MAX: usize = 20;

/// The most characters of a setting's label, which stands on one row.
pub const LABEL_MAX: usize = 100;

/// The most characters of the line under a label.
pub const DETAIL_MAX: usize = 200;

/// The longest text a person can put into a text setting.
pub const TEXT_MAX: u32 = 500;

/// The most places after the point that a number setting has.
pub const DECIMALS_MAX: u8 = 6;

/// The furthest from 0 that a number setting goes: up to here each whole
/// number is one of its own as a `f64` too, which JSON and a stored file
/// with decimals have.
pub const NUMBER_MAX: i64 = (1 << 53) - 1;

/// How the keys begin that a stored file has for itself, beside the app's:
/// the version of its form, and what DukUI keeps there.
const KEPT_KEYS: &[&str] = &["stored-version", "dukui-"];

/// The pages of the system whose names no app's page takes: a person who
/// reads one of them must be where the system says what is so.
pub const RESERVED_TITLES: &[&str] = &[
    "ai assistants",
    "firewall",
    "permissions",
    "privacy and security",
    "screen capture",
    "security check",
    "sign-in",
    "your account",
];

text!(
    /// The ID of a page, a row or a choice, and a stored file's name: one
    /// word, so that it names no path.
    SettingId,
    "One word of lowercase letters, digits and '-', at most 32 characters",
    @pattern "^[a-z0-9][a-z0-9-]{0,31}$",
    check_id_word
);

fn check_id_word(text: &str) -> Result<(), String> {
    check_launcher_id(text).map_err(|_| {
        let start: String = text.chars().take(40).collect();
        format!(
            "`{}` is not an id: one word of lowercase letters, digits and `-`, at most 32, \
             starting with a letter or a digit",
            start.escape_debug()
        )
    })
}

text!(
    /// What a row of a settings page is called.
    Label,
    "A label of one line, at most 100 characters, none that does not show",
    @pattern "^[^\\n\\r]{1,100}$",
    |text| check_shown(text, LABEL_MAX)
);

text!(
    /// The line under a row's label.
    Detail,
    "One line, at most 200 characters, none that does not show",
    @pattern "^[^\\n\\r]{1,200}$",
    |text| check_shown(text, DETAIL_MAX)
);

text!(
    /// The command of an app that a button opens it at.
    ActionName,
    "A command's ID: words of lowercase letters, digits and '-' between dots",
    @pattern "^[a-z0-9-]{1,32}(\\.[a-z0-9-]{1,32}){0,3}$",
    check_command
);

fn check_shown(text: &str, max: usize) -> Result<(), String> {
    check_line(text, max)?;
    if hides_characters(text) {
        return Err(format!("`{}` holds a character that does not show", text.escape_debug()));
    }
    Ok(())
}

fn check_command(text: &str) -> Result<(), String> {
    let word = |word: &str| {
        (1..=32).contains(&word.len())
            && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if text.split('.').count() <= 4 && text.split('.').all(word) {
        Ok(())
    } else {
        Err("a button's command is the command's ID, such as prefs.sign-in".into())
    }
}

/// One page of an app in Settings.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SettingsPage {
    /// Its ID, unique in the app.
    pub id: SettingId,
    /// Its title, in English; other languages are in `translations`.
    pub title: LauncherName,
    /// The name of a system icon.
    #[serde(default)]
    pub icon: Option<SettingId>,
    /// The stored settings it shows: the app keeps them in `MODEL.toml` in
    /// its data folder.
    pub model: SettingId,
    /// The version of the form that the app keeps them in. A file of
    /// another version is the app's to bring forward: its keys may mean
    /// something else, so nobody else writes into it.
    #[serde(default = "first_version")]
    pub version: u32,
    /// Its rows, in order.
    pub rows: Vec<SettingsRow>,
    /// Other words it is found by, at most [`SEARCH_MAX`].
    #[serde(default)]
    pub search: Vec<Label>,
}

const fn first_version() -> u32 {
    1
}

/// One row of a settings page. The ID of a setting is the key it has in the
/// stored file.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum SettingsRow {
    /// A heading above the rows that follow it.
    Heading {
        /// Its ID, unique in the page.
        id: SettingId,
        /// What it says.
        title: Label,
    },
    /// On or off.
    Switch {
        /// The key in the stored file.
        id: SettingId,
        /// What the row is called.
        label: Label,
        /// The line under the label.
        #[serde(default)]
        detail: Option<Detail>,
        /// The value while the file says nothing.
        default: bool,
    },
    /// A number between two bounds. With `decimals`, each of the four
    /// numbers counts tenths, hundredths and so on.
    Number {
        /// The key in the stored file.
        id: SettingId,
        /// What the row is called.
        label: Label,
        /// The line under the label.
        #[serde(default)]
        detail: Option<Detail>,
        /// The least it can be.
        min: i64,
        /// The most it can be.
        max: i64,
        /// What one press changes it by.
        step: i64,
        /// The places after the point.
        #[serde(default)]
        decimals: u8,
        /// The value while the file says nothing.
        default: i64,
    },
    /// One of a few.
    Choice {
        /// The key in the stored file.
        id: SettingId,
        /// What the row is called.
        label: Label,
        /// The line under the label.
        #[serde(default)]
        detail: Option<Detail>,
        /// What can be chosen.
        choices: Vec<Choice>,
        /// The ID of the choice while the file says nothing.
        default: SettingId,
    },
    /// A line of text. The app takes any within the bound: what has a rule
    /// of its own, such as an address, is a button's.
    Text {
        /// The key in the stored file.
        id: SettingId,
        /// What the row is called.
        label: Label,
        /// The line under the label.
        #[serde(default)]
        detail: Option<Detail>,
        /// The most characters it holds, at most [`TEXT_MAX`].
        max: u32,
        /// The value while the file says nothing.
        default: String,
    },
    /// What does not fit a row: a button that opens the app at a command.
    Button {
        /// Its ID, unique in the page.
        id: SettingId,
        /// What the button says.
        label: Label,
        /// The line under the label.
        #[serde(default)]
        detail: Option<Detail>,
        /// The command the app is opened at.
        command: ActionName,
    },
}

/// One of the values of a choice.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// What the stored file holds.
    pub id: SettingId,
    /// What the person reads.
    pub label: Label,
}

impl SettingsRow {
    /// Its ID.
    #[must_use]
    pub fn id(&self) -> &SettingId {
        match self {
            Self::Heading { id, .. }
            | Self::Switch { id, .. }
            | Self::Number { id, .. }
            | Self::Choice { id, .. }
            | Self::Text { id, .. }
            | Self::Button { id, .. } => id,
        }
    }

    /// Whether it is a setting, whose value the stored file holds.
    #[must_use]
    pub fn is_stored(&self) -> bool {
        !matches!(self, Self::Heading { .. } | Self::Button { .. })
    }

    /// What is wrong between its fields.
    fn problem(&self) -> Option<String> {
        let id = self.id();
        match self {
            Self::Number { min, max, step, decimals, default, .. } => {
                let far = |n: &i64| !(-NUMBER_MAX..=NUMBER_MAX).contains(n);
                if [min, max, step].into_iter().any(far) {
                    Some(format!("{id}'s numbers are at most {NUMBER_MAX}"))
                } else if min >= max || !(1..=max - min).contains(step) {
                    Some(format!(
                        "{id} needs a min below its max and a step above 0 that fits between them"
                    ))
                } else if *decimals > DECIMALS_MAX {
                    Some(format!("{id} has at most {DECIMALS_MAX} decimals"))
                } else if default < min || default > max {
                    Some(format!("{id}'s default is not between its min and its max"))
                } else {
                    None
                }
            }
            Self::Choice { choices, default, .. } => {
                if !(1..=CHOICES_MAX).contains(&choices.len()) {
                    Some(format!("{id} has 1 to {CHOICES_MAX} choices"))
                } else if choices.iter().enumerate().any(|(i, c)| {
                    // The count is bounded, so this stays small.
                    choices[..i].iter().any(|other| other.id == c.id)
                }) {
                    Some(format!("{id} has one choice twice"))
                } else if choices.iter().all(|c| c.id != *default) {
                    Some(format!("{id}'s default is not one of its choices"))
                } else {
                    None
                }
            }
            Self::Text { max, default, .. } => {
                if !(1..=TEXT_MAX).contains(max) {
                    Some(format!("{id}'s max is 1 to {TEXT_MAX}"))
                } else if default.chars().count() > *max as usize
                    || default.chars().any(char::is_control)
                    || hides_characters(default)
                {
                    Some(format!(
                        "{id}'s default is one line within its max, with no character that \
                         does not show"
                    ))
                } else {
                    None
                }
            }
            Self::Heading { .. } | Self::Switch { .. } | Self::Button { .. } => None,
        }
    }
}

/// Whether `title` is the name of one of the system's own pages that no app
/// may take. It knows their English names alone: Settings, which has them in
/// the person's language, shows the app's name for a title that is one there.
fn takes_a_system_name(title: &str) -> bool {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    RESERVED_TITLES.contains(&title.as_str())
}

/// The words of a translated `search`, which is one line with commas.
pub fn search_words(line: &str) -> impl Iterator<Item = &str> {
    line.split(',').map(str::trim).filter(|word| !word.is_empty())
}

impl Manifest {
    /// The checks of `entries.settings` that need more than one field, and
    /// of the words for it in other languages.
    pub(super) fn settings_problems(&self, fail: &mut impl FnMut(&[Step<'_>], String)) {
        use Step::{Index, Key};
        let pages = self.entries.as_ref().map_or(&[][..], |entries| &entries.settings);
        let list = [Key("entries"), Key("settings")];
        // Past the bounds nothing more is read: the checks below compare
        // each item with those before it.
        if pages.len() > PAGES_MAX {
            fail(&list, format!("an app has at most {PAGES_MAX} settings pages"));
            return;
        }
        if pages.iter().map(|page| page.rows.len()).sum::<usize>() > ROWS_MAX {
            fail(&list, format!("an app's settings pages have at most {ROWS_MAX} rows together"));
            return;
        }
        for (i, page) in pages.iter().enumerate() {
            let here = |below: &[Step<'static>]| [&list[..], &[Index(i)], below].concat();
            if pages[..i].iter().any(|other| other.id == page.id) {
                fail(&here(&[Key("id")]), format!("two settings pages are {}", page.id));
            }
            if takes_a_system_name(&page.title.0) {
                fail(
                    &here(&[Key("title")]),
                    format!("{} is a page of the system: give yours another title", page.title),
                );
            }
            if page.version == 0 {
                fail(&here(&[Key("version")]), "a model's versions begin at 1".into());
            }
            if pages[..i].iter().any(|p| p.model == page.model && p.version != page.version) {
                fail(
                    &here(&[Key("version")]),
                    format!("{} has one version, on each page that shows it", page.model),
                );
            }
            if page.search.len() > SEARCH_MAX {
                fail(
                    &here(&[Key("search")]),
                    format!("page {} is found by at most {SEARCH_MAX} other words", page.id),
                );
            }
            for (j, row) in page.rows.iter().enumerate() {
                if page.rows[..j].iter().any(|other| other.id() == row.id()) {
                    fail(
                        &here(&[Key("rows"), Index(j)]),
                        format!("page {} has two rows {}", page.id, row.id()),
                    );
                }
                if row.is_stored() && KEPT_KEYS.iter().any(|kept| row.id().0.starts_with(kept)) {
                    fail(
                        &here(&[Key("rows"), Index(j), Key("id")]),
                        format!("{} is a key that the stored file has for itself", row.id()),
                    );
                }
                if let Some(why) = row.problem() {
                    fail(&here(&[Key("rows"), Index(j)]), why);
                }
            }
        }
        // One model's key is one setting: two rows would disagree about it.
        let mut stored = BTreeSet::new();
        for page in pages {
            for row in &page.rows {
                if row.is_stored() && !stored.insert((&page.model, row.id())) {
                    fail(&list, format!("{} of {} is on two rows", row.id(), page.model));
                }
            }
        }

        let texts = settings_texts(pages);
        for (language, translation) in self.translations.iter() {
            let path = [Key("translations"), Key(&language.0), Key("settings")];
            for (name, text) in translation.settings.iter() {
                match texts.get(name.as_str()) {
                    None => fail(&path, format!("`{}` names no text", name.escape_debug())),
                    Some(max) => {
                        if let Err(why) = check_shown(&text.0, *max) {
                            fail(&path, why);
                        } else if name.ends_with(":search")
                            && search_words(&text.0).count() > SEARCH_MAX
                        {
                            fail(&path, format!("a page is found by at most {SEARCH_MAX} words"));
                        } else if !name.contains(['.', ':']) && takes_a_system_name(&text.0) {
                            fail(&path, format!("{text} is a page of the system"));
                        }
                    }
                }
            }
        }
    }
}

/// The names by which a translation gives the words of `pages`, each with
/// the most characters they have: `PAGE` for a title, `PAGE:search` for the
/// other words it is found by, with commas between them, `PAGE.ROW` for a
/// heading or a label, `PAGE.ROW:detail`, and `PAGE.ROW.CHOICE`.
fn settings_texts(pages: &[SettingsPage]) -> alloc::collections::BTreeMap<String, usize> {
    let mut texts = alloc::collections::BTreeMap::new();
    for page in pages {
        let page_id = &page.id;
        texts.insert(format!("{page_id}"), super::launchers::NAME_MAX);
        texts.insert(format!("{page_id}:search"), super::LINE_MAX);
        for row in &page.rows {
            let id = row.id();
            texts.insert(format!("{page_id}.{id}"), LABEL_MAX);
            match row {
                SettingsRow::Heading { .. } => {}
                SettingsRow::Switch { detail, .. }
                | SettingsRow::Number { detail, .. }
                | SettingsRow::Text { detail, .. }
                | SettingsRow::Button { detail, .. }
                | SettingsRow::Choice { detail, .. } => {
                    if detail.is_some() {
                        texts.insert(format!("{page_id}.{id}:detail"), DETAIL_MAX);
                    }
                }
            }
            if let SettingsRow::Choice { choices, .. } = row {
                for choice in choices {
                    texts.insert(format!("{page_id}.{id}.{}", choice.id), LABEL_MAX);
                }
            }
        }
    }
    texts
}

#[cfg(test)]
mod tests;
