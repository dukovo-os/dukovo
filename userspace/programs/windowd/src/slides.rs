// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen's desktops as they slide past when another comes to show (ADR
//! 0726).
//!
//! The windows of the desktop that showed go out to one side, and those of
//! the one that shows come in from the other, [`GAP`] points behind them:
//! from the right for a desktop further to the right in the row. The two lie
//! side by side in a strip that the screen moves along ([`Slide`]), however
//! many desktops of the row lie between them. A window that shows on both,
//! and the picture behind the windows, stay where they are.
//!
//! A change in the middle of another goes on from where the strip is: back
//! along it, or on to a desktop that is put at its end. Three or four fingers
//! may have hold of the strip too, and then the desktop beside the one that
//! shows comes in as far as they are. Fingers that catch it on its way have
//! it go on from there.
//!
//! The desktops are told apart by their lasting numbers
//! ([`crate::windows::desks::Row::numbers`]), since their places in the row
//! may change meanwhile.

use std::collections::BTreeMap;

use crate::motion::{Way, between};

/// How long a desktop takes to come in, in nanoseconds: long enough to see
/// which way it went, and over before the hand is on the mouse again.
const SLIDE_NS: u64 = 200_000_000;

/// How far the desktops give at the most where the row ends, of the screen's
/// width: enough to see that there is none beside, and that it was the
/// fingers' doing.
const GIVES: f64 = 0.06;

/// The room between the windows of two desktops that slide, in points: the
/// edge of one screenful is seen to end before the next begins.
pub const GAP: i32 = 48;

/// Which desktops a screen shows of the pictures behind the windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Papers {
    /// The one whose picture shows whole.
    pub under: u32,
    /// The one whose picture lies over that, and how much of it shows, of 1.
    pub over: Option<(u32, f64)>,
}

/// The desktops of a screen on their way past it.
#[derive(Debug)]
struct Slide<W> {
    /// The desktops that can be seen, each by its number with its place in
    /// the strip: at most the two at the screen, and the one that is to come.
    strip: Vec<(u32, i32)>,
    /// The place in the strip that the screen goes from, and to.
    from: f64,
    to: f64,
    way: Way,
    /// The place of the desktop that shows, which the screen goes back to if
    /// the fingers that have hold of the strip let go of it.
    back: f64,
    /// How far those fingers were on their own way as they caught it.
    caught: f64,
    /// The windows that show on both desktops, and stay where they are.
    stays: Vec<W>,
}

impl<W> Slide<W> {
    /// The desktop `shown` in its place, with none beside it.
    fn resting(shown: u32) -> Slide<W> {
        Slide {
            strip: vec![(shown, 0)],
            from: 0.0,
            to: 0.0,
            way: Way::new(0, false),
            back: 0.0,
            caught: 0.0,
            stays: Vec::new(),
        }
    }

    /// The place in the strip that the screen is at.
    fn at(&self) -> f64 {
        between(self.from, self.to, self.way.share())
    }

    /// The place in the strip of the desktop `desk`, if it is there.
    fn place(&self, desk: u32) -> Option<i32> {
        self.strip.iter().find(|(there, _)| *there == desk).map(|(_, place)| *place)
    }

    /// The same, of one that is put at the strip's end if it is not there:
    /// at the right one if it lies `onward`, and else at the left.
    fn put(&mut self, desk: u32, onward: bool) -> i32 {
        if let Some(place) = self.place(desk) {
            return place;
        }
        let places = self.strip.iter().map(|(_, place)| *place);
        let end = if onward {
            places.max().map(|last| last + 1)
        } else {
            places.min().map(|first| first - 1)
        };
        let place = end.unwrap_or_default();
        self.strip.push((desk, place));
        place
    }

    /// How far the desktop `desk` is from the screen, in places of the strip.
    fn offset(&self, desk: u32) -> Option<f64> {
        let offset = f64::from(self.place(desk)?) - self.at();
        (offset.abs() < 1.0).then_some(offset)
    }

