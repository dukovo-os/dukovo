// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The previews over a button of the taskbar: when they open and close,
//! which card is chosen, when its window is peeked at, and where each card
//! lies. The strip at the taskbar's end rests in the same way before the
//! windows of a screen are looked through.
//!
//! Every time is told by the caller, so that a test has a clock of its own.
//! What the window server is to be asked comes back from each call.

use std::time::{Duration, Instant};

use dukui::layout::{Point, Rect, Size};
use dukui::shell::{ScreenId, ShellRequest};
use settings_file::desktop::PreviewSize;

use crate::taskbar::Which;

/// How long after the pointer left the button and the previews they close.
pub const LINGER: Duration = Duration::from_millis(300);

/// How long a preview is chosen before its window is peeked at, and how long
/// the pointer rests on the strip before the windows are looked through.
pub const PEEK_AFTER: Duration = Duration::from_millis(500);

/// The most cards side by side: more are a list.
pub const CARDS_MOST: usize = 12;

/// The room between the panel's edge and its cards, its line with it.
pub const PADDING: f64 = 9.0;

/// The room between two cards.
pub const BETWEEN: f64 = 8.0;

/// The room of a card beside its picture's box, and over and under it: its
/// line, its padding and the title.
pub const AROUND_PICTURE: Size = Size::new(14.0, 39.0);

/// A card's picture box, with its line, at each of the sizes that
/// `previews.size` has.
#[must_use]
pub fn picture_box(size: PreviewSize) -> Size {
    match size {
        PreviewSize::Small => Size::new(122.0, 78.0),
        PreviewSize::Medium => Size::new(162.0, 104.0),
        PreviewSize::Large => Size::new(243.0, 156.0),
    }
}

/// A card at `size`.
#[must_use]
pub fn card_size(size: PreviewSize) -> Size {
    let picture = picture_box(size);
    Size::new(picture.width + AROUND_PICTURE.width, picture.height + AROUND_PICTURE.height)
}

/// A row of the list.
pub const ROW: f64 = 27.0;

/// How wide the list is.
pub const LIST_WIDE: f64 = 248.0;

/// The room between the list's edge and its rows.
pub const LIST_PADDING: f64 = 5.0;

/// What a card or row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    /// One window.
    Window(u64),
    /// All windows of a layout group, by its number.
    Group(u32),
}

/// The previews while they are open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// The screen of the taskbar.
    pub screen: ScreenId,
    /// The button whose windows show.
    pub which: Which,
    /// The card that the pointer or the keyboard is on.
    pub chosen: Option<Card>,
    /// The keyboard opened them, and has it.
    pub keyboard: bool,
    on_button: bool,
    on_panel: bool,
    closes: Option<Instant>,
    peek: Option<(u64, Instant)>,
    peeking: Option<u64>,
}

/// How long previews stay that opened for something the person drags: the
/// desktop does not hear where the pointer goes meanwhile.
const HELD: Duration = Duration::from_secs(5);

/// The previews of one desktop.
#[derive(Debug, Default)]
pub struct Previews {
    resting: Option<(ScreenId, Which, Instant)>,
    open: Option<Open>,
    openings: u64,
    /// Whether no window is peeked at (`previews.peek`).
    no_peeks: bool,
}

impl Previews {
    /// The previews, while they are open.
    #[must_use]
    pub fn open(&self) -> Option<&Open> {
        self.open.as_ref()
    }

    /// How often they went from closed to open.
    #[must_use]
    pub fn openings(&self) -> u64 {
        self.openings
    }

    /// Has windows be peeked at or not. A peek that is under way ends.
    pub fn set_peeks(&mut self, peeks: bool) -> Vec<ShellRequest> {
        self.no_peeks = !peeks;
        let Some(open) = self.open.as_mut().filter(|_| !peeks) else { return Vec::new() };
        open.peek = None;
        open.peeking.take().map(|id| ShellRequest::Peek(id, false)).into_iter().collect()
    }

    /// The pointer came to the button `which`, which has windows. Open
    /// previews change to it at once; closed ones open after `rest`.
    pub fn enter_button(
        &mut self,
        screen: ScreenId,
        which: Which,
        now: Instant,
        rest: Duration,
    ) -> Vec<ShellRequest> {
        let Some(open) = &mut self.open else {
            self.resting = Some((screen, which, now + rest));
            return Vec::new();
        };
        open.on_button = true;
        open.closes = None;
        if (open.screen, &open.which) == (screen, &which) {
            return Vec::new();
        }
        if open.screen != screen {
            // The panel of the other screen's taskbar closes, and this one's
            // has to open its own, which the pointer is not on yet.
            self.openings += 1;
            (open.keyboard, open.on_panel) = (false, false);
        }
        (open.screen, open.which, open.chosen, open.peek) = (screen, which, None, None);
        open.peeking.take().map(|id| ShellRequest::Peek(id, false)).into_iter().collect()
    }

