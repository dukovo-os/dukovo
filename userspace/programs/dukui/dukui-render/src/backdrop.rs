// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Backdrops: what lies behind everything a view draws again and again, as
//! a game's sky does, kept as pixels until it changes.
//!
//! What moves over a backdrop uncovers it in every frame, and pixels are
//! copied back far faster than gradients and stars are drawn again.
//!
//! To draw one takes longer than a frame on a large display. One that takes
//! another's place, as the next level's does, can therefore be made aside
//! while the last one shows ([`Backdrops::made_aside`]). When a view keeps
//! its old backdrop, look at whether the thread that makes the new one ends.

use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::geometry::{Rect, Transform, Vector};
use crate::painter::Painter;
use crate::sprite::Sprite;
use crate::tiles::{CallingThread, Renderer};

/// The backdrops of a view, kept from one drawing of it to the next. A
/// painter that has them, through [`Painter::keeping`], draws a backdrop
/// again only when its key, the view's place or the display's scale is
/// another.
///
/// ```
/// use dukui_render::backdrop::Backdrops;
/// use dukui_render::color::Color;
/// use dukui_render::geometry::{Point, Rect, Size};
/// use dukui_render::painter::Painter;
/// use dukui_render::scene::Scene;
///
/// let view = Rect::new(Point::new(0.0, 0.0), Size::new(300.0, 200.0));
/// let (mut backdrops, mut drawn) = (Backdrops::default(), 0);
/// for _frame in 0..60 {
///     let mut scene = Scene::new(2.0);
///     let mut painter = Painter::new(&mut scene, view).keeping(&mut backdrops);
///     painter.backdrop("night", |painter| {
///         drawn += 1;
///         painter.fill(&view, Color::hex("#0B1020"));
///     });
/// }
/// assert_eq!(drawn, 1);
/// ```
#[derive(Debug, Default)]
pub struct Backdrops {
    kept: Vec<Backdrop>,
    aside: Option<Aside>,
}

/// What runs a piece of work on another thread.
#[derive(Clone, Copy)]
struct Aside(fn(Box<dyn FnOnce() + Send>));

impl fmt::Debug for Aside {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Aside")
    }
}

#[derive(Debug)]
struct Backdrop {
    key: u64,
    view: Rect,
    sprite: Sprite,
    /// Whether the drawing under way has shown it.
    shown: bool,
    /// Whether its pixels are there, or are made as it is drawn. Until then
    /// the one shows that it takes the place of.
    made: Arc<AtomicBool>,
}

impl Backdrop {
    fn is_made(&self) -> bool {
        self.made.load(Ordering::Acquire)
    }

    /// Its pixels, which the drawing under way shows.
    fn show(&mut self) -> Sprite {
        self.shown = true;
        self.sprite.clone()
    }
}

/// Tells that a backdrop is made when it is dropped, also by a panic: what is
/// missing then is made as it is drawn.
struct Made(Arc<AtomicBool>);

impl Drop for Made {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Backdrops {
    /// From now on has `run` run the drawing of a backdrop that takes the
    /// place of another in the same view, on another thread. The other shows
    /// until then, and the view has to be drawn again as long as one
    /// [`is_making`](Backdrops::is_making). A view's first backdrop, and one
    /// of another size, is drawn at once as without this.
    ///
    /// One is made at a time for a view: of a key that changes in every frame
    /// each shows that is there by then, and those between are never drawn.
    pub fn made_aside(&mut self, run: fn(Box<dyn FnOnce() + Send>)) {
        self.aside = Some(Aside(run));
    }

    /// Whether one is made aside that is to show.
    #[must_use]
    pub fn is_making(&self) -> bool {
        self.kept.iter().any(|kept| kept.shown && !kept.is_made())
    }

    /// Begins another drawing, and drops what the last one did not show, but
    /// for what is still being made: asked for again it is not begun anew.
    pub(crate) fn begin(&mut self) {
        self.kept.retain_mut(|kept| std::mem::take(&mut kept.shown) || !kept.is_made());
    }

