// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::secureboot::fixtures::{self, CA, Carry, certificate, certificate_lists, hash_list};
use crate::secureboot::vars::fake::Fake;

/// The files `status` reads, in a folder of this test's own.
struct Machine {
    places: Places,
}

impl Machine {
    fn new(test: &str) -> Machine {
        let dir = fixtures::scratch(test);
        let carried = dir.join("secure-boot");
        std::fs::create_dir_all(&carried).unwrap();
        let places = Places {
            dukovo_ca: carried.join("dukovo-ca.der"),
            carried,
            own_db: dir.join("db.pem"),
            lockdown: dir.join("lockdown"),
            manager: dir.join("boot.efi"),
        };
        Machine { places }
    }

    /// The release carries Dukovo's certificate, the manager signed by the
    /// test key, and a revocation list of `date` holding `hashes`.
    fn carries(&self, hashes: &[u8], date: &str) {
        std::fs::write(&self.places.dukovo_ca, CA).unwrap();
        std::fs::write(&self.places.manager, fixtures::signed(&fixtures::program(1))).unwrap();
        let list = fixtures::payload(Key::Dbx, &hash_list(hashes));
        let files = [Carry {
            name: "dbx-x64.auth",
            bytes: &list,
            kind: "update",
            variable: "dbx",
            date: Some(date),
        }];
        fixtures::carry(&self.places.carried, &files);
    }
}

fn microsoft_firmware() -> Vec<(Key, Vec<u8>)> {
    let kek = certificate_lists(&[&certificate("Microsoft Corporation KEK CA 2011"), CA]);
    let db = certificate_lists(&[
        &certificate("Microsoft Windows Production PCA 2011"),
        &certificate("Microsoft UEFI CA 2023"),
        CA,
    ]);
    let pk = certificate_lists(&[&certificate("Dukovo machine key 2026-12-04")]);
    vec![(Key::Pk, pk), (Key::Kek, kek), (Key::Db, db), (Key::Dbx, hash_list(&[1, 2, 3]))]
}

#[test]
fn dukovo_s_way_reads_as_the_design_shows_it() {
    let machine = Machine::new("dukovo-way");
    machine.carries(&[1, 2, 3], "2026-08-12");
    std::fs::write(&machine.places.lockdown, "none [integrity]\n").unwrap();
    let firmware = Fake::user_mode(&microsoft_firmware());
    let text = gather(&firmware, &machine.places, true).text();
    let expected = "\
Secure Boot: on, user mode (the firmware checks what it starts)
Started by: Dukovo's boot manager, signed by Dukovo Secure Boot test signing
Keys: Dukovo's certificate in db; Microsoft's keys kept
  PK:  1 certificate (Dukovo machine key 2026-12-04, made on this machine)
  KEK: Microsoft Corporation KEK CA 2011, Dukovo Secure Boot test CA
  db:  Microsoft Windows Production PCA 2011, Microsoft UEFI CA 2023, Dukovo Secure Boot test CA
  dbx: 3 hashes (the revocation list of 2026-08-12)
Microsoft UEFI CA 2023: in db
Lockdown: on (integrity)
";
    assert_eq!(text, expected);
}

#[test]
fn setup_mode_says_no_key_is_set_and_each_variable_is_empty() {
    let machine = Machine::new("setup-mode");
    std::fs::write(&machine.places.lockdown, "[none] integrity\n").unwrap();
    let report = gather(&Fake::setup_mode(), &machine.places, true);
    assert_eq!(report.keys, Way::SetupMode);
    let text = report.text();
    assert!(text.starts_with("Secure Boot: off, setup mode (no platform key is set"), "{text}");
    assert!(text.contains("Keys: setup mode (the firmware holds no platform key"), "{text}");
    for name in ["PK:  ", "KEK: ", "db:  ", "dbx: "] {
        assert!(text.contains(&format!("  {name}empty\n")), "{text}");
    }
    assert!(
        text.contains(
            "Started by: Dukovo's boot manager (/system/boot/dukovo/boot.efi is not there"
        )
    );
    assert!(text.contains("Microsoft UEFI CA 2023: not in db\nLockdown: off\n"), "{text}");
}

#[test]
fn a_firmware_with_only_its_own_keys_cannot_start_dukovo_with_secure_boot_on() {
    let machine = Machine::new("firmware-only");
    machine.carries(&[1], "2026-08-12");
    let db = certificate_lists(&[&certificate("Microsoft UEFI CA 2011")]);
    let firmware = Fake::user_mode(&[(Key::Db, db)]);
    let report = gather(&firmware, &machine.places, true);
    assert_eq!(report.keys, Way::FirmwareOnly);
    assert!(!report.dukovo_in_db && report.microsoft_in_db && !report.microsoft_uefi_ca_2023);
    let text = report.text();
    assert!(
        text.contains("Keys: firmware's keys only (db does not hold Dukovo's certificate"),
        "{text}"
    );
    assert!(text.contains("  PK:  empty\n"), "{text}");
}

