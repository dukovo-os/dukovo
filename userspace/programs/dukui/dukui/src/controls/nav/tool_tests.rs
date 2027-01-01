// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the window of a tool, whose parts belong together: Back,
//! Forward, the address bar and the search in its head, and under it a
//! pane beside a page that fills its room.

use crate::access::Role;
use crate::controls::nav::{nav_item, nav_pane};
use crate::controls::{address_bar, button, rich_text, search_field};
use crate::layout::{Align, Inset, Length, Space, Vector};
use crate::rich::RichText;
use crate::testing::{TestApp, Variants};
use crate::window_tree::env::Direction;
use crate::{
    CommandArg, CommandState, Commands, Component, Cx, Element, IntoElement, Text, col, log, row,
};

#[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
enum Topic {
    Start,
    Network,
    Backups,
    Commands,
}

impl Topic {
    fn name(self) -> &'static str {
        match self {
            Topic::Start => "Start",
            Topic::Network => "Network",
            Topic::Backups => "Backups",
            Topic::Commands => "Commands",
        }
    }
}

#[derive(Commands)]
#[commands(prefix = "tool")]
enum ToolCommand {
    /// Shows a topic.
    Show(Topic),
    /// Goes to a place of the path.
    Path(Vec<String>),
    /// Looks for words.
    Search(String),
    /// Goes to the page before.
    #[command(standard = Back)]
    Back,
    /// Goes to the page after.
    #[command(standard = Forward)]
    Forward,
}

struct Tool {
    topic: Topic,
    path: Vec<String>,
    words: String,
    text: RichText,
    /// The icon of the first topic.
    icon: &'static str,
}

impl Component for Tool {
    type Command = ToolCommand;

    fn view(&self) -> Element<ToolCommand> {
        let said = Text::verbatim;
        let head = row![
            button(ToolCommand::Back).ball(),
            button(ToolCommand::Forward).ball(),
            address_bar("help-browser", &self.path, ToolCommand::Path).width(Length::Fill),
            search_field(&self.words, ToolCommand::Search)
                .magnifier_at_end()
                .placeholder(said("Ask in your own words"))
                .width(Length::Fixed(150.0)),
        ];
        let topic = |icon, topic: Topic| nav_item(icon, said(topic.name()), topic);
        let rows = [
            topic(self.icon, Topic::Start),
            topic("network-workgroup", Topic::Network).apart(),
            topic("backup", Topic::Backups),
            topic("utilities-terminal", Topic::Commands).count(254, said("254 pages")),
        ];
        let page =
            rich_text(&self.text).small_headings().padding(Inset::page().end(0.0).bottom(0.0));
        col![
            head.spacing(Space::Related)
                .align(Align::Center)
                .padding(Inset::default().horizontal(4.0).bottom(6.0))
                .extend_glass(),
            nav_pane(&self.topic, ToolCommand::Show, rows)
                .beside_filling(page.height(Length::Fill))
                .height(Length::Fill),
        ]
        .spacing(0.0)
    }

    fn run(&mut self, command: ToolCommand, _cx: &mut Cx<Tool>) {
        match command {
            ToolCommand::Show(topic) => {
                self.topic = topic;
                self.path = vec!["Help".to_owned(), topic.name().to_owned()];
            }
            ToolCommand::Path(path) => self.path = path,
            ToolCommand::Search(words) => self.words = words,
            ToolCommand::Back => {
                self.path.pop();
            }
            ToolCommand::Forward => {}
        }
    }

    fn command_state(&self, command: &ToolCommand) -> CommandState {
        match command {
            ToolCommand::Forward => CommandState::unavailable(Text::verbatim("This is the last")),
            _ => CommandState::available(),
        }
    }
}

fn tool() -> Tool {
    let parts = (1..=30).map(|at| format!("## Part {at}\n\nWhat part {at} says.\n\n"));
    let text = "# A deleted file\n\nIt is in the **Trash** for 30 days.\n\n".to_owned();
    Tool {
        topic: Topic::Backups,
        path: ["Help", "Backups", "A deleted file"].map(str::to_owned).to_vec(),
        words: String::new(),
        text: RichText::from_markdown(&(text + &parts.collect::<String>())),
        icon: "go-home",
    }
}

fn app() -> TestApp {
    let mut app = TestApp::showing(tool());
    app.resize(640, 300);
    app
}

fn at(app: &mut TestApp, role: Role, name: &str) -> [i32; 4] {
    app.find(role, name).place().expect("a place")
}

#[test]
fn a_window_that_was_made_small_before_it_opened_is_small() {
    let mut app = TestApp::showing(tool());
    app.resize(480, 300);
    app.expect(Role::ComboBox, "Go to");
    app.expect_none(Role::ListItem, "Backups");
    app.resize(640, 300);
    app.expect(Role::ListItem, "Backups");
}

