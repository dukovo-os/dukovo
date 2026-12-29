// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the text to read, in the variants of every widget's
//! sheet (see `controls::golden`).

use dukui_platform::Named;
use dukui_render::geometry::Size;

use super::super::super::display_tests::named_key;
use super::super::super::golden::{panel_after, sheets, sheets_after};
use super::{Cmd, page, rich_text};
use crate::rich::RichText;
use crate::style::Scheme;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Direction;
use crate::{IntoElement, RemotePictures};

#[test]
fn rich_text_has_headings_lists_quotes_and_styled_words() {
    let view = page(
        "# Printing\n\nPress **Print** or <kbd>Ctrl</kbd> <kbd>P</kbd>, and see [the \
         queue](#queue) if a job is *late*, ~~lost~~ or stuck in `spool/17`.\n\n\
         ## On paper\n\n1. Load the tray.\n2. Choose a printer:\n   - the near one\n   \
         - the one that is <span class=\"ok\">free</span>\n\n### Before you go\n\n\
         - [x] Paper\n- [ ] Ink\n\n> Nobody reads this, and so it is printed.\n\n---\n\nDone.",
    );
    sheets("rich-text", Size::new(320.0, 480.0), &view.padding(10.0));
}

#[test]
fn rich_text_has_notes_code_and_tables() {
    let view = page(
        "> [!NOTE]\n> Saved as you type.\n\n> [!WARNING]\n> This **erases** the disk.\n>\n> \
         - all of it\n\n```sh\nob install --disk /dev/nvme0n1 --name kitchen --yes\nob \
         boot\n```\n\n| Key | Does | Since |\n|---|:-:|--:|\n| `F2` | Renames | 1 |\n| \
         `F5` | Reads the folder again | 12 |\n",
    );
    sheets("rich-text-blocks", Size::new(320.0, 380.0), &view.padding(10.0));
}

#[test]
fn rich_text_reads_from_the_right_where_its_words_do() {
    let view = page(
        "# مرحبا\n\nمرحبا بكم.\n\n1. مرحبا\n   - بكم\n2. Dukovo\n\n> بكم\n\n> [!TIP]\n> مرحبا\n\n\
         ```sh\nlp a.txt\n```\n\n| مرحبا | بكم |\n|---|---|\n| F2 | Dukovo |\n\nEnglish words, and a \
         stop.",
    );
    sheets("rich-text-from-the-right", Size::new(320.0, 460.0), &view.padding(10.0));
}

#[test]
fn rich_text_offers_its_pictures_from_the_web() {
    let text = RichText::from_markdown(
        "![Our house in the snow, seen from the lake](https://a.example/1.png)\n\n\
         ![مرحبا](https://a.example/2.png)\n\n![Map](map.png)",
    );
    let view = rich_text::<Cmd>(&text).remote_pictures(RemotePictures::Ask);
    sheets("rich-text-remote", Size::new(320.0, 260.0), &view.padding(10.0));
}

/// Gives the text the keyboard, as the person who uses it sees it.
fn has_the_keyboard(window: &mut WindowTree) {
    window.focus_first();
    window.show_ring(true);
}

#[test]
fn the_ring_around_a_text_keeps_away_from_its_letters() {
    let view = page("HHHH\n\nHH").padding(12.0);
    let size = Size::new(80.0, 110.0);
    for (scheme, scale) in [(Scheme::Dark, 1.0), (Scheme::Light, 2.0)] {
        let variant = (scheme, 1.0, Direction::LeftToRight);
        let plain = panel_after(&view, size, variant, scale, &|_| {});
        let ringed = panel_after(&view, size, variant, scale, &has_the_keyboard);
        let (width, height) = (usize::from(plain.width), usize::from(plain.height));
        let ground = &plain.data[..4];
        let is = |of: &[u8], x: usize, y: usize| of[(y * width + x) * 4..][..4] == *ground;
        // The letters are what the text without the ring shows, and the ring
        // is what is drawn besides.
        let letters: Vec<(usize, usize)> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|&(x, y)| !is(&plain.data, x, y))
            .collect();
        let ring: Vec<(usize, usize)> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let at = (y * width + x) * 4;
                plain.data[at..at + 4] != ringed.data[at..at + 4]
            })
            .collect();
        assert!(!letters.is_empty() && !ring.is_empty());
        let apart = letters.iter().flat_map(|&(x, y)| {
            ring.iter().map(move |&(a, b)| (x.abs_diff(a).max(y.abs_diff(b)), (x, y), (a, b)))
        });
        let (apart, letter, line) = apart.min().expect("both are there");
        assert!(apart as f64 > 4.0 * scale, "{apart} from {letter:?} to {line:?} at {scale} times");
        // Four whole sides of it are there.
        for (x, y) in [(width / 2, 0), (width / 2, height)] {
            let middle = ring.iter().filter(|&&(a, b)| a == x && b.abs_diff(y) < height / 2);
            assert!(middle.count() as f64 >= 2.0 * scale, "above or below");
        }
        for (x, y) in [(0, height / 2), (width, height / 2)] {
            let middle = ring.iter().filter(|&&(a, b)| b == y && a.abs_diff(x) < width / 2);
            assert!(middle.count() as f64 >= 2.0 * scale, "at a side");
        }
    }
}

/// The ring is around the whole text, or around the link that the keyboard is
/// at alone.
#[test]
fn rich_text_has_its_ring() {
    let view = page("# Paper\n\nLoad [the tray](#tray) first.");
    let words = page("See [the tray](#tray) and [the ink](#ink).");
    let size = Size::new(180.0, 100.0);
    sheets_after("rich-text-ring", size, &view.padding(10.0), &has_the_keyboard);
    sheets_after("rich-text-ring-of-a-link", size, &words.padding(10.0), &|window| {
        has_the_keyboard(window);
        window.deliver_focused(&named_key(Named::Tab));
        window.layout(size);
    });
}
