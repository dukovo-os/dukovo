// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests of filling a filesystem that lost a disk (ADR 1344): its
//! mirrored chunks go on taking a stripe on the missing disk, `btrfs
//! check` finds them whole, and a new disk, or the old one come back, gets
//! what it lacks from a scrub; and a power cut while such chunks are made.

use std::collections::BTreeSet;
use std::format;
use std::vec::Vec;

use radix_block::DeviceRef;
use radix_vfs::mem;
use radix_vfs::{Error, FileSystem};

use super::XorShift;
use super::full::made;
use super::raid::{
    DISK, assert_checks, assert_reads, blank, check_disks, disks_of, images_of, mkfs_disks,
    mount_all, write_file,
};
use super::rw::{Model, fill_up, snapshot};
use super::write::{CrashDisk, Op, writable};
use crate::BtrfsFs;
use crate::chunk::{Stripe, kind};
use crate::cow::Writer;
use crate::grow::disks_needed;
use crate::volume::Volume;

/// Checks every set of `least` of the disks `images` come from reads
/// `model` alone.
pub(super) fn assert_each_reads(images: &[Vec<u8>], least: usize, model: &Model, what: &str) {
    for i in 0..images.len() {
        let mut some = disks_of(images);
        some.rotate_left(i);
        some.truncate(least);
        let fs = mount_all(&some, false, true).unwrap();
        assert_reads(&fs, model, &format!("{what}, {least} disks from {i}"));
    }
}

/// Fills a filesystem of `profile` on `n` disks that lost `lost` of them,
/// and as many disks alike that lost none; then puts blank disks in the
/// place of those lost.
fn fills_and_is_mended(profile: &str, n: usize, lost: usize) {
    let what = format!("{profile} on {n} disks less {lost}");
    let images = mkfs_disks(n, &["-d", profile, "-m", profile]);
    let whole = {
        let fs = mount_all(&disks_of(&images), true, false).unwrap();
        fs.info()
    };
    let disks = disks_of(&images[..n - lost]);
    let fs = mount_all(&disks, true, true).unwrap();
    // It holds as much as with every disk, and says so.
    assert_eq!((fs.info().blocks, fs.info().free), (whole.blocks, whole.free), "{what}");
    let mut model = Model::new();
    let written = fill_up(&fs.root(), &mut model, 0) as u64;
    assert!((written + 1) << 20 >= whole.free * 4096, "{what}: {written} MiB of {whole:?}");
    fs.sync().unwrap();
    drop(fs);
    let (sound, text) = check_disks(&images_of(&disks));
    assert!(sound, "{what}, full: btrfs check failed:\n{text}");
    let fs = mount_all(&disks_of(&images_of(&disks)), true, true).unwrap();
    assert_reads(&fs, &model, &format!("{what}, full"));
    drop(fs);
    // New disks get the copies those lost never had.
    let fs = mount_all(&disks, true, true).unwrap();
    let mut mended = disks.clone();
    for devid in n - lost + 1..=n {
        let new = blank(DISK);
        let counts = fs.replace_disk(devid as u64, new.clone()).unwrap();
        assert_eq!(counts.uncorrectable_errors, 0, "{what}: {counts:?}");
        mended.push(new);
    }
    assert_eq!((fs.disks(), fs.behind()), ((n, 0), 0), "{what}");
    fs.sync().unwrap();
    drop(fs);
    let images = images_of(&mended);
    assert_checks(&images, &format!("{what}, mended"));
    assert_each_reads(&images, n - lost, &model, &format!("{what}, mended"));
}

#[test]
fn raid1_that_lost_a_disk_fills_as_before_and_is_mended() {
    fills_and_is_mended("raid1", 2, 1);
}

#[test]
fn raid1c3_that_lost_a_disk_fills_as_before_and_is_mended() {
    fills_and_is_mended("raid1c3", 3, 1);
}

#[test]
fn raid1c3_that_lost_two_disks_fills_as_before_and_is_mended() {
    fills_and_is_mended("raid1c3", 3, 2);
}

#[test]
fn a_lost_disk_that_comes_back_gets_what_was_written_without_it() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let mut model = Model::new();
    let fs = mount_all(&disks, true, false).unwrap();
    write_file(&fs, &mut model, "before", 1, 2 << 20);
    fs.sync().unwrap();
    drop(fs);
    let fs = mount_all(&disks[..1], true, true).unwrap();
    fill_up(&fs.root(), &mut model, 0);
    fs.sync().unwrap();
    drop(fs);
    let fs = mount_all(&disks, true, false).unwrap();
    assert_eq!((fs.disks(), fs.behind()), ((2, 0), 1));
    assert_reads(&fs, &model, "the disk is back");
    let counts = fs.scrub(true).unwrap();
    assert_eq!(counts.uncorrectable_errors, 0, "{counts:?}");
    assert_eq!(fs.behind(), 0);
    fs.sync().unwrap();
    drop(fs);
    let images = images_of(&disks);
    assert_checks(&images, "scrubbed");
    assert_each_reads(&images, 1, &model, "scrubbed");
}

#[test]
fn a_disk_that_fails_as_the_filesystem_fills_does_not_stop_it() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let fs = mount_all(&disks, true, false).unwrap();
    let free = fs.info().free * 4096;
    let mut model = Model::new();
    write_file(&fs, &mut model, "before", 1, 4 << 20);
    fs.sync().unwrap();
    disks[1].fail_after(10);
    write_file(&fs, &mut model, "as it fails", 2, 4 << 20);
    fs.sync().unwrap();
    assert_eq!(fs.volume().missing(), 1, "the failed disk is left out");
    let written = 8 + fill_up(&fs.root(), &mut model, 0) as u64;
    assert!((written + 1) << 20 >= free, "{written} MiB of {free} bytes");
    fs.sync().unwrap();
    drop(fs);
    let image = images_of(&disks[..1]);
    let (sound, text) = check_disks(&image);
    assert!(sound, "the disk that stayed: btrfs check failed:\n{text}");
    assert_each_reads(&image, 1, &model, "the disk that stayed");
}

