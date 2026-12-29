// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What actionsd has windowd do (`dukovo_consent_v1`, ADR 1048): who is
//! offered it, what it hears, and how the person answers its cards with
//! the pointer and the keyboard, and nothing else does.

use std::os::unix::net::UnixStream;
use std::time::Duration;

use ::consent::{App, Asks, Card, Change, Client, Line, Offer, Piece, Rule as Managers};
use display::screen_link::{AiRule, Behind, Opens, Says};
use input::abi::{
    BTN_LEFT, KEY_A, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use sysapi::time::monotonic_ns;
use window_frame::consent::Spot;
use window_protocols::client::{AppActions, CardTold, Consent, ConsentCard, ConsentTold as Told};
use window_protocols::consent::{Answer, CARDS_MOST, CLIENTS_MOST, How, Rule, TEXT_MOST};
use window_test::Heard;

use super::desks::chord;
use super::notices::{notice, notify};
use super::screens::set;
use super::who::app;
use super::{PERSON, Program, World, middle};
use crate::clients::{Kind, Serves, Who};

/// Longer than a card is held, and no double click.
pub(super) const HOLD_NS: u64 = 1_100_000_000;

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
        // What it changed is drawn in the screen's next frame.
        world.settle();
    }

    /// Whether the desktop ended its connection.
    pub(super) fn is_ended(&self, world: &mut World) -> bool {
        world.ask(&self.program, |client| client.caught_up().is_err())
    }

    pub(super) fn asks(
        &self,
        world: &mut World,
        client: u32,
        follows: bool,
        asks: Asks,
    ) -> ConsentCard {
        let card = Card { client: assistant(), name: "Assistant".into(), asks };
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
        acts: Vec::new(),
        app: named(app),
        does: vec![Piece::Words("Do it.".to_owned())],
        lines: Vec::new(),
        notes: Vec::new(),
        through: String::new(),
        question: String::new(),
        lasting: false,
        relaxes: true,
        briefly: false,
        managed: String::new(),
    })
}

impl World {
    /// The person moves the pointer from beside the card that shows to
    /// `spot` of it and, once the card is not held any more, presses
    /// there.
    pub(super) fn answers(&mut self, spot: Spot) {
        let at = self.spot(spot);
        self.point(0, 0);
        self.point(at.0, at.1);
        self.presses();
    }

    /// The pixel in the middle of `spot` of the card that shows.
    pub(super) fn spot(&self, spot: Spot) -> (i32, i32) {
        let at = self.desktop.cards().middle_of(spot).to_i32_floor();
        (at.x, at.y)
    }

    /// The person clicks where the pointer is, once a card there is not
    /// held any more.
    fn presses(&mut self) {
        self.kernel.borrow_mut().pass(HOLD_NS);
        self.settle();
        self.button(BTN_LEFT, true);
        self.button(BTN_LEFT, false);
        self.settle();
    }

    /// The pixel the pointer is on.
    fn pointer(&self) -> (i32, i32) {
        let (x, y) = self.desktop.pointer_at();
        (x as i32, y as i32)
    }

    /// What of the card that shows has the keyboard, by its words.
    pub(super) fn keyed(&self) -> Option<String> {
        let pieces = self.desktop.cards().reads()?.pieces;
        pieces.into_iter().find(|piece| piece.keyed).map(|piece| piece.words)
    }

    /// The person sends the keyboard to the card that shows.
    pub(super) fn super_a(&mut self) {
        chord(self, &[KEY_LEFTMETA], KEY_A);
    }
}

/// A window under nearly all of the screen of 1024 by 768.
const WIDE: (u32, u32) = (900, 660);

