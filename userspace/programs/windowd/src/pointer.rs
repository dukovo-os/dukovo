// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer's picture: one of the set of pointers the person chose
//! (ADR 0877), by the shape windowd shows over its own things or the
//! shape the program under the pointer asked for by its name, or a
//! picture the program gave.
//!
//! The pointer is not drawn into a screen's frame. Its picture is on
//! the pointer plane of the screen it is on, and the card puts it where
//! MOVE_POINTER says, at once (radix-display(2)): the pointer moves
//! without a frame being drawn or waited for.
//!
//! A picture of the set is drawn from its drawing at the very size it
//! shows at, the size the person set times the zoom of the screen, and
//! kept: it is drawn once for each size, and a shape that turns once
//! for each of its turn's pictures.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::{Kind, render_elements};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::input::pointer::{CursorImageAttributes, CursorImageStatus};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Transform};
use smithay::wayland::compositor::with_states;
use window_frame::Edge;
use window_pointers::{BUILT_IN, Picture, Set, TABLE, TURN_MS, TURNS};
pub use window_pointers::{Colour, Shape};

use crate::settings::PointerLooks;

/// The least width and height of a pointer plane's pictures: a plane
/// with less room is not used. A program's own picture is drawn whole
/// up to this size on any plane.
pub const SIDE: u32 = 64;

/// How wide and tall, in points, a program's own picture is at most
/// that is drawn whole at any zoom its plane has room for.
const PROGRAMS_POINTS: u32 = 32;

/// The most pictures that are kept. A person's sizes and the zooms of
/// their screens make a handful; past this all are drawn anew.
const KEPT_MOST: usize = 160;

/// How long a picture of a turning shape shows, in nanoseconds.
const TURN_STEP_NS: u64 = TURN_MS as u64 * 1_000_000 / TURNS as u64;

/// The shape that shows which way `edge` is dragged.
pub fn of(edge: Edge) -> Shape {
    match edge {
        Edge::Left | Edge::Right => Shape::EwResize,
        Edge::Top | Edge::Bottom => Shape::NsResize,
        Edge::TopLeft | Edge::BottomRight => Shape::NwseResize,
        Edge::TopRight | Edge::BottomLeft => Shape::NeswResize,
    }
}

/// A picture of the set, as the renderer takes it.
#[derive(Debug, Clone)]
struct Kept {
    pixels: MemoryRenderBuffer,
    /// The pixel that points.
    hot: (u32, u32),
}

/// The pointers windowd shows: the set of the person's choice, at the
/// size and in the colour they set.
#[derive(Debug)]
pub struct Pointers {
    set: Set,
    /// How wide and high the pointer is, in points.
    size: u32,
    colour: Colour,
    /// Whether a shape that turns stands still (`look.motion`).
    still: bool,
    /// The pictures drawn so far, by shape, width in pixels and turn.
    kept: RefCell<HashMap<(Shape, u32, u32), Kept>>,
}

impl Default for Pointers {
    /// The set that is built in, as built.
    fn default() -> Pointers {
        let looks = PointerLooks::default();
        Pointers {
            set: Set::built_in(),
            size: looks.size,
            colour: looks.colour,
            still: false,
            kept: RefCell::default(),
        }
    }
}

impl PartialEq for Pointers {
    /// Whether the two show the same pictures.
    fn eq(&self, other: &Pointers) -> bool {
        (&self.set, self.size, self.colour, self.still)
            == (&other.set, other.size, other.colour, other.still)
    }
}

impl Pointers {
    /// The pointers as `looks`, the person's, have them, with what was
    /// wrong in the set's folder: a line for each thing. The set is the
    /// built-in one with the first folder of its name in `folders` laid
    /// over it. `still` is whether nothing on this desktop moves by
    /// itself.
    pub fn as_set(
        looks: &PointerLooks,
        still: bool,
        folders: &[PathBuf],
    ) -> (Pointers, Vec<String>) {
        let mut wrong = Vec::new();
        let built_in = Set::built_in();
        let found = folders.iter().map(|folder| folder.join(&looks.set));
        let set = match found.clone().find(|folder| folder.join(TABLE).exists()) {
            Some(folder) => {
                let (set, refused) = built_in.laid_over(&folder);
                let table = folder.join(TABLE);
                wrong.extend(refused.into_iter().map(|refusal| match refusal.shape {
                    Some(_) => format!("{}: {refusal}", table.display()),
                    None => refusal.to_string(),
                }));
                set
            }
            None => {
                if looks.set != BUILT_IN {
                    let looked: Vec<String> =
                        found.map(|folder| folder.join(TABLE).display().to_string()).collect();
                    wrong.push(format!(
                        "there is no set of pointers {}: no {}; the pointers are {BUILT_IN}'s",
                        looks.set,
                        looked.join(", no ")
                    ));
                }
                built_in
            }
        };
        let pointers = Pointers {
            set,
            size: looks.size,
            colour: looks.colour,
            still,
            kept: RefCell::default(),
        };
        (pointers, wrong)
    }

