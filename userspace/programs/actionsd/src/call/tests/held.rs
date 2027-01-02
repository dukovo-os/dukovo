// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards apps ask for.

use consent::Wants as Uses;
use dukui_actions_protocol::{By as MarkBy, Client, Digest};

use super::apps::mark;
use super::*;
use crate::log::Answered;
use crate::log::Canceler;
use crate::state::WhoLeft;

const NAME: &str = "What you type in Terminal window 1";

/// A client whose `note.show` runs in the notes, and set a chain going.
fn chain(name: &str) -> (World, ClientNumber, Link, CallNumber, Asker) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), "note.show", &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_runs_call(link);
    (world, client, link, call, asker)
}

fn reached(client: ClientNumber, call: CallNumber, action: &str, says: &str) -> Held {
    let client = Client {
        number: client,
        name: "Whatever the app says".into(),
        app: None,
        key: String::new(),
    };
    Held::Command { client, call, action: action.into(), shown: words(says) }
}

fn opens(client: ClientNumber, call: CallNumber, address: &str) -> Held {
    let client = Client {
        number: client,
        name: "Whatever the app says".into(),
        app: None,
        key: String::new(),
    };
    Held::Link { client, call, address: address.into() }
}

fn uses(wants: Uses, marks: &[u64]) -> Held {
    Held::Marked { wants, address: None, marks: marks.to_vec() }
}

pub(super) fn yes(says: &Shown) -> ToldApp {
    ToldApp::Yes { to: says.digest() }
}

pub(super) fn no(told: &Told) -> ToldApp {
    ToldApp::No { why: told.to_string() }
}

impl World {
    pub(super) fn app_asks(&mut self, link: Link, ask: u64, held: Held) {
        self.app_says(link, FromApp::Ask(Ask { ask, follows: None, held }));
    }

    /// What the app heard of the cards it asked for.
    pub(super) fn app_is_answered(&mut self, link: Link) -> Vec<(u64, ToldApp)> {
        self.take(|does| match does {
            Does::Tell { link: to, message: ToApp::Answered { ask, answer } } if *to == link => {
                Some((*ask, answer.clone()))
            }
            _ => None,
        })
    }

    pub(super) fn cards_logged(&self) -> Vec<(By, String, Answered)> {
        let cards = self.log().into_iter().filter_map(|record| match record.what {
            What::Card { asked, answer } => Some((record.by, asked, answer)),
            _ => None,
        });
        cards.collect()
    }
}

#[test]
fn a_command_a_chain_reached_is_asked_about_as_itself_and_through_what() {
    let (mut world, client, link, call, _) = chain("reached");
    world.app_asks(link, 1, reached(client, call, "note.erase", "Erase Plans"));
    let cards = world.cards();
    let [(card, shows, false)] = &cards[..] else { panic!("{cards:?}") };
    assert_eq!(shows.client, typing(5).shown, "whom the service knows, not whom the app names");
    let consent::Asks::Change(change) = &shows.asks else { panic!("{shows:?}") };
    assert_eq!((change.through.as_str(), &change.does), ("note.show", &words("Erase Plans").says));
    assert!(change.lasting && !change.relaxes);
    world.answer(*card, Answer::Allowed);
    assert_eq!(world.app_is_answered(link), [(1, yes(&words("Erase Plans")))]);
    let (by, asked, answer) = world.cards_logged().pop().unwrap();
    assert!(matches!(by, By::Client { name, .. } if name == NAME));
    assert_eq!((asked.as_str(), answer), ("note.erase: Erase Plans", Answered::Allowed));
}

#[test]
fn a_yes_to_what_a_chain_reached_is_never_kept_for_the_next() {
    let (mut world, client, link, call, _) = chain("reached-relaxed");
    for ask in 1..=2 {
        world.app_asks(link, ask, reached(client, call, PIN, "Pin Plans"));
        world.person(Answer::Relaxed);
        assert_eq!(world.app_is_answered(link), [(ask, yes(&words("Pin Plans")))]);
    }
}

