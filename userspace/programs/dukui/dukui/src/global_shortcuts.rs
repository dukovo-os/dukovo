// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Global shortcuts (section 9.9 of the design, ADR 1087): keys that run
//! a command from anywhere, in any program.
//!
//! `cx.global_shortcut` and `cx.global_shortcut_held` only record what
//! they are asked ([`Proposal`]). After `run` returns, the runtime keeps
//! the command as a route ([`Shortcuts`]), and the window host proposes
//! the command's key to the platform with the command's label in the
//! person's language, so that the window server can ask the person once.
//! What the platform answers is kept with the route, and what the person
//! presses reaches the route's command with the person as its origin.
//!
//! When a shortcut does not work, read the log for the command's ID, then
//! the answer: a command with no `global_shortcut` is never proposed, and
//! the platform's refusal says why the key is not had.

use std::collections::BTreeMap;

use dukui_platform::Why;

use crate::command::AnyCommand;
use crate::ids::Address;
use crate::log;

/// What one `run` or `start` proposed.
pub(crate) struct Proposal {
    /// Who receives the command when the person presses the key.
    pub(crate) to: Address,
    /// The command a press sends.
    pub(crate) press: Box<dyn AnyCommand>,
    /// The command that letting go of the key sends, for a key that is
    /// held.
    pub(crate) release: Option<Box<dyn AnyCommand>>,
}

/// What the platform answered of a command's key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Not yet proposed, or proposed and not yet answered.
    Waiting,
    /// The person has the key.
    Key(String),
    /// The command has no key, for this reason.
    None(Why),
}

/// One proposed command: where its presses go, and what the platform said.
pub(crate) struct Route {
    to: Address,
    press: Box<dyn AnyCommand>,
    release: Option<Box<dyn AnyCommand>>,
    answer: Answer,
    /// The proposal waits to be sent to the platform.
    unsent: bool,
}

/// What the window host sends the platform of a route.
pub(crate) struct Unsent {
    pub(crate) id: &'static str,
    pub(crate) key: &'static str,
    /// The command whose label names the shortcut.
    pub(crate) label: Box<dyn AnyCommand>,
}

/// The commands that were proposed as global shortcuts, by ID.
#[derive(Default)]
pub(crate) struct Shortcuts {
    routes: BTreeMap<&'static str, Route>,
}

impl Shortcuts {
    /// Keeps what a command proposed. A command proposed again replaces
    /// its route and is proposed to the platform again; one with no
    /// `global_shortcut` is not proposed.
    pub(crate) fn propose(&mut self, proposals: Vec<Proposal>) {
        for Proposal { to, press, release } in proposals {
            let id = press.id();
            if press.attributes().global_shortcut.is_none() {
                log::bug(format_args!(
                    "{id} is proposed as a global shortcut, but names none: add \
                     `global_shortcut = ..` to its `#[command]`"
                ));
                continue;
            }
            let route = Route { to, press, release, answer: Answer::Waiting, unsent: true };
            self.routes.insert(id, route);
        }
    }

    /// The proposals the platform has not been sent, which are then
    /// waiting for its answer.
    pub(crate) fn take_unsent(&mut self) -> Vec<Unsent> {
        let mut unsent = Vec::new();
        for (id, route) in &mut self.routes {
            if !std::mem::take(&mut route.unsent) {
                continue;
            }
            let Some(key) = route.press.attributes().global_shortcut else { continue };
            unsent.push(Unsent { id, key, label: route.press.clone_command() });
        }
        unsent
    }

    /// The platform's answer for the command `id`. An answer for a
    /// command that was never proposed is dropped.
    pub(crate) fn answered(&mut self, id: &str, answer: Answer) {
        match self.routes.get_mut(id) {
            Some(route) => {
                if let Answer::None(why) = &answer {
                    log::debug(format_args!("{id} has no global shortcut: {why:?}"));
                }
                route.answer = answer;
            }
            None => log::debug(format_args!("an answer for {id}, which is not proposed")),
        }
    }

    /// What the platform answered for the command `id`; `Waiting` for one
    /// that is not proposed.
    pub(crate) fn answer(&self, id: &str) -> Answer {
        self.routes.get(id).map_or(Answer::Waiting, |route| route.answer.clone())
    }

    /// Where the key of the command `id` goes when pressed, and what it
    /// sends. A key that was not answered with a key reaches nothing.
    pub(crate) fn pressed(&self, id: &str) -> Option<(Address, Box<dyn AnyCommand>)> {
        let route = self.routes.get(id).filter(|route| matches!(route.answer, Answer::Key(_)))?;
        Some((route.to, route.press.clone_command()))
    }

    /// The same for letting go of the key of a command that is held.
    pub(crate) fn released(&self, id: &str) -> Option<(Address, Box<dyn AnyCommand>)> {
        let route = self.routes.get(id).filter(|route| matches!(route.answer, Answer::Key(_)))?;
        Some((route.to, route.release.as_ref()?.clone_command()))
    }
}
