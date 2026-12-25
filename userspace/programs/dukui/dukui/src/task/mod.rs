// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tasks: the work a command starts off the UI thread (sections 18.1 to
//! 18.5 of the design, ADR 1028), and the values they hand back.
//!
//! `cx.spawn` and its kin record a task in the `cx`; the runtime starts it
//! after the frame that shows the command's change (`tasks.rs`), on the
//! async runtime or a pool, wrapped so that its result, its items, its
//! progress and its panic come back through the runtime's `Inbox` and
//! that what it owns is dropped on the UI thread (`shared.rs`). When a task
//! misbehaves, `tasks::Tasks` holds what the runtime knows of it.

mod held;
#[cfg(test)]
mod run_tests;
mod shared;
pub(crate) mod tasks;

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::hash::Hash;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_core::Stream;

pub(crate) use shared::{
    CurrentWork, Event, Handing, Inbox, MadeIn, Sent, TaskId, TaskShared, current_inbox,
    current_work,
};
pub(crate) use tasks::TaskLook;

use crate::command::AnyCommand;
use crate::context;
use crate::ids::Address;
use crate::key::ElementKey;
use crate::subscription::stream::Flow;
use crate::{Commands, Text};

/// How soon a task's work is wanted. Each priority runs on threads of its
/// own class, so a raise moves queued work to the higher threads and never
/// changes a running thread's class (ADR 1028).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// DukUI's UI and render threads, and a full-screen game's renderer
    /// while it is in front. A task given it runs as `UserInitiated`, and
    /// a debug build says so once, so no app work holds up typing or a
    /// frame.
    Interactive,
    /// Work the person asked for and waits on: an open, a save, an
    /// export. A command's task has it unless the command says otherwise.
    #[default]
    UserInitiated,
    /// Work the person knows of but does not wait on, with progress: an
    /// import, a sync.
    Utility,
    /// Work nobody waits on: an index, a cleanup. It runs only on time the
    /// machine has to spare.
    Background,
}

impl Priority {
    /// Every priority, the most urgent first.
    pub(crate) const ALL: [Priority; 4] =
        [Priority::Interactive, Priority::UserInitiated, Priority::Utility, Priority::Background];

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// Why a task ended without its result: the command that its `on_end`
/// maker receives.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TaskEnd {
    /// `cx.cancel` or `cx.cancel_with` stopped it, for the reason a person
    /// reads.
    Canceled(Text),
    /// A newer task with its `.replacing` key stopped it, or a `.latest`
    /// one dropped it before it ran.
    Replaced,
    /// The script or client whose call it was tied to canceled the call.
    CallerCanceled,
}

/// A task's progress report, which `.on_progress` hands its owner: how far
/// it is, when it knows, and what it is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    fraction: Option<f64>,
    text: Option<Text>,
}

impl Report {
    /// A report of `fraction` done, from 0 to 1, or of progress whose end
    /// is unknown when `None`, with what the task is doing, if it says.
    /// A fraction out of range or not a number is held to 0 to 1.
    pub(crate) fn new(fraction: Option<f64>, text: Option<Text>) -> Report {
        let fraction =
            fraction.map(|fraction| if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) });
        Report { fraction, text }
    }

    /// How much is done, from 0 to 1, when the task knows.
    #[must_use]
    pub fn fraction(&self) -> Option<f64> {
        self.fraction
    }

    /// What the task is doing, when it says: "Copying 12 of 40 photos".
    #[must_use]
    pub fn text(&self) -> Option<&Text> {
        self.text.as_ref()
    }
}

/// What a long task reports through: how far it has come, and whether it
/// was canceled. It is `Send`, `Sync` and `Clone`, so the pieces of a
/// parallel loop can share it.
#[derive(Clone)]
pub struct Progress {
    task: Arc<TaskShared>,
}

impl Progress {
    pub(crate) fn new(task: Arc<TaskShared>) -> Progress {
        Progress { task }
    }

    /// Says the work is `fraction` done, from 0 to 1, and what it is doing
    /// now. DukUI passes on the newest report at most once a frame.
    pub fn report(&self, fraction: f64, text: Text) {
        self.task.report(Report::new(Some(fraction), Some(text)));
    }

    /// Says what the work is doing, when how far it has come is unknown.
    pub fn report_text(&self, text: Text) {
        self.task.report(Report::new(None, Some(text)));
    }

    /// Whether the task was canceled: a blocking or computing closure
    /// checks it between pieces of its work and stops, since nothing can
    /// stop it from outside. An async task needs no check: it stops at
    /// its next `.await`.
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        self.task.is_canceled()
    }
}

