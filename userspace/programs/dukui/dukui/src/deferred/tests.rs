// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Deferred views and kept children: a test source that builds by the
//! room's class, a kind that keeps children by key, and what the window
//! does with both.

use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::{Ask, DeferredKind, DeferredSource, SizeClass};
use crate::access::{self, Role};
use crate::collection::list;
use crate::element::test_kind::{boxed, field};
use crate::element::{Element, ElementKind, IntoElement, Kind, Node};
use crate::key::ElementKey;
use crate::layout::{Arrangement, Edge, Layers, Length, Point, Size, arrange, scroll, spacer};
use crate::motion::Motion;
use crate::reconcile::{Retained, reconcile, reconcile_keeping};
use crate::render::Painter;
use crate::testing::TestApp;
use crate::widget::probe::{Stamp, Tracer};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{
    Attributes, Commands, Component, Cx, Keys, Part, SetsValue, Text, col, row, search_field, text,
};

/// A deferred element whose child `method` builds from the ask, and
/// which `rebuild` says needs building again.
fn deferred<T: Component>(
    method: fn(&T, &Ask) -> Element<T::Command>,
    rebuild: fn(&Ask, Size) -> bool,
) -> Element<T::Command> {
    let source = TestSource { method, rebuild };
    Element::new(Kind::Widget(Rc::new(DeferredKind::new(Rc::new(source)))), Vec::new(), false)
}

struct TestSource<T: Component> {
    method: fn(&T, &Ask) -> Element<T::Command>,
    rebuild: fn(&Ask, Size) -> bool,
}

impl<T: Component> DeferredSource for TestSource<T> {
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, ask: &Ask) -> Option<Rc<Node>> {
        owner.downcast_ref::<T>().map(|owner| (self.method)(owner, ask).node)
    }

    fn rebuild(&self, used: &Ask, now: Size) -> bool {
        (self.rebuild)(used, now)
    }
}

fn another_class(used: &Ask, now: Size) -> bool {
    SizeClass::of(now.width) != used.class
}

thread_local! {
    /// The room and the class of each build, in order.
    static BUILDS: RefCell<Vec<(Option<Size>, SizeClass)>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum MailCommand {
    Query(String),
}

impl Commands for MailCommand {
    fn id(&self) -> &'static str {
        "mail.query"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Search"))
    }
}

impl SetsValue<String> for MailCommand {
    fn with_value(self, value: String) -> MailCommand {
        MailCommand::Query(value)
    }
}

/// A mail window whose layout is one pane in compact room and two
/// otherwise, with its search field in each.
#[derive(Default)]
struct Mail {
    query: String,
    restless: bool,
}

impl Mail {
    fn panes(&self, ask: &Ask) -> Element<MailCommand> {
        BUILDS.with_borrow_mut(|builds| builds.push((ask.room, ask.class)));
        let search = search_field(&self.query, MailCommand::Query).id("search");
        if ask.class == SizeClass::Compact {
            col![search, text(Text::verbatim("One pane"))].into_element()
        } else {
            row![col![text(Text::verbatim("Folders")), search], text(Text::verbatim("Two panes"))]
                .into_element()
        }
    }
}

impl Component for Mail {
    type Command = MailCommand;

    fn view(&self) -> Element<MailCommand> {
        if self.restless {
            deferred(Mail::panes, |_, _| true)
        } else {
            deferred(Mail::panes, another_class)
        }
    }

    fn run(&mut self, command: MailCommand, _: &mut Cx<Mail>) {
        match command {
            MailCommand::Query(query) => self.query = query,
        }
    }
}

fn builds() -> Vec<(Option<Size>, SizeClass)> {
    BUILDS.with_borrow(Clone::clone)
}

