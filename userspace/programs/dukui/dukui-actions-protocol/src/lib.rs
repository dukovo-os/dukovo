// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What actionsd(8) and a DukUI app tell each other (ADR 1045).
//!
//! An app listens at a socket in its own `/tmp`, which nothing outside
//! its sandbox can reach, and bundled(8) gives actionsd a connection to it
//! (ADR 1098). So each side knows the other by the place they meet, and
//! neither says who it is.
//!
//! Each message is a [frame]: its length and then JSON. The app says
//! [`FromApp::Hello`] first, with how things are, and tells of every
//! change after that. actionsd sends calls, and the app answers them in
//! any order.
//!
//! **A call.** [`ToApp::Call`] names an action of the app's signed
//! manifest. actionsd has checked that the client may use the app, that
//! the action is one it may call, and the arguments against the schema;
//! the app checks what only it can know: the target, `ready()`,
//! `command_state`, and again that the command is one a client may send.
//! With [`Go::Ask`] the app says what the card is to say
//! ([`FromApp::Ready`]) and waits for [`ToApp::Run`], which brings back
//! the digest of the words the person said yes to. The app makes the words
//! again from its state as it is then, and runs the command only if they
//! are the same, else it says [`FromApp::Ready`] with the new ones. Where the
//! trusted prompt asks in the card's place, the leave to run comes with no
//! yes: the app has the prompt asked first, and a no there is
//! [`End::Declined`]. A call ends with one [`FromApp::Ended`]. That is so after [`ToApp::Cancel`]
//! too, whose client hears nothing of it: until the app says what a
//! canceled call touched, each of its items may hold what the client wrote,
//! and the person is asked about them all.
//!
//! **What a call sets going.** A command that the chain of a call reaches
//! may need a card of its own, and so may the app's own work that would
//! send out what a client changed. The app holds it and asks with
//! [`FromApp::Ask`]; actionsd shows the card and answers with
//! [`ToApp::Answered`].
//!
//! Everything the app sends is data to actionsd, which trusts it no
//! further than the app itself: an app can say wrong words about its own
//! commands, and never about who asks or about another app.
//!
//! # Versions
//!
//! An app brings the DukUI it was built with, and the system is updated by
//! itself, so either side may be the older. The app's hello says the highest
//! version it speaks ([`VERSION`]), the service's answer the lower of the two,
//! and both speak that from there on. A message with a word that its reader
//! does not know ends the connection, so an older peer is sent nothing that
//! its version did not have: `in_version` of [`ToApp`], [`FromApp`] and
//! [`Shown`] takes it out.
//!
//! Whoever changes a message does all of this, in one change:
//!
//! 1. [`VERSION`] goes up by one, unless no released system or SDK has the
//!    last number yet.
//! 2. What is new has a serde default, or is a message of its own, so that
//!    what an older peer says reads as before. Nothing is renamed or removed
//!    while an app that says it still runs.
//! 3. `in_version` leaves it out for every version before. Where something
//!    is lost by that, it is held to the strictest that the older peer can
//!    say, or refused in plain words ([`Shown::is_asked_whole`]), and the
//!    person is never asked less.
//! 4. The absence of a word means the class that the manifest gives the
//!    action, and a card.
//! 5. What is new enters [`Shown::digest`] only when it is there, so that both
//!    count the same digest of the same words.
//! 6. `src/recorded` gets the messages of the version that was the last, as
//!    the crate of that version wrote them. The tests read them all, and
//!    write to such a peer what it wrote itself.
//!
//! Version 1 is that of the SDK 1.0.0-alpha.2. Version 2 says how strictly one
//! call is asked about ([`Shown::stricter`]), what the desktop does for it
//! ([`Shown::acts`]), that the trusted prompt asks ([`Shown::by_prompt`]) and
//! what the person answered there ([`End::Declined`]), holds work
//! ([`ToApp::Hold`]), knows a client for good ([`Client::key`]), and asks for
//! what a web page of the app set going ([`Held::PageCommand`],
//! [`Held::PageLink`]).

#![forbid(unsafe_code)]

pub mod frame;
mod shown;
#[cfg(test)]
mod tests;
mod versions;

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use consent::{Line, Piece, Wants};
pub use shown::{Digest, Item, Shown, Stricter};

/// The version of the protocol this crate speaks. An app built with a
/// later DukUI than the system's actionsd knows speaks the lower of the
/// two ([`FromApp::Hello`], [`ToApp::Hello`]).
pub const VERSION: u32 = 2;

/// The most calls of one app's that are open at once. actionsd holds the
/// next ones back.
pub const CALLS_MOST: usize = 256;

/// The most cards an app may have asked for that are not answered.
pub const ASKS_MOST: usize = 32;

/// The longest name of a mark's item, in bytes.
pub const ITEM_MOST: usize = 1000;

