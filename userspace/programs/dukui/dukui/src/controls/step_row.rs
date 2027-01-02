// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `step_row(icon, title)`: the row of a list of steps that were taken and
//! can be undone one by one, such as the history of an account's settings
//! or of a folder's files.
//!
//! The app keeps the steps and undoes them; this only shows one. What a
//! window undoes in a row, newest first, is `Cx::undo`'s, which needs no
//! list of the app's. The list, its empty state and what stands under it are
//! a [`list`](crate::list()) and what the app puts around it.

use dukui_text::{TextStyle, Weight};

use crate::command::{Commands, Uses};
use crate::element::{Element, IntoElement};
use crate::format;
use crate::layout::{Children, Inset, Layout, Point, Rect, Size, Space, layout};
use crate::time::DateTime;
use crate::widget::Constraints;
use crate::{Text, button, col, icon, text, wrap};

/// How wide the place of a step's time is, and that of what can be done
/// about it, so both line up down the list.
const TIME: f64 = 120.0;
const END: f64 = 168.0;

/// How wide a row is that may be as wide as it likes.
const NATURAL: f64 = 560.0;

/// The least room for what the step is beside those two. In a row with less,
/// the time stands under the words, and the button takes its own width only.
const WORDS: f64 = 140.0;

/// A step's row, as [`step_row`] makes it.
pub struct StepRow<C> {
    icon: String,
    title: Text,
    detail: Option<Element<C>>,
    at: Option<Text>,
    end: Option<Element<C>>,
}

/// The row of a step: the picture `icon` and `title`, what was done.
#[must_use]
pub fn step_row<C>(icon: &str, title: impl Into<Text>) -> StepRow<C> {
    StepRow { icon: icon.to_owned(), title: title.into(), detail: None, at: None, end: None }
}

impl<C: 'static> StepRow<C> {
    /// A line below the title, which says what the step touched.
    #[must_use]
    pub fn detail(mut self, words: impl Into<Text>) -> StepRow<C> {
        self.detail = Some(text(words.into()).caption().single_line().into_element());
        self
    }

    /// When the step was taken, seen from `now`: the time of day for
    /// today's, "Yesterday", and else the date, as the person writes them.
    /// The words hold for the day of `now`: an app whose list stays open
    /// over midnight shows it again on
    /// [`SystemEvent::DayChanged`](crate::SystemEvent::DayChanged).
    #[must_use]
    pub fn at(mut self, at: DateTime, now: DateTime) -> StepRow<C> {
        self.at = Some(if at.date() == now.date() {
            format::time(at.time())
        } else {
            format::day(at.date(), now.date())
        });
        self
    }

    /// The step can be undone: a button sends `command`, and says its name.
    #[must_use]
    pub fn undo<G: Commands>(mut self, command: G) -> StepRow<C>
    where
        C: Uses<G>,
    {
        self.end = Some(button(command).into_element());
        self
    }

    /// The step is undone: the row says so, and a button sends `redo`, which
    /// does it again.
    #[must_use]
    pub fn undone<G: Commands>(mut self, redo: G) -> StepRow<C>
    where
        C: Uses<G>,
    {
        let said = text(Text::message("dukui-step-undone")).caption().single_line().into_element();
        let again = button(redo).into_element();
        self.end = Some(wrap![said, again].into_element());
        self
    }

    /// The step cannot be undone, because of `reason`, which stands where
    /// its button would, in the muted color.
    #[must_use]
    pub fn kept(mut self, reason: impl Into<Text>) -> StepRow<C> {
        self.end = Some(text(reason.into()).caption().into_element());
        self
    }
}

impl<C: 'static> IntoElement<C> for StepRow<C> {
    fn into_element(self) -> Element<C> {
        let strong = TextStyle::body().weight(Weight::Semibold);
        let title = text(self.title).style(strong).single_line().into_element();
        let words = col([Some(title), self.detail].into_iter().flatten()).spacing(2.0);
        let at = self.at.map_or_else(Element::empty, |at| text(at).caption().into_element());
        let end = self.end.unwrap_or_else(Element::empty);
        let parts = [icon::decorative(&self.icon), words, at, end];
        let keyed = parts.into_iter().enumerate().map(|(part, element)| element.key(part));
        layout(Columns, keyed).padding(Inset::vertical(6.0).horizontal(10.0))
    }
}

/// Places the picture, the words, the time and what can be done about it, in
/// columns that line up down the list where the row has the room.
struct Columns;

const ICON: usize = 0;
const SAID: usize = 1;
const AT: usize = 2;
const UNDO: usize = 3;

/// The places of a row's parts, and how high it is.
struct Placed {
    parts: [Rect; 4],
    size: Size,
}

impl Columns {
    fn places(width: f64, children: &mut Children<'_>) -> Placed {
        let gap = children.space(Space::Related);
        let loose = |width: f64| Constraints::loose(Size::new(width.max(0.0), f64::INFINITY));
        let icon = children.measure(ICON, loose(width));
        let start = icon.width + gap;
        let in_columns = width - start - 2.0 * gap - TIME - END >= WORDS;
        let most = if in_columns { END } else { (width - start) / 2.0 };
        let end = children.measure(UNDO, loose(most));
        let at = children.measure(AT, loose(if in_columns { TIME } else { width - start }));
        let room = if in_columns {
            width - start - 2.0 * gap - TIME - END
        } else {
            width - start - if end.width > 0.0 { gap + end.width } else { 0.0 }
        };
        let words = children.measure(SAID, loose(room));
        let below = if in_columns { 0.0 } else { at.height };
        let height = icon.height.max(words.height + below).max(end.height).max(at.height);
        let middle = |size: Size| (height - size.height) / 2.0;
        let top = (height - words.height - below) / 2.0;
        let at_origin = if in_columns {
            Point::new(start + room + gap, middle(at))
        } else {
            Point::new(start, top + words.height)
        };
        let parts = [
            Rect::new(Point::new(0.0, middle(icon)), icon),
            Rect::new(Point::new(start, top), words),
            Rect::new(at_origin, at),
            Rect::new(Point::new(width - end.width, middle(end)), end),
        ];
        Placed { parts, size: Size::new(width, height) }
    }
}

impl Layout for Columns {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { NATURAL };
        room.fit(Columns::places(width, children).size)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let placed = Columns::places(bounds.width(), children);
        for (part, place) in placed.parts.into_iter().enumerate() {
            children.place(part, place.origin, place.size);
        }
    }
}
