// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ground of the window of a preview: the picture, which the pointer
//! moves and makes larger, or nothing under what stands on it. It has the
//! keyboard, so that the keys of the window work whatever the file is.

use std::f64::consts::FRAC_PI_2;

use dukui::image::Image;
use dukui::layout::{Point, Rect, Size, Vector};
use dukui::prelude::*;
use dukui::render::Transform;
use dukui::widget::{PointerButton, PointerEvent, PointerPhase};
use dukui::{CursorShape, double_tap_at};

use super::command::{OnSight, PreviewCommand};
use super::sight::{STEP, Sight};

/// How far the wheel turns for one step closer, in points: a notch of it.
const NOTCH: f64 = 60.0;

/// A picture, how large its file's is and how it is looked at.
#[derive(Clone, Debug)]
pub struct Staged {
    /// What is there of it.
    pub picture: Image,
    /// How large it is in the file.
    pub full: Size,
    /// How it is looked at.
    pub sight: Sight,
}

/// The ground with `staged` on it, which a reader hears as `words`.
pub fn stage(staged: Option<Staged>, words: Text) -> Element<PreviewCommand> {
    let is_large = staged.as_ref().is_some_and(|staged| staged.sight.is_large());
    let is_picture = staged.is_some();
    let ground = canvas(move |painter, cx| {
        if let Some(Staged { picture, full, sight }) = &staged {
            let place = sight.place(*full, cx.size());
            draw(painter, picture, place, sight.turns());
        }
    });
    let ground = ground.focusable().describe(words);
    let ground = if is_picture {
        ground
            .on_pointer(move |event| pointed(&event, is_large).map(PreviewCommand::See))
            .on_gesture(double_tap_at(|at| PreviewCommand::See(OnSight::Toggle(at))))
    } else {
        ground
    };
    let ground = if is_large { ground.cursor(CursorShape::Grab) } else { ground };
    // It is all of the window that takes keys: a ring around it would only
    // stand in the picture.
    ground.width(Length::Fill).height(Length::Fill).own_focus_ring()
}

/// Draws `picture` in `place`, turned to the right by `turns` quarters.
fn draw(painter: &mut dukui::render::Painter<'_>, picture: &Image, place: Rect, turns: u8) {
    if turns == 0 {
        return painter.image(picture, place);
    }
    let Size { width, height } = place.size;
    let (width, height) = if turns % 2 == 1 { (height, width) } else { (width, height) };
    let upright = Rect::new(Point::new(-width / 2.0, -height / 2.0), Size::new(width, height));
    let middle =
        Vector::new(place.left() + place.width() / 2.0, place.top() + place.height() / 2.0);
    let turned = Transform::rotate(f64::from(turns) * FRAC_PI_2);
    painter.transform(turned.then(&Transform::translate(middle)), |painter| {
        painter.image(picture, upright);
    });
}

/// What the pointer does to a picture, of which there is more than shows if
/// it `is_large`.
fn pointed(event: &PointerEvent, is_large: bool) -> Option<OnSight> {
    match event.phase() {
        PointerPhase::Move if is_large && event.buttons().contains(PointerButton::Primary) => {
            Some(OnSight::Move(event.movement()))
        }
        PointerPhase::Scroll => {
            let scroll = event.scroll()?;
            // Two fingers on a touchpad move it, as they move all else.
            if scroll.precise() && !scroll.modifiers().control {
                let by = Vector::new(-scroll.delta().x, -scroll.delta().y);
                return is_large.then_some(OnSight::Move(by));
            }
            let factor = STEP.powf(-scroll.delta().y / NOTCH);
            Some(OnSight::Zoom(factor, Some(scroll.position())))
        }
        _ => None,
    }
}
