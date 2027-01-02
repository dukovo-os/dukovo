// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The VFS on the host: paths, resolution beneath a directory, mounts,
//! tmpfs, the page cache against a model disk, synthetic files and the
//! boot archive.

mod mapped;
mod windows;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::string::String;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::vec::Vec;

use proptest::prelude::*;

use crate::bootfs::BootFs;
use crate::cache::{Backing, FileCache};
use crate::mount::{Location, MountRef, OpenFlags, Vfs};
use crate::path::{self, Component};
use crate::synthetic::{FixedDir, Full, Generated, Link, Null, Random, SyntheticFs, Zero};
use crate::tmpfs::Tmpfs;
use crate::view::AttachFlags;
use crate::{
    APPEND, Access, AccessChange, Error, FileSystem, FsKind, FsRef, KArc, Kind, NAME_MAX, Node,
    NodeRef, Result, Slice, SliceMut, Wanted, Who, listed_name, mem, want,
};

/// The owner, group and mode of the directories, files and links the
/// tests make: user 0's, with Linux's usual modes.
const DIR: Access = Access::default_for(Kind::Directory);
const FILE: Access = Access::default_for(Kind::File);
const LINK: Access = Access::default_for(Kind::Symlink);
/// The kernel's own calls, past the second gate.
const K: Who = Who::KERNEL;
/// How places are attached to a view: as they are, read-only, locked.
const RW: AttachFlags = AttachFlags { read_only: false, locked: false };
const RO: AttachFlags = AttachFlags { read_only: true, locked: false };
const LOCKED: AttachFlags = AttachFlags { read_only: false, locked: true };

fn tmpfs(max: u64) -> FsRef {
    Tmpfs::new(max, u64::MAX, 0o755).unwrap()
}

fn vfs() -> Vfs {
    Vfs::new(tmpfs(1 << 24), "tmpfs").unwrap()
}

fn create() -> OpenFlags {
    OpenFlags { create: Some(FILE), ..OpenFlags::default() }
}

fn write(vfs: &Vfs, base: &Location, path: &str, data: &[u8]) -> Result<()> {
    let file = vfs.open(&K, base, path, create())?;
    assert_eq!(file.node.write(0, &Slice(data))?, data.len());
    Ok(())
}

fn read_all(node: &NodeRef) -> Vec<u8> {
    let mut out = std::vec![0u8; 1 << 16];
    let n = node.read(0, &mut SliceMut(&mut out[..])).unwrap();
    out.truncate(n);
    out
}

fn names(vfs: &Vfs, at: &Location) -> Vec<(String, Kind)> {
    let mut found = Vec::new();
    vfs.list(&K, at, 0, u64::MAX, &mut |_, name, kind| {
        found.push((String::from(name), kind));
        true
    })
    .unwrap();
    found
}

#[test]
fn a_name_that_is_no_text_is_listed_as_far_as_it_can_be_read() {
    let listed = |raw: &[u8]| listed_name(raw, &mut [0; NAME_MAX]).to_owned();
    for name in ["", "a", "naïve-文件", &"n".repeat(NAME_MAX)] {
        assert_eq!(listed(name.as_bytes()), name);
    }
    assert_eq!(listed(b"br\xfcn"), "br\u{fffd}n");
    assert_eq!(listed(b"\xff\xfe"), "\u{fffd}\u{fffd}");
    // The first two bytes of three.
    assert_eq!(listed("a文".as_bytes().split_last().unwrap().1), "a\u{fffd}");
    // Each broken byte takes three, and what has no room is left away.
    assert_eq!(listed(&[0xff; NAME_MAX]), "\u{fffd}".repeat(NAME_MAX / 3));
    let mut long = [b'n'; NAME_MAX];
    long[0] = 0xff;
    assert_eq!(listed(&long).len(), NAME_MAX);
}

#[test]
fn paths_are_checked() {
    assert_eq!(path::parse(b"a/b"), Ok("a/b"));
    assert_eq!(path::parse(b"/etc"), Err(Error::Outside));
    assert_eq!(path::parse(b"a\0b"), Err(Error::BadName));
    assert_eq!(path::parse(&[0xff]), Err(Error::BadName));
    assert_eq!(path::parse("é/ü".as_bytes()), Ok("é/ü"));
    assert_eq!(path::parse(b"\xc3"), Err(Error::BadName));
    assert_eq!(path::parse(&[b'a'; 4097]), Err(Error::NameTooLong));
    let parts: Vec<_> = path::components("a//./../b/").collect::<Result<_>>().unwrap();
    assert_eq!(
        parts,
        [Component::Name("a"), Component::Current, Component::Parent, Component::Name("b")]
    );
    assert_eq!(path::components("").count(), 0);
    assert_eq!(path::components("//").count(), 0);
    let parts: Vec<_> = path::components("é/x.y/.../").collect::<Result<_>>().unwrap();
    assert_eq!(parts, [Component::Name("é"), Component::Name("x.y"), Component::Name("...")]);
    let long = std::format!("a/{}/b", "x".repeat(256));
    assert_eq!(path::components(&long).nth(1), Some(Err(Error::NameTooLong)));
    assert_eq!(path::split_last("a/b/c"), Ok(("a/b", "c")));
    assert_eq!(path::split_last("c/"), Ok(("", "c")));
    assert_eq!(path::split_last("a/.."), Err(Error::BadName));
    assert_eq!(path::split_last(""), Err(Error::BadName));
    assert_eq!(path::check_name(&"x".repeat(256)), Err(Error::NameTooLong));
    assert!(path::check_name(&"x".repeat(255)).is_ok());
}

#[test]
fn tmpfs_files_and_directories() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "etc", DIR).unwrap();
    assert_eq!(vfs.make_directory(&K, &root, "etc", DIR), Err(Error::Exists));
    write(&vfs, &root, "etc/hostname", b"dukovo\n").unwrap();
    let file = vfs.open(&K, &root, "etc/hostname", OpenFlags::default()).unwrap();
    assert_eq!(read_all(&file.node), b"dukovo\n");
    assert_eq!(file.node.stat().size, 7);
    assert_eq!(file.node.write(APPEND, &Slice(b"more")).unwrap(), 4);
    assert_eq!(read_all(&file.node), b"dukovo\nmore");
    // A hole reads as zeros.
    file.node.write(10_000, &Slice(b"!")).unwrap();
    let mut out = [1u8; 4];
    assert_eq!(file.node.read(5000, &mut SliceMut(&mut out[..])).unwrap(), 4);
    assert_eq!(out, [0; 4]);
    file.node.set_size(3).unwrap();
    assert_eq!(read_all(&file.node), b"duk");
    let excl = OpenFlags { create: Some(FILE), exclusive: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &root, "etc/hostname", excl).err(), Some(Error::Exists));
    let trunc = OpenFlags { truncate: true, ..OpenFlags::default() };
    let file = vfs.open(&K, &root, "etc/hostname", trunc).unwrap();
    assert_eq!(file.node.stat().size, 0);
    assert_eq!(vfs.remove(&K, &root, "etc"), Err(Error::NotEmpty));
    assert_eq!(
        vfs.open(&K, &root, "etc/hostname/x", OpenFlags::default()).err(),
        Some(Error::NotDirectory)
    );
    let dir = OpenFlags { directory: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &root, "etc/hostname", dir).err(), Some(Error::NotDirectory));
    // A directory is neither made again nor cut.
    assert_eq!(vfs.open(&K, &root, "etc", create()).err(), Some(Error::IsDirectory));
    assert_eq!(vfs.open(&K, &root, "etc", trunc).err(), Some(Error::IsDirectory));
    assert!(vfs.open(&K, &root, "etc", dir).is_ok());
    vfs.remove(&K, &root, "etc/hostname").unwrap();
    // The handle still works after the name is gone.
    file.node.write(0, &Slice(b"kept")).unwrap();
    assert_eq!(read_all(&file.node), b"kept");
    vfs.remove(&K, &root, "etc").unwrap();
    assert!(names(&vfs, &root).is_empty());
}

/// While programs share a file's pages, it cannot be opened to write or
/// be cut, and its pages are kept only while no handle may write it
/// (ADR 0658). Removing and renaming it are as before.
#[test]
fn a_file_whose_pages_are_kept_takes_no_writer() {
    let vfs = vfs();
    let root = vfs.root();
    write(&vfs, &root, "prog", b"code").unwrap();
    let writes = OpenFlags { want: want::WRITE, ..OpenFlags::default() };
    let reads = OpenFlags { want: want::READ, ..OpenFlags::default() };
    let cut = OpenFlags { truncate: true, ..OpenFlags::default() };
    let (file, kind, writer) = vfs.open_file(&K, &root, "prog", writes).unwrap();
    assert_eq!(kind, Kind::File);
    let access = file.node.write_access().unwrap();
    assert!(writer.is_some());
    // A handle may write it, so no pages are kept.
    assert!(!access.deny_writes());
    let again = writer.as_ref().unwrap().again();
    drop(writer);
    assert!(!access.deny_writes());
    drop(again);
    // Kept twice over, by two programs.
    assert!(access.deny_writes());
    assert!(access.deny_writes());
    assert!(access.denied());
    assert_eq!(vfs.open_file(&K, &root, "prog", writes).err(), Some(Error::TextBusy));
    assert_eq!(vfs.open(&K, &root, "prog", cut).err(), Some(Error::TextBusy));
    assert_eq!(read_all(&file.node), b"code");
    let (_, _, reader) = vfs.open_file(&K, &root, "prog", reads).unwrap();
    assert!(reader.is_none());
    vfs.rename(&K, &root, "prog", &K, &root, "old").unwrap();
    access.allow_writes();
    assert_eq!(vfs.open_file(&K, &root, "old", writes).err(), Some(Error::TextBusy));
    access.allow_writes();
    assert!(!access.denied());
    let (_, _, writer) = vfs.open_file(&K, &root, "old", cut).unwrap();
    assert!(writer.is_some());
    assert_eq!(read_all(&file.node), b"");
    // A directory has no count.
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    assert!(vfs.open(&K, &root, "dir", reads).unwrap().node.write_access().is_none());
}

#[test]
fn tmpfs_times_are_set() {
    let vfs = vfs();
    let root = vfs.root();
    write(&vfs, &root, "file", b"x").unwrap();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    let file = vfs.resolve(&K, &root, "file").unwrap().node;
    let dir = vfs.resolve(&K, &root, "dir").unwrap().node;
    let made = file.stat();
    assert_eq!(made.accessed, made.created);
    // Reading leaves the read time.
    read_all(&file);
    assert_eq!(file.stat().accessed, made.created);
    file.set_times(Some(1), Some(1 << 62)).unwrap();
    assert_eq!((file.stat().accessed, file.stat().modified), (1, 1 << 62));
    file.set_times(None, Some(7)).unwrap();
    assert_eq!((file.stat().accessed, file.stat().modified), (1, 7));
    dir.set_times(Some(5), Some(6)).unwrap();
    assert_eq!((dir.stat().accessed, dir.stat().modified), (5, 6));
    // Devices keep no times.
    assert_eq!(Null(9).set_times(Some(1), None), Err(Error::NotSupported));
}

/// The users the gate's tests act for: alice, also in group 100, bob, and
/// carol with the bypass right.
const ALICE: Who = Who {
    user: 1000,
    group: 1000,
    groups: &[100],
    bypass: false,
    file_mask: 0,
    absolute_links_leave: false,
    inside: None,
};
const BOB: Who = Who {
    user: 1001,
    group: 1001,
    groups: &[],
    bypass: false,
    file_mask: 0,
    absolute_links_leave: false,
    inside: None,
};
const CAROL: Who = Who {
    user: 1002,
    group: 1002,
    groups: &[],
    bypass: true,
    file_mask: 0,
    absolute_links_leave: false,
    inside: None,
};

fn owned(who: &Who, mode: u16) -> Access {
    Access { owner: who.user, group: who.group, mode }
}

fn opens(want: u16) -> OpenFlags {
    OpenFlags { want, ..OpenFlags::default() }
}

fn makes(access: Access) -> OpenFlags {
    OpenFlags { create: Some(access), want: want::WRITE, ..OpenFlags::default() }
}

/// A directory in which another program makes each file just before an
/// open does, which finds it from then on if `shown`.
struct Raced {
    shown: bool,
    made: AtomicBool,
}

impl Node for Raced {
    fn stat(&self) -> crate::Stat {
        let (id, size, allocated) = (3, 0, 0);
        let (created, modified, accessed, changed) = (0, 0, 0, 0);
        let (kind, links, device) = (Kind::Directory, 1, 0);
        crate::Stat {
            kind,
            size,
            allocated,
            id,
            created,
            modified,
            accessed,
            changed,
            links,
            device,
        }
    }

    fn lookup(&self, _name: &str) -> Result<NodeRef> {
        if self.shown && self.made.load(Ordering::Relaxed) {
            return Ok(mem::arc(Null(4))?);
        }
        Err(Error::NotFound)
    }

    fn create(&self, _name: &str, _kind: Kind, _access: Access) -> Result<NodeRef> {
        self.made.store(true, Ordering::Relaxed);
        Err(Error::Exists)
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

#[test]
fn an_open_that_would_make_a_file_opens_one_made_meanwhile() {
    let open = |shown, exclusive| {
        let root = FixedDir::new(1).unwrap();
        root.add("raced", mem::arc(Raced { shown, made: false.into() }).unwrap()).unwrap();
        let vfs = Vfs::new(SyntheticFs::make(FsKind::Dev, root).unwrap(), "dev").unwrap();
        let flags = OpenFlags { exclusive, ..makes(FILE) };
        vfs.open(&K, &vfs.root(), "raced/file", flags).map(|at| at.node.stat().id)
    };
    assert_eq!(open(true, false), Ok(4));
    assert_eq!(open(true, true), Err(Error::Exists));
    // A directory that refuses the name and never shows it.
    assert_eq!(open(false, false), Err(Error::Exists));
}

#[test]
fn the_second_gate_narrows_what_a_name_may_do() {
    let vfs = vfs();
    let root = vfs.root();
    for (path, access) in [
        ("home", DIR),
        ("home/alice", owned(&ALICE, 0o700)),
        ("home/bob", owned(&BOB, 0o750)),
        ("tmp", Access { mode: 0o1777, ..DIR }),
        ("shared", Access { group: 100, mode: 0o2775, ..DIR }),
    ] {
        vfs.make_directory(&K, &root, path, access).unwrap();
    }
    vfs.open(&BOB, &root, "home/bob/notes", makes(owned(&BOB, 0o640))).unwrap();
    vfs.open(&BOB, &root, "tmp/bobs", makes(owned(&BOB, 0o644))).unwrap();
    // Search: alice cannot look in bob's home at all, but for a group of
    // his; listing needs read.
    let notes = "home/bob/notes";
    assert_eq!(vfs.stat(&ALICE, &root, notes).err(), Some(Error::Denied));
    assert_eq!(vfs.open(&ALICE, &root, notes, opens(want::READ)).err(), Some(Error::Denied));
    let bobs_group = Who { groups: &[1001], ..ALICE };
    assert!(vfs.open(&bobs_group, &root, notes, opens(want::READ)).is_ok());
    let both = want::READ | want::WRITE;
    assert_eq!(vfs.open(&bobs_group, &root, notes, opens(both)).err(), Some(Error::Denied));
    assert!(vfs.open(&BOB, &root, notes, opens(both)).is_ok());
    let home_bob = vfs.resolve(&K, &root, "home/bob").unwrap();
    assert_eq!(
        vfs.list(&ALICE, &home_bob, 0, u64::MAX, &mut |_, _, _| true).err(),
        Some(Error::Denied)
    );
    assert!(vfs.list(&BOB, &home_bob, 0, u64::MAX, &mut |_, _, _| true).is_ok());
    // `.` alone is the directory itself, as fstat(2) sees it, which
    // needs no search; anything in it does.
    assert!(vfs.stat(&ALICE, &home_bob, ".").is_ok());
    assert_eq!(vfs.stat(&ALICE, &home_bob, "./notes").err(), Some(Error::Denied));
    // The bypass passes, but for running a file no one may run.
    assert!(vfs.open(&CAROL, &root, notes, opens(both)).is_ok());
    let file = vfs.resolve(&K, &root, notes).unwrap().node;
    assert!(!CAROL.may(file.access(), Kind::File, want::EXECUTE));
    assert!(K.may(Access { mode: 0o100, ..FILE }, Kind::File, want::EXECUTE));
    // Making needs write on the directory; what is made is the maker's,
    // whatever its mode, and opens for it.
    let mine = owned(&ALICE, 0o444);
    assert_eq!(vfs.open(&ALICE, &root, "home/bob/new", makes(mine)).err(), Some(Error::Denied));
    assert!(vfs.open(&ALICE, &root, "home/alice/new", makes(mine)).is_ok());
    let cut = OpenFlags { truncate: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&ALICE, &root, "home/alice/new", cut).err(), Some(Error::Denied));
    assert_eq!(vfs.make_directory(&ALICE, &root, "home/x", DIR), Err(Error::Denied));
    assert_eq!(vfs.make_link(&ALICE, &root, "home/x", "y", LINK), Err(Error::Denied));
    assert_eq!(vfs.remove(&ALICE, &root, notes), Err(Error::Denied));
    // A sticky directory: alice makes her own, and cannot remove or
    // rename bob's.
    vfs.open(&ALICE, &root, "tmp/alices", makes(owned(&ALICE, 0o600))).unwrap();
    assert_eq!(vfs.remove(&ALICE, &root, "tmp/bobs"), Err(Error::NotPermitted));
    assert_eq!(
        vfs.rename(&ALICE, &root, "tmp/bobs", &ALICE, &root, "tmp/x"),
        Err(Error::NotPermitted)
    );
    assert_eq!(
        vfs.rename(&ALICE, &root, "tmp/alices", &ALICE, &root, "tmp/bobs"),
        Err(Error::NotPermitted)
    );
    // Replacing nothing, that a name is there comes first, as on Linux:
    // alice may look in the directory.
    assert_eq!(
        vfs.rename_new(&ALICE, &root, "tmp/alices", &ALICE, &root, "tmp/bobs"),
        Err(Error::Exists)
    );
    assert_eq!(
        vfs.rename_new(&ALICE, &root, "tmp/bobs", &ALICE, &root, "tmp/x"),
        Err(Error::NotPermitted)
    );
    // A hard link: of her own file, or one she may read and write.
    assert_eq!(
        vfs.link(&ALICE, &root, "tmp/bobs", &ALICE, &root, "tmp/l", true),
        Err(Error::NotPermitted)
    );
    vfs.link(&ALICE, &root, "tmp/alices", &ALICE, &root, "tmp/l", true).unwrap();
    // A directory moved to another needs write on it, for its `..`.
    vfs.make_directory(&ALICE, &root, "tmp/d", owned(&ALICE, 0o555)).unwrap();
    assert_eq!(
        vfs.rename(&ALICE, &root, "tmp/d", &ALICE, &root, "home/alice/d"),
        Err(Error::Denied)
    );
    vfs.rename(&ALICE, &root, "tmp/d", &ALICE, &root, "tmp/e").unwrap();
    vfs.remove(&ALICE, &root, "tmp/e").unwrap();
    vfs.remove(&BOB, &root, "tmp/bobs").unwrap();
    // The group's directory: alice is in it; bob is not.
    assert!(vfs.open(&ALICE, &root, "shared/a", makes(owned(&ALICE, 0o644))).is_ok());
    let shared = vfs.resolve(&K, &root, "shared/a").unwrap().node;
    assert_eq!(shared.access().group, 100);
    assert_eq!(
        vfs.open(&BOB, &root, "shared/b", makes(owned(&BOB, 0o644))).err(),
        Some(Error::Denied)
    );
}

#[test]
fn a_directory_one_may_not_search_hides_its_names_from_every_call() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "home", DIR).unwrap();
    vfs.make_directory(&K, &root, "home/alice", owned(&ALICE, 0o700)).unwrap();
    vfs.make_directory(&K, &root, "home/bob", owned(&BOB, 0o700)).unwrap();
    vfs.make_directory(&K, &root, "home/dropbox", owned(&BOB, 0o711)).unwrap();
    for path in ["home/bob/notes", "home/dropbox/notes"] {
        vfs.open(&BOB, &root, path, makes(owned(&BOB, 0o644))).unwrap();
    }
    vfs.open(&ALICE, &root, "home/alice/own", makes(owned(&ALICE, 0o644))).unwrap();
    let reads =
        OpenFlags { create: Some(owned(&ALICE, 0o644)), want: want::READ, ..OpenFlags::default() };
    // Bob's notes are 0644, but in his 0700 home: an open that would make
    // them reads them no more than one that would not.
    let notes = "home/bob/notes";
    assert_eq!(vfs.open(&ALICE, &root, notes, opens(want::READ)).err(), Some(Error::Denied));
    assert_eq!(vfs.open(&ALICE, &root, notes, reads).err(), Some(Error::Denied));
    // Every call that makes a name says nothing of one that is there.
    assert_eq!(vfs.make_directory(&ALICE, &root, notes, DIR), Err(Error::Denied));
    assert_eq!(vfs.make_link(&ALICE, &root, notes, "x", LINK), Err(Error::Denied));
    let pipe = Access::default_for(Kind::Pipe);
    assert_eq!(vfs.make_node(&ALICE, &root, notes, Kind::Pipe, 0, pipe), Err(Error::Denied));
    let binding: crate::SocketBinding = mem::arc(7u32).unwrap();
    let socket = Access::default_for(Kind::Socket);
    assert_eq!(vfs.make_socket(&ALICE, &root, notes, binding, socket), Err(Error::Denied));
    let own = "home/alice/own";
    assert_eq!(vfs.link(&ALICE, &root, own, &ALICE, &root, notes, true), Err(Error::Denied));
    assert_eq!(vfs.make_subvolume(&ALICE, &root, notes), Err(Error::Denied));
    assert_eq!(
        vfs.snapshot(&ALICE, &root, "home/alice", &ALICE, &root, notes, false),
        Err(Error::Denied)
    );
    // Nor does one that removes or moves a name of one that is not.
    let missing = "home/bob/missing";
    assert_eq!(vfs.remove(&ALICE, &root, missing), Err(Error::Denied));
    assert_eq!(vfs.remove_subvolume(&ALICE, &root, missing), Err(Error::Denied));
    let moved = "home/alice/moved";
    assert_eq!(vfs.rename(&ALICE, &root, missing, &ALICE, &root, moved), Err(Error::Denied));
    assert_eq!(vfs.rename(&ALICE, &root, own, &ALICE, &root, notes), Err(Error::Denied));
    assert_eq!(vfs.rename_new(&ALICE, &root, missing, &ALICE, &root, moved), Err(Error::Denied));
    assert_eq!(vfs.rename_new(&ALICE, &root, own, &ALICE, &root, notes), Err(Error::Denied));
    // The same from the directory itself, as through a descriptor that
    // only names it.
    let home_bob = vfs.resolve(&K, &root, "home/bob").unwrap();
    assert_eq!(vfs.open(&ALICE, &home_bob, "notes", reads).err(), Some(Error::Denied));
    assert_eq!(vfs.make_directory(&ALICE, &home_bob, "notes", DIR), Err(Error::Denied));
    assert_eq!(vfs.remove(&ALICE, &home_bob, "missing"), Err(Error::Denied));
    // Search alone is enough to open what is there, and to learn that a
    // name is taken before being refused the write, in Linux's order, so
    // that `mkdir -p` passes what is there.
    let dropped = "home/dropbox/notes";
    assert!(vfs.open(&ALICE, &root, dropped, reads).is_ok());
    assert_eq!(vfs.make_directory(&ALICE, &root, dropped, DIR), Err(Error::Exists));
    assert_eq!(vfs.remove(&ALICE, &root, "home/dropbox/missing"), Err(Error::NotFound));
    // Bob, and the bypass, reach his notes as before.
    assert!(vfs.open(&BOB, &root, notes, reads).is_ok());
    assert!(vfs.open(&CAROL, &root, notes, reads).is_ok());
    assert_eq!(vfs.make_directory(&CAROL, &root, notes, DIR), Err(Error::Exists));
}

#[test]
fn only_owners_change_modes_and_only_the_bypass_gives_files_away() {
    let file = Access { mode: 0o6755, ..owned(&ALICE, 0) };
    let chown = |owner, group| AccessChange::chown(Kind::File, owner, group);
    let chmod = |mode| AccessChange { mode: Some(mode), ..AccessChange::default() };
    // chown: the owner names itself, or a group of its own; nothing more.
    assert_eq!(ALICE.may_change(file, chown(Some(1001), None)), Err(Error::NotPermitted));
    assert!(ALICE.may_change(file, chown(Some(1000), Some(100))).is_ok());
    assert_eq!(ALICE.may_change(file, chown(None, Some(1001))), Err(Error::NotPermitted));
    assert_eq!(BOB.may_change(file, chown(Some(1000), None)), Err(Error::NotPermitted));
    assert_eq!(CAROL.may_change(file, chown(Some(1001), None)), Ok(chown(Some(1001), None)));
    // `chown -1 -1` by another takes no set-ID bit away.
    assert_eq!(BOB.may_change(file, chown(None, None)), Err(Error::NotPermitted));
    let plain = Access { mode: 0o755, ..file };
    assert!(BOB.may_change(plain, chown(None, None)).is_ok());
    // chmod: the owner's, which keeps set-group-ID only for its groups.
    assert_eq!(BOB.may_change(file, chmod(0o777)), Err(Error::NotPermitted));
    assert_eq!(ALICE.may_change(file, chmod(0o2755)), Ok(chmod(0o2755)));
    let theirs = Access { group: 1001, ..file };
    assert_eq!(ALICE.may_change(theirs, chmod(0o2755)), Ok(chmod(0o755)));
    assert_eq!(CAROL.may_change(theirs, chmod(0o2755)), Ok(chmod(0o2755)));
    // Times: given ones by the owner; now by whoever may write too.
    let vfs = vfs();
    let root = vfs.root();
    vfs.open(&K, &root, "open", makes(Access { mode: 0o666, ..file })).unwrap();
    vfs.open(&K, &root, "file", makes(file)).unwrap();
    let open = vfs.resolve(&K, &root, "open").unwrap().node;
    let file = vfs.resolve(&K, &root, "file").unwrap().node;
    assert_eq!(BOB.may_set_times(&*open, true), Err(Error::NotPermitted));
    assert!(BOB.may_set_times(&*open, false).is_ok());
    assert_eq!(BOB.may_set_times(&*file, false), Err(Error::Denied));
    assert!(ALICE.may_set_times(&*file, true).is_ok());
    assert!(CAROL.may_set_times(&*file, true).is_ok());
}

#[test]
fn owners_and_modes_are_kept_and_changed_as_linux_has_them() {
    let vfs = vfs();
    let root = vfs.root();
    assert_eq!(root.node.access(), DIR);
    let mounted = Tmpfs::new(1 << 20, u64::MAX, 0o1777).unwrap();
    assert_eq!(mounted.root().access().mode, 0o1777);
    // What a node is made with is what it has.
    let mine = Access { owner: 1000, group: 100, mode: 0o640 };
    let flags = OpenFlags { create: Some(mine), ..OpenFlags::default() };
    let file = vfs.open(&K, &root, "file", flags).unwrap().node;
    assert_eq!(file.access(), mine);
    vfs.make_directory(&K, &root, "dir", Access { mode: 0o700, ..mine }).unwrap();
    let dir = vfs.resolve(&K, &root, "dir").unwrap().node;
    assert_eq!(dir.access(), Access { mode: 0o700, ..mine });
    // chmod sets every bit given, and the change time.
    let before = file.stat().changed;
    let chmod = |mode| AccessChange { mode: Some(mode), ..AccessChange::default() };
    file.set_access(&chmod(0o6755)).unwrap();
    assert_eq!(file.access().mode, 0o6755);
    assert!(file.stat().changed >= before);
    // chown takes the set-ID bits away even when nothing else changes,
    // the set-group-ID bit only if the group may run it.
    file.set_access(&AccessChange::chown(Kind::File, None, None)).unwrap();
    assert_eq!(file.access(), Access { mode: 0o755, ..mine });
    file.set_access(&chmod(0o6745)).unwrap();
    file.set_access(&AccessChange::chown(Kind::File, Some(0), None)).unwrap();
    assert_eq!(file.access(), Access { owner: 0, group: 100, mode: 0o2745 });
    // A directory keeps them.
    dir.set_access(&chmod(0o2775)).unwrap();
    dir.set_access(&AccessChange::chown(Kind::Directory, None, Some(50))).unwrap();
    assert_eq!(dir.access(), Access { owner: 1000, group: 50, mode: 0o2775 });
    // In a set-group-ID directory a new node takes its group, and a new
    // directory its set-group-ID bit too.
    write(&vfs, &root, "dir/shared", b"x").unwrap();
    let shared = vfs.resolve(&K, &root, "dir/shared").unwrap().node;
    assert_eq!(shared.access(), Access { group: 50, ..FILE });
    vfs.make_directory(&K, &root, "dir/sub", DIR).unwrap();
    let sub = vfs.resolve(&K, &root, "dir/sub").unwrap().node;
    assert_eq!(sub.access(), Access { group: 50, mode: 0o2755, ..DIR });
    vfs.make_link(&K, &root, "dir/link", "shared", Access { mode: 0o700, ..LINK }).unwrap();
    let link = dir.lookup("link").unwrap();
    assert_eq!(link.access(), Access { group: 50, ..LINK });
    // A link's owner changes; its mode cannot.
    assert_eq!(link.set_access(&chmod(0o700)), Err(Error::NotSupported));
    link.set_access(&AccessChange::chown(Kind::Symlink, Some(7), None)).unwrap();
    assert_eq!(link.access(), Access { owner: 7, group: 50, ..LINK });
    // What a filesystem that keeps none shows, and its refusal.
    assert_eq!(Null(9).access(), Access::default_for(Kind::CharDevice));
    assert_eq!(Null(9).set_access(&chmod(0o600)), Err(Error::NotSupported));
}

#[test]
fn the_kernel_s_devices_show_linux_s_numbers_and_full_has_no_room() {
    let random = Random {
        id: 4,
        device: crate::device_number(1, 9),
        fill: |bytes| bytes.fill(7),
        mix: |_| {},
    };
    let numbers = [Null(1).stat(), Zero(2).stat(), Full(3).stat(), random.stat()]
        .map(|stat| (stat.kind, crate::device_parts(stat.device)));
    let char_device = |minor| (Kind::CharDevice, (1, minor));
    assert_eq!(numbers, [char_device(3), char_device(5), char_device(7), char_device(9)]);
    let mut read = [1u8; 4];
    assert_eq!(Full(3).read(0, &mut SliceMut(&mut read[..])), Ok(4));
    assert_eq!(read, [0; 4]);
    assert_eq!(Full(3).write(0, &Slice(b"x")), Err(Error::NoSpace));
}

#[test]
fn what_is_written_to_the_random_device_is_mixed_in_up_to_a_limit() {
    std::thread_local! {
        static MIXED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }
    let mix = |bytes: &[u8]| MIXED.with_borrow_mut(|mixed| mixed.extend_from_slice(bytes));
    let random = Random { id: 1, device: crate::device_number(1, 9), fill: |_| {}, mix };
    let written: Vec<u8> = (0..5000u32).map(|n| n as u8 ^ (n >> 8) as u8).collect();
    assert_eq!(random.write(0, &Slice(&written[..300])), Ok(300));
    assert_eq!(MIXED.take(), written[..300]);
    assert_eq!(random.write(0, &Slice(&written)), Ok(512), "the rest is written again");
    assert_eq!(MIXED.take(), written[..512]);
    assert_eq!(random.write(0, &Slice(b"")), Ok(0));
    assert!(MIXED.take().is_empty());
}

#[test]
fn tmpfs_has_a_file_limit() {
    let vfs = Vfs::new(Tmpfs::new(1 << 20, 3, 0o755).unwrap(), "tmpfs").unwrap();
    let root = vfs.root();
    let info = || root.mount.fs.info();
    assert_eq!((info().files, info().free_files), (3, 2));
    write(&vfs, &root, "a", b"x").unwrap();
    vfs.make_directory(&K, &root, "b", DIR).unwrap();
    assert_eq!(info().free_files, 0);
    assert_eq!(write(&vfs, &root, "c", b"x"), Err(Error::NoSpace));
    assert_eq!(vfs.make_directory(&K, &root, "c", DIR), Err(Error::NoSpace));
    // A file counts until its last handle goes.
    let a = vfs.resolve(&K, &root, "a").unwrap();
    vfs.remove(&K, &root, "a").unwrap();
    assert_eq!(info().free_files, 0);
    drop(a);
    assert_eq!(info().free_files, 1);
    write(&vfs, &root, "c", b"x").unwrap();
}

#[test]
fn tmpfs_has_a_size_limit() {
    let vfs = Vfs::new(tmpfs(8192), "tmpfs").unwrap();
    let root = vfs.root();
    let a = vfs.open(&K, &root, "a", create()).unwrap();
    a.node.write(0, &Slice(&[1u8; 8000])).unwrap();
    let b = vfs.open(&K, &root, "b", create()).unwrap();
    assert_eq!(b.node.write(0, &Slice(&[1u8; 1000])), Err(Error::NoSpace));
    a.node.set_size(0).unwrap();
    assert_eq!(b.node.write(0, &Slice(&[1u8; 1000])), Ok(1000));
    drop(a);
    vfs.remove(&K, &root, "a").unwrap();
    assert_eq!(vfs.root().mount.fs.info().free, 1);
}

/// A tmpfs charges a file by the pages it holds, as Linux's does, not by
/// its length: a byte far past the end costs one page, the hole before it
/// and a longer length nothing, and a cut gives back the pages it takes.
#[test]
fn tmpfs_charges_the_pages_a_file_holds() {
    let vfs = Vfs::new(tmpfs(4 * 4096), "tmpfs").unwrap();
    let root = vfs.root();
    let free = || vfs.root().mount.fs.info().free;
    let file = vfs.open(&K, &root, "sparse", create()).unwrap();
    let far = 1 << 40;
    assert_eq!(file.node.write(far, &Slice(b"x")), Ok(1));
    let stat = file.node.stat();
    assert_eq!((stat.size, stat.allocated, free()), (far + 1, 4096, 3));
    file.node.set_size(far * 2).unwrap();
    assert_eq!((file.node.stat().allocated, free()), (4096, 3));
    assert_eq!(file.node.write(4096 + 10, &Slice(&[7u8; 8192])), Ok(8192));
    assert_eq!((file.node.stat().allocated, free()), (4 * 4096, 0));
    // Full: a write into a hole fails, and takes no page with it.
    assert_eq!(file.node.write(0, &Slice(b"y")), Err(Error::NoSpace));
    assert_eq!(file.node.write(8 * 4096, &Slice(&[1u8; 4096])), Err(Error::NoSpace));
    assert_eq!((file.node.stat().allocated, free()), (4 * 4096, 0));
    // A write over pages it holds still goes in.
    assert_eq!(file.node.write(4096, &Slice(&[9u8; 100])), Ok(100));
    // A cut one byte into page 3 keeps it and the pages before it; the
    // far page goes.
    file.node.set_size(3 * 4096 + 1).unwrap();
    assert_eq!((file.node.stat().allocated, free()), (3 * 4096, 1));
    let mut bytes = std::vec![0u8; 3 * 4096 + 1];
    assert_eq!(file.node.read(0, &mut SliceMut(&mut bytes[..])), Ok(3 * 4096 + 1));
    assert!(bytes[..4096].iter().all(|&b| b == 0));
    assert!(bytes[4096..4196].iter().all(|&b| b == 9));
    assert!(bytes[4196..].iter().all(|&b| b == 7));
    drop(file);
    vfs.remove(&K, &root, "sparse").unwrap();
    assert_eq!(free(), 4);
}

/// A write into a hole that faults before it copies a byte leaves the
/// hole as it was, and the limit as it was: the page made for it goes,
/// with its charge.
#[test]
fn tmpfs_takes_back_the_page_of_a_failed_write() {
    let vfs = Vfs::new(tmpfs(2 * 4096), "tmpfs").unwrap();
    let root = vfs.root();
    let file = vfs.open(&K, &root, "f", create()).unwrap();
    assert_eq!(file.node.write(0, &Slice(&[1u8; 4096])), Ok(4096));
    let data = [5u8; 100];
    let bad =
        LazyIn { data: &data, skew: 0, made: std::cell::RefCell::new(std::vec![false]), bad: true };
    // Past the end: the file keeps its length, as on Linux.
    assert_eq!(file.node.write(3 * 4096 + 10, &bad), Err(Error::BadAddress));
    let stat = file.node.stat();
    assert_eq!((stat.size, stat.allocated), (4096, 4096));
    assert_eq!(vfs.root().mount.fs.info().free, 1);
    // Inside the file: a hole in the middle stays a hole.
    file.node.set_size(4 * 4096).unwrap();
    assert_eq!(file.node.write(2 * 4096 + 10, &bad), Err(Error::BadAddress));
    let stat = file.node.stat();
    assert_eq!((stat.size, stat.allocated), (4 * 4096, 4096));
    assert_eq!(vfs.root().mount.fs.info().free, 1);
}

/// A removed file's pages are free at once, and a write that runs out of
/// room partway writes what fits, as on Linux, the next one failing.
#[test]
fn tmpfs_gives_a_removed_files_space_back_at_once() {
    let vfs = Vfs::new(tmpfs(1 << 20), "tmpfs").unwrap();
    let root = vfs.root();
    let big = std::vec![1u8; 700 << 10];
    write(&vfs, &root, "a", &big).unwrap();
    let b = vfs.open(&K, &root, "b", create()).unwrap();
    let left = (1 << 20) - big.len();
    assert_eq!(b.node.write(0, &Slice(&big)), Ok(left));
    assert_eq!(b.node.write(APPEND, &Slice(&big)), Err(Error::NoSpace));
    vfs.remove(&K, &root, "a").unwrap();
    assert_eq!(vfs.stat(&K, &root, "a").err(), Some(Error::NotFound));
    assert_eq!(b.node.write(0, &Slice(&big)), Ok(big.len()));
    assert_eq!(vfs.stat(&K, &root, "b").unwrap().size, big.len() as u64);
}

#[test]
fn paths_stay_beneath_their_directory() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "home", DIR).unwrap();
    vfs.make_directory(&K, &root, "home/user", DIR).unwrap();
    write(&vfs, &root, "secret", b"key").unwrap();
    let home = vfs.open(&K, &root, "home/user", OpenFlags::default()).unwrap();
    write(&vfs, &home, "notes", b"hi").unwrap();
    assert_eq!(vfs.stat(&K, &home, "notes").unwrap().size, 2);
    assert_eq!(vfs.stat(&K, &home, "./notes").unwrap().size, 2);
    assert_eq!(vfs.stat(&K, &home, "../user/notes").err(), Some(Error::Outside));
    assert_eq!(vfs.stat(&K, &home, "..").err(), Some(Error::Outside));
    assert_eq!(vfs.stat(&K, &home, "a/../..").err(), Some(Error::NotFound));
    assert_eq!(
        vfs.open(&K, &home, "../../secret", OpenFlags::default()).err(),
        Some(Error::Outside)
    );
    assert_eq!(vfs.stat(&K, &home, "").unwrap().kind, Kind::Directory);
    // From the root, `..` inside the path is fine.
    assert_eq!(vfs.stat(&K, &root, "home/user/../user/notes").unwrap().size, 2);
}

fn link_text(vfs: &Vfs, base: &Location, path: &str) -> Result<String> {
    let mut out = [0u8; 64];
    let n = vfs.read_link(&K, base, path, &mut SliceMut(&mut out[..]))?;
    Ok(String::from(core::str::from_utf8(&out[..n]).unwrap()))
}

#[test]
fn symbolic_links_are_followed() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "a", DIR).unwrap();
    vfs.make_directory(&K, &root, "a/b", DIR).unwrap();
    write(&vfs, &root, "a/b/file", b"data").unwrap();
    // Relative targets go on from the link's directory.
    vfs.make_link(&K, &root, "rel", "a/b", LINK).unwrap();
    vfs.make_link(&K, &root, "a/up", "../a/b/file", LINK).unwrap();
    assert_eq!(vfs.stat(&K, &root, "rel/file").unwrap().size, 4);
    assert_eq!(vfs.stat(&K, &root, "a/up").unwrap().size, 4);
    assert_eq!(vfs.stat(&K, &root, "rel").unwrap().kind, Kind::Directory);
    let link = vfs.stat_link(&K, &root, "rel").unwrap();
    assert_eq!((link.kind, link.size), (Kind::Symlink, 3));
    assert_eq!(link_text(&vfs, &root, "rel").unwrap(), "a/b");
    assert_eq!(link_text(&vfs, &root, "a/b/file").err(), Some(Error::NotLink));
    assert!(names(&vfs, &root).contains(&(String::from("rel"), Kind::Symlink)));
    // A `/` after the last name follows it.
    assert_eq!(vfs.resolve_link(&K, &root, "rel/").unwrap().node.kind(), Kind::Directory);
    // Absolute targets start again from where the walk did.
    vfs.make_link(&K, &root, "abs", "/a/b/file", LINK).unwrap();
    assert_eq!(read_all(&vfs.open(&K, &root, "abs", OpenFlags::default()).unwrap().node), b"data");
    let a = vfs.resolve(&K, &root, "a").unwrap();
    vfs.make_link(&K, &a, "inside", "/b/file", LINK).unwrap();
    assert_eq!(vfs.stat(&K, &a, "inside").unwrap().size, 4);
    assert_eq!(vfs.stat(&K, &root, "a/inside").err(), Some(Error::NotFound));
    // `..` at the root is the root, as `/..` is `/`.
    assert_eq!(vfs.stat(&K, &root, "..").unwrap().kind, Kind::Directory);
    assert_eq!(vfs.stat(&K, &root, "../a/b/file").unwrap().size, 4);
    assert_eq!(vfs.stat(&K, &a, "..").err(), Some(Error::Outside));
    // Not following the last name.
    let no_follow = OpenFlags { no_follow: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &root, "abs", no_follow).err(), Some(Error::Loop));
    assert!(vfs.open(&K, &root, "rel/file", no_follow).is_ok());
    // Dangling links and loops.
    vfs.make_link(&K, &root, "dangling", "nowhere/x", LINK).unwrap();
    assert_eq!(vfs.stat(&K, &root, "dangling").err(), Some(Error::NotFound));
    assert_eq!(vfs.stat_link(&K, &root, "dangling").unwrap().kind, Kind::Symlink);
    vfs.make_link(&K, &root, "loop1", "loop2", LINK).unwrap();
    vfs.make_link(&K, &root, "loop2", "./loop1", LINK).unwrap();
    assert_eq!(vfs.stat(&K, &root, "loop1").err(), Some(Error::Loop));
    assert_eq!(vfs.stat_link(&K, &root, "loop1").unwrap().kind, Kind::Symlink);
    // Where paths really lead.
    let real = |base: &Location, path: &str| {
        let mut out = [0u8; 64];
        let n = vfs.real_path(&K, base, path, &mut SliceMut(&mut out[..])).unwrap();
        String::from(core::str::from_utf8(&out[..n]).unwrap())
    };
    assert_eq!(real(&root, "rel/file"), "a/b/file");
    assert_eq!(real(&root, "a/up"), "a/b/file");
    // The last name stays a link when it is not to be followed, unless a
    // `/` follows it; a link before it is followed all the same.
    let kept = |path: &str, follow: bool| {
        let mut out = [0u8; 64];
        let n = vfs.real_path_of(&K, &root, path, follow, &mut SliceMut(&mut out[..])).unwrap();
        String::from(core::str::from_utf8(&out[..n]).unwrap())
    };
    assert_eq!(kept("rel", false), "rel");
    assert_eq!(kept("rel", true), "a/b");
    assert_eq!(kept("rel/", false), "a/b");
    assert_eq!(kept("a/up", false), "a/up");
    assert_eq!(kept("rel/file", false), "a/b/file");
    assert_eq!(kept("dangling", false), "dangling");
    assert_eq!(real(&root, "rel/.."), "a");
    assert_eq!(real(&root, "rel/../../a/b/.."), "a");
    // `..` after a file, here the one `abs` leads to, is not there.
    let mut out = [0u8; 64];
    assert_eq!(
        vfs.real_path(&K, &root, "abs/../../b/..", &mut SliceMut(&mut out[..])).err(),
        Some(Error::NotDirectory)
    );
    assert_eq!(real(&root, ".."), ".");
    assert_eq!(real(&a, "inside"), "b/file");
    let mut short = [0u8; 3];
    assert_eq!(vfs.real_path(&K, &root, "rel", &mut SliceMut(&mut short[..])), Ok(3));
    assert_eq!(&short, b"a/b");
    let mut shorter = [0u8; 2];
    assert_eq!(vfs.real_path(&K, &root, "rel/file", &mut SliceMut(&mut shorter[..])), Ok(8));
    assert_eq!(&shorter, b"a/");
    // Making links.
    assert_eq!(vfs.make_link(&K, &root, "rel", "x", LINK).err(), Some(Error::Exists));
    assert_eq!(vfs.make_link(&K, &root, "empty", "", LINK).err(), Some(Error::BadName));
    assert_eq!(vfs.make_link(&K, &root, "a/b/file/x", "y", LINK).err(), Some(Error::NotDirectory));
}

/// Going into a directory (chdir(2)) gives where it really is, as
/// `real_path` does, only for a directory its caller may search: one walk
/// with the errors stat(2), then access(2) with X_OK, would give.
#[test]
fn entering_a_directory_needs_one_it_may_search_and_says_where_it_is() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "a", DIR).unwrap();
    vfs.make_directory(&K, &root, "a/b", DIR).unwrap();
    vfs.make_directory(&K, &root, "a/b/alice", owned(&ALICE, 0o700)).unwrap();
    vfs.make_directory(&K, &root, "a/b/alice/inner", DIR).unwrap();
    vfs.make_directory(&K, &root, "listed", owned(&ALICE, 0o600)).unwrap();
    write(&vfs, &root, "a/file", b"data").unwrap();
    vfs.make_link(&K, &root, "rel", "a/b", LINK).unwrap();
    vfs.make_link(&K, &root, "to-file", "a/file", LINK).unwrap();
    vfs.make_link(&K, &root, "dangling", "nowhere", LINK).unwrap();
    let enter = |who: &Who, base: &Location, path: &str| {
        let mut out = [0u8; 64];
        let n = vfs.enter(who, base, path, &mut SliceMut(&mut out[..]))?;
        Ok::<_, Error>(String::from(core::str::from_utf8(&out[..n.min(64)]).unwrap()))
    };
    // Links followed and `.` and `..` worked out, as `real_path` has it.
    assert_eq!(enter(&ALICE, &root, "rel"), Ok("a/b".into()));
    assert_eq!(enter(&ALICE, &root, "rel/../b/."), Ok("a/b".into()));
    assert_eq!(enter(&ALICE, &root, "rel/alice/inner/"), Ok("a/b/alice/inner".into()));
    assert_eq!(enter(&ALICE, &root, "."), Ok(".".into()));
    assert_eq!(enter(&ALICE, &root, ".."), Ok(".".into()));
    let a = vfs.resolve(&K, &root, "a").unwrap();
    assert_eq!(enter(&ALICE, &a, "b"), Ok("b".into()));
    assert_eq!(enter(&ALICE, &a, ".."), Err(Error::Outside));
    // What is not there, or is no directory, before whether it may be
    // searched.
    assert_eq!(enter(&ALICE, &root, "nowhere"), Err(Error::NotFound));
    assert_eq!(enter(&ALICE, &root, "dangling"), Err(Error::NotFound));
    assert_eq!(enter(&ALICE, &root, "a/file"), Err(Error::NotDirectory));
    assert_eq!(enter(&ALICE, &root, "to-file"), Err(Error::NotDirectory));
    assert_eq!(enter(&BOB, &root, "a/file"), Err(Error::NotDirectory));
    // Its own directory without the search bit, and another's.
    assert_eq!(enter(&ALICE, &root, "listed"), Err(Error::Denied));
    assert_eq!(enter(&BOB, &root, "a/b/alice"), Err(Error::Denied));
    // A walk through a directory it may not search fails there first.
    assert_eq!(enter(&BOB, &root, "a/b/alice/inner"), Err(Error::Denied));
    // The kernel's calls pass the second gate, as for access(2).
    assert_eq!(enter(&K, &root, "listed"), Ok("listed".into()));
    assert_eq!(enter(&K, &root, "a/b/alice"), Ok("a/b/alice".into()));
    // A path too long for `out` comes back cut short, with its length.
    let mut short = [0u8; 3];
    assert_eq!(vfs.enter(&ALICE, &root, "rel/alice", &mut SliceMut(&mut short[..])), Ok(9));
    assert_eq!(&short, b"a/b");
}

#[test]
fn a_slash_or_a_dot_after_a_file_is_not_a_directory() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    write(&vfs, &root, "file", b"data").unwrap();
    vfs.make_link(&K, &root, "to-file", "file", LINK).unwrap();
    vfs.make_link(&K, &root, "to-dir", "dir", LINK).unwrap();
    vfs.make_link(&K, &root, "to-file-slash", "file/", LINK).unwrap();
    // A file, or a link to one, with `/`, `/.` or `/..` after it: in
    // the walk with `..` and links and in the one without.
    for path in [
        "file/",
        "file//",
        "file/.",
        "file/..",
        "file/./",
        "to-file/",
        "to-file/.",
        "dir/../file/",
        "to-dir/../file/",
        "to-file-slash",
        "to-file-slash/",
    ] {
        assert_eq!(vfs.stat(&K, &root, path).err(), Some(Error::NotDirectory), "stat {path}");
        // A link that is the last name is not followed without a `/`.
        if path != "to-file-slash" {
            let found = vfs.stat_link(&K, &root, path);
            assert_eq!(found.err(), Some(Error::NotDirectory), "lstat {path}");
        }
        assert_eq!(
            vfs.open(&K, &root, path, OpenFlags::default()).err(),
            Some(Error::NotDirectory),
            "open {path}"
        );
    }
    let mut out = [0u8; 16];
    assert_eq!(
        vfs.real_path(&K, &root, "to-file/", &mut SliceMut(&mut out[..])).err(),
        Some(Error::NotDirectory)
    );
    // A directory, or a link to one, takes them.
    for path in ["dir/", "dir/.", "dir/./", "./dir/", "to-dir/", "to-dir/.", "file/../dir/"] {
        let found = vfs.stat(&K, &root, path);
        if path == "file/../dir/" {
            assert_eq!(found.err(), Some(Error::NotDirectory), "{path}");
        } else {
            assert_eq!(found.unwrap().kind, Kind::Directory, "{path}");
        }
    }
    assert_eq!(vfs.stat_link(&K, &root, "to-dir/").unwrap().kind, Kind::Directory);
    assert_eq!(vfs.stat_link(&K, &root, "to-dir").unwrap().kind, Kind::Symlink);
    // Removing: a file, or a link, which is not followed, with `/` after
    // it is not a directory; a directory with one goes.
    for path in ["file/", "to-file/", "to-dir/"] {
        assert_eq!(vfs.remove(&K, &root, path).err(), Some(Error::NotDirectory), "remove {path}");
    }
    assert_eq!(vfs.stat_link(&K, &root, "to-dir").unwrap().kind, Kind::Symlink);
    vfs.make_directory(&K, &root, "empty", DIR).unwrap();
    vfs.remove(&K, &root, "empty/").unwrap();
    // Renaming: only a directory moves with `/` after either name.
    assert_eq!(vfs.rename(&K, &root, "file/", &K, &root, "moved").err(), Some(Error::NotDirectory));
    assert_eq!(vfs.rename(&K, &root, "file", &K, &root, "moved/").err(), Some(Error::NotDirectory));
    assert_eq!(
        vfs.rename(&K, &root, "to-dir/", &K, &root, "moved").err(),
        Some(Error::NotDirectory)
    );
    vfs.rename(&K, &root, "dir/", &K, &root, "moved/").unwrap();
    assert_eq!(vfs.stat(&K, &root, "moved").unwrap().kind, Kind::Directory);
    vfs.rename(&K, &root, "moved", &K, &root, "dir").unwrap();
    // Replacing nothing, a name that is there is, `.` and `..` too.
    for to in ["dir/", "dir/.", "dir/..", "file", "to-dir"] {
        let kept = vfs.rename_new(&K, &root, "empty-not", &K, &root, to);
        let there = if to.contains('.') { Error::Exists } else { Error::NotFound };
        assert_eq!(kept, Err(there), "nothing to {to}");
        assert_eq!(vfs.rename_new(&K, &root, "dir", &K, &root, to), Err(Error::Exists), "{to}");
    }
    vfs.rename_new(&K, &root, "dir/", &K, &root, "moved/").unwrap();
    vfs.rename_new(&K, &root, "moved", &K, &root, "dir").unwrap();
    // Linking: from a file with `/` after it, and to a new name with one,
    // which asks for a directory that is not there.
    assert_eq!(
        vfs.link(&K, &root, "file/", &K, &root, "other", false).err(),
        Some(Error::NotDirectory)
    );
    assert_eq!(
        vfs.link(&K, &root, "file/.", &K, &root, "other", false).err(),
        Some(Error::NotDirectory)
    );
    assert_eq!(
        vfs.link(&K, &root, "file", &K, &root, "other/", false).err(),
        Some(Error::NotFound)
    );
    assert_eq!(vfs.link(&K, &root, "file", &K, &root, "dir/", false).err(), Some(Error::Exists));
    assert_eq!(vfs.make_link(&K, &root, "new/", "file", LINK).err(), Some(Error::NotFound));
    assert_eq!(vfs.make_link(&K, &root, "file/", "x", LINK).err(), Some(Error::Exists));
    // An open that makes a file: through a link whose target has a `/`
    // after it, or of `.`, there is no file to make.
    let create = OpenFlags { create: Some(FILE), ..OpenFlags::default() };
    vfs.make_link(&K, &root, "to-new-slash", "new/", LINK).unwrap();
    for path in ["to-new-slash", "to-file-slash", ".", "dir/.", "dir/.."] {
        assert_eq!(vfs.open(&K, &root, path, create).err(), Some(Error::IsDirectory), "{path}");
    }
    assert_eq!(vfs.open(&K, &root, "file/.", create).err(), Some(Error::NotDirectory));
    // Nothing above was made or removed.
    assert_eq!(vfs.stat(&K, &root, "file").unwrap().size, 4);
    assert_eq!(vfs.stat(&K, &root, "other").err(), Some(Error::NotFound));
    assert_eq!(vfs.stat(&K, &root, "new").err(), Some(Error::NotFound));
}

#[test]
fn making_a_dot_finds_what_is_there() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    write(&vfs, &root, "file", b"data").unwrap();
    // `.` and `..` lead to a directory that is there: Linux's EEXIST,
    // which `mkdir -p` and Go's `MkdirAll` take for a directory.
    for path in [".", "./", "dir/.", "dir/..", "dir/./", "dir/../.", "dir/./.."] {
        assert_eq!(vfs.make_directory(&K, &root, path, DIR).err(), Some(Error::Exists), "{path}");
        assert_eq!(vfs.make_link(&K, &root, path, "x", LINK).err(), Some(Error::Exists), "{path}");
        assert_eq!(
            vfs.link(&K, &root, "file", &K, &root, path, false).err(),
            Some(Error::Exists),
            "{path}"
        );
    }
    // Or the walk fails as it does.
    assert_eq!(vfs.make_directory(&K, &root, "file/.", DIR).err(), Some(Error::NotDirectory));
    assert_eq!(vfs.make_directory(&K, &root, "missing/.", DIR).err(), Some(Error::NotFound));
    let dir = vfs.resolve(&K, &root, "dir").unwrap();
    assert_eq!(vfs.make_directory(&K, &dir, "..", DIR).err(), Some(Error::Outside));
    // A `/` after a new directory's name is its own.
    vfs.make_directory(&K, &root, "new/", DIR).unwrap();
    assert_eq!(vfs.stat(&K, &root, "new").unwrap().kind, Kind::Directory);
}

#[test]
fn at_most_forty_links_are_followed() {
    let vfs = vfs();
    let root = vfs.root();
    write(&vfs, &root, "file", b"x").unwrap();
    for i in 0..=crate::MAX_LINKS {
        let next =
            if i == crate::MAX_LINKS { String::from("file") } else { std::format!("l{}", i + 1) };
        vfs.make_link(&K, &root, &std::format!("l{i}"), &next, LINK).unwrap();
    }
    assert_eq!(vfs.stat(&K, &root, "l1").unwrap().size, 1);
    assert_eq!(vfs.stat(&K, &root, "l0").err(), Some(Error::Loop));
}

#[test]
fn files_are_made_and_names_changed_through_links() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    // Creating through a link makes the file where it points.
    vfs.make_link(&K, &root, "new", "dir/made", LINK).unwrap();
    write(&vfs, &root, "new", b"xy").unwrap();
    assert_eq!(vfs.stat(&K, &root, "dir/made").unwrap().size, 2);
    assert_eq!(vfs.stat_link(&K, &root, "new").unwrap().kind, Kind::Symlink);
    let exclusive = OpenFlags { create: Some(FILE), exclusive: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &root, "new", exclusive).err(), Some(Error::Exists));
    let no_follow = OpenFlags { create: Some(FILE), no_follow: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &root, "new", no_follow).err(), Some(Error::Loop));
    // Renaming and removing take the link, not what it points to.
    vfs.make_link(&K, &root, "to_dir", "dir", LINK).unwrap();
    vfs.rename(&K, &root, "to_dir", &K, &root, "dir2").unwrap();
    assert_eq!(vfs.stat(&K, &root, "dir2/made").unwrap().size, 2);
    vfs.remove(&K, &root, "dir2").unwrap();
    assert_eq!(vfs.stat(&K, &root, "dir").unwrap().kind, Kind::Directory);
    assert_eq!(vfs.stat_link(&K, &root, "dir2").err(), Some(Error::NotFound));
    // A link replaces a file, but not a directory.
    vfs.rename(&K, &root, "new", &K, &root, "dir/made").unwrap();
    assert_eq!(vfs.stat_link(&K, &root, "dir/made").unwrap().kind, Kind::Symlink);
    vfs.make_link(&K, &root, "other", "x", LINK).unwrap();
    assert_eq!(vfs.rename(&K, &root, "other", &K, &root, "dir").err(), Some(Error::IsDirectory));
}

/// The kernel acting through a directory opened with
/// `absolute_links_leave`: an absolute symbolic link met by its walks
/// ends them with `Outside`.
const LEAVING: Who = Who { absolute_links_leave: true, ..K };

/// `/tmp/t`, holding the file `f` of 4 bytes, and `/tmp/d`, where the
/// links of the next tests are made. Returns the tree and `d`'s place.
fn directories_with_links() -> (Vfs, Location) {
    let vfs = vfs();
    let root = vfs.root();
    for path in ["tmp", "tmp/t", "tmp/d"] {
        vfs.make_directory(&K, &root, path, DIR).unwrap();
    }
    write(&vfs, &root, "tmp/t/f", b"data").unwrap();
    let d = vfs.resolve(&K, &root, "tmp/d").unwrap();
    (vfs, d)
}

#[test]
fn an_absolute_link_leaves_a_directory_that_asks_it_to() {
    let (vfs, d) = directories_with_links();
    let root = vfs.root();
    vfs.make_link(&K, &root, "tmp/d/abs", "/tmp/t", LINK).unwrap();
    // Without the flag the target goes on from `d`, as if it were the
    // root, where there is no /tmp.
    assert_eq!(vfs.stat(&K, &d, "abs").err(), Some(Error::NotFound));
    // With it the walk leaves, whichever name it ends with.
    assert_eq!(vfs.stat(&LEAVING, &d, "abs").err(), Some(Error::Outside));
    assert_eq!(vfs.stat(&LEAVING, &d, "abs/f").err(), Some(Error::Outside));
    assert_eq!(vfs.stat(&LEAVING, &d, "abs/").err(), Some(Error::Outside));
    assert_eq!(vfs.open(&LEAVING, &d, "abs/f", OpenFlags::default()).err(), Some(Error::Outside));
    let mut out = [0u8; 64];
    assert_eq!(
        vfs.real_path(&LEAVING, &d, "abs", &mut SliceMut(&mut out[..])),
        Err(Error::Outside)
    );
    // The same from another base: the walk is what leaves, not the place
    // it started.
    assert_eq!(vfs.stat(&LEAVING, &root, "tmp/d/abs/f").err(), Some(Error::Outside));
    // The link itself, never followed, is there to read, stat and remove.
    assert_eq!(vfs.stat_link(&LEAVING, &d, "abs").unwrap().kind, Kind::Symlink);
    assert_eq!(link_text(&vfs, &d, "abs").unwrap(), "/tmp/t");
    let no_follow = OpenFlags { no_follow: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&LEAVING, &d, "abs", no_follow).err(), Some(Error::Loop));
    // The root capability asks for no such thing: the same link leads
    // there.
    assert_eq!(vfs.stat(&K, &root, "tmp/d/abs/f").unwrap().size, 4);
    vfs.remove(&LEAVING, &d, "abs").unwrap();
    assert_eq!(vfs.stat(&K, &root, "tmp/t/f").unwrap().size, 4);
}

#[test]
fn a_relative_link_still_resolves_beneath_such_a_directory() {
    let (vfs, d) = directories_with_links();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "tmp/d/sub", DIR).unwrap();
    write(&vfs, &root, "tmp/d/sub/g", b"xy").unwrap();
    vfs.make_link(&K, &root, "tmp/d/down", "sub/g", LINK).unwrap();
    vfs.make_link(&K, &root, "tmp/d/up", "../t", LINK).unwrap();
    assert_eq!(vfs.stat(&LEAVING, &d, "down").unwrap().size, 2);
    // A link that climbs goes on from the directory above it, as long as
    // the walk began there.
    let tmp = vfs.resolve(&K, &root, "tmp").unwrap();
    assert_eq!(vfs.stat(&LEAVING, &tmp, "d/up/f").unwrap().size, 4);
    // A `..` above the directory the walk began at leaves it, flag or no.
    assert_eq!(vfs.stat(&LEAVING, &d, "up/f").err(), Some(Error::Outside));
    assert_eq!(vfs.stat(&K, &d, "up/f").err(), Some(Error::Outside));
}

#[test]
fn creating_through_an_absolute_link_leaves_too() {
    let (vfs, d) = directories_with_links();
    let root = vfs.root();
    vfs.make_link(&K, &root, "tmp/d/dangling", "/tmp/t/made", LINK).unwrap();
    let before = names(&vfs, &vfs.resolve(&K, &root, "tmp/t").unwrap());
    assert_eq!(vfs.open(&LEAVING, &d, "dangling", create()).err(), Some(Error::Outside));
    assert_eq!(names(&vfs, &vfs.resolve(&K, &root, "tmp/t").unwrap()), before);
    // From the root, where the target is, the file is made where the link
    // points.
    write(&vfs, &root, "tmp/d/dangling", b"xyz").unwrap();
    assert_eq!(vfs.stat(&K, &root, "tmp/t/made").unwrap().size, 3);
    // An absolute link in the directory part of the path leaves too.
    vfs.make_link(&K, &root, "tmp/d/abs", "/tmp/t", LINK).unwrap();
    assert_eq!(vfs.open(&LEAVING, &d, "abs/new", create()).err(), Some(Error::Outside));
    assert_eq!(vfs.stat(&K, &root, "tmp/t/new").err(), Some(Error::NotFound));
}

#[test]
fn creating_a_path_that_ends_in_a_slash_is_a_directory_error() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    write(&vfs, &root, "file", b"x").unwrap();
    let before = names(&vfs, &root);
    // Whether the name is missing, a file or a directory, and before the
    // directory it is in is looked at.
    for path in ["none/", "file/", "dir/", "dir//", "missing/none/"] {
        assert_eq!(vfs.open(&K, &root, path, create()).err(), Some(Error::IsDirectory), "{path}");
    }
    assert_eq!(names(&vfs, &root), before);
    // Without `create` a directory opens by a name with a `/` after it.
    assert!(vfs.open(&K, &root, "dir/", OpenFlags::default()).is_ok());
    // And a path without the `/` makes the file.
    write(&vfs, &root, "none", b"y").unwrap();
    assert_eq!(vfs.stat(&K, &root, "none").unwrap().size, 1);
}

#[test]
fn links_count_against_the_limits() {
    let fs = Tmpfs::new(8, 3, 0o755).unwrap();
    let vfs = Vfs::new(fs.clone(), "tmpfs").unwrap();
    let root = vfs.root();
    assert_eq!(vfs.make_link(&K, &root, "long", "123456789", LINK).err(), Some(Error::NoSpace));
    vfs.make_link(&K, &root, "a", "1234", LINK).unwrap();
    vfs.make_link(&K, &root, "b", "5678", LINK).unwrap();
    assert_eq!(fs.info().free_files, 0);
    assert_eq!(vfs.make_link(&K, &root, "c", "9", LINK).err(), Some(Error::NoSpace));
    vfs.remove(&K, &root, "a").unwrap();
    vfs.remove(&K, &root, "b").unwrap();
    assert_eq!(fs.info().free_files, 2);
    vfs.make_link(&K, &root, "c", "12345678", LINK).unwrap();
}

#[test]
fn sockets_have_names() {
    let fs = Tmpfs::new(1 << 20, 3, 0o755).unwrap();
    let vfs = Vfs::new(fs.clone(), "tmpfs").unwrap();
    let root = vfs.root();
    let binding: crate::SocketBinding = mem::arc(7u32).unwrap();
    vfs.make_socket(&K, &root, "s", binding.clone(), Access::default_for(Kind::Socket)).unwrap();
    assert_eq!(
        vfs.make_socket(&K, &root, "s", binding, Access::default_for(Kind::Socket)).err(),
        Some(Error::Exists)
    );
    let named = vfs.resolve(&K, &root, "s").unwrap();
    assert_eq!(named.node.kind(), Kind::Socket);
    assert_eq!(named.node.socket_binding().unwrap().downcast_ref::<u32>(), Some(&7));
    assert!(root.node.socket_binding().is_none());
    // A name is connected through, never opened.
    assert_eq!(vfs.open(&K, &root, "s", OpenFlags::default()).err(), Some(Error::NoDevice));
    assert_eq!(names(&vfs, &root), [(String::from("s"), Kind::Socket)]);
    // It counts against the limit, and moves and goes as a file does.
    write(&vfs, &root, "f", b"x").unwrap();
    assert_eq!(fs.info().free_files, 0);
    vfs.rename(&K, &root, "s", &K, &root, "f").unwrap();
    assert_eq!(vfs.stat(&K, &root, "f").unwrap().kind, Kind::Socket);
    assert_eq!(fs.info().free_files, 1);
    vfs.make_directory(&K, &root, "d", DIR).unwrap();
    assert_eq!(vfs.rename(&K, &root, "f", &K, &root, "d").err(), Some(Error::IsDirectory));
    vfs.remove(&K, &root, "f").unwrap();
    drop(named);
    assert_eq!(fs.info().free_files, 1);
}

#[test]
fn a_socket_is_never_opened_whether_or_not_its_filesystem_is_asked() {
    let vfs = vfs();
    let root = vfs.root();
    // tmpfs's opens ask it nothing; a filesystem that does not say so is
    // asked at each.
    assert!(root.mount.quiet_opens());
    let asked: FsRef = mem::arc(Unsyncable(tmpfs(1 << 20))).unwrap();
    vfs.make_directory(&K, &root, "asked", DIR).unwrap();
    vfs.mount(&K, &root, "asked", asked, "asked", false).unwrap();
    assert!(!vfs.resolve(&K, &root, "asked").unwrap().mount.quiet_opens());
    for dir in ["", "asked/"] {
        let binding: crate::SocketBinding = mem::arc(7u32).unwrap();
        let socket = format!("{dir}s");
        vfs.make_socket(&K, &root, &socket, binding, Access::default_for(Kind::Socket)).unwrap();
        assert_eq!(vfs.open(&K, &root, &socket, OpenFlags::default()).err(), Some(Error::NoDevice));
        write(&vfs, &root, &format!("{dir}f"), b"x").unwrap();
        let reads = OpenFlags { want: want::READ, ..OpenFlags::default() };
        let (at, kind, _) = vfs.open_file(&K, &root, &format!("{dir}f"), reads).unwrap();
        assert_eq!((at.node.kind(), kind), (Kind::File, Kind::File));
    }
}

#[test]
fn an_open_that_asks_for_nothing_names_a_file_or_a_directory_alone() {
    let vfs = vfs();
    let root = vfs.root();
    let unasked = OpenFlags::default();
    // Whatever the mode, as nothing of it is used.
    let access = |mode| Access { owner: 0, group: 0, mode };
    let make = OpenFlags { create: Some(access(0)), ..create() };
    vfs.open(&K, &root, "f", make).unwrap();
    vfs.make_directory(&K, &root, "d", access(0)).unwrap();
    for name in ["f", "d"] {
        assert!(vfs.open(&ALICE, &root, name, unasked).is_ok(), "{name}");
    }
    for kind in [Kind::Pipe, Kind::CharDevice, Kind::BlockDevice] {
        let name = format!("{kind:?}");
        let device = crate::device_number(1, 3);
        vfs.make_node(&K, &root, &name, kind, device, access(0o666)).unwrap();
        assert_eq!(vfs.open(&ALICE, &root, &name, unasked).err(), Some(Error::Denied), "{name}");
        let reads = OpenFlags { want: want::READ, ..unasked };
        assert!(vfs.open(&ALICE, &root, &name, reads).is_ok(), "{name}");
    }
}

#[test]
fn an_open_that_asks_for_nothing_has_the_node_do_nothing() {
    /// A file whose open fails, as one that the kernel writes at each open
    /// may.
    struct Fails(NodeRef);
    impl Node for Fails {
        fn stat(&self) -> crate::Stat {
            self.0.stat()
        }
        fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
            Err(Error::Io)
        }
        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
    }
    let files = vfs();
    write(&files, &files.root(), "f", b"x").unwrap();
    let file = files.resolve(&K, &files.root(), "f").unwrap().node;
    let dir = FixedDir::new(1).unwrap();
    dir.add("f", mem::arc(Fails(file)).unwrap()).unwrap();
    let vfs = Vfs::new(SyntheticFs::make(FsKind::Dev, dir).unwrap(), "dev").unwrap();
    let reads = OpenFlags { want: want::READ, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &vfs.root(), "f", reads).err(), Some(Error::Io));
    assert!(vfs.open(&K, &vfs.root(), "f", OpenFlags::default()).is_ok());
}

#[test]
fn a_tree_of_mounts_goes_at_once() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "fuzz", DIR).unwrap();
    vfs.mount(&K, &root, "fuzz", tmpfs(1 << 20), "tmpfs", false).unwrap();
    for dir in ["fuzz/a", "fuzz/b", "fuzz/d"] {
        vfs.make_directory(&K, &root, dir, DIR).unwrap();
    }
    vfs.mount(&K, &root, "fuzz/a", tmpfs(1 << 20), "tmpfs", false).unwrap();
    vfs.make_directory(&K, &root, "fuzz/a/c", DIR).unwrap();
    vfs.mount(&K, &root, "fuzz/a/c", tmpfs(1 << 20), "tmpfs", false).unwrap();
    vfs.mount(&K, &root, "fuzz/b", tmpfs(1 << 20), "tmpfs", false).unwrap();
    // Stacked on the same directory, too.
    vfs.mount(&K, &root, "fuzz/b", tmpfs(1 << 20), "tmpfs", false).unwrap();
    vfs.make_directory(&K, &root, "other", DIR).unwrap();
    vfs.mount(&K, &root, "other", tmpfs(1 << 20), "tmpfs", false).unwrap();
    let count = |vfs: &Vfs| {
        let mut n = 0;
        vfs.mounts(|_| n += 1);
        n
    };
    assert_eq!(count(&vfs), 7);
    // Only the root of a mount will do, and a handle anywhere keeps them.
    assert_eq!(vfs.unmount_tree(&K, &root, "fuzz/d"), Err(Error::NotFound));
    let handle = vfs.open(&K, &root, "fuzz/a/c", OpenFlags::default()).unwrap();
    assert_eq!(vfs.unmount_tree(&K, &root, "fuzz"), Err(Error::InUse));
    assert_eq!(count(&vfs), 7);
    drop(handle);
    vfs.unmount_tree(&K, &root, "fuzz").unwrap();
    assert_eq!(count(&vfs), 2);
    assert!(vfs.stat(&K, &root, "fuzz/a").is_err());
    vfs.remove(&K, &root, "fuzz").unwrap();
    vfs.unmount(&K, &root, "other").unwrap();
}

/// A filesystem whose sync fails, as one on a disk pulled out does.
struct Unsyncable(FsRef);

impl FileSystem for Unsyncable {
    fn kind(&self) -> FsKind {
        self.0.kind()
    }

    fn root(&self) -> NodeRef {
        self.0.root()
    }

    fn info(&self) -> crate::FsInfo {
        self.0.info()
    }

    fn sync(&self) -> Result<()> {
        Err(Error::Io)
    }
}

#[test]
fn a_mount_whose_disk_is_gone_unmounts_though_its_sync_fails() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "stick", DIR).unwrap();
    let stick: FsRef = mem::arc(Unsyncable(tmpfs(1 << 20))).unwrap();
    vfs.mount(&K, &root, "stick", stick, "sdb1", false).unwrap();
    // While its disk is there, a failed sync keeps it mounted.
    assert_eq!(vfs.unmount(&K, &root, "stick"), Err(Error::Io));
    assert_eq!(vfs.lose(|source| source == "sdb"), 0);
    assert_eq!(vfs.lose(|source| source == "sdb1"), 1);
    // It held nothing that the disk had not seen.
    vfs.mounts(|mount| assert!(!mount.is_cut_short()));
    vfs.unmount(&K, &root, "stick").unwrap();
    assert_eq!(vfs.lose(|source| source == "sdb1"), 0);
    vfs.remove(&K, &root, "stick").unwrap();
}

#[test]
fn a_mount_whose_disk_is_gone_leaves_its_name_to_the_next_though_a_file_on_it_is_open() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "stick", DIR).unwrap();
    let old = tmpfs(1 << 20);
    vfs.mount(&K, &root, "stick", old.clone(), "sdb1", false).unwrap();
    let file = vfs.open(&K, &root, "stick/file", create()).unwrap();
    let folder = vfs.resolve(&K, &root, "stick").unwrap();
    assert_eq!(vfs.unmount(&K, &root, "stick"), Err(Error::InUse));
    vfs.lose(|source| source == "sdb1");
    vfs.unmount(&K, &root, "stick").unwrap();

    // The stick comes back, at the same place.
    vfs.mount(&K, &root, "stick", tmpfs(1 << 20), "sdb1", false).unwrap();
    assert_eq!(vfs.stat(&K, &root, "stick/file").err(), Some(Error::NotFound));
    // Whoever holds the old one has what is left of it.
    assert!(vfs.stat(&K, &folder, "file").is_ok());
    assert_eq!(vfs.unmount(&K, &root, "stick"), Ok(()));
    let held = KArc::strong_count(&old);
    drop((file, folder));
    assert!(KArc::strong_count(&old) < held, "the last handle lets go of the filesystem");
}

/// A filesystem holding changes it keeps a while before it writes them,
/// as Btrfs keeps a transaction: its syncs counted.
struct Waiting {
    inner: FsRef,
    syncs: AtomicUsize,
    dirty: AtomicBool,
    syncing: AtomicBool,
}

impl Waiting {
    fn new() -> KArc<Waiting> {
        mem::arc(Waiting {
            inner: tmpfs(1 << 20),
            syncs: AtomicUsize::new(0),
            dirty: AtomicBool::new(true),
            syncing: AtomicBool::new(false),
        })
        .unwrap()
    }
}

impl FileSystem for Waiting {
    fn kind(&self) -> FsKind {
        self.inner.kind()
    }

    fn root(&self) -> NodeRef {
        self.inner.root()
    }

    fn info(&self) -> crate::FsInfo {
        self.inner.info()
    }

    fn sync(&self) -> Result<()> {
        self.syncs.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Relaxed)
    }

    fn is_syncing(&self) -> bool {
        self.syncing.load(Ordering::Relaxed)
    }

    fn is_due(&self) -> bool {
        false
    }
}

#[test]
fn powering_off_syncs_changes_the_writeback_thread_leaves_for_later() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "data", DIR).unwrap();
    let waiting = Waiting::new();
    let fs: FsRef = waiting.clone();
    vfs.mount(&K, &root, "data", fs, "vdb", false).unwrap();
    // The writeback thread leaves what is not due yet.
    vfs.sync_due().unwrap();
    assert_eq!(waiting.syncs.load(Ordering::Relaxed), 0);
    // Powering off writes every change, however new.
    vfs.sync_all().unwrap();
    assert_eq!(waiting.syncs.load(Ordering::Relaxed), 1);
    vfs.unmount(&K, &root, "data").unwrap();
}

#[test]
fn a_mount_is_cut_short_once_its_disk_is_gone_with_changes_it_never_saw() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "stick", DIR).unwrap();
    let waiting = Waiting::new();
    let mount = vfs.mount(&K, &root, "stick", waiting, "sdb1", false).unwrap();
    assert!(!mount.is_cut_short());
    vfs.lose(|source| source == "sdb1");
    assert!(mount.is_cut_short());
}

#[test]
fn a_sync_of_the_root_syncs_every_filesystem_and_of_another_directory_its_own() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "data", DIR).unwrap();
    vfs.make_directory(&K, &root, "etc", DIR).unwrap();
    let waiting = Waiting::new();
    let fs: FsRef = waiting.clone();
    vfs.mount(&K, &root, "data", fs, "vdb", false).unwrap();
    let syncs = || waiting.syncs.load(Ordering::Relaxed);
    let dir = OpenFlags { directory: true, ..OpenFlags::default() };
    // A directory of the root's filesystem, not its root, is that
    // filesystem's alone, as syncfs(2) is.
    let etc = vfs.open(&K, &root, "etc", dir).unwrap();
    vfs.sync_at(&etc).unwrap();
    assert_eq!(syncs(), 0);
    // The mounted filesystem's own root is its own.
    let data = vfs.open(&K, &root, "data", dir).unwrap();
    vfs.sync_at(&data).unwrap();
    assert_eq!(syncs(), 1);
    // The tree's root is every filesystem's, as sync(2) is: mlibc's sync
    // syncs the root, which is memory once Spark mounts the disks.
    vfs.sync_at(&root).unwrap();
    assert_eq!(syncs(), 2);
    drop((etc, data));
    vfs.unmount(&K, &root, "data").unwrap();
}

/// A session sees the folder of the volumes, not the disk that a stick is.
#[test]
fn a_sync_of_a_view_syncs_what_is_mounted_within_its_places_and_nothing_else() {
    let vfs = vfs();
    let root = vfs.root();
    for path in ["volumes", "volumes/stick", "system", "system/boot", "home", "home/old"] {
        vfs.make_directory(&K, &root, path, DIR).unwrap();
    }
    let mount = |path: &str| {
        let waiting = Waiting::new();
        vfs.mount(&K, &root, path, waiting.clone(), "disk", false).unwrap();
        waiting
    };
    let stick = mount("volumes/stick");
    vfs.make_directory(&K, &root, "volumes/stick/image", DIR).unwrap();
    let on_the_stick = mount("volumes/stick/image");
    let boot = mount("system/boot");
    let old = mount("home/old");
    let syncs =
        || [&stick, &on_the_stick, &boot, &old].map(|fs| fs.syncs.swap(0, Ordering::Relaxed));
    let place = |path| {
        vfs.open(&K, &root, path, OpenFlags { directory: true, ..OpenFlags::default() }).unwrap()
    };
    let view = vfs.make_view(&K, 1, 0).unwrap();
    vfs.attach(&view, "volumes", &place("volumes"), &K, RW).unwrap();
    vfs.attach(&view, "also", &place("volumes"), &K, RW).unwrap();
    vfs.sync_at(&view).unwrap();
    assert_eq!(syncs(), [1, 1, 0, 0]);
    // The folder under one of the view's shows what is mounted in it too.
    vfs.attach_under(&view, "", &place("home"), &K, RW).unwrap();
    vfs.sync_at(&view).unwrap();
    assert_eq!(syncs(), [1, 1, 0, 1]);
    // A place that shows some names of a folder counts as the folder.
    let some = vfs.make_view(&K, 1, 0).unwrap();
    vfs.attach_names(&some, "system", &place("system"), &K, RW, &["boot"]).unwrap();
    vfs.sync_at(&some).unwrap();
    assert_eq!(syncs(), [0, 0, 1, 0]);
    // A mount is found though a folder on the way to it has another name.
    vfs.rename(&K, &root, "volumes", &K, &root, "drives").unwrap();
    vfs.sync_at(&view).unwrap();
    assert_eq!(syncs()[..2], [1, 1]);
    // So it is with another folder there that has the old name.
    vfs.make_directory(&K, &root, "volumes", DIR).unwrap();
    vfs.make_directory(&K, &root, "volumes/stick", DIR).unwrap();
    vfs.sync_at(&view).unwrap();
    assert_eq!(syncs()[..2], [1, 1]);
    // What has no changes is left alone, unless a sync is writing them.
    for fs in [&stick, &on_the_stick, &boot, &old] {
        fs.dirty.store(false, Ordering::Relaxed);
    }
    old.syncing.store(true, Ordering::Relaxed);
    vfs.sync_at(&view).unwrap();
    assert_eq!(syncs(), [0, 0, 0, 1]);
    vfs.sync_all().unwrap();
    assert_eq!(syncs(), [0, 0, 0, 1]);
    // Syncing keeps no hold of a mount.
    vfs.unmount(&K, &root, "drives/stick/image").unwrap();
}

/// A filesystem on a disk with one clean page to drop, for which memory
/// runs short as it syncs.
struct Pressed {
    inner: FsRef,
    vfs: std::sync::Weak<Vfs>,
    pages: AtomicUsize,
    dropped_in_sync: AtomicUsize,
}

impl FileSystem for Pressed {
    fn kind(&self) -> FsKind {
        self.inner.kind()
    }

    fn root(&self) -> NodeRef {
        self.inner.root()
    }

    fn info(&self) -> crate::FsInfo {
        self.inner.info()
    }

    fn sync(&self) -> Result<()> {
        let mut wanted = Wanted::new(usize::MAX);
        self.vfs.upgrade().unwrap().shrink(&mut wanted);
        assert!(!wanted.passed_over());
        self.dropped_in_sync.fetch_add(wanted.dropped(), Ordering::Relaxed);
        Ok(())
    }

    fn shrink(&self, wanted: &mut Wanted) {
        wanted.count(self.pages.swap(0, Ordering::Relaxed));
    }
}

#[test]
fn pages_go_while_an_unmount_syncs_and_none_are_looked_for_after_it() {
    let vfs = std::sync::Arc::new(vfs());
    let root = vfs.root();
    let pressed = mem::arc(Pressed {
        inner: tmpfs(1 << 20),
        vfs: std::sync::Arc::downgrade(&vfs),
        pages: AtomicUsize::new(1),
        dropped_in_sync: AtomicUsize::new(0),
    })
    .unwrap();
    for place in ["disk", "again"] {
        vfs.make_directory(&K, &root, place, DIR).unwrap();
        vfs.mount(&K, &root, place, pressed.clone(), "sdb1", false).unwrap();
    }
    let shrinks = |pages| {
        pressed.pages.store(pages, Ordering::Relaxed);
        let mut wanted = Wanted::new(usize::MAX);
        vfs.shrink(&mut wanted);
        wanted.dropped() == pages
    };
    vfs.unmount(&K, &root, "disk").unwrap();
    assert_eq!(pressed.dropped_in_sync.load(Ordering::Relaxed), 1);
    assert!(shrinks(2), "it is still mounted once");
    vfs.unmount(&K, &root, "again").unwrap();
    assert!(!shrinks(2), "it is mounted nowhere");
}

#[test]
fn mounts_join_filesystems() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "mnt", DIR).unwrap();
    vfs.make_directory(&K, &root, "mnt/disk", DIR).unwrap();
    write(&vfs, &root, "mnt/disk/hidden", b"under").unwrap();
    let other = tmpfs(1 << 20);
    let mount = vfs.mount(&K, &root, "mnt/disk", other.clone(), "test", false).unwrap();
    assert_eq!(mount.path(), "mnt/disk");
    // Mounting there again stacks on top, and unmounting takes it off.
    vfs.mount(&K, &root, "mnt/disk", tmpfs(4096), "again", false).unwrap();
    assert_eq!(vfs.unmount(&K, &root, "mnt"), Err(Error::NotFound));
    vfs.unmount(&K, &root, "mnt/disk").unwrap();
    // The mounted filesystem covers what was there.
    assert_eq!(vfs.stat(&K, &root, "mnt/disk/hidden").err(), Some(Error::NotFound));
    write(&vfs, &root, "mnt/disk/new", b"on top").unwrap();
    assert_eq!(read_all(&other.root().lookup("new").unwrap()), b"on top");
    // `..` from the mounted root comes back to the directory above.
    write(&vfs, &root, "mnt/top", b"t").unwrap();
    assert_eq!(vfs.stat(&K, &root, "mnt/disk/../top").unwrap().size, 1);
    // Moving between filesystems is refused; removing a mount point too.
    assert_eq!(vfs.rename(&K, &root, "mnt/disk/new", &K, &root, "mnt/new"), Err(Error::CrossMount));
    assert_eq!(vfs.remove(&K, &root, "mnt/disk"), Err(Error::InUse));
    // A handle on it keeps it mounted.
    let handle = vfs.open(&K, &root, "mnt/disk", OpenFlags::default()).unwrap();
    drop(mount);
    assert_eq!(vfs.unmount(&K, &root, "mnt/disk"), Err(Error::InUse));
    drop(handle);
    assert_eq!(vfs.unmount(&K, &root, "mnt"), Err(Error::NotFound));
    vfs.unmount(&K, &root, "mnt/disk").unwrap();
    assert_eq!(
        read_all(&vfs.open(&K, &root, "mnt/disk/hidden", OpenFlags::default()).unwrap().node),
        b"under"
    );
    let mut count = 0;
    vfs.mounts(|_| count += 1);
    assert_eq!(count, 1);
}

/// Mounts in the tree are counted on each CPU (ADR 0404): an unmount still
/// sees a handle opened on another thread, and a tree dropped with mounts
/// in it, and handles still open on them, frees each with its last
/// reference.
#[test]
fn mounts_counted_on_the_cpus_are_seen_and_freed() {
    let other = tmpfs(1 << 16);
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "mnt", DIR).unwrap();
    drop(vfs.mount(&K, &root, "mnt", other.clone(), "test", false).unwrap());
    let handle = std::thread::scope(|scope| {
        scope.spawn(|| vfs.open(&K, &root, "mnt", OpenFlags::default()).unwrap()).join().unwrap()
    });
    assert_eq!(vfs.unmount(&K, &root, "mnt"), Err(Error::InUse));
    // The mount, and the filesystem, stay while the handle does.
    drop(root);
    drop(vfs);
    assert_eq!(KArc::strong_count(&other), 2);
    std::thread::spawn(move || drop(handle)).join().unwrap();
    assert_eq!(KArc::strong_count(&other), 1);
}

/// A look at a place takes no reference to the mount it stays on, and
/// crosses onto a mount on the way as a walk does.
#[test]
fn a_look_takes_no_reference_to_its_mount() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "mnt", DIR).unwrap();
    write(&vfs, &root, "file", b"f").unwrap();
    let before = MountRef::references(&root.mount);
    let during = vfs.look_at(&K, &root, "file", true, |mount, node| {
        assert_eq!(mount.id, root.mount.id);
        assert_eq!(node.kind(), Kind::File);
        MountRef::references(&root.mount)
    });
    assert_eq!(during, Ok(before));
    vfs.mount(&K, &root, "mnt", tmpfs(1 << 16), "tmpfs", false).unwrap();
    let on = vfs.look_at(&K, &root, "mnt", true, |mount, _| mount.id).unwrap();
    assert_ne!(on, root.mount.id);
    assert_eq!(on, vfs.resolve(&K, &root, "mnt").unwrap().mount.id);
    // `..` takes the walk with a chain, which ends in the same place.
    let back = vfs.look_at(&K, &root, "mnt/../file", true, |mount, _| mount.id);
    assert_eq!(back, Ok(root.mount.id));
}

/// Many mount points on one filesystem share bits of its filter: each
/// must still be crossed, nothing else must be, and unmounting some must
/// leave the others found.
#[test]
fn mount_points_are_found_through_their_filter() {
    let vfs = vfs();
    let root = vfs.root();
    let dirs: Vec<String> = (0..200).map(|i| std::format!("d{i}")).collect();
    let mounted = |i: usize| i.is_multiple_of(3);
    for (i, dir) in dirs.iter().enumerate() {
        vfs.make_directory(&K, &root, dir, DIR).unwrap();
        write(&vfs, &root, &std::format!("{dir}/under"), b"u").unwrap();
        if mounted(i) {
            vfs.mount(&K, &root, dir, tmpfs(1 << 16), "tmpfs", false).unwrap();
        }
    }
    let covered = |vfs: &Vfs, dir: &str| vfs.stat(&K, &root, &std::format!("{dir}/under")).is_err();
    for (i, dir) in dirs.iter().enumerate() {
        assert_eq!(covered(&vfs, dir), mounted(i), "{dir}");
        // The walk with a chain, for `..`, finds the same.
        let around = std::format!("{dir}/../{dir}/under");
        assert_eq!(vfs.stat(&K, &root, &around).is_err(), mounted(i), "{around}");
    }
    // Half the mounts go; the filter must still lead to the rest.
    for (i, dir) in dirs.iter().enumerate() {
        if mounted(i) && i.is_multiple_of(2) {
            vfs.unmount(&K, &root, dir).unwrap();
        }
    }
    for (i, dir) in dirs.iter().enumerate() {
        assert_eq!(covered(&vfs, dir), mounted(i) && i % 2 == 1, "{dir}");
    }
    for (i, dir) in dirs.iter().enumerate() {
        if mounted(i) && i % 2 == 1 {
            assert_eq!(vfs.remove(&K, &root, dir), Err(Error::InUse));
            vfs.unmount(&K, &root, dir).unwrap();
        }
    }
    assert!(dirs.iter().all(|dir| !covered(&vfs, dir)));
}

#[test]
fn renames() {
    let vfs = vfs();
    let root = vfs.root();
    for dir in ["a", "a/b", "c"] {
        vfs.make_directory(&K, &root, dir, DIR).unwrap();
    }
    write(&vfs, &root, "a/f", b"one").unwrap();
    write(&vfs, &root, "c/g", b"two").unwrap();
    vfs.rename(&K, &root, "a/f", &K, &root, "c/f").unwrap();
    assert_eq!(names(&vfs, &vfs.resolve(&K, &root, "c").unwrap()).len(), 2);
    // A file replaces a file.
    vfs.rename(&K, &root, "c/f", &K, &root, "c/g").unwrap();
    assert_eq!(read_all(&vfs.open(&K, &root, "c/g", OpenFlags::default()).unwrap().node), b"one");
    // Within one directory.
    vfs.rename(&K, &root, "c/g", &K, &root, "c/h").unwrap();
    assert_eq!(vfs.stat(&K, &root, "c/g").err(), Some(Error::NotFound));
    // A directory cannot move under itself, nor replace a full one.
    assert_eq!(vfs.rename(&K, &root, "a", &K, &root, "a/b/a"), Err(Error::BadName));
    assert_eq!(vfs.rename(&K, &root, "a", &K, &root, "c"), Err(Error::NotEmpty));
    assert_eq!(vfs.rename(&K, &root, "c/h", &K, &root, "a/b"), Err(Error::IsDirectory));
    vfs.rename(&K, &root, "a/b", &K, &root, "c/b").unwrap();
    assert_eq!(vfs.stat(&K, &root, "c/b").unwrap().kind, Kind::Directory);
    // The moved directory's `..` is its new parent: a loop check still
    // sees it.
    assert_eq!(vfs.rename(&K, &root, "c", &K, &root, "c/b/c"), Err(Error::BadName));
}

/// Lists `dir` one entry at a time, calling `each` with every name.
fn list_one_by_one(vfs: &Vfs, dir: &Location, mut each: impl FnMut(&str)) -> Vec<String> {
    let end = vfs.list_end(dir).unwrap();
    let mut seen = Vec::new();
    let mut cursor = 0;
    loop {
        let mut got = None;
        vfs.list(&K, dir, cursor, end, &mut |next, name, _| {
            got = Some((next, String::from(name)));
            false
        })
        .unwrap();
        match got {
            Some((next, name)) => {
                each(&name);
                seen.push(name);
                cursor = next;
            }
            None => break,
        }
    }
    seen
}

#[test]
fn listing_with_cursors() {
    let vfs = vfs();
    let root = vfs.root();
    for name in ["b", "a", "c", "d"] {
        write(&vfs, &root, name, b"").unwrap();
    }
    // A tmpfs lists its entries in the order they were made.
    assert_eq!(list_one_by_one(&vfs, &root, |_| {}), ["b", "a", "c", "d"]);
    // Renamed in place, an entry keeps its place; replacing one, it takes
    // the place of the one it replaces.
    vfs.rename(&K, &root, "a", &K, &root, "e").unwrap();
    assert_eq!(list_one_by_one(&vfs, &root, |_| {}), ["b", "e", "c", "d"]);
    vfs.rename(&K, &root, "d", &K, &root, "b").unwrap();
    assert_eq!(list_one_by_one(&vfs, &root, |_| {}), ["b", "e", "c"]);
    assert_eq!(vfs.stat(&K, &root, "d").err(), Some(Error::NotFound));
}

#[test]
fn a_listing_ends_although_each_name_it_gives_makes_another() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    let dir = vfs.resolve(&K, &root, "dir").unwrap();
    assert!(list_one_by_one(&vfs, &dir, |_| {}).is_empty());
    for name in ["a", "b", "c"] {
        write(&vfs, &dir, name, b"").unwrap();
    }
    let seen = list_one_by_one(&vfs, &dir, |name| {
        write(&vfs, &dir, &format!("{name}.new"), b"").unwrap();
    });
    assert_eq!(seen, ["a", "b", "c"]);
    // The next listing has them all, and one of a view over the folder
    // ends there too, and then gives the view's own names.
    let all = ["a", "b", "c", "a.new", "b.new", "c.new"];
    assert_eq!(list_one_by_one(&vfs, &dir, |_| {}), all);
    let view = vfs.make_view(&K, 1, 0).unwrap();
    vfs.attach_under(&view, ".", &dir, &K, RW).unwrap();
    vfs.attach_link(&view, "own", "a").unwrap();
    let seen = list_one_by_one(&vfs, &view, |name| {
        write(&vfs, &dir, &format!("{name}.newer"), b"").unwrap();
    });
    assert_eq!(seen, [&all[..], &["own"]].concat());
}

#[test]
fn removing_while_listing_skips_nothing() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "dir", DIR).unwrap();
    let dir = vfs.resolve(&K, &root, "dir").unwrap();
    let names: Vec<String> = (0..50).map(|i| format!("f{i:02}")).collect();
    for name in names.iter().rev() {
        write(&vfs, &dir, name, b"x").unwrap();
    }
    // As `rm -r` does: each entry is removed as soon as it is listed.
    let seen = list_one_by_one(&vfs, &dir, |name| vfs.remove(&K, &dir, name).unwrap());
    assert_eq!(seen.len(), 50);
    vfs.remove(&K, &root, "dir").unwrap();
}

#[test]
fn generated_files_are_snapshots() {
    use core::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = FixedDir::new(1).unwrap();
    let generate: crate::synthetic::Generator = mem::boxed(|text: &mut crate::Text| {
        use core::fmt::Write;
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        write!(text, "count: {n}\n{}", "x".repeat(5000))
    })
    .unwrap();
    dir.add("counter", Generated::make(2, generate).unwrap()).unwrap();
    dir.add("null", mem::arc(Null(3)).unwrap()).unwrap();
    dir.add("zero", mem::arc(Zero(4)).unwrap()).unwrap();
    let fs = SyntheticFs::make(FsKind::Proc, dir.clone()).unwrap();
    let vfs = Vfs::new(fs, "proc").unwrap();
    let root = vfs.root();
    let file = vfs
        .open(&K, &root, "counter", OpenFlags { want: want::READ, ..OpenFlags::default() })
        .unwrap();
    let mut first = [0u8; 9];
    file.node.read(0, &mut SliceMut(&mut first[..])).unwrap();
    let mut again = [0u8; 9];
    file.node.read(0, &mut SliceMut(&mut again[..])).unwrap();
    assert_eq!(first, again, "one handle sees one snapshot");
    assert_eq!(file.node.stat().size, 5009);
    let other = vfs
        .open(&K, &root, "counter", OpenFlags { want: want::READ, ..OpenFlags::default() })
        .unwrap();
    let mut second = [0u8; 9];
    other.node.read(0, &mut SliceMut(&mut second[..])).unwrap();
    assert_ne!(first, second);
    assert_eq!(vfs.open(&K, &root, "new", create()).err(), Some(Error::ReadOnly));
    let reads = OpenFlags { want: want::READ, ..OpenFlags::default() };
    let zero = vfs.open(&K, &root, "zero", reads).unwrap();
    let mut out = [9u8; 300];
    assert_eq!(zero.node.read(0, &mut SliceMut(&mut out[..])).unwrap(), 300);
    assert!(out.iter().all(|&b| b == 0));
    let null = vfs.open(&K, &root, "null", reads).unwrap();
    assert_eq!(null.node.read(0, &mut SliceMut(&mut out[..])).unwrap(), 0);
    assert_eq!(null.node.write(0, &Slice(&out)).unwrap(), 300);
    assert_eq!(names(&vfs, &root).len(), 3);
}

#[test]
fn synthetic_links_lead_to_their_targets() {
    let root = FixedDir::new(1).unwrap();
    let cpu = root.add_dir("cpu", 2).unwrap();
    let policy = cpu.add_dir("cpufreq", 3).unwrap().add_dir("policy0", 4).unwrap();
    let generate: crate::synthetic::Generator =
        mem::boxed(|text: &mut crate::Text| core::fmt::Write::write_str(text, "800000\n")).unwrap();
    policy.add("scaling_min_freq", Generated::make(5, generate).unwrap()).unwrap();
    cpu.add_dir("cpu0", 6)
        .unwrap()
        .add("cpufreq", Link::make(7, "../cpufreq/policy0").unwrap())
        .unwrap();
    let fs = SyntheticFs::make(FsKind::Sys, root.clone()).unwrap();
    let vfs = Vfs::new(fs, "sys").unwrap();
    let top = vfs.root();
    let link = vfs.stat_link(&K, &top, "cpu/cpu0/cpufreq").unwrap();
    assert_eq!((link.kind, link.size), (Kind::Symlink, 18));
    assert_eq!(link_text(&vfs, &top, "cpu/cpu0/cpufreq").unwrap(), "../cpufreq/policy0");
    assert_eq!(vfs.stat(&K, &top, "cpu/cpu0/cpufreq").unwrap().kind, Kind::Directory);
    let file =
        vfs.open(&K, &top, "cpu/cpu0/cpufreq/scaling_min_freq", OpenFlags::default()).unwrap();
    assert_eq!(read_all(&file.node), b"800000\n");
    assert!(
        names(&vfs, &vfs.resolve(&K, &top, "cpu/cpu0").unwrap())
            .contains(&(String::from("cpufreq"), Kind::Symlink))
    );
}

#[test]
fn a_synthetic_filesystem_takes_writes_only_to_files_that_take_them() {
    let root = FixedDir::new(1).unwrap();
    root.add(
        "value",
        Generated::from_fn(2, |text| core::fmt::Write::write_str(text, "1\n")).unwrap(),
    )
    .unwrap();
    root.add("hook", mem::arc(Null(3)).unwrap()).unwrap();
    // What the kernel checks before every write to an open file.
    let writes = OpenFlags { want: want::WRITE, ..OpenFlags::default() };
    let proc = Vfs::new(SyntheticFs::make(FsKind::Proc, root.clone()).unwrap(), "proc").unwrap();
    assert!(proc.root().read_only());
    let hook = proc.open(&K, &proc.root(), "hook", writes).unwrap();
    assert_eq!(hook.writable(), Err(Error::ReadOnly));
    let sys = Vfs::new(SyntheticFs::make(FsKind::Sys, root).unwrap(), "sys").unwrap();
    let top = sys.root();
    assert!(!top.read_only());
    let hook = sys.open(&K, &top, "hook", writes).unwrap();
    assert_eq!(hook.writable(), Ok(()));
    assert_eq!(hook.node.write(0, &Slice(b"x\n")), Ok(2));
    // The rest are read-only themselves, and the tree never changes.
    let value = sys.open(&K, &top, "value", writes).unwrap();
    assert_eq!(value.writable(), Err(Error::ReadOnly));
    let cut = OpenFlags { truncate: true, ..writes };
    assert_eq!(sys.open(&K, &top, "value", cut).err(), Some(Error::ReadOnly));
    assert_eq!(value.node.write(0, &Slice(b"2\n")), Err(Error::ReadOnly));
    assert_eq!(sys.open(&K, &top, "new", create()).err(), Some(Error::ReadOnly));
    assert_eq!(names(&sys, &top).len(), 2);
}

#[test]
fn the_boot_archive_as_a_filesystem() {
    let mut writer = radix_bootfs::write::Writer::new();
    writer.directory("system", 0o755, 1).unwrap();
    writer.directory("system/bin", 0o755, 1).unwrap();
    writer.symlink("system/bin/sh", "spark", 1).unwrap();
    writer.file("system/bin/spark", 0o755, 2, b"\x7fELF spark").unwrap();
    writer.directory("system/settings", 0o755, 1).unwrap();
    writer.file("system/settings/motd", 0o644, 3, b"hello\n").unwrap();
    let bytes: &'static [u8] = writer.finish().leak();
    let fs = BootFs::new(bytes, unpack).unwrap();
    let vfs = Vfs::new(fs, "bootfs").unwrap();
    let root = vfs.root();
    let spark = vfs.open(&K, &root, "system/bin/spark", OpenFlags::default()).unwrap();
    assert_eq!(read_all(&spark.node), b"\x7fELF spark");
    assert_eq!(spark.node.stat().modified, 2_000_000_000);
    let system = vfs.resolve(&K, &root, "system").unwrap();
    assert_eq!(
        names(&vfs, &system),
        [(String::from("bin"), Kind::Directory), (String::from("settings"), Kind::Directory)]
    );
    let bin = vfs.resolve(&K, &root, "system/bin").unwrap();
    assert_eq!(names(&vfs, &bin)[0], (String::from("sh"), Kind::Symlink));
    let sh = vfs.open(&K, &root, "system/bin/sh", OpenFlags::default()).unwrap();
    assert_eq!(read_all(&sh.node), b"\x7fELF spark");
    let link = vfs.stat_link(&K, &root, "system/bin/sh").unwrap();
    assert_eq!((link.kind, link.size), (Kind::Symlink, 5));
    assert_eq!(link_text(&vfs, &root, "system/bin/sh").unwrap(), "spark");
    assert_eq!(vfs.make_link(&K, &root, "system/bin/ls", "x", LINK).err(), Some(Error::ReadOnly));
    assert_eq!(vfs.open(&K, &root, "system/new", create()).err(), Some(Error::ReadOnly));
    assert_eq!(spark.node.write(0, &Slice(b"x")), Err(Error::ReadOnly));
    // Each file is one node, so a tmpfs mounts over a directory of it.
    vfs.mount(&K, &root, "system/settings", tmpfs(1 << 20), "tmpfs", false).unwrap();
    write(&vfs, &root, "system/settings/hostname", b"dukovo").unwrap();
    assert_eq!(vfs.stat(&K, &root, "system/settings/motd").err(), Some(Error::NotFound));
}

/// The boot archive's memory is given away once it ended, so it may end
/// only when nobody can read it any more.
#[test]
fn the_boot_archive_ends_once_nobody_has_a_file_of_it() {
    let (fs, large, _) = packed_file(1, unpack);
    assert!(!BootFs::is_unused(&fs), "a file of it is open");
    drop(large);
    assert!(BootFs::is_unused(&fs));
    let root = fs.root();
    assert!(!BootFs::is_unused(&fs), "its root is a mount's");
    drop(root);
    let other = fs.clone();
    assert!(!BootFs::is_unused(&fs), "it is mounted");
    assert!(!BootFs::end(other), "the other one goes on");
    assert!(BootFs::is_unused(&fs) && BootFs::end(fs));

    // Ended too early, it says so, and the file is never read from again.
    let (fs, large, _) = packed_file(1, unpack);
    assert!(!BootFs::end(fs));
    let mut out = [0; 16];
    assert_eq!(large.read(0, &mut SliceMut(&mut out)), Err(Error::NotFound));
}

/// What the tests pack a piece to in place of a zstd frame: how much is
/// added to each byte's place in the piece to make the byte.
fn unpack(frame: &[u8], out: &mut [u8]) -> crate::Result<()> {
    let &[add] = frame else { return Err(Error::Corrupt) };
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = (i as u8).wrapping_add(add);
    }
    Ok(())
}

/// A boot archive with one packed file, `large`, of `pieces` whole pieces
/// and 1,000 bytes, and its bytes. Every third piece is not packed.
fn packed_archive(pieces: u8) -> (&'static [u8], Vec<u8>) {
    use radix_bootfs::PIECE;
    let mut packer = radix_bootfs::write::Packer::new();
    let mut plain = Vec::new();
    for add in 0..=pieces {
        let mut piece = std::vec![0; if add < pieces { PIECE } else { 1000 }];
        unpack(&[add], &mut piece).unwrap();
        let frame = if add % 3 == 2 { &piece[..] } else { &[add] };
        packer.add(&piece, frame).unwrap();
        plain.extend_from_slice(&piece);
    }
    let mut writer = radix_bootfs::write::Writer::new();
    writer.packed("large", 0o755, 2, &packer).unwrap();
    (writer.finish().leak(), plain)
}

/// The node of the packed file of [`packed_archive`], whose filesystem
/// lives as long as what is returned.
fn packed_file(pieces: u8, unpack: crate::bootfs::Unpack) -> (KArc<BootFs>, NodeRef, Vec<u8>) {
    let (bytes, plain) = packed_archive(pieces);
    let fs = BootFs::new(bytes, unpack).unwrap();
    let node = fs.root().lookup("large").unwrap();
    (fs, node, plain)
}

#[test]
fn a_packed_file_of_the_boot_archive_reads_as_the_file_it_was() {
    const PIECE: usize = radix_bootfs::PIECE;
    let (_fs, node, plain) = packed_file(4, unpack);
    let stat = node.stat();
    assert_eq!((stat.kind, stat.size), (Kind::File, plain.len() as u64));
    let read = |offset: usize, len: usize| {
        let mut out = std::vec![0u8; len];
        let n = node.read(offset as u64, &mut SliceMut(&mut out[..])).unwrap();
        out.truncate(n);
        out
    };
    assert!(read(0, plain.len() + 10) == plain);
    let end = plain.len();
    for (offset, len) in [
        (0, 0),
        (5, 10),
        (PIECE - 3, 7),
        (PIECE, PIECE),
        (PIECE + 1, 2 * PIECE),
        (2 * PIECE - 1, 2),
        (end - 1000, 5000),
        (end - 1, 1),
        (end, 1),
        (end + PIECE, 1),
    ] {
        let want = &plain[offset.min(end)..(offset + len).min(end)];
        assert!(read(offset, len) == want, "{len} bytes from {offset}");
    }
    let mut byte = [0u8; 1];
    assert_eq!(node.read(u64::MAX, &mut SliceMut(&mut byte[..])), Ok(0));
}

#[test]
fn a_piece_is_unpacked_once_while_it_is_wanted() {
    static UNPACKED: AtomicUsize = AtomicUsize::new(0);
    fn counted(frame: &[u8], out: &mut [u8]) -> crate::Result<()> {
        UNPACKED.fetch_add(1, Ordering::Relaxed);
        unpack(frame, out)
    }
    const PIECE: usize = radix_bootfs::PIECE;
    let (_fs, node, plain) = packed_file(60, counted);
    let page = |at: usize| {
        let mut out = [0u8; 4096];
        assert_eq!(node.read(at as u64, &mut SliceMut(&mut out[..])), Ok(4096));
        assert!(out == plain[at..at + 4096], "the page at {at}");
    };
    // Page by page, as faults read a program, by many threads at once.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| (0..2 * PIECE).step_by(4096).for_each(page));
        }
    });
    assert_eq!(UNPACKED.load(Ordering::Relaxed), 2);
    // The first piece, wanted again and again, stays while the others come
    // and go; the second, the longest not wanted, goes.
    for index in (3..60).filter(|index| index % 3 != 2) {
        page(index * PIECE);
        page(0);
    }
    let before = UNPACKED.load(Ordering::Relaxed);
    assert_eq!(before, 2 + 38);
    page(0);
    assert_eq!(UNPACKED.load(Ordering::Relaxed), before);
    page(PIECE);
    assert_eq!(UNPACKED.load(Ordering::Relaxed), before + 1);
}

#[test]
fn a_piece_that_does_not_unpack_fails_the_read_and_is_tried_again() {
    static FAILS: AtomicBool = AtomicBool::new(true);
    fn fails(frame: &[u8], out: &mut [u8]) -> crate::Result<()> {
        if FAILS.load(Ordering::Relaxed) { Err(Error::Io) } else { unpack(frame, out) }
    }
    let (_fs, node, plain) = packed_file(1, fails);
    let mut out = [0u8; 100];
    assert_eq!(node.read(0, &mut SliceMut(&mut out[..])), Err(Error::Io));
    FAILS.store(false, Ordering::Relaxed);
    assert_eq!(node.read(0, &mut SliceMut(&mut out[..])), Ok(100));
    assert_eq!(out, plain[..100]);
}

#[test]
fn boot_archive_lookups_find_every_entry() {
    let mut writer = radix_bootfs::write::Writer::new();
    writer.directory("bin", 0o755, 1).unwrap();
    let programs: Vec<String> = (0..300).map(|i| format!("p{i:03}")).collect();
    for name in &programs {
        writer.file(&format!("bin/{name}"), 0o755, 1, name.as_bytes()).unwrap();
    }
    // After everything in "bin", in the archive's order of names.
    writer.directory("bin-extra", 0o755, 1).unwrap();
    writer.file("bin-extra/x", 0o644, 1, b"x").unwrap();
    writer.directory("etc", 0o755, 1).unwrap();
    writer.directory("etc/a", 0o755, 1).unwrap();
    writer.file("etc/a/b", 0o644, 1, b"b").unwrap();
    writer.file("etc/c", 0o644, 1, b"c").unwrap();
    let bytes: &'static [u8] = writer.finish().leak();
    let vfs = Vfs::new(BootFs::new(bytes, unpack).unwrap(), "bootfs").unwrap();
    let root = vfs.root();
    for name in &programs {
        let file = vfs.open(&K, &root, &format!("bin/{name}"), OpenFlags::default()).unwrap();
        assert_eq!(read_all(&file.node), name.as_bytes());
        // Nothing in the archive changes, so its programs' pages are
        // shared by every process that maps them (ADR 0563).
        assert!(file.node.read_only());
    }
    for missing in ["bin/p300", "bin/a", "bin/zzz", "bin-extra/y", "etc/a/c", "nothing"] {
        assert_eq!(vfs.stat(&K, &root, missing).err(), Some(Error::NotFound), "{missing}");
    }
    assert_eq!(vfs.stat(&K, &root, "bin/p000/x").err(), Some(Error::NotDirectory));
    let open = |path| read_all(&vfs.open(&K, &root, path, OpenFlags::default()).unwrap().node);
    assert_eq!(open("bin-extra/x"), b"x");
    assert_eq!(open("etc/a/b"), b"b");
    assert_eq!(open("etc/c"), b"c");
    let listed = |path| names(&vfs, &vfs.resolve(&K, &root, path).unwrap());
    let in_root: Vec<String> = names(&vfs, &root).into_iter().map(|(name, _)| name).collect();
    assert_eq!(in_root, ["bin", "bin-extra", "etc"]);
    let in_bin: Vec<String> = listed("bin").into_iter().map(|(name, _)| name).collect();
    assert_eq!(in_bin, programs);
    assert_eq!(
        listed("etc"),
        [(String::from("a"), Kind::Directory), (String::from("c"), Kind::File)]
    );
}

/// A disk for one file: page-sized blocks in a map, with the cache's
/// calls recorded.
#[derive(Default)]
struct FakeDisk {
    pages: StdMutex<BTreeMap<u64, Vec<u8>>>,
    reserved: StdMutex<u64>,
    limit: u64,
    /// The largest size a file may have, if not 0.
    max: u64,
    /// Whether zeroing fails, as a disk error would make it.
    zero_fails: bool,
}

impl Backing for FakeDisk {
    fn persistent(&self) -> bool {
        true
    }

    fn read_page(&self, index: u64, page: &mut radix_block::Page, len: usize) -> Result<()> {
        let pages = self.pages.lock().unwrap();
        match pages.get(&index) {
            Some(data) => page.bytes_mut()[..len].copy_from_slice(&data[..len]),
            // Never written: the disk holds garbage there.
            None => page.bytes_mut()[..len].fill(0xee),
        }
        Ok(())
    }

    fn write_page(&self, index: u64, page: &radix_block::Page, len: usize) -> Result<()> {
        let mut data = std::vec![0xeeu8; 4096];
        data[..len].copy_from_slice(&page.bytes()[..len]);
        self.pages.lock().unwrap().insert(index, data);
        Ok(())
    }

    fn reserve(&self, size: u64) -> Result<()> {
        if size > self.limit {
            return Err(Error::NoSpace);
        }
        let mut reserved = self.reserved.lock().unwrap();
        *reserved = (*reserved).max(size);
        Ok(())
    }

    fn zero(&self, from: u64, to: u64) -> Result<()> {
        if self.zero_fails {
            return Err(Error::Io);
        }
        let mut pages = self.pages.lock().unwrap();
        for index in from / 4096..to / 4096 {
            pages.insert(index, std::vec![0; 4096]);
        }
        Ok(())
    }

    fn truncate(&self, size: u64) -> Result<()> {
        *self.reserved.lock().unwrap() = size;
        // Data past the end is garbage on the disk afterwards.
        let mut pages = self.pages.lock().unwrap();
        pages.retain(|&index, _| index * 4096 < size);
        Ok(())
    }

    fn max_size(&self) -> u64 {
        if self.max == 0 { u64::MAX / 2 } else { self.max }
    }
}

#[test]
fn a_write_past_the_largest_size_writes_what_fits() {
    // As on Linux: a short write up to the limit, then EFBIG at it.
    let disk = FakeDisk { limit: 1 << 20, max: 10_000, ..FakeDisk::default() };
    let cache = FileCache::new(0, 0);
    assert_eq!(cache.write(9_000, &Slice(&[7; 3000]), &disk), Ok(1000));
    assert_eq!(cache.size(), 10_000);
    assert_eq!(*disk.reserved.lock().unwrap(), 10_000);
    assert_eq!(cache.write(10_000, &Slice(b"x"), &disk), Err(Error::TooBig));
    assert_eq!(cache.write(APPEND, &Slice(b"x"), &disk), Err(Error::TooBig));
    assert_eq!(cache.write(20_000, &Slice(b""), &disk), Ok(0));
    assert_eq!(cache.write(u64::MAX - 1, &Slice(b"xy"), &disk), Err(Error::TooBig));
}

#[test]
fn a_gap_that_cannot_be_zeroed_gives_its_room_back() {
    let disk = FakeDisk { limit: 1 << 20, zero_fails: true, ..FakeDisk::default() };
    let cache = FileCache::new(0, 0);
    assert_eq!(cache.write(100_000, &Slice(b"x"), &disk), Err(Error::Io));
    assert_eq!(*disk.reserved.lock().unwrap(), 0);
    assert_eq!(cache.size(), 0);
}

/// A disk for one file whose page `i` holds the byte `i` throughout, read
/// in runs of at most `most` pages, with the runs asked for recorded.
struct RunDisk {
    most: usize,
    /// A page that cannot be read.
    bad: Option<u64>,
    runs: StdMutex<Vec<(u64, usize)>>,
}

impl Backing for RunDisk {
    fn persistent(&self) -> bool {
        true
    }

    fn read_page(&self, index: u64, page: &mut radix_block::Page, len: usize) -> Result<()> {
        page.bytes_mut()[..len].fill(index as u8);
        Ok(())
    }

    fn read_run(
        &self,
        index: u64,
        pages: &mut [mem::CachePage],
        size: u64,
        _more: &mut dyn FnMut(u64, &[u8]) -> bool,
    ) -> Result<usize> {
        self.runs.lock().unwrap().push((index, pages.len()));
        let n = pages.len().min(self.most);
        if self.bad.is_some_and(|bad| (index..index + n as u64).contains(&bad)) {
            return Err(Error::Io);
        }
        for (at, page) in (index..).zip(&mut pages[..n]) {
            let len = size.saturating_sub(at * 4096).min(4096) as usize;
            page.bytes_mut().fill(0);
            self.read_page(at, page, len)?;
        }
        Ok(n)
    }

    fn run_pages(&self) -> usize {
        usize::MAX
    }

    fn reserve(&self, _: u64) -> Result<()> {
        Ok(())
    }

    fn truncate(&self, _: u64) -> Result<()> {
        Ok(())
    }
}

/// Reads `len` bytes at `offset` through `cache` and checks them against
/// [`RunDisk`]'s pattern; returns the runs the read asked for.
fn read_runs(cache: &FileCache, disk: &RunDisk, offset: u64, len: usize) -> Vec<(u64, usize)> {
    let mut out = std::vec![0xaau8; len];
    let read = cache.read(offset, &mut SliceMut(&mut out[..]), disk).unwrap();
    let end = (offset + len as u64).min(cache.size());
    assert_eq!(read as u64, end.saturating_sub(offset));
    for (at, byte) in (offset..end).zip(&out) {
        assert_eq!(*byte, (at / 4096) as u8, "byte {at}");
    }
    core::mem::take(&mut *disk.runs.lock().unwrap())
}

/// A file whose reader finds memory short, for [`crate::set_room`], which
/// the tests of one process share: each test's thread has its own.
struct Crowded {
    cache: FileCache,
    /// The pages read since room was last made.
    read: Cell<usize>,
    /// How many of them memory takes.
    most: usize,
    /// How many times room was made.
    made: Cell<usize>,
}

std::thread_local! {
    static CROWDED: RefCell<Option<Rc<Crowded>>> = const { RefCell::new(None) };
}

impl Crowded {
    /// A file of `pages` pages, page `i` of which holds the byte `i`
    /// throughout, read on this thread while memory takes `most` of them.
    fn new(pages: u64, most: usize) -> Rc<Crowded> {
        crate::set_room(crate::Room {
            due: || {
                CROWDED.with_borrow(|it| it.as_ref().is_some_and(|it| it.read.get() >= it.most))
            },
            make: || {
                let it = CROWDED.with_borrow(Clone::clone).unwrap();
                it.made.set(it.made.get() + 1);
                let mut wanted = Wanted::new(usize::MAX);
                it.cache.shrink(&mut wanted, &*it);
                assert!(!wanted.passed_over(), "the reader holds its cache as it waits");
                assert_eq!(wanted.dropped(), it.read.take());
            },
        });
        let cache = FileCache::new(pages * 4096, 0);
        let it = Rc::new(Crowded { cache, read: Cell::new(0), most, made: Cell::new(0) });
        CROWDED.set(Some(it.clone()));
        it
    }

    /// Reads the whole file with one call, and checks it.
    fn read_all(&self) {
        let mut out = std::vec![0xaau8; self.cache.size() as usize];
        assert_eq!(self.cache.read(0, &mut SliceMut(&mut out[..]), self), Ok(out.len()));
        assert!(out.iter().enumerate().all(|(at, &byte)| byte == (at / 4096) as u8));
    }
}

impl Backing for Crowded {
    fn persistent(&self) -> bool {
        true
    }

    fn read_page(&self, index: u64, page: &mut radix_block::Page, len: usize) -> Result<()> {
        self.read.set(self.read.get() + 1);
        page.bytes_mut()[..len].fill(index as u8);
        Ok(())
    }

    fn reserve(&self, _: u64) -> Result<()> {
        Ok(())
    }

    fn truncate(&self, _: u64) -> Result<()> {
        Ok(())
    }
}

#[test]
fn a_read_of_a_file_larger_than_memory_lets_the_files_own_pages_go() {
    let file = Crowded::new(64, 8);
    file.read_all();
    assert_eq!(file.made.get(), 7, "each 8 pages but the last made room for the next");
    assert_eq!(file.cache.pages(), 8);
}

#[test]
fn a_read_goes_on_a_page_at_a_time_when_no_room_is_to_be_had() {
    let file = Crowded::new(16, 0);
    file.read_all();
    assert_eq!(file.made.get(), 16);
}

#[test]
fn reads_go_to_the_disk_in_runs_and_read_ahead_when_sequential() {
    use crate::cache::{READ_AHEAD, READ_RUN};
    let disk = RunDisk { bad: None, most: usize::MAX, runs: StdMutex::new(Vec::new()) };
    // 1200 pages, the last one short.
    let size = 1200 * 4096 - 100;
    let cache = FileCache::new(size, 0);
    let piece = 128 << 10;
    // The start of the file: the read's 32 pages and three times as many.
    assert_eq!(read_runs(&cache, &disk, 0, piece), [(0, 4 * 32)]);
    // Cached already.
    assert_eq!(read_runs(&cache, &disk, piece as u64, piece), []);
    // On from 128 cached pages: the read's 32 and 128 more.
    assert_eq!(read_runs(&cache, &disk, 4 * piece as u64, piece), [(128, 32 + 128)]);
    // A small read at the start reads READ_AHEAD more.
    let small = FileCache::new(size, 0);
    assert_eq!(read_runs(&small, &disk, 0, 100), [(0, 1 + READ_AHEAD)]);
    // Elsewhere, no read ahead: the page read alone.
    assert_eq!(read_runs(&cache, &disk, 300 * 4096 + 7, 10), [(300, 1)]);
    // A run stops at a cached page, and goes on after it with read ahead.
    assert_eq!(read_runs(&cache, &disk, 290 * 4096, 20 * 4096), [(290, 10), (301, 9 + READ_AHEAD)]);
    // At most READ_RUN pages a run.
    assert_eq!(read_runs(&cache, &disk, 400 * 4096, 2 << 20), [(400, READ_RUN), (656, READ_RUN)]);
    // None past the end.
    assert_eq!(read_runs(&cache, &disk, 1100 * 4096, 1 << 20), [(1100, 100)]);
}

#[test]
fn a_page_that_cannot_be_read_takes_none_beside_it_along() {
    let disk = RunDisk { bad: Some(9), most: usize::MAX, runs: StdMutex::new(Vec::new()) };
    let cache = FileCache::new(64 * 4096, 0);
    // The read's pages come though one that was read ahead cannot, and the
    // bad one is not asked for again before the read comes near it.
    let runs = read_runs(&cache, &disk, 0, 8 * 4096);
    assert_eq!(runs, [(0, 40), (0, 10), (0, 3), (3, 3), (6, 3)]);
    // Those after it come too.
    let mut out = [0; 4096];
    assert_eq!(cache.read(9 * 4096, &mut SliceMut(&mut out[..]), &disk), Err(Error::Io));
    disk.runs.lock().unwrap().clear();
    assert_eq!(read_runs(&cache, &disk, 10 * 4096, 4096), [(10, 1)]);
}

#[test]
fn a_run_read_short_keeps_what_was_read() {
    let disk = RunDisk { bad: None, most: 3, runs: StdMutex::new(Vec::new()) };
    let cache = FileCache::new(20 * 4096, 0);
    assert_eq!(read_runs(&cache, &disk, 0, 8 * 4096), [(0, 20), (3, 17), (6, 14)]);
    // Pages 0 to 8 are cached; reads past them go on from there.
    assert_eq!(read_runs(&cache, &disk, 0, 9 * 4096), []);
}

/// Which pages of a program's buffer of `len` bytes are there, `skew`
/// bytes into its first page: page `i` if bit `i % 64` of `mask` is set.
fn pages_made(len: usize, skew: usize, mask: u64) -> Vec<bool> {
    (0..(skew + len).div_ceil(4096).max(1)).map(|i| mask & (1 << (i % 64)) != 0).collect()
}

/// A buffer of a program's memory to write from, starting `skew` bytes
/// into a page, whose missing pages a copy stops at, having copied what
/// lay before, as a copy that faults partway does; `fault_in` makes them,
/// unless the buffer is bad.
struct LazyIn<'a> {
    data: &'a [u8],
    skew: usize,
    made: std::cell::RefCell<Vec<bool>>,
    bad: bool,
}

impl crate::In for LazyIn<'_> {
    fn len(&self) -> usize {
        self.data.len()
    }

    fn get(&self, _: usize, _: &mut [u8]) -> Result<()> {
        panic!("a copy under the cache's lock waited for a page");
    }

    fn get_now(&self, at: usize, out: &mut [u8]) -> Result<bool> {
        let made = self.made.borrow();
        for (i, byte) in out.iter_mut().enumerate() {
            if !made[(self.skew + at + i) / 4096] {
                return Ok(false);
            }
            *byte = self.data[at + i];
        }
        Ok(true)
    }

    fn fault_in(&self, at: usize, len: usize) -> Result<()> {
        if self.bad {
            return Err(Error::BadAddress);
        }
        let (start, end) = (self.skew + at, self.skew + at + len);
        self.made.borrow_mut()[start / 4096..end.div_ceil(4096)].fill(true);
        Ok(())
    }
}

/// [`LazyIn`] the other way: a buffer of a program's memory to read into.
struct LazyOut {
    bytes: Vec<u8>,
    skew: usize,
    made: Vec<bool>,
}

impl crate::Out for LazyOut {
    fn len(&self) -> usize {
        self.bytes.len()
    }

    fn put(&mut self, _: usize, _: &[u8]) -> Result<()> {
        panic!("a copy under the cache's lock waited for a page");
    }

    fn put_now(&mut self, at: usize, bytes: &[u8]) -> Result<bool> {
        for (i, &byte) in bytes.iter().enumerate() {
            if !self.made[(self.skew + at + i) / 4096] {
                return Ok(false);
            }
            self.bytes[at + i] = byte;
        }
        Ok(true)
    }

    fn fault_in(&mut self, at: usize, len: usize) -> Result<()> {
        let (start, end) = (self.skew + at, self.skew + at + len);
        self.made[start / 4096..end.div_ceil(4096)].fill(true);
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum FileOp {
    /// Data at an offset, from a buffer with the pages a mask says,
    /// starting where in a page its low 12 bits say.
    Write(u64, Vec<u8>, u64),
    Read(u64, usize, u64),
    SetSize(u64),
    Sync,
    Shrink,
}

proptest! {
    /// A file's cache over a disk whose unwritten blocks hold garbage
    /// matches a plain vector, whatever is synced or dropped when, and
    /// whichever pages of the programs' buffers are not there yet.
    #[test]
    fn file_cache_matches_a_model(ops in proptest::collection::vec(prop_oneof![
        4 => (0u64..40_000, proptest::collection::vec(any::<u8>(), 0..9000), any::<u64>())
            .prop_map(|(o, d, m)| FileOp::Write(o, d, m)),
        3 => (0u64..45_000, 0usize..10_000, any::<u64>()).prop_map(|(o, l, m)| FileOp::Read(o, l, m)),
        2 => (0u64..45_000).prop_map(FileOp::SetSize),
        1 => Just(FileOp::Sync),
        1 => Just(FileOp::Shrink),
    ], 1..50)) {
        let disk = FakeDisk { limit: 50_000, ..FakeDisk::default() };
        let cache = FileCache::new(0, 0);
        let mut model: Vec<u8> = Vec::new();
        for op in ops {
            match op {
                FileOp::Write(offset, data, mask) => {
                    let end = offset as usize + data.len();
                    let skew = (mask & 0xfff) as usize;
                    let made = std::cell::RefCell::new(pages_made(data.len(), skew, mask >> 12));
                    let buffer = LazyIn { data: &data, skew, made, bad: false };
                    let result = cache.write(offset, &buffer, &disk);
                    if data.is_empty() {
                        prop_assert_eq!(result, Ok(0));
                    } else if end as u64 > disk.limit {
                        prop_assert_eq!(result, Err(Error::NoSpace));
                    } else {
                        prop_assert_eq!(result, Ok(data.len()));
                        if model.len() < end {
                            model.resize(end, 0);
                        }
                        model[offset as usize..end].copy_from_slice(&data);
                    }
                }
                FileOp::Read(offset, len, mask) => {
                    let skew = (mask & 0xfff) as usize;
                    let made = pages_made(len, skew, mask >> 12);
                    let mut out = LazyOut { bytes: std::vec![0u8; len], skew, made };
                    let n = cache.read(offset, &mut out, &disk).unwrap();
                    let start = (offset as usize).min(model.len());
                    let end = (offset as usize + len).min(model.len());
                    prop_assert_eq!(&out.bytes[..n], &model[start..end]);
                }
                FileOp::SetSize(size) => {
                    let result = cache.set_size(size, &disk);
                    if size > disk.limit {
                        prop_assert_eq!(result, Err(Error::NoSpace));
                    } else {
                        prop_assert_eq!(result, Ok(()));
                        model.resize(size as usize, 0);
                    }
                }
                FileOp::Sync => {
                    cache.sync(&disk).unwrap();
                    prop_assert!(!cache.is_dirty());
                }
                FileOp::Shrink => {
                    cache.shrink(&mut Wanted::new(usize::MAX), &disk);
                }
            }
            prop_assert_eq!(cache.size(), model.len() as u64);
            // Every dirty page of a file on a disk counts toward the
            // writers' limit, and no other.
            prop_assert_eq!(cache.counted_pages(), cache.dirty_pages());
        }
        // After a sync and dropping every page, the disk alone has it.
        cache.sync(&disk).unwrap();
        cache.shrink(&mut Wanted::new(usize::MAX), &disk);
        prop_assert_eq!(cache.pages(), 0);
        let mut out = std::vec![0u8; model.len()];
        let n = cache.read(0, &mut SliceMut(&mut out[..]), &disk).unwrap();
        prop_assert_eq!(n, model.len());
        prop_assert_eq!(out, model);
    }
}

/// The pages of files on disks that wait to be written count toward the
/// limit writers are held to, until they are written or gone; a tmpfs
/// file's, which have nowhere to go, never do.
#[test]
fn dirty_pages_of_files_on_disks_are_counted_until_written() {
    let disk = FakeDisk { limit: 1 << 20, ..FakeDisk::default() };
    let cache = FileCache::new(0, 0);
    let data = std::vec![1u8; 5 * 4096];
    assert_eq!(cache.write(0, &Slice(&data), &disk), Ok(data.len()));
    assert_eq!(cache.counted_pages(), 5);
    // Other tests' files count too, but never less than this one's.
    assert!(crate::cache::dirty_pages() >= 5);
    // Rewriting a dirty page counts it once.
    assert_eq!(cache.write(4096, &Slice(&data[..100]), &disk), Ok(100));
    assert_eq!(cache.counted_pages(), 5);
    // Cutting the file takes its dirty pages past the end out.
    cache.set_size(2 * 4096, &disk).unwrap();
    assert_eq!(cache.counted_pages(), 2);
    cache.sync(&disk).unwrap();
    assert_eq!(cache.counted_pages(), 0);

    let tmpfs = FileCache::new(0, 0);
    assert_eq!(tmpfs.write(0, &Slice(&data), &Memory), Ok(data.len()));
    assert_eq!(tmpfs.dirty_pages(), 5);
    assert_eq!(tmpfs.counted_pages(), 0);
}

/// What a filesystem holds beside the pages of files counts from when it is
/// added until it is written, or until its list goes.
#[test]
fn what_filesystems_hold_beside_pages_is_counted_until_it_goes() {
    use crate::unwritten::{Held, held_pages, pages};
    const MANY: usize = 1 << 40;
    // Other tests' filesystems count too, but never this much.
    let mut held = Held::new();
    held.add(MANY);
    held.add(MANY);
    assert_eq!(held.bytes(), 2 * MANY);
    assert!(held_pages() >= 2 * MANY / 4096 && pages() >= held_pages());
    held.less(MANY);
    let taken = held.take();
    assert_eq!((held.bytes(), taken.bytes()), (0, MANY));
    let left = held_pages();
    assert!((MANY / 4096..2 * MANY / 4096).contains(&left), "taken out, it still counts");
    // Nothing takes out more than there is.
    held.less(MANY);
    assert!(held_pages() >= MANY / 4096);
    drop(taken);
    assert!(held_pages() < MANY / 4096);
}

/// What was forgotten is read from the disk again, and what the disk does
/// not have is not forgotten.
#[test]
fn a_file_whose_pages_were_forgotten_is_read_from_the_disk() {
    let disk = FakeDisk { limit: 1 << 20, ..FakeDisk::default() };
    let cache = FileCache::new(0, 0);
    let data = std::vec![7u8; 3 * 4096];
    assert_eq!(cache.write(0, &Slice(&data), &disk), Ok(data.len()));
    cache.sync(&disk).unwrap();
    assert_eq!(cache.write(4096, &Slice(&[9]), &disk), Ok(1));
    cache.forget(&disk);
    assert_eq!((cache.pages(), cache.dirty_pages()), (1, 1));
    cache.sync(&disk).unwrap();
    cache.forget(&disk);
    assert_eq!(cache.pages(), 0);
    let mut out = std::vec![0u8; data.len()];
    assert_eq!(cache.read(0, &mut SliceMut(&mut out[..]), &disk), Ok(data.len()));
    assert_eq!((out[4095], out[4096], out[4097]), (7, 9, 7));

    let tmpfs = FileCache::new(0, 0);
    assert_eq!(tmpfs.write(0, &Slice(&data), &Memory), Ok(data.len()));
    tmpfs.forget(&Memory);
    assert_eq!(tmpfs.pages(), 3);
}

/// A write from a bad buffer, one whose pages cannot be made, keeps what
/// it wrote before it, makes up none of the file's other bytes, cached or
/// on the disk, and leaves zeros past the file's end.
#[test]
fn a_write_from_a_bad_buffer_makes_up_nothing() {
    let disk = FakeDisk { limit: 1 << 20, ..FakeDisk::default() };
    let cache = FileCache::new(0, 0);
    let old: Vec<u8> = (0..3 * 4096 - 50).map(|i| (i % 251) as u8).collect();
    assert_eq!(cache.write(0, &Slice(&old), &disk), Ok(old.len()));
    cache.sync(&disk).unwrap();
    cache.shrink(&mut Wanted::new(usize::MAX), &disk);
    let bad = |skew, made: Vec<bool>, data| LazyIn {
        data,
        skew,
        made: std::cell::RefCell::new(made),
        bad: true,
    };
    // Whole pages over the file, the second not there: the first is
    // written, and the second, not read from the disk, is not made up.
    let new = std::vec![7u8; 2 * 4096 + 200];
    assert_eq!(cache.write(0, &bad(0, std::vec![true, false, false], &new), &disk), Ok(4096));
    // Over the file's end, from a buffer whose second page is not there:
    // the copy stops 50 bytes in, past the end, and those bytes go.
    let at = 2 * 4096 + 4000;
    let result = cache.write(at, &bad(4096 - 50, std::vec![true, false, false], &new), &disk);
    assert_eq!(result, Err(Error::BadAddress));
    assert_eq!(cache.size(), old.len() as u64);
    // Past the end, from a buffer with no page at all: nothing is written,
    // and the file keeps its length and gives back the room reserved.
    let past = old.len() as u64 + 2 * 4096 + 7;
    assert_eq!(
        cache.write(past, &bad(0, std::vec![false; 3], &new), &disk),
        Err(Error::BadAddress)
    );
    assert_eq!(cache.size(), old.len() as u64);
    assert_eq!(*disk.reserved.lock().unwrap(), old.len() as u64);
    let mut expected = old.clone();
    expected[..4096].fill(7);
    // What the copy did get to inside the file is there.
    expected[at as usize..].fill(7);
    let mut out = std::vec![0u8; 4 * 4096];
    let n = cache.read(0, &mut SliceMut(&mut out[..]), &disk).unwrap();
    assert_eq!(&out[..n], &expected[..]);
    // Growing the file shows zeros past the old end, in the cache and on
    // the disk.
    cache.set_size(old.len() as u64 + 50, &disk).unwrap();
    let n = cache.read(0, &mut SliceMut(&mut out[..]), &disk).unwrap();
    assert_eq!(&out[old.len()..n], &[0u8; 50][..]);
    cache.sync(&disk).unwrap();
    cache.shrink(&mut Wanted::new(usize::MAX), &disk);
    let n = cache.read(0, &mut SliceMut(&mut out[..]), &disk).unwrap();
    assert_eq!(&out[..old.len()], &expected[..]);
    assert_eq!(&out[old.len()..n], &[0u8; 50][..]);
    // Without a disk the cache's pages are the file, so the bytes the copy
    // left past the end are what growing it would show, unless zeroed.
    let memory = Memory;
    let cache = FileCache::new(0, 0);
    assert_eq!(cache.write(0, &Slice(&old), &memory), Ok(old.len()));
    let result = cache.write(at, &bad(4096 - 50, std::vec![true, false, false], &new), &memory);
    assert_eq!(result, Err(Error::BadAddress));
    cache.set_size(old.len() as u64 + 50, &memory).unwrap();
    let n = cache.read(0, &mut SliceMut(&mut out[..]), &memory).unwrap();
    assert_eq!(&out[..at as usize], &old[..at as usize]);
    assert_eq!(&out[old.len()..n], &[0u8; 50][..]);
}

/// A file with no disk below its cache, as tmpfs's are.
struct Memory;

impl Backing for Memory {
    fn persistent(&self) -> bool {
        false
    }

    fn reserve(&self, _: u64) -> Result<()> {
        Ok(())
    }

    fn truncate(&self, _: u64) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum TreeOp {
    MakeDir(u8, u8),
    Write(u8, u8, u8),
    Remove(u8, u8),
    Rename(u8, u8, u8, u8),
    RenameNew(u8, u8, u8, u8),
}

proptest! {
    /// tmpfs against a model of directories and files: every operation
    /// succeeds or fails as the model says, and the trees match.
    #[test]
    fn tmpfs_matches_a_model(ops in proptest::collection::vec(prop_oneof![
        (0u8..4, 0u8..4).prop_map(|(d, n)| TreeOp::MakeDir(d, n)),
        (0u8..4, 0u8..4, any::<u8>()).prop_map(|(d, n, b)| TreeOp::Write(d, n, b)),
        (0u8..4, 0u8..4).prop_map(|(d, n)| TreeOp::Remove(d, n)),
        (0u8..4, 0u8..4, 0u8..4, 0u8..4).prop_map(|(a, b, c, d)| TreeOp::Rename(a, b, c, d)),
        (0u8..4, 0u8..4, 0u8..4, 0u8..4).prop_map(|(a, b, c, d)| TreeOp::RenameNew(a, b, c, d)),
    ], 1..80)) {
        // Directories "", "d1", "d2", "d3" may exist at the top; names
        // n0..n3 in each. The model maps a path to None (a directory) or
        // Some(byte) (a one-byte file).
        let vfs = vfs();
        let root = vfs.root();
        let mut model: BTreeMap<String, Option<u8>> = BTreeMap::new();
        let dir = |d: u8| if d == 0 { String::new() } else { std::format!("n{d}") };
        let path = |d: u8, n: u8| if d == 0 { std::format!("n{n}") } else { std::format!("n{d}/n{n}") };
        let parent_ok = |model: &BTreeMap<String, Option<u8>>, d: u8| {
            d == 0 || model.get(&dir(d)) == Some(&None)
        };
        for op in ops {
            match op {
                TreeOp::MakeDir(d, n) => {
                    let p = path(d, n);
                    let expected = if parent_ok(&model, d) && !model.contains_key(&p) { Ok(()) } else { Err(()) };
                    let got = vfs.make_directory(&K, &root, &p, DIR).map_err(|_| ());
                    prop_assert_eq!(got, expected);
                    if got.is_ok() {
                        model.insert(p, None);
                    }
                }
                TreeOp::Write(d, n, byte) => {
                    let p = path(d, n);
                    let ok = parent_ok(&model, d) && model.get(&p) != Some(&None);
                    let got = write(&vfs, &root, &p, &[byte]).is_ok();
                    prop_assert_eq!(got, ok);
                    if ok {
                        model.insert(p, Some(byte));
                    }
                }
                TreeOp::Remove(d, n) => {
                    let p = path(d, n);
                    let prefix = std::format!("{p}/");
                    let ok = model.contains_key(&p) && !model.keys().any(|k| k.starts_with(&prefix));
                    let got = vfs.remove(&K, &root, &p).is_ok();
                    prop_assert_eq!(got, ok);
                    if ok {
                        model.remove(&p);
                    }
                }
                TreeOp::Rename(a, b, c, d) | TreeOp::RenameNew(a, b, c, d) => {
                    let (from, to) = (path(a, b), path(c, d));
                    let replace = matches!(op, TreeOp::Rename(..));
                    let got = if replace {
                        vfs.rename(&K, &root, &from, &K, &root, &to)
                    } else {
                        vfs.rename_new(&K, &root, &from, &K, &root, &to)
                    };
                    if !replace && model.contains_key(&from) && model.contains_key(&to) {
                        prop_assert_eq!(got, Err(Error::Exists));
                        continue;
                    }
                    let from_kind = model.get(&from).copied();
                    let to_kind = model.get(&to).copied();
                    let from_prefix = std::format!("{from}/");
                    let to_prefix = std::format!("{to}/");
                    let expected_ok = match from_kind {
                        None => false,
                        Some(kind) => {
                            parent_ok(&model, c)
                                && !to.starts_with(&from_prefix)
                                && match (kind, to_kind) {
                                    (_, None) if !model.contains_key(&to) => true,
                                    (Some(_), Some(Some(_))) => true,
                                    (None, Some(None)) => {
                                        from == to || !model.keys().any(|k| k.starts_with(&to_prefix))
                                    }
                                    _ => from == to,
                                }
                        }
                    };
                    prop_assert_eq!(got.is_ok(), expected_ok, "rename {} -> {}: {:?}", from, to, got);
                    if got.is_ok() && from != to {
                        let moved: Vec<(String, Option<u8>)> = model
                            .iter()
                            .filter(|(k, _)| **k == from || k.starts_with(&from_prefix))
                            .map(|(k, v)| (std::format!("{to}{}", &k[from.len()..]), *v))
                            .collect();
                        model.retain(|k, _| *k != from && !k.starts_with(&from_prefix) && *k != to);
                        for (k, v) in moved {
                            model.insert(k, v);
                        }
                    }
                }
            }
        }
        for (p, kind) in &model {
            let stat = vfs.stat(&K, &root, p).unwrap();
            match kind {
                None => prop_assert_eq!(stat.kind, Kind::Directory),
                Some(byte) => {
                    let file = vfs.open(&K, &root, p, OpenFlags::default()).unwrap();
                    prop_assert_eq!(read_all(&file.node), std::vec![*byte]);
                }
            }
        }
    }
}

// File locks: the list a lock's owner leaves, and what stands in whose way.

mod lock_lists {
    use std::vec::Vec;

    use proptest::prelude::*;

    use crate::locks::{Kind, Lock, Owner, Space, blocker, set};

    const ONE: Owner = Owner::Process(1);
    const TWO: Owner = Owner::Process(2);

    fn lock(owner: Owner, kind: Kind, start: u64, end: u64) -> Lock {
        Lock { owner, space: Space::Range, kind, start, end }
    }

    /// The list sorted, to compare with what is expected.
    fn sorted(locks: &[Lock]) -> Vec<Lock> {
        let mut locks = locks.to_vec();
        locks.sort_by_key(|lock| (lock.start, lock.end));
        locks
    }

    fn take(locks: &mut Vec<Lock>, owner: Owner, kind: Option<Kind>, start: u64, end: u64) -> bool {
        set(locks, owner, Space::Range, kind, (start, end)).unwrap()
    }

    #[test]
    fn locks_of_a_kind_join_and_others_split() {
        let mut locks = Vec::new();
        take(&mut locks, ONE, Some(Kind::Exclusive), 0, 9);
        // Bordering, of the same kind: one lock.
        take(&mut locks, ONE, Some(Kind::Exclusive), 10, 19);
        assert_eq!(locks, [lock(ONE, Kind::Exclusive, 0, 19)]);
        // A shared lock in the middle leaves the exclusive ends.
        assert!(take(&mut locks, ONE, Some(Kind::Shared), 5, 9));
        assert_eq!(
            sorted(&locks),
            [
                lock(ONE, Kind::Exclusive, 0, 4),
                lock(ONE, Kind::Shared, 5, 9),
                lock(ONE, Kind::Exclusive, 10, 19)
            ]
        );
        // Turned exclusive again, it joins both: nothing was freed.
        assert!(!take(&mut locks, ONE, Some(Kind::Exclusive), 5, 9));
        assert_eq!(locks, [lock(ONE, Kind::Exclusive, 0, 19)]);
        // Letting go of the middle splits it.
        assert!(take(&mut locks, ONE, None, 8, 11));
        assert_eq!(
            sorted(&locks),
            [lock(ONE, Kind::Exclusive, 0, 7), lock(ONE, Kind::Exclusive, 12, 19)]
        );
        // To the end of the file, however far it grows.
        take(&mut locks, ONE, Some(Kind::Shared), 15, u64::MAX);
        assert_eq!(
            sorted(&locks),
            [
                lock(ONE, Kind::Exclusive, 0, 7),
                lock(ONE, Kind::Exclusive, 12, 14),
                lock(ONE, Kind::Shared, 15, u64::MAX)
            ]
        );
        assert!(take(&mut locks, ONE, None, 0, u64::MAX));
        assert!(locks.is_empty());
    }

    #[test]
    fn owners_and_spaces_stay_apart() {
        let mut locks = Vec::new();
        take(&mut locks, ONE, Some(Kind::Shared), 0, 9);
        take(&mut locks, TWO, Some(Kind::Shared), 5, 14);
        // Another owner's lock neither joins nor splits.
        assert_eq!(locks.len(), 2);
        let wants = |owner, kind, start, end| blocker(&locks, &lock(owner, kind, start, end));
        assert_eq!(wants(ONE, Kind::Shared, 0, 20), None);
        assert_eq!(wants(ONE, Kind::Exclusive, 0, 4), None);
        assert_eq!(wants(ONE, Kind::Exclusive, 0, 5), Some(lock(TWO, Kind::Shared, 5, 14)));
        assert_eq!(wants(TWO, Kind::Exclusive, 10, 20), None);
        assert_eq!(wants(Owner::Process(3), Kind::Exclusive, 14, 14), Some(locks[1]));
        // A lock on the whole file meets only those.
        let whole = Lock { space: Space::Whole, ..lock(TWO, Kind::Exclusive, 0, u64::MAX) };
        assert_eq!(blocker(&locks, &whole), None);
        set(&mut locks, Owner::Description(8), Space::Whole, Some(Kind::Exclusive), (0, u64::MAX))
            .unwrap();
        assert_eq!(blocker(&locks, &whole), Some(locks[2]));
        let ranged = lock(Owner::Description(8), Kind::Exclusive, 20, 30);
        assert_eq!(blocker(&locks, &ranged), None);
    }

    /// A step of the model test: an owner (of three), a kind (or none) and
    /// a range of the first 32 bytes.
    fn step() -> impl Strategy<Value = (u64, Option<bool>, u64, u64)> {
        (0..3u64, prop::option::of(any::<bool>()), 0..32u64, 0..32u64)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Against a model that keeps each owner's kind for each byte:
        /// the list covers the same bytes with the same kinds, one owner's
        /// locks never overlap or border others of their kind, and a lock
        /// is in another's way just when the model says.
        #[test]
        fn lists_match_a_model(steps in prop::collection::vec(step(), 1..40)) {
            let mut locks = Vec::new();
            let mut model = [[None::<Kind>; 32]; 3];
            for (owner, kind, a, b) in steps {
                let (start, end) = (a.min(b), a.max(b));
                let kind = kind.map(|exclusive| if exclusive { Kind::Exclusive } else { Kind::Shared });
                let process = Owner::Process(owner);
                let wanted = lock(process, kind.unwrap_or(Kind::Shared), start, end);
                let in_way = (0..3).filter(|&other| other != owner).any(|other| {
                    (start..=end).any(|byte| {
                        let held = model[other as usize][byte as usize];
                        held.is_some() && kind.is_some()
                            && (held == Some(Kind::Exclusive) || kind == Some(Kind::Exclusive))
                    })
                });
                prop_assert_eq!(kind.is_some() && blocker(&locks, &wanted).is_some(), in_way);
                take(&mut locks, process, kind, start, end);
                for byte in start..=end {
                    model[owner as usize][byte as usize] = kind;
                }
                for owner in 0..3u64 {
                    let mine: Vec<&Lock> =
                        locks.iter().filter(|l| l.owner == Owner::Process(owner)).collect();
                    for byte in 0..32u64 {
                        let covering: Vec<&&Lock> =
                            mine.iter().filter(|l| l.start <= byte && byte <= l.end).collect();
                        prop_assert!(covering.len() <= 1);
                        prop_assert_eq!(covering.first().map(|l| l.kind), model[owner as usize][byte as usize]);
                    }
                    for (i, x) in mine.iter().enumerate() {
                        for y in &mine[i + 1..] {
                            let borders = x.end + 1 == y.start || y.end + 1 == x.start;
                            prop_assert!(!(borders && x.kind == y.kind), "{:?} and {:?} did not join", x, y);
                        }
                    }
                }
            }
        }
    }
}

/// A disk in memory behind a block device node, filled with a pattern:
/// byte `i` is `i % 251`.
fn raw_disk(sectors: u64, max_segments: usize) -> (std::sync::Arc<RawDisk>, NodeRef) {
    lending_disk(sectors, max_segments, None, 512)
}

/// [`raw_disk`], reaching `memory` straight if there is one, in logical
/// blocks of `block` bytes.
fn lending_disk(
    sectors: u64,
    max_segments: usize,
    memory: Option<std::sync::Arc<ProgramMemory>>,
    block: u32,
) -> (std::sync::Arc<RawDisk>, NodeRef) {
    let ram = radix_block::ram::RamDisk::with_blocks(sectors, false, block);
    let pattern: Vec<u8> = (0..sectors * 512).map(|i| (i % 251) as u8).collect();
    ram.load(0, &pattern).unwrap();
    let disk = std::sync::Arc::new(RawDisk {
        ram,
        max_segments,
        memory,
        lent: AtomicUsize::new(0),
        fail_lent_after: AtomicUsize::new(usize::MAX),
    });
    let device: radix_block::DeviceRef = disk.clone();
    (disk, crate::synthetic::BlockNode::make(7, device).unwrap())
}

/// A RAM disk that takes at most `max_segments` segments a request, and
/// reaches `memory` straight, if it has one.
struct RawDisk {
    ram: radix_block::ram::RamDisk,
    max_segments: usize,
    memory: Option<std::sync::Arc<ProgramMemory>>,
    /// How many requests it took to or from lent memory.
    lent: AtomicUsize,
    /// How many more of them it carries out before the rest fail.
    fail_lent_after: AtomicUsize,
}

impl RawDisk {
    /// The lent memory, and whether the next request to it fails.
    fn lent_memory(&self) -> core::result::Result<&ProgramMemory, radix_block::Error> {
        let memory = self.memory.as_deref().ok_or(radix_block::Error::Unsupported)?;
        let left = self.fail_lent_after.load(Ordering::Relaxed);
        if left == 0 {
            return Err(radix_block::Error::Io);
        }
        if left != usize::MAX {
            self.fail_lent_after.store(left - 1, Ordering::Relaxed);
        }
        self.lent.fetch_add(1, Ordering::Relaxed);
        Ok(memory)
    }
}

/// Memory a program lends to [`RawDisk`]: its bytes are at "physical"
/// addresses from [`BASE`], a page's start.
struct ProgramMemory {
    bytes: StdMutex<Vec<u8>>,
}

/// Where [`ProgramMemory`] starts.
const BASE: u64 = 0x10_0000_0000;

/// A program's buffer of `len` bytes, from byte `start` of [`ProgramMemory`]:
/// copied into and out of, or lent.
struct Lending {
    memory: std::sync::Arc<ProgramMemory>,
    start: usize,
    len: usize,
}

impl Lending {
    /// What [`Out::lend`] and [`In::lend`] do: as much as fits in
    /// `MAX_FRAMES` parts of pages, if the address suits `align`.
    fn lend_frames(
        &self,
        at: usize,
        len: usize,
        align: usize,
        with: crate::Borrower<'_>,
    ) -> Option<Result<usize>> {
        assert!(at + len <= self.len);
        let address = BASE + (self.start + at) as u64;
        if !address.is_multiple_of(align as u64) {
            return None;
        }
        let head = 4096 - (address % 4096) as usize;
        let n = len.min(head + (radix_block::MAX_FRAMES - 1) * 4096);
        let mut frames = Vec::new();
        let mut done = 0;
        while done < n {
            let phys = address + done as u64;
            let piece = (4096 - (phys % 4096) as usize).min(n - done);
            frames.push((phys, piece as u32));
            done += piece;
        }
        assert!(frames.len() <= radix_block::MAX_FRAMES);
        Some(with(&frames).map(|()| n))
    }

    fn bytes(&self) -> Vec<u8> {
        self.memory.bytes.lock().unwrap()[self.start..self.start + self.len].to_vec()
    }
}

impl crate::Out for Lending {
    fn len(&self) -> usize {
        self.len
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> Result<()> {
        let from = self.start + at;
        self.memory.bytes.lock().unwrap()[from..from + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn lend(
        &mut self,
        at: usize,
        len: usize,
        align: usize,
        with: crate::Borrower<'_>,
    ) -> Option<Result<usize>> {
        self.lend_frames(at, len, align, with)
    }
}

impl crate::In for Lending {
    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, at: usize, out: &mut [u8]) -> Result<()> {
        let from = self.start + at;
        out.copy_from_slice(&self.memory.bytes.lock().unwrap()[from..from + out.len()]);
        Ok(())
    }

    fn lend(
        &self,
        at: usize,
        len: usize,
        align: usize,
        with: crate::Borrower<'_>,
    ) -> Option<Result<usize>> {
        self.lend_frames(at, len, align, with)
    }
}

/// [`ProgramMemory`] of `len` bytes, every one `fill`.
fn program_memory(len: usize, fill: u8) -> std::sync::Arc<ProgramMemory> {
    std::sync::Arc::new(ProgramMemory { bytes: StdMutex::new(std::vec![fill; len]) })
}

impl radix_block::BlockDevice for RawDisk {
    fn info(&self) -> radix_block::Info {
        radix_block::Info { max_segments: self.max_segments, ..self.ram.info() }
    }

    fn read(
        &self,
        sector: u64,
        segments: &mut [radix_block::SegmentMut<'_>],
    ) -> core::result::Result<(), radix_block::Error> {
        assert!(segments.len() <= self.max_segments);
        self.ram.read(sector, segments)
    }

    fn write(
        &self,
        sector: u64,
        segments: &[radix_block::Segment<'_>],
    ) -> core::result::Result<(), radix_block::Error> {
        assert!(segments.len() <= self.max_segments);
        self.ram.write(sector, segments)
    }

    fn flush(&self) -> core::result::Result<(), radix_block::Error> {
        self.ram.flush()
    }

    fn read_frames(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
    ) -> core::result::Result<(), radix_block::Error> {
        let info = self.ram.info();
        radix_block::check_frames(info.sectors, info.unit(), sector, frames)?;
        let memory = self.lent_memory()?;
        let mut bytes = memory.bytes.lock().unwrap();
        let mut at = sector * 512;
        for &(phys, len) in frames {
            let from = (phys - BASE) as usize;
            self.ram.dump(at, &mut bytes[from..from + len as usize]);
            at += u64::from(len);
        }
        Ok(())
    }

    fn write_frames(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
    ) -> core::result::Result<(), radix_block::Error> {
        let info = self.ram.info();
        radix_block::check_frames(info.sectors, info.unit(), sector, frames)?;
        let memory = self.lent_memory()?;
        let bytes = memory.bytes.lock().unwrap();
        let mut at = sector * 512;
        for &(phys, len) in frames {
            let from = (phys - BASE) as usize;
            self.ram.load(at, &bytes[from..from + len as usize])?;
            at += u64::from(len);
        }
        Ok(())
    }
}

#[test]
fn whole_sectors_go_straight_to_lent_memory() {
    const SECTORS: u64 = 4096;
    let expected =
        |at: usize, len: usize| -> Vec<u8> { (at..at + len).map(|i| (i % 251) as u8).collect() };
    let room = program_memory(3 << 20, 0);
    let (disk, node) = lending_disk(SECTORS, 16, Some(room.clone()), 512);
    // (offset, length, where the buffer starts, requests to lent memory):
    // a mebibyte a request from a page's start, less from a sector's,
    // none for a buffer or an offset off a sector's boundary, and a tail
    // of part of a sector copied after the whole ones.
    for (at, len, start, lent) in [
        (0, 2 << 20, 0, 2),
        (512, 1 << 20, 512, 2),
        (4096, 8192, 100, 0),
        (100, 8192, 0, 0),
        (1024, 5000, 4096, 1),
    ] {
        disk.lent.store(0, Ordering::Relaxed);
        room.bytes.lock().unwrap().fill(0);
        let mut out = Lending { memory: room.clone(), start, len };
        assert_eq!(node.read(at as u64, &mut out).unwrap(), len, "at {at}");
        assert!(out.bytes() == expected(at, len), "at {at}, {len} bytes from {start}");
        assert_eq!(disk.lent.load(Ordering::Relaxed), lent, "at {at}, {len} bytes from {start}");
    }
    // Writes the same way, and the disk holds them.
    let mut model: Vec<u8> = (0..SECTORS as usize * 512).map(|i| (i % 251) as u8).collect();
    for (at, len, start, byte, lent) in
        [(0, (1 << 20) + 4096, 0, 0xa1, 2), (3072, 70_000, 1536, 0xa2, 1), (777, 4096, 0, 0xa3, 0)]
    {
        disk.lent.store(0, Ordering::Relaxed);
        room.bytes.lock().unwrap()[start..start + len].fill(byte);
        let data = Lending { memory: room.clone(), start, len };
        assert_eq!(node.write(at as u64, &data).unwrap(), len, "at {at}");
        model[at..at + len].fill(byte);
        assert_eq!(disk.lent.load(Ordering::Relaxed), lent, "at {at}, {len} bytes from {start}");
    }
    let mut back = std::vec![0u8; model.len()];
    disk.ram.dump(0, &mut back);
    assert!(back == model, "the disk is not what was written");
    // An error ends a transfer short after the requests that worked, or
    // fails it.
    disk.fail_lent_after.store(1, Ordering::Relaxed);
    let mut out = Lending { memory: room.clone(), start: 0, len: 2 << 20 };
    assert_eq!(node.read(0, &mut out).unwrap(), 1 << 20);
    assert_eq!(node.read(0, &mut out), Err(Error::Io));
    assert_eq!(node.write(0, &Lending { memory: room, start: 0, len: 4096 }), Err(Error::Io));
}

#[test]
fn whole_4k_blocks_go_straight_to_lent_memory() {
    let expected =
        |at: usize, len: usize| -> Vec<u8> { (at..at + len).map(|i| (i % 251) as u8).collect() };
    let room = program_memory(3 << 20, 0);
    let (disk, node) = lending_disk(4096, 16, Some(room.clone()), 4096);
    // On a disk with 4 KiB sectors, what is off a block's boundary, on
    // the disk or in memory, is copied, as Linux's `O_DIRECT` refuses it.
    for (at, len, start, lent) in [
        (0, 2 << 20, 0, 2),
        (512, 1 << 20, 512, 0),
        (4096, 8192, 512, 0),
        (4096, 8192, 4096, 1),
        (8192, 5000, 0, 1),
        (100, 3, 0, 0),
    ] {
        disk.lent.store(0, Ordering::Relaxed);
        room.bytes.lock().unwrap().fill(0);
        let mut out = Lending { memory: room.clone(), start, len };
        assert_eq!(node.read(at as u64, &mut out).unwrap(), len, "at {at}");
        assert!(out.bytes() == expected(at, len), "at {at}, {len} bytes from {start}");
        assert_eq!(disk.lent.load(Ordering::Relaxed), lent, "at {at}, {len} bytes from {start}");
    }
    // A write of part of a block keeps the rest of it.
    let mut model: Vec<u8> = (0..4096 * 512).map(|i| (i % 251) as u8).collect();
    for (at, len, byte) in [(3, 5, 0xb1), (4094, 4, 0xb2), (12_288, 4096, 0xb3), (512, 9000, 0xb4)]
    {
        let data = std::vec![byte; len];
        assert_eq!(node.write(at as u64, &Slice(&data)).unwrap(), len);
        model[at..at + len].fill(byte);
    }
    let mut back = std::vec![0u8; model.len()];
    disk.ram.dump(0, &mut back);
    assert!(back == model, "the disk is not what was written");
}

#[test]
fn block_devices_read_raw_at_any_offset() {
    let (_, node) = raw_disk(300, 3);
    let expected =
        |at: usize, len: usize| -> Vec<u8> { (at..at + len).map(|i| (i % 251) as u8).collect() };
    for (at, len) in
        [(0, 512), (1, 1), (511, 2), (1000, 70_000), (4096 * 3 - 7, 9000), (0, 300 * 512)]
    {
        let mut out = std::vec![0u8; len];
        assert_eq!(node.read(at as u64, &mut SliceMut(&mut out)).unwrap(), len, "at {at}");
        assert_eq!(out, expected(at, len), "at {at}, {len} bytes");
    }
    // Short at the end, nothing past it.
    let mut out = [0u8; 100];
    assert_eq!(node.read(300 * 512 - 10, &mut SliceMut(&mut out)).unwrap(), 10);
    assert_eq!(&out[..10], &expected(300 * 512 - 10, 10)[..]);
    assert_eq!(node.read(300 * 512, &mut SliceMut(&mut out)).unwrap(), 0);
    assert_eq!(node.stat().size, 300 * 512);
}

#[test]
fn block_devices_write_raw_and_keep_the_rest_of_partial_sectors() {
    let (disk, node) = raw_disk(300, 2);
    let mut model: Vec<u8> = (0..300 * 512).map(|i| (i % 251) as u8).collect();
    for (at, len, byte) in
        [(3, 5, 0xa1), (510, 4, 0xa2), (512, 512, 0xa3), (4000, 20_000, 0xa4), (8191, 1, 0xa5)]
    {
        let data = std::vec![byte; len];
        assert_eq!(node.write(at as u64, &Slice(&data)).unwrap(), len);
        model[at..at + len].fill(byte);
    }
    let mut back = std::vec![0u8; 300 * 512];
    disk.ram.dump(0, &mut back);
    assert!(back == model, "the disk is not what was written");
    // Cut at the end; nothing at it or past it, nor at APPEND.
    assert_eq!(node.write(300 * 512 - 3, &Slice(&[1; 10])).unwrap(), 3);
    assert_eq!(node.write(300 * 512, &Slice(&[1])), Err(Error::NoSpace));
    assert_eq!(node.write(APPEND, &Slice(&[1])), Err(Error::NoSpace));
    let flushes = disk.ram.flushes();
    node.sync().unwrap();
    assert_eq!(disk.ram.flushes(), flushes + 1);
}

#[test]
fn raw_errors_end_transfers_short() {
    let (disk, node) = raw_disk(300, 1);
    // The second request fails: one page came.
    disk.ram.fail_after(1);
    let mut out = std::vec![0u8; 3 * 4096];
    assert_eq!(node.read(0, &mut SliceMut(&mut out)).unwrap(), 4096);
    disk.ram.fail_after(0);
    assert_eq!(node.read(0, &mut SliceMut(&mut out)), Err(Error::Io));
    assert_eq!(node.write(0, &Slice(&out)), Err(Error::Io));
    let ro = radix_block::ram::RamDisk::new(8, true);
    let ro = crate::synthetic::BlockNode::make(8, std::sync::Arc::new(ro)).unwrap();
    assert_eq!(ro.write(0, &Slice(&[0; 512])), Err(Error::ReadOnly));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Raw writes and reads of any offset and length, through requests of
    /// any size, match a model of the disk.
    #[test]
    fn raw_transfers_match_a_model(
        max_segments in 1usize..5,
        ops in proptest::collection::vec((0u64..40 * 512, 1usize..20_000, any::<u8>(), any::<bool>()), 1..20),
        four_k in any::<bool>(),
    ) {
        let (disk, node) = lending_disk(40, max_segments, None, if four_k { 4096 } else { 512 });
        let mut model: Vec<u8> = (0..40 * 512).map(|i| (i % 251) as u8).collect();
        for (at, len, byte, write) in ops {
            let end = (at as usize + len).min(model.len());
            if write {
                let data = std::vec![byte; len];
                prop_assert_eq!(node.write(at, &Slice(&data)).unwrap(), end - at as usize);
                model[at as usize..end].fill(byte);
            } else {
                let mut out = std::vec![0u8; len];
                prop_assert_eq!(node.read(at, &mut SliceMut(&mut out)).unwrap(), end - at as usize);
                prop_assert_eq!(&out[..end - at as usize], &model[at as usize..end]);
            }
        }
        let mut back = std::vec![0u8; model.len()];
        disk.ram.dump(0, &mut back);
        prop_assert!(back == model);
    }

    /// The same, with buffers in memory the disk reaches straight, from
    /// any byte of it.
    #[test]
    fn lent_transfers_match_a_model(
        max_segments in 1usize..5,
        ops in proptest::collection::vec(
            (0u64..80, 0usize..512, 1usize..40, 0usize..512, 0usize..4096, any::<u8>(), any::<bool>()),
            1..20,
        ),
        four_k in any::<bool>(),
    ) {
        let room = program_memory(1 << 20, 0);
        let block = if four_k { 4096 } else { 512 };
        let (disk, node) = lending_disk(80, max_segments, Some(room.clone()), block);
        let mut model: Vec<u8> = (0..80 * 512).map(|i| (i % 251) as u8).collect();
        for (sector, skew, sectors, extra, start, byte, write) in ops {
            // Mostly whole sectors, from a sector's boundary or not.
            let at = sector * 512 + if skew < 400 { 0 } else { skew as u64 };
            let len = sectors * 512 + if extra < 400 { 0 } else { extra };
            let end = (at as usize + len).min(model.len());
            if at as usize >= model.len() {
                continue;
            }
            if write {
                room.bytes.lock().unwrap()[start..start + len].fill(byte);
                let data = Lending { memory: room.clone(), start, len };
                prop_assert_eq!(node.write(at, &data).unwrap(), end - at as usize);
                model[at as usize..end].fill(byte);
            } else {
                let mut out = Lending { memory: room.clone(), start, len };
                prop_assert_eq!(node.read(at, &mut out).unwrap(), end - at as usize);
                prop_assert_eq!(&out.bytes()[..end - at as usize], &model[at as usize..end]);
            }
        }
        let mut back = std::vec![0u8; model.len()];
        disk.ram.dump(0, &mut back);
        prop_assert!(back == model);
    }
}

#[test]
fn files_have_hard_links_that_count_against_the_limit() {
    let fs = Tmpfs::new(1 << 20, 5, 0o755).unwrap();
    let vfs = Vfs::new(fs.clone(), "tmpfs").unwrap();
    let root = vfs.root();
    write(&vfs, &root, "a", b"one file").unwrap();
    vfs.make_directory(&K, &root, "sub", DIR).unwrap();
    let sub = vfs.resolve(&K, &root, "sub").unwrap();
    vfs.link(&K, &root, "a", &K, &sub, "b", false).unwrap();
    assert_eq!(vfs.stat(&K, &root, "a").unwrap().links, 2);
    assert_eq!(vfs.stat(&K, &sub, "b").unwrap().id, vfs.stat(&K, &root, "a").unwrap().id);
    assert_eq!(read_all(&vfs.resolve(&K, &sub, "b").unwrap().node), b"one file");
    // A directory says 1, as on Btrfs, and has no other names.
    assert_eq!(vfs.stat(&K, &root, "sub").unwrap().links, 1);
    assert_eq!(vfs.link(&K, &root, "sub", &K, &root, "dir", false).err(), Some(Error::IsDirectory));
    assert_eq!(vfs.link(&K, &root, "a", &K, &sub, "b", false).err(), Some(Error::Exists));
    // The root, "a", "sub" and the second name of "a".
    assert_eq!(fs.info().free_files, 1);
    vfs.link(&K, &root, "a", &K, &root, "c", false).unwrap();
    assert_eq!(vfs.link(&K, &root, "a", &K, &root, "d", false).err(), Some(Error::NoSpace));
    // A rename onto another name of the same file changes nothing.
    vfs.rename(&K, &root, "a", &K, &root, "c").unwrap();
    assert_eq!(vfs.stat(&K, &root, "a").unwrap().links, 3);
    vfs.remove(&K, &root, "a").unwrap();
    vfs.remove(&K, &sub, "b").unwrap();
    assert_eq!(fs.info().free_files, 2);
    assert_eq!(vfs.stat(&K, &root, "c").unwrap().links, 1);
    assert_eq!(read_all(&vfs.resolve(&K, &root, "c").unwrap().node), b"one file");
    // A file with no names left gets none again.
    let open = vfs.resolve(&K, &root, "c").unwrap();
    vfs.remove(&K, &root, "c").unwrap();
    assert_eq!(open.node.stat().links, 0);
    assert_eq!(sub.node.link("again", &open.node).err(), Some(Error::NotFound));
    drop(open);
    // A symbolic link is linked itself unless followed.
    write(&vfs, &root, "target", b"x").unwrap();
    vfs.make_link(&K, &root, "sym", "target", LINK).unwrap();
    vfs.link(&K, &root, "sym", &K, &root, "sym2", false).unwrap();
    assert_eq!(vfs.stat_link(&K, &root, "sym2").unwrap().kind, Kind::Symlink);
    vfs.remove(&K, &root, "sym2").unwrap();
    vfs.link(&K, &root, "sym", &K, &root, "sym2", true).unwrap();
    assert_eq!(vfs.stat_link(&K, &root, "sym2").unwrap().kind, Kind::File);
    // Not from one filesystem to another.
    let other = Tmpfs::new(1 << 20, 5, 0o755).unwrap();
    vfs.mount(&K, &root, "sub", other, "tmpfs", false).unwrap();
    let sub = vfs.resolve(&K, &root, "sub").unwrap();
    assert_eq!(vfs.link(&K, &root, "target", &K, &sub, "x", false).err(), Some(Error::CrossMount));
}

/// A directory that was removed while a program holds it open takes nothing
/// more, as on Linux: nothing would lead to what was made there.
#[test]
fn a_removed_tmpfs_directory_takes_no_entry() {
    let fs = Tmpfs::new(1 << 20, 16, 0o755).unwrap();
    let vfs = Vfs::new(fs.clone(), "tmpfs").unwrap();
    let root = vfs.root();
    write(&vfs, &root, "file", b"kept").unwrap();
    let gone = |vfs: &Vfs, held: &Location| {
        assert_eq!(held.node.stat().links, 0);
        let refused = Some(Error::NotFound);
        assert_eq!(vfs.open(&K, held, "new", create()).err(), refused);
        assert_eq!(vfs.make_directory(&K, held, "new", DIR).err(), refused);
        assert_eq!(vfs.make_link(&K, held, "new", "target", LINK).err(), refused);
        assert_eq!(vfs.link(&K, &root, "file", &K, held, "new", false).err(), refused);
        assert_eq!(vfs.rename(&K, &root, "file", &K, held, "new").err(), refused);
        assert_eq!(read_all(&vfs.resolve(&K, &root, "file").unwrap().node), b"kept");
    };
    vfs.make_directory(&K, &root, "removed", DIR).unwrap();
    let held = vfs.resolve(&K, &root, "removed").unwrap();
    write(&vfs, &held, "before", b"").unwrap();
    vfs.remove(&K, &held, "before").unwrap();
    vfs.remove(&K, &root, "removed").unwrap();
    gone(&vfs, &held);
    // One that a rename put another directory in place of is gone as well,
    // and the other is not.
    vfs.make_directory(&K, &root, "replaced", DIR).unwrap();
    vfs.make_directory(&K, &root, "other", DIR).unwrap();
    let held = vfs.resolve(&K, &root, "replaced").unwrap();
    let other = vfs.resolve(&K, &root, "other").unwrap();
    vfs.rename(&K, &root, "other", &K, &root, "replaced").unwrap();
    gone(&vfs, &held);
    write(&vfs, &other, "new", b"").unwrap();
    assert_eq!(vfs.stat(&K, &root, "replaced/new").unwrap().kind, Kind::File);
}

#[test]
fn special_files_hold_their_kind_and_number() {
    let fs = Tmpfs::new(1 << 20, 16, 0o755).unwrap();
    let vfs = Vfs::new(fs.clone(), "tmpfs").unwrap();
    let root = vfs.root();
    let null = crate::device_number(1, 3);
    vfs.make_node(&K, &root, "fifo", Kind::Pipe, 0, Access::default_for(Kind::Pipe)).unwrap();
    vfs.make_node(&K, &root, "null", Kind::CharDevice, null, Access::default_for(Kind::CharDevice))
        .unwrap();
    vfs.make_node(
        &K,
        &root,
        "disk",
        Kind::BlockDevice,
        crate::device_number(259, 0),
        Access::default_for(Kind::BlockDevice),
    )
    .unwrap();
    vfs.make_node(&K, &root, "socket", Kind::Socket, 0, Access::default_for(Kind::Socket)).unwrap();
    vfs.make_node(&K, &root, "file", Kind::File, 0, FILE).unwrap();
    assert_eq!(
        vfs.make_node(&K, &root, "fifo", Kind::Pipe, 0, Access::default_for(Kind::Pipe)).err(),
        Some(Error::Exists)
    );
    assert_eq!(
        vfs.make_node(&K, &root, "dir", Kind::Directory, 0, DIR).err(),
        Some(Error::NotSupported)
    );
    let stat = vfs.stat(&K, &root, "null").unwrap();
    assert_eq!((stat.kind, stat.device, stat.links, stat.size), (Kind::CharDevice, null, 1, 0));
    assert_eq!(crate::device_parts(stat.device), (1, 3));
    assert_eq!(vfs.stat(&K, &root, "fifo").unwrap().device, 0);
    assert_eq!(vfs.stat(&K, &root, "disk").unwrap().kind, Kind::BlockDevice);
    // A socket's name with nothing bound to it.
    assert!(vfs.resolve(&K, &root, "socket").unwrap().node.socket_binding().is_none());
    assert_eq!(vfs.stat(&K, &root, "file").unwrap().kind, Kind::File);
    // They have names as files do: moved, linked and removed.
    vfs.rename(&K, &root, "fifo", &K, &root, "pipe").unwrap();
    vfs.link(&K, &root, "null", &K, &root, "null2", false).unwrap();
    assert_eq!(vfs.stat(&K, &root, "null").unwrap().links, 2);
    for name in ["pipe", "null", "null2", "disk", "socket", "file"] {
        vfs.remove(&K, &root, name).unwrap();
    }
    assert_eq!(fs.info().free_files, 15);
}

#[test]
fn the_change_time_follows_names_and_times() {
    // The clock is the host's here: each step is at a later time.
    crate::set_clock(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
            as u64
    });
    let fs = Tmpfs::new(1 << 20, 16, 0o755).unwrap();
    let vfs = Vfs::new(fs, "tmpfs").unwrap();
    let root = vfs.root();
    write(&vfs, &root, "a", b"x").unwrap();
    let made = vfs.stat(&K, &root, "a").unwrap();
    assert!(made.changed >= made.modified);
    let later = |before: u64, what: &str| {
        let changed = vfs.stat(&K, &root, "a").unwrap().changed;
        assert!(changed > before, "{what}: {changed} <= {before}");
        changed
    };
    let mut t = made.changed;
    std::thread::sleep(std::time::Duration::from_millis(2));
    vfs.link(&K, &root, "a", &K, &root, "b", false).unwrap();
    t = later(t, "link");
    std::thread::sleep(std::time::Duration::from_millis(2));
    vfs.remove(&K, &root, "b").unwrap();
    t = later(t, "remove");
    std::thread::sleep(std::time::Duration::from_millis(2));
    vfs.rename(&K, &root, "a", &K, &root, "a2").unwrap();
    vfs.rename(&K, &root, "a2", &K, &root, "a").unwrap();
    t = later(t, "rename");
    std::thread::sleep(std::time::Duration::from_millis(2));
    vfs.resolve(&K, &root, "a").unwrap().node.set_times(Some(1), Some(1)).unwrap();
    t = later(t, "set_times");
    // A write is a modification, which the change time is never before.
    std::thread::sleep(std::time::Duration::from_millis(2));
    write(&vfs, &root, "a", b"y").unwrap();
    let after = vfs.stat(&K, &root, "a").unwrap();
    assert!(after.changed > t && after.changed == after.modified);
}

/// What `path` beneath `base` really is, as realpath(3) gets it.
fn real(vfs: &Vfs, base: &Location, path: &str) -> String {
    let mut out = std::vec![0u8; 256];
    let n = vfs.real_path(&ALICE, base, path, &mut SliceMut(&mut out[..])).unwrap();
    String::from_utf8(out[..n].to_vec()).unwrap()
}

/// A view shows what is attached to it, at its names, and nothing past
/// them (ADR 0215): `..`, links and real paths stay in it.
#[test]
fn a_view_is_made_of_attached_places() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "system", DIR).unwrap();
    vfs.make_directory(&K, &root, "system/libraries", DIR).unwrap();
    write(&vfs, &root, "system/libraries/libc.so", b"elf").unwrap();
    write(&vfs, &root, "system/secret", b"no").unwrap();
    vfs.make_directory(&K, &root, "home", DIR).unwrap();
    vfs.make_directory(&K, &root, "home/alice", owned(&ALICE, 0o700)).unwrap();
    vfs.make_directory(&K, &root, "tmp", Access { mode: 0o1777, ..DIR }).unwrap();
    vfs.make_directory(&K, &root, "tmp/session-1", owned(&ALICE, 0o700)).unwrap();
    write(&vfs, &root, "tmp/shared", b"everyone's").unwrap();
    write(&vfs, &root, "motd", b"hello").unwrap();
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();

    let view = vfs.make_view(&ALICE, 7, 0).unwrap();
    assert!(view.in_view() && !place("home/alice").in_view());
    // Its mount knows it by the id it was made with; the tree's knows none.
    assert_eq!(view.mount.view_id(), Some(7));
    assert_eq!(root.mount.view_id(), None);
    // Its root is `/` to a program whose root it is, and its other
    // directories are no mount's root.
    assert_eq!(view.mount_path(), Some(&b""[..]));
    vfs.attach(&view, "system/libraries", &place("system/libraries"), &ALICE, RO).unwrap();
    vfs.attach(&view, "home/alice", &place("home/alice"), &ALICE, RW).unwrap();
    vfs.attach(&view, "tmp", &place("tmp/session-1"), &ALICE, RW).unwrap();
    vfs.attach(&view, "etc/motd", &place("motd"), &ALICE, RO).unwrap();
    vfs.attach_link(&view, "lib", "system/libraries").unwrap();
    vfs.attach_link(&view, "home/alice/../../escape", "/home").unwrap_err();
    vfs.attach_link(&view, "here", "/tmp").unwrap();

    // Its names, as directories and files of the kernel's.
    let mut top = names(&vfs, &view);
    top.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        ("etc", Kind::Directory),
        ("here", Kind::Symlink),
        ("home", Kind::Directory),
        ("lib", Kind::Symlink),
        ("system", Kind::Directory),
        ("tmp", Kind::Directory),
    ];
    assert_eq!(top, expected.map(|(n, k)| (String::from(n), k)));
    assert_eq!(
        read_all(&vfs.open(&ALICE, &view, "lib/libc.so", OpenFlags::default()).unwrap().node),
        b"elf"
    );
    assert_eq!(
        read_all(&vfs.open(&ALICE, &view, "etc/motd", OpenFlags::default()).unwrap().node),
        b"hello"
    );
    assert_eq!(vfs.open(&ALICE, &view, "etc", OpenFlags::default()).unwrap().mount_path(), None);
    // Nothing past them: not the rest of /system, nor /tmp's other files.
    assert_eq!(vfs.stat(&ALICE, &view, "system/secret").err(), Some(Error::NotFound));
    assert_eq!(vfs.stat(&ALICE, &view, "tmp/shared").err(), Some(Error::NotFound));
    // `..` goes back along the walk, and stays at the view's root.
    assert_eq!(vfs.stat(&ALICE, &view, "tmp/../system/libraries/libc.so").unwrap().size, 3);
    assert_eq!(vfs.stat(&ALICE, &view, "../../etc/motd").unwrap().size, 5);
    assert_eq!(vfs.stat(&ALICE, &view, "system/libraries/..").unwrap().kind, Kind::Directory);
    assert_eq!(vfs.stat(&ALICE, &view, "system/libraries/../secret").err(), Some(Error::NotFound));
    // A link to `/` starts again at the view's root.
    write(&vfs, &view, "tmp/mine", b"m").unwrap();
    vfs.make_link(&ALICE, &view, "home/alice/back", "/here/mine", owned(&ALICE, 0)).unwrap();
    assert_eq!(
        read_all(&vfs.open(&ALICE, &view, "home/alice/back", OpenFlags::default()).unwrap().node),
        b"m"
    );
    assert_eq!(
        read_all(
            &root.node.lookup("tmp").unwrap().lookup("session-1").unwrap().lookup("mine").unwrap()
        ),
        b"m"
    );
    // Real paths are the view's.
    assert_eq!(real(&vfs, &view, "home/alice/back"), "tmp/mine");
    // `..` after a link goes on from where the link led, as on Linux.
    assert_eq!(real(&vfs, &view, "lib/../../tmp/.."), ".");
    assert_eq!(real(&vfs, &view, "lib/.."), "system");
    // What is attached read-only stays so, and all beneath it.
    assert_eq!(write(&vfs, &view, "system/libraries/new", b"x"), Err(Error::ReadOnly));
    let cut = OpenFlags { truncate: true, ..OpenFlags::default() };
    assert_eq!(vfs.open(&K, &view, "etc/motd", cut).err(), Some(Error::ReadOnly));
    let motd = vfs.open(&ALICE, &view, "etc/motd", OpenFlags::default()).unwrap();
    assert_eq!(motd.writable(), Err(Error::ReadOnly));
    let libraries = vfs.open(&ALICE, &view, "system/libraries", OpenFlags::default()).unwrap();
    assert!(libraries.read_only() && !libraries.in_view());
    assert_eq!(write(&vfs, &libraries, "new", b"x"), Err(Error::ReadOnly));
    // The view's own directories take no files, and no mounts.
    assert_eq!(write(&vfs, &view, "new", b"x"), Err(Error::ReadOnly));
    assert_eq!(vfs.make_directory(&ALICE, &view, "system/new", DIR), Err(Error::ReadOnly));
    // What is there is there first, as on Linux, so `mkdir -p` passes a
    // place attached to a view and a directory of a read-only one.
    assert_eq!(vfs.make_directory(&ALICE, &view, "home/alice", DIR), Err(Error::Exists));
    assert_eq!(vfs.make_directory(&ALICE, &view, "system", DIR), Err(Error::Exists));
    assert_eq!(vfs.make_link(&ALICE, &view, "lib", "x", LINK), Err(Error::Exists));
    assert_eq!(
        vfs.mount(&K, &view, "tmp", tmpfs(4096), "t", false).err(),
        Some(Error::NotSupported)
    );
    assert_eq!(vfs.unmount(&K, &view, "tmp"), Err(Error::NotSupported));
}

/// What a view takes, and from whom.
#[test]
fn a_view_takes_only_its_own_names_places() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "a", DIR).unwrap();
    write(&vfs, &root, "f", b"f").unwrap();
    vfs.make_link(&K, &root, "l", "a", LINK).unwrap();
    let a = vfs.open(&K, &root, "a", OpenFlags::default()).unwrap();
    let view = vfs.make_view(&ALICE, 1, 0).unwrap();
    // Another name's place, or one reached with the bypass by a view
    // without it, would let the view reach it as another name.
    assert_eq!(vfs.attach(&view, "a", &a, &BOB, RW), Err(Error::NotPermitted));
    let alice_bypass = Who { bypass: true, ..ALICE };
    vfs.attach(&view, "a", &a, &alice_bypass, RW).unwrap();
    let bypassing = vfs.make_view(&alice_bypass, 2, 0).unwrap();
    assert_eq!(vfs.attach(&bypassing, "a", &a, &ALICE, RW), Err(Error::NotPermitted));
    vfs.attach(&bypassing, "a", &a, &alice_bypass, RW).unwrap();
    // A name is taken once; a path goes through no place attached.
    assert_eq!(vfs.attach(&view, "a", &a, &ALICE, RW), Err(Error::Exists));
    assert_eq!(vfs.attach(&view, "a/b", &a, &ALICE, RW), Err(Error::InUse));
    assert_eq!(vfs.attach(&view, "x/../y", &a, &ALICE, RW), Err(Error::BadName));
    assert_eq!(vfs.attach(&view, "", &a, &ALICE, RW), Err(Error::BadName));
    // A view's own, a link and what is not a view are refused.
    assert_eq!(vfs.attach(&view, "v", &bypassing, &ALICE, RW), Err(Error::NotSupported));
    let link = vfs.resolve_link(&K, &root, "l").unwrap();
    assert_eq!(vfs.attach(&view, "l", &link, &ALICE, RW), Err(Error::NotSupported));
    assert_eq!(vfs.attach(&a, "x", &a, &ALICE, RW), Err(Error::NotSupported));
    assert_eq!(vfs.attach_link(&a, "x", "y"), Err(Error::NotSupported));
    // A file is attached at a file of the view's.
    let f = vfs.open(&K, &root, "f", OpenFlags::default()).unwrap();
    vfs.attach(&view, "d/f", &f, &ALICE, RW).unwrap();
    assert_eq!(vfs.stat(&ALICE, &view, "d/f").unwrap().kind, Kind::File);
    assert_eq!(vfs.attach(&view, "d/f/g", &a, &ALICE, RW), Err(Error::InUse));
    // A device node is attached at a node of its kind, and a walk reaches
    // the device; a pipe's or a socket's name is refused.
    let null = crate::device_number(1, 3);
    let device = Access::default_for(Kind::CharDevice);
    vfs.make_node(&K, &root, "null", Kind::CharDevice, null, device).unwrap();
    let reads = OpenFlags { want: want::READ, ..OpenFlags::default() };
    let node = vfs.open(&K, &root, "null", reads).unwrap();
    vfs.attach(&view, "devices/null", &node, &ALICE, RW).unwrap();
    let stat = vfs.stat(&ALICE, &view, "devices/null").unwrap();
    assert_eq!((stat.kind, stat.device), (Kind::CharDevice, null));
    for (name, kind) in [("fifo", Kind::Pipe), ("socket", Kind::Socket)] {
        vfs.make_node(&K, &root, name, kind, 0, Access::default_for(kind)).unwrap();
        let node = vfs.resolve(&K, &root, name).unwrap();
        assert_eq!(vfs.attach(&view, name, &node, &ALICE, RW), Err(Error::NotSupported));
    }
    // The second gate looks at attached places as anywhere else.
    vfs.make_directory(&K, &root, "a/closed", owned(&BOB, 0o700)).unwrap();
    assert_eq!(vfs.stat(&ALICE, &view, "a/closed/x").err(), Some(Error::Denied));
}

/// A view's folder may lie over a directory, as a container's root lies
/// over its root filesystem (ADR 0640): the view's names come first, the
/// rest are the directory's, new names are made in it, and the folder
/// shows its status.
#[test]
fn a_view_s_folder_lies_over_a_directory() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "rootfs", owned(&ALICE, 0o750)).unwrap();
    for dir in ["rootfs/bin", "rootfs/etc", "rootfs/usr", "rootfs/proc", "proc"] {
        vfs.make_directory(&K, &root, dir, owned(&ALICE, 0o755)).unwrap();
    }
    write(&vfs, &root, "rootfs/bin/sh", b"sh").unwrap();
    write(&vfs, &root, "rootfs/etc/passwd", b"root").unwrap();
    write(&vfs, &root, "rootfs/etc/hosts", b"theirs").unwrap();
    write(&vfs, &root, "hosts", b"mine").unwrap();
    vfs.mount(&K, &root, "proc", tmpfs(1 << 16), "proc", false).unwrap();
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();
    let rootfs = place("rootfs");

    let view = vfs.make_view(&ALICE, 1, 0).unwrap();
    assert!(view.under().is_none());
    vfs.attach_under(&view, ".", &rootfs, &ALICE, RW).unwrap();
    vfs.attach(&view, "etc/hosts", &place("hosts"), &ALICE, RO).unwrap();
    vfs.attach(&view, "proc", &place("proc"), &ALICE, RW).unwrap();
    vfs.attach_link(&view, "lib", "usr").unwrap();
    assert!(view.under().is_some_and(|under| under.same(&rootfs)));

    // The directory's names the view does not have, then the view's own.
    let listed = |at: &Location| names(&vfs, at).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(listed(&view), ["bin", "usr", "etc", "proc", "lib"]);
    let etc = vfs.open(&ALICE, &view, "etc", OpenFlags::default()).unwrap();
    assert!(etc.in_view());
    assert_eq!(listed(&etc), ["passwd", "hosts"]);
    // A listing goes on from each cursor it gave, across both.
    let mut cursor = 0;
    let mut one_by_one = Vec::new();
    loop {
        let mut next = None;
        vfs.list(&K, &view, cursor, u64::MAX, &mut |after, name, _| {
            next = Some(after);
            one_by_one.push(String::from(name));
            false
        })
        .unwrap();
        let Some(after) = next else { break };
        cursor = after;
    }
    assert_eq!(one_by_one, listed(&view));
    // The view's own names come first; the rest are the directory's.
    let read =
        |path: &str| read_all(&vfs.open(&ALICE, &view, path, OpenFlags::default()).unwrap().node);
    assert_eq!(read("etc/hosts"), b"mine");
    assert_eq!(read("etc/passwd"), b"root");
    assert_eq!(read("bin/sh"), b"sh");
    assert_eq!(read("lib/../bin/sh"), b"sh");
    assert!(
        vfs.open(&ALICE, &view, "bin", OpenFlags::default()).unwrap().same(&place("rootfs/bin"))
    );
    // `..` goes back along the walk; real paths are the view's.
    assert_eq!(read("usr/../etc/hosts"), b"mine");
    assert_eq!(real(&vfs, &view, "usr/.."), ".");
    assert_eq!(real(&vfs, &view, "etc/passwd"), "etc/passwd");
    // The folders show the directory's status.
    let id = |at: &Location, path: &str| vfs.stat(&K, at, path).unwrap().id;
    assert_eq!(id(&view, "."), id(&root, "rootfs"));
    assert_eq!(id(&view, "etc"), id(&root, "rootfs/etc"));
    let access = vfs.look_at(&ALICE, &view, ".", true, |_, node| node.access()).unwrap();
    assert_eq!((access.owner, access.mode & 0o7777), (ALICE.user, 0o750));
    // New names are made in the directory, with its checks.
    vfs.open(&ALICE, &view, "new", makes(owned(&ALICE, 0o644))).unwrap();
    vfs.make_directory(&ALICE, &view, "made", DIR).unwrap();
    vfs.make_link(&ALICE, &view, "etc/link", "passwd", LINK).unwrap();
    assert_eq!(vfs.stat(&K, &root, "rootfs/new").unwrap().kind, Kind::File);
    assert_eq!(vfs.stat(&K, &root, "rootfs/made").unwrap().kind, Kind::Directory);
    assert_eq!(read("etc/link"), b"root");
    assert_eq!(vfs.open(&BOB, &view, "bobs", makes(owned(&BOB, 0o644))).err(), Some(Error::Denied));
    // The view's own names stay: taken, and neither removed nor replaced.
    assert_eq!(vfs.make_directory(&ALICE, &view, "proc", DIR), Err(Error::Exists));
    assert_eq!(vfs.make_directory(&ALICE, &view, "etc", DIR), Err(Error::Exists));
    assert_eq!(vfs.remove(&ALICE, &view, "proc"), Err(Error::ReadOnly));
    assert_eq!(vfs.remove(&ALICE, &view, "etc/hosts"), Err(Error::ReadOnly));
    assert!(vfs.rename(&ALICE, &view, "made", &ALICE, &view, "proc").is_err());
    assert_eq!(vfs.stat(&K, &root, "rootfs/etc/hosts").unwrap().size, 6);
    // The directory's are removed and renamed there, across its folders.
    vfs.rename(&ALICE, &view, "bin/sh", &ALICE, &view, "usr/sh").unwrap();
    assert_eq!(read("usr/sh"), b"sh");
    assert_eq!(vfs.stat(&K, &root, "rootfs/usr/sh").unwrap().size, 2);
    vfs.remove(&ALICE, &view, "new").unwrap();
    assert_eq!(vfs.stat(&K, &root, "rootfs/new").err(), Some(Error::NotFound));
    // Onto another filesystem's place, a rename crosses mounts.
    assert_eq!(
        vfs.rename(&ALICE, &view, "made", &ALICE, &view, "proc/made"),
        Err(Error::CrossMount)
    );
    // A folder has one directory under it; what goes under is a directory
    // of the tree.
    assert_eq!(vfs.attach_under(&view, ".", &rootfs, &ALICE, RW), Err(Error::Exists));
    assert_eq!(vfs.attach_under(&view, "etc", &rootfs, &ALICE, RW), Err(Error::Exists));
    assert_eq!(vfs.attach_under(&view, "proc/x", &rootfs, &ALICE, RW), Err(Error::InUse));
    let file = place("hosts");
    assert_eq!(vfs.attach_under(&view, "f", &file, &ALICE, RW), Err(Error::NotDirectory));
    assert_eq!(vfs.attach_under(&view, "v", &etc, &ALICE, RW), Err(Error::NotSupported));
    assert_eq!(vfs.attach_under(&view, "b", &rootfs, &BOB, RW), Err(Error::NotPermitted));
    assert_eq!(vfs.attach_under(&rootfs, ".", &rootfs, &ALICE, RW), Err(Error::NotSupported));
    // A folder of its own with a directory under it, read-only.
    vfs.attach_under(&view, "srv/data", &place("rootfs/usr"), &ALICE, RO).unwrap();
    assert_eq!(read("srv/data/sh"), b"sh");
    assert_eq!(write(&vfs, &view, "srv/data/x", b"x"), Err(Error::ReadOnly));
    assert_eq!(vfs.stat(&K, &view, "srv/data").unwrap().id, id(&root, "rootfs/usr"));
    assert_eq!(vfs.stat(&K, &view, "srv").unwrap().kind, Kind::Directory);
    assert_eq!(write(&vfs, &view, "srv/x", b"x"), Err(Error::ReadOnly));
}

/// A read-only directory under a view's folder stays so, and every place
/// beneath it; the view's own folders made on the way in it still take
/// the directory's folder of their name.
#[test]
fn a_directory_under_a_view_s_folder_read_only_stays_so() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "rootfs", owned(&ALICE, 0o755)).unwrap();
    vfs.make_directory(&K, &root, "rootfs/etc", owned(&ALICE, 0o755)).unwrap();
    write(&vfs, &root, "rootfs/etc/passwd", b"root").unwrap();
    write(&vfs, &root, "hostname", b"box").unwrap();
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();
    let view = vfs.make_view(&ALICE, 1, 0).unwrap();
    vfs.attach_under(&view, ".", &place("rootfs"), &ALICE, RO).unwrap();
    vfs.attach(&view, "etc/hostname", &place("hostname"), &ALICE, RW).unwrap();
    assert_eq!(vfs.stat(&ALICE, &view, "etc/passwd").unwrap().size, 4);
    assert_eq!(write(&vfs, &view, "new", b"x"), Err(Error::ReadOnly));
    assert_eq!(write(&vfs, &view, "etc/new", b"x"), Err(Error::ReadOnly));
    assert_eq!(vfs.remove(&K, &view, "etc/passwd"), Err(Error::ReadOnly));
    assert_eq!(vfs.make_directory(&K, &view, "d", DIR), Err(Error::ReadOnly));
    // What is attached on top keeps its own rights.
    write(&vfs, &view, "etc/hostname", b"box2").unwrap();
    assert_eq!(read_all(&root.node.lookup("hostname").unwrap()), b"box2");
}

/// A file that a view shows for reading alone gets no second name beside
/// it where the view may write, though one filesystem holds both.
#[test]
fn a_file_read_only_in_a_view_gets_no_name_where_the_view_writes() {
    let vfs = vfs();
    let root = vfs.root();
    for folder in ["settings", "scratch"] {
        vfs.make_directory(&K, &root, folder, owned(&ALICE, 0o755)).unwrap();
    }
    vfs.open(&K, &root, "settings/desktop", makes(owned(&ALICE, 0o644))).unwrap();
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();
    let view = vfs.make_view(&ALICE, 1, 0).unwrap();
    vfs.attach(&view, "settings", &place("settings"), &ALICE, RO).unwrap();
    vfs.attach(&view, "file", &place("settings/desktop"), &ALICE, RO).unwrap();
    vfs.attach(&view, "scratch", &place("scratch"), &ALICE, RW).unwrap();
    for from in ["settings/desktop", "file"] {
        assert_eq!(
            vfs.link(&ALICE, &view, from, &ALICE, &view, "scratch/mine", false),
            Err(Error::CrossMount),
            "{from}"
        );
    }
    // Its owner links it where nothing holds it to reading.
    vfs.link(&ALICE, &root, "settings/desktop", &ALICE, &root, "scratch/mine", false).unwrap();
    assert_eq!(vfs.stat(&K, &root, "settings/desktop").unwrap().links, 2);
}

/// Nothing is moved into, out of or over what a view shows for reading
/// alone, though one filesystem holds both sides.
#[test]
fn a_rename_needs_both_places_of_a_view_to_take_writes() {
    let vfs = vfs();
    let root = vfs.root();
    for folder in ["launchers", "launchers/kept", "scratch", "scratch/folder"] {
        vfs.make_directory(&K, &root, folder, owned(&ALICE, 0o755)).unwrap();
    }
    write(&vfs, &root, "launchers/editor", b"hers").unwrap();
    write(&vfs, &root, "scratch/mine", b"new").unwrap();
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();
    let view = vfs.make_view(&ALICE, 1, 0).unwrap();
    vfs.attach(&view, "launchers", &place("launchers"), &ALICE, RO).unwrap();
    vfs.attach(&view, "scratch", &place("scratch"), &ALICE, RW).unwrap();
    for (from, to) in [
        ("scratch/mine", "launchers/new"),
        ("scratch/mine", "launchers/editor"),
        ("scratch/mine", "launchers/kept/new"),
        ("scratch/folder", "launchers/folder"),
        ("scratch/folder", "launchers/kept"),
        ("launchers/editor", "scratch/theirs"),
        ("launchers/editor", "launchers/other"),
    ] {
        assert_eq!(
            vfs.rename(&ALICE, &view, from, &ALICE, &view, to),
            Err(Error::ReadOnly),
            "{from} to {to}"
        );
    }
    assert_eq!(read_all(&vfs.resolve(&K, &root, "launchers/editor").unwrap().node), b"hers");
    assert!(vfs.resolve(&K, &root, "launchers/new").is_err());
    // Where the view writes, and outside of it, a rename goes on as before.
    vfs.rename(&ALICE, &view, "scratch/mine", &ALICE, &view, "scratch/folder/mine").unwrap();
    vfs.rename(&ALICE, &root, "scratch/folder/mine", &ALICE, &root, "launchers/new").unwrap();
}

/// The sockets in a folder are reached by no way that leads through a place
/// without them: not by its names, from what was opened in it or attached
/// from it, nor by a name made or moved elsewhere. What the folder's files
/// are is as it was.
#[test]
fn a_place_without_sockets_leads_to_none_and_gives_none_away() {
    let vfs = vfs();
    let root = vfs.root();
    for folder in ["home", "home/app", "home/app/run", "home/sub", "own", "over"] {
        vfs.make_directory(&K, &root, folder, owned(&ALICE, 0o755)).unwrap();
    }
    vfs.open(&K, &root, "home/file", makes(owned(&ALICE, 0o644))).unwrap();
    for name in ["home/agent", "home/sub/agent", "home/app/agent", "own/agent"] {
        let binding: crate::SocketBinding = mem::arc(7u32).unwrap();
        vfs.make_socket(&ALICE, &root, name, binding, owned(&ALICE, 0o600)).unwrap();
    }
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();
    let reaches = |base: &Location, path: &str| {
        let at = vfs.resolve(&ALICE, base, path).unwrap();
        assert!(at.node.socket_binding().is_some(), "{path}");
        at.reaches_sockets()
    };
    let view = vfs.make_view(&ALICE, 1, 0).unwrap();
    vfs.attach_under(&view, "home", &place("home").without_sockets(), &ALICE, RW).unwrap();
    vfs.attach(&view, "home/app", &place("home/app"), &ALICE, RW).unwrap();
    vfs.attach(&view, "own", &place("own"), &ALICE, RW).unwrap();
    for path in ["home/agent", "home/sub/agent", "own/../home/sub/../agent"] {
        assert_eq!(reaches(&view, path), Err(Error::Denied), "{path}");
        assert_eq!(reaches(&root, path), Ok(()), "{path} by another way");
    }
    // What is attached on top of it is a place of its own.
    assert_eq!(reaches(&view, "home/app/agent"), Ok(()));
    assert_eq!(reaches(&view, "own/agent"), Ok(()));
    // What was opened there stays so, and what is attached by that, in any
    // view and with a folder of the view's above it.
    let held = vfs.open(&ALICE, &view, "home/sub", OpenFlags::default()).unwrap();
    assert_eq!(reaches(&held, "agent"), Err(Error::Denied));
    let second = vfs.make_view(&ALICE, 1, 0).unwrap();
    vfs.attach(&second, "a/b", &held, &ALICE, LOCKED).unwrap();
    assert_eq!(reaches(&second, "a/b/agent"), Err(Error::Denied));
    let copy = vfs.copy_view(&view, true, 2, 0).unwrap();
    assert_eq!(reaches(&copy, "home/agent"), Err(Error::Denied));
    assert_eq!(reaches(&copy, "home/app/agent"), Ok(()));
    // A socket gets no second name where it would be reached, nor is it
    // moved there, alone or in its folder.
    let link = |from: &str, to: &str| vfs.link(&ALICE, &view, from, &ALICE, &view, to, false);
    let rename = |from: &str, to: &str| vfs.rename(&ALICE, &view, from, &ALICE, &view, to);
    assert_eq!(link("home/agent", "own/linked"), Err(Error::CrossMount));
    for (from, to) in
        [("home/agent", "own/agent"), ("home/sub", "own/sub"), ("home/sub", "home/app/run")]
    {
        assert_eq!(rename(from, to), Err(Error::CrossMount), "{from} to {to}");
    }
    assert_eq!(vfs.bind(&K, &root, "over", &held, false).err(), Some(Error::NotSupported));
    // Files go both ways, and sockets within the place and into it.
    link("home/file", "own/linked").unwrap();
    rename("home/file", "own/file").unwrap();
    rename("own/file", "home/file").unwrap();
    rename("home/agent", "home/sub/second").unwrap();
    rename("own/agent", "home/agent").unwrap();
    assert_eq!(reaches(&view, "home/agent"), Err(Error::Denied));
    // It bars no writes, and reading alone bars no sockets.
    write(&vfs, &view, "home/new", b"x").unwrap();
    vfs.attach(&view, "read", &place("home/app"), &ALICE, RO).unwrap();
    assert_eq!(reaches(&view, "read/agent"), Ok(()));
    vfs.attach(&view, "both", &place("home/sub").without_sockets(), &ALICE, RO).unwrap();
    assert_eq!(reaches(&view, "both/agent"), Err(Error::Denied));
    assert_eq!(write(&vfs, &view, "both/new", b"x"), Err(Error::ReadOnly));
    vfs.remount(&view, "both", false).unwrap();
    write(&vfs, &view, "both/new", b"x").unwrap();
    assert_eq!(reaches(&view, "both/agent"), Err(Error::Denied), "it takes writes again");
}

/// A view that a program has is the one its maker attaches to (ADR 1471):
/// each capability to its root, as `share`, `fork` and `exec` hand it on, is
/// to the same view, so a folder attached later is there at once for the
/// program and for what it started, as the folder itself. Once it is detached
/// its names are gone, and what was opened there stays open.
#[test]
fn a_folder_attached_to_a_view_in_use_is_there_for_all_who_have_it_until_it_is_detached() {
    let vfs = vfs();
    let root = vfs.root();
    for folder in ["home", "home/alice", "home/alice/data", "home/alice/code"] {
        vfs.make_directory(&K, &root, folder, owned(&ALICE, 0o755)).unwrap();
    }
    for folder in ["home/alice/code/kite", "home/alice/code/kite/.git", "home/alice/code/other"] {
        vfs.make_directory(&K, &root, folder, owned(&ALICE, 0o755)).unwrap();
    }
    let made = makes(owned(&ALICE, 0o644));
    vfs.open(&ALICE, &root, "home/alice/code/kite/plan", made).unwrap();
    write(&vfs, &root, "home/alice/code/kite/plan", b"first").unwrap();
    let place = |path: &str| vfs.open(&ALICE, &root, path, OpenFlags::default()).unwrap();
    let control = vfs.make_view(&ALICE, 1, 0).unwrap();
    vfs.attach(&control, "home/alice/data", &place("home/alice/data"), &ALICE, RW).unwrap();
    // The program's root, and its child's.
    let (program, child) = (control.clone(), control.clone());
    let is_gone = |path: &str| vfs.stat(&ALICE, &child, path).err() == Some(Error::NotFound);
    let (plan, kite) = ("home/alice/code/kite/plan", "home/alice/code/kite");
    assert!(is_gone(plan));

    let held = place(kite).without_sockets();
    vfs.attach(&control, kite, &held, &ALICE, RW).unwrap();
    for view in [&program, &child] {
        // One file with who works outside, so that locks and watches meet.
        let inside = vfs.open(&ALICE, view, plan, OpenFlags::default()).unwrap();
        assert!(KArc::ptr_eq(&inside.node, &place(plan).node));
        assert_eq!(real(&vfs, view, plan), plan);
    }
    // All that `/documents` has not: a link, another name, a rename over.
    vfs.make_link(&ALICE, &program, "home/alice/code/kite/to", "plan", owned(&ALICE, 0)).unwrap();
    assert_eq!(vfs.stat(&ALICE, &child, "home/alice/code/kite/to").unwrap().size, 5);
    let second = "home/alice/code/kite/second";
    vfs.link(&ALICE, &program, plan, &ALICE, &program, second, false).unwrap();
    vfs.rename(&ALICE, &program, second, &ALICE, &program, "home/alice/code/kite/.git/x").unwrap();
    assert_eq!(vfs.stat(&ALICE, &root, "home/alice/code/kite/.git/x").unwrap().size, 5);
    // Nothing beside it.
    assert!(is_gone("home/alice/code/other"));

    // One around it goes on once the inner one is off, and what is open stays.
    let open = vfs.open(&ALICE, &program, plan, OpenFlags::default()).unwrap();
    let around = place("home/alice/code").without_sockets();
    let attach = || vfs.attach(&control, "home/alice/code", &around, &ALICE, RW);
    assert_eq!(attach(), Err(Error::Exists));
    vfs.detach(&control, kite, false).unwrap();
    attach().unwrap();
    assert!(!is_gone(plan) && !is_gone("home/alice/code/other"));
    // Inside one that is there, none is attached.
    assert_eq!(vfs.attach(&control, kite, &held, &ALICE, RW), Err(Error::InUse));

    vfs.detach(&control, "home/alice/code", false).unwrap();
    assert!(is_gone(plan) && is_gone("home/alice/code") && !is_gone("home/alice/data"));
    open.node.write(0, &Slice(b"later")).unwrap();
    assert_eq!(read_all(&place(plan).node), b"later");
}

/// An access list's attribute value, from (tag, perm, id) entries.
fn acl_value(entries: &[(u16, u16, u32)]) -> Vec<u8> {
    let mut value = 2u32.to_le_bytes().to_vec();
    for &(tag, perm, id) in entries {
        value.extend_from_slice(&tag.to_le_bytes());
        value.extend_from_slice(&perm.to_le_bytes());
        value.extend_from_slice(&id.to_le_bytes());
    }
    value
}

use crate::Setting;
use crate::acl::{self, Acl, tag};
use crate::attributes;

/// A file of alice's at `path`, 0640, in a world-searchable tree.
fn alices_file(vfs: &Vfs, path: &str) -> Location {
    let root = vfs.root();
    vfs.open(&K, &root, path, makes(owned(&ALICE, 0o640))).unwrap();
    vfs.resolve(&K, &root, path).unwrap()
}

#[test]
fn access_lists_are_read_and_checked_as_linux_has_them() {
    const U: u32 = u32::MAX;
    // The form: version 2, whole entries, the tags in order, a mask with
    // named entries.
    let good = acl_value(&[
        (tag::USER_OBJ, 6, U),
        (tag::USER, 6, 1001),
        (tag::GROUP_OBJ, 4, U),
        (tag::MASK, 6, U),
        (tag::OTHER, 0, U),
    ]);
    let list = Acl::parse(&good).unwrap().unwrap();
    assert_eq!(list.to_value().unwrap()[..], good[..]);
    assert!(list.extended());
    assert_eq!(list.mode_bits(), 0o660);
    assert_eq!(Acl::parse(&good[..good.len() - 1]), Err(Error::InvalidArgument));
    let mut old = good.clone();
    old[0] = 1;
    assert_eq!(Acl::parse(&old), Err(Error::NotSupported));
    assert_eq!(Acl::parse(&2u32.to_le_bytes()), Ok(None));
    let unmasked = acl_value(&[
        (tag::USER_OBJ, 6, U),
        (tag::USER, 6, 1001),
        (tag::GROUP_OBJ, 4, U),
        (tag::OTHER, 0, U),
    ]);
    assert_eq!(Acl::parse(&unmasked), Err(Error::InvalidArgument));
    let unordered = acl_value(&[(tag::GROUP_OBJ, 4, U), (tag::USER_OBJ, 6, U), (tag::OTHER, 0, U)]);
    assert_eq!(Acl::parse(&unordered), Err(Error::InvalidArgument));
    let too_much = acl_value(&[(tag::USER_OBJ, 8, U), (tag::GROUP_OBJ, 4, U), (tag::OTHER, 0, U)]);
    assert_eq!(Acl::parse(&too_much), Err(Error::InvalidArgument));
    let plain = Acl::from_mode(0o640).unwrap();
    assert!(!plain.extended());
    assert_eq!(plain.mode_bits(), 0o640);

    // Alice gives bob read and write on her file, and only she may.
    let vfs = vfs();
    vfs.make_directory(&K, &vfs.root(), "home", DIR).unwrap();
    let at = alices_file(&vfs, "home/notes");
    let file = &*at.node;
    assert_eq!(BOB.check(file, want::READ), Err(Error::Denied));
    assert_eq!(
        attributes::set(&BOB, &at, acl::ACCESS, &good, Setting::Either),
        Err(Error::NotPermitted)
    );
    attributes::set(&ALICE, &at, acl::ACCESS, &good, Setting::Either).unwrap();
    // The mode's group bits are the mask.
    assert_eq!(file.access().mode, 0o660);
    assert!(BOB.check(file, want::READ | want::WRITE).is_ok());
    assert_eq!(BOB.check(file, want::EXECUTE), Err(Error::Denied));
    // Carol, in neither, gets the others' nothing.
    let carol = Who { bypass: false, ..CAROL };
    assert_eq!(carol.check(file, want::READ), Err(Error::Denied));
    // A chmod sets the mask, in the attribute too: bob reads alone.
    let chmod = AccessChange { mode: Some(0o640), ..AccessChange::default() };
    file.set_access(&chmod).unwrap();
    attributes::mode_changed(file, 0o640).unwrap();
    assert!(BOB.check(file, want::READ).is_ok());
    assert_eq!(BOB.check(file, want::WRITE), Err(Error::Denied));
    let read = Acl::parse(&attributes::get(&BOB, file, acl::ACCESS).unwrap()).unwrap().unwrap();
    assert_eq!(read.mode_bits(), 0o640);
    assert_eq!(file.get_attribute(acl::ACCESS).unwrap(), read.to_value().unwrap());
    // With a mask of nothing the mode alone decides, as on Linux: bob
    // gets the others' bits, whatever his entry says.
    file.set_access(&AccessChange { mode: Some(0o604), ..AccessChange::default() }).unwrap();
    assert!(BOB.check(file, want::READ).is_ok());
    file.set_access(&AccessChange { mode: Some(0o600), ..AccessChange::default() }).unwrap();
    assert_eq!(BOB.check(file, want::READ), Err(Error::Denied));
    // A named group: alice's group 100 may read; the owner's entry is
    // the mode's.
    let groups = acl_value(&[
        (tag::USER_OBJ, 6, U),
        (tag::GROUP_OBJ, 0, U),
        (tag::GROUP, 4, 100),
        (tag::MASK, 7, U),
        (tag::OTHER, 0, U),
    ]);
    let at = vfs.resolve(&K, &vfs.root(), "home").unwrap();
    vfs.open(&K, &at, "shared", makes(owned(&BOB, 0o600))).unwrap();
    let shared = vfs.resolve(&K, &at, "shared").unwrap();
    attributes::set(&BOB, &shared, acl::ACCESS, &groups, Setting::Either).unwrap();
    assert_eq!(shared.node.access().mode, 0o670);
    assert!(ALICE.check(&*shared.node, want::READ).is_ok());
    assert_eq!(ALICE.check(&*shared.node, want::WRITE), Err(Error::Denied));
    // In a matching group whose entries do not give it, the others'
    // bits do not count either.
    shared.node.set_access(&AccessChange { mode: Some(0o674), ..AccessChange::default() }).unwrap();
    let in_100 = Who {
        user: 2000,
        group: 2000,
        groups: &[100],
        bypass: false,
        file_mask: 0,
        absolute_links_leave: false,
        inside: None,
    };
    assert_eq!(in_100.check(&*shared.node, want::WRITE), Err(Error::Denied));
    // A list the mode says all of goes, and sets the mode.
    let same = acl_value(&[(tag::USER_OBJ, 7, U), (tag::GROUP_OBJ, 5, U), (tag::OTHER, 0, U)]);
    attributes::set(&BOB, &shared, acl::ACCESS, &same, Setting::Either).unwrap();
    assert_eq!(shared.node.access().mode, 0o750);
    assert_eq!(shared.node.get_attribute(acl::ACCESS), Err(Error::NoAttribute));
    assert_eq!(ALICE.check(&*shared.node, want::READ), Err(Error::Denied));
    // A default list is a directory's alone.
    assert_eq!(
        attributes::set(&BOB, &shared, acl::DEFAULT, &good, Setting::Either),
        Err(Error::Denied)
    );
}

#[test]
fn what_is_made_takes_its_directorys_default_list() {
    const U: u32 = u32::MAX;
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "project", owned(&ALICE, 0o755)).unwrap();
    let project = vfs.resolve(&K, &root, "project").unwrap();
    let default = acl_value(&[
        (tag::USER_OBJ, 7, U),
        (tag::USER, 7, 1001),
        (tag::GROUP_OBJ, 5, U),
        (tag::MASK, 7, U),
        (tag::OTHER, 5, U),
    ]);
    attributes::set(&ALICE, &project, acl::DEFAULT, &default, Setting::Either).unwrap();
    // The file mode mask plays no part: the list masks the mode.
    let masked = Who { file_mask: 0o077, ..ALICE };
    vfs.open(&masked, &project, "plan", makes(owned(&ALICE, 0o666))).unwrap();
    let plan = vfs.resolve(&K, &project, "plan").unwrap().node;
    assert_eq!(plan.access().mode, 0o664);
    let list = Acl::parse(&plan.get_attribute(acl::ACCESS).unwrap()).unwrap().unwrap();
    assert!(list.entries().contains(&acl::Entry { tag: tag::USER, perm: 7, id: 1001 }));
    assert!(BOB.check(&*plan, want::READ | want::WRITE).is_ok());
    assert_eq!(BOB.check(&*plan, want::EXECUTE), Err(Error::Denied));
    assert_eq!(plan.get_attribute(acl::DEFAULT), Err(Error::NoAttribute));
    // A directory takes the default list too, and passes it on.
    vfs.make_directory(&masked, &project, "notes", owned(&ALICE, 0o777)).unwrap();
    let notes = vfs.resolve(&K, &project, "notes").unwrap().node;
    assert_eq!(notes.access().mode, 0o775);
    assert_eq!(notes.get_attribute(acl::DEFAULT).unwrap(), default);
    // Without one, the mask counts.
    vfs.make_directory(&K, &root, "plain", owned(&ALICE, 0o755)).unwrap();
    vfs.open(&masked, &root, "plain/lone", makes(owned(&ALICE, 0o666))).unwrap();
    let lone = vfs.resolve(&K, &root, "plain/lone").unwrap().node;
    assert_eq!(lone.access().mode, 0o600);
    assert_eq!(lone.get_attribute(acl::ACCESS), Err(Error::NoAttribute));
    // A link takes none, and keeps 0777.
    vfs.make_link(&masked, &project, "link", "plan", owned(&ALICE, 0o777)).unwrap();
    let link = vfs.resolve_link(&K, &project, "link").unwrap().node;
    assert_eq!(link.access().mode, 0o777);
    assert_eq!(link.get_attribute(acl::ACCESS), Err(Error::NoAttribute));
}

#[test]
fn user_attributes_follow_the_files_modes() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "tmp", Access { mode: 0o1777, ..DIR }).unwrap();
    let at = alices_file(&vfs, "tmp/notes");
    let file = &*at.node;
    let name = b"user.origin";
    assert_eq!(attributes::get(&ALICE, file, name), Err(Error::NoAttribute));
    attributes::set(&ALICE, &at, name, b"wonderland", Setting::Create).unwrap();
    assert_eq!(attributes::set(&ALICE, &at, name, b"x", Setting::Create), Err(Error::Exists));
    assert_eq!(
        attributes::set(&ALICE, &at, b"user.none", b"x", Setting::Replace),
        Err(Error::NoAttribute)
    );
    assert_eq!(attributes::get(&ALICE, file, name).unwrap(), b"wonderland");
    // Read with read permission, changed with write: bob has neither.
    assert_eq!(attributes::get(&BOB, file, name), Err(Error::Denied));
    assert_eq!(attributes::set(&BOB, &at, name, b"x", Setting::Either), Err(Error::Denied));
    // Trusted names are the bypass right's, which the others do not see.
    assert_eq!(
        attributes::set(&ALICE, &at, b"trusted.mark", b"1", Setting::Either),
        Err(Error::NotPermitted)
    );
    attributes::set(&CAROL, &at, b"trusted.mark", b"1", Setting::Either).unwrap();
    assert_eq!(attributes::get(&ALICE, file, b"trusted.mark"), Err(Error::NoAttribute));
    assert_eq!(attributes::list(&ALICE, file).unwrap(), b"user.origin\0");
    assert_eq!(attributes::list(&CAROL, file).unwrap(), b"user.origin\0trusted.mark\0");
    // Names: none past 255 bytes, none of a namespace no one knows.
    let long = [b'a'; 256];
    assert_eq!(attributes::get(&ALICE, file, &long), Err(Error::OutOfRange));
    assert_eq!(attributes::get(&ALICE, file, b"os2.x"), Err(Error::NotSupported));
    assert_eq!(attributes::get(&ALICE, file, b"user."), Err(Error::InvalidArgument));
    // In a sticky directory only its owner changes a directory's.
    vfs.make_directory(&ALICE, &root, "tmp/d", owned(&ALICE, 0o1777)).unwrap();
    let dir = vfs.resolve(&K, &root, "tmp/d").unwrap();
    assert_eq!(attributes::set(&BOB, &dir, name, b"x", Setting::Either), Err(Error::NotPermitted));
    attributes::set(&ALICE, &dir, name, b"x", Setting::Either).unwrap();
    attributes::remove(&ALICE, &at, name).unwrap();
    assert_eq!(attributes::remove(&ALICE, &at, name), Err(Error::NoAttribute));
    // A tmpfs charges them to its limit, and gives them back.
    let small = Vfs::new(tmpfs(4096), "tmpfs").unwrap();
    let small_root = small.root();
    small.open(&K, &small_root, "f", create()).unwrap();
    let f = small.resolve(&K, &small_root, "f").unwrap();
    let big = std::vec![7u8; 5000];
    assert_eq!(attributes::set(&K, &f, b"user.big", &big, Setting::Either), Err(Error::NoSpace));
    attributes::set(&K, &f, b"user.big", &big[..3000], Setting::Either).unwrap();
    attributes::remove(&K, &f, b"user.big").unwrap();
    attributes::set(&K, &f, b"user.big", &big[..4000], Setting::Either).unwrap();
}

/// A directory attached with only some names (ADR 0473) shows those and
/// nothing past them: not by a lookup, a listing, `..` from beneath one,
/// a capability opened on it, or a name made or moved into it.
#[test]
fn a_view_attaches_a_directory_with_only_some_names() {
    let vfs = vfs();
    let root = vfs.root();
    vfs.make_directory(&K, &root, "top", owned(&ALICE, 0o755)).unwrap();
    for name in ["@system", "@snapshots", "@users"] {
        vfs.make_directory(&ALICE, &root, &format!("top/{name}"), owned(&ALICE, 0o755)).unwrap();
    }
    write(&vfs, &root, "top/@users/diary", b"mine").unwrap();
    write(&vfs, &root, "top/@system/kernel", b"k").unwrap();
    let top = vfs.open(&ALICE, &root, "top", OpenFlags::default()).unwrap();
    let view = vfs.make_view(&ALICE, 1, 0).unwrap();

    // What a name is checked as, and a file is no directory.
    let attach = |path, names: &[&str]| vfs.attach_names(&view, path, &top, &ALICE, RW, names);
    assert_eq!(attach("v1", &[]), Err(Error::InvalidArgument));
    assert_eq!(
        attach("v2", &["@system"; crate::named::NAMES_MAX + 1]),
        Err(Error::InvalidArgument)
    );
    assert_eq!(attach("v3", &["a/b"]), Err(Error::BadName));
    assert_eq!(attach("v4", &[".."]), Err(Error::BadName));
    let file = vfs.open(&ALICE, &root, "top/@system/kernel", OpenFlags::default()).unwrap();
    assert_eq!(
        vfs.attach_names(&view, "v5", &file, &ALICE, RW, &["kernel"]),
        Err(Error::NotDirectory)
    );
    attach("volumes/root", &["@system", "@snapshots"]).unwrap();

    // Only its names, listed and found; beneath one, all of it.
    let mut listed =
        names(&vfs, &vfs.open(&ALICE, &view, "volumes/root", OpenFlags::default()).unwrap());
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        listed,
        [("@snapshots", Kind::Directory), ("@system", Kind::Directory)]
            .map(|(n, k)| (String::from(n), k))
    );
    assert_eq!(vfs.stat(&ALICE, &view, "volumes/root/@system/kernel").unwrap().size, 1);
    assert_eq!(vfs.stat(&ALICE, &view, "volumes/root/@users").err(), Some(Error::NotFound));
    assert_eq!(vfs.stat(&ALICE, &view, "volumes/root/@users/diary").err(), Some(Error::NotFound));
    // `..` from beneath a name comes back to it, and finds no more.
    assert_eq!(
        vfs.stat(&ALICE, &view, "volumes/root/@system/../@users").err(),
        Some(Error::NotFound)
    );
    // A capability opened on it is it too.
    let cap = vfs.open(&ALICE, &view, "volumes/root", OpenFlags::default()).unwrap();
    assert_eq!(vfs.stat(&ALICE, &cap, "@users").err(), Some(Error::NotFound));
    assert!(vfs.stat(&ALICE, &cap, "../root").is_err());
    let system = vfs.open(&ALICE, &cap, "@system", OpenFlags::default()).unwrap();
    assert_eq!(vfs.stat(&ALICE, &system, "../@users").err(), Some(Error::Outside));

    // Nothing else made in it, nor removed, nor moved out or in.
    assert_eq!(
        vfs.make_directory(&ALICE, &view, "volumes/root/@new", DIR),
        Err(Error::NotPermitted)
    );
    assert_eq!(write(&vfs, &view, "volumes/root/loose", b"x"), Err(Error::NotPermitted));
    assert_eq!(vfs.remove(&ALICE, &view, "volumes/root/@users/diary"), Err(Error::NotFound));
    assert_eq!(
        vfs.rename(&ALICE, &view, "volumes/root/@snapshots", &ALICE, &view, "volumes/root/@users"),
        Err(Error::NotPermitted)
    );
    assert_eq!(
        vfs.rename(&ALICE, &view, "volumes/root/@users", &ALICE, &view, "volumes/root/@old"),
        Err(Error::NotFound)
    );
    // Beneath a name, as anywhere; and a name may be made again in it.
    write(&vfs, &view, "volumes/root/@system/new", b"n").unwrap();
    vfs.rename(
        &ALICE,
        &view,
        "volumes/root/@system/new",
        &ALICE,
        &view,
        "volumes/root/@system/newer",
    )
    .unwrap();
    vfs.remove(&ALICE, &view, "volumes/root/@system/newer").unwrap();
    vfs.remove(&ALICE, &view, "volumes/root/@snapshots").unwrap();
    vfs.make_directory(&ALICE, &view, "volumes/root/@snapshots", DIR).unwrap();
    // The rest stays as it was.
    assert_eq!(
        read_all(
            &root.node.lookup("top").unwrap().lookup("@users").unwrap().lookup("diary").unwrap()
        ),
        b"mine"
    );
}

// Owner records and the mapped gate (ADR 0632).

mod owner_records {
    use std::vec::Vec;

    use super::{DIR, FILE, K, makes, opens, vfs};
    use crate::mount::{Location, OpenFlags, Vfs};
    use crate::owners::{
        CAPABILITY, IdMap, IdRange, InsideWho, OVERFLOW_ID, OwnerCell, OwnerRecord, RANGES_MAX,
        RECORD, RECORD_MAX, UNMAPPED, forced_mode, lift_real, lower_real, remove_privileges,
        set_access,
    };
    use crate::synthetic::{FixedDir, SyntheticFs};
    use crate::{
        Access, AccessChange, Error, FsKind, Kind, Node, NodeRef, Result, Setting, Stat, Who,
        attributes, mem, want,
    };

    /// The person: user and group 1000.
    const PERSON: u32 = 1000;
    /// Every capability, as the map's root has them.
    const ALL: u64 = (1 << 41) - 1;

    fn ranges(list: &[(u32, u32, u32)]) -> mem::KVec<IdRange> {
        let mut out = mem::vec();
        for &(inside, outside, count) in list {
            mem::push(&mut out, IdRange { inside, outside, count }).unwrap();
        }
        out
    }

    /// A rootless container's map: the person is root inside, and 65536
    /// ids from 100000 are 1 to 65536.
    fn map() -> IdMap {
        let list = [(0, PERSON, 1), (1, 100_000, 65536)];
        IdMap::new(ranges(&list), ranges(&list), PERSON, PERSON).unwrap()
    }

    fn inside(map: &IdMap, user: u32, capabilities: u64) -> InsideWho<'_> {
        InsideWho { map, user, group: user, groups: &[], capabilities, within: None }
    }

    /// The person acting through a capability with a map, as `inside`.
    fn mapped(inside: InsideWho<'_>) -> Who<'_> {
        Who {
            user: PERSON,
            group: PERSON,
            groups: &[],
            bypass: false,
            file_mask: 0o022,
            absolute_links_leave: false,
            inside: Some(inside),
        }
    }

    fn record(text: &str) -> Option<OwnerRecord> {
        OwnerRecord::parse(text.as_bytes())
    }

    fn has_record_name(names: &[u8]) -> bool {
        names.windows(RECORD.len()).any(|w| w == RECORD)
    }

    #[test]
    fn records_parse_and_format_as_containers_storage_has_them() {
        let kinds = [
            ("file", Kind::File, 0, 0),
            ("dir", Kind::Directory, 0, 0),
            ("symlink", Kind::Symlink, 0, 0),
            ("pipe", Kind::Pipe, 0, 0),
            ("socket", Kind::Socket, 0, 0),
            ("block-8-1", Kind::BlockDevice, 8, 1),
            ("char-1-3", Kind::CharDevice, 1, 3),
        ];
        for (name, kind, major, minor) in kinds {
            let text = std::format!("33:44:4755:{name}");
            let parsed = record(&text).unwrap();
            let expected =
                OwnerRecord { uid: 33, gid: 44, mode: 0o4755, kind: Some(kind), major, minor };
            assert_eq!(parsed, expected);
            let mut out = [0; RECORD_MAX];
            let len = parsed.format(&mut out);
            assert_eq!(&out[..len], text.as_bytes());
        }
        // Three parts: the node shows its own kind. A fifth part is left
        // for later formats, and bits past the mode's are dropped.
        let three = record("0:0:0644").unwrap();
        assert_eq!(three.kind, None);
        let mut out = [0; RECORD_MAX];
        let len = three.format(&mut out);
        assert_eq!(&out[..len], b"0:0:0644");
        assert_eq!(record("1:2:1777:dir:later").unwrap().mode, 0o1777);
        assert_eq!(record("1:2:100644:file").unwrap().mode, 0o644);
        assert_eq!(record("1:2:3:filesystem").unwrap().kind, Some(Kind::File));
        let widest = record("4294967295:4294967295:7777:block-4294967295-4294967295").unwrap();
        assert_eq!(widest.format(&mut out), 54);
        for garbage in [
            "",
            "0:0",
            "x:0:0644",
            "0:-1:0644",
            "0:0:0648",
            "0:0:0644:door",
            "0:0:0644:char-1",
            "0:0:0644:block-x-1",
            "4294967296:0:0644",
            "0: 0:0644",
            "0:0:0644:charm-1-2",
        ] {
            assert_eq!(record(garbage), None, "{garbage}");
        }
        assert_eq!(OwnerRecord::parse(&[0xff, b':', b'0', b':', b'0']), None);
    }

    /// A device whose open makes another, as `ptmx`'s makes a terminal.
    struct Maker(NodeRef);

    /// What [`Maker`] makes, with the record it was last given.
    struct MadeDevice(std::sync::Mutex<Vec<u8>>);

    fn device() -> Stat {
        Stat {
            kind: Kind::CharDevice,
            size: 0,
            allocated: 0,
            id: 9,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    impl Node for Maker {
        fn stat(&self) -> Stat {
            device()
        }

        fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
            Ok(Some(self.0.clone()))
        }

        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
    }

    impl Node for MadeDevice {
        fn stat(&self) -> Stat {
            device()
        }

        fn access(&self) -> Access {
            Access { owner: PERSON, group: PERSON, mode: 0o600 }
        }

        fn made_by_open(&self) -> bool {
            true
        }

        fn set_attribute(&self, name: &[u8], value: &[u8], _how: Setting) -> Result<()> {
            assert_eq!(name, RECORD);
            *self.0.lock().unwrap() = value.to_vec();
            Ok(())
        }

        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
    }

    #[test]
    fn what_an_open_makes_is_the_callers_inside_the_map() {
        let made = mem::arc(MadeDevice(std::sync::Mutex::default())).unwrap();
        let root = FixedDir::new(1).unwrap();
        let maker: NodeRef = mem::arc(Maker(made.clone())).unwrap();
        root.add("ptmx", maker).unwrap();
        let vfs = Vfs::new(SyntheticFs::make(FsKind::Dev, root).unwrap(), "devpts").unwrap();
        let both = want::READ | want::WRITE;
        let shown = |who: &Who| {
            made.0.lock().unwrap().clear();
            vfs.open(who, &vfs.root(), "ptmx", opens(both)).unwrap();
            std::string::String::from_utf8(made.0.lock().unwrap().clone()).unwrap()
        };
        let map = map();
        assert_eq!(shown(&mapped(inside(&map, 33, 0))), "33:33:0600:char-0-0");
        assert_eq!(shown(&mapped(inside(&map, 0, ALL))), "0:0:0600:char-0-0");
        // Outside a map, and for the maker standing as themselves, the real
        // owner says it all.
        assert_eq!(shown(&Who { inside: None, ..mapped(inside(&map, 0, 0)) }), "");
        let own = [(PERSON, PERSON, 1)];
        let own = IdMap::new(ranges(&own), ranges(&own), PERSON, PERSON).unwrap();
        assert_eq!(shown(&mapped(inside(&own, PERSON, 0))), "");
    }

    #[test]
    fn maps_refuse_what_linux_refuses() {
        let new = |users: &[(u32, u32, u32)], groups: &[(u32, u32, u32)]| {
            IdMap::new(ranges(users), ranges(groups), PERSON, PERSON).map(drop)
        };
        assert_eq!(new(&[(0, 1000, 1)], &[]), Ok(()));
        assert_eq!(new(&[], &[(0, 1000, 1)]), Err(Error::InvalidArgument));
        assert_eq!(new(&[(0, 1000, 0)], &[]), Err(Error::InvalidArgument));
        assert_eq!(new(&[(u32::MAX, 1000, 2)], &[]), Err(Error::InvalidArgument));
        assert_eq!(new(&[(0, u32::MAX, 2)], &[]), Err(Error::InvalidArgument));
        assert_eq!(new(&[(u32::MAX, 1000, 1)], &[]), Err(Error::InvalidArgument));
        assert_eq!(new(&[(u32::MAX - 1, 1000, 1)], &[]), Ok(()));
        assert_eq!(new(&[(10, 1000, 5), (0, 2000, 11)], &[]), Err(Error::InvalidArgument));
        assert_eq!(new(&[(10, 1000, 5), (0, 2000, 10)], &[]), Ok(()));
        assert_eq!(new(&[(0, 1000, 1)], &[(5, 0, 1), (5, 9, 1)]), Err(Error::InvalidArgument));
        let many: std::vec::Vec<_> = (0..=RANGES_MAX as u32).map(|n| (n, n, 1)).collect();
        assert_eq!(new(&many[..RANGES_MAX], &[]), Ok(()));
        assert_eq!(new(&many, &[]), Err(Error::InvalidArgument));
        // The person shows as the inside id the map gives them, anyone
        // else as the overflow id.
        let map = map();
        assert_eq!((map.user_inside(PERSON), map.group_inside(PERSON)), (0, 0));
        assert_eq!((map.user_inside(100_000), map.user_inside(0)), (OVERFLOW_ID, OVERFLOW_ID));
        assert!(map.has_user(65536) && !map.has_user(65537) && map.has_group(0));
        let elsewhere = IdMap::new(ranges(&[(0, 5, 1)]), ranges(&[]), PERSON, PERSON).unwrap();
        assert_eq!(elsewhere.user_inside(PERSON), OVERFLOW_ID);
    }

    #[test]
    fn a_pending_map_holds_nothing_until_its_ranges_are_set_once() {
        let map = IdMap::pending(PERSON, PERSON);
        assert!(map.users().is_empty() && map.groups().is_empty());
        assert!(!map.has_user(0) && !map.has_group(0));
        assert_eq!((map.user_inside(PERSON), map.group_inside(PERSON)), (OVERFLOW_ID, OVERFLOW_ID));
        // Ranges Linux refuses are refused, and set nothing.
        assert_eq!(map.set_users(ranges(&[])), Err(Error::InvalidArgument));
        assert_eq!(map.set_users(ranges(&[(0, 1000, 0)])), Err(Error::InvalidArgument));
        assert_eq!(map.set_users(ranges(&[(0, 1000, 2), (1, 5, 1)])), Err(Error::InvalidArgument));
        assert!(map.users().is_empty());
        // Users and groups are set apart, each once.
        assert_eq!(map.set_users(ranges(&[(5, 1000, 1), (0, 100_000, 5)])), Ok(()));
        assert!(map.has_user(4) && map.has_user(5) && !map.has_group(0));
        assert_eq!(map.users()[0].inside, 0);
        assert_eq!(map.set_users(ranges(&[(0, 1000, 1)])), Err(Error::NotPermitted));
        assert_eq!(map.set_groups(ranges(&[(0, 1000, 1)])), Ok(()));
        assert_eq!(map.set_groups(ranges(&[(0, 1000, 1)])), Err(Error::NotPermitted));
        assert_eq!((map.user_inside(PERSON), map.group_inside(PERSON)), (5, 0));
        assert_eq!(map.user_of(100_001), None);
        assert_eq!(map.user_of(PERSON), Some(5));
    }

    #[test]
    fn the_mapped_gate_checks_as_generic_permission() {
        let map = map();
        let file = |owner, group, mode| Access { owner, group, mode };
        let (r, w, x) = (want::READ, want::WRITE, want::EXECUTE);
        let (dac, search) = (1 << 1, 1 << 2);
        // What the node shows, its kind, who asks with which
        // capabilities, what they ask, and what Linux answers.
        let table = [
            (file(33, 33, 0o640), Kind::File, 33, 0, r | w, true),
            (file(33, 33, 0o640), Kind::File, 34, 0, r, false),
            (file(33, 34, 0o640), Kind::File, 34, 0, r, true),
            (file(33, 34, 0o640), Kind::File, 34, 0, w, false),
            (file(33, 33, 0o604), Kind::File, 35, 0, r, true),
            // The owner's bits decide for the owner, even when the
            // others' would give more.
            (file(33, 33, 0o047), Kind::File, 33, 0, r, false),
            (file(33, 33, 0o000), Kind::File, 34, dac, r | w, true),
            (file(33, 33, 0o000), Kind::File, 34, dac, x, false),
            (file(33, 33, 0o001), Kind::File, 34, dac, x, true),
            (file(33, 33, 0o000), Kind::Directory, 34, dac, x | w, true),
            (file(33, 33, 0o000), Kind::File, 34, search, r, true),
            (file(33, 33, 0o000), Kind::File, 34, search, w, false),
            (file(33, 33, 0o000), Kind::Directory, 34, search, r | x, true),
            (file(33, 33, 0o000), Kind::Directory, 34, search, w | x, false),
            // A capability counts only over a node the map holds.
            (file(70000, 33, 0o000), Kind::File, 0, ALL, r, false),
            (file(33, 70000, 0o000), Kind::File, 0, ALL, r, false),
            (file(70000, 33, 0o004), Kind::File, 0, ALL, r, true),
        ];
        for (n, &(access, kind, user, caps, asked, allowed)) in table.iter().enumerate() {
            let who = inside(&map, user, caps);
            assert_eq!(who.may(access, kind, asked), allowed, "row {n}");
        }
        // chown and chmod inside.
        let root = inside(&map, 0, ALL);
        let www = inside(&map, 33, 0);
        let shown = file(33, 33, 0o2755);
        let to = |owner| AccessChange { owner: Some(owner), ..AccessChange::default() };
        assert_eq!(root.may_change(shown, to(70000)), Err(Error::InvalidArgument));
        assert!(root.may_change(shown, to(34)).is_ok());
        assert_eq!(www.may_change(shown, to(34)), Err(Error::NotPermitted));
        let chmod = AccessChange { mode: Some(0o2777), ..AccessChange::default() };
        assert_eq!(www.may_change(shown, chmod).unwrap().mode, Some(0o2777));
        let other_group = file(33, 50, 0o755);
        assert_eq!(www.may_change(other_group, chmod).unwrap().mode, Some(0o777));
        assert_eq!(inside(&map, 34, 0).may_change(shown, chmod), Err(Error::NotPermitted));
        assert_eq!(forced_mode(Kind::Directory, 0o755), 0o700);
        assert_eq!(forced_mode(Kind::File, 0o644), 0o600);
        assert_eq!(forced_mode(Kind::File, 0o744), 0o700);
        assert_eq!(forced_mode(Kind::Symlink, 0o777), 0o777);
    }

    /// A keep-id map: the person is 1000 inside, root and the ids around
    /// them stand for 100000 onward.
    fn keep_id() -> IdMap {
        let list = [(0, 100_000, 1000), (1000, PERSON, 1), (1001, 101_000, 64535)];
        IdMap::new(ranges(&list), ranges(&list), PERSON, PERSON).unwrap()
    }

    #[test]
    fn the_makers_own_files_keep_no_record_under_keep_id() {
        let vfs = vfs();
        let root = vfs.root();
        let person = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "home", person).unwrap();
        let map = keep_id();
        let maker = inside(&map, 1000, 0);
        assert!(maker.is_maker());
        assert!(!inside(&map, 0, ALL).is_maker() && !inside(&map, 1001, 0).is_maker());
        // Nor are the person with another group, whose files show that group,
        // and a caller in a map below, though it stands for the maker.
        assert!(!InsideWho { group: 1001, ..maker }.is_maker());
        let own = [(0, 0, 65536)];
        let below = IdMap::new(ranges(&own), ranges(&own), PERSON, PERSON).unwrap();
        assert!(!InsideWho { within: Some(&below), ..maker }.is_maker());
        // The default map's maker is the container's root, whose files keep
        // records.
        assert!(!inside(&self::map(), 0, ALL).is_maker());
        // A file and a folder the maker makes are as they would be outside:
        // the mode asked for less the umask, and no record.
        let as_maker = mapped(maker);
        vfs.open(&as_maker, &root, "home/notes", makes(Access { mode: 0o666, ..person })).unwrap();
        vfs.make_directory(&as_maker, &root, "home/src", Access { mode: 0o777, ..person }).unwrap();
        let notes = vfs.resolve(&K, &root, "home/notes").unwrap();
        let src = vfs.resolve(&K, &root, "home/src").unwrap();
        assert_eq!(notes.node.access(), Access { mode: 0o644, ..person });
        assert_eq!(src.node.access(), Access { mode: 0o755, ..person });
        assert_eq!(notes.node.get_attribute(RECORD).err(), Some(Error::NoAttribute));
        assert_eq!(maker.shown(&*notes.node), Access { owner: 1000, group: 1000, mode: 0o644 });
        // Its chmod sets the real mode and writes no record.
        let chmod = |mode| AccessChange { mode: Some(mode), ..AccessChange::default() };
        set_access(&as_maker, &maker, &*notes.node, chmod(0o600)).unwrap();
        assert_eq!(notes.node.access().mode, 0o600);
        assert_eq!(notes.node.get_attribute(RECORD).err(), Some(Error::NoAttribute));
        // What the container's root makes keeps its record and the forced
        // mode, and stays root's inside: the maker may not chmod it.
        let as_root = mapped(inside(&map, 0, ALL));
        vfs.open(&as_root, &root, "home/root", makes(Access { mode: 0o644, ..person })).unwrap();
        let made = vfs.resolve(&K, &root, "home/root").unwrap();
        assert_eq!(made.node.access(), Access { mode: 0o600, ..person });
        assert_eq!(&made.node.get_attribute(RECORD).unwrap()[..], b"0:0:0644:file");
        let theirs = set_access(&as_maker, &maker, &*made.node, chmod(0o666));
        assert_eq!(theirs, Err(Error::NotPermitted));
        // A chown by the maker still goes in a record.
        let chown = AccessChange::chown(Kind::File, Some(1000), Some(1000));
        set_access(&as_maker, &maker, &*notes.node, chown).unwrap();
        assert_eq!(&notes.node.get_attribute(RECORD).unwrap()[..], b"1000:1000:0600:file");
    }

    #[test]
    fn a_change_through_the_map_takes_the_set_ids_and_capabilities_away() {
        let vfs = vfs();
        let root = vfs.root();
        let person = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "box", person).unwrap();
        vfs.open(&K, &root, "box/tool", makes(Access { mode: 0o600, ..person })).unwrap();
        let tool = vfs.resolve(&K, &root, "box/tool").unwrap();
        let set = |record: &[u8]| {
            tool.node.set_attribute(RECORD, record, Setting::Either).unwrap();
            tool.node.set_attribute(CAPABILITY, b"caps", Setting::Either).unwrap();
        };
        let has = || tool.node.get_attribute(CAPABILITY).is_ok();
        let record = || tool.node.get_attribute(RECORD).unwrap();
        let map = map();
        let www = mapped(inside(&map, 33, 0));
        // Root's program, which anyone may write: www's write leaves it to
        // run as whoever runs it.
        set(b"0:0:6777:file");
        tool.contents_change(false).unwrap();
        assert_eq!((record(), has()), (b"0:0:6777:file".to_vec(), true));
        tool.contents_change(true).unwrap();
        assert_eq!((record(), has()), (b"0:0:0777:file".to_vec(), false));
        // Set again, by a chmod or an attribute alone, each is taken again;
        // a set-group-ID bit its group may not run stays.
        set(b"0:0:2766:file");
        tool.contents_change(true).unwrap();
        assert_eq!((record(), has()), (b"0:0:2766:file".to_vec(), false));
        tool.contents_change(true).unwrap();
        let chmod = AccessChange { mode: Some(0o4777), ..AccessChange::default() };
        let as_root = mapped(inside(&map, 0, ALL));
        set_access(&as_root, &as_root.inside.unwrap(), &*tool.node, chmod).unwrap();
        tool.contents_change(true).unwrap();
        assert_eq!(record(), b"0:0:0777:file");
        tool.contents_change(true).unwrap();
        tool.node.set_attribute(CAPABILITY, b"caps", Setting::Create).unwrap();
        tool.contents_change(true).unwrap();
        assert!(!has());
        // An open that cuts the file, by the map's root too, and outside the
        // map not.
        let cuts = OpenFlags { truncate: true, ..opens(want::WRITE) };
        for who in [&www, &as_root] {
            set(b"0:0:4777:file");
            vfs.open(who, &root, "box/tool", cuts).unwrap();
            assert_eq!((record(), has()), (b"0:0:0777:file".to_vec(), false));
        }
        set(b"0:0:4777:file");
        vfs.open(&K, &root, "box/tool", cuts).unwrap();
        assert_eq!((record(), has()), (b"0:0:4777:file".to_vec(), true));
    }

    /// A file that counts how often its attributes are read.
    struct Counted {
        cell: OwnerCell,
        reads: std::sync::atomic::AtomicU32,
    }

    impl Node for Counted {
        fn stat(&self) -> Stat {
            Stat { kind: Kind::File, ..device() }
        }

        fn get_attribute(&self, _name: &[u8]) -> Result<mem::KVec<u8>> {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Err(Error::NoAttribute)
        }

        fn owner_record(&self) -> Option<OwnerRecord> {
            self.cell.get(9, || self.get_attribute(RECORD))
        }

        fn owner_cell(&self) -> Option<&OwnerCell> {
            Some(&self.cell)
        }

        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
    }

    #[test]
    fn writes_look_for_privileges_once_until_an_attribute_changes() {
        let file = Counted { cell: OwnerCell::unread(), reads: 0.into() };
        for _ in 0..3 {
            remove_privileges(&file).unwrap();
        }
        assert_eq!(file.reads.load(std::sync::atomic::Ordering::Relaxed), 2);
        file.cell.forget();
        for _ in 0..3 {
            remove_privileges(&file).unwrap();
        }
        assert_eq!(file.reads.load(std::sync::atomic::Ordering::Relaxed), 4);
    }

    /// A file whose attributes' look and removal answer what they are
    /// given.
    struct Answers {
        cell: OwnerCell,
        looked: Result<()>,
        removed: Result<()>,
        looks: std::sync::atomic::AtomicU32,
    }

    impl Node for Answers {
        fn stat(&self) -> Stat {
            Stat { kind: Kind::File, ..device() }
        }

        fn get_attribute(&self, _name: &[u8]) -> Result<mem::KVec<u8>> {
            self.looks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.looked.map(|()| mem::vec())
        }

        fn remove_attribute(&self, _name: &[u8]) -> Result<()> {
            self.removed
        }

        fn owner_record(&self) -> Option<OwnerRecord> {
            None
        }

        fn owner_cell(&self) -> Option<&OwnerCell> {
            Some(&self.cell)
        }

        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
    }

    #[test]
    fn a_write_fails_for_a_privilege_that_stays_and_not_for_a_look_that_fails() {
        let file = |looked, removed| Answers {
            cell: OwnerCell::unread(),
            looked,
            removed,
            looks: 0.into(),
        };
        for refused in [Error::NotPermitted, Error::Denied, Error::Io, Error::Interrupted] {
            // Looked for again at the next write: it may be there.
            let unread = file(Err(refused), Err(Error::Io));
            assert_eq!(remove_privileges(&unread), Ok(()), "{refused:?}");
            assert_eq!(remove_privileges(&unread), Ok(()), "{refused:?}");
            assert_eq!(unread.looks.load(std::sync::atomic::Ordering::Relaxed), 2);
            assert_eq!(remove_privileges(&file(Ok(()), Err(refused))), Err(refused));
        }
        assert_eq!(remove_privileges(&file(Ok(()), Err(Error::NoAttribute))), Ok(()));
        assert_eq!(remove_privileges(&file(Ok(()), Ok(()))), Ok(()));
    }

    #[test]
    fn a_mapped_tree_shows_and_keeps_records() {
        let vfs = vfs();
        let root = vfs.root();
        let person = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "box", person).unwrap();
        vfs.open(&K, &root, "box/plain", makes(Access { mode: 0o644, ..person })).unwrap();
        vfs.open(&K, &root, "box/others", makes(FILE)).unwrap();
        let map = map();
        let as_root = mapped(inside(&map, 0, ALL));
        let plain = vfs.resolve(&K, &root, "box/plain").unwrap();
        let others = vfs.resolve(&K, &root, "box/others").unwrap();
        let shown = |at: &Location| inside(&map, 0, 0).shown(&*at.node);
        // No record: the person shows as root inside, others as the
        // overflow id, with the real mode.
        assert_eq!(shown(&plain), Access { owner: 0, group: 0, mode: 0o644 });
        let overflow = Access { owner: OVERFLOW_ID, group: OVERFLOW_ID, mode: 0o644 };
        assert_eq!(shown(&others), overflow);
        // What is made through the map gets a record of the caller's
        // inside ids and the mode less the umask; the node is the
        // person's, with the forced mode.
        let www = mapped(inside(&map, 33, 0));
        let made = makes(Access { mode: 0o666, ..person });
        assert_eq!(vfs.open(&www, &root, "box/new", made).err(), Some(Error::Denied));
        vfs.open(&as_root, &root, "box/new", made).unwrap();
        let new = vfs.resolve(&K, &root, "box/new").unwrap();
        assert_eq!(new.node.access(), Access { mode: 0o600, ..person });
        assert_eq!(&new.node.get_attribute(RECORD).unwrap()[..], b"0:0:0644:file");
        // chown writes the record and leaves the real owner.
        let chown = AccessChange::chown(Kind::File, Some(33), Some(33));
        let root_inside = as_root.inside.unwrap();
        set_access(&as_root, &root_inside, &*new.node, chown).unwrap();
        assert_eq!(new.node.access().owner, PERSON);
        assert_eq!(&new.node.get_attribute(RECORD).unwrap()[..], b"33:33:0644:file");
        assert!(vfs.open(&www, &root, "box/new", opens(want::WRITE)).is_ok());
        let nobody = mapped(inside(&map, 34, 0));
        let denied = vfs.open(&nobody, &root, "box/new", opens(want::WRITE));
        assert_eq!(denied.err(), Some(Error::Denied));
        // chmod moves the real mode toward the forced one.
        let chmod = AccessChange { mode: Some(0o755), ..AccessChange::default() };
        set_access(&www, &www.inside.unwrap(), &*new.node, chmod).unwrap();
        assert_eq!(new.node.access().mode, 0o700);
        assert_eq!(&new.node.get_attribute(RECORD).unwrap()[..], b"33:33:0755:file");
        // Only the person's own files take a record.
        let theirs = set_access(&as_root, &root_inside, &*others.node, chown);
        assert_eq!(theirs, Err(Error::NotPermitted));
        // The record's name is hidden through the map.
        assert!(!has_record_name(&attributes::list(&as_root, &*new.node).unwrap()));
        assert!(has_record_name(&attributes::list(&K, &*new.node).unwrap()));
        assert_eq!(attributes::get(&as_root, &*new.node, RECORD).err(), Some(Error::NoAttribute));
        let set = attributes::set(&as_root, &new, RECORD, b"0:0:0777", Setting::Either);
        assert_eq!(set, Err(Error::NotPermitted));
        assert_eq!(attributes::remove(&as_root, &new, RECORD), Err(Error::NoAttribute));
        // A record that does not parse shows the real values.
        new.node.set_attribute(RECORD, b"nonsense", Setting::Either).unwrap();
        assert_eq!(shown(&new), Access { owner: 0, group: 0, mode: 0o700 });
        // A device a record shows does not open.
        new.node.set_attribute(RECORD, b"0:0:0666:char-1-3", Setting::Either).unwrap();
        let device = vfs.open(&as_root, &root, "box/new", opens(want::READ));
        assert_eq!(device.err(), Some(Error::Denied));
        assert!(vfs.open(&K, &root, "box/new", opens(want::READ)).is_ok());
        // A sticky directory as shown: only the owner of the file or the
        // directory removes, or one with CAP_FOWNER.
        vfs.make_directory(&as_root, &root, "box/tmp", person).unwrap();
        let tmp = vfs.resolve(&K, &root, "box/tmp").unwrap();
        tmp.node.set_attribute(RECORD, b"0:0:1777:dir", Setting::Either).unwrap();
        vfs.open(&www, &root, "box/tmp/www", makes(Access { mode: 0o644, ..person })).unwrap();
        assert_eq!(vfs.remove(&nobody, &root, "box/tmp/www"), Err(Error::NotPermitted));
        vfs.remove(&www, &root, "box/tmp/www").unwrap();
        // The real gate stays: what the person may not reach, no map
        // reaches.
        vfs.make_directory(&K, &root, "closed", Access { mode: 0o700, ..DIR }).unwrap();
        let in_closed = vfs.open(&as_root, &root, "closed/x", makes(FILE));
        assert_eq!(in_closed.err(), Some(Error::Denied));
    }

    #[test]
    fn only_an_id_the_map_gives_none_matches_no_owner_and_no_group() {
        // A caller the map gives no inside id owns nothing and is in no
        // group, as Linux's unmapped ids match nothing: it gets the others'
        // bits alone, even of a file whose owner and group the map gives
        // none either.
        let map = map();
        let stranger = InsideWho::outside(&map, 1234, 1234);
        let unmapped = |mode| Access { owner: UNMAPPED, group: UNMAPPED, mode };
        assert!(!stranger.may(unmapped(0o660), Kind::File, want::READ));
        assert!(!stranger.may(unmapped(0o664), Kind::File, want::WRITE));
        assert!(stranger.may(unmapped(0o604), Kind::File, want::READ));
        assert!(!stranger.owns(unmapped(0o644)));
        assert!(!stranger.in_group(UNMAPPED));
        let chmod = AccessChange { mode: Some(0o600), ..AccessChange::default() };
        assert_eq!(stranger.may_change(unmapped(0o644), chmod), Err(Error::NotPermitted));
        // The map gives 65534, its nobody, which is no unmapped owner.
        let nobody = inside(&map, OVERFLOW_ID, 0);
        assert!(!nobody.may(unmapped(0o640), Kind::File, want::READ));
        assert!(!nobody.owns(unmapped(0o644)));
        // And a real owner and group of its own: a file that shows 65534
        // because a record or the map says so is nobody's, and only
        // nobody's.
        let nobodys = |mode| Access { owner: OVERFLOW_ID, group: OVERFLOW_ID, mode };
        assert!(nobody.may(nobodys(0o600), Kind::File, want::READ | want::WRITE));
        assert!(nobody.owns(nobodys(0o600)));
        assert!(nobody.in_group(OVERFLOW_ID));
        assert!(!stranger.may(nobodys(0o660), Kind::File, want::READ));
        assert!(!stranger.owns(nobodys(0o600)));
        // Through the vfs: a file of someone else's shows 65534 and is not
        // nobody's; one whose record says 65534 is.
        let vfs = vfs();
        let root = vfs.root();
        let real = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "box", real).unwrap();
        let others = Access { owner: 1234, group: 1234, mode: 0o640 };
        vfs.open(&K, &root, "box/others", makes(others)).unwrap();
        vfs.open(&K, &root, "box/nobodys", makes(Access { mode: 0o600, ..real })).unwrap();
        let others = vfs.resolve(&K, &root, "box/others").unwrap();
        let recorded = vfs.resolve(&K, &root, "box/nobodys").unwrap();
        recorded.node.set_attribute(RECORD, b"65534:65534:0600:file", Setting::Either).unwrap();
        assert_eq!(nobody.shown(&*others.node), nobodys(0o640));
        assert_eq!(nobody.checked(&*others.node), unmapped(0o640));
        assert_eq!(nobody.check(&*others.node, want::READ), Err(Error::Denied));
        assert!(nobody.check(&*recorded.node, want::READ | want::WRITE).is_ok());
        assert_eq!(stranger.check(&*recorded.node, want::READ), Err(Error::Denied));
        // What a caller the map gives no id makes shows 65534.
        let record = stranger.made(&*root.node, Kind::File, 0o644);
        assert_eq!((record.uid, record.gid), (OVERFLOW_ID, OVERFLOW_ID));
    }

    #[test]
    fn a_caller_in_no_map_acts_as_its_own_ids_inside_without_capabilities() {
        // The person is the inside ids the map gives them, anyone else an
        // id it gives none, and neither has a capability inside.
        let map = map();
        let person = InsideWho::outside(&map, PERSON, PERSON);
        assert_eq!(
            person,
            InsideWho { map: &map, user: 0, group: 0, groups: &[], capabilities: 0, within: None }
        );
        let stranger = InsideWho::outside(&map, 1234, 1234);
        assert_eq!((stranger.user, stranger.group), (UNMAPPED, UNMAPPED));
        assert_eq!(stranger.capabilities, 0);
        let vfs = vfs();
        let root = vfs.root();
        let real = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "box", real).unwrap();
        vfs.open(&K, &root, "box/plain", makes(Access { mode: 0o644, ..real })).unwrap();
        vfs.open(&K, &root, "box/www", makes(Access { mode: 0o600, ..real })).unwrap();
        let plain = vfs.resolve(&K, &root, "box/plain").unwrap();
        let www = vfs.resolve(&K, &root, "box/www").unwrap();
        www.node.set_attribute(RECORD, b"33:33:0640:file", Setting::Either).unwrap();
        // Its own files show as its own; another's show as theirs, which
        // no capability overrides.
        let outside = mapped(person);
        assert!(vfs.open(&outside, &root, "box/plain", opens(want::READ | want::WRITE)).is_ok());
        let theirs = vfs.open(&outside, &root, "box/www", opens(want::READ));
        assert_eq!(theirs.err(), Some(Error::Denied));
        assert!(vfs.open(&K, &root, "box/www", opens(want::READ)).is_ok());
        // chown only to its own ids, and chmod only of what it owns.
        let chown = |id| AccessChange::chown(Kind::File, Some(id), Some(id));
        let given = set_access(&outside, &person, &*plain.node, chown(33));
        assert_eq!(given, Err(Error::NotPermitted));
        set_access(&outside, &person, &*plain.node, chown(0)).unwrap();
        assert_eq!(&plain.node.get_attribute(RECORD).unwrap()[..], b"0:0:0644:file");
        let chmod = AccessChange { mode: Some(0o644), ..AccessChange::default() };
        let changed = set_access(&outside, &person, &*www.node, chmod);
        assert_eq!(changed, Err(Error::NotPermitted));
        // What it makes gets a record of its inside ids.
        vfs.open(&outside, &root, "box/new", makes(Access { mode: 0o666, ..real })).unwrap();
        let new = vfs.resolve(&K, &root, "box/new").unwrap();
        assert_eq!(&new.node.get_attribute(RECORD).unwrap()[..], b"0:0:0644:file");
    }

    /// A map made below `map()`'s by writing `lines` (inside id, outside
    /// id, count), whose outside ids are `map()`'s inside ids, with its
    /// ranges composed into machine ids as the Linux table composes them:
    /// the one of `map()`'s ranges that holds a line gives its machine ids.
    /// `0 1000 1` written is `0 100999 1` held.
    fn below(lines: &[(u32, u32, u32)]) -> IdMap {
        let composed: std::vec::Vec<_> = lines
            .iter()
            .map(|&(inside, outside, count)| {
                let machine = if outside == 0 {
                    assert_eq!(count, 1);
                    PERSON
                } else {
                    assert!(outside + count <= 65537);
                    100_000 + (outside - 1)
                };
                (inside, machine, count)
            })
            .collect();
        IdMap::new(ranges(&composed), ranges(&composed), PERSON, PERSON).unwrap()
    }

    fn nested<'a>(map: &'a IdMap, within: &'a IdMap, user: u32, caps: u64) -> InsideWho<'a> {
        InsideWho::nested(map, within, user, user, &[], caps)
    }

    #[test]
    fn a_nested_caller_is_who_its_ids_stand_for_in_the_map_above() {
        let map = map();
        // Written `0 1000 1`: its root is the map's 1000.
        let n = below(&[(0, 1000, 1)]);
        let root = nested(&map, &n, 0, ALL);
        assert_eq!((root.user, root.group), (1000, 1000));
        assert_eq!(root.within, Some(&n));
        // A file of container 1000 is its owner's, and one of the
        // container's root is no one it stands for.
        let mine = Access { owner: 1000, group: 1000, mode: 0o600 };
        assert!(root.owns(mine));
        assert!(root.may(mine, Kind::File, want::READ | want::WRITE));
        let roots = Access { owner: 0, group: 0, mode: 0o600 };
        assert!(!root.owns(roots));
        assert!(!root.may(roots, Kind::File, want::READ));
        // An id its own map gives none is no one's, whatever the owner. Its
        // capabilities, which it has in its own map, are still over the
        // files that map has ids for, as Linux's are for a process whose
        // user the map written does not hold.
        let stranger = nested(&map, &n, 5, 0);
        assert_eq!((stranger.user, stranger.group), (UNMAPPED, UNMAPPED));
        assert!(!stranger.owns(mine) && !stranger.owns(roots));
        assert!(!stranger.may(mine, Kind::File, want::READ));
        let capable = nested(&map, &n, 5, ALL);
        assert!(capable.owns(mine) && !capable.owns(roots));
        // An id its map has, for a machine id the map above has none for,
        // is no id of the map above.
        let away = IdMap::new(ranges(&[(0, 7, 1)]), ranges(&[(0, 7, 1)]), PERSON, PERSON).unwrap();
        let lost = nested(&map, &away, 0, ALL);
        assert_eq!((lost.user, lost.group), (UNMAPPED, UNMAPPED));
        // A caller of its own map's ids 0 and 1 stands for the map's 1000
        // and 1001, and its other groups the same.
        let two = below(&[(0, 1000, 1), (5, 1001, 1)]);
        let grouped = InsideWho::nested(&map, &two, 0, 0, &[5, 9], 0);
        assert!(grouped.in_group(1000) && grouped.in_group(1001));
        assert!(!grouped.in_group(1002) && !grouped.in_group(0) && !grouped.in_group(9));
        assert!(!grouped.in_group(UNMAPPED));
        let (theirs, group_file) = (Access { owner: 33, group: 1001, mode: 0o060 }, Kind::File);
        assert!(grouped.may(theirs, group_file, want::READ | want::WRITE));
        assert!(!nested(&map, &two, 0, 0).may(theirs, group_file, want::READ));
        // The ids of a caller in the map itself are as they were.
        let own = InsideWho {
            map: &map,
            user: 1000,
            group: 1000,
            groups: &[],
            capabilities: 0,
            within: None,
        };
        assert!(own.owns(mine) && own.in_group(1000) && !own.in_group(1001));
    }

    #[test]
    fn an_id_two_ranges_stand_for_is_taken_for_neither() {
        // Linux never lets a map give an outside id twice; a map made
        // whole may, and no id is then taken for another.
        let twice = [(0, 1000, 1), (5, 1000, 1)];
        let odd = IdMap::new(ranges(&twice), ranges(&twice), PERSON, PERSON).unwrap();
        assert_eq!((odd.outside_user(0), odd.outside_user(5)), (None, None));
        assert_eq!((odd.lift_user(1000), odd.lift_group(1000)), (None, None));
        let n = below_map(&odd, &[(0, 5, 1)]);
        let who = nested(&odd, &n, 0, ALL);
        assert_eq!((who.user, who.group), (UNMAPPED, UNMAPPED));
        let file = Access { owner: 0, group: 0, mode: 0o000 };
        assert!(!who.may(file, Kind::File, want::READ));
        // A map of ranges apart, as Linux has them, has each way.
        let map = map();
        assert_eq!((map.outside_user(0), map.outside_user(1)), (Some(PERSON), Some(100_000)));
        assert_eq!((map.lift_user(100_999), map.lift_group(100_999)), (Some(1000), Some(1000)));
        assert_eq!((map.outside_user(65537), map.lift_user(100_000 + 65536)), (None, None));
        assert_eq!(map.lift_user(5), None);
    }

    /// A map below `above`, which holds `0 1000 1` as machine id 1000, whose
    /// lines (inside, outside as `above`'s inside id, count) are composed
    /// through `above`'s ranges.
    fn below_map(above: &IdMap, lines: &[(u32, u32, u32)]) -> IdMap {
        let composed: std::vec::Vec<_> = lines
            .iter()
            .map(|&(inside, outside, count)| {
                let range = above.users().iter().find(|r| r.inside <= outside).unwrap();
                (inside, range.outside + (outside - range.inside), count)
            })
            .collect();
        IdMap::new(ranges(&composed), ranges(&composed), PERSON, PERSON).unwrap()
    }

    #[test]
    fn a_nested_callers_capabilities_count_only_over_files_its_map_has_ids_for() {
        let map = map();
        let n = below(&[(0, 1000, 2)]);
        let root = nested(&map, &n, 0, ALL);
        let (r, w, x) = (want::READ, want::WRITE, want::EXECUTE);
        let file = |owner, group, mode| Access { owner, group, mode };
        // Owner and group both ids its map has: CAP_DAC_OVERRIDE and
        // CAP_DAC_READ_SEARCH pass.
        assert!(root.may(file(1001, 1001, 0o000), Kind::File, r | w));
        assert!(root.may(file(1001, 1000, 0o000), Kind::Directory, r | x | w));
        // The container's root, or a group, that its map gives no id for:
        // they do not.
        assert!(!root.may(file(0, 0, 0o000), Kind::File, r));
        assert!(!root.may(file(1001, 0, 0o000), Kind::File, r));
        assert!(!root.may(file(0, 1001, 0o000), Kind::File, w));
        assert!(!root.may(file(0, 0, 0o000), Kind::Directory, r | x));
        assert!(!root.may(file(UNMAPPED, 1000, 0o000), Kind::File, r));
        // The bits still decide what the others may.
        assert!(root.may(file(0, 0, 0o004), Kind::File, r));
        // CAP_FOWNER, CAP_CHOWN and CAP_FSETID likewise.
        let owner_is = |access| root.owns(access);
        assert!(owner_is(file(1001, 1001, 0o600)) && !owner_is(file(0, 0, 0o600)));
        let to = |owner| AccessChange { owner: Some(owner), ..AccessChange::default() };
        let (kept, taken) = (file(1001, 1001, 0o644), file(0, 0, 0o644));
        assert_eq!(root.may_change(kept, to(1000)).map(|c| c.owner), Ok(Some(1000)));
        assert_eq!(root.may_change(taken, to(1000)), Err(Error::NotPermitted));
        let chmod = AccessChange { mode: Some(0o2755), ..AccessChange::default() };
        assert_eq!(root.may_change(file(1001, 1001, 0o644), chmod).unwrap().mode, Some(0o2755));
        assert_eq!(root.may_change(file(1001, 0, 0o644), chmod), Err(Error::NotPermitted));
        // A caller that has none counts none, whatever its map has.
        assert!(!nested(&map, &n, 0, 0).may(file(1001, 1001, 0o000), Kind::File, r));
        // A caller in the map itself is as it was: the map's ids are the
        // ones its capabilities count over.
        let own = InsideWho {
            map: &map,
            user: 0,
            group: 0,
            groups: &[],
            capabilities: ALL,
            within: None,
        };
        assert!(
            own.may(file(0, 0, 0o000), Kind::File, r) && !own.may(file(70000, 0, 0), Kind::File, r)
        );
    }

    #[test]
    fn stat_shows_a_nested_caller_the_ids_its_own_map_has() {
        let vfs = vfs();
        let root = vfs.root();
        let person = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "box", person).unwrap();
        let map = map();
        let n = below(&[(0, 1000, 1), (7, 65534, 1)]);
        let seen = nested(&map, &n, 0, 0);
        let file = |name: &str, record: Option<&str>| {
            vfs.open(
                &K,
                &root,
                &std::format!("box/{name}"),
                makes(Access { mode: 0o600, ..person }),
            )
            .unwrap();
            let at = vfs.resolve(&K, &root, &std::format!("box/{name}")).unwrap();
            if let Some(record) = record {
                at.node.set_attribute(RECORD, record.as_bytes(), Setting::Either).unwrap();
            }
            at
        };
        // The container's 1000 shows as its root, and its root, which its
        // map has no id for, as 65534.
        let mine = file("mine", Some("1000:1000:0600:file"));
        let roots = file("roots", Some("0:0:0600:file"));
        assert_eq!(seen.seen(&*mine.node), Access { owner: 0, group: 0, mode: 0o600 });
        assert_eq!(seen.seen(&*roots.node), Access { owner: 65534, group: 65534, mode: 0o600 });
        // The container's 65534 is a real id, which its map has as 7; what
        // the container gives no id shows as 65534, and is not that.
        let nobody = file("nobody", Some("65534:65534:0600:file"));
        assert_eq!(seen.seen(&*nobody.node).owner, 7);
        let others = Access { owner: 1234, group: 1234, mode: 0o640 };
        vfs.open(&K, &root, "box/others", makes(others)).unwrap();
        let others = vfs.resolve(&K, &root, "box/others").unwrap();
        assert_eq!(seen.seen(&*others.node).owner, 65534);
        // A record of ids the container has none of shows 65534.
        let odd = file("odd", Some("4000:4000:0600:file"));
        assert_eq!(seen.seen(&*odd.node).owner, 65534);
        // With no record, the person's own file shows as the container's
        // root and then as the nested root's, which its map has only if
        // it has the container's root.
        let plain = file("plain", None);
        assert_eq!(nested(&map, &below(&[(3, 0, 1)]), 3, 0).seen(&*plain.node).owner, 3);
        assert_eq!(seen.seen(&*plain.node).owner, 65534);
        // A caller in the map itself, or in none, is shown what the map
        // shows.
        let own = InsideWho::outside(&map, PERSON, PERSON);
        assert_eq!(own.seen(&*plain.node), own.shown(&*plain.node));
        assert_eq!(own.seen(&*roots.node), Access { owner: 0, group: 0, mode: 0o600 });
    }

    #[test]
    fn a_nested_caller_names_the_ids_it_gives_chown_in_its_own_map() {
        let vfs = vfs();
        let root = vfs.root();
        let person = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        vfs.make_directory(&K, &root, "box", person).unwrap();
        vfs.open(&K, &root, "box/file", makes(Access { mode: 0o600, ..person })).unwrap();
        let file = vfs.resolve(&K, &root, "box/file").unwrap();
        let map = map();
        // Its ids 0 and 1 are the container's 1000 and 1001.
        let n = below(&[(0, 1000, 2)]);
        let who = mapped(nested(&map, &n, 0, ALL));
        let gate = who.inside.unwrap();
        let record =
            || String::from_utf8_lossy(&file.node.get_attribute(RECORD).unwrap()).into_owned();
        let chown = |owner, group| AccessChange::chown(Kind::File, owner, group);
        file.node.set_attribute(RECORD, b"1000:1000:0600:file", Setting::Either).unwrap();
        // To its 1, the container's 1001; then to its 0, the container's 1000.
        set_access(&who, &gate, &*file.node, chown(Some(1), Some(1))).unwrap();
        assert_eq!(record(), "1001:1001:0600:file");
        set_access(&who, &gate, &*file.node, chown(Some(0), None)).unwrap();
        assert_eq!(record(), "1000:1001:0600:file");
        // To an id its map has none for: EINVAL, and nothing is written.
        for (owner, group) in [(Some(5), None), (None, Some(5)), (Some(2), Some(0))] {
            let refused = set_access(&who, &gate, &*file.node, chown(owner, group));
            assert_eq!(refused, Err(Error::InvalidArgument), "{owner:?} {group:?}");
        }
        assert_eq!(record(), "1000:1001:0600:file");
        // An id of its own map that the map above has no machine id's for:
        // the same.
        let away = IdMap::new(ranges(&[(0, 7, 1)]), ranges(&[(0, 7, 1)]), PERSON, PERSON).unwrap();
        let lost = mapped(nested(&map, &away, 0, ALL));
        let refused = set_access(&lost, &lost.inside.unwrap(), &*file.node, chown(Some(0), None));
        assert_eq!(refused, Err(Error::InvalidArgument));
        // A caller that is not nested names the map's ids, as it did.
        let own = mapped(inside(&map, 1000, 0));
        set_access(&own, &own.inside.unwrap(), &*file.node, chown(Some(1000), Some(1001))).unwrap();
        assert_eq!(record(), "1000:1001:0600:file");
        // What it may change is what it owns: a file of the container's
        // root, which its map has no id for, is not its to change.
        file.node.set_attribute(RECORD, b"0:0:0600:file", Setting::Either).unwrap();
        let theirs = set_access(&who, &gate, &*file.node, chown(Some(1), None));
        assert_eq!(theirs, Err(Error::NotPermitted));
        let chmod = AccessChange { mode: Some(0o644), ..AccessChange::default() };
        assert_eq!(set_access(&who, &gate, &*file.node, chmod), Err(Error::NotPermitted));
        assert_eq!(record(), "0:0:0600:file");
    }

    #[test]
    fn a_nested_root_reaches_and_makes_the_files_of_the_map_above_by_its_ids() {
        let vfs = vfs();
        let root = vfs.root();
        let person = Access { owner: PERSON, group: PERSON, mode: 0o755 };
        let record = |name: &str, text: &str| {
            let at = vfs.resolve(&K, &root, name).unwrap();
            at.node.set_attribute(RECORD, text.as_bytes(), Setting::Either).unwrap();
            at
        };
        vfs.make_directory(&K, &root, "work", person).unwrap();
        record("work", "1000:1000:0755:dir");
        vfs.make_directory(&K, &root, "tmp", person).unwrap();
        record("tmp", "0:0:1777:dir");
        for name in ["mine", "roots", "second"] {
            vfs.open(
                &K,
                &root,
                &std::format!("work/{name}"),
                makes(Access { mode: 0o600, ..person }),
            )
            .unwrap();
        }
        record("work/mine", "1000:1000:0600:file");
        record("work/roots", "0:0:0600:file");
        record("work/second", "1001:1001:0000:file");
        let map = map();
        let n = below(&[(0, 1000, 1)]);
        let n2 = below(&[(0, 1000, 2)]);
        let nested_root = mapped(nested(&map, &n, 0, ALL));
        // Its own files open, and the container's root's do not, though it
        // has every capability.
        let rw = opens(want::READ | want::WRITE);
        assert!(vfs.open(&nested_root, &root, "work/mine", rw).is_ok());
        assert_eq!(vfs.open(&nested_root, &root, "work/roots", rw).err(), Some(Error::Denied));
        assert_eq!(vfs.open(&nested_root, &root, "work/second", rw).err(), Some(Error::Denied));
        // The container's root, as itself, passes.
        let container_root = mapped(inside(&map, 0, ALL));
        assert!(vfs.open(&container_root, &root, "work/roots", rw).is_ok());
        // What it makes has the container's ids for its own.
        let made = makes(Access { mode: 0o666, ..person });
        vfs.open(&nested_root, &root, "work/new", made).unwrap();
        let new = vfs.resolve(&K, &root, "work/new").unwrap();
        assert_eq!(&new.node.get_attribute(RECORD).unwrap()[..], b"1000:1000:0644:file");
        // A sticky directory: it removes what is its own, and not what its
        // map has no id for, with every capability.
        let nested_root_inside = nested_root.inside.unwrap();
        for (name, text) in [("a", "1000:1000:0600:file"), ("b", "0:0:0600:file")] {
            let path = std::format!("tmp/{name}");
            vfs.open(&K, &root, &path, makes(Access { mode: 0o600, ..person })).unwrap();
            record(&path, text);
        }
        assert_eq!(vfs.remove(&nested_root, &root, "tmp/b"), Err(Error::NotPermitted));
        vfs.remove(&nested_root, &root, "tmp/a").unwrap();
        // And with its map holding the owner too, CAP_FOWNER passes.
        vfs.open(&K, &root, "tmp/c", makes(Access { mode: 0o600, ..person })).unwrap();
        record("tmp/c", "1001:1001:0600:file");
        assert_eq!(vfs.remove(&nested_root, &root, "tmp/c"), Err(Error::NotPermitted));
        let second_root = mapped(nested(&map, &n2, 0, ALL));
        vfs.remove(&second_root, &root, "tmp/c").unwrap();
        // The same for linking and the times: a file whose owner its map
        // has is the caller's to give names and times, as an owner's.
        let second = vfs.resolve(&K, &root, "work/second").unwrap();
        assert_eq!(nested_root_inside.may_link(&*second.node), Err(Error::NotPermitted));
        assert_eq!(second_root.inside.unwrap().may_link(&*second.node), Ok(()));
        assert_eq!(nested_root_inside.may_set_times(&*second.node, true), Err(Error::NotPermitted));
        assert_eq!(second_root.inside.unwrap().may_set_times(&*second.node, true), Ok(()));
    }

    #[test]
    fn a_self_made_map_shows_the_real_ids_it_holds_and_65534_for_the_rest() {
        // Its lines were written in machine ids: the person, 1000, is its 0,
        // and 1001 its 5.
        let own = IdMap::new(
            ranges(&[(0, 1000, 1), (5, 1001, 1)]),
            ranges(&[(0, 1000, 1)]),
            PERSON,
            PERSON,
        )
        .unwrap();
        let real = |owner, group, mode| Access { owner, group, mode };
        assert_eq!(lift_real(&own, real(1000, 1000, 0o640)), real(0, 0, 0o640));
        assert_eq!(lift_real(&own, real(1001, 1000, 0o2755)), real(5, 0, 0o2755));
        // The ids it holds none for: root's, a group it has no line for, and
        // another person's.
        assert_eq!(lift_real(&own, real(0, 0, 0o600)), real(65534, 65534, 0o600));
        assert_eq!(lift_real(&own, real(1000, 1001, 0o600)), real(0, 65534, 0o600));
        assert_eq!(lift_real(&own, real(1234, 1000, 0o600)), real(65534, 0, 0o600));
        // The overflow id is the person's own where the map has one, and no
        // id of the map's is taken for it.
        let odd = IdMap::new(ranges(&[(7, 65534, 1)]), ranges(&[(7, 65534, 1)]), 0, 0).unwrap();
        assert_eq!(lift_real(&odd, real(65534, 65534, 0o600)), real(7, 7, 0o600));
        // An id two of its ranges stand for is shown as neither.
        let twice = [(0, 1000, 1), (5, 1000, 1)];
        let twice = IdMap::new(ranges(&twice), ranges(&twice), PERSON, PERSON).unwrap();
        assert_eq!(lift_real(&twice, real(1000, 1000, 0o600)), real(65534, 65534, 0o600));
        // A map that holds nothing yet shows every id as 65534.
        let pending = IdMap::pending(PERSON, PERSON);
        assert_eq!(lift_real(&pending, real(1000, 1000, 0o600)), real(65534, 65534, 0o600));
    }

    #[test]
    fn a_self_made_maps_chown_names_ids_of_its_own_that_are_made_real() {
        let own = IdMap::new(
            ranges(&[(0, 1000, 1), (5, 1001, 1)]),
            ranges(&[(0, 1000, 1), (6, 1002, 1)]),
            PERSON,
            PERSON,
        )
        .unwrap();
        let chown = |owner, group| AccessChange::chown(Kind::File, owner, group);
        // 0 is the person's 1000; what is kept stays kept.
        let lowered = lower_real(&own, chown(Some(0), None)).unwrap();
        assert_eq!((lowered.owner, lowered.group), (Some(1000), None));
        let lowered = lower_real(&own, chown(Some(5), Some(6))).unwrap();
        assert_eq!((lowered.owner, lowered.group), (Some(1001), Some(1002)));
        // The set-ID bits and a mode are the change's, as they were.
        let change = AccessChange { mode: Some(0o644), ..chown(Some(0), Some(0)) };
        let lowered = lower_real(&own, change).unwrap();
        assert_eq!(lowered, AccessChange { owner: Some(1000), group: Some(1000), ..change });
        // An id it holds none for is EINVAL, whichever of the two it is, and
        // so is one that only the other kind of id has.
        for (owner, group) in
            [(Some(1), None), (None, Some(5)), (Some(0), Some(5)), (Some(6), None)]
        {
            assert_eq!(
                lower_real(&own, chown(owner, group)),
                Err(Error::InvalidArgument),
                "{owner:?} {group:?}"
            );
        }
        // Changing no id, a chmod, passes untouched.
        let chmod = AccessChange { mode: Some(0o600), ..AccessChange::default() };
        assert_eq!(lower_real(&own, chmod), Ok(chmod));
        // The real gate then decides, as it does for a name: the person may
        // name themself, and not another, as Linux's unprivileged chown.
        let person = Who {
            user: PERSON,
            group: PERSON,
            groups: &[],
            bypass: false,
            file_mask: 0o022,
            absolute_links_leave: false,
            inside: None,
        };
        let theirs = Access { owner: PERSON, group: PERSON, mode: 0o644 };
        let kept = lower_real(&own, chown(Some(0), Some(0))).unwrap();
        assert_eq!(person.may_change(theirs, kept).map(|c| c.owner), Ok(Some(PERSON)));
        let given = lower_real(&own, chown(Some(5), None)).unwrap();
        assert_eq!(person.may_change(theirs, given), Err(Error::NotPermitted));
        let someone = Access { owner: 0, group: 0, mode: 0o644 };
        assert_eq!(person.may_change(someone, kept), Err(Error::NotPermitted));
    }
}

/// A view's attachments stack, lock and copy as mounts do (ADR 0639), and
/// no sequence of binds shows what a locked attachment hides: each of the
/// three counterexamples TLC found in `Narrowing.tla` is a test here.
mod view_stack {
    use std::string::String;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::vec::Vec;

    use super::{ALICE, BOB, K, LOCKED, RO, RW, names, owned, read_all, vfs, write};
    use crate::mount::{Location, OpenFlags, Vfs};
    use crate::{Error, Kind};

    /// A tree with a root filesystem `rootfs` that has `u/l/secret`,
    /// `p/l/secret`, `bin/sh` and `etc/hosts`, an empty directory `mask`,
    /// a directory `scratch` with a file `note`, a `newroot` for
    /// `pivot_root`, and a file `hosts`.
    fn world() -> Vfs {
        let vfs = vfs();
        let root = vfs.root();
        let dirs = [
            "rootfs",
            "rootfs/bin",
            "rootfs/etc",
            "rootfs/u",
            "rootfs/u/l",
            "rootfs/p",
            "rootfs/p/l",
            "mask",
            "scratch",
            "newroot",
            "newroot/bin",
            "newroot/old",
        ];
        for dir in dirs {
            vfs.make_directory(&K, &root, dir, owned(&ALICE, 0o755)).unwrap();
        }
        write(&vfs, &root, "rootfs/bin/sh", b"sh").unwrap();
        write(&vfs, &root, "rootfs/etc/hosts", b"theirs").unwrap();
        write(&vfs, &root, "rootfs/u/l/secret", b"secret").unwrap();
        write(&vfs, &root, "rootfs/p/l/secret", b"secret").unwrap();
        write(&vfs, &root, "scratch/note", b"note").unwrap();
        write(&vfs, &root, "newroot/bin/ash", b"ash").unwrap();
        write(&vfs, &root, "hosts", b"mine").unwrap();
        write(&vfs, &root, "two", b"two").unwrap();
        vfs
    }

    /// The place at `path` of the tree.
    fn place(vfs: &Vfs, path: &str) -> Location {
        vfs.open(&ALICE, &vfs.root(), path, OpenFlags::default()).unwrap()
    }

    /// What `path` beneath `at`, a view's directory, leads to.
    fn place_in(vfs: &Vfs, at: &Location, path: &str) -> Location {
        vfs.open(&ALICE, at, path, OpenFlags::default()).unwrap()
    }

    /// A view of alice's whose root has `rootfs` under it, as a container's
    /// has.
    fn container(vfs: &Vfs) -> Location {
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        vfs.attach_under(&view, ".", &place(vfs, "rootfs"), &ALICE, RW).unwrap();
        view
    }

    /// The container with the empty directory `mask` attached locked over
    /// `u/l`, as Hull masks a place.
    fn masked(vfs: &Vfs) -> Location {
        let view = container(vfs);
        vfs.attach(&view, "u/l", &place(vfs, "mask"), &ALICE, LOCKED).unwrap();
        view
    }

    fn read(vfs: &Vfs, at: &Location, path: &str) -> Result<Vec<u8>, Error> {
        Ok(read_all(&vfs.open(&ALICE, at, path, OpenFlags::default())?.node))
    }

    /// Whether the file at `path` beneath `at` may be written.
    fn writable(vfs: &Vfs, at: &Location, path: &str) -> Result<(), Error> {
        vfs.open(&ALICE, at, path, OpenFlags::default())?.writable()
    }

    fn listed(vfs: &Vfs, at: &Location) -> Vec<String> {
        let mut found: Vec<String> = names(vfs, at).into_iter().map(|(name, _)| name).collect();
        found.sort();
        found
    }

    fn id(vfs: &Vfs, at: &Location, path: &str) -> u64 {
        vfs.stat(&K, at, path).unwrap().id
    }

    /// TLC, counterexample 1 (`mount -t tmpfs none /u; mount --bind / /`):
    /// a folder attached over `u` hides the locked mask at `u/l`, and a
    /// plain bind of the root, which would show the mask's place at once,
    /// is refused.
    #[test]
    fn a_plain_bind_of_the_root_is_refused_when_a_later_attachment_hides_a_locked_one() {
        let vfs = world();
        let view = masked(&vfs);
        vfs.attach_over(&view, "u", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        // The mask is hidden: `u` shows what was attached over it.
        assert_eq!(read(&vfs, &view, "u/note").unwrap(), b"note");
        assert_eq!(vfs.stat(&K, &view, "u/l").err(), Some(Error::NotFound));
        let before = listed(&vfs, &view);

        let bound = vfs.bind_over(&view, "mnt", &view, &ALICE, RW);
        assert_eq!(bound, Err(Error::InvalidArgument));
        // Nothing was made by the refusal.
        assert_eq!(listed(&vfs, &view), before);
        assert_eq!(vfs.stat(&K, &view, "mnt").err(), Some(Error::NotFound));
    }

    /// TLC, counterexample 2 (`mount --rbind / /mnt; umount /mnt/u`): the
    /// copy keeps the mask the folder over it hid, so detaching the copy of
    /// the folder shows the mask and not what it masks.
    #[test]
    fn an_rbind_of_the_root_keeps_the_mask_a_detach_of_the_copied_folder_shows() {
        let vfs = world();
        let view = masked(&vfs);
        vfs.attach_over(&view, "u", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.rbind_over(&view, "mnt", &view, &ALICE, RW).unwrap();
        // The copy shows what the original does, the folder over the mask
        // and the rest of the root filesystem.
        assert_eq!(read(&vfs, &view, "mnt/u/note").unwrap(), b"note");
        assert_eq!(read(&vfs, &view, "mnt/bin/sh").unwrap(), b"sh");

        vfs.detach(&view, "mnt/u", false).unwrap();
        // The mask shows, empty, where the real `u/l` has a secret.
        assert_eq!(vfs.stat(&K, &view, "mnt/u/l/secret").err(), Some(Error::NotFound));
        assert!(listed(&vfs, &place_in(&vfs, &view, "mnt/u/l")).is_empty());
        assert_eq!(id(&vfs, &view, "mnt/u/l"), id(&vfs, &vfs.root(), "mask"));
        // The copy of the mask is locked as the mask is: it cannot be taken
        // away to show the secret.
        assert_eq!(vfs.detach(&view, "mnt/u/l", false), Err(Error::NotPermitted));
        assert_eq!(vfs.detach(&view, "mnt/u/l", true), Err(Error::NotPermitted));
        assert_eq!(vfs.stat(&K, &view, "mnt/u/l/secret").err(), Some(Error::NotFound));
        // The original is as it was: the folder over the mask.
        assert_eq!(read(&vfs, &view, "u/note").unwrap(), b"note");
    }

    /// TLC, counterexample 3 (`mount --bind /u /` with a locked mount at
    /// `/u/l`): the path need not be an attachment's own for a locked one
    /// beneath it to refuse a plain bind.
    #[test]
    fn a_plain_bind_of_a_path_that_is_no_attachments_own_is_refused_with_a_locked_one_beneath() {
        let vfs = world();
        let view = masked(&vfs);
        let u = place_in(&vfs, &view, "u");
        assert!(u.in_view());
        assert_eq!(vfs.bind_over(&view, "copy", &u, &ALICE, RW), Err(Error::InvalidArgument));
        assert_eq!(vfs.stat(&K, &view, "copy").err(), Some(Error::NotFound));
        // A path with nothing locked beneath it binds.
        let etc = place_in(&vfs, &view, "etc");
        vfs.bind_over(&view, "etc2", &etc, &ALICE, RW).unwrap();
        assert_eq!(read(&vfs, &view, "etc2/hosts").unwrap(), b"theirs");
        // An rbind of the same path is never refused, and brings the mask
        // along with its lock.
        vfs.rbind_over(&view, "again", &u, &ALICE, RW).unwrap();
        assert_eq!(id(&vfs, &view, "again/l"), id(&vfs, &vfs.root(), "mask"));
        assert_eq!(vfs.detach(&view, "again/l", false), Err(Error::NotPermitted));
    }

    #[test]
    fn a_plain_bind_attaches_the_place_and_an_rbind_the_attachments_beneath_it() {
        let vfs = world();
        let view = container(&vfs);
        vfs.attach(&view, "etc/hosts", &place(&vfs, "hosts"), &ALICE, RO).unwrap();
        assert_eq!(read(&vfs, &view, "etc/hosts").unwrap(), b"mine");
        vfs.bind_over(&view, "plain", &view, &ALICE, RW).unwrap();
        vfs.rbind_over(&view, "deep", &view, &ALICE, RW).unwrap();
        // The plain bind shows the root filesystem as it is; the rbind, the
        // file attached over its `etc/hosts` too, and read-only as it was.
        assert_eq!(read(&vfs, &view, "plain/etc/hosts").unwrap(), b"theirs");
        assert_eq!(read(&vfs, &view, "deep/etc/hosts").unwrap(), b"mine");
        assert_eq!(writable(&vfs, &view, "deep/etc/hosts"), Err(Error::ReadOnly));
        assert_eq!(writable(&vfs, &view, "plain/etc/hosts"), Ok(()));
    }

    #[test]
    fn a_bind_takes_the_place_a_capability_holds_and_its_flags_apply_to_the_new_attachment() {
        let vfs = world();
        let view = container(&vfs);
        let scratch = place(&vfs, "scratch");
        vfs.bind_over(&view, "s", &scratch, &ALICE, RO).unwrap();
        assert_eq!(read(&vfs, &view, "s/note").unwrap(), b"note");
        assert_eq!(write(&vfs, &view, "s/new", b"x"), Err(Error::ReadOnly));
        // Only a name the view acts for may bind.
        assert_eq!(vfs.bind_over(&view, "b", &scratch, &BOB, RW), Err(Error::NotPermitted));
        // A folder with no directory under it has no place to bind.
        vfs.attach_link(&view, "d/link", "x").unwrap();
        let folder = place_in(&vfs, &view, "d");
        assert!(folder.in_view());
        assert_eq!(vfs.bind_over(&view, "c", &folder, &ALICE, RW), Err(Error::NotSupported));
        // Nor does a call on what is no view's.
        assert_eq!(vfs.bind_over(&scratch, "c", &scratch, &ALICE, RW), Err(Error::NotSupported));
    }

    #[test]
    fn an_rbind_that_fails_part_way_makes_nothing() {
        let vfs = world();
        let view = container(&vfs);
        let hosts = place(&vfs, "hosts");
        // A view holds 512 nodes. Three hundred of its own, and the copy
        // needs as many again.
        for n in 0..300 {
            vfs.attach(&view, &std::format!("f{n}"), &hosts, &ALICE, RW).unwrap();
        }
        let before = listed(&vfs, &view);
        assert_eq!(vfs.rbind_over(&view, "copy", &view, &ALICE, RW), Err(Error::NoSpace));
        assert_eq!(listed(&vfs, &view), before);
        assert_eq!(vfs.stat(&K, &view, "copy").err(), Some(Error::NotFound));
        assert_eq!(read(&vfs, &view, "f299").unwrap(), b"mine");
        // And the view still takes what fits.
        vfs.bind_over(&view, "copy", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        assert_eq!(read(&vfs, &view, "copy/note").unwrap(), b"note");
    }

    #[test]
    fn a_locked_attachment_is_not_detached_but_goes_lazily_with_the_one_beneath_it() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        vfs.attach(&view, "d", &place(&vfs, "scratch"), &ALICE, LOCKED).unwrap();
        assert_eq!(vfs.detach(&view, "d", false), Err(Error::NotPermitted));
        assert_eq!(vfs.detach(&view, "d", true), Err(Error::NotPermitted));
        assert_eq!(read(&vfs, &view, "d/note").unwrap(), b"note");

        // Over an unlocked attachment, a locked one on top cannot be taken
        // by itself, and a lazy detach of what is beneath takes it with
        // the rest, as a lazy unmount does.
        vfs.attach(&view, "e", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach_over(&view, "e/inner", &place(&vfs, "mask"), &ALICE, LOCKED).unwrap();
        assert_eq!(vfs.detach(&view, "e/inner", false), Err(Error::NotPermitted));
        assert_eq!(vfs.detach(&view, "e", false), Err(Error::InUse));
        assert_eq!(read(&vfs, &view, "e/note").unwrap(), b"note");
        vfs.detach(&view, "e", true).unwrap();
        assert_eq!(vfs.stat(&K, &view, "e").err(), Some(Error::NotFound));

        // A call that attaches over a locked one is allowed, as it is for a
        // mount, and the locked one stays beneath.
        vfs.attach_over(&view, "d", &place(&vfs, "mask"), &ALICE, RW).unwrap();
        vfs.detach(&view, "d", false).unwrap();
        assert_eq!(vfs.detach(&view, "d", false), Err(Error::NotPermitted));
        assert_eq!(read(&vfs, &view, "d/note").unwrap(), b"note");
    }

    #[test]
    fn a_detach_with_attachments_on_top_beneath_the_path_is_in_use_and_lazy_takes_them() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        vfs.attach(&view, "d", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        // Through the attached place: `d` becomes a folder with `scratch`
        // under it, and the mask lies on top of `d/x`.
        vfs.attach_over(&view, "d/x", &place(&vfs, "mask"), &ALICE, RW).unwrap();
        assert_eq!(read(&vfs, &view, "d/note").unwrap(), b"note");
        assert!(listed(&vfs, &place_in(&vfs, &view, "d")).contains(&String::from("x")));

        assert_eq!(vfs.detach(&view, "d", false), Err(Error::InUse));
        assert_eq!(read(&vfs, &view, "d/note").unwrap(), b"note");
        vfs.detach(&view, "d", true).unwrap();
        // Both are gone, and the names they made with them.
        assert_eq!(vfs.stat(&K, &view, "d").err(), Some(Error::NotFound));
        assert!(listed(&vfs, &view).is_empty());
        // Nothing is attached there now.
        assert_eq!(vfs.detach(&view, "d", false), Err(Error::InvalidArgument));
        assert_eq!(vfs.detach(&view, "d/x", false), Err(Error::InvalidArgument));
        // And what is no view's has nothing to detach.
        assert_eq!(vfs.detach(&place(&vfs, "scratch"), "x", false), Err(Error::NotSupported));
    }

    #[test]
    fn a_walk_crosses_onto_the_top_of_a_stack_and_onto_the_one_below_after_a_detach() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        vfs.attach(&view, "etc/f", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        vfs.attach_over(&view, "etc/f", &place(&vfs, "two"), &ALICE, RW).unwrap();
        assert_eq!(read(&vfs, &view, "etc/f").unwrap(), b"two");
        vfs.detach(&view, "etc/f", false).unwrap();
        assert_eq!(read(&vfs, &view, "etc/f").unwrap(), b"mine");
        vfs.detach(&view, "etc/f", false).unwrap();
        assert_eq!(vfs.stat(&K, &view, "etc/f").err(), Some(Error::NotFound));
        // The folder the attachments were in goes with the last of them.
        assert!(listed(&vfs, &view).is_empty());

        // A directory stacks over a directory as well, and each keeps its
        // own flags.
        vfs.attach(&view, "d", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach_over(&view, "d", &place(&vfs, "mask"), &ALICE, RO).unwrap();
        assert!(listed(&vfs, &place_in(&vfs, &view, "d")).is_empty());
        assert_eq!(write(&vfs, &view, "d/new", b"x"), Err(Error::ReadOnly));
        vfs.detach(&view, "d", false).unwrap();
        write(&vfs, &view, "d/new", b"x").unwrap();
        assert_eq!(read(&vfs, &view, "d/note").unwrap(), b"note");
    }

    #[test]
    fn a_file_is_not_attached_over_a_directory_nor_a_directory_over_a_file_nor_anything_over_a_link()
     {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        vfs.attach(&view, "d", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach(&view, "f", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        vfs.attach_link(&view, "l", "d").unwrap();
        let (dir, file) = (place(&vfs, "mask"), place(&vfs, "hosts"));
        assert_eq!(vfs.attach_over(&view, "d", &file, &ALICE, RW), Err(Error::NotDirectory));
        assert_eq!(vfs.attach_over(&view, "f", &dir, &ALICE, RW), Err(Error::NotDirectory));
        assert_eq!(vfs.attach_over(&view, "l", &dir, &ALICE, RW), Err(Error::Exists));
        // A name beyond a file is no folder either.
        assert_eq!(vfs.attach_over(&view, "f/x", &dir, &ALICE, RW), Err(Error::NotDirectory));
        assert_eq!(vfs.attach_over(&view, "x/../y", &dir, &ALICE, RW), Err(Error::BadName));
        assert_eq!(vfs.attach_over(&view, "", &dir, &ALICE, RW), Err(Error::BadName));
        // Whose name it is matters as for attach.
        assert_eq!(vfs.attach_over(&view, "b", &dir, &BOB, RW), Err(Error::NotPermitted));
        assert_eq!(vfs.attach_over(&dir, "b", &dir, &ALICE, RW), Err(Error::NotSupported));
        // None of it changed what was there.
        assert_eq!(listed(&vfs, &view), ["d", "f", "l"]);
        assert_eq!(read(&vfs, &view, "l/note").unwrap(), b"note");
    }

    #[test]
    fn view_folders_an_attachment_hides_show_again_when_it_is_detached() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        vfs.attach(&view, "x/y", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        vfs.attach_link(&view, "x/ln", "y").unwrap();
        assert_eq!(read(&vfs, &view, "x/y").unwrap(), b"mine");
        assert_eq!(read(&vfs, &view, "x/ln").unwrap(), b"mine");

        vfs.attach_over(&view, "x", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        // The folder shows what lies over it, and not the names it has.
        assert_eq!(read(&vfs, &view, "x/note").unwrap(), b"note");
        assert_eq!(vfs.stat(&K, &view, "x/y").err(), Some(Error::NotFound));
        assert_eq!(vfs.stat(&K, &view, "x/ln").err(), Some(Error::NotFound));

        vfs.detach(&view, "x", false).unwrap();
        assert_eq!(read(&vfs, &view, "x/y").unwrap(), b"mine");
        assert_eq!(read(&vfs, &view, "x/ln").unwrap(), b"mine");
        assert_eq!(vfs.stat(&K, &view, "x/note").err(), Some(Error::NotFound));
        assert_eq!(listed(&vfs, &place_in(&vfs, &view, "x")), ["ln", "y"]);
    }

    #[test]
    fn attach_over_through_an_attached_place_makes_the_folders_on_the_way_and_keeps_its_names() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        let rootfs = place(&vfs, "rootfs");
        vfs.attach(&view, "srv", &rootfs, &ALICE, RW).unwrap();
        // A walk crosses onto the place, so a path through it has to turn
        // the attachment into a folder first.
        assert!(!place_in(&vfs, &view, "srv").in_view());
        vfs.attach_over(&view, "srv/etc/hosts", &place(&vfs, "hosts"), &ALICE, RO).unwrap();
        let srv = place_in(&vfs, &view, "srv");
        assert!(srv.in_view());
        assert_eq!(srv.under().map(|under| under.same(&rootfs)), Some(true));
        // The new attachment, beside what the place has.
        assert_eq!(read(&vfs, &view, "srv/etc/hosts").unwrap(), b"mine");
        assert_eq!(writable(&vfs, &view, "srv/etc/hosts"), Err(Error::ReadOnly));
        assert_eq!(read(&vfs, &view, "srv/bin/sh").unwrap(), b"sh");
        assert_eq!(read(&vfs, &view, "srv/u/l/secret").unwrap(), b"secret");
        assert_eq!(listed(&vfs, &srv), ["bin", "etc", "p", "u"]);
        // The folder made on the way shows the real `etc`'s status.
        let etc = place_in(&vfs, &view, "srv/etc");
        assert!(etc.in_view());
        assert_eq!(id(&vfs, &view, "srv/etc"), id(&vfs, &vfs.root(), "rootfs/etc"));
        assert_eq!(listed(&vfs, &etc), ["hosts"]);
        // New names are still made in the real directory, which keeps its
        // own `hosts`.
        write(&vfs, &view, "srv/etc/new", b"n").unwrap();
        assert_eq!(read(&vfs, &vfs.root(), "rootfs/etc/new").unwrap(), b"n");
        assert_eq!(read(&vfs, &vfs.root(), "rootfs/etc/hosts").unwrap(), b"theirs");

        // Taking the new attachment away leaves the place as it was.
        vfs.detach(&view, "srv/etc/hosts", false).unwrap();
        assert_eq!(read(&vfs, &view, "srv/etc/hosts").unwrap(), b"theirs");
        // And the place itself can still be detached.
        vfs.detach(&view, "srv", false).unwrap();
        assert_eq!(vfs.stat(&K, &view, "srv").err(), Some(Error::NotFound));
    }

    #[test]
    fn a_path_through_a_stacked_attachment_or_over_a_name_with_names_beneath_is_in_use() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        let mask = place(&vfs, "mask");
        vfs.attach(&view, "a", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach_over(&view, "a", &mask, &ALICE, RW).unwrap();
        assert_eq!(vfs.attach_over(&view, "a/b", &mask, &ALICE, RW), Err(Error::InUse));
        assert_eq!(vfs.attach(&view, "a/b", &mask, &ALICE, RW), Err(Error::InUse));
        // A name with view names beneath it cannot become a folder with a
        // place under it, as those names were hidden by the attachment.
        vfs.attach(&view, "c/d", &mask, &ALICE, RW).unwrap();
        vfs.attach_over(&view, "c", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        assert_eq!(vfs.attach_over(&view, "c/e", &mask, &ALICE, RW), Err(Error::InUse));
        assert_eq!(read(&vfs, &view, "c/note").unwrap(), b"note");
    }

    #[test]
    fn attach_names_and_attach_under_lock_as_attach_does() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        let scratch = place(&vfs, "scratch");
        vfs.attach_names(&view, "n", &scratch, &ALICE, LOCKED, &["note"]).unwrap();
        vfs.attach_under(&view, "u", &scratch, &ALICE, LOCKED).unwrap();
        vfs.attach_under(&view, "v", &scratch, &ALICE, RW).unwrap();
        assert_eq!(vfs.detach(&view, "n", false), Err(Error::NotPermitted));
        assert_eq!(vfs.detach(&view, "u", false), Err(Error::NotPermitted));
        vfs.detach(&view, "v", false).unwrap();
        assert_eq!(vfs.stat(&K, &view, "v").err(), Some(Error::NotFound));
        assert_eq!(read(&vfs, &view, "n/note").unwrap(), b"note");
        assert_eq!(read(&vfs, &view, "u/note").unwrap(), b"note");
    }

    #[test]
    fn a_view_cannot_attach_its_own_root_and_may_attach_another_views() {
        let vfs = world();
        let view = container(&vfs);
        vfs.attach(&view, "x/y", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        let other = vfs.make_view(&ALICE, 2, 0).unwrap();
        vfs.attach(&other, "scratch", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        assert_eq!(vfs.attach_over(&view, "me", &view, &ALICE, RW), Err(Error::InvalidArgument));
        assert_eq!(vfs.stat(&K, &view, "me").err(), Some(Error::NotFound));
        // Nor one of its folders, and nothing of another's but its root.
        let folder = place_in(&vfs, &view, "x");
        assert!(folder.in_view());
        assert_eq!(vfs.attach_over(&view, "e", &folder, &ALICE, RW), Err(Error::InvalidArgument));
        let inner = place_in(&vfs, &other, "scratch");
        assert!(!inner.in_view());
        // Another view's root: its names show where it is attached.
        vfs.attach_over(&view, "old", &other, &ALICE, RW).unwrap();
        assert_eq!(read(&vfs, &view, "old/scratch/note").unwrap(), b"note");
        // A view that acts for another name is not taken.
        let bobs = vfs.make_view(&BOB, 3, 0).unwrap();
        assert_eq!(vfs.attach_over(&view, "b", &bobs, &ALICE, RW), Err(Error::NotPermitted));
        // A path through it has no names of the view's to put beside.
        assert_eq!(vfs.attach_over(&view, "old/x", &inner, &ALICE, RW), Err(Error::NotSupported));
        // And the one attached can be taken away.
        vfs.detach(&view, "old", false).unwrap();
        assert_eq!(vfs.stat(&K, &view, "old").err(), Some(Error::NotFound));
    }

    #[test]
    fn what_is_taken_from_a_view_attached_read_only_stays_read_only() {
        let vfs = world();
        let view = container(&vfs);
        let other = vfs.make_view(&ALICE, 2, 0).unwrap();
        vfs.attach_under(&other, "top", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach_over(&other, "top/inner", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach_over(&view, "old", &other, &ALICE, RO).unwrap();
        let makes =
            |at: &Location, path: &str| vfs.open(&ALICE, at, path, super::create()).map(drop).err();
        assert_eq!(makes(&view, "old/top/new"), Some(Error::ReadOnly));
        assert_eq!(makes(&view, "old/top/inner/new"), Some(Error::ReadOnly));

        let old = place_in(&vfs, &view, "old");
        assert!(old.in_view());
        let copy = vfs.copy_view(&old, false, 3, 0).unwrap();
        assert_eq!(makes(&copy, "top/new"), Some(Error::ReadOnly));
        assert_eq!(makes(&copy, "top/inner/new"), Some(Error::ReadOnly));

        let top = place_in(&vfs, &old, "top");
        vfs.rbind_over(&view, "bound", &top, &ALICE, RW).unwrap();
        assert_eq!(makes(&view, "bound/new"), Some(Error::ReadOnly));
        assert_eq!(makes(&view, "bound/inner/new"), Some(Error::ReadOnly));
        // What the view itself was given to write it still writes.
        assert_eq!(makes(&other, "top/new"), None);
    }

    #[test]
    fn a_copy_with_lock_all_locks_everything_and_without_it_keeps_each_lock_as_it_was() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 4).unwrap();
        vfs.attach(&view, "open", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach(&view, "shut", &place(&vfs, "scratch"), &ALICE, LOCKED).unwrap();
        vfs.attach_under(&view, "folder", &place(&vfs, "rootfs"), &ALICE, RW).unwrap();
        vfs.attach_link(&view, "ln", "open").unwrap();

        let same = vfs.copy_view(&view, false, 2, 4).unwrap();
        assert!(same.in_view());
        assert_eq!(same.mount.view_id(), Some(2));
        assert_eq!(same.mount.view_owner(), Some(4));
        assert_eq!(listed(&vfs, &same), ["folder", "ln", "open", "shut"]);
        assert_eq!(vfs.detach(&same, "shut", false), Err(Error::NotPermitted));
        vfs.detach(&same, "folder", false).unwrap();
        vfs.detach(&same, "open", false).unwrap();
        assert_eq!(listed(&vfs, &same), ["ln", "shut"]);

        let locked = vfs.copy_view(&view, true, 3, 9).unwrap();
        assert_eq!(locked.mount.view_id(), Some(3));
        assert_eq!(locked.mount.view_owner(), Some(9));
        for path in ["open", "shut", "folder"] {
            assert_eq!(vfs.detach(&locked, path, false), Err(Error::NotPermitted), "{path}");
            assert_eq!(vfs.detach(&locked, path, true), Err(Error::NotPermitted), "{path}");
        }
        // The copy shows what the view does.
        assert_eq!(read(&vfs, &locked, "open/note").unwrap(), b"note");
        assert_eq!(read(&vfs, &locked, "ln/note").unwrap(), b"note");
        assert_eq!(read(&vfs, &locked, "folder/bin/sh").unwrap(), b"sh");
        // The view had neither done to it: it keeps its ids and its locks.
        assert_eq!(view.mount.view_id(), Some(1));
        assert_eq!(view.mount.view_owner(), Some(4));
        assert_eq!(vfs.detach(&view, "shut", false), Err(Error::NotPermitted));
        vfs.detach(&view, "open", false).unwrap();
        // What is no view is not copied.
        let copied = vfs.copy_view(&place(&vfs, "scratch"), false, 2, 0);
        assert_eq!(copied.err(), Some(Error::NotSupported));
    }

    #[test]
    fn a_copy_is_independent_of_the_original_and_keeps_each_stack_in_order() {
        let vfs = world();
        let view = container(&vfs);
        vfs.attach(&view, "etc/f", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        vfs.attach_over(&view, "etc/f", &place(&vfs, "two"), &ALICE, RW).unwrap();
        vfs.attach(&view, "u/l", &place(&vfs, "mask"), &ALICE, RW).unwrap();
        let copy = vfs.copy_view(&view, false, 2, 0).unwrap();
        assert_eq!(read(&vfs, &copy, "etc/f").unwrap(), b"two");
        assert_eq!(read(&vfs, &copy, "bin/sh").unwrap(), b"sh");
        assert_eq!(vfs.stat(&K, &copy, "u/l/secret").err(), Some(Error::NotFound));

        // Changes in the copy are not the original's, and the other way.
        vfs.detach(&copy, "etc/f", false).unwrap();
        assert_eq!(read(&vfs, &copy, "etc/f").unwrap(), b"mine");
        assert_eq!(read(&vfs, &view, "etc/f").unwrap(), b"two");
        vfs.detach(&copy, "u/l", false).unwrap();
        assert_eq!(read(&vfs, &copy, "u/l/secret").unwrap(), b"secret");
        assert_eq!(vfs.stat(&K, &view, "u/l/secret").err(), Some(Error::NotFound));
        vfs.attach(&view, "later", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        vfs.attach(&copy, "other", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        assert_eq!(vfs.stat(&K, &copy, "later").err(), Some(Error::NotFound));
        assert_eq!(vfs.stat(&K, &view, "other").err(), Some(Error::NotFound));
        // The order goes on from the original's: a later attachment over a
        // copied one is on top of it.
        vfs.attach_over(&copy, "etc/f", &place(&vfs, "two"), &ALICE, RW).unwrap();
        assert_eq!(read(&vfs, &copy, "etc/f").unwrap(), b"two");
        vfs.detach(&copy, "etc/f", false).unwrap();
        assert_eq!(read(&vfs, &copy, "etc/f").unwrap(), b"mine");
        // A copy of a copy has what the copy has.
        let again = vfs.copy_view(&copy, true, 5, 6).unwrap();
        assert_eq!(read(&vfs, &again, "etc/f").unwrap(), b"mine");
        assert_eq!(vfs.detach(&again, "etc/f", false), Err(Error::NotPermitted));
    }

    #[test]
    fn a_copied_view_keeps_the_hidden_attachments_and_the_folders_they_lie_in() {
        let vfs = world();
        let view = masked(&vfs);
        vfs.attach_over(&view, "u", &place(&vfs, "scratch"), &ALICE, RW).unwrap();
        let copy = vfs.copy_view(&view, false, 2, 0).unwrap();
        assert_eq!(read(&vfs, &copy, "u/note").unwrap(), b"note");
        vfs.detach(&copy, "u", false).unwrap();
        // The mask the folder hid is still there, locked.
        assert_eq!(id(&vfs, &copy, "u/l"), id(&vfs, &vfs.root(), "mask"));
        assert_eq!(vfs.detach(&copy, "u/l", false), Err(Error::NotPermitted));
        assert_eq!(read(&vfs, &copy, "bin/sh").unwrap(), b"sh");
    }

    #[test]
    fn pivot_root_makes_a_view_of_the_new_root_with_the_old_one_beneath_it() {
        let vfs = world();
        let view = container(&vfs);
        vfs.attach_under(&view, "newroot", &place(&vfs, "newroot"), &ALICE, RW).unwrap();
        vfs.attach(&view, "newroot/data", &place(&vfs, "scratch"), &ALICE, LOCKED).unwrap();
        vfs.attach(&view, "newroot/etc/hosts", &place(&vfs, "hosts"), &ALICE, RO).unwrap();
        let new = place_in(&vfs, &view, "newroot");
        assert!(new.in_view());

        let pivoted = vfs.pivot_root(&view, &new, "old", false, 7, 3).unwrap();
        assert!(pivoted.in_view());
        assert_eq!(pivoted.mount.view_id(), Some(7));
        assert_eq!(pivoted.mount.view_owner(), Some(3));
        // The new root: its filesystem, with what was attached beneath it.
        assert_eq!(read(&vfs, &pivoted, "bin/ash").unwrap(), b"ash");
        assert_eq!(read(&vfs, &pivoted, "data/note").unwrap(), b"note");
        assert_eq!(read(&vfs, &pivoted, "etc/hosts").unwrap(), b"mine");
        assert_eq!(writable(&vfs, &pivoted, "etc/hosts"), Err(Error::ReadOnly));
        // The old root, where it was put: all it showed.
        assert_eq!(read(&vfs, &pivoted, "old/bin/sh").unwrap(), b"sh");
        assert_eq!(read(&vfs, &pivoted, "old/newroot/bin/ash").unwrap(), b"ash");
        // The attachments keep their locks, and the old root may be taken
        // away, as umount of it is after a pivot_root.
        assert_eq!(vfs.detach(&pivoted, "data", false), Err(Error::NotPermitted));
        vfs.detach(&pivoted, "etc/hosts", false).unwrap();
        vfs.detach(&pivoted, "old", false).unwrap();
        // What shows at `old` now is the new root's own directory of that
        // name, empty.
        assert_eq!(vfs.stat(&K, &pivoted, "old/bin").err(), Some(Error::NotFound));
        assert_eq!(id(&vfs, &pivoted, "old"), id(&vfs, &vfs.root(), "newroot/old"));
        // The view it was made from is as it was.
        assert_eq!(read(&vfs, &view, "newroot/etc/hosts").unwrap(), b"mine");
        assert_eq!(read(&vfs, &view, "bin/sh").unwrap(), b"sh");

        // For a user map of another owner, all that is copied is locked.
        let nested = vfs.pivot_root(&view, &new, "old", true, 8, 3).unwrap();
        assert_eq!(vfs.detach(&nested, "etc/hosts", false), Err(Error::NotPermitted));
        assert_eq!(vfs.detach(&nested, "data", true), Err(Error::NotPermitted));
        assert_eq!(read(&vfs, &nested, "old/bin/sh").unwrap(), b"sh");
        vfs.detach(&nested, "old", false).unwrap();
    }

    #[test]
    fn pivot_root_over_keeps_the_new_root_and_attaches_the_old_one_nowhere() {
        let vfs = world();
        let view = container(&vfs);
        vfs.attach_under(&view, "newroot", &place(&vfs, "newroot"), &ALICE, RW).unwrap();
        vfs.attach(&view, "newroot/data", &place(&vfs, "scratch"), &ALICE, LOCKED).unwrap();
        let new = place_in(&vfs, &view, "newroot");
        let pivoted = vfs.pivot_root_over(&view, &new, false, 7, 3).unwrap();
        assert_eq!(pivoted.mount.view_id(), Some(7));
        assert_eq!(read(&vfs, &pivoted, "bin/ash").unwrap(), b"ash");
        assert_eq!(read(&vfs, &pivoted, "data/note").unwrap(), b"note");
        assert_eq!(vfs.detach(&pivoted, "data", false), Err(Error::NotPermitted));
        // Nothing of the old root is reached by any name, `..` included.
        assert_eq!(vfs.stat(&ALICE, &pivoted, "old/bin").err(), Some(Error::NotFound));
        assert_eq!(vfs.stat(&ALICE, &pivoted, "bin/sh").err(), Some(Error::NotFound));
        assert_eq!(vfs.stat(&ALICE, &pivoted, "..").unwrap().kind, Kind::Directory);
        assert_eq!(read(&vfs, &pivoted, "../bin/ash").unwrap(), b"ash");
        // The old view is as it was, and its root is still the caller's to
        // hold, as it is the one the pivot left.
        assert_eq!(read(&vfs, &view, "bin/sh").unwrap(), b"sh");
        assert_eq!(read(&vfs, &view, "newroot/bin/ash").unwrap(), b"ash");
        // As `pivot_root` refuses what has no view's root to leave.
        assert_eq!(vfs.pivot_root_over(&new, &new, false, 8, 0).err(), Some(Error::NotSupported));
    }

    #[test]
    fn pivot_root_of_a_place_makes_it_the_root_and_refuses_what_has_no_root_to_leave() {
        let vfs = world();
        let view = container(&vfs);
        let new = place(&vfs, "newroot");
        let pivoted = vfs.pivot_root(&view, &new, "old", false, 2, 0).unwrap();
        assert_eq!(read(&vfs, &pivoted, "bin/ash").unwrap(), b"ash");
        assert_eq!(read(&vfs, &pivoted, "old/bin/sh").unwrap(), b"sh");
        assert_eq!(vfs.stat(&ALICE, &pivoted, "old/..").unwrap().kind, Kind::Directory);
        // The root of a view leaves, and not a place of the tree.
        let refused = vfs.pivot_root(&new, &new, "old", false, 3, 0);
        assert_eq!(refused.err(), Some(Error::NotSupported));
        vfs.attach(&view, "x/y", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        let folder = place_in(&vfs, &view, "x");
        let refused = vfs.pivot_root(&folder, &new, "old", false, 3, 0);
        assert_eq!(refused.err(), Some(Error::NotSupported));
        // A view folder with no directory under it is no new root.
        let refused = vfs.pivot_root(&view, &folder, "old", false, 3, 0);
        assert_eq!(refused.err(), Some(Error::NotSupported));
        // A view's own root is: the copy is another view, with the first one
        // where the old root goes.
        let second = vfs.pivot_root(&view, &view, "old", false, 3, 0).unwrap();
        assert_eq!(read(&vfs, &second, "bin/sh").unwrap(), b"sh");
        assert_eq!(read(&vfs, &second, "old/x/y").unwrap(), b"mine");
    }

    /// A copy made while the view's attachments change is one the view had
    /// at some moment: whole, never part of a change, and the view goes on.
    ///
    /// The changes only stack and take away an attachment on a place that
    /// stays: the host has no grace periods (`rcu::defer` frees at once
    /// without the kernel's hooks), so no directory of a tmpfs may be
    /// changed while another thread reads it, as a copy does.
    #[test]
    fn a_copy_made_while_the_view_changes_is_a_view_it_had() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        let (scratch, mask) = (place(&vfs, "scratch"), place(&vfs, "mask"));
        vfs.attach(&view, "keep/inner", &scratch, &ALICE, RW).unwrap();
        /// Sets its flag when a side ends, or fails, so that the other does.
        struct Ends<'a>(&'a AtomicBool);
        impl Drop for Ends<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let (changed, copied) = (AtomicBool::new(false), AtomicBool::new(false));
        let tries = AtomicUsize::new(0);
        // Of two tries that end after a change, the second began after it
        // too: it has the view to itself, and the next change meets a third.
        let let_it_copy = || {
            let enough = tries.load(Ordering::Acquire) + 2;
            while tries.load(Ordering::Acquire) < enough && !copied.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
        };
        let (mut whole, mut busy) = (0, 0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let _ends = Ends(&changed);
                for _ in 0..1000 {
                    vfs.attach_over(&view, "keep/inner", &mask, &ALICE, RW).unwrap();
                    let_it_copy();
                    vfs.detach(&view, "keep/inner", false).unwrap();
                    let_it_copy();
                }
            });
            let _ends = Ends(&copied);
            while !changed.load(Ordering::Acquire) {
                match vfs.copy_view(&view, true, 2, 1) {
                    Ok(copy) => {
                        // Either of the moments: the scratch place alone, or
                        // the mask over it, and both locked.
                        let shown = listed(&vfs, &place_in(&vfs, &copy, "keep/inner"));
                        assert!(shown.is_empty() || shown == ["note"], "{shown:?}");
                        assert_eq!(listed(&vfs, &copy), ["keep"]);
                        assert_eq!(
                            vfs.detach(&copy, "keep/inner", false),
                            Err(Error::NotPermitted)
                        );
                        whole += 1;
                    }
                    Err(Error::InUse) => busy += 1,
                    Err(err) => panic!("{err:?}"),
                }
                tries.fetch_add(1, Ordering::Release);
            }
        });
        assert!(whole >= 2000, "{whole} copies, and {busy} tries that gave none");
        assert_eq!(read(&vfs, &view, "keep/inner/note").unwrap(), b"note");
    }

    #[test]
    fn an_attachment_says_how_it_was_made_and_is_remounted() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 1, 0).unwrap();
        let scratch = place(&vfs, "scratch");
        vfs.attach(&view, "open", &scratch, &ALICE, RW).unwrap();
        vfs.attach(&view, "shut", &scratch, &ALICE, LOCKED).unwrap();
        vfs.attach(
            &view,
            "shut_ro",
            &scratch,
            &ALICE,
            super::AttachFlags { read_only: true, locked: true },
        )
        .unwrap();
        vfs.attach_over(&view, "open/inner", &scratch, &ALICE, LOCKED).unwrap();
        let state = |path| vfs.attachment_state(&view, path);
        assert_eq!(state("shut").map(|s| (s.flags, s.locked_on_top)), Ok((LOCKED, false)));
        assert_eq!(state("open").map(|s| s.locked_on_top), Ok(true));
        assert_eq!(state("nothing").err(), Some(Error::InvalidArgument));
        assert_eq!(state("").err(), Some(Error::InvalidArgument));

        // Read-only and back, and what was locked read-only stays so.
        assert_eq!(writable(&vfs, &view, "open/note"), Ok(()));
        vfs.remount(&view, "open", true).unwrap();
        assert_eq!(writable(&vfs, &view, "open/note"), Err(Error::ReadOnly));
        vfs.remount(&view, "open", false).unwrap();
        assert_eq!(writable(&vfs, &view, "open/note"), Ok(()));
        vfs.remount(&view, "shut", true).unwrap();
        assert_eq!(state("shut").map(|s| s.flags.read_only), Ok(true));
        assert_eq!(vfs.remount(&view, "shut_ro", false), Err(Error::NotPermitted));
        assert_eq!(vfs.remount(&view, "shut_ro", true), Ok(()));
        assert_eq!(vfs.remount(&view, "", true), Err(Error::InvalidArgument));
        assert_eq!(vfs.remount(&vfs.root(), "x", true), Err(Error::NotSupported));

        // A bind of a read-only place is no way to write to it, and a
        // remount says so.
        vfs.attach(&view, "kept", &scratch, &ALICE, RO).unwrap();
        let kept = vfs.resolve(&ALICE, &view, "kept").unwrap();
        vfs.bind_over(&view, "again", &kept, &ALICE, RW).unwrap();
        assert_eq!(vfs.remount(&view, "again", false), Err(Error::NotPermitted));
        assert_eq!(writable(&vfs, &view, "again/note"), Err(Error::ReadOnly));
        assert_eq!(vfs.remount(&view, "again", true), Ok(()));
        vfs.remount(&view, "kept", false).unwrap();
        assert_eq!(writable(&vfs, &view, "kept/note"), Ok(()));
    }

    /// The folders made on the way to an attachment show directories of the
    /// place above them, and a remount of that place is theirs too.
    #[test]
    fn a_remount_holds_for_the_folders_on_the_way_to_an_attachment() {
        let vfs = world();
        let view = container(&vfs);
        let (rootfs, hosts) = (place(&vfs, "rootfs"), place(&vfs, "hosts"));
        vfs.attach(&view, "etc/hosts", &hosts, &ALICE, RW).unwrap();
        vfs.attach(&view, "again", &rootfs, &ALICE, RW).unwrap();
        vfs.attach_over(&view, "again/u/l/hosts", &hosts, &ALICE, RW).unwrap();
        let makes = |view: &Location, path: &str| {
            vfs.make_directory(&ALICE, view, path, super::DIR)?;
            vfs.remove(&ALICE, view, path)
        };
        let places = [
            (".", ["new", "etc/new", "etc/../new"], "again/u/l/new", "etc/hosts"),
            ("again", ["again/new", "again/u/new", "again/u/l/new"], "etc/new", "again/u/l/hosts"),
        ];
        for (at, inside, beside, attached) in places {
            vfs.remount(&view, at, true).unwrap();
            let copy = vfs.copy_view(&view, false, 2, 0).unwrap();
            for view in [&view, &copy] {
                for path in inside {
                    assert_eq!(makes(view, path), Err(Error::ReadOnly), "{path}");
                }
                // What is attached there, or elsewhere, has its own.
                assert_eq!(makes(view, beside), Ok(()), "{beside}");
                assert_eq!(writable(&vfs, view, attached), Ok(()), "{attached}");
            }
            vfs.remount(&view, at, false).unwrap();
            for path in inside {
                assert_eq!(makes(&view, path), Ok(()), "{path}");
            }
        }
        // One attached for reading alone starts so, and a remount lifts it.
        vfs.attach(&view, "sealed", &rootfs, &ALICE, RO).unwrap();
        vfs.attach_over(&view, "sealed/u/l/hosts", &hosts, &ALICE, RW).unwrap();
        for (read_only, expected) in [(true, Err(Error::ReadOnly)), (false, Ok(()))] {
            for path in ["sealed/new", "sealed/u/new", "sealed/u/l/new"] {
                assert_eq!(makes(&view, path), expected, "{path}");
            }
            assert_eq!(writable(&vfs, &view, "sealed/u/l/hosts"), Ok(()));
            if read_only {
                vfs.remount(&view, "sealed", false).unwrap();
            }
        }
    }

    /// A view attached for reading alone shows the directories under its
    /// folders so too, to a change of their owner, mode or times.
    #[test]
    fn a_folder_reached_for_reading_alone_shows_its_directory_so() {
        let vfs = world();
        let view = container(&vfs);
        vfs.attach(&view, "etc/hosts", &place(&vfs, "hosts"), &ALICE, RW).unwrap();
        vfs.attach_under(&view, "newroot", &place(&vfs, "newroot"), &ALICE, RW).unwrap();
        let new = place_in(&vfs, &view, "newroot");
        let pivoted = vfs.pivot_root(&view, &new, "old", false, 7, 3).unwrap();
        let shown = |path| place_in(&vfs, &pivoted, path).under().unwrap().writable();
        for (read_only, expected) in [(false, Ok(())), (true, Err(Error::ReadOnly))] {
            vfs.remount(&pivoted, "old", read_only).unwrap();
            assert_eq!(shown("old"), expected);
            assert_eq!(shown("old/etc"), expected);
            assert_eq!(shown("."), Ok(()));
        }
    }

    #[test]
    fn a_view_keeps_the_id_and_owner_it_was_made_with() {
        let vfs = world();
        let view = vfs.make_view(&ALICE, 12, 34).unwrap();
        assert_eq!(view.mount.view_id(), Some(12));
        assert_eq!(view.mount.view_owner(), Some(34));
        assert_eq!(vfs.root().mount.view_owner(), None);
    }
}
