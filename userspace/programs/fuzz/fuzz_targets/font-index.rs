// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's font index, `/system/resources/fonts/index`, which every
//! program that draws text reads: the bytes of an index, read by
//! font-index. Bytes either read as an index or are refused; they never
//! panic, and an index read writes bytes that read back as the same index
//! and write again as the same bytes.

#![forbid(unsafe_code)]
#![no_main]

use font_index::Index;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(index) = Index::read(data) else {
        return;
    };
    let written = index.write();
    let again = Index::read(&written).expect("a written index reads");
    assert_eq!(again, index);
    assert_eq!(again.write(), written);
});
