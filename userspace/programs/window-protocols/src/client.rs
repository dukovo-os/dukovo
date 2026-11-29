// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program's side of the protocols: asking the window server for a
//! part of a window's title bar (`dukovo_title_bar_v1`, ADR 0720), and
//! giving a window the name the window server knows it again by
//! (`dukovo_session_v1`, ADR 0729).
//!
//! The protocols are spoken from this crate's tables, by the numbers of
//! their requests and events, with no code written by a tool: this is
//! how a toolkit with no generator of its own for a protocol speaks it.
//! A program that speaks the rest of Wayland with `wayland-client` has
//! its connection's [`Backend`] and its objects' [`ObjectId`]s to give.

use std::ffi::CString;
use std::fmt;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::{Arc, Mutex, PoisonError};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::{Argument, Interface, Message};

use crate::session;
use crate::title_bar::{self, Mode, Scheme, bar};

/// The number of `wl_registry.bind` among the registry's requests.
pub const BIND: u16 = 0;

/// Why a request was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSent {
    /// The object it is a request of is gone, or the connection is.
    Gone,
    /// A name it carries has a zero byte in it.
    ZeroByte,
}

impl fmt::Display for NotSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NotSent::Gone => "the object is gone",
            NotSent::ZeroByte => "the name has a zero byte in it",
        })
    }
}

impl std::error::Error for NotSent {}

impl From<NotSent> for String {
    fn from(why: NotSent) -> String {
        why.to_string()
    }
}

/// What the window server said of a window's title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarSaid {
    /// Whose the bar is.
    pub mode: Mode,
    /// How high the bar is.
    pub height: u32,
    /// The columns at the bar's left end the window server keeps.
    pub left: u32,
    /// The columns at its right end the window server keeps.
    pub right: u32,
}

/// What the window server said of the tone of a window's title bar
/// (ADR 0876).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToneSaid {
    /// Which of the desktop's schemes shows.
    pub scheme: Scheme,
    /// The colour in the middle of the bar's rows, as 0xRRGGBB.
    pub ground: u32,
    /// The title's colour, as 0xRRGGBB.
    pub words: u32,
}

