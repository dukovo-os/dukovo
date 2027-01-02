// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's data, as each version left it (ADR 0384). Before another
//! version of an app first runs for a person, a copy is kept of the app's
//! data folder as the version that last ran left it, so that going back to
//! that version brings its data back too.
//!
//! bundled(8) does it where the person's apps' data is, before it gives
//! the run its folder (ADR 1099), and reads and writes each copy as the
//! person, so that it holds only what they may read. `bundle run` does it
//! itself for root's apps and a system account's, and bundled, as root,
//! for a service's (ADR 0386).
//!
//! - `.snapshots/FOLDER/.ran`, in the folder the data folders are in, says
//!   which version last ran.
//! - `.snapshots/FOLDER/VERSION` is the data that version left.
//! - `.snapshots/FOLDER/.exchange` is there while the data of two versions
//!   change places: the version whose data comes back. `.ran` says whose
//!   goes, and which of the two copies are there says how far it got.
//!
//! FOLDER is the name of the app's data folder: its short name, or its ID
//! where it was not moved (ADR 0930).
//!
//! Going to a newer version, the data is copied and goes on with it.
//! Going back to an older one whose data is kept, the two change places,
//! so that what the newer version left is kept in turn. A copy is kept
//! for 30 days.
//!
//! The machine may stop at any point and the data of both versions is
//! whole. The copy of the version that last ran is removed only while its
//! data is in its place, which no `.exchange` says otherwise of, and an
//! exchange that was cut short is ended before anything else is done: it is
//! finished, or taken back when the version that last ran runs again. An app
//! whose data cannot be exchanged does not start, as it would change the
//! data of another version. An app whose data only cannot be copied starts,
//! and the person is told.
//!
//! Every name is looked up in a folder that is open, one part at a time
//! and never through a link: an app may change its data while it is
//! copied, and must not lead the copy elsewhere.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::time::{Duration, SystemTime};

use super::catalogs::compare_versions;
use super::folder::{DEPTH_MAX, Dir, fd_stat};
use super::stops;
use crate::util::strip_os_error;

/// The folder of copies, beside the data folders.
pub const SNAPSHOTS: &str = ".snapshots";
/// The file that says which version last ran, in an app's copies.
const RAN: &str = ".ran";
/// What that file is called until the copy of the data is whole.
const NEXT: &str = ".next";
/// The file that says which version's data comes back, while it does.
const EXCHANGE: &str = ".exchange";
/// The most that file holds: a version is far shorter.
const RAN_MAX: u64 = 256;
/// How long a copy is kept.
pub const KEPT_FOR: Duration = Duration::from_hours(30 * 24);

/// A version as a folder's name: no `/`, and not hidden.
fn usable(version: &str) -> bool {
    !version.is_empty() && !version.contains('/') && !version.starts_with('.')
}

/// Whether `st` is of the kind `kind`, `S_IFDIR` and the like.
fn is(st: &libc::stat, kind: libc::mode_t) -> bool {
    st.st_mode & libc::S_IFMT == kind
}

/// How [`copy_into`] makes a copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copying {
    /// Each file and folder is given its owner, as only root may: they are
    /// whoever's copies them otherwise.
    pub owners: bool,
}

/// Copies what the folder `from` holds into the folder `to`, which is
/// empty, and gives `to` the mode, the time and the attributes of `from`:
/// folders, files and links, each as it is, byte for byte, its access lists
/// among its attributes. Anything else, as a socket's name, is no data and
/// is left out. No copy runs as another user than who starts it.
///
/// # Errors
///
/// The first thing that cannot be read or made, after the names that lead to
/// it, which leaves part of a copy in `to`; `ErrorKind::Other` for folders deeper than
/// [`DEPTH_MAX`].
pub fn copy_into(from: &Dir, to: &Dir, how: Copying) -> io::Result<()> {
    copy_level(from, to, how, 0)
}

fn copy_level(from: &Dir, to: &Dir, how: Copying, depth: usize) -> io::Result<()> {
    for name in from.entries()? {
        stops::write()?;
        // One that went since is none to copy.
        let Some(st) = from.stat_at(&name)? else { continue };
        let copied = if is(&st, libc::S_IFDIR) && depth == DEPTH_MAX {
            // One more in the copy, and it could not be removed.
            Err(io::Error::other("its folders go too deep"))
        } else if is(&st, libc::S_IFDIR) {
            to.make(&name, 0o700)
                .and_then(|()| copy_level(&from.dir_at(&name)?, &to.dir_at(&name)?, how, depth + 1))
        } else if is(&st, libc::S_IFREG) {
            copy_file(from, to, &name, how)
        } else if is(&st, libc::S_IFLNK) {
            copy_link(from, to, &name, how, &st)
        } else {
            Ok(())
        };
        copied.map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", name.display())))?;
    }
    finish(&file_of(from)?, &file_of(to)?, &from.stat()?, how)
}

