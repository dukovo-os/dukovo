// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of `secureboot` build on: certificates named as
//! Microsoft's are, signed writes and signature lists, programs signed
//! with the test key (`tools/test-keys/secure-boot/`) as `ob` signs a
//! test build, and a folder of carried files with its manifest.

use std::path::{Path, PathBuf};

use authenticode::auth2::{self, KEY_VARIABLE, Time, Write};
use authenticode::esl::{self, CERT_SHA256, CERT_X509, Entry, Guid};
use authenticode::key::KeyFile;
use authenticode::{pe, pkcs7};
use rcgen::{CertificateParams, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use startup_image::pe::{test_stub, with_sections};

use super::vars::Key;
use crate::sysupdate::esp_slot::sha256_of;

/// The test CA, which Dukovo's test images enroll.
pub const CA: &[u8] = include_bytes!("../../../../../tools/test-keys/secure-boot/ca.der");

const SIGNING: &[u8] = include_bytes!("../../../../../tools/test-keys/secure-boot/signing.der");
const SIGNING_KEY: &[u8] =
    include_bytes!("../../../../../tools/test-keys/secure-boot/signing-key.pk8");

/// An owner GUID for entries the tests add.
pub const OWNER: Guid = Guid([7; 16]);

/// A self-signed certificate whose common name is `name`.
pub fn certificate(name: &str) -> Vec<u8> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap();
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params.self_signed(&key).unwrap().der().to_vec()
}

/// One signature list for each certificate of `certificates`.
pub fn certificate_lists(certificates: &[&[u8]]) -> Vec<u8> {
    certificates
        .iter()
        .flat_map(|der| esl::write(CERT_X509, &[Entry { owner: OWNER, data: der }]).unwrap())
        .collect()
}

/// A signature list of the hashes whose first byte is each of `seeds`.
pub fn hash_list(seeds: &[u8]) -> Vec<u8> {
    let hashes: Vec<[u8; 32]> = seeds.iter().map(|&seed| [seed; 32]).collect();
    let entries: Vec<Entry<'_>> =
        hashes.iter().map(|hash| Entry { owner: OWNER, data: hash }).collect();
    esl::write(CERT_SHA256, &entries).unwrap()
}

/// The signed write of `lists` to `key`, with no signature, as a file
/// holds it, made on 2026-09-09.
pub fn payload(key: Key, lists: &[u8]) -> Vec<u8> {
    payload_on(key, lists, (2026, 9, 9))
}

/// As [`payload`], made on `(year, month, day)`.
pub fn payload_on(key: Key, lists: &[u8], (year, month, day): (u16, u8, u8)) -> Vec<u8> {
    let write = Write {
        name: key.name(),
        vendor: key.vendor(),
        attributes: KEY_VARIABLE | auth2::APPEND_WRITE,
        time: Time { year, month, day, hour: 0, minute: 0, second: 0 },
        data: lists,
    };
    auth2::unsigned(&write)
}

/// The test key, which the test CA certified.
pub fn signing_key() -> KeyFile {
    KeyFile::new(SIGNING_KEY, SIGNING.to_vec()).unwrap()
}

/// A program no other `seed` makes: the test stub with a section named for
/// `seed`, unsigned.
pub fn program(seed: u8) -> Vec<u8> {
    let body = [seed; 16];
    with_sections(&test_stub(), &[(".seed", &body)]).unwrap()
}

/// `image` signed by the test key.
pub fn signed(image: &[u8]) -> Vec<u8> {
    let hash = pe::image_hash(image).unwrap();
    let signature = pkcs7::authenticode(&hash, &signing_key(), &[CA]).unwrap();
    pe::add_signature(image, &signature).unwrap()
}

/// A folder of the test's own, empty.
pub fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("secureboot-{test}-{}", std::process::id()));
    // A folder of this name is only there if a run of the same process id
    // died part way.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A file of the manifest: its name, its bytes, and what it is.
pub struct Carry<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub kind: &'a str,
    pub variable: &'a str,
    pub date: Option<&'a str>,
}

/// Writes `files` as `microsoft/` of `dir`, with the manifest that lists them.
pub fn carry(dir: &Path, files: &[Carry<'_>]) {
    let microsoft = dir.join("microsoft");
    std::fs::create_dir_all(&microsoft).unwrap();
    let mut listed = Vec::new();
    for file in files {
        std::fs::write(microsoft.join(file.name), file.bytes).unwrap();
        listed.push(serde_json::json!({
            "name": file.name,
            "sha256": sha256_of(file.bytes),
            "kind": file.kind,
            "variable": file.variable,
            "date": file.date,
        }));
    }
    let manifest = serde_json::json!({
        "format": 1,
        "source": "https://example.test/secureboot_objects",
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "files": listed,
    });
    std::fs::write(microsoft.join("manifest.json"), manifest.to_string()).unwrap();
}
