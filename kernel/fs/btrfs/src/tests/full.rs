// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests of full disks (ADRs 0131, 1262 and 1343): what a write was
//! told it has room for is on the disk after a sync, whatever the disk's
//! size leaves over, in how many pieces its free space is, and whatever
//! else takes room before the write-back.

use std::format;
use std::vec::Vec;

use radix_block::DeviceRef;
use radix_block::ram::RamDisk;
use radix_vfs::mem::{self, KArc};
use radix_vfs::{BALANCE_SINGLE, Balance, BalanceArgs, Error, FileSystem, Kind, Slice};

use super::files::noise;
use super::raid::{assert_reads, disks_of, mkfs_disks, mount_all, write_file};
use super::rw::{Model, Thing, fill_up, mkfs_with, mount_rw, put, snapshot, synced};
use super::write::{mkfs_empty, mkfs_sized, writable};
use super::{FILE, XorShift, scratch};
use crate::chunk::kind;
use crate::cow::Writer;
use crate::fs::{BtrfsFs, default_subvolume};
use crate::make::{self, Options};
use crate::volume::Volume;

/// A filesystem on disks of `sizes` bytes, its chunks all of `profile`
/// ([`kind`], or [`BALANCE_SINGLE`]).
pub(super) fn made(sizes: &[u64], profile: u64) -> Vec<KArc<RamDisk>> {
    let disks: Vec<_> =
        sizes.iter().map(|size| mem::arc(RamDisk::new(size / 512, false)).unwrap()).collect();
    let device: DeviceRef = disks[0].clone();
    make::make(&device, &Options::new(b"", 1_793_592_777)).unwrap();
    let fs = BtrfsFs::mount_writable(device).unwrap();
    for disk in &disks[1..] {
        fs.add_disk(disk.clone()).unwrap();
    }
    fs.balance(&converts(profile, true)).unwrap();
    fs.sync().unwrap();
    disks
}

/// A balance that converts data to `profile`, and all else if `all`.
fn converts(profile: u64, all: bool) -> Balance {
    let data = BalanceArgs { on: true, convert: profile, soft: false };
    let rest = if all { data } else { BalanceArgs::default() };
    Balance { data, metadata: rest, system: rest }
}

#[test]
fn what_a_write_took_is_written_back_on_disks_that_chunks_do_not_divide() {
    // The rest is too small for a stripe's 64 KiB, or for the smallest
    // chunk; three disks give two copies no even number of places.
    for (n, rest) in [(1, 20 << 10), (1, 1000 << 10), (3, 1000 << 10)] {
        let what = format!("{n} disks with a rest of {rest} bytes");
        let profile = if n == 1 { BALANCE_SINGLE } else { kind::RAID1 };
        let disks = made(&std::vec![(112 << 20) + rest; n], profile);
        let fs = mount_all(&disks, true, false).unwrap();
        let mut model = Model::new();
        let written = fill_up(&fs.root(), &mut model, 0);
        assert!(written >= 30, "{what}: {written} MiB");
        fs.sync().unwrap_or_else(|e| panic!("{what}, full: sync: {e:?}"));
        assert_reads(&fs, &model, &what);
        // Nothing is said to be free that a write is refused.
        let free = fs.info().free * 4096;
        assert!(free < 1 << 20, "{what}: {free} bytes free");
        drop(fs);
        // Mounted again, it can be made less full, and filled again.
        let fs = mount_all(&disks, true, false).unwrap();
        for n in 0..4 {
            fs.root().remove(&format!("full-{n}")).unwrap();
            model.remove(&format!("/full-{n}"));
        }
        fs.sync().unwrap();
        let again = fill_up(&fs.root(), &mut model, 1000);
        assert!(again >= 3, "{what}: {again} MiB in the place of 4");
        fs.sync().unwrap_or_else(|e| panic!("{what}, full again: sync: {e:?}"));
        assert_reads(&fs, &model, &what);
    }
}

#[test]
fn what_compresses_is_written_back_to_a_disk_free_in_pieces() {
    let disk = writable(&mkfs_empty(&[]));
    let fs = mount_rw(&disk);
    let mut model = Model::new();
    for n in 0..1024 {
        write_file(&fs, &mut model, &format!("page-{n}"), n, 4096);
    }
    fs.sync().unwrap();
    fill_up(&fs.root(), &mut model, 0);
    fs.sync().unwrap();
    for n in (0..1024).step_by(2) {
        fs.root().remove(&format!("page-{n}")).unwrap();
        model.remove(&format!("/page-{n}"));
    }
    fs.sync().unwrap();
    // Half of each chunk of 128 KiB is zeros: its frame is far longer than
    // any free range, and shorter than what it holds.
    fs.set_compress(true);
    let mut data = noise(1, 1 << 20);
    for chunk in data.chunks_mut(128 << 10) {
        chunk[64 << 10..].fill(0);
    }
    let file = fs.root().create("shrinks", Kind::File, FILE).unwrap();
    put(&file, 0, &data);
    model.insert("/shrinks".into(), Thing::File(data));
    synced(&fs, &disk, &model, "compressed");
}

