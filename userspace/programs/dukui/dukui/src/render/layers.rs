// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layers the window's lists and scrolls draw into, and the changes
//! that keep the render thread's copy of them (sections 19.3 and 35.4).
//!
//! A list paints its rows, and a scroll its content, into a scroll layer of
//! its own, with what lies a screen around the view, rather than into the
//! window's scene; a list's section headers and the scroll bar's thumb
//! have layers that follow the scroll. The render thread moves the scroll at each frame,
//! so a coast, and the header and the thumb with it, go on while the UI
//! thread is busy. [`Layering`] keeps what it last told the render thread
//! and sends only what changed: a layer's spec when its pixels or its
//! place did, the scroll's jumps and motions as they come.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::layer::{Change, Constraint, LayerId, Property, Scrolling, Section, Spec, Track};
use dukui_render::motion::Motion;
use dukui_render::scene::Scene;

/// A list's or a scroll's layers in one paint, in device pixels.
#[derive(Clone, Debug)]
pub(crate) struct ScrollLayer {
    /// The widget's node, which keeps its layers from paint to paint.
    pub(crate) serial: u64,
    /// Where its view's top-left corner is in the window.
    pub(crate) at: (f64, f64),
    /// Its view's size.
    pub(crate) size: (u16, u16),
    /// Its rows, or its content's, from the content's row `recorded.start`.
    pub(crate) content: Arc<Scene>,
    /// The content's rows.
    pub(crate) length: u32,
    /// The rows `content` holds.
    pub(crate) recorded: Range<u32>,
    /// How the scroll moves in this frame.
    pub(crate) scroll: Scrolled,
    /// The section headers among its rows, each pinned at the view's top
    /// while its section holds it, in the content's order.
    pub(crate) headers: Vec<Follower>,
    /// The scroll bar's thumb, while the bar shows.
    pub(crate) thumb: Option<Follower>,
    /// A tick for each place on the bar's track where marks lie, in the
    /// content's order.
    pub(crate) marks: Vec<Follower>,
    /// The highlight of the section index's strip, while the list has one.
    pub(crate) index: Option<Follower>,
}

/// How a list's scroll moved since the last frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Scrolled {
    /// As the render thread moves it, or not at all.
    Kept,
    /// To this content row, at once: the wheel, a key, a finger.
    Jumped(f64),
    /// On its own: a coast or a spring that began as the fingers lifted,
    /// from the content row `from` where the render thread was last told
    /// another, else from where it is.
    Released { motion: Motion, from: Option<f64>, target: f64, velocity: f64 },
    /// It stops where the render thread has it, as a new touch stops a
    /// coast.
    Stopped,
}

/// A layer that follows a list's scroll.
#[derive(Clone, Debug)]
pub(crate) struct Follower {
    pub(crate) scene: Arc<Scene>,
    pub(crate) size: (u16, u16),
    /// Where its left edge sits, in its parent's pixels: the list's for a
    /// header, the window's for a thumb.
    pub(crate) x: f64,
    pub(crate) follows: Follows,
}

/// How a layer follows its list's scroll.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Follows {
    /// A header pinned at the top while its section, from the content's
    /// row `start` to `end`, is in view.
    Pinned { start: f64, end: f64 },
    /// The scroll bar's thumb, along its track in the window.
    Thumb(Track),
    /// A mark's tick, where the content's row `row` falls along the
    /// track in the window.
    Mark { track: Track, row: f64 },
    /// The section index's highlight, at the slot of the section in view.
    Index(Arc<[Section]>),
}

/// The layers one list was given.
#[derive(Clone, Debug)]
struct Kept {
    list: LayerId,
    /// The frame that told the scroll's latest jump or motion.
    told: u64,
    headers: Vec<LayerId>,
    thumb: Option<LayerId>,
    marks: Vec<LayerId>,
    index: Option<LayerId>,
    /// What each layer was last told, by its ID.
    specs: HashMap<LayerId, (Spec, f64, f64)>,
}

