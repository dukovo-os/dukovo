// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a running task shares with the UI thread, and the wrappers that
//! run its work.
//!
//! Every way back to the UI thread goes through the runtime's [`Inbox`]:
//! a task's output, a stream's items, a report, a panic, a sender's
//! command, and what a canceled task still owned, which the UI thread
//! drops (section 18.1). The wrappers set the task as the thread's
//! current one while its work runs, so what the work calls (`outbound`,
//! a parallel loop) knows its chain and its priority.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use futures_core::Stream;
use tokio::sync::oneshot;

use super::{Priority, Report};
use crate::FileError;
use crate::Text;
use crate::app::Folders;
use crate::chain::{Chain, Handed, Refusal, WorkOf};
use crate::command::AnyCommand;
use crate::context::Running;
use crate::ids::Address;
use crate::inspector::network::Sends;
use crate::pool::{self, Job, Role};
use crate::runtime::{Chosen, SignedIn};
use crate::stored::store::{FileId, Written};

/// A task's number in its runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TaskId(u64);

impl TaskId {
    pub(crate) fn new() -> TaskId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        TaskId(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

/// What comes back to the UI thread.
pub(crate) enum Event {
    /// A task's output.
    Finished { task: TaskId, output: Box<dyn Any + Send> },
    /// An item of a stream.
    Item { task: TaskId, item: Box<dyn Any + Send> },
    /// A stream ended.
    Ended { task: TaskId },
    /// A task has a new report.
    Reported { task: TaskId },
    /// A task panicked: the UI thread panics with it, as for a panic in
    /// `run` (section 25.3).
    Panicked(Box<dyn Any + Send>),
    /// What a canceled task still owned, to drop on the UI thread.
    Leftover(Box<dyn Any + Send>),
    /// A `Sender`'s command.
    Sent { owner: Address, command: Box<dyn AnyCommand>, sent: Sent },
    /// A task's work asks whether the marks `chain` met allow it to use
    /// `identifier`, as `dukui::outbound` does; the runtime answers with
    /// its refusal, if any.
    MayUse {
        chain: Arc<Chain>,
        work: WorkOf,
        identifier: &'static str,
        answer: oneshot::Sender<Option<Refusal>>,
    },
    /// The person is done with the desktop's chooser over a window.
    Chosen(Chosen),
    /// The person is done with the system's window of a sign-in.
    SignedIn(SignedIn),
    /// The write of one of the app's stored files ended, or a look at it.
    Stored { file: FileId, written: Result<Written, FileError> },
    /// Another program may have written one of the app's stored files.
    StoredTouched,
}

/// What a sender's sends take from the command it was made in.
#[derive(Clone, Default)]
pub(crate) enum MadeIn {
    /// Nothing: that was the person's.
    #[default]
    Person,
    /// They go on in its chain, which leaves marks: a client's or a page's,
    /// or one such a chain set going apart.
    Chain(Arc<Chain>),
    /// Each begins a chain of the app's own that met the marks that one had.
    App(Handing),
}

/// The marks a chain had met as the command that made a sender ended: set
/// then, and read as a send arrives.
pub(crate) type Handing = Arc<OnceLock<Handed>>;

/// Whose words a sender's command may hold, for the runtime to give it a
/// chain.
pub(crate) struct Sent {
    pub(crate) made: MadeIn,
    /// The chain whose work sent it: a task's, or the one a `run` is in.
    pub(crate) within: Option<Running>,
}

/// The queue of what comes back to the UI thread, with how to wake it.
#[derive(Default)]
pub(crate) struct Inbox {
    events: Mutex<VecDeque<Event>>,
    arrived: Condvar,
    /// The runtime ended, so nothing takes what comes back.
    ended: AtomicBool,
    wake: OnceLock<Box<dyn Fn() + Send + Sync>>,
    folders: OnceLock<Folders>,
    /// What the inspector shows of the app's sends.
    pub(crate) sends: Sends,
    /// Git's settings as a test has them.
    #[cfg(feature = "testing")]
    pub(crate) git: crate::testing::GitDouble,
    /// The folders that an app works in no more, as a test has them.
    #[cfg(feature = "testing")]
    pub(crate) back: crate::testing::BackDouble,
}

impl Inbox {
    /// Sets the app's folders, once, as the app starts.
    pub(crate) fn set_folders(&self, folders: Folders) {
        let first = self.folders.set(folders).is_ok();
        debug_assert!(first, "an app's folders are set once");
    }

    /// The folders of the app this is the inbox of, for its tasks.
    pub(crate) fn folders(&self) -> Option<&Folders> {
        self.folders.get()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<Event>> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn push(&self, event: Event) {
        let mut events = self.lock();
        if self.has_ended() {
            return;
        }
        let first = events.is_empty();
        events.push_back(event);
        drop(events);
        self.arrived.notify_all();
        if first && let Some(wake) = self.wake.get() {
            wake();
        }
    }

    /// The runtime ends: what no one took is dropped, so a task that waits
    /// for an answer hears that there is none, and so is what comes after.
    pub(crate) fn end(&self) {
        let mut events = self.lock();
        self.ended.store(true, Ordering::Release);
        let left = std::mem::take(&mut *events);
        // What it drops may be the app's own, and reach the inbox.
        drop(events);
        drop(left);
    }

    /// Whether the runtime ended.
    pub(crate) fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Everything that came back, oldest first.
    pub(crate) fn take(&self) -> VecDeque<Event> {
        std::mem::take(&mut *self.lock())
    }

    /// Whether something came back that nothing has taken.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn has_events(&self) -> bool {
        !self.lock().is_empty()
    }

    /// Waits until something comes back, or until `deadline`; returns
    /// whether something did.
    pub(crate) fn wait_until(&self, deadline: Instant) -> bool {
        let mut events = self.lock();
        while events.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left == Duration::ZERO {
                return false;
            }
            events =
                self.arrived.wait_timeout(events, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    /// Sets how a push wakes the UI thread's event loop: once, by the
    /// window host.
    pub(crate) fn set_wake(&self, wake: Box<dyn Fn() + Send + Sync>) {
        // The launch sets it once; a second setting keeps the first.
        let _ = self.wake.set(wake);
    }
}

/// What one started task shares with the UI thread.
pub(crate) struct TaskShared {
    pub(crate) id: TaskId,
    pub(crate) priority: Priority,
    pub(crate) chain: Arc<Chain>,
    /// The command that spawned it.
    work: WorkOf,
    inbox: Arc<Inbox>,
    canceled: AtomicBool,
    /// Whether the person stopped the client it works for.
    held: AtomicBool,
    /// What its future or stream does: [`AT_WORK`], [`WOKEN`] or [`IDLE`].
    activity: AtomicU8,
    /// Whether what it waits for is told by the system whenever it comes, as
    /// a frame of a capture is, and not work that ends by itself.
    listens: AtomicBool,
    waker: Mutex<Option<Waker>>,
    report: Mutex<Option<Report>>,
    /// The part done by the newest report, and what the newest with words
    /// said the task is doing.
    said: Mutex<Report>,
    /// A report waits for the UI thread to take it.
    reported: AtomicBool,
    /// The stream's items the UI thread has not taken yet.
    untaken: AtomicUsize,
}

/// A task's future or stream is polled, or is to be for the first time.
const AT_WORK: u8 = 0;
/// It was woken, and is polled again soon.
const WOKEN: u8 = 1;
/// Its last poll found nothing to go on with, and nothing woke it since.
const IDLE: u8 = 2;

/// How many items of a stream wait for the UI thread before the stream
/// itself waits: a stream that gives more than the app's `run` takes is
/// read no faster than that, so a peer that sends too fast is held back by
/// its connection, and the window still draws between two lots.
pub(crate) const MOST_UNTAKEN: usize = 64;

/// How many items of a stream that is always ready are sent, where the UI
/// thread keeps up with them, before the other tasks of its thread get
/// their turn.
const ITEMS_A_TURN: usize = 256;

/// Wakes a task's future or stream, and notes that it did.
struct Rouse {
    task: Weak<TaskShared>,
    waker: Waker,
}

impl Wake for Rouse {
    fn wake(self: Arc<Self>) {
        if let Some(task) = self.task.upgrade() {
            task.activity.store(WOKEN, Ordering::Release);
        }
        self.waker.wake_by_ref();
    }
}

impl TaskShared {
    pub(crate) fn new(
        id: TaskId,
        priority: Priority,
        chain: Arc<Chain>,
        work: WorkOf,
        inbox: Arc<Inbox>,
    ) -> Arc<TaskShared> {
        Arc::new(TaskShared {
            id,
            priority,
            chain,
            work,
            inbox,
            canceled: AtomicBool::new(false),
            held: AtomicBool::new(false),
            activity: AtomicU8::new(AT_WORK),
            listens: AtomicBool::new(false),
            waker: Mutex::new(None),
            report: Mutex::new(None),
            said: Mutex::new(Report::new(None, None)),
            reported: AtomicBool::new(false),
            untaken: AtomicUsize::new(0),
        })
    }

    pub(crate) fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }

    pub(crate) fn is_held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    /// The person stopped the client it works for. It is canceled right
    /// after, and whoever sees that finds this said.
    pub(crate) fn hold(&self) {
        self.held.store(true, Ordering::Release);
    }

    /// Whether it waits for something that has not come.
    pub(crate) fn is_idle(&self) -> bool {
        self.activity.load(Ordering::Acquire) == IDLE
    }

    /// Whether it waits for what may never come ([`listens`]).
    pub(crate) fn is_listening(&self) -> bool {
        self.is_idle() && self.listens.load(Ordering::Acquire)
    }

    /// Cancels the task: a closure sees it through `is_canceled`, and a
    /// future is woken so that it ends at its next poll.
    pub(crate) fn cancel(&self) {
        self.canceled.store(true, Ordering::Release);
        let waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// What the task last said it is doing, if it said.
    pub(crate) fn said(&self) -> Option<Text> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).text().cloned()
    }

    /// The part done that the task last told, if it told one.
    pub(crate) fn fraction(&self) -> Option<f64> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).fraction()
    }

