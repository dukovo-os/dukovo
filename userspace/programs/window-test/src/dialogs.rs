// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program's dialogs and menus: windows it names another of its
//! windows the parent of (xdg-shell's `set_parent`), which may be modal
//! (xdg-dialog-v1), and popups that the window server may flip and
//! slide to keep on the screen (`xdg_positioner`'s constraint
//! adjustment).

use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_buffer, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::dialog::v1::client::{xdg_dialog_v1, xdg_wm_dialog_v1};
use wayland_protocols::xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel};
use window_protocols::client;

use crate::{Client, Heard, Outcome, Role, Told};

/// A rectangle of a window, from the top left corner of what its
/// program draws: x, y, width and height.
pub type Area = (i32, i32, i32, i32);

/// A surface of the program's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The window.
    Window,
    /// The dialog of this number ([`Client::dialog`]).
    Dialog(usize),
    /// Another: a popup, or the pointer's picture.
    Other,
}

/// A dialog, as the program keeps it.
#[derive(Debug)]
pub(crate) struct Dialog {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    modal: Option<xdg_dialog_v1::XdgDialogV1>,
    shown: wl_buffer::WlBuffer,
}

/// What the window server told of a dialog.
#[derive(Debug, Default)]
pub(crate) struct DialogTold {
    /// The serial of the configure the dialog is to answer.
    configured: Option<u32>,
    /// Whether the window server last said it is the window the person
    /// works in.
    active: bool,
}

/// What the program was told of its dialogs and its menu.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// The global the program says a window is a modal dialog through.
    pub(crate) manager: Option<xdg_wm_dialog_v1::XdgWmDialogV1>,
    dialogs: Vec<DialogTold>,
    /// Whether each dialog the program shows asks to be kept above.
    above: bool,
    /// Where the window server last placed the popup, and the token of
    /// the last move of it it answered.
    pub(crate) placed: Option<Area>,
    repositioned: Option<u32>,
    /// The surface the keyboard is on.
    pub(crate) keyboard: Option<wl_surface::WlSurface>,
}

