// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stream as a subscription, and a connection that comes back when it
//! drops (section 18.8 of the design).
//!
//! What a factory gives becomes a [`Flow`]: it connects, says so, and
//! gives the items. The runtime runs it as a task and decides what comes
//! after its end (`runtime/flows.rs`).

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::hash::Hash;
use std::marker::PhantomData;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use futures_core::Stream;

use super::{Backoff, Delivery, Source, Subscription, What};
use crate::key::ElementKey;
use crate::recording::kept::Own;
use crate::text::{Reason, Text};

/// Says how the connection of a subscription's stream stands, which
/// `.reconnect(..)` tells the app each time it changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Connection {
    /// It is open: items come.
    Open,
    /// It ended, or could not be made. The next try comes by itself.
    Retrying {
        /// How long until the next try.
        after: Duration,
        /// What went wrong, as the person reads it.
        reason: Text,
    },
    /// The machine has no network. The next try comes once it has.
    Offline,
}

/// The items of a stream, however they are made.
type ItemsOf<T> = Pin<Box<dyn Stream<Item = T> + Send>>;

/// A future that connects.
type Connecting<T> = Pin<Box<dyn Future<Output = Result<ItemsOf<T>, Text>> + Send>>;

/// What a factory may give [`stream`]: a stream, or a future that connects
/// and gives a `Result` of one. `How` tells the two apart, and is always
/// inferred.
pub trait Connects<How> {
    /// What the stream gives.
    type Item: Send + 'static;

    #[doc(hidden)]
    fn connects(self) -> Connector<Self::Item>;
}

/// The way from what a factory gave to its items.
#[doc(hidden)]
pub struct Connector<T>(Flow, PhantomData<fn() -> T>);

impl<T: Send + 'static> Connector<T> {
    fn new(state: State<T>) -> Connector<T> {
        Connector(Box::pin(Flowing(state)), PhantomData)
    }

    pub(super) fn flow(self) -> Flow {
        self.0
    }
}

struct Flowing<T>(State<T>);

enum State<T> {
    Connecting(Connecting<T>),
    /// Connected, which is yet to be said.
    Connected(ItemsOf<T>),
    Open(ItemsOf<T>),
    Over,
}

/// The factory gives a stream.
#[doc(hidden)]
pub struct AsStream;

/// The factory gives a future of a stream or an error.
#[doc(hidden)]
pub struct AsFuture<S, E>(PhantomData<fn() -> (S, E)>);

impl<S> Connects<AsStream> for S
where
    S: Stream + Send + 'static,
    S::Item: Send + 'static,
{
    type Item = S::Item;

    fn connects(self) -> Connector<S::Item> {
        Connector::new(State::Connected(Box::pin(self)))
    }
}

impl<F, S, E> Connects<AsFuture<S, E>> for F
where
    F: Future<Output = Result<S, E>> + Send + 'static,
    S: Stream + Send + 'static,
    S::Item: Send + 'static,
    E: Reason,
{
    type Item = S::Item;

    fn connects(self) -> Connector<S::Item> {
        Connector::new(State::Connecting(Box::pin(async move {
            match self.await {
                Ok(stream) => Ok(Box::pin(stream) as ItemsOf<S::Item>),
                Err(error) => Err(error.reason()),
            }
        })))
    }
}

/// What a running stream tells the runtime.
pub(crate) enum Flowed {
    /// It is connected.
    Open,
    /// An item, of the type its subscription's `make` takes.
    Item(Box<dyn Any + Send>),
    /// It could not connect, or broke, for this reason.
    Failed(Text),
    /// It ended.
    Ended,
}

impl fmt::Debug for Flowed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Flowed::Open => "Open",
            Flowed::Item(_) => "Item",
            Flowed::Failed(_) => "Failed",
            Flowed::Ended => "Ended",
        })
    }
}

/// The item in `item`, of the type its stream gives.
///
/// # Panics
///
/// When it is of another type, as only a test's stand-in can send.
pub(crate) fn unboxed<T: 'static>(item: Box<dyn Any + Send>) -> T {
    match item.downcast() {
        Ok(item) => *item,
        Err(_) => panic!("the stream gives items of the type {}", std::any::type_name::<T>()),
    }
}

/// A stream from its first try to connect to its end.
pub(crate) type Flow = Pin<Box<dyn Stream<Item = Flowed> + Send>>;

