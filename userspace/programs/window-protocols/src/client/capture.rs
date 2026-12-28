// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_capture_v1` (ADR 1274): what it asks to
//! capture, the frames it is given, and the one color that the person points
//! at.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, bind, long, request, string, text};
use crate::capture::{
    Asks, CAPTURE, COLOR, Kind, Pointer, REASON_MOST, Reason, STREAM, color, object, stream,
};

/// What the window server told of a capture.
#[derive(Debug)]
pub enum Told {
    /// The person picked.
    Chosen {
        /// What kind they picked.
        source: Kind,
        /// What has the same streamed again: empty for a picture.
        token: String,
    },
    /// The frames are in this memory from now on.
    Memory {
        /// The memory, which can only be read.
        memory: OwnedFd,
        /// How many bytes it has.
        size: u32,
    },
    /// The next frame has changed in this area: x, y, width, height.
    Changed([u32; 4]),
    /// The pointer is there in the next frame, or not in it.
    Pointer(Option<(i32, i32)>),
    /// A frame, which is given back with [`Capture::release`].
    Frame(Frame),
    /// There are no more frames.
    Ended(Reason),
}

/// Where a frame is in the memory, and when it showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its number, to give it back.
    pub number: u32,
    /// Where it begins in the memory, in bytes.
    pub offset: u32,
    /// Its width and height in pixels.
    pub size: (u32, u32),
    /// How many bytes a row has.
    pub stride: u32,
    /// The time it shows, in nanoseconds of the monotonic clock.
    pub time_ns: u64,
}

/// What a capture heard since the program last looked.
#[derive(Debug, Default)]
struct Hears(Mutex<Vec<Told>>);

impl Hears {
    fn read(opcode: u16, args: &[Argument<ObjectId, OwnedFd>]) -> Option<Told> {
        // A color space of a later version is one the program did not ask
        // for.
        match (opcode, args) {
            (stream::CHOSEN, [Argument::Uint(source), Argument::Str(Some(token))]) => {
                Some(Told::Chosen { source: Kind::of(*source)?, token: string(token) })
            }
            (
                stream::CHANGED,
                &[
                    Argument::Uint(x),
                    Argument::Uint(y),
                    Argument::Uint(width),
                    Argument::Uint(height),
                ],
            ) => Some(Told::Changed([x, y, width, height])),
            (stream::POINTER, &[Argument::Int(x), Argument::Int(y), Argument::Uint(shown)]) => {
                Some(Told::Pointer((shown != 0).then_some((x, y))))
            }
            (
                stream::FRAME,
                &[
                    Argument::Uint(number),
                    Argument::Uint(offset),
                    Argument::Uint(width),
                    Argument::Uint(height),
                    Argument::Uint(stride),
                    Argument::Uint(high),
                    Argument::Uint(low),
                    Argument::Uint(_),
                ],
            ) => Some(Told::Frame(Frame {
                number,
                offset,
                size: (width, height),
                stride,
                time_ns: long(high, low),
            })),
            (stream::ENDED, &[Argument::Uint(reason)]) => Some(Told::Ended(Reason::of(reason))),
            _ => None,
        }
    }
}

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = if event.opcode == stream::MEMORY {
            match <[_; 2]>::try_from(event.args.into_vec()) {
                Ok([Argument::Fd(memory), Argument::Uint(size)]) => {
                    Some(Told::Memory { memory, size })
                }
                _ => None,
            }
        } else {
            Hears::read(event.opcode, &event.args)
        };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A program's object for asking for captures.
#[derive(Debug)]
pub struct Captures {
    backend: Backend,
    object: ObjectId,
}

impl Captures {
    /// Binds the object from the global `global` of `registry`.
    ///
    /// # Errors
    ///
    /// When the registry is gone.
    pub fn bind(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
    ) -> Result<Captures, NotSent> {
        let object = bind(backend, registry, global, &CAPTURE)?;
        Ok(Captures { backend: backend.clone(), object })
    }

