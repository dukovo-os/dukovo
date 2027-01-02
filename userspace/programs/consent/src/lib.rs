// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards that ask the person before an AI client uses their apps
//! (ADR 1048), as data: actionsd(8) writes a card into sealed memory and
//! hands it to the window server with the request `card` of
//! `dukovo_consent_v1`, and the window server reads it here.
//!
//! A card says who the client is, from what the kernel and the system's
//! services say of it, and what it asks for. The window server writes the
//! card's own words around that, so no client and no app chooses a word
//! that reads as the system's. What an app or a client did choose, such
//! as a name, an argument or an address, is [plain](plain()) data in the
//! place the card has for it.
//!
//! Which cards are asked, and what may be relaxed, is actionsd's to
//! decide. [`Card::read`] holds a card to the rules that keep it
//! readable: every text is there where it must be and no longer than its
//! place allows, and no list is longer than the person can be asked to
//! read.
//!
//! A change of the desktop's own app holds [acts](Act) beside its words: what
//! the window server itself does once the person said yes (ADR 1271).

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

mod act;
mod asker;
mod plain;
#[cfg(test)]
mod tests;

pub use act::{
    ACTS_MOST, Act, DESKTOP, DESKTOP_NAME_MOST, Desktop, Layout, read_loosened, write_loosened,
};
pub use asker::Asker;
pub use plain::{plain, plain_address, shown_as_is};

/// How many bytes a card's file has at the most.
pub const CARD_MOST: usize = 256 * 1024;

/// How many bytes a name or a short text has at the most.
pub const NAME_MOST: usize = 400;

/// How many bytes a value has at the most: an argument, a command line or
/// an address, whose whole text the person can open.
pub const VALUE_MOST: usize = 64 * 1024;

/// How many apps a card offers at the most.
pub const APPS_MOST: usize = 24;

/// How many pieces a sentence has, and how many lines and notes a card,
/// at the most.
pub const PARTS_MOST: usize = 64;

/// A card: who asks, and for what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// Who the client is.
    pub client: Client,
    /// What a manager is asked about when the person asks them to let the
    /// client in: its name and what tells it from another of that name.
    pub name: String,
    /// What it asks for.
    pub asks: Asks,
}

/// An app the person has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// Its bundle's ID, which names its icon.
    pub id: String,
    /// Its name, from its signed bundle.
    pub name: String,
}

/// Who a client is, as the system knows it: never what it says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Client {
    /// An app that declared itself a client when it was installed.
    App {
        /// The app.
        app: App,
    },
    /// The commands the person types themselves at the prompt of a
    /// terminal the system started.
    Typed {
        /// The terminal.
        terminal: App,
        /// Which of its windows, from 1.
        window: u32,
    },
    /// One process that an app or a terminal is answerable for.
    Program {
        /// Whose it is: the app whose sandbox it runs in, or else the
        /// nearest app or terminal that started it.
        owner: App,
        /// Whether the owner is a terminal, in which the person ran it.
        terminal: bool,
        /// The path of the file it runs.
        path: String,
        /// Its command line, which it can set to anything.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        command: String,
    },
    /// Code of others' that an app runs for the person, and says so.
    Plugin {
        /// The app.
        app: App,
        /// The plug-in's name, as the app gives it.
        name: String,
    },
    /// A web page that an app shows, which asks for the app's own commands
    /// or opens an address.
    Page {
        /// The app.
        app: App,
        /// The origin of its site, such as `https://learn.example.org`.
        /// Empty for a page that no site sent, such as one of the app's own.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        site: String,
    },
    /// A program in a box of the person's, which has some of their folders
    /// and nothing else of theirs.
    Boxed {
        /// What the program is called.
        program: String,
        /// The box's name.
        name: String,
        /// The path of the file it runs, in the box.
        path: String,
    },
    /// A program outside the person's desktop.
    Remote {
        /// The account that signed in.
        user: String,
        /// How it came.
        over: Over,
        /// The address it came from, if it came over the network.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        from: String,
        /// The path of the file it runs.
        path: String,
        /// Its command line, which it can set to anything.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        command: String,
    },
}

