// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's tree: what a later view lays out again, the pixels it
//! paints, what is under a point through transforms and scrolls, where
//! events go, and the accessibility nodes.

use std::rc::Rc;
use std::time::Duration;

use accesskit::{Action as Asks, ActionData, ActionRequest, NodeId, TreeId};
use dukui_platform::{Headless, Key, Modifiers, Named, Platform, WindowOptions};
use dukui_render::tiles::{CallingThread, Pixels, Renderer};
use dukui_tokens::{FIRST_LINE, Resolved, Token};

use super::WindowTree;
use super::access::Numbers;
use super::env::Env;
use crate::access::{Action, Role};
use crate::command::Route;
use crate::controls::canvas;
use crate::element::{Act, Element, IntoElement, Kind};
use crate::layout::{
    Children, Constraints, Layout, Length, Point, Rect, Size, Vector, layout, scroll,
};
use crate::menu::Entry;
use crate::render::Transform;
use crate::style::{Border, Color, ControlSize, Elevation, Ground, Outline, Scheme};
use crate::widget::probe::{Tracer, probe, reading};
use crate::widget::{
    Event, Focus, KeyEvent, KeySet, PointerButton, PointerEvent, PointerKind, PointerPhase,
    pointer, wheel,
};
use crate::{Attributes, Commands, Text, col, menu, menu_bar, row};

type E = Element<()>;

#[derive(Clone, Debug, PartialEq)]
struct Save;

impl Commands for Save {
    fn id(&self) -> &'static str {
        "editor.save"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// The commands of a view whose parts are read as one.
#[derive(Clone, Debug, PartialEq)]
enum Edit {
    Share,
}

impl Commands for Edit {
    fn id(&self) -> &'static str {
        "editor.share"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

fn shown_in(env: Env, element: &E, width: f64, height: f64) -> WindowTree {
    let mut window = WindowTree::new(env);
    window.show(&element.node);
    window.layout(Size::new(width, height));
    window
}

fn shown(element: &E, width: f64, height: f64) -> WindowTree {
    shown_in(Env::for_tests(), element, width, height)
}

/// The window's pixels, premultiplied red, green, blue and alpha.
fn pixels(window: &mut WindowTree, width: u16, height: u16) -> Vec<u8> {
    let scene = window.paint();
    let mut data = vec![0_u8; usize::from(width) * usize::from(height) * 4];
    let mut pixels = Pixels::new(&mut data, width, height, usize::from(width) * 4).unwrap();
    Renderer::new().draw(&scene, &mut pixels, None, &CallingThread);
    data
}

fn pixel(data: &[u8], width: u16, x: u16, y: u16) -> [u8; 4] {
    let at = (usize::from(y) * usize::from(width) + usize::from(x)) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn token(tokens: &Resolved, token: Token) -> [u8; 4] {
    let color = tokens.color(token);
    [color.red, color.green, color.blue, color.alpha]
}

fn near(one: [u8; 4], other: [u8; 4]) -> bool {
    one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= 2)
}

#[test]
fn a_later_view_lays_out_only_what_changed() {
    let still = Tracer::new(20.0, 10.0);
    let growing = Tracer::new(20.0, 10.0);
    let view = |width| {
        col![still.element(), Tracer { size: Size::new(width, 10.0), ..growing.clone() }.element()]
    };
    let mut window = shown(&view(20.0), 200.0, 100.0);
    assert_eq!((still.layouts.get(), growing.layouts.get()), (1, 1));
    assert!(!window.needs_layout());
    assert!(window.needs_paint());
    window.paint();
    assert!(!window.needs_paint());

    window.show(&view(20.0).node);
    assert!(!window.needs_layout(), "an equal view changes nothing");
    window.show(&view(30.0).node);
    assert!(window.needs_layout());
    window.layout(Size::new(200.0, 100.0));
    assert_eq!(
        (still.layouts.get(), growing.layouts.get()),
        (1, 2),
        "the unchanged child keeps its layout"
    );
    assert_eq!(window.node(&[1]).unwrap().place.width(), 30.0);

    window.set_env(Env::for_tests());
    assert!(window.needs_layout(), "a changed environment lays everything out again");
}

#[test]
fn children_that_swap_places_are_laid_out_where_they_now_are() {
    let view = |keys: [u64; 2]| {
        let rows = keys.map(|key| probe::<()>(10.0 * key as f64, 10.0 * key as f64).key(key));
        let [first, second] = rows;
        col![first, second].spacing(0.0)
    };
    let mut window = shown(&view([1, 2]), 100.0, 100.0);
    assert_eq!(window.node(&[1]).unwrap().place.top(), 10.0);
    window.paint();
    window.show(&view([2, 1]).node);
    assert!(window.needs_layout(), "the same children in another order");
    window.layout(Size::new(100.0, 100.0));
    let places: Vec<Rect> = (0..2).map(|at| window.node(&[at]).unwrap().place).collect();
    assert_eq!(
        places,
        [
            Rect::new(Point::new(0.0, 0.0), Size::new(20.0, 20.0)),
            Rect::new(Point::new(0.0, 20.0), Size::new(10.0, 10.0)),
        ]
    );
}

/// A layout that takes all the width it may, whatever its child takes, and
/// gives it to the child.
struct Wide;

impl Layout for Wide {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let child = children.measure(0, room);
        Size::new(room.max.width, child.height)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        children.place(0, bounds.origin, bounds.size);
    }
}

/// The scroll lays its content out once without its bar and once beside it.
#[test]
fn a_child_given_less_beside_a_scroll_bar_is_not_clipped() {
    let short = col![probe(20.0, 10.0)];
    let content = col![layout(Wide, [short]), probe(20.0, 300.0)];
    let view: E = scroll(content).into_element();
    let mut window = shown(&view, 200.0, 100.0);
    window.paint();
    let place = window.node(&[0, 0, 0]).unwrap().place;
    assert!(place.width() < 200.0, "the bar has room: {place:?}");
    assert_eq!(crate::log::take(), [""; 0]);
}

/// A [`Wide`] that counts how often it is laid out.
struct Counted;

thread_local! {
    static LAID_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Layout for Counted {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        LAID_OUT.set(LAID_OUT.get() + 1);
        Wide.size(room, children)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        Wide.place(bounds, children);
    }
}

/// A layout of a parent is one of its child, and not of each below it twice as
/// many as of the one above.
#[test]
fn a_deep_tree_beside_a_scroll_bar_is_laid_out_twice_at_each_depth() {
    let laid_out = |depth: usize, height: f64| {
        let mut deep: E = col![probe(20.0, 10.0)];
        for _ in 0..depth {
            deep = layout(Counted, [deep]);
        }
        let view: E = scroll(col![deep, probe(20.0, height)]).into_element();
        LAID_OUT.set(0);
        shown(&view, 200.0, 100.0);
        LAID_OUT.get()
    };
    for depth in [1, 4, 16] {
        assert_eq!(laid_out(depth, 20.0), depth, "with no bar");
        assert_eq!(laid_out(depth, 300.0), 2 * depth, "once without the bar and once beside it");
    }
}

/// A layout that asks its child twice under the same constraints.
struct Twice;

impl Layout for Twice {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        children.measure(0, Constraints::width(40.0));
        children.measure(0, Constraints::width(40.0));
        room.min
    }

    fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
        let size = children.measure(0, Constraints::width(40.0));
        children.place(0, Point::new(0.0, 0.0), size);
    }
}

#[test]
fn asking_again_under_the_same_constraints_costs_nothing() {
    let child = Tracer::new(20.0, 10.0);
    let window = shown(&layout(Twice, [child.element()]), 100.0, 100.0);
    assert_eq!(child.layouts.get(), 1);
    assert_eq!(
        window.node(&[0]).unwrap().place,
        Rect::new(Point::new(0.0, 0.0), Size::new(40.0, 10.0))
    );
}

#[test]
fn it_paints_the_ground_and_each_widget() {
    let tokens = Resolved::built_in();
    let mut window = shown(&col![probe(20.0, 20.0)], 40.0, 40.0);
    let data = pixels(&mut window, 40, 40);
    assert_eq!(pixel(&data, 40, 10, 10), token(tokens, Token::Accent));
    assert_eq!(pixel(&data, 40, 30, 30), token(tokens, Token::Background));
}

#[test]
fn opacity_blends_a_widget_with_what_is_under_it() {
    let tokens = Resolved::built_in();
    let mut window = shown(&col![probe(20.0, 20.0).opacity(0.5)], 40.0, 40.0);
    let data = pixels(&mut window, 40, 40);
    let (accent, ground) = (token(tokens, Token::Accent), token(tokens, Token::Background));
    let half: [u8; 4] =
        std::array::from_fn(|i| ((u16::from(accent[i]) + u16::from(ground[i])) / 2) as u8);
    assert!(near(pixel(&data, 40, 10, 10), half), "{:?} is not {half:?}", pixel(&data, 40, 10, 10));
}

#[test]
fn a_clip_cuts_what_its_children_draw() {
    let tokens = Resolved::built_in();
    let moved = || col![probe(20.0, 20.0).offset(Vector::new(15.0, 0.0))];
    let boxed = |clipped: bool| {
        let inner = moved().width(Length::Fixed(20.0)).height(Length::Fixed(20.0));
        col![if clipped { inner.clip(Outline::Rect) } else { inner }]
    };
    let mut window = shown(&boxed(false), 40.0, 40.0);
    assert_eq!(pixel(&pixels(&mut window, 40, 40), 40, 30, 10), token(tokens, Token::Accent));
    let mut window = shown(&boxed(true), 40.0, 40.0);
    let data = pixels(&mut window, 40, 40);
    assert_eq!(pixel(&data, 40, 30, 10), token(tokens, Token::Background));
    assert_eq!(pixel(&data, 40, 18, 10), token(tokens, Token::Accent));
}

#[test]
fn a_border_is_drawn_inside_the_edge() {
    let tokens = Resolved::built_in();
    let mut window = shown(&col![probe(20.0, 20.0).border(Border::Focus)], 40.0, 40.0);
    let data = pixels(&mut window, 40, 40);
    let focus = tokens.color_named("focus").unwrap();
    assert_eq!(pixel(&data, 40, 0, 10), [focus.red, focus.green, focus.blue, focus.alpha]);
    assert_eq!(pixel(&data, 40, 10, 10), token(tokens, Token::Accent));
}

