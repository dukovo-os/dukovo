// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Streams, services and watched files as subscriptions: the items of a
//! stream arrive in order, one that is to come back does so after its
//! backoff's wait and not while nobody can see it, and a file's changes
//! are told as what became of it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_core::Stream;

use super::{TestApp, file_ref};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    Attributes, Backoff, Commands, Component, Connection, Cx, FileChange, FileRef, Origin,
    Subscriptions, Text, button, col, service, subscription, subscriptions, text, watch,
};

#[derive(Clone, Debug, PartialEq)]
enum FeedCommand {
    Toggle,
    Quote(u32),
    Connection(Connection),
}

impl Commands for FeedCommand {
    fn id(&self) -> &'static str {
        match self {
            FeedCommand::Toggle => "feed.toggle",
            FeedCommand::Quote(_) => "feed.quote",
            FeedCommand::Connection(_) => "feed.connection",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        (*self == FeedCommand::Toggle).then(|| Text::verbatim("Toggle"))
    }
}

/// How a feed gets its quotes.
#[derive(Clone, Copy, PartialEq)]
enum From {
    /// A stream of three.
    Three,
    /// A server that refuses.
    Refused,
}

/// Quotes from a stream, and how its connection stands.
struct Feed {
    from: From,
    comes_back: bool,
    background: bool,
    watching: bool,
    quotes: Vec<u32>,
    connection: Vec<&'static str>,
    /// What last went wrong.
    reason: Option<Text>,
    /// How many times the factory ran.
    made: Rc<Cell<u32>>,
}

impl Feed {
    fn new(from: From) -> Feed {
        Feed {
            from,
            comes_back: true,
            background: false,
            watching: true,
            quotes: Vec::new(),
            connection: Vec::new(),
            reason: None,
            made: Rc::default(),
        }
    }
}

/// The items, one after the other, and then the end.
struct Listed(VecDeque<u32>);

impl Stream for Listed {
    type Item = u32;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<u32>> {
        Poll::Ready(self.0.pop_front())
    }
}

async fn connect(from: From) -> Result<Listed, Text> {
    match from {
        From::Three => Ok(Listed([1, 2, 3].into())),
        From::Refused => Err(Text::verbatim("The server refused.")),
    }
}

impl Component for Feed {
    type Command = FeedCommand;

