// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was changed in the person's settings files in the last 30 days: when,
//! by whom, and from what to what. "Changed lately" in Settings lists these
//! notes, and Put back there and `settings.undo` of an AI client go by them.
//!
//! Whoever writes a settings file notes it with [`note`], which compares the
//! file's text from before with the one from after: nobody says by themselves
//! what a value was. [`put_back`] sets a key only while it still has the value
//! that the noted change left, so what somebody chose since stays.
//!
//! The notes are the person's own file,
//! `.local/state/settings-file/changed.json` in their home. A key that was
//! not put back has its reason in [`PutBack::stayed`]; a change that is not
//! listed was not noted by the program that made it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::file::FILE_MOST;
use crate::{change, read, with, without};

/// The settings files whose changes are noted.
pub const FILES: [&str; 4] = ["desktop.json", "documents.json", "files.json", "windowd.json"];

/// What a note has in the place of a file for the settings of the whole
/// computer, which an administrator's yes changed. Its keys are one word each,
/// by which authd(8) lists them, such as `time.zone`, and its values are words.
/// They are in files of the system's, so [`put_back`] leaves them.
pub const COMPUTER: &str = "computer";

/// How long a note is kept, in seconds.
pub const KEPT: u64 = 30 * 24 * 60 * 60;

/// The most notes kept: thirty changes a day for as long as they are kept.
/// The oldest go first ([`Lately::forget`]).
const NOTES_MOST: usize = 900;

/// The most bytes of all notes in their file, which is to be read again:
/// [`FILE_MOST`] without what stands around them.
const BYTES_MOST: usize = FILE_MOST as usize - 64;

/// The most bytes of a value that is noted, as JSON. A longer one is noted as
/// changed, without what it was, and is not put back.
const VALUE_MOST: usize = 16 * 1024;

/// The most characters of a name.
const NAME_MOST: usize = 128;

/// The longest time between two changes of one client in one go, in seconds:
/// a client that thinks between two calls is within it, and what the same
/// client is asked for later in the day is not.
pub const PAUSE: u64 = 10 * 60;

/// How long after a change of the person's a further one of the same key is
/// noted as the same, in seconds: a slider writes many times on its way.
const JOINS: u64 = 60;

/// Who changed something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// The person, in the desktop or in Settings.
    Person,
    /// An AI client.
    Client {
        /// What tells it from every other, as the service for AI clients
        /// gives it: a name can be another's too.
        key: String,
        /// What it was called when it made the change.
        name: String,
        /// The number of the call that made the change, the same for each
        /// file that one call writes. A note without one stands alone.
        call: Option<u64>,
    },
    /// An app, by its ID.
    App(String),
    /// An administrator of the computer.
    Administrator {
        /// Whether that is the person whose notes these are.
        is_person: bool,
    },
    /// Nobody knows: the file was found to hold something else.
    Unknown,
}

/// A value from before and one from after. None is a key that the person's
/// file does not have, for which the system's value holds.
type Values = (Option<Value>, Option<Value>);

/// A key that changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// The key, after the group it is in.
    pub key: Vec<String>,
    /// What it was and what it is, unless one of them is too long to note.
    pub values: Option<Values>,
}

/// One change of a settings file.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Its number, which no other note gets.
    pub number: u64,
    /// When it was made, in seconds since 1970.
    pub at: u64,
    /// Who made it.
    pub who: Who,
    /// The settings file, one of [`FILES`], or [`COMPUTER`].
    pub file: &'static str,
    /// The keys that changed.
    pub keys: Vec<Changed>,
}

/// The notes, the newest last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lately {
    notes: Vec<Note>,
    /// The number of the last note there ever was.
    last: u64,
}

/// Why a key was not put back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    /// Somebody changed it since.
    ChangedSince,
    /// What it was is too long to have been noted.
    NotNoted,
    /// It is a setting of the whole computer, which goes back on its page with
    /// an administrator's yes.
    OfComputer,
}

