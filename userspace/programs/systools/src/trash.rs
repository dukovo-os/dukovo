// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! trash(1): the Trash from a terminal. docd(8) does the work, as for Atlas
//! and the desktop, so there is one Trash and one history: what is thrown
//! away here can be undone there.

pub(crate) mod service;
#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use file_work::ask::{Ask, End, Items, Trashed, Work};
use file_work::plan::{Act, Item};
use file_work::said::How;
use serde::Serialize;

use crate::args::{Arg, Args};
use crate::json;
use crate::log;
use crate::prompt;
use crate::util::{self, Fail, fail, usage};
use service::Service;

/// What is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Throw,
    List,
    PutBack,
    Delete,
    Empty,
}

pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let (mut does, mut yes, mut json) = (Does::Throw, false, false);
    let mut operands = Vec::new();
    while let Some(arg) = args.next()? {
        let other = match &arg {
            Arg::Long(long) => match long.as_str() {
                "list" => Does::List,
                "put-back" => Does::PutBack,
                "delete" => Does::Delete,
                "empty" => Does::Empty,
                "json" => {
                    json = true;
                    continue;
                }
                "yes" => {
                    yes = true;
                    continue;
                }
                _ => return Err(args.unknown(&arg)),
            },
            Arg::Short('y') => {
                yes = true;
                continue;
            }
            Arg::Operand(operand) => {
                operands.push(operand.clone());
                continue;
            }
            Arg::Short(_) => return Err(args.unknown(&arg)),
        };
        if does != Does::Throw && does != other {
            return Err(usage(
                "only one of --list, --put-back, --delete and --empty at a time".into(),
            ));
        }
        does = other;
    }
    if json && does != Does::List {
        return Err(usage("--json goes with --list".into()));
    }
    if yes && !matches!(does, Does::Delete | Does::Empty) {
        return Err(usage("--yes goes with --delete and --empty".into()));
    }
    match (does, operands.as_slice()) {
        (Does::List, []) => list(json),
        (Does::Empty, []) => empty(None, yes),
        (Does::Empty, [drive]) => empty(Some(drive), yes),
        (Does::List, _) => Err(usage("--list takes no file".into())),
        (Does::Empty, _) => Err(usage("--empty takes one drive at the most".into())),
        (_, []) => Err(usage("no file given".into())),
        (Does::Throw, files) => throw_away(files),
        (Does::PutBack | Does::Delete, things) => with_some(does, things, yes),
    }
}

/// `trash FILE...`. What cannot be is said, and the others go.
fn throw_away(files: &[OsString]) -> Result<i32, Fail> {
    let mut code = 0;
    let mut items = Vec::new();
    for file in files {
        match whole(file) {
            Ok(path) => items.push(Item::new(path)),
            Err(why) => {
                complain(&format!("{}: {why}", shown(&file.to_string_lossy())));
                code = 1;
            }
        }
    }
    if items.is_empty() {
        return Ok(code);
    }
    Ok(code.max(works(&mut Service::connect()?, Act::Trash, items)?))
}

/// The whole path of `file`, which is there. A link is itself, not what it
/// leads to.
fn whole(file: &OsStr) -> Result<String, String> {
    let bare = without_end(file.as_bytes());
    // `Path` passes over a last `.`.
    let is_dot = bare.ends_with(b"/.");
    let bare = Path::new(OsStr::from_bytes(bare));
    let name = bare.file_name().filter(|_| !is_dot).ok_or("its path has to end in a name")?;
    let folder = bare.parent().filter(|folder| !folder.as_os_str().is_empty());
    let path = std::fs::canonicalize(folder.unwrap_or(Path::new(".")))
        .map(|folder| folder.join(name))
        .and_then(|path| std::fs::symlink_metadata(&path).map(|_| path))
        .map_err(|err| util::strip_os_error(&err))?;
    path.into_os_string().into_string().map_err(|_| "its name is not UTF-8".into())
}

/// `path` without the slashes that shells put behind a folder's name.
fn without_end(path: &[u8]) -> &[u8] {
    let end = path.iter().rposition(|&byte| byte != b'/').map_or(0, |last| last + 1);
    // All slashes: the folder at the top.
    if end == 0 { &path[..path.len().min(1)] } else { &path[..end] }
}

