// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands in the place of a Terminal where no window server draws one: in
//! a test's pictures and in the preview on a developer's computer. It is the
//! frame that the window server draws around one, from the same source, and
//! below it a line that says what shows there on Dukovo. No shell runs.

use dukui_platform::Scheme;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::image::{Alpha, Image};
use dukui_text::{Options, TextAlign, TextStyle};
use dukui_tokens::Token;
use window_frame::letters::Fixed;
use window_frame::{Bar, Canvas, Layout, Lit, Look, Shape, Zoom, draw as frame, theme};

use crate::Text;
use crate::controls::look::text_options;
use crate::layout::Space;
use crate::render::Painter;
use crate::widget::{PaintCx, TextLayout};

/// Draws it in all the room of the element.
pub(super) fn draw(cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
    let (bounds, env) = (cx.bounds(), cx.walk.env);
    let scale = cx.scale();
    #[expect(clippy::cast_possible_truncation, reason = "a side of a window")]
    let side = |length: f64| (length * scale).round() as i32;
    let source = theme::Source::built_in();
    let scheme = match env.scheme {
        Scheme::Light => theme::Scheme::Light,
        Scheme::HighContrast => theme::Scheme::HighContrast,
        Scheme::Dark => theme::Scheme::Dark,
    };
    let theme = source.theme(source.chosen(scheme, None, None)).zoomed(Zoom::nearest(scale));
    let room = (side(bounds.size.width), side(bounds.size.height));
    // What the frame takes of the room is the same whatever it is around.
    let around = Layout::of(&theme, room, Shape::Pane, Bar::Full, None).frame;
    let inside = (room.0 * 2 - around.w, room.1 * 2 - around.h);
    if inside.0 <= 0 || inside.1 <= 0 {
        return;
    }
    let layout = Layout::of(&theme, inside, Shape::Pane, Bar::Full, None);
    let whole = layout.frame;
    let mut pixels = vec![0; Canvas::bytes_of(&whole)];
    // Its title is written by DukUI, in the fonts that the app has.
    let look = Look {
        title: "",
        acting: None,
        active: false,
        icon: None,
        elevated: false,
        developed: false,
        edited: false,
        opens: false,
        kept: false,
        lit: Lit::default(),
        pressed: None,
        tabs: None,
    };
    frame::frame(&theme, &Fixed::new(), &layout, &look, &mut Canvas::over(whole, &mut pixels));
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    let (Ok(width), Ok(height)) = (u16::try_from(whole.w), u16::try_from(whole.h)) else { return };
    let Ok(picture) = Image::new(width, height, pixels, Alpha::Premultiplied) else { return };
    painter.image(&picture, bounds);
    let logical = |rect: window_frame::Rect| {
        let at = |pixels: i32| f64::from(pixels) / scale;
        let corner = Point::new(bounds.left() + at(rect.x), bounds.top() + at(rect.y));
        Rect::new(corner, Size::new(at(rect.w), at(rect.h)))
    };
    let (title, page) = (logical(layout.title), logical(layout.content));
    painter.fill(&page, cx.color(Token::Background));
    let words = |id| env.text(&Text::message(id));
    let name = cx.layout_text(&words("dukui-terminal"), &TextStyle::caption(), None);
    let down = title.top() + (title.height() - name.height()) / 2.0;
    cx.draw_text(painter, &name, Point::new(title.left(), down), cx.color(Token::Muted));
    // In the middle of the page, as far from its edge as an app's own words.
    let beside = Space::Margin.px(cx.inherited.tokens);
    let room = (page.width() - 2.0 * beside).max(0.0);
    let centered = Options { align: TextAlign::Center, ..Options::default() };
    let options = text_options(env, cx.direction(), &centered);
    let here = words("dukui-terminal-stands-here");
    let line = (here.as_str(), &TextStyle::body(), Some(room));
    let here = TextLayout::new(&env.shaper, &options, env.device_scale(), line);
    let down = page.top() + (page.height() - here.height()) / 2.0;
    let corner = Point::new(page.left() + beside, down);
    cx.draw_text(painter, &here, corner, cx.color(Token::Muted));
}
