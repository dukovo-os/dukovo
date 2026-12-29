// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The context menu as the screen reader finds it: on the element that has
//! it, on each row of a list that has one and on each part of a drawing,
//! where the menu that opens is about that row or that part. The Menu key
//! and Shift+F10 open the menu at the part of a drawing that they are on.

use std::cell::RefCell;

use reading::tree::Action as Offered;

use super::super::canvas::CanvasNode;
use crate::access::{Action, Role, State};
use crate::layout::{Length, Point, Rect, Size};
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Selection, SelectionChange, Text,
    button, canvas, col, context_menu, list, menu, row, text,
};

thread_local! {
    static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<String> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Sky {
    Choose(SelectionChange<u8>),
    /// About the star whose number it is, or about none.
    Name(Option<u8>),
    /// What a moon says to the reader's own ask for its menu.
    Rise,
    Clear(bool),
}

impl Commands for Sky {
    fn id(&self) -> &'static str {
        match self {
            Sky::Choose(_) => "sky.choose",
            Sky::Name(_) => "sky.name",
            Sky::Rise => "sky.rise",
            Sky::Clear(_) => "sky.clear",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Sky::Choose(_) => Text::verbatim("Choose"),
            Sky::Name(Some(star)) => Text::from(format!("Name star {star}")),
            Sky::Name(None) => Text::verbatim("Name the sky"),
            Sky::Rise => Text::verbatim("Rise"),
            Sky::Clear(_) => Text::verbatim("Clear"),
        })
    }
}

/// How wide a star is, and how far the next one is from it.
const STAR: f64 = 20.0;
const APART: f64 = 50.0;

/// Three stars and a moon in a drawing, a list of stars, and a group with a
/// button, each with a context menu.
#[derive(Default)]
struct Night {
    chosen: Selection<u8>,
    /// The clouds are gone, and nothing can be done with them.
    is_clear: bool,
}

impl Night {
    #[allow(clippy::unused_self, reason = "a context menu's signature")]
    fn of_sky(&self, press: Option<Point>) -> menu::ContextMenu<Sky> {
        let star = press.map(|at| (at.x / APART) as u8);
        context_menu![menu::item(Sky::Name(star))]
    }

    fn of_list(&self) -> menu::ContextMenu<Sky> {
        context_menu![menu::item(Sky::Name(
            [7, 8, 9].into_iter().find(|star| self.chosen.contains(star))
        ))]
    }
}

fn place(at: u8) -> Rect {
    Rect::new(Point::new(f64::from(at) * APART, 10.0), Size::new(STAR, STAR))
}

impl Component for Night {
    type Command = Sky;

    fn view(&self) -> Element<Sky> {
        let star = |at: u8| {
            CanvasNode::new(place(at), Role::ListItem)
                .name(Text::from(format!("Star {at}")))
                .states((at == 1).then_some(State::Focused))
        };
        let moon = CanvasNode::new(place(3), Role::ListItem)
            .name(Text::verbatim("Moon"))
            .actions([(Action::ShowMenu, Sky::Rise)]);
        let drawing = canvas(|_, _| ())
            .redraw_when(&())
            .accessible([star(0), star(1), star(2), moon])
            .focusable()
            .width(Length::Fixed(200.0))
            .height(Length::Fixed(60.0));
        let stars = |_: &Night| vec![7_u8, 8, 9];
        let line = |_: &Night, star: &u8| text(Text::from(format!("Row {star}")));
        col![
            drawing.context_menu(Night::of_sky).accessible_name(Text::verbatim("Sky")),
            list(stars, line)
                .selection(&self.chosen, Sky::Choose)
                .context_menu(Night::of_list)
                .accessible_name(Text::verbatim("Stars"))
                .height(Length::Fixed(120.0)),
            list(
                |_: &Night| vec![1_u8, 2],
                |_: &Night, planet: &u8| {
                    let words = Text::from(format!("Planet {planet}"));
                    let star = Sky::Name(Some(*planet));
                    row![text(words), text(Text::verbatim("in the west"))]
                        .context_menu(context_menu![menu::item(star)])
                        .padding(4.0)
                }
            )
            .accessible_name(Text::verbatim("Planets"))
            .height(Length::Fixed(80.0)),
            row![text(Text::verbatim("Clouds")), button(Sky::Clear(true))]
                .context_menu(context_menu![(!self.is_clear).then(|| menu::item(Sky::Rise))]),
            text(Text::verbatim("Around no menu")),
        ]
    }

