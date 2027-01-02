// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A button that shows work, as a person uses it.

use std::cell::Cell;
use std::rc::Rc;

use crate::access::Role;
use crate::controls::golden::sheets_with;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col};

#[derive(Clone, Debug, PartialEq)]
enum Job {
    /// Starts the work.
    Install,
    /// Stops it.
    Stop,
    /// Takes the work to half way.
    Half,
    /// Makes its length unknown.
    Lose,
    /// Ends it.
    End,
    /// Stops work that cannot be stopped now.
    Locked,
}

impl Commands for Job {
    fn id(&self) -> &'static str {
        match self {
            Job::Install => "job.install",
            Job::Stop => "job.stop",
            Job::Half => "job.half",
            Job::Lose => "job.lose",
            Job::End => "job.end",
            Job::Locked => "job.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Job::Install => "Install",
            Job::Stop => "Stop",
            Job::Half => "Half",
            Job::Lose => "Lose",
            Job::End => "End",
            Job::Locked => "Locked",
        }))
    }
}

#[derive(Default)]
struct Store {
    work: Option<Option<f64>>,
    /// The work has a button that stops it.
    bare: bool,
    locked: bool,
    stopped: Rc<Cell<u32>>,
}

impl Component for Store {
    type Command = Job;

    fn view(&self) -> Element<Job> {
        let mut install = button(Job::Install);
        if let Some(fraction) = self.work {
            install = install.progress(fraction);
        }
        if !self.bare {
            install = install.on_stop(if self.locked { Job::Locked } else { Job::Stop });
        }
        col![install, button(Job::Half), button(Job::Lose), button(Job::End)]
    }

    fn run(&mut self, command: Job, _cx: &mut Cx<Store>) {
        match command {
            Job::Install => self.work = Some(Some(0.0)),
            Job::Half => self.work = Some(Some(0.4)),
            Job::Lose => self.work = Some(None),
            Job::End => self.work = None,
            Job::Stop => {
                self.stopped.set(self.stopped.get() + 1);
                self.work = None;
            }
            Job::Locked => {}
        }
    }

    fn command_state(&self, command: &Job) -> CommandState {
        match command {
            Job::Locked => CommandState::unavailable(Text::verbatim("Too late")),
            _ => CommandState::available(),
        }
    }
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|said| said.text).collect()
}

#[test]
fn a_press_while_work_is_under_way_stops_it_and_its_end_is_not_told() {
    let store = Store::default();
    let stopped = Rc::clone(&store.stopped);
    let mut app = TestApp::showing(store);
    app.click(Role::Button, "Install");
    app.click(Role::Button, "Half");
    app.click(Role::Button, "Install, 40%. Press to stop");
    assert_eq!(stopped.get(), 1);
    assert_eq!(said(&mut app), Vec::<String>::new());
    app.expect(Role::Button, "Install");
}

#[test]
fn the_reader_hears_how_far_it_is_in_the_name_and_of_the_end_once() {
    let mut app = TestApp::showing(Store::default());
    app.press("Enter");
    app.expect(Role::Button, "Install, 0%. Press to stop");
    app.click(Role::Button, "Lose");
    app.expect(Role::Button, "Install, working. Press to stop");
    app.click(Role::Button, "Half");
    assert_eq!(said(&mut app), Vec::<String>::new(), "nothing is told on the way");
    app.click(Role::Button, "End");
    assert_eq!(said(&mut app), ["Install finished"]);
}

#[test]
fn the_ring_turns_unless_the_person_reduces_motion() {
    let ring = |reduce_motion| {
        let view: Element<Job> = button(Job::Install).progress(None).into_element();
        let mut env = Env::for_tests();
        env.reduce_motion = reduce_motion;
        let mut window = WindowTree::new(env);
        window.show(&view.node);
        window.layout(Size::new(200.0, 60.0));
        window
    };
    let mut window = ring(false);
    let due = window.widgets_due().expect("the ring waits for the clock");
    assert!(window.tick_widgets(due), "it is drawn a step on");
    assert!(window.widgets_due().is_some_and(|next| next > due));
    assert_eq!(ring(true).widgets_due(), None, "it stands still");
}

#[test]
fn space_stops_it_too() {
    let store = Store::default();
    let stopped = Rc::clone(&store.stopped);
    let mut app = TestApp::showing(store);
    app.press("Space");
    app.press("Space");
    assert_eq!(stopped.get(), 1);
}

#[test]
fn work_that_nothing_stops_takes_no_press() {
    let mut app = TestApp::showing(Store { bare: true, ..Store::default() });
    app.press("Enter");
    app.press("Enter");
    app.expect(Role::Button, "Install, 0%");
    assert!(app.find(Role::Button, "Install, 0%").has_focus());
}

#[test]
fn a_stop_that_cannot_run_leaves_the_button_dim_and_says_why() {
    let mut app = TestApp::showing(Store { locked: true, ..Store::default() });
    app.click(Role::Button, "Install");
    let button = app.find(Role::Button, "Install, 0%. Press to stop");
    assert!(!button.is_enabled());
    assert_eq!(button.reason(), "Too late");
}

#[test]
fn every_part_has_room_and_a_name() {
    let mut app = TestApp::showing(Store::default());
    app.click(Role::Button, "Install");
    app.click(Role::Button, "Lose");
    app.check_accessibility();
}

#[test]
fn buttons_at_work_in_their_variants() {
    let view: Element<Job> = col![
        button(Job::Install).progress(Some(0.4)).on_stop(Job::Stop),
        button(Job::Install).progress(None).on_stop(Job::Stop),
        button(Job::Install).progress(Some(0.7)),
        button(Job::Install).primary().progress(Some(0.55)).on_stop(Job::Stop),
    ]
    .padding(8.0)
    .spacing(7.0);
    sheets_with("button_progress", Size::new(130.0, 140.0), &view, false);
}