impl fmt::Debug for Progress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Progress").field("canceled", &self.is_canceled()).finish()
    }
}

/// Sends its owner commands from any thread, in the order sent: from a
/// library's callback, a thread the app made, or a task that produces
/// results as it goes. Made by `cx.sender()`.
///
/// DukUI holds what is sent in the work of a client's or a page's request,
/// in a `run` or a task, to what the person allowed them. It cannot tell
/// whose words a thread of the app's own sends, or a library's callback:
/// such a sender carries only what the command that made it had met. Give
/// what a client asked for to a task and not to a thread.
pub struct Sender<C> {
    inbox: Arc<Inbox>,
    owner: Address,
    life: Arc<AtomicBool>,
    made: MadeIn,
    command: PhantomData<fn(C)>,
}

impl<C: Commands> Sender<C> {
    pub(crate) fn new(
        inbox: Arc<Inbox>,
        owner: Address,
        life: Arc<AtomicBool>,
        made: MadeIn,
    ) -> Sender<C> {
        Sender { inbox, owner, life, made, command: PhantomData }
    }

    /// Sends `command` to the owner. Returns `false`, sending nothing,
    /// once the owner has ended.
    pub fn send(&self, command: C) -> bool {
        if !self.life.load(Ordering::Acquire) {
            return false;
        }
        let task = current_work().map(|(chain, work, _)| (chain, work.id));
        let within = task.or_else(context::running);
        self.inbox.push(Event::Sent {
            owner: self.owner,
            command: Box::new(command),
            sent: Sent { made: self.made.clone(), within },
        });
        true
    }
}

impl<C> Clone for Sender<C> {
    fn clone(&self) -> Sender<C> {
        Sender {
            inbox: Arc::clone(&self.inbox),
            owner: self.owner,
            life: Arc::clone(&self.life),
            made: self.made.clone(),
            command: PhantomData,
        }
    }
}

impl<C> fmt::Debug for Sender<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sender")
            .field("owner_ended", &!self.life.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

/// A task just spawned, whose key, priority and endings may still be set.
pub struct Spawning<'a, C> {
    task: &'a mut TaskRecord,
    command: PhantomData<fn(C) -> C>,
}

impl<'a, C: Commands> Spawning<'a, C> {
    pub(crate) fn new(task: &'a mut TaskRecord) -> Spawning<'a, C> {
        Spawning { task, command: PhantomData }
    }

    /// Cancels an earlier task of this owner's with `key`, running or
    /// waiting, for "only the latest search counts". A key is any value
    /// that is `Hash`, `Eq` and `Send`; keys belong to the component or
    /// model that spawns the task.
    pub fn replacing<K: Hash + Eq + Send + fmt::Debug + 'static>(&mut self, key: K) -> &mut Self {
        self.task.key = Some((ElementKey::new(key), KeyMode::Replacing));
        self
    }

    /// Runs this task after the one with `key` that is running ends, and
    /// replaces one still waiting, which is dropped without running. For
    /// saving: a write is never stopped halfway, and only the newest state
    /// is written. A `.latest` task is not canceled when its owner ends,
    /// and the app waits for it before it exits.
    pub fn latest<K: Hash + Eq + Send + fmt::Debug + 'static>(&mut self, key: K) -> &mut Self {
        self.task.key = Some((ElementKey::new(key), KeyMode::Latest));
        self
    }

    /// Runs the task at `priority` instead of the one its chain gives.
    pub fn priority(&mut self, priority: Priority) -> &mut Self {
        self.task.priority = Some(priority);
        self
    }

    /// Sends each report of the task's `Progress` to its owner too, as the
    /// command `make` builds, at most once a frame.
    pub fn on_progress(&mut self, mut make: impl FnMut(Report) -> C + 'static) -> &mut Self {
        self.task.on_progress = Some(Box::new(move |report| Box::new(make(report))));
        self
    }

    /// Sends the owner the command `make` builds when the task ends with
    /// no result: canceled, replaced, or canceled by the caller it was
    /// tied to. It is queued at that moment, ahead of anything sent after.
    pub fn on_end(&mut self, make: impl FnOnce(TaskEnd) -> C + 'static) -> &mut Self {
        self.task.on_end = Some(Box::new(move |end| Box::new(make(end))));
        self
    }
}

impl<C> fmt::Debug for Spawning<'_, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spawning").field("task", &self.task).finish()
    }
}

/// What a task's key does to another task of its owner with the same key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyMode {
    Replacing,
    Latest,
}

