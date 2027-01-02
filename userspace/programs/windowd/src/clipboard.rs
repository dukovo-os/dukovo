// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipboard: what one program copied, for another to paste (ADR
//! 0844).
//!
//! A program that copies keeps what it copied. It says which kinds of
//! data it has, as MIME types, and the clipboard holds its word that
//! it writes one out when asked: a program that pastes names a kind
//! and brings a pipe, which windowd passes to the program that copied.
//! No byte of what was copied passes through windowd, but for a picture of
//! the screen: that is windowd's own copy, which it holds and writes out
//! itself ([`own`]).
//!
//! Two sets of programs are told what the clipboard holds:
//!
//! - the program with the keyboard (`wl_data_device`): when it gets
//!   the keyboard, and whenever the clipboard changes while it has it.
//!   A program copies through the same object, which takes the
//!   keyboard too;
//! - a program that watches the clipboard ([`control`]), whichever
//!   window has the keyboard, which takes being the person's own, an
//!   elevated one, or an app the person gave `clipboard.read`.
//!
//! One rule holds for both ([`may_read`]): what an elevated program
//! copied is told to elevated programs only (ADR 0843). Every other
//! program is told that the clipboard is empty for as long as that copy
//! is in it, so that none pastes what was there before.
//!
//! The clipboard is empty again when the program that copied goes, or
//! lets go of what it copied with: nothing outlives its program here. What
//! does is desktopd's to hold: it is told how the last copy is ([`last`])
//! and copies it again in its program's place
//! ([`crate::shell_protocol::copies`]). What is marked as a secret is never
//! desktopd's to read, in its own panels neither.
//!
//! What is selected, for the middle button, is a second selection of
//! its own ([`primary`]), off unless the person turns it on.
//!
//! A program drags between its own windows, and into those of other
//! programs ([`drag`]).
//!
//! A program is told of the kinds of data another one has but for those
//! that are not for it ([`kinds`], ADR 1227): files go between programs by
//! a ticket of docd's, not by the paths an app in its sandbox names.
//!
//! A text that an AI client put there, as the person let it (ADR 1271), is
//! windowd's own copy too, with a mark that names the client: what is pasted
//! into a terminal runs. No program can give that mark or take it away, and
//! desktopd, which would copy the text again without it, never has it.
//!
//! A program that is not elevated pastes and copies only as the
//! person's own input to its window asks it to ([`input`]): a paste is
//! served within [`input::PASTE_WINDOW`] of a key or button press the program
//! was sent, and a copy is taken with the serial of an event it was
//! sent in that time. A program elevated, and one that watches, are
//! the person's own and not held to it.

pub mod control;
pub mod drag;
pub mod input;
mod kinds;
pub mod last;
mod own;
pub mod primary;

use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex, PoisonError};

use smithay::reexports::wayland_protocols::ext::data_control::v1::server::ext_data_control_device_v1::ExtDataControlDeviceV1;
use smithay::reexports::wayland_protocols::ext::data_control::v1::server::ext_data_control_source_v1::ExtDataControlSourceV1;
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_data_device::{self, WlDataDevice};
use smithay::reexports::wayland_server::protocol::wl_data_device_manager::{
    self, DndAction, WlDataDeviceManager,
};
use smithay::reexports::wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use smithay::reexports::wayland_server::protocol::wl_data_source::{self, WlDataSource};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::compositor;
use sysapi::time::monotonic_ns;
use window_protocols::drag::CLIENT_KIND;

use self::drag::Drag;
use self::drag::hands::{self, Hands};
use self::input::{Inputs, Refused, say_refused};
use self::primary::Primary;
use crate::clients::{Kind, Peer, Serves};
use crate::screen_picture::saving::Png;
use crate::shell::Shell;
use crate::shell_protocol::belongs::Belongs;

/// How many kinds of data one copy has at most: what a program says
/// beyond them is not kept. Each is sent to every program that is told
/// of the copy.
pub const KINDS_MAX: usize = 128;

/// How long a kind of data may be, in bytes: a longer one is not kept.
/// A kind is sent to other programs in `offer` events, and a message
/// longer than a program's buffer ends that program's connection; a
/// MIME type is at most 255 bytes (RFC 6838).
pub const KIND_MOST: usize = 255;

