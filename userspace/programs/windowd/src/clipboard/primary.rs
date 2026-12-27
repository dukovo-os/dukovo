// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The primary selection (`zwp_primary_selection_device_manager_v1`,
//! ADR 1092): what the person selected last, which a middle click
//! pastes where the pointer is. It is off unless the person turns it on
//! (`pointer.middle_click_paste` in windowd.json(5)).
//!
//! The global is always offered, and the setting is kept by refusing:
//! a global that comes and goes is told of to no program that is
//! connected already, and a program that bound it would have a device
//! that is dead until the desktop starts again. While the setting is
//! off, a device is told that nothing is selected, a selection a
//! program makes is canceled and a paste is closed with nothing written.
//! Turning the setting off drops the selection that is held.
//!
//! The rule is the clipboard's ([`super`], [`super::input`]). The
//! program with the keyboard is told what is selected, and no other
//! program is. A program that is not elevated sets the selection only
//! while its window has the keyboard, with the serial of a key or button
//! event it was sent in the last [`super::input::PASTE_WINDOW`], a press or a
//! release ([`Shell::refused_selecting`]), and is served a paste only
//! when its window has the keyboard and was sent a key or button press
//! in that time. So no program in the background reads what the person
//! selected, or selects what the person pastes next. What an elevated
//! program selected is an elevated program's alone ([`may_read`]).
//!
//! A selection refused is canceled, and the one that was held stays: a
//! line in the log names the program and the reason (`clipboard: ...
//! may not set the primary selection`).
//!
//! As in the clipboard, no byte of a selection passes through windowd:
//! a paste hands its descriptor to the program that selected.

use std::os::fd::{AsFd, OwnedFd};

use sysapi::time::monotonic_ns;

use smithay::reexports::wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_manager_v1::{
    self, ZwpPrimarySelectionDeviceManagerV1,
};
use smithay::reexports::wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_v1::{
    self, ZwpPrimarySelectionDeviceV1,
};
use smithay::reexports::wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_offer_v1::{
    self, ZwpPrimarySelectionOfferV1,
};
use smithay::reexports::wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_source_v1::{
    self, ZwpPrimarySelectionSourceV1,
};
use smithay::wayland::seat::WaylandFocus;
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use super::input::{Refused, say_refused};
use super::{Said, kinds, may_read};
use crate::clients::{Kind, Peer};
use crate::shell::Shell;

/// What is selected.
#[derive(Debug)]
struct Selected {
    source: ZwpPrimarySelectionSourceV1,
    /// What the program that selected is to the desktop.
    by: Kind,
}

/// The primary selection, and the programs that are told what it holds.
#[derive(Debug)]
pub struct Primary {
    /// Whether the person turned middle-click paste on.
    on: bool,
    selected: Option<Selected>,
    devices: Vec<ZwpPrimarySelectionDeviceV1>,
    /// The program with the keyboard, once it was told what is
    /// selected.
    front: Option<ClientId>,
    display: DisplayHandle,
    /// Kept for as long as programs may bind the manager.
    _offered: GlobalId,
}

impl Primary {
    /// Nothing is selected, and middle-click paste is off. The global
    /// stays for as long as `display` does.
    pub fn offer(display: &DisplayHandle) -> Primary {
        let offered = display.create_global::<Shell, ZwpPrimarySelectionDeviceManagerV1, ()>(1, ());
        Primary {
            on: false,
            selected: None,
            devices: Vec::new(),
            front: None,
            display: display.clone(),
            _offered: offered,
        }
    }

    /// Has middle-click paste on or off, as the person set it. Turned
    /// off, the selection that is held is dropped, so that nothing
    /// outlives the person's choice.
    pub fn allow(&mut self, on: bool) {
        self.on = on;
        if on {
            return;
        }
        if let Some(dropped) = self.selected.take() {
            dropped.source.cancelled();
            self.tell();
        }
    }

