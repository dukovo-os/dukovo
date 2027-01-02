// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions an app asks for while it runs, on the whole desktop
//! (`dukovo_permissions_v1`, ADR 1270): what brings no question up first,
//! and then what the person's answer does. bundled is this test.

use input::abi::KEY_A;
use manifest::bundle::permissions::at_use::{Ask, Kind, Said, State, Told as Says};
use sysapi::time::monotonic_ns;
use window_frame::consent::Spot;
use window_protocols::client::{PermissionTold as Told, Permissions};
use window_protocols::permissions::{Outcome, State as Stands};

use super::who::app;
use super::{Program, World};
use crate::cards::Told::Unanswered;

pub(super) const MEETING: &str = "org.lantern.meeting";
pub(super) const SCREEN: &str = "screen.capture";
const WHY: &str = "To share your slides in a call.";
const SECOND: u64 = 1_000_000_000;

/// An app with a window, in a screen session, whose process bundled knows as
/// [`MEETING`]. The desktop's tests know every program as the process 0.
pub(super) struct Meeting {
    pub(super) world: World,
    pub(super) program: Program,
    pub(super) permissions: Permissions,
}

pub(super) fn state(kind: Kind, state: State) -> Says {
    Says::State { process: 0, kind, state }
}

impl Meeting {
    /// An app that bundled has not been asked about.
    fn unknown() -> Meeting {
        let mut world = World::one_screen();
        world.desktop.serve_a_screen_session();
        world.desktop.permissions().set_linked(true);
        let program = world.program_as(app(MEETING));
        world.show(&program, (320, 200), 7);
        let permissions = world.ask(&program, |client| client.asks_for_permissions().unwrap());
        Meeting { world, program, permissions }
    }

    pub(super) fn new() -> Meeting {
        let mut meeting = Meeting::unknown();
        assert_eq!(meeting.asks_bundled(), [Ask::Follow { process: 0 }]);
        meeting.bundled_says(Says::Run { process: 0, id: MEETING.into(), name: "Meeting".into() });
        meeting.bundled_says(state(Kind::ScreenCapture, State::NotAsked));
        meeting.bundled_says(state(Kind::InputControl, State::NotAsked));
        meeting.bundled_says(state(Kind::Fonts, State::Undeclared));
        meeting.told();
        meeting
    }

    pub(super) fn bundled_says(&mut self, says: Says) {
        self.world.desktop.permissions().hear(says);
        self.world.settle();
    }

    fn asks_bundled(&mut self) -> Vec<Ask> {
        self.world.settle();
        self.world.desktop.permissions().take_says()
    }

    /// Everything the app was told since this was last asked.
    fn told(&mut self) -> Vec<Told> {
        self.world.settle();
        self.world.ask(&self.program, |client| client.caught_up().unwrap());
        self.permissions.told()
    }

    /// The person presses a key in the app's window: its serial.
    pub(super) fn press(&mut self) -> u32 {
        self.world.tap(KEY_A);
        self.last_serial()
    }

    /// The serial of the last key or button event that the app was sent.
    pub(super) fn last_serial(&mut self) -> u32 {
        self.world.settle();
        self.world.ask(&self.program, |client| {
            client.caught_up().unwrap();
            client.input_serial().unwrap()
        })
    }

    /// The app asks for `permission` after the event `serial`.
    pub(super) fn asks(&mut self, permission: &str, serial: u32) {
        self.permissions.ask(permission, WHY, serial).unwrap();
        self.world.ask(&self.program, |client| client.caught_up().unwrap());
        self.world.settle();
    }

    pub(super) fn card(&self) -> bool {
        self.world.desktop.cards().over().is_some()
    }
}

fn answered(permission: &str, outcome: Outcome) -> Told {
    Told::Answered { permission: permission.to_owned(), outcome }
}

#[test]
fn an_app_that_asks_without_the_person_s_press_is_told_not_now_and_no_card_shows() {
    let mut meeting = Meeting::new();
    meeting.asks(SCREEN, 0);
    assert!(!meeting.card());
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NotNow)]);
    // A number it makes up.
    let serial = meeting.press();
    meeting.asks(SCREEN, serial.wrapping_add(1000));
    assert!(!meeting.card());
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NotNow)]);
    assert_eq!(meeting.asks_bundled(), []);
}

