// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layers: the widgets of a window that scroll, move, fade or carry an
//! effect, each drawn into pixels of its own and composed into the window
//! at each frame (section 35.4).
//!
//! The UI thread says what a layer is ([`Spec`]) and, when a target
//! changes, which motion takes a property there ([`Change`]); it never
//! sends a value each frame. The render thread samples every motion at
//! each frame's predicted presentation time, so motion, coasting and what
//! follows a scroll go on while the UI thread is busy.

mod constraint;
mod pool;
mod ring;

use std::ops::Range;
use std::sync::Arc;

pub(crate) use constraint::Scrolled;
pub use constraint::{Constraint, Section, Track};
pub use pool::Pool;
pub(crate) use ring::{Ring, rows_within, wanted};

use crate::damage::Damage;
use crate::motion::{Motion, Moving};
use crate::scene::Scene;
use crate::tiles::Picture;

/// A layer, named by the UI thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerId(pub u32);

/// A property of a layer that a motion moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    /// How much of it shows, from 0 to 1; 1 at first.
    Opacity,
    /// Where its left edge sits in its parent's pixels.
    X,
    /// Where its top edge sits in its parent's pixels: for a layer inside
    /// a scroll layer, a row of that layer's content.
    Y,
    /// Its size, about its anchor; 1 at first.
    Scale,
    /// Its turn about its anchor, in radians, clockwise on screen.
    Rotation,
    /// Its pixels hidden from its left edge.
    ClipLeft,
    /// Its pixels hidden from its top edge.
    ClipTop,
    /// Its pixels hidden from its right edge.
    ClipRight,
    /// Its pixels hidden from its bottom edge.
    ClipBottom,
    /// For a scroll layer, the content's row at the top of its view.
    Scroll,
}

/// Whether a layer moves at a frame, and what most asks for the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stir {
    /// Each of its motions has arrived.
    Still,
    /// A property other than its scroll moves.
    Moves,
    /// Its rows move, which the person follows.
    Scrolls,
}

impl Property {
    /// Every property, in the order a layer keeps them.
    pub const ALL: [Property; 10] = [
        Property::Opacity,
        Property::X,
        Property::Y,
        Property::Scale,
        Property::Rotation,
        Property::ClipLeft,
        Property::ClipTop,
        Property::ClipRight,
        Property::ClipBottom,
        Property::Scroll,
    ];

    /// Its value before any change.
    fn first(self) -> f64 {
        match self {
            Property::Opacity | Property::Scale => 1.0,
            _ => 0.0,
        }
    }

    /// The distance within which it counts as arrived, for a layer of
    /// `size` pixels at `scale` pixels a logical pixel: half a logical
    /// pixel of a position, 1/512 of an opacity, and of a scale or a turn
    /// what moves the layer's far edge half a logical pixel.
    fn settle(self, size: (u16, u16), scale: f64) -> f64 {
        let half = 0.5 * scale.max(1.0);
        match self {
            Property::Opacity => 1.0 / 512.0,
            Property::Scale | Property::Rotation => half / f64::from(size.0.max(size.1).max(1)),
            _ => half,
        }
    }
}

/// What the UI thread says a layer is.
#[derive(Clone, Debug)]
pub struct Spec {
    /// Its pixels: a scroll layer's view.
    pub size: (u16, u16),
    /// What it draws, in its own pixels; a scroll layer's in its content's,
    /// row 0 being the content's row `scrolling.recorded.start`.
    pub scene: Arc<Scene>,
    /// The layer it sits in, whose clip, opacity and transform it takes,
    /// and whose content it scrolls with if that is a scroll layer. It is
    /// drawn with that layer, and a faded layer fades the layers in it
    /// together with its own pixels, as one.
    pub parent: Option<LayerId>,
    /// The point of its pixels it scales and turns about.
    pub anchor: (f64, f64),
    /// Whether it scrolls, and what of its content its scene has.
    pub scrolling: Option<Scrolling>,
    /// What it follows, if anything.
    pub constraint: Option<Constraint>,
}

impl Spec {
    /// `damage` to its scene as the rows of `to`'s scene: a scroll
    /// layer's scene starts at the first row it recorded, so a spec that
    /// records from another row has its rows elsewhere.
    #[must_use]
    pub fn carried(&self, damage: &Damage, to: &Spec) -> Damage {
        match (&self.scrolling, &to.scrolling) {
            (Some(was), Some(now)) if was.recorded.start != now.recorded.start => {
                damage.shifted(0, i64::from(was.recorded.start) - i64::from(now.recorded.start))
            }
            _ => damage.clone(),
        }
    }
}

/// A scroll layer's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scrolling {
    /// Its rows.
    pub length: u32,
    /// The rows the layer's scene has. A row outside them that the scene
    /// no longer has is unchanged, until the scene has it again, unless a
    /// change names all of the scene or the content has another length: then
    /// the row may be elsewhere.
    pub recorded: Range<u32>,
}

