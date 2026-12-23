// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu: what it shows, its power button, and the places on its
//! left, which are a list of the page's own.

use std::path::Path;

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;
use serde_json::{Value, json};
use settings_file::desktop::{PLACES_MOST, Places, SYSTEM_PLACES};

use super::{Group, Page};
use crate::change::Edit;
use crate::key::Key::{self, Desktop};
use crate::look::{Ground, grip};
use crate::rows::{Row, choice, heading, note, own, ticks};
use crate::store::{Store, StoreCommand};

const PLACES: Key = Desktop("super_menu.places");

/// How wide the list of the places is at the most, and how high a row.
const LIST: f64 = 560.0;
const ROW: f64 = 27.0;
/// What is left free at both ends of a row.
const SIDE: f64 = 10.0;

/// What the list itself moves the picked place by.
const UP: &[&str] = &["Alt+Up"];
const DOWN: &[&str] = &["Alt+Down"];

pub(super) const PAGE: Page = Page {
    id: "super-menu",
    group: Group::Personalize,
    title: || t!("super-menu"),
    words: || t!("super-menu-words"),
    rows,
    pins: &[Desktop("super_menu.pinned")],
    stays,
};

fn rows() -> Vec<Row> {
    vec![
        heading(t!("layout")),
        ticks([
            (Desktop("super_menu.show_pinned"), t!("show-pinned")),
            (Desktop("super_menu.show_recent"), t!("show-recent")),
            (Desktop("super_menu.show_all"), t!("show-all")),
            (Desktop("super_menu.show_person"), t!("show-person")),
        ])
        .label(t!("show")),
        choice(
            Desktop("super_menu.power_button"),
            t!("power-button"),
            [
                ("shut-down", t!("power-shut-down")),
                ("restart", t!("power-restart")),
                ("sleep", t!("power-sleep")),
                ("sign-out", t!("power-sign-out")),
                ("lock", t!("power-lock")),
            ],
        ),
        heading(t!("places")),
        note(t!("places-note")),
        own("places", [PLACES], List::new).words(t!("places")).words(t!("places-words")),
    ]
}

/// The folders that the person added, which putting the page back leaves in
/// the list, where the system has them: last.
fn stays(key: Key, value: &Value) -> Option<Value> {
    let words = |list: &str| value.get(list).and_then(Value::as_array).cloned();
    let mut added = (key == PLACES).then(|| words("added")).flatten()?;
    added.retain(|place| place.as_str().is_some_and(|place| place.starts_with('/')));
    (!added.is_empty()).then(|| json!({ "added": added }))
}

/// Whether `place` shows as built, of the system's.
fn is_built(place: &str) -> bool {
    SYSTEM_PLACES.iter().any(|(its, built)| *its == place && *built)
}

/// The places that `value`, the key's own, has: read as the file is.
fn places_of(value: &Value) -> Places {
    let words = |list: &str| {
        let list = value.get(list).and_then(Value::as_array);
        let words = list.into_iter().flatten().filter_map(Value::as_str);
        words.map(str::to_owned).collect()
    };
    Places { order: words("order"), hidden: words("hidden"), added: words("added") }
}

/// The edit that does `change` to the places that the file has by then.
fn edit(change: impl Fn(&mut Places) + Send + Sync + 'static) -> StoreCommand {
    StoreCommand::Edit(
        PLACES,
        Edit::new(move |value| {
            let mut places = places_of(&value);
            change(&mut places);
            places.value()
        }),
    )
}

/// The order of `all` with `moved` before the place `before`, or last.
fn moved(all: Vec<String>, moved: &str, before: Option<&str>) -> Vec<String> {
    let mut order: Vec<String> = all.into_iter().filter(|place| place != moved).collect();
    let at = before.and_then(|before| order.iter().position(|place| place == before));
    order.insert(at.unwrap_or(order.len()), moved.to_owned());
    order
}

/// The order of `all` with `moved` a step nearer the first, or the last.
fn stepped(mut all: Vec<String>, moved: &str, up: bool) -> Vec<String> {
    let at = all.iter().position(|place| place == moved);
    let to = at.and_then(|at| if up { at.checked_sub(1) } else { Some(at + 1) });
    if let (Some(at), Some(to)) = (at, to.filter(|to| *to < all.len())) {
        all.swap(at, to);
    }
    all
}

/// What is done with the list.
#[derive(Clone, Debug, PartialEq)]
enum ListCommand {
    /// The place shows or does not.
    Show(String, bool),
    /// The place shows if it did not, and does not if it did.
    Turn(String),
    /// The place goes before another, or last.
    Move(String, Option<String>),
    /// The place that is picked goes before the one above it.
    Up,
    /// The place that is picked goes after the one below it.
    Down,
    /// The person went to another row.
    Pick(SelectionChange<String>),
    /// The folder is taken out.
    Remove(String),
    /// Asks for a folder.
    Add,
    /// The folder that was chosen, if one was.
    Added(Option<FileRef>),
}

