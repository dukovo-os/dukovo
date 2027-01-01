// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree in a window, as the person uses it: the arrows and the keys that
//! expand and collapse, the loading and empty rows, selection through the
//! rows as shown, reordering by keys, and what the screen reader hears.

// A tree's functions are methods that take the component and a key by
// reference, which the small components of these tests use neither of.
#![allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]

use std::cell::{Cell, RefCell};

use super::super::{Move, Place, Selection, SelectionChange};
use super::{TreeChildren, tree};
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::testing::{Modifiers, TestApp};
use crate::{Attributes, Commands, Component, Cx, Keys, MarkKind, ScrollMark, Text, text};

thread_local! {
    /// How many times the files' `children` method answered.
    static ASKED: Cell<usize> = const { Cell::new(0) };
    /// What the files component held at its last view and run.
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

/// What the files component held, as a test reads it.
#[derive(Clone, Debug, Default)]
struct Held {
    selected: Vec<u32>,
    opened: Vec<u32>,
    loads: Vec<u32>,
    expanded: Vec<u32>,
    moved: Vec<Move<u32>>,
    walked: Vec<u32>,
}

fn held() -> Held {
    HELD.with_borrow(Held::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum File {
    Select(SelectionChange<u32>),
    Open(u32),
    Load(u32),
    Expanded(Keys<u32>),
    Moved(Move<u32>),
    Loaded,
    Reveal(u32),
    Walked(u32),
}

impl Commands for File {
    fn id(&self) -> &'static str {
        match self {
            File::Select(_) => "file.select",
            File::Open(_) => "file.open",
            File::Load(_) => "file.load",
            File::Expanded(_) => "file.expanded",
            File::Moved(_) => "file.moved",
            File::Loaded => "file.loaded",
            File::Reveal(_) => "file.reveal",
            File::Walked(_) => "file.walked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// The tree the tests show:
///
/// ```text
/// 1 Documents
///   2 Reports
///     4 Q1
///     5 Q2
///   3 Letters (empty)
/// 6 Music (loading until `Loaded`, then 8 Song A and 9 Song B)
/// 7 Readme
/// ```
struct Files {
    selection: Selection<u32>,
    expanded: Keys<u32>,
    loaded: bool,
    /// Whether the app keeps the expansion.
    keeps: bool,
    /// Whether the rows can be reordered.
    reorders: bool,
    /// Whether the arrows select nothing (`.on_walk`).
    walks: bool,
    /// Whether `.row_name` names the rows, as their texts do otherwise.
    named: bool,
    /// What Letters says while nothing is in it.
    hint: Option<&'static str>,
    /// `.version`, which `Loaded` bumps.
    version: Option<u64>,
}

impl Files {
    fn new(keeps: bool) -> Files {
        HELD.with_borrow_mut(|held| *held = Held::default());
        ASKED.with(Cell::take);
        Files {
            selection: Selection::default(),
            expanded: Keys::new(),
            loaded: false,
            keeps,
            reorders: false,
            walks: false,
            named: true,
            hint: None,
            version: None,
        }
    }

    fn roots(&self) -> Keys<u32> {
        Keys::from([1, 6, 7])
    }

    fn children(&self, key: &u32) -> TreeChildren<u32> {
        ASKED.with(|asked| asked.set(asked.get() + 1));
        match key {
            1 => TreeChildren::Keys(Keys::from([2, 3])),
            2 => TreeChildren::Keys(Keys::from([4, 5])),
            3 => TreeChildren::Keys(Keys::new()),
            6 if self.loaded => TreeChildren::Keys(Keys::from([8, 9])),
            6 => TreeChildren::Loading,
            _ => TreeChildren::None,
        }
    }

    fn row(&self, key: &u32) -> Element<File> {
        text(name_of(*key)).into_element()
    }

    fn name(&self, key: &u32) -> String {
        name_of(*key)
    }
}

fn name_of(key: u32) -> String {
    match key {
        1 => "Documents",
        2 => "Reports",
        3 => "Letters",
        4 => "Q1",
        5 => "Q2",
        6 => "Music",
        7 => "Readme",
        8 => "Song A",
        9 => "Song B",
        _ => "Unknown",
    }
    .to_owned()
}

impl Component for Files {
    type Command = File;

    fn view(&self) -> Element<File> {
        HELD.with_borrow_mut(|held| {
            held.selected = self.selection.keys().to_vec();
            held.expanded = self.expanded.to_vec();
        });
        let mut files = tree(Files::roots, Files::children, Files::row)
            .selection(&self.selection, File::Select)
            .on_activate(File::Open)
            .on_expand(File::Load);
        if self.named {
            files = files.row_name(Files::name);
        }
        if let Some(hint) = self.hint {
            files = files.empty_item(move |_, key| (*key == 3).then(|| Text::verbatim(hint)));
        }
        if self.keeps {
            files = files.expanded(&self.expanded, File::Expanded);
        }
        if self.reorders {
            files = files.reorder(File::Moved);
        }
        if self.walks {
            files = files.on_walk(File::Walked);
        }
        if let Some(version) = self.version {
            files = files.version(version);
        }
        files.accessible_name(Text::verbatim("Files")).id("files")
    }

    fn run(&mut self, command: File, cx: &mut Cx<Files>) {
        match command {
            File::Select(change) => self.selection.apply(change),
            File::Open(key) => HELD.with_borrow_mut(|held| held.opened.push(key)),
            File::Load(key) => HELD.with_borrow_mut(|held| held.loads.push(key)),
            File::Expanded(keys) => self.expanded = keys,
            File::Moved(moved) => HELD.with_borrow_mut(|held| held.moved.push(moved)),
            File::Loaded => {
                self.loaded = true;
                self.version = self.version.map(|version| version + 1);
            }
            File::Reveal(key) => cx.reveal("files", key),
            File::Walked(key) => HELD.with_borrow_mut(|held| held.walked.push(key)),
        }
    }
}

fn showing(files: Files) -> TestApp {
    let mut app = TestApp::showing(files);
    app.resize(400, 300);
    app
}

/// A tree whose expansion the widget keeps.
fn kept_by_the_widget() -> TestApp {
    showing(Files::new(false))
}

/// A tree whose rows are named by what they show, the loading and empty
/// rows included.
fn named_by_what_it_shows() -> TestApp {
    let mut files = Files::new(false);
    files.named = false;
    showing(files)
}

/// A tree whose expansion the app keeps.
fn kept_by_the_app() -> TestApp {
    showing(Files::new(true))
}

fn selected() -> Vec<u32> {
    held().selected
}

/// The names of the tree's items in order, as the screen reader reaches
/// them.
fn shown(app: &mut TestApp) -> Vec<String> {
    app.find(Role::Tree, "Files").items()
}

#[test]
fn a_tree_shows_its_roots_and_hides_what_is_inside_its_folders() {
    let mut app = kept_by_the_widget();
    assert_eq!(shown(&mut app), ["Documents", "Music", "Readme"]);
}

#[test]
fn the_tree_is_a_tree_and_its_rows_are_tree_items() {
    let mut app = kept_by_the_widget();
    app.expect(Role::Tree, "Files");
    app.expect(Role::TreeItem, "Documents");
    app.expect_none(Role::ListItem, "Documents");
}

#[test]
fn right_expands_a_folder_and_left_collapses_it() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    assert_eq!(shown(&mut app), ["Documents", "Reports", "Letters", "Music", "Readme"]);
    assert!(app.find(Role::TreeItem, "Documents").is_expanded());
    app.press("Left");
    assert_eq!(shown(&mut app), ["Documents", "Music", "Readme"]);
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded());
}

#[test]
fn right_on_an_expanded_folder_goes_to_its_first_child_and_left_goes_to_the_parent() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.press("Right");
    assert_eq!(selected(), [2], "Right goes down to Reports, as an arrow selects it");
    app.press("Left");
    assert_eq!(selected(), [1], "Left on a folder that is closed goes up to its parent");
    app.press("Left");
    assert_eq!(selected(), [1], "a root has no parent to go to");
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded());
}

#[test]
fn right_on_a_leaf_does_nothing() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Readme");
    app.press("Right");
    assert_eq!(selected(), [7]);
    assert_eq!(shown(&mut app), ["Documents", "Music", "Readme"]);
}

