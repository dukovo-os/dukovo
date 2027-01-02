// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tabs, a navigation pane, a stack of pages, a breadcrumb, an address bar
//! and a disclosure, by a mail program and a file list.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{NavItem, NavPane};

use crate::reference::roles;
use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Mailbox {
    Inbox,
    Sent,
    Receipts,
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

    // ANCHOR: NavPane
    /// The mailboxes with `page` beside them, or above it in a narrow window.
    fn beside_mailboxes(&self, page: impl IntoElement<PostboxCommand>) -> NavPane<PostboxCommand> {
        // ANCHOR: nav_pane
        nav_pane(
            &self.open,
            PostboxCommand::Open,
            [
                nav_item("internet-mail", t!("postbox-inbox"), Mailbox::Inbox),
                // ANCHOR: nav_section
                nav_section(
                    t!("postbox-folders"),
                    [
                        // ANCHOR: nav_item
                        nav_item("message-rfc822", t!("postbox-sent"), Mailbox::Sent),
                        // ANCHOR_END: nav_item
                        self.mailbox("Receipts", Mailbox::Receipts),
                    ],
                ),
                // ANCHOR_END: nav_section
            ],
        )
        // ANCHOR_END: nav_pane
        .beside(page)
    }
    // ANCHOR_END: NavPane
}

impl Component for Mail {
    type Command = PostboxCommand;

    fn view(&self) -> Element<PostboxCommand> {
        // ANCHOR: tabs
        let settings = tabs(
            &self.settings,
            PostboxCommand::Settings,
            [
                // ANCHOR: tab
                tab(t!("postbox-tab-general"), || self.general()).badge(2),
                // ANCHOR_END: tab
                tab(t!("postbox-tab-signature"), || self.signature()),
            ],
        );
        // ANCHOR_END: tabs
        self.beside_mailboxes(settings).into_element()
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
    shown(Mail::default, 600.0, 180.0)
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

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Recipe {
    Minestrone,
    Gazpacho,
    Focaccia,
}

struct Contents {
    open: Recipe,
}

impl Default for Contents {
    fn default() -> Contents {
        Contents { open: Recipe::Gazpacho }
    }
}

#[derive(Commands)]
enum ContentsCommand {
    /// Opens a recipe.
    Open(Recipe),
}

impl Contents {
    // ANCHOR: nav_group
    fn chapters() -> [NavItem<Recipe>; 2] {
        let recipe = |name, value| nav_item("x-office-document", name, value);
        [
            nav_group(
                "folder",
                t!("contents-soups"),
                [
                    recipe(t!("recipe-minestrone"), Recipe::Minestrone),
                    recipe(t!("recipe-gazpacho"), Recipe::Gazpacho),
                ],
            ),
            nav_group(
                "folder",
                t!("contents-breads"),
                [recipe(t!("recipe-focaccia"), Recipe::Focaccia)],
            ),
        ]
    }
    // ANCHOR_END: nav_group

    // ANCHOR: nav_pane_within
    /// Shown by `responsive(Self::contents)`, which tells the room there is.
    fn contents(&self, room: Room) -> Element<ContentsCommand> {
        nav_pane_within(room.height(), &self.open, ContentsCommand::Open, Self::chapters())
            .into_element()
    }
    // ANCHOR_END: nav_pane_within
}

impl Component for Contents {
    type Command = ContentsCommand;

    fn view(&self) -> Element<ContentsCommand> {
        responsive(Self::contents).into_element()
    }

    fn run(&mut self, command: ContentsCommand, _cx: &mut Cx<Self>) {
        match command {
            ContentsCommand::Open(recipe) => self.open = recipe,
        }
    }
}

#[dukui::preview]
fn nav_group_picture() -> App {
    shown(Contents::default, 240.0, 220.0)
}

#[dukui::preview]
fn nav_pane_within_picture() -> App {
    // No room for all of them, so the breads are closed.
    shown(Contents::default, 240.0, 130.0)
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
        let (title, words) = match step {
            Step::Trips => (t!("planner-trips"), t!("planner-all")),
            Step::Porto => (t!("planner-porto"), t!("planner-nights")),
        };
        Page::new(title, text(words).padding(Space::Margin))
    }
    // ANCHOR_END: Page
}

impl Component for Planner {
    type Command = PlannerCommand;

    fn view(&self) -> Element<PlannerCommand> {
        // ANCHOR: pages
        pages(&self.path, PlannerCommand::Path, Self::page).into_element()
        // ANCHOR_END: pages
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

#[derive(Default)]
struct Aisle {
    shelf: Shelf,
}

#[derive(Commands)]
enum AisleCommand {
    /// Goes to the folder before.
    #[command(standard = Back)]
    Back,
    /// Opens a folder of the path.
    Address(Vec<Folder>),
}

impl Component for Aisle {
    type Command = AisleCommand;

    fn view(&self) -> Element<AisleCommand> {
        // ANCHOR: address_bar
        row![
            button(AisleCommand::Back).ball(),
            address_bar("folder", &self.shelf.path, AisleCommand::Address).width(Length::Fill),
        ]
        .extend_glass()
        // ANCHOR_END: address_bar
    }

    fn run(&mut self, command: AisleCommand, _cx: &mut Cx<Self>) {
        match command {
            AisleCommand::Back => {
                self.shelf.path.pop();
            }
            AisleCommand::Address(path) => self.shelf.path = path,
        }
    }
}

#[dukui::preview]
fn address_bar_picture() -> App {
    shown(Aisle::default, 320.0, 80.0)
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

#[test]
fn a_recipe_of_a_chapter_can_be_opened() {
    let mut app = TestApp::new(shown(Contents::default, 240.0, 220.0));
    app.click(Role::TreeItem, "Minestrone");
    assert!(app.find(Role::TreeItem, "Minestrone").is_selected());
}

#[test]
fn the_ways_through_the_mail_are_read_as_lists_of_places() {
    let mut app = TestApp::new(nav_pane_picture());
    roles::hold(
        &mut app,
        &[("nav_pane", Role::List, "Pages"), ("tabs", Role::TabList, "Settings")],
    );
}

#[test]
fn a_path_is_read_as_a_way_through() {
    let mut app = TestApp::new(breadcrumb_picture());
    roles::hold(&mut app, &[("breadcrumb", Role::Navigation, "Path")]);
}

#[test]
fn an_address_bar_goes_to_the_place_that_is_pressed() {
    let mut app = TestApp::new(address_bar_picture());
    roles::hold(&mut app, &[("address_bar", Role::Navigation, "Path")]);
    app.click(Role::Link, "2026");
    app.expect_none(Role::Link, "Porto");
}

#[test]
fn a_disclosure_is_read_as_a_button() {
    let mut app = TestApp::new(disclosure_picture());
    roles::hold(&mut app, &[("disclosure", Role::Button, "Details")]);
}