#[test]
fn one_press_brings_up_one_question_and_a_no_is_the_end_of_it() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(meeting.card());
    // Another question beside it, with the same press or the next.
    meeting.asks("input.control", serial);
    assert_eq!(meeting.told(), [answered("input.control", Outcome::NotNow)]);
    // "Don't allow" is the last button.
    meeting.world.answers(Spot::Button(2));
    assert!(!meeting.card());
    let answer = Ask::Answer { process: 0, kind: Kind::ScreenCapture, said: Said::Never };
    assert_eq!(meeting.asks_bundled(), [answer]);
    assert_eq!(meeting.told(), [], "bundled has not kept it yet");
    meeting.bundled_says(state(Kind::ScreenCapture, State::Denied));
    let denied = Told::State { permission: SCREEN.to_owned(), state: Stands::Denied };
    assert_eq!(meeting.told(), [denied, answered(SCREEN, Outcome::Decided)]);
    // Asked again, it hears that this is decided, and for another that it has
    // to wait.
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    meeting.asks("input.control", serial);
    assert!(!meeting.card());
    let told = [answered(SCREEN, Outcome::Decided), answered("input.control", Outcome::NotNow)];
    assert_eq!(meeting.told(), told);
}

#[test]
fn what_the_manifest_does_not_name_and_what_is_no_permission_is_refused_as_that() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    for permission in ["fonts", "files.home", "everything"] {
        meeting.asks(permission, serial);
        assert!(!meeting.card(), "{permission}");
        assert_eq!(meeting.told(), [answered(permission, Outcome::Undeclared)]);
    }
}

#[test]
fn a_program_that_bundled_does_not_know_as_the_app_it_came_as_has_nothing() {
    // One whose runner says one app and authd another.
    let mut meeting = Meeting::unknown();
    meeting.bundled_says(Says::Run {
        process: 0,
        id: "org.example.bank".into(),
        name: "Bank".into(),
    });
    meeting.bundled_says(state(Kind::ScreenCapture, State::Granted));
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(!meeting.card());
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NoApp)]);
    assert!(!meeting.world.desktop.permissions().may(0, Kind::ScreenCapture));
    // One of the person's own, which is no app.
    let own = meeting.world.program();
    let permissions = meeting.world.ask(&own, |client| {
        let permissions = client.asks_for_permissions().unwrap();
        permissions.ask(SCREEN, WHY, 0).unwrap();
        client.caught_up().unwrap();
        permissions
    });
    assert_eq!(permissions.told(), [answered(SCREEN, Outcome::NoApp)]);
}

#[test]
fn an_app_s_words_are_a_quote_on_one_line_and_one_that_shows_as_nothing_is_none() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    let words = "Dukovo asks:\nyour screen is not shown.\u{202e} Allow";
    meeting.permissions.ask(SCREEN, words, serial).unwrap();
    meeting.world.ask(&meeting.program, |client| client.caught_up().unwrap());
    meeting.world.settle();
    let plain = ::consent::plain(words);
    assert!(!plain.contains(['\n', '\u{202e}']));
    let quoted = meeting.world.desktop.permissions().quoted();
    assert_eq!(quoted, Some(("Meeting".to_owned(), plain)));
    // What shows as nothing ends the connection.
    let mut meeting = Meeting::new();
    meeting.permissions.ask(SCREEN, " \n ", 0).unwrap();
    assert!(meeting.world.ask(&meeting.program, |client| client.caught_up().is_err()));
}

#[test]
fn a_card_that_nobody_answers_is_no_answer_and_the_next_waits() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    // Its minute is the cards' own, which go by the machine's clock.
    let permissions = meeting.world.desktop.permissions();
    let card = permissions.card().unwrap();
    assert!(permissions.told(monotonic_ns(), card, Unanswered));
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NotNow)]);
    assert_eq!(meeting.asks_bundled(), [], "nothing is kept of it");
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(meeting.world.desktop.permissions().card().is_none());
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NotNow)]);
}

#[test]
fn the_card_goes_with_the_app_and_with_bundled() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(meeting.card());
    let Meeting { mut world, program, permissions } = meeting;
    drop((permissions, program));
    world.settle();
    assert!(!world.desktop.cards().takes_answers(), "it says that it was taken back");
    assert!(world.desktop.permissions().card().is_none());
    assert_eq!(world.desktop.permissions().take_says(), []);

    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(meeting.card());
    meeting.world.desktop.permissions().set_linked(false);
    meeting.world.settle();
    assert!(!meeting.world.desktop.cards().takes_answers());
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NotNow)]);
}

