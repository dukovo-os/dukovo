// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for an AI client (ADR 1271): what the person said
//! yes to, once, and nothing else. actionsd and desktopd are played by test
//! programs that try what neither may.

use std::io::{Read, Write};
use std::num::NonZeroU32;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use ::consent::{Act, App, Asks, Change, DESKTOP, Desktop as Desk, Layout, Piece, write_loosened};
use input::abi::{
    BTN_LEFT, KEY_A, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_SPACE, KEY_SYSRQ,
    KEY_TAB,
};
use launchers::Launcher;
use sysapi::time::monotonic_ns;
use window_frame::consent::Spot;
use window_protocols::client::{
    CardTold, ConsentCard, ConsentTold, ShellCopy, ShellList, ShellTold as Told,
};
use window_protocols::consent::Answer;
use window_protocols::drag::CLIENT_KIND;
use window_protocols::shell::{Acted, CopyState, How, state};
use window_protocols::title_bar::{Kind as WindowKind, bar};
use window_test::Heard;

use super::consent::{Actionsd, HOLD_NS};
use super::desks::{active, chord};
use super::desktopd::{Desktopd, shows, titled};
use super::{PATIENCE, Program, World, middle};
use crate::clients::Kind;
use crate::consent::Status;
use crate::desktop::for_client::GIVEN_MOST;

const NOTES: &str = "org.example.notes/main";

/// The client that asks in the tests.
pub(super) const CLIENT: u32 = 1;

/// A desktop with a window called Letter and one called Numbers, the one
/// that was used last.
pub(super) struct Stage {
    pub(super) world: World,
    pub(super) actionsd: Actionsd,
    pub(super) desktopd: Desktopd,
    pub(super) letter: Program,
    pub(super) numbers: Program,
}

impl Stage {
    pub(super) fn new() -> Stage {
        let mut world = World::one_screen();
        let notes = Launcher { id: NOTES.to_owned(), listed: true, ..Launcher::default() };
        world.desktop.set_bundles(vec![notes]);
        let actionsd = Actionsd::on(&mut world);
        let desktopd = Desktopd::on(&mut world);
        let [letter, numbers] = ["Letter", "Numbers"].map(|title| titled(&mut world, title));
        actionsd.consent.client(CLIENT, "Assistant", "using Desktop").unwrap();
        actionsd.told(&mut world);
        desktopd.told(&mut world);
        Stage { world, actionsd, desktopd, letter, numbers }
    }

    fn list(&mut self) -> std::sync::Arc<ShellList> {
        self.desktopd.list(&mut self.world)
    }

    /// The number of the window at place `at` in the order they opened.
    fn number(&mut self, at: usize) -> u64 {
        self.list().windows[at].number
    }

    /// How the window at `at` is.
    fn is(&mut self, at: usize, bits: u32) -> bool {
        self.list().windows[at].is(bits)
    }

    /// A card for the client that has `acts` done.
    pub(super) fn asks(&mut self, acts: Vec<Act>) -> ConsentCard {
        self.actionsd.asks(&mut self.world, CLIENT, false, wants(acts, true))
    }

    /// What `card` heard since this was last asked.
    pub(super) fn told(&mut self, card: &ConsentCard) -> Vec<CardTold> {
        self.actionsd.catches_up(&mut self.world);
        card.told()
    }

    /// The serial that comes with the person's yes to `acts`.
    pub(super) fn allowed(&mut self, acts: Vec<Act>) -> u32 {
        let card = self.asks(acts);
        self.world.answers(Spot::Button(0));
        match self.told(&card)[..] {
            [
                CardTold::Shown,
                CardTold::MayAct(serial),
                CardTold::Answered { answer: Answer::Allowed, choice: 0 },
            ] => serial.get(),
            ref told => panic!("{told:?}"),
        }
    }

    /// What comes of the acts that desktopd names by `serial`.
    pub(super) fn acted(&mut self, serial: u32) -> Acted {
        self.desktopd.shell.act(serial).unwrap();
        match self.desktopd.told(&mut self.world)[..] {
            [Told::Acted { serial: of, outcome }] if of == serial => outcome,
            ref told => panic!("{told:?}"),
        }
    }

    /// The answer to a card that asks for `acts` and never shows.
    fn refused_at_once(&mut self, acts: Vec<Act>) -> bool {
        let card = self.asks(acts);
        let refused = CardTold::Answered { answer: Answer::NotAllowed, choice: 0 };
        self.told(&card) == [refused] && !self.world.desktop.cards().takes_answers()
    }

    /// Whether `acts` are refused although the person says yes to them.
    fn refused_after_yes(&mut self, acts: Vec<Act>) -> bool {
        let card = self.asks(acts);
        self.world.answers(Spot::Button(0));
        let refused = CardTold::Answered { answer: Answer::NotAllowed, choice: 0 };
        self.told(&card) == [CardTold::Shown, refused]
    }

    /// The person presses the row `words` of the list of the clients.
    pub(super) fn chooses(&mut self, words: &str) {
        self.world.super_a();
        let rows = self.world.desktop.clients_listed();
        let row = rows.iter().find(|(said, _)| said == words);
        let (_, area) = row.unwrap_or_else(|| panic!("{rows:?}"));
        let at = area.unwrap();
        self.world.click(at.loc.x + at.size.w / 2, at.loc.y + at.size.h / 2);
        self.world.settle();
    }

    pub(super) fn lets_go_on(&mut self) {
        self.chooses("Let AI clients go on");
    }

