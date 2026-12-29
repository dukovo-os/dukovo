// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing: the painter a canvas draws with (section 22.1), the tiles of
//! a frame drawn on the CPU pool (section 36.3), and the render thread
//! that draws and commits each window's frames and runs its motion
//! (sections 35.4 and 38.2).

mod handover;
mod layers;
pub(crate) mod pacing;
pub(crate) mod picture;
mod thread;
mod timeline;
mod window;

use std::ops::Range;

/// What [`Painter::transform`] draws through. An element as a whole moves
/// with [`layout::Transform`](crate::layout::Transform).
pub use dukui_render::geometry::Transform;
pub use dukui_render::painter::{Mask, Paint, Painter, Shadow};
pub use dukui_render::scene::BlendMode;
pub use dukui_render::sprite::{Pose, Sprite};
pub use dukui_render::stroke::{Cap, Join, StrokeStyle};
pub use picture::{Background, PictureOptions, Static, picture};
pub use timeline::Record;

pub(crate) use handover::{Frame, Note};
pub(crate) use layers::{
    ElementLayer, Follower, Follows, Going, Layering, Lift, ScrollLayer, Scrolled,
};
pub(crate) use thread::RenderThread;
pub(crate) use window::KEPT_HIDDEN;
#[cfg(test)]
pub(crate) use {thread::Timelines, window::Window};

use dukui_platform::WindowId;
use dukui_render::layer::{LayerId, Property};
use dukui_render::tiles::TileWorkers;

/// What the render thread tells the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Report {
    /// These motions of the window's layers arrived, so the app's commands
    /// for settled motions are sent (section 19) and a scroll rests where
    /// the render thread stopped it. `frame` is the newest of the UI
    /// thread's frames the render thread had taken then, which tells a
    /// motion that arrived from one a later frame started.
    Settled { window: WindowId, frame: u64, arrived: Vec<Arrived> },
    /// Scroll layers of the window want the content rows named, which
    /// their scenes lack (section 35.4).
    Wants(WindowId, Vec<(LayerId, Range<u32>)>),
    /// The loops of these views in the window, each by its widget's serial,
    /// sent commands in a frame, which their links hold.
    Sent(WindowId, Vec<u64>),
    /// The window's frame of this number, which asked to be told of, was
    /// committed, with those before it, or had nothing to commit.
    Drawn(WindowId, u64),
    /// A hidden window's spare buffer was made at a hint and holds the
    /// shown frame (`true`), or went as its show did not come (`false`).
    Spare(WindowId, bool),
    /// What the thread holds in memory, which `Note::Weigh` asked.
    Weighed(crate::inspector::Weights),
    /// Drawing the window failed, and why; with no window, the render
    /// thread failed, and ended.
    Failed(Option<WindowId>, String),
    /// The window server is gone: the render thread ended.
    Gone,
}

/// A motion of a layer that arrived: the layer, its property, and the
/// value it came to rest at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Arrived {
    pub(crate) layer: LayerId,
    pub(crate) property: Property,
    pub(crate) value: f64,
}

/// A frame's tiles drawn by the calling thread and the CPU pool's
/// helpers, as wide as section 38.2 lets a frame be.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FrameWorkers;

impl TileWorkers for FrameWorkers {
    fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        crate::pool::work::frame(pieces, piece);
    }
}

#[cfg(test)]
pub(crate) mod frames;

#[cfg(test)]
mod tests {
    use dukui_render::color::Color;
    use dukui_render::geometry::{Point, Rect, Size};
    use dukui_render::scene::Scene;
    use dukui_render::tiles::{CallingThread, Pixels, Renderer};

    use super::{FrameWorkers, Painter};

    /// The pool draws the same bytes as the calling thread alone.
    #[test]
    fn the_pool_draws_what_one_thread_draws() {
        let mut scene = Scene::new(1.5);
        let visible = Rect::new(Point::new(0.0, 0.0), Size::new(700.0, 400.0));
        let mut painter = Painter::new(&mut scene, visible);
        painter.fill(&visible, Color::hex("#f0f0f0"));
        for n in 0..40 {
            let at = f64::from(n) * 17.3;
            let rect = Rect::new(Point::new(at, at * 0.5), Size::new(90.5, 33.25));
            painter.fill(&rect, Color::oklch(0.6, 0.15, at as f32));
        }
        let draw = |workers: &dyn dukui_render::tiles::TileWorkers| {
            let (width, height) = (1050u16, 600u16);
            let mut data = vec![0u8; usize::from(width) * usize::from(height) * 4];
            let mut pixels = Pixels::new(&mut data, width, height, usize::from(width) * 4).unwrap();
            Renderer::new().draw(&scene, &mut pixels, None, workers);
            data
        };
        assert!(draw(&FrameWorkers) == draw(&CallingThread));
    }
}
