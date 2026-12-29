// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layers the window's lists, scrolls and moving elements draw into,
//! and the changes that keep the render thread's copy of them (sections
//! 19.3 and 35.4).
//!
//! A list paints its rows, and a scroll its content, into a scroll layer of
//! its own, with what lies a screen around the view, rather than into the
//! window's scene; a list's section headers and the scroll bar's thumb
//! have layers that follow the scroll. The render thread moves the scroll at each frame,
//! so a coast, and the header and the thumb with it, go on while the UI
//! thread is busy. [`Layering`] keeps what it last told the render thread
//! and sends only what changed: a layer's spec when its pixels or its
//! place did, the scroll's jumps and motions as they come.
//!
//! An element whose place, offset, opacity, scale or rotation moves at the
//! window's top level is lifted into an element layer while it moves
//! ([`ElementLayer`]), its content drawn once at rest: its first frame sets
//! each property where the window last showed it and sends its motion
//! with the velocity it has there, and each new target after that is a
//! motion the render thread starts from what it shows. When every motion
//! of the layer has arrived ([`Layering::element_arrived`]) the window
//! paints the element flat again and the layer goes in the same frame.
//!
//! The layer of an element in the person's hand goes where the hand is, at
//! once ([`ElementLayer::held`]). A frame in which only the hand moved holds
//! nothing but its layers' places ([`Layering::hold`]).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::damage::Damage;
use dukui_render::layer::{Change, Constraint, LayerId, Property, Scrolling, Section, Spec, Track};
use dukui_render::motion::Motion;
use dukui_render::scene::Scene;
use dukui_render::tiles::PixelRect;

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
    /// The motion that runs now, whether the render thread was told it or
    /// not: a layer made again in the middle of a coast goes on with it.
    pub(crate) going: Option<Going>,
    /// The content row at the view's top, as the UI thread has it: where a
    /// layer made again for a scroll that was painted without one, as
    /// inside a lifted element or a stashed page, starts.
    pub(crate) offset: f64,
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

/// A motion of a scroll's content that runs already: where it comes to
/// rest, and how many device pixels a second it goes now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Going {
    pub(crate) motion: Motion,
    pub(crate) target: f64,
    pub(crate) velocity: f64,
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
    /// The rows that show moved this far down the content while the render
    /// thread moves it, which goes on from there.
    Shifted(f64),
    /// An end of the content came nearer than where the render thread takes
    /// it: once the rows that show moved `by` down it, `motion` takes it on
    /// to `target`.
    Held { by: f64, motion: Motion, target: f64 },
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

/// The properties of an element layer the render thread moves, in the
/// order [`ElementLayer::lifts`] gives them.
const LIFTED: [Property; 5] =
    [Property::X, Property::Y, Property::Opacity, Property::Scale, Property::Rotation];

/// A moving element lifted into a layer of its own in one paint, in device
/// pixels.
#[derive(Clone, Debug)]
pub(crate) struct ElementLayer {
    /// The element's node, which keeps its layer from paint to paint.
    pub(crate) serial: u64,
    /// How many scroll layers the paint made before it, which places it
    /// among them.
    pub(crate) after: usize,
    /// Its content at rest, from its layer's corner.
    pub(crate) scene: Arc<Scene>,
    /// Where its layer's corner rests in the window, in device pixels.
    pub(crate) corner: (f64, f64),
    pub(crate) size: (u16, u16),
    /// The point of its pixels it scales and turns about.
    pub(crate) anchor: (f64, f64),
    /// Its X and Y in the window, opacity, scale and rotation in radians,
    /// as [`LIFTED`] orders them.
    pub(crate) lifts: [Lift; 5],
    /// Whether the person holds it: its X and Y are where the hand has it.
    pub(crate) held: bool,
    /// How many nanoseconds its motions wait before they start.
    pub(crate) delay: u64,
}

/// One property of an element layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lift {
    /// Where it comes to rest.
    pub(crate) rest: f64,
    /// While a motion takes it there: the motion, and the value and the
    /// velocity a second it has at the time the window is drawn for.
    pub(crate) moving: Option<(Motion, f64, f64)>,
}