/// Has `program` lock the pointer at `from` of the screen, on its window of
/// the size [`WIDE`], and runs `meanwhile`. Then the program ends its lock
/// and would have the pointer at `to`. Returns where it is.
fn hinted(
    world: &mut World,
    program: &Program,
    (from, to): ((i32, i32), (i32, i32)),
    meanwhile: impl FnOnce(&mut World),
) -> (i32, i32) {
    world.point(from.0, from.1);
    // A lock is for a mouse, which the person takes there.
    let now = world.now();
    world.desktop.moved(now, 0, 0);
    world.ask(program, |client| client.lock(false)).unwrap();
    world.heard(program, |heard| *heard == Heard::Locked(true));
    meanwhile(world);
    let (left, top) = middle(WIDE);
    let hint = (f64::from(to.0) - f64::from(left), f64::from(to.1) - f64::from(top));
    world.ask(program, move |client| client.let_go(Some(hint))).unwrap();
    world.told(program);
    world.settle();
    world.pointer()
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
fn actionsd_reads_the_end_of_its_connection_as_the_desktop_ends() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let reader = started(&mut world, Serves::Reader);
    assert!(!actionsd.is_ended(&mut world));
    world.desktop.hang_up(Serves::Actions);
    assert!(actionsd.is_ended(&mut world));
    assert!(world.ask(&reader, window_test::Client::caught_up).is_ok(), "it is actionsd's alone");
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
            let card =
                Card { client: assistant(), name: "Assistant".into(), asks: change("Notes") }
                    .write()
                    .unwrap();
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
    actionsd.consent.ask_rule(70, "").unwrap();
    assert_eq!(actionsd.told(&mut world), []);
    let says = world.desktop.take_says();
    let app = |serial, id: &str, opens| Says::App { serial, id: id.to_owned(), opens };
    let expected = [
        app(1, "org.example.Notes", Opens::Behind),
        app(2, "org.example.None", Opens::Nothing),
        Says::AiActions(3, String::new()),
    ];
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
    actionsd.consent.ask_rule(73, "").unwrap();
    actionsd.catches_up(&mut world);
    world.desktop.sessiond_is_there(false);
    let told = [
        started(72, 0, "The session lost its sign-in screen."),
        Told::Rule { serial: 73, rule: Rule::Unknown },
    ];
    assert_eq!(actionsd.told(&mut world), told);
}

#[test]
fn a_rule_is_asked_for_a_client_by_the_name_the_managers_were_asked_about() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    // A name of the most bytes the protocol carries, which is no more than
    // the link to sessiond does.
    let name = "é".repeat(TEXT_MOST / 2);
    actionsd.consent.ask_rule(7, &name).unwrap();
    actionsd.catches_up(&mut world);
    assert_eq!(world.desktop.take_says(), [Says::AiActions(1, name)]);
    world.desktop.ai_rule(1, AiRule::Allowed);
    assert_eq!(actionsd.told(&mut world), [Told::Rule { serial: 7, rule: Rule::Allowed }]);
}

fn who_asked(serial: u32, app: &str, client: Option<Behind>) -> Says {
    Says::WhoAsked { serial, app: app.to_owned(), client }
}

fn who_asks(serial: u32, app: &str) -> Told {
    Told::WhoAsks { serial, app: app.to_owned() }
}

#[test]
fn sessiond_hears_from_actionsd_which_client_had_an_app_ask() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    world.desktop.who_asks(40, "org.example.disks");
    world.desktop.who_asks(41, "org.example.python@3.13");
    let told = [who_asks(1, "org.example.disks"), who_asks(2, "org.example.python@3.13")];
    assert_eq!(actionsd.told(&mut world), told);
    assert_eq!(world.desktop.take_says(), []);
    actionsd.consent.who_asked(2, "", "", 0).unwrap();
    actionsd.consent.who_asked(1, "Terminal's client", "Repair Disk", 7200).unwrap();
    // A number windowd did not ask by, and one answered already.
    actionsd.consent.who_asked(9, "claw", "Erase", 1).unwrap();
    actionsd.consent.who_asked(1, "claw", "Erase", 1).unwrap();
    actionsd.catches_up(&mut world);
    let behind =
        Behind { name: "Terminal's client".into(), command: "Repair Disk".into(), ago: 7200 };
    let says = [who_asked(41, "python", None), who_asked(40, "disks", Some(behind))];
    assert_eq!(world.desktop.take_says(), says);
}

