// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::{Path, PathBuf};
use std::sync::Arc;

use font_index::{Face, Index, Style};

use super::{Entry, Fonts, han_variant, matching, scripts};
use crate::{Options, Shaper, TextStyle, Weight};

const NOTO_SANS: &[u8] = include_bytes!("../../../dukui-render/testdata/NotoSans-Ascii.ttf");
const NOTO_SANS_ARABIC: &[u8] = include_bytes!("../../testdata/NotoSansArabic-Subset.ttf");

/// How upright text looks for its face.
const UPRIGHT: [Style; 3] = [Style::Normal, Style::Oblique, Style::Italic];

fn face(family: &str, style: Style, weight: u16, width: u16, scripts: &[&[u8; 4]]) -> Face {
    Face {
        family: family.to_owned(),
        style,
        weight,
        width,
        scripts: scripts.iter().map(|script| **script).collect(),
        file: PathBuf::from(format!("{family} {weight} {width} {style:?}.ttf")),
        index: 0,
        monospace: false,
    }
}

fn entries(faces: Vec<Face>) -> Vec<Entry> {
    faces.into_iter().enumerate().map(|(file, face)| Entry { face, file, app: false }).collect()
}

/// The weight `matching` chooses among faces of `weights` for `wanted`.
fn chosen(weights: &[u16], wanted: u16) -> Option<u16> {
    let faces = entries(
        weights.iter().map(|&weight| face("Family", Style::Normal, weight, 5, &[])).collect(),
    );
    let at = matching(&faces, (0..faces.len()).collect(), wanted, UPRIGHT)?;
    Some(faces[at].face.weight)
}

/// A folder of its own under the system's temporary folder, removed when
/// dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("dukui-text-{name}-{}", std::process::id()));
        // A folder left by an earlier run that stopped part way is removed
        // first; a missing one is what is wanted.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("the temporary folder is writable");
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Removing it is a courtesy: a leftover folder breaks nothing.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_weight_asked_for_is_chosen_when_there() {
    assert_eq!(chosen(&[300, 400, 600, 700], 600), Some(600));
    assert_eq!(chosen(&[300, 400, 600, 700], 300), Some(300));
}

#[test]
fn weights_between_400_and_500_look_up_to_500_then_down() {
    assert_eq!(chosen(&[300, 500, 700], 400), Some(500));
    assert_eq!(chosen(&[300, 400, 700], 500), Some(400));
    assert_eq!(chosen(&[700, 900], 450), Some(700));
}

#[test]
fn lighter_weights_look_down_then_up() {
    assert_eq!(chosen(&[100, 400, 700], 300), Some(100));
    assert_eq!(chosen(&[400, 700], 200), Some(400));
}

#[test]
fn heavier_weights_look_up_then_down() {
    assert_eq!(chosen(&[400, 700, 900], 600), Some(700));
    assert_eq!(chosen(&[300, 400], 800), Some(400));
}

#[test]
fn normal_width_then_style_come_before_any_weight() {
    let faces = entries(vec![
        face("Family", Style::Italic, 400, 5, &[]),
        face("Family", Style::Normal, 400, 3, &[]),
        face("Family", Style::Normal, 700, 5, &[]),
        face("Family", Style::Oblique, 400, 5, &[]),
        face("Family", Style::Normal, 400, 2, &[]),
        face("Family", Style::Normal, 400, 7, &[]),
    ]);
    assert_eq!(matching(&faces, vec![0, 1, 2, 3], 400, UPRIGHT), Some(2));
    // Normal width before normal style; oblique before italic.
    assert_eq!(matching(&faces, vec![0, 1, 3], 400, UPRIGHT), Some(3));
    // With no normal width, the widest narrower one, then the narrowest
    // wider one.
    assert_eq!(matching(&faces, vec![1, 4, 5], 400, UPRIGHT), Some(1));
    assert_eq!(matching(&faces, vec![5], 400, UPRIGHT), Some(5));
    assert_eq!(matching(&faces, vec![], 400, UPRIGHT), None);
}

