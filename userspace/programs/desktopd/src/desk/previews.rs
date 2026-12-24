// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for the previews over a button and for the strip at
//! the taskbar's end: it says which windows the cards show, takes what the
//! person does on them, and asks the window server what follows.

use std::time::{Duration, Instant};

use dukui::prelude::*;
use dukui::shell::{ScreenId, ShellRequest};

use super::Desk;
use crate::previews::{Card, Open};
use crate::taskbar::Which;
use crate::views::Entry;

/// What the person does with a button's previews or the strip.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewCommand {
    /// The pointer came to a button that has windows.
    Rest(ScreenId, Which),
    /// The pointer left a button.
    Unrest,
    /// The keyboard asks for a button's previews.
    Open(ScreenId, Which),
    /// The person holds something that they drag over a button that has
    /// windows: the one comes to the front, or their previews open.
    Hold(ScreenId, Which),
    /// The pointer came onto the previews.
    PanelEnter,
    /// The pointer left them.
    PanelLeave,
    /// The pointer is on a card, or on none.
    Point(Option<Card>),
    /// The keyboard moves by so many cards.
    Step(i32),
    /// A card was pressed.
    Show(Card),
    /// Enter shows the chosen card.
    Enter,
    /// A card's close button, or the middle button on it.
    Shut(Card),
    /// Delete closes the windows of the chosen card.
    Delete,
    /// The previews are done with.
    Close,
    /// Escape closes them and goes back to the button.
    Back,
    /// A time of theirs has come.
    Due,
    /// The pointer came to the strip of a screen.
    StripEnter(ScreenId),
    /// It left the strip, or pressed it.
    StripLeave,
}

impl Desk {
    /// The previews, while they are open.
    #[must_use]
    pub fn previews(&self) -> Option<&Open> {
        self.previews.open()
    }

    /// How often previews opened.
    #[must_use]
    pub fn previews_opened(&self) -> u64 {
        self.previews.openings()
    }

    /// How often Escape left previews, and the button it went back to.
    #[must_use]
    pub fn escaped(&self) -> (u64, Option<&(ScreenId, Which)>) {
        (self.escapes, self.escaped.as_ref())
    }

    /// The windows of the button `which` on `screen`, in the order they
    /// opened.
    #[must_use]
    pub fn previewed(&self, screen: ScreenId, which: &Which) -> Vec<Entry> {
        let buttons = self.buttons(screen);
        let Some(button) = buttons.iter().find(|button| button.key == which.key) else {
            return Vec::new();
        };
        let shows =
            |id| button.windows.contains(&id) && which.window.is_none_or(|window| window == id);
        let mut entries = self.view_entries();
        entries.retain(|entry| shows(entry.id));
        entries.sort_by_key(|entry| entry.id);
        entries
    }

    /// The layout group of the window `id`, or 0.
    fn group_of(&self, id: u64) -> u32 {
        self.list.windows.iter().find(|window| window.id == id).map_or(0, |window| window.group)
    }

    /// Every window of the layout group `group`, in the order they opened.
    #[must_use]
    pub fn grouped(&self, group: u32) -> Vec<Entry> {
        let mut entries = self.view_entries();
        entries.retain(|entry| self.group_of(entry.id) == group);
        entries.sort_by_key(|entry| entry.id);
        entries
    }

    /// The cards of the previews of `which`: one for each of its windows, and
    /// one for each layout group that shows such a window.
    #[must_use]
    pub fn cards(&self, screen: ScreenId, which: &Which) -> Vec<Card> {
        let windows = self.previewed(screen, which);
        let mut groups: Vec<u32> = windows.iter().map(|w| self.group_of(w.id)).collect();
        groups.retain(|&group| group != 0);
        groups.sort_unstable();
        groups.dedup();
        let windows = windows.iter().map(|window| Card::Window(window.id));
        windows.chain(groups.into_iter().map(Card::Group)).collect()
    }

    /// The cards of the open previews.
    fn open_cards(&self) -> Vec<Card> {
        self.previews().map_or_else(Vec::new, |open| self.cards(open.screen, &open.which))
    }

    /// Opens the previews of `which` for a press, or for the keyboard.
    pub(super) fn open_previews(
        &mut self,
        screen: ScreenId,
        which: Which,
        keyboard: bool,
        cx: &mut ModelCx<Desk>,
    ) {
        let first = keyboard.then(|| self.cards(screen, &which).first().copied()).flatten();
        let requests = self.previews.open_now(screen, which, first, self.now);
        Desk::asks(requests, cx);
    }

    /// Follows the list of windows, which a card may have left.
    pub(super) fn preview_windows(&mut self, cx: &mut ModelCx<Desk>) {
        // A pinned app's button stays when its last window goes, and would
        // open previews with nothing in them.
        let resting = self.previews.resting();
        if resting.is_some_and(|(screen, which)| self.cards(screen, which).is_empty()) {
            self.previews.stop_resting();
        }
        let cards = self.open_cards();
        if self.previews().is_some() {
            let requests = self.previews.keep(&cards, self.now);
            Desk::asks(requests, cx);
        }
    }

