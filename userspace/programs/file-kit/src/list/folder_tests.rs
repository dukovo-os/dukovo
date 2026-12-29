// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a folder as a window has them, by news that no thread told.

use std::cell::RefCell;
use std::sync::Arc;

use dukui::testing::{TestApp, run};
use dukui::time::{Date, Time};
use dukui::{Attributes, Commands, Component, Cx, Element, Keys};

use super::news::{Change, News, Told};
use super::{AT_ONCE, Count, Folder, Heard, Inside, Item, Only, Phase, Setup, What};
use crate::language::Language;
use crate::names::Name;
use crate::order::{Column, Group, Groups, Order};
use crate::scratch::{facts, item, said};

thread_local! {
    /// The rows the window drew last.
    static DRAWN: RefCell<Keys<Name>> = RefCell::new(Keys::default());
}

/// A window with a folder.
struct Window {
    folder: Folder,
    heard: Heard,
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Hear(News),
    TakeOut(Vec<Name>),
    Sort(Order),
    ShowHidden(bool),
    ShowOnly(Only),
    /// A day begins.
    Day(Date),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        "window.command"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Window {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        DRAWN.replace(self.folder.keys());
        Element::empty()
    }

    fn run(&mut self, command: Command, cx: &mut Cx<Window>) {
        self.heard = match command {
            Command::Hear(news) => self.folder.hear(news, cx),
            Command::TakeOut(keys) => self.folder.take_out(&keys, cx),
            Command::ShowHidden(show) => self.folder.show_hidden(show, cx),
            Command::ShowOnly(only) => self.folder.show_only(only, cx),
            Command::Sort(order) => {
                self.folder.set_order(order, cx);
                Heard::default()
            }
            Command::Day(day) => {
                self.folder.new_day(day.at(Time::new(8, 0)), cx);
                Heard::default()
            }
        };
    }
}

fn today() -> Date {
    "2026-12-23".parse().unwrap()
}

impl Window {
    fn sorted(order: Order) -> Window {
        let language = Language::new("en-US");
        let now = today().at(Time::new(12, 0));
        let setup = Setup { order, hidden: false, only: Only::All, sizes: false, language, now };
        Window { folder: Folder::new("/users/dana", setup), heard: Heard::default() }
    }

    fn with(items: impl IntoIterator<Item = Item>) -> Window {
        let mut window = Window::sorted(Order::default());
        window.here(items);
        window
    }

    /// The thread tells of `items`, which it just looked at.
    fn here(&mut self, items: impl IntoIterator<Item = Item>) {
        let turn = self.folder.line.turn();
        self.here_since(turn, items);
    }

    fn here_since(&mut self, turn: u64, items: impl IntoIterator<Item = Item>) {
        let changes = items.into_iter().map(|item| Change::Here(Arc::new(item))).collect();
        self.tell(Told::Rows { turn, changes });
    }

    fn gone(&mut self, names: &[&str]) {
        let changes = names.iter().map(|name| Change::Gone((*name).into())).collect();
        self.tell(Told::Rows { turn: self.folder.line.turn(), changes });
    }

    fn tell(&mut self, told: Told) {
        self.run(Command::Hear(News(Arc::new(told))));
    }

    fn run(&mut self, command: Command) {
        let _ = run(self, command);
    }

    fn rows(&self) -> Vec<String> {
        self.folder.keys().iter().map(ToString::to_string).collect()
    }
}

fn names(names: &[&str]) -> Vec<Name> {
    names.iter().map(|name| (*name).into()).collect()
}

fn file(name: &str) -> Item {
    item(name, What::File)
}

fn folder(name: &str) -> Item {
    item(name, What::Folder)
}

