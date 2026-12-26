// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renaming a list's row in place (`.edit_row`), as the person does it:
//! F2, the standard Rename from the palette, a click on the text of a
//! selected row after a pause, and `cx.edit_row` open a field over the
//! row's name; Enter, a click outside and the focus leaving rename the
//! item with one command, Escape keeps its name, and the app's refusal
//! keeps the field open with its reason.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use super::{Selection, SelectionChange, list};
use crate::access::Role;
use crate::controls::button;
use crate::layout::Vector;
use crate::testing::{Announcement, TestApp};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Keys, Text, col,
    context_menu, menu, row, text,
};

thread_local! {
    /// The titles the app was asked to give its tasks, in order.
    static RETITLED: RefCell<Vec<(u32, String)>> = const { RefCell::new(Vec::new()) };
}

/// The titles the app was asked to give its tasks since this was last
/// asked, in order.
fn retitled() -> Vec<(u32, String)> {
    RETITLED.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Task {
    Select(SelectionChange<u32>),
    SetTitle {
        task: u32,
        title: String,
    },
    /// Adds a task and starts renaming it.
    New,
    /// Starts renaming the selected task: the one line of the menu.
    Edit,
    Remove(u32),
    /// Counts one more change in the heading, so the view is built again.
    Touch,
    /// Moves the focus to the New Task button.
    FocusNew,
    Fold(Keys<u8>),
}

impl Commands for Task {
    fn id(&self) -> &'static str {
        match self {
            Task::Select(_) => "task.select",
            Task::SetTitle { .. } => "task.set-title",
            Task::New => "task.new",
            Task::Edit => "task.edit",
            Task::Remove(_) => "task.remove",
            Task::Touch => "task.touch",
            Task::Fold(_) => "task.fold",
            Task::FocusNew => "task.focus-new",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Task::Select(_) | Task::Fold(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Task::Select(_) => "Select",
            Task::SetTitle { .. } => "Rename Task",
            Task::New => "New Task",
            Task::Edit => "Edit Task",
            Task::Remove(_) => "Remove Task",
            Task::Touch => "Touch",
            Task::Fold(_) => "Fold",
            Task::FocusNew => "Focus New Task",
        }))
    }
}

/// A shopping list whose tasks are renamed in place.
struct Tasks {
    ids: Keys<u32>,
    titles: HashMap<u32, String>,
    selection: Selection<u32>,
    /// How many times the heading changed.
    touched: u32,
    /// With sections of ten, the ones the app holds folded.
    folded: Option<Keys<u8>>,
}

impl Tasks {
    /// Milk, Eggs and Flour, then items numbered from 4 up to `count`.
    fn new(count: u32) -> Tasks {
        retitled();
        let first = ["Milk", "Eggs", "Flour"];
        let title = |id: u32| match first.get(id as usize - 1) {
            Some(title) => (*title).to_owned(),
            None => format!("Item {id}"),
        };
        Tasks {
            ids: (1..=count).collect(),
            titles: (1..=count).map(|id| (id, title(id))).collect(),
            selection: Selection::default(),
            touched: 0,
            folded: None,
        }
    }

    fn sections(&self) -> Vec<(u8, usize)> {
        let count = self.ids.len();
        (0..count.div_ceil(10)).map(|at| (at as u8, (count - at * 10).min(10))).collect()
    }

    fn ids(&self) -> Keys<u32> {
        self.ids.clone()
    }

    /// The title a task's field opens holding.
    // `.edit_row` calls a method of the component with the key by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn title_of(&self, task: &u32) -> Text {
        Text::data(&self.titles[task])
    }
}

impl Component for Tasks {
    type Command = Task;

