// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The service AI clients use the app through, in the app host's turn
//! (section 43.4 of the design, ADR 1045).
//!
//! [`Service`] holds the connection ([`Link`]) and the open calls
//! ([`Calls`]). A turn takes what the service said before its first batch,
//! gives the calls their part of that batch, and once the frames are
//! handed over says how the calls ended, which windows there are, and
//! what else the runtime has for the service. A change is told before the
//! end of the call that made it: the marks it left are known when its
//! client goes on.
//!
//! The app never looks for the service itself. When it holds work that
//! only the person's yes lets go on and has no connection, it asks the
//! window server for the service, and refuses that work when nobody came
//! in [`COMES_WITHIN`].
//!
//! An app that was started for a client is here too, as long as it has no
//! window ([`Quiet`]): it runs its models for the calls, opens its first
//! window when the person launches it or a call is for what only a window
//! has, and ends with the connection.

#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

use dukui_actions_protocol::{Answer, Ask, End, FromApp, VERSION, Window};
use dukui_platform::shell::OpenFile;
use dukui_platform::{Claim, Platform};

use super::windows::{nanos, or_logged};
use super::{AppHost, OwnWindows, WindowHost};
use crate::Text;
use crate::actions::calls::{Calls, Desk, Frames, Front, Showing};
#[cfg(any(test, feature = "testing"))]
use crate::actions::link::Far;
use crate::actions::link::{Link, Over};
use crate::actions::windows::Windows;
use crate::context;
use crate::launch::Request;
use crate::launch::single::Serving;
use crate::log;
use crate::window::WindowId as PublicId;

/// How long the service may take to come once it was asked for. The window
/// server passes on no more than one request of a connection in that time.
const COMES_WITHIN: Duration = Duration::from_secs(10);

/// How long an app that was started for a client waits for the service,
/// which connects as soon as the app listens.
const QUIET_WITHIN: Duration = Duration::from_mins(1);

/// What the app host keeps of the service.
#[derive(Default)]
pub(super) struct Service {
    /// Whether the app answers clients at all.
    on: bool,
    link: Option<Link>,
    calls: Calls,
    windows: Windows,
    /// Since when, on the frames' clock, work waits for a service that is
    /// not there.
    lacks: Option<u64>,
    /// How many of the app's batches had run a command as the calls had
    /// their part of one last.
    batches: u64,
    /// The app was started for a client and has no window yet.
    quiet: Option<Quiet>,
}

/// An app that was started for a client.
struct Quiet {
    /// The windows it opens once the person launches it.
    own: OwnWindows,
    /// When, on the frames' clock, it has waited long enough for the
    /// service to come.
    until: u64,
    /// Whether the service came.
    met: bool,
}

/// How far a window's frames are, for what waits for one.
#[derive(Debug, Default)]
pub(super) struct Shown {
    /// Whether something waits for them: the render thread then says of
    /// each that it is on its way to the screen.
    follows: bool,
    /// The last frame handed over that it says so of, by its serial.
    handed: u64,
    /// The last one it said so of.
    pub(super) drawn: u64,
}

impl Shown {
    /// The frame `serial` is handed over. Returns whether the render thread
    /// is to say when it is drawn.
    pub(super) fn handed(&mut self, serial: u64) -> bool {
        if self.follows {
            self.handed = serial;
        }
        self.follows
    }
}

impl WindowHost {
    /// How far the window's frames are.
    fn frames(&self) -> Frames {
        let Shown { handed, drawn, .. } = self.shown;
        let awaited = if self.wants_frame() {
            Some(self.layering.frame() + 1)
        } else {
            (handed > drawn && !self.state.suspended).then_some(handed)
        };
        Frames { root: self.root, awaited, drawn }
    }
}