#[test]
fn a_folder_keeps_the_expansion_of_the_folders_in_it_while_it_is_collapsed() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.press("Down");
    app.press("Right");
    assert_eq!(shown(&mut app), ["Documents", "Reports", "Q1", "Q2", "Letters", "Music", "Readme"]);
    app.click(Role::TreeItem, "Documents");
    app.press("Left");
    app.press("Right");
    app.expect(Role::TreeItem, "Q2");
}

#[test]
fn the_expansion_the_widget_keeps_survives_the_views_of_other_changes() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.run(File::Loaded);
    app.expect(Role::TreeItem, "Reports");
}

#[test]
fn an_arrow_press_expands_and_collapses_without_selecting() {
    let mut app = kept_by_the_widget();
    let row = app.find(Role::TreeItem, "Documents").place().expect("the row shows");
    let arrow = (f64::from(row[0]) + 8.0, f64::from(row[1] + row[3] / 2));
    app.tap_at(arrow);
    app.expect(Role::TreeItem, "Reports");
    assert!(held().selected.is_empty(), "the press is on the arrow and selects nothing");
    app.tap_at(arrow);
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
fn a_press_on_a_row_beside_its_arrow_selects_and_does_not_expand() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    assert_eq!(selected(), [1]);
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
fn a_nested_row_s_arrow_sits_one_level_in() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    let row = app.find(Role::TreeItem, "Reports").place().expect("the row shows");
    let beside_the_arrow_of_a_root = (f64::from(row[0]) + 8.0, f64::from(row[1] + row[3] / 2));
    app.tap_at(beside_the_arrow_of_a_root);
    app.expect_none(Role::TreeItem, "Q1");
    let arrow = (f64::from(row[0]) + super::row::INDENT + 8.0, f64::from(row[1] + row[3] / 2));
    app.tap_at(arrow);
    app.expect(Role::TreeItem, "Q1");
}

