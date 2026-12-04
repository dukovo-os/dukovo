// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files put in the FAT of an EFI system partition by the kernel's own
//! FAT crate, as Radix writes them (ADR 0306), for rgrub-setup(8), which
//! puts UEFI's GRUB on a partition the system leaves unmounted.

use radix_fat::FatFs;
use radix_vfs::{Access, Error, FileSystem as _, Kind, NodeRef, Slice, SliceMut};

use crate::blockfile::BlockFile;
use crate::device::Device;

/// The time now, in nanoseconds since 1970, for the files' times.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// What an error of the FAT crate says.
fn describe(err: Error) -> String {
    match err {
        Error::UnknownFilesystem => String::from("it holds no FAT"),
        Error::NoSpace => String::from("its filesystem is full"),
        Error::Io => String::from("it could not be read or written"),
        Error::Corrupt => String::from("its filesystem is damaged; fsck-fat mends it"),
        Error::NotDirectory => String::from("a name on the way is a file's, not a directory's"),
        Error::IsDirectory => String::from("a directory has the file's name"),
        other => format!("{other:?}"),
    }
}

/// The entry `name` of `dir`, made as a directory or a file of `kind`
/// when it has none.
fn entry(dir: &NodeRef, name: &str, kind: Kind) -> Result<NodeRef, Error> {
    match dir.lookup(name) {
        Err(Error::NotFound) => dir.create(name, kind, Access::default_for(kind)),
        found => found,
    }
}

/// Writes `data` as the file `path` (names split by `/`) of the FAT on
/// `device`, making the directories on its way, in place of the file
/// there.
///
/// # Errors
///
/// If `device` holds no FAT, or one too full or damaged to write.
pub fn put_file(device: Device, path: &str, data: &[u8]) -> Result<(), String> {
    // The crate's clock, unless its caller gave it one.
    radix_vfs::set_clock(now);
    let fs = FatFs::mount(BlockFile::new(device, false).into_ref(), false).map_err(describe)?;
    let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
    let (file, dirs) = names.split_last().ok_or("no file is named")?;
    let mut dir = fs.root();
    for name in dirs {
        dir = entry(&dir, name, Kind::Directory).map_err(describe)?;
    }
    let node = entry(&dir, file, Kind::File).map_err(describe)?;
    node.set_size(0).map_err(describe)?;
    let written = node.write(0, &Slice(data)).map_err(describe)?;
    if written != data.len() {
        return Err(format!("{written} of {} bytes were written", data.len()));
    }
    fs.sync().map_err(describe)
}

/// Whether the FAT on `device` holds the file `path` (names split by
/// `/`, in any case, as FAT finds them), as the installer looks for
/// Windows Boot Manager on an EFI system partition. Nothing is written.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to read.
pub fn has_file(device: Device, path: &str) -> Result<bool, String> {
    let fs = FatFs::mount(BlockFile::new(device, true).into_ref(), true).map_err(describe)?;
    let mut node = fs.root();
    for name in path.split('/').filter(|name| !name.is_empty()) {
        node = match node.lookup(name) {
            Ok(found) => found,
            Err(Error::NotFound | Error::NotDirectory) => return Ok(false),
            Err(err) => return Err(describe(err)),
        };
    }
    Ok(node.kind() == Kind::File)
}

/// The node at `path` (names split by `/`) beneath `node`, if there is one.
fn find(mut node: NodeRef, path: &str) -> Result<Option<NodeRef>, String> {
    for name in path.split('/').filter(|name| !name.is_empty()) {
        node = match node.lookup(name) {
            Ok(found) => found,
            Err(Error::NotFound | Error::NotDirectory) => return Ok(None),
            Err(err) => return Err(describe(err)),
        };
    }
    Ok(Some(node))
}

