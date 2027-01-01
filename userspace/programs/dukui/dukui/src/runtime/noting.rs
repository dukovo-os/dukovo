// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the runtime tells the app's past (`recording/past.rs`) of what
//! comes in from outside. While none is kept, each of these is one look at
//! an empty option.

use std::time::{Duration, Instant};

use toml::Table;

use super::{EditBy, Queued, Runtime, called};
use crate::command::AnyCommand;
use crate::ids::{Address, InstanceId, ModelId};
use crate::inspector::record::{Via, written};
use crate::key::ModelKey;
use crate::recording::batch::{Asked, By, How, Input, Opened, Told};
use crate::recording::kept::Own;
use crate::recording::past::{Past, Step, Whose};
use crate::recording::{Left, Recording, is_own_window};
use crate::stored::StoredFile;
use crate::stored::disk::Disk;
use crate::system::WindowTraits;
use crate::task::tasks::Came;
use crate::{Component, Origin};

/// How many of the things a command changed its check number counts by name.
const CHECKED_KEYS: usize = 64;

/// A command about to be sent from outside, for [`Runtime::note_sent`].
pub(super) struct Sending<'a> {
    pub(super) to: Address,
    pub(super) command: &'a dyn AnyCommand,
    pub(super) by: &'a Origin,
    pub(super) via: Via,
    pub(super) window: Option<InstanceId>,
    pub(super) edit: Option<&'a EditBy>,
    /// It says what the app was opened with.
    pub(super) opened: bool,
}

impl Runtime {
    /// Writes down what comes in from outside from now on. It is called for
    /// an app that has no model and no window yet, for its past begins with
    /// it.
    pub(crate) fn keep_past(&mut self, app: &str) {
        self.past.begin(Past::new(app, self.now, &self.rng));
        self.tasks.count_spawned();
    }

    /// What was written down so far, if anything is, of windows that show
    /// what `left` has.
    pub(crate) fn recording(&self, left: Left) -> Option<Recording> {
        self.past.get().map(|past| past.recording(left))
    }

