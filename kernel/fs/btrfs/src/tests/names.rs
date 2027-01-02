// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names a directory keeps from its lookups (ADR 0659): found again
//! without the transaction, and never once a change moved them. What
//! lookups find while another thread changes the directory is in the tests
//! beside the crate, which wait for readers as the kernel does.

use std::format;
use std::sync::mpsc;
use std::time::Duration;

use radix_block::DeviceRef;
use radix_vfs::mem::KArc;
use radix_vfs::{Error, FileSystem, Kind, NodeRef};

use super::write::{mkfs_empty, writable};
use super::{DIR, FILE};
use crate::fs::{BtrfsFs, KEPT};

/// An empty filesystem, mounted to write.
fn mounted() -> KArc<BtrfsFs> {
    let disk = writable(&mkfs_empty(&[]));
    let device: DeviceRef = disk;
    BtrfsFs::mount_writable(device).unwrap()
}

/// The inode number of what `name` in `dir` names, or why there is none.
fn id(dir: &NodeRef, name: &str) -> Result<u64, Error> {
    dir.lookup(name).map(|node| node.stat().id)
}

#[test]
fn a_name_found_before_is_found_again_while_the_transaction_is_held() {
    let fs = mounted();
    let root = fs.root();
    let dir = root.create("d", Kind::Directory, DIR).unwrap();
    let file = dir.create("f", Kind::File, FILE).unwrap();
    let found = dir.lookup("f").unwrap();
    assert_eq!(found.stat().id, file.stat().id);

    // With the transaction held, as a long write holds it, a lookup the
    // directory kept answers; one it did not waits for the walk.
    let held = fs.hold_transaction();
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let looker = scope.spawn(|| {
            tx.send(id(&dir, "f")).unwrap();
            tx.send(id(&root, "d")).unwrap();
        });
        let kept = rx.recv_timeout(Duration::from_secs(10));
        assert_eq!(kept, Ok(Ok(file.stat().id)), "a kept name waited for the transaction");
        drop(held);
        assert!(rx.recv().unwrap().is_ok());
        looker.join().unwrap();
    });
}

#[test]
fn a_renamed_or_removed_name_is_never_found_where_it_was() {
    let fs = mounted();
    let root = fs.root();
    let a = root.create("a", Kind::Directory, DIR).unwrap();
    let b = root.create("b", Kind::Directory, DIR).unwrap();
    let one = a.create("one", Kind::File, FILE).unwrap().stat().id;
    let two = a.create("two", Kind::File, FILE).unwrap().stat().id;
    assert_eq!(id(&a, "one"), Ok(one));
    assert_eq!(id(&a, "two"), Ok(two));

    // Within the directory, and over another name kept.
    a.rename("one", &*a, "uno").unwrap();
    assert_eq!(id(&a, "one"), Err(Error::NotFound));
    assert_eq!(id(&a, "uno"), Ok(one));
    a.rename("uno", &*a, "two").unwrap();
    assert_eq!(id(&a, "uno"), Err(Error::NotFound));
    assert_eq!(id(&a, "two"), Ok(one));

    // Across directories, and back.
    a.rename("two", &*b, "moved").unwrap();
    assert_eq!(id(&a, "two"), Err(Error::NotFound));
    assert_eq!(id(&b, "moved"), Ok(one));
    b.rename("moved", &*a, "two").unwrap();
    assert_eq!(id(&b, "moved"), Err(Error::NotFound));
    assert_eq!(id(&a, "two"), Ok(one));

    // Removed while its node is held, then made again: a new file.
    let held = a.lookup("two").unwrap();
    a.remove("two").unwrap();
    assert_eq!(id(&a, "two"), Err(Error::NotFound));
    let again = a.create("two", Kind::File, FILE).unwrap().stat().id;
    assert_ne!(again, one);
    assert_eq!(id(&a, "two"), Ok(again));
    drop(held);

    // A second name, and the first one gone.
    let file = a.lookup("two").unwrap();
    b.link("second", &file).unwrap();
    assert_eq!(id(&b, "second"), Ok(again));
    a.remove("two").unwrap();
    assert_eq!(id(&a, "two"), Err(Error::NotFound));
    assert_eq!(id(&b, "second"), Ok(again));
}

/// The name after `cursor` in `dir`, and the cursor after it.
fn after(dir: &NodeRef, cursor: u64) -> Option<(u64, String)> {
    let mut found = None;
    dir.list(cursor, &mut |next, name, _| {
        found = Some((next, name.to_string()));
        false
    })
    .unwrap();
    found
}

