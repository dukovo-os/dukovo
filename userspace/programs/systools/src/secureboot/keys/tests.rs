// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::PermissionsExt;

use authenticode::cert::Certificate;

use super::*;
use crate::secureboot::fixtures;

use crate::secureboot::owner_fixtures::MADE;

/// age's lowest work factor that is not nothing, which keeps tests quick.
const QUICK: Option<u8> = Some(2);

fn passphrase(text: &str) -> Passphrase {
    Passphrase::new(text.as_bytes().to_vec()).unwrap()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_three_keys_are_made_with_their_certificates_and_files() {
    let state = fixtures::scratch("keys-create").join("secureboot");
    let files = create(&state, "tower", MADE, &passphrase("correct horse"), QUICK).unwrap();
    assert_eq!(files.len(), 6);
    assert_eq!(mode(&state), 0o700);
    for role in Role::ALL {
        assert_eq!(mode(&state.join(role.key_file())), 0o600);
        let der = certificate(&state, role).unwrap();
        let parsed = Certificate::parse(&der).unwrap();
        assert_eq!(
            parsed.common_name().unwrap(),
            format!("tower Secure Boot {} 2026-12-04", role.label())
        );
        assert_eq!(parsed.signs_code(), role == Role::Db);
    }
    let partial: Vec<_> = std::fs::read_dir(&state)
        .unwrap()
        .filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().ends_with(".partial"))
        .collect();
    assert!(partial.is_empty());
}

#[test]
fn a_folder_that_holds_a_key_is_never_written_over() {
    let state = fixtures::scratch("keys-refuse");
    std::fs::write(state.join("kek.key.age"), b"mine").unwrap();
    let why = create(&state, "tower", MADE, &passphrase("one"), QUICK).unwrap_err();
    assert!(why.contains(&state.display().to_string()) && why.contains("kek.key.age"), "{why}");
    assert_eq!(std::fs::read(state.join("kek.key.age")).unwrap(), b"mine");
    assert_eq!(held(&state), ["kek.key.age"]);
    assert_eq!(std::fs::read_dir(&state).unwrap().count(), 1, "nothing else was made");
}

#[test]
fn a_key_opens_with_its_passphrase_and_signs_for_its_certificate() {
    let state = fixtures::scratch("keys-round-trip");
    create(&state, "tower", MADE, &passphrase("correct horse"), QUICK).unwrap();
    for role in Role::ALL {
        let key = unlock(&state, role, &passphrase("correct horse")).unwrap();
        assert_eq!(key.certificate(), certificate(&state, role).unwrap());
        assert_eq!(key.sign(b"message").unwrap().len(), 256);
    }
}

#[test]
fn another_passphrase_is_told_and_a_damaged_file_is_not_called_that() {
    let state = fixtures::scratch("keys-wrong");
    create(&state, "tower", MADE, &passphrase("correct horse"), QUICK).unwrap();
    let why = unlock(&state, Role::Db, &passphrase("battery staple")).unwrap_err();
    assert_eq!(why, Unlock::Wrong);
    assert!(why.to_string().contains("not the passphrase"));
    std::fs::write(state.join("kek.key.age"), b"not an age file").unwrap();
    assert!(matches!(
        unlock(&state, Role::Kek, &passphrase("correct horse")),
        Err(Unlock::Failed(_))
    ));
    std::fs::remove_file(state.join("pk.pem")).unwrap();
    let why = unlock(&state, Role::Pk, &passphrase("correct horse")).unwrap_err();
    assert!(why.to_string().contains("keys create"), "{why}");
}

#[test]
fn the_cost_is_fixed_and_a_file_that_asks_more_is_refused_before_any_work() {
    let sealed = seal(b"key", &passphrase("correct horse"), QUICK).unwrap();
    let stanza = |sealed: &[u8]| {
        let text = String::from_utf8_lossy(sealed).into_owned();
        text.lines().find(|line| line.starts_with("-> scrypt ")).unwrap().to_string()
    };
    assert!(stanza(&sealed).ends_with(" 2"), "{}", stanza(&sealed));
    assert_eq!(open(&sealed, &passphrase("correct horse")).unwrap(), b"key");
    // The same file asking one more than the fixed cost: refused as too
    // much work, not as a wrong passphrase, and before scrypt runs.
    let line = stanza(&sealed);
    let more = format!("{} {}", line.rsplit_once(' ').unwrap().0, WORK_FACTOR + 1);
    let costly = String::from_utf8_lossy(&sealed).replacen(&line, &more, 1).into_bytes();
    assert!(matches!(open(&costly, &passphrase("correct horse")), Err(Unlock::Failed(_))));
}

#[test]
fn a_failure_takes_away_the_files_it_wrote() {
    let state = fixtures::scratch("keys-cut");
    // The certificate's temporary name is taken by a folder, so writing it
    // fails after the key's file was written.
    std::fs::create_dir(state.join("pk.pem.partial")).unwrap();
    let why = create(&state, "tower", MADE, &passphrase("one"), QUICK);
    assert!(why.is_err());
    assert!(!state.join("pk.key.age").exists());
}

#[test]
fn a_long_host_name_is_cut_so_that_the_name_fits_and_keeps_its_ending() {
    let host = "h".repeat(100);
    for role in Role::ALL {
        let name = common_name(&host, role, MADE);
        assert_eq!(name.chars().count(), MAX_COMMON_NAME);
        assert!(name.ends_with(&format!(" Secure Boot {} 2026-12-04", role.label())), "{name}");
    }
    assert_eq!(common_name("", Role::Pk, MADE), "Secure Boot PK 2026-12-04");
    assert_eq!(common_name("tower", Role::Kek, MADE), "tower Secure Boot KEK 2026-12-04");
}