/// Power goes while a mirror with a disk missing makes a chunk of data:
/// the last sync stays, whatever the disk that is there wrote after it.
#[test]
fn a_power_cut_as_chunks_are_made_without_a_disk_keeps_the_last_sync() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let mut model = Model::new();
    let chunks = |fs: &BtrfsFs| fs.volume().with_chunks(|map| map.chunks().len());
    let fs = mount_all(&disks, true, false).unwrap();
    let before = chunks(&fs);
    // All but 2 MiB of the chunk of 64 MiB that mkfs makes for data.
    for n in 0..31 {
        write_file(&fs, &mut model, &format!("f{n}"), n, 2 << 20);
    }
    fs.sync().unwrap();
    assert_eq!(chunks(&fs), before);
    drop(fs);
    let disk = mem::arc(CrashDisk::new(&images_of(&disks)[0])).unwrap();
    let mut states = std::vec![model.clone()];
    {
        let device: DeviceRef = disk.clone();
        let fs = BtrfsFs::mount_disks(&[device], true, true).unwrap();
        for round in 0..3 {
            write_file(&fs, &mut model, &format!("round-{round}"), 100 + round, 3 << 20);
            fs.root().remove(&format!("f{round}")).unwrap();
            model.remove(&format!("/f{round}"));
            fs.sync().unwrap();
            states.push(model.clone());
        }
        assert!(chunks(&fs) > before, "no chunk was made");
    }
    let ops = disk.ops();
    let mut cuts: BTreeSet<usize> = BTreeSet::new();
    let mut random = XorShift(0xdead_d15c);
    for (at, op) in ops.iter().enumerate() {
        if matches!(op, Op::Flush | Op::Through(..)) {
            cuts.extend([at, at + 1]);
        }
    }
    for cut in cuts {
        let (medium, durable) = disk.cut(cut, || random.next() & 1 == 0);
        let (sound, text) = check_disks(core::slice::from_ref(&medium));
        assert!(sound, "a cut before op {cut} of {}: btrfs check failed:\n{text}", ops.len());
        let fs = mount_all(&[writable(&medium)], false, true).unwrap();
        assert!(
            snapshot(&fs.root()) == states[durable],
            "a cut before op {cut} of {} holds sync {durable}",
            ops.len()
        );
    }
}

/// Chunks are made for data on disks of any sizes, with any of them
/// missing, until none has room: their copies are on distinct disks, one
/// of them there; they go on a missing disk only when too few of the
/// others have room; and they hold what `df` said was free, less a chunk.
#[test]
fn chunks_take_what_is_free_on_disks_of_any_sizes_with_any_missing() {
    let mut random = XorShift(0x1343);
    let profiles = [kind::RAID1, kind::RAID1C3, kind::RAID1C4, kind::RAID10, kind::RAID0];
    for round in 0..120 {
        let profile = profiles[round % profiles.len()];
        let copies = match profile {
            kind::RAID0 => 1,
            _ => disks_needed(profile).unwrap(),
        };
        let sizes: Vec<u64> = (0..copies.max(2) + random.below(3))
            .map(|_| {
                let mib = [1024, 2048, 5000, 800 + random.below(4000)][random.below(4)] as u64;
                (mib << 20) + [0, 1000 << 10, random.below(4096) as u64 * 4096][random.below(3)]
            })
            .collect();
        let mut disks = made(&sizes, profile);
        let lost = if copies == 1 { 0 } else { random.below(copies) };
        for _ in 0..lost {
            disks.remove(random.below(disks.len()));
        }
        let what = format!("{profile:#x} on {sizes:?} less {lost}");
        let devices: Vec<DeviceRef> = disks.iter().map(|d| d.clone() as DeviceRef).collect();
        let volume = Volume::open_disks(&devices).unwrap();
        let before = volume.with_chunks(|map| map.chunks().len());
        let mut w = Writer::new(&volume).unwrap();
        let free = w.free_for_data(&volume).unwrap();
        while match w.new_chunk(&volume, kind::DATA, 0) {
            Ok(()) => true,
            Err(Error::NoSpace) => false,
            Err(e) => panic!("{what}: {e:?}"),
        } {}
        let held = w.data_room(&volume);
        assert_eq!(w.free_for_data(&volume), Ok(held), "{what}: free that no chunk can take");
        // RAID10 takes as many disks as it can for each chunk, which leaves
        // more on the largest of disks unlike.
        if profile != kind::RAID10 {
            let chunk = sizes.iter().sum::<u64>() / 10 + (16 << 20);
            assert!(held + chunk >= free, "{what}: {held} bytes of {free}");
        }
        let there = |s: &Stripe| volume.disks().iter().any(|d| d.devid == s.devid && d.present());
        volume.with_chunks(|map| {
            let mut lacked = false;
            for chunk in &map.chunks()[before..] {
                let devids: BTreeSet<u64> = chunk.stripes.iter().map(|s| s.devid).collect();
                assert_eq!(devids.len(), chunk.stripes.len(), "{what}: {chunk:?}");
                for copies in chunk.stripes.chunks(copies) {
                    assert!(copies.iter().any(there), "{what}: no disk has all of {chunk:?}");
                }
                let lacks = !chunk.stripes.iter().all(there);
                assert!(lacks || !lacked, "{what}: a missing disk was taken too soon");
                lacked = lacks;
            }
        });
    }
}
