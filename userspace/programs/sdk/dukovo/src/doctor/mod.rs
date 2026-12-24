// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo doctor`: what this computer has of what writing an app for
//! Dukovo takes, and what to type for the rest.
//!
//! The rows are made in [`checks`], which asks the computer through
//! [`computer::Computer`]. This module finds what the rows are about,
//! prints them, and with `--fix` runs what they say, each after asking.
//! With nothing to do the report is a line for the computer, one for the
//! key and one for the app.

mod checks;
mod computer;

use std::path::{Path, PathBuf};

use app_build::bundle::Bundle;
use app_build::kit::Kit;
use app_build::{Error, Result};
use sdk_index::Number;
use serde_json::json;

use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::key;
use crate::packages;
use crate::permissions;
use crate::say::{Say, Tone, shown_path, wrap};
use crate::publish::note::Note;
use crate::times;
use crate::work;

use checks::{DeveloperKey, News, Row, Sdk, State};
use computer::{Computer, System, ThisComputer};

/// `dukovo doctor`.
pub const DOCTOR: Command = Command {
    name: "doctor",
    group: Some(Group::Begin),
    operands: "",
    brief: "what this computer still needs",
    help: "Lists what writing an app for Dukovo takes, whether it is here and the command\n\
           that brings it on this system.",
    flags: &[flag("fix", None, "run those commands one by one, asking for each")],
    words: &[],
    run: Some(doctor),
};

/// The column the name of a row takes.
const NAME_COLUMN: usize = 18;

/// The column the state of a row takes, with the space after it.
const STATE_COLUMN: usize = 9;

/// The column a row's text starts in: two spaces, the state and the name.
const TEXT_COLUMN: usize = 2 + STATE_COLUMN + NAME_COLUMN;

/// The width of a row's text, which keeps a line well inside 80 columns,
/// and the least it is given where the terminal is narrower.
const TEXT_WIDTH: usize = 49;
const TEXT_LEAST: usize = 20;

/// An app's folder holds fewer files than this, its `target` aside, so a
/// walk of it ends here.
const FILES_LOOKED_AT_MOST: usize = 10_000;

/// The SDK's folders hold fewer files than this.
const FILES_MEASURED_MOST: usize = 500_000;

/// The app at hand.
struct App {
    /// Its folder, as a person writes it.
    folder: String,
    /// The permissions it asks for, or what is wrong with `bundle.toml`.
    asks: Result<Vec<String>>,
    /// Whether it has C code of its own.
    has_c: bool,
}

/// What was found of the SDK and the app, which the computer itself does
/// not say.
struct Found {
    /// The number of the SDK the app is built with.
    number: String,
    sdk: Sdk,
    /// The SDKs there are, oldest first, when the index could be read.
    offered: Option<Vec<Number>>,
    /// The room left where the SDK is kept.
    free: Option<u64>,
    /// What the SDKs take.
    sdk_bytes: u64,
    /// What the test machines and their images take.
    machine_bytes: u64,
    key: Option<DeveloperKey>,
    /// The apps published from here whose feeds end soon.
    ending: Vec<Note>,
    app: Option<App>,
}

impl Found {
    /// How the SDK stands beside those there are.
    fn news(&self) -> Option<News> {
        News::of(self.number.parse().ok()?, self.offered.as_deref()?)
    }
}

/// The rows under one heading.
struct Section {
    heading: String,
    rows: Vec<Row>,
}

/// The developer's key, if there is one.
fn developer_key(env: &Env) -> Result<Option<DeveloperKey>> {
    let Some(key) = key::on_this_computer(env)? else { return Ok(None) };
    let copied = key.copied_on().map(|when| times::day(times::seconds(when)));
    Ok(Some(DeveloperKey { shown: key::short(&key.public), copied }))
}