#[test]
fn text_names_the_scripts_of_its_letters_in_order() {
    assert_eq!(scripts("Hello, مرحبا 123 world"), [*b"Latn", *b"Arab"]);
    assert_eq!(scripts("漢字とかな"), [*b"Hani", *b"Hira"]);
    assert!(scripts("123 !? \u{301}").is_empty());
}

#[test]
fn han_characters_follow_the_language_then_the_text() {
    assert_eq!(han_variant(Some("ja"), &[*b"Hani"]), "JP");
    assert_eq!(han_variant(Some("ko-KR"), &[*b"Hani"]), "KR");
    assert_eq!(han_variant(Some("zh-Hant"), &[*b"Hani"]), "TC");
    assert_eq!(han_variant(Some("zh_TW"), &[*b"Hani"]), "TC");
    assert_eq!(han_variant(Some("zh-HK"), &[*b"Hani"]), "HK");
    assert_eq!(han_variant(Some("zh"), &[*b"Hani", *b"Hira"]), "SC");
    assert_eq!(han_variant(Some("en"), &[*b"Hani", *b"Kana"]), "JP");
    assert_eq!(han_variant(None, &[*b"Hang", *b"Hani"]), "KR");
    assert_eq!(han_variant(None, &[*b"Hani", *b"Bopo"]), "TC");
    assert_eq!(han_variant(None, &[*b"Hani"]), "SC");
}

#[test]
fn a_fallback_shares_the_most_words_with_the_style_family() {
    let index = Index::new(vec![
        face("Noto Sans", Style::Normal, 400, 5, &[b"Latn"]),
        face("Amiri", Style::Normal, 400, 5, &[b"Arab"]),
        face("Noto Sans Arabic", Style::Normal, 400, 5, &[b"Arab"]),
        face("Noto Serif Arabic", Style::Normal, 400, 5, &[b"Arab"]),
        face("Noto Serif", Style::Normal, 400, 5, &[b"Latn"]),
    ]);
    let fonts = Fonts::from_index(&index, Path::new("/nowhere"));
    let state = fonts.state();
    let family = |primary: &str| {
        let primary = state.best(primary, 400).expect("the family is there");
        let fallback = state.fallback(*b"Arab", None, primary, 400)?;
        Some(state.faces[fallback].face.family.clone())
    };
    assert_eq!(family("Noto Sans").as_deref(), Some("Noto Sans Arabic"));
    assert_eq!(family("Noto Serif").as_deref(), Some("Noto Serif Arabic"));
    assert_eq!(family("Amiri").as_deref(), Some("Amiri"));
    let primary = state.best("Noto Sans", 400).expect("the family is there");
    assert_eq!(state.fallback(*b"Grek", None, primary, 400), None);
}

#[test]
fn han_fallbacks_go_by_the_variant_in_their_name() {
    let index = Index::new(vec![
        face("Noto Sans", Style::Normal, 400, 5, &[b"Latn"]),
        face("Noto Sans CJK JP", Style::Normal, 400, 5, &[b"Hani", b"Hira", b"Kana"]),
        face("Noto Sans CJK KR", Style::Normal, 400, 5, &[b"Hang", b"Hani"]),
        face("Noto Sans CJK SC", Style::Normal, 400, 5, &[b"Hani"]),
    ]);
    let fonts = Fonts::from_index(&index, Path::new("/nowhere"));
    let state = fonts.state();
    let primary = state.best("Noto Sans", 400).expect("the family is there");
    let family = |variant| {
        let fallback = state.fallback(*b"Hani", Some(variant), primary, 400)?;
        Some(state.faces[fallback].face.family.clone())
    };
    assert_eq!(family("JP").as_deref(), Some("Noto Sans CJK JP"));
    assert_eq!(family("KR").as_deref(), Some("Noto Sans CJK KR"));
    assert_eq!(family("SC").as_deref(), Some("Noto Sans CJK SC"));
    // No face for Traditional Chinese: the first by name.
    assert_eq!(family("TC").as_deref(), Some("Noto Sans CJK JP"));
}

