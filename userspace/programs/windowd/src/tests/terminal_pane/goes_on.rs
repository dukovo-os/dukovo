// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What goes on beside a Terminal: other panes and windows, a place that goes
//! and comes, and one that the person took elsewhere.

use std::fs::File;
use std::os::fd::AsFd;

use input::abi::{KEY_A, KEY_GRAVE, KEY_LEFTCTRL};
use manifest::bundle::permissions::at_use::State as Stands;
use window_protocols::client::{PaneTerminalTold, PaneTold, TerminalPane};
use window_protocols::terminal_pane::{Answer, PANES_MOST, State};
use window_test::{Client, Open, Surface};

use super::{APP, APP_SEED, PLACE, SECOND, Stage, TERMINAL, Terminal};
use crate::clients::Kind;
use crate::tests::permissions::MEETING;
use crate::tests::typed::program;
use crate::tests::who::app;

/// A place in which nothing shows.
const NONE: [i32; 4] = [0, 0, 0, 0];

impl Stage {
    /// Another pane of the app's window.
    fn another(&mut self) -> TerminalPane {
        let meeting = &mut self.meeting;
        meeting.world.ask(&meeting.program, |client| {
            client.has_terminals().unwrap().pane(&client.window_surface().unwrap()).unwrap()
        })
    }

    /// The person presses a key in the app, which opens a Terminal in `pane`:
    /// it runs as `process` and shows.
    fn opens_in(&mut self, pane: &TerminalPane, process: u64) -> Terminal {
        let serial = self.meeting.press();
        pane.open("/", File::open("/").unwrap().as_fd(), serial).unwrap();
        self.told();
        let start = self.starts().remove(0);
        let terminal = self.starts_as_process(start, process);
        self.shows(&terminal);
        self.told();
        terminal
    }

    /// The person gives the window that came last a frame of its own.
    fn takes_out(&mut self) {
        let shell = self.meeting.world.desktop.shell_mut();
        let window = shell.windows.all().last().cloned().unwrap();
        shell.windows.take_from_pane(&window);
        shell.changed.windows = true;
    }
}

/// What `pane` was told of its state since this was last asked.
fn states(pane: &TerminalPane) -> Vec<State> {
    let state = |told| match told {
        PaneTold::State(state) => Some(state),
        _ => None,
    };
    pane.told().into_iter().filter_map(state).collect()
}

#[test]
fn a_pane_that_has_a_terminal_keeps_it() {
    let (mut stage, _terminal) = Stage::opened();
    let serial = stage.meeting.press();
    assert_eq!(stage.opens(serial), [PaneTold::State(State::Shown)]);
    assert!(stage.starts().is_empty());
}

#[test]
fn of_two_panes_of_a_window_the_one_whose_place_was_named_last_shows() {
    let (mut stage, _first) = Stage::opened();
    let other = stage.another();
    let _second = stage.opens_in(&other, TERMINAL + 1);
    other.told();
    let names = |stage: &mut Stage, [x, y, width, height]: [i32; 4]| {
        other.place(x, y, width, height).unwrap();
        let meeting = &mut stage.meeting;
        meeting.world.ask(&meeting.program, |client| client.show(APP, APP_SEED).unwrap());
    };
    names(&mut stage, PLACE);
    assert_eq!(stage.told(), [PaneTold::State(State::PutAway)]);
    assert_eq!(states(&other), [State::Shown]);
    stage.names(PLACE);
    assert_eq!(stage.told(), [PaneTold::State(State::Shown)]);
    assert_eq!(states(&other), [State::PutAway]);
    // One that has no place takes none from the other.
    names(&mut stage, NONE);
    assert_eq!(stage.told(), []);
}

#[test]
fn a_place_is_in_the_window_that_its_pane_is_of() {
    let (mut stage, _terminal) = Stage::opened();
    let world = &mut stage.meeting.world;
    let second = world.program_as(app(MEETING));
    world.show(&second, (500, 400), 60);
    let pane = world.ask(&second, |client| {
        client.has_terminals().unwrap().pane(&client.window_surface().unwrap()).unwrap()
    });
    pane.place(10, 10, 330, 130).unwrap();
    world.ask(&second, |client| client.show((500, 400), 60).unwrap());
    assert_eq!(stage.told(), []);
    let windows = &stage.meeting.world.desktop.shell().windows;
    let all: Vec<_> = windows.all().collect();
    assert_eq!(windows.parent(all[1]), Some(all[0]));
    let size = windows.framed(all[1]).unwrap().frame().size;
    assert_eq!((size.w, size.h), (PLACE[2], PLACE[3]));
}

