// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip beside the text of a code editor: a sign on each line with
//! something to say, the lines' numbers, and the fold markers (section 14.9
//! of the design). It is on the left in every language, as code reads left
//! to right.
//!
//! The strip is as wide as the last line's number, so it stays as it is
//! while the text scrolls, and it draws only the lines in view. The reader
//! is given a part for each sign and each fold marker in view; a line's
//! number is said by Go to Line, whose field opens with it. When a sign is
//! on the wrong line, look at `EditorWidget::signs`; when a press does
//! nothing, at `EditorWidget::in_gutter`.

use std::ops::Range;
use std::rc::Rc;

use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_text::TextStyle;
use dukui_text::edit::Source;

use super::Look;
use super::diagnostics::WIDEST;
use super::marks::Marks;
use super::merged;
use super::widget::EditorWidget;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, Uses};
use crate::controls::look::paint_icon;
use crate::document::TextDocument;
use crate::element::{Act, Element, IntoElement, Node};
use crate::layout::{Align, Space};
use crate::render::{Painter, StrokeStyle};
use crate::style::Token;
use crate::widget::{AccessCx, EventCx, LayoutCx, PaintCx};
use crate::{Text, button, col, icon, row, text};

/// The room at the strip's ends and between its parts.
const PAD: f64 = 8.0;

/// The room the fold markers take across.
const MARKERS: f64 = 14.0;

/// The fewest digits there is room for, so a short document's strip keeps
/// its width as its tenth line comes.
const FEWEST: usize = 2;

/// A sign beside a line of a document: a change since the last save, a place
/// a program stops at.
pub struct GutterMark<C> {
    at: usize,
    icon: &'static str,
    description: Text,
    command: Option<Command<C>>,
}

/// What a press on a sign sends, and the button that sends it from a card.
struct Command<C> {
    act: Act,
    button: Rc<dyn Fn() -> Element<C>>,
}

impl<C: 'static> GutterMark<C> {
    /// A sign beside the line that holds the byte `at` of a document, with
    /// the icon `icon` and what it means: a whole sentence, which its card
    /// shows and the reader says.
    #[must_use]
    pub fn new(at: usize, icon: &'static str, description: impl Into<Text>) -> GutterMark<C> {
        GutterMark { at, icon, description: description.into(), command: None }
    }

    /// Sends `command` when the person presses the sign, and from a button
    /// on its card, which Show Details opens for the keyboard.
    #[must_use]
    pub fn command<G: Commands>(mut self, command: G) -> GutterMark<C>
    where
        C: Uses<G>,
    {
        self.command = Some(Command {
            act: Act::new(Rc::new(command.clone()), C::route()),
            button: Rc::new(move || button(command.clone()).into_element()),
        });
        self
    }
}

/// The gutter marks of a document as it was at one revision, sorted once,
/// when they are made. A clone shares them, so a view hands the ones its
/// component keeps to the editor each time.
pub struct GutterMarks<C>(Rc<Listed<C>>);

struct Listed<C> {
    revision: u64,
    items: Vec<GutterMark<C>>,
    marks: Marks<usize>,
}

impl<C> Clone for GutterMarks<C> {
    fn clone(&self) -> GutterMarks<C> {
        GutterMarks(Rc::clone(&self.0))
    }
}

impl<C> GutterMarks<C> {
    /// `marks` of `document` as it is now, in any order.
    #[must_use]
    pub fn new(
        document: &TextDocument,
        marks: impl IntoIterator<Item = GutterMark<C>>,
    ) -> GutterMarks<C> {
        let items: Vec<GutterMark<C>> = marks.into_iter().collect();
        let marks = Marks::new(items.iter().enumerate().map(|(at, item)| (item.at..item.at, at)));
        GutterMarks(Rc::new(Listed { revision: document.revision(), items, marks }))
    }
}

/// [`GutterMarks`], with the commands of the app hidden.
pub(super) trait Signs {
    /// The same for clones of one list.
    fn id(&self) -> *const ();

    fn revision(&self) -> u64;

    fn marks(&self) -> &Marks<usize>;

    fn icon(&self, number: usize) -> &'static str;

    fn description(&self, number: usize) -> Text;

    fn act(&self, number: usize) -> Option<Act>;

