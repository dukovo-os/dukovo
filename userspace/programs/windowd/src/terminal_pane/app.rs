// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app asks of a pane (`dukovo_terminal_pane_v1`), read from its
//! connection. What comes of it is [`super`]'s.

use std::ffi::{CStr, CString};
use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Rectangle};
use window_protocols::terminal_pane::{FOLDER_MOST, LINE_MOST, PANES, pane, panes};

use super::Folder;
use crate::clients::{Kind as Is, Peer};
use crate::shell::Shell;

/// What a program that has the global is given.
#[derive(Debug)]
struct Offer;

/// A pane of its.
#[derive(Debug)]
struct OfOne;

/// Offers the global on `display`, for as long as the display is there.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    let handle = display.backend_handle();
    handle.create_global::<Shell>(&PANES, PANES.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn can_view(&self, _client: ClientId, data: &Arc<dyn ClientData>, _global: GlobalId) -> bool {
        // A program of the person's own starts a terminal itself.
        data.downcast_ref::<Peer>().is_some_and(|peer| matches!(peer.who.kind, Is::App(_)))
    }

    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _id: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let (panes::PANE, [Argument::NewId(id), Argument::Object(surface)]) =
            (request.opcode, &request.args[..])
        else {
            return None;
        };
        let data: Option<Arc<dyn ClientData>> = handle.get_client_data(client.clone()).ok();
        let peer = data.as_ref().and_then(|data| data.downcast_ref::<Peer>());
        let process = peer.map_or(0, |peer| peer.who.process);
        let surface = WlSurface::from_id(&DisplayHandle::from(handle.clone()), surface.clone());
        if let Ok(surface) = surface
            && !shell.terminal_pane_made(id.clone(), (client, process), surface)
        {
            let said = c"the program has as many panes as it may";
            handle.post_error(request.sender_id, panes::TOO_MANY, said.to_owned());
        }
        Some(Arc::new(OfOne))
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _id: ObjectId,
    ) {
    }
}

/// A request of a pane, read.
enum Asks {
    Open { folder: Folder, serial: u32 },
    Place(Rectangle<i32, Logical>),
    Line { number: u32, text: CString, serial: u32 },
    TakeBack { serial: u32 },
}

/// Whether `text` is one that an app may send, of no more than `most` bytes.
fn is_text(text: &CString, most: usize) -> bool {
    !text.is_empty() && text.as_bytes().len() <= most && text.to_str().is_ok()
}

/// Reads the arguments `args` of the request `opcode` of a pane: none for
/// `destroy`, of which the object hears otherwise.
///
/// # Errors
///
/// The number of the protocol's error, and what it says.
fn read(
    opcode: u16,
    args: impl IntoIterator<Item = Argument<ObjectId, OwnedFd>>,
) -> Result<Option<Asks>, (u32, &'static CStr)> {
    let mut args = args.into_iter();
    let asks = match (opcode, args.next(), args.next(), args.next(), args.next()) {
        (
            pane::OPEN,
            Some(Argument::Str(Some(path))),
            Some(Argument::Fd(open)),
            Some(Argument::Uint(serial)),
            None,
        ) => {
            if !is_text(&path, FOLDER_MOST) || !path.as_bytes().starts_with(b"/") {
                return Err((pane::BAD_TEXT, c"a folder is no path that the protocol allows"));
            }
            Asks::Open { folder: Folder { path: *path, open }, serial }
        }
        (
            pane::PLACE,
            Some(Argument::Int(x)),
            Some(Argument::Int(y)),
            Some(Argument::Int(width)),
            Some(Argument::Int(height)),
        ) => {
            if width < 0 || height < 0 {
                return Err((pane::BAD_PLACE, c"a place has a side below zero"));
            }
            Asks::Place(Rectangle::new((x, y).into(), (width, height).into()))
        }
        (
            pane::LINE,
            Some(Argument::Uint(number)),
            Some(Argument::Str(Some(text))),
            Some(Argument::Uint(serial)),
            None,
        ) => {
            if !is_text(&text, LINE_MOST) {
                return Err((
                    pane::BAD_TEXT,
                    c"a line is empty or longer than the protocol allows",
                ));
            }
            Asks::Line { number, text: *text, serial }
        }
        (pane::TAKE_BACK, Some(Argument::Uint(serial)), None, None, None) => {
            Asks::TakeBack { serial }
        }
        _ => return Ok(None),
    };
    Ok(Some(asks))
}

impl ObjectData<Shell> for OfOne {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let id = request.sender_id;
        match read(request.opcode, request.args) {
            Ok(Some(Asks::Open { folder, serial })) => shell.open_terminal(&id, folder, serial),
            Ok(Some(Asks::Place(place))) => {
                // It counts with what the app draws next.
                shell.terminals.pane(&id).into_iter().for_each(|pane| pane.named = Some(place));
            }
            Ok(Some(Asks::Line { number, text, serial })) => {
                shell.lay_line(&id, number, text, serial);
            }
            Ok(Some(Asks::TakeBack { serial })) => shell.take_terminal_back(&id, serial),
            Ok(None) => {}
            Err((error, said)) => handle.post_error(id, error, said.to_owned()),
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        id: ObjectId,
    ) {
        shell.terminal_pane_gone(&id);
    }
}
