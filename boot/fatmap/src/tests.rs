// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests: volumes made by `mkfs.fat` and `mcopy`, searched with
//! [`Fat`] and damaged on purpose.
//!
//! Every file a test locates is read back through the runs it was given and
//! compared with the bytes that were written, and its runs are compared
//! with the cluster chain that mtools' `mshowfat` prints for it. The
//! volumes come in the three kinds of FAT, with 512- and 4096-byte sectors
//! and with clusters of one to eight sectors, as [`SHAPES`] lists. A test
//! that needs the tools prints a note and passes when they are missing
//! (`ob doctor` requires dosfstools and mtools, so CI has them).
//!
//! The directory-entry rules that mtools cannot be made to break (a missing
//! part of a long name, a checksum that is wrong) are tested on hand-made
//! entries, with no disk.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::ops::ControlFlow;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::layout::{Dir, Layout};
use crate::name::{Found, Matcher, same_name};
use crate::{BootSectorFault, Damage, Fat, FatError, FatKind, IoError, Located, Sectors};

/// The sizes and kinds of volume every test that makes images runs over.
/// The image's size decides the cluster count and so the kind of FAT.
const SHAPES: [Shape; 7] = [
    Shape { kind: FatKind::Fat12, sector_size: 512, sectors_per_cluster: 2, mebibytes: 2 },
    Shape { kind: FatKind::Fat16, sector_size: 512, sectors_per_cluster: 4, mebibytes: 20 },
    Shape { kind: FatKind::Fat32, sector_size: 512, sectors_per_cluster: 1, mebibytes: 40 },
    Shape { kind: FatKind::Fat32, sector_size: 512, sectors_per_cluster: 8, mebibytes: 300 },
    Shape { kind: FatKind::Fat12, sector_size: 4096, sectors_per_cluster: 1, mebibytes: 8 },
    Shape { kind: FatKind::Fat16, sector_size: 4096, sectors_per_cluster: 1, mebibytes: 40 },
    Shape { kind: FatKind::Fat32, sector_size: 4096, sectors_per_cluster: 1, mebibytes: 280 },
];

/// The files the slot state keeps in env blocks.
const ENV_BLOCKS: [&str; 6] = [
    "boot/grub/state1",
    "boot/grub/state2",
    "boot/grub/trial",
    "boot/grub/rescue.env",
    "boot/grub/grubenv",
    "boot/grub/once",
];

/// What `mkfs.fat` is asked to make.
#[derive(Clone, Copy, Debug)]
struct Shape {
    /// The kind of FAT that comes out, which `mkfs.fat` is asked for and
    /// the cluster count must agree with.
    kind: FatKind,
    sector_size: u32,
    sectors_per_cluster: u32,
    /// The image's size.
    mebibytes: u64,
}

impl Shape {
    fn cluster_bytes(self) -> usize {
        (self.sector_size * self.sectors_per_cluster) as usize
    }
}

/// An image file read as a device whose sectors are `sector_size` bytes.
struct Image {
    file: File,
    sector_size: u32,
}

impl Sectors for Image {
    fn sector_size(&self) -> u32 {
        self.sector_size
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        self.file.read_exact_at(buf, lba * u64::from(self.sector_size)).map_err(|_| IoError)
    }
}

/// A device that is a few bytes in memory.
struct Memory {
    bytes: Vec<u8>,
    sector_size: u32,
}

impl Sectors for Memory {
    fn sector_size(&self) -> u32 {
        self.sector_size
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        let start = usize::try_from(lba * u64::from(self.sector_size)).map_err(|_| IoError)?;
        let from = self.bytes.get(start..start + buf.len()).ok_or(IoError)?;
        buf.copy_from_slice(from);
        Ok(())
    }
}

/// A directory for one test's files, removed when the test ends.
struct Scratch {
    dir: PathBuf,
    stages: AtomicU32,
}