    /// Has the screen go on from where it is to the desktop `to`, which lies
    /// `onward`, to the right, or not.
    fn turn(&mut self, to: u32, onward: bool, still: bool) {
        let at = self.at();
        self.strip.retain(|(_, place)| (f64::from(*place) - at).abs() < 1.0);
        (self.from, self.to) = (at, f64::from(self.put(to, onward)));
        let far = (self.to - at).abs().min(1.0);
        self.way = Way::new((SLIDE_NS as f64 * far) as u64, still);
    }

    /// Fingers have hold of the strip, and `share` of the screen's width, from
    /// -1 to 1, behind them: from where it was as they caught it to the
    /// desktop `beside` the one that shows, `shown`, or if there is none, a
    /// little past that one.
    fn follow(&mut self, share: f64, (shown, beside): (u32, Option<u32>), still: bool) {
        if self.way.runs() {
            (self.from, self.caught) = (self.at(), share.abs());
        }
        self.back = f64::from(self.place(shown).unwrap_or_default());
        if still {
            self.from = self.back;
        }
        let (from, onward) = (self.from, share >= 0.0);
        // What was beside it on the other side cannot be seen from here.
        self.strip.retain(|(desk, place)| *desk == shown || (f64::from(*place) - from).abs() < 1.0);
        self.to = match beside {
            Some(beside) => f64::from(self.put(beside, onward)),
            None => self.back + if onward { GIVES } else { -GIVES },
        };
        self.way = Way::new(SLIDE_NS, still);
        // Fingers that catch it at the end of their own way have none left,
        // and what is no number moves nothing.
        self.way.follow((share.abs() - self.caught) / (1.0 - self.caught));
    }

    /// The fingers let go of it, and the screen goes back to the desktop that
    /// shows, in as much of the time as it is on its way to the one beside.
    fn go_back(&mut self) {
        let (at, still) = (self.at(), !self.way.moves());
        let far = ((at - self.back) / (self.to - self.back)).abs().min(1.0);
        (self.from, self.to) = (at, self.back);
        self.way = Way::new((SLIDE_NS as f64 * far) as u64, still);
    }
}

/// The slides of the screens, each by its screen's name.
#[derive(Debug)]
pub struct Slides<W> {
    screens: BTreeMap<String, Slide<W>>,
}

impl<W> Default for Slides<W> {
    fn default() -> Slides<W> {
        Slides { screens: BTreeMap::new() }
    }
}

impl<W: PartialEq> Slides<W> {
    /// The screen named `screen` shows the desktop `to` in place of `from`,
    /// which lies `onward`, further to the right in the row, or not. The
    /// windows `stays` show on both. Where the desktop is `still`, one fades
    /// into the other.
    pub fn turned(
        &mut self,
        screen: &str,
        (from, to): (u32, u32),
        onward: bool,
        stays: Vec<W>,
        still: bool,
    ) {
        let slide = self.screens.entry(screen.to_owned()).or_insert_with(|| Slide::resting(from));
        slide.stays = stays;
        slide.turn(to, onward, still);
    }

    /// Fingers have the desktop that shows, `shown`, off its place by `share`
    /// of the screen, from -1 to 1: over 0 the one after it, `beside`, comes
    /// in from the right, and under 0 the one before it from the left. At an
    /// end of the row there is none, and the one that shows gives a little.
    /// Nothing moves where the desktop is `still`, until they let go. Desktops
    /// that slide by themselves go on from where they are, as far as the
    /// fingers move from there.
    pub fn follow(
        &mut self,
        screen: &str,
        (share, still): (f64, bool),
        (shown, beside): (u32, Option<u32>),
        stays: Vec<W>,
    ) {
        let slides = self.screens.remove(screen).filter(|slide| slide.place(shown).is_some());
        let mut slide = slides.unwrap_or_else(|| {
            let mut slide = Slide::resting(shown);
            // Fingers have had hold of it from the start of their way.
            slide.way.follow(0.0);
            slide
        });
        slide.follow(share, (shown, beside), still);
        slide.stays = stays;
        self.screens.insert(screen.to_owned(), slide);
    }

