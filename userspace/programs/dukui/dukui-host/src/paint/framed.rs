// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of the picture with its frame, as it was last drawn.

use std::mem;

use dukui_platform::present::stride_of;
use dukui_platform::{Scheme, WindowId};
use window_frame::letters::Letters;
use window_frame::{
    Beneath, Button, Canvas, Colour, Layout, Lit, Look, Rect, Theme, backdrop, draw, veil,
};

use super::{Layer, PIXEL};
use crate::icon::Drawn;
use crate::region::Region;
use crate::server::{Content, Server};

/// What does not show.
const NOTHING: Colour = Colour::BLACK.covering(0);

/// All that a window's frame is drawn from.
#[derive(Clone, Debug, PartialEq)]
struct Face {
    layout: Layout,
    theme: Theme,
    active: bool,
    bar: Bar,
}

/// What the title bar alone shows of it.
#[derive(Clone, Debug, PartialEq)]
struct Bar {
    icon: Option<Drawn>,
    title: String,
    edited: bool,
    lit: Option<Button>,
    pressed: Option<Button>,
}

impl Face {
    fn look(&self) -> Look<'_> {
        Look {
            title: &self.bar.title,
            // Windows share a frame only on Dukovo, whose window server
            // draws the tabs.
            tabs: None,
            acting: None,
            active: self.active,
            // Drawn over the general one, in its own colors.
            icon: None,
            elevated: false,
            developed: false,
            edited: self.bar.edited,
            // The app is not told of a press on its title here, so nothing
            // says that one would open something.
            opens: false,
            // The person's system keeps a window above others, or does not.
            kept: false,
            lit: Lit::on(self.bar.lit),
            pressed: self.bar.pressed,
        }
    }
}

/// A part of a frame: where it lies from the frame's corner, and its
/// pixels.
struct Part {
    rect: Rect,
    pixels: Vec<u8>,
}

impl Part {
    fn of(rect: Rect, draw: impl FnOnce(&mut Canvas<'_>)) -> Part {
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        draw(&mut Canvas::over(rect, &mut pixels));
        Part { rect, pixels }
    }
}

/// How much of a frame the next picture draws again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Again {
    #[default]
    Nothing,
    /// The title bar, which is the first strip.
    Bar,
    /// Every strip.
    Strips,
    /// The strips, and what the frame draws around them.
    All,
}

/// A window as it is drawn.
pub(super) struct Framed {
    /// The pixel of the picture the frame's corner is at.
    corner: (i32, i32),
    face: Face,
    /// Whether a dialog keeps the person from the window.
    veiled: bool,
    strips: Vec<Part>,
    halo: Vec<Part>,
    again: Again,
}

impl Framed {
    /// The window `id` with its `icon` for the next picture, from how it was
    /// in the last. Adds where it differs to `changed`, and what its frame is made from
    /// to `composed`.
    pub(super) fn next(
        server: &Server,
        (id, icon): (WindowId, Option<Drawn>),
        before: Option<Framed>,
        changed: &mut Region,
        composed: &mut Region,
    ) -> Framed {
        let window = &server.windows[&id];
        let (lit, pressed) = server.buttons(id);
        let (title, edited) = (window.title.clone(), window.hints.edited);
        let bar = Bar { icon, title, edited, lit, pressed };
        let face = Face {
            layout: server.layout(id),
            theme: server.dressing.themed,
            active: server.is_active(id),
            bar,
        };
        let mut framed = Framed {
            corner: server.corner(id),
            face,
            veiled: server.veiled(id),
            strips: Vec::new(),
            halo: Vec::new(),
            again: Again::All,
        };
        // What the window itself draws is never beneath its frame.
        let another = framed.is_over(changed);
        match before {
            Some(before) => framed.follow(before, changed),
            None => changed.add(framed.bounds()),
        }
        if another {
            framed.again = framed.again.max(Again::Strips);
        }
        framed.see_beneath(changed, composed);
        if let Some(content) = &window.content {
            let at = framed.surface();
            for part in content.changed.rects() {
                changed.add(part.moved(at.0, at.1));
            }
        }
        framed
    }

    /// Takes what was drawn of the window `before`, as far as it is still
    /// so, and adds where it is not to `changed`.
    fn follow(&mut self, before: Framed, changed: &mut Region) {
        self.again = if before.face.layout != self.face.layout
            || before.face.theme != self.face.theme
            || before.face.active != self.face.active
        {
            Again::All
        } else if before.face.bar != self.face.bar {
            Again::Bar
        } else {
            Again::Nothing
        };
        if self.again == Again::All || before.corner != self.corner {
            changed.add(before.bounds());
            changed.add(self.bounds());
        } else if self.again == Again::Bar {
            let bar = self.face.layout.strips().into_iter().next();
            changed.add(bar.unwrap_or_default().moved(self.corner.0, self.corner.1));
        }
        if before.veiled != self.veiled {
            changed.add(self.face.layout.content.moved(self.corner.0, self.corner.1));
        }
        if before.corner != self.corner && self.face.theme.pane.is_some() {
            self.again = self.again.max(Again::Strips);
        }
        (self.strips, self.halo) = (before.strips, before.halo);
    }

    /// Where the window and all that its frame draws is in the picture.
    pub(super) fn bounds(&self) -> Rect {
        self.face.layout.bounds().moved(self.corner.0, self.corner.1)
    }

