// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a game's view has the pointer, as its loop reads it.

/// Whether the pointer is held still for a game's view, which asked for it
/// with [`GameCanvas::pointer_lock`](crate::GameCanvas::pointer_lock).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerLock {
    /// The pointer goes where the person takes it. The view asked for
    /// nothing, or the person hasn't pressed anything in the window yet, or
    /// they have their pointer back.
    #[default]
    Free,
    /// The pointer stands still and is hidden. A mouse's motion is the
    /// [`movement`](crate::widget::PointerEvent::movement) of each move, and
    /// its place says nothing.
    Held,
    /// The view asked, and the pointer can't be held here: it is a tablet's,
    /// or a virtual machine or a helper from afar puts it at places. The
    /// game goes by [`position`](crate::widget::PointerEvent::position) in
    /// place of the motion, and has no need to say so. Once the person moves
    /// a mouse, it is [`Held`](PointerLock::Held).
    Refused,
}
