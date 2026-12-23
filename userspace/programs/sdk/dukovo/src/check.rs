// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo check`: what a run of an app does not show.
//!
//! It is done in two parts. [`of_project`] reads the project alone:
//! `bundle.toml`, `Cargo.toml`, what the `commands/` folder offers (two
//! commands with one prefix, a shortcut used twice, as dukui-commands(5)
//! lists under THE BUNDLE BUILD) and the words a person sees. [`of_program`]
//! reads the built program too: a permission the code uses that
//! `bundle.toml` does not ask for, and a command of the last packed version
//! that is gone or takes something else while the major version is the
//! same. An [`Level::Error`] keeps `dukovo pack` from packing; advice does
//! not.
//!
//! What a macro already refuses at compile time is not checked again: `t!`
//! holds that a message is in the English files and is given its arguments.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use app_build::bundle::{self, Bundle, Kind};
use app_build::cargo::Profile;
use app_build::facts::{self, Facts, Use};
use app_build::project::{self, Defaults, Project};
use app_build::{Context, Error, Result, stage};
use dkv::actions::{Severity, breaking_allowed};
use serde_json::{Value, json};

use crate::Env;
use crate::advice::Place;
use crate::cli::{Command, Given, Group, flag};
use crate::outside;
use crate::say::Tone;
use crate::work;

/// The most source files that are read for places, and the biggest of them:
/// more than any app has, so that a folder cannot take all of the memory.
const SOURCES_MAX: usize = 10_000;
const SOURCE_MAX: u64 = outside::SOURCE_MOST;
/// How deep folders of source are read.
const DEPTH_MAX: usize = 32;
/// Far more than a manifest made of a project holds.
pub const MANIFEST_MOST: u64 = dkv::signed::MANIFEST_MAX;
/// The most findings shown: after a few hundred the next fix is the first.
const FINDINGS_MAX: usize = 500;
/// The longest line of code shown beside a place.
const SNIPPET_MAX: usize = 100;

/// Where in `builds`, the folder of builds for Dukovo, the manifest is of the
/// version last packed of the app `id`: the apps of a workspace share the
/// folder.
pub fn packed(builds: &Path, id: &str) -> PathBuf {
    builds.join("packed").join(format!("{id}.json"))
}

/// The publisher and the license of an app that says neither.
const PUBLISHER: &str = "Unnamed developer";
const LICENSE: &str = "LicenseRef-Proprietary";

/// `dukovo check`.
pub const CHECK: Command = Command {
    name: "check",
    group: Some(Group::LookCloser),
    operands: "",
    brief: "what a compiler cannot see",
    help: "Reads the project and builds it, and says what is wrong or could be better:\n\
           a permission the code uses and bundle.toml does not ask for, a command that\n\
           the last packed version had and this one lacks, a shortcut used twice, words\n\
           that are not translated. Errors end it with 1; advice does not.",
    flags: &[
        flag("fix", None, "change what has one sure change"),
        flag("sarif", Some("FILE"), "also write the findings as SARIF 2.1.0"),
    ],
    words: &[],
    run: Some(check),
};

/// How much a finding matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The app is not packed with it.
    Error,
    /// The developer may want it otherwise.
    Advice,
}

impl Level {
    const fn word(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Advice => "advice",
        }
    }
}

/// A change `--fix` makes: a word of one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// The file, below the project's folder.
    pub file: PathBuf,
    /// The line, from 1.
    pub line: usize,
    /// What is there.
    pub from: String,
    /// What is put there.
    pub to: String,
}

/// One thing there is to say of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Whether it keeps the app from being packed.
    pub level: Level,
    /// The name of the rule.
    pub rule: &'static str,
    /// What is wrong.
    pub message: String,
    /// Where, if it is in one place.
    pub place: Option<Place>,
    /// The column of that place, from 1, when it is known.
    pub column: Option<usize>,
    /// The line of code there.
    pub code: Option<String>,
    /// What to do about it.
    pub fix: Option<String>,
    /// The change `--fix` makes, when there is one sure one.
    pub edit: Option<Edit>,
}

impl Finding {
    fn new(level: Level, rule: &'static str, message: impl Into<String>) -> Finding {
        Finding {
            level,
            rule,
            message: message.into(),
            place: None,
            column: None,
            code: None,
            fix: None,
            edit: None,
        }
    }

