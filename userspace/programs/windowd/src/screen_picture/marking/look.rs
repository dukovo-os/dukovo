// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the marking looks: the screens as they stood when it began, dimmed
//! but for what is lit, a line around that, the handles and the size of a
//! part, the pixels at the pointer drawn large, and windowd's own bar on top
//! where desktopd draws none.
//!
//! The boxes are drawn once for each state and kept; the dimming and the
//! lines are rectangles of one color, so that a drag moves rectangles and
//! draws no letter but the size's. Everything is in the pixels of the
//! screen it shows on ([`Fit`]), and has the colors and corners of a card.

use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::CommitCounter;
use window_frame::letters::{Face, Letters, middle, words};
use window_frame::menu::draw_icon;
use window_frame::{Canvas, Colour, Rect, Theme, Zoom};

use super::{Bar, HANDLES, Marking, Pointed, Thing, Way, handle_at};
use crate::look::Dress;
use crate::picture::{Fit, Picture};
use crate::scene::{Onto, Piece, solid};
use crate::screen_picture::eyedropper::look::{Under, code, draw_large};

/// How much of a screen the dimming covers, of 255.
const DIM_COVER: u8 = 130;

/// How wide the line around what is lit is, the line outside that one, how
/// wide a part's round handles are and the line around each, in points.
const LINE: i32 = 2;
const EDGE: i32 = 1;
const HANDLE: i32 = 11;
const RIM: i32 = 2;

/// The side of a way's picture on the bar.
const ICON: i32 = 16;

/// Draws an empty box like a card's in `around`, whose edge is one line
/// outside it.
pub fn draw_box(theme: &Theme, around: Rect, canvas: &mut Canvas<'_>) {
    let (colors, line) = (&theme.consent, theme.hairline);
    let radius = theme.panel.radius;
    let (frame, frame_color) =
        if colors.contrast { (2 * line, colors.text) } else { (line, colors.control) };
    let corners = |radius: i32| [radius.max(0); 4];
    canvas.round(around.grown(line), corners(radius + line), |_| colors.border);
    canvas.round(around, corners(radius), |_| frame_color);
    canvas.round(around.grown(-frame), corners(radius - frame), |y| {
        let share = (y - around.y).clamp(0, around.h) * 255 / around.h.max(1);
        colors.pane.towards(colors.background, share as u8)
    });
}

/// The rooms in the bar and in a box of words, for `theme`: at the sides
/// of its words, above and below them, and between a way's name and how it
/// is done.
pub fn rooms(theme: &Theme) -> (i32, i32, i32) {
    (theme.panel.margin, 2 * theme.panel.padding, theme.panel.margin / 2)
}

/// How wide a way of the bar is, whose words are written in `face`.
fn width_of(theme: &Theme, letters: &dyn Letters, face: Face, way: Way) -> i32 {
    let (aside, _, between) = rooms(theme);
    let (name, how) = way.words();
    let how = if how.is_empty() { 0 } else { between + letters.width(face, how) };
    let icon = way.icon().map_or(0, |_| ICON * theme.hairline + between);
    2 * aside + icon + letters.width(face, name) + how
}

/// The bar on top of a screen of `width` pixels at `zoom`, in its middle.
/// Its ways take another row where one is too narrow for them, as on a
/// small screen with large letters.
pub fn bar(dress: &Dress, zoom: Zoom, width: i32, offers: &[Way]) -> Bar {
    let theme = dress.theme.zoomed(zoom);
    let face = theme.text.menu_face();
    let (padding, margin) = (theme.panel.padding, theme.banner.margin);
    let room = (width - 2 * margin - 2 * padding).max(1);
    let row = theme.panel.row;
    let (mut x, mut y, mut widest) = (0, 0, 0);
    let mut ways = Way::ALL.map(|way| {
        if !offers.contains(&way) {
            return Rect::default();
        }
        let wide = width_of(&theme, &*dress.letters, face, way).min(room);
        if x > 0 && x + wide > room {
            (x, y) = (0, y + row);
        }
        let rect = Rect::new(x, y, wide, row);
        x += wide;
        widest = widest.max(x);
        rect
    });
    let size = (widest + 2 * padding, y + row + 2 * padding);
    let around = Rect::new((width - size.0) / 2, margin, size.0, size.1);
    for way in &mut ways {
        *way = way.moved(around.x + padding, around.y + padding);
    }
    Bar { around, ways }
}