#[test]
fn rows_stand_in_order_and_a_change_moves_the_ones_it_is_about() {
    let mut window =
        Window::with([file("Page 10"), file("page 2"), folder("zoo"), file("éclair"), file("Egg")]);
    assert_eq!(window.rows(), ["zoo", "éclair", "Egg", "page 2", "Page 10"]);
    window.gone(&["Egg"]);
    assert_eq!(window.heard.gone, names(&["Egg"]), "it is taken out of what is chosen");
    window.here([file("Fig")]);
    assert_eq!(window.rows(), ["zoo", "éclair", "Fig", "page 2", "Page 10"]);
    window.gone(&["nothing"]);
    assert_eq!(window.heard, Heard::default());
}

#[test]
fn facts_move_a_row_only_where_the_order_goes_by_them() {
    let mut window = Window::with([file("a"), file("b"), file("c")]);
    window.run(Command::Sort(Order::default().sorted_by(Column::Size)));
    assert_eq!(window.rows(), ["a", "b", "c"], "nothing is known yet");
    window.here([file("b").with_facts(facts(5, 0)), file("c").with_facts(facts(9, 0))]);
    assert_eq!(window.rows(), ["c", "b", "a"], "the largest first, the unknown last");
    let up = Order { down: false, ..window.folder.order() };
    window.run(Command::Sort(up));
    assert_eq!(window.rows(), ["b", "c", "a"], "the unknown stay last");
}

#[test]
fn a_row_that_was_taken_out_does_not_come_back_from_an_older_look() {
    let mut window = Window::with([file("a"), file("b"), file("c")]);
    let before = window.folder.line.turn();
    window.run(Command::TakeOut(names(&["b", "c", "not there"])));
    assert_eq!(window.heard.gone, names(&["b", "c"]));
    assert_eq!(window.rows(), ["a"]);
    // The thread had looked at them a moment before they went.
    window.here_since(before, [file("b"), file("c"), file("d")]);
    assert_eq!(window.rows(), ["a", "d"]);
    // One is put back, and seen by a look that began after.
    window.here([file("b")]);
    assert_eq!(window.rows(), ["a", "b", "d"]);
    // It may go again at once, as with Undo and Redo.
    window.run(Command::TakeOut(names(&["b"])));
    assert_eq!(window.rows(), ["a", "d"]);
}

#[test]
fn a_row_that_is_deleted_for_good_stays_until_it_is_gone_or_the_job_ends() {
    let mut window = Window::with([folder("large"), folder("small"), file("other")]);
    let both = names(&["large", "small", "not there"]);
    window.folder.begin_deleting(None, both.clone());
    assert!(window.folder.is_deleting("large"));
    assert_eq!(window.folder.deleted_by("large"), None, "docd gave no number yet");
    window.folder.begin_deleting(Some(7), both);
    assert_eq!(window.folder.deleted_by("large"), Some(7));
    assert!(!window.folder.is_deleting("other") && !window.folder.is_deleting("not there"));
    window.gone(&["small"]);
    assert_eq!(window.rows(), ["large", "other"], "it stands where it stood");
    assert!(!window.folder.is_deleting("small"));
    window.folder.end_deleting(8);
    assert!(window.folder.is_deleting("large"), "another job ended");
    window.folder.end_deleting(7);
    assert!(!window.folder.is_deleting("large"), "it was stopped: a row like the others");
}

#[test]
fn what_docd_made_is_told_once_all_of_it_is_there() {
    let mut window = Window::with([file("a")]);
    assert_eq!(window.folder.expect(names(&["a"])).arrived, Some(names(&["a"])));
    assert_eq!(window.folder.expect(names(&["b", "c"])).arrived, None);
    window.here([file("b")]);
    assert_eq!(window.heard.arrived, None);
    window.here([file("c")]);
    assert_eq!(window.heard.arrived, Some(names(&["b", "c"])));
    window.here([file("c").with_facts(facts(1, 0))]);
    assert_eq!(window.heard.arrived, None, "it is told once");
}