/// How a client outside the desktop came to the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Over {
    /// A sign-in over SSH.
    Ssh,
    /// The web console's terminal.
    Web,
    /// A sign-in at a text console.
    Console,
    /// A job the timer service started.
    Job,
    /// Another desktop session, or a service.
    Other,
}

/// What a client asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "for", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Asks {
    /// To use the person's apps at all: a client's first card.
    Use {
        /// What the person's managers allow.
        #[serde(default)]
        rule: Rule,
    },
    /// To use one app: of the ones that match its words, the person picks
    /// one or none.
    Grant {
        /// The words the client asked with.
        query: String,
        /// The apps that match, one at least.
        apps: Vec<Offer>,
    },
    /// To use an app that nothing installed matches.
    NoMatch {
        /// The words the client asked with.
        query: String,
        /// The apps that match and that the person chose not to be asked
        /// about again. The client never learns of them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kept: Vec<String>,
    },
    /// To have an app do something.
    Change(Change),
    /// To read something of an app's that is the person's own.
    Read(Read),
    /// To open an address, for a chain of commands a client or a page
    /// began.
    Link {
        /// The whole address.
        address: String,
    },
    /// Not the client but an app: its own work is about to use something
    /// the client changed.
    Marked(Marked),
    /// To reach an app's own data from outside the app's sandbox, with one
    /// command (bundle(1)'s `data`), or by the arguments the app is run
    /// with.
    Data(Data),
    /// That programs outside the person's desktop may ask as well.
    Remotes,
}

/// What the person's managers allow AI clients on the account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rule {
    /// The person decides.
    #[default]
    Allowed,
    /// A manager is asked first: the card offers that in place of a yes.
    Ask,
    /// No client is allowed: the card says so and offers Close alone.
    Never,
}

/// An app a client may be let use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// The app.
    pub app: App,
    /// Its own words of what it offers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub says: String,
    /// What the client would be told of as it happens, such as "new
    /// mail", in the app's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub events: String,
    /// Whether it ships skills for AI clients.
    #[serde(default)]
    pub skills: bool,
    /// The titles of what an update added since the client was let use it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
}

/// A piece of a sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Piece {
    /// Words of the app's own.
    Words(String),
    /// The name of a thing, or a value: data, which the card shows apart.
    Name(String),
}

/// An argument the sentence did not place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// What the app calls it.
    pub label: String,
    /// Its value.
    pub value: String,
}

/// Something the person should know before they answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "note", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Note {
    /// The client read from this app a while ago, so what the card
    /// carries may come from there.
    ReadFrom {
        /// The app's name.
        app: String,
        /// How long ago, in seconds.
        ago: u64,
    },
    /// This item was changed by a client.
    Changed {
        /// Whose client.
        client: String,
        /// The item's name.
        item: String,
        /// How long ago, in seconds.
        ago: u64,
    },
    /// This item was given its name by a client.
    Renamed {
        /// Whose client.
        client: String,
        /// The name it has.
        item: String,
        /// The name it had.
        was: String,
        /// How long ago, in seconds.
        ago: u64,
    },
    /// An update added actions to the app since the person was last told
    /// what it offers.
    Offers {
        /// The app's name.
        app: String,
        /// The actions' titles.
        added: Vec<String>,
    },
    /// The person let the client make such changes unasked, and it made so
    /// many of them in the last minute that this card asks whether they are
    /// meant.
    Often {
        /// How many.
        changes: u32,
    },
}

