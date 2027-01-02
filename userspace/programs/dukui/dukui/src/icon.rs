// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Icons (sections 15.5 and 17.2 of the design): `icon(name, description)`
//! draws one of the system set's icons, and `icon::decorative(name)` draws
//! one that carries no meaning of its own.
//!
//! An icon is either described or decorative: a described one is an
//! `Image` for a screen reader, named by its description, and a decorative
//! one is not read. Both are the size of the room their place gives, or,
//! when the place does not say, the icon size of the control size around
//! them: 16 pixels beside small and regular controls, 24 beside large
//! ones, whatever size the set's drawing has.
//! An icon that points ([`dukui_render::icon::Icon::mirrors`]) is flipped
//! in a right-to-left window and stays as it is under `.keep_direction()`.
//!
//! A name the set does not have panics in a debug build, naming the set's
//! folder, so a misspelling is found when the view first shows; a release
//! build draws nothing. A literal in `#[command(icon = "..")]` is checked
//! against the set's index when the program is built.

use std::rc::Rc;

use dukui_render::icon::Icon;
use dukui_tokens::Token;

use crate::FileKind;
use crate::access::{self, Role};
use crate::controls::look::apart;
use crate::element::{Element, ElementKind, Kind};
use crate::layout::Size;
use crate::render::Painter;
use crate::style::ControlSize;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::drawings::Stamp;
use crate::window_tree::env::{Direction, Env, Under};

/// The side of an icon whose place gives it no size, beside controls of
/// `size`: the set's smallest drawing size, 16 pixels, sits in the spec's
/// regular and small controls (24 and 20 pixels tall), and the next, 24,
/// in a large one (30). An icon the set lacks takes the same room, so a
/// layout does not move where the set is missing.
pub(crate) fn side(size: ControlSize) -> f64 {
    match size {
        ControlSize::Small | ControlSize::Regular => 16.0,
        ControlSize::Large | ControlSize::Scene => 24.0,
    }
}

/// Shows the icon called `name` of the system set, described to a screen
/// reader by `description`: `icon("pin", t!("notes-pinned"))`.
///
/// # Panics
///
/// In a debug build, when the set has no icon called `name`.
#[must_use]
#[track_caller]
pub fn icon<C>(name: &str, description: Text) -> Element<C> {
    element(name, Some(description))
}

/// Shows the icon called `name`, which only decorates: the screen reader skips
/// it, as for the icon beside a labeled menu item.
///
/// # Panics
///
/// In a debug build, when the set has no icon called `name`.
#[must_use]
#[track_caller]
pub fn decorative<C>(name: &str) -> Element<C> {
    element(name, None)
}

/// The icon called `name`, which only decorates, or the one called `other`
/// where the set has none of that name: for a name that a file of the
/// person's gives, where a misspelling is no fault of the app's.
///
/// # Panics
///
/// In a debug build, when the set has neither.
#[must_use]
#[track_caller]
pub fn decorative_or<C>(name: &str, other: &'static str) -> Element<C> {
    let kind = IconKind { name: name.to_owned(), other: Some(other), description: None };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

/// The icon of a file of `kind`, which only decorates: that of the kind
/// itself where the set has one, else that of its family.
#[track_caller]
pub(crate) fn of_file<C>(kind: FileKind) -> Element<C> {
    let families = [
        (FileKind::Image, "image-x-generic"),
        (FileKind::Audio, "audio-x-generic"),
        (FileKind::Video, "video-x-generic"),
    ];
    let family = families.into_iter().find(|(family, _)| kind.is(*family));
    decorative_or(&kind.id().replace('/', "-"), family.map_or("text-x-generic", |(_, icon)| icon))
}

#[track_caller]
fn element<C>(name: &str, description: Option<Text>) -> Element<C> {
    let kind = IconKind { name: name.to_owned(), other: None, description };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

#[derive(Clone)]
struct IconKind {
    name: String,
    /// The one drawn where the set lacks `name`.
    other: Option<&'static str>,
    description: Option<Text>,
}

impl ElementKind for IconKind {
    fn name(&self) -> &'static str {
        "icon"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(IconWidget { kind: self.clone() })
    }
}

struct IconWidget {
    kind: IconKind,
}

impl IconWidget {
    /// The icon, or in a debug build a panic that says where the set is.
    fn icon<'e>(&self, env: &'e Env) -> Option<&'e Icon> {
        let other = || self.kind.other.and_then(|other| env.icons.get(other));
        let found = env.icons.get(&self.kind.name).or_else(other);
        assert!(
            found.is_some() || !cfg!(debug_assertions),
            "there is no icon called `{}` in the icon set at {}",
            self.kind.name,
            env.icons.directory().display()
        );
        found
    }
}

impl AnyWidget for IconWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn std::any::Any = element;
        let Some(kind) = element.downcast_ref::<IconKind>() else { return };
        if kind.name != self.kind.name || kind.other != self.kind.other {
            cx.relayout();
        } else if kind.description != self.kind.description {
            cx.accessibility_changed();
        }
        self.kind = kind.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        // The name is looked up here too, so a misspelling is found when
        // the view first shows.
        self.icon(cx.env());
        let side = side(cx.control_size());
        room.fit(Size::new(side, side))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(icon) = self.icon(cx.walk.env) else { return };
        let place = cx.bounds();
        let mirrored = cx.direction() == Direction::RightToLeft && icon.mirrors();
        // A color of the data keeps 3:1 against what it lies on. It is
        // not stamped: a stamp is shared by every icon of one name.
        if let Some(tint) = cx.inherited.tint {
            let ground = match cx.inherited.under {
                Under::Region => cx.color(Token::Background),
                Under::Selected => cx.color_named("selection"),
                Under::Highlight => cx.color_named("highlight"),
            };
            let ink = apart(tint.in_scheme(cx.inherited.tokens), ground, 3.0);
            painter.icon_in(icon, place, ink, mirrored);
            return;
        }
        cx.stamp(Stamp::Icon { icon, mirrored }, place, painter, |painter| {
            if mirrored {
                painter.icon_mirrored(icon, place);
            } else {
                painter.icon(icon, place);
            }
        });
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if let Some(description) = &self.kind.description {
            node.set_role(Role::Image);
            node.set_name(description.clone());
        }
    }
}

#[cfg(test)]
mod tests;