    fn view(&self) -> Element<Task> {
        // The title takes its own width, so a click may land beside it.
        let tasks =
            list(Tasks::ids, |tasks: &Tasks, task: &u32| row![text(tasks.titles[task].clone())])
                .selection(&self.selection, Task::Select)
                .edit_row(Tasks::title_of, |task, title| Task::SetTitle { task, title })
                .row_name(Tasks::title_of);
        let tasks = match &self.folded {
            Some(folded) => tasks
                .sections(Tasks::sections, |_: &Tasks, at: &u8| text(format!("Aisle {at}")))
                .collapsible()
                .collapsed(folded, Task::Fold)
                .accessible_name(Text::verbatim("Tasks"))
                .id("tasks"),
            None => tasks.accessible_name(Text::verbatim("Tasks")).id("tasks"),
        };
        let new = button(Task::New).id("new");
        col![text(format!("Shopping, changed {} times", self.touched)), tasks, new]
            .context_menu(context_menu![menu::item(Task::Edit)])
    }

    fn command_state(&self, command: &Task) -> CommandState {
        match command {
            Task::SetTitle { title, .. } if title.trim().is_empty() => {
                CommandState::unavailable(Text::verbatim("A task needs a title"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Task, cx: &mut Cx<Tasks>) {
        match command {
            Task::Select(change) => self.selection.apply(change),
            Task::SetTitle { task, title } => {
                RETITLED.with_borrow_mut(|retitled| retitled.push((task, title.clone())));
                let Some(kept) = self.titles.get_mut(&task) else { return };
                let before = std::mem::replace(kept, title);
                cx.undo(Task::SetTitle { task, title: before });
            }
            Task::New => {
                let task = self.ids.iter().max().map_or(1, |last| last + 1);
                self.ids = self.ids.iter().copied().chain([task]).collect();
                self.titles.insert(task, "New task".to_owned());
                cx.edit_row("tasks", task);
            }
            Task::Edit => {
                let chosen = self.ids.iter().find(|id| self.selection.contains(id));
                cx.edit_row("tasks", *chosen.expect("a task is selected"));
            }
            Task::Remove(task) => {
                self.ids = self.ids.iter().copied().filter(|id| *id != task).collect();
            }
            Task::Touch => self.touched += 1,
            Task::Fold(folded) => self.folded = Some(folded),
            Task::FocusNew => cx.focus("new"),
        }
    }
}

/// The shopping list, with the keyboard on the row of "Milk".
fn showing() -> TestApp {
    showing_many(3)
}

/// The shopping list of `count` tasks, with the keyboard on the row of
/// "Milk".
fn showing_many(count: u32) -> TestApp {
    let mut app = TestApp::showing(Tasks::new(count));
    app.resize(400, 300);
    app.click(Role::ListItem, "Milk");
    app
}

/// Whether the screen reader's focus is on the element of `role` named
/// `name`.
fn focus_on(app: &mut TestApp, role: Role, name: &str) -> bool {
    let wanted = app.find(role, name).id();
    app.focused().is_some_and(|focused| focused.id() == wanted)
}

/// Clicks the title at the start of the row named `name`, where the
/// middle of the row is beside it.
fn click_title(app: &mut TestApp, name: &str) {
    let [x, y, _, height] = app.find(Role::ListItem, name).place().expect("the row shows");
    let at = (f64::from(x) + 4.0, f64::from(y) + f64::from(height) / 2.0);
    app.press_at(at);
    app.release_at(at);
}

/// What the app had the screen reader say, in order.
fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

/// How long the tests wait for a click to count as a pause after the
/// last: longer than a double-click.
const PAUSE: Duration = Duration::from_millis(600);

#[test]
fn f2_opens_a_field_holding_the_rows_name_all_selected_with_the_focus() {
    let mut app = showing();
    app.press("F2");
    let field = app.find(Role::TextField, "Rename");
    assert_eq!(field.value(), "Milk");
    assert!(focus_on(&mut app, Role::TextField, "Rename"));
    // The whole name is selected, so typing replaces it.
    app.type_text("Bread");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bread");
    assert_eq!(retitled(), [], "typing changes only the draft");
}

#[test]
fn the_reader_hears_rename_and_the_rows_name_as_the_field_opens() {
    let mut app = showing();
    app.press("F2");
    let focused = app.focused().expect("the field has the focus");
    let id = focused.id();
    assert_eq!(focused.value(), "Milk");
    assert_eq!(app.find(Role::TextField, "Rename").id(), id);
    // The row being renamed keeps its name and its place for the reader.
    assert_eq!(app.find(Role::ListItem, "Milk").position(), Some((1, 3)));
}

#[test]
fn a_row_in_a_section_the_app_folded_is_not_renamed() {
    let mut app = TestApp::showing(Tasks { folded: Some(Keys::new()), ..Tasks::new(15) });
    app.resize(400, 300);
    app.click(Role::ListItem, "Milk");
    app.run(Task::Fold(Keys::from([0])));
    app.expect_none(Role::ListItem, "Milk");
    assert!(focus_on(&mut app, Role::Heading, "Aisle 0"), "the header stands for its rows");
    app.press("F2");
    app.run(Task::Fold(Keys::new()));
    app.expect_none(Role::TextField, "Rename");
    // Its row is the keyboard's again once it shows.
    app.press("F2");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Milk");
}

#[test]
fn a_rename_chosen_in_a_menu_has_the_focus_in_its_field_and_not_where_the_menu_opened() {
    let mut app = showing();
    for by_keyboard in [true, false] {
        if by_keyboard {
            app.press("Shift+F10 Enter");
        } else {
            app.right_click(Role::ListItem, "Bread");
            app.click(Role::MenuItem, "Edit Task");
        }
        assert!(focus_on(&mut app, Role::TextField, "Rename"), "by keyboard: {by_keyboard}");
        app.type_text(if by_keyboard { "Bread" } else { "Oats" });
        app.press("Enter");
    }
    assert_eq!(retitled(), [(1, "Bread".to_owned()), (1, "Oats".to_owned())]);
    assert!(focus_on(&mut app, Role::ListItem, "Oats"));
}

#[test]
fn enter_renames_the_item_once_and_gives_the_focus_back_to_its_row() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Enter");
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
    app.expect_none(Role::TextField, "Rename");
    assert!(focus_on(&mut app, Role::ListItem, "Bread"));
    app.press("Enter");
    assert_eq!(retitled(), [], "the field is gone and sends nothing more");
}

#[test]
fn the_standard_rename_from_the_palette_opens_the_field() {
    let mut app = showing();
    app.press("Ctrl+Shift+P");
    app.type_text("rename");
    app.expect(Role::ListItem, "Rename");
    app.press("Enter");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Milk");
    assert!(focus_on(&mut app, Role::TextField, "Rename"));
}

#[test]
fn a_click_on_the_text_of_a_selected_row_after_a_pause_opens_the_field() {
    let mut app = showing();
    app.advance(PAUSE);
    click_title(&mut app, "Milk");
    // The field waits out the time of a double-click.
    app.expect_none(Role::TextField, "Rename");
    app.advance(PAUSE);
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Milk");
    assert!(focus_on(&mut app, Role::TextField, "Rename"));
}

#[test]
fn a_click_beside_the_text_on_a_row_not_selected_or_a_double_click_opens_no_field() {
    let mut app = showing();
    app.advance(PAUSE);
    app.click(Role::ListItem, "Milk");
    app.advance(PAUSE);
    // A click beside the title only selects.
    app.expect_none(Role::TextField, "Rename");
    click_title(&mut app, "Eggs");
    app.advance(PAUSE);
    // The first click only selects.
    app.expect_none(Role::TextField, "Rename");
    app.advance(PAUSE);
    click_title(&mut app, "Eggs");
    click_title(&mut app, "Eggs");
    app.advance(PAUSE);
    // A double-click activates the row.
    app.expect_none(Role::TextField, "Rename");
}

#[test]
fn cx_edit_row_after_new_opens_the_new_rows_field() {
    let mut app = showing();
    app.click(Role::Button, "New Task");
    let field = app.find(Role::TextField, "Rename");
    assert_eq!(field.value(), "New task");
    assert!(focus_on(&mut app, Role::TextField, "Rename"));
    app.type_text("Butter");
    app.press("Enter");
    assert_eq!(retitled(), [(4, "Butter".to_owned())]);
    app.expect(Role::ListItem, "Butter");
}

#[test]
fn a_click_outside_the_field_renames_the_item() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.click(Role::Label, "Shopping, changed 0 times");
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
    app.expect_none(Role::TextField, "Rename");
    assert!(focus_on(&mut app, Role::ListItem, "Bread"));
}

#[test]
fn the_focus_leaving_the_field_renames_the_item_and_stays_where_it_went() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Tab");
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
    app.expect_none(Role::TextField, "Rename");
    assert!(focus_on(&mut app, Role::Button, "New Task"));
}

#[test]
fn a_command_that_moves_the_focus_away_renames_the_item() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.run(Task::FocusNew);
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
    app.expect_none(Role::TextField, "Rename");
    assert!(focus_on(&mut app, Role::Button, "New Task"));
}

