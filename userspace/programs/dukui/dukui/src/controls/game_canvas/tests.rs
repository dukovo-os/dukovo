// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game in its app: what its loop hears, which keys the app keeps, and
//! what the loop's commands do.

use std::time::Duration;

use crate::Attributes;
use crate::access::Role;
use crate::gpu::*;
use crate::prelude::*;
use crate::render::StrokeStyle;
use crate::testing::{Modifiers, TestApp};
use crate::{context_menu, menu};

#[derive(Clone, Debug, PartialEq)]
enum Arena {
    /// The loop heard this key or press.
    Heard(String),
    Save,
    Pause,
    Resume,
}

impl Commands for Arena {
    fn id(&self) -> &'static str {
        match self {
            Arena::Heard(_) => "arena.heard",
            Arena::Save => "arena.save",
            Arena::Pause => "arena.pause",
            Arena::Resume => "arena.resume",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Arena::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Arena::Heard(_) => "Heard",
            Arena::Save => "Save",
            Arena::Pause => "Pause",
            Arena::Resume => "Resume",
        }))
    }
}

/// What the view gives the loop.
#[derive(Clone, Debug, PartialEq)]
struct Round {
    playing: bool,
    moves: bool,
}

/// A walker at a place, which goes right while the D key is held.
struct Walk {
    round: Round,
    x: f64,
}

/// What the loop says it heard of `event`.
fn heard(event: &InputEvent) -> Option<String> {
    match event {
        InputEvent::Key(key) => Some(format!("{:?} {:?}", key.code(), key.phase())),
        InputEvent::Pointer(pointer) => match pointer.phase() {
            PointerPhase::Down | PointerPhase::Up => {
                let at = pointer.position();
                Some(format!("{:?} {} {}", pointer.phase(), at.x.round(), at.y.round()))
            }
            _ => None,
        },
        InputEvent::Scroll(scroll) => Some(format!("Scroll {}", scroll.delta().y)),
        InputEvent::FocusGained => Some("Gained".into()),
        InputEvent::FocusLost => Some("Lost".into()),
        InputEvent::Leaving => Some("Leaving".into()),
    }
}

impl CanvasContent for Walk {
    type Input = Round;
    type Command = Arena;

    fn new(round: &Round) -> Walk {
        Walk { round: round.clone(), x: 20.0 }
    }

    fn update(&mut self, round: &Round) -> Redraw {
        self.round = round.clone();
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<Arena>, painter: &mut Painter) -> Next {
        let input = frame.input();
        for event in input.events() {
            heard(event).into_iter().for_each(|name| frame.send(Arena::Heard(name)));
            if matches!(event, InputEvent::Key(key) if key.code() == KeyCode::KeyP && key.phase() == KeyPhase::Down)
            {
                frame.send(Arena::Pause);
            }
        }
        if self.round.playing && input.keys_down().contains(KeyCode::KeyD) {
            self.x += 120.0 * frame.since_last().as_secs_f64();
        }
        let view = Rect::new(Point::new(0.0, 0.0), frame.size());
        painter.backdrop("field", |painter| painter.fill(&view, Color::hex("#1B2A41")));
        let edge = StrokeStyle::new(4.0);
        painter.stroke(&view.inset(2.0), Color::hex("#5DA9E9"), &edge);
        let at = Point::new(self.x, frame.size().height / 2.0);
        painter.fill(&Circle::new(at, 12.0), Color::hex("#F2C14E"));
        if self.round.moves { Next::Frame } else { Next::Idle }
    }
}

struct Field {
    round: Round,
    keys: KeyCapture,
    heard: Vec<String>,
    saved: u32,
    has_menu: bool,
}

impl Component for Field {
    type Command = Arena;