/// The names of the files directly in the directory `path` of the FAT on
/// `device`, in the order the directory has them; none when the directory
/// is not there. Nothing is written.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to read.
pub fn list_files(device: Device, path: &str) -> Result<Vec<String>, String> {
    let fs = FatFs::mount(BlockFile::new(device, true).into_ref(), true).map_err(describe)?;
    let Some(dir) = find(fs.root(), path)?.filter(|node| node.kind() == Kind::Directory) else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    dir.list(0, &mut |_, entry, kind| {
        if kind == Kind::File {
            names.push(entry.to_string());
        }
        true
    })
    .map_err(describe)?;
    Ok(names)
}

/// The first `most` bytes of the file `path` of the FAT on `device`, or
/// `None` if it has none. Nothing is written.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to read.
pub fn read_file(device: Device, path: &str, most: usize) -> Result<Option<Vec<u8>>, String> {
    let fs = FatFs::mount(BlockFile::new(device, true).into_ref(), true).map_err(describe)?;
    let Some(node) = find(fs.root(), path)?.filter(|node| node.kind() == Kind::File) else {
        return Ok(None);
    };
    let size = usize::try_from(node.stat().size).unwrap_or(usize::MAX).min(most);
    let mut bytes = vec![0u8; size];
    let read = node.read(0, &mut SliceMut(&mut bytes)).map_err(describe)?;
    bytes.truncate(read);
    Ok(Some(bytes))
}

/// Writes `data` over the file `path` of the FAT on `device` where it
/// is, when it is there and as long: its clusters stay where they are,
/// so that only their sectors are written, as GRUB writes its
/// environment blocks, and a power cut leaves the file whole or with
/// some of its sectors new. Otherwise it is made as [`put_file`] makes
/// one.
///
/// # Errors
///
/// If `device` holds no FAT, or one too full or damaged to write.
pub fn overwrite_file(device: Device, path: &str, data: &[u8]) -> Result<(), String> {
    radix_vfs::set_clock(now);
    let again = device.part(0, device.sectors()).map_err(|err| err.to_string())?;
    let fs = FatFs::mount(BlockFile::new(again, false).into_ref(), false).map_err(describe)?;
    let found = find(fs.root(), path)?
        .filter(|node| node.kind() == Kind::File && node.stat().size == data.len() as u64);
    let Some(node) = found else {
        drop(fs);
        return put_file(device, path, data);
    };
    let written = node.write(0, &Slice(data)).map_err(describe)?;
    if written != data.len() {
        return Err(format!("{written} of {} bytes were written", data.len()));
    }
    fs.sync().map_err(describe)
}

/// The directory that holds `path`'s last name, and that name; `None` if a
/// directory on the way is not there.
fn parent_of(fs: &FatFs, path: &str) -> Result<Option<(NodeRef, String)>, String> {
    let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
    let (last, dirs) = names.split_last().ok_or("no file is named")?;
    let mut dir = fs.root();
    for name in dirs {
        dir = match dir.lookup(name) {
            Ok(found) => found,
            Err(Error::NotFound | Error::NotDirectory) => return Ok(None),
            Err(err) => return Err(describe(err)),
        };
    }
    Ok(Some((dir, (*last).to_string())))
}

/// Removes the entry `name` of `dir`, and what a directory of that name
/// holds first, as a FAT directory must be empty to go.
fn remove_all(dir: &NodeRef, name: &str) -> Result<(), Error> {
    let node = match dir.lookup(name) {
        Err(Error::NotFound) => return Ok(()),
        found => found?,
    };
    if node.kind() == Kind::Directory {
        let mut names = Vec::new();
        node.list(0, &mut |_, entry, _| {
            names.push(entry.to_string());
            true
        })?;
        for entry in names {
            remove_all(&node, &entry)?;
        }
    }
    dir.remove(name)
}

/// Removes the file `path` of the FAT on `device`. A file that is not
/// there stays not there, which is no error.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to write.
pub fn remove_file(device: Device, path: &str) -> Result<(), String> {
    radix_vfs::set_clock(now);
    let fs = FatFs::mount(BlockFile::new(device, false).into_ref(), false).map_err(describe)?;
    let Some((dir, name)) = parent_of(&fs, path)? else { return Ok(()) };
    match dir.lookup(&name) {
        Ok(node) if node.kind() == Kind::Directory => {
            return Err(format!("{path} is a directory, not a file"));
        }
        Ok(_) => dir.remove(&name).map_err(describe)?,
        Err(Error::NotFound) => return Ok(()),
        Err(err) => return Err(describe(err)),
    }
    fs.sync().map_err(describe)
}