#[test]
fn star_expands_an_item_and_every_folder_below_it() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    assert_eq!(shown(&mut app), ["Documents", "Reports", "Q1", "Q2", "Letters", "Music", "Readme"]);
    assert_eq!(held().loads, Vec::<u32>::new(), "Music is not below Documents");
}

#[test]
fn star_on_a_leaf_does_nothing() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Readme");
    app.press("*");
    assert_eq!(shown(&mut app), ["Documents", "Music", "Readme"]);
}

#[test]
fn collapsing_a_folder_with_the_keyboard_moves_a_selection_inside_it_to_the_folder() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    app.click(Role::TreeItem, "Q1");
    app.click_with(Role::TreeItem, "Q2", Modifiers::CTRL);
    assert_eq!(selected(), [4, 5]);
    // Ctrl and an arrow move the keyboard without selecting.
    for _ in 0..3 {
        app.press("Ctrl+Up");
    }
    assert_eq!(selected(), [4, 5]);
    app.press("Left");
    assert_eq!(selected(), [1]);
    assert_eq!(shown(&mut app), ["Documents", "Music", "Readme"]);
}

#[test]
fn collapsing_a_folder_by_its_arrow_moves_a_selection_inside_it_to_the_folder() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    app.click(Role::TreeItem, "Q2");
    let row = app.find(Role::TreeItem, "Documents").place().expect("the row shows");
    app.tap_at((f64::from(row[0]) + 8.0, f64::from(row[1] + row[3] / 2)));
    assert_eq!(selected(), [1]);
    app.expect_none(Role::TreeItem, "Q2");
}

