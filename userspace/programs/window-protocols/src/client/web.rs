// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's side of `dukovo_web_v1`: its connection to the web engine,
//! which has nothing to do with the one to the window server, and its pages.
//!
//! A [`Web`] is read by one thread of the program, which waits for its
//! [`poll_fd`](Web::poll_fd). What a page tells goes to its [`Ears`] on that
//! thread. Any thread asks something of a [`Page`].

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use sysapi::poll::wait_readable;
use wayland_backend::client::{Backend, ObjectData, ObjectId, WaylandError};
use wayland_backend::protocol::{Argument, Message};

use super::{Global, NotSent, Quiet, bind_with, request};
use crate::web::messages::{Ask, Ears, Source, Start, Told};
use crate::web::{ENGINE, ORIGINS_MOST, engine, rules, source};

pub(crate) mod part;
#[cfg(test)]
mod tests;

use part::args;
pub use part::sealed;

/// The number of `wl_display.get_registry` among the display's requests.
const GET_REGISTRY: u16 = 1;
/// The number of `wl_registry.global` among the registry's events.
const GLOBAL: u16 = 0;

/// How long the engine has to say what it is once it runs.
const GREETS_WITHIN: Duration = Duration::from_secs(30);

/// The web engine, as one program has it. Pages stay open without it.
pub struct Web {
    backend: Backend,
    object: ObjectId,
    /// The words of the engine's version, and who waits for a store that is
    /// emptied.
    engine: Arc<Engine>,
    /// Who hears of the pages, to be told when the connection is gone.
    ears: Mutex<Vec<Weak<dyn Ears>>>,
    last_clear: AtomicU32,
}

impl Web {
    /// The engine at the other end of `stream`, which is told of pages. It
    /// may just be starting, so this waits up to half a minute for it.
    ///
    /// # Errors
    ///
    /// When it ends, or says nothing, or is something else.
    pub fn over(stream: UnixStream) -> io::Result<Web> {
        Web::within(stream, GREETS_WITHIN)
    }

    fn within(stream: UnixStream, patience: Duration) -> io::Result<Web> {
        let backend = Backend::connect(stream).map_err(io::Error::other)?;
        let globals = Arc::new(Globals::default());
        let ask = [Argument::NewId(ObjectId::null())];
        let hears = Arc::<Globals>::clone(&globals);
        let registry =
            request(&backend, &backend.display_id(), GET_REGISTRY, ask, Some(hears), None)
                .map_err(io::Error::other)?;
        flush(&backend)?;
        let latest = Instant::now() + patience;
        let global = loop {
            if let Some(global) = *globals.0.lock().unwrap_or_else(PoisonError::into_inner) {
                break global;
            }
            let left = latest.saturating_duration_since(Instant::now());
            if left.is_zero() || !wait_readable(backend.poll_fd(), left)? {
                return Err(io::ErrorKind::TimedOut.into());
            }
            read(&backend)?;
        };
        let engine = Arc::new(Engine::default());
        let hears = Arc::<Engine>::clone(&engine);
        let object =
            bind_with(&backend, &registry, global, &ENGINE, hears).map_err(io::Error::other)?;
        Ok(Web { backend, object, engine, ears: Mutex::default(), last_clear: AtomicU32::new(0) })
    }

