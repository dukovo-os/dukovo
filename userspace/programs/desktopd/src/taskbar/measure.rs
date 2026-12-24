// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How large everything on the taskbar is, and how much of the screen it
//! takes, at each edge, size and text size.
//!
//! All lengths are points of the screen: the person's text size makes the
//! words larger and nothing else, but where they need more room than the
//! bar has.

use settings_file::desktop::{DATE_LEAST, Edge, Labels, SIZE_STEP, SIZES, Taskbar};

/// How much of the bar's size the Super button's ball takes, an app's
/// button, and the icon on it, of a hundred.
const ORB: u32 = 85;
const BUTTON: u32 = 90;
const ICON: u32 = 65;

/// How much of a button's size is left when there is little room, of 36.
const SMALL: u32 = 28;

/// How much wider a bar at a side is than its size, and how wide it is with
/// titles.
const BESIDE: u32 = 22;
const TITLED: u32 = 240;

/// How high a line of the bar's words is, and the least room over and
/// under them together, which the edge line is in.
const LINE: f64 = 16.0;
const AROUND: f64 = 4.0;

/// How wide the clock's longest short line is, with the seconds and
/// without: what digits, colons and a short date take in the system's
/// letters. And the room beside it.
const CLOCK: f64 = 44.0;
const CLOCK_SECONDS: f64 = 48.0;
const CLOCK_BESIDE: f64 = 8.0;

/// How much longer a button is with a title, and the least it is.
const LABEL: f64 = 114.0;
const LABEL_LEAST: f64 = 44.0;

/// How the clock's words lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// The time over the date.
    Lines,
    /// The time, and the date beside it.
    Row,
    /// The time alone.
    Time,
    /// Short lines, one under the other, on a narrow column.
    Short,
}

/// The taskbar's measures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    /// The edge of the screen it lies at.
    pub edge: Edge,
    size: u32,
    text: f64,
    titled: bool,
    seconds: bool,
}

/// `share` hundredths of `size`, to the nearest even number, so that what
/// is that large has a middle on the bar's.
fn even(size: u32, share: u32) -> u32 {
    (size * share + 100) / 200 * 2
}

/// `length` rounded up to a whole even number.
fn even_up(length: f64) -> u32 {
    (length / 2.0).ceil() as u32 * 2
}

/// Those of the taskbar as it is built, in the usual text size.
impl Default for Measures {
    fn default() -> Measures {
        Measures::of(&Taskbar::default(), 1.0)
    }
}

impl Measures {
    /// Those of the taskbar `bar` in the text size `text`, of which 1 is the
    /// usual one.
    #[must_use]
    pub fn of(bar: &Taskbar, text: f64) -> Measures {
        let titled = bar.edge.is_side() && bar.labels != Labels::Never;
        Measures { edge: bar.edge, size: bar.size, text, titled, seconds: bar.seconds }
    }

    /// Whether the bar is a column.
    #[must_use]
    pub fn is_side(&self) -> bool {
        self.edge.is_side()
    }

    /// Whether it is a column wide enough for titles.
    #[must_use]
    pub fn is_wide(&self) -> bool {
        self.titled
    }

    /// The Super button's ball, across.
    #[must_use]
    pub fn orb(&self) -> u32 {
        even(self.size, ORB)
    }

    /// How long the Super button's place is along the bar.
    #[must_use]
    pub fn orb_place(&self) -> u32 {
        self.orb() + if self.is_side() { 12 } else { 20 }
    }

    /// The side of an app's button, and the smaller one when there is
    /// little room.
    #[must_use]
    pub fn buttons(&self) -> [u32; 2] {
        let whole = even(self.size, BUTTON);
        [whole, whole * SMALL / 36 / 2 * 2]
    }

    /// The icon on a button of the side `button`, across.
    #[must_use]
    pub fn icon(&self, button: u32) -> u32 {
        let [whole, _] = self.buttons();
        if button == whole { even(self.size, ICON) } else { even(button, 72) }
    }