/// A change the UI thread sends the render thread.
#[derive(Clone, Debug)]
pub enum Change {
    /// A layer made, or changed: its spec, and the pixels of its scene that
    /// changed since the last, or `None` for all of them.
    Set {
        /// The layer.
        layer: LayerId,
        /// What it is now.
        spec: Spec,
        /// What changed.
        changed: Option<Damage>,
    },
    /// A layer gone.
    Remove(LayerId),
    /// A property's new target, which `motion` reaches from the value it
    /// has at the first frame that draws it, moving as fast as it then
    /// moves, or at `velocity` a second where that is given, as when a
    /// finger lifts. A coast given no velocity takes the one that stops it
    /// at the target.
    Animate {
        /// The layer.
        layer: LayerId,
        /// The property.
        property: Property,
        /// How it gets there.
        motion: Motion,
        /// Where it goes.
        target: f64,
        /// How fast it moves at the start, if not as it moves now.
        velocity: Option<f64>,
        /// How many nanoseconds it waits where it is, from the first frame
        /// that has it: one of several that go one after another.
        delay: u64,
    },
    /// A property set at once, as a finger moves it.
    Jump {
        /// The layer.
        layer: LayerId,
        /// The property.
        property: Property,
        /// Its value.
        value: f64,
    },
    /// A property moved at once with the motion it is in, which goes on as
    /// far and as fast, as when a scroll's content grows above its view.
    Shift {
        /// The layer.
        layer: LayerId,
        /// The property.
        property: Property,
        /// How far it moves.
        by: f64,
    },
    /// The order layers are drawn in, bottom first; a layer not in it is
    /// not drawn until a later order names it. A layer made after the
    /// order goes on top. A layer in another is drawn with that one, just
    /// above it, among the layers in it in this order.
    Order(Vec<LayerId>),
}

/// A layer on the render thread.
#[derive(Debug)]
pub(crate) struct Layer {
    pub(crate) spec: Spec,
    moving: [Moving; Property::ALL.len()],
    /// The properties whose motion's arrival the UI thread waits to hear.
    owed: [bool; Property::ALL.len()],
    /// Each property at the last frame.
    values: [f64; Property::ALL.len()],
    /// Its pixels, once made.
    pub(crate) picture: Option<Picture>,
    /// A scroll layer's rows, once made.
    pub(crate) ring: Option<Ring>,
    /// What of its scene its pixels do not show yet.
    pub(crate) stale: Damage,
    /// What of its scene changed since the last frame.
    pub(crate) changed: Damage,
    /// Whether all of it changed since the last frame.
    pub(crate) all_changed: bool,
}

impl Layer {
    /// A layer as `spec` says, its properties at their first values.
    pub(crate) fn new(spec: Spec) -> Self {
        let settle = |property: Property| property.settle(spec.size, spec.scene.scale());
        Self {
            moving: Property::ALL.map(|property| Moving::still(property.first(), settle(property))),
            owed: [false; Property::ALL.len()],
            values: Property::ALL.map(Property::first),
            spec,
            picture: None,
            ring: None,
            stale: Damage::new(),
            changed: Damage::new(),
            all_changed: true,
        }
    }

    /// Whether it draws nothing, as an element that fades with nothing in it.
    /// The rows of a scroll layer may be on their way.
    pub(crate) fn is_blank(&self) -> bool {
        self.spec.scrolling.is_none() && self.spec.scene.is_empty()
    }

    /// Its property's value at the last frame.
    pub(crate) fn value(&self, property: Property) -> f64 {
        self.values[property as usize]
    }

    /// Its scroll offset at the last frame, in whole rows.
    pub(crate) fn scroll(&self) -> i64 {
        // Whole rows, so that a row drawn once is the same pixels wherever it shows.
        libm::round(self.value(Property::Scroll)) as i64
    }

