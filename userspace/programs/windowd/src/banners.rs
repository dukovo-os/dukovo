// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The banners over the windows: the notifications that show
//! (ADR 0845), and the notice that a password or an answer is asked
//! for (ADR 0846).
//!
//! Banners stack from the corner of a screen the person set, the newest
//! nearest the corner: on the screen the pointer was on when the first
//! of them came, and there until none is left. At most
//! [`SHOWN_MOST`] notifications show, and fewer on a screen too low
//! for them; the others wait their turn, a critical one first. A
//! notification goes when its time is over or it is pressed on; a
//! critical one stays until it is pressed on.
//!
//! The notice is windowd's own, which no program can send: it is
//! nearest the corner, in colours no notification has, and stays for as
//! long as consoled says something is asked for at its prompt. A press
//! on it does nothing.
//!
//! A banner is no window. It never has the keyboard, and the pointer
//! over it is over nothing: [`Banners::holds`] says where that is. How
//! a banner looks is the frame library's ([`window_frame::banner`]).

use std::collections::VecDeque;
use std::convert::Infallible;

use display::loan::Asked;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use window_frame::banner::{self, Banner, Kind, Run};
use window_frame::{Canvas, Theme};

use crate::look::Dress;
use crate::notices::Notice;
use crate::scene::Over;
use crate::settings::Notifications;

/// How many notifications show at a time.
pub const SHOWN_MOST: usize = 4;

/// How many notifications wait their turn at most. Of more, the one
/// that waited longest and is not critical is dropped.
pub const WAITING_MOST: usize = 64;

/// A banner that shows.
#[derive(Debug)]
struct Shown {
    kind: Kind,
    /// The banner's box on the desktop. Its place is the stack's to
    /// say.
    area: Rectangle<i32, Logical>,
    /// Where the top left corner of the pixels is from the box's: the
    /// line outside the box and its shadow are pixels too.
    around: Point<i32, Logical>,
    pixels: MemoryRenderBuffer,
    /// When it goes, on the monotonic clock, unless it stays until it
    /// is dismissed.
    until: Option<u64>,
    /// The notification it shows, kept to draw it again when the
    /// desktop's look changes. The notice of what is asked for at the
    /// console's prompt has none.
    notice: Option<Notice>,
}

impl Shown {
    /// `banner` drawn, to go at `until`.
    fn new(dress: &Dress, banner: &Banner<'_>, until: Option<u64>) -> Shown {
        let placed = banner::place(&dress.theme, &*dress.letters, banner);
        let bounds = placed.bounds;
        let size = (bounds.w, bounds.h);
        let mut pixels =
            MemoryRenderBuffer::new(Fourcc::Argb8888, (1, 1), 1, Transform::Normal, None);
        let mut context = pixels.render();
        context.resize(size);
        let drawn = context.draw(|pixels| {
            banner::draw(&dress.theme, &*dress.letters, banner, &mut Canvas::over(bounds, pixels));
            Ok::<_, Infallible>(vec![Rectangle::from_size(size.into())])
        });
        let Ok(()) = drawn;
        drop(context);
        Shown {
            kind: banner.kind,
            area: Rectangle::from_size(placed.size.into()),
            around: (bounds.x, bounds.y).into(),
            pixels,
            until,
            notice: None,
        }
    }

    /// The banner of the notification `notice` drawn, to go at `until`.
    fn of(dress: &Dress, notice: &Notice, until: Option<u64>) -> Shown {
        let body = [Run::Words(notice.body.as_str())];
        let shown = Shown::new(dress, &banner_of(notice, &body), until);
        Shown { notice: Some(notice.clone()), ..shown }
    }

    fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.area.to_f64().contains(at)
    }
}

/// The notice of what is asked for at the console's prompt.
fn notice_of(asked: Asked) -> &'static Banner<'static> {
    match asked {
        Asked::Password => &banner::PASSWORD,
        Asked::Question => &banner::QUESTION,
    }
}

