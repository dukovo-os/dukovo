// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What actionsd has windowd do (`dukovo_consent_v1`, ADR 1048): who is
//! offered it, what it hears, and how the person answers its cards with
//! the pointer.

use std::os::unix::net::UnixStream;

use ::consent::{App, Asks, Card, Change, Client, Offer, Piece, Rule as Managers};
use display::screen_link::{AiRule, Says};
use input::abi::{BTN_LEFT, KEY_ENTER};
use window_frame::consent::Spot;
use window_protocols::client::{CardTold, Consent, ConsentCard, ConsentTold as Told};
use window_protocols::consent::{Answer, CARDS_MOST, CLIENTS_MOST, How, Rule};

use super::who::app;
use super::{PERSON, Program, World};
use crate::clients::{Kind, Serves, Who};

/// Longer than a card is held, and no double click.
const HOLD_NS: u64 = 1_100_000_000;

/// actionsd, as a test program speaks for it.
pub(super) struct Actionsd {
    program: Program,
    pub(super) consent: Consent,
}

/// Starts a program of the desktop's own that `serves` as this.
fn started(world: &mut World, serves: Serves) -> Program {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: 0, kind: Kind::Own };
    world.desktop.take_in_started(ours, who, serves).unwrap();
    Program::on(theirs)
}

impl Actionsd {
    pub(super) fn on(world: &mut World) -> Actionsd {
        let program = started(world, Serves::Actions);
        let consent = world.ask(&program, |client| client.asks_the_person().unwrap());
        Actionsd { program, consent }
    }

    /// Everything the desktop said to it since this was last asked.
    pub(super) fn told(&self, world: &mut World) -> Vec<Told> {
        self.catches_up(world);
        self.consent.told()
    }

    pub(super) fn catches_up(&self, world: &mut World) {
        world.settle();
        world.ask(&self.program, |client| client.caught_up().unwrap());
    }

    /// Whether the desktop ended its connection.
    fn is_ended(&self, world: &mut World) -> bool {
        world.ask(&self.program, |client| client.caught_up().is_err())
    }

    pub(super) fn asks(
        &self,
        world: &mut World,
        client: u32,
        follows: bool,
        asks: Asks,
    ) -> ConsentCard {
        let card = Card { client: assistant(), asks };
        let card = self.consent.card(client, follows, &card.write().unwrap()).unwrap();
        self.catches_up(world);
        card
    }
}

fn assistant() -> Client {
    Client::App { app: named("Assistant") }
}

fn named(name: &str) -> App {
    App { id: format!("org.example.{name}"), name: name.to_owned() }
}

/// What a change of `app`'s asks, which may be relaxed.
pub(super) fn change(app: &str) -> Asks {
    Asks::Change(Change {
        app: named(app),
        does: vec![Piece::Words("Do it.".to_owned())],
        lines: Vec::new(),
        notes: Vec::new(),
        through: String::new(),
        question: String::new(),
        lasting: false,
        relaxes: true,
        managed: String::new(),
    })
}

impl World {
    /// The person moves the pointer to `spot` of the card that shows and,
    /// once the card is not held any more, presses there.
    pub(super) fn answers(&mut self, spot: Spot) {
        let at = self.desktop.cards().middle_of(spot).to_i32_floor();
        self.point(at.x, at.y);
        self.kernel.borrow_mut().pass(HOLD_NS);
        self.button(BTN_LEFT, true);
        self.button(BTN_LEFT, false);
        self.settle();
    }
}

fn answered(answer: Answer, choice: u32) -> CardTold {
    CardTold::Answered { answer, choice }
}

#[test]
fn only_the_actionsd_windowd_started_is_offered_the_cards() {
    let mut world = World::one_screen();
    let mut programs = vec![
        (started(&mut world, Serves::Actions), true),
        (started(&mut world, Serves::Reader), false),
    ];
    for kind in [Kind::Own, app("org.dukovo.actionsd"), Kind::Elevated] {
        programs.push((world.program_as(kind), false));
    }
    for (program, offered) in programs {
        let globals = world.ask(&program, |client| client.offered());
        assert_eq!(globals.iter().any(|name| name == "dukovo_consent_v1"), offered);
    }
}

