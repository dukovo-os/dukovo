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
/// (each a PKCS #8 file in `form`, PEM or DER) and says `signing`'s public
/// half. It records each call in the file `calls` of `dir`.
fn fake_helper(dir: &Path, signing: &Path, ca: &Path, form: &str) -> PathBuf {
    let sign = |key: &Path| {
        format!(
            "openssl dgst -sha256 -sign '{}' -keyform {form} | od -An -tx1 | tr -d ' \\n'; echo",
            key.display()
        )
    };
    let script = format!(
        "#!/bin/sh\necho \"$1 $2 $3\" >> '{}'\n\
         case \"$1 $3\" in\n\
         'list ') echo 1001 ;;\n\
         'sign 94') {} ;;\n\
         'sign 93') {} ;;\n\
         'public 94') openssl pkey -inform {form} -in '{}' -pubout ;;\n\
         *) exit 1 ;;\nesac\n",
        dir.join("calls").display(),
        sign(signing),
        sign(ca),
        signing.display()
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

/// Four distinct PE files, one for each boot program, which `ob` has not
/// signed.
fn unsigned_programs() -> Vec<Vec<u8>> {
    (0..4u8)
        .map(|n| {
            let mut image = startup_image::pe::test_stub();
            // The last byte is in a section's data, so it changes the
            // program and its hash.
            *image.last_mut().unwrap() ^= n + 1;
            image
        })
        .collect()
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

/// Writes the boot programs `programs` into the tree `at`, by their paths.
fn put_programs(at: &Path, programs: &[Vec<u8>]) {
    for (path, program) in SIGNED_BOOT_FILES.iter().zip(programs) {
        let file = at.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, program).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
}

/// CI's tree of the unsigned programs, and this checkout's, which `ob`
/// test-signed.
fn trees(dir: &Path) -> (PathBuf, PathBuf, Vec<Vec<u8>>) {
    let programs = unsigned_programs();
    let (ci, local) = (dir.join("ci"), dir.join("local"));
    put_programs(&ci, &programs);
    put_programs(&local, &programs.iter().map(|program| test_signed(program)).collect::<Vec<_>>());
    (ci, local, programs)
}

fn test_ca() -> Vec<u8> {
    std::fs::read(test_keys().join("ca.der")).unwrap()
}

#[test]
fn the_boot_programs_are_signed_on_the_yubikey_and_strip_back_to_the_build_ci_made() {
    let dir = scratch("secure-boot-sign");
    let (keys, helper) = test_key_folder(&dir);
    let (ci, local, unsigned) = trees(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();

    let signed = sign_tree(&local, &ci, &signer, &ca).unwrap();

    let paths: Vec<&str> = signed.iter().map(|program| program.path).collect();
    assert_eq!(paths, SIGNED_BOOT_FILES);
    assert!(signed.iter().all(|program| program.signer == "Dukovo Secure Boot test signing"));
    assert_eq!(calls(&dir), ["sign 1001 94"; 4]);
    let ca = Certificate::parse(&ca).unwrap();
    for (path, unsigned) in SIGNED_BOOT_FILES.iter().zip(&unsigned) {
        let file = std::fs::read(local.join(path)).unwrap();
        let verified = pe::verify(&file, std::slice::from_ref(&ca)).unwrap();
        assert_eq!(verified.index, 0, "{path}: the test signature is gone");
        assert_eq!(pe::signatures(&file).unwrap().len(), 1);
        assert_eq!(pe::strip(&file).unwrap(), *unsigned, "{path}");
        let mode = std::fs::metadata(local.join(path)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
    }
    assert!(!local.join("startup/.dukovo.efi.signing").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_yubikeys_signature_takes_the_place_of_the_test_signature() {
    let dir = scratch("secure-boot-sign-replaces");
    let (keys, signing, ca_key) = ceremony_folder(&dir);
    let helper = fake_helper(&dir, &signing, &ca_key, "PEM");
    let (ci, local, _) = trees(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    let before = std::fs::read(local.join("startup/dukovo.efi")).unwrap();

    let signed = sign_tree(&local, &ci, &signer, &ca).unwrap();

    assert!(
        signed.iter().all(|program| program.signer == "Dukovo Secure Boot signing (YubiKey 1001)")
    );
    let after = std::fs::read(local.join("startup/dukovo.efi")).unwrap();
    assert_ne!(after, before);
    assert_eq!(pe::signatures(&after).unwrap().len(), 1);
    pe::verify(&after, &[Certificate::parse(&ca).unwrap()]).unwrap();
    let test_ca = test_ca();
    assert!(pe::verify(&after, &[Certificate::parse(&test_ca).unwrap()]).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_program_that_is_not_the_build_ci_made_stops_the_signing_before_the_yubikey_is_asked() {
    let dir = scratch("secure-boot-sign-differs");
    let (keys, helper) = test_key_folder(&dir);
    let (ci, local, _) = trees(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    let path = local.join("startup/live.efi");
    let mut changed = std::fs::read(&path).unwrap();
    changed[0x200] ^= 1;
    std::fs::write(&path, &changed).unwrap();

    let error = sign_tree(&local, &ci, &signer, &ca).unwrap_err();
    assert!(error.contains("startup/live.efi is not CI's build"), "{error}");
    assert!(error.contains("nothing was signed"), "{error}");
    assert!(calls(&dir).is_empty(), "the YubiKey was asked to sign");
    assert_eq!(std::fs::read(&path).unwrap(), changed);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_symbolic_link_or_a_missing_program_is_refused_where_it_is() {
    let dir = scratch("secure-boot-sign-files");
    let (keys, helper) = test_key_folder(&dir);
    let (ci, local, _) = trees(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    std::fs::remove_file(local.join("startup/memtest")).unwrap();
    let error = sign_tree(&local, &ci, &signer, &ca).unwrap_err();
    assert!(error.contains("startup/memtest"), "{error}");
    std::os::unix::fs::symlink("live.efi", local.join("startup/memtest")).unwrap();
    let error = sign_tree(&local, &ci, &signer, &ca).unwrap_err();
    assert!(error.contains("is not a file"), "{error}");
    assert!(calls(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_yubikey_that_signs_with_another_key_writes_nothing() {
    let dir = scratch("secure-boot-sign-wrong-key");
    let (keys, _) = test_key_folder(&dir);
    let (ci, local, _) = trees(&dir);
    // Slot 94 signs with the CA's key, which is not the key of the
    // certificate in keys/.
    let wrong =
        fake_helper(&dir, &test_keys().join("ca-key.pk8"), &test_keys().join("ca-key.pk8"), "DER");
    let signer = YubiKeySigner::signing(&wrong, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    let before = std::fs::read(local.join("startup/dukovo.efi")).unwrap();
    let error = sign_tree(&local, &ci, &signer, &ca).unwrap_err();
    assert!(error.contains("system/boot/dukovo/boot.efi"), "{error}");
    assert!(error.contains("does not verify"), "{error}");
    assert_eq!(std::fs::read(local.join("startup/dukovo.efi")).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_written_when_the_signatures_do_not_chain_to_the_ca_given() {
    let dir = scratch("secure-boot-sign-other-ca");
    let (keys, helper) = test_key_folder(&dir);
    let (other, _, _) = ceremony_folder(&dir);
    let (ci, local, _) = trees(&dir);
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let other_ca = certificate_file(&other.join("ca.pem")).unwrap();
    let before: Vec<Vec<u8>> =
        SIGNED_BOOT_FILES.iter().map(|path| std::fs::read(local.join(path)).unwrap()).collect();
    let error = sign_tree(&local, &ci, &signer, &other_ca).unwrap_err();
    assert!(error.contains("is not signed by the Secure Boot CA"), "{error}");
    for (path, before) in SIGNED_BOOT_FILES.iter().zip(before) {
        assert_eq!(std::fs::read(local.join(path)).unwrap(), before, "{path}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_medium_takes_only_programs_the_ca_vouches_for() {
    let dir = scratch("secure-boot-medium");
    let (_, helper) = test_key_folder(&dir);
    let (ci, local, _) = trees(&dir);
    tree(&local);
    let release = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    let ca = test_ca();
    // A program signed by the test key: the test CA vouches for it, and
    // the project's CA does not.
    assert_eq!(check_listed(&local, &release, &ca), Ok(4));
    let (production, _, _) = ceremony_folder(&dir);
    let production = certificate_file(&production.join("ca.pem")).unwrap();
    let error = check_listed(&local, &release, &production).unwrap_err();
    assert!(error.contains("system/boot/dukovo/boot.efi is not signed by the Secure Boot CA"));
    // A program with no signature at all.
    std::fs::write(
        local.join("startup/live.efi"),
        pe::strip(&std::fs::read(ci.join("startup/live.efi")).unwrap()).unwrap(),
    )
    .unwrap();
    let error = check_listed(&local, &release, &ca).unwrap_err();
    assert!(error.contains("startup/live.efi is not signed"), "{error}");
    // A release that lists no boot program has none to check.
    let none = Release::of_tree(&dir.join("keys"), about("0.18.0", "0.14.1")).unwrap();
    assert_eq!(check_listed(&local, &none, &ca), Ok(0));
    let _ = helper;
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

    assert_eq!(calls(&dir), ["sign 1001 93"]);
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
    let (ci, local, _) = trees(&dir);
    let path = |p: &Path| p.display().to_string();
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
        "--unsigned-from",
        &path(&ci),
    ]);
    assert_eq!(crate::cli::run(&sign[..4]), 1, "no helper, no keys, no CI tree");
    assert_eq!(crate::cli::run(&sign), 0);
    // The one YubiKey plugged in was named by `list`.
    assert_eq!(calls(&dir)[0], "list  ");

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
    let (ci, local, _) = trees(dir);
    tree(&local);
    let release = Release::of_tree(&local, about("0.18.0", "0.14.1")).unwrap();
    let signed = dir.join("signed");
    Command::new("cp").arg("-a").arg(&local).arg(&signed).status().unwrap();
    let signer = YubiKeySigner::signing(&helper, 1001, &keys).unwrap();
    let ca = certificate_file(&keys.join("ca.pem")).unwrap();
    sign_tree(&signed, &ci, &signer, &ca).unwrap();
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
    for (path, bytes) in &programs {
        let built = std::fs::read(local.join(path)).unwrap();
        assert_eq!(pe::strip(bytes).unwrap(), pe::strip(&built).unwrap(), "{path}");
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
