// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list in a window, as the person uses it: the rows it describes, the
//! clicks and keys that select and activate, pruning, the screen reader's
//! view of it, sections, folding, reordering and typing to find.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use dukui_platform::{Button, PointerKind};

use super::{List, Move, Place, Selection, SelectionChange, Visible, list, table, table_column};
use crate::access::{Action, Role};
use crate::controls::button;
use crate::element::{Element, IntoElement};
use crate::key::ElementKey;
use crate::layout::{Space, Vector};
use crate::style::Scheme;
use crate::testing::{Modifiers, TestApp, Variants};
use crate::widget::{Direction, Length};
use crate::{Attributes, Commands, Component, Cx, Keys, Text, col, text};

thread_local! {
    /// How many rows the notes' `row` method described.
    static ROWS: Cell<usize> = const { Cell::new(0) };
    /// How many times the notes' `view` ran.
    static VIEWS: Cell<usize> = const { Cell::new(0) };
    /// What the notes held at their last view and run.
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

/// What the notes component held, as a test reads it.
#[derive(Clone, Debug, Default)]
struct Held {
    selected: Vec<u32>,
    opened: Vec<u32>,
    opened_in: Vec<(u8, u32)>,
    moved: Vec<Move<u32, u8>>,
    folded: Vec<u8>,
    seen: Vec<Visible<u32>>,
    near_end: usize,
    /// The pane the activated notes open in.
    pane: u8,
}

fn held() -> Held {
    HELD.with_borrow(Held::clone)
}

fn rows_described() -> usize {
    ROWS.with(Cell::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Note {
    Select(SelectionChange<u32>),
    Open(u32),
    OpenIn(u8, u32),
    SetPane(u8),
    Hide(u32),
    Moved(Move<u32, u8>),
    Folded(Keys<u8>),
    Seen(Visible<u32>),
    NearEnd,
    Reveal(u32),
    /// Scrolls so that the note is the first in view.
    First(u32),
    Focus,
    SelectAll,
    /// Adds the note after the last.
    Add,
    /// Shows this many other notes, from 1001 on, as another folder's.
    Other(u32),
    /// Selects the note, as the app does.
    Pick(u32),
    /// Selects a note and puts a heading above the list.
    PickUnderHeading(u32),
    /// Drops the selected notes, as Delete does.
    Delete,
}

impl Commands for Note {
    fn id(&self) -> &'static str {
        match self {
            Note::Select(_) => "note.select",
            Note::Open(_) => "note.open",
            Note::OpenIn(..) => "note.open-in",
            Note::SetPane(_) => "note.set-pane",
            Note::Hide(_) => "note.hide",
            Note::Moved(_) => "note.moved",
            Note::Folded(_) => "note.folded",
            Note::Seen(_) => "note.seen",
            Note::NearEnd => "note.near-end",
            Note::Reveal(_) => "note.reveal",
            Note::First(_) => "note.first",
            Note::Focus => "note.focus",
            Note::SelectAll => "note.select-all",
            Note::Add => "note.add",
            Note::Other(_) => "note.other",
            Note::Pick(_) => "note.pick",
            Note::PickUnderHeading(_) => "note.pick-under-heading",
            Note::Delete => "note.delete",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            // The button above the list runs it with Space too, where the
            // list leaves Space to the window.
            Note::SetPane(_) => Attributes::new().shortcuts(&["Space"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        // The button above the list is named by its command.
        matches!(self, Note::SetPane(_)).then(|| Text::verbatim("Next pane"))
    }
}

/// What `.on_activate` is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Activates {
    /// A variant's name.
    #[default]
    Variant,
    /// A `move` closure that owns the pane it saw.
    Closure,
    /// A method of the component.
    Method,
}

/// Which of the list's options a test turns on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Options {
    single: bool,
    named: bool,
    letters_act: bool,
    sections: bool,
    collapsible: bool,
    initially_folded: bool,
    app_folds: bool,
    reorders: bool,
    reports: bool,
    activates: Activates,
    /// A button above the list, which the focus may be on.
    button: bool,
    /// The list selects nothing.
    unselectable: bool,
    /// Every tenth note's row is four lines tall.
    tall: bool,
    /// The list has a context menu, asked for before its name and its ID,
    /// and is in a column with a name.
    menu: bool,
    /// The rows keep clear of the list's edges.
    inset: bool,
}

/// Notes numbered from 1, in a list; with sections, ten notes a section.
struct Notes {
    ids: Keys<u32>,
    selection: Selection<u32>,
    folded: Keys<u8>,
    /// The pane the activated notes open in.
    pane: u8,
    /// A heading stands above the button and the list.
    headed: bool,
    options: Options,
}

impl Notes {
    fn new(count: u32, options: Options) -> Notes {
        HELD.with_borrow_mut(|held| *held = Held::default());
        Notes {
            ids: (1..=count).collect(),
            selection: Selection::default(),
            folded: Keys::new(),
            pane: 0,
            headed: false,
            options,
        }
    }

    /// The command a note opens with in the pane the component has now.
    // `.on_activate` calls a method of the component with the key by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn open_command(&self, id: &u32) -> Note {
        Note::OpenIn(self.pane, *id)
    }

    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    fn sections(&self) -> Vec<(u8, usize)> {
        let count = self.ids.len();
        (0..count.div_ceil(10)).map(|at| (at as u8, (count - at * 10).min(10))).collect()
    }

    /// `notes` in sections of ten, with the options for sections.
    fn grouped(&self, notes: List<Notes, u32>) -> Element<Note> {
        let options = self.options;
        let mut grouped =
            notes.sections(Notes::sections, |_: &Notes, section: &u8| group_header(*section));
        if options.collapsible {
            grouped = grouped.collapsible();
        }
        if options.initially_folded {
            grouped = grouped.initially_collapsed([1]);
        }
        if options.app_folds {
            grouped = grouped.collapsed(&self.folded, Note::Folded);
        }
        if options.reorders {
            grouped = grouped.reorder(Note::Moved);
        }
        grouped.accessible_name(Text::verbatim("Notes")).id("notes")
    }
}

/// Draws note `id`'s row, counting how many rows the list asks for.
fn note_row(id: u32) -> Element<Note> {
    ROWS.with(|rows| rows.set(rows.get() + 1));
    text(format!("Note {id}")).into_element()
}

/// Draws note `id`'s row four lines tall when `id` is a multiple of ten.
fn tall_row(id: u32) -> Element<Note> {
    if !id.is_multiple_of(10) {
        return note_row(id);
    }
    ROWS.with(|rows| rows.set(rows.get() + 1));
    col![
        text(format!("Note {id}")),
        text(format!("Line 2 of {id}")),
        text(format!("Line 3 of {id}")),
        text(format!("Line 4 of {id}"))
    ]
}

/// Names note `id` for typing to find.
fn note_name(id: u32) -> String {
    format!("Note {id}")
}

/// Draws the header of group `section`.
fn group_header(section: u8) -> Element<Note> {
    text(format!("Group {section}")).into_element()
}

impl Component for Notes {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        VIEWS.with(|views| views.set(views.get() + 1));
        HELD.with_borrow_mut(|held| {
            held.selected = self.selection.keys().to_vec();
            held.folded = self.folded.to_vec();
            held.pane = self.pane;
        });
        let options = self.options;
        let tall = options.tall;
        let notes = list(
            Notes::ids,
            move |_: &Notes, id: &u32| if tall { tall_row(*id) } else { note_row(*id) },
        );
        let notes = if options.unselectable {
            notes
        } else {
            notes.selection(&self.selection, Note::Select)
        };
        let pane = self.pane;
        let mut notes = match options.activates {
            Activates::Variant => notes.on_activate(Note::Open),
            Activates::Closure => notes.on_activate(move |id| Note::OpenIn(pane, id)),
            Activates::Method => notes.on_activate(Notes::open_command),
        };
        if options.single {
            notes = notes.single();
        }
        if options.inset {
            notes = notes.inset(Space::Margin);
        }
        if options.named {
            notes = notes.row_name(|_: &Notes, id: &u32| note_name(*id));
        }
        if options.letters_act {
            notes = notes.letters_act();
        }
        if options.reports {
            notes = notes.on_visible(Note::Seen).on_near_end(Note::NearEnd);
        }
        let listed = if options.menu {
            let menu = crate::context_menu![crate::menu::item(Note::SelectAll)];
            let listed = notes.context_menu(menu).accessible_name(Text::verbatim("Notes"));
            col![listed.id("notes")].accessible_name(Text::verbatim("Library"))
        } else if options.sections {
            self.grouped(notes)
        } else {
            notes.accessible_name(Text::verbatim("Notes")).id("notes")
        };
        match (options.button, self.headed) {
            (true, true) => col![text(Text::verbatim("Found")), button(Note::SetPane(1)), listed],
            (true, false) => col![button(Note::SetPane(1)), listed],
            _ => listed,
        }
    }

    fn run(&mut self, command: Note, cx: &mut Cx<Notes>) {
        match command {
            Note::Select(change) => self.selection.apply(change),
            Note::Open(id) => HELD.with_borrow_mut(|held| held.opened.push(id)),
            Note::OpenIn(pane, id) => HELD.with_borrow_mut(|held| held.opened_in.push((pane, id))),
            Note::SetPane(pane) => self.pane = pane,
            Note::Hide(id) => self.ids = self.ids.iter().copied().filter(|at| *at != id).collect(),
            Note::Moved(moved) => HELD.with_borrow_mut(|held| held.moved.push(moved)),
            Note::Folded(folded) => self.folded = folded,
            Note::Seen(visible) => HELD.with_borrow_mut(|held| held.seen.push(visible)),
            Note::NearEnd => HELD.with_borrow_mut(|held| held.near_end += 1),
            Note::Reveal(id) => cx.reveal("notes", id),
            Note::First(id) => cx.scroll_to_row("notes", id),
            Note::Focus => cx.focus("notes"),
            Note::SelectAll => self.selection.select_all(),
            Note::Other(count) => self.ids = (1_001..=1_000 + count).collect(),
            Note::Delete => {
                let kept = self.ids.iter().filter(|id| !self.selection.contains(id));
                self.ids = kept.copied().collect();
            }
            Note::Pick(id) => self.selection.select(id),
            Note::PickUnderHeading(id) => {
                self.selection.select(id);
                self.headed = true;
            }
            Note::Add => {
                let next = self.ids.len() as u32 + 1;
                self.ids = self.ids.iter().copied().chain([next]).collect();
            }
        }
    }
}

fn showing(count: u32, options: Options) -> TestApp {
    let mut app = TestApp::showing(Notes::new(count, options));
    app.resize(400, 300);
    app
}

fn selected(_app: &mut TestApp) -> Vec<u32> {
    held().selected
}

#[test]
fn a_list_describes_the_rows_around_its_view_and_not_the_rest() {
    VIEWS.with(Cell::take);
    rows_described();
    let mut app = showing(10_000, Options::default());
    app.expect(Role::ListItem, "Note 1");
    app.expect_none(Role::ListItem, "Note 5000");
    let described = rows_described();
    assert!(described > 0, "the rows in view are described");
    assert!(described < 200, "only a screen around the view is described: {described}");
    assert_eq!(VIEWS.with(Cell::get), 1, "describing rows calls no view");
}

#[test]
fn a_click_selects_one_row_ctrl_adds_one_and_shift_extends_from_the_anchor() {
    let mut app = showing(20, Options::default());
    app.click(Role::ListItem, "Note 2");
    assert_eq!(selected(&mut app), [2]);
    app.click_with(Role::ListItem, "Note 4", Modifiers::CTRL);
    assert_eq!(selected(&mut app), [2, 4]);
    app.click_with(Role::ListItem, "Note 2", Modifiers::CTRL);
    assert_eq!(selected(&mut app), [4]);
    // A Ctrl-click moves the anchor, as it unselects too.
    app.click_with(Role::ListItem, "Note 5", Modifiers::SHIFT);
    assert_eq!(selected(&mut app), [2, 3, 4, 5]);
    app.click(Role::ListItem, "Note 4");
    app.click_with(Role::ListItem, "Note 7", Modifiers::SHIFT);
    assert_eq!(selected(&mut app), [4, 5, 6, 7]);
    assert!(app.find(Role::ListItem, "Note 5").is_selected());
}

/// The ground of a selected row is the accent color there.
#[test]
fn the_words_of_a_selected_row_read_in_high_contrast() {
    let mut app = showing(4, Options::default());
    app.set_scheme(Scheme::HighContrast);
    app.click(Role::ListItem, "Note 2");
    app.settle();
    let variant = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight);
    app.snapshot_in("collection-selected", variant);
}