    /// The backdrop of `key` for `view` at `scale`, which `draw` draws in the
    /// view's own space if it is not kept.
    pub(crate) fn show(
        &mut self,
        key: impl Hash,
        (view, scale): (Rect, f64),
        draw: impl FnOnce(&mut Painter<'_>),
    ) -> Sprite {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let key = hasher.finish();
        let fits =
            |kept: &Backdrop| kept.view == view && kept.sprite.scale().to_bits() == scale.to_bits();
        // Looked for before the others, as another thread may finish it at any
        // moment: where this finds none, all that are kept are made.
        let making = self.kept.iter().position(|kept| fits(kept) && !kept.is_made());
        let asked = self.kept.iter().position(|kept| kept.key == key && fits(kept));
        if let Some(at) = asked
            && self.kept[at].is_made()
        {
            return self.kept[at].show();
        }
        let last = self.kept.iter().rposition(|kept| fits(kept) && kept.is_made());
        if let Some(making) = making
            && let Some(at) = last.or(asked)
        {
            // Until it is there, the view is drawn again.
            self.kept[making].shown = true;
            return self.kept[at].show();
        }
        let to_box = Transform::translate(Vector::new(-view.origin.x, -view.origin.y));
        let sprite = Sprite::draw(view.size, scale, |painter| painter.transform(to_box, draw));
        let made = Arc::new(AtomicBool::new(true));
        let shown = match (self.aside, last) {
            (Some(Aside(run)), Some(last)) => {
                made.store(false, Ordering::Relaxed);
                let (made, own) = (Made(Arc::clone(&made)), sprite.clone());
                run(Box::new(move || {
                    own.make(0, &Renderer::new(), &CallingThread);
                    drop(made);
                }));
                self.kept[last].show()
            }
            _ => sprite.clone(),
        };
        self.kept.push(Backdrop { key, view, sprite, shown: true, made });
        shown
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use vello_common::fearless_simd::Level;

    use super::*;
    use crate::color::Color;
    use crate::geometry::{Circle, Point, Size};
    use crate::scene::Scene;
    use crate::tiles::{CallingThread, Pixels, Renderer};

    fn sky(painter: &mut Painter<'_>) {
        painter.fill(&painter.visible(), Color::hex("#101830"));
        painter.fill(&Circle::new(Point::new(30.0, 25.0), 8.5), Color::hex("#ffe3a8"));
    }

    /// Whether a drawing of the backdrop `key` had to draw it.
    fn draws(backdrops: &mut Backdrops, key: &str, view: Rect, scale: f64) -> bool {
        let (mut scene, mut drawn) = (Scene::new(scale), false);
        Painter::new(&mut scene, view).keeping(backdrops).backdrop(key, |painter| {
            drawn = true;
            sky(painter);
        });
        drawn
    }

    #[test]
    fn a_backdrop_is_drawn_when_its_key_the_view_or_the_scale_changes() {
        let mut backdrops = Backdrops::default();
        let view = Rect::new(Point::new(0.0, 0.0), Size::new(60.0, 40.0));
        assert!(draws(&mut backdrops, "day", view, 1.0));
        assert!(!draws(&mut backdrops, "day", view, 1.0));
        assert!(draws(&mut backdrops, "night", view, 1.0));
        assert_eq!(backdrops.kept.len(), 2, "both while one takes the other's place");
        assert!(!draws(&mut backdrops, "night", view, 1.0));
        assert_eq!(backdrops.kept.len(), 1);
        let wider = Rect::new(view.origin, Size::new(61.0, 40.0));
        assert!(draws(&mut backdrops, "night", wider, 1.0));
        assert!(draws(&mut backdrops, "night", wider, 1.25));
    }

    /// The work that waits, which a test runs when it wants.
    static WAITS: Mutex<Vec<Box<dyn FnOnce() + Send>>> = Mutex::new(Vec::new());

    #[test]
    fn one_that_is_made_aside_shows_when_it_is_there_and_the_last_one_till_then() {
        let mut backdrops = Backdrops::default();
        backdrops.made_aside(|work| WAITS.lock().unwrap().push(work));
        let view = Rect::new(Point::new(0.0, 0.0), Size::new(60.0, 40.0));
        let shows = |backdrops: &mut Backdrops, key: &str, view: Rect| {
            backdrops.begin();
            backdrops.show(key, (view, 1.0), sky)
        };
        let day = shows(&mut backdrops, "day", view);
        assert!(!backdrops.is_making(), "nothing else could show");
        for _ in 0..2 {
            assert!(shows(&mut backdrops, "night", view).is(&day));
            assert!(backdrops.is_making());
        }
        let work = std::mem::take(&mut *WAITS.lock().unwrap());
        assert_eq!(work.len(), 1, "it is made once");
        work.into_iter().for_each(|work| work());
        let night = shows(&mut backdrops, "night", view);
        assert!(!night.is(&day) && !backdrops.is_making());
        assert!(night.texels(0, Renderer::new().level()).is_some(), "its pixels are there");
        // Another size has nothing to show till then, and one whose maker
        // is gone is made as it is drawn.
        let wide = Rect::new(view.origin, Size::new(90.0, 40.0));
        assert!(!shows(&mut backdrops, "night", wide).is(&night) && !backdrops.is_making());
        let night = shows(&mut backdrops, "night", wide);
        assert!(shows(&mut backdrops, "dusk", wide).is(&night) && backdrops.is_making());
        WAITS.lock().unwrap().clear();
        assert!(!shows(&mut backdrops, "dusk", wide).is(&night) && !backdrops.is_making());
    }

    #[test]
    fn of_a_key_that_changes_in_every_frame_one_is_made_at_a_time_and_shows() {
        static WAITS: Mutex<Vec<Box<dyn FnOnce() + Send>>> = Mutex::new(Vec::new());
        let mut backdrops = Backdrops::default();
        backdrops.made_aside(|work| WAITS.lock().unwrap().push(work));
        let view = Rect::new(Point::new(0.0, 0.0), Size::new(60.0, 40.0));
        let mut shown: Vec<Sprite> = Vec::new();
        for frame in 0..30_u32 {
            backdrops.begin();
            let sky = backdrops.show(frame, (view, 1.0), sky);
            if shown.last().is_none_or(|last| !last.is(&sky)) {
                shown.push(sky);
            }
            // Each takes as long as a few frames.
            let mut waits = WAITS.lock().unwrap();
            assert!(waits.len() <= 1, "{} are made at once", waits.len());
            if frame % 5 == 4 {
                waits.drain(..).for_each(|work| work());
            }
        }
        assert!(shown.len() > 3, "the view is at its first {} skies", shown.len());
    }

    #[test]
    fn a_kept_backdrop_shows_what_it_draws_where_nothing_is_kept() {
        let view = Rect::new(Point::new(5.0, 3.0), Size::new(55.0, 37.0));
        let drawn = |painter: &mut dyn FnMut(&mut Scene)| {
            let mut scene = Scene::new(1.0);
            painter(&mut scene);
            let mut data = vec![0; 60 * 40 * 4];
            let mut pixels = Pixels::new(&mut data, 60, 40, 240).unwrap();
            let renderer = Renderer::with_level(Level::fallback());
            renderer.draw(&scene, &mut pixels, None, &CallingThread);
            data
        };
        let mut backdrops = Backdrops::default();
        let plain = drawn(&mut |scene| Painter::new(scene, view).backdrop(1, sky));
        for _ in 0..2 {
            let kept = drawn(&mut |scene| {
                Painter::new(scene, view).keeping(&mut backdrops).backdrop(1, sky);
            });
            assert!(kept == plain);
        }
    }
}
