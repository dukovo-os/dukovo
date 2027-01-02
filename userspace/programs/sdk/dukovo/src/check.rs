// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo check`: what a run of an app does not show.
//!
//! It is done in three parts. [`of_project`] reads the project alone:
//! `bundle.toml`, `Cargo.toml`, what the `commands/` folder offers (two
//! commands with one prefix, a shortcut used twice, as dukui-commands(5)
//! lists under THE BUNDLE BUILD) and the words a person sees. [`of_program`]
//! reads the built program too: a permission the code uses that
//! `bundle.toml` does not ask for, and a command of the last packed version
//! that is gone or takes something else while the major version is the
//! same. [`closer`] is for an app that is handed out: it shows the app's
//! previews on this computer and holds what is drawn to rules, and reads what
//! the licenses of its crates ask for. An [`Level::Error`] keeps `dukovo pack` from
//! packing; advice does not.
//!
//! What a macro already refuses at compile time is not checked again: `t!`
//! holds that a message is in the English files and is given its arguments.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use app_build::bundle::{self, At, Bundle, Kind};
use app_build::cargo::Profile;
use app_build::facts::{self, Facts, Use};
use app_build::project::{self, Defaults, Project, Wrong};
use app_build::{Context, Error, Result, stage};
use dkv::actions::{Severity, breaking_allowed};
use manifest::bundle::WEB_PAGES;
use serde_json::{Value, json};

use crate::Env;
use crate::advice::Place;
use crate::cli::{Command, Given, Group, flag};
use crate::pack;
use crate::report;
use crate::say::{Tone, printable};
use crate::{outside, work};

mod allowed;
mod licenses;
mod own_settings;
mod page;
mod previews;
mod takes;
mod terminal;
mod unrecorded;
mod weight;

pub use previews::{CLOCK, Looked, NARROW};
pub use weight::{Openings, Weight, computer, grown, in_words, slower};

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
/// The longest message shown: some say what stands in a file of the app.
const MESSAGE_MAX: usize = 2000;

/// Where in `builds`, the folder of builds for Dukovo, the manifest is of the
/// version last packed of the app `id`: the apps of a workspace share the
/// folder.
pub fn packed(builds: &Path, id: &str) -> PathBuf {
    builds.join("packed").join(format!("{id}.json"))
}

/// The manifest of the version last packed of the app `id`, if there is one.
/// A record that does not read is said to be none: what it held cannot be
/// known, and the next `dukovo pack` writes it anew.
pub fn last_packed(env: &Env, builds: &Path, id: &str) -> Option<String> {
    let path = packed(builds, id);
    let text = outside::read_if_there(&path, MANIFEST_MOST);
    let read = text.map_err(|why| why.message).and_then(|text| match text {
        Some(text) => dkv::signed::parse_manifest(text.as_bytes()).map(|_| Some(text)),
        None => Ok(None),
    });
    read.unwrap_or_else(|why| {
        let what = "the record of the last version packed does not read, so this one is not \
                    compared with it";
        env.say.news(Tone::Notice, "unread", &format!("{what}: {}: {why}", path.display()), &[]);
        None
    })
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
           that are not translated. Then it shows every preview in each theme, size and\n\
           language, and says what a person could not read, reach or make out. An app\n\
           that works in a terminal must also answer --help with no display. Errors\n\
           end it with 1; advice does not. dukovo-check(7) has every rule.",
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

/// A change `--fix` makes: a word of one line, or the whole line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// The file, below the project's folder.
    pub file: PathBuf,
    /// Where in the file the key is that it is of.
    pub at: At,
    /// What is there.
    pub from: String,
    /// What is put there. A line that has nothing left goes too.
    pub to: String,
}

/// One thing there is to say of an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Whether it keeps the app from being packed.
    pub level: Level,
    /// The name of the rule.
    pub rule: Cow<'static, str>,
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
    /// Where it was seen, if a preview shows it.
    pub shows: Option<Shows>,
}

/// The previews that show what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shows {
    /// Their names.
    pub previews: Vec<String>,
    /// The names of the variants they show it in.
    pub variants: Vec<String>,
    /// Both as a sentence.
    pub words: String,
}

