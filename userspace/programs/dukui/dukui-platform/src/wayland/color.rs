// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the screen that the person points at for the app
//! (`pick_color` of `dukovo_capture_v1`, dukovo-capture(7)). The window
//! server shows its magnifier and tells the app one color and no more.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wayland_client::Proxy;
use wayland_client::backend::Backend;
use window_protocols::capture::REASON_MOST;
use window_protocols::client::PickedColor;

use super::{Told, access};
use crate::capture;
use crate::{Event, PlatformError, WindowId};

/// One color, until the app has it, gives it up or is told that there is
/// none.
#[derive(Debug)]
pub(super) struct Link {
    color: Mutex<Option<PickedColor>>,
    backend: Backend,
}

impl Link {
    fn color(&self) -> MutexGuard<'_, Option<PickedColor>> {
        self.color.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl capture::Link for Link {
    /// A color has no frames.
    fn release(&self, _number: u32) {}

    fn stop(&self) {
        // One that is gone is found when the connection is read.
        if let Some(color) = self.color().take()
            && color.stop().is_ok()
        {
            let _ = self.backend.flush();
        }
    }
}

impl Told {
    /// Asks the window server to have the person point at a color for
    /// `window`, after the last thing they did, over the connection of
    /// `backend`.
    pub(super) fn pick_color(
        &mut self,
        id: u32,
        window: WindowId,
        reason: &str,
        backend: Backend,
    ) -> Result<Arc<dyn capture::Link>, PlatformError> {
        let captures = self.captures.as_ref();
        let captures = captures.ok_or(PlatformError::Lacks("colors of the screen"))?;
        let shown = self.windows.get(&window).ok_or(PlatformError::NoWindow(window))?;
        let asked = captures.pick_color(&shown.surface.id(), taken(reason), self.person_serial());
        let color = Mutex::new(Some(asked.map_err(access::not_sent)?));
        let link = Arc::new(Link { color, backend });
        self.colors.push((id, Arc::clone(&link)));
        Ok(link)
    }

    /// Takes in what the person pointed at, or why they did not.
    pub(super) fn hear_colors(&mut self) {
        let events = &mut self.events;
        self.colors.retain(|(id, link)| {
            let Some(told) = link.color().as_ref().map(PickedColor::told) else { return false };
            let Some(color) = told else { return true };
            events.push_back(Event::ColorPicked { id: *id, color });
            capture::Link::stop(&**link);
            false
        });
    }
}

/// As much of `reason` as the window server takes: one that is too long, or
/// has a zero byte in it, would end the connection.
fn taken(reason: &str) -> &str {
    let reason = reason.split('\0').next().unwrap_or_default();
    &reason[..reason.floor_char_boundary(REASON_MOST)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_window_server_that_has_colors_a_request_is_refused_and_not_awaited() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let backend = Backend::connect(ours).unwrap();
        let mut told = Told::default();
        let asked = told.pick_color(1, WindowId(1), "The ink", backend);
        assert!(matches!(asked, Err(PlatformError::Lacks(_))), "{asked:?}");
        told.hear_colors();
        assert!(told.events.is_empty() && told.colors.is_empty());
    }

    #[test]
    fn a_reason_is_cut_to_what_the_window_server_takes() {
        assert_eq!(taken("The ink"), "The ink");
        assert_eq!(taken("The\0ink"), "The");
        let long = "é".repeat(REASON_MOST);
        assert_eq!(taken(&long).len(), REASON_MOST);
        let odd = format!("x{long}");
        assert_eq!(taken(&odd).len(), REASON_MOST - 1, "a letter is not cut in two");
    }
}
