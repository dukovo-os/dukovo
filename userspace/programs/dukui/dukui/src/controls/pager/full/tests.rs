// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of a pager of pictures that open large: what opens and closes them,
//! where the keyboard is meanwhile, and when a key or a swipe moves the
//! picture and when it turns the page.

use std::time::Duration;

use crate::access::{Action, Role};
use crate::command::SetsValue;
use crate::controls::zoomable::tests::checks;
use crate::element::{Element, IntoElement};
use crate::layout::{Length, Space, Transform, Vector};
use crate::testing::{TestApp, Variants};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Text, button, col, full_view, pager, stack,
    zoomable,
};

#[derive(Clone, Debug, PartialEq)]
enum Look {
    Zoom(Transform),
    Show(u32),
    Open(bool),
    Press,
}

impl Commands for Look {
    fn id(&self) -> &'static str {
        match self {
            Look::Zoom(_) => "look.zoom",
            Look::Show(_) => "look.show",
            Look::Open(true) => "look.open",
            Look::Open(false) => "look.close",
            Look::Press => "look.press",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Look::Zoom(_) => "Picture",
            Look::Show(_) => "Show",
            Look::Open(true) => "Open",
            Look::Open(false) => "Close",
            Look::Press => "Press",
        }))
    }
}

impl SetsValue<Transform> for Look {
    fn with_value(self, view: Transform) -> Look {
        match self {
            Look::Zoom(_) => Look::Zoom(view),
            other => other,
        }
    }
}

impl SetsValue<u32> for Look {
    fn with_value(self, page: u32) -> Look {
        match self {
            Look::Show(_) => Look::Show(page),
            other => other,
        }
    }
}

/// Three pictures on a page that open large.
#[derive(Default)]
struct Album {
    view: Transform,
    page: u32,
    large: bool,
    refused: bool,
}

impl Album {
    fn picture(&self, _: u32) -> Element<Look> {
        zoomable(checks(), &self.view, Look::Zoom).into_element()
    }
}

impl Component for Album {
    type Command = Look;

    fn view(&self) -> Element<Look> {
        let row = pager(self.page, 3, Look::Show, |_: &Album, _| checks())
            .opens(Look::Open(true))
            .dots(true)
            .height(Length::Fixed(120.0));
        let large = self.large.then(|| {
            let pictures = pager(self.page, 3, Look::Show, Self::picture).dots(true);
            full_view(pictures, Look::Open(false))
        });
        stack![col![row, button(Look::Press)].padding(Space::Margin), large]
    }

    fn run(&mut self, command: Look, _: &mut Cx<Album>) {
        match command {
            Look::Zoom(view) => self.view = view,
            Look::Show(page) => {
                self.page = page;
                self.view = Transform::default();
            }
            Look::Open(large) => {
                self.large = large;
                self.view = Transform::default();
            }
            Look::Press => {}
        }
    }

    fn command_state(&self, command: &Look) -> CommandState {
        if self.refused && matches!(command, Look::Open(true)) {
            CommandState::unavailable(Text::verbatim("The pictures are still loading."))
        } else {
            CommandState::available()
        }
    }
}

fn shown(album: Album) -> TestApp {
    let mut app = TestApp::showing(album);
    app.resize(400, 300);
    app.settle();
    app
}

fn zoom(app: &mut TestApp) -> String {
    app.find(Role::Group, "Picture").value()
}

#[test]
fn a_pager_turns_the_page_only_where_the_picture_cannot_move() {
    let mut app = shown(Album { large: true, ..Album::default() });
    app.find(Role::Group, "Picture").perform(Action::Focus);
    app.press("Ctrl+=");
    app.settle();
    // The picture is at its edge after this, and the next key turns.
    app.press("Right");
    app.expect(Role::Group, "Page 1 of 3");
    app.press("Right");
    app.expect(Role::Group, "Page 2 of 3");
    assert_eq!(zoom(&mut app), "100%", "a new page shows the whole of its picture");
    app.press("Right");
    app.expect(Role::Group, "Page 3 of 3");
}

#[test]
fn a_swipe_goes_on_to_the_pager_past_the_edge() {
    let view = Transform { scale: 2.0, ..Transform::default() };
    let mut app = shown(Album { view, large: true, ..Album::default() });
    let [_, _, width, _] = app.find(Role::Image, "Squares").place().expect("it shows");
    let more = f64::from(width) / 4.0;
    app.scroll(Role::Image, "Squares", Vector::new(more, 0.0));
    app.expect(Role::Group, "Page 1 of 3");
    app.scroll(Role::Image, "Squares", Vector::new(100.0, 0.0));
    app.expect(Role::Group, "Page 2 of 3");
    app.advance(Duration::from_secs(1));
    app.scroll(Role::Image, "Squares", Vector::new(100.0, 0.0));
    app.expect(Role::Group, "Page 3 of 3");
}

#[test]
fn a_press_on_a_picture_opens_it_large_and_escape_goes_back() {
    let mut app = shown(Album::default());
    app.click(Role::Button, "Next");
    app.click(Role::Image, "Squares");
    app.settle();
    // The keyboard is in the picture at once, and nothing under it is there.
    assert!(app.find(Role::Group, "Picture").has_focus());
    app.expect_none(Role::Button, "Press");
    app.expect(Role::Group, "Page 2 of 3");
    app.check_accessibility();
    app.press("Ctrl+=");
    assert_eq!(zoom(&mut app), "141%");
    app.press("Escape");
    app.expect(Role::Button, "Press");
    app.expect_none(Role::Group, "Picture");
}

#[test]
fn the_large_pictures_turn_by_the_keys_and_the_buttons() {
    let mut app = shown(Album::default());
    app.find(Role::Group, "Page 1 of 3").perform(Action::Focus);
    app.press("Enter");
    app.settle();
    app.press("Right");
    app.expect(Role::Group, "Page 2 of 3");
    app.settle();
    app.press("Right");
    app.expect(Role::Group, "Page 3 of 3");
    app.click(Role::Button, "Previous");
    app.expect(Role::Group, "Page 2 of 3");
    app.click(Role::Button, "Close");
    app.expect(Role::Button, "Press");
}

#[test]
fn the_reader_opens_a_picture_large() {
    let mut app = shown(Album::default());
    app.find(Role::Group, "Page 1 of 3").perform(Action::Default);
    app.expect(Role::Group, "Picture");
}

#[test]
fn a_press_beside_the_page_or_on_a_dot_opens_nothing() {
    let mut app = shown(Album::default());
    let [x, y, width, height] = app.find(Role::Group, "Page 1 of 3").place().expect("it shows");
    let (middle, foot) = (f64::from(x + width / 2), f64::from(y + height) - 9.0);
    app.tap_at((middle, foot));
    app.expect(Role::Group, "Page 2 of 3");
    app.tap_at((f64::from(x) + 60.0, f64::from(y) + 20.0));
    app.expect(Role::Button, "Press");
}

#[test]
fn pictures_that_cannot_open_only_turn() {
    let mut app = shown(Album { refused: true, ..Album::default() });
    app.click(Role::Image, "Squares");
    app.find(Role::Group, "Page 1 of 3").perform(Action::Focus);
    app.press("Enter Right");
    app.expect(Role::Group, "Page 2 of 3");
    app.expect_none(Role::Group, "Picture");
}

#[test]
fn a_full_view_in_its_variants() {
    let mut app = shown(Album { large: true, page: 1, ..Album::default() });
    app.resize(300, 220);
    app.press("Right");
    app.press("Left");
    app.settle();
    app.snapshot_in("full-view", Variants::ALL);
}
