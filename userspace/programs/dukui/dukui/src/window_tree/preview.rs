// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The preview of a drag (section 16.4 of the design): the dragged rows
//! or element drawn at the pointer, at 80 percent opacity, flat over the
//! window's content, or the picture the app makes of them, which is small
//! and hides little, as it is. How many are in hand stands at the
//! picture's corner; under it is the caption, what a drop here does; and a
//! ring beside it fills while the drag rests on what then opens.
//!
//! The preview is a window tree of its own, laid out in the size of what
//! is dragged, so its rows look as they do in their list, or at the size
//! it takes for an element an app's `.drag_preview` makes. A layered
//! window draws it, with the drop highlight, in a layer over every
//! scroll and element layer, which a move of the pointer makes again
//! without damaging the window's scene; a flat one paints it into its
//! scene after its content. Either way it is under the surfaces the
//! window's popups are drawn on, so a menu opened during the drag stays
//! above it.
//!
//! Over another program's windows the window server draws the picture, from
//! the pixels made here ([`WindowTree::drag_picture`]). It draws the picture
//! of a drag that another program started over this one's too: only the
//! caption and the ring are the window's then, beside the place where the
//! picture lies ([`WindowTree::set_drag_beside`]).

use std::f64::consts::TAU;
use std::rc::Rc;

use dukui_platform::DragPicture;
use dukui_render::geometry::{Circle, Path, Point, Rect, Size, Transform, Vector};
use dukui_render::scene::Scene;
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_render::tiles::{Order, Pixels, Renderer};
use dukui_tokens::Token;

use super::env::{Direction, Inherited};
use super::pass::{self, Pass};
use super::{WindowTree, paint};
use crate::drag::caption;
use crate::element::Node;
use crate::render::{FrameWorkers, Painter};
use crate::widget::Constraints;

/// How opaque the preview is where it shows the rows themselves.
const OPACITY: f32 = 0.8;

/// How far the count reaches past the picture's end and over its top.
const PAST_CORNER: Point = Point::new(6.0, 7.0);

/// How far the caption starts past the pointer.
const CAPTION_PAST: f64 = 12.0;

/// The room between the picture and the caption.
const CAPTION_UNDER: f64 = 6.0;

/// How far below its tip the pointer's shape reaches.
const POINTER_REACH: f64 = 20.0;

/// The radius of the ring that fills, along the middle of its line.
const RING: f64 = 10.0;

/// How wide the ring's line is.
const RING_LINE: f64 = 3.0;

/// How far the ring's middle is past the end of the picture, or past
/// [`RING_NEAR`] from the pointer where the picture ends farther away.
const RING_PAST: f64 = 34.0;

/// How far from the pointer the picture is taken to end at most, so a row
/// as wide as the window keeps its ring where the person looks.
const RING_NEAR: f64 = 62.0;

/// How far from the pointer the picture reaches at most that other programs'
/// windows show, so a row as wide as the screen has a small one.
const PICTURE_REACH: f64 = 480.0;

/// A preview under way.
pub(super) struct Preview {
    /// The picture, unless the window server draws it.
    tree: Option<WindowTree>,
    size: Size,
    /// Where its corner is, in the window.
    at: Point,
    /// Where the pointer is from its corner.
    grab: Point,
    /// How many things are in hand, where the picture does not say so
    /// itself: it is one the app made, drawn as it is.
    count: Option<Beside>,
    /// Whether the app made the picture.
    made: bool,
    /// What a drop here does, in the words it was made of.
    caption: Option<(Caption, Beside)>,
    /// How full the ring is, from 0 to 1, while the drag rests.
    ring: Option<f64>,
}

/// What is laid out by itself beside the picture.
struct Beside {
    tree: WindowTree,
    size: Size,
}

/// The words under what is dragged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Caption {
    /// What a drop here does, as "Move to Receipts".
    pub(crate) does: String,
    /// The name of where it goes, which is drawn heavier in the words.
    pub(crate) target: Option<String>,
    /// The key that has it do another thing.
    pub(crate) hint: Option<String>,
}

