// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wheel with Ctrl held over a list, a table and a grid that size
//! their items, and over one that does not.

use std::cell::RefCell;

use dukui_platform::{PointerKind, ScrollPhase};

use super::table::{table, table_column};
use crate::access::Role;
use crate::testing::{Modifiers, TestApp};
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Element, IntoElement, Keys, Text, grid_list, list, text,
};

thread_local! {
    static STEPS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
struct Size(i32);

impl Commands for Size {
    fn id(&self) -> &'static str {
        "files.size"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    List,
    Table,
    Grid,
    /// A list with no `.on_zoom`.
    Fixed,
}

/// A hundred files, 40 pixels tall.
struct Files {
    shape: Shape,
}

// The builders call these with the component, read or not, and give an item
// by reference, which a number is.
#[allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]
impl Files {
    fn ids(&self) -> Keys<u32> {
        (1..=100).collect()
    }

    fn row(&self, id: &u32) -> Element<Size> {
        text(format!("File {id}")).height(Length::Fixed(40.0)).into_element()
    }
}

impl Component for Files {
    type Command = Size;

    fn view(&self) -> Element<Size> {
        let name = Text::verbatim("Files");
        match self.shape {
            Shape::List => list(Files::ids, Files::row).on_zoom(Size).accessible_name(name),
            Shape::Table => table(Files::ids, [table_column(Text::verbatim("Name"), Files::row)])
                .on_zoom(Size)
                .accessible_name(name),
            Shape::Grid => grid_list(Files::ids, Files::row).on_zoom(Size).accessible_name(name),
            Shape::Fixed => list(Files::ids, Files::row).accessible_name(name),
        }
    }

    fn run(&mut self, Size(steps): Size, _cx: &mut crate::Cx<Files>) {
        STEPS.with_borrow_mut(|all| all.push(steps));
    }
}

fn showing(shape: Shape) -> TestApp {
    STEPS.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Files { shape });
    app.resize(400, 300);
    app
}

/// Turns the wheel by `notches` with `held`, or moves two fingers by points
/// where `phase` says what they do.
fn turn(app: &mut TestApp, y: f64, phase: Option<ScrollPhase>, held: Modifiers) {
    let precise = phase.is_some();
    let phase = phase.unwrap_or(ScrollPhase::Update);
    let kind = PointerKind::Scroll { x: 0.0, y, precise, phase };
    app.pointer(kind, (100.0, 100.0), held);
    app.settle();
}

fn steps() -> Vec<i32> {
    STEPS.with_borrow_mut(std::mem::take)
}

/// How far down the window the first file is.
fn first(app: &mut TestApp, shape: Shape) -> i32 {
    let role = match shape {
        Shape::List | Shape::Fixed => Role::ListItem,
        Shape::Table => Role::RowHeader,
        Shape::Grid => Role::GridCell,
    };
    app.find(role, "File 1").place().expect("it is described")[1]
}

#[test]
fn ctrl_and_the_wheel_size_the_items_and_scroll_nothing() {
    for shape in [Shape::List, Shape::Table, Shape::Grid] {
        let mut app = showing(shape);
        let top = first(&mut app, shape);
        turn(&mut app, -1.0, None, Modifiers::CTRL);
        turn(&mut app, 2.0, None, Modifiers::CTRL);
        assert_eq!(steps(), [1, -2], "{shape:?}: up makes them larger");
        assert_eq!(first(&mut app, shape), top, "{shape:?}");
        turn(&mut app, 1.0, None, Modifiers::NONE);
        assert!(steps().is_empty(), "{shape:?}: without Ctrl it scrolls");
        assert!(first(&mut app, shape) < top, "{shape:?}");
    }
}

#[test]
fn parts_of_a_step_add_up_to_whole_ones() {
    let mut app = showing(Shape::List);
    for _ in 0..5 {
        turn(&mut app, -0.5, None, Modifiers::CTRL);
    }
    assert_eq!(steps(), [1, 1]);
    turn(&mut app, 0.5, None, Modifiers::NONE);
    turn(&mut app, -0.5, None, Modifiers::CTRL);
    assert!(steps().is_empty(), "what was left is forgotten once Ctrl is let go");
}

#[test]
fn fingers_size_too_unless_they_began_to_scroll() {
    let mut app = showing(Shape::List);
    turn(&mut app, -40.0, Some(ScrollPhase::Begin), Modifiers::CTRL);
    turn(&mut app, -40.0, Some(ScrollPhase::Update), Modifiers::CTRL);
    turn(&mut app, 0.0, Some(ScrollPhase::End), Modifiers::CTRL);
    assert_eq!(steps(), [1]);
    turn(&mut app, 60.0, Some(ScrollPhase::Begin), Modifiers::NONE);
    turn(&mut app, 60.0, Some(ScrollPhase::Update), Modifiers::CTRL);
    assert!(steps().is_empty());
    assert_eq!(first(&mut app, Shape::List), -120, "they go on as they began");
}

#[test]
fn a_list_that_sizes_nothing_scrolls_with_ctrl_too() {
    let mut app = showing(Shape::Fixed);
    turn(&mut app, 1.0, None, Modifiers::CTRL);
    assert!(first(&mut app, Shape::Fixed) < 0);
}