#[test]
fn collapsing_a_folder_keeps_the_selected_items_outside_it_selected() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.click(Role::TreeItem, "Readme");
    app.click_with(Role::TreeItem, "Reports", Modifiers::CTRL);
    assert_eq!(selected(), [2, 7]);
    let row = app.find(Role::TreeItem, "Documents").place().expect("the row shows");
    app.tap_at((f64::from(row[0]) + 8.0, f64::from(row[1] + row[3] / 2)));
    assert_eq!(selected(), [1, 7], "Documents takes the place of Reports alone");
}

#[test]
fn collapsing_a_folder_leaves_a_selection_outside_it_alone() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.click(Role::TreeItem, "Documents");
    app.click_with(Role::TreeItem, "Readme", Modifiers::CTRL);
    assert_eq!(selected(), [1, 7]);
    app.click_with(Role::TreeItem, "Documents", Modifiers::CTRL);
    assert_eq!(selected(), [7]);
    app.press("Left");
    assert_eq!(selected(), [7]);
    assert_eq!(shown(&mut app), ["Documents", "Music", "Readme"]);
}

#[test]
fn the_keyboard_stays_on_the_folder_that_collapses() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    app.click(Role::TreeItem, "Q1");
    let row = app.find(Role::TreeItem, "Documents").place().expect("the row shows");
    app.tap_at((f64::from(row[0]) + 8.0, f64::from(row[1] + row[3] / 2)));
    app.press("Down");
    assert_eq!(selected(), [6], "Down goes from Documents to Music");
}

#[test]
fn shift_extends_the_selection_through_the_rows_as_shown() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.click(Role::TreeItem, "Documents");
    app.click_with(Role::TreeItem, "Music", Modifiers::SHIFT);
    assert_eq!(selected(), [1, 2, 3, 6]);
}

#[test]
fn enter_and_a_double_click_activate_an_item() {
    let mut app = kept_by_the_widget();
    app.double_click(Role::TreeItem, "Readme");
    app.click(Role::TreeItem, "Music");
    app.press("Enter");
    assert_eq!(held().opened, [7, 6]);
}

#[test]
fn an_expanded_folder_with_no_children_shows_empty_under_it() {
    let mut app = named_by_what_it_shows();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    assert_eq!(app.find(Role::TreeItem, "Letters").description(), "Empty");
    app.expect(Role::TreeItem, "Reports");
}

#[test]
fn an_app_says_what_an_empty_folder_is_for() {
    let mut files = Files::new(false);
    files.named = false;
    files.hint = Some("Drop a letter here");
    let mut app = showing(files);
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    assert_eq!(app.find(Role::TreeItem, "Letters").description(), "Drop a letter here");
}

#[test]
fn a_folder_with_children_shows_no_empty_row() {
    let mut app = named_by_what_it_shows();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    assert_eq!(app.find(Role::TreeItem, "Documents").description(), "");
}

#[test]
fn an_expanded_item_that_is_loading_shows_a_busy_row_the_reader_reads_as_loading() {
    let mut app = named_by_what_it_shows();
    app.click(Role::TreeItem, "Music");
    app.press("Right");
    assert_eq!(app.find(Role::TreeItem, "Music").description(), "Loading");
    app.run(File::Loaded);
    assert_eq!(shown(&mut app), ["Documents", "Music", "Song A", "Song B", "Readme"]);
}

#[test]
fn a_collapsed_item_that_is_loading_shows_no_busy_row() {
    let mut app = named_by_what_it_shows();
    assert_eq!(app.find(Role::TreeItem, "Music").description(), "");
}

