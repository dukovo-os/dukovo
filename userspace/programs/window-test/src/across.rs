// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the program has to do with another's: drags of any kind of data
//! into another program's window, with a picture (`dukovo_drag_v1`, ADR
//! 1227), and a dialog of another program's window (`xdg_foreign`, ADR
//! 1226).

use std::os::fd::AsFd;
use std::time::Duration;

use wayland_client::protocol::wl_surface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::foreign::zv2::client::{
    zxdg_exported_v2, zxdg_exporter_v2, zxdg_imported_v2, zxdg_importer_v2,
};
use window_protocols::client::{self, DragTold};

use crate::{Client, Outcome, Told};

/// What the program was told of other programs' windows and drags.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// The global the program hears of a drag over it through.
    pub(crate) hands: Option<client::Global>,
    pub(crate) exporter: Option<zxdg_exporter_v2::ZxdgExporterV2>,
    pub(crate) importer: Option<zxdg_importer_v2::ZxdgImporterV2>,
    /// The windows the program exported.
    exported: Vec<zxdg_exported_v2::ZxdgExportedV2>,
    /// The name the last of them was given.
    name: Option<String>,
    /// The other programs' windows it imported.
    imported: Vec<zxdg_imported_v2::ZxdgImportedV2>,
    /// How many of those the window server said are gone.
    gone: usize,
    drag: Option<client::Drag>,
}

/// The picture of a drag.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    /// Its size in pixels, with the pattern of `seed`.
    pub size: (u32, u32),
    /// The seed of its pattern.
    pub seed: u32,
    /// Where its corner is from the pointer.
    pub corner: (i32, i32),
}

impl Client {
    /// Starts a drag as [`Client::drag`] does, which has `text` in each of
    /// `kinds`, with `picture` under the pointer.
    ///
    /// # Errors
    ///
    /// As [`Client::drag`].
    pub fn drag_as(&mut self, kinds: &[&str], text: &str, picture: Option<Picture>) -> Outcome {
        let origin = self.window.as_ref().ok_or("the program has no window")?.surface.clone();
        let serial = self.told.pressed.unwrap_or(0);
        let Some(Picture { size, seed, corner }) = picture else {
            return self.drag_all(&origin, (kinds, text), None, serial);
        };
        let handle = self.queue.handle();
        let compositor = self.told.compositor.as_ref().ok_or("no surfaces")?;
        let surface = compositor.create_surface(&handle, ());
        self.drag_all(&origin, (kinds, text), Some(&surface), serial)?;
        self.draw_picture(&surface, size, seed, corner)
    }

    fn draw_picture(
        &mut self,
        surface: &wl_surface::WlSurface,
        size: (u32, u32),
        seed: u32,
        (x, y): (i32, i32),
    ) -> Outcome {
        let (buffer, _) = self.buffer(size, &Client::pattern(size, seed))?;
        surface.attach(Some(&buffer), 0, 0);
        surface.offset(x, y);
        surface.damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        surface.commit();
        self.sent()
    }