    fn at(mut self, place: Place) -> Finding {
        self.place = Some(place);
        self
    }

    /// The finding at `spot`, with the code and column there.
    fn found_at(mut self, spot: Spot) -> Finding {
        self.column = spot.column;
        self.code = spot.code;
        self.at(spot.place)
    }

    fn fixed_by(mut self, fix: impl Into<String>) -> Finding {
        self.fix = Some(fix.into());
        self
    }

    /// The finding as `--json` writes it.
    fn object(&self) -> Value {
        let place = self.place.as_ref();
        json!({
            "kind": "finding",
            "level": self.level.word(),
            "rule": self.rule,
            "text": self.message,
            "file": place.map(|p| &p.file),
            "line": place.map(|p| p.line),
            "column": self.column,
            "fix": self.fix,
        })
    }
}

/// What the manifest says of an app that does not say it.
#[must_use]
pub fn defaults() -> Defaults {
    Defaults { publisher: PUBLISHER.into(), license: LICENSE.into(), summary: None }
}

/// What reading a project found.
#[derive(Debug)]
pub struct Read {
    /// The findings.
    pub findings: Vec<Finding>,
    /// The project, unless a finding keeps it from being read.
    pub project: Option<Project>,
    /// Its manifest with what it offers, when it can be made.
    pub manifest: Option<String>,
}

/// Reads the project in `folder` and says what is wrong with it.
///
/// # Errors
///
/// If a file cannot be read. What is wrong with a file is a finding.
pub fn of_project(folder: &Path) -> Result<Read> {
    let mut read = Read { findings: Vec::new(), project: None, manifest: None };
    let path = folder.join(bundle::FILE);
    // One byte more than is allowed is read, so that the reader says a larger
    // file is one.
    let text = outside::read(&path, bundle::FILE_MAX as u64 + 1)?;
    if let Err(problem) = Bundle::parse(&text) {
        let spot = spot_in(&text, Path::new(bundle::FILE), problem.line);
        let mut finding =
            Finding::new(Level::Error, "bundle", problem.message.clone()).found_at(spot);
        if let Some(suggestion) = &problem.suggestion {
            finding = finding.fixed_by(format!("Did you mean `{}`?", suggestion.meant));
            finding.edit = Some(Edit {
                file: bundle::FILE.into(),
                line: problem.line,
                from: suggestion.written.clone(),
                to: suggestion.meant.clone(),
            });
        }
        read.findings.push(finding);
        return Ok(read);
    }
    let project = match Project::read(folder) {
        Ok(project) => project,
        Err(error) => {
            read.findings.push(refused("project", &error));
            return Ok(read);
        }
    };
    match project.manifest(&defaults()) {
        Ok(manifest) => {
            let actions = stage::add_actions(folder, &manifest, &project.bundle.actions, &[])?;
            read.findings.extend(actions.findings.iter().map(of_actions));
            read.manifest = Some(actions.manifest);
        }
        Err(error) => read.findings.push(refused("manifest", &error)),
    }
    words(&project, &mut read.findings)?;
    read.findings.truncate(FINDINGS_MAX);
    read.project = Some(project);
    Ok(read)
}

fn refused(rule: &'static str, error: &Error) -> Finding {
    let mut finding = Finding::new(Level::Error, rule, error.message.clone());
    finding.fix.clone_from(&error.hint);
    finding
}

fn of_actions(finding: &dkv::actions::Finding) -> Finding {
    let level = match finding.severity {
        Severity::Refuses => Level::Error,
        Severity::Warns | Severity::Suggests => Level::Advice,
    };
    Finding::new(level, finding.rule, finding.message.clone())
}

/// A place in the code, with what stands there.
struct Spot {
    place: Place,
    column: Option<usize>,
    code: Option<String>,
}

/// Line `line` of the file `name`, whose text is `text`.
fn spot_in(text: &str, name: &Path, line: usize) -> Spot {
    let code = text.lines().nth(line.saturating_sub(1)).map(snippet);
    Spot { place: Place::new(name, line), column: None, code }
}

/// A line of code as it is shown: trimmed, cut and with no control
/// characters.
fn snippet(line: &str) -> String {
    line.trim().chars().filter(|c| !c.is_control()).take(SNIPPET_MAX).collect()
}

