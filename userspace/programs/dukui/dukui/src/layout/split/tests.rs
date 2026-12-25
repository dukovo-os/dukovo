// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Splits driven as a person drives them: the handle with the pointer and
//! the keyboard, panes that collapse, F6, the sizes that last, and the
//! stack a split becomes in a compact room.

use super::{DIVIDER, KEY_STEP, MOST_PANES, MOST_SPLITS, PaneSpec, RAIL, Sizes, distribute};
use super::{Splits, keep, pane, sizes, split};
use crate::access::{Action, Role};
use crate::command::SetsValue;
use crate::keep::{KindPlace, Place};
use crate::key::ElementKey;
use crate::layout::{Length, Vector};
use crate::testing::{Ending, TestApp};
use crate::widget::Direction;
use crate::{
    App, Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Part, Text,
    button, col, part, text,
};

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Folders,
    Notes,
    Detail,
    Show(usize),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Folders => "split.folders",
            Cmd::Notes => "split.notes",
            Cmd::Detail => "split.detail",
            Cmd::Show(_) => "split.show",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Folders => "Open folder",
            Cmd::Notes => "Open note",
            Cmd::Detail => "Open detail",
            Cmd::Show(_) => "Show",
        }))
    }
}

impl SetsValue<usize> for Cmd {
    fn with_value(self, value: usize) -> Cmd {
        match self {
            Cmd::Show(_) => Cmd::Show(value),
            other => panic!("{other:?} has no pane"),
        }
    }
}

/// What a test's window shows: the panes it asks for.
#[derive(Clone, Copy)]
struct Layout {
    id: &'static str,
    /// The folders pane folds and has a smallest width of 80.
    collapsible: bool,
    /// A third pane, the detail.
    detail: bool,
    /// The compact room's pane, when the split has one.
    compact: Option<usize>,
}

struct Window {
    layout: Layout,
    pane: usize,
}

impl Window {
    fn showing(layout: Layout) -> TestApp {
        let mut app = TestApp::showing(Window { layout, pane: 0 });
        app.resize(601, 300);
        app.settle();
        app
    }
}

impl Component for Window {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let Layout { id, collapsible, detail, compact } = self.layout;
        let folders = pane(button(Cmd::Folders)).min_width(80.0).title(Text::verbatim("Folders"));
        let folders = if collapsible { folders.collapsible() } else { folders };
        let notes = pane(button(Cmd::Notes)).min_width(120.0).title(Text::verbatim("Notes"));
        let mut panes = vec![folders.into_element(), notes.into_element()];
        if detail {
            panes.push(
                pane(button(Cmd::Detail))
                    .min_width(60.0)
                    .title(Text::verbatim("Detail"))
                    .into_element(),
            );
        }
        let split = split(panes).id(id);
        match compact {
            Some(_) => split.compact_pane(self.pane, Cmd::Show).into_element(),
            None => split.into_element(),
        }
    }

    fn run(&mut self, command: Cmd, _: &mut Cx<Window>) {
        if let Cmd::Show(pane) = command {
            self.pane = pane;
        }
    }
}

const LAYOUT: Layout = Layout { id: "split", collapsible: false, detail: false, compact: None };

fn with_id(id: &'static str) -> Layout {
    Layout { id, ..LAYOUT }
}

fn handle(app: &mut TestApp) -> (f64, f64) {
    app.middle_of(Role::Separator, "Resize panes")
}

fn focus_handle(app: &mut TestApp) {
    app.find(Role::Separator, "Resize panes").perform(Action::Focus);
}

fn width_of(app: &mut TestApp, name: &str) -> i32 {
    app.find(Role::Group, name).place().expect("the pane shows")[2]
}

fn spec(min: f64, width: Length) -> PaneSpec {
    PaneSpec { min, width, fits: false, collapsible: false, title: None }
}

#[test]
fn panes_without_a_length_share_the_room_beside_one_divider() {
    let specs = [spec(0.0, Length::Shrink), spec(0.0, Length::Shrink)];
    assert_eq!(distribute(201.0, &specs, &Sizes::default()), [100.0, 100.0]);
}

