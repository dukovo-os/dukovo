// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Watching the clipboard (`ext_data_control_v1`, ADR 0844): a program
//! that is told what the clipboard holds whichever window has the
//! keyboard, as one that keeps a history of copies is, and that may
//! copy without the keyboard.
//!
//! The global shows to the programs that may watch ([`watches`]): the
//! person's own, elevated ones, and an app the person gave
//! `clipboard.read`. An app without it finds no such global, and is
//! told of the clipboard while it has the keyboard, as every program
//! is.
//!
//! Each watcher is told under the clipboard's one rule
//! ([`super::may_read`]): what an elevated program copied shows to an
//! ordinary watcher as an empty clipboard. This is why the protocol is
//! spoken here and not by Smithay's own module, which tells every
//! watcher of every copy and has no place for a rule.
//!
//! There is no second clipboard for what is selected: a watcher is
//! told once that it is empty, and what it would put there is
//! cancelled.

use smithay::reexports::wayland_protocols::ext::data_control::v1::server::ext_data_control_device_v1::{
    self, ExtDataControlDeviceV1,
};
use smithay::reexports::wayland_protocols::ext::data_control::v1::server::ext_data_control_manager_v1::{
    self, ExtDataControlManagerV1,
};
use smithay::reexports::wayland_protocols::ext::data_control::v1::server::ext_data_control_offer_v1::{
    self, ExtDataControlOfferV1,
};
use smithay::reexports::wayland_protocols::ext::data_control::v1::server::ext_data_control_source_v1::{
    self, ExtDataControlSourceV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use super::{Clipboard, Misused, Said, Source};
use crate::clients::{Kind, Peer};
use crate::shell::Shell;

/// Whether a program of the kind `kind` may watch the clipboard.
pub fn watches(kind: &Kind) -> bool {
    match kind {
        Kind::Own | Kind::Elevated => true,
        Kind::App(app) => app.reads_clipboard,
    }
}

/// Offers the watchers' manager on `display`, to the programs that may
/// watch.
pub(super) fn offer(display: &DisplayHandle) -> GlobalId {
    display.create_global::<Shell, ExtDataControlManagerV1, ()>(1, ())
}

impl Clipboard {
    /// Tells `watcher` what the clipboard holds.
    pub(super) fn tell_watcher(&self, watcher: &ExtDataControlDeviceV1) {
        let Some(program) = watcher.client() else { return };
        let offer = self.readable_by(&program).and_then(|source| {
            let offer = program.create_resource::<ExtDataControlOfferV1, Source, Shell>(
                &self.display,
                watcher.version(),
                source.clone(),
            );
            let offer = offer.ok()?;
            watcher.data_offer(&offer);
            for kind in source.kinds_for(&program) {
                offer.offer(kind);
            }
            Some(offer)
        });
        watcher.selection(offer.as_ref());
    }
}

impl GlobalDispatch<ExtDataControlManagerV1, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        manager: New<ExtDataControlManagerV1>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(manager, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        watches(&Peer::of(&client).who.kind)
    }
}

impl Dispatch<ExtDataControlManagerV1, ()> for Shell {
    fn request(
        shell: &mut Shell,
        _client: &Client,
        _manager: &ExtDataControlManagerV1,
        request: ext_data_control_manager_v1::Request,
        (): &(),
        _display: &DisplayHandle,
        init: &mut DataInit<'_, Shell>,
    ) {
        use ext_data_control_manager_v1::Request;
        match request {
            Request::CreateDataSource { id } => {
                init.init(id, Said::default());
            }
            // There is one seat.
            Request::GetDataDevice { id, seat: _ } => {
                let watcher = init.init(id, ());
                shell.clipboard.tell_watcher(&watcher);
                watcher.primary_selection(None);
                shell.clipboard.watchers.push(watcher);
            }
            // `destroy`, and what a later version may add.
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, Said> for Shell {
    fn request(
        _shell: &mut Shell,
        _client: &Client,
        source: &ExtDataControlSourceV1,
        request: ext_data_control_source_v1::Request,
        said: &Said,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use ext_data_control_source_v1::{Error, Request};
        // `destroy` is told of in `destroyed`.
        let Request::Offer { mime_type } = request else { return };
        if !said.has(mime_type) {
            source.post_error(Error::InvalidOffer, "the program copied with that already");
        }
    }

    fn destroyed(
        shell: &mut Shell,
        _client: ClientId,
        source: &ExtDataControlSourceV1,
        _said: &Said,
    ) {
        shell.clipboard.gone(&Source::Watcher(source.clone()));
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Shell {
    fn request(
        shell: &mut Shell,
        _client: &Client,
        watcher: &ExtDataControlDeviceV1,
        request: ext_data_control_device_v1::Request,
        (): &(),
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use ext_data_control_device_v1::{Error, Request};
        let (source, copies) = match request {
            Request::SetSelection { source } => (source, true),
            Request::SetPrimarySelection { source } => (source, false),
            // `destroy` is told of in `destroyed`.
            _ => return,
        };
        let used = source.as_ref().and_then(|source| source.data::<Said>()).map(Said::used);
        if used == Some(Err(Misused::Twice)) {
            return watcher.post_error(Error::UsedSource, "the program copied with that before");
        }
        match source {
            // It needs no window to copy, and is known by none.
            _ if copies => shell.clipboard.copy(source.map(Source::Watcher), String::new()),
            Some(source) => source.cancelled(),
            None => {}
        }
    }

    fn destroyed(shell: &mut Shell, _client: ClientId, watcher: &ExtDataControlDeviceV1, (): &()) {
        shell.clipboard.watchers.retain(|kept| kept != watcher);
    }
}

impl Dispatch<ExtDataControlOfferV1, Source> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        _offer: &ExtDataControlOfferV1,
        request: ext_data_control_offer_v1::Request,
        from: &Source,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use ext_data_control_offer_v1::Request;
        // `destroy`, and what a later version may add.
        if let Request::Receive { mime_type, fd } = request {
            shell.clipboard.paste(client, from, mime_type, &fd);
        }
    }
}
