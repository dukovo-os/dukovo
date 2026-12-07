// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use authenticode::esl;
use authenticode::pe;

use super::*;
use crate::secureboot::fixtures::{self, Carry, certificate, certificate_lists, hash_list};
use crate::secureboot::keys::Role;
use crate::secureboot::owner_fixtures::{self, dukovo_partition, owner_key, owner_state};
use crate::secureboot::vars::fake::{Fake, Wrote};
use crate::secureboot::vars::{Key, Store};
use crate::sysupdate::esp_slot::fake::Fake as Disk;

const NOW: Time = Time { year: 2026, month: 12, day: 4, hour: 11, minute: 0, second: 0 };

/// Answers the questions in order and keeps what was said and asked.
#[derive(Default)]
struct Script {
    answers: Vec<bool>,
    said: Vec<String>,
    asked: Vec<(String, bool)>,
}

impl Script {
    fn answering(answers: &[bool]) -> Script {
        Script { answers: answers.to_vec(), ..Script::default() }
    }

    fn said(&self) -> String {
        self.said.join("\n")
    }

    fn questions(&self) -> Vec<&str> {
        self.asked.iter().map(|(question, _)| question.as_str()).collect()
    }
}

impl Talk for Script {
    fn say(&mut self, text: &str) {
        self.said.push(text.to_string());
    }

    fn agree(&mut self, question: &str, default_yes: bool) -> bool {
        self.asked.push((question.to_string(), default_yes));
        assert!(!self.answers.is_empty(), "no answer was given for {question}");
        self.answers.remove(0)
    }
}

const MICROSOFT_DB: [&str; 2] =
    ["Microsoft Corporation UEFI CA 2011", "Microsoft Windows Production PCA 2011"];
const MICROSOFT_KEK: &str = "Microsoft Corporation KEK CA 2011";

/// A release's carried folder: Microsoft's db and KEK certificates, and
/// the revocation list of `hashes` if there are any.
fn carried(test: &str, hashes: &[u8]) -> Carried {
    let dir = fixtures::scratch(test);
    let db: Vec<Vec<u8>> = MICROSOFT_DB.iter().map(|name| certificate(name)).collect();
    let kek = certificate(MICROSOFT_KEK);
    let list = if hashes.is_empty() {
        Vec::new()
    } else {
        fixtures::payload(Key::Dbx, &hash_list(hashes))
    };
    let mut files: Vec<Carry<'_>> = vec![
        Carry { name: "db-1.der", bytes: &db[0], kind: "certificate", variable: "db", date: None },
        Carry { name: "db-2.der", bytes: &db[1], kind: "certificate", variable: "db", date: None },
        Carry { name: "kek-1.der", bytes: &kek, kind: "certificate", variable: "kek", date: None },
    ];
    if !hashes.is_empty() {
        files.push(Carry {
            name: "dbx-1.auth",
            bytes: &list,
            kind: "update",
            variable: "dbx",
            date: Some("2026-09-09"),
        });
    }
    fixtures::carry(&dir, &files);
    Carried::read(&dir).unwrap().unwrap()
}

fn on(partition: &Disk) -> Result<Vec<Program>, String> {
    programs::on_partition(partition)
}

fn names(firmware: &Fake, key: Key) -> Vec<String> {
    let held = firmware.read(key).unwrap().unwrap_or_default();
    vars::entries(&held)
        .unwrap()
        .iter()
        .filter(|entry| entry.kind == CERT_X509)
        .map(|entry| certificate_name(&entry.data))
        .collect()
}

fn ask(microsoft: Microsoft) -> Choices {
    Choices { yes: false, microsoft }
}

fn inputs<'a>(
    carried: Option<&'a Carried>,
    programs: &'a Result<Vec<Program>, String>,
) -> Inputs<'a> {
    Inputs { carried, programs, now: NOW }
}

