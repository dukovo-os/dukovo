// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading what passes on one app's connection, by the numbers of the
//! protocols' own descriptions (wayland.xml, xdg-shell.xml).
//!
//! Only the objects that lead to an input, a size or a commit are followed;
//! a message for any other is passed over by its length, so protocols the
//! relay does not know cost nothing and break nothing. A read may end in the
//! middle of a message: the parser keeps that part of its own copy, and the
//! bytes themselves go on without it.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::What;

/// The bytes of a header: the object, then the length and the opcode.
const HEADER: usize = 8;

/// The most bytes a message has: its length is 16 bits and a multiple of 4.
const MESSAGE_MAX: usize = 65532;

/// Object numbers from here on are not followed. libwayland gives each new
/// object the lowest free number, so an app stays far under it.
const OBJECTS_MAX: usize = 1 << 20;

/// Which end of the connection sent the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// The app, whose messages are requests.
    App,
    /// The window server, whose messages are events.
    Server,
}

/// A header gave a length no message has, so where the next one begins is
/// not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Broken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Surface {
    number: u32,
    /// A buffer was attached or damaged since the last commit.
    drawn: bool,
    /// It is a pointer's picture, which says nothing of the app's own.
    cursor: bool,
    /// The serial acknowledged since the last commit.
    acked: Option<u32>,
    /// The width and height the last `configure` of its toplevel or popup
    /// gave.
    size: (i32, i32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Object {
    /// One that is not followed.
    #[default]
    Other,
    Display,
    Registry,
    Compositor,
    Surface(Surface),
    Seat {
        version: u32,
    },
    Pointer {
        /// The version of its seat.
        version: u32,
        /// The number of the surface the pointer is on.
        surface: Option<u32>,
        /// An axis moved since the last frame.
        scrolled: bool,
    },
    Keyboard,
    WmBase,
    /// The xdg_surface, toplevel or popup of the surface with this object
    /// number.
    XdgSurface(u32),
    Toplevel(u32),
    Popup(u32),
}

/// The part of a message that a read cut off, or what is left of one that is
/// passed over.
#[derive(Debug, Default)]
struct Cut {
    held: Vec<u8>,
    pass: usize,
}

impl Cut {
    fn new() -> Cut {
        Cut { held: Vec::with_capacity(MESSAGE_MAX), pass: 0 }
    }
}

/// The last of each input, which an app with two keyboards or two pointers
/// hears once for each.
#[derive(Debug, Default)]
struct Heard {
    key: Option<u32>,
    button: Option<u32>,
    motion: Option<(u32, u32, i32, i32)>,
    scroll: Option<u32>,
}

/// What is known of one app's connection.
#[derive(Debug)]
pub(crate) struct Parser {
    objects: Vec<Object>,
    requests: Cut,
    events: Cut,
    heard: Heard,
    /// When the last axis moved, by the event's own time.
    axis_time: u32,
    broken: bool,
}

/// The arguments of a message, read in their order.
struct Arguments<'a>(&'a [u8]);

impl Arguments<'_> {
    fn uint(&mut self) -> Option<u32> {
        let (first, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_ne_bytes(*first))
    }

    fn int(&mut self) -> Option<i32> {
        self.uint().map(u32::cast_signed)
    }

    /// A string without its NUL.
    fn string(&mut self) -> Option<&[u8]> {
        let length = self.uint()? as usize;
        let text = self.0.get(..length.checked_sub(1)?)?;
        self.0 = self.0.get(length.next_multiple_of(4)..)?;
        Some(text)
    }
}

impl Parser {
    pub(crate) fn new() -> Parser {
        let mut objects = Vec::with_capacity(1024);
        // The display is object 1 from the start.
        objects.extend([Object::Other, Object::Display]);
        Parser {
            objects,
            requests: Cut::new(),
            events: Cut::new(),
            heard: Heard::default(),
            axis_time: 0,
            broken: false,
        }
    }

    /// Reads `bytes`, which `side` sent after what it sent before, and
    /// `tell`s what they say. `surfaces` counts the surfaces of every app.
    ///
    /// # Errors
    ///
    /// Once, when a header cannot be: nothing of the app is read from then
    /// on.
    pub(crate) fn read(
        &mut self,
        side: Side,
        mut bytes: &[u8],
        surfaces: &AtomicU32,
        tell: &mut impl FnMut(What),
    ) -> Result<(), Broken> {
        if self.broken {
            return Ok(());
        }
        // Out of the parser while a message held in it is acted on.
        let Cut { held: mut cut, mut pass } = std::mem::take(self.cut(side));
        while !bytes.is_empty() {
            if pass > 0 {
                let passed = pass.min(bytes.len());
                pass -= passed;
                bytes = &bytes[passed..];
                continue;
            }
            if !fill(&mut cut, HEADER, &mut bytes) {
                break;
            }
            let mut header = Arguments(&cut);
            let (Some(object), Some(word)) = (header.uint(), header.uint()) else { break };
            let (length, opcode) = ((word >> 16) as usize, word & 0xffff);
            if length < HEADER || length % 4 != 0 {
                self.broken = true;
                return Err(Broken);
            }
            if self.object(object) == Object::Other {
                // What is held of it, the header at least, is not passed again.
                pass = length.saturating_sub(cut.len());
                cut.clear();
                continue;
            }
            if !fill(&mut cut, length, &mut bytes) {
                break;
            }
            let arguments = Arguments(&cut[HEADER..]);
            // A message too short for its arguments is the peers' to refuse.
            let _ = match side {
                Side::App => self.request(object, opcode, arguments, surfaces, tell),
                Side::Server => self.event(object, opcode, arguments, tell),
            };
            cut.clear();
        }
        *self.cut(side) = Cut { held: cut, pass };
        Ok(())
    }

