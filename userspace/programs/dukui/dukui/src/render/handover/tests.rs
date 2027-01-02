// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeSet;

use dukui_platform::EventLoop;
use dukui_render::layer::{LayerId, Property, Spec};
use dukui_render::motion::Motion;
use dukui_render::tiles::PixelRect;

use super::*;

const CARD: LayerId = LayerId(1);
const LIST: LayerId = LayerId(2);

fn spec(width: u16) -> Spec {
    Spec {
        size: (width, 10),
        scene: Arc::new(Scene::new(1.0)),
        parent: None,
        anchor: (0.0, 0.0),
        scrolling: None,
        constraint: None,
    }
}

fn damage(x: u16) -> Damage {
    let mut damage = Damage::new();
    damage.add(PixelRect { x, y: 0, width: 1, height: 1 });
    damage
}

fn set(layer: LayerId, width: u16, changed: Option<Damage>) -> Change {
    Change::Set { layer, spec: spec(width), changed }
}

fn animate(layer: LayerId, property: Property, target: f64) -> Change {
    Change::Animate { layer, property, motion: Motion::Short, target, velocity: None, delay: 0 }
}

/// What a list of changes says, short enough to compare.
fn said(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .map(|change| match change {
            Change::Set { layer, spec, changed } => {
                let rects = changed.as_ref().map(|changed| changed.rects().len());
                format!("set {} {} {rects:?}", layer.0, spec.size.0)
            }
            Change::Remove(layer) => format!("remove {}", layer.0),
            Change::Animate { layer, property, target, .. } => {
                format!("animate {} {property:?} {target}", layer.0)
            }
            Change::Jump { layer, property, value } => {
                format!("jump {} {property:?} {value}", layer.0)
            }
            Change::Shift { layer, property, by } => format!("shift {} {property:?} {by}", layer.0),
            Change::Order(order) => format!("order {}", order.len()),
        })
        .collect()
}

#[test]
fn a_newer_display_list_takes_the_older_s_place_with_both_damages() {
    let mut changes = Vec::new();
    push(&mut changes, set(CARD, 5, Some(damage(1))));
    push(&mut changes, animate(CARD, Property::X, 3.0));
    push(&mut changes, set(CARD, 6, Some(damage(9))));
    push(&mut changes, set(LIST, 7, Some(damage(2))));
    push(&mut changes, set(LIST, 8, None));
    assert_eq!(said(&changes), ["set 1 6 Some(2)", "animate 1 X 3", "set 2 8 None"]);
}

#[test]
fn a_removal_drops_what_came_for_its_layer_and_a_later_set_makes_it_again() {
    let mut changes = Vec::new();
    push(&mut changes, set(CARD, 5, None));
    push(&mut changes, animate(CARD, Property::Y, 1.0));
    push(&mut changes, set(LIST, 5, None));
    push(&mut changes, Change::Remove(CARD));
    push(&mut changes, set(CARD, 9, None));
    assert_eq!(said(&changes), ["set 2 5 None", "remove 1", "set 1 9 None"]);
}

#[test]
fn a_motion_replaces_an_older_one_of_its_property_and_a_jump_any_older_change_of_it() {
    let mut changes = Vec::new();
    push(&mut changes, animate(CARD, Property::X, 1.0));
    push(&mut changes, animate(CARD, Property::Y, 2.0));
    push(&mut changes, animate(CARD, Property::X, 3.0));
    assert_eq!(said(&changes), ["animate 1 Y 2", "animate 1 X 3"]);
    push(&mut changes, Change::Jump { layer: CARD, property: Property::X, value: 4.0 });
    push(&mut changes, animate(CARD, Property::X, 5.0));
    assert_eq!(
        said(&changes),
        ["animate 1 Y 2", "jump 1 X 4", "animate 1 X 5"],
        "a jump stays under a motion from it"
    );
    push(&mut changes, Change::Order(vec![CARD]));
    push(&mut changes, Change::Order(vec![CARD, LIST]));
    assert_eq!(said(&changes).last().map(String::as_str), Some("order 2"));
    assert_eq!(changes.iter().filter(|change| matches!(change, Change::Order(_))).count(), 1);
}

