// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a font field opens: a field to search in, and under it the lines of
//! the list that show, each family written in itself with a sample at its
//! end. The parts send their commands to the field (`controls::own`), which
//! keeps what is searched for, which family the keys are on and where the
//! list starts.
//!
//! Only the lines that show are elements, so opening the list reads the
//! files of those fonts and of no others.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use crate::access::{self, Action, Role, State};
use crate::command::{Attributes, Commands, Route, SetsValue, Uses};
use crate::controls::look::{Touch, from_start, two_stops};
use crate::controls::own::{Own, frame};
use crate::controls::{paint_tick, search_field, text};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, Node};
use crate::layout::{self, Length};
use crate::popover::{Ground, bubble};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, UpdateCx,
};

/// How wide the list is, in logical pixels.
const WIDTH: f64 = 360.0;

/// How many lines of the list show at once.
pub(super) const LINES: usize = 10;

/// How tall the letters of a family's name are, larger than a control's so
/// that its shapes tell.
const NAME: f32 = 16.0;

/// Room above and below a line's words, before them, which holds the mark
/// of the chosen one, after them, and between a name and its sample.
const DOWN: f64 = 3.0;
const MARK: f64 = 20.0;
const ACROSS: f64 = 6.0;
const APART: f64 = 16.0;

/// The room between two lines.
const BETWEEN: f64 = 1.0;

/// How far a wheel or a touchpad goes for one line.
const PER_LINE: f64 = 28.0;

/// What the parts of the list send to the field.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FontCmd {
    /// The words searched for.
    Find(String),
    /// Moves the light by so many families.
    Move(isize),
    /// Scrolls the list by so many lines, and leaves the light.
    Scroll(isize),
    /// Takes the family that the light is on.
    Take,
    /// Takes the family with this name.
    Pick(String),
    /// Closes the list and changes nothing.
    Close,
}

impl Commands for FontCmd {
    fn id(&self) -> &'static str {
        match self {
            FontCmd::Find(_) => "dukui-font.find",
            FontCmd::Move(_) => "dukui-font.move",
            FontCmd::Scroll(_) => "dukui-font.scroll",
            FontCmd::Take => "dukui-font.take",
            FontCmd::Pick(_) => "dukui-font.pick",
            FontCmd::Close => "dukui-font.close",
        }
    }

    // Internal, so that no palette, menu or client offers them.
    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        matches!(self, FontCmd::Find(_)).then(|| Text::message("dukui-font-find"))
    }
}

impl SetsValue<String> for FontCmd {
    fn with_value(self, value: String) -> FontCmd {
        match self {
            FontCmd::Find(_) => FontCmd::Find(value),
            other => other,
        }
    }
}

impl Uses<FontCmd> for Own {
    fn route() -> Route {
        Route::Shower
    }
}

fn act(command: FontCmd) -> Act {
    Act::new(Rc::new(command), <Own as Uses<FontCmd>>::route())
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Line {
    /// The name of the script of the families after it.
    Group(String),
    Font {
        family: Arc<str>,
        sample: Arc<str>,
        /// Its place among the families found, from 0.
        at: usize,
    },
}

/// What the list shows.
pub(super) struct Shows<'a> {
    /// What the list is called: the field's name.
    pub(super) name: Text,
    pub(super) query: &'a str,
    /// The lines that show.
    pub(super) lines: &'a [Line],
    /// How many families were found.
    pub(super) count: usize,
    /// The place of the family that the keys are on.
    pub(super) lit: usize,
    /// The family that the app holds.
    pub(super) chosen: &'a str,
}

