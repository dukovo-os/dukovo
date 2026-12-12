// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The passwords and answers that programs of the screen sessions ask
//! for, which authd sends sessiond to ask on the secure screen (section
//! 4.8 of the design, ADR 1123).
//!
//! A prompt waits here, in the order it came, until it is answered or
//! authd says its asker went (`done`). sessiond shows a session's first
//! prompt only while that session is the person's, unlocked and in
//! front, so that nothing of a locked desktop shows under a prompt; the
//! rest wait their turn. authd gives up a prompt after five minutes
//! itself, and says `done`.

use accounts::request::{Prompt, Prompted, Question};

use crate::sessions::Number;

/// The most prompts that wait at once: more is a program asking without
/// end, whose prompts are canceled as they come.
pub const WAITING_MOST: usize = 32;

/// A prompt that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// authd's number for it, which its answer carries.
    pub id: u64,
    /// The screen session it is asked in.
    pub session: Number,
    /// What it asks.
    pub what: What,
}

/// What a prompt asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The password of `name`, for the program `asker`, started in the
    /// app `app`, to run `shown`, or to unlock elevate when it is empty.
    Password { name: String, asker: String, app: String, shown: String },
    /// One of bundled's questions about an app's permission, for `name`.
    Choose { name: String, question: Question, text: String },
}

/// The prompts that wait.
#[derive(Debug, Default)]
pub struct Prompts {
    waiting: Vec<Asked>,
}

impl Prompts {
    /// Takes the line `prompt` of authd's prompts connection. A prompt
    /// for no one it can ask, or one too many, is answered at once: what
    /// to tell authd of it, if anything.
    pub fn heard(&mut self, prompt: Prompt) -> Option<(u64, Prompted)> {
        let asked = match prompt {
            Prompt::ScreenAsk { id, session, name, asker, app, shown } => {
                Asked { id, session, what: What::Password { name, asker, app, shown } }
            }
            Prompt::ScreenChoose { id, session, name, question, text } => {
                Asked { id, session, what: What::Choose { name, question, text } }
            }
            Prompt::Done { id } => {
                self.waiting.retain(|asked| asked.id != id);
                return None;
            }
            // A console's prompt is consoled's to ask: its asker asks
            // for itself.
            Prompt::Ask { id, .. } | Prompt::Choose { id, .. } => {
                return Some((id, Prompted::Elsewhere));
            }
        };
        if self.waiting.iter().any(|waiting| waiting.id == asked.id) {
            return None;
        }
        if self.waiting.len() >= WAITING_MOST {
            return Some((asked.id, Prompted::Cancelled));
        }
        self.waiting.push(asked);
        None
    }

    /// The prompt of session `number` to show first, if one waits.
    pub fn first_for(&self, number: Number) -> Option<&Asked> {
        self.waiting.iter().find(|asked| asked.session == number)
    }

    /// Takes prompt `id`, answered.
    pub fn take(&mut self, id: u64) -> Option<Asked> {
        let at = self.waiting.iter().position(|asked| asked.id == id)?;
        Some(self.waiting.remove(at))
    }

    /// The sessions some prompt waits for.
    pub fn sessions(&self) -> impl Iterator<Item = Number> + '_ {
        self.waiting.iter().map(|asked| asked.session)
    }

    /// Forgets every prompt: authd's prompts connection was made again,
    /// and authd tells again those that still wait.
    pub fn clear(&mut self) {
        self.waiting.clear();
    }

    /// Forgets the prompts of session `number`, which ended: authd
    /// answers their askers itself.
    pub fn ended(&mut self, number: Number) {
        self.waiting.retain(|asked| asked.session != number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: u64, session: Number) -> Prompt {
        Prompt::ScreenAsk {
            id,
            session,
            name: "ana".into(),
            asker: "elevate".into(),
            app: "terminal".into(),
            shown: "ls".into(),
        }
    }

    #[test]
    fn prompts_wait_in_order_for_their_session_until_answered_or_done() {
        let mut prompts = Prompts::default();
        assert_eq!(prompts.heard(ask(1, 40)), None);
        assert_eq!(prompts.heard(ask(2, 41)), None);
        let choose = Prompt::ScreenChoose {
            id: 3,
            session: 40,
            name: "ana".into(),
            question: Question::Grant,
            text: "Give Notes: x".into(),
        };
        assert_eq!(prompts.heard(choose), None);
        // authd telling one again changes nothing.
        assert_eq!(prompts.heard(ask(1, 40)), None);
        assert_eq!(prompts.first_for(40).map(|asked| asked.id), Some(1));
        assert_eq!(prompts.first_for(42), None);
        assert_eq!(prompts.take(1).map(|asked| asked.session), Some(40));
        assert_eq!(prompts.first_for(40).map(|asked| asked.id), Some(3));
        assert_eq!(prompts.heard(Prompt::Done { id: 3 }), None);
        assert_eq!(prompts.first_for(40), None);
        assert_eq!(prompts.first_for(41).map(|asked| asked.id), Some(2));
        prompts.ended(41);
        assert_eq!(prompts.first_for(41), None);
        assert_eq!(prompts.sessions().count(), 0);
    }

    #[test]
    fn a_consoles_prompt_and_one_too_many_are_answered_at_once() {
        let mut prompts = Prompts::default();
        let console =
            Prompt::Ask { id: 9, terminal: "pts/1".into(), name: "ana".into(), shown: "ls".into() };
        assert_eq!(prompts.heard(console), Some((9, Prompted::Elsewhere)));
        for id in 0..WAITING_MOST as u64 {
            assert_eq!(prompts.heard(ask(id, 40)), None);
        }
        let more = WAITING_MOST as u64;
        assert_eq!(prompts.heard(ask(more, 40)), Some((more, Prompted::Cancelled)));
        prompts.clear();
        assert_eq!(prompts.sessions().count(), 0);
    }
}
