// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A finger that rests on an element with a long press: what is sent and
//! when, the ring that fills meanwhile, and which of a long press and a
//! context menu answers.

use std::cell::RefCell;
use std::time::Duration;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::host::LONG_PRESS;
use crate::layout::Length;
use crate::widget::PointerPhase;
use crate::{
    Attributes, Commands, Component, Cx, Origin, Text, button, canvas, col, context_menu, dialog,
    long_press, long_press_at, menu, pan, text,
};

thread_local! {
    static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<String> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Tile {
    Open,
    Flag,
    /// A long press of the pad, and what its pointer does.
    At(i32, i32),
    Pad(PointerPhase),
    Ask,
    /// Shows something else.
    Look,
}

impl Commands for Tile {
    fn id(&self) -> &'static str {
        match self {
            Tile::Open => "tile.open",
            Tile::Flag => "tile.flag",
            Tile::At(..) => "tile.at",
            Tile::Pad(_) => "tile.pad",
            Tile::Ask => "tile.ask",
            Tile::Look => "tile.look",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Tile::Look => Attributes::new().view(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(if *self == Tile::Flag { "Flag" } else { "Open" }))
    }
}

/// How the tile is given its long press and its menu.
#[derive(Clone, Copy, PartialEq)]
enum Given {
    PressAlone,
    PressFirst,
    MenuFirst,
    /// The tile has the menu, and what is around it the long press.
    PressAround,
}

struct Tiles {
    given: Given,
    asks: bool,
    looks: bool,
}

impl Component for Tiles {
    type Command = Tile;

    fn view(&self) -> Element<Tile> {
        let menu = || context_menu![menu::item(Tile::Flag)];
        let flags = || long_press(Tile::Flag);
        let tile = button(Tile::Open).width(Length::Fixed(80.0)).height(Length::Fixed(40.0));
        let tile = match self.given {
            Given::PressAlone => tile.gesture(flags()),
            Given::PressFirst => tile.gesture(flags()).context_menu(menu()),
            Given::MenuFirst => tile.context_menu(menu()).gesture(flags()),
            Given::PressAround => col![tile.context_menu(menu())].gesture(flags()),
        };
        let pad = canvas(|_, _| {})
            .describe(Text::verbatim("Pad"))
            .on_pointer(|event| Some(Tile::Pad(event.phase())))
            .width(Length::Fixed(100.0))
            .height(Length::Fixed(60.0))
            .gesture(long_press_at(|at| Tile::At(at.x as i32, at.y as i32)));
        col![tile, pad, text(Text::verbatim(if self.looks { "Seen" } else { "Unseen" }))]
            .dialog(self.asks.then(|| dialog(text(Text::verbatim("Sure?"))).button(Tile::Open)))
    }

    fn run(&mut self, command: Tile, _cx: &mut Cx<Tiles>) {
        RAN.with_borrow_mut(|ran| ran.push(format!("{command:?}")));
        self.asks |= command == Tile::Ask;
        self.looks |= command == Tile::Look;
    }
}

fn tiles(given: Given) -> TestApp {
    let mut app = TestApp::showing(Tiles { given, asks: false, looks: false });
    app.settle();
    app
}

/// How full the ring round the finger is.
fn ring(app: &mut TestApp) -> Option<f64> {
    app.engine_mut().host.shown().tree().long_press_share()
}

#[test]
fn a_finger_that_rests_on_an_element_sends_its_command_once_and_is_no_tap() {
    let mut app = tiles(Given::PressAlone);
    app.tap(Role::Button, "Open");
    assert_eq!(ran(), ["Open"]);
    app.long_press(Role::Button, "Open");
    assert_eq!(ran(), ["Flag"]);
}

#[test]
fn a_ring_fills_while_the_finger_rests_and_a_tap_shows_none() {
    let mut app = tiles(Given::PressAlone);
    let at = app.middle_of(Role::Button, "Open");
    app.touch(at, true);
    app.advance(Duration::from_millis(100));
    assert_eq!(ring(&mut app), None, "a tap is over by then");
    app.advance(Duration::from_millis(150));
    let half = ring(&mut app).expect("it shows");
    assert!((half - 0.5).abs() < 0.04, "{half}");
    app.advance(Duration::from_millis(200));
    assert!(ring(&mut app) > Some(0.85));
    app.touch(at, false);
    assert_eq!((ring(&mut app), ran()), (None, vec!["Open".to_owned()]));
    app.touch(at, true);
    app.advance(LONG_PRESS);
    assert_eq!((ring(&mut app), ran()), (None, vec!["Flag".to_owned()]), "before the lift");
    app.advance(LONG_PRESS);
    app.touch(at, false);
    assert_eq!(ran(), Vec::<String>::new());
}

#[test]
fn an_element_with_a_menu_has_its_long_press_in_whichever_order_they_are_given() {
    for given in [Given::PressFirst, Given::MenuFirst] {
        let mut app = tiles(given);
        app.long_press(Role::Button, "Open");
        assert_eq!(ran(), ["Flag"]);
        app.expect_none(Role::MenuItem, "Flag");
    }
}

#[test]
fn a_menu_nearer_to_the_finger_opens_in_place_of_a_long_press() {
    let mut app = tiles(Given::PressAround);
    app.long_press(Role::Button, "Open");
    app.expect(Role::MenuItem, "Flag");
    assert_eq!(ran(), Vec::<String>::new());
}

#[test]
fn a_long_press_says_where_on_the_element_the_finger_rests() {
    let mut app = tiles(Given::PressAlone);
    app.long_press(Role::Image, "Pad");
    assert_eq!(ran(), ["Pad(Down)", "Pad(Cancel)", "At(50, 30)"]);
}

#[test]
fn a_dialog_that_opens_ends_a_long_press_and_its_ring() {
    let mut app = tiles(Given::PressAlone);
    let at = app.middle_of(Role::Button, "Open");
    app.touch(at, true);
    app.advance(LONG_PRESS / 2);
    app.run(Tile::Ask);
    assert_eq!(ring(&mut app), None);
    app.advance(LONG_PRESS);
    assert_eq!(ran(), ["Ask"]);
}

#[test]
fn a_long_press_does_nothing_right_after_a_client_changed_the_view() {
    let mut app = tiles(Given::PressAlone);
    let at = app.middle_of(Role::Button, "Open");
    app.touch(at, true);
    app.advance(LONG_PRESS / 2);
    app.send_as(Tile::Look, Origin::client("Terminal"));
    app.advance(LONG_PRESS / 2);
    assert_eq!(ran(), ["Look"]);
}

#[test]
fn a_second_finger_takes_the_touch_from_what_the_first_was_on() {
    let mut app = tiles(Given::PressAlone);
    let (pad, tile) = (app.middle_of(Role::Image, "Pad"), app.middle_of(Role::Button, "Open"));
    app.touch(pad, true);
    app.touch(tile, true);
    app.settle();
    assert_eq!(ran(), ["Pad(Down)", "Pad(Cancel)"]);
}

struct Shown<F>(F);

impl<F: Fn() -> Element<Tile> + 'static> Component for Shown<F> {
    type Command = Tile;

    fn view(&self) -> Element<Tile> {
        (self.0)()
    }

    fn run(&mut self, _command: Tile, _cx: &mut Cx<Shown<F>>) {}
}

