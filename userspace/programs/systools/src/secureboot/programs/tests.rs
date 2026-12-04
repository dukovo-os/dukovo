// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::secureboot::fixtures;
use crate::sysupdate::esp_slot::fake::Fake;

#[test]
fn each_path_the_firmware_starts_is_read_and_the_others_are_left() {
    let mut disk = Fake::new("vda1");
    let program = fixtures::program(1);
    for path in [
        "EFI/Dukovo/boot.efi",
        "EFI/BOOT/BOOTX64.EFI",
        "EFI/Dukovo/a/startup.efi",
        "EFI/Dukovo/a/memtest.efi",
        "EFI/Dukovo/b/startup.efi",
        "boot/rescue/startup/live.efi",
        "boot/rescue/startup/memtest",
        "boot/rescue.old/startup/live.efi",
        "EFI/Microsoft/Boot/bootmgfw.efi",
        "EFI/Dukovo/a/archive",
        "EFI/Dukovo/start.env",
    ] {
        disk.write(path, &program).unwrap();
    }
    let places: Vec<String> =
        on_partition(&disk).unwrap().into_iter().map(|found| found.place).collect();
    assert_eq!(
        places,
        [
            "vda1: EFI/Dukovo/boot.efi",
            "vda1: EFI/BOOT/BOOTX64.EFI",
            "vda1: EFI/Dukovo/a/startup.efi",
            "vda1: EFI/Dukovo/a/memtest.efi",
            "vda1: EFI/Dukovo/b/startup.efi",
            "vda1: boot/rescue/startup/live.efi",
            "vda1: boot/rescue/startup/memtest",
            "vda1: boot/rescue.old/startup/live.efi",
            "vda1: EFI/Microsoft/Boot/bootmgfw.efi",
        ]
    );
}

#[test]
fn a_partition_with_none_of_them_has_no_programs() {
    assert!(on_partition(&Fake::new("vda1")).unwrap().is_empty());
}

#[test]
fn the_efi_system_partitions_are_found_by_type_on_every_disk() {
    let devices: Vec<(String, bool)> =
        [("vda", false), ("vda1", true), ("vda2", true), ("vdb", false), ("vdb1", true)]
            .into_iter()
            .map(|(name, partition)| (name.to_string(), partition))
            .collect();
    let kind = |name: &str| match name {
        "vda1" => Some("C12A7328-F81F-11D2-BA4B-00A0C93EC93B".to_string()),
        "vdb1" => Some("0xef".to_string()),
        "vda2" => Some("0fc63daf-8483-4772-8e79-3d69d8477de4".to_string()),
        _ => None,
    };
    assert_eq!(efi_partitions(&devices, kind), ["vda1", "vdb1"]);
}

#[test]
fn signers_are_named_only_for_signatures_that_vouch_for_the_program() {
    let image = fixtures::program(1);
    assert_eq!(signers(&image).unwrap(), Vec::<String>::new());
    let signed = fixtures::signed(&image);
    assert_eq!(signers(&signed).unwrap(), ["Dukovo Secure Boot test signing"]);
    // A byte changed in a section no longer matches the hash the
    // signature covers.
    let mut changed = signed;
    let at = changed.windows(16).position(|window| window == [1u8; 16]).unwrap();
    changed[at] = 2;
    assert!(signers(&changed).unwrap().is_empty());
    assert!(signers(b"not a program").is_err());
}
