// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program hears when its window's frames must arrive
//! (`dukovo_frame_clock_v1`, dukovo-frame-clock(7)), and keeps what it
//! heard.

use wayland_client::Proxy;
use window_protocols::client::FrameClock;

use crate::{Client, Outcome};

pub use window_protocols::frame_clock::Timing;

/// What the window server last said of the window's frame clock, as of
/// the last batch that ended in `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paced {
    /// The name of the screen the window follows, as the `wl_output`
    /// the event named says it; none while the window server has not
    /// said.
    pub screen: Option<String>,
    /// The screen's refresh and the lead, once said.
    pub timing: Option<Timing>,
    /// The size in pixels of that screen, once said (version 2).
    pub size: Option<(u32, u32)>,
    /// How many times the window server hinted that the window will be
    /// shown soon (version 2).
    pub hinted: u32,
    /// How many times it said the show will not come (version 2).
    pub canceled: u32,
    /// How many batches ended in `done`.
    pub batches: u32,
}

impl Client {
    /// Asks for the frame clock of the window, which every program may.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server does not offer frame
    /// clocks, or is gone: asking for a second clock of the window is
    /// the protocol's error, which ends the connection.
    pub fn hear_frame_clock(&mut self) -> Outcome {
        self.hear_frame_clock_of_version(u32::MAX)
    }

    /// Asks for the frame clock of the window with a manager bound in
    /// the version `version`, or the window server's own if that is
    /// earlier: a program that speaks an earlier version of the
    /// protocol than the window server's.
    ///
    /// # Errors
    ///
    /// As [`Client::hear_frame_clock`].
    pub fn hear_frame_clock_of_version(&mut self, version: u32) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some((name, offered))) = (&self.told.registry, self.told.clocks)
        else {
            return Err("the window server offers no frame clock".into());
        };
        let global = (name, offered.min(version));
        let surface = self.window()?.surface.id();
        let clock = FrameClock::of(&backend, &registry.id(), global, &surface)?;
        if let Some(window) = &mut self.window {
            window.clock = Some(clock);
        }
        self.sent()
    }

    /// Asks for the frame clock of a surface that has no role, which
    /// only a program that breaks the protocol does.
    ///
    /// # Errors
    ///
    /// Always, when the window server keeps to the protocol: the error
    /// it ends the connection with.
    pub fn hear_frame_clock_of_a_plain_surface(&mut self) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global), Some(compositor)) =
            (&self.told.registry, self.told.clocks, &self.told.compositor)
        else {
            return Err("the window server offers no frame clock".into());
        };
        let surface = compositor.create_surface(&self.queue.handle(), ());
        // The clock is let go of with the connection.
        let _clock = FrameClock::of(&backend, &registry.id(), global, &surface.id())?;
        self.sent()
    }

    /// What the window server said of the window's frame clock, once
    /// the program has all it sent.
    ///
    /// # Errors
    ///
    /// When the window has no frame clock, or the window server is
    /// gone.
    pub fn frame_clock_said(&mut self) -> Outcome<Paced> {
        self.caught_up()?;
        let clock = self.window()?.clock.as_ref().ok_or("the window has no frame clock")?;
        let said = clock.said();
        let screen = said.output.and_then(|output| {
            let (global, _) = self.told.outputs.iter().find(|(_, bound)| bound.id() == output)?;
            let (_, screen) = self.told.screens.iter().find(|(name, _)| name == global)?;
            Some(screen.name.clone())
        });
        Ok(Paced {
            screen,
            timing: said.timing,
            size: said.screen,
            hinted: said.hinted,
            canceled: said.canceled,
            batches: said.batches,
        })
    }
}
