// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A child as the system starts it: [`sysapi::less`], in DukUI's words.

use std::io;
use std::os::fd::{AsFd, OwnedFd};

use sysapi::dir::Dir;
use sysapi::less::{self, Refused, Why};

use super::{Asked, Ended, Net, NotStarted, Signal, Streams};
use crate::Access;

/// A child that runs.
#[derive(Debug)]
pub(super) struct Running(less::Running);

/// Starts what was `asked` for with `streams`, each of which the child has
/// then.
pub(super) fn start(asked: &Asked, streams: &Streams) -> Result<Running, NotStarted> {
    let mut opened = Vec::with_capacity(asked.folders.len());
    for (folder, access) in &asked.folders {
        let path = folder.path();
        let refused = |why: &str| NotStarted::Folder(format!("{}: {why}", path.display()));
        let change = match access {
            Access::Read => false,
            Access::ReadWrite => true,
            Access::Append => return Err(refused("a folder is read or changed, not added to")),
        };
        let at = path.to_str().ok_or_else(|| refused("its path is not UTF-8"))?.to_owned();
        // A child that changed a folder before may have put a link in it,
        // which would give this one another of the app's.
        let open = Dir::open_through_none(&at).map(OwnedFd::from).map_err(|error| {
            refused(&format!("it does not open as a folder that no link leads to: {error}"))
        })?;
        opened.push((at, change, open));
    }
    let folders: Vec<less::Folder<'_>> = opened
        .iter()
        .map(|(at, change, open)| less::Folder { at, change: *change, open: open.as_fd() })
        .collect();
    let files: Vec<less::SmallFile> = asked
        .files
        .iter()
        .map(|file| less::SmallFile { at: file.at.clone(), text: file.text.clone() })
        .collect();
    let child = less::Child {
        program: &asked.program,
        arguments: &asked.arguments,
        environment: &asked.environment,
        starts_in: asked.starts_in.as_deref(),
        folders: &folders,
        files: &files,
        network: asked.net == Net::AsThisApp,
        memory: asked.memory,
        threads: asked.threads,
        // A part of a second is the child's to have.
        seconds: asked.within.map(|time| {
            let whole = time.as_secs().saturating_add(u64::from(time.subsec_nanos() > 0));
            u32::try_from(whole).unwrap_or(u32::MAX)
        }),
        gives_way: asked.gives_way,
    };
    let streams = [streams.input.as_fd(), streams.output.as_fd(), streams.errors.as_fd()];
    less::start(&child, streams).map(Running).map_err(not_started)
}

fn not_started(Refused { why, words }: Refused) -> NotStarted {
    match why {
        Why::Wrong => NotStarted::Wrong(words),
        Why::Folder => NotStarted::Folder(words),
        Why::Program => NotStarted::Program(words),
        Why::Busy => NotStarted::Busy,
        Why::NotHere => NotStarted::NotHere,
        Why::Failed => NotStarted::Failed(words),
    }
}

impl Running {
    pub(super) fn signal(&self, signal: Signal) -> io::Result<()> {
        self.0.signal(match signal {
            Signal::Interrupt => less::Signal::Interrupt,
            Signal::End => less::Signal::End,
            Signal::Kill => less::Signal::Kill,
        })
    }

    pub(super) fn wait(&self) -> io::Result<Ended> {
        self.0.wait().and_then(ended)
    }

    pub(super) fn end(&self) {
        self.0.end();
    }
}

/// How it ended, in one word: the time before the memory, and the memory only
/// where it did not end well, as a program may do with less.
fn ended(how: less::Ended) -> io::Result<Ended> {
    Ok(match how {
        less::Ended { out_of_time: true, .. } => Ended::OutOfTime,
        less::Ended { status: Some(0), .. } => Ended::Status(0),
        less::Ended { out_of_memory: true, .. } => Ended::OutOfMemory,
        less::Ended { status: Some(status), .. } => Ended::Status(status),
        less::Ended { signal: Some(signal), .. } => Ended::Signal(signal),
        _ => return Err(io::Error::other("nobody says how the program ended")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_s_end_is_one_word() {
        let well = less::Ended { status: Some(0), ..less::Ended::default() };
        let killed = less::Ended { signal: Some(9), ..less::Ended::default() };
        let word = |how| ended(how).unwrap();
        assert_eq!(word(well), Ended::Status(0));
        assert_eq!(word(less::Ended { out_of_memory: true, ..well }), Ended::Status(0));
        assert_eq!(word(killed), Ended::Signal(9));
        assert_eq!(word(less::Ended { out_of_memory: true, ..killed }), Ended::OutOfMemory);
        let late = less::Ended { out_of_memory: true, out_of_time: true, ..killed };
        assert_eq!(word(late), Ended::OutOfTime);
        ended(less::Ended::default()).unwrap_err();
    }
}
