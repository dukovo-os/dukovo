// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where two recordings of a layer differ: the pixels a frame has to draw
//! again, read from the scenes and not guessed from what the app changed.
//!
//! The items of both scenes are walked in drawing order and matched, each
//! with an equal one of the other scene, never across an earlier match. A
//! pixel that no unmatched item touches is then drawn by the same items in
//! the same order in both, so it is the same, whichever way the items were
//! matched. A better match only damages less. A group is matched with a
//! group that does the same to its contents, whose own items are then
//! walked in the same way.

use std::sync::Arc;
use std::vec::Vec;

use vello_common::paint::{Image, ImageSource};

use super::sides::Sides;
use super::{Bounds, Brush, Fill, Geometry, Group, GroupKind, Item, Posed, Scene, Shadow};
use crate::damage::{Damage, Spots};
use crate::glyph::Run;
use crate::live::LiveScene;
use crate::tiles::PixelRect;

/// How many items may have come and gone at one place for the walk to find
/// where the scenes go on alike.
const LOOK_AHEAD: usize = 32;

/// How many such places the walk passes before it takes the rest of the
/// scenes as changed: far more than the rectangles a damage keeps apart.
const MOST_PLACES: usize = 64;

/// How far apart, in pixels, two edges may be that are one but for the
/// rounding of the sums they come from.
const ROUNDING: f64 = 1e-6;

impl Scene {
    /// The pixels where it may look different from `last`: none when they
    /// were recorded at different scales, where any may.
    #[must_use]
    pub fn changes_from(&self, last: &Scene) -> Option<Damage> {
        self.changes_from_moved(last, 0)
    }

    /// The pixels where it may look different from `last` with all of it
    /// `down` pixels further down, as [`Scene::changes_from`] has them: a
    /// list's rows recorded from a row further up are the same rows. What
    /// is not told to be the same there counts as changed.
    #[must_use]
    pub fn changes_from_moved(&self, last: &Scene, down: i32) -> Option<Damage> {
        if self.scale.to_bits() != last.scale.to_bits() {
            return None;
        }
        let mut damage = Damage::new();
        let mut found = Changes { marks: &mut damage, places: MOST_PLACES, by: (0, 0), down };
        found.walk(Members::of(last.items()), Members::of(self.items()), None);
        Some(damage)
    }

    /// Marks in `spots` the pixels where it may look different from `last`,
    /// each thing's own, for a scene of many that move. Returns whether it
    /// could tell: not when the two were recorded at different scales.
    #[must_use]
    pub fn spots_from(&self, last: &Scene, spots: &mut Spots) -> bool {
        let alike = self.scale.to_bits() == last.scale.to_bits();
        if alike {
            let mut found = Changes { marks: spots, places: MOST_PLACES, by: (0, 0), down: 0 };
            found.walk(Members::of(last.items()), Members::of(self.items()), None);
        }
        alike
    }