    /// The person presses the key that stops every client.
    pub(super) fn stops(&mut self) {
        chord(&mut self.world, &[KEY_LEFTMETA, KEY_LEFTSHIFT], KEY_ESC);
    }

    /// The serial for `acts` that the person need not be asked about.
    fn loosened(&mut self, client: u32, acts: &[Act]) -> Option<u32> {
        let bytes = write_loosened(acts).unwrap();
        self.actionsd.consent.loosened(9, client, &bytes).unwrap();
        match self.actionsd.told(&mut self.world)[..] {
            [ConsentTold::MayActLoosened { request: 9, serial }] => serial.map(NonZeroU32::get),
            ref told => panic!("{told:?}"),
        }
    }
}

/// What a call of the desktop's asks, which has `acts` done.
fn wants(acts: Vec<Act>, relaxes: bool) -> Asks {
    let relaxes = relaxes && acts.iter().all(Act::may_be_loosened);
    Asks::Change(Change {
        app: App { id: DESKTOP.to_owned(), name: "Desktop".to_owned() },
        does: vec![Piece::Words("Do as the client says.".to_owned())],
        lines: Vec::new(),
        notes: Vec::new(),
        through: String::new(),
        question: String::new(),
        lasting: false,
        relaxes,
        briefly: false,
        managed: String::new(),
        acts,
    })
}

fn screen_of(world: &World) -> String {
    world.desktop.screen_names().remove(0)
}

fn desk(world: &World, number: u32) -> Desk {
    Desk { screen: screen_of(world), number }
}

#[test]
fn what_the_person_said_yes_to_is_done_once() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let serial = stage.allowed(vec![Act::Minimize { window }]);
    assert!(!stage.is(1, state::MINIMIZED), "the yes alone does nothing");
    assert_eq!(stage.acted(serial), Acted::Done);
    assert!(stage.is(1, state::MINIMIZED) && !stage.is(0, state::MINIMIZED));
    let id = stage.list().windows[1].id;
    let theirs = stage.desktopd.serial(&mut stage.world);
    stage.desktopd.windows.activate(id, theirs).unwrap();
    assert!(!stage.is(1, state::MINIMIZED));
    assert_eq!(stage.acted(serial), Acted::Refused, "a serial used twice");
    assert!(!stage.is(1, state::MINIMIZED));
}

#[test]
fn desktopd_alone_has_nothing_done_for_a_client() {
    let mut stage = Stage::new();
    let theirs = stage.desktopd.serial(&mut stage.world);
    // A number of nobody's, and one of an event of the person's.
    for serial in [0, 1, u32::MAX, theirs] {
        assert_eq!(stage.acted(serial), Acted::Refused, "{serial}");
    }
    let window = stage.number(1);
    let serial = stage.allowed(vec![Act::Minimize { window }]);
    // What a client was let do is no press of the person's.
    let id = stage.list().windows[0].id;
    stage.desktopd.windows.activate(id, serial).unwrap();
    stage.desktopd.windows.close(id, serial).unwrap();
    stage.desktopd.shell.launch(7, NOTES, "", "", How::Person, serial).unwrap();
    stage.desktopd.catches_up(&mut stage.world);
    let starts = stage.world.desktop.take_launches();
    assert!(starts.iter().all(|start| !start.by_person), "it opens behind, as with no serial");
    assert!(!stage.is(0, state::ACTIVE));
    let Stage { world, letter, .. } = &mut stage;
    assert!(!world.told(letter).contains(&Heard::Close));
    assert_eq!(stage.acted(serial), Acted::Done, "and it is not spent by that");
}

#[test]
fn a_yes_is_for_the_window_it_named_and_for_the_clients_that_are_there() {
    let mut stage = Stage::new();
    let [letter, numbers] = [stage.number(0), stage.number(1)];
    let one = stage.allowed(vec![Act::Minimize { window: letter }]);
    let two = stage.allowed(vec![Act::Minimize { window: numbers }]);
    assert_eq!(stage.acted(two), Acted::Done);
    assert!(stage.is(1, state::MINIMIZED) && !stage.is(0, state::MINIMIZED));
    stage.actionsd.consent.client_gone(CLIENT).unwrap();
    stage.actionsd.told(&mut stage.world);
    assert_eq!(stage.acted(one), Acted::Refused, "its client left");
    // actionsd itself is gone.
    stage.actionsd.consent.client(CLIENT, "Assistant", "using Desktop").unwrap();
    let last = stage.allowed(vec![Act::Minimize { window: letter }]);
    let Stage { mut world, actionsd, desktopd, .. } = stage;
    drop(actionsd);
    world.settle();
    desktopd.shell.act(last).unwrap();
    let refused = Told::Acted { serial: last, outcome: Acted::Refused };
    assert_eq!(desktopd.told(&mut world), [refused]);
}

#[test]
fn nothing_is_done_on_a_locked_screen_nor_after_it() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let [before, late] = [(); 2].map(|()| stage.allowed(vec![Act::Minimize { window }]));
    let now = stage.world.now();
    stage.world.desktop.lock(true, now);
    stage.actionsd.told(&mut stage.world);
    stage.desktopd.told(&mut stage.world);
    assert_eq!(stage.acted(before), Acted::Refused);
    assert_eq!(stage.loosened(CLIENT, &[Act::Minimize { window }]), None);
    stage.world.desktop.lock(false, now);
    stage.actionsd.told(&mut stage.world);
    stage.desktopd.told(&mut stage.world);
    assert_eq!(stage.acted(late), Acted::Refused);
    assert!(!stage.is(1, state::MINIMIZED));
}

