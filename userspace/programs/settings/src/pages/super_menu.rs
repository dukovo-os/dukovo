// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu: what it shows, its power button, and the places on its
//! left, which are a list of the page's own.

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;
use file_kit::places::Places as Folders;
use serde_json::Value;
use settings_file::desktop::{PLACES_MOST, Places, SYSTEM_PLACES};

use super::wallpaper::path_of;
use super::{Group, Page};
use crate::ai::Ai;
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
/// And what takes a folder out of it.
const REMOVE: &[&str] = &["Delete"];

pub(super) const PAGE: Page = Page {
    id: "super-menu",
    group: Group::Personalize,
    title: || t!("super-menu"),
    words: || t!("super-menu-words"),
    rows,
    pins: &[Desktop("super_menu.pinned")],
    stays,
    ..Page::PLAIN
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
        .label(t!("show"))
        .ai(Ai::Change),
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
        )
        .ai(Ai::Change),
        heading(t!("places")),
        note(t!("places-note")),
        own("places", [PLACES], List::new)
            .words(t!("places"))
            .words(t!("places-words"))
            .ai(Ai::Read),
    ]
}

/// The places as built with the folders that the person added, which are
/// theirs as the pins are, so putting the page back leaves them. The person's
/// value is laid whole over the system's, so it starts from the system's.
fn stays(key: Key, built: &Value, value: &Value, _plugged: Option<&[String]>) -> Option<Value> {
    let words = |list: &Value| list.get("added").and_then(Value::as_array).cloned();
    let mut folders = (key == PLACES).then(|| words(value)).flatten()?;
    folders.retain(|place| place.as_str().is_some_and(|place| place.starts_with('/')));
    if folders.is_empty() {
        return None;
    }
    let mut places = built.clone();
    let mut added = words(built).unwrap_or_default();
    folders.retain(|folder| !added.contains(folder));
    added.append(&mut folders);
    places["added"] = added.into();
    Some(places)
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
pub(super) fn moved(all: Vec<String>, moved: &str, before: Option<&str>) -> Vec<String> {
    let mut order: Vec<String> = all.into_iter().filter(|place| place != moved).collect();
    let at = before.and_then(|before| order.iter().position(|place| place == before));
    order.insert(at.unwrap_or(order.len()), moved.to_owned());
    order
}

/// The order of `all` with `moved` a step nearer the first, or the last.
pub(super) fn stepped(mut all: Vec<String>, moved: &str, up: bool) -> Vec<String> {
    let at = all.iter().position(|place| place == moved);
    let to = at.and_then(|at| if up { at.checked_sub(1) } else { Some(at + 1) });
    if let (Some(at), Some(to)) = (at, to.filter(|to| *to < all.len())) {
        all.swap(at, to);
    }
    all
}

/// Whether the person added `place`, which is a folder then.
fn is_added(place: &str) -> bool {
    place.starts_with('/')
}

/// Has the folder `path` be among `places`: as the system's place that it
/// is, if it is one of `folders`, and else as itself.
fn add(places: &mut Places, path: &str, folders: &Folders) {
    let is_its = |(word, _): &&(&str, bool)| folders.of_word(word).as_deref() == Some(path);
    match SYSTEM_PLACES.iter().find(is_its) {
        Some((word, built)) => places.show(word, *built, true),
        None => places.show(path, false, true),
    }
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
    /// Ask for a folder to add.
    Ask,
    /// This folder was chosen, or none.
    Add(Option<FileRef>),
    /// The folder that is picked goes out of the list.
    Remove,
    /// The person went to another row.
    Pick(SelectionChange<String>),
}

impl Commands for ListCommand {
    fn id(&self) -> &'static str {
        match self {
            ListCommand::Show(..) => "places.show",
            ListCommand::Turn(_) => "places.turn",
            ListCommand::Move(..) => "places.move",
            ListCommand::Up => "places.up",
            ListCommand::Down => "places.down",
            ListCommand::Ask => "places.ask",
            ListCommand::Add(_) => "places.add",
            ListCommand::Remove => "places.remove",
            ListCommand::Pick(_) => "places.pick",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ListCommand::Pick(_) | ListCommand::Add(_) => Attributes::new().internal(),
            // What dragging a place does, for who does not drag.
            ListCommand::Up => Attributes::new().standard("file.move-to").shortcuts(UP),
            ListCommand::Down => Attributes::new().standard("file.move-to").shortcuts(DOWN),
            ListCommand::Remove => Attributes::new().shortcuts(REMOVE),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            // The place's name stands after its icon, not at the box.
            ListCommand::Show(..) => Some(Text::verbatim("")),
            ListCommand::Up => Some(t!("place-up")),
            ListCommand::Down => Some(t!("place-down")),
            ListCommand::Ask => Some(t!("place-add")),
            ListCommand::Remove => Some(t!("place-remove")),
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

/// What `place` is called, and its icon, for the person whose folders are
/// `folders`.
fn face(place: &str, folders: &Folders) -> (Text, &'static str) {
    match place {
        "computer" => (file_kit::places::computer(), "computer"),
        "settings" => (t!("place-settings"), "preferences-system"),
        "help" => (t!("place-help"), "help-browser"),
        "run" => (t!("place-run"), "utilities-terminal"),
        _ => {
            let path = folders.of_word(place).unwrap_or_else(|| place.to_owned());
            (folders.words_in_list(&path), folders.icon(&path))
        }
    }
}

impl List {
    fn new(store: Shared<Store>) -> List {
        List { store, picked: Selection::default() }
    }

    fn places(&self) -> Vec<(String, bool)> {
        self.store.get().desktop().super_menu.places.all(&SYSTEM_PLACES)
    }

    fn folders(&self) -> Folders {
        // A home is called as its account is, which is always text.
        Folders::new(self.store.get().home().to_string_lossy())
    }

    fn row(&self, (place, shown): &(String, bool)) -> Element<ListCommand> {
        let (name, picture) = face(place, &self.folders());
        let its = place.clone();
        let tick = toggle(*shown, move |on| ListCommand::Show(its.clone(), on))
            .accessible_name(t!("place-show"));
        let words = text(name).single_line().width(Length::Fill);
        let own = is_added(place);
        let its = row![
            grip(),
            tick,
            decorative(picture),
            if *shown { words } else { words.opacity(0.65) },
            own.then(|| text(t!("place-own")).caption().single_line()),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::Fill);
        let side = || Element::empty().width(Length::Fixed(SIDE));
        let its = row![side(), its, side()].spacing(0.0).align(Align::Center);
        // A row is read as one, so its words say what its box shows, and the
        // words at its end.
        let said = match (*shown, own) {
            (true, false) => t!("place-shown"),
            (false, false) => t!("place-hidden"),
            (true, true) => t!("place-own-shown"),
            (false, true) => t!("place-own-hidden"),
        };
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
            is_added(&place).then(|| item(ListCommand::Remove)),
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
            .row_name(|list: &List, (place, _): &(String, bool)| face(place, &list.folders()).0)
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
            .offer(ListCommand::Remove)
            .height(Length::Fixed(ROW * count as f64));
        let places = Ground::Edge.under(places).max_width(LIST);
        col![places, button(ListCommand::Ask)].spacing(10.0).align(Align::Start)
    }

    fn command_state(&self, command: &ListCommand) -> CommandState {
        let store = self.store.get();
        if store.is_fixed(PLACES) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        match command {
            ListCommand::Up | ListCommand::Down if self.picked.only().is_none() => {
                CommandState::unavailable(t!("place-none"))
            }
            ListCommand::Remove if !self.picked.only().is_some_and(|its| is_added(its)) => {
                CommandState::unavailable(t!("place-none-own"))
            }
            ListCommand::Ask if store.desktop().super_menu.places.added.len() >= PLACES_MOST => {
                CommandState::unavailable(t!("places-full", most = PLACES_MOST))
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
            ListCommand::Ask => {
                let request = FolderRequest::new().title(t!("place-add-title"));
                cx.choose_folder(request, ListCommand::Add);
            }
            ListCommand::Add(Some(folder)) => match path_of(&folder) {
                Some(path) => {
                    let folders = self.folders();
                    self.does(move |places| add(places, &path, &folders), cx);
                }
                None => {
                    cx.show_note(t!("folder-unnamed"));
                }
            },
            ListCommand::Add(None) => {}
            ListCommand::Remove => {
                let Some(place) = self.picked.only().cloned() else { return };
                self.does(move |places| places.remove(&place), cx);
            }
            ListCommand::Pick(change) => self.picked.apply(change),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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
        let built = json!({ "order": [], "hidden": ["help"], "added": ["run"] });
        let kept = json!({ "order": [], "hidden": ["help"], "added": ["run", "/data"] });
        assert_eq!(stays(PLACES, &built, &value, None), Some(kept));
        let none = json!({ "added": ["run"], "hidden": ["help"] });
        assert_eq!(stays(PLACES, &built, &none, None), None);
        assert_eq!(stays(Desktop("super_menu.show_all"), &built, &json!(false), None), None);
    }
}
