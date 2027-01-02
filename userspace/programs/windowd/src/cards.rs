// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards windowd asks the person with (ADR 1048): before an AI
//! client uses an app ([`crate::consent`]), and before an app gets a
//! shortcut that works in every window ([`crate::global_shortcuts`]).
//!
//! **What a card is.** windowd draws it itself, in front of every window
//! and every banner ([`window_frame::consent`]). Whoever asks hands over a
//! [`Sheet`]: the words, the buttons, and which of them say yes. It hears
//! which button the person chose ([`Told`]), and it alone knows what that
//! means. Nothing a program sends chooses a word that reads as the
//! system's or presses a button.
//!
//! **One at a time.** The cards wait in a [`queue`], whose owners take
//! turns. A card shows for [`ASK_WITHIN_NS`] at the most, or for longer if
//! the person asked for more time to read, and never while the session is
//! locked or another is in front: a card that shows then is put back, shows
//! first once the person is there again, and has its whole time anew. One
//! that whoever asked takes back says so in its place for [`WITHDRAWN_NS`].
//!
//! **What answers it.** A press that counts ([`press`]) on a button, let
//! go on that button of the card as it was; or a key, once the person sent
//! the keyboard to the card ([`Cards::take_keyboard`]). A card never takes
//! the keyboard by itself, so nothing typed for a window answers it.
//! windowd reads both from the machine's own devices, and so the motion
//! that brings the pointer onto a card ([`Cards::point`]): what else moves
//! the pointer does not ([`Cards::put_pointer`]). A button that says yes is
//! off until every part of the card has been on a screen, from the first to
//! the last: of a card with windows and screens to pick one of, every part
//! above those, and until one is picked. Every other press on the card is
//! the card's and does nothing, and no window hears of it.

use input::abi::{
    BTN_LEFT, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESC, KEY_HOME, KEY_KPENTER, KEY_LEFT, KEY_PAGEDOWN,
    KEY_PAGEUP, KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::consent::{Spot, State};
use window_frame::{Rect, Zoom};

use crate::look::Dress;
use crate::picture::On;
use crate::scene::Over;

#[cfg(test)]
pub mod golden;
mod press;
mod queue;
mod reads;
mod sheet;
mod showing;
#[cfg(test)]
mod tests;

pub(crate) use press::HOLD_NS;
use press::{Guard, LONG_HOLD_NS};
pub use queue::Owner;
use queue::{Queue, Waiting};
pub use reads::{Reads, What};
#[cfg(test)]
use sheet::pictured;
pub use sheet::{Button, Choice, Part, Sheet, Tile, Words};
use showing::{Foot, Look, Showing};

/// How long a card shows with nobody answering it, in nanoseconds, for a
/// person who did not ask for more time.
pub const ASK_WITHIN_NS: u64 = 60_000_000_000;

/// How long a card that was taken back says so, in nanoseconds.
pub const WITHDRAWN_NS: u64 = 2_000_000_000;

/// For how long a card or a banner that went keeps a press from the card
/// that shows in its place, in nanoseconds.
const JUST_NS: u64 = LONG_HOLD_NS;

/// How many cards are kept that the person alone answers: one shows and the
/// next of the few kinds waits, so the oldest of so many is long gone.
const PERSONS_MOST: usize = 16;

/// How far a key scrolls the parts, in rows of the desktop.
const LINE_ROWS: f64 = 40.0;

/// A card, for as long as it waits and shows. No two have one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id(u64);

/// Where in the line a card goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Behind the others; it waits for five minutes at the most.
    InLine,
    /// The same, for as long as it takes.
    Patient,
    /// Before the others: it takes the place of the one the person just
    /// answered.
    Next,
}

/// What the person answered a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The button's place in the sheet.
    pub button: usize,
    /// The place of the app that was picked in the sheet's list, if it has
    /// one.
    pub picked: usize,
    /// Whether the box was ticked.
    pub ticked: bool,
}