#[test]
fn an_app_has_the_most_terminals_over_all_its_connections_and_another_app_none_of_them() {
    let (mut stage, _first) = Stage::opened();
    let mut kept = Vec::new();
    for number in 1..PANES_MOST - 1 {
        let pane = stage.another();
        let terminal = stage.opens_in(&pane, TERMINAL + number as u64);
        kept.push((pane, terminal));
    }
    // Two more connections of the app and one of another, each with its window
    // in front.
    for (id, starts) in [(MEETING, 1), (MEETING, 0), ("org.example.draw", 1)] {
        let world = &mut stage.meeting.world;
        let other = world.program_as(app(id));
        world.show(&other, (400, 300), 60);
        let pane = world.ask(&other, |client| {
            client.has_terminals().unwrap().pane(&client.window_surface().unwrap()).unwrap()
        });
        world.tap(KEY_A);
        world.settle();
        let serial = world.ask(&other, |client| {
            client.caught_up().unwrap();
            client.input_serial().unwrap()
        });
        pane.open("/", File::open("/").unwrap().as_fd(), serial).unwrap();
        world.ask(&other, |client| client.caught_up().unwrap());
        let mut started = stage.starts();
        assert_eq!(started.len(), starts, "{id}");
        if let Some(start) = started.pop() {
            let terminal = stage.starts_as_process(start, TERMINAL + 100);
            stage.shows(&terminal);
            kept.push((pane, terminal));
        }
    }
}

#[test]
fn no_terminal_opens_in_a_window_that_does_not_show() {
    let mut stage = Stage::that(Stands::Granted);
    let serial = stage.meeting.press();
    let meeting = &mut stage.meeting;
    meeting.world.ask(&meeting.program, |client| client.minimize().unwrap());
    meeting.world.settle();
    assert_eq!(stage.opens(serial), [PaneTold::State(State::NotNow)]);
}

#[test]
fn one_without_a_place_is_put_away_and_takes_neither_the_keys_nor_a_line() {
    let mut stage = Stage::that(Stands::Granted);
    stage.names(NONE);
    stage.meeting.world.chord(KEY_LEFTCTRL, KEY_GRAVE);
    let serial = stage.meeting.last_serial();
    stage.opens(serial);
    let start = stage.starts().remove(0);
    let terminal = stage.starts_as(start);
    stage.shows(&terminal);
    assert_eq!(stage.told(), [PaneTold::State(State::PutAway)]);
    assert_eq!(stage.keys(&terminal), [Some(Surface::Window), None]);
    let serial = stage.meeting.press();
    stage.pane.line(1, "git status", serial).unwrap();
    assert_eq!(stage.told(), [PaneTold::Answer(1, Answer::NotNow)]);
    stage.names(PLACE);
    assert_eq!(stage.told(), [PaneTold::State(State::Shown)]);
    assert_eq!(stage.keys(&terminal), [Some(Surface::Window), None]);
}

#[test]
fn who_opens_it_by_the_key_and_goes_to_another_window_stays_there() {
    let mut stage = Stage::that(Stands::Granted);
    stage.meeting.world.chord(KEY_LEFTCTRL, KEY_GRAVE);
    let serial = stage.meeting.last_serial();
    stage.opens(serial);
    let start = stage.starts().remove(0);
    let terminal = stage.starts_as(start);
    let other = stage.meeting.world.program();
    stage.meeting.world.show(&other, (200, 100), 9);
    stage.shows(&terminal);
    assert_eq!(stage.keys(&terminal), [None, None]);
}

#[test]
fn an_app_s_place_does_not_bring_back_what_has_a_frame_of_its_own() {
    let (mut stage, terminal) = Stage::opened();
    stage.takes_out();
    assert_eq!(stage.told(), [PaneTold::State(State::OwnWindow)]);
    stage.names([80, 200, 440, 200]);
    assert_eq!(stage.told(), []);
    assert_eq!(stage.windows(), (2, true));
    // Nor is the app told what ends there.
    terminal.pane.command_ended().unwrap();
    stage.terminal_told(&terminal);
    stage.pass(2 * SECOND);
    assert_eq!(stage.told(), []);
}