impl Finding {
    fn new(
        level: Level,
        rule: impl Into<Cow<'static, str>>,
        message: impl Into<String>,
    ) -> Finding {
        Finding {
            level,
            rule: rule.into(),
            message: printable(&message.into(), MESSAGE_MAX),
            place: None,
            column: None,
            code: None,
            fix: None,
            edit: None,
            shows: None,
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
            "previews": self.shows.as_ref().map(|shows| &shows.previews),
            "variants": self.shows.as_ref().map(|shows| &shows.variants),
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
    /// How many of the errors are of what the commands folder says.
    of_folder: usize,
}

impl Read {
    /// Whether there are errors, and each is of what the commands folder says,
    /// which may be of older code than the project's.
    #[must_use]
    pub fn is_of_folder_alone(&self) -> bool {
        self.of_folder > 0 && errors(&self.findings) == self.of_folder
    }
}

/// Reads the project in `folder` and says what is wrong with it.
///
/// # Errors
///
/// If a file cannot be read. What is wrong with a file is a finding.
pub fn of_project(folder: &Path) -> Result<Read> {
    let mut read = Read { findings: Vec::new(), project: None, manifest: None, of_folder: 0 };
    let path = folder.join(bundle::FILE);
    // One byte more than is allowed is read, so that the reader says a larger
    // file is one.
    let text = outside::read(&path, bundle::FILE_MAX as u64 + 1)?;
    let bundle = match Bundle::parse(&text) {
        Ok(bundle) => bundle,
        Err(problem) => {
            read.findings.push(of_problem(&text, &problem));
            return Ok(read);
        }
    };
    if let Err(error) = bundle.names_its_sdk() {
        let spot = spot_in(&text, Path::new(bundle::FILE), At::START);
        let mut finding = Finding::new(Level::Error, "bundle", error.message).found_at(spot);
        finding.fix = error.hint;
        read.findings.push(finding);
    }
    let project = match Project::of(folder, bundle) {
        Ok(project) => project,
        Err(wrong) => {
            read.findings.push(of_wrong(folder, "project", &wrong));
            return Ok(read);
        }
    };
    let findings = &mut read.findings;
    page::look(folder, findings)?;
    if project.cargo.is_some() && project.bundle.version.is_some() {
        let spot = spot_in(&text, Path::new(bundle::FILE), project.bundle.at("version"));
        let what = "the version is Cargo.toml's, and this line is not read";
        let mut finding = Finding::new(Level::Advice, "project", what)
            .found_at(spot)
            .fixed_by("Take the line away.");
        let at = project.bundle.at("version");
        let line = text.lines().nth(at.line - 1).unwrap_or_default();
        // A comment in it is somebody's, who may want it elsewhere.
        if at.column == 1 && !line.contains('#') {
            let (file, from) = (bundle::FILE.into(), line.to_string());
            finding.edit = sure(&text, Edit { file, at, from, to: String::new() });
        }
        findings.push(finding);
    }
    match project.made(&defaults()) {
        Ok(manifest) => {
            let actions = stage::add_actions(folder, &manifest, &project.bundle.actions, &[])?;
            if folder.join(dkv::actions::COMMANDS).is_dir() {
                // These two are of `bundle.toml` whatever the folder says.
                let of_folder = actions.findings.iter().filter(|finding| {
                    finding.severity == Severity::Refuses
                        && !matches!(finding.rule, "short-name" | "kind-unknown")
                });
                read.of_folder = of_folder.count();
            }
            findings.extend(actions.findings.iter().map(of_actions));
            read.manifest = Some(actions.manifest);
        }
        Err(wrongs) => {
            findings.extend(wrongs.iter().map(|wrong| of_wrong(folder, "manifest", wrong)));
        }
    }
    match stage::own_files(&project) {
        Ok(files) => {
            let manifest = read.manifest.as_ref().filter(|_| project.bundle.fonts.is_some());
            if let Some(manifest) = manifest {
                let manifest =
                    dkv::signed::parse_manifest(manifest.as_bytes()).map_err(Error::new)?;
                let wrongs = stage::wrong_fonts(&project, &manifest, &files);
                findings.extend(wrongs.iter().map(|wrong| of_wrong(folder, "fonts", wrong)));
            }
        }
        Err(wrong) => findings.push(of_wrong(folder, "files", &wrong)),
    }
    findings.extend(unanswered(&project)?);
    words(&project, findings)?;
    cut(findings);
    read.project = Some(project);
    Ok(read)
}

/// Cuts `findings` to the most that are shown, and never an error for the
/// sake of advice: what is cut would be packed.
fn cut(findings: &mut Vec<Finding>) {
    let mut room = FINDINGS_MAX.saturating_sub(errors(findings));
    findings.retain(|finding| {
        let stays = finding.level == Level::Error || room > 0;
        if finding.level == Level::Advice {
            room = room.saturating_sub(1);
        }
        stays
    });
    findings.truncate(FINDINGS_MAX);
}

/// The finding of `problem` in `bundle.toml`, whose text is `text`.
fn of_problem(text: &str, problem: &bundle::Problem) -> Finding {
    let spot = spot_in(text, Path::new(bundle::FILE), problem.at);
    let mut finding = Finding::new(Level::Error, "bundle", problem.message.clone()).found_at(spot);
    if let Some(suggestion) = &problem.suggestion {
        finding = finding.fixed_by(format!("Did you mean `{}`?", suggestion.meant));
        let edit = Edit {
            file: bundle::FILE.into(),
            at: problem.at,
            from: suggestion.written.clone(),
            to: suggestion.meant.clone(),
        };
        finding.edit = sure(text, edit);
    }
    finding
}

/// The finding of `wrong` in the project in `folder`, at its place in a file
/// of the project, or with the file's name.
fn of_wrong(folder: &Path, rule: &'static str, wrong: &Wrong) -> Finding {
    let mut finding = match wrong.at.filter(|_| wrong.file.is_relative()) {
        Some(at) => {
            // The code is shown when it can be: the place is there without.
            let text = outside::read(&folder.join(&wrong.file), SOURCE_MAX).unwrap_or_default();
            let spot = spot_in(&text, &wrong.file, at);
            Finding::new(Level::Error, rule, wrong.message.clone()).found_at(spot)
        }
        None => {
            let line = wrong.at.map_or_else(String::new, |at| format!(":{}", at.line));
            let file = Place::new(&wrong.file, 1).file;
            Finding::new(Level::Error, rule, format!("{file}{line}: {}", wrong.message))
        }
    };
    finding.fix.clone_from(&wrong.hint);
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

/// The place `at` of the file `name`, whose text is `text`.
fn spot_in(text: &str, name: &Path, at: At) -> Spot {
    let code = text.lines().nth(at.line.saturating_sub(1)).map(snippet);
    Spot { place: Place::new(name, at.line), column: Some(at.column), code }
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
/// shows, messages that some language does not translate or gives other
/// arguments than English, and two messages with one key.
fn words(project: &Project, findings: &mut Vec<Finding>) -> Result<()> {
    let sources = sources(&project.folder)?;
    for source in &sources {
        literals(source, findings);
        charts(source, findings);
    }
    let messages = match project::messages(&project.folder) {
        Ok(messages) => messages,
        Err(wrong) => {
            let finding = of_wrong(&project.folder, "words", &wrong);
            // The manifest has words of these files too, and may have said it.
            let known =
                |other: &Finding| other.place == finding.place && other.message == finding.message;
            if !findings.iter().any(known) {
                findings.push(finding);
            }
            return Ok(());
        }
    };
    let place = |message: &project::Message| Place::new(&message.file, message.at.line);
    let mut first: BTreeMap<(&str, &str), &project::Message> = BTreeMap::new();
    for message in &messages {
        let key = (message.language.as_str(), message.id.as_str());
        let Some(before) = first.get(&key) else {
            first.insert(key, message);
            continue;
        };
        let (level, but) = if before.written == message.written {
            (Level::Advice, "says the same as")
        } else {
            (Level::Error, "is another than")
        };
        let (id, file, line) = (&message.id, before.file.display(), before.at.line);
        findings.push(
            Finding::new(
                level,
                "words",
                format!("this `{id}` {but} the one at {file}:{line}, and only one of them shows"),
            )
            .at(place(message))
            .fixed_by("Take one of them away, or give it a key of its own."),
        );
    }
    let english: BTreeMap<&str, &project::Message> =
        messages.iter().filter(|m| m.language == "en-US").map(|m| (m.id.as_str(), m)).collect();
    // Whether a command records how to take it back shows only as it runs, so
    // an app that records it anywhere is left to its author.
    if first_of(&sources, &["cx.undo("]).is_none() {
        destructive(&project.folder, &english, findings)?;
    }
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
    let mut lines = source.text.lines().enumerate().peekable();
    while let Some((number, line)) = lines.next() {
        // What a module of tests at a file's end writes, no person sees.
        let tests = |(_, next): &(usize, &str)| next.starts_with("mod ") && next.ends_with('{');
        if line == "#[cfg(test)]" && lines.peek().is_some_and(tests) {
            break;
        }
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

/// Advice for each chart that the author gives no words: what the reader
/// makes of its numbers says nothing about what they are of. A chart that
/// another function describes is told too, as the source alone is read.
fn charts(source: &Source, findings: &mut Vec<Finding>) {
    let mut from = 0;
    while let Some(found) = source.text[from..].find("chart![") {
        let at = from + found;
        from = at + "chart![".len();
        let line_start = source.text[..at].rfind('\n').map_or(0, |end| end + 1);
        let before = &source.text[line_start..at];
        if before.trim_start().starts_with("//")
            || before.ends_with(|c: char| c.is_alphanumeric() || c == '_')
            || chain(&source.text[at..]).contains(".describe(")
            || bound(before).is_some_and(|name| is_described(&source.text[at..], name))
        {
            continue;
        }
        let spot = Spot {
            place: Place::new(&source.file, source.text[..at].matches('\n').count() + 1),
            column: Some(before.chars().count() + 1),
            code: Some(snippet(source.text[line_start..].lines().next().unwrap_or_default())),
        };
        let finding = Finding::new(
            Level::Advice,
            "chart-words",
            "a screen reader reads this chart's numbers, and nothing says what they are of",
        )
        .found_at(spot)
        .fixed_by("Say what it shows: .describe(t!(\"ID\")).");
        findings.push(finding);
    }
}

/// The name that `before`, the code ahead of a value on its line, gives it.
fn bound(before: &str) -> Option<&str> {
    let name = before.trim().strip_prefix("let ")?.strip_suffix('=')?.trim();
    Some(name.strip_prefix("mut ").unwrap_or(name))
}

/// Whether `code` describes the chart it calls `name`, also after other
/// methods.
fn is_described(code: &str, name: &str) -> bool {
    let is_of_name = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(name).any(|(at, _)| {
        !code[..at].ends_with(is_of_name)
            && code[at + name.len()..].trim_start().starts_with('.')
            && chain(&code[at..]).contains(".describe(")
    })
}

/// The value or macro call that `code` begins with and the methods called on
/// it. A bracket in a string or a comment counts too, which no chart's words have
/// by themselves.
fn chain(code: &str) -> &str {
    let mut depth = 0_u32;
    for (at, c) in code.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                let Some(less) = depth.checked_sub(1) else { return &code[..at] };
                depth = less;
                if depth == 0 && !past_comments(&code[at + 1..]).starts_with(['.', '(', '[']) {
                    return &code[..=at];
                }
            }
            _ => {}
        }
    }
    code
}

/// `code` from its first character that is neither space nor in a line's
/// comment.
fn past_comments(code: &str) -> &str {
    let mut rest = code.trim_start();
    while let Some(comment) = rest.strip_prefix("//") {
        rest = comment.split_once('\n').map_or("", |(_, after)| after.trim_start());
    }
    rest
}

/// Advice for each command of the commands folder that loses something and
/// neither asks first nor can be undone.
fn destructive(
    folder: &Path,
    english: &BTreeMap<&str, &project::Message>,
    findings: &mut Vec<Finding>,
) -> Result<()> {
    for group in folder_groups(folder)? {
        for (name, command) in &group.commands {
            let flags = command.get("flags").and_then(toml::Value::as_array);
            let has = |flag| flags.is_some_and(|all| all.iter().any(|v| v.as_str() == Some(flag)));
            let own = command.get("message").and_then(toml::Value::as_str);
            let id = own.map_or_else(|| format!("{}-{name}", group.prefix), str::to_owned);
            let has_undo = english.get(id.as_str()).is_some_and(|message| {
                message.written.lines().any(|line| line.trim_start().starts_with(".undo"))
            });
            if !has("destructive") || has("confirm") || has_undo {
                continue;
            }
            let place = Path::new(dkv::actions::COMMANDS).join(&group.file);
            let table = format!("[commands.{name}]");
            let line = group.text.lines().position(|line| line.trim() == table);
            let what = format!(
                "`{}.{name}` loses something, and it neither asks first nor can be undone",
                group.prefix
            );
            findings.push(
                Finding::new(Level::Advice, "destructive", what)
                    .at(Place::new(&place, line.map_or(1, |line| line + 1)))
                    .fixed_by(
                        "Give it `confirm` with a .confirm question in its message, or make it a \
                     step that can be undone and name the step with .undo.",
                    ),
            );
        }
    }
    Ok(())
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
        let sources = sources(&project.folder)?;
        permissions(project, &facts, &sources, &mut findings);
        findings.extend(web_pages(project, &facts, &sources));
        findings.extend(pages_left_out(project, &sources));
        recorded(project, &facts, &mut findings)?;
        if project.folder.join(dkv::actions::COMMANDS).is_dir() {
            let own = stage::own_sockets(&project.bundle.id, program)?;
            findings.extend(own.iter().map(of_actions));
        }
    }
    if let (Some(previous), Some(now)) = (previous, &read.manifest) {
        taken_away(previous, now, &mut findings);
    }
    cut(&mut findings);
    Ok(findings)
}

/// What is wrong with the icon of `project` that is one of the system's set,
/// whose files are in `icons`.
pub fn of_icon(project: &Project, icons: &Path) -> Option<Finding> {
    let wrong = stage::named_icon(project, icons).err()?;
    Some(of_wrong(&project.folder, "icon", &wrong))
}

/// What there is to say of the app of `read` before it is handed out, and that
/// a run does not wait for: what its previews show, with `timed` how long they
/// take to open, how one that works in a terminal answers there, what the
/// licenses of its crates ask for, and what the developer's own settings change
/// in it. `ready` has built it.
///
/// # Errors
///
/// If something of the SDK cannot be had, or a program cannot be run.
pub fn closer(env: &Env, read: &Read, ready: &work::Ready, timed: bool) -> Result<Looked> {
    let Some(project) = &read.project else { return Ok(Looked::default()) };
    let sources = sources(&project.folder)?;
    let unrecorded = unrecorded::look(&sources);
    let mut looked = previews::look(env, project, ready, sources, timed)?;
    looked.findings.extend(unrecorded);
    if project.bundle.terminal {
        looked.findings.extend(terminal::look(env, ready)?);
    }
    looked.findings.extend(licenses::look(read, ready)?);
    looked.findings.extend(own_settings::look());
    cut(&mut looked.findings);
    Ok(looked)
}

/// What `used` is of, to end "does not ask for ...".
const fn of(used: Use) -> &'static str {
    match used {
        Use::Notifications | Use::NetworkListen => "them",
        Use::NetworkOutbound => "that",
    }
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
            format!("the code {}, and bundle.toml does not ask for {}", used.says(), of(used)),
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

/// An app that shows web pages, whose `bundle.toml` does not say so: the system
/// would start no web engine for it, and each page would be a failure.
fn web_pages(project: &Project, facts: &Facts, sources: &[Source]) -> Option<Finding> {
    let place = first_of(sources, &["WebPage::open("]);
    let shows = if facts.named { facts.web_pages } else { place.is_some() };
    let mut uses = project.bundle.uses.as_ref().and_then(Value::as_array).into_iter().flatten();
    if !shows || uses.any(|used| used["interface"] == WEB_PAGES) {
        return None;
    }
    let what = "the code shows web pages, and bundle.toml does not say so";
    let mut finding = Finding::new(Level::Error, "web-pages", what).fixed_by(format!(
        "Add this above the tables of bundle.toml, so that the system starts a web engine for \
         the app:\nuses = [{{ interface = \"{WEB_PAGES}\", need = \"required\" }}]"
    ));
    if let Some(spot) = place {
        finding = finding.found_at(spot);
    }
    Some(finding)
}

/// The folder that an app's own web pages are read from.
const PAGES: &str = "web";

/// The folder of an app's own pages, which `bundle.toml` does not have go into
/// the bundle: each would be missing there.
fn pages_left_out(project: &Project, sources: &[Source]) -> Option<Finding> {
    let place = first_of(sources, &["WebSource::asset("])?;
    if project.bundle.folders.iter().any(|folder| folder == PAGES) {
        return None;
    }
    let what = format!("the code opens pages of the `{PAGES}` folder, which the bundle leaves out");
    let fix = format!("Name it in bundle.toml:\n[files]\nfolders = [\"{PAGES}\"]");
    Some(Finding::new(Level::Error, "web-folder", what).fixed_by(fix).found_at(place))
}

/// The commands folder of a project that is no app with a window. The bundle
/// would offer what it names, and only a window's program answers a call.
fn unanswered(project: &Project) -> Result<Option<Finding>> {
    if project.bundle.kind == Kind::App {
        return Ok(None);
    }
    Ok(folder_groups(&project.folder)?.first().map(|group| {
        let what = format!(
            "the `{}` folder offers commands to scripts and AI clients, and nothing answers them \
             in a project of the kind `{}`",
            dkv::actions::COMMANDS,
            project.bundle.kind.word(),
        );
        Finding::new(Level::Error, "unanswered", what)
            .at(Place::new(&Path::new(dkv::actions::COMMANDS).join(&group.file), 1))
            .fixed_by("Delete the folder. Only an app with a window can offer commands.")
    }))
}

/// The rule of a commands folder that is not what the code declares.
const FOLDER: &str = "commands-folder";

/// Whether `finding` is of the commands folder.
pub fn is_of_folder(finding: &Finding) -> bool {
    finding.rule == FOLDER
}

/// What the commands folder, which the tests write, has too little or too
/// much: advice for each command of the app's own code that is not there, and
/// an error for each file whose commands the program does not have.
fn recorded(project: &Project, facts: &Facts, findings: &mut Vec<Finding>) -> Result<()> {
    let Some(cargo) = &project.cargo else { return Ok(()) };
    let known = folder_ids(&project.folder)?;
    for (package, id) in &facts.commands {
        if package == &cargo.name && !known.contains(id.as_str()) {
            findings.push(
                Finding::new(
                    Level::Advice,
                    FOLDER,
                    format!("the command `{id}` is not in the commands folder"),
                )
                .fixed_by(
                    "`dukovo test`, `dukovo run` and `dukovo pack` write what the code declares.",
                ),
            );
        }
    }
    offered_to_nobody(project, facts, &cargo.name, &known, findings);
    // A program without DukUI declares nothing, and its folder is its own.
    if facts.dukui.is_none() {
        return Ok(());
    }
    for group in folder_groups(&project.folder)? {
        let (file, prefix) = (&group.file, &group.prefix);
        let part = (cargo.name.clone(), format!("commands {prefix}"));
        if !facts.offers.contains_key(&part) {
            findings.push(
                Finding::new(
                    Level::Error,
                    FOLDER,
                    format!(
                        "this offers the commands of `{prefix}` to scripts and AI clients, and \
                         the program has none"
                    ),
                )
                .at(Place::new(&Path::new(dkv::actions::COMMANDS).join(file), 1))
                .fixed_by(
                    "Delete the file. Commands that only tests have belong in a package of \
                     their own.",
                ),
            );
        }
    }
    Ok(())
}

/// An error for each command that the folder of an app has and the program to
/// be packed lacks, or the other way around: the bundle offers what the folder
/// names, and the tests that compare the two are not the packed program.
///
/// # Errors
///
/// If the folder cannot be read.
pub fn unlike_packed(project: &Project, facts: &Facts) -> Result<Vec<Finding>> {
    let Some(cargo) = &project.cargo else { return Ok(Vec::new()) };
    // A program without DukUI declares nothing, and its folder is its own.
    if facts.dukui.is_none() {
        return Ok(Vec::new());
    }
    let known = folder_ids(&project.folder)?;
    let own = facts.commands.iter().filter(|(package, _)| *package == cargo.name);
    let built: BTreeSet<&str> = own.map(|(_, id)| id.as_str()).collect();
    let lacking = known.iter().filter(|id| !built.contains(id.as_str()));
    let lacking = lacking.map(|id| {
        format!("the commands folder offers `{id}`, which the program to be packed does not have")
    });
    let unnamed = built.iter().filter(|id| !known.contains(**id)).map(|id| {
        format!("the program to be packed has `{id}`, which is not in the commands folder")
    });
    let wrong = lacking.chain(unnamed).map(|what| {
        Finding::new(Level::Error, FOLDER, what)
            .fixed_by("Declare each command the same in every build, tests and release alike.")
    });
    Ok(wrong.collect())
}

/// Advice for each other package of the app's workspace whose commands the
/// program has: the bundle offers what the app's own folder names, so no
/// script or AI client gets these.
fn offered_to_nobody(
    project: &Project,
    facts: &Facts,
    own: &str,
    known: &BTreeSet<String>,
    findings: &mut Vec<Finding>,
) {
    let others: BTreeSet<&str> = facts
        .commands
        .iter()
        .filter(|(package, id)| package != own && !known.contains(id))
        .map(|(package, _)| package.as_str())
        .collect();
    if others.is_empty() {
        return;
    }
    let root = outside::workspace_of(&project.folder);
    let names = root.map_or_default(|root| work::packages_below(&root));
    for package in others {
        if names.iter().any(|(name, _)| name == package) {
            let what = format!(
                "the commands of `{package}` are offered to no script or AI client, which get \
                 those of the app's own package alone"
            );
            findings.push(
                Finding::new(Level::Advice, FOLDER, what)
                    .fixed_by("Declare the commands to offer in the app's own package."),
            );
        }
    }
}

/// The IDs of the commands the app's `commands/` folder records, whether or
/// not the manifest offers them: a private one is there and not offered.
pub fn folder_ids(folder: &Path) -> Result<BTreeSet<String>> {
    let groups = folder_groups(folder)?;
    Ok(groups.into_iter().flat_map(|group| group.ids).collect())
}

/// A file of the commands folder.
struct FolderGroup {
    file: String,
    prefix: String,
    /// Its commands' IDs.
    ids: Vec<String>,
    /// What the file says of each command, by its name.
    commands: toml::Table,
    /// The file as it is written.
    text: String,
}

fn folder_groups(folder: &Path) -> Result<Vec<FolderGroup>> {
    let mut groups = Vec::new();
    let commands = folder.join(dkv::actions::COMMANDS);
    let Ok(entries) = std::fs::read_dir(&commands) else { return Ok(groups) };
    for entry in entries.take(SOURCES_MAX) {
        let path = entry.context(|| format!("reading {}", commands.display()))?.path();
        let small = path.metadata().is_ok_and(|meta| meta.len() <= SOURCE_MAX);
        if path.extension().is_none_or(|extension| extension != "toml") || !small {
            continue;
        }
        // A file that is no TOML is a finding of the actions'.
        let Ok(text) = outside::read(&path, SOURCE_MAX) else { continue };
        let Ok(table) = text.parse::<toml::Table>() else { continue };
        let Some(prefix) = table.get("prefix").and_then(toml::Value::as_str) else { continue };
        let listed = table.get("commands").and_then(toml::Value::as_table);
        let commands = listed.cloned().unwrap_or_default();
        groups.push(FolderGroup {
            file: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            prefix: prefix.to_string(),
            ids: commands.keys().map(|name| format!("{prefix}.{name}")).collect(),
            commands,
            text,
        });
    }
    groups.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(groups)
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
            Some(now) => match takes::less(&schema, now) {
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

/// Writes `findings` of the app in `folder` to the file `--sarif` names, if
/// the line has it.
fn write_sarif(env: &Env, given: &Given, folder: &Path, findings: &[Finding]) -> Result<()> {
    let Some(file) = given.value("sarif") else { return Ok(()) };
    let path = env.here.join(file);
    let log = format!("{:#}\n", sarif(findings, &in_repository(folder)));
    std::fs::write(&path, log).context(|| format!("writing {}", path.display()))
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
        let shown = shown(env, finding);
        match finding.level {
            Level::Error => env.say.trouble(&shown),
            Level::Advice => env.say.lines(&shown),
        }
    }
}

/// A finding as a person reads it, with the name of its rule: `#[dukui::allow]`
/// and dukovo-check(7) have it by that.
fn shown(env: &Env, finding: &Finding) -> String {
    let tone = match finding.level {
        Level::Error => Tone::Bad,
        Level::Advice => Tone::Notice,
    };
    let level = format!("{}[{}]", finding.level.word(), finding.rule);
    let mut text = format!("{}: {}", env.say.tone(tone, &level), finding.message);
    if let Some(place) = &finding.place {
        let at = printable(&format!("{}:{}", place.file, place.line), MESSAGE_MAX);
        text.push_str(&format!("\n  {}", env.say.tone(Tone::Place, &at)));
        if let Some(code) = &finding.code {
            text.push_str(&format!("    {code}"));
        }
    }
    if let Some(shows) = &finding.shows {
        text.push_str(&format!("\n  {}", shows.words));
    }
    for line in finding.fix.iter().flat_map(|fix| fix.lines()) {
        text.push_str(&format!("\n  {}", printable(line, MESSAGE_MAX)));
    }
    text
}

/// The findings as a SARIF 2.1.0 log. `below` is the app's folder in its
/// repository, with a `/` at its end, as a code host names a file.
fn sarif(findings: &[Finding], below: &str) -> Value {
    let results: Vec<Value> = findings
        .iter()
        .map(|finding| {
            // A code host refuses a log with a result that is nowhere, so
            // what is of the whole app is at the start of its bundle.toml.
            let start = Place::new(Path::new(bundle::FILE), 1);
            let place = finding.place.as_ref().unwrap_or(&start);
            let mut region = json!({ "startLine": place.line });
            if let Some(column) = finding.column {
                region["startColumn"] = column.into();
            }
            let uri = uri(&within(below, &place.file));
            let mut message = finding.message.clone();
            if let Some(shows) = &finding.shows {
                message.push_str(&format!(". {}", shows.words));
            }
            json!({
                "ruleId": finding.rule,
                "level": match finding.level { Level::Error => "error", Level::Advice => "note" },
                "message": { "text": message },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "uri": uri },
                    "region": region,
                }}],
            })
        })
        .collect();
    let rules: BTreeSet<&str> = findings.iter().map(|finding| &*finding.rule).collect();
    let rules: Vec<Value> = rules.into_iter().map(|id| json!({ "id": id })).collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "dukovo", "rules": rules } },
            "columnKind": "unicodeCodePoints",
            "results": results,
        }],
    })
}

