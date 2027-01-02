// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests play the desktop, bundled, the apps and the person.

use std::time::Duration;

use dukui_actions_protocol::{
    Answer as ToldApp, Ask, Call, CallNumber, Document, End, FromApp, Go, Held, Mark, Piece, Shown,
    Target, ToApp, Touched, VERSION, Window,
};
use manifest::bundle::actions::{ActionId, AppKind};
use serde_json::{Value, json};
use window_protocols::consent::{Answer, How, Rule};

use super::{Calls, WAITS};
use crate::catalog::{App, Catalog};
use crate::grants::Grants;
use crate::links::bundled::Unreached;
use crate::log::{By, Filter, Log, Record, What};
use crate::now::Now;
use crate::samples::{
    NOW, Scratch, action, app, assistant, declared, mail, notes, plugin, program, remote, typing,
};
use crate::state::{
    Asker, Came, CardNumber, ClientNumber, Conn, Does, Link, Order, Running, State, Wants,
};
use crate::store::Store;
use crate::told::Told;
use crate::who::{AppKey, Named};

mod acting;
mod apps;
mod asking;
mod desktop;
mod doubt;
mod held;
mod logged;
mod older;
mod pages;
mod presses;
mod prompt;
mod running;
mod stopped;
mod strict;
mod watching;

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_mins(1);
/// In which one owner's clients get few first cards.
const HOUR: Duration = Duration::from_hours(1);

/// Everything around the calls.
struct World {
    state: State,
    calls: Calls,
    now: Now,
    /// What was to be done outside and no step of the test looked at.
    does: Vec<Does>,
    came: Vec<(Asker, Came)>,
    links: u64,
    askers: u64,
    scratch: Scratch,
}

/// An app with a window, documents and commands of every kind.
fn board() -> App {
    let mut scroll = action("list.select", "command", "view", &json!({}));
    scroll["owner"] = "component".into();
    let mut text = action("page.text", "query", "read", &json!({"document": {"type": "string"}}));
    text["owner"] = "document".into();
    let mut export = action("note.export", "command", "change", &json!({}));
    export["output_schema"] = json!({"type": "string"});
    export["output_wrapped"] = true.into();
    let mut sync = action("note.sync", "command", "change", &json!({}));
    sync["long"] = true.into();
    let mut repair = action("disk.repair", "command", "change", &json!({}));
    repair["uses"] = json!(["system.elevate"]);
    let mut sum_up = action("note.sum-up", "prompt", "read", &json!({"note": {"type": "string"}}));
    sum_up["scriptable"] = true.into();
    let mut hidden = action("note.purge", "command", "change", &json!({}));
    hidden["scriptable"] = false.into();
    let choose = action(
        "note.choose",
        "query",
        "read",
        &json!({
            "note": {"$ref": "#/$defs/note-id"},
        }),
    );
    let list = [
        action("note.list", "query", "read", &json!({})),
        choose,
        scroll,
        text,
        export,
        sync,
        repair,
        sum_up,
        hidden,
    ];
    app("board", "Board", false, &list)
}

/// `apps`, each of the kind by which the clients here ask for it.
fn catalog(mut apps: Vec<App>) -> Catalog {
    for app in &mut apps {
        app.actions.kinds = kinds(kind(app));
    }
    Catalog::of(apps)
}

fn kinds(word: &str) -> Vec<AppKind> {
    serde_json::from_value(json!([word])).unwrap()
}

fn kind(app: &App) -> &'static str {
    match app.short.as_str() {
        "notes" => "notes",
        "mail" => "mail",
        _ => "tasks",
    }
}

impl World {
    fn new(name: &str) -> World {
        let scratch = Scratch::new(&format!("call-{name}"));
        let log = Log::open(&Store::new(scratch.dir())).unwrap();
        let mut state = State::new(Grants::default(), log);
        state.catalog = catalog(vec![notes(), mail(), board()]);
        state.grants.ruled(Rule::Allowed, NOW);
        World {
            state,
            calls: Calls::default(),
            now: NOW,
            does: Vec::new(),
            came: Vec::new(),
            links: 0,
            askers: 0,
            scratch,
        }
    }

    /// Time passes, and everything that is late is looked at in its time.
    fn wait(&mut self, time: Duration) {
        let until = self.now.after(time);
        while let Some(next) = self.calls.next_tick().filter(|next| *next <= until.tick) {
            self.now = self.now.after(next.saturating_sub(self.now.tick));
            self.calls.tick(&mut self.state, self.now);
        }
        self.now = until;
        // The rule is told anew each minute at the most, which is not what
        // most tests are about.
        self.state.grants.ruled(Rule::Allowed, self.now);
    }

    fn client(&mut self, named: Named) -> ClientNumber {
        let prefixes = self.state.prefixes(&named);
        self.state.clients.number(named, prefixes)
    }

    /// The person at a prompt, whom they let use `apps`.
    fn person_with(&mut self, shell: u64, apps: &[&App]) -> ClientNumber {
        self.client_with(typing(shell), apps)
    }

