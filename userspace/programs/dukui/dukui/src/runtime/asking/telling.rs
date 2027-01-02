// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What actionsd(8) is told of held work and of marks (ADR 1045): the cards
//! to show and to take away, each mark that stands on the app's state, and
//! notes for its log.
//!
//! None of it is made before the connection takes it, so an app that no
//! client uses makes none, and a card has the words of the moment it is
//! asked for. actionsd shows a card about marks from what it was told of
//! them, and the yes it brings is to those words; so the marks of a card
//! are told before it, by the names their items have then.

use std::collections::{BTreeMap, BTreeSet};

use dukui_actions_protocol::{
    Ask, Digest, FromApp, Go, Held, Mark, Shown, Wants, frame::FRAME_MAX,
};

use super::{About, Card, Whose, Work, no};
use crate::Text;
use crate::actions::calls::OLDER_SYSTEM;
use crate::chain::{self, ClientCall};
use crate::command::{AnyCommand, uses};
use crate::ids::{Address, ModelId};
use crate::log;
use crate::runtime::Runtime;
use crate::runtime::marks::Found;

/// How many bytes of marks one message has at most, which leaves room in a
/// frame for the rest that it says. More marks than that are told in the
/// next.
const MARKS_MOST: usize = FRAME_MAX / 4 * 3;

