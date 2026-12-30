// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeSet;
use std::sync::LazyLock;

use vello_common::fearless_simd::Level;

use super::*;
use crate::color::Color;
use crate::geometry::{Rect, RoundedRect, Size};
use crate::layer::{Constraint, Scrolling, Section, Spec, Track};
use crate::motion::{Coast, Motion};
use crate::painter::Painter;
use crate::tiles::CallingThread;

const WINDOW: (u16, u16) = (400, 500);
const FRAME: u64 = 16_666_667;
const REACH: u32 = 256;

const LIST: LayerId = LayerId(1);
const CARD: LayerId = LayerId(2);
const THUMB: LayerId = LayerId(3);
const HEADER: LayerId = LayerId(4);
const MARK: LayerId = LayerId(5);

/// A scene of whole-pixel rectangles, which every offset draws alike.
fn squares(color: Color, size: (u16, u16)) -> Arc<Scene> {
    let mut scene = Scene::new(1.0);
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let mut painter =
        Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), Size::new(width, height)));
    painter.fill(
        &Rect::new(Point::new(0.0, 0.0), Size::new(width, height)),
        Color::rgb8(240, 240, 240),
    );
    for n in 0..6 {
        let at = f64::from(n) * 37.0;
        painter.fill(&Rect::new(Point::new(at, at / 2.0), Size::new(64.0, 24.0)), color);
    }
    Arc::new(scene)
}

/// A list's content, rows `recorded`: a stripe of its own shade every 20
/// rows, the scene's row 0 being the content's row `recorded.start`.
fn stripes(width: u16, recorded: &Range<u32>) -> Arc<Scene> {
    let mut scene = Scene::new(1.0);
    let rows = f64::from(recorded.end - recorded.start);
    let all = Rect::new(Point::new(0.0, 0.0), Size::new(f64::from(width), rows));
    let mut painter = Painter::new(&mut scene, all);
    for row in (recorded.start..recorded.end).step_by(20) {
        let shade = u8::try_from(row / 20 % 200).unwrap();
        let top = f64::from(row - recorded.start);
        let stripe = Rect::new(Point::new(4.0, top), Size::new(f64::from(width) - 8.0, 14.0));
        painter.fill(&stripe, Color::rgb8(shade, 255 - shade, 90));
    }
    Arc::new(scene)
}

fn spec(size: (u16, u16), scene: Arc<Scene>) -> Spec {
    let anchor = (f64::from(size.0) / 2.0, f64::from(size.1) / 2.0);
    Spec { size, scene, parent: None, anchor, scrolling: None, constraint: None }
}

fn list(recorded: Range<u32>, length: u32) -> Spec {
    let scene = stripes(200, &recorded);
    Spec { scrolling: Some(Scrolling { length, recorded }), ..spec((200, 300), scene) }
}

/// One renderer for every frame, as a render thread keeps, so that its
/// spare tile contexts are used again.
fn renderer() -> &'static Renderer {
    static RENDERER: LazyLock<Renderer> = LazyLock::new(|| Renderer::with_level(Level::fallback()));
    &RENDERER
}

fn composer() -> Composer {
    Composer::new(WINDOW.0, WINDOW.1, squares(Color::rgb8(30, 90, 200), WINDOW), REACH)
}

fn set(composer: &mut Composer, layer: LayerId, spec: Spec) {
    composer.apply(Change::Set { layer, spec, changed: None }, 0);
}

fn jump(composer: &mut Composer, layer: LayerId, property: Property, value: f64) {
    composer.apply(Change::Jump { layer, property, value }, 0);
}

fn blank() -> Vec<u8> {
    vec![0; usize::from(WINDOW.0) * usize::from(WINDOW.1) * 4]
}

fn pixels(data: &mut [u8]) -> Pixels<'_> {
    Pixels::new(data, WINDOW.0, WINDOW.1, usize::from(WINDOW.0) * 4).unwrap()
}

/// Samples a frame at `time` and draws its damage into `buffer`.
fn frame(composer: &mut Composer, time: u64, mode: Mode, buffer: &mut [u8]) -> Sampled {
    let sampled = composer.sample(time);
    composer.draw(renderer(), &mut pixels(buffer), &sampled.rects(), mode, &CallingThread);
    sampled
}

/// The window as a stack of `pieces` over its base draws it.
fn reference(base: &Scene, pieces: &[Piece<'_>]) -> Vec<u8> {
    let mut buffer = blank();
    let mut stack = vec![Piece {
        content: Content::Scene { scene: base, at: (0, 0) },
        clip: None,
        opacity: 1.0,
    }];
    stack.extend_from_slice(pieces);
    renderer().draw_stack(
        &stack,
        &mut pixels(&mut buffer),
        &[PixelRect::sized(WINDOW.0, WINDOW.1)],
        &CallingThread,
    );
    buffer
}

fn scene_at(scene: &Scene, at: (i32, i32), clip: Option<PixelRect>) -> Piece<'_> {
    Piece { content: Content::Scene { scene, at }, clip, opacity: 1.0 }
}

