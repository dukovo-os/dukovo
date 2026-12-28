// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program in the place of desktopd: it shows panels
//! (`dukovo_shell_surface_v1`, ADR 1202) and gives the pictures behind
//! the windows, and may break the protocol where a test has it do so.

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use sysapi::memory::MemoryFile;
use wayland_client::backend::protocol::{Argument, Message};
use wayland_client::backend::{Backend, ObjectData, ObjectId};
use wayland_client::protocol::{wl_buffer, wl_output, wl_subcompositor, wl_subsurface, wl_surface};
use wayland_client::{Proxy, delegate_noop};
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::shell::client::xdg_positioner;
use window_protocols::client::{
    Accessible, FrameClock, Shell, ShellArea, ShellSurface, ShellTold, ShellWindows, Wallpaper,
    request,
};
use window_protocols::shell::{MANAGER, manager};

pub use window_protocols::client::{Boxed, Lies, PictureOf, Pictured, SurfaceTold as PanelTold};
pub use window_protocols::shell::{Backdrop, Keyboard, Layer, When};

use crate::{Area, Client, Outcome, Role, Told};

/// What a panel is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// The pattern of this seed, as a window's.
    Pattern(u32),
    /// One shade of gray, which covers what is under it by so many 255ths.
    Shade(u8, u8),
}

/// How the file of a picture is, which a program that keeps to the
/// protocol seals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFile {
    /// Sealed, and as long as the picture.
    Sealed,
    /// Sealed, and a byte shorter than the picture.
    Short,
    /// Not sealed.
    Open,
}

/// A picture a test has the program give.
#[derive(Clone, Copy, Debug)]
pub struct Paper {
    /// Its size in pixels.
    pub size: (u32, u32),
    /// The bytes from a row to the next.
    pub stride: u32,
    /// The seed of its pattern.
    pub seed: u32,
    /// The file it comes in.
    pub file: PictureFile,
    /// How long it takes to come, in milliseconds.
    pub fade_ms: u32,
}

impl Paper {
    /// The picture of `size` with the pattern of `seed`, as the protocol
    /// has it, which comes at once.
    pub fn of(size: (u32, u32), seed: u32) -> Paper {
        Paper { size, stride: size.0 * 4, seed, file: PictureFile::Sealed, fade_ms: 0 }
    }
}

/// What the program has as desktopd.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// The manager's object.
    pub(crate) desk: Option<Arc<Shell>>,
    /// The panels, by their numbers.
    panels: Vec<Panel>,
    /// What it is told of the windows, once it asked.
    windows: Option<ShellWindows>,
}

/// A panel.
#[derive(Debug)]
struct Panel {
    surface: wl_surface::WlSurface,
    /// Its object, until it is let go of.
    object: Option<ShellSurface>,
    view: Option<wp_viewport::WpViewport>,
    clock: Option<FrameClock>,
    /// What the program says the panel holds.
    accessible: Option<Accessible>,
    /// The surface over a part of it.
    part: Option<(wl_surface::WlSurface, wl_subsurface::WlSubsurface)>,
    /// The size it was told last, with the serial to acknowledge.
    size: Option<(u32, (u32, u32))>,
    /// What it was told that no test has asked about.
    told: Vec<PanelTold>,
    /// The buffers it was drawn in.
    shown: Vec<(wl_buffer::WlBuffer, File)>,
}

/// Hears nothing of an object that is made to break the protocol.
#[derive(Debug)]
struct Quiet;

impl ObjectData for Quiet {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        _event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

impl Client {
    /// Binds desktopd's manager. The other calls of this module but
    /// [`Client::ask_shell_wrongly`] do so by themselves.
    ///
    /// # Errors
    ///
    /// When the window server does not offer it to the program, or is
    /// gone.
    pub fn be_the_desktop(&mut self) -> Outcome {
        if self.desk.desk.is_none() {
            let (Some(registry), Some(global)) = (&self.told.registry, self.told.desk) else {
                return Err("the window server offers no dukovo_shell_manager_v1".to_owned());
            };
            let desk = Shell::bind(&self.connection.backend(), &registry.id(), global)?;
            self.desk.desk = Some(Arc::new(desk));
        }
        self.caught_up()
    }

