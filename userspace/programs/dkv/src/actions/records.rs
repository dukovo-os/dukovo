// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app's own tests saw its commands do, held against what the
//! commands say (dukui-commands(5), TEST RECORDS).
//!
//! The marks of a command are its author's word. DukUI's test tools see
//! what its work, and the work of every command it leads to, used, and
//! leave a record of each kind of chain in `commands/.tests`. A record of
//! another folder's digest was made before the commands changed, and says
//! nothing here.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use manifest::bundle::actions::ALWAYS_ASKED;
use manifest::bundle::tested::{RECORDS, Record};

use super::checks::entries;
use super::folder::{self, Entry, Folder};
use super::offered::{Offered, always_ask, destructive, listed};
use super::{Finding, Findings};

/// The records of `commands`, the app's folder, that were made with the
/// folder whose digest is `digest`. A file that is no record is warned
/// about and passed over.
///
/// # Errors
///
/// Why the records cannot be read from the disk.
pub(super) fn read(
    commands: &Path,
    shown: &str,
    digest: &str,
    findings: &mut Findings,
) -> Result<Vec<Record>, String> {
    let mut records = Vec::new();
    for (name, path) in folder::entries(&commands.join(RECORDS))? {
        if path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        let read = fs::read_to_string(&path)
            .map_err(|err| err.to_string())
            .and_then(|text| Record::read(&text));
        match read {
            Ok(record) if record.folder == digest => records.push(record),
            Ok(_) => {}
            Err(why) => findings.push(Finding::warns(
                "record-unreadable",
                format!(
                    "{shown}/{RECORDS}/{name} is no record of a test and is passed over: {why}. \
                     Remove the folder {shown}/{RECORDS} and run the app's tests again."
                ),
            )),
        }
    }
    Ok(records)
}

/// Holds `offered`, and every internal command of `folder`, to `records`.
pub(super) fn check(
    records: &[Record],
    folder: &Folder,
    offered: &[Offered<'_>],
    findings: &mut Findings,
) {
    if records.is_empty() {
        findings.push(Finding::warns(
            "tests-not-run",
            "The app's tests have not run since its commands changed, so what the commands use is \
             known only from their marks. Run `dukovo test` in the app's folder, and build again."
                .to_owned(),
        ));
        return;
    }
    let known: BTreeMap<String, &Entry> = folder.groups.iter().flat_map(entries).collect();
    for record in records {
        for own in &record.own {
            if let Some(entry) = known.get(&own.command) {
                own_uses(&own.command, entry, &own.uses, findings);
            }
        }
        let first = offered.iter().find(|action| action.id == record.first);
        if let Some(first) = first.filter(|action| action.scriptable) {
            chain(first, record, &known, findings);
        }
    }
    for action in offered {
        if action.scriptable && (action.sends() || action.destructive()) {
            acts_on(&action.id, records, findings);
        }
    }
}

/// Warns about a command that sends data out, or cannot be undone, and ran
/// in the tests with nothing its `acts_on` named: its card is not asked
/// again when what it acts on changes. A command that named something in
/// one run has an `acts_on`, which may rightly find nothing in another.
fn acts_on(id: &String, records: &[Record], findings: &mut Findings) {
    let mut ran = records.iter().filter(|record| record.ran.contains(id)).peekable();
    if ran.peek().is_some() && ran.all(|record| record.bare.contains(id)) {
        findings.push(Finding::warns(
            "acts-on-missing",
            format!(
                "{id} sends data out or cannot be undone, and the app's `acts_on` named nothing \
                 for it in any test, so the person's yes holds however what it acts on changes \
                 before it runs. Name in `acts_on` what it reads besides its arguments, such as a \
                 draft's recipients."
            ),
        ));
    }
}

/// Refuses a command whose own work used what its `uses` leaves out.
fn own_uses(id: &str, entry: &Entry, used: &[String], findings: &mut Findings) {
    let missing = missing(entry, used);
    if !missing.is_empty() {
        findings.push(Finding::refuses(
            "tests-saw-uses",
            format!(
                "The app's tests saw the work of {id} use {}, which its `uses` leaves out. Add it \
                 there, so that the person and the build know.",
                listed(missing)
            ),
        ));
    }
}

/// Holds a command a client may call to what its whole chain did: it names
/// all the chain used, and carries every mark a command of the chain has.
fn chain(
    first: &Offered<'_>,
    record: &Record,
    known: &BTreeMap<String, &Entry>,
    findings: &mut Findings,
) {
    let id = &first.id;
    let missing = missing(first.entry, &record.uses);
    if !missing.is_empty() {
        findings.push(Finding::refuses(
            "tests-saw-chain-uses",
            format!(
                "The app's tests saw {id} lead to work that uses {}, through {}, and its `uses` \
                 leaves it out. Add it there: a client's call is asked about by what {id} says.",
                listed(missing),
                listed(record.ran.iter().skip(1).map(String::as_str)),
            ),
        ));
    }
    for other in record.ran.iter().filter(|ran| *ran != id) {
        let Some(entry) = known.get(other) else { continue };
        let marks = stricter(first.entry, entry);
        if !marks.is_empty() {
            findings.push(Finding::warns(
                "chain-stricter",
                format!(
                    "{id} runs {other}, which has a stricter mark than its own: {}. The person \
                     would be asked a second time for one request. Mark {id} so too, or leave \
                     {other} for the person to run.",
                    marks.join(", ")
                ),
            ));
        }
    }
}

/// The identifiers of `used` that `entry`'s `uses` leaves out.
fn missing<'a>(entry: &Entry, used: &'a [String]) -> BTreeSet<&'a str> {
    used.iter().filter(|name| !entry.uses.contains(name)).map(String::as_str).collect()
}

/// The marks by which `other`, which `first` runs, is stricter than
/// `first`, for a message. A `confirm` always is: its question is its own,
/// and the person has answered another.
fn stricter(first: &Entry, other: &Entry) -> Vec<String> {
    let mut marks = Vec::new();
    if other.has("always-ask") && !always_ask(first) {
        marks.push("`always_ask`".to_owned());
    }
    if destructive(other) && !destructive(first) {
        marks.push("`destructive`".to_owned());
    }
    if other.has("confirm") {
        let own = if first.has("confirm") { " with another question" } else { "" };
        marks.push(format!("`confirm`{own}"));
    }
    let asked = other.uses.iter().filter(|used| ALWAYS_ASKED.contains(&used.as_str()));
    marks.extend(asked.filter(|used| !first.uses.contains(used)).map(|used| format!("`{used}`")));
    marks
}
