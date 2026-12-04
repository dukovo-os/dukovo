// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use authenticode::Signer;

use super::*;
use crate::secureboot::fixtures;
use crate::secureboot::keys::Role;
use crate::secureboot::owner_fixtures::{dukovo_partition, owner_key};
use crate::sysupdate::esp_slot::fake::Fake;

fn boxed(partitions: Vec<Fake>) -> Vec<Box<dyn Partition>> {
    partitions.into_iter().map(|one| Box::new(one) as Box<dyn Partition>).collect()
}

fn files_of(partition: &dyn Partition, path: &str) -> Vec<u8> {
    partition.read(path, usize::MAX - 1).unwrap().unwrap()
}

fn sign_all(partitions: &mut [Box<dyn Partition>], say: &mut Vec<String>) -> Result<(), String> {
    run(partitions, &owner_key(Role::Db), &mut |line| say.push(line.to_string()))
}

#[test]
fn the_survey_finds_what_the_owner_signs_and_leaves_windows_out() {
    let db = owner_key(Role::Db);
    let mut partition = dukovo_partition("vda1");
    partition.write("EFI/Dukovo/b/memtest.efi", &fixtures::program(3)).unwrap();
    let partitions = boxed(vec![partition]);
    let found = survey(&partitions, db.certificate()).unwrap();
    let paths: Vec<&str> = found.iter().map(|one| one.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "EFI/Dukovo/boot.efi",
            "EFI/BOOT/BOOTX64.EFI",
            "EFI/Dukovo/a/startup.efi",
            "EFI/Dukovo/b/memtest.efi"
        ]
    );
    assert!(found.iter().all(|one| one.state == State::Unsigned));
}

#[test]
fn a_program_gets_the_owners_signature_beside_dukovos_and_both_verify() {
    let mut partitions = boxed(vec![dukovo_partition("vda1")]);
    let before = files_of(partitions[0].as_ref(), "EFI/Dukovo/a/startup.efi");
    let mut said = Vec::new();
    sign_all(&mut partitions, &mut said).unwrap();

    let after = files_of(partitions[0].as_ref(), "EFI/Dukovo/a/startup.efi");
    assert_eq!(pe::signatures(&after).unwrap().len(), 2);
    assert_eq!(pe::strip(&after).unwrap(), pe::strip(&before).unwrap());
    let owner = owner_key(Role::Db);
    pe::verify(&after, &[Certificate::parse(owner.certificate()).unwrap()]).unwrap();
    pe::verify(&after, &[Certificate::parse(fixtures::CA).unwrap()]).unwrap();
    assert_eq!(pe::signatures(&before).unwrap().len(), 1, "what was read is untouched");
    assert!(said.contains(&String::from("vda1: EFI/Dukovo/a/startup.efi: signed")), "{said:?}");
}

#[test]
fn dukovos_boot_manager_is_signed_at_the_fallback_path_too() {
    let mut partitions = boxed(vec![dukovo_partition("vda1")]);
    sign_all(&mut partitions, &mut Vec::new()).unwrap();
    let owner = owner_key(Role::Db);
    for path in ["EFI/Dukovo/boot.efi", "EFI/BOOT/BOOTX64.EFI"] {
        let image = files_of(partitions[0].as_ref(), path);
        pe::verify(&image, &[Certificate::parse(owner.certificate()).unwrap()]).unwrap();
    }
}

#[test]
fn another_loader_at_the_fallback_path_and_windows_are_left_alone_and_named() {
    let mut partition = dukovo_partition("vda1");
    let grub = fixtures::program(5);
    partition.write("EFI/BOOT/BOOTX64.EFI", &grub).unwrap();
    let mut partitions = boxed(vec![partition]);
    let mut said = Vec::new();
    sign_all(&mut partitions, &mut said).unwrap();

    assert_eq!(files_of(partitions[0].as_ref(), "EFI/BOOT/BOOTX64.EFI"), grub);
    assert_eq!(
        files_of(partitions[0].as_ref(), "EFI/Microsoft/Boot/bootmgfw.efi"),
        fixtures::program(9)
    );
    let named = said.iter().find(|line| line.contains("BOOTX64.EFI")).unwrap();
    assert!(named.contains("left alone") && named.contains("not Dukovo's boot manager"), "{named}");
    assert!(said.iter().all(|line| !line.contains("bootmgfw")), "{said:?}");
}

