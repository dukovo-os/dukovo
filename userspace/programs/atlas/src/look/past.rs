// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands out in a folder that shows as it was, all in one amber: the
//! edge of its address, the band over its files, and the word on a file
//! that is gone since.

use dukui::style::{Color, Scheme, Token};
use dukui::widget::PaintCx;

/// The amber.
pub(super) fn amber(cx: &PaintCx<'_>) -> Color {
    match cx.scheme() {
        Scheme::Dark => Color::hex("#ffb866"),
        _ => cx.color(Token::Warn),
    }
}