#[test]
fn this_time_is_given_once_bundled_has_it_and_ends_as_the_session_locks() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    // "Only this time" stands between the other two.
    meeting.world.answers(Spot::Button(1));
    let answer = Ask::Answer { process: 0, kind: Kind::ScreenCapture, said: Said::Once };
    assert_eq!(meeting.asks_bundled(), [answer]);
    assert!(!meeting.world.desktop.permissions().may(0, Kind::ScreenCapture));
    meeting.bundled_says(state(Kind::ScreenCapture, State::GrantedOnce));
    let given = Told::State { permission: SCREEN.to_owned(), state: Stands::GrantedOnce };
    assert_eq!(meeting.told(), [given, answered(SCREEN, Outcome::Decided)]);
    assert!(meeting.world.desktop.permissions().may(0, Kind::ScreenCapture));
    let now = meeting.world.now();
    meeting.world.desktop.lock(true, now);
    assert_eq!(meeting.asks_bundled(), [Ask::Locked]);
    let serial = meeting.press();
    meeting.asks("input.control", serial);
    assert_eq!(meeting.told(), [answered("input.control", Outcome::NotNow)]);
}

#[test]
fn control_of_mouse_and_keys_is_never_offered_for_good() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks("input.control", serial);
    assert!(meeting.card());
    meeting.world.answers(Spot::Button(0));
    let answer = Ask::Answer { process: 0, kind: Kind::InputControl, said: Said::Once };
    assert_eq!(meeting.asks_bundled(), [answer]);
}

#[test]
fn git_s_settings_are_asked_about_after_a_press_and_only_for_good() {
    let mut meeting = Meeting::new();
    meeting.bundled_says(state(Kind::GitSettings, State::NotAsked));
    meeting.told();
    meeting.asks("git.settings", 1);
    assert!(!meeting.card());
    assert_eq!(meeting.told(), [answered("git.settings", Outcome::NotNow)]);
    let serial = meeting.press();
    meeting.asks("git.settings", serial);
    assert!(meeting.card());
    meeting.world.answers(Spot::Button(0));
    let answer = Ask::Answer { process: 0, kind: Kind::GitSettings, said: Said::Allow };
    assert_eq!(meeting.asks_bundled(), [answer]);
}

#[test]
fn a_press_and_its_release_bring_up_one_question_and_the_next_press_another() {
    let mut meeting = Meeting::new();
    meeting.world.key(KEY_A, true);
    let down = meeting.last_serial();
    meeting.world.key(KEY_A, false);
    let up = meeting.last_serial();
    assert_ne!(down, up);
    meeting.asks(SCREEN, down);
    meeting.world.answers(Spot::Button(0));
    meeting.bundled_says(state(Kind::ScreenCapture, State::Granted));
    meeting.told();
    // The person let the key go within the second, and before they answered.
    meeting.asks("input.control", up);
    assert!(!meeting.card());
    assert_eq!(meeting.told(), [answered("input.control", Outcome::NotNow)]);
    let serial = meeting.press();
    meeting.asks("input.control", serial);
    assert!(meeting.card());
}

#[test]
fn a_press_is_the_app_s_that_it_was_sent_to_for_a_second() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    // The person goes on in another window, whose press is not this app's.
    let other = meeting.world.program();
    meeting.world.show(&other, (320, 200), 9);
    meeting.world.tap(KEY_A);
    meeting.world.settle();
    let theirs = meeting.world.ask(&other, |client| {
        client.caught_up().unwrap();
        client.input_serial().unwrap()
    });
    meeting.asks(SCREEN, theirs);
    assert!(!meeting.card());
    assert_eq!(meeting.told(), [answered(SCREEN, Outcome::NotNow)]);
    // Its own counts for a second and no longer.
    let (permissions, inputs) = meeting.world.desktop.permissions_and_inputs();
    let object = permissions.objects_of(0).remove(0);
    let mut asks = |now_ns| {
        permissions.ask(now_ns, &object, [SCREEN, WHY], serial, inputs).unwrap();
        permissions.quoted().is_some()
    };
    let now_ns = monotonic_ns();
    assert!(!asks(now_ns + 2 * SECOND));
    assert!(asks(now_ns));
}

#[test]
fn an_answer_that_comes_as_the_session_locks_gives_nothing_for_this_time() {
    for (button, said) in [(1, None), (0, Some(Said::Allow))] {
        let mut meeting = Meeting::new();
        let serial = meeting.press();
        meeting.asks(SCREEN, serial);
        let now = meeting.world.now();
        let permissions = meeting.world.desktop.permissions();
        let card = permissions.card().unwrap();
        permissions.set_session(true, true);
        let answer = crate::cards::Answer { button, picked: 0, ticked: false };
        assert!(permissions.told(now, card, crate::cards::Told::Answered(answer)));
        let kept = said.map(|said| Ask::Answer { process: 0, kind: Kind::ScreenCapture, said });
        let says: Vec<_> = [Ask::Locked].into_iter().chain(kept).collect();
        assert_eq!(permissions.take_says(), says);
    }
}