    /// The button whose previews open once the pointer has rested on it.
    #[must_use]
    pub fn resting(&self) -> Option<(ScreenId, &Which)> {
        self.resting.as_ref().map(|(screen, which, _)| (*screen, which))
    }

    /// The button that the pointer rests on has no window left.
    pub fn stop_resting(&mut self) {
        self.resting = None;
    }

    /// The pointer left the button it was on.
    pub fn leave_button(&mut self, now: Instant) {
        self.resting = None;
        if let Some(open) = &mut self.open {
            open.on_button = false;
            Self::linger(open, now);
        }
    }

    /// The pointer came onto the panel.
    pub fn enter_panel(&mut self) {
        if let Some(open) = &mut self.open {
            open.on_panel = true;
            open.closes = None;
        }
    }

    /// The pointer left the panel.
    pub fn leave_panel(&mut self, now: Instant) {
        if let Some(open) = &mut self.open {
            open.on_panel = false;
            Self::linger(open, now);
        }
    }

    fn linger(open: &mut Open, now: Instant) {
        if !open.on_button && !open.on_panel {
            open.closes = Some(now + LINGER);
        }
    }

    /// Opens the previews of `which` without a rest, for a press or for the
    /// keyboard, which chooses `first`.
    pub fn open_now(
        &mut self,
        screen: ScreenId,
        which: Which,
        first: Option<Card>,
        now: Instant,
    ) -> Vec<ShellRequest> {
        self.resting = None;
        let requests = self.close();
        self.show(screen, which);
        let Some(open) = &mut self.open else { return requests };
        open.keyboard = first.is_some();
        // The press that opened them came from the button.
        open.on_button = first.is_none();
        requests.into_iter().chain(self.choose(first, now)).collect()
    }

    /// Opens the previews of `which` under something that the person drags,
    /// for a while.
    pub fn open_held(&mut self, screen: ScreenId, which: Which, now: Instant) -> Vec<ShellRequest> {
        let requests = self.open_now(screen, which, None, now);
        if let Some(open) = &mut self.open {
            open.on_button = false;
            open.closes = Some(now + HELD);
        }
        requests
    }

    fn show(&mut self, screen: ScreenId, which: Which) {
        self.openings += 1;
        self.open = Some(Open {
            screen,
            which,
            chosen: None,
            keyboard: false,
            on_button: true,
            on_panel: false,
            closes: None,
            peek: None,
            peeking: None,
        });
    }

    /// The pointer or the keyboard moved to `card`, or off every card.
    pub fn choose(&mut self, card: Option<Card>, now: Instant) -> Vec<ShellRequest> {
        let Some(open) = self.open.as_mut().filter(|open| open.chosen != card) else {
            return Vec::new();
        };
        open.chosen = card;
        open.peek = match card {
            Some(Card::Window(id)) if !self.no_peeks => Some((id, now + PEEK_AFTER)),
            _ => None,
        };
        open.peeking.take().map(|id| ShellRequest::Peek(id, false)).into_iter().collect()
    }

    /// Closes them, if they are open or about to be.
    pub fn close(&mut self) -> Vec<ShellRequest> {
        self.resting = None;
        let peeking = self.open.take().and_then(|open| open.peeking);
        peeking.map(|id| ShellRequest::Peek(id, false)).into_iter().collect()
    }

    /// The windows changed: the previews show `cards` now.
    pub fn keep(&mut self, cards: &[Card], now: Instant) -> Vec<ShellRequest> {
        if cards.is_empty() {
            return self.close();
        }
        let Some(open) = &self.open else { return Vec::new() };
        match open.chosen {
            Some(chosen) if !cards.contains(&chosen) => {
                let next = open.keyboard.then(|| cards[0]);
                self.choose(next, now)
            }
            _ => Vec::new(),
        }
    }