#[test]
fn a_fixed_pane_keeps_its_width_and_the_others_share_the_rest() {
    let specs =
        [spec(0.0, Length::Fixed(80.0)), spec(0.0, Length::Fill), spec(0.0, Length::Share(2))];
    let widths = distribute(282.0, &specs, &Sizes::default());
    assert_eq!(widths, [80.0, 66.666_666_666_666_67, 133.333_333_333_333_34]);
}

#[test]
fn a_share_never_goes_below_the_panes_smallest_width() {
    let specs = [spec(150.0, Length::Fill), spec(0.0, Length::Fill)];
    assert_eq!(distribute(201.0, &specs, &Sizes::default())[0], 150.0);
}

#[test]
fn stored_widths_that_fill_the_room_give_the_last_pane_the_slack() {
    let specs = [spec(0.0, Length::Fill), spec(0.0, Length::Fill)];
    let stored = Sizes { wanted: vec![Some(60.0), Some(100.0)], ..Sizes::default() };
    assert_eq!(distribute(301.0, &specs, &stored), [60.0, 240.0]);
    assert_eq!(distribute(101.0, &specs, &stored), [60.0, 40.0]);
}

#[test]
fn room_left_over_goes_to_the_last_pane_that_fills_before_one_of_a_fixed_width() {
    let specs = [spec(0.0, Length::Fill), spec(0.0, Length::Fixed(50.0))];
    let stored = Sizes { wanted: vec![Some(100.0), Some(60.0)], ..Sizes::default() };
    assert_eq!(distribute(301.0, &specs, &stored), [240.0, 60.0]);
}

#[test]
fn a_narrow_room_takes_the_width_from_the_last_pane_first_down_to_its_smallest() {
    let specs = [spec(50.0, Length::Fixed(100.0)), spec(40.0, Length::Fixed(100.0))];
    assert_eq!(distribute(131.0, &specs, &Sizes::default()), [90.0, 40.0]);
    let widths = distribute(61.0, &specs, &Sizes::default());
    assert_eq!(widths, [50.0, 40.0], "the room is less than the smallest widths together");
}

#[test]
fn a_collapsed_pane_is_a_rail_and_its_neighbor_takes_the_room() {
    let specs = [spec(80.0, Length::Fill), spec(0.0, Length::Fill)];
    let stored = Sizes { collapsed: vec![true], ..Sizes::default() };
    assert_eq!(distribute(301.0, &specs, &stored), [RAIL, 300.0 - RAIL]);
}

#[test]
fn a_handle_moves_within_both_panes_smallest_widths_and_says_how_far_it_was_pushed() {
    let least = [80.0, 120.0];
    let mut stored = Sizes { laid: vec![100.0, 200.0], ..Sizes::default() };
    assert_eq!(stored.moved(&least, 0, 30.0), 0.0);
    assert_eq!(stored.wanted, [Some(130.0), Some(170.0)]);
    stored.laid = vec![130.0, 170.0];
    assert_eq!(stored.moved(&least, 0, 100.0), 50.0, "120 is the right pane's smallest width");
    assert_eq!(stored.wanted, [Some(180.0), Some(120.0)]);
    stored.laid = vec![180.0, 120.0];
    assert_eq!(stored.moved(&least, 0, -150.0), -50.0);
    assert_eq!(stored.wanted, [Some(80.0), Some(220.0)]);
}

#[test]
fn the_table_keeps_a_bounded_number_of_splits_and_panes() {
    let key = ElementKey::new("wide");
    keep(&key, |kept| kept.set_wanted(MOST_PANES + 20, 1.0));
    assert_eq!(sizes(&key).wanted.len(), MOST_PANES);
    for number in 0..MOST_SPLITS + 10 {
        keep(&ElementKey::new(("many", number)), |kept| kept.set_wanted(0, 1.0));
    }
    let count = crate::keep::with_splits(|table| table.sizes.len());
    assert_eq!(count, MOST_SPLITS);
    assert_eq!(sizes(&ElementKey::new(("many", MOST_SPLITS + 9))).wanted, [Some(1.0)]);
    assert_eq!(sizes(&key), Sizes::default(), "the first split kept went first");
    assert_eq!(sizes(&ElementKey::new(("many", 9_usize))), Sizes::default());
    assert_eq!(sizes(&ElementKey::new(("many", 10_usize))).wanted, [Some(1.0)]);
}

