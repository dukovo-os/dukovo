// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Beside cryptsetup(8), Linux's tool: what it makes is opened here, and
//! what is made or changed here it opens. It needs no root, as every use
//! is of a file and none maps a device. Where cryptsetup is missing the
//! tests pass with a note; on CI (`CI` set) they fail.

#![forbid(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use luks::{Error, Hash, Kdf, KdfChoice, Options, Secret, Store, Variant, Volume};
use serde_json::json;

const SIZE: u64 = (16 << 20) + (2 << 20);
const OLD: &[u8] = b"correct horse";
const NEW: &[u8] = b"battery staple";
const LIMIT: u64 = 1 << 20;

/// Whether cryptsetup is here to compare with.
fn cryptsetup_is_here() -> bool {
    let found =
        Command::new("cryptsetup").arg("--version").output().is_ok_and(|o| o.status.success());
    assert!(found || std::env::var_os("CI").is_none(), "cryptsetup is not installed");
    if !found {
        eprintln!("cryptsetup is not installed: the comparison with it is left out");
    }
    found
}

/// A folder of the test's own, emptied.
fn folder(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// An empty device of [`SIZE`] bytes in `dir`.
fn device(dir: &Path, name: &str) -> (PathBuf, File) {
    let path = dir.join(name);
    let file =
        OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    file.set_len(SIZE).unwrap();
    (path, file)
}

/// Runs cryptsetup with `args`, `input` on its standard input: whether it
/// succeeded, and what it said.
fn cryptsetup(args: &[&str], input: &[u8]) -> (bool, String) {
    let mut child = Command::new("cryptsetup")
        .args(["--disable-locks", "--batch-mode"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may end without reading, as when it refuses the command.
    let _ = child.stdin.take().unwrap().write_all(input);
    let output = child.wait_with_output().unwrap();
    let mut said = String::from_utf8_lossy(&output.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), said)
}

fn ran(args: &[&str], input: &[u8]) -> String {
    let (ok, said) = cryptsetup(args, input);
    assert!(ok, "cryptsetup {args:?}: {said}");
    said
}

fn takes(path: &Path, passphrase: &[u8]) -> bool {
    let path = path.to_str().unwrap();
    cryptsetup(&["luksOpen", "--test-passphrase", "--key-file", "-", path], passphrase).0
}

/// The volume key as cryptsetup finds it.
fn volume_key(path: &Path, passphrase: &[u8]) -> Vec<u8> {
    let out = path.with_extension("key");
    let _ = fs::remove_file(&out);
    let args = [
        "luksDump",
        "--dump-volume-key",
        "--volume-key-file",
        out.to_str().unwrap(),
        "--key-file",
        "-",
        path.to_str().unwrap(),
    ];
    ran(&args, passphrase);
    fs::read(out).unwrap()
}

/// `cryptsetup luksFormat` of `path` with `options`, opened by [`OLD`].
fn format(path: &Path, options: &str) {
    let mut args = vec!["luksFormat", "--key-file", "-"];
    args.extend(options.split_whitespace());
    args.push(path.to_str().unwrap());
    ran(&args, OLD);
}

const FAST_PBKDF2: &str = "--pbkdf pbkdf2 --pbkdf-force-iterations 1000";
const FAST_ARGON2: &str = "--pbkdf-force-iterations 4 --pbkdf-memory 32768 --pbkdf-parallel 2";

/// What cryptsetup made opens here to the key it says.
fn opens_to_its_key(file: &File, path: &Path) -> (Volume, luks::VolumeKey) {
    let volume = Volume::read(file).unwrap();
    let (key, _) = volume.open(file, Secret::Passphrase(OLD), LIMIT).unwrap();
    assert_eq!(key.bytes(), volume_key(path, OLD));
    let wrong = volume.open(file, Secret::Passphrase(NEW), LIMIT);
    assert!(matches!(wrong, Err(Error::WrongSecret)), "{wrong:?}");
    (volume, key)
}

#[test]
fn what_cryptsetup_makes_opens_here() {
    if !cryptsetup_is_here() {
        return;
    }
    let dir = folder("theirs");
    let mut options = Vec::new();
    for hash in ["sha1", "sha256", "sha512"] {
        options.push(format!("--type luks2 --hash {hash} {FAST_PBKDF2} --sector-size 512"));
        options.push(format!("--type luks1 --hash {hash} --pbkdf-force-iterations 1000"));
    }
    for kdf in ["argon2i", "argon2id"] {
        options.push(format!("--type luks2 --pbkdf {kdf} {FAST_ARGON2} --sector-size 4096"));
    }
    options.push(format!("--type luks2 --key-size 256 {FAST_PBKDF2} --label stick"));
    options.push("--type luks1 --key-size 256 --pbkdf-force-iterations 1000".into());
    for (number, options) in options.iter().enumerate() {
        let (path, file) = device(&dir, &format!("{number}.img"));
        format(&path, options);
        let (volume, _) = opens_to_its_key(&file, &path);
        let segment = volume.segment();
        let unit = if options.contains("--sector-size 4096") { 4096 } else { 512 };
        if options.contains("--sector-size") || options.contains("luks1") {
            assert_eq!(segment.unit, unit, "{options}");
        }
        assert_eq!(segment.first_iv, 0);
        assert_eq!(volume.label().is_some(), options.contains("--label"));
        let mut first = [0u8; 4096];
        file.read_at(&mut first, 0).unwrap();
        let identity = luks::identify(&first).unwrap();
        assert_eq!((identity.version, identity.uuid.as_str()), (volume.version(), volume.uuid()));
        assert_eq!(segment.start, theirs_data_offset(&path), "{options}");
    }
}

/// The byte where the data starts, as `luksDump` says it.
fn theirs_data_offset(path: &Path) -> u64 {
    let said = ran(&["luksDump", path.to_str().unwrap()], b"");
    // LUKS2 writes bytes, LUKS1 sectors.
    for line in said.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("offset: ")
            && let Some(bytes) = rest.strip_suffix(" [bytes]")
            && said.contains("Data segments:")
            && bytes.parse::<u64>().is_ok_and(|bytes| bytes >= 1 << 20)
        {
            return bytes.parse().unwrap();
        }
        if let Some(sectors) = line.strip_prefix("Payload offset:") {
            return sectors.trim().parse::<u64>().unwrap() * 512;
        }
    }
    panic!("no data offset in {said}");
}

#[test]
fn what_is_made_here_cryptsetup_opens() {
    if !cryptsetup_is_here() {
        return;
    }
    let dir = folder("ours");
    let pbkdf2 = |hash| KdfChoice::Fixed(Kdf::Pbkdf2 { hash, iterations: 1000 });
    let argon2 =
        |variant| KdfChoice::Fixed(Kdf::Argon2 { variant, time: 4, memory_kib: 32768, lanes: 4 });
    let choices = [
        (512, pbkdf2(Hash::Sha1)),
        (512, pbkdf2(Hash::Sha256)),
        (4096, pbkdf2(Hash::Sha512)),
        (4096, argon2(Variant::Id)),
        (512, argon2(Variant::I)),
    ];
    for (number, (unit, choice)) in choices.into_iter().enumerate() {
        let (path, file) = device(&dir, &format!("{number}.img"));
        let options = Options { label: "ours".into(), unit: Some(unit), ..Options::default() };
        let (mut volume, key) = Volume::create(&file, &options).unwrap();
        volume.add_slot(&file, &key, Secret::Passphrase(OLD), &choice).unwrap();
        assert!(takes(&path, OLD), "{choice:?}");
        assert!(!takes(&path, NEW));
        assert_eq!(volume_key(&path, OLD), key.bytes());
        let said = ran(&["luksDump", path.to_str().unwrap()], b"");
        assert!(said.contains(&format!("sector: {unit} [bytes]")), "{said}");
        assert!(said.contains(volume.uuid()) && said.contains("ours"), "{said}");
    }

    let (path, file) = device(&dir, "slots.img");
    let (mut volume, key) = Volume::create(&file, &Options::default()).unwrap();
    let choice = pbkdf2(Hash::Sha256);
    volume.add_slot(&file, &key, Secret::Passphrase(OLD), &choice).unwrap();
    let random = [0x5a; 32];
    volume.add_slot(&file, &key, Secret::Random(&random), &choice).unwrap();
    volume.add_slot(&file, &key, Secret::Passphrase(NEW), &choice).unwrap();
    assert!(takes(&path, &random) && takes(&path, NEW));
    volume.remove_slot(&file, 0).unwrap();
    assert!(!takes(&path, OLD) && takes(&path, NEW) && takes(&path, &random));
}

/// cryptsetup refuses a volume that is being encrypted in place, which it
/// would misread, and takes it once that is over. It is asked to add a
/// passphrase: to open one it would need the machine's device mapper, and
/// both start with the same check (`LUKS2_unmet_requirements`).
#[test]
fn cryptsetup_waits_for_the_end_of_an_encryption_in_place() {
    if !cryptsetup_is_here() {
        return;
    }
    let (path, file) = device(&folder("in-place"), "disk.img");
    let options = Options { in_place: true, discards: true, ..Options::default() };
    let (mut volume, key) = Volume::create(&file, &options).unwrap();
    let choice = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    volume.add_slot(&file, &key, Secret::Passphrase(OLD), &choice).unwrap();
    let quick = ["--pbkdf", "pbkdf2", "--pbkdf-force-iterations", "1000"];
    let add = [&["luksAddKey", "-q"], &quick[..], &[path.to_str().unwrap()]].concat();
    let typed = [OLD, b"\n", NEW, b"\n"].concat();
    let (added, said) = cryptsetup(&add, &typed);
    assert!(!added && said.contains("requirements"), "{said}");
    volume.converted(&file).unwrap();
    ran(&add, &typed);
    assert!(takes(&path, NEW));
    assert!(takes(&path, OLD));
    let said = ran(&["luksDump", path.to_str().unwrap()], b"");
    assert!(said.contains("allow-discards"), "{said}");
}

#[test]
fn each_keeps_what_the_other_put_in_a_header() {
    if !cryptsetup_is_here() {
        return;
    }
    let dir = folder("shared");
    let (path, file) = device(&dir, "disk.img");
    let name = path.to_str().unwrap();
    format(&path, &format!("--type luks2 {FAST_PBKDF2}"));
    let theirs = r#"{"type":"x-theirs","keyslots":["0"],"unknown":{"deep":[1,2]}}"#;
    ran(&["token", "import", "--token-id", "3", "--json-file", "-", name], theirs.as_bytes());
    ran(&["config", "--priority", "prefer", "--key-slot", "0", name], b"");

    let (mut volume, key) = opens_to_its_key(&file, &path);
    let choice = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    volume.add_slot(&file, &key, Secret::Passphrase(NEW), &choice).unwrap();
    let ours = json!({ "type": "x-ours", "keyslots": ["1"] });
    volume.set_token(&file, None, ours).unwrap();
    let said = ran(&["token", "export", "--token-id", "3", name], b"");
    let kept: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(kept, serde_json::from_str::<serde_json::Value>(theirs).unwrap());
    assert!(ran(&["token", "export", "--token-id", "0", name], b"").contains("x-ours"));
    assert!(ran(&["luksDump", name], b"").contains("prefer"));
    assert!(takes(&path, OLD) && takes(&path, NEW));

    // Their change of ours.
    let new_key = dir.join("third");
    fs::write(&new_key, "a third").unwrap();
    let add = [
        "luksAddKey",
        "--key-file",
        "-",
        "--pbkdf",
        "pbkdf2",
        "--pbkdf-force-iterations",
        "1000",
        name,
        new_key.to_str().unwrap(),
    ];
    ran(&add, NEW);
    let read = Volume::read(&file).unwrap();
    let (third, _) = read.open(&file, Secret::Passphrase(b"a third"), LIMIT).unwrap();
    assert_eq!(third.bytes(), key.bytes());
    assert_eq!(read.tokens().len(), 2);
}

#[test]
fn a_damaged_first_header_is_read_from_the_second_and_mended() {
    if !cryptsetup_is_here() {
        return;
    }
    let dir = folder("damaged");
    let (path, file) = device(&dir, "disk.img");
    format(&path, &format!("--type luks2 {FAST_PBKDF2}"));
    file.write_at(&[0u8; 4096], 0).unwrap();
    let mut volume = Volume::read(&file).unwrap();
    assert!(volume.damaged());
    let (key, _) = volume.open(&file, Secret::Passphrase(OLD), LIMIT).unwrap();
    let choice = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    volume.add_slot(&file, &key, Secret::Passphrase(NEW), &choice).unwrap();
    assert!(!Volume::read(&file).unwrap().damaged());
    assert!(takes(&path, OLD) && takes(&path, NEW));
}

#[test]
fn luks1_takes_and_loses_passphrases() {
    if !cryptsetup_is_here() {
        return;
    }
    let dir = folder("one");
    let (path, file) = device(&dir, "disk.img");
    format(&path, "--type luks1 --pbkdf-force-iterations 1000");
    let (mut volume, key) = opens_to_its_key(&file, &path);
    assert!(matches!(volume.remove_slot(&file, 0), Err(Error::LastSlot)));
    let choice = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    let slot = volume.add_slot(&file, &key, Secret::Passphrase(NEW), &choice).unwrap();
    assert!(takes(&path, NEW) && takes(&path, OLD));
    volume.remove_slot(&file, 0).unwrap();
    assert!(!takes(&path, OLD) && takes(&path, NEW));
    assert_eq!(slot, 1);
    assert_eq!(volume_key(&path, NEW), key.bytes());
}

#[test]
fn header_backups_go_both_ways() {
    if !cryptsetup_is_here() {
        return;
    }
    let dir = folder("backups");
    for options in ["--type luks2", "--type luks1"] {
        let (path, file) = device(&dir, "disk.img");
        format(&path, &format!("{options} {FAST_PBKDF2}"));
        let backup = dir.join("theirs.header");
        let _ = fs::remove_file(&backup);
        let args = ["luksHeaderBackup", "--header-backup-file", backup.to_str().unwrap()];
        ran(&[args[0], args[1], args[2], path.to_str().unwrap()], b"");
        let ours = Volume::read(&file).unwrap().backup(&file).unwrap();
        let theirs = fs::read(&backup).unwrap();
        assert_eq!(ours.len(), theirs.len(), "{options}");

        let (other, wiped) = device(&dir, "wiped.img");
        Volume::restore(&wiped, &theirs).unwrap();
        assert!(takes(&other, OLD), "{options}");

        let ours_file = dir.join("ours.header");
        fs::write(&ours_file, &*ours).unwrap();
        let (other, _) = device(&dir, "wiped.img");
        let restore = ["luksHeaderRestore", "--header-backup-file", ours_file.to_str().unwrap()];
        ran(&[restore[0], restore[1], restore[2], other.to_str().unwrap()], b"");
        assert!(takes(&other, OLD), "{options}");
    }
}
