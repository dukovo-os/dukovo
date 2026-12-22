// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test widgets. A stamp only keeps a number, so the tests of what a node
//! keeps between views can tell which widget it kept. A tracer is a tiny
//! control that takes every path a widget takes: it asks for a size or
//! measures a text, has a baseline, paints, sends a command, records the
//! events it gets and describes itself to a screen reader.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dukui_platform::CursorShape;
use dukui_tokens::Token;

use super::{
    AccessCx, AnyWidget, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    PointerPhase, UpdateCx,
};
use crate::access::{self, Role, TextRun};
use crate::element::{Act, Element, ElementKind, Kind};
use crate::layout::{Point, Size};
use crate::render::Painter;
use crate::style::ControlSize;
use crate::text::Text;
use crate::widget::BuildCx;

/// A widget that keeps `0` and does nothing else.
pub(crate) struct Stamp(pub(crate) u64);

impl AnyWidget for Stamp {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.min
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// The width of a character of a probe's text.
const ADVANCE: f64 = 7.0;
/// The height of a line of a probe's text.
const LINE_HEIGHT: f64 = 15.0;

/// `text` laid out for `width`, every character 7 px wide and every line
/// 15 px tall, breaking lines between words: the size is the same on every
/// machine, so layout tests need no fonts. Returns the size and the first
/// line's baseline.
fn fixed_measure(text: &str, width: Option<f64>) -> (Size, f64) {
    let fits = width.map_or(usize::MAX, |width| (width / ADVANCE).floor() as usize);
    let mut lines = 0_usize;
    let mut widest = 0_usize;
    for paragraph in text.split('\n') {
        let mut line = 0_usize;
        lines += 1;
        for word in paragraph.split(' ') {
            let word = word.chars().count();
            let with_word = if line == 0 { word } else { line + 1 + word };
            if line > 0 && with_word > fits {
                widest = widest.max(line);
                lines += 1;
                line = word;
            } else {
                line = with_word;
            }
        }
        widest = widest.max(line);
    }
    (Size::new(widest as f64 * ADVANCE, lines as f64 * LINE_HEIGHT), LINE_HEIGHT * 0.8)
}

/// The events a probe got, for the test to read.
pub(crate) type Seen = Rc<RefCell<Vec<Event>>>;

/// A tracer's element; `probe(..)` makes one.
#[derive(Clone)]
pub(crate) struct Tracer {
    /// The size it asks for, when it measures no text.
    pub(crate) size: Size,
    /// A text it measures with the fixed measurer instead.
    pub(crate) text: Option<&'static str>,
    /// Its accessible name.
    pub(crate) name: &'static str,
    /// What a press or the default action sends.
    pub(crate) act: Option<Act>,
    /// How many times its widget was laid out.
    pub(crate) layouts: Rc<Cell<u32>>,
    /// The control size it was last laid out at.
    pub(crate) control_size: Rc<Cell<ControlSize>>,
    /// Whether it handles the pointer's events and the screen reader's
    /// actions. It never handles a scroll or a key.
    pub(crate) handles: bool,
    /// The pointer's shape it asks for while the pointer is over it.
    pub(crate) cursor: Option<CursorShape>,
    /// How it takes the keyboard's focus.
    pub(crate) focus: Focus,
    /// The events it got.
    pub(crate) seen: Seen,
}

impl Tracer {
    /// A probe of `width` by `height` that handles presses.
    pub(crate) fn new(width: f64, height: f64) -> Tracer {
        Tracer {
            size: Size::new(width, height),
            text: None,
            name: "probe",
            act: None,
            layouts: Rc::default(),
            control_size: Rc::default(),
            handles: true,
            cursor: None,
            focus: Focus::None,
            seen: Seen::default(),
        }
    }

    pub(crate) fn element<C>(&self) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(self.clone())), Vec::new(), false)
    }
}

/// A probe of `width` by `height`.
pub(crate) fn probe<C>(width: f64, height: f64) -> Element<C> {
    Tracer::new(width, height).element()
}

/// A probe that measures `text`.
pub(crate) fn reading<C>(text: &'static str) -> Element<C> {
    Tracer { text: Some(text), ..Tracer::new(0.0, 0.0) }.element()
}

impl ElementKind for Tracer {
    fn name(&self) -> &'static str {
        "probe"
    }

    fn command(&self) -> Option<&Act> {
        self.act.as_ref()
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TracerWidget { probe: self.clone(), baseline: None })
    }
}

struct TracerWidget {
    probe: Tracer,
    baseline: Option<f64>,
}

impl AnyWidget for TracerWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        let Some(probe) = element.downcast_ref::<Tracer>() else { return };
        if probe.size != self.probe.size || probe.text != self.probe.text {
            cx.relayout();
        }
        if probe.name != self.probe.name {
            cx.accessibility_changed();
        }
        self.probe = probe.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.probe.layouts.set(self.probe.layouts.get() + 1);
        self.probe.control_size.set(cx.control_size());
        for child in 0..cx.len() {
            let size = cx.measure(child, Constraints { min: Size::default(), max: room.max });
            cx.place(child, Point::default(), size);
        }
        let Some(text) = self.probe.text else { return self.probe.size };
        let width = room.max.width.is_finite().then_some(room.max.width);
        let (size, baseline) = fixed_measure(text, width);
        self.baseline = Some(baseline);
        size
    }

    fn baseline(&self) -> Option<f64> {
        self.baseline
    }

    fn focus(&self) -> Focus {
        self.probe.focus
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(Token::Accent));
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.probe.seen.borrow_mut().push(event.clone());
        if let (Event::Pointer(_), Some(shape)) = (event, self.probe.cursor) {
            cx.set_cursor(shape);
        }
        let size = cx.size();
        let pressed = match event {
            Event::Pointer(pointer) => {
                let at = pointer.position();
                pointer.phase() == PointerPhase::Down
                    && (0.0..=size.width).contains(&at.x)
                    && (0.0..=size.height).contains(&at.y)
            }
            Event::Action(access::Action::Default) => true,
            _ => false,
        };
        if pressed && let Some(act) = &self.probe.act {
            cx.send(act.clone());
            cx.repaint();
        }
        match event {
            Event::Pointer(_) | Event::Action(_) if self.probe.handles => Handled::Yes,
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::verbatim(self.probe.name));
        node.add_action(access::Action::Default);
        if let Some(text) = self.probe.text {
            node.add_text_run(TextRun {
                text: text.to_owned(),
                rect: cx.bounds(),
                character_ends: text
                    .char_indices()
                    .map(|(at, character)| at + character.len_utf8())
                    .collect(),
                word_starts: Vec::new(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixed_measure;
    use crate::layout::Size;

    #[test]
    fn the_fixed_measurer_breaks_between_words() {
        let (one_line, _) = fixed_measure("Save all files", None);
        assert_eq!(one_line, Size::new(98.0, 15.0));
        let (wrapped, _) = fixed_measure("Save all files", Some(60.0));
        assert_eq!(wrapped, Size::new(56.0, 30.0));
        let (long_word, _) = fixed_measure("Unbreakable", Some(30.0));
        assert_eq!(long_word, Size::new(77.0, 15.0), "a word wider than the room overflows");
    }
}