impl Scratch {
    fn new(test: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("fatmap-{}-{test}", std::process::id()));
        // A run that died may have left the directory under this process number.
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch { dir, stages: AtomicU32::new(0) }
    }

    /// A new empty directory to lay out files in for `mcopy`.
    fn stage(&self) -> PathBuf {
        let stage = self.dir.join(format!("stage{}", self.stages.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&stage).unwrap();
        stage
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A temporary directory left behind fails no test.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The path of a dosfstools or mtools program. dosfstools put theirs in
/// the sbin directories, which a user's `PATH` may lack.
fn tool(name: &str) -> Command {
    let path = ["/usr/sbin", "/sbin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| PathBuf::from(name));
    let mut command = Command::new(path);
    // mtools otherwise compares an image's size with a disk's geometry.
    command.env("MTOOLS_SKIP_CHECK", "1");
    command
}

fn run(command: &mut Command) -> Output {
    let output = command.output().unwrap_or_else(|error| panic!("{command:?}: {error}"));
    assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
    output
}

/// Whether the programs that make and read images are installed. When not,
/// says so, and the test that asked ends without failing, except on
/// GitHub's runners, which install them: there a missing program fails
/// the test rather than letting it pass untested.
fn tools_present() -> bool {
    let missing: Vec<&str> = ["mkfs.fat", "mcopy", "mmd", "mdel", "mshowfat"]
        .into_iter()
        .filter(|name| tool(name).arg("--version").output().is_err())
        .collect();
    if missing.is_empty() {
        return true;
    }
    let missing = missing.join(", ");
    assert!(
        std::env::var_os("GITHUB_ACTIONS").is_none(),
        "{missing} not installed (dosfstools and mtools), which CI installs"
    );
    println!("skipped: {missing} not installed (dosfstools and mtools)");
    false
}

/// `length` bytes that depend on `name` alone, so a failure repeats.
fn contents(name: &str, length: usize) -> Vec<u8> {
    let mut state = name.bytes().fold(0xCBF2_9CE4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    });
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

/// A GRUB environment block as the slot state keeps them: 1024 bytes,
/// padded with `#`.
fn env_block(name: &str) -> Vec<u8> {
    let mut block =
        format!("# GRUB Environment Block\nname={name}\nsaved_entry=dukovo\n").into_bytes();
    block.resize(1024, b'#');
    block
}

fn env_files() -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> =
        ENV_BLOCKS.iter().map(|path| ((*path).to_string(), env_block(path))).collect();
    // Neighbors that are not env blocks: a name that starts like one, a
    // file of another size, a file in another folder.
    files.push(("boot/grub/state10".to_string(), env_block("state10")));
    files.push(("boot/grub/grub.cfg".to_string(), contents("grub.cfg", 5000)));
    files.push(("EFI/BOOT/BOOTX64.EFI".to_string(), contents("bootx64", 3000)));
    files
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// An image made by `mkfs.fat` and filled by `mcopy`.
struct Volume {
    image: PathBuf,
    shape: Shape,
}

impl Volume {
    fn format(scratch: &Scratch, shape: Shape) -> Volume {
        let image = scratch.dir.join(format!(
            "{:?}-{}-{}.img",
            shape.kind, shape.sector_size, shape.sectors_per_cluster
        ));
        File::create(&image).unwrap().set_len(shape.mebibytes << 20).unwrap();
        let bits = match shape.kind {
            FatKind::Fat12 => "12",
            FatKind::Fat16 => "16",
            FatKind::Fat32 => "32",
        };
        run(tool("mkfs.fat")
            .args(["-F", bits, "-n", "DUKOVO"])
            .args(["-S", &shape.sector_size.to_string()])
            .args(["-s", &shape.sectors_per_cluster.to_string()])
            .arg(&image));
        Volume { image, shape }
    }

    fn describe(&self) -> String {
        format!(
            "{:?} with {}-byte sectors and {} sectors to a cluster",
            self.shape.kind, self.shape.sector_size, self.shape.sectors_per_cluster
        )
    }

    /// Copies `files` into the volume in order, making their folders.
    /// Files in one folder one after another go in one `mcopy`, which
    /// makes the entries in the order it is given.
    fn put<P: AsRef<str>, B: AsRef<[u8]>>(&self, scratch: &Scratch, files: &[(P, B)]) {
        let mut files = files.iter().peekable();
        while let Some((first, _)) = files.peek() {
            let folder = folder_of(first.as_ref()).to_string();
            let stage = scratch.stage();
            let mut copy = tool("mcopy");
            copy.args(["-n", "-i"]).arg(&self.image);
            while let Some((path, bytes)) =
                files.next_if(|(path, _)| folder_of(path.as_ref()) == folder)
            {
                let staged = stage.join(name_of(path.as_ref()));
                fs::write(&staged, bytes).unwrap();
                copy.arg(staged);
            }
            self.make_folders(&folder);
            run(copy.arg(format!("::{folder}/")));
        }
    }

    fn make_folders(&self, folder: &str) {
        let mut so_far = String::new();
        for name in folder.split('/').filter(|name| !name.is_empty()) {
            so_far.push('/');
            so_far.push_str(name);
            // It fails when the folder is there already, without asking at a
            // terminal what to do, and a copy into a folder that is not
            // there fails and says so.
            let mut make = tool("mmd");
            make.args(["-D", "s", "-i"]).arg(&self.image).arg(format!("::{so_far}"));
            let _ = make.output();
        }
    }

    fn delete(&self, paths: &[&str]) {
        let mut delete = tool("mdel");
        delete.arg("-i").arg(&self.image);
        for path in paths {
            delete.arg(format!("::{path}"));
        }
        run(&mut delete);
    }

    /// mtools allocates a FAT32 file's clusters from the free-cluster hint
    /// in the FSInfo sector, which is the last cluster it allocated. Taking
    /// the hint away (0xFFFFFFFF means unknown) makes it look from the
    /// start, as it does on FAT12 and FAT16, so that deleted files' places
    /// are used again.
    fn forget_free_hint(&self) {
        if self.shape.kind != FatKind::Fat32 {
            return;
        }
        let info = u16::from_le_bytes(self.read_at(48, 2).try_into().unwrap());
        let at = u64::from(info) * u64::from(self.shape.sector_size) + 492;
        self.write_at(at, &u32::MAX.to_le_bytes());
    }

    fn read_at(&self, offset: u64, length: usize) -> Vec<u8> {
        let mut bytes = vec![0; length];
        File::open(&self.image).unwrap().read_exact_at(&mut bytes, offset).unwrap();
        bytes
    }

    fn write_at(&self, offset: u64, bytes: &[u8]) {
        let file = OpenOptions::new().write(true).open(&self.image).unwrap();
        file.write_all_at(bytes, offset).unwrap();
    }

    fn boot_sector(&self) -> [u8; 512] {
        self.read_at(0, 512).try_into().unwrap()
    }

    fn layout(&self) -> Layout {
        Layout::parse(&self.boot_sector()).unwrap()
    }

    fn open(&self, device_sector_size: u32) -> Fat<Image> {
        let file = File::open(&self.image).unwrap();
        Fat::open(Image { file, sector_size: device_sector_size }).unwrap()
    }

    fn locate(&self, fat: &mut Fat<Image>, path: &str) -> Located {
        fat.locate(path)
            .unwrap_or_else(|error| panic!("{}: {path}: {error}", self.describe()))
            .unwrap_or_else(|| panic!("{}: {path} was not found", self.describe()))
    }

    /// Finds each of `files` through a device of `device_sector_size`-byte
    /// sectors and checks it.
    fn check_all<P: AsRef<str>, B: AsRef<[u8]>>(&self, device_sector_size: u32, files: &[(P, B)]) {
        let mut fat = self.open(device_sector_size);
        assert_eq!(fat.kind(), self.shape.kind, "{}", self.describe());
        assert_eq!(fat.bytes_per_sector(), self.shape.sector_size, "{}", self.describe());
        for (path, bytes) in files {
            let located = self.locate(&mut fat, path.as_ref());
            self.check(path.as_ref(), &located, bytes.as_ref());
        }
    }

    /// Checks that `located` is the file `stored` that was written with
    /// `expected`: its size, the bytes in its runs, and the shape of its
    /// runs against the chain of clusters `mshowfat` prints.
    fn check(&self, stored: &str, located: &Located, expected: &[u8]) {
        let what = format!("{}: {stored}", self.describe());
        assert_eq!(located.size as usize, expected.len(), "{what}: size");
        let sector_size = u64::from(self.shape.sector_size);
        let sectors = (expected.len() as u64).div_ceil(sector_size);
        assert_eq!(
            located.runs.iter().map(|run| u64::from(run.sectors)).sum::<u64>(),
            sectors,
            "{what}: sectors in {:?}",
            located.runs
        );

        let mut data = Vec::new();
        for run in &located.runs {
            data.extend(
                self.read_at(
                    run.lba * sector_size,
                    (u64::from(run.sectors) * sector_size) as usize,
                ),
            );
        }
        data.truncate(expected.len());
        let differs = data.iter().zip(expected).position(|(found, wanted)| found != wanted);
        assert_eq!(
            differs, None,
            "{what}: the first byte of the runs {:?} that is not the file's",
            located.runs
        );

        let stretches = self.stretches(stored);
        assert_eq!(
            located.runs.len(),
            stretches.len(),
            "{what}: {:?} against {stretches:?}",
            located.runs
        );
        let per_cluster = u64::from(self.shape.sectors_per_cluster);
        let mut left = sectors;
        for (run, &(first, last)) in located.runs.iter().zip(&stretches) {
            let in_stretch = (u64::from(last - first) + 1) * per_cluster;
            assert_eq!(u64::from(run.sectors), in_stretch.min(left), "{what}: {:?}", located.runs);
            left -= u64::from(run.sectors);
            // Where each run is, relative to the first.
            let apart = i64::from(first) - i64::from(stretches[0].0);
            assert_eq!(
                run.lba as i64 - located.runs[0].lba as i64,
                apart * per_cluster as i64,
                "{what}: {:?}",
                located.runs
            );
        }
    }

    /// The file's clusters as `mshowfat` lists them: the first and last of
    /// each stretch of consecutive clusters.
    fn stretches(&self, path: &str) -> Vec<(u32, u32)> {
        let output = run(tool("mshowfat").arg("-i").arg(&self.image).arg(format!("::{path}")));
        String::from_utf8(output.stdout)
            .unwrap()
            .split('<')
            .skip(1)
            .map(|stretch| {
                let stretch = stretch.split('>').next().unwrap();
                match stretch.split_once('-') {
                    Some((first, last)) => (first.parse().unwrap(), last.parse().unwrap()),
                    None => (stretch.parse().unwrap(), stretch.parse().unwrap()),
                }
            })
            .collect()
    }

    /// Every cluster of the file or folder `path`, in order.
    fn chain(&self, path: &str) -> Vec<u32> {
        self.stretches(path).into_iter().flat_map(|(first, last)| first..=last).collect()
    }

    /// Sets the FAT entry of `cluster` in the FAT that is read, and gives
    /// back the entry it had.
    fn set_entry(&self, cluster: u32, value: u32) -> u32 {
        let layout = self.layout();
        let at = layout.fat_sector * u64::from(layout.bytes_per_sector)
            + layout.kind.entry_offset(cluster);
        match layout.kind {
            FatKind::Fat12 => {
                let old = u16::from_le_bytes(self.read_at(at, 2).try_into().unwrap());
                let (kept, new, old_value) = if cluster.is_multiple_of(2) {
                    (old & 0xF000, value as u16 & 0x0FFF, old & 0x0FFF)
                } else {
                    (old & 0x000F, (value as u16) << 4, old >> 4)
                };
                self.write_at(at, &(kept | new).to_le_bytes());
                u32::from(old_value)
            }
            FatKind::Fat16 => {
                let old = u16::from_le_bytes(self.read_at(at, 2).try_into().unwrap());
                self.write_at(at, &(value as u16).to_le_bytes());
                u32::from(old)
            }
            FatKind::Fat32 => {
                let old = u32::from_le_bytes(self.read_at(at, 4).try_into().unwrap());
                self.write_at(at, &((old & 0xF000_0000) | value).to_le_bytes());
                old & 0x0FFF_FFFF
            }
        }
    }

    /// Where the first cluster or the fixed run of sectors of the root
    /// directory is in the image, and how many bytes it has.
    fn root_directory(&self) -> (u64, usize) {
        let layout = self.layout();
        let sector_size = u64::from(layout.bytes_per_sector);
        match layout.root {
            Dir::Fixed { sector, sectors } => {
                (sector * sector_size, (sectors * sector_size) as usize)
            }
            Dir::Chain(cluster) => {
                let sector = layout.data_sector
                    + u64::from(cluster - 2) * u64::from(layout.sectors_per_cluster);
                (sector * sector_size, self.shape.cluster_bytes())
            }
        }
    }

    /// The offset and bytes of each 32-byte entry of the root directory.
    fn root_entries(&self) -> Vec<(u64, [u8; 32])> {
        let (start, length) = self.root_directory();
        let bytes = self.read_at(start, length);
        let (entries, _) = bytes.as_chunks::<32>();
        entries.iter().zip((start..).step_by(32)).map(|(raw, at)| (at, *raw)).collect()
    }

    /// Changes the root directory's entry that has the 11-byte short
    /// `name`, with `edit`, and gives back the entry as it was.
    fn edit_entry(&self, name: &[u8; 11], edit: impl FnOnce(&mut [u8; 32])) -> (u64, [u8; 32]) {
        let (at, raw) = self
            .root_entries()
            .into_iter()
            .find(|(_, raw)| raw[..11] == name[..] && raw[11] & 0x3F != 0x0F)
            .unwrap_or_else(|| panic!("{}: no entry named {name:?}", self.describe()));
        let mut edited = raw;
        edit(&mut edited);
        self.write_at(at, &edited);
        (at, raw)
    }
}

#[test]
fn locates_each_env_block() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("env-blocks");
    let files = env_files();
    for shape in SHAPES {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        volume.check_all(shape.sector_size, &files);
    }
}

#[test]
fn a_4096_byte_device_under_a_512_byte_fat() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("big-device");
    let files = env_files();
    for shape in SHAPES.into_iter().filter(|shape| shape.sector_size == 512) {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        volume.check_all(4096, &files);
    }
}

#[test]
fn a_512_byte_device_under_a_4096_byte_fat() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("small-device");
    let files = env_files();
    for shape in SHAPES.into_iter().filter(|shape| shape.sector_size == 4096) {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        volume.check_all(512, &files);
    }
}

