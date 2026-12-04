// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use authenticode::{esl, pe, pkcs7};

use super::*;
use crate::secureboot::fixtures::{self, Carry, certificate_lists, hash_list};
use crate::secureboot::programs::on_partition;
use crate::secureboot::vars::fake::{Fake, Wrote};
use crate::sysupdate::esp_slot::{Partition, fake::Fake as Disk};

/// A partition that holds the boot manager and a slot's startup image,
/// both signed by the test key, and the Windows Boot Manager, unsigned.
fn partition() -> Disk {
    let mut disk = Disk::new("vda1");
    for (path, seed) in [
        ("EFI/Dukovo/boot.efi", 1),
        ("EFI/BOOT/BOOTX64.EFI", 1),
        ("EFI/Dukovo/a/startup.efi", 2),
        ("boot/rescue/startup/live.efi", 3),
    ] {
        disk.write(path, &fixtures::signed(&fixtures::program(seed))).unwrap();
    }
    disk.write("EFI/Microsoft/Boot/bootmgfw.efi", &fixtures::program(4)).unwrap();
    disk
}

fn hash_of(seed: u8) -> [u8; 32] {
    pe::image_hash(&fixtures::program(seed)).unwrap()
}

/// A list of the hashes `hashes`, read as a file is.
fn list_of(hashes: &[[u8; 32]]) -> Payload {
    let entries: Vec<esl::Entry<'_>> =
        hashes.iter().map(|hash| esl::Entry { owner: fixtures::OWNER, data: hash }).collect();
    let lists = esl::write(CERT_SHA256, &entries).unwrap();
    Payload::parse("dbx-test.auth", fixtures::payload(Key::Dbx, &lists), None).unwrap()
}

#[test]
fn a_list_that_names_a_boot_program_is_refused_and_says_which() {
    let programs = on_partition(&partition()).unwrap();
    let firmware = Fake::user_mode(&[(Key::Dbx, hash_list(&[200]))]);
    let list = list_of(&[hash_of(2), [9; 32]]);
    let refusal = plan(&firmware, &list, &programs).unwrap_err();
    assert!(
        refusal.contains("vda1: EFI/Dukovo/a/startup.efi: its hash is in the list"),
        "{refusal}"
    );
    assert!(refusal.contains("Nothing was changed"), "{refusal}");
    assert!(!refusal.contains("boot.efi:"), "{refusal}");
    assert!(firmware.wrote.is_empty());
}

#[test]
fn the_windows_boot_manager_and_rescue_are_checked_too() {
    let programs = on_partition(&partition()).unwrap();
    let firmware = Fake::user_mode(&[]);
    let refusal = plan(&firmware, &list_of(&[hash_of(4), hash_of(3)]), &programs).unwrap_err();
    assert!(refusal.contains("vda1: EFI/Microsoft/Boot/bootmgfw.efi: its hash is in the list"));
    assert!(refusal.contains("vda1: boot/rescue/startup/live.efi: its hash is in the list"));
}

#[test]
fn a_list_that_names_a_signing_certificate_is_refused() {
    let programs = on_partition(&partition()).unwrap();
    let lists = certificate_lists(&[fixtures::CA]);
    let list = Payload::parse("dbx-ca.auth", fixtures::payload(Key::Dbx, &lists), None).unwrap();
    let refusal = plan(&Fake::user_mode(&[]), &list, &programs).unwrap_err();
    assert!(
        refusal.contains("it is signed under Dukovo Secure Boot test CA, which the list revokes"),
        "{refusal}"
    );
    // The unsigned Windows Boot Manager of the fixture is not named.
    assert!(!refusal.contains("bootmgfw"), "{refusal}");
}

#[test]
fn a_list_that_misses_every_program_is_applied_and_reads_back() {
    let programs = on_partition(&partition()).unwrap();
    let mut firmware = Fake::user_mode(&[(Key::Dbx, hash_list(&[200]))]);
    let list = list_of(&[[9; 32], [10; 32], [200; 32]]);
    let plan = plan(&firmware, &list, &programs).unwrap();
    assert_eq!((plan.new_hashes, plan.new_certificates, plan.held_already), (2, 0, 1));
    assert_eq!(plan.checked, 5);
    assert!(plan.describe().contains("adds 2 SHA-256 hashes and 0 certificates to dbx"));
    apply(&mut firmware, &plan).unwrap();
    assert_eq!(firmware.wrote, [Wrote { key: Key::Dbx, append: true }]);
    let held = vars::entries(&firmware.read(Key::Dbx).unwrap().unwrap()).unwrap();
    let data: Vec<u8> = held.iter().map(|entry| entry.data[0]).collect();
    assert_eq!(data, [200, 9, 10]);
}

#[test]
fn a_list_dbx_holds_whole_has_nothing_to_add() {
    let programs = on_partition(&partition()).unwrap();
    let firmware = Fake::user_mode(&[(Key::Dbx, hash_list(&[9, 10]))]);
    let list = list_of(&[[9; 32], [10; 32]]);
    let plan = plan(&firmware, &list, &programs).unwrap();
    assert!(plan.nothing_to_add());
}