/// What became of putting back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PutBack {
    /// The keys that have their old value again, each after its file.
    pub back: Vec<(&'static str, Vec<String>)>,
    /// The keys that were left as they are, and why.
    pub stayed: Vec<(&'static str, Vec<String>, Stays)>,
}

/// What a key is set back from and to.
#[derive(Clone, Debug, PartialEq)]
pub struct Back {
    /// The key, after the group it is in.
    pub key: Vec<String>,
    /// What the change left: none for a key that the person's file did not
    /// have then.
    pub from: Option<Value>,
    /// What it was before.
    pub to: Option<Value>,
}

impl Who {
    fn json(&self) -> Value {
        match self {
            Who::Person => json!({"is": "person"}),
            Who::Client { key, name, call } => {
                let mut said = json!({"is": "client", "key": key, "name": name});
                if let Some(call) = call {
                    said["call"] = json!(call);
                }
                said
            }
            Who::App(id) => json!({"is": "app", "id": id}),
            Who::Administrator { is_person } => {
                json!({"is": "administrator", "person": is_person})
            }
            Who::Unknown => json!({"is": "unknown"}),
        }
    }

    fn read(value: &Value) -> Option<Who> {
        let word = |key: &str| Some(value.get(key)?.as_str()?.chars().take(NAME_MOST).collect());
        Some(match value.get("is")?.as_str()? {
            "person" => Who::Person,
            "client" => Who::Client {
                key: word("key")?,
                name: word("name")?,
                call: value.get("call").and_then(Value::as_u64),
            },
            "app" => Who::App(word("id")?),
            "administrator" => {
                Who::Administrator { is_person: value.get("person") == Some(&Value::Bool(true)) }
            }
            "unknown" => Who::Unknown,
            _ => return None,
        })
    }

    /// Whether both changes were made by one call of one client.
    #[must_use]
    pub fn is_same_call(&self, other: &Who) -> bool {
        match (self, other) {
            (Who::Client { call: Some(call), .. }, Who::Client { call: its, .. }) => {
                *its == Some(*call) && self.is_same_client(other)
            }
            _ => false,
        }
    }

    /// Whether this is the client that `other` is, under whatever name.
    fn is_same_client(&self, other: &Who) -> bool {
        match (self, other) {
            (Who::Client { key, .. }, Who::Client { key: other, .. }) => key == other,
            _ => false,
        }
    }

    fn is_client(&self) -> bool {
        matches!(self, Who::Client { .. })
    }
}

impl Changed {
    fn json(&self) -> Value {
        let mut json = Map::from_iter([("key".to_owned(), json!(self.key))]);
        if let Some((from, to)) = &self.values {
            json.insert("noted".to_owned(), true.into());
            let values = [("from", from), ("to", to)];
            let there = values.into_iter().filter_map(|(at, value)| Some((at, value.clone()?)));
            json.extend(there.map(|(at, value)| (at.to_owned(), value)));
        }
        Value::Object(json)
    }

    fn read(value: &Value) -> Option<Changed> {
        let key: Vec<String> = value
            .get("key")?
            .as_array()?
            .iter()
            .map(|name| name.as_str().map(str::to_owned))
            .collect::<Option<_>>()?;
        let is_noted = value.get("noted") == Some(&Value::Bool(true));
        let values = is_noted.then(|| (value.get("from").cloned(), value.get("to").cloned()));
        (!key.is_empty()).then_some(Changed { key, values })
    }
}

impl Note {
    fn json(&self) -> Value {
        let keys: Vec<Value> = self.keys.iter().map(Changed::json).collect();
        json!({
            "number": self.number,
            "at": self.at,
            "who": self.who.json(),
            "file": self.file,
            "keys": keys,
        })
    }

    fn read(value: &Value) -> Option<Note> {
        let file = value.get("file")?.as_str()?;
        let keys = value.get("keys")?.as_array()?.iter().map(Changed::read);
        Some(Note {
            number: value.get("number")?.as_u64()?,
            at: value.get("at")?.as_u64()?,
            who: Who::read(value.get("who")?)?,
            // The name leads to a file that is written, so it is one of these.
            file: FILES.into_iter().chain([COMPUTER]).find(|known| *known == file)?,
            keys: keys.collect::<Option<_>>()?,
        })
    }
}

/// Whether `value`, if there is one, is short enough to be noted.
fn is_short(value: Option<&Value>) -> bool {
    value.is_none_or(|value| value.to_string().len() <= VALUE_MOST)
}

/// The keys in which the settings files' texts `before` and `after` differ:
/// a group's own keys each, and what is in no group as a whole.
fn difference(before: Option<&str>, after: &str) -> Vec<Changed> {
    let object = |text: Option<&str>| match serde_json::from_str(text.unwrap_or_default()) {
        Ok(Value::Object(object)) => object,
        _ => Map::new(),
    };
    let mut found = Vec::new();
    let mut compare = |key: Vec<String>, from: Option<&Value>, to: Option<&Value>| {
        if from != to {
            let values = (is_short(from) && is_short(to)).then(|| (from.cloned(), to.cloned()));
            found.push(Changed { key, values });
        }
    };
    let (before, after) = (object(before), object(Some(after)));
    let none = Map::new();
    for group in both(&before, &after) {
        let (from, to) = (before.get(group), after.get(group));
        let within = |value: Option<&'_ Value>| value.is_none_or(Value::is_object);
        if within(from) && within(to) {
            let from = from.and_then(Value::as_object).unwrap_or(&none);
            let to = to.and_then(Value::as_object).unwrap_or(&none);
            for key in both(from, to) {
                compare(vec![group.clone(), key.clone()], from.get(key), to.get(key));
            }
        } else {
            compare(vec![group.clone()], from, to);
        }
    }
    found
}

/// The keys of `one` and `other`.
fn both<'a>(one: &'a Map<String, Value>, other: &'a Map<String, Value>) -> BTreeSet<&'a String> {
    one.keys().chain(other.keys()).collect()
}

impl Lately {
    /// Where the notes of the person whose home `home` is are, for whoever
    /// follows them.
    #[must_use]
    pub fn file(home: &Path) -> PathBuf {
        home.join(".local/state/settings-file/changed.json")
    }

    /// The notes in `text`. One that is none is left out: somebody changed
    /// the file by hand.
    fn of(text: Option<&str>) -> Lately {
        let Ok(Value::Object(root)) = serde_json::from_str(text.unwrap_or_default()) else {
            return Lately::default();
        };
        let listed = root.get("notes").and_then(Value::as_array);
        let mut notes: Vec<Note> = listed.into_iter().flatten().filter_map(Note::read).collect();
        notes.sort_by_key(|note| note.number);
        notes.dedup_by_key(|note| note.number);
        let last = root.get("last").and_then(Value::as_u64).unwrap_or(0);
        Lately { last: notes.last().map_or(last, |note| note.number.max(last)), notes }
    }

    /// The notes of the person whose home `home` is.
    ///
    /// # Errors
    ///
    /// Why the file cannot be read.
    pub fn read(home: &Path) -> std::io::Result<Lately> {
        Ok(Lately::of(read(&Lately::file(home))?.as_deref()))
    }

    /// The notes, the newest last.
    #[must_use]
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The numbers of all that was done in one go with the change `number`:
    /// for an AI client, its changes around that one with no pause of more
    /// than ten minutes between two, whatever others did meanwhile. For
    /// anybody else it is that change alone.
    #[must_use]
    pub fn go_of(&self, number: u64) -> Vec<u64> {
        let Some(asked) = self.notes.iter().find(|note| note.number == number) else {
            return Vec::new();
        };
        let mut go: Vec<&Note> = Vec::new();
        for note in self.notes.iter().filter(|note| note.who.is_same_client(&asked.who)) {
            if go.last().is_some_and(|last| note.at.abs_diff(last.at) > PAUSE) {
                if go.iter().any(|note| note.number == number) {
                    break;
                }
                go.clear();
            }
            go.push(note);
        }
        if go.is_empty() { vec![number] } else { go.iter().map(|note| note.number).collect() }
    }

    /// The numbers of the changes that the AI client with `key` made at
    /// `since`, in seconds since 1970, or later, the oldest first.
    #[must_use]
    pub fn of_client(&self, key: &str, since: u64) -> Vec<u64> {
        let its = |note: &&Note| matches!(&note.who, Who::Client { key: its, .. } if its == key);
        let notes = self.notes.iter().filter(its).filter(|note| note.at >= since);
        notes.map(|note| note.number).collect()
    }

    /// What the changes `numbers` would be put back to by the notes alone:
    /// [`put_back`] looks at what the files have as well.
    #[must_use]
    pub fn would_go_back(&self, numbers: &[u64]) -> Vec<Back> {
        FILES.iter().flat_map(|file| self.backs(file, numbers).0).collect()
    }

    /// Notes `keys` of `file`, which `who` changed at `at`. Gives the note's
    /// number.
    fn add(&mut self, file: &'static str, who: &Who, at: u64, keys: Vec<Changed>) -> u64 {
        self.notes.retain(|note| note.at.saturating_add(KEPT) >= at);
        if let Some(last) = self.notes.last_mut()
            && *who == Who::Person
            && last.who == Who::Person
            && last.file == file
            && at.abs_diff(last.at) <= JOINS
            && let ([before], [after]) = (&mut last.keys[..], &keys[..])
            && before.key == after.key
            && let (Some((_, was)), Some((from, to))) = (&mut before.values, &after.values)
            && was == from
        {
            was.clone_from(to);
            last.at = at;
            return last.number;
        }
        self.last += 1;
        self.notes.push(Note { number: self.last, at, who: who.clone(), file, keys });
        self.forget(NOTES_MOST, |_| 1);
        self.last
    }

    /// Leaves notes out until all that stay weigh `most` or less: each time
    /// the oldest of those that weigh more together, AI clients' or everybody
    /// else's. So a client that changes settings over and over has only what
    /// clients did forgotten, and never what the person did.
    fn forget(&mut self, most: usize, weight: impl Fn(&Note) -> usize) {
        let weigh = |clients: bool| -> usize {
            let these = self.notes.iter().filter(|note| note.who.is_client() == clients);
            these.map(&weight).sum()
        };
        let (mut clients, mut others) = (weigh(true), weigh(false));
        while clients + others > most {
            let heavier = clients > others;
            let oldest = self.notes.iter().position(|note| note.who.is_client() == heavier);
            let Some(oldest) = oldest else { return };
            let sum = if heavier { &mut clients } else { &mut others };
            *sum -= weight(&self.notes.remove(oldest));
        }
    }

    /// The notes as their file has them, without those that would not fit.
    fn text(&mut self) -> String {
        // Each with the comma after it.
        self.forget(BYTES_MOST, |note| note.json().to_string().len() + 1);
        let notes: Vec<Value> = self.notes.iter().map(Note::json).collect();
        json!({"last": self.last, "notes": notes}).to_string()
    }

    /// The keys of `file` whose value in `after` no note tells of: those that
    /// differ from `before`, and those that have another value than their last
    /// note left.
    #[must_use]
    pub fn unnoted(&self, file: &str, before: Option<&str>, after: Option<&str>) -> Vec<Changed> {
        let mut found = difference(before, after.unwrap_or("{}"));
        let mut seen: BTreeSet<&[String]> = BTreeSet::new();
        for note in self.notes.iter().filter(|note| note.file == file).rev() {
            for Changed { key, values } in &note.keys {
                // A later note of the key, or of its group, says more.
                if seen.iter().any(|later| *later == &key[..] || over(later, key)) {
                    continue;
                }
                seen.insert(key);
                found.retain(|changed| changed.key != *key && !over(&changed.key, key));
                let Some((_, left)) = values else { continue };
                let is = value_of(after, key);
                if is != *left {
                    let noted = is_short(is.as_ref());
                    let values = noted.then(|| (left.clone(), is.clone()));
                    found.push(Changed { key: key.clone(), values });
                }
            }
        }
        found
    }

    /// What of `file` the changes `numbers` are put back to, and the keys
    /// that stay. Going back ends where somebody else's change is.
    fn backs(&self, file: &str, numbers: &[u64]) -> (Vec<Back>, Vec<(Vec<String>, Stays)>) {
        let (mut backs, mut stayed): (Vec<Back>, Vec<(Vec<String>, Stays)>) = Default::default();
        let mut seen: BTreeSet<&[String]> = BTreeSet::new();
        let of_file = |note: &&Note| note.file == file;
        let is_asked = |note: &Note| numbers.contains(&note.number);
        for note in self.notes.iter().filter(of_file).filter(|note| is_asked(note)) {
            for Changed { key, .. } in &note.keys {
                if !seen.insert(key) {
                    continue;
                }
                let mut back: Option<Back> = None;
                let mut why = Stays::ChangedSince;
                for note in self.notes.iter().filter(of_file).rev() {
                    let Some(changed) = note.keys.iter().find(|changed| changed.key == *key) else {
                        // A group that was changed as a whole took the key
                        // with it.
                        if note.keys.iter().any(|changed| over(&changed.key, key)) {
                            break;
                        }
                        continue;
                    };
                    if !is_asked(note) {
                        break;
                    }
                    let Some((from, to)) = &changed.values else {
                        why = Stays::NotNoted;
                        break;
                    };
                    match &mut back {
                        None => {
                            let (from, to) = (to.clone(), from.clone());
                            back = Some(Back { key: key.clone(), from, to });
                        }
                        // A change between the two that nobody noted.
                        Some(back) if back.to != *to => break,
                        Some(back) => back.to.clone_from(from),
                    }
                }
                match back {
                    Some(back) => backs.push(back),
                    None => stayed.push((key.clone(), why)),
                }
            }
        }
        (backs, stayed)
    }
}

/// A number for one call of a client, which no other call of the person's
/// has: the time in nanoseconds since 1970.
#[must_use]
pub fn call_number() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
}