/// A file of the project's source, below the project's folder, and its
/// text.
struct Source {
    file: PathBuf,
    text: String,
}

/// The Rust files of the app's `src/`, in the order of their paths. Links
/// are not followed.
fn sources(folder: &Path) -> Result<Vec<Source>> {
    let mut found = Vec::new();
    let mut pending = vec![(folder.join("src"), 0)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries {
            let entry = entry.context(|| format!("reading {}", dir.display()))?;
            let path = entry.path();
            let kind = entry.file_type().context(|| format!("reading {}", path.display()))?;
            if kind.is_dir() && depth < DEPTH_MAX {
                pending.push((path, depth + 1));
                continue;
            }
            let is_rust = path.extension().is_some_and(|extension| extension == "rs");
            let small = entry.metadata().is_ok_and(|meta| meta.len() <= SOURCE_MAX);
            if !kind.is_file() || !is_rust || !small || found.len() == SOURCES_MAX {
                continue;
            }
            // A file that is not text is not Rust, which the build says.
            let Ok(text) = outside::read(&path, SOURCE_MAX) else { continue };
            let file = path.strip_prefix(folder).map_or_else(|_| path.clone(), Path::to_path_buf);
            found.push(Source { file, text });
        }
    }
    found.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(found)
}

/// The first line of the sources that has one of `calls` and is no comment.
fn first_of(sources: &[Source], calls: &[&str]) -> Option<Spot> {
    sources.iter().find_map(|source| {
        source.text.lines().enumerate().find_map(|(number, line)| {
            if line.trim_start().starts_with("//") {
                return None;
            }
            let at = calls.iter().find_map(|call| line.find(call))?;
            Some(Spot {
                place: Place::new(&source.file, number + 1),
                column: Some(line[..at].chars().count() + 1),
                code: Some(snippet(line)),
            })
        })
    })
}

/// How a source file writes what needs a permission.
const fn calls(used: Use) -> &'static [&'static str] {
    match used {
        Use::Notifications => &[".notify("],
        Use::NetworkOutbound => {
            &["TcpStream::connect", "UdpSocket::bind", "outbound(", ".send_to("]
        }
        Use::NetworkListen => &["TcpListener::bind"],
    }
}

/// What the person may see that no translation has: literal words the code
/// shows, and messages that some language does not translate or gives other
/// arguments than English.
fn words(project: &Project, findings: &mut Vec<Finding>) -> Result<()> {
    for source in sources(&project.folder)? {
        literals(&source, findings);
    }
    let messages = match project::messages(&project.folder) {
        Ok(messages) => messages,
        Err(error) => {
            findings.push(refused("words", &error));
            return Ok(());
        }
    };
    let place = |message: &project::Message| {
        let file = message.file.strip_prefix(&project.folder).unwrap_or(&message.file);
        Place::new(file, message.line)
    };
    let english: BTreeMap<&str, &project::Message> =
        messages.iter().filter(|m| m.language == "en-US").map(|m| (m.id.as_str(), m)).collect();
    let translated: BTreeSet<&str> =
        messages.iter().filter(|m| m.language != "en-US").map(|m| m.id.as_str()).collect();
    let languages = messages.iter().any(|m| m.language != "en-US");
    for message in messages.iter().filter(|m| m.language != "en-US") {
        let Some(original) = english.get(message.id.as_str()) else { continue };
        for name in message.variables.difference(&original.variables) {
            findings.push(
                Finding::new(
                    Level::Error,
                    "words",
                    format!(
                        "the {} message `{}` asks for `{name}`, which the English one is not given",
                        message.language, message.id
                    ),
                )
                .at(place(message)),
            );
        }
    }
    for (id, message) in &english {
        if languages && !translated.contains(id) {
            findings.push(
                Finding::new(Level::Advice, "words", format!("no language translates `{id}`"))
                    .at(place(message)),
            );
        }
    }
    Ok(())
}

