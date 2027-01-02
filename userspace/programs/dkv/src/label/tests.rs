// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Labels as `of` makes them, and hostile ones.

use std::fs;

use manifest::bundle;

use super::{LAYOUT, Label, of, read};
use crate::minisign::SecretKey;
use crate::signed;
use crate::sums::{self, LIST, SIGNATURE};
use crate::zip::{Archive, Input, Writer};

/// A small app's `.dkv`, signed, made in a folder of the test's own.
fn packed(name: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("dkv-label-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("share")).unwrap();
    let manifest = bundle::template("org.example.hello", "Hello", "Example", "MIT");
    fs::write(dir.join("manifest.json"), manifest).unwrap();
    fs::create_dir_all(dir.join("bin")).unwrap();
    fs::write(dir.join("bin/hello"), b"#!/bin/sh\necho hello\n").unwrap();
    fs::write(dir.join("share/words"), "Hello.\n".repeat(200)).unwrap();
    let key = SecretKey::generate(&[7; 40]).unwrap();
    signed::sign_folder(&dir, &key, 0, "1970-01-01T00:00:00Z").unwrap();
    let mut bytes = Vec::new();
    signed::pack_by_content(&dir, &mut bytes).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    bytes
}

/// The four files of `label`, with their names.
fn parts(label: &[u8]) -> Vec<(String, Vec<u8>)> {
    let archive = Archive::read(label).unwrap();
    let held = archive.entries.iter();
    held.map(|e| (e.path.clone(), archive.read_small(e, 1 << 20).unwrap())).collect()
}

fn zipped(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = Writer::new(Vec::new());
    for (path, data) in parts {
        writer.add(&Input { path, executable: false, data }).unwrap();
    }
    writer.finish().unwrap()
}

/// `label` with `change` done to its file `name`.
fn changed(label: &[u8], name: &str, change: impl FnOnce(String) -> String) -> Vec<u8> {
    let mut parts = parts(label);
    let part = parts.iter_mut().find(|(path, _)| path == name).unwrap();
    part.1 = change(String::from_utf8(part.1.clone()).unwrap()).into_bytes();
    zipped(&parts)
}

fn refused(label: &[u8]) -> String {
    read(label).map(|Label { dkv, .. }| dkv).unwrap_err()
}

#[test]
fn a_label_says_where_each_file_lies_in_the_dkv() {
    let dkv = packed("places");
    let bytes = of(&dkv[..]).unwrap();
    assert_eq!(of(&dkv[..]).unwrap(), bytes, "the same every time");
    let label = read(&bytes[..]).unwrap();
    assert_eq!(label.manifest.id.0, "org.example.hello");
    assert_eq!(label.dkv, dkv.len() as u64);
    assert!(label.files.len() >= 4);
    let archive = Archive::read(&dkv[..]).unwrap();
    for file in &label.files {
        let start = usize::try_from(file.place).unwrap();
        let held = &dkv[start..start + usize::try_from(file.packed).unwrap()];
        let entry = archive.file(&file.path).unwrap();
        let mut whole = Vec::new();
        archive
            .unpack(entry, &mut |chunk| {
                whole.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        assert_eq!(sums::sha256(&whole), file.sha256);
        assert_eq!(whole.len() as u64, file.size);
        assert_eq!(held.len() as u64, entry.packed);
        // The signed list does not say it, and an install by the label has
        // to know which files run.
        assert_eq!(file.executable, entry.executable);
        assert_eq!(file.executable, file.path == "bin/hello", "{}", file.path);
    }
    assert_eq!(label.bytes(), label.files.iter().map(|f| f.size).sum::<u64>());
}

#[test]
fn a_layout_that_could_not_be_is_refused() {
    let label = of(&packed("hostile")[..]).unwrap();
    // The line of the words, which are deflated, with the words from `at` on in other hands.
    let line = |at: usize, word: &str| {
        changed(&label, LAYOUT, |text| {
            let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
            let found = lines.iter_mut().find(|line| line.ends_with(" share/words")).unwrap();
            assert!(found.contains(" deflate "));
            let mut words: Vec<&str> = found.split(' ').collect();
            words[at] = word;
            *found = words.join(" ");
            lines.join("\n") + "\n"
        })
    };
    let most = u64::MAX.to_string();
    assert!(refused(&line(0, "999999999")).contains("outside"));
    assert!(refused(&line(0, &most)).contains("outside"), "a place that overflows");
    assert!(refused(&line(1, &most)).contains("outside"), "a length that overflows");
    assert!(refused(&line(2, &most)).contains("layout"), "a size that overflows");
    assert!(refused(&line(2, "99999999999")).contains("unpack to more"));
    for wrong in ["-1", "+1", "1e3", "", "18446744073709551616"] {
        assert!(refused(&line(0, wrong)).contains("is wrong"), "{wrong:?}");
    }
    assert!(refused(&line(3, "lzma")).contains("is wrong"));
    assert!(refused(&line(4, "folder")).contains("is wrong"));
    assert!(refused(&line(5, "other")).contains("other files"));
    assert!(refused(&line(5, "../../etc/passwd")).contains("other files"));
}

#[test]
fn two_files_at_one_place_are_refused() {
    let label = of(&packed("twice")[..]).unwrap();
    let same = changed(&label, LAYOUT, |text| {
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let (place, _) = lines[1].split_once(' ').unwrap();
        let (_, rest) = lines[2].split_once(' ').unwrap();
        lines[2] = format!("{place} {rest}");
        lines.join("\n") + "\n"
    });
    assert!(refused(&same).contains("lies on another"));
}

#[test]
fn a_layout_has_the_lists_files_and_no_more() {
    let label = of(&packed("count")[..]).unwrap();
    let more = changed(&label, LAYOUT, |text| text + &"0 0 0 stored file x\n".repeat(500_000));
    assert!(refused(&more).contains("more files"));
    let fewer = changed(&label, LAYOUT, |text| {
        text.lines().take(2).flat_map(|line| [line, "\n"]).collect()
    });
    assert!(refused(&fewer).contains("fewer"));
    for layout in ["", "dukovo-layout 1 5", "dukovo-layout 2 5000\n", "dukovo-layout 1 x\n"] {
        assert!(
            refused(&changed(&label, LAYOUT, |_| layout.into())).contains(LAYOUT),
            "{layout:?}"
        );
    }
}

#[test]
fn a_label_is_signed_and_holds_nothing_else() {
    let label = of(&packed("signed")[..]).unwrap();
    let other = changed(&label, LIST, |list| list.replacen("share/words", "share/other", 1));
    assert!(refused(&other).contains(SIGNATURE));
    let other = changed(&label, "manifest.json", |text| text.replace("Hello", "Other"));
    assert!(refused(&other).contains("changed since it was signed"));
    let mut more = parts(&label);
    more.push(("bin/hello".into(), b"#!/bin/sh\n".to_vec()));
    assert!(refused(&zipped(&more)).contains("no such file"));
    for name in [LAYOUT, LIST, SIGNATURE, "manifest.json"] {
        let mut less = parts(&label);
        less.retain(|(path, _)| path != name);
        assert!(refused(&zipped(&less)).contains(name), "{name}");
    }
    assert!(refused(b"not a zip").contains("zip"));
    assert!(refused(&label[..label.len() / 2]).len() > 1);
}
