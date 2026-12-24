// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words and marks on the taskbar, which are light or dark by what shows
//! under them through its glass, with a soft shade behind them where
//! neither would be read ([`ink::read`]).

use std::cell::Cell;

use dukui::access::Node;
use dukui::layout::{Point, RoundedRect, Size};
use dukui::render::Painter;
use dukui::shell;
use dukui::style::Scheme;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use dukui::{Commands, Element};

use crate::taskbar::ink::{self, Cover, Glass, Ink, Read};
use crate::wallpaper::behind::Behind;

/// How soft the shade ends, and how far past what it lies behind it
/// reaches, so that it is whole there.
const SOFT: f64 = 3.0;
const PAST: f64 = 2.0 * SOFT;

/// What shows under words on the taskbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    /// The picture behind the bar.
    pub behind: Behind,
    /// How clear the bar is, of a hundred.
    pub transparency: u32,
    /// Whether the person's theme is the light one, whose bar is lighter.
    pub light: bool,
    /// The white of the plate that the words are on, from its top to its
    /// bottom: nothing for words on the bar itself.
    pub plate: [f32; 4],
}

impl Under {
    /// What shows under words on the frame of a panel, which lets nothing
    /// through and is dark in every theme.
    #[must_use]
    pub fn on_frame() -> Under {
        let behind = Behind::default();
        Under { behind, transparency: 0, light: false, plate: [0.0; 4] }
    }
}

/// Shows `drawn(Ink::Light)` or `drawn(Ink::Dark)`, whichever is read over
/// `under`.
pub fn toned<C: Commands>(under: Under, drawn: impl Fn(Ink) -> Element<C>) -> Element<C> {
    <Toned as Widget<C>>::element_with(under, [Ink::Light, Ink::Dark].map(drawn))
}

/// The widget half.
struct Toned {
    under: Under,
    /// How the words were read when they were drawn last, and on which
    /// glass, so that it is not worked out again for each frame.
    read: Cell<Option<(Glass, Read)>>,
}

impl Toned {
    /// How the words are read on `glass`.
    fn read(&self, glass: Glass) -> Read {
        if let Some((_, read)) = self.read.get().filter(|(on, _)| *on == glass) {
            return read;
        }
        let Under { behind, transparency, plate, .. } = &self.under;
        let read = ink::read(&glass, Cover::of(*transparency), behind, *plate);
        self.read.set(Some((glass, read)));
        read
    }
}

impl<C: Commands> Widget<C> for Toned {
    type Element = Under;

    fn build(element: &Under, _cx: &mut BuildCx<'_>) -> Self {
        Toned { under: *element, read: Cell::new(None) }
    }

    fn update(&mut self, element: &Under, cx: &mut UpdateCx<'_>) {
        if self.under != *element {
            (self.under, self.read) = (*element, Cell::new(None));
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let sizes = [0, 1].map(|child| cx.layout_child(child, room));
        for child in 0..sizes.len() {
            cx.place_child(child, Point::new(0.0, 0.0));
        }
        // They differ in their color alone.
        sizes[0]
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        // Such a bar is solid, and made for white words.
        let solid = cx.scheme() == Scheme::HighContrast || cx.reduce_transparency();
        let Read { ink, shade } = if solid {
            Read { ink: Ink::Light, shade: 0.0 }
        } else {
            self.read(Glass::of(self.under.light, shell::window_color(cx)))
        };
        if shade > 0.0 {
            let under = RoundedRect::new(cx.bounds().inset(-PAST), PAST);
            painter.blur(SOFT, |painter| {
                painter.fill(&under, ink.shade().with_alpha(shade));
            });
        }
        cx.paint_child(if ink == Ink::Light { 0 } else { 1 }, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
