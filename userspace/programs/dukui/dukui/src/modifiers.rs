// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an element's modifiers set (sections 11, 15 and 17 of the design):
//! its lengths and spacing, where it sits, how it is moved, turned and cut,
//! what is drawn around it, and what the screen reader hears of it.
//!
//! The methods of `IntoElement` set these on the element's node; the window
//! tree reads them as it lays out, paints, hit-tests and describes the
//! node, so a widget never sees its own modifiers.

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use crate::Text;
use crate::layout::{Align, Gap, Length, Point, Transform, Vector};
use crate::motion::{Motion, Transition};
use crate::style::{Border, ControlSize, DataColor, Elevation, Outline, Scheme};

/// The modifiers of one element. The default changes nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Modifiers {
    pub(crate) padding: Option<Gap>,
    /// The gap between a container's children.
    pub(crate) spacing: Option<Gap>,
    /// The gap between a wrap's lines, or a grid's rows.
    pub(crate) line_spacing: Option<Gap>,
    pub(crate) width: Length,
    pub(crate) height: Length,
    pub(crate) min_width: Option<f64>,
    pub(crate) max_width: Option<f64>,
    pub(crate) min_height: Option<f64>,
    pub(crate) max_height: Option<f64>,
    /// Width over height.
    pub(crate) aspect_ratio: Option<f64>,
    pub(crate) shrink_priority: i32,
    /// Where a container places its children across it.
    pub(crate) align: Option<Align>,
    /// Where the element sits in the room its parent gives it.
    pub(crate) align_self: Option<Align>,
    /// The columns and the rows a grid's cell covers.
    pub(crate) span: Option<(usize, usize)>,
    pub(crate) cell_align: Option<Align>,
    pub(crate) offset: Vector,
    pub(crate) scale: Option<f64>,
    /// Degrees clockwise.
    pub(crate) rotate: f64,
    pub(crate) anchor_point: Option<Point>,
    pub(crate) opacity: Option<f64>,
    pub(crate) transform: Transform,
    pub(crate) quarter_turns: i32,
    pub(crate) clip: Option<Outline>,
    pub(crate) border: Option<Border>,
    pub(crate) shadow: Option<Elevation>,
    pub(crate) scheme: Option<Scheme>,
    pub(crate) control_size: Option<ControlSize>,
    pub(crate) keep_direction: bool,
    /// Whether the element takes the focus when its window opens.
    pub(crate) initial_focus: bool,
    pub(crate) layout_data: Option<LayoutData>,
    pub(crate) accessible_name: Option<Text>,
    pub(crate) description: Option<Text>,
    pub(crate) read_as_one: bool,
    pub(crate) heading_level: Option<u8>,
    pub(crate) marker: Option<DataColor>,
    pub(crate) tint: Option<DataColor>,
    /// Whether a form sets the element in by the indent, as a dependent
    /// option.
    pub(crate) indent: bool,
    /// Whether the element is the label of the one after it, for the
    /// screen reader (a form's label before its control).
    pub(crate) labels_next: bool,
    /// What `.tooltip(..)` says.
    pub(crate) tooltip: Option<Text>,
    /// The panel `.popover(..)` shows while it is open.
    pub(crate) popover: Option<crate::popover::Popover>,
    /// The card `.hover_card(..)` shows when the pointer rests.
    pub(crate) hover_card: Option<crate::popover::HoverCard>,
    /// Whether the element's ground is the window's glass, translucent
    /// unless the person reduces transparency (`.extend_glass()`).
    pub(crate) glass: bool,
    /// How changes to its place, size, opacity, offset, scale and rotation
    /// move (`.animate(..)`).
    pub(crate) motion: Option<Motion>,
    /// How it arrives and leaves (`.transition(..)`).
    pub(crate) transition: Option<Transition>,
    /// What `.drag`, `.drop` and their kin set (section 16.4).
    pub(crate) drag: Option<Rc<crate::drag::Dragging>>,
}

impl Modifiers {
    /// Whether the element is drawn moved, sized or turned from where the
    /// layout placed it.
    pub(crate) fn moves(&self) -> bool {
        self.offset != Vector::new(0.0, 0.0)
            || self.scale.is_some_and(|scale| scale != 1.0)
            || self.rotate != 0.0
            || !self.transform.is_identity()
    }

    /// The quarter turns taken to 0 to 3.
    pub(crate) fn turns(&self) -> i32 {
        self.quarter_turns.rem_euclid(4)
    }

    /// The transform its `.offset`, `.scale`, `.rotate` and `.transform`
    /// make together: the scale and the turn first, then each offset.
    pub(crate) fn combined(&self) -> Transform {
        Transform {
            offset: self.offset + self.transform.offset,
            scale: self.scale.unwrap_or(1.0) * self.transform.scale,
            rotation: self.rotate + self.transform.rotation,
        }
    }
}

/// A value `.layout_data(..)` gives an app's own layout. Two are the same
/// only when they are the one value, as the layout cannot be asked how to
/// compare its own type.
#[derive(Clone)]
pub(crate) struct LayoutData(pub(crate) Rc<dyn Any>);

impl PartialEq for LayoutData {
    fn eq(&self, other: &LayoutData) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for LayoutData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LayoutData(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::Modifiers;
    use crate::layout::{Transform, Vector};

    #[test]
    fn the_default_moves_nothing_and_turns_reduce_to_a_whole_turn() {
        let mut modifiers = Modifiers::default();
        assert!(!modifiers.moves());
        modifiers.quarter_turns = -1;
        assert_eq!(modifiers.turns(), 3);
        modifiers.quarter_turns = 6;
        assert_eq!(modifiers.turns(), 2);
    }

    #[test]
    fn the_transform_applies_after_scale_and_rotate() {
        let modifiers = Modifiers {
            offset: Vector::new(2.0, 0.0),
            scale: Some(2.0),
            rotate: 30.0,
            transform: Transform { offset: Vector::new(0.0, 5.0), scale: 1.5, rotation: 60.0 },
            ..Modifiers::default()
        };
        assert!(modifiers.moves());
        let combined = modifiers.combined();
        assert_eq!(combined.offset, Vector::new(2.0, 5.0));
        assert_eq!((combined.scale, combined.rotation), (3.0, 90.0));
    }
}
