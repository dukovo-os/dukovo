// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Face, Index, IndexError, Style, format};

fn face(family: &str, style: Style, weight: u16, file: &str, scripts: &[&[u8; 4]]) -> Face {
    Face {
        family: family.into(),
        style,
        weight,
        width: 5,
        scripts: scripts.iter().map(|&&tag| tag).collect(),
        file: file.into(),
        index: 0,
        monospace: false,
    }
}

fn sample() -> Index {
    let mut cjk = face(
        "Noto Sans CJK JP",
        Style::Normal,
        400,
        "noto-cjk/NotoSansCJK.ttc",
        &[b"Hani", b"Hira", b"Kana", b"Latn"],
    );
    cjk.index = 1;
    let mut mono = face(
        "JetBrains Mono",
        Style::Normal,
        400,
        "jetbrains-mono/Regular.ttf",
        &[b"Cyrl", b"Grek", b"Latn"],
    );
    mono.monospace = true;
    Index::new(vec![
        face("Noto Sans", Style::Normal, 700, "noto-sans/Bold.ttf", &[b"Latn"]),
        face("Noto Sans", Style::Italic, 400, "noto-sans/Italic.ttf", &[b"Latn"]),
        face("Noto Sans", Style::Normal, 400, "noto-sans/Regular.ttf", &[b"Latn", b"Grek"]),
        face("Noto Sans Arabic", Style::Oblique, 400, "NotoSansArabic.ttf", &[b"Arab"]),
        cjk,
        mono,
    ])
}

#[test]
fn an_index_reads_back_as_it_was_written() {
    let index = sample();
    let bytes = index.write();
    assert_eq!(Index::read(&bytes).unwrap(), index);
    assert_eq!(Index::read(&bytes).unwrap().write(), bytes);
}

#[test]
fn faces_are_kept_by_family_then_style_and_weight() {
    let index = sample();
    let order: Vec<_> = index.faces().iter().map(|face| (&*face.family, face.weight)).collect();
    assert_eq!(
        order,
        [
            ("JetBrains Mono", 400),
            ("Noto Sans", 400),
            ("Noto Sans", 700),
            ("Noto Sans", 400),
            ("Noto Sans Arabic", 400),
            ("Noto Sans CJK JP", 400),
        ]
    );
    assert_eq!(index.faces()[3].style, Style::Italic);
    assert_eq!(index.faces()[1].scripts, [*b"Grek", *b"Latn"]);
}

#[test]
fn the_same_faces_give_the_same_bytes() {
    let mut faces = sample().faces().to_vec();
    faces.reverse();
    assert_eq!(Index::new(faces).write(), sample().write());
}

#[test]
fn a_family_named_twice_is_stored_once() {
    let bytes = sample().write();
    let family = b"Noto Sans\0";
    let named = bytes.windows(9).filter(|window| window == &&family[..9]).count();
    // "Noto Sans" alone, and inside "Noto Sans Arabic" and "Noto Sans CJK JP".
    assert_eq!(named, 3);
}

#[test]
fn an_empty_index_is_its_header() {
    let bytes = Index::default().write();
    assert_eq!(bytes.len(), 24);
    assert_eq!(&bytes[..8], b"DKFONTIX");
    assert_eq!(Index::read(&bytes).unwrap(), Index::default());
}

#[test]
fn every_truncation_is_refused() {
    let bytes = sample().write();
    for length in 0..bytes.len() {
        assert!(Index::read(&bytes[..length]).is_err(), "{length} bytes of {}", bytes.len());
    }
}

#[test]
fn a_changed_byte_anywhere_is_refused() {
    let bytes = sample().write();
    for at in 0..bytes.len() {
        for flip in [0x01, 0x80, 0xFF] {
            let mut changed = bytes.clone();
            changed[at] ^= flip;
            assert!(Index::read(&changed).is_err(), "byte {at} changed by {flip:#x}");
        }
    }
}

#[test]
fn a_byte_past_the_strings_is_refused() {
    let mut bytes = sample().write();
    bytes.push(0);
    assert!(matches!(Index::read(&bytes), Err(IndexError::Malformed(_))));
}

#[test]
fn another_version_is_refused_by_number() {
    let mut bytes = sample().write();
    bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
    let error = Index::read(&bytes).unwrap_err();
    assert!(matches!(error, IndexError::Version(2)));
    assert!(error.to_string().contains("version 2"), "{error}");
}

#[test]
fn counts_past_any_index_are_refused_without_allocating() {
    let mut bytes = Index::default().write();
    bytes[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(Index::read(&bytes), Err(IndexError::Malformed(_))));
}