#[test]
fn the_owner_s_own_keys_are_found_by_the_certificate_in_db_pem() {
    use base64::Engine as _;
    let machine = Machine::new("own-keys");
    machine.carries(&[1], "2026-08-12");
    let own = certificate("host Secure Boot db 2026-12-04");
    let body = base64::engine::general_purpose::STANDARD.encode(&own);
    let pem = format!("-----BEGIN CERTIFICATE-----\n{body}\n-----END CERTIFICATE-----\n");
    std::fs::write(&machine.places.own_db, pem).unwrap();
    let db = certificate_lists(&[&own, &certificate("Microsoft UEFI CA 2023")]);
    let firmware = Fake::user_mode(&[(Key::Db, db)]);
    let report = gather(&firmware, &machine.places, true);
    assert_eq!(report.keys, Way::Own);
    assert!(report.own_keys_in_db && !report.dukovo_in_db);
    let text = report.text();
    assert!(text.contains("Keys: the owner's own keys; Microsoft's keys kept\n"), "{text}");
}

#[test]
fn a_list_dbx_lacks_is_older_than_the_one_dukovo_carries() {
    let machine = Machine::new("dbx-older");
    machine.carries(&[1, 2, 3, 4], "2026-09-09");
    let firmware = Fake::user_mode(&microsoft_firmware());
    let report = gather(&firmware, &machine.places, true);
    assert_eq!(report.dbx_list_date, None);
    assert_eq!(report.dbx_older_than.as_deref(), Some("2026-09-09"));
    assert!(report.text().contains("  dbx: 3 hashes (older than Dukovo's of 2026-09-09)\n"));
}

#[test]
fn the_dbx_date_is_the_newest_list_that_dbx_holds_whole() {
    let machine = Machine::new("dbx-newest");
    machine.carries(&[1, 2], "2026-05-01");
    let newer = fixtures::payload(Key::Dbx, &hash_list(&[1, 2, 3]));
    let beyond = fixtures::payload_on(Key::Dbx, &hash_list(&[9]), (2026, 12, 4));
    let updates = machine.places.carried.join("updates");
    std::fs::create_dir_all(&updates).unwrap();
    std::fs::write(updates.join("dbx-2026-09-09.auth"), newer).unwrap();
    std::fs::write(updates.join("dbx-2026-12-04.auth"), beyond).unwrap();
    let firmware = Fake::user_mode(&microsoft_firmware());
    let report = gather(&firmware, &machine.places, true);
    // Dukovo's own lists are dated by the time of the write.
    assert_eq!(report.dbx_list_date.as_deref(), Some("2026-09-09"));
    assert_eq!(report.dbx_older_than, None);
}

#[test]
fn a_manifest_that_does_not_read_is_said_and_the_rest_still_shows() {
    let machine = Machine::new("bad-manifest");
    std::fs::create_dir_all(machine.places.carried.join("microsoft")).unwrap();
    std::fs::write(machine.places.carried.join("microsoft/manifest.json"), "not json").unwrap();
    let report = gather(&Fake::user_mode(&microsoft_firmware()), &machine.places, true);
    assert!(report.carried_unread.is_some());
    assert!(report.text().contains("Revocation lists Dukovo carries: not read ("));
}

#[test]
fn grub_and_an_unsigned_manager_are_each_told() {
    let machine = Machine::new("grub-unsigned");
    let firmware = Fake::user_mode(&microsoft_firmware());
    assert!(gather(&firmware, &machine.places, false).text().contains("Started by: GRUB\n"));
    std::fs::write(&machine.places.manager, fixtures::program(2)).unwrap();
    let text = gather(&firmware, &machine.places, true).text();
    assert!(text.contains("Started by: Dukovo's boot manager, not signed\n"), "{text}");
    std::fs::write(&machine.places.manager, b"not a program").unwrap();
    let text = gather(&firmware, &machine.places, true).text();
    assert!(
        text.contains("Started by: Dukovo's boot manager (its file does not read as a program")
    );
}

#[test]
fn a_firmware_without_secure_boot_says_so() {
    let machine = Machine::new("unsupported");
    let report = gather(&Fake::default(), &machine.places, true);
    assert_eq!(report.keys, Way::Unsupported);
    assert!(report.text().starts_with("Secure Boot: not available ("));
    assert_eq!(report.lockdown, Lockdown::Unknown);
    assert!(report.text().ends_with("Lockdown: not known (the kernel does not say)\n"));
}

#[test]
fn the_json_has_the_same_facts_in_snake_case() {
    let machine = Machine::new("json");
    machine.carries(&[1, 2, 3], "2026-08-12");
    std::fs::write(&machine.places.lockdown, "none [integrity]\n").unwrap();
    let report = gather(&Fake::user_mode(&microsoft_firmware()), &machine.places, true);
    let json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
    assert_eq!(json["format"], 1);
    assert_eq!(json["secure_boot"], true);
    assert_eq!(json["setup_mode"], false);
    assert_eq!(json["keys"], "dukovo");
    assert_eq!(json["started_by"], "dukovo");
    assert_eq!(json["manager"]["state"], "signed");
    assert_eq!(json["manager"]["signers"][0], "Dukovo Secure Boot test signing");
    assert_eq!(json["microsoft_uefi_ca_2023"], true);
    assert_eq!(json["dbx_list_date"], "2026-08-12");
    assert_eq!(json["lockdown"], "integrity");
    assert_eq!(json["variables"][3]["name"], "dbx");
    assert_eq!(json["variables"][3]["hashes"], 3);
    assert_eq!(json["variables"][2]["certificates"][2], "Dukovo Secure Boot test CA");
}