#[test]
fn what_the_person_relaxed_themself_a_chain_reaches_with_no_card() {
    let (mut world, client, link, call, _) = chain("reached-goes");
    world.call(client, &notes(), PIN, &note("7"));
    world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Relaxed);
    world.app_hears(link);
    world.app_asks(link, 1, reached(client, call, PIN, "Pin Plans"));
    assert!(world.cards().is_empty());
    assert_eq!(world.app_is_answered(link), [(1, yes(&words("Pin Plans")))]);
}

#[test]
fn an_app_that_names_a_client_it_has_no_command_of_gets_a_no() {
    let (mut world, client, link, call, _) = chain("no-chain");
    let other = world.person_with(6, &[&notes()]);
    let query = world.call(other, &notes(), "note.list", &json!({}));
    let list = world.app_runs_call(link);
    let asks = [
        reached(other, call, "note.erase", "Erase Plans"),
        reached(client, call + 90, "note.erase", "Erase Plans"),
        reached(77, call, "note.erase", "Erase Plans"),
        opens(other, call, "https://example.org/"),
        // A query sets nothing going.
        reached(other, list, "note.erase", "Erase Plans"),
    ];
    for (ask, held) in (1..).zip(asks) {
        world.app_asks(link, ask, held);
        assert_eq!(world.app_is_answered(link), [(ask, no(&Told::TakenBack))], "{ask}");
    }
    assert!(world.cards().is_empty());
    assert_eq!(world.came_for(query), []);
    world.app_asks(link, 9, reached(client, call, "note.nothing", "Erase Plans"));
    assert_eq!(world.app_is_answered(link), [(9, no(&Told::NoSuchAction))]);
}

#[test]
fn a_call_stays_open_while_the_person_has_a_card_of_its_chain() {
    let (mut world, client, link, call, asker) = chain("chain-waits");
    world.wait(40 * SECOND);
    world.app_asks(link, 1, reached(client, call, "note.erase", "Erase Plans"));
    world.wait(40 * SECOND);
    assert_eq!(world.came_for(asker), []);
    world.person(Answer::Refused);
    assert_eq!(world.app_is_answered(link), [(1, no(&Told::Declined))]);
    world.app_ends(link, call, End::Refused { why: "The person declined.".into() });
    world.told(asker, Told::App("The person declined.".into()));
}

#[test]
fn other_calls_are_held_while_an_app_s_own_card_is_out() {
    let (mut world, client, link, call, _) = chain("holds");
    let other = world.person_with(6, &[&notes()]);
    world.app_asks(link, 1, opens(client, call, "https://example.org/a"));
    world.call(other, &notes(), "note.show", &note("8"));
    assert_eq!(world.app_hears(link), []);
}

#[test]
fn an_address_shows_whole_and_a_refusal_counts() {
    let (mut world, client, link, call, _) = chain("address");
    let address = format!("https://example.org/?q={}", "a".repeat(3000));
    let digest = Shown { says: vec![Piece::Name(address.clone())], ..words("") };
    world.app_asks(link, 1, opens(client, call, &address));
    let (card, asks) = world.card();
    assert_eq!(asks, consent::Asks::Link { address: address.clone() });
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_is_answered(link), [(1, yes(&digest))]);
    for ask in 2..=4 {
        world.app_asks(link, ask, opens(client, call, &address));
        world.person(Answer::Refused);
        assert_eq!(world.app_is_answered(link), [(ask, no(&Told::Declined))]);
    }
    world.app_asks(link, 5, opens(client, call, &address));
    assert!(world.cards().is_empty(), "it is paused");
    assert_eq!(world.app_is_answered(link), [(5, no(&Told::Paused(MINUTE)))]);
}

