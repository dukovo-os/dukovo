// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a command run alone asked for, read back by type.
//!
//! `CxCore` holds each call as `run` made it, without types: boxed
//! commands, keys of any type, a reply of any type. `Effects` keeps them
//! so and gives each back as the type the test names, and skips what is of
//! another type, as a subscription's filter would.

use std::any::Any;
use std::fmt;

use super::OpenedLink;
use crate::bar::BarAsk;
use crate::command::{AnyCommand, downcast};
use crate::cx::{CxCore, OutsideLink, UiCall};
use crate::feedback::{Feedback, Haptic, Sound};
use crate::key::{ElementKey, ModelKey};
use crate::layout::Edge;
use crate::task::tasks::task_priority;
use crate::task::{KeyMode, TaskRecord};
use crate::{Commands, PermissionKind, Priority, Report, Text};

/// Records what a command run alone asked for: see the module's `testing::run`.
/// `C` is the owner's command group, the type of its undo step.
pub struct Effects<C> {
    undo: Vec<C>,
    reply: Option<Box<dyn Any>>,
    tasks: Vec<SpawnedTask>,
    progress: Vec<Report>,
    sent: Vec<Box<dyn AnyCommand>>,
    touched: Vec<ModelKey>,
    touched_all: bool,
    failed: Option<Text>,
    ui: Vec<UiCall>,
    chain: Vec<&'static str>,
    permissions: Vec<&'static str>,
    links: Vec<OpenedLink>,
    feedback: Vec<Feedback>,
    asked: Vec<PermissionKind>,
}

impl<C: Commands> Effects<C> {
    /// What `core` holds after `run`; `chain_priority` is the priority its
    /// tasks have when they ask for none.
    pub(super) fn of(core: CxCore, chain_priority: Priority) -> Effects<C> {
        let CxCore {
            outgoing,
            apart,
            undo,
            reply,
            failed,
            touched,
            touched_all,
            ui,
            tasks,
            progress,
            chain,
            links,
            feedback,
            permissions_asked,
            ..
        } = core;
        let seen = chain.seen().clone();
        let opened =
            |link: OutsideLink| OpenedLink { url: link.url, origin: chain.origin().clone() };
        // `run_apart` sends are recorded with the others: the test reads
        // everything the command sent, and the order of each kind is kept.
        let sent = outgoing.into_iter().map(|out| out.command).chain(apart).collect();
        Effects {
            undo: undo.into_iter().map(downcast::<C>).collect(),
            reply,
            tasks: tasks.into_iter().map(|task| SpawnedTask::of(task, chain_priority)).collect(),
            progress,
            sent,
            touched,
            touched_all,
            failed,
            ui,
            chain: seen.commands,
            permissions: seen.used,
            links: links.into_iter().map(opened).collect(),
            feedback,
            asked: permissions_asked,
        }
    }