    /// desktopd's manager, which is bound if it was not: what the test
    /// makes of it is the same desktopd's as the panels are.
    ///
    /// # Errors
    ///
    /// As [`Client::be_the_desktop`].
    pub fn desktop(&mut self) -> Outcome<&Shell> {
        self.be_the_desktop()?;
        self.desk()
    }

    /// Takes the notification area from the window server, until what this
    /// returns is dropped.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn take_area(&mut self) -> Outcome<ShellArea> {
        self.be_the_desktop()?;
        let area = self.desk()?.area()?;
        self.caught_up()?;
        Ok(area)
    }

    /// Answers each ping that came, as a desktopd that runs does.
    ///
    /// # Errors
    ///
    /// When the program is not the desktop, or the window server is gone.
    pub fn answer_pings(&mut self) -> Outcome {
        self.caught_up()?;
        let desk = self.desk()?;
        for told in desk.told() {
            if let ShellTold::Ping(serial) = told {
                desk.pong(serial)?;
            }
        }
        self.caught_up()
    }

    /// desktopd's manager, once it is bound.
    pub(crate) fn desk(&self) -> Outcome<&Shell> {
        self.desk.desk.as_deref().ok_or_else(|| "the desktop's manager is not bound".into())
    }

    /// What the window server told desktopd of the session and of what it
    /// asked for, since this was last asked.
    ///
    /// # Errors
    ///
    /// When the program is no desktopd, or the window server is gone.
    pub fn desktop_told(&mut self) -> Outcome<Vec<ShellTold>> {
        self.caught_up()?;
        Ok(self.desk()?.told())
    }

    /// The object of the screen at place `screen`.
    fn output(&self, screen: usize) -> Outcome<wl_output::WlOutput> {
        Ok(self.told.outputs.get(screen).ok_or("no such screen")?.1.clone())
    }

    /// A surface with no role.
    fn plain_surface(&self) -> Outcome<wl_surface::WlSurface> {
        let compositor = self.told.compositor.as_ref().ok_or("no wl_compositor")?;
        Ok(compositor.create_surface(&self.queue.handle(), ()))
    }

    fn panel(&self, number: usize) -> Outcome<&Panel> {
        self.desk.panels.get(number).ok_or_else(|| "no such panel".into())
    }

    fn panel_object(&self, number: usize) -> Outcome<&ShellSurface> {
        self.panel(number)?.object.as_ref().ok_or_else(|| "the panel was let go of".into())
    }

    /// Makes a panel in `layer` of the screen at place `screen`, which
    /// lies as `lies` says from its first commit, and returns its number.
    /// It is not committed.
    ///
    /// # Errors
    ///
    /// When there is no such screen, or the window server is gone.
    pub fn make_panel(&mut self, screen: usize, layer: Layer, lies: Lies) -> Outcome<usize> {
        self.make_panel_named(screen, layer, lies, "panel")
    }

    /// Makes a panel as [`Client::make_panel`] does, with this name.
    ///
    /// # Errors
    ///
    /// As [`Client::make_panel`].
    pub fn make_panel_named(
        &mut self,
        screen: usize,
        layer: Layer,
        lies: Lies,
        name: &str,
    ) -> Outcome<usize> {
        self.be_the_desktop()?;
        let surface = self.plain_surface()?;
        let output = self.output(screen)?;
        let object = self.desk()?.surface(&surface.id(), &output.id(), layer, name)?;
        object.lie(lies)?;
        let (view, clock, accessible, part) = (None, None, None, None);
        let (told, shown) = (Vec::new(), Vec::new());
        let object = Some(object);
        self.desk.panels.push(Panel {
            surface,
            object,
            view,
            clock,
            accessible,
            part,
            size: None,
            told,
            shown,
        });
        Ok(self.desk.panels.len() - 1)
    }