    /// The keyboard is with a window of `program`'s now, or with no
    /// program's. A program that got it is told what is selected.
    pub fn keyboard_with(&mut self, program: Option<&Client>) {
        let front = program.map(Client::id);
        if front == self.front {
            return;
        }
        self.front = front;
        self.tell();
    }

    /// Whether the program of `device` has the keyboard.
    fn is_front(&self, device: &ZwpPrimarySelectionDeviceV1) -> bool {
        self.front.is_some() && device.client().map(|client| client.id()) == self.front
    }

    /// What is selected as `program` may know it: nothing while the
    /// setting is off, and nothing of a program on its way out, whose
    /// windows go before what it selected with does.
    fn readable_by(&self, program: &Client) -> Option<&ZwpPrimarySelectionSourceV1> {
        let selected = self.selected.as_ref().filter(|selected| selected.source.client().is_some());
        let selected = selected.filter(|_| self.on)?;
        may_read(&selected.by, &Peer::of(program).who.kind).then_some(&selected.source)
    }

    /// Tells `device`, whose program has the keyboard, what is
    /// selected.
    fn tell_device(&self, device: &ZwpPrimarySelectionDeviceV1) {
        let Some(program) = device.client() else { return };
        let offer = self.readable_by(&program).and_then(|source| {
            let offer = program
                .create_resource::<ZwpPrimarySelectionOfferV1, ZwpPrimarySelectionSourceV1, Shell>(
                    &self.display,
                    device.version(),
                    source.clone(),
                )
                .ok()?;
            device.data_offer(&offer);
            for kind in kinds::told_to(source, &program) {
                offer.offer(kind);
            }
            Some(offer)
        });
        device.selection(offer.as_ref());
    }

    /// Tells the devices of the program with the keyboard what is
    /// selected.
    fn tell(&self) {
        for device in self.devices.iter().filter(|device| self.is_front(device)) {
            self.tell_device(device);
        }
    }

    /// `source`'s program selects, or nothing is selected. The program
    /// whose selection it was is told that it is dropped.
    fn select(&mut self, source: Option<ZwpPrimarySelectionSourceV1>) {
        let by = |source: &ZwpPrimarySelectionSourceV1| {
            Some(Peer::of(&source.client()?).who.kind.clone())
        };
        let selected = source.and_then(|source| Some(Selected { by: by(&source)?, source }));
        if let Some(before) = std::mem::replace(&mut self.selected, selected) {
            before.source.cancelled();
        }
        self.tell();
    }

    /// What `source` was is gone, with its program or before it.
    fn gone(&mut self, source: &ZwpPrimarySelectionSourceV1) {
        if self.selected.as_ref().is_some_and(|selected| selected.source == *source) {
            self.selected = None;
            self.tell();
        }
    }

    /// `program`, which was told of `from`, pastes its data of the kind
    /// `kind` into `pipe`. If something else is selected by now, or
    /// the setting is off, or `from` has no such data, the pipe is
    /// closed with nothing in it.
    fn paste(
        &self,
        from: &ZwpPrimarySelectionSourceV1,
        program: &Client,
        kind: String,
        pipe: &OwnedFd,
    ) {
        let held =
            self.on && self.selected.as_ref().is_some_and(|selected| selected.source == *from);
        if held && kinds::told_to(from, program).contains(&kind) {
            from.send(kind, pipe.as_fd());
        }
    }
}

impl Shell {
    /// Why `program` may not set the primary selection with `serial`
    /// now, if it may not: no window of it has the keyboard, or `serial`
    /// is not that of a key or button event it was sent in the last
    /// [`super::input::PASTE_WINDOW`]. A release serves as a press does, and no
    /// press need be that recent: a selection made by a drag or by a key
    /// held down is offered when the button or the key comes up, which
    /// may be long after it went down.
    fn refused_selecting(&self, program: &Client, serial: u32) -> Option<Refused> {
        if Peer::of(program).who.kind.elevated() {
            return None;
        }
        if !self.has_keyboard(program) {
            Some(Refused::NoKeyboard)
        } else if !self.clipboard.inputs.carries(&program.id(), serial, monotonic_ns()) {
            Some(Refused::WrongSerial)
        } else {
            None
        }
    }
}

