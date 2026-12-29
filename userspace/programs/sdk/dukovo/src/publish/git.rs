// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Git repository an app is in, through the `git` command: whether what
//! is published is what it holds, and the branch GitHub serves.
//!
//! A branch is written without a work tree and without the developer's
//! index ([`Git::write_tree`]), so nothing of the app's folder changes.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use app_build::{Context, Error, Result};

use crate::key;

/// The most changed files an error names.
const NAMED_MOST: usize = 5;
/// The words by which Git names each file it knows.
const LIST_ALL: [&str; 3] = ["ls-files", "-z", "--recurse-submodules"];

/// A Git repository with a work tree.
#[derive(Clone, Debug)]
pub struct Git {
    /// Its folder.
    pub top: PathBuf,
}

/// A file of a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    /// The object it is.
    pub object: String,
    /// Its mode, such as `100644`.
    pub mode: String,
    /// Its bytes.
    pub length: u64,
}

/// `program` with nothing of the developer's key in its environment.
#[must_use]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.env_remove(key::KEY_VARIABLE).env_remove(key::PASSWORD_VARIABLE).stdin(Stdio::null());
    command
}

/// What `command`, called `name`, writes when it is given `input`.
///
/// # Errors
///
/// If it cannot be started. How it ended is the caller's to look at.
pub fn output(name: &str, command: &mut Command, input: Option<&[u8]>) -> Result<Output> {
    let starting = || format!("running `{name}`");
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child =
        command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context(starting).map_err(
            |error| error.hint(format!("Is {name} installed? `dukovo doctor` says how.")),
        )?;
    let Some((mut pipe, bytes)) = child.stdin.take().zip(input) else {
        return child.wait_with_output().context(starting);
    };
    // Written beside the reading, since either pipe may fill up.
    std::thread::scope(|scope| {
        // A program that ends early says why itself.
        scope.spawn(move || drop(pipe.write_all(bytes)));
        child.wait_with_output().context(starting)
    })
}

/// The first lines a program that failed wrote to standard error.
#[must_use]
pub fn why(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).take(4).collect();
    if lines.is_empty() { format!("it ended with {}", output.status) } else { lines.join("\n") }
}

impl Git {
    /// The repository `folder` is in, or none when it is in none.
    ///
    /// # Errors
    ///
    /// If Git is not installed, or does not say, as of a repository that
    /// belongs to another account.
    pub fn of(folder: &Path) -> Result<Option<Git>> {
        let mut git = command("git");
        // What is looked for in its words is English.
        git.current_dir(folder).env("LC_ALL", "C").args(["rev-parse", "--show-toplevel"]);
        let said = output("git", &mut git, None)?;
        if !said.status.success() {
            let why = why(&said);
            if why.contains("not a git repository") {
                return Ok(None);
            }
            return Err(Error::new(format!("Git does not read {}: {why}", folder.display())));
        }
        let top = String::from_utf8_lossy(&said.stdout);
        Ok(Some(Git { top: PathBuf::from(top.trim_end_matches(['\r', '\n'])) }))
    }