#[test]
fn an_apps_font_is_never_a_fallback() {
    let fonts = Fonts::from_index(&Index::default(), Path::new("/nowhere"));
    assert_eq!(fonts.add(Arc::from(NOTO_SANS)), ["Noto Sans"]);
    assert_eq!(fonts.add(Arc::from(NOTO_SANS_ARABIC)), ["Noto Sans Arabic"]);
    let stack = fonts.prepare("Hello مرحبا", &TextStyle::body(), &Options::default());
    assert_eq!(stack.families, [Arc::from("Noto Sans")]);
    let stack =
        fonts.prepare("مرحبا", &TextStyle::body().font("Noto Sans Arabic"), &Options::default());
    assert_eq!(stack.families, [Arc::from("Noto Sans Arabic")]);
}

#[test]
fn bytes_that_hold_no_font_add_nothing() {
    let fonts = Fonts::for_tests();
    let before = fonts.generation();
    assert!(fonts.add(Arc::from(&b"not a font"[..])).is_empty());
    assert_eq!(fonts.generation(), before);
}

#[test]
fn a_missing_family_gives_way_to_the_ui_family() {
    let fonts = Fonts::for_tests();
    let stack =
        fonts.prepare("Hello", &TextStyle::body().font("No Such Family"), &Options::default());
    assert_eq!(stack.families, [Arc::from("Noto Sans")]);
    let stack = fonts.prepare("Hello", &TextStyle::mono(), &Options::default());
    assert_eq!(stack.families, [Arc::from("JetBrains Mono")]);
    let stack = fonts.prepare("Hello مرحبا", &TextStyle::mono(), &Options::default());
    assert_eq!(stack.families, [Arc::from("JetBrains Mono"), Arc::from("Noto Sans Arabic")]);
}

#[test]
fn a_face_whose_file_does_not_read_gives_way_to_the_next_best() {
    let folder = Folder::new("unreadable");
    std::fs::write(folder.0.join("NotoSans.ttf"), NOTO_SANS).expect("the folder is writable");
    let mut regular = face("Noto Sans", Style::Normal, 400, 5, &[b"Latn"]);
    regular.file = PathBuf::from("missing/NotoSans.ttf");
    let mut bold = face("Noto Sans", Style::Normal, 700, 5, &[b"Latn"]);
    bold.file = PathBuf::from("NotoSans.ttf");
    let fonts = Fonts::from_index(&Index::new(vec![regular, bold]), &folder.0);
    let stack = fonts.prepare("Hello", &TextStyle::body(), &Options::default());
    assert_eq!(stack.families, [Arc::from("Noto Sans")]);
    let laid = Shaper::new(fonts.clone()).layout(
        "Hello",
        &TextStyle::body().weight(Weight::Regular),
        &Options::default(),
        None,
        1.0,
    );
    assert_eq!(laid.runs().len(), 1);
    let state = fonts.state();
    assert!(state.failed(&state.faces[0]));
    assert!(!state.failed(&state.faces[1]));
}

/// A fonts folder holding Noto Sans, and the index file `index` beside it.
fn fonts_folder(name: &str, index: Option<&[u8]>) -> Folder {
    let folder = Folder::new(name);
    std::fs::write(folder.0.join("NotoSans.ttf"), NOTO_SANS).expect("the folder is writable");
    if let Some(index) = index {
        std::fs::write(folder.0.join("index"), index).expect("the folder is writable");
    }
    folder
}

fn families(fonts: &Fonts) -> Vec<Arc<str>> {
    fonts.prepare("Hello", &TextStyle::body(), &Options::default()).families
}

#[test]
fn an_index_that_reads_gives_its_fonts_and_no_problem() {
    let scanned = Index::scan(&fonts_folder("index-scan", None).0).expect("the folder scans");
    let folder = fonts_folder("index-reads", Some(&scanned.write()));
    let fonts = Fonts::from_index_file(&folder.0.join("index"));
    assert!(fonts.index_problem().is_none());
    assert_eq!(families(&fonts), [Arc::from("Noto Sans")]);
}