#[test]
fn an_unchanged_name_sends_nothing() {
    let mut app = showing();
    app.press("F2");
    app.press("Enter");
    assert_eq!(retitled(), []);
    app.expect_none(Role::TextField, "Rename");
    app.press("F2");
    app.type_text("Milk");
    app.press("Tab");
    assert_eq!(retitled(), [], "the name typed again is no change");
}

#[test]
fn a_refused_name_keeps_the_field_open_with_the_reason() {
    let mut app = showing();
    app.press("F2");
    app.press("Backspace");
    app.press("Enter");
    assert_eq!(retitled(), []);
    let field = app.find(Role::TextField, "Rename");
    assert_eq!(field.description(), "A task needs a title");
    assert!(focus_on(&mut app, Role::TextField, "Rename"));
    assert!(said(&mut app).iter().any(|words| words == "A task needs a title"));
    app.type_text("Eggs");
    app.press("Enter");
    assert_eq!(retitled(), [(1, "Eggs".to_owned())]);
    app.expect_none(Role::TextField, "Rename");
}

#[test]
fn escape_drops_the_draft_sends_nothing_and_gives_the_focus_back_to_the_row() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Escape");
    assert_eq!(retitled(), []);
    app.expect_none(Role::TextField, "Rename");
    assert!(focus_on(&mut app, Role::ListItem, "Milk"));
    app.press("F2");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Milk", "the draft is gone");
}

