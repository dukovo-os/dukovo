// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Unpacks one layer's tar archive into a snapshot of the layer below it,
//! as containers/storage does when it may not chown, chmod or mknod
//! (`ForceMask`): every file is made with the owner of whoever runs hull
//! and a mode of 0700 for a directory, 0600 for a file, 0700 for a file
//! that had any execute bit; the owner, group, true mode and true type go
//! in `user.containers.override_stat` on regular files and directories.
//! Devices and pipes become empty regular files that the record says
//! are not. Each file and link gets the modification time of its entry
//! as it is made; a folder gets its time when the archive ends, because
//! making what is in it changes the folder's own.
//!
//! Every path goes through [`Unpacker::resolve`], which follows symbolic
//! links as if the snapshot were the system's root, as containers/storage
//! does by unpacking in a chroot and the Go package `securejoin` does: a
//! link to `/etc` is the snapshot's `etc`, and a `..` at its root stays
//! there, so a layer cannot reach the host's files. A folder's time, set
//! last, is set only on a folder reached through folders, so a folder
//! that a later entry replaced with a link gives its time to nothing.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use super::Error;
use super::record::{Kind, OVERRIDE_STAT, Record};
use super::store::Store;
use super::tar::{
    Archive, Header, TYPE_BLOCK, TYPE_CHAR, TYPE_DIR, TYPE_LINK, TYPE_PIPE, TYPE_SYMLINK,
};

/// The most symbolic links one path may go through, as `securejoin` has it.
const MAX_LINKS: u32 = 255;

const WHITEOUT: &[u8] = b".wh.";
const OPAQUE: &[u8] = b".wh..wh..opq";
/// The names that start like a whiteout but mean nothing to hull.
const WHITEOUT_META: &[u8] = b".wh..wh.";

/// The attribute SELinux sets, which containers/storage never copies.
const SELINUX: &str = "security.selinux";
/// The start of the names of a POSIX access list. A list would change the
/// real mode that hull forces, and its ids are the container's, which the
/// machine would read as its own.
const ACCESS_LIST: &str = "system.posix_acl_";

/// What a whiteout entry asks for.
enum Whiteout {
    /// `.wh..wh..opq`: nothing the layers below put in this folder stays.
    Opaque,
    /// `.wh.NAME`: `NAME` does not stay.
    Remove(OsString),
    /// Other `.wh..wh.` names, which Docker's tools use for their own.
    Ignored,
}

/// Unpacks the entries of `archive` into the folder `root`, a writable
/// snapshot of the layer below, or an empty subvolume for the first layer.
/// `first_layer` makes a record for the root folder when the archive has
/// no entry for it: [`ROOT_RECORD`].
///
/// Gives the sum of the entries' sizes, which is what containers/storage's
/// `ApplyDiff` reports as the size of a layer.
///
/// # Errors
///
/// Fails on an archive that is damaged, an entry that would leave `root`
/// and any file operation that fails.
pub(crate) fn apply<R: Read>(
    store: &dyn Store,
    root: &Path,
    archive: &mut Archive<R>,
    first_layer: bool,
) -> Result<u64, Error> {
    let mut size = 0u64;
    let mut unpacker = Unpacker {
        store,
        root,
        seen: HashSet::new(),
        root_record: None,
        folder_times: BTreeMap::new(),
    };
    while let Some(header) =
        archive.next_header().map_err(|why| Error::io("the layer's tar archive", why))?
    {
        size = size.saturating_add(header.size);
        unpacker.entry(&header, archive)?;
    }
    unpacker.set_folder_times()?;
    let record = unpacker.root_record.or(first_layer.then_some(ROOT_RECORD));
    if let Some(record) = record {
        unpacker.set_record(root, &record)?;
    }
    Ok(size)
}

/// The record of a folder that the archive has no entry for: the root
/// folder of an image's first layer, and a folder that another entry's
/// path goes through, as containers/storage gives them.
pub(crate) const ROOT_RECORD: Record = Record { uid: 0, gid: 0, mode: 0o755, kind: Kind::Dir };

struct Unpacker<'a> {
    store: &'a dyn Store,
    root: &'a Path,
    /// What this layer has made, which an opaque folder keeps.
    seen: HashSet<PathBuf>,
    root_record: Option<Record>,
    /// The time each folder of the archive is to have, by path. What is
    /// taken away goes from it with what was below it ([`Self::forget`]).
    folder_times: BTreeMap<PathBuf, Duration>,
}