    /// Makes a panel as [`Client::make_panel`] does, and draws it with
    /// `ink` at the size it is told.
    ///
    /// # Errors
    ///
    /// As [`Client::make_panel`].
    pub fn show_panel(
        &mut self,
        screen: usize,
        layer: Layer,
        lies: Lies,
        ink: Ink,
    ) -> Outcome<usize> {
        let number = self.make_panel(screen, layer, lies)?;
        self.commit_panel(number)?;
        self.draw_panel(number, ink)?;
        Ok(number)
    }

    /// Says how the panel `number` lies from its next commit.
    ///
    /// # Errors
    ///
    /// When there is no such panel, or the window server is gone.
    pub fn lay_panel(&mut self, number: usize, lies: Lies) -> Outcome {
        Ok(self.panel_object(number)?.lie(lies)?)
    }

    /// Says from the next commit of the panel `number` whether it can
    /// have the keyboard, how what is behind it shows, and whether it is
    /// told that the person is done with it.
    ///
    /// # Errors
    ///
    /// As [`Client::lay_panel`].
    pub fn behave_panel(
        &mut self,
        number: usize,
        keyboard: Keyboard,
        backdrop: Backdrop,
        dismiss: bool,
    ) -> Outcome {
        Ok(self.panel_object(number)?.behave(keyboard, backdrop, dismiss)?)
    }

    /// Says from the next commit of the panel `number` how much of the
    /// blur there is behind it, in thousandths, and whether it slides away
    /// while nobody needs it.
    ///
    /// # Errors
    ///
    /// As [`Client::lay_panel`].
    pub fn panel_manner(&mut self, number: usize, blur: u32, hides: bool) -> Outcome {
        Ok(self.panel_object(number)?.manner(blur, hides)?)
    }

    /// Commits the panel `number` with nothing drawn.
    ///
    /// # Errors
    ///
    /// When there is no such panel, the window server ends the connection
    /// for it, or it is gone.
    pub fn commit_panel(&mut self, number: usize) -> Outcome {
        let surface = self.panel(number)?.surface.clone();
        self.ask_about(&surface)?;
        surface.commit();
        self.sent()
    }

    /// Starts a drag of `text` in each of `kinds` from the panel `number`, with
    /// the press on it that the program heard last.
    ///
    /// # Errors
    ///
    /// As [`Client::drag`], and when there is no such panel.
    pub fn drag_panel(&mut self, number: usize, kinds: &[&str], text: &str) -> Outcome {
        let origin = self.panel(number)?.surface.clone();
        let serial = self.told.pressed.unwrap_or(0);
        self.drag_all(&origin, (kinds, text), None, serial)
    }