/// Whether a program of the kind `reader` is told of what a program of
/// the kind `by` copied, and may read it: all but what an elevated
/// program copied, which is an elevated program's alone.
pub fn may_read(by: &Kind, reader: &Kind) -> bool {
    !by.elevated() || reader.elevated()
}

/// What a program did with what it copies with that the protocol has
/// no place for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Misused {
    /// It copied or dragged with it before.
    Twice,
    /// It said which actions a drop may take: it is a drag's.
    ADrags,
}

/// What a program has said of what it copies with.
#[derive(Debug, Default)]
pub struct Said(Mutex<Saying>);

#[derive(Debug, Default)]
struct Saying {
    /// The kinds of data it has.
    kinds: Vec<String>,
    /// Whether one of them, kept or not, marks it as a secret.
    secret: bool,
    /// Whether it copied or dragged with it: it serves once.
    used: bool,
    /// The actions a drop may take, once it said them: it is a drag's.
    actions: Option<DndAction>,
}

impl Said {
    fn with<T>(&self, what: impl FnOnce(&mut Saying) -> T) -> T {
        what(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The kinds of data the program has.
    fn kinds(&self) -> Vec<String> {
        self.with(|saying| saying.kinds.clone())
    }

    /// The program has data of the kind `kind` too, which is kept if it
    /// is no longer than [`KIND_MOST`] and fewer than [`KINDS_MAX`] are.
    /// `false` when it says so after it copied, which is too late.
    fn has(&self, kind: String) -> bool {
        self.with(|saying| {
            saying.secret |= last::marks_secret(&kind);
            let room = saying.kinds.len() < KINDS_MAX && kind.len() <= KIND_MOST;
            if room && !saying.kinds.contains(&kind) {
                saying.kinds.push(kind);
            }
            !saying.used
        })
    }

    /// The actions a drop of what the program drags may take.
    fn actions(&self) -> DndAction {
        self.with(|saying| saying.actions.unwrap_or(DndAction::empty()))
    }

    /// The program copies or drags with it, which it may once.
    pub(crate) fn used(&self) -> Result<(), Misused> {
        self.with(|saying| match (saying.used, saying.actions.is_some()) {
            (true, _) => Err(Misused::Twice),
            (false, drags) => {
                saying.used = true;
                if drags { Err(Misused::ADrags) } else { Ok(()) }
            }
        })
    }
}

/// What a program copied with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// As the program with the keyboard does.
    Device(WlDataSource),
    /// As a program that watches the clipboard does.
    Watcher(ExtDataControlSourceV1),
    /// windowd itself, with a picture of the screen (ADR 1211).
    Picture(Png),
    /// windowd itself, with words: the code of a color of the screen that a
    /// picture is marked on.
    Words(Arc<Vec<u8>>),
    /// windowd itself, with the text `words` that the person let the AI client
    /// `client` put there.
    OfClient { words: Arc<Vec<u8>>, client: Arc<Vec<u8>> },
}

impl Source {
    /// What its program said of it; nothing of windowd's own.
    fn said(&self) -> Option<&Said> {
        match self {
            Source::Device(source) => source.data(),
            Source::Watcher(source) => source.data(),
            Source::Picture(_) | Source::Words(_) | Source::OfClient { .. } => None,
        }
    }

    /// The kinds of data it has that `reader` is told of.
    fn kinds_for(&self, reader: &Client) -> Vec<String> {
        match self {
            Source::Device(source) => kinds::told_to(source, reader),
            Source::Watcher(source) => kinds::told_to(source, reader),
            Source::Picture(_) | Source::Words(_) | Source::OfClient { .. } => self.kinds(),
        }
    }

    /// The kinds of data it has, for windowd itself.
    fn kinds(&self) -> Vec<String> {
        match self {
            Source::Picture(_) => vec![own::KIND.to_owned()],
            Source::Words(_) => own::WORDS.map(str::to_owned).to_vec(),
            Source::OfClient { .. } => {
                own::WORDS.into_iter().chain([CLIENT_KIND]).map(str::to_owned).collect()
            }
            _ => self.said().map_or_else(Vec::new, Said::kinds),
        }
    }

