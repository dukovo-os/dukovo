// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cover(plate)`: a plate in the middle of a scene that waits. It shades
//! what stands before it in its parent, or hides it, and nothing in that is
//! a stop of the keyboard's while the cover shows (`AnyWidget::covers`). The
//! focus goes to the plate's prominent button as the cover comes, and to the
//! scene once it has gone.
//!
//! A cover is a scroll as large as the scene with the plate in its middle, so
//! the plate's shadow falls on the scene, and a scene lower than its plate
//! scrolls it. When the focus is not where it belongs, look at
//! `stop_of_new_cover` in `window_tree/focus.rs`.

use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Size};

use super::{AtMost, Plate, is_prominent};
use crate::access;
use crate::command::{Commands, Uses};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::{layout, scroll};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The least room between the plate and the edge of the scene.
const AROUND: f64 = 12.0;

/// What a scene is shaded with: enough for the plate to be what is looked at,
/// and little enough to see the scene.
const SHADE: Color = Color::hex("#060a14");
const SHADES: f32 = 0.30;

/// A plate over a scene that waits, as [`cover`] makes it.
pub struct Cover<C> {
    plate: Element<C>,
    widest: f64,
    ground: Option<Element<C>>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// `plate` in the middle of the scene it is put over, which it shades. The
/// plate is large, and as wide as its `.max_width(..)`; one that is higher
/// than the scene scrolls.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view<C: Commands>(game: Element<C>, paused: bool, go_on: C, stop: C) -> Element<C> {
/// let pause = paused.then(|| {
///     let plate = plate(Text::verbatim("Paused"))
///         .button(button(go_on.clone()).prominent())
///         .button(button(stop));
///     cover(plate).on_press_outside(go_on)
/// });
/// game.overlay(pause, Anchor::Center)
/// # }
/// ```
///
/// While it shows, neither the keyboard nor the screen reader reaches
/// anything in the scene, and the focus is on the plate's first prominent
/// button, so that Enter goes on. A strip or a bar beside the scene stays in
/// reach.
#[must_use]
#[track_caller]
pub fn cover<C>(plate: Plate<C>) -> Cover<C> {
    let mut plate = plate.large();
    let first = plate.buttons.iter().position(is_prominent);
    let buttons = std::mem::take(&mut plate.buttons).into_iter().enumerate();
    let marked = |(at, button): (usize, Element<C>)| {
        if first == Some(at) { button.initial_focus() } else { button }
    };
    plate.buttons = buttons.map(marked).collect();
    Cover { widest: plate.widest, plate: plate.card(), ground: None, made: MadeAt::here() }
}

impl<C> Cover<C> {
    /// Sends `command` when the person presses beside the plate, as
    /// [`IntoElement::on_press_outside`] says. A button of the plate does the
    /// same, for the keyboard.
    #[must_use]
    pub fn on_press_outside<G: Commands>(mut self, command: G) -> Cover<C>
    where
        C: Uses<G>,
    {
        self.plate = self.plate.on_press_outside(command);
        self
    }

    /// Hides the scene under `ground` in place of shading it: a game that
    /// goes by the clock isn't thought over while it waits.
    #[must_use]
    pub fn hiding(mut self, ground: impl IntoElement<C>) -> Cover<C> {
        self.ground = Some(ground.into_element());
        self
    }
}

impl<C> IntoElement<C> for Cover<C> {
    fn into_element(self) -> Element<C> {
        let middle = AtMost { widest: self.widest, fills: true };
        let plate = layout(middle, [self.plate.key("plate")]);
        let kind = CoverKind { hides: self.ground.is_some() };
        let parts =
            vec![self.ground.into_element(), scroll(plate).around(AROUND).filling().into_element()];
        Element::new(Kind::Widget(Rc::new(kind)), parts, false).made(self.made)
    }
}

struct CoverKind {
    /// Whether it has a ground of its own in place of the shade.
    hides: bool,
}

impl ElementKind for CoverKind {
    fn name(&self) -> &'static str {
        "cover"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CoverWidget { hides: self.hides })
    }
}

struct CoverWidget {
    hides: bool,
}

impl AnyWidget for CoverWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        let Some(kind) = element.downcast_ref::<CoverKind>() else { return };
        if kind.hides != self.hides {
            self.hides = kind.hides;
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let all = |max: f64, min: f64| if max.is_finite() { max } else { min };
        let all =
            Size::new(all(room.max.width, room.min.width), all(room.max.height, room.min.height));
        for part in 0..cx.len() {
            let size = cx.measure(part, Constraints::tight(all));
            cx.place(part, Point::new(0.0, 0.0), size);
        }
        all
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if !self.hides {
            painter.fill(&cx.bounds(), SHADE.with_alpha(SHADES));
        }
        cx.paint_children(painter);
    }

    fn covers(&self) -> bool {
        true
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
