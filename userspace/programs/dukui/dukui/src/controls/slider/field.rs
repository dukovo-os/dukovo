// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `slider(..).field()`: a number field beside a slider, for the same
//! command (section 12).
//!
//! The two are children of one node, so that a form labels them as one and
//! `cx.focus` of its id lands on the slider. The field is named as the
//! slider is and described as the place to type the number. It shows the
//! places that tell the slider's steps apart, and takes the slider's range.

use std::fmt::Display;

use dukui_render::geometry::{Point, Size};
use dukui_text::TextAlign;

use super::Scale;
use crate::Text;
use crate::access;
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::Length;
use crate::number::{Number, NumberFormat};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// How wide the field is, and the room between it and the slider.
const NUMBER: f64 = 58.0;
const GAP: f64 = 10.0;

/// How wide the slider is when the parent gives the pair room to choose.
const TRACK: f64 = 182.0;

/// Builds the field of a slider of `value` on `scale`, sending `command`.
pub(super) type FieldMaker<C, G, V> = fn(G, V, &Scale) -> Element<C>;

/// The field beside a slider that holds `value` on `scale`: the number
/// field of the same command.
pub(super) fn number_beside<C, G, V>(command: G, value: V, scale: &Scale) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: super::SliderValue + Number + Display,
{
    let at = V::at_position;
    let places = places(scale.small);
    let format =
        NumberFormat::decimal(places).range(at(scale.low)..=at(scale.high)).step(at(scale.small));
    crate::number_field(value, move |value: V| command.clone().with_value(value))
        .format(format)
        .text_align(TextAlign::End)
        .into_element()
        .description(Text::message("dukui-slider-type-number"))
}

/// How many digits after the point tell values `step` apart, four at most.
fn places(step: f64) -> u32 {
    let whole = |places: &u32| {
        let moved = step * 10_f64.powi(i32::try_from(*places).unwrap_or(4));
        (moved - moved.round()).abs() < 1e-9
    };
    (0..4).find(whole).unwrap_or(4)
}

/// `slider` with `field` beside it, as one node that a form labels `label`.
pub(super) fn beside<C>(
    slider: Element<C>,
    field: Element<C>,
    label: Text,
    made: MadeAt,
) -> Element<C> {
    let children = vec![slider.width(Length::Fill), field.width(Length::Fixed(NUMBER))];
    Element::new(Kind::Widget(std::rc::Rc::new(PairKind { label })), children, false).made(made)
}

#[derive(Clone, PartialEq)]
struct PairKind {
    label: Text,
}

impl ElementKind for PairKind {
    fn name(&self) -> &'static str {
        "slider with field"
    }

    fn form_label(&self) -> Option<Text> {
        Some(self.label.clone())
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Pair)
    }
}

struct Pair;

impl AnyWidget for Pair {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { TRACK + GAP + NUMBER };
        let width = width.max(room.min.width);
        let beside = (width - GAP - NUMBER).max(0.0);
        let height = room.max.height;
        let wide = Constraints { min: Size::new(beside, 0.0), max: Size::new(beside, height) };
        let slider = cx.measure(0, wide);
        let field = cx.measure(1, Constraints::loose(Size::new(NUMBER, height)));
        let size = room.fit(Size::new(width, slider.height.max(field.height)));
        let top = |height: f64| ((size.height - height) / 2.0).round().max(0.0);
        // Places are from the start edge, which a right-to-left region has
        // at the right.
        cx.place(0, Point::new(0.0, top(slider.height)), slider);
        cx.place(1, Point::new(beside + GAP, top(field.height)), field);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn entry(&self) -> Option<usize> {
        Some(0)
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