/// The names of `name`, without `.` and empty ones, and with `..` taken
/// out with the name before it, as Go's `filepath.Clean` does.
///
/// # Errors
///
/// Fails when a `..` has nothing before it: the path leaves the layer.
fn clean(name: &OsStr) -> Result<Vec<OsString>, Error> {
    let mut parts: Vec<OsString> = Vec::new();
    for part in name.as_bytes().split(|&byte| byte == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                if parts.pop().is_none() {
                    return Err(Error::Bad(format!(
                        "{} is outside the layer's folder",
                        name.to_string_lossy()
                    )));
                }
            }
            _ => parts.push(OsString::from_vec(part.to_vec())),
        }
    }
    Ok(parts)
}

fn whiteout_of(base: &OsStr) -> Result<Option<Whiteout>, Error> {
    let bytes = base.as_bytes();
    if !bytes.starts_with(WHITEOUT) {
        return Ok(None);
    }
    if bytes == OPAQUE {
        return Ok(Some(Whiteout::Opaque));
    }
    if bytes.starts_with(WHITEOUT_META) {
        return Ok(Some(Whiteout::Ignored));
    }
    let name = &bytes[WHITEOUT.len()..];
    if name.is_empty() || name == b"." || name == b".." {
        return Err(Error::Bad(format!("{} is not a whiteout of a name", base.to_string_lossy())));
    }
    Ok(Some(Whiteout::Remove(OsString::from_vec(name.to_vec()))))
}

/// The mode a file really has: 0700 if it had an execute bit, else 0600.
fn real_file_mode(header: &Header) -> u32 {
    if header.mode & 0o111 == 0 { 0o600 } else { 0o700 }
}

fn record_kind(header: &Header) -> Kind {
    match header.kind {
        TYPE_DIR => Kind::Dir,
        TYPE_CHAR => Kind::Char { major: header.major, minor: header.minor },
        TYPE_BLOCK => Kind::Block { major: header.major, minor: header.minor },
        TYPE_PIPE => Kind::Pipe,
        _ => Kind::File,
    }
}

fn remove_all(path: &Path) -> Result<(), Error> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(why) => return Err(Error::io(path.display(), why)),
    };
    let removed = if meta.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    removed.map_err(|why| Error::io(path.display(), why))
}