#[test]
fn an_empty_firmware_gets_the_authority_microsoft_s_certificates_the_list_and_a_new_pk() {
    let carried = carried("enroll-all", &[1, 2]);
    let programs = on(&dukovo_partition("vda1"));
    let mut firmware = Fake::setup_mode();
    let mut script = Script::answering(&[true, true]);

    let status = enroll_authority(
        &mut script,
        &mut firmware,
        fixtures::CA,
        ask(Microsoft::Ask),
        &inputs(Some(&carried), &programs),
    )
    .unwrap();

    assert_eq!(status, 0);
    assert_eq!(script.questions(), ["Add Microsoft's certificates too?", "Write them?"]);
    assert!(script.asked[0].1, "an empty answer adds them");
    let written: Vec<Key> = firmware.wrote.iter().map(|wrote| wrote.key).collect();
    assert_eq!(written, [Key::Db, Key::Kek, Key::Dbx, Key::Pk]);
    let db = names(&firmware, Key::Db);
    assert_eq!(db, ["Dukovo Secure Boot test CA", MICROSOFT_DB[0], MICROSOFT_DB[1]]);
    assert_eq!(names(&firmware, Key::Kek), ["Dukovo Secure Boot test CA", MICROSOFT_KEK]);
    let said = script.said();
    assert!(
        said.contains("starts other systems' loaders and graphics cards' option ROMs, or Windows")
    );
    assert!(said.contains("PK: a new key made on this machine, which nobody keeps"), "{said}");
    assert!(said.contains("dbx: add 2 entries of the revocation list"), "{said}");
    assert!(script.said.last().unwrap().starts_with("Restart, and turn Secure Boot on"));
}

#[test]
fn a_firmware_that_is_not_in_setup_mode_gets_the_help_and_is_not_asked() {
    let mut firmware = Fake::user_mode(&[]);
    let mut script = Script::default();
    let programs = Ok(Vec::new());
    let failure = enroll_authority(
        &mut script,
        &mut firmware,
        fixtures::CA,
        ask(Microsoft::Ask),
        &inputs(None, &programs),
    )
    .unwrap_err();
    assert_eq!(failure.code, 1);
    assert!(failure.message.contains("not in setup mode"), "{}", failure.message);
    assert!(failure.message.contains("Reset to Setup Mode"));
    assert!(failure.message.ends_with("Nothing was changed."));
    assert!(script.asked.is_empty() && firmware.wrote.is_empty());
}

#[test]
fn no_authority_carried_is_a_failure_that_names_the_file() {
    let missing = fixtures::scratch("enroll-no-ca").join("dukovo-ca.der");
    let failure = dukovo_ca(&missing).unwrap_err();
    assert!(failure.message.contains("carries no Dukovo certificate to enroll"));
    assert!(failure.message.contains(&missing.display().to_string()));
    std::fs::write(&missing, fixtures::CA).unwrap();
    assert_eq!(dukovo_ca(&missing).unwrap(), fixtures::CA);
}

#[test]
fn the_flags_and_yes_settle_microsoft_s_certificates_without_asking() {
    let carried = carried("enroll-flags", &[]);
    let programs = Ok(Vec::new());
    let plan = |choices: Choices| {
        let mut script = Script::answering(&[false]);
        let status = enroll_authority(
            &mut script,
            &mut Fake::setup_mode(),
            fixtures::CA,
            choices,
            &inputs(Some(&carried), &programs),
        )
        .unwrap();
        assert_eq!(status, 1, "the answer to Write them? was no");
        script
    };
    let added = plan(Choices { yes: false, microsoft: Microsoft::Add });
    assert_eq!(added.questions(), ["Write them?"]);
    assert!(added.said().contains("db: add Dukovo Secure Boot test CA, Microsoft Corporation"));
    let skipped = plan(Choices { yes: false, microsoft: Microsoft::Skip });
    assert_eq!(skipped.questions(), ["Write them?"]);
    assert!(skipped.said().contains("db: add Dukovo Secure Boot test CA\n"));
    assert!(skipped.said().contains("graphics cards' option ROMs and Windows may not start"));
    assert_eq!(skipped.said.last().unwrap(), "Nothing was changed.");

    let mut script = Script::default();
    let mut firmware = Fake::setup_mode();
    let yes = Choices { yes: true, microsoft: Microsoft::Ask };
    let status = enroll_authority(
        &mut script,
        &mut firmware,
        fixtures::CA,
        yes,
        &inputs(Some(&carried), &programs),
    );
    assert_eq!(status.unwrap(), 0);
    assert!(script.asked.is_empty(), "--yes asks nothing");
    assert_eq!(names(&firmware, Key::Db).len(), 3, "and takes the default, which is yes");
}