#[test]
fn file_sizes_at_the_edges() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("sizes");
    for shape in SHAPES {
        let sector = shape.sector_size as usize;
        let cluster = shape.cluster_bytes();
        let sizes: BTreeSet<usize> = [
            0,
            1,
            sector - 1,
            sector,
            sector + 1,
            cluster - 1,
            cluster,
            cluster + 1,
            2 * cluster,
            3 * cluster - sector + 1,
        ]
        .into_iter()
        .collect();
        let files: Vec<(String, Vec<u8>)> = sizes
            .iter()
            .map(|&size| (format!("sizes/f{size}.bin"), contents(&format!("f{size}"), size)))
            .collect();
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        volume.check_all(shape.sector_size, &files);
        let empty = volume.locate(&mut volume.open(shape.sector_size), "sizes/f0.bin");
        assert_eq!(empty, Located { size: 0, runs: Vec::new() }, "{}", volume.describe());
    }
}

#[test]
fn long_names_any_case() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("long-names");
    let long = format!("{}.env", "x".repeat(200));
    let mut files = vec![
        ("boot/grub/state1".to_string(), env_block("state1")),
        ("boot/grub/Dukovo Start Settings.env".to_string(), env_block("settings")),
        ("Mixed Case Folder/Another LONG file name.TXT".to_string(), contents("another", 700)),
        (format!("boot/{long}"), contents("long", 300)),
        ("boot/grub/Readme.txt".to_string(), contents("readme", 90)),
    ];
    // Sixty names of four directory entries each: some long names start in
    // one cluster of the folder and end in the next.
    for number in 0..60 {
        let name = format!("many/A long file name number {number:02}.bin");
        files.push((name.clone(), contents(&name, 5)));
    }
    for shape in SHAPES {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        let mut fat = volume.open(shape.sector_size);
        for (path, bytes) in &files {
            let located = volume.locate(&mut fat, path);
            volume.check(path, &located, bytes);
            let alternating: String = path
                .chars()
                .enumerate()
                .map(|(index, letter)| {
                    if index % 2 == 0 {
                        letter.to_ascii_uppercase()
                    } else {
                        letter.to_ascii_lowercase()
                    }
                })
                .collect();
            for spelling in [path.to_ascii_lowercase(), path.to_ascii_uppercase(), alternating] {
                assert_eq!(volume.locate(&mut fat, &spelling), located, "{spelling}");
            }
        }
        for missing in [
            "boot/grub/state",
            "boot/grub/state11",
            "boot/grub/Dukovo Start Settings.en",
            "boot/grub/Dukovo Start Settings.envv",
            "boot/grub/Dukovo Start Setting.env",
            "many/A long file name number 60.bin",
            "Mixed Case Folder/Another LONG file name.TX",
        ] {
            assert_eq!(fat.locate(missing), Ok(None), "{}: {missing}", volume.describe());
        }
    }
}