#[test]
fn back_and_forward_are_buttons_and_one_that_leads_nowhere_says_why() {
    let mut app = app();
    assert_eq!(at(&mut app, Role::Button, "Back")[2..], [26, 26]);
    app.click(Role::Button, "Back");
    app.expect_none(Role::Label, "A deleted file");
    app.expect(Role::Label, "Backups");
    assert_eq!(app.find(Role::Button, "Forward").reason(), "This is the last");
    app.click(Role::Button, "Forward");
    app.expect(Role::Label, "Backups");
}

#[test]
fn the_address_bar_goes_to_a_place_by_pointer_and_by_keys() {
    let mut app = app();
    app.expect(Role::Navigation, "Path");
    app.expect(Role::Label, "A deleted file");
    app.click(Role::Link, "Backups");
    app.expect_none(Role::Label, "A deleted file");
    app.expect_none(Role::Link, "Backups");
    // The keys go from the window's first stop to the path.
    for _ in 0..5 {
        app.press("Tab");
        if app.focused().is_some_and(|found| found.text() == "Help") {
            break;
        }
    }
    app.press("Enter");
    app.expect(Role::Label, "Help");
    // In a window that reads from the right, the first place is there.
    app.set_direction(Direction::RightToLeft);
    app.click(Role::ListItem, "Network");
    let [help, network] = ["Help", "Network"].map(|name| {
        let role = if name == "Help" { Role::Link } else { Role::Label };
        at(&mut app, role, name)[0]
    });
    assert!(help > network, "{help} {network}");
}

#[test]
fn a_long_path_folds_in_the_field_and_the_field_keeps_its_width() {
    let mut app = app();
    let wide = at(&mut app, Role::Navigation, "Path");
    app.resize(400, 300);
    let narrow = at(&mut app, Role::Navigation, "Path");
    app.expect(Role::PopupButton, "Earlier places");
    app.expect_none(Role::Link, "Backups");
    assert_eq!(wide[2] - narrow[2], 240);
    // The icon stands for the first place, whose name is not cut to a sign.
    app.expect_none(Role::Link, "Help");
    app.click(Role::PopupButton, "Earlier places");
    app.click(Role::MenuItem, "Help");
    app.expect_none(Role::Label, "A deleted file");
}

#[test]
fn the_magnifier_gives_way_to_the_button_that_clears() {
    let mut app = app();
    app.click(Role::SearchField, "Search");
    app.type_text("disk");
    let [x, y, wide, high] = at(&mut app, Role::SearchField, "Search");
    let at = (f64::from(x + wide - 9), f64::from(y + high / 2));
    app.press_at(at);
    app.release_at(at);
    assert_eq!(app.find(Role::SearchField, "Search").value(), "");
}

#[test]
fn a_tools_rows_have_counts_that_are_read_and_room_between_kinds() {
    let mut app = app();
    let mut top = |name| at(&mut app, Role::ListItem, name)[1];
    assert_eq!(top("Backups") - top("Network"), 30);
    assert_eq!(top("Network") - top("Start"), 39);
    assert_eq!(app.find(Role::ListItem, "Commands").description(), "254 pages");
}

#[test]
fn a_page_that_fills_scrolls_itself_and_its_window_does_not() {
    let mut app = app();
    app.expect(Role::Heading, "Part 1");
    app.expect_none(Role::Heading, "Part 30");
    let path = at(&mut app, Role::Navigation, "Path");
    app.scroll(Role::Document, "A deleted file", Vector::new(0.0, 4000.0));
    app.expect(Role::Heading, "Part 30");
    assert_eq!(at(&mut app, Role::Navigation, "Path"), path);
}

#[test]
fn a_row_whose_icon_is_not_in_the_set_says_so_in_the_log() {
    let mut app = TestApp::showing(Tool { icon: "security", ..tool() });
    log::take();
    app.resize(640, 300);
    app.expect(Role::ListItem, "Start");
    let said = log::take();
    let told = said.iter().filter(|line| line.contains("none named \"security\"")).count();
    assert_eq!(told, 1, "{said:?}");
}

#[test]
fn the_window_of_a_tool_in_its_variants() {
    let mut app = app();
    app.resize(640, 260);
    app.snapshot_in("tool-window", Variants::SCHEMES);
    app.snapshot_in("tool-window-looks", Variants::ALL.as_checksums());
    app.press("Tab");
    app.hover(Role::Link, "Backups");
    app.snapshot_in("tool-window-hover", Variants::SCHEMES.as_checksums());
}
