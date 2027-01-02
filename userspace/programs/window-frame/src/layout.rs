// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the parts of a frame are, and which part a point is in.
//!
//! A [`Layout`] is reckoned from the size of a window's own surface,
//! the shape of the window and whose the title bar is. The frame's box
//! has its top left corner at (0, 0); the surface lies in it, and what
//! is drawn outside it, a line and a shadow, is at negative places and
//! past the box's size.
//!
//! The title bar is windowd's whole ([`Bar::Full`]), with the surface
//! under it, or shared with the window's program ([`Bar::Shared`],
//! ADR 0720): then the surface reaches to the top of the box, and its
//! rows in the bar show only in the region the program draws, which is
//! cut so that the icon, the buttons and a strip to move the window by
//! stay windowd's.

use crate::canvas::Rect;
use crate::tabs::{Laid, Row, TabPart};
use crate::theme::Theme;
use crate::zoom::Zoom;

/// How a window lies on its screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// With a frame all round, where the person put it.
    Normal,
    /// Over the whole of its screen, with a title bar alone.
    Maximized,
    /// Over the whole of its screen, with no frame at all: full screen.
    Full,
    /// With no frame at all, fastened to the window it is a dialog of
    /// and moved with it: a modal dialog.
    Attached,
    /// In a place of another program's window, and moved with it: with a
    /// title bar and a thin line around it, which both stay windowd's, and
    /// no edge to resize it by.
    Pane,
}

impl Shape {
    /// Whether a window of this shape has a frame of windowd's: one
    /// that is neither full screen nor attached does.
    pub const fn framed(self) -> bool {
        matches!(self, Shape::Normal | Shape::Maximized | Shape::Pane)
    }
}

/// Whose the title bar is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    /// windowd's.
    Full,
    /// windowd's, with a region the window's program draws.
    Shared,
}

/// A button of the title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Takes the window off the screen, into the list.
    Minimize,
    /// Fills the screen with the window, or puts it back. On a window in a
    /// place of another's ([`Shape::Pane`]) it gives the window a frame of
    /// its own.
    Maximize,
    /// Asks the window's program to close it.
    Close,
}

impl Button {
    /// The three, from left to right.
    pub const ALL: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];
}

/// An edge or a corner of a frame, which a window is resized by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The top edge.
    Top,
    /// The bottom edge.
    Bottom,
    /// The left edge.
    Left,
    /// The right edge.
    Right,
    /// The top left corner.
    TopLeft,
    /// The top right corner.
    TopRight,
    /// The bottom left corner.
    BottomLeft,
    /// The bottom right corner.
    BottomRight,
}

impl Edge {
    /// Whether the window's left side moves with it.
    pub const fn left(self) -> bool {
        matches!(self, Edge::Left | Edge::TopLeft | Edge::BottomLeft)
    }

    /// Whether the window's right side moves with it.
    pub const fn right(self) -> bool {
        matches!(self, Edge::Right | Edge::TopRight | Edge::BottomRight)
    }

    /// Whether the window's top moves with it.
    pub const fn top(self) -> bool {
        matches!(self, Edge::Top | Edge::TopLeft | Edge::TopRight)
    }

    /// Whether the window's bottom moves with it.
    pub const fn bottom(self) -> bool {
        matches!(self, Edge::Bottom | Edge::BottomLeft | Edge::BottomRight)
    }
}

/// What of a window a point is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The title bar, where the window is moved by.
    Title,
    /// A part of its bar of tabs ([`Layout::with_tabs`]).
    Tab(TabPart),
    /// A button.
    Button(Button),
    /// An edge or a corner, or the room around it that takes hold of
    /// it.
    Edge(Edge),
    /// What the window's program draws and hears the pointer in.
    Content,
    /// The mark of the AI client that acts in the window, which is
    /// windowd's wherever it lies ([`crate::draw::mark_at`]).
    Mark,
    /// The pin of a window that is kept on top ([`Layout::pin`]).
    Pin,
    /// Nothing of the window.
    Outside,
}

/// How much frame there is on each side of a window's surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Margins {
    /// Left of it.
    pub left: i32,
    /// Above it.
    pub top: i32,
    /// Right of it.
    pub right: i32,
    /// Below it.
    pub bottom: i32,
}

impl Margins {
    /// How wide the two lines around the content are, which are all that a
    /// window in a place of another's has at its sides.
    const fn lines(theme: &Theme) -> i32 {
        2 * theme.hairline
    }