#[test]
fn fragmented_file() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("fragmented");
    for shape in SHAPES {
        let cluster = shape.cluster_bytes();
        let volume = Volume::format(&scratch, shape);
        let fillers: Vec<(String, Vec<u8>)> = (1..=12)
            .map(|number| {
                (
                    format!("boot/grub/S{number:02}.BIN"),
                    contents(&format!("filler{number}"), cluster),
                )
            })
            .collect();
        volume.put(&scratch, &fillers);
        // Holes of two, one and three clusters, with fillers left between
        // them, so that the file gets runs of different lengths.
        volume.delete(&[
            "boot/grub/S01.BIN",
            "boot/grub/S02.BIN",
            "boot/grub/S04.BIN",
            "boot/grub/S06.BIN",
            "boot/grub/S07.BIN",
            "boot/grub/S08.BIN",
        ]);
        volume.forget_free_hint();
        let file = ("boot/grub/frag.env", contents("frag", 6 * cluster - 3));
        volume.put(&scratch, std::slice::from_ref(&file));

        let stretches = volume.stretches(file.0);
        assert!(stretches.len() >= 2, "{}: mtools did not fragment the file", volume.describe());
        let mut fat = volume.open(shape.sector_size);
        let located = volume.locate(&mut fat, file.0);
        assert!(located.runs.len() >= 2, "{}: {:?}", volume.describe(), located.runs);
        // Runs that touched would have been made one.
        for pair in located.runs.windows(2) {
            assert_ne!(pair[0].lba + u64::from(pair[0].sectors), pair[1].lba);
        }
        volume.check(file.0, &located, &file.1);
        // The fillers that stayed are where they were.
        volume.check_all(shape.sector_size, &fillers[2..3]);
    }
}

#[test]
fn chain_loop_is_damaged() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("chain-loop");
    for shape in SHAPES {
        let cluster = shape.cluster_bytes();
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &[("chain.bin", contents("chain", 4 * cluster - 7))]);
        let chain = volume.chain("chain.bin");
        assert_eq!(chain.len(), 4, "{}", volume.describe());
        // Back to the second cluster and to the first, and a cluster that
        // is its own next: the file's four clusters are all there, and the
        // chain still does not end.
        for (from, to) in [(chain[3], chain[1]), (chain[3], chain[0]), (chain[0], chain[0])] {
            let was = volume.set_entry(from, to);
            let result = volume.open(shape.sector_size).locate("chain.bin");
            volume.set_entry(from, was);
            assert_eq!(
                result,
                Err(FatError::Damaged(Damage::ChainLoops)),
                "{}: cluster {from} to {to}",
                volume.describe()
            );
        }
        assert!(volume.open(shape.sector_size).locate("chain.bin").unwrap().is_some());
    }
}

#[test]
fn a_directory_chain_that_loops_is_damaged() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("directory-loop");
    for shape in SHAPES {
        // Entries for more than three clusters of folder, in the order made.
        let per_cluster = shape.cluster_bytes() / 32;
        let entries = 3 * per_cluster + 8;
        let named = |number: usize| format!("crowd/F{number:04}.BIN");
        let files: Vec<(String, Vec<u8>)> =
            (0..entries).map(|number| (named(number), Vec::new())).collect();
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        let chain = volume.chain("crowd");
        assert!(chain.len() >= 4, "{}: {chain:?}", volume.describe());
        // The second cluster leads back to the first. Both are full, so no
        // end of the directory stops a search that goes round.
        let was = volume.set_entry(chain[1], chain[0]);
        let mut fat = volume.open(shape.sector_size);
        let describe = volume.describe();
        // A name in the first cluster, and one in the second, are found
        // before the walk comes round again.
        assert!(fat.locate(&named(0)).unwrap().is_some(), "{describe}");
        assert!(fat.locate(&named(per_cluster)).unwrap().is_some(), "{describe}");
        // Any other name takes the walk round the loop: one that is not
        // there, and one that is in a cluster the loop cuts off.
        let looping = Err(FatError::Damaged(Damage::ChainLoops));
        let nowhere = fat.locate("crowd/NOTHERE.BIN");
        let cut_off = fat.locate(&named(entries - 1));
        volume.set_entry(chain[1], was);
        assert_eq!(nowhere, looping, "{describe}");
        assert_eq!(cut_off, looping, "{describe}");
        let mut fat = volume.open(shape.sector_size);
        assert_eq!(fat.locate("crowd/NOTHERE.BIN"), Ok(None), "{describe}");
        assert!(fat.locate(&named(entries - 1)).unwrap().is_some(), "{describe}");
    }
}

