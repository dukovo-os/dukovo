// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The calendar a date field opens: what it holds while it is open, its
//! cells, and the two widgets that lay them out and draw them.
//!
//! The field keeps the keyboard's focus and all of the popup's state, as a
//! combo box does for its list (`host::popup`): the popup is named as such a
//! list, its cells are its rows, and a press, a release and the pointer over
//! a cell reach the field as `Event::Popup` with the cell's index. So
//! [`Popup::cells`] is the one list both the drawing and the field read.
//! When a press does the wrong day's work, compare the two.

use std::any::Any;
use std::cell::Cell as Flag;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::RangeShortcut;
use super::parts::{Reach, within};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::controls::calendar::{
    CELL_HEIGHT, CELL_WIDTH, DayLook, DayMark, HEADER, Month, WEEKDAYS, nth_weekday, paint_chevron,
    paint_day,
};
use crate::element::{Element, ElementKind, Kind, Node};
use crate::format::{self, DateStyle, Width};
use crate::host::popup::LIST;
use crate::render::Painter;
use crate::time::{Date, Weekday};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::window_tree::floating::paint_shadow;

/// Room around the popup's content and between its two months.
const PAD: f64 = 8.0;

/// How tall a shortcut's row is.
const SHORTCUT: f64 = 24.0;

const MONTH_WIDTH: f64 = CELL_WIDTH * 7.0;

/// What the calendar of a field holds while it is open.
pub(super) struct Popup {
    /// The day the keyboard is on.
    pub(super) lit: Date,
    /// The first day of the month that shows, or of the later of the two.
    pub(super) view: Date,
    /// The one end of a range that is chosen, while the other is not.
    pub(super) anchor: Option<Date>,
    /// The day a press is held on, from which a drag chooses a range.
    pub(super) pressed: Option<Date>,
    /// The day under the pointer.
    pub(super) hover: Option<Date>,
    /// The shortcut under the months that the keyboard is on, if it is on
    /// none of the days.
    pub(super) shortcut: Option<usize>,
    /// Whether two months show, as a range's do.
    pub(super) two: bool,
    /// Whether the room fits one month of the two, which the layout says.
    pub(super) narrow: Rc<Flag<bool>>,
    /// Differs whenever what shows does.
    pub(super) version: u64,
}

/// What a cell of the calendar is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CellWhat {
    Back,
    Ahead,
    Title(Date),
    Weekday(Weekday),
    Day {
        date: Date,
        look: DayLook,
    },
    /// A place of the grid with a day of another month, in a range's
    /// calendar, where that day shows in its own month.
    Gap,
    Shortcut {
        shortcut: RangeShortcut,
        /// The keyboard is on it.
        lit: bool,
    },
}

/// A cell and the month it stands with: 0 or 1, or 2 for the rows under
/// both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CellAt {
    pub(super) what: CellWhat,
    pub(super) block: usize,
}

impl Popup {
    pub(super) fn new(lit: Date, two: bool) -> Popup {
        Popup {
            lit,
            view: lit.first_of_month(),
            anchor: None,
            pressed: None,
            hover: None,
            shortcut: None,
            two,
            narrow: Rc::new(Flag::new(false)),
            version: 1,
        }
    }

    /// Lights `day`, moving the month that shows to where it is in sight.
    pub(super) fn light(&mut self, day: Date) {
        self.lit = day;
        self.shortcut = None;
        let month = day.first_of_month();
        let before = self.view.plus_months(-1);
        if !self.two || self.narrow.get() || month > self.view {
            self.view = month;
        } else if month < before {
            self.view = month.plus_months(1);
        }
        self.version += 1;
    }

    /// Moves the keyboard to the shortcut at `index`, or back to the days.
    pub(super) fn go_to_shortcut(&mut self, index: Option<usize>) {
        self.shortcut = index;
        self.version += 1;
    }

    /// The range that shows: from the chosen end to where the pointer or the
    /// keyboard is, while one end is chosen, else `value`.
    pub(super) fn range(&self, value: (Date, Date)) -> (Date, Date) {
        match self.anchor {
            Some(anchor) => {
                let other = self.hover.unwrap_or(self.lit);
                (anchor.min(other), anchor.max(other))
            }
            None => value,
        }
    }