/// As `find -exec sed -i` does: each file that the listing gives is
/// written anew and renamed over the old one, which puts its name last.
#[test]
fn a_listing_has_an_end_before_the_names_that_are_replaced_while_it_goes_on() {
    let fs = mounted();
    let root = fs.root();
    let dir = root.create("dir", Kind::Directory, DIR).unwrap();
    assert!(after(&dir, dir.list_end().unwrap()).is_none());
    for name in ["a", "b", "c"] {
        dir.create(name, Kind::File, FILE).unwrap();
    }
    let end = dir.list_end().unwrap();
    let (mut cursor, mut seen) = (0, Vec::new());
    while let Some((next, name)) = after(&dir, cursor)
        && next <= end
    {
        dir.create("new", Kind::File, FILE).unwrap();
        dir.rename("new", &*dir, &name).unwrap();
        cursor = next;
        seen.push(name);
    }
    assert_eq!(seen, ["a", "b", "c"]);
    // The three are there, after where that listing ended.
    assert!(after(&dir, 0).is_some_and(|(next, name)| next > end && name == "a"));
    assert!(dir.list_end().unwrap() > end);
    assert!(root.lookup("dir").unwrap().lookup("a").unwrap().list_end().is_err());
}

#[test]
fn a_name_whose_node_went_is_looked_up_again() {
    let fs = mounted();
    let root = fs.root();
    let dir = root.create("d", Kind::Directory, DIR).unwrap();
    let made = dir.create("f", Kind::File, FILE).unwrap().stat().id;
    // Nobody holds the file once the lookup's node is dropped and the
    // filesystem lets go of the nodes it kept.
    assert_eq!(id(&dir, "f"), Ok(made));
    fs.let_go_of_kept();
    assert_eq!(id(&dir, "f"), Ok(made));
    fs.let_go_of_kept();
    fs.sync().unwrap();
    assert_eq!(id(&dir, "f"), Ok(made));
}

#[test]
fn a_file_no_one_holds_is_kept_and_found_again_while_the_transaction_is_held() {
    let fs = mounted();
    let root = fs.root();
    let dir = root.create("d", Kind::Directory, DIR).unwrap();
    let made = dir.create("f", Kind::File, FILE).unwrap().stat().id;
    assert_eq!(id(&dir, "f"), Ok(made));

    // No one holds the file's node now, as between two requests that open
    // it: the filesystem kept it (ADR 0772), so its name still leads to it.
    let held = fs.hold_transaction();
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let looker = scope.spawn(|| tx.send(id(&dir, "f")).unwrap());
        let kept = rx.recv_timeout(Duration::from_secs(10));
        assert_eq!(kept, Ok(Ok(made)), "the name of a kept node waited for the transaction");
        drop(held);
        looker.join().unwrap();
    });
}

#[test]
fn the_nodes_kept_are_the_last_ones_looked_up() {
    let fs = mounted();
    let root = fs.root();
    let dir = root.create("d", Kind::Directory, DIR).unwrap();
    let count = KEPT + 10;
    let made: std::vec::Vec<u64> = (0..count)
        .map(|n| dir.create(&format!("f{n}"), Kind::File, FILE).unwrap().stat().id)
        .collect();
    assert_eq!(fs.kept(), KEPT);
    for (n, made) in made.iter().enumerate() {
        assert_eq!(id(&dir, &format!("f{n}")), Ok(*made));
    }
    assert_eq!(fs.kept(), KEPT);
}

#[test]
fn the_nodes_kept_go_with_the_filesystem() {
    let fs = mounted();
    let root = fs.root();
    let file = root.create("f", Kind::File, FILE).unwrap();
    let node = KArc::downgrade(&file);
    drop(file);
    drop(root);
    assert!(node.upgrade().is_some(), "the filesystem keeps the file's node");
    // Each node holds what the filesystem's nodes share: were the kept
    // ones not let go of, neither would ever go.
    drop(fs);
    assert!(node.upgrade().is_none(), "a kept node outlived its filesystem");
}

#[test]
fn a_subvolume_whose_files_were_looked_up_is_removed_once_no_one_holds_them() {
    let fs = mounted();
    let root = fs.root();
    root.make_subvolume("sub").unwrap();
    let sub = root.lookup("sub").unwrap();
    sub.create("f", Kind::File, FILE).unwrap();
    assert!(sub.lookup("f").is_ok());
    drop(sub);
    assert!(fs.kept() > 0);
    root.remove_subvolume("sub").unwrap();
    assert_eq!(id(&root, "sub"), Err(Error::NotFound));
}

#[test]
fn more_names_than_a_directory_keeps_are_all_found() {
    let fs = mounted();
    let root = fs.root();
    let dir = root.create("d", Kind::Directory, DIR).unwrap();
    let files: std::vec::Vec<NodeRef> =
        (0..200).map(|n| dir.create(&format!("file-{n}"), Kind::File, FILE).unwrap()).collect();
    for _ in 0..3 {
        for (n, file) in files.iter().enumerate() {
            assert_eq!(id(&dir, &format!("file-{n}")), Ok(file.stat().id));
        }
    }
}
