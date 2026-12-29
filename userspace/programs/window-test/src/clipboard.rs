// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program's side of the clipboard (windowd's ADR 0844): copying a
//! text and pasting one as the program with the keyboard does
//! (`wl_data_device`), and as a program that watches the clipboard
//! does (`ext_data_control_v1`).
//!
//! A program is told nothing of the clipboard until it asks to be
//! ([`Client::use_clipboard`], [`Client::watch`]), so that the tests
//! of other things hear nothing of it.
//!
//! What the program copied it keeps, and writes into the pipe of
//! whoever pastes it, whenever the program takes in what the window
//! server sent. It writes the whole text before it does anything else,
//! so a text is to be no longer than a pipe holds.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::time::{Duration, Instant};

use wayland_client::backend::ObjectId;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_surface,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
    ext_data_control_source_v1,
};

use crate::{Client, Heard, Outcome, Surface, Told};

/// The kinds of data a text is copied as, and the first is the kind it
/// is pasted as.
pub const KINDS: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// What the program takes a drag over its windows as
/// ([`Client::answer_drags`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Takes {
    /// As text, which it would rather have moved.
    #[default]
    Move,
    /// As text, which it would rather have copied.
    Copy,
    /// As text, about which it asks.
    Ask,
    /// Not at all.
    Nothing,
    /// As text, which it would rather have moved, until the drop: its word
    /// that it takes nothing, for a motion before the drop, comes late.
    NothingTooLate,
}

impl Takes {
    /// Says it of `over`, which came onto a window: of its text, or of the
    /// first kind of data it has where that is not one.
    fn answer(self, Over { offer, kinds, serial, .. }: &Over) {
        let (kind, actions, preferred) = match self {
            Takes::Move | Takes::NothingTooLate => {
                (true, DndAction::Copy | DndAction::Move, DndAction::Move)
            }
            Takes::Copy => (true, DndAction::Copy | DndAction::Move, DndAction::Copy),
            Takes::Ask => (true, DndAction::Ask, DndAction::Ask),
            Takes::Nothing => (false, DndAction::empty(), DndAction::empty()),
        };
        let text = kinds.iter().find(|kind| *kind == KINDS[0]).or(kinds.first());
        offer.accept(*serial, text.cloned().filter(|_| kind));
        if offer.version() >= 3 {
            offer.set_actions(actions, preferred);
        }
    }
}

/// How long the program waits for a paste's pipe at a time before it
/// takes in what the window server sent: the text may be its own.
const TURN: Duration = Duration::from_millis(5);

/// What the program was told is offered through one of its objects.
#[derive(Debug)]
pub(crate) struct Offers<O> {
    /// Each thing offered and not yet said to be the clipboard's, with
    /// its kinds of data.
    pub(crate) coming: Vec<(O, Vec<String>)>,
    /// What the clipboard holds, as the program was last told.
    pub(crate) held: Option<O>,
}

impl<O> Default for Offers<O> {
    fn default() -> Offers<O> {
        Offers { coming: Vec::new(), held: None }
    }
}

impl<O: Proxy> Offers<O> {
    /// `offer` has data of the kind `kind`.
    pub(crate) fn has(&mut self, offer: &O, kind: String) {
        if let Some((_, kinds)) =
            self.coming.iter_mut().find(|(coming, _)| coming.id() == offer.id())
        {
            kinds.push(kind);
        }
    }

    /// The clipboard holds `offer` now, or nothing. Returns the kinds
    /// of data it has, and what it held before.
    pub(crate) fn holds(&mut self, offer: Option<O>) -> (Option<Vec<String>>, Option<O>) {
        let at = offer
            .as_ref()
            .and_then(|offer| self.coming.iter().position(|(coming, _)| coming.id() == offer.id()));
        let kinds = at.map(|at| self.coming.remove(at).1);
        (kinds, std::mem::replace(&mut self.held, offer))
    }
}