impl Client {
    /// Shows a dialog of `width` by `height` with the pattern of
    /// `seed`, of the window or of the dialog numbered `of`, and modal
    /// if `modal`. Returns the dialog's number once the window server
    /// has its pixels.
    ///
    /// # Errors
    ///
    /// When no window or no such dialog shows, the window server does
    /// not offer modal dialogs and one is asked for, or it is gone or
    /// does not answer.
    pub fn dialog(
        &mut self,
        (width, height): (u32, u32),
        seed: u32,
        of: Option<usize>,
        modal: bool,
    ) -> Outcome<usize> {
        let handle = self.queue.handle();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let number = self.dialogs.len();
        let parent = match of {
            Some(of) => &self.dialogs.get(of).ok_or("no such dialog")?.toplevel,
            None => &self.window()?.toplevel,
        };
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, Role::Dialog(number));
        let toplevel = role.get_toplevel(&handle, number);
        toplevel.set_title("window-test dialog".into());
        toplevel.set_parent(Some(parent));
        let modal = match (modal, &self.told.dialogs.manager) {
            (false, _) => None,
            (true, None) => return Err("the window server offers no xdg_wm_dialog_v1".into()),
            (true, Some(manager)) => {
                let dialog = manager.get_xdg_dialog(&toplevel, &handle, ());
                dialog.set_modal();
                Some(dialog)
            }
        };
        if self.told.dialogs.above {
            let backend = self.connection.backend();
            let (Some(registry), Some(global)) = (&self.told.registry, self.told.title_bars) else {
                return Err("the window server offers no title bars".into());
            };
            let bar = client::TitleBar::of(&backend, &registry.id(), global, &toplevel.id())?;
            bar.keep_full()?;
            bar.set_above(true)?;
        }
        self.told.dialogs.dialogs.push(DialogTold::default());
        surface.commit();
        let serial = self.awaited(|told| told.dialogs.dialogs[number].configured.take())?;
        role.ack_configure(serial);
        let shown = self.buffer((width, height), &Client::pattern((width, height), seed))?;
        surface.attach(Some(&shown.0), 0, 0);
        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.frame(&handle, ());
        surface.commit();
        self.dialogs.push(Dialog { surface, role, toplevel, modal, shown: shown.0 });
        let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
        self.wait(Duration::from_secs(10), frame)?;
        Ok(number)
    }

    /// Has the dialog numbered `number` be one of the window's, or a window
    /// of its own.
    ///
    /// # Errors
    ///
    /// When there is no window or no such dialog, or the window server is
    /// gone.
    pub fn fasten(&mut self, number: usize, on: bool) -> Outcome {
        let window = self.window()?.toplevel.clone();
        let dialog = self.dialogs.get(number).ok_or("no such dialog")?;
        dialog.toplevel.set_parent(on.then_some(&window));
        self.sent()
    }

    /// Has each dialog the program shows from here on ask to be kept
    /// above the other windows from its first commit.
    pub fn keep_dialogs_above(&mut self) {
        self.told.dialogs.above = true;
    }

    /// Says that the dialog numbered `number` is modal, or is not.
    ///
    /// # Errors
    ///
    /// When there is no such dialog, or no modal one, or the window
    /// server is gone.
    pub fn set_modal(&mut self, number: usize, modal: bool) -> Outcome {
        let dialog = self.dialogs.get(number).ok_or("no such dialog")?;
        let said = dialog.modal.as_ref().ok_or("the dialog was never modal")?;
        if modal {
            said.set_modal();
        } else {
            said.unset_modal();
        }
        self.sent()
    }

    /// Takes the dialog numbered `number` away, as a program does whose
    /// person answered it. The numbers of the others stay.
    ///
    /// # Errors
    ///
    /// When there is no such dialog, or the window server is gone.
    pub fn end_dialog(&mut self, number: usize) -> Outcome {
        let dialog = self.dialogs.get(number).ok_or("no such dialog")?;
        if let Some(modal) = &dialog.modal {
            modal.destroy();
        }
        dialog.toplevel.destroy();
        dialog.role.destroy();
        dialog.surface.destroy();
        dialog.shown.destroy();
        self.sent()
    }

    /// Whether the dialog numbered `number` is the window the person
    /// works in, as the window server last said once it has said all it
    /// has to.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn dialog_active(&mut self, number: usize) -> Outcome<bool> {
        self.sent()?;
        Ok(self.told.dialogs.dialogs.get(number).is_some_and(|dialog| dialog.active))
    }

    /// The surface of the program's the keyboard is on, if any, once
    /// the window server has said all it has to.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn keyboard_on(&mut self) -> Outcome<Option<Surface>> {
        self.sent()?;
        let Some(on) = self.told.dialogs.keyboard.as_ref() else { return Ok(None) };
        Ok(Some(self.surface_of(on)))
    }

    /// Which of the program's surfaces `on` is.
    pub(crate) fn surface_of(&self, on: &wl_surface::WlSurface) -> Surface {
        if self.window.as_ref().is_some_and(|window| window.surface == *on) {
            return Surface::Window;
        }
        let dialog = self.dialogs.iter().position(|dialog| dialog.surface == *on);
        dialog.map_or(Surface::Other, Surface::Dialog)
    }

    /// The surface of the dialog numbered `number`.
    pub(crate) fn dialog_surface(&self, number: usize) -> Outcome<wl_surface::WlSurface> {
        Ok(self.dialogs.get(number).ok_or("no such dialog")?.surface.clone())
    }

    /// Shows a menu of the window, `width` by `height` with the pattern
    /// of `seed`, under the area `anchor` of the window and from its
    /// left side, as a menu under a button is: one the window server
    /// may flip above the area and slide along the screen's edge to
    /// keep it on the screen. Returns where the window server placed
    /// it, from the window's corner.
    ///
    /// # Errors
    ///
    /// When no window shows, or the window server is gone or does not
    /// answer.
    pub fn menu(&mut self, (width, height): (u32, u32), anchor: Area, seed: u32) -> Outcome<Area> {
        let handle = self.queue.handle();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let places = menu_places(shell, &handle, (width, height), anchor);
        let surface = compositor.create_surface(&handle, ());
        let role = shell.get_xdg_surface(&surface, &handle, Role::Popup);
        let popup = role.get_popup(Some(&self.window()?.role), &places, &handle, ());
        places.destroy();
        surface.commit();
        let serial = self.awaited(|told| told.popup_configured.take())?;
        let placed = self.told.dialogs.placed.ok_or("the popup was not placed")?;
        let shown = self.buffer((width, height), &Client::pattern((width, height), seed))?;
        role.ack_configure(serial);
        surface.attach(Some(&shown.0), 0, 0);
        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.commit();
        self.close_popup();
        self.popup = Some(crate::Popup { surface, role, popup, shown });
        self.sent()?;
        Ok(placed)
    }

    /// Asks for the menu to be placed again, under the area `anchor`
    /// of the window, as a program does whose button moved. Returns
    /// where the window server placed it.
    ///
    /// # Errors
    ///
    /// When no menu shows, the window server answers with another
    /// token, or it is gone or does not answer.
    pub fn move_menu(&mut self, anchor: Area, token: u32) -> Outcome<Area> {
        let handle = self.queue.handle();
        let Some(shell) = &self.told.shell else {
            return Err("the window server offers no windows".into());
        };
        let popup = self.popup.as_ref().ok_or("no menu shows")?;
        let size = self.popup_size()?;
        let places = menu_places(shell, &handle, size, anchor);
        popup.popup.reposition(&places, token);
        places.destroy();
        let serial = self.awaited(|told| told.popup_configured.take())?;
        if self.told.dialogs.repositioned.take() != Some(token) {
            return Err("the window server answered another move".into());
        }
        let placed = self.told.dialogs.placed.ok_or("the popup was not placed")?;
        let popup = self.popup.as_ref().ok_or("no menu shows")?;
        popup.role.ack_configure(serial);
        popup.surface.commit();
        self.sent()?;
        Ok(placed)
    }

    /// The size of the popup that shows, as it was last placed.
    fn popup_size(&self) -> Outcome<(u32, u32)> {
        let (_, _, width, height) = self.told.dialogs.placed.ok_or("no menu shows")?;
        Ok((width as u32, height as u32))
    }

    /// Waits up to ten seconds for `what` to take something of what the
    /// window server told, and returns that.
    pub(crate) fn awaited<T>(
        &mut self,
        mut what: impl FnMut(&mut Told) -> Option<T>,
    ) -> Outcome<T> {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(found) = what(&mut self.told) {
                return Ok(found);
            }
            if Instant::now() >= until {
                return Err("the window server did not answer".into());
            }
            self.turn(Duration::from_millis(100))?;
        }
    }
}