/// The folder `dir`, as the standard library changes one.
fn file_of(dir: &Dir) -> io::Result<File> {
    dir.as_fd().try_clone_to_owned().map(File::from)
}

/// Copies the file `name` of `from` into `to`: the two share their data on
/// a disk that can, and one that is changed after takes room of its own.
fn copy_file(from: &Dir, to: &Dir, name: &OsStr, how: Copying) -> io::Result<()> {
    let mut source = File::from(from.open_at(name, false)?);
    let st = fd_stat(&source)?;
    if !is(&st, libc::S_IFREG) {
        return Err(io::Error::other("changed as it was copied"));
    }
    let mut copy = File::from(to.create_new(name, 0o600)?);
    if sysapi::fs::clone_data(&copy, &source).is_err() {
        io::copy(&mut source, &mut copy)?;
    }
    finish(&source, &copy, &st, how)
}

/// Makes the link `name` of `from`, which `st` is of, in `to`. A link has
/// no attribute that its owner could give it.
fn copy_link(from: &Dir, to: &Dir, name: &OsStr, how: Copying, st: &libc::stat) -> io::Result<()> {
    let target = from.read_link(name)?;
    let target = target.ok_or_else(|| io::Error::other("changed as it was copied"))?;
    to.symlink(&target, name)?;
    if how.owners { to.set_owner_at(name, st.st_uid, st.st_gid) } else { Ok(()) }
}

/// Gives `copy` what else `source`, which `st` is of, has beside its text.
/// The owner comes before the attributes, which a change of owner may take
/// away, and the mode last, since an access list sets part of it. It is
/// without the bits that run a program as its owner: no copy is to have
/// more than who made it.
fn finish(source: &File, copy: &File, st: &libc::stat, how: Copying) -> io::Result<()> {
    if how.owners {
        std::os::unix::fs::fchown(copy, Some(st.st_uid), Some(st.st_gid))?;
    }
    sysapi::fs::copy_xattrs(source, copy, |name| is_copied(name, how))?;
    sysapi::fs::set_mode(copy, st.st_mode & 0o1777)?;
    let since = Duration::new(
        u64::try_from(st.st_mtime).unwrap_or(0),
        u32::try_from(st.st_mtime_nsec).unwrap_or(0),
    );
    copy.set_modified(SystemTime::UNIX_EPOCH + since)
}

/// Whether a copy has the extended attribute `name` of what it is of: the
/// access lists, what programs keep there for themselves, and what root
/// alone may give, when it copies. What a program may do beyond who runs it
/// (`security.capability`) is left out, as such bits of the mode are.
fn is_copied(name: &OsStr, how: Copying) -> bool {
    let name = name.as_bytes();
    let of_root = name.starts_with(b"trusted.") || name.starts_with(b"security.");
    name.starts_with(b"user.")
        || name.starts_with(b"system.posix_acl_")
        || (how.owners && of_root && name != b"security.capability")
}

/// The folder `name` in `parent`, made for whoever runs this alone when it
/// is not there.
fn made(parent: &Dir, name: &str) -> io::Result<Dir> {
    if parent.stat_at(name)?.is_none() {
        stops::write()?;
        parent.make(name, 0o700)?;
    }
    parent.dir_at(name)
}

/// Marks the folder `name` of `parent`, a copy or what is to be one, as made
/// `now`, which [`prune`] counts from: by its own time, one kept today may be
/// older than any copy is kept.
fn touch(parent: &Dir, name: &str, now: SystemTime) -> io::Result<()> {
    stops::change()?;
    file_of(&parent.dir_at(name)?)?.set_modified(now)
}

/// Removes the copies in `copies` older than [`KEPT_FOR`]. One that cannot
/// be removed is tried again at the next run.
fn prune(copies: &Dir, now: SystemTime) {
    for name in copies.names().unwrap_or_default() {
        let Ok(Some(st)) = copies.stat_at(&name) else { continue };
        let made = Duration::from_secs(u64::try_from(st.st_mtime).unwrap_or(0));
        let age = now.duration_since(SystemTime::UNIX_EPOCH + made);
        if is(&st, libc::S_IFDIR) && age.is_ok_and(|age| age > KEPT_FOR) {
            let _ = stops::change().and_then(|()| copies.remove_tree(&name, 0));
        }
    }
}

/// The version that the file `name` of `copies` says; empty for none. What
/// is no file, holds more than a version, or has another name elsewhere is
/// not one this made, and goes: a person's program may have put it there for
/// bundled to read.
fn version_in(copies: &Dir, name: &str) -> io::Result<String> {
    let Some(st) = copies.stat_at(name)? else { return Ok(String::new()) };
    let large = u64::try_from(st.st_size).is_ok_and(|size| size > RAN_MAX);
    if !is(&st, libc::S_IFREG) || st.st_nlink != 1 || large {
        stops::change()?;
        copies.remove_tree(name, 0)?;
        return Ok(String::new());
    }
    let (text, _) = copies.read(name, RAN_MAX)?;
    Ok(String::from_utf8_lossy(&text).trim().into())
}