#[test]
fn nothing_is_done_after_a_stop_until_the_person_lets_clients_go_on() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let minimize = || vec![Act::Minimize { window }];
    let serial = stage.allowed(minimize());
    let waits = [(); 2].map(|()| stage.asks(minimize()));
    stage.stops();
    let no = CardTold::Answered { answer: Answer::Refused, choice: 0 };
    assert_eq!(
        waits.each_ref().map(|card| stage.told(card)),
        [vec![CardTold::Shown, no], vec![no]]
    );
    // The one that showed says that it is over, and a press on it is no yes.
    stage.world.answers(Spot::Button(0));
    assert!(stage.told(&waits[0]).is_empty() && !stage.world.desktop.cards().takes_answers());
    let stopped = |number, stopped| [ConsentTold::Stopped { number, stopped }];
    assert_eq!(stage.actionsd.told(&mut stage.world), stopped(1, true));
    assert_eq!(stage.acted(serial), Acted::Refused);
    assert_eq!(stage.loosened(CLIENT, &minimize()), None);
    let card = stage.asks(minimize());
    assert_eq!(stage.told(&card), [no]);
    // What actionsd read on the disk before it heard counts for nothing.
    stage.actionsd.consent.is_stopped(0, false).unwrap();
    let card = stage.asks(minimize());
    assert_eq!(stage.told(&card), [no]);
    stage.lets_go_on();
    assert_eq!(stage.actionsd.told(&mut stage.world), stopped(2, false));
    let serial = stage.loosened(CLIENT, &minimize()).unwrap();
    assert_eq!(stage.acted(serial), Acted::Done);
    // And they are asked for again, where no card says that it is over.
    let mut stage = Stage::new();
    let window = stage.number(1);
    stage.stops();
    stage.lets_go_on();
    let serial = stage.allowed(vec![Act::Minimize { window }]);
    assert_eq!(stage.acted(serial), Acted::Done);
}

/// A client is told why its call ends, and actionsd takes the first word it
/// hears: a no on the card is that the person declined.
#[test]
fn actionsd_hears_of_a_stop_before_the_answers_that_it_gives() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let cards = [(); 2].map(|()| stage.asks(vec![Act::Minimize { window }]));
    stage.stops();
    stage.actionsd.catches_up(&mut stage.world);
    let [(stop, ConsentTold::Stopped { number: 1, stopped: true })] =
        stage.actionsd.consent.told_in_places()[..]
    else {
        panic!("actionsd does not hear of the stop alone");
    };
    for card in cards {
        let (answered, last) = card.told_in_places().pop().unwrap();
        assert_eq!(last, CardTold::Answered { answer: Answer::Refused, choice: 0 });
        assert!(stop < answered, "the answer came first");
    }
}

#[test]
fn a_stop_outlasts_either_program() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    stage.stops();
    // Another actionsd hears it, whatever it read on the disk.
    let Stage { mut world, actionsd, desktopd, letter, numbers } = stage;
    drop(actionsd);
    world.settle();
    let actionsd = Actionsd::on(&mut world);
    let told = actionsd.told(&mut world);
    assert!(told.contains(&ConsentTold::Stopped { number: 1, stopped: true }), "{told:?}");
    drop((desktopd, letter, numbers));
    // A windowd that starts hears of it from actionsd.
    let mut stage = Stage::new();
    stage.actionsd.consent.is_stopped(0, true).unwrap();
    let card = stage.asks(vec![Act::NewDesktop { screen: screen_of(&stage.world) }]);
    let no = CardTold::Answered { answer: Answer::Refused, choice: 0 };
    assert_eq!(stage.told(&card), [no], "{window}");
}

#[test]
fn a_stop_is_brought_to_another_actionsd_until_one_says_that_it_keeps_it() {
    let mut stage = Stage::new();
    stage.stops();
    stage.actionsd.told(&mut stage.world);
    let Stage { mut world, actionsd, .. } = stage;
    // It ends with the word unread, or before the disk has it.
    drop(actionsd);
    world.settle();
    assert!(world.desktop.wants_actionsd(monotonic_ns()));
    let actionsd = Actionsd::on(&mut world);
    actionsd.told(&mut world);
    actionsd.consent.is_stopped(1, true).unwrap();
    actionsd.catches_up(&mut world);
    assert!(!world.desktop.wants_actionsd(monotonic_ns()));
    drop(actionsd);
    world.settle();
    assert!(!world.desktop.wants_actionsd(monotonic_ns()), "the disk has it");
}

#[test]
fn an_act_that_ends_or_shows_something_is_always_asked_about() {
    let stage = Stage::new();
    let window = 1;
    for act in [
        Act::Close { window },
        Act::SignOut,
        Act::Restart,
        Act::ShutDown,
        Act::ChoosePicture { reason: "To see it.".to_owned() },
    ] {
        assert!(write_loosened(std::slice::from_ref(&act)).is_err(), "{act:?}");
        // actionsd that sends it all the same loses its connection.
        let file = format!("[{}]", serde_json::to_string(&act).unwrap());
        let mut stage = Stage::new();
        stage.actionsd.consent.loosened(9, CLIENT, file.as_bytes()).unwrap();
        assert!(stage.actionsd.is_ended(&mut stage.world), "{act:?}");
    }
    drop(stage);
}