    pub(crate) fn report(&self, report: Report) {
        {
            let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
            let text = report.text().cloned().or_else(|| said.text().cloned());
            *said = Report::new(report.fraction(), text);
        }
        *self.report.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
        if !self.reported.swap(true, Ordering::AcqRel) {
            self.inbox.push(Event::Reported { task: self.id });
        }
    }

    /// The newest report, which the UI thread takes once a batch.
    pub(crate) fn take_report(&self) -> Option<Report> {
        self.reported.store(false, Ordering::Release);
        self.report.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The UI thread took an item, which lets a stream that waited for room
    /// go on.
    pub(crate) fn item_taken(&self) {
        if self.untaken.fetch_sub(1, Ordering::AcqRel) == MOST_UNTAKEN {
            let waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }

    fn finish(&self, output: Box<dyn Any + Send>) {
        self.inbox.push(Event::Finished { task: self.id, output });
    }

    fn leftover(&self, owned: Box<dyn Any + Send>) {
        self.inbox.push(Event::Leftover(owned));
    }

    fn panicked(&self, panic: Box<dyn Any + Send>) {
        self.inbox.push(Event::Panicked(panic));
    }

    /// Runs `work` with this task as the thread's current one.
    fn within<T>(self: &Arc<Self>, work: impl FnOnce() -> T) -> T {
        struct Restore(Option<Arc<TaskShared>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.with(|current| *current.borrow_mut() = self.0.take());
            }
        }
        let last = CURRENT.with(|current| current.borrow_mut().replace(Arc::clone(self)));
        let _restore = Restore(last);
        work()
    }

    /// The pool job that runs `work`, a closure task's, and passes on its
    /// output or its panic. A job that starts after its task was canceled
    /// runs nothing and sends the closure back to be dropped.
    pub(crate) fn job(
        self: Arc<Self>,
        work: Box<dyn FnOnce() -> Box<dyn Any + Send> + Send>,
    ) -> Job {
        Box::new(move || {
            if self.is_canceled() {
                self.leftover(Box::new(work));
                return;
            }
            match self.within(|| panic::catch_unwind(AssertUnwindSafe(work))) {
                Ok(output) => self.finish(output),
                Err(panic) => self.panicked(panic),
            }
        })
    }

    /// A future for the async runtime that awaits `future` as this task.
    pub(crate) fn watched(
        self: Arc<Self>,
        future: Pin<Box<dyn Future<Output = Box<dyn Any + Send>> + Send>>,
    ) -> impl Future<Output = ()> + Send + 'static {
        Watched { work: Some(Polled::Future(future)), task: self, waker: None }
    }

