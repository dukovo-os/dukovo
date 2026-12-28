// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::minisign::SecretKey;
use crate::signed::{self, FolderTarget, SIGNED_BY};
use crate::zip;

const SANS: &[u8] = include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
const ARABIC: &[u8] =
    include_bytes!("../../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf");
const LICENSE: &[u8] = b"SIL OPEN FONT LICENSE\n";

fn manifest_text() -> String {
    r#"{
  "manifest_version": 2,
  "id": "org.example.fonts",
  "name": "Fonts",
  "summary": "Fonts for more scripts.",
  "version": "1.0.0",
  "publisher": { "name": "Example" },
  "license": "OFL-1.1",
  "requires_os": "1.0",
  "architectures": ["x86_64"],
  "programs": {},
  "icon": "resources/icon.svg",
  "entries": { "fonts": { "folder": "fonts" } }
}
"#
    .into()
}

fn manifest() -> Manifest {
    signed::parse_manifest(manifest_text().as_bytes()).unwrap()
}

/// The files of a bundle that is as it should be, with its index.
fn good() -> Vec<(String, Vec<u8>, bool)> {
    let mut files = vec![
        ("fonts/OFL.txt".to_string(), LICENSE.to_vec(), false),
        ("fonts/arabic/Arabic.ttf".to_string(), ARABIC.to_vec(), false),
        ("fonts/Sans.ttf".to_string(), SANS.to_vec(), false),
    ];
    let index = index_for(&files).unwrap();
    files.push(("fonts/index".into(), index, false));
    files
}

fn index_for(files: &[(String, Vec<u8>, bool)]) -> Result<Vec<u8>, Vec<Flaw>> {
    let listed: Vec<_> =
        files.iter().map(|(path, bytes, runs)| (path.clone(), bytes.len() as u64, *runs)).collect();
    let read = |path: &str| Ok(files.iter().find(|(name, ..)| name == path).unwrap().1.clone());
    index_of(&manifest(), &listed, &read).map(|index| index.expect("the bundle brings fonts"))
}

/// A `.dkv` file of the files `files`, signed as whoever made them pleases.
fn packed(files: &[(String, Vec<u8>, bool)]) -> Vec<u8> {
    let mut files = files.to_vec();
    files.push((MANIFEST.into(), manifest_text().into_bytes(), false));
    let mut listed: Vec<_> = files
        .iter()
        .map(|(path, bytes, _)| sums::Entry { path: path.clone(), sha256: sums::sha256(bytes) })
        .collect();
    let list = sums::write(&mut listed);
    let mut random = [7; 40];
    random[0] = 8;
    let key = SecretKey::generate(&random).unwrap();
    let by = format!("{SIGNED_BY}{}", key.public().encoded());
    let signature = key.sign(list.as_bytes(), &by, "as I please").file();
    files.push((sums::LIST.into(), list.into_bytes(), false));
    files.push((sums::SIGNATURE.into(), signature.into_bytes(), false));
    let mut writer = zip::Writer::new(Vec::new());
    for (path, data, executable) in &files {
        writer.add(&zip::Input { path, executable: *executable, data }).unwrap();
    }
    writer.finish().unwrap()
}

/// Why the bundle that is [`good`] but for `change` is not unpacked.
fn refusal(change: impl Fn(&mut Vec<(String, Vec<u8>, bool)>)) -> String {
    let mut files = good();
    change(&mut files);
    signed::check_archive(&packed(&files)[..]).unwrap_err()
}

