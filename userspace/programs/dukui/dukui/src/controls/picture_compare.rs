// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `picture_compare(&old, &new, &view, make)`: two pictures, as a file
//! before and after a change, in the way the app picks: beside each other,
//! one over the other with a line the person drags, or what differs.
//!
//! Both are shown at the same scale from the same corner, so pictures of
//! two sizes keep their sizes beside each other, and both move and zoom
//! together as a [`zoomable`](crate::zoomable) does. The app keeps the
//! view, the line's place and what differs, which
//! [`PictureDifference::of`] works out in a task:
//! `cx.spawn_compute(move || PictureDifference::of(&old, &new), Compared)`.
//!
//! The old picture is where reading starts, as what came before is read
//! first: on the left, and in a window that reads from the right on the
//! right, beside the new one as well as on its side of the line. The pictures
//! themselves are never mirrored.
//!
//! When the two drift apart, look at `picture_compare/layers.rs`, which places
//! both from the one scale; when the wrong pixels are marked, at
//! `picture_compare/difference.rs`; when the line does not move, see that
//! `run` keeps the value it is sent.

mod difference;
mod layers;

use std::rc::Rc;

use dukui_render::geometry::Size;
use dukui_render::image::Image;

pub use difference::PictureDifference;
use layers::{How, Layers};

use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, IntoElement, Kind, MadeAt};
use crate::image::ImageSource;
use crate::layout::{Align, Length, Space, Transform};
use crate::{Text, col, row, text, zoomable};

/// How [`picture_compare`] shows its two pictures.
enum CompareWay<'a> {
    /// Beside each other.
    Beside,
    /// One over the other: the old one from the side reading starts at up to
    /// a line, the new one after it. The part of the width the line is at,
    /// from 0 to 1, is the app's; `make` gives the command for another.
    Slider(f64, Rc<dyn Fn(f64) -> Act>),
    /// The new one, quiet, with what differs painted strongly over it. None
    /// while the app's task still compares them.
    Difference(Option<&'a PictureDifference>),
}

/// Two pictures compared, as [`picture_compare`] makes it.
pub struct PictureCompare<'a, C> {
    old: Image,
    new: Image,
    view: Transform,
    make: Rc<dyn Fn(Element<C>) -> Element<C> + 'a>,
    way: CompareWay<'a>,
    made: MadeAt,
}

/// Shows `old` and `new` beside each other, moved and sized by `view`, which
/// the app keeps as a [`zoomable`](crate::zoomable)'s: `make` gives the
/// command for a new one. The old one is where reading starts, on the right
/// in a window that reads from the right.
#[track_caller]
pub fn picture_compare<'a, C, G>(
    old: &Image,
    new: &Image,
    view: &Transform,
    make: impl Fn(Transform) -> G + Clone + 'a,
) -> PictureCompare<'a, C>
where
    C: Uses<G> + 'static,
    G: Commands + SetsValue<Transform>,
{
    let shown = *view;
    PictureCompare {
        old: old.clone(),
        new: new.clone(),
        view: shown,
        make: Rc::new(move |pane| zoomable(pane, &shown, make.clone()).into_element()),
        way: CompareWay::Beside,
        made: MadeAt::here(),
    }
}

impl<'a, C: 'static> PictureCompare<'a, C> {
    /// Lays the new picture over the old one with a line at `at`, from 0 to
    /// 1 of the width, which the person drags, or moves with the arrow keys
    /// by a hundredth and with Page Up and Page Down by a tenth. The old one
    /// shows from where reading starts up to the line. While the pictures are
    /// zoomed, a drag away from the line moves them.
    #[must_use]
    pub fn slider<G>(mut self, at: f64, make: impl Fn(f64) -> G + 'static) -> Self
    where
        C: Uses<G>,
        G: Commands,
    {
        let route = C::route();
        let send = Rc::new(move |at| Act::new(Rc::new(make(at)), route));
        let at = if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.5 };
        self.way = CompareWay::Slider(at, send);
        self
    }

    /// Shows what differs, as `difference` found it, or that they are still
    /// being compared while there is none.
    #[must_use]
    pub fn difference(mut self, difference: Option<&'a PictureDifference>) -> Self {
        self.way = CompareWay::Difference(difference);
        self
    }
}

impl<C: 'static> IntoElement<C> for PictureCompare<'_, C> {
    fn into_element(self) -> Element<C> {
        let PictureCompare { old, new, view, make, way, made } = self;
        let both = Size::new(
            f64::from(old.width().max(new.width())),
            f64::from(old.height().max(new.height())),
        );
        let size = |of: &Image| Size::new(f64::from(of.width()), f64::from(of.height()));
        let picture = |of: &Image, name: &'static str| {
            crate::image(ImageSource::held(of.clone()), Text::message(name)).into_element()
        };
        let before = (size(&old), picture(&old, "dukui-compare-before"));
        let after = (size(&new), picture(&new, "dukui-compare-after"));
        let pane = |pictures: Vec<(Size, Element<C>)>, how: How| {
            let (sizes, children): (Vec<_>, Vec<_>) = pictures.into_iter().unzip();
            let kind = Layers::new(both, sizes, how, view.scale);
            Element::new(Kind::Widget(Rc::new(kind)), children, false)
                .height(Length::Fill)
                .width(Length::Fill)
        };
        let said = |words: Text| text(words).caption().into_element();
        let filled = |element: Element<C>| element.height(Length::Fill).width(Length::Fill);
        let (pictures, words): (Element<C>, Option<Text>) = match way {
            CompareWay::Beside => {
                let side = |one, name: &'static str| {
                    let shown = filled(make(pane(vec![one], How::Plain)));
                    let name = said(Text::message(name));
                    filled(col![shown, name].align(Align::Center).into_element())
                };
                let sides =
                    [side(before, "dukui-compare-before"), side(after, "dukui-compare-after")];
                (row(sides).spacing(Space::Related).into_element(), None)
            }
            CompareWay::Slider(at, send) => {
                (make(pane(vec![before, after], How::Split(at, send))), None)
            }
            CompareWay::Difference(found) => {
                let marks = found.and_then(PictureDifference::marks).cloned();
                let words = found.map_or_else(
                    || Text::message("dukui-compare-working"),
                    PictureDifference::words,
                );
                (make(pane(vec![after], How::Quiet(marks))), Some(words))
            }
        };
        let sizes = (size(&old) != size(&new)).then(|| {
            Text::message("dukui-compare-sizes")
                .arg("before-width", old.width())
                .arg("before-height", old.height())
                .arg("after-width", new.width())
                .arg("after-height", new.height())
        });
        let lines = [words, sizes].into_iter().flatten().map(said);
        let below = col(lines).align(Align::Center);
        col![filled(pictures), below]
            .align(Align::Center)
            .spacing(Space::Related)
            .into_element()
            // Its own width is what the room gives, not its words'.
            .width(Length::Fill)
            .made(made)
    }
}
