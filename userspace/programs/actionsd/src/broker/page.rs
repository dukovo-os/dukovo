// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of Settings about AI assistants: what it shows, told anew as it
//! changes, and what the person presses there ([`actions::page`]).
//!
//! A connection comes here only once the kernel's report of it says that it is
//! Settings, which the desktop started ([`naming::is_settings`]). Being
//! Settings is enough for what makes clients do less. What lets one do more
//! takes the person's press besides, and Settings' word for that is not taken:
//! the window server is asked whether it saw one of theirs in a window of that
//! very process, and it says no for a program that drives the desktop. What was
//! asked is looked at before that, so that no press is spent on what is
//! refused, and again after it.
//!
//! [`naming::is_settings`]: crate::naming::is_settings

use std::time::Duration;

use actions::manage::{Reply, Request, TYPE_IT};
use actions::page::{Act, Answer, Class, Done, Page};
use consent::plain;

use super::{Broker, Stage, note, person};
use crate::catalog::{App, Catalog};
use crate::grants::{Listed, Which};
use crate::log::{Answered, By, Canceler, Did, Filter, What, did};
use crate::manage;
use crate::now::Now;
use crate::state::{Conn, Does};
use crate::who::{AppKey, Identity};

/// How soon after it was told a page is told anew: a client that goes through
/// a list changes it with each call, and nobody reads faster.
const TOLD_EACH: Duration = Duration::from_secs(1);

/// How often it is looked at when nothing happened: a day begins, and what was
/// loosened for the person typing ends with time alone.
const LOOKED_EACH: Duration = Duration::from_mins(1);

/// The most clients that the page has. It lists those that asked for anything
/// last, and `actions` lists every one.
const CLIENTS_MOST: usize = 100;

/// What the page hears that names a client or an app which is not there.
const GONE: &str = "this client may not use that any more";

/// What it hears when the window server saw no press.
const NO_PRESS: &str = "the desktop saw no press of yours for it: press it again";

/// What a page that is open was told.
#[derive(Debug)]
pub(super) struct Follows {
    /// The lines it has.
    told: Vec<String>,
    /// Whether they are out.
    is_out: bool,
    /// When it was looked at last.
    looked: Duration,
    /// When it is next.
    due: Duration,
}

impl Follows {
    /// When the page is to be told anew: not before it took what it was told.
    pub(super) fn next_tick(&self) -> Option<Duration> {
        self.is_out.then_some(self.due)
    }

    /// All it was told is out.
    pub(super) fn written(&mut self) {
        self.is_out = true;
    }

    /// Something happened that it may show.
    pub(super) fn turns(&mut self) {
        self.due = self.due.min(self.looked + TOLD_EACH);
    }
}

impl Broker {
    /// Answers the one request of the connection `conn` of Settings, which
    /// runs as `process`.
    pub(super) fn shows(&mut self, conn: Conn, process: u64, line: &[u8], now: Now) {
        match serde_json::from_slice(line) {
            Ok(Request::List) => self.lists(conn),
            Ok(Request::Log { since, app, client }) => {
                self.logs(conn, Filter { since, app, client, key: None }, person::whole);
            }
            Ok(Request::Did { client }) => {
                let its = Filter { key: Some(client), ..Filter::default() };
                self.logs(conn, its, |record, catalog| match record.what {
                    What::More { calls, .. } => Some(Reply::Did(Done::more(record.at, calls))),
                    _ => did(record).map(|did| Reply::Did(done_of(&did, catalog))),
                });
            }
            Ok(Request::Page) => {
                let (told, looked, due) = (Vec::new(), now.tick, now.tick);
                let follows = Follows { told, is_out: true, looked, due };
                self.stage(conn, Stage::Follows(Box::new(follows)));
            }
            Ok(Request::Act { act }) => match (self.can(&act), act.press()) {
                (Err(why), _) => self.fails(conn, why),
                (Ok(()), None) => self.acts(conn, &act, now),
                (Ok(()), Some(press)) => {
                    let serial = self.state.new_serial();
                    self.stage(conn, Stage::Pressed(serial, Box::new(act)));
                    self.state.does.push(Does::DidPress { serial, process, press });
                }
            },
            Ok(_) => self.fails(conn, TYPE_IT),
            Err(error) => self.fails(conn, &format!("the request does not read: {error}")),
        }
    }

    /// The window server says whether the person did the press it was asked
    /// about under the number `serial`.
    pub(super) fn did_press(&mut self, serial: u32, did: bool, now: Now) {
        let mut conns = self.conns.iter();
        let waits = conns.find_map(|(conn, one)| match &one.stage {
            Stage::Pressed(asked, act) if *asked == serial => Some((*conn, Act::clone(act))),
            _ => None,
        });
        let Some((conn, act)) = waits else { return };
        match self.can(&act) {
            _ if !did => self.fails(conn, NO_PRESS),
            Err(why) => self.fails(conn, why),
            Ok(()) => self.acts(conn, &act, now),
        }
    }

