// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which of a window's buffers a frame goes into, and what each lacks of
//! the last frame: the rules of section 35.3 of the design, kept apart
//! from the memory and the protocol so that every presenter keeps the
//! same ones and the tests read them alone.
//!
//! A window has up to [`MOST`] buffers, each in a slot of its own. A
//! frame takes a free buffer of its size; a free buffer cut from memory
//! large enough (the resize reserve) is cut again at the new size; else
//! a free one is made anew, and a third only while the window server
//! holds both others. A buffer that was not written for a frame is
//! behind by what that frame changed, kept as one band of rows, since a
//! buffer's rows lie one after another and a band is one copy.

use std::ops::Range;

use crate::Rect;
use crate::present::{Held, LARGEST, stride_of};

/// The most buffers a window has: two, and a third while the window
/// server holds both.
pub const MOST: usize = 3;

/// The size of a memory page, which a buffer's memory is a whole number
/// of.
pub const PAGE: usize = 4096;

/// The rows of a buffer that are older than the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stale {
    /// None: the buffer holds the last frame.
    #[default]
    Nothing,
    /// From the first row up to the one before `end`.
    Rows {
        /// The first row.
        first: u32,
        /// One past the last row.
        end: u32,
    },
    /// Every row: the buffer was just made or cut, or was not written
    /// for a frame that says nothing of what it changed.
    All,
}

impl Stale {
    /// What is stale with the rows of `rows` too.
    fn with(self, rows: &Range<u32>) -> Stale {
        if rows.is_empty() {
            return self;
        }
        match self {
            Stale::Nothing => Stale::Rows { first: rows.start, end: rows.end },
            Stale::Rows { first, end } => {
                Stale::Rows { first: first.min(rows.start), end: end.max(rows.end) }
            }
            Stale::All => Stale::All,
        }
    }

    /// The rows it names, of a buffer `height` rows tall.
    #[must_use]
    pub fn rows(self, height: u32) -> Range<u32> {
        match self {
            Stale::Nothing => 0..0,
            Stale::Rows { first, end } => first.min(height)..end.min(height),
            Stale::All => 0..height,
        }
    }
}

/// The band of rows `damage` touches, of a frame `height` rows tall:
/// all of them when it names nothing.
#[must_use]
pub fn damaged_rows(damage: &[Rect], height: u32) -> Range<u32> {
    if damage.is_empty() {
        return 0..height;
    }
    let rows = damage.iter().filter(|rect| rect.width > 0 && rect.height > 0);
    let first = rows.clone().map(|rect| rect.y).min().unwrap_or(0);
    let end = rows.map(|rect| rect.y.saturating_add(rect.height)).max().unwrap_or(0);
    first.min(height)..end.min(height)
}

/// The shape of a buffer: its size in pixels, its row's bytes, and the
/// bytes of the memory it is cut from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Its width and height in pixels.
    pub size: (u32, u32),
    /// The bytes of a row.
    pub stride: usize,
    /// The bytes of its memory: a whole number of pages, at least
    /// `stride` times its height.
    pub memory: usize,
}

impl Shape {
    /// The shape a buffer of `size` takes: its own stride and memory, or,
    /// while a resize reserves for `screen`, that screen's stride and
    /// height where they are larger, so that every size up to the
    /// screen's is cut from the same memory (section 35.5). A screen with
    /// a side past [`LARGEST`] reserves nothing.
    #[must_use]
    pub fn of(size: (u32, u32), screen: Option<(u32, u32)>) -> Shape {
        let screen = screen.filter(|(across, down)| *across <= LARGEST && *down <= LARGEST);
        let (width, height) =
            screen.map_or(size, |(across, down)| (size.0.max(across), size.1.max(down)));
        let stride = stride_of(width);
        let memory = (stride * height as usize).next_multiple_of(PAGE).max(PAGE);
        Shape { size, stride, memory }
    }

    /// The bytes of its rows.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.stride * self.size.1 as usize
    }

    /// Whether a buffer of this shape's memory may be cut again as
    /// `wanted`: the same stride and the same memory, as every size a
    /// resize reserve holds shares.
    fn fits(&self, wanted: &Shape) -> bool {
        self.stride == wanted.stride && self.memory == wanted.memory
    }
}