    /// The number of each window there is, in the order the window server
    /// has them.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn windows_there(&mut self) -> Outcome<Vec<u64>> {
        self.be_the_desktop()?;
        if self.desk.windows.is_none() {
            self.desk.windows = Some(self.desk()?.windows()?);
        }
        self.caught_up()?;
        let list = self.desk.windows.as_ref().map_or_default(ShellWindows::list);
        Ok(list.windows.iter().map(|window| window.id).collect())
    }

    /// Has the panel `number` show `pictures`, and no others, from its next
    /// commit. One of a window that is gone is left out.
    ///
    /// # Errors
    ///
    /// When there is no such panel, or the window server is gone.
    pub fn picture_panel(&mut self, number: usize, pictures: &[Pictured]) -> Outcome {
        self.windows_there()?;
        let windows = self.desk.windows.as_ref().ok_or("the windows were not asked for")?;
        self.panel_object(number)?.show(pictures, windows)?;
        self.sent()
    }

    /// Leaves `boxes` of the panel `number` out of pictures, and no others,
    /// and commits it.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn leave_out_of_panel(&mut self, number: usize, boxes: &[(Boxed, When)]) -> Outcome {
        self.panel_object(number)?.leave_out(boxes)?;
        self.commit_panel(number)
    }

    /// Asks when to draw the panel `number` next, and commits it
    /// ([`Heard::Frame`](crate::Heard::Frame)).
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn ask_panel_frame(&mut self, number: usize) -> Outcome {
        self.panel(number)?.surface.frame(&self.queue.handle(), ());
        self.commit_panel(number)
    }

    /// Hears what the panel `number` was told, and keeps it.
    fn hear_panel(&mut self, number: usize) -> Outcome {
        self.caught_up()?;
        let panel = self.desk.panels.get_mut(number).ok_or("no such panel")?;
        for told in panel.object.as_ref().map_or_default(ShellSurface::told) {
            if let PanelTold::Configure { serial, size } = told {
                panel.size = Some((serial, size));
            }
            panel.told.push(told);
        }
        Ok(())
    }

    /// What the panel `number` was told since this was last asked.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn panel_told(&mut self, number: usize) -> Outcome<Vec<PanelTold>> {
        self.hear_panel(number)?;
        Ok(core::mem::take(&mut self.desk.panels[number].told))
    }

    /// The size the panel `number` was told last.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`], and when it was told none.
    pub fn panel_size(&mut self, number: usize) -> Outcome<(u32, u32)> {
        self.hear_panel(number)?;
        Ok(self.panel(number)?.size.ok_or("the panel was told no size")?.1)
    }

    /// Acknowledges the size the panel `number` was told last.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_size`].
    pub fn ack_panel(&mut self, number: usize) -> Outcome {
        self.hear_panel(number)?;
        let (serial, _) = self.panel(number)?.size.ok_or("the panel was told no size")?;
        self.ack_panel_with(number, serial)
    }

    /// Acknowledges `serial` for the panel `number`, whether it was told
    /// that or not.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn ack_panel_with(&mut self, number: usize, serial: u32) -> Outcome {
        self.panel_object(number)?.acks().ack(serial)?;
        self.sent()
    }

    /// Draws the panel `number` with `ink` at the size it was told last,
    /// a pixel for each point, and commits it.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_size`].
    pub fn draw_panel(&mut self, number: usize, ink: Ink) -> Outcome {
        self.ack_panel(number)?;
        let size = self.panel_size(number)?;
        self.attach_to_panel(number, size, ink)?;
        self.commit_panel(number)
    }

    /// As [`Client::draw_panel`], with `pixels` across and down that are
    /// shown at the size the panel was told: as a program draws for a
    /// screen that is zoomed.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_size`], and when the window server offers no
    /// viewports.
    pub fn draw_panel_in(&mut self, number: usize, pixels: (u32, u32), ink: Ink) -> Outcome {
        let size = self.panel_size(number)?;
        self.stretch_panel(number, pixels, size, ink)
    }

    /// As [`Client::draw_panel_in`], shown at `size` whatever it was told.
    ///
    /// # Errors
    ///
    /// As [`Client::draw_panel_in`].
    pub fn stretch_panel(
        &mut self,
        number: usize,
        pixels: (u32, u32),
        (width, height): (u32, u32),
        ink: Ink,
    ) -> Outcome {
        self.ack_panel(number)?;
        let viewporter = self.told.viewporter.as_ref().ok_or("no wp_viewporter")?;
        let handle = self.queue.handle();
        let panel = self.desk.panels.get_mut(number).ok_or("no such panel")?;
        let surface = &panel.surface;
        let view = panel.view.get_or_insert_with(|| viewporter.get_viewport(surface, &handle, ()));
        view.set_destination(width as i32, height as i32);
        self.attach_to_panel(number, pixels, ink)?;
        self.commit_panel(number)
    }

    /// Gives the panel `number` a buffer of `size` drawn with `ink` for
    /// its next commit, whatever it was told.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn attach_to_panel(&mut self, number: usize, size: (u32, u32), ink: Ink) -> Outcome {
        let shown = self.inked(size, ink)?;
        let surface = self.panel(number)?.surface.clone();
        surface.attach(Some(&shown.0), 0, 0);
        surface.damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        self.desk.panels[number].shown.push(shown);
        Ok(())
    }

    /// A buffer of `size` drawn with `ink`.
    fn inked(&mut self, size: (u32, u32), ink: Ink) -> Outcome<(wl_buffer::WlBuffer, File)> {
        match ink {
            Ink::Pattern(seed) => self.buffer(size, &Client::pattern(size, seed)),
            Ink::Shade(shade, cover) => {
                // The parts of a pixel are given as much of as it covers.
                let part = (u16::from(shade) * u16::from(cover) / 255) as u8;
                let count = size.0 as usize * size.1 as usize;
                let kept = self.covers.replace(false);
                let buffer = self.buffer(size, &[part, part, part, cover].repeat(count));
                self.covers = kept;
                buffer
            }
        }
    }

    /// Damages `area` of the panel `number` with the pixels as they are,
    /// and commits it: as a clock on it that is drawn anew.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn touch_panel(&mut self, number: usize, (x, y, w, h): Area) -> Outcome {
        let panel = self.panel(number)?;
        let (buffer, _) = panel.shown.last().ok_or("the panel was not drawn")?;
        panel.surface.attach(Some(buffer), 0, 0);
        panel.surface.damage_buffer(x, y, w, h);
        self.commit_panel(number)
    }

    /// Takes the buffer from the panel `number`, which shows no more.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn unmap_panel(&mut self, number: usize) -> Outcome {
        self.panel(number)?.surface.attach(None, 0, 0);
        self.commit_panel(number)
    }

    /// Lets go of the panel `number`. The numbers of the others stay.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn end_panel(&mut self, number: usize) -> Outcome {
        let panel = self.desk.panels.get_mut(number).ok_or("no such panel")?;
        panel.object = None;
        self.sent()
    }

    /// The panel `number` takes the pointer in `area` alone.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn panel_hears_in(&mut self, number: usize, (x, y, w, h): Area) -> Outcome {
        let compositor = self.told.compositor.as_ref().ok_or("no wl_compositor")?;
        let region = compositor.create_region(&self.queue.handle(), ());
        region.add(x, y, w, h);
        self.panel(number)?.surface.set_input_region(Some(&region));
        region.destroy();
        self.commit_panel(number)
    }

    /// Lays a surface of `size` drawn with `ink` at (`x`, `y`) over the
    /// panel `number`.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn part_of_panel(
        &mut self,
        number: usize,
        (x, y): (i32, i32),
        size: (u32, u32),
        ink: Ink,
    ) -> Outcome {
        let over = self.plain_surface()?;
        let shown = self.inked(size, ink)?;
        let handle = self.queue.handle();
        let parts = self.told.parts.as_ref().ok_or("no wl_subcompositor")?;
        let part = parts.get_subsurface(&over, &self.panel(number)?.surface, &handle, ());
        part.set_position(x, y);
        over.attach(Some(&shown.0), 0, 0);
        over.damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        over.commit();
        let panel = &mut self.desk.panels[number];
        panel.part = Some((over, part));
        panel.shown.insert(0, shown);
        self.commit_panel(number)
    }

    /// Has the panel `number` ask for the keyboard, for the last key or
    /// button the program was sent, or for `serial`.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`], and when it was sent none.
    pub fn panel_takes_keys(&mut self, number: usize, serial: Option<u32>) -> Outcome {
        self.caught_up()?;
        let serial = serial.or(self.told.input_serial).ok_or("the program was sent no input")?;
        self.panel_object(number)?.take_keyboard(serial)?;
        self.sent()
    }

    /// Has panel `number` give the keyboard back.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn panel_leaves_keys(&mut self, number: usize) -> Outcome {
        self.panel_object(number)?.leave_keyboard()?;
        self.sent()
    }

    /// Has the screen reader say `words`.
    ///
    /// # Errors
    ///
    /// When the program is not desktopd.
    pub fn has_said(&mut self, words: &str, now: bool) -> Outcome {
        self.desk()?.say(words, now)?;
        self.sent()
    }

    /// The code of the last key that went down, with the modifiers the
    /// program was told are down with it, as bits of the layout's (Shift is
    /// the first).
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn pressed_with(&mut self) -> Outcome<Option<(u32, u32)>> {
        self.sent()?;
        Ok(self.told.pressed_with)
    }

    /// The panel the keyboard is on, if it is on one.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn keyboard_on_panel(&mut self) -> Outcome<Option<usize>> {
        self.sent()?;
        let on = self.told.dialogs.keyboard.as_ref();
        Ok(self.desk.panels.iter().position(|panel| on == Some(&panel.surface)))
    }

    /// Shows a popup of the panel `number`, `size` large with the pattern
    /// of `seed` and with its corner at (`x`, `y`) of the panel, which the
    /// window server may slide and flip to keep on the screen. With
    /// `grabs` it asks for the keyboard and the pointer as
    /// [`Client::popup`] does. Returns where the window server placed it,
    /// from the panel's corner.
    ///
    /// # Errors
    ///
    /// As [`Client::popup`].
    pub fn panel_popup(
        &mut self,
        number: usize,
        (width, height): (u32, u32),
        (x, y): (i32, i32),
        seed: u32,
        grabs: bool,
    ) -> Outcome<Area> {
        use xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};
        self.caught_up()?;
        let handle = self.queue.handle();
        let surface = self.plain_surface()?;
        let shell = self.told.shell.as_ref().ok_or("no xdg_wm_base")?;
        let places = shell.create_positioner(&handle, ());
        places.set_size(width as i32, height as i32);
        places.set_anchor_rect(x, y, 1, 1);
        places.set_anchor(Anchor::TopLeft);
        places.set_gravity(Gravity::BottomRight);
        places
            .set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
        let role = shell.get_xdg_surface(&surface, &handle, Role::Popup);
        let popup = role.get_popup(None, &places, &handle, ());
        places.destroy();
        self.panel_object(number)?.get_popup(&popup.id())?;
        if grabs {
            let (seat, serial) = self.pressed()?;
            popup.grab(seat, serial);
        }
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

    /// Asks for the popup that shows, which has a parent and was
    /// committed, to be one of the panel `number`.
    ///
    /// # Errors
    ///
    /// Always, when the window server keeps to the protocol: the error it
    /// ends the connection with.
    pub fn panel_adopts_the_popup(&mut self, number: usize) -> Outcome {
        let popup = self.popup.as_ref().ok_or("no popup shows")?;
        self.panel_object(number)?.get_popup(&popup.popup.id())?;
        self.sent()
    }

    /// Asks for the frame clock of the panel `number`.
    ///
    /// # Errors
    ///
    /// As [`Client::hear_frame_clock`].
    pub fn hear_panel_clock(&mut self, number: usize) -> Outcome {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.clocks) else {
            return Err("the window server offers no frame clock".into());
        };
        let surface = self.panel(number)?.surface.id();
        let clock = FrameClock::of(&self.connection.backend(), &registry.id(), global, &surface)?;
        self.desk.panels[number].clock = Some(clock);
        self.sent()
    }

    /// The refresh and the lead of the screen that the frame clock of the
    /// panel `number` follows, once said.
    ///
    /// # Errors
    ///
    /// When the panel has no frame clock, or the window server is gone.
    pub fn panel_clock_said(&mut self, number: usize) -> Outcome<Option<crate::Timing>> {
        self.caught_up()?;
        let clock = self.panel(number)?.clock.as_ref().ok_or("the panel has no frame clock")?;
        Ok(clock.said().timing)
    }

    /// Makes the accessible object of the panel `number`, which its
    /// program then says what it holds through.
    ///
    /// # Errors
    ///
    /// When the window server has no such objects for panels, or is gone.
    pub fn describe_panel(&mut self, number: usize) -> Outcome {
        let surface = self.panel(number)?.surface.id();
        self.desk.panels[number].accessible = Some(self.accessible_of(&surface)?);
        self.sent()
    }

    fn accessible_of(&self, surface: &ObjectId) -> Outcome<Accessible> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.describes) else {
            return Err("the window server does not ask what windows hold".into());
        };
        let backend = self.connection.backend();
        Ok(Accessible::of_shell_surface(&backend, &registry.id(), global, surface)?)
    }

    /// Asks for the accessible object of a surface that is no panel.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_adopts_the_popup`].
    pub fn describe_a_plain_surface(&mut self) -> Outcome {
        let surface = self.plain_surface()?;
        // The object is let go of with the connection.
        let _accessible = self.accessible_of(&surface.id())?;
        self.sent()
    }

    /// The accessible object of the panel `number`, which has heard all
    /// that the window server sent.
    ///
    /// # Errors
    ///
    /// When the panel has none, or the window server is gone.
    pub fn panel_accessible(&mut self, number: usize) -> Outcome<&Accessible> {
        self.caught_up()?;
        let accessible = self.panel(number)?.accessible.as_ref();
        accessible.ok_or_else(|| "the panel has no accessible object".into())
    }

    /// Sends `update` as what the panel `number` holds.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_accessible`].
    pub fn update_panel(&mut self, number: usize, update: &str) -> Outcome {
        let failed = |err: std::io::Error| format!("the update: {err}");
        let mut file = File::from(MemoryFile::new().and_then(MemoryFile::into_fd).map_err(failed)?);
        file.write_all(update.as_bytes()).map_err(failed)?;
        let size = u32::try_from(update.len()).map_err(|err| err.to_string())?;
        self.panel_accessible(number)?.update(file.as_fd(), size)?;
        self.sent()
    }

    /// The whole zoom the panel `number` was told to draw at last.
    ///
    /// # Errors
    ///
    /// As [`Client::commit_panel`].
    pub fn panel_zoom(&mut self, number: usize) -> Outcome<Option<i32>> {
        self.caught_up()?;
        let surface = &self.panel(number)?.surface;
        let told = self.told.zooms.iter().find(|(other, _)| other == surface);
        Ok(told.map(|(_, zoom)| *zoom))
    }

    /// Makes a panel of the program's window's surface, which has a role.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_adopts_the_popup`].
    pub fn make_the_window_a_panel(&mut self) -> Outcome {
        self.be_the_desktop()?;
        let (surface, output) = (self.window()?.surface.id(), self.output(0)?.id());
        // The object is let go of with the connection.
        let _panel = self.desk()?.surface(&surface, &output, Layer::Panel, "window")?;
        self.sent()
    }

    /// Makes a panel of a surface that has a buffer.
    ///
    /// # Errors
    ///
    /// As [`Client::panel_adopts_the_popup`].
    pub fn make_a_drawn_surface_a_panel(&mut self) -> Outcome {
        self.be_the_desktop()?;
        let shown = self.inked((10, 10), Ink::Pattern(0))?;
        let (surface, output) = (self.plain_surface()?, self.output(0)?.id());
        surface.attach(Some(&shown.0), 0, 0);
        let _panel = self.desk()?.surface(&surface.id(), &output, Layer::Panel, "drawn")?;
        self.sent()
    }

    /// Binds a manager of its own, makes a panel with it in the layer of
    /// the number `layer` and with the name `name`, and has it do the
    /// request `then`, whose arguments are numbers.
    ///
    /// # Errors
    ///
    /// When any of it is wrong: the error the window server ends the
    /// connection with.
    pub fn ask_shell_wrongly(
        &mut self,
        layer: u32,
        name: &str,
        then: Option<(u16, &[u32])>,
    ) -> Outcome {
        // One that is bound already is let go of: a second is an error.
        self.desk.desk = None;
        let backend = self.connection.backend();
        let (Some(registry), Some((global, _))) = (&self.told.registry, self.told.desk) else {
            return Err("the window server offers no dukovo_shell_manager_v1".to_owned());
        };
        let text = |text: &str| {
            let text = std::ffi::CString::new(text).unwrap_or_default();
            Argument::Str(Some(Box::new(text)))
        };
        let made = Argument::NewId(ObjectId::null());
        let bind = [Argument::Uint(global), text(MANAGER.name), Argument::Uint(1), made.clone()];
        let quiet = || Some(Arc::new(Quiet) as Arc<dyn ObjectData>);
        let bound = Some((&MANAGER, 1));
        let desk = request(&backend, &registry.id(), 0, bind, quiet(), bound)?;
        let (surface, output) = (self.plain_surface()?, self.output(0)?);
        let get = [
            made,
            Argument::Object(surface.id()),
            Argument::Object(output.id()),
            Argument::Uint(layer),
            text(name),
        ];
        let panel = request(&backend, &desk, manager::GET_SHELL_SURFACE, get, quiet(), None)?;
        if let Some((opcode, numbers)) = then {
            let numbers = numbers.iter().map(|number| Argument::Uint(*number));
            request(&backend, &panel, opcode, numbers, None, None)?;
        }
        self.sent()
    }

    /// Gives `paper` as the picture of `desktop` of the screen at place
    /// `screen`.
    ///
    /// # Errors
    ///
    /// When there is no such screen, the picture is not as the protocol
    /// has it, or the window server is gone.
    pub fn paper(&mut self, screen: usize, desktop: u32, paper: Paper) -> Outcome {
        self.be_the_desktop()?;
        let failed = |err: std::io::Error| format!("the picture's pixels: {err}");
        let (width, height) = paper.size;
        let row = paper.stride.max(width * 4) as usize;
        let whole = Client::pattern(paper.size, paper.seed);
        let mut pixels = vec![0; row * height as usize];
        for (into, from) in pixels.chunks_exact_mut(row).zip(whole.chunks_exact(width as usize * 4))
        {
            into[..from.len()].copy_from_slice(from);
        }
        let file = picture_file(paper.file, &pixels).map_err(failed)?;
        let picture = Wallpaper { file: file.as_fd(), size: paper.size, stride: paper.stride };
        self.give_picture(screen, desktop, picture, paper.fade_ms)
    }

    /// Gives a picture that says it is `size` large with `stride` bytes
    /// from a row to the next, in a sealed file of one page.
    ///
    /// # Errors
    ///
    /// As [`Client::paper`].
    pub fn paper_that_says(&mut self, size: (u32, u32), stride: u32) -> Outcome {
        self.be_the_desktop()?;
        let file = picture_file(PictureFile::Sealed, &[0; 4096]);
        let file = file.map_err(|err| format!("the picture's pixels: {err}"))?;
        self.give_picture(0, 0, Wallpaper { file: file.as_fd(), size, stride }, 0)
    }

    fn give_picture(
        &mut self,
        screen: usize,
        desktop: u32,
        picture: Wallpaper<'_>,
        fade_ms: u32,
    ) -> Outcome {
        let output = self.output(screen)?;
        self.desk()?.set_wallpaper(&output.id(), desktop, picture, fade_ms)?;
        self.sent()
    }
}

/// A memory file of `pixels`, as `how` has it.
///
/// # Errors
///
/// When there is no memory for it.
pub fn picture_file(how: PictureFile, pixels: &[u8]) -> std::io::Result<OwnedFd> {
    if how == PictureFile::Open {
        let mut file = File::from(MemoryFile::new()?.into_fd()?);
        file.write_all(pixels)?;
        return Ok(file.into());
    }
    let short = usize::from(how == PictureFile::Short);
    let mut memory = MemoryFile::new()?;
    memory.set_len((pixels.len() - short) as u64)?;
    let (mut mapped, file) = memory.seal_and_give(pixels.len() - short)?;
    let long = mapped.len();
    mapped.bytes_mut().copy_from_slice(&pixels[..long]);
    Ok(file)
}

delegate_noop!(Told: wl_subcompositor::WlSubcompositor);
delegate_noop!(Told: wl_subsurface::WlSubsurface);
