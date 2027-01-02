// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands that the person runs from the app's page in Settings (ADR
//! 1273). A button there names a command of the app's by its ID, and the
//! window server tells of it once the person pressed that button. Nobody else
//! can have it told.
//!
//! The command runs as the person's own, in the part that would take it from
//! the palette: a model of the app's, else the nearest on the focus path of the
//! window used last, else the first in it, and then the windows before that.
//! An app that was started for the command has to build its window first, and a
//! part may have to read what it shows ([`Component::ready`]), so a command
//! waits for who takes it, for [`WITHIN`] at the most.
//!
//! When a button does nothing, look for the command's ID in the app's log.
//!
//! [`Component::ready`]: crate::Component::ready

use dukui_actions_protocol::Arguments;
use dukui_platform::{Claim, Platform};

use super::AppHost;
use super::windows::or_logged;
use crate::command::AnyCommand;
use crate::ids::Address;
use crate::launch::Request;
use crate::log;
use crate::recording::batch::OwnKind;
use crate::runtime::takers::{Taker, Took};

/// How long a command waits for who takes it, in nanoseconds: what comes
/// later is nothing that the person still waits for.
const WITHIN: u64 = 10_000_000_000;

/// The most commands that wait, of a person who presses again and again.
const MOST: usize = 8;

/// Who takes a command, and the command as they read it.
type Taking = (Address, Result<Box<dyn AnyCommand>, String>);

/// A command that nobody took yet.
#[derive(Debug)]
pub(crate) struct Wanted {
    /// Its ID.
    command: String,
    /// Until when it waits, on the frames' clock.
    until: u64,
}

impl<P: Platform> AppHost<P> {
    /// The person pressed the button of `command` in Settings. An app that
    /// runs with no window opens its first, as the person expects to see one.
    pub(super) fn wanted_from_settings(&mut self, command: String) {
        if self.is_closing() || self.leaving.is_some() {
            return;
        }
        if self.is_quiet_start() {
            self.wake_quiet(Request::default());
        } else if self.open_count() == 0 {
            or_logged(self.open_own(OwnKind::First, Some(Claim::Person)));
        }
        let until = (self.app.clock)().saturating_add(WITHIN);
        if self.wanted.len() < MOST {
            self.wanted.push(Wanted { command, until });
        }
    }

    /// Runs the commands from Settings that somebody takes now, after a batch
    /// that built the windows' views.
    pub(super) fn run_wanted(&mut self) {
        if self.wanted.is_empty() {
            return;
        }
        let now = (self.app.clock)();
        let mut ran = false;
        for wanted in std::mem::take(&mut self.wanted) {
            let command = &wanted.command;
            if now >= wanted.until {
                log::info(format_args!(
                    "{command}, pressed in Settings: no part of the app has it"
                ));
                continue;
            }
            match self.taker_of(command) {
                Some((to, Ok(taken))) if self.app.runtime.is_ready(to) == Some(true) => {
                    self.runs_wanted(to, taken);
                    ran = true;
                }
                Some((_, Err(why))) => log::bug(format_args!(
                    "{command} is a button's on the app's page in Settings, which has nothing to \
                     give it: {why}"
                )),
                _ => self.wanted.push(wanted),
            }
        }
        if ran {
            self.run_batch();
        }
    }

    /// Whether `command` waits for who takes it.
    #[cfg(feature = "testing")]
    pub(crate) fn is_wanted(&self, command: &str) -> bool {
        self.wanted.iter().any(|wanted| wanted.command == command)
    }

    /// Who takes `command`, and the command as they read it.
    fn taker_of(&mut self, command: &str) -> Option<Taking> {
        let with = Arguments::new();
        let read = |taker: Taker| match taker.took {
            Took::Command(command) => Some((taker.to, command)),
            Took::Query => None,
        };
        if let Some(found) = self.app.runtime.model_taking(command, &with).and_then(read) {
            return Some(found);
        }
        for index in self.by_use().into_iter().rev() {
            let window = &self.windows[index];
            let Some(view) = window.view.clone().filter(|_| window.open) else { continue };
            if self.app.inspector == Some(window.root) {
                continue;
            }
            let runtime = &mut self.app.runtime;
            let focus = window.tree.focus().unwrap_or_default();
            let along = runtime.taking_along((window.root, &view, focus), command, &with);
            let mut takers =
                along.into_iter().chain(runtime.taking_in(window.root, command, &with));
            if let Some(found) = takers.find_map(read) {
                return Some(found);
            }
        }
        None
    }

    /// Sends `command` to `to` as the person's, whose window comes in front.
    fn runs_wanted(&mut self, to: Address, command: Box<dyn AnyCommand>) {
        let shows = self.app.runtime.window_of(to);
        let shown = |root| self.windows.iter().position(|w| w.open && w.root == root);
        let used = self.used_last();
        let Some(index) = shows.and_then(shown).or(used) else { return };
        // The window server brought the one used last in front already.
        if used != Some(index) {
            self.bring_forward(self.windows[index].public, Claim::Person);
        }
        self.windows[index].enter();
        self.windows[index].shortcut_reached(&mut self.app, (to, command));
    }
}