#[test]
fn a_room_takes_its_class_by_its_width() {
    assert_eq!(SizeClass::of(0.0), SizeClass::Compact);
    assert_eq!(SizeClass::of(599.5), SizeClass::Compact);
    assert_eq!(SizeClass::of(600.0), SizeClass::Regular);
    assert_eq!(SizeClass::of(1199.5), SizeClass::Regular);
    assert_eq!(SizeClass::of(1200.0), SizeClass::Expanded);
    assert!(SizeClass::Compact < SizeClass::Regular && SizeClass::Regular < SizeClass::Expanded);
}

#[test]
fn a_first_view_is_built_for_the_size_of_the_window() {
    let mut app = TestApp::showing(Mail::default());
    app.expect(Role::Label, "Two panes");
    assert_eq!(builds(), [(None, SizeClass::Regular)], "640 points wide is regular");
}

#[test]
fn a_room_of_another_class_builds_again_and_one_of_the_same_class_does_not() {
    let mut app = TestApp::showing(Mail::default());
    app.expect(Role::Label, "Two panes");
    app.resize(900, 480);
    app.expect(Role::Label, "Two panes");
    assert_eq!(builds().len(), 1, "900 points wide is regular too");
    app.resize(500, 480);
    app.expect(Role::Label, "One pane");
    app.expect_none(Role::Label, "Two panes");
    assert_eq!(builds()[1], (Some(Size::new(500.0, 480.0)), SizeClass::Compact));
    assert_eq!(builds().len(), 2);
}

#[test]
fn a_source_that_never_settles_is_built_a_bounded_number_of_times_and_named_a_bug() {
    let mut app = TestApp::showing(Mail { restless: true, ..Mail::default() });
    let ended = catch_unwind(AssertUnwindSafe(|| app.expect(Role::Label, "Two panes")));
    let Err(panic) = ended else { panic!("a source that always rebuilds is a bug") };
    let said = panic.downcast_ref::<String>().cloned().unwrap_or_default();
    let rebuilds = crate::host::REBUILDS;
    assert!(said.contains(&format!("asked to be built again after {rebuilds} builds")), "{said}");
    assert!(said.contains("a deferred view of dukui::deferred::tests::Mail,"), "{said}");
    assert_eq!(builds().len(), 1 + rebuilds);
}

#[test]
fn a_search_field_keeps_its_selection_when_one_pane_becomes_two() {
    let mut app = TestApp::showing(Mail::default());
    app.resize(500, 480);
    app.expect(Role::Label, "One pane");
    app.click(Role::SearchField, "Search");
    app.type_text("abc");
    app.press("Shift+Left");
    app.resize(700, 480);
    app.expect(Role::Label, "Two panes");
    app.type_text("x");
    assert_eq!(app.find(Role::SearchField, "Search").value(), "abx");
}

/// A search field that moves with `.animate`: alone in compact room, and
/// under a folder list in a pane otherwise.
#[derive(Default)]
struct Sliding {
    query: String,
}

impl Sliding {
    fn panes(&self, ask: &Ask) -> Element<MailCommand> {
        let search =
            search_field(&self.query, MailCommand::Query).id("search").animate(Motion::Medium);
        if ask.class == SizeClass::Compact {
            col![search].into_element()
        } else {
            row![col![text(Text::verbatim("Folders")), search]].into_element()
        }
    }
}

impl Component for Sliding {
    type Command = MailCommand;

    fn view(&self) -> Element<MailCommand> {
        deferred(Sliding::panes, another_class)
    }

    fn run(&mut self, command: MailCommand, _: &mut Cx<Sliding>) {
        let MailCommand::Query(query) = command;
        self.query = query;
    }
}

#[test]
fn a_node_taken_into_another_layout_shows_at_its_place_there_without_moving() {
    let mut app = TestApp::showing(Sliding::default());
    app.expect(Role::Label, "Folders");
    app.resize(500, 480);
    app.expect_none(Role::Label, "Folders");
    let search = app.find(Role::SearchField, "Search");
    assert_eq!(search.motion(), None, "its place in the pane it left is no place to move from");
}

