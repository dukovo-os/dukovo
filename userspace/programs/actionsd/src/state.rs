// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the parts share, and what they say to each other.
//!
//! [`serve`](crate::serve) speaks MCP with a client and says what the
//! client [`Wants`]. [`call`](crate::call) carries it out, with the app
//! and the person, and says what [`Came`] of it. Both read and change one
//! [`State`]. Neither calls anything that waits: what is to be done
//! outside is left in [`State::does`], and
//! [`broker`](crate::broker) tells them what came back.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use consent::Act;
use dukui_actions_protocol::{Arguments, Document, Message, Target, ToApp, Window};
use manifest::bundle::actions::ActionId;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use window_protocols::consent::How;

use crate::carried::Carried;
use crate::catalog::Catalog;
use crate::catalog::prefix::Prefixes;
use crate::grants::Grants;
use crate::grants::pace::Pace;
use crate::log::{By, Log};
use crate::told::Told;
use crate::who::{AppKey, Identity, Named};

/// A connection to the service's socket. Never given twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Conn(pub u64);

/// A connection to a running app. Never given twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link(pub u64);

/// A card the window server was given. Never given twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CardNumber(pub u64);

/// A client, the same for all its connections while the service runs: apps
/// and the window server know it by this.
pub type ClientNumber = u32;

/// Something to be done outside. The order matters.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Write a line to a client.
    Write {
        /// To whom.
        conn: Conn,
        /// The line, without its end.
        line: String,
    },
    /// End a client's connection, once what was written is out.
    Close {
        /// Whose.
        conn: Conn,
    },
    /// Read no more from a client, or go on reading.
    Hold {
        /// From whom.
        conn: Conn,
        /// Whether to read no more.
        on: bool,
    },
    /// Say when this process ends.
    Watch {
        /// The process.
        process: u64,
    },
    /// Ask bundled(8) which app this process is the first of.
    RunOf {
        /// The process.
        process: u64,
    },
    /// Ask bundled(8) what the run that waits under this number asks.
    Asked {
        /// The run.
        run: u64,
    },
    /// Tell bundled(8) that the person allowed that run.
    Allow {
        /// The run.
        run: u64,
    },
    /// Ask bundled(8) for a connection to a running app.
    Reach {
        /// The app.
        app: AppKey,
    },
    /// Tell an app something.
    Tell {
        /// Which.
        link: Link,
        /// What.
        message: ToApp,
    },
    /// End the connection to an app.
    Leave {
        /// Which.
        link: Link,
    },
    /// Have the window server start an app.
    Start {
        /// The number its answer brings back.
        serial: u32,
        /// The app's ID.
        app: String,
        /// Whether it opens a window.
        how: How,
    },
    /// Ask the window server whether the person pressed Enter there.
    Typed {
        /// The number its answer brings back.
        serial: u32,
        /// The terminal's process.
        process: u64,
        /// The pseudo-terminal.
        terminal: u64,
    },
    /// Ask the window server whether the person pressed that themselves, a
    /// moment ago.
    DidPress {
        /// The number its answer brings back.
        serial: u32,
        /// The process of the program they pressed it in.
        process: u64,
        /// The serial of the event that the program was told of it by.
        press: u32,
    },
    /// Ask the window server what the person's managers allow.
    AskRule {
        /// The number its answer brings back.
        serial: u32,
        /// The client that the person asked them about, by the name its
        /// card had; empty for what they allow every client.
        client: String,
    },
    /// Show a card.
    Card {
        /// The card.
        card: CardNumber,
        /// Whose it is.
        client: ClientNumber,
        /// Whether it takes the place of the last one of the client's, to
        /// which the person said yes and whose words are no longer true.
        follows: bool,
        /// The card.
        shows: Box<consent::Card>,
    },
    /// Ask the window server for a serial for acts that need no card.
    Loosened {
        /// The number its answer brings back.
        request: u32,
        /// The client they are for.
        client: ClientNumber,
        /// The acts.
        acts: Vec<Act>,
    },
    /// Take a card back.
    Withdraw {
        /// The card.
        card: CardNumber,
    },
    /// Say whether every client is stopped.
    Stopped {
        /// The number of the window server's last word about it, 0 for none.
        heard: u32,
        /// Whether they are.
        stopped: bool,
    },
    /// Say which client had an app ask for an administrator's rights.
    Left {
        /// The number of [`Heard::WhoAsks`](crate::broker::Heard::WhoAsks).
        serial: u32,
        /// The client, if one may have.
        left: Option<WhoLeft>,
    },
    /// Say in the system's log what went wrong.
    Report {
        /// What, in words.
        why: String,
    },
    /// Show in the status area what a client does now.
    Client {
        /// The client.
        client: ClientNumber,
        /// Its name.
        name: String,
        /// What it does, in the person's language.
        doing: String,
    },
    /// Say by which key the changes of a client that was just named are noted.
    ClientKey {
        /// The client.
        client: ClientNumber,
        /// The key.
        key: String,
    },
    /// The client does nothing more.
    ClientGone {
        /// The client.
        client: ClientNumber,
    },
    /// Mark a window as one a client acts in.
    Acts {
        /// The client.
        client: ClientNumber,
        /// The process whose window it is.
        process: u64,
        /// The window's surface.
        surface: u32,
    },
    /// The client is done with the window.
    Done {
        /// The client.
        client: ClientNumber,
        /// The process whose window it is.
        process: u64,
        /// The window's surface.
        surface: u32,
    },
}