#[test]
fn the_app_hears_once_that_the_person_closed_it() {
    let (mut stage, _terminal) = Stage::opened();
    let shell = stage.meeting.world.desktop.shell_mut();
    let window = shell.windows.all().last().cloned().unwrap();
    shell.close_frame(&window);
    assert_eq!(stage.told(), [PaneTold::ClosedByPerson, PaneTold::State(State::PutAway)]);
    stage.names([80, 200, 440, 200]);
    assert_eq!(stage.told(), []);
}

#[test]
fn a_window_that_comes_as_the_app_goes_shows_after_the_terminal_had_its_say() {
    let mut stage = Stage::that(Stands::Granted);
    let serial = stage.meeting.press();
    stage.opens(serial);
    let start = stage.starts().remove(0);
    let terminal = stage.starts_as(start);
    let meeting = &mut stage.meeting;
    meeting.world.ask(&meeting.program, |client| client.close_window().unwrap());
    meeting.world.settle();
    stage.shows(&terminal);
    assert_eq!(stage.windows(), (1, false));
    stage.pass(2 * SECOND);
    assert_eq!(stage.windows(), (1, true));
}

#[test]
fn who_went_to_another_window_keeps_the_keys_as_the_terminal_gets_a_frame() {
    let (mut stage, terminal) = Stage::opened();
    stage.meeting.world.chord(KEY_LEFTCTRL, KEY_GRAVE);
    assert_eq!(stage.keys(&terminal), [None, Some(Surface::Window)]);
    stage.names(NONE);
    assert_eq!(stage.keys(&terminal), [None, None]);
    let other = stage.meeting.world.program();
    stage.meeting.world.show(&other, (200, 100), 9);
    let meeting = &mut stage.meeting;
    meeting.world.ask(&meeting.program, |client| client.close_window().unwrap());
    stage.pass(2 * SECOND);
    assert_eq!(stage.windows().0, 2);
    let world = &mut stage.meeting.world;
    assert_eq!(world.ask(&other, Client::keyboard_on).unwrap(), Some(Surface::Window));
    assert_eq!(world.ask(&terminal.program, Client::keyboard_on).unwrap(), None);
}

#[test]
fn a_line_under_way_is_answered_and_no_command_ended_when_the_terminal_ends() {
    let (mut stage, terminal) = Stage::opened();
    for _ in 0..2 {
        terminal.pane.command_ended().unwrap();
        stage.terminal_told(&terminal);
    }
    assert_eq!(stage.told(), [PaneTold::CommandEnded]);
    let serial = stage.meeting.press();
    stage.pane.line(3, "git status", serial).unwrap();
    assert_eq!(stage.told(), []);
    drop(terminal);
    let told = [PaneTold::Answer(3, Answer::NotNow), PaneTold::State(State::Closed)];
    assert_eq!(stage.told(), told);
    stage.pass(2 * SECOND);
    assert_eq!(stage.told(), []);
}

#[test]
fn a_terminal_that_answers_a_line_it_was_not_given_ends() {
    let (mut stage, terminal) = Stage::opened();
    let serial = stage.meeting.press();
    stage.pane.line(1, "git status", serial).unwrap();
    assert_eq!(stage.told(), []);
    let told = stage.terminal_told(&terminal);
    let Some(PaneTerminalTold::Lay { number, .. }) = told.last() else { panic!("{told:?}") };
    terminal.pane.laid(number + 1, Answer::There).unwrap();
    let world = &mut stage.meeting.world;
    assert!(world.ask(&terminal.program, |client| client.caught_up().is_err()));
}

#[test]
fn a_terminal_names_one_window_and_that_before_it_shows() {
    for shows_first in [false, true] {
        let mut stage = Stage::that(Stands::Granted);
        let serial = stage.meeting.press();
        stage.opens(serial);
        let start = stage.starts().remove(0);
        let world = &mut stage.meeting.world;
        world.desktop.terminal_started(TERMINAL);
        world.desktop.app_started(start, Ok(TERMINAL));
        let terminal = program(world, TERMINAL, Kind::Own);
        let pane = world.ask(&terminal, |client| {
            let pane = client.is_in_a_pane().unwrap();
            client.open(Open::default()).unwrap();
            pane
        });
        if shows_first {
            world.ask(&terminal, |client| client.show((200, 100), 30).unwrap());
            world.settle();
        }
        let ends = world.ask(&terminal, move |client| {
            let window = client.window_toplevel().unwrap();
            pane.take(&window).unwrap();
            let first = client.caught_up().is_err();
            let second = !first && {
                pane.take(&window).unwrap();
                client.caught_up().is_err()
            };
            [first, second]
        });
        assert_eq!(ends, [shows_first, !shows_first]);
    }
}
