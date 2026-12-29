// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! search(1): the files whose names or insides have the words, the best
//! first.
//!
//! findd(8) answers, from the index it keeps of the person's files, and
//! walks through folders that are in none. Where it cannot be reached, as
//! for root or over a sign-in without one, the command walks itself.

use std::io::{self, Write};
use std::ops::ControlFlow;

use finding::ask::{Answer, Ask, Does, Done, Find, Inside, MOST, Row, Status, Waits};
use finding::client::{Answers, Asks, connect, socket};
use finding::order::Why;
use finding::question::Question;
use finding::text::PlainText;
use finding::walk::{self, Look};
use serde::Serialize;
use sysapi::signal;

use crate::args::{Arg, Args};
use crate::diskhealth::grouped;
use crate::json;
use crate::util::{self, Fail, fail_with, human, own_user, shown, strip_os_error, usage};

/// The status when something keeps it from looking; 1 is for nothing
/// found, as grep(1) has it.
const TROUBLE: i32 = 2;

/// What is asked for on the command line.
#[derive(Debug, Default, PartialEq, Eq)]
struct Wants {
    typed: Vec<String>,
    folders: Vec<String>,
    inside: Inside,
    json: bool,
    /// Whether a null byte ends each path, and not a new line.
    null: bool,
    status: bool,
    again: Option<String>,
}

fn trouble(message: String) -> Fail {
    fail_with(TROUBLE, message)
}

/// `path` from the root, with no link in it, as the index has it.
fn whole(path: &str) -> Result<String, Fail> {
    let whole = std::fs::canonicalize(path)
        .map_err(|why| trouble(format!("{path}: {}", strip_os_error(&why))))?;
    if !whole.is_dir() {
        return Err(trouble(format!("{path} is not a folder")));
    }
    whole.into_os_string().into_string().map_err(|_| trouble(format!("{path} is not UTF-8")))
}

/// `key:value` as it may stand among the words, if it is a field there.
fn field(key: &str, value: &str, known: &str) -> Result<String, Fail> {
    let field = format!("{key}:{value}");
    if value.contains(char::is_whitespace) || !Question::read(&field).words.is_empty() {
        return Err(usage(format!("--{key} takes {known}, not '{value}'")));
    }
    Ok(field)
}

impl Wants {
    fn read(args: &mut Args) -> Result<Wants, Fail> {
        let mut wants = Wants::default();
        while let Some(arg) = args.next()? {
            match arg {
                Arg::Long(long) if long == "in" => wants.folders.push(args.text()?),
                Arg::Long(long) if long == "kind" => {
                    let known = "picture, video, song, document, text, archive, program, \
                                 folder, other or an ending such as pdf";
                    wants.typed.push(field("kind", &args.text()?, known)?);
                }
                Arg::Long(long) if long == "changed" => {
                    let known = "today, yesterday, week, month, year, a day such as 2026-12-24, \
                                 or >DAY or <DAY";
                    wants.typed.push(field("changed", &args.text()?, known)?);
                }
                Arg::Long(long) if long == "inside" => wants.inside = Inside::All,
                Arg::Long(long) if long == "names" => wants.inside = Inside::No,
                Arg::Long(long) if long == "json" => wants.json = true,
                Arg::Short('0') => wants.null = true,
                Arg::Long(long) if long == "null" => wants.null = true,
                Arg::Long(long) if long == "status" => wants.status = true,
                Arg::Long(long) if long == "again" => wants.again = Some(args.text()?),
                Arg::Operand(word) => {
                    let word = word.into_string();
                    wants.typed.push(word.map_err(|_| usage("the words are not UTF-8".into()))?);
                }
                other => return Err(args.unknown(&other)),
            }
        }
        if wants.json && wants.null {
            return Err(usage("--json and --null do not go together".into()));
        }
        let asks_other = wants.status || wants.again.is_some();
        if asks_other && !(wants.typed.is_empty() && wants.folders.is_empty()) {
            return Err(usage("--status and --again take no words".into()));
        }
        Ok(wants)
    }
}

/// Says on standard error how far a walk is, where a person sees it.
struct Progress {
    shows: bool,
    said: bool,
}