impl<T: Send + 'static> Stream for Flowing<T> {
    type Item = Flowed;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Flowed>> {
        let state = &mut self.get_mut().0;
        if let State::Connecting(connecting) = state {
            match ready!(connecting.as_mut().poll(context)) {
                Ok(items) => *state = State::Connected(items),
                Err(reason) => {
                    *state = State::Over;
                    return Poll::Ready(Some(Flowed::Failed(reason)));
                }
            }
        }
        match std::mem::replace(state, State::Over) {
            State::Connected(items) => {
                *state = State::Open(items);
                Poll::Ready(Some(Flowed::Open))
            }
            State::Open(mut items) => match items.as_mut().poll_next(context) {
                Poll::Ready(None) => Poll::Ready(None),
                polled => {
                    *state = State::Open(items);
                    polled.map(|item| item.map(|item| Flowed::Item(Box::new(item))))
                }
            },
            State::Connecting(_) | State::Over => Poll::Ready(None),
        }
    }
}

/// Makes the command that tells how a connection stands.
type Telling<C> = Box<dyn Fn(Connection) -> C>;

/// A stream on its way to a subscription, made by [`stream`]: `.map(..)`
/// makes it one, after `.reconnect(..)` if it is to come back.
#[must_use = "`.map(..)` makes a subscription of it"]
pub struct Streaming<T, C> {
    key: ElementKey,
    connect: Rc<dyn Fn() -> Flow>,
    /// How long it waits before it comes back, and what tells of it.
    reconnect: Option<(Backoff, Telling<C>)>,
    items: PhantomData<fn() -> T>,
}

/// Sends a command for each item of the stream that `factory` makes, for as
/// long as the state asks for the subscription. Two with the same `key`
/// are the same stream, so `key` holds what the stream depends on, such as
/// the address it connects to.
///
/// `factory` runs as the subscription starts, on the UI thread, so it only
/// makes the stream, or the future that connects, which runs in a task.
/// With [`Streaming::reconnect`] it runs again after each end.
///
/// ```ignore
/// subscription::stream(("prices", url.clone()), move || prices(url.clone()))
///     .reconnect(Backoff::standard(), PricesCommand::Connection)
///     .map(PricesCommand::Quote)
/// ```
///
/// Without `.reconnect`, a stream that ends has ended, and one that cannot
/// connect says so in the app's log alone: give errors the person should
/// see as items, or use `.reconnect`.
pub fn stream<K, F, S, How, C>(key: K, factory: F) -> Streaming<S::Item, C>
where
    K: Hash + Eq + fmt::Debug + 'static,
    F: Fn() -> S + 'static,
    S: Connects<How>,
{
    Streaming {
        key: ElementKey::new(key),
        connect: Rc::new(move || factory().connects().flow()),
        reconnect: None,
        items: PhantomData,
    }
}

impl<T: Send + 'static, C: 'static> Streaming<T, C> {
    /// Has the stream made again when it ends, fails or cannot connect,
    /// after the wait `backoff` gives, which starts again from its first
    /// once a connection has stayed open for half a minute. While the
    /// machine has no network it waits for it instead of trying. `make`
    /// takes each change of the [`Connection`], for a view that shows
    /// "Reconnecting in 8 seconds".
    ///
    /// While none of the component's windows can be seen it is not
    /// connected, unless `.in_background()` says otherwise, and it
    /// connects again as one shows.
    pub fn reconnect(
        mut self,
        backoff: Backoff,
        make: impl Fn(Connection) -> C + 'static,
    ) -> Streaming<T, C> {
        self.reconnect = Some((backoff, Box::new(make)));
        self
    }

    /// Makes a command of each item with `make`.
    pub fn map(self, make: impl Fn(T) -> C + 'static) -> Subscription<C> {
        let Streaming { key, connect, reconnect, items: _ } = self;
        let (backoff, connection) = reconnect.unzip();
        let mut subscription = Subscription::new(What::Stream, move |delivery| match delivery {
            Delivery::Item(item) => Some(make(unboxed(item))),
            Delivery::Connection(now) => connection.as_ref().map(|make| make(now)),
            _ => None,
        });
        subscription.key = Some(key);
        subscription.source = Some(Source::Stream(connect));
        subscription.reconnect = backoff;
        subscription
    }
}

impl<T, C> fmt::Debug for Streaming<T, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Streaming").field("key", &self.key).finish_non_exhaustive()
    }
}

impl Own for Connection {
    fn keep(&self) -> Result<serde_json::Value, crate::recording::kept::Unkept> {
        match self {
            Connection::Open => "Open".to_owned().keep(),
            Connection::Offline => "Offline".to_owned().keep(),
            Connection::Retrying { after, reason } => (*after, reason.clone()).keep(),
        }
    }

    fn back(from: &serde_json::Value) -> Option<Connection> {
        match from.as_str() {
            Some("Open") => Some(Connection::Open),
            Some("Offline") => Some(Connection::Offline),
            _ => <(Duration, Text)>::back(from)
                .map(|(after, reason)| Connection::Retrying { after, reason }),
        }
    }
}