/// Advice for each literal with letters that is shown as data, and so is
/// never translated.
fn literals(source: &Source, findings: &mut Vec<Finding>) {
    const SHOWN: [&str; 3] = ["Text::data(\"", "text(String::from(\"", "text(format!(\""];
    for (number, line) in source.text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for start in SHOWN {
            let Some(at) = line.find(start) else { continue };
            let literal = &line[at + start.len()..];
            let literal = literal.split('"').next().unwrap_or_default();
            if !has_words(literal) {
                continue;
            }
            let spot = Spot {
                place: Place::new(&source.file, number + 1),
                column: Some(line[..at].chars().count() + 1),
                code: Some(snippet(line)),
            };
            let finding = Finding::new(
                Level::Advice,
                "words",
                "these words are never translated, as they are not a message",
            )
            .found_at(spot)
            .fixed_by("Put them in i18n/en-US/main.ftl and show them with t!(\"ID\").");
            findings.push(finding);
        }
    }
}

/// Whether `literal` has letters outside what `format!` fills in.
fn has_words(literal: &str) -> bool {
    let mut depth = 0_u32;
    literal.chars().any(|c| {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => return depth == 0 && c.is_alphabetic(),
        }
        false
    })
}

/// What the built program at `program` shows of the app, beyond the
/// project: the permissions it uses and, against `previous`, the manifest of
/// the last packed version, the commands it takes away.
///
/// # Errors
///
/// If a file cannot be read.
pub fn of_program(
    read: &Read,
    program: Option<&Path>,
    previous: Option<&str>,
) -> Result<Vec<Finding>> {
    let Some(project) = &read.project else { return Ok(Vec::new()) };
    let mut findings = Vec::new();
    if let Some(program) = program {
        let facts = facts::read(program)?;
        permissions(project, &facts, &sources(&project.folder)?, &mut findings);
        recorded(project, &facts, &mut findings)?;
    }
    if let (Some(previous), Some(now)) = (previous, &read.manifest) {
        taken_away(previous, now, &mut findings);
    }
    findings.truncate(FINDINGS_MAX);
    Ok(findings)
}

/// A finding for each permission the code uses and `bundle.toml` does not
/// ask for. A program stripped of its names is read in its sources.
fn permissions(project: &Project, facts: &Facts, sources: &[Source], findings: &mut Vec<Finding>) {
    for used in [Use::Notifications, Use::NetworkOutbound, Use::NetworkListen] {
        let place = first_of(sources, calls(used));
        let is_used = if facts.named { facts.uses.contains(&used) } else { place.is_some() };
        let name = used.permission();
        if !is_used || project.bundle.permissions.contains_key(name) {
            continue;
        }
        let mut finding = Finding::new(
            Level::Error,
            "permissions",
            format!("the code {}, and bundle.toml does not ask for it", used.says()),
        )
        .fixed_by(format!(
            "Add it with the reason people will read:\n\
             dukovo permissions add {name} --why \"WHY THE APP NEEDS IT\""
        ));
        if let Some(spot) = place {
            finding = finding.found_at(spot);
        }
        findings.push(finding);
    }
}

/// Advice for each command of the app's own code that its commands folder,
/// which the tests write, does not have.
fn recorded(project: &Project, facts: &Facts, findings: &mut Vec<Finding>) -> Result<()> {
    let Some(cargo) = &project.cargo else { return Ok(()) };
    let known = folder_ids(&project.folder)?;
    for (package, id) in &facts.commands {
        if package == &cargo.name && !known.contains(id.as_str()) {
            findings.push(
                Finding::new(
                    Level::Advice,
                    "commands",
                    format!("the command `{id}` is not in the commands folder"),
                )
                .fixed_by("`dukovo test` writes what the code declares."),
            );
        }
    }
    Ok(())
}

/// The IDs of the commands the app's `commands/` folder records, whether or
/// not the manifest offers them: a private one is there and not offered.
fn folder_ids(folder: &Path) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    let commands = folder.join(dkv::actions::COMMANDS);
    let Ok(entries) = std::fs::read_dir(&commands) else { return Ok(ids) };
    for entry in entries.take(SOURCES_MAX) {
        let path = entry.context(|| format!("reading {}", commands.display()))?.path();
        let small = path.metadata().is_ok_and(|meta| meta.len() <= SOURCE_MAX);
        if path.extension().is_none_or(|extension| extension != "toml") || !small {
            continue;
        }
        // A file that is no TOML is a finding of the actions'.
        let Ok(text) = outside::read(&path, SOURCE_MAX) else { continue };
        let Ok(table) = text.parse::<toml::Table>() else { continue };
        let prefix = table.get("prefix").and_then(toml::Value::as_str);
        let listed = table.get("commands").and_then(toml::Value::as_table);
        if let (Some(prefix), Some(listed)) = (prefix, listed) {
            ids.extend(listed.keys().map(|name| format!("{prefix}.{name}")));
        }
    }
    Ok(ids)
}

