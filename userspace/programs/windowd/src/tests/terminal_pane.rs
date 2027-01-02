// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's Terminal in a place of an app's window, on the whole desktop
//! (`dukovo_terminal_pane_v1`, `dukovo_pane_terminal_v1`, ADR 1476): what
//! starts one, what each side hears of the other, and what becomes of it when
//! the app goes. sessiond, bundled and the Terminal are this test.

mod goes_on;
mod led_to;

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;

use display::screen_link::{Launches, Says};
use input::abi::{KEY_A, KEY_GRAVE, KEY_LEFTCTRL};
use manifest::bundle::permissions::at_use::{Kind as Permission, State as Stands};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::seat::WaylandFocus;
use window_protocols::client::{PaneTerminal, PaneTerminalTold, PaneTold, TerminalPane};
use window_protocols::pane_terminal::Why;
use window_protocols::terminal_pane::{Answer, PANES_MOST, State};
use window_test::{Client, Open, Surface};

use super::Program;
use super::capture::{Sharing, any};
use super::permissions::{Meeting, state};
use super::picking::names;
use super::typed::program;
use super::who::app;
use crate::clients::Kind;

const SECOND: u64 = 1_000_000_000;

/// The size of the app's own pixels, the pattern it draws, and the place it
/// names.
const APP: (u32, u32) = (600, 500);
const APP_SEED: u32 = 7;
const PLACE: [i32; 4] = [80, 200, 440, 260];

/// The process that the Terminal runs as.
const TERMINAL: u64 = 812;

/// An app with a pane in its window, in a screen session.
struct Stage {
    meeting: Meeting,
    pane: TerminalPane,
}

/// The Terminal that was started for it.
struct Terminal {
    program: Program,
    pane: PaneTerminal,
}

impl Stage {
    /// Of whose permission bundled says `stands`.
    fn that(stands: Stands) -> Stage {
        let mut meeting = Meeting::new();
        meeting.world.show(&meeting.program, APP, APP_SEED);
        meeting.bundled_says(state(Permission::Terminal, stands));
        let pane = meeting.world.ask(&meeting.program, |client| {
            client.has_terminals().unwrap().pane(&client.window_surface().unwrap()).unwrap()
        });
        let mut stage = Stage { meeting, pane };
        stage.names(PLACE);
        stage.meeting.world.desktop.take_says();
        stage
    }

    /// An app that may, and the Terminal that it opened.
    fn opened() -> (Stage, Terminal) {
        let mut stage = Stage::that(Stands::Granted);
        let serial = stage.meeting.press();
        assert_eq!(stage.opens(serial), [PaneTold::State(State::Opening)]);
        let start = stage.starts().remove(0);
        let terminal = stage.starts_as(start);
        stage.shows(&terminal);
        assert_eq!(stage.told(), [PaneTold::State(State::Shown)]);
        (stage, terminal)
    }

    /// The own surface of the app's window.
    fn surface(&mut self) -> WlSurface {
        let window = self.meeting.world.desktop.shell().windows.all().next().unwrap();
        window.wl_surface().unwrap().into_owned()
    }

    /// What the app was told since this was last asked.
    fn told(&mut self) -> Vec<PaneTold> {
        let Meeting { world, program, .. } = &mut self.meeting;
        world.settle();
        world.ask(program, |client| client.caught_up().unwrap());
        world.settle();
        self.pane.told()
    }

    /// The app names the place `to` and draws its window.
    fn names(&mut self, [x, y, width, height]: [i32; 4]) {
        self.pane.place(x, y, width, height).unwrap();
        let Meeting { world, program, .. } = &mut self.meeting;
        world.ask(program, |client| client.show(APP, APP_SEED).unwrap());
        world.settle();
    }

    /// The app asks for a Terminal with the event `serial`. Returns what it is
    /// told.
    fn opens(&mut self, serial: u32) -> Vec<PaneTold> {
        self.pane.open("/", File::open("/").unwrap().as_fd(), serial).unwrap();
        self.told()
    }

    /// The numbers of the Terminals that sessiond was asked for.
    fn starts(&mut self) -> Vec<u32> {
        let says = self.meeting.world.desktop.take_says().into_iter();
        says.filter_map(|says| match says {
            Says::Launch {
                serial,
                launcher,
                task: None,
                folder: None,
                how: Launches::Behind,
                activation: None,
            } if launcher == "terminal-pane" => Some(serial),
            _ => None,
        })
        .collect()
    }

