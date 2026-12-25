// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags that arrange things: rows put in another order in their own list,
//! folders that open under what is held over them and close again, a list
//! that scrolls while a drag is at its edge, what is said at the pointer,
//! and drags with the secondary button, with the menus of its press.

// The list's methods take the component and each key by reference, as the
// builders' signatures give them, whether or not a fixture reads them.
#![allow(clippy::unused_self, clippy::trivially_copy_pass_by_ref)]

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::{Button, CursorShape, PointerKind};

use super::{
    GridColumns, GridFlow, Move, Place, Selecting, Selection, SelectionChange, TreeChildren,
    grid_list, list, tree,
};
use crate::access::Role;
use crate::drag::{DataKind, DragData, DropData, DropOffer, DropOperation, drag_stack};
use crate::layout::{Length, Point, Rect, Size, col, scroll};
use crate::testing::{Modifiers, TestApp};
use crate::window_tree::env::Direction;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Text, context_menu, menu, row,
    text,
};

/// What a desk shows its things in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    List,
    /// A list in the sections "Left" (1 to 3) and "Right" (4 to 6).
    Sections,
    Tree,
    Grid,
    GridDown,
}

#[derive(Clone, Debug, PartialEq)]
enum Desk {
    Select(SelectionChange<u32>),
    Moved(Move<u32, &'static str>),
    MovedInTree(Move<u32>),
    Dropped(DropData),
    Done(Option<DropOperation>),
    Open(u32),
    Back,
    OfRow,
    OfEmpty,
}

impl Commands for Desk {
    fn id(&self) -> &'static str {
        match self {
            Desk::Select(_) => "desk.select",
            Desk::Moved(_) => "desk.moved",
            Desk::MovedInTree(_) => "desk.moved-in-tree",
            Desk::Dropped(_) => "desk.dropped",
            Desk::Done(_) => "desk.done",
            Desk::Open(_) => "desk.open",
            Desk::Back => "desk.back",
            Desk::OfRow => "desk.of-row",
            Desk::OfEmpty => "desk.of-empty",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

thread_local! {
    static SENT: RefCell<Vec<Desk>> = const { RefCell::new(Vec::new()) };
}

/// What the desk was sent, but for its selection, taken.
fn sent() -> Vec<Desk> {
    let sent = SENT.with_borrow_mut(std::mem::take);
    sent.into_iter().filter(|command| !matches!(command, Desk::Select(_))).collect()
}

const NAMES: [&str; 6] = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"];

/// Six things on a desk. The even ones are folders that take the others
/// and open under a drag; 9 more things may be below them.
struct Things {
    shown: Shown,
    selection: Selection<u32>,
    count: u32,
    /// Whether the things are dragged out, and dropped on each other,
    /// beside being put in order.
    out: bool,
    across: bool,
    from_empty: bool,
}

impl Things {
    fn shown(shown: Shown) -> Things {
        let selection = Selection::default();
        Things { shown, selection, count: 6, out: false, across: false, from_empty: false }
    }

    fn show(self) -> TestApp {
        SENT.with_borrow_mut(Vec::clear);
        let mut app = TestApp::showing(self);
        app.resize(420, 320);
        app
    }

    fn things(&self) -> Keys<u32> {
        (1..=self.count).collect()
    }

    fn sections(&self) -> Vec<(&'static str, usize)> {
        vec![("Left", 3), ("Right", 3)]
    }

    fn roots(&self) -> Keys<u32> {
        Keys::from([1, 2, 5])
    }

    fn children(&self, key: &u32) -> TreeChildren<u32> {
        match key {
            1 => TreeChildren::Keys(Keys::from([3, 4])),
            2 => TreeChildren::Keys(Keys::from([6])),
            _ => TreeChildren::None,
        }
    }

    fn name(&self, key: &u32) -> String {
        NAMES.get(*key as usize - 1).map_or_else(|| format!("Thing {key}"), |name| (*name).into())
    }

    fn row(&self, key: &u32) -> Element<Desk> {
        text(self.name(key)).into_element()
    }

    fn named(&self, key: &u32) -> Text {
        Text::data(&self.name(key))
    }

    fn carry(&self, keys: &Keys<u32>) -> DragData {
        DragData::own(keys.clone()).on_done(Desk::Done)
    }

    fn picture(&self, keys: &Keys<u32>) -> Element<Desk> {
        drag_stack(keys.iter().map(|key| text(self.name(key)).padding(6.0)))
    }

    fn allows(&self, offer: &DropOffer) -> Option<DropOperation> {
        let folder = matches!(offer.place::<u32, ()>(), Place::On(key) if key.is_multiple_of(2));
        // The keys held say what it does, as where the place has its say in
        // it too.
        let does = if offer.modifiers().control { offer.proposed() } else { DropOperation::Move };
        folder.then_some(does)
    }

    fn says(&self, offer: &DropOffer) -> Text {
        let Place::On(key) = offer.place::<u32, ()>() else { return Text::verbatim("") };
        let does = match offer.proposed() {
            DropOperation::Copy => "Copy",
            DropOperation::Move => "Move",
            DropOperation::Link => "Link",
        };
        Text::data(&format!("{does} to {}", self.name(&key)))
    }

    fn opens(&self, key: &u32) -> Option<Desk> {
        key.is_multiple_of(2).then_some(Desk::Open(*key))
    }

    fn list(&self) -> Element<Desk> {
        let kinds = [DataKind::own::<Keys<u32>>()];
        let things = list(Things::things, Things::row)
            .selection(&self.selection, Desk::Select)
            .row_name(Things::named)
            .on_activate(Desk::Open);
        if !self.out {
            return things
                .reorder(|moved: Move<u32, ()>| {
                    let to = match moved.to {
                        Place::Before(key) => Place::Before(key),
                        Place::On(key) => Place::On(key),
                        Place::EndOf(()) | Place::End => Place::End,
                    };
                    Desk::Moved(Move { keys: moved.keys, to })
                })
                .accessible_name(Text::verbatim("Desk"))
                .into_element();
        }
        let things = things
            .drag(Things::carry)
            .drag_with_secondary()
            .drag_preview(Things::picture)
            .drop(&kinds, Desk::Dropped)
            .accepts(Things::allows)
            .drop_words(Things::says)
            .spring_loaded(Things::opens)
            .spring_back(Desk::Back)
            .reorder(|moved: Move<u32, ()>| Desk::MovedInTree(moved))
            .selecting(Selecting::new().by_frame());
        let things = if self.from_empty {
            things.empty_menu(context_menu![menu::item(Desk::OfEmpty)])
        } else {
            things
        };
        things
            .accessible_name(Text::verbatim("Desk"))
            .context_menu(context_menu![menu::item(Desk::OfRow)])
    }

    fn collection(&self) -> Element<Desk> {
        match self.shown {
            Shown::List => self.list(),
            Shown::Sections => {
                let sections = list(Things::things, Things::row)
                    .sections(Things::sections, |_: &Things, name: &&'static str| {
                        text(Text::verbatim(name))
                    })
                    .row_name(Things::named)
                    .reorder(Desk::Moved);
                let sections =
                    if self.across { sections.reorder_across_sections() } else { sections };
                sections.accessible_name(Text::verbatim("Desk")).into_element()
            }
            Shown::Tree if self.out => tree(Things::roots, Things::children, Things::row)
                .drag(Things::carry)
                .drop(&[DataKind::own::<Keys<u32>>()], Desk::Dropped)
                .accessible_name(Text::verbatim("Desk"))
                .into_element(),
            Shown::Tree => tree(Things::roots, Things::children, Things::row)
                .expanded(&Keys::from([1]), |_| Desk::Back)
                .reorder(Desk::MovedInTree)
                .accessible_name(Text::verbatim("Desk"))
                .into_element(),
            Shown::Grid | Shown::GridDown => {
                let down = self.shown == Shown::GridDown;
                grid_list(Things::things, Things::row)
                    .columns(GridColumns::Count(3))
                    .flow(if down { GridFlow::Down } else { GridFlow::Across })
                    .gap(8.0)
                    .selection(&self.selection, Desk::Select)
                    .reorder(Desk::MovedInTree)
                    .accessible_name(Text::verbatim("Desk"))
                    .into_element()
            }
        }
    }
}

impl Component for Things {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        // Room beside the list that is no target of its drags.
        row![
            self.collection().width(Length::Fixed(260.0)),
            text(Text::verbatim("Beside")).width(Length::Fixed(160.0))
        ]
        .into_element()
    }