#[test]
fn actionsd_hears_how_things_are_and_then_what_changes() {
    let mut world = World::one_screen();
    world.desktop.set_login(0x2_0000_0007);
    world.desktop.terminal_started(40);
    let actionsd = Actionsd::on(&mut world);
    let said = [Told::Session(0x2_0000_0007), Told::Locked(false), Told::Terminal(40)];
    assert_eq!(actionsd.told(&mut world), said);
    world.desktop.terminal_started(0x1_0000_0029);
    let now = world.now();
    world.desktop.lock(true, now);
    world.desktop.lock(true, now);
    world.desktop.lock(false, now);
    let said = [Told::Terminal(0x1_0000_0029), Told::Locked(true), Told::Locked(false)];
    assert_eq!(actionsd.told(&mut world), said);
}

#[test]
fn the_person_s_answer_is_the_button_they_pressed() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let answers = [
        (0, false, Answer::Allowed),
        (0, true, Answer::Relaxed),
        (1, true, Answer::Refused),
        (2, false, Answer::Never),
    ];
    for (button, ticks, answer) in answers {
        let card = actionsd.asks(&mut world, 1, false, change("Notes"));
        assert_eq!(card.told(), [CardTold::Shown]);
        if ticks {
            world.answers(Spot::Tick);
        }
        world.answers(Spot::Button(button));
        actionsd.catches_up(&mut world);
        assert_eq!(card.told(), [answered(answer, 0)]);
        assert!(world.desktop.cards().area().is_none());
    }
}

#[test]
fn a_press_as_the_card_appears_is_no_answer() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let at = world.desktop.cards().middle_of(Spot::Button(0)).to_i32_floor();
    world.click(at.x, at.y);
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown]);
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [answered(Answer::Allowed, 0)]);
}

#[test]
fn the_app_the_person_picked_is_the_answer_s_choice() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let offer = |name: &str| Offer {
        app: named(name),
        says: String::new(),
        events: String::new(),
        skills: false,
        added: Vec::new(),
    };
    let apps = vec![offer("Notes"), offer("Memos")];
    let grant = Asks::Grant { query: "notes".to_owned(), apps };
    let card = actionsd.asks(&mut world, 1, false, grant);
    world.answers(Spot::Row(1));
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown, answered(Answer::Allowed, 1)]);
}

#[test]
fn a_manager_is_asked_for_the_client_by_its_name() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let card = actionsd.asks(&mut world, 1, false, Asks::Use { rule: Managers::Ask });
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown, answered(Answer::AskManager, 0)]);
    assert_eq!(world.desktop.take_says(), [Says::AskManager("Assistant".to_owned())]);
}

#[test]
fn a_card_that_follows_a_yes_shows_before_the_ones_that_wait() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let first = actionsd.asks(&mut world, 1, false, change("Notes"));
    let waits = actionsd.asks(&mut world, 2, false, change("Mail"));
    // No yes was given yet.
    let early = actionsd.asks(&mut world, 1, true, change("Notes"));
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(first.told(), [CardTold::Shown, answered(Answer::Allowed, 0)]);
    assert_eq!((waits.told(), early.told()), (vec![CardTold::Shown], vec![]));
    let other = actionsd.asks(&mut world, 2, true, change("Mail"));
    let follows = actionsd.asks(&mut world, 1, true, change("Notes"));
    // The one that shows is answered with a no, which nothing follows.
    world.answers(Spot::Button(1));
    actionsd.catches_up(&mut world);
    assert_eq!(waits.told(), [answered(Answer::Refused, 0)]);
    assert_eq!(follows.told(), [CardTold::Shown]);
    assert_eq!((early.told(), other.told()), (vec![], vec![]));
}

#[test]
fn a_card_taken_back_goes_unanswered() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let shows = actionsd.asks(&mut world, 1, false, change("Notes"));
    let waits = actionsd.asks(&mut world, 2, false, change("Mail"));
    shows.withdraw().unwrap();
    actionsd.catches_up(&mut world);
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(shows.told(), [CardTold::Shown]);
    drop(waits);
    let last = actionsd.asks(&mut world, 3, false, change("Files"));
    // actionsd ends, and what it asked goes with it.
    drop((shows, last, actionsd));
    for _ in 0..500 {
        world.turn();
    }
    assert!(!world.desktop.cards().takes_answers());
}

