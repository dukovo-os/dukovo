// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of a window of pages: where the pane, the list and the page stand,
//! by pointer, keys and screen reader, and its pictures.

use crate::access::Role;
use crate::controls::nav::{nav_item, nav_pane};
use crate::controls::{button, choice, divider, text};
use crate::layout::Vector;
use crate::testing::{TestApp, Variants};
use crate::{CommandArg, CommandState, Commands, Component, Cx, Element, IntoElement, Text, col};

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
enum Place {
    Sound,
    Controls,
    /// Longer than the window is high.
    Rules,
}

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
enum Loudness {
    Quiet,
    Medium,
    Loud,
}

#[derive(Commands)]
enum PlaceCommand {
    /// Shows a page.
    Show(Place),
    /// Sets how loud the game is.
    Loudness(Loudness),
    /// Plays a sound.
    Test,
}

struct Window {
    page: Place,
    loudness: Loudness,
    locked: bool,
}

impl Component for Window {
    type Command = PlaceCommand;

    fn view(&self) -> Element<PlaceCommand> {
        let said = Text::verbatim;
        let rows = [
            nav_item("audio-volume-high", said("Sound"), Place::Sound),
            nav_item("input-gaming", said("Controls"), Place::Controls),
            nav_item("help-about", said("Rules"), Place::Rules),
        ];
        let page = match self.page {
            Place::Sound => col![
                text(said("Sound")).title(),
                text(said("Effects")).subheading(),
                choice(self.loudness, PlaceCommand::Loudness).segmented(),
                divider(),
                text(said("How loud the game is beside the music of other apps.")),
                button(PlaceCommand::Test),
            ],
            Place::Controls => col![text(said("Controls")).title()],
            Place::Rules => {
                let line = |at: usize| text(Text::data(&format!("Rule {at}"))).into_element();
                col((1..=40).map(line)).spacing(4.0)
            }
        };
        nav_pane(&self.page, PlaceCommand::Show, rows).beside(page.spacing(14.0)).into_element()
    }

    fn run(&mut self, command: PlaceCommand, _cx: &mut Cx<Window>) {
        match command {
            PlaceCommand::Show(page) => self.page = page,
            PlaceCommand::Loudness(loudness) => self.loudness = loudness,
            PlaceCommand::Test => {}
        }
    }

    fn command_state(&self, command: &PlaceCommand) -> CommandState {
        match command {
            PlaceCommand::Show(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("A game is on"))
            }
            _ => CommandState::available(),
        }
    }
}

fn showing(page: Place, locked: bool) -> TestApp {
    TestApp::showing(Window { page, loudness: Loudness::Medium, locked })
}

fn at(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    app.find(role, name).place().expect("a place")
}

fn focused(app: &mut TestApp) -> String {
    app.focused().map_or_else(String::new, |found| found.text())
}

#[test]
fn the_page_stands_beside_the_pane_and_takes_the_rest() {
    let mut app = showing(Place::Sound, false);
    app.resize(600, 300);
    let [_, _, pane, high] = at(&mut app, Role::Pane, "");
    assert_eq!((pane, high), (180, 300));
    let [x, y, ..] = at(&mut app, Role::Heading, "Sound");
    assert_eq!((x, y), (180 + 24, 18));
    app.expect_none(Role::ComboBox, "Pages");
    app.click(Role::ListItem, "Controls");
    app.expect(Role::Heading, "Controls");
}

#[test]
fn a_narrow_window_has_the_pages_in_a_list_above_the_page() {
    let mut app = showing(Place::Sound, false);
    app.resize(479, 300);
    app.expect_none(Role::ListItem, "Controls");
    let [x, y, _, list] = at(&mut app, Role::ComboBox, "Pages");
    assert_eq!((x, y), (11, 11));
    assert_eq!(at(&mut app, Role::Heading, "Sound")[1], 11 + list + 11 + 18);
    // It is the one stop of the pages, and picks one with the keys.
    assert_eq!(focused(&mut app), "Pages");
    app.press("Down");
    app.press("Down");
    app.press("Enter");
    app.expect(Role::Heading, "Controls");
}

#[test]
fn another_page_begins_at_its_top() {
    let mut app = showing(Place::Rules, false);
    app.resize(600, 300);
    let first = at(&mut app, Role::Label, "Rule 1")[1];
    app.scroll(Role::Label, "Rule 5", Vector::new(0.0, 200.0));
    assert!(at(&mut app, Role::Label, "Rule 1")[1] < first, "it has scrolled");
    app.click(Role::ListItem, "Controls");
    app.click(Role::ListItem, "Rules");
    assert_eq!(at(&mut app, Role::Label, "Rule 1")[1], first);
}

#[test]
fn a_window_whose_pages_can_not_be_chosen_says_why() {
    let mut app = showing(Place::Sound, true);
    app.resize(600, 300);
    assert_eq!(app.find(Role::List, "Pages").reason(), "A game is on");
    app.click(Role::ListItem, "Controls");
    app.expect(Role::Heading, "Sound");
    // The keys go straight to the page.
    assert_eq!(focused(&mut app), "Medium");
}

#[test]
fn a_window_of_pages_in_its_variants() {
    let mut app = showing(Place::Sound, false);
    app.resize(560, 260);
    app.snapshot_in("nav-pages", Variants::ALL);
    app.resize(300, 280);
    app.snapshot_in("nav-pages-narrow", Variants::DEFAULT);
}

#[test]
fn the_focus_stays_with_the_places_when_the_window_gets_narrow() {
    let mut app = showing(Place::Controls, false);
    app.resize(600, 300);
    let place = focused(&mut app);
    assert_eq!(place, "Controls");
    app.resize(400, 300);
    assert!(app.find(Role::ComboBox, "Pages").has_focus());
    app.resize(600, 300);
    assert_eq!(focused(&mut app), place);
}
