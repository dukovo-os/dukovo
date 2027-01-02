// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's way to the system's web engine, which runs beside it with the
//! app's own rights and shows all its pages.
//!
//! One thread connects with the first page and reads what the engine tells
//! (`Service::run`). It sleeps while nothing comes, and lets the
//! connection go with the engine, which ends a minute after the last page.
//! A page that is opened later, or again after a crash, connects anew.
//!
//! A test puts an engine of its own in the place of this one
//! ([`Engine`], `testing/web.rs`).

use std::cell::RefCell;
use std::sync::Arc;

use window_protocols::web::messages::{Ask, Ears, Source};

use super::link::Ear;
use crate::Text;

/// What shows an app's pages.
pub(crate) trait Engine: Send + Sync {
    /// Opens `source`, whose page `ear` hears of from then on: first that it
    /// is open, or else that it is lost.
    fn open(&self, source: Source, ear: Arc<Ear>);

    /// How pages are to look and speak.
    fn set_person(&self, person: Person);

    /// Empties the store of `origin`, or all of it, and has `done` hear
    /// whether that worked, on any thread.
    fn clear(&self, origin: Option<String>, done: Cleared);
}

/// Hears whether a store was emptied, or why not.
pub(crate) type Cleared = Box<dyn FnOnce(Result<(), Text>) + Send>;

/// The way to one page of the engine's. The page closes with it.
pub(crate) trait Line: Send {
    fn ask(&self, ask: Ask);
}

/// What pages are told of the person whose desktop they show on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Person {
    /// Bits of [`window_protocols::web::look`].
    pub(crate) look: u32,
    /// As 0xRRGGBB.
    pub(crate) accent: u32,
    /// BCP 47 tags with commas between them, the most wanted first.
    pub(crate) languages: String,
    pub(crate) time_zone: String,
}

thread_local! {
    /// The engine that a test's app has.
    static OF_TEST: RefCell<Option<Arc<dyn Engine>>> = const { RefCell::new(None) };
}

/// Has the pages that this thread's app opens from here on shown by `engine`,
/// or by the system's with none.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn set_of_test(engine: Option<Arc<dyn Engine>>) {
    OF_TEST.set(engine);
}

/// The engine of the app that runs on this thread.
pub(super) fn of_app() -> Arc<dyn Engine> {
    OF_TEST.with_borrow(Clone::clone).unwrap_or_else(system::of_process)
}

#[cfg(all(any(test, feature = "shell"), any(target_os = "linux", target_os = "radix")))]
pub(crate) use system::set_own;

/// Whether there is one.
pub(crate) fn is_there() -> bool {
    OF_TEST.with_borrow(Option::is_some) || system::is_there()
}

/// A developer's own system has no engine: a view shows its fallback there.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
mod system {
    use super::*;

    struct None;

    impl Engine for None {
        fn open(&self, _source: Source, ear: Arc<Ear>) {
            ear.lost();
        }

        fn set_person(&self, _person: Person) {}

        fn clear(&self, _origin: Option<String>, done: Cleared) {
            done(Err(Text::message("dukui-web-no-engine")));
        }
    }

    pub(super) fn of_process() -> Arc<dyn Engine> {
        Arc::new(None)
    }

    pub(super) fn is_there() -> bool {
        false
    }
}

#[cfg(any(target_os = "linux", target_os = "radix"))]
mod system {
    use std::io::{self, PipeReader, PipeWriter, Read, Write};
    use std::mem;
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
    use std::thread;

    use sysapi::poll::{PollFd, poll};
    use window_protocols::client::web::{Page, Web};
    use window_protocols::web::SOCKET;

    use super::*;
    use crate::log;

    /// The app's one connection, and the thread that has it.
    pub(super) struct Service {
        socket: PathBuf,
        asked: Mutex<Asked>,
        /// Wakes the thread; none where it could not start.
        bell: OnceLock<Option<PipeWriter>>,
        /// Whether the bell rang and the thread has not looked since.
        is_called: AtomicBool,
    }

    /// What the thread is to do.
    #[derive(Default)]
    struct Asked {
        jobs: Vec<Job>,
        person: Person,
        /// Whether the engine is still to hear of the person.
        is_new: bool,
    }

    enum Job {
        Open(Box<Source>, Arc<Ear>),
        Clear(Option<String>, Cleared),
    }

    pub(super) fn of_process() -> Arc<dyn Engine> {
        static SERVICE: LazyLock<Arc<Service>> = LazyLock::new(|| Arc::new(Service::to(socket())));
        Arc::new(Shared(Arc::clone(&SERVICE)))
    }

    pub(super) fn is_there() -> bool {
        socket().exists()
    }

    /// Where the engine is found that a program outside a sandbox runs for
    /// itself.
    #[cfg(any(test, feature = "shell"))]
    static OWN: OnceLock<PathBuf> = OnceLock::new();

    /// Has the pages of this program shown by the engine at `socket`. Only
    /// the first call counts, before the first page.
    #[cfg(any(test, feature = "shell"))]
    pub(crate) fn set_own(socket: PathBuf) {
        let _ = OWN.set(socket);
    }

