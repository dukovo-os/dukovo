// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas's sidebar has, in the order that the person drags it into: the
//! favorites, and the folders of the home, each with a box to tick. Below
//! the list is the box that says whether a new folder of the home joins it.
//!
//! In which order the folders stand and which show says
//! `file_kit::sidebar`, as it does for the sidebar itself. Folders come and
//! go here as they do in the home.

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::language::Language;
use file_kit::list::{Folder, News, Only, Phase, Setup};
use file_kit::order::Order;
use file_kit::places::Places;
use file_kit::sidebar::{InHome, of_home};
use serde_json::{Value, json};
use settings_file::files::{PLACES_MOST, Sidebar as Settings};

use super::lists::{ROW, line, no_box};
use crate::change::Edit;
use crate::key::Key::{self, Files};
use crate::look::{Ground, grip};
use crate::pages::super_menu::{moved, stepped};
use crate::store::{Store, StoreCommand};

pub(super) const JOIN: Key = Files("sidebar.join");
pub(super) const FAVORITES: Key = Files("sidebar.favorites");
pub(super) const ORDER: Key = Files("sidebar.order");
pub(super) const HIDDEN: Key = Files("sidebar.hidden");

/// What the list itself moves the picked row by, and takes a favorite out.
const UP: &[&str] = &["Alt+Up"];
const DOWN: &[&str] = &["Alt+Down"];
const REMOVE: &[&str] = &["Delete"];

/// The part of the sidebar that a row is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Group {
    /// What the person keeps at hand.
    Favorites,
    /// The folders of the home.
    Home,
}

/// A row, known by its group and its path: a favorite may be a folder of the
/// home too.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Row(Group, String);

/// What is done with the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SidebarCommand {
    /// What the home has.
    Home(News),
    /// The folder shows or does not.
    Show(String, bool),
    /// The folder shows if it did not, and does not if it did.
    Turn(Row),
    /// The row goes to another place.
    Move(Row, Place<Row, Group>),
    /// The row that is picked goes before the one above it.
    Up,
    /// The row that is picked goes after the one below it.
    Down,
    /// The favorite that is picked is none any longer.
    Remove,
    /// New folders of the home join, or do not.
    Join(bool),
    /// The person went to another row.
    Pick(SelectionChange<Row>),
}

