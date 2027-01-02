// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panes of Terminal that an app opened, which a test plays the window
//! server of: what that would tell is pushed as
//! [`Event::Pane`](crate::Event::Pane), and what the app asked is read from
//! [`Headless::panes`].

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{Headless, Server, locked};
use crate::terminal_pane::{Link, Placed};
use crate::{PlatformError, WindowId};

/// A pane that the app opened.
#[derive(Clone, Debug)]
pub struct Pane {
    /// The number the app gave it.
    pub number: u32,
    /// The window it is in.
    pub window: WindowId,
    /// The folder of each time the app opened it.
    pub opened: Vec<PathBuf>,
    /// The lines the app asked for that nobody took, each with its number.
    pub lines: Vec<(u32, String)>,
    /// How often the app asked for its Terminal back.
    pub taken_back: usize,
    own: Arc<Own>,
}

impl Pane {
    /// Whether the app let go of it, or its window closed.
    pub fn is_gone(&self) -> bool {
        self.own.0.load(Ordering::Acquire)
    }
}

/// Whether the app let go of a pane.
#[derive(Debug, Default)]
struct Own(AtomicBool);

impl Link for Own {
    fn let_go(&self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Headless {
    /// Whether the window server has panes at all, which it does otherwise.
    pub fn set_shows_terminals(&mut self, shows: bool) {
        self.lacks_panes = !shows;
    }

    /// The panes the app opened since the window server came up, in order.
    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    /// Where the frames of `window` last said that its pane `pane` is. None
    /// for one that is put away, or whose place no frame said.
    pub fn pane_place(&self, window: WindowId, pane: u32) -> Option<[i32; 4]> {
        let place = locked(&self.screen).windows.get(&window)?.panes.get(&pane).copied()?;
        (place != Placed::AWAY).then_some(place)
    }

    /// Takes the lines that the app asked for in the pane `pane`.
    pub fn take_pane_lines(&mut self, pane: u32) -> Vec<(u32, String)> {
        let pane = self.panes.iter_mut().find(|known| known.number == pane);
        pane.map_or_default(|pane| std::mem::take(&mut pane.lines))
    }

    pub(super) fn pane_opened(
        &mut self,
        number: u32,
        window: WindowId,
        folder: &str,
        open: &File,
    ) -> Result<Arc<dyn Link>, PlatformError> {
        if self.server != Server::Up {
            return Err(PlatformError::Gone);
        }
        if self.lacks_panes {
            return Err(PlatformError::Lacks("panes of Terminal"));
        }
        open.metadata()?;
        let known = |pane: &Pane| (pane.number, pane.window) == (number, window) && !pane.is_gone();
        let at = self.panes.iter().position(known).unwrap_or_else(|| {
            let own = Arc::default();
            let (opened, lines) = (Vec::new(), Vec::new());
            self.panes.push(Pane { number, window, opened, lines, taken_back: 0, own });
            self.panes.len() - 1
        });
        let pane = &mut self.panes[at];
        pane.opened.push(folder.into());
        Ok(Arc::clone(&pane.own) as Arc<dyn Link>)
    }

    pub(super) fn open_pane_of(&mut self, number: u32) -> Result<&mut Pane, PlatformError> {
        let open = |pane: &&mut Pane| pane.number == number && !pane.is_gone();
        self.panes.iter_mut().find(open).ok_or(PlatformError::Lacks("this pane"))
    }

    pub(super) fn close_panes_of(&mut self, window: WindowId) {
        for pane in self.panes.iter().filter(|pane| pane.window == window) {
            pane.own.let_go();
        }
    }
}