    /// As [`Self::recording`], with the batch that a command may have broken
    /// the app in.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn recording_of_broken(&self) -> Option<Recording> {
        self.past.get().map(Past::recording_of_broken)
    }

    /// Whether what comes in is written down.
    pub(crate) fn is_noted(&self) -> bool {
        self.past.get().is_some_and(Past::is_written)
    }

    /// The app's past, while what comes in is written down.
    fn written(&mut self) -> Option<&mut Past> {
        self.past.get_mut().filter(|past| past.is_written())
    }

    /// Whether a recording is being played.
    pub(crate) fn plays(&self) -> bool {
        self.past.get().is_some_and(|past| past.player.is_some())
    }

    /// The app began with the file of the stored model `M`.
    pub(super) fn note_stored<M: StoredFile>(&mut self) {
        let Some(past) = self.past.get_mut().filter(|past| past.is_written()) else { return };
        // One that is not text is damaged, and set aside as it is read.
        if let Some(text) = Disk::of::<M>(self.store.folder()).text() {
            past.began_with(M::NAME, text);
        }
    }

    /// The stored model `id` holds what `table` says, since another program
    /// wrote its file: Settings for the person if it is `by_person`.
    pub(super) fn note_stored_elsewhere(&mut self, id: ModelId, table: &Table, by_person: bool) {
        if let Some(past) = self.written()
            && let Some(model) = past.names.name(Address::Model(id))
        {
            past.note(Input::Stored { model, holds: table.to_string(), by_person });
        }
    }

    /// A window opened with the root `root`, of the type `C`.
    pub(super) fn note_window<C: Component>(&mut self, root: InstanceId) {
        if let Some(past) = self.past.get_mut()
            && !is_own_window(std::any::TypeId::of::<C>())
        {
            past.names.add_window(root);
        }
    }

    /// `instance` is about to start: it has a name if it is of a window of
    /// the app's own.
    pub(super) fn note_instance(&mut self, instance: InstanceId) {
        let Some(past) = self.past.get_mut() else { return };
        let Some(found) = self.instances.get(&instance) else { return };
        let is_named = match found.parent {
            Some(holder) => past.names.has(Address::Instance(holder)),
            None => past.names.window(instance).is_some(),
        };
        if is_named {
            past.names.add(Address::Instance(instance), found.type_name);
        }
    }

    pub(super) fn note_model(&mut self, model: crate::ids::ModelId, kind: &'static str) {
        if let Some(past) = self.past.get_mut() {
            past.names.add(Address::Model(model), kind);
        }
    }

    pub(super) fn note_end(&mut self, gone: Address) {
        if let Some(past) = self.past.get_mut() {
            past.names.remove(gone);
        }
    }

    pub(super) fn note_sent(&mut self, sending: &Sending<'_>) {
        let Some(past) = self.written() else { return };
        let Some(to) = past.names.name(sending.to) else { return };
        let window = sending.window.and_then(|root| past.names.window(root));
        past.note(Input::Sent {
            to,
            command: Told::of(sending.command),
            how: How::from(sending.via),
            by: By::from(sending.by),
            window,
            edit: sending.edit.and_then(|edit| edit.keep().ok()),
            opened: sending.opened,
        });
    }

    /// A subscription, or a sender of the app's, brought `command`.
    pub(super) fn note_heard(
        &mut self,
        to: Address,
        command: &dyn AnyCommand,
        via: Via,
        by_person: bool,
    ) {
        let Some(past) = self.written() else { return };
        if let Some(to) = past.names.name(to) {
            past.note(Input::Heard {
                to,
                command: Told::of(command),
                how: How::from(via),
                by_person,
            });
        }
    }

    /// A task brought what `came` says, with `command` for its owner.
    pub(super) fn note_task(&mut self, came: Came, command: Option<&dyn AnyCommand>) {
        let Some(past) = self.written() else { return };
        if let Some(to) = past.names.name(came.owner) {
            past.note(Input::Task {
                to,
                spawned: came.spawned.into(),
                nth: came.nth,
                brought: came.brought,
                command: command.map(Told::of),
            });
        }
    }

    /// The person, or the system for them, answered what the app `asked`
    /// with `command`, for `to`.
    pub(crate) fn note_answer(&mut self, asked: Asking, to: Address, command: &dyn AnyCommand) {
        let Some(past) = self.written() else { return };
        if !past.names.has(to) {
            return;
        }
        let window = |root| past.names.window(root);
        let asked = match asked {
            Asking::Files { window: root, folder } => window(root).map(|window| Asked::Files {
                window,
                folder: folder.and_then(|folder| folder.to_str().map(str::to_owned)),
            }),
            Asking::Permission(kind) => kind.keep().ok().map(Asked::Permission),
            Asking::SignIn => Some(Asked::SignIn),
            Asking::Emoji { window: root } => window(root).map(|window| Asked::Emoji { window }),
            Asking::Print { window: root } => window(root).map(|window| Asked::Print { window }),
        };
        if let Some(asked) = asked {
            past.note(Input::Answer { asked, command: Told::of(command) });
        }
    }

    pub(super) fn note_card(&mut self, nth: usize, answer: &dukui_actions_protocol::Answer) {
        if let Some(past) = self.written() {
            past.note(Input::Card { nth, answer: answer.clone() });
        }
    }

    pub(super) fn note_undo(&mut self, root: Option<InstanceId>, redo: bool) {
        let Some(past) = self.written() else { return };
        let window = root.map(|root| past.names.window(root));
        // An undo in a window of DukUI's own is none of the app's.
        if window != Some(None) {
            past.note(Input::Undo { window: window.flatten(), redo });
        }
    }

    pub(super) fn note_run_end(&mut self) {
        if self.history.iter().any(|step| step.run.is_some())
            && let Some(past) = self.written()
        {
            past.note(Input::EndRun);
        }
    }

    /// Notes what `input` makes of the window whose root is `root`.
    fn note_of_window(&mut self, root: InstanceId, input: impl FnOnce(usize) -> Input) {
        if let Some(past) = self.written()
            && let Some(window) = past.names.window(root)
        {
            past.note(input(window));
        }
    }

    /// The window of `root` closes, and not because a command of the app's
    /// closed it.
    pub(crate) fn note_close(&mut self, root: InstanceId) {
        self.note_of_window(root, Input::Close);
    }

    pub(super) fn note_hidden(&mut self, root: InstanceId, hidden: bool) {
        self.note_of_window(root, |window| Input::Hide { window, hidden });
    }

    pub(super) fn note_traits(&mut self, root: InstanceId, traits: WindowTraits) {
        let WindowTraits { class: size, idiom, full_screen, covered } = traits;
        self.note_of_window(root, |window| Input::Class {
            window,
            size,
            idiom,
            full_screen,
            covered,
        });
    }

    pub(super) fn note_used(&mut self, root: InstanceId) {
        self.note_of_window(root, Input::Use);
    }

    /// A window opens with what `opened` says, and not because a command of
    /// the app's asked for it.
    pub(crate) fn note_open(&mut self, opened: Opened) {
        if let Some(past) = self.written() {
            past.note(Input::Open(opened));
        }
    }

    /// A window opens that a command of the app's asked for.
    pub(crate) fn note_open_asked(&mut self) {
        if let Some(past) = self.written() {
            past.note(Input::OpenAsked);
        }
    }

    /// The person used the emoji picker over the window of `root`, for a
    /// command that comes next.
    pub(crate) fn note_picked(&mut self, root: InstanceId) {
        self.note_of_window(root, Input::Picked);
    }

    /// The place among the app's windows of the one whose root is `root`,
    /// while what comes in is written down.
    pub(crate) fn place_noted(&mut self, root: InstanceId) -> Option<usize> {
        self.written().and_then(|past| past.names.window(root))
    }

    /// Which window of the app's past, by which it was to open, has `root`.
    pub(crate) fn nth_window(&self, root: InstanceId) -> Option<usize> {
        self.past.get()?.names.window(root)
    }

    /// `item`, a command that is not of DukUI's own windows, is about to
    /// run: what the check number tells of it.
    pub(super) fn step_begins(&self, item: &Queued) -> Option<Counted> {
        self.past.get().filter(|past| past.names.has(item.to))?;
        let whose = Whose::of(item.via, item.chain.origin());
        let step = Step {
            id: item.command.id(),
            to: self.type_name(item.to),
            whose,
            via: item.via,
            at: self.now,
            what: written(&*item.command).into(),
            took: Duration::ZERO,
        };
        // What came from outside is in the recording as it is.
        let with = (whose == Whose::App).then(|| Told::of(&*item.command).with);
        Some(Counted { step, with, began: Instant::now() })
    }

    /// The command that was `counted` ran and did what `ran` says. Returns
    /// its number among the app's steps, the first of which is 1.
    pub(super) fn step_ended(
        &mut self,
        counted: Counted,
        ran: &called::Ran<'_>,
        undone_by: &[Box<dyn AnyCommand>],
    ) -> Option<usize> {
        let past = self.past.get_mut()?;
        let Counted { step, with, began } = counted;
        let before = past.steps().len();
        past.step(Step { took: began.elapsed(), ..step }, |check| {
            if let Some(with) = with {
                check.add(with.to_string().as_bytes());
            }
            check.add(&[u8::from(ran.failed.is_some())]);
            for inverse in undone_by {
                check.add(inverse.id().as_bytes());
            }
            let mut keys = |keys: &[ModelKey]| {
                check.add(&keys.len().to_le_bytes());
                keys.iter().take(CHECKED_KEYS).for_each(|key| check.add_debug(key));
            };
            keys(ran.touched);
            keys(ran.removed);
        });
        let now = past.steps().len();
        (now > before).then_some(now)
    }

    /// Has none kept from now on.
    #[cfg(test)]
    pub(crate) fn lose_past(&mut self) {
        self.past.end();
    }

    /// The app's past, if one is kept.
    pub(crate) fn kept_past(&self) -> Option<&Past> {
        self.past.get()
    }
}

/// A command that runs, for the app's past.
pub(super) struct Counted {
    step: Step,
    /// What it carries, where the check number counts that.
    with: Option<serde_json::Value>,
    began: Instant,
}

/// What the person was asked, for [`Runtime::note_answer`].
pub(crate) enum Asking {
    Files { window: InstanceId, folder: Option<std::path::PathBuf> },
    Permission(crate::permission::PermissionKind),
    SignIn,
    Emoji { window: InstanceId },
    Print { window: InstanceId },
}
