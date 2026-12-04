// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::secureboot::fixtures::{self, Carry, hash_list};

fn args(items: &[&str]) -> Args {
    Args::new("secureboot", items.iter().map(OsString::from).collect())
}

#[test]
fn each_command_takes_the_options_it_names_and_no_others() {
    let found = options(&mut args(&["--yes", "--microsoft"]), &["yes", "microsoft"]).unwrap();
    assert!(found.yes);
    assert_eq!(found.microsoft, Some(true));
    let found = options(&mut args(&["--no-microsoft"]), &["microsoft", "no-microsoft"]).unwrap();
    assert_eq!(found.microsoft, Some(false));
    let found = options(
        &mut args(&["--keep-dukovo", "--keep-microsoft"]),
        &["keep-dukovo", "keep-microsoft"],
    )
    .unwrap();
    assert!(found.keep_dukovo && found.keep_microsoft);

    let refused = options(&mut args(&["--keep-dukovo"]), &["yes"]).err().unwrap();
    assert!(refused.usage && refused.message.contains("--keep-dukovo"), "{}", refused.message);
    assert!(options(&mut args(&["-y"]), &["yes"]).is_err());
}

#[test]
fn the_two_microsoft_flags_may_not_disagree() {
    let allowed = ["microsoft", "no-microsoft"];
    let why = options(&mut args(&["--microsoft", "--no-microsoft"]), &allowed).err().unwrap();
    assert!(why.usage && why.message.contains("opposite"), "{}", why.message);
    assert!(options(&mut args(&["--microsoft", "--microsoft"]), &allowed).is_ok());
}

#[test]
fn a_passphrase_file_is_named_by_the_option_and_operands_are_kept() {
    let found = options(
        &mut args(&["--passphrase-file", "/root/phrase", "cert.pem"]),
        &["passphrase-file"],
    )
    .unwrap();
    assert_eq!(found.passphrase_file.as_deref(), Some(Path::new("/root/phrase")));
    assert_eq!(found.operands, [OsString::from("cert.pem")]);
    let joined =
        options(&mut args(&["--passphrase-file=/root/phrase"]), &["passphrase-file"]).unwrap();
    assert_eq!(joined.passphrase_file.as_deref(), Some(Path::new("/root/phrase")));
    assert!(options(&mut args(&["--passphrase-file"]), &["passphrase-file"]).is_err());
}

#[test]
fn the_newest_list_is_the_one_with_the_latest_date() {
    let dir = fixtures::scratch("newest-list");
    let older = fixtures::payload_on(Key::Dbx, &hash_list(&[1]), (2026, 6, 30));
    let newer = fixtures::payload_on(Key::Dbx, &hash_list(&[1, 2]), (2026, 9, 9));
    let files = [
        Carry {
            name: "dbx-old.auth",
            bytes: &older,
            kind: "update",
            variable: "dbx",
            date: Some("2026-06-30"),
        },
        Carry {
            name: "dbx-new.auth",
            bytes: &newer,
            kind: "update",
            variable: "dbx",
            date: Some("2026-09-09"),
        },
    ];
    fixtures::carry(&dir, &files);
    let carried = Carried::read(&dir).unwrap().unwrap();
    assert_eq!(newest_list(&carried).unwrap().unwrap().name, "dbx-new.auth");
    let none = fixtures::scratch("newest-list-none");
    fixtures::carry(&none, &[]);
    assert!(newest_list(&Carried::read(&none).unwrap().unwrap()).unwrap().is_none());
}

#[test]
fn a_rescue_that_cannot_be_written_is_said_and_does_not_stop_sign() {
    assert_eq!(rescue_said(Ok(false)), None);
    assert_eq!(
        rescue_said(Ok(true)).unwrap(),
        "Rescue of this release, which waited for your signature, is written."
    );
    let said =
        rescue_said(Err(util::fail(String::from("updates.dukovo.org does not answer")))).unwrap();
    assert!(said.contains("is not written (updates.dukovo.org does not answer)"), "{said}");
    assert!(said.ends_with("the next `secureboot sign` writes it."), "{said}");
}
