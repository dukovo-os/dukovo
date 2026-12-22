// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each command, query and prompt of a folder is for a client, and
//! its entry in the manifest's list.
//!
//! Everything here follows from the folder's own marks, so that the reader
//! of a manifest can work the same out of the entry again and refuse one
//! that says less than its marks do.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use manifest::bundle::actions::{
    ALWAYS_ASKED, ActionKind, Risk, SENDING, STANDARD_LABEL, ValueSchema, client_may_send_standard,
    tool_name,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::folder::{Entry, Folder, Group, Owner};
use super::schema::{self, Schemas, one_line};

/// The names DukUI keeps, which the derives and DukUI's own check read too.
const RESERVED: &str = include_str!("../../../dukui/interface/reserved.toml");

/// Of [`RESERVED`], what a build needs.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Reserved {
    /// The prefixes no group of an app's may take.
    pub prefixes: Vec<String>,
    /// What no group's prefix may begin with.
    #[serde(rename = "message-ids")]
    pub message_ids: String,
    /// The standard commands' names, by group.
    pub standard: BTreeMap<String, Vec<String>>,
}

/// The names DukUI keeps.
pub(super) fn reserved() -> &'static Reserved {
    static KEPT: OnceLock<Reserved> = OnceLock::new();
    // The file is compiled in, and a test reads it.
    KEPT.get_or_init(|| toml::from_str(RESERVED).unwrap_or_default())
}

impl Reserved {
    /// The group of the standard command `name`.
    pub fn group_of(&self, name: &str) -> Option<&str> {
        let holds = |names: &Vec<String>| names.iter().any(|known| known == name);
        self.standard.iter().find(|(_, names)| holds(names)).map(|(group, _)| group.as_str())
    }
}

/// The icons DukUI gives the standard commands a client may send, by their
/// names; one that is not here has none unless the app names one.
pub(super) const STANDARD_ICONS: [(&str, &str); 4] = [
    ("Save", "document-save"),
    ("Delete", "edit-delete"),
    ("Rename", "edit-rename"),
    ("Refresh", "view-refresh"),
];

/// A command, a query or a prompt with what a client is told of it.
#[derive(Debug)]
pub(super) struct Offered<'a> {
    pub kind: ActionKind,
    pub group: &'a Group,
    pub entry: &'a Entry,
    /// Its name in the folder.
    pub key: &'a str,
    /// Its ID, `note.set-pinned`.
    pub id: String,
    /// Its name for MCP without the app's prefix.
    pub name: String,
    pub input: ValueSchema,
    /// Of its answer; a prompt has none.
    pub output: Option<ValueSchema>,
    /// Whether the answer is no object and `output` wraps it.
    pub output_wrapped: bool,
    pub scriptable: bool,
}

