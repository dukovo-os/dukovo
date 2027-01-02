// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The memory that a capture's frames are in: windowd makes it and writes
//! it, and the app is given a descriptor that it can only map to read.

use std::io;
use std::os::fd::OwnedFd;

use smithay::utils::{Physical, Rectangle, Size};
use sysapi::memory::{MemoryFile, SealedMapping};
use window_protocols::capture::FRAMES;

use super::CHANGED_MOST;

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// How many bytes of memory the captures of one app have at the most: the
/// frames of one screen of 7680 by 4320 pixels, the largest that is sold.
pub const MOST_OF_APP: usize = FRAMES * 7680 * 4320 * PIXEL;

/// How many bytes the captures of all apps have at the most: two such
/// screens.
pub const MOST_IN_ALL: usize = 2 * MOST_OF_APP;

/// Where a frame begins is a multiple of this, a page, so that a program
/// can map one frame alone.
const PAGE: usize = 4096;

/// How many bytes a frame of `size` has.
pub fn bytes_of(size: Size<i32, Physical>) -> usize {
    size.w.max(0) as usize * size.h.max(0) as usize * PIXEL
}

/// The place of one frame.
#[derive(Debug, Default)]
struct Place {
    /// The number of the frame that the app has there.
    with_app: Option<u32>,
    /// The size of the frame that was last written there, if it can be made
    /// the next with what changed since.
    size: Option<Size<i32, Physical>>,
    /// What changed since, in no more than [`CHANGED_MOST`] areas.
    since: Vec<Rectangle<i32, Physical>>,
}

/// Memory with room for the frames that an app may have at a time. The app
/// cannot write it, so the last frame in it is what the next is made from,
/// and windowd keeps no picture of its own.
#[derive(Debug)]
pub struct Memory {
    mapping: SealedMapping,
    /// How many bytes there are for one frame.
    room: usize,
    places: [Place; FRAMES],
    /// Which of them has the last frame.
    last: usize,
}

impl Memory {
    /// How many bytes there are for each frame when one of `bytes` bytes
    /// comes and there were `before`, or none if all frames together would
    /// have more than `most`. The room at least doubles, so that a window
    /// that grows a pixel at a time has little memory made for it, all of
    /// which its app may keep.
    pub fn room_for(bytes: usize, before: usize, most: usize) -> Option<usize> {
        let most = most / FRAMES / PAGE * PAGE;
        let needs = bytes.checked_next_multiple_of(PAGE).filter(|needs| *needs <= most)?;
        Some(needs.max(before.saturating_mul(2)).min(most))
    }

    /// Memory with `room` bytes for each frame, and what the app is given
    /// of it.
    ///
    /// # Errors
    ///
    /// What making or sealing a memory file fails with.
    pub fn new(room: usize) -> io::Result<(Memory, OwnedFd)> {
        let len = room * FRAMES;
        let mut file = MemoryFile::new()?;
        file.set_len(len as u64)?;
        let (mapping, given) = file.seal_and_give(len)?;
        Ok((Memory { mapping, room, places: Default::default(), last: 0 }, given))
    }

    /// How many bytes it has.
    pub fn len(&self) -> usize {
        self.mapping.len()
    }

    /// How many bytes there are for one frame.
    pub fn room(&self) -> usize {
        self.room
    }

    /// Whether the app gave back the frame of a place at least.
    pub fn is_free(&self) -> bool {
        self.places.iter().any(|place| place.with_app.is_none())
    }

    /// The bytes for the next frame of `size`, where the app has none. They
    /// are as in the last frame but in `changed`, which is to be drawn: all
    /// of it, if the last had another size. None if the app has every place,
    /// or if there is no room.
    ///
    /// A frame that is not given to the app ([`Memory::give`]) is drawn whole
    /// the next time.
    pub fn next(
        &mut self,
        size: Size<i32, Physical>,
        changed: &[Rectangle<i32, Physical>],
    ) -> Option<&mut [u8]> {
        let next = self.places.iter().position(|place| place.with_app.is_none())?;
        let bytes = Some(bytes_of(size)).filter(|bytes| *bytes <= self.room)?;
        let row = size.w.max(0) as usize * PIXEL;
        let (from, to) = (self.last * self.room, next * self.room);
        let place = &mut self.places[next];
        let all = || vec![Rectangle::from_size(size)];
        let behind = std::mem::take(&mut place.since);
        let behind = if place.size.take() == Some(size) { behind } else { all() };
        let drawn =
            |area: &Rectangle<i32, Physical>| changed.iter().any(|it| it.contains_rect(*area));
        for area in behind.into_iter().filter(|area| from != to && !drawn(area)) {
            // It lies within the frame.
            let (left, wide) = (area.loc.x as usize * PIXEL, area.size.w as usize * PIXEL);
            for y in area.loc.y..area.loc.y + area.size.h {
                let at = y as usize * row + left;
                self.mapping.bytes_mut().copy_within(from + at..from + at + wide, to + at);
            }
        }
        for (_, place) in self.places.iter_mut().enumerate().filter(|(at, _)| *at != next) {
            place.since.extend_from_slice(changed);
            if place.since.len() > CHANGED_MOST {
                place.size = None;
            }
            if place.size != Some(size) {
                place.size = None;
                place.since.clear();
            }
        }
        self.last = next;
        self.mapping.bytes_mut().get_mut(to..to + bytes)
    }

