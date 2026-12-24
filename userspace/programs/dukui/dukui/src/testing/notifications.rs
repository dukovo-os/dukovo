// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notifications of a test app (section 23.2 of the design): what was
//! posted and is still kept, and the person's press or reply.

use super::TestApp;
use crate::notification::{LockScreen, NotificationKey, NotifyAt, Recurrence, Urgency};
use crate::{Origin, Text};

/// Holds a notification the app posted, as it stands when asked for.
#[derive(Clone, Debug)]
pub struct PostedNotification {
    id: Option<NotificationKey>,
    thread: Option<NotificationKey>,
    title: String,
    body: Option<String>,
    at: NotifyAt,
    repeat: Option<Recurrence>,
    actions: Vec<String>,
    urgency: Urgency,
    progress: Option<Option<f64>>,
    lock_screen: LockScreen,
    has_picture: bool,
    shown: bool,
    origin: Origin,
    number: u64,
}

impl PostedNotification {
    /// The key `.id` gave it.
    #[must_use]
    pub fn id(&self) -> Option<NotificationKey> {
        self.id.clone()
    }

    /// The key `.thread` gave it.
    #[must_use]
    pub fn thread(&self) -> Option<NotificationKey> {
        self.thread.clone()
    }

    /// Its title, as the person reads it.
    #[must_use]
    pub fn title(&self) -> String {
        self.title.clone()
    }

    /// The text under the title, without the line that names who asked.
    #[must_use]
    pub fn body(&self) -> Option<String> {
        self.body.clone()
    }

    /// When it shows.
    #[must_use]
    pub fn at(&self) -> NotifyAt {
        self.at
    }

    /// How it repeats.
    #[must_use]
    pub fn repeat(&self) -> Option<Recurrence> {
        self.repeat.clone()
    }

    /// Its buttons' labels, in order.
    #[must_use]
    pub fn actions(&self) -> Vec<String> {
        self.actions.clone()
    }

    /// How urgently it asks for the person.
    #[must_use]
    pub fn urgency(&self) -> Urgency {
        self.urgency
    }

    /// The bar `.progress` gave it: a fraction, or none for one that moves
    /// without one.
    #[must_use]
    pub fn progress(&self) -> Option<Option<f64>> {
        self.progress
    }

    /// What the lock screen shows of it.
    #[must_use]
    pub fn lock_screen(&self) -> LockScreen {
        self.lock_screen
    }

    /// Whether `.image` gave it a picture.
    #[must_use]
    pub fn has_picture(&self) -> bool {
        self.has_picture
    }

    /// Whether its time has come.
    #[must_use]
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Whom the "At X's client's request" line names: the posting chain's
    /// origin, or a mark's for a chain of the app's own that met one.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.origin.clone()
    }
}

impl TestApp {
    /// The notifications posted and still kept, in the order posted.
    pub fn notifications(&mut self) -> Vec<PostedNotification> {
        self.settle_work();
        let engine = self.engine_mut();
        let env = engine.host.shown().tree().env();
        let text = |text: &Text| super::found::as_read(&env.text(text));
        let posted: Vec<_> = engine
            .host
            .runtime()
            .notifications
            .kept
            .iter()
            .map(|kept| {
                let notice = &kept.notice;
                PostedNotification {
                    id: notice.key.clone(),
                    thread: notice.thread.clone(),
                    title: text(&notice.title),
                    body: notice.body.as_ref().map(text),
                    at: notice.at,
                    repeat: notice.repeat.clone(),
                    actions: notice.buttons.iter().map(|(label, _)| text(label)).collect(),
                    urgency: notice.urgency,
                    progress: notice.progress,
                    lock_screen: notice.lock_screen,
                    has_picture: notice.image.is_some(),
                    shown: kept.shown,
                    origin: kept.origin.clone(),
                    number: kept.number,
                }
            })
            .collect();
        posted
    }

    /// The person presses the notification of key `id`: its button named
    /// `action`, or with `None` the notification itself, which sends its
    /// `.default_action`. The notification is over then.
    ///
    /// # Panics
    ///
    /// When no shown notification has the key, when it has no such button
    /// or, with `None`, no default action.
    pub fn press_notification(&mut self, id: impl Into<NotificationKey>, action: Option<&str>) {
        let posted = self.shown_notification(&id.into());
        let button = action.map(|action| {
            posted.actions.iter().position(|label| label == action).unwrap_or_else(|| {
                panic!(
                    "the notification \"{}\" has no button \"{action}\"; it has {:?}",
                    posted.title, posted.actions
                )
            })
        });
        let sent = self.engine_mut().host.runtime_mut().press_notification(posted.number, button);
        assert!(sent, "pressing the notification \"{}\" sends nothing", posted.title);
        self.settle_work();
    }

    /// The person types `text` into the reply field of the notification of
    /// key `id`, and sends it.
    ///
    /// # Panics
    ///
    /// When no shown notification has the key, or it takes no reply.
    pub fn reply_to_notification(&mut self, id: impl Into<NotificationKey>, text: &str) {
        let posted = self.shown_notification(&id.into());
        let runtime = self.engine_mut().host.runtime_mut();
        let sent = runtime.reply_to_notification(posted.number, text.to_owned());
        assert!(sent, "the notification \"{}\" takes no reply", posted.title);
        self.settle_work();
    }

    fn shown_notification(&mut self, id: &NotificationKey) -> PostedNotification {
        let posted = self.notifications();
        posted
            .into_iter()
            .find(|posted| posted.shown && posted.id.as_ref() == Some(id))
            .unwrap_or_else(|| panic!("no notification of the key {id:?} is shown"))
    }
}
