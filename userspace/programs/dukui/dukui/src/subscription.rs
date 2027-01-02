// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Subscriptions: inputs that last as long as the state says (section
//! 18.2 of the design).
//!
//! DukUI reads a component's or a model's `subscriptions` after it starts,
//! after each of its views (a model's after each command) and when a
//! system value, a model or a part that they read changes, compares the
//! list with the last, starts the new ones and stops those that are gone.
//! Two are the same when what they follow and their `.key` match, with
//! `make` left out: one that stays the same keeps running and takes the new
//! `make` and options.
//!
//! `changes` and `changed_keys` follow a model, `every` and `at` the clock
//! (`runtime/timers.rs` keeps when each is due), `system::events` what
//! changes of the system, and [`stream`], [`service`], [`watch`] and
//! [`watch_tree`] what
//! comes from outside the app, by tasks (`runtime/flows.rs`). A subscriber
//! that hears nothing: the runtime's `read_subscriptions` is where one
//! starts and stops.

mod backoff;
pub(crate) mod stream;
mod watch_tree;

use std::any::{Any, TypeId};
use std::cell::Cell;
use std::fmt;
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::shell::ShellEvent;

use crate::command::AnyCommand;
use crate::ids::ModelId;
use crate::key::{ElementKey, ModelKey};
use crate::log;
use crate::model::{Model, Shared};
use crate::system_event::SystemEvent;
use crate::time::Frame;
use crate::{Changed, Commands, DateTime, FileChange, FileRef, Keys};
pub use backoff::Backoff;
use futures_core::Stream;
pub use stream::{Connection, Connects, Streaming, stream};
use stream::{Flow, unboxed};
pub use watch_tree::watch_tree;

/// Holds the subscriptions a component or a model asks for now, for its
/// commands `C`. `subscriptions![..]` builds one, as do `Subscriptions::none()` and
/// `.add(..)`.
pub struct Subscriptions<C> {
    entries: Vec<Subscription<C>>,
}

/// Names one input a component follows, and how it becomes a command.
pub struct Subscription<C> {
    what: What,
    key: Option<ElementKey>,
    options: Options,
    make: Make<C>,
    /// What runs as a task for it, if something does.
    source: Option<Source>,
    /// How long to wait before each new try of its stream, if it is to
    /// come back.
    reconnect: Option<Backoff>,
}

/// What a subscription's task runs.
#[derive(Clone)]
pub(crate) enum Source {
    /// The stream this makes.
    Stream(Rc<dyn Fn() -> Flow>),
    /// The changes of this file.
    Watch(FileRef),
}

/// How a subscription makes its command from what it hears.
pub(crate) type Make<C> = Rc<dyn Fn(Delivery) -> Option<C>>;

/// What a subscription follows: its kind, with its arguments that can be
/// compared.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum What {
    /// A model's changes.
    Changes(ModelId),
    /// A model's changes, with the keys touched.
    ChangedKeys(ModelId),
    /// The clock, once each interval.
    Every(Duration),
    /// The clock, once at an instant.
    At(DateTime),
    /// The clock, once so long after the subscription began.
    After(Duration),
    /// What changes of the system.
    System,
    /// What the window server tells the desktop.
    Shell,
    /// The window's frames.
    Frames,
    /// A stream, by its key.
    Stream,
    /// A service's events, by the type of its client's stream.
    Service(TypeId),
    /// A file.
    Watch(FileRef),
}

/// What an app may ask of a subscription beside what it follows. Another
/// choice for one that runs takes hold without a restart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    /// Goes on while the component's window cannot be seen.
    pub(crate) background: bool,
    /// How late a timer may fire, when the app says.
    pub(crate) tolerance: Option<Duration>,
    /// A timer that neither waits for others nor aligns to the clock.
    pub(crate) precise: bool,
    /// An animation that goes on while the person reduces motion.
    pub(crate) follows_input: bool,
    /// How long the next frame waits for a stream's first item.
    pub(crate) hold: Option<Duration>,
}

impl<C> Subscriptions<C> {
    /// No subscriptions.
    #[must_use]
    pub fn none() -> Subscriptions<C> {
        Subscriptions { entries: Vec::new() }
    }