/// A drag that is over a window of the program's, or was dropped there.
#[derive(Debug)]
pub(crate) struct Over {
    pub(crate) offer: wl_data_offer::WlDataOffer,
    /// The kinds of data it has.
    pub(crate) kinds: Vec<String>,
    /// The serial it came with.
    serial: u32,
}

/// The program's objects of the clipboard, and what it copied.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub(crate) copies: Option<wl_data_device_manager::WlDataDeviceManager>,
    pub(crate) watching: Option<ext_data_control_manager_v1::ExtDataControlManagerV1>,
    device: Option<wl_data_device::WlDataDevice>,
    watcher: Option<ext_data_control_device_v1::ExtDataControlDeviceV1>,
    offers: Offers<wl_data_offer::WlDataOffer>,
    watched: Offers<ext_data_control_offer_v1::ExtDataControlOfferV1>,
    /// Each thing the program copied or dragged with that it still
    /// has, and its text.
    pub(crate) texts: Vec<(ObjectId, String)>,
    /// How many times the program wrote what it copied for one that
    /// pasted it.
    served: u32,
    /// The kinds of data that were asked for of what it copied or dragged,
    /// in order.
    pub(crate) asked_for: Vec<String>,
    /// The drag that is over the program.
    pub(crate) dragged: Option<Over>,
    /// Whether the program keeps what is dropped on it until it is done
    /// with it ([`Client::finish_drop`]).
    pub(crate) keeps_drops: bool,
    /// What was dropped on it since.
    pub(crate) dropped: Option<Over>,
    /// What the program takes a drag as.
    takes: Takes,
    /// What the program last dragged with, while it has it.
    dragging: Option<wl_data_source::WlDataSource>,
    /// The window the last drag came onto.
    pub(crate) drag_came_onto: Option<wl_surface::WlSurface>,
}

impl Kept {
    /// Writes the text copied with `source` into `pipe`, for whoever
    /// pastes it as the kind `kind`.
    pub(crate) fn write(&mut self, source: &ObjectId, kind: String, pipe: OwnedFd) {
        self.asked_for.push(kind);
        if let Some((_, text)) = self.texts.iter().find(|(copied, _)| copied == source) {
            // A reader that went leaves nothing to tell.
            let _ = File::from(pipe).write_all(text.as_bytes());
        }
        self.served += 1;
    }

    pub(crate) fn forget(&mut self, source: &ObjectId) {
        self.texts.retain(|(copied, _)| copied != source);
    }
}

