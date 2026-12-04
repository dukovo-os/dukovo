// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::secureboot::fixtures;
use crate::util;

fn file(name: &str, text: &[u8], mode: u32) -> std::path::PathBuf {
    let path = fixtures::scratch(name).join("passphrase");
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn an_empty_passphrase_and_two_that_differ_are_refused() {
    assert!(Passphrase::new(Vec::new()).unwrap_err().contains("empty"));
    assert!(Passphrase::of_pair(b"one".to_vec(), b"two".to_vec()).unwrap_err().contains("differ"));
    assert!(Passphrase::of_pair(Vec::new(), Vec::new()).unwrap_err().contains("empty"));
    assert!(Passphrase::new(vec![0xff, 0xfe]).unwrap_err().contains("UTF-8"));
    assert!(Passphrase::of_pair(b"same".to_vec(), b"same".to_vec()).is_ok());
}

#[test]
fn a_file_is_read_to_its_first_line_when_only_its_owner_may_use_it() {
    let me = util::own_user();
    for mode in [0o600, 0o400] {
        let path = file("passphrase-ok", b"first line\nsecond\n", mode);
        let passphrase = Passphrase::from_file(&path, me).unwrap();
        assert_eq!(passphrase.0, b"first line");
    }
    let path = file("passphrase-no-newline", b"only line", 0o600);
    assert_eq!(Passphrase::from_file(&path, me).unwrap().0, b"only line");
}

#[test]
fn a_file_others_can_use_or_another_user_owns_is_refused_with_the_rule() {
    let me = util::own_user();
    for mode in [0o644, 0o640, 0o620, 0o604, 0o666] {
        let path = file("passphrase-open", b"secret\n", mode);
        let why = Passphrase::from_file(&path, me).unwrap_err();
        assert!(why.contains("group or others") && why.contains(&format!("{mode:04o}")), "{why}");
    }
    let path = file("passphrase-owner", b"secret\n", 0o600);
    let why = Passphrase::from_file(&path, me + 1).unwrap_err();
    assert!(why.contains(&format!("owned by user {}", me + 1)), "{why}");
    assert_eq!(file_refusal(0, 0o600, 0), None);
    assert!(file_refusal(1000, 0o600, 0).unwrap().contains("owned by root"));
}

#[test]
fn an_empty_first_line_a_missing_file_and_a_folder_are_refused() {
    let me = util::own_user();
    let path = file("passphrase-empty", b"\nsecret\n", 0o600);
    assert!(Passphrase::from_file(&path, me).unwrap_err().contains("first line"));
    let gone = path.with_file_name("gone");
    assert!(Passphrase::from_file(&gone, me).is_err());
    assert!(Passphrase::from_file(path.parent().unwrap(), me).unwrap_err().contains("not a file"));
}