#[test]
fn on_expand_is_sent_once_when_an_item_that_is_loading_expands() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Music");
    assert_eq!(held().loads, Vec::<u32>::new(), "a collapsed item loads nothing");
    app.press("Right");
    assert_eq!(held().loads, [6]);
    app.click(Role::TreeItem, "Readme");
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    assert_eq!(held().loads, [6], "not again while the answer stays Loading and it stays expanded");
}

#[test]
fn on_expand_is_sent_each_time_a_loading_item_is_expanded_again() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Music");
    app.press("Right");
    app.press("Left");
    app.press("Right");
    assert_eq!(held().loads, [6, 6]);
}

#[test]
fn on_expand_is_not_sent_for_an_item_whose_children_are_loaded() {
    let mut app = kept_by_the_widget();
    app.run(File::Loaded);
    app.click(Role::TreeItem, "Music");
    app.press("Right");
    assert_eq!(held().loads, Vec::<u32>::new());
    assert_eq!(shown(&mut app), ["Documents", "Music", "Song A", "Song B", "Readme"]);
}

#[test]
fn star_on_an_item_that_is_loading_expands_it_and_asks_for_its_children() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Music");
    app.press("*");
    assert_eq!(held().loads, [6]);
}

#[test]
fn the_app_that_keeps_the_expansion_is_told_what_it_is_after_a_change() {
    let mut app = kept_by_the_app();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    assert_eq!(held().expanded, [1]);
    app.expect(Role::TreeItem, "Reports");
    app.click(Role::TreeItem, "Music");
    app.press("Right");
    assert_eq!(held().expanded, [1, 6]);
    app.click(Role::TreeItem, "Documents");
    app.press("Left");
    assert_eq!(held().expanded, [6]);
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
fn what_the_app_that_keeps_the_expansion_shows_follows_its_state() {
    let mut app = kept_by_the_app();
    app.run(File::Expanded(Keys::from([1, 2])));
    assert_eq!(shown(&mut app), ["Documents", "Reports", "Q1", "Q2", "Letters", "Music", "Readme"]);
    assert_eq!(held().expanded, [1, 2]);
}

#[test]
fn star_tells_the_app_that_keeps_the_expansion_every_folder_below() {
    let mut app = kept_by_the_app();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    assert_eq!(held().expanded, [1, 2, 3]);
    assert_eq!(shown(&mut app), ["Documents", "Reports", "Q1", "Q2", "Letters", "Music", "Readme"]);
}

#[test]
fn on_expand_is_sent_for_an_item_the_app_expands_by_its_own_command() {
    let mut app = kept_by_the_app();
    app.run(File::Expanded(Keys::from([6])));
    assert_eq!(held().loads, [6]);
}

#[test]
fn the_reader_hears_each_item_s_level_and_its_place_among_its_siblings() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    let mut reports = app.find(Role::TreeItem, "Reports");
    assert_eq!((reports.level(), reports.position()), (Some(2), Some((1, 2))));
    let mut second = app.find(Role::TreeItem, "Q2");
    assert_eq!((second.level(), second.position()), (Some(3), Some((2, 2))));
    let mut music = app.find(Role::TreeItem, "Music");
    assert_eq!((music.level(), music.position()), (Some(1), Some((2, 3))));
}

#[test]
fn the_reader_hears_whether_a_folder_is_expanded_and_a_leaf_says_nothing() {
    let mut app = kept_by_the_widget();
    assert!(!app.find(Role::TreeItem, "Documents").is_expanded());
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    assert!(app.find(Role::TreeItem, "Documents").is_expanded());
    assert!(!app.find(Role::TreeItem, "Readme").is_expanded());
}

#[test]
fn the_reader_expands_and_collapses_a_folder() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.find(Role::TreeItem, "Documents").perform(Action::Expand);
    app.expect(Role::TreeItem, "Reports");
    app.find(Role::TreeItem, "Documents").perform(Action::Collapse);
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
#[should_panic(expected = "does not take Expand")]
fn a_leaf_does_not_offer_the_reader_to_expand_it() {
    let mut app = kept_by_the_widget();
    app.find(Role::TreeItem, "Readme").perform(Action::Expand);
}