    /// It takes `spec`, whose scene changed where `changed` says, or all
    /// over. A scroll layer whose scene records other rows than before
    /// keeps what its old scene had not drawn yet, moved to the new
    /// scene's rows. It shows again where it is if a row in view is one it
    /// now has or no longer has.
    pub(crate) fn set(&mut self, spec: Spec, changed: Option<Damage>) {
        let resettle = spec.size != self.spec.size || spec.scene.scale() != self.spec.scene.scale();
        let recorded =
            |spec: &Spec| spec.scrolling.as_ref().map(|scrolling| scrolling.recorded.clone());
        if recorded(&spec) != recorded(&self.spec) {
            self.stale = self.spec.carried(&self.stale, &spec);
            self.changed = self.spec.carried(&self.changed, &spec);
            let view = self.rows_in_view();
            let has = |spec: &Spec| {
                recorded(spec).is_some_and(|rows| rows.start <= view.start && view.end <= rows.end)
            };
            self.all_changed |= !(has(&self.spec) && has(&spec));
        }
        if let (Some(ring), Some(was), Some(is)) =
            (&mut self.ring, &self.spec.scrolling, &spec.scrolling)
            && was.length != is.length
        {
            ring.forget_outside(&is.recorded);
        }
        self.spec = spec;
        if resettle {
            for property in Property::ALL {
                let settle = property.settle(self.spec.size, self.spec.scene.scale());
                let moving = &mut self.moving[property as usize];
                *moving = moving.with_settle(settle);
            }
        }
        match changed {
            Some(changed) => {
                self.stale.join(&changed);
                self.changed.join(&changed);
            }
            None => {
                self.stale = Damage::all(self.spec.size.0, self.spec.size.1);
                self.all_changed = true;
                if let Some(ring) = &mut self.ring {
                    ring.forget();
                }
            }
        }
    }

    /// Sends `property` to `target` by `motion`, from its value at `time`,
    /// at `velocity`, else as [`Moving::retarget`] does.
    pub(crate) fn animate(
        &mut self,
        property: Property,
        (motion, target, velocity, delay): (Motion, f64, Option<f64>, u64),
        time: u64,
    ) {
        let moving = &mut self.moving[property as usize];
        let sent = match velocity {
            Some(velocity) => {
                let here = moving.sample(time).value;
                Moving::new(motion, here, velocity, target, moving.settle())
            }
            None => moving.retarget(time, motion, target),
        };
        *moving = sent.with_delay(delay);
        self.owed[property as usize] = true;
    }

    /// Sets `property` to `value` at once.
    pub(crate) fn jump(&mut self, property: Property, value: f64) {
        let moving = &mut self.moving[property as usize];
        *moving = Moving::still(value, moving.settle());
        self.values[property as usize] = value;
    }

    /// Moves `property` and its motion `by` at once.
    pub(crate) fn shift(&mut self, property: Property, by: f64) {
        let moving = &mut self.moving[property as usize];
        *moving = moving.shifted(by);
        self.values[property as usize] += by;
    }

    /// Samples every property at `time`, starting the motions no frame has
    /// drawn yet there, and adds to `arrived` each property whose motion
    /// arrived now. Returns whether every one has arrived.
    pub(crate) fn sample(&mut self, time: u64, arrived: &mut Vec<Property>) -> Stir {
        let mut stir = Stir::Still;
        for (at, property) in Property::ALL.into_iter().enumerate() {
            let moving = &mut self.moving[at];
            if moving.start().is_none() {
                moving.start_at(time);
            }
            let sample = moving.sample(time);
            self.values[at] = sample.value;
            if sample.settled {
                *moving = Moving::still(sample.value, moving.settle());
                if std::mem::take(&mut self.owed[at]) {
                    arrived.push(property);
                }
            } else {
                let moves = if property == Property::Scroll { Stir::Scrolls } else { Stir::Moves };
                stir = stir.max(moves);
            }
        }
        stir
    }

    /// The scroll layer's content rows in view at the last frame.
    pub(crate) fn rows_in_view(&self) -> Range<u32> {
        let Some(scrolling) = &self.spec.scrolling else { return 0..0 };
        let top = self.scroll();
        rows_within(top, top + i64::from(self.spec.size.1), scrolling.length)
    }

    /// The scroll layer as a frame samples it.
    pub(crate) fn scrolled(&self) -> Option<Scrolled> {
        let scrolling = self.spec.scrolling.as_ref()?;
        Some(Scrolled {
            offset: self.scroll() as f64,
            view: f64::from(self.spec.size.1),
            length: f64::from(scrolling.length),
        })
    }

    /// The bytes of its pixels and rows.
    pub(crate) fn bytes(&self) -> usize {
        let pictures = self.picture.iter().chain(self.ring.iter().map(Ring::picture));
        pictures.map(Picture::capacity).sum()
    }