/// Writes `synced` MiB to `fs` and syncs them, and `waits` MiB that do not
/// go to the disk before `call`; checks both are there after a sync.
/// Returns what `call` did, and how many MiB less are free after it.
fn while_data_waits(
    fs: &BtrfsFs,
    (synced, waits): (usize, usize),
    what: &str,
    call: impl FnOnce() -> Result<(), Error>,
) -> (Result<(), Error>, u64) {
    let mut model = Model::new();
    write_file(fs, &mut model, "synced", 1, synced << 20);
    let file = fs.root().create("waits", Kind::File, FILE).unwrap();
    fs.sync().unwrap();
    // Nothing but the chunks made for it is new.
    let data = noise(2, waits << 20);
    put(&file, 0, &data);
    model.insert("/waits".into(), Thing::File(data));
    let free = fs.info().free * 4096;
    let done = call();
    let lost = free.saturating_sub(fs.info().free * 4096) >> 20;
    fs.sync().unwrap_or_else(|e| panic!("{what}: {synced} and {waits} MiB, {done:?}: {e:?}"));
    assert_reads(fs, &model, what);
    (done, lost)
}

/// Data waits to be written back, in chunks made for it, while a disk is
/// removed or the chunks are converted to two copies: what is left holds it
/// too, or the call is refused.
#[test]
fn data_that_waits_keeps_its_room_while_chunks_move() {
    for (synced, waits, done) in [
        (10, 20, Ok(())),
        (20, 60, Ok(())),
        (60, 40, Err(Error::NoSpace)),
        (70, 20, Err(Error::NoSpace)),
    ] {
        let disks = disks_of(&mkfs_disks(2, &["-d", "single", "-m", "single"]));
        let fs = mount_all(&disks, true, false).unwrap();
        let (removed, lost) =
            while_data_waits(&fs, (synced, waits), "a disk removed", || fs.remove_disk(2));
        assert_eq!(removed, done, "a disk removed: {synced} and {waits} MiB");
        // Refused, it leaves no chunk made for what could not move.
        assert!(done.is_ok() || lost == 0, "a removal refused took {lost} MiB");
    }
    for (synced, waits, done) in [(20, 30, Ok(())), (40, 60, Err(Error::NoSpace))] {
        let fs = mount_rw(&writable(&mkfs_sized(256 << 20, &[])));
        let (converted, lost) = while_data_waits(&fs, (synced, waits), "two copies", || {
            fs.balance(&converts(kind::DUP, false)).map(|_| ())
        });
        assert_eq!(converted, done, "two copies: {synced} and {waits} MiB");
        // What moved before there was no more room has its second copy.
        assert!(done.is_ok() || lost <= synced as u64, "a conversion refused took {lost} MiB");
    }
}

/// The disk that holds the only data chunk, an empty one, is removed: the
/// next write still has a chunk to go to.
#[test]
fn a_disk_removed_with_the_only_data_chunk_leaves_another() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "single", "-m", "single"]));
    let fs = mount_all(&disks, true, false).unwrap();
    let on = fs.volume().with_chunks(|map| {
        map.chunks().iter().find(|c| c.kind & kind::DATA != 0).unwrap().stripes[0].devid
    });
    fs.remove_disk(on).unwrap();
    let mut model = Model::new();
    write_file(&fs, &mut model, "after", 1, 1 << 20);
    fs.sync().unwrap();
    assert_reads(&fs, &model, "after the removal");
}