    /// A future for the async runtime that sends each item of `stream`.
    pub(crate) fn streamed(
        self: Arc<Self>,
        stream: Pin<Box<dyn Stream<Item = Box<dyn Any + Send>> + Send>>,
    ) -> impl Future<Output = ()> + Send + 'static {
        Watched { work: Some(Polled::Stream(stream)), task: self, waker: None }
    }
}

impl fmt::Debug for TaskShared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskShared")
            .field("id", &self.id)
            .field("priority", &self.priority)
            .field("canceled", &self.is_canceled())
            .finish_non_exhaustive()
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<TaskShared>>> = const { RefCell::new(None) };
}

/// The chain of a task whose work runs on a thread, the command it is the
/// work of, and its runtime's inbox.
pub(crate) type CurrentWork = (Arc<Chain>, WorkOf, Arc<Inbox>);

/// The one whose work runs on this thread now.
pub(crate) fn current_work() -> Option<CurrentWork> {
    CURRENT.with(|current| {
        let current = current.borrow();
        let task = current.as_ref()?;
        Some((Arc::clone(&task.chain), task.work, Arc::clone(&task.inbox)))
    })
}

/// The inbox of the runtime whose task runs on this thread now.
pub(crate) fn current_inbox() -> Option<Arc<Inbox>> {
    CURRENT.with(|current| current.borrow().as_ref().map(|task| Arc::clone(&task.inbox)))
}