    /// `named`, whom the person let use `apps`.
    fn client_with(&mut self, named: Named, apps: &[&App]) -> ClientNumber {
        let client = self.client(named);
        for app in apps {
            let asker = self.wants(client, Wants::Access { words: kind(app).into() });
            while let Some(card) = self.card_out() {
                self.answer(card, Answer::Allowed);
            }
            assert_eq!(self.came_for(asker), [Came::Has(app.key.clone())]);
        }
        self.does.clear();
        client
    }

    fn wants(&mut self, client: ClientNumber, wants: Wants) -> Asker {
        self.wants_on(u64::from(client), client, wants)
    }

    fn wants_on(&mut self, conn: u64, client: ClientNumber, wants: Wants) -> Asker {
        self.askers += 1;
        let asker = Asker { conn: Conn(conn), number: self.askers };
        self.calls.wants(&mut self.state, asker, client, wants, self.now);
        asker
    }

    fn call(&mut self, client: ClientNumber, app: &App, action: &str, args: &Value) -> Asker {
        self.wants(client, Wants::Call(order(app, action, args)))
    }

    fn cancel(&mut self, asker: Asker, client: ClientNumber) {
        self.calls.wants(&mut self.state, asker, client, Wants::Cancel, self.now);
    }

    /// Takes in what is to be done outside.
    fn look(&mut self) {
        self.does.append(&mut self.state.does);
        while let Some(came) = self.calls.next() {
            self.came.push(came);
        }
    }

    /// What `asker` heard since the last time.
    fn came_for(&mut self, asker: Asker) -> Vec<Came> {
        self.look();
        let (its, others) =
            std::mem::take(&mut self.came).into_iter().partition(|(who, _)| *who == asker);
        self.came = others;
        its.into_iter().map(|(_, came): (Asker, Came)| came).collect()
    }

    /// `asker` heard `told` and nothing else.
    #[track_caller]
    fn told(&mut self, asker: Asker, told: Told) {
        assert_eq!(self.came_for(asker), [Came::Told(told)]);
    }

    /// How often `asker` heard that its call waits for the person, before
    /// anything else it was told.
    fn waits(&mut self, asker: Asker) -> usize {
        self.look();
        let waits = Came::Progress { part: None, text: WAITS.to_owned() };
        let before = self.came.len();
        let mut passed = false;
        self.came.retain(|(who, came)| {
            passed |= *who == asker && *came != waits;
            passed || *who != asker
        });
        before - self.came.len()
    }

    /// Takes what `finds` picks out of what is to be done.
    fn take<T>(&mut self, finds: impl Fn(&Does) -> Option<T>) -> Vec<T> {
        self.look();
        let mut found = Vec::new();
        self.does.retain(|does| match finds(does) {
            Some(one) => {
                found.push(one);
                false
            }
            None => true,
        });
        found
    }

    /// The app is reached and says hello, with no window.
    fn app_runs(&mut self, app: &App) -> Link {
        self.app_runs_with(app, Vec::new(), Vec::new())
    }

    fn app_runs_with(&mut self, app: &App, windows: Vec<Window>, marks: Vec<Mark>) -> Link {
        let link = self.app_is_reached(app);
        self.app_says(
            link,
            FromApp::Hello { version: VERSION, windows, documents: Vec::new(), marks },
        );
        let hello = ToApp::Hello { version: VERSION };
        let hellos = self.take(|does| match does {
            Does::Tell { link: to, message } if *to == link && *message == hello => Some(()),
            _ => None,
        });
        assert_eq!(hellos.len(), 1);
        link
    }

    /// bundled gives a connection to the app, as it was asked to.
    #[track_caller]
    fn app_is_reached(&mut self, app: &App) -> Link {
        assert_eq!(self.reaches(), std::slice::from_ref(&app.key));
        self.links += 1;
        let link = Link(self.links);
        self.calls.reached(&mut self.state, &app.key, Ok(link), self.now);
        self.calls.app_is(link, 1000 + link.0);
        link
    }

    fn app_is_not_there(&mut self, app: &App) {
        assert_eq!(self.reaches(), std::slice::from_ref(&app.key));
        let why = Err(Unreached::Gone("it does not run".into()));
        self.calls.reached(&mut self.state, &app.key, why, self.now);
    }

    fn reaches(&mut self) -> Vec<AppKey> {
        self.take(|does| match does {
            Does::Reach { app } => Some(app.clone()),
            _ => None,
        })
    }

    fn starts(&mut self) -> Vec<(u32, How)> {
        self.take(|does| match does {
            Does::Start { serial, how, .. } => Some((*serial, *how)),
            _ => None,
        })
    }

    fn app_says(&mut self, link: Link, message: FromApp) {
        self.calls.app(&mut self.state, link, message, self.now);
    }

