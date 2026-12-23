// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The look's tests, against the numbers of `boot-menu-mock.html` at 1366
//! pixels wide (scale 1) and 3840 (scale 2). The letters are a sheet made
//! here, in which every glyph is a box, so that a test finds where a
//! sentence starts and how high its line is without a font: a glyph of a
//! face `size` pixels high is `3 / 4` of `size` high on the baseline, one
//! pixel in from the pen and up to `size / 2 - 2` wide (narrower by 0 to 2
//! pixels for each character, so that two sentences differ), and its advance
//! is `size / 2`; a face's ascent is its size, its descent a quarter of it.

use alloc::string::String;
use alloc::vec::Vec;

use radix_look::color::{
    self, CAP_BORDER_ALPHA, CHOSEN_BORDER, CHOSEN_BORDER_ALPHA, CHOSEN_FILL, CHOSEN_FILL_ALPHA,
    FIELD_FILL_ALPHA, HINT, NAVY, TEXT, WHITE,
};
use radix_look::{Glow, Rgb};

use super::*;
use crate::menu::{Key, Menu};
use crate::plan::tests::{ROOT, World, image};
use crate::plan::{Attempt, Inputs, Kind, LiveDefault, Plan, Settings, SlotFiles, decide};
use crate::sheet::{FaceDraft, GlyphDraft, write};
use crate::text::Stopped;
use startup_image::about::Kind as ImageKind;
use startup_image::request::Request;

/// The sheet: every face the look asks `ob` for, with the characters it
/// asks for, which for most is every character of every sentence.
fn sheet_bytes() -> Vec<u8> {
    let mut characters: Vec<char> = (' '..='~').collect();
    characters.extend(words::all().concat().chars());
    characters.sort_unstable();
    characters.dedup();
    let faces = wanted()
        .into_iter()
        .map(|face| FaceDraft {
            size: face.size,
            weight: face.weight,
            ascent: face.size,
            descent: face.size / 4,
            line_height: (6 * face.size + 2) / 5,
            glyphs: face
                .only
                .as_ref()
                .unwrap_or(&characters)
                .iter()
                .map(|&c| boxed_glyph(c, face.size))
                .collect(),
            kerning: Vec::new(),
        })
        .collect();
    write(faces).unwrap()
}

fn boxed_glyph(character: char, size: u16) -> GlyphDraft {
    let width = usize::from(size / 2 - 2 - u16::try_from(u32::from(character) % 3).unwrap());
    let height = usize::from(size * 3 / 4);
    let (width, height) = if character == ' ' { (0, 0) } else { (width, height) };
    GlyphDraft {
        character,
        advance: size * 32,
        left: 1,
        top: i16::try_from(height).unwrap(),
        mask: radix_look::encode(width, height, &alloc::vec![255; width * height]),
    }
}

fn shown() -> Plan {
    let mut world = World::new();
    world.shift_held = true;
    world.windows = true;
    world.plan()
}

fn trouble() -> Plan {
    let mut world = World::new();
    world.copies[0] = world.copies[0]
        .map(|state| slots::state::State { boot: Some(slots::state::Slot::A), ..state });
    world.plan()
}

fn stick() -> Plan {
    let settings = Settings {
        kind: Kind::Live,
        root: String::new(),
        console: String::new(),
        cmdline: String::new(),
        timeout: 10,
        default: LiveDefault::Install,
        extras: Vec::new(),
        speech: false,
    };
    decide(&Inputs {
        kind: Kind::Live,
        settings: Some(&settings),
        serial_console: None,
        memtest_console: "",
        manager_version: "1.2.1",
        copies: [None, None],
        trial: None,
        rescue_starts: None,
        grubenv_exists: false,
        saved_entry: None,
        once: None,
        slots: [SlotFiles::Unreadable(String::new()), SlotFiles::Unreadable(String::new())],
        rescue: None,
        image: Some(image(ImageKind::Live, "1.2.1", None, "live")),
        windows: false,
        firmware_settings: true,
        secure_boot: false,
        shift_held: false,
    })
}

/// A screen drawn: its layout and its pixels.
struct Drawn {
    layout: Layout,
    pixels: Vec<u32>,
    width: usize,
}