/// Bytes the writer would give for `faces` as they are, unsorted and
/// unchecked, with a checksum that matches: what only the reader's own
/// checks can refuse.
fn written(faces: &[Face]) -> Vec<u8> {
    format::write(faces)
}

#[test]
fn faces_out_of_order_are_refused() {
    let faces = sample().faces().to_vec();
    let swapped = [faces[1].clone(), faces[0].clone()];
    assert!(matches!(Index::read(&written(&swapped)), Err(IndexError::Malformed(_))));
    let twice = [faces[0].clone(), faces[0].clone()];
    assert!(matches!(Index::read(&written(&twice)), Err(IndexError::Malformed(_))));
}

#[test]
fn a_file_outside_the_fonts_folder_is_refused() {
    for file in ["../etc/passwd", "/etc/passwd", "./a.ttf", ""] {
        let faces = [face("Evil", Style::Normal, 400, file, &[])];
        let error = Index::read(&written(&faces)).unwrap_err();
        assert!(error.to_string().contains("inside the fonts folder"), "{file:?}: {error}");
    }
}

#[test]
fn scripts_that_are_not_tags_are_refused() {
    for scripts in [&[b"Ar1b"][..], &[b"Latn", b"Arab"], &[b"Latn", b"Latn"]] {
        let faces = [face("Odd", Style::Normal, 400, "odd.ttf", scripts)];
        assert!(Index::read(&written(&faces)).is_err(), "{scripts:?}");
    }
}

#[test]
fn a_face_with_no_family_is_refused() {
    let faces = [face("", Style::Normal, 400, "nameless.ttf", &[])];
    assert!(Index::read(&written(&faces)).is_err());
}

/// The test fonts, in a folder of their own that the test removes.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("font-index-{}-{name}", std::process::id()));
        // A folder left by a run that stopped early is no use to this one.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn put(&self, file: &str, bytes: &[u8]) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The folder is in the temporary folder, which the system empties.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_font(path: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)).unwrap()
}

#[test]
fn a_scan_lists_every_face_below_the_folder() {
    let folder = Folder::new("scan");
    folder.put(
        "noto-sans/NotoSans-Ascii.ttf",
        &test_font("dukui/dukui-render/testdata/NotoSans-Ascii.ttf"),
    );
    let arabic = test_font("dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf");
    folder.put("noto-sans-arabic/deeper/NotoSansArabic.TTF", &arabic);
    folder
        .put("JetBrainsMono.ttf", &test_font("dukui/dukui-text/testdata/JetBrainsMono-Subset.ttf"));
    folder.put("README", b"not a font, and not named as one");
    let index = Index::scan(&folder.0).unwrap();
    let faces: Vec<_> = index
        .faces()
        .iter()
        .map(|face| (&*face.family, face.file.to_str().unwrap(), &face.scripts[..], face.monospace))
        .collect();
    assert_eq!(
        faces,
        [
            ("JetBrains Mono", "JetBrainsMono.ttf", &[*b"Latn"][..], true),
            ("Noto Sans", "noto-sans/NotoSans-Ascii.ttf", &[*b"Latn"][..], false),
            (
                "Noto Sans Arabic",
                "noto-sans-arabic/deeper/NotoSansArabic.TTF",
                &[*b"Arab"][..],
                false
            ),
        ]
    );
    for face in index.faces() {
        assert_eq!((face.style, face.weight, face.width, face.index), (Style::Normal, 400, 5, 0));
    }
    let again = Index::read(&index.write()).unwrap();
    assert_eq!(again, index);
}

#[test]
fn a_damaged_font_file_stops_the_scan_and_is_named() {
    let folder = Folder::new("damaged");
    let mut font = test_font("dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
    font.truncate(40);
    folder.put("fonts/Broken.ttf", &font);
    let error = Index::scan(&folder.0).unwrap_err();
    assert!(matches!(error, IndexError::Font(..)));
    assert!(error.to_string().starts_with("fonts/Broken.ttf: "), "{error}");
}

#[test]
fn a_missing_folder_is_named() {
    let error = Index::scan(Path::new("/no/such/fonts")).unwrap_err();
    assert!(error.to_string().starts_with("/no/such/fonts: "), "{error}");
}

#[test]
fn a_description_needs_a_path_the_index_can_keep() {
    let font = test_font("dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
    assert_eq!(crate::describe(&font, Path::new("a/b.ttf")).unwrap().len(), 1);
    for file in ["/abs.ttf", "../up.ttf", ""] {
        assert!(crate::describe(&font, Path::new(file)).is_err(), "{file:?}");
    }
}