/// The picture of `bar` with `chosen` chosen, where it lies on its screen.
fn draw_bar(dress: &Dress, zoom: Zoom, bar: &Bar, chosen: Way) -> Picture {
    let theme = &dress.theme.zoomed(zoom);
    let (colors, letters, face) = (&theme.consent, &*dress.letters, theme.text.menu_face());
    let (aside, _, between) = rooms(theme);
    Picture::of(zoom, bar.around.grown(theme.hairline), |canvas| {
        draw_box(theme, bar.around, canvas);
        let offered = Way::ALL.into_iter().zip(bar.ways).filter(|(_, rect)| !rect.is_empty());
        for (way, rect) in offered {
            let (mut said, mut aided) = (colors.text, colors.muted);
            if way == chosen {
                // As the line of a menu that the keys are on.
                let (panel, radius) = (&theme.panel, theme.panel.row_radius);
                canvas.round(rect, [radius; 4], |_| panel.chosen_line);
                let inside = rect.grown(-theme.hairline);
                canvas.round(inside, [(radius - theme.hairline).max(0); 4], |_| panel.chosen);
                (said, aided) = (panel.chosen_words, panel.chosen_key);
            }
            let (name, how) = way.words();
            let y = middle(letters, face, rect.y, rect.h);
            let (mut x, end) = (rect.x + aside, rect.right() - aside);
            if let Some(icon) = way.icon() {
                let side = ICON * theme.hairline;
                let at = Rect::new(x, rect.y + (rect.h - side) / 2, side, side);
                draw_icon(canvas, theme, icon, at, false);
                x += side + between;
            }
            words(canvas, letters, (x, y), end - x, face, name, said, None);
            x += letters.width(face, name) + between;
            words(canvas, letters, (x, y), end - x, face, how, aided, None);
        }
    })
}

/// A box that says `said`, drawn for a screen at `zoom` where `place` puts
/// a box of its width and height.
pub fn said(
    dress: &Dress,
    zoom: Zoom,
    said: &str,
    place: impl FnOnce(&Theme, (i32, i32)) -> (i32, i32),
) -> Picture {
    let theme = &dress.theme.zoomed(zoom);
    let (letters, face) = (&*dress.letters, theme.text.menu_face());
    let (aside, above, _) = rooms(theme);
    let (width, rows) = (letters.width(face, said) + 2 * aside, letters.rows(face) + 2 * above);
    let (x, y) = place(theme, (width, rows));
    let around = Rect::new(x, y, width, rows);
    Picture::of(zoom, around.grown(theme.hairline), |canvas| {
        draw_box(theme, around, canvas);
        let at = (around.x + aside, around.y + above);
        letters.write(canvas, at, face, said, theme.consent.text);
    })
}

/// The box with a part's size, over its upper left corner, or inside it where
/// the screen of `size` ends there.
fn draw_size(dress: &Dress, zoom: Zoom, size: (i32, i32), part: Rect) -> Picture {
    said(dress, zoom, &format!("{} × {}", part.w, part.h), |theme, (width, rows)| {
        let gap = HANDLE * theme.hairline;
        let over = part.y - gap - rows;
        let y = if over >= 0 { over } else { part.y + gap };
        let x = if over >= 0 { part.x } else { part.x + gap };
        (x.clamp(0, (size.0 - width).max(0)), y.min(size.1 - rows).max(0))
    })
}

/// A handle, from its own corner.
fn draw_handle(dress: &Dress, zoom: Zoom) -> Picture {
    let theme = &dress.theme.zoomed(zoom);
    let (side, rim) = (HANDLE * theme.hairline, RIM * theme.hairline);
    let around = Rect::new(0, 0, side, side);
    Picture::of(zoom, around, |canvas| {
        canvas.clear();
        canvas.round(around, [side / 2; 4], |_| theme.consent.accent);
        canvas.round(around.grown(-rim), [side / 2 - rim; 4], |_| Colour::WHITE);
    })
}