/// `trash --list`: what went last first.
fn list(json: bool) -> Result<i32, Fail> {
    let mut there = Service::connect()?.trash()?;
    newest_first(&mut there);
    if json {
        json::print(&document(&there))?;
    } else if there.is_empty() {
        println!("The Trash is empty.");
    } else {
        print!("{}", table(&there));
    }
    Ok(0)
}

fn newest_first(there: &mut [Trashed]) {
    there.sort_by(|one, other| other.when.cmp(&one.when).then_with(|| one.at.cmp(&other.at)));
}

/// The list as a table, with a slash behind each folder.
fn table(there: &[Trashed]) -> String {
    let mut text = format!("{:<19}  {:<10}  {:>6}  WAS\n", "DELETED", "GOES", "SIZE");
    for thing in there {
        let when = thing.when.as_deref().unwrap_or("-").replace('T', " ");
        let goes = thing.until.map_or("-".into(), |at| util::local_time(at, "%Y-%m-%d"));
        let size = if thing.folder { "-".into() } else { util::human(thing.size, false) };
        // Where it was is not always known: then where it is.
        let was = shown(thing.from.as_deref().unwrap_or(&thing.at));
        let end = if thing.folder { "/" } else { "" };
        text += &format!("{when:<19}  {goes:<10}  {size:>6}  {was}{end}\n");
    }
    text
}

/// What `trash --list --json` prints.
#[derive(Serialize)]
struct Document<'a> {
    items: Vec<Row<'a>>,
}

#[derive(Serialize)]
struct Row<'a> {
    path: &'a str,
    was: Option<&'a str>,
    deleted: Option<String>,
    goes: Option<String>,
    folder: bool,
    /// Of a file: a folder is not counted.
    size: Option<u64>,
    drive: &'a str,
}

fn document(there: &[Trashed]) -> Document<'_> {
    let items = there.iter().map(|thing| Row {
        path: &thing.at,
        was: thing.from.as_deref(),
        deleted: thing.when.as_deref().and_then(seconds).map(json::time),
        goes: thing.until.map(json::time),
        folder: thing.folder,
        size: (!thing.folder).then_some(thing.size),
        drive: &thing.drive,
    });
    Document { items: items.collect() }
}

/// The seconds from 1970 of `when`, which the Trash has by the clocks here.
fn seconds(when: &str) -> Option<i64> {
    let ns = log::parse_time(when, util::now_ns(), false).ok()?;
    i64::try_from(ns / 1_000_000_000).ok()
}

/// `trash --put-back` and `trash --delete`, of the things in the Trash that
/// `words` name.
fn with_some(does: Does, words: &[OsString], yes: bool) -> Result<i32, Fail> {
    let mut service = Service::connect()?;
    let mut there = service.trash()?;
    newest_first(&mut there);
    let mut code = 0;
    let mut chosen: Vec<&Trashed> = Vec::new();
    for word in words {
        let found = named(&there, word).and_then(|thing| {
            let is_lost = does == Does::PutBack && thing.from.is_none();
            if is_lost {
                Err(format!("nobody knows where it was: it is {}", thing.at))
            } else {
                Ok(thing)
            }
        });
        match found {
            Ok(thing) if chosen.iter().any(|chose| chose.at == thing.at) => {}
            Ok(thing) => chosen.push(thing),
            Err(why) => {
                complain(&format!("{}: {why}", shown(&word.to_string_lossy())));
                code = 1;
            }
        }
    }
    let Some(first) = chosen.first() else { return Ok(code) };
    let items = chosen.iter().map(|thing| Item::new(thing.at.as_str())).collect();
    if does == Does::PutBack {
        return Ok(code.max(works(&mut service, Act::PutBack, items)?));
    }
    let what = match chosen.len() {
        1 => shown(first.from.as_deref().unwrap_or(&first.at)),
        count => format!("{count} items"),
    };
    if !yes && !prompt::confirm(&format!("Delete {what} for good? This cannot be undone.")) {
        return Ok(1);
    }
    Ok(code.max(works(&mut service, Act::Delete, items)?))
}