impl<P: Platform> AppHost<P> {
    /// Serves the launches after this one and AI clients from now on, with
    /// `serving`, which brings both. Without it nothing can reach the app,
    /// and what needs the person's yes on a client's behalf is refused.
    pub(crate) fn serve(&mut self, serving: Option<Serving>) {
        if let Some(serving) = &serving {
            serving.wake_with(self.app.event_loop.waker());
        }
        self.serving = serving;
        self.service.on = true;
        // The app runs for a person, also one that is built with the
        // `testing` feature.
        #[cfg(any(test, feature = "testing"))]
        self.app.runtime.ask_the_person();
    }

    /// Has a test play the service, over the connection it gets back.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn play_service(&mut self) -> Far {
        let (link, far) = Far::pair(self.app.event_loop.waker(), VERSION);
        self.greet(link);
        far
    }

    /// Takes what the service said since the last turn, and the service
    /// itself when it came.
    pub(super) fn hear_service(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "radix"))]
        if let Some(stream) = self.serving.as_ref().and_then(Serving::take_service) {
            self.meet(stream);
        }
        let Some(link) = &self.service.link else { return };
        // Read first: nothing comes after the end.
        let over = link.over();
        let heard = link.take();
        if let Some(version) = link.version() {
            self.app.runtime.service_speaks(version);
        }
        for message in heard {
            self.service.calls.hear(&mut self.app.runtime, message);
        }
        if let Some(over) = over {
            if let Over::Fault(why) = over {
                log::system(format_args!(
                    "the connection to the service for AI clients ended: {why}"
                ));
            }
            self.part();
        }
        if self.is_quiet_start()
            && !self.is_closing()
            && self.service.calls.needs_window(&mut self.app.runtime)
        {
            // As the start of an app that does not run opens it for such a
            // call. The window server has it open behind the one in front.
            self.wake_quiet(Request::default());
        }
    }

    /// The service came with the connection `stream`.
    #[cfg(any(target_os = "linux", target_os = "radix"))]
    fn meet(&mut self, stream: UnixStream) {
        match Link::open(stream, self.app.event_loop.waker()) {
            Ok(link) => self.greet(link),
            Err(error) => log::system(format_args!(
                "the service for AI clients came and cannot be answered: {error}"
            )),
        }
    }

    /// The window server handed the desktop the connection that the service
    /// calls it over (ADR 1271): again when either of the two starts anew.
    pub(super) fn meet_handed(&mut self, connection: OpenFile) {
        #[cfg(any(target_os = "linux", target_os = "radix"))]
        self.meet(UnixStream::from(connection));
        #[cfg(not(any(target_os = "linux", target_os = "radix")))]
        drop(connection);
    }

    /// Speaks with the service over `link` from now on, in place of one
    /// that was there.
    pub(super) fn greet(&mut self, link: Link) {
        self.part();
        self.service.on = true;
        self.service.link = Some(link);
        self.service.lacks = None;
        if let Some(quiet) = &mut self.service.quiet {
            quiet.met = true;
        }
        let windows = self.showing().iter().map(told).collect();
        let windows = self.service.windows.greeted(windows);
        let marks = self.app.runtime.marks_for_hello();
        self.say(FromApp::Hello { version: VERSION, windows, documents: Vec::new(), marks });
    }

    /// The connection is over, if there is one: its calls are given up.
    fn part(&mut self) {
        if self.service.link.take().is_some() {
            self.service.calls.gone(&mut self.app.runtime);
            self.app.runtime.service_gone(true);
        }
    }

    /// Tells the service `message` in the version it speaks, or what fits of
    /// it.
    pub(super) fn say(&mut self, message: FromApp) {
        let mut message = Some(message.in_version(self.app.runtime.version_spoken()));
        while let (Some(link), Some(said)) = (&self.service.link, message.take()) {
            if let Err(fault) = link.send(&said) {
                log::system(format_args!("a message to the service for AI clients: {fault}"));
                match &said {
                    FromApp::Ready { call, .. } => self.service.calls.forget(*call),
                    FromApp::Ask(Ask { ask, .. }) => {
                        // Nobody else answers it.
                        let why = "The app says more of this than a card can show.".to_owned();
                        self.app.runtime.card_answered(*ask, Answer::No { why });
                    }
                    _ => {}
                }
                message = shortened(said);
            }
        }
    }

    /// Runs the turn's first batch, in which the clients' calls have their
    /// part after what the person did.
    pub(super) fn run_first_batch(&mut self) {
        if self.service.link.is_none() {
            return self.run_batch();
        }
        let windows = self.showing();
        let in_front = |window: &&WindowHost| window.open && context::is_active(window.public);
        let front = self.windows.iter().find(in_front);
        let translations = Rc::clone(&self.app.shared.translations);
        let desk = Desk {
            clock: self.app.clock,
            windows: &windows,
            front: front.map(|window| Front { root: window.root, person: window.person }),
            away: self.is_closing() || self.leaving.is_some(),
            words: &|text: &Text| translations.format(text),
        };
        let calls = &mut self.service.calls;
        if self.app.runtime.run_batch_with(|runtime, ran| calls.turn(runtime, &desk, ran)) {
            self.app.batch_ran_something();
        }
        self.service.batches = self.app.batches;
        self.batch_ran();
    }

    /// The windows clients may reach, the one used last first: those that
    /// are not private, nor DukUI's own.
    fn showing(&mut self) -> Vec<Showing> {
        let windows = &self.windows;
        let is_open = |id| windows.iter().any(|window| window.open && window.public == id);
        self.service.windows.keep(is_open);
        let mut showing = Vec::new();
        for index in self.by_use().into_iter().rev() {
            let window = &self.windows[index];
            if window.hints.private || self.app.inspector == Some(window.root) {
                continue;
            }
            // One the window server has yet to hear of has no surface.
            let Some(surface) = self.app.platform.surface(window.id) else { continue };
            showing.push(Showing {
                number: self.service.windows.number(window.public),
                surface,
                root: window.root,
                view: window.view.clone(),
                focus: window.tree.focus().map_or_else(Vec::new, <[usize]>::to_vec),
            });
        }
        showing
    }

    /// Has the windows' frames followed while a call may wait for one, or
    /// the app's first is waited for, before they are handed over.
    pub(super) fn follow_frames(&mut self) {
        let follows = self.service.calls.follow_frames() || self.first.is_some();
        for window in &mut self.windows {
            window.shown.follows = follows;
        }
    }

    /// Tells the service what the turn, which ends at `now`, came to.
    pub(super) fn answer_service(&mut self, now: u64) {
        if !self.service.on {
            return;
        }
        if self.service.link.is_some() {
            if self.app.batches != self.service.batches {
                self.service.calls.ran_something();
            }
            let open = self.windows.iter().filter(|window| window.open);
            let frames: Vec<Frames> = open.map(WindowHost::frames).collect();
            self.service.calls.look(&mut self.app.runtime, now, &frames);
            let windows = self.showing().iter().map(told).collect();
            // A call names a window the service knows of, and its client
            // goes on once its marks are known.
            let mut says: Vec<FromApp> = self.service.windows.tell(windows).into_iter().collect();
            says.append(&mut self.app.runtime.take_for_service());
            says.append(&mut self.service.calls.take_says());
            for message in says {
                self.say(message);
            }
        }
        self.seek_service(now);
    }

    /// Asks for the service while work waits that only it brings on, and
    /// gives that up at `now` when it did not come.
    fn seek_service(&mut self, now: u64) {
        if self.service.link.is_some() || !self.app.runtime.needs_service() {
            self.service.lacks = None;
            return;
        }
        let came_not = match self.service.lacks {
            _ if self.serving.is_none() => true,
            None => {
                self.app.platform.wants_service();
                self.service.lacks = Some(now);
                false
            }
            Some(since) => now >= since.saturating_add(nanos(COMES_WITHIN)),
        };
        if came_not {
            self.service.lacks = None;
            self.app.runtime.service_gone(false);
        }
    }

    /// When, on the frames' clock, the service's part of a turn is due with
    /// no event to bring one.
    pub(crate) fn service_due(&self) -> Option<u64> {
        let calls = self.service.link.as_ref().and_then(|_| self.service.calls.due());
        let comes = self.service.lacks.map(|since| since.saturating_add(nanos(COMES_WITHIN)));
        let quiet = self.service.quiet.as_ref().filter(|quiet| !quiet.met);
        [calls, comes, quiet.map(|quiet| quiet.until)].into_iter().flatten().min()
    }

    /// Lets the connection go as the app ends, once what was said is
    /// written.
    pub(super) fn let_service_go(&mut self) {
        if let Some(link) = self.service.link.take() {
            link.finish();
        }
    }

    /// Starts the app for a client: it opens no window, and has those of
    /// `own` for when the person launches it or a call needs one.
    pub(crate) fn open_quietly(&mut self, own: OwnWindows) {
        let marks = self.saved_marks();
        self.app.runtime.keep_saved_marks(marks);
        let until = (self.app.clock)().saturating_add(nanos(QUIET_WITHIN));
        self.service.quiet = Some(Quiet { own, until, met: false });
    }

    /// Whether the app runs for clients alone, with no window.
    pub(super) fn is_quiet_start(&self) -> bool {
        self.service.quiet.is_some()
    }

    /// Opens what `request` asks for, the first of an app that was started
    /// for a client: the windows of any start. Gives those of its files and
    /// links.
    pub(super) fn wake_quiet(&mut self, request: Request) -> Vec<PublicId> {
        let mut opened = Vec::new();
        self.end_quiet(|host, own| {
            or_logged(host.open_first(own, request).map(|windows| opened = windows));
        });
        opened
    }

    /// Has the windows that the app's last run left open again, as a model of
    /// an app that was started for a client is about to open one: the app is
    /// the person's from then on, and has no need of its first window.
    pub(super) fn wake_quiet_for_window(&mut self) {
        self.end_quiet(|host, own| {
            host.take_own(own);
            host.open_saved(Some(&Claim::Nobody));
        });
    }

    fn end_quiet(&mut self, open: impl FnOnce(&mut Self, OwnWindows)) {
        if let Some(Quiet { own, .. }) = self.service.quiet.take() {
            let ended = self.app.runtime.let_saved_marks_go();
            open(self, own);
            self.app.runtime.end_marks(&ended);
        }
    }

    /// Ends the quiet start at `now` once nobody needs the app any more:
    /// the connection is over, none came, or the session ends. With no
    /// window it then leaves, after its last writes.
    pub(super) fn turn_quiet(&mut self, now: u64) {
        let Some(Quiet { until, met, .. }) = &self.service.quiet else { return };
        let is_over = if *met { self.service.link.is_none() } else { now >= *until };
        if is_over || self.is_closing() {
            self.service.quiet = None;
        }
    }
}