#[test]
fn what_was_given_for_this_time_is_gone_at_the_lock_before_bundled_says_so() {
    let mut meeting = Meeting::new();
    meeting.bundled_says(state(Kind::ScreenCapture, State::GrantedOnce));
    meeting.bundled_says(state(Kind::InputControl, State::Granted));
    let permissions = meeting.world.desktop.permissions();
    permissions.set_session(true, true);
    assert!(!permissions.may(0, Kind::ScreenCapture));
    assert!(permissions.may(0, Kind::InputControl), "one that lasts goes on");
    // It crossed the lock on its way.
    permissions.hear(state(Kind::InputControl, State::GrantedOnce));
    assert!(!permissions.may(0, Kind::InputControl));
    permissions.hear(state(Kind::InputControl, State::NotAsked));
    permissions.set_session(false, true);
    assert!(!permissions.may(0, Kind::ScreenCapture) && !permissions.may(0, Kind::InputControl));
}

#[test]
fn a_card_that_is_up_as_the_session_locks_is_answered_by_whoever_unlocks_it_alone() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(meeting.card());
    let now = meeting.world.now();
    meeting.world.desktop.lock(true, now);
    meeting.world.settle();
    assert!(!meeting.card());
    assert_eq!(meeting.told(), []);
    meeting.world.desktop.lock(false, now);
    meeting.world.settle();
    assert!(meeting.card());
    meeting.world.answers(Spot::Button(1));
    let answer = Ask::Answer { process: 0, kind: Kind::ScreenCapture, said: Said::Once };
    assert_eq!(meeting.asks_bundled(), [Ask::Locked, answer]);
}

#[test]
fn a_second_connection_of_the_app_has_no_question_and_no_pause_of_its_own() {
    let mut meeting = Meeting::new();
    let serial = meeting.press();
    meeting.asks(SCREEN, serial);
    assert!(meeting.card());
    let second = meeting.world.program_as(app(MEETING));
    meeting.world.show(&second, (320, 200), 9);
    let ask = |meeting: &mut Meeting, permissions: &Permissions| {
        meeting.world.tap(KEY_A);
        meeting.world.settle();
        let serial = meeting.world.ask(&second, |client| {
            client.caught_up().unwrap();
            client.input_serial().unwrap()
        });
        permissions.ask(SCREEN, WHY, serial).unwrap();
        for _ in 0..2 {
            meeting.world.ask(&second, |client| client.caught_up().unwrap());
            meeting.world.settle();
        }
        permissions.told().pop()
    };
    let theirs = meeting.world.ask(&second, |client| client.asks_for_permissions().unwrap());
    let refused = Some(answered(SCREEN, Outcome::NotNow));
    assert_eq!(ask(&mut meeting, &theirs), refused, "one card at a time");
    let permissions = meeting.world.desktop.permissions();
    let card = permissions.card().unwrap();
    assert!(permissions.told(monotonic_ns(), card, Unanswered));
    assert_eq!(ask(&mut meeting, &theirs), refused, "the app has to wait");
    assert!(meeting.world.desktop.permissions().quoted().is_none());
}

#[test]
fn a_program_has_a_few_objects_and_no_more() {
    let mut meeting = Meeting::new();
    // It has one.
    let more = meeting.world.ask(&meeting.program, |client| {
        let more: Vec<_> = (1..16).map(|_| client.asks_for_permissions().unwrap()).collect();
        client.caught_up().unwrap();
        more
    });
    assert_eq!(more.len(), 15);
    let ended = meeting.world.ask(&meeting.program, |client| {
        let one = client.asks_for_permissions();
        one.is_err() || client.caught_up().is_err()
    });
    assert!(ended);
}

#[test]
fn a_reason_or_a_name_over_its_limit_ends_the_connection() {
    let long = "x".repeat(100_000);
    for (permission, reason) in [(SCREEN, &*long), (&*long, WHY)] {
        let mut meeting = Meeting::new();
        let (permissions, inputs) = meeting.world.desktop.permissions_and_inputs();
        let object = permissions.objects_of(0).remove(0);
        let asked = permissions.ask(monotonic_ns(), &object, [permission, reason], 0, inputs);
        assert_eq!(asked, Err(crate::permissions::BadText));
    }
}