impl Commands for SidebarCommand {
    fn id(&self) -> &'static str {
        match self {
            SidebarCommand::Home(_) => "sidebar.home",
            SidebarCommand::Show(..) => "sidebar.show",
            SidebarCommand::Turn(_) => "sidebar.turn",
            SidebarCommand::Move(..) => "sidebar.move",
            SidebarCommand::Up => "sidebar.up",
            SidebarCommand::Down => "sidebar.down",
            SidebarCommand::Remove => "sidebar.remove",
            SidebarCommand::Join(_) => "sidebar.join",
            SidebarCommand::Pick(_) => "sidebar.pick",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SidebarCommand::Home(_) | SidebarCommand::Pick(_) => Attributes::new().internal(),
            // What dragging a row does, for who does not drag.
            SidebarCommand::Up => Attributes::new().standard("file.move-to").shortcuts(UP),
            SidebarCommand::Down => Attributes::new().standard("file.move-to").shortcuts(DOWN),
            SidebarCommand::Remove => Attributes::new().shortcuts(REMOVE),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            // The folder's name stands after its icon, not at the box.
            SidebarCommand::Show(..) => Some(Text::verbatim("")),
            SidebarCommand::Up => Some(t!("place-up")),
            SidebarCommand::Down => Some(t!("place-down")),
            SidebarCommand::Remove => Some(t!("favorite-remove")),
            SidebarCommand::Join(_) => Some(t!("sidebar-join")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for SidebarCommand {
    fn with_value(self, value: bool) -> SidebarCommand {
        match self {
            SidebarCommand::Show(path, _) => SidebarCommand::Show(path, value),
            SidebarCommand::Join(_) => SidebarCommand::Join(value),
            other => other,
        }
    }
}

/// The words of the list `value`.
fn words_of(value: &Value) -> Vec<String> {
    let words = value.as_array().into_iter().flatten().filter_map(Value::as_str);
    words.map(str::to_owned).collect()
}

/// The path of the favorite `entry`, as `sidebar.favorites` has it.
fn path_of(entry: &Value) -> Option<&str> {
    entry.as_str().or_else(|| entry.get("path")?.as_str())
}

/// The edits after which `all`, the folders of the home as they are to stand,
/// are known one by one: each keeps its place, and one that does not show is
/// hidden. A folder that comes later is then told from these.
fn settled(all: &[InHome]) -> Vec<(Key, Edit)> {
    let order: Vec<String> = all.iter().take(PLACES_MOST).map(|its| its.path.clone()).collect();
    let (shown, out): (Vec<InHome>, Vec<InHome>) = all.iter().cloned().partition(|its| its.shows);
    let hide = move |value: Value| {
        let mut hidden = words_of(&value);
        hidden.retain(|path| !shown.iter().any(|its| its.path == *path));
        let new = out.iter().filter(|its| !hidden.contains(&its.path));
        let new: Vec<String> = new.map(|its| its.path.clone()).collect();
        hidden.extend(new);
        json!(hidden)
    };
    vec![(ORDER, Edit::new(move |_| json!(order))), (HIDDEN, Edit::new(hide))]
}

/// The favorites `entries` in the order that `order` makes of their paths.
fn reordered(entries: &Value, order: impl Fn(Vec<String>) -> Vec<String>) -> Value {
    let mut entries: Vec<Value> = entries.as_array().cloned().unwrap_or_default();
    let paths = entries.iter().filter_map(path_of).map(str::to_owned);
    let order = order(paths.collect());
    entries.sort_by_key(|entry| {
        let path = path_of(entry);
        order.iter().position(|its| Some(its.as_str()) == path)
    });
    entries.into()
}

/// The list, and the box below it.
pub(super) struct Sidebar {
    store: Shared<Store>,
    places: Places,
    /// The home as the disk has it, which is read once the page is looked at.
    home: Folder,
    picked: Selection<Row>,
}

impl Sidebar {
    pub(super) fn new(store: Shared<Store>) -> Sidebar {
        let places = Places::new(store.get().home().to_string_lossy());
        let setup = Setup {
            order: Order::default(),
            hidden: false,
            only: Only::All,
            sizes: false,
            language: Language::of_person(),
            now: dukui::system::now(),
        };
        let home = Folder::new(places.home(), setup);
        Sidebar { store, places, home, picked: Selection::default() }
    }

    fn settings(&self) -> Settings {
        self.store.get().files().sidebar.clone()
    }

    /// The folders of the home in the order of the sidebar.
    fn in_home(&self) -> Vec<InHome> {
        let keys = self.home.keys();
        let items = keys.iter().filter_map(|key| self.home.get(key));
        let folders = items.filter(|item| item.is_folder());
        let paths = folders.map(|item| file_work::join(self.places.home(), &item.name));
        of_home(paths.collect(), &self.settings(), &self.places)
    }

    fn rows(&self) -> Vec<(Row, bool)> {
        let favorites = self.settings().favorites.into_iter();
        let favorites = favorites.map(|its| (Row(Group::Favorites, its.path), true));
        let folders = self.in_home().into_iter();
        let folders = folders.map(|its| (Row(Group::Home, its.path), its.shows));
        favorites.chain(folders).collect()
    }

    fn groups(&self) -> Vec<(Group, usize)> {
        let favorites = self.store.get().files().sidebar.favorites.len();
        let groups = [(Group::Favorites, favorites), (Group::Home, self.in_home().len())];
        groups.into_iter().filter(|(_, rows)| *rows > 0).collect()
    }

    /// What the row is called: a favorite by the person's own name for it.
    fn name(&self, Row(group, path): &Row) -> Text {
        let store = self.store.get();
        let mut favorites = store.files().sidebar.favorites.iter();
        let own = favorites.find(|its| *group == Group::Favorites && its.path == *path);
        own.and_then(|its| its.name.as_deref()).map_or_else(|| self.places.words(path), Text::data)
    }

    fn header(&self, group: Group) -> Element<SidebarCommand> {
        let home = self.places.home();
        let (icon, words) = match group {
            Group::Favorites => ("starred", t!("favorites")),
            Group::Home => (self.places.icon(home), self.places.words(home)),
        };
        Ground::Line.under(line([], Some(icon), words, true))
    }

    fn row(sidebar: &Sidebar, (row, shows): &(Row, bool)) -> Element<SidebarCommand> {
        let Row(group, path) = row;
        let icon = Some(sidebar.places.icon(path));
        let name = sidebar.name(row);
        let grip = grip().into_element();
        if *group == Group::Favorites {
            return Ground::Line.under(line([grip, no_box()], icon, name, true));
        }
        let its = path.clone();
        let tick = toggle(*shows, move |on| SidebarCommand::Show(its.clone(), on))
            .accessible_name(t!("folder-show"))
            .into_element();
        // A row is read as one, so its words say what its box shows.
        let said = if *shows { t!("place-shown") } else { t!("place-hidden") };
        Ground::Line.under(line([grip, tick], icon, name, *shows)).description(said)
    }

    fn menu(&self) -> ContextMenu<SidebarCommand> {
        let Some(picked) = self.picked.only() else { return context_menu![] };
        let rows = self.rows();
        let its: Vec<&Row> =
            rows.iter().map(|(row, _)| row).filter(|its| its.0 == picked.0).collect();
        let (first, last) = (its.first() == Some(&picked), its.last() == Some(&picked));
        context_menu![
            (!first).then(|| item(SidebarCommand::Up)),
            (!last).then(|| item(SidebarCommand::Down)),
            (picked.0 == Group::Favorites).then(|| item(SidebarCommand::Remove)),
        ]
    }

    /// Has the rows of `group` be in the order that `order` makes of their
    /// paths.
    fn orders(
        &self,
        group: Group,
        order: impl Fn(Vec<String>) -> Vec<String> + Send + Sync + 'static,
        cx: &mut Cx<Sidebar>,
    ) {
        if group == Group::Favorites {
            let edit = Edit::new(move |value| reordered(&value, &order));
            cx.send(&self.store, StoreCommand::Edit(FAVORITES, edit));
            return;
        }
        let mut all = self.in_home();
        let paths = order(all.iter().map(|its| its.path.clone()).collect());
        all.sort_by_key(|its| paths.iter().position(|path| *path == its.path));
        cx.send(&self.store, StoreCommand::EditAll(settled(&all)));
    }

    /// Has the folder at `path` show, or not.
    fn show(&self, path: &str, shown: bool, cx: &mut Cx<Sidebar>) {
        let mut all = self.in_home();
        let Some(its) = all.iter_mut().find(|its| its.path == path) else { return };
        its.shows = shown;
        cx.send(&self.store, StoreCommand::EditAll(settled(&all)));
    }

    /// Has new folders join by themselves, or not. Those that are there now
    /// stay as they are when they no longer do.
    fn join(&self, join: bool, cx: &mut Cx<Sidebar>) {
        let mut edits = vec![(JOIN, Edit::new(move |_| json!(join)))];
        edits.extend(settled(&self.in_home()));
        cx.send(&self.store, StoreCommand::EditAll(edits));
    }

    /// Whether the home was read to its end.
    fn is_read(&self) -> bool {
        *self.home.phase() == Phase::Ready
    }
}

/// The path that a row of `group` goes before by where it is put, none for
/// the end; nothing for a place in the other group.
fn before(group: Group, to: Place<Row, Group>) -> Option<Option<String>> {
    match to {
        Place::Before(Row(its, path)) | Place::On(Row(its, path)) => {
            (its == group).then_some(Some(path))
        }
        Place::EndOf(its) => (its == group).then_some(None),
        Place::End => (group == Group::Home).then_some(None),
    }
}

impl Component for Sidebar {
    type Command = SidebarCommand;

    fn view(&self) -> Element<SidebarCommand> {
        let count = self.rows().len() + self.groups().len();
        let places = list(Self::rows, Self::row)
            .key_by(|(row, _): &(Row, bool)| row.clone())
            .row_name(|sidebar: &Sidebar, (row, _): &(Row, bool)| sidebar.name(row))
            .sections(Self::groups, |sidebar: &Sidebar, group: &Group| sidebar.header(*group))
            .selection(&self.picked, SidebarCommand::Pick)
            .single()
            .on_activate(SidebarCommand::Turn)
            .reorder(|moved: Move<Row, Group>| {
                let row = moved.keys.iter().next().cloned();
                SidebarCommand::Move(
                    row.unwrap_or_else(|| Row(Group::Home, String::new())),
                    moved.to,
                )
            })
            .accessible_name(t!("sidebar"))
            .context_menu(Self::menu)
            .offer(SidebarCommand::Up)
            .offer(SidebarCommand::Down)
            .offer(SidebarCommand::Remove)
            .height(Length::Fixed(ROW * count as f64));
        let join = self.settings().join;
        col![
            text(t!("sidebar-order")).min_height(ROW),
            Ground::Edge.under(places),
            toggle(join, SidebarCommand::Join),
        ]
        .spacing(6.0)
    }

    fn subscriptions(&self) -> Subscriptions<SidebarCommand> {
        subscriptions![self.home.news(SidebarCommand::Home)]
    }

    fn command_state(&self, command: &SidebarCommand) -> CommandState {
        let store = self.store.get();
        let keys: &[Key] = match command {
            SidebarCommand::Home(_) | SidebarCommand::Pick(_) => &[],
            SidebarCommand::Remove => &[FAVORITES],
            SidebarCommand::Join(_) => &[JOIN, ORDER, HIDDEN],
            SidebarCommand::Up | SidebarCommand::Down => match self.picked.only() {
                Some(Row(Group::Favorites, _)) => &[FAVORITES],
                _ => &[ORDER, HIDDEN],
            },
            SidebarCommand::Move(Row(Group::Favorites, _), _) => &[FAVORITES],
            SidebarCommand::Move(..) | SidebarCommand::Show(..) | SidebarCommand::Turn(_) => {
                &[ORDER, HIDDEN]
            }
        };
        if keys.iter().any(|key| store.is_fixed(*key)) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        let picked = self.picked.only().map(|Row(group, _)| *group);
        match command {
            SidebarCommand::Up | SidebarCommand::Down if picked.is_none() => {
                CommandState::unavailable(t!("place-none"))
            }
            SidebarCommand::Remove if picked != Some(Group::Favorites) => {
                CommandState::unavailable(t!("favorite-none"))
            }
            // The folders are noted one by one, so all have to be known.
            _ if keys.contains(&ORDER) && !self.is_read() => {
                CommandState::unavailable(t!("sidebar-reading"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: SidebarCommand, cx: &mut Cx<Sidebar>) {
        match command {
            SidebarCommand::Home(news) => {
                self.home.hear(news, cx);
            }
            SidebarCommand::Show(path, shown) => self.show(&path, shown, cx),
            SidebarCommand::Turn(Row(Group::Favorites, _)) => {}
            SidebarCommand::Turn(Row(Group::Home, path)) => {
                let shown = self.in_home().iter().any(|its| its.path == path && its.shows);
                self.show(&path, !shown, cx);
            }
            SidebarCommand::Move(Row(group, path), to) => {
                let Some(before) = before(group, to) else { return };
                self.orders(group, move |all| moved(all, &path, before.as_deref()), cx);
            }
            SidebarCommand::Up | SidebarCommand::Down => {
                let Some(Row(group, path)) = self.picked.only().cloned() else { return };
                let up = command == SidebarCommand::Up;
                self.orders(group, move |all| stepped(all, &path, up), cx);
            }
            SidebarCommand::Remove => {
                let Some(Row(_, path)) = self.picked.only().cloned() else { return };
                let edit = Edit::new(move |value| {
                    let entries = value.as_array().into_iter().flatten();
                    entries.filter(|its| path_of(its) != Some(path.as_str())).cloned().collect()
                });
                cx.send(&self.store, StoreCommand::Edit(FAVORITES, edit));
            }
            SidebarCommand::Join(join) => self.join(join, cx),
            SidebarCommand::Pick(change) => self.picked.apply(change),
        }
    }
}