/// The bytes of the files below `folder`, links not followed, and of those
/// below a folder called `apart` in a second count.
fn measure(folder: &Path, apart: &str) -> (u64, u64) {
    let (mut rest, mut apart_bytes) = (0_u64, 0_u64);
    let mut next = vec![(folder.to_path_buf(), false)];
    let mut looked = 0;
    while let Some((folder, is_apart)) = next.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            looked += 1;
            if looked > FILES_MEASURED_MOST {
                return (rest, apart_bytes);
            }
            let Ok(about) = entry.metadata() else { continue };
            if about.is_dir() {
                next.push((entry.path(), is_apart || entry.file_name() == apart));
            } else if about.is_file() {
                let count = if is_apart { &mut apart_bytes } else { &mut rest };
                *count = count.saturating_add(about.len());
            }
        }
    }
    (rest, apart_bytes)
}

/// Whether the app in `folder` has C code of its own.
fn has_c(folder: &Path) -> bool {
    let mut next = vec![folder.to_path_buf()];
    let mut looked = 0;
    while let Some(folder) = next.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            looked += 1;
            if looked > FILES_LOOKED_AT_MOST {
                return false;
            }
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if entry.file_name() != "target" {
                    next.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "c") {
                return true;
            }
        }
    }
    false
}

/// The nearest folder at or above `folder` that is there.
fn there(folder: &Path) -> PathBuf {
    folder.ancestors().find(|folder| folder.is_dir()).unwrap_or(folder).to_path_buf()
}

fn find(env: &Env, computer: &dyn Computer) -> Result<Found> {
    let home = std::env::home_dir();
    // What an app is built with counts there, and elsewhere what a new one
    // would be.
    let mut number = packages::chosen(env)?;
    let app = work::app_folder(env).ok().map(|folder| {
        // It is a folder's name below, so nothing but a number is taken.
        let wanted = permissions::read_bundle(&folder)
            .ok()
            .and_then(|document| permissions::text_of(&document, "sdk"))
            .and_then(|sdk| sdk.parse::<Number>().ok());
        if let Some(wanted) = wanted {
            number = wanted.to_string();
        }
        App {
            folder: shown_path(&folder, home.as_deref()),
            asks: Bundle::read(&folder).map(|bundle| bundle.permissions.into_keys().collect()),
            has_c: has_c(&folder),
        }
    });
    let folder = env.home.sdk(&number);
    let sdk = sdk_in(&folder, home.as_deref());
    let (sdk_bytes, images) = measure(&env.home.sdks(), "machine");
    let (machines, _) = measure(&env.home.machines(), "");
    Ok(Found {
        number,
        sdk,
        offered: packages::offered(env),
        free: checks::free_room(computer, &there(&env.home.sdks())),
        sdk_bytes,
        machine_bytes: images.saturating_add(machines),
        key: developer_key(env)?,
        ending: Note::ending(&env.home, i64::try_from(times::now()).unwrap_or(i64::MAX)),
        app,
    })
}

/// The SDK in `folder`. One whose package is not whole, as after a removal
/// that was cut short, counts as broken: the other commands fetch it again.
fn sdk_in(folder: &Path, home: Option<&Path>) -> Sdk {
    let rust = folder.join("rust");
    if !rust.is_dir() {
        return Sdk::Missing;
    }
    match Kit::open(&rust) {
        Ok(kit) if kit.archive().is_none() => Sdk::Broken("only a part of it is here".into()),
        Ok(kit) => Sdk::Here { folder: shown_path(folder, home), rust: kit.about.rust },
        Err(why) => Sdk::Broken(why.message),
    }
}

