// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Input to a window's popups as a person gives it (sections 16.2, 16.3
//! and 20.2 of the design): Escape reaches the field in a popover, and
//! the composition in it, before it closes the popover; a popover that
//! leaves the keyboard alone takes no key and no press; the pointer goes
//! through a tooltip to the window under it, and into a hover card,
//! whose controls it uses.

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::Role as Shell;

use crate::access::Role;
use crate::style::Token;
use crate::testing::{TestApp, Variants};
use crate::widget::Direction;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, SetsValue, Text, button, col,
    search_field, text, text_field,
};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<Act>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Open(bool),
    Find(String),
    Filter(String),
    Clear,
    Write,
    Save,
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Open(_) => "popup.open",
            Act::Find(_) => "popup.find",
            Act::Filter(_) => "popup.filter",
            Act::Clear => "popup.clear",
            Act::Write => "popup.write",
            Act::Save => "popup.save",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Act::Open(_) | Act::Find(_) | Act::Filter(_) => Attributes::new().view(),
            Act::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            Act::Clear | Act::Write => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Act::Open(_) => "Open",
            Act::Find(_) => "Find",
            Act::Filter(_) => "Filter",
            Act::Clear => "Clear",
            Act::Write => "Write",
            Act::Save => "Save",
        }))
    }
}

impl SetsValue<bool> for Act {
    fn with_value(self, value: bool) -> Act {
        match self {
            Act::Open(_) => Act::Open(value),
            other => panic!("{other:?} has no flag"),
        }
    }
}

impl SetsValue<String> for Act {
    fn with_value(self, value: String) -> Act {
        match self {
            Act::Find(_) => Act::Find(value),
            Act::Filter(_) => Act::Filter(value),
            other => panic!("{other:?} has no text"),
        }
    }
}

/// A window with an element whose popover holds a field, a search field
/// that clears on Escape, and a button; an element with a tooltip over a
/// button; and a name with a hover card that holds a button.
struct Window {
    open: bool,
    find: String,
    filter: String,
}

impl Window {
    fn panel(&self) -> Element<Act> {
        col![
            text_field(&self.find, Act::Find),
            search_field(&self.filter, Act::Filter).on_cancel(Act::Clear),
            button(Act::Write),
        ]
        .into_element()
    }

    fn card() -> Element<Act> {
        col![text(Text::verbatim("Ana Silva")), button(Act::Write)].into_element()
    }
}

