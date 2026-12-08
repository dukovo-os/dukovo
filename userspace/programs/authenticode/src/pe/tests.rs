// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::process::Command;

use startup_image::pe::{test_stub, with_sections};

use super::*;
use crate::Signer;
use crate::fixtures::{self, CA, SIGNING};
use crate::pkcs7::authenticode;

/// A startup image as `ob` makes one: the test stub with sections added.
fn startup_image() -> Vec<u8> {
    let sections: [(&str, &[u8]); 2] =
        [(".about", b"format=1\nkind=slot\nversion=1.2.0\n"), (".flags", b"quiet")];
    with_sections(&test_stub(), &sections).unwrap()
}

/// `image` signed by `signer`, the CA carried beside it.
fn signed(image: &[u8], signer: &dyn Signer) -> Vec<u8> {
    let content_info = authenticode(&image_hash(image).unwrap(), signer, &[CA]).unwrap();
    add_signature(image, &content_info).unwrap()
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// The offsets of the checksum and of the certificate table's entry in
/// the test stub.
const CHECKSUM: usize = 0x58 + 64;
const ENTRY: usize = 0x58 + 112 + 4 * 8;

#[test]
fn the_hash_is_of_the_file_less_its_checksum_and_certificate_entry() {
    for image in [test_stub(), startup_image()] {
        let mut less = image.clone();
        less.drain(ENTRY..ENTRY + 8);
        less.drain(CHECKSUM..CHECKSUM + 4);
        assert_eq!(
            image_hash(&image).unwrap()[..],
            ring::digest::digest(&ring::digest::SHA256, &less).as_ref()[..]
        );
    }
}

#[test]
fn a_signed_file_keeps_its_hash_verifies_and_strips_back_to_the_unsigned_file() {
    let image = startup_image();
    let signed = signed(&image, &fixtures::signing());
    assert_eq!(signed.len() % 8, 0);
    assert_eq!(image_hash(&signed), image_hash(&image));
    assert_eq!(signatures(&signed).unwrap().len(), 1);
    let ca = Certificate::parse(CA).unwrap();
    assert_eq!(
        verify(&signed, &[ca]),
        Ok(Verified {
            index: 0,
            signer: Some("Dukovo Secure Boot test signing".into()),
            anchor: Some("Dukovo Secure Boot test CA".into()),
        })
    );
    assert_eq!(strip(&signed).unwrap(), image);
    assert_eq!(strip(&image).unwrap(), image, "an unsigned file is left as it is");
    assert!(verify(&image, &[Certificate::parse(CA).unwrap()]).is_err());
}

#[test]
fn a_second_signature_goes_beside_the_first() {
    let image = startup_image();
    let twice = signed(&signed(&image, &fixtures::signing()), &fixtures::ca());
    assert_eq!(signatures(&twice).unwrap().len(), 2);
    assert_eq!(image_hash(&twice), image_hash(&image));
    // Trusting the signing key's own certificate finds the first.
    let signing = Certificate::parse(SIGNING).unwrap();
    assert_eq!(verify(&twice, &[signing]).unwrap().index, 0);
    assert!(verify(&twice, &[]).is_err());
    assert_eq!(strip(&twice).unwrap(), image);
}

#[test]
fn a_changed_byte_of_a_section_fails_the_check() {
    let image = startup_image();
    let mut signed = signed(&image, &fixtures::signing());
    signed[0x400 + 5] ^= 1;
    let ca = Certificate::parse(CA).unwrap();
    assert_eq!(
        verify(&signed, &[ca]),
        Err(Error::NotVerified("no signature of the program by a trusted key"))
    );
}

#[test]
fn files_this_crate_does_not_sign_are_refused() {
    let image = startup_image();
    let mut odd = image.clone();
    odd.push(0);
    assert_eq!(
        image_hash(&odd).unwrap_err(),
        Error::Image("its length before the certificate table is not a multiple of 8")
    );
    let mut after = signed(&image, &fixtures::signing());
    after.extend_from_slice(&[0; 8]);
    assert_eq!(
        image_hash(&after).unwrap_err(),
        Error::Image("its certificate table is not at the file's end")
    );
    let mut gap = test_stub();
    let table = 0x40 + 4 + 20 + 240;
    put32(&mut gap, table + 20, 0x408);
    gap.extend_from_slice(&[0; 8]);
    assert_eq!(
        image_hash(&gap).unwrap_err(),
        Error::Image("its sections' data do not follow the headers and each other")
    );
    let mut half = test_stub();
    put32(&mut half, ENTRY, 0x600);
    assert_eq!(
        image_hash(&half).unwrap_err(),
        Error::Image("its certificate table has an offset or a size, not both")
    );
    let mut short = signed(&image, &fixtures::signing());
    let at = image.len();
    put32(&mut short, at, 0x10_0000);
    assert_eq!(
        signatures(&short).unwrap_err(),
        Error::Image("an entry of its certificate table runs past the table")
    );
    let mut few = test_stub();
    put32(&mut few, 0x58 + 108, 4);
    assert_eq!(image_hash(&few).unwrap_err(), Error::Image("it has no certificate table entry"));
}

#[test]
fn any_damage_to_a_signed_file_is_an_error_never_a_panic() {
    let signed = signed(&startup_image(), &fixtures::signing());
    let ca = Certificate::parse(CA).unwrap();
    for end in (0..signed.len()).step_by(7) {
        let _ = verify(&signed[..end], std::slice::from_ref(&ca));
    }
    for at in (0..signed.len()).step_by(3) {
        let mut changed = signed.clone();
        changed[at] ^= 0x80;
        let _ = verify(&changed, std::slice::from_ref(&ca));
    }
}

/// Runs `command`, and says whether it succeeded, with its output for a
/// failure's message.
fn run(command: &mut Command) -> (bool, String) {
    let output = command.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

#[test]
fn sbverify_and_osslsigncode_take_the_signature_and_refuse_a_change() {
    let dir = fixtures::scratch("tools");
    let signed = signed(&startup_image(), &fixtures::signing());
    let mut changed = signed.clone();
    changed[0x400 + 5] ^= 1;
    std::fs::write(dir.join("signed.efi"), &signed).unwrap();
    std::fs::write(dir.join("changed.efi"), &changed).unwrap();
    let ca = fixtures::folder().join("ca.pem");
    if fixtures::tool("sbverify") {
        for (file, good) in [("signed.efi", true), ("changed.efi", false)] {
            let (ok, text) =
                run(Command::new("sbverify").arg("--cert").arg(&ca).arg(dir.join(file)));
            assert_eq!(ok, good, "sbverify {file}: {text}");
        }
    }
    if fixtures::tool("osslsigncode") {
        for (file, good) in [("signed.efi", true), ("changed.efi", false)] {
            let (ok, text) = run(Command::new("osslsigncode")
                .args(["verify", "-CAfile"])
                .arg(&ca)
                .arg("-in")
                .arg(dir.join(file)));
            assert_eq!(ok, good, "osslsigncode {file}: {text}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