/// What one element layer was told.
#[derive(Clone, Debug)]
struct Told {
    layer: LayerId,
    spec: Option<Spec>,
    /// For each of [`LIFTED`]: the value it was last sent to, none before
    /// its first frame, and the frame that sent it.
    targets: [(Option<f64>, u64); 5],
    /// Which of them run a motion whose arrival the render thread has
    /// not told yet.
    owed: [bool; 5],
    /// Whether it followed the hand.
    held: bool,
}

/// How many of [`LIFTED`] the hand moves: the X and the Y.
const HELD: usize = 2;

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
    /// The element layers, by the serial of the element's node.
    lifted: HashMap<u64, Told>,
    order: Vec<LayerId>,
}

impl Layering {
    /// The changes that make the render thread's layers `layers` and
    /// `elements`, in paint order: layers made or changed, the scrolls' and
    /// the elements' moves, the layers gone, and the order when it changed.
    pub(crate) fn changes(
        &mut self,
        layers: Vec<ScrollLayer>,
        elements: Vec<ElementLayer>,
    ) -> Vec<Change> {
        self.frame += 1;
        let mut changes = Vec::new();
        let mut order = Vec::new();
        let mut seen = Vec::with_capacity(layers.len());
        let mut lifted = Vec::with_capacity(elements.len());
        let mut elements = elements.into_iter().peekable();
        for (at, layer) in layers.into_iter().enumerate() {
            while let Some(element) = elements.next_if(|element| element.after <= at) {
                lifted.push(element.serial);
                order.push(self.lift(&mut changes, element));
            }
            seen.push(layer.serial);
            self.keep_scroll(&mut changes, &mut order, layer);
        }
        for element in elements {
            lifted.push(element.serial);
            order.push(self.lift(&mut changes, element));
        }
        let gone: Vec<u64> =
            self.kept.keys().copied().filter(|serial| !seen.contains(serial)).collect();
        for serial in gone {
            if let Some(kept) = self.kept.remove(&serial) {
                changes.extend(kept.specs.keys().map(|layer| Change::Remove(*layer)));
            }
        }
        let landed: Vec<u64> =
            self.lifted.keys().copied().filter(|serial| !lifted.contains(serial)).collect();
        for serial in landed {
            if let Some(told) = self.lifted.remove(&serial) {
                changes.push(Change::Remove(told.layer));
            }
        }
        if order != self.order {
            changes.push(Change::Order(order.clone()));
            self.order = order;
        }
        changes
    }