/// Each command, query and prompt of `folders` that is neither internal nor
/// private, in the order of their IDs, and for each that has no schema the
/// ID and why. `short` is the app's short name.
pub(super) fn offered<'a>(
    folders: &'a [Folder],
    schemas: Schemas<'_>,
    short: &str,
) -> (Vec<Offered<'a>>, Vec<(String, String)>) {
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for group in folders.iter().flat_map(|folder| &folder.groups) {
        let sections = [
            (ActionKind::Command, &group.commands),
            (ActionKind::Query, &group.queries),
            (ActionKind::Prompt, &group.prompts),
        ];
        for (kind, entries) in sections {
            for (key, entry) in entries.iter().filter(|(_, entry)| !entry.has("private")) {
                let id = format!("{}.{key}", group.prefix);
                match schemas_of(kind, entry, schemas) {
                    Ok((input, output, output_wrapped)) => found.push(Offered {
                        kind,
                        group,
                        entry,
                        key,
                        name: tool_name(short, &id),
                        id,
                        input,
                        output,
                        output_wrapped,
                        scriptable: is_scriptable(kind, entry, schemas),
                    }),
                    Err(why) => failed.push((id, why)),
                }
            }
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    (found, failed)
}

fn schemas_of(
    kind: ActionKind,
    entry: &Entry,
    schemas: Schemas<'_>,
) -> Result<(ValueSchema, Option<ValueSchema>, bool), String> {
    let input = schemas.arguments(entry)?;
    let (output, wrapped) = match (kind, &entry.returns) {
        (ActionKind::Prompt, _) => (None, false),
        (_, Some(returns)) => {
            let (answer, wrapped) = schemas.answer(returns)?;
            (Some(answer), wrapped)
        }
        (ActionKind::Query, None) => return Err("no `returns`, the type of its answer".into()),
        (ActionKind::Command, None) => (Some(ValueSchema::new(schema::done())?), false),
    };
    Ok((input, output, wrapped))
}

/// Whether scripts and clients may send it.
fn is_scriptable(kind: ActionKind, entry: &Entry, schemas: Schemas<'_>) -> bool {
    let standard_kept = entry.standard.as_deref().is_some_and(|name| {
        let group = reserved().group_of(name);
        !group.is_some_and(|group| client_may_send_standard(&standard_id(group, name)))
    });
    kind != ActionKind::Command
        || !(entry.has("not-scriptable")
            || standard_kept
            || entry.args.iter().any(|arg| schemas.is_the_persons(&arg.ty)))
}

impl Offered<'_> {
    /// Whether every client's call is asked about, on a card the person
    /// cannot relax.
    pub fn always_ask(&self) -> bool {
        always_ask(self.entry)
    }

    /// Whether what it does cannot be undone.
    pub fn destructive(&self) -> bool {
        destructive(self.entry)
    }

    /// Whether its work sends data out of the app.
    pub fn sends(&self) -> bool {
        self.entry.uses_any(&SENDING)
    }

    /// The identifiers its `uses` names that send data out, for a message.
    pub fn sending(&self) -> String {
        let sending = self.entry.uses.iter().filter(|used| SENDING.contains(&used.as_str()));
        listed(sending.map(String::as_str))
    }

    /// What a client's call of it can do. `ids` are the types that are IDs,
    /// and `sends_out` says whether the app can send data out.
    pub fn risk(&self, ids: &BTreeSet<&str>, sends_out: bool) -> Risk {
        let carries_out = sends_out && !self.entry.has("local") && self.input.carries_data(ids);
        match self.kind {
            ActionKind::Prompt => Risk::Read,
            ActionKind::Query => {
                let asked = self.entry.has("sensitive") || self.group.owner == Owner::Document;
                let own = if asked { Risk::Sensitive } else { Risk::Read };
                if carries_out { own.at_least(Risk::Change) } else { own }
            }
            ActionKind::Command if self.destructive() => Risk::Destructive,
            ActionKind::Command if self.entry.has("confirm") => Risk::Confirm,
            ActionKind::Command if self.entry.has("view") && !self.sends() && !carries_out => {
                Risk::View
            }
            ActionKind::Command => Risk::Change,
        }
    }

    /// The Fluent ID of its label.
    fn label(&self) -> String {
        let (prefix, key) = (&self.group.prefix, self.key);
        if let Some(name) = &self.entry.standard
            && let Some(group) = reserved().group_of(name)
        {
            return format!("{STANDARD_LABEL}{}", standard_id(group, name));
        }
        match self.kind {
            ActionKind::Command => {
                self.entry.message.clone().unwrap_or_else(|| format!("{prefix}-{key}"))
            }
            ActionKind::Query => format!("{prefix}-query-{key}"),
            ActionKind::Prompt => format!("{prefix}-prompt-{key}"),
        }
    }

    /// Its icon: the one the app names, or the standard command's.
    fn icon(&self) -> Option<&str> {
        let of_standard = || {
            let standard = self.entry.standard.as_deref()?;
            STANDARD_ICONS.iter().find(|(name, _)| *name == standard).map(|(_, icon)| *icon)
        };
        self.entry.icon.as_deref().or_else(of_standard)
    }

    /// Its entry in the manifest's list.
    pub fn json(&self, ids: &BTreeSet<&str>, sends_out: bool) -> Value {
        let owner = match self.group.owner {
            Owner::Model => "model",
            Owner::Component => "component",
            Owner::Document => "document",
        };
        let mut action = json!({
            "id": self.id,
            "kind": self.kind.word(),
            "owner": owner,
            "name": self.name,
            "label": self.label(),
            "input_schema": self.input.json(),
            "risk": self.risk(ids, sends_out).word(),
            "scriptable": self.scriptable,
        });
        let texts = [
            ("description", self.entry.description.as_deref().map(one_line)),
            ("icon", self.icon().map(str::to_owned)),
        ];
        for (key, text) in texts {
            if let Some(text) = text {
                action[key] = text.into();
            }
        }
        if let Some(output) = &self.output {
            action["output_schema"] = output.json().clone();
        }
        let marks = [
            ("always_ask", self.always_ask()),
            ("long", self.entry.has("long")),
            ("local", self.entry.has("local")),
            ("idempotent", self.entry.value.is_some()),
            ("output_wrapped", self.output_wrapped),
        ];
        for (key, _) in marks.into_iter().filter(|(_, holds)| *holds) {
            action[key] = true.into();
        }
        if !self.entry.uses.is_empty() {
            action["uses"] = self.entry.uses.clone().into();
        }
        let choices = self.choices();
        if !choices.is_empty() {
            action["choices"] = Value::Object(choices);
        }
        if self.entry.has("bridge") {
            action["bridge"] = json!([]);
        }
        action
    }

    /// The query that lists what an argument may be, by the argument.
    fn choices(&self) -> Map<String, Value> {
        let named = self.entry.args.iter().filter_map(|arg| {
            let query = arg.choices.as_ref()?;
            Some((arg.name.clone(), format!("{}.{query}", self.group.prefix).into()))
        });
        named.collect()
    }
}

/// Whether every client's call of `entry` is asked about: it says so, or
/// its work reaches what the person is always asked about.
pub(super) fn always_ask(entry: &Entry) -> bool {
    entry.has("always-ask") || entry.uses_any(&ALWAYS_ASKED)
}

/// Whether what `entry` does cannot be undone. Revert loses the work that
/// was not saved, whatever its marks say.
pub(super) fn destructive(entry: &Entry) -> bool {
    entry.has("destructive") || entry.standard.as_deref() == Some("Revert")
}

/// A standard command's group and name as DukUI's messages have them, such
/// as `edit-delete`.
fn standard_id(group: &str, name: &str) -> String {
    let mut words = format!("{group}-");
    for letter in name.chars() {
        if letter.is_ascii_uppercase() && !words.ends_with('-') {
            words.push('-');
        }
        words.push(letter.to_ascii_lowercase());
    }
    words
}

/// Names in a sentence, each in backquotes: `` `a`, `b` ``.
pub(super) fn listed<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}