    fn view(&self) -> Element<Arena> {
        let game = game_canvas::<Walk>(self.round.clone())
            .describe(Text::verbatim("The field"))
            .keys(self.keys.clone())
            .initial_focus();
        let status = text(format!("Heard {}, saved {}", self.heard.len(), self.saved));
        let paused = dialog(text(Text::verbatim("The game waits"))).button(Arena::Resume);
        let game = game.into_element();
        let game = if self.has_menu {
            game.context_menu(context_menu![menu::item(Arena::Save)])
        } else {
            game
        };
        let score = text(Text::verbatim("Score 12")).padding(Space::Related);
        col![row![button(Arena::Pause), status], game.overlay(score, Anchor::TopEnd)]
            .offer(Arena::Save)
            .dialog((!self.round.playing).then_some(paused))
    }

    fn run(&mut self, command: Arena, _: &mut Cx<Field>) {
        match command {
            Arena::Heard(what) => self.heard.push(what),
            Arena::Save => self.saved += 1,
            Arena::Pause => self.round.playing = false,
            Arena::Resume => self.round.playing = true,
        }
    }
}

fn field(keys: KeyCapture, moves: bool) -> TestApp {
    let round = Round { playing: true, moves };
    let field = Field { round, keys, heard: Vec::new(), saved: 0, has_menu: false };
    shown(field)
}

fn shown(field: Field) -> TestApp {
    let mut app = TestApp::showing(field);
    app.settle();
    app
}

/// What the loop said it heard since the test last asked.
fn heard_in(app: &mut TestApp) -> Vec<String> {
    let sent = app.frame_sends::<Arena>().into_iter();
    sent.filter_map(|command| match command {
        Arena::Heard(what) => Some(what),
        _ => None,
    })
    .collect()
}

#[test]
fn every_key_goes_to_the_loop_before_a_shortcut_of_the_app_or_the_window() {
    let mut app = field(KeyCapture::All, false);
    assert_eq!(heard_in(&mut app), ["Gained"]);
    app.press("Ctrl+W Alt+Left Ctrl+S Escape Tab Ctrl+K F6");
    assert_eq!(app.windows(), 1, "the window is still open");
    app.find(Role::Label, "Heard 15, saved 0");
    let keys = ["KeyW", "ArrowLeft", "KeyS", "Escape", "Tab", "KeyK", "F6"];
    let both = keys.iter().flat_map(|key| [format!("{key} Down"), format!("{key} Up")]);
    assert_eq!(heard_in(&mut app), both.collect::<Vec<_>>());
    app.press("F11");
    assert_eq!(heard_in(&mut app), Vec::<String>::new(), "the window's own");
}

#[test]
fn a_loop_that_names_its_keys_leaves_the_others_to_the_app() {
    let mut app = field(KeyCapture::codes([KeyCode::KeyD, KeyCode::Space]), false);
    app.press("Ctrl+S D");
    app.press_code(KeyCode::Space);
    app.find(Role::Label, "Heard 5, saved 1");
    assert_eq!(heard_in(&mut app), ["Gained", "KeyD Down", "KeyD Up", "Space Down", "Space Up"]);
}

#[test]
fn a_loop_hears_the_pointer_in_its_own_space_and_only_with_the_focus() {
    let mut app = field(KeyCapture::codes([]), false);
    let [left, top, ..] = app.find(Role::Image, "The field").place().unwrap();
    let at = (f64::from(left) + 30.0, f64::from(top) + 40.0);
    app.press_at(at);
    app.release_at(at);
    assert_eq!(heard_in(&mut app), ["Gained", "Down 30 40", "Up 30 40"]);
    app.press("Tab");
    assert_eq!(heard_in(&mut app), ["Lost"]);
    app.hover(Role::Image, "The field");
    app.scroll(Role::Image, "The field", Vector::new(0.0, 30.0));
    assert_eq!(heard_in(&mut app), Vec::<String>::new());
    // The press that gives it the focus is the first it hears of.
    app.press_at(at);
    app.release_at(at);
    assert_eq!(heard_in(&mut app), ["Gained", "Down 30 40", "Up 30 40"]);
    app.click_with(Role::Image, "The field", Modifiers::CTRL);
    assert_eq!(heard_in(&mut app).len(), 2);
}

