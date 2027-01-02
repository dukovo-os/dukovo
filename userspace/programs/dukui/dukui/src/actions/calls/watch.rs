// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The queries clients are told the changes of (section 43.1 of the
//! design).
//!
//! The app says that an answer is another than it was, never which. As a
//! model or a component changes that the query read when it was last asked,
//! the app asks it again itself, and tells once that the answer is another.
//! It tells nothing more until the query is asked again. A change that the
//! answer does not show is not told: a client could tell by it when
//! something happened that the query keeps from it, as that a notification
//! with a code came. One nobody asked yet the app asks itself too. The
//! answer of a query that answers later is not compared, and what such a
//! query reads in its task is not seen.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use dukui_actions_protocol::{Arguments, Watched};

use super::Showing;
use super::find::{Found, Sought, find};
use crate::actions::queries::Answer;
use crate::context::{self, Reads};
use crate::ids::Address;
use crate::log;
use crate::runtime::Runtime;

/// The most queries that are watched. The service watches no more in one
/// app.
const WATCHED_MOST: usize = 256;

/// The watched queries.
#[derive(Default)]
pub(super) struct Watches {
    list: Vec<Watch>,
    /// The numbers of those whose answers are others, for the service.
    changed: Vec<u32>,
}

struct Watch {
    watched: Watched,
    state: State,
}

enum State {
    /// The app is to ask it.
    Due(Before),
    /// Nobody answers it yet. Once something ran it is tried again.
    Unanswered,
    /// Its client has the answer, which came from `owner` and `reads`: the
    /// [`hash_of`] it.
    Known { owner: Address, reads: Reads, answer: Option<u64> },
    /// The change was told, and it was not asked since.
    Told,
}

/// What the client of a query that the app is to ask has of it.
#[derive(Clone, Copy)]
enum Before {
    /// It only began to watch it.
    Nothing,
    /// Nobody answered it, so an answer is itself a change.
    Unanswered,
    /// The answer with this [`hash_of`] it.
    Answer(u64),
}

impl Before {
    /// Whether the answer with the hash `answer` is a change.
    fn is_changed_by(self, answer: Option<u64>) -> bool {
        match self {
            Before::Nothing => false,
            Before::Unanswered => true,
            Before::Answer(before) => answer != Some(before),
        }
    }
}

/// What tells `answer` from another one; none for one that comes later.
fn hash_of(answer: &Result<Answer, String>) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    match answer {
        Ok(Answer::Now(Ok(value))) => value.hash(&mut hasher),
        Ok(Answer::Now(Err(why))) | Err(why) => why.hash(&mut hasher),
        Ok(Answer::Later(_)) => return None,
    }
    Some(hasher.finish())
}

impl Watches {
    /// `queries` are watched, in place of those before. One that was
    /// watched already goes on as it is.
    pub(super) fn replace(&mut self, runtime: &mut Runtime, mut queries: Vec<Watched>) {
        if queries.len() > WATCHED_MOST {
            log::system(format_args!(
                "the service watches {} queries, and the app tells the changes of the first \
                 {WATCHED_MOST}",
                queries.len()
            ));
            queries.truncate(WATCHED_MOST);
        }
        let mut before = std::mem::take(&mut self.list);
        for watched in queries {
            let had = before.iter().position(|watch| watch.watched == watched);
            self.list.push(match had {
                Some(at) => before.swap_remove(at),
                None => Watch { watched, state: State::Due(Before::Nothing) },
            });
        }
        runtime.watch_changes(!self.list.is_empty());
    }

    /// Whether the app is to ask one.
    pub(super) fn is_due(&self) -> bool {
        self.list.iter().any(|watch| matches!(watch.state, State::Due(_)))
    }

    /// Finds out what the next one that is due reads.
    pub(super) fn learn(&mut self, runtime: &mut Runtime, windows: &[Showing]) {
        self.see(runtime);
        let Some(at) = self.list.iter().position(|w| matches!(w.state, State::Due(_))) else {
            return;
        };
        let watch = &mut self.list[at];
        let State::Due(before) = watch.state else { return };
        let Watched { number, query, arguments } = &watch.watched;
        let sought = Sought { action: query, arguments, window: None, target: None };
        watch.state = match find(runtime, windows, sought) {
            Found::At(taker, _) if runtime.is_ready(taker.to) == Some(true) => {
                let owner = taker.to;
                // The answer is for nobody: a client asks for its own.
                let (answer, reads) = context::reads_of(|| runtime.ask(owner, query, arguments));
                let answer = hash_of(&answer);
                if before.is_changed_by(answer) {
                    self.changed.push(*number);
                    State::Told
                } else {
                    State::Known { owner, reads, answer }
                }
            }
            // Whoever answered it is there no more.
            _ if matches!(before, Before::Answer(_)) => {
                self.changed.push(*number);
                State::Told
            }
            _ => State::Unanswered,
        };
    }

    /// `owner` was asked `query` with `arguments`, and read `reads` for
    /// `answer`: the next change of that is told again.
    pub(super) fn asked(
        &mut self,
        (query, arguments): (&str, &Arguments),
        owner: Address,
        reads: &Reads,
        answer: &Result<Answer, String>,
    ) {
        for Watch { watched, state } in &mut self.list {
            if watched.query == query && watched.arguments == *arguments {
                let answer = hash_of(answer);
                // Another client than the one that watches it may have asked.
                if let State::Due(before) = state
                    && before.is_changed_by(answer)
                {
                    self.changed.push(watched.number);
                }
                *state = State::Known { owner, reads: reads.clone(), answer };
            }
        }
    }

    /// Looks at what changed since the last time. A query that is asked
    /// after this has what changed before it.
    pub(super) fn see(&mut self, runtime: &mut Runtime) {
        let any = runtime.has_changes();
        for Watch { watched, state } in &mut self.list {
            let State::Known { owner, reads, answer } = state else { continue };
            let is_there = runtime.is_there(*owner);
            if is_there && !(any && runtime.changed_any(*owner, reads)) {
                continue;
            }
            *state = match answer {
                Some(answer) if is_there => State::Due(Before::Answer(*answer)),
                _ => {
                    self.changed.push(watched.number);
                    State::Told
                }
            };
        }
        if any {
            runtime.changes_seen();
        }
    }

    /// Something ran, so that one that nobody answered may be answered: its
    /// model loaded, or the window with its component opened.
    pub(super) fn try_again(&mut self) {
        for watch in &mut self.list {
            if matches!(watch.state, State::Unanswered) {
                watch.state = State::Due(Before::Unanswered);
            }
        }
    }

    /// The queries whose answers are others, once.
    pub(super) fn take_changed(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.changed)
    }
}
