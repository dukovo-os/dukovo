// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A button that destroys and a button that is held, as a person uses them.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::color::Color;
use dukui_tokens::Token;

use super::hold::{Held, Holding};
use crate::access::{Action, Role};
use crate::controls::golden::{sheets_with, tokens};
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::style::Scheme;
use crate::testing::TestApp;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{Attributes, CommandState, Commands, Component, Cx, Sign, Text, button, col, row};

#[derive(Clone, Debug, PartialEq)]
enum Disk {
    Erase,
    Delete,
    Locked,
}

impl Commands for Disk {
    fn id(&self) -> &'static str {
        match self {
            Disk::Erase => "disk.erase",
            Disk::Delete => "disk.delete",
            Disk::Locked => "disk.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Disk::Delete => Attributes::new().destructive(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Disk::Erase => "Erase",
            Disk::Delete => "Delete all",
            Disk::Locked => "Locked",
        }))
    }
}

/// How many times each command ran.
type Ran = Rc<Cell<u32>>;

struct Shelf {
    ran: Ran,
}

impl Component for Shelf {
    type Command = Disk;

    fn view(&self) -> Element<Disk> {
        col![
            button(Disk::Erase).destructive().hold(Duration::from_secs(1)),
            button(Disk::Locked).hold(Duration::from_secs(1)),
            button(Disk::Delete),
        ]
    }

    fn run(&mut self, _command: Disk, _cx: &mut Cx<Shelf>) {
        self.ran.set(self.ran.get() + 1);
    }

    fn command_state(&self, command: &Disk) -> CommandState {
        match command {
            Disk::Locked => CommandState::unavailable(Text::verbatim("Not now")),
            _ => CommandState::available(),
        }
    }
}

fn shelf() -> (TestApp, Ran) {
    let ran = Ran::default();
    (TestApp::showing(Shelf { ran: Rc::clone(&ran) }), ran)
}

fn middle(app: &mut TestApp) -> (f64, f64) {
    let [left, top, width, height] = app.find(Role::Button, "Erase").place().expect("a place");
    (f64::from(left) + f64::from(width) / 2.0, f64::from(top) + f64::from(height) / 2.0)
}

const HALF: Duration = Duration::from_millis(500);

#[test]
fn a_held_button_runs_once_the_press_lasted_long_enough() {
    let (mut app, ran) = shelf();
    let at = middle(&mut app);
    app.press_at(at);
    app.advance(HALF);
    assert_eq!(ran.get(), 0);
    app.advance(HALF);
    assert_eq!(ran.get(), 1);
    app.advance(Duration::from_secs(5));
    app.release_at(at);
    assert_eq!(ran.get(), 1, "one hold runs it once");
}

#[test]
fn letting_go_early_or_moving_off_sends_nothing() {
    let (mut app, ran) = shelf();
    let at = middle(&mut app);
    app.press_at(at);
    app.advance(HALF);
    app.release_at(at);
    app.advance(Duration::from_secs(2));
    assert_eq!(ran.get(), 0);
    app.press_at(at);
    app.advance(HALF);
    app.drag_to((at.0, at.1 + 200.0));
    app.advance(Duration::from_secs(2));
    app.release_at((at.0, at.1 + 200.0));
    assert_eq!(ran.get(), 0);
}

#[test]
fn enter_or_space_held_runs_it_and_escape_takes_it_back() {
    let (mut app, ran) = shelf();
    for key in ["Enter", "Space"] {
        app.key_down(key);
        app.advance(Duration::from_secs(1));
        app.key_up(key);
    }
    assert_eq!(ran.get(), 2);
    app.key_down("Enter");
    app.advance(HALF);
    app.press("Escape");
    app.advance(Duration::from_secs(2));
    app.key_up("Enter");
    assert_eq!(ran.get(), 2);
}