#[test]
fn a_chain_that_breaks_is_damaged() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("chain-breaks");
    for shape in SHAPES {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &[("chain.bin", contents("chain", 3 * shape.cluster_bytes() - 1))]);
        let chain = volume.chain("chain.bin");
        assert_eq!(chain.len(), 3, "{}", volume.describe());
        let (end, bad) = match shape.kind {
            FatKind::Fat12 => (0xFFF, 0xFF7),
            FatKind::Fat16 => (0xFFFF, 0xFFF7),
            FatKind::Fat32 => (0x0FFF_FFFF, 0x0FFF_FFF7),
        };
        let past_the_end = volume.layout().clusters + 2;
        let cases = [
            (chain[1], end, Damage::ChainEndsEarly { needed: 3, found: 2 }),
            (chain[0], end, Damage::ChainEndsEarly { needed: 3, found: 1 }),
            (chain[2], bad, Damage::BadCluster(chain[2])),
            (chain[1], 0, Damage::FreeCluster(chain[1])),
            (chain[0], past_the_end, Damage::LeavesFat(past_the_end)),
            (chain[0], 1, Damage::LeavesFat(1)),
        ];
        for (at, value, damage) in cases {
            let was = volume.set_entry(at, value);
            let result = volume.open(shape.sector_size).locate("chain.bin");
            volume.set_entry(at, was);
            assert_eq!(
                result,
                Err(FatError::Damaged(damage)),
                "{}: cluster {at}",
                volume.describe()
            );
        }

        // A file's first cluster is in its directory entry: none for a file
        // that has bytes, and one outside the volume.
        let name = b"CHAIN   BIN";
        for (first, damage) in [
            (0, Damage::ChainEndsEarly { needed: 3, found: 0 }),
            (past_the_end, Damage::LeavesFat(past_the_end)),
        ] {
            let (at, raw) = volume.edit_entry(name, |raw| {
                raw[20..22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
                raw[26..28].copy_from_slice(&(first as u16).to_le_bytes());
            });
            let result = volume.open(shape.sector_size).locate("chain.bin");
            volume.write_at(at, &raw);
            assert_eq!(
                result,
                Err(FatError::Damaged(damage)),
                "{}: first {first}",
                volume.describe()
            );
        }
        assert!(volume.open(shape.sector_size).locate("chain.bin").unwrap().is_some());
    }
}

#[test]
fn the_active_fat_is_the_one_that_is_read_when_mirroring_is_off() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("active-fat");
    let shape = SHAPES[2];
    let volume = Volume::format(&scratch, shape);
    volume.put(&scratch, &[("chain.bin", contents("chain", 4 * shape.cluster_bytes()))]);
    let chain = volume.chain("chain.bin");
    volume.set_entry(chain[1], chain[1]);
    assert_eq!(
        volume.open(shape.sector_size).locate("chain.bin"),
        Err(FatError::Damaged(Damage::ChainLoops))
    );
    // Bit 7 of the flags: the FATs are not copies, and FAT 1 is current.
    volume.write_at(40, &0x0081_u16.to_le_bytes());
    let located = volume.locate(&mut volume.open(shape.sector_size), "chain.bin");
    volume.check("chain.bin", &located, &contents("chain", 4 * shape.cluster_bytes()));
}

#[test]
fn deleted_files_and_the_label_are_not_found() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("deleted");
    for shape in SHAPES {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &[("Long File Name.txt", contents("long", 40))]);
        volume.put(&scratch, &[("state1", env_block("state1"))]);
        volume.put(&scratch, &[("keep.txt", contents("keep", 40))]);
        volume.delete(&["Long File Name.txt", "state1"]);
        let mut fat = volume.open(shape.sector_size);
        for gone in ["Long File Name.txt", "long file name.txt", "state1", "STATE1"] {
            assert_eq!(fat.locate(gone), Ok(None), "{}: {gone}", volume.describe());
        }
        // The label is an entry of the root directory that names no file.
        for label in ["DUKOVO", "dukovo"] {
            assert_eq!(fat.locate(label), Ok(None), "{}: {label}", volume.describe());
        }
        let located = volume.locate(&mut fat, "keep.txt");
        volume.check("keep.txt", &located, &contents("keep", 40));
    }
}

#[test]
fn the_end_of_a_directory_ends_the_search() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("directory-end");
    let shape = SHAPES[1];
    let volume = Volume::format(&scratch, shape);
    volume.put(&scratch, &[("first.txt", contents("first", 10))]);
    volume.put(&scratch, &[("second.txt", contents("second", 10))]);
    assert!(volume.open(shape.sector_size).locate("second.txt").unwrap().is_some());
    // A first byte of 0 says that no entry follows, whatever bytes do.
    volume.edit_entry(b"FIRST   TXT", |raw| raw[0] = 0);
    assert_eq!(volume.open(shape.sector_size).locate("second.txt"), Ok(None));
}

#[test]
fn paths_that_name_nothing() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("paths");
    let files = [("boot/grub/state1", env_block("state1"))];
    for shape in SHAPES {
        let volume = Volume::format(&scratch, shape);
        volume.put(&scratch, &files);
        let mut fat = volume.open(shape.sector_size);
        for nothing in [
            "",
            "/",
            "boot",
            "boot/grub",
            "boot/grub/",
            "/boot/",
            "boot/grub/state1/more",
            "boot/nothing",
            "nothing/grub/state1",
            "boot/./grub/state1",
            "boot/../boot/grub/state1",
            ".",
            "..",
        ] {
            assert_eq!(fat.locate(nothing), Ok(None), "{}: {nothing:?}", volume.describe());
        }
        let located = volume.locate(&mut fat, "boot/grub/state1");
        for spelling in ["/boot/grub/state1", "boot//grub/state1", "BOOT/Grub/STATE1"] {
            assert_eq!(volume.locate(&mut fat, spelling), located, "{spelling}");
        }
    }
}

/// Bytes to put at an offset of a boot sector.
type Patch<'a> = (usize, &'a [u8]);

/// What a case of `bad_boot_sector_refused` says: what is wrong, the
/// patches that make it so, and the fault expected.
type Refusal<'a> = (&'a str, &'a [Patch<'a>], BootSectorFault);