    /// The frame around the surface of a window of `shape` whose title
    /// bar is `bar`.
    pub const fn of(theme: &Theme, shape: Shape, bar: Bar) -> Margins {
        let side = match shape {
            Shape::Normal => theme.border,
            Shape::Pane => Margins::lines(theme),
            Shape::Maximized | Shape::Full | Shape::Attached => 0,
        };
        let top = match (shape, bar) {
            (Shape::Full | Shape::Attached, _) | (_, Bar::Shared) => 0,
            (_, Bar::Full) => theme.bar,
        };
        Margins { left: side, top, right: side, bottom: side }
    }

    /// The size of the frame's box around a surface of `surface`.
    pub const fn around(&self, surface: (i32, i32)) -> (i32, i32) {
        (surface.0 + self.left + self.right, surface.1 + self.top + self.bottom)
    }

    /// The size of the surface in a frame whose box is `frame`.
    pub const fn within(&self, frame: (i32, i32)) -> (i32, i32) {
        (frame.0 - self.left - self.right, frame.1 - self.top - self.bottom)
    }
}

/// Where the parts of one frame are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The window's shape.
    pub shape: Shape,
    /// Whose the title bar is.
    pub bar: Bar,
    /// The frame's box, whose corner is (0, 0).
    pub frame: Rect,
    /// Where the window's surface lies.
    pub surface: Rect,
    /// The part of the surface below the title bar, all of which shows.
    pub content: Rect,
    /// The part of the title bar the window's program draws, if the
    /// bar is shared and the program named one.
    pub region: Option<Rect>,
    /// The rows of the content right below the title bar that the frame
    /// goes on under ([`Layout::extended`]), if there are any.
    pub glass: Option<Rect>,
    /// Where the icon is.
    pub icon: Rect,
    /// Where the title may be written.
    pub title: Rect,
    /// The tabs that are in the place of the icon and the title of a window
    /// that shares its frame.
    pub tabs: Option<Laid>,
    /// The buttons, in [`Button::ALL`]'s order.
    pub buttons: [Rect; 3],
    grab: i32,
    corner: i32,
    top_edge: i32,
    border: i32,
    radius: i32,
    shadow_rows: i32,
    /// How wide the widest line outside a frame is.
    edge: i32,
    /// How wide the theme's thinnest line is: the line under the
    /// title bar.
    hairline: i32,
    /// How far a frame of glass draws past its box, at the left, the
    /// top, the right and the bottom: its shadow and the light around
    /// it (ADR 0879). Nothing for any other frame.
    reach: [i32; 4],
}

impl Layout {
    /// How far the frame's own parts are drawn in from the box's sides
    /// in a window of `shape`: a maximized window has no frame at its
    /// sides for them to stand off from.
    const fn pulled_in(theme: &Theme, shape: Shape) -> i32 {
        match shape {
            Shape::Normal | Shape::Full | Shape::Attached => 0,
            Shape::Maximized => theme.border,
            Shape::Pane => theme.border - Margins::lines(theme),
        }
    }

    /// The columns of a shared title bar that stay windowd's, counted
    /// from the left and from the right edge of the window's surface:
    /// the icon's, and the buttons' with the strip to move the window
    /// by. They are the same for a maximized window as for another: its
    /// surface reaches as much further out as the frame's parts are
    /// pulled in.
    pub fn insets(theme: &Theme) -> (i32, i32) {
        let buttons: i32 = theme.button_widths.iter().sum();
        let left = theme.icon_at.0 + theme.icon_side + theme.title_gap - theme.border;
        let right =
            theme.buttons_right + buttons + theme.title_gap + theme.drag_strip - theme.border;
        (left, right)
    }

    /// The least width and height of the surface of a window whose
    /// title bar is `bar`: what leaves the icon and the buttons room in
    /// the title bar, and a row of content below it.
    pub fn least(theme: &Theme, bar: Bar) -> (i32, i32) {
        let buttons: i32 = theme.button_widths.iter().sum();
        let parts =
            theme.icon_at.0 + theme.icon_side + theme.title_gap + buttons + theme.buttons_right;
        let rows = match bar {
            Bar::Full => 1,
            Bar::Shared => theme.bar + 1,
        };
        (parts - 2 * theme.border, rows)
    }

    /// The layout of a window of `shape`, full screen or attached,
    /// whose surface is `surface` wide and high: the surface is the
    /// whole of it, and of a frame there is nothing.
    fn bare(shape: Shape, surface: (i32, i32), bar: Bar) -> Layout {
        let all = Rect::new(0, 0, surface.0, surface.1);
        Layout {
            shape,
            bar,
            frame: all,
            surface: all,
            content: all,
            region: None,
            glass: None,
            icon: Rect::default(),
            title: Rect::default(),
            tabs: None,
            buttons: [Rect::default(); 3],
            grab: 0,
            corner: 0,
            top_edge: 0,
            border: 0,
            radius: 0,
            shadow_rows: 0,
            edge: 0,
            hairline: 0,
            reach: [0; 4],
        }
    }

