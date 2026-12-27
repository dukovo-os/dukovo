// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{Ink, Part, Step, Tag};
use crate::color::Color;
use crate::geometry::{Circle, Point, Rect, Size, Transform, Vector};
use crate::glyph::{Antialias, GlyphRun};
use crate::painter::{Painter, Shadow};
use crate::scene::Scene;

const PAGE: Rect = Rect::new(Point::new(0.0, 0.0), Size::new(200.0, 100.0));

/// "duke" in the test font, saying what its glyphs stand for.
fn duke() -> GlyphRun {
    let run = crate::glyph::tests::run("duke", 0.0, 0.0, Antialias::Gray);
    let of: Vec<_> = (0..4).map(|at| at..at + 1).collect();
    GlyphRun::new(run.font.clone(), 16.0, run.glyphs.to_vec()).standing_for("duke".into(), of)
}

fn recorded(mut scene: Scene, draw: impl FnOnce(&mut Painter<'_>)) -> Scene {
    draw(&mut Painter::new(&mut scene, PAGE));
    scene
}

#[test]
fn a_turned_text_is_glyphs_with_letters_on_paper_and_outlines_in_a_window() {
    let turned = |painter: &mut Painter<'_>| {
        painter.transform(Transform::rotate(0.5), |painter| {
            painter.glyphs(&duke(), Color::rgb8(1, 2, 3), Antialias::Gray);
        });
    };
    let scene = recorded(Scene::for_paper(4.0), turned);
    let parts: Vec<Part<'_>> = scene.parts().collect();
    let [Part::Glyphs(glyphs)] = &parts[..] else { panic!("{parts:?}") };
    let (text, of) = glyphs.letters().expect("the run said its letters");
    assert_eq!((text, of.len(), &of[2]), ("duke", 4, &(2..3)));
    assert_eq!((glyphs.size(), glyphs.glyphs().len()), (16.0, 4));
    let at = glyphs.space().apply(Point::new(1.0, 0.0));
    assert!((at.x - 4.0 * 0.5_f64.cos()).abs() < 1e-9 && (at.y - 4.0 * 0.5_f64.sin()).abs() < 1e-9);

    let window = recorded(Scene::new(4.0), turned);
    assert!(window.parts().all(|part| matches!(part, Part::Fill(_))));
}

#[test]
fn a_part_knows_what_it_lies_in_and_one_that_draws_nothing_holds_nothing() {
    let square = Rect::new(Point::new(1.0, 1.0), Size::new(5.0, 5.0));
    let blue = Color::rgb8(0, 0, 255);
    let scene = recorded(Scene::for_paper(1.0), |painter| {
        painter.tagged(Tag::List, Some(7), |painter| {
            painter.tagged(Tag::Item, None, |painter| painter.fill(&square, blue));
            painter.opacity(0.5, |painter| {
                painter.tagged(Tag::Item, None, |painter| painter.clip(&square, |_| {}));
            });
            painter.tagged(Tag::Item, None, |painter| painter.fill(&square, blue));
        });
    });
    let tags: Vec<_> = scene
        .tags()
        .iter()
        .map(|tagged| (tagged.tag.clone(), tagged.inside, tagged.parts.clone()))
        .collect();
    let items = [(Some(0), 0..1), (Some(0), 1..1), (Some(0), 1..2)];
    let items = items.map(|(inside, parts)| (Tag::Item, inside, parts));
    assert_eq!(tags[0], (Tag::List, None, 0..2));
    assert_eq!(tags[1..], items);
    assert_eq!(scene.tags()[0].key, Some(7));
    // A window's scene keeps none.
    let window = recorded(Scene::new(1.0), |painter| {
        painter.tagged(Tag::List, None, |painter| painter.fill(&square, blue));
    });
    assert!(window.tags().is_empty() && window.parts().len() == 1);
}

#[test]
fn a_shadow_can_be_drawn_alone_where_it_lies() {
    let scene = recorded(Scene::for_paper(2.0), |painter| {
        painter.fill(&PAGE, Color::rgb8(255, 255, 255));
        let shadow = Shadow::new(Vector::new(0.0, 2.0), 4.0, Color::rgb8(0, 0, 0));
        painter.shadow(&Circle::new(Point::new(50.0, 40.0), 10.0), &shadow);
    });
    let (piece, place) = scene.piece(1);
    // The circle, two standard deviations' reach of 12 pixels and the pixel
    // around that an edge may touch.
    assert_eq!(place, Rect::new(Point::new(67.0, 51.0), Size::new(66.0, 66.0)));
    assert!(matches!(piece.parts().nth(1), Some(Part::Shadow)));
}

#[test]
fn an_outline_and_its_color_can_be_read() {
    let scene = recorded(Scene::for_paper(2.0), |painter| {
        painter.fill(&PAGE, Color::rgb8(255, 0, 0).with_alpha(0.5));
    });
    let Some(Part::Fill(filled)) = scene.parts().next() else { panic!("no fill") };
    assert!(matches!(filled.ink(), Ink::Color([red, green, _, alpha])
        if red == 1.0 && green == 0.0 && alpha == 0.5));
    assert_eq!(filled.outline().rect().map(|rect| rect.size), Some(Size::new(400.0, 200.0)));
    let mut steps = Vec::new();
    filled.outline().steps(|step| steps.push(step));
    assert_eq!((steps[0], steps.len()), (Step::Move(Point::new(0.0, 0.0)), 5));
}

#[test]
fn a_page_s_part_of_what_is_longer_is_all_there_is_in_view() {
    let part = Rect::new(Point::new(0.0, 300.0), Size::new(200.0, 60.0));
    recorded(Scene::for_paper(1.0), |painter| {
        painter.transform(Transform::translate(Vector::new(0.0, -300.0)), |painter| {
            painter.only(part, |painter| assert_eq!(painter.visible(), part));
            assert_eq!(painter.visible().height(), PAGE.height(), "the rest is in view again");
        });
    });
}