    fn run(&mut self, command: Desk, _: &mut Cx<Things>) {
        if let Desk::Select(change) = &command {
            self.selection.apply(change.clone());
        }
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

fn button(button: Button, pressed: bool) -> PointerKind {
    PointerKind::Button { button, pressed }
}

fn row_role(shown: Shown) -> Role {
    match shown {
        Shown::List | Shown::Sections => Role::ListItem,
        Shown::Tree => Role::TreeItem,
        Shown::Grid | Shown::GridDown => Role::GridCell,
    }
}

fn place(app: &mut TestApp, role: Role, name: &str) -> Rect {
    let place = app.find(role, name).place().expect("it has a place");
    let [x, y, width, height] = place.map(f64::from);
    Rect::new(Point::new(x, y), Size::new(width, height))
}

/// A place in the thing `name`: `across` and `down` it, from 0 to 1.
fn within(app: &mut TestApp, role: Role, name: &str, (across, down): (f64, f64)) -> (f64, f64) {
    let place = place(app, role, name);
    (place.left() + place.width() * across, place.top() + place.height() * down)
}

/// Takes the thing `name` by its start with `which` button, and holds it at
/// `at`.
fn hold(app: &mut TestApp, which: Button, (role, name): (Role, &str), at: (f64, f64)) {
    // Long after a press before it, so the two are no double click.
    app.advance(Duration::from_secs(1));
    // Past the start of a tree's row, where its item opens and closes.
    let across = if role == Role::TreeItem { 0.5 } else { 0.05 };
    let from = within(app, role, name, (across, 0.5));
    app.pointer(PointerKind::Move, from, Modifiers::NONE);
    app.pointer(button(which, true), from, Modifiers::NONE);
    app.settle();
    app.pointer(PointerKind::Move, (from.0, from.1 + 6.0), Modifiers::NONE);
    move_to(app, at);
}

fn move_to(app: &mut TestApp, at: (f64, f64)) {
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
}

fn let_go(app: &mut TestApp, which: Button, at: (f64, f64)) {
    app.pointer(button(which, false), at, Modifiers::NONE);
    app.settle();
}

/// Drags the thing `from` to the place at `spot` in the thing `to`, and
/// returns the line that showed for it there.
fn arrange(app: &mut TestApp, shown: Shown, from: &str, to: (&str, (f64, f64))) -> Option<Rect> {
    let role = row_role(shown);
    let at = within(app, role, to.0, to.1);
    hold(app, Button::Primary, (role, from), at);
    let line = app.drop_highlight();
    let_go(app, Button::Primary, at);
    line
}

fn moved(keys: impl Into<Keys<u32>>, to: Place<u32>) -> Vec<Desk> {
    vec![Desk::MovedInTree(Move { keys: keys.into(), to })]
}

const UPPER: (f64, f64) = (0.5, 0.2);
const LOWER: (f64, f64) = (0.5, 0.8);

#[test]
fn a_row_is_put_between_two_others_of_its_list_with_no_drag_of_its_own() {
    let mut app = Things::shown(Shown::List).show();
    let line = arrange(&mut app, Shown::List, "Alpha", ("Delta", UPPER)).expect("a line shows");
    let delta = place(&mut app, Role::ListItem, "Delta");
    assert!((line.center().y - delta.top()).abs() < 1.5, "{line:?} is over {delta:?}");
    assert_eq!(sent(), [Desk::Moved(Move { keys: [1].into(), to: Place::Before(4) })]);
    arrange(&mut app, Shown::List, "Alpha", ("Foxtrot", LOWER));
    assert_eq!(sent(), [Desk::Moved(Move { keys: [1].into(), to: Place::End })]);
}

#[test]
fn a_row_let_go_beside_itself_moves_nothing_and_shows_no_line() {
    let mut app = Things::shown(Shown::List).show();
    for (to, spot) in [("Alpha", LOWER), ("Charlie", UPPER), ("Bravo", LOWER)] {
        assert_eq!(arrange(&mut app, Shown::List, "Bravo", (to, spot)), None, "{to} {spot:?}");
    }
    assert_eq!(sent(), []);
}

#[test]
fn rows_chosen_together_move_together_and_only_to_where_they_are_not() {
    let mut app = Things::shown(Shown::List).show();
    app.click(Role::ListItem, "Bravo");
    app.press("Shift+Down");
    arrange(&mut app, Shown::List, "Charlie", ("Delta", UPPER));
    assert_eq!(sent(), [], "they are before Delta already");
    arrange(&mut app, Shown::List, "Charlie", ("Alpha", UPPER));
    assert_eq!(sent(), [Desk::Moved(Move { keys: [2, 3].into(), to: Place::Before(1) })]);
}

#[test]
fn a_row_stays_in_its_section_unless_moves_go_across() {
    let mut app = Things::shown(Shown::Sections).show();
    let at = within(&mut app, Role::ListItem, "Echo", UPPER);
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), at);
    assert_eq!(app.pointer_shape(), Some(CursorShape::NotAllowed));
    let_go(&mut app, Button::Primary, at);
    assert_eq!(sent(), []);
    arrange(&mut app, Shown::Sections, "Alpha", ("Charlie", LOWER));
    assert_eq!(sent(), [Desk::Moved(Move { keys: [1].into(), to: Place::EndOf("Left") })]);
}

#[test]
fn a_row_goes_to_another_section_where_moves_go_across() {
    let mut app = Things { across: true, ..Things::shown(Shown::Sections) }.show();
    arrange(&mut app, Shown::Sections, "Alpha", ("Echo", UPPER));
    assert_eq!(sent(), [Desk::Moved(Move { keys: [1].into(), to: Place::Before(5) })]);
}

#[test]
fn a_tree_s_item_goes_beside_others_into_a_folder_s_end_and_never_under_itself() {
    let mut app = Things::shown(Shown::Tree).show();
    arrange(&mut app, Shown::Tree, "Echo", ("Delta", UPPER));
    assert_eq!(sent(), moved([5], Place::Before(4)), "beside Delta, in Alpha");
    arrange(&mut app, Shown::Tree, "Echo", ("Delta", LOWER));
    assert_eq!(sent(), moved([5], Place::On(1)), "past Alpha's last item, at its end");
    arrange(&mut app, Shown::Tree, "Alpha", ("Delta", UPPER));
    arrange(&mut app, Shown::Tree, "Alpha", ("Bravo", UPPER));
    arrange(&mut app, Shown::Tree, "Delta", ("Delta", LOWER));
    assert_eq!(sent(), [], "under itself, and where it is already");
}

#[test]
fn a_grid_s_item_goes_beside_another_across_the_row() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = Things::shown(Shown::Grid).show();
        app.set_direction(direction);
        let rtl = direction == Direction::RightToLeft;
        let (first, second) = if rtl { (0.8, 0.2) } else { (0.2, 0.8) };
        let line = arrange(&mut app, Shown::Grid, "Echo", ("Bravo", (first, 0.5)));
        let line = line.expect("a line stands before Bravo");
        let bravo = place(&mut app, Role::GridCell, "Bravo");
        let side = if rtl { bravo.right() + 4.0 } else { bravo.left() - 4.0 };
        assert!((line.center().x - side).abs() < 1.5, "{line:?} is beside {bravo:?}");
        assert_eq!(sent(), moved([5], Place::Before(2)));
        arrange(&mut app, Shown::Grid, "Alpha", ("Charlie", (second, 0.5)));
        assert_eq!(sent(), moved([1], Place::Before(4)), "past the row's end");
        arrange(&mut app, Shown::Grid, "Alpha", ("Foxtrot", (second, 0.5)));
        assert_eq!(sent(), moved([1], Place::End));
    }
}

