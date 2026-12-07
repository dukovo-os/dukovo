// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::process::Command;

use super::*;
use crate::fixtures::{self, CA, SIGNING};

const OWNER: Guid = Guid::from_fields(
    0x96c9_6c7b,
    0xf041,
    0x4575,
    [0x9b, 0x13, 0x5a, 0xb2, 0xe0, 0xf5, 0x28, 0xae],
);

#[test]
fn a_guid_reads_as_its_text_form() {
    assert_eq!(CERT_X509.to_string(), "a5c059a1-94e4-4aa7-87b5-ab155c2bf072");
    assert_eq!(CERT_X509.0[..4], [0xa1, 0x59, 0xc0, 0xa5]);
    assert_eq!(CERT_SHA256.to_string(), "c1c41626-504c-4092-aca9-41f936934328");
}

#[test]
fn lists_are_written_and_read_back() {
    let certificates = [
        write(CERT_X509, &[Entry { owner: OWNER, data: CA }]).unwrap(),
        write(CERT_X509, &[Entry { owner: OWNER, data: SIGNING }]).unwrap(),
    ];
    let hashes = [[1u8; 32], [2; 32], [3; 32]];
    let entries: Vec<Entry<'_>> =
        hashes.iter().map(|hash| Entry { owner: OWNER, data: hash }).collect();
    let hashes_list = write(CERT_SHA256, &entries).unwrap();
    assert_eq!(hashes_list.len(), 28 + 3 * 48);
    let variable = [&certificates[0][..], &certificates[1], &hashes_list].concat();
    let lists = parse(&variable).unwrap();
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[0], List { kind: CERT_X509, entries: vec![Entry { owner: OWNER, data: CA }] });
    assert_eq!(lists[1].entries[0].data, SIGNING);
    assert_eq!(lists[2].kind, CERT_SHA256);
    assert_eq!(lists[2].entries, entries);
    assert_eq!(parse(&[]).unwrap(), []);
}

#[test]
fn lists_whose_sizes_do_not_hold_together_are_refused() {
    let list = write(CERT_X509, &[Entry { owner: OWNER, data: CA }]).unwrap();
    for end in 1..list.len() {
        assert!(parse(&list[..end]).is_err(), "{end} bytes");
    }
    let mut odd = list.clone();
    odd[24..28].copy_from_slice(&100u32.to_le_bytes());
    assert_eq!(
        parse(&odd).unwrap_err(),
        Error::Variable("a list's entries are not whole entries of its size")
    );
    let mut small = list.clone();
    small[16..20].copy_from_slice(&20u32.to_le_bytes());
    assert!(parse(&small).is_err());
    let mut ownerless = list;
    ownerless[24..28].copy_from_slice(&8u32.to_le_bytes());
    assert!(parse(&ownerless).is_err());
    assert_eq!(write(CERT_X509, &[]).unwrap_err(), Error::Variable("a list with no entries"));
    let uneven = [Entry { owner: OWNER, data: CA }, Entry { owner: OWNER, data: SIGNING }];
    assert_eq!(
        write(CERT_X509, &uneven).unwrap_err(),
        Error::Variable("a list's entries differ in size")
    );
}

#[test]
fn a_certificate_s_list_is_what_cert_to_efi_sig_list_writes() {
    if !fixtures::tool("cert-to-efi-sig-list") {
        return;
    }
    let dir = fixtures::scratch("esl");
    let out = dir.join("ca.esl");
    let status = Command::new("cert-to-efi-sig-list")
        .args(["-g", &OWNER.to_string()])
        .arg(fixtures::folder().join("ca.pem"))
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    let theirs = std::fs::read(&out).unwrap();
    assert_eq!(write(CERT_X509, &[Entry { owner: OWNER, data: CA }]).unwrap(), theirs);
    std::fs::remove_dir_all(&dir).unwrap();
}