#[test]
fn the_arrows_move_and_select_and_shift_extends_ctrl_a_selects_all_and_space_toggles() {
    let mut app = showing(5, Options::default());
    app.click(Role::ListItem, "Note 1");
    app.press("Down");
    assert_eq!(selected(&mut app), [2]);
    app.press("Shift+Down");
    app.press("Shift+Down");
    assert_eq!(selected(&mut app), [2, 3, 4]);
    app.press("Up");
    assert_eq!(selected(&mut app), [3]);
    app.press("Ctrl+A");
    assert_eq!(selected(&mut app), [1, 2, 3, 4, 5]);
    app.press("Space");
    assert_eq!(selected(&mut app), [1, 2, 4, 5], "Space toggles the keyboard's row");
    app.press("Home");
    assert_eq!(selected(&mut app), [1]);
    app.press("End");
    assert_eq!(selected(&mut app), [5]);
}

#[test]
fn a_list_that_is_given_the_focus_before_its_rows_came_has_it_when_they_come() {
    let mut app = showing(0, Options::default());
    app.run(Note::Focus);
    app.run(Note::Add);
    app.press("Down");
    assert_eq!(selected(&mut app), [1]);
}

#[test]
fn an_arrow_with_no_row_the_keyboard_s_starts_at_the_first_row() {
    for arrow in ["Up", "Down"] {
        let mut app = showing(5, Options::default());
        app.press(arrow);
        assert_eq!(selected(&mut app), [1], "{arrow}");
    }
}

#[test]
fn space_toggles_in_a_list_of_many_selects_in_a_list_of_one_and_is_left_by_a_list_of_none() {
    {
        let mut app = showing(5, Options::default());
        app.click(Role::ListItem, "Note 2");
        app.press("Ctrl+Down");
        app.press("Space");
        assert_eq!(selected(&mut app), [2, 3], "Space toggles a row in");
        app.press("Ctrl+Space");
        assert_eq!(selected(&mut app), [2], "Ctrl+Space toggles it out");
    }
    {
        let mut app = showing(5, Options { single: true, ..Options::default() });
        app.click(Role::ListItem, "Note 2");
        app.press("Ctrl+Down");
        app.press("Space");
        assert_eq!(selected(&mut app), [3], "Space selects the row alone");
    }
    let options = Options { unselectable: true, button: true, ..Options::default() };
    let mut app = showing(5, options);
    app.click(Role::ListItem, "Note 2");
    app.press("Space");
    assert_eq!(held().pane, 1, "the window's shortcut has Space");
}

