// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hands each notification whose time has come to notifyd(8), as text in
//! the person's language.

use dukui_platform::Platform;

use super::AppHost;
use crate::notification::{Outbox, Posting};
use crate::{Origin, Text};

/// The line a client's or a page's notification begins with, so words it
/// chose never read as the app's own (section 20.7).
fn asked_by(origin: &Origin) -> Option<Text> {
    match origin {
        Origin::Client(client) => {
            Some(Text::message("dukui-notification-client").arg("client", client.name().to_owned()))
        }
        Origin::Page(url) => {
            Some(Text::message("dukui-notification-page").arg("site", url.host().to_owned()))
        }
        Origin::Person | Origin::App => None,
    }
}

impl<P: Platform> AppHost<P> {
    /// Has what is due go to notifyd through `outbox`. Without one, as
    /// under a test, notifications are only recorded.
    pub(crate) fn send_notifications(&mut self, outbox: Outbox) {
        self.app.outbox = Some(outbox);
        self.post_notifications();
    }

    /// Answers a sign-in in a running app, which has no web browser to
    /// show the provider's page in; a test answers its own.
    pub(super) fn refuse_sign_in(&mut self) {
        if self.app.outbox.is_some() {
            let reason = Text::message("dukui-sign-in-no-browser");
            self.app.runtime.answer_sign_in(Err(reason));
        }
    }

    /// Sends what has come due.
    pub(super) fn post_notifications(&mut self) {
        // What comes due before there is a way to send it waits.
        let (Some(outbox), Some(window)) = (&self.app.outbox, self.windows.first()) else {
            return;
        };
        let env = window.tree.env();
        let due = self.app.runtime.take_due_notifications();
        for kept in due {
            let notice = &kept.notice;
            let words = notice.body.as_ref().map(|body| env.text(body));
            // Whoever asked may have chosen the words: the line goes before
            // them, where neither their length, which `Posting` cuts at its
            // end, nor the few lines a banner shows can hide it.
            let line = asked_by(&kept.origin).map(|line| env.text(&line));
            let body = [line, words].into_iter().flatten().collect::<Vec<_>>().join("\n");
            let title = env.text(&notice.title);
            outbox.post(Posting::new(notice.key.clone(), &title, &body, notice.urgency));
        }
    }
}