#[test]
fn a_program_no_signature_covers_is_named_the_rest_are_signed_and_sign_fails() {
    let mut partition = dukovo_partition("vda1");
    partition.write("EFI/Dukovo/a/startup.efi", b"not a program").unwrap();
    let mut partitions = boxed(vec![partition]);
    let db = owner_key(Role::Db);
    assert_eq!(unsigned(&partitions, db.certificate()).unwrap().len(), 3);
    let mut said = Vec::new();
    let why = sign_all(&mut partitions, &mut said).unwrap_err();
    assert!(why.starts_with("vda1: EFI/Dukovo/a/startup.efi cannot be signed"), "{why}");
    let named = said.iter().find(|line| line.contains("startup.efi")).unwrap();
    assert!(named.contains("cannot be signed: not a program a signature covers"), "{named}");
    let trusted = [Certificate::parse(db.certificate()).unwrap()];
    for path in ["EFI/Dukovo/boot.efi", "EFI/BOOT/BOOTX64.EFI"] {
        assert!(pe::verify(&files_of(partitions[0].as_ref(), path), &trusted).is_ok(), "{path}");
    }
    assert_eq!(
        unsigned(&partitions, db.certificate()).unwrap(),
        ["vda1: EFI/Dukovo/a/startup.efi"]
    );
}

#[test]
fn a_fallback_path_with_no_boot_manager_beside_it_is_left_alone() {
    let mut partition = dukovo_partition("vda1");
    partition.remove_file("EFI/Dukovo/boot.efi").unwrap();
    let partitions = boxed(vec![partition]);
    let found = survey(&partitions, owner_key(Role::Db).certificate()).unwrap();
    let fallback = found.iter().find(|one| one.path == FALLBACK).unwrap();
    assert!(matches!(fallback.state, State::Left(_)));
}

#[test]
fn what_is_signed_already_is_skipped_and_signing_again_changes_nothing() {
    let mut partitions = boxed(vec![dukovo_partition("vda1")]);
    sign_all(&mut partitions, &mut Vec::new()).unwrap();
    let once = files_of(partitions[0].as_ref(), "EFI/Dukovo/boot.efi");
    let mut said = Vec::new();
    sign_all(&mut partitions, &mut said).unwrap();
    assert_eq!(files_of(partitions[0].as_ref(), "EFI/Dukovo/boot.efi"), once);
    assert_eq!(pe::signatures(&once).unwrap().len(), 2);
    assert!(said.iter().all(|line| line.ends_with(": already signed")), "{said:?}");
    assert_eq!(said.len(), 3);
}

/// A partition in memory holding what `partition` does.
fn copy_of(partition: &dyn Partition) -> Fake {
    let mut copy = Fake::new(partition.name());
    for path in programs::paths() {
        if let Some(bytes) = partition.read(&path, usize::MAX - 1).unwrap() {
            copy.write(&path, &bytes).unwrap();
        }
    }
    copy
}

#[test]
fn a_file_is_written_beside_the_old_under_a_name_that_ends_in_new_and_nothing_of_it_stays() {
    assert_eq!(temp_name("EFI/Dukovo/a/startup.efi"), "EFI/Dukovo/a/startup.NEW");
    assert_eq!(temp_name("EFI/BOOT/BOOTX64.EFI"), "EFI/BOOT/BOOTX64.NEW");
    assert_eq!(temp_name("boot/rescue/startup/memtest"), "boot/rescue/startup/memtest.NEW");
    assert_eq!(temp_name("live.efi"), "live.NEW");
    let mut partitions = boxed(vec![dukovo_partition("vda1")]);
    sign_all(&mut partitions, &mut Vec::new()).unwrap();
    for path in programs::paths() {
        assert!(partitions[0].read(&temp_name(&path), 1).unwrap().is_none(), "{path}");
    }
}