    /// What a card shows of the sign `number`.
    fn card(&self, number: usize) -> Rc<Node>;
}

impl<C: Commands> Signs for GutterMarks<C> {
    fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    fn revision(&self) -> u64 {
        self.0.revision
    }

    fn marks(&self) -> &Marks<usize> {
        &self.0.marks
    }

    fn icon(&self, number: usize) -> &'static str {
        self.0.items[number].icon
    }

    fn description(&self, number: usize) -> Text {
        self.0.items[number].description.clone()
    }

    fn act(&self, number: usize) -> Option<Act> {
        self.0.items[number].command.as_ref().map(|command| command.act.clone())
    }

    fn card(&self, number: usize) -> Rc<Node> {
        let item = &self.0.items[number];
        let words = text(item.description.clone()).max_width(WIDEST);
        let sign = icon(item.icon, item.description.clone());
        let mut lines: Vec<Element<C>> = vec![row![sign, words].align(Align::Start).into_element()];
        lines.extend(item.command.as_ref().map(|command| (command.button)()));
        col(lines).spacing(Space::Related).into_element().node
    }
}

/// Where the parts of the strip are, from its left edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Gutter {
    /// How wide it is: nothing where it has no part.
    pub(super) width: f64,
    /// Where the signs start, and how large they are.
    signs: Option<(f64, f64)>,
    /// Where the numbers end.
    numbers: Option<f64>,
    /// Where the signs of who a line is from start.
    origins: Option<f64>,
    /// Where the fold markers start.
    markers: Option<f64>,
}

/// What a point of the strip is on.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Beside {
    /// The signs of a line, whose bytes these are, and where they show.
    Signs(Range<usize>, Rect),
    /// The fold marker of the line that has these bytes.
    Marker(Range<usize>),
    /// The bar over a region of a merge.
    Bar(usize),
    /// Nothing that does something.
    Nothing,
}

/// The sign of a line: the diagnostic that matters most, or else the app's
/// first.
pub(super) enum Sign {
    Problem(usize, super::Severity),
    App(usize),
}

/// The bits of a part's key that say what kind of part it is.
pub(super) const KIND: u32 = 60;
const SIGN: u64 = 1;
const MARKER: u64 = 2;

impl EditorWidget {
    /// The numbers are as high as the letters they are beside.
    fn numbers_style(&self) -> TextStyle {
        let Look { size, lines, .. } = self.kind.look;
        let look = Look { mono: true, size, lines, ..Look::default() };
        look.style()
    }

    /// Finds how wide the strip is and where its parts are.
    pub(super) fn lay_out_gutter(&mut self, cx: &LayoutCx<'_>) {
        let Some(code) = &self.kind.code else { return };
        let mut gutter = Gutter::default();
        let mut at = PAD;
        if code.problems.is_some() || code.signs.is_some() {
            let icon = cx.icon_size();
            gutter.signs = Some((at, icon));
            at += icon + PAD;
        }
        if code.line_numbers {
            let digit = cx.line("0", &self.numbers_style(), None).size().width;
            let digits = self.work.lines().len().to_string().len().max(FEWEST);
            at += digits as f64 * digit;
            gutter.numbers = Some(at);
            at += PAD;
        }
        if self.has_origins() {
            gutter.origins = Some(at);
            at += merged::SIGN + PAD;
        }
        if code.folds.is_some() {
            gutter.markers = Some(at - PAD / 2.0);
            at += MARKERS - PAD / 2.0;
        }
        gutter.width = if at > PAD { at } else { 0.0 };
        self.gutter = gutter;
    }