#[test]
fn a_rename_is_one_undo_step() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Enter");
    assert_eq!(app.undo_names(), ["Undo Rename Task"]);
    app.press("Ctrl+Z");
    app.expect(Role::ListItem, "Milk");
    app.expect_none(Role::ListItem, "Bread");
}

#[test]
fn undo_in_a_draft_takes_back_its_typing_and_leaves_the_window_s_steps() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Enter");
    app.press("F2");
    app.type_text("Rye");
    app.press("Ctrl+Z");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bread");
    assert_eq!(app.undo_names(), ["Undo Rename Task"], "the rename before stays");
    app.press("Ctrl+Shift+Z");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Rye");
    app.press("Enter");
    assert_eq!(retitled(), [(1, "Bread".to_owned()), (1, "Rye".to_owned())]);
}

#[test]
fn typing_after_the_caret_moves_is_a_draft_step_of_its_own() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Home");
    app.type_text("Rye ");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Rye Bread");
    app.press("Ctrl+Z");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bread");
    app.press("Ctrl+Z");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Milk");
}

#[test]
fn undo_in_a_draft_with_nothing_typed_says_so_and_takes_back_nothing() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.press("Enter");
    app.press("F2");
    said(&mut app);
    app.press("Ctrl+Z");
    assert!(said(&mut app).contains(&"There is nothing to undo.".to_owned()));
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bread");
    assert_eq!(app.undo_names(), ["Undo Rename Task"]);
}