/// Small files fill what is left of block groups that data and metadata
/// share: they leave the data that waits its room.
#[test]
fn small_files_leave_data_that_waits_its_room_in_mixed_groups() {
    for (synced, waits) in [(70, 30), (40, 60)] {
        let what = format!("{synced} and {waits} MiB");
        let fs = mount_rw(&writable(&mkfs_empty(&["--mixed"])));
        let mut model = Model::new();
        write_file(&fs, &mut model, "synced", 1, synced << 20);
        fs.sync().unwrap();
        write_file(&fs, &mut model, "waits", 2, waits << 20);
        let root = fs.root();
        let made =
            (0..).take_while(|n| match root.create(&format!("small-{n}"), Kind::File, FILE) {
                Ok(_) => true,
                Err(Error::NoSpace) => false,
                Err(e) => panic!("{what}: create: {e:?}"),
            });
        let made = made.count();
        assert!(made > 300, "{what}: {made} files");
        fs.sync().unwrap_or_else(|e| panic!("{what}: sync after {made} files: {e:?}"));
        for n in 0..300 {
            root.remove(&format!("small-{n}")).unwrap_or_else(|e| panic!("{what}: {n}: {e:?}"));
        }
        fs.sync().unwrap();
        assert!(snapshot(&root)["/waits"] == model["/waits"], "{what}: what waited differs");
    }
    // What waits and compresses to nearly nothing is written back when a
    // change needs its room.
    let fs = mount_rw(&writable(&mkfs_empty(&["--mixed"])));
    fs.set_compress(true);
    let zeros = fs.root().create("zeros", Kind::File, FILE).unwrap();
    let took = zeros.write(0, &Slice(&std::vec![0; 160 << 20])).unwrap();
    assert!((90 << 20..160 << 20).contains(&took), "the disk was never full: {took}");
    for n in 0..5000 {
        let made = fs.root().create(&format!("small-{n}"), Kind::File, FILE);
        made.unwrap_or_else(|e| panic!("zeros wait: create {n}: {e:?}"));
    }
}

/// A file as Linux makes small ones, its data in its extent item, is cut
/// short on a disk full of data that waits: that takes a page, or fails.
#[test]
fn cutting_an_inline_file_leaves_data_that_waits_its_room() {
    let small = noise(1, 1500);
    let dir = scratch("small");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("small"), &small).unwrap();
    let image = mkfs_with(&[], &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let fs = mount_rw(&writable(&image));
    let mut model = Model::new();
    fill_up(&fs.root(), &mut model, 0);
    let file = fs.root().lookup("small").unwrap();
    assert_eq!(file.set_size(1000), Err(Error::NoSpace), "no page is free");
    fs.sync().unwrap();
    let read = snapshot(&fs.root());
    assert!(model.iter().all(|(path, thing)| read[path] == *thing), "what waited differs");
    fs.root().remove("full-0").unwrap();
    model.remove("/full-0");
    fs.sync().unwrap();
    file.set_size(900).unwrap();
    assert_eq!(file.write(900, &Slice(b"more")), Ok(4));
    model.insert("/small".into(), Thing::File([&small[..900], b"more"].concat()));
    fs.sync().unwrap();
    assert_reads(&fs, &model, "cut once there is room");
}

/// Files are made, written over, cut and removed at random on disks that
/// stay nearly full, what compresses beside what does not: whatever was
/// refused, no sync fails, and what was accepted reads back.
#[test]
fn random_work_on_full_disks_fails_no_sync() {
    let rest = 20 << 10;
    let layouts = [
        (made(&[(112 << 20) + rest], BALANCE_SINGLE), true),
        (made(&[(192 << 20) + rest], kind::DUP), false),
        (made(&[(112 << 20) + rest, 160 << 20, (128 << 20) + rest], kind::RAID1), true),
    ];
    for (seed, (disks, compress)) in layouts.iter().enumerate() {
        let what = format!("{} disks, compressed: {compress}", disks.len());
        let fs = mount_all(disks, true, false).unwrap();
        fs.set_compress(*compress);
        let root = fs.root();
        let mut model = Model::new();
        fill_up(&root, &mut model, 0);
        fs.sync().unwrap();
        let mut random = XorShift(seed as u64 + 1);
        let (mut refused, mut filled) = (0, 0);
        for round in 0..40 {
            for _ in 0..12 {
                // Pages written over one by one leave what is free in pieces.
                for _ in 0..24 {
                    let path = model.keys().nth(random.below(model.len())).unwrap().clone();
                    let Some(Thing::File(bytes)) = model.get_mut(&path) else { unreachable!() };
                    let at = random.below(bytes.len() / 4096 + 1) * 4096;
                    let data = noise(random.next(), 4096);
                    if at + 4096 <= bytes.len()
                        && root.lookup(&path[1..]).unwrap().write(at as u64, &Slice(&data)).is_ok()
                    {
                        bytes[at..at + 4096].copy_from_slice(&data);
                    }
                }
                let path = model.keys().nth(random.below(model.len())).unwrap().clone();
                let file = root.lookup(&path[1..]).unwrap();
                let Some(Thing::File(bytes)) = model.get_mut(&path) else { unreachable!() };
                match random.below(4) {
                    0 => {
                        root.remove(&path[1..]).unwrap();
                        model.remove(&path);
                    }
                    1 => {
                        let size = random.below(bytes.len() + 1);
                        file.set_size(size as u64).unwrap();
                        bytes.truncate(size);
                    }
                    _ => {
                        // Half of it zeros, a page at a time or all in one.
                        let mut data = noise(random.next(), 1 + random.below(600 << 10));
                        let run = [4096, 128 << 10][random.below(2)];
                        data.chunks_mut(run).step_by(2).for_each(|part| part.fill(0));
                        let at = random.below(bytes.len() + 1);
                        let took = file.write(at as u64, &Slice(&data)).unwrap_or(0);
                        refused += usize::from(took < data.len());
                        bytes.resize(bytes.len().max(at + took), 0);
                        bytes[at..at + took].copy_from_slice(&data[..took]);
                    }
                }
                if model.len() < 40 {
                    filled += 1000;
                    fill_up(&root, &mut model, filled);
                }
            }
            fs.sync().unwrap_or_else(|e| panic!("{what}: sync {round}: {e:?}"));
        }
        assert!(refused > 0, "{what}: it was never full");
        assert_reads(&fs, &model, &what);
    }
}