#[test]
fn a_pane_has_its_own_ground_to_its_edges() {
    let tokens = Resolved::built_in();
    let view = row![col![probe(20.0, 20.0)].padding(10.0).ground(Ground::Pane), probe(10.0, 10.0)];
    let data = pixels(&mut shown(&view.spacing(5.0), 60.0, 40.0), 60, 40);
    for (across, down) in [(0, 0), (5, 20), (39, 39)] {
        assert_eq!(pixel(&data, 60, across, down), token(tokens, Token::Pane));
    }
    assert_eq!(pixel(&data, 60, 20, 20), token(tokens, Token::Accent), "its content is over it");
    assert_eq!(pixel(&data, 60, 42, 20), token(tokens, Token::Background), "beside it");
}

#[test]
fn an_upright_divider_is_as_high_as_the_row_it_stands_in() {
    let tokens = Resolved::built_in();
    let view = row![probe(20.0, 20.0), crate::divider().vertical(), probe(20.0, 40.0)];
    let data = pixels(&mut shown(&view.spacing(0.0), 60.0, 40.0), 60, 40);
    for down in [0, 20, 39] {
        assert_eq!(pixel(&data, 60, 20, down), token(tokens, Token::Border));
    }
    assert_eq!(pixel(&data, 60, 21, 20), token(tokens, Token::Accent), "it is one pixel wide");
}

#[test]
fn words_on_a_chosen_ground_have_the_color_that_reads_there() {
    let tokens = Resolved::built_in();
    let inked = || {
        let words = crate::canvas(|painter, cx| {
            painter.fill(&Rect::new(Point::new(0.0, 0.0), cx.size()), cx.ink(Token::Muted));
        });
        col![words.width(Length::Fixed(20.0)).height(Length::Fixed(20.0))].padding(10.0)
    };
    let data = pixels(&mut shown(&inked(), 40.0, 40.0), 40, 40);
    assert_eq!(pixel(&data, 40, 20, 20), token(tokens, Token::Muted));
    assert_eq!(pixel(&data, 40, 5, 20), token(tokens, Token::Background));

    let data = pixels(&mut shown(&inked().ground(Ground::Chosen), 40.0, 40.0), 40, 40);
    let border = tokens.color_named("item.selected.border").unwrap();
    let border = [border.red, border.green, border.blue, border.alpha];
    assert_eq!(pixel(&data, 40, 0, 20), border);
    assert_ne!(pixel(&data, 40, 0, 0), border, "its corners are round");
    let (ink, muted) = (pixel(&data, 40, 20, 20), token(tokens, Token::Muted));
    assert!(ink[..3].iter().zip(&muted[..3]).all(|(ink, muted)| ink >= muted) && ink != muted);

    // A pane on it is a ground of its own again.
    let view = col![inked().ground(Ground::Pane)].ground(Ground::Chosen);
    let data = pixels(&mut shown(&view, 40.0, 40.0), 40, 40);
    assert_eq!(pixel(&data, 40, 20, 20), muted);
}

#[test]
fn a_shadow_darkens_the_ground_below_a_raised_element() {
    let tokens = Resolved::built_in();
    let view = col![probe(20.0, 20.0).shadow(Elevation::Raised)].padding(10.0);
    let mut window = shown(&view, 60.0, 60.0);
    let data = pixels(&mut window, 60, 60);
    let ground = token(tokens, Token::Background);
    let below = pixel(&data, 60, 20, 32);
    assert!(
        below[..3].iter().zip(&ground[..3]).all(|(shade, ground)| shade <= ground)
            && below != ground
    );
}

#[test]
fn a_scheme_region_paints_with_its_own_tokens() {
    let red =
        Resolved::read(format!("{FIRST_LINE}\n{} #FF0000FF\n", Token::Accent.name()).as_bytes())
            .unwrap();
    let mut env = Env::for_tests();
    env.add_scheme(Scheme::Light, Rc::new(red));
    let view = row![probe(20.0, 20.0), probe(20.0, 20.0).scheme(Scheme::Light)].spacing(0.0);
    let mut window = shown_in(env, &view, 40.0, 20.0);
    let data = pixels(&mut window, 40, 20);
    assert_eq!(pixel(&data, 40, 10, 10), token(Resolved::built_in(), Token::Accent));
    assert_eq!(pixel(&data, 40, 30, 10), [0xFF, 0, 0, 0xFF]);
}

#[test]
fn a_debug_build_hatches_the_clipped_edge() {
    let mut window = shown(&row![probe(60.0, 10.0), probe(60.0, 10.0)].spacing(0.0), 100.0, 10.0);
    let data = pixels(&mut window, 100, 10);
    let red = (94..100).flat_map(|x| (0..10).map(move |y| (x, y))).any(|(x, y)| {
        let [r, g, b, _] = pixel(&data, 100, x, y);
        r > g.saturating_add(60) && r > b.saturating_add(60)
    });
    assert!(red, "the end edge of the clipped child is striped");
    assert_eq!(crate::log::take().len(), 1);
}

