// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob build-cache`: CI's cache of the kernel and program builds (ADR
//! 0928). Main's first boot shard builds the system from nothing, as every
//! job on main does, writes down with `record` which commit the build in
//! `target/` is of, and saves it; the jobs of a pull request that build
//! the system restore the newest build main saved and `adopt` it, so that
//! Cargo builds again only what the pull request changed.
//!
//! Cargo takes a crate as built when nothing it was built from, no file
//! the compiler read and no folder a build script watches, is newer than
//! the crate's last build. A checkout writes every file when it is made,
//! after the build it restores, so Cargo would build everything again.
//! `adopt` sets each tracked file that is as it was at the recorded
//! commit, and each folder whose tracked entries are, to [`UNCHANGED`], a
//! time before any build. What differs keeps the time the checkout gave
//! it, which `adopt` checks is after the build was recorded. Rust's
//! sources, from which the kernel and the user programs build `core` and
//! `alloc`, are what the pinned toolchain makes them, so they are set to
//! [`UNCHANGED`] too. Whatever else goes into a build where Cargo does not
//! look is in the cache's key, in `.github/actions/build-cache`: the ports
//! with the Clang that built them, the toolchain, and the parts of `ob`
//! that change a build without Cargo seeing it.
//!
//! What a pull request's build may hide, main's run shows: main never
//! restores a build. `cargo build -v` names each crate it builds again,
//! and the file that made it.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{File, FileTimes};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result};

/// The file in `target/` where `record` writes down the build, which the
/// cache saves with it.
pub const RECORD: &str = "build-cache.toml";

/// The time `adopt` gives what is unchanged since the recorded commit:
/// 2000-01-01, in seconds since the epoch, before any build.
const UNCHANGED: u64 = 946_684_800;

/// How long after the build was recorded a changed file must have been
/// written, in seconds, for `adopt` to trust Cargo to see it as changed:
/// the clocks of two of CI's machines differ by a little.
const CLOCK_SLACK: u64 = 60;

/// How many lines of `git diff` `record` shows when the build changed a
/// tracked file: enough to see what, short of a whole regenerated file.
const DIFF_LINES: usize = 40;

/// A build in `target/` as `record` writes it down.
#[derive(Debug, PartialEq, serde::Deserialize, serde::Serialize)]
struct Record {
    /// The commit the build is of, in full.
    commit: String,
    /// When the build was recorded, after it ended, in seconds since the
    /// epoch: nothing the build wrote is newer.
    recorded: u64,
}

/// A tracked path that differs between the recorded commit and the work
/// tree.
#[derive(Debug, PartialEq)]
enum Change {
    Added(PathBuf),
    Removed(PathBuf),
    Altered(PathBuf),
}

impl Change {
    fn path(&self) -> &Path {
        match self {
            Self::Added(path) | Self::Removed(path) | Self::Altered(path) => path,
        }
    }
}

/// `ob build-cache record|adopt`.
pub fn command(ctx: &Ctx, args: &[String]) -> Result<()> {
    match args {
        [what] if what == "record" => record(ctx),
        [what] if what == "adopt" => adopt(ctx),
        _ => Err(Error::new("`./ob build-cache` takes `record` or `adopt`")
            .hint("see `./ob help build-cache`")),
    }
}

/// Writes down which commit the build in `target/` is of, and when.
///
/// # Errors
///
/// If a tracked file differs from HEAD, as then no commit describes the
/// build, or if git or the record's file fails.
fn record(ctx: &Ctx) -> Result<()> {
    let differ = git(ctx, &["status", "--porcelain", "--untracked-files=no"])?;
    if !differ.is_empty() {
        // How they differ, as the build that changed them ran in CI.
        let diff = git(ctx, &["diff", "--no-color", "--no-ext-diff", "HEAD"])?;
        let diff = String::from_utf8_lossy(&diff);
        let lines: Vec<&str> = diff.lines().collect();
        let mut shown = lines[..lines.len().min(DIFF_LINES)].join("\n");
        if lines.len() > DIFF_LINES {
            shown.push_str(&format!("\n... and {} more lines", lines.len() - DIFF_LINES));
        }
        return Err(Error::new(format!(
            "these tracked files differ from HEAD, so no commit describes the build:\n{}\n\n{shown}",
            String::from_utf8_lossy(&differ).trim_end()
        ))
        .hint("commit what the build writes, or keep it from writing tracked files"));
    }
    let commit = String::from_utf8_lossy(&git(ctx, &["rev-parse", "HEAD"])?).trim().to_string();
    let recorded = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::new("the clock is set before 1970"))?
        .as_secs();
    let record = Record { commit, recorded };
    let text = toml::to_string(&record)
        .map_err(|err| Error::new(format!("writing the build's record: {err}")))?;
    let path = ctx.target.join(RECORD);
    std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    step(&format!("Recorded the build in {} as {}'s", ctx.display(&ctx.target), record.commit));
    Ok(())
}