/// The path of `file` in the repository that `below` is a folder of, where
/// `file` begins in that folder and may leave it with `..`.
fn within(below: &str, file: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in below.split('/').chain(file.split('/')).filter(|part| !part.is_empty()) {
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    parts.join("/")
}

/// `path`, with `/` between its parts, as a relative URI: every byte that is
/// not plain in one is a `%` and its two digits.
fn uri(path: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte);
    path.bytes().fold(String::with_capacity(path.len()), |mut uri, byte| {
        if plain(byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
        uri
    })
}

/// The path of `folder` in its Git repository, with a `/` after each part:
/// nothing for the repository's own folder, and for one in none.
fn in_repository(folder: &Path) -> String {
    let root = folder.ancestors().find(|above| above.join(".git").exists());
    let below = root.and_then(|root| folder.strip_prefix(root).ok());
    let parts = below.into_iter().flatten();
    parts.flat_map(|part| [part.to_string_lossy(), "/".into()]).collect()
}

/// Makes the sure changes of `findings` in the project in `folder`, each told
/// to `say` before it is made, and gives how many.
fn apply(folder: &Path, findings: &[Finding], say: &dyn Fn(&Edit)) -> Result<usize> {
    let mut made = 0;
    for edit in findings.iter().filter_map(|finding| finding.edit.as_ref()) {
        let path = folder.join(&edit.file);
        // What a link leads to may be no file of the project's.
        if path.is_symlink() {
            continue;
        }
        let text = outside::read(&path, SOURCE_MAX)?;
        let Some(changed) = changed(&text, edit) else { continue };
        say(edit);
        outside::replace(&path, changed.as_bytes())?;
        made += 1;
    }
    Ok(made)
}

/// `edit`, unless `text`, the TOML it is of, would not read any more: the
/// key that was meant may be there too, and a text may go on in the next
/// line.
fn sure(text: &str, edit: Edit) -> Option<Edit> {
    changed(text, &edit)?.parse::<toml::Table>().is_ok().then_some(edit)
}

/// `text` with `edit` made, if what it changes is there.
fn changed(text: &str, edit: &Edit) -> Option<String> {
    let range = place_of(text, edit)?;
    let (before, mut after) = (&text[..range.start], &text[range.end..]);
    if edit.to.is_empty() && (before.is_empty() || before.ends_with('\n')) {
        let rest = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n'));
        after = rest.unwrap_or(after);
    }
    Some([before, &edit.to, after].concat())
}

/// Where in `text` the word is that `edit` changes: the first on its line
/// that stands alone and ends after its place, so that no word a person wrote
/// before it is taken for it. The place of `network.outbond` is that of its
/// last part.
fn place_of(text: &str, edit: &Edit) -> Option<std::ops::Range<usize>> {
    let start: usize =
        text.split_inclusive('\n').take(edit.at.line.checked_sub(1)?).map(str::len).sum();
    let line = text.get(start..)?.lines().next()?;
    let column = line.char_indices().nth(edit.at.column - 1).map_or(line.len(), |(at, _)| at);
    let of_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let alone = |at: usize| {
        !line[..at].ends_with(of_word) && !line[at + edit.from.len()..].starts_with(of_word)
    };
    let mut found = line.match_indices(&edit.from).map(|(at, _)| at);
    let at = found.find(|at| at + edit.from.len() > column && alone(*at))?;
    Some(start + at..start + at + edit.from.len())
}

/// The most fixes made in one run, each found once the one before it was
/// made: a file of nothing but typos is not mended for ever.
const FIXES_MAX: usize = 32;

/// `dukovo check`.
///
/// # Errors
///
/// If something is wrong with the app that keeps it from being packed, or it
/// cannot be looked at.
pub fn check(env: &Env, given: &Given) -> Result<()> {
    let folder = work::app_folder(env)?;
    let mut findings = Vec::new();
    let looked = look_at(env, &folder, given.has("fix"), &mut findings);
    cut(&mut findings);
    // What a code host shows is of this check, not of the last, however far
    // this one came.
    let written = write_sarif(env, given, &folder, &findings);
    let (read, previews) = looked?;
    print(env, &findings);
    report::leave("check", || Ok(json!(for_report(&findings, previews))))?;
    written?;
    let wrong = errors(&findings);
    if wrong > 0 {
        let why = Error::new(format!("{wrong} to fix before the app can be packed"));
        let of_folder = !pack::writes_the_folder(env) && read.is_of_folder_alone();
        return Err(if of_folder { why.hint(pack::WRITE_IT_THERE) } else { why });
    }
    let advice = findings.len();
    let fields = [("advice", json!(advice)), ("previews", json!(previews))];
    env.say.news(Tone::Good, "checked", &outcome(advice, previews), &fields);
    Ok(())
}

/// Looks at the app in `folder`, with its sure changes made first if `fixes`,
/// and builds it if nothing keeps it from that. What is found goes into
/// `findings`, which holds what there was when this fails. Gives the project
/// as it was read last and how many previews it has.
fn look_at(
    env: &Env,
    folder: &Path,
    fixes: bool,
    findings: &mut Vec<Finding>,
) -> Result<(Read, usize)> {
    let mut read = of_project(folder)?;
    findings.clone_from(&read.findings);
    if fixes {
        let say = |edit: &Edit| {
            let place = Place::new(&edit.file, edit.at.line);
            let to = if edit.to.is_empty() { "nothing".into() } else { format!("`{}`", edit.to) };
            let text = format!("{}:{}: `{}` to {to}", place.file, place.line, edit.from);
            env.say.done("changing", &text);
        };
        let mut made = 0;
        while made < FIXES_MAX && apply(folder, &read.findings, &say)? > 0 {
            made += 1;
            read = of_project(folder)?;
            findings.clone_from(&read.findings);
        }
    }
    let builds = errors(findings) == 0 || pack::writes_the_folder(env) && read.is_of_folder_alone();
    let Some(project) = read.project.clone().filter(|_| builds) else { return Ok((read, 0)) };
    let built = pack::build(env, &project, Profile::Run)?;
    if errors(findings) > 0 {
        built.bring_folder(env, folder, &mut read)?;
        findings.clone_from(&read.findings);
    }
    if errors(findings) > 0 {
        return Ok((read, 0));
    }
    findings.extend(built.look(env, &read)?.0);
    let last = Weight::last(built.builds(), &project.bundle.id);
    // A time is worth something only beside another of this computer, whose
    // number is kept in the home folder.
    let timed = match &last {
        Some(last) if !last.openings.is_empty() && env.confined.is_none() => {
            last.computer == computer(env)?
        }
        _ => false,
    };
    let looked = built.closer(env, &read, timed)?;
    findings.extend(looked.findings);
    if let Some(last) = last {
        findings.extend(grown(&last, &Weight::of_files(&project), false));
        findings.extend(slower(&last, &looked.openings));
    }
    Ok((read, looked.count))
}

/// What the report of a job says of `findings` and the previews there are.
fn for_report(findings: &[Finding], previews: usize) -> report::Checked {
    let of = |level: Level| {
        let found = findings.iter().filter(|finding| finding.level == level);
        let said = found.map(|finding| match &finding.place {
            Some(at) => format!("{}:{}: {}", at.file, at.line, finding.message),
            None => finding.message.clone(),
        });
        said.collect()
    };
    report::Checked { errors: of(Level::Error), advice: of(Level::Advice), previews }
}

/// How a check without errors went, that looked at `previews` and has
/// `advice` things to say.
fn outcome(advice: usize, previews: usize) -> String {
    let looked_at = match previews {
        0 => String::new(),
        1 => " in 1 preview".to_string(),
        many => format!(" in {many} previews"),
    };
    match advice {
        0 => format!("nothing found{looked_at}"),
        _ => format!("no errors{looked_at}, {advice} to think about"),
    }
}

#[cfg(test)]
mod tests;