impl Preview {
    /// Where the picture is, in the window.
    fn picture(&self) -> Rect {
        Rect::new(self.at, self.size)
    }

    fn pointer(&self) -> Point {
        Point::new(self.at.x + self.grab.x, self.at.y + self.grab.y)
    }

    /// Where `count` goes, at the end of the picture's top.
    fn count_place(&self, count: &Beside, reads: Direction) -> Rect {
        let picture = self.picture();
        let x = match reads {
            Direction::LeftToRight => picture.right() + PAST_CORNER.x - count.size.width,
            Direction::RightToLeft => picture.left() - PAST_CORNER.x,
        };
        Rect::new(Point::new(x, picture.top() - PAST_CORNER.y), count.size)
    }

    /// Draws the picture into `painter`, with how many are in hand.
    fn paint(&self, reads: Direction, painter: &mut Painter<'_>) {
        if let Some(tree) = &self.tree {
            let opacity = if self.made { 1.0 } else { OPACITY };
            painter.opacity(opacity, |painter| tree.paint_at(self.at, painter));
        }
        if let Some(count) = &self.count {
            count.tree.paint_at(self.count_place(count, reads).origin, painter);
        }
    }
}

/// Where in a window of the size `window` the caption goes, `size` large:
/// from a little past `pointer` on, under `picture` and the pointer's
/// shape, or over them where the window ends below.
fn caption_place(
    window: Size,
    (picture, pointer): (Rect, Point),
    size: Size,
    reads: Direction,
) -> Point {
    let start = match reads {
        Direction::LeftToRight => pointer.x + CAPTION_PAST,
        Direction::RightToLeft => pointer.x - CAPTION_PAST - size.width,
    };
    let under = picture.bottom().max(pointer.y + POINTER_REACH) + CAPTION_UNDER;
    let top = if under + size.height <= window.height {
        under
    } else {
        picture.top().min(pointer.y) - CAPTION_UNDER - size.height
    };
    Point::new(start.clamp(0.0, (window.width - size.width).max(0.0)).round(), top.max(0.0).round())
}

/// Where in a window `window` wide the middle of the ring is: past the end
/// of `picture`, a little over its top, or before its start where the
/// window ends.
fn ring_place(window: f64, (picture, pointer): (Rect, Point), reads: Direction) -> Point {
    let right = picture.right().min(pointer.x + RING_NEAR) + RING_PAST;
    let left = picture.left().max(pointer.x - RING_NEAR) - RING_PAST;
    let reach = RING + RING_LINE;
    let x = match reads {
        Direction::LeftToRight if right + reach > window && left >= reach => left,
        Direction::RightToLeft if left >= reach || right + reach > window => left,
        _ => right,
    };
    Point::new(x, (picture.top() - PAST_CORNER.y - 2.0).max(reach))
}

/// The part `full`, from 0 to 1, of a circle of `radius` around `center`,
/// from its top the way a clock runs.
pub(super) fn arc(center: Point, radius: f64, full: f64) -> Path {
    let angle = full.clamp(0.0, 0.9999) * TAU;
    let mut path = Path::new();
    path.move_to(Point::new(center.x, center.y - radius));
    path.arc_to(
        Vector::new(radius, radius),
        0.0,
        full > 0.5,
        true,
        Point::new(center.x + radius * angle.sin(), center.y - radius * angle.cos()),
    );
    path
}

impl WindowTree {
    /// Shows `view` at the pointer, with its corner at `at` in the
    /// window, laid out in `size`, or at the size it takes within the
    /// window where none is given. Returns the size it was laid out in.
    pub(crate) fn set_drag_preview(
        &mut self,
        view: &Rc<Node>,
        size: Option<Size>,
        at: Point,
    ) -> Size {
        let mut tree = WindowTree::new(self.env.clone());
        tree.show(view);
        let made = size.is_none();
        let size = size.unwrap_or_else(|| tree.natural_size(Constraints::loose(self.size)));
        tree.layout(size);
        self.preview = Some(Box::new(Preview {
            tree: Some(tree),
            size,
            at,
            grab: Point::default(),
            count: None,
            made,
            caption: None,
            ring: None,
        }));
        self.repaint_over();
        size
    }

