// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::secureboot::fixtures::{self, Carry, hash_list};

fn carry_one(test: &str) -> PathBuf {
    let dir = fixtures::scratch(test);
    let list = fixtures::payload(Key::Dbx, &hash_list(&[1, 2]));
    let files = [
        Carry {
            name: "dbx.auth",
            bytes: &list,
            kind: "update",
            variable: "dbx",
            date: Some("2026-09-09"),
        },
        Carry {
            name: "kek.der",
            bytes: b"a certificate",
            kind: "certificate",
            variable: "kek",
            date: None,
        },
    ];
    fixtures::carry(&dir, &files);
    dir
}

#[test]
fn a_system_with_no_manifest_carries_nothing() {
    let dir = fixtures::scratch("none");
    assert!(Carried::read(&dir).unwrap().is_none());
}

#[test]
fn the_updates_of_a_variable_come_with_the_manifest_s_date() {
    let carried = Carried::read(&carry_one("updates")).unwrap().unwrap();
    let lists = carried.updates_of(Key::Dbx).unwrap();
    assert_eq!((lists.len(), lists[0].date.as_str(), lists[0].entries.len()), (1, "2026-09-09", 2));
    assert!(carried.updates_of(Key::Db).unwrap().is_empty());
    assert_eq!(carried.certificate("kek.der").unwrap(), b"a certificate");
    assert!(
        carried.certificate("other.der").unwrap_err().contains("lists no certificate other.der")
    );
}

#[test]
fn a_file_whose_bytes_changed_is_refused() {
    let dir = carry_one("changed");
    std::fs::write(dir.join("microsoft/kek.der"), b"another").unwrap();
    let carried = Carried::read(&dir).unwrap().unwrap();
    let why = carried.certificate("kek.der").unwrap_err();
    assert!(why.contains("kek.der is not the file the manifest lists"), "{why}");
}

#[test]
fn a_manifest_that_does_not_read_or_is_too_new_is_refused() {
    let dir = carry_one("bad");
    let path = dir.join("microsoft/manifest.json");
    std::fs::write(&path, "{").unwrap();
    assert!(Carried::read(&dir).unwrap_err().contains("manifest.json"));
    std::fs::write(&path, r#"{"format":2,"source":"","commit":"","files":[]}"#).unwrap();
    assert!(Carried::read(&dir).unwrap_err().contains("format 2"));
    let unknown = r#"{"format":1,"source":"","commit":"","files":[{"name":"x","sha256":"","kind":"update","variable":"pk"}]}"#;
    std::fs::write(&path, unknown).unwrap();
    assert!(Carried::read(&dir).unwrap_err().contains("names the variable pk of x"));
}

#[test]
fn dukovo_s_own_dbx_updates_are_those_named_dbx_in_updates() {
    let dir = carry_one("own");
    let updates = dir.join("updates");
    std::fs::create_dir_all(&updates).unwrap();
    let list = fixtures::payload(Key::Dbx, &hash_list(&[7]));
    std::fs::write(updates.join("dbx-key-lost.auth"), &list).unwrap();
    std::fs::write(updates.join("db-add-ca.auth"), &list).unwrap();
    let carried = Carried::read(&dir).unwrap().unwrap();
    let own = carried.own_dbx_updates().unwrap();
    assert_eq!(own.len(), 1);
    assert_eq!((own[0].name.as_str(), own[0].date.as_str()), ("dbx-key-lost.auth", "2026-09-09"));
    assert_eq!(carried.revocation_lists().unwrap().len(), 2);
    std::fs::write(updates.join("dbx-bad.auth"), b"x").unwrap();
    assert!(carried.own_dbx_updates().is_err());
}
