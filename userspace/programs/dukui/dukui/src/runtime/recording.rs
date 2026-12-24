// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the runtime tells an inspector's record (`inspector/record.rs`):
//! each command as it comes and ends, and why each view is built again.
//! While no inspector is open, each of these is one look at an empty
//! option.

use std::time::Instant;

use super::{Queued, Runtime};
use crate::Text;
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::element::{Kind, Node};
use crate::ids::{Address, InstanceId, ModelId};
use crate::inspector::network::Sends;
use crate::inspector::record::{Because, Ended, Ran, Recorder, SystemValue, Via, written};

/// The kinds of element a menu is made of, whose commands came by it.
const MENUS: [&str; 4] = ["menu", "menu_item", "menu_bar", "context_menu"];

/// A command that is running and will be recorded.
pub(super) struct Recording {
    id: &'static str,
    what: String,
    at: crate::DateTime,
    began: Instant,
}

impl Recording {
    /// The command has ended in the component or model of the type `to`.
    pub(super) fn ended(
        self,
        to: &'static str,
        via: Via,
        chain: &Chain,
        inverses: &[Box<dyn AnyCommand>],
        failed: Option<&Text>,
    ) -> Ran {
        let took = self.began.elapsed();
        let Recording { id, what, at, .. } = self;
        Ran {
            number: 0,
            batch: 0,
            at,
            id,
            what,
            to,
            via,
            by: chain.origin().clone(),
            took,
            undo: inverses.iter().map(|inverse| written(&**inverse)).collect(),
            ended: failed.map_or(Ended::Ran, |reason| Ended::Failed(reason.clone())),
        }
    }
}

/// How many reasons are kept of why one view is to be built again: a
/// window that nobody sees builds none, and may wait long.
const REASONS: usize = 16;

/// Adds `because` to `reasons`, in place of the oldest when there are
/// enough.
pub(super) fn keep_reason(reasons: &mut Vec<Because>, because: Option<Because>) {
    let Some(because) = because else { return };
    if reasons.len() == REASONS {
        reasons.remove(0);
    }
    reasons.push(because);
}

impl Runtime {
    /// Records what the app does from now on, but for the window whose root
    /// is `own`, the inspector's.
    pub(crate) fn start_recording(&mut self, own: InstanceId) {
        self.recorder = Some(Box::new(Recorder::new(own)));
    }

    /// Records no more, and forgets what was recorded.
    pub(crate) fn stop_recording(&mut self) {
        self.recorder = None;
        for instance in self.instances.values_mut() {
            instance.because = Vec::new();
        }
    }

    /// What is kept of the app's sends while an inspector is open.
    pub(crate) fn sends(&self) -> &Sends {
        &self.tasks.inbox().sends
    }

    pub(crate) fn recorder(&self) -> Option<&Recorder> {
        self.recorder.as_deref()
    }

    pub(crate) fn recorder_mut(&mut self) -> Option<&mut Recorder> {
        self.recorder.as_deref_mut()
    }

    /// The host is about to send a command that came by `via`, which holds
    /// until the next batch.
    pub(crate) fn arrives_by(&mut self, via: Via) {
        self.arriving = via;
    }

    /// How a command came that the element at `path` of `view` sends: as
    /// the host said, or else by the control it is.
    pub(super) fn arrives_from(&self, view: &Node, path: &[usize]) -> Via {
        let none_asks = self.recorder.is_none() && self.past.is_none();
        if none_asks || self.arriving != Via::App {
            return self.arriving;
        }
        let mut node = view;
        let mut control = None;
        for index in path {
            let Some(child) = node.children.get(*index) else { break };
            node = child;
            if let Kind::Widget(widget) = &node.kind {
                if MENUS.contains(&widget.name()) {
                    return Via::Menu;
                }
                control = Some(widget.name());
            }
        }
        control.map_or(Via::App, Via::Control)
    }

    /// A value changed that every view may have read, or every view of the
    /// window whose root is `window`.
    pub(super) fn recorded_change(&mut self, value: SystemValue, window: Option<InstanceId>) {
        if self.recorder.is_none() {
            return;
        }
        let because = Because::System(value);
        for instance in self.instances.values_mut() {
            if window.is_none_or(|window| instance.window == window)
                && !instance.because.contains(&because)
            {
                keep_reason(&mut instance.because, Some(because));
            }
        }
    }

    /// Why the readers of `model`, which the command running now changed,
    /// are built again.
    pub(super) fn because_of_model(&self, model: ModelId) -> Option<Because> {
        let record = self.recorder.as_ref()?;
        record.because_model(self.type_name(Address::Model(model)))
    }

    /// `command` is about to run in `to`: what it is for the record, unless
    /// nothing records it.
    pub(super) fn record_began(
        &mut self,
        to: Address,
        command: &dyn AnyCommand,
    ) -> Option<Recording> {
        let window = self.window_of(to);
        let record = self.recorder.as_mut().filter(|record| record.takes(window))?;
        record.began(command.id());
        Some(Recording {
            id: command.id(),
            what: written(command),
            at: self.now,
            began: Instant::now(),
        })
    }

    /// `item` does not run, because of `reason`.
    pub(super) fn record_refusal(&mut self, item: &Queued, reason: &Text) {
        let recording = self.record_began(item.to, &*item.command);
        if let Some(recording) = recording {
            let ran = recording.ended(self.type_name(item.to), item.via, &item.chain, &[], None);
            if let Some(record) = &mut self.recorder {
                record.ended(Ran { ended: Ended::Refused(reason.clone()), ..ran });
            }
        }
        item.chain.note_refusal(reason);
    }
}