/// Something an app is to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// The app.
    pub app: App,
    /// What it would do, in the app's words.
    pub does: Vec<Piece>,
    /// The arguments the sentence did not place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// What the person should know of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// The title of the command the client called, where that is another
    /// command, which led to this one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub through: String,
    /// The app's own question for a command it asks the person about.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub question: String,
    /// Whether the person cannot undo it.
    #[serde(default)]
    pub lasting: bool,
    /// Whether the person may choose not to be asked again.
    #[serde(default)]
    pub relaxes: bool,
    /// Whether that choice holds for this conversation with the client alone.
    #[serde(default)]
    pub briefly: bool,
    /// Why the person cannot allow it, for a command someone else set. The
    /// card has Close alone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub managed: String,
    /// What the window server does for it, all of it or nothing, at most
    /// [`ACTS_MOST`]: only for [`DESKTOP`], the desktop's own app. The card
    /// then says these in the window server's words, and none of the app's
    /// (`does`, `lines`, `through`, `question`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<Act>,
}

/// Something a client would read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    /// The app it is of.
    pub app: App,
    /// What it would read, in the app's words.
    pub reads: Vec<Piece>,
    /// The arguments the sentence did not place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// What the person should know of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Whether it goes on reading as this changes.
    #[serde(default)]
    pub stays: bool,
    /// Whether the person may choose not to be asked again.
    #[serde(default)]
    pub relaxes: bool,
    /// Whether that choice holds for this conversation with the client alone.
    #[serde(default)]
    pub briefly: bool,
}

/// Work of an app's own that would use what a client changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marked {
    /// The app.
    pub app: App,
    /// What it would do with it.
    pub wants: Wants,
    /// The whole address it would open, for [`Wants::Open`] and nothing
    /// else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The items, one at least.
    pub items: Vec<Item>,
    /// Whether the person may choose always, which is offered only for
    /// what sends data out.
    #[serde(default)]
    pub always: bool,
}

/// What an app would do with what a client changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wants {
    /// Send it out.
    Send,
    /// Open it in the browser.
    Open,
    /// Copy it.
    Copy,
    /// Show it as a notification.
    Notify,
    /// Give it to another app.
    Share,
    /// Print it.
    Print,
    /// Use the camera with it.
    Camera,
    /// Use the microphone with it.
    Microphone,
    /// Use the machine's place with it.
    Location,
    /// Record the screen with it.
    Screen,
    /// Ask for an administrator's rights with it.
    Elevate,
}

/// An item a client changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// Its name.
    pub name: String,
    /// Whose client changed it.
    pub client: String,
    /// The title of the command it changed it through.
    pub through: String,
    /// How long ago, in seconds.
    pub ago: u64,
}

/// One command that would reach an app's own data. The card shows the whole
/// of it, as it is all that a yes is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    /// The app whose data it is.
    pub app: App,
    /// What the command does with it.
    pub reach: Reach,
    /// The program that runs, written as a shell reads it.
    pub program: String,
    /// Its arguments, all of them, each as a shell reads it back.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
    /// The folder it runs in.
    pub folder: String,
}

/// What a command does with an app's own data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reach {
    /// It reads it.
    Read,
    /// It reads and changes it.
    Change,
    /// It reads it as it was in the snapshot of this name.
    Snapshot(String),
    /// It is the app itself, whose arguments have it read its data, give it
    /// out or change it.
    Arguments {
        /// Whether the same program is not asked about again while it runs.
        once: bool,
    },
}

/// What is wrong with a card's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It is no card: what the reader says of it.
    Unread(String),
    /// A text is empty that says something the card needs.
    Empty(&'static str),
    /// A text is longer than its place allows.
    Long(&'static str),
    /// A list has nothing in it, or more than a card holds.
    Count(&'static str),
    /// It holds acts of the desktop's, and is another app's change.
    NotTheDesktop,
    /// It would have the person not be asked again about an act that is
    /// asked about each time.
    Loose,
}

impl core::fmt::Display for Fault {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Fault::Unread(why) => write!(f, "not a card: {why}"),
            Fault::Empty(what) => write!(f, "{what} is empty"),
            Fault::Long(what) => write!(f, "{what} is too long"),
            Fault::Count(what) => write!(f, "too few or too many {what}"),
            Fault::NotTheDesktop => write!(f, "only the desktop's own app has acts"),
            Fault::Loose => write!(f, "an act is loosened that is asked about each time"),
        }
    }
}