/// Removes the directory `path` of the FAT on `device` with everything in
/// it; a file of that name goes too. Nothing there is no error.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to write.
pub fn remove_tree(device: Device, path: &str) -> Result<(), String> {
    radix_vfs::set_clock(now);
    let fs = FatFs::mount(BlockFile::new(device, false).into_ref(), false).map_err(describe)?;
    let Some((dir, name)) = parent_of(&fs, path)? else { return Ok(()) };
    remove_all(&dir, &name).map_err(describe)?;
    fs.sync().map_err(describe)
}

/// Renames the file `path` of the FAT on `device` to `name`, in the same
/// folder, in place of a file of that name there.
///
/// # Errors
///
/// If `device` holds no FAT, one too damaged to write, or no such file.
pub fn rename(device: Device, path: &str, name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('/') {
        return Err(format!("{name} is not a name in the folder of {path}"));
    }
    radix_vfs::set_clock(now);
    let fs = FatFs::mount(BlockFile::new(device, false).into_ref(), false).map_err(describe)?;
    let (dir, from) = parent_of(&fs, path)?.ok_or_else(|| format!("{path} is not there"))?;
    dir.rename(&from, &*dir, name).map_err(describe)?;
    fs.sync().map_err(describe)
}

/// How many bytes the files and folders under `path` of the FAT on
/// `device` take, in their clusters: what removing `path` frees. 0 when
/// nothing is there.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to read.
pub fn tree_bytes(device: Device, path: &str) -> Result<u64, String> {
    let fs = FatFs::mount(BlockFile::new(device, true).into_ref(), true).map_err(describe)?;
    let Some((dir, name)) = parent_of(&fs, path)? else { return Ok(0) };
    taken(&dir, &name).map_err(describe)
}

/// The bytes the clusters of the entry `name` of `dir` take, with all a
/// directory of that name holds.
fn taken(dir: &NodeRef, name: &str) -> Result<u64, Error> {
    let node = match dir.lookup(name) {
        Err(Error::NotFound) => return Ok(0),
        found => found?,
    };
    let own = node.stat().allocated;
    if node.kind() != Kind::Directory {
        return Ok(own);
    }
    let mut names = Vec::new();
    node.list(0, &mut |_, entry, _| {
        names.push(entry.to_string());
        true
    })?;
    names.iter().try_fold(own, |sum, entry| Ok(sum + taken(&node, entry)?))
}

/// How many bytes the FAT on `device` has free, in whole clusters.
///
/// # Errors
///
/// If `device` holds no FAT, or one too damaged to read.
pub fn free_bytes(device: Device) -> Result<u64, String> {
    let fs = FatFs::mount(BlockFile::new(device, true).into_ref(), true).map_err(describe)?;
    let info = fs.info();
    Ok(info.free.saturating_mul(u64::from(info.block_size)))
}

#[cfg(all(test, feature = "fat"))]
mod tests {
    use std::fs::OpenOptions;
    use std::path::PathBuf;

    use super::*;
    use crate::{Rng, fat};

    /// A FAT32 image of 40 MiB in a scratch file, gone when dropped.
    struct Image(PathBuf);

    impl Image {
        fn new(name: &str) -> Image {
            let path =
                std::env::temp_dir().join(format!("disk-esp-{}-{name}.img", std::process::id()));
            std::fs::File::create(&path).unwrap().set_len(40 << 20).unwrap();
            let image = Image(path);
            let options = fat::Options { bits: Some(32), ..fat::Options::default() };
            fat::format(&image.device(), &options, &mut Rng::seeded(9)).unwrap();
            image
        }

