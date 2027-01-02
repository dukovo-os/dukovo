// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places in the app's windows that the system's Terminal shows in
//! (`dukovo_terminal_pane_v1`, dukovo-terminal-pane(7)).
//!
//! The UI thread opens a pane and asks things of it, each by what the person
//! did last. The thread that commits a window's frames says where its panes
//! are with the frame ([`Made::place`]), so the two share what was made.
//! Where a pane does not follow its window, `WAYLAND_DEBUG=1` shows whether
//! its `place` came before the frame's `commit`.

use std::collections::BTreeMap;
use std::fs::File;
use std::os::fd::AsFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::Proxy;
use wayland_client::backend::Backend;
use window_protocols::client::{Global, PaneTold, TerminalPane, TerminalPanes};

use super::{Told, access};
use crate::terminal_pane::{Link, Placed, Told as Heard};
use crate::{Event, PlatformError, WindowId};

/// The panes of an app.
#[derive(Debug, Default)]
pub(super) struct Panes {
    /// The global, of a window server that has one.
    pub(super) offered: Option<Global>,
    /// What makes panes, from the app's first one on.
    maker: Option<TerminalPanes>,
    pub(super) made: Made,
}

/// The panes that there are, by the numbers the app gave them.
#[derive(Clone, Debug, Default)]
pub(super) struct Made(Arc<Mutex<BTreeMap<u32, Pane>>>);

#[derive(Debug)]
struct Pane {
    object: TerminalPane,
    window: WindowId,
    /// The person closed it: no place counts until the app opens it again. A
    /// frame that was built before the app heard so may still name one.
    shut: bool,
}

impl Made {
    fn all(&self) -> MutexGuard<'_, BTreeMap<u32, Pane>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Says where the panes are that `panes` names, for the next commit of
    /// their window's surface. A connection that is gone is found when it is
    /// read.
    pub(super) fn place(&self, panes: &[Placed]) {
        if panes.is_empty() {
            return;
        }
        let all = self.all();
        for Placed { pane, place } in panes {
            if let Some(pane) = all.get(pane).filter(|pane| !pane.shut) {
                let [x, y, width, height] = *place;
                let _ = pane.object.place(x, y, width, height);
            }
        }
    }
}

/// What lets go of the pane of this number.
#[derive(Debug)]
struct Own {
    pane: u32,
    made: Made,
    backend: Backend,
}

impl Link for Own {
    fn let_go(&self) {
        let pane = self.made.all().remove(&self.pane);
        if pane.is_some_and(|pane| pane.object.close().is_ok()) {
            // The UI thread, which sends all else, may sleep.
            let _ = self.backend.flush();
        }
    }
}

impl Told {
    /// Asks for a Terminal in the pane `number` of `window`, in the folder
    /// that is open.
    pub(super) fn open_pane(
        &mut self,
        number: u32,
        window: WindowId,
        (folder, open): (&str, &File),
        backend: &Backend,
    ) -> Result<Arc<dyn Link>, PlatformError> {
        let lacks = PlatformError::Lacks("panes of Terminal");
        let Some((global, registry)) = self.panes.offered.zip(self.registry.as_ref()) else {
            return Err(lacks);
        };
        let shown = self.windows.get(&window).ok_or(PlatformError::NoWindow(window))?;
        if self.panes.maker.is_none() {
            let maker = TerminalPanes::bind(backend, &registry.id(), global);
            self.panes.maker = Some(maker.map_err(access::not_sent)?);
        }
        let maker = self.panes.maker.as_ref().ok_or(lacks)?;
        let serial = self.person_serial();
        let made = self.panes.made.clone();
        let mut all = made.all();
        if all.get(&number).is_none_or(|pane| pane.window != window) {
            let object = maker.pane(&shown.surface.id()).map_err(access::not_sent)?;
            let before = all.insert(number, Pane { object, window, shut: false });
            if let Some(before) = before {
                let _ = before.object.close();
            }
        }
        if let Some(pane) = all.get_mut(&number) {
            pane.object.open(folder, open.as_fd(), serial).map_err(access::not_sent)?;
            pane.shut = false;
        }
        Ok(Arc::new(Own { pane: number, made: made.clone(), backend: backend.clone() }))
    }

    /// Asks for `line`, which `number` names, at the prompt of `pane`.
    pub(super) fn line_in_pane(
        &self,
        pane: u32,
        number: u32,
        line: &str,
    ) -> Result<(), PlatformError> {
        let serial = self.person_serial();
        let all = self.panes.made.all();
        let pane = all.get(&pane).ok_or(PlatformError::Lacks("this pane"))?;
        pane.object.line(number, line, serial).map_err(access::not_sent)
    }

    /// Asks for the Terminal of `pane` back.
    pub(super) fn take_pane_back(&self, pane: u32) -> Result<(), PlatformError> {
        let serial = self.person_serial();
        let all = self.panes.made.all();
        let pane = all.get(&pane).ok_or(PlatformError::Lacks("this pane"))?;
        pane.object.take_back(serial).map_err(access::not_sent)
    }

    /// Takes in what each pane heard. One that the person closed is put away
    /// at once: the window server shows it again only once it was, and was
    /// then given a place.
    pub(super) fn hear_panes(&mut self) {
        if self.panes.maker.is_none() {
            return;
        }
        let mut shut = Vec::new();
        for (number, pane) in self.panes.made.all().iter_mut() {
            for told in pane.object.told() {
                let told = heard(told);
                if told == Heard::ClosedByPerson {
                    shut.push((*number, pane.window));
                }
                self.events.push_back(Event::Pane { pane: *number, told });
            }
        }
        for (number, window) in shut {
            let Some(shown) = self.windows.get(&window) else { continue };
            let _turn = shown.take_turn();
            self.panes.made.place(&[Placed { pane: number, place: Placed::AWAY }]);
            if let Some(pane) = self.panes.made.all().get_mut(&number) {
                pane.shut = true;
            }
            shown.surface.commit();
        }
    }

    /// The window `window` closes, and its panes before it.
    pub(super) fn close_panes_of(&self, window: WindowId) {
        for (_, pane) in self.panes.made.all().extract_if(.., |_, pane| pane.window == window) {
            let _ = pane.object.close();
        }
    }
}

/// What the window server told, as the app is told it.
fn heard(told: PaneTold) -> Heard {
    match told {
        PaneTold::State(state) => Heard::State(state),
        PaneTold::Answer(number, answer) => Heard::Answer(number, answer),
        PaneTold::CommandEnded => Heard::CommandEnded,
        PaneTold::ClosedByPerson => Heard::ClosedByPerson,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_window_server_that_has_panes_one_is_refused_and_nothing_is_bound() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let folder = File::open("/").unwrap();
        let mut told = Told::default();
        let asked = told.open_pane(1, WindowId(1), ("/", &folder), &backend);
        assert!(matches!(asked, Err(PlatformError::Lacks(_))), "{asked:?}");
        assert!(told.panes.maker.is_none());
        told.hear_panes();
        assert!(told.events.is_empty());
        assert!(told.line_in_pane(1, 1, "ls").is_err() && told.take_pane_back(1).is_err());
    }
}