/// The boot sector with the bytes of each `(offset, bytes)` replaced.
fn patched(boot: &[u8; 512], patches: &[Patch<'_>]) -> [u8; 512] {
    let mut boot = *boot;
    for &(at, bytes) in patches {
        boot[at..at + bytes.len()].copy_from_slice(bytes);
    }
    boot
}

/// What opening a volume whose first sector is `boot` gives.
fn open_boot_sector(boot: &[u8; 512]) -> Result<Fat<Memory>, FatError> {
    Fat::open(Memory { bytes: boot.to_vec(), sector_size: 512 })
}

fn refusal(boot: &[u8; 512]) -> Option<FatError> {
    open_boot_sector(boot).err()
}

#[test]
fn bad_boot_sector_refused() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("boot-sector");
    let sixteen = Volume::format(&scratch, SHAPES[1]);
    let thirty_two = Volume::format(&scratch, SHAPES[2]);
    let (sixteen_boot, thirty_two_boot) = (sixteen.boot_sector(), thirty_two.boot_sector());
    assert!(open_boot_sector(&sixteen_boot).is_ok());
    assert!(open_boot_sector(&thirty_two_boot).is_ok());
    let clusters = sixteen.layout().clusters;
    let data_sector = thirty_two.layout().data_sector;
    let thirty_two_clusters = thirty_two.layout().clusters;

    use BootSectorFault as Fault;
    let fat_size = [sixteen_boot[22], sixteen_boot[23], 0, 0];
    let layout = Fault::Layout { clusters };
    let sixteen_cases: [Refusal<'_>; 21] = [
        ("no jump", &[(0, &[0x00])], Fault::JumpBytes),
        ("a short jump without the 0x90", &[(2, &[0x00])], Fault::JumpBytes),
        ("no signature, first byte", &[(510, &[0x00])], Fault::Signature),
        ("no signature, second byte", &[(511, &[0x00])], Fault::Signature),
        ("0 bytes per sector", &[(11, &[0, 0])], Fault::BytesPerSector(0)),
        ("256 bytes per sector", &[(11, &[0x00, 0x01])], Fault::BytesPerSector(256)),
        ("513 bytes per sector", &[(11, &[0x01, 0x02])], Fault::BytesPerSector(513)),
        ("1000 bytes per sector", &[(11, &[0xE8, 0x03])], Fault::BytesPerSector(1000)),
        ("8192 bytes per sector", &[(11, &[0x00, 0x20])], Fault::BytesPerSector(8192)),
        ("0 sectors per cluster", &[(13, &[0])], Fault::SectorsPerCluster(0)),
        ("3 sectors per cluster", &[(13, &[3])], Fault::SectorsPerCluster(3)),
        ("129 sectors per cluster", &[(13, &[129])], Fault::SectorsPerCluster(129)),
        ("255 sectors per cluster", &[(13, &[255])], Fault::SectorsPerCluster(255)),
        ("no reserved sectors", &[(14, &[0, 0])], Fault::NoReservedSectors),
        ("no FATs", &[(16, &[0])], Fault::NoFats),
        ("no size", &[(19, &[0, 0]), (32, &[0, 0, 0, 0])], Fault::NoTotalSectors),
        ("no FAT size", &[(22, &[0, 0]), (36, &[0, 0, 0, 0])], Fault::NoFatSize),
        ("the FAT fills the volume", &[(19, &[100, 0])], Fault::TooFewSectors),
        ("a FAT of one sector", &[(22, &[1, 0])], Fault::FatTooSmall),
        // The FAT's size is in the field that is FAT32's.
        ("a FAT16's FAT size where a FAT32's is", &[(22, &[0, 0]), (36, &fat_size)], layout),
        // The 32 sectors of root directory gone are eight clusters of four.
        ("no root directory entries", &[(17, &[0, 0])], Fault::Layout { clusters: clusters + 8 }),
    ];
    for (what, patches, fault) in sixteen_cases {
        assert_eq!(
            refusal(&patched(&sixteen_boot, patches)),
            Some(FatError::BootSector(fault)),
            "{what}"
        );
    }

    let too_many = u64::from(u32::MAX) - data_sector;
    let past_the_last = thirty_two_clusters + 2;
    let thirty_two_cases: [Refusal<'_>; 9] = [
        ("version 0.1", &[(42, &[1, 0])], Fault::Version(1)),
        ("version 1.0", &[(42, &[0, 1])], Fault::Version(0x0100)),
        ("root directory at cluster 0", &[(44, &[0, 0, 0, 0])], Fault::RootCluster(0)),
        ("root directory at cluster 1", &[(44, &[1, 0, 0, 0])], Fault::RootCluster(1)),
        (
            "root directory past the last cluster",
            &[(44, &past_the_last.to_le_bytes())],
            Fault::RootCluster(past_the_last),
        ),
        ("FAT 2 of two in use", &[(40, &[0x82, 0])], Fault::ActiveFat(2)),
        ("FAT 15 in use", &[(40, &[0x8F, 0])], Fault::ActiveFat(15)),
        // The 32 sectors of root directory take 32 of the clusters of one sector.
        (
            "root directory entries",
            &[(17, &[0, 2])],
            Fault::Layout { clusters: thirty_two_clusters - 32 },
        ),
        ("more clusters than 28 bits number", &[(32, &[0xFF; 4])], Fault::Clusters(too_many)),
    ];
    for (what, patches, fault) in thirty_two_cases {
        assert_eq!(
            refusal(&patched(&thirty_two_boot, patches)),
            Some(FatError::BootSector(fault)),
            "{what}"
        );
    }

    // A jump that is 0xE9 with any bytes after it is a jump too.
    let near_jump = patched(&sixteen_boot, &[(0, &[0xE9]), (2, &[0x00])]);
    assert_eq!(open_boot_sector(&near_jump).unwrap().kind(), FatKind::Fat16);
}

#[test]
fn the_cluster_count_decides_the_fat_type() {
    if !tools_present() {
        return;
    }
    let scratch = Scratch::new("fat-type");
    let sixteen = Volume::format(&scratch, SHAPES[1]);
    let thirty_two = Volume::format(&scratch, SHAPES[2]);
    let with_clusters = |volume: &Volume, count: u32| {
        // The sectors of a last cluster that is not whole are not counted.
        let per_cluster = volume.layout().sectors_per_cluster;
        let total = volume.layout().data_sector
            + u64::from(count * per_cluster)
            + u64::from(per_cluster - 1);
        patched(
            &volume.boot_sector(),
            &[(19, &[0, 0]), (32, &u32::try_from(total).unwrap().to_le_bytes())],
        )
    };
    let kind_of = |boot: &[u8; 512]| open_boot_sector(boot).map(|fat| fat.kind());
    assert_eq!(kind_of(&with_clusters(&sixteen, 4084)), Ok(FatKind::Fat12));
    assert_eq!(kind_of(&with_clusters(&sixteen, 4085)), Ok(FatKind::Fat16));
    assert_eq!(kind_of(&with_clusters(&thirty_two, 65525)), Ok(FatKind::Fat32));
    // 65524 clusters make a FAT16, which has no FAT32's fields.
    assert_eq!(
        kind_of(&with_clusters(&thirty_two, 65524)),
        Err(FatError::BootSector(BootSectorFault::Layout { clusters: 65524 }))
    );
    // The type text in the boot sector, which formatters have got wrong,
    // is not read.
    let wrong_text = patched(&sixteen.boot_sector(), &[(54, b"FAT32   ")]);
    assert_eq!(kind_of(&wrong_text), Ok(FatKind::Fat16));
    let wrong_text = patched(&thirty_two.boot_sector(), &[(82, b"FAT12   ")]);
    assert_eq!(kind_of(&wrong_text), Ok(FatKind::Fat32));
}