fn view_of(composer: &Composer, layer: LayerId) -> PixelRect {
    composer.placed[&layer].clip
}

#[test]
fn a_layer_moved_by_whole_pixels_shows_as_its_scene_drawn_there_in_layers_and_flat() {
    let card = squares(Color::rgb8(200, 40, 40), (300, 200));
    let mut drawn = Vec::new();
    for mode in [Mode::Layers, Mode::Flat] {
        let mut composer = composer();
        set(&mut composer, CARD, spec((300, 200), Arc::clone(&card)));
        composer.apply(
            Change::Animate {
                layer: CARD,
                property: Property::X,
                motion: Motion::Medium,
                target: 77.0,
                velocity: None,
                delay: 0,
            },
            0,
        );
        jump(&mut composer, CARD, Property::Y, 40.0);
        let mut buffer = blank();
        frame(&mut composer, 0, mode, &mut buffer);
        frame(&mut composer, 4 * FRAME, mode, &mut buffer);
        let x = composer.placed[&CARD].whole.expect("a move by whole pixels").0;
        assert!(x > 0 && x < 77, "part way: {x}");
        assert_eq!(composer.made(), usize::from(mode != Mode::Flat));
        let expected = reference(&composer.base, &[scene_at(&card, (x, 40), None)]);
        assert!(buffer == expected, "{mode:?}");
        drawn.push((x, buffer));
    }
    assert_eq!(drawn[0], drawn[1], "the same pixels either way");
}

#[test]
fn a_still_frame_changes_nothing_and_a_moving_layer_changes_where_it_was_and_is() {
    let mut composer = composer();
    set(&mut composer, CARD, spec((100, 50), squares(Color::rgb8(9, 9, 9), (100, 50))));
    jump(&mut composer, CARD, Property::X, 10.0);
    let mut buffer = blank();
    let first = frame(&mut composer, 0, Mode::Layers, &mut buffer);
    assert_eq!(first.damage, Damage::all(WINDOW.0, WINDOW.1));
    assert!(first.settled);
    let still = frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    assert!(still.damage.is_empty() && still.settled);
    jump(&mut composer, CARD, Property::X, 200.0);
    let moved = frame(&mut composer, 2 * FRAME, Mode::Layers, &mut buffer);
    let (was, now) = (
        PixelRect { x: 10, y: 0, width: 100, height: 50 },
        PixelRect { x: 200, y: 0, width: 100, height: 50 },
    );
    assert_eq!(moved.damage.rects(), [was, now]);
    composer.apply(Change::Remove(CARD), 3 * FRAME);
    let removed = frame(&mut composer, 3 * FRAME, Mode::Layers, &mut buffer);
    assert_eq!(removed.damage.rects(), [now]);
    assert_eq!(composer.made(), 0);
    assert!(composer.bytes() >= 100 * 50 * 4, "its memory went to the pool");
    assert!(buffer == reference(&composer.base, &[]));
}

#[test]
fn a_layer_that_draws_nothing_costs_nothing_and_those_in_it_fade_with_it() {
    let nothing = || spec((200, 100), Arc::new(Scene::new(1.0)));
    let card = squares(Color::rgb8(9, 9, 9), (100, 50));
    let mut composer = composer();
    let mut buffer = blank();
    set(&mut composer, HEADER, nothing());
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    // It fades, moves and turns, and there is nothing to draw.
    jump(&mut composer, HEADER, Property::Opacity, 0.5);
    jump(&mut composer, HEADER, Property::Rotation, 0.3);
    assert!(composer.sample(FRAME).damage.is_empty());
    assert!(!composer.make_next(renderer(), &CallingThread));
    assert_eq!((composer.made(), composer.bytes()), (0, 0));
    // What it holds shows where it is, as much as it does.
    jump(&mut composer, HEADER, Property::Rotation, 0.0);
    jump(&mut composer, HEADER, Property::X, 40.0);
    set(&mut composer, CARD, Spec { parent: Some(HEADER), ..spec((100, 50), Arc::clone(&card)) });
    let shown = frame(&mut composer, 2 * FRAME, Mode::Layers, &mut buffer);
    let place = PixelRect { x: 40, y: 0, width: 100, height: 50 };
    assert_eq!(shown.damage.rects(), [place]);
    let faded = Piece { opacity: 0.5, ..scene_at(&card, (40, 0), Some(place)) };
    assert!(buffer == reference(&composer.base, &[faded]));
    // Once it draws something, all of it may change, and again once it
    // stops.
    let all = PixelRect { x: 40, y: 0, width: 200, height: 100 };
    set(&mut composer, HEADER, spec((200, 100), squares(Color::rgb8(200, 9, 9), (200, 100))));
    let drawn = frame(&mut composer, 3 * FRAME, Mode::Layers, &mut buffer);
    assert_eq!(drawn.damage.bounds(), Some(all));
    set(&mut composer, HEADER, nothing());
    let gone = frame(&mut composer, 4 * FRAME, Mode::Layers, &mut buffer);
    assert_eq!(gone.damage.bounds(), Some(all));
    assert!(buffer == reference(&composer.base, &[faded]));
    composer.trim_unseen();
    assert_eq!(composer.made(), 1, "the card");
}