impl Commands for ListCommand {
    fn id(&self) -> &'static str {
        match self {
            ListCommand::Show(..) => "places.show",
            ListCommand::Turn(_) => "places.turn",
            ListCommand::Move(..) => "places.move",
            ListCommand::Up => "places.up",
            ListCommand::Down => "places.down",
            ListCommand::Pick(_) => "places.pick",
            ListCommand::Remove(_) => "places.remove",
            ListCommand::Add => "places.add",
            ListCommand::Added(_) => "places.added",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ListCommand::Pick(_) | ListCommand::Added(_) => Attributes::new().internal(),
            // What dragging a place does, for who does not drag.
            ListCommand::Up => Attributes::new().standard("file.move-to").shortcuts(UP),
            ListCommand::Down => Attributes::new().standard("file.move-to").shortcuts(DOWN),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            // The place's name stands after its icon, not at the box.
            ListCommand::Show(..) => Some(Text::verbatim("")),
            ListCommand::Up => Some(t!("place-up")),
            ListCommand::Down => Some(t!("place-down")),
            ListCommand::Remove(_) => Some(t!("place-remove")),
            ListCommand::Add => Some(t!("add-folder")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for ListCommand {
    fn with_value(self, value: bool) -> ListCommand {
        match self {
            ListCommand::Show(place, _) => ListCommand::Show(place, value),
            other => other,
        }
    }
}

/// The list of the places, each with a box to tick, in the order that the
/// person drags them into.
struct List {
    store: Shared<Store>,
    picked: Selection<String>,
}

/// What a place is called, and its icon.
fn face(place: &str) -> (Text, &'static str) {
    match place {
        "settings" => (t!("place-settings"), "preferences-system"),
        "help" => (t!("place-help"), "help-browser"),
        "run" => (t!("place-run"), "utilities-terminal"),
        folder => {
            let name = Path::new(folder).file_name().map(|name| name.to_string_lossy());
            (Text::data(&name.unwrap_or(folder.into())), "folder")
        }
    }
}

fn is_folder(place: &str) -> bool {
    place.starts_with('/')
}

impl List {
    fn new(store: Shared<Store>) -> List {
        List { store, picked: Selection::default() }
    }

    fn places(&self) -> Vec<(String, bool)> {
        self.store.get().desktop().super_menu.places.all(&SYSTEM_PLACES)
    }

    fn row(_: &List, (place, shown): &(String, bool)) -> Element<ListCommand> {
        let (name, picture) = face(place);
        let its = place.clone();
        let tick = toggle(*shown, move |on| ListCommand::Show(its.clone(), on))
            .accessible_name(t!("place-show"));
        let words = text(name).single_line().width(Length::Fill);
        let its = row![
            grip(),
            tick,
            decorative(picture),
            if *shown { words } else { words.opacity(0.65) },
            is_folder(place).then(|| text(t!("added-by-you")).caption()),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::Fill);
        let side = || Element::empty().width(Length::Fixed(SIDE));
        let its = row![side(), its, side()].spacing(0.0).align(Align::Center);
        // A row is read as one, so its words say what its box shows.
        let said = if *shown { t!("place-shown") } else { t!("place-hidden") };
        Ground::Line.under(its.min_height(ROW)).description(said)
    }

    fn menu(&self) -> ContextMenu<ListCommand> {
        let Some(place) = self.picked.only().cloned() else { return context_menu![] };
        let places = self.places();
        let is = |other: Option<&(String, bool)>| other.is_some_and(|(its, _)| *its == place);
        let (first, last) = (is(places.first()), is(places.last()));
        context_menu![
            (!first).then(|| item(ListCommand::Up)),
            (!last).then(|| item(ListCommand::Down)),
            is_folder(&place).then(|| item(ListCommand::Remove(place))),
        ]
    }

    fn does(&self, change: impl Fn(&mut Places) + Send + Sync + 'static, cx: &mut Cx<List>) {
        cx.send(&self.store, edit(change));
    }

    /// Has the places be in the order that `order` makes of theirs.
    fn orders(
        &self,
        order: impl Fn(Vec<String>) -> Vec<String> + Send + Sync + 'static,
        cx: &mut Cx<List>,
    ) {
        let change = move |places: &mut Places| {
            let all = places.all(&SYSTEM_PLACES).into_iter().map(|(its, _)| its);
            places.order = order(all.collect());
        };
        self.does(change, cx);
    }

    /// Adds the folder that was chosen, as the last place.
    fn add(&self, folder: &FileRef, cx: &mut Cx<List>) {
        // The menu goes to a folder by its whole path from the root.
        let Some(path) = FileRef::at("/").path_of(folder) else {
            cx.show_note(t!("folder-unnamed"));
            return;
        };
        let place = format!("/{path}");
        self.does(move |places| places.show(&place, false, true), cx);
    }
}

/// The place that a row goes before, by where it is put; none for the end.
fn before(to: Place<String>) -> Option<String> {
    match to {
        Place::Before(place) | Place::On(place) => Some(place),
        Place::EndOf(()) | Place::End => None,
    }
}

impl Component for List {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let count = self.places().len();
        let places = list(Self::places, Self::row)
            .key_by(|(place, _): &(String, bool)| place.clone())
            .row_name(|_: &List, (place, _): &(String, bool)| face(place).0)
            .selection(&self.picked, ListCommand::Pick)
            .single()
            .on_activate(ListCommand::Turn)
            .reorder(|moved: Move<String>| {
                let place = moved.keys.iter().next().cloned().unwrap_or_default();
                ListCommand::Move(place, before(moved.to))
            })
            .drag(|_: &List, places: &Keys<String>| {
                DragData::own(places.iter().next().cloned().unwrap_or_default())
                    .operations(&[DropOperation::Move])
            })
            .drop(&[DataKind::own::<String>()], |dropped: DropData| {
                let place = dropped.own::<String>().unwrap_or_default();
                ListCommand::Move(place, before(dropped.place()))
            })
            .accessible_name(t!("places"))
            .context_menu(Self::menu)
            .offer(ListCommand::Up)
            .offer(ListCommand::Down)
            .height(Length::Fixed(ROW * count as f64));
        let places = Ground::Edge.under(places).max_width(LIST);
        col![places, row![button(ListCommand::Add)]].spacing(12.0)
    }

    fn command_state(&self, command: &ListCommand) -> CommandState {
        let store = self.store.get();
        if store.is_fixed(PLACES) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        let added = store.desktop().super_menu.places.added.len();
        match command {
            // What is past the most would be passed over as the file is read.
            ListCommand::Add if added >= PLACES_MOST => {
                CommandState::unavailable(t!("places-full", most = PLACES_MOST))
            }
            ListCommand::Up | ListCommand::Down if self.picked.only().is_none() => {
                CommandState::unavailable(t!("place-none"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ListCommand, cx: &mut Cx<List>) {
        match command {
            ListCommand::Show(place, shown) => {
                let built = is_built(&place);
                self.does(move |places| places.show(&place, built, shown), cx);
            }
            ListCommand::Turn(place) => {
                let shown = self.places().iter().any(|(its, shown)| *its == place && *shown);
                let built = is_built(&place);
                self.does(move |places| places.show(&place, built, !shown), cx);
            }
            ListCommand::Move(place, before) => {
                self.orders(move |all| moved(all, &place, before.as_deref()), cx);
            }
            ListCommand::Up | ListCommand::Down => {
                let Some(place) = self.picked.only().cloned() else { return };
                let up = command == ListCommand::Up;
                self.orders(move |all| stepped(all, &place, up), cx);
            }
            ListCommand::Pick(change) => self.picked.apply(change),
            ListCommand::Remove(place) => self.does(move |places| places.remove(&place), cx),
            ListCommand::Add => {
                let request = FolderRequest::new().title(t!("add-folder-title"));
                cx.choose_folder(request, ListCommand::Added);
            }
            ListCommand::Added(Some(folder)) => self.add(&folder, cx),
            ListCommand::Added(None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_before_another_or_last() {
        let all = || ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(moved(all(), "c", Some("a")), ["c", "a", "b"]);
        assert_eq!(moved(all(), "a", Some("c")), ["b", "a", "c"]);
        assert_eq!(moved(all(), "a", None), ["b", "c", "a"]);
        assert_eq!(moved(all(), "b", Some("b")), ["a", "c", "b"]);
    }

    #[test]
    fn a_place_steps_up_and_down_and_stays_at_the_ends() {
        let all = || ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(stepped(all(), "b", true), ["b", "a", "c"]);
        assert_eq!(stepped(all(), "b", false), ["a", "c", "b"]);
        assert_eq!(stepped(all(), "a", true), all());
        assert_eq!(stepped(all(), "c", false), all());
        assert_eq!(stepped(all(), "gone", false), all());
    }

    #[test]
    fn putting_the_page_back_leaves_the_folders_that_the_person_added() {
        let value = json!({ "order": ["/data", "help"], "added": ["run", "/data"] });
        assert_eq!(stays(PLACES, &value), Some(json!({ "added": ["/data"] })));
        assert_eq!(stays(PLACES, &json!({ "added": ["run"], "hidden": ["help"] })), None);
        assert_eq!(stays(Desktop("super_menu.show_all"), &json!(false)), None);
    }
}