    fn cut(&mut self, side: Side) -> &mut Cut {
        match side {
            Side::App => &mut self.requests,
            Side::Server => &mut self.events,
        }
    }

    fn object(&self, number: u32) -> Object {
        self.objects.get(number as usize).copied().unwrap_or_default()
    }

    fn set(&mut self, number: u32, object: Object) {
        let at = number as usize;
        if at >= OBJECTS_MAX {
            return;
        }
        if at >= self.objects.len() {
            self.objects.resize(at + 1, Object::Other);
        }
        self.objects[at] = object;
    }

    fn surface(&mut self, number: u32) -> Option<&mut Surface> {
        match self.objects.get_mut(number as usize)? {
            Object::Surface(surface) => Some(surface),
            _ => None,
        }
    }

    /// Acts on a request. `None` when it is too short.
    fn request(
        &mut self,
        object: u32,
        opcode: u32,
        mut arguments: Arguments<'_>,
        surfaces: &AtomicU32,
        tell: &mut impl FnMut(What),
    ) -> Option<()> {
        match (self.object(object), opcode) {
            // wl_display.get_registry
            (Object::Display, 1) => self.set(arguments.uint()?, Object::Registry),
            // wl_registry.bind
            (Object::Registry, 0) => {
                let _global = arguments.uint()?;
                let interface = arguments.string()?;
                let bound = match interface {
                    b"wl_compositor" => Some(Object::Compositor),
                    b"wl_seat" => Some(Object::Seat { version: 0 }),
                    b"xdg_wm_base" => Some(Object::WmBase),
                    _ => None,
                };
                let version = arguments.uint()?;
                let number = arguments.uint()?;
                match bound {
                    Some(Object::Seat { .. }) => self.set(number, Object::Seat { version }),
                    Some(bound) => self.set(number, bound),
                    None => {}
                }
            }
            // wl_compositor.create_surface
            (Object::Compositor, 0) => {
                let number = surfaces.fetch_add(1, Ordering::Relaxed) + 1;
                self.set(
                    arguments.uint()?,
                    Object::Surface(Surface { number, ..Surface::default() }),
                );
            }
            // wl_surface.attach, of a buffer and not of none
            (Object::Surface(_), 1) => {
                if arguments.uint()? != 0 {
                    self.surface(object)?.drawn = true;
                }
            }
            // wl_surface.damage and damage_buffer
            (Object::Surface(_), 2 | 9) => self.surface(object)?.drawn = true,
            // wl_surface.commit
            (Object::Surface(_), 6) => {
                let surface = self.surface(object)?;
                tell(What::Commit {
                    surface: surface.number,
                    pixels: std::mem::take(&mut surface.drawn) && !surface.cursor,
                    acked: surface.acked.take(),
                });
            }
            // wl_seat.get_pointer
            (Object::Seat { version }, 0) => {
                let pointer = Object::Pointer { version, surface: None, scrolled: false };
                self.set(arguments.uint()?, pointer);
            }
            // wl_seat.get_keyboard
            (Object::Seat { .. }, 1) => self.set(arguments.uint()?, Object::Keyboard),
            // wl_pointer.set_cursor, of a surface and not of none
            (Object::Pointer { .. }, 0) => {
                let _serial = arguments.uint()?;
                self.surface(arguments.uint()?)?.cursor = true;
            }
            // xdg_wm_base.get_xdg_surface
            (Object::WmBase, 2) => {
                let number = arguments.uint()?;
                self.set(number, Object::XdgSurface(arguments.uint()?));
            }
            // xdg_surface.get_toplevel and get_popup
            (Object::XdgSurface(surface), 1) => {
                self.set(arguments.uint()?, Object::Toplevel(surface));
            }
            (Object::XdgSurface(surface), 2) => self.set(arguments.uint()?, Object::Popup(surface)),
            // xdg_surface.ack_configure
            (Object::XdgSurface(surface), 4) => {
                let serial = arguments.uint()?;
                self.surface(surface)?.acked = Some(serial);
            }
            _ => {}
        }
        Some(())
    }