    /// Whether its program marked it as a secret.
    fn secret(&self) -> bool {
        self.said().is_some_and(|said| said.with(|saying| saying.secret))
    }

    /// What copied it is to the desktop, while it is there: windowd's own
    /// copy is the person's, which they paste into any program.
    fn by(&self) -> Option<Kind> {
        let client = match self {
            Source::Device(source) => source.client(),
            Source::Watcher(source) => source.client(),
            Source::Picture(_) | Source::Words(_) | Source::OfClient { .. } => {
                return Some(Kind::Own);
            }
        };
        client.map(|client| Peer::of(&client).who.kind.clone())
    }

    /// Asks its program to write the data of the kind `kind` into
    /// `pipe`, or writes windowd's own there.
    fn write(&self, kind: String, pipe: &OwnedFd) {
        match self {
            Source::Device(source) => source.send(kind, pipe.as_fd()),
            Source::Watcher(source) => source.send(kind, pipe.as_fd()),
            Source::Picture(bytes) | Source::Words(bytes) => own::write(bytes, pipe),
            Source::OfClient { client, .. } if kind == CLIENT_KIND => own::write(client, pipe),
            Source::OfClient { words, .. } => own::write(words, pipe),
        }
    }

    /// Tells its program that the clipboard holds its copy no longer.
    fn cancel(&self) {
        match self {
            Source::Device(source) => source.cancelled(),
            Source::Watcher(source) => source.cancelled(),
            Source::Picture(_) | Source::Words(_) | Source::OfClient { .. } => {}
        }
    }
}

/// What the clipboard holds.
#[derive(Debug)]
struct Copied {
    source: Source,
    /// What the program that copied is to the desktop.
    by: Kind,
    /// What desktopd names it by, or none for one that desktopd holds.
    number: Option<u32>,
    /// The ID of the launcher of the app that made it, or empty.
    app: String,
}

/// The clipboard, and the programs that are told what it holds.
#[derive(Debug)]
pub struct Clipboard {
    copied: Option<Copied>,
    /// The number the last copy got.
    numbered: u32,
    /// The number of the last copy, once its program ended and until
    /// something is copied.
    ended: Option<u32>,
    /// What the programs are told through while they have the
    /// keyboard.
    devices: Vec<WlDataDevice>,
    /// What the programs that watch are told through.
    watchers: Vec<ExtDataControlDeviceV1>,
    /// The program with the keyboard, once it was told what the
    /// clipboard holds.
    front: Option<ClientId>,
    /// The key and button events the programs were sent, which a paste
    /// and a copy answer to.
    pub inputs: Inputs,
    /// What the person selected, which a middle click pastes.
    pub primary: Primary,
    /// The drag under way, if one is.
    drag: Option<Drag>,
    /// The window that something was dropped on, until it has the keyboard
    /// ([`Shell::go_to_dropped`]).
    dropped_on: Option<WlSurface>,
    /// What the programs hear of a drag over them through.
    pub hands: Hands,
    display: DisplayHandle,
    /// Kept for as long as programs may copy and paste, and watch.
    _offered: [GlobalId; 3],
}

impl Clipboard {
    /// An empty clipboard, offered on `display`. The globals stay for
    /// as long as the display does.
    pub fn offer(display: &DisplayHandle) -> Clipboard {
        let devices = display.create_global::<Shell, WlDataDeviceManager, ()>(3, ());
        Clipboard {
            copied: None,
            numbered: 0,
            ended: None,
            devices: Vec::new(),
            watchers: Vec::new(),
            front: None,
            inputs: Inputs::default(),
            primary: Primary::offer(display),
            drag: None,
            dropped_on: None,
            hands: Hands::default(),
            display: display.clone(),
            _offered: [devices, control::offer(display), hands::offer(display)],
        }
    }

    /// The keyboard is with a window of `program`'s now, or with no
    /// program's. A program that got it is told what the clipboard
    /// holds: what it was told before held until it lost the keyboard.
    pub fn keyboard_with(&mut self, program: Option<&Client>) {
        self.primary.keyboard_with(program);
        let front = program.map(Client::id);
        if front == self.front {
            return;
        }
        self.front = front;
        for device in self.devices.iter().filter(|device| self.is_front(device)) {
            self.tell_device(device);
        }
    }