    /// Has the caption and the ring stand beside a picture of the size `size`
    /// with its corner at `at` in the window, `grab` from the pointer, which
    /// the window server draws.
    pub(crate) fn set_drag_beside(&mut self, size: Size, at: Point, grab: Point) {
        match &mut self.preview {
            Some(preview) if preview.tree.is_none() => {
                (preview.size, preview.at, preview.grab) = (size, at, grab);
            }
            shown => {
                *shown = Some(Box::new(Preview {
                    tree: None,
                    size,
                    at,
                    grab,
                    count: None,
                    made: false,
                    caption: None,
                    ring: None,
                }));
            }
        }
        self.repaint_over();
    }

    /// The preview as the window server shows it over other programs'
    /// windows.
    pub(crate) fn drag_picture(&self) -> Option<DragPicture> {
        let preview = self.preview.as_ref()?;
        let reads = Inherited::root(&self.env).direction;
        let around = Vector::new(PICTURE_REACH, PICTURE_REACH);
        let near = Rect::from_points(preview.pointer() - around, preview.pointer() + around);
        let picture = preview.picture();
        let whole = match &preview.count {
            // A point more, for the line around the count.
            Some(count) => picture.union(&preview.count_place(count, reads).outset(1.0)),
            None => picture,
        };
        let place = whole.intersect(&near)?;
        let scale = self.env.device_scale();
        let pixels = |points: f64| (points * scale).ceil().clamp(1.0, f64::from(u16::MAX)) as u16;
        let (width, height) = (pixels(place.width()), pixels(place.height()));
        let stride = usize::from(width) * 4;
        let mut data = vec![0; stride * usize::from(height)];
        let mut scene = Scene::new(scale);
        let mut painter = Painter::new(&mut scene, Rect::new(Point::default(), place.size));
        let to_corner = Vector::new(-place.left(), -place.top());
        painter.transform(Transform::translate(to_corner), |painter| preview.paint(reads, painter));
        let mut target = Pixels::new(&mut data, width, height, stride)?.with_order(Order::Bgra);
        Renderer::new().draw(&scene, &mut target, None, &FrameWorkers);
        let text_size = self.env.text_size;
        let corner = place.origin - preview.pointer();
        let corner = (corner.x * text_size, corner.y * text_size);
        Some(DragPicture { width, height, scale: self.env.scale, pixels: data, corner })
    }

    /// Says where the pointer is from the preview's corner, and that
    /// `count` things are in hand, which a picture the app made does not
    /// say itself.
    pub(crate) fn hold_drag_preview(&mut self, grab: Point, count: usize) {
        let pill = (count > 1).then(|| self.beside(&caption::how_many(count).node));
        let Some(preview) = &mut self.preview else { return };
        preview.grab = grab;
        preview.count = pill.filter(|_| preview.made);
        self.repaint_over();
    }

    /// Says `words` under the preview, or nothing.
    pub(crate) fn set_drag_caption(&mut self, words: Option<Caption>) {
        let Some(preview) = &self.preview else { return };
        if preview.caption.as_ref().map(|(shown, _)| shown) == words.as_ref() {
            return;
        }
        let made = words.map(|words| {
            let strong = words.target.as_ref().and_then(|target| {
                let start = words.does.find(target.as_str())?;
                Some(start..start + target.len())
            });
            let shown = caption::caption(&words.does, strong, words.hint.as_deref());
            let beside = self.beside(&shown.node);
            (words, beside)
        });
        if let Some(preview) = &mut self.preview {
            preview.caption = made;
        }
        self.repaint_over();
    }