impl Client {
    /// Has the program told what the clipboard holds while its window
    /// has the keyboard ([`Heard::Clipboard`]): at once if it has it
    /// now.
    ///
    /// # Errors
    ///
    /// When the window server offers no clipboard, or is gone.
    pub fn use_clipboard(&mut self) -> Outcome {
        if self.told.clipboard.device.is_some() {
            return Ok(());
        }
        let handle = self.queue.handle();
        let (Some(copies), Some(seat)) = (&self.told.clipboard.copies, &self.told.seat) else {
            return Err("the window server offers no clipboard".into());
        };
        self.told.clipboard.device = Some(copies.get_data_device(seat, &handle, ()));
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// Copies `text`: the clipboard holds it for as long as the
    /// program keeps it, which the window server ends by
    /// [`Heard::CopyOver`].
    ///
    /// # Errors
    ///
    /// When the window server offers no clipboard, or is gone.
    pub fn copy(&mut self, text: &str) -> Outcome {
        // A copy answers to the last key or button event the program was
        // sent; with none, the serial is one no event had.
        self.copy_answering(text, self.told.input_serial.unwrap_or(0))
    }

    /// As [`Client::copy`], with the serial `serial` of the event it
    /// answers.
    ///
    /// # Errors
    ///
    /// When the window server offers no clipboard, or is gone.
    pub fn copy_answering(&mut self, text: &str, serial: u32) -> Outcome {
        self.use_clipboard()?;
        let source = self.source(text)?;
        let device = self.told.clipboard.device.as_ref().ok_or("no clipboard")?;
        device.set_selection(Some(&source), serial);
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// As [`Client::copy`], in the kinds `kinds` alone, each of which is
    /// written as `text`. Returns what it copied with.
    ///
    /// # Errors
    ///
    /// When the window server offers no clipboard, or is gone.
    pub fn copy_as(&mut self, kinds: &[&str], text: &str) -> Outcome<wl_data_source::WlDataSource> {
        self.use_clipboard()?;
        let source = self.source_of(kinds, text)?;
        let device = self.told.clipboard.device.as_ref().ok_or("no clipboard")?;
        device.set_selection(Some(&source), self.told.input_serial.unwrap_or(0));
        self.sent()?;
        Ok(source)
    }

    /// Empties the clipboard, as the program with the keyboard may.
    ///
    /// # Errors
    ///
    /// When the program does not use the clipboard
    /// ([`Client::use_clipboard`]), or the window server is gone.
    pub fn clear_clipboard(&mut self) -> Outcome {
        let device = self.told.clipboard.device.as_ref().ok_or("no clipboard")?;
        device.set_selection(None, self.told.input_serial.unwrap_or(0));
        self.sent()
    }

    /// Starts a drag of `text` out of the window, to be copied or
    /// moved, with the serial of the last press of a button the program
    /// was sent. The program takes the drag over each of its windows,
    /// and finishes with it where it is dropped.
    ///
    /// # Errors
    ///
    /// When the window server offers no clipboard, the program has no
    /// window, or the window server is gone.
    pub fn drag(&mut self, text: &str) -> Outcome {
        let origin = self.window.as_ref().ok_or("the program has no window")?.surface.clone();
        self.drag_from(&origin, text)
    }

    /// As [`Client::drag`], from the dialog numbered `number`.
    ///
    /// # Errors
    ///
    /// As [`Client::drag`], and when there is no such dialog.
    pub fn drag_from_dialog(&mut self, number: usize, text: &str) -> Outcome {
        let origin = self.dialog_surface(number)?;
        self.drag_from(&origin, text)
    }

    /// As [`Client::drag`], with the serial `serial`, whichever
    /// program's press it is of.
    ///
    /// # Errors
    ///
    /// As [`Client::drag`].
    pub fn drag_answering(&mut self, text: &str, serial: u32) -> Outcome {
        let origin = self.window.as_ref().ok_or("the program has no window")?.surface.clone();
        self.drag_with(&origin, text, serial)
    }

    /// Takes each drag over the program's windows as `takes` from here
    /// on, the one over a window now too.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn answer_drags(&mut self, takes: Takes) -> Outcome {
        self.told.clipboard.takes = takes;
        if let Some(over) = &self.told.clipboard.dragged {
            takes.answer(over);
        }
        self.sent()
    }

    /// Destroys what the program drags with, as one does that gives the
    /// drag up.
    ///
    /// # Errors
    ///
    /// When the program dragged nothing, or the window server is gone.
    pub fn destroy_drag(&mut self) -> Outcome {
        let source = self.told.clipboard.dragging.take().ok_or("the program drags nothing")?;
        self.told.clipboard.forget(&source.id());
        source.destroy();
        self.sent()
    }

    fn drag_from(&mut self, origin: &wl_surface::WlSurface, text: &str) -> Outcome {
        let serial = self.told.pressed.unwrap_or(0);
        self.drag_with(origin, text, serial)
    }

    fn drag_with(&mut self, origin: &wl_surface::WlSurface, text: &str, serial: u32) -> Outcome {
        self.drag_all(origin, (&KINDS, text), None, serial)
    }

    /// Starts a drag of `text` in each of `kinds` from `origin`, with the
    /// surface `picture` under the pointer.
    pub(crate) fn drag_all(
        &mut self,
        origin: &wl_surface::WlSurface,
        (kinds, text): (&[&str], &str),
        picture: Option<&wl_surface::WlSurface>,
        serial: u32,
    ) -> Outcome {
        self.use_clipboard()?;
        let source = self.source_of(kinds, text)?;
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy | DndAction::Move | DndAction::Ask);
        }
        let device = self.told.clipboard.device.as_ref().ok_or("no clipboard")?;
        device.start_drag(Some(&source), origin, picture, serial);
        self.told.clipboard.dragging = Some(source);
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// The surface of the program's the last drag came onto
    /// ([`Heard::DragEnter`]), once the window server has said all it
    /// has to and has read how the program takes the drag.
    ///
    /// # Errors
    ///
    /// When the window server is gone.
    pub fn drag_came_onto(&mut self) -> Outcome<Option<Surface>> {
        self.caught_up()?;
        let on = self.told.clipboard.drag_came_onto.clone();
        Ok(on.map(|on| self.surface_of(&on)))
    }

