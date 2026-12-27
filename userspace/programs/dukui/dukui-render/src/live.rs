// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Live scenes: what a loop draws again in each frame, inside a scene that
//! stays as it is (section 36.5).
//!
//! A view that a game's loop draws is one thing among a window's others. The
//! window's own scene says where the view is, over what and under what, and
//! holds the [`LiveScene`] in the place of what the view shows. The loop
//! gives that a new scene in every frame, and the renderer draws the newest
//! there, so the clips, the fading and the buttons around the view work as
//! they do around any other, and none of them is recorded again.

use std::any::Any;
use std::sync::{Arc, Mutex, PoisonError};

use vello_common::kurbo::Affine;

use crate::scene::{Bounds, Scene};

/// A scene that another is given in the place of, again and again.
///
/// Its copies are one: a painter puts it into a scene with
/// [`Painter::live`](crate::painter::Painter::live), and whoever draws the
/// view gives it to a [`Composer`](crate::compose::Composer), which knows
/// from it what the frame has to draw.
///
/// ```
/// use std::sync::Arc;
///
/// use dukui_render::live::LiveScene;
/// use dukui_render::scene::Scene;
///
/// let live = LiveScene::new(2.0);
/// assert!(live.shown().is_empty());
/// let last = live.show(Arc::new(Scene::new(2.0)));
/// assert!(last.is_empty());
/// ```
#[derive(Clone, Debug)]
pub struct LiveScene {
    one: Arc<One>,
}

/// What the copies of a live scene share.
#[derive(Debug)]
struct One {
    shown: Mutex<Arc<Scene>>,
    drawer: Option<Arc<dyn Any + Send + Sync>>,
}

impl LiveScene {
    /// One that shows nothing yet, at `scale` device pixels a logical pixel.
    #[must_use]
    pub fn new(scale: f64) -> LiveScene {
        LiveScene::made(scale, None)
    }

    /// One as [`LiveScene::new`] makes, that tells what draws it:
    /// whoever is handed a scene with it inside finds `drawer` there.
    #[must_use]
    pub fn drawn_by(scale: f64, drawer: Arc<dyn Any + Send + Sync>) -> LiveScene {
        LiveScene::made(scale, Some(drawer))
    }

    fn made(scale: f64, drawer: Option<Arc<dyn Any + Send + Sync>>) -> LiveScene {
        let shown = Mutex::new(Arc::new(Scene::in_gray(scale)));
        LiveScene { one: Arc::new(One { shown, drawer }) }
    }

    /// What draws it, if it was made with that.
    #[must_use]
    pub fn drawer(&self) -> Option<&Arc<dyn Any + Send + Sync>> {
        self.one.drawer.as_ref()
    }

    /// Has it show `scene` from the next frame on, and gives back what it
    /// showed.
    pub fn show(&self, scene: Arc<Scene>) -> Arc<Scene> {
        std::mem::replace(&mut *self.lock(), scene)
    }

    /// What it shows now.
    #[must_use]
    pub fn shown(&self) -> Arc<Scene> {
        Arc::clone(&self.lock())
    }

    /// Whether `other` is a copy of it.
    #[must_use]
    pub fn is(&self, other: &LiveScene) -> bool {
        Arc::ptr_eq(&self.one, &other.one)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Arc<Scene>> {
        self.one.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A live scene where a painter put it.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub(crate) live: LiveScene,
    /// From its device pixels to those of the scene it is in.
    pub(crate) to_scene: Affine,
    /// How many of its pixels show, from its top left corner on.
    pub(crate) size: (u16, u16),
}

impl Placed {
    /// How far its pixels are moved, if they are only moved, and by whole
    /// ones.
    pub(crate) fn moved(&self) -> Option<(i32, i32)> {
        let [a, b, c, d, x, y] = self.to_scene.as_coeffs();
        // In range after the check, so the cast is exact.
        #[expect(clippy::cast_possible_truncation, reason = "checked to be in i32's range")]
        let whole = |by: f64| {
            (by.fract() == 0.0 && by.abs() < f64::from(i32::MAX / 4)).then_some(by as i32)
        };
        if [a, b, c, d] != [1.0, 0.0, 0.0, 1.0] {
            return None;
        }
        Some((whole(x)?, whole(y)?))
    }

    /// Its pixels that show.
    pub(crate) fn pixels(&self) -> Bounds {
        Bounds { x0: 0, y0: 0, x1: self.size.0.into(), y1: self.size.1.into() }
    }

    /// Whether it shows the same live scene at the same place as `other`.
    pub(crate) fn same(&self, other: &Placed) -> bool {
        self.live.is(&other.live) && self.to_scene == other.to_scene && self.size == other.size
    }
}