#[test]
fn a_full_table_gives_up_the_split_written_longest_ago() {
    let many = |number: usize| ElementKey::new(("many", number));
    for number in 0..MOST_SPLITS {
        keep(&many(number), |kept| kept.set_wanted(0, 1.0));
    }
    keep(&many(0), |kept| kept.set_wanted(0, 2.0));
    keep(&many(MOST_SPLITS), |kept| kept.set_wanted(0, 3.0));
    assert_eq!(sizes(&many(MOST_SPLITS)).wanted, [Some(3.0)], "a split past the cap is kept");
    assert_eq!(sizes(&many(0)).wanted, [Some(2.0)], "one written again stays");
    assert_eq!(sizes(&many(1)), Sizes::default(), "the one written longest ago goes");
}

#[test]
fn a_split_places_its_panes_side_by_side_with_a_divider_between() {
    let mut app = Window::showing(with_id("places"));
    let (folders, notes) = (width_of(&mut app, "Folders"), width_of(&mut app, "Notes"));
    assert_eq!(folders + notes + DIVIDER as i32, 601);
    assert_eq!(folders, 300);
}

#[test]
fn the_handle_reads_as_a_separator_with_the_width_of_the_pane_before_it() {
    let mut app = Window::showing(with_id("reader"));
    let separator = app.find(Role::Separator, "Resize panes");
    assert_eq!(separator.value(), "300");
}

#[test]
fn the_handles_grab_strip_is_eight_points_wide_over_the_divider() {
    let mut app = Window::showing(with_id("strip"));
    let [x, _, width, height] = app.find(Role::Separator, "Resize panes").place().unwrap();
    assert_eq!(width, 8);
    assert!((x + 4 - 300).abs() <= 1, "the strip is centered on the divider: {x}");
    assert_eq!(height, 300);
}

#[test]
fn dragging_the_handle_resizes_both_panes() {
    let mut app = Window::showing(with_id("drag"));
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(50.0, 0.0));
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 350);
    assert_eq!(width_of(&mut app, "Notes"), 250);
}

#[test]
fn a_drag_stops_at_the_smallest_width_of_the_pane_that_shrinks() {
    let mut app = Window::showing(with_id("stops"));
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(400.0, 0.0));
    app.settle();
    assert_eq!(width_of(&mut app, "Notes"), 120);
    assert_eq!(width_of(&mut app, "Folders"), 480);
}

#[test]
fn a_drag_past_the_smallest_width_of_a_collapsible_pane_folds_it_to_a_rail() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("folds") });
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(-280.0, 0.0));
    app.settle();
    app.expect_none(Role::Group, "Folders");
    app.expect_none(Role::Button, "Open folder");
    let rail = app.find(Role::Button, "Folders");
    assert!(rail.place().is_some());
    assert!(!app.find(Role::Separator, "Resize panes").is_expanded());
}

#[test]
fn in_a_language_read_from_the_right_a_drag_toward_the_right_narrows_the_first_pane() {
    let mut app = Window::showing(with_id("mirror-drag"));
    app.set_direction(Direction::RightToLeft);
    app.settle();
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(50.0, 0.0));
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 250);
    assert_eq!(width_of(&mut app, "Notes"), 350);
}

#[test]
fn a_pane_that_is_not_collapsible_never_folds() {
    let mut app = Window::showing(with_id("sturdy"));
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(-290.0, 0.0));
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 80);
}

#[test]
fn a_double_click_on_the_handle_folds_a_collapsible_pane_and_the_next_one_opens_it() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("double") });
    app.double_click(Role::Separator, "Resize panes");
    app.settle();
    app.expect_none(Role::Button, "Open folder");
    app.double_click(Role::Separator, "Resize panes");
    app.settle();
    app.expect(Role::Button, "Open folder");
}