    /// What is readable when there is something to [`read`](Web::read).
    #[must_use]
    pub fn poll_fd(&self) -> BorrowedFd<'_> {
        self.backend.poll_fd()
    }

    /// Takes in what came, and has each page's ears hear its part of it.
    ///
    /// # Errors
    ///
    /// When the connection is gone, which the ears hear too.
    pub fn read(&self) -> io::Result<()> {
        read(&self.backend).inspect_err(|_| {
            let ears = std::mem::take(&mut *self.lock_ears());
            ears.iter().filter_map(Weak::upgrade).for_each(|ears| ears.lost());
        })
    }

    fn lock_ears(&self) -> MutexGuard<'_, Vec<Weak<dyn Ears>>> {
        self.ears.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends what was asked. Returns whether all of it went: what did not
    /// waits until the socket takes more.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn flush(&self) -> io::Result<bool> {
        flush(&self.backend)
    }

    /// The engine's version, once it told it.
    #[must_use]
    pub fn version(&self) -> String {
        self.engine.0.lock().unwrap_or_else(PoisonError::into_inner).version.clone()
    }

    /// Tells how the person's desktop looks: bits of [`crate::web::look`],
    /// and the accent as 0xRRGGBB.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn set_look(&self, look: u32, accent: u32) -> Result<(), NotSent> {
        self.send(engine::SET_LOOK, args!(look, accent)?)
    }

    /// Tells the person's languages, as BCP 47 tags with commas between them,
    /// and the name of their time zone.
    ///
    /// # Errors
    ///
    /// When the connection is gone, or a text is longer than it may be.
    pub fn set_place(&self, languages: &str, time_zone: &str) -> Result<(), NotSent> {
        self.send(engine::SET_PLACE, args!(languages, time_zone)?)
    }

    /// Empties the store of `origin`, or all of it when that is empty, and
    /// has `done` run on the thread that reads once the engine did.
    ///
    /// # Errors
    ///
    /// When the connection is gone, or the origin is longer than it may be.
    pub fn clear(&self, origin: &str, done: Box<dyn FnOnce() + Send>) -> Result<(), NotSent> {
        let number = self.last_clear.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let args = args!(number, origin)?;
        self.engine.0.lock().unwrap_or_else(PoisonError::into_inner).clears.insert(number, done);
        self.send(engine::CLEAR, args)
    }

    /// Opens the page that `from` says, which `ears` hears of.
    ///
    /// # Errors
    ///
    /// When the connection is gone, a text is longer than it may be, or HTML
    /// does not fit in memory a second time.
    pub fn open(&self, from: &Source, ears: Arc<dyn Ears>) -> io::Result<Page> {
        let lists = [
            (source::ADD_SITE, &from.sites),
            (source::ADD_BRIDGE, &from.bridge),
            (source::ADD_SCRIPT_ORIGIN, &from.scripts_from),
        ];
        // The source is made only once all of it can be sent: one that is
        // left half told would stay in the engine.
        let mut asks = Vec::new();
        for (opcode, origins) in lists {
            if origins.len() > ORIGINS_MOST {
                return Err(io::Error::other(NotSent::TooLong));
            }
            for origin in origins {
                asks.push((opcode, args!(origin.as_str()).map_err(io::Error::other)?));
            }
        }
        // Until the request is sent it holds only the number of the file.
        let mut html = None;
        asks.push(match &from.start {
            Start::Address(address) => {
                (source::SET_ADDRESS, args!(address.as_str()).map_err(io::Error::other)?)
            }
            Start::Asset(name) => {
                (source::SET_ASSET, args!(name.as_str()).map_err(io::Error::other)?)
            }
            Start::Html(text, base) => {
                let (file, size) = part::sealed(text.as_bytes(), crate::web::HTML_MOST)?;
                let file = html.insert(file);
                (source::SET_HTML, args!(&*file, size, base.as_str()).map_err(io::Error::other)?)
            }
        });
        let flag = |is_so: bool, flag: u32| if is_so { flag } else { 0 };
        let flags = flag(from.is_private, rules::PRIVATE)
            | flag(from.runs_scripts, rules::SCRIPTS)
            | flag(from.goes_anywhere, rules::ANYWHERE);
        let set = args!(flags, from.remote_pictures as u32).map_err(io::Error::other)?;
        asks.push((source::SET_RULES, set));
        let heard = Arc::downgrade(&ears);
        let made = || -> Result<ObjectId, NotSent> {
            let new = || [Argument::NewId(ObjectId::null())];
            let source = request(
                &self.backend,
                &self.object,
                engine::CREATE_SOURCE,
                new(),
                Some(Arc::new(Quiet)),
                None,
            )?;
            for (opcode, args) in asks {
                request(&self.backend, &source, opcode, args, None, None)?;
            }
            let hears = Some(Arc::new(Hears(ears)) as Arc<dyn ObjectData>);
            request(&self.backend, &source, source::OPEN, new(), hears, None)
        };
        let object = made().map_err(io::Error::other)?;
        let mut all = self.lock_ears();
        all.retain(|ears| ears.strong_count() > 0);
        all.push(heard);
        Ok(Page { backend: self.backend.clone(), object })
    }

    fn send(&self, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) -> Result<(), NotSent> {
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }
}

