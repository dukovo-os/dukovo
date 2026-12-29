// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients did in the person's apps, for the person to look up with
//! `actions log`, and for the cards, which say when an item they name is
//! one a client changed or renamed ([`Items`]).
//!
//! The store's folder `log` has one file for each day (of UTC), such as
//! `2026-12-22.jsonl`, with one JSON object on each line. A file goes 30
//! days after its day, but for the records a mark that still stands on an
//! app's state points to. No record pushes out another, or a client could
//! have what it did forgotten by reading a lot: a client that does a lot is
//! counted instead, and a day's file has a most ([`quiet`]).
//!
//! A record that cannot be written, as on a full disk, waits in memory and
//! goes in first once there is room. Until then [`Log::takes`] says so, and
//! a call that would change something is refused, since nobody could look
//! it up. A line that a power cut left unfinished is passed over.
//!
//! No record holds what a query answered. Every text in one may be an
//! app's or a client's own, with any character in it, so what prints one
//! passes it through [`consent::plain()`].

use std::collections::{BTreeSet, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::fd::AsFd;

use consent::{Note, Reach};
use dukui_actions_protocol::{Arguments, Touched, What as Chain};
use manifest::bundle::actions::Action;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sysapi::dir::Dir;
use window_protocols::consent::Answer;

use crate::catalog::App;
use crate::now::Now;
use crate::places::{Place, Places, id_text};
use crate::store::{Store, replace};
use crate::who::{AppKey, Owner};

mod clock;
mod items;
mod quiet;
mod tally;
#[cfg(test)]
mod tests;

pub use items::{Item, Items, Known, Renamed};
use tally::Counted;
pub use tally::{Did, Tally, did};

/// How long a record is kept.
const KEPT_SECONDS: u64 = 30 * 86_400;

/// The longest line that is read. The items of a record come in one
/// message of an app's, of 4 MiB at the most, and the rest of it is short.
const LINE_MOST: u64 = 8 << 20;

/// How much is read of the log in one step, so that the service serves its
/// clients in between.
const STEP_BYTES: usize = 256 << 10;

/// How many bytes of records wait for room on the disk. While some do, only
/// what changes nothing goes on, and the oldest records count most.
const WAITING_MOST: usize = 8 << 20;

/// How many letters of a name, or of why a call ended, a record holds.
const TEXT_MOST: usize = 200;

/// How many letters of an argument that is text a record holds.
const ARGUMENT_TEXT_MOST: usize = 64;

/// How many letters a record has for one argument with all that is in it.
const ARGUMENT_MOST: usize = 1000;

/// How many arguments a record holds, and how many things of a list or an
/// object in one.
const ARGUMENTS_MOST: usize = 64;
const PARTS_MOST: usize = 8;

/// How many letters a record holds of a command that reached an app's data,
/// or that the person was asked about: all there can be of one.
const COMMAND_MOST: usize = 16 << 10;

/// How deep a record looks into an argument.
const DEPTH_MOST: usize = 4;

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// When it happened, in seconds since 1970.
    pub at: u64,
    /// Whose doing it was.
    pub by: By,
    /// The app it was in, or about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<InApp>,
    /// What happened.
    pub what: What,
}

/// Whose doing a record tells of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum By {
    /// A client's.
    Client {
        /// What cards call it.
        name: String,
        /// Who answers for it.
        owner: Owner,
        /// What tells it from every other for good, two of one name too
        /// ([`Clients::key`](crate::state::Clients::key)).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        key: String,
    },
    /// The app's own, in work it did later on what clients changed.
    App,
    /// The person's, at a prompt.
    Person,
    /// The service's own.
    Service,
}

/// The app a record is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InApp {
    /// The app.
    pub key: AppKey,
    /// Its name.
    pub name: String,
}

