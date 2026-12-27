// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `divider()`: a line between two parts of a page, across it or down it.

use dukui_render::geometry::{Point, Rect};
use dukui_tokens::Token;

use super::canvas::{CanvasCx, canvas};
use crate::element::{Element, IntoElement, MadeAt};
use crate::layout::Length;
use crate::render::Painter;

/// How thick the line is.
const THICK: f64 = 1.0;

/// A line between two parts of a page; [`divider`] makes it.
#[derive(Clone, Copy, Debug)]
#[must_use = "a divider shows nothing until a view has it"]
pub struct Divider {
    is_vertical: bool,
    made: MadeAt,
}

/// A line as wide as the room it has, or with [`Divider::vertical`] as high.
/// It is for the eye alone: the screen reader goes past it, so what follows
/// has a heading of its own where it is a part of its own.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(sound: Element<()>, picture: Element<()>) -> Element<()> {
/// col![sound, divider(), picture].spacing(14.0).into_element()
/// # }
/// ```
#[track_caller]
pub fn divider() -> Divider {
    Divider { is_vertical: false, made: MadeAt::here() }
}

impl Divider {
    /// Has the line stand between two parts that are side by side.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # fn view(tools: Element<()>, picture: Element<()>) -> Element<()> {
    /// row![tools, divider().vertical(), picture].spacing(0.0).into_element()
    /// # }
    /// ```
    pub fn vertical(mut self) -> Divider {
        self.is_vertical = true;
        self
    }
}

impl<C> IntoElement<C> for Divider {
    fn into_element(self) -> Element<C> {
        let line = canvas(|painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
            painter.fill(&Rect::new(Point::default(), cx.size()), cx.color(Token::Border));
        });
        let line = line.redraw_when(&());
        let line = if self.is_vertical {
            line.width(Length::Fixed(THICK)).height(Length::Fill)
        } else {
            line.height(Length::Fixed(THICK))
        };
        line.made(self.made)
    }
}