impl Unpacker<'_> {
    fn entry<R: Read>(&mut self, header: &Header, archive: &mut Archive<R>) -> Result<(), Error> {
        let parts = clean(&header.name)?;
        let Some((base, parents)) = parts.split_last() else {
            return self.root_entry(header);
        };
        let parent = self.resolve(parents)?;
        self.make_folders(&parent)?;
        if let Some(whiteout) = whiteout_of(base)? {
            return self.whiteout(&parent, whiteout);
        }
        let path = parent.join(base);
        self.make_room(&path, header)?;
        self.create(&path, header, archive)?;
        self.set_attributes(&path, header)?;
        self.set_time(&path, header)?;
        // A layer that makes `d/e/f` without an entry for `d/e` keeps it
        // when `d` is opaque.
        for made in path.ancestors().take_while(|made| *made != self.root) {
            self.seen.insert(made.to_path_buf());
        }
        Ok(())
    }

    /// Makes `folder` and the folders above it that an entry's path goes
    /// through and no entry has made. Each gets the record of a folder of
    /// root's that all may search, as containers/storage gives it: without
    /// one it shows the real owner and mode, which shut out every user of
    /// the container but root.
    fn make_folders(&self, folder: &Path) -> Result<(), Error> {
        let missing: Vec<&Path> = folder
            .ancestors()
            .take_while(|at| *at != self.root && fs::symlink_metadata(at).is_err())
            .collect();
        for made in missing.into_iter().rev() {
            DirBuilder::new()
                .mode(0o700)
                .create(made)
                .map_err(|why| Error::io(made.display(), why))?;
            self.set_record(made, &ROOT_RECORD)?;
        }
        Ok(())
    }

    /// The entry for the folder itself. Its owner and mode are the
    /// folder's; it is never replaced.
    fn root_entry(&mut self, header: &Header) -> Result<(), Error> {
        if header.kind != TYPE_DIR {
            return Err(Error::Bad("the layer's first entry for its root is not a folder".into()));
        }
        self.root_record =
            Some(Record { uid: header.uid, gid: header.gid, mode: header.mode, kind: Kind::Dir });
        self.folder_times.insert(self.root.to_path_buf(), header.modified);
        self.set_extended(self.root, header)
    }

    /// Gives the file or link at `path` the time of its entry, or keeps a
    /// folder's for the archive's end. A hard link is another name of a
    /// file whose own entry gave its time.
    fn set_time(&mut self, path: &Path, header: &Header) -> Result<(), Error> {
        match header.kind {
            TYPE_LINK => Ok(()),
            TYPE_DIR => {
                self.folder_times.insert(path.to_path_buf(), header.modified);
                Ok(())
            }
            _ => self
                .store
                .set_modified(path, header.modified)
                .map_err(|why| Error::io(format!("{}, its time", path.display()), why)),
        }
    }

    /// Sets the folders' times, each folder after what is in it: a path
    /// sorts before the paths below it, so the last come first. A path
    /// that no longer leads through folders alone to a folder is passed
    /// over: setting its time would follow a link a later entry made.
    fn set_folder_times(&self) -> Result<(), Error> {
        for (path, modified) in self.folder_times.iter().rev() {
            if !self.is_folder_within(path) {
                continue;
            }
            match self.store.set_modified(path, *modified) {
                // A whiteout later in the archive may have removed it.
                Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
                Err(why) => return Err(Error::io(format!("{}, its time", path.display()), why)),
                Ok(()) => {}
            }
        }
        Ok(())
    }

    /// Whether `path` is the layer's folder or a folder in it reached
    /// through folders alone, none of them a symbolic link.
    fn is_folder_within(&self, path: &Path) -> bool {
        let Ok(rest) = path.strip_prefix(self.root) else { return false };
        let mut at = self.root.to_path_buf();
        for part in rest.components() {
            let Component::Normal(name) = part else { return false };
            at.push(name);
            if !fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_dir()) {
                return false;
            }
        }
        true
    }

    /// Takes away what is at `path` and the times kept for the folders
    /// at it and below it.
    fn take_away(&mut self, path: &Path) -> Result<(), Error> {
        let below: Vec<PathBuf> = self
            .folder_times
            .range(path.to_path_buf()..)
            .map(|(kept, _)| kept)
            .take_while(|kept| kept.starts_with(path))
            .cloned()
            .collect();
        for kept in below {
            self.folder_times.remove(&kept);
        }
        remove_all(path)
    }

    fn whiteout(&mut self, parent: &Path, whiteout: Whiteout) -> Result<(), Error> {
        match whiteout {
            Whiteout::Ignored => Ok(()),
            Whiteout::Remove(name) => self.take_away(&parent.join(name)),
            Whiteout::Opaque => self.make_opaque(parent),
        }
    }

    /// Takes away what the layers below left in `folder`, at any depth,
    /// and keeps what this layer has made there so far: a folder this
    /// layer made too is kept, and what the layers below left in it goes.
    /// Entries that come after the marker are made after it, so the
    /// result is the same whichever comes first, as containers/storage
    /// has it. Symbolic links are taken away or kept, never followed.
    fn make_opaque(&mut self, folder: &Path) -> Result<(), Error> {
        let mut todo = vec![folder.to_path_buf()];
        while let Some(folder) = todo.pop() {
            let entries = fs::read_dir(&folder).map_err(|why| Error::io(folder.display(), why))?;
            for entry in entries {
                let entry = entry.map_err(|why| Error::io(folder.display(), why))?;
                let path = entry.path();
                if !self.seen.contains(&path) {
                    self.take_away(&path)?;
                } else if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    todo.push(path);
                }
            }
        }
        Ok(())
    }

    /// Takes away what is at `path` unless it and the entry are both
    /// folders, which merge.
    fn make_room(&mut self, path: &Path, header: &Header) -> Result<(), Error> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() && header.kind == TYPE_DIR => Ok(()),
            Ok(_) => self.take_away(path),
            Err(_) => Ok(()),
        }
    }

    fn create<R: Read>(
        &self,
        path: &Path,
        header: &Header,
        archive: &mut Archive<R>,
    ) -> Result<(), Error> {
        let failed = |why| Error::io(path.display(), why);
        match header.kind {
            TYPE_DIR => {
                DirBuilder::new()
                    .mode(0o700)
                    .create(path)
                    .or_else(|why| if path.is_dir() { Ok(()) } else { Err(why) })
                    .map_err(failed)?;
                // The mode asked for is cut by the umask, and a folder
                // that was already there may have had another.
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(failed)
            }
            TYPE_LINK => {
                let target = self.link_target(&header.link)?;
                fs::hard_link(&target, path).map_err(failed)
            }
            TYPE_SYMLINK => symlink(&header.link, path).map_err(failed),
            _ => {
                let mode = real_file_mode(header);
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(mode)
                    .open(path)
                    .map_err(failed)?;
                archive.copy_body(&mut file).map_err(failed)?;
                file.set_permissions(fs::Permissions::from_mode(mode)).map_err(failed)
            }
        }
    }

    /// Where the hard link to `name` points, which must be a name the
    /// layer's folder holds.
    fn link_target(&self, name: &OsStr) -> Result<PathBuf, Error> {
        let parts = clean(name)?;
        let Some((base, parents)) = parts.split_last() else {
            return Err(Error::Bad("a hard link to the layer's root folder".into()));
        };
        let target = self.resolve(parents)?.join(base);
        match fs::symlink_metadata(&target) {
            Ok(_) => Ok(target),
            Err(_) => Err(Error::Bad(format!(
                "a hard link to {}, which the layer's folder does not hold",
                name.to_string_lossy()
            ))),
        }
    }

    /// Sets the extended attributes the archive gives and, for a regular
    /// file or a folder, the record of what it was.
    fn set_attributes(&self, path: &Path, header: &Header) -> Result<(), Error> {
        self.set_extended(path, header)?;
        if header.kind == TYPE_LINK || header.kind == TYPE_SYMLINK {
            return Ok(());
        }
        let record = Record {
            uid: header.uid,
            gid: header.gid,
            mode: header.mode,
            kind: record_kind(header),
        };
        self.set_record(path, &record)
    }

    /// Sets the attributes of `header` that are kept. The kernel keeps the
    /// `security.` and `trusted.` names from everyone but root (ADR 0214):
    /// a person's layer goes without them, so that a file there has no
    /// capabilities, as rootless containers/storage leaves it.
    fn set_extended(&self, path: &Path, header: &Header) -> Result<(), Error> {
        for (name, value) in &header.xattrs {
            if name == SELINUX || name.starts_with(ACCESS_LIST) {
                continue;
            }
            let privileged = name.starts_with("security.") || name.starts_with("trusted.");
            match self.store.set_attribute(path, name, value) {
                Err(why) if why.raw_os_error() == Some(libc::ENOTSUP) => {}
                Err(why) if privileged && why.raw_os_error() == Some(libc::EPERM) => {}
                Err(why) => return Err(Error::io(format!("{}, {name}", path.display()), why)),
                Ok(()) => {}
            }
        }
        Ok(())
    }

    fn set_record(&self, path: &Path, record: &Record) -> Result<(), Error> {
        self.store
            .set_attribute(path, OVERRIDE_STAT, record.text().as_bytes())
            .map_err(|why| Error::io(format!("{}, {OVERRIDE_STAT}", path.display()), why))
    }

    /// The path in the snapshot of the folder that `parts` name, following
    /// the symbolic links that are there as the system would if the
    /// snapshot were its root: a link that starts at `/` starts at the
    /// snapshot's root (Debian's `var/lock` is a link to `/run/lock`), and
    /// a `..` at the root stays at the root. Names that are not there yet
    /// are taken as they are.
    fn resolve(&self, parts: &[OsString]) -> Result<PathBuf, Error> {
        let mut done: Vec<OsString> = Vec::new();
        let mut todo: VecDeque<OsString> = parts.iter().cloned().collect();
        let mut links = 0;
        while let Some(part) = todo.pop_front() {
            match part.as_bytes() {
                b"" | b"." => continue,
                b".." => {
                    done.pop();
                    continue;
                }
                _ => {}
            }
            let path = self.root.join(done.iter().collect::<PathBuf>()).join(&part);
            let is_link =
                fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink());
            if !is_link {
                done.push(part);
                continue;
            }
            links += 1;
            if links > MAX_LINKS {
                return Err(Error::Bad(format!("{}: too many symbolic links", path.display())));
            }
            let target = fs::read_link(&path).map_err(|why| Error::io(path.display(), why))?;
            if target.is_absolute() {
                done.clear();
            }
            for piece in target.as_os_str().as_bytes().rsplit(|&byte| byte == b'/') {
                todo.push_front(OsString::from_vec(piece.to_vec()));
            }
        }
        Ok(self.root.join(done.iter().collect::<PathBuf>()))
    }
}
