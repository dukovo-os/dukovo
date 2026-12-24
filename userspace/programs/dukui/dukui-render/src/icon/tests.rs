// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeSet;
use std::path::Path as FilePath;

use fearless_simd::Level;

use super::*;
use crate::geometry::{Rect, Size};
use crate::scene::Scene;
use crate::tiles::{CallingThread, Pixels, Renderer};

const COUNT: usize = 189;

fn folder() -> PathBuf {
    FilePath::new(env!("CARGO_MANIFEST_DIR")).join("icons")
}

/// The pixels of `icon` drawn into its own square at scale 1, red, green,
/// blue and alpha for each.
fn drawn(icon: &Icon, mirrored: bool) -> Vec<u8> {
    let side = icon.size();
    let mut scene = Scene::new(1.0);
    let square = Rect::new(Point::new(0.0, 0.0), Size::new(f64::from(side), f64::from(side)));
    let mut painter = Painter::new(&mut scene, square);
    if mirrored {
        painter.icon_mirrored(icon, square);
    } else {
        painter.icon(icon, square);
    }
    let width = u16::try_from(side).unwrap();
    let mut data = vec![0_u8; usize::from(width) * usize::from(width) * 4];
    let mut pixels = Pixels::new(&mut data, width, width, usize::from(width) * 4).unwrap();
    Renderer::with_level(Level::fallback()).draw(&scene, &mut pixels, None, &CallingThread);
    data
}

#[test]
fn the_index_and_the_files_agree() {
    let set = IconSet::for_tests();
    let in_index: BTreeSet<String> = set.icons().map(|icon| icon.name().to_owned()).collect();
    let on_disk: BTreeSet<String> = std::fs::read_dir(folder())
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".svg").map(str::to_owned)
        })
        .collect();
    assert_eq!(in_index, on_disk);
    assert_eq!(in_index.len(), COUNT);
}

#[test]
fn every_icon_has_a_kebab_case_name_a_description_and_keywords() {
    let text = std::fs::read_to_string(folder().join("index.toml")).unwrap();
    assert_eq!(text.matches("[[icon]]").count(), COUNT);
    assert_eq!(text.matches("\nshows = \"").count(), COUNT);
    assert_eq!(text.matches("\nkeywords = [\"").count(), COUNT);
    for icon in IconSet::for_tests().icons() {
        let name = icon.name();
        assert!(
            name.split('-').all(|word| {
                !word.is_empty()
                    && word
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '+')
            }),
            "{name} is not kebab case"
        );
        assert!(matches!(icon.size(), 16 | 24 | 48), "{name} is drawn for {}", icon.size());
    }
}

#[test]
fn every_icon_parses_and_draws_something() {
    for icon in IconSet::for_tests().icons() {
        if let Err(why) = icon.check() {
            panic!("{why}");
        }
        let pixels = drawn(icon, false);
        assert!(pixels.chunks(4).any(|pixel| pixel[3] > 0), "{} draws nothing", icon.name());
    }
}

#[test]
fn an_icon_is_parsed_once() {
    let set = IconSet::for_tests();
    let icon = set.get("folder").unwrap();
    assert!(std::ptr::eq(icon.drawing().unwrap(), icon.drawing().unwrap()));
}

#[test]
fn the_pointing_icons_are_marked_and_the_others_are_not() {
    let set = IconSet::for_tests();
    let pointing: Vec<&str> = set.icons().filter(|icon| icon.mirrors()).map(Icon::name).collect();
    assert_eq!(
        pointing,
        [
            "arrow-next",
            "arrow-previous",
            "command-arrow",
            "edit-redo",
            "edit-undo",
            "folder-copy",
            "go-next",
            "go-previous",
            "sidebar-pane"
        ]
    );
}

#[test]
fn a_mirrored_icon_is_the_icon_flipped_from_left_to_right() {
    let set = IconSet::for_tests();
    let icon = set.get("go-previous").unwrap();
    let side = usize::try_from(icon.size()).unwrap();
    let plain = drawn(icon, false);
    let flipped = drawn(icon, true);
    assert_ne!(plain, flipped);
    for row in 0..side {
        for column in 0..side {
            let there = (row * side + column) * 4;
            let across = (row * side + (side - 1 - column)) * 4;
            assert_eq!(plain[there..there + 4], flipped[across..across + 4], "{row}, {column}");
        }
    }
}

#[test]
fn an_icon_is_drawn_in_the_middle_of_a_rectangle_that_is_not_square() {
    let set = IconSet::for_tests();
    let icon = set.get("go-home").unwrap();
    let mut scene = Scene::new(1.0);
    let wide = Rect::new(Point::new(0.0, 0.0), Size::new(48.0, 16.0));
    Painter::new(&mut scene, wide).icon(icon, wide);
    let mut data = vec![0_u8; 48 * 16 * 4];
    let mut pixels = Pixels::new(&mut data, 48, 16, 48 * 4).unwrap();
    Renderer::with_level(Level::fallback()).draw(&scene, &mut pixels, None, &CallingThread);
    let column_has_ink = |column: usize| (0..16).any(|row| data[(row * 48 + column) * 4 + 3] > 0);
    assert!((0..16).all(|column| !column_has_ink(column)), "nothing left of the middle square");
    assert!((16..32).any(column_has_ink));
    assert!((32..48).all(|column| !column_has_ink(column)), "nothing right of the middle square");
}