impl GlobalDispatch<ZwpPrimarySelectionDeviceManagerV1, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        manager: New<ZwpPrimarySelectionDeviceManagerV1>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(manager, ());
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceManagerV1, ()> for Shell {
    fn request(
        shell: &mut Shell,
        _client: &Client,
        _manager: &ZwpPrimarySelectionDeviceManagerV1,
        request: zwp_primary_selection_device_manager_v1::Request,
        (): &(),
        _display: &DisplayHandle,
        init: &mut DataInit<'_, Shell>,
    ) {
        use zwp_primary_selection_device_manager_v1::Request;
        match request {
            Request::CreateSource { id } => {
                init.init(id, Said::default());
            }
            // There is one seat.
            Request::GetDevice { id, seat: _ } => {
                let device = init.init(id, ());
                let primary = &mut shell.clipboard.primary;
                // A program that has the keyboard already was not told
                // when it got it.
                if primary.is_front(&device) {
                    primary.tell_device(&device);
                }
                primary.devices.push(device);
            }
            // `destroy` leaves what the manager made.
            _ => {}
        }
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, ()> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        _device: &ZwpPrimarySelectionDeviceV1,
        request: zwp_primary_selection_device_v1::Request,
        (): &(),
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        // `destroy` is told of in `destroyed`.
        let zwp_primary_selection_device_v1::Request::SetSelection { source, serial } = request
        else {
            return;
        };
        // What is selected in a private window is no other program's to
        // paste.
        let private = shell.active().is_some_and(|window| {
            shell.windows.private(window)
                && window.wl_surface().and_then(|surface| surface.client()).as_ref() == Some(client)
        });
        // Selecting takes the keyboard and the person's input, as
        // copying does, and the person's setting.
        if shell.clipboard.primary.on && !private {
            match shell.refused_selecting(client, serial) {
                None => return shell.clipboard.primary.select(source),
                Some(why) => say_refused(client, "set the primary selection", &why),
            }
        }
        if let Some(source) = source {
            source.cancelled();
        }
    }

    fn destroyed(
        shell: &mut Shell,
        _client: ClientId,
        device: &ZwpPrimarySelectionDeviceV1,
        (): &(),
    ) {
        shell.clipboard.primary.devices.retain(|kept| kept != device);
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, Said> for Shell {
    fn request(
        _shell: &mut Shell,
        _client: &Client,
        _source: &ZwpPrimarySelectionSourceV1,
        request: zwp_primary_selection_source_v1::Request,
        said: &Said,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        // `destroy` is told of in `destroyed`.
        if let zwp_primary_selection_source_v1::Request::Offer { mime_type } = request {
            said.has(mime_type);
        }
    }

    fn destroyed(
        shell: &mut Shell,
        _client: ClientId,
        source: &ZwpPrimarySelectionSourceV1,
        _said: &Said,
    ) {
        shell.clipboard.primary.gone(source);
    }
}

impl Dispatch<ZwpPrimarySelectionOfferV1, ZwpPrimarySelectionSourceV1> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        _offer: &ZwpPrimarySelectionOfferV1,
        request: zwp_primary_selection_offer_v1::Request,
        from: &ZwpPrimarySelectionSourceV1,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        // `destroy`.
        let zwp_primary_selection_offer_v1::Request::Receive { mime_type, fd } = request else {
            return;
        };
        // A paste refused is the same to the program as one with
        // nothing to give: `fd` is closed unwritten.
        match shell.refused_for(client, None) {
            None => shell.clipboard.primary.paste(from, client, mime_type, &fd),
            Some(why) => say_refused(client, "paste the primary selection", &why),
        }
    }
}