    /// The fingers let go, and the desktop that shows goes back to its place.
    pub fn go_back(&mut self, screen: &str) {
        if let Some(slide) = self.screens.get_mut(screen).filter(|slide| !slide.way.runs()) {
            slide.go_back();
        }
    }

    /// The desktop that comes in on `screen`, if any slides there.
    pub fn coming(&self, screen: &str) -> Option<u32> {
        let slide = self.screens.get(screen)?;
        let comes = |(_, place): &&(u32, i32)| f64::from(*place) == slide.to;
        slide.strip.iter().find(comes).map(|(desk, _)| *desk)
    }

    /// The desktops of `screen` are in their places at once.
    pub fn end(&mut self, screen: &str) {
        self.screens.remove(screen);
    }

    /// The screens whose desktops slide, by their names.
    pub fn screens(&self) -> impl Iterator<Item = &String> {
        self.screens.keys()
    }

    /// Whether the desktops of any screen slide.
    pub fn any(&self) -> bool {
        !self.screens.is_empty()
    }

    /// It is `now_ns`. Returns whether any slides on by itself, and is due
    /// another frame.
    pub fn step(&mut self, now_ns: u64) -> bool {
        self.screens.retain(|_, slide| !slide.way.step(now_ns));
        self.screens.values().any(|slide| slide.way.runs())
    }

    /// Whether the desktops of `screen` slide.
    pub fn lives(&self, screen: &str) -> bool {
        self.screens.contains_key(screen)
    }

    /// How far from its place the desktop `desk` of `screen` is, in screens
    /// to the right, if it can be seen at all.
    pub fn offset(&self, screen: &str, desk: u32) -> Option<f64> {
        self.screens.get(screen)?.offset(desk)
    }

    /// Whether `window` stays where it is as those of `screen` slide.
    pub fn stays(&self, screen: &str, window: &W) -> bool {
        self.screens.get(screen).is_some_and(|slide| slide.stays.contains(window))
    }

    /// The desktops whose pictures show behind the windows of `screen` while
    /// its desktops slide: one fades into the next.
    pub fn papers(&self, screen: &str) -> Option<Papers> {
        let slide = self.screens.get(screen)?;
        let mut near =
            slide.strip.iter().filter_map(|(desk, _)| Some((*desk, slide.offset(*desk)?)));
        let (first, off) = near.next()?;
        // Of two, how much shows of the second is how near it is.
        let over = near.next().map(|(second, _)| (second, off.abs()));
        Some(Papers { under: first, over })
    }

