// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One connection's side of MCP: the [`Desk`].
//!
//! The protocol itself is the `mcp` crate's [`Connection`]. A desk says
//! what the client may see ([`lists`]), checks what it asks and turns it
//! into [`Wants`], and turns what [`Came`] of them into results. It waits
//! for nothing and changes nothing outside itself: what it wants is its
//! answer to whatever it is told, and [`call`](crate::call) carries that
//! out.
//!
//! Which apps a client may name is said once, in [`View::reaches`]. A name
//! of anything else is answered like the name of nothing, in every method,
//! so a client learns nothing of what else is installed.

mod arguments;
mod lists;
mod own;
mod prompt;
mod quoted;
mod resource;
mod result;
mod target;
mod task;
#[cfg(test)]
mod tests;
mod tool;
mod watch;

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mcp::connection::{Connection, Event, Key};
use mcp::elicit::Forms;
use mcp::protocol::{ClientCan, Step};
use mcp::seal::Sealer;
use mcp::server::Failure;
use mcp::tasks::Tasks;

use crate::catalog::{App, Prefixes, ReadFile};
use crate::now::Now;
use crate::state::{Came, ClientNumber, Happened, Running, State, Wants};
use crate::who::{AppKey, Identity, Named};

/// Whether a call's arguments fit its action's schema, as a desk checks
/// them, for the fuzz target `actions-arguments`.
pub use self::arguments::check as check_arguments;
use self::lists::Serving;
use self::prompt::Prompting;
use self::tool::Calling;
use self::watch::{Listening, Watch};

/// The least time between two notices that one resource changed. The design
/// (43.2) joins them to one a second, so that a subscription does not tell
/// when the person types, key by key.
const CHANGE_GAP: Duration = Duration::from_secs(1);

/// How many forms sent in an answer the desk keeps the targets of, for a
/// client that says no to one: more than it has out at once.
const ASKED_MOST: usize = 8;

/// What a desk may see now.
pub struct View<'a> {
    /// What the parts share.
    pub state: &'a State,
    /// Whose desk it is.
    pub client: ClientNumber,
    /// The apps that run.
    pub running: &'a dyn Running,
    /// Reads a file of an app's folder.
    pub open: &'a ReadFile<'a>,
    /// When it is.
    pub now: Now,
}

impl<'a> View<'a> {
    fn named(&self) -> Option<&'a Named> {
        self.state.clients.get(self.client).map(|client| &client.named)
    }

    fn prefixes(&self) -> Option<&'a Prefixes> {
        self.state.clients.get(self.client).map(|client| &client.prefixes)
    }

    /// The apps the client may name in any method, in the order they were
    /// granted: those granted to it. The system's own that are not are told
    /// to it by name and ID alone, by `apps` (design 43.3), since an app's
    /// descriptions reach only the clients the person granted it to.
    fn reaches(&self) -> Vec<&'a App> {
        let Some(named) = self.named() else { return Vec::new() };
        let granted = self.state.grants.granted(named);
        granted.iter().filter_map(|key| self.state.catalog.app(key)).collect()
    }

    /// Whether the grant of `app` holds. One that lapsed, or that an update
    /// ended, is asked for again at the next call. Until then lists tell the
    /// client what the app offers, and nothing of what is open in it.
    fn holds(&self, app: &App) -> bool {
        let Some(named) = self.named() else { return false };
        let own = match &named.identity {
            Identity::App(own) => self.state.catalog.app(own),
            _ => None,
        };
        self.state.grants.holds(named, own, app, self.now)
    }

    /// Whether `app` is one of [`View::reaches`].
    fn reach(&self, app: &AppKey) -> Option<&'a App> {
        self.reaches().into_iter().find(|reached| reached.key == *app)
    }

    /// The app the client calls `prefix`.
    fn reach_prefix(&self, prefix: &str) -> Option<(&'a App, &'a str)> {
        let prefixes = self.prefixes()?;
        let app = self.reach(prefixes.app(prefix)?)?;
        Some((app, prefixes.prefix(&app.key)?))
    }

    fn time(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.now.wall)
    }
}

/// What a desk wants of the rest of the service.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// What the client wants, under the desk's number for who waits.
    Wants(u64, Wants),
    /// The client was given names it did not call for.
    Showed(Showed),
}

/// The client was given names that it did not call for, such as a
/// document's name in a list: the caller logs it, counts it as a read and
/// as IDs handed out.
#[derive(Clone, Debug, PartialEq)]
pub struct Showed {
    /// Whose names.
    pub app: AppKey,
    /// What they are, in words for the log.
    pub what: String,
    /// The IDs given with them, by their type.
    pub ids: Vec<(String, String)>,
}