#[test]
fn a_shift_adds_to_one_that_waits_and_stays_between_the_motions_it_came_between() {
    let shift = |by| Change::Shift { layer: LIST, property: Property::Scroll, by };
    let animate = |target| animate(LIST, Property::Scroll, target);
    let mut changes = vec![animate(100.0)];
    push(&mut changes, shift(5.0));
    push(&mut changes, shift(3.0));
    let list = LIST.0;
    assert_eq!(
        said(&changes),
        [format!("animate {list} Scroll 100"), format!("shift {list} Scroll 8")]
    );
    push(&mut changes, animate(50.0));
    push(&mut changes, shift(1.0));
    push(&mut changes, animate(60.0));
    assert_eq!(
        said(&changes),
        [format!("shift {list} Scroll 9"), format!("animate {list} Scroll 60")]
    );
    push(&mut changes, Change::Jump { layer: LIST, property: Property::Scroll, value: 4.0 });
    assert_eq!(said(&changes), [format!("jump {list} Scroll 4")]);
}

#[test]
fn a_joined_frame_takes_the_newer_base_configure_and_number_and_the_earlier_input() {
    let mut older = Frame::new((100, 50), 1.0, (10, 20));
    older.base = Some((Arc::new(Scene::new(1.0)), Some(damage(1))));
    older.configure = Some(7);
    older.input = Some(5);
    older.serial = 4;
    let mut newer = Frame::new((120, 60), 2.0, (30, 45));
    newer.serial = 5;
    let scene = Arc::new(Scene::new(2.0));
    newer.base = Some((Arc::clone(&scene), Some(damage(3))));
    newer.input = Some(25);
    older.join(newer);
    assert_eq!(
        (older.size, older.scale, older.configure, older.input),
        ((120, 60), 2.0, Some(7), Some(5))
    );
    assert_eq!(older.built, (30, 45));
    assert_eq!(older.serial, 5);
    let (base, damage) = older.base.clone().unwrap();
    assert!(Arc::ptr_eq(&base, &scene));
    assert_eq!(damage.unwrap().rects().len(), 2);
    let mut all = Frame::new((1, 1), 1.0, (0, 0));
    all.base = Some((Arc::new(Scene::new(1.0)), None));
    older.join(all);
    assert!(older.base.unwrap().1.is_none(), "all of it, where either changed all");
}

#[test]
fn a_joined_frame_is_told_of_when_either_was_to_be() {
    for (older_tells, newer_tells) in [(true, false), (false, true), (false, false)] {
        let mut older = Frame::new((10, 10), 1.0, (0, 1));
        older.tells = older_tells;
        let mut newer = Frame::new((10, 10), 1.0, (1, 2));
        newer.tells = newer_tells;
        older.join(newer);
        assert_eq!(older.tells, older_tells || newer_tells);
    }
}

#[test]
fn the_ui_thread_never_waits_and_a_frame_that_finds_one_waiting_joins_it() {
    let event_loop = EventLoop::new().unwrap();
    let handover = Handover::new(event_loop.waker());
    let window = WindowId(3);
    let mut first = Frame::new((10, 10), 1.0, (0, 1));
    first.changes.push(set(CARD, 1, None));
    assert!(!handover.put(window, first));
    let mut second = Frame::new((10, 10), 1.0, (1, 2));
    second.changes.push(set(LIST, 1, None));
    assert!(handover.put(window, second));
    handover.note(Note::AboutToShow(window));
    let waiting = handover.take();
    assert_eq!(said(&waiting.frames[&window].changes), ["set 1 1 None", "set 2 1 None"]);
    assert_eq!(waiting.notes, [Note::AboutToShow(window)]);
    assert!(!waiting.ending);
    assert!(handover.take().frames.is_empty(), "taken once");
    handover.end();
    assert!(handover.take().ending && handover.take().ending, "an end stays");
}