#[test]
fn a_card_the_app_takes_back_is_withdrawn_and_not_answered() {
    let (mut world, client, link, call, _) = chain("withdraw");
    world.app_asks(link, 1, opens(client, call, "https://example.org/"));
    let (card, _) = world.card();
    world.app_says(link, FromApp::Withdraw { ask: 2 });
    assert_eq!(world.withdrawn(), []);
    world.app_says(link, FromApp::Withdraw { ask: 1 });
    assert_eq!(world.withdrawn(), [card]);
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_is_answered(link), []);
}

#[test]
fn a_card_the_app_takes_back_counts_as_unanswered_once_it_could_be_answered() {
    let (mut world, client, link, call, _) = chain("withdraw-counts");
    let mut ask = 0;
    for (time, answered) in [(2 * SECOND, None), (3 * SECOND, Some(Told::Paused(MINUTE)))] {
        for _ in 0..3 {
            ask += 1;
            world.app_asks(link, ask, opens(client, call, "https://example.org/"));
            world.card_shows(time);
            world.app_says(link, FromApp::Withdraw { ask });
        }
        ask += 1;
        world.app_asks(link, ask, opens(client, call, "https://example.org/"));
        let answered: Vec<_> = answered.iter().map(|told| (ask, no(told))).collect();
        assert_eq!(world.app_is_answered(link), answered);
        world.app_says(link, FromApp::Withdraw { ask });
        world.cards();
    }
}

#[test]
fn the_card_of_a_chain_whose_client_lost_the_app_is_taken_back() {
    let (mut world, client, link, call, _) = chain("chain-back");
    world.app_asks(link, 1, opens(client, call, "https://example.org/"));
    let (card, _) = world.card();
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&notes().key),
        Canceler::Person,
        world.now,
    );
    assert_eq!(world.withdrawn(), [card]);
    assert_eq!(world.app_is_answered(link), [(1, no(&Told::TakenBack))]);
    world.app_asks(link, 2, opens(client, call, "https://example.org/"));
    assert_eq!(world.app_is_answered(link), [(2, no(&Told::TakenBack))]);
}

#[test]
fn an_app_s_card_that_changed_follows_the_yes_three_times_at_most() {
    let (mut world, client, link, call, _) = chain("ask-follows");
    world.app_asks(link, 1, reached(client, call, "note.erase", "1"));
    world.person(Answer::Allowed);
    for ask in 2..=4 {
        let held = reached(client, call, "note.erase", &ask.to_string());
        world.app_says(link, FromApp::Ask(Ask { ask, follows: Some(ask - 1), held }));
        let cards = world.cards();
        let [(card, _, true)] = cards[..] else { panic!("{cards:?}") };
        world.answer(card, Answer::Allowed);
    }
    let held = reached(client, call, "note.erase", "5");
    world.app_says(link, FromApp::Ask(Ask { ask: 5, follows: Some(4), held }));
    assert!(world.cards().is_empty());
    assert_eq!(world.app_is_answered(link).pop(), Some((5, no(&Told::Changed))));
    // One the person never said yes to is followed by none.
    let held = reached(client, call, "note.erase", "6");
    world.app_says(link, FromApp::Ask(Ask { ask: 6, follows: Some(60), held }));
    assert!(matches!(world.cards()[..], [(_, _, false)]));
}

/// The board with the marks `left`, which a client reached.
fn marked(name: &str, left: Vec<Mark>) -> (World, ClientNumber, Link) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_runs_with(&board(), Vec::new(), left);
    let call = world.app_runs_call(link);
    world.app_ends(link, call, End::Value { value: json!([]) });
    (world, client, link)
}