/// Who may be behind what an app asks an administrator's rights for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhoLeft {
    /// The client, if the service knows which one it is.
    pub who: Option<Named>,
    /// Its name, or that of the page or the program that it is.
    pub name: String,
    /// The title of the command it called.
    pub command: String,
    /// How long ago, in seconds.
    pub ago: u64,
}

/// Something a part changed that others show to clients.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    /// The apps a client may use are others than before.
    Apps(ClientNumber),
    /// The windows or the documents of an app changed, or it ended.
    Open(AppKey),
}

/// A client the service knows.
#[derive(Debug)]
pub struct Client {
    /// Who it is.
    pub named: Named,
    /// What its tools of each app are called. Made again when its apps
    /// change.
    pub prefixes: Prefixes,
}

/// Every client that is connected, or for which something still runs.
#[derive(Debug, Default)]
pub struct Clients {
    all: BTreeMap<ClientNumber, Client>,
    last: ClientNumber,
    /// What no other run of the service has. The keys of clients that end
    /// with their process have it in them, for the number of a process
    /// comes again once the computer starts anew.
    pub run: [u8; 16],
}

/// What the parts share.
#[derive(Debug)]
pub struct State {
    /// The apps that offer something.
    pub catalog: Catalog,
    /// What the person decided.
    pub grants: Grants,
    /// How often each client calls. A desk that answers a client itself
    /// counts that here too, and changes nothing else.
    pub pace: RefCell<Pace>,
    /// What each client read, and what clients changed.
    pub carried: Carried,
    /// The log.
    pub log: Log,
    /// The clients.
    pub clients: Clients,
    /// Whether the session is locked.
    pub locked: bool,
    /// Whether the person stopped every client.
    pub stopped: bool,
    /// The queries of the system's apps for which "Don't ask again" holds in
    /// one conversation alone, each by the app's ID and its own.
    pub in_conversation: BTreeSet<(String, String)>,
    /// What is to be done outside.
    pub does: Vec<Does>,
    /// What others are to be told of.
    pub happened: Vec<Happened>,
    /// The number of the last card.
    pub last_card: u64,
    /// The number of the last question to the window server.
    pub last_serial: u32,
}

/// Who waits for something a client wants: a request on a connection, a
/// task, a subscription, or a part of one of these. A connection's desk
/// gives the number, and never twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Asker {
    /// The connection.
    pub conn: Conn,
    /// The desk's number for it.
    pub number: u64,
}

/// A call of an action, before anything of it was checked but its
/// arguments, which match the action's schema.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    /// The app.
    pub app: AppKey,
    /// The action. The app has it, and clients may call it.
    pub action: ActionId,
    /// The arguments.
    pub arguments: Arguments,
    /// The window it names.
    pub window: Option<u32>,
    /// The one of several targets that the client chose, by the app's
    /// number for it.
    pub target: Option<u64>,
}

/// What a client wants that its desk cannot give it alone.
#[derive(Clone, Debug, PartialEq)]
pub enum Wants {
    /// To use an app: `request_access`. Answered with [`Came::Has`] or
    /// [`Came::Told`].
    Access {
        /// The words it asks with.
        words: String,
    },
    /// An action to run, or a query's answer. Answered with
    /// [`Came::Value`], [`Came::Done`], [`Came::Choose`] or
    /// [`Came::Told`], after any number of [`Came::Progress`].
    Call(Order),
    /// To be told when a query's answer changes, until it is canceled.
    /// Answered with [`Came::Watching`], and then a [`Came::Changed`] for
    /// each change, or with [`Came::Told`], which ends it, whenever it
    /// comes.
    Watch {
        /// The query.
        order: Order,
        /// Its address, which the card shows and the yes is kept with.
        address: String,
    },
    /// What an argument may be. Answered with [`Came::Completed`] or
    /// [`Came::Told`].
    Complete {
        /// The app.
        app: AppKey,
        /// The query or the prompt the argument is of.
        action: String,
        /// The argument.
        argument: String,
        /// What the client has of its value.
        typed: String,
    },
    /// The messages of a prompt. Answered with [`Came::Prompted`] or
    /// [`Came::Told`].
    Prompt {
        /// The app.
        app: AppKey,
        /// The prompt.
        prompt: ActionId,
        /// Its arguments.
        arguments: Arguments,
    },
    /// The client took a task for the call it wants under this asker, which
    /// therefore may work for as long as it does (design 43.2). It is not
    /// answered.
    Task,
    /// Nothing more: what the asker waits for, or is told of, stops. It is
    /// not answered.
    Cancel,
}