    /// The way of `screen`'s desktops, while they slide.
    pub fn way(&self, screen: &str) -> Option<&Way> {
        self.screens.get(screen).map(|slide| &slide.way)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const START: u64 = 1_000 * MS;

    /// A frame `ms` milliseconds into a slide whose first was at [`START`].
    const fn into(ms: u64) -> u64 {
        START + (ms - 8) * MS
    }

    /// Slides of the screen `s` from the desktop 1 to `to`, half of the time
    /// in, which is seven eighths of the way.
    fn half(to: u32, onward: bool) -> Slides<char> {
        let mut slides = Slides::default();
        slides.turned("s", (1, to), onward, vec!['e'], false);
        assert!(slides.step(START) && slides.step(into(100)));
        slides
    }

    fn near(offset: Option<f64>, expected: f64) {
        assert!(offset.is_some_and(|at| (at - expected).abs() < 1e-6), "{offset:?} {expected}");
    }

    #[test]
    fn a_desktop_to_the_right_comes_in_from_there_and_the_one_before_goes_left() {
        let slides = half(2, true);
        near(slides.offset("s", 1), -0.875);
        near(slides.offset("s", 2), 0.125);
        let slides = half(2, false);
        near(slides.offset("s", 1), 0.875);
        near(slides.offset("s", 2), -0.125);
        assert!(slides.stays("s", &'e') && !slides.stays("s", &'a'));
        assert_eq!((slides.offset("s", 3), slides.offset("other", 1)), (None, None));
    }

    #[test]
    fn a_slide_takes_200_ms_and_then_nothing_is_left_of_it() {
        let mut slides = half(2, true);
        assert!(slides.step(into(199)));
        assert!(!slides.step(into(200)));
        assert!(!slides.lives("s"));
        assert_eq!((slides.offset("s", 2), slides.papers("s")), (None, None));
    }

    #[test]
    fn going_back_in_the_middle_starts_from_there() {
        let mut slides = half(2, true);
        slides.turned("s", (2, 1), false, Vec::new(), false);
        near(slides.offset("s", 2), 0.125);
        slides.step(into(100));
        // Seven eighths of the way are left of the whole time.
        assert!(slides.step(into(100) + 166 * MS));
        near(slides.offset("s", 1), 0.0);
        assert!(!slides.step(into(100) + 167 * MS));
    }

    #[test]
    fn a_third_desktop_comes_behind_the_two_that_show() {
        let mut slides = half(2, true);
        slides.turned("s", (2, 3), true, Vec::new(), false);
        near(slides.offset("s", 1), -0.875);
        near(slides.offset("s", 2), 0.125);
        assert_eq!(slides.offset("s", 3), None);
        slides.step(into(100));
        slides.step(into(150));
        let (second, third) = (slides.offset("s", 2).unwrap(), slides.offset("s", 3).unwrap());
        assert!((third - second - 1.0).abs() < 1e-6, "{second} {third}");
        assert_eq!(slides.offset("s", 1), None);
    }

    #[test]
    fn the_pictures_of_the_two_desktops_fade_into_one_another() {
        let slides = half(2, true);
        let papers = slides.papers("s").unwrap();
        assert_eq!(papers.under, 1);
        let (over, share) = papers.over.unwrap();
        assert!(over == 2 && (share - 0.875).abs() < 1e-6, "{papers:?}");
        assert_eq!(slides.papers("other"), None);
    }

    #[test]
    fn where_nothing_moves_the_other_desktop_is_there_with_the_first_frame() {
        let mut slides: Slides<char> = Slides::default();
        slides.turned("s", (1, 2), true, Vec::new(), true);
        near(slides.offset("s", 1), 0.0);
        assert!(slides.way("s").is_some_and(Way::waits_for_picture));
        assert!(slides.step(START));
        near(slides.offset("s", 2), 0.0);
        assert_eq!(slides.offset("s", 1), None);
        assert!(!slides.step(into(100)));
    }

    #[test]
    fn fingers_bring_in_the_desktop_beside_and_it_goes_back_when_they_do() {
        let mut slides: Slides<char> = Slides::default();
        slides.follow("s", (-0.5, false), (2, Some(1)), Vec::new());
        assert_eq!(slides.coming("s"), Some(1));
        near(slides.offset("s", 2), 0.5);
        near(slides.offset("s", 1), -0.5);
        assert!(!slides.step(START) && !slides.step(START + 9000 * MS));
        near(slides.offset("s", 2), 0.5);
        slides.follow("s", (0.25, false), (2, Some(3)), Vec::new());
        near(slides.offset("s", 3), 0.75);
        assert_eq!(slides.offset("s", 1), None);
        slides.go_back("s");
        near(slides.offset("s", 2), -0.25);
        assert!(slides.step(START));
        assert!(!slides.step(into(50)));
        assert!(!slides.lives("s"));
    }

    #[test]
    fn fingers_that_catch_the_desktops_on_their_way_have_them_go_on_from_there() {
        // On to the third, and back to the first, which is seen still.
        for (beside, side, to) in [(3, 1.0, 2.0), (1, -1.0, 0.0)] {
            let mut slides = half(2, true);
            slides.follow("s", (0.0 * side, false), (2, Some(beside)), Vec::new());
            near(slides.offset("s", 1), -0.875);
            near(slides.offset("s", 2), 0.125);
            // No clock moves what fingers hold.
            assert!(!slides.step(into(150)));
            near(slides.offset("s", 2), 0.125);
            slides.follow("s", (0.5 * side, false), (2, Some(beside)), Vec::new());
            let at = f64::midpoint(0.875, to);
            near(slides.offset("s", 2), 1.0 - at);
            near(slides.offset("s", beside), to - at);
            assert_eq!(slides.coming("s"), Some(beside));
            // Let go of, the second goes to its place in as much of the time
            // as it is away from there.
            slides.go_back("s");
            near(slides.offset("s", 2), 1.0 - at);
            let takes = (200.0 * (1.0 - at).abs()) as u64;
            assert!(slides.step(START) && slides.step(into(takes - 1)));
            assert!(!slides.step(into(takes + 1)) && !slides.lives("s"), "{beside}");
        }
    }

    #[test]
    fn fingers_that_catch_the_desktops_late_on_their_own_way_move_them_from_there() {
        let mut slides: Slides<char> = Slides::default();
        slides.follow("s", (0.5, false), (1, Some(2)), Vec::new());
        // A key has the second show meanwhile.
        slides.turned("s", (1, 2), true, Vec::new(), false);
        slides.follow("s", (0.6, false), (2, Some(3)), Vec::new());
        near(slides.offset("s", 2), 0.5);
        slides.follow("s", (0.8, false), (2, Some(3)), Vec::new());
        near(slides.offset("s", 2), -0.25);
        for (share, off) in [(1.0, 0.0), (0.2, 1.5), (f64::NAN, 1.5)] {
            slides.follow("s", (share, false), (2, Some(3)), Vec::new());
            near(slides.offset("s", 3).or(Some(1.5)), off);
        }
    }

    #[test]
    fn a_slide_caught_at_an_end_of_the_row_goes_a_little_past_the_last_desktop() {
        let mut slides = half(2, true);
        slides.follow("s", (0.0, false), (2, None), Vec::new());
        near(slides.offset("s", 2), 0.125);
        slides.follow("s", (1.0, false), (2, None), Vec::new());
        near(slides.offset("s", 2), -0.06);
        slides.go_back("s");
        assert!(slides.step(START) && !slides.step(into(200)));
    }

    #[test]
    fn a_desktop_the_fingers_let_go_of_comes_in_from_where_they_had_it() {
        let mut slides: Slides<char> = Slides::default();
        slides.follow("s", (0.75, false), (2, Some(3)), Vec::new());
        slides.turned("s", (2, 3), true, Vec::new(), false);
        near(slides.offset("s", 3), 0.25);
        slides.step(START);
        assert!(slides.step(into(49)) && !slides.step(into(50)));
    }

    #[test]
    fn at_an_end_of_the_row_the_desktop_gives_a_little_and_comes_back() {
        let mut slides: Slides<char> = Slides::default();
        slides.follow("s", (0.5, false), (2, None), Vec::new());
        near(slides.offset("s", 2), -0.03);
        slides.follow("s", (-1.0, false), (2, None), Vec::new());
        near(slides.offset("s", 2), 0.06);
        assert_eq!(slides.coming("s"), None, "there is none to come");
        assert_eq!(slides.papers("s"), Some(Papers { under: 2, over: None }));
        slides.go_back("s");
        near(slides.offset("s", 2), 0.06);
        assert!(slides.step(START));
        near(slides.offset("s", 2), 0.06 * (24.0_f64 / 25.0).powi(3));
        assert!(!slides.step(into(200)));
        assert!(!slides.lives("s"));
    }
}