#[test]
fn what_need_not_be_asked_is_done_with_a_serial_of_its_own() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let minimize = [Act::Minimize { window }];
    assert_eq!(stage.loosened(2, &minimize), None, "a client that does nothing");
    let serial = stage.loosened(CLIENT, &minimize).unwrap();
    assert!(!stage.is(1, state::MINIMIZED));
    assert_eq!(stage.acted(serial), Acted::Done);
    assert!(stage.is(1, state::MINIMIZED));
    assert_eq!(stage.acted(serial), Acted::Refused);
}

#[test]
fn a_window_that_is_private_elevated_or_a_dialog_is_none_of_a_clients() {
    let mut stage = Stage::new();
    let elevated = stage.world.program_as(Kind::Elevated);
    shows(&mut stage.world, &elevated, "Disks");
    let window = stage.number(2);
    assert!(stage.refused_at_once(vec![Act::Show { window }]), "it is elevated");
    let good = stage.number(0);
    let both = vec![Act::Minimize { window: good }, Act::Minimize { window }];
    assert!(stage.refused_at_once(both), "all of them or none");
    // A number of no window, as a panel, a card and a chooser of files have.
    assert!(stage.refused_at_once(vec![Act::Show { window: 1 }]));
    let private = |stage: &mut Stage| {
        let hints = move |client: &mut window_test::Client| {
            client.hint(|own| own.hints(bar::PRIVATE, WindowKind::Normal)).unwrap();
        };
        stage.world.ask(&stage.letter, hints);
        stage.world.settle();
    };
    // It turned private after the yes, and while the card shows.
    let serial = stage.allowed(vec![Act::Minimize { window: good }]);
    let card = stage.asks(vec![Act::Close { window: good }]);
    assert_eq!(stage.told(&card), [CardTold::Shown]);
    private(&mut stage);
    let refused = CardTold::Answered { answer: Answer::NotAllowed, choice: 0 };
    assert_eq!(stage.told(&card), [refused]);
    assert!(!stage.world.desktop.cards().takes_answers());
    assert_eq!(stage.acted(serial), Acted::Refused);
    assert!(!stage.is(0, state::MINIMIZED));
    assert!(stage.refused_at_once(vec![Act::Minimize { window: good }]));
}

#[test]
fn a_chooser_of_files_and_what_is_fastened_to_a_window_are_none_of_a_clients() {
    let mut stage = Stage::new();
    let [letter, numbers] = [stage.number(0), stage.number(1)];
    let find =
        stage.world.ask(&stage.letter, |client| client.dialog((160, 100), 9, None, false).unwrap());
    stage.world.settle();
    // The numbers go up by one, and desktopd is not told that of a dialog.
    assert_eq!(numbers, letter + 1);
    assert!(stage.refused_at_once(vec![Act::Close { window: numbers + 1 }]));
    let serial = stage.allowed(vec![Act::Minimize { window: letter }]);
    assert_eq!(stage.acted(serial), Acted::Done, "its window is as any other");
    stage.world.ask(&stage.letter, move |client| client.fasten(find, false).unwrap());
    let own = stage.number(2);
    let serial = stage.allowed(vec![Act::Minimize { window: own }]);
    stage.world.ask(&stage.letter, move |client| client.fasten(find, true).unwrap());
    stage.world.settle();
    assert_eq!(stage.acted(serial), Acted::Refused, "it turned into a dialog");
}

#[test]
fn a_card_whose_window_closes_goes_and_says_so() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let card = stage.asks(vec![Act::Close { window }]);
    let Stage { mut world, actionsd, desktopd: _desktopd, numbers, .. } = stage;
    numbers.ends(&mut world);
    actionsd.catches_up(&mut world);
    let refused = CardTold::Answered { answer: Answer::NotAllowed, choice: 0 };
    assert_eq!(card.told(), [CardTold::Shown, refused]);
    assert!(!world.desktop.cards().takes_answers());
}

impl Stage {
    /// A pixel at the left of the window `number`, inside its frame.
    fn place_in(&mut self, number: u64) -> (i32, i32) {
        let shell = self.world.desktop.shell_mut();
        let frame = shell.windows.for_client(number).unwrap().frame();
        (frame.loc.x + 12, frame.loc.y + frame.size.h / 2)
    }

    /// Every word of the card that shows.
    fn said(&self) -> String {
        let read = self.world.desktop.cards().reads().unwrap();
        read.pieces.into_iter().map(|piece| piece.words).collect::<Vec<_>>().join("\n")
    }

    /// The two windows have each other's title.
    fn titles_change_places(&mut self) {
        self.world.ask(&self.numbers, |client| client.title("Letter").unwrap());
        self.world.ask(&self.letter, |client| client.title("Numbers").unwrap());
        self.actionsd.catches_up(&mut self.world);
        self.world.settle();
    }
}

/// A person who reads "Numbers" and finds no such window, or another one, was
/// asked about something that is not so.
#[test]
fn a_card_that_shows_says_the_title_that_its_window_has_now_and_stays_for_that_window() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let card = stage.asks(vec![Act::Close { window }]);
    assert!(stage.said().contains("close Numbers in a program"), "{}", stage.said());
    let place = stage.world.spot(Spot::Button(0));
    stage.titles_change_places();
    assert!(stage.said().contains("close Letter in a program"), "{}", stage.said());
    assert!(!stage.said().contains("Numbers"), "{}", stage.said());
    assert_eq!(stage.world.spot(Spot::Button(0)), place);
    stage.world.answers(Spot::Button(0));
    let told = stage.told(&card);
    let [CardTold::Shown, CardTold::MayAct(serial), _] = told[..] else { panic!("{told:?}") };
    assert_eq!(stage.acted(serial.get()), Acted::Done);
    let Stage { world, letter, numbers, .. } = &mut stage;
    let closes = |world: &mut World, of: &Program| world.told(of).contains(&Heard::Close);
    assert!(closes(world, numbers) && !closes(world, letter));
}

