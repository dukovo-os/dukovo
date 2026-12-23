// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shopping list that AI clients can use, and its tests (with the
//! `testing` feature), as the handbook's chapter on AI clients has them.
//! Its messages are in `i18n/en-US/groceries.ftl`, and the record of its
//! commands, queries and prompts in `commands/grocery.toml`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use dukui::prelude::*;
use dukui::{ActsOn, Prompt, prompts, queries};

// ANCHOR: commands
/// The number of one thing on the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, CommandArg)]
struct ItemId(u32);

/// What a person, a script or an AI client can do with the list.
#[derive(Commands)]
#[commands(model = Groceries, prefix = "grocery")]
enum GroceryCommand {
    /// Adds a thing to buy.
    #[command(local)]
    Add { name: String },

    /// Sends one thing on the list to the person's shop.
    #[command(uses("network.outbound"))]
    Order { item: ItemId },

    /// Empties the list.
    #[command(destructive)]
    Clear,
}
// ANCHOR_END: commands

// ANCHOR: model
/// The list.
#[derive(Default)]
struct Groceries {
    items: BTreeMap<ItemId, String>,
    last: u32,
    ordered: Vec<ItemId>,
}

impl Model for Groceries {
    type Command = GroceryCommand;

    fn declare(d: &mut Declare<Groceries>) {
        d.reports_touched().names::<ItemId>().queries().prompts();
    }

    /// What a card shows, and a yes is held to, besides the arguments.
    fn acts_on(&self, command: &GroceryCommand, on: &mut ActsOn) {
        if matches!(command, GroceryCommand::Clear) {
            let listed: Vec<&str> = self.items.values().map(String::as_str).collect();
            on.text(Text::message("grocery-list"), Text::data(&listed.join(", ")));
        }
    }

    fn run(&mut self, command: GroceryCommand, cx: &mut ModelCx<Groceries>) {
        match command {
            GroceryCommand::Add { name } => {
                self.last += 1;
                self.items.insert(ItemId(self.last), name);
                cx.touched(ItemId(self.last));
            }
            GroceryCommand::Order { item } => {
                // A client's change to this thing is asked about here.
                cx.sending_from(&Shared::<Groceries>::of_app(), &item);
                self.ordered.push(item);
            }
            GroceryCommand::Clear => {
                for item in std::mem::take(&mut self.items).into_keys() {
                    cx.removed(item);
                }
            }
        }
    }
}

impl Names<ItemId> for Groceries {
    /// What a card calls a thing, which is never its number.
    fn name(&self, item: &ItemId) -> Option<Text> {
        self.items.get(item).map(|name| Text::data(name))
    }
}
// ANCHOR_END: model

// ANCHOR: queries
#[queries]
impl Groceries {
    /// What is on the list.
    fn items(&self) -> Vec<String> {
        self.items.values().cloned().collect()
    }

    /// The numbers of what is on the list.
    fn ids(&self) -> Vec<ItemId> {
        self.items.keys().copied().collect()
    }
}

// A method as an app writes it, whatever it reads.
#[allow(clippy::unused_self)]
#[prompts]
impl Groceries {
    /// Asks for dinners that use the list.
    fn plan_dinners(&self) -> Prompt {
        Prompt::new().user(Text::message("grocery-prompt-plan-dinners"))
    }
}
// ANCHOR_END: queries

/// The app's window.
#[derive(Default)]
struct List;

/// What the window alone does.
#[derive(Commands)]
#[commands(prefix = "grocery-window")]
enum ListCommand {
    /// Shows the list again.
    #[command(view)]
    Refresh,
}

impl Component for List {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let items = Shared::<Groceries>::of_app().get().items();
        col![text(Text::data(&items.join(", "))), button(ListCommand::Refresh)].into_element()
    }

    fn run(&mut self, ListCommand::Refresh: ListCommand, _cx: &mut Cx<Self>) {}
}

fn groceries() -> App {
    App::new("org.example.groceries").model(Groceries::default()).window(List::default)
}

fn main() -> dukui::Result {
    groceries().launch()
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use dukui::Shared;
    use dukui::testing::{Answer, Explore, TestApp, json};

    use super::*;

    // ANCHOR: test
    #[test]
    fn a_client_adds_only_what_the_person_allows() {
        let mut app = TestApp::new(groceries());
        let call = app.mcp_call("grocery.add", json!({ "name": "Flour" }));
        let card = app.card().expect("a change is asked about");
        assert_eq!(card.text, "Add Flour to the list");
        assert_eq!(card.command, "grocery.add");
        assert!(card.relaxable);
        app.answer_card(Answer::Allow);
        app.settle();
        assert!(call.result().is_ok(), "{}", call.result().text());

        let listed = app.mcp_call("grocery.items", json!({}));
        app.settle();
        assert_eq!(listed.result().structured(), Some(&json!(["Flour"])));
        assert_eq!(app.cards().len(), 1); // reading the list asked nothing
    }

    #[test]
    fn emptying_the_list_is_asked_about_each_time() {
        let mut app = TestApp::new(groceries());
        app.run(GroceryCommand::Add { name: "Eggs".into() });
        app.relax_for_client("Test", "grocery.clear"); // never for this one
        let call = app.mcp_call("grocery.clear", json!({}));
        let card = app.card().expect("what loses data is asked about");
        assert!(card.text.ends_with("List: Eggs"), "{}", card.text);
        assert!(!card.relaxable);
        app.answer_card(Answer::Deny);
        app.settle();
        assert_eq!(call.result().text(), "The person declined.");
        assert_eq!(Shared::<Groceries>::of_app().get().items(), ["Eggs"]);
    }
    // ANCHOR_END: test

    // ANCHOR: marks
    #[test]
    fn a_client_s_thing_stays_marked_until_the_person_sees_it() {
        let mut app = TestApp::new(groceries());
        app.relax_for_client("Test", "grocery.add");
        app.mcp_call("grocery.add", json!({ "name": "Caviar" }));
        app.settle();
        let marks = app.marks::<Groceries>();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].first, "grocery.add");
    }
    // ANCHOR_END: marks

    #[test]
    fn random_use_breaks_no_rule() {
        let mut app = TestApp::new(groceries());
        app.explore(Explore::steps(50).seed(7));
    }
}
