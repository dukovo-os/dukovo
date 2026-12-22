// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Element motion in the window host's own order of work (section 19.2):
//! a turn handles input and shows the view it makes before the frame is
//! built, so a change a view makes after the window was idle starts with
//! the frame that draws it, not at the time of the last frame.

use std::cell::Cell;
use std::time::Duration;

use dukui_platform::{Event, Headless, Key, KeyEvent, Modifiers, Named, Size, WindowOptions};

use super::AppHost;
use crate::motion::Transition;
use crate::runtime::Runtime;
use crate::widget::probe::probe;
use crate::window_tree::env::Shared;
use crate::window_tree::motion;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text, button, col};

const MS: u64 = 1_000_000;

thread_local! {
    /// The host's clock, which each test sets.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

fn clock() -> u64 {
    NOW.get()
}

#[derive(Clone, Debug, PartialEq)]
enum FadeCommand {
    Hide,
}

impl Commands for FadeCommand {
    fn id(&self) -> &'static str {
        "fade.hide"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().shortcuts(&["Ctrl+Down"])
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Hide"))
    }
}

/// A row that fades out when Ctrl+Down hides it, under the button that
/// shows the command.
struct Fading {
    shown: bool,
}

impl Component for Fading {
    type Command = FadeCommand;

    fn view(&self) -> Element<FadeCommand> {
        let hide = button(FadeCommand::Hide).into_element();
        if self.shown {
            col![hide, probe(40.0, 20.0).key(2_u64).transition(Transition::Fade)]
        } else {
            col![hide]
        }
    }

    fn run(&mut self, command: FadeCommand, _cx: &mut Cx<Fading>) {
        match command {
            FadeCommand::Hide => self.shown = false,
        }
    }
}

/// Moves the clock to `milliseconds`, turns the host there, and turns it
/// again when a frame it planned falls due.
fn at(milliseconds: u64, host: &mut AppHost<Headless>) {
    NOW.set(milliseconds * MS);
    host.turn().unwrap();
    if let Some(due) = host.windows[0].due() {
        NOW.set(due.max(clock()));
        host.turn().unwrap();
    }
}

#[test]
fn a_row_dropped_by_a_key_after_an_idle_while_starts_its_fade_with_the_frame_that_draws_it() {
    NOW.set(10 * MS);
    let options = WindowOptions {
        app_id: "org.example.fading".into(),
        size: Size { width: 200, height: 100 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Fading { shown: true });
    let mut host = AppHost::open_for_test(
        Headless::default(),
        runtime,
        root,
        options,
        Shared::for_tests(),
        clock,
    )
    .unwrap();
    at(10, &mut host);
    at(20, &mut host);
    // Five idle seconds, then the key.
    NOW.set(5_000 * MS);
    host.app.platform.push(Event::Key(KeyEvent {
        window: host.windows[0].id,
        key: Key::Named(Named::Down),
        code: 0,
        text: None,
        latin: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers { control: true, ..Modifiers::default() },
        time: Duration::from_nanos(clock()),
    }));
    at(5_000, &mut host);
    let book = host.windows[0].tree.motion();
    let leaving: Vec<_> = book.leaving.iter().map(|left| &left.node).collect();
    assert_eq!(leaving.len(), 1, "the hidden row fades out");
    assert_eq!(motion::opacity(leaving[0], book.now), None, "the frame shows it whole");
}

#[test]
fn a_frame_draws_its_motions_at_the_time_it_is_to_show() {
    NOW.set(10 * MS);
    let options = WindowOptions {
        app_id: "org.example.fading".into(),
        size: Size { width: 200, height: 100 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Fading { shown: true });
    let mut host = AppHost::open_for_test(
        Headless::default(),
        runtime,
        root,
        options,
        Shared::for_tests(),
        clock,
    )
    .unwrap();
    at(10, &mut host);
    let built = clock();
    assert!(
        host.windows[0].tree.motion().now > built,
        "after the build began at {built}, at {}",
        host.windows[0].tree.motion().now
    );
}
