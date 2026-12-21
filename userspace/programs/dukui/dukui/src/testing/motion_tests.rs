// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test app's motion: input leaves motions running on the animation
//! clock, `settle` runs them to their ends without moving `cx.now()`,
//! `advance` moves both clocks, a leaving row is gone from `find` at once,
//! and a hidden window changes at once.

use std::time::Duration;

use dukui_platform::{Event, WindowState};

use super::{Moving, MovingKind, TestApp};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::motion::{Motion, Transition};
use crate::{Attributes, Commands, Component, Cx, Text, button, text};

#[derive(Clone, Debug, PartialEq)]
enum DrawerCommand {
    Toggle,
    Drop,
}

impl Commands for DrawerCommand {
    fn id(&self) -> &'static str {
        match self {
            DrawerCommand::Toggle => "drawer.toggle",
            DrawerCommand::Drop => "drawer.drop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            DrawerCommand::Toggle => "Toggle",
            DrawerCommand::Drop => "Drop",
        }))
    }
}

/// A panel that slides when toggled, and rows that fade out when dropped.
struct Drawer {
    open: bool,
    rows: Vec<u64>,
}

impl Component for Drawer {
    type Command = DrawerCommand;

    fn view(&self) -> Element<DrawerCommand> {
        let rows = self.rows.iter().map(|row| {
            text(format!("Row {row}")).key(*row).transition(Transition::Fade).into_element()
        });
        let panel = text(Text::verbatim("Panel")).offset_x(if self.open { 0.0 } else { 120.0 });
        let mut children = vec![
            button(DrawerCommand::Toggle).into_element(),
            button(DrawerCommand::Drop).into_element(),
            panel.animate(Motion::Medium),
        ];
        children.extend(rows);
        crate::layout::arrange(crate::layout::Arrangement::Col, children)
    }

    fn run(&mut self, command: DrawerCommand, _: &mut Cx<Drawer>) {
        match command {
            DrawerCommand::Toggle => self.open = !self.open,
            DrawerCommand::Drop => {
                self.rows.pop();
            }
        }
    }
}

fn drawer() -> TestApp {
    TestApp::showing(Drawer { open: false, rows: vec![1, 2] })
}

#[test]
fn input_leaves_a_motion_running_and_settle_runs_it_to_its_end() {
    let mut app = drawer();
    assert_eq!(app.find(Role::Label, "Panel").motion(), None, "the first view is still");
    app.click(Role::Button, "Toggle");
    assert_eq!(
        app.find(Role::Label, "Panel").motion(),
        Some(Moving { kind: MovingKind::Offset, target: 0.0 })
    );
    app.settle();
    assert_eq!(app.find(Role::Label, "Panel").motion(), None);
}

#[test]
fn advance_moves_the_animation_clock_with_the_test_s_clock() {
    let mut app = drawer();
    app.click(Role::Button, "Toggle");
    app.advance(Duration::from_millis(80));
    assert!(app.find(Role::Label, "Panel").motion().is_some(), "half-way through");
    app.advance(Duration::from_millis(100));
    assert_eq!(app.find(Role::Label, "Panel").motion(), None);
}

#[test]
fn a_leaving_row_is_gone_from_find_at_once_but_drawn_until_settled() {
    let mut app = drawer();
    app.click(Role::Button, "Drop");
    app.expect_none(Role::Label, "Row 2");
    assert!(app.engine().host.shown().tree().moving(), "the row is still drawn, fading");
    app.settle();
    assert!(!app.engine().host.shown().tree().moving());
    app.expect(Role::Label, "Row 1");
}

#[test]
fn a_hidden_window_changes_at_once() {
    let mut app = drawer();
    app.start();
    let window = app.engine().window();
    let hidden = WindowState { suspended: true, ..WindowState::default() };
    let configure =
        Event::Configure { window, size: None, state: hidden, scale: 1.0, serial: None };
    app.engine_mut().host.platform_mut().push(configure);
    app.settle_work();
    app.run(DrawerCommand::Toggle);
    assert!(!app.engine().host.shown().tree().moving(), "nothing moves in a window nobody sees");
    let shown = WindowState { active: true, ..WindowState::default() };
    let configure = Event::Configure { window, size: None, state: shown, scale: 1.0, serial: None };
    app.engine_mut().host.platform_mut().push(configure);
    app.settle_work();
    assert_eq!(app.find(Role::Label, "Panel").motion(), None, "the view made unseen shows at once");
}

/// A scroll of lines whose content animates.
struct Lines;

impl Component for Lines {
    type Command = DrawerCommand;

    fn view(&self) -> Element<DrawerCommand> {
        let lines = (0..40).map(|line| text(format!("Line {line}")).into_element());
        let content =
            crate::layout::arrange(crate::layout::Arrangement::Col, lines.collect::<Vec<_>>());
        let lines = crate::layout::scroll(content.animate(Motion::Medium))
            .into_element()
            .height(crate::widget::Length::Fixed(120.0));
        crate::col![lines]
    }

    fn run(&mut self, _: DrawerCommand, _: &mut Cx<Lines>) {}
}

#[test]
fn an_animated_scroll_content_follows_the_wheel_at_once() {
    let mut app = TestApp::showing(Lines);
    app.scroll(Role::Label, "Line 1", crate::layout::Vector::new(0.0, 3.0));
    assert!(!app.engine().host.shown().tree().moving(), "a scroll follows the person, unanimated");
}
