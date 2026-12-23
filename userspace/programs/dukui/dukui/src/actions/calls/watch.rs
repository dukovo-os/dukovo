// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The queries clients are told the changes of (section 43.1 of the
//! design).
//!
//! The app says that an answer may be another than it was, never which. It
//! knows from what the query read as it was last asked: a model or a
//! component of those that changes is told once, and nothing more until
//! the query is asked again. One nobody asked yet the app asks itself, for
//! what it reads alone. What a query that answers later reads in its task
//! is not seen.

use dukui_actions_protocol::{Arguments, Watched};

use super::Showing;
use super::find::{Found, Sought, find};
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
    /// The numbers of those whose answers may be others, for the service.
    changed: Vec<u32>,
}

struct Watch {
    watched: Watched,
    state: State,
}

enum State {
    /// What it reads is to be found out. With `missed` it had nobody to
    /// answer it before, so an answer is itself a change.
    Due { missed: bool },
    /// Nobody answers it yet. Once something ran it is tried again.
    Unanswered,
    /// Its client has the answer, which came from `owner` and `reads`.
    Known { owner: Address, reads: Reads },
    /// The change was told, and it was not asked since.
    Told,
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
                None => Watch { watched, state: State::Due { missed: false } },
            });
        }
        runtime.watch_changes(!self.list.is_empty());
    }

    /// Whether what one reads is to be found out.
    pub(super) fn is_due(&self) -> bool {
        self.list.iter().any(|watch| matches!(watch.state, State::Due { .. }))
    }

    /// Finds out what the next one that is due reads.
    pub(super) fn learn(&mut self, runtime: &mut Runtime, windows: &[Showing]) {
        self.see(runtime);
        let Some(at) = self.list.iter().position(|w| matches!(w.state, State::Due { .. })) else {
            return;
        };
        let watch = &mut self.list[at];
        let State::Due { missed } = watch.state else { return };
        let Watched { number, query, arguments } = &watch.watched;
        let sought = Sought { action: query, arguments, window: None, target: None };
        watch.state = match find(runtime, windows, sought) {
            Found::At(taker, _) if runtime.is_ready(taker.to) == Some(true) => {
                let owner = taker.to;
                // The answer is for nobody: a client asks for its own.
                let ask = || runtime.ask(owner, query, arguments).is_ok();
                let (_, reads) = context::reads_of(ask);
                if missed {
                    self.changed.push(*number);
                    State::Told
                } else {
                    State::Known { owner, reads }
                }
            }
            _ => State::Unanswered,
        };
    }

    /// `owner` was asked `query` with `arguments`, and read `reads`: the
    /// next change of that is told again.
    pub(super) fn asked(
        &mut self,
        (query, arguments): (&str, &Arguments),
        owner: Address,
        reads: &Reads,
    ) {
        for Watch { watched, state } in &mut self.list {
            if watched.query == query && watched.arguments == *arguments {
                *state = State::Known { owner, reads: reads.clone() };
            }
        }
    }

    /// Looks at what changed since the last time. A query that is asked
    /// after this has what changed before it.
    pub(super) fn see(&mut self, runtime: &mut Runtime) {
        let any = runtime.has_changes();
        for Watch { watched, state } in &mut self.list {
            match state {
                State::Known { owner, reads }
                    if any && runtime.changed_any(*owner, reads) || !runtime.is_there(*owner) =>
                {
                    self.changed.push(watched.number);
                    *state = State::Told;
                }
                _ => {}
            }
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
                watch.state = State::Due { missed: true };
            }
        }
    }

    /// The queries whose answers may be others, once.
    pub(super) fn take_changed(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.changed)
    }
}