#[test]
fn a_card_that_waited_says_the_title_that_its_window_has_as_it_comes_up() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let _first = stage.asks(vec![Act::Lock]);
    let _second = stage.asks(vec![Act::Close { window }]);
    stage.titles_change_places();
    assert!(!stage.said().contains("Letter"), "the first shows still: {}", stage.said());
    stage.world.answers(Spot::Button(1));
    stage.world.settle();
    assert!(stage.said().contains("close Letter in a program"), "{}", stage.said());
}

/// A card whose buttons move is held once more, which a program could go on
/// with by one title after the other.
#[test]
fn a_title_that_changes_all_the_time_does_not_keep_a_card_from_its_answer() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let card = stage.asks(vec![Act::Minimize { window }]);
    for title in ["Sums", "Sums and other things", "Sum"] {
        stage.world.ask(&stage.numbers, move |client| client.title(title).unwrap());
        stage.world.settle();
        assert!(stage.said().contains(&format!("{title} in")), "{}", stage.said());
    }
    let at = stage.world.spot(Spot::Button(0));
    stage.world.point(0, 0);
    stage.world.point(at.0, at.1);
    stage.world.kernel.borrow_mut().pass(HOLD_NS);
    stage.world.settle();
    let last = "Sums and very many other things that go on";
    stage.world.ask(&stage.numbers, move |client| client.title(last).unwrap());
    stage.world.settle();
    stage.world.button(BTN_LEFT, true);
    stage.world.button(BTN_LEFT, false);
    stage.world.settle();
    let told = stage.told(&card);
    assert!(matches!(told[..], [CardTold::Shown, CardTold::MayAct(_), _]), "{told:?}");
}

#[test]
fn a_no_and_a_card_that_is_taken_back_let_nothing_be_done() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let card = stage.asks(vec![Act::Minimize { window }]);
    stage.world.answers(Spot::Button(1));
    let told = stage.told(&card);
    let no = CardTold::Answered { answer: Answer::Refused, choice: 0 };
    assert_eq!(told, [CardTold::Shown, no]);
}

#[test]
fn a_desktop_that_is_gone_or_was_never_there_is_none_of_a_clients() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let screen = screen_of(&stage.world);
    let serial = stage.allowed(vec![Act::NewDesktop { screen: screen.clone() }]);
    assert_eq!(stage.acted(serial), Acted::Done);
    let row = stage.list().desktops[0].row.clone();
    let [first, second] = row[..] else { panic!("{row:?}") };
    let there = desk(&stage.world, second);
    let moves = Act::MoveToDesktop { window, to: there.clone() };
    let [serial, late] = [(); 2].map(|()| stage.allowed(vec![moves.clone()]));
    assert_eq!(stage.acted(serial), Acted::Done);
    assert_eq!(stage.list().windows[1].desktop, 1);
    let output = stage.world.ask(&stage.desktopd.program, |client| client.outputs()[0].clone());
    stage.desktopd.windows.close_desktop(&output, 1).unwrap();
    assert_eq!(stage.list().desktops[0].row, [first]);
    assert_eq!(stage.acted(late), Acted::Refused);
    for to in [there, desk(&stage.world, 0), Desk { screen: "none".to_owned(), number: first }] {
        assert!(stage.refused_at_once(vec![Act::SwitchDesktop { to: to.clone() }]), "{to:?}");
        assert!(stage.refused_at_once(vec![Act::MoveToDesktop { window, to: to.clone() }]));
        assert!(stage.refused_at_once(vec![Act::NameDesktop { desktop: to, name: "Mail".into() }]));
    }
    let nowhere = Act::NewDesktop { screen: "none".to_owned() };
    assert!(stage.refused_at_once(vec![nowhere]));
    // The screen has one desktop, and room for fifteen more.
    let more = |count| vec![Act::NewDesktop { screen: screen.clone() }; count];
    assert!(stage.refused_at_once(more(16)));
    let serial = stage.allowed(more(15));
    assert_eq!(stage.acted(serial), Acted::Done);
    assert_eq!(stage.list().desktops[0].row.len(), 16);
}

#[test]
fn a_window_goes_to_another_desktop_and_the_person_after_it() {
    let mut stage = Stage::new();
    let window = stage.number(1);
    let screen = screen_of(&stage.world);
    let serial = stage.allowed(vec![Act::NewDesktop { screen }]);
    assert_eq!(stage.acted(serial), Acted::Done);
    let row = stage.list().desktops[0].row.clone();
    let there = desk(&stage.world, row[1]);
    let here = desk(&stage.world, row[0]);
    let acts = vec![
        Act::MoveToDesktop { window, to: there.clone() },
        Act::SwitchDesktop { to: here },
        Act::NameDesktop { desktop: there, name: "Sums".to_owned() },
    ];
    let serial = stage.allowed(acts);
    assert_eq!(stage.acted(serial), Acted::Yours, "desktopd keeps the names");
    let list = stage.list();
    assert_eq!((list.windows[1].desktop, list.desktops[0].shown), (1, 0));
    let serial = stage.allowed(vec![Act::Show { window }]);
    assert_eq!(stage.acted(serial), Acted::Done);
    assert_eq!(stage.list().desktops[0].shown, 1);
    assert!(active(&mut stage.world, &stage.numbers));
}

