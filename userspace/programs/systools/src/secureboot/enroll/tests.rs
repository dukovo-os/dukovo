// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use authenticode::cert::make::{Subject, Use};
use authenticode::esl::CERT_SHA256;
use authenticode::key::KeyFile;
use radix_abi::Status;

use super::*;
use crate::secureboot::vars::fake::{Fake, Wrote};

const NOW: Time = Time { year: 2026, month: 12, day: 4, hour: 11, minute: 0, second: 0 };

fn test_key(name: &str) -> Vec<u8> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tools/test-keys/secure-boot");
    std::fs::read(folder.join(name)).unwrap()
}

/// The test CA, as Dukovo's CA stands in tests.
fn ca() -> Vec<u8> {
    test_key("ca.der")
}

/// A key of the test signing key's with a certificate named `name`, for
/// certificates of any name.
fn named(name: &str) -> KeyFile {
    let subject = Subject {
        common_name: name,
        serial: [name.len() as u8; 16],
        made: NOW,
        usage: Use::Programs,
    };
    KeyFile::self_signed(&test_key("signing-key.pk8"), &subject).unwrap()
}

/// Dukovo's way: its CA in db and KEK, and a revocation list of two
/// hashes for an empty dbx.
fn dukovo() -> Wanted {
    let hashes: Vec<[u8; 32]> = vec![[1; 32], [2; 32]];
    let entries: Vec<Entry<'_>> =
        hashes.iter().map(|hash| Entry { owner: MICROSOFT_OWNER, data: hash }).collect();
    Wanted {
        db: vec![Cert::dukovo(ca())],
        kek: vec![Cert::dukovo(ca())],
        dbx: Some(esl::write(CERT_SHA256, &entries).unwrap()),
        replace: false,
    }
}

fn keys(steps: &[Step]) -> Vec<Key> {
    steps.iter().map(|step| step.key).collect()
}

fn appended(key: Key) -> Wrote {
    Wrote { key, append: true }
}

#[test]
fn an_empty_firmware_gets_db_kek_dbx_and_then_its_pk() {
    let mut firmware = Fake::setup_mode();
    let steps = plan(&firmware, &dukovo()).unwrap();
    assert_eq!(keys(&steps), [Key::Db, Key::Kek, Key::Dbx]);
    assert_eq!(steps.iter().map(|step| step.entries).collect::<Vec<_>>(), [1, 1, 2]);
    let machine = named("Dukovo machine key 2026-12-04");

    apply(&mut firmware, &steps, &machine, None, NOW).unwrap();

    assert_eq!(
        firmware.wrote,
        [
            appended(Key::Db),
            appended(Key::Kek),
            appended(Key::Dbx),
            Wrote { key: Key::Pk, append: false }
        ]
    );
    let mode = firmware.mode().unwrap();
    assert!(!mode.setup_mode && mode.secure_boot, "writing PK ended setup mode");
    let pk = vars::entries(&firmware.read(Key::Pk).unwrap().unwrap()).unwrap();
    assert_eq!(pk.len(), 1);
    assert_eq!((pk[0].kind, pk[0].owner), (CERT_X509, OWNER));
    assert_eq!(pk[0].data, machine.certificate());
    let db = vars::entries(&firmware.read(Key::Db).unwrap().unwrap()).unwrap();
    assert_eq!((db[0].owner, db[0].data.as_slice()), (OWNER, ca().as_slice()));
}

#[test]
fn only_a_firmware_in_setup_mode_is_enrolled() {
    let mut firmware = Fake::user_mode(&[]);
    assert_eq!(plan(&firmware, &dukovo()), Err(Refusal::NotSetupMode));
    firmware.mode = Mode { supported: true, setup_mode: true, audit_mode: true, ..Mode::default() };
    assert_eq!(plan(&firmware, &dukovo()), Err(Refusal::AuditMode));
    firmware.mode = Mode::default();
    assert_eq!(plan(&firmware, &dukovo()), Err(Refusal::NoSecureBoot));
    assert!(firmware.wrote.is_empty());
    for refusal in [Refusal::NotSetupMode, Refusal::AuditMode, Refusal::NoSecureBoot] {
        assert!(!refusal.to_string().is_empty());
    }
}