/// What a record tells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "kebab-case")]
pub enum What {
    /// A client called an action, whether as a tool, as a resource or in a
    /// prompt.
    Call {
        /// The action's ID.
        action: String,
        /// The arguments in short ([`summary`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        arguments: Vec<Argument>,
        /// The items it named or changed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        targets: Vec<Touched>,
        /// The person's answer, if there was a card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<Answered>,
        /// How it ended.
        end: End,
        /// When the app said what the command touched.
        #[serde(default, skip_serializing_if = "Said::is_at_end")]
        said: Said,
    },
    /// A client was given something of the app's that it did not call for:
    /// the names of its documents in a list, or that a resource changed.
    Read {
        /// What, in words.
        what: String,
    },
    /// A client asked for an app.
    Access {
        /// The words it asked with.
        words: String,
        /// The person's answer, if there was a card. The app they chose is
        /// the record's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<Answered>,
    },
    /// The person answered a card that no call of the action showed: for a
    /// command a chain reached, an address, or what a mark is on.
    Card {
        /// What it asked, in words.
        asked: String,
        /// The answer.
        answer: Answered,
    },
    /// A client asked to reach the app's data from outside the app, with a
    /// command of its own or by the arguments it runs the app with.
    Data {
        /// What for.
        reach: Reach,
        /// The program and its arguments, as a shell reads them.
        command: String,
        /// The folder it runs in.
        folder: String,
        /// The person's answer, if there was a card. What went on without
        /// one was typed at a prompt, or allowed before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<Answered>,
        /// Whether it went on.
        end: End,
    },
    /// A client's chain did something, or was refused it.
    Chain {
        /// The ID of the command that began it.
        first: String,
        /// The command it reached, if it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        /// What.
        what: Chain,
    },
    /// The person let clients do more without asking, on the page of Settings.
    Loosened {
        /// What, in words.
        what: String,
    },
    /// Something the person had allowed or refused was taken back.
    TakenBack {
        /// What, in words.
        what: String,
    },
    /// Every client was stopped, or let go on.
    Stopped {
        /// Whether they are stopped.
        on: bool,
    },
    /// More calls and reads of a client, or of all of them once the file of
    /// the day is full, that changed nothing and that nobody was asked about,
    /// for which there is no record each ([`Log::write_quiet`]).
    More {
        /// How many.
        calls: u32,
        /// How many of those were answered.
        ran: u32,
    },
    /// The file of the day holds as much as it may.
    Full {
        /// Whether no client may change anything until the next day either,
        /// and not only that what changes nothing is counted from here on.
        changes: bool,
    },
    /// Something was lost: a file of the store that does not read, or
    /// records there was no room for.
    Lost {
        /// What, in words.
        what: String,
    },
}

/// An argument of a call, in short.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Argument {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
}

/// How a call ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum End {
    /// The command ran.
    Done {
        /// The undo step it left.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<String>,
    },
    /// It was answered with a value, which is not said.
    Gave,
    /// It was not done, or could not be: what the client was told.
    Not {
        /// The words.
        why: String,
    },
    /// It was given up before its end.
    Canceled {
        /// By whom.
        by: Canceler,
        /// Why, if they said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
}

/// When an app said which items a call touched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Said {
    /// As the call ended. One that can change nothing has nothing to say.
    #[default]
    AtEnd,
    /// Not by the time the record was written, as of a command whose app
    /// stopped: it may have changed anything there.
    Nothing,
    /// After a record that has [`Said::Nothing`], of the same command, which
    /// this one adds the items to.
    Later,
}

impl Said {
    #[allow(clippy::trivially_copy_pass_by_ref, reason = "serde calls it with a reference")]
    fn is_at_end(&self) -> bool {
        *self == Said::AtEnd
    }
}

/// Who gave a call up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Canceler {
    /// The client.
    Client,
    /// The app.
    App,
    /// The person, who took the app back from the client.
    Person,
    /// The person, who stopped every client.
    Stop,
    /// A program, which took it back without the person typing it. The
    /// record of that says which.
    Program,
}