#[test]
fn with_no_actionsd_nobody_had_an_app_ask() {
    let mut world = World::one_screen();
    world.desktop.who_asks(40, "org.example.disks");
    assert_eq!(world.desktop.take_says(), [who_asked(40, "disks", None)]);
    // One that goes leaves none either, for what it was asked already.
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    world.desktop.who_asks(41, "org.example.disks");
    actionsd.catches_up(&mut world);
    assert_eq!(world.desktop.take_says(), []);
    drop(actionsd);
    world.settle();
    assert_eq!(world.desktop.take_says(), [who_asked(41, "disks", None)]);
}

/// A program of the process `process` with its object for asking for
/// actionsd, and what comes of a word it says with it.
fn wanting(world: &mut World, process: u64) -> (Program, AppActions) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process, kind: Kind::Own };
    world.desktop.take_in(ours, who).unwrap();
    let program = Program::on(theirs);
    let actions = world.ask(&program, |client| client.app_actions().unwrap());
    (program, actions)
}

#[test]
fn an_app_that_wants_the_service_is_told_of_by_its_process_once_in_ten_seconds() {
    const APP: u64 = 0x1_0000_0029;
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    let (program, actions) = wanting(&mut world, APP);
    for _ in 0..3 {
        actions.wants_service().unwrap();
    }
    world.ask(&program, |client| client.caught_up().unwrap());
    assert_eq!(actionsd.told(&mut world), [Told::AppWants(APP)]);
    let (other, others) = wanting(&mut world, 7);
    others.wants_service().unwrap();
    world.ask(&other, |client| client.caught_up().unwrap());
    assert_eq!(actionsd.told(&mut world), [Told::AppWants(7)], "each connection has its own");
    assert!(!world.desktop.wants_actionsd(monotonic_ns()));
}

#[test]
fn an_app_that_wants_the_service_has_it_started_and_is_told_of_then() {
    let mut world = World::one_screen();
    let (program, actions) = wanting(&mut world, 41);
    assert!(!world.desktop.wants_actionsd(monotonic_ns()));
    actions.wants_service().unwrap();
    world.ask(&program, |client| client.caught_up().unwrap());
    assert!(world.desktop.wants_actionsd(monotonic_ns()));
    let actionsd = Actionsd::on(&mut world);
    assert!(!world.desktop.wants_actionsd(monotonic_ns()));
    let said = [Told::Session(0), Told::Locked(false), Told::AppWants(41)];
    assert_eq!(actionsd.told(&mut world), said);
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

#[test]
fn no_lock_of_a_program_s_puts_the_pointer_on_a_card() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let program = world.program();
    world.show(&program, WIDE, 7);
    // Where the yes of such a card is.
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let (allow, below) = (world.spot(Spot::Button(0)), (512, 700));
    world.answers(Spot::Button(1));
    drop(card);
    assert_eq!(hinted(&mut world, &program, (below, allow), |_| ()), allow);
    // The card comes up with the pointer on it: a click there is not one
    // of a person who went to it.
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    world.presses();
    assert!(world.desktop.cards().area().is_some());
    world.answers(Spot::Button(1));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown, answered(Answer::Refused, 0)]);
    // It comes up while the pointer is locked beside it.
    let mut card = None;
    let at = hinted(&mut world, &program, (below, allow), |world| {
        card = Some(actionsd.asks(world, 1, false, change("Notes")));
    });
    assert_eq!((at, world.spot(Spot::Button(0))), (below, allow));
    world.presses();
    actionsd.catches_up(&mut world);
    assert_eq!(card.unwrap().told(), [CardTold::Shown]);
}