#[test]
fn a_grid_that_fills_down_puts_its_item_over_or_under_another() {
    let mut app = Things::shown(Shown::GridDown).show();
    // Two rows: Alpha over Bravo, Charlie over Delta, Echo over Foxtrot.
    let line = arrange(&mut app, Shown::GridDown, "Foxtrot", ("Charlie", UPPER));
    assert!(line.is_some_and(|line| line.width() > line.height()), "{line:?} lies");
    assert_eq!(sent(), moved([6], Place::Before(3)));
    arrange(&mut app, Shown::GridDown, "Foxtrot", ("Bravo", LOWER));
    assert_eq!(sent(), moved([6], Place::Before(3)), "under Bravo is over Charlie");
}

#[test]
fn a_thing_dragged_out_goes_into_a_folder_and_else_between_the_others() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    arrange(&mut app, Shown::List, "Alpha", ("Delta", (0.5, 0.5)));
    let into = sent();
    let [Desk::Dropped(data), Desk::Done(done)] = &into[..] else { panic!("{into:?}") };
    assert_eq!(data.place::<u32, ()>(), Place::On(4));
    assert_eq!((data.asks(), *done), (false, Some(DropOperation::Move)));
    // Echo is no folder: the thing goes in order beside it, and the source
    // has nothing to remove.
    arrange(&mut app, Shown::List, "Alpha", ("Echo", (0.5, 0.6)));
    let order =
        [Desk::MovedInTree(Move { keys: [1].into(), to: Place::Before(6) }), Desk::Done(None)];
    assert_eq!(sent(), order);
}