/// What the render thread holds of the window's lists' layers.
#[derive(Debug, Default)]
pub(crate) struct Layering {
    next: u32,
    /// The frames the changes were for, counted from one.
    frame: u64,
    kept: HashMap<u64, Kept>,
    order: Vec<LayerId>,
}

impl Layering {
    /// The changes that make the render thread's layers `layers`, in
    /// paint order: layers made or changed, the scrolls' moves, the layers
    /// gone, and the order when it changed.
    pub(crate) fn changes(&mut self, layers: Vec<ScrollLayer>) -> Vec<Change> {
        self.frame += 1;
        let mut changes = Vec::new();
        let mut order = Vec::new();
        let mut seen = Vec::with_capacity(layers.len());
        for layer in layers {
            seen.push(layer.serial);
            let mut kept = match self.kept.remove(&layer.serial) {
                Some(kept) => kept,
                None => Kept {
                    list: self.make_id(),
                    told: 0,
                    headers: Vec::new(),
                    thumb: None,
                    marks: Vec::new(),
                    index: None,
                    specs: HashMap::new(),
                },
            };
            let list = kept.list;
            let scrolling = Scrolling { length: layer.length, recorded: layer.recorded.clone() };
            let spec = Spec {
                size: layer.size,
                scene: Arc::clone(&layer.content),
                parent: None,
                anchor: (0.0, 0.0),
                scrolling: Some(scrolling),
                constraint: None,
            };
            set(&mut changes, &mut kept.specs, list, spec, layer.at);
            if layer.scroll != Scrolled::Kept {
                kept.told = self.frame;
            }
            match layer.scroll {
                Scrolled::Kept => {}
                Scrolled::Jumped(value) => {
                    changes.push(Change::Jump { layer: list, property: Property::Scroll, value });
                }
                Scrolled::Released { motion, from, target, velocity } => {
                    if let Some(value) = from {
                        changes.push(Change::Jump {
                            layer: list,
                            property: Property::Scroll,
                            value,
                        });
                    }
                    changes.push(Change::Animate {
                        layer: list,
                        property: Property::Scroll,
                        motion,
                        target,
                        velocity: Some(velocity),
                    });
                }
                Scrolled::Stopped => changes.push(Change::Animate {
                    layer: list,
                    property: Property::Scroll,
                    motion: Motion::Coast(dukui_render::motion::Coast::new(1.0)),
                    target: 0.0,
                    velocity: Some(0.0),
                }),
            }
            order.push(list);
            let headers = self.follow_each(&mut changes, &mut kept, layer.headers, true);
            let thumb = self.follow_thumb(&mut changes, &mut kept, layer.thumb);
            let marks = self.follow_each(&mut changes, &mut kept, layer.marks, false);
            let index = self.follow_index(&mut changes, &mut kept, layer.index);
            order.extend(headers.into_iter().chain(thumb).chain(marks).chain(index));
            self.kept.insert(layer.serial, kept);
        }
        let gone: Vec<u64> =
            self.kept.keys().copied().filter(|serial| !seen.contains(serial)).collect();
        for serial in gone {
            if let Some(kept) = self.kept.remove(&serial) {
                changes.extend(kept.specs.keys().map(|layer| Change::Remove(*layer)));
            }
        }
        if order != self.order {
            changes.push(Change::Order(order.clone()));
            self.order = order;
        }
        changes
    }

    /// The node of the list or the scroll whose scroll layer `layer` is.
    pub(crate) fn scroll_of(&self, layer: LayerId) -> Option<u64> {
        self.kept.iter().find(|(_, kept)| kept.list == layer).map(|(serial, _)| *serial)
    }

