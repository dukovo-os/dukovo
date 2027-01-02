// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of Settings about AI assistants, as it is told and as the person
//! presses on it: what it shows, that nobody else hears or changes any of it,
//! and that nothing is loosened by it without a press of the person's own.

use dukui_actions_protocol::{CallNumber, Piece, Shown};

use super::*;

/// A page as a test reads it: what is said of all, and each client.
type Seen = (Value, Vec<Value>);

fn pins() -> Value {
    json!({"name": "notes_note_set_pinned", "arguments": {"note": "7"}})
}

impl World {
    /// Settings opens its page.
    fn opens_page(&mut self) -> Conn {
        let conn = self.settings();
        self.says(conn, &json!({"ask": "page"}));
        conn
    }

    /// What the page `conn` was told last, if anything since the last time.
    fn sees(&mut self, conn: Conn) -> Option<Seen> {
        self.passes(Duration::from_secs(1));
        let mut lines = self.lines(conn);
        self.hears(Heard::Written { conn });
        let last = lines.iter().rposition(|line| line["say"] == "page")?;
        let clients = lines.split_off(last + 1);
        let page = lines.pop().unwrap();
        assert_eq!(page["clients"], clients.len(), "{clients:?}");
        assert!(clients.iter().all(|line| line["say"] == "client"), "{clients:?}");
        Some((page, clients))
    }

    /// A page opened now, and closed again.
    #[track_caller]
    fn page(&mut self) -> Seen {
        let conn = self.opens_page();
        let seen = self.sees(conn).unwrap();
        self.hears(Heard::Left { conn });
        seen
    }

    /// Has `act` done from the page, whose press the desktop `did` see if it
    /// is asked: whether that was asked, and the error if there is one.
    fn presses(&mut self, act: &Value, did: bool) -> (bool, Option<String>) {
        let conn = self.settings();
        self.says(conn, &json!({"ask": "act", "act": act}));
        let asked = self.take(|does| match does {
            Does::DidPress { serial, process: 210, press: 77 } => Some(*serial),
            _ => None,
        });
        for serial in &asked {
            assert_eq!(
                self.lines(conn),
                [] as [Value; 0],
                "nothing is said before the desktop did"
            );
            self.hears(Heard::DidPress { serial: *serial, did });
        }
        assert!(self.is_closed(conn));
        let why = self.lines(conn).iter().find_map(|line| line["why"].as_str().map(str::to_owned));
        (!asked.is_empty(), why)
    }

    /// The app Notes runs, as the client `conn` lists its notes.
    fn runs_notes(&mut self, conn: Conn) -> Link {
        let id = self.requests(conn, "tools/call", &lists_notes());
        let link = self.app_runs(&notes(), Vec::new());
        let call = self.app_gets(link).call;
        let end = End::Value { value: json!({"names": []}) };
        let message = Box::new(FromApp::Ended { call, end, touched: vec![] });
        self.hears(Heard::App { link, message });
        self.text(conn, id);
        link
    }

    /// The client `conn` calls `tool`, whose app is at the end of `link`: the
    /// call, and whether a card about it is before the person.
    fn calls(&mut self, link: Link, conn: Conn, tool: &Value) -> (CallNumber, bool) {
        self.requests(conn, "tools/call", tool);
        let Call { call, go, .. } = self.app_gets(link);
        if go == Go::Ask {
            let shown = Shown {
                says: vec![Piece::Words("Pin it".into())],
                lines: Vec::new(),
                question: String::new(),
                items: Vec::new(),
                acts_on: None,
                stricter: None,
                acts: Vec::new(),
                by_prompt: false,
            };
            let message = Box::new(FromApp::Ready { call, shown });
            self.hears(Heard::App { link, message });
        }
        (call, go == Go::Ask)
    }

    /// Whether the call `tool` of `conn` waits for the person, whose card is
    /// answered with a no then.
    fn is_asked(&mut self, link: Link, conn: Conn, tool: &Value) -> bool {
        let (call, asks) = self.calls(link, conn, tool);
        if asks {
            self.person_answers(Answer::Refused);
        } else {
            let end = End::Done { undo: None };
            let message = Box::new(FromApp::Ended { call, end, touched: vec![] });
            self.hears(Heard::App { link, message });
        }
        // What came of it is another test's.
        self.lines(conn);
        asks
    }
}

