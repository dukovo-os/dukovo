// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One file that an app's text is written into as root (ADR 1351), from
//! docd's question to the new file.
//!
//! The question goes the way of a job with files ([`super::work`]): authd
//! opens nothing itself, and a child of its own, `authd --file-write`, looks
//! first and waits for the administrator's yes. This child is no other
//! program after that. It keeps what it looked at: the folder and the old
//! file as descriptors, and both texts in its own memory. So what is written
//! is the text that the prompt counted the lines of, over the file that it
//! named, whatever has another name or another content by then. The old file
//! is compared once more at the end, and one that somebody changed while the
//! prompt was open stays as they left it.
//!
//! Before the yes authd says of the disk only whether the file is the one
//! docd told of, down to its content, and one that the person can read:
//! root sees more than they do, and their programs hear the answer.

use std::fs::File;
use std::io::BufReader;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use accounts::request::PlanWords;
use file_job::system::System;
use file_job::write::{Old, hash, read, write};
use file_work::allow::{PLAN_SECONDS, Refused};
use file_work::write::{AS_OWNER, TEXT_MAX, Write, Wrote};
use file_work::{is_in, lines, places, split};
use serde::{Deserialize, Serialize};
use sysapi::fd::{self, Standard};
use sysapi::memory::is_sealed;

use super::super::plans::ask;
use super::check::{self, Opened, Person};
use super::lines::changes;
use super::words::{self, NAME_MAX, Names};
use super::work::{self, Timely};
use crate::args::Args;
use crate::util::{self, Fail};

/// The option of authd that is the child's.
pub(in super::super) const WRITE_OPTION: &str = "file-write";

/// The child's descriptors: the text, what it says at the end and the log
/// are 0, 1 and 2; then the connection to authd.
const LINK: i32 = 3;

/// What authd tells the child first, as a line.
#[derive(Serialize, Deserialize)]
pub(super) struct Told {
    /// Which file docd told of.
    pub write: Write,
    /// The name of the app that asked docd, as authd knows it; none for
    /// what is no app of the person's.
    pub app: Option<String>,
}

/// What the child looked at, and holds until it is written.
pub(super) struct Looked {
    opened: Opened<System>,
    name: String,
    old: Vec<u8>,
    new: Vec<u8>,
}

/// `authd --file-write UID`: hears on [`LINK`] which file is to be written
/// for the person UID, says there what is to be asked or why nobody is, and
/// on authd's word writes the text on its standard input into it.
pub(in super::super) fn check_and_write(args: &mut Args) -> Result<i32, Fail> {
    let uid = work::person_of(args, WRITE_OPTION)?;
    let link = fd::handed_down(LINK).map_err(|err| util::failed(&"the connection", err))?;
    let mut link = UnixStream::from(link);
    let looked = heard(&link).and_then(|told| {
        let text = fd::take_standard(Standard::Input).map_err(|err| work::failed(&err))?;
        let (person, names) = work::person_now(uid)?;
        let looked = look(&told.write, &File::from(text), &person)?;
        let words = question(&told, &looked, &names);
        Ok((looked, words))
    });
    let Some(looked) = ask(&mut link, looked)? else { return Ok(1) };
    let wrote = looked.write();
    // docd may be gone: the file is written or not all the same.
    let _ = lines::write(&mut std::io::stdout(), &wrote);
    match wrote {
        Wrote::Done(_) => Ok(0),
        Wrote::Not(why) => {
            eprintln!("authd: a file that an administrator allowed was not written: {why:?}");
            Ok(1)
        }
    }
}

/// What authd says first.
fn heard(link: &UnixStream) -> Result<Told, Refused> {
    let until = Instant::now() + Duration::from_secs(PLAN_SECONDS);
    let told = lines::read(&mut BufReader::new(Timely { from: link, until }));
    let unclear = |why: String| Refused::Unclear(why);
    told.map_err(|err| unclear(err.to_string()))?.ok_or_else(|| unclear("it is empty".into()))
}

