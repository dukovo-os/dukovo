// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command whose end somebody outside of the app waits for: a client
//! (`calls.rs`) or a web page (`bridge.rs`). It is over once the work it
//! stands for is: a `returns` command's reply, a `long` one's tasks, and a
//! card for something it set going.

use std::sync::Arc;

use dukui_actions_protocol::End;

use crate::chain::Chain;
use crate::command::{AnyCommand, Returns};
use crate::runtime::Runtime;
use crate::runtime::called::{Fell, First, Work};
use crate::{Text, log};

/// A command that ran, or is on its way.
pub(super) struct Awaited {
    /// Its ID.
    id: &'static str,
    pub(super) chain: Arc<Chain>,
    /// Whether whoever waits, waits for the tasks of its chain too, and for a
    /// reply of this type.
    long: bool,
    returns: Option<Returns>,
    /// Whoever waited gave it up.
    pub(super) canceled: bool,
}

impl Awaited {
    /// `command`, which begins `chain`.
    pub(super) fn of(command: &dyn AnyCommand, chain: Arc<Chain>) -> Awaited {
        let attributes = command.attributes();
        Awaited {
            id: command.id(),
            chain,
            long: attributes.long,
            returns: attributes.returns,
            canceled: false,
        }
    }

    /// Whoever waited does no more: what it started stops, and what has not
    /// run does not.
    pub(super) fn give_up(&mut self, runtime: &mut Runtime) {
        runtime.give_up_call(&self.chain);
        self.canceled = true;
    }

    /// How it ended, once it did.
    pub(super) fn end(&self, runtime: &mut Runtime) -> Option<End> {
        if self.canceled {
            return Some(End::Stopped { why: None });
        }
        let held = runtime.holds_work_of(&self.chain) || runtime.sends_in(&self.chain);
        let works = runtime.goes_on(&self.chain);
        let Some(Work { first, fell, unopened, stopped, .. }) = runtime.work_of(&self.chain) else {
            return Some(End::Stopped { why: None });
        };
        let reply = match first {
            Some(First::Refused(why)) => return Some(End::Refused { why: why.in_english() }),
            Some(First::Failed(why)) => return Some(End::Failed { why: why.in_english() }),
            Some(First::Ran(reply)) => reply.clone(),
            // It waits for a card, or what it was for ended before it ran.
            None if held => return None,
            None => return Some(End::NoTarget),
        };
        match fell {
            Some(Fell::Refused(why)) => return Some(End::Refused { why: why.in_english() }),
            Some(Fell::Failed(why)) => return Some(End::Failed { why: why.in_english() }),
            None => {}
        }
        let answers = self.returns.is_some() && reply.is_none();
        if self.long || answers {
            if let Some(why) = stopped {
                return Some(End::Stopped { why: why.as_ref().map(Text::in_english) });
            }
            if works {
                return None;
            }
        }
        if held {
            return None;
        }
        if let Some(value) = reply {
            return Some(End::Value { value });
        }
        if let Some(why) = unopened {
            return Some(End::Refused { why: why.in_english() });
        }
        if let Some(returns) = self.returns {
            // Whoever waits reads an end without a value as no answer.
            log::bug(format_args!(
                "{} returns {}, but its call ended with neither a reply nor a failure",
                self.id,
                returns.name()
            ));
        }
        let undo = runtime.undo_of(&self.chain);
        Some(End::Done { undo })
    }
}