/// Writes `version` to the file `name` of `copies`, whole or not at all,
/// and on the disk as this returns, with all that was done in `copies`
/// before.
fn say(copies: &Dir, name: &str, version: &str) -> io::Result<()> {
    let new = format!("{name}.new");
    stops::change()?;
    copies.remove_tree(&new, 0)?;
    stops::write()?;
    let mut file = File::from(copies.create_new(&new, 0o600)?);
    file.write_all(format!("{version}\n").as_bytes())?;
    file.sync_all()?;
    stops::change()?;
    copies.rename(&new, name)?;
    copies.sync()
}

/// The exchange of the data of two versions of an app, whose copies are in
/// `copies`: the data, the folder `folder` in `app_data`, is that of the
/// version `ran`, and is to be that of `back`, which is kept as a copy.
///
/// [`EXCHANGE`] is on the disk from before the first rename until after the
/// last, and there is no copy of `ran` when it is written. So the copies
/// that are there say what was renamed, and what was not is renamed then.
/// Nothing is removed meanwhile, and a rename replaces no folder but an
/// empty one, which a run makes where it finds none.
struct Exchange<'a> {
    app_data: &'a Dir,
    folder: &'a str,
    copies: &'a Dir,
    ran: String,
    back: String,
    now: SystemTime,
}

impl Exchange<'_> {
    /// The one that `copies` has the record of, cut short, if there is one.
    /// A record that no two versions' copies bear out goes: none was begun.
    fn cut_short<'a>(
        app_data: &'a Dir,
        folder: &'a str,
        copies: &'a Dir,
        now: SystemTime,
    ) -> io::Result<Option<Exchange<'a>>> {
        let back = version_in(copies, EXCHANGE)?;
        if back.is_empty() {
            return Ok(None);
        }
        let ran = version_in(copies, RAN)?;
        let cut = Exchange { app_data, folder, copies, ran, back, now };
        let known = usable(&cut.ran) && usable(&cut.back) && cut.ran != cut.back;
        if known && (cut.has(&cut.ran)? || cut.has(&cut.back)?) {
            return Ok(Some(cut));
        }
        cut.forget()?;
        Ok(None)
    }

    /// Whether there is a copy of `version`.
    fn has(&self, version: &str) -> io::Result<bool> {
        Ok(self.copies.stat_at(version)?.is_some())
    }

    /// Makes the exchange, from the start or from where it was cut short:
    /// `back` is then the version that ran last. One that fails is taken
    /// back.
    fn finish(&self) -> io::Result<()> {
        let finished = self.change_places(&self.ran, &self.back).and_then(|()| {
            stops::change()?;
            self.copies.rename(EXCHANGE, RAN)?;
            self.copies.sync()
        });
        if finished.is_err() {
            // What cannot be taken back has its record still, for the next
            // run to end.
            let _ = self.take_back();
        }
        finished
    }

    /// Has the data be that of `ran` again, and the copy that of `back`.
    fn take_back(&self) -> io::Result<()> {
        self.change_places(&self.back, &self.ran)?;
        self.forget()
    }

    /// Keeps the data as the copy of `gone`, unless there is one, and then
    /// has the copy of `come` be the data, if there is one.
    fn change_places(&self, gone: &str, come: &str) -> io::Result<()> {
        if !self.has(gone)? {
            // Before the rename, since nothing looks at it after a stop.
            touch(self.app_data, self.folder, self.now)?;
            stops::change()?;
            self.app_data.move_to(self.folder, self.copies, gone)?;
            self.synced()?;
        }
        if self.has(come)? {
            stops::change()?;
            self.copies.move_to(come, self.app_data, self.folder)?;
            self.synced()?;
        }
        Ok(())
    }

    /// Has the renames so far on the disk, before the next.
    fn synced(&self) -> io::Result<()> {
        self.copies.sync()?;
        self.app_data.sync()
    }

    /// Removes the record.
    fn forget(&self) -> io::Result<()> {
        stops::change()?;
        self.copies.unlink(EXCHANGE)?;
        self.copies.sync()
    }

    /// What the person is told of it.
    fn said(&self) -> String {
        let Exchange { folder, ran, back, .. } = self;
        let days = KEPT_FOR.as_secs() / 86_400;
        format!(
            "{folder}: brought back the data {back} left, and kept what {ran} left for {days} days"
        )
    }
}

/// Makes a copy of an app's data in the folder of its copies, under the
/// name given, as [`carry`] asks.
pub type Copy<'a> = &'a dyn Fn(&Dir, &str) -> io::Result<()>;

