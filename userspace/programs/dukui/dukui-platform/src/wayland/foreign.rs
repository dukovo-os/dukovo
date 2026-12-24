// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The name of a window for other programs (`xdg-foreign-unstable-v2`), by
//! which one can put a dialog of its own over it, as the desktop's chooser
//! of files is. windowd takes a window by its name from the person's own
//! programs alone.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::foreign::zv2::client::{zxdg_exported_v2, zxdg_exporter_v2};

use super::Told;
use crate::{Event, PlatformError, WindowId};

/// What the window server knows a window by for other programs, for as long
/// as this lives.
#[derive(Debug)]
pub(super) struct Exported {
    object: zxdg_exported_v2::ZxdgExportedV2,
    handle: Option<String>,
}

impl Drop for Exported {
    fn drop(&mut self) {
        self.object.destroy();
    }
}

impl Told {
    /// Asks for the name of the window `id`, which comes as an event: at
    /// once if the window server gave it one before.
    pub(super) fn export(
        &mut self,
        id: WindowId,
        handle: &QueueHandle<Told>,
    ) -> Result<(), PlatformError> {
        let exporter = self.exporter.as_ref();
        let exporter = exporter.ok_or(PlatformError::Lacks("zxdg_exporter_v2"))?;
        let (window, _) = self.toplevel_window(id)?;
        match &window.exported {
            Some(Exported { handle: Some(name), .. }) => {
                let event = Event::Exported { window: id, handle: name.clone() };
                self.events.push_back(event);
            }
            // Its name is on the way.
            Some(_) => {}
            None => {
                let object = exporter.export_toplevel(&window.surface, handle, id);
                let exported = Exported { object, handle: None };
                if let Some(window) = self.windows.get_mut(&id) {
                    window.exported = Some(exported);
                }
            }
        }
        Ok(())
    }
}

impl Dispatch<zxdg_exported_v2::ZxdgExportedV2, WindowId> for Told {
    fn event(
        told: &mut Told,
        _: &zxdg_exported_v2::ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        window: &WindowId,
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        let zxdg_exported_v2::Event::Handle { handle } = event else { return };
        let open = told.windows.get_mut(window);
        if let Some(exported) = open.and_then(|window| window.exported.as_mut()) {
            exported.handle = Some(handle.clone());
            told.events.push_back(Event::Exported { window: *window, handle });
        }
    }
}

delegate_noop!(Told: zxdg_exporter_v2::ZxdgExporterV2);