#[derive(Clone, Debug, PartialEq)]
enum Narrow {
    ScrollTo,
    Reveal,
}

impl Commands for Narrow {
    fn id(&self) -> &'static str {
        match self {
            Narrow::ScrollTo => "reading.scroll-to",
            Narrow::Reveal => "reading.reveal",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// A deferred view whose compact layout alone has a scroll of lines and a
/// list of rows, and a side that a command widens to leave it compact
/// room as it asks for them.
#[derive(Default)]
struct Reading {
    narrow: bool,
}

// A list's and a deferred view's methods take the component, which this
// one's need not read.
#[allow(clippy::unused_self)]
impl Reading {
    fn ids(&self) -> Keys<u32> {
        (0..100).collect()
    }

    fn panes(&self, ask: &Ask) -> Element<Narrow> {
        if ask.class != SizeClass::Compact {
            return text(Text::verbatim("Wide")).into_element();
        }
        let lines = (0..100).map(|line| text(format!("Line {line}")).into_element());
        let rows =
            list(Reading::ids, |_: &Reading, id: &u32| text(format!("Row {id}")).into_element());
        row![
            scroll(arrange(Arrangement::Col, lines)).id("pane"),
            rows.accessible_name(Text::verbatim("Rows")).id("rows"),
        ]
        .into_element()
    }
}

impl Component for Reading {
    type Command = Narrow;

    fn view(&self) -> Element<Narrow> {
        let side = if self.narrow { 300.0 } else { 0.0 };
        row![spacer().width(Length::Fixed(side)), deferred(Reading::panes, another_class)]
            .into_element()
    }

    fn run(&mut self, command: Narrow, cx: &mut Cx<Reading>) {
        self.narrow = true;
        match command {
            Narrow::ScrollTo => cx.scroll_to("pane", Edge::Bottom),
            Narrow::Reveal => cx.reveal("rows", 90_u32),
        }
    }
}

/// Whether the label `name` shows within the window's 200 points.
fn in_sight(app: &mut TestApp, role: Role, name: &str) -> bool {
    app.find(role, name).place().is_some_and(|place| place[1] >= 0 && place[1] < 200)
}

#[test]
fn cx_scroll_to_and_cx_reveal_reach_what_the_build_after_the_layout_makes() {
    let mut app = TestApp::showing(Reading::default());
    app.resize(640, 200);
    app.expect(Role::Label, "Wide");
    app.run(Narrow::ScrollTo);
    assert!(in_sight(&mut app, Role::Label, "Line 99"), "the scroll is at its bottom");
    app.expect_none(Role::ListItem, "Row 90");
    drop(app);

    let mut app = TestApp::showing(Reading::default());
    app.resize(640, 200);
    app.run(Narrow::Reveal);
    assert!(in_sight(&mut app, Role::ListItem, "Row 90"), "the list shows the row");
}

/// A source for reconcile's own tests, which the host never asks.
struct Unasked;

impl DeferredSource for Unasked {
    fn owner_type(&self) -> &'static str {
        "Unasked"
    }

    fn build(&self, _owner: &dyn Any, _ask: &Ask) -> Option<Rc<Node>> {
        None
    }

    fn rebuild(&self, _used: &Ask, _now: Size) -> bool {
        false
    }
}

type E = Element<()>;

fn filled(child: E) -> Rc<Node> {
    let kind = DeferredKind::new(Rc::new(Unasked));
    Element::new(Kind::Widget(Rc::new(kind)), vec![child], false).node
}

fn state(retained: &Retained) -> Option<u64> {
    let widget: &dyn Any = &**retained.state.as_ref()?;
    widget.downcast_ref::<Stamp>().map(|stamp| stamp.0)
}

fn stamp(retained: &mut Retained, value: u64) {
    retained.state = Some(Box::new(Stamp(value)));
}

fn at<'r>(retained: &'r Retained, path: &[usize]) -> &'r Retained {
    path.iter().fold(retained, |node, index| &node.children[*index])
}

