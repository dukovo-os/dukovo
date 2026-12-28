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
//! nearest the corner, in colors no notification has, and stays for as
//! long as consoled says something is asked for at its prompt. A press
//! on it does nothing.
//!
//! notifyd's notifications show here only while desktopd(8) does not show
//! them ([`Banners::leave`]). One that comes meanwhile is held until
//! desktopd was found to run after it came, and shows here if it was not,
//! so that none is lost to a desktopd that hangs. windowd's own, as of the
//! battery, always show here: notifyd does not have them.
//!
//! A banner is no window. It never has the keyboard, and the pointer
//! over it is over nothing: [`Banners::holds`] says where that is. How
//! a banner looks is the frame library's ([`window_frame::banner`]).

use display::loan::Asked;
use smithay::utils::{Logical, Point, Rectangle};
use std::collections::VecDeque;
use window_frame::banner::{self, Banner, Kind, Run};
use window_frame::{Theme, Zoom};

use crate::appearance::LONGER;
use crate::look::Dress;
use crate::notices::Notice;
use crate::picture::{On, Picture};
use crate::scene::Over;
use crate::settings::Notifications;

/// How many notifications show at a time.
pub const SHOWN_MOST: usize = 4;

/// How many notifications wait their turn at most. Of more, the one
/// that waited longest and is not critical is dropped. No more are held
/// for desktopd.
pub const WAITING_MOST: usize = 64;

/// A banner that shows.
#[derive(Debug)]
struct Shown {
    /// The banner's box on the desktop. Its place is the stack's to
    /// say.
    area: Rectangle<i32, Logical>,
    /// Its picture, for the pixels of the screen the banners stack
    /// on.
    picture: Picture,
    /// When it goes, on the monotonic clock, unless it stays until it
    /// is dismissed.
    until: Option<u64>,
    /// The notification it shows, kept to draw it again when the
    /// desktop's look changes. The notice of what is asked for at the
    /// console's prompt has none.
    notice: Option<Notice>,
}

impl Shown {
    /// `banner` drawn for a screen at `zoom`, to go at `until`: its
    /// box is as the theme has it on the desktop, and its picture is
    /// laid out again from the theme in that screen's pixels.
    fn new(dress: &Dress, zoom: Zoom, banner: &Banner<'_>, until: Option<u64>) -> Shown {
        let letters = &*dress.letters;
        let placed = banner::place(&dress.theme, letters, banner);
        let theme = dress.theme.zoomed(zoom);
        let bounds = banner::place(&theme, letters, banner).bounds;
        let picture =
            Picture::of(zoom, bounds, |canvas| banner::draw(&theme, letters, banner, canvas));
        Shown { area: Rectangle::from_size(placed.size.into()), picture, until, notice: None }
    }

    /// The banner of the notification `notice` drawn for a screen at
    /// `zoom`, to go at `until`.
    fn of(dress: &Dress, zoom: Zoom, notice: &Notice, until: Option<u64>) -> Shown {
        let body = [Run::Words(notice.body.as_str())];
        let shown = Shown::new(dress, zoom, &banner_of(notice, &body), until);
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
    /// Whether the person asked for more time to read them.
    longer: bool,
    /// The area of the screen the banners stack on, and its zoom.
    screen: Rectangle<i32, Logical>,
    zoom: Zoom,
    /// What is asked for at the console's prompt, with the notice of
    /// it, while something is.
    ask: Option<(Asked, Shown)>,
    /// The notifications that show, the newest first.
    shown: Vec<Shown>,
    /// Those that wait their turn, the one that came first first.
    waiting: VecDeque<Notice>,
    /// Whether the screen is locked: no notification shows, and those
    /// that come wait for the unlock.
    locked: bool,
    /// Whether desktopd shows notifyd's notifications.
    left: bool,
    /// Those that came for it, each with when, until it was found to run.
    held: VecDeque<(u64, Notice)>,
}

impl Banners {
    /// What is asked for at the console's prompt, while the notice of
    /// it shows, with the notice's box on the desktop.
    pub fn asked(&self) -> Option<(Asked, Rectangle<i32, Logical>)> {
        self.ask.as_ref().map(|(asked, shown)| (*asked, shown.area))
    }