#[test]
fn a_change_to_a_layer_s_scene_changes_only_where_it_shows() {
    let square = |color| {
        let all = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 50.0));
        let mut scene = Scene::new(1.0);
        let mut painter = Painter::new(&mut scene, all);
        painter.fill(&all, Color::rgb8(240, 240, 240));
        painter.fill(&Rect::new(Point::new(5.0, 3.0), Size::new(64.0, 24.0)), color);
        Arc::new(scene)
    };
    let mut composer = composer();
    set(&mut composer, CARD, spec((100, 50), square(Color::rgb8(9, 9, 9))));
    jump(&mut composer, CARD, Property::X, 30.0);
    jump(&mut composer, CARD, Property::Y, 20.0);
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    let new = square(Color::rgb8(250, 200, 0));
    let mut changed = Damage::new();
    changed.add(PixelRect { x: 0, y: 0, width: 70, height: 30 });
    composer.apply(
        Change::Set {
            layer: CARD,
            spec: spec((100, 50), Arc::clone(&new)),
            changed: Some(changed),
        },
        FRAME,
    );
    let sampled = frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    assert_eq!(sampled.damage.rects(), [PixelRect { x: 30, y: 20, width: 70, height: 30 }]);
    let card = PixelRect { x: 30, y: 20, width: 100, height: 50 };
    assert!(buffer == reference(&composer.base, &[scene_at(&new, (30, 20), Some(card))]));
}

#[test]
fn a_layer_that_comes_or_goes_between_others_changes_its_own_place_alone() {
    let mut composer = composer();
    let mut buffer = blank();
    let red = squares(Color::rgb8(200, 40, 40), (120, 80));
    let green = squares(Color::rgb8(40, 200, 40), (120, 80));
    set(&mut composer, LIST, list(0..600, 600));
    set(&mut composer, CARD, spec((120, 80), red));
    composer.apply(Change::Order(vec![LIST, CARD]), 0);
    frame(&mut composer, 0, Mode::Layers, &mut buffer);

    set(&mut composer, HEADER, spec((120, 80), Arc::clone(&green)));
    jump(&mut composer, HEADER, Property::Y, 40.0);
    composer.apply(Change::Order(vec![LIST, HEADER, CARD]), 0);
    let come = frame(&mut composer, 0, Mode::Layers, &mut buffer).damage;
    let place = view_of(&composer, HEADER);
    assert_eq!(come.rects(), [place]);
    let mut anew = blank();
    let all = Damage::all(WINDOW.0, WINDOW.1);
    composer.draw(renderer(), &mut pixels(&mut anew), all.rects(), Mode::Layers, &CallingThread);
    assert!(buffer == anew, "the card still covers the one that came");

    composer.apply(Change::Remove(HEADER), 0);
    composer.apply(Change::Order(vec![LIST, CARD]), 0);
    assert_eq!(frame(&mut composer, 0, Mode::Layers, &mut buffer).damage.rects(), [place]);

    composer.apply(Change::Order(vec![CARD, LIST]), 0);
    let turned = frame(&mut composer, 0, Mode::Layers, &mut buffer).damage;
    assert_eq!(turned.bounds(), Some(view_of(&composer, LIST)));
}

#[test]
fn a_scroll_layer_shows_its_rows_at_the_offset_from_its_ring_as_drawn_flat() {
    let length = 5_000;
    let mut drawn = Vec::new();
    for mode in [Mode::Layers, Mode::Flat] {
        let mut composer = composer();
        set(&mut composer, LIST, list(0..length, length));
        jump(&mut composer, LIST, Property::X, 50.0);
        jump(&mut composer, LIST, Property::Y, 60.0);
        jump(&mut composer, LIST, Property::Scroll, 1_234.4);
        let mut buffer = blank();
        frame(&mut composer, 0, mode, &mut buffer);
        let content = stripes(200, &(0..length));
        let view = PixelRect { x: 50, y: 60, width: 200, height: 300 };
        let expected =
            reference(&composer.base, &[scene_at(&content, (50, 60 - 1_234), Some(view))]);
        assert!(buffer == expected, "{mode:?}");
        drawn.push(buffer);
    }
    assert!(drawn[0] == drawn[1]);
}