    /// These and `subscription`, or these alone for `None`.
    #[must_use]
    #[expect(
        clippy::should_implement_trait,
        reason = "the name `subscriptions!` and every language share"
    )]
    pub fn add(mut self, subscription: impl Into<Option<Subscription<C>>>) -> Subscriptions<C> {
        self.entries.extend(subscription.into());
        self
    }
}

impl<C: Commands> Subscriptions<C> {
    /// The subscriptions without their command type, each with its
    /// identity. `owner` names the component or model in a panic.
    ///
    /// # Panics
    ///
    /// In a debug build, if two have the same identity: they need `.key`
    /// to tell them apart.
    pub(crate) fn erase(self, owner: &str) -> Vec<ErasedSubscription> {
        let mut erased: Vec<ErasedSubscription> = Vec::with_capacity(self.entries.len());
        for Subscription { what, key, options, make, source, reconnect } in self.entries {
            let identity = SubscriptionIdentity { what, key };
            if erased.iter().any(|other| other.identity == identity) {
                log::bug(format_args!(
                    "{owner} asks for two subscriptions that are the same, {identity:?}: give each a `.key(..)`; \
                     the second is left out"
                ));
                continue;
            }
            erased.push(ErasedSubscription {
                identity,
                options,
                make: Rc::new(move |delivery| {
                    make(delivery).map(|command| Box::new(command) as Box<dyn AnyCommand>)
                }),
                source,
                reconnect,
            });
        }
        erased
    }
}

impl<C> Subscription<C> {
    pub(crate) fn new(
        what: What,
        make: impl Fn(Delivery) -> Option<C> + 'static,
    ) -> Subscription<C> {
        Subscription {
            what,
            key: None,
            options: Options::default(),
            make: Rc::new(make),
            source: None,
            reconnect: None,
        }
    }

    /// Tells this subscription apart from another that would be the same,
    /// such as two that fire every second, or two of one model added in a
    /// loop.
    #[must_use]
    pub fn key<K: Hash + Eq + fmt::Debug + 'static>(mut self, key: K) -> Subscription<C> {
        self.key = Some(ElementKey::new(key));
        self
    }

    /// Has a timer, or a stream that reconnects, go on while none of the
    /// component's windows can be seen, for work that does not wait for
    /// the person to look, such as a mail check that ends in a
    /// notification. A model's always go on.
    #[must_use]
    pub fn in_background(mut self) -> Subscription<C> {
        if self.reconnect.is_none() {
            self.timers_alone("in_background");
        }
        self.options.background = true;
        self
    }

    /// Lets a timer fire up to `late` after its time, so that the machine
    /// serves it in a wake-up it makes anyway. Without it, a hundredth of
    /// the time it waits, at most a second. For a timer that can wait, such
    /// as a check every five minutes that may come within the minute:
    /// `every(Duration::from_secs(300), MailCommand::Check)
    /// .tolerance(Duration::from_secs(60))`.
    #[must_use]
    pub fn tolerance(mut self, late: Duration) -> Subscription<C> {
        self.timers_alone("tolerance");
        self.options.tolerance = Some(late);
        self
    }

    /// Has a timer fire on time, counted from when it started and not on
    /// the clock's whole seconds or minutes, for the rare timer that needs
    /// it. It costs the machine wake-ups that others do not share.
    #[must_use]
    pub fn precise(mut self) -> Subscription<C> {
        self.timers_alone("precise");
        self.options.precise = true;
        self
    }

    /// Has `frames` go on while the person reduces motion, for what moves
    /// only as the person moves it, such as a stroke being drawn.
    #[must_use]
    pub fn follows_input(mut self) -> Subscription<C> {
        if self.what != What::Frames {
            log::bug(format_args!(
                "`.follows_input` is for `frames`, and changes nothing of {:?}",
                self.what
            ));
        }
        self.options.follows_input = true;
        self
    }

    /// Has the window's next frame wait for the first item of a stream that
    /// starts, `wait` at most, so that the person does not see the view
    /// flash without it. For what is there in a moment, such as the files of
    /// a folder that a press opened. The app does nothing else meanwhile, so
    /// a few milliseconds are enough: what takes longer shows its own
    /// "Loading". A window that opens waits for nothing.
    #[must_use]
    pub fn hold_frame(mut self, wait: Duration) -> Subscription<C> {
        if self.source.is_none() {
            log::bug(format_args!(
                "`.hold_frame` is for a stream, and changes nothing of {:?}",
                self.what
            ));
        }
        self.options.hold = Some(wait);
        self
    }

    /// Reports `method` on a subscription that is no timer, which it does
    /// nothing for.
    fn timers_alone(&self, method: &str) {
        if !matches!(self.what, What::Every(_) | What::At(_) | What::After(_)) {
            log::bug(format_args!(
                "`.{method}` is for `every`, `at` and `after`, and changes nothing of {:?}",
                self.what
            ));
        }
    }
}

