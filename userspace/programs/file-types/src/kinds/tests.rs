// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::HashMap;
use std::path::Path;

use super::source::{Row, of_class, pattern};
use super::*;
use crate::{HEAD, system};

/// The system's icons.
const ICONS: &str = include_str!("../../../dukui/dukui-render/icons/index.toml");

/// Files, a line each: a name, the type it tells or `-`, the first bytes
/// with what is no letter written as Rust writes it, and the type they tell
/// or `-`, with a tab between.
const FILES: &str = include_str!("files.txt");

/// The list as its files have it.
fn rows() -> Vec<Row> {
    source::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../types")).expect("it reads")
}

/// The type a file's name tells, or its first bytes.
fn name(kind: Option<&Kind>) -> &str {
    kind.map_or("-", Kind::name)
}

#[test]
fn what_is_built_in_is_what_the_files_say() {
    let rows = rows();
    assert_eq!(system().iter().count(), rows.len());
    for (kind, row) in system().iter().zip(rows) {
        let name = kind.name();
        assert_eq!((name, kind.words(), kind.icon()), (&*row.name, &*row.words, &*row.icon));
        assert_eq!(kind.class().word(), row.class, "{name}");
        assert_eq!(kind.parent.map(Place::word), row.parent.as_deref(), "{name}");
        assert_eq!(format!("{:?}", kind.acts()), format!("{:?}", row.acts), "{name}");
        assert!(kind.also().eq(row.also), "{name}");
        assert!(kind.endings().eq(row.endings), "{name}");
        assert!(kind.starts.words().eq(row.text), "{name}");
        assert!(kind.patterns().eq(row.bytes), "{name}");
    }
}

#[test]
fn every_kind_is_whole_and_stands_for_itself() {
    let list = system();
    assert!(list.kinds.len() >= 880, "{} kinds", list.kinds.len());
    for own in [TEXT, SCRIPT] {
        assert_eq!(list.by_type(own).map(Kind::name), Some(own));
    }
    let mut words = HashMap::new();
    for (kind, row) in list.iter().zip(rows()) {
        let name = kind.name();
        for own in std::iter::once(&row.name).chain(&row.also) {
            assert!(is_type(own), "{own}");
            assert_eq!(list.by_type(own), Some(kind), "{own} is there twice");
        }
        assert!(!name.starts_with("inode/") && name != ANYTHING, "{name} is no kind of file");
        let other = words.insert(kind.words().to_lowercase(), name);
        assert_eq!(other, None, "{name}: {}", kind.words());
        assert!(
            kind.words().starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()),
            "{name}"
        );
        assert!(kind.words().chars().count() <= 40, "{name}: {}", kind.words());
        let icon = kind.icon();
        assert!(ICONS.contains(&format!("\nname = \"{icon}\"\n")), "{name}: no icon {icon}");
        for ending in &row.endings {
            let plain =
                |b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'+' | b'-' | b'_' | b'#');
            assert!(ending.bytes().all(plain), "{name}: {ending}");
            assert_eq!(list.by_ending(ending), Some(kind), "the ending {ending} is there twice");
        }
        for name in &row.names {
            assert_eq!(*name, name.to_ascii_lowercase());
            assert_eq!(list.by_name(name), Some(kind), "the name {name} is there twice");
        }
        for interpreter in &row.interpreters {
            assert_eq!(kind.acts(), Some(Acts::Script), "{name}");
            assert_eq!(
                list.by_interpreter(interpreter),
                Some(kind),
                "{interpreter} is there twice"
            );
        }
        assert_eq!(kind.acts().is_some(), acts_as_its_class(kind), "{name}");
    }
}

/// Whether `kind` is in the class of what acts, or is a script or a link,
/// which stand where a person looks for them.
fn acts_as_its_class(kind: &Kind) -> bool {
    kind.class() == Class::Program || matches!(kind.acts(), Some(Acts::Script | Acts::Link))
}