    /// How much longer than an icon's button one with a title is, and the
    /// least it can be.
    #[must_use]
    pub fn labels(&self) -> [u32; 2] {
        [LABEL, LABEL_LEAST].map(|label| (label * self.text).round() as u32)
    }

    /// Whether the clock can show the date: a bar too low for two lines of
    /// the usual words has the time alone. One that only the person's text
    /// size leaves without the room has the date beside it.
    #[must_use]
    pub fn has_date(&self) -> bool {
        self.is_side() || self.size >= DATE_LEAST
    }

    /// How the clock lies, which shows a `date` or none.
    #[must_use]
    pub fn clock(&self, date: bool) -> Clock {
        let two = 2.0 * LINE * self.text + AROUND <= f64::from(self.size);
        match self.is_side() {
            true if self.titled => Clock::Lines,
            true => Clock::Short,
            false if !date || !self.has_date() => Clock::Time,
            false if two => Clock::Lines,
            false => Clock::Row,
        }
    }

    /// How much of the screen the bar takes from its edge. It is as high as
    /// a line of words needs, and as wide as the clock.
    #[must_use]
    pub fn thick(&self) -> u32 {
        if !self.is_side() {
            return self.size.max(even_up(LINE * self.text + AROUND));
        }
        let clock = if self.seconds { CLOCK_SECONDS } else { CLOCK };
        let least = if self.titled { TITLED } else { self.size + BESIDE };
        least.max(even_up(clock * self.text + CLOCK_BESIDE))
    }
}

/// What the taskbar leaves of a screen, in the points of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Free {
    /// Its left side.
    pub left: i32,
    /// Its top.
    pub top: i32,
    /// Its right side.
    pub right: i32,
    /// Its bottom.
    pub bottom: i32,
}

impl Free {
    /// What a taskbar at `at`, `thick` deep, leaves of a screen of `size`.
    #[must_use]
    pub fn of(size: (u32, u32), at: Edge, thick: u32) -> Free {
        let length = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
        let (thick, right, bottom) = (length(thick), length(size.0), length(size.1));
        let whole = Free { left: 0, top: 0, right, bottom };
        match at {
            Edge::Left => Free { left: thick, ..whole },
            Edge::Top => Free { top: thick, ..whole },
            Edge::Right => Free { right: right - thick, ..whole },
            Edge::Bottom => Free { bottom: bottom - thick, ..whole },
        }
    }

    /// How wide and how high it is.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        let length = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(0);
        (length(self.left, self.right), length(self.top, self.bottom))
    }
}

/// The size that a bar of the size `size` has once its inner edge is dragged
/// `by` points away from the screen's edge.
#[must_use]
pub fn resized(size: u32, by: f64) -> u32 {
    let step = f64::from(SIZE_STEP);
    let whole = ((f64::from(size) + by) / step).round().max(0.0) as u32 * SIZE_STEP;
    whole.clamp(*SIZES.start(), *SIZES.end())
}