#[test]
fn gradients_and_dashed_strokes_are_drawn() {
    let set = IconSet::for_tests();
    let folder = drawn(set.get("folder").unwrap(), false);
    let top = &folder[(10 * 48 + 24) * 4..][..4];
    let lower = &folder[(36 * 48 + 24) * 4..][..4];
    assert_ne!(top, lower, "the front of the folder shades from top to bottom");
    // A stroke painted with a gradient: the arch of the headphones.
    let headphones = drawn(set.get("audio-headphones").unwrap(), false);
    assert!(headphones.chunks(4).any(|pixel| pixel[3] == 255));
}

#[test]
fn an_icon_with_letters_has_them_as_paths() {
    let text = std::fs::read_to_string(folder().join("text-x-javascript.svg")).unwrap();
    assert!(!text.contains("<text"));
    assert!(text.contains("<path"));
}

#[test]
fn a_set_that_is_not_there_says_which_index_it_looked_for() {
    let why = IconSet::open("/nowhere/icons").unwrap_err().to_string();
    let index = FilePath::new("/nowhere/icons").join("index.toml");
    assert!(why.starts_with(&format!("{}: ", index.display())), "{why}");
    assert_eq!(IconSet::empty("/nowhere/icons").get("folder").map(Icon::name), None);
    assert_eq!(IconSet::empty("/nowhere/icons").directory(), FilePath::new("/nowhere/icons"));
}

fn index(text: &str) -> Result<Vec<Entry>, String> {
    read_index(text, FilePath::new("index.toml")).map_err(|why| why.to_string())
}

#[test]
fn the_index_gives_each_icon_its_name_size_and_direction() {
    let entries = index(
        "# a comment\n\n[[icon]]\nname = \"go-next\"\nshows = \"An arrow\"\nsize = 16\n\
         mirrors = true\n\n[[icon]]\nname = \"folder\"\nsize = 48\n",
    )
    .unwrap();
    let read: Vec<(&str, u32, bool)> =
        entries.iter().map(|entry| (entry.name.as_str(), entry.size, entry.mirrors)).collect();
    assert_eq!(read, [("go-next", 16, true), ("folder", 48, false)]);
}

#[test]
fn an_index_that_cannot_be_read_names_the_line() {
    for (text, expected) in [
        ("name = \"x\"\n", "index.toml, line 1: a line comes before the first [[icon]]"),
        ("[[icon]]\nsize = 16\n", "index.toml, line 1: an icon has no name"),
        ("[[icon]]\nname = \"x\"\n", "index.toml, line 1: an icon has no size"),
        ("[[icon]]\nname = x\nsize = 16\n", "index.toml, line 2: a name is not in quotes"),
        ("[[icon]]\nname = \"x\"\nsize = big\n", "index.toml, line 3: a size is not a number"),
        (
            "[[icon]]\nname = \"x\"\nsize = 16\nmirrors = maybe\n",
            "index.toml, line 4: mirrors is neither true nor false",
        ),
        ("[[icon]]\nnonsense\n", "index.toml, line 2: a line is not `key = value`"),
        (
            "[[icon]]\nname = \"x\"\nsize = 16\n[[icon]]\nname = \"x\"\nsize = 16\n",
            "index.toml, line 4: two icons have one name",
        ),
    ] {
        assert_eq!(index(text).err().as_deref(), Some(expected), "{text}");
    }
}

fn drawing_of(svg: &str) -> Result<(), String> {
    let directory = std::env::temp_dir().join(format!("dukui-icon-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("index.toml"), "[[icon]]\nname = \"one\"\nsize = 16\n").unwrap();
    std::fs::write(directory.join("one.svg"), svg).unwrap();
    let set = IconSet::open(&directory).unwrap();
    let result = set.get("one").unwrap().check().map_err(ToString::to_string);
    std::fs::remove_dir_all(&directory).unwrap();
    result
}

const OPEN: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" \
                    width=\"16\" height=\"16\">";

#[test]
fn a_file_with_more_than_the_reader_draws_is_refused() {
    let wrapped = |inside: &str| format!("{OPEN}{inside}</svg>");
    assert_eq!(drawing_of(&wrapped("<rect width=\"4\" height=\"4\"/>")), Ok(()));
    for (inside, expected) in [
        (
            "<clipPath id=\"c\"><rect width=\"4\" height=\"4\"/></clipPath>\
             <rect width=\"8\" height=\"8\" clip-path=\"url(#c)\"/>",
            "the icon one: uses a clip path, a mask or a filter",
        ),
        (
            "<path d=\"M0 0h8v8z\" fill-rule=\"evenodd\"/>",
            "the icon one: uses the even-odd fill rule",
        ),
    ] {
        assert_eq!(drawing_of(&wrapped(inside)), Err(expected.to_owned()));
    }
    let wrong_size = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" \
                      width=\"24\" height=\"24\"><rect width=\"4\" height=\"4\"/></svg>";
    assert_eq!(
        drawing_of(wrong_size),
        Err("the icon one: is 24 by 24, and the index says 16 by 16".to_owned())
    );
    assert!(drawing_of("not an svg").is_err());
}
