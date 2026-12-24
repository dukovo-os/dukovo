// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tabs, a navigation pane, a stack of pages, a breadcrumb and a
//! disclosure, by a mail program and a file list.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{
    Crumb, NavItem, Page, breadcrumb, disclosure, nav_item, nav_pane, nav_section, pages, tab,
    tabs, text,
};

use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Mailbox {
    Inbox,
    Sent,
    Archive,
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    General,
    Signature,
}

struct Mail {
    open: Mailbox,
    settings: Section,
}

impl Default for Mail {
    fn default() -> Mail {
        Mail { open: Mailbox::Inbox, settings: Section::General }
    }
}

#[derive(Commands)]
enum PostboxCommand {
    /// Opens a mailbox.
    Open(Mailbox),
    /// Shows a page of the settings.
    Settings(Section),
}

impl Mail {
    // ANCHOR: NavItem
    fn mailbox(&self, name: &'static str, value: Mailbox) -> NavItem<Mailbox> {
        nav_item("folder", Text::data(name), value)
    }
    // ANCHOR_END: NavItem

    fn general(&self) -> Element<PostboxCommand> {
        text(t!("postbox-general")).padding(Space::Margin)
    }

    fn signature(&self) -> Element<PostboxCommand> {
        text(t!("postbox-signature")).padding(Space::Margin)
    }
}

impl Component for Mail {
    type Command = PostboxCommand;

    fn view(&self) -> Element<PostboxCommand> {
        row![
            // ANCHOR: nav_pane
            nav_pane(
                &self.open,
                PostboxCommand::Open,
                [
                    nav_item("postbox-unread", t!("postbox-inbox"), Mailbox::Inbox),
                    // ANCHOR: nav_section
                    nav_section(
                        t!("postbox-folders"),
                        [
                            // ANCHOR: nav_item
                            nav_item("postbox-send", t!("postbox-sent"), Mailbox::Sent),
                            // ANCHOR_END: nav_item
                            self.mailbox("Receipts", Mailbox::Archive),
                        ]
                    ),
                    // ANCHOR_END: nav_section
                ]
            ),
            // ANCHOR_END: nav_pane
            // ANCHOR: tabs
            tabs(
                &self.settings,
                PostboxCommand::Settings,
                [
                    // ANCHOR: tab
                    tab(t!("postbox-tab-general"), || self.general()).badge(2),
                    // ANCHOR_END: tab
                    tab(t!("postbox-tab-signature"), || self.signature()),
                ]
            ),
            // ANCHOR_END: tabs
        ]
    }

    fn run(&mut self, command: PostboxCommand, _cx: &mut Cx<Self>) {
        match command {
            PostboxCommand::Open(open) => self.open = open,
            PostboxCommand::Settings(section) => self.settings = section,
        }
    }
}

#[dukui::preview]
fn nav_pane_picture() -> App {
    shown(Mail::default, 440.0, 160.0)
}

#[dukui::preview]
fn nav_section_picture() -> App {
    nav_pane_picture()
}

#[dukui::preview]
fn nav_item_picture() -> App {
    nav_pane_picture()
}

#[dukui::preview]
fn tabs_picture() -> App {
    nav_pane_picture()
}

#[dukui::preview]
fn tab_picture() -> App {
    nav_pane_picture()
}

#[derive(CommandArg, Clone, Debug, PartialEq, Eq, Hash)]
enum Step {
    Trips,
    Porto,
}

struct Planner {
    path: Vec<Step>,
}

impl Default for Planner {
    fn default() -> Planner {
        Planner { path: vec![Step::Trips, Step::Porto] }
    }
}

#[derive(Commands)]
enum PlannerCommand {
    /// Goes to a place in the plan.
    Path(Vec<Step>),
}