#[test]
fn a_single_selection_list_keeps_one_row_whatever_the_keys() {
    let mut app = showing(5, Options { single: true, ..Options::default() });
    app.click(Role::ListItem, "Note 2");
    app.click_with(Role::ListItem, "Note 4", Modifiers::SHIFT);
    assert_eq!(selected(&mut app), [4]);
    app.press("Ctrl+A");
    assert_eq!(selected(&mut app), [4]);
}

#[test]
fn enter_and_a_double_click_activate_the_row() {
    let mut app = showing(5, Options::default());
    app.double_click(Role::ListItem, "Note 3");
    app.press("Down");
    app.press("Enter");
    assert_eq!(held().opened, [3, 4]);
}

#[test]
fn an_activation_takes_a_move_closure_or_a_method_of_the_component_as_well_as_a_variant() {
    for activates in [Activates::Closure, Activates::Method] {
        let mut app = showing(5, Options { activates, ..Options::default() });
        app.double_click(Role::ListItem, "Note 2");
        app.run(Note::SetPane(3));
        app.click(Role::ListItem, "Note 4");
        app.press("Enter");
        assert_eq!(held().opened_in, [(0, 2), (3, 4)], "{activates:?}");
        assert!(held().opened.is_empty(), "no variant's command was sent");
    }
}

#[test]
fn select_all_selects_every_item_even_those_no_change_of_the_selection_saw() {
    let mut app = showing(5, Options::default());
    app.run(Note::SelectAll);
    assert_eq!(selected(&mut app), [1, 2, 3, 4, 5], "a selection no change reached yet");
    app.run(Note::Add);
    app.run(Note::SelectAll);
    assert_eq!(selected(&mut app), [1, 2, 3, 4, 5, 6], "an item added since");
}

/// Items keyed by numbers, as a list keyed by positions elsewhere is.
fn numbers(_: &Notes) -> Vec<usize> {
    vec![7, 3, 5]
}

#[test]
fn the_key_of_a_row_past_the_items_is_no_item_s_key_even_where_keys_are_numbers() {
    let notes = Notes::new(0, Options::default());
    let source = list(numbers, |_: &Notes, n: &usize| text(format!("{n}"))).into_parts().source;
    let snapshot = source.read(&notes, None, None).expect("the notes read their items");
    assert_eq!(source.key(&snapshot, 1), ElementKey::new(3_usize));
    let past = source.key(&snapshot, 3);
    assert!((0..3).all(|at| source.key(&snapshot, at) != past), "{past:?}");
}

#[test]
fn a_selected_key_the_items_lose_leaves_the_selection_in_the_same_frame() {
    let mut app = showing(5, Options::default());
    app.click(Role::ListItem, "Note 2");
    app.click_with(Role::ListItem, "Note 3", Modifiers::CTRL);
    app.run(Note::Hide(2));
    assert_eq!(selected(&mut app), [3]);
    app.expect_none(Role::ListItem, "Note 2");
}

#[test]
fn the_reader_hears_each_row_s_place_and_whether_it_is_selected() {
    let mut app = showing(41, Options::default());
    app.click(Role::ListItem, "Note 3");
    let mut row = app.find(Role::ListItem, "Note 3");
    assert_eq!(row.position(), Some((3, 41)));
    assert!(row.is_selected());
    assert!(!app.find(Role::ListItem, "Note 4").is_selected());
    assert_eq!(app.focused().map(|focused| focused.text()), Some("Note 3".into()));
}

#[test]
fn the_wheel_scrolls_the_list_and_the_rows_it_reaches_are_described() {
    let mut app = showing(1_000, Options::default());
    let numbers = |app: &mut TestApp| -> Vec<u32> {
        let items = app.find(Role::List, "Notes").items();
        items.iter().filter_map(|name| name.strip_prefix("Note ")?.parse().ok()).collect()
    };
    let before = numbers(&mut app);
    assert_eq!(before.first(), Some(&1));
    for _ in 0..30 {
        app.scroll(Role::List, "Notes", Vector::new(0.0, 240.0));
    }
    let after = numbers(&mut app);
    assert!(after.first() > Some(&100), "the rows above are gone: {after:?}");
    assert!(after.windows(2).all(|pair| pair[1] == pair[0] + 1), "the rows run on: {after:?}");
    app.expect_none(Role::ListItem, "Note 1");
}

/// A frame that takes in rows lays the list out, so a slow scroll has most
/// of its frames without one. But none is without the rows that the render
/// thread would ask for.
#[test]
fn a_slow_scroll_takes_in_rows_a_step_at_a_time() {
    let mut app = showing(1_000, Options::default());
    app.resize(400, 900);
    app.settle();
    rows_described();
    let frames = 60;
    let with_rows = (0..frames)
        .filter(|_| {
            app.scroll(Role::List, "Notes", Vector::new(0.0, 12.0));
            let list = &app.scroll_layers()[0];
            let (top, view) = (list.offset as u32, u32::from(list.size.1));
            let needs = view - view / u32::from(dukui_render::compose::MISSING);
            assert!(list.recorded.start <= top.saturating_sub(needs), "{:?}", list.recorded);
            assert!(list.recorded.end >= top + view + needs, "{:?} at {top}", list.recorded);
            rows_described() > 0
        })
        .count();
    assert!(with_rows > 0, "the scroll came to rows beyond the first");
    assert!(with_rows <= frames / 4, "{with_rows} of {frames} frames described rows");
}

#[test]
fn arrows_past_the_view_scroll_the_keyboard_s_row_into_sight() {
    let mut app = showing(1_000, Options::default());
    app.click(Role::ListItem, "Note 1");
    for _ in 0..40 {
        app.press("Down");
    }
    assert_eq!(selected(&mut app), [41]);
    app.expect(Role::ListItem, "Note 41");
    app.press("End");
    app.expect(Role::ListItem, "Note 1000");
}

#[test]
fn cx_reveal_scrolls_the_list_to_the_row_it_names() {
    let mut app = showing(1_000, Options { sections: true, ..Options::default() });
    app.expect_none(Role::ListItem, "Note 700");
    app.run(Note::Reveal(700));
    let list = app.find(Role::List, "Notes").place().expect("the list shows");
    let row = app.find(Role::ListItem, "Note 700").place().expect("the row shows");
    let header = app.find(Role::Heading, "Group 69").place().expect("its header shows");
    assert!(row[1] >= header[1] + header[3], "the pinned header hides none of the row");
    assert!(row[1] + row[3] <= list[1] + list[3], "the row shows whole");
    app.expect_none(Role::ListItem, "Note 1");
    app.run(Note::Reveal(5));
    app.expect(Role::ListItem, "Note 5");
    app.expect_none(Role::ListItem, "Note 700");
}

#[test]
fn cx_scroll_to_row_has_the_row_first_in_view_or_as_near_as_the_end_allows() {
    let mut app = showing(1_000, Options::default());
    let list = app.find(Role::List, "Notes").place().expect("the list shows");
    let top = |app: &mut TestApp, id: u32| {
        app.run(Note::First(id));
        app.find(Role::ListItem, &format!("Note {id}")).place().expect("the row shows")[1] - list[1]
    };
    let inset = top(&mut app, 1);
    assert_eq!(top(&mut app, 700), inset, "from above it");
    assert_eq!(top(&mut app, 300), inset, "from below it");
    // One in sight already moves up too, which a reveal would leave.
    assert_eq!(top(&mut app, 303), inset);
    assert!(top(&mut app, 999) > inset, "the list ends before");
    let last = app.find(Role::ListItem, "Note 1000").place().expect("the last row shows");
    assert_eq!(last[1] + last[3], list[1] + list[3] - inset);
}