#[test]
fn losing_the_focus_takes_the_press_back() {
    let (mut app, ran) = shelf();
    app.key_down("Enter");
    app.advance(HALF);
    app.press("Tab");
    app.advance(Duration::from_secs(2));
    app.key_up("Enter");
    assert_eq!(ran.get(), 0);
}

#[test]
fn the_reader_is_asked_a_question_in_place_of_holding() {
    let (mut app, ran) = shelf();
    app.find(Role::Button, "Erase").perform(Action::Default);
    assert_eq!(ran.get(), 0);
    app.click(Role::Button, "Cancel");
    assert_eq!(ran.get(), 0);
    app.find(Role::Button, "Erase").perform(Action::Default);
    app.advance(Duration::from_secs(1));
    app.within(Role::AlertDialog, "Erase?").find(Role::Button, "Erase").perform(Action::Default);
    assert_eq!(ran.get(), 1);
}

/// Its access key stands for a press that nobody holds.
#[test]
fn the_access_key_of_a_held_button_asks_the_question() {
    let (mut app, ran) = shelf();
    app.press("Alt+E");
    assert_eq!(ran.get(), 0, "a tap of a key is no hold");
    app.within(Role::AlertDialog, "Erase?").find(Role::Button, "Erase").perform(Action::Default);
    assert_eq!(ran.get(), 1);
}

/// A program that was busy as the person let go has the release still to
/// hear when the clock says that the hold is over.
#[test]
fn a_tick_that_comes_late_leaves_the_end_of_the_hold_to_the_next() {
    let mut in_time = Holding::new(Held::Pointer, Duration::ZERO, HALF, true);
    while in_time.due < HALF {
        assert!(!in_time.tick(in_time.due));
    }
    assert!(in_time.tick(HALF));

    let late = Duration::from_secs(9);
    let mut holding = Holding::new(Held::Pointer, Duration::ZERO, HALF, false);
    assert!(!holding.tick(late), "the release may wait behind this tick");
    assert_eq!(holding.due, late, "it is asked again at once");
    assert!(holding.tick(late), "nothing waited, so it was held");
}

#[test]
fn a_held_button_says_so_and_one_that_cannot_run_takes_no_press() {
    let (mut app, ran) = shelf();
    assert_eq!(app.find(Role::Button, "Erase").description(), "Hold to Erase");
    assert!(!app.find(Role::Button, "Locked").is_enabled());
    app.press("Tab");
    assert!(app.find(Role::Button, "Delete all").has_focus(), "the locked button is no stop");
    assert_eq!(ran.get(), 0);
}

#[test]
fn a_held_button_asks_for_no_clock_between_holds() {
    let view: Element<Disk> = button(Disk::Erase).hold(HALF).into_element();
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(200.0, 60.0));
    assert_eq!(window.widgets_due(), None);
}

/// The words on a destructive face, at rest, pressed and held, keep 4.5:1.
#[test]
fn the_words_on_a_red_ground_stay_readable() {
    for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
        let tokens = tokens(scheme);
        let solid = |token| {
            let color = tokens.color(token);
            Color::rgb8(color.red, color.green, color.blue)
        };
        let (red, ground, text) = (solid(Token::Bad), solid(Token::BadSoft), solid(Token::Text));
        // A button that is held shows its pointed-at face under the fill.
        for (face, held) in [(0.0, true), (0.14, true), (0.26, false)] {
            let face = Color::mix(ground, red, face);
            assert!(text.contrast(face) >= 4.5, "{scheme:?}: {}", text.contrast(face));
            let filled = Color::mix(face, red, 0.45);
            let ink = text.contrast(filled);
            assert!(!held || ink >= 4.5, "{scheme:?} held: {ink}");
        }
    }
}

#[test]
fn held_and_destructive_buttons_in_their_variants() {
    let view: Element<Disk> = col![
        button(Disk::Delete),
        button(Disk::Erase).destructive().hold(Duration::from_secs(1)),
        button(Disk::Erase).primary(),
    ]
    .padding(8.0)
    .spacing(7.0);
    sheets_with("button_destructive", Size::new(130.0, 120.0), &view, false);
}