/// The work polled on this thread waits for what the system tells whenever
/// it comes: a task of it is at rest until then, and a test does not wait
/// for its end.
pub(crate) fn listens() {
    CURRENT.with(|current| {
        if let Some(task) = current.borrow().as_ref() {
            task.listens.store(true, Ordering::Release);
        }
    });
}

enum Polled {
    Future(Pin<Box<dyn Future<Output = Box<dyn Any + Send>> + Send>>),
    Stream(Pin<Box<dyn Stream<Item = Box<dyn Any + Send>> + Send>>),
}

/// An async task as the async runtime polls it.
struct Watched {
    work: Option<Polled>,
    task: Arc<TaskShared>,
    /// The async runtime's waker, and the [`Rouse`] made of it.
    waker: Option<(Waker, Waker)>,
}

impl Watched {
    /// The waker the work is polled with, for the runtime's `waker`.
    fn rouse(&mut self, waker: &Waker) -> Waker {
        if let Some((of, rouse)) = &self.waker
            && of.will_wake(waker)
        {
            return rouse.clone();
        }
        let rouse = Rouse { task: Arc::downgrade(&self.task), waker: waker.clone() };
        let rouse = Waker::from(Arc::new(rouse));
        self.waker = Some((waker.clone(), rouse.clone()));
        rouse
    }
}

impl Future for Watched {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        let rouse = this.rouse(context.waker());
        let context = &mut Context::from_waker(&rouse);
        // The waker is stored before the cancel is read, so a cancel
        // either is seen now or wakes the task to see it.
        {
            let mut waker = this.task.waker.lock().unwrap_or_else(PoisonError::into_inner);
            match &*waker {
                Some(stored) if stored.will_wake(context.waker()) => {}
                _ => *waker = Some(context.waker().clone()),
            }
        }
        if this.task.is_canceled() {
            if let Some(work) = this.work.take() {
                this.task.leftover(Box::new(work));
            }
            return Poll::Ready(());
        }
        let Some(work) = this.work.as_mut() else { return Poll::Ready(()) };
        let task = Arc::clone(&this.task);
        task.activity.store(AT_WORK, Ordering::Release);
        task.listens.store(false, Ordering::Release);
        let polled = pool::with_role(Role::Async, task.priority, || {
            task.within(|| {
                panic::catch_unwind(AssertUnwindSafe(|| poll_work(work, &task, context)))
            })
        });
        match polled {
            Ok(Poll::Pending) => {
                // Not if it was woken as it was polled.
                let _ = task.activity.compare_exchange(
                    AT_WORK,
                    IDLE,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
                Poll::Pending
            }
            Ok(Poll::Ready(output)) => {
                this.work = None;
                match output {
                    Some(output) => task.finish(output),
                    None => task.inbox.push(Event::Ended { task: task.id }),
                }
                Poll::Ready(())
            }
            Err(panic) => {
                if let Some(work) = this.work.take() {
                    task.leftover(Box::new(work));
                }
                task.panicked(panic);
                Poll::Ready(())
            }
        }
    }
}