#[test]
fn cx_scroll_to_row_has_the_row_right_under_its_section_s_pinned_header() {
    let mut app = showing(1_000, Options { sections: true, ..Options::default() });
    app.run(Note::First(705));
    let row = app.find(Role::ListItem, "Note 705").place().expect("the row shows");
    let header = app.find(Role::Heading, "Group 70").place().expect("its header shows");
    assert_eq!(row[1], header[1] + header[3]);
}

#[test]
fn a_list_behind_a_context_menu_has_the_name_and_the_id_the_view_gives_after_it() {
    let mut app = showing(1_000, Options { menu: true, ..Options::default() });
    app.expect(Role::List, "Notes");
    app.expect(Role::Group, "Library");
    app.check_accessibility();
    app.run(Note::Reveal(700));
    app.expect(Role::ListItem, "Note 700");
}

#[test]
fn cx_reveal_of_a_row_taller_than_the_rows_measured_shows_it_whole() {
    let mut app = showing(1_000, Options { tall: true, ..Options::default() });
    app.run(Note::Reveal(700));
    let list = app.find(Role::List, "Notes").place().expect("the list shows");
    let row = app.find(Role::ListItem, "Note 700").place().expect("the row shows");
    assert!(row[1] >= list[1], "the row's top shows");
    assert!(row[1] + row[3] <= list[1] + list[3], "the row shows whole: {row:?} in {list:?}");
}

#[test]
fn cx_reveal_of_a_row_in_a_folded_section_unfolds_the_section_first() {
    let options = Options { sections: true, collapsible: true, ..Options::default() };
    let mut app = showing(25, Options { initially_folded: true, ..options });
    app.expect_none(Role::ListItem, "Note 15");
    assert!(!app.find(Role::Heading, "Group 1").is_expanded());
    app.run(Note::Reveal(15));
    app.expect(Role::ListItem, "Note 15");
    assert!(app.find(Role::Heading, "Group 1").is_expanded());
    let list = app.find(Role::List, "Notes").place().expect("the list shows");
    let row = app.find(Role::ListItem, "Note 15").place().expect("the row shows");
    assert!(row[1] + row[3] <= list[1] + list[3], "the row shows whole");
}

#[test]
fn cx_reveal_asks_the_app_to_unfold_a_section_it_keeps_folded_and_scrolls_when_it_has() {
    let options =
        Options { sections: true, collapsible: true, app_folds: true, ..Options::default() };
    let mut app = showing(25, options);
    app.run(Note::Folded(Keys::from([1])));
    app.expect_none(Role::ListItem, "Note 15");
    app.run(Note::Reveal(15));
    assert_eq!(held().folded, Vec::<u8>::new(), "the app was asked to unfold the section");
    app.expect(Role::ListItem, "Note 15");
    assert!(app.find(Role::Heading, "Group 1").is_expanded());
}

#[test]
fn a_section_s_header_is_a_heading_with_its_count_and_takes_no_place_among_the_items() {
    let mut app = showing(25, Options { sections: true, ..Options::default() });
    let header = app.find(Role::Heading, "Group 2");
    assert_eq!(header.description(), "5 items");
    assert_eq!(app.find(Role::ListItem, "Note 11").position(), Some((11, 25)));
}

#[test]
fn each_section_is_a_group_named_by_its_header_that_holds_its_rows() {
    let mut app = showing(25, Options { sections: true, ..Options::default() });
    let mut group = app.within(Role::Group, "Group 1");
    group.expect(Role::Heading, "Group 1");
    group.expect(Role::ListItem, "Note 11");
    group.expect_none(Role::ListItem, "Note 1");
    assert_eq!(group.items().len(), 10);
    app.within(Role::Group, "Group 2").expect(Role::ListItem, "Note 25");
}

#[test]
fn rows_of_a_section_whose_header_scrolled_far_above_are_still_in_its_group() {
    let mut app = showing(100, Options { sections: true, ..Options::default() });
    app.scroll(Role::List, "Notes", Vector::new(0.0, 1_000.0));
    let items = app.find(Role::List, "Notes").items();
    let mut groups: Vec<u32> = items
        .iter()
        .map(|name| name.strip_prefix("Note ").and_then(|n| n.parse::<u32>().ok()).expect("a note"))
        .map(|number| (number - 1) / 10)
        .collect();
    groups.dedup();
    assert!(groups.len() > 2, "the rows run over several sections: {items:?}");
    let held: usize = groups
        .iter()
        .map(|group| app.within(Role::Group, &format!("Group {group}")).items().len())
        .sum();
    assert_eq!(held, items.len(), "every row is in the group of its section");
}

#[test]
fn the_keyboard_s_row_scrolled_far_off_is_still_in_the_group_of_its_section() {
    let mut app = showing(1_000, Options { sections: true, ..Options::default() });
    app.click(Role::ListItem, "Note 3");
    app.scroll(Role::List, "Notes", Vector::new(0.0, 8_000.0));
    app.expect_none(Role::ListItem, "Note 30");
    app.within(Role::Group, "Group 0").expect(Role::ListItem, "Note 3");
}

/// The notes' list with no options.
fn notes_list() -> List<Notes, u32> {
    list(Notes::ids, |_: &Notes, id: &u32| note_row(*id))
}

#[test]
#[should_panic(expected = "has `.collapsible()` but no `.sections` before it")]
fn collapsible_with_no_sections_before_it_is_a_bug() {
    let _ = notes_list().collapsible();
}

#[test]
#[should_panic(expected = "has `.initially_collapsed` but no `.sections` before it")]
fn sections_folded_at_first_with_no_sections_before_them_are_a_bug() {
    let _ = notes_list().initially_collapsed([()]);
}

#[test]
#[should_panic(expected = "has `.collapsed` but no `.sections` before it")]
fn folds_the_app_keeps_with_no_sections_before_them_are_a_bug() {
    let _ = notes_list().collapsed(&Keys::new(), |_| Note::NearEnd);
}

#[test]
#[should_panic(expected = "has `.reorder_across_sections()` but no `.reorder` before it")]
fn moves_across_sections_with_no_reorder_before_them_are_a_bug() {
    let _ = notes_list().reorder_across_sections();
}

#[test]
#[should_panic(expected = "has `.reorder` before `.sections`, which drops it")]
fn a_reorder_before_the_sections_is_a_bug() {
    let _ = notes_list()
        .reorder(|_| Note::NearEnd)
        .sections(Notes::sections, |_: &Notes, section: &u8| group_header(*section));
}

#[test]
fn a_list_without_sections_has_no_groups() {
    let mut app = showing(25, Options::default());
    app.expect_none(Role::Group, "Group 0");
    assert!(app.find(Role::List, "Notes").items().len() > 5);
}

#[test]
fn the_header_of_the_section_at_the_top_stays_pinned_while_its_rows_scroll_under_it() {
    let mut app = showing(100, Options { sections: true, ..Options::default() });
    app.scroll(Role::List, "Notes", Vector::new(0.0, 100.0));
    let list = app.find(Role::List, "Notes").place().expect("the list shows");
    let header = app.find(Role::Heading, "Group 0").place().expect("the header shows");
    assert_eq!(header[1], list[1], "the header holds the list's top");
}

#[test]
fn a_header_partly_scrolled_past_the_top_holds_the_top_as_its_section_does() {
    let mut app = showing(100, Options { sections: true, ..Options::default() });
    app.scroll(Role::List, "Notes", Vector::new(0.0, 5.0));
    let list = app.find(Role::List, "Notes").place().expect("the list shows");
    let header = app.find(Role::Heading, "Group 0").place().expect("the header shows");
    assert_eq!(header[1], list[1], "the header holds the list's top");
}