fn loosen(client: &Value) -> Value {
    json!({
        "does": "loosen", "client": client["key"], "app": "org.example.notes",
        "class": "changes", "press": 77,
    })
}

/// What the client may do of `class` in its first app.
fn class<'a>(client: &'a Value, class: &str) -> &'a Value {
    let classes = client["apps"][0]["classes"].as_array().unwrap();
    classes.iter().find(|one| one["class"] == class).unwrap()
}

#[test]
fn the_page_says_what_a_client_may_do_and_did_and_again_as_that_changes() {
    let mut world = World::new("page");
    let page = world.opens_page();
    let (all, clients) = world.sees(page).unwrap();
    assert_eq!(all, json!({"say": "page", "stopped": false, "asks_each": false, "clients": 0}));
    assert!(clients.is_empty());
    world.passes(Duration::from_mins(3));
    assert_eq!(world.lines(page), [] as [Value; 0], "the same is not said again");

    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let id = world.requests(conn, "tools/call", &lists_notes());
    let link = world.app_runs(&notes(), Vec::new());
    let (_, clients) = world.sees(page).unwrap();
    let client = &clients[0];
    assert_eq!(client["name"], "Terminal's client");
    assert_eq!((&client["kind"], &client["works"]), (&json!({"is": "program"}), &json!("Notes")));
    assert_eq!(client["apps"][0]["name"], "Notes");
    let classes = client["apps"][0]["classes"].as_array().unwrap();
    let said: Vec<(&str, u64)> = classes
        .iter()
        .map(|one| (one["class"].as_str().unwrap(), one["count"].as_u64().unwrap()))
        .collect();
    assert_eq!(said, [("looks", 2), ("reads", 1), ("changes", 1), ("always-asked", 1)]);
    assert!(classes.iter().all(|one| one.get("loosened").is_none()));

    let call = world.app_gets(link).call;
    let end = End::Value { value: json!({"names": []}) };
    let message = Box::new(FromApp::Ended { call, end, touched: Vec::new() });
    world.hears(Heard::App { link, message });
    world.text(conn, id);
    let (_, clients) = world.sees(page).unwrap();
    assert_eq!((&clients[0]["today"], clients[0].get("works")), (&json!(1), None));
    let done = &clients[0]["done"][0];
    assert_eq!((&done["action"], &done["answer"]), (&json!("note.list"), &json!("not-asked")));
    assert_eq!(done["ran"], true);
    // All that it did is there too, and nothing that another did.
    let of = |world: &mut World, key: &Value| world.shown(&json!({"ask": "did", "client": key}));
    let did = of(&mut world, &clients[0]["key"]);
    assert_eq!(did.len(), 2, "{did:?}");
    assert_eq!((&did[0]["say"], &did[0]["title"]), (&json!("did"), &done["title"]));
    assert_eq!(of(&mut world, &json!("0f")), [json!({"say": "end"})]);
}

#[test]
fn a_page_that_is_open_is_told_no_more_than_once_a_second() {
    let mut world = World::new("page-pace");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let page = world.opens_page();
    world.sees(page).unwrap();
    world.passes(Duration::from_secs(2));
    world.shown(&json!({"ask": "act", "act": {"does": "ask-each"}}));
    world.passes(Duration::ZERO);
    assert!(!world.lines(page).is_empty(), "nothing was told for a second");
    world.hears(Heard::Written { conn: page });
    world.is_granted(conn, "mail");
    world.passes(Duration::ZERO);
    assert_eq!(world.lines(page), [] as [Value; 0]);
    assert!(world.broker.next_tick() <= world.now.tick + Duration::from_secs(1));
    // One that takes nothing is told nothing more, however much changes.
    world.passes(Duration::from_secs(1));
    assert!(!world.lines(page).is_empty());
    world.managed(&json!({"ask": "remove", "client": "Terminal's client"}));
    world.passes(Duration::from_secs(5));
    assert_eq!(world.lines(page), [] as [Value; 0]);
    world.hears(Heard::Written { conn: page });
    assert!(world.sees(page).unwrap().1.is_empty());
}

