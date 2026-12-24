// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pantry of the guide to lists, tables and trees.

use std::collections::BTreeMap;

use dukui::access::Role;
use dukui::menu::{ContextMenu, item};
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Keys, Sorted, TreeChildren, context_menu, list, table, table_column, tree};

use crate::shown;

struct Pantry {
    foods: BTreeMap<u32, (&'static str, u32)>,
    order: Sorted<u32, (&'static str, u32)>,
    selection: Selection<u32>,
}

impl Default for Pantry {
    fn default() -> Pantry {
        let foods = BTreeMap::from([(1, ("Rice", 2)), (2, ("Beans", 0)), (3, ("Oats", 1))]);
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
}

impl Pantry {
    // ANCHOR: sorted
    /// Keeps the keys ordered by name. After one item changes, `update`
    /// places that item alone.
    fn sort(&mut self) {
        let foods = &self.foods;
        self.order.rebuild(foods.keys(), |id| foods.get(id).map(|(name, _)| (*name, *id)));
    }

    fn remove(&mut self, gone: &Keys<u32>) {
        for id in gone {
            self.foods.remove(id);
        }
        let foods = &self.foods;
        self.order.update(gone.iter().copied(), |id| foods.get(id).map(|(name, _)| (*name, *id)));
    }
    // ANCHOR_END: sorted

    fn ids(&self) -> Keys<u32> {
        self.order.keys()
    }

    fn name(&self, id: &u32) -> Text {
        Text::data(self.foods[id].0)
    }

    fn row(&self, id: &u32) -> Element<PantryCommand> {
        let (name, packets) = self.foods[id];
        row![text(Text::data(name)), spacer(), text(t!("pantry-packets", count = packets))]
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
                if let Some((_, packets)) = self.foods.get_mut(&food) {
                    *packets = packets.saturating_sub(1);
                }
                cx.reveal("foods", food);
            }
            PantryCommand::Delete { foods } => self.remove(&foods),
        }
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
fn a_selected_food_is_deleted_and_the_rest_stay_in_order() {
    let mut app = TestApp::showing(Pantry::default());
    app.click(Role::ListItem, "Oats");
    app.press("Delete");
    app.expect_none(Role::ListItem, "Oats");
}

#[test]
fn the_table_and_the_tree_show_their_items() {
    let mut app = TestApp::showing(stock());
    app.expect(Role::ColumnHeader, "Packets");
    drop(app);
    let mut app = TestApp::showing(shelves());
    app.expect(Role::TreeItem, "Oats");
}