#[test]
fn the_reader_acts_on_the_row_it_names_and_not_on_the_keyboard_s() {
    for activates in [Activates::Variant, Activates::Method] {
        let options = Options {
            sections: true,
            collapsible: true,
            button: true,
            activates,
            ..Options::default()
        };
        let mut app = showing(25, options);
        app.click(Role::Button, "Next pane");
        app.find(Role::ListItem, "Note 7").perform(Action::Focus);
        assert_eq!(app.focused().map(|focused| focused.text()), Some("Note 7".into()));
        app.press("Down");
        assert_eq!(selected(&mut app), [8], "the keyboard goes on from the row the reader focused");
        app.find(Role::ListItem, "Note 5").perform(Action::Default);
        let opened = (held().opened, held().opened_in);
        match activates {
            Activates::Method => assert_eq!(opened, (vec![], vec![(1, 5)])),
            _ => assert_eq!(opened, (vec![5], vec![])),
        }
        app.find(Role::Heading, "Group 1").perform(Action::Collapse);
        app.expect_none(Role::ListItem, "Note 11");
        app.expect(Role::ListItem, "Note 8");
        app.find(Role::Heading, "Group 1").perform(Action::Expand);
        app.expect(Role::ListItem, "Note 11");
    }
}

#[test]
fn home_goes_to_the_first_item_and_up_from_it_to_its_header() {
    let options = Options { sections: true, collapsible: true, ..Options::default() };
    let mut app = showing(25, options);
    app.press("Tab Down");
    assert_eq!(selected(&mut app), [1]);
    app.press("End Home");
    assert_eq!(selected(&mut app), [1]);
    app.press("Up");
    assert!(app.find(Role::Heading, "Group 0").has_focus());
    app.press("Left Home");
    assert!(app.find(Role::Heading, "Group 0").has_focus(), "its items do not show");
}

#[test]
fn left_folds_a_section_from_its_header_and_right_unfolds_it() {
    let options = Options { sections: true, collapsible: true, ..Options::default() };
    let mut app = showing(25, options);
    app.click(Role::Heading, "Group 0");
    app.expect_none(Role::ListItem, "Note 1");
    app.click(Role::Heading, "Group 0");
    app.expect(Role::ListItem, "Note 1");
    app.press("Left");
    app.expect_none(Role::ListItem, "Note 3");
    assert!(!app.find(Role::Heading, "Group 0").is_expanded());
    app.press("Right");
    app.expect(Role::ListItem, "Note 3");
}

#[test]
fn a_key_with_alt_that_moves_no_row_is_left_to_the_window() {
    let options = Options { sections: true, collapsible: true, ..Options::default() };
    let mut app = showing(5, options);
    app.click(Role::ListItem, "Note 2");
    for key in ["Alt+Left", "Alt+Home", "Alt+End", "Alt+PageDown", "Alt+Enter", "Alt+Space"] {
        app.press(key);
        assert!(app.find(Role::Heading, "Group 0").is_expanded(), "{key}");
        assert_eq!(selected(&mut app), [2], "{key}");
        assert!(held().opened.is_empty(), "{key}");
    }
}

#[test]
fn folds_the_app_keeps_go_to_it_as_a_command() {
    let options =
        Options { sections: true, collapsible: true, app_folds: true, ..Options::default() };
    let mut app = showing(25, options);
    app.click(Role::Heading, "Group 1");
    assert_eq!(held().folded, [1]);
    app.expect_none(Role::ListItem, "Note 11");
}

#[test]
fn alt_and_an_arrow_move_the_selected_rows_within_their_section() {
    let options = Options { sections: true, reorders: true, ..Options::default() };
    let mut app = showing(25, options);
    app.click(Role::ListItem, "Note 2");
    app.press("Alt+Up");
    // A section's first row goes no further up, nor its last further down.
    app.click(Role::ListItem, "Note 1");
    app.press("Alt+Up");
    app.click(Role::ListItem, "Note 10");
    app.press("Alt+Down");
    app.click(Role::ListItem, "Note 9");
    app.press("Alt+Down");
    let moved = held().moved;
    assert_eq!(moved.len(), 2, "{moved:?}");
    assert_eq!((moved[0].keys.to_vec(), &moved[0].to), (vec![2], &Place::Before(1)));
    assert_eq!((moved[1].keys.to_vec(), &moved[1].to), (vec![9], &Place::EndOf(0)));
}

#[test]
fn letters_typed_together_find_the_first_item_whose_name_starts_with_them() {
    let mut app = showing(200, Options { named: true, ..Options::default() });
    app.click(Role::ListItem, "Note 1");
    app.type_text("note 15");
    assert_eq!(selected(&mut app), [15]);
    app.expect(Role::ListItem, "Note 15");
}

/// A list of so many notes that the search for "note 199999", which was typed
/// on its first row, goes on for many frames.
fn searching() -> TestApp {
    let mut app = showing(200_000, Options { named: true, button: true, ..Options::default() });
    app.click(Role::ListItem, "Note 1");
    app.press("n o t e Space 1 9 9 9 9 9");
    assert_ne!(selected(&mut app), [199_999], "the search goes on");
    app
}

#[test]
fn what_is_done_during_a_search_is_done_to_the_item_whose_name_was_typed() {
    let mut app = searching();
    app.press("Shift+Down");
    assert_eq!(selected(&mut app), [199_999, 200_000]);
    drop(app);

    let mut app = searching();
    app.press("Enter");
    assert_eq!(held().opened, [199_999]);
    drop(app);

    let mut app = searching();
    app.click(Role::Button, "Next pane");
    assert_eq!(selected(&mut app), [199_999]);
}

#[test]
fn a_press_on_a_row_during_a_search_is_for_that_row() {
    let mut app = searching();
    // The first of the letters found this one on the way.
    let shown = selected(&mut app);
    app.click(Role::ListItem, &note_name(shown[0]));
    assert_eq!(selected(&mut app), shown);
    app.settle();
    assert_eq!(selected(&mut app), shown, "the search is over");
}

#[test]
fn letters_that_act_find_no_row() {
    let mut app = showing(30, Options { named: true, letters_act: true, ..Options::default() });
    app.click(Role::ListItem, "Note 1");
    app.type_text("note 25");
    // The space is none in a word, and takes the choice back.
    assert_eq!(selected(&mut app), [0; 0]);
}

#[test]
fn without_row_name_letters_typed_find_among_the_rows_described_by_their_read_names() {
    let mut app = showing(200, Options::default());
    app.click(Role::ListItem, "Note 3");
    app.type_text("note 2");
    assert_eq!(selected(&mut app), [20], "the first from the focused row on");
    app.type_text("note 150");
    assert_eq!(selected(&mut app), [20], "a row far below was never described");
}

#[test]
fn letters_typed_pass_over_the_items_of_a_folded_section() {
    let options = Options { named: true, sections: true, collapsible: true, ..Options::default() };
    let mut app = showing(25, options);
    app.click(Role::Heading, "Group 1");
    app.expect_none(Role::ListItem, "Note 11");
    app.click(Role::ListItem, "Note 9");
    app.type_text("note 2");
    assert_eq!(selected(&mut app), [21], "Note 20 is folded away");
}

#[test]
fn what_is_in_view_and_the_end_coming_near_reach_the_app() {
    let mut app = showing(1_000, Options { reports: true, ..Options::default() });
    app.expect(Role::ListItem, "Note 1");
    let seen = held().seen.last().cloned().expect("the first view is reported");
    assert_eq!(seen.first(), Some(&1));
    assert_eq!(held().near_end, 0);
    app.press("Tab");
    app.press("End");
    assert_eq!(held().near_end, 1, "the end comes near once");
    let seen = held().seen.last().cloned().expect("the end is reported");
    assert_eq!(seen.last(), Some(&1000));
}