#[test]
fn a_chooser_s_folder_has_the_folders_and_the_files_with_an_ending() {
    let mut window =
        Window::with([file("duke.JPG"), file("jpg"), file("list.txt"), folder("2025")]);
    window.run(Command::ShowOnly(Only::Endings(["jpg".to_owned()].into())));
    assert_eq!(window.rows(), ["2025", "duke.JPG"]);
    assert_eq!(window.heard.gone.len(), 2);
    window.here([file("coast.jpg"), file("notes.txt")]);
    assert_eq!(window.rows(), ["2025", "coast.jpg", "duke.JPG"]);
    window.run(Command::ShowOnly(Only::Folders));
    assert_eq!(window.rows(), ["2025"]);
    window.run(Command::ShowOnly(Only::All));
    assert_eq!(window.rows().len(), 6);
}

#[test]
fn hidden_rows_are_counted_and_shown_when_asked_for() {
    let mut window = Window::with([
        file(".profile").with_facts(facts(10, 0)),
        file("a").with_facts(facts(1, 0)),
        folder(".config"),
    ]);
    assert_eq!(window.rows(), ["a"]);
    let count = |bytes, files, folders, whole| Count { folders, files, bytes, whole };
    assert_eq!(window.folder.count(), count(1, 1, 0, true));
    assert_eq!(window.folder.hidden_count(), 2);
    window.run(Command::ShowHidden(true));
    assert_eq!(window.rows(), [".config", ".profile", "a"]);
    assert_eq!(window.folder.count(), count(11, 2, 1, false), "the folder was not counted");
    assert_eq!(window.folder.hidden_count(), 0);
    window.run(Command::ShowHidden(false));
    assert_eq!(window.rows(), ["a"]);
    let mut gone = window.heard.gone.clone();
    gone.sort();
    assert_eq!(gone, names(&[".config", ".profile"]));
    // A `.hidden` file that lists a row hides it.
    window.here([Item { hidden: true, ..file("a") }]);
    assert_eq!(window.rows(), [""; 0]);
    assert_eq!(window.folder.count(), count(0, 0, 0, true));
}

#[test]
fn what_folders_hold_is_counted_in_and_outlives_a_change_of_the_row() {
    let mut window = Window::with([folder("a"), folder("b")]);
    window.run(Command::Sort(Order::default().sorted_by(Column::Size)));
    let inside = |bytes, whole| Inside { bytes, files: 1, whole, ..Inside::default() };
    window.tell(Told::Inside(vec![("a".into(), inside(5, true)), ("b".into(), inside(3, false))]));
    assert_eq!(window.rows(), ["a", "b"]);
    window
        .tell(Told::Inside(vec![("b".into(), inside(8, true)), ("gone".into(), inside(1, true))]));
    assert_eq!(window.rows(), ["b", "a"]);
    assert_eq!(window.folder.count(), Count { folders: 2, files: 0, bytes: 13, whole: true });
    window.here([folder("a").with_facts(facts(0, 3))]);
    assert_eq!(window.folder.get("a").unwrap().size(), Some(5));
    let keys = names(&["a"]);
    assert_eq!(window.folder.count_of(&keys).bytes, 5);
}

#[test]
fn groups_by_day_move_on_with_the_day() {
    let order = Order { groups: Groups::Day, ..Order::default() };
    let mut window = Window::sorted(order.sorted_by(Column::Changed));
    let noon = |day: &str| {
        let at = day.parse::<Date>().unwrap().at(Time::new(12, 0));
        crate::names::moment(at).0
    };
    let on = |name, day| file(name).with_facts(facts(1, noon(day)));
    window.here([on("new", "2026-12-23"), on("old", "2026-12-22"), on("older", "2026-11-05")]);
    assert_eq!(window.rows(), ["new", "old", "older"]);
    let headings = |window: &Window| {
        let groups = window.folder.groups().iter();
        groups.map(|(group, rows)| (said(&group.words()), *rows)).collect::<Vec<_>>()
    };
    let expected = |words: [&str; 3]| words.map(|words| (words.to_owned(), 1)).to_vec();
    assert_eq!(headings(&window), expected(["Today", "Yesterday", "November 2026"]));
    window.run(Command::Day(today().plus_days(1)));
    assert_eq!(headings(&window), expected(["Yesterday", "Tuesday", "November 2026"]));
}

