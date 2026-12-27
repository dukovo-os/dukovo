// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture of a view (section 20.9 of the design): [`picture`] lays a view
//! out by itself, on the thread that calls it, and draws it into an
//! [`Image`], which an app saves or shares.
//!
//! The view is one of [`Static`], the command type without a command, so
//! nothing that would send one can be in it. It is made where it is drawn:
//! an element is a part of the thread it was made on, so what goes to the
//! CPU pool is the function that makes it, with the data it shows.

use std::rc::Rc;
use std::time::{Duration, Instant};

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::image::{Alpha, Image};
use dukui_render::scene::Scene;
use dukui_render::tiles::{Pixels, Renderer};
use dukui_tokens::{Resolved, Token};

use super::{FrameWorkers, Painter};
use crate::element::Element;
use crate::image::{DEFAULT_BUDGET, Pictures};
use crate::print::Kit;
use crate::style::Scheme;
use crate::widget::Constraints;
use crate::window_tree::apart::Apart;
use crate::window_tree::env::Env;
use crate::window_tree::paint;

/// How long the pictures in a view may take to be read, before placeholders
/// stand for them.
const PICTURES: Duration = Duration::from_secs(5);

/// The command type of a view that sends nothing: it has no values, so a
/// button or a field cannot be made for it.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::render::Static;
///
/// fn chart(title: String, total: String) -> Element<Static> {
///     col![text(title).heading(), text(total)].into_element()
/// }
/// ```
///
/// ```compile_fail,E0277
/// use dukui::prelude::*;
/// use dukui::render::Static;
///
/// #[derive(Clone, Commands)]
/// enum ChartCommand {
///     Export,
/// }
///
/// fn chart() -> Element<Static> {
///     button(ChartCommand::Export).into_element()
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Static {}

impl Element<Static> {
    /// The same view for a window whose component has commands of its own,
    /// so the chart that is exported is the chart that shows.
    #[must_use]
    pub fn in_window<C>(self) -> Element<C> {
        Element::from_rc(self.node)
    }
}

/// How large a [`picture`] is and what it looks like.
#[derive(Clone, Debug)]
pub struct PictureOptions {
    size: Size,
    scale: f64,
    scheme: Option<Scheme>,
    background: Background,
}

/// What is behind the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Background {
    /// Nothing: the picture is transparent where the view draws nothing.
    #[default]
    Transparent,
    /// What is behind the content of a window in the picture's scheme.
    Window,
    /// One color.
    Color(Color),
}

impl PictureOptions {
    /// A picture of `size` in logical pixels, which the view fills, at scale
    /// 1, in the person's scheme, on nothing.
    #[must_use]
    pub fn new(size: Size) -> PictureOptions {
        PictureOptions { size, scale: 1.0, scheme: None, background: Background::default() }
    }

    /// With `scale` pixels to a logical pixel: 2 for a picture that is sharp
    /// on a dense screen.
    #[must_use]
    pub fn scale(mut self, scale: f64) -> PictureOptions {
        self.scale = if scale.is_finite() { scale.clamp(0.1, 8.0) } else { 1.0 };
        self
    }

    /// In `scheme`, whatever the person's.
    #[must_use]
    pub fn scheme(mut self, scheme: Scheme) -> PictureOptions {
        self.scheme = Some(scheme);
        self
    }

    /// On `background`.
    #[must_use]
    pub fn background(mut self, background: Background) -> PictureOptions {
        self.background = background;
        self
    }
}

/// Draws the view that `make` gives into a picture, as `options` say.
///
/// It takes as long as a window's first frame does and reads the pictures in
/// the view first, so an app calls it in a task. `make` moves there with the
/// data the view shows:
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::image::ImageKind;
/// use dukui::render::{self, PictureOptions, Static};
///
/// # fn chart(readings: &[f64]) -> Element<Static> { text(Text::data("chart")).into_element() }
/// # fn exported(readings: Vec<f64>) -> Result<Vec<u8>, dukui::image::ImageError> {
/// let options = PictureOptions::new(Size::new(1200.0, 800.0)).scale(2.0).scheme(Scheme::Light);
/// render::picture(|| chart(&readings), options).encode(ImageKind::Png)
/// # }
/// ```
#[must_use]
#[expect(clippy::needless_pass_by_value, reason = "the options are made for the call")]
pub fn picture(make: impl FnOnce() -> Element<Static>, options: PictureOptions) -> Image {
    let PictureOptions { size, scale, scheme, background } = options;
    let mut env = still_env(&Kit::current(), scheme);
    env.scale = scale;
    let background = match background {
        Background::Transparent => None,
        Background::Window => Some(paint::color(env.tokens().color(Token::Background))),
        Background::Color(color) => Some(color),
    };
    let size = Size::new(size.width.max(1.0), size.height.max(1.0));
    let view = Apart::new(env, &make().node, Constraints::tight(size));
    drawn(size, scale, |painter| {
        if let Some(color) = background {
            painter.fill(&painter.visible(), color);
        }
        view.paint(Point::new(0.0, 0.0), painter);
    })
}