#[test]
fn enter_on_the_focused_handle_folds_and_opens_a_collapsible_pane() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("enter") });
    focus_handle(&mut app);
    app.press("Enter");
    app.settle();
    app.expect_none(Role::Button, "Open folder");
    assert_eq!(width_of(&mut app, "Notes"), 601 - 28 - 1);
    app.press("Enter");
    app.settle();
    app.expect(Role::Button, "Open folder");
    assert_eq!(width_of(&mut app, "Folders"), 300);
}

#[test]
fn a_pane_unfolded_in_a_window_opens_unfolded_in_the_next_of_its_kind() {
    let key = ElementKey::new("panes");
    let mut kind = KindPlace::default();
    for folded in [true, false] {
        let mut splits = Splits::from_saved(kind.place().splits);
        splits.keep(&key, |sizes| sizes.set_collapsed(0, folded));
        kind.follow(&Place { splits: splits.to_save(), ..Place::default() });
        let next = Splits::from_saved(kind.place().splits);
        assert_eq!(next.get(&key).is_collapsed(0), folded);
    }
    let mut untouched = Splits::default();
    untouched.keep(&key, |sizes| sizes.laid = vec![100.0, 200.0]);
    assert!(untouched.to_save().is_empty(), "a layout alone is nothing to keep");
}

#[test]
fn enter_on_a_handle_between_panes_that_do_not_fold_does_nothing() {
    let mut app = Window::showing(with_id("fixed"));
    focus_handle(&mut app);
    app.press("Enter");
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 300);
}

#[test]
fn clicking_the_rail_of_a_folded_pane_opens_it() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("rail") });
    focus_handle(&mut app);
    app.press("Enter");
    app.settle();
    app.click(Role::Button, "Folders");
    app.settle();
    app.expect(Role::Button, "Open folder");
}

#[test]
fn dragging_the_handle_of_a_folded_pane_opens_it_again() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("reopen") });
    focus_handle(&mut app);
    app.press("Enter");
    app.settle();
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(40.0, 0.0));
    app.settle();
    app.expect(Role::Button, "Open folder");
}

#[test]
fn the_arrow_keys_move_the_focused_handle_sixteen_points() {
    let mut app = Window::showing(with_id("arrows"));
    focus_handle(&mut app);
    app.press("Right");
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 300 + KEY_STEP as i32);
    app.press("Left");
    app.press("Left");
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 300 - KEY_STEP as i32);
}

#[test]
fn in_a_language_read_from_the_right_the_right_arrow_narrows_the_first_pane() {
    let mut app = Window::showing(with_id("mirror"));
    app.set_direction(Direction::RightToLeft);
    app.settle();
    focus_handle(&mut app);
    app.press("Right");
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 300 - KEY_STEP as i32);
}

#[test]
fn the_screen_reader_can_step_the_handle_and_set_its_value() {
    let mut app = Window::showing(with_id("reader-steps"));
    app.find(Role::Separator, "Resize panes").perform(Action::Increment);
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 316);
    app.find(Role::Separator, "Resize panes").perform(Action::SetValue(200.0));
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 200);
}

#[test]
fn the_handle_takes_the_focus_with_tab_after_the_panes_controls() {
    let mut app = Window::showing(with_id("tab"));
    assert_eq!(app.focused().unwrap().text(), "Open folder");
    app.press("Tab");
    assert_eq!(app.focused().unwrap().text(), "Open note");
    app.press("Tab");
    assert_eq!(app.focused().unwrap().text(), "Resize panes");
}

#[test]
fn f6_moves_the_focus_from_pane_to_pane_and_shift_f6_back() {
    let mut app = Window::showing(Layout { detail: true, ..with_id("f6") });
    assert_eq!(app.focused().unwrap().text(), "Open folder");
    app.press("F6");
    assert_eq!(app.focused().unwrap().text(), "Open note");
    app.press("F6");
    assert_eq!(app.focused().unwrap().text(), "Open detail");
    app.press("Shift+F6");
    assert_eq!(app.focused().unwrap().text(), "Open note");
    app.press("Shift+F6");
    assert_eq!(app.focused().unwrap().text(), "Open folder");
}

