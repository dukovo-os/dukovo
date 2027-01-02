// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hands each notification to notifyd(8) as it is posted, as text in the
//! person's language, and carries what the person answered back to the app.

use dukui_platform::{Claim, Platform};

use super::AppHost;
use crate::image::Source;
use crate::image::pictures::{Failure, Reader, asset_reader};
use crate::notification::{
    Heard, NotificationEvent, NotificationKey, NotificationPicture, OPEN, Outbox, Posting, Words,
};
use crate::runtime::notifications::Outgoing;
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
    /// Has what is posted go to notifyd through `outbox`. Without one, as
    /// under a test, notifications are only recorded.
    pub(crate) fn send_notifications(&mut self, outbox: Outbox) {
        outbox.wakes(self.app.event_loop.waker());
        // An app that a press started finds the answer waiting.
        if self.own.as_ref().is_some_and(|own| own.opens.notified.is_some()) {
            outbox.listen();
        }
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

    /// Tells notifyd what was posted and withdrawn.
    pub(super) fn post_notifications(&mut self) {
        // What is posted before there is a window to take words from waits.
        if self.windows.is_empty() {
            return;
        }
        let mut refused = Vec::new();
        for outgoing in self.app.runtime.take_outgoing_notifications() {
            let number = match outgoing {
                Outgoing::Withdraw(key) => {
                    if let Some(outbox) = &self.app.outbox {
                        outbox.withdraw(key);
                    }
                    continue;
                }
                Outgoing::Post(number) => number,
            };
            // One that another of its key replaced since is not sent.
            let Some(kept) = self.app.runtime.notification(number) else { continue };
            let env = self.windows[0].tree.env();
            let text = |text: &Text| env.text(text);
            let asked = asked_by(&kept.origin).map(|line| env.text(&line));
            let words = Words { text: &text, asked };
            let pictures = &self.app.shared.pictures;
            let read = |picture: &NotificationPicture| reader(pictures.bundle(), picture);
            let posting = Posting::new(kept.wire.clone(), &kept.notice, &words, read);
            let answerable = !posting.send.actions.is_empty()
                || posting.send.open.is_some()
                || posting.send.reply.is_some();
            // As notifyd refuses it, also under a test.
            if let Err(error) = posting.check() {
                crate::log::info(format_args!("{error}: {}", error.cause()));
                refused.push(Heard::Refused(posting.send.key, error));
            } else if let Some(outbox) = &self.app.outbox {
                if answerable {
                    outbox.listen();
                }
                outbox.post(posting);
            }
        }
        for heard in refused {
            self.hear_notification(heard);
        }
    }

    /// Takes what notifyd said since the last turn.
    pub(super) fn hear_notifications(&mut self) {
        let heard = self.app.outbox.as_ref().map_or_else(Vec::new, Outbox::heard);
        for heard in heard {
            self.hear_notification(heard);
        }
    }

    /// Carries what became of a notification to the app: a press or a reply
    /// runs the command held for it, and what no command takes goes to
    /// `App::on_notification`. Returns whether either took it.
    pub(crate) fn hear_notification(&mut self, heard: Heard) -> bool {
        let id = |key: &Option<String>| key.as_deref().and_then(NotificationKey::from_wire);
        let (event, pressed) = match heard {
            Heard::Answer { key, reply: Some(text), .. } => {
                let held = |key: &String| self.app.runtime.reply_to_notification(key, &text);
                if key.as_ref().is_some_and(held) {
                    return true;
                }
                (NotificationEvent::Replied { id: id(&key), text }, false)
            }
            Heard::Answer { key, action, reply: None } => {
                let action = action.filter(|action| action != OPEN);
                let held =
                    |key: &String| self.app.runtime.press_notification(key, action.as_deref());
                if key.as_ref().is_some_and(held) {
                    self.bring_to_the_person();
                    return true;
                }
                (NotificationEvent::Pressed { id: id(&key), action }, true)
            }
            Heard::Closed(key) => match id(&key) {
                Some(id) => (NotificationEvent::Closed { id }, false),
                None => return false,
            },
            Heard::Refused(key, error) => {
                (NotificationEvent::Refused { id: id(&key), error }, false)
            }
        };
        let make = self.own.as_ref().and_then(|own| own.opens.notified.as_ref());
        let made = make.map(|make| make(event));
        let taken = made.is_some();
        if let Some((group, command)) = made {
            self.send_made(group, command, Origin::Person, "`App::on_notification`");
        }
        if pressed {
            self.bring_to_the_person();
        }
        taken
    }

    /// Brings the window the person used last forward, as a press on a
    /// notification asks. notifyd gives no activation with an answer.
    fn bring_to_the_person(&mut self) {
        if let Some(index) = self.used_last() {
            self.bring_forward(self.windows[index].public, Claim::Nobody);
        }
    }
}

/// What reads `picture`'s file, on the thread that sends.
fn reader(bundle: Option<std::path::PathBuf>, picture: &NotificationPicture) -> Reader {
    match picture {
        NotificationPicture::Bytes(bytes) => {
            let bytes = bytes.clone();
            Box::new(move || Ok(bytes.to_vec()))
        }
        NotificationPicture::Source(source) => match source.source() {
            Source::Asset(name) => asset_reader(bundle, name.clone()),
            Source::Loaded(load) => load.reader(),
            // Pixels are no file.
            Source::Held(_) | Source::Drawn(_) | Source::Web(_) => {
                Box::new(|| Err(Failure::Unreadable))
            }
        },
    }
}