#[test]
fn no_lock_of_a_program_s_puts_the_pointer_on_a_banner_a_mark_or_under_a_panel() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let program = world.program();
    world.show(&program, WIDE, 7);
    let from = (300, 400);
    let banner = (850, middle(WIDE).1 as i32 + 3);
    assert_eq!(hinted(&mut world, &program, (from, banner), |_| ()), banner);
    let at = hinted(&mut world, &program, (from, banner), |world| {
        notify(world, notice("The backup is done"));
    });
    assert_eq!(at, from);
    // The mark of the AI clients, and the panel of the list of windows.
    set(&mut world, r#"{"notifications": {"position": "bottom-right"}}"#);
    let mut mark = from;
    hinted(&mut world, &program, (from, from), |world| {
        actionsd.consent.client(1, "Assistant", "reading Notes").unwrap();
        actionsd.catches_up(world);
        let area = world.desktop.status()[0].area();
        mark = (area.loc.x + area.size.w / 2, area.loc.y + 1);
    });
    assert_eq!(hinted(&mut world, &program, (from, mark), |_| ()), from);
    drop(actionsd);
    world.settle();
    assert!(world.desktop.status().is_empty());
    assert_eq!(hinted(&mut world, &program, (from, mark), |_| ()), mark);
    let at = hinted(&mut world, &program, (from, (512, 384)), |world| {
        world.key(KEY_LEFTALT, true);
        world.tap(KEY_TAB);
        world.settle();
    });
    assert_eq!(at, from);
}

#[test]
fn a_program_s_confines_bring_no_pointer_onto_a_card() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let program = world.program();
    world.show(&program, WIDE, 7);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let allow = world.spot(Spot::Button(0));
    world.point(allow.0, 600);
    // A shaft from there up to the yes, which stops the pointer on it.
    let (left, top) = middle(WIDE);
    let shaft = (allow.0 - left as i32 - 1, allow.1 - top as i32, 3, 700 - allow.1);
    world.ask(&program, move |client| client.confine(false, Some(shaft))).unwrap();
    world.heard(&program, |heard| *heard == Heard::Confined(true));
    let now = world.now();
    world.desktop.moved(now, 0, -3000);
    assert_eq!(world.pointer(), allow);
    world.presses();
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown]);
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [answered(Answer::Allowed, 0)]);
}

#[test]
fn a_change_of_the_screens_brings_no_pointer_onto_a_card() {
    let screen = |scale| format!(r#"{{"screens": {{"virtio0/0": {{"scale": {scale}}}}}}}"#);
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let before = world.desktop.cards().area();
    set(&mut world, &screen("1.5"));
    assert_ne!(world.desktop.cards().area(), before);
    let allow = world.spot(Spot::Button(0));
    set(&mut world, &screen("1"));
    // The pointer is where the yes comes to be.
    world.point(0, 0);
    world.point(allow.0, allow.1);
    set(&mut world, &screen("1.5"));
    assert_eq!((world.pointer(), world.spot(Spot::Button(0))), (allow, allow));
    world.presses();
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown]);
}

#[test]
fn the_keyboard_is_a_window_s_again_once_the_person_works_in_one() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let program = world.program();
    world.show(&program, WIDE, 7);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let enter =
        |heard: &Heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_ENTER));
    // A press in the window that has the focus already.
    world.super_a();
    assert_eq!(world.keyed().as_deref(), Some("Don't allow"));
    world.click(512, 700);
    assert_eq!(world.keyed(), None);
    world.kernel.borrow_mut().pass(HOLD_NS);
    world.tap(KEY_ENTER);
    world.heard(&program, enter);
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown]);
}

/// How often `program` heard Enter go down since this was last asked.
fn enters(world: &mut World, program: &Program) -> usize {
    let is_enter = |heard: &Heard| matches!(heard, Heard::Key { code, pressed: true, .. } if *code == u32::from(KEY_ENTER));
    world.told(program).iter().filter(|heard| is_enter(heard)).count()
}