#[test]
fn a_scroll_moves_the_ring_s_origin_and_draws_only_the_bands_that_came_into_reach() {
    let length = 20_000;
    let mut composer = composer();
    set(&mut composer, LIST, list(0..length, length));
    jump(&mut composer, LIST, Property::Scroll, 3_000.0);
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    let held = |composer: &Composer| -> BTreeSet<u32> {
        composer.layers[&LIST].ring.as_ref().unwrap().held().collect()
    };
    assert_eq!(held(&composer), (11..=12).collect(), "only the view's bands in a frame");
    assert!(composer.make_next(renderer(), &CallingThread), "one band at a time");
    assert_eq!(held(&composer).len(), 3);
    while composer.make_next(renderer(), &CallingThread) {}
    let before = held(&composer);
    assert_eq!(before, (10..=13).collect(), "the bands beyond, between frames");
    jump(&mut composer, LIST, Property::Scroll, 3_300.0);
    frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    assert_eq!(held(&composer), (10..=14).collect(), "the band that came into view");
    while composer.make_next(renderer(), &CallingThread) {}
    let after = held(&composer);
    assert_eq!(after, (11..=15).collect());
    assert_eq!(before.intersection(&after).count(), 3, "no band drawn again");
    let content = stripes(200, &(0..length));
    let view = PixelRect { x: 0, y: 0, width: 200, height: 300 };
    assert!(buffer == reference(&composer.base, &[scene_at(&content, (0, -3_300), Some(view))]));
}

#[test]
fn a_scroll_past_the_rows_recorded_asks_for_more_and_shows_the_rows_it_has() {
    let mut composer = composer();
    set(&mut composer, LIST, list(0..1_000, 8_000));
    jump(&mut composer, LIST, Property::Scroll, 900.0);
    let mut buffer = blank();
    let sampled = frame(&mut composer, 0, Mode::Layers, &mut buffer);
    assert_eq!(sampled.wants, [(LIST, 644..1_456)]);
    set(&mut composer, LIST, list(600..1_600, 8_000));
    let sampled = frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    assert!(sampled.wants.is_empty());
    // Rows are asked for again only once a part of those ahead is missing.
    jump(&mut composer, LIST, Property::Scroll, 870.0);
    assert!(frame(&mut composer, 2 * FRAME, Mode::Layers, &mut buffer).wants.is_empty());
    jump(&mut composer, LIST, Property::Scroll, 820.0);
    let sampled = frame(&mut composer, 3 * FRAME, Mode::Layers, &mut buffer);
    assert_eq!(sampled.wants, [(LIST, 564..1_376)]);
    jump(&mut composer, LIST, Property::Scroll, 900.0);
    frame(&mut composer, 4 * FRAME, Mode::Layers, &mut buffer);
    let content = stripes(200, &(600..1_600));
    let view = PixelRect { x: 0, y: 0, width: 200, height: 300 };
    assert!(buffer == reference(&composer.base, &[scene_at(&content, (0, 600 - 900), Some(view))]));
}

#[test]
fn a_scroll_shorter_than_the_screen_asks_for_no_more_rows_than_a_view_each_side() {
    // The UI thread records a view before and after the one that shows.
    let mut composer = composer();
    composer.set_reach(1_080);
    set(&mut composer, LIST, list(600..1_500, 8_000));
    jump(&mut composer, LIST, Property::Scroll, 900.0);
    let mut buffer = blank();
    assert!(frame(&mut composer, 0, Mode::Layers, &mut buffer).wants.is_empty());
    while composer.make_next(renderer(), &CallingThread) {}
    assert!(!composer.lacking());
}

#[test]
fn a_shift_moves_a_scroll_and_the_motion_it_is_in_and_changes_neither_its_speed_nor_its_end() {
    let coast = Change::Animate {
        layer: LIST,
        property: Property::Scroll,
        motion: Motion::Coast(Coast::new(0.325)),
        target: 0.0,
        velocity: Some(4_000.0),
        delay: 0,
    };
    let shift = Change::Shift { layer: LIST, property: Property::Scroll, by: 60.0 };
    let offsets = |shifted: bool| {
        let mut composer = composer();
        set(&mut composer, LIST, list(0..6_000, 6_000));
        composer.apply(coast.clone(), 0);
        (0..200_u64)
            .map(|at| {
                if shifted && at == 10 {
                    composer.apply(shift.clone(), at * FRAME);
                }
                composer.sample(at * FRAME);
                composer.layers[&LIST].value(Property::Scroll)
            })
            .collect::<Vec<f64>>()
    };
    let (plain, shifted) = (offsets(false), offsets(true));
    for (at, (plain, shifted)) in plain.iter().zip(&shifted).enumerate() {
        let by = if at < 10 { 0.0 } else { 60.0 };
        assert!((shifted - plain - by).abs() < 1e-9, "frame {at}: {plain} and {shifted}");
    }
    assert_eq!(shifted[199], 1_300.0 + 60.0);
}