#[test]
fn letters_typed_together_find_an_item_among_those_shown() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.type_text("rep");
    assert_eq!(selected(), [2]);
}

#[test]
fn cx_reveal_scrolls_to_an_item_once_its_folders_are_expanded() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Documents");
    app.press("*");
    app.run(File::Reveal(5));
    app.expect(Role::TreeItem, "Q2");
}

#[test]
fn a_tree_with_no_items_shows_what_empty_gives() {
    struct Nothing;
    impl Nothing {
        fn none(&self) -> Keys<u32> {
            Keys::new()
        }
        fn leaf(&self, _: &u32) -> TreeChildren<u32> {
            TreeChildren::None
        }
        fn row(&self, _: &u32) -> Element<File> {
            text(Text::verbatim("never")).into_element()
        }
    }
    impl Component for Nothing {
        type Command = File;
        fn view(&self) -> Element<File> {
            tree(Nothing::none, Nothing::leaf, Nothing::row)
                .empty(text(Text::verbatim("No files")))
                .accessible_name(Text::verbatim("Files"))
        }
        fn run(&mut self, _: File, _: &mut Cx<Nothing>) {}
    }
    let mut app = TestApp::showing(Nothing);
    app.resize(400, 300);
    app.expect(Role::Tree, "Files");
    assert_eq!(app.find(Role::Label, "No files").text(), "No files");
}

/// Children a method gives as slices of the component's own keys.
struct Slices {
    kids: Vec<Vec<u32>>,
}

impl Slices {
    fn roots(&self) -> &[u32] {
        &[0, 3]
    }

    fn children(&self, key: &u32) -> &[u32] {
        match self.kids.get(*key as usize) {
            Some(kids) if !kids.is_empty() => kids,
            _ => &[],
        }
    }

    fn row(&self, key: &u32) -> Element<File> {
        text(format!("Item {key}")).into_element()
    }
}

impl Component for Slices {
    type Command = File;

    fn view(&self) -> Element<File> {
        tree(Slices::roots, Slices::children, Slices::row).accessible_name(Text::verbatim("Slices"))
    }

    fn run(&mut self, _: File, _: &mut Cx<Slices>) {}
}

#[test]
fn a_method_that_gives_slices_of_its_own_keys_is_a_tree() {
    let mut app = TestApp::showing(Slices { kids: vec![vec![1, 2], vec![], vec![]] });
    app.resize(400, 300);
    assert_eq!(app.find(Role::Tree, "Slices").items(), ["Item 0", "Item 3"]);
    app.click(Role::TreeItem, "Item 0");
    app.press("Right");
    assert_eq!(app.find(Role::Tree, "Slices").items(), ["Item 0", "Item 1", "Item 2", "Item 3"]);
}

/// A tree that can be reordered.
fn reordering() -> TestApp {
    let mut files = Files::new(false);
    files.reorders = true;
    showing(files)
}

#[test]
fn alt_and_down_move_a_row_before_the_one_after_the_row_below() {
    let mut app = reordering();
    app.click(Role::TreeItem, "Music");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(moved[0].keys.to_vec(), [6]);
    assert_eq!(moved[0].to, Place::End, "past Readme, the last row");
}

#[test]
fn alt_and_up_move_a_row_before_the_row_above() {
    let mut app = reordering();
    app.click(Role::TreeItem, "Readme");
    app.press("Alt+Up");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![7], &Place::Before(6)));
}

#[test]
fn alt_and_down_move_a_row_onto_an_expanded_folder_below_it() {
    let mut app = reordering();
    app.run(File::Loaded);
    app.click(Role::TreeItem, "Music");
    app.press("Right");
    app.click(Role::TreeItem, "Documents");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![1], &Place::On(6)));
}

#[test]
fn alt_and_down_move_a_row_past_a_folder_that_is_collapsed() {
    let mut app = reordering();
    app.click(Role::TreeItem, "Documents");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![1], &Place::Before(7)));
}