/// Where a task's work runs, made when the task starts.
pub(crate) enum Work {
    Async(Pin<Box<dyn Future<Output = Box<dyn Any + Send>> + Send>>),
    Stream(Pin<Box<dyn Stream<Item = Box<dyn Any + Send>> + Send>>),
    Compute(Box<dyn FnOnce() -> Box<dyn Any + Send> + Send>),
    Blocking(Box<dyn FnOnce() -> Box<dyn Any + Send> + Send>),
}

/// Makes a task's work as it starts, given its `Progress`.
pub(crate) type Begin = Box<dyn FnOnce(Progress) -> Work>;

/// Makes the owner's command from a task's output (or, for a stream, from
/// each item).
pub(crate) enum Make {
    Once(MakeOnce),
    Each(MakeEach),
    /// The items are a subscription's stream's, for the runtime to take.
    Flow,
    /// The one command was made.
    Made,
}

/// Makes the owner's command from a task's output, or none when the task's
/// result needs no `run`: the output was taken in where it ends, and only
/// the owner's view is built again.
pub(crate) type MakeOnce = Box<dyn FnOnce(Box<dyn Any + Send>) -> Option<Box<dyn AnyCommand>>>;
/// Makes the owner's command from each item of a stream.
pub(crate) type MakeEach = Box<dyn FnMut(Box<dyn Any + Send>) -> Box<dyn AnyCommand>>;
/// Makes the owner's command from a report.
pub(crate) type OnProgress = Box<dyn FnMut(Report) -> Box<dyn AnyCommand>>;
/// Makes the owner's command from a task's end without a result.
pub(crate) type OnEnd = Box<dyn FnOnce(TaskEnd) -> Box<dyn AnyCommand>>;

/// What makes one value on another thread, for work of DukUI's own and a
/// query's answer.
pub enum Making<O> {
    /// A future, on the async runtime.
    Awaits(Pin<Box<dyn Future<Output = O> + Send>>),
    /// A closure that waits in the kernel, on the blocking pool.
    Blocks(Box<dyn FnOnce() -> O + Send>),
}

impl<O: 'static> Making<O> {
    /// The same with what `make` makes of the value, on the same thread.
    pub(crate) fn then<P>(self, make: impl FnOnce(O) -> P + Send + 'static) -> Making<P> {
        match self {
            Making::Awaits(task) => Making::Awaits(Box::pin(async move { make(task.await) })),
            Making::Blocks(work) => Making::Blocks(Box::new(move || make(work()))),
        }
    }
}

/// A task as `run` or `start` spawned it, before the runtime takes it.
pub(crate) struct TaskRecord {
    pub(crate) begin: Begin,
    pub(crate) make: Make,
    /// Spawned with a `Progress` (a `*_with_progress` call).
    pub(crate) reports_progress: bool,
    pub(crate) key: Option<(ElementKey, KeyMode)>,
    pub(crate) priority: Option<Priority>,
    pub(crate) on_progress: Option<OnProgress>,
    pub(crate) on_end: Option<OnEnd>,
    /// The label of the command that spawned a `.latest` write, which
    /// names the write if it is still waiting when the windows are gone.
    pub(crate) label: Option<Text>,
}

impl TaskRecord {
    fn new(begin: Begin, make: Make, reports_progress: bool) -> TaskRecord {
        TaskRecord {
            begin,
            make,
            reports_progress,
            key: None,
            priority: None,
            on_progress: None,
            on_end: None,
            label: None,
        }
    }

    /// A task that awaits a future.
    pub(crate) fn future<C, F, V>(
        begin: impl FnOnce(Progress) -> F + 'static,
        make: impl FnOnce(V) -> C + 'static,
        reports_progress: bool,
    ) -> TaskRecord
    where
        C: Commands,
        F: Future + Send + 'static,
        F::Output: Into<V> + Send + 'static,
    {
        let begin: Begin = Box::new(move |progress| {
            let future = begin(progress);
            Work::Async(Box::pin(async move { Box::new(future.await) as Box<dyn Any + Send> }))
        });
        TaskRecord::new(
            begin,
            make_landing::<C, F::Output, V>(move |output| Some(make(output))),
            reports_progress,
        )
    }

    /// A task that runs a closure on a pool: the CPU pool when
    /// `computes`, the blocking pool when not.
    pub(crate) fn closure<C, W, O, V>(
        computes: bool,
        work: W,
        make: impl FnOnce(V) -> C + 'static,
        reports_progress: bool,
    ) -> TaskRecord
    where
        C: Commands,
        W: FnOnce(Progress) -> O + Send + 'static,
        O: Into<V> + Send + 'static,
    {
        TaskRecord::landing(computes, work, move |output| Some(make(output)), reports_progress)
    }

