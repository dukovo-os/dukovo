// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The passwords and answers that programs of the screen sessions ask
//! for, which authd sends sessiond to ask on the secure screen (section
//! 4.8 of the design, ADR 1123), and the apps' asks to confirm that the
//! person is at the screens, which their window servers send (section
//! 4.9).
//!
//! A prompt waits here, in the order it came, until it is answered or
//! authd says its asker went (`done`). sessiond shows a session's first
//! prompt only while that session is the person's, unlocked and in
//! front, so that nothing of a locked desktop shows under a prompt; the
//! rest wait their turn. authd gives up a prompt after five minutes
//! itself, and says `done`. A session has one confirming open at most.

use std::fmt;

use accounts::request::{Prompt, Prompted, Question};

use crate::sessions::Number;

/// The most prompts that wait at once: more is a program asking without
/// end, whose prompts are canceled as they come.
pub const WAITING_MOST: usize = 32;

/// Which prompt one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// authd's, by its number, which its answer carries.
    Authd(u64),
    /// An app's confirming of the person, by its session and the window
    /// server's number for it.
    Verify(Number, u32),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Authd(id) => write!(f, "prompt {id}"),
            Key::Verify(_, id) => write!(f, "confirmation {id}"),
        }
    }
}

/// A prompt that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Which it is.
    pub id: Key,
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
    /// `name`'s password, to confirm to the app `app` that the person
    /// is at the screens, for the app's reason `words`; a yes is kept
    /// for `bundle`, if the app is one's.
    Verify { name: String, app: String, words: String, bundle: Option<String>, within_ms: u32 },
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
            Prompt::ScreenAsk { id, session, name, asker, app, shown } => Asked {
                id: Key::Authd(id),
                session,
                what: What::Password { name, asker, app, shown },
            },
            Prompt::ScreenChoose { id, session, name, question, text } => {
                Asked { id: Key::Authd(id), session, what: What::Choose { name, question, text } }
            }
            Prompt::Done { id } => {
                self.waiting.retain(|asked| asked.id != Key::Authd(id));
                return None;
            }
            // A console's prompt is consoled's to ask: its asker asks
            // for itself.
            Prompt::Ask { id, .. } | Prompt::Choose { id, .. } => {
                return Some((id, Prompted::Elsewhere));
            }
        };
        let Key::Authd(id) = asked.id else { return None };
        if self.waiting.iter().any(|waiting| waiting.id == asked.id) {
            return None;
        }
        if self.waiting.len() >= WAITING_MOST {
            return Some((id, Prompted::Cancelled));
        }
        self.waiting.push(asked);
        None
    }

    /// Takes an app's ask to confirm the person, `asked`, whose key is
    /// [`Key::Verify`]: whether it waits now. Not when another of its
    /// session waits, or too many prompts do.
    pub fn verify(&mut self, asked: Asked) -> bool {
        let Key::Verify(session, _) = asked.id else { return false };
        let open = |waiting: &Asked| matches!(waiting.id, Key::Verify(of, _) if of == session);
        if self.waiting.len() >= WAITING_MOST || self.waiting.iter().any(open) {
            return false;
        }
        self.waiting.push(asked);
        true
    }

    /// The confirming that waits for session `number`, if one does.
    pub fn verify_of(&self, number: Number) -> Option<&Asked> {
        self.waiting.iter().find(|asked| matches!(asked.id, Key::Verify(of, _) if of == number))
    }

    /// The prompt of session `number` to show first, if one waits.
    pub fn first_for(&self, number: Number) -> Option<&Asked> {
        self.waiting.iter().find(|asked| asked.session == number)
    }

    /// Takes prompt `id`, answered.
    pub fn take(&mut self, id: Key) -> Option<Asked> {
        let at = self.waiting.iter().position(|asked| asked.id == id)?;
        Some(self.waiting.remove(at))
    }

    /// The sessions some prompt waits for.
    pub fn sessions(&self) -> impl Iterator<Item = Number> + '_ {
        self.waiting.iter().map(|asked| asked.session)
    }

    /// Forgets every prompt of authd's: its prompts connection was made
    /// again, and authd tells again those that still wait.
    pub fn clear(&mut self) {
        self.waiting.retain(|asked| matches!(asked.id, Key::Verify(..)));
    }

    /// Forgets the prompts of session `number`, which ended: authd
    /// answers their askers itself, and the apps that asked to confirm
    /// the person ended with it.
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
        assert_eq!(prompts.first_for(40).map(|asked| asked.id), Some(Key::Authd(1)));
        assert_eq!(prompts.first_for(42), None);
        assert_eq!(prompts.take(Key::Authd(1)).map(|asked| asked.session), Some(40));
        assert_eq!(prompts.first_for(40).map(|asked| asked.id), Some(Key::Authd(3)));
        assert_eq!(prompts.heard(Prompt::Done { id: 3 }), None);
        assert_eq!(prompts.first_for(40), None);
        assert_eq!(prompts.first_for(41).map(|asked| asked.id), Some(Key::Authd(2)));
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

    fn verify(session: Number, id: u32) -> Asked {
        let what = What::Verify {
            name: "ana".into(),
            app: "Notes".into(),
            words: "Show the passwords".into(),
            bundle: Some("org.example.notes".into()),
            within_ms: 0,
        };
        Asked { id: Key::Verify(session, id), session, what }
    }

    #[test]
    fn a_session_confirms_one_ask_at_a_time_and_keeps_it_when_authd_comes_again() {
        let mut prompts = Prompts::default();
        assert_eq!(prompts.heard(ask(1, 40)), None);
        assert!(prompts.verify(verify(40, 1)));
        assert!(!prompts.verify(verify(40, 2)));
        assert!(prompts.verify(verify(41, 1)));
        // In the order they came: authd's first.
        assert_eq!(prompts.first_for(40).map(|asked| asked.id), Some(Key::Authd(1)));
        assert_eq!(prompts.verify_of(40).map(|asked| asked.id), Some(Key::Verify(40, 1)));
        prompts.clear();
        assert_eq!(prompts.first_for(40).map(|asked| asked.id), Some(Key::Verify(40, 1)));
        assert_eq!(prompts.take(Key::Verify(40, 1)).map(|asked| asked.session), Some(40));
        assert!(prompts.verify(verify(40, 2)));
        prompts.ended(40);
        assert_eq!(prompts.verify_of(40), None);
        assert_eq!(Key::Verify(41, 1).to_string(), "confirmation 1");
        assert_eq!(Key::Authd(8).to_string(), "prompt 8");
    }
}