impl Progress {
    fn say(&mut self, folder: &str, seen: u64) {
        if self.shows {
            let folder = shown(folder);
            eprint!("\r\x1b[KLooking through {folder}, {} so far", grouped(seen.into()));
            self.said = true;
        }
    }

    fn end(&mut self) {
        if std::mem::take(&mut self.said) {
            eprint!("\r\x1b[K");
        }
    }
}

/// What was found, and what is to be said of it.
struct Found {
    rows: Vec<Row>,
    done: Done,
}

/// Has findd answer `find`.
fn ask(
    mut asks: Asks,
    answers: Answers,
    find: &Find,
    progress: &mut Progress,
) -> Result<Found, Fail> {
    let lost = |why: io::Error| trouble(format!("findd: {}", strip_os_error(&why)));
    asks.ask(Ask::Find(find.clone())).map_err(lost)?;
    let mut rows = Vec::new();
    for answered in answers {
        match answered.map_err(lost)?.answer {
            Answer::Found(more) => rows.extend(more),
            Answer::Looking { folder, seen } => progress.say(&folder, seen),
            Answer::Done(done) => return Ok(Found { rows, done }),
            Answer::Refused => return Err(trouble("findd does not take the question".into())),
            Answer::Lines(_) | Answer::Status(_) => {}
        }
    }
    Err(trouble("findd ended".into()))
}

/// Answers `find` without findd, by walking through its folders, or `home`.
fn look(find: &Find, home: &str, progress: &mut Progress) -> Found {
    let folders =
        if find.folders.is_empty() { vec![home.to_owned()] } else { find.folders.clone() };
    let now = util::now_ns() as i64 / 1_000_000_000;
    let mut rows = Vec::new();
    // It never breaks: whoever waits is this command itself.
    let mut say = |answer| {
        match answer {
            Answer::Found(more) => rows.extend(more),
            Answer::Looking { folder, seen } => progress.say(&folder, seen),
            _ => {}
        }
        ControlFlow::Continue(())
    };
    let mut found = walk::Found::default();
    for folder in &folders {
        let look =
            Look { folder, without: &[], hidden: find.hidden, question: &find.question, now };
        let _ = found.walk(&look, find, &mut PlainText, &mut say);
    }
    let _ = found.say_near(&mut say);
    found.done.walked = folders;
    Found { rows, done: found.done }
}

/// A file that was found, as `--json` has it.
#[derive(Serialize)]
struct File<'a> {
    path: &'a str,
    kind: &'static str,
    size: u64,
    #[serde(serialize_with = "json::serialize_time")]
    changed: i64,
    found_by: Why,
}

impl File<'_> {
    fn of(row: &Row) -> File<'_> {
        File {
            path: &row.path,
            kind: row.class.word(),
            size: row.size,
            changed: row.changed,
            found_by: row.why,
        }
    }
}

/// The document of `--json`.
#[derive(Serialize)]
struct Files<'a> {
    files: Vec<File<'a>>,
    found: u64,
    not_indexed: &'a [String],
    names_only: &'a [String],
    unread: u64,
    names_missing: bool,
    folders_unread: u64,
    first_folder_unread: Option<&'a str>,
    unchecked_for_quotes: u64,
}