    fn git<S: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = S>) -> Command {
        let mut git = command("git");
        git.current_dir(&self.top).args(arguments);
        git
    }

    /// What `git` writes with `arguments`, if it succeeds.
    fn try_run<S: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = S>,
    ) -> Result<Option<String>> {
        let said = output("git", &mut self.git(arguments), None)?;
        let text = String::from_utf8_lossy(&said.stdout).into_owned();
        Ok(said.status.success().then_some(text))
    }

    /// What `git` writes with `arguments`, without the last line's end.
    fn run<S: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = S>) -> Result<String> {
        Git::ended(&mut self.git(arguments), None)
    }

    /// What `git`, made ready with [`Self::git`], writes when it succeeds.
    fn ended(git: &mut Command, input: Option<&[u8]>) -> Result<String> {
        let said = output("git", git, input)?;
        if !said.status.success() {
            let word = git.get_args().next().unwrap_or_default().to_string_lossy().into_owned();
            return Err(Error::new(format!("`git {word}` failed: {}", why(&said))));
        }
        Ok(String::from_utf8_lossy(&said.stdout).trim_end_matches('\n').to_string())
    }

    /// The files that are not as the last commit has them, those it does not
    /// know among them. What is in the folders `besides` is left out.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn changed(&self, besides: &[PathBuf]) -> Result<Vec<String>> {
        // Whatever the developer's settings leave out of what it shows.
        let words = ["status", "--porcelain=v1", "-z", "--untracked-files=normal", "--", ":(top)"];
        let mut arguments: Vec<String> = words.map(String::from).to_vec();
        for folder in besides {
            // Git's own name of the folder is without links on the way.
            let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.clone());
            let top = std::fs::canonicalize(&self.top).unwrap_or_else(|_| self.top.clone());
            let Ok(folder) = folder.strip_prefix(top) else { continue };
            if !folder.as_os_str().is_empty() {
                let folder = folder.to_string_lossy().replace('\\', "/");
                arguments.push(format!(":(top,exclude,literal){folder}"));
            }
        }
        let said = self.run(arguments)?;
        let mut files = Vec::new();
        let mut entries = said.split('\0').filter(|entry| entry.len() > 3);
        while let Some(entry) = entries.next() {
            files.push(entry[3..].to_string());
            // The name a file had before follows it.
            if entry.starts_with(['R', 'C']) {
                entries.next();
            }
        }
        Ok(files)
    }

    /// Those of `files`, which are below `folder`, that Git does not know: a
    /// file that `.gitignore` names is among them, and not in [`Self::changed`].
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn unknown(&self, folder: &Path, files: &[String]) -> Result<Vec<String>> {
        let mut git = self.git(["ls-files", "-z"]);
        let known = Git::ended(git.current_dir(folder), None)?;
        let known: BTreeSet<&str> = known.split('\0').collect();
        Ok(files.iter().filter(|file| !known.contains(file.as_str())).cloned().collect())
    }

    /// Those of the files `paths` that are in the repository's folder and that
    /// Git does not know. What is no file, and what Git itself keeps in
    /// `.git`, is left out.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn unknown_of(&self, paths: &[PathBuf]) -> Result<Vec<String>> {
        let files = self.names_of(paths.iter().filter(|path| path.is_file()));
        let known = self.run(LIST_ALL)?;
        let known: BTreeSet<&str> = known.split('\0').collect();
        Ok(files.into_iter().filter(|file| !known.contains(file.as_str())).collect())
    }

    /// The files Git knows that are among `paths` or in a folder that is, and
    /// such a folder itself.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn known_of(&self, paths: &[PathBuf]) -> Result<Vec<String>> {
        let named = self.names_of(paths);
        let is_named = |file: &&str| {
            Path::new(file).ancestors().any(|above| named.contains(&*above.to_string_lossy()))
        };
        let known = self.run(LIST_ALL)?;
        let known = known.split('\0').filter(|file| !file.is_empty()).filter(is_named);
        let folders = named.iter().filter(|name| self.top.join(name).is_dir());
        // The repository's own folder has no name in it.
        let folders = folders.map(|name| if name.is_empty() { "." } else { name });
        Ok(known.chain(folders).map(str::to_string).collect())
    }

    /// What Git calls those of `paths` that are in the repository's folder,
    /// but for what it keeps in `.git` itself.
    fn names_of<'a>(&self, paths: impl IntoIterator<Item = &'a PathBuf>) -> BTreeSet<String> {
        // Git's own names are without links on the way.
        let top = std::fs::canonicalize(&self.top).unwrap_or_else(|_| self.top.clone());
        let name = |path: &PathBuf| {
            let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            let below = path.strip_prefix(&top).ok()?;
            let is_its_own = below.starts_with(".git");
            (!is_its_own).then(|| below.to_string_lossy().replace('\\', "/"))
        };
        paths.into_iter().filter_map(name).collect()
    }

    /// Whether `file` is as the last commit has it.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn is_committed(&self, file: &Path) -> Result<bool> {
        let words = ["status", "--porcelain", "--ignored", "--untracked-files=all", "--"];
        let said = self.run(words.iter().map(OsStr::new).chain([file.as_os_str()]))?;
        Ok(said.is_empty())
    }

    /// Whether this clone has `commit` with all its files.
    ///
    /// # Errors
    ///
    /// If Git cannot be started.
    pub fn has(&self, commit: &str) -> Result<bool> {
        let said = self.try_run(["cat-file", "-e", &format!("{commit}^{{tree}}")])?;
        Ok(said.is_some())
    }

    /// The commit the work tree is at, if there is one yet.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn head(&self) -> Result<Option<String>> {
        let said = self.try_run(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])?;
        Ok(said.map(|commit| commit.trim().to_string()))
    }

    /// The branch the work tree is on, if it is on one.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn branch(&self) -> Result<Option<String>> {
        let said = self.try_run(["symbolic-ref", "--quiet", "--short", "HEAD"])?;
        Ok(said.map(|branch| branch.trim().to_string()))
    }

    /// Whether the tag `name` is at the commit the work tree is at.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn has_tag_here(&self, name: &str) -> Result<bool> {
        Ok(self.run(["tag", "--points-at", "HEAD"])?.lines().any(|tag| tag == name))
    }

    /// The words of the annotated tag `name`; none for a tag without, or
    /// when there is no such tag.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn words_of_tag(&self, name: &str) -> Result<Option<String>> {
        let format = "--format=%(objecttype)%0a%(contents:subject)%0a%0a%(contents:body)";
        let said = self.run(["for-each-ref", format, &format!("refs/tags/{name}")])?;
        let words = said.strip_prefix("tag\n").map(|words| words.trim().to_string());
        Ok(words.filter(|words| !words.is_empty()))
    }

    /// The remotes, each with the address it is fetched from, `origin` first.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn remotes(&self) -> Result<Vec<(String, String)>> {
        let mut names: Vec<String> = self.run(["remote"])?.lines().map(str::to_string).collect();
        names.sort_by_key(|name| name != "origin");
        let with_address = names.into_iter().filter_map(|name| {
            // As it is written, and not as `insteadOf` has it.
            let address = self.try_run(["config", "--get", &format!("remote.{name}.url")]);
            address.transpose().map(|address| Ok((name, address?.trim().to_string())))
        });
        with_address.collect()
    }

    /// Commits `file` alone, with `message`.
    ///
    /// # Errors
    ///
    /// If Git refuses, as when it does not know who commits.
    pub fn commit(&self, file: &Path, message: &str) -> Result<()> {
        self.run([OsStr::new("add"), "--".as_ref(), file.as_os_str()])?;
        let words = ["commit", "--quiet", "--message", message, "--only", "--"];
        self.run(words.iter().map(OsStr::new).chain([file.as_os_str()])).map(drop)
    }

    /// Pushes `what`, such as a branch, to `remote`.
    ///
    /// # Errors
    ///
    /// If the remote refuses it.
    pub fn push(&self, remote: &str, what: &str) -> Result<()> {
        self.run(["push", "--quiet", remote, what]).map(drop)
    }

    /// Fetches `branch` of `remote` into the ref `into`, and gives its
    /// commit, or none when the remote has no such branch.
    ///
    /// # Errors
    ///
    /// If the remote cannot be reached.
    pub fn fetch(&self, remote: &str, branch: &str, into: &str) -> Result<Option<String>> {
        let full = format!("refs/heads/{branch}");
        if self.run(["ls-remote", remote, &full])?.is_empty() {
            return Ok(None);
        }
        self.run(["fetch", "--quiet", "--no-tags", remote, &format!("+{full}:{into}")])?;
        self.run(["rev-parse", "--verify", into]).map(Some)
    }

    /// Every file of `commit`, by its path.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn files(&self, commit: &str) -> Result<BTreeMap<String, Blob>> {
        let said = self.run(["ls-tree", "-r", "-z", "--long", "--full-tree", commit])?;
        let mut files = BTreeMap::new();
        for entry in said.split('\0') {
            // `MODE blob OBJECT LENGTH<tab>PATH`, with spaces before the length.
            let Some((about, path)) = entry.split_once('\t') else { continue };
            let mut about = about.split_ascii_whitespace();
            if let (Some(mode), Some("blob"), Some(object), Some(length)) =
                (about.next(), about.next(), about.next(), about.next())
            {
                let blob = Blob {
                    object: object.to_string(),
                    mode: mode.to_string(),
                    length: length.parse().unwrap_or(u64::MAX),
                };
                files.insert(path.to_string(), blob);
            }
        }
        Ok(files)
    }

    /// The bytes of the object `object`.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn read(&self, object: &str) -> Result<Vec<u8>> {
        let said = output("git", &mut self.git(["cat-file", "blob", object]), None)?;
        if said.status.success() {
            return Ok(said.stdout);
        }
        Err(Error::new(format!("`git cat-file` failed: {}", why(&said))))
    }

    /// Keeps `bytes` as an object, and gives which.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn keep(&self, bytes: &[u8]) -> Result<Blob> {
        let object = Git::ended(&mut self.git(["hash-object", "-w", "--stdin"]), Some(bytes))?;
        Ok(Blob { object, mode: "100644".into(), length: bytes.len() as u64 })
    }

    /// Makes a tree of `files`.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn write_tree(&self, files: &BTreeMap<String, Blob>) -> Result<String> {
        let mut entries = Vec::new();
        for (path, blob) in files {
            entries.extend(format!("{} {}\t{path}\0", blob.mode, blob.object).into_bytes());
        }
        let folder = self.run(["rev-parse", "--absolute-git-dir"])?;
        let index = Path::new(&folder).join(format!("dukovo-publish-{}", std::process::id()));
        let with_index = |arguments: &[&str]| {
            let mut git = self.git(arguments);
            git.env("GIT_INDEX_FILE", &index);
            git
        };
        let added = Git::ended(
            &mut with_index(&["update-index", "--add", "-z", "--index-info"]),
            Some(&entries),
        );
        let tree = added.and_then(|_| Git::ended(&mut with_index(&["write-tree"]), None));
        // One that stays is as small as it is useless.
        let _ = std::fs::remove_file(&index);
        tree
    }

    /// The parents and the message of `commit`.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn about(&self, commit: &str) -> Result<(Vec<String>, String)> {
        let said = self.run(["show", "--no-patch", "--format=%P%n%B", commit])?;
        let (parents, message) = said.split_once('\n').unwrap_or((&said, ""));
        Ok((parents.split_whitespace().map(str::to_string).collect(), message.to_string()))
    }

    /// Makes a commit of `tree`.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn commit_tree(&self, tree: &str, parents: &[String], message: &str) -> Result<String> {
        let mut git = self.git(["commit-tree", tree]);
        for parent in parents {
            git.args(["-p", parent]);
        }
        // A CI job has no name of its own.
        if self.try_run(["config", "--get", "user.email"])?.is_none() {
            for who in ["AUTHOR", "COMMITTER"] {
                git.env(format!("GIT_{who}_NAME"), "dukovo publish");
                git.env(format!("GIT_{who}_EMAIL"), "publish@localhost");
            }
        }
        Git::ended(&mut git, Some(message.as_bytes()))
    }

    /// Puts `commit` in the place of `old` as `branch` of `remote`. The
    /// remote refuses it when the branch is no longer at `old`, so nobody's
    /// work is lost.
    ///
    /// # Errors
    ///
    /// If the remote refuses it.
    pub fn replace(
        &self,
        remote: &str,
        branch: &str,
        old: Option<&str>,
        commit: &str,
    ) -> Result<()> {
        let full = format!("refs/heads/{branch}");
        let lease = format!("--force-with-lease={full}:{}", old.unwrap_or_default());
        // The hooks are for the app's own code.
        self.run(["push", "--quiet", "--no-verify", &lease, remote, &format!("{commit}:{full}")])
            .map(drop)
    }

    /// The editor Git opens for this person.
    ///
    /// # Errors
    ///
    /// If Git fails.
    pub fn editor(&self) -> Result<String> {
        self.run(["var", "GIT_EDITOR"])
    }
}

/// `files` in a few words, for an error.
#[must_use]
pub fn named(files: &[String]) -> String {
    let mut text = files.iter().take(NAMED_MOST).map(String::as_str).collect::<Vec<_>>().join(", ");
    if files.len() > NAMED_MOST {
        text.push_str(&format!(" and {} more", files.len() - NAMED_MOST));
    }
    crate::say::printable(&text, 400)
}
