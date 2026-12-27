// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `plate(title)` and `cover(plate)`: what an app says over a scene, such as
//! a game or a map, in place of a dialog.
//!
//! A plate is a card over the scene with a title, words, buttons and what
//! else it needs, each in its place; it stands at an edge of the scene and
//! the scene goes on. Its buttons are at the end, and beside the words where
//! the plate is wide. `.large()` gives it the title and the buttons of what a
//! person looks at first.
//!
//! A cover shades the scene and lays its plate in the middle: a pause, or
//! what a game brought (`cover`). More than three buttons stand under one
//! another then, as a menu has them.
//!
//! The screen reader reads a plate as a group named by its title. When a
//! button of a plate stands in the wrong place, look at `beside_or_under`.

mod cover;
#[cfg(all(test, feature = "testing"))]
mod tests;

use std::any::Any;

use dukui_text::{BRAND_FAMILY, TextStyle, Weight};

pub use self::cover::{Cover, cover};
use super::button::ButtonKind;
use super::{card, text};
use crate::Text;
use crate::element::{Element, IntoElement, Kind, MadeAt};
use crate::layout::{
    Align, Arrangement, Children, Constraints, Inset, Layout, Length, Point, Rect, Size, arrange,
    layout,
};
use crate::style::ControlSize;

/// The most that a plate is wide unless it says otherwise, and the room
/// between it and the edge of the scene, above and below and at its sides.
const WIDEST: f64 = 352.0;
const FROM_EDGE: (f64, f64) = (16.0, 12.0);

/// How large the title of a plate is that isn't large, and what it says
/// under it.
const TITLE: f32 = 14.5;
const SAYS: f32 = 12.5;

/// The least width of a plate whose buttons stand beside its words, and the
/// room between the two.
const BESIDE: f64 = 520.0;
const BETWEEN: f64 = 18.0;

/// The least room that buttons beside the words leave these.
const WORDS_LEAST: f64 = 200.0;

/// The most buttons of a large plate that stand beside each other.
const IN_A_ROW: usize = 3;

/// What a plate leaves above each of its parts, and round them all inside
/// the card's own room.
struct Spaces {
    description: f64,
    content: f64,
    buttons: f64,
    under: f64,
    /// Between two buttons.
    button: f64,
    /// Above and below, and at the sides.
    around: (f64, f64),
}

const SMALL: Spaces = Spaces {
    description: 4.0,
    content: 10.0,
    buttons: 12.0,
    under: 10.0,
    button: 8.0,
    around: (0.0, 2.0),
};

const LARGE: Spaces = Spaces {
    description: 3.0,
    content: 13.0,
    buttons: 17.0,
    under: 9.0,
    button: 9.0,
    around: (6.0, 6.0),
};

/// Words and buttons over a scene, as [`plate`] makes them.
pub struct Plate<C> {
    title: Text,
    description: Option<Text>,
    content: Option<Element<C>>,
    buttons: Vec<Element<C>>,
    under: Option<Element<C>>,
    widest: f64,
    large: bool,
    /// Where the app's code made it.
    made: MadeAt,
}

/// A plate named `title`, for the edge of a scene:
///
/// ```
/// # use dukui::prelude::*;
/// # fn view<C: Commands>(game: Element<C>, go_back: C) -> Element<C> {
/// let lost = plate(Text::verbatim("No more moves"))
///     .description(Text::verbatim("The game could still be won 4 moves ago."))
///     .button(button(go_back).primary());
/// game.overlay(lost, Anchor::Bottom)
/// # }
/// ```
///
/// It leaves some room to the edge it stands at, and is as wide as its words,
/// to 352 pixels unless `.max_width(..)` says more.
#[must_use]
#[track_caller]
pub fn plate<C>(title: impl Into<Text>) -> Plate<C> {
    Plate {
        title: title.into(),
        description: None,
        content: None,
        buttons: Vec::new(),
        under: None,
        widest: WIDEST,
        large: false,
        made: MadeAt::here(),
    }
}

impl<C> Plate<C> {
    /// Says more under the title, in the muted style.
    #[must_use]
    pub fn description(mut self, description: impl Into<Text>) -> Plate<C> {
        self.description = Some(description.into());
        self
    }

    /// Puts `content` between the words and the buttons: what a game brought,
    /// as `facts(..).at_ends()`, or the steps of a reason.
    #[must_use]
    pub fn content(mut self, content: impl IntoElement<C>) -> Plate<C> {
        self.content = Some(content.into_element());
        self
    }

    /// Adds a button after those it has. The one that most people want comes
    /// first and is `.prominent()` on a cover or a large plate, and
    /// `.primary()` on another. For no more than the time that something
    /// takes, it is the `progress::ring()`.
    #[must_use]
    pub fn button(mut self, button: impl IntoElement<C>) -> Plate<C> {
        self.buttons.push(button.into_element());
        self
    }

    /// Puts `under` below the buttons: a last word about them, or a control
    /// as wide as the plate.
    #[must_use]
    pub fn under(mut self, under: impl IntoElement<C>) -> Plate<C> {
        self.under = Some(under.into_element());
        self
    }

    /// The most logical pixels that the plate is wide.
    #[must_use]
    pub fn max_width(mut self, width: f64) -> Plate<C> {
        self.widest = width;
        self
    }

    /// Gives it a large title and large buttons, and all the width it may
    /// have: for a plate at the edge of a scene that is what the person looks
    /// at now, as at the end of a game whose board still shows.
    #[must_use]
    pub fn large(mut self) -> Plate<C> {
        self.large = true;
        self
    }