/// Opens the file that `write` tells of, for `person`, and reads it and
/// `text`.
///
/// # Errors
///
/// [`Refused::Kept`] and [`Refused::Unclear`] for what no file could make
/// right, and [`Refused::Changed`] for one that is another than docd told
/// of, is not there or is closed to the person: which, is not said.
pub(super) fn look(write: &Write, text: &File, person: &Person) -> Result<Looked, Refused> {
    check::is_writable(&write.path, person)?;
    let size = text.metadata().map_err(|err| work::failed(&err))?.len();
    if size > TEXT_MAX {
        return Err(Refused::TooLong);
    }
    if !is_sealed(text.as_fd()) {
        return Err(Refused::Unclear("the text is in no sealed memory file".into()));
    }
    // Into memory that nobody else has: whoever sealed the file may still
    // have it mapped to write.
    let new = read(&System, text, size).map_err(|err| work::failed(&err))?;
    let opened = check::opened(&System, &write.path, person);
    // One with several names would be parted from the others.
    let opened = opened.filter(|opened| opened.facts.links == 1);
    // One that runs as its owner whoever starts it is a program, which nobody
    // is asked about as a text.
    let opened = opened.filter(|opened| opened.facts.mode & AS_OWNER == 0);
    let opened = opened.filter(|opened| opened.facts.seen.same_content(&write.seen));
    let opened = opened.ok_or(Refused::Changed)?;
    let old = read(&System, &opened.file, opened.facts.seen.size).ok();
    let old = old.filter(|old| hash(old) == write.hash).ok_or(Refused::Changed)?;
    let name = split(&write.path).map_or_default(|(_, name)| name.to_owned());
    Ok(Looked { opened, name, old, new })
}

impl Looked {
    /// Writes the text that was read into the file that was looked at.
    pub(super) fn write(&self) -> Wrote {
        let Opened { folder, file, facts } = &self.opened;
        let old = Old { folder, name: &self.name, file, facts: *facts, hash: hash(&self.old) };
        write(&System, old, &self.new).map_or_else(Wrote::Not, Wrote::Done)
    }
}

/// The words to ask with. What the app sent has a part in none of them but
/// the numbers of lines.
pub(super) fn question(told: &Told, looked: &Looked, names: &Names) -> PlanWords {
    let Told { write, app } = told;
    let folder = split(&write.path).map_or("/", |(folder, _)| folder);
    let of = words::folder_words(folder, names);
    let of = if places::is_of_settings(folder) { format!("of {of}") } else { format!("in {of}") };
    let changes = changes(&looked.old, &looked.new).words();
    let changes = changes.unwrap_or_else(|| "no line changed".into());
    let asks = match app {
        Some(app) => format!("{} asks for it", words::quoted(app)),
        None => "a program that is no app asks for it".into(),
    };
    let back = write.back.then(|| "to undo what was done before".to_owned());
    let system = is_in(&write.path, "/system");
    PlanWords {
        heading: format!("Change a file {of}?"),
        what: vec![format!("{}, {changes}", named(&looked.name))],
        places: [format!("in {}", words::path_words(folder, names)), asks]
            .into_iter()
            .chain(back)
            .collect(),
        warnings: system.then(|| words::FOR_EVERYONE.to_owned()).into_iter().collect(),
    }
}

/// `name` as it stands before how many lines change, in quotation marks if
/// more of it than letters and digits could be read as part of that.
fn named(name: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-');
    if name.chars().all(is_plain) { words::listed_name(name) } else { words::quoted(name) }
}

/// The name that the prompt has for the app with this `id` and `name`: its
/// name, or its ID where that is none to go by.
pub(super) fn called(name: Option<String>, id: Option<String>) -> Option<String> {
    let is_one = |name: &String| name.chars().any(char::is_alphanumeric);
    name.filter(is_one).or(id).map(|name| words::clean(&name, NAME_MAX))
}

#[cfg(test)]
mod tests;
