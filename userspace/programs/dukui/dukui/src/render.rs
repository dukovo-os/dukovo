// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing: the painter a canvas draws with (section 22.1), the tiles of
//! a frame drawn on the CPU pool (section 36.3), and the render thread
//! that draws and commits each window's frames and runs its motion
//! (sections 35.4 and 38.2).

mod handover;
mod pacing;
mod thread;
mod timeline;
mod window;

use std::ops::Range;

pub use dukui_render::painter::{Mask, Paint, Painter, Shadow};
pub use dukui_render::scene::BlendMode;
pub use dukui_render::stroke::{Cap, Join, StrokeStyle};
pub use timeline::Record;

#[cfg(feature = "testing")]
pub(crate) use handover::{Frame, Note};
#[cfg(feature = "testing")]
pub(crate) use thread::RenderThread;

use dukui_platform::WindowId;
use dukui_render::layer::{LayerId, Property};
use dukui_render::tiles::TileWorkers;

/// What the render thread tells the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Report {
    /// These motions of the window's layers arrived, each named by its
    /// layer and property, so the app's commands for settled motions are
    /// sent (section 19).
    Settled(WindowId, Vec<(LayerId, Property)>),
    /// Scroll layers of the window want the content rows named, which
    /// their scenes lack (section 35.4).
    Wants(WindowId, Vec<(LayerId, Range<u32>)>),
    /// A hidden window's spare buffer was made at a hint and holds the
    /// shown frame (`true`), or went as its show did not come (`false`).
    Spare(WindowId, bool),
    /// Drawing the window failed, and why; with no window, the render
    /// thread failed, and ended.
    Failed(Option<WindowId>, String),
    /// The window server is gone: the render thread ended.
    Gone,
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
mod frames;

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