#[test]
fn nothing_is_offered_where_db_holds_microsoft_s_certificates_already() {
    let carried = carried("enroll-held", &[]);
    let held: Vec<Vec<u8>> = MICROSOFT_DB.iter().map(|name| certificate(name)).collect();
    let lists = certificate_lists(&[&held[0], &held[1]]);
    let mut firmware = Fake::setup_mode();
    firmware.values.insert(Key::Db, lists);
    let mut script = Script::answering(&[false]);
    let programs = Ok(Vec::new());
    enroll_authority(
        &mut script,
        &mut firmware,
        fixtures::CA,
        ask(Microsoft::Ask),
        &inputs(Some(&carried), &programs),
    )
    .unwrap();
    assert_eq!(script.questions(), ["Write them?"]);
    assert!(script.said().contains("db: add Dukovo Secure Boot test CA\n"), "{}", script.said());
}

#[test]
fn a_system_that_carries_no_microsoft_certificates_says_so_and_goes_on() {
    let mut script = Script::answering(&[false]);
    let programs = Ok(Vec::new());
    enroll_authority(
        &mut script,
        &mut Fake::setup_mode(),
        fixtures::CA,
        ask(Microsoft::Ask),
        &inputs(None, &programs),
    )
    .unwrap();
    assert_eq!(script.questions(), ["Write them?"]);
    assert!(script.said().contains("carries no Microsoft certificates, so none are added"));
}

#[test]
fn a_list_that_names_a_program_here_is_left_out_with_the_reason() {
    let partition = dukovo_partition("vda1");
    let programs = on(&partition);
    let named = pe::image_hash(&fixtures::program(2)).unwrap();
    let mut hashes = esl::write(
        authenticode::esl::CERT_SHA256,
        &[esl::Entry { owner: fixtures::OWNER, data: &named }],
    )
    .unwrap();
    hashes.extend(hash_list(&[7]));
    let dir = fixtures::scratch("enroll-names");
    let bytes = fixtures::payload(Key::Dbx, &hashes);
    let kek = certificate(MICROSOFT_KEK);
    fixtures::carry(
        &dir,
        &[
            Carry {
                name: "kek-1.der",
                bytes: &kek,
                kind: "certificate",
                variable: "kek",
                date: None,
            },
            Carry {
                name: "dbx-1.auth",
                bytes: &bytes,
                kind: "update",
                variable: "dbx",
                date: Some("2026-09-09"),
            },
        ],
    );
    let carried = Carried::read(&dir).unwrap().unwrap();
    let mut script = Script::answering(&[false]);
    let mut firmware = Fake::setup_mode();
    enroll_authority(
        &mut script,
        &mut firmware,
        fixtures::CA,
        Choices { yes: false, microsoft: Microsoft::Skip },
        &inputs(Some(&carried), &programs),
    )
    .unwrap();
    let said = script.said();
    assert!(
        said.contains("dbx is left out: dbx-1.auth would stop the firmware from starting"),
        "{said}"
    );
    assert!(said.contains("vda1: EFI/Dukovo/a/startup.efi: its hash is in the list"), "{said}");
    assert!(said.contains("`secureboot update-dbx` applies it once those files are replaced"));
    assert!(!said.contains("revocation list\n"), "no write of dbx is planned: {said}");
    assert!(!said.contains("  dbx: add"), "{said}");
}

#[test]
fn a_list_that_cannot_be_checked_against_the_programs_is_left_out_too() {
    let carried = carried("enroll-unchecked", &[1]);
    let programs = Err(String::from("vda1: it cannot be read"));
    let mut script = Script::answering(&[false]);
    enroll_authority(
        &mut script,
        &mut Fake::setup_mode(),
        fixtures::CA,
        Choices { yes: false, microsoft: Microsoft::Skip },
        &inputs(Some(&carried), &programs),
    )
    .unwrap();
    assert!(script.said().contains("dbx is left out: the boot programs cannot be checked"));
    assert!(!script.said().contains("  dbx: add"));
}