/// What the window server and the window each know of one buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    shape: Shape,
    /// The window server holds it: it shows it, or will.
    held: bool,
    stale: Stale,
}

/// Where a frame goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Into the buffer of this slot as it is.
    Use(usize),
    /// Into the buffer of this slot, cut again from its memory at the
    /// frame's size.
    Recut(usize),
    /// Into a buffer made in this slot, after the one there, if any, is
    /// dropped.
    Make(usize),
    /// Nowhere yet: the window server holds every buffer.
    Wait,
}

/// A window's buffers, by slot, as the rules of the module's text see
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    entries: [Option<Entry>; MOST],
    /// The slot of the newest frame committed into one of these buffers,
    /// while it holds that frame.
    newest: Option<usize>,
}

impl Ledger {
    /// Where a frame of `wanted`'s shape goes.
    #[must_use]
    pub fn choose(&self, wanted: &Shape) -> Choice {
        let free = |slot: &usize| self.entries[*slot].is_some_and(|entry| !entry.held);
        let shape = |slot: usize| self.entries[slot].map(|entry| entry.shape);
        if let Some(slot) = (0..MOST).filter(free).find(|slot| shape(*slot) == Some(*wanted)) {
            return Choice::Use(slot);
        }
        if let Some(slot) =
            (0..MOST).filter(free).find(|slot| shape(*slot).is_some_and(|had| had.fits(wanted)))
        {
            return Choice::Recut(slot);
        }
        // A free buffer of another shape is made anew before an empty
        // slot is taken, so a third buffer is made only while the window
        // server holds both others.
        let empty = (0..MOST).find(|slot| self.entries[*slot].is_none());
        match (0..MOST).find(free).or(empty) {
            Some(slot) => Choice::Make(slot),
            None => Choice::Wait,
        }
    }

    /// Notes that the buffer of `slot` has `shape` now: every row of it
    /// is stale. For [`Choice::Recut`] and [`Choice::Make`].
    pub fn shaped(&mut self, slot: usize, shape: Shape) {
        self.entries[slot] = Some(Entry { shape, held: false, stale: Stale::All });
        if self.newest == Some(slot) {
            self.newest = None;
        }
    }

    /// The rows of the buffer of `slot` that are older than the last
    /// frame.
    #[must_use]
    pub fn behind(&self, slot: usize) -> Range<u32> {
        self.entries[slot].map_or(0..0, |entry| entry.stale.rows(entry.shape.size.1))
    }

    /// The slot of the newest frame, if a buffer of `shape` holds it,
    /// other than `slot`: the one a buffer behind catches up from.
    #[must_use]
    pub fn last_for(&self, slot: usize, shape: &Shape) -> Option<usize> {
        let newest = self.newest.filter(|newest| *newest != slot)?;
        let entry = self.entries[newest]?;
        (entry.shape.size == shape.size && entry.shape.stride == shape.stride).then_some(newest)
    }

    /// Notes that the buffer of `slot` caught up with the newest frame.
    pub fn caught_up(&mut self, slot: usize) {
        if let Some(entry) = &mut self.entries[slot] {
            entry.stale = Stale::Nothing;
        }
    }

    /// The rows of the buffer of `slot` that a frame which changed
    /// `damage` (all of it when it names nothing) writes or that are
    /// behind: what a presenter that draws into a picture writes into the
    /// buffer before it sends the frame.
    #[must_use]
    #[cfg(any(target_os = "radix", feature = "wayland", test))]
    pub fn to_send(&self, slot: usize, damage: &[Rect]) -> Range<u32> {
        let Some(entry) = &self.entries[slot] else { return 0..0 };
        let height = entry.shape.size.1;
        entry.stale.with(&damaged_rows(damage, height)).rows(height)
    }