impl Runtime {
    /// Has the service ask the person from now on, where a test answered
    /// each card at once.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn ask_the_person(&mut self) {
        self.asking.at_once = super::AtOnce(None);
    }

    /// Every mark on the app's state, for the first message to a service
    /// that has just connected, which is then told of what changes after,
    /// and asked for every card that waits.
    pub(crate) fn marks_for_hello(&mut self) -> Vec<Mark> {
        // Something plays the service, so no test answers in its place.
        #[cfg(any(test, feature = "testing"))]
        self.ask_the_person();
        // Nothing of an earlier connection goes on over this one.
        self.service_gone(true);
        let cards = std::mem::take(&mut self.asking.cards);
        let mut marks = self.marks_left(&cards);
        self.asking.cards = cards;
        // The last ones left are those that the person knows of best.
        marks.sort_by_key(|mark| std::cmp::Reverse(mark.at));
        for mark in marks.split_off(fitting(&marks)) {
            self.asking.told.remove(&mark.number);
            self.asking.marks_changed = true;
        }
        marks
    }

    /// What the service is to be told since the last call: cards asked for
    /// and withdrawn, marks left and ended, and notes for the log.
    pub(crate) fn take_for_service(&mut self) -> Vec<FromApp> {
        self.give_up_held();
        let withdrawn = std::mem::take(&mut self.asking.withdrawn);
        let mut say: Vec<FromApp> =
            withdrawn.into_iter().map(|ask| FromApp::Withdraw { ask }).collect();
        let mut cards = std::mem::take(&mut self.asking.cards);
        self.tell_marks(&cards, &mut say);
        let mut unsaid = Vec::new();
        for card in cards.iter_mut().filter(|card| card.number.is_none()) {
            self.asking.last += 1;
            let ask = self.asking.last;
            card.number = Some(ask);
            match self.held_as_told(card) {
                Ok(held) => say.push(FromApp::Ask(Ask { ask, follows: card.follows, held })),
                Err(why) => unsaid.push((ask, why)),
            }
        }
        self.asking.cards = cards;
        unsaid.into_iter().for_each(|(ask, why)| self.card_answered(ask, no(&why)));
        let (notes, more) = chain::take_notes();
        say.extend(notes.into_iter().map(FromApp::Noted));
        if more > 0 {
            log::info(format_args!(
                "{more} more refusals in the chains of clients and pages are not in the service's \
                 log"
            ));
        }
        say
    }

    /// The connection is gone: a later one is told of everything again, and
    /// is asked anew for the cards that wait.
    pub(super) fn forget_service(&mut self) {
        let asking = &mut self.asking;
        for card in &mut asking.cards {
            (card.number, card.follows) = (None, None);
        }
        asking.version = None;
        asking.withdrawn.clear();
        asking.told.clear();
        asking.ended.clear();
        asking.marks_changed = true;
    }

    /// Tells of the marks that ended and of those that were left since the
    /// last time, among them the ones that `cards` to be asked for name.
    fn tell_marks(&mut self, cards: &[Card], say: &mut Vec<FromApp>) {
        let to_ask = |card: &Card| card.number.is_none() && !card.about.met().is_empty();
        if !std::mem::take(&mut self.asking.marks_changed) && !cards.iter().any(to_ask) {
            return;
        }
        let mut left = self.marks_left(cards);
        let mut ended: Vec<u64> = std::mem::take(&mut self.asking.ended).into_iter().collect();
        while !left.is_empty() || !ended.is_empty() {
            let later = left.split_off(fitting(&left));
            say.push(FromApp::Marks { left, ended: std::mem::take(&mut ended) });
            left = later;
        }
    }

    /// The marks the service was not told of, or by another name than a card
    /// of `cards` to be asked for is to have. Those that no longer stand,
    /// nor are named by a card that waits or whose answer does, are among
    /// the ended from now on.
    fn marks_left(&mut self, cards: &[Card]) -> Vec<Mark> {
        let number = |found: &Found| found.mark.known_by();
        let answered = self.asking.answered.iter().map(|(card, _)| card);
        let on_cards = cards.iter().chain(answered).flat_map(|card| card.about.met());
        let mut standing: BTreeSet<u64> = on_cards.filter_map(number).collect();
        let to_ask = cards.iter().filter(|card| card.number.is_none());
        let mut left: Vec<Found> = to_ask.flat_map(|card| card.about.met()).cloned().collect();
        let told = &self.asking.told;
        self.each_mark(&mut |on, mark| {
            if let Some(number) = mark.known_by()
                && standing.insert(number)
                && !told.contains_key(&number)
            {
                left.push(Found::new(on, mark));
            }
        });
        for mark in &self.asking.saved {
            if let Some(number) = mark.known_by()
                && standing.insert(number)
                && !self.asking.told.contains_key(&number)
            {
                left.push(Found::new(None, mark));
            }
        }
        let asking = &mut self.asking;
        let ended = asking.told.extract_if(.., |number, _| !standing.contains(number));
        asking.ended.extend(ended.map(|(number, _)| number));
        let mut marks = Vec::new();
        for found in left {
            let item = self.item_name(&found);
            let Some(mark) = found.mark.told(item) else { continue };
            let before = self.asking.told.insert(mark.number, mark.item.clone());
            if before.as_ref() != Some(&mark.item) {
                marks.push(mark);
            }
        }
        marks
    }

    /// The name of what the mark `found` is on: that of the item, or as the
    /// service was told it when the item is gone, or the app's.
    fn item_name(&mut self, found: &Found) -> String {
        let name = found.on.as_ref().and_then(|(model, key)| self.key_name(*model, key));
        let asking = &self.asking;
        let told = || asking.told.get(&found.mark.known_by()?).cloned();
        chain::fit(&name.or_else(told).unwrap_or_else(|| asking.app_name.clone()))
    }

    /// The digest of a yes to a card about marks, by the names their items
    /// have now.
    pub(super) fn digest_of(&mut self, about: &About) -> Digest {
        let mut named = BTreeMap::new();
        for found in about.met() {
            if let Some(number) = found.mark.known_by() {
                named.insert(number, self.item_name(found));
            }
        }
        let marks = named.iter().map(|(number, item)| (*number, item.as_str()));
        let address = match about {
            About::Marked { address, .. } => address.as_deref(),
            About::Command { .. } | About::Link { .. } => None,
        };
        Digest::of_marks(address, marks)
    }

    /// What the service is told that `card` is for, with the words it has
    /// now, or why no card can say it.
    fn held_as_told(&mut self, card: &Card) -> Result<Held, String> {
        let version = self.version_spoken();
        if let About::Command { whose: Whose::Page { .. }, .. }
        | About::Link { whose: Whose::Page { .. }, .. } = &card.about
            && !Held::asks_for_pages(version)
        {
            return Err(OLDER_SYSTEM.to_owned());
        }
        match &card.about {
            About::Command { whose, action, .. } => {
                let Some(Work::Command(item)) = card.works.first() else {
                    return Err("Nothing waits for it.".to_owned());
                };
                let shown = self.shown(item.to, &*item.command).map_err(|why| why.in_english())?;
                // The service asks by the action's class, or not at all.
                if !shown.is_asked_whole(version, Go::Run) {
                    return Err(OLDER_SYSTEM.to_owned());
                }
                if !shown.acts.is_empty() {
                    // The yes to this card brings no serial back.
                    return Err("Only the call itself has the desktop do something.".to_owned());
                }
                let action = (*action).to_owned();
                Ok(match whose.clone() {
                    Whose::Call(ClientCall { client, call, .. }) => {
                        Held::Command { client, call, action, shown }
                    }
                    Whose::Page { site, began } => {
                        Held::PageCommand { site, began: began.to_owned(), action, shown }
                    }
                })
            }
            About::Link { whose, address } => {
                let address = address.clone();
                Ok(match whose.clone() {
                    Whose::Call(ClientCall { client, call, .. }) => {
                        Held::Link { client, call, address }
                    }
                    Whose::Page { site, .. } => Held::PageLink { site, address },
                })
            }
            About::Marked { identifier, address, met, .. } => {
                let wants = wants(identifier)
                    .ok_or_else(|| format!("No card says what {identifier} is for."))?;
                let mut marks: Vec<u64> =
                    met.iter().filter_map(|found| found.mark.known_by()).collect();
                marks.sort_unstable();
                Ok(Held::Marked { wants, address: address.clone(), marks })
            }
        }
    }

    /// What a card is to say of `command`, which `to` would run.
    pub(super) fn shown(&mut self, to: Address, command: &dyn AnyCommand) -> Result<Shown, Text> {
        #[cfg(test)]
        if let Some(words) = &self.asking.words {
            return Ok((words.shown)(command));
        }
        self.card_of(to, command)
    }

    fn key_name(&mut self, model: ModelId, key: &str) -> Option<String> {
        #[cfg(test)]
        if let Some(words) = &self.asking.words {
            return (words.name)(key);
        }
        self.name_of_key(model, key)
    }
}

