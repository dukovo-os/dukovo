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

use crate::notices::Notice;
use crate::scene::Over;
use crate::settings::Notifications;

/// How many notifications show at a time.
pub const SHOWN_MOST: usize = 4;

/// How many notifications wait their turn at most. Of more, the one
/// that waited longest and is not critical is dropped.
pub const WAITING_MOST: usize = 64;

/// The notice that a password is asked for.
const PASSWORD: Banner<'static> = Banner {
    kind: Kind::Ask,
    from: "Dukovo",
    title: "A password is asked for",
    body: &[
        Run::Words("Press"),
        Run::Key("Ctrl"),
        Run::Key("Alt"),
        Run::Key("Delete"),
        Run::Words("to type it at the system's own prompt."),
    ],
};

/// The notice that the answer to a question is asked for.
const QUESTION: Banner<'static> = Banner {
    kind: Kind::Ask,
    from: "Dukovo",
    title: "An answer is asked for",
    body: &[
        Run::Words("Press"),
        Run::Key("Ctrl"),
        Run::Key("Alt"),
        Run::Key("Delete"),
        Run::Words("to give it at the system's own prompt."),
    ],
};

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
}

impl Shown {
    /// `banner` drawn, to go at `until`.
    fn new(theme: &Theme, banner: &Banner<'_>, until: Option<u64>) -> Shown {
        let placed = banner::place(theme, banner);
        let bounds = placed.bounds;
        let size = (bounds.w, bounds.h);
        let mut pixels =
            MemoryRenderBuffer::new(Fourcc::Argb8888, (1, 1), 1, Transform::Normal, None);
        let mut context = pixels.render();
        context.resize(size);
        let drawn = context.draw(|pixels| {
            banner::draw(theme, banner, &mut Canvas::over(bounds, pixels));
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
        }
    }

    fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.area.to_f64().contains(at)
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
    fn fill(&mut self, theme: &Theme, now_ns: u64) -> bool {
        let mut came = false;
        while self.shown.len() < SHOWN_MOST {
            let first = (!self.waiting.is_empty()).then_some(0);
            let next = self.waiting.iter().position(|notice| notice.critical).or(first);
            let Some(notice) = next.map(|next| &self.waiting[next]) else { break };
            let body = [Run::Words(notice.body.as_str())];
            let banner = banner_of(notice, &body);
            if !self.fits(theme, banner::place(theme, &banner).size.1) {
                break;
            }
            let shown = Shown::new(theme, &banner, self.until(notice, now_ns));
            self.shown.insert(0, shown);
            self.waiting.remove(next.unwrap_or_default());
            came = true;
        }
        if came {
            self.stack(theme);
        }
        came
    }

    /// The notification `notice` came at `now_ns`, with the pointer on
    /// the screen whose area is `screen`. Returns whether what shows
    /// changed.
    pub fn notified(
        &mut self,
        theme: &Theme,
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
        self.fill(theme, now_ns)
    }

    /// `asked` is asked for at the console's prompt, or nothing is any
    /// more, at `now_ns` and with the pointer on the screen whose area
    /// is `screen`. Returns whether what shows changed.
    pub fn asks(
        &mut self,
        theme: &Theme,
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
        self.ask = asked.map(|asked| {
            let notice = match asked {
                Asked::Password => &PASSWORD,
                Asked::Question => &QUESTION,
            };
            (asked, Shown::new(theme, notice, None))
        });
        self.stack(theme);
        self.fill(theme, now_ns);
        true
    }

    /// Takes away the notifications whose time is over at `now_ns`,
    /// and shows those that waited for their room. Returns whether what
    /// shows changed.
    pub fn passed(&mut self, theme: &Theme, now_ns: u64) -> bool {
        let before = self.shown.len();
        self.shown.retain(|shown| shown.until.is_none_or(|until| until > now_ns));
        let went = self.shown.len() != before;
        if went {
            self.stack(theme);
        }
        self.fill(theme, now_ns) || went
    }

    /// A button was pressed at the place `at` of the desktop, at
    /// `now_ns`. Returns whether the press was on a banner, which is
    /// then nothing else's: a notification is dismissed by it.
    pub fn pressed(&mut self, theme: &Theme, at: Point<f64, Logical>, now_ns: u64) -> bool {
        if self.ask.as_ref().is_some_and(|(_, notice)| notice.holds(at)) {
            return true;
        }
        let Some(on) = self.shown.iter().position(|shown| shown.holds(at)) else { return false };
        self.shown.remove(on);
        self.stack(theme);
        self.fill(theme, now_ns);
        true
    }

    /// Has the banners be as `set`, the person's settings, say, from
    /// `now_ns` on. Returns whether what shows changed.
    pub fn set(&mut self, theme: &Theme, set: Notifications, now_ns: u64) -> bool {
        if set == self.set {
            return false;
        }
        self.set = set;
        if set.do_not_disturb {
            self.shown.retain(|shown| shown.kind == Kind::Critical);
            self.waiting.retain(|notice| notice.critical);
        }
        self.stack(theme);
        self.fill(theme, now_ns);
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
        let theme = Theme::basic();
        let mut banners = Banners::default();
        // Four show, and the others wait in the order they came.
        for at in 0..SHOWN_MOST + WAITING_MOST {
            banners.notified(&theme, notice(&format!("{at}"), at == SHOWN_MOST), 0, screen());
        }
        assert_eq!((banners.shown.len(), banners.waiting.len()), (SHOWN_MOST, WAITING_MOST));
        assert_eq!(banners.waiting[0].title, "4");
        assert!(banners.waiting[0].critical);
        // One more: the plain one that waited longest gives way, not
        // the critical one before it.
        banners.notified(&theme, notice("late", false), 0, screen());
        assert_eq!(banners.waiting.len(), WAITING_MOST);
        let titles: Vec<&str> =
            banners.waiting.iter().map(|notice| notice.title.as_str()).collect();
        assert_eq!((titles[0], titles[1], titles[WAITING_MOST - 1]), ("4", "6", "late"));
        // With none but critical ones waiting, the one that waited
        // longest gives way.
        let mut banners = Banners::default();
        for at in 0..=(SHOWN_MOST + WAITING_MOST) {
            banners.notified(&theme, notice(&format!("{at}"), true), 0, screen());
        }
        assert_eq!(banners.waiting.len(), WAITING_MOST);
        assert_eq!(banners.waiting[0].title, "5");
    }

    #[test]
    fn a_banner_s_pixels_reach_one_past_its_box_and_down_to_its_shadow() {
        let theme = Theme::basic();
        let mut banners = Banners::default();
        banners.notified(&theme, notice("One", false), 0, screen());
        let overs: Vec<Over<'_>> = banners.overs().collect();
        assert_eq!(overs.len(), 1);
        // The box is 14 from the top and the right, and 372 wide.
        assert_eq!(overs[0].at, Point::from((1024 - 14 - 372 - 1, 14 - 1)));
        assert!(banners.holds((1024.0 - 14.0 - 1.0, 14.0).into()));
        assert!(!banners.holds((1024.0 - 14.0, 14.0).into()));
        assert!(!banners.holds((1024.0 - 15.0, 13.0).into()));
        assert_eq!(banners.due(), Some(5_000_000_000));
    }
}
