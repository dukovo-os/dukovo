// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text to read as DukUI's `RichText` reads it from Markdown: a file a
//! person opens, a description in the Store, an assistant's answer. Any
//! text is read, in bounded memory and stack, and never a panic. Every
//! line leads to a block of the text, what was read is written as Markdown
//! that reads as the same text, the plain text and the HTML are written,
//! and no address that runs something is in the HTML.

#![forbid(unsafe_code)]
#![no_main]

use dukui::rich::RichText;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let source = String::from_utf8_lossy(data);
    let (text, map) = RichText::from_markdown_mapped(&source);
    let lines = u32::try_from(source.lines().count()).expect("an input is short");
    for line in 0..=lines {
        let block = map.block_at_line(line);
        assert_eq!(block.is_none(), text.is_empty());
        assert!(block.is_none_or(|block| text.block(block).is_some()));
    }
    let written = text.to_markdown();
    assert_eq!(RichText::from_markdown(&written), text, "written as {written:?}");
    let _ = text.to_plain();
    let _ = text.outline();
    assert!(!text.to_html().contains("href=\"javascript:"));
});