    /// Whether `act` names what is there.
    fn can(&self, act: &Act) -> Result<(), &'static str> {
        let is_there = match act {
            Act::StopAll | Act::AskEach | Act::AskAsLoosened { .. } => true,
            Act::Stop { client } => self.keyed(client).is_some(),
            Act::TakeBack { client, app } => {
                self.keyed(client).is_some_and(|who| !self.found(&who, app.as_deref()).is_empty())
            }
            Act::AskAgain { client, app, .. } => self.asked_in(client, app).is_some(),
            Act::Loosen { client, app, class, .. } => {
                matches!(class, Class::Reads | Class::Changes)
                    && self.asked_in(client, app).is_some()
            }
        };
        if is_there { Ok(()) } else { Err(GONE) }
    }

    /// Does what the person pressed: whether they may was looked at.
    fn acts(&mut self, conn: Conn, act: &Act, now: Now) {
        let what = match act {
            Act::StopAll => return self.stop_managed(conn, Some(true), &By::Person, now),
            Act::Stop { client } => self.keyed(client).map(|who| self.stops_one(&who, now)),
            Act::TakeBack { client, app } => {
                let found = self.keyed(client).map(|who| self.found(&who, app.as_deref()));
                let found = found.unwrap_or_default();
                let said = self.takes_back(&found, (&By::Person, Canceler::Person), now);
                return self.took(conn, said);
            }
            Act::AskAgain { client, app, class } => self.asked_in(client, app).map(|(who, app)| {
                let state = &mut self.state;
                let Some(offered) = state.catalog.app(&app) else { return what_of(&app, *class) };
                state.grants.tighten(&who, offered, *class, &state.in_conversation);
                what_of(&app, *class)
            }),
            Act::Loosen { client, app, class, .. } => {
                return self.loosens(conn, (client, app), *class, now);
            }
            Act::AskEach => {
                let turned = self.state.grants.ask_each(true);
                turned.then(|| "that clients do any change without asking".to_owned())
            }
            Act::AskAsLoosened { .. } => {
                if self.state.grants.ask_each(false) {
                    let what = "clients ask as it was loosened for each".to_owned();
                    note(&mut self.state, By::Person, None, What::Loosened { what }, now);
                }
                None
            }
        };
        if let Some(what) = &what {
            let what = What::TakenBack { what: what.clone() };
            note(&mut self.state, By::Person, None, what, now);
        }
        self.took(conn, what);
    }

    /// Answers the page about what the person took back. That it is not on
    /// the disk is on the page itself for as long as it is so: it is done, and
    /// an answer that it failed would say that it is not.
    fn took(&mut self, conn: Conn, what: impl IntoIterator<Item = String>) {
        // The words are for whoever types it.
        let _ = self.keeps_taken(what);
        self.replies(conn, &[]);
    }

    /// Ends what the client `who` does now, and has it ask about each change
    /// again, as if the person had loosened nothing for it.
    fn stops_one(&mut self, who: &Identity, now: Now) -> String {
        self.state.grants.tighten_all(who);
        if let Some(client) = self.state.clients.of(who) {
            self.calls.taken_back(&mut self.state, client, None, Canceler::Person, now);
        }
        format!("what {} did, and all it may do without asking", self.name(who))
    }

    fn loosens(&mut self, conn: Conn, (client, app): (&str, &str), class: Class, now: Now) {
        let asked = self.asked_in(client, app);
        let name = asked.as_ref().map_or_default(|(who, _)| self.name(who));
        let state = &mut self.state;
        let offered = asked.as_ref().and_then(|(who, app)| Some((who, state.catalog.app(app)?)));
        let Some((who, offered)) = offered else { return self.fails(conn, GONE) };
        if !state.grants.loosen(who, offered, class, &state.in_conversation, now) {
            return self.fails(conn, GONE);
        }
        let what = format!("{name} does not ask for {}", what_of(&offered.key, class));
        note(&mut self.state, By::Person, None, What::Loosened { what }, now);
        self.replies(conn, &[]);
    }

    /// The client that `key` names, of those that may use apps.
    fn keyed(&self, key: &str) -> Option<Identity> {
        let found = self.state.grants.who().find(|who| self.state.clients.key(who) == key);
        found.cloned()
    }

    /// The client that `key` names and its app with the ID `app`, if it has
    /// that and the app offers anything.
    fn asked_in(&self, key: &str, app: &str) -> Option<(Identity, AppKey)> {
        let who = self.keyed(key)?;
        let found = self.found(&who, Some(app));
        let app = found.into_iter().find_map(|listed| match listed.which {
            Which::Grant { app, .. } => Some(app),
            _ => None,
        })?;
        self.state.catalog.app(&app).map(|App { key, .. }| (who, key.clone()))
    }

    /// What there is to take back from `who`: its app with the ID `app`, or
    /// with none that it may use apps at all.
    fn found(&self, who: &Identity, app: Option<&str>) -> Vec<Listed> {
        let mut found = self.state.grants.list();
        found.retain(|listed| match (&listed.which, app) {
            (Which::Use { client }, None) => client == who,
            (Which::Grant { client, app }, Some(id)) => client == who && app.id == id,
            _ => false,
        });
        found
    }

    /// What `who` is called.
    fn name(&self, who: &Identity) -> String {
        manage::names(&self.state.grants).remove(who).unwrap_or_default()
    }

    /// Tells each page that is open and due what it shows now, if that is
    /// another than it was.
    pub(super) fn tells_pages(&mut self, now: Now) {
        let is_due = |stage: &Stage| match stage {
            Stage::Follows(follows) => follows.next_tick().is_some_and(|due| due <= now.tick),
            _ => false,
        };
        if !self.conns.values().any(|one| is_due(&one.stage)) {
            return;
        }
        match self.state.log.counts() {
            // The rest of the log is read at the next ticks, which are due
            // at once for as long as the page is.
            Ok(None) => return,
            Ok(Some(_)) => {}
            Err(error) => {
                let why = format!("what clients did is not counted whole: {error}");
                self.state.does.push(Does::Report { why });
                return;
            }
        }
        let lines = self.page(now);
        for (conn, one) in &mut self.conns {
            let Stage::Follows(follows) = &mut one.stage else { continue };
            if follows.next_tick().is_none_or(|due| due > now.tick) {
                continue;
            }
            follows.looked = now.tick;
            follows.due = now.tick + LOOKED_EACH;
            if follows.told != lines {
                let conn = *conn;
                let writes = lines.iter().map(|line| Does::Write { conn, line: line.clone() });
                self.state.does.extend(writes);
                follows.told.clone_from(&lines);
                follows.is_out = false;
            }
        }
    }

    /// The lines of the page.
    fn page(&mut self, now: Now) -> Vec<String> {
        let state = &mut self.state;
        let names = manage::names(&state.grants);
        let tally = state.log.counts().ok().flatten();
        let mut clients = state.grants.page(&state.catalog, &state.in_conversation, now);
        clients.sort_by_key(|(_, client)| std::cmp::Reverse(client.used));
        clients.truncate(CLIENTS_MOST);
        for (who, client) in &mut clients {
            client.key = state.clients.key(who);
            if let Some(name) = names.get(who) {
                client.name.clone_from(name);
            }
            let works = state.clients.of(who).and_then(|number| self.calls.works_in(number));
            client.works = works.map(|app| plain(state.catalog.name(app).unwrap_or(&app.id)));
            if let Some(tally) = tally {
                client.today = tally.ran_on(&client.key, now.wall);
                let done = tally.last(&client.key);
                client.done = done.map(|did| done_of(did, &state.catalog)).collect();
            }
        }
        let page = Page {
            stopped: state.stopped,
            asks_each: state.grants.asks_each(),
            not_kept: self.not_kept.clone(),
            clients: clients.len(),
        };
        let clients = clients.into_iter().map(|(_, client)| Reply::Client(Box::new(client)));
        std::iter::once(Reply::Page(page))
            .chain(clients)
            .map(|reply| manage::line(&reply))
            .collect()
    }
}

/// What of an app is asked about, for the log.
fn what_of(app: &AppKey, class: Class) -> String {
    let what = match class {
        Class::Reads => "what it reads",
        Class::Changes => "what it changes",
        Class::Looks | Class::EachConversation | Class::AlwaysAsked | Class::NeverOffered => {
            "what it does"
        }
    };
    format!("{what} in {}", app.id)
}

fn done_of(did: &Did, catalog: &Catalog) -> Done {
    let title = catalog.texts(&did.app.key).title(&did.action).unwrap_or(&did.action);
    Done {
        at: did.at,
        app: plain(&did.app.key.id),
        name: plain(&did.app.name),
        action: plain(&did.action),
        title: plain(title),
        answer: match did.answer {
            None => Answer::NotAsked,
            Some(Answered::Allowed | Answered::Relaxed | Answered::Always) => Answer::Yes,
            Some(Answered::Refused | Answered::Never | Answered::Closed) => Answer::No,
            Some(
                Answered::Unanswered | Answered::Waited | Answered::Away | Answered::AskManager,
            ) => Answer::Unanswered,
            Some(Answered::NotAllowed) => Answer::NotAllowed,
        },
        ran: did.ran,
        more: 0,
    }
}