    fn app_hears(&mut self, link: Link) -> Vec<ToApp> {
        self.take(|does| match does {
            Does::Tell { link: to, message } if *to == link => Some(message.clone()),
            _ => None,
        })
    }

    /// The one call the app was given since the last time.
    #[track_caller]
    fn app_gets(&mut self, link: Link) -> Call {
        match &self.app_hears(link)[..] {
            [ToApp::Call(call)] => call.clone(),
            other => panic!("the app heard {other:?}"),
        }
    }

    /// The app gets a call to run at once.
    #[track_caller]
    fn app_runs_call(&mut self, link: Link) -> CallNumber {
        let call = self.app_gets(link);
        assert_eq!(call.go, Go::Run);
        call.call
    }

    /// The app gets a call and says what its card is to say.
    #[track_caller]
    fn app_words(&mut self, link: Link, words: &Shown) -> CallNumber {
        let call = self.app_gets(link);
        assert_eq!(call.go, Go::Ask);
        self.app_says(link, FromApp::Ready { call: call.call, shown: words.clone() });
        call.call
    }

    fn app_ends(&mut self, link: Link, call: CallNumber, end: End) {
        self.app_says(link, FromApp::Ended { call, end, touched: Vec::new() });
    }

    fn is_left(&mut self, link: Link) -> bool {
        !self
            .take(|does| match does {
                Does::Leave { link: of } if *of == link => Some(()),
                _ => None,
            })
            .is_empty()
    }

    /// Every card that went out since the last time.
    fn cards(&mut self) -> Vec<(CardNumber, consent::Card, bool)> {
        self.take(|does| match does {
            Does::Card { card, shows, follows, .. } => Some((*card, (**shows).clone(), *follows)),
            _ => None,
        })
    }

    fn card_out(&mut self) -> Option<CardNumber> {
        let mut cards = self.cards();
        assert!(cards.len() <= 1, "more than one card: {cards:?}");
        cards.pop().map(|(card, ..)| card)
    }

    /// The one card that is out.
    #[track_caller]
    fn card(&mut self) -> (CardNumber, consent::Asks) {
        let cards = self.cards();
        let [(card, shows, _)] = &cards[..] else { panic!("the cards: {cards:?}") };
        (*card, shows.asks.clone())
    }

    fn withdrawn(&mut self) -> Vec<CardNumber> {
        self.take(|does| match does {
            Does::Withdraw { card } => Some(*card),
            _ => None,
        })
    }

    /// The person sees the one card that is out for `time`.
    #[track_caller]
    fn card_shows(&mut self, time: Duration) -> CardNumber {
        let (card, _) = self.card();
        self.calls.shown(&mut self.state, card, self.now);
        self.wait(time);
        card
    }

    fn answer(&mut self, card: CardNumber, answer: Answer) {
        self.calls.answered(&mut self.state, card, answer, 0, self.now);
    }

    /// The person gives `answer` to the one card that is out.
    #[track_caller]
    fn person(&mut self, answer: Answer) {
        let (card, _) = self.card();
        self.answer(card, answer);
    }

    fn locks(&mut self, locked: bool) {
        self.state.locked = locked;
        if locked {
            self.state.grants.locked();
            self.calls.locked(&mut self.state, self.now);
        }
    }

    /// Every record of the log.
    fn log(&self) -> Vec<Record> {
        let mut reading = self.state.log.read(Filter::default()).unwrap();
        let mut records = Vec::new();
        while let Some(more) = reading.more().unwrap() {
            records.extend(more);
        }
        records
    }

    /// The calls the log has, each with how it ended.
    fn logged(&self) -> Vec<(String, crate::log::End)> {
        let calls = self.log().into_iter().filter_map(|record| match record.what {
            What::Call { action, end, .. } => Some((action, end)),
            _ => None,
        });
        calls.collect()
    }

    /// Nothing is left of any call.
    #[track_caller]
    fn is_at_rest(&self) {
        let calls = &self.calls;
        assert!(calls.open.is_empty(), "{:?}", calls.open);
        assert!(calls.askers.is_empty() && calls.loads.is_empty() && calls.of_app.is_empty());
        assert!(calls.cards.is_empty() && calls.asking.is_empty() && calls.behind.is_empty());
    }
}

fn order(app: &App, action: &str, args: &Value) -> Order {
    Order {
        app: app.key.clone(),
        action: ActionId(action.into()),
        arguments: args.as_object().unwrap().clone(),
        window: None,
        target: None,
    }
}

/// What a card says: `text`.
fn words(text: &str) -> Shown {
    Shown {
        says: vec![Piece::Words(text.into())],
        lines: Vec::new(),
        question: String::new(),
        items: Vec::new(),
        acts_on: None,
        stricter: None,
        acts: Vec::new(),
        by_prompt: false,
    }
}

fn note(id: &str) -> Value {
    json!({ "note": id })
}

fn done() -> End {
    End::Done { undo: None }
}

fn window(number: u32) -> Window {
    Window { number, surface: 10 + number }
}

const PIN: &str = "note.set-pinned";