/// Files are written, synced and removed on disks nearly full while their
/// chunks move, or are refused to: no sync fails and no removal, then or
/// after.
#[test]
fn syncs_and_removals_work_beside_chunks_that_move_on_full_disks() {
    for (seed, profile) in [BALANCE_SINGLE, kind::DUP].into_iter().enumerate() {
        let what = format!("chunks of profile {profile:#x}");
        let disks = made(&[160 << 20, 160 << 20], profile);
        let fs = mount_all(&disks, true, false).unwrap();
        let root = fs.root();
        let mut model = Model::new();
        fill_up(&root, &mut model, 0);
        fs.sync().unwrap();
        let model = std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let mut random = XorShift(seed as u64 + 1);
                for round in 1..=60 {
                    for _ in 0..3 {
                        let path = model.keys().nth(random.below(model.len())).unwrap().clone();
                        let removed = root.remove(&path[1..]);
                        removed.unwrap_or_else(|e| panic!("{what}: removal {round}: {e:?}"));
                        model.remove(&path);
                    }
                    fill_up(&root, &mut model, round * 1000);
                    fs.sync().unwrap_or_else(|e| panic!("{what}: sync {round}: {e:?}"));
                }
                model
            });
            let all = BalanceArgs { on: true, convert: 0, soft: false };
            let all = Balance { data: all, metadata: all, system: all };
            while !writer.is_finished() {
                let _ = fs.balance(&all);
                if fs.remove_disk(2).is_ok() {
                    // There was room for once: a new one takes its place.
                    let new = mem::arc(RamDisk::new((160 << 20) / 512, false)).unwrap();
                    fs.add_disk(new).unwrap();
                }
            }
            writer.join().unwrap()
        });
        fs.sync().unwrap();
        assert_reads(&fs, &model, &what);
    }
}

/// One of the three disks of `fs` that holds no data chunk, so that nothing
/// is lost with it.
fn without_data(fs: &BtrfsFs) -> u64 {
    fs.volume().with_chunks(|map| {
        let data = |devid| {
            let mut data = map.chunks().iter().filter(|c| c.kind & kind::DATA != 0);
            data.any(|c| c.stripes.iter().any(|s| s.devid == devid))
        };
        (1..=3).rev().find(|&devid| !data(devid)).unwrap()
    })
}

/// A disk that is not there takes no chunk for new data: not one that fails
/// after chunks were made on it, nor one whose removal was refused.
#[test]
fn no_chunk_goes_on_a_disk_that_is_not_there() {
    let disks = disks_of(&mkfs_disks(3, &["-d", "single", "-m", "raid1"]));
    let fs = mount_all(&disks, true, false).unwrap();
    let mut model = Model::new();
    write_file(&fs, &mut model, "before", 1, 1 << 20);
    fs.sync().unwrap();
    let lost = without_data(&fs);
    // The disks' free ranges are read while all are there, and the commit
    // that finds one failing has nothing on it alone.
    assert!(fs.info().free > 0);
    disks[lost as usize - 1].fail_after(0);
    write_file(&fs, &mut model, "as it fails", 2, 4096);
    fs.sync().unwrap();
    assert_eq!(fs.volume().missing(), 1);
    let mut next = 0;
    for what in ["it failed", "its removal was refused"] {
        next += 1000;
        let written = fill_up(&fs.root(), &mut model, next);
        fs.sync().unwrap_or_else(|e| panic!("{what}, {written} MiB: {e:?}"));
        assert_eq!(fs.volume().missing(), 1, "{what}");
        assert_eq!(fs.remove_disk(lost), Err(Error::NoSpace), "{what}");
    }
    assert_reads(&fs, &model, "without the disk");
}