/// The thing in the Trash, whose rows have the newest first, that `word`
/// names: by the path it had, by its name if only one place had that, or by
/// its path in the Trash.
fn named<'a>(there: &'a [Trashed], word: &OsStr) -> Result<&'a Trashed, String> {
    let word = OsStr::from_bytes(without_end(word.as_bytes()));
    let path = once(Path::new(word));
    let by_path = |thing: &&Trashed| {
        thing.from.as_deref().is_some_and(|from| Path::new(from) == path)
            || Path::new(&thing.at) == path
    };
    if let Some(thing) = there.iter().find(by_path) {
        return Ok(thing);
    }
    let by_name = |thing: &&Trashed| {
        let called = Path::new(thing.from.as_deref().unwrap_or(&thing.at)).file_name();
        called == Some(word)
    };
    let mut found = there.iter().filter(by_name);
    let first = found.next().ok_or("it is not in the Trash")?;
    match found.find(|other| other.from != first.from) {
        None => Ok(first),
        Some(other) => Err(format!(
            "there are several, say which: {}, {}",
            shown(first.from.as_deref().unwrap_or(&first.at)),
            shown(other.from.as_deref().unwrap_or(&other.at)),
        )),
    }
}

/// The whole path `path` had, though its folder may be gone too.
fn once(path: &Path) -> PathBuf {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    let folder = std::fs::canonicalize(folder.unwrap_or(Path::new("."))).ok();
    match folder.zip(path.file_name()) {
        Some((folder, name)) => folder.join(name),
        None => std::path::absolute(path).unwrap_or_else(|_| path.to_owned()),
    }
}

/// `trash --empty [DRIVE]`.
fn empty(drive: Option<&OsString>, yes: bool) -> Result<i32, Fail> {
    let mut service = Service::connect()?;
    let there = service.trash()?;
    let drive = drive.map(|drive| place(&drive.to_string_lossy()));
    if let Some(drive) = drive.as_ref().filter(|drive| !Path::new(drive).is_dir()) {
        return Err(fail(format!("{}: there is no drive there", shown(drive))));
    }
    let count = there.iter().filter(|row| drive.as_ref().is_none_or(|at| *at == row.drive)).count();
    if count == 0 {
        println!("The Trash is empty.");
        return Ok(0);
    }
    let what = if count == 1 { "the one item".into() } else { format!("the {count} items") };
    let question = format!("Delete {what} in the Trash for good? This cannot be undone.");
    if !yes && !prompt::confirm(&question) {
        return Ok(1);
    }
    service.work(Ask::Empty { drive }).map(|end| tells(&end))
}

/// Where the drive `word`, a name or a path, is attached.
fn place(word: &str) -> String {
    match word.trim_end_matches('/') {
        "" => "/".into(),
        path if path.starts_with('/') => path.into(),
        name => format!("/volumes/{name}"),
    }
}

/// Has `act` done with `items`, and says what was left out. The exit status
/// is 0 when nothing was.
fn works(service: &mut Service, act: Act, items: Vec<Item>) -> Result<i32, Fail> {
    let items = Items { items, more: false };
    service
        .work(Ask::Do(Work { act, items, check: false, ledger: None, client: None }))
        .map(|end| tells(&end))
}

fn tells(end: &End) -> i32 {
    for left in &end.left {
        complain(&format!("{}: {}", shown(&left.path), service::why(&left.why)));
    }
    let more = end.ended.left.saturating_sub(end.left.len() as u64);
    if more > 0 {
        complain(&format!("and {more} more"));
    }
    let is_whole = end.ended.left == 0 && end.ended.stayed == 0 && end.ended.how == How::Done;
    i32::from(!is_whole)
}

/// Says to standard error what is in the way, while the rest goes on.
fn complain(what: &str) {
    eprintln!("trash: {what}");
}

/// A path as a terminal may show it: a name can hold any character but a
/// slash.
fn shown(path: &str) -> String {
    path.replace(char::is_control, "?")
}