    pub(super) fn preview_command(&mut self, command: PreviewCommand, cx: &mut ModelCx<Desk>) {
        let now = self.now;
        let requests = match command {
            PreviewCommand::Rest(screen, which) => {
                // A file may be gone by the time that the button's menu
                // opens, which docd does not say.
                self.read_recent(cx);
                self.rest(screen, which, now)
            }
            PreviewCommand::Unrest => {
                self.previews.leave_button(now);
                Vec::new()
            }
            PreviewCommand::Open(screen, which) => {
                self.open_previews(screen, which, true, cx);
                Vec::new()
            }
            PreviewCommand::Hold(screen, which) => match self.cards(screen, &which)[..] {
                [card] => self.show_card(card),
                _ => self.previews.open_held(screen, which, now),
            },
            PreviewCommand::PanelEnter => {
                self.previews.enter_panel();
                Vec::new()
            }
            PreviewCommand::PanelLeave => {
                self.previews.leave_panel(now);
                Vec::new()
            }
            PreviewCommand::Point(card) => {
                // The panel itself does not hear of a pointer on a card.
                self.previews.enter_panel();
                self.previews.choose(card, now)
            }
            PreviewCommand::Step(by) => self.step(by, now),
            PreviewCommand::Show(card) => self.show_card(card),
            PreviewCommand::Enter => match self.previews().and_then(|open| open.chosen) {
                Some(card) => self.show_card(card),
                None => Vec::new(),
            },
            PreviewCommand::Shut(card) => self.shut_card(card),
            PreviewCommand::Delete => match self.previews().and_then(|open| open.chosen) {
                Some(card) => self.shut_card(card),
                None => Vec::new(),
            },
            PreviewCommand::Close => self.previews.close(),
            PreviewCommand::Back => {
                self.escaped = self.previews().map(|open| (open.screen, open.which.clone()));
                self.escapes += 1;
                self.previews.close()
            }
            PreviewCommand::Due => {
                let mut requests = self.previews.tick(now);
                requests.extend(self.strip.tick(now));
                requests
            }
            PreviewCommand::StripEnter(screen) => {
                if self.looks_through() {
                    self.strip.enter(screen, now);
                }
                Vec::new()
            }
            PreviewCommand::StripLeave => self.strip.leave(),
        };
        Desk::asks(requests, cx);
    }

    /// The pointer came to the button `which`, which has windows. Where
    /// resting shows nothing, previews that a press opened stay for their own
    /// button, and go as the pointer leaves it for another.
    fn rest(&mut self, screen: ScreenId, which: Which, now: Instant) -> Vec<ShellRequest> {
        let previews = self.settings().previews;
        let own =
            self.previews().is_some_and(|open| (open.screen, &open.which) == (screen, &which));
        if !previews.show && !own {
            self.previews.leave_button(now);
            return Vec::new();
        }
        let wait = Duration::from_millis(previews.wait_ms.into());
        self.previews.enter_button(screen, which, now, wait)
    }

    /// Whether resting on the strip looks through the windows.
    fn looks_through(&self) -> bool {
        let bar = &self.settings().taskbar;
        bar.show_desktop && bar.look_through
    }

    /// Has what is under way follow the settings of the previews and of the
    /// strip.
    pub(super) fn follow_previews_settings(&mut self, cx: &mut ModelCx<Desk>) {
        let previews = self.settings().previews;
        let mut requests = self.previews.set_peeks(previews.peek);
        if !previews.show {
            self.previews.stop_resting();
        }
        if !self.looks_through() {
            requests.extend(self.strip.leave());
        }
        Desk::asks(requests, cx);
    }

    /// Moves the keyboard's choice `by` cards, around the end.
    fn step(&mut self, by: i32, now: Instant) -> Vec<ShellRequest> {
        let cards = self.open_cards();
        let Some(chosen) = self.previews().map(|open| open.chosen) else { return Vec::new() };
        if cards.is_empty() {
            return Vec::new();
        }
        let at = chosen.and_then(|card| cards.iter().position(|&of| of == card));
        let count = cards.len() as i32;
        let next = at.map_or(0, |at| (at as i32 + by).rem_euclid(count));
        self.previews.choose(cards.get(next as usize).copied(), now)
    }

    /// Closes the windows that `card` stands for.
    fn shut_card(&self, card: Card) -> Vec<ShellRequest> {
        match card {
            Card::Window(id) => vec![ShellRequest::Close(id)],
            Card::Group(group) => {
                self.grouped(group).iter().map(|entry| ShellRequest::Close(entry.id)).collect()
            }
        }
    }

    /// Shows what `card` stands for, and closes the previews.
    fn show_card(&mut self, card: Card) -> Vec<ShellRequest> {
        let mut requests = self.previews.close();
        requests.push(match card {
            Card::Window(id) => ShellRequest::Activate(id),
            Card::Group(group) => ShellRequest::ShowGroup(group),
        });
        requests
    }
}