    /// The node of the list or the scroll whose scroll layer `layer` is,
    /// if the render thread had taken its latest jump or motion by the
    /// frame numbered `frame`: else a motion that arrived then is one an
    /// earlier frame started, which the scroll no longer runs.
    pub(crate) fn scroll_arrived(&self, layer: LayerId, frame: u64) -> Option<u64> {
        let (serial, kept) = self.kept.iter().find(|(_, kept)| kept.list == layer)?;
        (kept.told <= frame).then_some(*serial)
    }

    /// The number of the frame the last changes were for.
    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    fn make_id(&mut self) -> LayerId {
        self.next += 1;
        LayerId(self.next)
    }

    /// Keeps `thumb` as the layer of `kept`'s thumb, or removes the one it
    /// had. Returns its layer.
    fn follow_thumb(
        &mut self,
        changes: &mut Vec<Change>,
        kept: &mut Kept,
        thumb: Option<Follower>,
    ) -> Option<LayerId> {
        let Some(thumb) = thumb else {
            if let Some(gone) = kept.thumb.take() {
                kept.specs.remove(&gone);
                changes.push(Change::Remove(gone));
            }
            return None;
        };
        let id = *kept.thumb.get_or_insert_with(|| self.make_id());
        place_follower(changes, kept, id, thumb);
        Some(id)
    }

    /// Keeps `followers` as the layers of `kept`'s headers (`headers`) or
    /// its marks' ticks, in order: a layer for each, made or changed, and
    /// the layers of those the list no longer has removed. Returns the
    /// layers.
    fn follow_each(
        &mut self,
        changes: &mut Vec<Change>,
        kept: &mut Kept,
        followers: Vec<Follower>,
        headers: bool,
    ) -> Vec<LayerId> {
        let mut ids = std::mem::take(if headers { &mut kept.headers } else { &mut kept.marks });
        for gone in ids.split_off(followers.len().min(ids.len())) {
            kept.specs.remove(&gone);
            changes.push(Change::Remove(gone));
        }
        for (at, follower) in followers.into_iter().enumerate() {
            let id = match ids.get(at) {
                Some(id) => *id,
                None => {
                    let id = self.make_id();
                    ids.push(id);
                    id
                }
            };
            place_follower(changes, kept, id, follower);
        }
        let kept_ids = if headers { &mut kept.headers } else { &mut kept.marks };
        kept_ids.clone_from(&ids);
        ids
    }

    /// Keeps `highlight` as the layer of `kept`'s index, or removes the
    /// one it had. Returns its layer.
    fn follow_index(
        &mut self,
        changes: &mut Vec<Change>,
        kept: &mut Kept,
        highlight: Option<Follower>,
    ) -> Option<LayerId> {
        let Some(highlight) = highlight else {
            if let Some(gone) = kept.index.take() {
                kept.specs.remove(&gone);
                changes.push(Change::Remove(gone));
            }
            return None;
        };
        let id = *kept.index.get_or_insert_with(|| self.make_id());
        place_follower(changes, kept, id, highlight);
        Some(id)
    }
}

/// Tells the render thread the layer `id` is `follower`, which sits as
/// its `follows` says: a header in its list's layer, the rest in the
/// window beside the list.
fn place_follower(changes: &mut Vec<Change>, kept: &mut Kept, id: LayerId, follower: Follower) {
    let list = kept.list;
    let (parent, constraint) = match follower.follows {
        Follows::Pinned { start, end } => (Some(list), Constraint::Pinned { start, end }),
        Follows::Thumb(track) => (None, Constraint::Thumb { scroll: list, track }),
        Follows::Mark { track, row } => (None, Constraint::Mark { scroll: list, track, row }),
        Follows::Index(sections) => (None, Constraint::Index { scroll: list, sections }),
    };
    let spec = Spec {
        size: follower.size,
        scene: follower.scene,
        parent,
        anchor: (0.0, 0.0),
        scrolling: None,
        constraint: Some(constraint),
    };
    set(changes, &mut kept.specs, id, spec, (follower.x, 0.0));
}