/// The pixels at the pointer of `marking` large, with the place on the screen
/// and the color, which `C` copies.
pub(super) fn draw_pointed(
    dress: &Dress,
    marking: &Marking,
    stills: &[Picture],
) -> Option<Picture> {
    let (on, at, copied) = marking.pointed();
    let (screen, still) = (&marking.screens()[on], stills.get(on)?);
    let color = color_of(still, at)?;
    let place = format!("{}, {}", at.0, at.1);
    let under = Under {
        first: &place,
        second: &code(color),
        aside: if copied { "  copied" } else { "  C copies" },
        // No digit or letter of a code is wider than D.
        longest: "#DDDDDD  C copies",
    };
    Some(draw_large(dress, (screen.zoom, screen.size), still, at, &under))
}

/// The red, green and blue of the pixel (`x`, `y`) of `still`.
pub fn color_of(still: &Picture, (x, y): (i32, i32)) -> Option<[u8; 3]> {
    let pixel = still.part(Rect::new(x, y, 1, 1));
    let [blue, green, red, _] = pixel[..] else { return None };
    Some([red, green, blue])
}

/// What the renderer knows the marking's rectangles by, and its boxes as
/// they were drawn last.
#[derive(Debug)]
pub struct Drawn {
    dims: [Id; 4],
    lines: [Id; 8],
    /// The handles of a part, and the zoom they are drawn for.
    handles: Option<(Zoom, [Picture; HANDLES.len()])>,
    /// The bar, on which screen it is and what is chosen on it.
    bar: Option<((usize, Way), Picture)>,
    /// The size, and the part it is of.
    size: Option<((usize, Rect), Picture)>,
    /// The pixels at the pointer, and which they are.
    pointed: Option<(Pointed, Picture)>,
}

impl Default for Drawn {
    fn default() -> Drawn {
        let ids = |_| Id::new();
        Drawn {
            dims: core::array::from_fn(ids),
            lines: core::array::from_fn(ids),
            handles: None,
            bar: None,
            size: None,
            pointed: None,
        }
    }
}

/// The four rectangles of `all` around `lit`, which is in it.
fn around(all: Rect, lit: Rect) -> [Rect; 4] {
    [
        Rect::new(all.x, all.y, all.w, lit.y - all.y),
        Rect::new(all.x, lit.bottom(), all.w, all.bottom() - lit.bottom()),
        Rect::new(all.x, lit.y, lit.x - all.x, lit.h),
        Rect::new(lit.right(), lit.y, all.right() - lit.right(), lit.h),
    ]
}

impl Drawn {
    /// Draws the boxes `marking` on the pictures `stills` has that are not
    /// drawn yet.
    pub fn settle(&mut self, dress: &Dress, marking: &Marking, stills: &[Picture]) {
        let bar = (marking.on(), marking.way());
        if !marking.has_own_bar() {
            self.bar = None;
        } else if self.bar.as_ref().is_none_or(|(was, _)| *was != bar) {
            let screen = &marking.screens()[bar.0];
            self.bar = Some((bar, draw_bar(dress, screen.zoom, &screen.bar, bar.1)));
        }
        let pointed = marking.pointed();
        if !marking.shows_pixels() {
            self.pointed = None;
        } else if self.pointed.as_ref().is_none_or(|(was, _)| *was != pointed) {
            self.pointed = draw_pointed(dress, marking, stills).map(|large| (pointed, large));
        }
        let Some(Thing::Part(on, part)) = marking.lit() else {
            self.size = None;
            return;
        };
        if self.size.as_ref().is_none_or(|(was, _)| *was != (on, part)) {
            let screen = &marking.screens()[on];
            self.size = Some(((on, part), draw_size(dress, screen.zoom, screen.size, part)));
        }
        let zoom = marking.screens()[on].zoom;
        if self.handles.as_ref().is_none_or(|(was, _)| *was != zoom) {
            self.handles = Some((zoom, core::array::from_fn(|_| draw_handle(dress, zoom))));
        }
    }