/// The commands of a manifest's `actions`, by their IDs, with the schema of
/// their arguments.
fn ids(manifest: &str) -> BTreeMap<String, Value> {
    let manifest: Value = serde_json::from_str(manifest).unwrap_or_default();
    let version = manifest.pointer("/actions/list").and_then(Value::as_array);
    version
        .into_iter()
        .flatten()
        .filter_map(|action| {
            let id = action.get("id")?.as_str()?.to_string();
            Some((id, action.get("input_schema").cloned().unwrap_or_default()))
        })
        .collect()
}

/// The `version` of a manifest.
fn version_of(manifest: &str) -> String {
    let manifest: Value = serde_json::from_str(manifest).unwrap_or_default();
    manifest.get("version").and_then(Value::as_str).unwrap_or_default().to_string()
}

/// A finding for each command of `before` that `now` lacks or takes less
/// than before, unless the version says that may be.
fn taken_away(before: &str, now: &str, findings: &mut Vec<Finding>) {
    let (released, version) = (version_of(before), version_of(now));
    if breaking_allowed(&released, &version) {
        return;
    }
    let current = ids(now);
    for (id, schema) in ids(before) {
        let how = match current.get(&id) {
            None => "is gone".to_string(),
            Some(now) => match less(&schema, now) {
                Some(how) => how,
                None => continue,
            },
        };
        findings.push(
            Finding::new(
                Level::Error,
                "commands",
                format!(
                    "the command `{id}`, which version {released} had, {how}; scripts and \
                     shortcuts that use it would stop"
                ),
            )
            .fixed_by("Keep it, or give the app a new major version."),
        );
    }
}

/// How the arguments of `now` take less than those of `before`, if they do.
fn less(before: &Value, now: &Value) -> Option<String> {
    let properties = |schema: &Value| {
        let found = schema.get("properties").and_then(Value::as_object);
        found.cloned().unwrap_or_default()
    };
    let required = |schema: &Value| -> BTreeSet<String> {
        let list = schema.get("required").and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
    };
    let (old, new) = (properties(before), properties(now));
    for (name, schema) in &old {
        match new.get(name) {
            None => return Some(format!("no longer takes `{name}`")),
            Some(other) if shape(other) != shape(schema) => {
                return Some(format!("takes something else as `{name}`"));
            }
            Some(_) => {}
        }
    }
    if let Some(name) = required(now).difference(&required(before)).next() {
        return Some(format!("needs `{name}`, which it did not"));
    }
    let definitions = |schema: &Value| {
        schema.get("$defs").and_then(Value::as_object).cloned().unwrap_or_default()
    };
    let new = definitions(now);
    for (name, schema) in definitions(before) {
        if new.get(&name).is_some_and(|other| shape(other) != shape(&schema)) {
            return Some(format!("takes something else as `{name}`"));
        }
    }
    None
}

