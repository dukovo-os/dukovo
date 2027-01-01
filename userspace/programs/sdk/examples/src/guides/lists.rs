// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pantry of the guide to lists, tables and trees.

use std::collections::BTreeMap;

use dukui::access::Role;
use dukui::layout::Edge;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Pantry {
    /// The name of each food, and how many packets there are.
    foods: BTreeMap<u32, (String, u32)>,
    order: Sorted<u32, (String, u32)>,
    selection: Selection<u32>,
}

impl Default for Pantry {
    fn default() -> Pantry {
        let foods = [("Rice", 2), ("Beans", 0), ("Oats", 1)];
        let foods = foods.map(|(name, packets)| (name.to_owned(), packets));
        let foods = (1..).zip(foods).collect();
        let mut pantry = Pantry { foods, order: Sorted::new(), selection: Selection::default() };
        pantry.sort();
        pantry
    }
}

#[derive(Commands)]
#[commands(prefix = "pantry")]
enum PantryCommand {
    #[command(internal)]
    Select(SelectionChange<u32>),
    /// Uses up one packet.
    Use(u32),
    /// Removes foods from the pantry.
    #[command(standard = Delete)]
    Delete { foods: Keys<u32> },
    /// Fills the pantry as it was, for Undo.
    #[command(internal)]
    PutBack(BTreeMap<u32, (String, u32)>),
}

impl Pantry {
    // ANCHOR: sorted
    /// Keeps the keys ordered by name. After one item changes, `update`
    /// places that item alone.
    fn sort(&mut self) {
        let foods = &self.foods;
        self.order.rebuild(foods.keys(), |id| foods.get(id).map(|(name, _)| (name.clone(), *id)));
    }

    fn remove(&mut self, gone: &Keys<u32>) {
        for id in gone {
            self.foods.remove(id);
        }
        let foods = &self.foods;
        let place = |id: &u32| foods.get(id).map(|(name, _)| (name.clone(), *id));
        self.order.update(gone.iter().copied(), place);
    }
    // ANCHOR_END: sorted

    fn ids(&self) -> Keys<u32> {
        self.order.keys()
    }

    fn name(&self, id: &u32) -> Text {
        Text::data(&self.foods[id].0)
    }

    fn row(&self, id: &u32) -> Element<PantryCommand> {
        let (name, packets) = &self.foods[id];
        row![text(name), spacer(), text(t!("pantry-packets", count = *packets))]
            .padding(Space::Related)
    }

    // ANCHOR: menu
    fn menu(&self) -> ContextMenu<PantryCommand> {
        context_menu![
            self.selection.only().map(|&food| item(PantryCommand::Use(food))),
            item(PantryCommand::Delete { foods: self.selection.keys().clone() }),
        ]
    }
    // ANCHOR_END: menu
}

impl Component for Pantry {
    type Command = PantryCommand;

    // ANCHOR: list
    fn view(&self) -> Element<PantryCommand> {
        list(Self::ids, Self::row)
            .row_name(Self::name)
            .selection(&self.selection, PantryCommand::Select)
            .on_activate(PantryCommand::Use)
            .empty(text(t!("pantry-empty")).caption())
            .accessible_name(t!("pantry-title"))
            .id("foods")
            .offer(PantryCommand::Delete { foods: self.selection.keys().clone() })
            .context_menu(Self::menu)
    }
    // ANCHOR_END: list

    fn run(&mut self, command: PantryCommand, cx: &mut Cx<Self>) {
        match command {
            PantryCommand::Select(change) => self.selection.apply(change),
            PantryCommand::Use(food) => {
                cx.undo(PantryCommand::PutBack(self.foods.clone()));
                if let Some((_, packets)) = self.foods.get_mut(&food) {
                    *packets = packets.saturating_sub(1);
                }
                cx.reveal("foods", food);
            }
            PantryCommand::Delete { foods } => {
                cx.undo(PantryCommand::PutBack(self.foods.clone()));
                self.remove(&foods);
            }
            PantryCommand::PutBack(foods) => {
                cx.undo(PantryCommand::PutBack(std::mem::replace(&mut self.foods, foods)));
                self.sort();
            }
        }
    }
}

/// What the cook wrote down, the newest at the end.
struct Log {
    lines: u32,
}

#[derive(Commands)]
#[commands(prefix = "log")]
enum LogCommand {
    /// Takes more lines.
    #[command(internal)]
    Wrote(u32),
}

impl Log {
    fn lines(&self) -> Keys<u32> {
        (1..=self.lines).collect()
    }

    fn line(&self, line: &u32) -> Element<LogCommand> {
        text(t!("log-line", number = *line)).into_element()
    }
}

impl Component for Log {
    type Command = LogCommand;

    fn view(&self) -> Element<LogCommand> {
        // ANCHOR: log
        list(Self::lines, Self::line)
            .anchor(Edge::Bottom)
            .tells_new(|lines| t!("log-new-lines", count = lines))
            // ANCHOR_END: log
            .accessible_name(t!("log-title"))
    }

    fn run(&mut self, command: LogCommand, _cx: &mut Cx<Self>) {
        let LogCommand::Wrote(lines) = command;
        self.lines += lines;
    }
}

// ANCHOR: table
#[derive(Clone, PartialEq)]
struct Food {
    name: &'static str,
    packets: u32,
}

struct Stock {
    foods: Vec<Food>,
}

#[derive(Commands)]
#[commands(prefix = "stock")]
enum StockCommand {}

impl Stock {
    fn foods(&self) -> &[Food] {
        &self.foods
    }
}

