// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests of what goes wrong with a filesystem whose disks do not all
//! hold the same (ADR 1344): disks that each ran alone, the good disk
//! failing while another is behind, a replace beside a scrub, and an fsync
//! after a disk failed.

use std::format;

use radix_block::DeviceRef;
use radix_vfs::mem;
use radix_vfs::{Error, FileSystem, SliceMut};

use super::degraded::assert_each_reads;
use super::files::noise;
use super::full::made;
use super::raid::{
    DISK, assert_checks, assert_reads, blank, check_disks, disks_of, images_of, mkfs_disks,
    mount_all, write_file,
};
use super::rw::{Model, put, snapshot};
use super::write::image_of;
use crate::chunk::kind;
use crate::volume::Volume;

/// The disks of a mirror each ran alone, and numbered their commits alike:
/// where one has a tree block, the other has one as sound, of the same
/// transaction, and with other content. A scrub makes the one that made
/// fewer commits as the other.
#[test]
fn disks_that_each_ran_alone_are_one_again_after_a_scrub() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let mut model = Model::new();
    let fs = mount_all(&disks, true, false).unwrap();
    write_file(&fs, &mut model, "both", 1, 100_000);
    fs.sync().unwrap();
    drop(fs);
    for (i, name, commits) in [(0, "first", 6), (1, "other", 5)] {
        let mut own = model.clone();
        let fs = mount_all(&disks[i..=i], true, true).unwrap();
        // More than a leaf of items, which later commits leave as it is.
        for n in 0..300 {
            write_file(&fs, &mut own, &format!("{name}-{n}"), 1000 * i as u64 + n, 100);
        }
        for n in 0..commits {
            write_file(&fs, &mut own, &format!("{name}-late-{n}"), 10 * i as u64 + n, 50_000);
            fs.sync().unwrap();
        }
        if i == 0 {
            model = own;
        }
    }
    let fs = mount_all(&disks, true, false).unwrap();
    assert_eq!(fs.behind(), 1);
    assert_reads(&fs, &model, "both disks");
    let counts = fs.scrub(true).unwrap();
    assert_eq!(counts.uncorrectable_errors, 0, "{counts:?}");
    assert!(counts.verify_errors > 0, "no block differed though sound: {counts:?}");
    fs.sync().unwrap();
    drop(fs);
    let images = images_of(&disks);
    assert_checks(&images, "scrubbed");
    for image in &images {
        let alone = core::slice::from_ref(image);
        let (sound, text) = check_disks(alone);
        assert!(sound, "a disk alone: btrfs check failed:\n{text}");
    }
    assert_each_reads(&images, 1, &model, "scrubbed");
}

/// Each disk of a mirror made chunks alone, in commits of the same number:
/// the chunk trees differ, and each is sound. The one of the disk that made
/// more commits counts, from the first block read, whichever disk that is.
#[test]
fn disks_that_each_made_chunks_alone_mount_with_the_newest_ones() {
    for (first, other) in [((80, 3), (20, 1)), ((20, 3), (80, 1)), ((20, 1), (80, 3))] {
        let what = format!("{first:?} and {other:?}");
        let disks = made(&[512 << 20; 2], kind::RAID1);
        let mut model = Model::new();
        let fs = mount_all(&disks, true, false).unwrap();
        write_file(&fs, &mut model, "both", 1, 100 << 20);
        fs.sync().unwrap();
        drop(fs);
        let both = model.clone();
        for (i, (mib, commits)) in [first, other].into_iter().enumerate() {
            let mut own = both.clone();
            let fs = mount_all(&disks[i..=i], true, true).unwrap();
            write_file(&fs, &mut own, "alone", 2 + i as u64, mib << 20);
            fs.sync().unwrap();
            for n in 0..commits {
                write_file(&fs, &mut own, &format!("late-{n}"), n, 5000);
                fs.sync().unwrap();
            }
            if commits == 3 {
                model = own;
            }
        }
        let fs = mount_all(&disks, true, false).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(fs.behind(), 1, "{what}");
        assert_reads(&fs, &model, &what);
        write_file(&fs, &mut model, "together", 9, 100 << 20);
        assert_eq!(fs.scrub(true).unwrap().uncorrectable_errors, 0, "{what}");
        fs.sync().unwrap();
        drop(fs);
        let images: std::vec::Vec<_> = disks.iter().map(|d| image_of(d, 512 << 20)).collect();
        assert_checks(&images, &what);
        assert_each_reads(&images, 1, &model, &what);
    }
}