#[test]
fn what_a_drop_does_is_said_at_the_pointer_with_the_key_that_changes_it() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    app.click(Role::ListItem, "Alpha");
    app.press("Shift+Down Shift+Down");
    let at = within(&mut app, Role::ListItem, "Delta", (0.3, 0.5));
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), at);
    let said = |does: &str, hint: Option<&str>| Some((does.to_owned(), hint.map(str::to_owned)));
    assert_eq!(app.drag_caption(), said("Move to Delta", Some("Ctrl to copy")));
    app.advance(Duration::from_millis(400));
    assert!(app.drag_ring().is_some_and(|full| (0.4..0.8).contains(&full)), "the ring fills");
    app.snapshot("drag-in-hand");
    app.hold_modifiers(Modifiers::CTRL);
    assert_eq!(app.drag_caption(), said("Copy to Delta", None));
    app.hold_modifiers(Modifiers::NONE);
    let beside = within(&mut app, Role::ListItem, "Echo", LOWER);
    move_to(&mut app, beside);
    assert_eq!(app.drag_caption(), None, "an order says nothing");
    let_go(&mut app, Button::Primary, beside);
    assert_eq!(app.drag_caption(), None);
}

#[test]
fn a_press_that_became_a_drag_is_no_half_of_a_double_click() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    app.drag((Role::ListItem, "Alpha"), (Role::Label, "Beside"));
    app.click(Role::ListItem, "Alpha");
    let sent = sent();
    assert!(!sent.iter().any(|command| matches!(command, Desk::Open(_))), "{sent:?}");
}