        fn device(&self) -> Device {
            let file = OpenOptions::new().read(true).write(true).open(&self.0).unwrap();
            let len = file.metadata().unwrap().len();
            Device::whole(file, len, 512)
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_folder_goes_with_everything_in_it() {
        let image = Image::new("tree");
        for path in ["EFI/Dukovo/a/radix", "EFI/Dukovo/a/sub/deep", "EFI/Dukovo/b/radix"] {
            put_file(image.device(), path, b"bytes").unwrap();
        }
        remove_tree(image.device(), "EFI/Dukovo/a").unwrap();
        assert_eq!(has_file(image.device(), "EFI/Dukovo/a/radix"), Ok(false));
        assert_eq!(has_file(image.device(), "EFI/Dukovo/a/sub/deep"), Ok(false));
        assert_eq!(has_file(image.device(), "EFI/Dukovo/b/radix"), Ok(true));
        // Nothing there, or nothing on the way, is nothing to remove.
        remove_tree(image.device(), "EFI/Dukovo/a").unwrap();
        remove_tree(image.device(), "none/at/all").unwrap();
    }

    #[test]
    fn the_files_of_a_folder_are_listed_without_its_folders() {
        let image = Image::new("list");
        for path in ["EFI/Dukovo/boot.efi", "EFI/Dukovo/speech-x.dat", "EFI/Dukovo/a/radix"] {
            put_file(image.device(), path, b"bytes").unwrap();
        }
        let mut names = list_files(image.device(), "EFI/Dukovo").unwrap();
        names.sort();
        assert_eq!(names, ["boot.efi", "speech-x.dat"]);
        assert_eq!(list_files(image.device(), "EFI/none"), Ok(Vec::new()));
        assert_eq!(list_files(image.device(), "EFI/Dukovo/boot.efi"), Ok(Vec::new()));
    }

    #[test]
    fn a_file_goes_and_a_folder_is_not_one() {
        let image = Image::new("file");
        put_file(image.device(), "EFI/BOOT/BOOTX64.EFI", b"loader").unwrap();
        assert!(remove_file(image.device(), "EFI/BOOT").unwrap_err().contains("directory"));
        remove_file(image.device(), "EFI/BOOT/BOOTX64.EFI").unwrap();
        assert_eq!(has_file(image.device(), "EFI/BOOT/BOOTX64.EFI"), Ok(false));
        remove_file(image.device(), "EFI/BOOT/BOOTX64.EFI").unwrap();
    }

    #[test]
    fn a_file_is_renamed_in_its_folder_over_one_of_that_name() {
        let image = Image::new("rename");
        put_file(image.device(), "EFI/Dukovo/boot.new", b"new").unwrap();
        put_file(image.device(), "EFI/Dukovo/boot.efi", b"old").unwrap();
        rename(image.device(), "EFI/Dukovo/boot.new", "boot.efi").unwrap();
        assert_eq!(read_file(image.device(), "EFI/Dukovo/boot.efi", 16), Ok(Some(b"new".to_vec())));
        assert_eq!(has_file(image.device(), "EFI/Dukovo/boot.new"), Ok(false));
        assert!(rename(image.device(), "EFI/Dukovo/none", "x").is_err());
        assert!(rename(image.device(), "EFI/Dukovo/boot.efi", "a/b").is_err());
    }

    #[test]
    fn the_free_room_falls_by_what_a_file_takes_and_comes_back() {
        let image = Image::new("free");
        let before = free_bytes(image.device()).unwrap();
        put_file(image.device(), "EFI/x/big", &vec![7u8; 3 << 20]).unwrap();
        let after = free_bytes(image.device()).unwrap();
        assert!(before - after >= 3 << 20 && before - after < 4 << 20, "{before} {after}");
        // What a folder takes is what removing it gives back.
        let taken = tree_bytes(image.device(), "EFI").unwrap();
        assert!(taken >= 3 << 20, "{taken}");
        remove_tree(image.device(), "EFI").unwrap();
        assert_eq!(free_bytes(image.device()).unwrap(), before);
        assert_eq!(before - after, taken);
        assert_eq!(tree_bytes(image.device(), "EFI").unwrap(), 0);
    }
}
