// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `adaptive` and `responsive`: which method shows for which room and
//! idiom, and the system values a view reads.

use super::{Room, adaptive, responsive};
use crate::access::Role;
use crate::deferred::{Idiom, SizeClass};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, NoCommands, Text, button, col,
    search_field, system, text,
};

#[derive(Clone, Debug, PartialEq)]
enum Nothing {}

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

fn label(words: &'static str) -> Element<Nothing> {
    text(Text::verbatim(words)).into_element()
}

/// A window with a layout for each class and one for the couch.
struct Layouts {
    couch: bool,
    expanded: bool,
}

#[allow(clippy::unused_self, reason = "an adaptive method takes the component, as a view does")]
impl Layouts {
    fn one(&self) -> Element<Nothing> {
        label("One pane")
    }

    fn two(&self) -> Element<Nothing> {
        label("Two panes")
    }

    fn three(&self) -> Element<Nothing> {
        label("Three panes")
    }

    fn tiles(&self, class: SizeClass) -> Element<Nothing> {
        label(if class == SizeClass::Regular { "Tiles in a pane" } else { "Tiles" })
    }
}

impl Component for Layouts {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        let layouts = adaptive(Layouts::one).regular(Layouts::two);
        let layouts = if self.expanded { layouts.expanded(Layouts::three) } else { layouts };
        if self.couch {
            layouts.couch(Layouts::tiles).into_element()
        } else {
            layouts.into_element()
        }
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Layouts>) {
        match command {}
    }
}

fn layouts(couch: bool, expanded: bool) -> TestApp {
    TestApp::showing(Layouts { couch, expanded })
}

#[test]
fn the_method_of_the_rooms_class_is_the_one_that_shows() {
    let mut app = layouts(false, true);
    app.resize(500, 400);
    app.expect(Role::Label, "One pane");
    app.resize(800, 400);
    app.expect(Role::Label, "Two panes");
    app.expect_none(Role::Label, "One pane");
    app.resize(1300, 400);
    app.expect(Role::Label, "Three panes");
}

#[test]
fn a_class_without_a_method_uses_the_next_smaller_classs() {
    let mut app = layouts(false, false);
    app.resize(1300, 400);
    app.expect(Role::Label, "Two panes");
    app.resize(500, 400);
    app.expect(Role::Label, "One pane");
}

#[test]
fn a_couch_method_wins_in_a_regular_room_and_wider_and_not_in_a_compact_one() {
    let mut app = layouts(true, true);
    app.resize(1300, 700);
    app.expect(Role::Label, "Three panes");
    app.set_idiom(Idiom::Couch);
    // 175 percent text: 1300 points are 742 logical pixels.
    app.expect(Role::Label, "Tiles in a pane");
    app.resize(2200, 700);
    app.expect(Role::Label, "Tiles");
    app.resize(900, 700);
    app.expect(Role::Label, "One pane");
    app.set_idiom(Idiom::Desk);
    app.resize(900, 700);
    app.expect(Role::Label, "Two panes");
}

#[test]
fn without_a_couch_method_the_couch_uses_the_class_of_its_larger_text() {
    let mut app = layouts(false, true);
    app.resize(1300, 700);
    app.expect(Role::Label, "Three panes");
    app.set_idiom(Idiom::Couch);
    app.expect(Role::Label, "Two panes");
    app.set_idiom(Idiom::Desk);
}

/// A view that reads the window's class and idiom.
struct Reads;

impl Component for Reads {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        let class = match system::size_class() {
            SizeClass::Compact => "compact",
            SizeClass::Regular => "regular",
            _ => "expanded",
        };
        let idiom = if system::idiom() == Idiom::Couch { "couch" } else { "desk" };
        label(Box::leak(format!("{class} {idiom}").into_boxed_str()))
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Reads>) {
        match command {}
    }
}

#[test]
fn a_view_that_reads_the_window_class_is_built_again_when_the_class_changes() {
    let mut app = TestApp::showing(Reads);
    app.expect(Role::Label, "regular desk");
    app.resize(500, 400);
    app.expect(Role::Label, "compact desk");
    app.resize(1300, 400);
    app.expect(Role::Label, "expanded desk");
    app.set_idiom(Idiom::Couch);
    app.expect(Role::Label, "regular couch");
    app.set_idiom(Idiom::Desk);
    app.expect(Role::Label, "expanded desk");
}

/// A player whose layout drops the artwork in a short room.
struct Player;

#[allow(clippy::unused_self, reason = "a responsive method takes the component, as a view does")]
impl Player {
    fn body(&self, room: Room) -> Element<Nothing> {
        if room.height() < 120.0 {
            label("Controls")
        } else {
            col![label("Artwork"), label("Controls")].into_element()
        }
    }
}

impl Component for Player {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        responsive(Player::body)
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Player>) {
        match command {}
    }
}

#[test]
fn a_responsive_layout_is_made_again_when_the_rooms_height_changes() {
    let mut app = TestApp::showing(Player);
    app.expect(Role::Label, "Artwork");
    app.resize(640, 100);
    app.expect_none(Role::Label, "Artwork");
    app.expect(Role::Label, "Controls");
    app.resize(640, 300);
    app.expect(Role::Label, "Artwork");
}