    fn view(&self) -> Element<FeedCommand> {
        col![
            text(format!("Quotes {:?}", self.quotes)),
            text(format!("Connection {}", self.connection.join(", "))),
            text(self.reason.clone().unwrap_or_else(|| Text::verbatim("All is well."))),
            button(FeedCommand::Toggle),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<FeedCommand> {
        subscriptions![self.watching.then(|| {
            let (from, made) = (self.from, Rc::clone(&self.made));
            let quotes = subscription::stream("quotes", move || {
                made.set(made.get() + 1);
                connect(from)
            });
            if !self.comes_back {
                return quotes.map(FeedCommand::Quote);
            }
            let quotes = quotes
                .reconnect(Backoff::standard(), FeedCommand::Connection)
                .map(FeedCommand::Quote);
            if self.background { quotes.in_background() } else { quotes }
        })]
    }

    fn run(&mut self, command: FeedCommand, _cx: &mut Cx<Feed>) {
        match command {
            FeedCommand::Toggle => self.watching = !self.watching,
            FeedCommand::Quote(quote) => self.quotes.push(quote),
            FeedCommand::Connection(connection) => self.connection.push(match connection {
                Connection::Open => "open",
                Connection::Offline => "offline",
                Connection::Retrying { after, reason } => {
                    assert!(after >= Duration::from_millis(800), "{after:?}");
                    self.reason = Some(reason);
                    "retrying"
                }
            }),
        }
    }
}

#[test]
fn a_stream_s_items_come_in_order_and_its_end_starts_nothing() {
    let feed = Feed { comes_back: false, ..Feed::new(From::Three) };
    let made = Rc::clone(&feed.made);
    let mut app = TestApp::showing(feed);
    app.settle();
    app.expect(Role::Label, "Quotes [1, 2, 3]");
    app.advance(Duration::from_secs(3600));
    app.expect(Role::Label, "Quotes [1, 2, 3]");
    app.expect(Role::Label, "Connection ");
    assert_eq!(made.get(), 1);
    // The state asks for it anew.
    app.click(Role::Button, "Toggle");
    app.click(Role::Button, "Toggle");
    app.settle();
    app.expect(Role::Label, "Quotes [1, 2, 3, 1, 2, 3]");
}

#[test]
fn a_connection_that_ends_or_fails_is_made_again_after_its_wait() {
    let feed = Feed::new(From::Three);
    let made = Rc::clone(&feed.made);
    let mut app = TestApp::showing(feed);
    app.settle();
    app.expect(Role::Label, "Connection open, retrying");
    app.expect(Role::Label, "The connection ended.");
    app.advance(Duration::from_millis(1300));
    assert_eq!(made.get(), 2);
    app.expect(Role::Label, "Quotes [1, 2, 3, 1, 2, 3]");
    drop(app);

    let feed = Feed::new(From::Refused);
    let made = Rc::clone(&feed.made);
    let mut app = TestApp::showing(feed);
    app.settle();
    app.expect(Role::Label, "Connection retrying");
    app.expect(Role::Label, "The server refused.");
    // Waits of about 1, 2, 4, 8, 16, 32 and then 60 seconds.
    app.advance(Duration::from_secs(600));
    assert!((13..=18).contains(&made.get()), "{} tries in ten minutes", made.get());
}

#[test]
fn a_test_drives_the_stream_in_place_of_its_factory() {
    let feed = Feed::new(From::Refused);
    let made = Rc::clone(&feed.made);
    let mut app = TestApp::showing(feed);
    app.stream("quotes").connect();
    app.stream("quotes").send(7_u32);
    app.expect(Role::Label, "Quotes [7]");
    // Open for long enough that the wait is the first again.
    for _ in 0..3 {
        app.advance(Duration::from_secs(31));
        app.stream("quotes").fail(Text::verbatim("The line broke."));
        app.advance(Duration::from_millis(1300));
        app.stream("quotes").send(8_u32);
    }
    app.expect(Role::Label, "Quotes [7, 8, 8, 8]");
    app.expect(Role::Label, "Connection open, retrying, open, retrying, open, retrying, open");
    app.expect(Role::Label, "The line broke.");
    assert_eq!(made.get(), 0);
    app.click(Role::Button, "Toggle");
    assert!(!app.stream("quotes").is_asked_for());
}

#[test]
fn a_connection_nobody_can_see_is_let_go_and_made_again_as_it_shows() {
    let mut app = TestApp::showing(Feed::new(From::Three));
    app.stream("quotes").send(1_u32);
    app.window(0).hide();
    assert!(!app.stream("quotes").is_asked_for());
    app.advance(Duration::from_secs(60));
    app.window(0).show();
    app.stream("quotes").send(2_u32);
    app.expect(Role::Label, "Quotes [1, 2]");
    app.expect(Role::Label, "Connection open, open");
    drop(app);

    let mut app = TestApp::showing(Feed { background: true, ..Feed::new(From::Three) });
    app.stream("quotes").connect();
    app.window(0).hide();
    app.stream("quotes").send(3_u32);
    app.window(0).show();
    app.expect(Role::Label, "Quotes [3]");
    app.expect(Role::Label, "Connection open");
}

#[test]
fn without_a_network_the_next_try_waits_for_one() {
    let mut app = TestApp::showing(Feed::new(From::Three));
    app.stream("quotes").connect();
    app.engine_mut().host.runtime_mut().flows_online(false);
    app.settle();
    app.expect(Role::Label, "Connection open");
    app.stream("quotes").end();
    app.expect(Role::Label, "Connection open, offline");
    app.advance(Duration::from_secs(600));
    app.expect(Role::Label, "Connection open, offline");
    app.engine_mut().host.runtime_mut().flows_online(true);
    app.stream("quotes").connect();
    app.expect(Role::Label, "Connection open, offline, open");
}

#[test]
fn each_item_begins_a_chain_of_the_app_s_own() {
    let mut app = TestApp::showing(Feed::new(From::Three));
    app.stream("quotes").connect();
    let before = app.chains().len();
    app.stream("quotes").send(1_u32);
    app.stream("quotes").send(2_u32);
    let chains = app.chains();
    assert_eq!(chains.len(), before + 2);
    assert!(chains[before..].iter().all(|chain| chain.origin == Origin::App));
    assert!(app.undo_names().is_empty());
}

#[derive(Clone, Debug, PartialEq)]
enum PageCommand {
    Look,
    Show(FileRef),
    File(FileChange),
    Event(u32),
}

impl Commands for PageCommand {
    fn id(&self) -> &'static str {
        match self {
            PageCommand::Look => "page.look",
            PageCommand::Show(_) => "page.show",
            PageCommand::File(_) => "page.file",
            PageCommand::Event(_) => "page.event",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        (*self == PageCommand::Look).then(|| Text::verbatim("Look"))
    }
}

/// What becomes of a file, and what a service says.
#[derive(Default)]
struct Page {
    file: Option<FileRef>,
    told: Vec<String>,
}

impl Component for Page {
    type Command = PageCommand;

    fn view(&self) -> Element<PageCommand> {
        col![text(format!("Told {}", self.told.join(", "))), button(PageCommand::Look)]
            .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<PageCommand> {
        subscriptions![
            self.file.as_ref().map(|file| watch(file, PageCommand::File)),
            service(Listed([4, 5].into()), PageCommand::Event),
        ]
    }

    fn run(&mut self, command: PageCommand, _cx: &mut Cx<Page>) {
        self.told.push(match command {
            PageCommand::Show(file) => {
                self.file = Some(file);
                return;
            }
            PageCommand::Look => "looked".to_owned(),
            PageCommand::File(FileChange::Changed) => "changed".to_owned(),
            PageCommand::File(FileChange::Renamed(file)) => format!("renamed {}", file.name()),
            PageCommand::File(FileChange::Removed) => "removed".to_owned(),
            PageCommand::Event(event) => event.to_string(),
        });
    }
}

#[test]
fn a_service_s_events_come_and_its_client_connects_once() {
    let mut app = TestApp::showing(Page::default());
    app.settle();
    app.expect(Role::Label, "Told 4, 5");
    app.click(Role::Button, "Look");
    app.expect(Role::Label, "Told 4, 5, looked");
}

#[test]
fn what_becomes_of_a_watched_file_is_told_as_the_test_settles() {
    let mut app = TestApp::showing(Page::default());
    app.settle();
    let folder = app.test_folder();
    let mut file = folder.file("plans.txt", "one");
    app.run(PageCommand::Show(file_ref(file.path())));
    app.expect(Role::Label, "Told 4, 5");
    file.write("two, longer");
    app.settle();
    app.expect(Role::Label, "Told 4, 5, changed");
    file.rename("notes.txt");
    app.settle();
    app.expect(Role::Label, "Told 4, 5, changed, renamed notes.txt");
    file.remove();
    app.settle();
    app.expect(Role::Label, "Told 4, 5, changed, renamed notes.txt, removed");
}