impl Found {
    fn document(&self) -> Files<'_> {
        Files {
            files: self.rows.iter().map(File::of).collect(),
            found: self.done.found,
            not_indexed: &self.done.walked,
            names_only: &self.done.by_name,
            unread: self.done.unread,
            names_missing: self.done.half,
            folders_unread: self.done.unlisted,
            first_folder_unread: self.done.first_unlisted.as_deref(),
            unchecked_for_quotes: self.done.unproved,
        }
    }

    /// What there is to say beside the files, a line for each.
    fn notes(&self, find: &Find) -> Vec<String> {
        let mut notes = Vec::new();
        if self.rows.first().is_some_and(|row| row.why == Why::Near) {
            notes.push(format!("nothing has '{}', but these come near", find.question));
        }
        for folder in self.done.walked.iter().map(|folder| shown(folder)) {
            notes.push(if find.inside == Inside::All {
                format!(
                    "{folder} was looked through with the files' insides, as the index lacks them"
                )
            } else {
                format!(
                    "{folder} is not in the index: it was looked through by names alone; --inside \
                     reads the files too"
                )
            });
        }
        for folder in self.done.by_name.iter().map(|folder| shown(folder)) {
            notes.push(format!(
                "the index has only the names of the files in {folder}: --inside reads them too"
            ));
        }
        let more = self.done.found.saturating_sub(self.rows.len() as u64);
        if more > 0 {
            notes.push(format!("{} more were found: more words find fewer", grouped(more.into())));
        }
        if let Some(first) = self.done.first_unlisted.as_deref().map(shown) {
            notes.push(match self.done.unlisted {
                1 => format!("{first} could not be read"),
                count => format!(
                    "{} folders could not be read, the first of them {first}",
                    grouped(count.into())
                ),
            });
        }
        match self.done.unproved {
            0 => {}
            1 => notes.push("1 file was not read for the words in quotes".into()),
            count => notes.push(format!(
                "{} files were not read for the words in quotes",
                grouped(count.into())
            )),
        }
        if self.done.half {
            notes.push("the index does not have all names yet".into());
        } else if self.done.unread > 0 && find.inside != Inside::No {
            let unread = grouped(self.done.unread.into());
            notes.push(format!(
                "{unread} files were looked at by name alone, as they are not read yet"
            ));
        }
        notes
    }
}

/// How the index is, in words.
fn status_text(status: &Status) -> String {
    let count = |number: u64| grouped(number.into());
    let does = match status.does {
        Does::Nothing => return "There is no index: folders are looked through instead.\n".into(),
        Does::Names => format!("Collecting names: {} so far", count(status.names)),
        Does::Inside => format!(
            "Reading what is inside: {} of {}",
            count(status.read),
            count(status.read + status.unread)
        ),
        Does::Waits(why) => {
            let why = match why {
                Waits::Battery => "until the computer has power",
                Waits::Saving => "while the computer saves power",
                Waits::Full => "until the drive has room",
                Waits::Large => "since the index is as large as it may be",
                Waits::Drive => "since the index could not be written",
            };
            format!("Reading what is inside waits {why}: {} files are left", count(status.unread))
        }
        Does::Keeps => "Everything is in the index".into(),
    };
    let mut text = format!(
        "{does}.\n{} files and folders by name, {} read, {} on the drive\n",
        count(status.names),
        count(status.read),
        human(status.bytes, false)
    );
    for (what, folders) in [("In it", &status.folders), ("Left out", &status.left_out)] {
        for folder in folders {
            text.push_str(&format!("{what}: {}\n", shown(folder)));
        }
    }
    if status.unwatched > 0 {
        text.push_str(&format!(
            "{} folders are looked at every 15 minutes, as there are too many to watch\n",
            count(status.unwatched)
        ));
    }
    if status.broken.is_some() {
        text.push_str("The index was damaged, and is made again\n");
    }
    text
}

/// The document of `--status --json`.
#[derive(Serialize)]
struct Index<'a> {
    does: &'static str,
    waits_for: Option<Waits>,
    names: u64,
    read: u64,
    unread: u64,
    bytes: u64,
    folders: &'a [String],
    left_out: &'a [String],
    unwatched: u64,
    damaged: Option<String>,
}

impl Index<'_> {
    fn new(status: &Status) -> Index<'_> {
        let (does, waits_for) = match status.does {
            Does::Nothing => ("nothing", None),
            Does::Names => ("names", None),
            Does::Inside => ("inside", None),
            Does::Waits(why) => ("waits", Some(why)),
            Does::Keeps => ("keeps", None),
        };
        Index {
            does,
            waits_for,
            names: status.names,
            read: status.read,
            unread: status.unread,
            bytes: status.bytes,
            folders: &status.folders,
            left_out: &status.left_out,
            unwatched: status.unwatched,
            damaged: status.broken.map(json::time),
        }
    }
}

