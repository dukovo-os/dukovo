// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications (section 20.7 of the design): what `cx.notify` posts and
//! `cx.withdraw` takes back.
//!
//! The runtime keeps each posted notification (`runtime/notifications.rs`)
//! until it is withdrawn, replaced, pressed or answered, so that a press
//! reaches the component or model that posted it. A running app hands each
//! to notifyd(8) when its time comes (`outbox.rs`). notifyd shows a title,
//! a body and an urgency; what else a notification says is kept here and in
//! a test's record, and docs/deferred.md says what each waits for. When a
//! banner does not show, the app's log says why notifyd did not take it,
//! and `notifications` lists what it took.

mod outbox;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::command::{AnyCommand, NewId};
use crate::feedback::Sound;
use crate::image::ImageSource;
use crate::stored::encode::Tree;
use crate::time::{Date, Time, Weekday};
use crate::{Commands, Component, Cx, DateTime, Model, ModelCx, Text};

#[cfg(all(test, feature = "testing"))]
pub(crate) use outbox::line_taken;
pub(crate) use outbox::{Outbox, Posting};

/// What names a notification, a thread of them, or one to withdraw: text,
/// so one value names the same notification in every run of the app. It is
/// made from a string, a number, an ID, or a pair of these, such as
/// `("message", id)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NotificationKey(Arc<str>);

/// The character between the two halves of a pair, which no ID or number
/// holds, so two pairs never read as one.
const PAIR: char = '\u{1f}';

impl From<&str> for NotificationKey {
    fn from(key: &str) -> NotificationKey {
        NotificationKey(key.into())
    }
}

impl From<String> for NotificationKey {
    fn from(key: String) -> NotificationKey {
        NotificationKey(key.into())
    }
}

macro_rules! numbered {
    ($($number:ty),*) => {$(
        impl From<$number> for NotificationKey {
            fn from(key: $number) -> NotificationKey {
                NotificationKey(key.to_string().into())
            }
        }
    )*};
}

// `u64` and `u128` are IDs, which the impl for IDs covers.
numbered!(u8, u16, u32, usize, i8, i16, i32, i64, i128, isize);

impl<T: NewId + Serialize> From<T> for NotificationKey {
    fn from(id: T) -> NotificationKey {
        // An ID is a number or a newtype of one, which has a text form.
        let text = match Tree::of(&id).map(Tree::into_value) {
            Ok(toml::Value::String(text)) => text,
            Ok(value) => value.to_string(),
            Err(_) => String::new(),
        };
        NotificationKey(text.into())
    }
}

impl<A: Into<NotificationKey>, B: Into<NotificationKey>> From<(A, B)> for NotificationKey {
    fn from((first, second): (A, B)) -> NotificationKey {
        let (first, second) = (first.into(), second.into());
        NotificationKey(format!("{}{PAIR}{}", first.0, second.0).into())
    }
}

/// How urgently a notification asks for the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Urgency {
    /// It is kept, and shows no banner.
    Low,
    /// A banner for a few seconds.
    #[default]
    Normal,
    /// A banner that stays until the person acts on it, for a call or an
    /// alarm.
    TimeSensitive,
}

/// What the lock screen shows of a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockScreen {
    /// The title and the body.
    All,
    /// The title alone.
    TitleOnly,
    /// Nothing.
    Nothing,
}

/// How often a notification with a time shows again, until it is withdrawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recurrence {
    /// Each day.
    Daily,
    /// Each week, on each of these days.
    Weekly(Vec<Weekday>),
    /// Each month, on the first time's day of the month, or a shorter
    /// month's last day.
    Monthly,
    /// Each year on its date, or February 28 for February 29 in a year
    /// without one.
    Yearly,
    /// After each span of this length.
    Every(Duration),
}

/// When a notification shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyAt {
    /// As it is posted.
    Now,
    /// At one instant, the same everywhere.
    Instant(DateTime),
    /// At a date and time of the person's zone, wherever that is then.
    Local(Date, Time),
}

impl NotifyAt {
    /// The instant it names, or none for one that shows at once.
    pub(crate) fn instant(self) -> Option<DateTime> {
        match self {
            NotifyAt::Now => None,
            NotifyAt::Instant(instant) => Some(instant),
            NotifyAt::Local(date, time) => Some(date.at(time)),
        }
    }
}

/// What a reply's text becomes.
pub(crate) type Reply = Box<dyn FnOnce(String) -> Box<dyn AnyCommand>>;

/// A notification apart from the group of its commands, which the runtime
/// keeps.
pub(crate) struct Notice {
    pub(crate) title: Text,
    pub(crate) body: Option<Text>,
    pub(crate) key: Option<NotificationKey>,
    pub(crate) thread: Option<NotificationKey>,
    pub(crate) at: NotifyAt,
    pub(crate) repeat: Option<Recurrence>,
    pub(crate) urgency: Urgency,
    pub(crate) buttons: Vec<(Text, Box<dyn AnyCommand>)>,
    pub(crate) default_action: Option<Box<dyn AnyCommand>>,
    pub(crate) reply: Option<Reply>,
    pub(crate) progress: Option<Option<f64>>,
    pub(crate) image: Option<ImageSource>,
    pub(crate) lock_screen: LockScreen,
    pub(crate) sound: Option<Option<Sound>>,
}