#[test]
fn a_disk_that_cannot_be_read_is_an_io_error() {
    let empty = Memory { bytes: Vec::new(), sector_size: 512 };
    assert_eq!(Fat::open(empty).err(), Some(FatError::Io(IoError)));
}

#[test]
fn a_device_sector_that_cannot_hold_a_fat_is_refused() {
    for sector_size in [0, 1, 256, 511, 513, 1000, 1536] {
        let device = Memory { bytes: vec![0; 4096], sector_size };
        assert_eq!(Fat::open(device).err(), Some(FatError::SectorSize(sector_size)));
    }
}

#[test]
fn errors_say_what_is_wrong() {
    let cases = [
        (FatError::Io(IoError), "the disk could not be read"),
        (
            FatError::SectorSize(256),
            "the disk's sectors are 256 bytes, and a FAT file system needs a power of two of \
             512 or more",
        ),
        (
            FatError::BootSector(BootSectorFault::Signature),
            "the partition's boot sector is not a valid FAT boot sector: its bytes 510 and 511 \
             are not 0x55 0xAA",
        ),
        (
            FatError::BootSector(BootSectorFault::BytesPerSector(1000)),
            "the partition's boot sector is not a valid FAT boot sector: it gives 1000 bytes \
             per sector, and only 512, 1024, 2048 and 4096 are allowed",
        ),
        (
            FatError::BootSector(BootSectorFault::Version(0x0102)),
            "the partition's boot sector is not a valid FAT boot sector: it has version 1.2, \
             and only 0.0 exists",
        ),
        (
            FatError::Damaged(Damage::ChainLoops),
            "the partition's FAT file system is damaged: a chain of clusters loops back on \
             itself; run a file system check on the partition",
        ),
        (
            FatError::Damaged(Damage::ChainEndsEarly { needed: 3, found: 2 }),
            "the partition's FAT file system is damaged: a file's size needs 3 clusters and its \
             chain of clusters has 2; run a file system check on the partition",
        ),
        (
            FatError::Damaged(Damage::BadCluster(7)),
            "the partition's FAT file system is damaged: a chain of clusters runs into cluster \
             7, which is marked bad; run a file system check on the partition",
        ),
        (
            FatError::Damaged(Damage::FreeCluster(9)),
            "the partition's FAT file system is damaged: a chain of clusters runs into cluster \
             9, which is marked free; run a file system check on the partition",
        ),
        (
            FatError::Damaged(Damage::LeavesFat(70000)),
            "the partition's FAT file system is damaged: a chain of clusters goes to cluster \
             70000, which the volume does not have; run a file system check on the partition",
        ),
    ];
    for (error, words) in cases {
        assert_eq!(error.to_string(), words);
    }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn names_differ_in_case_for_ascii_letters_only() {
    assert!(same_name(&utf16("README.txt"), "readme.TXT"));
    assert!(same_name(&utf16("a b-c_d.e"), "A B-C_D.E"));
    assert!(same_name(&utf16("résumé"), "résumé"));
    assert!(!same_name(&utf16("résumé"), "RÉSUMÉ"));
    assert!(same_name(&utf16("😀 smile.txt"), "😀 SMILE.TXT"));
    assert!(!same_name(&utf16("abc"), "ab"));
    assert!(!same_name(&utf16("ab"), "abc"));
    assert!(same_name(&[], ""));
    assert!(!same_name(&[], "a"));
    // [ and { are the characters just beside Z and z, which a careless
    // fold would join.
    assert!(!same_name(&utf16("["), "{"));
    assert!(!same_name(&utf16("@"), "`"));
}

/// A directory entry for a file or folder, as the specification lays it
/// out.
fn short_entry(name: &[u8; 11], attributes: u8, first_cluster: u32, size: u32) -> [u8; 32] {
    let mut raw = [0u8; 32];
    raw[..11].copy_from_slice(name);
    raw[11] = attributes;
    raw[20..22].copy_from_slice(&((first_cluster >> 16) as u16).to_le_bytes());
    raw[26..28].copy_from_slice(&(first_cluster as u16).to_le_bytes());
    raw[28..32].copy_from_slice(&size.to_le_bytes());
    raw
}

/// The specification's checksum of a short name.
fn checksum(name: &[u8; 11]) -> u8 {
    let mut sum = 0u8;
    for &byte in name {
        let carried: u8 = if sum & 1 != 0 { 0x80 } else { 0 };
        sum = carried.wrapping_add(sum >> 1).wrapping_add(byte);
    }
    sum
}

/// The long-name entries of `name` for the short entry `short`, in the
/// order they are in the directory: the last part first.
fn long_entries(name: &str, short: &[u8; 11]) -> Vec<[u8; 32]> {
    const UNIT_AT: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
    let units = utf16(name);
    let parts = units.len().div_ceil(13);
    (1..=parts)
        .rev()
        .map(|part| {
            let mut raw = [0u8; 32];
            raw[0] = part as u8 | if part == parts { 0x40 } else { 0 };
            raw[11] = 0x0F;
            raw[13] = checksum(short);
            for (offset, at) in UNIT_AT.into_iter().enumerate() {
                let index = (part - 1) * 13 + offset;
                // The name ends with a 0, and what is left is 0xFFFF.
                let unit = match index.cmp(&units.len()) {
                    std::cmp::Ordering::Less => units[index],
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 0xFFFF,
                };
                raw[at..at + 2].copy_from_slice(&unit.to_le_bytes());
            }
            raw
        })
        .collect()
}

/// What a search for `wanted` through `entries`, as a directory holds them,
/// finds.
fn search(entries: &[[u8; 32]], wanted: &str, kind: FatKind) -> Option<Found> {
    let mut matcher = Matcher::new(wanted);
    entries.iter().find_map(|raw| match matcher.entry(raw, kind) {
        ControlFlow::Break(found) => Some(found),
        ControlFlow::Continue(()) => None,
    })?
}

const SHORT: &[u8; 11] = b"RESUME~1TXT";

fn with_long_name(name: &str) -> Vec<[u8; 32]> {
    let mut entries = vec![short_entry(b"DUKOVO     ", 0x08, 0, 0)];
    entries.extend(long_entries(name, SHORT));
    entries.push(short_entry(SHORT, 0x20, 7, 99));
    entries
}

#[test]
fn a_long_name_belongs_to_the_short_entry_after_it() {
    let found = Some(Found { first_cluster: 7, size: 99, is_directory: false });
    for name in [
        "Résumé of the Year 2026.txt",
        "😀 smile.txt",
        "exactly13.txt",
        "abcdefghijklmnopqrstuvwxyz",
        "a",
    ] {
        let entries = with_long_name(name);
        assert_eq!(search(&entries, name, FatKind::Fat32), found, "{name}");
        assert_eq!(search(&entries, &name.to_ascii_uppercase(), FatKind::Fat32), found, "{name}");
        assert_eq!(search(&entries, &format!("{name}x"), FatKind::Fat32), None, "{name}");
    }
    let entries = with_long_name("Résumé of the Year 2026.txt");
    // Letters that are not ASCII are not folded.
    assert_eq!(search(&entries, "RÉSUMÉ of the Year 2026.txt", FatKind::Fat32), None);
    // The 8.3 name finds it too, in either case.
    assert_eq!(search(&entries, "resume~1.TXT", FatKind::Fat32), found);
}

#[test]
fn a_long_name_whose_checksum_is_not_its_short_entrys_is_ignored() {
    let mut entries = with_long_name("A Long Name.txt");
    let other = short_entry(b"OTHER~1 TXT", 0x20, 7, 99);
    *entries.last_mut().unwrap() = other;
    assert_eq!(search(&entries, "A Long Name.txt", FatKind::Fat32), None);
    assert!(search(&entries, "other~1.txt", FatKind::Fat32).is_some());
    // One entry of several with another checksum ends the name too.
    let mut entries = with_long_name("A name of more than thirteen letters.txt");
    entries[2][13] ^= 0xFF;
    assert_eq!(search(&entries, "A name of more than thirteen letters.txt", FatKind::Fat32), None);
    assert!(search(&entries, "resume~1.txt", FatKind::Fat32).is_some());
}

#[test]
fn a_long_name_with_a_part_missing_or_out_of_order_is_ignored() {
    let name = "A name of more than twenty letters.txt";
    let whole = with_long_name(name);
    assert_eq!(whole.len(), 5, "a label, three parts and the short entry");
    assert!(search(&whole, name, FatKind::Fat32).is_some());

    let mut missing_the_middle = whole.clone();
    missing_the_middle.remove(2);
    let mut missing_the_first_part = whole.clone();
    missing_the_first_part.remove(3);
    let mut missing_the_last_part = whole.clone();
    missing_the_last_part.remove(1);
    let mut swapped = whole.clone();
    swapped.swap(2, 3);
    let mut without_the_last_mark = whole.clone();
    without_the_last_mark[1][0] &= !0x40;
    let mut counted_twice = whole.clone();
    counted_twice[3] = counted_twice[2];
    for (what, entries) in [
        ("the middle part", missing_the_middle),
        ("part 1", missing_the_first_part),
        ("the last part", missing_the_last_part),
        ("parts swapped", swapped),
        ("no mark on the last part", without_the_last_mark),
        ("a part twice", counted_twice),
    ] {
        assert_eq!(search(&entries, name, FatKind::Fat32), None, "{what}");
    }
}

#[test]
fn deleted_entries_and_the_directory_end_are_not_names() {
    let name = "A name of more than twenty letters.txt";
    let mut deleted = with_long_name(name);
    for raw in &mut deleted[1..] {
        raw[0] = 0xE5;
    }
    assert_eq!(search(&deleted, name, FatKind::Fat32), None);
    assert_eq!(search(&deleted, "resume~1.txt", FatKind::Fat32), None);

    // The mark of a deleted entry, 0xE5, reads as the mark of a name's last
    // part with the part number 5. A deleted entry is no part of a name, or
    // the live parts 4 to 1 after it would be taken for a name of five.
    let five_parts = "n".repeat(56) + ".txt";
    let mut tail_deleted = with_long_name(&five_parts);
    assert_eq!(tail_deleted.len(), 7, "a label, five parts and the short entry");
    assert!(search(&tail_deleted, &five_parts, FatKind::Fat32).is_some());
    tail_deleted[1][0] = 0xE5;
    assert_eq!(search(&tail_deleted, &five_parts, FatKind::Fat32), None);

    // A part that was deleted does not complete the name the parts around it make.
    let mut part_deleted = with_long_name(name);
    part_deleted[2][0] = 0xE5;
    assert_eq!(search(&part_deleted, name, FatKind::Fat32), None);

    // Nothing after the first byte of 0 is a name, whatever the bytes are.
    let mut ended = with_long_name(name);
    ended.insert(1, [0; 32]);
    assert_eq!(search(&ended, name, FatKind::Fat32), None);
    assert_eq!(search(&ended, "resume~1.txt", FatKind::Fat32), None);
}

#[test]
fn only_files_and_folders_have_names() {
    let label = [short_entry(b"README  TXT", 0x08, 3, 4)];
    assert_eq!(search(&label, "readme.txt", FatKind::Fat16), None);
    let dots = [short_entry(b".          ", 0x10, 3, 0), short_entry(b"..         ", 0x10, 0, 0)];
    assert_eq!(search(&dots, ".", FatKind::Fat16), None);
    assert_eq!(search(&dots, "..", FatKind::Fat16), None);
    let folder = [short_entry(b"BOOT       ", 0x10, 5, 0)];
    assert_eq!(
        search(&folder, "boot", FatKind::Fat16),
        Some(Found { first_cluster: 5, size: 0, is_directory: true })
    );
    // A name with an extension and one without, as the specification
    // spells them with and without the dot.
    let entries =
        [short_entry(b"A       B  ", 0x20, 5, 0), short_entry(b"A          ", 0x20, 6, 0)];
    assert_eq!(search(&entries, "a.b", FatKind::Fat16).unwrap().first_cluster, 5);
    assert_eq!(search(&entries, "a", FatKind::Fat16).unwrap().first_cluster, 6);
    assert_eq!(search(&entries, "a.", FatKind::Fat16), None);
}

#[test]
fn only_fat32_has_a_high_half_of_the_cluster() {
    let entries = [short_entry(b"STATE1     ", 0x20, 0x0001_0007, 1024)];
    assert_eq!(search(&entries, "state1", FatKind::Fat32).unwrap().first_cluster, 0x0001_0007);
    assert_eq!(search(&entries, "state1", FatKind::Fat16).unwrap().first_cluster, 7);
    assert_eq!(search(&entries, "state1", FatKind::Fat12).unwrap().first_cluster, 7);
}
