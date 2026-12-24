// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop: its icons, the desktops of the screens, and the end of the
//! taskbar that shows the desktop.
//!
//! The icons are a list that the person made, so putting the page back
//! leaves it. A change of the list keeps what the desktop does not read in
//! their file, as desktopd(8) does.

use dukui::Attributes;
use dukui::prelude::*;
use serde_json::{Value, json};
use settings_file::desktop::{At, ICON_SIZES, ICONS_MOST, Item, items_over};

use super::{Group, Page};
use crate::change::Edit;
use crate::key::Key::{self, Desktop, Windows};
use crate::rows::{Row, TARGET, choice, heading, link, note, own, slider, ticks};
use crate::store::{App, Store, StoreCommand};

const SHOW: Key = Desktop("icons.show");
pub(super) const ITEMS: Key = Desktop("icons.items");
const SORT: Key = Desktop("icons.sort");
const ARRANGE: Key = Desktop("icons.arrange");
const STRIP: Key = Desktop("taskbar.show_desktop");

/// The apps that have a box of their own, in the order of the boxes.
const BOXED: [&str; 3] = ["settings", "help", "terminal"];

pub(super) const PAGE: Page = Page {
    id: "desktop",
    group: Group::Personalize,
    title: || t!("desktop-page"),
    words: || t!("desktop-page-words"),
    rows,
    stays,
    ..Page::PLAIN
};

/// Why the rows of the icons do nothing.
fn hidden(store: &Store) -> Option<Text> {
    (!store.is_on(SHOW)).then(|| t!("icons-hidden"))
}

fn rows() -> Vec<Row> {
    vec![
        heading(t!("desktop-icons")),
        ticks([(SHOW, t!("icons-show"))]),
        own("desktop-apps", [ITEMS], Apps::new)
            .label(t!("show"))
            .words(t!("desktop-apps-words"))
            .only_with(|store| BOXED.iter().any(|id| store.has_app(id))),
        slider(Desktop("icons.size"), t!("bar-size"))
            .whole(ICON_SIZES, 1)
            .ends(t!("small"), t!("large"))
            .dimmed_as_above(hidden),
        own("desktop-order", [SORT], Order::new).label(t!("icon-order")).words(t!("icon-order")),
        ticks([
            (Desktop("icons.grid"), t!("icons-grid")),
            (ARRANGE, t!("icons-arrange")),
            (Desktop("icons.one_press"), t!("icons-one-press")),
        ])
        .dimmed_as_above(hidden),
        choice(
            Desktop("icons.screens"),
            t!("icons-on"),
            [("main", t!("screens-main")), ("all", t!("screens-all"))],
        )
        .dimmed_as_above(hidden),
        note(t!("icons-drag")).beside(),
        heading(t!("desktops-heading")),
        ticks([
            (Windows("windows.desktops_together"), t!("desktops-together")),
            (Windows("windows.keep_desktops"), t!("desktops-keep")),
        ]),
        choice(
            Windows("windows.corner"),
            t!("corner"),
            [
                ("off", t!("corner-off")),
                ("spread", t!("corner-spread")),
                ("overview", t!("corner-overview")),
                ("desktop", t!("corner-desktop")),
            ],
        ),
        heading(t!("showing-desktop")),
        ticks([(STRIP, t!("strip-shows"))]),
        ticks([(Desktop("taskbar.look_through"), t!("strip-look"))])
            .dimmed(|store| (!store.is_on(STRIP)).then(|| t!("strip-off"))),
        link(None, t!("change-the-wallpaper"), "wallpaper").beside(),
    ]
}

/// The icons are the person's: they and their places stay.
fn stays(key: Key, _built: &Value, own: &Value, _plugged: Option<&[String]>) -> Option<Value> {
    (key == ITEMS).then(|| own.clone())
}

