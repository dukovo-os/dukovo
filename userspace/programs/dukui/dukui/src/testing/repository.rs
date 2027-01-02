// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Repository`]: Git repositories made for a test, the same on every
//! computer and every day. It runs the `git` on PATH with none of the
//! person's settings and with fixed names and times, so that commits have
//! the same hashes in every run. A command that fails says what `git` said.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The time of the first commit, in seconds since 1970:
/// 4 March 2025, 09:00 UTC.
const FIRST_TIME: u64 = 1_741_078_800;

/// The home that `git` is given, beside the repositories. None of them has a
/// name that begins with a dot.
const HOME: &str = ".home";

/// A Git repository in a temporary folder, on the branch `main`, removed
/// with the last `Repository` of that folder.
///
/// ```ignore
/// let repository = Repository::new();
/// repository.commit("Add the plan").file("plan.txt", "Oslo\n").make();
/// repository.branch("north");
/// repository.write("plan.txt", "Oslo, then Bergen\n");
/// let app = TestApp::new(app_showing(repository.path()));
/// ```
#[derive(Debug)]
pub struct Repository {
    folders: Rc<Folders>,
    path: PathBuf,
}

/// The temporary folder with all of a test's repositories, and what they
/// share.
#[derive(Debug)]
struct Folders {
    root: PathBuf,
    /// The time `git` sees, which each method that records one moves a minute
    /// on; a command that only reads leaves it, so it changes no hash.
    time: Cell<u64>,
}

impl Drop for Folders {
    fn drop(&mut self) {
        // What is left behind is in the folder for temporary files.
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A commit being put together, made by [`Repository::commit`].
#[must_use = "`.make()` commits"]
#[derive(Debug)]
pub struct TestCommit<'a> {
    repository: &'a Repository,
    message: String,
}

impl TestCommit<'_> {
    /// Writes `holds` to the file at `path` and takes it into the commit.
    pub fn file(self, path: impl AsRef<Path>, holds: impl AsRef<[u8]>) -> Self {
        self.repository.write(path.as_ref(), holds);
        self.repository.add(path);
        self
    }

    /// Takes the file at `path` away, in the commit too.
    pub fn without(self, path: impl AsRef<Path>) -> Self {
        self.repository.git(
            ["rm", "--quiet", "--force", "--"].map(Path::new).into_iter().chain([path.as_ref()]),
        );
        self
    }

    /// Commits what was given here and what was added before, which may be
    /// nothing, and gives the commit's hash.
    pub fn make(self) -> String {
        self.repository.git(["commit", "--quiet", "--allow-empty", "--message", &self.message]);
        self.repository.tick();
        self.repository.head()
    }
}

impl Repository {
    /// An empty repository.
    ///
    /// # Panics
    ///
    /// When there is no `git` to run, or no folder can be made.
    #[expect(clippy::new_without_default, reason = "it makes folders on the disk")]
    #[must_use]
    pub fn new() -> Repository {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let root = loop {
            let number = MADE.fetch_add(1, Ordering::Relaxed);
            let name = format!("dukui-repository-{}-{number}", std::process::id());
            let root = std::env::temp_dir().join(name);
            // A name left by an earlier process of this number is passed by.
            match fs::create_dir(&root) {
                Ok(()) => break root,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("no folder for the test's repository: {error}"),
            }
        };
        // As an app finds it, where the temporary folder is behind a link.
        let root = fs::canonicalize(&root).unwrap_or(root);
        let folders = Rc::new(Folders { root, time: Cell::new(FIRST_TIME) });
        make(&folders.root.join(HOME));
        let path = folders.root.join("repository");
        Repository { folders, path }.begun(&[])
    }

    /// This one, made with `git init` and `options`: with what it goes by
    /// said, as versions of `git` differ in what they do by themselves, and
    /// with no template, which may hold hooks.
    fn begun(self, options: &[&str]) -> Repository {
        make(&self.path);
        let always = ["--initial-branch=main", "--object-format=sha1", "--template="];
        self.git(["init", "--quiet"].iter().chain(&always).chain(options));
        self
    }

    /// The folder of the work tree.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `holds` to the file at `path`, making the folders on the way,
    /// and does not add it.
    ///
    /// # Panics
    ///
    /// When it cannot be written.
    pub fn write(&self, path: impl AsRef<Path>, holds: impl AsRef<[u8]>) {
        let path = self.path.join(path);
        if let Some(folder) = path.parent() {
            make(folder);
        }
        if let Err(error) = fs::write(&path, holds) {
            panic!("the test's file {} is not written: {error}", path.display());
        }
    }

    /// Adds the file at `path` as it is to what the next commit takes.
    pub fn add(&self, path: impl AsRef<Path>) {
        self.git([Path::new("add"), Path::new("--"), path.as_ref()]);
    }

