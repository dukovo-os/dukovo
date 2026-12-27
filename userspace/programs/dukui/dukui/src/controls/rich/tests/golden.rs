// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the text to read, in the variants of every widget's
//! sheet (see `controls::golden`).

use dukui_render::geometry::Size;

use super::super::super::golden::sheets;
use super::{Cmd, page, rich_text};
use crate::rich::RichText;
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