/// Makes copies of the data folder `folder` in `app_data` as this program
/// reads it and makes files, each as `how` says.
pub fn copier<'a>(
    app_data: &'a Dir,
    folder: &'a str,
    how: Copying,
) -> impl Fn(&Dir, &str) -> io::Result<()> + 'a {
    move |copies, name| {
        copies.make(name, 0o700)?;
        copy_into(&app_data.dir_at(folder)?, &copies.dir_at(name)?, how)
    }
}

/// Readies `copies` to have the data of `ran`, the version that last ran:
/// the copy it left before goes, as its data is newer, and once that is on
/// the disk, the file `record` says that the data is to be `version`'s.
fn begin(copies: &Dir, ran: &str, record: &str, version: &str) -> io::Result<()> {
    stops::change()?;
    copies.remove_tree(ran, 0)?;
    copies.sync()?;
    say(copies, record, version)
}

/// Keeps a copy of the data that `ran` left, which `copy` makes, and then
/// says that `version` ran last. The file that says so is written before the
/// copy, so that no full disk comes between the two.
fn keep(
    copies: &Dir,
    (ran, version): (&str, &str),
    now: SystemTime,
    copy: Copy<'_>,
) -> io::Result<()> {
    let kept = begin(copies, ran, NEXT, version)
        .and_then(|()| stops::write())
        .and_then(|()| copy(copies, ran))
        .and_then(|()| touch(copies, ran, now))
        // A copy that is not whole on the disk is none.
        .and_then(|()| copies.sync())
        .and_then(|()| stops::change())
        .and_then(|()| copies.rename(NEXT, RAN))
        .and_then(|()| copies.sync());
    if kept.is_err() {
        // Nor is a part of one: it goes, or the next run removes it.
        let _ = stops::change().and_then(|()| copies.remove_tree(ran, 0));
    }
    kept
}