    /// Where the corner of what the app draws is in the picture.
    fn surface(&self) -> (i32, i32) {
        let surface = self.face.layout.surface;
        (self.corner.0 + surface.x, self.corner.1 + surface.y)
    }

    /// The strips of a frame of glass where they lie in the picture, each
    /// with all that a blur of what is beneath it reaches.
    fn bands(&self) -> Vec<(Rect, Rect)> {
        let Some(pane) = self.face.theme.pane else { return Vec::new() };
        let (x, y) = self.corner;
        let strips = self.face.layout.strips().into_iter();
        strips
            .map(|strip| (strip.moved(x, y), backdrop::band(strip, pane.blur).moved(x, y)))
            .collect()
    }

    /// Whether what shows through a frame of glass is another now.
    fn is_over(&self, changed: &Region) -> bool {
        self.bands().iter().any(|(_, band)| changed.meets(band))
    }

    /// Has all that lies beneath the strips composed that are drawn again.
    fn see_beneath(&self, changed: &mut Region, composed: &mut Region) {
        let strips = match self.again {
            Again::Nothing => 0,
            Again::Bar => 1,
            Again::Strips | Again::All => usize::MAX,
        };
        for (strip, band) in self.bands().into_iter().take(strips) {
            changed.add(strip);
            composed.add(band);
        }
    }

    /// Draws what is to be drawn again of the frame. `picture`, whose rows
    /// are `width` pixels long, has all that lies behind the window by now,
    /// and nothing of the window yet.
    pub(super) fn draw(&mut self, letters: &dyn Letters, picture: &[u32], width: i32) {
        let again = mem::take(&mut self.again);
        if again == Again::Nothing {
            return;
        }
        let Face { layout, theme, bar, .. } = &self.face;
        let look = self.face.look();
        // An icon of the window's own is in the place of the one that windows
        // without have, which would show around it.
        let theme = &match bar.icon {
            Some(_) => Theme { icon: [NOTHING; 3], ..*theme },
            None => *theme,
        };
        let strip = |rect: Rect| {
            let beneath = theme.pane.map(|pane| {
                let band = backdrop::band(rect, pane.blur);
                let place = band.moved(self.corner.0, self.corner.1);
                let seen = seen(picture, width, place, theme.ground);
                let which = usize::from(!look.active);
                Beneath::of(band, &seen, pane.blur, pane.saturate[which], pane.brighten[which])
            });
            Part::of(rect, |canvas| {
                match &beneath {
                    Some(beneath) => {
                        draw::frame_over(theme, letters, layout, &look, beneath, canvas);
                    }
                    None => draw::frame(theme, letters, layout, &look, canvas),
                }
                if let Some(icon) = &bar.icon {
                    canvas.picture(layout.icon, icon);
                }
            })
        };
        let rects = layout.strips();
        if again == Again::Bar && self.strips.len() == rects.len() {
            for (part, rect) in self.strips.iter_mut().zip(rects).take(1) {
                *part = strip(rect);
            }
            return;
        }
        self.strips = rects.into_iter().map(strip).collect();
        if again == Again::All {
            let around = |rect| Part::of(rect, |canvas| draw::halo(theme, layout, &look, canvas));
            self.halo = layout.halo().into_iter().map(around).collect();
        }
    }

    /// Lays the window over the picture within `composed`: what the app
    /// draws, the veil a dialog has over it, and the frame.
    pub(super) fn lay(
        &self,
        server: &Server,
        content: &Content,
        (picture, width): (&mut [u32], i32),
        composed: &Region,
    ) {
        let (x, y) = self.corner;
        let inside = self.face.layout.content.moved(x, y);
        let at = self.surface();
        let app = Layer {
            rect: content.all().moved(at.0, at.1),
            pixels: &content.pixels,
            stride: stride_of(content.size.0),
        };
        app.over((picture, width), composed, &inside);
        let veil = self.veiled.then(|| self.veil(server));
        for Part { rect, pixels } in veil.iter().chain(&self.strips).chain(&self.halo) {
            let rect = rect.moved(x, y);
            let layer = Layer { rect, pixels, stride: rect.w as usize * PIXEL };
            layer.over((picture, width), composed, &rect);
        }
    }

    /// What lies over the content of a window whose dialog is to be answered
    /// first.
    fn veil(&self, server: &Server) -> Part {
        let rect = self.face.layout.content;
        let hatched = server.dressing.scheme == Scheme::HighContrast;
        Part::of(rect, |canvas| {
            if hatched {
                veil::hatch(canvas, rect, server.zoom());
            } else {
                canvas.fill(rect, Colour::BLACK.covering(veil::COVER));
            }
        })
    }
}

/// The pixels of `place` in the picture, a row after another: `ground`
/// where it lies outside.
fn seen(picture: &[u32], width: i32, place: Rect, ground: Colour) -> Vec<u32> {
    let height = picture.len() as i32 / width.max(1);
    let ground = u32::from_be_bytes([u8::MAX, ground.red, ground.green, ground.blue]);
    let mut seen = vec![ground; place.w as usize * place.h as usize];
    let inside = place.shared(&Rect::new(0, 0, width, height));
    if inside.is_empty() {
        return seen;
    }
    let left = (inside.x - place.x) as usize;
    let length = inside.w as usize;
    for y in inside.y..inside.bottom() {
        let to = (y - place.y) as usize * place.w as usize + left;
        let from = y as usize * width as usize + inside.x as usize;
        seen[to..to + length].copy_from_slice(&picture[from..from + length]);
    }
    seen
}