    /// Tells the render thread of one list's or scroll's layers, and adds
    /// them to `order`.
    fn keep_scroll(
        &mut self,
        changes: &mut Vec<Change>,
        order: &mut Vec<LayerId>,
        layer: ScrollLayer,
    ) {
        let made = !self.kept.contains_key(&layer.serial);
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
        set(changes, &mut kept.specs, list, spec, layer.at);
        if made && layer.offset != 0.0 {
            // The scroll's own changes say only what moved since the last
            // frame it painted, which may have been without a layer.
            changes.push(Change::Jump {
                layer: list,
                property: Property::Scroll,
                value: layer.offset,
            });
        }
        if made
            && matches!(layer.scroll, Scrolled::Kept | Scrolled::Shifted(_) | Scrolled::Held { .. })
            && let Some(Going { motion, target, velocity }) = layer.going
        {
            kept.told = self.frame;
            changes.push(Change::Animate {
                layer: list,
                property: Property::Scroll,
                motion,
                target,
                velocity: Some(velocity),
                delay: 0,
            });
        }
        // A shift leaves the motion that was told before as the latest one.
        if !matches!(layer.scroll, Scrolled::Kept | Scrolled::Shifted(_)) {
            kept.told = self.frame;
        }
        match layer.scroll {
            Scrolled::Kept => {}
            // A layer just made starts at the offset, the shift with it.
            Scrolled::Shifted(_) | Scrolled::Held { .. } if made => {}
            Scrolled::Shifted(by) => {
                changes.push(Change::Shift { layer: list, property: Property::Scroll, by });
            }
            Scrolled::Held { by, motion, target } => {
                if by != 0.0 {
                    changes.push(Change::Shift { layer: list, property: Property::Scroll, by });
                }
                changes.push(Change::Animate {
                    layer: list,
                    property: Property::Scroll,
                    motion,
                    target,
                    velocity: None,
                    delay: 0,
                });
            }
            Scrolled::Jumped(value) => {
                changes.push(Change::Jump { layer: list, property: Property::Scroll, value });
            }
            Scrolled::Released { motion, from, target, velocity } => {
                if let Some(value) = from {
                    changes.push(Change::Jump { layer: list, property: Property::Scroll, value });
                }
                changes.push(Change::Animate {
                    layer: list,
                    property: Property::Scroll,
                    motion,
                    target,
                    velocity: Some(velocity),
                    delay: 0,
                });
            }
            Scrolled::Stopped => changes.push(Change::Animate {
                layer: list,
                property: Property::Scroll,
                motion: Motion::Coast(dukui_render::motion::Coast::new(1.0)),
                target: 0.0,
                velocity: Some(0.0),
                delay: 0,
            }),
        }
        order.push(list);
        let headers = self.follow_each(changes, &mut kept, layer.headers, true);
        let thumb = self.follow_thumb(changes, &mut kept, layer.thumb);
        let marks = self.follow_each(changes, &mut kept, layer.marks, false);
        let index = self.follow_index(changes, &mut kept, layer.index);
        order.extend(headers.into_iter().chain(thumb).chain(marks).chain(index));
        self.kept.insert(layer.serial, kept);
    }

    /// Tells the render thread of an element's layer: its spec when its
    /// pixels or its size changed, and for each property its first place
    /// and motion, or a new target. A first motion starts where the window
    /// last showed the element, at the velocity it had there; a later one
    /// starts from what the render thread shows, so a retarget never
    /// jumps. A property that no motion takes to a new place goes there
    /// at once, as under reduce motion, through an instant motion the
    /// render thread tells the arrival of as it does any other. Returns
    /// the layer.
    fn lift(&mut self, changes: &mut Vec<Change>, element: ElementLayer) -> LayerId {
        let frame = self.frame;
        let mut told = match self.lifted.remove(&element.serial) {
            Some(told) => told,
            None => Told {
                layer: self.make_id(),
                spec: None,
                targets: [(None, 0); 5],
                owed: [false; 5],
                held: false,
            },
        };
        let layer = told.layer;
        let spec = Spec {
            size: element.size,
            scene: element.scene,
            parent: None,
            anchor: element.anchor,
            scrolling: None,
            constraint: None,
        };
        if !told.spec.as_ref().is_some_and(|last| same(last, &spec)) {
            let changed = told.spec.as_ref().and_then(|last| changed(last, &spec));
            changes.push(Change::Set { layer, spec: spec.clone(), changed });
            told.spec = Some(spec);
        }
        let let_go = std::mem::replace(&mut told.held, element.held) && !element.held;
        let delay = element.delay;
        for (index, (property, lift)) in LIFTED.into_iter().zip(element.lifts).enumerate() {
            let (target, _) = told.targets[index];
            // What the hand let go flies from where the window has it, at the
            // hand's speed, which the render thread was not told.
            let first = target.is_none() || (let_go && index < HELD);
            if !first && target == Some(lift.rest) {
                continue;
            }
            match lift.moving {
                _ if element.held && index < HELD => {
                    changes.push(Change::Jump { layer, property, value: lift.rest });
                    told.owed[index] = false;
                }
                Some((motion, value, velocity)) => {
                    let velocity = first.then(|| {
                        changes.push(Change::Jump { layer, property, value });
                        velocity
                    });
                    let target = lift.rest;
                    changes.push(Change::Animate {
                        layer,
                        property,
                        motion,
                        target,
                        velocity,
                        delay,
                    });
                    told.owed[index] = true;
                }
                None if first => changes.push(Change::Jump { layer, property, value: lift.rest }),
                // A jump would end a motion the property had and tell no
                // arrival of it, and a jump that follows an animation in
                // one hand-over drops it; an instant motion is told.
                None => {
                    let motion = Motion::None;
                    let target = lift.rest;
                    changes.push(Change::Animate {
                        layer,
                        property,
                        motion,
                        target,
                        velocity: None,
                        delay: 0,
                    });
                    told.owed[index] = true;
                }
            }
            told.targets[index] = (Some(lift.rest), frame);
        }
        self.lifted.insert(element.serial, told);
        layer
    }