#[test]
fn a_thumb_follows_a_coast_frame_by_frame_with_no_change_from_the_ui_thread() {
    let length = 6_000;
    let mut composer = composer();
    set(&mut composer, LIST, list(0..length, length));
    let track = Track { start: 0.0, length: 300.0 };
    let thumb = Spec {
        constraint: Some(Constraint::Thumb { scroll: LIST, track }),
        ..spec((8, 40), squares(Color::rgb8(0, 0, 0), (8, 40)))
    };
    set(&mut composer, THUMB, thumb);
    jump(&mut composer, THUMB, Property::X, 204.0);
    let coast = Change::Animate {
        layer: LIST,
        property: Property::Scroll,
        motion: Motion::Coast(Coast::new(0.325)),
        target: 0.0,
        velocity: Some(4_000.0),
        delay: 0,
    };
    composer.apply(coast, 0);
    let mut buffer = blank();
    let (mut last, mut settled_at) = (0, None);
    for frame_number in 0..300 {
        let sampled = frame(&mut composer, frame_number * FRAME, Mode::Layers, &mut buffer);
        let scroll = composer.placed[&LIST].scroll;
        assert!(scroll >= last, "a coast never turns back");
        last = scroll;
        let expected = libm::round(260.0 * (scroll as f64 / f64::from(length - 300))) as i32;
        assert_eq!(composer.placed[&THUMB].whole, Some((204, expected)), "frame {frame_number}");
        if sampled.settled && settled_at.is_none() {
            settled_at = Some(frame_number);
        }
    }
    assert_eq!(last, 1_300, "4000 rows a second for 0.325 s");
    assert!(settled_at.is_some_and(|frame| frame > 30 && frame < 240), "{settled_at:?}");
}

#[test]
fn a_mark_stays_on_its_row_of_the_track_through_a_coast() {
    let length = 6_000;
    let mut composer = composer();
    set(&mut composer, LIST, list(0..length, length));
    let track = Track { start: 0.0, length: 300.0 };
    let mark = Spec {
        constraint: Some(Constraint::Mark { scroll: LIST, track, row: 3_000.0 }),
        ..spec((8, 3), squares(Color::rgb8(200, 0, 0), (8, 3)))
    };
    set(&mut composer, MARK, mark);
    jump(&mut composer, MARK, Property::X, 204.0);
    let coast = Change::Animate {
        layer: LIST,
        property: Property::Scroll,
        motion: Motion::Coast(Coast::new(0.325)),
        target: 0.0,
        velocity: Some(4_000.0),
        delay: 0,
    };
    composer.apply(coast, 0);
    let mut buffer = blank();
    for frame_number in 0..60 {
        frame(&mut composer, frame_number * FRAME, Mode::Layers, &mut buffer);
        assert_eq!(composer.placed[&MARK].whole, Some((204, 149)), "frame {frame_number}");
    }
    assert!(composer.placed[&LIST].scroll > 0, "the list moved while the mark held still");
}

#[test]
fn an_index_highlight_moves_to_the_section_in_view_during_a_coast() {
    let length = 6_000;
    let mut composer = composer();
    set(&mut composer, LIST, list(0..length, length));
    let sections: Arc<[Section]> = Arc::from(
        (0..6)
            .map(|n| Section { start: f64::from(n) * 1_000.0, at: f64::from(n) * 40.0 })
            .collect::<Vec<_>>(),
    );
    let highlight = Spec {
        constraint: Some(Constraint::Index { scroll: LIST, sections: Arc::clone(&sections) }),
        ..spec((24, 40), squares(Color::rgb8(0, 120, 0), (24, 40)))
    };
    set(&mut composer, MARK, highlight);
    let coast = Change::Animate {
        layer: LIST,
        property: Property::Scroll,
        motion: Motion::Coast(Coast::new(0.325)),
        target: 0.0,
        velocity: Some(4_000.0),
        delay: 0,
    };
    composer.apply(coast, 0);
    let mut buffer = blank();
    let mut seen = BTreeSet::new();
    for frame_number in 0..300 {
        frame(&mut composer, frame_number * FRAME, Mode::Layers, &mut buffer);
        let scroll = composer.placed[&LIST].scroll as f64;
        let section = sections.iter().rposition(|section| section.start <= scroll).unwrap_or(0);
        let (_, top) = composer.placed[&MARK].whole.unwrap();
        assert_eq!(f64::from(top), sections[section].at, "frame {frame_number}");
        seen.insert(top);
    }
    assert_eq!(seen.len(), 2, "the coast of 1,300 rows crosses one section start: {seen:?}");
}