    /// Whether the program of `device` has the keyboard.
    fn is_front(&self, device: &WlDataDevice) -> bool {
        self.front.is_some() && device.client().map(|client| client.id()) == self.front
    }

    /// What the clipboard holds as `program` may know it. A copy whose
    /// program is on its way out is no copy: the windows of a program
    /// that ends go before what it copied with does, and the program
    /// that gets the keyboard for it is not told of what nobody
    /// answers for.
    fn readable_by(&self, program: &Client) -> Option<&Source> {
        let copied = self.copied.as_ref().filter(|copied| copied.source.by().is_some())?;
        let peer = Peer::of(program);
        let kept_from = peer.serves() == Some(Serves::Desktop) && copied.source.secret();
        (may_read(&copied.by, &peer.who.kind) && !kept_from).then_some(&copied.source)
    }

    /// Tells `device`, whose program has the keyboard, what the
    /// clipboard holds.
    fn tell_device(&self, device: &WlDataDevice) {
        let Some(program) = device.client() else { return };
        let offer = self.readable_by(&program).and_then(|source| {
            let offer = program.create_resource::<WlDataOffer, Source, Shell>(
                &self.display,
                device.version(),
                source.clone(),
            );
            let offer = offer.ok()?;
            device.data_offer(&offer);
            for kind in source.kinds_for(&program) {
                offer.offer(kind);
            }
            Some(offer)
        });
        device.selection(offer.as_ref());
    }

    /// Tells each program that is told, what the clipboard holds now.
    fn tell(&self) {
        for device in self.devices.iter().filter(|device| self.is_front(device)) {
            self.tell_device(device);
        }
        for watcher in &self.watchers {
            self.tell_watcher(watcher);
        }
    }

    /// The clipboard holds what `source`'s program copied from now on,
    /// or nothing. `app` is the ID of that app's launcher, or empty.
    fn copy(&mut self, source: Option<Source>, app: String) {
        self.replace(source, |numbered| {
            *numbered = numbered.checked_add(1).unwrap_or(1);
            Some((*numbered, app))
        });
    }

    /// The clipboard holds `source` from now on, which `named` gives its
    /// number and its app unless it is desktopd's. The program whose copy
    /// it held is told that its copy is in it no longer.
    fn replace(
        &mut self,
        source: Option<Source>,
        named: impl FnOnce(&mut u32) -> Option<(u32, String)>,
    ) {
        let copied = source.and_then(|source| {
            let by = source.by()?;
            let (number, app) = named(&mut self.numbered).unzip();
            Some(Copied { source, by, number, app: app.unwrap_or_default() })
        });
        self.ended = None;
        let before = std::mem::replace(&mut self.copied, copied);
        if let Some(before) = before {
            before.source.cancel();
        }
        self.tell();
    }

    /// The clipboard holds the picture of the screen `png` from now on,
    /// until something else is copied.
    pub fn copy_picture(&mut self, png: Png) {
        self.copy(Some(Source::Picture(png)), String::new());
    }

    /// The clipboard holds `words` from now on, which the person had windowd
    /// copy, until something else is copied.
    pub fn copy_words(&mut self, words: &str) {
        self.copy(Some(Source::Words(Arc::new(words.as_bytes().to_vec()))), String::new());
    }

    /// The clipboard holds `words` from now on, which the person let the AI
    /// client called `client` put there, until something else is copied. It
    /// says so of itself ([`CLIENT_KIND`]).
    pub fn copy_of_client(&mut self, words: &str, client: &str) {
        let bytes = |text: &str| Arc::new(text.as_bytes().to_vec());
        let source = Source::OfClient { words: bytes(words), client: bytes(client) };
        self.copy(Some(source), String::new());
    }

    /// What `source` was is gone, with its program or before it.
    fn gone(&mut self, source: &Source) {
        if let Some(copied) = self.copied.take_if(|copied| copied.source == *source) {
            self.ends(&copied);
            self.tell();
        }
    }