/// `showing` as the service is told of it.
fn told(showing: &Showing) -> Window {
    Window { number: showing.number, surface: showing.surface }
}

/// What is said in place of `message`, which is longer than the service
/// takes, or none for one whose place nothing takes.
fn shortened(message: FromApp) -> Option<FromApp> {
    match message {
        FromApp::Ended { call, end, touched } if !touched.is_empty() => {
            Some(FromApp::Ended { call, end, touched: Vec::new() })
        }
        FromApp::Ended { call, end: End::Value { .. } | End::Failed { .. }, .. } => {
            let why = "The answer is too long.".to_owned();
            Some(FromApp::Ended { call, end: End::Failed { why }, touched: Vec::new() })
        }
        FromApp::Ended { call, .. } | FromApp::Ready { call, .. } => {
            let why = "What the app says of this is too long.".to_owned();
            Some(FromApp::Ended { call, end: End::Refused { why }, touched: Vec::new() })
        }
        FromApp::Completed { ask, .. } => {
            Some(FromApp::Completed { ask, values: Vec::new(), more: true })
        }
        FromApp::Prompted { ask, .. } => {
            let why = "The prompt is too long.".to_owned();
            Some(FromApp::Prompted { ask, messages: Err(why) })
        }
        _ => None,
    }
}