/// Takes up the build CI restored into `target/`, with Rust's sources
/// from the pinned toolchain.
///
/// # Errors
///
/// If the record cannot be read, the toolchain has no rust-src, the
/// recorded commit cannot be fetched, a changed file is not newer than
/// the build, or a time cannot be set. The build must not be used then.
fn adopt(ctx: &Ctx) -> Result<()> {
    let path = ctx.target.join(RECORD);
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    let record: Record = toml::from_str(&text)
        .map_err(|err| Error::new(format!("reading {}: {err}", path.display())))?;
    let sources = crate::doctor::sysroot(ctx)
        .map(|sysroot| sysroot.join("lib/rustlib/src/rust"))
        .filter(|sources| sources.is_dir())
        .ok_or_else(|| {
            Error::new("the pinned toolchain has no rust-src, which the kernel builds `core` from")
                .hint("run `./ob setup`")
        })?;
    let changed = adopt_from(ctx, &record, &[&sources])?;
    step(&format!(
        "Took up the build of {}; tracked files changed since: {changed}",
        record.commit
    ));
    Ok(())
}

/// Sets what is unchanged since `record`'s commit to [`UNCHANGED`], with
/// every file and folder in `trees`, and gives the number of tracked paths
/// that changed.
fn adopt_from(ctx: &Ctx, record: &Record, trees: &[&Path]) -> Result<usize> {
    fetch(ctx, &record.commit)?;
    // Without renames, so that a file moved away counts where it was too.
    let changes = changes(&git(
        ctx,
        &["diff", "--no-renames", "--name-status", "-z", &record.commit, "--"],
    )?)?;
    let now = paths(&git(ctx, &["ls-files", "-z"])?);
    let then = paths(&git(ctx, &["ls-tree", "-r", "--name-only", "-z", &record.commit])?);
    let folders_now = folders(&now);
    let relisted = relisted_folders(
        changes.iter().filter_map(|change| match change {
            Change::Added(path) | Change::Removed(path) => Some(path.as_path()),
            Change::Altered(_) => None,
        }),
        &folders_now,
        &folders(&then),
    );
    let changed: BTreeSet<&Path> = changes.iter().map(Change::path).collect();

    // Cargo sees a change only in what is newer than the build.
    let after_build = UNIX_EPOCH + Duration::from_secs(record.recorded + CLOCK_SLACK);
    for path in changed.iter().chain(&relisted).map(|path| ctx.root.join(path)) {
        // A path removed, or a folder gone with it, has no time to check.
        let Ok(metadata) = path.symlink_metadata() else { continue };
        let written =
            metadata.modified().context(|| format!("reading the time of {}", path.display()))?;
        if written <= after_build {
            return Err(Error::new(format!(
                "{} differs from {}, which the build is of, but is no newer than the build, \
                 so Cargo would take the build of it as current",
                ctx.display(&path),
                record.commit
            ))
            .hint("the build was saved after this checkout; build without it"));
        }
    }

    for file in now.iter().filter(|file| !changed.contains(file.as_path())) {
        set_unchanged(&ctx.root.join(file))?;
    }
    for folder in folders_now.iter().filter(|folder| !relisted.contains(*folder)) {
        set_unchanged(&ctx.root.join(folder))?;
    }
    for tree in trees {
        set_tree_unchanged(tree)?;
    }
    Ok(changed.len())
}

/// Makes sure `commit` is in this clone, fetching it from `origin` if not:
/// CI's checkouts hold little more than the commit they test.
fn fetch(ctx: &Ctx, commit: &str) -> Result<()> {
    let present = Command::new("git")
        .current_dir(&ctx.root)
        .args(["cat-file", "-e", &format!("{commit}^{{commit}}")])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if present {
        return Ok(());
    }
    let mut args = vec!["fetch", "--quiet", "--no-tags"];
    // A clone with its whole history keeps it: --depth would cut it short.
    if git(ctx, &["rev-parse", "--is-shallow-repository"])?.starts_with(b"true") {
        args.push("--depth=1");
    }
    args.extend(["origin", commit]);
    git(ctx, &args).map(drop)
}