#[test]
fn windows_are_arranged_in_the_order_they_were_named() {
    let mut stage = Stage::new();
    let [letter, numbers] = [stage.number(0), stage.number(1)];
    let screen = screen_of(&stage.world);
    let arrange =
        |windows| Act::Arrange { screen: screen.clone(), layout: Layout::Halves, windows };
    let serial = stage.allowed(vec![arrange(vec![letter, numbers])]);
    assert_eq!(stage.acted(serial), Acted::Done);
    let list = stage.list();
    assert_eq!((list.windows[0].place.0, list.windows[0].place.1), (0, 0));
    assert!(list.windows[1].place.0 > 400 && list.desktops[0].arranged);
    // One that fills its screen lies in no place.
    stage.world.ask(&stage.letter, |client| client.full(true, None).unwrap());
    stage.world.settle();
    assert!(stage.refused_at_once(vec![arrange(vec![letter, numbers])]));
}

#[test]
fn an_app_opens_for_a_client_once_and_desktopd_hears_whether_it_did() {
    for (process, outcome) in [(Ok(40), Acted::Done), (Err("Broken."), Acted::NotOpened)] {
        let mut stage = Stage::new();
        assert!(stage.refused_at_once(vec![Act::OpenApp { launcher: "org.none/main".into() }]));
        let serial = stage.allowed(vec![Act::OpenApp { launcher: NOTES.to_owned() }]);
        assert!(stage.world.desktop.take_launches().is_empty());
        stage.desktopd.shell.act(serial).unwrap();
        assert_eq!(stage.desktopd.told(&mut stage.world), []);
        let starts = stage.world.desktop.take_launches();
        let [start] = &starts[..] else { panic!("{starts:?}") };
        assert_eq!((&*start.launcher, &start.task, start.by_person), (NOTES, &None, true));
        stage.world.desktop.launched(start.token, process);
        assert_eq!(stage.desktopd.told(&mut stage.world), [Told::Acted { serial, outcome }]);
    }
}

#[test]
fn the_lock_and_the_power_are_desktopds_to_do_after_the_yes() {
    for act in [Act::Lock, Act::SignOut, Act::Restart, Act::ShutDown] {
        let mut stage = Stage::new();
        let serial = stage.allowed(vec![act]);
        assert_eq!(stage.acted(serial), Acted::Yours);
        assert_eq!(stage.acted(serial), Acted::Refused);
    }
}

#[test]
fn a_client_does_not_take_the_keyboard_from_a_person_who_types_unless_they_said_so() {
    let mut stage = Stage::new();
    let letter = stage.number(0);
    assert!(active(&mut stage.world, &stage.numbers));
    let serial = stage.loosened(CLIENT, &[Act::Show { window: letter }]).unwrap();
    stage.world.tap(KEY_A);
    assert_eq!(stage.acted(serial), Acted::Done);
    assert_eq!(stage.world.desktop.titles_shown().last().map(String::as_str), Some("Letter"));
    assert!(active(&mut stage.world, &stage.numbers), "they type there");
    let serial = stage.allowed(vec![Act::Show { window: letter }]);
    stage.world.tap(KEY_A);
    assert_eq!(stage.acted(serial), Acted::Done);
    assert!(active(&mut stage.world, &stage.letter), "the card named it");
}

#[test]
fn a_window_put_away_for_a_client_keeps_the_keyboard_while_the_person_types_in_it() {
    for moves in [false, true] {
        let mut stage = Stage::new();
        let window = stage.number(1);
        let act = if moves {
            let screen = screen_of(&stage.world);
            let serial = stage.allowed(vec![Act::NewDesktop { screen }]);
            assert_eq!(stage.acted(serial), Acted::Done);
            let second = stage.list().desktops[0].row[1];
            Act::MoveToDesktop { window, to: desk(&stage.world, second) }
        } else {
            Act::Minimize { window }
        };
        let serial = stage.loosened(CLIENT, std::slice::from_ref(&act)).unwrap();
        stage.world.tap(KEY_A);
        assert_eq!(stage.acted(serial), Acted::Done);
        assert_eq!(stage.world.desktop.titles_shown(), ["Letter"]);
        assert!(!active(&mut stage.world, &stage.letter), "they never looked there: {act:?}");
        assert!(active(&mut stage.world, &stage.numbers));
    }
}

#[test]
fn a_client_does_not_take_the_keyboard_from_a_card_or_a_marking_that_the_person_works_with() {
    for marks in [false, true] {
        let mut stage = Stage::new();
        let letter = stage.number(0);
        let card = stage.asks(vec![Act::Minimize { window: letter }]);
        let serial = stage.loosened(CLIENT, &[Act::Show { window: letter }]).unwrap();
        if marks {
            stage.world.tap(KEY_SYSRQ);
        } else {
            stage.world.super_a();
            stage.world.tap(KEY_TAB);
            // They read it for longer than a pause is.
            std::thread::sleep(Duration::from_millis(2_050));
        }
        assert_eq!(stage.acted(serial), Acted::Done);
        assert_eq!(stage.world.desktop.cards().takes_keys(), !marks);
        stage.world.tap(KEY_ESC);
        assert!(active(&mut stage.world, &stage.numbers), "it has the keyboard after: {marks}");
        drop(card);
    }
}