/// A scroll over a wide child and a child scaled twice and turned a
/// quarter about its center, scrolled to its end.
fn scrolled_and_turned(target: &Tracer) -> WindowTree {
    let turned = target.element().rotate(90.0).scale(2.0);
    let view: E = scroll(col![probe(150.0, 80.0), turned]).into_element();
    let mut window = shown(&view, 200.0, 100.0);
    assert!(window.event(&wheel(Point::new(100.0, 50.0), Vector::new(0.0, 7.0), true)).handled);
    window.layout(Size::new(200.0, 100.0));
    window
}

#[test]
fn hit_testing_follows_a_turned_scaled_and_scrolled_child() {
    let target = Tracer::new(40.0, 20.0);
    let view: E =
        scroll(col![probe(150.0, 80.0), target.element().rotate(90.0).scale(2.0)]).into_element();
    let window = shown(&view, 200.0, 100.0);
    assert_eq!(
        window.hit(Point::new(20.0, 52.0)),
        [vec![0, 0], vec![0], vec![]],
        "unscrolled, the wide child"
    );

    let window = scrolled_and_turned(&target);
    assert_eq!(
        window.node(&[0, 1]).unwrap().place,
        Rect::new(Point::new(0.0, 80.0), Size::new(40.0, 20.0))
    );
    assert_eq!(
        window.hit(Point::new(20.0, 52.0)),
        [vec![0, 1], vec![0], vec![]],
        "drawn 40 by 80 about (20, 90)"
    );
    assert_eq!(
        window.hit(Point::new(50.0, 90.0)),
        [vec![0], vec![]],
        "its place, scaled, would reach here"
    );
}

#[test]
fn a_press_reaches_the_widget_in_its_own_points_and_sends_its_command() {
    let target =
        Tracer { act: Some(Act::new(Rc::new(Save), Route::Own)), ..Tracer::new(40.0, 20.0) };
    let mut window = scrolled_and_turned(&target);
    let dispatched = window.event(&pointer(PointerPhase::Down, Point::new(20.0, 52.0)));
    assert!(dispatched.handled);
    assert_eq!(
        dispatched.sent.iter().map(|(_, act)| act.command.id()).collect::<Vec<_>>(),
        ["editor.save"]
    );
    let seen = target.seen.borrow();
    let Some(Event::Pointer(press)) = seen.last() else { panic!("the probe got {seen:?}") };
    let local = press.position();
    assert!(
        (local.y - 10.0).abs() < 1e-6 && (local.x - 1.0).abs().min((local.x - 39.0).abs()) < 1e-6,
        "{local:?}"
    );
}

#[test]
fn keys_go_to_the_focus_and_up_and_actions_to_their_node() {
    let target =
        Tracer { act: Some(Act::new(Rc::new(Save), Route::Own)), ..Tracer::new(40.0, 20.0) };
    let mut window = shown(&col![probe(10.0, 10.0), target.element()], 100.0, 100.0);
    window.set_focus(Some(vec![1]));
    let key = KeyEvent::new(
        &dukui_platform::KeyEvent {
            window: dukui_platform::WindowId(1),
            key: Key::Named(Named::Enter),
            code: 28,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        },
        KeySet::default(),
    );
    assert!(!window.event(&Event::Key(key)).handled, "a probe leaves keys to the nodes above it");
    assert!(matches!(target.seen.borrow().last(), Some(Event::Key(_))));
    window.access("Notes");
    let node = NodeId(window.access_nodes()[1].id.into());
    let dispatched = window.act(node, Action::Default);
    assert!(dispatched.handled);
    assert_eq!(dispatched.sent.len(), 1);
}

#[test]
fn access_nodes_skip_layouts_and_read_a_group_as_one() {
    let view = col![
        probe(30.0, 10.0),
        row![probe(10.0, 10.0), probe(10.0, 10.0)].read_as_one(),
        probe(30.0, 10.0).accessible_name(Text::verbatim("Save")).heading_level(2),
        probe(40.0, 20.0).rotate(90.0),
    ]
    .spacing(0.0);
    let mut window = shown(&view, 200.0, 100.0);
    let nodes = window.access_nodes();
    let paths: Vec<&[usize]> = nodes.iter().map(|node| node.path.as_slice()).collect();
    assert_eq!(paths, [&[0][..], &[1], &[2], &[3]], "the column has no node of its own");

    assert_eq!(nodes[0].node.role(), Some(Role::Button));
    assert_eq!(nodes[0].bounds, Rect::new(Point::new(0.0, 0.0), Size::new(30.0, 10.0)));
    assert_eq!(nodes[1].node.role(), Some(Role::Group));
    assert_eq!(nodes[1].node.parts(), [Text::verbatim("probe"), Text::verbatim("probe")]);
    assert!(nodes[1].children.is_empty(), "read as one, its parts are not read again");
    assert_eq!(nodes[2].node.role(), Some(Role::Heading));
    assert_eq!(nodes[2].node.heading_level(), Some(2));
    assert_eq!(nodes[2].node.name(), Some(&Text::verbatim("Save")));

    let turned = nodes[3].bounds;
    let expected = Rect::new(Point::new(10.0, 20.0), Size::new(20.0, 40.0));
    for (got, want) in [
        (turned.left(), 10.0),
        (turned.top(), 20.0),
        (turned.right(), 30.0),
        (turned.bottom(), 60.0),
    ] {
        assert!((got - want).abs() < 1e-9, "{turned:?} is not {expected:?}");
    }
}

