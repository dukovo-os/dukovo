// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the program under a drag is told beside the drag itself
//! (`dukovo_drag_v1`, ADR 1227): the modifiers the person holds, which it
//! does not hear without the keyboard, and where the drag's picture lies, so
//! that what it says of a drop is not drawn under it.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Rectangle};
use window_protocols::drag::{DRAG, Held, object};

use crate::clients::Peer;
use crate::shell::Shell;

/// The objects that programs bound.
#[derive(Debug, Default)]
pub struct Hands(Vec<(Handle, ClientId, ObjectId)>);

impl Hands {
    /// Tells the program of `surface` the event `opcode`.
    fn tell(&self, surface: &WlSurface, opcode: u16, args: &[Argument<ObjectId, i32>]) {
        let Some(program) = surface.client().map(|client| client.id()) else { return };
        for (handle, _, object) in self.0.iter().filter(|(_, of, _)| *of == program) {
            let args = args.iter().cloned().collect();
            // A program that is gone hears nothing.
            let _ = handle.send_event(Message { sender_id: object.clone(), opcode, args });
        }
    }

    /// The modifiers `held` are held over `surface`.
    pub(super) fn held(&self, surface: &WlSurface, held: Held) {
        self.tell(surface, object::HELD, &[Argument::Uint(held.bits())]);
    }

    /// The drag's picture over `surface` lies at `area` from the pointer:
    /// empty where there is none.
    pub(super) fn picture(&self, surface: &WlSurface, area: Rectangle<i32, Logical>) {
        let numbers = [area.loc.x, area.loc.y, area.size.w, area.size.h];
        self.tell(surface, object::PICTURE, &numbers.map(Argument::Int));
    }
}

/// The global, and its bound objects.
#[derive(Debug)]
struct Offer;

/// Offers the protocol on `display` to every program that takes part in
/// drags between programs, for as long as the display is there.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    let handle = display.backend_handle();
    handle.create_global::<Shell>(&DRAG, DRAG.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        data.downcast_ref::<Peer>().is_some_and(|peer| !peer.who.kind.elevated())
    }

    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        _global: GlobalId,
        object: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        shell.clipboard.hands.0.push((handle.clone(), client, object));
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // `destroy`, which `destroyed` tells of.
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        shell.clipboard.hands.0.retain(|(_, _, kept)| *kept != object);
    }
}
