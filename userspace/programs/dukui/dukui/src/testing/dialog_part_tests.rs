// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parts and dialogs, and parts and popovers: a part whose view shows one,
//! where the commands and the list in it are the part's, and a part placed
//! in one, which starts and runs as it would in the window.

use std::cell::RefCell;
use std::time::Duration;

use super::TestApp;
use crate::access::Role;
use crate::element::IntoElement;
use crate::layout::Length;
use crate::{
    Attributes, Commands, Component, Cx, Element, Part, SetsValue, Text, button, col, dialog, list,
    part, text, text_field,
};

thread_local! {
    /// The parts that started and the commands that ran, in order.
    static TRACE: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn trace(what: &'static str) {
    TRACE.with_borrow_mut(|trace| trace.push(what));
}

fn take_trace() -> Vec<&'static str> {
    TRACE.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    Nothing,
    Dialog,
    Popover,
    HoverCard,
}

/// A part whose view shows a dialog or a popover of its own.
struct Sheet {
    shows: Shows,
}

#[derive(Clone, Debug, PartialEq)]
enum SheetCommand {
    Pick,
    Popped(bool),
}

impl Commands for SheetCommand {
    fn id(&self) -> &'static str {
        match self {
            SheetCommand::Pick => "sheet.pick",
            SheetCommand::Popped(_) => "sheet.popped",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Pick"))
    }
}

impl SetsValue<bool> for SheetCommand {
    fn with_value(self, value: bool) -> SheetCommand {
        SheetCommand::Popped(value)
    }
}

impl Sheet {
    fn content() -> Element<SheetCommand> {
        list(|_: &Sheet| vec![1_u32, 2], |_: &Sheet, row: &u32| text(format!("Row {row}")))
            .accessible_name(Text::verbatim("Rows"))
    }
}

impl Component for Sheet {
    type Command = SheetCommand;

    fn view(&self) -> Element<SheetCommand> {
        let shown = (self.shows == Shows::Dialog)
            .then(|| dialog(Sheet::content()).button(SheetCommand::Pick));
        text(Text::verbatim("Sheet"))
            .popover(self.shows == Shows::Popover, SheetCommand::Popped, || {
                col![Sheet::content(), button(SheetCommand::Pick)].into_element()
            })
            .dialog(shown)
    }

    fn run(&mut self, command: SheetCommand, _cx: &mut Cx<Sheet>) {
        trace(command.id());
        self.shows = Shows::Nothing;
    }
}

/// A part placed in a dialog or a popover of its holder's.
#[derive(Default)]
struct Form {
    name: String,
    sent: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum FormCommand {
    Name(String),
    Send,
}

impl Commands for FormCommand {
    fn id(&self) -> &'static str {
        match self {
            FormCommand::Name(_) => "form.name",
            FormCommand::Send => "form.send",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            FormCommand::Name(_) => "Name",
            FormCommand::Send => "Send",
        }))
    }
}

impl SetsValue<String> for FormCommand {
    fn with_value(self, value: String) -> FormCommand {
        FormCommand::Name(value)
    }
}

impl Component for Form {
    type Command = FormCommand;

    fn start(&self, _cx: &mut Cx<Form>) {
        trace("form started");
    }

    fn view(&self) -> Element<FormCommand> {
        let said = if self.sent { "Sent" } else { "Not sent" };
        col![
            text(Text::verbatim(said)),
            text_field(&self.name, FormCommand::Name),
            button(FormCommand::Send),
        ]
        .into_element()
    }

    fn run(&mut self, command: FormCommand, _cx: &mut Cx<Form>) {
        match command {
            FormCommand::Name(name) => self.name = name,
            FormCommand::Send => {
                trace("form.send");
                self.sent = true;
            }
        }
    }
}

struct Holder {
    sheet: Part<Sheet>,
    form: Option<Part<Form>>,
    form_in: Shows,
}

#[derive(Clone, Debug, PartialEq)]
enum HolderCommand {
    Open,
    Close(bool),
}

impl Commands for HolderCommand {
    fn id(&self) -> &'static str {
        match self {
            HolderCommand::Open => "holder.open",
            HolderCommand::Close(_) => "holder.close",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            HolderCommand::Open => "Open",
            HolderCommand::Close(_) => "Close",
        }))
    }
}