    /// Every cell, in the order of the popup's rows.
    pub(super) fn cells(
        &self,
        value: (Date, Date),
        ranged: bool,
        today: Date,
        first_day: Weekday,
        reach: Reach,
        shortcuts: &[RangeShortcut],
    ) -> Vec<CellAt> {
        let mut cells = Vec::new();
        let months =
            if self.two { vec![self.view.plus_months(-1), self.view] } else { vec![self.view] };
        let (from, to) = self.range(value);
        for (block, month) in months.into_iter().enumerate() {
            let block = if self.two { block } else { 1 };
            let mut push = |what| cells.push(CellAt { what, block });
            push(CellWhat::Back);
            push(CellWhat::Title(month));
            push(CellWhat::Ahead);
            for offset in 0..7 {
                push(CellWhat::Weekday(nth_weekday(first_day, offset)));
            }
            let grid = Month::new(month, first_day);
            for index in 0..grid.rows * 7 {
                let date = grid.day(index);
                let inside = date.first_of_month() == month;
                if ranged && !inside {
                    push(CellWhat::Gap);
                    continue;
                }
                let mark = if !ranged {
                    (date == value.0).then_some(DayMark::Chosen)
                } else if date == from || date == to {
                    Some(DayMark::Chosen)
                } else {
                    (from < date && date < to).then_some(DayMark::Between)
                };
                let look = DayLook {
                    mark,
                    today: date == today,
                    inside,
                    reach: within(date, reach) == date,
                    lit: date == self.lit && self.shortcut.is_none(),
                };
                push(CellWhat::Day { date, look });
            }
        }
        for (index, &shortcut) in shortcuts.iter().enumerate() {
            let what = CellWhat::Shortcut { shortcut, lit: self.shortcut == Some(index) };
            cells.push(CellAt { what, block: 2 });
        }
        cells
    }
}

/// The popup's content: the panel with a row for each of `cells`.
pub(super) fn panel(cells: &[CellAt], name: Text, narrow: &Rc<Flag<bool>>) -> Rc<Node> {
    let rows = cells
        .iter()
        .map(|cell| {
            let kind = DayCell { what: cell.what };
            Element::<()>::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
        })
        .collect();
    let blocks = cells.iter().map(|cell| (cell.block, cell.what)).collect();
    let kind = PanelKind { name, blocks, narrow: Rc::clone(narrow) };
    Element::<()>::new(Kind::Widget(Rc::new(kind)), rows, false).node
}

#[derive(Clone)]
struct PanelKind {
    name: Text,
    blocks: Vec<(usize, CellWhat)>,
    narrow: Rc<Flag<bool>>,
}

impl ElementKind for PanelKind {
    /// The name by which the window knows a popup whose widget keeps the
    /// focus and takes the presses on its rows.
    fn name(&self) -> &'static str {
        LIST
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Panel { kind: self.clone() })
    }
}

struct Panel {
    kind: PanelKind,
}

impl AnyWidget for Panel {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<PanelKind>() {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let two = self.kind.blocks.iter().any(|(block, _)| *block == 0);
        let wide = 2.0 * MONTH_WIDTH + 3.0 * PAD;
        let narrow = two && room.max.width < wide;
        self.kind.narrow.set(narrow);
        let both = two && !narrow;
        let width = if both { wide } else { MONTH_WIDTH + 2.0 * PAD };
        // Where each month's cells have got to.
        let mut days = [0_usize; 2];
        let mut weekdays = [0_usize; 2];
        let mut bottom = PAD;
        let mut shortcuts = Vec::new();
        for (index, &(block, what)) in self.kind.blocks.iter().enumerate() {
            if block == 2 {
                shortcuts.push(index);
                continue;
            }
            let hidden = (block == 0 && narrow)
                || (both && block == 0 && what == CellWhat::Ahead)
                || (both && block == 1 && what == CellWhat::Back);
            let left = PAD + if both && block == 1 { MONTH_WIDTH + PAD } else { 0.0 };
            let cell = Size::new(CELL_WIDTH, CELL_HEIGHT);
            let header = Size::new(CELL_WIDTH, HEADER);
            let (at, size) = match what {
                CellWhat::Back => (Point::new(left, PAD), header),
                CellWhat::Ahead => (Point::new(left + MONTH_WIDTH - CELL_WIDTH, PAD), header),
                CellWhat::Title(_) => (
                    Point::new(left + CELL_WIDTH, PAD),
                    Size::new(MONTH_WIDTH - 2.0 * CELL_WIDTH, HEADER),
                ),
                CellWhat::Weekday(_) => {
                    let column = weekdays[block];
                    weekdays[block] += 1;
                    let at = Point::new(left + column as f64 * CELL_WIDTH, PAD + HEADER);
                    (at, Size::new(CELL_WIDTH, WEEKDAYS))
                }
                _ => {
                    let place = days[block];
                    days[block] += 1;
                    let at = Point::new(
                        left + (place % 7) as f64 * CELL_WIDTH,
                        PAD + HEADER + WEEKDAYS + (place / 7) as f64 * CELL_HEIGHT,
                    );
                    (at, cell)
                }
            };
            let size = if hidden { Size::default() } else { size };
            let size = cx.measure(index, Constraints::tight(size));
            cx.place(index, at, size);
            if !hidden {
                bottom = bottom.max(at.y + size.height);
            }
        }
        for index in shortcuts {
            let size = Size::new(width - 2.0 * PAD, SHORTCUT);
            let size = cx.measure(index, Constraints::tight(size));
            cx.place(index, Point::new(PAD, bottom), size);
            bottom += size.height;
        }
        Size::new(width, bottom + PAD)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.field");
        paint_shadow(cx, painter, bounds, radius);
        painter.fill(&RoundedRect::new(bounds, radius), cx.color(Token::Pane));
        let edge = if cx.high_contrast() { Token::Text } else { Token::Border };
        painter.stroke(
            &RoundedRect::new(bounds.inset(0.5), radius),
            cx.color(edge),
            &StrokeStyle::new(1.0),
        );
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Grid);
        node.set_name(self.kind.name.clone());
    }
}

