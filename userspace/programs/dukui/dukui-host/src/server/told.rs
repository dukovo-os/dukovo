// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What waits until the app hears it.
//!
//! An app that is busy for long hears how things are once it listens again,
//! and not each way they were: the pointer moved on, a window was dragged
//! larger, a key is held. What the person did is all there: each press, each
//! key and each turn of the wheel.

use dukui_platform::{DragEvent, Event, PointerKind};

/// The events the app has not taken, in their order.
#[derive(Debug, Default)]
pub(super) struct Told(Vec<Event>);

impl Told {
    pub(super) fn push(&mut self, event: Event) {
        let last = self.0.last_mut().filter(|last| goes_on(&event, last));
        // What is there keeps its place: a window's size comes before the
        // keyboard does.
        match last {
            Some(last) => *last = event,
            None => match self.0.iter_mut().find(|told| replaces(&event, told)) {
                Some(told) => *told = event,
                None => self.0.push(event),
            },
        }
    }

    pub(super) fn extend(&mut self, events: impl IntoIterator<Item = Event>) {
        events.into_iter().for_each(|event| self.push(event));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.0)
    }
}

/// Whether `event` says anew what `told` did, whatever came between them.
fn replaces(event: &Event, told: &Event) -> bool {
    match (event, told) {
        (Event::Configure { window, .. }, Event::Configure { window: of, .. })
        | (Event::Timing { window, .. }, Event::Timing { window: of, .. })
        | (Event::Placed { window, .. }, Event::Placed { window: of, .. })
        | (Event::TreeWanted { window, .. }, Event::TreeWanted { window: of, .. }) => window == of,
        (Event::Look(_), Event::Look(_))
        | (Event::KeyPrints(_), Event::KeyPrints(_))
        | (Event::Clipboard(_), Event::Clipboard(_)) => true,
        _ => false,
    }
}

/// Whether nothing is lost when `event` is told in the place of `last`,
/// which came right before it: a move of the pointer after another, and one
/// more repeat of a key that is held.
fn goes_on(event: &Event, last: &Event) -> bool {
    match (event, last) {
        (Event::Pointer(event), Event::Pointer(last)) => {
            let moves = (event.kind, last.kind) == (PointerKind::Move, PointerKind::Move);
            moves && event.window == last.window
        }
        (Event::Key(event), Event::Key(last)) => {
            let same = (event.window, event.code) == (last.window, last.code);
            event.repeat && last.repeat && same
        }
        (
            Event::Drag { window, event: DragEvent::Motion { .. } },
            Event::Drag { window: of, event: DragEvent::Motion { .. } },
        ) => window == of,
        _ => false,
    }
}