impl std::fmt::Debug for Web {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Web").field("version", &self.version()).finish_non_exhaustive()
    }
}

/// A page that is open, until it is dropped.
#[derive(Debug)]
pub struct Page {
    backend: Backend,
    object: ObjectId,
}

impl Page {
    /// Asks `ask` of the page. It is on its way after the next
    /// [`flush`](Page::flush).
    ///
    /// # Errors
    ///
    /// When the page is gone, or a text of it is longer than it may be.
    pub fn ask(&self, ask: &Ask) -> Result<(), NotSent> {
        let (opcode, args) = ask.sent()?;
        request(&self.backend, &self.object, opcode, args, None, None).map(|_| ())
    }

    /// Sends what was asked, as [`Web::flush`] does.
    ///
    /// # Errors
    ///
    /// When the connection is gone.
    pub fn flush(&self) -> io::Result<bool> {
        flush(&self.backend)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // An engine that is gone has no pages.
        let _ = request(&self.backend, &self.object, crate::web::page::DESTROY, [], None, None);
        let _ = self.backend.flush();
    }
}

/// Reads what came on `backend`, and dispatches it.
fn read(backend: &Backend) -> io::Result<()> {
    let read = match backend.prepare_read() {
        Some(guard) => guard.read(),
        None => backend.dispatch_inner_queue(),
    };
    match read {
        Ok(_) => Ok(()),
        Err(WaylandError::Io(why)) if why.kind() == io::ErrorKind::WouldBlock => Ok(()),
        Err(why) => Err(io::Error::other(why)),
    }
}

fn flush(backend: &Backend) -> io::Result<bool> {
    match backend.flush() {
        Ok(()) => Ok(true),
        Err(WaylandError::Io(why)) if why.kind() == io::ErrorKind::WouldBlock => Ok(false),
        Err(why) => Err(io::Error::other(why)),
    }
}

/// The registry's events, for the engine's one global.
#[derive(Debug, Default)]
struct Globals(Mutex<Option<Global>>);

impl ObjectData for Globals {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        if let (GLOBAL, [Argument::Uint(number), Argument::Str(Some(name)), Argument::Uint(has)]) =
            (event.opcode, &event.args[..])
            && name.to_bytes() == ENGINE.name.as_bytes()
        {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((*number, *has));
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The engine's own events.
#[derive(Default)]
struct Engine(Mutex<OfEngine>);

#[derive(Default)]
struct OfEngine {
    version: String,
    clears: BTreeMap<u32, Box<dyn FnOnce() + Send>>,
}

impl ObjectData for Engine {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        let mut of_engine = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let done = match (event.opcode, &event.args[..]) {
            (engine::VERSION, [Argument::Str(Some(words))]) => {
                of_engine.version = words.to_string_lossy().into_owned();
                None
            }
            (engine::CLEARED, [Argument::Uint(number)]) => of_engine.clears.remove(number),
            _ => None,
        };
        drop(of_engine);
        if let Some(done) = done {
            done();
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}

/// The events of a page.
struct Hears(Arc<dyn Ears>);

impl ObjectData for Hears {
    fn event(
        self: Arc<Self>,
        _backend: &Backend,
        event: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        if let Some(told) = Told::from_sent(event) {
            self.0.hear(told);
        }
        None
    }

    fn destroyed(&self, _object: ObjectId) {}
}