/// An app picks the moment at which its window comes up. Were the keyboard its
/// then, the Enter that is on its way to the card would do what the app likes.
#[test]
fn a_window_that_comes_up_does_not_take_the_keyboard_from_a_card() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let had = world.program();
    world.show(&had, WIDE, 7);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    world.super_a();
    let comes = world.program();
    world.show(&comes, (320, 200), 8);
    world.settle();
    assert_eq!(world.keyed().as_deref(), Some("Don't allow"));
    world.kernel.borrow_mut().pass(HOLD_NS);
    world.settle();
    world.tap(KEY_ENTER);
    actionsd.catches_up(&mut world);
    let no = CardTold::Answered { answer: Answer::Refused, choice: 0 };
    assert_eq!(card.told(), [CardTold::Shown, no]);
    // The one that had the keyboard has it back, at once.
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!((enters(&mut world, &had), enters(&mut world, &comes)), (1, 0));
}

#[test]
fn a_window_that_closes_behind_a_card_leads_no_key_to_the_next() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let next = world.program();
    world.show(&next, WIDE, 7);
    let had = world.program();
    world.show(&had, (320, 200), 8);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    world.super_a();
    drop(had);
    world.heard(&next, |heard| *heard == Heard::Keyboard(true));
    world.settle();
    assert_eq!(world.keyed().as_deref(), Some("Don't allow"), "the card keeps it");
    world.kernel.borrow_mut().pass(HOLD_NS);
    world.settle();
    world.tap(KEY_ENTER);
    actionsd.catches_up(&mut world);
    let no = CardTold::Answered { answer: Answer::Refused, choice: 0 };
    assert_eq!(card.told(), [CardTold::Shown, no]);
    // A second Enter of the same hand is for nobody, and one later is for
    // the window that is there.
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(enters(&mut world, &next), 0);
    std::thread::sleep(Duration::from_millis(550));
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(enters(&mut world, &next), 1);
}

#[test]
fn a_card_that_its_client_takes_back_leads_no_key_to_a_window_that_had_none() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let next = world.program();
    world.show(&next, WIDE, 7);
    let had = world.program();
    world.show(&had, (320, 200), 8);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    world.super_a();
    drop(had);
    world.heard(&next, |heard| *heard == Heard::Keyboard(true));
    drop(card);
    actionsd.catches_up(&mut world);
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(enters(&mut world, &next), 0);
}

#[test]
fn a_card_that_goes_unanswered_leads_no_key_to_the_window_the_person_works_in() {
    for taken_back in [true, false] {
        let mut world = World::one_screen();
        let actionsd = Actionsd::on(&mut world);
        let program = world.program();
        world.show(&program, WIDE, 7);
        if !taken_back {
            world.desktop.shell_mut().cards.show_for(400_000_000);
        }
        let card = actionsd.asks(&mut world, 1, false, change("Notes"));
        world.super_a();
        assert_eq!(world.keyed().as_deref(), Some("Don't allow"));
        world.told(&program);
        if taken_back {
            drop(card);
            actionsd.catches_up(&mut world);
        } else {
            // A card goes by the machine's clock.
            std::thread::sleep(Duration::from_millis(400));
            world.settle();
        }
        assert_eq!(world.keyed(), None);
        world.tap(KEY_ENTER);
        world.settle();
        assert_eq!(enters(&mut world, &program), 0, "it was on its way: {taken_back}");
        std::thread::sleep(Duration::from_millis(550));
        world.tap(KEY_ENTER);
        world.settle();
        assert_eq!(enters(&mut world, &program), 1);
    }
}