impl Component for Stock {
    type Command = StockCommand;

    fn view(&self) -> Element<StockCommand> {
        table(
            Self::foods,
            [
                table_column(t!("stock-food"), |_: &Self, food: &Food| text(Text::data(food.name))),
                table_column(t!("stock-packets"), |_: &Self, food: &Food| {
                    text(format::number(food.packets))
                })
                .width(Length::Fixed(90.0))
                .cell_align(Align::End),
            ],
        )
        .key_by(|food: &Food| food.name)
        .steady()
        .accessible_name(t!("pantry-title"))
    }

    fn run(&mut self, command: StockCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}
// ANCHOR_END: table

// ANCHOR: tree
const SHELVES: [&str; 5] = ["Cupboard", "Grains", "Cans", "Rice", "Oats"];

struct Shelves {
    open: Keys<usize>,
}

#[derive(Commands)]
#[commands(prefix = "shelves")]
enum ShelvesCommand {
    #[command(internal)]
    Expand(Keys<usize>),
}

impl Shelves {
    fn roots(&self) -> &[usize] {
        &[0]
    }

    fn children(&self, shelf: &usize) -> TreeChildren<usize> {
        match shelf {
            0 => TreeChildren::Keys([1, 2].into_iter().collect()),
            1 => TreeChildren::Keys([3, 4].into_iter().collect()),
            _ => TreeChildren::None,
        }
    }

    fn row(&self, shelf: &usize) -> Element<ShelvesCommand> {
        text(Text::data(SHELVES[*shelf])).into_element()
    }
}

impl Component for Shelves {
    type Command = ShelvesCommand;

    fn view(&self) -> Element<ShelvesCommand> {
        tree(Self::roots, Self::children, Self::row)
            .expanded(&self.open, ShelvesCommand::Expand)
            .accessible_name(t!("pantry-title"))
    }

    fn run(&mut self, command: ShelvesCommand, _cx: &mut Cx<Self>) {
        match command {
            ShelvesCommand::Expand(open) => self.open = open,
        }
    }
}
// ANCHOR_END: tree

// ANCHOR: tree_table
struct Cupboard {
    open: Keys<usize>,
}

#[derive(Commands)]
#[commands(prefix = "cupboard")]
enum CupboardCommand {
    #[command(internal)]
    Expand(Keys<usize>),
}

impl Cupboard {
    fn roots(&self) -> &[usize] {
        &[0]
    }

    fn children(&self, shelf: &usize) -> TreeChildren<usize> {
        match shelf {
            0 => TreeChildren::Keys([1, 2].into_iter().collect()),
            _ => TreeChildren::None,
        }
    }
}

impl Component for Cupboard {
    type Command = CupboardCommand;

    fn view(&self) -> Element<CupboardCommand> {
        let name = |_: &Self, shelf: &usize| text(Text::data(SHELVES[*shelf]));
        let letters = |_: &Self, shelf: &usize| text(format::number(SHELVES[*shelf].len()));
        table(
            Self::roots,
            [
                table_column(t!("stock-food"), name),
                table_column(t!("stock-packets"), letters).cell_align(Align::End),
            ],
        )
        .children(Self::children)
        .expanded(&self.open, CupboardCommand::Expand)
        .accessible_name(t!("pantry-title"))
    }

    fn run(&mut self, command: CupboardCommand, _cx: &mut Cx<Cupboard>) {
        let CupboardCommand::Expand(open) = command;
        self.open = open;
    }
}
// ANCHOR_END: tree_table

fn stock() -> Stock {
    let foods = vec![Food { name: "Beans", packets: 0 }, Food { name: "Rice", packets: 2 }];
    Stock { foods }
}

fn shelves() -> Shelves {
    Shelves { open: [0, 1].into_iter().collect() }
}

#[dukui::preview]
fn list_picture() -> App {
    shown(Pantry::default, 320.0, 180.0)
}

#[dukui::preview]
fn table_picture() -> App {
    shown(stock, 320.0, 140.0)
}

#[dukui::preview]
fn tree_picture() -> App {
    shown(shelves, 240.0, 200.0)
}

#[test]
fn a_log_that_was_scrolled_back_tells_of_new_lines() {
    let mut app = TestApp::showing(Log { lines: 100 });
    app.click(Role::ListItem, "Line 100");
    app.press("Ctrl+Home");
    app.run(LogCommand::Wrote(3));
    app.click(Role::Button, "3 new lines");
    app.expect(Role::ListItem, "Line 103");
}

#[test]
fn a_table_of_a_tree_shows_what_is_under_an_expanded_item() {
    let mut app = TestApp::showing(Cupboard { open: Keys::new() });
    app.expect_none(Role::RowHeader, "Cans");
    app.click(Role::RowHeader, "Cupboard");
    app.press("Right");
    app.expect(Role::RowHeader, "Cans");
}

#[test]
fn a_selected_food_is_deleted_and_the_rest_stay_in_order() {
    let mut app = TestApp::showing(Pantry::default());
    app.click(Role::ListItem, "Oats");
    app.press("Delete");
    app.expect_none(Role::ListItem, "Oats");
    app.press("Ctrl+Z");
    app.expect(Role::ListItem, "Oats");
}

#[test]
fn the_table_and_the_tree_show_their_items() {
    let mut app = TestApp::showing(stock());
    app.expect(Role::ColumnHeader, "Packets");
    drop(app);
    let mut app = TestApp::showing(shelves());
    app.expect(Role::TreeItem, "Oats");
}