#[test]
fn a_pinned_header_holds_the_view_s_top_until_its_section_ends() {
    let mut composer = composer();
    set(&mut composer, LIST, list(0..5_000, 5_000));
    jump(&mut composer, LIST, Property::Y, 100.0);
    let pinned = Constraint::Pinned { start: 1_000.0, end: 1_400.0 };
    let header = Spec {
        parent: Some(LIST),
        constraint: Some(pinned),
        ..spec((200, 30), squares(Color::rgb8(5, 5, 5), (200, 30)))
    };
    set(&mut composer, HEADER, header);
    let mut buffer = blank();
    for (scroll, top) in [(900.0, 200), (1_100.0, 100), (1_390.0, 80)] {
        jump(&mut composer, LIST, Property::Scroll, scroll);
        frame(&mut composer, 0, Mode::Layers, &mut buffer);
        assert_eq!(composer.placed[&HEADER].whole, Some((0, top)), "at {scroll}");
    }
    let clip = view_of(&composer, HEADER);
    assert_eq!(clip, PixelRect { x: 0, y: 100, width: 200, height: 10 }, "cut to the view");
}

#[test]
fn flat_frames_make_no_layer_and_the_layers_come_between_frames() {
    let mut composer = composer();
    set(&mut composer, LIST, list(0..5_000, 5_000));
    set(&mut composer, CARD, spec((100, 50), squares(Color::rgb8(9, 9, 9), (100, 50))));
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Flat, &mut buffer);
    assert_eq!(composer.made(), 0);
    let flat = buffer.clone();
    while composer.make_next(renderer(), &CallingThread) {}
    assert_eq!(composer.made(), 2);
    composer.set_base(Arc::clone(&composer.base), None);
    frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    assert!(buffer == flat, "the layers draw the same pixels");
    composer.flatten();
    assert_eq!(composer.made(), 0);
    let pooled = composer.bytes();
    assert!(pooled > 0, "the memory waits in the pool");
    composer.trim();
    assert_eq!(composer.bytes(), 0);
}

#[test]
fn a_shown_window_gives_back_the_layers_nobody_sees_and_draws_the_same_after() {
    let mut composer = composer();
    for layer in [CARD, MARK] {
        set(&mut composer, layer, spec((100, 50), squares(Color::rgb8(9, 9, 9), (100, 50))));
        // Turned, so that it has pixels of its own.
        jump(&mut composer, layer, Property::Rotation, 0.3);
    }
    jump(&mut composer, MARK, Property::Y, 200.0);
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    let first = buffer.clone();
    assert_eq!(composer.made(), 2);
    jump(&mut composer, MARK, Property::Opacity, 0.0);
    frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    composer.trim_unseen();
    assert_eq!(composer.made(), 1, "the one nobody sees");
    jump(&mut composer, MARK, Property::Opacity, 1.0);
    frame(&mut composer, 2 * FRAME, Mode::Layers, &mut buffer);
    assert_eq!(composer.made(), 2);
    assert!(buffer == first, "it shows as before");
}

#[test]
fn a_turned_layer_has_pixels_of_its_own_even_in_a_flat_frame() {
    let mut composer = composer();
    set(&mut composer, CARD, spec((100, 50), squares(Color::rgb8(9, 9, 9), (100, 50))));
    jump(&mut composer, CARD, Property::Rotation, 0.3);
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Flat, &mut buffer);
    assert_eq!(composer.made(), 1);
    assert!(buffer != reference(&composer.base, &[]), "it shows");
}

#[test]
fn a_faded_clipped_layer_inside_another_takes_its_parent_s_clip_and_opacity() {
    let mut composer = composer();
    set(&mut composer, CARD, spec((100, 100), squares(Color::rgb8(9, 9, 9), (100, 100))));
    jump(&mut composer, CARD, Property::X, 50.0);
    jump(&mut composer, CARD, Property::Opacity, 0.5);
    jump(&mut composer, CARD, Property::ClipBottom, 40.0);
    let inner =
        Spec { parent: Some(CARD), ..spec((80, 80), squares(Color::rgb8(200, 0, 0), (80, 80))) };
    set(&mut composer, HEADER, inner);
    jump(&mut composer, HEADER, Property::X, 30.0);
    jump(&mut composer, HEADER, Property::Opacity, 0.5);
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    let placed = composer.placed[&HEADER];
    assert_eq!(placed.clip, PixelRect { x: 80, y: 0, width: 70, height: 60 });
    assert_eq!(placed.opacity, 0.25);
    // The card fades with the layer in it, as one: the card does not show
    // through it.
    let (card, header) = (view_of(&composer, CARD), view_of(&composer, HEADER));
    let card_scene = squares(Color::rgb8(9, 9, 9), (100, 100));
    let header_scene = squares(Color::rgb8(200, 0, 0), (80, 80));
    let group = Piece { content: Content::Group { members: 2 }, clip: Some(card), opacity: 0.5 };
    let card_piece = scene_at(&card_scene, (50, 0), Some(card));
    let header_piece = Piece { opacity: 0.5, ..scene_at(&header_scene, (80, 0), Some(header)) };
    let together = reference(&composer.base, &[group, card_piece, header_piece]);
    assert!(buffer == together);
    let apart = reference(
        &composer.base,
        &[Piece { opacity: 0.5, ..card_piece }, Piece { opacity: 0.25, ..header_piece }],
    );
    assert!(buffer != apart, "not each faded by the product");
}