/// What became of a card. It is gone then, unless it shows now or the
/// button that was chosen is one it stays for ([`Button::stays`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// It shows now, and its time begins.
    Shown,
    /// The person answered it.
    Answered(Answer),
    /// It showed for its time, and nobody answered.
    Unanswered,
    /// It waited too long for the cards before it.
    Waited,
    /// It waited too long for the person.
    Away,
}

/// A card and its number.
#[derive(Debug)]
struct Held {
    id: Id,
    sheet: Sheet,
    /// Whether it shows on every screen, not on one.
    everywhere: bool,
    /// What the reader is told the card says, where that is not the sheet:
    /// a card that counts is not said again at each number.
    spoken: Option<Sheet>,
}

/// Where the live pictures lie on a card with windows and screens to pick
/// one of.
#[derive(Clone, Debug, PartialEq)]
pub struct Pictures {
    /// Where the card's corner is on the desktop.
    pub at: Point<i32, Logical>,
    /// The zoom that the card is drawn at.
    pub zoom: Zoom,
    /// The place of each picture, and what shows of it, in the card's pixels
    /// from its corner.
    pub places: Vec<(Rect, Rect)>,
}

/// The card that shows.
#[derive(Debug)]
struct Shown {
    held: Held,
    owner: Owner,
    /// Whether it waits for as long as it takes.
    patient: bool,
    /// When it goes: unanswered, or once it said that it was withdrawn.
    until: u64,
    /// Whether it was withdrawn.
    withdrawn: bool,
    /// Whether it is held for the longer time.
    long: bool,
    showing: Showing,
    /// The same card on the other screens, for one that shows on every
    /// screen. The one under the pointer is `showing`, so that a press is
    /// looked up in one place.
    others: Vec<Showing>,
}

impl Shown {
    /// The card on each screen it shows on.
    fn every_showing(&mut self) -> impl Iterator<Item = &mut Showing> {
        std::iter::once(&mut self.showing).chain(&mut self.others)
    }
}

/// The card `sheet` on each of the screens `every` but `first`'s.
fn elsewhere(dress: &Dress, every: &[On], first: On, sheet: &Sheet, look: Look) -> Vec<Showing> {
    let others = every.iter().filter(|on| **on != first);
    others.map(|on| Showing::new(dress, *on, sheet, look)).collect()
}

/// The cards.
#[derive(Debug)]
pub struct Cards {
    queue: Queue<Held>,
    /// The cards that no program answers which drives the desktop.
    persons: Vec<Id>,
    shown: Option<Shown>,
    guard: Guard,
    /// How long a card shows with nobody answering it, in nanoseconds.
    shows_for: u64,
    /// The buttons of the pointer that went down on a card and are not up:
    /// a window hears of neither.
    down: Vec<u16>,
    /// What the press that counts began on.
    pressed: Option<Spot>,
    /// Where the pointer is.
    pointer: Point<f64, Logical>,
    /// When the last card went, if one did.
    went: Option<u64>,
    /// Where banners are, and where others were until when.
    banners: Vec<Rectangle<i32, Logical>>,
    were: Vec<(Rectangle<i32, Logical>, u64)>,
    away: bool,
    told: Vec<(Id, Told)>,
    /// Whether the last frame showed the last of a card's parts, so that
    /// its yes is to be drawn on.
    read: bool,
    /// The number of the last card.
    last: u64,
    /// Every screen the desktop shows on, for a card that shows on all.
    every: Vec<On>,
    /// Whether a card that had the keyboard went without the person's answer.
    fell: bool,
}

impl Cards {
    /// No card. Two presses closer than `double_click_ns` are a double
    /// click.
    pub fn new(double_click_ns: u64) -> Cards {
        Cards {
            queue: Queue::new(),
            shown: None,
            guard: Guard::new(double_click_ns),
            shows_for: ASK_WITHIN_NS,
            down: Vec::new(),
            pressed: None,
            pointer: Point::default(),
            went: None,
            persons: Vec::new(),
            banners: Vec::new(),
            were: Vec::new(),
            away: false,
            told: Vec::new(),
            read: false,
            last: 0,
            every: Vec::new(),
            fell: false,
        }
    }

    /// Two presses closer than `double_click_ns` are a double click.
    pub fn set_double_click(&mut self, double_click_ns: u64) {
        self.guard.set_double_click(double_click_ns);
    }