    /// Fills the ring beside the preview to `full`, from 0 to 1, or takes
    /// it away.
    pub(crate) fn set_drag_ring(&mut self, full: Option<f64>) {
        if let Some(preview) = &mut self.preview
            && preview.ring != full
        {
            preview.ring = full;
            self.repaint_over();
        }
    }

    /// `view`, laid out in the size it takes in the window.
    fn beside(&self, view: &Rc<Node>) -> Beside {
        let mut tree = WindowTree::new(self.env.clone());
        tree.show(view);
        let size = tree.natural_size(Constraints::loose(self.size));
        tree.layout(size);
        Beside { tree, size }
    }

    /// How high `view` is where it is `width` wide, with this window's look.
    /// It is measured once for as long as none of the three changes.
    pub(crate) fn height_of(&mut self, view: &Rc<Node>, width: f64) -> f64 {
        if let Some((of, at, height)) = &self.measured
            && Rc::ptr_eq(of, view)
            && *at == width
        {
            return *height;
        }
        let mut tree = WindowTree::new(self.env.clone());
        tree.show(view);
        let height = tree.natural_size(Constraints::width(width)).height;
        self.measured = Some((Rc::clone(view), width, height));
        height
    }

    /// The size the view this shows takes within `limits`.
    pub(super) fn natural_size(&mut self, limits: Constraints) -> Size {
        let Some(root) = &mut self.root else { return Size::new(0.0, 0.0) };
        self.pass += 1;
        let pass = Pass { env: &self.env, number: self.pass, motion: &self.motion };
        let around = Inherited::root(&self.env);
        pass::measure(&pass, root, limits, around).size
    }

    /// Moves the preview's corner to `at`, if one shows.
    pub(crate) fn move_drag_preview(&mut self, at: Point) {
        if let Some(preview) = &mut self.preview
            && preview.at != at
        {
            preview.at = at;
            self.repaint_over();
        }
    }

    /// Takes the preview away.
    pub(crate) fn clear_drag_preview(&mut self) {
        if self.preview.take().is_some() {
            self.repaint_over();
        }
    }

    /// Where the preview is in the window and its size, if one shows, for
    /// a test.
    #[cfg(test)]
    pub(crate) fn drag_preview(&self) -> Option<dukui_render::geometry::Rect> {
        let preview = self.preview.as_ref()?;
        preview.tree.is_some().then(|| preview.picture())
    }

    /// Where the picture is that the window server draws, for a test.
    #[cfg(test)]
    pub(crate) fn drag_beside(&self) -> Option<Rect> {
        let preview = self.preview.as_ref()?;
        preview.tree.is_none().then(|| preview.picture())
    }

    /// The drop highlight, in the window, if one shows, for a test.
    #[cfg(test)]
    pub(crate) fn drop_highlight(&self) -> Option<dukui_render::geometry::Rect> {
        self.drop_highlight
    }

    /// Paints the whole window again.
    #[cfg(feature = "testing")]
    pub(crate) fn repaint_window(&mut self) {
        self.damaged.anew = true;
        self.mark_painted_again();
    }

    /// Paints again what is drawn over the window's content. A layered
    /// window draws it in a layer of its own over the window's scene,
    /// which stays as it was: the paint makes that layer again, and no
    /// pixel of the scene is damaged. A flat window draws it into the
    /// scene, all of which is drawn again.
    pub(super) fn repaint_over(&mut self) {
        if !self.layered {
            self.damaged.anew = true;
        }
        self.mark_painted_again();
    }

    fn mark_painted_again(&mut self) {
        if let Some(root) = &mut self.root {
            root.dirty.paint = true;
        }
    }

    /// What is said under the preview, for a test.
    #[cfg(feature = "testing")]
    pub(crate) fn drag_caption(&self) -> Option<&Caption> {
        self.preview.as_ref()?.caption.as_ref().map(|(words, _)| words)
    }

