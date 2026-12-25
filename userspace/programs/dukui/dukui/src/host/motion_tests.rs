// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Element motion in the window host's own order of work (section 19.2):
//! a turn handles input and shows the view it makes before the frame is
//! built, so a change a view makes after the window was idle starts with
//! the frame that draws it, not at the time of the last frame; and that
//! what moves by itself, a component's own animation among it, shows no
//! more frames than the machine's power is worth, nor than the screen has
//! refreshes.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui_platform::{
    Event, FrameTiming, Headless, Key, KeyEvent, Modifiers, Named, Size, WindowOptions, WindowState,
};

use super::AppHost;
use crate::motion::{Motion, Transition};
use crate::runtime::Runtime;
use crate::widget::probe::probe;
use crate::window_tree::env::Shared;
use crate::window_tree::motion;
use crate::{
    Attributes, Commands, Component, Cx, Element, Frame, IntoElement, Subscriptions, Text, button,
    col, frames, subscriptions, text,
};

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

/// A host whose window shows `shows`.
fn host_of(shows: impl Component) -> AppHost<Headless> {
    let options = WindowOptions {
        app_id: "org.example.fading".into(),
        size: Size { width: 200, height: 100 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(shows);
    AppHost::open_for_test(Headless::default(), runtime, root, options, Shared::for_tests(), clock)
        .unwrap()
}

/// Has the loop of `host` run for `milliseconds`, asleep until each time
/// it asks to be woken. Returns the times it woke, in milliseconds.
fn run_for(milliseconds: u64, host: &mut AppHost<Headless>) -> Vec<u64> {
    let end = clock() + milliseconds * MS;
    let mut woke = Vec::new();
    loop {
        let left = u64::try_from(host.wake_in().as_nanos()).unwrap();
        let next = clock().saturating_add(left);
        if next > end {
            NOW.set(end);
            return woke;
        }
        NOW.set(next);
        woke.push(next / MS);
        assert!(woke.len() < 1_000, "the loop spins: {:?}", &woke[..20]);
        host.turn().unwrap();
    }
}

fn hide(host: &mut AppHost<Headless>) {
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
}

#[test]
fn a_row_dropped_by_a_key_after_an_idle_while_starts_its_fade_with_the_frame_that_draws_it() {
    NOW.set(10 * MS);
    let mut host = host_of(Fading { shown: true });
    at(10, &mut host);
    at(20, &mut host);
    // Five idle seconds, then the key.
    NOW.set(5_000 * MS);
    hide(&mut host);
    at(5_000, &mut host);
    let book = host.windows[0].tree.motion();
    let leaving: Vec<_> = book.leaving.iter().map(|left| &left.node).collect();
    assert_eq!(leaving.len(), 1, "the hidden row fades out");
    assert_eq!(motion::opacity(leaving[0], book.now), None, "the frame shows it whole");
}

#[test]
fn a_frame_draws_its_motions_at_the_time_it_is_to_show() {
    NOW.set(10 * MS);
    let mut host = host_of(Fading { shown: true });
    host.windows[0].planner.timed(&FrameTiming {
        refresh: None,
        lead: Duration::from_millis(2),
        variable: false,
        screen: None,
    });
    at(10, &mut host);
    assert_eq!(host.windows[0].tree.motion().now, clock() + 2 * MS, "a lead after the build began");
}

/// An animation of the app's own that changes nothing it shows.
struct Canvas {
    turns: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Turn(Frame);

impl Commands for Turn {
    fn id(&self) -> &'static str {
        "canvas.turn"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Canvas {
    type Command = Turn;

    fn view(&self) -> Element<Turn> {
        text(Text::verbatim("A canvas")).into_element()
    }

    fn subscriptions(&self) -> Subscriptions<Turn> {
        subscriptions![self.turns.then(|| frames(Turn))]
    }

    fn run(&mut self, _command: Turn, _cx: &mut Cx<Canvas>) {}
}

/// Tells `host` of a machine on battery, saving power or not.
fn on_battery(saving: bool, host: &mut AppHost<Headless>) {
    host.app.platform.push(Event::Power { on_battery: true, saving });
    host.turn().unwrap();
}

#[test]
fn an_app_s_own_animation_wakes_the_loop_once_a_frame_though_it_draws_nothing() {
    for (saving, frames) in [(false, 58..=61), (true, 29..=31)] {
        NOW.set(10 * MS);
        let mut host = host_of(Canvas { turns: true });
        on_battery(saving, &mut host);
        run_for(200, &mut host);
        let woke = run_for(1_000, &mut host);
        assert!(frames.contains(&woke.len()), "{} wakes: {woke:?}", woke.len());
    }
}

#[test]
fn a_window_that_shows_no_animation_lets_the_loop_sleep() {
    NOW.set(10 * MS);
    let mut host = host_of(Canvas { turns: false });
    run_for(2_000, &mut host);
    assert_eq!(run_for(1_000, &mut host), [0_u64; 0]);
}

#[test]
fn a_motion_shows_fewer_frames_while_power_is_saved_until_the_person_acts() {
    let fades = |saving: bool| {
        NOW.set(10 * MS);
        let mut host = host_of(Fading { shown: true });
        host.windows[0].layered = false;
        on_battery(saving, &mut host);
        run_for(2_000, &mut host);
        hide(&mut host);
        host.turn().unwrap();
        run_for(1_000, &mut host)
    };
    let (full, saved) = (fades(false), fades(true));
    assert!(full.len() >= 6, "the fade is drawn at each refresh: {full:?}");
    assert!(saved.len() <= full.len() / 2 + 2, "{saved:?} beside {full:?}");
}

/// A word on its way to the side for some seconds, once Ctrl+Down sent it.
struct Moving {
    far: bool,
}

impl Component for Moving {
    type Command = FadeCommand;

    fn view(&self) -> Element<FadeCommand> {
        let send = button(FadeCommand::Hide).into_element();
        let word = text(Text::verbatim("Going")).offset_x(if self.far { 100.0 } else { 0.0 });
        col![send, word.animate(Motion::spring(10.0, 1.0))]
    }

    fn run(&mut self, command: FadeCommand, _cx: &mut Cx<Moving>) {
        match command {
            FadeCommand::Hide => self.far = true,
        }
    }
}

/// The same word below a button whose popover opens as the word is sent.
struct Under {
    far: bool,
}

impl Component for Under {
    type Command = FadeCommand;

    fn view(&self) -> Element<FadeCommand> {
        let over = || text(Text::verbatim("Over the window")).into_element();
        let send = button(FadeCommand::Hide).popover(self.far, |_| FadeCommand::Hide, over);
        let word = text(Text::verbatim("Going")).offset_x(if self.far { 100.0 } else { 0.0 });
        col![send, word.animate(Motion::spring(10.0, 1.0))]
    }

    fn run(&mut self, command: FadeCommand, _cx: &mut Cx<Under>) {
        match command {
            FadeCommand::Hide => self.far = true,
        }
    }
}

#[test]
fn what_moves_under_an_open_popover_is_still_the_render_thread_s_to_move() {
    NOW.set(10 * MS);
    let mut host = host_of(Under { far: false });
    run_for(2_000, &mut host);
    hide(&mut host);
    host.turn().unwrap();
    let fades = run_for(500, &mut host);
    assert_eq!(host.windows[0].surfaces.roots().len(), 1, "the popover is open");
    assert!(fades.len() >= 6, "it fades in on its own surface: {fades:?}");
    let book = host.windows[0].tree.motion();
    assert_eq!((book.lifted.len(), book.held_flat.len()), (1, 0));
    assert_eq!(run_for(500, &mut host), [0_u64; 0], "the window is not drawn for it");
}

/// Has the screen show the last frame `host` built, at `time`, and waits
/// until the render thread knows of it.
fn show(host: &mut AppHost<Headless>, time: u64) {
    let built = host.windows[0].last_frame.as_ref().expect("a frame was built").1;
    let patience = Instant::now() + Duration::from_secs(10);
    loop {
        let timeline = host.timeline();
        let last = timeline.iter().find(|record| record.build == Some(built));
        if last.is_some_and(|last| last.presented.is_some() || last.discarded) {
            return;
        }
        assert!(Instant::now() < patience, "the frame of {built:?} never shows");
        host.app.platform.tick(Duration::from_nanos(time));
        host.wake_render();
        std::thread::sleep(Duration::from_micros(100));
    }
}

/// Turns `host`. Returns the refresh of the frame it built, if it built one.
fn built_for(host: &mut AppHost<Headless>) -> Option<u64> {
    let scene = |host: &AppHost<Headless>| {
        host.windows[0].last_frame.as_ref().map(|(scene, _)| Arc::as_ptr(scene))
    };
    let before = scene(host);
    host.turn().unwrap();
    if scene(host) == before { None } else { host.windows[0].drawn_for }
}

#[test]
fn a_motion_is_built_once_for_a_refresh_though_its_frames_show_sooner_than_planned() {
    NOW.set(10 * MS);
    let mut host = host_of(Moving { far: false });
    host.windows[0].layered = false;
    run_for(2_000, &mut host);
    hide(&mut host);
    host.turn().unwrap();
    let mut shows = Vec::new();
    for _ in 0..30 {
        // The render thread tells of it before the next frame is planned.
        let window = &mut host.windows[0];
        window.due = None;
        let sooner = window.drawn_for.unwrap() - window.planner.refresh();
        show(&mut host, sooner);
        shows.extend(built_for(&mut host));
        NOW.set(clock() + u64::try_from(host.wake_in().as_nanos()).unwrap());
        shows.extend(built_for(&mut host));
    }
    // Not one in each round for certain: the render thread has a pace of its
    // own, and what it tells may wake the window before a frame is due.
    assert!(shows.len() >= 20, "it goes on: {shows:?}");
    assert!(shows.is_sorted_by(|one, next| one < next), "a refresh is drawn twice: {shows:?}");
}

#[test]
fn a_window_unseen_for_half_a_minute_gives_memory_back_once_and_then_sleeps() {
    NOW.set(10 * MS);
    let mut host = host_of(Canvas { turns: true });
    run_for(100, &mut host);
    let hide = |host: &mut AppHost<Headless>, suspended: bool| {
        host.app.platform.push(Event::Configure {
            window: host.windows[0].id,
            size: None,
            state: WindowState { suspended, ..WindowState::default() },
            scale: 1.0,
            serial: None,
        });
        host.turn().unwrap();
    };
    hide(&mut host, true);
    let since = clock() / MS;
    // Its animation rests, and only the memory is left to give back.
    assert_eq!(run_for(120_000, &mut host), [since + 30_000]);
    hide(&mut host, false);
    assert!(run_for(100, &mut host).len() > 3, "it moves again");
}