impl Component for Window {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![
            text(Text::verbatim("Anchor")).popover(self.open, Act::Open, || self.panel()),
            text(Text::verbatim("Plain")).tooltip(Text::verbatim("A note about the plain words")),
            button(Act::Save),
            text(Text::verbatim("Ana")).hover_card(Window::card),
        ]
        .into_element()
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Window>) {
        match &command {
            Act::Open(open) => self.open = *open,
            Act::Find(find) => self.find.clone_from(find),
            Act::Filter(filter) => self.filter.clone_from(filter),
            Act::Clear => self.filter.clear(),
            Act::Write | Act::Save => {}
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// A window with a field that a popover says something about, which leaves
/// the keyboard with the field, and a button.
#[derive(Default)]
struct Noted {
    find: String,
    is_wrong: bool,
}

impl Component for Noted {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        col![
            button(Act::Save),
            text_field(&self.find, Act::Find)
                .on_cancel(Act::Clear)
                .popover(self.is_wrong, Act::Open, || {
                    col![text(Text::verbatim("No such file")), button(Act::Write)]
                })
                .leaves_keyboard()
                .popover_edge(Token::Warn),
        ]
        .into_element()
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Noted>) {
        match &command {
            Act::Find(find) => {
                self.find.clone_from(find);
                self.is_wrong = !find.is_empty();
            }
            Act::Open(open) => self.is_wrong = *open,
            _ => {}
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// The window, with its popover open or not.
fn app_of(open: bool) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Window { open, find: String::new(), filter: String::new() });
    app.resize(260, 200);
    app
}

fn opened() -> TestApp {
    app_of(true)
}

const MS: fn(u64) -> Duration = Duration::from_millis;

/// The place on screen of the element of `role` named `name`, in points:
/// x, y, width and height.
fn place_of(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    let id = app.find(role, name).id();
    app.tree().node(id).and_then(|node| node.at).expect("the element has a place")
}

/// The commands that ran since the last look, other than the fields'
/// edits.
fn ran() -> Vec<Act> {
    let ran = RAN.with_borrow_mut(std::mem::take);
    ran.into_iter().filter(|act| !matches!(act, Act::Find(_) | Act::Filter(_))).collect()
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

/// The lines the field named `name` shows, its composition among them.
fn shown(app: &mut TestApp, name: &str) -> Vec<String> {
    let id = app.find(Role::TextField, name).id();
    app.tree().node(id).map_or_else(Vec::new, |node| node.lines.clone())
}

#[test]
fn escape_takes_back_the_composition_in_a_popover_s_field_and_the_next_closes_the_popover() {
    let mut app = opened();
    assert_eq!(focused(&mut app).as_deref(), Some("Find"));
    app.compose("にほん");
    assert_eq!(shown(&mut app, "Find"), ["にほん"]);
    app.press("Escape");
    assert!(shown(&mut app, "Find").is_empty(), "the composition went");
    assert_eq!(app.surfaces().len(), 1, "the popover stayed");
    assert_eq!(ran(), []);
    app.press("Escape");
    assert_eq!(ran(), [Act::Open(false)]);
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_popover_that_leaves_the_keyboard_alone_takes_no_key_and_no_press() {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Noted::default());
    app.resize(260, 200);
    app.click(Role::TextField, "Find");
    app.type_text("a");
    assert_eq!(app.surfaces().len(), 1, "the popover opened");
    app.type_text("b");
    assert_eq!(app.focused().unwrap().value(), "ab", "the field is typed in");
    app.press("ctrl+s");
    app.press("Escape");
    assert_eq!(ran(), [Act::Save, Act::Clear], "the window's keys and the field's own Escape");
    app.click(Role::Button, "Save");
    assert_eq!(ran(), [Act::Save], "one press is enough");
    assert_eq!(app.surfaces().len(), 1, "it shows while what it is about does");
}

/// The window of [`Noted`] with "a" in the field, which the popover is
/// about.
fn noted() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Noted::default());
    app.resize(260, 200);
    app.click(Role::TextField, "Find");
    app.type_text("a");
    app
}

#[test]
fn tab_goes_through_a_popover_that_leaves_the_keyboard_alone() {
    let mut app = noted();
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Write"), "after what it is about");
    app.press("Return");
    assert_eq!(ran(), [Act::Write]);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Save"), "and on round the window");
    app.press("Shift+Tab");
    app.press("Shift+Tab");
    app.type_text("b");
    assert_eq!(app.find(Role::TextField, "Find").value(), "ab");
}

#[test]
fn escape_in_a_popover_that_leaves_the_keyboard_alone_dismisses_it() {
    let mut app = noted();
    app.press("Tab");
    app.press("Escape");
    assert_eq!(ran(), [Act::Open(false)]);
    assert!(app.surfaces().is_empty());
    app.type_text("b");
    assert_eq!(app.focused().unwrap().value(), "ab", "the keyboard is in the field again");
}

#[test]
fn a_popover_that_leaves_the_keyboard_alone_begins_where_its_element_does() {
    let mut app = noted();
    let field = place_of(&mut app, Role::TextField, "Find");
    let place = |app: &mut TestApp| app.surfaces()[0].1.expect("placed");
    let note = place(&mut app);
    assert_eq!(note.x, field[0] + 6);
    assert!(note.y >= field[1] + field[3], "below the field");
    app.set_direction(Direction::RightToLeft);
    let field = place_of(&mut app, Role::TextField, "Find");
    let note = place(&mut app);
    let right = note.x + i32::try_from(note.width).unwrap();
    assert_eq!(right, field[0] + field[2] - 6);
}

#[test]
fn golden_images_of_a_popover_that_warns() {
    noted().snapshot_in("popover-warns", Variants::ALL);
}

#[test]
fn a_field_that_has_its_own_escape_in_a_popover_takes_it_and_the_popover_stays() {
    let mut app = opened();
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Filter"));
    app.type_text("mail");
    app.press("Escape");
    assert_eq!(ran(), [Act::Clear]);
    assert_eq!(app.find(Role::SearchField, "Filter").value(), "");
    assert_eq!(app.surfaces().len(), 1);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Write"));
    app.press("Escape");
    assert_eq!(ran(), [Act::Open(false)], "a button leaves Escape to the popover");
    assert!(app.surfaces().is_empty());
}

#[test]
fn a_tooltip_lets_the_pointer_through_to_the_window_under_it() {
    let mut app = app_of(false);
    app.hover(Role::Label, "Plain");
    app.advance(MS(600));
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let (tip, place) = surfaces[0];
    let shell = app.engine().host.platform().role(tip);
    assert!(matches!(shell, Some(Shell::Popup { grab: false, pointer: false, .. })), "{shell:?}");
    // A point of the tooltip over the button under it.
    let tip = place.expect("the tooltip was placed");
    let [x, y, width, height] = place_of(&mut app, Role::Button, "Save");
    let right = (tip.x + i32::try_from(tip.width).unwrap()).min(x + width);
    let bottom = (tip.y + i32::try_from(tip.height).unwrap()).min(y + height);
    let (left, top) = (tip.x.max(x), tip.y.max(y));
    assert!(left < right && top < bottom, "the tooltip {tip:?} covers none of Save");
    let at = (f64::from(left + right) / 2.0, f64::from(top + bottom) / 2.0);
    app.press_at(at);
    app.release_at(at);
    assert_eq!(ran(), [Act::Save]);
}

#[test]
fn the_pointer_moves_into_a_hover_card_which_stays_and_whose_button_takes_a_press() {
    let mut app = app_of(false);
    app.hover(Role::Label, "Ana");
    app.advance(MS(750));
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    assert!(matches!(shell, Some(Shell::Popup { grab: false, pointer: true, .. })), "{shell:?}");
    app.hover(Role::Button, "Write");
    app.advance(MS(400));
    assert_eq!(app.surfaces().len(), 1, "past the card's 300 ms, the pointer keeps it");
    app.click(Role::Button, "Write");
    assert_eq!(ran(), [Act::Write]);
    assert_eq!(app.surfaces().len(), 1, "a press on its controls keeps it");
    app.hover(Role::Label, "Anchor");
    app.advance(MS(350));
    assert!(app.surfaces().is_empty(), "the card leaves 300 ms after the pointer");
}
