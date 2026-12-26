// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The time above the lanes. To drag it moves what shows, and the wheel does
//! what it does over the lanes.
//!
//! The keyboard and the screen reader pass it by: Page Up and Page Down in
//! the lanes move the time too, and each thing says when it was.

use dukui::access::Node;
use dukui::prelude::*;
use dukui::widget::{
    AccessCx, BuildCx, Direction, Event, EventCx, Handled, LayoutCx, PaintCx, PointerButton,
    TextLayout, UpdateCx, Widget,
};
use trace_model::Time;

use super::command::TraceCommand;
use super::lanes::{bars_of, names_of, turned};
use super::paint::small;
use super::words;

/// How high it is.
const HEIGHT: f64 = 22.0;
/// How far one time is from the next at the least, in points, beside the
/// length of its words.
const APART: f64 = 30.0;
/// The longest that a time takes beside that, for the first guess.
const LENGTH: f64 = 40.0;
/// Between the line of a time and its words.
const AFTER_LINE: f64 = 4.0;
/// The most times that are shown: more than fit on any screen.
const TIMES_MOST: usize = 400;

/// The element of the time.
pub struct Ruler {
    /// The stretch that shows.
    pub time: Time,
}

impl Ruler {
    /// The element.
    pub fn into_element(self) -> Element<TraceCommand> {
        RulerWidget::element(self)
    }
}

/// The round time that is `at_least` or a bit more: 1, 2 or 5 and noughts,
/// in nanoseconds; and how many digits after the point it has in seconds.
fn round(at_least: f64) -> (u64, usize) {
    let mut ten = 1_u64;
    loop {
        for times in [1, 2, 5] {
            let step = ten.saturating_mul(times);
            if step as f64 >= at_least || step == u64::MAX {
                let digits = 9_usize.saturating_sub(ten.ilog10() as usize);
                return (step, digits);
            }
        }
        ten = ten.saturating_mul(10);
    }
}

/// The times between two views.
struct RulerWidget {
    time: Time,
    width: f64,
    /// Each with where it is, from the left end of the bars.
    times: Vec<(f64, TextLayout)>,
    /// Where the pointer was last, while it takes the time with it.
    held: Option<f64>,
}

impl RulerWidget {
    /// The times over bars `width` wide, `step` apart.
    fn place(&self, cx: &LayoutCx<'_>, width: f64, (step, digits): (u64, usize)) -> Placed {
        let Time { start, end } = self.time;
        let length = (end - start).max(1) as f64;
        let firsts = (start.div_ceil(step)..).map(|number| number.saturating_mul(step));
        let times = firsts.take_while(|&at| at < end).take(TIMES_MOST).map(|at| {
            let words = cx.layout_text(&cx.words(&words::moment(at, digits)), &small(), None);
            ((at - start) as f64 / length * width, words)
        });
        times.collect()
    }
}

/// The times, each with where it is.
type Placed = Vec<(f64, TextLayout)>;

impl Widget<TraceCommand> for RulerWidget {
    type Element = Ruler;

    fn build(ruler: &Ruler, _cx: &mut BuildCx<'_>) -> Self {
        RulerWidget { time: ruler.time.clone(), width: 0.0, times: Vec::new(), held: None }
    }

    fn update(&mut self, ruler: &Ruler, cx: &mut UpdateCx<'_>) {
        if self.time != ruler.time {
            self.time = ruler.time.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.width = room.max.width;
        let (_, width) = bars_of(self.width, cx.direction());
        let each_point = (self.time.end - self.time.start) as f64 / width;
        let times = self.place(cx, width, round(each_point * (LENGTH + APART)));
        let longest = times.iter().map(|(_, words)| words.width()).fold(0.0, f64::max);
        // Times with many digits, or in a language with longer ones, are
        // further from each other.
        self.times = if longest > LENGTH {
            self.place(cx, width, round(each_point * (longest + APART)))
        } else {
            times
        };
        Size::new(self.width, HEIGHT)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let is_mirrored = cx.direction() == Direction::RightToLeft;
        let (left, width) = bars_of(self.width, cx.direction());
        let names = names_of(self.width);
        let corner = if is_mirrored { bounds.right() - names } else { bounds.left() };
        let corner = Rect::new(Point::new(corner, bounds.top()), Size::new(names, HEIGHT));
        painter.fill(&corner, cx.color(Token::Pane));
        let line = cx.color(Token::Border);
        let bars = Point::new(bounds.left() + left, bounds.top());
        let bars = Rect::new(bars, Size::new(width, HEIGHT));
        painter.clip(&bars, |painter| {
            for (x, words) in &self.times {
                let x = bars.left() + x;
                let mark = Rect::new(Point::new(x, bounds.bottom() - 7.0), Size::new(1.0, 7.0));
                painter.fill(&mark, line);
                let top = bounds.top() + (HEIGHT - words.height()) / 2.0;
                let at = Point::new(x + AFTER_LINE, top);
                cx.draw_text(painter, words, at, cx.color(Token::Muted));
            }
        });
        let edge = if is_mirrored { corner.left() } else { corner.right() - 1.0 };
        painter.fill(&Rect::new(Point::new(edge, bounds.top()), Size::new(1.0, HEIGHT)), line);
        let below = Point::new(bounds.left(), bounds.bottom() - 1.0);
        painter.fill(&Rect::new(below, Size::new(bounds.width(), 1.0)), line);
    }

    fn event(&mut self, cx: &mut EventCx<'_, TraceCommand>, event: &Event) -> Handled {
        let (left, width) = bars_of(self.width, cx.direction());
        let pointer = match event {
            Event::Scroll(scroll) => {
                cx.send(turned(scroll, (scroll.position().x - left) / width, width));
                return Handled::Yes;
            }
            Event::Pointer(pointer) => pointer,
            _ => return Handled::No,
        };
        let x = pointer.position().x;
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                self.held = Some(x);
            }
            PointerPhase::Move => {
                let Some(last) = self.held.replace(x) else {
                    self.held = None;
                    return Handled::No;
                };
                cx.send(TraceCommand::Pan((last - x) / width));
            }
            PointerPhase::Up | PointerPhase::Cancel => self.held = None,
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_are_round_and_have_the_digits_they_take() {
        assert_eq!(round(27_000_000.0), (50_000_000, 2));
        assert_eq!(round(100_000_000.0), (100_000_000, 1));
        assert_eq!(round(1.5e9), (2_000_000_000, 0));
        assert_eq!(round(3.0e10), (50_000_000_000, 0));
        assert_eq!(round(0.4), (1, 9), "no time is shorter than a nanosecond");
        assert_eq!(round(f64::MAX).0, u64::MAX, "and none is longer than there are");
    }
}