    /// Notes that the frame in the buffer of `slot`, which changed
    /// `damage` (all of it when it names nothing), went to the window
    /// server: the buffer is held and holds the newest frame, and every
    /// other buffer is behind by what the frame changed, or by all of it
    /// if it is of another size.
    pub fn send(&mut self, slot: usize, damage: &[Rect]) {
        let Some(entry) = &mut self.entries[slot] else { return };
        let size = entry.shape.size;
        let changed = damaged_rows(damage, size.1);
        entry.held = true;
        entry.stale = Stale::Nothing;
        for (other, entry) in self.entries.iter_mut().enumerate() {
            if other != slot
                && let Some(entry) = entry
            {
                entry.stale =
                    if entry.shape.size == size { entry.stale.with(&changed) } else { Stale::All };
            }
        }
        self.newest = Some(slot);
    }

    /// Notes that a frame went to the window server in a buffer that is
    /// none of these, as a frame of one color does: they all lack it.
    pub fn sent_elsewhere(&mut self) {
        for entry in self.entries.iter_mut().flatten() {
            entry.stale = Stale::All;
        }
        self.newest = None;
    }

    /// Notes that the window server let go of the buffer of `slot`.
    pub fn released(&mut self, slot: usize) {
        if let Some(entry) = &mut self.entries[slot] {
            entry.held = false;
        }
    }

    /// Notes that the buffer of `slot` is dropped.
    pub fn dropped(&mut self, slot: usize) {
        self.entries[slot] = None;
        if self.newest == Some(slot) {
            self.newest = None;
        }
    }

    /// The slots of the buffers the window server does not hold.
    #[must_use]
    pub fn free(&self) -> Vec<usize> {
        (0..MOST).filter(|slot| self.entries[*slot].is_some_and(|entry| !entry.held)).collect()
    }

    /// The slot of the buffer that a window with all it can have does
    /// without, once the window server lets one go: not the one that the
    /// next frame catches up from.
    #[must_use]
    pub fn third(&self) -> Option<usize> {
        let all = self.entries.iter().all(Option::is_some);
        let free = |slot: &usize| self.entries[*slot].is_some_and(|entry| !entry.held);
        (0..MOST).filter(|_| all).filter(free).rfind(|slot| self.newest != Some(*slot))
    }

    /// The slot of the newest frame, while a buffer holds it.
    #[must_use]
    pub fn newest(&self) -> Option<usize> {
        self.newest
    }

    /// The shape of the buffer of `slot`, if one is made there.
    #[must_use]
    pub fn shape(&self, slot: usize) -> Option<Shape> {
        self.entries[slot].map(|entry| entry.shape)
    }

    /// The buffers a window with this ledger holds, beside a picture of
    /// `picture` bytes.
    #[must_use]
    pub(crate) fn made(&self, picture: u64) -> Held {
        let made = self.entries.iter().flatten();
        let bytes = |entry: &Entry| entry.shape.memory as u64;
        Held {
            buffers: made.clone().count(),
            bytes: made.clone().map(bytes).sum::<u64>() + picture,
            free: made.filter(|entry| !entry.held).map(bytes).sum(),
            picture,
        }
    }
}