/// The banner of the notification `notice`.
fn banner_of<'a>(notice: &'a Notice, body: &'a [Run<'a>; 1]) -> Banner<'a> {
    let kind = if notice.critical { Kind::Critical } else { Kind::Notification };
    Banner { kind, from: &notice.from, title: &notice.title, body }
}

/// The banners.
#[derive(Debug, Default)]
pub struct Banners {
    /// What the person has set of notifications.
    set: Notifications,
    /// The area of the screen the banners stack on.
    screen: Rectangle<i32, Logical>,
    /// What is asked for at the console's prompt, with the notice of
    /// it, while something is.
    ask: Option<(Asked, Shown)>,
    /// The notifications that show, the newest first.
    shown: Vec<Shown>,
    /// Those that wait their turn, the one that came first first.
    waiting: VecDeque<Notice>,
}

impl Banners {
    /// Whether no banner shows.
    pub fn is_empty(&self) -> bool {
        self.ask.is_none() && self.shown.is_empty()
    }

    /// The banners that show, from the corner on.
    fn all(&self) -> impl Iterator<Item = &Shown> {
        self.ask.iter().map(|(_, notice)| notice).chain(&self.shown)
    }

    /// Whether the place `at` of the desktop is in a banner.
    pub fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.all().any(|shown| shown.holds(at))
    }

    /// The banners' pixels, and where they lie on the desktop.
    pub fn overs(&self) -> impl Iterator<Item = Over<'_>> {
        self.all().map(|shown| Over { at: shown.area.loc + shown.around, pixels: &shown.pixels })
    }

    /// When the next notification goes, on the monotonic clock, if any
    /// that shows goes by itself.
    pub fn due(&self) -> Option<u64> {
        self.shown.iter().filter_map(|shown| shown.until).min()
    }

    /// Puts each banner at its place in the stack.
    fn stack(&mut self, theme: &Theme) {
        let sizes = &theme.banner;
        let (corner, screen) = (self.set.position, self.screen);
        let left = if corner.left() {
            screen.loc.x + sizes.margin
        } else {
            screen.loc.x + screen.size.w - sizes.margin - sizes.width
        };
        // The edge the next banner lies against: its top from the top
        // corners, its bottom from the bottom ones.
        let mut edge = if corner.bottom() {
            screen.loc.y + screen.size.h - sizes.margin
        } else {
            screen.loc.y + sizes.margin
        };
        for shown in self.ask.iter_mut().map(|(_, notice)| notice).chain(&mut self.shown) {
            let rows = shown.area.size.h;
            let top = if corner.bottom() { edge - rows } else { edge };
            shown.area.loc = Point::from((left, top));
            edge = if corner.bottom() { top - sizes.gap } else { top + rows + sizes.gap };
        }
    }

    /// Whether one more banner, `rows` high, has room on the screen
    /// with those that show. The first notification always has.
    fn fits(&self, theme: &Theme, rows: i32) -> bool {
        let sizes = &theme.banner;
        let taken: i32 = self.all().map(|shown| shown.area.size.h + sizes.gap).sum();
        self.shown.is_empty() || 2 * sizes.margin + taken + rows <= self.screen.size.h
    }

    /// When a banner of `notice` that shows from `now_ns` goes.
    fn until(&self, notice: &Notice, now_ns: u64) -> Option<u64> {
        let seconds = notice.seconds.unwrap_or(self.set.timeout_seconds);
        (!notice.critical && seconds > 0).then(|| now_ns + u64::from(seconds) * 1_000_000_000)
    }

    /// Shows the notifications that wait and have room now, a critical
    /// one first and then the one that waited longest. Returns whether
    /// any came to show.
    fn fill(&mut self, dress: &Dress, now_ns: u64) -> bool {
        let mut came = false;
        while self.shown.len() < SHOWN_MOST {
            let first = (!self.waiting.is_empty()).then_some(0);
            let next = self.waiting.iter().position(|notice| notice.critical).or(first);
            let Some(notice) = next.map(|next| &self.waiting[next]) else { break };
            let body = [Run::Words(notice.body.as_str())];
            let banner = banner_of(notice, &body);
            if !self
                .fits(&dress.theme, banner::place(&dress.theme, &*dress.letters, &banner).size.1)
            {
                break;
            }
            let shown = Shown::of(dress, notice, self.until(notice, now_ns));
            self.shown.insert(0, shown);
            self.waiting.remove(next.unwrap_or_default());
            came = true;
        }
        if came {
            self.stack(&dress.theme);
        }
        came
    }

    /// The notification `notice` came at `now_ns`, with the pointer on
    /// the screen whose area is `screen`. Returns whether what shows
    /// changed.
    pub fn notified(
        &mut self,
        dress: &Dress,
        notice: Notice,
        now_ns: u64,
        screen: Rectangle<i32, Logical>,
    ) -> bool {
        if self.set.do_not_disturb && !notice.critical {
            return false;
        }
        if self.is_empty() {
            self.screen = screen;
        }
        if self.waiting.len() == WAITING_MOST {
            let plain = self.waiting.iter().position(|waiting| !waiting.critical);
            self.waiting.remove(plain.unwrap_or_default());
        }
        self.waiting.push_back(notice);
        self.fill(dress, now_ns)
    }

    /// `asked` is asked for at the console's prompt, or nothing is any
    /// more, at `now_ns` and with the pointer on the screen whose area
    /// is `screen`. Returns whether what shows changed.
    pub fn asks(
        &mut self,
        dress: &Dress,
        asked: Option<Asked>,
        now_ns: u64,
        screen: Rectangle<i32, Logical>,
    ) -> bool {
        if asked == self.ask.as_ref().map(|&(asked, _)| asked) {
            return false;
        }
        if self.is_empty() {
            self.screen = screen;
        }
        self.ask = asked.map(|asked| (asked, Shown::new(dress, notice_of(asked), None)));
        self.stack(&dress.theme);
        self.fill(dress, now_ns);
        true
    }

    /// The desktop's look is `dress` from now on: the banners that
    /// show are drawn again in it, each to go when it was to, and
    /// stacked by its sizes.
    pub fn dress_in(&mut self, dress: &Dress) {
        if let Some((asked, shown)) = &mut self.ask {
            *shown = Shown::new(dress, notice_of(*asked), None);
        }
        for shown in &mut self.shown {
            if let Some(notice) = shown.notice.take() {
                *shown = Shown::of(dress, &notice, shown.until);
            }
        }
        self.stack(&dress.theme);
    }

    /// Takes away the notifications whose time is over at `now_ns`,
    /// and shows those that waited for their room. Returns whether what
    /// shows changed.
    pub fn passed(&mut self, dress: &Dress, now_ns: u64) -> bool {
        let before = self.shown.len();
        self.shown.retain(|shown| shown.until.is_none_or(|until| until > now_ns));
        let went = self.shown.len() != before;
        if went {
            self.stack(&dress.theme);
        }
        self.fill(dress, now_ns) || went
    }

    /// A button was pressed at the place `at` of the desktop, at
    /// `now_ns`. Returns whether the press was on a banner, which is
    /// then nothing else's: a notification is dismissed by it.
    pub fn pressed(&mut self, dress: &Dress, at: Point<f64, Logical>, now_ns: u64) -> bool {
        if self.ask.as_ref().is_some_and(|(_, notice)| notice.holds(at)) {
            return true;
        }
        let Some(on) = self.shown.iter().position(|shown| shown.holds(at)) else { return false };
        self.shown.remove(on);
        self.stack(&dress.theme);
        self.fill(dress, now_ns);
        true
    }

    /// Has the banners be as `set`, the person's settings, say, from
    /// `now_ns` on. Returns whether what shows changed.
    pub fn set(&mut self, dress: &Dress, set: Notifications, now_ns: u64) -> bool {
        if set == self.set {
            return false;
        }
        self.set = set;
        if set.do_not_disturb {
            self.shown.retain(|shown| shown.kind == Kind::Critical);
            self.waiting.retain(|notice| notice.critical);
        }
        self.stack(&dress.theme);
        self.fill(dress, now_ns);
        true
    }

    /// The screens changed: the banners stack on the one whose area is
    /// `screen` now.
    pub fn on(&mut self, theme: &Theme, screen: Rectangle<i32, Logical>) {
        self.screen = screen;
        self.stack(theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(title: &str, critical: bool) -> Notice {
        Notice {
            from: "backup".into(),
            title: title.into(),
            body: String::new(),
            critical,
            seconds: None,
        }
    }

    fn screen() -> Rectangle<i32, Logical> {
        Rectangle::from_size((1024, 768).into())
    }

    #[test]
    fn no_more_wait_than_the_most_and_a_critical_one_is_the_last_to_be_dropped() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        // Four show, and the others wait in the order they came.
        for at in 0..SHOWN_MOST + WAITING_MOST {
            banners.notified(&dress, notice(&format!("{at}"), at == SHOWN_MOST), 0, screen());
        }
        assert_eq!((banners.shown.len(), banners.waiting.len()), (SHOWN_MOST, WAITING_MOST));
        assert_eq!(banners.waiting[0].title, "4");
        assert!(banners.waiting[0].critical);
        // One more: the plain one that waited longest gives way, not
        // the critical one before it.
        banners.notified(&dress, notice("late", false), 0, screen());
        assert_eq!(banners.waiting.len(), WAITING_MOST);
        let titles: Vec<&str> =
            banners.waiting.iter().map(|notice| notice.title.as_str()).collect();
        assert_eq!((titles[0], titles[1], titles[WAITING_MOST - 1]), ("4", "6", "late"));
        // With none but critical ones waiting, the one that waited
        // longest gives way.
        let mut banners = Banners::default();
        for at in 0..=(SHOWN_MOST + WAITING_MOST) {
            banners.notified(&dress, notice(&format!("{at}"), true), 0, screen());
        }
        assert_eq!(banners.waiting.len(), WAITING_MOST);
        assert_eq!(banners.waiting[0].title, "5");
    }

    #[test]
    fn a_banner_s_pixels_reach_one_past_its_box_and_down_to_its_shadow() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        banners.notified(&dress, notice("One", false), 0, screen());
        let overs: Vec<Over<'_>> = banners.overs().collect();
        assert_eq!(overs.len(), 1);
        // The box is 14 from the top and the right, and 372 wide.
        assert_eq!(overs[0].at, Point::from((1024 - 14 - 372 - 1, 14 - 1)));
        assert!(banners.holds((1024.0 - 14.0 - 1.0, 14.0).into()));
        assert!(!banners.holds((1024.0 - 14.0, 14.0).into()));
        assert!(!banners.holds((1024.0 - 15.0, 13.0).into()));
        assert_eq!(banners.due(), Some(5_000_000_000));
    }

    #[test]
    fn the_banners_that_show_are_drawn_again_when_the_look_changes() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        banners.asks(&dress, Some(Asked::Password), 0, screen());
        banners.notified(&dress, notice("One", false), 1_000_000_000, screen());
        let places = |banners: &Banners| -> Vec<Point<i32, Logical>> {
            banners.overs().map(|over| over.at).collect()
        };
        let before = places(&banners);
        assert_eq!(before.len(), 2);
        // A look whose banners are narrower: both lie by its sizes,
        // further right, and the notification goes when it was to.
        let mut narrow = dress.clone();
        narrow.theme.banner.width -= 72;
        banners.dress_in(&narrow);
        let after = places(&banners);
        assert_eq!(after.len(), 2);
        assert!(before.iter().zip(&after).all(|(before, after)| after.x == before.x + 72));
        assert_eq!(banners.due(), Some(6_000_000_000));
        assert!(banners.passed(&narrow, 6_000_000_000));
        assert_eq!(places(&banners).len(), 1);
    }
}
