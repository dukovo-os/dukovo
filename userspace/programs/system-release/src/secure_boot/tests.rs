// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the Secure Boot commands, with a stand-in for the YubiKey
//! helper that signs with OpenSSL, using the test keys of
//! `tools/test-keys/secure-boot/` or keys made here with the names the
//! key ceremony gives them.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use authenticode::cert::Certificate;
use authenticode::key::KeyFile;
use authenticode::{Signer, auth2, pe, pkcs7};

use super::sign::{check_listed, sign_tree};
use super::signer::{YubiKeySigner, certificate_file};
use super::{SIGNED_BOOT_FILES, keys, served, update};
use crate::list::tests::{scratch, tree};
use crate::list::{Release, hex};
use crate::updates::tests::{Server, about};

fn test_keys() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/test-keys/secure-boot")
}

fn openssl(dir: &Path, args: &[&str]) {
    let output = Command::new("openssl").args(args).current_dir(dir).output().unwrap();
    assert!(
        output.status.success(),
        "openssl {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

/// A stand-in for tools/yubikey-piv.py with YubiKey 1001 plugged in,
/// whose slot 94 signs with the private key `signing`, slot 93 with `ca`
/// (each a PKCS #8 file in `form`, PEM or DER), through `sign-each` as the
/// helper does, and says `signing`'s public half. It records each call's
/// words in the file `calls` of `dir`.
fn fake_helper(dir: &Path, signing: &Path, ca: &Path, form: &str) -> PathBuf {
    let script = format!(
        r#"#!/usr/bin/env python3
import subprocess, sys
args = sys.argv[1:]
with open({calls:?}, "a") as log:
    log.write(" ".join(args) + "\n")
keys = {{"94": {signing:?}, "93": {ca:?}}}
if args == ["list"]:
    print(1001)
elif len(args) == 3 and args[:2] == ["sign-each", "1001"] and args[2] in keys:
    for line in sys.stdin:
        signed = subprocess.run(
            ["openssl", "dgst", "-sha256", "-sign", keys[args[2]], "-keyform", {form:?}],
            input=bytes.fromhex(line.strip()), capture_output=True, check=True)
        print(signed.stdout.hex(), flush=True)
elif args == ["public", "1001", "94"]:
    subprocess.run(
        ["openssl", "pkey", "-inform", {form:?}, "-in", keys["94"], "-pubout"], check=True)
else:
    sys.exit(1)
"#,
        calls = dir.join("calls").display().to_string(),
        signing = signing.display().to_string(),
        ca = ca.display().to_string(),
    );
    let helper = dir.join("secure-boot-helper");
    std::fs::write(&helper, script).unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    helper
}

fn calls(dir: &Path) -> Vec<String> {
    // No calls file means the helper never ran.
    let text = std::fs::read_to_string(dir.join("calls")).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

/// The folder of keys `secure-boot sign` reads: the test CA and the test
/// signing key, certified as YubiKey 1001's, and a helper that signs with
/// the test keys.
fn test_key_folder(dir: &Path) -> (PathBuf, PathBuf) {
    let keys = dir.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::copy(test_keys().join("ca.pem"), keys.join("ca.pem")).unwrap();
    std::fs::copy(test_keys().join("signing.pem"), keys.join("yubikey-1001.pem")).unwrap();
    let helper = fake_helper(
        dir,
        &test_keys().join("signing-key.pk8"),
        &test_keys().join("ca-key.pk8"),
        "DER",
    );
    (keys, helper)
}

/// The key ceremony's files made with OpenSSL, as the ceremony names them:
/// the CA, and YubiKey 1001's signing certificate. Gives the folder, the
/// signing key and the CA's key (PEM).
fn ceremony_folder(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let keys = dir.join("ceremony");
    std::fs::create_dir_all(&keys).unwrap();
    let key = |name: &str| {
        openssl(
            &keys,
            &["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048", "-out", name],
        );
    };
    key("ca-key.pem");
    key("signing-key.pem");
    openssl(
        &keys,
        &[
            "req",
            "-x509",
            "-new",
            "-key",
            "ca-key.pem",
            "-out",
            "ca.pem",
            "-days",
            "7300",
            "-sha256",
            "-subj",
            "/CN=Dukovo Secure Boot CA 2026/O=Dukovo",
            "-addext",
            "basicConstraints=critical,CA:TRUE,pathlen:0",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
        ],
    );
    openssl(&keys, &["x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der"]);
    openssl(
        &keys,
        &[
            "req",
            "-new",
            "-key",
            "signing-key.pem",
            "-subj",
            "/CN=Dukovo Secure Boot signing (YubiKey 1001)/O=Dukovo",
            "-out",
            "signing.csr",
        ],
    );
    std::fs::write(
        keys.join("signing.ext"),
        "basicConstraints = critical, CA:FALSE\nkeyUsage = critical, digitalSignature\n\
         extendedKeyUsage = codeSigning\nsubjectKeyIdentifier = hash\n\
         authorityKeyIdentifier = keyid\n",
    )
    .unwrap();
    openssl(
        &keys,
        &[
            "x509",
            "-req",
            "-in",
            "signing.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca-key.pem",
            "-out",
            "yubikey-1001.pem",
            "-days",
            "7300",
            "-sha256",
            "-extfile",
            "signing.ext",
            "-CAcreateserial",
        ],
    );
    let (signing, ca) = (keys.join("signing-key.pem"), keys.join("ca-key.pem"));
    (keys, signing, ca)
}

/// A PE file of the test stub that `n` tells from the others.
fn program(n: u8) -> Vec<u8> {
    let mut image = startup_image::pe::test_stub();
    // The last byte is in a section's data, so it changes the program and
    // its hash.
    *image.last_mut().unwrap() ^= n + 1;
    image
}

/// Rescue's startup image, unsigned, naming `archive` as its boot archive.
fn live_image(archive: &[u8; 32]) -> Vec<u8> {
    let modules = format!(
        "kernel {} radix\nmodule bootfs {} system\n",
        "0".repeat(64),
        startup_image::hash::to_hex(archive)
    );
    startup_image::pe::with_sections(
        &startup_image::pe::test_stub(),
        &[
            (".about", b"format=1\nkind=live\nversion=0.18.0\n"),
            (".flags", b"live"),
            (".modules", modules.as_bytes()),
            (".sbat", b"sbat,1\n"),
        ],
    )
    .unwrap()
}

/// `image` signed with the test key, as `ob` signs a build.
fn test_signed(image: &[u8]) -> Vec<u8> {
    let key = KeyFile::new(
        &std::fs::read(test_keys().join("signing-key.pk8")).unwrap(),
        std::fs::read(test_keys().join("signing.der")).unwrap(),
    )
    .unwrap();
    let hash = pe::image_hash(image).unwrap();
    pe::add_signature(image, &pkcs7::authenticode(&hash, &key, &[]).unwrap()).unwrap()
}

/// Writes `bytes` at `path` of the tree `at`, with the folders above it.
fn put(at: &Path, path: &str, bytes: &[u8]) {
    let file = at.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, bytes).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
}

/// The archive Rescue is made of for `list`, of the files of `tree`.
fn archive_of(tree: &Path, list: &Release) -> [u8; 32] {
    let file = |entry: &crate::list::Entry| tree.join(&entry.path);
    crate::rescue::archive(list, &file, &mut std::io::sink()).unwrap().sha256
}

/// The archive `live.efi` of `tree` names.
fn named_by_live(tree: &Path) -> [u8; 32] {
    let image = std::fs::read(tree.join("startup/live.efi")).unwrap();
    let read = crate::image::read(&image).unwrap();
    read.modules.modules[0].file.sha256
}

/// A tree as `ob` builds a release's: a few files, and the boot programs,
/// which `ob` signed with the test key, `live.efi` naming Rescue's archive
/// of the tree. Gives the tree, its list, and the four programs unsigned.
fn built_tree(dir: &Path) -> (PathBuf, Release, Vec<Vec<u8>>) {
    let local = dir.join("local");
    tree(&local);
    let mut programs: Vec<Vec<u8>> = (0..4).map(program).collect();
    for (path, program) in SIGNED_BOOT_FILES.iter().zip(&programs) {
        put(&local, path, &test_signed(program));
    }
    // Rescue's archive leaves the startup folder out, so live.efi can name
    // the archive of the tree it is in.
    let list = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    programs[2] = live_image(&archive_of(&local, &list));
    put(&local, "startup/live.efi", &test_signed(&programs[2]));
    let list = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    (local, list, programs)
}

fn test_ca() -> Vec<u8> {
    std::fs::read(test_keys().join("ca.der")).unwrap()
}

#[test]
fn the_boot_programs_are_signed_on_the_yubikey_and_strip_back_to_the_build() {
    let dir = scratch("secure-boot-sign");
    let (keys, helper) = test_key_folder(&dir);
    let (local, list, unsigned) = built_tree(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();

    let signed = sign_tree(&local, &list, &signer, &ca).unwrap();
    drop(signer);

    let paths: Vec<&str> = signed.iter().map(|program| program.path).collect();
    assert_eq!(paths, SIGNED_BOOT_FILES);
    assert!(signed.iter().all(|program| program.signer == "Dukovo Secure Boot test signing"));
    // One run of the helper, so one PIN, for the four signatures.
    assert_eq!(calls(&dir), ["sign-each 1001 94"]);
    let ca = Certificate::parse(&ca).unwrap();
    for (path, unsigned) in SIGNED_BOOT_FILES.iter().zip(&unsigned) {
        let file = std::fs::read(local.join(path)).unwrap();
        let verified = pe::verify(&file, std::slice::from_ref(&ca)).unwrap();
        assert_eq!(verified.index, 0, "{path}: the test signature is gone");
        assert_eq!(pe::signatures(&file).unwrap().len(), 1);
        if *path != "startup/live.efi" {
            assert_eq!(pe::strip(&file).unwrap(), *unsigned, "{path}");
        }
        let mode = std::fs::metadata(local.join(path)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
    }
    // live.efi names Rescue's archive of the tree as signed.
    let relisted = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    assert_eq!(named_by_live(&local), archive_of(&local, &relisted));
    let hidden = std::fs::read_dir(local.join("boot/dukovo"))
        .unwrap()
        .chain(std::fs::read_dir(local.join("startup")).unwrap())
        .filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with('.'))
        .count();
    assert_eq!(hidden, 0, "a file was left beside a program");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_yubikeys_signature_takes_the_place_of_the_test_signature() {
    let dir = scratch("secure-boot-sign-replaces");
    let (keys, signing, ca_key) = ceremony_folder(&dir);
    let helper = fake_helper(&dir, &signing, &ca_key, "PEM");
    let (local, list, _) = built_tree(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    let before = std::fs::read(local.join("startup/dukovo.efi")).unwrap();
    let built_archive = named_by_live(&local);
    let built_live = pe::strip(&std::fs::read(local.join("startup/live.efi")).unwrap()).unwrap();

    let signed = sign_tree(&local, &list, &signer, &ca).unwrap();

    assert!(
        signed.iter().all(|program| program.signer == "Dukovo Secure Boot signing (YubiKey 1001)")
    );
    let after = std::fs::read(local.join("startup/dukovo.efi")).unwrap();
    assert_ne!(after, before);
    assert_eq!(pe::signatures(&after).unwrap().len(), 1);
    pe::verify(&after, &[Certificate::parse(&ca).unwrap()]).unwrap();
    let test_ca = test_ca();
    assert!(pe::verify(&after, &[Certificate::parse(&test_ca).unwrap()]).is_err());
    // The boot manager's new signature made Rescue's archive another, and
    // live.efi names the new one, with nothing else of it changed.
    let relisted = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    let archive = archive_of(&local, &relisted);
    assert_ne!(archive, built_archive);
    assert_eq!(named_by_live(&local), archive);
    let live = pe::strip(&std::fs::read(local.join("startup/live.efi")).unwrap()).unwrap();
    assert_eq!(live, super::sign::renamed_live(&built_live, &archive).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_program_that_is_not_the_one_the_builds_agreed_on_stops_the_signing_before_the_yubikey_is_asked()
 {
    let dir = scratch("secure-boot-sign-differs");
    let (keys, helper) = test_key_folder(&dir);
    let (local, list, _) = built_tree(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    let path = local.join("startup/live.efi");
    let mut changed = std::fs::read(&path).unwrap();
    changed[0x200] ^= 1;
    std::fs::write(&path, &changed).unwrap();

    let error = sign_tree(&local, &list, &signer, &ca).unwrap_err();
    assert!(error.contains("startup/live.efi is not the file the builds agreed on"), "{error}");
    assert!(error.contains("nothing was signed"), "{error}");
    assert!(calls(&dir).is_empty(), "the YubiKey was asked to sign");
    assert_eq!(std::fs::read(&path).unwrap(), changed);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_list_that_is_not_the_trees_build_signs_nothing() {
    let dir = scratch("secure-boot-sign-other-list");
    let (keys, helper) = test_key_folder(&dir);
    let (local, list, _) = built_tree(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    // Another build time makes another archive, which live.efi does not
    // name.
    let mut other = list.clone();
    other.built = "2026-12-05T00:00:00Z".into();
    let error = sign_tree(&local, &other, &signer, &ca).unwrap_err();
    assert!(error.contains("does not name Rescue's archive"), "{error}");
    assert!(calls(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_symbolic_link_or_a_missing_program_is_refused_where_it_is() {
    let dir = scratch("secure-boot-sign-files");
    let (keys, helper) = test_key_folder(&dir);
    let (local, list, _) = built_tree(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    std::fs::remove_file(local.join("startup/memtest")).unwrap();
    let error = sign_tree(&local, &list, &signer, &ca).unwrap_err();
    assert!(error.contains("startup/memtest"), "{error}");
    std::os::unix::fs::symlink("live.efi", local.join("startup/memtest")).unwrap();
    let error = sign_tree(&local, &list, &signer, &ca).unwrap_err();
    assert!(error.contains("is not a file"), "{error}");
    assert!(calls(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_yubikey_that_signs_with_another_key_writes_nothing() {
    let dir = scratch("secure-boot-sign-wrong-key");
    let (keys, _) = test_key_folder(&dir);
    let (local, list, _) = built_tree(&dir);
    // Slot 94 signs with the CA's key, which is not the key of the
    // certificate in keys/.
    let wrong =
        fake_helper(&dir, &test_keys().join("ca-key.pk8"), &test_keys().join("ca-key.pk8"), "DER");
    let signer = YubiKeySigner::signing(&wrong, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    let before = std::fs::read(local.join("boot/dukovo/boot.efi")).unwrap();
    let error = sign_tree(&local, &list, &signer, &ca).unwrap_err();
    assert!(error.contains("boot/dukovo/boot.efi"), "{error}");
    assert!(error.contains("does not verify"), "{error}");
    assert_eq!(std::fs::read(local.join("boot/dukovo/boot.efi")).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_written_when_the_signatures_do_not_chain_to_the_ca_given() {
    let dir = scratch("secure-boot-sign-other-ca");
    let (keys, helper) = test_key_folder(&dir);
    let (other, _, _) = ceremony_folder(&dir);
    let (local, list, _) = built_tree(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let other_ca = certificate_file(&other.join("ca.pem")).unwrap();
    let before: Vec<Vec<u8>> =
        SIGNED_BOOT_FILES.iter().map(|path| std::fs::read(local.join(path)).unwrap()).collect();
    let error = sign_tree(&local, &list, &signer, &other_ca).unwrap_err();
    assert!(error.contains("is not signed by the Secure Boot CA"), "{error}");
    for (path, before) in SIGNED_BOOT_FILES.iter().zip(before) {
        assert_eq!(std::fs::read(local.join(path)).unwrap(), before, "{path}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_medium_takes_only_programs_the_ca_vouches_for() {
    let dir = scratch("secure-boot-medium");
    let (local, release, unsigned) = built_tree(&dir);
    let ca = test_ca();
    // A program signed by the test key: the test CA vouches for it, and
    // the project's CA does not.
    assert_eq!(check_listed(&local, &release, &ca), Ok(4));
    let (production, _, _) = ceremony_folder(&dir);
    let production = certificate_file(&production.join("ca.pem")).unwrap();
    let error = check_listed(&local, &release, &production).unwrap_err();
    assert!(error.contains("boot/dukovo/boot.efi is not signed by the Secure Boot CA"));
    // A program with no signature at all.
    std::fs::write(local.join("startup/live.efi"), &unsigned[2]).unwrap();
    let error = check_listed(&local, &release, &ca).unwrap_err();
    assert!(error.contains("startup/live.efi is not signed"), "{error}");
    // A release that lists no boot program has none to check.
    let none = Release::of_tree(&local.join("commands"), about("0.18.0", "0.14.1")).unwrap();
    assert_eq!(check_listed(&local, &none, &ca), Ok(0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_ceremonys_certificates_check_and_the_ca_fingerprint_is_the_sha256_of_its_der() {
    let dir = scratch("secure-boot-check-keys");
    let (folder, signing, ca) = ceremony_folder(&dir);
    let checked = keys::check(&folder, None).unwrap();
    assert_eq!(checked.yubikeys, [1001]);
    let der = std::fs::read(folder.join("ca.der")).unwrap();
    assert_eq!(checked.ca_sha256, hex(ring::digest::digest(&ring::digest::SHA256, &der).as_ref()));
    // With the helper, each certificate's key is the key in its slot 94.
    let helper = fake_helper(&dir, &signing, &ca, "PEM");
    assert_eq!(keys::check(&folder, Some(&helper)).unwrap(), checked);
    assert_eq!(calls(&dir), ["public 1001 94"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn certificates_that_are_not_the_ceremonys_are_each_named() {
    let dir = scratch("secure-boot-check-keys-wrong");
    let (folder, signing, ca) = ceremony_folder(&dir);
    // The test certificates have other names and were not made as the
    // ceremony makes them.
    std::fs::copy(test_keys().join("signing.pem"), folder.join("yubikey-1002.pem")).unwrap();
    // A slot whose key is not the certificate's.
    let helper = fake_helper(&dir, &ca, &ca, "PEM");
    let error = keys::check(&folder, Some(&helper)).unwrap_err();
    assert!(error.contains("yubikey-1001.pem: its key is not the key in slot 94 of YubiKey 1001"));
    assert!(
        error.contains(
            "yubikey-1002.pem: its name is not Dukovo Secure Boot signing (YubiKey 1002)"
        )
    );
    assert!(error.contains("yubikey-1002.pem: the CA did not sign it"));
    // A CA file that is not the DER beside it.
    std::fs::write(folder.join("ca.der"), b"another").unwrap();
    let error = keys::check(&folder, None).unwrap_err();
    assert!(error.contains("ca.der is not the certificate of ca.pem"), "{error}");
    std::fs::remove_file(folder.join("ca.der")).unwrap();
    assert!(keys::check(&folder, None).unwrap_err().contains("ca.der:"));
    let _ = signing;
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_test_ca_is_no_dukovo_ca_and_a_folder_with_no_yubikey_is_refused() {
    let dir = scratch("secure-boot-check-keys-test-ca");
    let (folder, _) = test_key_folder(&dir);
    std::fs::copy(test_keys().join("ca.der"), folder.join("ca.der")).unwrap();
    let error = keys::check(&folder, None).unwrap_err();
    assert!(error.contains("ca.pem: its name is not Dukovo Secure Boot CA 2026"), "{error}");
    std::fs::remove_file(folder.join("yubikey-1001.pem")).unwrap();
    let error = keys::check(&folder, None).unwrap_err();
    assert!(error.contains("no yubikey-SERIAL.pem"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_update_is_an_append_of_the_certificate_signed_by_the_ca_in_slot_93() {
    let dir = scratch("secure-boot-update");
    let (keys, helper) = test_key_folder(&dir);
    let certificate = certificate_file(&test_keys().join("signing.pem")).unwrap();
    let signer = YubiKeySigner::authority(&helper, 1001, &keys).unwrap();
    // 2026-12-04 09:30:05 UTC.
    let seconds = 1_796_376_605;

    let payload = update::payload("dbx", &certificate, seconds, &signer).unwrap();

    assert_eq!(calls(&dir), ["sign-each 1001 93"]);
    let list = authenticode::esl::write(
        authenticode::esl::CERT_X509,
        &[authenticode::esl::Entry { owner: super::OWNER, data: &certificate }],
    )
    .unwrap();
    assert!(payload.ends_with(&list), "the list is the data of the write");
    assert_eq!(payload[..16], [0xea, 0x07, 12, 4, 9, 30, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    // The same write signed directly with the CA's key is the same bytes:
    // PKCS #1 v1.5 is deterministic.
    let ca_key = KeyFile::new(
        &std::fs::read(test_keys().join("ca-key.pk8")).unwrap(),
        std::fs::read(test_keys().join("ca.der")).unwrap(),
    )
    .unwrap();
    let write = auth2::Write {
        name: "dbx",
        vendor: auth2::IMAGE_SECURITY_DATABASE,
        attributes: auth2::KEY_VARIABLE | auth2::APPEND_WRITE,
        time: auth2::Time { year: 2026, month: 12, day: 4, hour: 9, minute: 30, second: 5 },
        data: &list,
    };
    assert_eq!(payload, auth2::signed(&write, &ca_key).unwrap());
    assert_eq!(signer.certificate(), ca_key.certificate());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_update_is_for_db_or_dbx_and_of_a_certificate() {
    let dir = scratch("secure-boot-update-refused");
    let (keys, helper) = test_key_folder(&dir);
    let signer = YubiKeySigner::authority(&helper, 1001, &keys).unwrap();
    let certificate = certificate_file(&test_keys().join("signing.pem")).unwrap();
    let error = update::payload("KEK", &certificate, 0, &signer).unwrap_err();
    assert!(error.contains("--var takes db or dbx"), "{error}");
    let error = update::payload("db", b"not a certificate", 0, &signer).unwrap_err();
    assert!(error.contains("the certificate"), "{error}");
    assert!(calls(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_commands_run_from_the_command_line_with_the_options_they_are_given() {
    let dir = scratch("secure-boot-cli");
    let (keys, helper) = test_key_folder(&dir);
    let (local, list, _) = built_tree(&dir);
    let path = |p: &Path| p.display().to_string();
    let list_file = dir.join("system.json");
    std::fs::write(&list_file, list.to_bytes()).unwrap();
    let (keys_s, helper_s) = (path(&keys), path(&helper));
    let sign = words(&[
        "secure-boot",
        "sign",
        "--tree",
        &path(&local),
        "--yubikey-helper",
        &helper_s,
        "--keys",
        &keys_s,
        "--list",
        &path(&list_file),
    ]);
    assert_eq!(crate::cli::run(&sign[..4]), 1, "no helper, no keys, no list");
    assert_eq!(crate::cli::run(&sign), 0);
    // The one YubiKey plugged in was named by `list`, and signed the four
    // programs in one run.
    assert_eq!(calls(&dir), ["list", "sign-each 1001 94"]);

    let out = dir.join("dbx.auth");
    let update = words(&[
        "secure-boot",
        "update",
        "--var",
        "dbx",
        "--add-cert",
        &path(&test_keys().join("signing.pem")),
        "--out",
        &path(&out),
        "--yubikey-helper",
        &helper_s,
        "--serial",
        "1001",
        "--keys",
        &keys_s,
        "--now",
        "1796376605",
    ]);
    assert_eq!(crate::cli::run(&update), 0);
    assert!(std::fs::metadata(&out).unwrap().len() > 1000);
    assert_eq!(crate::cli::run(&words(&["secure-boot", "nothing"])), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A server that serves the release of the tree `signed`, whose boot
/// programs a YubiKey signed with the ceremony's keys, from the tree
/// `local`, which `ob` built and test-signed. Gives the server, the local
/// tree, its list and the ceremony's CA.
fn serve_signed_release(dir: &Path) -> (Server, PathBuf, Release, Vec<u8>) {
    let (keys, signing, ca_key) = ceremony_folder(dir);
    let helper = fake_helper(dir, &signing, &ca_key, "PEM");
    let (local, release, _) = built_tree(dir);
    let signed = dir.join("signed");
    Command::new("cp").arg("-a").arg(&local).arg(&signed).status().unwrap();
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    sign_tree(&signed, &release, &signer, &ca).unwrap();
    let server = Server::new(dir);
    server.sign_and_serve(&signed, "0.18.0", 1001);
    (server, local, release, ca)
}

#[test]
fn the_served_release_is_this_checkouts_build_but_for_the_signatures_of_four_programs() {
    let dir = scratch("secure-boot-served");
    let (server, local, release, ca) = serve_signed_release(&dir);

    let programs = served::read(&server.url, &server.first, &local, &release, &ca).unwrap();

    assert_eq!(programs.iter().map(|(path, _)| *path).collect::<Vec<_>>(), SIGNED_BOOT_FILES);
    // Rescue's archive as it is with the boot manager as served.
    let with_served = dir.join("with-served");
    Command::new("cp").arg("-a").arg(&local).arg(&with_served).status().unwrap();
    std::fs::write(with_served.join(SIGNED_BOOT_FILES[0]), &programs[0].1).unwrap();
    let archive = archive_of(
        &with_served,
        &Release::of_tree(&with_served, about("0.18.0", "0.14.1")).unwrap(),
    );
    for (path, bytes) in &programs {
        let built = std::fs::read(local.join(path)).unwrap();
        let mut expected = pe::strip(&built).unwrap();
        if *path == "startup/live.efi" {
            expected = super::sign::renamed_live(&expected, &archive).unwrap();
        }
        assert_eq!(pe::strip(bytes).unwrap(), expected, "{path}");
        assert_ne!(*bytes, built, "{path} is the one signed on a YubiKey");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_served_release_that_differs_in_anything_else_is_not_this_checkouts_build() {
    let dir = scratch("secure-boot-served-differs");
    let (server, local, release, ca) = serve_signed_release(&dir);
    let read = |release: &Release, ca: &[u8]| {
        served::read(&server.url, &server.first, &local, release, ca).unwrap_err()
    };
    // A file of this build that is not the served one.
    let mut other = release.clone();
    let spark = other.files.iter_mut().find(|entry| entry.path == "commands/spark").unwrap();
    spark.sha256 = Some("0".repeat(64));
    assert!(read(&other, &ca).contains("commands/spark differs"));
    let mut other = release.clone();
    other.commit = "another".into();
    assert!(read(&other, &ca).contains("version, commit, toolchain"));
    // A program of this build that is not the served one without its
    // signature.
    let path = local.join("startup/live.efi");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0x200] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert!(read(&release, &ca).contains("startup/live.efi as served, without its signature"));
    // A CA that did not sign the served programs.
    assert!(read(&release, &test_ca()).contains("is not signed by the Secure Boot CA"));
    // A release the server does not offer.
    let mut other = release.clone();
    other.version = "0.18.9".into();
    assert!(read(&other, &ca).contains("does not offer Dukovo 0.18.9"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fetch_puts_the_served_programs_in_the_tree_and_verify_build_leaves_it() {
    let dir = scratch("secure-boot-fetch");
    let (server, local, release, _) = serve_signed_release(&dir);
    let path = |p: &Path| p.display().to_string();
    let list = dir.join("system.json");
    std::fs::write(&list, release.to_bytes()).unwrap();
    let root = dir.join("releases/metadata/1.root.json");
    let command = |word: &str| {
        words(&[
            "secure-boot",
            word,
            "--root",
            &path(&root),
            "--tree",
            &path(&local),
            "--list",
            &path(&list),
            "--secure-boot-ca",
            &path(&dir.join("ceremony/ca.pem")),
            &server.url.to_string(),
        ])
    };
    let before = std::fs::read(local.join("startup/dukovo.efi")).unwrap();
    assert_eq!(crate::cli::run(&command("verify-build")), 0);
    assert_eq!(std::fs::read(local.join("startup/dukovo.efi")).unwrap(), before);

    assert_eq!(crate::cli::run(&command("fetch")), 0);
    let listed = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    let served = crate::repo::read_served(&server.url, &server.first).unwrap();
    let served = served.iter().find(|(name, _)| name == "system/0.18.0.json").unwrap();
    assert_eq!(listed.to_bytes(), served.1, "the tree is now the served release");
    std::fs::remove_dir_all(&dir).unwrap();
}