    /// The notifications that show, the newest first, each with its
    /// box on the desktop.
    pub fn notices(&self) -> impl Iterator<Item = (&Notice, Rectangle<i32, Logical>)> {
        self.shown.iter().filter_map(|shown| Some((shown.notice.as_ref()?, shown.area)))
    }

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

    /// The banners' pictures, and where their boxes lie on the
    /// desktop.
    pub fn overs(&self) -> impl Iterator<Item = Over<'_>> {
        self.all().map(|shown| Over { at: shown.area.loc, picture: &shown.picture })
    }

    /// The banners' boxes on the desktop.
    pub fn areas(&self) -> impl Iterator<Item = Rectangle<i32, Logical>> + '_ {
        self.all().map(|shown| shown.area)
    }

    /// Whether they stack from the bottom right corner of their screen.
    pub fn take_bottom_right(&self) -> bool {
        self.set.position.bottom() && !self.set.position.left()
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
        let percent = if self.longer { LONGER } else { 100 };
        let stays = u64::from(seconds) * u64::from(percent) * 10_000_000;
        (!notice.critical && seconds > 0).then(|| now_ns.saturating_add(stays))
    }

    /// Shows the notifications that wait and have room now, a critical
    /// one first and then the one that waited longest. Returns whether
    /// any came to show.
    fn fill(&mut self, dress: &Dress, now_ns: u64) -> bool {
        let mut came = false;
        while !self.locked && self.shown.len() < SHOWN_MOST {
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
            let shown = Shown::of(dress, self.zoom, notice, self.until(notice, now_ns));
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
    /// the screen whose area and zoom are `on`. It takes the place of the
    /// one with its number. Returns whether what shows changed.
    pub fn notified(&mut self, dress: &Dress, notice: Notice, now_ns: u64, on: On) -> bool {
        let replaced = notice.id.is_some_and(|id| self.gone(dress, &[id], now_ns));
        if self.left && notice.id.is_some() {
            if self.held.len() == WAITING_MOST {
                self.held.pop_front();
            }
            self.held.push_back((now_ns, notice));
            return replaced;
        }
        if self.is_empty() {
            (self.screen, self.zoom) = on;
        }
        if self.waiting.len() == WAITING_MOST {
            let plain = self.waiting.iter().position(|waiting| !waiting.critical);
            self.waiting.remove(plain.unwrap_or_default());
        }
        self.waiting.push_back(notice);
        self.fill(dress, now_ns) || replaced
    }

    /// Whether desktopd shows notifyd's notifications.
    pub fn is_left(&self) -> bool {
        self.left
    }

    /// From `now_ns` on desktopd shows notifyd's notifications, if `left`,
    /// and those here go: notifyd tells it of them. Otherwise windowd does,
    /// from those on that desktopd may not have read, with the pointer on
    /// the screen whose area and zoom are `on`. Returns whether what shows
    /// changed.
    pub fn leave(&mut self, dress: &Dress, left: bool, now_ns: u64, on: On) -> bool {
        self.left = left;
        if left {
            return self.take_back(dress, now_ns, |notice| notice.id.is_some());
        }
        let held = core::mem::take(&mut self.held).into_iter();
        held.fold(false, |changed, (_, notice)| self.notified(dress, notice, now_ns, on) || changed)
    }

    /// desktopd ran at `ran_ns`: it has what came until then. Returns
    /// whether something came since.
    pub fn read_by(&mut self, ran_ns: u64) -> bool {
        self.held.retain(|(came_ns, _)| *came_ns > ran_ns);
        !self.held.is_empty()
    }

    /// Whether something is held for a desktopd that ran at `ran_ns`.
    pub fn holds_since(&self, ran_ns: u64) -> bool {
        self.held.iter().any(|(came_ns, _)| *came_ns > ran_ns)
    }

    /// The notifications of the numbers `ids` are gone at `now_ns`: they
    /// were answered elsewhere, or taken back. Returns whether what shows
    /// changed.
    pub fn gone(&mut self, dress: &Dress, ids: &[u64], now_ns: u64) -> bool {
        let gone = |notice: &Notice| notice.id.is_some_and(|id| ids.contains(&id));
        self.held.retain(|(_, notice)| !gone(notice));
        self.take_back(dress, now_ns, gone)
    }

    /// `asked` is asked for at the console's prompt, or nothing is any
    /// more, at `now_ns` and with the pointer on the screen whose area
    /// and zoom are `on`. Returns whether what shows changed.
    pub fn asks(&mut self, dress: &Dress, asked: Option<Asked>, now_ns: u64, on: On) -> bool {
        if asked == self.ask.as_ref().map(|&(asked, _)| asked) {
            return false;
        }
        if self.is_empty() {
            (self.screen, self.zoom) = on;
        }
        let zoom = self.zoom;
        self.ask = asked.map(|asked| (asked, Shown::new(dress, zoom, notice_of(asked), None)));
        self.stack(&dress.theme);
        self.fill(dress, now_ns);
        true
    }

    /// The desktop's look is `dress` from now on: the banners that
    /// show are drawn again in it, each to go when it was to, and
    /// stacked by its sizes.
    pub fn dress_in(&mut self, dress: &Dress) {
        let zoom = self.zoom;
        if let Some((asked, shown)) = &mut self.ask {
            *shown = Shown::new(dress, zoom, notice_of(*asked), None);
        }
        for shown in &mut self.shown {
            if let Some(notice) = shown.notice.take() {
                *shown = Shown::of(dress, zoom, &notice, shown.until);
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

    /// Takes away every notification that shows, at `now_ns`, as a
    /// press on each would, and shows those that waited for their
    /// room. The notice of what is asked for at the console's prompt
    /// stays until that is answered. Returns how many went.
    pub fn dismiss(&mut self, dress: &Dress, now_ns: u64) -> usize {
        let went = self.shown.len();
        if went > 0 {
            self.shown.clear();
            self.stack(&dress.theme);
            self.fill(dress, now_ns);
        }
        went
    }

    /// Takes away at `now_ns` the notifications that are `these`, whether
    /// they show or wait. Returns whether what shows changed.
    pub fn take_back(
        &mut self,
        dress: &Dress,
        now_ns: u64,
        these: impl Fn(&Notice) -> bool,
    ) -> bool {
        self.waiting.retain(|waiting| !these(waiting));
        let before = self.shown.len();
        self.shown.retain(|shown| !shown.notice.as_ref().is_some_and(&these));
        let went = self.shown.len() != before;
        if went {
            self.stack(&dress.theme);
            self.fill(dress, now_ns);
        }
        went
    }

    /// Whether the person asked for more time to read what goes away by
    /// itself, which holds for the banners that come from now on.
    pub fn stay_longer(&mut self, longer: bool) {
        self.longer = longer;
    }

    /// Has the banners be as `set`, the person's settings, say, from
    /// `now_ns` on. Returns whether what shows changed.
    pub fn set(&mut self, dress: &Dress, set: Notifications, now_ns: u64) -> bool {
        if set == self.set {
            return false;
        }
        self.set = set;
        self.stack(&dress.theme);
        self.fill(dress, now_ns);
        true
    }

    /// The screen is locked, or unlocked, at `now_ns`: a notification
    /// that shows goes back to waiting, and those that wait show once
    /// it is unlocked. Returns whether what shows changed.
    pub fn lock(&mut self, dress: &Dress, locked: bool, now_ns: u64) -> bool {
        if locked == self.locked {
            return false;
        }
        self.locked = locked;
        if !locked {
            return self.fill(dress, now_ns);
        }
        let went = !self.shown.is_empty();
        // The newest shows first, so the oldest ends up first to wait.
        let notices: Vec<Notice> = self.shown.drain(..).filter_map(|shown| shown.notice).collect();
        for notice in notices {
            self.waiting.push_front(notice);
        }
        self.stack(&dress.theme);
        went
    }

    /// The corner of the screen the banners stack on.
    pub fn screen_at(&self) -> Point<i32, Logical> {
        self.screen.loc
    }

    /// The screens changed: the banners stack on the one whose area
    /// and zoom are `on` now, and are drawn again for its pixels if
    /// its zoom is another.
    pub fn on(&mut self, dress: &Dress, on: On) {
        let before = self.zoom;
        (self.screen, self.zoom) = on;
        if self.zoom == before {
            self.stack(&dress.theme);
        } else {
            self.dress_in(dress);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(title: &str, critical: bool) -> Notice {
        Notice {
            id: None,
            from: "backup".into(),
            title: title.into(),
            body: String::new(),
            critical,
            seconds: None,
        }
    }

    fn screen() -> On {
        (Rectangle::from_size((1024, 768).into()), Zoom::ONE)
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
    fn a_banner_stays_three_times_as_long_for_a_person_who_asked_for_more_time() {
        const SECOND: u64 = 1_000_000_000;
        let mut banners = Banners::default();
        banners.set.timeout_seconds = 5;
        let of = |seconds| Notice { seconds, ..notice("One", false) };
        let until = |banners: &Banners, seconds| banners.until(&of(seconds), SECOND);
        assert_eq!(until(&banners, None), Some(6 * SECOND));
        banners.stay_longer(true);
        assert_eq!(until(&banners, None), Some(16 * SECOND));
        assert_eq!(until(&banners, Some(10)), Some(31 * SECOND));
        assert_eq!(until(&banners, Some(0)), None, "it stays until it is closed");
    }

    #[test]
    fn no_more_are_held_for_desktopd_than_may_wait_and_none_that_it_has_or_that_is_gone() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        assert!(!banners.leave(&dress, true, 0, screen()));
        let of = |id: u64| Notice { id: Some(id), ..notice(&format!("{id}"), false) };
        let held = |banners: &Banners| -> Vec<u64> {
            banners.held.iter().filter_map(|(_, notice)| notice.id).collect()
        };
        for id in 0..=WAITING_MOST as u64 {
            assert!(!banners.notified(&dress, of(id), id, screen()));
        }
        assert_eq!((banners.held.len(), held(&banners)[0]), (WAITING_MOST, 1));
        assert!(banners.read_by(WAITING_MOST as u64 - 3));
        assert_eq!(held(&banners), [62, 63, 64]);
        banners.gone(&dress, &[63], 70);
        // One that takes the place of another is the last to have come.
        banners.notified(&dress, of(62), 70, screen());
        assert_eq!(held(&banners), [64, 62]);
        assert!(banners.leave(&dress, false, 80, screen()));
        let shown = banners.notices().map(|(notice, _)| notice.id);
        assert_eq!(shown.collect::<Vec<_>>(), [Some(62), Some(64)]);
        assert!(banners.held.is_empty() && !banners.read_by(0));
    }

    #[test]
    fn a_banner_s_pixels_reach_one_past_its_box_and_down_to_its_shadow() {
        let dress = Dress::default();
        let mut banners = Banners::default();
        banners.notified(&dress, notice("One", false), 0, screen());
        let overs: Vec<Over<'_>> = banners.overs().collect();
        assert_eq!(overs.len(), 1);
        // The box is 14 from the top and the right, and 372 wide; its
        // picture begins a pixel further out.
        assert_eq!(overs[0].at, Point::from((1024 - 14 - 372, 14)));
        let pictured = overs[0].picture.rect();
        assert_eq!((pictured.x, pictured.y, pictured.w), (-1, -1, 372 + 2));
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
