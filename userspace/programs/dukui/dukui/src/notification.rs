// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications (section 20.7 of the design): what `cx.notify` posts and
//! `cx.withdraw` takes back.
//!
//! The runtime keeps each posted notification (`runtime/notifications.rs`)
//! until it is withdrawn, replaced, pressed or answered, so that a press
//! reaches the component or model that posted it. A running app hands each
//! to notifyd(8) as it is posted, one with a time too, which notifyd keeps
//! until then, and hears the person's answers from it (`outbox.rs`). When a
//! banner does not show, the app's log says why notifyd did not take it,
//! and `notifications` lists what it took.

mod outbox;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value as Json;

use crate::command::{AnyCommand, NewId};
use crate::feedback::Sound;
use crate::image::ImageSource;
use crate::recording::kept::{Own, Unkept, under};
use crate::stored::encode::Tree;
use crate::time::{Date, Time, Weekday};
use crate::{Commands, Component, Cx, DateTime, Model, ModelCx, Text};

#[cfg(all(test, feature = "testing"))]
pub(crate) use outbox::line_taken;
pub(crate) use outbox::{Heard, OPEN, Outbox, Posting, Words};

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

/// The character a pair's two halves have between them on the wire, which
/// takes no control character.
const WIRE_PAIR: char = '\u{241f}';

impl NotificationKey {
    /// The key as notifyd keeps it.
    pub(crate) fn wire(&self) -> String {
        self.0.replace(PAIR, WIRE_PAIR.encode_utf8(&mut [0; 4]))
    }

    /// The app's key that notifyd keeps as `wire`; none for one DukUI made
    /// up for a notification the app gave no key.
    pub(crate) fn from_wire(wire: &str) -> Option<NotificationKey> {
        let own = !wire.starts_with(UNNAMED);
        own.then(|| NotificationKey(wire.replace(WIRE_PAIR, PAIR.encode_utf8(&mut [0; 4])).into()))
    }
}

/// How the key begins that DukUI gives a notification with none of the app's,
/// to know the answers to it by.
pub(crate) const UNNAMED: &str = "dukui:";

/// What the person did with a notification, or what became of it, where no
/// command the app holds for it runs: what [`App::on_notification`] makes a
/// command of. A notification's own buttons, reply and default action run
/// by themselves while the app that posted it runs. An app that a press
/// started holds none of them, and hears of the press here.
///
/// [`App::on_notification`]: crate::App::on_notification
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationEvent {
    /// The person pressed one of its buttons, or the notification itself.
    Pressed {
        /// The key `.id` gave it, if it gave one.
        id: Option<NotificationKey>,
        /// The command ID of the button, such as `backup.show`; none for
        /// the notification itself. A second button of one command ID is
        /// `backup.show#2`, and so on.
        action: Option<String>,
    },
    /// The person replied in its field.
    Replied {
        /// The key `.id` gave it, if it gave one.
        id: Option<NotificationKey>,
        /// What they wrote.
        text: String,
    },
    /// The person was done with it, or it made room for others.
    Closed {
        /// The key `.id` gave it.
        id: NotificationKey,
    },
    /// Dukovo did not take it, or not its picture.
    Refused {
        /// The key `.id` gave it, if it gave one.
        id: Option<NotificationKey>,
        /// What was not shown, and why.
        error: crate::Error,
    },
}

/// The text it is.
impl Own for NotificationKey {
    fn keep(&self) -> Result<Json, Unkept> {
        Ok(Json::from(&*self.0))
    }

    fn back(from: &Json) -> Option<NotificationKey> {
        from.as_str().map(NotificationKey::from)
    }
}

/// Which it is, with the pair of what it holds.
impl Own for NotificationEvent {
    fn keep(&self) -> Result<Json, Unkept> {
        match self {
            Self::Pressed { id, action } => under("Pressed", (id.clone(), action.clone()).keep()),
            Self::Replied { id, text } => under("Replied", (id.clone(), text.clone()).keep()),
            Self::Closed { id } => under("Closed", id.keep()),
            Self::Refused { id, error } => under("Refused", (id.clone(), error.clone()).keep()),
        }
    }

