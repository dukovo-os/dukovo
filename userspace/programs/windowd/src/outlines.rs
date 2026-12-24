// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows as outlines: while the person peeks at one of them, or looks
//! through all of them at the desktop (`dukovo_shell_v1`, ADR 1202).
//!
//! A window that is peeked at shows in its place in front of the others,
//! whether it was minimized or not, and each other window of its screen is
//! the rounded rectangle of its frame: a light line over a touch of white.
//! Looking through, all of them are. Nothing else changes: no window has the
//! keyboard for it, and none counts as used.
//!
//! One look fades into the next. All outlines of a screen are one picture
//! ([`Outlines::draw`]), which is drawn when the windows' frames change and
//! costs the same however many windows there are.

use std::collections::BTreeMap;

use smithay::utils::{Logical, Rectangle};
use window_frame::canvas::all_round;
use window_frame::{Canvas, Colour, Rect, Theme, Zoom};

use crate::motion::{Way, between};
use crate::picture::Picture;

/// How long the windows take to become outlines and back, in nanoseconds.
const FADE_NS: u64 = 120_000_000;

/// How wide an outline's line is, in points, and how much of what lies
/// under it the line covers, of 255: 60%.
const LINE: i32 = 1;
const LINE_COVER: u8 = 153;

/// How much white lies over what is within an outline, of 255: 10%.
const FILL_COVER: u8 = 26;

/// What of a screen's windows shows as itself.
#[derive(Clone, Debug, PartialEq)]
enum Look<W> {
    /// Every window that is to.
    All,
    /// None: the person looks through them.
    None,
    /// Only these: the window that is peeked at, and its dialogs.
    Only(Vec<W>),
}

impl<W: PartialEq> Look<W> {
    /// How much of `window` shows, of 1, which `shows` without any look.
    fn strength(&self, window: &W, shows: bool) -> f64 {
        let whole = match self {
            Look::All => shows,
            Look::None => false,
            Look::Only(peeked) => peeked.contains(window),
        };
        if whole { 1.0 } else { 0.0 }
    }

    /// How much of the outlines shows, of 1.
    fn outlined(&self) -> f64 {
        if matches!(self, Look::All) { 0.0 } else { 1.0 }
    }
}

/// The outlines as they were last drawn.
#[derive(Debug)]
struct Drawn {
    /// The frames that they are of, in the screen's pixels, from the back to
    /// the front.
    frames: Vec<Rect>,
    theme: Theme,
    picture: Picture,
}

/// How a screen's windows look, and looked.
#[derive(Debug)]
struct Fade<W> {
    look: Look<W>,
    /// How much of each window showed as this look came, and of the
    /// outlines.
    from: Vec<(W, f64)>,
    outlined_from: f64,
    way: Way,
    drawn: Option<Drawn>,
}

impl<W: PartialEq> Fade<W> {
    fn strength(&self, window: &W, shows: bool) -> f64 {
        let to = self.look.strength(window, shows);
        let from = self.from.iter().find(|(had, _)| had == window).map_or(to, |(_, from)| *from);
        between(from, to, self.way.share())
    }

    fn outlined(&self) -> f64 {
        between(self.outlined_from, self.look.outlined(), self.way.share())
    }
}

/// A window of a screen, and whether it shows there without any look.
pub type There<W> = (W, bool);

/// The looks of the screens, each by its screen's name.
#[derive(Debug)]
pub struct Outlines<W> {
    screens: BTreeMap<String, Fade<W>>,
}

impl<W> Default for Outlines<W> {
    fn default() -> Outlines<W> {
        Outlines { screens: BTreeMap::new() }
    }
}