/// The most names a completion gives.
pub const NAMES_MOST: usize = 100;

/// A call, by the number actionsd gives it. Never given twice on a
/// connection.
pub type CallNumber = u64;

/// Something an app asks actionsd, or actionsd an app, by the number the
/// asker gives it. Never given twice on a connection.
pub type AskNumber = u64;

/// The arguments of a call, by their names.
pub type Arguments = Map<String, Value>;

/// Who a call is of, as the app writes it in undo histories and on marks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    /// Which client: the same for each of its calls while actionsd runs.
    pub number: u32,
    /// What it is called, such as "Terminal's client".
    pub name: String,
    /// The app that it is or runs in, if it does: from actionsd alone, which
    /// has it from the system, and to programs of the system alone, which do
    /// things for it that no sandbox holds it to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<ClientApp>,
    /// What tells it from every other client for good, also once actionsd
    /// or the computer started again, when a number and a name may be
    /// another's. It says nothing else of the client. Empty from a peer of
    /// version 1, which knows none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
}

/// The app of a client.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientApp {
    /// Its bundle's ID.
    pub id: String,
    /// The key that signed it, in the text form that bundled(8) gives it:
    /// another publisher's app of the same ID is another app.
    pub key: String,
}

/// What actionsd tells an app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ToApp {
    /// The answer to the app's hello.
    Hello {
        /// The version both speak from here on.
        version: u32,
    },
    /// A client's call.
    Call(Call),
    /// The person said yes to the card with these words: run the call. Or the
    /// trusted prompt is to ask in the card's place ([`Shown::by_prompt`]): run
    /// it on the yes given there.
    Run {
        /// The call.
        call: CallNumber,
        /// The digest of the words on the card.
        said_yes_to: Digest,
        /// The serial under which the window server does the acts that were
        /// on it, for the desktop's own app.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        may_act: Option<NonZeroU32>,
    },
    /// The call is over for its client, who gave it up, or whose card was
    /// not answered with a yes: what it started stops. For one that ran,
    /// the app still says [`FromApp::Ended`] with what it touched.
    Cancel {
        /// The call.
        call: CallNumber,
    },
    /// The person stopped every AI client. The call is over for its client as
    /// after [`ToApp::Cancel`], but work that can hold still does so where it
    /// is, until the person says what becomes of it, and only the rest ends.
    Hold {
        /// The call.
        call: CallNumber,
    },
    /// The person's answer to a card the app asked for.
    Answered {
        /// The app's number for it.
        ask: AskNumber,
        /// The answer.
        answer: Answer,
    },
    /// The person took the app back from the client that left these marks.
    /// They end, and the app says so of each in [`FromApp::Marks`], as of
    /// any that ends. actionsd meets none of them any more: until the app
    /// said so, work of its own that names one is refused.
    EndMarks {
        /// The marks, by [`Mark::number`].
        marks: Vec<u64>,
    },
    /// Which queries clients are to be told the changes of, in place of
    /// those named before.
    Watch {
        /// The queries.
        queries: Vec<Watched>,
    },
    /// What an argument may be.
    Complete {
        /// actionsd's number for the question.
        ask: AskNumber,
        /// The query or the prompt the argument is of.
        action: String,
        /// The argument.
        argument: String,
        /// What the client has of its value.
        typed: String,
    },
    /// The messages of a prompt.
    Prompt {
        /// actionsd's number for the question.
        ask: AskNumber,
        /// The prompt.
        prompt: String,
        /// Its arguments, as their types write them.
        arguments: Arguments,
    },
}

/// A client's call of an action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// Its number.
    pub call: CallNumber,
    /// Whose it is.
    pub client: Client,
    /// The action's ID, such as `note.set-pinned`.
    pub action: String,
    /// The arguments, which match the action's schema.
    pub arguments: Arguments,
    /// The window it names, by [`Window::number`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u32>,
    /// The one of several targets it names, by [`Target::number`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<u64>,
    /// Whether the person is asked first.
    pub go: Go,
}

/// Whether a call runs at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Go {
    /// Run it: no card is needed. An app that finds these arguments
    /// stricter than its manifest says does not: it answers with
    /// [`FromApp::Ready`], whose words say so ([`Shown::stricter`]).
    Run,
    /// Say the words for a card, and wait.
    Ask,
}

/// A query whose changes a client is told of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watched {
    /// actionsd's number for it, which [`FromApp::Changed`] gives back.
    pub number: u32,
    /// The query's ID.
    pub query: String,
    /// Its arguments.
    pub arguments: Arguments,
}

/// What the person answered to a card an app asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Answer {
    /// Yes, to these words. The app makes them again and goes on only if
    /// they are the same; else it asks again, with [`Ask::follows`].
    Yes {
        /// The digest of the words on the card.
        to: Digest,
    },
    /// No, or no answer: what the app tells whoever waits for it, in
    /// English.
    No {
        /// The words.
        why: String,
    },
}