#[test]
fn a_value_that_is_not_finite_is_no_change_and_a_huge_one_is_bounded() {
    let mut composer = composer();
    set(&mut composer, LIST, list(0..1_000, 1_000));
    let mut buffer = blank();
    jump(&mut composer, LIST, Property::Scroll, f64::INFINITY);
    let spring = Motion::spring(0.3, 0.8);
    let animate = |property, target, velocity| Change::Animate {
        layer: LIST,
        property,
        motion: spring,
        target,
        velocity,
        delay: 0,
    };
    composer.apply(animate(Property::X, f64::NAN, None), 0);
    composer.apply(animate(Property::Y, 10.0, Some(f64::NEG_INFINITY)), 0);
    let sampled = frame(&mut composer, 0, Mode::Layers, &mut buffer);
    assert!(sampled.settled && sampled.arrived.is_empty(), "no motion started");
    assert_eq!(composer.layers[&LIST].value(Property::Scroll), 0.0);
    jump(&mut composer, LIST, Property::Scroll, 1.0e300);
    frame(&mut composer, FRAME, Mode::Layers, &mut buffer);
    assert_eq!(composer.layers[&LIST].value(Property::Scroll), f64::from(u32::MAX));
    jump(&mut composer, LIST, Property::X, 1.0e300);
    frame(&mut composer, 2 * FRAME, Mode::Layers, &mut buffer);
    assert_eq!(composer.layers[&LIST].value(Property::X), FARTHEST);
    while composer.make_next(renderer(), &CallingThread) {}
}

#[test]
fn each_arrival_is_sampled_with_its_layer_and_property() {
    let mut composer = composer();
    set(&mut composer, CARD, spec((100, 50), squares(Color::rgb8(9, 9, 9), (100, 50))));
    composer.apply(
        Change::Animate {
            layer: CARD,
            property: Property::Opacity,
            motion: Motion::Short,
            target: 0.5,
            velocity: None,
            delay: 0,
        },
        0,
    );
    let mut buffer = blank();
    let mut arrived = Vec::new();
    for number in 0..30 {
        arrived.extend(frame(&mut composer, number * FRAME, Mode::Layers, &mut buffer).arrived);
    }
    assert_eq!(arrived, [(CARD, Property::Opacity)]);
}

#[test]
fn a_window_covers_all_under_it_when_its_base_begins_with_an_opaque_fill_of_it_all() {
    let all = Rect::new(Point::new(0.0, 0.0), Size::new(400.0, 500.0));
    let covers = |draw: &dyn Fn(&mut Painter<'_>)| {
        let mut scene = Scene::new(1.0);
        draw(&mut Painter::new(&mut scene, all));
        Composer::new(WINDOW.0, WINDOW.1, Arc::new(scene), REACH).covers()
    };
    let gray = Color::rgb8(240, 240, 240);
    let clear = gray.with_alpha(0.5);
    let less = Rect::new(Point::new(0.0, 0.0), Size::new(400.0, 499.5));
    assert!(covers(&|painter| painter.fill(&all, gray)));
    assert!(covers(&|painter| {
        painter.fill(&all, gray);
        painter.fill(&less, clear);
    }));
    assert!(covers(&|painter| painter.clip(&all, |painter| painter.fill(&all, gray))));
    assert!(!covers(&|_| {}));
    assert!(!covers(&|painter| painter.fill(&less, gray)));
    assert!(!covers(&|painter| painter.fill(&all, clear)));
    assert!(!covers(&|painter| painter.clip(&less, |painter| painter.fill(&all, gray))));
    assert!(!covers(&|painter| painter.fill(&RoundedRect::new(all, 8.0), gray)));

    // A window that grew before its base was drawn for its new size.
    let mut composer = Composer::new(WINDOW.0, WINDOW.1, squares(gray, WINDOW), REACH);
    assert!(composer.covers());
    composer.resize(WINDOW.0 + 1, WINDOW.1);
    assert!(!composer.covers());
}

