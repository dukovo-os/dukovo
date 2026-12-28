// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app is made of, held to what Git has of it.
//!
//! [`Git::changed`] says what differs from the last commit, but for what
//! `.gitignore` names. A bundle can hold such a file, a program can be
//! built from one, and `Cargo.lock` can be one. A version made of it could
//! not be made again from its commit, and may carry what was never meant
//! to leave the developer's computer.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use app_build::bundle::FILE;
use app_build::project::Project;
use app_build::{Error, Result, stage};
use serde_json::json;

use super::git::{self, Git};
use super::{is_a_job, tag_of};
use crate::say::Tone;
use crate::{Env, outside};

/// The lock of an app's crates.
const LOCK: &str = "Cargo.lock";
/// How it gets into a commit.
const COMMIT_IT: &str = "Type in the app's folder\n\
     on your computer, and push:\n\
     dukovo build\n\
     git add --force Cargo.lock\n\
     git commit --message \"The crates of the app\" Cargo.lock";
/// Far more than Cargo lists of an app's files.
const LIST_MOST: u64 = 16 << 20;

/// The files of `project` that its bundle takes and those that say how it is
/// made, by their paths in its folder.
///
/// # Errors
///
/// If `bundle.toml` names what is not there.
pub fn files_of(project: &Project) -> Result<Vec<String>> {
    let files = stage::own_files(project).map_err(|wrong| wrong.error(&project.folder))?;
    let files = files.values().map(|file| {
        let parts = file.components().map(|part| part.as_os_str().to_string_lossy());
        parts.collect::<Vec<_>>().join("/")
    });
    let of_the_build = [FILE, "Cargo.toml", LOCK];
    let of_the_build = of_the_build.into_iter().filter(|name| project.folder.join(name).exists());
    Ok(files.chain(of_the_build.map(str::to_string)).collect())
}

/// The error for the files `ignored`, of which a version would be made.
pub fn ignored(ignored: &[String]) -> Error {
    Error::new(format!("Git ignores {}", git::named(ignored))).hint(
        "The version is made of them, and could not be made again from its commit.\n\
         Move what is no part of the app out of its folder. Take the rest out of\n\
         .gitignore, or add it with `git add --force`.",
    )
}

/// Checks that Git knows each file the program of the app in `folder` was
/// built from, and the lock of its crates, and that none of them was written
/// since `began`. Cargo lists the files beside `program`; those below `builds`
/// are made by the build itself.
///
/// # Errors
///
/// If Git does not know one, or one was written, or Git fails, or the list
/// cannot be read.
pub fn check_sources(
    git: &Git,
    folder: &Path,
    (program, builds): (&Path, &Path),
    began: SystemTime,
) -> Result<()> {
    let mut files = listed(&outside::read(&program.with_extension("d"), LIST_MOST)?);
    files.retain(|file| !file.starts_with(builds));
    let workspace = outside::workspace_of(folder);
    files.push(workspace.as_deref().unwrap_or(folder).join(LOCK));
    let unknown = git.unknown_of(&files)?;
    if !unknown.is_empty() {
        return Err(ignored(&unknown));
    }
    // One that was changed and put back is as the commit has it before the
    // build and after it, and the program may be made of what it held between.
    let mut written = git.known_of(&files)?;
    written.retain(|file| written_since(&git.top.join(file), began));
    if written.is_empty() {
        return Ok(());
    }
    let error = format!("written while the version was made: {}", git::named(&written));
    Err(Error::new(error).hint(
        "The version may hold what no commit has. Nothing was published: run the command again.\n\
         A file that the app's own build script writes is best written only when it differs.",
    ))
}

/// Whether the file or folder `path` was written since `began`, as far as its
/// times say. On Unix that is the time of its last change, which no program
/// sets: one that puts a file back may give it the time it had. What cannot be
/// looked at is gone, and so was written.
fn written_since(path: &Path, began: SystemTime) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return true };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let began = began.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        let began = (began.as_secs().cast_signed(), i64::from(began.subsec_nanos()));
        (meta.ctime(), meta.ctime_nsec()) >= began
    }
    #[cfg(not(unix))]
    meta.modified().is_ok_and(|written| written >= began)
}

/// The files that `list`, as Cargo writes it beside what it builds, says
/// that was made of: a line for each thing built, its path, a colon and the
/// files. A space in a path has a backslash before it.
fn listed(list: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for (_, names) in list.lines().filter_map(|line| line.split_once(": ")) {
        let mut path = String::new();
        for part in names.split(' ') {
            if let Some(part) = part.strip_suffix('\\') {
                path.push_str(part);
                path.push(' ');
                continue;
            }
            path.push_str(part);
            if !path.is_empty() {
                files.push(PathBuf::from(std::mem::take(&mut path)));
            }
        }
    }
    files
}