    /// How full the ring beside the preview is, for a test.
    #[cfg(test)]
    pub(crate) fn drag_ring(&self) -> Option<f64> {
        self.preview.as_ref()?.ring
    }

    /// Draws the preview into `painter`, if one shows, and what is beside
    /// it.
    pub(super) fn paint_preview(&self, painter: &mut Painter<'_>) {
        let Some(preview) = &self.preview else { return };
        let reads = Inherited::root(&self.env).direction;
        preview.paint(reads, painter);
        let picture = preview.picture();
        if let Some((_, words)) = &preview.caption {
            let around = (picture, preview.pointer());
            words.tree.paint_at(caption_place(self.size, around, words.size, reads), painter);
        }
        if let Some(full) = preview.ring {
            let center = ring_place(self.size.width, (picture, preview.pointer()), reads);
            self.paint_ring(center, full, painter);
        }
    }

    /// Draws this tree with its corner at `at` of `painter`'s window.
    pub(super) fn paint_at(&self, at: Point, painter: &mut Painter<'_>) {
        let Some(root) = &self.root else { return };
        painter.transform(Transform::translate(Vector::new(at.x, at.y)), |painter| {
            let walk = paint::PaintWalk {
                env: &self.env,
                ring: None,
                layers: None,
                elements: None,
                raised: None,
                over: None,
                motion: &self.motion,
                over_frame: 0.0,
                stamps: None,
            };
            paint::paint_node(&walk, root, painter, Inherited::root(&self.env));
        });
    }

    /// Draws the ring around `center`, `full` of it, on a ground of its own
    /// that sets it off from what is under it.
    fn paint_ring(&self, center: Point, full: f64, painter: &mut Painter<'_>) {
        let color = |token| paint::color(self.env.tokens().color(token));
        let line = StrokeStyle::new(RING_LINE);
        let circle = Circle::new(center, RING);
        painter.fill(&Circle::new(center, RING + RING_LINE / 2.0), color(Token::Background));
        painter.stroke(&circle, color(Token::Muted).with_alpha(0.35), &line);
        if full > 0.0 {
            painter.stroke(&arc(center, RING, full), color(Token::Warn), &line.cap(Cap::Round));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(400.0, 300.0);

    fn picture(x: f64, y: f64) -> (Rect, Point) {
        let corner = Point::new(x, y);
        (Rect::new(corner, Size::new(60.0, 56.0)), Point::new(x + 14.0, y + 18.0))
    }

    #[test]
    fn the_caption_is_under_the_picture_past_the_pointer_and_stays_in_the_window() {
        let size = Size::new(120.0, 20.0);
        let at = |x, y, reads| caption_place(WINDOW, picture(x, y), size, reads);
        assert_eq!(at(100.0, 100.0, Direction::LeftToRight), Point::new(126.0, 162.0));
        assert_eq!(at(200.0, 100.0, Direction::RightToLeft), Point::new(82.0, 162.0));
        assert_eq!(at(350.0, 100.0, Direction::LeftToRight).x, 280.0, "held inside the side");
        assert_eq!(at(100.0, 240.0, Direction::LeftToRight).y, 214.0, "over it near the foot");
    }

    #[test]
    fn the_ring_is_past_the_picture_and_before_it_where_the_window_ends() {
        let at = |x, reads| ring_place(WINDOW.width, picture(x, 100.0), reads);
        assert_eq!(at(100.0, Direction::LeftToRight), Point::new(194.0, 91.0));
        assert_eq!(at(100.0, Direction::RightToLeft).x, 66.0);
        assert_eq!(at(330.0, Direction::LeftToRight).x, 296.0);
        assert_eq!(at(20.0, Direction::RightToLeft).x, 114.0);
        let wide = Rect::new(Point::new(0.0, 100.0), Size::new(390.0, 24.0));
        let near =
            ring_place(WINDOW.width, (wide, Point::new(200.0, 110.0)), Direction::LeftToRight);
        assert_eq!(near.x, 296.0, "a row's ring stays near the pointer");
    }
}