/// The disk put in the place of a missing one takes no data of its own till
/// it is rebuilt: when it fails before, nothing is lost with it.
#[test]
fn no_data_goes_only_on_a_disk_that_is_being_rebuilt() {
    let disks = disks_of(&mkfs_disks(3, &["-d", "single", "-m", "raid1"]));
    let fs = mount_all(&disks, true, false).unwrap();
    let mut model = Model::new();
    write_file(&fs, &mut model, "before", 1, 1 << 20);
    fs.sync().unwrap();
    let lost = without_data(&fs);
    drop(fs);
    let mut left = disks;
    left.remove(lost as usize - 1);
    let fs = mount_all(&left, true, true).unwrap();
    fill_up(&fs.root(), &mut model, 0);
    fs.sync().unwrap();
    // Only the new disk has room, so every write asks for a chunk on it.
    let new = writable(&std::vec![0; 128 << 20]);
    std::thread::scope(|scope| {
        let rebuild = scope.spawn(|| fs.replace_disk(lost, new.clone()));
        while fs.volume().missing() > 0 && !rebuild.is_finished() {
            std::thread::yield_now();
        }
        let file = fs.root().create("meanwhile", Kind::File, FILE).unwrap();
        let data = noise(9, 1 << 20);
        let took = file.write(0, &Slice(&data)).unwrap_or(0);
        model.insert("/meanwhile".into(), Thing::File(data[..took].to_vec()));
        if !rebuild.is_finished() {
            new.fail_after(0);
        }
        let rebuilt = rebuild.join().unwrap().map(|_| ());
        fs.sync().unwrap_or_else(|e| panic!("rebuilt: {rebuilt:?}: {e:?}"));
        assert_reads(&fs, &model, "after the rebuild");
    });
}

/// A volume whose last data chunk went, with metadata chunks on all its
/// disk since, takes data again once a balance has taken those that hold
/// nothing out.
#[test]
fn a_disk_all_given_to_metadata_takes_data_after_a_balance() {
    let disk = &made(&[128 << 20], BALANCE_SINGLE)[0];
    {
        let device: DeviceRef = disk.clone();
        let volume = Volume::open(device).unwrap();
        let mut writer = Writer::new(&volume).unwrap();
        for (start, _, flags) in writer.space.groups().unwrap() {
            if flags & kind::DATA != 0 {
                writer.remove_chunk(&volume, start).unwrap();
            }
        }
        while writer.new_chunk(&volume, kind::METADATA, 0).is_ok() {}
        writer.commit(&volume).unwrap();
    }
    let fs = mount_rw(disk);
    let file = fs.root().create("file", Kind::File, FILE).unwrap();
    assert_eq!(file.write(0, &Slice(&[1; 8192])), Err(Error::NoSpace));
    let metadata = BalanceArgs { on: true, convert: 0, soft: false };
    let rest = BalanceArgs::default();
    fs.balance(&Balance { metadata, data: rest, system: rest }).unwrap();
    put(&file, 0, &noise(1, 16 << 20));
    fs.sync().unwrap();
}

/// A write asks for room behind data that is written back before its turn
/// comes: what it then needs is its own room alone, and the disk has it.
#[test]
fn a_write_behind_data_just_written_back_finds_its_room() {
    let disk = &made(&[128 << 20], BALANCE_SINGLE)[0];
    let fs = mount_rw(disk);
    let inner = fs.inner();
    let subvol = default_subvolume(fs.volume()).unwrap();
    let room = fs.hold_transaction().unwrap().writer.data_room(fs.volume());
    inner.reserve_data(subvol, room).unwrap();
    std::thread::scope(|scope| {
        let held = fs.hold_transaction();
        let write = scope.spawn(|| inner.reserve_data(subvol, 1 << 20));
        while inner.reserved() == room {
            std::thread::yield_now();
        }
        inner.release_data(subvol, room);
        drop(held);
        assert_eq!(write.join().unwrap(), Ok(()));
    });
}