/// Looks at what a package was made of, once it is packed from `project`,
/// whose Cargo workspace is `workspace` if it has a program. What Git
/// ignores and the package holds is said. Where Git does not say, as without
/// Git or in another account's folder, a package is made all the same.
///
/// # Errors
///
/// In a job of a CI system, if the build had to change `Cargo.lock`, or to
/// begin one at the version's tag: then no commit says which crates the app
/// is of.
pub fn look(env: &Env, project: &Project, workspace: Option<&Path>) -> Result<()> {
    let git = match Git::of(&project.folder) {
        Ok(Some(git)) => git,
        Ok(None) => return Ok(()),
        Err(why) if is_a_job() => {
            let text = format!("whether {LOCK} is committed is not known: {why}");
            env.say.news(Tone::Notice, "note", &text, &[]);
            return Ok(());
        }
        // `publish` says it, which needs Git.
        Err(_) => return Ok(()),
    };
    if !has(&git, &project.folder.join(FILE))? {
        return Ok(());
    }
    if let Some(workspace) = workspace.filter(|_| is_a_job())
        && !has_lock(&git, workspace, &tag_of(project.version()?))?
    {
        let text = format!("the commit has no {LOCK}, which a version needs. {COMMIT_IT}");
        env.say.news(Tone::Notice, "note", &text, &[]);
    }
    let unknown = git.unknown(&project.folder, &files_of(project)?)?;
    // The package does not hold the lock.
    let unknown: Vec<_> = unknown.into_iter().filter(|file| file != LOCK).collect();
    if !unknown.is_empty() {
        let text = format!("the package holds what Git does not know: {}", git::named(&unknown));
        env.say.news(Tone::Notice, "note", &text, &[("files", json!(unknown))]);
    }
    Ok(())
}

/// Whether `git` knows the file `path`.
fn has(git: &Git, path: &Path) -> Result<bool> {
    Ok(git.unknown_of(&[path.to_path_buf()])?.is_empty())
}