    /// Each card that comes up from now on shows for `shows_for` nanoseconds
    /// with nobody answering it.
    pub fn show_for(&mut self, shows_for: u64) {
        self.shows_for = shows_for;
    }

    /// Has `sheet` shown when its turn comes, for `owner`, in the `place`
    /// of the line it has at `now_ns`.
    pub fn ask(&mut self, now_ns: u64, owner: Owner, place: Place, sheet: Sheet) -> Id {
        self.last += 1;
        let id = Id(self.last);
        let since = (place != Place::Patient).then_some(now_ns);
        let waiting =
            Waiting { owner, since, card: Held { id, sheet, everywhere: false, spoken: None } };
        if place == Place::Next {
            self.queue.push_first(waiting);
        } else {
            self.queue.push(waiting);
        }
        id
    }

    /// The person alone answers the card `id`: input of a program that drives
    /// the desktop, as a test's or an aid's, does nothing on it.
    pub fn is_the_persons(&mut self, id: Id) {
        if self.persons.len() >= PERSONS_MOST {
            self.persons.remove(0);
        }
        self.persons.push(id);
    }

    /// Whether the card that shows is one of those.
    pub fn shows_the_persons(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| self.persons.contains(&shown.held.id))
    }

    /// What was pressed on the card chooses nothing once it is let go.
    pub fn forget_press(&mut self) {
        self.pressed = None;
    }

    /// Has `sheet` shown at once on every screen, before whatever card
    /// shows, which waits for it: what it asks cannot wait.
    pub fn ask_at_once(&mut self, now_ns: u64, sheet: Sheet) -> Id {
        if let Some(shown) = self.gone(now_ns)
            && !shown.withdrawn
        {
            let since = (!shown.patient).then_some(now_ns);
            self.queue.push_first(Waiting { owner: shown.owner, since, card: shown.held });
        }
        self.last += 1;
        let id = Id(self.last);
        let card = Held { id, sheet, everywhere: true, spoken: None };
        self.queue.push_first(Waiting { owner: Owner::Desktop, since: None, card });
        id
    }

    /// The card `id` counts on: it says `sheet`, which has its buttons, and
    /// the person goes on with it. It is held again only if a button lies
    /// elsewhere for it. The reader says it once more if `again`.
    pub fn count(&mut self, dress: &Dress, id: Id, sheet: Sheet, again: bool) {
        if let Some(shown) = self.shown.as_mut().filter(|shown| shown.held.id == id) {
            let before = std::mem::replace(&mut shown.held.sheet, sheet);
            shown.held.spoken = (!again).then(|| shown.held.spoken.take().unwrap_or(before));
            shown.every_showing().for_each(Showing::dress_anew);
            self.redraw(dress);
        } else if let Some(waiting) = self.queue.iter_mut().find(|waiting| waiting.card.id == id) {
            waiting.card.sheet = sheet;
        }
    }

    /// Takes the card `id` away at `now_ns` without a word of it.
    pub fn end_of(&mut self, now_ns: u64, id: Id) {
        if self.queue.take(|waiting| waiting.card.id == id).is_none()
            && self.shown.as_ref().is_some_and(|shown| shown.held.id == id)
        {
            self.gone(now_ns);
        }
    }

    /// The desktop shows on the screens `every`.
    pub fn set_every(&mut self, every: Vec<On>) {
        self.every = every;
    }

    /// The card `id` says `sheet` from now on, and the person starts with
    /// it anew: whoever asks changed it for what the person did.
    pub fn change(&mut self, dress: &Dress, id: Id, sheet: Sheet) {
        if let Some(shown) = self.shown.as_mut().filter(|shown| shown.held.id == id) {
            shown.held.sheet = sheet;
            let keyed = shown.showing.keyed().is_some();
            let (look, before) = (shown.showing.look(), shown.showing.area());
            shown.showing = Showing::new(dress, shown.showing.on(), &shown.held.sheet, look);
            if keyed {
                let default = Spot::Button(shown.held.sheet.default);
                shown.showing.set_keyed(Some(default));
            }
            self.pressed = None;
            self.guard.moves();
            self.lies(before);
            self.redraw(dress);
        } else if let Some(waiting) = self.queue.iter_mut().find(|waiting| waiting.card.id == id) {
            waiting.card.sheet = sheet;
        }
    }

    /// Whoever asked takes the card `id` back at `now_ns`. One that waits
    /// is dropped; one that shows says so in its place for a while. Nothing
    /// is told of it.
    pub fn withdraw(&mut self, dress: &Dress, now_ns: u64, id: Id) {
        if self.queue.take(|waiting| waiting.card.id == id).is_some() {
            return;
        }
        if let Some(shown) = self.shown.as_mut().filter(|shown| shown.held.id == id) {
            shown.withdrawn = true;
            shown.until = now_ns.saturating_add(WITHDRAWN_NS);
            self.fell |= shown.showing.keyed().is_some();
            shown.showing.set_keyed(None);
            self.pressed = None;
            self.look(now_ns);
            self.redraw(dress);
        }
    }

    /// What became of the cards since this was last asked, in its order.
    pub fn take_told(&mut self) -> Vec<(Id, Told)> {
        std::mem::take(&mut self.told)
    }

    /// Whether the person is away: the session is locked, or another is in
    /// front. No card shows then.
    pub fn set_away(&mut self, away: bool) {
        self.away = away;
    }

    /// Shows, takes away and draws anew what is due at `now_ns`: a new card
    /// on the screen that `on` finds, with `banners` on the desktop. Returns
    /// whether anything looks different.
    pub fn settle(
        &mut self,
        now_ns: u64,
        dress: &Dress,
        on: impl FnOnce() -> On,
        banners: impl Iterator<Item = Rectangle<i32, Logical>>,
    ) -> bool {
        self.note_banners(now_ns, banners.collect());
        let mut changed = self.end(now_ns);
        while let Some(late) = self.queue.take_late(now_ns) {
            let why = if self.away { Told::Away } else { Told::Waited };
            self.told.push((late.card.id, why));
        }
        if self.shown.is_none()
            && !self.away
            && let Some(next) = self.queue.next()
        {
            self.show(now_ns, dress, on(), next);
            changed = true;
        }
        if self.look(now_ns) | std::mem::take(&mut self.read) {
            self.redraw(dress);
            changed = true;
        }
        changed
    }

    /// Keeps where banners are at `now_ns`, and for a moment where they
    /// were: a person who reaches for one is not to press a card.
    fn note_banners(&mut self, now_ns: u64, banners: Vec<Rectangle<i32, Logical>>) {
        self.were.retain(|(_, until)| now_ns < *until);
        let gone = self.banners.iter().filter(|banner| !banners.contains(banner));
        self.were.extend(gone.map(|banner| (*banner, now_ns.saturating_add(JUST_NS))));
        self.banners = banners;
    }

    /// Takes the card that shows away if its time is over, or puts it back
    /// if the person is away. Returns whether it is gone.
    fn end(&mut self, now_ns: u64) -> bool {
        let Some(shown) = &self.shown else { return false };
        let over = now_ns >= shown.until;
        if !over && !self.away {
            return false;
        }
        let Some(shown) = self.gone(now_ns) else { return false };
        if shown.withdrawn {
            // Whoever asked knows.
        } else if over {
            self.told.push((shown.held.id, Told::Unanswered));
        } else {
            let since = (!shown.patient).then_some(now_ns);
            self.queue.push_first(Waiting { owner: shown.owner, since, card: shown.held });
        }
        true
    }

    /// Takes the card that shows off the screen.
    fn gone(&mut self, now_ns: u64) -> Option<Shown> {
        self.fell |= self.takes_keys();
        (self.pressed, self.read) = (None, false);
        self.went = Some(now_ns);
        self.shown.take()
    }

    fn show(&mut self, now_ns: u64, dress: &Dress, on: On, next: Waiting<Held>) {
        let Waiting { owner, since, card: held } = next;
        let look = Look { foot: Foot::Nothing, behind: 0, state: State::Held };
        let showing = Showing::new(dress, on, &held.sheet, look);
        let just = self.went.is_some_and(|went| now_ns < went.saturating_add(JUST_NS));
        let banners = self.banners.iter().chain(self.were.iter().map(|(banner, _)| banner));
        let yes = held.sheet.buttons.iter().enumerate().filter(|(_, button)| button.gives);
        let on_banner = yes
            .filter_map(|(at, _)| showing.area_of(Spot::Button(at)))
            .any(|yes| banners.clone().any(|banner| banner.to_f64().overlaps(yes)));
        let long = just || on_banner;
        self.guard.appears(if long { LONG_HOLD_NS } else { HOLD_NS });
        self.told.push((held.id, Told::Shown));
        let until = now_ns.saturating_add(self.shows_for);
        let patient = since.is_none();
        let others = if held.everywhere {
            elsewhere(dress, &self.every, on, &held.sheet, look)
        } else {
            Vec::new()
        };
        self.shown =
            Some(Shown { held, owner, patient, until, withdrawn: false, long, showing, others });
    }

    /// Has the card look as it is at `now_ns`: held or not, and what waits
    /// behind it. Returns whether that is another look than before.
    fn look(&mut self, now_ns: u64) -> bool {
        let behind = self.queue.len();
        // The pointer has been there since the card came up: no press of it
        // counts, and only the keyboard's do.
        let rests = self.holds(self.pointer) && !self.guard.entered();
        let Some(shown) = &mut self.shown else { return false };
        let held = !self.guard.looks_on(now_ns);
        // The longer time is over once it has passed.
        shown.long &= held;
        let held = held || rests && shown.showing.keyed().is_none();
        let state = match (shown.withdrawn, held) {
            (true, _) => State::Withdrawn,
            (false, true) => State::Held,
            (false, false) => State::Ready,
        };
        let foot = match behind {
            _ if shown.long && !shown.withdrawn => Foot::Soon,
            0 => Foot::Nothing,
            behind => Foot::Behind(behind),
        };
        let look = Look { foot, behind, state };
        shown.every_showing().fold(false, |changed, showing| showing.set_look(look) | changed)
    }

    /// Lays the card out and draws it anew. If anything that can be pressed
    /// lies elsewhere then, the card is held as one that appears is.
    fn redraw(&mut self, dress: &Dress) {
        let Some(shown) = &mut self.shown else { return };
        let before = shown.showing.area();
        if shown.showing.draw(dress, &shown.held.sheet) {
            self.pressed = None;
            self.guard.moves();
            // It looks held at once, and not only once that is due.
            let look = shown.showing.look();
            if look.state == State::Ready {
                shown.showing.set_look(Look { state: State::Held, ..look });
                shown.showing.draw(dress, &shown.held.sheet);
            }
        }
        let look = shown.showing.look();
        for other in &mut shown.others {
            other.set_look(look);
            other.draw(dress, &shown.held.sheet);
            other.point(self.pointer);
        }
        shown.showing.point(self.pointer);
        self.lies(before);
    }

    /// The card that shows lay at `before`. If it lies elsewhere under the
    /// pointer, or has come under it, the pointer has yet to come onto it.
    fn lies(&mut self, before: Rectangle<i32, Logical>) {
        let there = self.area().is_some_and(|area| area.loc == before.loc);
        self.guard.set_entered(self.guard.entered() && there && self.holds(self.pointer));
    }

    /// Draws the card anew, for a change of the look.
    pub fn dress_in(&mut self, dress: &Dress) {
        if let Some(shown) = &mut self.shown {
            shown.every_showing().for_each(Showing::dress_anew);
        }
        self.redraw(dress);
    }

    /// The screens changed: `on` says which one shows a place now.
    pub fn screens(&mut self, dress: &Dress, on: impl FnOnce(Point<f64, Logical>) -> On) {
        let Some(shown) = &mut self.shown else { return };
        let area = shown.showing.area();
        let middle = area.loc + area.size.downscale(2).to_point();
        let first = on(middle.to_f64());
        let moved = shown.showing.show_on(first);
        if shown.held.everywhere {
            let look = shown.showing.look();
            shown.others = elsewhere(dress, &self.every, first, &shown.held.sheet, look);
        }
        if moved || shown.held.everywhere {
            self.redraw(dress);
        }
    }

    /// The screen the card is on had a frame drawn at `now_ns` with the card
    /// as it is.
    pub fn drawn(&mut self, now_ns: u64) {
        if let Some(shown) = &mut self.shown {
            self.guard.drawn(now_ns);
            for showing in shown.every_showing() {
                self.read |= showing.drawn();
            }
        }
    }

    /// When something of the cards is due next, on the monotonic clock.
    pub fn due(&self, now_ns: u64) -> Option<u64> {
        let shown = self.shown.as_ref();
        let of_shown = shown.map(|shown| shown.until);
        let on = shown.filter(|shown| !shown.withdrawn).and_then(|_| self.guard.due(now_ns));
        let read = self.read.then_some(now_ns);
        [of_shown, on, read, self.queue.due()].into_iter().flatten().min()
    }

    /// The card that shows, over the windows.
    pub fn over(&self) -> Option<Over<'_>> {
        self.shown.as_ref().map(|shown| shown.showing.over())
    }

    /// The same card on the other screens, for one that shows on every
    /// screen.
    pub fn over_elsewhere(&self) -> impl Iterator<Item = Over<'_>> {
        let others = self.shown.iter().flat_map(|shown| &shown.others);
        others.map(Showing::over)
    }

    /// The places of the live pictures on the card `id`, if that shows and
    /// was not withdrawn: a place for each of its windows and screens.
    pub fn pictures(&self, id: Id) -> Option<Pictures> {
        let shown = self.shown.as_ref().filter(|it| it.held.id == id && !it.withdrawn)?;
        let showing = &shown.showing;
        let at = showing.area().loc;
        Some(Pictures { at, zoom: showing.on().1, places: showing.pictures().collect() })
    }

    /// The middle of what shows of `spot` on the card that shows.
    #[cfg(test)]
    pub fn middle_of(&self, spot: Spot) -> Point<f64, Logical> {
        let area = self.shown.as_ref().and_then(|shown| shown.showing.area_of(spot));
        let area = area.expect("a card that shows it");
        area.loc + area.size.downscale(2.0).to_point()
    }

    /// What the card says that shows and can be answered.
    #[cfg(test)]
    pub fn sheet(&self) -> Option<&Sheet> {
        let shown = self.shown.as_ref().filter(|shown| !shown.withdrawn);
        shown.map(|shown| &shown.held.sheet)
    }

    /// Whether a card shows or waits that the person can answer.
    #[cfg(test)]
    pub fn takes_answers(&self) -> bool {
        self.queue.len() > 0 || self.shown.as_ref().is_some_and(|shown| !shown.withdrawn)
    }

    /// The card's area of the desktop, if one shows.
    pub fn area(&self) -> Option<Rectangle<i32, Logical>> {
        self.shown.as_ref().map(|shown| shown.showing.area())
    }

    /// Whether the place `at` of the desktop is on the card.
    pub fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.area().is_some_and(|area| area.to_f64().contains(at))
    }

    /// The person moved the pointer to the place `at`, with a device of the
    /// machine's. Returns whether the card looks different for it.
    pub fn point(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let came = !self.holds(self.pointer);
        self.turn_to(dress, at);
        self.lead(dress, at, came || self.guard.entered())
    }

    /// The pointer is put at the place `at` by something else: the end of a
    /// program's lock, the edge of what a program confines it to, or a
    /// change of the screens. That never counts as coming onto the card.
    /// Returns whether the card looks different for it.
    pub fn put_pointer(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let stays = at == self.pointer;
        self.turn_to(dress, at);
        self.lead(dress, at, stays && self.guard.entered())
    }

    /// The copy of the card that the place `at` is on, if it is on another
    /// screen's, is the card from now on, with the keyboard where it was.
    fn turn_to(&mut self, dress: &Dress, at: Point<f64, Logical>) {
        let Some(shown) = &mut self.shown else { return };
        let there = shown.others.iter_mut().find(|other| other.area().to_f64().contains(at));
        let Some(there) = there else { return };
        let keyed = shown.showing.keyed();
        std::mem::swap(&mut shown.showing, there);
        shown.showing.set_keyed(keyed);
        there.set_keyed(None);
        self.redraw(dress);
    }

    /// The pointer goes to the place `at`, where it has `entered` the card
    /// if it is on it.
    fn lead(&mut self, dress: &Dress, at: Point<f64, Logical>, entered: bool) -> bool {
        self.pointer = at;
        self.guard.set_entered(entered && self.holds(at));
        let changed = self.shown.as_mut().is_some_and(|shown| shown.showing.point(at));
        if changed {
            self.redraw(dress);
        }
        changed
    }

    /// The pointer's button of Linux code `code` went down at `now_ns`,
    /// wherever that is. A press is no card's if it is not `free`: another
    /// button is held for a window, or a window has the pointer. Returns
    /// whether it is on the card, whose press and release no window is
    /// given. Any other takes the keyboard off the card: the person works
    /// elsewhere.
    pub fn press(&mut self, dress: &Dress, now_ns: u64, code: u16, free: bool) -> bool {
        // While a button is down on the card, the others are the card's
        // too, and none of them chooses.
        let first = self.down.is_empty();
        let on_card = !first || free && self.holds(self.pointer);
        let live = self.shown.as_ref().is_some_and(|shown| !shown.withdrawn);
        let counts = self.guard.press(now_ns, on_card && live && first, code == BTN_LEFT);
        self.pressed = None;
        if on_card {
            self.down.push(code);
            if counts {
                self.pressed =
                    self.shown.as_ref().and_then(|shown| shown.showing.spot_at(self.pointer));
            } else if self.look(now_ns) {
                self.redraw(dress);
            }
        } else {
            self.give_keyboard_back(dress);
        }
        on_card
    }

    /// The pointer's button of Linux code `code` went up at `now_ns`: what
    /// its press began on is chosen, if the pointer is on it still. Returns
    /// whether the press was the card's.
    pub fn release(&mut self, dress: &Dress, now_ns: u64, code: u16) -> bool {
        let Some(at) = self.down.iter().position(|down| *down == code) else { return false };
        self.down.swap_remove(at);
        let on = self.shown.as_ref().and_then(|shown| shown.showing.spot_at(self.pointer));
        if let Some(spot) = self.pressed.take().filter(|pressed| on == Some(*pressed)) {
            self.choose(dress, now_ns, spot);
        }
        true
    }

    /// Every button of the pointer that is held counts as let go, and
    /// chooses nothing: its release never comes.
    pub fn let_go(&mut self) {
        self.down.clear();
        self.pressed = None;
    }

    /// The person chose `spot` of the card that shows.
    fn choose(&mut self, dress: &Dress, now_ns: u64, spot: Spot) {
        let Some(shown) = self.shown.as_mut().filter(|shown| !shown.withdrawn) else { return };
        let made = shown.showing.made();
        match spot {
            Spot::Button(button) => {
                if !shown.held.sheet.is_off(button, made) {
                    let answer = Answer { button, picked: made.picked, ticked: made.ticked };
                    self.told.push((shown.held.id, Told::Answered(answer)));
                    if !shown.held.sheet.buttons[button].stays {
                        shown.showing.set_keyed(None);
                        self.gone(now_ns);
                    }
                }
                return;
            }
            Spot::Row(row) => shown.showing.made_mut().picked = row,
            Spot::Tick => shown.showing.made_mut().ticked = !made.ticked,
            Spot::Details => shown.showing.made_mut().open = !made.open,
        }
        self.redraw(dress);
    }

    /// The person turned the wheel, or scrolled, by `rows` of the desktop
    /// where the pointer is: a page at the most, or a line would be passed
    /// over. Returns whether that is on the card.
    pub fn scroll(&mut self, dress: &Dress, rows: f64) -> bool {
        if !self.holds(self.pointer) {
            return false;
        }
        let page = self.shown.as_ref().map_or(0.0, |shown| shown.showing.page_rows());
        self.scroll_by(dress, rows.clamp(-page, page));
        true
    }

    fn scroll_by(&mut self, dress: &Dress, rows: f64) {
        if self.shown.as_mut().is_some_and(|shown| shown.showing.scroll(rows)) {
            self.pressed = None;
            self.redraw(dress);
        }
    }

    /// The person sent the keyboard to the card, or back if it is there:
    /// it is on the default button, which says no. Returns whether a card
    /// shows.
    pub fn take_keyboard(&mut self, dress: &Dress) -> bool {
        let Some(shown) = self.shown.as_mut().filter(|shown| !shown.withdrawn) else {
            return false;
        };
        let default = Spot::Button(shown.held.sheet.default);
        let keyed = shown.showing.keyed().is_none().then_some(default);
        shown.showing.set_keyed(keyed);
        self.redraw(dress);
        true
    }

    /// The keyboard is a window's again, if a card has it. Returns whether
    /// one had.
    pub fn give_keyboard_back(&mut self, dress: &Dress) -> bool {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.showing.keyed().is_some())
        else {
            return false;
        };
        shown.showing.set_keyed(None);
        self.redraw(dress);
        true
    }

    /// Whether a card that had the keyboard went without the person's answer
    /// since this was last asked: whoever asked took it back, or its time was
    /// over. The key that was to answer it is still on its way.
    pub fn take_fell(&mut self) -> bool {
        std::mem::take(&mut self.fell)
    }

    /// Whether the card has the keyboard.
    pub fn takes_keys(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.showing.keyed().is_some())
    }

    /// The card that shows, if the next key the person presses is an answer
    /// to it: it goes to whoever asked, and to no program.
    pub fn waits_for_key(&self) -> Option<Id> {
        let shown = self.shown.as_ref().filter(|shown| !shown.withdrawn)?;
        shown.held.sheet.takes_key.then_some(shown.held.id)
    }

    /// The person pressed the key `code` at `now_ns`, with Shift held if
    /// `shift` and neither Ctrl, Alt nor Super, while the card has the
    /// keyboard ([`Cards::takes_keys`]). Whatever it is, it is the card's.
    pub fn key(&mut self, dress: &Dress, now_ns: u64, code: u16, shift: bool) {
        let Some(shown) = &mut self.shown else { return };
        let Some(keyed) = shown.showing.keyed() else { return };
        let page = shown.showing.page_rows();
        let (scrolls, line) = (shown.showing.scrolls(), LINE_ROWS.min(page));
        match code {
            KEY_ENTER | KEY_KPENTER | KEY_SPACE => {
                if self.guard.key(now_ns) {
                    self.choose(dress, now_ns, keyed);
                } else if self.look(now_ns) {
                    self.redraw(dress);
                }
            }
            KEY_ESC => {
                self.give_keyboard_back(dress);
            }
            KEY_UP if scrolls => self.scroll_by(dress, -line),
            KEY_DOWN if scrolls => self.scroll_by(dress, line),
            KEY_PAGEUP => self.scroll_by(dress, -page),
            KEY_PAGEDOWN => self.scroll_by(dress, page),
            KEY_HOME => self.scroll_by(dress, f64::from(i32::MIN)),
            KEY_END => self.scroll_by(dress, f64::from(i32::MAX)),
            KEY_TAB => self.step(dress, keyed, shift),
            KEY_LEFT | KEY_UP => self.step(dress, keyed, true),
            KEY_RIGHT | KEY_DOWN => self.step(dress, keyed, false),
            _ => {}
        }
    }

    /// Moves the keyboard from `keyed` to what comes after it on the card,
    /// or before it if it goes `back`, and round at the ends.
    fn step(&mut self, dress: &Dress, keyed: Spot, back: bool) {
        let Some(shown) = &mut self.shown else { return };
        let spots = shown.showing.every_spot();
        let at = spots.iter().position(|spot| *spot == keyed).unwrap_or(0);
        let by = if back { spots.len().saturating_sub(1) } else { 1 };
        let to = spots.get((at + by) % spots.len().max(1)).copied();
        shown.showing.set_keyed(to);
        self.redraw(dress);
    }
}
