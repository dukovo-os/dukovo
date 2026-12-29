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
use file_kit::places::{self, Place};
use serde_json::{Value, json};
use settings_file::desktop::{At, ICON_SIZES, ICONS_MOST, Item, Sort, items_over};

use super::{Group, Page};
use crate::ai::{Ai, Can};
use crate::change::Edit;
use crate::key::Key::{self, Desktop, Windows};
use crate::rows::{Row, TARGET, choice, heading, link, note, own, slider, ticks};
use crate::store::{App, Store, StoreCommand};

const SHOW: Key = Desktop("icons.show");
pub(super) const ITEMS: Key = Desktop("icons.items");
const SORT: Key = Desktop("icons.sort");
const ARRANGE: Key = Desktop("icons.arrange");
const STRIP: Key = Desktop("taskbar.show_desktop");

/// What has a box of its own beside the files and the drives, in the order
/// of the boxes: the places, each with its key, and apps.
const PLACES: [Key; 3] = [Desktop("icons.computer"), Desktop("icons.home"), Desktop("icons.trash")];
const APPS: [&str; 3] = ["settings", "help", "terminal"];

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

/// What the box is called that has `what` on the desktop: beside the page's
/// other boxes its name does, and by itself that would be the thing.
fn shows(what: Text) -> Text {
    t!("found-headed", heading = t!("show"), row = what)
}

fn rows() -> Vec<Row> {
    vec![
        heading(t!("desktop-icons")),
        ticks([(SHOW, t!("icons-show"))]).ai(Ai::Change),
        ticks([
            (Desktop("icons.files"), t!("icons-files")),
            (Desktop("icons.drives"), t!("icons-drives")),
        ])
        .label(t!("show"))
        .words(t!("icons-files-words"))
        .dimmed(hidden)
        .ai(Ai::Change),
        own("desktop-shown", PLACES.into_iter().chain([ITEMS]), Boxes::new)
            .words(t!("desktop-apps"))
            .words(t!("desktop-apps-words"))
            .beside()
            .ai(Ai::Read)
            .lets(PLACES[0], shows(places::computer()), Can::OnOff(None), Ai::Change)
            .lets(PLACES[1], shows(Place::Home.words()), Can::OnOff(None), Ai::Change)
            .lets(PLACES[2], shows(places::trash()), Can::OnOff(None), Ai::Change),
        slider(Desktop("icons.size"), t!("bar-size"))
            .whole(ICON_SIZES, 1)
            .ends(t!("small"), t!("large"))
            .dimmed_as_above(hidden)
            .ai(Ai::Change),
        own("desktop-order", [SORT], Order::new)
            .label(t!("icon-order"))
            .words(t!("icon-order"))
            .ai(Ai::Read),
        ticks([
            (Desktop("icons.grid"), t!("icons-grid")),
            (ARRANGE, t!("icons-arrange")),
            (Desktop("icons.one_press"), t!("icons-one-press")),
        ])
        .dimmed_as_above(hidden)
        .ai(Ai::Change),
        choice(
            Desktop("icons.screens"),
            t!("icons-on"),
            [("main", t!("screens-main")), ("all", t!("screens-all"))],
        )
        .dimmed_as_above(hidden)
        .ai(Ai::Change),
        note(t!("icons-drag")).beside(),
        heading(t!("desktops-heading")),
        ticks([
            (Windows("windows.desktops_together"), t!("desktops-together")),
            (Windows("windows.keep_desktops"), t!("desktops-keep")),
        ])
        .ai(Ai::Change),
        choice(
            Windows("windows.corner"),
            t!("corner"),
            [
                ("off", t!("corner-off")),
                ("spread", t!("corner-spread")),
                ("overview", t!("corner-overview")),
                ("desktop", t!("corner-desktop")),
            ],
        )
        .ai(Ai::Change),
        heading(t!("showing-desktop")),
        ticks([(STRIP, t!("strip-shows"))]).ai(Ai::Change),
        ticks([(Desktop("taskbar.look_through"), t!("strip-look"))])
            .dimmed(|store| (!store.is_on(STRIP)).then(|| t!("strip-off")))
            .ai(Ai::Change),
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
/// By kind the system's own come first. An app has no size and no time: any
/// other order has them by name.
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

/// What a box of [`Boxes`] is of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Boxed {
    /// One of [`PLACES`].
    Place(Key),
    /// One of [`APPS`].
    App(&'static str),
}

impl Boxed {
    /// What it is called.
    fn name(self) -> Text {
        match self {
            Boxed::Place(Desktop("icons.computer")) => places::computer(),
            Boxed::Place(Desktop("icons.trash")) => places::trash(),
            Boxed::Place(_) => Place::Home.words(),
            Boxed::App("settings") => t!("place-settings"),
            Boxed::App("help") => t!("place-help"),
            Boxed::App(_) => t!("desktop-terminal"),
        }
    }

    /// The key that it changes.
    fn key(self) -> Key {
        match self {
            Boxed::Place(key) => key,
            Boxed::App(_) => ITEMS,
        }
    }

    /// The ID of its box.
    fn id(self) -> &'static str {
        match self {
            Boxed::Place(key) => key.name(),
            Boxed::App(id) => id,
        }
    }
}

/// A box for each of [`PLACES`], and of [`APPS`] that the computer has,
/// ticked while its icon is on the desktop.
struct Boxes {
    store: Shared<Store>,
}

#[derive(Clone, Debug, PartialEq)]
enum BoxesCommand {
    /// The icon is on the desktop or not.
    On(Boxed, bool),
}

impl Commands for BoxesCommand {
    fn id(&self) -> &'static str {
        "desktop.icon"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        let BoxesCommand::On(boxed, _) = self;
        Some(boxed.name())
    }
}