    /// The Terminal of the start `start` runs, and is asked for a window.
    fn starts_as(&mut self, start: u32) -> Terminal {
        self.starts_as_process(start, TERMINAL)
    }

    /// As [`Stage::starts_as`], as the process `process`.
    fn starts_as_process(&mut self, start: u32, process: u64) -> Terminal {
        let world = &mut self.meeting.world;
        world.desktop.terminal_started(process);
        world.desktop.app_started(start, Ok(process));
        let program = program(world, process, Kind::Own);
        let pane = world.ask(&program, |client| {
            let pane = client.is_in_a_pane().unwrap();
            client.open(Open::default()).unwrap();
            pane.take(&client.window_toplevel().unwrap()).unwrap();
            client.caught_up().unwrap();
            pane
        });
        Terminal { program, pane }
    }

    /// The Terminal draws its window.
    fn shows(&mut self, terminal: &Terminal) {
        let world = &mut self.meeting.world;
        world.ask(&terminal.program, |client| client.show((200, 100), 30).unwrap());
        world.settle();
    }

    /// What the Terminal was told since this was last asked.
    fn terminal_told(&mut self, terminal: &Terminal) -> Vec<PaneTerminalTold> {
        let world = &mut self.meeting.world;
        world.settle();
        world.ask(&terminal.program, |client| client.caught_up().unwrap());
        world.settle();
        terminal.pane.told()
    }

    /// Whose surface has the keyboard: the app's and the Terminal's.
    fn keys(&mut self, terminal: &Terminal) -> [Option<Surface>; 2] {
        let Meeting { world, program, .. } = &mut self.meeting;
        [program, &terminal.program].map(|of| world.ask(of, Client::keyboard_on).unwrap())
    }

    /// How many windows there are, and whether the last one has a frame of
    /// its own and shows.
    fn windows(&mut self) -> (usize, bool) {
        let windows = &self.meeting.world.desktop.shell().windows;
        let last = windows.all().last().cloned();
        let own = last.is_some_and(|last| !windows.in_pane(&last) && windows.showing(&last));
        (windows.all().count(), own)
    }

    fn pass(&mut self, ns: u64) {
        self.meeting.world.settle();
        self.meeting.world.kernel.borrow_mut().pass(ns);
        self.meeting.world.turn();
        self.meeting.world.settle();
    }
}

#[test]
fn a_press_opens_one_and_the_app_keeps_the_keys_and_hears_only_that_it_shows() {
    let mut stage = Stage::that(Stands::Granted);
    let serial = stage.meeting.press();
    assert_eq!(stage.opens(serial), [PaneTold::State(State::Opening)]);
    let starts = stage.starts();
    assert_eq!(starts.len(), 1);
    let terminal = stage.starts_as(starts[0]);
    let told = stage.terminal_told(&terminal);
    let [PaneTerminalTold::Folder { path, open }] = &told[..] else { panic!("{told:?}") };
    let (given, root) = (File::from(open.try_clone().unwrap()), File::open("/").unwrap());
    let is = |file: &File| file.metadata().map(|it| (it.dev(), it.ino())).unwrap();
    assert_eq!((&**path, is(&given)), ("/", is(&root)));
    // It is asked for the size of its place before it draws the first time.
    let size = stage.meeting.world.ask(&terminal.program, |client| client.asked());
    stage.shows(&terminal);
    let windows = &stage.meeting.world.desktop.shell().windows;
    let window = windows.all().last().cloned().unwrap();
    let frame = windows.framed(&window).unwrap().frame();
    assert_eq!((frame.size.w, frame.size.h), (PLACE[2], PLACE[3]));
    let (width, height, _) = size;
    assert!(width < PLACE[2] && height < PLACE[3] && width > 400 && height > 200);
    assert_eq!(stage.told(), [PaneTold::State(State::Shown)]);
    assert_eq!(stage.keys(&terminal), [Some(Surface::Window), None]);
}