#[test]
fn a_room_says_its_size_and_its_class() {
    let room = Room::new(Size::new(700.0, 90.0));
    assert_eq!((room.width(), room.height()), (700.0, 90.0));
    assert_eq!(room.size(), Size::new(700.0, 90.0));
    assert_eq!(room.class(), SizeClass::Regular);
    assert_eq!(Room::new(Size::new(599.0, 90.0)).class(), SizeClass::Compact);
}

/// A page that says the scale of its room.
struct Scaled;

impl Component for Scaled {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        responsive(|_: &Scaled, room: Room| text(format!("Scale {}", room.scale())).into_element())
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Scaled>) {
        match command {}
    }
}

#[test]
fn a_room_has_the_scale_of_the_display_and_of_the_text() {
    let mut app = TestApp::showing(Scaled);
    app.expect(Role::Label, "Scale 1");
    app.set_scale(2.0);
    app.expect(Role::Label, "Scale 2");
    app.set_text_size(150);
    app.expect(Role::Label, "Scale 3");
}

#[derive(Clone, Debug, PartialEq)]
enum Find {
    Look,
    Query(String),
}

impl Commands for Find {
    fn id(&self) -> &'static str {
        match self {
            Find::Look => "finder.look",
            Find::Query(_) => "finder.query",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Find::Look => Text::verbatim("Look"),
            Find::Query(_) => Text::verbatim("Search"),
        })
    }
}

impl crate::SetsValue<String> for Find {
    fn with_value(self, value: String) -> Find {
        match self {
            Find::Query(_) => Find::Query(value),
            other => panic!("{other:?} has no text"),
        }
    }
}

/// A window whose search field is in its adaptive content, which a button
/// asks the focus for by name.
struct Finder {
    query: String,
}

impl Finder {
    fn panes(&self) -> Element<Find> {
        search_field(&self.query, Find::Query).id("search").into_element()
    }
}

impl Component for Finder {
    type Command = Find;

    fn view(&self) -> Element<Find> {
        col![button(Find::Look), adaptive(Finder::panes).into_element()].into_element()
    }

    fn run(&mut self, command: Find, cx: &mut Cx<Finder>) {
        match command {
            Find::Look => cx.focus("search"),
            Find::Query(query) => self.query = query,
        }
    }
}

#[test]
fn a_focus_the_component_asks_for_reaches_a_control_the_host_built_later() {
    let mut app = TestApp::showing(Finder { query: String::new() });
    app.click(Role::Button, "Look");
    assert!(app.focused().is_some(), "something has the focus");
    app.type_text("abc");
    assert_eq!(app.find(Role::SearchField, "Search").value(), "abc");
}

#[test]
fn a_change_of_idiom_alone_builds_the_layout_again() {
    let mut app = layouts(true, true);
    // 2200 points are an expanded room at the desk and, at 175 percent
    // text, at the couch too.
    app.resize(2200, 700);
    app.expect(Role::Label, "Three panes");
    app.set_idiom(Idiom::Couch);
    app.expect(Role::Label, "Tiles");
    app.set_idiom(Idiom::Desk);
    app.expect(Role::Label, "Three panes");
}

/// A list whose rows each lay out by their room.
struct Rows {
    items: Vec<u32>,
}

impl Rows {
    fn items(&self) -> &[u32] {
        &self.items
    }
}

impl Component for Rows {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        crate::list(Rows::items, |_: &Rows, item: &u32| {
            let item = *item;
            responsive(move |_: &Rows, room: Room| {
                let fits = if room.width() >= 300.0 { "wide" } else { "narrow" };
                label(if item == 0 { fits } else { "other" })
            })
        })
        .into_element()
    }

    fn run(&mut self, command: Nothing, _: &mut Cx<Rows>) {
        match command {}
    }
}

#[test]
fn a_responsive_row_of_a_list_is_built_for_its_room() {
    let mut app = TestApp::showing(Rows { items: vec![0, 1] });
    app.expect(Role::ListItem, "wide");
    app.resize(200, 400);
    app.expect(Role::ListItem, "narrow");
}

/// A list in a page that is made for its room, with rows as wide as there is
/// room for.
struct Page {
    items: Vec<u32>,
}

impl Page {
    fn items(&self) -> &[u32] {
        &self.items
    }

    #[allow(clippy::unused_self, reason = "a responsive method takes the component")]
    fn page(&self, room: Room) -> Element<NoCommands> {
        let wide = room.width() >= 300.0;
        crate::list(Page::items, move |_: &Page, _: &u32| {
            let (words, width) = if wide { ("wide", 290.0) } else { ("narrow", 90.0) };
            crate::row![text(Text::verbatim(words)).width(crate::widget::Length::Fixed(width))]
        })
        .into_element()
    }
}

impl Component for Page {
    type Command = NoCommands;

    fn view(&self) -> Element<NoCommands> {
        responsive(Page::page)
    }

    fn run(&mut self, command: NoCommands, _: &mut Cx<Page>) {
        match command {}
    }
}

#[test]
fn a_list_in_a_responsive_page_has_rows_for_the_new_room_and_nothing_is_said_of_the_old_ones() {
    let mut app = TestApp::showing(Page { items: vec![0] });
    app.resize(400, 300);
    app.expect(Role::ListItem, "wide");
    crate::log::take();
    app.resize(200, 300);
    app.expect(Role::ListItem, "narrow");
    app.expect_none(Role::ListItem, "wide");
    let said = crate::log::take();
    assert!(said.is_empty(), "{said:?}");
}
