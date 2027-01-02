// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The web pages of a test app (section 22.9 of the design): what its web
//! views show, and what a page's script would do.

use std::fmt;

use serde_json::Value;

use super::TestApp;
use crate::web::stand_in::{Answered, TestWeb};

/// A web page that the app has open, as [`TestApp::web_page`] gives it: what
/// it was handed, and what its script does.
///
/// What is in the page is found and pressed as anything in the window is:
/// `app.click(Role::Link, "Next lesson")`.
#[must_use]
pub struct TestWebPage<'a> {
    app: &'a mut TestApp,
    web: TestWeb,
    /// The engine's number of the page.
    number: usize,
}

impl fmt::Debug for TestWebPage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestWebPage").field("address", &self.address()).finish_non_exhaustive()
    }
}

impl TestApp {
    /// Has the app's web views show the pages of `web`. Without it there is no
    /// web engine, and a view shows its fallback.
    pub fn set_web(&mut self, web: TestWeb) {
        self.web = Some(web);
    }

    /// The `at`th web page that the app has open, from 0, in the order that
    /// they were opened.
    ///
    /// # Panics
    ///
    /// When there are fewer, or [`TestApp::set_web`] was not called.
    pub fn web_page(&mut self, at: usize) -> TestWebPage<'_> {
        self.settle();
        let Some(web) = self.web.clone() else {
            panic!("the test has no web pages: `app.set_web(TestWeb::with(..))` gives it some");
        };
        let Some(number) = web.world().number_of(at) else {
            panic!("the app has no web page {at} open");
        };
        TestWebPage { app: self, web, number }
    }
}

impl TestWebPage<'_> {
    /// The address that it is at, or its file's name in the bundle's `web`
    /// folder. Empty for a page of HTML.
    #[must_use]
    pub fn address(&self) -> String {
        self.web.world().read(self.number, |page| page.address().to_owned())
    }

    /// The texts that the app sent it with
    /// [`WebCommand::Post`](crate::web::WebCommand::Post), in order.
    #[must_use]
    pub fn posted(&self) -> Vec<String> {
        self.web.world().read(self.number, |page| page.posted.clone())
    }

    /// The buttons in it that were pressed, by their words, in order.
    #[must_use]
    pub fn pressed(&self) -> Vec<String> {
        self.web.world().read(self.number, |page| page.pressed.clone())
    }

    /// Has it send the command `id` through the bridge, as `dukui.send(id,
    /// arguments)` in it does, and runs what follows. Returns what the page's
    /// promise gave: the command's reply, or why it was refused. None while it
    /// waits, as for a card that asks the person.
    ///
    /// # Panics
    ///
    /// When it has no bridge, as its source does not list its origin.
    pub fn bridge_send(&mut self, id: &str, arguments: &Value) -> Option<Result<Value, String>> {
        let call = self.bridge_begin(id, arguments);
        self.bridge_answer(call)
    }

    /// Has it send the command `id` as [`bridge_send`](Self::bridge_send)
    /// does, for a test that looks for the answer later, such as once the
    /// person answered a card.
    ///
    /// # Panics
    ///
    /// When it has no bridge, as its source does not list its origin.
    pub fn bridge_begin(&mut self, id: &str, arguments: &Value) -> BridgeCall {
        let call = match self.web.world().call(self.number, id, arguments) {
            Ok(call) => call,
            Err(why) => panic!("the page can't send {id}: {why}"),
        };
        self.app.settle();
        BridgeCall(call)
    }

    /// What the promise of `call`, which this page sent, gave. None while it
    /// waits.
    ///
    /// # Panics
    ///
    /// When `call` is of another page, which has none of its number.
    pub fn bridge_answer(&mut self, call: BridgeCall) -> Option<Result<Value, String>> {
        self.app.settle();
        self.web.world().read(self.number, |page| match page.answers.get(&call.0)? {
            Answered::Gave(value) => Some(Ok(value.clone())),
            Answered::Refused(why) => Some(Err(why.clone())),
            other => panic!("a call was answered with {other:?}"),
        })
    }

    /// Has its script go to `address` by itself, without the person.
    pub fn go(&mut self, address: &str) {
        self.web.world().wander(self.number, address);
        self.app.settle();
    }

    /// Ends its process, as a page that uses all its memory does.
    pub fn crash(&mut self) {
        self.web.world().crash(self.number, false);
        self.app.settle();
    }
}

/// A command that a page of a test sent through the bridge
/// ([`TestWebPage::bridge_begin`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeCall(u32);