#[test]
fn a_certificate_held_already_under_any_owner_is_not_written_again() {
    let held = esl::write(CERT_X509, &[Entry { owner: Guid([9; 16]), data: &ca() }]).unwrap();
    let revoked =
        esl::write(CERT_SHA256, &[Entry { owner: Guid([9; 16]), data: &[7; 32] }]).unwrap();
    let mut firmware = Fake::setup_mode();
    firmware.values.insert(Key::Db, held);
    firmware.values.insert(Key::Dbx, revoked);
    let steps = plan(&firmware, &dukovo()).unwrap();
    // db holds the CA, and dbx holds a list of its own, which stays.
    assert_eq!(keys(&steps), [Key::Kek]);
}

#[test]
fn a_certificate_asked_for_twice_is_written_once() {
    let mut wanted = dukovo();
    wanted.db.push(Cert::dukovo(ca()));
    let steps = plan(&Fake::setup_mode(), &wanted).unwrap();
    assert_eq!(steps[0].entries, 1);
}

#[test]
fn what_is_not_a_certificate_is_refused_before_anything_is_written() {
    let mut wanted = dukovo();
    wanted.kek.push(Cert::dukovo(b"not a certificate".to_vec()));
    assert!(matches!(plan(&Fake::setup_mode(), &wanted), Err(Refusal::NotACertificate(_))));
}

#[test]
fn an_enrollment_that_stops_says_what_took_and_a_second_one_completes_it() {
    let mut firmware = Fake::setup_mode();
    firmware.full = Some(Key::Kek);
    let machine = named("Dukovo machine key 2026-12-04");
    let steps = plan(&firmware, &dukovo()).unwrap();

    let stopped = apply(&mut firmware, &steps, &machine, None, NOW).unwrap_err();

    assert_eq!(stopped.written, [Key::Db]);
    assert!(matches!(stopped.error, StopError::Write(WriteError::Failed(Key::Kek, _))));
    let message = stopped.to_string();
    assert!(message.contains("store is full"), "{message}");
    assert!(message.contains("db took"), "{message}");
    assert!(message.contains("still in setup mode"), "{message}");
    assert!(firmware.mode().unwrap().setup_mode);

    let steps = plan(&firmware, &dukovo()).unwrap();
    assert_eq!(keys(&steps), [Key::Kek, Key::Dbx]);
    apply(&mut firmware, &steps, &machine, None, NOW).unwrap();
    assert!(!firmware.mode().unwrap().setup_mode);
}

/// A firmware that keeps each payload written, to look at its signature.
struct Recording {
    firmware: Fake,
    payloads: Vec<(Key, Vec<u8>)>,
}

impl Store for Recording {
    fn read(&self, key: Key) -> Result<Option<Vec<u8>>, Status> {
        self.firmware.read(key)
    }

    fn write(&mut self, key: Key, payload: &[u8], append: bool) -> Result<(), Status> {
        self.payloads.push((key, payload.to_vec()));
        self.firmware.write(key, payload, append)
    }

    fn mode(&self) -> Result<Mode, Status> {
        self.firmware.mode()
    }
}

fn holds(payload: &[u8], certificate: &[u8]) -> bool {
    payload.windows(certificate.len()).any(|window| window == certificate)
}

/// The signed data's length in a write: 0 when it is unsigned.
fn signature_length(payload: &[u8]) -> u32 {
    u32::from_le_bytes(payload[16..20].try_into().unwrap()) - 24
}

#[test]
fn dukovos_appends_are_unsigned_and_pk_is_signed_by_itself() {
    let mut firmware = Recording { firmware: Fake::setup_mode(), payloads: Vec::new() };
    let machine = named("Dukovo machine key 2026-12-04");
    let steps = plan(&firmware, &dukovo()).unwrap();
    apply(&mut firmware, &steps, &machine, None, NOW).unwrap();
    let lengths: Vec<(Key, bool)> = firmware
        .payloads
        .iter()
        .map(|(key, payload)| (*key, signature_length(payload) > 0))
        .collect();
    assert_eq!(lengths, [(Key::Db, false), (Key::Kek, false), (Key::Dbx, false), (Key::Pk, true)]);
    // PK's write carries the certificate twice: as its signer, and as
    // what it writes.
    let pk = &firmware.payloads[3].1;
    let certificate = machine.certificate();
    let at = pk.windows(certificate.len()).position(|window| window == certificate).unwrap();
    assert!(holds(&pk[at + 1..], certificate));
}