    /// The kinds of data of the drag that is over the program, once the
    /// window server has said all it has to: none for no drag.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn drag_kinds(&mut self) -> Outcome<Option<Vec<String>>> {
        self.caught_up()?;
        Ok(self.told.clipboard.dragged.as_ref().map(|over| over.kinds.clone()))
    }

    /// Keeps what is dropped on the program from here on until
    /// [`Client::finish_drop`].
    pub fn keep_drops(&mut self) {
        self.told.clipboard.keeps_drops = true;
    }

    /// Reads data of the kind `kind` from what was dropped on the program,
    /// or from the drag that is over it.
    ///
    /// # Errors
    ///
    /// When there is neither, the data did not come within `patience`, or
    /// the window server is gone.
    pub fn read_drag(&mut self, kind: &str, patience: Duration) -> Outcome<String> {
        self.caught_up()?;
        let kept = &self.told.clipboard;
        let over = kept.dropped.as_ref().or(kept.dragged.as_ref()).ok_or("nothing is dragged")?;
        let (ours, theirs) = sysapi::fd::pipe().map_err(|err| err.to_string())?;
        over.offer.receive(kind.to_owned(), theirs.as_fd());
        drop(theirs);
        self.read(ours, patience)
    }

    /// Is done with what was dropped on the program.
    ///
    /// # Errors
    ///
    /// When nothing was, or the window server is gone.
    pub fn finish_drop(&mut self) -> Outcome {
        let over = self.told.clipboard.dropped.take().ok_or("nothing was dropped")?;
        over.offer.finish();
        over.offer.destroy();
        self.sent()
    }

    /// The kinds of data that were read of what the program copied or
    /// dragged since this was last asked, in order.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn asked_for(&mut self) -> Outcome<Vec<String>> {
        self.caught_up()?;
        Ok(std::mem::take(&mut self.told.clipboard.asked_for))
    }

    /// Hears of drags over the program beside the drags themselves.
    ///
    /// # Errors
    ///
    /// When the window server offers the program no `dukovo_drag_v1`, or is
    /// gone.
    pub fn hear_of_drags(&mut self) -> Outcome {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.across.hands) else {
            return Err("the window server offers no dukovo_drag_v1".to_owned());
        };
        let drag = client::Drag::bind(&self.connection.backend(), &registry.id(), global)?;
        self.told.across.drag = Some(drag);
        self.sent()
    }

    /// What it heard of them since this was last asked.
    ///
    /// # Errors
    ///
    /// When it does not hear of them, or the window server is gone.
    pub fn drags_told(&mut self) -> Outcome<Vec<DragTold>> {
        self.caught_up()?;
        let drag = self.told.across.drag.as_ref();
        Ok(drag.ok_or("the program does not hear of drags")?.told())
    }

    /// Lets another program make a dialog of the window, and returns the
    /// name it does so by.
    ///
    /// # Errors
    ///
    /// When the program is offered no `zxdg_exporter_v2` or has no window,
    /// or the window server is gone.
    pub fn export(&mut self) -> Outcome<String> {
        let handle = self.queue.handle();
        let surface = self.window.as_ref().ok_or("the program has no window")?.surface.clone();
        let exporter = self.told.across.exporter.as_ref().ok_or("no zxdg_exporter_v2")?;
        let exported = exporter.export_toplevel(&surface, &handle, ());
        self.told.across.exported.push(exported);
        self.awaited(|told| told.across.name.take())
    }

    /// Makes the window a modal dialog of the window of another program that
    /// has the name `name`.
    ///
    /// # Errors
    ///
    /// When the program is offered no `zxdg_importer_v2` or no modal dialogs,
    /// or has no window, or the window server is gone.
    pub fn belong_to(&mut self, name: &str) -> Outcome {
        let handle = self.queue.handle();
        let window = self.window.as_ref().ok_or("the program has no window")?;
        let (surface, toplevel) = (window.surface.clone(), window.toplevel.clone());
        let dialogs = self.told.dialogs.manager.as_ref().ok_or("no xdg_wm_dialog_v1")?;
        dialogs.get_xdg_dialog(&toplevel, &handle, ()).set_modal();
        let importer = self.told.across.importer.as_ref().ok_or("no zxdg_importer_v2")?;
        let imported = importer.import_toplevel(name.to_owned(), &handle, ());
        imported.set_parent_of(&surface);
        self.told.across.imported.push(imported);
        self.sent()
    }

    /// How many windows of other programs that the program made dialogs of
    /// are gone, or never were.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn parents_gone(&mut self) -> Outcome<usize> {
        self.caught_up()?;
        Ok(self.told.across.gone)
    }
}

impl Dispatch<zxdg_exported_v2::ZxdgExportedV2, ()> for Told {
    fn event(
        told: &mut Told,
        _exported: &zxdg_exported_v2::ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            told.across.name = Some(handle);
        }
    }
}

impl Dispatch<zxdg_imported_v2::ZxdgImportedV2, ()> for Told {
    fn event(
        told: &mut Told,
        _imported: &zxdg_imported_v2::ZxdgImportedV2,
        event: zxdg_imported_v2::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zxdg_imported_v2::Event::Destroyed = event {
            told.across.gone += 1;
        }
    }
}

delegate_noop!(Told: zxdg_exporter_v2::ZxdgExporterV2);
delegate_noop!(Told: zxdg_importer_v2::ZxdgImporterV2);