/// Whether `name` is a media type as one is registered.
fn is_type(name: &str) -> bool {
    let is_part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && part
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'+' | b'-' | b'_'))
    };
    name.len() <= 127
        && name.split_once('/').is_some_and(|(group, own)| is_part(group) && is_part(own))
}

/// A short file that begins as `pattern` says.
fn example(pattern: &[u8]) -> Vec<u8> {
    let (mut head, mut rest) = (Vec::new(), pattern);
    while let [low, high, length, after @ ..] = rest {
        let (run, after) = after.split_at(usize::from(*length));
        head.resize(usize::from(u16::from_le_bytes([*low, *high])), 0);
        head.extend(run);
        rest = after;
    }
    if !first_bytes::weight(pattern, &head).is_some_and(first_bytes::tells_of_text) {
        head.push(0);
    }
    head
}

#[test]
fn every_kind_is_told_by_how_it_begins() {
    let list = system();
    for kind in list.iter() {
        for pattern in kind.patterns() {
            assert_eq!(list.by_head(&example(pattern)), Some(kind), "{pattern:?}");
        }
        for start in kind.starts.words() {
            assert_eq!(list.by_head(start.as_bytes()), Some(kind), "{start}");
        }
    }
}

#[test]
fn a_kind_is_a_kind_of_what_the_list_has() {
    let list = system();
    for kind in list.iter() {
        if let Some(parent) = kind.parent.map(Place::word) {
            let parent = list.by_type(parent).unwrap_or_else(|| panic!("there is no {parent}"));
            assert!(parent.has_apps(), "{}", kind.name());
        }
        let types = list.opened_as(kind.name());
        assert!(types.len() < PARENTS_MAX, "{types:?}");
        assert_eq!(types.last().map(|last| &**last), Some(ANYTHING));
        let mut once = types.clone();
        once.dedup();
        assert_eq!(once, types);
    }
    assert_eq!(
        list.opened_as("text/x-python"),
        ["text/x-python", "text/plain", "text/*", ANYTHING]
    );
    assert_eq!(list.opened_as("image/jpg"), ["image/jpeg", "image/*", ANYTHING]);
    assert_eq!(list.opened_as("application/x-own"), ["application/x-own", ANYTHING]);
    assert_eq!(list.opened_as(ANYTHING), [ANYTHING]);
}

#[test]
fn a_type_that_an_app_brings_opens_as_its_parents_do() {
    let list = system();
    let parent = |name: &str| match name {
        "application/x-own" => Some("text/x-python"),
        "image/x-own" => Some("application/x-own"),
        "model/x-own" => Some(ANYTHING),
        "video/x-a" => Some("video/x-b"),
        "video/x-b" => Some("video/x-a"),
        _ => None,
    };
    let opened = |name| list.opened_as_brought(name, parent);
    assert_eq!(
        opened("image/x-own"),
        [
            "image/x-own",
            "application/x-own",
            "text/x-python",
            "text/plain",
            "image/*",
            "text/*",
            ANYTHING
        ]
    );
    assert_eq!(opened("model/x-own"), ["model/x-own", "model/*", ANYTHING]);
    assert_eq!(opened("video/x-a"), ["video/x-a", "video/x-b", "video/*", ANYTHING]);
    assert_eq!(opened("image/jpg"), list.opened_as("image/jpeg"));
}

#[test]
fn files_are_known_by_name_and_by_first_bytes() {
    let list = system();
    let (mut files, mut wrong) = (0, Vec::new());
    for line in FILES.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let parts: Vec<&str> = line.split('\t').collect();
        let [file, by_name, head, by_head] = parts[..] else { panic!("{line}") };
        let head = unescaped(head);
        assert!(head.len() <= HEAD, "{file}");
        let told = (name(list.by_name(file)), name(list.by_head(&head)));
        if told != (by_name, by_head) {
            wrong.push(format!("{file} is told as {told:?}, not {:?}", (by_name, by_head)));
        }
        files += 1;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(files >= 300, "{files} files");
}

