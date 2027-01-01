// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The QR code of the recovery key, as lines of half blocks, two modules
//! to a character (as systools draws its codes, ADR 0532). A console is
//! dark and a phone reads dark modules on a light ground, so the light
//! modules and the quiet zone are the blocks and the dark ones are left
//! empty.

use qrcodegen::{QrCode, QrCodeEcc};

/// The narrowest quiet zone a phone reads, in modules.
const QUIET: i32 = 2;

/// The lines that draw the code of `text`, if they fit `columns` and
/// `rows`.
pub fn lines(text: &str, columns: usize, rows: usize) -> Option<Vec<String>> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let side = usize::try_from(code.size() + 2 * QUIET).ok()?;
    if side > columns || side.div_ceil(2) > rows {
        return None;
    }
    let range = -QUIET..code.size() + QUIET;
    let line = |y: i32| {
        let half = |x: i32| match (code.get_module(x, y), code.get_module(x, y + 1)) {
            (false, false) => '█',
            (false, true) => '▀',
            (true, false) => '▄',
            (true, true) => ' ',
        };
        range.clone().map(half).collect()
    };
    Some(range.clone().step_by(2).map(line).collect())
}
