// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What draws a view of its own in a window: a game's loop, which
//! `game_canvas` shows (section 22.10), with all that its file needs beside
//! the prelude, and a GPU view's handles across the seam, in `vk` (section
//! 22.4).

pub use dukui_render::gpu::*;

pub use crate::game::{
    CanvasContent, FixedStep, FrameInput, GameTheme, InputEvent, KeyCapture, Next, PointerLock,
    Redraw, RenderFrame, Step, Steps,
};
pub use crate::render::{Pose, Sprite};
pub use crate::widget::{
    KeyCode, KeyEvent, KeyPhase, KeySet, PointerButton, PointerEvent, PointerKind, PointerPhase,
    ScrollDelta,
};