/// How many blocks of the base's own pixels are drawn, while it has any.
fn blocks_drawn(composer: &Composer) -> Option<usize> {
    composer.under.as_ref().map(|under| under.drawn.iter().filter(|drawn| **drawn).count())
}

fn jump_to(composer: &mut Composer, layer: LayerId, at: (i32, i32)) {
    jump(composer, layer, Property::X, f64::from(at.0));
    jump(composer, layer, Property::Y, f64::from(at.1));
}

#[test]
fn a_large_layer_moves_over_pixels_of_the_base_that_are_drawn_once() {
    let card = squares(Color::rgb8(200, 40, 40), (150, 150));
    let mut composer = composer();
    set(&mut composer, CARD, spec((150, 150), Arc::clone(&card)));
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    assert_eq!(blocks_drawn(&composer), None, "it has not moved");
    let mut time = 0;
    let mut move_to = |composer: &mut Composer, at: (i32, i32)| {
        time += FRAME;
        jump_to(composer, CARD, at);
        frame(composer, time, Mode::Layers, &mut buffer);
        let clip = view_of(composer, CARD);
        let drawn = reference(&composer.base, &[scene_at(&card, at, Some(clip))]);
        assert!(buffer == drawn, "at {at:?}");
        blocks_drawn(composer)
    };
    assert_eq!(move_to(&mut composer, (31, 17)), Some(9));
    let far = move_to(&mut composer, (330, 400));
    assert_eq!(move_to(&mut composer, (31, 17)), far, "nothing is drawn again");

    // A change of the base draws its place anew, whether the layer is over
    // it then or comes later.
    let new = squares(Color::rgb8(20, 200, 90), WINDOW);
    let mut changed = Damage::new();
    changed.add(PixelRect { x: 0, y: 0, width: 400, height: 130 });
    composer.set_base(new, Some(&changed));
    move_to(&mut composer, (40, 60));
    assert!(blocks_drawn(&composer) < far);
    move_to(&mut composer, (200, 20));

    composer.apply(Change::Remove(CARD), time);
    let before = composer.bytes();
    frame(&mut composer, time, Mode::Layers, &mut blank());
    assert_eq!(blocks_drawn(&composer), None);
    assert_eq!(composer.bytes(), before, "its memory waits for the next layer");
}

#[test]
fn a_small_layer_and_a_scroll_s_own_layers_keep_no_pixels_of_the_base() {
    let mut composer = composer();
    let square = squares(Color::rgb8(9, 9, 9), (20, 20));
    set(&mut composer, MARK, spec((20, 20), Arc::clone(&square)));
    set(&mut composer, LIST, list(0..900, 900));
    let inside = Spec { parent: Some(LIST), ..spec((200, 200), square) };
    set(&mut composer, HEADER, inside);
    let mut buffer = blank();
    for step in 0..4_u16 {
        jump(&mut composer, MARK, Property::X, f64::from(step) * 10.0);
        jump(&mut composer, LIST, Property::Scroll, f64::from(step) * 10.0);
        frame(&mut composer, u64::from(step) * FRAME, Mode::Layers, &mut buffer);
        assert_eq!(blocks_drawn(&composer), None);
    }
}

#[test]
fn a_live_scene_under_a_moving_layer_shows_its_last_picture() {
    let picture = |shade| {
        let mut scene = Scene::new(1.0);
        let all = Rect::new(Point::new(0.0, 0.0), Size::new(400.0, 500.0));
        Painter::new(&mut scene, all).fill(&all, Color::rgb8(shade, 80, 80));
        Arc::new(scene)
    };
    let live = LiveScene::new(1.0);
    live.show(picture(10));
    let mut base = Scene::new(1.0);
    let all = Rect::new(Point::new(0.0, 0.0), Size::new(400.0, 500.0));
    Painter::new(&mut base, all).live(&live, all);
    let mut composer = Composer::new(WINDOW.0, WINDOW.1, Arc::new(base), REACH);
    let card = squares(Color::rgb8(200, 40, 40), (150, 150));
    set(&mut composer, CARD, spec((150, 150), Arc::clone(&card)));
    let mut buffer = blank();
    frame(&mut composer, 0, Mode::Layers, &mut buffer);
    for (step, shade) in [(1, None), (2, Some(90)), (3, None), (4, Some(200)), (5, None)] {
        if let Some(shade) = shade {
            composer.show_live(&live, picture(shade));
        }
        let at = (step * 40, step * 50);
        jump_to(&mut composer, CARD, at);
        frame(&mut composer, u64::from(step.unsigned_abs()) * FRAME, Mode::Layers, &mut buffer);
        let clip = view_of(&composer, CARD);
        let drawn = reference(&composer.base, &[scene_at(&card, at, Some(clip))]);
        assert!(buffer == drawn, "at step {step}");
    }
}