#[test]
fn a_key_with_a_modifier_held_never_steps_or_presses_on_a_card() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let (back, program) = (world.program(), world.program());
    world.show(&back, (320, 200), 6);
    world.show(&program, (320, 200), 7);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    world.super_a();
    let default = world.keyed();
    assert_eq!(default.as_deref(), Some("Don't allow"));
    world.kernel.borrow_mut().pass(HOLD_NS);
    world.settle();
    world.told(&program);
    for held in [KEY_LEFTCTRL, KEY_LEFTALT, KEY_LEFTMETA] {
        for key in [KEY_ENTER, KEY_ESC, KEY_RIGHT, KEY_SPACE, KEY_TAB] {
            // What the desktop does with these is looked at below.
            let own = [(KEY_LEFTALT, KEY_SPACE), (KEY_LEFTALT, KEY_TAB), (KEY_LEFTMETA, KEY_RIGHT)];
            if own.contains(&(held, key)) {
                continue;
            }
            chord(&mut world, &[held], key);
            assert_eq!(world.keyed(), default, "{key} with {held}");
        }
    }
    let codes = |heard: Vec<Heard>| -> Vec<u32> {
        let codes = heard.into_iter().filter_map(|heard| match heard {
            Heard::Key { code, .. } => Some(code),
            _ => None,
        });
        let modifiers = [KEY_LEFTCTRL, KEY_LEFTALT, KEY_LEFTMETA].map(u32::from);
        codes.filter(|code| !modifiers.contains(code)).collect()
    };
    assert_eq!(codes(world.told(&program)), Vec::<u32>::new());
    // Shift is the one that is the card's: Shift+Tab steps back.
    world.tap(KEY_TAB);
    assert_ne!(world.keyed(), default);
    chord(&mut world, &[KEY_LEFTSHIFT], KEY_TAB);
    assert_eq!(world.keyed(), default);
    // The desktop's own do what they always do.
    chord(&mut world, &[KEY_LEFTMETA], KEY_UP);
    assert_eq!(world.keyed(), default);
    let sized = world.told(&program);
    assert!(sized.iter().any(|heard| matches!(heard, Heard::Size { .. })), "{sized:?}");
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert_eq!(world.keyed(), None);
    world.heard(&back, |heard| *heard == Heard::Keyboard(true));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown]);
}

#[test]
fn a_press_on_a_card_whose_release_is_lost_keeps_no_other_from_a_window() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let program = world.program();
    world.show(&program, WIDE, 7);
    let card = actionsd.asks(&mut world, 1, false, change("Notes"));
    let allow = world.spot(Spot::Button(0));
    world.point(0, 0);
    world.point(allow.0, allow.1);
    world.kernel.borrow_mut().pass(HOLD_NS);
    world.settle();
    world.button(BTN_LEFT, true);
    let now = world.now();
    world.desktop.let_go(now);
    world.button(BTN_LEFT, false);
    world.told(&program);
    world.click(512, 700);
    let heard = world.told(&program);
    assert!(heard.iter().any(|heard| matches!(heard, Heard::Button { .. })), "{heard:?}");
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown]);
}

#[test]
fn a_part_of_a_card_counts_as_shown_once_a_frame_with_it_was_drawn() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let line = |at| Line { label: format!("Line {at}"), value: "a value".to_owned() };
    let Asks::Change(notes) = change("Notes") else { unreachable!() };
    let asks = Asks::Change(Change { lines: (0..60).map(line).collect(), ..notes });
    let card = actionsd.asks(&mut world, 1, false, asks);
    let allow = world.spot(Spot::Button(0));
    let turns = |world: &mut World, notches: i32| {
        let now = world.now();
        world.desktop.wheel(now, 120 * notches, 0);
        // The desktop may look for what is due at any time.
        world.desktop.draw(now).unwrap();
    };
    let off = |world: &World| {
        let mut pieces = world.desktop.cards().reads().unwrap().pieces.into_iter();
        pieces.find(|piece| piece.words == "Allow").unwrap().off
    };
    world.point(0, 0);
    world.point(allow.0, allow.1 - 100);
    // The pages go by while the screen has yet to show the first.
    (0..40).for_each(|_| turns(&mut world, -100));
    world.settle();
    assert!(off(&world).is_some());
    (0..40).for_each(|_| turns(&mut world, 100));
    world.settle();
    for _ in 0..40 {
        turns(&mut world, -100);
        world.settle();
    }
    assert_eq!(off(&world), None);
    world.answers(Spot::Button(0));
    actionsd.catches_up(&mut world);
    assert_eq!(card.told(), [CardTold::Shown, answered(Answer::Allowed, 0)]);
}