    fn back(from: &Json) -> Option<NotificationEvent> {
        let (which, held) = from.as_object()?.iter().next()?;
        Some(match which.as_str() {
            "Pressed" => Own::back(held).map(|(id, action)| Self::Pressed { id, action })?,
            "Replied" => Own::back(held).map(|(id, text)| Self::Replied { id, text })?,
            "Closed" => Self::Closed { id: Own::back(held)? },
            "Refused" => Own::back(held).map(|(id, error)| Self::Refused { id, error })?,
            _ => return None,
        })
    }
}

/// The names of `buttons` on the wire: each command's ID, and a number after
/// one that another button before it has.
fn action_id(before: &[Button], id: &str) -> String {
    let same = before.iter().filter(|button| button.command.id() == id).count();
    if same == 0 { id.to_owned() } else { format!("{id}#{}", same + 1) }
}

/// One button of a notification.
pub(crate) struct Button {
    /// Its name on the wire, which an answer has.
    pub(crate) id: String,
    pub(crate) label: Text,
    pub(crate) command: Box<dyn AnyCommand>,
}

/// The picture of a notification.
pub(crate) enum NotificationPicture {
    Source(ImageSource),
    Bytes(Arc<[u8]>),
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
    /// The ID that the app's manifest has for its kind.
    pub(crate) kind: Option<String>,
    pub(crate) at: NotifyAt,
    pub(crate) repeat: Option<Recurrence>,
    pub(crate) urgency: Urgency,
    pub(crate) buttons: Vec<Button>,
    pub(crate) default_action: Option<Box<dyn AnyCommand>>,
    pub(crate) reply: Option<Reply>,
    /// The words of the empty reply field, if not DukUI's own.
    pub(crate) reply_label: Option<Text>,
    pub(crate) progress: Option<Option<f64>>,
    pub(crate) image: Option<NotificationPicture>,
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
                kind: None,
                at: NotifyAt::Now,
                repeat: None,
                urgency: Urgency::Normal,
                buttons: Vec::new(),
                default_action: None,
                reply: None,
                reply_label: None,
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
    /// takes it back, also one that waits for its time. A key of more than
    /// 128 characters is refused.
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

    /// Which of the app's kinds of notices it is, by the ID that `notices` of
    /// `bundle.toml` has for it, such as `"reminder"`. The person turns each
    /// kind off by itself in Settings, on the page of the app, and a
    /// notification of one that is off does not come. One without a kind is
    /// held by what they chose for the app as a whole. An ID that is not one
    /// word of lowercase letters, digits and `-` is refused.
    #[must_use]
    pub fn kind(mut self, id: impl Into<String>) -> Self {
        self.notice.kind = Some(id.into());
        self
    }

    /// A button, named by `command`'s label, that sends it as the person
    /// does.
    #[must_use]
    pub fn action(mut self, command: C) -> Self {
        match command.message() {
            Some(label) => {
                let id = action_id(&self.notice.buttons, command.id());
                self.notice.buttons.push(Button { id, label, command: Box::new(command) });
            }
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

    /// The words of the reply field while it is empty, in place of
    /// "Reply": `.reply(ChatCommand::Send).reply_label(t!("write-to-lisa"))`.
    #[must_use]
    pub fn reply_label(mut self, label: impl Into<Text>) -> Self {
        self.notice.reply_label = Some(label.into());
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

    /// A picture beside the text: a PNG or JPEG file of at most 1 MiB,
    /// from [`ImageSource::file`] or [`ImageSource::asset`]. Any other
    /// shows the notification without it, and
    /// [`NotificationEvent::Refused`] says why. Pixels the app holds are
    /// no file, so they are refused too.
    #[must_use]
    pub fn image(mut self, source: impl Into<ImageSource>) -> Self {
        self.notice.image = Some(NotificationPicture::Source(source.into()));
        self
    }

    /// A picture beside the text from the bytes of a PNG or JPEG file, held
    /// to the same limits as [`Notification::image`]:
    /// `.image_bytes(avatar_png)`.
    #[must_use]
    pub fn image_bytes(mut self, bytes: impl Into<Arc<[u8]>>) -> Self {
        self.notice.image = Some(NotificationPicture::Bytes(bytes.into()));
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