fn put(files: &mut Vec<(String, Vec<u8>, bool)>, path: &str, bytes: &[u8]) {
    files.retain(|(name, ..)| name != path);
    files.push((path.into(), bytes.to_vec(), false));
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("dkv-fonts-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_bundle_of_fonts_is_unpacked_when_its_index_is_that_of_its_fonts() {
    let out = Scratch::new("good");
    let mut target = FolderTarget(&out.0);
    signed::unpack(&packed(&good())[..], Some(&mut target)).unwrap();
    let index = Index::read(&fs::read(out.0.join("fonts/index")).unwrap()).unwrap();
    let files: Vec<_> = index.faces().iter().map(|face| face.file.to_str().unwrap()).collect();
    assert_eq!(files, ["Sans.ttf", "arabic/Arabic.ttf"]);
    signed::check_folder(&out.0).unwrap();
}

#[test]
fn an_index_that_says_other_than_the_fonts_is_refused() {
    let lying = |change: fn(&mut font_index::Face)| {
        let index = Index::read(&index_for(&good()[..3]).unwrap()).unwrap();
        let mut faces = index.faces().to_vec();
        change(&mut faces[0]);
        let index = Index::new(faces).write();
        refusal(|files| put(files, "fonts/index", &index))
    };
    let other = "fonts/index: it does not say what is in the fonts";
    assert!(lying(|face| face.family = "Noto Sans Mono".into()).starts_with(other));
    assert!(lying(|face| face.scripts.push(*b"Hani")).starts_with(other));
    assert!(lying(|face| face.weight = 700).starts_with(other));
    // Names that lead out of the folder, which a program would open.
    assert!(lying(|face| face.file = "../../notes/secret.ttf".into()).starts_with(other));
    assert!(lying(|face| face.file = "/system/settings/passwd".into()).starts_with(other));
    let none = refusal(|files| files.retain(|(name, ..)| name != "fonts/index"));
    assert!(none.contains("the index of its fonts is not there"), "{none}");
    let noise = refusal(|files| put(files, "fonts/index", b"DKFONTIX"));
    assert!(noise.starts_with(other), "{noise}");
}

#[test]
fn an_index_of_another_version_is_named_with_what_writes_it() {
    let why = refusal(|files| {
        let index = files.iter_mut().find(|(name, ..)| name == "fonts/index").unwrap();
        index.1[8..12].copy_from_slice(&9u32.to_le_bytes());
    });
    assert!(why.contains("version 9") && why.contains("dukovo pack"), "{why}");
}

#[test]
fn a_font_that_the_index_leaves_out_or_that_is_damaged_is_refused() {
    let more = refusal(|files| put(files, "fonts/More.ttf", SANS));
    assert!(more.contains("does not say what is in the fonts"), "{more}");
    let cut = refusal(|files| put(files, "fonts/Sans.ttf", &SANS[..SANS.len() / 2]));
    assert!(cut.starts_with("fonts/"), "{cut}");
    let noise = refusal(|files| put(files, "fonts/Sans.ttf", b"#!/bin/sh\n"));
    assert!(noise.contains("fonts/Sans.ttf: it is no font"), "{noise}");
}

#[test]
fn a_bundle_of_fonts_holds_nothing_that_runs_and_nothing_else() {
    let runs = refusal(|files| files[2].2 = true);
    assert!(runs.contains("fonts/Sans.ttf: it is marked as a program"), "{runs}");
    for path in ["bin/tool", "share/data.bin", "fonts.txt", "fontsmore/A.ttf", "commands/a.toml"] {
        let why = refusal(|files| put(files, path, b"x"));
        assert!(why.starts_with(&format!("{path}: a bundle that brings fonts")), "{why}");
    }
    for (path, words) in [
        ("fonts/Sans.woff2", "for web pages"),
        ("fonts/old.pfb", "does not read"),
        ("fonts/fonts.conf", "holds .ttf"),
        ("fonts/.DS_Store", "holds .ttf"),
        ("fonts/deeper/index", "holds .ttf"),
    ] {
        let why = refusal(|files| put(files, path, b"x"));
        assert!(why.starts_with(path) && why.contains(words), "{why}");
    }
    let mut files = good();
    put(&mut files, "resources/icon.svg", b"<svg/>");
    put(&mut files, "licenses/OFL.txt", LICENSE);
    put(&mut files, "i18n/de/app.ftl", b"app-name = Schriften\n");
    signed::check_archive(&packed(&files)[..]).unwrap();
}

#[test]
fn what_is_too_big_is_refused_by_its_size_before_it_is_read() {
    let manifest = manifest();
    let one = |path: &str, size: u64| {
        let files = [(path, size, false)];
        layout(&manifest, files).first().map(|flaw| flaw.why.clone()).unwrap_or_default()
    };
    assert_eq!(one("fonts/A.ttf", gather::FILE_BYTES_MAX), "");
    assert!(one("fonts/A.ttf", gather::FILE_BYTES_MAX + 1).contains("64 MiB"));
    assert!(one("fonts/index", u64::MAX).contains("bigger than the index"));
    assert!(one("fonts/OFL.txt", TEXT_MAX + 1).contains("a MiB"));
    let names: Vec<String> = (0..=gather::FILES_MAX).map(|n| format!("fonts/{n}.ttf")).collect();
    let flaws = layout(&manifest, names.iter().map(|name| (&**name, 1, false)));
    assert_eq!(flaws.len(), 1, "{flaws:?}");
    let whole = names.iter().take(9).map(|name| (&**name, gather::FILE_BYTES_MAX, false));
    assert!(layout(&manifest, whole)[0].why.contains("512 MiB"));
    assert!(layout(&manifest, [("fonts/OFL.txt", 9, false)])[0].why.contains("no font"));
}

#[test]
fn each_thing_wrong_is_told_by_its_file() {
    let mut files = good();
    files.pop();
    put(&mut files, "fonts/Sans.woff", b"wOFF");
    put(&mut files, "fonts/Cut.ttf", &SANS[..99]);
    put(&mut files, "notes.md", b"x");
    let flaws = index_for(&files).unwrap_err();
    let mut named: Vec<&str> = flaws.iter().map(|flaw| flaw.file.as_str()).collect();
    named.sort_unstable();
    assert_eq!(named, ["fonts/Cut.ttf", "fonts/Sans.woff", "notes.md"], "{flaws:?}");
}

#[test]
fn signing_writes_the_index_and_refuses_what_an_install_would() {
    let bundle = Scratch::new("sign");
    let write = |path: &str, bytes: &[u8]| {
        let path = bundle.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    write(MANIFEST, manifest_text().as_bytes());
    write("resources/icon.svg", b"<svg/>");
    write("fonts/Sans.ttf", SANS);
    // One that is there says nothing: it is made anew.
    write("fonts/index", b"of last week");
    let mut random = [1; 40];
    random[0] = 2;
    let key = SecretKey::generate(&random).unwrap();
    let sign = || signed::sign_folder(&bundle.0, &key, 0, "2026-12-28T00:00:00Z");
    sign().unwrap();
    let mut file = Vec::new();
    signed::pack(&bundle.0, &mut file).unwrap();
    signed::check_archive(&file[..]).unwrap();
    write("fonts/Cut.ttf", &SANS[..99]);
    assert!(sign().unwrap_err().starts_with("fonts/Cut.ttf: "));
}