impl std::error::Error for Fault {}

/// A text that has to be there, of `most` bytes at the most.
fn needed(what: &'static str, text: &str, most: usize) -> Result<(), Fault> {
    if text.trim().is_empty() { Err(Fault::Empty(what)) } else { fits(what, text, most) }
}

/// A text of `most` bytes at the most.
fn fits(what: &'static str, text: &str, most: usize) -> Result<(), Fault> {
    if text.len() > most { Err(Fault::Long(what)) } else { Ok(()) }
}

/// A list of `most` at the most, and of one at least if `some`.
fn counted<T>(what: &'static str, list: &[T], some: bool, most: usize) -> Result<(), Fault> {
    if list.len() > most || some && list.is_empty() { Err(Fault::Count(what)) } else { Ok(()) }
}

impl App {
    fn check(&self) -> Result<(), Fault> {
        needed("an app's ID", &self.id, NAME_MOST)?;
        needed("an app's name", &self.name, NAME_MOST)
    }
}

impl Client {
    fn check(&self) -> Result<(), Fault> {
        match self {
            Client::App { app } => app.check(),
            Client::Typed { terminal, .. } => terminal.check(),
            Client::Program { owner, path, command, .. } => {
                owner.check()?;
                needed("the client's path", path, NAME_MOST)?;
                fits("the client's command line", command, VALUE_MOST)
            }
            Client::Plugin { app, name } => {
                app.check()?;
                needed("the plug-in's name", name, NAME_MOST)
            }
            Client::Page { app, site } => {
                app.check()?;
                fits("the page's site", site, NAME_MOST)
            }
            Client::Boxed { program, name, path } => {
                needed("the program's name", program, NAME_MOST)?;
                needed("the box's name", name, NAME_MOST)?;
                needed("the client's path", path, NAME_MOST)
            }
            Client::Remote { user, from, path, command, .. } => {
                needed("the client's account", user, NAME_MOST)?;
                fits("the client's address", from, NAME_MOST)?;
                needed("the client's path", path, NAME_MOST)?;
                fits("the client's command line", command, VALUE_MOST)
            }
        }
    }
}

/// A sentence, which says something.
fn sentence(pieces: &[Piece]) -> Result<(), Fault> {
    counted("words", pieces, true, PARTS_MOST)?;
    let mut says = false;
    for piece in pieces {
        let (Piece::Words(text) | Piece::Name(text)) = piece;
        fits("a sentence", text, VALUE_MOST)?;
        says |= !text.trim().is_empty();
    }
    if says { Ok(()) } else { Err(Fault::Empty("a sentence")) }
}

/// The arguments and the notes below a sentence.
fn below(lines: &[Line], notes: &[Note]) -> Result<(), Fault> {
    counted("arguments", lines, false, PARTS_MOST)?;
    counted("notes", notes, false, PARTS_MOST)?;
    for line in lines {
        needed("an argument's label", &line.label, NAME_MOST)?;
        fits("an argument", &line.value, VALUE_MOST)?;
    }
    for note in notes {
        match note {
            Note::ReadFrom { app, .. } => needed("an app's name", app, NAME_MOST)?,
            Note::Changed { client, item, .. } => {
                needed("a client's name", client, NAME_MOST)?;
                fits("an item's name", item, VALUE_MOST)?;
            }
            Note::Renamed { client, item, was, .. } => {
                needed("a client's name", client, NAME_MOST)?;
                fits("an item's name", item, VALUE_MOST)?;
                fits("an item's name", was, VALUE_MOST)?;
            }
            Note::Offers { app, added } => {
                needed("an app's name", app, NAME_MOST)?;
                counted("new actions", added, true, PARTS_MOST)?;
                for title in added {
                    needed("a new action", title, NAME_MOST)?;
                }
            }
            Note::Often { .. } => {}
        }
    }
    Ok(())
}