#[test]
fn the_sizes_a_person_chose_are_there_the_next_time_the_app_runs() {
    let app =
        |id| App::new("org.example.panes").window(move || Window { layout: with_id(id), pane: 0 });
    let mut first = Window::showing(with_id("lasting"));
    let from = handle(&mut first);
    first.drag_by(from, Vector::new(-100.0, 0.0));
    first.settle();
    assert_eq!(width_of(&mut first, "Folders"), 200);
    let mut again = first.restarted(Ending::Quit, app("lasting"));
    assert_eq!(width_of(&mut again, "Folders"), 200);
    let mut other = again.restarted(Ending::Quit, app("another"));
    assert_eq!(width_of(&mut other, "Folders"), 300);
}

#[test]
fn a_window_resized_keeps_the_chosen_width_and_the_last_pane_takes_the_change() {
    let mut app = Window::showing(with_id("resized"));
    let from = handle(&mut app);
    app.drag_by(from, Vector::new(-100.0, 0.0));
    app.resize(800, 300);
    app.settle();
    assert_eq!(width_of(&mut app, "Folders"), 200);
    assert_eq!(width_of(&mut app, "Notes"), 599);
}

#[test]
fn a_third_pane_has_a_handle_of_its_own_that_leaves_the_first_pane_alone() {
    let mut app = Window::showing(Layout { detail: true, ..with_id("three") });
    for _ in 0..3 {
        app.press("Tab");
    }
    assert_eq!(app.focused().unwrap().text(), "Resize panes");
    let folders = width_of(&mut app, "Folders");
    app.press("Right");
    app.settle();
    let grown = width_of(&mut app, "Folders") - folders;
    assert!((15..=17).contains(&grown), "the first handle widened the first pane by {grown}");
    app.press("Tab");
    app.press("Right");
    app.settle();
    let again = width_of(&mut app, "Folders") - folders;
    assert_eq!(again, grown, "the second handle leaves the first pane alone");
}

#[test]
fn in_a_compact_room_a_split_shows_one_pane_with_a_back_to_the_pane_before() {
    let layout = Layout { compact: Some(1), ..with_id("compact") };
    let mut app = TestApp::showing(Window { layout, pane: 1 });
    app.resize(400, 300);
    app.settle();
    app.expect(Role::Button, "Open note");
    app.expect_none(Role::Button, "Open folder");
    app.expect(Role::Button, "Back to Folders");
    app.click(Role::Button, "Back to Folders");
    app.settle();
    app.expect(Role::Button, "Open folder");
    app.expect_none(Role::Button, "Open note");
    app.expect_none(Role::Button, "Back");
}

#[test]
fn in_a_regular_room_a_split_with_a_compact_pane_shows_every_pane() {
    let layout = Layout { compact: Some(1), ..with_id("regular") };
    let mut app = TestApp::showing(Window { layout, pane: 1 });
    app.resize(800, 300);
    app.settle();
    app.expect(Role::Button, "Open folder");
    app.expect(Role::Button, "Open note");
    app.expect_none(Role::Button, "Back to Folders");
}

#[test]
fn a_window_that_narrows_becomes_a_stack_and_one_that_widens_a_split_again() {
    let layout = Layout { compact: Some(1), ..with_id("narrowing") };
    let mut app = TestApp::showing(Window { layout, pane: 1 });
    app.resize(800, 300);
    app.settle();
    app.resize(400, 300);
    app.settle();
    app.expect_none(Role::Button, "Open folder");
    app.resize(800, 300);
    app.settle();
    app.expect(Role::Button, "Open folder");
}

#[test]
fn a_pane_without_a_title_is_named_by_its_number_in_a_compact_room() {
    let mut app = TestApp::showing(CompactUntitled);
    app.resize(400, 300);
    app.settle();
    app.expect(Role::Heading, "Pane 2");
    app.expect(Role::Button, "Back to Pane 1");
}