    /// Draws the strip in `outer`, the editor's box, `edge` in from it.
    pub(super) fn paint_gutter(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
        edge: f64,
    ) {
        let gutter = self.gutter;
        if gutter.width == 0.0 {
            return;
        }
        let top = self.text_top().max(edge);
        let height = outer.height() - top - edge;
        let strip = Rect::new(
            Point::new(outer.left() + edge, outer.top() + top),
            Size::new(gutter.width - edge, height),
        );
        painter.fill(&strip, cx.color(Token::Pane));
        let line = Rect::new(Point::new(strip.right() - 1.0, strip.top()), Size::new(1.0, height));
        painter.fill(&line, cx.color(Token::Border));
        let view = self.input.view();
        let shown = Rect::new(
            Point::new(strip.left(), outer.top() + view.top()),
            Size::new(strip.width(), view.height()),
        );
        painter.clip(&shown, |painter| {
            for line in self.input.lines_in_view() {
                let middle = outer.top() + line.top + line.line / 2.0;
                if let Some((at, size)) = gutter.signs
                    && let Some(sign) = self.sign_of(&line.range)
                {
                    let place = Point::new(outer.left() + at, middle - size / 2.0);
                    paint_icon(
                        cx,
                        painter,
                        self.icon_of(&sign),
                        Rect::new(place, Size::new(size, size)),
                    );
                }
                if !line.starts {
                    continue;
                }
                if let Some(at) = gutter.origins
                    && let Some(origin) = self.origin_of(&line.range)
                {
                    let at = Point::new(outer.left() + at, middle);
                    merged::paint_origin(cx, painter, at, origin);
                }
                if let Some(end) = gutter.numbers {
                    let current = line.number == self.line_of_cursor();
                    let ink = cx.color(if current { Token::Text } else { Token::Muted });
                    let number =
                        cx.layout_text(&(line.number + 1).to_string(), &self.numbers_style(), None);
                    let at = Point::new(
                        outer.left() + end - number.width(),
                        outer.top() + line.top + line.baseline - number.baseline(),
                    );
                    number.paint(painter, at, ink);
                }
                if let Some(at) = gutter.markers
                    && let Some(folded) = self.marker_of(&line.range)
                {
                    let center = Point::new(outer.left() + at + MARKERS / 2.0, middle);
                    paint_marker(cx, painter, center, folded);
                }
            }
        });
    }