    /// The layout of the frame of a window of `shape` whose surface is
    /// `surface` wide and high. `region` is what the window's program
    /// asked to draw of a shared title bar, from the surface's corner.
    pub fn of(
        theme: &Theme,
        surface: (i32, i32),
        shape: Shape,
        bar: Bar,
        region: Option<Rect>,
    ) -> Layout {
        if !shape.framed() {
            return Layout::bare(shape, surface, bar);
        }
        let margins = Margins::of(theme, shape, bar);
        let (width, height) = margins.around(surface);
        let surface = Rect::new(margins.left, margins.top, surface.0, surface.1);
        let content = match bar {
            Bar::Full => surface,
            Bar::Shared => {
                Rect::new(surface.x, theme.bar, surface.w, (surface.h - theme.bar).max(0))
            }
        };
        let pulled = Layout::pulled_in(theme, shape);
        let mut buttons = [Rect::default(); 3];
        let mut right = width - (theme.buttons_right - pulled);
        for (at, button) in buttons.iter_mut().enumerate().rev() {
            // A window in a place of another's goes with that one: it has
            // nothing to minimize it by.
            let hidden = shape == Shape::Pane && at == Button::Minimize as usize;
            let button_width = if hidden { 0 } else { theme.button_widths[at] };
            right -= button_width;
            *button = Rect::new(right, 0, button_width, theme.button_height);
        }
        let icon =
            Rect::new(theme.icon_at.0 - pulled, theme.icon_at.1, theme.icon_side, theme.icon_side);
        let title_from = icon.right() + theme.title_gap;
        let title_to = buttons[0].x - theme.title_gap;
        let title_rows = theme.bar - theme.hairline;
        let title = Rect::new(title_from, 0, (title_to - title_from).max(0), title_rows);
        let region = match (bar, region) {
            (Bar::Shared, Some(asked)) => {
                let (left, right) = Layout::insets(theme);
                let allowed = Rect::new(
                    surface.x + left,
                    theme.hairline,
                    (surface.w - left - right).max(0),
                    title_rows,
                );
                let cut = asked.moved(surface.x, surface.y).shared(&allowed);
                (!cut.is_empty()).then_some(cut)
            }
            _ => None,
        };
        Layout {
            shape,
            bar,
            frame: Rect::new(0, 0, width, height),
            surface,
            content,
            region,
            glass: None,
            icon,
            title,
            tabs: None,
            buttons,
            grab: theme.grab,
            corner: theme.corner,
            top_edge: theme.top_edge,
            border: theme.border,
            radius: theme.radius,
            // A frame of glass has its shadow and the line outside
            // its box among what it draws around the box.
            shadow_rows: match theme.pane {
                Some(_) => 0,
                None => theme.active.shadow_rows.max(theme.inactive.shadow_rows),
            },
            edge: match theme.pane {
                Some(_) => 0,
                None => {
                    [theme.active, theme.inactive, theme.elevated.active, theme.elevated.inactive]
                        .map(|tone| tone.edge)
                        .into_iter()
                        .fold(theme.hairline, i32::max)
                }
            },
            hairline: theme.hairline,
            reach: match (&theme.pane, shape) {
                (Some(pane), Shape::Normal) => {
                    let lines = theme.tone(true, false).edge.max(theme.tone(false, false).edge);
                    pane.reach().map(|reach| reach.max(lines))
                }
                _ => [0; 4],
            },
        }
    }

    /// The layout with the frame going on under the first `rows` rows of
    /// the content, as the window's program asks for its header: what
    /// the program leaves see-through there shows the frame, and the line
    /// around the content is around the rows below ([`Layout::page`]).
    /// One row of the content stays below at the least, and a window
    /// with no frame has nothing that could go on.
    #[must_use]
    pub fn extended(self, rows: i32) -> Layout {
        let rows = rows.clamp(0, (self.content.h - 1).max(0));
        let glass = Rect { h: rows, ..self.content };
        Layout { glass: (self.shape.framed() && !glass.is_empty()).then_some(glass), ..self }
    }

    /// The layout with the tabs of `row` in the title bar, from where the
    /// icon is to the strip the window is moved by. Only a bar that is
    /// windowd's whole has room for them.
    #[must_use]
    pub fn with_tabs(self, theme: &Theme, row: Option<Row>) -> Layout {
        let row = row.filter(|_| self.shape.framed() && self.bar == Bar::Full);
        let from = self.icon.x;
        let to = (self.title.right() - theme.drag_strip).max(from);
        let room = Rect::new(from, 0, to - from, self.title.h);
        Layout { tabs: row.map(|row| Laid::of(theme, row, room)), ..self }
    }