impl Shows<'_> {
    /// The list in its bubble under the field.
    pub(super) fn surface(&self) -> Rc<Node> {
        let ground = Ground::Panel { toward: Some(Edge::Top), edge: Token::Control, hint: false };
        bubble(ground, self.view().node)
    }

    /// The field to search in, and the lines.
    pub(super) fn view(&self) -> Element<Own> {
        let search =
            search_field(self.query, FontCmd::Find).on_submit(FontCmd::Take).width(Length::Fill);
        let found = if self.lines.is_empty() {
            text(Text::message("dukui-font-none")).muted().into_element()
        } else {
            self.list()
        };
        let body = layout::col(vec![search, found]).spacing(8.0).width(Length::Fixed(WIDTH));
        frame(self.name.clone(), keys, body)
    }

    fn list(&self) -> Element<Own> {
        let lines = self.lines.iter().map(|line| {
            let kind = LineKind {
                line: line.clone(),
                count: self.count,
                is_lit: matches!(line, Line::Font { at, .. } if *at == self.lit),
                is_chosen: matches!(line, Line::Font { family, .. } if **family == *self.chosen),
            };
            Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
        });
        let list = ListKind { name: self.name.clone(), count: self.count };
        Element::new(Kind::Widget(Rc::new(list)), lines.collect(), false)
    }
}

/// What a key does that the field to search in leaves.
fn keys(key: &KeyEvent) -> Option<Act> {
    if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) {
        return None;
    }
    let page = LINES.cast_signed() - 1;
    Some(act(match key.key() {
        Key::Named(Named::Down) => FontCmd::Move(1),
        Key::Named(Named::Up) => FontCmd::Move(-1),
        Key::Named(Named::PageDown) => FontCmd::Move(page),
        Key::Named(Named::PageUp) => FontCmd::Move(-page),
        Key::Named(Named::Enter) => FontCmd::Take,
        Key::Named(Named::Escape) => FontCmd::Close,
        _ => return None,
    }))
}

/// What holds the lines, and scrolls them.
#[derive(Clone, PartialEq)]
struct ListKind {
    name: Text,
    count: usize,
}

impl ElementKind for ListKind {
    fn name(&self) -> &'static str {
        "font_list"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ListWidget { kind: self.clone(), scrolled: 0.0 })
    }
}

struct ListWidget {
    kind: ListKind,
    /// How far was scrolled since the last whole line.
    scrolled: f64,
}

impl AnyWidget for ListWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ListKind>() else { return };
        if *kind != self.kind {
            self.kind = kind.clone();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = room.max.width.min(WIDTH);
        let (least, most) = (Size::new(width, 0.0), Size::new(width, f64::INFINITY));
        let mut down = 0.0;
        for index in 0..cx.len() {
            let size = cx.measure(index, Constraints { min: least, max: most });
            cx.place(index, Point::new(0.0, down), size);
            down += size.height + BETWEEN;
        }
        room.fit(Size::new(width, (down - BETWEEN).max(0.0)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Scroll(scroll) = event else { return Handled::No };
        self.scrolled += scroll.delta().y;
        let lines = (self.scrolled / PER_LINE).trunc();
        self.scrolled -= lines * PER_LINE;
        if lines != 0.0 {
            #[expect(clippy::cast_possible_truncation, reason = "a scroll is of a few lines")]
            cx.send(act(FontCmd::Scroll(lines as isize)));
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::List);
        node.set_name(self.kind.name.clone());
        node.set_description(how_many(self.kind.count));
    }
}

/// What is said of how many families were found.
pub(super) fn how_many(count: usize) -> Text {
    Text::message("dukui-font-count").arg("count", count)
}

/// A line as its element says.
#[derive(Clone, PartialEq)]
struct LineKind {
    line: Line,
    count: usize,
    /// Whether the keys are on it.
    is_lit: bool,
    is_chosen: bool,
}

impl ElementKind for LineKind {
    fn name(&self) -> &'static str {
        "font_line"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(LineWidget {
            kind: self.clone(),
            touch: Touch::default(),
            words: None,
            sample: None,
        })
    }
}

struct LineWidget {
    kind: LineKind,
    touch: Touch,
    words: Option<Arc<Laid>>,
    sample: Option<Arc<Laid>>,
}