#[test]
fn a_window_closed_takes_its_waiting_frame_and_a_lifted_finger_s_speed_is_kept() {
    let event_loop = EventLoop::new().unwrap();
    let handover = Handover::new(event_loop.waker());
    let (window, other) = (WindowId(3), WindowId(4));
    handover.put(window, Frame::new((10, 10), 1.0, (0, 1)));
    handover.put(other, Frame::new((10, 10), 1.0, (0, 1)));
    handover.note(Note::Closed(window));
    let waiting = handover.take();
    assert_eq!(waiting.frames.keys().copied().collect::<Vec<_>>(), [other]);
    assert_eq!(waiting.notes, [Note::Closed(window)]);
    let rest = handover.take();
    assert!(rest.frames.is_empty() && rest.notes.is_empty(), "all was taken");

    let mut changes = Vec::new();
    let lifted = Change::Animate {
        layer: CARD,
        property: Property::Scroll,
        motion: Motion::spring(0.4, 1.0),
        target: 0.0,
        velocity: Some(-900.0),
        delay: 0,
    };
    push(&mut changes, lifted);
    push(&mut changes, animate(CARD, Property::Scroll, 50.0));
    assert!(matches!(
        changes.as_slice(),
        [Change::Animate { target: 50.0, velocity: Some(-900.0), .. }]
    ));
}

#[test]
fn a_waiting_display_list_s_damage_moves_with_the_rows_a_newer_one_records() {
    let scrolling = |start| {
        Some(dukui_render::layer::Scrolling { length: 10_000, recorded: start..start + 500 })
    };
    let mut changes = Vec::new();
    let mut rows = Damage::new();
    rows.add(PixelRect { x: 0, y: 10, width: 4, height: 3 });
    let older = Spec { scrolling: scrolling(1_000), ..spec(10) };
    push(&mut changes, Change::Set { layer: LIST, spec: older, changed: Some(rows) });
    let newer = Spec { scrolling: scrolling(1_002), ..spec(10) };
    push(&mut changes, Change::Set { layer: LIST, spec: newer, changed: Some(Damage::new()) });
    let [Change::Set { changed: Some(changed), .. }] = changes.as_slice() else {
        panic!("one display list: {}", said(&changes).join(", "))
    };
    assert_eq!(changed.rects(), [PixelRect { x: 0, y: 8, width: 4, height: 3 }]);
}

#[test]
fn frames_handed_over_while_the_render_thread_takes_lose_no_change() {
    let event_loop = EventLoop::new().unwrap();
    let handover = Arc::new(Handover::new(event_loop.waker()));
    let windows = 3;
    let layers = 2_000u32;
    let taker = {
        let handover = Arc::clone(&handover);
        std::thread::spawn(move || {
            let mut seen = BTreeSet::new();
            loop {
                let waiting = handover.take();
                for frame in waiting.frames.values() {
                    for change in &frame.changes {
                        if let Change::Set { layer, .. } = change {
                            assert!(seen.insert(layer.0), "layer {} came twice", layer.0);
                        }
                    }
                }
                if waiting.ending {
                    return seen;
                }
                std::thread::yield_now();
            }
        })
    };
    for layer in 0..layers {
        let mut frame = Frame::new((10, 10), 1.0, (0, 0));
        frame.changes.push(set(LayerId(layer), 1, None));
        handover.put(WindowId(layer % windows), frame);
    }
    let last = handover.take();
    let mut seen = BTreeSet::new();
    for frame in last.frames.values() {
        for change in &frame.changes {
            if let Change::Set { layer, .. } = change {
                seen.insert(layer.0);
            }
        }
    }
    handover.end();
    let taken = taker.join().unwrap();
    assert_eq!(taken.len() + seen.len(), layers as usize);
    assert!(taken.is_disjoint(&seen));
}

#[test]
fn of_two_frames_the_newer_place_of_a_terminal_counts_and_the_others_stay() {
    let frame = |panes: &[(u32, i32)]| {
        let at = |(pane, x): &(u32, i32)| Placed { pane: *pane, place: [*x, 0, 400, 200] };
        Frame { panes: panes.iter().map(at).collect(), ..Frame::new((800, 600), 1.0, (0, 0)) }
    };
    let mut waits = frame(&[(1, 10), (2, 20)]);
    waits.join(frame(&[(1, 30)]));
    waits.join(frame(&[]));
    let mut panes: Vec<(u32, i32)> = waits.panes.iter().map(|it| (it.pane, it.place[0])).collect();
    panes.sort_unstable();
    assert_eq!(panes, [(1, 30), (2, 20)]);
}