/// Builds [`Subscriptions`] from subscriptions and `Option`s of them;
/// `None` leaves one out.
#[macro_export]
macro_rules! subscriptions {
    ($($subscription:expr),* $(,)?) => {
        $crate::Subscriptions::none()$(.add($subscription))*
    };
}

/// Sends `command` after each change of `model`, before any view the
/// change rebuilds, in the chain of the command that changed it, for state
/// a component derives from the model.
pub fn changes<M: Model, C: Commands>(model: &Shared<M>, command: C) -> Subscription<C> {
    Subscription::new(What::Changes(model.id()), move |_| Some(command.clone()))
}

/// Sends `make(change)` after each change of `model`, with the keys its
/// command touched, so the subscriber updates only those items.
pub fn changed_keys<M, K, C>(
    model: &Shared<M>,
    make: impl Fn(Changed<K>) -> C + 'static,
) -> Subscription<C>
where
    M: Model,
    K: Clone + Send + Sync + 'static,
    C: Commands,
{
    Subscription::new(What::ChangedKeys(model.id()), move |delivery| {
        let Delivery::Change(change) = delivery else { return None };
        if change.all {
            return Some(make(Changed::everything(change.own, change.undo)));
        }
        let keys: Keys<K> =
            change.keys.iter().filter_map(|key| key.downcast::<K>().cloned()).collect();
        if keys.len() != change.keys.len() {
            log::bug(format_args!(
                "changed_keys of {} takes keys of type {}, but the model touched {:?}; \
                 the subscriber hears that everything changed",
                std::any::type_name::<M>(),
                std::any::type_name::<K>(),
                change.keys
            ));
            return Some(make(Changed::everything(change.own, change.undo)));
        }
        Some(make(Changed::touched(keys, change.own, change.undo)))
    })
}

/// The shortest interval of `every`: a shorter one is an animation, which
/// follows the display's frames.
const SHORTEST: Duration = Duration::from_millis(1);

/// Sends `make(now)` at once, then each time the clock reaches a whole
/// `interval`: each minute as the minute changes, so that a clock and a
/// check in two apps wake the machine once. The first comes before the
/// component first shows.
///
/// It pauses while none of the component's windows can be seen, unless
/// [`Subscription::in_background`] says otherwise, and fires once as one
/// shows again. It never makes up for the times it missed: after the
/// machine slept, or when the clock or the time zone changes, it fires
/// once, and goes on from there.
///
/// ```ignore
/// fn subscriptions(&self) -> Subscriptions<StopwatchCommand> {
///     subscriptions![
///         self.running.then(|| every(Duration::from_secs(1), StopwatchCommand::Tick)),
///     ]
/// }
/// ```
///
/// An interval under a millisecond is taken as one, and reported in a
/// debug build.
pub fn every<C: Commands>(
    interval: Duration,
    make: impl Fn(DateTime) -> C + 'static,
) -> Subscription<C> {
    if interval < SHORTEST {
        log::bug(format_args!("`every` takes a millisecond at least, not {interval:?}"));
    }
    timer(What::Every(interval.max(SHORTEST)), make)
}

/// Sends `make(now)` once, when the clock reaches `time`: a reminder's
/// `at(due.at(Time::new(9, 0)), ReminderCommand::Due)`. If the machine
/// sleeps then, it comes as soon as it is awake, and at once if `time` has
/// passed when it starts. It waits while none of the component's windows
/// can be seen, unless [`Subscription::in_background`] says otherwise.
pub fn at<C: Commands>(time: DateTime, make: impl Fn(DateTime) -> C + 'static) -> Subscription<C> {
    timer(What::At(time), make)
}