/// Every row, under its heading.
fn sections(computer: &dyn Computer, found: &Found) -> Vec<Section> {
    let nightly = match &found.sdk {
        Sdk::Here { rust, .. } => Some(rust.as_str()),
        Sdk::Missing | Sdk::Broken(_) => None,
    };
    let has_c = found.app.as_ref().is_some_and(|app| app.has_c);
    let news = found.news();
    let mut rows =
        vec![checks::rust(computer, nightly), checks::sdk(&found.number, &found.sdk, news)];
    // Dukovo runs apps itself and needs no test machine.
    if computer.system() != System::Dukovo {
        rows.push(checks::qemu(computer));
        rows.push(checks::speed_up(computer));
    }
    rows.push(checks::room(found.free, found.sdk_bytes, found.machine_bytes));
    rows.push(checks::c_compiler(computer, has_c));
    let mut sections = vec![
        Section { heading: "This computer".to_string(), rows },
        Section { heading: "Your key".to_string(), rows: vec![checks::key(found.key.as_ref())] },
    ];
    if !found.ending.is_empty() {
        let now = i64::try_from(times::now()).unwrap_or(i64::MAX);
        let home = std::env::home_dir();
        let row = |note: &Note| {
            let day = times::day(note.expires.unsigned_abs());
            let folder = shown_path(&note.project, home.as_deref());
            checks::feed(&note.name, &day, note.expires <= now, &folder)
        };
        let rows = found.ending.iter().map(row).collect();
        sections.push(Section { heading: "What you published".to_string(), rows });
    }
    if let Some(app) = &found.app {
        let rows = vec![checks::bundle(&app.asks)];
        sections.push(Section { heading: app.folder.clone(), rows });
    }
    sections
}

/// The report of a computer with nothing to do, a line for each section.
fn short(say: Say, computer: &dyn Computer, found: &Found) -> String {
    let good = say.tone(Tone::Good, "good");
    let machine = if computer.system() == System::Dukovo { "" } else { " and QEMU" };
    let joint = if machine.is_empty() { " and" } else { "," };
    let mut text = format!("{good}  This computer{joint} SDK {}{machine}", found.number);
    if let Some(day) = found.key.as_ref().and_then(|key| key.copied.as_ref()) {
        text.push_str(&format!("\n{good}  Your key, copied on {day}"));
    }
    if let Some(app) = &found.app {
        text.push_str(&format!("\n{good}  {}", app.folder));
    }
    if let Some(News::Newer(newer)) = found.news() {
        let new = say.tone(Tone::Notice, "new");
        text.push_str(&format!("\n{new}   SDK {newer} is there: dukovo sdk use {newer}"));
    }
    text
}

/// The lines of one row.
fn lines(say: Say, row: &Row) -> String {
    let tone = match row.state {
        State::Good => Tone::Good,
        State::NotUsed => Tone::Faint,
        State::Broken => Tone::Bad,
        State::Missing
        | State::Old
        | State::Slow
        | State::Low
        | State::NoCopy
        | State::Ends => Tone::Notice,
    };
    let word = row.state.word();
    let space = " ".repeat(STATE_COLUMN.saturating_sub(word.len()));
    let pad = " ".repeat(NAME_COLUMN.saturating_sub(row.name.chars().count()).max(1));
    let mut text = format!("  {}{space}{}{pad}", say.tone(tone, word), row.name);
    let below = format!("\n{}", " ".repeat(TEXT_COLUMN));
    let room = say.columns().saturating_sub(TEXT_COLUMN);
    text.push_str(&wrap(&row.text, room.clamp(TEXT_LEAST, TEXT_WIDTH)).join(&below));
    // A command is never broken: it is there to be copied.
    for line in row.fix.iter().flat_map(|fix| fix.shown.lines()) {
        text.push_str(&below);
        text.push_str(line);
    }
    text
}

/// The rows that ask something of the person and say what to type.
fn to_do(sections: &[Section]) -> impl Iterator<Item = &Row> {
    sections
        .iter()
        .flat_map(|section| &section.rows)
        .filter(|row| !row.state.is_fine() && row.fix.is_some())
}