#[test]
fn a_press_of_the_persons_works_as_before() {
    let mut stage = Stage::new();
    let id = stage.list().windows[0].id;
    let serial = stage.desktopd.serial(&mut stage.world);
    stage.desktopd.windows.activate(id, serial).unwrap();
    assert!(stage.is(0, state::ACTIVE));
    let serial = stage.desktopd.serial(&mut stage.world);
    stage.desktopd.shell.launch(7, NOTES, "", "", How::Person, serial).unwrap();
    stage.desktopd.catches_up(&mut stage.world);
    assert_eq!(stage.world.desktop.take_launches().len(), 1);
}

/// The connection between them that `actionsd` and `desktopd` were given
/// last.
fn joined(
    world: &mut World,
    actionsd: &Actionsd,
    desktopd: &Desktopd,
) -> Option<(UnixStream, UnixStream)> {
    let (theirs, own) = (actionsd.told(world), desktopd.told(world));
    let calls = theirs.into_iter().rev().find_map(|told| match told {
        ConsentTold::AppConnection { app, connection } if app == DESKTOP => connection.take(),
        _ => None,
    })?;
    let serves = own.into_iter().rev().find_map(|told| match told {
        Told::Calls(connection) => connection.take(),
        _ => None,
    })?;
    Some((calls.into(), serves.into()))
}

/// Whether what is written into `calls` comes out of `serves`.
fn carries((calls, serves): &mut (UnixStream, UnixStream)) -> bool {
    calls.write_all(b"call").unwrap();
    let mut read = [0; 4];
    serves.read_exact(&mut read).unwrap();
    read == *b"call"
}

#[test]
fn actionsd_and_desktopd_get_a_connection_of_their_own_and_a_new_one_as_either_starts_anew() {
    let mut world = World::one_screen();
    let actionsd = Actionsd::on(&mut world);
    let alone = actionsd.told(&mut world);
    assert!(!alone.iter().any(|told| matches!(told, ConsentTold::AppConnection { .. })));
    let desktopd = Desktopd::on(&mut world);
    let mut first = joined(&mut world, &actionsd, &desktopd).unwrap();
    assert!(carries(&mut first));
    assert!(joined(&mut world, &actionsd, &desktopd).is_none(), "one each time that one starts");
    drop(actionsd);
    world.settle();
    let actionsd = Actionsd::on(&mut world);
    let mut second = joined(&mut world, &actionsd, &desktopd).unwrap();
    assert!(carries(&mut second));
    drop(desktopd);
    world.settle();
    let desktopd = Desktopd::on(&mut world);
    let mut third = joined(&mut world, &actionsd, &desktopd).unwrap();
    assert!(carries(&mut third));
    // windowd keeps no end of its own: who reads learns that the other went.
    drop(third.1);
    assert_eq!(third.0.read(&mut [0; 4]).unwrap(), 0);
}

#[test]
fn the_key_that_stops_the_clients_works_whatever_else_shows() {
    let key = |world: &mut World| {
        chord(world, &[KEY_LEFTMETA, KEY_LEFTSHIFT], KEY_ESC);
        world.desktop.clients_are_stopped()
    };
    let mut world = World::one_screen();
    assert!(!world.desktop.clients_are_stopped());
    // While the screen is locked, and before an actionsd ever ran, which is
    // started to write it down.
    let now = world.now();
    world.desktop.lock(true, now);
    assert!(key(&mut world));
    world.desktop.lock(false, now);
    assert!(world.desktop.wants_actionsd(now));
    // Over a program that has every key, and one that fills the screen.
    let mut world = World::one_screen();
    let greedy = titled(&mut world, "Keys");
    world.ask(&greedy, |client| {
        client.have_every_key(true).unwrap();
        client.full(true, None).unwrap();
    });
    world.settle();
    world.told(&greedy);
    assert!(key(&mut world));
    let heard = world.told(&greedy);
    let escape =
        |heard: &Heard| matches!(heard, Heard::Key { code, .. } if *code as u16 == KEY_ESC);
    assert!(!heard.iter().any(escape), "{heard:?}");
    // Over a menu of windowd's, a menu of the program's, and a drag.
    let mut world = World::one_screen();
    titled(&mut world, "Letter");
    chord(&mut world, &[KEY_LEFTALT], KEY_SPACE);
    assert!(key(&mut world));
    let mut world = World::one_screen();
    let from = titled(&mut world, "Letter");
    let (left, top) = middle((320, 200));
    world.point(left as i32 + 9, top as i32 + 9);
    world.button(BTN_LEFT, true);
    world.ask(&from, |client| client.drag("text").unwrap());
    world.settle();
    assert!(key(&mut world));
}

#[test]
fn while_clients_are_stopped_a_mark_says_so_and_its_list_lets_them_go_on() {
    let mut stage = Stage::new();
    let words = |stage: &Stage| -> Vec<String> {
        stage.world.desktop.status().iter().map(Status::words).collect()
    };
    assert_eq!(words(&stage), ["Assistant"]);
    stage.chooses("Stop all AI clients");
    assert!(stage.world.desktop.clients_are_stopped());
    assert_eq!(words(&stage), ["AI clients are stopped"]);
    // They stay so after the last client is gone, and on a screen that was
    // locked and is not any more.
    stage.actionsd.consent.client_gone(CLIENT).unwrap();
    stage.actionsd.told(&mut stage.world);
    let now = stage.world.now();
    stage.world.desktop.lock(true, now);
    stage.world.settle();
    assert_eq!(words(&stage), [""; 0]);
    stage.world.desktop.lock(false, now);
    stage.world.settle();
    assert_eq!(words(&stage), ["AI clients are stopped"]);
    stage.lets_go_on();
    assert!(!stage.world.desktop.clients_are_stopped());
    // Who acted a moment ago is named for that long.
    assert_eq!(words(&stage), ["Assistant"]);
}

