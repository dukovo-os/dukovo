// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::PathBuf;

use super::*;
use crate::secureboot::fixtures::{self, Carry, certificate, certificate_lists};
use crate::secureboot::vars::fake::{Fake, Wrote};

const NAMES: [&str; 3] =
    ["Windows UEFI CA 2023", "Microsoft UEFI CA 2023", "Microsoft Option ROM UEFI CA 2023"];

/// What a release carries of Microsoft's: the KEK that signs the updates
/// and one update of db for each 2023 authority. Returns the certificates
/// of the authorities and the folder.
fn carried(test: &str, kek: &[u8]) -> (Vec<Vec<u8>>, PathBuf) {
    let dir = fixtures::scratch(test);
    let authorities: Vec<Vec<u8>> = NAMES.iter().map(|name| certificate(name)).collect();
    let updates: Vec<Vec<u8>> = authorities
        .iter()
        .map(|der| fixtures::payload(Key::Db, &certificate_lists(&[der])))
        .collect();
    let mut files = vec![Carry {
        name: "kek-ca-2011.der",
        bytes: kek,
        kind: "certificate",
        variable: "kek",
        date: None,
    }];
    let file_names =
        ["db-windows-uefi-ca-2023.auth", "db-uefi-ca-2023.auth", "db-option-rom-2023.auth"];
    for (name, bytes) in file_names.into_iter().zip(&updates) {
        files.push(Carry { name, bytes, kind: "update", variable: "db", date: Some("2026-06-30") });
    }
    fixtures::carry(&dir, &files);
    (authorities, dir)
}

fn kek_ca() -> Vec<u8> {
    certificate("Microsoft Corporation KEK CA 2011")
}

#[test]
fn it_refuses_without_microsoft_s_kek_and_writes_nothing() {
    let kek = kek_ca();
    let (_, dir) = carried("no-kek", &kek);
    let carried = Carried::read(&dir).unwrap().unwrap();
    let firmware = Fake::user_mode(&[(Key::Kek, certificate_lists(&[fixtures::CA]))]);
    let refusal = plan(&firmware, &carried).unwrap_err();
    assert!(refusal.contains("KEK does not hold Microsoft Corporation KEK CA 2011"), "{refusal}");
    assert!(refusal.contains("Nothing was changed"));
    assert!(firmware.wrote.is_empty());
}

#[test]
fn a_certificate_of_that_name_with_other_bytes_is_no_kek_of_microsoft_s() {
    let kek = kek_ca();
    let (_, dir) = carried("other-bytes", &kek);
    let carried = Carried::read(&dir).unwrap().unwrap();
    let imposter = certificate_lists(&[&kek_ca()]);
    let firmware = Fake::user_mode(&[(Key::Kek, imposter)]);
    assert!(plan(&firmware, &carried).unwrap_err().contains("KEK does not hold"));
}

#[test]
fn it_adds_each_missing_authority_in_order_and_reads_db_back() {
    let kek = kek_ca();
    let (authorities, dir) = carried("adds", &kek);
    let carried = Carried::read(&dir).unwrap().unwrap();
    let existing = certificate("Microsoft UEFI CA 2011");
    let mut firmware = Fake::user_mode(&[
        (Key::Kek, certificate_lists(&[&kek])),
        (Key::Db, certificate_lists(&[&existing])),
    ]);
    let plan = plan(&firmware, &carried).unwrap();
    let described = plan.describe();
    for name in NAMES {
        assert!(described.contains(&format!("  {name}\n")), "{described}");
    }
    assert!(described.contains("https://example.test/secureboot_objects at commit 0123456789ab"));
    let mut said = Vec::new();
    apply(&mut firmware, &plan, &mut |line| said.push(line.to_string())).unwrap();
    assert_eq!(said, NAMES.map(|name| format!("Added to db: {name}")));
    assert_eq!(firmware.wrote, vec![Wrote { key: Key::Db, append: true }; 3]);
    let held = vars::entries(&firmware.read(Key::Db).unwrap().unwrap()).unwrap();
    let data: Vec<&[u8]> = held.iter().map(|entry| entry.data.as_slice()).collect();
    let mut expected: Vec<&[u8]> = vec![&existing];
    expected.extend(authorities.iter().map(Vec::as_slice));
    assert_eq!(data, expected);
}

#[test]
fn what_db_holds_already_is_left_out_and_all_of_it_is_nothing_to_do() {
    let kek = kek_ca();
    let (authorities, dir) = carried("held", &kek);
    let carried = Carried::read(&dir).unwrap().unwrap();
    let some = certificate_lists(&[&authorities[1]]);
    let firmware = Fake::user_mode(&[(Key::Kek, certificate_lists(&[&kek])), (Key::Db, some)]);
    let steps = plan(&firmware, &carried).unwrap().steps;
    let adds: Vec<&str> =
        steps.iter().flat_map(|step| step.adds.iter().map(String::as_str)).collect();
    assert_eq!(adds, [NAMES[0], NAMES[2]]);
    let all = certificate_lists(&authorities.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let firmware = Fake::user_mode(&[(Key::Kek, certificate_lists(&[&kek])), (Key::Db, all)]);
    assert!(plan(&firmware, &carried).unwrap().steps.is_empty());
}

#[test]
fn a_file_that_changed_since_the_release_was_written_is_refused_by_name() {
    let kek = kek_ca();
    let (_, dir) = carried("changed", &kek);
    std::fs::write(dir.join("microsoft/db-uefi-ca-2023.auth"), b"changed").unwrap();
    let carried = Carried::read(&dir).unwrap().unwrap();
    let firmware = Fake::user_mode(&[(Key::Kek, certificate_lists(&[&kek]))]);
    let refusal = plan(&firmware, &carried).unwrap_err();
    assert!(
        refusal.contains("db-uefi-ca-2023.auth is not the file the manifest lists"),
        "{refusal}"
    );
}

#[test]
fn a_firmware_without_secure_boot_is_refused() {
    let kek = kek_ca();
    let (_, dir) = carried("unsupported", &kek);
    let carried = Carried::read(&dir).unwrap().unwrap();
    assert!(plan(&Fake::default(), &carried).unwrap_err().contains("no Secure Boot"));
}
