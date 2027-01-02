// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A child with less than its app (ADR 1472): `bundle run-less`.
//!
//! A program of an app's that the app starts itself has all that the app has.
//! For one that is to have less, the app asks at the socket
//! [`sysapi::less::AT`] of its view, in the words of [`sysapi::less`]. What
//! answers is a process of this program's, which builds a view from nothing
//! for each child, and runs it in a resource domain of its own:
//!
//! - this file reads what an app asks for and holds it to the limits
//!   ([`plan`]),
//! - [`offer`] is the runner's part: the socket, and a thread that starts this
//!   process when the app first connects, so that an app that never asks costs
//!   no process,
//! - [`serving`] waits for the callers, the children and their time,
//! - [`kernel`] makes the domain and the view and starts the program.
//!
//! A folder comes as a descriptor that the app has open, never as a name: so a
//! child cannot have what its app has not, and there is no path that could
//! lead elsewhere between a look and its use. The program is opened through
//! the child's own view for the same reason.
//!
//! It is a process and not a thread of the runner's, as building a view takes
//! slots that no other thread may open anything in (`run::sandbox`), and it has
//! one thread, since its [`Keeper`](super::own_domain::Keeper) is a copy of it.
//!
//! An app is told why a child was not started ([`sysapi::less::Refused`]).
//! Where nothing answers at all, the runner says why on the standard error
//! ("no child with less: ...").

use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

use manifest::unseen::hides_characters;
use serde::Deserialize;
use sysapi::fd::Standard;
use sysapi::less::{
    ARGUMENTS_MOST, FILES_MOST, FOLDERS_MOST, HOME, MEMORY_MOST, Refused, SmallFile, TEXT_MOST,
    THREADS_MOST, VARIABLES_MOST, Why,
};

use crate::args::{Arg, Args};
use crate::util::{Fail, fail, usage};

mod kernel;
pub(crate) mod offer;
mod serving;

/// The subcommand of the process that starts an app's children.
pub(crate) const WORD: &str = "run-less";

/// A child's input, output and error output.
const STREAMS: usize = 3;

/// The longest path, as the kernel has it.
const PATH_MOST: usize = 4096;

/// What a view holds of the system's. No folder of an app's goes at one, in
/// one or above one, so that a child's `git` is the system's own.
const SYSTEMS: [&str; 6] =
    ["/system", "/devices", "/processes", "/kernel", "/tmp", "/applications"];

/// A request, as an app sends it. It has no `Debug`, as the texts of its files
/// may be secrets.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    program: String,
    arguments: Vec<String>,
    environment: Vec<(String, String)>,
    #[serde(rename = "in")]
    starts_in: Option<String>,
    folders: Vec<Place>,
    files: Vec<Text>,
    network: bool,
    memory: u64,
    threads: u32,
    seconds: Option<u32>,
    gives_way: bool,
}

/// Where a folder goes, whose descriptor is at the same place in its list.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Place {
    at: String,
    change: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    at: String,
    text: String,
}

/// A child to start, within the limits.
#[derive(Debug)]
struct Plan {
    program: String,
    arguments: Vec<String>,
    environment: Vec<(String, String)>,
    starts_in: String,
    folders: Vec<Place>,
    files: Vec<SmallFile>,
    network: bool,
    memory: u64,
    threads: u32,
    time: Option<Duration>,
    gives_way: bool,
}

fn wrong(words: impl Into<String>) -> Refused {
    Refused::new(Why::Wrong, words)
}

/// What `line` asks for.
///
/// What is wrong with it is said by its place alone: serde's own words quote
/// what stands there, which may be a secret.
fn read(line: &[u8]) -> Result<Request, Refused> {
    serde_json::from_slice(line).map_err(|error| {
        wrong(format!("the request does not read, from its byte {} on", error.column()))
    })
}

