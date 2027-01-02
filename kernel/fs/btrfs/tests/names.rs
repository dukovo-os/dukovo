// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lookups that take no lock while another CPU changes the directory (ADR
//! 0659). They read names that the change frees, which waits for them as in
//! the kernel: these tests have a program of their own for the hooks that
//! make it so, which are one for the whole program.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use radix_block::DeviceRef;
use radix_block::ram::RamDisk;
use radix_btrfs::BtrfsFs;
use radix_vfs::mem::{self, KArc};
use radix_vfs::{Access, AccessChange, Error, FileSystem, Kind, NodeRef, Setting, Slice};

/// The size of the filesystems here.
const SIZE: u64 = 256 << 20;
const DIR: Access = Access::default_for(Kind::Directory);
const FILE: Access = Access::default_for(Kind::File);

/// The `mkfs.btrfs` to make them with: of the directory that
/// `RADIX_BTRFS_PROGS` names, or the system's.
fn mkfs() -> PathBuf {
    let own = std::env::var_os("RADIX_BTRFS_PROGS").map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs = own.into_iter().chain(["/usr/sbin".into()]).chain(std::env::split_paths(&path));
    let found = dirs.find_map(|dir| Some(dir.join("mkfs.btrfs")).filter(|tool| tool.exists()));
    found.expect("mkfs.btrfs, from btrfs-progs")
}

/// An empty filesystem named for `test`, mounted to write, and its disk.
fn mounted(test: &str) -> (KArc<BtrfsFs>, KArc<RamDisk>) {
    radix_sync::testing::install();
    let path = std::env::temp_dir().join(format!("btrfs-{test}-{}", std::process::id()));
    std::fs::File::create(&path).unwrap().set_len(SIZE).unwrap();
    let made = Command::new(mkfs()).args(["-q", "-f"]).arg(&path).output().unwrap();
    assert!(made.status.success(), "mkfs.btrfs: {}", String::from_utf8_lossy(&made.stderr));
    let disk = mem::arc(RamDisk::with_blocks(SIZE / 512, false, 512)).unwrap();
    disk.load(0, &std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    let device: DeviceRef = disk.clone();
    (BtrfsFs::mount_writable(device).unwrap(), disk)
}

/// The inode number of what `name` in `dir` names, or why there is none.
fn id(dir: &NodeRef, name: &str) -> Result<u64, Error> {
    dir.lookup(name).map(|node| node.stat().id)
}

#[test]
fn lookups_while_another_cpu_changes_the_directory_find_what_is_there() {
    let (fs, _) = mounted("stays");
    let root = fs.root();
    let dir = root.create("d", Kind::Directory, DIR).unwrap();
    let stays = dir.create("stays", Kind::File, FILE).unwrap().stat().id;
    let comes = dir.create("comes", Kind::File, FILE).unwrap().stat().id;
    std::thread::scope(|scope| {
        let changer = scope.spawn(|| {
            for n in 0..300 {
                dir.create(&format!("new-{n}"), Kind::File, FILE).unwrap();
                dir.rename("comes", &*dir, "goes").unwrap();
                dir.rename("goes", &*dir, "comes").unwrap();
                dir.remove(&format!("new-{n}")).unwrap();
            }
        });
        while !changer.is_finished() {
            assert_eq!(id(&dir, "stays"), Ok(stays));
            // Either name, never anything else.
            match id(&dir, "comes") {
                Ok(found) => assert_eq!(found, comes),
                Err(why) => assert_eq!(why, Error::NotFound),
            }
        }
        changer.join().unwrap();
    });
    assert_eq!(id(&dir, "comes"), Ok(comes));
    assert_eq!(id(&dir, "goes"), Err(Error::NotFound));
}

/// A kept name leads to its node with no lock, also while the file loses
/// its last name and, as no one has it open, its items with it. Whoever
/// found it in time holds a file that is open without a name: what they do
/// to it, and letting go of it, leaves no change half made.
#[test]
fn a_file_found_by_its_kept_name_as_it_goes_leaves_the_filesystem_whole() {
    let (fs, disk) = mounted("goes");
    let dir = fs.root().create("d", Kind::Directory, DIR).unwrap();
    let change = |n: u32| {
        let file = dir.create("f", Kind::File, FILE)?;
        // Kept for the next sync, or only among the nodes looked up last.
        if n.is_multiple_of(2) {
            file.write(0, &Slice(b"made"))?;
        }
        drop(file);
        dir.lookup("f")?;
        if n.is_multiple_of(3) {
            dir.create("over", Kind::File, FILE)?;
            dir.rename("over", &*dir, "f")?;
        }
        dir.remove("f")?;
        if n.is_multiple_of(500) { fs.sync() } else { Ok(()) }
    };
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for finder in 0..3 {
            let (dir, done) = (&dir, &done);
            scope.spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    let Ok(file) = dir.lookup("f") else { continue };
                    let _ = match finder {
                        0 => file.set_times(None, Some(1)),
                        1 => file.set_access(&AccessChange {
                            mode: Some(0o600),
                            ..AccessChange::default()
                        }),
                        _ => file.set_attribute(b"user.seen", b"yes", Setting::Either),
                    };
                    let _ = file.write(0, &Slice(b"seen"));
                }
            });
        }
        let changed = (0..20_000).try_for_each(change).and_then(|()| fs.sync());
        done.store(true, Ordering::Relaxed);
        assert_eq!(changed, Ok(()));
    });
    // Those let go of last are freed, and nothing is left of any.
    fs.sync().unwrap();
    drop((dir, fs));
    let device: DeviceRef = disk;
    let fs = BtrfsFs::mount_writable(device).unwrap();
    assert_eq!(id(&fs.root().lookup("d").unwrap(), "f"), Err(Error::NotFound));
}
