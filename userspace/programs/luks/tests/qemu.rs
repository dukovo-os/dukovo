// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Beside QEMU, whose disk tools encrypt and decrypt LUKS1 volumes with code
//! of their own and without root: the data, and not only the header, is
//! where the header is read to say it is, encrypted as it says. Where
//! qemu-img is missing, or was built without a crypto library, as Dukovo's
//! own, the test passes with a note; on CI (`CI` set) it fails.

#![forbid(unsafe_code)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

use luks::{Secret, Store, Volume};
use radix_crypt::soft::{self, Aes};

const PASSPHRASE: &str = "correct horse";
const SIZE: usize = 1 << 20;

/// Runs qemu-img with the passphrase as its secret `key`; `None`, with a
/// note, where it is not installed or cannot encrypt.
fn qemu_img(args: &[&str], paths: [&Path; 2]) -> Option<()> {
    let secret = format!("secret,id=key,data={PASSPHRASE}");
    let run = Command::new("qemu-img")
        .args([args[0], "--object", &secret])
        .args(&args[1..])
        .args(paths)
        .output();
    let why = match run {
        Ok(out) if out.status.success() => return Some(()),
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(said.contains("no crypto library"), "{said}");
            said
        }
        Err(err) => format!("qemu-img does not start: {err}"),
    };
    assert!(std::env::var_os("CI").is_none(), "{why}");
    eprintln!("not tested: {why}");
    None
}

/// Encrypts or decrypts `data`, the data of `volume`, with `key`.
fn crypt(volume: &Volume, key: &[u8], data: &mut [u8], encrypt: bool) {
    let segment = volume.segment();
    let (first, second) = key.split_at(key.len() / 2);
    let (data_key, tweak_key) = (Aes::new(first).unwrap(), Aes::new(second).unwrap());
    let step = u64::from(segment.unit / 512);
    for (number, unit) in (0..).zip(data.chunks_mut(segment.unit as usize)) {
        let number = segment.first_iv + number * step;
        soft::xts(&data_key, &tweak_key, number, unit, encrypt);
    }
}

#[test]
fn qemu_and_we_read_each_others_data() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("qemu");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (plain, locked, back) = (dir.join("plain"), dir.join("locked"), dir.join("back"));
    let mut data: Vec<u8> = (0..SIZE).map(|at| (at / 512 * 31 + at * 7) as u8).collect();
    fs::write(&plain, &data).unwrap();
    for (cipher, key_len) in [("aes-256", 64), ("aes-128", 32)] {
        let options = format!("key-secret=key,cipher-alg={cipher},iter-time=10");
        let _ = fs::remove_file(&locked);
        let make = ["convert", "-f", "raw", "-O", "luks", "-o", &options];
        if qemu_img(&make, [&plain, &locked]).is_none() {
            return;
        }
        let file = File::options().read(true).write(true).open(&locked).unwrap();
        let volume = Volume::read(&file).unwrap();
        assert_eq!((volume.version(), volume.segment().unit), (1, 512));
        let secret = Secret::Passphrase(PASSPHRASE.as_bytes());
        let (key, _) = volume.open(&file, secret, 0).unwrap();
        assert_eq!(key.bytes().len(), key_len);

        let mut read = vec![0; SIZE];
        file.read_at(&mut read, volume.segment().start).unwrap();
        assert_ne!(read, data);
        crypt(&volume, key.bytes(), &mut read, false);
        assert_eq!(read, data, "{cipher}: what QEMU encrypted");

        // And the other way: what is written here, QEMU reads.
        data.reverse();
        let mut written = data.clone();
        crypt(&volume, key.bytes(), &mut written, true);
        file.write_at(&written, volume.segment().start).unwrap();
        drop(file);
        let source = format!("driver=luks,key-secret=key,file.filename={}", locked.display());
        let _ = fs::remove_file(&back);
        let read_back = ["convert", "--image-opts", "-O", "raw"];
        qemu_img(&read_back, [Path::new(&source), &back]).unwrap();
        assert_eq!(fs::read(&back).unwrap(), data, "{cipher}: what was encrypted here");
        data.reverse();
    }
}