    /// `program`, which was told of `from`, pastes its data of the kind
    /// `kind` into `pipe`. If the clipboard holds another copy by now,
    /// or one that is no longer the program's to read, or that copy has no
    /// such data for it, the pipe is closed with nothing in it.
    fn paste(&self, program: &Client, from: &Source, kind: String, pipe: &OwnedFd) {
        let held = self.readable_by(program).is_some_and(|source| source == from);
        if held && from.kinds_for(program).contains(&kind) {
            from.write(kind, pipe);
        }
    }
}

impl Shell {
    /// Whether a window of `program`'s has the keyboard.
    fn has_keyboard(&self, program: &Client) -> bool {
        let with = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        with.and_then(|surface| surface.client()).is_some_and(|its| its == *program)
    }

    /// The ID of the launcher that the window with the keyboard belongs to,
    /// if it is `program`'s and has one, or empty.
    fn app_with_keyboard(&self, program: &Client) -> String {
        let with = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        let its = with.filter(|surface| surface.client().is_some_and(|its| its == *program));
        match its.map(|surface| self.belongs(&surface)) {
            Some(Belongs::Launcher(id)) => id,
            Some(Belongs::Program { .. }) | None => String::new(),
        }
    }
}

impl Shell {
    /// Why `program` may not paste or copy now, if it may not: no
    /// window of it has the keyboard, or it was sent no key or button
    /// press in the last [`input::PASTE_WINDOW`]. A copy is refused for the
    /// serial too: `serial` is `Some` for it.
    fn refused_for(&self, program: &Client, serial: Option<u32>) -> Option<Refused> {
        if Peer::of(program).who.kind.elevated() {
            return None;
        }
        let (id, now) = (program.id(), monotonic_ns());
        if !self.has_keyboard(program) {
            Some(Refused::NoKeyboard)
        } else if !self.clipboard.inputs.pressed_lately(&id, now) {
            Some(Refused::NoInput)
        } else if serial.is_some_and(|serial| !self.clipboard.inputs.carries(&id, serial, now)) {
            Some(Refused::WrongSerial)
        } else {
            None
        }
    }
}

impl GlobalDispatch<WlDataDeviceManager, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        manager: New<WlDataDeviceManager>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(manager, ());
    }
}