    /// The app is given the frame of `size` that was drawn last as `number`:
    /// where that begins.
    pub fn give(&mut self, number: u32, size: Size<i32, Physical>) -> usize {
        let place = &mut self.places[self.last];
        place.size = Some(size);
        place.with_app = Some(number);
        self.last * self.room
    }

    /// The app gave the frame `number` back. One it does not have is passed
    /// over.
    pub fn release(&mut self, number: u32) {
        for place in self.places.iter_mut().filter(|place| place.with_app == Some(number)) {
            place.with_app = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_doubles_as_a_window_grows_and_stops_at_the_bound() {
        assert_eq!(Memory::room_for(1, 0, MOST_OF_APP), Some(PAGE));
        assert_eq!(Memory::room_for(3 * PAGE, 2 * PAGE, MOST_OF_APP), Some(4 * PAGE));
        assert_eq!(Memory::room_for(9 * PAGE, 2 * PAGE, MOST_OF_APP), Some(9 * PAGE));
        let half = MOST_OF_APP / FRAMES;
        assert_eq!(Memory::room_for(half, half / 2 + PAGE, MOST_OF_APP), Some(half));
        assert_eq!(Memory::room_for(half + 1, 0, MOST_OF_APP), None);
        assert_eq!(Memory::room_for(usize::MAX, 0, MOST_OF_APP), None);
        assert_eq!(Memory::room_for(1, 0, PAGE), None);
    }

    /// What the app has as `number`, drawn over all of a frame in `color`.
    fn plain(memory: &mut Memory, number: u32, size: (i32, i32), color: u8) -> Option<usize> {
        let size = size.into();
        memory.next(size, &[Rectangle::from_size(size)])?.fill(color);
        Some(memory.give(number, size))
    }

    #[test]
    fn a_frame_is_drawn_only_where_the_app_has_none() {
        let (mut memory, _given) = Memory::new(PAGE).unwrap();
        assert_eq!(plain(&mut memory, 1, (2, 1), 1), Some(0));
        assert_eq!(plain(&mut memory, 2, (2, 1), 2), Some(PAGE));
        assert!(!memory.is_free());
        assert_eq!(plain(&mut memory, 3, (2, 1), 3), None);
        // One that it does not have gives nothing back.
        memory.release(3);
        assert_eq!(plain(&mut memory, 3, (2, 1), 3), None);
        assert_eq!(memory.mapping.bytes()[..8], [1; 8]);
        memory.release(2);
        assert_eq!(plain(&mut memory, 3, (2, 1), 3), Some(PAGE));
        memory.release(1);
        assert_eq!(plain(&mut memory, 4, (1025, 1), 4), None);
        assert!(memory.is_free());
    }

    #[test]
    fn the_next_frame_is_made_of_the_last_and_all_that_changed_since() {
        let (mut memory, _given) = Memory::new(PAGE).unwrap();
        let mut picture = vec![0; 64];
        let size: Size<i32, Physical> = (4, 4).into();
        plain(&mut memory, 0, (4, 4), 0);
        let mut turn = 0_u8;
        // One pixel changes each time, and the app gives back one frame of
        // two, by turns the first and the second.
        for number in 1..200_u32 {
            turn = turn.wrapping_mul(5).wrapping_add(3);
            let (x, y) = (i32::from(turn % 4), i32::from(turn / 4 % 4));
            let at = (y * 4 + x) as usize * PIXEL;
            picture[at..at + PIXEL].fill(number as u8 + 1);
            let changed = Rectangle::new((x, y).into(), (1, 1).into());
            // Many areas at once have all of it copied.
            let changed = vec![changed; if number % 50 == 7 { CHANGED_MOST + 1 } else { 1 }];
            let bytes = memory.next(size, &changed).unwrap();
            // Each fifth is not drawn to its end, and then all of it is.
            if number % 5 == 1 {
                bytes.fill(99);
                memory.next(size, &[Rectangle::from_size(size)]).unwrap().copy_from_slice(&picture);
            } else {
                bytes[at..at + PIXEL].fill(number as u8 + 1);
            }
            let offset = memory.give(number, size);
            assert_eq!(memory.mapping.bytes()[offset..offset + 64], picture, "{number}");
            if number % 7 != 0 {
                memory.release(number);
            } else {
                memory.release(number.wrapping_sub(7));
            }
        }
    }
}