#[test]
fn the_end_coming_near_is_told_again_after_a_shorter_list_replaced_the_items() {
    let mut app = showing(500, Options { reports: true, ..Options::default() });
    app.press("Tab");
    app.press("End");
    assert_eq!(held().near_end, 1);
    // As another folder's fewer messages do.
    app.run(Note::Other(100));
    app.settle();
    // The view, far past the new end, is at once at the end of the 100.
    assert_eq!(held().near_end, 2, "not told near the end of the 100 that replaced them");
    app.press("Home");
    app.press("End");
    assert_eq!(held().near_end, 2, "told once for them");
    for gone in [1_050, 1_100] {
        app.run(Note::Hide(gone));
        app.settle();
        assert_eq!(held().near_end, 2, "one that goes brings no other end near");
    }
}

#[test]
fn the_row_that_takes_a_removed_row_s_place_takes_the_keyboard() {
    let mut app = showing(100, Options::default());
    app.click(Role::ListItem, "Note 5");
    // As Delete does.
    app.run(Note::Hide(5));
    assert_eq!(selected(&mut app), [0; 0], "nothing is selected for the person");
    app.press("Down");
    assert_eq!(selected(&mut app), [7], "on from Note 6, which is where Note 5 was");
}

#[test]
fn the_keyboard_goes_to_the_row_below_the_last_of_several_that_are_removed() {
    let mut app = showing(10, Options::default());
    app.click(Role::ListItem, "Note 3");
    app.click_with(Role::ListItem, "Note 7", Modifiers::SHIFT);
    app.run(Note::Delete);
    app.press("Down");
    assert_eq!(selected(&mut app), [9], "on from Note 8, the first left below them");
    app.click(Role::ListItem, "Note 8");
    app.click_with(Role::ListItem, "Note 10", Modifiers::SHIFT);
    app.run(Note::Delete);
    app.press("Up");
    assert_eq!(selected(&mut app), [1], "on from Note 2, the last left above them");
}

#[test]
fn the_arrows_start_from_what_the_app_selects_after_the_person_clicked_elsewhere() {
    let mut app = showing(100, Options::default());
    app.click(Role::ListItem, "Note 5");
    app.run(Note::Pick(40));
    app.press("Down");
    assert_eq!(selected(&mut app), [41]);
    // The keyboard's row stays where the person themself left it
    // unselected.
    app.press("Ctrl+Down");
    app.press("Down");
    assert_eq!(selected(&mut app), [43]);
}

#[test]
fn no_row_has_the_keyboard_once_other_items_have_replaced_them_all() {
    let mut app = showing(100, Options::default());
    app.click(Role::ListItem, "Note 5");
    app.run(Note::Other(100));
    app.press("Down");
    assert_eq!(selected(&mut app), [1_001]);
}

#[test]
fn the_keyboard_s_row_is_its_own_again_once_the_app_unfolds_its_section() {
    let options =
        Options { sections: true, collapsible: true, app_folds: true, ..Options::default() };
    let mut app = showing(30, options);
    app.click(Role::ListItem, "Note 5");
    app.run(Note::Folded(Keys::from([0])));
    app.press("Enter");
    assert!(held().opened.is_empty(), "a note the person does not see opened");
    app.settle();
    assert!(held().folded.is_empty(), "Enter unfolds the section");
    app.press("Down");
    assert_eq!(selected(&mut app), [6]);
}

#[test]
fn a_row_in_a_section_the_app_folded_is_not_moved() {
    let options = Options {
        sections: true,
        collapsible: true,
        app_folds: true,
        reorders: true,
        ..Options::default()
    };
    let mut app = showing(30, options);
    app.click(Role::ListItem, "Note 5");
    // Alt with an arrow moves what is selected, or else the keyboard's row.
    app.press("Ctrl+Space");
    assert_eq!(selected(&mut app), [0; 0]);
    app.press("Alt+Down");
    assert_eq!(held().moved.len(), 1);
    app.run(Note::Folded(Keys::from([0])));
    app.press("Alt+Down");
    assert_eq!(held().moved.len(), 1, "a note the person does not see moved");
}

#[test]
fn the_arrows_start_from_what_the_app_selects_as_the_list_takes_another_place() {
    let mut app = showing(100, Options { button: true, ..Options::default() });
    app.click(Role::ListItem, "Note 5");
    app.run(Note::PickUnderHeading(40));
    app.expect(Role::Label, "Found");
    app.press("Down");
    assert_eq!(selected(&mut app), [41]);
}

#[test]
fn the_keyboard_s_row_stays_when_the_first_selected_item_is_removed() {
    let mut app = showing(100, Options::default());
    app.click(Role::ListItem, "Note 9");
    app.click_with(Role::ListItem, "Note 3", Modifiers::CTRL);
    app.press("Ctrl+Down");
    app.run(Note::Hide(3));
    app.settle();
    assert_eq!(selected(&mut app), [9]);
    app.press("Down");
    assert_eq!(selected(&mut app), [5], "on from Note 4, where the person left the keyboard");
}

#[test]
fn the_keyboard_goes_to_the_last_row_when_the_last_one_is_removed() {
    let mut app = showing(5, Options::default());
    app.click(Role::ListItem, "Note 5");
    app.run(Note::Hide(5));
    app.press("Up");
    assert_eq!(selected(&mut app), [3]);
}

#[test]
fn the_arrows_start_from_a_selection_the_app_set() {
    let mut app = showing(100, Options::default());
    app.press("Tab");
    app.run(Note::Pick(40));
    app.press("Down");
    assert_eq!(selected(&mut app), [41]);
}

#[test]
fn the_ring_the_reader_and_enter_are_on_what_the_app_selects() {
    let mut app = showing(100, Options { button: true, ..Options::default() });
    app.press("Tab");
    app.run(Note::Pick(3));
    assert_eq!(app.focused().unwrap().text(), "Note 3");
    app.press("Enter");
    assert_eq!(held().opened, [3]);
    // Also where it selects while the person is elsewhere.
    app.press("Tab");
    app.run(Note::Pick(5));
    app.press("Shift+Tab");
    assert_eq!(app.focused().unwrap().text(), "Note 5");
}

#[test]
fn a_press_on_a_selection_narrows_to_the_item_pressed_when_the_items_move() {
    let mut app = showing(10, Options::default());
    app.click(Role::ListItem, "Note 3");
    app.click_with(Role::ListItem, "Note 4", Modifiers::CTRL);
    let at = app.middle_of(Role::ListItem, "Note 3");
    let button = |pressed| PointerKind::Button { button: Button::Primary, pressed };
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.pointer(button(true), at, Modifiers::NONE);
    // As a sync does while the button is down.
    app.run(Note::Hide(1));
    app.settle();
    app.pointer(button(false), at, Modifiers::NONE);
    app.settle();
    assert_eq!(selected(&mut app), [3]);
}