    /// Does what is due at `now`.
    pub fn tick(&mut self, now: Instant) -> Vec<ShellRequest> {
        if let Some((screen, which, until)) = self.resting.take() {
            if until <= now {
                self.show(screen, which);
            } else {
                self.resting = Some((screen, which, until));
            }
        }
        let Some(open) = &mut self.open else { return Vec::new() };
        if open.closes.is_some_and(|at| at <= now) {
            return self.close();
        }
        match open.peek {
            Some((id, at)) if at <= now => {
                open.peek = None;
                open.peeking = Some(id);
                vec![ShellRequest::Peek(id, true)]
            }
            _ => Vec::new(),
        }
    }

    /// When [`Previews::tick`] next has something to do.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        let resting = self.resting.as_ref().map(|(_, _, until)| *until);
        let open = self.open.as_ref();
        let closes = open.and_then(|open| open.closes);
        let peek = open.and_then(|open| open.peek.map(|(_, at)| at));
        [resting, closes, peek].into_iter().flatten().min()
    }
}

/// The strip at the end of a taskbar, which looks through the windows of
/// its screen once the pointer has rested on it.
#[derive(Debug, Default)]
pub struct Strip {
    resting: Option<(ScreenId, Instant)>,
    looking: Option<ScreenId>,
}

impl Strip {
    /// The pointer came to the strip of `screen`.
    pub fn enter(&mut self, screen: ScreenId, now: Instant) {
        self.resting = Some((screen, now + PEEK_AFTER));
    }

    /// The pointer left the strip, or pressed it.
    pub fn leave(&mut self) -> Vec<ShellRequest> {
        self.resting = None;
        let looking = self.looking.take();
        looking.map(|screen| ShellRequest::LookThrough(screen, false)).into_iter().collect()
    }

    /// Does what is due at `now`.
    pub fn tick(&mut self, now: Instant) -> Vec<ShellRequest> {
        match self.resting {
            Some((screen, until)) if until <= now => {
                self.resting = None;
                self.looking = Some(screen);
                vec![ShellRequest::LookThrough(screen, true)]
            }
            _ => Vec::new(),
        }
    }

    /// When [`Strip::tick`] next has something to do.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        self.resting.map(|(_, until)| until)
    }
}

/// Where the cards or rows of the previews lie.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrangement {
    /// They are a list of titles, not cards.
    pub list: bool,
    /// The panel's size.
    pub size: Size,
    /// The place of each card that shows, by its place among all.
    pub places: Vec<(usize, Rect)>,
}

/// The first row of a list that shows `shown` rows from `first`, moved as
/// little as it takes for the row `chosen` to be among them.
#[must_use]
pub fn scrolled_to(first: usize, chosen: usize, shown: usize) -> usize {
    first.min(chosen).max((chosen + 1).saturating_sub(shown))
}

/// Arranges `count` cards of the size `card` on a screen with `room` beside
/// its taskbar. A list longer than the screen shows its rows from `first`, or
/// as near it as there are rows to fill the list.
#[must_use]
pub fn arrange(count: usize, first: usize, room: Size, card: Size) -> Arrangement {
    let across = count as f64;
    let width = 2.0 * PADDING + across * card.width + (across - 1.0).max(0.0) * BETWEEN;
    if count <= CARDS_MOST && width <= room.width {
        let place = |at: usize| {
            let left = PADDING + at as f64 * (card.width + BETWEEN);
            (at, Rect::new(Point::new(left, PADDING), card))
        };
        let size = Size::new(width, 2.0 * PADDING + card.height);
        return Arrangement { list: false, size, places: (0..count).map(place).collect() };
    }
    let fits = ((room.height - 2.0 * LIST_PADDING) / ROW).max(1.0) as usize;
    let shown = count.min(fits);
    let first = first.min(count - shown);
    let place = |row: usize| {
        let corner = Point::new(LIST_PADDING, LIST_PADDING + row as f64 * ROW);
        (first + row, Rect::new(corner, Size::new(LIST_WIDE - 2.0 * LIST_PADDING, ROW)))
    };
    let size = Size::new(LIST_WIDE, 2.0 * LIST_PADDING + shown as f64 * ROW);
    Arrangement { list: true, size, places: (0..shown).map(place).collect() }
}

/// How far the panel stays from the ends of the taskbar.
pub const BESIDE: f64 = 8.0;

/// How far from the start of a taskbar that is `long` a panel starts which
/// takes `length` of it and is centered on `center`, but for the room at
/// both ends.
#[must_use]
pub fn start_of(center: f64, length: f64, long: f64) -> f64 {
    (center - length / 2.0).clamp(BESIDE, (long - length - BESIDE).max(BESIDE))
}

#[cfg(test)]
mod tests;