#[test]
fn a_folder_opens_under_a_drag_after_600_ms_and_closes_when_the_drag_leaves() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    let at = within(&mut app, Role::ListItem, "Delta", (0.5, 0.5));
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), at);
    app.advance(Duration::from_millis(550));
    assert_eq!(sent(), []);
    app.advance(Duration::from_millis(100));
    assert_eq!(sent(), [Desk::Open(4)]);
    assert_eq!(app.drag_ring(), None, "the ring went as it opened");
    app.advance(Duration::from_secs(2));
    assert_eq!(sent(), [], "once for a rest");
    let beside = app.middle_of(Role::Label, "Beside");
    move_to(&mut app, beside);
    assert_eq!(sent(), [Desk::Back]);
    let_go(&mut app, Button::Primary, beside);
    assert_eq!(sent(), [Desk::Done(None)], "and only once");
}

#[test]
fn a_folder_that_opened_stays_open_with_what_was_dropped_and_closes_on_escape() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    let at = within(&mut app, Role::ListItem, "Delta", (0.5, 0.5));
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), at);
    app.advance(Duration::from_millis(700));
    let_go(&mut app, Button::Primary, at);
    let dropped = sent();
    assert!(matches!(&dropped[..], [Desk::Open(4), Desk::Dropped(_), Desk::Done(Some(_))]));
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), at);
    app.advance(Duration::from_millis(700));
    app.press("Escape");
    assert_eq!(sent(), [Desk::Open(4), Desk::Back, Desk::Done(None)]);
}

#[test]
fn a_row_that_opens_nothing_has_no_ring() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    let at = within(&mut app, Role::ListItem, "Echo", (0.5, 0.5));
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), at);
    app.advance(Duration::from_millis(300));
    assert_eq!(app.drag_ring(), None);
    let_go(&mut app, Button::Primary, at);
}

#[test]
fn a_list_scrolls_while_a_drag_is_at_its_edge_and_stops_at_its_end() {
    let mut app = Things { count: 60, ..Things::shown(Shown::List) }.show();
    let desk = place(&mut app, Role::List, "Desk");
    let foot = (desk.left() + 40.0, desk.bottom() - 3.0);
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), foot);
    app.advance(Duration::from_millis(200));
    app.expect(Role::ListItem, "Alpha");
    app.advance(Duration::from_secs(4));
    app.expect(Role::ListItem, "Thing 60");
    let_go(&mut app, Button::Primary, (foot.0, desk.bottom() - 1.0));
    assert_eq!(sent(), [Desk::Moved(Move { keys: [1].into(), to: Place::End })]);
}

