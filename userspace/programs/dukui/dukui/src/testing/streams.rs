// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's side of `subscription::stream`: the test is the server.

use std::fmt;
use std::hash::Hash;

use super::TestApp;
use crate::key::ElementKey;
use crate::subscription::stream::Flowed;
use crate::text::{Reason, Text};

/// What the test does with the app's streams of one key
/// ([`TestApp::stream`]).
pub struct TestStream<'a> {
    app: &'a mut TestApp,
    key: ElementKey,
}

impl TestApp {
    /// The stream of the subscription with `key`, which the test drives
    /// from now on in place of what the subscription's factory makes: the
    /// factory is not called. Name it before the app starts, or before the
    /// state asks for the stream, for a test with no network at all.
    ///
    /// ```ignore
    /// app.stream("prices").connect();
    /// app.stream("prices").send(quote);
    /// app.stream("prices").end();
    /// app.advance(Duration::from_secs(2)); // past the backoff's first wait
    /// app.stream("prices").connect();
    /// ```
    pub fn stream<K: Hash + Eq + fmt::Debug + 'static>(&mut self, key: K) -> TestStream<'_> {
        let key = ElementKey::new(key);
        match &mut self.engine {
            Some(engine) => engine.host.runtime_mut().stand_in(key.clone()),
            None => self.streams.push(key.clone()),
        }
        TestStream { app: self, key }
    }
}

impl TestStream<'_> {
    /// Has the connection made.
    ///
    /// # Panics
    ///
    /// When no stream of the key waits to connect, as while its backoff
    /// waits.
    pub fn connect(&mut self) {
        self.tell("connect", || Flowed::Open);
    }

    /// Sends `item`, connecting first if the test has not.
    ///
    /// # Panics
    ///
    /// When the app has no stream of the key now, or it gives items of
    /// another type.
    #[expect(clippy::needless_pass_by_value, reason = "a test writes the item where it sends it")]
    pub fn send<T: Clone + Send + 'static>(&mut self, item: T) {
        self.tell("send", || Flowed::Item(Box::new(item.clone())));
    }

    /// Has the connection break, or not be made, for `error`.
    ///
    /// # Panics
    ///
    /// When the app has no stream of the key now.
    pub fn fail(&mut self, error: impl Reason) {
        let reason: Text = error.reason();
        self.tell("fail", || Flowed::Failed(reason.clone()));
    }

    /// Ends the stream.
    ///
    /// # Panics
    ///
    /// When the app has no stream of the key now.
    pub fn end(&mut self) {
        self.tell("end", || Flowed::Ended);
    }

    /// Whether the app has the stream now, connected or connecting.
    #[must_use]
    pub fn is_asked_for(&mut self) -> bool {
        self.app.settle_work();
        self.app.engine_mut().host.runtime_mut().has_stand_in(&self.key)
    }

    fn tell(&mut self, what: &str, told: impl FnMut() -> Flowed) {
        self.app.settle_work();
        let runtime = self.app.engine_mut().host.runtime_mut();
        let count = runtime.tell_stand_ins(&self.key, told);
        assert!(
            count > 0,
            "the app has no stream with the key {:?} to {what}: its state does not ask for one, \
             or it waits before its next try",
            self.key
        );
        self.app.settle_work();
    }
}

impl fmt::Debug for TestStream<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestStream").field("key", &self.key).finish_non_exhaustive()
    }
}