/// What `draw` draws within `size`, `scale` pixels to a logical pixel. A side
/// is held to the most a picture has.
pub(crate) fn drawn(size: Size, scale: f64, draw: impl FnOnce(&mut Painter<'_>)) -> Image {
    let side = |length: f64| (length * scale).round().clamp(1.0, f64::from(u16::MAX)) as u16;
    let (width, height) = (side(size.width), side(size.height));
    let mut scene = Scene::new(scale);
    draw(&mut Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), size)));
    let stride = usize::from(width) * 4;
    let mut data = vec![0; stride * usize::from(height)];
    if let Some(mut pixels) = Pixels::new(&mut data, width, height, stride) {
        Renderer::new().draw(&scene, &mut pixels, None, &FrameWorkers);
    }
    Image::new(width, height, data, Alpha::Premultiplied)
        .unwrap_or_else(|_| unreachable!("the pixels are as many as the sides say"))
}

/// What a view that is drawn once is laid out by: `kit`'s fonts and words, the
/// colors of `scheme` or of the person's, and pictures that are read as the
/// layout asks for them.
pub(crate) fn still_env(kit: &Kit, scheme: Option<Scheme>) -> Env {
    let look = kit.look();
    let pictures = Pictures::new(look.bundle.clone(), DEFAULT_BUDGET);
    let shared = kit.shared(pictures.at_once(Instant::now() + PICTURES));
    let tokens = |scheme: Scheme| {
        Rc::new(match scheme {
            of_person if of_person == look.scheme => look.tokens.clone(),
            Scheme::Dark => Resolved::built_in().clone(),
            Scheme::Light => Resolved::built_in_light().clone(),
            Scheme::HighContrast => Resolved::built_in_high_contrast().clone(),
        })
    };
    let scheme = scheme.unwrap_or(look.scheme);
    let mut env = Env::new(scheme, tokens(scheme), &shared);
    for other in [Scheme::Dark, Scheme::Light].into_iter().filter(|other| *other != scheme) {
        env.add_scheme(other, tokens(other));
    }
    // Nothing moves in a picture, and nothing is behind it to shine through.
    env.reduce_motion = true;
    env.reduce_transparency = true;
    env
}

#[cfg(test)]
mod tests {
    use super::{Background, Image, PictureOptions, Static, picture};
    use crate::prelude::*;

    fn title() -> Element<Static> {
        col![text(Text::data("Rain")).heading(), text(Text::data("in Chicago"))].into_element()
    }

    fn pixel(image: &Image, x: usize, y: usize) -> [u8; 4] {
        let at = (y * usize::from(image.width()) + x) * 4;
        image.drawn_pixels()[at..at + 4].try_into().expect("a pixel has four parts")
    }

    #[test]
    fn a_picture_has_the_size_the_scale_and_the_ground_it_was_asked_for() {
        let options = PictureOptions::new(Size::new(120.0, 80.0)).scale(2.0);
        let clear = picture(title, options.clone());
        assert_eq!((clear.width(), clear.height()), (240, 160));
        assert_eq!(pixel(&clear, 239, 159), [0; 4]);
        assert!(clear.drawn_pixels().iter().any(|part| *part > 0), "the words are drawn");
        let red = Color::srgb(1.0, 0.0, 0.0);
        let on_red = picture(title, options.background(Background::Color(red)));
        assert_eq!(pixel(&on_red, 239, 159), [255, 0, 0, 255]);
    }

    #[test]
    fn a_picture_is_in_the_scheme_it_was_asked_for() {
        let options = PictureOptions::new(Size::new(120.0, 80.0)).background(Background::Window);
        let light = picture(title, options.clone().scheme(Scheme::Light));
        let dark = picture(title, options.scheme(Scheme::Dark));
        assert!(pixel(&light, 119, 79)[0] > 200);
        assert!(pixel(&dark, 119, 79)[0] < 80);
    }

    #[test]
    fn a_picture_drawn_on_another_thread_is_the_same() {
        let options = PictureOptions::new(Size::new(120.0, 80.0));
        let beside = options.clone();
        let other = std::thread::spawn(move || picture(title, beside)).join().expect("it draws");
        assert_eq!(other.drawn_pixels(), picture(title, options).drawn_pixels());
    }

    #[test]
    fn the_picture_of_a_window_is_drawn_within_three_frames() {
        let row = |at: usize| row![text(format!("Order {at}")), spacer(), text(format!("{at}.50"))];
        let orders = || col((0..30).map(row)).padding(Space::Margin).into_element();
        let options = PictureOptions::new(Size::new(1200.0, 800.0)).scale(2.0);
        // The first one reads the fonts and the theme.
        drop(picture(orders, options.clone()));
        let began = std::time::Instant::now();
        let drawn = picture(orders, options);
        let took = began.elapsed();
        assert_eq!((drawn.width(), drawn.height()), (2400, 1600));
        // The limit is for a release build; a test's own is many times slower.
        let limit = if cfg!(debug_assertions) { 4000 } else { 40 };
        assert!(took.as_millis() < limit, "{took:?}");
    }
}
