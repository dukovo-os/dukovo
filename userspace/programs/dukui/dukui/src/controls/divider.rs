// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `divider()`: a line across a page, between two parts of it.

use dukui_render::geometry::{Point, Rect};
use dukui_tokens::Token;

use super::canvas::{CanvasCx, canvas};
use crate::element::{Element, IntoElement};
use crate::layout::Length;
use crate::render::Painter;

/// How thick the line is.
const THICK: f64 = 1.0;

/// A line as wide as the room it has. It is for the eye alone: the screen
/// reader goes past it, so what follows has a heading of its own where it is
/// a part of its own.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(sound: Element<()>, picture: Element<()>) -> Element<()> {
/// col![sound, divider(), picture].spacing(14.0).into_element()
/// # }
/// ```
#[must_use]
#[track_caller]
pub fn divider<C>() -> Element<C> {
    let line = canvas(|painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        painter.fill(&Rect::new(Point::default(), cx.size()), cx.color(Token::Border));
    });
    line.redraw_when(&()).height(Length::Fixed(THICK))
}
