// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often a person is asked for the first things that people ask a client
//! for. Protection that asks at every step is switched off by its owner, so a
//! card more in one of these conversations is a decision and no side effect.

use std::collections::BTreeMap;

use dukui_actions_protocol::Stricter;
use manifest::bundle::actions::ActionKind;

use super::*;

/// The desktop, Settings, System monitor and the Store as one app: which of
/// them has an action changes no count.
fn system() -> App {
    let mut install = action("app.install", "command", "change", &json!({}));
    install["always_ask"] = true.into();
    let list = [
        action("settings.set", "command", "change", &json!({})),
        action("window.list", "query", "sensitive", &json!({})),
        action("window.arrange", "command", "change", &json!({})),
        action("computer.cause", "query", "read", &json!({})),
        action("computer.programs", "query", "sensitive", &json!({})),
        action("notification.list", "query", "sensitive", &json!({})),
        install,
    ];
    app("system", "The system", false, &list)
}

/// The client's conversation, with the connection of each app.
struct Talk {
    world: World,
    client: ClientNumber,
    conn: u64,
    links: BTreeMap<AppKey, Link>,
}

impl Talk {
    /// Calls `id` in `of`, whose values make it as strict as `stricter`. The
    /// person says yes to each card, and not to ask again where it offers
    /// that. Returns how many cards there were.
    fn cards(&mut self, of: &App, id: &str, stricter: Option<Stricter>) -> usize {
        self.cards_with(order(of, id, &json!({})), of, stricter)
    }

    /// Writes a draft in `mail`, with words of the client's own.
    fn sends(&mut self, mail: &App) -> usize {
        let args = json!({"to": "What you missed"});
        self.cards_with(order(mail, "draft.set-subject", &args), mail, None)
    }

    fn cards_with(&mut self, order: Order, of: &App, stricter: Option<Stricter>) -> usize {
        let id = order.action.0.clone();
        let world = &mut self.world;
        let asker = world.wants_on(self.conn, self.client, Wants::Call(order));
        let link = *self.links.entry(of.key.clone()).or_insert_with(|| world.app_runs(of));
        let shown = Shown { stricter, ..words(&id) };
        let (mut cards, mut call) = (0, None);
        for _ in 0..4 {
            for heard in world.app_hears(link) {
                match heard {
                    ToApp::Call(heard) if heard.go == Go::Ask || stricter.is_some() => {
                        let shown = shown.clone();
                        world.app_says(link, FromApp::Ready { call: heard.call, shown });
                    }
                    ToApp::Call(Call { call: runs, .. }) | ToApp::Run { call: runs, .. } => {
                        call = Some(runs);
                    }
                    _ => {}
                }
            }
            for (card, shows, _) in world.cards() {
                cards += 1;
                let relaxes = match shows.asks {
                    consent::Asks::Change(change) => change.relaxes,
                    consent::Asks::Read(read) => {
                        assert_eq!(read.briefly, id == "notification.list");
                        read.relaxes
                    }
                    other => panic!("{other:?}"),
                };
                world.answer(card, if relaxes { Answer::Relaxed } else { Answer::Allowed });
            }
        }
        let is_query = of.action(&id).unwrap().kind == ActionKind::Query;
        let end = if is_query { End::Value { value: json!([]) } } else { done() };
        world.app_ends(link, call.expect("it runs"), end);
        let came = world.came_for(asker);
        assert!(!matches!(came.last(), None | Some(Came::Told(_))), "{came:?}");
        cards
    }
}

#[test]
fn the_first_things_people_ask_for_take_these_many_cards() {
    let (system, mail) = (system(), mail());
    let strict = Some(Stricter::AlwaysAsked);
    type Calls<'a> = Vec<(&'a App, &'static str, Option<Stricter>)>;
    // What is asked for, its calls, and the cards of the first time, of a
    // later time in the same conversation, and in another one.
    let conversations: [(&str, Calls, [usize; 3]); 6] = [
        ("Make the text bigger", vec![(&system, "settings.set", None)], [1, 0, 0]),
        (
            "Put the browser at the left and my notes at the right",
            vec![(&system, "window.list", None), (&system, "window.arrange", None)],
            [2, 0, 0],
        ),
        (
            "Why is my computer slow?",
            vec![(&system, "computer.cause", None), (&system, "computer.programs", None)],
            [1, 0, 0],
        ),
        // Do not disturb is one of the six settings.
        ("Set this computer up for a talk", vec![(&system, "settings.set", strict)], [1, 1, 1]),
        ("What did I miss?", vec![(&system, "notification.list", None)], [1, 0, 1]),
        ("Install a PDF editor", vec![(&system, "app.install", None)], [1, 1, 1]),
    ];
    for (at, (asked, calls, expected)) in conversations.into_iter().enumerate() {
        let mut world = World::new(&format!("presses-{at}"));
        world.state.catalog = catalog(vec![system.clone(), mail.clone()]);
        let brief = (system.key.id.clone(), "notification.list".to_owned());
        world.state.in_conversation.insert(brief);
        let client = world.person_with(5, &[&system, &mail]);
        let mut talk = Talk { world, client, conn: 1, links: BTreeMap::new() };
        let mut counts = [0; 3];
        for (time, count) in counts.iter_mut().enumerate() {
            // The third time is on another connection.
            talk.conn = 1 + time as u64 / 2;
            for (of, id, stricter) in &calls {
                *count += talk.cards(of, id, *stricter);
            }
        }
        assert_eq!(counts, expected, "{asked}");
        // What it read is asked about before it goes anywhere, each time.
        if asked == "What did I miss?" {
            assert_eq!(talk.sends(&mail), 1);
            assert_eq!(talk.cards(&system, "notification.list", None), 0);
            assert_eq!(talk.sends(&mail), 1);
        }
    }
}
