// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's pages in Settings, as the manifest has them (ADR 1273), and the
//! names of the keys it asks to have everywhere (ADR 1291).
//!
//! `bundle.toml` says which settings stand on which page and in what order
//! ([`crate::bundle::Page`]). What each can be comes from the app's
//! `commands/` folder, which its tests write from the code
//! ([`dkv::actions::kept`]), and what each is called from its Fluent files,
//! in every language they have. Nothing is written twice, and no program of
//! the app runs for it.

use std::collections::BTreeMap;

use dkv::actions::COMMANDS;
use dkv::actions::kept::{Kept, KeptModel, KeptSetting, KeptValue};
use manifest::bundle::settings::{DECIMALS_MAX, NUMBER_MAX, TEXT_MAX};
use serde_json::{Value as Json, json};

use crate::bundle::{self, At, Page};
use crate::project::Wrong;

/// The most characters of an ID of the manifest's.
const ID_MAX: usize = 32;
/// The most characters that a person writes into a row of text, where the
/// app's code bounds none.
const LINE_MOST: u32 = 200;
/// What to do about a folder that says too little.
const TESTS: &str = "`dukovo test` writes commands/ from the code.";

/// The messages of one language, each that is plain text: its ID, or its ID
/// with a dot and an attribute's name.
pub(crate) type Messages = BTreeMap<String, String>;

/// Which message says a text of the manifest in another language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Said {
    /// The table of a translation it goes into: `settings` or `entries`.
    pub(crate) table: &'static str,
    /// The text's name there.
    pub(crate) name: String,
    /// The Fluent IDs that say it, the first that is there.
    pub(crate) by: Vec<String>,
}

/// Pages for the manifest, and which messages say their words.
#[derive(Debug, Default)]
pub(crate) struct Made {
    pub(crate) pages: Vec<Json>,
    pub(crate) said: Vec<Said>,
}

/// What makes the pages of an app.
pub(crate) struct Maker<'a> {
    /// What the code says.
    pub(crate) kept: &'a Kept,
    /// The app's English words.
    pub(crate) english: &'a Messages,
    /// Where a key of `bundle.toml` is.
    pub(crate) at: &'a dyn Fn(&str) -> At,
}

/// The messages that say what `message` labels: its text, or its title
/// where that text is made with the command's arguments.
fn label_of(message: &str) -> Vec<String> {
    vec![message.to_owned(), format!("{message}.title")]
}