/// The disks of a mirror each ran alone and made equally many commits: the
/// one the mount names counts, and the other is behind.
#[test]
fn disks_that_made_equally_many_commits_alone_are_told_apart() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let mut models = [Model::new(), Model::new()];
    for (i, model) in models.iter_mut().enumerate() {
        let fs = mount_all(&disks[i..=i], true, true).unwrap();
        for n in 0..4 {
            write_file(&fs, model, &format!("f{n}"), 10 * i as u64 + n, 50_000 + 50_000 * i);
            fs.sync().unwrap();
        }
    }
    let fs = mount_all(&disks, true, false).unwrap();
    assert_eq!(fs.behind(), 1);
    assert_reads(&fs, &models[0], "both");
    assert_eq!(fs.scrub(true).unwrap().uncorrectable_errors, 0);
    fs.sync().unwrap();
    drop(fs);
    let images = images_of(&disks);
    assert_checks(&images, "scrubbed");
    assert_each_reads(&images, 1, &models[0], "scrubbed");
}

/// The disk that has everything fails while the other is behind: nothing
/// can be made durable then, and no sync says that it was.
#[test]
fn no_sync_succeeds_once_every_disk_left_is_behind() {
    let start = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let mut before = Model::new();
    let fs = mount_all(&start[..1], true, true).unwrap();
    write_file(&fs, &mut before, "alone", 1, 2 << 20);
    fs.sync().unwrap();
    drop(fs);
    let start = images_of(&start);
    for after in 0..24 {
        let disks = disks_of(&start);
        let fs = mount_all(&disks, true, false).unwrap();
        assert_eq!(fs.behind(), 1);
        let mut model = before.clone();
        write_file(&fs, &mut model, "after", 2, 2 << 20);
        disks[0].fail_after(after);
        let synced = fs.sync().is_ok();
        // Whole, then, before the disk failed.
        assert!(!synced || fs.disks().1 == 0, "{after}: a sync that no disk has");
        if !synced {
            assert!(fs.sync().is_err(), "{after}: a second sync");
        }
        drop(fs);
        disks[0].fail_after(u32::MAX);
        let fs = mount_all(&disks, false, true).unwrap();
        let read = snapshot(&fs.root());
        // The disk may have the commit it failed to say it has.
        assert!(read == model || !synced && read == before, "{after}: synced {synced}");
    }
}

/// A disk that is there is replaced, and the rebuild leaves a sector no
/// copy mends, so the new disk has no superblock: no data of which it would
/// hold the only copy goes on it.
#[test]
fn data_of_one_copy_never_goes_on_a_disk_not_rebuilt() {
    let disks = disks_of(&mkfs_disks(3, &["-d", "single", "-m", "raid1"]));
    let fs = mount_all(&disks, true, false).unwrap();
    let mut model = Model::new();
    write_file(&fs, &mut model, "damaged", 1, 1 << 20);
    fs.sync().unwrap();
    let data = |fs: &crate::BtrfsFs| {
        fs.volume().with_chunks(|map| {
            let data = map.chunks().iter().filter(|c| c.kind & kind::DATA != 0);
            data.map(|c| c.stripes[0].devid).collect::<std::vec::Vec<_>>()
        })
    };
    let on = data(&fs)[0];
    let bytes = image_of(&disks[on as usize - 1], DISK as usize);
    let sector = &noise(1, 1 << 20)[..4096];
    let at = bytes.chunks(4096).position(|c| c == sector).unwrap() * 4096;
    disks[on as usize - 1].load(at as u64, &[0; 4096]).unwrap();
    let old = (1..=3).find(|devid| *devid != on).unwrap();
    let new = blank(DISK);
    let counts = fs.replace_disk(old, new.clone()).unwrap();
    assert_eq!((counts.uncorrectable_errors, fs.behind()), (1, 1), "{counts:?}");
    fs.root().remove("damaged").unwrap();
    model.remove("/damaged");
    for n in 0..80 {
        write_file(&fs, &mut model, &format!("f{n}"), 100 + n, 1 << 20);
    }
    fs.sync().unwrap();
    assert!(!data(&fs).contains(&old), "{:?}", data(&fs));
    // The damaged file gone, a scrub makes the new disk whole, and it then
    // takes such data too.
    assert_eq!(fs.scrub(true).unwrap().uncorrectable_errors, 0);
    assert_eq!(fs.behind(), 0);
    for n in 80..140 {
        write_file(&fs, &mut model, &format!("f{n}"), 100 + n, 1 << 20);
    }
    fs.sync().unwrap();
    assert!(data(&fs).contains(&old), "{:?}", data(&fs));
    drop(fs);
    let mut mended = disks;
    mended[old as usize - 1] = new;
    let fs = mount_all(&mended, true, false).unwrap();
    assert_reads(&fs, &model, "the new disk rebuilt");
}