/// Has findd do `--status` or `--again`, which nobody else can: what there
/// is to print.
fn ask_index(wants: &Wants) -> Result<String, Fail> {
    let lost = |why: io::Error| {
        trouble(format!("the index cannot be reached, findd(8): {}", strip_os_error(&why)))
    };
    let (mut asks, mut answers) = connect(&socket(own_user())).map_err(lost)?;
    let again = wants.again.as_deref().map(whole).transpose()?;
    let ask = match &again {
        Some(folder) => Ask::Again { folder: Some(folder.clone()) },
        None => Ask::Status,
    };
    asks.ask(ask).map_err(lost)?;
    let ended = || lost(io::ErrorKind::UnexpectedEof.into());
    match answers.next().ok_or_else(ended)?.map_err(lost)?.answer {
        Answer::Status(status) if wants.json => Ok(json::line(&Index::new(&status))? + "\n"),
        Answer::Status(status) => Ok(status_text(&status)),
        Answer::Refused => {
            Err(trouble(format!("{} is not in the index", shown(&again.unwrap_or_default()))))
        }
        _ => Ok(String::new()),
    }
}

/// Does `work`, which writes to findd, without being ended by the kernel
/// when that has closed its end; the pipe of the output still ends the
/// command.
fn with_findd<T>(work: impl FnOnce() -> T) -> Result<T, Fail> {
    let set = |done: io::Result<()>| done.map_err(|why| trouble(why.to_string()));
    set(signal::ignore(libc::SIGPIPE))?;
    let done = work();
    set(signal::restore_default(libc::SIGPIPE))?;
    Ok(done)
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let wants = Wants::read(args)?;
    if wants.status || wants.again.is_some() {
        let answer = with_findd(|| ask_index(&wants))??;
        print!("{answer}");
        return Ok(0);
    }
    let question = Question::read(&wants.typed.join(" "));
    if question.is_empty() {
        return Err(usage("it takes the words to look for".into()));
    }
    let folders =
        wants.folders.iter().map(|folder| whole(folder)).collect::<Result<Vec<_>, _>>()?;
    let find = Find { question, folders, inside: wants.inside, hidden: false, most: MOST };
    let mut progress = Progress { shows: util::is_terminal(io::stderr()), said: false };
    let found = with_findd(|| match connect(&socket(own_user())) {
        Ok((asks, answers)) => ask(asks, answers, &find, &mut progress),
        Err(_) => {
            let home = util::user_home(own_user()).unwrap_or_else(|| "/".into());
            Ok(look(&find, &home, &mut progress))
        }
    })?;
    progress.end();
    let mut found = found?;
    found
        .rows
        .sort_by_cached_key(|row| (row.rank(&find.question, &find.folders), row.path.clone()));
    if wants.json {
        json::print(&found.document())?;
    } else {
        for note in found.notes(&find) {
            eprintln!("search: {note}");
        }
        let end = if wants.null { b"\0" } else { b"\n" };
        let is_seen = util::is_terminal(io::stdout());
        let mut out = io::BufWriter::new(io::stdout().lock());
        let mut write = |bytes: &[u8]| {
            let written: io::Result<()> = out.write_all(bytes);
            written.map_err(|why| trouble(format!("the files: {}", strip_os_error(&why))))
        };
        for row in &found.rows {
            if is_seen {
                write(shown(&row.path).as_bytes())?;
            } else {
                write(row.path.as_bytes())?;
            }
            write(end)?;
        }
        out.flush().map_err(|why| trouble(format!("the files: {}", strip_os_error(&why))))?;
    }
    Ok(i32::from(found.rows.is_empty()))
}

#[cfg(test)]
mod tests {
    use finding::class::Class;

    use super::*;

    fn read(words: &[&str]) -> Result<Wants, String> {
        let mut args = Args::new("search", words.iter().map(Into::into).collect());
        Wants::read(&mut args).map_err(|fail| fail.message)
    }

    fn row(path: &str, why: Why) -> Row {
        Row { path: path.into(), class: Class::Text, size: 5, changed: 86_400, why, opened: 0 }
    }

    fn find(typed: &str, inside: Inside) -> Find {
        Find { question: Question::read(typed), inside, most: MOST, ..Find::default() }
    }

    #[test]
    fn the_words_and_the_options_make_one_question() {
        let wants = read(&["tax", "--kind", "pdf", "--changed=>2026-01-01", "return"]).unwrap();
        assert_eq!(wants.typed.join(" "), "kind:pdf changed:>2026-01-01 tax return");
        assert_eq!((wants.inside, wants.json, wants.null), (Inside::Index, false, false));
        let wants = read(&["--names", "-0", "--in", "a", "--in=b", "--", "tax", "-old"]).unwrap();
        assert_eq!(wants.typed, ["tax", "-old"]);
        assert_eq!(
            (wants.folders, wants.inside, wants.null),
            (vec!["a".into(), "b".into()], Inside::No, true)
        );
    }