/// Sends `make(now)` once, `delay` after the state first asked for it, and
/// nothing before: for what is mostly quick and shows only once it takes a
/// while, or for a pause in typing. While the state goes on asking for it, it
/// does not come again; it starts over once a view was without it, or with
/// another [`Subscription::key`]:
///
/// ```
/// # use dukui::prelude::*;
/// # #[derive(Commands)]
/// # enum CopyCommand { #[command(internal)] TakesLong(DateTime) }
/// # struct Copy { copying: bool }
/// # impl Copy {
/// fn subscriptions(&self) -> Subscriptions<CopyCommand> {
///     subscriptions![
///         self.copying.then(|| after(Duration::from_millis(400), CopyCommand::TakesLong)),
///     ]
/// }
/// # }
/// ```
///
/// It comes at once when the clock is set meanwhile, since how long it waited
/// is not known then. It waits while none of the component's windows can be
/// seen, unless [`Subscription::in_background`] says otherwise.
pub fn after<C: Commands>(
    delay: Duration,
    make: impl Fn(DateTime) -> C + 'static,
) -> Subscription<C> {
    timer(What::After(delay), make)
}

fn timer<C: Commands>(what: What, make: impl Fn(DateTime) -> C + 'static) -> Subscription<C> {
    Subscription::new(what, move |delivery| match delivery {
        Delivery::Time(now) => Some(make(now)),
        _ => None,
    })
}

/// Sends `make(frame)` before each frame of the component's window while
/// the state asks for it, for an animation the app draws itself in a
/// `canvas`. Move what moves by [`Frame::since_last`], or draw it as it
/// stands at [`Frame::shown_at`], never by a fixed step, and it moves
/// evenly on every screen and in tests.
///
/// It rests while the window cannot be seen, and while the person reduces
/// motion unless [`Subscription::follows_input`] says that it follows the
/// person. On battery there may be fewer frames a second. Ask for it only
/// while something moves: it keeps the machine awake.
///
/// ```ignore
/// subscriptions![self.spinning.then(|| frames(GlobeCommand::Turn))]
/// ```
pub fn frames<C: Commands>(make: impl Fn(Frame) -> C + 'static) -> Subscription<C> {
    Subscription::new(What::Frames, move |delivery| match delivery {
        Delivery::Frame(frame) => Some(make(frame)),
        _ => None,
    })
}

/// Sends `make(event)` for each change of the system: the day, the clock,
/// an update. It is `system::events`, how a model, which has no view,
/// learns of one.
pub fn events<C: Commands>(make: impl Fn(SystemEvent) -> C + 'static) -> Subscription<C> {
    Subscription::new(What::System, move |delivery| match delivery {
        Delivery::System(event) => Some(make(event)),
        _ => None,
    })
}

/// Sends `make(event)` for each thing the window server tells the desktop,
/// in order. It is `shell::events`, for desktopd(8).
///
/// The first screens, the session and the windows are told once, as the app
/// starts, and only the changes after: a model of the app follows them for
/// the panels that open later. A key of the desktop's own begins a chain of
/// the person's, and all else one of the app's.
#[cfg(any(test, feature = "shell"))]
pub fn shell_events<C: Commands>(make: impl Fn(ShellEvent) -> C + 'static) -> Subscription<C> {
    Subscription::new(What::Shell, move |delivery| match delivery {
        Delivery::Shell(event) => Some(make(event)),
        _ => None,
    })
}

/// Sends `make(change)` when `file`, a file or a folder, changes, is
/// renamed or is removed, by any program, the app itself among them. What
/// comes in a burst, such as the parts of one save, comes as one change, a
/// moment after it ends. A folder changes when a name in it does, not when
/// a file in it is written.
///
/// It tells of what happened since the app last read the file or asked
/// about it, so nothing is missed between the read and the first view. The
/// file need not be there yet, and one that went with a folder above it, or
/// with the drive it is on, is told of again when it is back.
///
/// ```ignore
/// subscriptions![self.open.as_ref().map(|file| watch(file, ViewerCommand::FileChanged))]
/// ```
pub fn watch<C: Commands>(
    file: impl Into<FileRef>,
    make: impl Fn(FileChange) -> C + 'static,
) -> Subscription<C> {
    let file = file.into();
    let mut subscription = Subscription::new(What::Watch(file.clone()), move |delivery| {
        let Delivery::Item(change) = delivery else { return None };
        Some(make(unboxed(change)))
    });
    subscription.source = Some(Source::Watch(file));
    subscription
}