/// A disk that is there is not given up for the copies on one that missed
/// commits.
#[test]
fn a_disk_the_others_lag_behind_is_not_replaced() {
    let disks = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let mut model = Model::new();
    let fs = mount_all(&disks[..1], true, true).unwrap();
    write_file(&fs, &mut model, "alone", 1, 2 << 20);
    fs.sync().unwrap();
    drop(fs);
    let fs = mount_all(&disks, true, false).unwrap();
    assert_eq!(fs.replace_disk(1, blank(DISK)).err(), Some(Error::NotSupported));
    assert_eq!(fs.scrub(true).unwrap().uncorrectable_errors, 0);
    fs.replace_disk(1, blank(DISK)).unwrap();
    assert_reads(&fs, &model, "replaced");
}

/// A scrub that began before a disk was put in the place of another passed
/// some of its places already, and does not make it up to date.
#[test]
fn a_scrub_leaves_a_disk_put_in_since_it_began_behind() {
    let disks = disks_of(&mkfs_disks(3, &["-d", "raid1c3", "-m", "raid1c3"]));
    let devices: std::vec::Vec<_> = disks[..2].iter().map(|d| d.clone() as DeviceRef).collect();
    let volume = Volume::open_disks(&devices).unwrap();
    let missing = volume.disks().iter().position(|d| !d.present()).unwrap();
    let before = volume.put_in();
    let new: DeviceRef = mem::arc(radix_block::ram::RamDisk::new(DISK / 512, false)).unwrap();
    volume.replace(missing, &new).unwrap();
    assert!(!volume.caught_up(before));
    assert!(volume.disks()[missing].behind() && volume.disks()[missing].rebuilding());
    assert!(volume.caught_up(volume.put_in()));
    assert!(!volume.disks()[missing].behind() && !volume.disks()[missing].rebuilding());
    assert!(!volume.caught_up(volume.put_in()));
}

/// A disk fails before or while an fsync is written, power goes, and the
/// disk is back, the first of the two: the mount sees that it missed the
/// fsync.
#[test]
fn an_fsync_after_a_disk_failed_is_kept_when_the_disk_is_back() {
    let start = disks_of(&mkfs_disks(2, &["-d", "raid1", "-m", "raid1"]));
    let fs = mount_all(&start, true, false).unwrap();
    write_file(&fs, &mut Model::new(), "file", 1, 300_000);
    fs.sync().unwrap();
    drop(fs);
    let start = images_of(&start);
    for after in (0..10).step_by(2) {
        let disks = disks_of(&start);
        let fs = mount_all(&disks, true, false).unwrap();
        let file = fs.root().lookup("file").unwrap();
        put(&file, 4096, &noise(2, 4096));
        file.sync().unwrap();
        disks[0].fail_after(after);
        put(&file, 8192, &noise(3, 4096));
        file.sync().unwrap();
        put(&file, 12288, &noise(4, 4096));
        file.sync().unwrap();
        assert_eq!(fs.volume().missing(), 1, "{after}");
        let cut = disks_of(&images_of(&disks));
        let fs = mount_all(&cut, true, true).unwrap();
        assert_eq!(fs.behind(), 1, "{after}");
        let mut read = [0; 12288];
        fs.root().lookup("file").unwrap().read(4096, &mut SliceMut(&mut read)).unwrap();
        for (n, bytes) in read.chunks(4096).enumerate() {
            assert!(bytes == noise(2 + n as u64, 4096), "{after}: fsync {n}");
        }
    }
}