#[test]
fn who_opens_it_by_the_key_that_goes_into_it_is_in_it_unless_they_typed_on() {
    for types_on in [false, true] {
        let mut stage = Stage::that(Stands::Granted);
        stage.meeting.world.chord(KEY_LEFTCTRL, KEY_GRAVE);
        let serial = stage.meeting.last_serial();
        assert_eq!(stage.opens(serial), [PaneTold::State(State::Opening)]);
        let start = stage.starts().remove(0);
        let terminal = stage.starts_as(start);
        if types_on {
            stage.meeting.world.tap(KEY_A);
        }
        stage.shows(&terminal);
        let expected = [Some(Surface::Window), None];
        let expected = if types_on { expected } else { [None, Some(Surface::Window)] };
        assert_eq!(stage.keys(&terminal), expected);
    }
}

#[test]
fn a_line_goes_to_the_prompt_with_the_app_s_name_after_a_press_and_one_at_a_time() {
    let (mut stage, terminal) = Stage::opened();
    stage.terminal_told(&terminal);
    stage.pane.line(7, "git status", 0).unwrap();
    assert_eq!(stage.told(), [PaneTold::Answer(7, Answer::NotNow)]);
    let serial = stage.meeting.press();
    stage.pane.line(8, "git status", serial).unwrap();
    assert_eq!(stage.told(), []);
    let told = stage.terminal_told(&terminal);
    let [PaneTerminalTold::Lay { number, line, from }] = &told[..] else { panic!("{told:?}") };
    assert_eq!((&**line, &**from), ("git status", "Meeting"));
    let second = stage.meeting.press();
    stage.pane.line(9, "git push", second).unwrap();
    assert_eq!(stage.told(), [PaneTold::Answer(9, Answer::Busy)]);
    terminal.pane.laid(*number, Answer::There).unwrap();
    stage.terminal_told(&terminal);
    assert_eq!(stage.told(), [PaneTold::Answer(8, Answer::There)]);
    // The line gives the Terminal no keys: Enter is the app's until the person
    // goes there.
    assert_eq!(stage.keys(&terminal), [Some(Surface::Window), None]);
}

#[test]
fn what_runs_in_it_outlives_the_app_and_one_in_which_nothing_runs_goes() {
    for (says, waits) in [(Some(true), 0), (None, 2 * SECOND), (Some(false), 0)] {
        let (mut stage, terminal) = Stage::opened();
        stage.terminal_told(&terminal);
        let meeting = &mut stage.meeting;
        meeting.world.ask(&meeting.program, |client| client.close_window().unwrap());
        let told = stage.terminal_told(&terminal);
        assert!(matches!(told[..], [PaneTerminalTold::Left(Why::Closed)]), "{told:?}");
        assert_eq!(stage.told(), [PaneTold::State(State::Closed)]);
        // It has no frame before it has said what becomes of it.
        assert_eq!(stage.windows(), (1, false));
        if let Some(stays) = says {
            terminal.pane.decides(stays).unwrap();
            stage.terminal_told(&terminal);
        }
        stage.pass(waits + 1);
        assert_eq!(stage.windows(), (1, says != Some(false)), "{says:?}");
        if says == Some(false) {
            let Terminal { program, .. } = terminal;
            stage.meeting.world.ask(&program, |client| client.close_window().unwrap());
            stage.pass(10 * SECOND);
            assert_eq!(stage.windows(), (0, false));
        }
    }
}

#[test]
fn the_app_s_end_and_the_permission_taken_back_leave_it_a_window_too() {
    let (mut stage, terminal) = Stage::opened();
    stage.terminal_told(&terminal);
    stage.meeting.bundled_says(state(Permission::Terminal, Stands::Denied));
    let told = stage.terminal_told(&terminal);
    assert!(matches!(told[..], [PaneTerminalTold::Left(Why::NotAllowed)]), "{told:?}");
    assert_eq!(stage.told(), [PaneTold::State(State::NotAllowed)]);
    stage.pass(2 * SECOND);
    assert_eq!(stage.windows(), (2, true));

    for goes_in in [false, true] {
        let (mut stage, terminal) = Stage::opened();
        stage.terminal_told(&terminal);
        if goes_in {
            stage.meeting.world.chord(KEY_LEFTCTRL, KEY_GRAVE);
            assert_eq!(stage.keys(&terminal), [None, Some(Surface::Window)]);
        }
        let Stage { meeting: Meeting { mut world, program, permissions }, pane } = stage;
        drop((pane, permissions, program));
        world.settle();
        world.ask(&terminal.program, |client| client.caught_up().unwrap());
        let told = terminal.pane.told();
        assert!(matches!(told[..], [PaneTerminalTold::Left(Why::Closed)]), "{told:?}");
        world.kernel.borrow_mut().pass(2 * SECOND);
        world.turn();
        world.settle();
        let window = world.desktop.shell().windows.all().next().cloned().unwrap();
        let windows = &world.desktop.shell().windows;
        assert!(
            windows.all().count() == 1 && !windows.in_pane(&window) && windows.showing(&window)
        );
        // Who typed for the app goes on typing for nobody.
        let keys = world.ask(&terminal.program, Client::keyboard_on).unwrap();
        assert_eq!(keys, goes_in.then_some(Surface::Window));
    }
}

