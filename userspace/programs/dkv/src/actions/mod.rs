// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `actions` section of a manifest from an app's commands folder
//! (manifest.json(5), dukui-commands(5), ADR 1044), and what the build
//! checks on the way.
//!
//! [`section`] reads `commands/` and `skills/` in an app's folder and gives
//! the section with a list of [`Finding`]s: each names the command, the rule
//! and what to do, and one that refuses stops the build. The folder is the
//! same in every language, so nothing of DukUI is here but the names it
//! keeps. The section goes into the manifest before the bundle is signed,
//! and the manifest's own reader holds it to the same rules again, on this
//! machine and on the one that installs it.
//!
//! When a build says less or more than expected, look at the folder's TOML
//! first: of the app's code this module reads only whether it derives
//! `Commands`, and only while the folder has no file.

mod checks;
mod compare;
mod folder;
pub mod kept;
mod offered;
mod records;
mod schema;
#[path = "../../../dukui/interface/shortcut.rs"]
mod shortcut;
mod skills;
pub mod sockets;
mod unrecorded;

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

use manifest::bundle::Manifest;
use manifest::bundle::actions::{APP_DESCRIPTION_MAX, ActionKind, AppKind};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use self::compare::Released;
use self::folder::Folder;
use self::offered::Offered;
use self::schema::Schemas;

pub use self::compare::{RELEASED, RELEASED_VERSION, breaking_allowed};
pub use self::folder::digest;

/// The commands folder's name in an app's.
pub const COMMANDS: &str = "commands";

/// How much a finding matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The bundle is not built.
    Refuses,
    /// It is, and the author is told.
    Warns,
    /// The author may want it otherwise.
    Suggests,
}

/// One thing the build has to say of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Whether it stops the build.
    pub severity: Severity,
    /// The rule's name, which dukui-commands(5) lists.
    pub rule: &'static str,
    /// What breaks it, and what to do.
    pub message: String,
}

impl Finding {
    fn refuses(rule: &'static str, message: String) -> Finding {
        Finding { severity: Severity::Refuses, rule, message }
    }

    fn warns(rule: &'static str, message: String) -> Finding {
        Finding { severity: Severity::Warns, rule, message }
    }

    fn suggests(rule: &'static str, message: String) -> Finding {
        Finding { severity: Severity::Suggests, rule, message }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Refuses => "error",
            Severity::Warns => "warning",
            Severity::Suggests => "note",
        };
        write!(f, "{severity}[{}]: {}", self.rule, self.message)
    }
}

/// Findings in the order they were made, each once: two of a test's
/// records may say the same.
#[derive(Debug, Default)]
struct Findings(Vec<Finding>);

impl Findings {
    fn push(&mut self, finding: Finding) {
        if !self.0.contains(&finding) {
            self.0.push(finding);
        }
    }
}

/// What an app's `[actions]` table says, in `bundle.toml` or a port's
/// recipe: what no command does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Declared {
    /// What the app offers, in its own words.
    pub description: Option<String>,
    /// The kinds of app it is.
    pub kinds: Vec<String>,
    /// The programs of the bundle that act as AI clients.
    pub client: Vec<String>,
}

/// What [`section`] made.
#[derive(Debug, Default)]
pub struct Section {
    /// The manifest's `actions`; none for an app that offers clients nothing
    /// and is none itself, or that was refused.
    pub actions: Option<Value>,
    /// What there is to say of the app.
    pub findings: Vec<Finding>,
}

impl Section {
    /// Whether a finding stops the build.
    #[must_use]
    pub fn is_refused(&self) -> bool {
        self.findings.iter().any(|finding| finding.severity == Severity::Refuses)
    }
}