#[test]
fn a_list_draws_its_rows_into_a_scroll_layer_with_a_layer_for_each_header_and_its_thumb() {
    use crate::render::Follows;

    let mut app = showing(1_000, Options { sections: true, ..Options::default() });
    app.scroll(Role::List, "Notes", Vector::new(0.0, 300.0));
    let layers = app.scroll_layers();
    assert_eq!(layers.len(), 1, "one list, one scroll layer");
    let list = &layers[0];
    let view = u32::from(list.size.1);
    assert!(list.length > 10 * view, "the content is all the rows: {}", list.length);
    let sections: Vec<(f64, f64)> = list
        .headers
        .iter()
        .map(|header| match header.follows {
            Follows::Pinned { start, end } => (start, end),
            ref other => panic!("a header follows as pinned: {other:?}"),
        })
        .collect();
    assert!(
        sections.iter().any(|(start, end)| *start < 300.0 && *end > 300.0),
        "the section holding the view's top has its header: {sections:?}"
    );
    assert!(
        sections.windows(2).all(|pair| pair[0].1 == pair[1].0),
        "each section ends where the next begins: {sections:?}"
    );
    assert!(
        sections.iter().any(|(start, _)| *start > 300.0 + f64::from(view)),
        "headers below the view have layers too, to pin when a coast reaches them: {sections:?}"
    );
    let thumb = list.thumb.as_ref().expect("the bar shows");
    assert!(matches!(thumb.follows, Follows::Thumb(_)));
    // The rows recorded run a screen past each side of the view, but for
    // less than what has more taken in.
    let ahead = 300 + 2 * view - view / 8;
    assert!(list.recorded.start < 300 && list.recorded.end > ahead, "{:?}", list.recorded);
}

#[test]
fn the_rows_recorded_are_the_band_around_the_view_and_not_a_far_off_cursor_row() {
    let mut app = showing(1_000, Options::default());
    app.click(Role::ListItem, "Note 1");
    app.scroll(Role::List, "Notes", Vector::new(0.0, 3_000.0));
    let layers = app.scroll_layers();
    let list = &layers[0];
    let view = u32::from(list.size.1);
    assert!(list.recorded.start > 3_000 - 2 * view, "{:?} from 3000", list.recorded);
    assert!(list.recorded.end < 3_000 + 4 * view, "{:?} from 3000", list.recorded);
}

#[test]
fn the_room_around_the_rows_is_recorded_with_them() {
    let mut app = showing(3, Options { inset: true, ..Options::default() });
    let layers = app.scroll_layers();
    // A view that begins in that room is drawn when it is recorded.
    assert_eq!(layers[0].recorded, 0..layers[0].length);
}

#[test]
fn a_million_rows_show_and_scroll_within_a_frame_s_budget() {
    let started = Instant::now();
    rows_described();
    let mut app = showing(1_000_000, Options::default());
    app.expect(Role::ListItem, "Note 1");
    assert!(rows_described() < 200, "a million rows describe a screen around the view");
    let times = app.frame_times(|app| {
        app.click(Role::ListItem, "Note 1");
        app.press("End");
        for _ in 0..10 {
            app.scroll(Role::List, "Notes", Vector::new(0.0, -120.0));
        }
    });
    app.expect(Role::ListItem, "Note 1000000");
    assert!(times.count() > 0);
    // A debug build is far slower than a release one; the budget holds a
    // release build to 12 ms (section 44.1), which the speed gate checks.
    assert!(
        times.build_p99() < Duration::from_millis(120),
        "a frame of a million rows took {:?}",
        times.build_p99()
    );
    assert!(started.elapsed() < Duration::from_secs(30));
}

thread_local! {
    /// How many times a counted key was hashed, compared and cloned.
    static KEY_WORK: Cell<[usize; 3]> = const { Cell::new([0; 3]) };
}

/// Notes `kind` of work on a counted key: 0 a hash, 1 a comparison, 2 a
/// clone.
fn key_work(kind: usize) {
    KEY_WORK.with(|work| {
        let mut counts = work.get();
        counts[kind] += 1;
        work.set(counts);
    });
}

/// A key that counts the work done on it, so a test sees how much a list
/// does without timing it.
#[derive(Debug)]
struct Counted(u32);

impl Clone for Counted {
    fn clone(&self) -> Counted {
        key_work(2);
        Counted(self.0)
    }
}

impl PartialEq for Counted {
    fn eq(&self, other: &Counted) -> bool {
        key_work(1);
        self.0 == other.0
    }
}

impl Eq for Counted {}