/// With the keyboard on a control of a group that is read as one, as the
/// button in a list's row, the reader said the group again, or nothing.
#[test]
fn a_control_in_a_group_read_as_one_is_told_while_it_has_the_keyboard() {
    let button = || Tracer { focus: Focus::Stop, name: "Go on", ..Tracer::new(10.0, 10.0) };
    let view = col![row![probe(10.0, 10.0), button().element()].read_as_one()];
    let mut window = shown(&view, 200.0, 100.0);
    assert!(window.access_nodes()[0].children.is_empty());

    window.set_focus(Some(vec![0, 1]));
    let nodes = window.access_nodes();
    let [group] = nodes.as_slice() else { panic!("{} nodes", nodes.len()) };
    assert_eq!(group.node.parts().len(), 2, "the group's own words stay");
    let [control] = group.children.as_slice() else { panic!("not the control alone") };
    assert_eq!(
        (&*control.path, control.node.name()),
        (&[0, 1][..], Some(&Text::verbatim("Go on")))
    );
    assert_eq!(super::focused(&nodes, &[0, 1]), Some(control.id));

    window.set_focus(None);
    assert!(window.access_nodes()[0].children.is_empty());
}

#[test]
fn a_press_on_the_padding_is_not_a_press_on_the_control() {
    let target =
        Tracer { act: Some(Act::new(Rc::new(Save), Route::Own)), ..Tracer::new(20.0, 20.0) };
    let mut window = shown(&col![target.element().padding(5.0)], 100.0, 100.0);
    let on_padding = window.event(&pointer(PointerPhase::Down, Point::new(2.0, 2.0)));
    assert!(on_padding.handled && on_padding.sent.is_empty());
    let inside = window.event(&pointer(PointerPhase::Down, Point::new(10.0, 10.0)));
    assert_eq!(inside.sent.len(), 1);
}

#[test]
fn a_control_size_holds_for_the_region_below_it() {
    let (outer, inner) = (Tracer::new(10.0, 10.0), Tracer::new(10.0, 10.0));
    let view = col![outer.element(), col![inner.element()].control_size(ControlSize::Large)]
        .control_size(ControlSize::Small);
    shown(&view, 100.0, 100.0);
    assert_eq!(
        (outer.control_size.get(), inner.control_size.get()),
        (ControlSize::Small, ControlSize::Large)
    );
}

#[test]
fn a_text_run_is_where_the_text_is_drawn() {
    let mut window = shown(&col![reading("ab")].padding(4.0), 100.0, 100.0);
    let nodes = window.access_nodes();
    let run = &nodes[0].node.text_runs()[0];
    assert_eq!(run.rect, Rect::new(Point::new(4.0, 4.0), Size::new(14.0, 15.0)));
    assert_eq!(run.character_ends, [1, 2]);
}

#[test]
fn bounds_and_text_runs_are_in_the_window_s_points_at_200_percent_text() {
    let mut env = Env::for_tests();
    env.text_size = 2.0;
    let view = col![probe(30.0, 10.0), reading("ab")].spacing(0.0).padding(4.0);
    let mut window = shown_in(env, &view, 100.0, 100.0);
    let nodes = window.access_nodes();
    assert_eq!(nodes[0].bounds, Rect::new(Point::new(8.0, 8.0), Size::new(60.0, 20.0)));
    let run = &nodes[1].node.text_runs()[0];
    assert_eq!(run.rect, Rect::new(Point::new(8.0, 28.0), Size::new(28.0, 30.0)));
    let update = window.access("Notes").unwrap();
    let probe = NodeId(nodes[0].id.into());
    let (_, sent) = update.nodes.iter().find(|(id, _)| *id == probe).unwrap();
    assert_eq!(sent.bounds(), Some(accesskit::Rect { x0: 8.0, y0: 8.0, x1: 68.0, y1: 28.0 }));
}

#[test]
fn a_widget_s_node_keeps_its_number_while_the_widget_lives() {
    let numbers = |window: &mut WindowTree| -> Vec<u32> {
        window.access_nodes().iter().map(|node| node.id).collect()
    };
    let mut window = shown(&col![probe(10.0, 10.0), probe(10.0, 10.0)], 100.0, 100.0);
    let first = numbers(&mut window);
    window.show(&col![probe::<()>(10.0, 10.0), probe(10.0, 10.0), probe(10.0, 10.0)].node);
    window.layout(Size::new(100.0, 100.0));
    let second = numbers(&mut window);
    assert_eq!(second[..2], first[..], "a later view keeps its widgets' numbers");
    assert!(!first.contains(&second[2]), "a new widget takes a new number");

    window.show(&col![row![probe::<()>(10.0, 10.0)], probe(10.0, 10.0), probe(10.0, 10.0)].node);
    window.layout(Size::new(100.0, 100.0));
    let third = numbers(&mut window);
    assert!(!second.contains(&third[0]), "a widget in a new row is a new widget");
    assert_eq!(third[1..], second[..2], "the first two probes match the last view's first two");
}