/// Gives `path` the time [`UNCHANGED`], unless it is a symbolic link,
/// which keeps the checkout's time: setting a time through a link sets
/// its target's, and a link's own newer time can only make Cargo build
/// more.
fn set_unchanged(path: &Path) -> Result<()> {
    let metadata =
        path.symlink_metadata().context(|| format!("reading the time of {}", path.display()))?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    let time = UNIX_EPOCH + Duration::from_secs(UNCHANGED);
    File::open(path)
        .and_then(|file| file.set_times(FileTimes::new().set_accessed(time).set_modified(time)))
        .context(|| format!("setting the time of {}", path.display()))
}

/// [`set_unchanged`] for `dir` and everything in it.
fn set_tree_unchanged(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        let entry = entry.context(|| format!("reading {}", dir.display()))?;
        let kind = entry.file_type().context(|| format!("reading {}", entry.path().display()))?;
        if kind.is_dir() {
            set_tree_unchanged(&entry.path())?;
        } else {
            set_unchanged(&entry.path())?;
        }
    }
    set_unchanged(dir)
}

/// The standard output of git run with `args` in the checkout.
fn git(ctx: &Ctx, args: &[&str]) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.current_dir(&ctx.root).args(args);
    Ok(process::output(ctx, &mut cmd)?.stdout)
}

/// The paths of git's `-z` listing.
fn paths(listing: &[u8]) -> Vec<PathBuf> {
    listing
        .split(|&byte| byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| PathBuf::from(OsStr::from_bytes(name)))
        .collect()
}

/// The changes of `git diff --no-renames --name-status -z`: a status, then
/// a path, each ended by a NUL. A change of kind (a file become a link) is
/// an alteration, which leaves the folder's entries as they were.
fn changes(listing: &[u8]) -> Result<Vec<Change>> {
    let mut fields = listing.split(|&byte| byte == 0).filter(|field| !field.is_empty());
    let mut changes = Vec::new();
    while let Some(status) = fields.next() {
        let Some(path) = fields.next() else {
            return Err(Error::new(format!(
                "git diff gave the status {} without a path",
                String::from_utf8_lossy(status)
            )));
        };
        let path = PathBuf::from(OsStr::from_bytes(path));
        changes.push(match status {
            b"A" => Change::Added(path),
            b"D" => Change::Removed(path),
            _ => Change::Altered(path),
        });
    }
    Ok(changes)
}

/// Every folder that holds one of `files`, at any depth, the checkout's
/// root (the empty path) among them.
fn folders(files: &[PathBuf]) -> BTreeSet<&Path> {
    let mut folders = BTreeSet::new();
    for file in files {
        for folder in file.ancestors().skip(1) {
            // A folder already in the set came with every folder above it.
            if !folders.insert(folder) {
                break;
            }
        }
    }
    folders
}