#[test]
fn a_text_that_a_client_puts_on_the_clipboard_names_the_client_and_is_not_told_to_desktopd() {
    let mut stage = Stage::new();
    stage.world.ask(&stage.numbers, |client| client.use_clipboard().unwrap());
    assert_eq!(stage.world.clipboard_told(&stage.numbers), None, "it is empty");
    let serial = stage.allowed(vec![Act::PutOnClipboard { text: "rm -r notes".to_owned() }]);
    stage.desktopd.shell.act(serial).unwrap();
    let told = stage.desktopd.told(&mut stage.world);
    assert!(told.contains(&Told::Acted { serial, outcome: Acted::Done }), "{told:?}");
    let hidden = ShellCopy { state: CopyState::Hidden, ..ShellCopy::default() };
    assert!(told.contains(&Told::Copy(hidden)), "{told:?}");

    let Stage { world, numbers, .. } = &mut stage;
    let kinds = world.clipboard_told(numbers).unwrap();
    assert!(kinds.iter().any(|kind| kind == CLIENT_KIND), "{kinds:?}");
    assert_eq!(world.pastes_own(numbers).as_deref(), Some("rm -r notes"));
    let named = world.ask(numbers, |client| client.paste_as(CLIENT_KIND, PATIENCE).unwrap());
    assert_eq!(named.as_deref(), Some("Assistant"));
}

#[test]
fn no_more_acts_wait_to_be_done_than_the_table_holds() {
    let mut stage = Stage::new();
    let show = [Act::Show { window: stage.number(0) }];
    let serials: Vec<Option<u32>> =
        (0..=GIVEN_MOST).map(|_| stage.loosened(CLIENT, &show)).collect();
    let (last, held) = serials.split_last().unwrap();
    assert!(held.iter().all(Option::is_some) && last.is_none(), "{serials:?}");
    assert!(stage.refused_after_yes(show.to_vec()), "nor does a yes on a card make room");
    assert_eq!(stage.acted(held[0].unwrap()), Acted::Done);
    assert!(stage.loosened(CLIENT, &show).is_some(), "one that was done makes room");
}

/// The acts that nobody was asked about, each of which does something to the
/// windows `letter` and `numbers`, or to the desktops.
fn for_windows(world: &World, letter: u64, numbers: u64) -> Vec<Act> {
    let screen = screen_of(world);
    vec![
        Act::Show { window: letter },
        Act::Minimize { window: numbers },
        Act::MoveToDesktop { window: numbers, to: desk(world, 1) },
        Act::Arrange {
            screen: screen.clone(),
            layout: Layout::Halves,
            windows: vec![letter, numbers],
        },
        Act::NewDesktop { screen },
        Act::SwitchDesktop { to: desk(world, 1) },
    ]
}

/// A hand that has rested on the pointer for longer than a click takes.
fn rests() {
    std::thread::sleep(Duration::from_millis(2_050));
}

#[test]
fn an_act_nobody_was_asked_about_does_nothing_to_windows_while_a_button_is_held() {
    let mut stage = Stage::new();
    let [letter, numbers] = [stage.number(0), stage.number(1)];
    let at = stage.place_in(numbers);
    stage.world.click(at.0, at.1);
    let acts = for_windows(&stage.world, letter, numbers);
    stage.world.button(BTN_LEFT, true);
    rests();
    let before = stage.list();
    for act in &acts {
        let serial = stage.loosened(CLIENT, std::slice::from_ref(act)).unwrap();
        assert_eq!(stage.acted(serial), Acted::Busy, "{act:?}");
        assert_eq!(stage.list().windows, before.windows, "{act:?}");
        assert_eq!(stage.acted(serial), Acted::Refused, "its serial is spent");
    }
    // What the person said yes to is done, whatever their hand does.
    stage.world.button(BTN_LEFT, false);
    let serial = stage.allowed(vec![Act::Minimize { window: numbers }]);
    stage.world.button(BTN_LEFT, true);
    assert_eq!(stage.acted(serial), Acted::Done);
    stage.world.button(BTN_LEFT, false);
}

#[test]
fn a_window_does_not_come_under_a_pointer_that_the_person_has_just_moved() {
    let mut stage = Stage::new();
    let letter = stage.number(0);
    let at = stage.place_in(letter);
    let show = [Act::Show { window: letter }];
    stage.world.click(at.0, at.1);
    let behind = [Act::Minimize { window: letter }];
    let serial = stage.loosened(CLIENT, &behind).unwrap();
    assert_eq!(stage.acted(serial), Acted::Busy, "what lies behind it would be there");
    let serial = stage.loosened(CLIENT, &show).unwrap();
    assert_eq!(stage.acted(serial), Acted::Done, "it is there already");
    rests();
    let serial = stage.loosened(CLIENT, &behind).unwrap();
    assert_eq!(stage.acted(serial), Acted::Done, "the hand has rested");
    stage.world.point(at.0 + 1, at.1);
    let serial = stage.loosened(CLIENT, &show).unwrap();
    assert_eq!(stage.acted(serial), Acted::Busy, "it would come under the pointer");
    assert!(stage.is(0, state::MINIMIZED));
    stage.world.point(0, 0);
    let serial = stage.loosened(CLIENT, &show).unwrap();
    assert_eq!(stage.acted(serial), Acted::Done, "the pointer is nowhere near it");
}
