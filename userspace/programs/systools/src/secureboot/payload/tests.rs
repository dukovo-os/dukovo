// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::secureboot::fixtures::{self, certificate, certificate_lists, hash_list};
use crate::secureboot::vars::Key;

#[test]
fn a_signed_write_gives_its_lists_entries_and_the_day_of_its_time() {
    let der = certificate("Microsoft UEFI CA 2023");
    let lists = certificate_lists(&[&der]);
    let payload = Payload::parse("db.auth", fixtures::payload(Key::Db, &lists), None).unwrap();
    assert_eq!(payload.lists(), lists);
    assert_eq!(payload.date, "2026-09-09");
    assert_eq!(certificate_names(&payload.entries), ["Microsoft UEFI CA 2023"]);
    assert_eq!(payload.bytes().len(), 16 + 24 + lists.len());
}

#[test]
fn the_manifest_s_date_wins_over_the_fixed_time_in_microsoft_s_files() {
    let bytes = fixtures::payload(Key::Dbx, &hash_list(&[1]));
    let payload = Payload::parse("dbx.auth", bytes, Some("2026-01-02".into())).unwrap();
    assert_eq!(payload.date, "2026-01-02");
}

#[test]
fn what_is_no_signed_write_is_refused_in_words() {
    let good = fixtures::payload(Key::Dbx, &hash_list(&[1]));
    let short = Payload::parse("a", good[..10].to_vec(), None).unwrap_err();
    assert!(short.contains("shorter than a signature's header"), "{short}");
    let mut other_type = good.clone();
    other_type[16 + 6] = 0;
    assert!(Payload::parse("a", other_type, None).unwrap_err().contains("not an EFI_GUID"));
    let mut long = good.clone();
    long[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Payload::parse("a", long, None).unwrap_err().contains("runs past the file's end"));
    let nothing = fixtures::payload(Key::Dbx, &[]);
    assert!(Payload::parse("a", nothing, None).unwrap_err().contains("no signature lists"));
    let mut cut = good;
    cut.truncate(cut.len() - 1);
    assert!(Payload::parse("a", cut, None).unwrap_err().contains("do not read"));
}

#[test]
fn entries_are_the_same_by_kind_and_data_whoever_added_them() {
    let a = vars::Signature { kind: CERT_X509, owner: fixtures::OWNER, data: vec![1] };
    let b =
        vars::Signature { kind: CERT_X509, owner: authenticode::esl::Guid([0; 16]), data: vec![1] };
    let c = vars::Signature {
        kind: authenticode::esl::CERT_SHA256,
        owner: fixtures::OWNER,
        data: vec![1],
    };
    assert!(same(&a, &b) && !same(&a, &c));
}

#[test]
fn a_certificate_that_does_not_read_has_no_name_to_show() {
    assert_eq!(certificate_name(b"junk"), "a certificate with no readable name");
}