impl<W: Clone + PartialEq> Outlines<W> {
    /// Has the windows of `screen`, which are `windows`, look so.
    fn look(&mut self, screen: &str, look: Look<W>, windows: &[There<W>]) {
        let had = self.screens.remove(screen);
        if had.as_ref().map_or(Look::All, |had| had.look.clone()) == look {
            self.screens.extend(had.map(|had| (screen.to_owned(), had)));
            return;
        }
        let strength = |(window, shows): &There<W>| {
            had.as_ref()
                .map_or(Look::All.strength(window, *shows), |had| had.strength(window, *shows))
        };
        let from = windows.iter().map(|there| (there.0.clone(), strength(there))).collect();
        let outlined_from = had.as_ref().map_or(0.0, Fade::outlined);
        let drawn = had.and_then(|had| had.drawn);
        let fade = Fade { look, from, outlined_from, way: Way::new(FADE_NS, false), drawn };
        self.screens.insert(screen.to_owned(), fade);
    }

    /// The person peeks at the first of `peeked` on `screen`, whose windows
    /// are `windows`; the others of `peeked` are its dialogs.
    pub fn peek(&mut self, screen: &str, peeked: Vec<W>, windows: &[There<W>]) {
        self.look(screen, Look::Only(peeked), windows);
    }

    /// The person looks through all of `windows`, those of `screen`.
    pub fn look_through(&mut self, screen: &str, windows: &[There<W>]) {
        self.look(screen, Look::None, windows);
    }

    /// The person looks through those of `screen` no more.
    pub fn look_no_more(&mut self, screen: &str, windows: &[There<W>]) {
        if self.screens.get(screen).is_some_and(|fade| fade.look == Look::None) {
            self.look(screen, Look::All, windows);
        }
    }

    /// Every window of `screen` is itself again.
    pub fn back(&mut self, screen: &str, windows: &[There<W>]) {
        self.look(screen, Look::All, windows);
    }

    /// The screen on which the person peeks at `window`, if they do.
    pub fn peeked_at(&self, window: &W) -> Option<&str> {
        let at =
            |fade: &Fade<W>| matches!(&fade.look, Look::Only(all) if all.first() == Some(window));
        self.screens.iter().find(|(_, fade)| at(fade)).map(|(screen, _)| screen.as_str())
    }

    /// The windows that are peeked at on `screen`, each behind its dialogs.
    pub fn peeked(&self, screen: &str) -> &[W] {
        match self.screens.get(screen).map(|fade| &fade.look) {
            Some(Look::Only(peeked)) => peeked,
            _ => &[],
        }
    }

    /// The screens on which the person peeks at a window, by their names.
    pub fn peeking(&self) -> impl Iterator<Item = &String> {
        let peeks = |fade: &Fade<W>| matches!(fade.look, Look::Only(_));
        self.screens.iter().filter(move |(_, fade)| peeks(fade)).map(|(screen, _)| screen)
    }

    /// The screens that have outlines, or where they come or go, by their
    /// names.
    pub fn screens(&self) -> impl Iterator<Item = &String> {
        self.screens.keys()
    }

    /// Whether any screen has outlines, or they come or go there.
    pub fn any(&self) -> bool {
        !self.screens.is_empty()
    }

    /// The windows of `screen` are themselves at once.
    pub fn end(&mut self, screen: &str) {
        self.screens.remove(screen);
    }

    /// It is `now_ns`. Returns whether any look fades on, and is due another
    /// frame.
    pub fn step(&mut self, now_ns: u64) -> bool {
        let mut fades = false;
        self.screens.retain(|_, fade| {
            let over = fade.way.step(now_ns);
            fades |= !over;
            !over || fade.look != Look::All
        });
        fades
    }

    /// Whether outlines show on `screen`, or come or go.
    pub fn lives(&self, screen: &str) -> bool {
        self.screens.contains_key(screen)
    }

    /// How much of `window` shows on `screen`, of 1, which `shows` there
    /// without any look.
    pub fn strength(&self, screen: &str, window: &W, shows: bool) -> f64 {
        self.screens
            .get(screen)
            .map_or_else(|| Look::All.strength(window, shows), |fade| fade.strength(window, shows))
    }