#[test]
fn a_rebuilt_view_keeps_the_draft_and_its_cursor() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bre");
    app.run(Task::Touch);
    app.expect(Role::Label, "Shopping, changed 1 times");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bre");
    app.type_text("ad");
    app.press("Enter");
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
}

#[test]
fn scrolling_the_list_keeps_the_field_and_its_draft() {
    let mut app = showing_many(200);
    app.press("F2");
    app.type_text("Bre");
    app.scroll(Role::List, "Tasks", Vector::new(0.0, 2_000.0));
    // The rows around Milk are gone, and the field stays with the keyboard.
    app.expect_none(Role::ListItem, "Eggs");
    app.scroll(Role::List, "Tasks", Vector::new(0.0, -2_000.0));
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bre");
    assert!(focus_on(&mut app, Role::TextField, "Rename"));
    app.type_text("ad");
    app.press("Enter");
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
}

#[test]
fn the_readers_cursor_moving_through_other_rows_keeps_the_draft() {
    let mut app = showing_many(200);
    app.press("F2");
    app.type_text("Bre");
    // The reader reads on down the list: each step brings the last row it
    // knows into sight, which moves the list and not the keyboard's focus.
    for _ in 0..12 {
        let last = app.find(Role::List, "Tasks").items().pop().expect("the list describes rows");
        app.find(Role::ListItem, &last).perform(crate::access::Action::ScrollIntoView);
    }
    let rows = app.find(Role::List, "Tasks").items();
    assert!(!rows.iter().any(|name| name == "Eggs"), "the list moved far from where it began");
    assert!(
        rows.iter().any(|name| name == "Rename" || name == "Milk"),
        "the row being renamed is still among the rows the list describes: {rows:?}"
    );
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Bre");
    assert!(focus_on(&mut app, Role::TextField, "Rename"), "the keyboard's focus did not move");
    app.type_text("ad");
    app.press("Enter");
    assert_eq!(retitled(), [(1, "Bread".to_owned())]);
}

#[test]
fn a_row_that_leaves_the_items_drops_its_draft() {
    let mut app = showing();
    app.press("F2");
    app.type_text("Bread");
    app.run(Task::Remove(1));
    app.expect_none(Role::TextField, "Rename");
    app.expect_none(Role::ListItem, "Milk");
    app.press("Tab");
    assert_eq!(retitled(), [], "the draft of a row that is gone sends nothing");
    // No renaming is left open: another row renames as ever.
    app.click(Role::ListItem, "Eggs");
    app.press("F2");
    assert_eq!(app.find(Role::TextField, "Rename").value(), "Eggs");
}

#[test]
fn the_row_whose_name_was_typed_is_renamed_however_far_it_is() {
    // The search among so many goes on as F2 comes, which waits for it: the
    // row comes into sight and has its field in one frame.
    for count in [2_000, 200_000] {
        let mut app = showing_many(count);
        let name = format!("Item {}", count - 1_001);
        app.type_text(&name);
        app.press("F2");
        assert_eq!(app.find(Role::TextField, "Rename").value(), name);
        assert!(focus_on(&mut app, Role::TextField, "Rename"), "among {count}");
    }
}

#[test]
fn a_field_keeps_the_keyboard_as_the_rows_before_it_scroll_away() {
    let mut app = showing_many(200);
    app.click(Role::ListItem, "Item 6");
    app.press("F2");
    app.type_text("Leeks");
    for step in [60.0, 60.0, 60.0, 2_000.0, -2_000.0, -100.0] {
        app.scroll(Role::List, "Tasks", Vector::new(0.0, step));
        assert_eq!(app.find(Role::TextField, "Rename").value(), "Leeks", "{step}");
        assert!(focus_on(&mut app, Role::TextField, "Rename"), "{step}");
    }
}
