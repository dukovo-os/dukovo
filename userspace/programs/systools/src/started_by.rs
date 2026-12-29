// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a program that connects is the one that it says it is, and
//! whether the person started it (ADR 1266).
//!
//! What a program of the system does for its person counts as theirs only if
//! nothing else had it do it. Whoever starts a program chooses its
//! environment, its files and what is typed into it, so it is not enough to
//! look at the file that a process runs: each process above it counts too,
//! up to authd(8), which the kernel tells as they stood when it connected
//! (ADR 1097).

use std::os::unix::net::UnixStream;
use std::{fs, io};

use sysapi::lineage::{self, FileId, Lineage, Process};

/// authd(8), which starts what a person starts on their desktop.
const AUTHD: &str = "/system/commands/authd";

/// Which program the numbers of a mount and a file on it are of.
fn file(path: &str) -> Option<FileId> {
    fs::metadata(path).ok().map(|metadata| FileId::of(&metadata))
}

/// The programs in which the person acts, and so the ones that may stand
/// between authd and a program that speaks for them. That a program offers
/// something to AI clients does not put it here: a terminal starts whatever
/// is typed or piped into it.
pub const STARTERS: [&str; 2] = ["/system/commands/atlas", "/system/commands/settings"];

/// Who a process is, for the person `uid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    /// The program that was asked about, as the person started it.
    Theirs,
    /// That program, which something else may have started or changed.
    Doubtful,
    /// Another program, or another user's.
    Another,
}

/// The files that a [`Lineage`] is held to.
#[derive(Clone, Copy)]
struct Files<'a> {
    starters: &'a [Option<FileId>],
    authd: Option<FileId>,
}

/// Who the process at the other end of `stream` is for the person `uid`, when
/// it connected: whether it is the program `program`, and authd started it, or
/// one of `starters` did, which authd or another of them started.
///
/// # Errors
///
/// When the kernel does not say who it is.
pub fn who(stream: &UnixStream, uid: u32, program: &str, starters: &[&str]) -> io::Result<Is> {
    let lineage = lineage::of(stream)?;
    let starters: Vec<_> = starters.iter().map(|starter| file(starter)).collect();
    let files = Files { starters: &starters, authd: file(AUTHD) };
    Ok(judge(&lineage, uid, file(program), files))
}