/// Whether one of `one` and `other` is the group that the other is in.
fn over(one: &[String], other: &[String]) -> bool {
    one.len() != other.len() && (one.starts_with(other) || other.starts_with(one))
}

/// Notes that `who` changed the settings file `file`, one of [`FILES`], of the
/// person whose home `home` is at `at`, in seconds since 1970, from the text
/// `before` to `after`. Gives the number of the change, or none when both say
/// the same. A name that is longer than 128 characters is cut.
///
/// # Errors
///
/// Why it could not be noted, for the person to read. The change is made and
/// cannot be put back.
pub fn note(
    home: &Path,
    file: &'static str,
    who: &Who,
    at: u64,
    before: Option<&str>,
    after: &str,
) -> Result<Option<u64>, String> {
    let keys = difference(before, after);
    if keys.is_empty() {
        return Ok(None);
    }
    add_note(home, file, who, at, keys).map(Some)
}

/// A setting of the whole computer that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfComputer {
    /// The word by which authd(8) lists it.
    pub key: String,
    /// What it was, if that is known.
    pub from: Option<String>,
    /// What it is.
    pub to: String,
}

/// Notes that `who` changed `settings` of the whole computer at `at`, in
/// seconds since 1970, for the person whose home `home` is. Gives the number of
/// the change, or none when each is what it was.
///
/// # Errors
///
/// Why it could not be noted, for the person to read.
pub fn note_computer(
    home: &Path,
    who: &Who,
    at: u64,
    settings: &[OfComputer],
) -> Result<Option<u64>, String> {
    let changed = settings.iter().filter(|its| its.from.as_ref() != Some(&its.to));
    let keys: Vec<Changed> = changed
        .map(|OfComputer { key, from, to }| {
            // Where it is not known what it was, the change alone is noted.
            let values = from.as_deref().map(|from| (Some(json!(from)), Some(json!(to))));
            Changed { key: vec![key.clone()], values }
        })
        .collect();
    if keys.is_empty() {
        return Ok(None);
    }
    add_note(home, COMPUTER, who, at, keys).map(Some)
}