    fn socket() -> &'static Path {
        #[cfg(any(test, feature = "shell"))]
        if let Some(own) = OWN.get() {
            return own;
        }
        Path::new(SOCKET)
    }

    /// The service as each page holds it.
    pub(super) struct Shared(pub(super) Arc<Service>);

    impl Engine for Shared {
        fn open(&self, source: Source, ear: Arc<Ear>) {
            self.0.ask(|asked| asked.jobs.push(Job::Open(Box::new(source), ear)));
        }

        fn set_person(&self, person: Person) {
            if self.0.lock().person != person {
                self.0.ask(|asked| (asked.person, asked.is_new) = (person, true));
            }
        }

        fn clear(&self, origin: Option<String>, done: Cleared) {
            self.0.ask(|asked| asked.jobs.push(Job::Clear(origin, done)));
        }
    }

    /// A page of the connection's.
    struct Way {
        page: Page,
        service: Arc<Service>,
    }

    impl Line for Way {
        fn ask(&self, ask: Ask) {
            if let Err(why) = self.page.ask(&ask) {
                log::debug(format_args!("a web page was not asked something: {why}"));
                return;
            }
            // The thread sends what the socket has no room for now.
            if matches!(self.page.flush(), Ok(false)) {
                self.service.ask(|_| ());
            }
        }
    }

    impl Service {
        pub(super) fn to(socket: &Path) -> Service {
            Service {
                socket: socket.to_owned(),
                asked: Mutex::default(),
                bell: OnceLock::new(),
                is_called: AtomicBool::new(false),
            }
        }

        fn lock(&self) -> MutexGuard<'_, Asked> {
            self.asked.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Has the thread look at what `ask` leaves for it.
        fn ask(self: &Arc<Service>, ask: impl FnOnce(&mut Asked)) {
            ask(&mut self.lock());
            let bell = self.bell.get_or_init(|| {
                let (heard, bell) = io::pipe().ok()?;
                let service = Arc::clone(self);
                let thread = thread::Builder::new().name("web pages".to_owned());
                thread.spawn(move || service.run(&heard)).ok()?;
                Some(bell)
            });
            match bell {
                Some(bell) if !self.is_called.swap(true, Ordering::AcqRel) => {
                    // The thread, which holds the other end, never ends.
                    let _ = (&*bell).write_all(&[1]);
                }
                Some(_) => {}
                None => mem::take(&mut self.lock().jobs).into_iter().for_each(Job::fail),
            }
        }

        fn run(self: &Arc<Service>, heard: &PipeReader) {
            let mut web: Option<Web> = None;
            loop {
                let (jobs, person, is_new) = {
                    let mut asked = self.lock();
                    let is_new = mem::take(&mut asked.is_new);
                    (mem::take(&mut asked.jobs), asked.person.clone(), is_new)
                };
                if web.is_none() && !jobs.is_empty() {
                    web = match self.connect(&person) {
                        Ok(web) => Some(web),
                        Err(why) => {
                            log::info(format_args!("the web engine is not there: {why}"));
                            jobs.into_iter().for_each(Job::fail);
                            continue;
                        }
                    };
                } else if let Some(web) = &web
                    && is_new
                {
                    tell(web, &person);
                }
                if let Some(web) = &web {
                    jobs.into_iter().for_each(|job| self.carry_out(web, job));
                }
                // Of a connection that is gone the reading tells.
                let is_full = matches!(web.as_ref().map(Web::flush), Some(Ok(false)));
                match self.wait(heard, web.as_ref(), is_full) {
                    Ok(false) => {}
                    Ok(true) => {
                        if web.as_ref().is_some_and(|web| web.read().is_err()) {
                            web = None;
                        }
                    }
                    Err(why) => {
                        log::info(format_args!("web pages can't be waited for: {why}"));
                        return;
                    }
                }
            }
        }

        fn connect(&self, person: &Person) -> io::Result<Web> {
            let web = Web::over(UnixStream::connect(&self.socket)?)?;
            tell(&web, person);
            Ok(web)
        }

        fn carry_out(self: &Arc<Service>, web: &Web, job: Job) {
            match job {
                Job::Open(source, ear) => match web.open(&source, Arc::<Ear>::clone(&ear)) {
                    Ok(page) => ear.opened(Box::new(Way { page, service: Arc::clone(self) })),
                    Err(why) => {
                        log::info(format_args!("a web page was not opened: {why}"));
                        ear.lost();
                    }
                },
                Job::Clear(origin, done) => {
                    // Should the engine end before it answers, the closure is
                    // dropped, and whoever waits for it hears that.
                    let cleared = Box::new(move || done(Ok(())));
                    if let Err(why) = web.clear(&origin.unwrap_or_default(), cleared) {
                        log::info(format_args!("the pages' store was not emptied: {why}"));
                    }
                }
            }
        }

        /// Waits for the app or the engine, and for room in the socket if it
        /// is `full`. Returns whether the engine told something.
        fn wait(&self, mut heard: &PipeReader, web: Option<&Web>, full: bool) -> io::Result<bool> {
            let events = if full { libc::POLLIN | libc::POLLOUT } else { libc::POLLIN };
            let mut fds = [
                PollFd::new(heard.as_fd(), libc::POLLIN),
                PollFd::optional(web.map(Web::poll_fd), events),
            ];
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(why) if why.kind() == io::ErrorKind::Interrupted => return Ok(false),
                Err(why) => return Err(why),
            }
            if fds[0].revents() != 0 {
                heard.read_exact(&mut [0])?;
                // Whoever asks from here on rings again, and what was asked
                // before is seen in the look that follows.
                self.is_called.store(false, Ordering::Release);
            }
            Ok(fds[1].revents() & !libc::POLLOUT != 0)
        }
    }

    impl Job {
        /// There is no engine to do it.
        fn fail(self) {
            match self {
                Job::Open(_, ear) => ear.lost(),
                Job::Clear(_, done) => done(Err(Text::message("dukui-web-no-engine"))),
            }
        }
    }

    fn tell(web: &Web, person: &Person) {
        let told = web
            .set_look(person.look, person.accent)
            .and_then(|()| web.set_place(&person.languages, &person.time_zone));
        if let Err(why) = told {
            log::debug(format_args!("the web engine was not told of the person: {why}"));
        }
    }
}