#[test]
fn an_owners_writes_are_signed_by_the_key_that_will_hold_each() {
    let (pk, kek, db) = (named("host PK"), named("host KEK"), named("host db"));
    let wanted = Wanted {
        db: vec![Cert::dukovo(db.certificate().to_vec())],
        kek: vec![Cert::dukovo(kek.certificate().to_vec())],
        dbx: None,
        replace: false,
    };
    let mut firmware = Recording { firmware: Fake::setup_mode(), payloads: Vec::new() };
    let steps = plan(&firmware, &wanted).unwrap();
    assert_eq!(keys(&steps), [Key::Db, Key::Kek]);
    let signers = Signers { kek: &kek, pk: &pk };
    apply(&mut firmware, &steps, &pk, Some(&signers), NOW).unwrap();
    let signed_by: Vec<(Key, bool, bool)> = firmware
        .payloads
        .iter()
        .map(|(key, payload)| {
            let signature = &payload[24..24 + signature_length(payload) as usize];
            (*key, holds(signature, kek.certificate()), holds(signature, pk.certificate()))
        })
        .collect();
    assert_eq!(
        signed_by,
        [(Key::Db, true, false), (Key::Kek, false, true), (Key::Pk, false, true)]
    );
}

#[test]
fn an_owner_who_leaves_out_the_firmwares_certificates_has_db_and_kek_written_whole() {
    let (pk, kek, db) = (named("host PK"), named("host KEK"), named("host db"));
    let theirs = named("Microsoft Corporation UEFI CA 2011");
    let mut firmware = Fake::setup_mode();
    for key in [Key::Db, Key::Kek] {
        let lists =
            esl::write(CERT_X509, &[Entry { owner: MICROSOFT_OWNER, data: theirs.certificate() }]);
        firmware.values.insert(key, lists.unwrap());
    }
    let mut wanted = dukovo();
    wanted.db = vec![Cert::dukovo(db.certificate().to_vec()), Cert::dukovo(ca())];
    wanted.kek = vec![Cert::dukovo(kek.certificate().to_vec())];
    wanted.replace = true;
    let steps = plan(&firmware, &wanted).unwrap();
    let appends: Vec<(Key, bool, usize)> =
        steps.iter().map(|step| (step.key, step.append, step.entries)).collect();
    assert_eq!(appends, [(Key::Db, false, 2), (Key::Kek, false, 1), (Key::Dbx, true, 2)]);

    apply(&mut firmware, &steps, &pk, Some(&Signers { kek: &kek, pk: &pk }), NOW).unwrap();

    let held = |key| vars::entries(&firmware.read(key).unwrap().unwrap()).unwrap();
    let db_held: Vec<Vec<u8>> = held(Key::Db).into_iter().map(|entry| entry.data).collect();
    assert_eq!(db_held, [db.certificate().to_vec(), ca()]);
    let kek_held: Vec<Vec<u8>> = held(Key::Kek).into_iter().map(|entry| entry.data).collect();
    assert_eq!(kek_held, [kek.certificate().to_vec()]);
    assert_eq!(
        firmware.wrote[..2],
        [Wrote { key: Key::Db, append: false }, Wrote { key: Key::Kek, append: false }]
    );
}

#[test]
fn an_owner_who_keeps_the_firmwares_certificates_appends_to_them() {
    let theirs = named("Microsoft Corporation UEFI CA 2011");
    let mut firmware = Fake::setup_mode();
    let lists =
        esl::write(CERT_X509, &[Entry { owner: MICROSOFT_OWNER, data: theirs.certificate() }]);
    firmware.values.insert(Key::Db, lists.unwrap());
    let steps = plan(&firmware, &dukovo()).unwrap();
    assert!(steps.iter().all(|step| step.append));
    apply(&mut firmware, &steps, &named("machine"), None, NOW).unwrap();
    let db = vars::entries(&firmware.read(Key::Db).unwrap().unwrap()).unwrap();
    assert_eq!(db.len(), 2, "what the firmware held stays");
}

#[test]
fn microsofts_db_certificates_are_missed_by_what_they_start() {
    let mut firmware = Fake::setup_mode();
    assert_eq!(lacks_microsoft(&firmware).unwrap(), [MICROSOFT_DB[0].0, MICROSOFT_DB[1].0]);
    let uefi_ca = named("Microsoft UEFI CA 2023");
    let list =
        esl::write(CERT_X509, &[Entry { owner: MICROSOFT_OWNER, data: uefi_ca.certificate() }])
            .unwrap();
    firmware.values.insert(Key::Db, list);
    assert_eq!(lacks_microsoft(&firmware).unwrap(), ["Windows"]);
}