/// A split whose first pane folds, and whose panes have no titles.
struct FoldsUntitled;

impl Component for FoldsUntitled {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let folders = pane(button(Cmd::Folders)).min_width(80.0).collapsible();
        split([folders.into_element(), button(Cmd::Notes).into_element()])
            .id("folds-untitled")
            .into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<FoldsUntitled>) {}
}

#[test]
fn a_folded_pane_without_a_title_is_read_by_its_number() {
    let mut app = TestApp::showing(FoldsUntitled);
    app.resize(601, 300);
    app.settle();
    app.double_click(Role::Separator, "Resize panes");
    app.settle();
    app.expect_none(Role::Button, "Open folder");
    let rail = app.find(Role::Button, "Pane 1");
    assert!(rail.place().is_some() && !rail.is_expanded(), "the rail reads as folded");
}

/// A compact split whose panes have no titles.
struct CompactUntitled;

impl Component for CompactUntitled {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        crate::split![text(Text::verbatim("One")), text(Text::verbatim("Two"))]
            .compact_pane(1, Cmd::Show)
            .into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<CompactUntitled>) {}
}

/// A compact split with no panes, as an app's may be before its data
/// loads.
struct CompactEmpty;

impl Component for CompactEmpty {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        super::split(Vec::<Element<Cmd>>::new()).compact_pane(0, Cmd::Show).into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<CompactEmpty>) {}
}

#[test]
fn a_split_of_no_panes_in_a_compact_room_shows_nothing() {
    let mut app = TestApp::showing(CompactEmpty);
    app.resize(400, 300);
    app.settle();
    app.expect_none(Role::Toolbar, "");
}

#[test]
fn the_screen_readers_default_action_opens_a_folded_pane() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("rail-act") });
    focus_handle(&mut app);
    app.press("Enter");
    app.settle();
    app.find(Role::Button, "Folders").perform(Action::Default);
    app.settle();
    app.expect(Role::Button, "Open folder");
}

#[test]
fn a_click_opens_the_folded_pane() {
    let mut app = Window::showing(Layout { collapsible: true, ..with_id("rail-click") });
    focus_handle(&mut app);
    app.press("Enter");
    app.settle();
    app.click(Role::Button, "Folders");
    app.settle();
    app.expect(Role::Button, "Open folder");
}

struct Nested;

impl Component for Nested {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let inner = split([
            pane(button(Cmd::Notes)).min_width(60.0).into_element(),
            pane(button(Cmd::Detail)).min_width(60.0).into_element(),
        ]);
        split([
            pane(button(Cmd::Folders)).min_width(60.0).into_element(),
            pane(inner).min_width(60.0).into_element(),
        ])
        .into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<Nested>) {}
}

#[test]
fn the_handle_of_a_nested_split_moves_its_own_panes_alone() {
    let mut app = TestApp::showing(Nested);
    app.resize(801, 300);
    app.settle();
    let place = |app: &mut TestApp, name: &str| {
        app.find(Role::Button, name).place().expect("the button shows")[0]
    };
    let (outer, inner) = (place(&mut app, "Open note"), place(&mut app, "Open detail"));
    // The inner divider is just left of the inner split's second pane.
    app.drag_by((f64::from(inner) - 1.0, 150.0), Vector::new(20.0, 0.0));
    app.settle();
    let (outer_after, inner_after) = (place(&mut app, "Open note"), place(&mut app, "Open detail"));
    assert_eq!(outer_after, outer, "the outer divider stays");
    assert_eq!(inner_after, inner + 20, "the inner divider follows the pointer");
}

#[derive(Clone, Debug, PartialEq)]
enum Side {
    Cross,
    Stay,
}

impl Commands for Side {
    fn id(&self) -> &'static str {
        match self {
            Side::Cross => "side.cross",
            Side::Stay => "side.stay",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Side::Cross => Attributes::new().shortcuts(&["F6"]),
            Side::Stay => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Side::Cross => "Cross",
            Side::Stay => "Stay",
        }))
    }
}

/// Two panes and a command of the app's own for F6, which can run once.
struct Sides {
    crossed: bool,
}