    /// The layout with the tabs of `points`, the same frame's layout in
    /// points, at the same places in the pixels of a screen at `zoom`.
    #[must_use]
    pub fn with_tabs_of(self, points: &Layout, zoom: Zoom) -> Layout {
        Layout { tabs: points.tabs.map(|laid| laid.zoomed(zoom)), ..self }
    }

    /// The content below the rows the frame goes on under: what the
    /// frame's line is around.
    pub fn page(&self) -> Rect {
        let rows = self.glass.map_or(0, |glass| glass.h);
        Rect { y: self.content.y + rows, h: self.content.h - rows, ..self.content }
    }

    /// The parts of the window's surface that lie over the frame itself:
    /// the region of a shared title bar, and the rows the frame goes on
    /// under.
    pub fn over_frame(&self) -> impl Iterator<Item = Rect> {
        [self.region, self.glass].into_iter().flatten()
    }

    /// The rectangle of `button`.
    pub fn button(&self, button: Button) -> Rect {
        self.buttons[button as usize]
    }

    /// Where the pin of a window that is kept on top shows: left of the
    /// buttons, on the part of the title bar that is windowd's of a shared
    /// one too. A window with no frame has none.
    pub fn pin(&self) -> Option<Rect> {
        let (side, first) = (self.icon.w, self.buttons[0]);
        let x = first.x - side - side / 2;
        (self.shape.framed() && x > self.icon.right())
            .then(|| Rect::new(x, (self.bar_rows() - side) / 2, side, side))
    }

    /// The layout for a window that is kept on top: its title ends before
    /// the pin.
    #[must_use]
    pub fn pinned(mut self) -> Layout {
        if let Some(pin) = self.pin() {
            self.title.w = (pin.x - self.icon.w / 4 - self.title.x).clamp(0, self.title.w);
        }
        self
    }

    /// The rows of the frame that are the title bar: none of a window
    /// with no frame.
    pub fn bar_rows(&self) -> i32 {
        if self.shape.framed() { self.title.h + self.hairline } else { 0 }
    }

    /// The rectangles the frame is drawn in, which together hold every
    /// pixel of it and leave out the middle of the window: the strip
    /// with the title bar, and for a window that is not maximized the
    /// two sides and the bottom with its corners and the shadow. A
    /// window with no frame has none.
    pub fn strips(&self) -> Vec<Rect> {
        let (width, height, bar) = (self.frame.w, self.frame.h, self.bar_rows());
        match self.shape {
            Shape::Normal => {}
            Shape::Maximized => return vec![Rect::new(0, 0, width, bar)],
            Shape::Pane => {
                let (line, below) = (self.content.x, self.content.bottom());
                let strips = [
                    Rect::new(0, 0, width, bar),
                    Rect::new(0, bar, line, below - bar),
                    Rect::new(width - line, bar, line, below - bar),
                    Rect::new(0, below, width, height - below),
                ];
                return strips.into_iter().filter(|strip| !strip.is_empty()).collect();
            }
            Shape::Full | Shape::Attached => return Vec::new(),
        }
        // The line outside the box is `edge` wide.
        let edge = self.edge;
        let bottom_from = (height - self.radius).max(bar);
        let side = self.border + edge;
        let strips = [
            Rect::new(-edge, -edge, width + 2 * edge, bar + edge),
            Rect::new(-edge, bar, side, bottom_from - bar),
            Rect::new(width - self.border, bar, side, bottom_from - bar),
            Rect::new(
                -edge,
                bottom_from,
                width + 2 * edge,
                height + edge + self.shadow_rows - bottom_from,
            ),
        ];
        strips.into_iter().filter(|strip| !strip.is_empty()).collect()
    }

    /// The rectangles around the box of a frame of glass that it
    /// draws its shadow and the light around it in ([`crate::draw::halo`]):
    /// above the box, below it, and at its two sides. No other frame
    /// has any.
    pub fn halo(&self) -> Vec<Rect> {
        let [left, top, right, bottom] = self.reach;
        let (width, height) = (self.frame.w, self.frame.h);
        let around = [
            Rect::new(-left, -top, width + left + right, top),
            Rect::new(-left, height, width + left + right, bottom),
            Rect::new(-left, 0, left, height),
            Rect::new(width, 0, right, height),
        ];
        around.into_iter().filter(|part| !part.is_empty()).collect()
    }

    /// The rectangle around everything the frame draws and the window's
    /// surface.
    pub fn bounds(&self) -> Rect {
        match self.shape {
            Shape::Maximized | Shape::Full | Shape::Attached | Shape::Pane => self.frame,
            Shape::Normal => {
                let edge = self.edge;
                let [left, top, right, bottom] = self.reach;
                Rect::new(
                    -edge - left,
                    -edge - top,
                    self.frame.w + 2 * edge + left + right,
                    self.frame.h + 2 * edge + self.shadow_rows + top + bottom,
                )
            }
        }
    }