/// A positioner for a menu of `size` under the area `anchor` of its
/// window: from the area's bottom left corner down and to the right,
/// flipped above the area or slid along the screen's edges to stay on
/// the screen.
fn menu_places(
    shell: &wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase,
    handle: &QueueHandle<Told>,
    (width, height): (u32, u32),
    (x, y, w, h): Area,
) -> xdg_positioner::XdgPositioner {
    use xdg_positioner::ConstraintAdjustment;
    let places = shell.create_positioner(handle, ());
    places.set_size(width as i32, height as i32);
    places.set_anchor_rect(x, y, w, h);
    places.set_anchor(xdg_positioner::Anchor::BottomLeft);
    places.set_gravity(xdg_positioner::Gravity::BottomRight);
    places.set_constraint_adjustment(
        ConstraintAdjustment::FlipY | ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY,
    );
    places
}

/// What the window server says of a popup's place.
pub(crate) fn popup_told(told: &mut Told, event: &xdg_popup::Event) {
    match *event {
        xdg_popup::Event::Configure { x, y, width, height } => {
            told.dialogs.placed = Some((x, y, width, height));
        }
        xdg_popup::Event::Repositioned { token } => told.dialogs.repositioned = Some(token),
        _ => {}
    }
}

/// A dialog's xdg_surface was configured.
pub(crate) fn configured(told: &mut Told, number: usize, serial: u32) {
    if let Some(dialog) = told.dialogs.dialogs.get_mut(number) {
        dialog.configured = Some(serial);
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        number: &usize,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_toplevel::Event::Configure { states, .. } = event
            && let Some(dialog) = told.dialogs.dialogs.get_mut(*number)
        {
            let (states, _) = states.as_chunks::<4>();
            let active = xdg_toplevel::State::Activated as u32;
            dialog.active = states.iter().any(|state| u32::from_ne_bytes(*state) == active);
        }
    }
}

delegate_noop!(Told: xdg_wm_dialog_v1::XdgWmDialogV1);
delegate_noop!(Told: xdg_dialog_v1::XdgDialogV1);