    /// The memory of its pixels and rows, given up.
    pub(crate) fn take_pixels(&mut self) -> [Option<Picture>; 2] {
        [self.picture.take(), self.ring.take().map(Ring::into_picture)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer() -> Layer {
        let spec = Spec {
            size: (200, 100),
            scene: Arc::new(Scene::new(2.0)),
            parent: None,
            anchor: (100.0, 50.0),
            scrolling: None,
            constraint: None,
        };
        Layer::new(spec)
    }

    const FRAME: u64 = 16_666_667;

    #[test]
    fn a_motion_starts_at_the_first_frame_that_draws_it() {
        let mut layer = layer();
        layer.animate(Property::X, (Motion::Medium, 100.0, None, 0), 0);
        assert!(
            layer.sample(50 * FRAME, &mut Vec::new()) != Stir::Still,
            "a frame drawn late still starts it at its start"
        );
        assert_eq!(layer.value(Property::X), 0.0);
        let mut settled_at = None;
        for frame in 51..80 {
            if layer.sample(frame * FRAME, &mut Vec::new()) == Stir::Still && settled_at.is_none() {
                settled_at = Some(frame);
            }
        }
        assert_eq!(layer.value(Property::X), 100.0);
        assert_eq!(settled_at, Some(60), "160 ms after its first frame");
    }

    #[test]
    fn a_new_target_starts_from_where_the_motion_is_and_a_jump_lands_at_once() {
        let mut layer = layer();
        layer.animate(Property::Opacity, (Motion::spring(0.3, 0.8), 0.0, None, 0), 0);
        layer.sample(0, &mut Vec::new());
        layer.sample(5 * FRAME, &mut Vec::new());
        let partway = layer.value(Property::Opacity);
        assert!(partway < 1.0 && partway > 0.0);
        layer.animate(Property::Opacity, (Motion::spring(0.3, 0.8), 1.0, None, 0), 5 * FRAME);
        layer.sample(5 * FRAME, &mut Vec::new());
        assert_eq!(layer.value(Property::Opacity), partway, "no jump at the new target");
        layer.jump(Property::Opacity, 0.25);
        assert_eq!(layer.sample(6 * FRAME, &mut Vec::new()), Stir::Still);
        assert_eq!(layer.value(Property::Opacity), 0.25);
    }

    #[test]
    fn each_motion_s_arrival_is_told_once_and_a_still_property_tells_none() {
        let mut layer = layer();
        layer.animate(Property::X, (Motion::Short, 10.0, None, 0), 0);
        layer.animate(Property::Opacity, (Motion::Long, 0.5, None, 0), 0);
        let mut arrived = Vec::new();
        let mut told = Vec::new();
        for frame in 0..60 {
            layer.sample(frame * FRAME, &mut arrived);
            told.extend(arrived.drain(..).map(|property| (frame, property)));
        }
        let at = |property| told.iter().filter(|(_, of)| *of == property).count();
        assert_eq!((at(Property::X), at(Property::Opacity), at(Property::Y)), (1, 1, 0));
        let x = told.iter().find(|(_, of)| *of == Property::X).map(|(frame, _)| *frame);
        let opacity = told.iter().find(|(_, of)| *of == Property::Opacity).map(|(frame, _)| *frame);
        assert!(x < opacity, "the short motion is told first: {told:?}");
    }

    #[test]
    fn a_scroll_layer_recording_other_rows_keeps_its_damage_on_the_same_content() {
        let scrolling = |start| Some(Scrolling { length: 10_000, recorded: start..start + 500 });
        let mut layer = layer();
        layer.spec.scrolling = scrolling(1_000);
        layer.stale.clear();
        layer.changed.clear();
        layer.all_changed = false;
        let mut changed = Damage::new();
        changed.add(crate::tiles::PixelRect { x: 0, y: 300, width: 10, height: 20 });
        layer.set(Spec { scrolling: scrolling(1_000), ..layer.spec.clone() }, Some(changed));
        layer.set(Spec { scrolling: scrolling(1_200), ..layer.spec.clone() }, Some(Damage::new()));
        let moved = [crate::tiles::PixelRect { x: 0, y: 100, width: 10, height: 20 }];
        assert_eq!(layer.stale.rects(), moved, "content rows 1,300 to 1,320 in the new scene");
        assert!(layer.all_changed, "rows that came or went may be in view");
    }

    #[test]
    fn a_lifted_finger_settles_from_its_own_speed() {
        let mut layer = layer();
        layer.jump(Property::Y, 40.0);
        layer.animate(Property::Y, (Motion::spring(0.4, 1.0), 0.0, Some(-2_000.0), 0), 0);
        layer.sample(0, &mut Vec::new());
        layer.sample(FRAME, &mut Vec::new());
        assert!(layer.value(Property::Y) < 40.0 - 20.0, "it carried on toward the speed");
    }

    #[test]
    fn a_change_to_all_of_a_scene_leaves_all_of_it_to_draw() {
        let mut layer = layer();
        layer.stale.clear();
        layer.all_changed = false;
        let spec = layer.spec.clone();
        let mut changed = Damage::new();
        changed.add(crate::tiles::PixelRect { x: 1, y: 2, width: 3, height: 4 });
        layer.set(spec.clone(), Some(changed.clone()));
        assert_eq!(
            (layer.stale.clone(), layer.changed.clone(), layer.all_changed),
            (changed.clone(), changed, false)
        );
        layer.set(spec, None);
        assert_eq!(layer.stale, Damage::all(200, 100));
        assert!(layer.all_changed);
    }
}
