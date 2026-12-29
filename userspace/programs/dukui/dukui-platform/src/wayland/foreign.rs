// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The name of a window for other programs (`xdg-foreign-unstable-v2`), by
//! which one can put a dialog of its own over it, as the desktop's chooser
//! of files is; and the window that is such a dialog. windowd takes a window
//! by its name from the person's own programs alone.

use wayland_client::protocol::wl_surface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::dialog::v1::client::xdg_dialog_v1;
use wayland_protocols::xdg::foreign::zv2::client::{
    zxdg_exported_v2, zxdg_exporter_v2, zxdg_imported_v2, zxdg_importer_v2,
};
use wayland_protocols::xdg::shell::client::xdg_toplevel;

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

/// Another program's window that one of this program's is a modal dialog of,
/// for as long as this lives.
#[derive(Debug)]
pub(super) struct Over {
    window: zxdg_imported_v2::ZxdgImportedV2,
    dialog: Option<xdg_dialog_v1::XdgDialogV1>,
}

impl Drop for Over {
    fn drop(&mut self) {
        if let Some(dialog) = &self.dialog {
            dialog.destroy();
        }
        self.window.destroy();
    }
}

impl Told {
    /// Makes the window `id`, of `surface` and `toplevel`, which has not
    /// shown yet, a modal dialog of the window that is named `name`. None
    /// where the window server takes no window by its name from this program.
    pub(super) fn lay_over(
        &self,
        (id, name): (WindowId, &str),
        (surface, toplevel): (&wl_surface::WlSurface, &xdg_toplevel::XdgToplevel),
        handle: &QueueHandle<Told>,
    ) -> Option<Over> {
        let window = self.importer.as_ref()?.import_toplevel(name.to_owned(), handle, id);
        window.set_parent_of(surface);
        let dialog = self.dialogs.as_ref().map(|all| {
            let dialog = all.get_xdg_dialog(toplevel, handle, ());
            dialog.set_modal();
            dialog
        });
        Some(Over { window, dialog })
    }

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

impl Dispatch<zxdg_imported_v2::ZxdgImportedV2, WindowId> for Told {
    fn event(
        told: &mut Told,
        _: &zxdg_imported_v2::ZxdgImportedV2,
        event: zxdg_imported_v2::Event,
        dialog: &WindowId,
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        // The other window is not there, so the dialog is nobody's.
        if let zxdg_imported_v2::Event::Destroyed = event {
            told.events.push_back(Event::Close(*dialog));
        }
    }
}

delegate_noop!(Told: zxdg_exporter_v2::ZxdgExporterV2);
delegate_noop!(Told: zxdg_importer_v2::ZxdgImporterV2);