impl std::hash::Hash for Counted {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        key_work(0);
        self.0.hash(state);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Many {
    Select(SelectionChange<Counted>),
    /// Puts a new item at this position.
    Insert(usize),
    /// Takes out the item at this position.
    Remove(usize),
    /// Puts a new item in place of the one at this position.
    Replace(usize),
    /// Changes nothing, but the view is made again.
    Touch,
}

impl Commands for Many {
    fn id(&self) -> &'static str {
        match self {
            Many::Select(_) => "many.select",
            Many::Insert(_) => "many.insert",
            Many::Remove(_) => "many.remove",
            Many::Replace(_) => "many.replace",
            Many::Touch => "many.touch",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// A million items keyed by counted keys, 0 to 999,999, with a selection.
struct Million {
    items: Keys<Counted>,
    selection: Selection<Counted>,
    /// Shown in a table, not a list.
    table: bool,
}

impl Million {
    fn items(&self) -> Keys<Counted> {
        self.items.clone()
    }
}

impl Component for Million {
    type Command = Many;

    fn view(&self) -> Element<Many> {
        if self.table {
            let names = |_: &Million, item: &Counted| text(format!("Item {}", item.0));
            let name = table_column(Text::verbatim("Name"), names).width(Length::Fill).id("name");
            return table(Million::items, [name])
                .selection(&self.selection, Many::Select)
                .accessible_name(Text::verbatim("Items"))
                .into_element();
        }
        list(Million::items, |_: &Million, item: &Counted| text(format!("Item {}", item.0)))
            .selection(&self.selection, Many::Select)
            .accessible_name(Text::verbatim("Items"))
            .into_element()
    }

    fn run(&mut self, command: Many, _cx: &mut Cx<Million>) {
        match command {
            Many::Select(change) => self.selection.apply(change),
            Many::Insert(at) => self.items.insert(at, Counted(5_000_000)),
            Many::Remove(at) => {
                self.items.remove(at);
            }
            Many::Replace(at) => {
                self.items.remove(at);
                self.items.insert(at, Counted(6_000_000));
            }
            Many::Touch => {}
        }
    }
}

#[test]
fn a_change_among_a_million_rows_of_a_table_costs_work_for_the_change_alone() {
    let items: Keys<Counted> = (0..1_000_000).map(Counted).collect();
    let mut app = TestApp::showing(Million { items, selection: Selection::default(), table: true });
    app.resize(400, 300);
    app.click(Role::RowHeader, "Item 5");
    KEY_WORK.with(|work| work.set([0; 3]));
    app.run(Many::Insert(3));
    let [hashes, comparisons, clones] = KEY_WORK.with(Cell::get);
    assert!(hashes + comparisons + clones < 6_000, "{hashes}, {comparisons}, {clones}");
    assert!(app.find(Role::RowHeader, "Item 5").place().is_some());
}

#[test]
fn a_change_among_a_million_items_with_none_selected_costs_work_for_the_change_alone() {
    for table in [false, true] {
        let items: Keys<Counted> = (0..1_000_000).map(Counted).collect();
        let mut app = TestApp::showing(Million { items, selection: Selection::default(), table });
        app.resize(400, 300);
        for command in [Many::Insert(3), Many::Replace(0), Many::Remove(1), Many::Touch] {
            KEY_WORK.with(|work| work.set([0; 3]));
            app.run(command.clone());
            let work: usize = KEY_WORK.with(Cell::get).iter().sum();
            assert!(work < 6_000, "{command:?} took {work}, in a table: {table}");
        }
    }
}

#[test]
fn a_million_items_changed_under_a_selection_cost_work_for_the_change_alone() {
    let items: Keys<Counted> = (0..1_000_000).map(Counted).collect();
    let mut app =
        TestApp::showing(Million { items, selection: Selection::default(), table: false });
    app.resize(400, 300);
    app.click(Role::ListItem, "Item 7");
    app.click_with(Role::ListItem, "Item 5", Modifiers::CTRL);
    let work = |app: &mut TestApp, command: Many| {
        KEY_WORK.with(|work| work.set([0; 3]));
        app.run(command);
        KEY_WORK.with(Cell::get)
    };
    let [hashes, comparisons, clones] = work(&mut app, Many::Insert(3));
    // Each touches a few pieces of 64 keys, and the rows on the screen.
    assert!(hashes < 2_000, "an insert hashed {hashes} keys");
    assert!(comparisons < 2_000, "an insert compared {comparisons} keys");
    assert!(clones < 2_000, "an insert cloned {clones} keys");
    app.expect(Role::ListItem, "Item 5000000");
    let [hashes, comparisons, clones] = work(&mut app, Many::Remove(8));
    assert!(hashes + comparisons + clones < 6_000, "a removal of a selected item");
    // As many items as before, the last changed: found from the pieces
    // that changed, not by comparing the items one by one.
    let [hashes, comparisons, clones] = work(&mut app, Many::Replace(999_990));
    assert!(hashes + comparisons + clones < 6_000, "a replacement near the end");
    // The keyboard's own row, 4, goes: the one below, 5, takes its place.
    app.press("Ctrl+Up");
    let [hashes, comparisons, clones] = work(&mut app, Many::Remove(5));
    assert!(hashes + comparisons + clones < 6_000, "{hashes} {comparisons} {clones}");
    app.expect_none(Role::ListItem, "Item 4");
    // The selection lost 7, and the keyboard's row stayed with 5 as the
    // items moved, so Shift+Down extends from it to 6.
    app.expect_none(Role::ListItem, "Item 7");
    app.press("Shift+Down");
    let selected =
        |app: &mut TestApp, id: u32| app.find(Role::ListItem, &format!("Item {id}")).is_selected();
    assert!(selected(&mut app, 5) && selected(&mut app, 6));
    assert!(!selected(&mut app, 3) && !selected(&mut app, 8));
    // Shift's extension looked every key up once; a view made again over
    // the same items shares that, and copies none of it.
    let [hashes, comparisons, clones] = work(&mut app, Many::Touch);
    assert!(hashes + comparisons + clones < 2_000, "{hashes} {comparisons} {clones}");
}

/// A list whose items a command takes away.
struct Emptied {
    items: Vec<u32>,
}

impl Component for Emptied {
    type Command = Many;

    fn view(&self) -> Element<Many> {
        list(
            |emptied: &Emptied| Keys::from(emptied.items.clone()),
            |_: &Emptied, item: &u32| text(format!("Item {item}")),
        )
        .empty(text(Text::verbatim("Nothing here")))
        .accessible_name(Text::verbatim("Items"))
    }

    fn run(&mut self, _: Many, _: &mut Cx<Emptied>) {
        self.items.clear();
    }
}

#[test]
fn what_an_empty_list_shows_is_keyed_as_its_rows_are() {
    let mut app = TestApp::showing(Emptied { items: vec![1, 2] });
    app.resize(400, 300);
    app.expect(Role::ListItem, "Item 2");
    let _ = crate::log::take();
    app.run(Many::Touch);
    app.expect(Role::Label, "Nothing here");
    let said = crate::log::take();
    assert!(!said.iter().any(|line| line.contains("have no keys")), "{said:?}");
}

/// A list with a page for no items, under a line of text.
struct Below(Emptied);

impl Component for Below {
    type Command = Many;

    fn view(&self) -> Element<Many> {
        let page = crate::status_page("folder", Text::verbatim("Nothing here"));
        let items = list(
            |below: &Below| Keys::from(below.0.items.clone()),
            |_: &Below, item: &u32| text(format!("Item {item}")),
        );
        let items = items.empty(page).accessible_name(Text::verbatim("Items"));
        col![text(Text::verbatim("Above")), items]
    }

    fn run(&mut self, _: Many, _: &mut Cx<Below>) {
        self.0.items.clear();
    }
}

#[test]
fn an_empty_list_has_the_room_its_rows_had() {
    let mut app = TestApp::showing(Below(Emptied { items: vec![1, 2] }));
    app.resize(400, 300);
    let with_rows = app.find(Role::List, "Items").place().expect("the list shows");
    app.run(Many::Touch);
    let empty = app.find(Role::List, "Items").place().expect("the empty list shows");
    assert_eq!(empty, with_rows);
    let page = app.find(Role::Heading, "Nothing here").place().expect("its page shows");
    assert!(page[1] > empty[1] && page[3] > 0, "{page:?} within {empty:?}");
}

/// A list whose items go, with two buttons on each side.
struct Between(Emptied);

impl Component for Between {
    type Command = Many;

    fn view(&self) -> Element<Many> {
        let named = |name| {
            let words = Text::verbatim(name);
            button(Many::Touch).content(text(words.clone())).accessible_name(words)
        };
        let items = list(
            |between: &Between| Keys::from(between.0.items.clone()),
            |_: &Between, item: &u32| text(format!("Item {item}")),
        );
        let items = items.accessible_name(Text::verbatim("Items"));
        col![named("First"), named("Above"), items, named("Below"), named("Last")]
    }

    fn run(&mut self, _: Many, _: &mut Cx<Between>) {
        self.0.items.clear();
    }
}

#[test]
fn the_keys_go_on_from_a_list_whose_rows_went() {
    for (key, next) in [("Tab", "Below"), ("Shift+Tab", "Above")] {
        let mut app = TestApp::showing(Between(Emptied { items: vec![1, 2] }));
        app.resize(400, 300);
        app.click(Role::ListItem, "Item 2");
        app.run(Many::Touch);
        app.expect_none(Role::ListItem, "Item 2");
        app.press(key);
        assert!(app.find(Role::Button, next).has_focus(), "{key}");
    }
}

/// Two notes that both read "Untitled".
struct Untitled;

impl Component for Untitled {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        list(
            |_: &Untitled| vec![1_u32, 2],
            |_: &Untitled, _: &u32| text(Text::verbatim("Untitled")).into_element(),
        )
        .accessible_name(Text::verbatim("Notes"))
    }

    fn run(&mut self, _: Note, _: &mut Cx<Untitled>) {}
}

#[test]
fn rows_the_apps_data_names_alike_pass_the_screen_readers_rules() {
    let mut app = TestApp::showing(Untitled);
    app.check_accessibility();
}

/// Prices, each an item that is no key: a number with a fraction cannot be.
struct Prices {
    selection: Selection<u32>,
}

type Price = (u32, f64);

impl Component for Prices {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        let prices = |_: &Prices| vec![(1_u32, 2.5_f64), (2, 0.1)];
        let words = |_: &Prices, price: &Price| text(Text::data(&price.1.to_string()));
        col([
            list(prices, words)
                .key_by(|price| price.0)
                .selection(&self.selection, Note::Select)
                .accessible_name(Text::verbatim("List"))
                .height(Length::Fixed(80.0)),
            table(prices, [table_column(Text::verbatim("Price"), words)])
                .key_by(|price| price.0)
                .selection(&self.selection, Note::Select)
                .accessible_name(Text::verbatim("Table"))
                .height(Length::Fixed(80.0)),
        ])
    }

    fn run(&mut self, command: Note, _: &mut Cx<Prices>) {
        if let Note::Select(change) = command {
            self.selection.apply(change);
            HELD.with_borrow_mut(|held| {
                held.selected = self.selection.only().copied().into_iter().collect();
            });
        }
    }
}

#[test]
fn items_that_are_no_keys_are_keyed_by_a_part_of_them() {
    let mut app = TestApp::showing(Prices { selection: Selection::default() });
    app.click(Role::ListItem, "0.1");
    assert_eq!(held().selected, [2]);
    app.click(Role::RowHeader, "2.5");
    assert_eq!(held().selected, [1]);
}
