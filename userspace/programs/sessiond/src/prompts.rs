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
//!
//! Before a password prompt of an app's shows, the session's window server
//! is asked what the app is called and which AI client may be behind the
//! ask, for a second at the most ([`Naming`]).

use std::fmt;

use accounts::request::{PlanWords, Prompt, Prompted, Question};
use display::screen_link::Behind;
use file_work::allow::Running;
use session_screens::view::Leaving;

use crate::drive_key::Drive;
use crate::sessions::Number;

/// The most prompts that wait at once: more is a program asking without
/// end, whose prompts are canceled as they come.
pub const WAITING_MOST: usize = 32;

/// How long a prompt waits for its session's window server to name its
/// app, in nanoseconds, before it shows without: the window server only
/// asks actionsd, which answers at once when it runs well.
pub const NAMED_WITHIN: u64 = 1_000_000_000;

/// Which prompt one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// authd's, by its number, which its answer carries.
    Authd(u64),
    /// An app's confirming of the person, by its session and the window
    /// server's number for it.
    Verify(Number, u32),
    /// The question about the work that is running in a session, whose
    /// person leaves it ([`crate::unfinished`]).
    Unfinished(Number),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Authd(id) => write!(f, "prompt {id}"),
            Key::Verify(_, id) => write!(f, "confirmation {id}"),
            Key::Unfinished(_) => f.write_str("the question about running work"),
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

impl Asked {
    /// Whether an answer lets a program do something, so that the person
    /// has to know that the system asks.
    pub fn is_trusted(&self) -> bool {
        !matches!(self.what, What::Unfinished { .. })
    }
}

/// What a prompt asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The password of `name`, for the program `asker`, started in the
    /// app `app` and in the run of the app of the bundle `bundle`, to run
    /// `shown`, or to unlock elevate when it is empty. `named` is what the
    /// window server said of the bundle, on the prompt as it shows.
    Password {
        name: String,
        asker: String,
        app: String,
        bundle: String,
        shown: String,
        named: Option<Named>,
        by_key: bool,
    },
    /// The password of `name`, to have `work` done with files as root (ADR
    /// 1222); `again` when the one they typed before was wrong.
    Files { name: String, again: bool, work: PlanWords, by_key: bool },
    /// What opens a locked drive (ADR 1223).
    Drive(Drive),
    /// One of bundled's questions about an app's permission, for `name`.
    Choose { name: String, question: Question, text: String },
    /// `name`'s password, to confirm to the app `app` that the person
    /// is at the screens, for the app's reason `words`; a yes is kept
    /// for `bundle`, if the app is one's.
    Verify { name: String, app: String, words: String, bundle: Option<String>, within_ms: u32 },
    /// Whether to leave the session, as `leaving` says, while work is
    /// `running`.
    Unfinished { running: Running, leaving: Leaving },
}

/// What a window server said of the app a prompt is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// What the app is called.
    pub app: String,
    /// The AI client that may be behind the ask, if one may.
    pub client: Option<Behind>,
}

/// What is to happen with a prompt that is about to show.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The window server is to be asked, by this number, and the prompt
    /// waits.
    Ask(u32),
    /// The prompt waits for the answer.
    Wait,
    /// The prompt shows, with what was said, if anything was.
    Show(Option<Named>),
}

/// The one question to a window server that a prompt waits for.
#[derive(Debug)]
struct Asking {
    prompt: u64,
    session: Number,
    serial: u32,
    until: u64,
    said: Option<Named>,
}

/// The wait of the prompt that is about to show for its window server's
/// words.
#[derive(Debug, Default)]
pub struct Naming {
    serial: u32,
    asked: Option<Asking>,
}

impl Naming {
    /// Prompt `prompt` of session `session` is about to show, at `now`. Its
    /// window server is asked once, and again only after [`Naming::forget`]
    /// or a prompt that showed, so that the words are fresh.
    pub fn step(&mut self, prompt: u64, session: Number, now: u64) -> Step {
        match &self.asked {
            Some(asked) if asked.prompt == prompt => {
                if asked.said.is_none() && now < asked.until {
                    return Step::Wait;
                }
                Step::Show(self.asked.take().and_then(|asked| asked.said))
            }
            _ => {
                self.serial = self.serial.wrapping_add(1);
                let (serial, until) = (self.serial, now.saturating_add(NAMED_WITHIN));
                self.asked = Some(Asking { prompt, session, serial, until, said: None });
                Step::Ask(serial)
            }
        }
    }