#[test]
fn a_refused_signature_is_told_from_a_list_that_did_not_take() {
    let programs = on_partition(&partition()).unwrap();
    let mut firmware = Fake::user_mode(&[]);
    firmware.trusts_signatures = false;
    let list = list_of(&[[9; 32]]);
    let plan = plan(&firmware, &list, &programs).unwrap();
    let why = apply(&mut firmware, &plan).unwrap_err();
    assert!(why.contains("the firmware refused the write of dbx"), "{why}");
}

#[test]
fn a_program_that_is_no_program_stops_the_check() {
    let mut disk = partition();
    disk.write("EFI/Dukovo/b/startup.efi", b"not a program").unwrap();
    let programs = on_partition(&disk).unwrap();
    let refusal = plan(&Fake::user_mode(&[]), &list_of(&[[9; 32]]), &programs).unwrap_err();
    assert!(refusal.starts_with("vda1: EFI/Dukovo/b/startup.efi:"), "{refusal}");
}

#[test]
fn a_firmware_without_secure_boot_has_no_dbx_to_update() {
    let refusal = plan(&Fake::default(), &list_of(&[[9; 32]]), &[]).unwrap_err();
    assert!(refusal.contains("no Secure Boot"), "{refusal}");
}

#[test]
fn the_list_to_apply_is_the_file_named_or_the_newest_carried() {
    use crate::secureboot::{Places, list_to_apply};
    let dir = fixtures::scratch("list-to-apply");
    let older = fixtures::payload_on(Key::Dbx, &hash_list(&[1]), (2010, 3, 6));
    let newer = fixtures::payload_on(Key::Dbx, &hash_list(&[1, 2]), (2010, 3, 6));
    let files = [
        Carry {
            name: "dbx-old.auth",
            bytes: &older,
            kind: "update",
            variable: "dbx",
            date: Some("2026-06-30"),
        },
        Carry {
            name: "dbx-new.auth",
            bytes: &newer,
            kind: "update",
            variable: "dbx",
            date: Some("2026-09-09"),
        },
    ];
    fixtures::carry(&dir, &files);
    let places = Places { carried: dir.clone(), ..Places::system() };
    let chosen = list_to_apply(&[], &places).unwrap();
    assert_eq!((chosen.name.as_str(), chosen.date.as_str()), ("dbx-new.auth", "2026-09-09"));
    let file = dir.join("mine.auth");
    std::fs::write(&file, &older).unwrap();
    let chosen = list_to_apply(&[file.into_os_string()], &places).unwrap();
    assert_eq!((chosen.name.as_str(), chosen.entries.len()), ("mine.auth", 1));
    let missing = list_to_apply(&[dir.join("none").into_os_string()], &places);
    assert!(missing.is_err());
}

#[test]
fn a_list_that_revokes_the_issuer_a_signature_leaves_out_is_refused() {
    // The startup image's signature carries its signer alone, not the CA
    // that issued it, as a signature may.
    let mut disk = Disk::new("vda1");
    let image = fixtures::program(5);
    let hash = pe::image_hash(&image).unwrap();
    let signature = pkcs7::authenticode(&hash, &fixtures::signing_key(), &[]).unwrap();
    disk.write("EFI/Dukovo/a/startup.efi", &pe::add_signature(&image, &signature).unwrap())
        .unwrap();
    let programs = on_partition(&disk).unwrap();
    let lists = certificate_lists(&[fixtures::CA]);
    let list = Payload::parse("dbx-ca.auth", fixtures::payload(Key::Dbx, &lists), None).unwrap();
    let refusal = plan(&Fake::user_mode(&[]), &list, &programs).unwrap_err();
    assert!(
        refusal.contains(
            "vda1: EFI/Dukovo/a/startup.efi: it is signed under Dukovo Secure Boot test CA, \
             which the list revokes"
        ),
        "{refusal}"
    );
}

#[test]
fn a_list_with_entries_the_check_does_not_cover_is_refused() {
    let programs = on_partition(&partition()).unwrap();
    // EFI_CERT_X509_SHA256: the hash of a certificate and a time.
    let kind = esl::Guid::from_fields(
        0x3bd2_a492,
        0x96c0,
        0x4079,
        [0xb4, 0x20, 0xfc, 0xf9, 0x8e, 0xf1, 0x03, 0xed],
    );
    let mut lists =
        esl::write(kind, &[esl::Entry { owner: fixtures::OWNER, data: &[1; 48] }]).unwrap();
    lists.extend(hash_list(&[9]));
    let list = Payload::parse("dbx-x.auth", fixtures::payload(Key::Dbx, &lists), None).unwrap();
    let refusal = plan(&Fake::user_mode(&[]), &list, &programs).unwrap_err();
    assert!(refusal.contains("holds 1 entry of a kind secureboot does not check"), "{refusal}");
    assert!(refusal.contains("Nothing was changed"), "{refusal}");
}
