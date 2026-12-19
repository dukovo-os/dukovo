// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `image(source, description)` and `image::decorative(source)`: a picture
//! the app holds, drawn at its box (sections 12 and 17.2).
//!
//! Its natural size is its pixels as logical pixels, brought down to the
//! room it has with its shape kept; a box of another shape, from the
//! element's lengths, stretches it, and `.aspect_ratio(..)` keeps it.
//! A picture with a description is read as an image; a decorative one has
//! no node. Decoding at size, the bundle, file and web sources, and the
//! cache are the image sources' (a deferred row).

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::Size;

use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::image::ImageSource;
use crate::render::Painter;
use crate::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};

/// A picture, as `image(source, description)` makes it.
#[derive(Clone, Debug)]
pub struct Picture {
    source: ImageSource,
    description: Option<Text>,
}

/// A picture that carries meaning, which the screen reader describes.
pub fn image(source: impl Into<ImageSource>, description: impl Into<Text>) -> Picture {
    Picture { source: source.into(), description: Some(description.into()) }
}

impl Picture {
    pub(crate) fn decorative(source: ImageSource) -> Picture {
        Picture { source, description: None }
    }
}

impl<C> IntoElement<C> for Picture {
    fn into_element(self) -> Element<C> {
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false)
    }
}

impl ElementKind for Picture {
    fn name(&self) -> &'static str {
        "image"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn Widget> {
        Box::new(PictureWidget { picture: self.clone() })
    }
}

struct PictureWidget {
    picture: Picture,
}

impl Widget for PictureWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(picture) = element.downcast_ref::<Picture>() else { return };
        if !picture.source.image().is_clone_of(self.picture.source.image()) {
            cx.relayout();
        } else if picture.description != self.picture.description {
            cx.accessibility_changed();
        }
        self.picture = picture.clone();
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let image = self.picture.source.image();
        let natural = Size::new(f64::from(image.width()), f64::from(image.height()));
        let shrink =
            (room.max.width / natural.width).min(room.max.height / natural.height).min(1.0);
        room.fit(natural * shrink)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.image(self.picture.source.image(), cx.bounds());
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if let Some(description) = &self.picture.description {
            node.set_role(Role::Image);
            node.set_name(description.clone());
        }
    }
}