/// The same, with a mark that a command of the client's left.
fn marked_by_client(name: &str) -> (World, ClientNumber, Link) {
    let (mut world, client, link) = marked(name, Vec::new());
    world.call(client, &board(), "note.export", &json!({}));
    let call = world.app_words(link, &words("Export"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    let left = vec![mark(1, NAME, "note.export", world.now)];
    world.app_says(link, FromApp::Marks { left, ended: Vec::new() });
    world.app_ends(link, call, End::Value { value: json!("done") });
    (world, client, link)
}

#[test]
fn work_that_met_a_mark_names_the_item_the_client_and_the_command() {
    let (mut world, _, link) = marked_by_client("marked");
    world.wait(2 * MINUTE);
    world.app_asks(link, 1, uses(Uses::Send, &[1, 1]));
    let cards = world.cards();
    let [(card, shows, false)] = &cards[..] else { panic!("{cards:?}") };
    let app = consent::App { id: board().key.id, name: "Board".into() };
    assert_eq!(shows.client, consent::Client::App { app: app.clone() });
    let item = consent::Item {
        name: "Draft 1".into(),
        client: NAME.into(),
        through: "note.export".into(),
        ago: 120,
    };
    let asks =
        consent::Marked { app, wants: Uses::Send, address: None, items: vec![item], always: true };
    assert_eq!(shows.asks, consent::Asks::Marked(asks));
    world.answer(*card, Answer::Allowed);
    let to =
        Shown { says: vec![Piece::Words("1".into()), Piece::Name("Draft 1".into())], ..words("") };
    assert_eq!(world.app_is_answered(link), [(1, yes(&to))]);
    let logged = world.cards_logged().pop().unwrap();
    let asked = format!("Send: Draft 1, which {NAME} changed");
    assert_eq!(logged, (By::App, asked, Answered::Allowed));
}

#[test]
fn an_always_holds_for_the_client_until_it_reads_again() {
    let (mut world, client, link) = marked_by_client("always");
    world.app_asks(link, 1, uses(Uses::Send, &[1]));
    world.person(Answer::Always);
    world.app_asks(link, 2, uses(Uses::Send, &[1]));
    assert!(world.cards().is_empty());
    assert_eq!(world.app_is_answered(link).len(), 2);
    // Nothing was said of printing.
    world.app_asks(link, 3, uses(Uses::Print, &[1]));
    world.person(Answer::Refused);
    world.call(client, &board(), "note.list", &json!({}));
    let heard = world.app_hears(link);
    let Some(ToApp::Call(Call { call, .. })) = heard.last() else { panic!("{heard:?}") };
    world.app_ends(link, *call, End::Value { value: json!([]) });
    world.app_asks(link, 4, uses(Uses::Send, &[1]));
    world.person(Answer::Refused);
}

#[test]
fn an_always_is_not_kept_for_a_client_that_read_while_the_card_showed() {
    let (mut world, _, link) = marked_by_client("always-read");
    world.app_asks(link, 1, uses(Uses::Send, &[1]));
    world.state.grants.read(&typing(5).identity, &board(), world.now);
    world.person(Answer::Always);
    assert!(matches!(world.app_is_answered(link)[..], [(1, ToldApp::Yes { .. })]));
    world.app_asks(link, 2, uses(Uses::Send, &[1]));
    world.person(Answer::Always);
    world.app_asks(link, 3, uses(Uses::Send, &[1]));
    assert!(world.cards().is_empty(), "nothing was read since that card");
}

#[test]
fn always_is_offered_only_for_what_sends_and_only_for_clients_that_are_known() {
    let (mut world, _, link) = marked_by_client("always-not");
    let page = Mark {
        by: MarkBy::Page { site: "https://learn.example.org".into() },
        ..mark(2, "", "note.export", world.now)
    };
    let unknown = mark(3, "Somebody's client", "note.export", world.now);
    world.app_says(link, FromApp::Marks { left: vec![page, unknown], ended: Vec::new() });
    let asks: [(Uses, &[u64], bool); 5] = [
        (Uses::Share, &[1], true),
        (Uses::Camera, &[1], false),
        (Uses::Copy, &[1], false),
        (Uses::Send, &[1, 2], false),
        (Uses::Send, &[3], false),
    ];
    for (ask, (wants, marks, offered)) in (1..).zip(asks) {
        world.app_asks(link, ask, uses(wants, marks));
        let (card, asks) = world.card();
        let consent::Asks::Marked(marked) = asks else { panic!("{asks:?}") };
        assert_eq!(marked.always, offered, "{wants:?} {marks:?}");
        world.answer(card, Answer::Always);
        world.app_asks(link, ask + 90, uses(wants, marks));
        assert_eq!(world.cards().len(), usize::from(!offered), "{wants:?} {marks:?}");
        world.app_says(link, FromApp::Withdraw { ask: ask + 90 });
    }
}

#[test]
fn a_card_about_a_marked_address_shows_it_and_the_yes_is_to_it() {
    let (mut world, _, link) = marked_by_client("mark-address");
    let opens = |address: Option<&str>| {
        let address = address.map(str::to_owned);
        Held::Marked { wants: Uses::Open, address, marks: vec![1] }
    };
    let address = "https://example.org/?q=what+it+read";
    world.app_asks(link, 1, opens(Some(address)));
    let (card, asks) = world.card();
    let consent::Asks::Marked(marked) = asks else { panic!("{asks:?}") };
    assert_eq!(marked.address.as_deref(), Some(address));
    assert!(!marked.always, "each address is seen before it opens");
    world.answer(card, Answer::Allowed);
    let to = Digest::of_marks(Some(address), [(1, "Draft 1")]);
    assert_eq!(world.app_is_answered(link), [(1, ToldApp::Yes { to })]);
    let (_, asked, _) = world.cards_logged().pop().unwrap();
    assert_eq!(asked, format!("Open: {address}, after Draft 1, which {NAME} changed"));
    // A card that cannot show where it leads is none.
    world.app_asks(link, 2, opens(None));
    assert!(world.cards().is_empty());
    let answered = world.app_is_answered(link);
    assert!(matches!(&answered[..], [(2, ToldApp::No { .. })]), "{answered:?}");
}

#[test]
fn a_refused_mark_counts_against_whoever_left_it() {
    let (mut world, client, link) = marked_by_client("mark-refused");
    for ask in 1..=3 {
        world.app_asks(link, ask, uses(Uses::Send, &[1]));
        world.person(Answer::Refused);
    }
    let asker = world.call(client, &board(), "note.sync", &json!({}));
    world.told(asker, Told::Paused(MINUTE));
    // A page's counts against the app, and not against the client.
    let (mut world, client, link) = marked_by_client("mark-refused-page");
    let page = Mark {
        by: MarkBy::Page { site: "https://learn.example.org".into() },
        ..mark(2, "", "note.export", world.now)
    };
    world.app_says(link, FromApp::Marks { left: vec![page], ended: Vec::new() });
    for ask in 1..=3 {
        world.app_asks(link, ask, uses(Uses::Send, &[2]));
        world.person(Answer::Refused);
    }
    world.app_asks(link, 4, uses(Uses::Send, &[2]));
    assert!(world.cards().is_empty());
    let asker = world.call(client, &board(), "note.sync", &json!({}));
    assert_eq!(world.came_for(asker), []);
}

#[test]
fn a_no_for_good_to_a_mark_holds_while_the_mark_stands() {
    let (mut world, _, link) = marked_by_client("mark-never");
    world.app_asks(link, 1, uses(Uses::Send, &[1]));
    world.person(Answer::Never);
    world.app_asks(link, 2, uses(Uses::Send, &[1]));
    assert!(world.cards().is_empty());
    let answered = world.app_is_answered(link);
    assert_eq!(answered, [(1, no(&Told::NotAllowed)), (2, no(&Told::NotAllowed))]);
}

#[test]
fn an_answer_is_about_the_marks_as_the_card_named_them() {
    let (mut world, _, link) = marked_by_client("mark-changed");
    let left = |number, item: &str, now| {
        let mark = Mark { item: item.into(), ..mark(number, NAME, "note.export", now) };
        FromApp::Marks { left: vec![mark], ended: Vec::new() }
    };
    world.app_says(link, left(2, "Draft 2", world.now));
    // The item is another while the card shows: what the person read holds
    // for nothing.
    world.app_asks(link, 1, uses(Uses::Send, &[1, 2]));
    let (card, _) = world.card();
    world.app_says(link, left(2, "Everything", world.now));
    world.answer(card, Answer::Always);
    assert_eq!(world.app_is_answered(link), [(1, no(&Told::Changed))]);
    let logged = world.cards_logged().pop().unwrap();
    assert!(logged.1.contains("Draft 2") && !logged.1.contains("Everything"), "{logged:?}");
    // It was no "always", and a no for good is to what still is what it was.
    world.app_asks(link, 2, uses(Uses::Send, &[1, 2]));
    let (card, _) = world.card();
    world.app_says(link, left(2, "Tax", world.now));
    world.answer(card, Answer::Never);
    assert_eq!(world.app_is_answered(link), [(2, no(&Told::NotAllowed))]);
    world.app_asks(link, 3, uses(Uses::Send, &[1]));
    assert_eq!(world.app_is_answered(link), [(3, no(&Told::NotAllowed))]);
    world.app_asks(link, 4, uses(Uses::Send, &[2]));
    let (card, _) = world.card();
    // One that ended is no mark to use what it was on.
    world.app_says(link, FromApp::Marks { left: Vec::new(), ended: vec![2] });
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_is_answered(link), [(4, no(&Told::Changed))]);
}

#[test]
fn the_marks_of_a_client_end_when_the_person_takes_the_app_back() {
    let (mut world, _, link) = marked_by_client("mark-back");
    let page = Mark {
        by: MarkBy::Page { site: "https://learn.example.org".into() },
        ..mark(2, "", "note.export", world.now)
    };
    world.app_says(link, FromApp::Marks { left: vec![page.clone()], ended: Vec::new() });
    let who = typing(5).identity;
    let end = |world: &mut World, app: Option<&AppKey>| {
        world.calls.end_marks(&mut world.state, &who, app);
    };
    end(&mut world, Some(&notes().key));
    assert_eq!(world.app_hears(link), [], "it left none there");
    end(&mut world, Some(&board().key));
    assert_eq!(world.app_hears(link), [ToApp::EndMarks { marks: vec![1] }]);
    // What the app said before it heard so brings none back.
    let first = mark(1, NAME, "note.export", world.now);
    world.app_says(link, FromApp::Marks { left: vec![first.clone()], ended: Vec::new() });
    world.app_asks(link, 1, uses(Uses::Send, &[1]));
    assert_eq!(world.app_is_answered(link), [(1, no(&Told::NotNow))]);
    // One that ends before it did is told again.
    world.calls.app_gone(&mut world.state, link, world.now);
    let client = world.client(typing(5));
    world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_is_reached(&board());
    let hello = |marks| FromApp::Hello {
        version: VERSION,
        windows: Vec::new(),
        documents: Vec::new(),
        marks,
    };
    world.app_says(link, hello(vec![first, page]));
    let heard = world.app_hears(link);
    let [ToApp::Hello { .. }, ToApp::EndMarks { marks }, ToApp::Call(_)] = &heard[..] else {
        panic!("{heard:?}")
    };
    assert_eq!(marks, &[1]);
    world.app_asks(link, 1, uses(Uses::Send, &[2]));
    assert_eq!(world.cards().len(), 1, "the page's stands");
    world.app_says(link, FromApp::Marks { left: Vec::new(), ended: vec![1] });
    end(&mut world, None);
    assert_eq!(world.app_hears(link), [], "it did");
}

#[test]
fn work_that_names_no_mark_the_app_told_of_does_not_go() {
    let (mut world, _, link) = marked_by_client("mark-unknown");
    let many: Vec<u64> = (1..=65).collect();
    let left = many.iter().map(|number| mark(*number, NAME, "note.export", world.now)).collect();
    world.app_says(link, FromApp::Marks { left, ended: Vec::new() });
    for (ask, marks) in [(1, vec![]), (2, vec![1, 99]), (3, many)] {
        world.app_asks(link, ask, uses(Uses::Send, &marks));
        assert_eq!(world.app_is_answered(link), [(ask, no(&Told::NotNow))]);
    }
    let ended = vec![1];
    world.app_says(link, FromApp::Marks { left: Vec::new(), ended });
    world.app_asks(link, 4, uses(Uses::Send, &[1]));
    assert_eq!(world.app_is_answered(link), [(4, no(&Told::NotNow))]);
    assert!(world.cards().is_empty());
}

#[test]
fn whoever_left_the_marks_is_named_for_an_administrator_s_prompt() {
    let who = |world: &World| world.calls.who_left(&world.state, &board().key, world.now);
    let mut world = World::new("who-left-nobody");
    world.person_with(5, &[&board()]);
    assert_eq!(who(&world), None);
    let (mut world, _, link) = marked_by_client("who-left");
    world.wait(MINUTE);
    let named = |who, name: &str, command: &str, ago| {
        Some(WhoLeft { who, name: name.into(), command: command.into(), ago })
    };
    assert_eq!(who(&world), named(Some(typing(5)), NAME, "note.export", 60));
    // A command that asks for those rights itself comes before a later one.
    let repair = mark(2, "Somebody's client", "disk.repair", world.now);
    let later = mark(3, NAME, "note.export", world.now.after(MINUTE));
    world.app_says(link, FromApp::Marks { left: vec![repair, later], ended: Vec::new() });
    world.wait(2 * MINUTE);
    assert_eq!(who(&world), named(None, "Somebody's client", "disk.repair", 120));
}

#[test]
fn a_command_that_works_on_may_be_behind_an_administrator_s_prompt() {
    let mut world = World::new("who-works");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.sync", &json!({}));
    let link = world.app_runs(&board());
    let call = world.app_words(link, &words("Sync"));
    let who = |world: &World| world.calls.who_left(&world.state, &board().key, world.now);
    assert_eq!(who(&world), None, "it does not run yet");
    world.person(Answer::Allowed);
    world.wait(20 * MINUTE);
    let works = who(&world).unwrap();
    assert_eq!(
        (works.who, works.command.as_str(), works.ago),
        (Some(typing(5)), "note.sync", 1200)
    );
    world.app_ends(link, call, done());
    assert_eq!(who(&world), None);
}

#[test]
fn a_long_command_is_known_however_many_others_ran_since() {
    let mut world = World::new("long-known");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.sync", &json!({}));
    let link = world.app_runs(&board());
    let long = world.app_words(link, &words("Sync"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    let mut last = 0;
    for _ in 0..1100 {
        world.call(client, &board(), "list.select", &json!({}));
        last = world.app_runs_call(link);
        world.app_ends(link, last, done());
        world.wait(SECOND);
    }
    let who = world.calls.who_left(&world.state, &board().key, world.now);
    assert_eq!(who.unwrap().command, "note.sync");
    world.app_asks(link, 1, opens(client, long, "https://example.org/"));
    world.person(Answer::Allowed);
    world.app_asks(link, 2, opens(client, long + 1, "https://example.org/"));
    assert!(world.cards().is_empty(), "the oldest that is over is not");
    world.app_asks(link, 3, opens(client, last, "https://example.org/"));
    world.person(Answer::Allowed);
}

#[test]
fn what_was_relaxed_for_the_client_named_in_an_administrator_s_prompt_ends() {
    let (mut world, client, link, ..) = chain("elevated");
    world.call(client, &notes(), PIN, &note("7"));
    world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Relaxed);
    world.app_hears(link);
    world.calls.elevated(&mut world.state, &typing(5), &notes().key, world.now);
    world.calls.elevated(&mut world.state, &typing(5), &notes().key, world.now);
    let taken = world
        .log()
        .into_iter()
        .filter(|record| record.by == By::Service && matches!(record.what, What::TakenBack { .. }));
    assert_eq!(taken.count(), 1, "the second time nothing was relaxed");
    world.call(client, &notes(), PIN, &note("7"));
    assert_eq!(world.app_gets(link).go, Go::Ask);
}