    /// Session `session`'s window server answered the question `serial`.
    /// Whether a prompt waited for it: an answer of another session, of
    /// another number or too late changes nothing.
    pub fn answer(&mut self, session: Number, serial: u32, said: Named, now: u64) -> bool {
        let waits = self.asked.as_mut().filter(|asked| {
            (asked.session, asked.serial) == (session, serial) && now < asked.until
        });
        let Some(asked) = waits.filter(|asked| asked.said.is_none()) else { return false };
        asked.said = Some(said);
        true
    }

    /// No prompt is about to show: what was asked is dropped.
    pub fn forget(&mut self) {
        self.asked = None;
    }

    /// When the prompt that waits shows without an answer.
    pub fn due(&self) -> Option<u64> {
        self.asked.as_ref().filter(|asked| asked.said.is_none()).map(|asked| asked.until)
    }
}

/// The prompts that wait.
#[derive(Debug, Default)]
pub struct Prompts {
    waiting: Vec<Asked>,
    /// The prompt, told next, that a security key or card answers too.
    by_key: Option<u64>,
}

impl Prompts {
    /// Takes the line `prompt` of authd's prompts connection. A prompt
    /// for no one it can ask, or one too many, is answered at once: what
    /// to tell authd of it, if anything.
    pub fn heard(&mut self, prompt: Prompt) -> Option<(u64, Prompted)> {
        let by_key = self.by_key.take();
        let asked = match prompt {
            Prompt::Key { id } => {
                self.by_key = Some(id);
                return None;
            }
            Prompt::ScreenAsk { id, session, name, asker, app, bundle, shown } => Asked {
                id: Key::Authd(id),
                session,
                what: What::Password {
                    name,
                    asker,
                    app,
                    bundle,
                    shown,
                    named: None,
                    by_key: by_key == Some(id),
                },
            },
            Prompt::ScreenPlan { id, session, name, again, work } => {
                let by_key = by_key == Some(id);
                Asked {
                    id: Key::Authd(id),
                    session,
                    what: What::Files { name, again, work, by_key },
                }
            }
            Prompt::ScreenDrive { id, session, name, again, lock, keeps, drive, about } => {
                let drive = Drive { person: name, again, lock, keeps, name: drive, about };
                Asked { id: Key::Authd(id), session, what: What::Drive(drive) }
            }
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

    /// The person of session `number` leaves it, as `leaving` says, while
    /// work is `running`: they are asked about it, once, and before anything
    /// that a program of theirs asks.
    pub fn unfinished(&mut self, number: Number, running: Running, leaving: Leaving) {
        self.take(Key::Unfinished(number));
        let what = What::Unfinished { running, leaving };
        self.waiting.insert(0, Asked { id: Key::Unfinished(number), session: number, what });
    }

    /// The work in session `number` stands as `now` says. The question about
    /// it, if one waits.
    pub fn runs_on(&mut self, number: Number, now: Running) -> Option<&Asked> {
        let id = Key::Unfinished(number);
        let asked = self.waiting.iter_mut().find(|asked| asked.id == id)?;
        if let What::Unfinished { running, .. } = &mut asked.what {
            *running = now;
        }
        Some(asked)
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

    /// The sessions that a prompt waits for which the secure key may have to
    /// bring: each but the question about running work, which gives nothing
    /// away.
    pub fn sessions(&self) -> impl Iterator<Item = Number> + '_ {
        self.waiting.iter().filter(|asked| asked.is_trusted()).map(|asked| asked.session)
    }

    /// Forgets every prompt of authd's: its prompts connection was made
    /// again, and authd tells again those that still wait.
    pub fn clear(&mut self) {
        self.waiting.retain(|asked| !matches!(asked.id, Key::Authd(_)));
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
            bundle: String::new(),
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
    fn a_key_answers_the_prompt_it_was_told_for_alone() {
        let by_key = |prompts: &Prompts| match &prompts.first_for(40).unwrap().what {
            What::Password { by_key, .. } => *by_key,
            what => panic!("{what:?}"),
        };
        let mut prompts = Prompts::default();
        for (key, asked, offered) in [(1, 1, true), (3, 2, false)] {
            assert_eq!(prompts.heard(Prompt::Key { id: key }), None);
            assert_eq!(prompts.heard(ask(asked, 40)), None);
            assert_eq!(by_key(&prompts), offered);
            prompts.ended(40);
        }
        assert_eq!(prompts.heard(ask(3, 40)), None);
        assert!(!by_key(&prompts), "one prompt came between");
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

    fn disks() -> Named {
        Named { app: "disks".into(), client: None }
    }

    #[test]
    fn a_prompt_waits_a_second_at_the_most_for_its_apps_name() {
        let mut naming = Naming::default();
        assert_eq!(naming.due(), None);
        assert_eq!(naming.step(7, 40, 10), Step::Ask(1));
        assert_eq!(naming.due(), Some(10 + NAMED_WITHIN));
        assert_eq!(naming.step(7, 40, 9 + NAMED_WITHIN), Step::Wait);
        assert_eq!(naming.step(7, 40, 10 + NAMED_WITHIN), Step::Show(None));
        assert_eq!(naming.due(), None);
        // A later answer is dropped.
        assert!(!naming.answer(40, 1, disks(), 11 + NAMED_WITHIN));
    }

    #[test]
    fn a_prompt_shows_with_the_answer_to_its_own_question_alone() {
        let mut naming = Naming::default();
        assert_eq!(naming.step(7, 40, 0), Step::Ask(1));
        assert!(!naming.answer(41, 1, disks(), 1), "another session");
        assert!(!naming.answer(40, 2, disks(), 1), "another number");
        assert!(!naming.answer(40, 1, disks(), NAMED_WITHIN), "too late");
        assert_eq!(naming.step(7, 40, 1), Step::Wait);
        assert!(naming.answer(40, 1, disks(), 1));
        assert_eq!(naming.due(), None);
        let other = Named { app: "other".into(), client: None };
        assert!(!naming.answer(40, 1, other, 1), "answered already");
        assert_eq!(naming.step(7, 40, 2), Step::Show(Some(disks())));
    }

    #[test]
    fn a_prompt_that_did_not_show_is_asked_about_again() {
        let mut naming = Naming::default();
        assert_eq!(naming.step(7, 40, 0), Step::Ask(1));
        naming.forget();
        assert_eq!(naming.due(), None);
        assert!(!naming.answer(40, 1, disks(), 1));
        assert_eq!(naming.step(7, 40, 2), Step::Ask(2));
        // Another prompt comes first: the question of the one before is
        // answered for no one.
        assert_eq!(naming.step(8, 40, 3), Step::Ask(3));
        assert!(!naming.answer(40, 2, disks(), 4));
    }

    #[test]
    fn the_question_about_running_work_is_one_and_keeps_up_with_it() {
        let mut prompts = Prompts::default();
        let copying = |count| Running {
            doing: file_work::allow::Doing::Copying,
            count,
            left_s: None,
            percent: None,
            more: 0,
        };
        assert_eq!(prompts.runs_on(40, copying(3)), None);
        assert_eq!(prompts.heard(ask(1, 40)), None);
        prompts.unfinished(40, copying(3), Leaving::SignOut);
        prompts.unfinished(40, copying(3), Leaving::Restart);
        let what = |count| What::Unfinished { running: copying(count), leaving: Leaving::Restart };
        assert_eq!(prompts.first_for(40).map(|asked| &asked.what), Some(&what(3)));
        assert_eq!(prompts.runs_on(40, copying(4)).map(|asked| &asked.what), Some(&what(4)));
        // It stays when authd comes again, and needs no secure key.
        prompts.clear();
        assert_eq!(prompts.sessions().count(), 0);
        assert!(prompts.take(Key::Unfinished(40)).is_some());
        assert_eq!(prompts.first_for(40), None);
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
        assert_eq!(Key::Unfinished(41).to_string(), "the question about running work");
        assert_eq!(Key::Verify(41, 1).to_string(), "confirmation 1");
        assert_eq!(Key::Authd(8).to_string(), "prompt 8");
    }
}