    /// A commit with `message`, on the branch that is checked out.
    pub fn commit(&self, message: &str) -> TestCommit<'_> {
        TestCommit { repository: self, message: message.to_owned() }
    }

    /// The hash of the commit that is checked out.
    #[must_use]
    pub fn head(&self) -> String {
        self.git(["rev-parse", "HEAD"]).trim_end().to_owned()
    }

    /// Makes the branch `name` at the commit that is checked out, and stays
    /// where it is.
    pub fn branch(&self, name: &str) {
        self.git(["branch", name]);
    }

    /// Checks out the branch `name`.
    pub fn switch(&self, name: &str) {
        self.git(["switch", "--quiet", name]);
    }

    /// Merges the branch `name` into the one checked out, always with a
    /// merge commit. Returns false when it stops at a conflict, which stays
    /// in the work tree.
    ///
    /// # Panics
    ///
    /// When `git` fails for another reason.
    pub fn merge(&self, name: &str) -> bool {
        let done = self.run(["merge", "--quiet", "--no-ff", "--no-edit", name]);
        self.tick();
        if done.status.success() {
            return true;
        }
        assert!(
            !self.git(["ls-files", "--unmerged"]).is_empty(),
            "git merge {name} failed: {}",
            said(&done)
        );
        false
    }

    /// Leaves the file at `path` in conflict: two commits change it, one on
    /// the branch `theirs`, which this makes, and one on the branch checked
    /// out, and the merge of the two stops.
    ///
    /// # Panics
    ///
    /// When there is a branch `theirs` already.
    pub fn conflict(&self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        self.commit("Start the file").file(path, "first\n").make();
        let ours = self.git(["branch", "--show-current"]);
        self.git(["switch", "--quiet", "--create", "theirs"]);
        self.commit("Change it one way").file(path, "theirs\n").make();
        self.switch(ours.trim_end());
        self.commit("Change it another way").file(path, "ours\n").make();
        assert!(!self.merge("theirs"), "the two changes merged");
    }

    /// Sets the changes that are not committed aside, new files too.
    pub fn stash(&self, message: &str) {
        self.git(["stash", "push", "--quiet", "--include-untracked", "--message", message]);
        self.tick();
    }

    /// Tags the commit that is checked out as `name`.
    pub fn tag(&self, name: &str) {
        self.git(["tag", name]);
    }

    /// A bare repository in another folder, made this one's remote `origin`,
    /// with the branch that is checked out pushed to it and followed.
    #[must_use]
    pub fn remote(&self) -> Repository {
        let path = self.folders.root.join("origin.git");
        let remote = Repository { folders: self.folders.clone(), path }.begun(&["--bare"]);
        self.git([Path::new("remote"), Path::new("add"), Path::new("origin"), &remote.path]);
        self.git(["push", "--quiet", "--set-upstream", "origin", "HEAD"]);
        remote
    }

    /// A copy of the remote in the folder `name` beside this one, as a second
    /// person's, whose commits and pushes this one can then fetch.
    #[must_use]
    pub fn clone_to(&self, name: &str) -> Repository {
        let path = self.folders.root.join(name);
        self.git([
            Path::new("clone"),
            Path::new("--quiet"),
            Path::new("--template="),
            &self.path,
            &path,
        ]);
        Repository { folders: self.folders.clone(), path }
    }

    /// A second work tree in the folder `name` beside this one, on the new
    /// branch `name`.
    #[must_use]
    pub fn worktree(&self, name: &str) -> Repository {
        let path = self.folders.root.join(name);
        self.git([
            Path::new("worktree"),
            Path::new("add"),
            Path::new("--quiet"),
            Path::new("-b"),
            Path::new(name),
            &path,
        ]);
        Repository { folders: self.folders.clone(), path }
    }

    /// Runs `git` with `arguments` in the work tree, and gives what it
    /// wrote, for what has no method here.
    ///
    /// # Panics
    ///
    /// When `git` fails.
    pub fn git<S: AsRef<std::ffi::OsStr>>(&self, arguments: impl IntoIterator<Item = S>) -> String {
        let arguments: Vec<_> = arguments.into_iter().collect();
        let done = self.run(&arguments);
        assert!(
            done.status.success(),
            "git {:?} failed: {}",
            arguments.iter().map(AsRef::as_ref).collect::<Vec<_>>(),
            said(&done)
        );
        String::from_utf8_lossy(&done.stdout).into_owned()
    }

    /// Moves the time on.
    fn tick(&self) {
        self.folders.time.set(self.folders.time.get() + 60);
    }

    /// `git` as it runs for the test: with nothing of the person's
    /// environment but PATH.
    fn run<S: AsRef<std::ffi::OsStr>>(&self, arguments: impl IntoIterator<Item = S>) -> Output {
        let time = format!("@{} +0000", self.folders.time.get());
        let home = self.folders.root.join(HOME);
        let mut command = Command::new("git");
        command.current_dir(&self.path).env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command
            .env("HOME", home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // An older `git` passes this over, as it has no other form.
            .env("GIT_DEFAULT_REF_FORMAT", "files")
            .env("GIT_CEILING_DIRECTORIES", &self.folders.root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .env("GIT_AUTHOR_NAME", "Robin Sample")
            .env("GIT_AUTHOR_EMAIL", "robin@example.com")
            .env("GIT_COMMITTER_NAME", "Robin Sample")
            .env("GIT_COMMITTER_EMAIL", "robin@example.com")
            .env("GIT_AUTHOR_DATE", &time)
            .env("GIT_COMMITTER_DATE", &time)
            .args(arguments);
        match command.output() {
            Ok(done) => done,
            Err(error) => panic!(
                "testing::Repository needs git, and `git` did not start: {error}. Install git, \
                 or put it on PATH"
            ),
        }
    }
}

fn make(folder: &Path) {
    if let Err(error) = fs::create_dir_all(folder) {
        panic!("the test's folder {} is not made: {error}", folder.display());
    }
}

fn said(done: &Output) -> String {
    let (out, error) =
        (String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
    format!("{}\n{out}{error}", done.status)
}