/// The person's answer to a card, as [`Answer`] has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs, reason = "each is the `Answer` of the same name")]
pub enum Answered {
    Refused,
    Allowed,
    Relaxed,
    Always,
    Never,
    AskManager,
    Closed,
    Unanswered,
    Waited,
    Away,
    NotAllowed,
}

impl From<Answer> for Answered {
    fn from(answer: Answer) -> Answered {
        match answer {
            Answer::Refused => Answered::Refused,
            Answer::Allowed => Answered::Allowed,
            Answer::Relaxed => Answered::Relaxed,
            Answer::Always => Answered::Always,
            Answer::Never => Answered::Never,
            Answer::AskManager => Answered::AskManager,
            Answer::Closed => Answered::Closed,
            Answer::Unanswered => Answered::Unanswered,
            Answer::Waited => Answered::Waited,
            Answer::Away => Answered::Away,
            Answer::NotAllowed => Answered::NotAllowed,
        }
    }
}

/// Which records `actions log` shows: those that every part given here
/// fits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// From this time on, in seconds since 1970.
    pub since: Option<u64>,
    /// Of the app with this ID or name, in whatever case.
    pub app: Option<String>,
    /// Of clients with this in their name, in whatever case.
    pub client: Option<String>,
    /// Of the client with this key.
    pub key: Option<String>,
}

impl Filter {
    fn lets(&self, record: &Record) -> bool {
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let of_app = |wanted: &String| {
            record
                .app
                .as_ref()
                .is_some_and(|app| same(&app.key.id, wanted) || same(&app.name, wanted))
        };
        let of_client = |wanted: &String| match &record.by {
            By::Client { name, .. } => name.to_lowercase().contains(&wanted.to_lowercase()),
            _ => false,
        };
        let is_its =
            |wanted: &String| matches!(&record.by, By::Client { key, .. } if key == wanted);
        self.since.is_none_or(|since| record.at >= since)
            && self.app.as_ref().is_none_or(of_app)
            && self.client.as_ref().is_none_or(of_client)
            && self.key.as_ref().is_none_or(is_its)
    }
}

/// The log.
#[derive(Debug)]
pub struct Log {
    folder: Dir,
    today: Option<Today>,
    /// The lines there was no room for, each with its day.
    waiting: VecDeque<(String, Vec<u8>)>,
    /// How many bytes of lines wait.
    waiting_bytes: usize,
    /// How many records were let go, as too many waited, and when the last
    /// of them was.
    lost: Option<(u64, u64)>,
    items: Items,
    counted: Counted,
    quiet: quiet::Quiet,
    /// The day the old files were last gone through.
    tidied: String,
}

/// The file that is written to.
#[derive(Debug)]
struct Today {
    day: String,
    file: File,
    length: u64,
}