/// Tells the render thread `layer` is `spec` at `at`, if it was told
/// otherwise last.
fn set(
    changes: &mut Vec<Change>,
    specs: &mut HashMap<LayerId, (Spec, f64, f64)>,
    layer: LayerId,
    spec: Spec,
    at: (f64, f64),
) {
    let last = specs.get(&layer);
    if !last.is_some_and(|(last, _, _)| same(last, &spec)) {
        changes.push(Change::Set { layer, spec: spec.clone(), changed: None });
    }
    let (x, y) = last.map_or((f64::NAN, f64::NAN), |(_, x, y)| (*x, *y));
    if x != at.0 {
        changes.push(Change::Jump { layer, property: Property::X, value: at.0 });
    }
    // A layer that follows a scroll has its place down the axis from it.
    if y != at.1 && spec.constraint.is_none() {
        changes.push(Change::Jump { layer, property: Property::Y, value: at.1 });
    }
    specs.insert(layer, (spec, at.0, at.1));
}

/// Whether two specs make the same layer: the same pixels, in the same
/// place among the layers.
fn same(one: &Spec, other: &Spec) -> bool {
    one.size == other.size
        && Arc::ptr_eq(&one.scene, &other.scene)
        && one.parent == other.parent
        && one.anchor == other.anchor
        && one.scrolling == other.scrolling
        && one.constraint == other.constraint
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Arc<Scene> {
        Arc::new(Scene::new(1.0))
    }

    /// A list's layers, its content `scenes.0` and its thumb `scenes.1`.
    fn list(serial: u64, scenes: &(Arc<Scene>, Arc<Scene>), scroll: Scrolled) -> ScrollLayer {
        let thumb = Follower {
            scene: Arc::clone(&scenes.1),
            size: (4, 20),
            x: 96.0,
            follows: Follows::Thumb(Track { start: 0.0, length: 100.0 }),
        };
        ScrollLayer {
            serial,
            at: (0.0, 10.0),
            size: (100, 100),
            content: Arc::clone(&scenes.0),
            length: 24_000_000,
            recorded: 0..300,
            scroll,
            headers: Vec::new(),
            thumb: Some(thumb),
            marks: Vec::new(),
            index: None,
        }
    }

    fn kinds(changes: &[Change]) -> Vec<&'static str> {
        changes
            .iter()
            .map(|change| match change {
                Change::Set { .. } => "set",
                Change::Remove(_) => "remove",
                Change::Animate { .. } => "animate",
                Change::Jump { .. } => "jump",
                Change::Order(_) => "order",
            })
            .collect()
    }

    #[test]
    fn a_list_s_first_frame_makes_its_layers_and_an_unchanged_one_sends_nothing() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let first = layering.changes(vec![list(7, &scenes, Scrolled::Kept)]);
        assert_eq!(kinds(&first), ["set", "jump", "jump", "set", "jump", "order"]);
        assert!(layering.changes(vec![list(7, &scenes, Scrolled::Kept)]).is_empty());
        let repainted = (scene(), Arc::clone(&scenes.1));
        assert_eq!(kinds(&layering.changes(vec![list(7, &repainted, Scrolled::Kept)])), ["set"]);
        assert_eq!(layering.scroll_of(LayerId(1)), Some(7));
    }

    #[test]
    fn a_scroll_s_jump_and_its_release_reach_the_render_thread_as_they_come() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)]);
        let jumped = layering.changes(vec![list(7, &scenes, Scrolled::Jumped(240.0))]);
        assert!(jumped.iter().any(|change| matches!(
            change,
            Change::Jump { property: Property::Scroll, value, .. } if *value == 240.0
        )));
        let coast = Motion::Coast(dukui_render::motion::Coast::new(0.325));
        let released =
            Scrolled::Released { motion: coast, from: None, target: 900.0, velocity: 2_000.0 };
        let flicked = layering.changes(vec![list(7, &scenes, released)]);
        assert!(flicked.iter().any(|change| matches!(
            change,
            Change::Animate { property: Property::Scroll, velocity: Some(speed), .. } if *speed == 2_000.0
        )));
        assert!(!flicked.iter().any(|change| matches!(change, Change::Jump { .. })));
        let stopped = layering.changes(vec![list(7, &scenes, Scrolled::Stopped)]);
        assert!(stopped.iter().any(|change| matches!(
            change,
            Change::Animate { property: Property::Scroll, velocity: Some(speed), .. } if *speed == 0.0
        )));
    }

    #[test]
    fn a_release_from_a_place_not_told_jumps_there_before_its_motion() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)]);
        let coast = Motion::Coast(dukui_render::motion::Coast::new(0.325));
        let released = Scrolled::Released {
            motion: coast,
            from: Some(130.0),
            target: 900.0,
            velocity: 2_000.0,
        };
        let flicked = layering.changes(vec![list(7, &scenes, released)]);
        let scrolls: Vec<&Change> = flicked
            .iter()
            .filter(|change| {
                matches!(
                    change,
                    Change::Jump { property: Property::Scroll, .. }
                        | Change::Animate { property: Property::Scroll, .. }
                )
            })
            .collect();
        assert!(matches!(
            scrolls.as_slice(),
            [Change::Jump { value, .. }, Change::Animate { .. }] if *value == 130.0
        ));
    }

    #[test]
    fn a_motion_arrives_for_a_scroll_only_from_the_frame_that_told_its_latest_move() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)]);
        assert_eq!(layering.frame(), 1);
        assert_eq!(layering.scroll_arrived(LayerId(1), 1), Some(7));
        layering.changes(vec![list(7, &scenes, Scrolled::Stopped)]);
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)]);
        assert_eq!(layering.frame(), 3);
        assert_eq!(layering.scroll_arrived(LayerId(1), 1), None, "before the stop was taken");
        assert_eq!(layering.scroll_arrived(LayerId(1), 2), Some(7));
        assert_eq!(layering.scroll_arrived(LayerId(1), 3), Some(7));
        assert_eq!(layering.scroll_arrived(LayerId(9), 3), None, "no such layer");
    }

    #[test]
    fn each_header_of_a_list_has_a_layer_in_its_list_and_one_gone_is_removed() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let header = |start: f64, end: f64| Follower {
            scene: scene(),
            size: (100, 20),
            x: 0.0,
            follows: Follows::Pinned { start, end },
        };
        let mut layer = list(7, &scenes, Scrolled::Kept);
        layer.headers = vec![header(0.0, 92.0), header(92.0, 184.0)];
        let first = layering.changes(vec![layer.clone()]);
        let pinned: Vec<LayerId> = first
            .iter()
            .filter_map(|change| match change {
                Change::Set { layer, spec, .. }
                    if matches!(spec.constraint, Some(Constraint::Pinned { .. })) =>
                {
                    assert_eq!(spec.parent, Some(LayerId(1)), "inside the list's layer");
                    Some(*layer)
                }
                _ => None,
            })
            .collect();
        assert_eq!(pinned.len(), 2, "a layer for each header");
        layer.headers.pop();
        let fewer = layering.changes(vec![layer]);
        let removed: Vec<LayerId> = fewer
            .iter()
            .filter_map(|change| match change {
                Change::Remove(layer) => Some(*layer),
                _ => None,
            })
            .collect();
        assert_eq!(removed, [pinned[1]], "the second header's layer goes");
    }

    #[test]
    fn a_list_that_leaves_the_window_takes_its_layers_with_it() {
        let mut layering = Layering::default();
        layering.changes(vec![list(7, &(scene(), scene()), Scrolled::Kept)]);
        let gone = layering.changes(Vec::new());
        assert_eq!(kinds(&gone), ["remove", "remove", "order"]);
        assert_eq!(layering.scroll_of(LayerId(1)), None);
    }
}