/// What a number the desk gave out waits for.
#[derive(Debug)]
enum Pending {
    Call(Box<Calling>),
    /// `request_access`.
    Access(Key),
    /// `resources/read` of this address.
    Read {
        key: Key,
        uri: String,
    },
    Complete(Key),
    Prompt(Box<Prompting>),
    /// A query inside the prompt under this number.
    Embedded(u64),
    /// The watch of this address.
    Watch(String),
}

impl Pending {
    /// The request that is answered with what comes for it.
    fn key(&self) -> Option<Key> {
        match self {
            Pending::Call(calling) => calling.held(),
            Pending::Access(key) | Pending::Read { key, .. } | Pending::Complete(key) => Some(*key),
            Pending::Prompt(prompting) => Some(prompting.key),
            Pending::Embedded(_) | Pending::Watch(_) => None,
        }
    }
}

/// One connection's MCP side.
#[derive(Debug)]
pub struct Desk {
    connection: Connection,
    /// Seals the cursors of lists. Without one, every list has one page.
    sealer: Option<Sealer>,
    /// Seals the forms that ask for a target. Without it, a client is told
    /// the targets in an error.
    forms: Option<Forms>,
    tasks: Tasks,
    /// Keys the tokens by which a form names a target.
    salt: [u8; 16],
    /// The last number given.
    last: u64,
    pending: BTreeMap<u64, Pending>,
    /// What is subscribed to, by its address.
    watches: BTreeMap<String, Watch>,
    listening: BTreeMap<Key, Listening>,
    /// When the list of resources was last said to have changed.
    listed_at: Option<Duration>,
    /// Whether it changed since.
    list_changed: bool,
    wishes: Vec<Wish>,
    /// The forms sent last, each by its sealed state with its targets in
    /// words.
    asked: VecDeque<(String, String)>,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk::new()
    }
}

impl Desk {
    /// A desk that has read nothing.
    #[must_use]
    pub fn new() -> Desk {
        Desk {
            connection: Connection::new(),
            sealer: Sealer::new().ok(),
            forms: Forms::new().ok(),
            tasks: Tasks::default(),
            salt: mcp::seal::random().unwrap_or_default(),
            last: 0,
            pending: BTreeMap::new(),
            watches: BTreeMap::new(),
            listening: BTreeMap::new(),
            listed_at: None,
            list_changed: false,
            wishes: Vec::new(),
            asked: VecDeque::new(),
        }
    }

    /// Takes one line of the client's.
    pub fn said(&mut self, view: &View<'_>, line: &[u8]) -> Vec<Wish> {
        let serving = Serving::new(view, self.sealer.as_ref()).with_tasks(&self.tasks);
        // The connection refuses only while what it wrote waits to be taken,
        // and the caller takes all of it after everything it tells the desk.
        let _ = self.connection.feed(&serving, line);
        let shown = serving.shown.take();
        self.wishes.extend(shown.into_iter().map(Wish::Showed));
        while let Some(event) = self.connection.next_event() {
            self.event(view, event);
        }
        std::mem::take(&mut self.wishes)
    }

    /// Takes what came for the asker `number`.
    pub fn came(&mut self, view: &View<'_>, number: u64, came: Came) -> Vec<Wish> {
        let last = came.is_last();
        match self.pending.get(&number) {
            None => {}
            Some(Pending::Watch(_)) => self.watched(view, number, came),
            Some(pending) => {
                if let Came::Progress { part, text } = &came {
                    let key = match pending {
                        Pending::Embedded(prompt) => {
                            self.pending.get(prompt).and_then(Pending::key)
                        }
                        other => other.key(),
                    };
                    self.progress(view, number, key, *part, text);
                } else if last {
                    let pending = self.pending.remove(&number);
                    if let Some(pending) = pending {
                        self.ended(view, number, pending, came);
                    }
                }
            }
        }
        std::mem::take(&mut self.wishes)
    }

    fn ended(&mut self, view: &View<'_>, number: u64, pending: Pending, came: Came) {
        match pending {
            Pending::Call(calling) => self.call_ended(view, number, *calling, came),
            Pending::Access(key) => self.access_ended(view, key, came),
            Pending::Read { key, uri } => self.read_ended(view, key, &uri, came),
            Pending::Complete(key) => self.complete_ended(view, key, came),
            Pending::Prompt(prompting) => self.prompt_began(view, number, *prompting, came),
            Pending::Embedded(prompt) => self.embedded_ended(view, prompt, came),
            Pending::Watch(_) => {}
        }
    }

    /// Takes a change in what the client may see.
    pub fn changed(&mut self, view: &View<'_>, happened: &Happened) -> Vec<Wish> {
        match happened {
            Happened::Apps(_) => {
                for change in [mcp::subscribe::Change::Tools, mcp::subscribe::Change::Prompts] {
                    self.notice(view, &change);
                }
                self.list_changed = true;
                self.drop_unreachable(view);
            }
            Happened::Open(app) => {
                let has_documents = view.reach(app).is_some_and(resource::has_documents);
                self.list_changed |= has_documents;
                self.drop_unreachable(view);
            }
        }
        self.flush(view);
        std::mem::take(&mut self.wishes)
    }