#[test]
fn a_right_press_is_the_loops_and_opens_the_menu_round_the_view_if_there_is_one() {
    let mut app = field(KeyCapture::codes([]), false);
    app.right_click(Role::Image, "The field");
    let heard = heard_in(&mut app);
    assert!(heard[1].starts_with("Down") && heard[2].starts_with("Up"), "{heard:?}");
    // One app runs at a time.
    drop(app);

    let round = Round { playing: true, moves: false };
    let keys = KeyCapture::codes([]);
    let mut app = shown(Field { round, keys, heard: Vec::new(), saved: 0, has_menu: true });
    app.right_click(Role::Image, "The field");
    app.click(Role::MenuItem, "Save");
    app.find(Role::Label, "Heard 4, saved 1");
}

#[test]
fn a_dialog_or_another_window_takes_the_focus_and_the_keys_held() {
    let mut app = field(KeyCapture::All, false);
    app.hold_code(KeyCode::KeyD);
    app.window(0).set_focused(false);
    assert_eq!(heard_in(&mut app), ["Gained", "KeyD Down", "KeyD Cancel", "Lost"]);
    app.window(0).set_focused(true);
    app.release_code(KeyCode::KeyD);
    assert_eq!(heard_in(&mut app), ["Gained"]);
    app.hold_code(KeyCode::KeyP);
    app.settle();
    app.release_code(KeyCode::KeyP);
    app.press_code(KeyCode::KeyD);
    let last = ["KeyP Down", "KeyP Cancel", "Lost"];
    assert_eq!(heard_in(&mut app), last, "the dialog has the keyboard");
    app.click(Role::Button, "Resume");
    app.settle();
    app.press_code(KeyCode::KeyD);
    assert_eq!(heard_in(&mut app), ["Gained", "KeyD Down", "KeyD Up"]);
}

/// A game that its loop pauses by P or by Escape, on a page that hears P as
/// well and goes on from the pause.
struct Pausing {
    paused: bool,
    keys: GameKeys<()>,
}

impl Component for Pausing {
    type Command = Arena;

    fn view(&self) -> Element<Arena> {
        let round = Round { playing: !self.paused, moves: false };
        let game = game_canvas::<Walk>(round).describe(Text::verbatim("The field"));
        let game = game.keys(KeyCapture::All).initial_focus();
        let waits = plate(Text::verbatim("The game waits")).button(button(Arena::Resume));
        let waits = self.paused.then(|| cover(waits));
        let state = text(Text::verbatim(if self.paused { "Paused" } else { "Going" }));
        col![state, game.overlay(waits, Anchor::Center)].on_key_of(&self.keys, (), Arena::Resume)
    }

    fn run(&mut self, command: Arena, _: &mut Cx<Pausing>) {
        match command {
            Arena::Pause => self.paused = true,
            Arena::Resume => self.paused = false,
            _ => {}
        }
    }
}

#[test]
fn a_key_held_as_the_loop_pauses_does_not_go_on_from_the_pause() {
    let keys = GameKeys::new([((), [KeyCode::KeyP])]);
    let mut app = TestApp::showing(Pausing { paused: false, keys });
    app.settle();
    app.hold_code(KeyCode::KeyP);
    app.settle();
    app.expect(Role::Label, "Paused");
    app.repeat_code(KeyCode::KeyP);
    app.settle();
    app.expect(Role::Label, "Paused");
    app.release_code(KeyCode::KeyP);
    app.press_code(KeyCode::KeyP);
    app.settle();
    app.expect(Role::Label, "Going");
}

#[test]
fn a_window_server_that_ends_takes_the_focus_and_the_keys_held() {
    let mut app = field(KeyCapture::All, false);
    app.hold_code(KeyCode::KeyD);
    app.end_window_server();
    assert_eq!(heard_in(&mut app), ["Gained", "KeyD Down", "KeyD Cancel", "Lost"]);
    app.start_window_server();
    app.window(0).set_focused(true);
    assert_eq!(heard_in(&mut app), ["Gained"]);
}

