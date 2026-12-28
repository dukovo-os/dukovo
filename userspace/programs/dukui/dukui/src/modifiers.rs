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

use dukui_platform::shell::{PanelManner, PanelPlace};

use crate::Text;
use crate::element::{Act, Node};
use crate::layout::{Align, Gap, Inset, Length, Point, Transform, Vector};
use crate::motion::{Motion, Transition};
use crate::style::{Border, ControlSize, DataColor, Elevation, Outline, Scheme};

/// The modifiers of one element. The default changes nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Modifiers {
    pub(crate) padding: Option<Inset>,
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
    /// Whether the window first gives the focus to what is outside the
    /// element, if anything there takes it.
    pub(crate) focused_last: bool,
    pub(crate) layout_data: Option<LayoutData>,
    pub(crate) accessible_name: Option<Text>,
    pub(crate) description: Option<Text>,
    pub(crate) read_as_one: bool,
    pub(crate) heading_level: Option<u8>,
    pub(crate) marker: Option<DataColor>,
    pub(crate) tint: Option<DataColor>,
    /// Whether a page shows the element whole or not at all.
    pub(crate) keep_together: bool,
    /// Whether what is in the element is there to be looked at alone: it can
    /// be scrolled, and no press, key or focus and no command reaches it.
    pub(crate) still: bool,
    /// Whether a form sets the element in by the indent, as a dependent
    /// option.
    pub(crate) indent: bool,
    /// Whether the element is the label of the one after it, for the
    /// screen reader (a form's label before its control).
    pub(crate) labels_next: bool,
    /// What `.tooltip(..)` says.
    pub(crate) tooltip: Option<Text>,
    /// The panel `.popover(..)` shows while it is open.
    pub(crate) popover: Option<Box<crate::popover::Popover>>,
    /// The card `.hover_card(..)` shows when the pointer rests.
    pub(crate) hover_card: Option<crate::popover::HoverCard>,
    /// Whether the element's ground goes on from the window's frame, in the
    /// window color unless the person reduces transparency
    /// (`.extend_glass()`).
    pub(crate) glass: bool,
    /// How changes to its place, size, opacity, offset, scale and rotation
    /// move (`.animate(..)`).
    pub(crate) motion: Option<Motion>,
    /// How it arrives and leaves (`.transition(..)`).
    pub(crate) transition: Option<Transition>,
    /// What `.drag`, `.drop` and their kin set (section 16.4).
    pub(crate) drag: Option<Rc<crate::drag::Dragging>>,
    // What the element says about its window (section 7.3). The title and
    // the taskbar's bar tell a `None` the view wrote from no modifier: a
    // hidden window keeps reading the views that write either.
    /// What `.window_title(..)` says.
    pub(crate) window_title: Option<Option<Text>>,
    /// What `.edited(..)` says.
    pub(crate) edited: Option<bool>,
    /// Whether the window's title opens something, which the window of a
    /// document says of its own.
    pub(crate) title_opens: Option<bool>,
    /// What `.full_screen(..)` says.
    pub(crate) full_screen: Option<FullScreen>,
    /// The content `.title_bar(..)` puts in the title bar.
    pub(crate) title_bar: Option<TitleBar>,
    /// What `.taskbar_progress(..)` says, from 0 to 1.
    pub(crate) taskbar_progress: Option<Option<f64>>,
    /// What `.panel_place(..)` says.
    pub(crate) panel_place: Option<PanelPlace>,
    /// What `.panel_manner(..)` says.
    pub(crate) panel_manner: Option<PanelManner>,
    /// Whether the window's notes stand over its foot (`.holds_notes()`).
    pub(crate) holds_notes: bool,
    /// Whether `.own_focus_ring()` keeps the focus ring from it.
    pub(crate) own_ring: bool,
}

// With the two counts of its `Rc` it fits a kilobyte: the C library's blocks
// are powers of two, so one byte more takes two kilobytes for each element.
const _: () = assert!(size_of::<Modifiers>() + 2 * size_of::<usize>() <= 1024);

thread_local! {
    static NONE: Rc<Modifiers> = Rc::default();
}

impl Modifiers {
    /// The modifiers of an element that has none of its own. They are one
    /// value for all of them, since they take a kilobyte and most elements of
    /// a long list have none.
    pub(crate) fn none() -> Rc<Modifiers> {
        // The value may be gone where an element is made as its thread ends.
        NONE.try_with(Rc::clone).unwrap_or_default()
    }

    /// Whether the element is drawn moved, sized or turned from where the
    /// layout placed it.
    pub(crate) fn moves(&self) -> bool {
        self.offset != Vector::new(0.0, 0.0)
            || self.scale.is_some_and(|scale| scale != 1.0)
            || self.rotate != 0.0
            || !self.transform.is_identity()
    }

    /// Whether the element looks as it does with `other`: they differ, if at
    /// all, in what they say about the window, which is drawn nowhere in it.
    /// A title that follows what is typed changes with every letter.
    pub(crate) fn looks_as(&self, other: &Modifiers) -> bool {
        let of_the_window = Modifiers {
            window_title: other.window_title.clone(),
            edited: other.edited,
            title_opens: other.title_opens,
            full_screen: other.full_screen.clone(),
            taskbar_progress: other.taskbar_progress,
            ..self.clone()
        };
        of_the_window == *other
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

/// Whether a view says its window is full screen, and what a person's
/// asking for the other state sends.
#[derive(Clone)]
pub(crate) struct FullScreen {
    pub(crate) full: bool,
    /// `make(!full)`.
    pub(crate) toggle: Act,
}

impl PartialEq for FullScreen {
    fn eq(&self, other: &FullScreen) -> bool {
        self.full == other.full && self.toggle.command.same(&*other.toggle.command)
    }
}

impl fmt::Debug for FullScreen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FullScreen")
            .field("full", &self.full)
            .field("toggle", &self.toggle.command.id())
            .finish()
    }
}

/// The element of a title bar. Two are the same only when they are the one
/// node, as nodes are not compared.
#[derive(Clone, Debug)]
pub(crate) struct TitleBar(pub(crate) Rc<Node>);

impl PartialEq for TitleBar {
    fn eq(&self, other: &TitleBar) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::Modifiers;
    use crate::element::{Element, IntoElement};
    use crate::layout::{Space, Transform, Vector};

    #[test]
    fn elements_without_any_share_one_value() {
        let (one, other) = (Element::<()>::empty(), Element::<()>::empty());
        assert!(Rc::ptr_eq(&one.node.modifiers, &other.node.modifiers));
        let padded = one.padding(Space::Related);
        assert!(!Rc::ptr_eq(&padded.node.modifiers, &other.node.modifiers));
        assert_eq!(*other.node.modifiers, Modifiers::default());
    }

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