/// What the title bar object last heard. An object's events come
/// wherever the connection is read, so they are kept behind a lock for
/// the program to look at.
#[derive(Debug, Default)]
struct Hears(Mutex<(Option<BarSaid>, Option<ToneSaid>)>);

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match (event.opcode, &event.args[..]) {
            // A mode this program does not know is one of a later
            // version, which it did not ask for.
            (
                bar::BAR,
                &[
                    Argument::Uint(mode),
                    Argument::Uint(height),
                    Argument::Uint(left),
                    Argument::Uint(right),
                ],
            ) => {
                if let Some(mode) = Mode::of(mode) {
                    heard.0 = Some(BarSaid { mode, height, left, right });
                }
            }
            (
                bar::TONE,
                &[Argument::Uint(scheme), Argument::Uint(ground), Argument::Uint(words)],
            ) => {
                // A colour is its three lowest bytes.
                let (ground, words) = (ground & 0xff_ffff, words & 0xff_ffff);
                heard.1 = Some(ToneSaid { scheme: Scheme::of(scheme), ground, words });
            }
            _ => {}
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// A manager hears nothing: it has no events.
#[derive(Debug)]
pub struct Quiet;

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

/// Sends the request `opcode` of `object` with `args`, and gives the
/// object it makes, if it makes one: `makes` is what hears that
/// object's events, and `bound` its interface and version where the
/// request's table does not say (`wl_registry.bind`).
///
/// # Errors
///
/// When the object is gone.
pub fn request(
    backend: &Backend,
    object: &ObjectId,
    opcode: u16,
    args: impl IntoIterator<Item = Argument<ObjectId, RawFd>>,
    makes: Option<Arc<dyn ObjectData>>,
    bound: Option<(&'static Interface, u32)>,
) -> Result<ObjectId, NotSent> {
    let request = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
    backend.send_request(request, makes, bound).map_err(|_| NotSent::Gone)
}

/// A global of the registry: its number, and the version the window
/// server has of it.
pub type Global = (u32, u32);

/// Binds the manager `manager` from the global `global` of `registry`,
/// in the later of the versions both sides have.
fn bind(
    backend: &Backend,
    registry: &ObjectId,
    (global, has): Global,
    manager: &'static Interface,
) -> Result<ObjectId, NotSent> {
    let name = CString::new(manager.name).map_err(|_| NotSent::ZeroByte)?;
    let version = manager.version.min(has).max(1);
    let bind = [
        Argument::Uint(global),
        Argument::Str(Some(Box::new(name))),
        Argument::Uint(version),
        Argument::NewId(ObjectId::null()),
    ];
    let bound = Some((manager, version));
    request(backend, registry, BIND, bind, Some(Arc::new(Quiet)), bound)
}

/// A window's title bar object.
#[derive(Debug)]
pub struct TitleBar {
    backend: Backend,
    object: ObjectId,
    hears: Arc<Hears>,
}

impl TitleBar {
    /// Makes the title bar object of `toplevel`, with a manager bound
    /// from the global `global` of `registry` and let go again: the
    /// object outlives it.
    ///
    /// # Errors
    ///
    /// When the registry or the toplevel is gone.
    pub fn of(
        backend: &Backend,
        registry: &ObjectId,
        global: Global,
        toplevel: &ObjectId,
    ) -> Result<TitleBar, NotSent> {
        let manager = bind(backend, registry, global, &title_bar::MANAGER)?;
        let hears = Arc::new(Hears::default());
        let get = [Argument::NewId(ObjectId::null()), Argument::Object(toplevel.clone())];
        let makes = Some(hears.clone() as Arc<dyn ObjectData>);
        let object =
            request(backend, &manager, title_bar::manager::GET_TITLE_BAR, get, makes, None)?;
        request(backend, &manager, title_bar::manager::DESTROY, [], None, None)?;
        Ok(TitleBar { backend: backend.clone(), object, hears })
    }

    /// What the window server last said of the bar.
    pub fn said(&self) -> Option<BarSaid> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    /// What the window server last said of the bar's tone: nothing,
    /// from one that has the protocol's first version alone.
    pub fn tone(&self) -> Option<ToneSaid> {
        self.hears.0.lock().unwrap_or_else(PoisonError::into_inner).1
    }

    /// Names the part of the bar the program draws, from the corner of
    /// the window, for the window's next commit.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn region(&self, (x, y, width, height): (i32, i32, i32, i32)) -> Result<(), NotSent> {
        let args = [x, y, width, height].map(Argument::Int);
        request(&self.backend, &self.object, bar::SET_REGION, args, None, None).map(|_| ())
    }

    /// Gives the bar back to the window server.
    ///
    /// # Errors
    ///
    /// When the object is gone.
    pub fn give_back(self) -> Result<(), NotSent> {
        request(&self.backend, &self.object, bar::DESTROY, [], None, None).map(|_| ())
    }
}

/// Gives `toplevel` the name `name`, with a manager bound from the
/// global of the number `global` of `registry` and let go again: the
/// name outlives it.
///
/// # Errors
///
/// When the registry or the toplevel is gone, or the name has a zero
/// byte in it.
pub fn name_window(
    backend: &Backend,
    registry: &ObjectId,
    global: u32,
    toplevel: &ObjectId,
    name: &str,
) -> Result<(), NotSent> {
    let manager = bind(backend, registry, (global, session::MANAGER.version), &session::MANAGER)?;
    let name = CString::new(name).map_err(|_| NotSent::ZeroByte)?;
    let names = [Argument::Object(toplevel.clone()), Argument::Str(Some(Box::new(name)))];
    request(backend, &manager, session::manager::NAME_WINDOW, names, None, None)?;
    request(backend, &manager, session::manager::DESTROY, [], None, None).map(|_| ())
}