#[test]
fn an_actionsd_that_breaks_the_protocol_s_rules_is_ended() {
    type Breaks = fn(&Consent) -> Vec<ConsentCard>;
    let breaks: [Breaks; 5] = [
        |consent| vec![consent.card(1, false, b"{}").unwrap()],
        |consent| {
            let card = Card { client: assistant(), asks: change("Notes") }.write().unwrap();
            (0..=CARDS_MOST).map(|_| consent.card(1, false, &card).unwrap()).collect()
        },
        |consent| {
            consent.client(1, "", "reading").unwrap();
            Vec::new()
        },
        |consent| {
            (0..=CLIENTS_MOST).for_each(|client| {
                consent.client(client as u32, "Assistant", "reading").unwrap();
            });
            Vec::new()
        },
        |consent| {
            consent.start(1, "", How::Quiet).unwrap();
            Vec::new()
        },
    ];
    for (at, breaks) in breaks.into_iter().enumerate() {
        let mut world = World::one_screen();
        let actionsd = Actionsd::on(&mut world);
        assert!(!actionsd.is_ended(&mut world));
        let cards = breaks(&actionsd.consent);
        assert!(actionsd.is_ended(&mut world), "{at}");
        assert!(cards.iter().all(|card| card.told().is_empty()), "{at}");
    }
}

#[test]
fn sessiond_answers_what_actionsd_asks_of_it() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    actionsd.consent.start(70, "org.example.Notes", How::Shown).unwrap();
    actionsd.consent.start(71, "org.example.None", How::Quiet).unwrap();
    actionsd.consent.ask_rule(70).unwrap();
    assert_eq!(actionsd.told(&mut world), []);
    let says = world.desktop.take_says();
    let app = |serial, id: &str| Says::App { serial, id: id.to_owned(), quiet: true };
    let expected = [app(1, "org.example.Notes"), app(2, "org.example.None"), Says::AiActions(3)];
    assert_eq!(says, expected);
    world.desktop.app_started(2, Err("no such app"));
    world.desktop.app_started(1, Ok(0x1_0000_0002));
    world.desktop.app_started(1, Ok(9));
    world.desktop.ai_rule(3, AiRule::Ask);
    let started = |serial, process, why: &str| Told::Started { serial, process, why: why.into() };
    let told = [
        started(71, 0, "no such app"),
        started(70, 0x1_0000_0002, ""),
        Told::Rule { serial: 70, rule: Rule::Ask },
    ];
    assert_eq!(actionsd.told(&mut world), told);
    // What waits when sessiond goes is answered then.
    actionsd.consent.start(72, "org.example.Notes", How::Quiet).unwrap();
    actionsd.consent.ask_rule(73).unwrap();
    actionsd.catches_up(&mut world);
    world.desktop.sessiond_is_there(false);
    let told = [
        started(72, 0, "The session lost its sign-in screen."),
        Told::Rule { serial: 73, rule: Rule::Unknown },
    ];
    assert_eq!(actionsd.told(&mut world), told);
}

#[test]
fn an_enter_is_told_of_once() {
    const TERMINAL: u64 = 0x1_0000_0028;
    const SHELL: u64 = 0x1_0000_0009;
    let mut world = World::one_screen();
    world.desktop.terminal_started(TERMINAL);
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: TERMINAL, kind: Kind::Own };
    world.desktop.take_in(ours, who).unwrap();
    let terminal = Program::on(theirs);
    world.show(&terminal, (320, 200), 7);
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    world.tap(KEY_ENTER);
    world.ask(&terminal, |client| {
        let serial = client.key_press().unwrap().unwrap();
        client.say_entered(serial, SHELL).unwrap();
    });
    for (serial, typed) in [(5, true), (6, false)] {
        actionsd.consent.typed(serial, TERMINAL, SHELL).unwrap();
        assert_eq!(actionsd.told(&mut world), [Told::WasTyped { serial, typed }]);
    }
}