/// What an app tells actionsd.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "kebab-case", deny_unknown_fields)]
pub enum FromApp {
    /// The first message.
    Hello {
        /// The highest version of the protocol the app speaks.
        version: u32,
        /// Its windows that are not private.
        windows: Vec<Window>,
        /// The documents open in them.
        documents: Vec<Document>,
        /// The marks on its state, which stored models and windows that
        /// came back have from before the app started.
        marks: Vec<Mark>,
    },
    /// The windows that are not private, in place of those said before.
    /// The one used last is first.
    Windows {
        /// The windows.
        windows: Vec<Window>,
    },
    /// The open documents, in place of those said before.
    Documents {
        /// The documents.
        documents: Vec<Document>,
    },
    /// The window a call is for, once its target is found.
    Target {
        /// The call.
        call: CallNumber,
        /// The number of the window's `wl_surface` object on the app's
        /// connection to the desktop, by which the window server marks it.
        surface: u32,
    },
    /// What the card of a call is to say, after [`Go::Ask`], and again
    /// when the words changed since; and after [`Go::Run`] for a call that
    /// is to be asked about more strictly than its action.
    Ready {
        /// The call.
        call: CallNumber,
        /// The words.
        shown: Shown,
    },
    /// How far a call's work is.
    Progress {
        /// The call.
        call: CallNumber,
        /// The part of it that is done, of 1, when that is known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<f64>,
        /// What it does now, in English.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    /// A call is over.
    Ended {
        /// The call.
        call: CallNumber,
        /// How it ended.
        end: End,
        /// The items it named or changed, for the log and for the cards
        /// that name them later.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        touched: Vec<Touched>,
    },
    /// A card is needed for work the app holds.
    Ask(Ask),
    /// The work of a card that is not answered yet was given up.
    Withdraw {
        /// The app's number for the card.
        ask: AskNumber,
    },
    /// Marks that clients' and pages' changes left since the last message
    /// of the kind, and those that ended, as the item they are on was
    /// changed by the person or is gone.
    Marks {
        /// The new ones, and those that changed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left: Vec<Mark>,
        /// The numbers of those that ended.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ended: Vec<u64>,
    },
    /// The answers of these queries differ from what they were, or may where
    /// a query answers later.
    Changed {
        /// The queries, by [`Watched::number`].
        queries: Vec<u32>,
    },
    /// What an argument may be, the best matches first.
    Completed {
        /// actionsd's number for the question.
        ask: AskNumber,
        /// At most [`NAMES_MOST`] values, each as the argument takes it.
        values: Vec<String>,
        /// Whether there are more.
        more: bool,
    },
    /// The messages of a prompt.
    Prompted {
        /// actionsd's number for the question.
        ask: AskNumber,
        /// The messages, or why there are none, in English.
        messages: Result<Vec<Message>, String>,
    },
    /// Something a client's or a page's chain did or was refused, for the
    /// log.
    Noted(Noted),
}

/// A window of an app's. A client learns its number alone, never its
/// title, which may hold what the person writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    /// Its number, from 1, which no later window of the app's has while it
    /// runs.
    pub number: u32,
    /// The number of its `wl_surface` object.
    pub surface: u32,
}

/// A document that is open in a window that is not private.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// Its ID, drawn at random when it was opened.
    pub id: String,
    /// The prefix of its type's queries, such as `markdown`.
    pub group: String,
    /// Its name.
    pub name: String,
}

/// One of several parts of a window that could take a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// The part's number in the app, which no other part has while the app
    /// runs. Clients are not told it: it goes to them sealed.
    pub number: u64,
    /// The number of its window.
    pub window: u32,
    /// Its role and its place among those of the role, such as "list 2".
    pub role: String,
}

/// How a call ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "end", rename_all = "kebab-case", deny_unknown_fields)]
pub enum End {
    /// The command ran.
    Done {
        /// The name of the undo step it left, if it left one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<String>,
    },
    /// The query, or the command that replies, gave this value, which is
    /// not wrapped.
    Value {
        /// The value.
        value: Value,
    },
    /// The person said no at the system's trusted prompt, or did not answer
    /// it, and nothing ran.
    Declined,
    /// `command_state` refused, and nothing ran.
    Refused {
        /// Why, in English.
        why: String,
    },
    /// The command is one that someone else set, and nothing ran.
    Managed {
        /// Why, in English.
        why: String,
        /// Why, in the person's language, for the card.
        managed: String,
        /// What the card is to say.
        shown: Shown,
    },
    /// The command ran and said that it could not do it.
    Failed {
        /// Why, in English.
        why: String,
    },
    /// The app stopped the work the call waited for.
    Stopped {
        /// Why, in English, when the app said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// Several parts could take it.
    Ambiguous {
        /// The parts, two at least.
        targets: Vec<Target>,
    },
    /// No part of a window that is not private takes it, or the document
    /// is not open.
    NoTarget,
    /// The target was not ready in ten seconds.
    Loading,
    /// A query that answers later did not in ten seconds.
    TookTooLong,
    /// The app does not take commands now, and did not in ten seconds.
    NotNow,
}

/// An item a call named, made or changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Touched {
    /// The type of its ID, one of the manifest's `ids`.
    pub kind: String,
    /// Its ID, as arguments and answers have it.
    pub id: String,
    /// Its name before the call, unless the call made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Its name after the call, unless the call removed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Whether the call changed it, and did not only name it.
    pub changed: bool,
}

