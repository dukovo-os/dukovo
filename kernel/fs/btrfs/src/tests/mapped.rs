// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests of files that programs have mapped (ADR 1420): what they
//! store reaches the disk with the right checksums, keeps to the room
//! there is and to quotas, never enters a snapshot taken before it, and is
//! durable once an fsync returned.

use std::collections::BTreeMap;
use std::vec::Vec;

use radix_block::DeviceRef;
use radix_vfs::cache::Mapped;
use radix_vfs::cache::fake::{self, Program};
use radix_vfs::{Error, FileSystem, Kind, mem};

use super::FILE;
use super::files::{contents, noise};
use super::fsync::{every_cut_keeps, throughs};
use super::rw::{Model, Thing, fill_up, mount_rw, put, synced};
use super::write::{CrashDisk, mkfs_empty, writable};
use crate::fs::BtrfsFs;

#[test]
fn what_a_program_stores_to_a_mapped_file_reaches_the_disk() {
    for args in [&[][..], &["--mixed"], &["--csum", "sha256"]] {
        let disk = writable(&mkfs_empty(args));
        let fs = mount_rw(&disk);
        let root = fs.root();
        let bytes = fake::check_stores(&*fs, &root, "mapped.db");
        fake::check_stores_without_a_name(&*fs, &root);
        fake::check_holes_are_read_in_runs(&*fs, &root);
        let model = Model::from([("/mapped.db".into(), Thing::File(bytes))]);
        synced(&fs, &disk, &model, "stores to a mapped file");
    }
}

#[test]
fn stores_to_a_compressed_file_are_compressed_as_they_were_held_still() {
    let disk = writable(&mkfs_empty(&[]));
    let fs = mount_rw(&disk);
    fs.set_compress(true);
    let node = fs.root().create("text", Kind::File, FILE).unwrap();
    let mut bytes = b"compresses well; ".repeat(20_000);
    put(&node, 0, &bytes);
    fs.sync().unwrap();
    node.forget();
    let file = node.map_file().unwrap();
    let program = Program::new(file, 0..84).unwrap();
    for at in [0, 131_000, 131_072, 300_000] {
        program.store(file, at, b"stored").unwrap();
        bytes[at as usize..at as usize + 6].copy_from_slice(b"stored");
    }
    let model = Model::from([("/text".into(), Thing::File(bytes))]);
    synced(&fs, &disk, &model, "stores to a compressed file");
}

#[test]
fn a_first_store_without_room_fails_and_changes_nothing() {
    let disk = writable(&mkfs_empty(&[]));
    let fs = mount_rw(&disk);
    let root = fs.root();
    let node = root.create("mapped", Kind::File, FILE).unwrap();
    let bytes = noise(1, 1 << 20);
    put(&node, 0, &bytes);
    fs.sync().unwrap();
    let mut model = Model::from([("/mapped".into(), Thing::File(bytes))]);
    fill_up(&root, &mut model, 0);
    let file = node.map_file().unwrap();
    let program = Program::new(file, 0..256).unwrap();
    let mut failed = 0;
    for index in 0..256 {
        match program.store(file, index * 4096, b"stored") {
            Ok(()) => {
                let Some(Thing::File(bytes)) = model.get_mut("/mapped") else { unreachable!() };
                bytes[index as usize * 4096..][..6].copy_from_slice(b"stored");
            }
            Err(err) => {
                assert_eq!(err, Mapped::Failed(Error::NoSpace));
                failed += 1;
            }
        }
    }
    assert!(failed > 200, "{failed} of 256 stores failed");
    // What the stores that went through took is there for the sync.
    synced(&fs, &disk, &model, "stores to a full disk");
}

#[test]
fn a_first_store_past_a_quota_fails() {
    let disk = writable(&mkfs_empty(&[]));
    let fs = mount_rw(&disk);
    fs.quota(true).unwrap();
    let root = fs.root();
    let node = root.create("mapped", Kind::File, FILE).unwrap();
    put(&node, 0, &noise(1, 512 << 10));
    fs.sync().unwrap();
    fs.limit_qgroup(5, 512 << 10, u64::MAX).unwrap();
    let file = node.map_file().unwrap();
    let program = Program::new(file, 0..128).unwrap();
    // A changed page takes new room until the next commit.
    let full = Err(Mapped::Failed(Error::QuotaExceeded));
    assert_eq!(program.store(file, 0, b"stored"), full);
    fs.limit_qgroup(5, 1 << 20, u64::MAX).unwrap();
    program.store(file, 0, b"stored").unwrap();
    fs.sync().unwrap();
}

#[test]
fn a_snapshot_has_what_was_stored_before_it_and_nothing_after() {
    let disk = writable(&mkfs_empty(&[]));
    let fs = mount_rw(&disk);
    let root = fs.root();
    root.make_subvolume("data").unwrap();
    let data = root.lookup("data").unwrap();
    let node = data.create("mapped", Kind::File, FILE).unwrap();
    put(&node, 0, &[0; 8192]);
    let file = node.map_file().unwrap();
    let program = Program::new(file, 0..2).unwrap();
    program.store(file, 0, b"before").unwrap();
    root.snapshot("snap", &data, true).unwrap();
    program.store(file, 0, b"after!").unwrap();
    program.store(file, 4096, b"after!").unwrap();
    fs.sync().unwrap();
    let snapped = root.lookup("snap").unwrap().lookup("mapped").unwrap();
    let bytes = contents(&*snapped, 4096).unwrap();
    assert_eq!((&bytes[..6], &bytes[4096..4102]), (&b"before"[..], &[0; 6][..]));
    // It is read-only: its files are seen, and not stored to.
    let file = snapped.map_file().unwrap();
    let reader = Program::new(file, 0..2).unwrap();
    assert_eq!(reader.load(file, 0, 6), Ok(b"before".to_vec()));
    assert_eq!(reader.store(file, 0, b"x"), Err(Mapped::Failed(Error::ReadOnly)));
}

#[test]
fn a_power_cut_keeps_what_was_stored_before_an_fsync() {
    let disk = mem::arc(CrashDisk::new(&mkfs_empty(&[]))).unwrap();
    let mut states: BTreeMap<usize, Model> = BTreeMap::from([(0, Model::new())]);
    {
        let device: DeviceRef = disk.clone();
        let fs = BtrfsFs::mount_writable(device).unwrap();
        let node = fs.root().create("db-shm", Kind::File, FILE).unwrap();
        let mut bytes: Vec<u8> = noise(1, 64 << 10);
        put(&node, 0, &bytes);
        fs.sync().unwrap();
        let file = node.map_file().unwrap();
        let program = Program::new(file, 0..16).unwrap();
        let state = |bytes: &[u8]| Model::from([("/db-shm".into(), Thing::File(bytes.to_vec()))]);
        states.insert(throughs(&disk), state(&bytes));
        for round in 0..2usize {
            for page in [round, 5, 15 - round] {
                let (at, data) = (page * 4096 + round * 100, noise((round * 16 + page) as u64, 90));
                program.store(file, at as u64, &data).unwrap();
                bytes[at..at + 90].copy_from_slice(&data);
            }
            node.sync().unwrap();
            states.insert(throughs(&disk), state(&bytes));
        }
    }
    every_cut_keeps(&disk, &states, 0x3a9);
}