impl SetsValue<bool> for BoxesCommand {
    fn with_value(self, value: bool) -> BoxesCommand {
        let BoxesCommand::On(boxed, _) = self;
        BoxesCommand::On(boxed, value)
    }
}

impl Boxes {
    fn new(store: Shared<Store>) -> Boxes {
        Boxes { store }
    }
}

impl Component for Boxes {
    type Command = BoxesCommand;

    fn view(&self) -> Element<BoxesCommand> {
        let store = self.store.get();
        let items = items_of(&store.value(ITEMS));
        let apps = APPS.into_iter().filter(|id| store.has_app(id)).map(Boxed::App);
        let boxes = PLACES.into_iter().map(Boxed::Place).chain(apps).map(|boxed| {
            let there = match boxed {
                Boxed::Place(key) => store.is_on(key),
                Boxed::App(id) => items.iter().any(|item| item.launcher == id),
            };
            let tick = toggle(there, move |on| BoxesCommand::On(boxed, on));
            tick.id(boxed.id()).key(boxed.id()).min_height(TARGET)
        });
        wrap(boxes).spacing(Space::Unrelated)
    }

    fn command_state(&self, command: &BoxesCommand) -> CommandState {
        let BoxesCommand::On(boxed, _) = command;
        let store = self.store.get();
        if store.is_fixed(boxed.key()) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        hidden(&store).map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn run(&mut self, command: BoxesCommand, cx: &mut Cx<Boxes>) {
        let change = match command {
            BoxesCommand::On(Boxed::App(id), on) => put_icon(id.to_owned(), on),
            BoxesCommand::On(Boxed::Place(key), on) => {
                StoreCommand::Edit(key, Edit::new(move |_| json!(on)))
            }
        };
        cx.send(&self.store, change);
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
            .of(Sort::WORDS.map(|(word, _)| word.to_owned()))
            .label(|word: &String| match word.as_str() {
                "name" => t!("order-name"),
                "changed" => t!("order-changed"),
                "kind" => t!("order-kind"),
                "size" => t!("order-size"),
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