/// Polls a future to its output, or a stream to its end, sending its
/// items as they come, while the UI thread keeps up with them.
fn poll_work(
    work: &mut Polled,
    task: &TaskShared,
    context: &mut Context<'_>,
) -> Poll<Option<Box<dyn Any + Send>>> {
    match work {
        Polled::Future(future) => future.as_mut().poll(context).map(Some),
        Polled::Stream(stream) => {
            for _ in 0..ITEMS_A_TURN {
                if task.is_canceled() {
                    break;
                }
                // The waker was stored before this poll, so an item taken
                // from now on wakes it.
                if task.untaken.load(Ordering::Acquire) >= MOST_UNTAKEN {
                    return Poll::Pending;
                }
                match stream.as_mut().poll_next(context) {
                    Poll::Ready(Some(item)) => {
                        task.untaken.fetch_add(1, Ordering::AcqRel);
                        task.inbox.push(Event::Item { task: task.id, item });
                    }
                    Poll::Ready(None) => return Poll::Ready(None),
                    Poll::Pending => return Poll::Pending,
                }
            }
            // Its turn is over, or it was canceled and ends at its next
            // poll.
            context.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

/// A stream whose items are boxed as the UI thread takes them.
pub(super) struct Items<S>(pub(super) Pin<Box<S>>);

impl<S> Stream for Items<S>
where
    S: Stream,
    S::Item: Send + 'static,
{
    type Item = Box<dyn Any + Send>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.as_mut().poll_next(context).map(|item| item.map(|item| Box::new(item) as _))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::WorkOf;

    /// Counts how often it is woken.
    #[derive(Default)]
    struct Woken(AtomicUsize);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// A hundred items, each there as it is asked for.
    struct Hundred(u32);

    impl Stream for Hundred {
        type Item = u32;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<u32>> {
            self.0 += 1;
            Poll::Ready((self.0 <= 100).then_some(self.0))
        }
    }

    #[test]
    fn a_stream_is_read_no_faster_than_the_ui_thread_takes_its_items() {
        let inbox = Arc::new(Inbox::default());
        let chain = Arc::new(Chain::of_app("test"));
        let task = TaskShared::new(
            TaskId::new(),
            Priority::Utility,
            chain,
            WorkOf::start(),
            Arc::clone(&inbox),
        );
        let items = Box::pin(Items(Box::pin(Hundred(0))));
        let mut running = Box::pin(Arc::clone(&task).streamed(items));
        let woken = Arc::new(Woken::default());
        let waker = Waker::from(Arc::clone(&woken));
        let mut context = Context::from_waker(&waker);
        assert!(running.as_mut().poll(&mut context).is_pending());
        assert!(running.as_mut().poll(&mut context).is_pending(), "it waits for room");
        assert!(task.is_idle());
        let taken = inbox.take().len();
        assert_eq!(taken, MOST_UNTAKEN);
        assert_eq!(woken.0.load(Ordering::Relaxed), 0);
        for _ in 0..taken {
            task.item_taken();
        }
        assert_eq!(woken.0.load(Ordering::Relaxed), 1, "woken by the first item taken");
        assert!(!task.is_idle(), "it has more to give");
        assert!(running.as_mut().poll(&mut context).is_ready());
        assert_eq!(inbox.take().len(), 100 - MOST_UNTAKEN + 1, "the rest, and its end");
    }
}