    /// Takes that time has passed.
    pub fn tick(&mut self, view: &View<'_>) -> Vec<Wish> {
        self.tasks.sweep(view.time());
        self.forms_ran_out(view);
        self.flush(view);
        std::mem::take(&mut self.wishes)
    }

    /// When [`Desk::tick`] has something to do, by [`Now::tick`].
    #[must_use]
    pub fn next_tick(&self) -> Option<Duration> {
        let forms = self.pending.values().filter_map(|pending| match pending {
            Pending::Call(calling) => calling.expires,
            _ => None,
        });
        let list =
            self.list_changed.then(|| self.listed_at.map_or(Duration::ZERO, |at| at + CHANGE_GAP));
        let changes = self.watches.values().filter_map(Watch::due);
        forms.chain(list).chain(changes).min()
    }

    /// The next line for the client, without its end.
    pub fn next_line(&mut self) -> Option<String> {
        self.connection.next_message()
    }

    /// Whether nothing is to be read from the client now.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.connection.is_busy()
    }

    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn want(&mut self, pending: Pending, wants: Wants) -> u64 {
        let number = self.number();
        let tasked = matches!(&pending, Pending::Call(calling) if calling.held().is_none());
        self.pending.insert(number, pending);
        self.wishes.push(Wish::Wants(number, wants));
        if tasked {
            self.wishes.push(Wish::Wants(number, Wants::Task));
        }
        number
    }

    /// Answers the request `key`.
    fn answer(&mut self, view: &View<'_>, key: Key, reply: Result<mcp::protocol::Reply, Failure>) {
        let serving = Serving::new(view, self.sealer.as_ref());
        self.connection.answer(&serving, key, reply);
    }

    fn event(&mut self, view: &View<'_>, event: Event) {
        match event {
            Event::Request { key, step, client, retry } => {
                self.request(view, key, step, client, retry.as_ref());
            }
            Event::Canceled { key, .. } => self.canceled(key),
            Event::Unsubscribed(uri) => self.unsubscribed(&uri),
        }
    }

    fn request(
        &mut self,
        view: &View<'_>,
        key: Key,
        step: Step,
        client: ClientCan,
        retry: Option<&mcp::elicit::Retry>,
    ) {
        match step {
            Step::Call { name, arguments, .. } => {
                self.tool_call(view, key, &name, arguments, client, retry);
            }
            Step::Read(uri) => self.read(view, key, uri),
            Step::Prompt { name, arguments } => self.prompt(view, key, &name, arguments),
            Step::Complete(completion) => self.complete(view, key, completion),
            Step::Subscribe(uri) => self.subscribe(view, key, uri),
            Step::Listen(filter) => self.listen(view, key, filter),
            Step::Task(request) => self.task(view, key, &request),
            // The connection answers these itself.
            Step::Answer(_) | Step::Unsubscribe(_) => {}
        }
    }

    fn canceled(&mut self, key: Key) {
        if self.listening.remove(&key).is_some() {
            self.release_all();
            return;
        }
        for watch in self.watches.values_mut() {
            watch.subscribes.retain(|waits| *waits != key);
        }
        self.release_all();
        let found = self.pending.iter().find(|(_, pending)| pending.key() == Some(key));
        let Some(number) = found.map(|(number, _)| *number) else { return };
        let Some(pending) = self.pending.remove(&number) else { return };
        let running = match &pending {
            Pending::Prompt(prompting) => prompting.embedded.map_or(number, |embedded| {
                self.pending.remove(&embedded);
                embedded
            }),
            _ => number,
        };
        self.wishes.push(Wish::Wants(running, Wants::Cancel));
    }

    /// Sends one notice of `change` to who listens for it.
    fn notice(&mut self, view: &View<'_>, change: &mcp::subscribe::Change) {
        let serving = Serving::new(view, self.sealer.as_ref());
        self.connection.changed(&serving, change);
    }

    /// Sends the notices that waited for their time.
    fn flush(&mut self, view: &View<'_>) {
        let now = view.now.tick;
        if self.list_changed && self.listed_at.is_none_or(|at| now >= at + CHANGE_GAP) {
            self.list_changed = false;
            self.listed_at = Some(now);
            self.notice(view, &mcp::subscribe::Change::Resources);
        }
        let due: Vec<String> = self
            .watches
            .iter_mut()
            .filter(|(_, watch)| watch.due().is_some_and(|due| due <= now))
            .map(|(uri, watch)| {
                watch.sent(now);
                uri.clone()
            })
            .collect();
        for uri in due {
            self.notice(view, &mcp::subscribe::Change::Resource(uri));
        }
    }
}