/// Sends `make(event)` for each event of a service, where `client` is the
/// stream of events the service's own client gives. One stream of each
/// client's type runs for a component; `.key` tells apart two of one type.
///
/// `client` is made at each look at the subscriptions and is dropped
/// unread when one already runs, so making it must cost nothing: it
/// connects when it is first polled. Events come whether or not the
/// component can be seen.
#[expect(clippy::missing_panics_doc, reason = "an app cannot start a service's stream twice")]
pub fn service<S, C>(client: S, make: impl Fn(S::Item) -> C + 'static) -> Subscription<C>
where
    S: Stream + Send + 'static,
    S::Item: Send + 'static,
    C: Commands,
{
    let mut subscription = Subscription::new(What::Service(TypeId::of::<S>()), move |delivery| {
        let Delivery::Item(event) = delivery else { return None };
        Some(make(unboxed(event)))
    });
    let client = Cell::new(Some(client));
    subscription.source = Some(Source::Stream(Rc::new(move || {
        // Asked for once: a service's stream that ends has ended.
        let client = client.take().expect("a service's stream starts once");
        client.connects().flow()
    })));
    subscription
}

/// What a subscription hears.
#[derive(Debug)]
pub(crate) enum Delivery {
    /// A model changed.
    Change(Change),
    /// A timer's time came, at this instant.
    Time(DateTime),
    /// The system changed.
    System(SystemEvent),
    /// The window server told the desktop something.
    Shell(ShellEvent),
    /// The window builds a frame.
    Frame(Frame),
    /// A stream's item, a service's event or a file's change.
    Item(Box<dyn Any + Send>),
    /// The connection of a stream that comes back changed.
    Connection(Connection),
}

/// What a model's change hands a subscriber.
#[derive(Clone, Debug, Default)]
pub(crate) struct Change {
    pub(crate) all: bool,
    pub(crate) keys: Vec<ModelKey>,
    pub(crate) own: bool,
    pub(crate) undo: bool,
}

impl Change {
    /// Merges `other` into this, keeping each key once in the order first
    /// touched.
    pub(crate) fn merge(&mut self, other: Change) {
        self.all |= other.all;
        for key in other.keys {
            if !self.keys.contains(&key) {
                self.keys.push(key);
            }
        }
    }
}

/// What makes two subscriptions the same.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SubscriptionIdentity {
    pub(crate) what: What,
    key: Option<ElementKey>,
}

impl SubscriptionIdentity {
    /// The key of a `stream`.
    #[cfg(feature = "testing")]
    pub(crate) fn stream_key(&self) -> Option<&ElementKey> {
        self.key.as_ref().filter(|_| self.what == What::Stream)
    }

    /// The identity of one with no `.key`.
    #[cfg(test)]
    pub(crate) fn of(what: What) -> SubscriptionIdentity {
        SubscriptionIdentity { what, key: None }
    }
}

impl fmt::Display for SubscriptionIdentity {
    /// Writes it about as the app's code does, for the inspector.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.what {
            What::Changes(_) => f.write_str("changes")?,
            What::ChangedKeys(_) => f.write_str("changed_keys")?,
            What::Every(interval) => write!(f, "every {interval:?}")?,
            What::At(at) => write!(f, "at {at:?}")?,
            What::After(delay) => write!(f, "after {delay:?}")?,
            What::System => f.write_str("system::events")?,
            What::Shell => f.write_str("shell::events")?,
            What::Frames => f.write_str("frames")?,
            What::Stream => f.write_str("stream")?,
            What::Service(_) => f.write_str("service")?,
            What::Watch(file) => write!(f, "watch {file:?}")?,
        }
        match &self.key {
            Some(key) => write!(f, ", {key:?}"),
            None => Ok(()),
        }
    }
}

/// A subscription without its command type.
#[derive(Clone)]
pub(crate) struct ErasedSubscription {
    pub(crate) identity: SubscriptionIdentity,
    pub(crate) options: Options,
    pub(crate) make: Make<Box<dyn AnyCommand>>,
    pub(crate) source: Option<Source>,
    pub(crate) reconnect: Option<Backoff>,
}