/// How many of `marks`, from the first on, fit one message: one at least,
/// for the texts of a mark have limits of their own.
fn fitting(marks: &[Mark]) -> usize {
    let mut room = MARKS_MOST;
    let fits = marks.iter().take_while(|mark| {
        let long = serde_json::to_vec(mark).map_or(usize::MAX, |json| json.len() + 1);
        let left = room.checked_sub(long);
        room = left.unwrap_or(0);
        left.is_some()
    });
    fits.count().max(1).min(marks.len())
}

/// What work that uses `identifier` would do with what the marks are on. A
/// chain is held back from no other identifiers than these.
fn wants(identifier: &str) -> Option<Wants> {
    Some(match identifier {
        uses::NETWORK_OUTBOUND | uses::NETWORK_LOCAL | uses::MAIL_SEND | uses::MESSAGES_SEND => {
            Wants::Send
        }
        uses::LINK_OPEN => Wants::Open,
        uses::SHARE => Wants::Share,
        uses::PRINT => Wants::Print,
        uses::DEVICE_CAMERA => Wants::Camera,
        uses::DEVICE_MICROPHONE => Wants::Microphone,
        uses::LOCATION => Wants::Location,
        uses::SCREEN_CAPTURE => Wants::Screen,
        uses::SYSTEM_ELEVATE => Wants::Elevate,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::wants;
    use crate::command::uses;

    #[test]
    fn a_card_says_what_each_guarded_identifier_does() {
        for identifier in uses::SENDING.iter().chain(&uses::ALWAYS_ASKED) {
            assert!(wants(identifier).is_some(), "{identifier}");
        }
    }
}
