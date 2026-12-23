// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person drags, and what they choose in the lists and menus they
//! opened, right after a client's command changed the window: it goes on,
//! but for a choice that a client put where another was.

use dukui_platform::{Headless, Key, Modifiers, Named, PointerKind};
use serde_json::json;

use super::AppHost;
use super::guard_tests::{PRESS, RELEASE, REST, called, click, point, press, read_press};
use super::service_tests::{app, connect, open, pass, settle};
use super::surfaces::FIRST;
use crate::actions::link::Far;
use crate::layout::Point;
use crate::window::Window;
use crate::{
    Commands, Component, Cx, Element, IntoElement as _, Suggestion, Text, choice, col, menu,
    search_field, slider, text,
};

/// Controls that a drag or a list over the window changes.
struct Desk {
    note: String,
    level: u32,
    size: u32,
    query: String,
    /// What the field suggests.
    names: Vec<String>,
    picked: Vec<String>,
}

#[derive(Commands)]
#[commands(component = Desk, prefix = "desk")]
enum DeskCommand {
    /// Writes a note.
    Note { note: String },
    /// Shows other names.
    Name { names: Vec<String> },
    /// Sets the level.
    Level(u32),
    /// Sets the size.
    Size(u32),
    /// Looks for a name.
    #[command(view)]
    Query(String),
    /// Picks a name.
    Pick { name: String },
}

impl Desk {
    fn suggest(&self, _: &str) -> Vec<Suggestion<DeskCommand>> {
        let pick = |name: &String| DeskCommand::Pick { name: name.clone() };
        self.names.iter().map(|name| Suggestion::new(name.clone()).command(pick(name))).collect()
    }
}

impl Component for Desk {
    type Command = DeskCommand;

    fn view(&self) -> Element<DeskCommand> {
        col![
            text(Text::data(&self.note)),
            slider(self.level, DeskCommand::Level).range(0..=100),
            choice(self.size, DeskCommand::Size)
                .of([1, 2, 3])
                .label(|size| Text::data(&size.to_string()))
                .combo(),
            search_field(&self.query, DeskCommand::Query).suggestions(Desk::suggest),
            menu::menu_button(
                Text::verbatim("Pick"),
                menu![
                    Text::verbatim("Pick"),
                    menu::item(DeskCommand::Pick { name: "menu".into() })
                ],
            ),
        ]
        .into_element()
    }

    fn run(&mut self, command: DeskCommand, _: &mut Cx<Desk>) {
        match command {
            DeskCommand::Note { note } => self.note = note,
            DeskCommand::Name { names } => self.names = names,
            DeskCommand::Level(level) => self.level = level,
            DeskCommand::Size(size) => self.size = size,
            DeskCommand::Query(query) => self.query = query,
            DeskCommand::Pick { name } => self.picked.push(name),
        }
    }
}

const SLIDER: usize = 1;
const COMBO: usize = 2;
const FIELD: usize = 3;
const MENU: usize = 4;

/// The app with a desk, and the service.
fn desk() -> (AppHost<Headless>, Far) {
    let mut host = app();
    let names = ["Ann", "Bea", "Cy"].map(str::to_owned).to_vec();
    open(
        &mut host,
        Window::new(Desk {
            note: String::new(),
            level: 0,
            size: 1,
            query: String::new(),
            names,
            picked: Vec::new(),
        }),
    );
    let (far, _) = connect(&mut host);
    settle(&mut host);
    pass(REST);
    (host, far)
}

fn with_desk<T: 'static>(host: &mut AppHost<Headless>, read: impl FnOnce(&Desk) -> T) -> T {
    let root = host.windows[0].root;
    host.app.runtime.with_component(root, |desk| read(desk.downcast_ref().unwrap())).unwrap()
}

/// The middle of the desk's control `nth`.
fn middle(host: &AppHost<Headless>, nth: usize) -> Point {
    host.windows[0].tree.place_of(&[0, nth]).unwrap().center()
}

/// Turns `host` until what the person opened has been given its place.
fn opens(host: &mut AppHost<Headless>) {
    settle(host);
    host.turn().unwrap();
    settle(host);
}

/// The person clicks the row `row` of the list or menu that is open.
fn choose(host: &mut AppHost<Headless>, row: usize) {
    let (popup, corner) = host.windows[0].last_popup().expect("a popup is open");
    let place = host.windows[0].tree.place_of(&[FIRST, 0, row]).unwrap().center();
    let at = Point::new(place.x - corner.x, place.y - corner.y);
    point(host, (popup, at), PRESS);
    point(host, (popup, at), RELEASE);
}

#[test]
fn a_drag_that_began_in_a_control_goes_on_wherever_the_pointer_is() {
    let (mut host, mut far) = desk();
    let window = host.windows[0].id;
    let place = host.windows[0].tree.place_of(&[0, SLIDER]).unwrap();
    point(&mut host, (window, place.center()), PRESS);
    pass(REST);
    called(&mut host, &mut far, "desk.note", json!({ "note": "Two\nlines" }));
    let below = Point::new(place.right(), place.bottom() + 200.0);
    point(&mut host, (window, below), PointerKind::Move);
    assert_eq!(with_desk(&mut host, |desk| desk.level), 100);
}

#[test]
fn a_choice_in_what_the_person_opened_goes_through() {
    let (mut host, mut far) = desk();
    // Each note is of another height, and moves the control that opened
    // the list.
    for (control, row, note) in [(COMBO, 2, "Two\nlines"), (MENU, 0, "One")] {
        let at = middle(&host, control);
        click(&mut host, at);
        opens(&mut host);
        pass(REST);
        called(&mut host, &mut far, "desk.note", json!({ "note": note }));
        assert_ne!(middle(&host, control), at);
        choose(&mut host, row);
        settle(&mut host);
    }
    assert_eq!(with_desk(&mut host, |desk| desk.size), 3);
    assert_eq!(with_desk(&mut host, |desk| desk.picked.clone()), ["menu"]);
}

#[test]
fn a_suggestion_that_a_client_put_where_another_was_is_not_picked() {
    let (mut host, mut far) = desk();
    let field = middle(&host, FIELD);
    click(&mut host, field);
    let alt = Modifiers { alt: true, ..Modifiers::default() };
    press(&mut host, (Key::Named(Named::Down), 108), None, alt);
    opens(&mut host);
    pass(REST);
    called(&mut host, &mut far, "desk.name", json!({ "names": ["Ann", "Dee", "Cy"] }));
    choose(&mut host, 1);
    read_press(&mut host, &[FIRST, 0, 1]);
    assert!(with_desk(&mut host, |desk| desk.picked.is_empty()));
    choose(&mut host, 0);
    assert_eq!(with_desk(&mut host, |desk| desk.picked.clone()), ["Ann"]);
}