impl AnyWidget for LineWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<LineKind>() else { return };
        if kind.line != self.kind.line {
            cx.relayout();
        }
        if *kind != self.kind {
            self.kind = kind.clone();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let across = room.max.width;
        let (words, sample) = match &self.kind.line {
            Line::Group(name) => (cx.line(name, &TextStyle::caption(), Some(across)), None),
            Line::Font { family, sample, .. } => {
                let style = TextStyle::body().font(family).size(NAME);
                let inside = (across - MARK - ACROSS).max(0.0);
                let words = cx.line(family, &style, Some(inside));
                let left = inside - words.size().width - APART;
                let style = TextStyle::body().font(family);
                let sample = (left > APART).then(|| cx.line(sample, &style, Some(left)));
                (words, sample)
            }
        };
        let height = words.size().height + 2.0 * DOWN;
        (self.words, self.sample) = (Some(words), sample);
        room.fit(Size::new(across, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let Some(words) = &self.words else { return };
        let Line::Font { .. } = self.kind.line else {
            let x = from_start(bounds, cx.direction(), 0.0, words.size().width);
            let at = Point::new(x, bounds.top() + DOWN);
            return words.paint(painter, at, cx.color(Token::Muted), Antialias::Gray);
        };
        let colors = match (self.kind.is_chosen, self.kind.is_lit || self.touch.hovered) {
            (true, _) => Some(("item.selected.1", "item.selected.2", "item.selected.border")),
            (false, true) => Some(("item.hover.1", "item.hover.2", "item.hover.border")),
            (false, false) => None,
        };
        let (mut ink, mut pale) = (Token::Text, Token::Muted);
        if let Some((top, bottom, border)) = colors {
            let radius = cx.token_size("corner.field");
            let outline = RoundedRect::new(bounds, radius);
            if cx.high_contrast() {
                // One color says both, so the chosen family has its mark
                // alone where the light is on another.
                if self.kind.is_lit || self.touch.hovered {
                    painter.fill(&outline, cx.color(Token::Accent));
                    (ink, pale) = (Token::OnAccent, Token::OnAccent);
                }
            } else {
                let paint = two_stops(&bounds, cx.color_named(top), cx.color_named(bottom));
                painter.fill(&outline, paint);
                let edge = RoundedRect::new(bounds.inset(0.5), radius);
                painter.stroke(&edge, cx.color_named(border), &StrokeStyle::new(1.0));
            }
            // The light shows on the chosen family too.
            if self.kind.is_lit && self.kind.is_chosen && !cx.high_contrast() {
                let edge = RoundedRect::new(bounds.inset(1.0), radius);
                painter.stroke(&edge, cx.color(Token::Focus), &StrokeStyle::new(2.0));
            }
        }
        if self.kind.is_chosen {
            paint_tick(cx, painter, bounds, ink);
        }
        let x = from_start(bounds, cx.direction(), MARK, words.size().width);
        let at = Point::new(x, bounds.top() + DOWN);
        words.paint(painter, at, cx.color(ink), Antialias::Gray);
        let Some(sample) = &self.sample else { return };
        let across = bounds.width() - ACROSS - sample.size().width;
        let x = from_start(bounds, cx.direction(), across, sample.size().width);
        let top = bounds.top() + ((bounds.height() - sample.size().height) / 2.0).round();
        sample.paint(painter, Point::new(x, top), cx.color(pale), Antialias::Gray);
    }

    // The keyboard stays in the field to search in, whose arrows move the
    // light.
    fn focus(&self) -> Focus {
        Focus::None
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Line::Font { family, .. } = &self.kind.line else { return Handled::No };
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            cx.send(act(FontCmd::Pick(family.to_string())));
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match &self.kind.line {
            Line::Group(name) => {
                node.set_role(Role::Label);
                node.set_name(Text::data(name));
            }
            Line::Font { family, at, .. } => {
                node.set_role(Role::ListItem);
                node.set_name(Text::data(family));
                node.set_position(at + 1, self.kind.count);
                node.add_action(Action::Default);
                if self.kind.is_lit {
                    node.set_state(State::Selected);
                }
                if self.kind.is_chosen {
                    node.set_state(State::Checked);
                }
            }
        }
    }
}