    /// Marks the pixels where it looks different once the live scene `live`,
    /// which showed `was`, shows `is`.
    pub(crate) fn mark_live(
        &self,
        live: &LiveScene,
        (was, is): (&Scene, &Scene),
        marks: &mut dyn Marks,
    ) {
        if !self.has_live {
            return;
        }
        // The groups that the walk is inside, each with where it ends, how
        // far what is around it is moved, and what is redrawn whole around it.
        let mut inside: Vec<(usize, (i32, i32), Option<Bounds>)> = Vec::new();
        let (mut by, mut whole) = ((0, 0), None);
        for (index, item) in self.items().iter().enumerate() {
            while let Some((_, around, whole_around)) = inside.pop_if(|(end, ..)| index > *end) {
                (by, whole) = (around, whole_around);
            }
            match item {
                Item::Begin(group) => {
                    inside.push((group.end, by, whole));
                    match group.kind {
                        // A pixel that changes in it changes those around it.
                        GroupKind::Blur { .. } => {
                            whole = whole.or(Some(group.bounds.shifted(by.0, by.1)));
                        }
                        GroupKind::Moved { by: (x, y) } => {
                            by = (by.0.saturating_add(x), by.1.saturating_add(y));
                        }
                        _ => {}
                    }
                }
                Item::Live(placed, bounds) if placed.live.is(live) => {
                    let alike = was.scale.to_bits() == is.scale.to_bits();
                    match placed.moved().filter(|_| alike && whole.is_none()) {
                        Some((x, y)) => {
                            let within = bounds.shifted(by.0, by.1);
                            let by = (by.0.saturating_add(x), by.1.saturating_add(y));
                            let mut found =
                                Changes { marks: &mut *marks, places: MOST_PLACES, by, down: 0 };
                            let (was, is) = (Members::of(was.items()), Members::of(is.items()));
                            found.walk(was, is, Some(within));
                        }
                        None => {
                            let changed = whole.unwrap_or(bounds.shifted(by.0, by.1));
                            marks.mark(None, Some(changed.into()));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Where the pixels that changed are kept.
pub(crate) trait Marks {
    /// Marks the pixels something was on and those it is on now.
    fn mark(&mut self, was: Option<Touched<'_>>, is: Option<Touched<'_>>);
}

/// The pixels something can touch.
#[derive(Clone, Copy)]
pub(crate) struct Touched<'i> {
    bounds: Bounds,
    /// What tells which of them it doesn't, and how far that is moved.
    sides: Option<(Sides<'i>, (i32, i32))>,
}

impl From<Bounds> for Touched<'_> {
    fn from(bounds: Bounds) -> Self {
        Touched { bounds, sides: None }
    }
}

impl Marks for Damage {
    fn mark(&mut self, was: Option<Touched<'_>>, is: Option<Touched<'_>>) {
        match (was.map(|was| was.bounds), is.map(|is| is.bounds)) {
            // One rectangle where two would overlap, as few are kept.
            (Some(was), Some(is)) if was.meets(is) => self.add(pixels_of(was.union(is))),
            (was, is) => was.into_iter().chain(is).for_each(|bounds| self.add(pixels_of(bounds))),
        }
    }
}

impl Marks for Spots {
    fn mark(&mut self, was: Option<Touched<'_>>, is: Option<Touched<'_>>) {
        for Touched { bounds, sides } in was.into_iter().chain(is) {
            match sides {
                Some((sides, by)) if !bounds.is_empty() => {
                    sides.bands(bounds, by, |band| self.add(pixels_of(band)));
                }
                _ => self.add(pixels_of(bounds)),
            }
        }
    }
}

/// The pixels of `bounds` that a rectangle can name.
fn pixels_of(bounds: Bounds) -> PixelRect {
    let Bounds { x0, y0, x1, y1 } = bounds;
    PixelRect::spanning(x0.into(), y0.into(), x1.into(), y1.into())
}

/// An item of a scene, or a group with all it holds, which begins at `at`.
#[derive(Clone, Copy)]
struct Member<'s> {
    items: &'s [Item],
    at: usize,
}

impl<'s> Member<'s> {
    fn item(self) -> &'s Item {
        &self.items[self.at]
    }

    /// Where the next one begins.
    fn after(self) -> usize {
        match self.item() {
            Item::Begin(group) => group.end + 1,
            _ => self.at + 1,
        }
    }

    /// Whether it is the same thing as `other`, whatever it draws now: the
    /// part known by the same number, or the same sprite.
    fn known(self, other: Member<'_>) -> bool {
        match (self.item(), other.item()) {
            (Item::Sprite(one, _), Item::Sprite(other, _)) => one.sprite.is(&other.sprite),
            (Item::Begin(one), Item::Begin(other)) => match (&one.kind, &other.kind) {
                (GroupKind::Part { id }, GroupKind::Part { id: other }) => id == other,
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether it draws, `down` pixels further down, what `other` does.
    fn alike(self, other: Member<'_>, down: i32) -> bool {
        let own = &self.items[self.at..self.after()];
        let others = &other.items[other.at..other.after()];
        let ([first, own @ ..], [other, others @ ..]) = (own, others) else { return false };
        own.len() == others.len()
            && same_moved(first, other, down)
            && own.iter().zip(others).all(|(one, other)| same(one, other))
    }
}

/// The items of a scene, or of a group in it, that are not walked yet.
#[derive(Clone, Copy)]
struct Members<'s> {
    items: &'s [Item],
    at: usize,
    stop: usize,
}

impl<'s> Members<'s> {
    fn of(items: &'s [Item]) -> Members<'s> {
        Members { items, at: 0, stop: items.len() }
    }

    /// Those inside `group`, which begins at `at` of `items`.
    fn inside(items: &'s [Item], at: usize, group: &Group) -> Members<'s> {
        Members { items, at: at + 1, stop: group.end }
    }

    /// Those before the first of `later`, which are the last of its.
    fn until(self, later: Members<'s>) -> Members<'s> {
        Members { stop: later.at, ..self }
    }
}

impl<'s> Iterator for Members<'s> {
    type Item = Member<'s>;

    fn next(&mut self) -> Option<Member<'s>> {
        let next = (self.at < self.stop).then_some(Member { items: self.items, at: self.at })?;
        self.at = next.after();
        Some(next)
    }
}

/// What a walk has found.
struct Changes<'m> {
    marks: &'m mut dyn Marks,
    /// How many more places it looks for.
    places: usize,
    /// How far the groups that the walk is inside move what they hold.
    by: (i32, i32),
    /// How far down the members of the old scene are to be moved: those of
    /// no group, and else none.
    down: i32,
}

impl Changes<'_> {
    /// Adds the differences between `old` and `new`, which touch no pixel
    /// outside `within`, where the groups around them have moved it, if they
    /// are in a group.
    fn walk(&mut self, mut old: Members<'_>, mut new: Members<'_>, within: Option<Bounds>) {
        loop {
            let (after_old, after_new) = (old, new);
            match (old.next(), new.next()) {
                (Some(was), Some(is)) if was.alike(is, self.down) => {}
                (Some(was), Some(is)) if was.known(is) => self.pair(Some(was), Some(is), within),
                (None, None) => return,
                _ => {
                    let (old_goes_on, new_goes_on) = self.goes_on(after_old, after_new);
                    let gone = after_old.until(old_goes_on);
                    let come = after_new.until(new_goes_on);
                    self.differ(gone, come, within);
                    (old, new) = (old_goes_on, new_goes_on);
                }
            }
        }
    }

    /// Where `old` and `new`, whose first differ, go on alike: past the
    /// fewest items of both, or at their ends when that is not near.
    fn goes_on<'o, 'n>(
        &mut self,
        old: Members<'o>,
        new: Members<'n>,
    ) -> (Members<'o>, Members<'n>) {
        let ends = (Members { at: old.stop, ..old }, Members { at: new.stop, ..new });
        let Some(places) = self.places.checked_sub(1) else { return ends };
        self.places = places;
        let was: Vec<Member<'_>> = old.take(LOOK_AHEAD).collect();
        let is: Vec<Member<'_>> = new.take(LOOK_AHEAD).collect();
        for passed in 1..LOOK_AHEAD {
            for gone in 0..=passed {
                if let (Some(one), Some(other)) = (was.get(gone), is.get(passed - gone))
                    && (one.known(*other) || one.alike(*other, self.down))
                {
                    return (Members { at: one.at, ..old }, Members { at: other.at, ..new });
                }
            }
        }
        ends
    }

    /// Adds the pixels of `gone` and of `come`, between which nothing but
    /// groups can match.
    fn differ(&mut self, mut gone: Members<'_>, mut come: Members<'_>, within: Option<Bounds>) {
        loop {
            let (was, is) = (gone.next(), come.next());
            if was.is_none() && is.is_none() {
                return;
            }
            self.pair(was, is, within);
        }
    }

    /// Adds the pixels of `was` and of `is`, which differ: of two groups that
    /// do the same to what they hold, only where that does.
    fn pair<'i>(
        &mut self,
        was: Option<Member<'i>>,
        is: Option<Member<'i>>,
        within: Option<Bounds>,
    ) {
        if let (Some(was), Some(is)) = (was, is)
            && let (Item::Begin(before), Item::Begin(after)) = (was.item(), is.item())
            && self.places > 0
            && keeps_places(&before.kind, &after.kind, self.down)
        {
            let (around, down) = (self.by, std::mem::take(&mut self.down));
            let both = before.bounds.shifted(0, down).union(after.bounds);
            let both = both.shifted(around.0, around.1);
            let within = within.map_or(both, |within| within.intersect(both));
            if let GroupKind::Moved { by: (x, y) } = after.kind {
                self.by = (around.0.saturating_add(x), around.1.saturating_add(y));
            }
            let old = Members::inside(was.items, was.at, before);
            self.walk(old, Members::inside(is.items, is.at, after), Some(within));
            (self.by, self.down) = (around, down);
            return;
        }
        let touched = |item: &'i Item, down: i32| {
            let by = (self.by.0, self.by.1.saturating_add(down));
            let bounds = item.bounds().shifted(by.0, by.1);
            let bounds = within.map_or(bounds, |within| bounds.intersect(within));
            Touched { bounds, sides: item.sides().map(|sides| (sides, by)) }
        };
        let was = was.map(|member| touched(member.item(), self.down));
        let is = is.map(|member| touched(member.item(), 0));
        self.marks.mark(was, is);
    }
}

/// Whether groups of the two kinds do the same to their contents, the first
/// `down` pixels further down, and each pixel of those counts for that pixel
/// alone: a blur's do not.
fn keeps_places(one: &GroupKind, other: &GroupKind, down: i32) -> bool {
    !matches!(one, GroupKind::Blur { .. }) && same_kind_moved(one, other, down)
}

/// Whether `one` draws, `down` pixels further down, what `other` does, as
/// far as that is told: of a group whose contents are the same, and of a
/// rectangle in one color.
fn same_moved(one: &Item, other: &Item, down: i32) -> bool {
    if down == 0 {
        return same(one, other);
    }
    match (one, other) {
        (Item::Fill(one, _), Item::Fill(other, _)) => {
            let (Geometry::Rect(place), Geometry::Rect(at)) = (&one.geometry, &other.geometry)
            else {
                return false;
            };
            let off = [
                place.x0 - at.x0,
                place.x1 - at.x1,
                place.y0 + f64::from(down) - at.y0,
                place.y1 + f64::from(down) - at.y1,
            ];
            off.iter().all(|off| off.abs() < ROUNDING)
                && matches!(
                    (&one.brush, &other.brush),
                    (Brush::Solid(one), Brush::Solid(other)) if one.components == other.components
                )
        }
        (Item::Begin(one), Item::Begin(other)) => same_kind_moved(&one.kind, &other.kind, down),
        _ => false,
    }
}

/// Whether a group of the kind `one` does to what it holds, `down` pixels
/// further down, what one of the kind `other` does.
fn same_kind_moved(one: &GroupKind, other: &GroupKind, down: i32) -> bool {
    match (one, other) {
        (GroupKind::Moved { by: (x, y) }, GroupKind::Moved { by }) => {
            (*x, y.saturating_add(down)) == *by
        }
        _ => down == 0 && same_kind(one, other),
    }
}

/// Whether two items draw the same. Two groups do if they do the same to
/// their contents, which are items of their own.
fn same(one: &Item, other: &Item) -> bool {
    match (one, other) {
        (Item::Fill(one, _), Item::Fill(other, _)) => same_fill(one, other),
        (Item::Glyphs(one, _), Item::Glyphs(other, _)) => same_run(one, other),
        (Item::Shadow(one, _), Item::Shadow(other, _)) => {
            let Shadow { geometry, color, sigma } = one;
            same_geometry(geometry, &other.geometry)
                && color.components == other.color.components
                && *sigma == other.sigma
        }
        (Item::Sprite(one, _), Item::Sprite(other, _)) => {
            let Posed { sprite, to_scene, factors, light } = one;
            sprite.is(&other.sprite)
                && *to_scene == other.to_scene
                && *factors == other.factors
                && *light == other.light
        }
        // What it shows is told to the composer, which knows both of its scenes.
        (Item::Live(one, _), Item::Live(other, _)) => one.same(other),
        (Item::Begin(one), Item::Begin(other)) => same_kind(&one.kind, &other.kind),
        (Item::End, Item::End) => true,
        _ => false,
    }
}

fn same_kind(one: &GroupKind, other: &GroupKind) -> bool {
    match (one, other) {
        (GroupKind::Clip(one), GroupKind::Clip(other)) => same_geometry(one, other),
        (
            GroupKind::Layer { opacity, blend, mask },
            GroupKind::Layer { opacity: other_opacity, blend: other_blend, mask: other_mask },
        ) => {
            let masks = match (mask, other_mask) {
                (Some(one), Some(other)) => same_fill(one, other),
                (one, other) => one.is_none() && other.is_none(),
            };
            opacity == other_opacity && blend == other_blend && masks
        }
        (GroupKind::Blur { sigma }, GroupKind::Blur { sigma: other }) => sigma == other,
        (GroupKind::Moved { by }, GroupKind::Moved { by: other }) => by == other,
        (GroupKind::Part { id }, GroupKind::Part { id: other }) => id == other,
        // Each kind is named, so that a new one has to say how it is told
        // apart: one that is never the same is drawn anew in every frame.
        (
            GroupKind::Clip(_)
            | GroupKind::Layer { .. }
            | GroupKind::Blur { .. }
            | GroupKind::Moved { .. }
            | GroupKind::Part { .. },
            _,
        ) => false,
    }
}

fn same_fill(one: &Fill, other: &Fill) -> bool {
    let Fill { geometry, rule, brush } = one;
    *rule == other.rule
        && same_geometry(geometry, &other.geometry)
        && match (brush, &other.brush) {
            (Brush::Solid(one), Brush::Solid(other)) => one.components == other.components,
            (Brush::Gradient(one, at), Brush::Gradient(other, other_at)) => {
                at == other_at && (Arc::ptr_eq(one, other) || one == other)
            }
            (Brush::Image(one, at), Brush::Image(other, other_at)) => {
                at == other_at && same_image(one, other)
            }
            _ => false,
        }
}

fn same_geometry(one: &Geometry, other: &Geometry) -> bool {
    match (one, other) {
        (Geometry::Rect(one), Geometry::Rect(other)) => one == other,
        (Geometry::Path(one), Geometry::Path(other)) => {
            Arc::ptr_eq(one, other) || one.elements() == other.elements()
        }
        _ => false,
    }
}

/// Whether two images are the same: the same pixels in memory, as those of
/// another copy are too many to compare.
fn same_image(one: &Image, other: &Image) -> bool {
    let (ImageSource::Pixmap(pixels), ImageSource::Pixmap(others)) = (&one.image, &other.image)
    else {
        return false;
    };
    Arc::ptr_eq(pixels, others) && one.sampler == other.sampler
}

fn same_run(one: &Run, other: &Run) -> bool {
    let Run { font, size, coords, glyphs, one_position, color, antialias, spelled: _ } = one;
    *font == other.font
        && *size == other.size
        && *coords == other.coords
        && *one_position == other.one_position
        && color.components == other.color.components
        && *antialias == other.antialias
        && *glyphs == other.glyphs
}

#[cfg(test)]
mod tests;