    /// Which part of the window the point (`x`, `y`) is in.
    pub fn part_at(&self, x: i32, y: i32) -> Part {
        let inside = self.frame.contains(x, y);
        if !self.shape.framed() {
            return if inside { Part::Content } else { Part::Outside };
        }
        if inside
            && let Some(button) = Button::ALL.into_iter().find(|b| self.button(*b).contains(x, y))
        {
            return Part::Button(button);
        }
        if self.shape == Shape::Normal
            && self.frame.grown(self.grab).contains(x, y)
            && let Some(edge) = self.edge_at(x, y)
        {
            return Part::Edge(edge);
        }
        if !inside {
            return Part::Outside;
        }
        if self.region.is_some_and(|region| region.contains(x, y)) || self.content.contains(x, y) {
            return Part::Content;
        }
        if let Some(part) = self.tabs.and_then(|tabs| tabs.part_at(x, y)) {
            return Part::Tab(part);
        }
        Part::Title
    }

    /// As [`Layout::part_at_marked`], in the frame of a window that is kept
    /// on top if `kept`: the pin is there then.
    pub fn part_at_pinned(&self, x: i32, y: i32, mark: Option<Rect>, kept: bool) -> Part {
        let part = self.part_at_marked(x, y, mark);
        let on_pin = || self.pin().is_some_and(|pin| pin.contains(x, y));
        if kept && part == Part::Title && on_pin() { Part::Pin } else { part }
    }

    /// As [`Layout::part_at`], in a frame that shows a mark in `mark`
    /// ([`crate::draw::mark_at`]): a place of the mark is the mark's, and
    /// not the program's that draws under it.
    pub fn part_at_marked(&self, x: i32, y: i32, mark: Option<Rect>) -> Part {
        if mark.is_some_and(|mark| mark.contains(x, y)) {
            return Part::Mark;
        }
        self.part_at(x, y)
    }

