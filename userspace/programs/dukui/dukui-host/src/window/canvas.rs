// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pixels of the window, which take of each picture what changed.
//!
//! The system hands out a buffer that holds an earlier picture: the last
//! one, or on Wayland the one before it. What changed since then is laid
//! over it, and the system is told what is another than it shows.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::rc::Rc;

use dukui_platform::Rect;
use softbuffer::{Context, SoftBufferError, Surface};
use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use crate::paint::Picture;

/// How many pictures back it is known what changed: a system that shows a
/// window has two or three buffers for it.
const PAST_MOST: usize = 4;

/// The bits of a pixel the system reads; the highest eight are to be 0.
const COLORS: u32 = 0x00ff_ffff;

/// What changed in the last pictures, the last first.
#[derive(Debug, Default)]
struct Past(VecDeque<Vec<Rect>>);

impl Past {
    /// What a buffer lacks that shows the picture `age` before the next,
    /// whose changes are `changed`: none is known for one that is older, or
    /// that shows nothing yet, whose age is 0.
    fn since(&self, age: u8, changed: &[Rect]) -> Option<Vec<Rect>> {
        let age = usize::from(age);
        if age == 0 || age > self.0.len() {
            return None;
        }
        let between = self.0.iter().take(age - 1).flatten();
        Some(changed.iter().chain(between).copied().collect())
    }

    /// Makes `picture` of a buffer of a window of `size`, which shows the
    /// picture `age` before it. Gives what is another than the window shows:
    /// all of it, the first time.
    fn paint(
        &mut self,
        buffer: &mut [u32],
        age: u8,
        size: PhysicalSize<u32>,
        picture: &Picture<'_>,
    ) -> &[Rect] {
        let whole = Rect { x: 0, y: 0, width: size.width, height: size.height };
        let held = PhysicalSize::new(picture.width, picture.height);
        let changed: Vec<Rect> = if self.0.is_empty() {
            vec![whole]
        } else {
            picture.changed.iter().filter_map(|part| reach(*part, held, size)).collect()
        };
        for part in self.since(age, &changed).unwrap_or_else(|| vec![whole]) {
            lay(buffer, size.width, part, picture);
        }
        self.0.truncate(PAST_MOST - 1);
        self.0.push_front(changed);
        &self.0[0]
    }
}

/// A part of the picture in the window's pixels. The window may be a few
/// pixels larger than the picture, whose sides are whole points: a part at
/// the picture's edge reaches to the window's.
fn reach(part: Rect, picture: PhysicalSize<u32>, window: PhysicalSize<u32>) -> Option<Rect> {
    let side = |at: u32, length: u32, picture: u32, window: u32| {
        let end = at.saturating_add(length);
        let end = if end >= picture { window } else { end.min(window) };
        (at < end).then(|| end - at)
    };
    Some(Rect {
        width: side(part.x, part.width, picture.width, window.width)?,
        height: side(part.y, part.height, picture.height, window.height)?,
        ..part
    })
}

/// Copies `part` of the window from the picture. What lies past the
/// picture's edge has the color of its last pixel.
fn lay(window: &mut [u32], width: u32, part: Rect, picture: &Picture<'_>) {
    let (Some(last_row), Some(last)) =
        (picture.height.checked_sub(1), picture.width.checked_sub(1))
    else {
        return;
    };
    let (from, to) = (part.x as usize, (part.x + part.width) as usize);
    let held = picture.width as usize;
    let kept = to.min(held).max(from);
    for y in part.y..part.y + part.height {
        let row = y as usize * width as usize;
        let read = y.min(last_row) as usize * held;
        let (copied, past) = window[row + from..row + to].split_at_mut(kept - from);
        for (pixel, new) in copied.iter_mut().zip(&picture.pixels[read + from.min(held)..]) {
            *pixel = new & COLORS;
        }
        past.fill(picture.pixels[read + last as usize] & COLORS);
    }
}

/// What the system shows the window from.
pub(super) struct Canvas {
    window: Rc<Window>,
    surface: Surface<OwnedDisplayHandle, Rc<Window>>,
    size: PhysicalSize<u32>,
    past: Past,
}

impl Canvas {
    pub fn new(display: OwnedDisplayHandle, window: Rc<Window>) -> Result<Canvas, SoftBufferError> {
        let context = Context::new(display)?;
        let surface = Surface::new(&context, Rc::clone(&window))?;
        Ok(Canvas { window, surface, size: PhysicalSize::default(), past: Past::default() })
    }