#[test]
fn a_drag_with_the_secondary_button_asks_and_its_press_alone_opens_the_menu() {
    let mut app = Things { out: true, ..Things::shown(Shown::List) }.show();
    let at = within(&mut app, Role::ListItem, "Delta", (0.5, 0.5));
    hold(&mut app, Button::Secondary, (Role::ListItem, "Alpha"), at);
    assert_eq!(app.drag_caption().map(|(_, hint)| hint), Some(None), "it asks, so no key helps");
    let_go(&mut app, Button::Secondary, at);
    let dropped = sent();
    let [Desk::Dropped(data), Desk::Done(_)] = &dropped[..] else { panic!("{dropped:?}") };
    assert!(data.asks());
    app.expect_none(Role::MenuItem, "desk-of-row");
    app.right_click(Role::ListItem, "Bravo");
    app.expect(Role::MenuItem, "desk-of-row");
    app.press("Escape");
}

#[test]
fn a_press_on_the_empty_part_opens_the_menu_of_the_folder_and_keeps_the_selection() {
    let things = Things { out: true, from_empty: true, ..Things::shown(Shown::List) };
    let mut app = things.show();
    app.click(Role::ListItem, "Bravo");
    let desk = place(&mut app, Role::List, "Desk");
    let foot = (desk.left() + 40.0, desk.bottom() - 6.0);
    app.pointer(button(Button::Secondary, true), foot, Modifiers::NONE);
    let_go(&mut app, Button::Secondary, foot);
    app.expect(Role::MenuItem, "desk-of-empty");
    app.expect_none(Role::MenuItem, "desk-of-row");
    app.press("Escape");
    assert!(app.find(Role::ListItem, "Bravo").is_selected());
    app.right_click(Role::ListItem, "Charlie");
    app.expect(Role::MenuItem, "desk-of-row");
    app.press("Escape");
    app.press("Shift+F10");
    app.expect(Role::MenuItem, "desk-of-row");
}

#[test]
fn a_branch_that_a_drag_opened_closes_as_it_leaves_and_stays_with_a_drop() {
    let mut app = Things { out: true, ..Things::shown(Shown::Tree) }.show();
    let onto = within(&mut app, Role::TreeItem, "Bravo", (0.5, 0.5));
    let beside = app.middle_of(Role::Label, "Beside");
    let open = |app: &mut TestApp| app.find(Role::TreeItem, "Bravo").is_expanded();
    hold(&mut app, Button::Primary, (Role::TreeItem, "Echo"), onto);
    app.advance(Duration::from_millis(700));
    assert!(open(&mut app), "it opened under the drag");
    move_to(&mut app, beside);
    assert!(!open(&mut app), "the drag left");
    move_to(&mut app, onto);
    app.advance(Duration::from_millis(700));
    let_go(&mut app, Button::Primary, onto);
    assert!(open(&mut app), "something was dropped there");
}

/// Two lists that each take only their own rows in another order, and
/// text that scrolls and takes a drop.
struct Shelves;

impl Component for Shelves {
    type Command = Desk;

    fn view(&self) -> Element<Desk> {
        let shelf = |name: &'static str, first: u32| {
            list(
                move |_: &Shelves| (first..first + 3).collect::<Keys<u32>>(),
                |_: &Shelves, key: &u32| text(Text::verbatim(NAMES[*key as usize - 1])),
            )
            .reorder(|moved: Move<u32, ()>| {
                Desk::MovedInTree(Move { keys: moved.keys, to: Place::End })
            })
            .accessible_name(Text::verbatim(name))
            .width(Length::Fixed(120.0))
        };
        let lines = (1..=40).map(|line| text(Text::data(&format!("Line {line}"))));
        let long = scroll(col(lines)).width(Length::Fixed(120.0));
        row![shelf("Upper", 1), shelf("Lower", 4), long].into_element()
    }

    fn run(&mut self, command: Desk, _: &mut Cx<Shelves>) {
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

#[test]
fn rows_are_put_in_order_only_in_their_own_list_and_a_scroll_moves_under_them() {
    SENT.with_borrow_mut(Vec::clear);
    let mut app = TestApp::showing(Shelves);
    app.resize(420, 200);
    let delta = within(&mut app, Role::ListItem, "Delta", LOWER);
    hold(&mut app, Button::Primary, (Role::ListItem, "Alpha"), delta);
    assert_eq!(app.pointer_shape(), Some(CursorShape::NotAllowed));
    assert_eq!(app.drop_highlight(), None);
    let before = place(&mut app, Role::Label, "Line 5").top();
    move_to(&mut app, (300.0, 196.0));
    app.advance(Duration::from_millis(600));
    let after = place(&mut app, Role::Label, "Line 5").top();
    assert!(after < before - 40.0, "from {before} to {after}");
    let_go(&mut app, Button::Primary, (300.0, 196.0));
    assert_eq!(sent(), []);
}