    /// Draws the outlines of `screen` anew, if they are not those of the
    /// frames that `frames` has, in the screen's pixels, from the back to
    /// the front. The screen is `size` pixels large at `zoom`, and `theme` is
    /// the theme for that.
    pub fn draw(
        &mut self,
        screen: &str,
        (size, zoom): ((i32, i32), Zoom),
        theme: &Theme,
        frames: Vec<Rect>,
    ) {
        let Some(fade) = self.screens.get_mut(screen) else { return };
        let all = Rect::new(0, 0, size.0, size.1);
        let same = |drawn: &Drawn| {
            drawn.frames == frames && drawn.theme == *theme && drawn.picture.is_of(zoom, all)
        };
        // As the outlines go, no window is one any more: they fade as they
        // were.
        if fade.drawn.as_ref().is_some_and(same) || fade.look == Look::All {
            return;
        }
        let picture = Picture::of(zoom, all, |canvas| {
            canvas.clear();
            for frame in &frames {
                outline(theme, *frame, zoom, canvas);
            }
        });
        fade.drawn = Some(Drawn { frames, theme: *theme, picture });
    }

    /// The outlines of `screen`, and how much of them shows, of 1.
    pub fn picture(&self, screen: &str) -> Option<(&Picture, f64)> {
        let fade = self.screens.get(screen)?;
        let shows = fade.outlined();
        fade.drawn.as_ref().filter(|_| shows > 0.0).map(|drawn| (&drawn.picture, shows))
    }
}

/// Where on a screen of the area `area` at `zoom` the rectangle `frame` of
/// the desktop is, in its pixels.
pub fn on_screen(
    frame: Rectangle<i32, Logical>,
    area: Rectangle<i32, Logical>,
    zoom: Zoom,
) -> Rect {
    let from = frame.loc - area.loc;
    zoom.rect(Rect::new(from.x, from.y, frame.size.w, frame.size.h))
}

