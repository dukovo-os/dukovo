// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person presses in a list, a table, a tree or a grid right after
//! a client's command changed what it lists: a press where another item
//! stood reaches none.

// The component's methods take it and each key by reference, as the
// builders' signatures give them.
#![allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]

use dukui_platform::Headless;
use serde_json::json;

use super::AppHost;
use super::guard_tests::{REST, called, click};
use super::service_tests::{MS, app, connect, open, pass, settle};
use crate::actions::link::Far;
use crate::collection::{ListKind, Selection, SelectionChange, TreeChildren};
use crate::element::{Kind, Node};
use crate::layout::Point;
use crate::window::Window;
use crate::{
    Commands, Component, Cx, Element, IntoElement as _, Keys, Text, col, grid_list, list, table,
    table_column, text, tree,
};

/// What a rack shows its things in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    List,
    Table,
    Tree,
    Grid,
}

/// Things on a rack, and those the person opened.
struct Rack {
    shown: Shown,
    things: Vec<u32>,
    selection: Selection<u32>,
    opened: Vec<u32>,
}

#[derive(Commands)]
#[commands(component = Rack, prefix = "rack")]
enum RackCommand {
    /// Puts other things on the rack.
    Put { things: Vec<u32> },
    /// The person selected things.
    #[command(internal)]
    Select(SelectionChange<u32>),
    /// Opens a thing.
    Open { thing: u32 },
    /// Closes what is open.
    #[command(view)]
    Close,
}

impl Rack {
    fn things(&self) -> Keys<u32> {
        self.things.iter().copied().collect()
    }

    fn nothing_in(&self, _: &u32) -> TreeChildren<u32> {
        TreeChildren::None
    }

    fn row(&self, thing: &u32) -> Element<RackCommand> {
        text(Text::data(&format!("Thing {thing}"))).into_element()
    }

    fn open(&self, thing: &u32) -> RackCommand {
        RackCommand::Open { thing: *thing }
    }
}

impl Component for Rack {
    type Command = RackCommand;

    fn view(&self) -> Element<RackCommand> {
        let named = |_: &Rack, thing: &u32| Text::data(&format!("Thing {thing}"));
        let things = match self.shown {
            Shown::List => list(Rack::things, Rack::row)
                .selection(&self.selection, RackCommand::Select)
                .on_activate(Rack::open)
                .row_name(named)
                .into_element(),
            Shown::Table => {
                table(Rack::things, [table_column(Text::verbatim("Name"), Rack::row).id("name")])
                    .selection(&self.selection, RackCommand::Select)
                    .on_activate(Rack::open)
                    .row_name(named)
                    .into_element()
            }
            Shown::Tree => tree(Rack::things, Rack::nothing_in, Rack::row)
                .selection(&self.selection, RackCommand::Select)
                .on_activate(Rack::open)
                .into_element(),
            Shown::Grid => grid_list(Rack::things, Rack::row)
                .columns(3)
                .selection(&self.selection, RackCommand::Select)
                .on_activate(Rack::open)
                .into_element(),
        };
        col![things].into_element()
    }

    fn run(&mut self, command: RackCommand, _: &mut Cx<Rack>) {
        match command {
            RackCommand::Put { things } => self.things = things,
            RackCommand::Select(change) => self.selection.apply(change),
            RackCommand::Open { thing } => self.opened.push(thing),
            RackCommand::Close => self.opened.clear(),
        }
    }
}

/// The app with things 1 to 6 on a rack, and the service.
fn rack(shown: Shown) -> (AppHost<Headless>, Far) {
    let mut host = app();
    let selection = Selection::default();
    let rack = Rack { shown, things: (1..=6).collect(), selection, opened: Vec::new() };
    open(&mut host, Window::new(rack));
    let (far, _) = connect(&mut host);
    settle(&mut host);
    pass(REST);
    (host, far)
}

/// The path of the list in `node`, which is at `path`.
fn list_in(node: &Node, path: &mut Vec<usize>) -> bool {
    let is_list = |kind: &dyn std::any::Any| kind.is::<ListKind>();
    if matches!(&node.kind, Kind::Widget(kind) if is_list(kind.as_ref())) {
        return true;
    }
    node.children.iter().enumerate().any(|(index, child)| {
        path.push(index);
        let found = list_in(child, path);
        if !found {
            path.pop();
        }
        found
    })
}

/// The path of the element that shows the item at `index`.
fn item(host: &mut AppHost<Headless>, index: usize) -> Vec<usize> {
    let mut path = Vec::new();
    assert!(list_in(host.windows[0].view.as_ref().unwrap(), &mut path));
    match with_rack(host, |rack| rack.shown) {
        Shown::Grid => path.extend([index / 3, 0, index % 3]),
        Shown::List | Shown::Table | Shown::Tree => path.push(index),
    }
    path
}

/// The middle of the element that shows the item at `index`.
fn place(host: &mut AppHost<Headless>, index: usize) -> Point {
    let path = item(host, index);
    host.windows[0].tree.place_of(&path).unwrap().center()
}

fn with_rack<T: 'static>(host: &mut AppHost<Headless>, read: impl FnOnce(&Rack) -> T) -> T {
    let root = host.windows[0].root;
    host.app.runtime.with_component(root, |rack| read(rack.downcast_ref().unwrap())).unwrap()
}

fn selected(host: &mut AppHost<Headless>) -> Vec<u32> {
    with_rack(host, |rack| rack.selection.keys().iter().copied().collect())
}

fn opened(host: &mut AppHost<Headless>) -> Vec<u32> {
    with_rack(host, |rack| rack.opened.clone())
}

const NONE: [u32; 0] = [];

#[test]
fn a_press_where_a_client_put_another_item_or_none_reaches_no_item() {
    for shown in [Shown::List, Shown::Table, Shown::Tree, Shown::Grid] {
        let (mut host, mut far) = rack(shown);
        let (first, second, last) = (place(&mut host, 0), place(&mut host, 1), place(&mut host, 5));
        called(&mut host, &mut far, "rack.put", json!({ "things": [1, 3, 2, 4] }));
        click(&mut host, second);
        click(&mut host, last);
        assert_eq!(selected(&mut host), NONE, "{shown:?}: the person saw other things there");
        click(&mut host, first);
        assert_eq!(selected(&mut host), [1], "{shown:?}: the first thing kept its place");
        pass(500 * MS);
        click(&mut host, second);
        assert_eq!(selected(&mut host), [3], "{shown:?}");
    }
}

#[test]
fn a_double_click_where_a_client_put_another_item_opens_nothing() {
    let (mut host, mut far) = rack(Shown::List);
    let second = place(&mut host, 1);
    called(&mut host, &mut far, "rack.put", json!({ "things": [1, 3, 2] }));
    click(&mut host, second);
    click(&mut host, second);
    assert_eq!(opened(&mut host), NONE);
    pass(500 * MS);
    click(&mut host, second);
    click(&mut host, second);
    assert_eq!(opened(&mut host), [3]);
}

#[test]
fn a_press_on_an_item_that_stayed_selects_it_after_a_client_s_view_command() {
    let (mut host, mut far) = rack(Shown::List);
    let second = place(&mut host, 1);
    called(&mut host, &mut far, "rack.close", json!({}));
    click(&mut host, second);
    assert_eq!(selected(&mut host), [2]);
}