/// Whether windowd says to actionsd, whose question has the number `serial`,
/// that the person did in the program `process` what it was told of by `press`.
fn did(world: &mut World, actionsd: &Actionsd, process: u64, press: u32) -> bool {
    actionsd.consent.person_did(5, process, press).unwrap();
    match actionsd.told(world)[..] {
        [Told::Did { serial: 5, did }] => did,
        ref told => panic!("no answer: {told:?}"),
    }
}

/// Settings in front, and the serial of a key that `presses` there.
fn pressed(world: &mut World, process: u64, presses: impl FnOnce(&mut World)) -> (Program, u32) {
    let settings = super::typed::program(world, process, Kind::Own);
    super::desktopd::shows(world, &settings, "Settings");
    super::presses::waits();
    presses(world);
    let serial = world.ask(&settings, |client| client.key_press().unwrap().unwrap());
    (settings, serial)
}

#[test]
fn actionsd_hears_once_of_a_press_of_the_persons_in_an_open_window() {
    const SETTINGS: u64 = 0x1_0000_0014;
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    let (_settings, serial) = pressed(&mut world, SETTINGS, |world| world.tap(KEY_ENTER));
    assert!(!did(&mut world, &actionsd, SETTINGS + 1, serial), "another program");
    assert!(!did(&mut world, &actionsd, SETTINGS, serial + 1_000), "a made up event");
    assert!(did(&mut world, &actionsd, SETTINGS, serial));
    assert!(!did(&mut world, &actionsd, SETTINGS, serial), "a press used twice");
}

#[test]
fn a_press_counts_for_nothing_once_the_session_locked() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let (_settings, serial) = pressed(&mut world, 20, |world| world.tap(KEY_ENTER));
    world.desktop.lock(true, monotonic_ns());
    actionsd.told(&mut world);
    assert!(!did(&mut world, &actionsd, 20, serial));
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_presses_what_lets_clients_do_more() {
    use super::screen_pictures::drives_keys;

    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    let tester = super::test_input::start(&mut world);
    let (settings, driven) =
        pressed(&mut world, 20, |world| drives_keys(world, &tester, &[KEY_ENTER]));
    assert!(!did(&mut world, &actionsd, 20, driven));
    // The person's own key right after it is one.
    world.tap(KEY_ENTER);
    world.settle();
    let theirs = world.ask(&settings, |client| client.key_press().unwrap().unwrap());
    assert!(did(&mut world, &actionsd, 20, theirs));
}

#[cfg(feature = "test-input")]
#[test]
fn a_key_that_such_a_program_holds_for_slow_keys_delay_is_none_of_the_persons_either() {
    use super::test_input;

    let mut world = World::one_screen();
    super::screens::set(
        &mut world,
        r#"{"keyboard": {"slow_keys": true, "slow_keys_delay_ms": 100}}"#,
    );
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    let tester = test_input::start(&mut world);
    let (_settings, driven) = pressed(&mut world, 20, |world| {
        for down in [true, false] {
            let key = u32::from(KEY_ENTER);
            let done = test_input::send(world, &tester, move |driver| {
                driver.input().key(key, down).unwrap();
            });
            done.unwrap();
            // The program's keys have the time of this machine, which the
            // desktop of the test is behind.
            let late = (monotonic_ns() + 150_000_000).saturating_sub(world.now());
            world.kernel.borrow_mut().pass(late);
            world.turn();
        }
        world.settle();
    });
    assert!(!did(&mut world, &actionsd, 20, driven));
}
