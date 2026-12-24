// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The spacing grid (section 11.4 of the design) and where an element sits
//! in the room it is given (sections 11.3 and 11.5).

use dukui_tokens::Resolved;

use crate::style::token_size;

/// Names a size of the spacing grid by its use. Each is a `space.*` token, so a theme may set it
/// apart from the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Space {
    /// 3 px: between the pieces stacked inside a compound control.
    Tight,
    /// 5 px: from a label to its control, and from an icon to the text
    /// beside it.
    Label,
    /// 7 px: between related controls and between buttons; a stack's gap
    /// when it is given none.
    Related,
    /// 11 px: between unrelated controls.
    Unrelated,
    /// 11 px: around the content of a window, a dialog or a page.
    Margin,
    /// 16 px: between sections of a page.
    Section,
    /// 18 px: the indent of a dependent option.
    Indent,
}

impl Space {
    /// The token's size in logical pixels in `tokens`.
    pub(crate) fn px(self, tokens: &Resolved) -> f64 {
        let name = match self {
            Space::Tight => "space.tight",
            Space::Label => "space.label",
            Space::Related => "space.related",
            Space::Unrelated => "space.unrelated",
            Space::Margin => "space.margin",
            Space::Section => "space.section",
            Space::Indent => "space.indent",
        };
        token_size(tokens, name)
    }
}

/// Holds a gap, a padding or a spacing: a [`Space`] token, or a number of logical pixels off the
/// grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gap {
    /// A token of the grid.
    Space(Space),
    /// Logical pixels.
    Px(f64),
}

impl Gap {
    /// The gap in logical pixels in `tokens`.
    pub(crate) fn px(self, tokens: &Resolved) -> f64 {
        match self {
            Gap::Space(space) => space.px(tokens),
            Gap::Px(px) => px.max(0.0),
        }
    }
}

impl From<Space> for Gap {
    fn from(space: Space) -> Gap {
        Gap::Space(space)
    }
}

impl From<f64> for Gap {
    fn from(px: f64) -> Gap {
        Gap::Px(px)
    }
}

/// Says where children sit across a stack, or an element in the room its parent gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    /// At the start: the top, or the reading direction's start.
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
    /// Across the whole room.
    Stretch,
    /// With the first lines of text on one line, for rows of text and
    /// controls.
    Baseline,
}

impl Align {
    /// How far into `room` something `length` long starts.
    pub(crate) fn offset(self, room: f64, length: f64) -> f64 {
        let spare = (room - length).max(0.0);
        match self {
            Align::Start | Align::Stretch | Align::Baseline => 0.0,
            Align::Center => spare / 2.0,
            Align::End => spare,
        }
    }
}

/// Names a corner or an edge's middle, where `.overlay(..)` pins an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anchor {
    /// The top corner at the start.
    TopStart,
    /// The top edge's middle.
    Top,
    /// The top corner at the end: a badge's place.
    TopEnd,
    /// The start edge's middle.
    Start,
    /// The middle.
    Center,
    /// The end edge's middle.
    End,
    /// The bottom corner at the start.
    BottomStart,
    /// The bottom edge's middle.
    Bottom,
    /// The bottom corner at the end.
    BottomEnd,
}

impl Anchor {
    /// How it aligns along the reading direction and down.
    pub(crate) fn aligns(self) -> (Align, Align) {
        match self {
            Anchor::TopStart => (Align::Start, Align::Start),
            Anchor::Top => (Align::Center, Align::Start),
            Anchor::TopEnd => (Align::End, Align::Start),
            Anchor::Start => (Align::Start, Align::Center),
            Anchor::Center => (Align::Center, Align::Center),
            Anchor::End => (Align::End, Align::Center),
            Anchor::BottomStart => (Align::Start, Align::End),
            Anchor::Bottom => (Align::Center, Align::End),
            Anchor::BottomEnd => (Align::End, Align::End),
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui_tokens::Resolved;

    use super::{Align, Gap, Space};

    #[test]
    fn the_grid_reads_the_spec_sizes_from_the_theme() {
        let tokens = Resolved::built_in();
        let sizes = [
            Space::Tight,
            Space::Label,
            Space::Related,
            Space::Unrelated,
            Space::Margin,
            Space::Section,
            Space::Indent,
        ]
        .map(|space| space.px(tokens));
        assert_eq!(sizes, [3.0, 5.0, 7.0, 11.0, 11.0, 16.0, 18.0]);
        assert_eq!(Gap::from(4.5).px(tokens), 4.5);
        assert_eq!(Gap::from(Space::Section).px(tokens), 16.0);
    }

    #[test]
    fn alignment_places_within_the_spare_room() {
        assert_eq!(Align::Start.offset(100.0, 40.0), 0.0);
        assert_eq!(Align::Center.offset(100.0, 40.0), 30.0);
        assert_eq!(Align::End.offset(100.0, 40.0), 60.0);
        assert_eq!(Align::End.offset(30.0, 40.0), 0.0, "what overflows starts at the start");
    }
}