/// Whether the last commit has the lock of `workspace`, once the app is
/// built: a build begins one that is missing, and brings one up to date that
/// does not fit `Cargo.toml`. A project's first push may come before its
/// first build and have none.
///
/// # Errors
///
/// If the build changed the lock, or there is none at `tag`, the version's.
fn has_lock(git: &Git, workspace: &Path, tag: &str) -> Result<bool> {
    let lock = workspace.join(LOCK);
    if git.is_committed(&lock)? {
        return Ok(true);
    }
    let error = if has(git, &lock)? {
        "the commit's Cargo.lock does not fit the app"
    } else if git.has_tag_here(tag)? {
        "the commit has no Cargo.lock"
    } else {
        return Ok(false);
    };
    Err(Error::new(error)
        .hint(format!("A job builds an app only from the crates its commit names. {COMMIT_IT}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    /// A repository with `files`, all of them committed but those ignored.
    fn repository(name: &str, files: &[(&str, &str)]) -> (Scratch, Git) {
        let scratch = Scratch::new(name);
        for (path, text) in files {
            scratch.write(path, text);
        }
        run(&scratch, &["init", "--quiet"]);
        commit(&scratch);
        let git = Git::of(&scratch.0).unwrap().unwrap();
        (scratch, git)
    }

    fn run(scratch: &Scratch, arguments: &[&str]) {
        let mut git = git::command("git");
        git.current_dir(&scratch.0).args(["-c", "user.name=A", "-c", "user.email=a@example.org"]);
        assert!(git.args(arguments).status().unwrap().success(), "{arguments:?}");
    }

    fn commit(scratch: &Scratch) {
        run(scratch, &["add", "."]);
        run(scratch, &["commit", "--quiet", "--message", "All"]);
    }

    #[test]
    fn cargo_lists_the_files_of_a_program_with_spaces_and_colons_in_their_paths() {
        let list = "/w/target/app: /w/src/main.rs /w/my\\ words/a\\ b.txt\n\n\
                    C:\\w\\app.exe: C:\\w\\src\\main.rs\n/w/none:\n";
        let paths = ["/w/src/main.rs", "/w/my words/a b.txt", "C:\\w\\src\\main.rs"];
        assert_eq!(listed(list), paths.map(PathBuf::from));
    }

    #[test]
    fn a_program_is_built_from_files_that_git_knows() {
        let files = [
            (".gitignore", "/target/\nnotes.rs\n"),
            ("Cargo.toml", "[workspace]\n"),
            ("Cargo.lock", ""),
            ("src/main.rs", ""),
            ("src/notes.rs", ""),
            ("target/dukovo/out/made.rs", ""),
        ];
        let (scratch, git) = repository("sources", &files);
        let (folder, builds) = (&scratch.0, scratch.0.join("target/dukovo"));
        let check = |sources: &[&str]| {
            scratch.write("target/dukovo/app.d", &list_of(folder, sources));
            let made = (&*builds.join("app"), &*builds);
            check_sources(&git, folder, made, SystemTime::now()).map_err(|why| why.to_string())
        };
        // Git's own files and those of the build are no sources, nor is a
        // folder that a build script watches.
        let others = ["src/main.rs", "src", ".git/HEAD", "target/dukovo/out/made.rs"];
        assert_eq!(check(&others), Ok(()));
        let why = check(&["src/main.rs", "src/notes.rs"]).unwrap_err();
        assert_eq!(why, "Git ignores src/notes.rs");
        scratch.write(".gitignore", "/target/\nCargo.lock\n");
        run(&scratch, &["rm", "--quiet", "--cached", "Cargo.lock"]);
        commit(&scratch);
        assert_eq!(check(&["src/main.rs"]).unwrap_err(), "Git ignores Cargo.lock");
    }

    /// What Cargo writes beside a program in `folder` that is made of `sources`.
    fn list_of(folder: &Path, sources: &[&str]) -> String {
        let paths = sources.iter().map(|file| folder.join(file).display().to_string());
        format!("app: {}\n", paths.collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn a_source_that_is_written_while_the_version_is_made_keeps_it_from_being_put_out() {
        let files = [
            (".gitignore", "/target/\n"),
            ("Cargo.toml", "[workspace]\n"),
            ("Cargo.lock", ""),
            ("README.md", "one"),
            ("src/main.rs", "one"),
            ("words/en.txt", "one"),
        ];
        let (scratch, git) = repository("written", &files);
        let (folder, builds) = (&scratch.0, scratch.0.join("target/dukovo"));
        // A build script watches the folder of words.
        scratch.write("target/dukovo/app.d", &list_of(folder, &["src/main.rs", "words"]));
        let check = |began| {
            let made = (&*builds.join("app"), &*builds);
            check_sources(&git, folder, made, began).map_err(|why| why.to_string())
        };
        let pause = || std::thread::sleep(std::time::Duration::from_millis(50));
        for (file, named) in [("src/main.rs", "src/main.rs"), ("words/en.txt", "words/en.txt")] {
            pause();
            let began = SystemTime::now();
            assert_eq!(check(began), Ok(()));
            pause();
            let path = folder.join(file);
            let time = std::fs::metadata(&path).unwrap().modified().unwrap();
            scratch.write(file, "two");
            scratch.write(file, "one");
            if cfg!(unix) {
                let put_back = std::fs::File::options().write(true).open(&path).unwrap();
                put_back.set_modified(time).unwrap();
            }
            assert_eq!(git.changed(&[]).unwrap(), [""; 0], "it is as the commit has it");
            let why = check(began).unwrap_err();
            assert_eq!(why, format!("written while the version was made: {named}"));
        }
        // One that came and went leaves its time to the folder alone.
        pause();
        let began = SystemTime::now();
        pause();
        scratch.write("words/de.txt", "eins");
        std::fs::remove_file(folder.join("words/de.txt")).unwrap();
        assert_eq!(check(began).unwrap_err(), "written while the version was made: words");
        // What the program is not made of may change as it likes.
        pause();
        let began = SystemTime::now();
        pause();
        scratch.write("README.md", "one");
        assert_eq!(check(began), Ok(()));
    }

    #[test]
    fn a_job_builds_an_app_from_the_crates_its_commit_names() {
        let files = [("Cargo.toml", "[workspace]\n"), ("Cargo.lock", "version = 4\n")];
        let (scratch, git) = repository("lock", &files);
        let check = || has_lock(&git, &scratch.0, "v1.0.0").map_err(|why| why.to_string());
        assert_eq!(check(), Ok(true));
        scratch.write("Cargo.lock", "version = 4\n\n");
        assert_eq!(check().unwrap_err(), "the commit's Cargo.lock does not fit the app");
        // One that nobody sees, because Git ignores it, is not there either.
        run(&scratch, &["rm", "--quiet", "--cached", "Cargo.lock"]);
        scratch.write(".gitignore", "Cargo.lock\n");
        commit(&scratch);
        assert_eq!(check(), Ok(false), "a first push comes before a first build");
        run(&scratch, &["tag", "v1.0.0"]);
        assert_eq!(check().unwrap_err(), "the commit has no Cargo.lock");
        run(&scratch, &["add", "--force", "Cargo.lock"]);
        run(&scratch, &["commit", "--quiet", "--message", "The crates of the app"]);
        assert_eq!(check(), Ok(true));
    }
}