/// Notes `keys` of `file`, which `who` changed at `at`. Gives the number.
fn add_note(
    home: &Path,
    file: &'static str,
    who: &Who,
    at: u64,
    keys: Vec<Changed>,
) -> Result<u64, String> {
    let mut number = 0;
    change(&Lately::file(home), |text| {
        let mut lately = Lately::of(text);
        number = lately.add(file, who, at, keys);
        Ok(Some(lately.text()))
    })?;
    Ok(number)
}

/// Notes as nobody's what changed in the settings file `file`, one of
/// [`FILES`], of the person whose home `home` is and that no note tells of:
/// what differs between `before`, the text that was known, and `after`, the
/// one that the file has at `at`, and each key that has another value than
/// its last note left. Gives the number of the change, or none when all of it
/// was noted.
///
/// A program writes its file first and its note after that, so whoever
/// follows the files gives it a moment before this.
///
/// # Errors
///
/// Why it could not be noted, for the person to read.
pub fn note_found(
    home: &Path,
    file: &'static str,
    at: u64,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<Option<u64>, String> {
    let here = Lately::file(home);
    let known = Lately::read(home).map_err(|err| format!("{}: {err}", here.display()))?;
    if known.unnoted(file, before, after).is_empty() {
        return Ok(None);
    }
    let mut number = None;
    change(&here, |text| {
        let mut lately = Lately::of(text);
        // Somebody may have noted it by now.
        let keys = lately.unnoted(file, before, after);
        if keys.is_empty() {
            return Ok(text.map(str::to_owned));
        }
        number = Some(lately.add(file, &Who::Unknown, at, keys));
        Ok(Some(lately.text()))
    })?;
    Ok(number)
}

/// Puts back the changes `numbers` for `who` at `at`, in seconds since 1970:
/// each key whose value is still the one that they left gets the one it had
/// before, and what this changes is noted as `who`'s. An AI client puts back
/// its own changes alone.
///
/// # Errors
///
/// That one of the changes is not there, or not the client's, which it is
/// told with the same words, and then nothing is put back; or why a file
/// could not be written. What was put back in another file by then is noted.
pub fn put_back(home: &Path, numbers: &[u64], who: &Who, at: u64) -> Result<PutBack, String> {
    let lately =
        Lately::read(home).map_err(|err| format!("{}: {err}", Lately::file(home).display()))?;
    let may = |note: &Note| !matches!(who, Who::Client { .. }) || note.who.is_same_client(who);
    for number in numbers {
        if !lately.notes.iter().any(|note| note.number == *number && may(note)) {
            return Err(format!("no change {number}"));
        }
    }
    let mut done = PutBack::default();
    for file in FILES {
        let (backs, stayed) = lately.backs(file, numbers);
        done.stayed.extend(stayed.into_iter().map(|(key, why)| (file, key, why)));
        if backs.is_empty() {
            continue;
        }
        let (mut back, mut stayed) = (Vec::new(), Vec::new());
        let changed = change(&home.join(".config").join(file), |text| {
            let mut text = text.map(str::to_owned);
            for one in backs {
                // Read under the file's lock, so nobody changes it between.
                if value_of(text.as_deref(), &one.key) == one.from {
                    text = Some(set(text.as_deref(), &one.key, one.to.as_ref())?);
                    back.push((file, one.key));
                } else {
                    stayed.push((file, one.key, Stays::ChangedSince));
                }
            }
            Ok(text)
        })?;
        done.back.append(&mut back);
        done.stayed.append(&mut stayed);
        if let Some(changed) = changed {
            note(home, file, who, at, changed.before.as_deref(), &changed.after)?;
        }
    }
    let asked = lately.notes.iter().filter(|note| numbers.contains(&note.number));
    let of_computer: BTreeSet<&Vec<String>> = asked
        .filter(|note| note.file == COMPUTER)
        .flat_map(|note| note.keys.iter().map(|changed| &changed.key))
        .collect();
    let stays = of_computer.into_iter().map(|key| (COMPUTER, key.clone(), Stays::OfComputer));
    done.stayed.extend(stays);
    Ok(done)
}

/// What `text` has for `key`.
fn value_of(text: Option<&str>, key: &[String]) -> Option<Value> {
    let root: Value = serde_json::from_str(text?).ok()?;
    key.iter().try_fold(&root, |at, name| at.get(name)).cloned()
}

/// `text` with `value` for `key`, or without the key.
fn set(text: Option<&str>, key: &[String], value: Option<&Value>) -> Result<String, String> {
    let Some((name, within)) = key.split_last() else { return Err("no key".to_owned()) };
    let within: Vec<&str> = within.iter().map(String::as_str).collect();
    match value {
        Some(value) => with(text, &within, name, value),
        None => without(text.unwrap_or_default(), &within, name),
    }
}

#[cfg(test)]
mod tests;