#[test]
fn a_missing_index_gives_way_to_a_scan_and_says_so() {
    let folder = fonts_folder("index-missing", None);
    let fonts = Fonts::from_index_file(&folder.0.join("index"));
    assert_eq!(families(&fonts), [Arc::from("Noto Sans")]);
    let problem = fonts.index_problem().expect("the missing index is a problem").to_string();
    let index = folder.0.join("index");
    assert!(problem.starts_with(&format!("{}: ", index.display())), "{problem}");
    assert!(
        problem
            .ends_with(&format!("; the fonts in {} were scanned in its place", folder.0.display())),
        "{problem}"
    );
}

#[test]
fn a_newer_index_is_refused_by_its_version_and_scanned_past() {
    let index = Index::scan(&fonts_folder("index-newer-scan", None).0).expect("the folder scans");
    let mut bytes = index.write();
    bytes[8..12].copy_from_slice(&2_u32.to_le_bytes());
    let folder = fonts_folder("index-newer", Some(&bytes));
    let fonts = Fonts::from_index_file(&folder.0.join("index"));
    assert_eq!(families(&fonts), [Arc::from("Noto Sans")]);
    let problem = fonts.index_problem().expect("a newer index is a problem").to_string();
    assert!(
        problem.starts_with("the font index is of version 2, and this program reads version 1")
    );
}

#[test]
fn a_damaged_index_and_a_folder_that_does_not_scan_give_no_fonts_and_say_so() {
    let folder = fonts_folder("index-damaged", Some(b"DKFONTIX nothing more"));
    std::fs::write(folder.0.join("Broken.ttf"), b"not a font").expect("the folder is writable");
    let fonts = Fonts::from_index_file(&folder.0.join("index"));
    assert!(families(&fonts).is_empty());
    let problem = fonts.index_problem().expect("a damaged index is a problem");
    assert!(problem.scan.is_some());
    let line = problem.to_string();
    assert!(line.starts_with("the font index is damaged: "), "{line}");
    assert!(line.ends_with("so no text is drawn"), "{line}");
    assert!(line.contains("Broken.ttf: not a font file"), "{line}");
}

#[test]
fn fonts_made_from_an_index_in_memory_have_no_problem() {
    assert!(Fonts::from_index(&Index::default(), Path::new("/nowhere")).index_problem().is_none());
    assert!(Fonts::for_tests().index_problem().is_none());
}

#[test]
fn fonts_with_no_faces_lay_out_empty_lines() {
    let fonts = Fonts::from_index(&Index::default(), Path::new("/nowhere"));
    let laid =
        Shaper::new(fonts).layout("Hello", &TextStyle::body(), &Options::default(), None, 1.0);
    assert!(laid.runs().is_empty());
    assert_eq!(laid.lines().len(), 1);
}

#[test]
fn each_family_is_told_once_with_the_scripts_it_writes() {
    let fonts = Fonts::for_tests();
    let families = fonts.families();
    let mut names: Vec<&str> = families.iter().map(|family| &*family.name).collect();
    names.sort_unstable();
    assert_eq!(names, ["JetBrains Mono", "Noto Sans", "Noto Sans Arabic"]);
    let of = |name: &str| families.iter().find(|family| &*family.name == name).expect("a family");
    assert!(of("Noto Sans").writes("The quick brown fox"));
    assert!(!of("Noto Sans").writes("fox ثعلب"));
    assert!(of("Noto Sans Arabic").writes("ثعلب"));
}

#[test]
fn a_family_is_there_by_its_whole_name_alone() {
    let fonts = Fonts::for_tests();
    assert!(fonts.has_family("Noto Sans"));
    for name in ["Noto", "noto sans", "Garden Script", ""] {
        assert!(!fonts.has_family(name), "{name:?}");
    }
}