impl Change {
    fn check_acts(&self) -> Result<(), Fault> {
        act::check(&self.acts)?;
        if !self.acts.is_empty() && self.app.id != DESKTOP {
            return Err(Fault::NotTheDesktop);
        }
        if self.relaxes && !self.acts.iter().all(Act::may_be_loosened) {
            return Err(Fault::Loose);
        }
        Ok(())
    }
}

impl Marked {
    fn check(&self) -> Result<(), Fault> {
        self.app.check()?;
        let address = self.address.as_deref();
        if self.wants == Wants::Open {
            needed("an address", address.unwrap_or_default(), VALUE_MOST)?;
        } else if address.is_some() {
            return Err(Fault::Count("addresses"));
        }
        counted("items", &self.items, true, PARTS_MOST)?;
        for item in &self.items {
            fits("an item's name", &item.name, VALUE_MOST)?;
            needed("a client's name", &item.client, NAME_MOST)?;
            needed("a command's title", &item.through, NAME_MOST)?;
        }
        Ok(())
    }
}

impl Asks {
    fn check(&self) -> Result<(), Fault> {
        match self {
            Asks::Use { .. } | Asks::Remotes => Ok(()),
            Asks::Grant { query, apps } => {
                fits("the words asked with", query, NAME_MOST)?;
                counted("apps", apps, true, APPS_MOST)?;
                for offer in apps {
                    offer.app.check()?;
                    fits("an app's words", &offer.says, VALUE_MOST)?;
                    fits("an app's events", &offer.events, NAME_MOST)?;
                    counted("new actions", &offer.added, false, PARTS_MOST)?;
                    for title in &offer.added {
                        needed("a new action", title, NAME_MOST)?;
                    }
                }
                Ok(())
            }
            Asks::NoMatch { query, kept } => {
                fits("the words asked with", query, NAME_MOST)?;
                counted("apps", kept, false, APPS_MOST)?;
                kept.iter().try_for_each(|name| needed("an app's name", name, NAME_MOST))
            }
            Asks::Change(change) => {
                change.app.check()?;
                sentence(&change.does)?;
                below(&change.lines, &change.notes)?;
                fits("a command's title", &change.through, NAME_MOST)?;
                fits("an app's question", &change.question, VALUE_MOST)?;
                fits("a reason", &change.managed, NAME_MOST)?;
                change.check_acts()
            }
            Asks::Read(read) => {
                read.app.check()?;
                sentence(&read.reads)?;
                below(&read.lines, &read.notes)
            }
            Asks::Link { address } => needed("an address", address, VALUE_MOST),
            Asks::Marked(marked) => marked.check(),
            Asks::Data(data) => {
                data.app.check()?;
                if let Reach::Snapshot(name) = &data.reach {
                    needed("a snapshot's name", name, NAME_MOST)?;
                }
                needed("a command's program", &data.program, VALUE_MOST)?;
                fits("a command's arguments", &data.args, VALUE_MOST)?;
                needed("a command's folder", &data.folder, VALUE_MOST)
            }
        }
    }
}

impl Card {
    /// The card `file` holds.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn read(file: &[u8]) -> Result<Card, Fault> {
        if file.len() > CARD_MOST {
            return Err(Fault::Long("the card"));
        }
        let card: Card =
            serde_json::from_slice(file).map_err(|error| Fault::Unread(error.to_string()))?;
        card.check()?;
        Ok(card)
    }

    /// The card as a file holds it.
    ///
    /// # Errors
    ///
    /// What is wrong with it, which would have the window server end the
    /// connection it came on.
    pub fn write(&self) -> Result<Vec<u8>, Fault> {
        self.check()?;
        let file = serde_json::to_vec(self).map_err(|error| Fault::Unread(error.to_string()))?;
        if file.len() > CARD_MOST { Err(Fault::Long("the card")) } else { Ok(file) }
    }

    fn check(&self) -> Result<(), Fault> {
        self.client.check()?;
        needed("the client's name", &self.name, NAME_MOST)?;
        self.asks.check()
    }
}
