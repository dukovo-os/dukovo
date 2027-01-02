// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every option the table has words for is one that the Git on this
//! computer knows, or is listed here with the version that brought it.
//! Without `git` the test passes without looking.

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::{Command, Stdio};

/// Options and commands newer than Git 2.43, with the version.
const NEWER: &[(&str, &str, &str)] = &[
    ("cherry-pick", "--empty", "2.45"),
    ("config", "--comment", "2.45"),
    ("clone", "--ref-format", "2.45"),
    ("clone", "--revision", "2.49"),
    ("for-each-ref", "--include-root-refs", "2.45"),
    ("gc", "--detach", "2.47"),
    ("gc", "--expire-to", "2.52"),
    ("init", "--ref-format", "2.45"),
    ("merge", "--compact-summary", "2.51"),
    ("merge-tree", "--quiet", "2.50"),
    ("pull", "--compact-summary", "2.51"),
    ("submodule add", "--ref-format", "2.45"),
    ("submodule update", "--ref-format", "2.45"),
    ("tag", "--trailer", "2.46"),
    ("update-ref", "--batch-updates", "2.50"),
    ("worktree add", "--relative-paths", "2.48"),
    ("worktree move", "--relative-paths", "2.48"),
    ("worktree repair", "--relative-paths", "2.48"),
];

/// Commands that came after 2.43, with the version.
const NEWER_COMMANDS: &[(&str, &str)] = &[
    ("config edit", "2.46"),
    ("config get", "2.46"),
    ("config list", "2.46"),
    ("config remove-section", "2.46"),
    ("config rename-section", "2.46"),
    ("config set", "2.46"),
    ("config unset", "2.46"),
    ("reflog drop", "2.50"),
    ("reflog list", "2.45"),
];

/// Commands whose answer does not tell a known option from another: they
/// take any word, or print their usage for both when arguments are missing.
/// Their options are as their manual pages list them.
const UNTELLING: &[(&str, &[&str])] = &[
    ("bisect start", &[]),
    ("bisect terms", &[]),
    ("rev-parse", &[]),
    ("submodule add", &["--depth", "--dissociate", "--progress"]),
    ("submodule summary", &["-n"]),
    ("submodule update", &["-j"]),
    ("submodule set-branch", &["-d"]),
];

/// What Git prints for a command line, run in a scratch repository.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    Some(format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

/// A scratch repository with a commit, and a stash for the commands on one.
fn scratch(dir: &Path) -> Option<()> {
    git(dir, &["init", "-q"])?;
    git(dir, &["config", "user.name", "a"])?;
    git(dir, &["config", "user.email", "a@b"])?;
    std::fs::write(dir.join("f"), "one\n").ok()?;
    git(dir, &["add", "f"])?;
    git(dir, &["commit", "-qm", "one"])?;
    stash(dir);
    Some(())
}

fn stash(dir: &Path) {
    let _ = std::fs::write(dir.join("f"), "two\n");
    git(dir, &["stash", "-q"]);
}

/// Whether Git says it does not know an option: by name, or with nothing but
/// what it says to a made-up one.
fn refused(said: &str, to_none: &str) -> bool {
    ["unknown option", "unknown switch", "unrecognized argument", "invalid option"]
        .iter()
        .any(|m| said.contains(m))
        || said == to_none
}

/// Whether `text` names `form` as a word of its own.
fn names(text: &str, form: &str) -> bool {
    text.match_indices(form).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + form.len()..].chars().next();
        before.is_none_or(|c| " \t\n[(|,".contains(c))
            && after.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '-')
    })
}

#[test]
fn every_option_of_the_table_is_gits() {
    let dir = std::env::temp_dir().join(format!("explain-git-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if git(&dir, &["--version"]).is_none() {
        return;
    }
    let entries: Vec<explain::Documented> = explain::documented()
        .into_iter()
        .filter(|entry| entry.command != "git" && !entry.options.is_empty())
        .filter(|entry| !NEWER_COMMANDS.iter().any(|(c, _)| *c == entry.command))
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let unknown: Vec<String> = std::thread::scope(|scope| {
        let parts: Vec<_> = entries
            .chunks(entries.len().div_ceil(threads))
            .map(|part| scope.spawn(|| unknown_of(&dir, part)))
            .collect();
        parts.into_iter().flat_map(|part| part.join().unwrap()).collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(unknown.is_empty(), "{} unknown:\n{}", unknown.len(), unknown.join("\n"));
}

/// The options of `entries` that Git does not know.
fn unknown_of(dir: &Path, entries: &[explain::Documented]) -> Vec<String> {
    let mut unknown = Vec::new();
    for entry in entries {
        let command: Vec<&str> = entry.command.split(' ').collect();
        // Each command has a repository of its own, which its options may
        // leave in any state.
        let repo = dir.join(entry.command.replace(' ', "-"));
        std::fs::create_dir_all(&repo).unwrap();
        scratch(&repo).unwrap();
        // These two say nothing of their options without a commit.
        let after: &[&str] =
            if matches!(entry.command, "diff-tree" | "rev-list") { &["HEAD"] } else { &[] };
        let with =
            |more: &[&str]| git(&repo, &[&command[..], more, after].concat()).unwrap_or_default();
        let mut help = with(&["-h"]);
        help += &with(&["--git-completion-helper-all"]);
        // Whether running it with a made-up option tells that it is one.
        let to_none = with(&["--zz-none"]);
        let tells = refused(&to_none, "") || to_none.contains("usage:");
        for &option in &entry.options {
            let newer = NEWER.iter().any(|(c, o, _)| *c == entry.command && *o == option);
            let listed = names(&help, option)
                || (option.starts_with("--") && help.contains(&format!("--[no-]{}", &option[2..])));
            if newer || listed || option == "-#" {
                continue;
            }
            let untelling = UNTELLING
                .iter()
                .any(|(c, o)| *c == entry.command && (o.is_empty() || o.contains(&option)));
            // Some take a value only when it is joined on.
            let joined = format!("{option}{}1", if option.starts_with("--") { "=" } else { "" });
            let accepted =
                tells && [option, joined.as_str()].iter().any(|o| !refused(&with(&[o]), &to_none));
            if !untelling && !accepted {
                unknown.push(format!("{} {option}", entry.command));
            }
        }
    }
    unknown
}