    /// The edge or corner the point (`x`, `y`), which is in the frame
    /// or the room around it, takes hold of, if any.
    fn edge_at(&self, x: i32, y: i32) -> Option<Edge> {
        let (width, height) = (self.frame.w, self.frame.h);
        let (left, right) = (x < self.border, x >= width - self.border);
        let (top, bottom) = (y < self.top_edge, y >= height - self.border);
        let (near_left, near_right) = (x < self.corner, x >= width - self.corner);
        let (near_top, near_bottom) = (y < self.corner, y >= height - self.corner);
        let corner = |first: bool, second: bool, both: [Edge; 3]| {
            if first {
                both[0]
            } else if second {
                both[1]
            } else {
                both[2]
            }
        };
        if top {
            Some(corner(near_left, near_right, [Edge::TopLeft, Edge::TopRight, Edge::Top]))
        } else if bottom {
            Some(corner(near_left, near_right, [Edge::BottomLeft, Edge::BottomRight, Edge::Bottom]))
        } else if left {
            Some(corner(near_top, near_bottom, [Edge::TopLeft, Edge::BottomLeft, Edge::Left]))
        } else if right {
            Some(corner(near_top, near_bottom, [Edge::TopRight, Edge::BottomRight, Edge::Right]))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal(surface: (i32, i32)) -> Layout {
        Layout::of(&Theme::basic(), surface, Shape::Normal, Bar::Full, None)
    }

    #[test]
    fn a_full_screen_or_attached_window_is_its_surface_and_nothing_else() {
        let theme = Theme::basic();
        for (shape, bar) in [Shape::Full, Shape::Attached]
            .into_iter()
            .flat_map(|shape| [(shape, Bar::Full), (shape, Bar::Shared)])
        {
            let layout = Layout::of(&theme, (800, 600), shape, bar, None);
            let all = Rect::new(0, 0, 800, 600);
            assert_eq!((layout.frame, layout.surface, layout.content), (all, all, all));
            assert_eq!(layout.bar_rows(), 0);
            assert_eq!(layout.strips(), []);
            assert_eq!(layout.bounds(), all);
            assert_eq!(layout.part_at(0, 0), Part::Content);
            assert_eq!(layout.part_at(799, 2), Part::Content);
            assert_eq!(layout.part_at(-1, 0), Part::Outside);
            assert_eq!(layout.part_at(400, 600), Part::Outside);
            let margins = Margins::of(&theme, shape, bar);
            assert_eq!(margins.around((800, 600)), (800, 600));
        }
    }

    #[test]
    fn the_frame_is_five_round_the_content_and_thirty_six_above() {
        let layout = normal((320, 240));
        assert_eq!(layout.frame, Rect::new(0, 0, 330, 281));
        assert_eq!(layout.surface, Rect::new(5, 36, 320, 240));
        assert_eq!(layout.content, layout.surface);
        assert_eq!(layout.region, None);
        assert_eq!(layout.bar_rows(), 36);
    }

    #[test]
    fn the_least_content_leaves_the_icon_and_the_buttons_room() {
        let theme = Theme::basic();
        assert_eq!(Layout::least(&theme, Bar::Full), (152, 1));
        assert_eq!(Layout::least(&theme, Bar::Shared), (152, 37));
        let layout = Layout::of(&theme, (152, 1), Shape::Normal, Bar::Full, None);
        assert_eq!(layout.button(Button::Minimize).x, layout.icon.right() + theme.title_gap);
        assert_eq!(layout.title.w, 0);
    }

    #[test]
    fn the_buttons_end_seven_from_the_right_edge() {
        let layout = normal((320, 240));
        assert_eq!(layout.button(Button::Close), Rect::new(330 - 7 - 56, 0, 56, 22));
        assert_eq!(layout.button(Button::Maximize), Rect::new(330 - 7 - 56 - 31, 0, 31, 22));
        assert_eq!(layout.button(Button::Minimize), Rect::new(330 - 7 - 120, 0, 33, 22));
        assert_eq!(layout.icon, Rect::new(8, 8, 19, 19));
        assert_eq!(layout.title, Rect::new(35, 0, 330 - 7 - 120 - 8 - 35, 35));
    }

    #[test]
    fn a_maximized_window_has_the_title_bar_alone() {
        let theme = Theme::basic();
        let layout = Layout::of(&theme, (1024, 732), Shape::Maximized, Bar::Full, None);
        assert_eq!(layout.frame, Rect::new(0, 0, 1024, 768));
        assert_eq!(layout.surface, Rect::new(0, 36, 1024, 732));
        assert_eq!(layout.strips(), vec![Rect::new(0, 0, 1024, 36)]);
        assert_eq!(layout.bounds(), layout.frame);
        assert_eq!(layout.button(Button::Close).right(), 1024 - 2);
        assert_eq!(layout.icon.x, 3);
        // No edge takes hold of it, in it or around it.
        assert_eq!(layout.part_at(0, 100), Part::Content);
        assert_eq!(layout.part_at(-1, 100), Part::Outside);
        assert_eq!(layout.part_at(500, 0), Part::Title);
    }

    #[test]
    fn a_pane_has_a_title_bar_and_two_lines_and_nothing_to_resize_or_minimize_it_by() {
        let theme = Theme::basic();
        let margins = Margins::of(&theme, Shape::Pane, Bar::Full);
        let surface = margins.within((440, 260));
        assert_eq!(surface, (436, 222));
        let layout = Layout::of(&theme, surface, Shape::Pane, Bar::Full, None);
        assert_eq!(layout.frame, Rect::new(0, 0, 440, 260));
        assert_eq!(layout.content, Rect::new(2, 36, 436, 222));
        assert_eq!(layout.bounds(), layout.frame);
        assert_eq!(layout.halo(), vec![]);
        // Its strips hold all of its frame, each pixel once.
        let strips = layout.strips();
        for (x, y) in (0..260).flat_map(|y| (0..440).map(move |x| (x, y))) {
            let held = strips.iter().filter(|strip| strip.contains(x, y)).count();
            assert_eq!(held, usize::from(!layout.content.contains(x, y)), "({x}, {y})");
        }
        // The title goes up to the two buttons there are.
        assert!(layout.button(Button::Minimize).is_empty());
        let own = layout.button(Button::Maximize);
        assert_eq!(own.right(), layout.button(Button::Close).x);
        assert_eq!(layout.title.right(), own.x - theme.title_gap);
        for (x, y) in [(0, 0), (439, 259), (0, 130), (220, 259), (220, 0)] {
            assert!(!matches!(layout.part_at(x, y), Part::Edge(_)), "({x}, {y})");
        }
        assert_eq!(layout.part_at(-1, 130), Part::Outside);
        assert_eq!(layout.part_at(100, 10), Part::Title);
        assert_eq!(layout.part_at(own.x + 5, 5), Part::Button(Button::Maximize));
    }

    #[test]
    fn the_margins_turn_a_frame_into_its_surface_and_back() {
        let theme = Theme::basic();
        for shape in [Shape::Normal, Shape::Maximized, Shape::Pane] {
            for bar in [Bar::Full, Bar::Shared] {
                let margins = Margins::of(&theme, shape, bar);
                assert_eq!(margins.within(margins.around((640, 480))), (640, 480));
            }
        }
        let maximized = Margins::of(&theme, Shape::Maximized, Bar::Full);
        assert_eq!(maximized.within((1024, 768)), (1024, 732));
        let shared = Margins::of(&theme, Shape::Normal, Bar::Shared);
        assert_eq!(shared.around((320, 276)), (330, 281));
    }

    #[test]
    fn the_strips_hold_the_frame_and_leave_the_middle() {
        let layout = normal((320, 240));
        let strips = layout.strips();
        assert_eq!(
            strips,
            vec![
                Rect::new(-1, -1, 332, 37),
                Rect::new(-1, 36, 6, 237),
                Rect::new(325, 36, 6, 237),
                Rect::new(-1, 273, 332, 15),
            ]
        );
        let bounds = layout.bounds();
        assert_eq!(bounds, Rect::new(-1, -1, 332, 289));
        // No two overlap, and all are in the bounds.
        for (at, strip) in strips.iter().enumerate() {
            assert_eq!(strip.shared(&bounds), *strip);
            assert!(strips[at + 1..].iter().all(|other| strip.shared(other).is_empty()));
        }
        // Every pixel of the bounds outside the content's middle is in
        // one of them.
        let middle = Rect::new(5, 36, 320, 237);
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                let held = strips.iter().any(|strip| strip.contains(x, y));
                assert_eq!(held, !middle.contains(x, y), "({x}, {y})");
            }
        }
    }