    /// Acts on an event. `None` when it is too short.
    fn event(
        &mut self,
        object: u32,
        opcode: u32,
        mut arguments: Arguments<'_>,
        tell: &mut impl FnMut(What),
    ) -> Option<()> {
        match (self.object(object), opcode) {
            // wl_display.delete_id: the app may give the number to another
            // object as soon as it reads this.
            (Object::Display, 1) => self.set(arguments.uint()?, Object::Other),
            (Object::Keyboard, 3) => self.key(arguments, tell)?,
            (Object::Pointer { .. }, _) => self.pointer(object, opcode, arguments, tell)?,
            // xdg_toplevel.configure, and xdg_popup.configure after its
            // place
            (Object::Toplevel(surface), 0) => {
                let size = (arguments.int()?, arguments.int()?);
                self.surface(surface)?.size = size;
            }
            (Object::Popup(surface), 0) => {
                let _place = (arguments.int()?, arguments.int()?);
                let size = (arguments.int()?, arguments.int()?);
                self.surface(surface)?.size = size;
            }
            // xdg_surface.configure, which makes the sizes before it whole
            (Object::XdgSurface(surface), 0) => {
                let serial = arguments.uint()?;
                let &mut Surface { number, size: (width, height), .. } = self.surface(surface)?;
                tell(What::Configure { surface: number, width, height, serial });
            }
            _ => {}
        }
        Some(())
    }

    /// wl_keyboard.key. The keys `enter` names are held, not pressed.
    fn key(&mut self, mut arguments: Arguments<'_>, tell: &mut impl FnMut(What)) -> Option<()> {
        let serial = arguments.uint()?;
        let _time = arguments.uint()?;
        let code = arguments.uint()?;
        // 0 is released; 1 is pressed and 2 repeated.
        let pressed = arguments.uint()? != 0;
        if self.heard.key.replace(serial) != Some(serial) {
            tell(What::Key { code, pressed });
        }
        Some(())
    }

    /// An event of the wl_pointer with the number `object`.
    fn pointer(
        &mut self,
        object: u32,
        opcode: u32,
        mut arguments: Arguments<'_>,
        tell: &mut impl FnMut(What),
    ) -> Option<()> {
        let Object::Pointer { version, mut surface, mut scrolled } = self.object(object) else {
            return Some(());
        };
        match opcode {
            // enter
            0 => {
                let serial = arguments.uint()?;
                let entered = arguments.uint()?;
                surface = self.surface(entered).map(|surface| surface.number);
                self.motion(serial, surface?, &mut arguments, tell)?;
            }
            // leave
            1 => surface = None,
            // motion
            2 => {
                let time = arguments.uint()?;
                self.motion(time, surface?, &mut arguments, tell)?;
            }
            // button
            3 => {
                let serial = arguments.uint()?;
                let _time = arguments.uint()?;
                let code = arguments.uint()?;
                let pressed = arguments.uint()? != 0;
                if self.heard.button.replace(serial) != Some(serial) {
                    tell(What::Button { code, pressed });
                }
            }
            // axis, and frame, axis_discrete and axis_value120, which only a
            // seat of version 5 or later sends
            4 => {
                self.axis_time = arguments.uint()?;
                scrolled = true;
                if version < 5 {
                    self.scroll(tell);
                    scrolled = false;
                }
            }
            8 | 9 => scrolled = true,
            5 if scrolled => {
                self.scroll(tell);
                scrolled = false;
            }
            _ => {}
        }
        self.set(object, Object::Pointer { version, surface, scrolled });
        Some(())
    }

    /// The pointer is on `surface` at the place the next two arguments give;
    /// `stamp` is the event's serial or time.
    fn motion(
        &mut self,
        stamp: u32,
        surface: u32,
        arguments: &mut Arguments<'_>,
        tell: &mut impl FnMut(What),
    ) -> Option<()> {
        let (x, y) = (arguments.int()?, arguments.int()?);
        let motion = Some((stamp, surface, x, y));
        if std::mem::replace(&mut self.heard.motion, motion) != motion {
            // wl_fixed_t counts 256ths.
            let (x, y) = (f64::from(x) / 256.0, f64::from(y) / 256.0);
            tell(What::Motion { surface, x, y });
        }
        Some(())
    }

    fn scroll(&mut self, tell: &mut impl FnMut(What)) {
        if self.heard.scroll.replace(self.axis_time) != Some(self.axis_time) {
            tell(What::Wheel);
        }
    }
}

/// Moves bytes of `bytes` to `held` until it holds `length`, and says
/// whether it does.
fn fill(held: &mut Vec<u8>, length: usize, bytes: &mut &[u8]) -> bool {
    let wanted = length.saturating_sub(held.len()).min(bytes.len());
    let (taken, rest) = bytes.split_at(wanted);
    held.extend_from_slice(taken);
    *bytes = rest;
    held.len() >= length
}

#[cfg(test)]
mod tests;