    /// Shows `picture`, of which `changed` is another than the window shows.
    /// A window with no pixels shows nothing.
    pub fn show(&mut self, picture: &Picture<'_>) -> Result<(), SoftBufferError> {
        let size = self.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        if size != self.size {
            // A size it could not take is asked for again.
            self.size = PhysicalSize::default();
            self.past = Past::default();
            self.surface.resize(width, height)?;
            self.size = size;
        }
        let mut buffer = self.surface.buffer_mut()?;
        let age = buffer.age();
        let changed = self.past.paint(&mut buffer, age, size, picture);
        let damage: Vec<softbuffer::Rect> = changed.iter().filter_map(damage_of).collect();
        self.window.pre_present_notify();
        buffer.present_with_damage(&damage)
    }
}

fn damage_of(part: &Rect) -> Option<softbuffer::Rect> {
    let (width, height) = (NonZeroU32::new(part.width)?, NonZeroU32::new(part.height)?);
    Some(softbuffer::Rect { x: part.x, y: part.y, width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    /// The system's side: buffers that take turns, each as it was left.
    struct Screen {
        buffers: Vec<Vec<u32>>,
        ages: Vec<u8>,
        past: Past,
        size: PhysicalSize<u32>,
    }

    impl Screen {
        fn new(buffers: usize, size: PhysicalSize<u32>) -> Screen {
            let pixels = vec![0xdead_beef; (size.width * size.height) as usize];
            Screen {
                buffers: vec![pixels; buffers],
                ages: vec![0; buffers],
                past: Past::default(),
                size,
            }
        }

        /// Shows the picture in the buffer whose turn it is, and gives it.
        fn show(&mut self, picture: &Picture<'_>) -> Vec<u32> {
            let (mut buffer, age) = (self.buffers.remove(0), self.ages.remove(0));
            self.past.paint(&mut buffer, age, self.size, picture);
            self.ages.iter_mut().filter(|age| **age != 0).for_each(|age| *age += 1);
            self.buffers.push(buffer.clone());
            self.ages.push(1);
            buffer
        }
    }

    /// Pictures that differ in one part each, as the painter gives them.
    #[test]
    fn each_buffer_shows_the_newest_picture_whatever_it_held() {
        let size = PhysicalSize::new(8, 6);
        for buffers in 1..=6 {
            let mut screen = Screen::new(buffers, size);
            let mut pixels = vec![0xff00_0000_u32; 48];
            let mut changed = vec![rect(0, 0, 8, 6)];
            for turn in 1..12_u32 {
                let picture = Picture { width: 8, height: 6, pixels: &pixels, changed };
                let shown = screen.show(&picture);
                let expected: Vec<u32> = pixels.iter().map(|pixel| pixel & COLORS).collect();
                assert_eq!(shown, expected, "picture {turn} with {buffers} buffers");
                let part = rect(turn % 7, turn % 5, 2, 1);
                for x in part.x..(part.x + part.width).min(8) {
                    pixels[(part.y * 8 + x) as usize] = 0xff00_0000 | turn;
                }
                changed = vec![part];
            }
        }
    }

    #[test]
    fn a_window_a_little_larger_than_the_picture_has_its_edge_s_color_there() {
        let mut screen = Screen::new(1, PhysicalSize::new(5, 4));
        let pixels: Vec<u32> = (1..=6).collect();
        let changed = vec![rect(0, 0, 3, 2)];
        let shown = screen.show(&Picture { width: 3, height: 2, pixels: &pixels, changed });
        let expected = [1, 2, 3, 3, 3, 4, 5, 6, 6, 6, 4, 5, 6, 6, 6, 4, 5, 6, 6, 6];
        assert_eq!(shown, expected);
        let pixels = [1, 2, 3, 4, 5, 9];
        let changed = vec![rect(2, 1, 1, 1)];
        let shown = screen.show(&Picture { width: 3, height: 2, pixels: &pixels, changed });
        assert_eq!(shown, [1, 2, 3, 3, 3, 4, 5, 9, 9, 9, 4, 5, 9, 9, 9, 4, 5, 9, 9, 9]);
    }

    #[test]
    fn a_part_past_the_picture_s_edge_is_that_edge_s_color_alone() {
        let pixels: Vec<u32> = (1..=6).collect();
        let picture = Picture { width: 3, height: 2, pixels: &pixels, changed: Vec::new() };
        let mut window = [0; 15];
        lay(&mut window, 5, rect(4, 1, 1, 2), &picture);
        assert_eq!(window, [0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 6]);
    }

    #[test]
    fn a_window_smaller_than_the_picture_shows_what_fits() {
        let mut screen = Screen::new(1, PhysicalSize::new(2, 1));
        let pixels: Vec<u32> = (1..=6).collect();
        let changed = vec![rect(0, 0, 3, 2)];
        let picture = Picture { width: 3, height: 2, pixels: &pixels, changed };
        assert_eq!(screen.show(&picture), [1, 2]);
        let beyond = reach(rect(2, 1, 1, 1), PhysicalSize::new(3, 2), PhysicalSize::new(2, 1));
        assert_eq!(beyond, None);
    }
}