#[test]
fn a_list_without_groups_is_one_group() {
    let window = Window::with([file("a"), folder("b")]);
    assert_eq!(window.folder.groups(), [(Group::All, 2)]);
}

#[test]
fn rows_are_chosen_by_a_pattern_and_by_their_kind_in_order() {
    let window = Window::with([file("b.jpg"), file("a.JPG"), file("c.txt"), file(".d.jpg")]);
    assert_eq!(window.folder.fitting("*.jpg"), names(&["a.JPG", "b.jpg"]), "no hidden one");
    assert_eq!(window.folder.of_the_kind_of("b.jpg"), names(&["a.JPG", "b.jpg"]));
    assert_eq!(window.folder.of_the_kind_of("gone"), Vec::<Name>::new());
}

#[test]
fn a_thread_that_took_over_has_the_rows_leave_that_it_did_not_meet() {
    let mut window = Window::with([file("a"), file("b"), file("c")]);
    window.tell(Told::Only([Name::from("b")].into()));
    assert_eq!(window.rows(), ["b"]);
    assert_eq!(window.heard.gone.len(), 2);
}

#[test]
fn a_large_folder_is_sorted_beside_the_window() {
    let count = AT_ONCE * 3;
    let mut app = TestApp::showing(Window::sorted(Order::default()));
    app.settle();
    let changes = (0..count).rev().map(|n| Change::Here(Arc::new(file(&format!("File {n}")))));
    let told = Told::Rows { turn: 0, changes: changes.collect() };
    app.run(Command::Hear(News(Arc::new(told))));
    app.settle();
    let drawn = DRAWN.with_borrow(Keys::clone);
    assert_eq!(drawn.len(), count);
    let expected = (0..count).map(|n| format!("File {n}"));
    assert!(drawn.iter().map(ToString::to_string).eq(expected));
}

#[test]
fn a_large_folder_that_is_being_sorted_another_way_takes_changes() {
    let count = AT_ONCE * 3;
    let mut app = TestApp::showing(Window::sorted(Order::default()));
    app.settle();
    let numbered = |n| Arc::new(file(&format!("File {n}")));
    let changes = (0..count).map(|n| Change::Here(numbered(n))).collect();
    app.run(Command::Hear(News(Arc::new(Told::Rows { turn: 0, changes }))));
    app.settle();

    // The order is made beside the window: what follows comes in meanwhile.
    app.run(Command::Sort(Order { down: true, ..Order::default() }));
    let written = (0..count).step_by(7).map(|n| {
        let facts = Some(Box::new(facts(n as u64, 5)));
        Change::Here(Arc::new(Item { facts, ..file(&format!("File {n}")) }))
    });
    let written = written.chain([Change::Here(numbered(count))]).collect();
    app.run(Command::Hear(News(Arc::new(Told::Rows { turn: 0, changes: written }))));
    let gone = (0..count).step_by(5).map(|n| format!("File {n}").as_str().into()).collect();
    app.run(Command::TakeOut(gone));
    app.settle();
    let drawn = DRAWN.with_borrow(Keys::clone);
    let expected = (0..=count).rev().filter(|n| *n == count || n % 5 != 0);
    assert!(drawn.iter().map(ToString::to_string).eq(expected.map(|n| format!("File {n}"))));
}

/// One that does not answer has no number of files and no room to tell.
#[test]
fn a_folder_that_was_never_read_has_no_rows_while_it_does_not_answer() {
    let mut window = Window::with([]);
    assert!(window.folder.has_rows(), "they are on their way");
    window.tell(Told::Phase(Phase::Waiting));
    assert!(!window.folder.has_rows());
    window.here([file("a")]);
    assert!(window.folder.has_rows(), "what was read before stays in sight");
    window.tell(Told::Phase(Phase::Gone));
    assert!(!window.folder.has_rows());
}
