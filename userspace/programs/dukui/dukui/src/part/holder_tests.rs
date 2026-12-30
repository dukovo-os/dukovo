// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a part's view offers of the commands of a component that holds it:
//! `uses(..)` on the part's group names the holder's.

use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    CommandState, Commands, Component, Cx, Element, IntoElement, Part, Text, button, col, text,
};

#[derive(Commands)]
#[commands(prefix = "office")]
enum OfficeCommand {
    /// Tidies the office.
    #[command(shortcut = "F5")]
    Tidy,
    /// Locks the office.
    Lock,
}

#[derive(Commands)]
#[commands(prefix = "drawer", uses(OfficeCommand, CasketCommand))]
enum DrawerCommand {
    /// Opens the drawer.
    Pull,
}

#[derive(Commands)]
#[commands(prefix = "casket", uses(OfficeCommand))]
enum CasketCommand {
    /// Opens the casket.
    Lift,
}

/// The window, which holds a drawer.
struct Office {
    drawer: Part<Drawer>,
    ran: Vec<&'static str>,
}

/// A part of the window, which may hold a casket.
struct Drawer {
    inner: Option<Part<Casket>>,
    pulled: bool,
    /// Whether it offers a command that no component around it has.
    strays: bool,
}

/// A part of the drawer.
struct Casket;

impl Component for Office {
    type Command = OfficeCommand;

    fn view(&self) -> Element<OfficeCommand> {
        col![text(Text::from(self.ran.join(" "))).id("ran"), part!(self.drawer)].into_element()
    }

    fn command_state(&self, command: &OfficeCommand) -> CommandState {
        match command {
            OfficeCommand::Tidy => CommandState::available(),
            OfficeCommand::Lock => CommandState::unavailable(Text::verbatim("The key is lost")),
        }
    }

    fn run(&mut self, command: OfficeCommand, _cx: &mut Cx<Office>) {
        self.ran.push(command.id());
    }
}

impl Component for Drawer {
    type Command = DrawerCommand;

    fn view(&self) -> Element<DrawerCommand> {
        col![
            button(DrawerCommand::Pull),
            self.inner.is_none().then(|| button(OfficeCommand::Tidy)),
            button(OfficeCommand::Lock),
            self.strays.then(|| button(CasketCommand::Lift)),
            part!(self.inner),
        ]
        .into_element()
    }

    fn run(&mut self, _command: DrawerCommand, _cx: &mut Cx<Drawer>) {
        self.pulled = true;
    }
}

impl Component for Casket {
    type Command = CasketCommand;

    fn view(&self) -> Element<CasketCommand> {
        button(OfficeCommand::Tidy).into_element()
    }

    fn run(&mut self, _command: CasketCommand, _cx: &mut Cx<Casket>) {}
}

fn drawer() -> Drawer {
    Drawer { inner: None, pulled: false, strays: false }
}

fn office(drawer: Drawer) -> TestApp {
    TestApp::showing(Office { drawer: Part::new(drawer), ran: Vec::new() })
}

#[test]
fn a_part_s_button_sends_a_command_of_the_window_that_holds_the_part() {
    let mut app = office(drawer());
    app.click(Role::Button, "Tidy");
    app.expect(Role::Label, "office.tidy");
    app.press("F5");
    app.expect(Role::Label, "office.tidy office.tidy");
}

#[test]
fn a_part_s_button_is_dim_while_the_window_can_not_run_its_command() {
    let mut app = office(drawer());
    assert_eq!(app.find(Role::Button, "Lock").reason(), "The key is lost");
}

#[test]
fn a_part_of_a_part_reaches_the_window_past_its_holder() {
    let mut app = office(Drawer { inner: Some(Part::new(Casket)), ..drawer() });
    app.click(Role::Button, "Tidy");
    app.expect(Role::Label, "office.tidy");
}

#[test]
fn a_part_shown_by_itself_has_a_button_that_does_nothing() {
    let mut app = TestApp::showing(drawer());
    app.click(Role::Button, "Tidy");
    app.expect(Role::Button, "Tidy");
}

#[test]
#[should_panic(expected = "none of those that hold it has them")]
fn a_command_that_no_holder_has_is_a_bug_of_the_app() {
    office(Drawer { strays: true, ..drawer() }).expect(Role::Button, "Lift");
}