    #[test]
    fn a_window_too_low_for_sides_has_none() {
        let layout = normal((200, 2));
        let strips = layout.strips();
        assert_eq!(strips.len(), 2);
        assert_eq!(strips[1].y, 36);
        assert_eq!(strips[1].bottom(), layout.bounds().bottom());
    }

    #[test]
    fn a_point_is_in_the_part_it_looks_to_be_in() {
        let layout = normal((320, 240));
        assert_eq!(layout.part_at(100, 20), Part::Title);
        assert_eq!(layout.part_at(100, 35), Part::Title);
        assert_eq!(layout.part_at(100, 36), Part::Content);
        assert_eq!(layout.part_at(5, 36), Part::Content);
        assert_eq!(layout.part_at(324, 275), Part::Content);
        assert_eq!(layout.part_at(300, 10), Part::Button(Button::Close));
        assert_eq!(layout.part_at(250, 21), Part::Button(Button::Maximize));
        assert_eq!(layout.part_at(203, 0), Part::Button(Button::Minimize));
        assert_eq!(layout.part_at(202, 10), Part::Title);
        assert_eq!(layout.part_at(250, 22), Part::Title);
    }

    #[test]
    fn the_edges_take_hold_in_the_frame_and_eight_outside_it() {
        let layout = normal((320, 240));
        assert_eq!(layout.part_at(100, 3), Part::Edge(Edge::Top));
        assert_eq!(layout.part_at(100, 4), Part::Title);
        assert_eq!(layout.part_at(100, -8), Part::Edge(Edge::Top));
        assert_eq!(layout.part_at(100, -9), Part::Outside);
        assert_eq!(layout.part_at(4, 100), Part::Edge(Edge::Left));
        assert_eq!(layout.part_at(-8, 100), Part::Edge(Edge::Left));
        assert_eq!(layout.part_at(-9, 100), Part::Outside);
        assert_eq!(layout.part_at(325, 100), Part::Edge(Edge::Right));
        assert_eq!(layout.part_at(337, 100), Part::Edge(Edge::Right));
        assert_eq!(layout.part_at(338, 100), Part::Outside);
        assert_eq!(layout.part_at(100, 276), Part::Edge(Edge::Bottom));
        assert_eq!(layout.part_at(100, 288), Part::Edge(Edge::Bottom));
        assert_eq!(layout.part_at(100, 289), Part::Outside);
        // A button is a button to its top row; above the frame, the
        // edge.
        assert_eq!(layout.part_at(300, 0), Part::Button(Button::Close));
        assert_eq!(layout.part_at(300, -1), Part::Edge(Edge::Top));
    }

    #[test]
    fn a_corner_reaches_twenty_along_each_edge() {
        let layout = normal((320, 240));
        assert_eq!(layout.part_at(19, 2), Part::Edge(Edge::TopLeft));
        assert_eq!(layout.part_at(20, 2), Part::Edge(Edge::Top));
        assert_eq!(layout.part_at(2, 19), Part::Edge(Edge::TopLeft));
        assert_eq!(layout.part_at(2, 20), Part::Edge(Edge::Left));
        assert_eq!(layout.part_at(-5, -5), Part::Edge(Edge::TopLeft));
        assert_eq!(layout.part_at(334, -5), Part::Edge(Edge::TopRight));
        assert_eq!(layout.part_at(-5, 285), Part::Edge(Edge::BottomLeft));
        assert_eq!(layout.part_at(334, 285), Part::Edge(Edge::BottomRight));
        assert_eq!(layout.part_at(310, 278), Part::Edge(Edge::BottomRight));
        assert_eq!(layout.part_at(309, 278), Part::Edge(Edge::Bottom));
        assert_eq!(layout.part_at(327, 261), Part::Edge(Edge::BottomRight));
        assert_eq!(layout.part_at(327, 260), Part::Edge(Edge::Right));
    }