    /// What the program copies or drags with, which says that it has
    /// `text` in each of [`KINDS`].
    fn source(&mut self, text: &str) -> Outcome<wl_data_source::WlDataSource> {
        self.source_of(&KINDS, text)
    }

    /// Makes what holds `text` in each of [`KINDS`], for a desktopd to have
    /// the window server take it as a copy, and returns its object.
    ///
    /// # Errors
    ///
    /// When the window server offers no clipboard, or is gone.
    pub fn makes_copy(&mut self, text: &str) -> Outcome<ObjectId> {
        let source = self.source(text)?;
        self.sent()?;
        Ok(source.id())
    }

    /// Has the window the person works in paste `text`, as a desktopd does
    /// for the last input the program was sent.
    ///
    /// # Errors
    ///
    /// When the program is no desktopd ([`Client::be_the_desktop`]), was sent
    /// no input, or the window server is gone.
    pub fn pastes_for_the_person(&mut self, text: &str) -> Outcome {
        let source = self.makes_copy(text)?;
        let serial = self.told.input_serial.ok_or("the program was sent no input")?;
        self.desk()?.paste(&source, serial)?;
        self.sent()
    }

    /// What the program copies or drags with, which says that it has
    /// `text` in each of `kinds`.
    fn source_of(&mut self, kinds: &[&str], text: &str) -> Outcome<wl_data_source::WlDataSource> {
        let handle = self.queue.handle();
        let copies = self.told.clipboard.copies.as_ref().ok_or("no clipboard")?;
        let source = copies.create_data_source(&handle, ());
        for kind in kinds {
            source.offer((*kind).to_owned());
        }
        self.told.clipboard.texts.push((source.id(), text.to_owned()));
        Ok(source)
    }