    /// Which of its turn's pictures `shape` shows at `now_ns` on the
    /// monotonic clock: the first for a shape that does not turn, and
    /// on a desktop where nothing moves by itself.
    pub fn turn(&self, shape: Shape, now_ns: u64) -> u32 {
        if !self.turns(shape) {
            return 0;
        }
        ((now_ns / TURN_STEP_NS) % u64::from(TURNS)) as u32
    }

    /// When `shape` shows its next picture after `now_ns`, if it turns.
    pub fn turns_at(&self, shape: Shape, now_ns: u64) -> Option<u64> {
        self.turns(shape).then(|| (now_ns / TURN_STEP_NS + 1) * TURN_STEP_NS)
    }

    /// Whether `shape` turns as these pointers show it.
    fn turns(&self, shape: Shape) -> bool {
        !self.still && self.set.turns(shape)
    }

    /// The picture of `shape` that is `side` pixels wide and high, at
    /// `turn` of its turn.
    fn kept(&self, shape: Shape, side: u32, turn: u32) -> Kept {
        let mut kept = self.kept.borrow_mut();
        if let Some(kept) = kept.get(&(shape, side, turn)) {
            return kept.clone();
        }
        if kept.len() >= KEPT_MOST {
            kept.clear();
        }
        let Picture { side: drawn, pixels, hot } = self.set.drawn(shape, side, self.colour, turn);
        let size = (drawn as i32, drawn as i32);
        let pixels = MemoryRenderBuffer::from_slice(
            &pixels,
            Fourcc::Argb8888,
            size,
            1,
            Transform::Normal,
            None,
        );
        let made = Kept { pixels, hot };
        kept.insert((shape, side, turn), made.clone());
        made
    }
}

/// What the pointer shows.
#[derive(Debug, Clone, Copy)]
pub enum Shown<'a> {
    /// A shape of windowd's own choice, over its own things.
    Own(Shape),
    /// What the program under the pointer asked for.
    Programs(&'a CursorImageStatus),
}

impl Shown<'_> {
    /// The shape of the set that shows, if one does: not for a picture
    /// a program gave, nor for a pointer that is hidden.
    pub fn shape(&self) -> Option<Shape> {
        match self {
            Shown::Own(shape) => Some(*shape),
            // A name windowd has no drawing for is the nearest in
            // meaning it has (ADR 0877).
            Shown::Programs(CursorImageStatus::Named(icon)) => Some(Shape::asked(icon.name())),
            Shown::Programs(_) => None,
        }
    }
}

render_elements! {
    /// What a pointer's picture is drawn from.
    pub Drawn<=PixmanRenderer>;
    /// One of the set's pictures.
    Arrow=MemoryRenderBufferRenderElement<PixmanRenderer>,
    /// A surface a program gave.
    Surface=WaylandSurfaceRenderElement<PixmanRenderer>,
}

/// A pointer's picture, ready to be drawn into a pointer plane.
pub struct Ready {
    /// What it is drawn from.
    pub drawn: Vec<Drawn>,
    /// How many pixels to a point those are drawn at.
    pub zoom: f64,
    /// The pixel of the picture that points.
    pub spot: (u32, u32),
}

/// The picture of a pointer that shows `shown`, for a plane whose
/// pictures are `side` pixels wide and high on a screen of `zoom`
/// pixels to a point. `turn` is which picture of its turn a turning
/// shape shows. `None` for a pointer that is hidden.
pub fn ready(
    renderer: &mut PixmanRenderer,
    shown: Shown<'_>,
    own: &Pointers,
    zoom: f64,
    side: u32,
    turn: u32,
) -> Option<Ready> {
    let Some(shape) = shown.shape() else {
        return match shown {
            Shown::Programs(CursorImageStatus::Surface(surface)) => {
                // As large as the screen's zoom makes it, or as the
                // plane has room for.
                let zoom = zoom.min(f64::from(side / PROGRAMS_POINTS));
                Some(of_surface(renderer, surface, zoom))
            }
            _ => None,
        };
    };
    // Drawn for this very size, or the largest the plane has room for.
    let wide = (f64::from(own.size) * zoom).round() as u32;
    let kept = own.kept(shape, wide.min(side), turn);
    let from = (0.0, 0.0);
    let drawn = MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        from,
        &kept.pixels,
        None,
        None,
        None,
        Kind::Cursor,
    );
    // A picture the renderer cannot take in shows as no pointer.
    drawn.ok().map(|drawn| Ready { drawn: vec![Drawn::Arrow(drawn)], zoom: 1.0, spot: kept.hot })
}

