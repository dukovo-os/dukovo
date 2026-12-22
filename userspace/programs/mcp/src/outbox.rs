// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What waits for a client to take it: messages as the lines they go out
//! as, in their order, counted in number and in bytes. A list's page may
//! be a thousand times a notice's length, so neither count alone says how
//! much a client that does not read makes the server hold.

use std::collections::VecDeque;

use crate::connection::{Key, QUEUE_BYTES, QUEUE_MAX};
use crate::subscribe::Change;

/// What a waiting message is, where a later one takes its place or makes
/// it needless.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Tag {
    /// The progress of an open request.
    Progress(Key),
    /// The notice of a change, for a subscription or, with none, for a
    /// legacy client.
    Changed(Option<Key>, Change),
    /// The state of a task, by its ID, for a subscription.
    Task(Key, String),
}

/// The messages that wait.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    lines: VecDeque<(Option<Tag>, String)>,
    bytes: usize,
}

impl Outbox {
    /// How many wait.
    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }

    /// The bytes of all of them.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether as much waits as may before the client's next request is
    /// read.
    pub(crate) fn is_full(&self) -> bool {
        self.lines.len() >= QUEUE_MAX || self.bytes >= QUEUE_BYTES
    }

    /// Whether the message `tag` waits.
    pub(crate) fn holds(&self, tag: &Tag) -> bool {
        self.lines.iter().any(|(waiting, _)| waiting.as_ref() == Some(tag))
    }

    /// Puts `line` last.
    pub(crate) fn push(&mut self, tag: Option<Tag>, line: String) {
        self.bytes += line.len();
        self.lines.push_back((tag, line));
    }

    /// Takes the first.
    pub(crate) fn pop(&mut self) -> Option<String> {
        let (_, line) = self.lines.pop_front()?;
        self.bytes -= line.len();
        Some(line)
    }

    /// Takes out the messages whose tag is one `needless` names.
    pub(crate) fn withdraw(&mut self, needless: impl Fn(&Tag) -> bool) {
        self.lines.retain(|(tag, line)| {
            let goes = tag.as_ref().is_some_and(&needless);
            if goes {
                self.bytes -= line.len();
            }
            !goes
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_full_at_its_most_messages_or_its_most_bytes() {
        let mut out = Outbox::default();
        for _ in 1..QUEUE_MAX {
            out.push(None, "x".into());
        }
        assert!(!out.is_full());
        out.push(None, "x".into());
        assert!(out.is_full());

        let mut out = Outbox::default();
        out.push(None, "x".repeat(QUEUE_BYTES - 1));
        assert!(!out.is_full());
        out.push(Some(Tag::Changed(None, Change::Tools)), "x".into());
        assert!(out.is_full());
        out.withdraw(|tag| *tag == Tag::Changed(None, Change::Tools));
        assert_eq!((out.len(), out.bytes()), (1, QUEUE_BYTES - 1));
        out.pop();
        assert_eq!((out.len(), out.bytes()), (0, 0));
    }
}
