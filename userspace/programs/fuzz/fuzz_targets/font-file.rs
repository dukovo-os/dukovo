// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A font file of a bundle, as its unpacker reads it (ADR 1313): the bytes
//! of one file, taken by font-index. They are refused with words, or give
//! faces whose index reads back as it was written; they never panic, and a
//! face that is listed is one the file holds.

#![forbid(unsafe_code)]
#![no_main]

use std::path::Path;

use font_index::Index;
use font_index::gather::Gathering;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut fonts = Gathering::default();
    if fonts.add(Path::new("font.ttf"), data).is_err() {
        return;
    }
    let index = fonts.index();
    assert!(index.faces().iter().all(|face| font_index::holds(data, face)));
    assert_eq!(Index::read(&index.write()).expect("a written index reads"), index);
});