/// One cell of the calendar, which only draws: the field acts for it.
#[derive(Clone)]
struct DayCell {
    what: CellWhat,
}

impl DayCell {
    /// What it shows, in words.
    fn words(&self) -> Option<Text> {
        Some(match self.what {
            CellWhat::Title(month) => format::month_year(month),
            CellWhat::Weekday(weekday) => format::weekday(weekday, Width::Short),
            CellWhat::Day { date, .. } => format::number(f64::from(date.day())),
            CellWhat::Shortcut { shortcut, .. } => shortcut.words(),
            CellWhat::Back | CellWhat::Ahead | CellWhat::Gap => return None,
        })
    }
}

impl ElementKind for DayCell {
    fn name(&self) -> &'static str {
        "date_cell"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CellWidget { kind: self.clone(), laid: None })
    }
}

struct CellWidget {
    kind: DayCell,
    laid: Option<Arc<Laid>>,
}

impl AnyWidget for CellWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<DayCell>() else { return };
        if kind.what != self.kind.what {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let style = match self.kind.what {
            CellWhat::Weekday(_) => TextStyle::caption(),
            _ => TextStyle::body(),
        };
        self.laid = self.kind.words().map(|words| {
            let words = cx.env().text(&words);
            cx.line(&words, &style, None)
        });
        room.fit(Size::default())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        if bounds.width() <= 0.0 {
            return;
        }
        let toward_start = cx.direction() == Direction::LeftToRight;
        let centered = |size: Size| {
            Point::new(
                bounds.left() + ((bounds.width() - size.width) / 2.0).round(),
                bounds.top() + ((bounds.height() - size.height) / 2.0).round(),
            )
        };
        match self.kind.what {
            CellWhat::Back => paint_chevron(cx, painter, bounds, toward_start, Token::Text),
            CellWhat::Ahead => paint_chevron(cx, painter, bounds, !toward_start, Token::Text),
            CellWhat::Day { look, .. } => {
                paint_day(cx, painter, bounds, look, self.laid.as_deref(), true);
            }
            CellWhat::Title(_) | CellWhat::Weekday(_) | CellWhat::Shortcut { .. } => {
                let Some(laid) = &self.laid else { return };
                let ink = match self.kind.what {
                    CellWhat::Weekday(_) => Token::Muted,
                    CellWhat::Shortcut { .. } => Token::Accent,
                    _ => Token::Text,
                };
                let ink = if cx.high_contrast() { Token::Text } else { ink };
                let mut at = centered(laid.size());
                if let CellWhat::Shortcut { lit, .. } = self.kind.what {
                    if lit {
                        let ring = RoundedRect::new(bounds.inset(1.0), 5.0);
                        painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
                    }
                    at.x = crate::controls::look::from_start(
                        Rect::new(bounds.origin, bounds.size),
                        cx.direction(),
                        4.0,
                        laid.size().width,
                    );
                }
                laid.paint(painter, at, cx.color(ink), Antialias::Gray);
            }
            CellWhat::Gap => {}
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        match self.kind.what {
            CellWhat::Back | CellWhat::Ahead => {
                node.set_role(Role::Button);
                node.set_name(Text::message(if self.kind.what == CellWhat::Back {
                    "dukui-date-earlier"
                } else {
                    "dukui-date-later"
                }));
                node.add_action(Action::Default);
            }
            CellWhat::Day { date, look } => {
                node.set_role(Role::GridCell);
                node.set_name(format::date(date, DateStyle::Full));
                if look.mark.is_some() {
                    node.set_state(State::Selected);
                }
                if look.today {
                    node.add_to_description([Text::message("dukui-calendar-today")]);
                }
                if look.reach {
                    node.add_action(Action::Default);
                } else {
                    node.set_disabled(Text::message("dukui-date-out-of-reach"));
                }
            }
            CellWhat::Shortcut { shortcut, .. } => {
                node.set_role(Role::Button);
                node.set_name(shortcut.words());
                node.add_action(Action::Default);
            }
            CellWhat::Title(month) => {
                node.set_role(Role::Label);
                node.set_name(format::month_year(month));
            }
            CellWhat::Weekday(_) | CellWhat::Gap => {}
        }
    }
}