#[test]
fn after_the_whole_tree_only_what_changed_is_sent() {
    let named =
        |name| col![Tracer { name, ..Tracer::new(10.0, 10.0) }.element(), probe(10.0, 10.0)];
    let mut window = shown(&named("one"), 100.0, 100.0);
    let whole = window.access("Notes").expect("the first update holds the whole tree");
    assert!(whole.tree.is_some());
    assert_eq!(whole.nodes.len(), 3, "the window's own node and its two widgets'");
    let [one, two] = [0, 1].map(|at| NodeId(window.access_nodes()[at].id.into()));
    assert!(window.access("Notes").is_none(), "nothing changed");

    window.show(&named("two").node);
    window.layout(Size::new(100.0, 100.0));
    let changed = window.access("Notes").expect("a name changed");
    assert!(changed.tree.is_none());
    let sent: Vec<(NodeId, Option<&str>)> =
        changed.nodes.iter().map(|(id, node)| (*id, node.label())).collect();
    assert_eq!(sent, [(one, Some("two"))]);

    window.set_focus(Some(vec![1]));
    let moved = window.access("Notes").expect("the focus moved");
    assert!(moved.nodes.is_empty());
    assert_eq!(moved.focus, two);

    window.show(&col![probe::<()>(10.0, 10.0)].node);
    window.layout(Size::new(100.0, 100.0));
    let gone = window.access("Notes").expect("a widget went");
    let parents: Vec<Vec<NodeId>> =
        gone.nodes.iter().map(|(_, node)| node.children().to_vec()).collect();
    assert_eq!(parents.len(), 2, "the window's node and the widget now named \"probe\"");
    assert!(parents.contains(&vec![one]), "the window holds the one widget left");

    window.restart_access();
    assert!(window.access("Notes").unwrap().tree.is_some(), "a new reader gets the whole tree");
}

#[test]
fn a_reader_s_asks_reach_the_widget_and_the_commands_its_element_offers() {
    let target =
        Tracer { act: Some(Act::new(Rc::new(Save), Route::Own)), ..Tracer::new(40.0, 20.0) };
    let view: Element<Save> = col![target.element::<Save>().offer(Save)];
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(100.0, 100.0));
    let update = window.access("Notes").unwrap();
    let node = NodeId(window.access_nodes()[0].id.into());
    let (_, sent) = update.nodes.iter().find(|(id, _)| *id == node).unwrap();
    let [named] = sent.custom_actions() else { panic!("the offer is a named command") };
    let ask =
        |action, data| ActionRequest { action, target_tree: TreeId::ROOT, target_node: node, data };

    let pressed = window.perform(&ask(Asks::Click, None));
    assert!(pressed.handled && pressed.sent.len() == 1, "the default action is a press");
    let ran = window.perform(&ask(Asks::CustomAction, Some(ActionData::CustomAction(named.id))));
    let ids: Vec<&str> = ran.sent.iter().map(|(_, act)| act.command.id()).collect();
    assert_eq!(ids, ["editor.save"]);
    let unknown =
        window.perform(&ask(Asks::CustomAction, Some(ActionData::CustomAction(named.id + 1))));
    assert!(!unknown.handled && unknown.sent.is_empty());

    let seen = target.seen.borrow().len();
    for refused in [
        ask(Asks::Increment, None),
        ask(Asks::SetValue, Some(ActionData::NumericValue(f64::NAN))),
        ask(Asks::SetValue, Some(ActionData::Value("NaN".into()))),
        ask(Asks::ShowContextMenu, None),
        ask(Asks::ScrollIntoView, None),
    ] {
        assert!(!window.perform(&refused).handled, "{:?}", refused.action);
    }
    assert_eq!(target.seen.borrow().len(), seen, "the probe offers none of these");
    assert!(window.perform(&ask(Asks::Focus, None)).handled, "every node takes the focus");
    assert!(matches!(target.seen.borrow().last(), Some(Event::Action(Action::Focus))));
}

#[test]
fn a_press_that_nothing_takes_sends_the_command_of_what_it_is_outside_of() {
    let control =
        Tracer { act: Some(Act::new(Rc::new(Save), Route::Own)), ..Tracer::new(40.0, 20.0) };
    let ground = || Tracer { handles: false, ..Tracer::new(40.0, 20.0) }.element::<Save>();
    let view: Element<Save> =
        col![control.element::<Save>(), ground().on_press_outside(Save), ground()].spacing(0.0);
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(100.0, 100.0));
    let mut sent_at = |at: (f64, f64), button| {
        let at = Point::new(at.0, at.1);
        let press =
            PointerEvent::builder(PointerKind::Mouse, PointerPhase::Down, at, Duration::ZERO);
        window.event(&Event::Pointer(press.of_button(button, &[button]))).sent
    };
    let beside = sent_at((5.0, 55.0), PointerButton::Primary);
    assert_eq!(beside.len(), 1);
    assert_eq!(beside[0].0, [1], "it is the element's own command");
    assert!(sent_at((5.0, 30.0), PointerButton::Primary).is_empty(), "the press is on it");
    assert_eq!(sent_at((5.0, 5.0), PointerButton::Primary).len(), 1, "the control's own alone");
    assert!(sent_at((5.0, 55.0), PointerButton::Secondary).is_empty(), "it opens a menu");
}