#[test]
fn a_no_to_the_question_writes_nothing() {
    let mut firmware = Fake::setup_mode();
    let mut script = Script::answering(&[false]);
    let programs = Ok(Vec::new());
    let status = enroll_authority(
        &mut script,
        &mut firmware,
        fixtures::CA,
        ask(Microsoft::Skip),
        &inputs(None, &programs),
    )
    .unwrap();
    assert_eq!(status, 1);
    assert!(firmware.wrote.is_empty());
    assert_eq!(script.said.last().unwrap(), "Nothing was changed.");
}

#[test]
fn a_certificate_file_is_read_as_der_or_pem_and_nothing_else() {
    let der = certificate("A company's CA");
    assert_eq!(certificate_in(&der).unwrap(), der);
    let pem = inspect::pem_encode("CERTIFICATE", &der);
    assert_eq!(certificate_in(pem.as_bytes()).unwrap(), der);
    assert!(certificate_in(b"not a certificate").unwrap_err().contains("not a certificate"));
    let key = inspect::pem_encode("PRIVATE KEY", b"secret");
    assert!(certificate_in(key.as_bytes()).unwrap_err().contains("no -----BEGIN CERTIFICATE"));
}

/// The owner's partition set, signed by their db key, as `sign` leaves it.
fn signed_partitions() -> Vec<Box<dyn Partition>> {
    let mut partitions: Vec<Box<dyn Partition>> = vec![Box::new(dukovo_partition("vda1"))];
    sign::run(&mut partitions, &owner_key(Role::Db), &mut |_| {}).unwrap();
    partitions
}

fn own_choices(keep_microsoft: bool, dukovo: bool) -> OwnChoices {
    OwnChoices { yes: false, keep_microsoft, dukovo: dukovo.then(|| fixtures::CA.to_vec()) }
}

#[test]
fn the_owners_enrollment_refuses_until_sign_has_run_and_changes_nothing() {
    let state = owner_state("own-before-sign");
    let partitions: Vec<Box<dyn Partition>> = vec![Box::new(dukovo_partition("vda1"))];
    let mut firmware = Fake::setup_mode();
    let mut script = Script::default();
    let programs = Ok(Vec::new());
    let passphrase = owner_fixtures::passphrase();
    let failure = enroll_own(
        &mut script,
        &mut firmware,
        &Owner { state: &state, passphrase: &passphrase },
        &partitions,
        &own_choices(false, false),
        &inputs(None, &programs),
    )
    .unwrap_err();
    assert!(
        failure.message.starts_with(
            "run `secureboot sign` first: vda1: EFI/Dukovo/boot.efi is not signed by your db key"
        ),
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains("(and 2 more)")
            && failure.message.ends_with("Nothing was changed.")
    );
    assert!(firmware.wrote.is_empty() && script.asked.is_empty());
    assert_eq!(own::enrolled(&state), None);
}

#[test]
fn a_wrong_passphrase_is_told_before_anything_is_checked_or_written() {
    let state = owner_state("own-wrong");
    let partitions = signed_partitions();
    let wrong = Passphrase::new(b"battery staple".to_vec()).unwrap();
    let mut firmware = Fake::setup_mode();
    let programs = Ok(Vec::new());
    let failure = enroll_own(
        &mut Script::default(),
        &mut firmware,
        &Owner { state: &state, passphrase: &wrong },
        &partitions,
        &own_choices(false, false),
        &inputs(None, &programs),
    )
    .unwrap_err();
    assert!(failure.message.contains("not the passphrase"), "{}", failure.message);
    assert!(firmware.wrote.is_empty());
}

/// A setup-mode firmware that came with Microsoft's certificates in db.
fn firmware_with_microsoft() -> Fake {
    let held = certificate(MICROSOFT_DB[0]);
    let mut firmware = Fake::setup_mode();
    firmware.values.insert(Key::Db, certificate_lists(&[&held]));
    firmware
}

