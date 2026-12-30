// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of one program that is a dialog of another program's
//! (`xdg_foreign`, ADR 1226), as the chooser is: Atlas's window, in which the
//! person chooses files for an app.
//!
//! The app exports its window and is given a name for it that nobody can
//! guess. It passes the name on with what it asks docd(8), and the chooser
//! imports the window by it. From then on the chooser is a dialog of that
//! window as one of the app's own would be, and a modal one is fastened to it
//! (`windows::dialogs`).
//!
//! Every program can export its windows but one that is elevated, whose
//! windows no other program's go with. Only the person's own programs can
//! import: an app in a sandbox puts no window on another's, by whatever name
//! it learned.
//!
//! A dialog of another program's window has the keyboard when the person works
//! in that window, and otherwise waits there for them ([`Shell::waits_there`]).
//! So an app that asks for a chooser while they are elsewhere takes no key.
//! Where the window that it names is not there, or did not show yet, nobody
//! can work in it, and the dialog waits behind like one of another window.

use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::foreign::zv2::server::zxdg_exported_v2::ZxdgExportedV2;
use smithay::reexports::wayland_protocols::xdg::foreign::zv2::server::zxdg_exporter_v2::ZxdgExporterV2;
use smithay::reexports::wayland_protocols::xdg::foreign::zv2::server::zxdg_imported_v2::{
    self, ZxdgImportedV2,
};
use smithay::reexports::wayland_protocols::xdg::foreign::zv2::server::zxdg_importer_v2::ZxdgImporterV2;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, delegate_dispatch,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::xdg_foreign::{
    XdgExportedUserData, XdgForeignHandler, XdgForeignState, XdgImportedUserData,
};

use crate::clients::{Kind, Peer};
use crate::shell::Shell;

/// Marks the surface of a window that its program made a dialog of another
/// program's window, whether or not that is there.
struct OfAnother;

impl Shell {
    /// Whether `window`, which shows for the first time, is a dialog of
    /// another program's window and waits there until the person comes to it;
    /// none for a window that is no such dialog.
    pub fn waits_there(&self, window: &Window) -> Option<bool> {
        let program = |window: &Window| window.wl_surface()?.client();
        let Some(of) = self.windows.parent(window) else {
            let surface = window.wl_surface()?;
            let is_dialog =
                with_states(&surface, |states| states.data_map.get::<OfAnother>().is_some());
            return is_dialog.then_some(true);
        };
        if program(of) == program(window) {
            return None;
        }
        // The person may be in another dialog that is fastened to the same
        // window, which this one would be out of sight behind.
        let holder = self.windows.holder(window);
        Some(self.active().is_none_or(|active| self.windows.holder(active) != holder))
    }
}

impl XdgForeignHandler for Shell {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.foreign
    }
}

impl GlobalDispatch<ZxdgExporterV2, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        exporter: New<ZxdgExporterV2>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(exporter, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        !Peer::of(&client).who.kind.elevated()
    }
}

impl GlobalDispatch<ZxdgImporterV2, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        importer: New<ZxdgImporterV2>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(importer, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        Peer::of(&client).who.kind == Kind::Own
    }
}

delegate_dispatch!(Shell: [ZxdgExporterV2: ()] => XdgForeignState);
delegate_dispatch!(Shell: [ZxdgImporterV2: ()] => XdgForeignState);
delegate_dispatch!(Shell: [ZxdgExportedV2: XdgExportedUserData] => XdgForeignState);

impl Dispatch<ZxdgImportedV2, XdgImportedUserData> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        imported: &ZxdgImportedV2,
        request: zxdg_imported_v2::Request,
        name: &XdgImportedUserData,
        display: &DisplayHandle,
        init: &mut DataInit<'_, Shell>,
    ) {
        if let zxdg_imported_v2::Request::SetParentOf { surface } = &request {
            with_states(surface, |states| {
                states.data_map.insert_if_missing_threadsafe(|| OfAnother);
            });
        }
        <XdgForeignState as Dispatch<ZxdgImportedV2, XdgImportedUserData, Shell>>::request(
            shell, client, imported, request, name, display, init,
        );
    }

    fn destroyed(
        shell: &mut Shell,
        client: ClientId,
        imported: &ZxdgImportedV2,
        name: &XdgImportedUserData,
    ) {
        <XdgForeignState as Dispatch<ZxdgImportedV2, XdgImportedUserData, Shell>>::destroyed(
            shell, client, imported, name,
        );
    }
}