/// What came of what a client wants.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    /// The client may use this app.
    Has(AppKey),
    /// The answer of a query, or the reply of a command, not wrapped.
    Value(Value),
    /// The same, with the picture that the person marked, saw and sent for
    /// this very call: a PNG.
    Pictured(Value, Arc<[u8]>),
    /// The command ran.
    Done {
        /// The name of the undo step it left.
        undo: Option<String>,
    },
    /// Several parts of windows could take the call: the client names one.
    Choose(Vec<Target>),
    /// How far the work is.
    Progress {
        /// The part that is done, of 1, when that is known.
        part: Option<f64>,
        /// What it does now, in English.
        text: String,
    },
    /// The subscription stands.
    Watching,
    /// The answer of the query may have changed.
    Changed,
    /// What an argument may be, the best first.
    Completed {
        /// The values.
        values: Vec<String>,
        /// Whether there are more.
        more: bool,
    },
    /// The messages of a prompt, with the queries in it not yet asked.
    Prompted(Vec<Message>),
    /// It did not go, or is over, in the words the client hears.
    Told(Told),
}

/// The apps that run and have a connection.
pub trait Running {
    /// The windows of `app` that are not private, the one used last first;
    /// none if it does not run.
    fn windows(&self, app: &AppKey) -> &[Window];

    /// The documents open in them.
    fn documents(&self, app: &AppKey) -> &[Document];
}

impl State {
    /// With no app and no client yet.
    pub fn new(grants: Grants, log: Log) -> State {
        State {
            catalog: Catalog::default(),
            grants,
            pace: RefCell::default(),
            carried: Carried::default(),
            log,
            clients: Clients::default(),
            locked: false,
            stopped: false,
            in_conversation: BTreeSet::new(),
            does: Vec::new(),
            happened: Vec::new(),
            last_card: 0,
            last_serial: 0,
        }
    }

    /// A number for a new card.
    pub fn new_card(&mut self) -> CardNumber {
        self.last_card += 1;
        CardNumber(self.last_card)
    }

    /// A number for a question to the window server. None waits long
    /// enough for its number to come again.
    pub fn new_serial(&mut self) -> u32 {
        self.last_serial = self.last_serial.wrapping_add(1);
        self.last_serial
    }

    /// The client `named`, as the log names whose doing something was.
    pub fn by(&self, named: &Named) -> By {
        let key = self.clients.key(&named.identity);
        By::Client { name: named.name.clone(), owner: named.owner.clone(), key }
    }

    /// The names a client's tools have for the apps it may use now.
    pub fn prefixes(&self, named: &Named) -> Prefixes {
        Prefixes::of(&self.catalog, &self.grants.granted(named))
    }
}

impl Came {
    /// Whether nothing more comes for the asker.
    pub fn is_last(&self) -> bool {
        !matches!(self, Came::Progress { .. } | Came::Watching | Came::Changed)
    }
}

impl Clients {
    /// The number of the client `named` is, a new one if it is new.
    pub fn number(&mut self, named: Named, prefixes: Prefixes) -> ClientNumber {
        if let Some(number) = self.of(&named.identity) {
            // Its name may be another now, as an app's after an update.
            self.all.insert(number, Client { named, prefixes });
            return number;
        }
        // No number comes again before four billion clients came and went.
        self.last = self.last.wrapping_add(1).max(1);
        self.all.insert(self.last, Client { named, prefixes });
        self.last
    }

    /// The number of the client that is `identity`.
    pub fn of(&self, identity: &Identity) -> Option<ClientNumber> {
        self.all.iter().find(|(_, client)| client.named.identity == *identity).map(|(at, _)| *at)
    }

    /// What an app has to tell the client that is `identity` from every other
    /// for good, as in its notes of who changed what.
    pub fn key(&self, identity: &Identity) -> String {
        let mut hash = Sha256::new();
        hash.update(serde_json::to_vec(identity).unwrap_or_default());
        if !identity.lasts() {
            hash.update(self.run);
        }
        dkv::sums::hex(&hash.finalize())
    }

    /// The client `number`.
    pub fn get(&self, number: ClientNumber) -> Option<&Client> {
        self.all.get(&number)
    }

    /// The client `number`, to change.
    pub fn get_mut(&mut self, number: ClientNumber) -> Option<&mut Client> {
        self.all.get_mut(&number)
    }

    /// Every client.
    pub fn iter(&self) -> impl Iterator<Item = (ClientNumber, &Client)> {
        self.all.iter().map(|(number, client)| (*number, client))
    }

    /// Forgets the client `number`, which has no connection and for which
    /// nothing runs.
    pub fn forget(&mut self, number: ClientNumber) {
        self.all.remove(&number);
    }
}