    /// The plate itself, with no room to an edge.
    fn card(self) -> Element<C> {
        let Plate { title, description, content, buttons, under, large, made, .. } = self;
        let spaces = if large { LARGE } else { SMALL };
        let top = |element: Element<C>, room: f64| element.padding(Inset::default().top(room));
        let name = title.clone();
        let mut said = vec![if large {
            text(title).title().into_element()
        } else {
            let style = TextStyle::display().font(BRAND_FAMILY).size(TITLE);
            text(title).style(style.weight(Weight::Semibold)).into_element().heading_level(2)
        }];
        said.extend(description.map(|words| {
            let style = if large { TextStyle::body() } else { TextStyle::body().size(SAYS) };
            top(text(words).style(style).muted().into_element(), spaces.description)
        }));
        let is_menu = large && buttons.len() > IN_A_ROW;
        let has_words_only = content.is_none() && under.is_none() && !is_menu;
        said.extend(content.map(|content| top(content, spaces.content)));
        let said = column(said);
        let buttons = (!buttons.is_empty()).then(|| {
            if is_menu {
                let wide = buttons.into_iter().map(|button| button.width(Length::Fill));
                return column(wide.collect()).spacing(spaces.button).width(Length::Fill);
            }
            arrange(Arrangement::Wrap, buttons).spacing(spaces.button)
        });
        let mut parts = Vec::new();
        match buttons {
            Some(buttons) if has_words_only => {
                let layout = BesideOrUnder { gap: spaces.buttons, at_end: !large };
                parts.push(beside_or_under(layout, said, buttons));
            }
            Some(buttons) => {
                let buttons = top(buttons, spaces.buttons);
                let side = if large { Align::Start } else { Align::End };
                let buttons = if is_menu { buttons } else { buttons.align_self(side) };
                parts.extend([said, buttons]);
            }
            None => parts.push(said),
        }
        parts.extend(under.map(|under| top(under, spaces.under)));
        let (across, along) = spaces.around;
        let content = column(parts).padding(Inset::vertical(across).horizontal(along));
        let content = if large { content.width(Length::Fill) } else { content };
        let plate = card(content).over_scene().accessible_name(name).made(made);
        if large { plate.control_size(ControlSize::Scene) } else { plate }
    }
}

/// `parts` one under the other, each with the room above it that it says.
fn column<C>(parts: Vec<Element<C>>) -> Element<C> {
    arrange(Arrangement::Col, parts).spacing(0.0)
}

impl<C> IntoElement<C> for Plate<C> {
    fn into_element(self) -> Element<C> {
        let (widest, large) = (self.widest, self.large);
        let (across, along) = FROM_EDGE;
        layout(AtMost { widest, fills: large }, [self.card().key("plate")])
            .padding(Inset::vertical(across).horizontal(along))
    }
}

/// Whether `button` is a prominent one.
fn is_prominent<C>(button: &Element<C>) -> bool {
    let Kind::Widget(kind) = &button.node.kind else { return false };
    let kind: &dyn Any = &**kind;
    kind.downcast_ref::<ButtonKind>().is_some_and(ButtonKind::is_prominent)
}

/// A plate no wider than `widest`, and as wide where it `fills`. In more room
/// than it takes it is in the middle.
struct AtMost {
    widest: f64,
    fills: bool,
}

impl AtMost {
    fn plate(&self, room: Size, children: &mut Children<'_>) -> Size {
        let widest = self.widest.min(room.width);
        let least = if self.fills { widest } else { 0.0 };
        let max = Size::new(widest, room.height);
        children.measure(0, Constraints { min: Size::new(least, 0.0), max })
    }
}

impl Layout for AtMost {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let plate = self.plate(room.max, children);
        room.fit(plate)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let plate = self.plate(bounds.size, children);
        let left = ((bounds.width() - plate.width) / 2.0).floor().max(0.0);
        let top = ((bounds.height() - plate.height) / 2.0).floor().max(0.0);
        children.place(0, Point::new(left, top), plate);
    }
}

/// Buttons beside the words where there is much room, and else under them.
struct BesideOrUnder {
    /// The room above buttons that are under the words.
    gap: f64,
    /// Whether these are at the end then.
    at_end: bool,
}

fn beside_or_under<C>(how: BesideOrUnder, words: Element<C>, buttons: Element<C>) -> Element<C> {
    layout(how, [words.key("words"), buttons.key("buttons")])
}

impl BesideOrUnder {
    /// The words' size and that of the buttons, and whether they are beside
    /// each other in a plate `width` wide.
    fn sizes(width: f64, children: &mut Children<'_>) -> (Size, Size, bool) {
        let mut within = |child: usize, width: f64| {
            children.measure(child, Constraints::loose(Size::new(width, f64::INFINITY)))
        };
        let buttons = within(1, width);
        let left = width - buttons.width - BETWEEN;
        let beside = width.is_finite() && width >= BESIDE && left >= WORDS_LEAST;
        (within(0, if beside { left } else { width }), buttons, beside)
    }
}

impl Layout for BesideOrUnder {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let (words, buttons, beside) = Self::sizes(room.max.width, children);
        room.fit(if beside {
            Size::new(room.max.width, words.height.max(buttons.height))
        } else {
            let height = words.height + self.gap + buttons.height;
            Size::new(words.width.max(buttons.width), height)
        })
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let (words, buttons, beside) = Self::sizes(bounds.width(), children);
        let end = (bounds.width() - buttons.width).max(0.0);
        if beside {
            let middle = |size: Size| ((bounds.height() - size.height) / 2.0).round();
            children.place(0, Point::new(0.0, middle(words)), words);
            children.place(1, Point::new(end, middle(buttons)), buttons);
        } else {
            children.place(0, Point::new(0.0, 0.0), words);
            let left = if self.at_end { end } else { 0.0 };
            children.place(1, Point::new(left, words.height + self.gap), buttons);
        }
    }
}