impl Maker<'_> {
    /// The pages that `asked` asks for.
    pub(crate) fn pages(&self, asked: &[Page]) -> Result<Made, Wrong> {
        let mut made = Made::default();
        for (i, page) in asked.iter().enumerate() {
            let json = self.page(page, &format!("settings.{i}"), &mut made.said)?;
            made.pages.push(json);
        }
        Ok(made)
    }

    fn wrong(&self, path: &str, why: impl Into<String>) -> Wrong {
        Wrong::new(bundle::FILE, why).at((self.at)(path))
    }

    /// The text that the first of `by` says in English.
    fn english(&self, by: &[String]) -> Option<&String> {
        by.iter().find_map(|id| self.english.get(id))
    }

    /// The model the page shows: the one it names, or the app's only one.
    fn model(&self, page: &Page, path: &str) -> Result<(&String, &KeptModel), Wrong> {
        let models = &self.kept.models;
        let names = || models.keys().cloned().collect::<Vec<_>>().join(", ");
        let found = match &page.model {
            Some(name) => models.get_key_value(name).ok_or_else(|| {
                let has = match names() {
                    names if names.is_empty() => "none".to_owned(),
                    names => names,
                };
                let why = format!("{COMMANDS}/ has no settings kept as {name}, but {has}");
                self.wrong(&format!("{path}.model"), why).hint(TESTS)
            })?,
            None => match models.iter().collect::<Vec<_>>().as_slice() {
                [one] => *one,
                [] => {
                    let why = format!(
                        "{COMMANDS}/ has no settings: a model with #[derive(Stored, Settings)] and \
                         #[stored(name = \"..\")] has some"
                    );
                    return Err(self.wrong(path, why).hint(TESTS));
                }
                _ => {
                    let why = format!("say which settings it shows: model = one of {}", names());
                    return Err(self.wrong(path, why));
                }
            },
        };
        if found.1.checked {
            let why = format!(
                "the code holds {} to a #[stored(check = ..)], and nothing outside of the app \
                 knows what that refuses: give the settings ranges and types that say it, and \
                 take the check away",
                found.0
            );
            return Err(self.wrong(path, why));
        }
        Ok(found)
    }

    fn page(&self, page: &Page, path: &str, said: &mut Vec<Said>) -> Result<Json, Wrong> {
        let (name, model) = self.model(page, path)?;
        let id = &page.id;
        let settings = |name: String, by: Vec<String>| Said { table: "settings", name, by };
        let title = format!("settings-{id}");
        said.push(settings(format!("{id}:search"), vec![format!("{title}.search")]));
        said.push(settings(id.clone(), vec![title.clone()]));
        let mut rows = Vec::new();
        for (j, key) in page.keys.iter().enumerate() {
            let at = format!("{path}.keys.{j}");
            if let Some(heading) = key.strip_prefix('#') {
                let heading = heading.trim();
                let slug = slug(heading);
                let row = shortened(&format!("heading-{slug}"));
                said.push(settings(format!("{id}.{row}"), vec![format!("{title}-{slug}")]));
                rows.push(json!({ "kind": "heading", "id": row, "title": heading }));
                continue;
            }
            let (row, message, facts) = if key.contains('.') {
                self.button(key, &at)?
            } else {
                let setting = model.settings.get(key).ok_or_else(|| {
                    let known = model.settings.keys().cloned().collect::<Vec<_>>().join(", ");
                    self.wrong(&at, format!("{name} has no setting {key}. It has {known}"))
                        .hint(TESTS)
                })?;
                let facts = self.facts(setting, page.steps.get(key), (id, key), said);
                let facts = facts.map_err(|why| {
                    self.wrong(&at, format!("{key} cannot stand on a page: {why}")).hint(
                        "A command's ID in its place, such as \"prefs-window.open\", makes a \
                         button that opens the app there.",
                    )
                })?;
                (key.clone(), setting.message.clone(), facts)
            };
            let label = label_of(&message);
            let detail = vec![format!("{message}.detail")];
            let Some(text) = self.english(&label) else {
                let why = format!("no text of i18n/en-US says what {key} is called");
                let hint = format!("Add a line `{message} = ..` there.");
                return Err(self.wrong(&at, why).hint(hint));
            };
            let mut json = json!({ "id": row, "label": text });
            said.push(settings(format!("{id}.{row}"), label));
            if let Some(text) = self.english(&detail) {
                json["detail"] = json!(text);
                said.push(settings(format!("{id}.{row}:detail"), detail));
            }
            for (field, value) in facts {
                json[field] = value;
            }
            rows.push(json);
        }
        if let Some(key) = page.steps.keys().find(|key| !page.keys.contains(key)) {
            let why = format!("the page has no row {key}, whose step it says");
            return Err(self.wrong(&format!("{path}.steps"), why));
        }
        let mut json = json!({
            "id": id, "title": page.title, "model": name, "version": model.version, "rows": rows,
        });
        if let Some(icon) = &page.icon {
            json["icon"] = json!(icon);
        }
        if !page.search.is_empty() {
            json["search"] = json!(page.search);
        }
        Ok(json)
    }

    /// The row of a button that opens the app at the command `id`: its ID,
    /// its message and its facts.
    fn button(&self, id: &str, at: &str) -> Result<(String, String, Facts), Wrong> {
        let Some(command) = self.kept.commands.get(id) else {
            let why = format!("{COMMANDS}/ has no command {id}, which a button would open");
            return Err(self.wrong(at, why).hint(TESTS));
        };
        if command.has_arguments {
            let why = format!("{id} has arguments, which a button has none to give for");
            return Err(self.wrong(at, why));
        }
        let facts = vec![("kind", json!("button")), ("command", json!(id))];
        Ok((shortened(&id.replace('.', "-")), command.message.clone(), facts))
    }

    /// What the manifest says of what `setting` can be. `step` is what one
    /// press changes it by, if the page says, and `(page, key)` names it.
    fn facts(
        &self,
        setting: &KeptSetting,
        step: Option<&f64>,
        (page, key): (&str, &str),
        said: &mut Vec<Said>,
    ) -> Result<Facts, String> {
        let value = setting.value.clone()?;
        if step.is_some() && !matches!(value, KeptValue::Number { .. }) {
            return Err("only a number has a step".into());
        }
        Ok(match value {
            KeptValue::Switch(on) => vec![("kind", json!("switch")), ("default", json!(on))],
            KeptValue::Text(text) => vec![
                ("kind", json!("text")),
                ("max", json!(LINE_MOST.min(TEXT_MAX))),
                ("default", json!(text)),
            ],
            KeptValue::Number { ends: (min, max), default, whole } => {
                let step = step.copied().unwrap_or(1.0);
                let decimals =
                    [min, max, default, step].into_iter().map(places).max().unwrap_or_default();
                if whole && decimals > 0 {
                    return Err("it is a whole number, and so is its step".into());
                }
                if decimals > usize::from(DECIMALS_MAX) {
                    return Err(format!("it has more than {DECIMALS_MAX} places after the point"));
                }
                // A number of the file with a point is told from a whole one
                // by the decimals, so one of an `f32` has some always.
                let decimals = if whole { 0 } else { decimals.max(1) };
                let counted = |number: f64| counted(number, decimals);
                vec![
                    ("kind", json!("number")),
                    ("min", json!(counted(min)?)),
                    ("max", json!(counted(max)?)),
                    ("step", json!(counted(step)?)),
                    ("decimals", json!(decimals)),
                    ("default", json!(counted(default)?)),
                ]
            }
            KeptValue::Choice { choices, default } => {
                let mut list = Vec::new();
                for (choice, message) in choices {
                    let by = vec![message.clone()];
                    let label = self.english(&by).ok_or_else(|| {
                        format!("no text of i18n/en-US is `{message}`, one of its choices")
                    })?;
                    list.push(json!({ "id": choice, "label": label }));
                    said.push(Said {
                        table: "settings",
                        name: format!("{page}.{key}.{choice}"),
                        by,
                    });
                }
                vec![
                    ("kind", json!("choice")),
                    ("choices", json!(list)),
                    ("default", json!(default)),
                ]
            }
        })
    }

    /// The `entries.shortcuts` of the app: those of `written`, that of
    /// `bundle.toml`, and one for each command whose code asks for a key
    /// everywhere, each with what its command is called.
    pub(crate) fn shortcuts(&self, written: Option<&Json>) -> (Vec<Json>, Vec<Said>) {
        let mut list: Vec<Json> = written.and_then(Json::as_array).cloned().unwrap_or_default();
        for (command, keys) in &self.kept.everywhere {
            if list.iter().all(|one| one["command"] != json!(command)) {
                list.push(json!({ "command": command, "keys": keys }));
            }
        }
        let mut said = Vec::new();
        for one in &mut list {
            let Some(id) = one["command"].as_str().map(str::to_owned) else { continue };
            let Some(command) = self.kept.commands.get(&id) else { continue };
            let by = label_of(&command.message);
            if one.get("name").is_none()
                && let Some(text) = self.english(&by)
            {
                one["name"] = json!(text);
            }
            said.push(Said { table: "entries", name: format!("shortcuts.{id}"), by });
        }
        (list, said)
    }
}

/// The fields of a row beside its ID and its words.
type Facts = Vec<(&'static str, Json)>;

/// How many places `number` has after the point, as its shortest digits.
fn places(number: f64) -> usize {
    number.to_string().split_once('.').map_or(0, |(_, places)| places.len())
}

/// `number` counted in its last of `decimals` places, as the manifest has it.
fn counted(number: f64, decimals: usize) -> Result<i64, String> {
    // The digits are moved and not multiplied, so that none is rounded.
    let digits = format!("{number:.decimals$}").replace('.', "");
    digits
        .parse()
        .ok()
        .filter(|n| (-NUMBER_MAX..=NUMBER_MAX).contains(n))
        .ok_or_else(|| format!("{number} is further from 0 than a row counts"))
}

/// `text` as a part of an ID: its letters and digits of ASCII, lowercase,
/// with one `-` for what is between them.
fn slug(text: &str) -> String {
    let words = text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.map(str::to_ascii_lowercase).collect::<Vec<_>>().join("-")
}

/// `id` as far as one of the manifest's goes.
fn shortened(id: &str) -> String {
    let end = id.len().min(ID_MAX);
    id[..end].trim_end_matches('-').to_owned()
}