#[test]
fn a_reader_s_ask_reaches_its_widget_after_a_view_moved_it_before_the_next_update() {
    let saver =
        Tracer { act: Some(Act::new(Rc::new(Save), Route::Own)), ..Tracer::new(40.0, 20.0) };
    let view = |saver_first: bool| -> Element<Save> {
        let (still, saving) = (probe::<Save>(10.0, 10.0).key(1), saver.element::<Save>().key(2));
        if saver_first { col![saving, still] } else { col![still, saving.offer(Save)] }
    };
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view(false).node);
    window.layout(Size::new(100.0, 100.0));
    let update = window.access("Notes").unwrap();
    let node = NodeId(window.access_nodes()[1].id.into());
    let (_, sent) = update.nodes.iter().find(|(id, _)| *id == node).unwrap();
    let named = sent.custom_actions()[0].id;

    window.show(&view(true).node);
    let ask =
        |action, data| ActionRequest { action, target_tree: TreeId::ROOT, target_node: node, data };
    let pressed = window.perform(&ask(Asks::Click, None));
    assert_eq!(pressed.sent.len(), 1, "the press reached the probe that sends");
    assert_eq!(pressed.sent[0].0, [0], "where the probe has moved to");
    let ran = window.perform(&ask(Asks::CustomAction, Some(ActionData::CustomAction(named))));
    assert!(ran.sent.is_empty(), "the view no longer offers the command");
}

#[test]
fn a_group_read_as_one_offers_its_parts_commands_and_presses_its_controls() {
    let keep = Tracer {
        act: Some(Act::new(Rc::new(Save), Route::Own)),
        name: "Keep",
        ..Tracer::new(20.0, 10.0)
    };
    let view: Element<Edit> = col![
        row![probe::<Edit>(10.0, 10.0).offer(Edit::Share), keep.element::<Edit>()].read_as_one()
    ];
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(100.0, 100.0));
    let update = window.access("Notes").unwrap();
    let group = NodeId(window.access_nodes()[0].id.into());
    let (_, sent) = update.nodes.iter().find(|(id, _)| *id == group).unwrap();
    let named: Vec<(&str, i32)> = sent
        .custom_actions()
        .iter()
        .map(|action| (action.description.as_str(), action.id))
        .collect();
    let number = |name| named.iter().find(|(known, _)| *known == name).unwrap().1;
    let run = |window: &mut WindowTree, number| {
        let data = Some(ActionData::CustomAction(number));
        let ask = ActionRequest {
            action: Asks::CustomAction,
            target_tree: TreeId::ROOT,
            target_node: group,
            data,
        };
        let ran = window.perform(&ask);
        ran.sent.iter().map(|(path, act)| (path.clone(), act.command.id())).collect::<Vec<_>>()
    };
    assert_eq!(run(&mut window, number("editor-share")), [(vec![0, 0], "editor.share")]);
    assert_eq!(run(&mut window, number("Keep")), [(vec![0, 1], "editor.save")]);
    assert!(matches!(keep.seen.borrow().last(), Some(Event::Action(Action::Default))));
}

#[test]
fn a_command_the_reader_runs_through_the_platform_reaches_the_window() {
    use window_protocols::accessibility::Action as Asked;

    let view: Element<Save> = col![probe::<Save>(40.0, 20.0).offer(Save)];
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&view.node);
    window.layout(Size::new(100.0, 100.0));
    let mut platform = Headless::default();
    let shown = platform
        .open(&WindowOptions {
            title: "Notes".into(),
            app_id: "org.example.notes".into(),
            size: dukui_platform::Size { width: 100, height: 100 },
            ..WindowOptions::default()
        })
        .unwrap();
    platform.listen(shown, true);
    platform.events();
    platform.access(shown, window.access("Notes").unwrap()).unwrap();
    let node = window.access_nodes()[0].id;
    let command = platform.tree(shown).unwrap().node(node).unwrap().commands[0].id.clone();

    assert!(platform.ask(shown, node, Asked::Run, &command));
    let [dukui_platform::Event::Act { request, .. }] = &platform.events()[..] else {
        panic!("the app is told what the reader asked");
    };
    let ran = window.perform(request);
    let ids: Vec<&str> = ran.sent.iter().map(|(_, act)| act.command.id()).collect();
    assert_eq!(ids, ["editor.save"]);
}

#[test]
fn spent_numbers_number_the_widgets_anew_and_the_reader_gets_the_whole_tree() {
    let numbers = |window: &mut WindowTree| -> Vec<u32> {
        window.access_nodes().iter().map(|node| node.id).collect()
    };
    let mut window = shown(&col![probe(10.0, 10.0)], 100.0, 100.0);
    window.access("Notes");
    window.show(&col![row![probe::<()>(10.0, 10.0)], probe(10.0, 10.0)].node);
    window.layout(Size::new(100.0, 100.0));
    assert_eq!(numbers(&mut window), [3, 2], "the probe that stayed keeps its number");
    window.access("Notes");

    window.numbers = Numbers::spent_for_tests();
    let update = window.access("Notes").expect("every node changed");
    assert!(update.tree.is_some(), "the reader starts over");
    assert_eq!(numbers(&mut window), [2, 3], "numbered anew, in reading order");
}

