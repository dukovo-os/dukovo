// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop that shows a page, on the render thread beside those of games:
//! a page that scrolls costs the UI thread nothing.
//!
//! It rests until the engine drew something or says that it could. The
//! engine draws only when it is told of a frame, so a page draws as often as
//! the window it is in, and not at all while nobody sees that.

use std::sync::Arc;
use std::time::Duration;

use window_protocols::web::messages::Ask;

use super::WebCommand;
use super::link::Link;
use crate::game::{CanvasContent, Next, Redraw};
use crate::gpu::RenderFrame;
use crate::render::Painter;
use crate::time::FrameTime;

/// The longest that the engine is told a frame lasts.
const SLOWEST: Duration = Duration::from_millis(100);

/// Something new to draw of a page.
#[derive(Clone, Debug)]
pub(crate) struct Turn {
    link: Arc<Link>,
    number: u64,
}

impl Turn {
    pub(super) fn new(link: &Arc<Link>, number: u64) -> Turn {
        Turn { link: Arc::clone(link), number }
    }
}

impl PartialEq for Turn {
    fn eq(&self, other: &Turn) -> bool {
        Arc::ptr_eq(&self.link, &other.link) && self.number == other.number
    }
}

pub(super) struct PageLoop {
    link: Arc<Link>,
}

impl CanvasContent for PageLoop {
    type Input = Turn;
    type Command = WebCommand;

    fn new(turn: &Turn) -> PageLoop {
        PageLoop { link: Arc::clone(&turn.link) }
    }

    fn update(&mut self, turn: &Turn) -> Redraw {
        self.link = Arc::clone(&turn.link);
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<WebCommand>, painter: &mut Painter<'_>) -> Next {
        if self.link.draw(|pictures| pictures.draw(painter)) {
            // What the page draws now shows a frame after this one.
            let interval = frame.since_last().min(SLOWEST);
            let shows = (frame.shown_at() + interval) - FrameTime::at(0);
            self.link.ask(Ask::Frame { time: micros(shows), interval: short(micros(interval)) });
        }
        Next::Idle
    }
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

fn short(micros: u64) -> u32 {
    u32::try_from(micros).unwrap_or(u32::MAX)
}