/// The picture of a pointer that is the surface `surface` of a
/// program, at `zoom` pixels to a point.
fn of_surface(renderer: &mut PixmanRenderer, surface: &WlSurface, zoom: f64) -> Ready {
    let hot = with_states(surface, |states| {
        let role = states.data_map.get::<Mutex<CursorImageAttributes>>();
        role.and_then(|role| role.lock().ok().map(|role| role.hotspot))
    })
    .unwrap_or_default();
    // A hot spot left of or above the surface: the surface is drawn
    // that far in, and the picture's corner is the spot.
    let at = ((-hot.x).max(0), (-hot.y).max(0));
    let spot = Point::<i32, Logical>::from((
        hot.x.clamp(0, SIDE as i32 - 1),
        hot.y.clamp(0, SIDE as i32 - 1),
    ));
    let spot = spot.to_f64().to_physical(zoom).to_i32_floor::<i32>();
    let at = Point::<i32, Logical>::from(at).to_physical_precise_round::<_, i32>(zoom);
    let drawn = render_elements_from_surface_tree(renderer, surface, at, zoom, 1.0, Kind::Cursor);
    Ready { drawn, zoom, spot: (spot.x as u32, spot.y as u32) }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Folders of this test's own for a person's sets and the system's.
    fn folders(name: &str) -> (PathBuf, Vec<PathBuf>) {
        let dir =
            std::env::temp_dir().join(format!("windowd-pointer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let folders = vec![dir.join("mine"), dir.join("system")];
        folders.iter().for_each(|folder| fs::create_dir_all(folder).unwrap());
        (dir, folders)
    }

    const SQUARE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
        <rect class="body" x="8" y="8" width="16" height="16"/></svg>"#;

    #[test]
    fn each_edge_has_the_shape_of_its_way() {
        assert_eq!(of(Edge::Left), Shape::EwResize);
        assert_eq!(of(Edge::Bottom), Shape::NsResize);
        assert_eq!(of(Edge::TopLeft), Shape::NwseResize);
        assert_eq!(of(Edge::BottomRight), Shape::NwseResize);
        assert_eq!(of(Edge::TopRight), Shape::NeswResize);
        assert_eq!(of(Edge::BottomLeft), Shape::NeswResize);
    }

    #[test]
    fn with_nothing_set_the_pointers_are_the_built_in_set_as_built() {
        let (dir, folders) = folders("plain");
        let (pointers, wrong) = Pointers::as_set(&PointerLooks::default(), false, &folders);
        assert_eq!((&pointers, wrong), (&Pointers::default(), vec![]));
        // A set of the built-in one's name in the system's folder is
        // laid over it.
        fs::create_dir_all(folders[1].join("dukovo")).unwrap();
        fs::write(folders[1].join("dukovo/square.svg"), SQUARE).unwrap();
        fs::write(
            folders[1].join("dukovo").join(TABLE),
            "[text]\nfile = \"square.svg\"\nhot = [9, 9]\n",
        )
        .unwrap();
        let (laid, wrong) = Pointers::as_set(&PointerLooks::default(), false, &folders);
        assert_eq!(wrong, Vec::<String>::new());
        assert_ne!(laid, pointers);
        assert_eq!(laid.kept(Shape::Text, 32, 0).hot, (9, 9));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_set_is_looked_for_by_its_name_the_persons_before_the_systems() {
        let (dir, folders) = folders("named");
        let looks = PointerLooks { set: "mine".into(), ..PointerLooks::default() };
        // No folder of the name: said, with where it was looked for.
        let (pointers, wrong) = Pointers::as_set(&looks, false, &folders);
        assert_eq!(pointers, Pointers::default());
        assert_eq!(wrong.len(), 1);
        let (first, second) =
            (folders[0].join("mine").join(TABLE), folders[1].join("mine").join(TABLE));
        assert_eq!(
            wrong[0],
            format!(
                "there is no set of pointers mine: no {}, no {}; the pointers are dukovo's",
                first.display(),
                second.display()
            )
        );
        for (folder, hot) in [(&folders[1], "[5, 5]"), (&folders[0], "[7, 7]")] {
            fs::create_dir_all(folder.join("mine")).unwrap();
            fs::write(folder.join("mine/square.svg"), SQUARE).unwrap();
            let table = format!(
                "[default]\nfile = \"square.svg\"\nhot = {hot}\n[sparkle]\nfile = \"square.svg\"\nhot = [1, 1]\n"
            );
            fs::write(folder.join("mine").join(TABLE), table).unwrap();
            let (pointers, wrong) = Pointers::as_set(&looks, false, &folders);
            let spot = if hot == "[5, 5]" { (5, 5) } else { (7, 7) };
            assert_eq!(pointers.kept(Shape::Default, 32, 0).hot, spot);
            // What is wrong in it is said by its table and the shape.
            let table = folder.join("mine").join(TABLE);
            assert_eq!(
                wrong,
                [format!(
                    "{}: `sparkle` is refused: a set has no shape of that name (windowd-pointers(5))",
                    table.display()
                )]
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_picture_is_drawn_once_for_a_size_and_a_turn_and_kept() {
        let pointers = Pointers::default();
        let first = pointers.kept(Shape::Default, 48, 0);
        assert_eq!(first.hot, (6, 3));
        assert_eq!(pointers.kept.borrow().len(), 1);
        pointers.kept(Shape::Default, 48, 0);
        pointers.kept(Shape::Default, 64, 0);
        pointers.kept(Shape::Wait, 48, 3);
        assert_eq!(pointers.kept.borrow().len(), 3);
        // Past the most that are kept, all are let go.
        for side in 0..KEPT_MOST as u32 {
            pointers.kept(Shape::Text, 24 + side, 0);
        }
        assert!(pointers.kept.borrow().len() <= KEPT_MOST);
    }

    #[test]
    fn a_shape_that_turns_shows_each_picture_of_its_turn_in_order_unless_nothing_moves() {
        let pointers = Pointers::default();
        assert_eq!(pointers.turn(Shape::Wait, 0), 0);
        assert_eq!(pointers.turns_at(Shape::Wait, 0), Some(TURN_STEP_NS));
        assert_eq!(pointers.turn(Shape::Wait, TURN_STEP_NS), 1);
        assert_eq!(pointers.turn(Shape::Progress, 5 * TURN_STEP_NS + 7), 5);
        assert_eq!(
            pointers.turns_at(Shape::Progress, 5 * TURN_STEP_NS + 7),
            Some(6 * TURN_STEP_NS)
        );
        // A turn is over in 1.1 seconds, and the next begins.
        assert_eq!(pointers.turn(Shape::Wait, 24 * TURN_STEP_NS), 0);
        assert!((1_099_000_000..=1_100_000_000).contains(&(24 * TURN_STEP_NS)));
        // The arrow does not turn, and nothing does where motion is
        // reduced.
        assert_eq!(
            (pointers.turn(Shape::Default, 9 * TURN_STEP_NS), pointers.turns_at(Shape::Default, 0)),
            (0, None)
        );
        let (still, _) = Pointers::as_set(&PointerLooks::default(), true, &[]);
        assert_eq!(
            (still.turn(Shape::Wait, 9 * TURN_STEP_NS), still.turns_at(Shape::Wait, 0)),
            (0, None)
        );
        assert_ne!(still, pointers);
    }

    #[test]
    fn a_program_that_names_a_shape_gets_it_and_one_that_hides_the_pointer_none() {
        use smithay::input::pointer::CursorIcon;
        let named = CursorImageStatus::Named(CursorIcon::Text);
        assert_eq!(Shown::Programs(&named).shape(), Some(Shape::Text));
        let named = CursorImageStatus::Named(CursorIcon::SeResize);
        assert_eq!(Shown::Programs(&named).shape(), Some(Shape::NwseResize));
        let named = CursorImageStatus::Named(CursorIcon::ZoomIn);
        assert_eq!(Shown::Programs(&named).shape(), Some(Shape::Default));
        assert_eq!(Shown::Programs(&CursorImageStatus::Hidden).shape(), None);
        assert_eq!(Shown::Own(Shape::Move).shape(), Some(Shape::Move));
    }
}