impl Component for Sides {
    type Command = Side;

    fn view(&self) -> Element<Side> {
        split([
            pane(button(Side::Cross)).min_width(60.0).into_element(),
            pane(button(Side::Stay)).min_width(60.0).into_element(),
        ])
        .into_element()
    }

    fn run(&mut self, command: Side, _: &mut Cx<Sides>) {
        self.crossed |= command == Side::Cross;
    }

    fn command_state(&self, command: &Side) -> CommandState {
        match command {
            Side::Cross if self.crossed => CommandState::unavailable(Text::verbatim("Done.")),
            _ => CommandState::available(),
        }
    }
}

#[test]
fn f6_is_the_apps_while_a_command_of_its_that_can_run_has_it() {
    let mut app = TestApp::showing(Sides { crossed: false });
    app.resize(601, 300);
    app.settle();
    app.press("F6");
    assert_eq!(app.focused().unwrap().text(), "Cross", "the focus stays, as the command ran");
    app.press("F6");
    assert_eq!(app.focused().unwrap().text(), "Stay");
}

/// Two splits of one shape, one above the other and the lower one narrower.
struct Stacked;

impl Component for Stacked {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let two = |first, second| {
            split([
                pane(button(first)).min_width(60.0).into_element(),
                pane(button(second)).min_width(60.0).into_element(),
            ])
        };
        col![
            two(Cmd::Folders, Cmd::Notes),
            two(Cmd::Detail, Cmd::Show(0)).into_element().width(Length::Fixed(401.0))
        ]
        .into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<Stacked>) {}
}

#[test]
fn a_handle_moves_from_its_own_splits_widths_not_from_another_of_its_shape() {
    let mut app = TestApp::showing(Stacked);
    app.resize(801, 300);
    app.settle();
    let handles =
        |app: &mut TestApp| app.find(Role::Button, "Open note").place().expect("the pane shows")[0];
    let before = handles(&mut app);
    app.drag_by((f64::from(before) - 1.0, 20.0), Vector::new(20.0, 0.0));
    app.settle();
    assert_eq!(handles(&mut app), before + 20, "the upper handle follows the pointer");
}

/// A pane of its own component, which counts what is done in it.
struct Counting {
    count: usize,
}

impl Component for Counting {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![button(Cmd::Notes), text(Text::data(&format!("Opened {}", self.count)))].into_element()
    }

    fn run(&mut self, _: Cmd, _: &mut Cx<Counting>) {
        self.count += 1;
    }
}

struct PartsInPanes {
    shown: usize,
    folders: Part<CompactUntitled>,
    notes: Part<Counting>,
}

impl Component for PartsInPanes {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let folders = pane(part!(self.folders)).title(Text::verbatim("Folders"));
        split([folders, pane(part!(self.notes)).title(Text::verbatim("Notes"))])
            .compact_pane(self.shown, Cmd::Show)
            .into_element()
    }

    fn run(&mut self, command: Cmd, _: &mut Cx<PartsInPanes>) {
        if let Cmd::Show(pane) = command {
            self.shown = pane;
        }
    }
}

#[test]
fn a_part_in_a_pane_shows_and_keeps_its_state_whatever_the_room() {
    let folders = Part::new(CompactUntitled);
    let notes = Part::new(Counting { count: 0 });
    let mut app = TestApp::showing(PartsInPanes { shown: 1, folders, notes });
    app.resize(1300, 300);
    app.click(Role::Button, "Open note");
    app.expect(Role::Label, "Opened 1");
    // The other pane's part has a split of its own, in a compact room.
    app.expect(Role::Label, "Two");
    app.resize(400, 300);
    app.expect(Role::Label, "Opened 1");
    app.expect_none(Role::Label, "Two");
    app.click(Role::Button, "Open note");
    app.expect(Role::Label, "Opened 2");
    app.click(Role::Button, "Back to Folders");
    app.expect(Role::Label, "Two");
    app.expect_none(Role::Label, "Opened 2");
    app.resize(1300, 300);
    app.expect(Role::Label, "Opened 2");
}