#[test]
fn nobody_but_settings_is_told_the_page_or_has_anything_done_by_it() {
    let mut world = World::new("page-who");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let client = world.page().1.remove(0);
    let acts = [
        loosen(&client),
        json!({"does": "ask-as-loosened", "press": 77}),
        json!({"does": "ask-each"}),
        json!({"does": "stop-all"}),
        json!({"does": "stop", "client": client["key"]}),
        json!({"does": "take-back", "client": client["key"]}),
    ];
    let asks = acts.map(|act| json!({"ask": "act", "act": act}));
    let reads = [json!({"ask": "page"}), json!({"ask": "did", "client": client["key"]})];
    for ask in asks.iter().chain(&reads) {
        let program = world.greets(agent(310), Greeting::Manage);
        world.says(program, ask);
        assert_eq!(world.lines(program)[0]["why"], actions::manage::TYPE_IT, "{ask}");
        let typed = world.managed(ask);
        assert!(typed[0]["why"].as_str().unwrap().contains("Settings asks this"), "{typed:?}");
        // Settings that a program of the person's started in its own place, as
        // a script does that drives it.
        let settings = process(210, "/system/commands/settings", SETTINGS);
        let script = process(310, "/home/a/script", OTHER);
        let driven = world.greets(actions(211, vec![settings, script]), Greeting::Manage);
        world.says(driven, ask);
        assert!(world.lines(driven)[0]["why"].is_string(), "{ask}");
    }
    assert!(world.take(|does| matches!(does, Does::DidPress { .. }).then_some(())).is_empty());
    assert_eq!(world.page().1, [client]);
}

#[test]
fn nothing_is_loosened_without_a_press_that_the_desktop_saw() {
    let mut world = World::new("page-press");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let link = world.runs_notes(conn);
    let client = world.page().1.remove(0);
    // It names what is not there, so no press is spent on it.
    let mut others = [loosen(&client), loosen(&client), loosen(&client), loosen(&client)];
    others[0]["client"] = "0f".into();
    others[1]["app"] = "org.example.mail".into();
    others[2]["class"] = "always-asked".into();
    others[3]["class"] = "looks".into();
    for other in others {
        let (asked, why) = world.presses(&other, true);
        assert!(!asked && why.is_some(), "{other}");
    }
    let (asked, why) = world.presses(&loosen(&client), false);
    assert!(asked && why.unwrap().contains("saw no press"));
    assert!(world.is_asked(link, conn, &pins()));

    assert_eq!(world.presses(&loosen(&client), true), (true, None));
    assert!(!world.is_asked(link, conn, &pins()));
    let loosened = class(&world.page().1[0], "changes")["loosened"].clone();
    assert_eq!(
        (&loosened["count"], &loosened["until"]),
        (&json!(1), &json!({"is": "client-ends"}))
    );
    // What it reads is asked about as before, and what destroys always is.
    let reads = json!({"name": "notes_note_text", "arguments": {"note": "7"}});
    assert!(world.is_asked(link, conn, &reads));
    let ask_again = json!({
        "does": "ask-again", "client": client["key"], "app": "org.example.notes",
        "class": "changes",
    });
    assert_eq!(world.presses(&ask_again, true), (false, None), "less takes no press");
    assert!(world.is_asked(link, conn, &pins()));
}

#[test]
fn a_client_that_lost_the_app_while_the_desktop_was_asked_gets_nothing() {
    let mut world = World::new("page-late");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let client = world.page().1.remove(0);
    let settings = world.settings();
    world.says(settings, &json!({"ask": "act", "act": loosen(&client)}));
    let asked = world.take(|does| match does {
        Does::DidPress { serial, .. } => Some(*serial),
        _ => None,
    });
    world.managed(&json!({"ask": "remove", "client": "Terminal's client", "app": "Notes"}));
    world.hears(Heard::DidPress { serial: asked[0], did: true });
    assert!(world.lines(settings)[0]["why"].is_string());
    // Nor does a second word about the same press do anything.
    world.hears(Heard::DidPress { serial: asked[0], did: true });
    assert!(world.page().1[0]["apps"].as_array().unwrap().is_empty());
}

