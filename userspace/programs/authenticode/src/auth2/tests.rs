// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::process::Command;

use super::*;
use crate::esl::{self, CERT_X509, Entry};
use crate::fixtures::{self, CA, SIGNING};

/// Dukovo's owner GUID, which its entries in db carry.
const OWNER: Guid = Guid::from_fields(
    0x96c9_6c7b,
    0xf041,
    0x4575,
    [0x9b, 0x13, 0x5a, 0xb2, 0xe0, 0xf5, 0x28, 0xae],
);

const TIME: Time = Time { year: 2026, month: 12, day: 4, hour: 9, minute: 30, second: 5 };

/// A db with the test signing certificate in it.
fn db() -> Vec<u8> {
    esl::write(CERT_X509, &[Entry { owner: OWNER, data: SIGNING }]).unwrap()
}

fn write(data: &[u8]) -> Write<'_> {
    Write {
        name: "db",
        vendor: IMAGE_SECURITY_DATABASE,
        attributes: KEY_VARIABLE,
        time: TIME,
        data,
    }
}

/// The `EFI_TIME` the test's time is, as the specification lays it out.
const TIME_BYTES: [u8; 16] = [0xea, 0x07, 12, 4, 9, 30, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The certificate's header in a write: its length, revision, type and
/// the PKCS #7 GUID.
fn header(payload: &[u8]) -> (u32, u16, u16, Guid) {
    let at = &payload[16..40];
    let mut guid = [0; 16];
    guid.copy_from_slice(&at[8..24]);
    (
        u32::from_le_bytes([at[0], at[1], at[2], at[3]]),
        u16::from_le_bytes([at[4], at[5]]),
        u16::from_le_bytes([at[6], at[7]]),
        Guid(guid),
    )
}

#[test]
fn the_vendors_are_the_specifications() {
    assert_eq!(GLOBAL_VARIABLE.to_string(), "8be4df61-93ca-11d2-aa0d-00e098032b8c");
    assert_eq!(IMAGE_SECURITY_DATABASE.to_string(), "d719b2cb-3d3a-4596-a3bc-dad00e67656f");
    assert_eq!(CERT_TYPE_PKCS7.to_string(), "4aafd29d-68df-49ee-8aa9-347d375665a7");
    assert_eq!(KEY_VARIABLE, 0x27);
}

#[test]
fn an_unsigned_write_is_the_time_an_empty_certificate_and_the_data() {
    let data = db();
    let payload = unsigned(&write(&data));
    assert_eq!(payload[..16], TIME_BYTES);
    assert_eq!(header(&payload), (24, 0x0200, 0x0ef1, CERT_TYPE_PKCS7));
    assert_eq!(payload[40..], data[..]);
}

#[test]
fn the_signed_message_is_the_name_vendor_attributes_time_and_data() {
    let data = [7, 8, 9];
    let message = write(&data).message();
    let mut expected = vec![b'd', 0, b'b', 0];
    expected.extend_from_slice(&IMAGE_SECURITY_DATABASE.0);
    expected.extend_from_slice(&[0x27, 0, 0, 0]);
    expected.extend_from_slice(&TIME_BYTES);
    expected.extend_from_slice(&data);
    assert_eq!(message, expected);
}

#[test]
fn a_signed_write_carries_signed_data_that_openssl_verifies_against_the_ca() {
    let data = db();
    let write = write(&data);
    let payload = signed(&write, &fixtures::signing()).unwrap();
    assert_eq!(payload[..16], TIME_BYTES);
    let (length, revision, kind, guid) = header(&payload);
    assert_eq!((revision, kind, guid), (0x0200, 0x0ef1, CERT_TYPE_PKCS7));
    let end = 16 + length as usize;
    assert_eq!(payload[end..], data[..], "the data follows the certificate");
    // The certificate is the signed data itself, one SEQUENCE that fills
    // it, not in a `ContentInfo`.
    let signed_data = &payload[40..end];
    der::one(signed_data, der::SEQUENCE, "signed data").unwrap();
    if !fixtures::tool("openssl") {
        return;
    }
    let dir = fixtures::scratch("auth2-openssl");
    let content_info =
        der::sequence(&[&der::oid(oid::SIGNED_DATA), &der::element(der::context(0), signed_data)]);
    std::fs::write(dir.join("signature.der"), content_info).unwrap();
    std::fs::write(dir.join("message"), write.message()).unwrap();
    let verify = |content: &str| {
        Command::new("openssl")
            .args(["cms", "-verify", "-binary", "-inform", "DER", "-purpose", "any"])
            .arg("-in")
            .arg(dir.join("signature.der"))
            .arg("-content")
            .arg(dir.join(content))
            .arg("-CAfile")
            .arg(fixtures::folder().join("ca.pem"))
            .args(["-out", "/dev/null"])
            .output()
            .unwrap()
    };
    let checked = verify("message");
    assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    // Another time makes another message, which the signature does not
    // cover.
    let later = Write { time: Time { second: 6, ..TIME }, ..write };
    std::fs::write(dir.join("other"), later.message()).unwrap();
    assert!(!verify("other").status.success(), "a signature over another time verified");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_signed_write_is_what_sign_efi_sig_list_makes() {
    if !fixtures::tool("sign-efi-sig-list") || !fixtures::tool("openssl") {
        return;
    }
    let dir = fixtures::scratch("auth2-efitools");
    let data = db();
    std::fs::write(dir.join("db.esl"), &data).unwrap();
    // efitools takes the key as PEM.
    let key = Command::new("openssl")
        .args(["pkey", "-inform", "DER", "-in"])
        .arg(fixtures::folder().join("signing-key.pk8"))
        .arg("-out")
        .arg(dir.join("signing-key.pem"))
        .output()
        .unwrap();
    assert!(key.status.success(), "{}", String::from_utf8_lossy(&key.stderr));
    let made = Command::new("sign-efi-sig-list")
        .args(["-t", "2026-12-04 09:30:05", "-c"])
        .arg(fixtures::folder().join("signing.pem"))
        .arg("-k")
        .arg(dir.join("signing-key.pem"))
        .args(["db"])
        .arg(dir.join("db.esl"))
        .arg(dir.join("db.auth"))
        .output()
        .unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let theirs = std::fs::read(dir.join("db.auth")).unwrap();
    let ours = signed(&write(&data), &fixtures::signing()).unwrap();
    assert_eq!(ours[..40], theirs[..40], "the time and the certificate's header");
    // RSA PKCS #1 v1.5 signatures are the same for the same key and
    // message: the signatures match only if the signed messages do.
    assert_eq!(signature_value(&ours), signature_value(&theirs));
    assert_eq!(ours[ours.len() - data.len()..], theirs[theirs.len() - data.len()..]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The signature in a write's signed data: the last OCTET STRING of its
/// only `SignerInfo`.
fn signature_value(payload: &[u8]) -> Vec<u8> {
    let length = header(payload).0 as usize;
    let mut signed_data = der::Reader::new(&payload[40..16 + length], "signed data");
    let mut fields = signed_data.inside(der::SEQUENCE).unwrap();
    let _version = fields.read(der::INTEGER).unwrap();
    let _digests = fields.read(der::SET).unwrap();
    let _content = fields.read(der::SEQUENCE).unwrap();
    let _certificates = fields.optional(der::context(0)).unwrap();
    let _crls = fields.optional(der::context(1)).unwrap();
    let mut signer_infos = fields.inside(der::SET).unwrap();
    let mut signer_info = signer_infos.inside(der::SEQUENCE).unwrap();
    let mut last = None;
    while !signer_info.is_empty() {
        let element = signer_info.any().unwrap();
        if element.tag == der::OCTET_STRING {
            last = Some(element.content.to_vec());
        }
    }
    last.expect("a SignerInfo with no signature")
}

#[test]
fn a_write_of_pk_is_signed_by_the_owners_own_key() {
    let pk = esl::write(CERT_X509, &[Entry { owner: OWNER, data: CA }]).unwrap();
    let write = Write { name: "PK", vendor: GLOBAL_VARIABLE, ..write(&pk) };
    let payload = signed(&write, &fixtures::ca()).unwrap();
    assert_eq!(payload[payload.len() - pk.len()..], pk[..]);
    assert!(payload.len() > 40 + CA.len(), "the signer's certificate is carried");
}

#[test]
fn a_unix_time_is_the_utc_date_and_time_of_an_efi_time() {
    let time = |seconds| {
        Time::from_unix(seconds).map(|t| (t.year, t.month, t.day, t.hour, t.minute, t.second))
    };
    assert_eq!(time(0), Some((1970, 1, 1, 0, 0, 0)));
    assert_eq!(time(-1), Some((1969, 12, 31, 23, 59, 59)));
    assert_eq!(time(951_782_400), Some((2000, 2, 29, 0, 0, 0)));
    assert_eq!(time(1_796_376_605), Some((2026, 12, 4, 9, 30, 5)));
    assert_eq!(time(4_107_542_400), Some((2100, 3, 1, 0, 0, 0)));
    // The first and last seconds an EFI_TIME holds, and one past each.
    assert_eq!(time(-2_208_988_800), Some((1900, 1, 1, 0, 0, 0)));
    assert_eq!(time(-2_208_988_801), None);
    assert_eq!(time(253_402_300_799), Some((9999, 12, 31, 23, 59, 59)));
    assert_eq!(time(253_402_300_800), None);
    assert_eq!(time(i64::MIN), None);
    assert_eq!(time(i64::MAX), None);
}

#[test]
fn each_day_from_1900_to_2400_follows_the_one_before() {
    let leap = |year: u16| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let length = |year: u16, month: u8| match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let mut expected = (1900, 1, 1);
    let mut seconds = -2_208_988_800 + 43_200;
    while expected.0 <= 2400 {
        let time = Time::from_unix(seconds).unwrap();
        assert_eq!((time.year, time.month, time.day), expected, "{seconds}");
        assert_eq!((time.hour, time.minute, time.second), (12, 0, 0));
        let (year, month, day) = expected;
        expected = if day < length(year, month) {
            (year, month, day + 1)
        } else if month < 12 {
            (year, month + 1, 1)
        } else {
            (year + 1, 1, 1)
        };
        seconds += 86_400;
    }
}