/// `schema` without what only describes it.
fn shape(schema: &Value) -> Value {
    match schema {
        Value::Object(object) => object
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "description" | "title"))
            .map(|(key, value)| (key.clone(), shape(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Value::Array(items) => Value::Array(items.iter().map(shape).collect()),
        other => other.clone(),
    }
}

/// How many of `findings` are errors.
#[must_use]
pub fn errors(findings: &[Finding]) -> usize {
    findings.iter().filter(|finding| finding.level == Level::Error).count()
}

/// Says each finding.
pub fn print(env: &Env, findings: &[Finding]) {
    for finding in findings {
        env.say.object(&finding.object());
        env.say.lines(&shown(env, finding));
    }
}

/// A finding as a person reads it.
fn shown(env: &Env, finding: &Finding) -> String {
    let tone = match finding.level {
        Level::Error => Tone::Bad,
        Level::Advice => Tone::Notice,
    };
    let mut text = format!("{}: {}", env.say.tone(tone, finding.level.word()), finding.message);
    if let Some(place) = &finding.place {
        let at = format!("{}:{}", place.file, place.line);
        text.push_str(&format!("\n  {}", env.say.tone(Tone::Place, &at)));
        if let Some(code) = &finding.code {
            text.push_str(&format!("    {code}"));
        }
    }
    for line in finding.fix.iter().flat_map(|fix| fix.lines()) {
        text.push_str(&format!("\n  {line}"));
    }
    text
}

/// The findings as a SARIF 2.1.0 log.
fn sarif(findings: &[Finding]) -> Value {
    let results: Vec<Value> = findings
        .iter()
        .map(|finding| {
            let mut result = json!({
                "ruleId": finding.rule,
                "level": match finding.level { Level::Error => "error", Level::Advice => "note" },
                "message": { "text": finding.message },
            });
            if let Some(place) = &finding.place {
                let mut region = json!({ "startLine": place.line });
                if let Some(column) = finding.column {
                    region["startColumn"] = column.into();
                }
                result["locations"] = json!([{ "physicalLocation": {
                    // SARIF names a file by a URI, with `/` on every system.
                    "artifactLocation": { "uri": place.file },
                    "region": region,
                }}]);
            }
            result
        })
        .collect();
    let rules: BTreeSet<&str> = findings.iter().map(|finding| finding.rule).collect();
    let rules: Vec<Value> = rules.into_iter().map(|id| json!({ "id": id })).collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "dukovo", "rules": rules } },
            "results": results,
        }],
    })
}

/// Makes the sure changes of `findings` in the project in `folder`, and
/// gives how many.
fn apply(folder: &Path, findings: &[Finding]) -> Result<usize> {
    let mut made = 0;
    for edit in findings.iter().filter_map(|finding| finding.edit.as_ref()) {
        let path = folder.join(&edit.file);
        let text = outside::read(&path, SOURCE_MAX)?;
        let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
        let Some(line) = lines.get_mut(edit.line.saturating_sub(1)) else { continue };
        if !line.contains(&edit.from) {
            continue;
        }
        *line = line.replacen(&edit.from, &edit.to, 1);
        outside::replace(&path, lines.concat().as_bytes())?;
        made += 1;
    }
    Ok(made)
}

/// The most fixes made in one run, each found once the one before it was
/// made: a file of nothing but typos is not mended for ever.
const FIXES_MAX: usize = 32;

/// `dukovo check`.
fn check(env: &Env, given: &Given) -> Result<()> {
    let folder = work::app_folder(env)?;
    let mut read = of_project(&folder)?;
    if given.has("fix") {
        let mut made = 0;
        while made < FIXES_MAX && apply(&folder, &read.findings)? > 0 {
            made += 1;
            read = of_project(&folder)?;
        }
        if made > 0 {
            env.say.done("fixed", &format!("{made} in {}", bundle::FILE));
        }
    }
    let mut findings = read.findings.clone();
    let built = read.project.as_ref().filter(|project| project.bundle.kind != Kind::Files);
    if let Some(project) = built.filter(|_| errors(&findings) == 0) {
        let ready = work::ready(env)?;
        let program = ready.cargo().build(Profile::Run, &|news| env.say.done("moved", news))?;
        let last = packed(&ready.cargo().folder(), &project.bundle.id);
        let previous = outside::read(&last, MANIFEST_MOST).ok();
        findings.extend(of_program(&read, Some(&program), previous.as_deref())?);
    }
    print(env, &findings);
    if let Some(file) = given.value("sarif") {
        let path = env.here.join(file);
        let log = format!("{:#}\n", sarif(&findings));
        std::fs::write(&path, log).context(|| format!("writing {}", path.display()))?;
    }
    let wrong = errors(&findings);
    if wrong > 0 {
        return Err(Error::new(format!("{wrong} to fix before the app can be packed")));
    }
    let advice = findings.len();
    let text = if advice == 0 {
        "nothing to fix".to_string()
    } else {
        format!("no errors, {advice} to think about")
    };
    env.say.news(Tone::Good, "checked", &text, &[("advice", json!(advice))]);
    Ok(())
}

#[cfg(test)]
mod tests;