impl Log {
    /// Opens the log of `store`, or begins it, and reads from it which
    /// items clients changed.
    ///
    /// # Errors
    ///
    /// What the file system says of the log's folder.
    pub fn open(store: &Store) -> io::Result<Log> {
        let folder = match store.folder().dir_at("log") {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                store.folder().make("log", 0o700)?;
                store.folder().dir_at("log")?
            }
            folder => folder?,
        };
        let items = changed_items(&folder, |_| true)?;
        Ok(Log {
            folder,
            today: None,
            waiting: VecDeque::new(),
            waiting_bytes: 0,
            lost: None,
            items,
            counted: Counted::default(),
            quiet: quiet::Quiet::default(),
            tidied: String::new(),
        })
    }

    /// Adds `record`, whose texts are cut to what a record holds.
    ///
    /// # Errors
    ///
    /// Why it was not written, as on a full disk. It is written later, once
    /// it can be.
    pub fn write(&mut self, mut record: Record) -> io::Result<()> {
        shorten(&mut record);
        self.items.take(&record);
        self.counted.take(&record);
        self.queue(&record)?;
        self.catch_up()
    }

    fn queue(&mut self, record: &Record) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        if self.waiting_bytes + line.len() > WAITING_MOST && !self.waiting.is_empty() {
            let (count, _) = self.lost.unwrap_or_default();
            self.lost = Some((count + 1, record.at));
            return Ok(());
        }
        self.waiting_bytes += line.len();
        self.waiting.push_back((day_of(record.at), line));
        Ok(())
    }

    /// Writes the lines that wait.
    fn catch_up(&mut self) -> io::Result<()> {
        while let Some((day, line)) = self.waiting.front() {
            // A line is not forced to the disk, which would hold every
            // client up: a power cut may lose the last half minute.
            append(&self.folder, &mut self.today, day, line)?;
            self.waiting_bytes -= line.len();
            self.waiting.pop_front();
        }
        if let Some((count, at)) = self.lost.take() {
            let what = format!("{count} records, as there was no room to write them");
            self.queue(&Record { at, by: By::Service, app: None, what: What::Lost { what } })?;
            return self.catch_up();
        }
        Ok(())
    }

    /// What clients did to the items of the person's apps.
    pub fn items(&self) -> &Items {
        &self.items
    }

    /// What a card says of the `items` of `app` it names, each by its type,
    /// its ID and the name it has there: of those that a client gave that
    /// name. The files are gone through once at the most, for all of them.
    pub fn renamed(&self, app: &AppKey, items: &[(&str, &str, &str)], now: Now) -> Vec<Note> {
        // More was changed than there is room for in memory.
        let is_unsure = |(kind, id, _): &&(&str, &str, &str)| {
            self.items.known(app, kind, id, now) == Known::Unsure
        };
        let unsure: BTreeSet<(&str, &str)> =
            items.iter().filter(is_unsure).map(|(kind, id, _)| (*kind, *id)).collect();
        let looked_up = if unsure.is_empty() {
            None
        } else {
            let is_one = |one: &Touched| unsure.contains(&(one.kind.as_str(), one.id.as_str()));
            changed_items(&self.folder, is_one).ok()
        };
        let note = |(kind, id, name): &(&str, &str, &str)| {
            let is_unsure = unsure.contains(&(*kind, *id));
            let known = if is_unsure { looked_up.as_ref()? } else { &self.items };
            let Known::Changed(item) = known.known(app, kind, id, now) else { return None };
            let renamed = item.renamed.as_ref().filter(|renamed| renamed.to == cut(name))?;
            Some(Note::Renamed {
                client: renamed.client.clone(),
                item: (*name).to_owned(),
                was: renamed.was.clone(),
                ago: now.wall.saturating_sub(renamed.at),
            })
        };
        items.iter().filter_map(note).collect()
    }

    /// The records that fit `filter`, from the oldest on.
    ///
    /// # Errors
    ///
    /// What the file system says of the log's folder.
    pub fn read(&self, filter: Filter) -> io::Result<Reading> {
        let mut days = days(&self.folder)?;
        if let Some(since) = filter.since {
            let first = day_of(since);
            days.retain(|day| *day >= first);
        }
        let folder = Dir::from(self.folder.as_fd().try_clone_to_owned()?);
        Ok(Reading { folder, days: days.into(), lines: None, filter })
    }

    /// Lets go of the days that are more than 30 days old, once a day. A
    /// record of theirs stays if a mark is `live` that points to it. While
    /// the wall's clock is not believed, as after it jumped, all stay.
    ///
    /// # Errors
    ///
    /// What the file system says. What is old still goes at the next call.
    pub fn tidy(&mut self, now: Now, live: &dyn Fn(&Record) -> bool) -> io::Result<()> {
        let today = day_of(now.wall);
        if !self.items.clock.look(now) || self.tidied == today {
            return Ok(());
        }
        let first = day_of(now.wall.saturating_sub(KEPT_SECONDS));
        for day in days(&self.folder)? {
            if day < first {
                self.thin(&day, live)?;
            }
        }
        self.items.forget(now);
        self.tidied = today;
        Ok(())
    }

    /// Leaves of the file of `day` the records that are `live`.
    fn thin(&mut self, day: &str, live: &dyn Fn(&Record) -> bool) -> io::Result<()> {
        // The clock may have been wrong, and the file be the one that is
        // written to.
        self.today = self.today.take().filter(|today| today.day != day);
        let name = file_of(day);
        let (mut kept, mut gone) = (Vec::new(), false);
        let mut lines = Lines::open(&self.folder, day)?;
        while let Some(line) = lines.next()? {
            if serde_json::from_slice(line).is_ok_and(|record| live(&record)) {
                kept.extend_from_slice(line);
                kept.push(b'\n');
            } else {
                gone = true;
            }
        }
        if kept.is_empty() {
            self.folder.unlink(&name)
        } else if gone {
            replace(&self.folder, &name, &kept)
        } else {
            Ok(())
        }
    }
}