    #[test]
    fn each_edge_moves_the_sides_it_names() {
        assert!(Edge::TopLeft.top() && Edge::TopLeft.left());
        assert!(!Edge::TopLeft.bottom() && !Edge::TopLeft.right());
        assert!(Edge::Right.right() && !Edge::Right.top() && !Edge::Right.bottom());
        assert!(Edge::BottomRight.bottom() && Edge::BottomRight.right());
        assert!(Edge::Bottom.bottom() && !Edge::Bottom.left() && !Edge::Bottom.right());
    }

    #[test]
    fn a_shared_bar_puts_the_surfaces_top_rows_in_the_bar() {
        let theme = Theme::basic();
        let layout = Layout::of(&theme, (600, 436), Shape::Normal, Bar::Shared, None);
        assert_eq!(layout.frame, Rect::new(0, 0, 610, 441));
        assert_eq!(layout.surface, Rect::new(5, 0, 600, 436));
        assert_eq!(layout.content, Rect::new(5, 36, 600, 400));
        // With no region the whole bar is windowd's.
        assert_eq!(layout.part_at(200, 20), Part::Title);
        assert_eq!(Layout::insets(&theme), (30, 226));
    }

    #[test]
    fn the_frame_goes_on_under_the_first_rows_of_the_content() {
        let theme = Theme::basic();
        for (bar, high) in [(Bar::Shared, 436), (Bar::Full, 400)] {
            let layout = Layout::of(&theme, (600, high), Shape::Normal, bar, None);
            assert_eq!((layout.glass, layout.page()), (None, layout.content));
            let header = layout.extended(34);
            assert_eq!(header.glass, Some(Rect::new(5, 36, 600, 34)));
            assert_eq!(header.page(), Rect::new(5, 70, 600, 366));
            // Nothing else of the window is elsewhere for it: the rows
            // are the program's as the rest of the content is.
            assert_eq!(Layout { glass: None, ..header }, layout);
            assert_eq!(header.part_at(200, 40), Part::Content);
            // A row of the content stays below, and less than none is
            // none.
            assert_eq!(layout.extended(10_000).page(), Rect::new(5, 435, 600, 1));
            assert_eq!((layout.extended(0), layout.extended(-1)), (layout, layout));
        }
        for bare in [Shape::Full, Shape::Attached] {
            let layout = Layout::of(&theme, (600, 400), bare, Bar::Full, None);
            assert_eq!(layout.extended(34), layout);
        }
    }

    #[test]
    fn a_region_is_cut_to_what_windowd_leaves_the_program() {
        let theme = Theme::basic();
        let shared = |region| Layout::of(&theme, (600, 436), Shape::Normal, Bar::Shared, region);
        // All of the bar asked for: the icon, the strip and the buttons
        // stay, and so does the frame's top line.
        let all = shared(Some(Rect::new(0, 0, 600, 36))).region.unwrap();
        assert_eq!(all, Rect::new(35, 1, 600 - 30 - 226, 35));
        assert_eq!(all.right(), 610 - 7 - 120 - 8 - 96);
        // A region inside what is allowed is as asked.
        let some = shared(Some(Rect::new(40, 6, 200, 30))).region.unwrap();
        assert_eq!(some, Rect::new(45, 6, 200, 30));
        // One below the bar, or of no size, is none.
        assert_eq!(shared(Some(Rect::new(40, 36, 200, 30))).region, None);
        assert_eq!(shared(Some(Rect::new(40, 6, 0, 30))).region, None);
        // The pointer is the program's in the region and windowd's
        // beside it.
        let layout = shared(Some(Rect::new(40, 6, 200, 30)));
        assert_eq!(layout.part_at(45, 6), Part::Content);
        assert_eq!(layout.part_at(244, 35), Part::Content);
        assert_eq!(layout.part_at(245, 20), Part::Title);
        assert_eq!(layout.part_at(45, 5), Part::Title);
        assert_eq!(layout.part_at(100, 2), Part::Edge(Edge::Top));
        // A bar that is windowd's whole has no region, whatever is
        // asked.
        let full = Layout::of(&theme, (600, 400), Shape::Normal, Bar::Full, Some(all));
        assert_eq!(full.region, None);
    }
}