/// The bytes that `slice::escape_ascii` wrote as `text`.
fn unescaped(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let (byte, after) = match (first, after) {
            (b'\\', [b'x', high, low, after @ ..]) => {
                let digits = [*high, *low];
                let digits = str::from_utf8(&digits).expect("two digits");
                (u8::from_str_radix(digits, 16).expect("two digits"), after)
            }
            (b'\\', [b't', after @ ..]) => (b'\t', after),
            (b'\\', [b'n', after @ ..]) => (b'\n', after),
            (b'\\', [b'r', after @ ..]) => (b'\r', after),
            (b'\\', [other, after @ ..]) => (*other, after),
            _ => (*first, after),
        };
        bytes.push(byte);
        rest = after;
    }
    bytes
}

#[test]
fn a_name_tells_in_any_case_and_by_its_longest_ending() {
    let list = system();
    let told = |file: &str| name(list.by_name(file)).to_owned();
    assert_eq!(told("Holiday.JPG"), "image/jpeg");
    assert_eq!(told(".holiday.jpg"), "image/jpeg");
    assert_eq!(told("README"), "text/plain");
    assert_eq!(told("photos-1.2.pkg.tar.zst"), "application/x-alpm-package");
    assert_eq!(told("libz.so.1.3"), "application/x-sharedlib");
    for nothing in [".jpg", "jpg", "jpg.", "", ".", "..", "a.so.b", ".so.1", "a.jpg.", "a.no such"]
    {
        assert_eq!(told(nothing), "-", "{nothing}");
    }
}

#[test]
fn a_script_that_begins_as_a_program_is_that_program() {
    let list = system();
    let of = |file: &str, head: &[u8]| name(list.of(file, head)).to_owned();
    assert_eq!(of("a.sh", b"echo"), "text/x-shellscript");
    assert_eq!(of("a.sh", b"\x7fELF\x02"), "application/x-executable");
    assert_eq!(of("a.py", b"MZ\x90"), "application/vnd.microsoft.portable-executable");
    assert_eq!(of("a.jpg", b"\x7fELF\x02"), "image/jpeg", "the name chooses who opens it");
    assert_eq!(of("a", b"#!/usr/bin/env python3.14\n"), "text/x-python");
    assert_eq!(of("a", b"#!/opt/own/tool\n"), "text/x-script");
    assert_eq!(of("a.2026", b"a note\n"), "text/plain");
    assert_eq!(of("a", b"\0\0\0\0"), "-");
}

#[test]
fn a_list_that_is_damaged_does_not_read() {
    let of = |text: &str| of_class("other", text).map(|rows| rows.len());
    let kind = "icon = \"a\"\n[[kind]]\ntype = \"a/b\"\nwords = \"A\"\n";
    assert_eq!(of(kind), Ok(1));
    for wrong in ["also = 1", "acts = \"runs\"", "bytes = [\"8\"]", "ending = \"a\"", "[["] {
        let why = of(&format!("{kind}{wrong}\n")).expect_err(wrong);
        assert!(why.starts_with("other.toml: "), "{why}");
    }
}

#[test]
fn a_pattern_is_written_as_bytes_characters_and_places() {
    let is = |text: &str, runs: &[u8]| assert_eq!(pattern(text).as_deref(), Ok(runs), "{text}");
    is("89 'PN' .. 0d", b"\0\0\x03\x89PN\x04\0\x01\r");
    is("'a b' @8 'c'", b"\0\0\x03a b\x08\0\x01c");
    is("@260 ce", b"\x04\x01\x01\xce");
    for wrong in ["", "..", "'PNG", "8", "+1", "GG", "@x", "@1024 00", "@99999999999999999999 00"] {
        assert!(pattern(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_class_goes_by_its_word() {
    for class in Class::ALL {
        assert_eq!(Class::of_word(&class.word().to_uppercase()), Some(class));
    }
    assert_eq!(Class::of_word("films"), None);
    assert_eq!(system().class_of("sea.jpeg"), Class::Picture);
    assert_eq!(system().class_of("sea"), Class::Other);
}