    /// Adds to `pieces` what the screen at place `at` of the marking's
    /// shows, from the front to the back: the pixels at the pointer, a part's
    /// size, windowd's own bar, a part's handles, the line around what is lit,
    /// the dimming, the `pointer` if the picture has it, the window that is lit
    /// though something covers it as `raised` has it, and `still`, the screen's
    /// picture.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub fn pieces(
        &self,
        renderer: &mut PixmanRenderer,
        (marking, at): (&Marking, usize),
        (still, raised, pointer): (&Picture, Option<&Picture>, Option<&Picture>),
        (theme, onto): (&Theme, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let screen = &marking.screens()[at];
        let corner = onto.place(screen.area.loc);
        let bar = self.bar.iter().filter(|((on, _), _)| *on == at).map(|(_, bar)| bar);
        let size = self.size.iter().filter(|((on, _), _)| *on == at).map(|(_, size)| size);
        let pointed = self.pointed.iter().filter(|((on, ..), _)| *on == at).map(|(_, large)| large);
        for own in pointed.chain(size).chain(bar) {
            pieces.push(Piece::Own(own.laid(renderer, corner, onto.zoom())?));
        }
        let fit = Fit::new(corner, screen.zoom, onto.zoom());
        if let (Some(Thing::Part(on, part)), Some((_, handles))) = (marking.lit(), &self.handles)
            && on == at
        {
            for (handle, drawn) in HANDLES.into_iter().zip(handles) {
                let (x, y) = handle_at(part, handle);
                let Rect { w, h, .. } = drawn.rect();
                let lies = fit.rect(Rect::new(x - w / 2, y - h / 2, w, h));
                pieces.push(Piece::Own(drawn.laid(renderer, lies.loc, onto.zoom())?));
            }
        }
        let theme = &theme.zoomed(screen.zoom);
        self.lit((marking, raised.is_some()), at, theme, |id, rect, color| {
            pieces.push(Piece::Solid(SolidColorRenderElement::new(
                id.clone(),
                fit.rect(rect),
                CommitCounter::default(),
                solid(color),
                Kind::Unspecified,
            )));
        });
        if let Some(pointer) = pointer {
            pieces.push(Piece::Own(pointer.laid(renderer, corner, onto.zoom())?));
        }
        if let (Some(raised), Some(Thing::Window(window))) = (raised, marking.lit()) {
            let lies = fit.rect(screen.pixels_of(marking.windows()[window].frame));
            pieces.push(Piece::Own(raised.laid(renderer, lies.loc, onto.zoom())?));
        }
        pieces.push(Piece::Own(still.laid(renderer, corner, onto.zoom())?));
        Ok(())
    }

    /// Gives `put` each rectangle of one color that the screen at place
    /// `at` has over its picture. Of a window that something covers a part
    /// of the edge is lit alone, unless it is raised over that: what covers it
    /// is not in its picture.
    fn lit(
        &self,
        (marking, is_raised): (&Marking, bool),
        at: usize,
        theme: &Theme,
        mut put: impl FnMut(&Id, Rect, Colour),
    ) {
        let screen = &marking.screens()[at];
        let (whole, unit) = (screen.whole(), theme.hairline);
        let (lit, line_around) = match marking.lit() {
            Some(Thing::Part(on, part)) if on == at => (part, Some(part)),
            Some(Thing::Screen(on)) if on == at => {
                (whole, Some(whole.grown(-(LINE + EDGE) * unit)))
            }
            Some(Thing::Window(window)) => {
                let window = &marking.windows()[window];
                let frame = screen.pixels_of(window.frame);
                let hidden = window.covered && !is_raised;
                let lit = if hidden { Rect::default() } else { frame.shared(&whole) };
                (lit, Some(frame))
            }
            _ => (Rect::default(), None),
        };
        let mut show = |id: &Id, rect: Rect, color: Colour| {
            let rect = rect.shared(&whole);
            if !rect.is_empty() {
                put(id, rect, color);
            }
        };
        if let Some(line_around) = line_around {
            let line = line_around.grown(LINE * unit);
            let lines = around(line, line_around).map(|side| (side, theme.consent.accent));
            let edges = around(line.grown(EDGE * unit), line);
            let edges = edges.map(|side| (side, theme.consent.background));
            for (id, (side, color)) in self.lines.iter().zip(lines.into_iter().chain(edges)) {
                show(id, side, color);
            }
        }
        let dim = Colour::BLACK.covering(DIM_COVER);
        for (id, dark) in self.dims.iter().zip(around(whole, lit)) {
            show(id, dark, dim);
        }
    }
}