/// What the accessibility check says of the gestures of `view`.
fn lone(view: impl Fn() -> Element<Tile> + 'static) -> Vec<String> {
    let broken = TestApp::showing(Shown(view)).broken_rules(1.0).into_iter();
    broken.filter(|found| found.rule.name() == "gestures").map(|found| found.what).collect()
}

/// A picture that a finger rests on to flag it.
fn flagged() -> Element<Tile> {
    text(Text::verbatim("Tile")).gesture(long_press(Tile::Flag))
}

#[test]
fn a_long_press_needs_a_control_a_menu_or_a_shortcut_that_does_the_same() {
    assert_eq!(
        lone(move || col![flagged(), button(Tile::Open)]),
        [
            "\"Tile\" does something for a finger that rests on it that no control, menu or shortcut \
          the keyboard reaches does"
        ]
    );
    assert_eq!(lone(move || col![flagged(), button(Tile::Flag)]), [""; 0]);
    let menu = || context_menu![menu::item(Tile::Flag)];
    assert_eq!(lone(move || col![flagged().context_menu(menu())]).len(), 1, "no key opens it");
    let tile = || button(Tile::Open).gesture(long_press(Tile::Flag));
    assert_eq!(lone(move || col![tile()]).len(), 1, "a click does another thing");
    assert_eq!(lone(move || col![tile().context_menu(menu())]), [""; 0]);
    let after = move || button(Tile::Open).context_menu(menu()).gesture(long_press(Tile::Flag));
    assert_eq!(lone(move || col![after()]), [""; 0]);
}

#[test]
fn a_pan_and_a_long_press_at_a_place_need_something_there_that_takes_keys() {
    let picture =
        || canvas(|_, _| {}).describe(Text::verbatim("Board")).height(Length::Fixed(60.0));
    let keyed = || canvas(|_, _| {}).describe(Text::verbatim("Board")).on_key(|_| None::<Tile>);
    let at = || long_press_at(|at| Tile::At(at.x as i32, at.y as i32));
    assert_eq!(lone(move || col![picture().gesture(at())]).len(), 1);
    assert_eq!(lone(move || col![keyed().height(Length::Fixed(60.0)).gesture(at())]), [""; 0]);
    let moved = lone(move || col![picture().gesture(pan()), button(Tile::Open)]);
    assert!(matches!(&moved[..], [said] if said.contains("can be taken with the pointer")));
    assert_eq!(lone(move || col![button(Tile::Open)].gesture(pan())), [""; 0]);
    // A pane over the cards hears the pointer for them.
    let pane = || col![].width(Length::Fill).height(Length::Fill).gesture(pan());
    assert_eq!(lone(move || crate::stack![col![button(Tile::Open)], pane()]), [""; 0]);
}