fn at_mut<'r>(retained: &'r mut Retained, path: &[usize]) -> &'r mut Retained {
    path.iter().fold(retained, |node, index| &mut node.children[*index])
}

#[test]
fn a_node_with_an_id_or_a_key_keeps_its_state_in_another_layout_of_a_deferred_view() {
    let one_pane: E =
        boxed("column", vec![field(1).id("search"), boxed("list", vec![]).key(7_u64)]);
    let two_panes: E = boxed(
        "row",
        vec![boxed("pane", vec![field(1).id("search")]), boxed("list", vec![]).key(7_u64)],
    );
    let mut retained = reconcile(None, &filled(one_pane), "Mail");
    stamp(at_mut(&mut retained, &[0, 0]), 1);
    stamp(at_mut(&mut retained, &[0, 1]), 2);
    let retained = reconcile(Some(retained), &filled(two_panes), "Mail");
    assert_eq!(state(at(&retained, &[0, 0, 0])), Some(1), "the field moved into a pane");
    assert_eq!(state(at(&retained, &[0, 1])), Some(2), "the list kept its key");
}

#[test]
fn outside_a_deferred_view_a_node_that_moves_elsewhere_starts_fresh() {
    let one_pane: E = boxed("column", vec![field(1).id("search")]);
    let two_panes: E = boxed("row", vec![boxed("pane", vec![field(1).id("search")])]);
    let mut retained = reconcile(None, &one_pane.node, "Mail");
    stamp(at_mut(&mut retained, &[0]), 1);
    let retained = reconcile(Some(retained), &two_panes.node, "Mail");
    assert_eq!(state(at(&retained, &[0, 0])), None);
}

/// A stack that keeps its children keyed by `keys` while they are out of
/// its view, as a page stack keeps the pages below the one shown.
struct Keeping {
    keys: Vec<ElementKey>,
}

impl ElementKind for Keeping {
    fn name(&self) -> &'static str {
        "keeping"
    }

    fn keeps(&self) -> Option<&[ElementKey]> {
        Some(&self.keys)
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PaintsBelow)
    }
}

/// A stack that draws its kept child keyed 1 under what it shows, as a
/// page stack draws the page below one sliding in.
struct PaintsBelow;