/// Brings the data of an app, the folder `folder` in `app_data`, which is
/// there, to `version`, which is about to run, `now`: what is to be said of
/// it, if anything. `copy` makes each copy.
///
/// # Errors
///
/// Why the app is not to run, in words: its data is that of another version,
/// or may be. What each version left is whole.
pub fn carry(
    app_data: &Dir,
    folder: &str,
    version: &str,
    now: SystemTime,
    copy: Copy<'_>,
) -> Result<Option<String>, String> {
    let failed = |e: io::Error| format!("{SNAPSHOTS}/{folder}: {}", strip_os_error(&e));
    let not_kept = |e| Ok(Some(format!("{folder}: its data as it was is not kept: {}", failed(e))));
    let copies = match made(app_data, SNAPSHOTS).and_then(|all| made(&all, folder)) {
        Ok(copies) => copies,
        // A folder that there was no room to make has no exchange in it.
        Err(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
            return not_kept(e);
        }
        Err(e) => return Err(failed(e)),
    };
    let mut said = None;
    if let Some(cut) = Exchange::cut_short(app_data, folder, &copies, now).map_err(failed)? {
        if cut.ran == version {
            cut.take_back().map_err(failed)?;
        } else {
            cut.finish().map_err(failed)?;
            said = Some(cut.said());
        }
    }
    let ran = version_in(&copies, RAN).map_err(failed)?;
    if ran == version {
        prune(&copies, now);
        return Ok(said);
    }
    if !usable(&ran) || !usable(version) {
        return say(&copies, RAN, version).map_or_else(not_kept, |()| Ok(None));
    }
    // A copy is the data's owner's, as the app's folder is once it is back.
    let owner = app_data.dir_at(folder).and_then(|data| data.stat());
    let owner = owner.map_err(|e| format!("{folder}: {}", strip_os_error(&e)))?.st_uid;
    let back = copies.stat_at(version).map_err(failed)?;
    let back = back.is_some_and(|st| is(&st, libc::S_IFDIR) && st.st_uid == owner);
    let said = if back && compare_versions(version, &ran) == Ordering::Less {
        let back = version.to_string();
        let exchange = Exchange { app_data, folder, copies: &copies, ran, back, now };
        begin(&copies, &exchange.ran, EXCHANGE, version)
            .and_then(|()| exchange.finish())
            .map_err(|e| format!("the data {version} left is not brought back: {}", failed(e)))?;
        exchange.said()
    } else if let Err(e) = keep(&copies, (&ran, version), now, copy) {
        return not_kept(e);
    } else {
        let days = KEPT_FOR.as_secs() / 86_400;
        format!("{folder}: kept a copy of the data {ran} left, for {days} days, to go back to")
    };
    prune(&copies, now);
    Ok(Some(said))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    use super::*;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    /// An empty folder of the test `what`, by its path and open.
    fn scratch(what: &str) -> (PathBuf, Dir) {
        let path = std::env::temp_dir().join(format!("snapshots-{what}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        let dir = Dir::open(path.to_str().unwrap()).unwrap();
        (path, dir)
    }

    /// [`carry`], with copies made as this program may.
    fn run(app_data: &Dir, id: &str, version: &str, now: SystemTime) -> Option<String> {
        let copy = copier(app_data, id, Copying::default());
        carry(app_data, id, version, now, &copy).unwrap()
    }

    #[test]
    fn data_goes_forward_and_comes_back() {
        let (app_data, dir) = scratch("carry");
        let id = "org.example.notes";
        let data = app_data.join(id);
        fs::create_dir_all(data.join("inner")).unwrap();
        fs::write(data.join("notes"), "1.0.0\n").unwrap();
        fs::write(data.join("inner/x"), "x").unwrap();
        std::os::unix::fs::symlink("notes", data.join("link")).unwrap();
        let now = SystemTime::now();
        // The first run says nothing; the same version again, nothing.
        assert_eq!(run(&dir, id, "1.0.0", now), None);
        assert_eq!(run(&dir, id, "1.0.0", now), None);
        // Forward: a copy of what 1.0.0 left, and the data goes on.
        let said = run(&dir, id, "1.1.0", now).unwrap();
        assert!(said.contains("kept a copy of the data 1.0.0 left, for 30 days"), "{said}");
        let copy = app_data.join(SNAPSHOTS).join(id).join("1.0.0");
        assert_eq!(read(&copy.join("notes")), "1.0.0\n");
        assert_eq!(read(&copy.join("inner/x")), "x");
        assert_eq!(fs::read_link(copy.join("link")).unwrap(), Path::new("notes"));
        fs::write(data.join("notes"), "1.0.0\n1.1.0\n").unwrap();
        // Back: 1.0.0's data comes back, and 1.1.0's is kept.
        let said = run(&dir, id, "1.0.0", now).unwrap();
        assert!(said.contains("brought back the data 1.0.0 left"), "{said}");
        assert_eq!(read(&data.join("notes")), "1.0.0\n");
        let newer = app_data.join(SNAPSHOTS).join(id).join("1.1.0");
        assert_eq!(read(&newer.join("notes")), "1.0.0\n1.1.0\n");
        // Back to a version with no copy: the data stays as it is.
        let said = run(&dir, id, "0.9.0", now).unwrap();
        assert!(said.contains("kept a copy of the data 1.0.0 left"), "{said}");
        assert_eq!(read(&data.join("notes")), "1.0.0\n");
        // Copies older than 30 days go.
        let later = now + KEPT_FOR + Duration::from_secs(60);
        assert_eq!(run(&dir, id, "0.9.0", later), None);
        assert!(!newer.exists() && !copy.exists());
        fs::remove_dir_all(&app_data).unwrap();
    }

    const NOTES: &str = "notes";
    const OLD: &str = "as 1.0 left it";
    const NEW: &str = "as 1.1 left it";

    /// The data of an app whose 1.1 ran last, after 1.0 and an earlier run
    /// of 1.1, which left a copy each, as [`scratch`] gives it.
    fn after_1_1(what: &str) -> (PathBuf, Dir) {
        let (path, dir) = scratch(what);
        for (folder, text) in [
            ("notes", NEW),
            (".snapshots/notes/1.0", OLD),
            (".snapshots/notes/1.1", "as an earlier 1.1 left it"),
        ] {
            fs::create_dir_all(path.join(folder)).unwrap();
            fs::write(path.join(folder).join("db"), text).unwrap();
        }
        // Older than any copy is kept, as an app's folder may be.
        let long_ago = SystemTime::now() - 2 * KEPT_FOR;
        File::open(path.join("notes")).unwrap().set_modified(long_ago).unwrap();
        fs::write(path.join(".snapshots/notes/.ran"), "1.1\n").unwrap();
        (path, dir)
    }

    /// What of the data and of the two versions' copies is there, and holds
    /// `text`.
    fn holding(path: &Path, text: &str) -> Vec<&'static str> {
        let mut places = vec!["notes", ".snapshots/notes/1.0", ".snapshots/notes/1.1"];
        places.retain(|at| fs::read_to_string(path.join(at).join("db")).is_ok_and(|t| t == text));
        places
    }

    /// `version` is run, whose data folder is made when there is none, as
    /// each caller of [`carry`] makes it.
    fn next_run(path: &Path, dir: &Dir, version: &str) -> Result<Option<String>, String> {
        fs::create_dir_all(path.join("notes")).unwrap();
        let copy = copier(dir, NOTES, Copying::default());
        carry(dir, NOTES, version, SystemTime::now(), &copy)
    }

    /// Whether the first run stopped, once the second did not: 1.0 runs after
    /// 1.1 and is stopped after `changes` changes, `second` then after
    /// `more`, and `third` is not. The data of both is whole after each.
    fn cut_twice(changes: usize, (second, more): (&str, usize), third: &str) -> Option<bool> {
        let at = format!("{changes} changes of 1.0, then {more} of {second}");
        let (path, dir) = after_1_1("stops");
        let whole = |text| assert!(!holding(&path, text).is_empty(), "{text}: {at}");
        let cut = |changes, version| {
            let stopped = stops::tests::stopped_after(changes, || {
                let _ = next_run(&path, &dir, version);
            });
            whole(OLD);
            whole(NEW);
            stopped
        };
        let stopped = cut(changes, "1.0");
        let stopped_again = cut(more, second);
        let ran = read(&path.join(".snapshots/notes/.ran"));
        let data = holding(&path, OLD).contains(&"notes");
        // Where 1.1 went on with what 1.0 left, that is what it leaves.
        if !(ran == "1.1\n" && data) {
            next_run(&path, &dir, third).unwrap();
            assert!(!path.join(".snapshots/notes/.exchange").exists(), "{at}");
            whole(OLD);
            whole(NEW);
            let data = if third == "1.0" || ran == "1.0\n" { OLD } else { NEW };
            assert_eq!(holding(&path, data)[0], "notes", "{at}");
        }
        fs::remove_dir_all(&path).unwrap();
        (!stopped_again).then_some(stopped)
    }

    #[test]
    fn a_machine_that_stops_as_data_comes_back_loses_no_versions_data() {
        // The run that is cut short, one after it that is cut short too, and
        // the first that is not.
        for (second, third) in [("1.0", "1.0"), ("1.1", "1.1"), ("1.0", "1.1"), ("1.1", "1.0")] {
            let mut changes = 0;
            while (0..).find_map(|more| cut_twice(changes, (second, more), third)) == Some(true) {
                changes += 1;
            }
            assert!(changes > 5, "every rename was stopped before: {changes}");
        }
    }

    #[test]
    fn an_exchange_that_fails_is_taken_back_and_the_app_does_not_start() {
        let mut changes = 0;
        loop {
            let (path, dir) = after_1_1("fails");
            let mut run = Ok(None);
            let failed = stops::tests::failed_after(changes, || {
                run = next_run(&path, &dir, "1.0");
            });
            if !failed {
                break;
            }
            // Copies that are too old go another day.
            if let Err(why) = run {
                assert!(why.contains("the disk failed"), "{why}");
                assert_eq!(holding(&path, NEW), ["notes"], "{changes}");
                assert_eq!(holding(&path, OLD), [".snapshots/notes/1.0"], "{changes}");
                assert!(!path.join(".snapshots/notes/.exchange").exists(), "{changes}");
            } else {
                assert_eq!(holding(&path, OLD), ["notes"], "{changes}");
                assert_eq!(holding(&path, NEW), [".snapshots/notes/1.1"], "{changes}");
            }
            fs::remove_dir_all(&path).unwrap();
            changes += 1;
        }
        assert!(changes > 5, "every rename failed once: {changes}");
    }

    #[test]
    fn no_data_comes_back_on_a_full_disk_and_none_is_lost() {
        let (path, dir) = after_1_1("full");
        stops::tests::on_a_full_disk(|| {
            for _ in 0..2 {
                let why = next_run(&path, &dir, "1.0").unwrap_err();
                assert!(why.starts_with("the data 1.0 left is not brought back: "), "{why}");
                assert_eq!(holding(&path, NEW), ["notes"]);
                assert_eq!(holding(&path, OLD), [".snapshots/notes/1.0"]);
            }
            // The version whose data is there runs.
            assert_eq!(next_run(&path, &dir, "1.1"), Ok(None));
        });
        let said = next_run(&path, &dir, "1.0").unwrap().unwrap();
        assert!(said.contains("brought back the data 1.0 left"), "{said}");
        assert_eq!(holding(&path, NEW), [".snapshots/notes/1.1"]);
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn an_exchange_that_was_begun_needs_no_room_to_end() {
        let mut changes = 0;
        loop {
            let (path, dir) = after_1_1("begun");
            let stopped = stops::tests::stopped_after(changes, || {
                let _ = next_run(&path, &dir, "1.0");
            });
            if path.join(".snapshots/notes/.exchange").exists() {
                stops::tests::on_a_full_disk(|| {
                    let said = next_run(&path, &dir, "1.0").unwrap().unwrap();
                    assert!(said.contains("brought back the data 1.0 left"), "{said}");
                });
                assert_eq!(holding(&path, OLD), ["notes"]);
                assert_eq!(holding(&path, NEW), [".snapshots/notes/1.1"]);
            }
            fs::remove_dir_all(&path).unwrap();
            if !stopped {
                break;
            }
            changes += 1;
        }
    }

    #[test]
    fn a_machine_that_stops_as_data_is_copied_leaves_it_as_it_was() {
        for next in ["1.2", "1.1"] {
            let mut changes = 0;
            loop {
                let (path, dir) = after_1_1("copied");
                let stopped = stops::tests::stopped_after(changes, || {
                    let _ = next_run(&path, &dir, "1.2");
                });
                assert_eq!(holding(&path, NEW)[0], "notes", "{changes}");
                next_run(&path, &dir, next).unwrap();
                assert_eq!(holding(&path, NEW)[0], "notes", "{changes}");
                let ran = read(&path.join(".snapshots/notes/.ran"));
                if ran == "1.2\n" {
                    // What it left is there to go back to.
                    assert_eq!(holding(&path, NEW).len(), 2, "{changes}");
                }
                assert_eq!(holding(&path, OLD), [".snapshots/notes/1.0"], "{changes}");
                fs::remove_dir_all(&path).unwrap();
                if !stopped {
                    break;
                }
                changes += 1;
            }
        }
    }

    #[test]
    fn a_record_that_nothing_bears_out_moves_nothing() {
        let (path, dir) = after_1_1("planted");
        let record = path.join(".snapshots/notes/.exchange");
        for version in ["0.9", "../../secret", "1.1", ""] {
            fs::write(&record, version).unwrap();
            // An older copy of the data would say that it was moved already.
            let _ = fs::remove_dir_all(path.join(".snapshots/notes/1.1"));
            assert_eq!(next_run(&path, &dir, "1.1"), Ok(None), "{version}");
            assert_eq!(holding(&path, NEW), ["notes"], "{version}");
            assert!(version.is_empty() || !record.exists(), "{version}");
        }
        fs::remove_file(&record).unwrap();
        std::os::unix::fs::symlink("../../notes/db", &record).unwrap();
        assert_eq!(next_run(&path, &dir, "1.1"), Ok(None));
        assert_eq!(holding(&path, NEW), ["notes"]);
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn a_copy_that_fails_leaves_the_data_and_no_part_of_it() {
        let (app_data, dir) = scratch("failed");
        fs::create_dir(app_data.join("notes")).unwrap();
        fs::write(app_data.join("notes/a"), "a").unwrap();
        let now = SystemTime::now();
        assert_eq!(run(&dir, "notes", "1.0", now), None);
        let full = |copies: &Dir, name: &str| {
            copies.make(name, 0o700)?;
            Err(io::Error::other("no room"))
        };
        // The app starts all the same, and its person is told.
        let said = carry(&dir, "notes", "1.1", now, &full).unwrap().unwrap();
        let why = "its data as it was is not kept: .snapshots/notes: no room";
        assert_eq!(said, format!("notes: {why}"));
        assert_eq!(read(&app_data.join("notes/a")), "a");
        assert!(!app_data.join(".snapshots/notes/1.0").exists());
        // The next run tries again.
        assert!(run(&dir, "notes", "1.1", now).unwrap().contains("kept a copy"));
        fs::remove_dir_all(&app_data).unwrap();
    }

    #[test]
    fn a_version_is_read_from_no_link_and_no_file_named_elsewhere() {
        let (app_data, dir) = scratch("ran");
        let copies = app_data.join(".snapshots/notes");
        fs::create_dir_all(&copies).unwrap();
        fs::create_dir(app_data.join("notes")).unwrap();
        fs::write(app_data.join("secret"), "hunter2").unwrap();
        // Another's file given a second name here is not told of.
        fs::hard_link(app_data.join("secret"), copies.join(".ran")).unwrap();
        assert_eq!(run(&dir, "notes", "1.0", SystemTime::now()), None);
        fs::remove_file(copies.join(".ran")).unwrap();
        std::os::unix::fs::symlink("../../secret", copies.join(".ran")).unwrap();
        assert_eq!(run(&dir, "notes", "1.1", SystemTime::now()), None);
        assert_eq!(read(&copies.join(".ran")), "1.1\n");
        assert_eq!(read(&app_data.join("secret")), "hunter2");
        fs::remove_dir_all(&app_data).unwrap();
    }

    #[test]
    fn a_copy_is_of_folders_files_and_links_with_their_modes_and_times() {
        let (path, dir) = scratch("copy");
        for folder in ["from/inner", "to"] {
            fs::create_dir_all(path.join(folder)).unwrap();
        }
        fs::write(path.join("from/inner/run"), "text").unwrap();
        let mode = |name: &str, mode| {
            fs::set_permissions(path.join(name), fs::Permissions::from_mode(mode)).unwrap();
        };
        mode("from/inner/run", 0o4750);
        mode("from/inner", 0o500);
        // A link that leads out is a link still, and what it leads to stays.
        std::os::unix::fs::symlink("/", path.join("from/up")).unwrap();
        sysapi::fs::make_fifo(&path.join("from/pipe"), 0o600).unwrap();
        let since = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        File::open(path.join("from/inner/run")).unwrap().set_modified(since).unwrap();
        let how = Copying { owners: true };
        copy_into(&dir.dir_at("from").unwrap(), &dir.dir_at("to").unwrap(), how).unwrap();
        let run = fs::metadata(path.join("to/inner/run")).unwrap();
        // Never the bit that runs a program as its owner.
        assert_eq!(run.mode() & 0o7777, 0o750);
        assert_eq!(run.modified().unwrap(), since);
        assert_eq!(fs::metadata(path.join("to/inner")).unwrap().mode() & 0o777, 0o500);
        assert_eq!(fs::read_link(path.join("to/up")).unwrap(), Path::new("/"));
        assert!(!path.join("to/pipe").exists());
        for folder in ["from/inner", "to/inner"] {
            mode(folder, 0o700);
        }
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "a name on Dukovo is text")]
    fn a_copy_is_byte_for_byte_whatever_the_names_are() {
        let (path, dir) = scratch("bytes");
        let odd = |bytes| Path::new(OsStr::from_bytes(bytes));
        let (from, to) = (path.join("from"), path.join("to"));
        fs::create_dir_all(from.join(odd(b"in\xffner"))).unwrap();
        fs::create_dir(&to).unwrap();
        fs::write(from.join(odd(b"in\xffner/caf\xe9")), "held").unwrap();
        std::os::unix::fs::symlink(odd(b"in\xffner/caf\xe9"), from.join("link")).unwrap();
        let how = Copying { owners: true };
        copy_into(&dir.dir_at("from").unwrap(), &dir.dir_at("to").unwrap(), how).unwrap();
        assert_eq!(read(&to.join(odd(b"in\xffner/caf\xe9"))), "held");
        assert_eq!(fs::read_link(to.join("link")).unwrap(), odd(b"in\xffner/caf\xe9"));
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn a_copy_has_the_access_lists_and_attributes_of_what_it_is_of() {
        use sysapi::fs::{Link, set_xattr, xattr};
        // The owner reads and writes, the account 1234 reads, and nobody
        // else may anything: the mode alone would say that the group reads.
        let list = [(1u16, 6u16, u32::MAX), (2, 4, 1234), (4, 0, u32::MAX), (16, 4, u32::MAX)];
        let mut text = 2u32.to_le_bytes().to_vec();
        for (kind, may, id) in list.into_iter().chain([(32, 0, u32::MAX)]) {
            text.extend(kind.to_le_bytes().into_iter().chain(may.to_le_bytes()));
            text.extend(id.to_le_bytes());
        }
        let (path, dir) = scratch("attributes");
        fs::create_dir_all(path.join("from")).unwrap();
        fs::create_dir(path.join("to")).unwrap();
        fs::write(path.join("from/db"), "held").unwrap();
        let access = "system.posix_acl_access";
        // The build machine's temporary folder may keep none.
        if set_xattr(&path.join("from/db"), access, &text).is_ok() {
            set_xattr(&path.join("from/db"), "user.origin", b"a web page").unwrap();
            // What the folder of the copies would hand down is not theirs.
            set_xattr(&path.join("to"), "system.posix_acl_default", &text).unwrap();
            for owners in [false, true] {
                let how = Copying { owners };
                copy_into(&dir.dir_at("from").unwrap(), &dir.dir_at("to").unwrap(), how).unwrap();
                let copy = path.join("to/db");
                assert_eq!(xattr(&copy, access, Link::Itself).unwrap(), text);
                assert_eq!(xattr(&copy, "user.origin", Link::Itself).unwrap(), b"a web page");
                assert_eq!(fs::metadata(&copy).unwrap().mode() & 0o777, 0o640);
                assert!(
                    sysapi::fs::xattr_names(&path.join("to"), Link::Itself).unwrap().is_empty()
                );
                fs::remove_file(copy).unwrap();
            }
        }
        let taken = |name: &str, owners| is_copied(OsStr::new(name), Copying { owners });
        assert!(taken("trusted.note", true) && !taken("trusted.note", false));
        assert!(!taken("security.capability", true), "no copy may more than who made it");
        fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn a_services_copies_keep_their_owners() {
        let (folder, dir) = scratch("service");
        let data = folder.join("beacon");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("notes"), "1.0.0\n").unwrap();
        // As root, the host tests can give it to another; as anyone else,
        // the copy of their own is all there is to see.
        let root = sysapi::process::euid() == 0;
        let (uid, gid) = if root { (100, 100) } else { (fs::metadata(&data).unwrap().uid(), 0) };
        if root {
            std::os::unix::fs::chown(&data, Some(uid), Some(gid)).unwrap();
            std::os::unix::fs::chown(data.join("notes"), Some(uid), Some(gid)).unwrap();
        }
        let now = SystemTime::now();
        let copy = copier(&dir, "beacon", Copying { owners: true });
        assert_eq!(carry(&dir, "beacon", "1.0.0", now, &copy), Ok(None));
        let said = carry(&dir, "beacon", "1.1.0", now, &copy).unwrap().unwrap();
        assert!(said.contains("kept a copy of the data 1.0.0 left"), "{said}");
        let copy = folder.join(SNAPSHOTS).join("beacon").join("1.0.0");
        assert_eq!(fs::metadata(&copy).unwrap().uid(), uid);
        assert_eq!(fs::metadata(copy.join("notes")).unwrap().uid(), uid);
        fs::remove_dir_all(&folder).unwrap();
    }
}