/// Adds `line` to the file of `day`, which is `today`'s or takes its place.
fn append(folder: &Dir, today: &mut Option<Today>, day: &str, line: &[u8]) -> io::Result<()> {
    if today.as_ref().is_none_or(|today| today.day != day) {
        *today = Some(Today::open(folder, day)?);
    }
    let Some(open) = today else { return Ok(()) };
    if let Err(error) = open.file.write_all(line) {
        // The part of the line that did fit goes, or else the file is
        // opened anew, which ends that line.
        let length = open.length;
        let back = open.file.set_len(length).and_then(|()| open.file.seek(SeekFrom::Start(length)));
        if back.is_err() {
            *today = None;
        }
        return Err(error);
    }
    open.length += line.len() as u64;
    Ok(())
}

impl Today {
    fn open(folder: &Dir, day: &str) -> io::Result<Today> {
        let name = file_of(day);
        let file = match folder.open_writable(&name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                folder.create_new(&name, 0o600)?
            }
            file => file?,
        };
        let mut file = File::from(file);
        let mut length = file.seek(SeekFrom::End(0))?;
        if length > 0 {
            let mut last = [0];
            file.seek(SeekFrom::Start(length - 1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                file.write_all(b"\n")?;
                length += 1;
            }
        }
        Ok(Today { day: day.to_owned(), file, length })
    }
}

/// The records that fit a filter, read a part at a time.
#[derive(Debug)]
pub struct Reading {
    folder: Dir,
    days: VecDeque<String>,
    lines: Option<Lines>,
    filter: Filter,
}

impl Reading {
    /// Whether nothing more comes.
    fn is_over(&self) -> bool {
        self.lines.is_none() && self.days.is_empty()
    }

    /// The next records, which may be none yet, or nothing once the log is
    /// read.
    ///
    /// # Errors
    ///
    /// What the file system says of a file of the log.
    pub fn more(&mut self) -> io::Result<Option<Vec<Record>>> {
        let mut found = Vec::new();
        let mut read = 0;
        while read < STEP_BYTES {
            // It goes back only after a line was read, so that a file that
            // fails is left, and the next step goes on with the next day.
            let Some(mut lines) = self.lines.take() else {
                let Some(day) = self.days.pop_front() else {
                    return Ok((!found.is_empty()).then_some(found));
                };
                self.lines = match Lines::open(&self.folder, &day) {
                    // It got too old meanwhile.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                    lines => Some(lines?),
                };
                continue;
            };
            let Some(line) = lines.next()? else { continue };
            read += line.len() + 1;
            found.extend(
                serde_json::from_slice(line).ok().filter(|record| self.filter.lets(record)),
            );
            self.lines = Some(lines);
        }
        Ok(Some(found))
    }
}

/// The lines of a file.
#[derive(Debug)]
struct Lines {
    reader: BufReader<File>,
    line: Vec<u8>,
}