/// The words of a button that warns keep 4.5:1 in the warning's color at rest,
/// and in the text's while it is pointed at or pressed.
#[test]
fn the_words_of_a_button_that_warns_stay_readable() {
    for scheme in [Scheme::Dark, Scheme::Light] {
        let tokens = tokens(scheme);
        let solid = |color: dukui_tokens::Color| Color::rgb8(color.red, color.green, color.blue);
        let [text, warn, pane] =
            [Token::Text, Token::Warn, Token::Pane].map(|token| solid(tokens.color(token)));
        for (face, ink) in [("fill", warn), ("hover", text), ("pressed", text)] {
            for stop in 1..=4 {
                let name = format!("button.{face}.{stop}");
                let fill = tokens.color_named(&name).unwrap();
                let over = Color::mix(pane, solid(fill), f32::from(fill.alpha) / 255.0);
                assert!(ink.contrast(over) >= 4.5, "{scheme:?} {name}: {}", ink.contrast(over));
            }
        }
    }
}

#[test]
fn a_button_that_warns_beside_a_plain_and_a_red_one() {
    let view: Element<Disk> =
        col![button(Disk::Erase), button(Disk::Erase).warns(), button(Disk::Delete),]
            .padding(8.0)
            .spacing(7.0);
    sheets_with("button_warns", Size::new(130.0, 120.0), &view, false);
}

#[test]
fn a_sign_stands_for_the_label_of_a_button_and_keeps_its_name() {
    let view: Element<Disk> = col![
        row![
            button(Disk::Erase).sign(Sign::Up),
            button(Disk::Erase).sign(Sign::Down),
            button(Disk::Erase).sign(Sign::Cross).flat(),
        ],
        row![button(Disk::Locked).sign(Sign::Up), button(Disk::Locked).sign(Sign::Cross).flat()],
    ]
    .padding(8.0)
    .spacing(7.0);
    sheets_with("button_sign", Size::new(100.0, 74.0), &view, false);
    let mut app = TestApp::showing(Signs);
    app.click(Role::Button, "Delete all");
    app.hover(Role::Button, "Delete all");
    app.advance(Duration::from_secs(2));
    assert_eq!(app.surfaces().len(), 1, "its label is its tip");
}

struct Signs;

impl Component for Signs {
    type Command = Disk;

    fn view(&self) -> Element<Disk> {
        button(Disk::Delete).sign(Sign::Cross).flat().into_element()
    }

    fn run(&mut self, _command: Disk, _cx: &mut Cx<Signs>) {}
}

/// A command with the standard one it handles, and the same with the icon
/// written out.
#[derive(Clone, Debug, PartialEq)]
struct Previous {
    with_icon: bool,
}

impl Commands for Previous {
    fn id(&self) -> &'static str {
        "page.previous"
    }

    fn attributes(&self) -> Attributes {
        let standard = Attributes::new().standard("navigate.back");
        if self.with_icon { standard.icon("go-previous") } else { standard }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Back"))
    }
}

struct Turning(bool);

impl Component for Turning {
    type Command = Previous;

    fn view(&self) -> Element<Previous> {
        button(Previous { with_icon: self.0 }).icon_only().into_element()
    }

    fn run(&mut self, _command: Previous, _cx: &mut Cx<Turning>) {}
}

#[test]
fn a_button_of_a_standard_command_shows_its_icon() {
    let drawn = |with_icon| {
        let mut window = WindowTree::new(Env::for_tests());
        window.show(&Turning(with_icon).view().node);
        window.layout(Size::new(40.0, 40.0));
        crate::controls::tests::pixels(&mut window, 40, 40)
    };
    assert_eq!(drawn(false), drawn(true));
}