    /// The changes of a frame in which nothing but the hand moved: each
    /// element's layer that follows it, by the serial of its node, goes to
    /// this X and Y in the window's device pixels.
    pub(crate) fn hold(&mut self, places: &[(u64, [f64; HELD])]) -> Vec<Change> {
        self.frame += 1;
        let mut changes = Vec::with_capacity(HELD * places.len());
        for (serial, place) in places {
            let Some(told) = self.lifted.get_mut(serial) else { continue };
            for (index, value) in place.iter().copied().enumerate() {
                if told.targets[index].0 != Some(value) {
                    let (layer, property) = (told.layer, LIFTED[index]);
                    changes.push(Change::Jump { layer, property, value });
                    told.targets[index] = (Some(value), self.frame);
                }
            }
        }
        changes
    }

    /// The node of the element whose layer `layer` is, once every motion
    /// of the layer has arrived with `property`'s, as the render thread
    /// told at the frame numbered `frame`: an arrival of a motion an
    /// earlier frame sent, which a later target replaced, does not count.
    pub(crate) fn element_arrived(
        &mut self,
        layer: LayerId,
        property: Property,
        frame: u64,
    ) -> Option<u64> {
        let (serial, told) = self.lifted.iter_mut().find(|(_, told)| told.layer == layer)?;
        let index = LIFTED.iter().position(|lifted| *lifted == property)?;
        if !told.owed[index] || told.targets[index].1 > frame {
            return None;
        }
        told.owed[index] = false;
        (!told.owed.contains(&true)).then_some(*serial)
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
        let changed = last.and_then(|(last, _, _)| changed(last, &spec));
        changes.push(Change::Set { layer, spec: spec.clone(), changed });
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

/// The pixels of the scene of `spec`, of a layer that was `last`, that look
/// different: none when any may, as in a layer of another size, or whose
/// scene has none of the rows it had.
///
/// Rows that the last scene had not are different in all of their width:
/// what the render thread drew of them before is long past.
fn changed(last: &Spec, spec: &Spec) -> Option<Damage> {
    if last.size != spec.size {
        return None;
    }
    let (Some(was), Some(is)) = (&last.scrolling, &spec.scrolling) else {
        let never_scrolls = last.scrolling.is_none() && spec.scrolling.is_none();
        return never_scrolls.then(|| spec.scene.changes_from(&last.scene)).flatten();
    };
    let (was, rows) = (&was.recorded, &is.recorded);
    if was.start >= rows.end || rows.start >= was.end {
        return None;
    }
    let down = i32::try_from(i64::from(was.start) - i64::from(rows.start)).ok()?;
    let mut changed = spec.scene.changes_from_moved(&last.scene, down)?;
    for come in [rows.start..was.start, was.end..rows.end].iter().filter(|rows| !rows.is_empty()) {
        let row = |at: u32| i64::from(at) - i64::from(rows.start);
        changed.add(PixelRect::spanning(0, row(come.start), spec.size.0.into(), row(come.end)));
    }
    Some(changed)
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
mod recorded_tests;

#[cfg(test)]
mod tests {
    use dukui_render::motion::Coast;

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
            going: None,
            offset: 0.0,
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
                Change::Shift { .. } => "shift",
                Change::Order(_) => "order",
            })
            .collect()
    }