    /// The IDs of the commands the chain ran, in order from the first:
    /// this command alone, since what it sends is recorded and not run.
    /// [`TestApp::chains`](super::TestApp::chains) gives the whole chain's.
    #[must_use]
    pub fn chain(&self) -> Vec<&'static str> {
        self.chain.clone()
    }

    /// The identifiers of `dukui::command::uses` that the command's own
    /// work used, without its tasks', which do not run here.
    #[must_use]
    pub fn permissions(&self) -> Vec<&'static str> {
        self.permissions.clone()
    }

    /// Each address the command opened outside the app, in order.
    #[must_use]
    pub fn opened_links(&self) -> &[OpenedLink] {
        &self.links
    }

    /// The inverses the step holds, in the order recorded (an undo runs
    /// them in reverse); empty when nothing was recorded.
    #[must_use]
    pub fn undo_step(&self) -> &[C] {
        &self.undo
    }

    /// The value given to `cx.reply`, as the command's `returns` type;
    /// `None` if there was none.
    ///
    /// # Panics
    ///
    /// If the reply was another type than `T`.
    #[must_use]
    pub fn reply<T: Clone + 'static>(&self) -> Option<T> {
        let reply = self.reply.as_ref()?;
        match reply.downcast_ref::<T>() {
            Some(value) => Some(value.clone()),
            None => panic!("the reply is not a {}", std::any::type_name::<T>()),
        }
    }

    /// Each task `run` spawned, in the order spawned.
    #[must_use]
    pub fn tasks(&self) -> &[SpawnedTask] {
        &self.tasks
    }

    /// Each `cx.progress` report, in order.
    #[must_use]
    pub fn progress(&self) -> &[Report] {
        &self.progress
    }

    /// The commands of the group `G` sent to models or parts with
    /// `cx.send`, or queued with `cx.run_next` or `cx.run_apart`, in the
    /// order sent; a component's test names its model's group, as
    /// `sent::<NoteCommand>()`.
    #[must_use]
    pub fn sent<G: Commands>(&self) -> Vec<G> {
        self.sent
            .iter()
            .filter_map(|command| command.as_any().downcast_ref::<G>().cloned())
            .collect()
    }

    /// The keys of type `K` that a model's `run` marked with
    /// `cx.touched`, in order.
    #[must_use]
    pub fn touched<K: Clone + 'static>(&self) -> Vec<K> {
        self.touched.iter().filter_map(|key| key.downcast::<K>().cloned()).collect()
    }

    /// Whether `run` called `cx.touched_all`.
    #[must_use]
    pub fn touched_all(&self) -> bool {
        self.touched_all
    }

    /// The reason given to `cx.fail`, when the command failed.
    #[must_use]
    pub fn failed(&self) -> Option<Text> {
        self.failed.clone()
    }

    /// The text given to `cx.offer_undo`, when the command offered to undo
    /// its step and showed no note after it.
    #[must_use]
    pub fn undo_offer(&self) -> Option<Text> {
        self.bar().filter(|bar| bar.undo).map(|bar| bar.text.clone())
    }

    /// The text given to `cx.show_note`, when the command showed a note and
    /// offered no undo after it.
    #[must_use]
    pub fn note(&self) -> Option<Text> {
        self.bar().filter(|bar| !bar.undo).map(|bar| bar.text.clone())
    }

    /// What the bar at the window's foot was asked to show last.
    fn bar(&self) -> Option<&BarAsk> {
        self.ui.iter().rev().find_map(|call| match call {
            UiCall::Bar(bar) => Some(bar),
            _ => None,
        })
    }

    /// The texts given to `cx.announce`, in order.
    #[must_use]
    pub fn announcements(&self) -> Vec<Text> {
        let texts = self.ui.iter().filter_map(|call| match call {
            UiCall::Announce(text) => Some(text.clone()),
            _ => None,
        });
        texts.collect()
    }

    /// The sounds given to `cx.play_sound`, in order.
    #[must_use]
    pub fn sounds(&self) -> Vec<Sound> {
        let sounds = self.feedback.iter().filter_map(|given| match given {
            Feedback::Sound(sound) => Some(sound.clone()),
            Feedback::Haptic(_) => None,
        });
        sounds.collect()
    }

    /// The taps given to `cx.haptic`, in order.
    #[must_use]
    pub fn haptics(&self) -> Vec<Haptic> {
        let haptics = self.feedback.iter().filter_map(|given| match given {
            Feedback::Haptic(haptic) => Some(*haptic),
            Feedback::Sound(_) => None,
        });
        haptics.collect()
    }

    /// The kinds of permission the command asked for, in order, one that a
    /// client's or a page's chain was answered without a question included.
    #[must_use]
    pub fn permission_requests(&self) -> Vec<PermissionKind> {
        self.asked.clone()
    }

    /// The ID given to `cx.focus` last, when it is of type `I`.
    #[must_use]
    pub fn focus<I: Clone + 'static>(&self) -> Option<I> {
        self.ui.iter().rev().find_map(|call| match call {
            UiCall::Focus(name) => name.downcast::<I>().cloned(),
            _ => None,
        })
    }

    /// The names of type `N` given to `cx.picture_of`, in order.
    #[must_use]
    pub fn pictures_of<N: Clone + 'static>(&self) -> Vec<N> {
        self.ui
            .iter()
            .filter_map(|call| match call {
                UiCall::Picture(name, _) => name.downcast::<N>().cloned(),
                _ => None,
            })
            .collect()
    }

    /// The names of type `N` and the edges given to `cx.scroll_to`, in
    /// order.
    #[must_use]
    pub fn scrolls_to<N: Clone + 'static>(&self) -> Vec<(N, Edge)> {
        self.ui
            .iter()
            .filter_map(|call| match call {
                UiCall::ScrollTo { name, edge } => Some((name.downcast::<N>()?.clone(), (*edge)?)),
                _ => None,
            })
            .collect()
    }

    /// The keys of type `K` given to `cx.reveal` and `cx.scroll_to_row`, in
    /// order.
    #[must_use]
    pub fn reveals<K: Clone + 'static>(&self) -> Vec<K> {
        self.ui
            .iter()
            .filter_map(|call| match call {
                UiCall::Reveal { key, .. } => key.downcast::<K>().cloned(),
                _ => None,
            })
            .collect()
    }
}

impl<C> fmt::Debug for Effects<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Effects")
            .field("undo", &self.undo.len())
            .field("tasks", &self.tasks)
            .field("sent", &self.sent)
            .field("touched", &self.touched)
            .field("failed", &self.failed)
            .field("ui", &self.ui)
            .finish_non_exhaustive()
    }
}

/// Describes a task `run` spawned, which `testing::run` records and does not start.
#[derive(Debug)]
pub struct SpawnedTask {
    key: Option<(ElementKey, KeyMode)>,
    priority: Priority,
    reports_progress: bool,
}

impl SpawnedTask {
    fn of(task: TaskRecord, chain_priority: Priority) -> SpawnedTask {
        SpawnedTask {
            key: task.key,
            priority: task_priority(task.priority, chain_priority),
            reports_progress: task.reports_progress,
        }
    }

    /// The task's key, from `.latest` or `.replacing`, when it has one of
    /// type `K`.
    #[must_use]
    pub fn key<K: Clone + 'static>(&self) -> Option<K> {
        self.key.as_ref()?.0.downcast::<K>().cloned()
    }

    /// Whether the task's key is from `.latest`, which saving uses; false
    /// for a key from `.replacing` and for a task with no key.
    #[must_use]
    pub fn latest(&self) -> bool {
        matches!(self.key, Some((_, KeyMode::Latest)))
    }

    /// The priority the task runs at: the one it asked, or else its
    /// chain's.
    #[must_use]
    pub fn priority(&self) -> Priority {
        self.priority
    }

    /// Whether the task was spawned with a `Progress` (a `*_with_progress`
    /// call).
    #[must_use]
    pub fn reports_progress(&self) -> bool {
        self.reports_progress
    }
}