#[test]
fn a_loop_that_asks_for_frames_draws_one_a_refresh_as_the_test_s_clock_goes() {
    let mut app = field(KeyCapture::All, true);
    app.hold_code(KeyCode::KeyD);
    // 120 pixels a second for 59 refreshes, whatever the clock's stops: the
    // 30th comes 10 ns after the half second.
    app.advance(Duration::from_millis(500));
    app.advance_frames(30);
    app.release_code(KeyCode::KeyD);
    app.advance(Duration::from_secs(1));
    app.snapshot("game_canvas");
}

/// A loop with a plate over it while the game waits.
struct Plated {
    waits: bool,
    /// Pins the plate, if there is one, over the loop.
    pin: fn(Element<Arena>, Option<Element<Arena>>) -> Element<Arena>,
}

impl Component for Plated {
    type Command = Arena;

    fn view(&self) -> Element<Arena> {
        let round = Round { playing: !self.waits, moves: false };
        let game = game_canvas::<Walk>(round).describe(Text::verbatim("The field"));
        let plate = self.waits.then(|| text(Text::verbatim("The game waits")).into_element());
        col![button(Arena::Pause), (self.pin)(game.into_element(), plate)]
    }

    fn run(&mut self, command: Arena, _: &mut Cx<Plated>) {
        self.waits |= command == Arena::Pause;
    }
}

/// What the log says of the loops that began anew as a plate comes.
fn warned_of(pin: fn(Element<Arena>, Option<Element<Arena>>) -> Element<Arena>) -> Vec<String> {
    let mut app = TestApp::showing(Plated { waits: false, pin });
    app.settle();
    let _ = crate::log::take();
    app.click(Role::Button, "Pause");
    app.settle();
    app.expect(Role::Label, "The game waits");
    let lines = crate::log::take().into_iter();
    lines.filter(|line| line.contains("began anew")).collect()
}

#[test]
fn a_loop_goes_on_under_a_plate_that_comes_as_an_option() {
    assert_eq!(warned_of(|game, plate| game.overlay(plate, Anchor::Center)), [""; 0]);
}

#[test]
fn a_loop_that_begins_anew_as_its_element_moves_is_warned_of() {
    let warned = warned_of(|game, plate| match plate {
        Some(plate) => game.overlay(plate, Anchor::Center),
        None => game,
    });
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("game_canvas/tests.rs"));
    let keyed = warned_of(|game, plate| match plate {
        Some(plate) => game.key(2).overlay(plate, Anchor::Center),
        None => game.key(1),
    });
    assert_eq!(keyed, [""; 0], "another key says that it is another game");
}

/// A loop that plays by itself behind a button.
struct Behind {
    heard: Vec<String>,
}

impl Component for Behind {
    type Command = Arena;

    fn view(&self) -> Element<Arena> {
        let shows = game_canvas::<Walk>(Round { playing: true, moves: true }).no_input();
        col![shows.height(Length::Fixed(200.0)), button(Arena::Pause), button(Arena::Resume)]
    }

    fn run(&mut self, command: Arena, _: &mut Cx<Behind>) {
        self.heard.push(format!("{command:?}"));
    }
}

#[test]
fn a_loop_with_no_input_only_shows_and_leaves_the_focus_to_the_controls() {
    let mut app = TestApp::showing(Behind { heard: Vec::new() });
    app.settle();
    app.press_at((40.0, 40.0));
    app.release_at((40.0, 40.0));
    let mut stops = Vec::new();
    for _ in 0..3 {
        stops.extend(app.focused().map(|found| found.text()));
        app.press("Tab");
    }
    assert_eq!(stops, ["Pause", "Resume", "Pause"]);
    app.press_code(KeyCode::KeyD);
    app.advance_frames(10);
    assert_eq!(heard_in(&mut app), [""; 0], "it draws, and hears of nothing");
    app.expect_none(Role::Image, "The field");
}