    fn run(&mut self, command: Sky, _: &mut Cx<Night>) {
        RAN.with_borrow_mut(|ran| ran.push(format!("{command:?}")));
        match command {
            Sky::Choose(change) => self.chosen.apply(change),
            Sky::Clear(clear) => self.is_clear = clear,
            Sky::Name(_) | Sky::Rise => {}
        }
    }
}

fn night() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Night::default());
    app.resize(400, 400);
    app
}

/// Whether the reader is offered a menu on the element.
fn offers_menu(app: &mut TestApp, role: Role, name: &str) -> bool {
    let id = app.find(role, name).id();
    let node = app.tree().node(id).expect("it was found");
    node.actions.contains(&Offered::ShowMenu)
}

#[test]
fn the_reader_is_offered_a_menu_where_a_press_of_the_second_button_opens_one() {
    let mut app = night();
    for (role, name) in [
        (Role::Group, "Sky"),
        (Role::ListItem, "Star 0"),
        (Role::ListItem, "Moon"),
        (Role::List, "Stars"),
        (Role::ListItem, "Row 8"),
        (Role::Label, "Clouds"),
        (Role::Button, "Clear"),
    ] {
        assert!(offers_menu(&mut app, role, name), "{name}");
    }
    assert!(!offers_menu(&mut app, Role::Label, "Around no menu"));
}

#[test]
fn the_reader_opens_the_menu_of_the_part_of_a_drawing_it_is_on() {
    let mut app = night();
    app.find(Role::ListItem, "Star 2").perform(Action::ShowMenu);
    app.click(Role::MenuItem, "Name star 2");
    assert_eq!(ran(), ["Name(Some(2))"]);
    // About the whole drawing it is as the Menu key asks.
    app.find(Role::Group, "Sky").perform(Action::ShowMenu);
    app.click(Role::MenuItem, "Name the sky");
    assert_eq!(ran(), ["Name(None)"]);
}

#[test]
fn a_part_that_answers_for_its_menu_itself_opens_none() {
    let mut app = night();
    app.find(Role::ListItem, "Moon").perform(Action::ShowMenu);
    assert_eq!(ran(), ["Rise"]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn the_reader_opens_a_list_s_menu_for_the_row_it_is_on() {
    let mut app = night();
    app.find(Role::ListItem, "Row 8").perform(Action::ShowMenu);
    app.click(Role::MenuItem, "Name star 8");
    assert_eq!(ran().last().map(String::as_str), Some("Name(Some(8))"));
}

#[test]
fn a_row_with_a_menu_of_its_own_says_all_of_it_and_opens_that_menu() {
    let mut app = night();
    assert_eq!(app.find(Role::ListItem, "Planet 2").description(), "in the west");
    assert!(offers_menu(&mut app, Role::ListItem, "Planet 2"));
    app.find(Role::ListItem, "Planet 2").perform(Action::ShowMenu);
    app.click(Role::MenuItem, "Name star 2");
    assert_eq!(ran(), ["Name(Some(2))"]);
}

#[test]
fn the_menu_key_and_shift_f10_open_a_drawing_s_menu_at_the_part_the_keyboard_is_on() {
    for by_menu_key in [true, false] {
        let mut app = night();
        let [left, top, _, height] = app.find(Role::ListItem, "Star 1").place().expect("it shows");
        app.find(Role::Group, "Sky").perform(Action::Focus);
        if by_menu_key {
            app.press_key(&dukui_platform::Key::Named(dukui_platform::Named::ContextMenu), 127);
        } else {
            app.press("Shift+F10");
        }
        app.expect(Role::MenuItem, "Name the sky");
        let surfaces = app.surfaces();
        let area = surfaces[0].1.expect("the window server placed it");
        assert_eq!((area.x, area.y), (left, top + height), "under the star");
    }
}

#[test]
fn a_menu_with_nothing_in_it_is_offered_to_nobody() {
    let mut app = night();
    app.click(Role::Button, "Clear");
    assert!(!offers_menu(&mut app, Role::Label, "Clouds"));
}
