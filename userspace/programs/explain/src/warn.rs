// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What deserves a warning.

use crate::git::Seen;
use crate::{Simple, Stake, Warning, base, command_name};

pub(crate) fn warning(says: impl Into<String>) -> Warning {
    Warning { says: says.into(), stake: None }
}

/// A download piped straight into a shell.
pub(crate) fn scripts_from_the_internet(simples: &[Simple<'_>], warnings: &mut Vec<Warning>) {
    let piped = simples.windows(2).any(|pair| {
        pair[1].joint.is_some_and(|(_, op)| op == "|")
            && command_name(&pair[1].words)
                .is_some_and(|(n, _)| matches!(n, "sh" | "bash" | "nukesh" | "dash" | "zsh"))
            && pair[0].words.first().is_some_and(|w| matches!(base(&w.value), "curl" | "wget"))
    });
    if piped {
        warnings.push(warning("Runs a script from the internet without showing it to you first"));
    }
}

/// The warnings a program and its options earn.
pub(crate) fn program(name: &str, seen: &Seen, warnings: &mut Vec<Warning>) {
    if name == "git" {
        git(seen, warnings);
        return;
    }
    let has = |o: &[&str]| seen.has(o);
    let args = &seen.raw;
    let recursive = has(&["-r", "-R", "--recursive"]);
    let remote = args.iter().any(|a| !a.starts_with('-') && a.contains(':') && !a.starts_with('/'));
    let says = match name {
        "rm" if recursive => {
            "Deletes files and whole folders for good: they do not go to the Trash"
        }
        "rm" | "unlink" => "Deletes files for good: they do not go to the Trash",
        "rmdir" => "Deletes folders",
        "shred" => "Destroys files so they cannot be got back",
        "truncate" => "Cuts files short, losing what is past the new size",
        "dd" if args.iter().any(|a| a.starts_with("of=")) => {
            "Writes straight over what of= names, a file or a whole disk"
        }
        "wipefs" | "fdisk" | "sfdisk" | "parted" | "gdisk" | "blkdiscard" => {
            "Changes or erases a disk's partitions"
        }
        n if n.starts_with("mkfs") => "Formats a disk or partition, erasing everything on it",
        "chmod" if recursive => "Changes who may use every file and folder under the ones named",
        "chown" | "chgrp" if recursive => {
            "Changes the owner of every file and folder under the ones named"
        }
        "chmod" => "Changes who may read, change or run the files named",
        "chown" | "chgrp" => "Changes who owns the files named",
        "mv" if !has(&["-i", "-n", "--no-clobber", "--interactive"]) => {
            "Replaces a file of the same name where it moves to, without asking"
        }
        "cp" if has(&["-f", "--force"]) => "Replaces files where it copies to, without asking",
        "scp" | "sftp" | "ftp" => "Sends data off this computer",
        "rsync" if remote => "Sends data off this computer",
        "rsync" if has(&["--delete"]) => {
            "Deletes files in the destination that are not in the source"
        }
        "curl"
            if has(&["-T", "--upload-file", "-d", "--data", "-F", "--form", "--data-binary"]) =>
        {
            "Sends data off this computer"
        }
        "nc" | "ncat" | "netcat" => "Sends data off this computer",
        "kill" | "killall" | "pkill" => "Stops programs, which may lose what they have not saved",
        "reboot" | "poweroff" | "shutdown" | "halt" => "Turns the computer off or restarts it",
        _ => return,
    };
    warnings.push(warning(says));
}

const UNCOMMITTED: (Stake, &str) = (Stake::Uncommitted, "Throws away changes not committed");

/// The warnings of a Git command.
fn git(seen: &Seen, warnings: &mut Vec<Warning>) {
    let has = |o: &[&str]| seen.has(o);
    let args = &seen.args;
    let force = has(&["-f", "--force"]);
    let dry_run = has(&["-n", "--dry-run"]);
    let renames = has(&["-m", "--move", "-c", "--copy"]);
    let forced_name = match seen.sub.as_str() {
        "checkout" | "worktree add" => has(&["-B"]),
        "switch" => has(&["-C", "--force-create"]),
        "branch" => {
            let others = ["-d", "--delete", "-D", "-M", "-C"];
            force && !renames && !has(&others) && !args.is_empty()
        }
        _ => false,
    };
    if forced_name {
        warnings.push(Warning {
            says: "Moves a branch that already has this name: \
                   its commits may then be on no branch"
                .into(),
            stake: Some(Stake::Branch),
        });
    }
    let (stake, says) = match seen.sub.as_str() {
        "push" if dry_run => return,
        "push" => {
            push(seen, force, warnings);
            return;
        }
        "reset" if has(&["--hard", "--merge"]) => UNCOMMITTED,
        "read-tree" if has(&["--reset"]) && has(&["-u"]) && !dry_run => UNCOMMITTED,
        "clean" if force && !dry_run => {
            (Stake::Untracked, "Deletes files Git does not track, for good")
        }
        "checkout" if force || puts_files_back(seen) => UNCOMMITTED,
        "switch" if force || has(&["--discard-changes"]) => UNCOMMITTED,
        "restore" if !has(&["-S", "--staged"]) || has(&["-W", "--worktree"]) => UNCOMMITTED,
        "branch" if has(&["-D"]) || (has(&["-d", "--delete"]) && force) => {
            (Stake::Branch, "Deletes the branch even if its commits are on no other branch")
        }
        "branch" if has(&["-M", "-C"]) || (renames && force) => {
            (Stake::Branch, "Replaces a branch that already has the new name")
        }
        "update-ref" if has(&["-d"]) => {
            (Stake::Branch, "Deletes a branch or tag even if its commits are on no other branch")
        }
        "stash drop" => (Stake::Stash, "Deletes a stash, and the changes kept in it"),
        "stash clear" => (Stake::Stash, "Deletes every stash, and the changes kept in them"),
        "rebase"
            if !has(&[
                "--abort",
                "--continue",
                "--skip",
                "--quit",
                "--edit-todo",
                "--show-current-patch",
            ]) =>
        {
            (
                Stake::Rewritten,
                "Writes these commits anew: if you have pushed them, others' copies will not match",
            )
        }
        "filter-branch" => (
            Stake::Rewritten,
            "Rewrites every commit it touches: copies others have will not match",
        ),
        "reflog expire" | "reflog delete" | "reflog drop" if !dry_run => (
            Stake::Unreachable,
            "Forgets where your branches have been, which is how lost commits are found",
        ),
        "gc" if seen.raw.iter().any(|a| a == "--prune=now" || a == "--prune=all") => (
            Stake::Unreachable,
            "Deletes for good the commits nothing points to, without the usual wait",
        ),
        "prune" if !dry_run => {
            (Stake::Unreachable, "Deletes for good the commits nothing points to")
        }
        "rm" if force && !has(&["--cached"]) && !dry_run => {
            (Stake::Uncommitted, "Deletes files with changes not committed")
        }
        "mv" if force && !dry_run => {
            (Stake::Uncommitted, "Replaces a file of the same name where it moves to")
        }
        "worktree remove" if force => {
            (Stake::Uncommitted, "Deletes that folder with its changes not committed")
        }
        "submodule update" | "submodule deinit" if force => {
            (Stake::Uncommitted, "Throws away changes made in nested repositories")
        }
        _ => return,
    };
    warnings.push(Warning { says: says.into(), stake: Some(stake) });
}

/// Whether `git checkout` puts files back and does not switch: by files after
/// `--`, by the folder here, or by files after a commit.
fn puts_files_back(seen: &Seen) -> bool {
    let switches = ["-b", "--orphan", "-t", "--track", "-d", "--detach"];
    seen.files
        || seen.args.iter().any(|a| a == "." || a.starts_with(":/"))
        || (seen.args.len() > 1 && !seen.has(&switches))
        || seen.has(&["-2", "--ours", "-3", "--theirs", "--pathspec-from-file"])
}

/// What a push deletes on the remote and what it writes over, each on its
/// own: one push may do both.
fn push(seen: &Seen, force: bool, warnings: &mut Vec<Warning>) {
    let has = |o: &[&str]| seen.has(o);
    let args = &seen.args;
    let mut say = |stake, says: &str| warnings.push(Warning { says: says.into(), stake });
    let deletes = |a: &String| {
        a.trim_start_matches('+').strip_prefix(':').is_some_and(|name| !name.is_empty())
    };
    let all_deleted = has(&["-d", "--delete"]) || (args.len() > 1 && args[1..].iter().all(deletes));
    if all_deleted || has(&["--prune", "--mirror"]) || args.iter().any(deletes) {
        say(
            Some(Stake::RemoteBranches),
            "Deletes branches on the remote, for everyone who uses it",
        );
    }
    if all_deleted {
        return;
    }
    if force || has(&["--mirror"]) || args.iter().any(|a| a.starts_with('+') && !deletes(a)) {
        say(
            Some(Stake::RemoteHistory),
            "Rewrites the shared branch's history, which can lose others' work; \
             --force-with-lease is the careful form",
        );
    } else if has(&["--force-with-lease"]) {
        say(
            Some(Stake::RemoteHistory),
            "Rewrites the shared branch's history; it stops if the branch there moved \
             since you last fetched",
        );
    } else {
        say(None, "Sends commits off this computer");
    }
}