impl SetsValue<bool> for HolderCommand {
    fn with_value(self, value: bool) -> HolderCommand {
        HolderCommand::Close(value)
    }
}

impl Component for Holder {
    type Command = HolderCommand;

    fn view(&self) -> Element<HolderCommand> {
        let form = || part!(self.form).map_or_else(Element::empty, IntoElement::into_element);
        let in_dialog = self.form.is_some() && self.form_in == Shows::Dialog;
        let in_popover = self.form.is_some() && self.form_in == Shows::Popover;
        let name = text(Text::verbatim("Ana"));
        col![
            button(HolderCommand::Open).popover(in_popover, HolderCommand::Close, form),
            part!(self.sheet),
            if self.form_in == Shows::HoverCard {
                name.hover_card(form)
            } else {
                name.into_element()
            },
        ]
        .dialog(in_dialog.then(|| dialog(form()).button(HolderCommand::Close(false))))
    }

    fn run(&mut self, command: HolderCommand, _cx: &mut Cx<Holder>) {
        trace(command.id());
        self.form = (command == HolderCommand::Open).then(|| Part::new(Form::default()));
    }
}

/// A window whose part shows `sheet`, and which places its form in
/// `form_in` once it is opened.
fn holder(sheet: Shows, form_in: Shows) -> TestApp {
    take_trace();
    let sheet = Part::new(Sheet { shows: sheet });
    TestApp::showing(Holder { sheet, form: None, form_in })
}

#[test]
fn a_part_s_dialog_and_popover_send_the_part_s_commands_and_list_its_rows() {
    for shows in [Shows::Dialog, Shows::Popover] {
        let mut app = holder(shows, Shows::Nothing);
        assert_eq!(app.surfaces().len(), 1, "{shows:?}");
        app.expect(Role::ListItem, "Row 1");
        app.expect(Role::ListItem, "Row 2");
        app.click(Role::Button, "Pick");
        assert_eq!(take_trace(), ["sheet.pick"], "{shows:?}");
        assert!(app.surfaces().is_empty(), "{shows:?}");
    }
}

#[test]
fn a_part_in_a_dialog_or_a_popover_starts_and_runs() {
    for form_in in [Shows::Dialog, Shows::Popover] {
        let mut app = holder(Shows::Nothing, form_in);
        app.click(Role::Button, "Open");
        assert_eq!(take_trace(), ["holder.open", "form started"], "{form_in:?}");
        app.click(Role::TextField, "Name");
        app.type_text("Ana");
        assert_eq!(app.find(Role::TextField, "Name").value(), "Ana", "{form_in:?}");
        app.click(Role::Button, "Send");
        app.expect(Role::Label, "Sent");
        assert_eq!(take_trace(), ["form.send"], "{form_in:?}");
    }
}

#[test]
fn a_part_in_a_hover_card_starts_and_shows_with_the_card() {
    let mut app = holder(Shows::Nothing, Shows::HoverCard);
    app.click(Role::Button, "Open");
    assert_eq!(take_trace(), ["holder.open", "form started"]);
    app.hover(Role::Label, "Ana");
    app.advance(Duration::from_secs(1));
    app.expect(Role::Label, "Not sent");
}

#[test]
fn a_part_ends_with_the_dialog_it_was_in() {
    let mut app = holder(Shows::Nothing, Shows::Dialog);
    app.click(Role::Button, "Open");
    app.click(Role::Button, "Close");
    assert!(app.surfaces().is_empty());
    app.click(Role::Button, "Open");
    assert_eq!(
        take_trace(),
        ["holder.open", "form started", "holder.close", "holder.open", "form started"]
    );
}

/// A dialog 300 points wide of a short text over what fills the width.
struct Wide;

impl Component for Wide {
    type Command = SheetCommand;

    fn view(&self) -> Element<SheetCommand> {
        let content =
            col![text(Text::verbatim("A")), button(SheetCommand::Pick).width(Length::Fill)];
        text(Text::verbatim("Wide")).dialog(Some(dialog(content).width(300.0)))
    }

    fn run(&mut self, _: SheetCommand, _cx: &mut Cx<Wide>) {}
}

#[test]
fn the_content_of_a_dialog_is_as_wide_as_the_dialog() {
    let mut app = TestApp::showing(Wide);
    let button = app.find(Role::Button, "Pick").place().unwrap();
    assert_eq!(button[2], 300, "{button:?}");
}