/// Makes the `actions` section of the app whose folder is `app`.
///
/// `manifest` is the app's manifest without the section: its ID, short name,
/// version, permissions and commands are read. `declared` is the app's own
/// `[actions]` table, and `libraries` the folders of the libraries it is
/// built with that hold a commands folder, each with the library's name.
///
/// # Errors
///
/// If a file cannot be read from the disk. What is wrong with a file is a
/// finding.
pub fn section(
    app: &Path,
    manifest: &Manifest,
    declared: &Declared,
    libraries: &[(&str, &Path)],
) -> Result<Section, String> {
    let mut findings = Findings::default();
    let commands = app.join(COMMANDS);
    let released = Released::read(&commands, COMMANDS, &mut findings)?.unwrap_or_default();
    let mut folders = vec![Folder::read(&commands, COMMANDS, &mut findings)?];
    for (name, dir) in libraries {
        let shown = format!("{name}/{COMMANDS}");
        folders.push(Folder::read(&dir.join(COMMANDS), &shown, &mut findings)?);
    }
    let types = folders.iter().flat_map(|folder| folder.types.clone()).collect();
    let schemas = Schemas { types: &types };
    checks::marks(&folders, schemas, &released.prefixes(), &mut findings);
    let described = declared_words(manifest, declared, &mut findings);

    let short = manifest.short_name().unwrap_or_default();
    let (offered, untyped) = offered::offered(&folders, schemas, short);
    for (id, why) in &untyped {
        findings.push(no_type(id, why));
    }
    if short.is_empty() && !offered.is_empty() {
        findings.push(no_short_name(&manifest.id.0));
    }
    checks::offers(&offered, short, &mut findings);
    compare::compare(&released, &manifest.version.0, &offered, schemas, &mut findings);
    let unrecorded = unrecorded::check(app, &commands, COMMANDS, &mut findings)?;
    // With no file there is nothing a test could have been run with, and
    // that warning says what to run.
    if commands.is_dir() && !unrecorded {
        let records = records::read(&commands, COMMANDS, &folders[0].digest, &mut findings)?;
        records::check(&records, &folders[0], &offered, &mut findings);
    }
    let tools = offered.iter().filter(|a| a.scriptable && a.kind != ActionKind::Prompt);
    let tools: BTreeSet<&str> = tools.map(|action| action.name.as_str()).collect();
    let skills = skills::read(app, short, &tools, &mut findings)?;

    let mut section = Section { actions: None, findings: findings.0 };
    if !section.is_refused() {
        let sends_out = sends_out(manifest, &folders, &offered);
        let mut actions = described;
        list(&mut actions, &offered, schemas, sends_out);
        if !skills.is_empty() {
            actions.insert("skills".into(), skills.into());
        }
        if !actions.is_empty() {
            actions.insert("sends_out".into(), sends_out.into());
            section.actions = Some(Value::Object(actions));
        }
    }
    Ok(section)
}

/// What is said of a command that something without a schema keeps from
/// scripts and clients.
fn no_type(id: &str, why: &str) -> Finding {
    Finding::refuses(
        "type-unknown",
        format!(
            "{id} cannot be offered to scripts and clients: it has {why}. Give it a type of \
             dukui-commands(5), or mark the command `internal`."
        ),
    )
}

/// What is said of an app whose tools have no short name to start with.
fn no_short_name(app: &str) -> Finding {
    Finding::refuses(
        "short-name",
        format!(
            "The names of the app's tools start with its short name, which is lowercase letters \
             and digits alone, and the last part of {app} is not. Add a line `short_name = \
             \"..\"` beside the app's `id`."
        ),
    )
}

/// Whether the app can send data out: its permissions let it, or the work
/// of one of its commands says it does, an internal one included. A link
/// needs no permission, so one a client can have opened counts too.
fn sends_out(manifest: &Manifest, folders: &[Folder], offered: &[Offered<'_>]) -> bool {
    let six = |used: &String| {
        used != "link.open" && manifest::bundle::actions::SENDING.contains(&used.as_str())
    };
    manifest.may_send()
        || offered.iter().any(|action| action.scriptable && action.sends())
        || folders
            .iter()
            .flat_map(|folder| &folder.groups)
            .flat_map(checks::entries)
            .any(|(_, entry)| entry.uses.iter().any(six))
}

/// What the app's `[actions]` table says, checked, as the section has it.
fn declared_words(
    manifest: &Manifest,
    declared: &Declared,
    findings: &mut Findings,
) -> Map<String, Value> {
    let mut actions = Map::new();
    if let Some(text) = &declared.description {
        let whose = manifest.id.0.as_str();
        let place = "`description` in `[actions]`";
        checks::description(whose, text, APP_DESCRIPTION_MAX, place, findings);
        actions.insert("description".into(), schema::one_line(text).into());
    }
    for kind in declared.kinds.iter().filter(|kind| !AppKind::WORDS.contains(&kind.as_str())) {
        findings.push(Finding::refuses(
            "kind-unknown",
            format!(
                "{} says that it is an app of the kind `{}`, which is none a client can ask for. \
                 The kinds are {}.",
                manifest.id.0,
                kind.escape_debug(),
                AppKind::WORDS.join(", ")
            ),
        ));
    }
    if !declared.kinds.is_empty() {
        actions.insert("kinds".into(), declared.kinds.clone().into());
    }
    if !declared.client.is_empty() {
        actions.insert("client".into(), declared.client.clone().into());
    }
    actions
}

/// Adds the list of what the app offers, and the names of the types in its
/// schemas that are IDs.
fn list(
    actions: &mut Map<String, Value>,
    offered: &[Offered<'_>],
    schemas: Schemas<'_>,
    sends_out: bool,
) {
    if offered.is_empty() {
        return;
    }
    let ids = schemas.ids();
    let named: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let list: Vec<Value> = offered.iter().map(|action| action.json(&named, sends_out)).collect();
    let used: Vec<&String> = ids
        .iter()
        .filter(|id| {
            let has = |schema: &Value| schema["$defs"].get(id.as_str()).is_some();
            list.iter().any(|action| has(&action["input_schema"]) || has(&action["output_schema"]))
        })
        .collect();
    if !used.is_empty() {
        actions.insert("ids".into(), json!(used));
    }
    actions.insert("list".into(), list.into());
}

#[cfg(test)]
mod tests;