/// A notification to post with `cx.notify`, whose buttons send commands of
/// the group `C`.
pub struct Notification<C> {
    notice: Notice,
    commands: std::marker::PhantomData<fn() -> C>,
}

impl<C: Commands> Notification<C> {
    /// A notification that reads `title`.
    #[must_use]
    pub fn new(title: impl Into<Text>) -> Notification<C> {
        Notification {
            notice: Notice {
                title: title.into(),
                body: None,
                key: None,
                thread: None,
                at: NotifyAt::Now,
                repeat: None,
                urgency: Urgency::Normal,
                buttons: Vec::new(),
                default_action: None,
                reply: None,
                progress: None,
                image: None,
                lock_screen: LockScreen::TitleOnly,
                sound: None,
            },
            commands: std::marker::PhantomData,
        }
    }

    /// The text under the title.
    #[must_use]
    pub fn body(mut self, body: impl Into<Text>) -> Self {
        self.notice.body = Some(body.into());
        self
    }

    /// Names it: posting the same key again replaces it, and `cx.withdraw`
    /// takes it back.
    #[must_use]
    pub fn id(mut self, key: impl Into<NotificationKey>) -> Self {
        self.notice.key = Some(key.into());
        self
    }

    /// Groups it with the others of the same key, such as one chat's.
    #[must_use]
    pub fn thread(mut self, key: impl Into<NotificationKey>) -> Self {
        self.notice.thread = Some(key.into());
        self
    }

    /// A button, named by `command`'s label, that sends it as the person
    /// does.
    #[must_use]
    pub fn action(mut self, command: C) -> Self {
        match command.message() {
            Some(label) => self.notice.buttons.push((label, Box::new(command))),
            None => crate::log::bug(format_args!(
                "{} has no message to label a notification's button, so it has no button",
                command.id()
            )),
        }
        self
    }

    /// What pressing the notification itself sends.
    #[must_use]
    pub fn default_action(mut self, command: C) -> Self {
        self.notice.default_action = Some(Box::new(command));
        self
    }

    /// A field to answer in: `make` takes what the person typed.
    #[must_use]
    pub fn reply(mut self, make: impl FnOnce(String) -> C + 'static) -> Self {
        self.notice.reply = Some(Box::new(move |text| Box::new(make(text))));
        self
    }

    /// Shows it at `when` rather than at once.
    #[must_use]
    pub fn at(mut self, when: DateTime) -> Self {
        self.notice.at = NotifyAt::Instant(when);
        self
    }

    /// Shows it when the person's clock reads `time` on `date`.
    #[must_use]
    pub fn at_local(mut self, date: Date, time: Time) -> Self {
        self.notice.at = NotifyAt::Local(date, time);
        self
    }

    /// Shows it again as `recurrence` says.
    #[must_use]
    pub fn repeat(mut self, recurrence: Recurrence) -> Self {
        self.notice.repeat = Some(recurrence);
        self
    }

    /// How urgently it asks for the person.
    #[must_use]
    pub fn urgency(mut self, urgency: Urgency) -> Self {
        self.notice.urgency = urgency;
        self
    }

    /// A bar from 0 to 1, or `None` for one that moves without a fraction.
    /// A number that is not one reads as `None`.
    #[must_use]
    pub fn progress(mut self, fraction: impl Into<Option<f64>>) -> Self {
        let fraction = fraction.into().filter(|fraction| !fraction.is_nan());
        self.notice.progress = Some(fraction.map(|fraction| fraction.clamp(0.0, 1.0)));
        self
    }

    /// A picture beside the text.
    #[must_use]
    pub fn image(mut self, source: impl Into<ImageSource>) -> Self {
        self.notice.image = Some(source.into());
        self
    }

    /// What the lock screen shows of it.
    #[must_use]
    pub fn lock_screen(mut self, shows: LockScreen) -> Self {
        self.notice.lock_screen = shows;
        self
    }

    /// The sound it plays in place of the default, or `None` for none.
    #[must_use]
    pub fn sound(mut self, sound: impl Into<Option<Sound>>) -> Self {
        self.notice.sound = Some(sound.into());
        self
    }
}

/// What `cx.notify` and `cx.withdraw` ask of the runtime, in order.
pub(crate) enum NotifyCall {
    Post(Box<Notice>),
    Withdraw(NotificationKey),
}

/// Its name in a built program tells `dukovo` that the program posts
/// notifications, which needs the permission to (`app_build::facts`).
#[inline(never)]
fn dukovo_posts_notifications() {
    std::hint::black_box(());
}

macro_rules! calls {
    ($owner:ident, $bound:ident) => {
        impl<T: $bound> $owner<T> {
            /// Posts `notification`. Its buttons send commands to this
            /// component or model, as the person's own, and one with the
            /// key of an earlier notification replaces it.
            pub fn notify(&mut self, notification: Notification<T::Command>) {
                dukovo_posts_notifications();
                self.core.notices.push(NotifyCall::Post(Box::new(notification.notice)));
            }

            /// Takes back the notification of `key`, shown or still waiting
            /// for its time.
            pub fn withdraw(&mut self, key: impl Into<NotificationKey>) {
                self.core.notices.push(NotifyCall::Withdraw(key.into()));
            }
        }
    };
}

calls!(Cx, Component);
calls!(ModelCx, Model);