    #[test]
    fn a_list_s_first_frame_makes_its_layers_and_an_unchanged_one_sends_nothing() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let first = layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new());
        assert_eq!(kinds(&first), ["set", "jump", "jump", "set", "jump", "order"]);
        assert!(layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new()).is_empty());
        let repainted = (scene(), Arc::clone(&scenes.1));
        assert_eq!(
            kinds(&layering.changes(vec![list(7, &repainted, Scrolled::Kept)], Vec::new())),
            ["set"]
        );
        assert_eq!(layering.scroll_of(LayerId(1)), Some(7));
    }

    #[test]
    fn a_scroll_s_jump_and_its_release_reach_the_render_thread_as_they_come() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new());
        let jumped = layering.changes(vec![list(7, &scenes, Scrolled::Jumped(240.0))], Vec::new());
        assert!(jumped.iter().any(|change| matches!(
            change,
            Change::Jump { property: Property::Scroll, value, .. } if *value == 240.0
        )));
        let coast = Motion::Coast(dukui_render::motion::Coast::new(0.325));
        let released =
            Scrolled::Released { motion: coast, from: None, target: 900.0, velocity: 2_000.0 };
        let flicked = layering.changes(vec![list(7, &scenes, released)], Vec::new());
        assert!(flicked.iter().any(|change| matches!(
            change,
            Change::Animate { property: Property::Scroll, velocity: Some(speed), .. } if *speed == 2_000.0
        )));
        assert!(!flicked.iter().any(|change| matches!(change, Change::Jump { .. })));
        let stopped = layering.changes(vec![list(7, &scenes, Scrolled::Stopped)], Vec::new());
        assert!(stopped.iter().any(|change| matches!(
            change,
            Change::Animate { property: Property::Scroll, velocity: Some(speed), .. } if *speed == 0.0
        )));
    }

    #[test]
    fn a_release_from_a_place_not_told_jumps_there_before_its_motion() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new());
        let coast = Motion::Coast(dukui_render::motion::Coast::new(0.325));
        let released = Scrolled::Released {
            motion: coast,
            from: Some(130.0),
            target: 900.0,
            velocity: 2_000.0,
        };
        let flicked = layering.changes(vec![list(7, &scenes, released)], Vec::new());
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
    fn rows_that_moved_under_a_coast_shift_it_and_leave_its_arrival_awaited() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let made = layering.changes(vec![list(7, &scenes, Scrolled::Shifted(12.0))], Vec::new());
        assert!(!kinds(&made).contains(&"shift"), "a layer just made starts where it is");
        layering.changes(vec![list(7, &scenes, Scrolled::Stopped)], Vec::new());
        let shifted = layering.changes(vec![list(7, &scenes, Scrolled::Shifted(12.0))], Vec::new());
        assert!(matches!(
            shifted.as_slice(),
            [Change::Shift { layer: LayerId(1), property: Property::Scroll, by }] if *by == 12.0
        ));
        assert_eq!(layering.scroll_arrived(LayerId(1), 2), Some(7), "the motion told before it");
    }

    #[test]
    fn a_motion_arrives_for_a_scroll_only_from_the_frame_that_told_its_latest_move() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new());
        assert_eq!(layering.frame(), 1);
        assert_eq!(layering.scroll_arrived(LayerId(1), 1), Some(7));
        layering.changes(vec![list(7, &scenes, Scrolled::Stopped)], Vec::new());
        layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new());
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
        let first = layering.changes(vec![layer.clone()], Vec::new());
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
        let fewer = layering.changes(vec![layer], Vec::new());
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
        layering.changes(vec![list(7, &(scene(), scene()), Scrolled::Kept)], Vec::new());
        let gone = layering.changes(Vec::new(), Vec::new());
        assert_eq!(kinds(&gone), ["remove", "remove", "order"]);
        assert_eq!(layering.scroll_of(LayerId(1)), None);
    }

    /// An element lifted after `after` scroll layers whose X moves to 40
    /// from `from`, at `velocity`; still, it rests at 40.
    fn element(
        serial: u64,
        after: usize,
        scene: &Arc<Scene>,
        x: Option<(f64, f64)>,
    ) -> ElementLayer {
        let still = |rest| Lift { rest, moving: None };
        let moving = x.map(|(from, velocity)| (Motion::Medium, from, velocity));
        ElementLayer {
            serial,
            after,
            scene: Arc::clone(scene),
            corner: (40.0, 8.0),
            size: (20, 10),
            anchor: (10.0, 5.0),
            lifts: [Lift { rest: 40.0, moving }, still(8.0), still(1.0), still(1.0), still(0.0)],
            held: false,
            delay: 0,
        }
    }

    /// The changes of X and Y among `changes`: each jump's place, and each
    /// motion's target and the velocity it was given.
    fn places(changes: &[Change]) -> Vec<(Property, f64, Option<f64>)> {
        let of = |change: &Change| match change {
            Change::Jump { property, value, .. } => Some((*property, *value, None)),
            Change::Animate { property, target, velocity, .. } => {
                Some((*property, *target, *velocity))
            }
            _ => None,
        };
        let moves = |(property, ..): &(Property, f64, Option<f64>)| {
            matches!(property, Property::X | Property::Y)
        };
        changes.iter().filter_map(of).filter(moves).collect()
    }

    #[test]
    fn a_held_element_jumps_after_the_hand_and_flies_from_there_at_its_speed() {
        let mut layering = Layering::default();
        let content = scene();
        let in_hand = |x: f64| {
            let mut layer = element(3, 0, &content, None);
            (layer.held, layer.lifts[0].rest) = (true, x);
            vec![layer]
        };
        layering.changes(Vec::new(), in_hand(40.0));
        let moved = layering.hold(&[(3, [52.0, 8.0]), (9, [1.0, 1.0])]);
        assert_eq!(places(&moved), [(Property::X, 52.0, None)], "its Y is what it was");
        assert!(layering.changes(Vec::new(), in_hand(52.0)).is_empty(), "the paint knows it");
        let mut home = element(3, 0, &content, Some((52.0, -300.0)));
        home.delay = 7;
        let let_go = layering.changes(Vec::new(), vec![home]);
        let flight = [(Property::X, 52.0, None), (Property::X, 40.0, Some(-300.0))];
        assert_eq!(places(&let_go)[..2], flight);
        assert!(let_go.iter().any(|change| matches!(change, Change::Animate { delay: 7, .. })));
        let frame = layering.frame();
        assert_eq!(layering.element_arrived(LayerId(1), Property::X, frame), Some(3));
    }

    #[test]
    fn an_element_s_first_frame_places_it_where_it_showed_and_sends_its_motion_with_its_velocity() {
        let mut layering = Layering::default();
        let content = scene();
        let first = layering.changes(Vec::new(), vec![element(3, 0, &content, Some((0.0, 90.0)))]);
        assert_eq!(
            kinds(&first),
            ["set", "jump", "animate", "jump", "jump", "jump", "jump", "order"]
        );
        assert!(matches!(
            first[1..3],
            [
                Change::Jump { property: Property::X, value: from, .. },
                Change::Animate { property: Property::X, target, velocity: Some(speed), .. },
            ] if from == 0.0 && target == 40.0 && speed == 90.0
        ));
        let moved_on = element(3, 0, &content, Some((22.0, 50.0)));
        assert!(
            layering.changes(Vec::new(), vec![moved_on]).is_empty(),
            "the render thread runs it"
        );
    }

    #[test]
    fn an_element_s_new_target_starts_from_what_the_render_thread_shows() {
        let mut layering = Layering::default();
        let content = scene();
        layering.changes(Vec::new(), vec![element(3, 0, &content, Some((0.0, 0.0)))]);
        let mut retarget = element(3, 0, &content, Some((12.0, 70.0)));
        retarget.lifts[0].rest = -30.0;
        let changes = layering.changes(Vec::new(), vec![retarget]);
        assert!(
            matches!(
                changes.as_slice(),
                [Change::Animate { property: Property::X, target, velocity: None, .. }]
                    if *target == -30.0
            ),
            "{changes:?}"
        );
        let mut at_once = element(3, 0, &content, None);
        at_once.lifts[0].rest = 5.0;
        let changes = layering.changes(Vec::new(), vec![at_once]);
        assert!(
            matches!(
                changes.as_slice(),
                [Change::Animate {
                    property: Property::X,
                    motion: Motion::None,
                    target,
                    velocity: None,
                    ..
                }] if *target == 5.0
            ),
            "under reduce motion a new target is an instant motion: {changes:?}"
        );
    }

    #[test]
    fn a_scroll_layer_made_again_starts_where_the_ui_thread_has_the_scroll() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let mut scrolled = list(7, &scenes, Scrolled::Kept);
        scrolled.offset = 120.0;
        layering.changes(vec![scrolled.clone()], Vec::new());
        // Painted flat in a lifted element: its layer goes.
        layering.changes(Vec::new(), Vec::new());
        let again = layering.changes(vec![scrolled], Vec::new());
        assert!(
            again.iter().any(|change| matches!(
                change,
                Change::Jump { property: Property::Scroll, value, .. } if *value == 120.0
            )),
            "{again:?}"
        );
    }

    #[test]
    fn a_scroll_layer_made_again_in_the_middle_of_a_coast_goes_on_with_it() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let mut coasting = list(7, &scenes, Scrolled::Kept);
        coasting.going =
            Some(Going { motion: Motion::Coast(Coast::new(0.3)), target: 900.0, velocity: 400.0 });
        let animates = |changes: &[Change]| {
            changes.iter().any(|change| {
                matches!(
                    change,
                    Change::Animate { property: Property::Scroll, target, velocity, .. }
                        if *target == 900.0 && *velocity == Some(400.0)
                )
            })
        };
        assert!(animates(&layering.changes(vec![coasting.clone()], Vec::new())), "a layer made");
        let kept = layering.changes(vec![coasting], Vec::new());
        assert!(!animates(&kept), "one that is there coasts by itself: {kept:?}");
    }

    #[test]
    fn an_element_arrives_once_every_motion_it_was_sent_last_has_arrived() {
        let mut layering = Layering::default();
        let content = scene();
        let mut both = element(3, 0, &content, Some((0.0, 0.0)));
        both.lifts[2] = Lift { rest: 1.0, moving: Some((Motion::Medium, 0.0, 0.0)) };
        layering.changes(Vec::new(), vec![both.clone()]);
        let layer = LayerId(1);
        assert_eq!(
            layering.element_arrived(layer, Property::X, 1),
            None,
            "its opacity still moves"
        );
        both.lifts[2].rest = 0.5;
        layering.changes(Vec::new(), vec![both]);
        assert_eq!(
            layering.element_arrived(layer, Property::Opacity, 1),
            None,
            "the fade the second frame replaced"
        );
        assert_eq!(layering.element_arrived(layer, Property::Opacity, 2), Some(3));
        assert_eq!(layering.element_arrived(layer, Property::Opacity, 2), None, "told once");
        assert_eq!(layering.element_arrived(LayerId(9), Property::X, 2), None, "no such layer");
    }

    #[test]
    fn element_layers_take_their_place_among_scroll_layers_and_go_when_no_paint_lifts_them() {
        let mut layering = Layering::default();
        let scenes = (scene(), scene());
        let content = scene();
        let changes = layering.changes(
            vec![list(7, &scenes, Scrolled::Kept)],
            vec![element(3, 0, &content, None), element(4, 1, &content, None)],
        );
        let Some(Change::Order(order)) = changes.last() else { panic!("an order: {changes:?}") };
        // The first element's layer, the list's and its thumb's, the second element's.
        assert_eq!(order, &[LayerId(1), LayerId(2), LayerId(3), LayerId(4)]);
        let gone = layering.changes(vec![list(7, &scenes, Scrolled::Kept)], Vec::new());
        assert_eq!(kinds(&gone), ["remove", "remove", "order"]);
        assert!(gone.iter().any(|change| matches!(change, Change::Remove(LayerId(1)))));
        assert!(gone.iter().any(|change| matches!(change, Change::Remove(LayerId(4)))));
    }
}