/// The item of `slot`, to change, and that of `other`, to read, when it
/// is another: a buffer and the one it catches up from.
#[cfg(any(target_os = "radix", feature = "wayland", test))]
pub fn pick<T>(items: &mut [T], slot: usize, other: Option<usize>) -> (&mut T, Option<&T>) {
    match other.filter(|other| *other != slot) {
        Some(other) if other < slot => {
            let (before, from) = items.split_at_mut(slot);
            (&mut from[0], Some(&before[other]))
        }
        Some(other) => {
            let (before, after) = items.split_at_mut(other);
            (&mut before[slot], Some(&after[0]))
        }
        None => (&mut items[slot], None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (100, 50);

    fn rect(y: u32, height: u32) -> Rect {
        Rect { x: 0, y, width: 10, height }
    }

    /// Makes and sends a frame of `shape`, as a presenter would, and
    /// returns the slot it went into and the rows it wrote.
    fn frame(ledger: &mut Ledger, shape: &Shape, damage: &[Rect]) -> (usize, Range<u32>) {
        let slot = match ledger.choose(shape) {
            Choice::Use(slot) => slot,
            Choice::Recut(slot) | Choice::Make(slot) => {
                ledger.shaped(slot, *shape);
                slot
            }
            Choice::Wait => panic!("no buffer is free"),
        };
        let rows = ledger.to_send(slot, damage);
        ledger.send(slot, damage);
        (slot, rows)
    }

    #[test]
    fn a_buffer_is_picked_with_the_one_it_catches_up_from() {
        let mut items = [10, 11, 12];
        assert_eq!(pick(&mut items, 2, Some(0)), (&mut 12, Some(&10)));
        assert_eq!(pick(&mut items, 0, Some(2)), (&mut 10, Some(&12)));
        assert_eq!(pick(&mut items, 1, Some(1)), (&mut 11, None));
        assert_eq!(pick(&mut items, 1, None), (&mut 11, None));
    }

    #[test]
    fn a_shape_s_rows_are_256_byte_steps_and_its_memory_whole_pages() {
        let shape = Shape::of((100, 50), None);
        assert_eq!(shape.stride, 512);
        assert_eq!(shape.memory, 512 * 50 / PAGE * PAGE + PAGE);
        assert_eq!(Shape::of((3840, 2160), None).stride, 15_360);
        let reserved = Shape::of((800, 600), Some((3840, 2160)));
        assert_eq!(
            (reserved.size, reserved.stride, reserved.memory),
            ((800, 600), 15_360, 15_360 * 2160)
        );
        // A window larger than the screen reserves its own size.
        assert_eq!(Shape::of((4000, 100), Some((3840, 2160))).stride, 16_128);
        assert_eq!(Shape::of((800, 600), Some((LARGEST + 1, 600))), Shape::of((800, 600), None));
    }

    #[test]
    fn a_frame_goes_into_a_free_buffer_and_a_third_is_made_only_while_two_are_held() {
        let shape = Shape::of(SIZE, None);
        let mut ledger = Ledger::default();
        let (first, _) = frame(&mut ledger, &shape, &[]);
        let (second, _) = frame(&mut ledger, &shape, &[]);
        assert_ne!(first, second);
        let (third, _) = frame(&mut ledger, &shape, &[]);
        assert_eq!(ledger.made(0).buffers, 3);
        assert_eq!(ledger.choose(&shape), Choice::Wait);
        assert_eq!(ledger.third(), None, "the window server has them all");
        ledger.released(first);
        assert_eq!(ledger.choose(&shape), Choice::Use(first));
        assert!(third != first && third != second);
        // One goes, and it is not the one with the newest frame.
        ledger.released(third);
        assert_eq!(ledger.third(), Some(first));
        ledger.released(second);
        ledger.dropped(ledger.third().unwrap());
        assert_eq!((ledger.newest(), ledger.third()), (Some(third), None));
        assert_eq!(ledger.made(0).buffers, 2);
    }

    #[test]
    fn a_free_buffer_is_used_again_and_one_of_another_shape_made_anew_before_another_is_made() {
        let shape = Shape::of(SIZE, None);
        let mut ledger = Ledger::default();
        let (first, _) = frame(&mut ledger, &shape, &[]);
        ledger.released(first);
        assert_eq!(ledger.choose(&shape), Choice::Use(first));
        assert_eq!(ledger.choose(&Shape::of((60, 60), None)), Choice::Make(first));
    }

    #[test]
    fn a_new_buffer_is_written_whole_and_the_next_only_what_the_frames_changed() {
        let shape = Shape::of(SIZE, None);
        let mut ledger = Ledger::default();
        let (first, rows) = frame(&mut ledger, &shape, &[rect(10, 5)]);
        assert_eq!(rows, 0..50);
        let (second, rows) = frame(&mut ledger, &shape, &[rect(20, 2)]);
        assert_eq!(rows, 0..50);
        ledger.released(first);
        // The first lacks the second frame's rows, and gets this one's.
        assert_eq!(ledger.behind(first), 20..22);
        assert_eq!(ledger.last_for(first, &shape), Some(second));
        let (again, rows) = frame(&mut ledger, &shape, &[rect(30, 1)]);
        assert_eq!((again, rows), (first, 20..31));
    }

    #[test]
    fn a_frame_that_names_no_damage_changed_every_row() {
        let shape = Shape::of(SIZE, None);
        let mut ledger = Ledger::default();
        let (first, _) = frame(&mut ledger, &shape, &[]);
        frame(&mut ledger, &shape, &[]);
        ledger.released(first);
        assert_eq!(ledger.behind(first), 0..50);
    }

    #[test]
    fn damage_beyond_the_frame_is_cut_and_empty_rectangles_change_nothing() {
        assert_eq!(damaged_rows(&[rect(45, 20)], 50), 45..50);
        let empty = Rect { x: 0, y: 3, width: 0, height: 9 };
        assert_eq!(damaged_rows(&[empty, rect(7, 1)], 50), 7..8);
    }

    #[test]
    fn a_frame_of_another_size_leaves_every_other_buffer_wholly_behind() {
        let (small, large) = (Shape::of(SIZE, None), Shape::of((200, 80), None));
        let mut ledger = Ledger::default();
        let (first, _) = frame(&mut ledger, &small, &[]);
        let (second, _) = frame(&mut ledger, &small, &[]);
        ledger.released(first);
        let (third, rows) = frame(&mut ledger, &large, &[rect(1, 1)]);
        assert_eq!((third, rows), (first, 0..80), "a buffer made anew at the new size");
        ledger.released(second);
        assert_eq!(ledger.choose(&large), Choice::Make(second));
        assert_eq!(ledger.last_for(second, &large), Some(first));
    }

    #[test]
    fn a_resize_cuts_its_frames_from_the_reserve_and_its_end_makes_buffers_anew() {
        let screen = Some((1920, 1080));
        let mut ledger = Ledger::default();
        let (first, _) = frame(&mut ledger, &Shape::of((800, 600), screen), &[]);
        let (second, _) = frame(&mut ledger, &Shape::of((810, 600), screen), &[]);
        ledger.released(first);
        // A growing drag takes no new memory: the next size is cut from
        // the first buffer's.
        assert_eq!(ledger.choose(&Shape::of((820, 610), screen)), Choice::Recut(first));
        frame(&mut ledger, &Shape::of((820, 610), screen), &[]);
        ledger.released(second);
        // Once the resize ends, a buffer of the window's own size is new,
        // and so wholly behind.
        let own = Shape::of((820, 610), None);
        assert_eq!(ledger.choose(&own), Choice::Make(second));
        let (slot, rows) = frame(&mut ledger, &own, &[rect(0, 1)]);
        assert_eq!((slot, rows), (second, 0..610));
    }

    #[test]
    fn a_frame_in_a_buffer_of_another_kind_leaves_every_buffer_behind() {
        let shape = Shape::of(SIZE, None);
        let mut ledger = Ledger::default();
        let (first, _) = frame(&mut ledger, &shape, &[]);
        ledger.sent_elsewhere();
        ledger.released(first);
        assert_eq!(ledger.behind(first), 0..50);
        assert_eq!(ledger.newest(), None);
    }

    #[test]
    fn a_buffer_caught_up_and_one_dropped_are_noted() {
        let shape = Shape::of(SIZE, None);
        let mut ledger = Ledger::default();
        let (shown, _) = frame(&mut ledger, &shape, &[]);
        let Choice::Make(spare) = ledger.choose(&shape) else { panic!("a spare is made") };
        ledger.shaped(spare, shape);
        assert_eq!(ledger.behind(spare), 0..50);
        ledger.caught_up(spare);
        assert_eq!(ledger.behind(spare), 0..0);
        assert_eq!(ledger.free(), [spare]);
        let memory = shape.memory as u64;
        let held = Held { buffers: 2, bytes: 2 * memory + 7, free: memory, picture: 7 };
        assert_eq!(ledger.made(7), held);
        ledger.dropped(spare);
        assert_eq!(ledger.made(0).buffers, 1);
        assert_eq!(ledger.newest(), Some(shown));
    }
}