/// Holds `request`, with which `descriptors` descriptors came, to the limits.
fn plan(request: Request, descriptors: usize) -> Result<Plan, Refused> {
    let Request { program, arguments, environment, starts_in, folders, files, .. } = request;
    if descriptors != STREAMS + folders.len() {
        return Err(Refused::new(
            Why::Folder,
            "each folder is to come open, after the three streams, and nothing else",
        ));
    }
    if folders.len() > FOLDERS_MOST {
        return Err(Refused::new(
            Why::Folder,
            format!("a child has {FOLDERS_MOST} folders at most"),
        ));
    }
    whole_path(&program).map_err(|why| Refused::new(Why::Program, format!("{program:?} {why}")))?;
    if arguments.len() > ARGUMENTS_MOST {
        return Err(wrong(format!("a child takes {ARGUMENTS_MOST} arguments at most")));
    }
    if environment.len() > VARIABLES_MOST {
        return Err(wrong(format!("a child takes {VARIABLES_MOST} variables at most")));
    }
    if environment.iter().any(|(name, _)| name.is_empty() || name.contains('=')) {
        return Err(wrong("a variable has no name, or one with a = in it"));
    }
    let variables = environment.iter().flat_map(|(name, value)| [name, value]);
    if arguments.iter().chain(variables).any(|text| text.contains('\0')) {
        return Err(wrong("an argument or a variable has a zero byte in it"));
    }
    let starts_in = starts_in.unwrap_or_else(|| HOME.into());
    whole_path(&starts_in)
        .map_err(|why| Refused::new(Why::Folder, format!("{starts_in:?} {why}")))?;
    fits_folders(&folders)?;
    fits_files(&files)?;
    let Request { network, memory, threads, seconds, gives_way, .. } = request;
    if memory == 0 || memory > MEMORY_MOST {
        return Err(wrong(format!("a child has {MEMORY_MOST} bytes of memory at most, and some")));
    }
    if threads == 0 || threads > THREADS_MOST {
        return Err(wrong(format!("a child has {THREADS_MOST} threads at most, and one at least")));
    }
    if seconds == Some(0) {
        return Err(wrong("a child has one second at least"));
    }
    let time = seconds.map(|seconds| Duration::from_secs(seconds.into()));
    let files = files.into_iter().map(|Text { at, text }| SmallFile { at, text }).collect();
    Ok(Plan {
        program,
        arguments,
        environment,
        starts_in,
        folders,
        files,
        network,
        memory,
        threads,
        time,
        gives_way,
    })
}

/// Whether each of `folders` is where an app may put one.
fn fits_folders(folders: &[Place]) -> Result<(), Refused> {
    for (index, Place { at, .. }) in folders.iter().enumerate() {
        let refused = |why: &str| Err(Refused::new(Why::Folder, format!("{at:?} {why}")));
        if let Err(why) = whole_path(at) {
            return refused(why);
        }
        if at == "/" || SYSTEMS.iter().any(|systems| meet(at, systems)) {
            return refused("is the system's own place in a child's view");
        }
        if folders[..index].iter().any(|other| meet(at, &other.at)) {
            return refused("is in another folder of the child's, or holds one");
        }
    }
    Ok(())
}

/// Whether each of `files` is one that can be made in the child's `/tmp`.
fn fits_files(files: &[Text]) -> Result<(), Refused> {
    if files.len() > FILES_MOST {
        return Err(wrong(format!("a child takes {FILES_MOST} small files at most")));
    }
    if files.iter().map(|file| file.text.len()).sum::<usize>() > TEXT_MOST {
        return Err(wrong(format!("the small files hold {TEXT_MOST} bytes together at most")));
    }
    for (index, Text { at, .. }) in files.iter().enumerate() {
        if let Err(why) = whole_path(at) {
            return Err(wrong(format!("{at:?} {why}")));
        }
        if !at.starts_with("/tmp/") || at == HOME {
            return Err(wrong(format!("a small file goes below /tmp, and {at:?} is none")));
        }
        if files[..index].iter().any(|other| meet(at, &other.at)) {
            return Err(wrong(format!("{at:?} is there twice, or in another small file")));
        }
    }
    Ok(())
}

/// Whether `path` is a whole one that leads down alone: what is wrong with it
/// if not.
fn whole_path(path: &str) -> Result<(), &'static str> {
    if path.len() > PATH_MOST {
        return Err("is longer than a path may be");
    }
    if hides_characters(path) {
        return Err("has a character that nobody sees");
    }
    let Some(below) = path.strip_prefix('/') else { return Err("does not start with a /") };
    if !below.is_empty() && below.split('/').any(|name| matches!(name, "" | "." | "..")) {
        return Err("has an empty name, a . or a .. in it");
    }
    Ok(())
}