/// The folders whose tracked entries differ between the commit and the
/// work tree, given the paths added and removed and the folders of each
/// side: the folder that holds each such path, and while that folder is
/// itself new or gone, the folder that holds it.
fn relisted_folders<'a>(
    added_or_removed: impl Iterator<Item = &'a Path>,
    now: &BTreeSet<&Path>,
    then: &BTreeSet<&Path>,
) -> BTreeSet<&'a Path> {
    let mut relisted = BTreeSet::new();
    for path in added_or_removed {
        for folder in path.ancestors().skip(1) {
            relisted.insert(folder);
            if now.contains(folder) && then.contains(folder) {
                break;
            }
        }
    }
    relisted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path_set<'a>(names: &[&'a str]) -> BTreeSet<&'a Path> {
        names.iter().map(|name| Path::new(*name)).collect()
    }

    fn owned(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_record_reads_back_as_written() {
        let record = Record { commit: "0123abcd".repeat(5), recorded: 1_796_572_877 };
        let text = toml::to_string(&record).unwrap();
        assert_eq!(toml::from_str::<Record>(&text).unwrap(), record);
    }

    #[test]
    fn the_folders_of_files_are_every_folder_above_them_and_the_root() {
        let files = owned(&["a/b/c.rs", "a/d.rs", "e.rs", "f/g/h/i.rs"]);
        assert_eq!(folders(&files), path_set(&["", "a", "a/b", "f", "f/g", "f/g/h"]));
        assert!(folders(&[]).is_empty());
    }

    #[test]
    fn name_status_reads_as_changes() {
        let listing = b"M\0a/b.rs\0A\0c/new.rs\0D\0gone.rs\0T\0link\0";
        assert_eq!(
            changes(listing).unwrap(),
            [
                Change::Altered("a/b.rs".into()),
                Change::Added("c/new.rs".into()),
                Change::Removed("gone.rs".into()),
                Change::Altered("link".into()),
            ]
        );
        assert!(changes(b"").unwrap().is_empty());
        assert!(changes(b"M\0").unwrap_err().to_string().contains("status M without a path"));
    }

    #[test]
    fn a_folder_is_relisted_up_to_the_first_one_both_sides_hold() {
        let then = owned(&["a/x.rs", "a/y.rs", "b/z.rs", "README"]);
        let now = owned(&["a/x.rs", "a/y.rs", "a/w.rs", "c/d/new.rs", "README"]);
        let (folders_then, folders_now) = (folders(&then), folders(&now));
        let relisted = |paths: &[&'static str]| {
            relisted_folders(paths.iter().map(|path| Path::new(*path)), &folders_now, &folders_then)
        };
        // A file added beside others: only its folder's entries change.
        assert_eq!(relisted(&["a/w.rs"]), path_set(&["a"]));
        // A file in a new folder in a new folder: each new folder, and the
        // root, which gained `c`.
        assert_eq!(relisted(&["c/d/new.rs"]), path_set(&["c/d", "c", ""]));
        // The last file of a folder: the folder, gone, and the root.
        assert_eq!(relisted(&["b/z.rs"]), path_set(&["b", ""]));
        assert!(relisted(&[]).is_empty());
        assert!(folders_then.contains(Path::new("b")) && !folders_now.contains(Path::new("b")));
    }

    /// A cache is found only by the paths it was saved with, and a key
    /// that leaves out what changes a build where Cargo does not look
    /// gives a pull request a build it cannot tell from its own.
    #[test]
    fn the_cache_restores_what_it_saves_and_is_keyed_by_what_cargo_does_not_see() {
        let action = include_str!("../../../.github/actions/build-cache/action.yml");
        let paths: Vec<&str> = action
            .split("path: |\n")
            .skip(1)
            .map(|rest| rest.split("key:").next().unwrap())
            .collect();
        assert_eq!(paths.len(), 2, "the restore and the save each name their paths");
        assert_eq!(paths[0], paths[1], "the restore and the save name other paths");
        assert!(paths[0].contains(&format!("target/{RECORD}\n")), "the record is not saved");
        let unseen = [
            "rust-toolchain.toml",
            "rustc_wrapper.rs",
            "app-build/src/identity.rs",
            "repro.rs",
            "patched.rs",
        ];
        for file in unseen {
            assert!(action.contains(&format!("{file}'")), "the key leaves out {file}");
        }
    }

    /// The build scripts under `dir`, past the folders of builds, of the
    /// crates `ob crates` patches and of the ports' toolchain. A build
    /// script is the `build.rs` beside its crate's manifest; one deeper in
    /// `src` is a module of that name.
    fn build_scripts(dir: &Path, scripts: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let skipped = name == "target" || name == "patched" || name.as_bytes()[0] == b'.';
            if entry.file_type().unwrap().is_dir() && !skipped {
                build_scripts(&entry.path(), scripts);
            } else if name == "build.rs" && dir.join("Cargo.toml").is_file() {
                scripts.push(entry.path());
            }
        }
    }

    /// A build script that names no file is run again whenever the newest
    /// time among its crate's files differs from the last build's, which
    /// `adopt` makes it do, and everything built on its crate with it.
    #[test]
    fn every_build_script_of_the_tree_names_what_it_reads() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut scripts = Vec::new();
        for top in ["kernel", "tools", "userspace"] {
            build_scripts(&root.join(top), &mut scripts);
        }
        assert!(scripts.iter().any(|script| script.ends_with("kernel/radix/build.rs")));
        for script in scripts {
            let text = std::fs::read_to_string(&script).unwrap();
            assert!(text.contains("rerun-if-changed="), "{} names no file", script.display());
        }
    }

    /// A folder under the temporary folder, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ob-build-cache-{name}-{}", std::process::id()));
        // A folder left by an earlier run of the same id may not be there.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn git_in(cwd: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(cwd)
            .args(["-c", "user.name=Ann Example", "-c", "user.email=ann@example.org"])
            .args(["-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn is_unchanged(path: &Path) -> bool {
        let modified = path.symlink_metadata().unwrap().modified().unwrap();
        modified == UNIX_EPOCH + Duration::from_secs(UNCHANGED)
    }

    /// A shallow clone, in `dir/tree`, of the second of two commits, and
    /// the first's hash, as a pull request's checkout and the commit of
    /// main's build: the second changes a/x.rs, adds c/d/new.rs and
    /// removes b/z.rs, the only file of b/.
    fn checkout(dir: &Path) -> (Ctx, String) {
        git_in(dir, &["init", "--quiet", "--bare", "origin.git"]);
        let work = dir.join("work");
        git_in(dir, &["init", "--quiet", "work"]);
        for (name, text) in [("a/x.rs", "x"), ("a/y.rs", "y"), ("b/z.rs", "z"), ("README", "r")] {
            write(&work.join(name), text);
        }
        git_in(&work, &["add", "."]);
        git_in(&work, &["commit", "--quiet", "-m", "built"]);
        let built = git_in(&work, &["rev-parse", "HEAD"]);
        write(&work.join("a/x.rs"), "x, changed");
        write(&work.join("c/d/new.rs"), "new");
        std::fs::remove_dir_all(work.join("b")).unwrap();
        git_in(&work, &["add", "--all", "."]);
        git_in(&work, &["commit", "--quiet", "-m", "tested"]);
        git_in(&work, &["push", "--quiet", "../origin.git", "HEAD:main"]);
        let origin = format!("file://{}", dir.join("origin.git").display());
        git_in(dir, &["clone", "--quiet", "--depth", "1", &origin, "tree"]);
        let tree = dir.join("tree");
        let ctx = Ctx {
            root: tree.clone(),
            out: tree.join("out"),
            target: tree.join("target"),
            config: crate::config::Config::default(),
            verbose: false,
        };
        (ctx, built)
    }

    #[test]
    fn adopting_a_build_sets_only_what_is_unchanged_since_its_commit_to_the_old_time() {
        let dir = scratch("adopt");
        let (ctx, built) = checkout(&dir);
        let sources = dir.join("sources");
        write(&sources.join("library/core/src/lib.rs"), "core");
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        let recorded = hour_ago.duration_since(UNIX_EPOCH).unwrap().as_secs();
        let record = Record { commit: built, recorded };

        // The built commit is not in the shallow clone: adopting fetches it.
        assert_eq!(adopt_from(&ctx, &record, &[&sources]).unwrap(), 3);
        let root = &ctx.root;
        for unchanged in ["a/y.rs", "README", "a"] {
            assert!(is_unchanged(&root.join(unchanged)), "{unchanged} kept the checkout's time");
        }
        for changed in ["a/x.rs", "c/d/new.rs", "c/d", "c", ""] {
            assert!(!is_unchanged(&root.join(changed)), "{changed} was set to the old time");
        }
        for source in ["", "library", "library/core/src/lib.rs"] {
            assert!(is_unchanged(&sources.join(source)), "{source} kept its time");
        }

        // A changed file no newer than the build: Cargo would not see it.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let late = Record { recorded: now, ..record };
        let refused = adopt_from(&ctx, &late, &[]).unwrap_err().to_string();
        assert!(refused.contains("a/x.rs differs from"), "{refused}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_build_is_recorded_only_from_a_tree_as_its_commit_has_it() {
        let dir = scratch("record");
        let (ctx, _) = checkout(&dir);
        std::fs::create_dir_all(&ctx.target).unwrap();
        record(&ctx).unwrap();
        let text = std::fs::read_to_string(ctx.target.join(RECORD)).unwrap();
        let written: Record = toml::from_str(&text).unwrap();
        assert_eq!(written.commit, git_in(&ctx.root, &["rev-parse", "HEAD"]));

        write(&ctx.root.join("a/y.rs"), "y, changed");
        let refused = record(&ctx).unwrap_err().to_string();
        assert!(refused.contains("a/y.rs"), "{refused}");
        // And how it changed, which a CI log shows no other way.
        assert!(refused.contains("\n+y, changed"), "{refused}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