/// Who the process whose `lineage` this is is for the person `uid`: whether
/// it runs `program`, and authd started it, or a program in which the person
/// acts did that authd started, and so on. Each has run one program since it
/// was made: one that ran another before may have been left anything by it.
fn judge(lineage: &Lineage, uid: u32, program: Option<FileId>, files: Files<'_>) -> Is {
    let runs = |process: &Process, file: Option<FileId>| file.is_some() && process.file == file;
    let first = |process: &&Process| process.user == uid && process.programs == 1;
    let Some((itself, above)) = lineage.processes.split_first() else { return Is::Another };
    if itself.user != uid || !runs(itself, program) {
        return Is::Another;
    }
    let is_between = |process: &&Process| {
        first(process) && files.starters.iter().any(|starter| runs(process, *starter))
    };
    let top = above.iter().find(|process| !is_between(process));
    let from_authd = top.is_some_and(|top| top.user == 0 && runs(top, files.authd));
    if first(&itself) && from_authd { Is::Theirs } else { Is::Doubtful }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATLAS: u64 = 10;
    const SETTINGS: u64 = 11;
    const AUTHD: u64 = 12;
    const SHELL: u64 = 13;
    const SPARK: u64 = 14;
    const WINDOWD: u64 = 15;

    fn id(file: u64) -> Option<FileId> {
        Some(FileId { mount: 1, file })
    }

    /// A process of `user`'s that runs `file`, its `programs`th program.
    fn process(user: u32, file: Option<FileId>, programs: u32) -> Process {
        Process {
            number: 40,
            user,
            login: 640,
            login_kind: None,
            terminal: None,
            foreground: false,
            file,
            programs,
            path: "/system/commands/atlas".into(),
            path_cut: false,
        }
    }

    /// Who the first of `processes` is for the account 1000, asked for Atlas.
    fn who(processes: &[Process]) -> Is {
        let lineage = Lineage { processes: processes.to_vec(), cut: false };
        let files = Files { starters: &[id(ATLAS), id(SETTINGS), None], authd: id(AUTHD) };
        judge(&lineage, 1000, id(ATLAS), files)
    }

    #[test]
    fn a_program_is_the_persons_that_authd_or_one_they_act_in_started() {
        let atlas = process(1000, id(ATLAS), 1);
        let settings = process(1000, id(SETTINGS), 1);
        let authd = process(0, id(AUTHD), 1);
        let spark = process(0, id(SPARK), 1);
        for theirs in [
            vec![atlas.clone(), authd.clone(), spark.clone()],
            vec![atlas.clone(), settings.clone(), authd.clone(), spark.clone()],
            vec![atlas.clone(), atlas.clone(), settings.clone(), authd.clone()],
        ] {
            assert_eq!(who(&theirs), Is::Theirs, "{theirs:?}");
        }
        for doubtful in [
            vec![atlas.clone()],
            vec![atlas.clone(), settings.clone()],
            // A script or a shell that starts it, at any place above it, and
            // one that becomes it, or became what started it.
            vec![atlas.clone(), process(1000, id(SHELL), 1), authd.clone()],
            vec![atlas.clone(), settings, process(1000, id(SHELL), 1), authd.clone()],
            vec![process(1000, id(ATLAS), 2), authd.clone()],
            vec![atlas.clone(), process(1000, id(SETTINGS), 2), authd.clone()],
            // One in which another person acts, or that no file is known of.
            vec![atlas.clone(), process(1001, id(SETTINGS), 1), authd.clone()],
            vec![atlas.clone(), process(1000, None, 1), authd.clone()],
            // What is not authd, or a person's authd, and one whose starter
            // ended, which is the first process's child from then on.
            vec![atlas.clone(), process(0, id(SHELL), 1)],
            vec![atlas.clone(), process(0, None, 1)],
            vec![atlas.clone(), process(1000, id(AUTHD), 1)],
            vec![atlas.clone(), spark],
        ] {
            assert_eq!(who(&doubtful), Is::Doubtful, "{doubtful:?}");
        }
        for another in [
            vec![],
            vec![process(1000, id(SETTINGS), 1), authd.clone()],
            vec![process(1000, id(SHELL), 1), authd.clone()],
            vec![process(1000, None, 1), authd.clone()],
            vec![process(1001, id(ATLAS), 1), authd.clone()],
            vec![process(0, id(ATLAS), 1), authd],
        ] {
            assert_eq!(who(&another), Is::Another, "{another:?}");
        }
        // Without its files there is nobody to trust.
        let lineage = Lineage { processes: vec![atlas, process(0, None, 1)], cut: false };
        let nothing = Files { starters: &[None], authd: None };
        assert_eq!(judge(&lineage, 1000, id(ATLAS), nothing), Is::Doubtful);
        assert_eq!(judge(&lineage, 1000, None, nothing), Is::Another);
    }

    #[test]
    fn a_window_server_is_the_persons_that_the_keeper_of_the_same_program_started() {
        let server = |processes: &[Process]| {
            let lineage = Lineage { processes: processes.to_vec(), cut: false };
            let files = Files { starters: &[id(WINDOWD)], authd: id(AUTHD) };
            judge(&lineage, 1000, id(WINDOWD), files)
        };
        let windowd = process(1000, id(WINDOWD), 1);
        let (authd, spark) = (process(0, id(AUTHD), 1), process(0, id(SPARK), 1));
        // As the kernel tells it of one in a screen session: the server, its
        // keeper, authd and Spark.
        let theirs = [windowd.clone(), windowd.clone(), authd.clone(), spark.clone()];
        assert_eq!(server(&theirs), Is::Theirs);
        let shell = process(1000, id(SHELL), 1);
        let by_a_shell = [windowd.clone(), windowd.clone(), shell, authd, spark];
        assert_eq!(server(&by_a_shell), Is::Doubtful);
        // One of a listener that does not keep who started its peers.
        assert_eq!(server(&[]), Is::Another);
    }
}