#[test]
fn alt_and_up_move_a_row_out_above_the_folder_it_is_in() {
    let mut app = reordering();
    app.click(Role::TreeItem, "Documents");
    app.press("Right");
    app.click(Role::TreeItem, "Reports");
    app.press("Alt+Up");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![2], &Place::Before(1)));
}

/// Expands the folders of `names` by clicking each and pressing Right.
fn expand(app: &mut TestApp, names: &[&str]) {
    for name in names {
        app.click(Role::TreeItem, name);
        app.press("Right");
    }
}

#[test]
fn alt_and_down_move_an_expanded_folder_past_the_row_below_its_subtree() {
    let mut app = reordering();
    expand(&mut app, &["Documents"]);
    app.click(Role::TreeItem, "Documents");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![1], &Place::Before(7)));
}

#[test]
fn alt_and_down_move_an_expanded_folder_onto_an_expanded_folder_below_its_subtree() {
    let mut app = reordering();
    app.run(File::Loaded);
    expand(&mut app, &["Documents", "Music"]);
    app.click(Role::TreeItem, "Documents");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![1], &Place::On(6)));
}

#[test]
fn alt_and_up_move_an_expanded_folder_before_the_row_above_it() {
    let mut app = reordering();
    app.run(File::Loaded);
    expand(&mut app, &["Music"]);
    app.click(Role::TreeItem, "Music");
    app.press("Alt+Up");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![6], &Place::Before(1)));
}

#[test]
fn rows_selected_together_move_together() {
    let mut app = reordering();
    app.click(Role::TreeItem, "Music");
    app.click_with(Role::TreeItem, "Readme", Modifiers::SHIFT);
    app.press("Alt+Up");
    let moved = held().moved;
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![6, 7], &Place::Before(1)));
}

#[test]
fn a_tree_that_does_not_reorder_ignores_alt_and_the_arrows() {
    let mut app = kept_by_the_widget();
    app.click(Role::TreeItem, "Music");
    app.press("Alt+Down");
    assert!(held().moved.is_empty());
}