impl Lines {
    fn open(folder: &Dir, day: &str) -> io::Result<Lines> {
        let file = File::from(folder.open_at(file_of(day), false)?);
        Ok(Lines { reader: BufReader::new(file), line: Vec::new() })
    }

    /// The next line, without its end. One longer than any record is comes
    /// in parts, none of which reads as one.
    fn next(&mut self) -> io::Result<Option<&[u8]>> {
        self.line.clear();
        let read = self.reader.by_ref().take(LINE_MOST).read_until(b'\n', &mut self.line)?;
        if self.line.last() == Some(&b'\n') {
            self.line.pop();
        }
        Ok((read > 0).then_some(&self.line))
    }
}

/// What clients did, by the log in `folder`, to the items that are `wanted`,
/// and the commands of which no app said what they did.
fn changed_items(folder: &Dir, wanted: impl Fn(&Touched) -> bool) -> io::Result<Items> {
    let mut items = Items::default();
    for day in days(folder)? {
        if take_day(folder, &day, &mut items, &wanted).is_err() {
            items.miss();
        }
    }
    Ok(items)
}

fn take_day(
    folder: &Dir,
    day: &str,
    items: &mut Items,
    wanted: impl Fn(&Touched) -> bool,
) -> io::Result<()> {
    let mut lines = Lines::open(folder, day)?;
    while let Some(line) = lines.next()? {
        // Most lines are of reads, which touch nothing, and there may be
        // millions: only the others are read as JSON.
        if !has(line, br#""targets":"#) && !has(line, br#""said":"#) {
            continue;
        }
        let Ok(mut record) = serde_json::from_slice::<Record>(line) else { continue };
        if let What::Call { targets, .. } = &mut record.what {
            targets.retain(&wanted);
        }
        items.take(&record);
    }
    Ok(())
}

fn has(line: &[u8], part: &[u8]) -> bool {
    line.windows(part.len()).any(|window| window == part)
}

/// The days there is a file for, the oldest first.
fn days(folder: &Dir) -> io::Result<Vec<String>> {
    let mut days: Vec<String> = folder
        .names()?
        .iter()
        .filter_map(|name| name.strip_suffix(".jsonl"))
        .filter(|day| is_day(day))
        .map(str::to_owned)
        .collect();
    days.sort();
    Ok(days)
}