/// The icons that `value`, the key's own as the desktop reads it, has.
fn items_of(value: &Value) -> Vec<Item> {
    let item = |entry: &Value| {
        let cell = |at: usize| entry.get("at")?.get(at)?.as_f64();
        Some(Item {
            launcher: entry.get("launcher")?.as_str()?.to_owned(),
            name: entry.get("name").and_then(Value::as_str).map(str::to_owned),
            at: cell(0).zip(cell(1)).map(|(column, row)| At::new(column, row)),
        })
    };
    value.as_array().into_iter().flatten().filter_map(item).collect()
}

/// The icon of `launcher` on the desktop, with its place in the list.
pub(super) fn icon_of(store: &Store, launcher: &str) -> Option<(usize, Item)> {
    let is_its = |(_, item): &(usize, Item)| item.launcher == launcher;
    items_of(&store.value(ITEMS)).into_iter().enumerate().find(is_its)
}

/// Has the desktop show `launcher`, or not.
pub(super) fn put_icon(launcher: String, there: bool) -> StoreCommand {
    StoreCommand::Edit(ITEMS, edit(move |items| put(items, &launcher, there)))
}

/// Puts `icon` back at the place `at` of the list.
pub(super) fn icon_back(at: usize, icon: Item) -> StoreCommand {
    let back = edit(move |items| {
        if !items.iter().any(|item| item.launcher == icon.launcher) && items.len() < ICONS_MOST {
            items.insert(at.min(items.len()), icon.clone());
        }
    });
    StoreCommand::Edit(ITEMS, back)
}

/// The edit of the list that does `change` to the icons that the file has by
/// then.
fn edit(change: impl Fn(&mut Vec<Item>) + Send + Sync + 'static) -> Edit {
    Edit::over(move |value, had| {
        let was = items_of(&value);
        let mut now = was.clone();
        change(&mut now);
        items_over(had, &was, &now)
    })
}

/// Puts the icon of `launcher` last, as desktopd(8) does, or takes it off.
fn put(items: &mut Vec<Item>, launcher: &str, there: bool) {
    if !there {
        items.retain(|item| item.launcher != launcher);
    } else if !items.iter().any(|item| item.launcher == launcher) && items.len() < ICONS_MOST {
        items.push(Item::new(launcher));
    }
}

/// Puts `items` in the order of `order`, those it does not name last, and
/// has none of those it names keep a place, as desktopd(8) does.
fn ordered(items: &mut [Item], order: &[String]) {
    let rank = |id: &str| order.iter().position(|its| its == id);
    items.sort_by_key(|item| rank(&item.launcher).unwrap_or(order.len()));
    for item in items.iter_mut().filter(|item| rank(&item.launcher).is_some()) {
        item.at = None;
    }
}

/// The icons of `items` whose apps are among `apps`, in the order `sort`.
/// By kind the system's own come first.
fn sorted(items: &[Item], apps: &[App], sort: &str, systems: impl Fn(&str) -> bool) -> Vec<String> {
    let mut there: Vec<(bool, &str, &str)> = items
        .iter()
        .filter_map(|item| {
            let app = apps.iter().find(|app| app.id == item.launcher)?;
            let name = item.name.as_ref().unwrap_or(&app.name);
            let later = sort == "kind" && !systems(&item.launcher);
            Some((later, name.as_str(), item.launcher.as_str()))
        })
        .collect();
    there.sort_by(|a, b| {
        let names = || collate::compare(a.1, b.1);
        a.0.cmp(&b.0).then_with(names).then_with(|| a.2.cmp(b.2))
    });
    there.into_iter().map(|(.., id)| id.to_owned()).collect()
}

/// What an app of [`BOXED`] is called.
fn name(id: &str) -> Text {
    match id {
        "settings" => t!("place-settings"),
        "help" => t!("place-help"),
        _ => t!("desktop-terminal"),
    }
}

/// A box for each app of [`BOXED`] that the computer has, ticked while its
/// icon is on the desktop.
struct Apps {
    store: Shared<Store>,
}