#[test]
fn a_stop_names_what_was_signed_before_it_and_a_second_run_completes_it() {
    let mut cut = dukovo_partition("vdb1");
    cut.read_only = true;
    let mut partitions = boxed(vec![dukovo_partition("vda1"), cut]);
    let why = sign_all(&mut partitions, &mut Vec::new()).unwrap_err();
    assert!(why.contains("vdb1: EFI/Dukovo/boot.NEW"), "{why}");
    assert!(why.contains("Signed before it: vda1: EFI/Dukovo/boot.efi"), "{why}");
    assert!(why.contains("vda1: EFI/Dukovo/a/startup.efi"), "{why}");
    assert!(why.contains("`secureboot sign` again completes"), "{why}");

    let mut again = boxed(vec![copy_of(partitions[0].as_ref()), dukovo_partition("vdb1")]);
    let mut said = Vec::new();
    sign_all(&mut again, &mut said).unwrap();
    assert!(said.contains(&String::from("vda1: EFI/Dukovo/boot.efi: already signed")), "{said:?}");
    assert!(said.contains(&String::from("vdb1: EFI/Dukovo/boot.efi: signed")), "{said:?}");
}

#[test]
fn a_stop_before_any_file_is_signed_says_so() {
    let mut cut = dukovo_partition("vda1");
    cut.read_only = true;
    let mut partitions = boxed(vec![cut]);
    let why = sign_all(&mut partitions, &mut Vec::new()).unwrap_err();
    assert!(why.contains("Nothing was signed before it."), "{why}");
}

#[test]
fn a_write_that_does_not_read_back_is_refused() {
    let mut partition = dukovo_partition("vda1");
    partition.corrupts = Some(String::from("EFI/Dukovo/boot.NEW"));
    let mut partitions = boxed(vec![partition]);
    let why = sign_all(&mut partitions, &mut Vec::new()).unwrap_err();
    assert!(why.contains("does not read back"), "{why}");
    assert_eq!(
        files_of(partitions[0].as_ref(), "EFI/Dukovo/boot.efi"),
        fixtures::signed(&fixtures::program(1)),
        "the old file stays whole"
    );
}

#[test]
fn a_signature_that_is_not_the_owners_is_refused_after_it_was_written() {
    let partitions = boxed(vec![dukovo_partition("vda1")]);
    let key = owner_key(Role::Db);
    let other = owner_key(Role::Kek);
    let items = plan(&partitions, &key).unwrap();
    let mut partitions = partitions;
    let why = write(&mut partitions, &items, other.certificate(), &mut |_| {}).unwrap_err();
    assert!(why.contains("does not verify against your db key"), "{why}");
}

#[test]
fn no_partition_with_a_program_is_a_refusal_and_unsigned_names_places() {
    let empty = boxed(vec![Fake::new("vda1")]);
    let db = owner_key(Role::Db);
    assert!(survey(&empty, db.certificate()).unwrap_err().contains("no EFI system partition"));
    let partitions = boxed(vec![dukovo_partition("vda1")]);
    let places = unsigned(&partitions, db.certificate()).unwrap();
    assert_eq!(places[0], "vda1: EFI/Dukovo/boot.efi");
    assert_eq!(places.len(), 3);
}

#[test]
fn work_from_another_source_is_written_by_the_same_function() {
    let key = owner_key(Role::Db);
    let held = fixtures::program(4);
    let hash = pe::image_hash(&held).unwrap();
    let signature = pkcs7::authenticode(&hash, &key, &[]).unwrap();
    let bytes = pe::add_signature(&held, &signature).unwrap();
    let mut partitions = boxed(vec![Fake::new("vda1")]);
    let items = [Item {
        partition: 0,
        path: String::from("EFI/Dukovo/boot.efi"),
        work: Work::Write(bytes.clone()),
    }];
    let mut said = Vec::new();
    write(&mut partitions, &items, key.certificate(), &mut |line| said.push(line.to_string()))
        .unwrap();
    assert_eq!(files_of(partitions[0].as_ref(), "EFI/Dukovo/boot.efi"), bytes);
    assert_eq!(said, ["vda1: EFI/Dukovo/boot.efi: signed"]);
}
