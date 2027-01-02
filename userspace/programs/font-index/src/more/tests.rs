// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::Path;

use super::*;

const SANS: &[u8] = include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
const ARABIC: &[u8] =
    include_bytes!("../../../dukui/dukui-text/testdata/NotoSansArabic-Subset.ttf");

/// Folders of a test's own, gone with it.
struct Folders(PathBuf);

impl Folders {
    fn new(name: &str) -> Folders {
        let at = std::env::temp_dir().join(format!("font-more-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        Folders(at)
    }

    /// The folder `name`, whose one file is `font`, listed as `listed` would
    /// have it.
    fn add(&self, name: &str, font: &[u8], listed: impl Fn(&mut Face)) -> PathBuf {
        let folder = self.0.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Letters.ttf"), font).unwrap();
        let mut faces = crate::describe(font, Path::new("Letters.ttf")).unwrap();
        faces.iter_mut().for_each(listed);
        fs::write(folder.join(INDEX), Index::new(faces).write()).unwrap();
        folder
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_font_of_a_bundle_is_read_for_a_script_the_image_lacks_and_once() {
    let made = Folders::new("once");
    let folders = [made.add("image", SANS, |_| {}), made.add("more", ARABIC, |_| {})];
    let mut more = More::after_the_first(&folders);
    assert!(more.for_text(&[*b"Latn"], None).is_empty());
    assert_eq!(more.for_text(&[*b"Latn", *b"Arab"], None), [ARABIC]);
    assert!(more.for_text(&[*b"Arab"], None).is_empty());
    assert!(more.for_text(&[*b"Thai"], None).is_empty());
}

#[test]
fn the_images_own_script_and_family_are_never_a_bundles() {
    let made = Folders::new("own");
    let image = made.add("image", ARABIC, |_| {});
    // One lists the image's family for a script the image lacks.
    let taken = made.add("taken", ARABIC, |face| face.scripts = vec![*b"Thai"]);
    let same = made.add("same", SANS, |face| face.scripts = vec![*b"Arab"]);
    let mut more = More::after_the_first(&[image, taken, same]);
    assert!(more.for_text(&[*b"Arab", *b"Thai"], None).is_empty());
}

/// A face for mathematics has Arabic letters for formulas, which never join.
#[test]
fn letters_for_formulas_give_way_to_a_bundles() {
    let made = Folders::new("formulas");
    let image = made.add("image", SANS, |_| {});
    let face = |family: &str, scripts: &[[u8; 4]]| Face {
        family: family.into(),
        scripts: scripts.to_vec(),
        file: format!("{family}.ttf").into(),
        ..crate::describe(SANS, Path::new("Letters.ttf")).unwrap().remove(0)
    };
    let faces = vec![
        face("Sans", &[*b"Latn"]),
        face("Signs", &[*b"Latn", SYMBOLS]),
        face("Math", &[*b"Arab", *b"Latn", SYMBOLS]),
    ];
    fs::write(image.join(INDEX), Index::new(faces).write()).unwrap();
    assert_eq!(for_formulas(&image), BTreeSet::from([image.join("Math.ttf")]));
    let mut more = More::after_the_first(&[image, made.add("more", ARABIC, |_| {})]);
    assert!(more.for_text(&[*b"Latn", SYMBOLS], None).is_empty());
    assert_eq!(more.for_text(&[*b"Arab"], None), [ARABIC]);
}

#[test]
fn a_file_that_is_gone_or_is_another_font_gives_way_to_the_next() {
    let made = Folders::new("next");
    let image = made.add("image", SANS, |_| {});
    let gone = made.add("gone", ARABIC, |face| face.family = "Gone".into());
    let other = made.add("other", ARABIC, |face| face.family = "Other".into());
    let good = made.add("good", ARABIC, |_| {});
    let bare = made.0.join("no-folder");
    let mut more = More::after_the_first(&[image, bare, gone.clone(), other, good]);
    fs::remove_dir_all(gone).unwrap();
    assert_eq!(more.for_text(&[*b"Arab"], None), [ARABIC]);
}

#[test]
fn japanese_letters_are_those_of_the_family_named_for_them() {
    let face = |family: &str, style: Style, weight: u16| Face {
        family: family.into(),
        style,
        weight,
        width: 5,
        scripts: vec![*b"Hani"],
        file: format!("{family} {weight}.ttf").into(),
        index: 0,
        monospace: false,
    };
    let made = Folders::new("han");
    let faces = [
        face("Noto Sans SC", Style::Normal, 400),
        face("Noto Sans JP", Style::Italic, 400),
        face("Noto Sans JP", Style::Normal, 700),
        face("Noto Sans JP", Style::Normal, 400),
    ];
    let folder = made.0.join("cjk");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(INDEX), Index::new(faces.to_vec()).write()).unwrap();
    let more = More::after_the_first(&[made.0.join("image"), folder]);
    let first = |language: Option<&str>, scripts: &[[u8; 4]]| {
        more.fit(*b"Hani", Some(han_variant(language, scripts)))[0].1.clone()
    };
    assert_eq!(first(Some("ja-JP"), &[*b"Hani"]), faces[3]);
    assert_eq!(first(Some("en-US"), &[*b"Hani"]), faces[0]);
    assert_eq!(first(None, &[*b"Hani", *b"Hira"]), faces[3]);
}

#[test]
fn a_face_for_symbols_writes_a_script_only_when_no_other_does() {
    let made = Folders::new("signs");
    let image = made.add("image", SANS, |_| {});
    let math = made.add("math", ARABIC, |face| {
        face.family = "Mathematics".into();
        face.scripts = vec![*b"Arab", SYMBOLS];
    });
    let good = made.add("good", ARABIC, |_| {});
    let families = |folders: &[PathBuf]| {
        let more = More::after_the_first(folders);
        let fit = more.fit(*b"Arab", None);
        fit.iter().map(|(_, face)| face.family.clone()).collect::<Vec<_>>()
    };
    assert_eq!(families(&[image.clone(), math.clone()]), ["Mathematics"]);
    assert_eq!(families(&[image, math, good]), ["Noto Sans Arabic", "Mathematics"]);
}

#[test]
fn a_font_that_is_the_best_for_two_scripts_is_read_once() {
    let made = Folders::new("two");
    let both = made.add("more", ARABIC, |face| face.scripts = vec![*b"Hani", *b"Hira"]);
    let mut more = More::after_the_first(&[made.0.join("none"), both]);
    assert_eq!(more.for_text(&[*b"Hani", *b"Hira"], None), [ARABIC]);
    assert!(more.for_text(&[*b"Hira"], None).is_empty());
}

#[test]
fn a_file_for_emoji_alone_is_told_and_one_with_letters_too_is_not() {
    const COLORS: &[u8] =
        include_bytes!("../../../dukui/dukui-text/testdata/NotoColorEmoji-Subset.ttf");
    let made = Folders::new("emoji");
    let file = |folder: &PathBuf| BTreeSet::from([folder.join("Letters.ttf")]);
    let folder = made.add("alone", COLORS, |_| {});
    assert_eq!(for_emoji_alone(&folder), file(&folder));
    let folder = made.add("both", COLORS, |face| face.scripts.push(*b"Latn"));
    assert_eq!(for_emoji_alone(&folder), BTreeSet::new());
    let folder = made.add("letters", SANS, |_| {});
    assert_eq!(for_emoji_alone(&folder), BTreeSet::new());
    fs::write(folder.join(INDEX), b"DKFONTIX").unwrap();
    assert_eq!(for_emoji_alone(&folder), BTreeSet::new());
    assert_eq!(for_emoji_alone(&made.0.join("none")), BTreeSet::new());
}

#[test]
fn the_fonts_of_bundles_come_to_no_more_than_the_bound() {
    let made = Folders::new("bound");
    let folder = made.add("more", ARABIC, |_| {});
    let half = BYTES_MAX / 2;
    // Zeros after the font, which no table of it reaches.
    let files = [("A", b"Aaaa", half), ("B", b"Bbbb", half + 1), ("C", b"Bbbb", half - 9)];
    let files = files.into_iter().chain([("D", b"Dddd", 9), ("E", b"Eeee", 200_000)]);
    let faces = files.map(|(name, script, size)| {
        let name = format!("{name}.ttf");
        fs::write(folder.join(&name), ARABIC).unwrap();
        let file = fs::File::options().write(true).open(folder.join(&name)).unwrap();
        file.set_len(size).unwrap();
        let mut faces = crate::describe(ARABIC, Path::new(&name)).unwrap();
        faces[0].scripts = vec![*script];
        faces.remove(0)
    });
    fs::write(folder.join(INDEX), Index::new(faces.collect()).write()).unwrap();
    let mut more = More::after_the_first(&[made.0.join("none"), folder]);
    let mut sizes = |script: &[u8; 4]| -> Vec<u64> {
        more.for_text(&[*script], None).iter().map(|file| file.len() as u64).collect()
    };
    assert_eq!(sizes(b"Aaaa"), [half]);
    // The first is a byte too much, the next fits.
    assert_eq!(sizes(b"Bbbb"), [half - 9]);
    assert!(sizes(b"Dddd").is_empty(), "a file cut short is no font");
    assert!(sizes(b"Eeee").is_empty(), "nothing is left for it");
}
