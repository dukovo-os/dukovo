// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program's side of the primary selection (windowd's ADR 1092):
//! selecting a text and pasting what is selected, as a program does
//! for a middle click (`zwp_primary_selection_device_manager_v1`).
//!
//! A program is told nothing of the primary selection until it asks to
//! be ([`Client::use_primary_selection`]). What it selected it keeps,
//! and writes into the pipe of whoever pastes it, as it does a copy
//! ([`crate::clipboard`]).

use std::os::fd::AsFd;
use std::time::Duration;

use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1,
};

use crate::clipboard::{KINDS, Offers};
use crate::{Client, Heard, Outcome, Told};

/// The program's objects of the primary selection.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub(crate) manager:
        Option<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1>,
    device: Option<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1>,
    offers: Offers<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1>,
}

impl Client {
    /// Has the program told what is selected while its window has the
    /// keyboard ([`Heard::Primary`]).
    ///
    /// # Errors
    ///
    /// When the window server offers no primary selection, or is gone.
    pub fn use_primary_selection(&mut self) -> Outcome {
        if self.told.primary.device.is_some() {
            return Ok(());
        }
        let handle = self.queue.handle();
        let (Some(manager), Some(seat)) = (&self.told.primary.manager, &self.told.seat) else {
            return Err("the window server offers no primary selection".into());
        };
        self.told.primary.device = Some(manager.get_device(seat, &handle, ()));
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// Selects `text`: it is what is selected for as long as the program
    /// keeps it, which the window server ends by
    /// [`Heard::PrimaryOver`].
    ///
    /// # Errors
    ///
    /// When the window server offers no primary selection, or is gone.
    pub fn select_primary(&mut self, text: &str) -> Outcome {
        // A selection answers to the last key or button event the
        // program was sent; with none, the serial is one no event had.
        self.select_primary_answering(text, self.told.input_serial.unwrap_or(0))
    }

    /// As [`Client::select_primary`], with the serial `serial` of the
    /// event it answers.
    ///
    /// # Errors
    ///
    /// When the window server offers no primary selection, or is gone.
    pub fn select_primary_answering(&mut self, text: &str, serial: u32) -> Outcome {
        self.use_primary_selection()?;
        let handle = self.queue.handle();
        let manager = self.told.primary.manager.as_ref().ok_or("no primary selection")?;
        let source = manager.create_source(&handle, ());
        for kind in KINDS {
            source.offer(kind.to_owned());
        }
        self.told.clipboard.texts.push((source.id(), text.to_owned()));
        let device = self.told.primary.device.as_ref().ok_or("no primary selection")?;
        device.set_selection(Some(&source), serial);
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// Pastes the primary selection, as the program was last told while
    /// its window had the keyboard: the text, or `None` if it was told
    /// nothing is selected or was told nothing.
    ///
    /// # Errors
    ///
    /// When the text did not come within `patience`, is not UTF-8, or
    /// the window server is gone.
    pub fn paste_primary(&mut self, patience: Duration) -> Outcome<Option<String>> {
        let Some(offer) = self.told.primary.offers.held.clone() else { return Ok(None) };
        let (ours, theirs) = sysapi::fd::pipe().map_err(|err| err.to_string())?;
        offer.receive(KINDS[0].to_owned(), theirs.as_fd());
        drop(theirs);
        self.read(ours, patience).map(Some)
    }
}

impl Dispatch<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1, ()>
    for Told
{
    fn event(
        _told: &mut Told,
        _manager: &zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
        _event: zwp_primary_selection_device_manager_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
    }
}

impl Dispatch<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, ()> for Told {
    fn event(
        told: &mut Told,
        _device: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer } => {
                told.primary.offers.coming.push((offer, Vec::new()));
            }
            zwp_primary_selection_device_v1::Event::Selection { id } => {
                let (kinds, before) = told.primary.offers.holds(id);
                if let Some(before) = before {
                    before.destroy();
                }
                told.heard.push_back(Heard::Primary(kinds));
            }
            _ => {}
        }
    }

    event_created_child!(Told, zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE =>
            (zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()),
    ]);
}

impl Dispatch<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()> for Told {
    fn event(
        told: &mut Told,
        offer: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            told.primary.offers.has(offer, mime_type);
        }
    }
}

impl Dispatch<zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, ()> for Told {
    fn event(
        told: &mut Told,
        source: &zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            zwp_primary_selection_source_v1::Event::Send { mime_type, fd } => {
                told.clipboard.write(&source.id(), mime_type, fd);
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                told.clipboard.forget(&source.id());
                source.destroy();
                told.heard.push_back(Heard::PrimaryOver);
            }
            _ => {}
        }
    }
}
