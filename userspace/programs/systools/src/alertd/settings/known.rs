// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor's schema of alerts.toml (`userspace/schemas/alerts.json`),
//! held to the reader here. A test that fails after a setting is added or
//! changed asks for the same in the schema.

use std::collections::BTreeSet;

use text_checks::Kind;
use text_checks::testing::{Difference, Schema, examples, hold};

use super::{EMAIL_KEYS, WEBHOOK_KEYS, read_settings};

fn read(text: &str) -> Result<(), String> {
    let (_, wrong) = read_settings(text, "server");
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

const DIFFERENCES: &[Difference] = &[];

#[test]
fn the_schema_of_alerts_toml_has_the_keys_the_reader_takes() {
    let schema = Schema::of("alerts");
    let owned = |keys: &[&str]| keys.iter().map(|key| (*key).to_string()).collect::<BTreeSet<_>>();
    assert_eq!(schema.keys(""), owned(&["email", "webhook", "push"]));
    assert_eq!(schema.keys("email"), owned(&EMAIL_KEYS));
    assert_eq!(schema.keys("webhook"), owned(&WEBHOOK_KEYS));
    assert_eq!(schema.keys("push"), owned(&["private"]));
}

#[test]
fn the_schema_of_alerts_toml_is_held_to_its_reader() {
    let mut files = examples("alerts.toml.5", |block| block.starts_with('['));
    files.push(
        "[email]\nto = [\"ops@example.com\", \"me@example.org\"]\nfrom = \"a@server.example.com\"\n\
         server = \"smtp.example.com\"\nport = 465\nuser = \"a\"\npassword = \"p\"\n\
         ca = \"/system/settings/ssl/mail-ca.pem\"\nseverity = \"critical\"\ncleared = false\n\
         about = [\"data\", \"hardware\"]\n\n[[webhook]]\nkind = \"matrix\"\n\
         url = \"https://matrix.example.org\"\ntoken = \"syt\"\nroom = \"!abc:example.org\"\n\n\
         [[webhook]]\nkind = \"json\"\nurl = \"http://192.168.1.5/hook\"\n\n\
         [[webhook]]\nkind = \"slack\"\nurl = \"https://hooks.slack.com/T/B/x\"\n\n\
         [push]\nprivate = [\"10.0.2.0/24\", \"fd00::/8\"]\n"
            .into(),
    );
    hold(&Schema::of("alerts"), Kind::Toml, &files, read, DIFFERENCES);
}