/// A card an app asks for, for work it holds until the answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The app's number for it.
    pub ask: AskNumber,
    /// The number of the card it takes the place of: the person said yes
    /// to that one, and its words are no longer what would happen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<AskNumber>,
    /// What for.
    pub held: Held,
}

/// What an app holds until the person answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "held", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Held {
    /// A command that a client's chain reached, whose marks are stricter
    /// than those of the command the client called.
    Command {
        /// Whose chain it is.
        client: Client,
        /// The call that began it.
        call: CallNumber,
        /// The command's ID.
        action: String,
        /// What the card is to say.
        shown: Shown,
    },
    /// An address that a client's chain would open in the browser.
    Link {
        /// Whose chain it is.
        client: Client,
        /// The call that began it.
        call: CallNumber,
        /// The whole address.
        address: String,
    },
    /// A command that a web page the app shows sent over the bridge, or that
    /// the chain of one reached.
    PageCommand {
        /// The page's origin, such as `https://learn.example.org`.
        site: String,
        /// The ID of the command that the page sent.
        began: String,
        /// The ID of the one that waits: the same, or a stricter one of its
        /// chain.
        action: String,
        /// What the card is to say.
        shown: Shown,
    },
    /// An address that a web page the app shows would open in the browser
    /// with nothing that the person did.
    PageLink {
        /// The page's origin.
        site: String,
        /// The whole address.
        address: String,
    },
    /// Work of the app's own that would use what clients changed.
    Marked {
        /// What it would do.
        wants: Wants,
        /// The whole address it would open, for [`Wants::Open`] and nothing
        /// else. The person's yes is to this one alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        /// The marks it met, by [`Mark::number`].
        marks: Vec<u64>,
    },
}

/// What a client's or a page's change leaves on the app's state (section
/// 42.3 of the DukUI design): it says who is behind what the app would send
/// out later. It ends when the person allows that, when what it is on goes,
/// and when the person takes the app back from the client
/// ([`ToApp::EndMarks`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// Its number, which no other mark of the app's has, also after a
    /// restart.
    pub number: u64,
    /// Who changed it.
    pub by: By,
    /// The ID of the command the client or the page called.
    pub action: String,
    /// The name of the item it is on, as the person knows it, of at most
    /// [`ITEM_MOST`] bytes: actionsd cuts a longer one, and the person's
    /// yes is then to another name than the app has.
    pub item: String,
    /// When, in seconds since 1970.
    pub at: u64,
}

/// Who a mark is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "kebab-case", deny_unknown_fields)]
pub enum By {
    /// A client, by its name: its number may be of an actionsd that ended.
    Client {
        /// Its name.
        name: String,
    },
    /// A web page the app shows.
    Page {
        /// The site's origin.
        site: String,
    },
    /// Another program that changed a file of the app's own.
    Program {
        /// The program, as the system says who it is.
        program: String,
    },
}

/// A message of a prompt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Message {
    /// Words, of the app's own.
    Text {
        /// Whether they are the model's and not the person's.
        #[serde(default)]
        assistant: bool,
        /// The words.
        text: String,
    },
    /// The answer of a query of the app's, which actionsd reads as the
    /// client's own read of it, and asks about as one.
    Query {
        /// The query's ID.
        query: String,
        /// Its arguments.
        arguments: Arguments,
    },
}

/// Something for the log that is no call of a client's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Noted {
    /// Whose chain it was in.
    pub by: By,
    /// The ID of the command that began the chain.
    pub first: String,
    /// The command that was reached, if it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// What happened.
    pub what: What,
}

/// What a chain did or was refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case", deny_unknown_fields)]
pub enum What {
    /// A command was refused, as clients may not send it.
    NotScriptable,
    /// A command, a sensor or a call that sends was refused, as the first
    /// command does not name this identifier.
    Unnamed {
        /// The identifier, such as `device.camera`.
        identifier: String,
    },
    /// A chooser or a dialog was not opened.
    NotOpened {
        /// Which, such as "open file".
        dialog: String,
    },
    /// The clipboard was left as it was.
    NotCopied,
}