    /// A task that runs a closure on a pool, as [`TaskRecord::closure`]
    /// does, whose `land` takes the output in on the UI thread and gives
    /// the owner's command, if it needs one.
    pub(crate) fn landing<C, W, O, V>(
        computes: bool,
        work: W,
        land: impl FnOnce(V) -> Option<C> + 'static,
        reports_progress: bool,
    ) -> TaskRecord
    where
        C: Commands,
        W: FnOnce(Progress) -> O + Send + 'static,
        O: Into<V> + Send + 'static,
    {
        let begin: Begin = Box::new(move |progress| {
            let work: Box<dyn FnOnce() -> Box<dyn Any + Send> + Send> =
                Box::new(move || Box::new(work(progress)) as Box<dyn Any + Send>);
            if computes { Work::Compute(work) } else { Work::Blocking(work) }
        });
        TaskRecord::new(begin, make_landing::<C, O, V>(land), reports_progress)
    }

    /// A task of DukUI's own, which hands what `work` makes to `land`: no
    /// command of the app's hears it.
    pub(crate) fn own<O: Send + 'static>(
        work: Making<O>,
        land: impl FnOnce(O) + 'static,
    ) -> TaskRecord {
        let begin: Begin =
            Box::new(move |_| match work.then(|output| Box::new(output) as Box<dyn Any + Send>) {
                Making::Awaits(task) => Work::Async(task),
                Making::Blocks(work) => Work::Blocking(work),
            });
        let make = Make::Once(Box::new(move |output: Box<dyn Any + Send>| {
            land(unbox::<O>(output));
            None
        }));
        TaskRecord::new(begin, make, false)
    }

    /// A task that sends each item of a stream.
    pub(crate) fn stream<C, S, V>(stream: S, mut make: impl FnMut(V) -> C + 'static) -> TaskRecord
    where
        C: Commands,
        S: Stream + Send + 'static,
        S::Item: Into<V> + Send + 'static,
    {
        let begin: Begin =
            Box::new(move |_| Work::Stream(Box::pin(shared::Items(Box::pin(stream)))));
        let make = Make::Each(Box::new(move |item: Box<dyn Any + Send>| {
            Box::new(make(unbox::<S::Item>(item).into())) as Box<dyn AnyCommand>
        }));
        TaskRecord::new(begin, make, false)
    }
}

impl TaskRecord {
    /// A task that runs a subscription's stream.
    pub(crate) fn flow(flow: Flow) -> TaskRecord {
        let begin: Begin = Box::new(move |_| Work::Stream(Box::pin(shared::Items(Box::pin(flow)))));
        TaskRecord::new(begin, Make::Flow, false)
    }
}

impl fmt::Debug for TaskRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskRecord")
            .field("key", &self.key)
            .field("priority", &self.priority)
            .field("reports_progress", &self.reports_progress)
            .finish_non_exhaustive()
    }
}

fn make_landing<C, O, V>(land: impl FnOnce(V) -> Option<C> + 'static) -> Make
where
    C: Commands,
    O: Into<V> + Send + 'static,
{
    Make::Once(Box::new(move |output: Box<dyn Any + Send>| {
        land(unbox::<O>(output).into()).map(|command| Box::new(command) as Box<dyn AnyCommand>)
    }))
}

/// A task's output, which its own wrapper boxed as an `O`.
fn unbox<O: 'static>(output: Box<dyn Any + Send>) -> O {
    match output.downcast::<O>() {
        Ok(output) => *output,
        Err(_) => unreachable!("a task's wrapper boxes the output its maker takes"),
    }
}

crate::recording::kept::own_record!(Report { fraction, text });

crate::recording::kept::own_variants!(TaskEnd { Replaced, CallerCanceled; Canceled(why) });

#[cfg(test)]
mod tests {
    use super::{Priority, Report};
    use crate::Text;

    #[test]
    fn priorities_order_from_most_wanted() {
        assert!(Priority::Interactive < Priority::UserInitiated);
        assert!(Priority::Utility < Priority::Background);
        assert_eq!(Priority::default(), Priority::UserInitiated);
    }

    #[test]
    fn a_report_holds_its_fraction_in_range() {
        assert_eq!(Report::new(Some(1.5), None).fraction(), Some(1.0));
        assert_eq!(Report::new(Some(-0.5), None).fraction(), Some(0.0));
        assert_eq!(Report::new(Some(f64::NAN), None).fraction(), Some(0.0));
        let unknown = Report::new(None, Some(Text::message("copying")));
        assert_eq!(unknown.fraction(), None);
        assert_eq!(unknown.text(), Some(&Text::message("copying")));
    }
}