impl Drawn {
    fn at(&self, x: usize, y: usize) -> Rgb {
        let pixel = self.pixels[y * self.width + x];
        [(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8]
    }

    /// The first and last row and the first column that have a pixel of
    /// `color` within the rows `rows`.
    fn bounds(&self, color: Rgb, rows: Range<usize>) -> Option<(usize, usize, usize)> {
        let found: Vec<(usize, usize)> = rows
            .flat_map(|y| (0..self.width).map(move |x| (x, y)))
            .filter(|&(x, y)| self.at(x, y) == color)
            .collect();
        let rows = found.iter().map(|&(_, y)| y);
        let first = found.iter().map(|&(x, _)| x).min()?;
        Some((rows.clone().min()?, rows.max()?, first))
    }
}

/// `plan`'s menu after `keys`, drawn on a screen `width` by `height`.
fn draw(plan: &Plan, keys: &[Key], width: usize, height: usize) -> Drawn {
    let bytes = sheet_bytes();
    let sheet = Sheet::parse(&bytes).unwrap();
    let (mut menu, _) = Menu::open(plan);
    for &key in keys {
        menu.key(key);
    }
    let scene = Scene { menu: &menu, starts: 1, notices: &[], stopped: None };
    let layout = Layout::of(&sheet, &scene, width, height).unwrap();
    let mut pixels = alloc::vec![0; width * height];
    layout.paint(&sheet, &mut pixels);
    Drawn { layout, pixels, width }
}

const FILL: Rgb = color::blend(NAVY, CHOSEN_FILL, CHOSEN_FILL_ALPHA);
const EDGE: Rgb = color::blend(FILL, CHOSEN_BORDER, CHOSEN_BORDER_ALPHA);
/// Half of the border's alpha, rounded up: a pixel half covered by it.
const HALF_EDGE: Rgb = color::blend(FILL, CHOSEN_BORDER, CHOSEN_BORDER_ALPHA / 2 + 1);

/// The mock's column at scale 1: the header 44 and 22 below it, rows 46 and
/// 4 apart, the hint 26 below the rows and a line of 22.
fn top_of_menu(rows: usize, height: usize) -> usize {
    let total = 44 + 4 + 22 + rows * 46 + (rows - 1) * 4 + 4 + 26 + 22;
    (height - total) / 2
}

#[test]
fn the_chosen_entry_alone_has_a_box_in_the_column_centered_on_the_screen() {
    let plan = shown();
    let rows = Menu::open(&plan).0.rows().len();
    let drawn = draw(&plan, &[], 1366, 768);
    let first = top_of_menu(rows, 768) + 44 + 4 + 22;
    let middle = first + 23;
    // The column is 760 wide: from 303 to 1062.
    assert_eq!(drawn.at(302, middle), NAVY);
    assert_eq!(drawn.at(303, middle), EDGE);
    assert_eq!(drawn.at(305, middle), FILL, "inside the border, which is 1.5 wide");
    assert_eq!(drawn.at(304, middle), HALF_EDGE, "half of the pixel is border");
    assert_eq!(drawn.at(1062, middle), EDGE);
    assert_eq!(drawn.at(1063, middle), NAVY);
    // 46 high.
    assert_eq!(drawn.at(683, first - 1), NAVY);
    assert_eq!(drawn.at(683, first), EDGE);
    assert_eq!(drawn.at(683, first + 1), HALF_EDGE);
    assert_eq!(drawn.at(683, first + 45), EDGE);
    assert_eq!(drawn.at(683, first + 46), NAVY, "4 pixels of ground before the next entry");
    // The corner has a radius of 6: the corner pixel is outside it.
    assert_eq!(drawn.at(303, first), NAVY);
    assert_eq!(drawn.at(303 + 6, first), EDGE);
}

#[test]
fn another_entry_has_no_box_not_even_at_the_place_of_its_border() {
    let plan = shown();
    let rows = Menu::open(&plan).0.rows().len();
    let drawn = draw(&plan, &[], 1366, 768);
    let second = top_of_menu(rows, 768) + 44 + 4 + 22 + 50;
    for (x, y) in [
        (303, second + 23),
        (304, second + 23),
        (310, second + 23),
        (683, second),
        (683, second + 1),
    ] {
        assert_eq!(drawn.at(x, y), NAVY, "{x}, {y}");
    }
    let entry = &drawn.layout.items[2];
    assert!(matches!(&entry.content, Content::Entry { chosen: false, .. }));
}

#[test]
fn the_header_has_the_mark_and_dukovo_14_pixels_after_it() {
    let plan = shown();
    let rows = Menu::open(&plan).0.rows().len();
    let drawn = draw(&plan, &[], 1366, 768);
    let top = top_of_menu(rows, 768);
    let mark = (303..336).flat_map(|x| (top..top + 44).map(move |y| (x, y)));
    assert!(mark.filter(|&(x, y)| drawn.at(x, y) == WHITE).count() > 200, "the mark is 33 by 44");
    // The mark is 33 wide, then 14, then the pen; the glyph is one pixel in.
    let (_, _, left) = drawn.bounds(TEXT, top..top + 44).unwrap();
    assert_eq!(left, 303 + 33 + 14 + 1);
    // The mark does not reach past its 44 rows.
    assert_eq!(drawn.at(320, top + 44), NAVY);
}

#[test]
fn the_hint_is_26_pixels_below_the_rows_in_its_color() {
    let plan = shown();
    let rows = Menu::open(&plan).0.rows().len();
    let drawn = draw(&plan, &[], 1366, 768);
    let rows_end = top_of_menu(rows, 768) + 44 + 4 + 22 + rows * 50 - 4;
    let (first, last, left) = drawn.bounds(HINT, 0..768).unwrap();
    // The line starts 4 + 26 below the rows and is 22 high; its glyphs are
    // 13 high on a baseline 18 down.
    assert_eq!(left, 303 + 1);
    let line = rows_end + 30;
    assert_eq!((first, last), (line + 18 - 13, line + 18 - 1));
    let hint = drawn.layout.items.last().unwrap();
    assert!(matches!(&hint.content, Content::Hint(text) if text.ends_with("starts in 5 s")));
    assert_eq!(hint.y, i32::try_from(line).unwrap());
}

#[test]
fn a_wider_screen_keeps_the_column_in_the_middle_and_scale_two_doubles_every_length() {
    let plan = shown();
    let rows = Menu::open(&plan).0.rows().len();
    let narrow = draw(&plan, &[], 1000, 768);
    let first = top_of_menu(rows, 768) + 44 + 4 + 22 + 23;
    assert_eq!((narrow.at(119, first), narrow.at(120, first)), (NAVY, EDGE));
    // At 3840 the column is 1520 wide, the entries 92 high, the border 3.
    let wide = draw(&plan, &[], 3840, 2160);
    let total = 2 * (44 + 4 + 22 + rows * 46 + (rows - 1) * 4 + 4 + 26 + 22);
    let top = (2160 - total) / 2 + 2 * (44 + 4 + 22);
    let box_rows: Vec<usize> =
        (top - 10..top + 102).filter(|&y| wide.at(1200, y) != NAVY).collect();
    assert_eq!((box_rows[0], box_rows.len()), (top, 92));
    let middle = top + 46;
    assert_eq!((wide.at(1159, middle), wide.at(1160, middle)), (NAVY, EDGE));
    assert_eq!(wide.at(1162, middle), EDGE);
    assert_eq!(wide.at(1163, middle), FILL);
    assert_eq!((wide.at(2679, middle), wide.at(2680, middle)), (EDGE, NAVY));
}

#[test]
fn a_title_too_long_for_its_line_ends_in_the_cut() {
    let plan = shown();
    let bytes = sheet_bytes();
    let sheet = Sheet::parse(&bytes).unwrap();
    let next = plan.after_failure(Attempt::Slot(slots::state::Slot::A));
    let (menu, _) = Menu::failed(&plan, &next);
    let long =
        "Dukovo Server with a name that goes on and on and on until it is too long ".repeat(3);
    let stopped = Stopped { title: &long, reason: "Not Found", next: &long, previous: true };
    let scene = Scene { menu: &menu, starts: 1, notices: &[], stopped: Some(&stopped) };
    let layout = Layout::of(&sheet, &scene, 1366, 768).unwrap();
    let Content::Title(title) = &layout.items[1].content else { panic!("no title") };
    assert!(title.ends_with('\u{2026}') && title.len() < long.len());
    // Bold 30 pixels: 15 a glyph, and the 900 wide column holds 60 with the cut.
    assert!((59..=60).contains(&title.chars().count()), "{title}");
    let Content::Paragraph { lines, .. } = &layout.items[3].content else { panic!("no text") };
    assert!(lines.len() > 1, "a sentence longer than its line is broken between words");
    assert!(lines.iter().all(|line| line.chars().count() <= 900 / 11));
}

#[test]
fn the_screens_about_a_start_have_the_glow_and_the_others_plain_navy() {
    let plan = trouble();
    let drawn = draw(&plan, &[], 1366, 768);
    let glow = Glow::new(1366, 768);
    // To the right of the mark and the title, inside the glow.
    let mark_row = usize::try_from(drawn.layout.items[0].y).unwrap() + 10;
    let at = (933, mark_row);
    assert_eq!(drawn.at(at.0, at.1), glow.pixel(at.0, at.1));
    assert_ne!(glow.pixel(at.0, at.1), NAVY);
    assert_eq!(drawn.at(5, 5), NAVY);
    let plain = draw(&shown(), &[], 1366, 768);
    assert_eq!(plain.at(933, 100), NAVY);
    let Content::Title(title) = &drawn.layout.items[1].content else { panic!("no title") };
    assert_eq!(title, "Dukovo did not finish starting last time");
}

#[test]
fn the_trouble_screen_is_laid_out_as_the_mocks_column_900_wide() {
    let drawn = draw(&trouble(), &[Key::Down], 1366, 768);
    assert_eq!((drawn.layout.left, drawn.layout.column), (233, 900));
    let ys: Vec<i32> = drawn.layout.items.iter().map(|item| item.y).collect();
    let heights: Vec<i32> = drawn.layout.items.iter().map(|item| item.height).collect();
    // The mark 44, the title 20 + 4 below it and 36 high, the paragraph 8 + 4
    // below that and 26 high, the rows 14 + 4 below it, 46 each, then the
    // hint 26 + 4 below the last.
    assert_eq!(&heights[..3], &[44, 36, 26]);
    assert_eq!(ys[1] - ys[0], 44 + 4 + 20);
    assert_eq!(ys[2] - ys[1], 36 + 8 + 4);
    assert_eq!(ys[3] - ys[2], 26 + 14 + 4);
    assert_eq!(ys[4] - ys[3], 50);
    assert_eq!(ys[ys.len() - 1] - ys[ys.len() - 2], 46 + 4 + 26);
    assert_eq!(ys.len() - 4, 5, "the plan's five choices");
    // Only the chosen entry, the second, has a box.
    let glow = Glow::new(1366, 768);
    let (first, second) = (usize::try_from(ys[3]).unwrap(), usize::try_from(ys[4]).unwrap());
    assert_eq!(drawn.at(233, first + 23), glow.pixel(233, first + 23));
    assert_ne!(drawn.at(233, second + 23), glow.pixel(233, second + 23));
}

#[test]
fn a_sentence_that_changes_nothing_else_changes_only_its_rows() {
    let plan = shown();
    let one = draw(&plan, &[], 1366, 768);
    let mut menu = Menu::open(&plan).0;
    menu.tick(1000);
    let bytes = sheet_bytes();
    let sheet = Sheet::parse(&bytes).unwrap();
    let scene = Scene { menu: &menu, starts: 1, notices: &[], stopped: None };
    let layout = Layout::of(&sheet, &scene, 1366, 768).unwrap();
    let mut pixels = alloc::vec![0; 1366 * 768];
    layout.paint(&sheet, &mut pixels);
    let hint = usize::try_from(one.layout.items.last().unwrap().y).unwrap();
    assert_eq!(changed(&one.pixels, &pixels, 1366), Some(hint + 18 - 13..hint + 18));
    assert_eq!(changed(&pixels, &pixels, 1366), None);
    assert_eq!(changed(&pixels[..1366], &pixels, 1366), Some(0..768));
}

#[test]
fn rows_that_do_not_fit_the_screen_scroll_to_the_chosen_one() {
    let plan = stick();
    let top = draw(&plan, &[], 1366, 400);
    let entries = |drawn: &Drawn| {
        drawn
            .layout
            .items
            .iter()
            .filter_map(|item| match &item.content {
                Content::Entry { title, chosen, .. } => Some((title.clone(), *chosen)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let shown_first = entries(&top);
    assert_eq!(shown_first.len(), 5, "400 pixels hold 5 of the stick's 8 entries");
    // Try first, and Desktop's install, the default, chosen under it.
    assert!(!shown_first[0].1 && shown_first[1].1);
    let last = draw(&plan, &[Key::End], 1366, 400);
    let shown_last = entries(&last);
    assert_eq!(shown_last.len(), 5);
    assert_eq!(shown_last[4], (String::from("Boot from first disk"), true));
    assert_eq!(shown_last[0].0, shown_first[3].0);
}

#[test]
fn the_stick_has_its_crumb_and_a_cap_for_each_key() {
    let drawn = draw(&stick(), &[], 1366, 768);
    let Content::Brand(crumb) = &drawn.layout.items[0].content else { panic!("no header") };
    assert_eq!(*crumb, Some(Crumb::InstallStick));
    assert_eq!(Crumb::InstallStick.words(), "\u{203a} Install stick");
    let keys: Vec<Trailing> = drawn
        .layout
        .items
        .iter()
        .filter_map(|item| match &item.content {
            Content::Entry { trailing, .. } => Some(*trailing),
            _ => None,
        })
        .collect();
    assert_eq!(keys[3], Trailing::Key('s'));
    assert_eq!(keys[0..3], [Trailing::Nothing; 3]);
    // The cap of "with speech" is 30 wide (a 9 pixel S, 9 inside on each
    // side and the border) and ends at the entry's content: its left border
    // is a column 1.5 wide at 1015.5.
    let entry = usize::try_from(drawn.layout.items[4].y).unwrap();
    let edge = color::blend(NAVY, CHOSEN_BORDER, CAP_BORDER_ALPHA);
    assert_eq!(drawn.at(1016, entry + 23), edge);
    assert_eq!(drawn.at(1014, entry + 23), NAVY);
}

#[test]
fn an_entry_that_opens_a_list_ends_in_its_mark() {
    let drawn = draw(&shown(), &[], 1366, 768);
    let (position, entry) = drawn
        .layout
        .items
        .iter()
        .enumerate()
        .find(|(_, item)| matches!(item.content, Content::Entry { trailing: Trailing::Opens, .. }))
        .unwrap();
    let rows = usize::try_from(entry.y).unwrap()..usize::try_from(entry.y + entry.height).unwrap();
    let quiet = color::QUIET;
    let (_, _, left) = drawn.bounds(quiet, rows).unwrap();
    // The mark is 15 wide at 30 pixels, ending at the content's edge: 1062
    // less 1.5 less 16.
    assert_eq!(left, 1062 - 17 - 15 + 1 + 1, "entry {position}");
}

#[test]
fn the_edit_screen_has_a_field_with_its_flags_and_a_caret() {
    let drawn = draw(&shown(), &[Key::Char('e')], 1366, 768);
    assert_eq!((drawn.layout.left, drawn.layout.column), (133, 1100));
    let field =
        drawn.layout.items.iter().find(|item| matches!(item.content, Content::Field(_))).unwrap();
    assert_eq!(field.height, 52);
    let (y, middle) = (usize::try_from(field.y).unwrap(), usize::try_from(field.y).unwrap() + 26);
    let white = color::blend(NAVY, WHITE, FIELD_FILL_ALPHA);
    let edge = color::blend(white, CHOSEN_BORDER, CHOSEN_BORDER_ALPHA);
    assert_eq!((drawn.at(132, middle), drawn.at(133, middle)), (NAVY, edge));
    assert_eq!((drawn.at(600, y), drawn.at(600, y + 2)), (edge, white));
    // The caret is 2 wide and 28 high, in the text's color, at the end.
    let caret: Vec<usize> = (134..1233)
        .filter(|&x| (y..y + 52).filter(|&row| drawn.at(x, row) == TEXT).count() == 28)
        .collect();
    assert_eq!(caret.len(), 2);
    assert_eq!(caret[1], caret[0] + 1);
    // The image's flags are in a dashed box of their own, in their color.
    let flags = (y..y + 52).any(|row| (134..1233).any(|x| drawn.at(x, row) == HINT));
    assert!(flags);
}

#[test]
fn a_note_goes_below_everything_and_moves_nothing() {
    let bytes = sheet_bytes();
    let sheet = Sheet::parse(&bytes).unwrap();
    let mut drawn = draw(&shown(), &[], 1366, 768);
    let before = drawn.layout.clone();
    drawn.layout.note(&sheet, "/boot/grub/grubenv was not written: the disk is read-only");
    assert_eq!(&drawn.layout.items[..before.items.len()], &before.items[..]);
    let note = drawn.layout.items.last().unwrap();
    assert_eq!(note.y, before.bottom + 22);
    // One 20 pixel line of 24, 10 above and below, and the border.
    assert_eq!(note.height, 24 + 20 + 2 * 2);
    let mut pixels = alloc::vec![0; 1366 * 768];
    drawn.layout.paint(&sheet, &mut pixels);
    let y = usize::try_from(note.y).unwrap() + 20;
    let inside = color::blend(NAVY, WHITE, 18);
    let pixel = pixels[y * 1366 + 310];
    assert_eq!([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8], inside);
}

#[test]
fn secure_boot_says_why_in_a_note_in_place_of_the_hint() {
    let mut world = World::new();
    world.shift_held = true;
    world.secure_boot = true;
    let drawn = draw(&world.plan(), &[Key::Char('e')], 1366, 768);
    let last = drawn.layout.items.last().unwrap();
    assert!(matches!(&last.content, Content::Note(lines) if lines[0].starts_with("Start options")));
    assert!(drawn.layout.items.iter().all(|item| !matches!(item.content, Content::Hint(_))));
}

#[test]
fn a_hidden_menu_draws_nothing() {
    let plan = World::new().plan();
    let (menu, _) = Menu::open(&plan);
    let bytes = sheet_bytes();
    let sheet = Sheet::parse(&bytes).unwrap();
    let scene = Scene { menu: &menu, starts: 1, notices: &[], stopped: None };
    assert_eq!(Layout::of(&sheet, &scene, 1366, 768), None);
}

#[test]
fn every_screen_draws_at_a_laptop_and_at_a_4k_screen() {
    let bytes = sheet_bytes();
    let sheet = Sheet::parse(&bytes).unwrap();
    let plan = shown();
    let next = plan.after_failure(Attempt::Slot(slots::state::Slot::A));
    let stopped = Stopped { title: "Dukovo", reason: "Not Found", next: "Dukovo", previous: true };
    let notices = [String::from(Fixed::SettingsMissing.text())];
    for (width, height) in [(1366, 768), (3840, 2160), (800, 600), (2560, 1080), (640, 480)] {
        let mut menus = Vec::new();
        for (plan, keys) in [
            (&plan, &[][..]),
            (&plan, &[Key::Down, Key::Down, Key::Down, Key::Down, Key::Enter][..]),
            (&plan, &[Key::Char('e')][..]),
        ] {
            let mut menu = Menu::open(plan).0;
            for &key in keys {
                menu.key(key);
            }
            menus.push(menu);
        }
        let trouble_plan = trouble();
        menus.push(Menu::open(&trouble_plan).0);
        menus.push(Menu::failed(&plan, &next).0);
        let stick_plan = stick();
        menus.push(Menu::open(&stick_plan).0);
        for menu in &menus {
            let scene = Scene { menu, starts: 3, notices: &notices, stopped: Some(&stopped) };
            let layout = Layout::of(&sheet, &scene, width, height).unwrap();
            let mut pixels = alloc::vec![0; width * height];
            layout.paint(&sheet, &mut pixels);
            assert!(pixels.iter().any(|&pixel| pixel != 0));
        }
    }
}

#[test]
fn a_start_leaves_the_startup_screen_only_when_the_command_line_is_quiet() {
    let start = |before: &str, after: &str| Launch::Image {
        path: String::from("\\EFI\\Dukovo\\a\\startup.efi"),
        request: Request {
            before: String::from(before),
            after: String::from(after),
            ..Request::default()
        },
    };
    assert_eq!(leaving(&start(&alloc::format!("root=UUID={ROOT} quiet"), "")), Leaving::Startup);
    assert_eq!(leaving(&start("root=x", "nokaslr quiet")), Leaving::Startup);
    assert_eq!(leaving(&start("root=x", "")), Leaving::Black, "a start with the messages");
    assert_eq!(leaving(&start("root=x quiet-flag", "")), Leaving::Black);
    assert_eq!(leaving(&Launch::Windows), Leaving::Black);
    assert_eq!(leaving(&Launch::FirmwareSettings), Leaving::Black);
    assert_eq!(leaving(&Launch::FirstDisk), Leaving::Black);
}

#[test]
fn leaving_draws_black_or_the_startup_screens_first_picture() {
    let (width, height) = (1366, 768);
    let mut pixels = alloc::vec![0x00ff_ffff; width * height];
    leave(Leaving::Black, width, &mut pixels);
    assert!(pixels.iter().all(|&pixel| pixel == 0));
    leave(Leaving::Startup, width, &mut pixels);
    let glow = Glow::new(width, height);
    let [red, green, blue] = glow.pixel(300, 345);
    assert_eq!(
        pixels[345 * width + 300],
        u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
    );
    assert_eq!(pixels[0], 0x0005_0b16);
    assert_ne!(pixels[345 * width + 683], pixels[345 * width + 300], "the mark is at the center");
}

#[test]
fn a_screen_under_800_by_600_changes_to_the_largest_mode_up_to_1920_by_1200() {
    let modes = [
        (0, 640, 480),
        (1, 800, 600),
        (2, 1024, 768),
        (3, 1920, 1080),
        (4, 3840, 2160),
        (5, 1920, 1200),
    ];
    assert_eq!(mode_for((640, 480), &modes), Some(5));
    assert_eq!(mode_for((1024, 400), &modes), Some(5), "400 is under 600 high");
    assert_eq!(mode_for((800, 600), &modes), None);
    assert_eq!(mode_for((3840, 2160), &modes), None);
    assert_eq!(mode_for((640, 480), &[(0, 640, 480), (1, 4096, 2160)]), None);
    assert_eq!(mode_for((640, 480), &[]), None);
}

#[test]
fn faces_that_draw_only_the_programs_words_hold_only_their_characters() {
    let only = |size: u16, weight: Weight| {
        let face = wanted().into_iter().find(|face| (face.size, face.weight) == (size, weight));
        face.unwrap().only.map(|characters| characters.into_iter().collect::<String>())
    };
    // The name at each scale, and the list's mark at the sizes no other
    // role has.
    for size in [32, 48, 64] {
        assert_eq!(only(size, Weight::Bold).as_deref(), Some("?Dkouv\u{2026}"), "{size}");
    }
    for size in [45, 60] {
        assert_eq!(only(size, Weight::Regular).as_deref(), Some("?\u{2026}\u{203a}"), "{size}");
    }
    // The crumbs.
    let crumbs = only(26, Weight::Regular).unwrap();
    for crumb in Crumb::ALL {
        assert!(crumb.words().chars().all(|c| crumbs.contains(c)), "{crumb:?}");
    }
    assert!(!crumbs.contains('z'));
    // 30 is the list's mark at scale 1 and a note's size at 1.5, and 36 a
    // hint's at 2 and an entry's at 1.5: they hold everything.
    assert_eq!(only(30, Weight::Regular), None);
    assert_eq!(only(36, Weight::Regular), None);
    assert_eq!(only(30, Weight::Bold), None);
    assert_eq!(wanted().len(), 22);
}

#[test]
fn each_mode_of_the_screen_is_a_line_of_the_log() {
    assert_eq!(mode_line((3, 3840, 2160), false), "boot-manager: screen mode 3: 3840x2160");
    assert_eq!(mode_line((0, 800, 600), true), "boot-manager: screen mode 0: 800x600, shown");
}