#[test]
fn a_layer_that_stays_is_where_its_area_is() {
    let area = Rect::new(Point::new(30.0, 20.0), Size::new(50.0, 10.0));
    let layer = super::paint::still_layer(2.0, 7, 0, area, |_| {});
    assert_eq!((layer.lifts[0].rest, layer.lifts[1].rest), (60.0, 40.0));
    assert_eq!(layer.size, (100, 20));
}

#[test]
fn a_new_title_of_the_window_and_the_same_menus_draw_nothing_again() {
    let view = |title: &'static str, menu_title: &'static str| -> E {
        let menu = |title| menu![Text::verbatim(title), None::<Entry<()>>];
        let bar = menu_bar![menu("File"), menu(menu_title)];
        col![bar, probe(100.0, 40.0)].window_title(Text::verbatim(title))
    };
    let mut window = shown(&view("Milk", "Note"), 200.0, 100.0);
    drop(window.paint());
    drop(window.take_damage());
    window.show(&view("Milk and eggs", "Note").node);
    assert!(!window.needs_layout());
    assert!(!window.take_damage().window());

    window.show(&view("Milk and eggs", "Notes").node);
    assert!(window.needs_layout(), "a menu's title is longer");
    window.layout(Size::new(200.0, 100.0));
    assert!(window.take_damage().window());
}

#[test]
fn a_drag_over_a_layered_window_draws_its_overlay_again_and_damages_none_of_its_scene() {
    let mut window = shown(&col![probe(100.0, 40.0), probe(100.0, 40.0)], 200.0, 100.0);
    window.set_layered(true);
    drop(window.paint());
    drop(window.take_damage());
    let preview: E = probe(40.0, 20.0);
    window.set_drag_preview(&preview.node, Some(Size::new(40.0, 20.0)), Point::new(10.0, 10.0));
    window.move_drag_preview(Point::new(30.0, 10.0));
    window.set_drop_highlight(Some(Rect::new(Point::new(0.0, 40.0), Size::new(100.0, 2.0))));
    assert!(window.needs_paint(), "the overlay is made again");
    drop(window.paint());
    assert!(!window.take_damage().window(), "the scene is as it was");
    let layers = window.take_element_layers();
    assert_eq!(layers.iter().map(|layer| layer.serial).collect::<Vec<_>>(), [u64::MAX]);

    window.clear_drag_preview();
    window.set_drop_highlight(None);
    assert!(window.needs_paint(), "the overlay goes");
    drop(window.paint());
    assert!(!window.take_damage().window());
    assert!(window.take_element_layers().is_empty());
}

#[test]
fn a_drag_over_a_flat_window_paints_all_of_its_scene_again() {
    let mut window = shown(&col![probe(100.0, 40.0)], 200.0, 100.0);
    window.set_layered(false);
    drop(window.paint());
    drop(window.take_damage());
    let preview: E = probe(40.0, 20.0);
    window.set_drag_preview(&preview.node, Some(Size::new(40.0, 20.0)), Point::new(10.0, 10.0));
    drop(window.paint());
    assert!(window.take_damage().anew(), "the preview is in the scene");
    window.move_drag_preview(Point::new(30.0, 10.0));
    drop(window.paint());
    assert!(window.take_damage().anew());
    assert!(window.take_element_layers().is_empty());
}

#[test]
fn the_items_of_groups_that_have_gone_are_forgotten() {
    let of = |focus: Focus| Tracer { focus, ..Tracer::new(20.0, 20.0) };
    let bar = |key: u64| {
        let items = vec![of(Focus::Stop).element(), of(Focus::Stop).element()];
        let group = Element::new(Kind::Widget(Rc::new(of(Focus::Group))), items, false);
        col![Element::<()>::key(group, key)]
    };
    let mut window = WindowTree::new(Env::for_tests());
    for key in 0..500 {
        window.show(&bar(key).node);
        window.layout(Size::new(200.0, 100.0));
        window.refocus();
        window.focus_first();
        assert!(window.focus().is_some());
        assert!(window.focus.remembered.len() <= super::focus::REMEMBERED + 1);
    }
}

#[test]
fn a_canvas_s_painter_draws_through_a_transform() {
    let view: E = canvas(|painter, _| {
        let by = Transform::translate(Vector::new(10.0, 0.0));
        let square = Rect::new(Point::new(0.0, 0.0), Size::new(5.0, 5.0));
        painter.transform(by, |painter| painter.fill(&square, Color::rgb8(255, 0, 0)));
    })
    .into_element();
    let mut window = shown(&view, 30.0, 10.0);
    let data = pixels(&mut window, 30, 10);
    let at = |x: usize| data[(2 * 30 + x) * 4..][..4].to_vec();
    assert_eq!(at(12), [255, 0, 0, 255]);
    assert_eq!(at(2), at(20), "nothing is drawn where the square was");
}
