// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

fn pair(key: &str, value: &str) -> (String, String) {
    (key.into(), value.into())
}

#[test]
fn about_round_trip() {
    let about = About {
        name: Some("Dukovo Server".into()),
        version: Some("1.2.0".into()),
        date: Some("2026-12-04".into()),
        kind: Kind::Live,
        other: vec![pair("channel", "stable"), pair("empty", "")],
    };
    let text = write(&about).unwrap();
    assert_eq!(
        text,
        "format=1\nname=Dukovo Server\nversion=1.2.0\ndate=2026-12-04\nkind=live\n\
         channel=stable\nempty=\n"
    );
    assert_eq!(parse(text.as_bytes()), Ok(about));
    for kind in [Kind::Slot, Kind::Live, Kind::Tests] {
        let about = About { name: None, version: None, date: None, kind, other: Vec::new() };
        assert_eq!(parse(write(&about).unwrap().as_bytes()), Ok(about));
    }
}

#[test]
fn about_keeps_keys_it_does_not_know_and_reads_lines_in_any_order() {
    let about = parse(b"kind=tests\nfuture=a=b\nversion=7\nformat=1\nfuture=again\n").unwrap();
    assert_eq!(about.kind, Kind::Tests);
    assert_eq!(about.version.as_deref(), Some("7"));
    assert_eq!(about.other, [pair("future", "a=b"), pair("future", "again")]);
    // A key given twice takes the last value.
    assert_eq!(parse(b"format=1\nkind=slot\nname=a\nname=b").unwrap().name.as_deref(), Some("b"));
}

#[test]
fn about_refuses_unknown_format() {
    assert_eq!(parse(b"format=2\nkind=slot\n"), Err(AboutError::UnknownFormat));
    assert_eq!(parse(b"format=\nkind=slot\n"), Err(AboutError::UnknownFormat));
    assert_eq!(parse(b"format=1\nformat=2\nkind=slot\n"), Err(AboutError::UnknownFormat));
    assert_eq!(parse(b"kind=slot\nname=x\n"), Err(AboutError::MissingFormat));
    assert_eq!(parse(b""), Err(AboutError::MissingFormat));
}

#[test]
fn about_refuses_text_it_cannot_read() {
    assert_eq!(parse(b"format=1\n"), Err(AboutError::MissingKind));
    assert_eq!(parse(b"format=1\nkind=server\n"), Err(AboutError::UnknownKind));
    assert_eq!(parse(b"format=1\nkind=slot\nno equals sign\n"), Err(AboutError::BadLine(3)));
    assert_eq!(parse(b"format=1\n=value\nkind=slot\n"), Err(AboutError::BadLine(2)));
    assert_eq!(parse(b"format=1\n\nkind=slot\n"), Err(AboutError::BadLine(2)));
    assert_eq!(parse(b"format=1\nname=\xff\n"), Err(AboutError::NotUtf8));
}

#[test]
fn about_refuses_to_write_what_it_could_not_read_back() {
    let about = |name: &str, key: &str| About {
        name: Some(name.into()),
        version: None,
        date: None,
        kind: Kind::Slot,
        other: vec![pair(key, "x")],
    };
    assert_eq!(write(&about("two\nlines", "k")), Err(AboutError::Unwritable("name".into())));
    assert_eq!(write(&about("n", "a=b")), Err(AboutError::Unwritable("a=b".into())));
    assert_eq!(write(&about("n", "")), Err(AboutError::Unwritable(String::new())));
    assert_eq!(write(&about("n", "k\r")), Err(AboutError::Unwritable("k\r".into())));
}
