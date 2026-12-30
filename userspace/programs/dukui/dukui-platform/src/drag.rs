// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags: what the app gives to one that it starts ([`DragOut`]), what a
//! drag does over its windows ([`DragEvent`]), what it learns of one that
//! another program started ([`Incoming`]), and how its own one ended
//! ([`DragEnd`]) (section 16.4 of the design, ADR 1227).
//!
//! A drag of the app's own goes over its windows with nothing but its
//! place: the app holds what is dragged, and resolves a drop there itself.
//! Another program's says which kinds of data it has, and no more until it
//! was dropped: then each kind is read through a pipe, as the clipboard's
//! are ([`Dropped`]).

use std::fmt;
use std::io::PipeReader;
use std::sync::Arc;

use crate::clipboard::Offer;
use crate::{Modifiers, PlatformError};

/// What a drop does with what is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropEffect {
    /// It copies what is dragged.
    Copy,
    /// It moves what is dragged.
    Move,
    /// It makes a link to what is dragged. Wayland has no word for a
    /// link: the pointer shows a copy, and another program is told of one.
    Link,
}

/// A drag that the app starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragOut {
    /// What another program can read once it is dropped there. A drag that
    /// offers nothing goes over the app's own windows alone.
    pub offer: Offer,
    /// What a drop on another program may do. Of one on the app's own
    /// windows the app says so itself.
    pub effects: Vec<DropEffect>,
    /// The other program is to ask the person what the drop does.
    pub asks: bool,
    /// What shows with the pointer, everywhere but over the app's own
    /// windows, which draw it themselves.
    pub picture: Option<DragPicture>,
}

/// What shows with the pointer while something is dragged.
#[derive(Clone, PartialEq)]
pub struct DragPicture {
    /// Its width in pixels.
    pub width: u16,
    /// Its height in pixels.
    pub height: u16,
    /// How many pixels a point of a window has.
    pub scale: f64,
    /// Its pixels, four bytes each and row by row: blue, green, red and
    /// alpha, premultiplied.
    pub pixels: Vec<u8>,
    /// Where its corner is from the pointer, in points.
    pub corner: (f64, f64),
}

impl fmt::Debug for DragPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragPicture")
            .field("size", &(self.width, self.height))
            .field("scale", &self.scale)
            .field("corner", &self.corner)
            .finish_non_exhaustive()
    }
}

/// How a drag that the app started ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragEnd {
    /// It was dropped on one of the app's windows, which had its
    /// [`DragEvent::Drop`] before.
    Here,
    /// Another program took it, and says that it did this.
    Elsewhere(DropEffect),
    /// The person let go of it where no window of the app's is, and nothing
    /// there took it.
    LetGo,
    /// Nothing was dropped: it was let go on a window of the app's that does
    /// not take it, Escape was pressed, or its window is gone.
    Nowhere,
}

/// What a drag does over one of the app's windows, at places in the
/// window's points.
#[derive(Clone, Debug, PartialEq)]
pub enum DragEvent {
    /// The drag came onto the window at (`x`, `y`).
    Enter {
        /// Across.
        x: f64,
        /// Down.
        y: f64,
        /// What is known of it, if another program started it, and none if
        /// the app did.
        from: Option<Incoming>,
    },
    /// The drag moved to (`x`, `y`).
    Motion {
        /// Across.
        x: f64,
        /// Down.
        y: f64,
    },
    /// The person holds other modifiers now.
    Held(Modifiers),
    /// The program that drags shows another picture, which lies there from
    /// the pointer.
    Picture(PicturePlace),
    /// The drag left the window.
    Leave,
    /// The drag was let go over the window at (`x`, `y`). The app resolves
    /// the drop itself: of a drag of its own, [`crate::Event::DragEnded`]
    /// follows, and of another program's, it reads the data and says that
    /// it is done ([`Dropped`]).
    Drop {
        /// Across.
        x: f64,
        /// Down.
        y: f64,
    },
}

/// Where something lies from the pointer, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PicturePlace {
    /// Its left side.
    pub x: f64,
    /// Its top.
    pub y: f64,
    /// Its width.
    pub width: f64,
    /// Its height.
    pub height: f64,
}

/// What the app knows of a drag that another program started, while it is
/// over a window of the app's.
#[derive(Clone, Debug)]
pub struct Incoming {
    /// The kinds of data it has, as MIME types.
    pub kinds: Vec<String>,
    /// What its program lets a drop do.
    pub effects: Vec<DropEffect>,
    /// The app is to ask the person what the drop does.
    pub asks: bool,
    /// The modifiers the person holds, which a window without the keyboard
    /// does not hear.
    pub held: Modifiers,
    /// Where the picture lies that shows with the pointer, over the app's
    /// windows too: nowhere, with no size, if it has none.
    pub picture: PicturePlace,
    /// The data, once it was dropped.
    pub data: Arc<dyn Dropped>,
}

/// Two are equal when they say the same of one drag.
impl PartialEq for Incoming {
    fn eq(&self, other: &Incoming) -> bool {
        let said = |one: &Incoming| (one.asks, one.held, one.picture);
        self.kinds == other.kinds
            && self.effects == other.effects
            && said(self) == said(other)
            && Arc::ptr_eq(&self.data, &other.data)
    }
}

/// What another program dropped on a window of the app's. It is let go
/// when it is finished with, or with the last handle to it, and its
/// program then hears that nothing was dropped.
pub trait Dropped: fmt::Debug + Send + Sync {
    /// Asks for the data of the kind `mime`, which the drag has. It comes
    /// through the pipe whose read end is returned: the reader may wait
    /// for as long as the other program takes.
    ///
    /// # Errors
    ///
    /// When the drag has no such kind, was not dropped or is finished
    /// with, the window server is gone, or no pipe can be made.
    fn receive(&self, mime: &str) -> Result<PipeReader, PlatformError>;

    /// Says that all was read and what was done with it, which its program
    /// is told: a move has it take its own away. Nothing was done after
    /// all if there is no `effect`.
    fn finish(&self, effect: Option<DropEffect>);
}
