// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Git as the judge: many texts compared or merged by one run of it, in a
//! repository of its own that goes away with the test.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::Triple;

/// A repository with the branches `base`, `one` and `other`. File `n` of each
/// is that version of triple `n`.
pub struct Repository {
    folder: PathBuf,
}

impl Drop for Repository {
    fn drop(&mut self) {
        // A folder that stays behind in the temporary files harms nothing.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Repository {
    /// Writes the triples into a repository, or says that there is no Git.
    pub fn of(name: &str, triples: &[Triple]) -> Option<Self> {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("skipped: no git to compare with");
            return None;
        }
        let folder =
            std::env::temp_dir().join(format!("text-compare-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder for the repository");
        let repository = Self { folder };
        repository.run(&["init", "-q", "--bare", "."], b"");
        let mut stream = Vec::new();
        for (branch, text_of) in [
            ("base", (|triple| &triple.base) as fn(&Triple) -> &Vec<u8>),
            ("one", |triple| &triple.one),
            ("other", |triple| &triple.other),
        ] {
            let from = if branch == "base" { "" } else { "from refs/heads/base\n" };
            write!(
                stream,
                "commit refs/heads/{branch}\ncommitter T <t@example.org> 0 +0000\ndata 0\n{from}"
            )
            .expect("writing to memory");
            for (number, triple) in triples.iter().enumerate() {
                let text = text_of(triple);
                write!(stream, "M 100644 inline {number:06}\ndata {}\n", text.len())
                    .expect("writing to memory");
                stream.extend_from_slice(text);
                stream.push(b'\n');
            }
        }
        repository.run(&["fast-import", "--quiet", "--force"], &stream);
        Some(repository)
    }

    /// The output of Git, with `input` to read. A merge with conflicts ends
    /// with 1, which is as good as 0.
    fn run(&self, arguments: &[&str], input: &[u8]) -> Vec<u8> {
        let mut git = Command::new("git")
            .current_dir(&self.folder)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("git runs");
        let mut to_git = git.stdin.take().expect("git reads");
        let output = std::thread::scope(|scope| {
            scope.spawn(move || to_git.write_all(input).expect("git reads to the end"));
            git.wait_with_output().expect("git ends")
        });
        assert!(output.status.code().is_some_and(|code| code < 2), "git {arguments:?}");
        output.stdout
    }

    /// For each file the changed lines from `base` to `to`, as the old and the
    /// new numbers of each run, with more options of `git diff`.
    pub fn changes(&self, to: &str, files: usize, options: &[&str]) -> Vec<Vec<[u32; 4]>> {
        let mut arguments = vec!["diff", "--no-renames", "--histogram", "--indent-heuristic", "-a"];
        arguments.extend_from_slice(options);
        arguments.extend_from_slice(&["base", to]);
        let output = self.run(&arguments, b"");
        let mut changes: Vec<Vec<[u32; 4]>> = vec![Vec::new(); files];
        let (mut file, mut old, mut new) = (0, 0, 0);
        let (mut old_left, mut new_left) = (0, 0);
        let mut beside = false;
        for line in output.split(|byte| *byte == b'\n') {
            let in_hunk = old_left > 0 || new_left > 0;
            if !in_hunk {
                let line = String::from_utf8_lossy(line);
                if let Some(names) = line.strip_prefix("diff --git a/") {
                    file = names[..6].parse().expect("a file's number");
                } else if let Some(places) = line.strip_prefix("@@ -") {
                    let mut ranges = places.split(" @@").next().expect("the places").split(" +");
                    (old, old_left) = range(ranges.next().expect("the old lines"));
                    (new, new_left) = range(ranges.next().expect("the new lines"));
                    beside = false;
                }
                continue;
            }
            let (in_old, in_new) = match line.first() {
                Some(b'-') => (1, 0),
                Some(b'+') => (0, 1),
                Some(b'\\') => continue,
                _ => (1, 1),
            };
            if in_old == in_new {
                beside = false;
            } else if !beside {
                changes[file].push([old, old, new, new]);
                beside = true;
            }
            (old, new) = (old + in_old, new + in_new);
            (old_left, new_left) = (old_left - in_old, new_left - in_new);
            if let (true, Some(change)) = (beside, changes[file].last_mut()) {
                (change[1], change[3]) = (old, new);
            }
        }
        changes
    }

    /// The merge of `one` and `other`, each file with Git's marks in it, in
    /// the style `merge` or `diff3`.
    pub fn merged(&self, files: usize, style: &str) -> Vec<Vec<u8>> {
        let style = format!("merge.conflictStyle={style}");
        let output = self.run(&["-c", &style, "merge-tree", "--write-tree", "one", "other"], b"");
        let tree = String::from_utf8_lossy(&output[..40]).into_owned();
        let names: Vec<String> = (0..files).map(|file| format!("{tree}:{file:06}")).collect();
        let names = names.join("\n") + "\n";
        let mut output = self.run(&["cat-file", "--batch"], names.as_bytes()).into_iter();
        (0..files)
            .map(|_| {
                let header: Vec<u8> = output.by_ref().take_while(|byte| *byte != b'\n').collect();
                let header = String::from_utf8(header).expect("a header");
                let size = header.rsplit(' ').next().expect("a size").parse().expect("a number");
                let text = output.by_ref().take(size).collect();
                output.next();
                text
            })
            .collect()
    }
}

/// `12,3` as the first line counted from 0 and the number of lines. An empty
/// range names the line before it.
fn range(text: &str) -> (u32, u32) {
    let (start, length) = text.split_once(',').unwrap_or((text, "1"));
    let (start, length): (u32, u32) =
        (start.parse().expect("a line"), length.parse().expect("a length"));
    (if length == 0 { start } else { start - 1 }, length)
}

/// What Git leaves of a merge: text, or the lines between its marks.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Text(Vec<u8>),
    Conflict { one: Vec<u8>, base: Option<Vec<u8>>, other: Vec<u8> },
}

/// Reads Git's marks. No made-up line looks like one.
pub fn pieces(merged: &[u8]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = Vec::new();
    let (mut one, mut base) = (Vec::new(), None);
    let mut in_base = false;
    for line in merged.split_inclusive(|byte| *byte == b'\n') {
        if line.starts_with(b"<<<<<<< ") {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
            in_base = false;
        } else if line.starts_with(b"||||||| ") {
            one = std::mem::take(&mut text);
            in_base = true;
        } else if line.starts_with(b"=======") {
            if in_base {
                base = Some(std::mem::take(&mut text));
            } else {
                one = std::mem::take(&mut text);
            }
        } else if line.starts_with(b">>>>>>> ") {
            pieces.push(Piece::Conflict {
                one: std::mem::take(&mut one),
                base: base.take(),
                other: std::mem::take(&mut text),
            });
        } else {
            text.extend_from_slice(line);
        }
    }
    pieces.push(Piece::Text(text));
    pieces
}