#[test]
fn only_an_app_is_offered_panes_and_only_the_process_that_was_started_is_the_terminal() {
    let (mut stage, _terminal) = Stage::opened();
    let world = &mut stage.meeting.world;
    let others = [
        (TERMINAL + 1, Kind::Own, false),
        (TERMINAL, app("org.example.terminal"), true),
        (TERMINAL, Kind::Elevated, false),
    ];
    for (process, kind, makes_panes) in others {
        let other = program(world, process, kind.clone());
        let offered = world
            .ask(&other, |client| (client.has_terminals().is_ok(), client.is_in_a_pane().is_ok()));
        assert_eq!(offered, (makes_panes, false), "{kind:?}");
    }
}

#[test]
fn a_second_waits_until_the_first_shows_and_what_breaks_the_rules_ends_the_app() {
    let mut stage = Stage::that(Stands::Granted);
    let meeting = &mut stage.meeting;
    let other = meeting.world.ask(&meeting.program, |client| {
        client.has_terminals().unwrap().pane(&client.window_surface().unwrap()).unwrap()
    });
    let serial = stage.meeting.press();
    assert_eq!(stage.opens(serial), [PaneTold::State(State::Opening)]);
    let serial = stage.meeting.press();
    other.open("/", File::open("/").unwrap().as_fd(), serial).unwrap();
    assert_eq!(stage.told(), []);
    assert_eq!(other.told(), [PaneTold::State(State::NotNow)]);

    let breaks: [fn(&TerminalPane); 2] = [
        |pane| pane.open("here", File::open("/").unwrap().as_fd(), 1).unwrap(),
        |pane| pane.place(0, 0, -1, 200).unwrap(),
    ];
    for breaks in breaks {
        let mut stage = Stage::that(Stands::Granted);
        breaks(&stage.pane);
        let Meeting { world, program, .. } = &mut stage.meeting;
        assert!(world.ask(program, |client| client.caught_up().is_err()));
    }
    let mut stage = Stage::that(Stands::Granted);
    let Meeting { world, program, .. } = &mut stage.meeting;
    let too_many = world.ask(program, |client| {
        let (panes, surface) = (client.has_terminals().unwrap(), client.window_surface().unwrap());
        let made: Vec<_> = (1..PANES_MOST).map(|_| panes.pane(&surface).unwrap()).collect();
        client.caught_up().unwrap();
        let _ = panes.pane(&surface);
        (made.len(), client.caught_up().is_err())
    });
    assert_eq!(too_many, (PANES_MOST - 1, true));
}

#[test]
fn the_app_hears_that_commands_ended_at_most_once_a_second() {
    let (mut stage, terminal) = Stage::opened();
    for _ in 0..3 {
        terminal.pane.command_ended().unwrap();
        stage.terminal_told(&terminal);
    }
    // The first at once, and the two that came since as one.
    assert_eq!(stage.told(), [PaneTold::CommandEnded]);
    stage.pass(SECOND);
    assert_eq!(stage.told(), [PaneTold::CommandEnded]);
    stage.pass(3 * SECOND);
    assert_eq!(stage.told(), []);
}

#[test]
fn a_terminal_that_shows_no_window_in_time_is_waited_for_no_more() {
    let mut stage = Stage::that(Stands::Granted);
    let serial = stage.meeting.press();
    stage.opens(serial);
    stage.pass(9 * SECOND);
    assert_eq!(stage.told(), []);
    stage.pass(2 * SECOND);
    assert_eq!(stage.told(), [PaneTold::State(State::Failed)]);
}