#[test]
fn without_keep_microsoft_db_and_kek_hold_the_owners_alone_and_the_note_says_alone() {
    let state = owner_state("own-alone");
    let partitions = signed_partitions();
    let mut firmware = firmware_with_microsoft();
    let mut script = Script::answering(&[true]);
    let passphrase = owner_fixtures::passphrase();
    let programs = Ok(Vec::new());

    let status = enroll_own(
        &mut script,
        &mut firmware,
        &Owner { state: &state, passphrase: &passphrase },
        &partitions,
        &own_choices(false, false),
        &inputs(None, &programs),
    )
    .unwrap();

    assert_eq!(status, 0);
    assert_eq!(
        firmware.wrote,
        [
            Wrote { key: Key::Db, append: false },
            Wrote { key: Key::Kek, append: false },
            Wrote { key: Key::Pk, append: false }
        ]
    );
    assert_eq!(names(&firmware, Key::Db), ["tower Secure Boot db 2026-12-04"]);
    assert_eq!(names(&firmware, Key::Kek), ["tower Secure Boot KEK 2026-12-04"]);
    assert_eq!(names(&firmware, Key::Pk), ["tower Secure Boot PK 2026-12-04"]);
    assert_eq!(own::enrolled(&state), Some(Enrolled::Alone));
    let said = script.said();
    assert!(
        said.contains("Without --keep-dukovo, a system update starts only once `secureboot sign`")
    );
    assert!(said.contains("recommended for automatic updates"));
    assert!(said.contains("Without --keep-microsoft") && said.contains("Windows will not start"));
    assert!(said.contains("write, in place of what it holds, tower Secure Boot db"));
    assert!(said.contains("PK: your own key, tower Secure Boot PK 2026-12-04"));
}

#[test]
fn with_keep_microsoft_and_keep_dukovo_the_owners_certificates_are_added_to_what_is_held() {
    let state = owner_state("own-keep");
    let partitions = signed_partitions();
    let mut firmware = firmware_with_microsoft();
    let carried = carried("own-keep-carried", &[]);
    let mut script = Script::answering(&[true]);
    let passphrase = owner_fixtures::passphrase();
    let programs = Ok(Vec::new());

    let status = enroll_own(
        &mut script,
        &mut firmware,
        &Owner { state: &state, passphrase: &passphrase },
        &partitions,
        &own_choices(true, true),
        &inputs(Some(&carried), &programs),
    )
    .unwrap();

    assert_eq!(status, 0);
    assert_eq!(firmware.wrote[0], Wrote { key: Key::Db, append: true });
    assert_eq!(firmware.wrote[1], Wrote { key: Key::Kek, append: true });
    let db = names(&firmware, Key::Db);
    for wanted in [
        MICROSOFT_DB[0],
        MICROSOFT_DB[1],
        "tower Secure Boot db 2026-12-04",
        "Dukovo Secure Boot test CA",
    ] {
        assert!(db.iter().any(|name| name == wanted), "{db:?} lacks {wanted}");
    }
    assert_eq!(names(&firmware, Key::Kek), ["tower Secure Boot KEK 2026-12-04", MICROSOFT_KEK]);
    assert_eq!(own::enrolled(&state), Some(Enrolled::KeepDukovo));
    let said = script.said();
    assert!(!said.contains("Without --keep"), "{said}");
}

#[test]
fn the_owners_enrollment_is_refused_by_a_firmware_in_user_mode_before_anything_is_asked() {
    let state = owner_state("own-user-mode");
    let partitions = signed_partitions();
    let passphrase = owner_fixtures::passphrase();
    let programs = Ok(Vec::new());
    let mut script = Script::default();
    let failure = enroll_own(
        &mut script,
        &mut Fake::user_mode(&[]),
        &Owner { state: &state, passphrase: &passphrase },
        &partitions,
        &own_choices(false, false),
        &inputs(None, &programs),
    )
    .unwrap_err();
    assert!(failure.message.contains("Delete PK"));
    assert!(script.asked.is_empty());
    assert_eq!(own::enrolled(&state), None);
}