thread_local! {
    /// The keys the wide tree's `children` method answered for.
    static WIDE_ASKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// A tree of many roots, each a folder of two leaves.
struct Wide {
    selection: Selection<u32>,
}

impl Wide {
    const ROOTS: u32 = 5_000;

    fn roots(&self) -> Keys<u32> {
        (0..Self::ROOTS).collect()
    }

    fn children(&self, key: &u32) -> TreeChildren<u32> {
        WIDE_ASKED.with_borrow_mut(|asked| asked.push(*key));
        if *key < Self::ROOTS {
            TreeChildren::Keys(Keys::from([Self::ROOTS + key * 2, Self::ROOTS + key * 2 + 1]))
        } else {
            TreeChildren::None
        }
    }

    fn row(&self, key: &u32) -> Element<File> {
        text(format!("Item {key}")).into_element()
    }

    fn marks(&self) -> Vec<ScrollMark<File>> {
        vec![
            ScrollMark::at_key(2_500_u32, MarkKind::Change),
            ScrollMark::at_key(9_999_u32, MarkKind::Error),
        ]
    }
}

impl Component for Wide {
    type Command = File;

    fn view(&self) -> Element<File> {
        tree(Wide::roots, Wide::children, Wide::row)
            .selection(&self.selection, File::Select)
            .marks(Wide::marks)
            .accessible_name(Text::verbatim("Wide"))
    }

    fn run(&mut self, command: File, _: &mut Cx<Wide>) {
        if let File::Select(change) = command {
            self.selection.apply(change);
        }
    }
}

fn wide_asked() -> Vec<u32> {
    WIDE_ASKED.with_borrow_mut(std::mem::take)
}

#[test]
fn a_tree_asks_for_the_children_of_the_rows_near_the_view_and_not_of_every_item() {
    wide_asked();
    let mut app = TestApp::showing(Wide { selection: Selection::default() });
    app.resize(400, 300);
    app.expect(Role::TreeItem, "Item 0");
    let asked = wide_asked();
    assert!(!asked.is_empty(), "the rows in view need their arrows");
    assert!(asked.len() < 100, "{} of {} items asked", asked.len(), Wide::ROOTS);
    assert!(!asked.contains(&(Wide::ROOTS - 1)), "an item far below the view was asked");
    app.click(Role::TreeItem, "Item 0");
    for _ in 0..3 {
        app.press("Down");
    }
    let asked = wide_asked();
    assert!(asked.len() < 400, "{} asked over four commands", asked.len());
}

#[test]
fn a_tree_asks_for_the_children_of_an_expanded_item_it_must_count() {
    wide_asked();
    let mut app = TestApp::showing(Wide { selection: Selection::default() });
    app.resize(400, 300);
    app.click(Role::TreeItem, "Item 0");
    app.press("Right");
    wide_asked();
    app.press("Down");
    let asked = wide_asked();
    assert!(asked.contains(&0), "Item 0 is expanded, so its rows are counted");
    assert_eq!(app.find(Role::Tree, "Wide").items()[..3], ["Item 0", "Item 5000", "Item 5001"]);
}

#[test]
fn a_tree_takes_marks_and_draws_a_tick_for_each_item_that_is_shown() {
    let mut app = TestApp::showing(Wide { selection: Selection::default() });
    app.resize(400, 300);
    let layer = app.scroll_layers().remove(0);
    assert_eq!(layer.marks.len(), 1, "the second mark names an item the tree does not hold");
}

#[test]
fn alt_and_down_on_a_folder_s_second_to_last_child_move_it_to_the_folder_s_end() {
    let mut app = reordering();
    expand(&mut app, &["Documents"]);
    app.click(Role::TreeItem, "Reports");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!(moved.len(), 1, "{moved:?}");
    // Before Music, the next row, would take Reports out of Documents.
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![2], &Place::On(1)));
}

#[test]
fn a_tree_with_a_version_asks_no_children_again_until_it_moves() {
    let mut files = Files::new(false);
    files.version = Some(0);
    let mut app = showing(files);
    expand(&mut app, &["Documents", "Reports", "Music"]);
    app.settle();
    ASKED.with(Cell::take);
    app.run(File::Reveal(7));
    let asked = ASKED.with(Cell::take);
    assert_eq!(asked, 0, "children asked {asked} times by a command that changed nothing");
    app.run(File::Loaded);
    app.expect(Role::TreeItem, "Song A");
    app.click(Role::TreeItem, "Documents");
    app.press("Left");
    app.expect_none(Role::TreeItem, "Reports");
}

#[test]
fn the_arrows_select_nothing_in_a_tree_that_is_walked_and_enter_space_and_a_press_do() {
    let mut app = showing(Files { walks: true, ..Files::new(false) });
    app.click(Role::TreeItem, "Documents");
    assert_eq!(selected(), [1]);
    app.press("Down");
    app.press("Down");
    assert_eq!((held().walked, selected()), (vec![6, 7], vec![1]));
    assert_eq!(app.focused().unwrap().text(), "Readme");
    app.press("Enter");
    assert_eq!(held().opened, [7]);
    app.press("Space");
    assert_eq!(selected(), [1, 7]);
    // Letters of a name bring the keyboard there likewise.
    app.advance(std::time::Duration::from_secs(5));
    app.type_text("mus");
    app.settle();
    assert_eq!(app.focused().unwrap().text(), "Music");
    assert_eq!(selected(), [1, 7]);
}

#[test]
#[should_panic(expected = "no Role::TreeItem")]
fn a_search_for_a_row_that_no_item_has_still_fails() {
    let mut app = kept_by_the_widget();
    app.expect(Role::TreeItem, "Letters");
}