fn is_day(day: &str) -> bool {
    day.len() == 10
        && day.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn file_of(day: &str) -> String {
    format!("{day}.jsonl")
}

/// The day of UTC that `wall` seconds after 1970 are in, such as
/// `2026-12-22`.
fn day_of(wall: u64) -> String {
    let civil = i64::try_from(wall).ok().and_then(|wall| sysapi::time::utc(wall).ok());
    // A clock past the year 9999 has no days of four digits.
    let civil = civil.filter(|civil| civil.year <= 9999);
    civil.map_or_else(
        || "9999-12-31".to_owned(),
        |civil| format!("{:04}-{:02}-{:02}", civil.year, civil.month, civil.day),
    )
}

/// `text`, cut to what a record holds of a name.
fn cut(text: &str) -> String {
    cut_to(text, TEXT_MOST)
}

fn cut_to(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// Cuts each text of `record` that an app or a client chose.
fn shorten(record: &mut Record) {
    let short = |text: &mut String| *text = cut(text);
    if let By::Client { name, .. } = &mut record.by {
        short(name);
    }
    if let Some(app) = &mut record.app {
        short(&mut app.name);
    }
    match &mut record.what {
        What::Call { action, arguments, targets, end, .. } => {
            short(action);
            arguments.truncate(ARGUMENTS_MOST);
            for argument in arguments {
                short(&mut argument.name);
                argument.value = cut_to(&argument.value, ARGUMENT_MOST);
            }
            for name in targets.iter_mut().flat_map(|one| [&mut one.before, &mut one.after]) {
                name.iter_mut().for_each(short);
            }
            match end {
                End::Done { undo: Some(text) }
                | End::Not { why: text }
                | End::Canceled { why: Some(text), .. } => short(text),
                _ => {}
            }
        }
        What::Data { command, folder, answer, end, .. } => {
            short(folder);
            if let End::Not { why } = end {
                short(why);
                // Nobody saw it and nothing ran, and a program can have as
                // many of these as it likes.
                if answer.is_none() {
                    short(command);
                }
            }
            *command = cut_to(command, COMMAND_MOST);
        }
        What::Read { what: text }
        | What::Access { words: text, .. }
        | What::Card { asked: text, .. }
        | What::TakenBack { what: text }
        | What::Loosened { what: text }
        | What::Lost { what: text } => short(text),
        What::Stopped { .. } | What::More { .. } | What::Full { .. } => {}
        What::Chain { first, action, what } => {
            short(first);
            action.iter_mut().for_each(short);
            if let Chain::Unnamed { identifier: text } | Chain::NotOpened { dialog: text } = what {
                short(text);
            }
        }
    }
}

/// The `arguments` of a call of `action` of `app`, in short: an ID as the
/// `name` it had then, by its type and itself; numbers, yes and no and the
/// words of a choice as they are; and of any other text its first 64
/// letters.
pub fn summary(
    app: &App,
    action: &Action,
    arguments: &Arguments,
    name: &dyn Fn(&str, &str) -> Option<String>,
) -> Vec<Argument> {
    let says = Says { places: Places::of_arguments(action, &app.actions.ids), name };
    arguments
        .iter()
        .take(ARGUMENTS_MOST)
        .map(|(argument, value)| Argument {
            name: cut(argument),
            value: cut_to(&says.value(says.places.argument(argument), value, 0), ARGUMENT_MOST),
        })
        .collect()
}

struct Says<'a> {
    places: Places<'a>,
    name: &'a dyn Fn(&str, &str) -> Option<String>,
}

impl<'a> Says<'a> {
    fn value(&self, schema: Option<&'a Value>, value: &Value, depth: usize) -> String {
        let place = schema.and_then(|schema| self.places.only(schema, value));
        let schema = match place {
            Some(Place::Id(kind)) => {
                let id = id_text(value).unwrap_or_default();
                return (self.name)(kind, &id).unwrap_or_else(|| format!("{kind} {id}"));
            }
            Some(Place::Of(schema)) => Some(schema),
            None => None,
        };
        match value {
            Value::String(word) if schema.is_some_and(|schema| schema.get("enum").is_some()) => {
                word.clone()
            }
            Value::String(text) => {
                let length = text.chars().count();
                if length <= ARGUMENT_TEXT_MOST {
                    return text.clone();
                }
                format!("{} ({length} characters)", cut_to(text, ARGUMENT_TEXT_MOST))
            }
            Value::Array(_) | Value::Object(_) if depth == DEPTH_MOST => "…".to_owned(),
            Value::Array(items) => {
                let item = schema.and_then(|schema| schema.get("items"));
                let parts = items.iter().take(PARTS_MOST);
                let parts: Vec<String> =
                    parts.map(|one| self.value(item, one, depth + 1)).collect();
                listed(&parts, items.len())
            }
            Value::Object(members) => {
                let of = schema.and_then(|schema| schema.get("properties"));
                let parts = members.iter().take(PARTS_MOST);
                let part = |(name, one): (&String, &Value)| {
                    let schema = of.and_then(|of| of.get(name));
                    format!("{}: {}", cut(name), self.value(schema, one, depth + 1))
                };
                listed(&parts.map(part).collect::<Vec<_>>(), members.len())
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => value.to_string(),
        }
    }
}

/// The first `parts` of `all`, and how many more there are.
fn listed(parts: &[String], all: usize) -> String {
    let more = all - parts.len();
    let parts = parts.join(", ");
    if more == 0 { parts } else { format!("{parts} and {more} more") }
}