impl Dispatch<WlDataDeviceManager, ()> for Shell {
    fn request(
        shell: &mut Shell,
        _client: &Client,
        _manager: &WlDataDeviceManager,
        request: wl_data_device_manager::Request,
        (): &(),
        _display: &DisplayHandle,
        init: &mut DataInit<'_, Shell>,
    ) {
        use wl_data_device_manager::Request;
        match request {
            Request::CreateDataSource { id } => {
                init.init(id, Said::default());
            }
            // There is one seat.
            Request::GetDataDevice { id, seat: _ } => {
                let device = init.init(id, ());
                // A program that has the keyboard already was not told
                // when it got it.
                if shell.clipboard.is_front(&device) {
                    shell.clipboard.tell_device(&device);
                }
                shell.clipboard.devices.push(device);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, Said> for Shell {
    fn request(
        _shell: &mut Shell,
        _client: &Client,
        source: &WlDataSource,
        request: wl_data_source::Request,
        said: &Said,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use wl_data_source::Request;
        match request {
            // The protocol lets a program say more after it copied;
            // who was told of the copy is not told again.
            Request::Offer { mime_type } => {
                said.has(mime_type);
            }
            Request::SetActions { dnd_actions } => match dnd_actions.into_result() {
                Ok(actions) => said.with(|saying| saying.actions = Some(actions)),
                Err(_) => {
                    let why = "the actions are not the protocol's";
                    source.post_error(wl_data_source::Error::InvalidActionMask, why);
                }
            },
            // `destroy` is told of in `destroyed`.
            _ => {}
        }
    }

    fn destroyed(shell: &mut Shell, _client: ClientId, source: &WlDataSource, _said: &Said) {
        shell.drag_source_gone(source);
        shell.clipboard.gone(&Source::Device(source.clone()));
    }
}

/// Notes that a program copies with `source` through `device`, or
/// drags with it. `false` when the protocol does not let it, which
/// ends the program: it used `source` before, or copies with what it
/// made for a drag.
fn takes(device: &WlDataDevice, source: &WlDataSource, to_copy: bool) -> bool {
    match source.data::<Said>().map(Said::used) {
        Some(Err(Misused::Twice)) => {
            let why = "the program copied or dragged with that before";
            device.post_error(wl_data_device::Error::UsedSource, why);
            false
        }
        Some(Err(Misused::ADrags)) if to_copy => {
            let why = "what was made for a drag holds no copy";
            source.post_error(wl_data_source::Error::InvalidSource, why);
            false
        }
        _ => true,
    }
}

impl Dispatch<WlDataDevice, ()> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        device: &WlDataDevice,
        request: wl_data_device::Request,
        (): &(),
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use wl_data_device::Request;
        match request {
            Request::SetSelection { source, serial } => {
                if source.as_ref().is_some_and(|source| !takes(device, source, true)) {
                    return;
                }
                // Copying takes the keyboard, as emptying the clipboard
                // does: a program in the back changes nothing the
                // person pastes. It takes the person's input too, by
                // the serial of an event the program was sent.
                match shell.refused_for(client, Some(serial)) {
                    None => {
                        let app = shell.app_with_keyboard(client);
                        shell.clipboard.copy(source.map(Source::Device), app);
                    }
                    Some(why) => {
                        say_refused(client, "copy", &why);
                        if let Some(source) = source {
                            source.cancelled();
                        }
                    }
                }
            }
            // A drag with nothing to give is the program's own, which it
            // goes on with by the pointer's events.
            Request::StartDrag { source, origin, icon, serial } => {
                let role = |icon| compositor::give_role(icon, drag::ICON).is_err();
                if icon.as_ref().is_some_and(role) {
                    let why = "the drag's picture has another role";
                    return device.post_error(wl_data_device::Error::Role, why);
                }
                if let Some(source) = source.filter(|source| takes(device, source, false)) {
                    shell.start_drag(client, source, (origin, icon), serial.into());
                }
            }
            // `release` is told of in `destroyed`.
            _ => {}
        }
    }

    fn destroyed(shell: &mut Shell, _client: ClientId, device: &WlDataDevice, (): &()) {
        shell.clipboard.devices.retain(|kept| kept != device);
    }
}

impl Dispatch<WlDataOffer, Source> for Shell {
    fn request(
        shell: &mut Shell,
        client: &Client,
        offer: &WlDataOffer,
        request: wl_data_offer::Request,
        from: &Source,
        _display: &DisplayHandle,
        _init: &mut DataInit<'_, Shell>,
    ) {
        use wl_data_offer::Request;
        match request {
            // A paste refused is the same to the program as one the
            // clipboard has nothing for: `fd` is closed unwritten.
            Request::Receive { mime_type, fd } => match shell.refused_for(client, None) {
                None => shell.clipboard.paste(client, from, mime_type, &fd),
                Some(why) => say_refused(client, "paste", &why),
            },
            Request::Finish => {
                let why = "nothing was dropped: what is offered is the clipboard's";
                offer.post_error(wl_data_offer::Error::InvalidFinish, why);
            }
            // `accept` and `set_actions` are a drop's, and there is
            // none; `destroy`.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{KIND_MOST, KINDS_MAX, Said};

    #[test]
    fn a_kind_longer_than_a_mime_type_may_be_is_not_kept() {
        let said = Said::default();
        said.has("a".repeat(KIND_MOST + 1));
        said.has("a".repeat(KIND_MOST));
        assert_eq!(said.kinds(), ["a".repeat(KIND_MOST)]);
    }

    #[test]
    fn the_mark_of_a_secret_counts_after_the_most_kinds_that_are_kept() {
        let said = Said::default();
        for kind in 0..KINDS_MAX {
            said.has(format!("text/x-{kind}"));
        }
        assert!(!said.with(|saying| saying.secret));
        said.has(super::last::SECRET_HINT.to_owned());
        assert!(said.with(|saying| saying.secret));
    }

    #[test]
    fn kinds_beyond_the_most_are_not_kept() {
        let said = Said::default();
        for kind in 0..=KINDS_MAX {
            said.has(format!("text/x-{kind}"));
        }
        assert_eq!(said.kinds().len(), KINDS_MAX);
    }
}