#[derive(Clone, Debug, PartialEq)]
enum AppsCommand {
    /// The icon is on the desktop or not.
    On(&'static str, bool),
}

impl Commands for AppsCommand {
    fn id(&self) -> &'static str {
        "desktop.icon"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        let AppsCommand::On(id, _) = self;
        Some(name(id))
    }
}

impl SetsValue<bool> for AppsCommand {
    fn with_value(self, value: bool) -> AppsCommand {
        let AppsCommand::On(id, _) = self;
        AppsCommand::On(id, value)
    }
}

impl Apps {
    fn new(store: Shared<Store>) -> Apps {
        Apps { store }
    }
}

impl Component for Apps {
    type Command = AppsCommand;

    fn view(&self) -> Element<AppsCommand> {
        let store = self.store.get();
        let items = items_of(&store.value(ITEMS));
        let boxes = BOXED.into_iter().filter(|id| store.has_app(id)).map(|id| {
            let there = items.iter().any(|item| item.launcher == id);
            let tick = toggle(there, move |on| AppsCommand::On(id, on));
            tick.id(id).key(id).min_height(TARGET)
        });
        let why = hidden(&store).map(|why| text(why).caption());
        col![wrap(boxes).spacing(Space::Unrelated), why].spacing(Space::Tight)
    }

    fn command_state(&self, _: &AppsCommand) -> CommandState {
        let store = self.store.get();
        if store.is_fixed(ITEMS) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        hidden(&store).map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn run(&mut self, command: AppsCommand, cx: &mut Cx<Apps>) {
        let AppsCommand::On(id, on) = command;
        cx.send(&self.store, put_icon(id.to_owned(), on));
    }
}

/// The box of the order, which is made once, when it is chosen.
struct Order {
    store: Shared<Store>,
}

#[derive(Clone, Debug, PartialEq)]
enum OrderCommand {
    Choose(String),
}

impl Commands for OrderCommand {
    fn id(&self) -> &'static str {
        "desktop.order"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(t!("icon-order"))
    }
}

impl SetsValue<String> for OrderCommand {
    fn with_value(self, value: String) -> OrderCommand {
        OrderCommand::Choose(value)
    }
}

impl Order {
    fn new(store: Shared<Store>) -> Order {
        Order { store }
    }
}

impl Component for Order {
    type Command = OrderCommand;

    fn view(&self) -> Element<OrderCommand> {
        let now = self.store.get().value(SORT).as_str().unwrap_or_default().to_owned();
        dukui::choice(now, OrderCommand::Choose)
            .of(["none", "name", "kind"].map(str::to_owned))
            .label(|word: &String| match word.as_str() {
                "name" => t!("order-name"),
                "kind" => t!("order-kind"),
                _ => t!("order-mine"),
            })
            .combo()
            .accessible_name(t!("icon-order"))
            .width(Length::Fixed(240.0))
    }

    fn command_state(&self, _: &OrderCommand) -> CommandState {
        let store = self.store.get();
        if store.is_fixed(SORT) || store.is_fixed(ITEMS) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        hidden(&store).map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn run(&mut self, command: OrderCommand, cx: &mut Cx<Order>) {
        let OrderCommand::Choose(sort) = command;
        let store = self.store.get();
        let word = |word: String| Edit::new(move |_| json!(word));
        let mut changes = vec![(SORT, word(sort.clone()))];
        if sort == "none" {
            // Where the person puts them is kept only while the icons are
            // not arranged by themselves.
            if store.is_on(ARRANGE) && !store.is_fixed(ARRANGE) {
                changes.push((ARRANGE, Edit::new(|_| json!(false))));
            }
        } else {
            let items = items_of(&store.value(ITEMS));
            let order = sorted(&items, &store.apps(), &sort, |id| store.is_systems(id));
            changes.push((ITEMS, edit(move |items| ordered(items, &order))));
        }
        drop(store);
        cx.send(&self.store, StoreCommand::EditAll(changes));
    }
}
