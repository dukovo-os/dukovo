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
//! presses reaches the route's command with the person as its origin. A
//! command that several windows of the app proposed, as windows of one
//! kind each do, reaches the one the person used last.
//!
//! When a shortcut does not work, read the log for the command's ID, then
//! the answer: a command with no `global_shortcut` is never proposed, and
//! the platform's refusal says why the key is not had.

use std::collections::BTreeMap;

use dukui_platform::Why;

use crate::command::AnyCommand;
use crate::ids::Address;
use crate::log;

/// One command that a `run` or a `start` proposed.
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Not yet proposed, or proposed and not yet answered.
    #[default]
    Waiting,
    /// The person has the key.
    Key(String),
    /// The command has no key, for this reason.
    None(Why),
}

/// One proposed command: who proposed it, and what the platform said.
#[derive(Default)]
struct Route {
    /// The last to propose it last, each once.
    targets: Vec<Proposal>,
    /// Who the key that is down was sent to, which hears it let go.
    held: Option<Address>,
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
    /// Keeps what was proposed. A command proposed again is proposed to
    /// the platform again, and replaces what the same component or model
    /// proposed before; one with no `global_shortcut` is not proposed.
    pub(crate) fn propose(&mut self, proposals: Vec<Proposal>) {
        for proposal in proposals {
            let id = proposal.press.id();
            if proposal.press.attributes().global_shortcut.is_none() {
                log::bug(format_args!(
                    "{id} is proposed as a global shortcut, but names none: add \
                     `global_shortcut = ..` to its `#[command]`"
                ));
                continue;
            }
            let route = self.routes.entry(id).or_default();
            route.targets.retain(|target| target.to != proposal.to);
            route.targets.push(proposal);
            route.answer = Answer::Waiting;
            route.unsent = true;
        }
    }

    /// The platform the proposals were sent to is gone: each is sent again
    /// to the next, and the last answer holds until it gives its own. A key
    /// that was down is up.
    pub(crate) fn propose_again(&mut self) {
        for route in self.routes.values_mut() {
            route.held = None;
            route.unsent = true;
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
            let Some(press) = route.targets.last().map(|target| &target.press) else { continue };
            let Some(key) = press.attributes().global_shortcut else { continue };
            unsent.push(Unsent { id, key, label: press.clone_command() });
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
    /// sends: of those that proposed it, the one `nearness` answers the
    /// most for, the last if several are as near. One it answers nothing
    /// for has ended, and is let go. A key that was not answered with a
    /// key reaches nothing.
    pub(crate) fn pressed(
        &mut self,
        id: &str,
        nearness: impl Fn(Address) -> Option<usize>,
    ) -> Option<(Address, Box<dyn AnyCommand>)> {
        let route = self.routes.get_mut(id)?;
        route.targets.retain(|target| nearness(target.to).is_some());
        if !matches!(route.answer, Answer::Key(_)) {
            return None;
        }
        let target = route.targets.iter().max_by_key(|target| nearness(target.to))?;
        route.held = Some(target.to);
        Some((target.to, target.press.clone_command()))
    }

    /// The same for letting go of the key of a command that is held,
    /// which goes where its press went.
    pub(crate) fn released(&mut self, id: &str) -> Option<(Address, Box<dyn AnyCommand>)> {
        let route = self.routes.get_mut(id)?;
        let held = route.held.take()?;
        let target = route.targets.iter().find(|target| target.to == held)?;
        Some((held, target.release.as_ref()?.clone_command()))
    }
}