impl Planner {
    // ANCHOR: Page
    fn page(&self, step: &Step) -> Page<PlannerCommand> {
        match step {
            Step::Trips => Page::new(t!("planner-trips"), text(t!("planner-all"))),
            Step::Porto => Page::new(t!("planner-porto"), text(t!("planner-nights"))),
        }
    }
    // ANCHOR_END: Page
}

impl Component for Planner {
    type Command = PlannerCommand;

    fn view(&self) -> Element<PlannerCommand> {
        col![
            // ANCHOR: pages
            pages(&self.path, PlannerCommand::Path, Self::page),
            // ANCHOR_END: pages
        ]
    }

    fn run(&mut self, command: PlannerCommand, _cx: &mut Cx<Self>) {
        match command {
            PlannerCommand::Path(path) => self.path = path,
        }
    }
}

#[dukui::preview]
fn pages_picture() -> App {
    shown(Planner::default, 320.0, 150.0)
}

#[dukui::preview]
fn page_picture() -> App {
    pages_picture()
}

// ANCHOR: Crumb
/// A folder, by its name.
#[derive(CommandArg, Clone, Debug, PartialEq, Eq)]
struct Folder(String);

impl Crumb for Folder {
    fn name(&self) -> Text {
        Text::data(&self.0)
    }
}
// ANCHOR_END: Crumb

struct Shelf {
    path: Vec<Folder>,
}

impl Default for Shelf {
    fn default() -> Shelf {
        let path = ["Photos", "2026", "Porto"].map(|name| Folder(name.to_owned())).to_vec();
        Shelf { path }
    }
}

#[derive(Commands)]
enum BookcaseCommand {
    /// Opens a folder of the path.
    Folder(Vec<Folder>),
}

impl Component for Shelf {
    type Command = BookcaseCommand;

    fn view(&self) -> Element<BookcaseCommand> {
        // ANCHOR: breadcrumb
        breadcrumb(&self.path, BookcaseCommand::Folder)
            // ANCHOR_END: breadcrumb
            .padding(Space::Margin)
    }

    fn run(&mut self, command: BookcaseCommand, _cx: &mut Cx<Self>) {
        match command {
            BookcaseCommand::Folder(path) => self.path = path,
        }
    }
}

#[dukui::preview]
fn breadcrumb_picture() -> App {
    shown(Shelf::default, 280.0, 120.0)
}

#[dukui::preview]
fn crumb_picture() -> App {
    breadcrumb_picture()
}

struct Message {
    details: bool,
}

#[derive(Commands)]
enum MessageCommand {
    /// Shows or hides who the message is from and to.
    Details(bool),
}

impl Message {
    fn headers(&self) -> Element<MessageCommand> {
        col![text(t!("message-from")), text(t!("message-to"))]
    }
}

impl Component for Message {
    type Command = MessageCommand;

    fn view(&self) -> Element<MessageCommand> {
        // ANCHOR: disclosure
        disclosure(t!("message-details"), self.details, MessageCommand::Details, || self.headers())
            // ANCHOR_END: disclosure
            .padding(Space::Margin)
    }

    fn run(&mut self, command: MessageCommand, _cx: &mut Cx<Self>) {
        match command {
            MessageCommand::Details(open) => self.details = open,
        }
    }
}

#[dukui::preview]
fn disclosure_picture() -> App {
    shown(|| Message { details: true }, 260.0, 120.0)
}

#[test]
fn a_mailbox_of_a_folder_can_be_chosen() {
    let mut app = TestApp::showing(Mail::default());
    app.click(Role::ListItem, "Sent");
    assert!(app.find(Role::ListItem, "Sent").is_selected());
}

#[test]
fn a_crumb_leads_back_to_its_folder() {
    let mut app = TestApp::showing(Shelf::default());
    app.click(Role::Link, "2026");
    app.expect_none(Role::Label, "Porto");
}

#[test]
fn the_details_close_again() {
    let mut app = TestApp::showing(Message { details: true });
    app.click(Role::Button, "Details");
    assert!(!app.find(Role::Button, "Details").is_expanded());
}