/// Draws the outline of a window whose frame is `frame`.
fn outline(theme: &Theme, frame: Rect, zoom: Zoom, canvas: &mut Canvas<'_>) {
    canvas.round(frame, all_round(theme.radius), |_| Colour::WHITE.covering(FILL_COVER));
    let line = theme.panel.line.covering(LINE_COVER);
    canvas.ring(frame, theme.radius, zoom.pixels(LINE).max(1), line);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// The windows of the screen `s`: `m` is minimized.
    const THERE: [There<char>; 3] = [('a', true), ('b', true), ('m', false)];

    /// How much shows of `a`, `b` and `m`, and of the outlines, once they
    /// were drawn.
    fn shown(outlines: &mut Outlines<char>) -> ([f64; 3], f64) {
        outlines.draw("s", ((100, 80), Zoom::ONE), &Theme::basic(), Vec::new());
        let outlined = outlines.picture("s").map_or(0.0, |(_, shows)| shows);
        (THERE.map(|(window, shows)| outlines.strength("s", &window, shows)), outlined)
    }

    /// The outlines after everything faded, 120 ms from `from`.
    fn faded(outlines: &mut Outlines<char>, from: u64) -> ([f64; 3], f64) {
        assert!(outlines.step(from) && outlines.step(from + 111 * MS));
        assert!(!outlines.step(from + 112 * MS));
        shown(outlines)
    }

    #[test]
    fn the_window_that_is_peeked_at_shows_and_the_others_are_outlines() {
        let mut outlines = Outlines::default();
        assert_eq!(shown(&mut outlines), ([1.0, 1.0, 0.0], 0.0));
        outlines.peek("s", vec!['m'], &THERE);
        assert_eq!(shown(&mut outlines), ([1.0, 1.0, 0.0], 0.0));
        outlines.step(1000 * MS);
        outlines.step(1052 * MS);
        assert_eq!(shown(&mut outlines), ([0.125, 0.125, 0.875], 0.875));
        assert!(!outlines.step(1112 * MS));
        assert_eq!(shown(&mut outlines), ([0.0, 0.0, 1.0], 1.0));
        assert_eq!((outlines.peeked("s"), outlines.peeked_at(&'m')), (&['m'][..], Some("s")));
        // The next one, and then none.
        outlines.peek("s", vec!['a'], &THERE);
        assert_eq!(faded(&mut outlines, 2000 * MS), ([1.0, 0.0, 0.0], 1.0));
        outlines.back("s", &THERE);
        assert_eq!(faded(&mut outlines, 3000 * MS), ([1.0, 1.0, 0.0], 0.0));
        assert!(!outlines.lives("s"));
    }

    #[test]
    fn looking_through_shows_no_window_and_is_ended_by_itself_alone() {
        let mut outlines = Outlines::default();
        outlines.look_through("s", &THERE);
        assert_eq!(faded(&mut outlines, 1000 * MS), ([0.0; 3], 1.0));
        assert_eq!(outlines.peeking().count(), 0);
        outlines.peek("s", vec!['a'], &THERE);
        assert_eq!(outlines.peeking().collect::<Vec<_>>(), ["s"]);
        outlines.look_no_more("s", &THERE);
        assert_eq!(faded(&mut outlines, 2000 * MS), ([1.0, 0.0, 0.0], 1.0));
        outlines.look_through("s", &THERE);
        outlines.look_no_more("s", &THERE);
        assert_eq!(faded(&mut outlines, 3000 * MS), ([1.0, 1.0, 0.0], 0.0));
    }

    #[test]
    fn a_look_that_is_changed_in_the_middle_fades_on_from_there() {
        let mut outlines = Outlines::default();
        outlines.peek("s", vec!['m'], &THERE);
        outlines.step(1000 * MS);
        outlines.step(1052 * MS);
        let half = shown(&mut outlines);
        outlines.back("s", &THERE);
        assert_eq!(shown(&mut outlines), half);
        // The same look asked for again is not a change.
        outlines.step(2000 * MS);
        outlines.back("s", &THERE);
        assert!(!outlines.step(2112 * MS));
    }

    #[test]
    fn an_outline_is_a_light_line_of_60_percent_over_a_tenth_of_white() {
        let theme = Theme::basic();
        let mut outlines: Outlines<char> = Outlines::default();
        outlines.look_through("s", &THERE);
        outlines.draw("s", ((40, 30), Zoom::ONE), &theme, vec![Rect::new(5, 5, 30, 20)]);
        let pixels = outlines.screens["s"].drawn.as_ref().unwrap().picture.pixels();
        let at = |x: usize, y: usize| {
            let at = (y * 40 + x) * 4;
            [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
        };
        assert_eq!(at(20, 15), [26; 4]);
        // The corner is round, and beside the frame is nothing.
        assert_eq!((at(5, 5), at(4, 15), at(35, 15)), ([0; 4], [0; 4], [0; 4]));
        let line = theme.panel.line.covering(LINE_COVER);
        for (x, y) in [(20, 5), (20, 24), (5, 15), (34, 15)] {
            let [blue, _, _, cover] = at(x, y);
            // The line over the white: 60% and a tenth of what is left.
            assert!((162..=164).contains(&cover), "{cover}");
            let expected = i32::from(line.blue) * 153 / 255 + 26 * 102 / 255;
            assert!((i32::from(blue) - expected).abs() <= 1, "{blue} {expected}");
        }
    }

    #[test]
    fn outlines_are_drawn_again_only_when_a_frame_changes() {
        let mut outlines: Outlines<char> = Outlines::default();
        outlines.look_through("s", &THERE);
        let mut picture = |frame: Rect| {
            outlines.draw("s", ((40, 30), Zoom::ONE), &Theme::basic(), vec![frame]);
            outlines.screens["s"].drawn.as_ref().unwrap().picture.pixels()
        };
        let first = picture(Rect::new(5, 5, 30, 20));
        assert_eq!(picture(Rect::new(5, 5, 30, 20)), first);
        assert_ne!(picture(Rect::new(6, 5, 30, 20)), first);
    }
}