    /// Has the person pick what `asks` asks for, after the key or button
    /// event `serial`.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn pick(&self, asks: &Asks, serial: u32) -> Result<Capture, NotSent> {
        let numbers = [asks.bits(), asks.how as u32, asks.pointer as u32, asks.max_rate, serial];
        self.make(object::PICK, numbers.map(Argument::Uint).into())
    }

    /// Streams again what `token` stands for, after the key or button event
    /// `serial`.
    ///
    /// # Errors
    ///
    /// [`NotSent::ZeroByte`] when the token has a zero byte in it, and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn restore(
        &self,
        token: &str,
        pointer: Pointer,
        max_rate: u32,
        serial: u32,
    ) -> Result<Capture, NotSent> {
        if token.contains('\0') {
            return Err(NotSent::ZeroByte);
        }
        let mut args = vec![text(token)];
        args.extend([pointer as u32, max_rate, serial].map(Argument::Uint));
        self.make(object::RESTORE, args)
    }

    /// Has the person point at a color for the window of `surface`, for
    /// `reason`, after the key or button event `serial`.
    ///
    /// # Errors
    ///
    /// [`NotSent::ZeroByte`] when the reason has a zero byte in it,
    /// [`NotSent::TooLong`] when it is longer than [`REASON_MOST`], and
    /// [`NotSent::Gone`] when the connection is gone.
    pub fn pick_color(
        &self,
        surface: &ObjectId,
        reason: &str,
        serial: u32,
    ) -> Result<PickedColor, NotSent> {
        if reason.contains('\0') {
            return Err(NotSent::ZeroByte);
        }
        if reason.len() > REASON_MOST {
            return Err(NotSent::TooLong);
        }
        let hears = Arc::new(HearsColor::default());
        let args = [
            Argument::NewId(ObjectId::null()),
            Argument::Object(surface.clone()),
            text(reason),
            Argument::Uint(serial),
        ];
        let made = Some((&COLOR, COLOR.version));
        let opcode = object::PICK_COLOR;
        let object = request(&self.backend, &self.object, opcode, args, Some(hears.clone()), made)?;
        Ok(PickedColor { backend: self.backend.clone(), object, hears })
    }

    fn make(
        &self,
        opcode: u16,
        args: Vec<Argument<ObjectId, std::os::fd::RawFd>>,
    ) -> Result<Capture, NotSent> {
        let hears = Arc::new(Hears::default());
        let args = std::iter::once(Argument::NewId(ObjectId::null())).chain(args);
        let made = Some((&STREAM, STREAM.version));
        let object = request(&self.backend, &self.object, opcode, args, Some(hears.clone()), made)?;
        Ok(Capture { backend: self.backend.clone(), object, hears })
    }
}

/// One capture of a program's.
#[derive(Debug)]
pub struct Capture {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl Capture {
    /// What the window server told since this was last asked, in the order it
    /// was told.
    pub fn told(&self) -> Vec<Told> {
        core::mem::take(&mut *self.hears.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Gives the frame `number` back, which the program reads no more.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn release(&self, number: u32) -> Result<(), NotSent> {
        let args = [Argument::Uint(number)];
        request(&self.backend, &self.object, stream::RELEASE, args, None, None).map(|_| ())
    }

    /// Ends the capture.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, stream::DESTROY, [], None, None).map(|_| ())
    }
}

/// What a color heard, if anything yet.
#[derive(Debug, Default)]
struct HearsColor(Mutex<Option<Result<[u8; 3], Reason>>>);

impl ObjectData for HearsColor {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let told = match (event.opcode, &event.args[..]) {
            (color::COLOR, &[Argument::Uint(rgb)]) => {
                let [_, red, green, blue] = rgb.to_be_bytes();
                Ok([red, green, blue])
            }
            (color::ENDED, &[Argument::Uint(reason)]) => Err(Reason::of(reason)),
            _ => return None,
        };
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(told);
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A color that the person is to point at for a program.
#[derive(Debug)]
pub struct PickedColor {
    backend: Backend,
    object: ObjectId,
    hears: Arc<HearsColor>,
}

impl PickedColor {
    /// The red, green and blue in sRGB, or why there is none: nothing before
    /// the window server said either, and after this told it.
    pub fn told(&self) -> Option<Result<[u8; 3], Reason>> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The program wants the color no more, or has it.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn stop(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, color::DESTROY, [], None, None).map(|_| ())
    }
}