/// The edge of a screen of `width` by `height` that `at` is nearest to.
#[must_use]
pub fn nearest((width, height): (f64, f64), at: (f64, f64)) -> Edge {
    let from = [
        (Edge::Bottom, height - at.1),
        (Edge::Top, at.1),
        (Edge::Left, at.0),
        (Edge::Right, width - at.0),
    ];
    from.into_iter()
        .min_by(|one, two| one.1.total_cmp(&two.1))
        .map_or(Edge::Bottom, |(edge, _)| edge)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(edge: Edge, size: u32) -> Taskbar {
        Taskbar { edge, size, ..Taskbar::default() }
    }

    /// Every size there is, at every edge.
    fn every() -> impl Iterator<Item = Taskbar> {
        let edges = Edge::WORDS.map(|(_, edge)| edge);
        edges.into_iter().flat_map(|edge| SIZES.map(move |size| bar(edge, size)))
    }

    #[test]
    fn the_usual_bar_is_as_it_was_built() {
        let measures = Measures::of(&Taskbar::default(), 1.0);
        assert_eq!((measures.orb(), measures.orb_place()), (34, 54));
        assert_eq!(measures.buttons(), [36, 28]);
        assert_eq!([36, 28].map(|side| measures.icon(side)), [26, 20]);
        assert_eq!((measures.thick(), measures.clock(true)), (40, Clock::Lines));
        let side = Measures::of(&bar(Edge::Left, 40), 1.0);
        assert_eq!((side.thick(), side.orb_place(), side.clock(true)), (62, 46, Clock::Short));
        let titled = Taskbar { labels: Labels::WhenRoom, ..bar(Edge::Left, 40) };
        assert_eq!(Measures::of(&titled, 1.0).thick(), 240);
    }

    #[test]
    fn what_is_on_the_bar_grows_with_it_is_even_and_fits() {
        for text in [1.0, 1.5] {
            for bar in every() {
                let measures = Measures::of(&bar, text);
                let ([whole, small], orb) = (measures.buttons(), measures.orb());
                for length in [whole, small, orb, measures.icon(whole), measures.icon(small)] {
                    assert_eq!(length % 2, 0, "{bar:?}");
                }
                assert!(small < whole && whole <= bar.size && orb < bar.size, "{bar:?}");
                assert!(measures.icon(whole) < whole && measures.icon(small) < small, "{bar:?}");
                assert!(bar.size <= measures.thick(), "{bar:?}");
            }
        }
        let largest = Measures::of(&bar(Edge::Bottom, 72), 1.0);
        assert_eq!((largest.orb(), largest.buttons(), largest.icon(64)), (62, [64, 48], 46));
    }

    #[test]
    fn the_clock_goes_on_one_line_where_two_do_not_fit() {
        let clock = |size, text| Measures::of(&bar(Edge::Bottom, size), text).clock(true);
        assert_eq!([28, 34, 36, 72].map(|size| clock(size, 1.0)), {
            [Clock::Time, Clock::Time, Clock::Lines, Clock::Lines]
        });
        assert_eq!([40, 50, 52].map(|size| clock(size, 1.5)), {
            [Clock::Row, Clock::Row, Clock::Lines]
        });
    }

    #[test]
    fn a_bar_is_never_lower_than_a_line_nor_narrower_than_the_clock() {
        let thick = |edge, size, text, seconds| {
            Measures::of(&Taskbar { seconds, ..bar(edge, size) }, text).thick()
        };
        assert_eq!(thick(Edge::Bottom, 28, 1.0, false), 28);
        assert_eq!(thick(Edge::Top, 28, 1.5, false), 28);
        assert_eq!(thick(Edge::Top, 28, 2.0, false), 36);
        assert_eq!(thick(Edge::Right, 28, 1.0, true), 56);
        assert_eq!(thick(Edge::Right, 40, 1.5, true), 80);
    }

    #[test]
    fn what_is_free_of_a_screen_is_what_the_bar_does_not_take() {
        let size = |size, at| Free::of(size, at, 40).size();
        assert_eq!(size((1280, 800), Edge::Left), (1240, 800));
        assert_eq!(size((1280, 800), Edge::Top), (1280, 760));
        assert_eq!(size((0, 0), Edge::Bottom), (0, 0));
        let right = Free { left: 0, top: 0, right: 1240, bottom: 800 };
        assert_eq!(Free::of((1280, 800), Edge::Right, 40), right);
    }

    #[test]
    fn a_dragged_edge_sets_the_size_in_steps_within_what_there_is() {
        assert_eq!([-40.0, -11.1, 0.0, 7.2, 8.9, 360.0].map(|by| resized(40, by)), {
            [28, 28, 40, 48, 48, 72]
        });
    }

    #[test]
    fn a_bar_goes_to_the_edge_that_is_nearest() {
        let at = |x, y| nearest((1280.0, 800.0), (x, y));
        assert_eq!(at(640.0, 700.0), Edge::Bottom);
        assert_eq!(at(640.0, 90.0), Edge::Top);
        assert_eq!(at(60.0, 400.0), Edge::Left);
        assert_eq!(at(1200.0, 400.0), Edge::Right);
    }
}