    /// The icon of `sign`.
    fn icon_of(&self, sign: &Sign) -> &'static str {
        match sign {
            Sign::Problem(_, severity) => severity.icon(),
            Sign::App(number) => {
                let signs = self.kind.code.as_ref().and_then(|code| code.signs.as_ref());
                signs.map_or("", |signs| signs.icon(*number))
            }
        }
    }

    /// The sign of the line `range`.
    fn sign_of(&self, range: &Range<usize>) -> Option<Sign> {
        let problems = self.marks.problems.touching(range);
        let worst = problems.iter().max_by_key(|mark| mark.what.severity);
        if let Some(worst) = worst {
            return Some(Sign::Problem(worst.what.number, worst.what.severity));
        }
        self.marks.signs.touching(range).first().map(|mark| Sign::App(mark.what))
    }

    /// The app's signs and the diagnostics of the line `range`.
    pub(super) fn signs(&self, range: &Range<usize>) -> (Vec<usize>, Vec<usize>) {
        let signs = self.marks.signs.touching(range).iter().map(|mark| mark.what).collect();
        let problems =
            self.marks.problems.touching(range).iter().map(|mark| mark.what.number).collect();
        (signs, problems)
    }

    /// Whether the line `range` has a fold marker, and whether what it
    /// marks is folded.
    fn marker_of(&self, range: &Range<usize>) -> Option<bool> {
        let folds = self.kind.code.as_ref()?.folds.as_ref()?;
        if self.folded.at_line(range).is_some() {
            return Some(true);
        }
        folds.can_fold(&self.marks.folds, &self.work, range).then_some(false)
    }

    /// What `point` of the control is on, when it is on the strip.
    pub(super) fn in_gutter(&self, point: Point) -> Option<Beside> {
        let gutter = self.gutter;
        if point.x >= gutter.width || point.y < self.text_top() {
            return None;
        }
        let mut lines = self.input.lines_in_view();
        let on = lines.find(|line| (line.top..line.top + line.height).contains(&point.y));
        let Some(line) = on else { return Some(Beside::Nothing) };
        if gutter.markers.is_some_and(|start| point.x >= start) {
            let marked = line.starts && self.marker_of(&line.range).is_some();
            return Some(if marked { Beside::Marker(line.range) } else { Beside::Nothing });
        }
        if let Some((start, size)) = gutter.signs
            && point.x < start + size + PAD / 2.0
            && self.sign_of(&line.range).is_some()
        {
            let place = Point::new(start, line.top);
            return Some(Beside::Signs(line.range, Rect::new(place, Size::new(size, line.height))));
        }
        Some(Beside::Nothing)
    }

    /// Does what a press on `beside` does.
    pub(super) fn press_beside(&mut self, cx: &mut EventCx<'_>, beside: &Beside) {
        match beside {
            Beside::Marker(range) => self.toggle_fold(cx, range),
            Beside::Signs(range, _) => {
                let signs = self.kind.code.as_ref().and_then(|code| code.signs.as_ref());
                let act = self
                    .marks
                    .signs
                    .touching(range)
                    .first()
                    .and_then(|mark| signs.and_then(|signs| signs.act(mark.what)));
                if let Some(act) = act {
                    cx.send(act);
                }
            }
            Beside::Bar(region) => self.press_bar(cx, *region, true),
            Beside::Nothing => {}
        }
    }

    /// Gives the reader a part for each sign and each fold marker in view.
    pub(super) fn describe_gutter(&self, cx: &AccessCx, node: &mut access::Node) {
        let bounds = cx.bounds();
        let place = |at: f64, wide: f64, top: f64, high: f64| {
            let origin = Point::new(bounds.left() + at, bounds.top() + top);
            Rect::new(origin, Size::new(wide, high))
        };
        let mut before = usize::MAX;
        for line in self.input.lines_in_view() {
            if line.number == before {
                continue;
            }
            before = line.number;
            let key = |kind: u64| kind << KIND | line.number as u64;
            let number = (line.number + 1) as f64;
            if let Some((at, size)) = self.gutter.signs
                && let Some(sign) = self.sign_of(&line.range)
                && let Some(code) = &self.kind.code
            {
                let (words, act) = match sign {
                    Sign::Problem(number, _) => {
                        (code.problems.as_ref().map(|problems| problems.said(number)), None)
                    }
                    Sign::App(number) => (
                        code.signs.as_ref().map(|signs| signs.description(number)),
                        code.signs.as_ref().and_then(|signs| signs.act(number)),
                    ),
                };
                let mut part = access::Node::default();
                part.set_in_line();
                part.set_role(if act.is_some() { Role::Button } else { Role::Image });
                part.set_name(
                    Text::message("dukui-editor-sign")
                        .arg("line", number)
                        .arg("words", words.unwrap_or_else(|| Text::verbatim(""))),
                );
                if act.is_some() {
                    part.add_action(Action::Default);
                }
                node.add_part(key(SIGN), place(at, size, line.top, line.height), part);
            }
            if let Some(at) = self.gutter.markers
                && let Some(folded) = self.marker_of(&line.range)
            {
                let mut part = access::Node::default();
                part.set_in_line();
                part.set_role(Role::Button);
                part.set_name(Text::message("dukui-editor-fold-marker").arg("line", number));
                part.set_state(if folded { State::Collapsed } else { State::Expanded });
                if let Some(fold) = self.folded.at_line(&line.range) {
                    part.set_description(super::folds::said(fold));
                }
                part.add_action(Action::Default);
                node.add_part(key(MARKER), place(at, MARKERS, line.top, line.height), part);
            }
        }
    }

    /// What of the strip the reader's part `key` is.
    pub(super) fn part_beside(&self, key: u64) -> Option<Beside> {
        if key >> KIND == merged::BAR {
            return self.bar_of(key);
        }
        let line = usize::try_from(key & ((1 << KIND) - 1)).ok()?;
        let range = self.work.paragraph(self.work.paragraph_start(line)?);
        match key >> KIND {
            SIGN => Some(Beside::Signs(range, Rect::default())),
            MARKER => Some(Beside::Marker(range)),
            _ => None,
        }
    }
}

/// Draws a fold marker with its middle at `center`: an angle that points
/// down at what it opens on, and across when that is folded.
fn paint_marker(cx: &PaintCx<'_>, painter: &mut Painter<'_>, center: Point, folded: bool) {
    let (reach, depth) = (3.5, 2.0);
    let at = |along: f64, across: f64| {
        if folded {
            Point::new(center.x + across, center.y + along)
        } else {
            Point::new(center.x + along, center.y + across)
        }
    };
    let mut path = Path::new();
    path.move_to(at(-reach, -depth));
    path.line_to(at(0.0, depth));
    path.line_to(at(reach, -depth));
    let ink = cx.color(if folded { Token::Text } else { Token::Muted });
    painter.stroke(&path, ink, &StrokeStyle::new(1.5));
}