#[test]
fn every_change_is_asked_about_while_the_person_says_so_also_a_loosened_one() {
    let mut world = World::new("page-each");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    let link = world.runs_notes(conn);
    let client = world.page().1.remove(0);
    world.presses(&loosen(&client), true);
    assert!(!world.is_asked(link, conn, &pins()));
    assert_eq!(world.presses(&json!({"does": "ask-each"}), true), (false, None));
    assert_eq!(world.page().0["asks_each"], true);
    // Its card offers no way around that.
    world.calls(link, conn, &pins());
    let (card, asks) = world.card();
    let consent::Asks::Change(change) = asks else { panic!("{asks:?}") };
    assert!(!change.relaxes, "{change:?}");
    world.hears(Heard::Answered { card, answer: Answer::Relaxed, choice: 0 });
    world.take(|does| matches!(does, Does::Tell { .. }).then_some(()));
    assert!(world.is_asked(link, conn, &pins()));
    // It outlasts the service, and only a press ends it.
    let off = json!({"does": "ask-as-loosened", "press": 77});
    let (asked, why) = world.presses(&off, false);
    assert!(asked && why.is_some());
    let folder = std::mem::replace(&mut world.folder, Scratch::new("page-each-other"));
    let mut later = World::on(folder);
    later.is_told_of(vec![notes(), mail()]);
    assert_eq!(later.page().0["asks_each"], true);
    assert_eq!(world.presses(&off, true), (true, None));
    assert_eq!(world.page().0["asks_each"], false);
    assert!(!world.is_asked(link, conn, &pins()), "what was loosened holds again");
}

#[test]
fn stop_ends_what_one_client_does_and_what_was_loosened_for_it_alone() {
    let mut world = World::new("page-stop");
    let [one, other] = [310, 320].map(|process| {
        let conn = world.client(agent(process));
        world.is_granted(conn, "notes");
        // Only so many clients ask for the first time in an hour.
        world.passes(Duration::from_hours(1));
        conn
    });
    let clients = world.page().1;
    let names: Vec<&str> = clients.iter().map(|client| client["name"].as_str().unwrap()).collect();
    assert!(names[0] != names[1], "two of one name are told apart: {names:?}");
    for client in &clients {
        assert_eq!(world.presses(&loosen(client), true), (true, None));
    }
    let id = world.requests(one, "tools/call", &lists_notes());
    let link = world.app_runs(&notes(), Vec::new());
    let call = world.app_gets(link).call;
    let works = |client: &&Value| client.get("works").is_some();
    let its = world.page().1.iter().find(works).unwrap()["key"].clone();
    assert_eq!(world.presses(&json!({"does": "stop", "client": its}), true), (false, None));
    assert!(!world.text(one, id).is_empty());
    assert!(world.does.contains(&Does::Tell { link, message: ToApp::Cancel { call } }));
    assert!(world.is_asked(link, one, &pins()));
    assert!(!world.is_asked(link, other, &pins()), "the other goes on");
    // It has its apps still, until they are taken back.
    let of = |world: &mut World| {
        let clients = world.page().1;
        clients.into_iter().find(|client| client["key"] == its).map(|client| client["apps"].clone())
    };
    assert_eq!(of(&mut world).unwrap().as_array().unwrap().len(), 1);
    let app = json!({"does": "take-back", "client": its, "app": "org.example.notes"});
    assert_eq!(world.presses(&app, true), (false, None));
    assert_eq!(of(&mut world).unwrap(), json!([]));
    assert!(world.presses(&app, true).1.is_some(), "it is gone already");
    assert_eq!(world.presses(&json!({"does": "take-back", "client": its}), true), (false, None));
    assert_eq!(of(&mut world), None);
    let log = world.managed(&json!({"ask": "log"}));
    let said = |words: &str| log.iter().any(|line| line["result"].to_string().contains(words));
    assert!(said("does not ask for what it changes in org.example.notes"), "{log:?}");
    assert!(said("all it may do without asking"), "{log:?}");
}

#[test]
fn stop_all_is_the_stop_of_the_desktop() {
    let mut world = World::new("page-stop-all");
    let conn = world.client(agent(310));
    world.is_granted(conn, "notes");
    world.does.clear();
    assert_eq!(world.presses(&json!({"does": "stop-all"}), true), (false, None));
    // The window server hears of it, and shows what it shows after a Stop.
    let told = world.take(|does| match does {
        Does::Stopped { stopped, .. } => Some(*stopped),
        _ => None,
    });
    assert_eq!(told, [true]);
    assert_eq!(world.page().0["stopped"], true);
    let on = world.shown(&json!({"ask": "stop", "on": false}));
    assert_eq!(on[0]["why"], actions::manage::TYPE_IT, "going on is the desktop's to ask");
}