    #[test]
    fn what_makes_no_question_is_refused() {
        for (words, said) in [
            (&["--kind", "a b"][..], "--kind takes picture"),
            (&["--kind", "p/q"], "not 'p/q'"),
            (&["--changed", "never"], "--changed takes today"),
            (&["--json", "--null", "tax"], "do not go together"),
            (&["--status", "tax"], "take no words"),
            (&["--old", "tax"], "unrecognized option '--old'"),
        ] {
            let why = read(words).unwrap_err();
            assert!(why.contains(said), "{words:?}: {why}");
        }
    }

    #[test]
    fn a_folder_in_no_index_and_files_not_read_yet_are_told_of() {
        let done = Done {
            found: 1_201,
            walked: vec!["/volumes/\x1b[2Ja".into()],
            by_name: vec!["/users/ana/site/src".into()],
            unread: 3,
            half: false,
            ..Done::default()
        };
        let found = Found { rows: vec![row("/volumes/a/tax", Why::Same)], done };
        assert_eq!(
            found.notes(&find("tax", Inside::Index)),
            [
                "/volumes/?[2Ja is not in the index: it was looked through by names alone; --inside \
                 reads the files too",
                "the index has only the names of the files in /users/ana/site/src: --inside reads \
                 them too",
                "1,200 more were found: more words find fewer",
                "3 files were looked at by name alone, as they are not read yet",
            ]
        );
        let all = found.notes(&find("tax", Inside::All));
        assert_eq!(
            all[0],
            "/volumes/?[2Ja was looked through with the files' insides, as the index lacks them"
        );
        let closed = Some("/volumes/a/\x1b[2Jold".to_owned());
        let done = Done { found: 0, unlisted: 1, first_unlisted: closed, ..Done::default() };
        let one = Found { rows: Vec::new(), done: done.clone() };
        assert_eq!(one.notes(&find("tax", Inside::No)), ["/volumes/a/?[2Jold could not be read"]);
        let done = Done { unlisted: 2, unproved: 100, ..done };
        let more = Found { rows: Vec::new(), done };
        assert_eq!(
            more.notes(&find("tax", Inside::Index)),
            [
                "2 folders could not be read, the first of them /volumes/a/?[2Jold",
                "100 files were not read for the words in quotes",
            ]
        );
        let near = Found {
            rows: vec![row("/a/tax", Why::Near)],
            done: Done { found: 1, ..Done::default() },
        };
        let notes = near.notes(&find("tex", Inside::No));
        assert_eq!(notes, ["nothing has 'tex', but these come near"]);
    }

    #[test]
    fn how_the_index_is_reads_as_sentences() {
        let status = Status {
            does: Does::Waits(Waits::Battery),
            names: 201_033,
            read: 12_400,
            unread: 17_700,
            bytes: 23 << 20,
            folders: vec!["/users/ana".into()],
            left_out: vec!["/users/ana/old".into()],
            ..Status::default()
        };
        assert_eq!(
            status_text(&status),
            "Reading what is inside waits until the computer has power: 17,700 files are left.\n\
             201,033 files and folders by name, 12,400 read, 23M on the drive\n\
             In it: /users/ana\n\
             Left out: /users/ana/old\n"
        );
    }

    #[test]
    fn the_documents_have_the_fields_of_the_manual_page() {
        let done = Done {
            found: 1,
            walked: vec!["/volumes/a".into()],
            by_name: vec!["/users/ana/site/src".into()],
            unread: 3,
            half: false,
            ..Done::default()
        };
        let found = Found { rows: vec![row("/volumes/a/tax.txt", Why::Begins)], done };
        let line = json::line(&found.document()).unwrap();
        json::assert_golden(&line, include_str!("../tests/json/search.json"));
        let status = Status {
            does: Does::Waits(Waits::Saving),
            folders: vec!["/users/ana".into()],
            broken: Some(86_400),
            ..Status::default()
        };
        let line = json::line(&Index::new(&status)).unwrap();
        json::assert_golden(&line, include_str!("../tests/json/search-status.json"));
    }
}