/// The whole report for a person.
fn report(say: Say, computer: &dyn Computer, found: &Found, sections: &[Section]) -> String {
    if sections.iter().flat_map(|section| &section.rows).all(|row| row.state.is_fine()) {
        return short(say, computer, found);
    }
    let processors = computer.processors();
    let noun = if processors == 1 { "processor" } else { "processors" };
    let mut about = format!("{}, {processors} {noun}", checks::system_name(computer));
    if let Some(memory) = checks::memory(computer) {
        // Memory is what the system can use, a little less than the
        // computer has.
        about.push_str(&format!(", {} GB of memory", memory >> 30));
    }
    let mut text = String::new();
    for (i, section) in sections.iter().enumerate() {
        let heading = say.tone(Tone::Strong, &section.heading);
        if i == 0 {
            text.push_str(&format!("{heading}  {about}\n\n"));
        } else {
            text.push_str(&format!("\n{heading}\n"));
        }
        for row in &section.rows {
            text.push_str(&lines(say, row));
            text.push('\n');
        }
    }
    let count = to_do(sections).count();
    let things = if count == 1 { "thing" } else { "things" };
    // Some things only the person can do, such as say where a copy goes.
    let runs = to_do(sections).any(|row| row.fix.as_ref().is_some_and(|fix| fix.run.is_some()));
    match (count, runs) {
        (0, _) => {}
        (_, false) => text.push_str(&format!("\n{count} {things} to do.")),
        (1, true) => text.push_str("\n1 thing to do. `dukovo doctor --fix` asks and does it."),
        (_, true) => text.push_str(&format!(
            "\n{count} {things} to do. `dukovo doctor --fix` does them one by one and asks."
        )),
    }
    text.trim_end().to_string()
}

fn say_report(say: Say, computer: &dyn Computer, found: &Found, sections: &[Section]) {
    say.lines(&report(say, computer, found, sections));
    for section in sections {
        for row in &section.rows {
            say.object(&json!({
                "kind": row.state.word(),
                "name": row.name,
                "text": row.text.replace('\n', " "),
                "fix": row.fix.as_ref().map(|fix| &fix.shown),
                "section": section.heading,
            }));
        }
    }
}

/// Does each thing that is to do, after asking. `me` is this program, which
/// runs for a command of `dukovo`'s own.
fn fix(say: Say, computer: &dyn Computer, sections: &[Section], me: &str) -> Result<()> {
    let mut failed = Vec::new();
    let mut ran = false;
    for row in to_do(sections) {
        let Some(fix) = &row.fix else { continue };
        let Some(words) = &fix.run else {
            say.news(
                Tone::Notice,
                "by hand",
                &fix.shown.replace('\n', " "),
                &[("name", row.name.clone().into())],
            );
            continue;
        };
        if !say.agree(&format!("Run `{}`?", words.join(" ")))? {
            continue;
        }
        let mut words = words.clone();
        if words.first().is_some_and(|program| program == "dukovo") {
            words[0] = me.to_string();
            // It asks in its turn, and that was agreed to as well.
            if say.is_agreed() {
                words.push("--yes".to_string());
            }
        }
        ran = true;
        match computer.execute(&words, say.is_json()) {
            Ok(true) => {}
            Ok(false) => failed.push(fix.shown.clone()),
            Err(why) => {
                say.error(&why);
                failed.push(fix.shown.clone());
            }
        }
    }
    if !failed.is_empty() {
        return Err(Error::new("not everything could be done")
            .hint(format!("These failed:\n{}", failed.join("\n"))));
    }
    if ran {
        say.lines("`dukovo doctor` says what is left.");
    }
    Ok(())
}

fn doctor(env: &Env, given: &Given) -> Result<()> {
    let computer = ThisComputer;
    let found = find(env, &computer)?;
    let sections = sections(&computer, &found);
    say_report(env.say, &computer, &found, &sections);
    if given.has("fix") {
        let me =
            std::env::current_exe().map_or_else(|_| "dukovo".into(), |me| me.display().to_string());
        fix(env.say, &computer, &sections, &me)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