#[test]
fn a_terminal_with_a_frame_of_its_own_comes_back_when_the_person_has_the_app_ask() {
    let (mut stage, terminal) = Stage::opened();
    let shell = stage.meeting.world.desktop.shell_mut();
    let window = shell.windows.all().last().cloned().unwrap();
    shell.windows.take_from_pane(&window);
    shell.changed.windows = true;
    assert_eq!(stage.told(), [PaneTold::State(State::OwnWindow)]);
    assert_eq!(stage.windows(), (2, true));
    stage.pane.take_back(0).unwrap();
    assert_eq!(stage.told(), []);
    let serial = stage.meeting.press();
    stage.pane.take_back(serial).unwrap();
    assert_eq!(stage.told(), [PaneTold::State(State::Shown)]);
    assert_eq!(stage.windows(), (2, false));
    assert_eq!(stage.keys(&terminal), [Some(Surface::Window), None]);
}

#[test]
fn a_terminal_with_a_frame_of_its_own_goes_on_in_it_when_the_app_goes() {
    let (mut stage, terminal) = Stage::opened();
    stage.terminal_told(&terminal);
    let shell = stage.meeting.world.desktop.shell_mut();
    let window = shell.windows.all().last().cloned().unwrap();
    shell.windows.take_from_pane(&window);
    shell.changed.windows = true;
    assert_eq!(stage.told(), [PaneTold::State(State::OwnWindow)]);
    let Meeting { world, program, .. } = &mut stage.meeting;
    world.ask(program, |client| client.close_window().unwrap());
    let told = stage.terminal_told(&terminal);
    assert!(matches!(told[..], [PaneTerminalTold::Left(Why::OwnWindow)]), "{told:?}");
    assert_eq!(stage.windows(), (1, true));
}

#[test]
fn what_an_app_captures_of_the_screen_has_a_plate_for_the_terminal_in_its_window() {
    let (stage, terminal) = Stage::opened();
    let mut sharing = Sharing::of(stage.meeting, Stands::Granted);
    let screen = sharing.screen();
    let (capture, _) = sharing.streams_of(&any(), screen);
    let had = sharing.takes(&capture).bytes;
    // Of what other apps and the person see, nothing is left out.
    assert!(had != sharing.shows_screen());
    // What the Terminal draws brings the app no frame.
    let world = &mut sharing.meeting.world;
    world.ask(&terminal.program, |client| client.repaint(90).unwrap());
    world.settle();
    assert!(sharing.told(&capture).is_empty());
    // Nor is it among what the person is asked to give the app.
    let _other = sharing.picks(&any());
    assert_eq!(names(&sharing.meeting.world).len(), 2, "the screen and the app's own window");
}

#[test]
fn a_line_is_put_only_where_all_of_the_terminal_is_on_the_screen() {
    let (mut stage, terminal) = Stage::opened();
    stage.terminal_told(&terminal);
    let moves = |stage: &mut Stage, by: i32| {
        let shell = stage.meeting.world.desktop.shell_mut();
        let window = shell.windows.all().next().cloned().unwrap();
        let at = shell.windows.framed(&window).unwrap().frame().loc;
        shell.windows.move_to(&window, (at.x + by, at.y).into());
        shell.changed.windows = true;
        stage.meeting.world.settle();
    };
    for (number, by, answer) in [(1, 400, Some(Answer::NotNow)), (2, -400, None)] {
        moves(&mut stage, by);
        let serial = stage.meeting.press();
        stage.pane.line(number, "git status", serial).unwrap();
        let expected: Vec<_> =
            answer.into_iter().map(|answer| PaneTold::Answer(number, answer)).collect();
        assert_eq!(stage.told(), expected);
    }
}

#[test]
fn a_press_counts_in_a_terminal_whose_middle_is_off_the_screen() {
    let (mut stage, terminal) = Stage::opened();
    let shell = stage.meeting.world.desktop.shell_mut();
    let all: Vec<_> = shell.windows.all().cloned().collect();
    let to = shell.windows.framed(&all[0]).unwrap().frame().loc;
    let middle = shell.windows.framed(&all[1]).unwrap().frame();
    let (width, _) = stage.meeting.world.shows(0);
    let by = width as i32 - middle.loc.x - 100;
    let shell = stage.meeting.world.desktop.shell_mut();
    shell.windows.move_to(&all[0], (to.x + by, to.y).into());
    shell.changed.windows = true;
    stage.pass(crate::cards::HOLD_NS);
    stage.pass(crate::cards::HOLD_NS);
    stage.meeting.world.click(width as i32 - 50, middle.loc.y + 130);
    assert_eq!(stage.keys(&terminal), [None, Some(Surface::Window)]);
}
