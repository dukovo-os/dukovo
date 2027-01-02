// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client is told when a call of its does not do what it asked.
//!
//! Some of these are the same words for causes that differ, and have to
//! be: a client may not learn which apps are installed, whether someone
//! manages the account, or that the person is limited in an app. So the
//! words are here, each once, and the parts name a [`Told`] and write none
//! of their own.

use std::fmt;
use std::time::Duration;

/// Why a call gives no value. It answers a tool's call as a result with
/// `isError`, in English, for the client's model to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The client may not use this app or action, or there is none.
    NoSuchAction,
    /// The action takes a password, a file or a like thing, which only the
    /// person gives: no tool is offered for it.
    OnlyThePerson,
    /// `call` named an action whose own tool the client has listed.
    HasItsOwnTool {
        /// The tool.
        tool: String,
    },
    /// The arguments do not match the schema, as this says.
    Arguments(String),
    /// The command or the app said why, in its own words.
    App(String),
    /// Someone else set what the command would change.
    SomeoneElseSetThis,
    /// The person said no, or closed a card that offers no yes.
    Declined,
    /// Nobody answered the card.
    NotAnswered,
    /// The person was away for five minutes.
    Away,
    /// The person said no for good.
    NotAllowed,
    /// The system does not allow what the desktop was asked to do. The
    /// client learns no more: the reason names what it may not know of.
    TheSystemDoesNot,
    /// The client or its owner is paused, for this long yet, after refused
    /// cards.
    Paused(Duration),
    /// The client or its owner is paused until the person signs in again.
    PausedForGood,
    /// Its owner's clients had three first cards in an hour.
    TooManyFirstCards,
    /// More calls than the pace allows.
    TooManyCalls,
    /// No window takes the command, or the document is not open.
    NoWindow,
    /// The target was not ready in time.
    Loading,
    /// The query did not answer in time.
    TookTooLong,
    /// The app takes no commands now, whatever the reason.
    NotNow,
    /// The app is a program of the system that was not opened from the
    /// desktop: this says so, and what the person can do.
    NotSoOpened(String),
    /// A command that replies did not in ten minutes.
    NoReply,
    /// The work of a long command goes on without the call.
    StillWorking,
    /// The card changed while it was shown, and nobody answered the new
    /// one.
    Changed,
    /// The app ended while it ran the call.
    AppStopped,
    /// The app stopped the work the call waited for, for this reason if it
    /// gave one.
    Stopped(Option<String>),
    /// The person took the app back from the client.
    TakenBack,
    /// The person stopped every client.
    StoppedByThePerson,
}

impl Told {
    /// Whether the result says in its `_meta` that the app stopped the
    /// work, which no words of the app's can say for it.
    pub fn is_stopped(&self) -> bool {
        matches!(self, Told::Stopped(_))
    }
}

impl fmt::Display for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Told::NoSuchAction => "No app or action by that name for this client; see `apps`.",
            // DukUI says the same of one that reaches the app.
            Told::OnlyThePerson => {
                "Only the person gives what this takes, such as a password. Ask them to type it \
                 in the app's window."
            }
            Told::HasItsOwnTool { tool } => {
                return write!(f, "This action has its own tool, `{tool}`; call that.");
            }
            Told::Arguments(why)
            | Told::App(why)
            | Told::NotSoOpened(why)
            | Told::Stopped(Some(why)) => why,
            Told::SomeoneElseSetThis => "Someone else set this.",
            Told::Declined => "The person declined.",
            Told::NotAnswered => "The person did not answer.",
            Told::Away => "The person is away.",
            Told::NotAllowed => "The person does not allow this.",
            Told::TheSystemDoesNot => "The system does not allow this.",
            Told::Paused(left) => {
                let minutes = left.as_secs().div_ceil(60).max(1);
                let unit = if minutes == 1 { "minute" } else { "minutes" };
                return write!(f, "Paused after refusals; try again in {minutes} {unit}.");
            }
            Told::PausedForGood => {
                "Paused after refusals; try again after the person next signs in."
            }
            Told::TooManyFirstCards => "Too many requests to ask the person; try again later.",
            Told::TooManyCalls => "Too many calls; slow down.",
            Told::NoWindow => "No open window can take this command.",
            Told::Loading => "The app is still loading.",
            Told::TookTooLong => "The app took too long to answer.",
            Told::NotNow => "The app is not available now.",
            Told::NoReply => "The app did not answer.",
            Told::StillWorking => "Still working after ten minutes; the work goes on in the app.",
            Told::Changed => "The request changed; the person did not answer.",
            Told::AppStopped => "The app stopped.",
            Told::Stopped(None) => "The app stopped this work.",
            Told::TakenBack => "Access was taken back.",
            Told::StoppedByThePerson => {
                "The person stopped every AI client. Do nothing more until they say that you may."
            }
        })
    }
}