    /// Waits up to `patience` for a program to paste what this one
    /// copied, and writes it the text. A program writes what it copied
    /// whenever it takes in what the window server sent; this is for
    /// one that has nothing else to wait for.
    ///
    /// # Errors
    ///
    /// When no program pasted in that time, or the window server is
    /// gone.
    pub fn serve(&mut self, patience: Duration) -> Outcome {
        let (until, before) = (Instant::now() + patience, self.told.clipboard.served);
        while self.told.clipboard.served == before {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("no program pasted in {patience:?}"));
            }
            self.turn(left.min(Duration::from_millis(100)))?;
        }
        Ok(())
    }

    /// Pastes: the text the clipboard holds, as the program was last
    /// told while its window had the keyboard, or `None` if it was
    /// told the clipboard is empty or was told nothing.
    ///
    /// # Errors
    ///
    /// When the text did not come within `patience`, is not UTF-8, or
    /// the window server is gone.
    pub fn paste(&mut self, patience: Duration) -> Outcome<Option<String>> {
        self.paste_as(KINDS[0], patience)
    }

    /// As [`Client::paste`], of the kind `kind`.
    ///
    /// # Errors
    ///
    /// As [`Client::paste`].
    pub fn paste_as(&mut self, kind: &str, patience: Duration) -> Outcome<Option<String>> {
        let Some(offer) = self.told.clipboard.offers.held.clone() else { return Ok(None) };
        let (ours, theirs) = sysapi::fd::pipe().map_err(|err| err.to_string())?;
        offer.receive(kind.to_owned(), theirs.as_fd());
        drop(theirs);
        self.read(ours, patience).map(Some)
    }

    /// Whether the window server lets the program watch the clipboard.
    pub fn may_watch(&self) -> bool {
        self.told.clipboard.watching.is_some()
    }

    /// Has the program told what the clipboard holds whichever window
    /// has the keyboard ([`Heard::Watched`]): at once, and at each
    /// copy from then on.
    ///
    /// # Errors
    ///
    /// When the window server does not let the program watch, or is
    /// gone.
    pub fn watch(&mut self) -> Outcome {
        let handle = self.queue.handle();
        let (Some(watching), Some(seat)) = (&self.told.clipboard.watching, &self.told.seat) else {
            return Err("the window server offers no watching of the clipboard".into());
        };
        self.told.clipboard.watcher = Some(watching.get_data_device(seat, &handle, ()));
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// Copies `text` as a program that watches the clipboard does,
    /// with or without the keyboard.
    ///
    /// # Errors
    ///
    /// When the program does not watch ([`Client::watch`]), or the
    /// window server is gone.
    pub fn copy_watching(&mut self, text: &str) -> Outcome {
        let handle = self.queue.handle();
        let kept = &mut self.told.clipboard;
        let (Some(watching), Some(watcher)) = (&kept.watching, &kept.watcher) else {
            return Err("the program does not watch the clipboard".into());
        };
        let source = watching.create_data_source(&handle, ());
        for kind in KINDS {
            source.offer(kind.to_owned());
        }
        watcher.set_selection(Some(&source));
        kept.texts.push((source.id(), text.to_owned()));
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// As [`Client::paste`], of what the program was last told as one
    /// that watches the clipboard.
    ///
    /// # Errors
    ///
    /// As [`Client::paste`].
    pub fn paste_watched(&mut self, patience: Duration) -> Outcome<Option<String>> {
        let Some(offer) = self.told.clipboard.watched.held.clone() else { return Ok(None) };
        let (ours, theirs) = sysapi::fd::pipe().map_err(|err| err.to_string())?;
        offer.receive(KINDS[0].to_owned(), theirs.as_fd());
        drop(theirs);
        self.read(ours, patience).map(Some)
    }

    /// Reads `pipe` to its end, taking in what the window server sends
    /// meanwhile: the program that is asked for the text may be this
    /// one.
    pub(crate) fn read(&mut self, pipe: OwnedFd, patience: Duration) -> Outcome<String> {
        let until = Instant::now() + patience;
        let mut pipe = File::from(pipe);
        let mut text = Vec::new();
        let mut some = [0; 4096];
        loop {
            self.turn(Duration::ZERO)?;
            if sysapi::poll::wait_readable(&pipe, TURN).map_err(|err| err.to_string())? {
                match pipe.read(&mut some) {
                    Ok(0) => break,
                    Ok(read) => text.extend_from_slice(&some[..read]),
                    Err(err) if err.kind() == ErrorKind::Interrupted => {}
                    Err(err) => return Err(format!("the pasted text: {err}")),
                }
            } else if Instant::now() >= until {
                return Err(format!("the pasted text did not come in {patience:?}"));
            }
        }
        String::from_utf8(text).map_err(|err| format!("the pasted text: {err}"))
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for Told {
    fn event(
        _told: &mut Told,
        _copies: &wl_data_device_manager::WlDataDeviceManager,
        _event: wl_data_device_manager::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Told {
    fn event(
        told: &mut Told,
        _device: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                told.clipboard.offers.coming.push((id, Vec::new()));
            }
            wl_data_device::Event::Selection { id } => {
                let (kinds, before) = told.clipboard.offers.holds(id);
                if let Some(before) = before {
                    before.destroy();
                }
                told.heard.push_back(Heard::Clipboard(kinds));
            }
            wl_data_device::Event::Enter { serial, surface, x, y, id } => {
                let coming = &mut told.clipboard.offers.coming;
                let at = coming.iter().position(|(coming, _)| Some(coming) == id.as_ref());
                if let Some((offer, kinds)) = at.map(|at| coming.remove(at)) {
                    let over = Over { offer, kinds, serial };
                    told.clipboard.takes.answer(&over);
                    told.clipboard.dragged = Some(over);
                }
                told.clipboard.drag_came_onto = Some(surface);
                told.heard.push_back(Heard::DragEnter(x, y));
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                told.heard.push_back(Heard::DragMotion(x, y));
            }
            wl_data_device::Event::Leave => {
                if let Some(over) = told.clipboard.dragged.take() {
                    over.offer.destroy();
                }
                told.heard.push_back(Heard::DragLeave);
            }
            wl_data_device::Event::Drop => {
                let over = told.clipboard.dragged.take();
                if told.clipboard.keeps_drops {
                    told.clipboard.dropped = over;
                } else if let Some(over) = over {
                    if told.clipboard.takes == Takes::NothingTooLate {
                        Takes::Nothing.answer(&over);
                    }
                    over.offer.finish();
                    over.offer.destroy();
                }
                told.heard.push_back(Heard::Dropped);
            }
            _ => {}
        }
    }

    event_created_child!(Told, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for Told {
    fn event(
        told: &mut Told,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            told.clipboard.offers.has(offer, mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Told {
    fn event(
        told: &mut Told,
        source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                told.clipboard.write(&source.id(), mime_type, fd);
            }
            wl_data_source::Event::Cancelled => {
                told.clipboard.forget(&source.id());
                told.clipboard.dragging.take_if(|dragging| dragging == source);
                source.destroy();
                told.heard.push_back(Heard::CopyOver);
            }
            wl_data_source::Event::DndDropPerformed => told.heard.push_back(Heard::DropPerformed),
            wl_data_source::Event::DndFinished => {
                told.clipboard.forget(&source.id());
                told.clipboard.dragging.take_if(|dragging| dragging == source);
                source.destroy();
                told.heard.push_back(Heard::DragFinished);
            }
            // `target` and `action`, which say what the window under the
            // drag would take.
            _ => {}
        }
    }
}

impl Dispatch<ext_data_control_manager_v1::ExtDataControlManagerV1, ()> for Told {
    fn event(
        _told: &mut Told,
        _watching: &ext_data_control_manager_v1::ExtDataControlManagerV1,
        _event: ext_data_control_manager_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
    }
}

impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for Told {
    fn event(
        told: &mut Told,
        _watcher: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                told.clipboard.watched.coming.push((id, Vec::new()));
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                let (kinds, before) = told.clipboard.watched.holds(id);
                if let Some(before) = before {
                    before.destroy();
                }
                told.heard.push_back(Heard::Watched(kinds));
            }
            // What is selected has no clipboard of its own, which the
            // watcher is told once; and `finished`.
            _ => {}
        }
    }

    event_created_child!(Told, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE =>
            (ext_data_control_offer_v1::ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ext_data_control_offer_v1::ExtDataControlOfferV1, ()> for Told {
    fn event(
        told: &mut Told,
        offer: &ext_data_control_offer_v1::ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            told.clipboard.watched.has(offer, mime_type);
        }
    }
}

impl Dispatch<ext_data_control_source_v1::ExtDataControlSourceV1, ()> for Told {
    fn event(
        told: &mut Told,
        source: &ext_data_control_source_v1::ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                told.clipboard.write(&source.id(), mime_type, fd);
            }
            ext_data_control_source_v1::Event::Cancelled => {
                told.clipboard.forget(&source.id());
                source.destroy();
                told.heard.push_back(Heard::CopyOver);
            }
            _ => {}
        }
    }
}