/// Whether two paths are the same place, or one holds the other.
fn meet(one: &str, other: &str) -> bool {
    let (short, long) = if one.len() < other.len() { (one, other) } else { (other, one) };
    long.strip_prefix(short).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A child's streams and folders, each in its place.
type Given = ([OwnedFd; STREAMS], Vec<OwnedFd>);

/// Looks at what came with a request: each of the first three is a pipe, a
/// plain file or the null device `null`, and each one after them a folder.
///
/// A child that had a terminal could type into it, and by a socket it could be
/// handed more than it has.
fn sort(descriptors: Vec<OwnedFd>, null: u64) -> Result<Given, Refused> {
    let unread = |error: io::Error| Refused::new(Why::Failed, format!("what it is given: {error}"));
    let mut descriptors = descriptors.into_iter();
    let streams: Vec<OwnedFd> = descriptors.by_ref().take(STREAMS).collect();
    let folders: Vec<OwnedFd> = descriptors.collect();
    for stream in &streams {
        let status = sysapi::dir::stat(stream).map_err(unread)?;
        let fits = match status.st_mode & libc::S_IFMT {
            libc::S_IFIFO | libc::S_IFREG => true,
            libc::S_IFCHR => status.st_rdev == null,
            _ => false,
        };
        if !fits {
            return Err(wrong("a child's input and outputs are pipes, files or the null device"));
        }
    }
    for folder in &folders {
        if sysapi::dir::stat(folder).map_err(unread)?.st_mode & libc::S_IFMT != libc::S_IFDIR {
            return Err(Refused::new(Why::Folder, "what came for a folder is none"));
        }
    }
    let streams = streams.try_into().map_err(|_| wrong("a child has three streams"))?;
    Ok((streams, folders))
}

/// What of a caller's words is read at once.
const READ_AT_ONCE: usize = 32 << 10;

/// What a caller sent that is no whole line yet, and the descriptors that came
/// with it.
#[derive(Default)]
struct Line {
    bytes: Vec<u8>,
    descriptors: Vec<OwnedFd>,
}

/// Why nothing more is read of a caller.
#[derive(Debug, PartialEq, Eq)]
enum Over {
    /// The connection is at its end.
    Gone,
    /// The line is longer than it may be.
    TooLong,
}

impl Line {
    /// Reads once of what waits on `connection`, for a line of `most` bytes at
    /// most, and keeps `keep` descriptors of those that came, the others
    /// closed. The line without its end, once it is there.
    fn read(
        &mut self,
        connection: &UnixStream,
        most: usize,
        keep: usize,
    ) -> Result<Option<Vec<u8>>, Over> {
        if let Some(line) = self.take(most)? {
            return Ok(Some(line));
        }
        // One byte past the limit says that it is passed.
        let mut part = vec![0; READ_AT_ONCE.min(most + 1 - self.bytes.len())];
        let descriptors = &mut self.descriptors;
        match sysapi::net::receive_with_fds_now(connection, &mut part, descriptors, keep) {
            Ok(0) => return Err(Over::Gone),
            Ok(read) => self.bytes.extend_from_slice(&part[..read]),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(_) => return Err(Over::Gone),
        }
        self.take(most)
    }

    /// The first line of what was read, if it is whole.
    fn take(&mut self, most: usize) -> Result<Option<Vec<u8>>, Over> {
        match self.bytes.iter().take(most + 1).position(|byte| *byte == b'\n') {
            Some(end) => {
                let rest = self.bytes.split_off(end + 1);
                let mut line = std::mem::replace(&mut self.bytes, rest);
                line.pop();
                Ok(Some(line))
            }
            None if self.bytes.len() > most => Err(Over::TooLong),
            None => Ok(None),
        }
    }
}

/// What `bundle run-less` is to do.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    app: String,
    outbound: bool,
    local: bool,
}

const NOT_BY_HAND: &str = "bundle run starts run-less itself, for an app that starts a child";

impl Asked {
    fn read(args: &mut Args) -> Result<Asked, Fail> {
        let (mut asked, mut operands) = (Asked::default(), Vec::new());
        while let Some(arg) = args.next()? {
            match arg {
                Arg::Long(word) if word == "outbound" => asked.outbound = true,
                Arg::Long(word) if word == "local" => asked.local = true,
                Arg::Operand(word) => operands.push(word.to_string_lossy().into_owned()),
                _ => return Err(usage(NOT_BY_HAND.into())),
            }
        }
        let Ok([app]) = <[String; 1]>::try_from(operands) else {
            return Err(usage(NOT_BY_HAND.into()));
        };
        Ok(Asked { app, ..asked })
    }
}

/// `bundle run-less`: waits at the socket that comes on the connection that is
/// the standard input, and starts the app's children until that connection
/// closes.
pub(crate) fn main(args: &mut Args) -> Result<i32, Fail> {
    let asked = Asked::read(args)?;
    let failed = |err: io::Error| fail(format!("{}: run-less: {err}", asked.app));
    let runner = UnixStream::from(sysapi::fd::take_standard(Standard::Input).map_err(failed)?);
    let mut fds = Vec::new();
    let read = sysapi::net::receive_with_fds(&runner, &mut [0; 1], &mut fds, 1);
    // The app's runner has ended already.
    if read.map_err(failed)? == 0 {
        return Ok(0);
    }
    let Some(listener) = fds.pop() else { return Err(usage(NOT_BY_HAND.into())) };
    // What the person types in the app's terminal is not for its children.
    sysapi::process::new_session().map_err(failed)?;
    let null = std::fs::metadata("/devices/null").map_err(failed)?.rdev();
    // First, so that the end of no process of its own is missed.
    let woken = serving::woken_by_children().map_err(failed)?;
    let mut children = kernel::Kernel::new(asked.outbound, asked.local)
        .map_err(|why| fail(format!("{}: run-less: {why}", asked.app)))?;
    let ends = serving::Ends { runner: runner.as_fd(), woken: woken.as_fd(), null };
    let times = serving::Times::default();
    serving::serve(&UnixListener::from(listener), &ends, &mut children, &times).map_err(failed)?;
    Ok(0)
}

#[cfg(test)]
mod tests;