impl AnyWidget for PaintsBelow {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        Layers.layout(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_stashed(&ElementKey::new(1_u64), painter);
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

fn keeping(keys: &[u64], children: Vec<E>) -> E {
    let keys = keys.iter().map(|key| ElementKey::new(*key)).collect();
    Element::new(Kind::Widget(Rc::new(Keeping { keys })), children, false)
}

fn page(key: u64, name: &'static str) -> E {
    Tracer { name, ..Tracer::new(100.0, 40.0) }.element().key(key)
}

#[test]
fn a_kept_child_waits_out_of_the_view_and_comes_back_with_its_state() {
    let mut retained = reconcile(None, &keeping(&[1, 2], vec![page(1, "Home")]).node, "Pages");
    stamp(&mut retained.children[0], 9);
    let retained = reconcile(Some(retained), &keeping(&[1, 2], vec![page(2, "Wi-Fi")]).node, "P");
    assert_eq!(retained.children.len(), 1);
    assert_eq!(state(&retained.children[0]), None, "the new page starts fresh");
    assert_eq!(retained.stash.len(), 1, "the page left is kept");
    let back = reconcile(Some(retained), &keeping(&[1, 2], vec![page(1, "Home")]).node, "Pages");
    assert_eq!(state(&back.children[0]), Some(9));
    assert_eq!(back.stash.len(), 1, "the page that left this time waits in its place");
}

#[test]
fn a_kept_child_is_dropped_once_its_key_leaves_the_list() {
    let mut retained = reconcile(None, &keeping(&[1], vec![page(1, "Home")]).node, "Pages");
    stamp(&mut retained.children[0], 9);
    let (retained, kept) = reconcile_keeping(
        Some(retained),
        &keeping(&[1], vec![]).node,
        "Pages",
        None,
        &mut Vec::new(),
    );
    assert_eq!(kept.stashed.len(), 1);
    let (retained, kept) = reconcile_keeping(
        Some(retained),
        &keeping(&[], vec![]).node,
        "Pages",
        None,
        &mut Vec::new(),
    );
    assert_eq!(kept.dropped, [(retained.serial, ElementKey::new(1_u64))]);
    assert!(retained.stash.is_empty());
    let back = reconcile(Some(retained), &keeping(&[1], vec![page(1, "Home")]).node, "Pages");
    assert_eq!(state(&back.children[0]), None, "a dropped page starts fresh");
}

#[test]
fn a_child_with_a_key_its_parent_does_not_keep_is_dropped_when_it_leaves() {
    let mut retained = reconcile(None, &keeping(&[2], vec![page(1, "Home")]).node, "Pages");
    stamp(&mut retained.children[0], 9);
    let retained = reconcile(Some(retained), &keeping(&[2], vec![]).node, "Pages");
    assert!(retained.stash.is_empty());
}

fn names(window: &mut WindowTree) -> Vec<String> {
    fn gather(nodes: &[crate::window_tree::access::AccessNode], out: &mut Vec<String>) {
        for node in nodes {
            if let Some(name) = node.node.name() {
                out.push(name.untranslated().into_owned());
            }
            gather(&node.children, out);
        }
    }
    let mut out = Vec::new();
    gather(&window.access_nodes(), &mut out);
    out
}

#[test]
fn a_stashed_child_is_never_hit_or_described_and_keeps_the_serial_focused_in_it() {
    let mut window = WindowTree::new(Env::for_tests());
    let size = Size::new(300.0, 200.0);
    window.show(&keeping(&[1, 2], vec![page(1, "Home")]).node);
    window.layout(size);
    let home = window.serial_at(&[0]).expect("the first page shows");
    let stack = window.serial_at(&[]).expect("the stack shows");
    window.set_focus(Some(vec![0]));
    let first_number = window.access_nodes()[0].id;

    window.show(&keeping(&[1, 2], vec![page(2, "Wi-Fi")]).node);
    window.layout(size);
    assert_eq!(names(&mut window), ["Wi-Fi"], "the reader hears only the page shown");
    let wifi = window.serial_at(&[0]).expect("the second page shows");
    let hit = window.hit(Point::new(10.0, 10.0));
    let serials: Vec<u64> = hit.iter().filter_map(|path| window.serial_at(path)).collect();
    assert!(serials.contains(&wifi) && !serials.contains(&home), "{serials:?}");
    assert_eq!(window.path_of_serial(home), None, "the focus cannot find it");
    assert_eq!(window.stashed_focus(stack, &ElementKey::new(1_u64)), Some(home));

    window.show(&keeping(&[1, 2], vec![page(1, "Home")]).node);
    window.layout(size);
    assert_eq!(window.serial_at(&[0]), Some(home), "it came back as it was");
    assert_eq!(window.stashed_focus(stack, &ElementKey::new(1_u64)), Some(home));
    assert_eq!(names(&mut window), ["Home"]);
    let number = window.access_nodes()[0].id;
    assert_ne!(number, first_number, "its reader number was given up and given anew");

    window.show(&keeping(&[], vec![]).node);
    window.layout(size);
    assert_eq!(window.stashed_focus(stack, &ElementKey::new(1_u64)), None);
}

/// The window's pixels, premultiplied red, green, blue and alpha.
fn pixels(window: &mut WindowTree, width: u16, height: u16) -> Vec<u8> {
    use dukui_render::tiles::{CallingThread, Pixels, Renderer};
    let scene = window.paint();
    let mut data = vec![0_u8; usize::from(width) * usize::from(height) * 4];
    let mut pixels = Pixels::new(&mut data, width, height, usize::from(width) * 4).unwrap();
    Renderer::new().draw(&scene, &mut pixels, None, &CallingThread);
    data
}

#[test]
fn a_stashed_child_is_drawn_where_it_was_when_its_parent_asks() {
    let mut window = WindowTree::new(Env::for_tests());
    let size = Size::new(40.0, 30.0);
    window.show(&keeping(&[1], vec![page(1, "Home")]).node);
    window.layout(size);
    let shown = pixels(&mut window, 40, 30);
    window.show(&keeping(&[1], vec![]).node);
    window.layout(size);
    assert_eq!(pixels(&mut window, 40, 30), shown, "the stack draws its kept page");
    window.show(&boxed::<()>("empty", vec![]).node);
    window.layout(size);
    assert_ne!(pixels(&mut window, 40, 30), shown, "the page draws something");
}

#[test]
fn siblings_with_ids_in_a_deferred_view_match_by_id_and_not_by_place() {
    let first: E = boxed("column", vec![field(1).id("to"), field(2).id("subject")]);
    let swapped: E = boxed("column", vec![field(2).id("subject"), field(1).id("to")]);
    let mut retained = reconcile(None, &filled(first), "Mail");
    stamp(at_mut(&mut retained, &[0, 0]), 1);
    stamp(at_mut(&mut retained, &[0, 1]), 2);
    let retained = reconcile(Some(retained), &filled(swapped), "Mail");
    assert_eq!(state(at(&retained, &[0, 0])), Some(2), "the subject kept its state");
    assert_eq!(state(at(&retained, &[0, 1])), Some(1), "the recipient kept its state");
}

#[test]
fn a_node_never_takes_the_state_of_a_sibling_with_another_id_in_a_deferred_view() {
    let first: E = boxed("column", vec![boxed("pane", vec![]).id("folders")]);
    let other: E = boxed("column", vec![boxed("pane", vec![]).id("messages")]);
    let mut retained = reconcile(None, &filled(first), "Mail");
    stamp(at_mut(&mut retained, &[0, 0]), 1);
    let retained = reconcile(Some(retained), &filled(other), "Mail");
    assert_eq!(state(at(&retained, &[0, 0])), None);
}

#[test]
fn a_node_leaving_a_deferred_view_leaves_from_the_parent_it_was_in() {
    let fade = || boxed::<()>("row", vec![]).transition(crate::motion::Transition::Fade);
    let first: E = boxed("list", vec![fade(), fade().key(4_u64)]);
    let mut retained = reconcile(None, &filled(first), "Mail");
    // The window tree gives a node its element's modifiers as it shows it.
    for row in [0, 1] {
        at_mut(&mut retained, &[0, row]).modifiers = Rc::clone(&fade().node.modifiers);
    }
    let list = at(&retained, &[0]).serial;
    let mut left = Vec::new();
    let (_, _) =
        reconcile_keeping(Some(retained), &filled(boxed("list", vec![])), "Mail", None, &mut left);
    let parents: Vec<u64> = left.iter().map(|left| left.parent).collect();
    assert_eq!(parents, [list, list], "each row leaves over the list, not the deferred view");
}

/// A window that shows its part in a layout for the room it has.
struct Holding {
    mail: Part<Mail>,
}

impl Holding {
    fn layout(&self, _: &Ask) -> Element<MailCommand> {
        crate::part!(self.mail).into_element()
    }
}

impl Component for Holding {
    type Command = MailCommand;

    fn view(&self) -> Element<MailCommand> {
        deferred(Holding::layout, another_class)
    }

    fn run(&mut self, _: MailCommand, _: &mut Cx<Holding>) {}
}

/// Its view is not read when a deferred view is built, so it shows nothing,
/// which nobody is left to wonder about.
#[test]
#[should_panic(expected = "stands in what a deferred view of")]
fn a_part_in_what_a_deferred_view_built_is_a_bug() {
    TestApp::showing(Holding { mail: Part::new(Mail::default()) }).settle();
}
