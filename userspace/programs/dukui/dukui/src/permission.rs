// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The things a person grants an app one by one, such as the camera
//! (section 20.4 of the design): their state, which
//! [`system::permission`](crate::system::permission) reads,
//! [`Cx::request_permission`](crate::Cx::request_permission), and the pages
//! of Settings and of the manual that `cx.open_settings` and
//! `cx.open_manual` open (`pages.rs`).
//!
//! The question is the system's to ask, so an app cannot fake one. A
//! request carries the app's reason, which the system shows under its own
//! words, so that the person can judge why the app asks. No request of a
//! chain begun by a client or a web page asks: it is answered with the
//! present state at once.
//!
//! What asks the person is a `PermissionService`. No service of the system
//! asks yet, so [`NoService`] stands in: `Notifications` reads
//! [`PermissionState::Granted`] and every other kind
//! [`PermissionState::NotAsked`], which a request is answered with, with a
//! line in the app's log. A test has a service that does ask. When a
//! request is not answered, look for that line.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::ids::Address;
use crate::runtime::Runtime;
#[cfg(feature = "testing")]
use crate::system_event::SystemEvent;
use crate::{Component, Cx, Model, ModelCx, Text, log};

mod pages;

pub(crate) use pages::unopened;

/// How many requests wait behind the one the person is asked, far past any
/// app's: one past it is answered with the present state.
const MOST_WAITING: usize = 64;

/// A thing the person grants an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PermissionKind {
    /// To see through the camera.
    Camera,
    /// To hear through the microphone.
    Microphone,
    /// To capture what the screen shows.
    ScreenCapture,
    /// To know where the machine is.
    Location,
    /// To read the person's contacts.
    Contacts,
    /// To read the person's calendar.
    Calendar,
    /// To show notifications.
    Notifications,
    /// To keep running with no window open.
    Background,
    /// To list every font the person installed.
    Fonts,
}

impl PermissionKind {
    /// Every kind.
    pub(crate) const ALL: [PermissionKind; 9] = [
        PermissionKind::Camera,
        PermissionKind::Microphone,
        PermissionKind::ScreenCapture,
        PermissionKind::Location,
        PermissionKind::Contacts,
        PermissionKind::Calendar,
        PermissionKind::Notifications,
        PermissionKind::Background,
        PermissionKind::Fonts,
    ];
}

/// Where a permission stands. A `match` on it ends with an arm for the
/// states added later, which asks: the system knows what to do with a
/// state the app was not built to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PermissionState {
    /// The person has not been asked.
    #[default]
    NotAsked,
    /// The app may.
    Granted,
    /// The app may until it quits.
    GrantedOnce,
    /// The person refused, and changes their mind in Settings.
    Denied,
    /// The person cannot change it, which the app learns only once it asks.
    Restricted,
}

/// A permission an app is about to ask for, which
/// [`PermissionRequest::reason`] makes a request that can be asked.
///
/// ```
/// use dukui::prelude::*;
/// # #[derive(Clone, Debug, PartialEq)]
/// # struct Answered(PermissionState);
/// # impl Commands for Answered {
/// #     fn id(&self) -> &'static str { "" }
/// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new() }
/// # }
/// # fn start(cx: &mut Cx<Scanner>) {
/// let why = Text::verbatim("Scanner reads the code in front of the camera.");
/// cx.request_permission(PermissionRequest::camera().reason(why), Answered);
/// # }
/// # struct Scanner;
/// # impl Component for Scanner {
/// #     type Command = Answered;
/// #     fn view(&self) -> Element<Answered> { Element::empty() }
/// #     fn run(&mut self, _: Answered, _: &mut Cx<Scanner>) {}
/// # }
/// ```
///
/// Without a reason it cannot be asked:
///
/// ```compile_fail,E0308
/// use dukui::prelude::*;
/// # #[derive(Clone, Debug, PartialEq)]
/// # struct Answered(PermissionState);
/// # impl Commands for Answered {
/// #     fn id(&self) -> &'static str { "" }
/// #     fn attributes(&self) -> dukui::Attributes { dukui::Attributes::new() }
/// # }
/// # fn start(cx: &mut Cx<Scanner>) {
/// cx.request_permission(PermissionRequest::camera(), Answered);
/// # }
/// # struct Scanner;
/// # impl Component for Scanner {
/// #     type Command = Answered;
/// #     fn view(&self) -> Element<Answered> { Element::empty() }
/// #     fn run(&mut self, _: Answered, _: &mut Cx<Scanner>) {}
/// # }
/// ```
#[derive(Clone, Copy, Debug)]
#[must_use = "a request is asked once it has a reason"]
pub struct PermissionRequest {
    kind: PermissionKind,
}

impl PermissionRequest {
    /// To see through the camera.
    pub fn camera() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Camera }
    }

    /// To hear through the microphone.
    pub fn microphone() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Microphone }
    }

    /// To capture what the screen shows.
    pub fn screen_capture() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::ScreenCapture }
    }

    /// To know where the machine is.
    pub fn location() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Location }
    }

    /// To read the person's contacts.
    pub fn contacts() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Contacts }
    }

    /// To read the person's calendar.
    pub fn calendar() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Calendar }
    }

    /// To show notifications.
    pub fn notifications() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Notifications }
    }

    /// To keep running with no window open.
    pub fn background() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Background }
    }

    /// To list every font the person installed.
    pub fn fonts() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Fonts }
    }

    /// The request with the app's own sentence on why it asks, such as
    /// `t!("scanner-camera-reason")` for "Scanner reads the code in front
    /// of the camera.".
    pub fn reason(self, reason: impl Into<Text>) -> ReasonedRequest {
        ReasonedRequest { kind: self.kind, reason: reason.into() }
    }
}

/// A request that says why, which `cx.request_permission` asks.
#[derive(Clone, Debug)]
#[must_use = "`cx.request_permission` asks it"]
pub struct ReasonedRequest {
    kind: PermissionKind,
    reason: Text,
}

/// A page of Settings that an app can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SettingsPage {
    /// What the app has been granted, at the app's own page.
    Permissions,
    /// The page that Settings lists by this name: `apps/documents`.
    Named(&'static str),
}

impl From<&'static str> for SettingsPage {
    fn from(name: &'static str) -> SettingsPage {
        SettingsPage::Named(name)
    }
}

/// What knows the state of each permission and asks the person for one.
pub(crate) trait PermissionService {
    /// Where `kind` stands as the app starts.
    fn state(&self, kind: PermissionKind) -> PermissionState;

    /// Asks the person for `kind`, showing the app's `reason`, and says
    /// whether it did. The answer comes to
    /// [`Runtime::permission_answered`].
    fn ask(&mut self, kind: PermissionKind, reason: &Text) -> bool;
}

/// The system with no service that asks.
pub(crate) struct NoService;

impl PermissionService for NoService {
    fn state(&self, kind: PermissionKind) -> PermissionState {
        match kind {
            // Until the notification center asks (section 20.7).
            PermissionKind::Notifications => PermissionState::Granted,
            _ => PermissionState::NotAsked,
        }
    }

    fn ask(&mut self, _kind: PermissionKind, _reason: &Text) -> bool {
        false
    }
}

thread_local! {
    /// Where each permission stands, for the views and commands of this
    /// thread: the UI thread.
    static STATES: RefCell<BTreeMap<PermissionKind, PermissionState>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// Where the permission `kind` stands, without asking. A view that reads
/// it is built again when it changes.
#[must_use]
pub fn current(kind: PermissionKind) -> PermissionState {
    STATES.with_borrow(|states| states.get(&kind).copied().unwrap_or_default())
}

/// Records that `kind` stands at `state`, and says whether that is news.
pub(crate) fn hold(kind: PermissionKind, state: PermissionState) -> bool {
    STATES.with_borrow_mut(|states| states.insert(kind, state)) != Some(state)
}

/// What a command asked of the permissions and of Settings.
pub(crate) enum PermissionCall {
    Request(PermissionAsk),
    Settings(SettingsPage),
    /// The page of the manual with this name.
    Manual(String),
}

/// A request that waits for its answer: who gets it, and how to make it.
pub(crate) struct PermissionAsk {
    to: Address,
    chain: Arc<Chain>,
    kind: PermissionKind,
    reason: Text,
    make: Box<dyn FnOnce(PermissionState) -> Box<dyn AnyCommand>>,
}

/// What the runtime keeps of the permissions.
pub(crate) struct Permissions {
    service: Box<dyn PermissionService>,
    /// The requests, the first of them the one the person is asked.
    waiting: VecDeque<PermissionAsk>,
    /// While a recording is played: a question is put to nobody, and waits
    /// for the answer it had then.
    held: bool,
    /// The Settings pages asked for, for a test.
    #[cfg(feature = "testing")]
    opened: Vec<SettingsPage>,
}

impl Permissions {
    pub(crate) fn new(service: Box<dyn PermissionService>) -> Permissions {
        STATES.with_borrow_mut(BTreeMap::clear);
        for kind in PermissionKind::ALL {
            hold(kind, service.state(kind));
        }
        Permissions {
            service,
            waiting: VecDeque::new(),
            held: false,
            #[cfg(feature = "testing")]
            opened: Vec::new(),
        }
    }

    /// Whether questions are put to nobody from now on.
    pub(crate) fn hold_questions(&mut self, held: bool) {
        self.held = held;
    }

    /// Who asked for `kind` first of those that wait, and in which chain,
    /// which waits no more.
    pub(crate) fn take_waiting(&mut self, kind: PermissionKind) -> Option<(Address, Arc<Chain>)> {
        let at = self.waiting.iter().position(|ask| ask.kind == kind)?;
        self.waiting.remove(at).map(|ask| (ask.to, ask.chain))
    }

    /// The question the person is asked: its kind and the app's reason.
    #[cfg(feature = "testing")]
    pub(crate) fn question(&self) -> Option<(PermissionKind, &Text)> {
        self.waiting.front().map(|ask| (ask.kind, &ask.reason))
    }

    /// The Settings pages asked for, in order.
    #[cfg(feature = "testing")]
    pub(crate) fn opened(&self) -> &[SettingsPage] {
        &self.opened
    }
}

impl Runtime {
    /// Carries out what a command asked of the permissions and Settings.
    pub(crate) fn permission_call(&mut self, call: PermissionCall) {
        match call {
            PermissionCall::Request(ask) => self.permission_asked(ask),
            PermissionCall::Settings(page) => {
                #[cfg(feature = "testing")]
                self.permissions.opened.push(page);
                match pages::of_settings(page) {
                    Some(address) => self.open_for_control(address),
                    None => log::bug(format_args!("Settings has no page {page:?}: none opens")),
                }
            }
            PermissionCall::Manual(page) => match pages::of_manual(&page) {
                Some(address) => self.open_for_control(address),
                None => {
                    if let Some(window) = self.last_used() {
                        self.show_note(window, pages::no_manual(&page));
                    }
                }
            },
        }
    }

    /// Asks the person, or has `ask` wait while they are asked another.
    /// Only the runtime knows the marks its chain met, so a chain of the
    /// app's own that read a client's or a page's change is refused here.
    fn permission_asked(&mut self, ask: PermissionAsk) {
        if self.is_from_outside(&ask.chain) {
            log::info(format_args!(
                "a permission ({:?}) is not asked for in a chain of the app's own that met a \
                 mark of a client or a page; it is answered with its present state",
                ask.kind
            ));
            self.answer_in_chain(ask);
            return;
        }
        if self.permissions.waiting.len() > MOST_WAITING {
            log::info(format_args!(
                "a permission ({:?}) is not asked for: {MOST_WAITING} requests wait already",
                ask.kind
            ));
            self.answer_in_chain(ask);
            return;
        }
        self.permissions.waiting.push_back(ask);
        if self.permissions.waiting.len() == 1 {
            self.ask_next();
        }
    }

    /// Answers `ask`, which asked the person nothing, with the present
    /// state, in its own chain, which keeps what it met.
    fn answer_in_chain(&mut self, ask: PermissionAsk) {
        let command = ask.chain.making(|| (ask.make)(current(ask.kind)));
        self.send_in(ask.to, command, ask.chain);
    }

    /// Puts the question of the first request that waits, once the app has
    /// played a recording.
    pub(crate) fn ask_first(&mut self) {
        self.ask_next();
    }

    /// Puts the question of the first request that still needs one.
    fn ask_next(&mut self) {
        while let Some(ask) = self.permissions.waiting.front() {
            let (kind, settled) = (ask.kind, current(ask.kind) != PermissionState::NotAsked);
            if !settled
                && (self.permissions.held || self.permissions.service.ask(kind, &ask.reason))
            {
                return;
            }
            let Some(ask) = self.permissions.waiting.pop_front() else { return };
            if settled {
                // The person answered it while it waited.
                let command = ask.chain.making(|| (ask.make)(current(kind)));
                self.send_answer(ask.to, command, ask.chain);
            } else {
                log::info(format_args!(
                    "nothing of this system asks for a permission ({kind:?}) yet; it is \
                     answered with its present state"
                ));
                self.answer_in_chain(ask);
            }
        }
    }

    /// The person, or whoever set their permissions, put `kind` at
    /// `state`: what read it is read again, who listens for it hears, and
    /// the requests that waited for it are answered.
    #[cfg(feature = "testing")]
    pub(crate) fn permission_changed(&mut self, kind: PermissionKind, state: PermissionState) {
        self.hold_permission(kind, state);
        if state != PermissionState::NotAsked {
            self.answer_waiting(kind, state);
        }
    }

    /// The person answered the question open with `state`, which may be
    /// [`PermissionState::NotAsked`] for one they put off. Returns false
    /// when no question is open.
    #[cfg(feature = "testing")]
    pub(crate) fn permission_answered(&mut self, state: PermissionState) -> bool {
        let Some(kind) = self.permissions.waiting.front().map(|ask| ask.kind) else {
            return false;
        };
        self.hold_permission(kind, state);
        self.answer_waiting(kind, state);
        true
    }

    #[cfg(feature = "testing")]
    fn hold_permission(&mut self, kind: PermissionKind, state: PermissionState) {
        if hold(kind, state) {
            self.system_changed(crate::inspector::record::SystemValue::Permission);
            self.tell_of_system(SystemEvent::Permission(kind));
        }
    }

    /// Answers every request for `kind` with `state`, the person's answer,
    /// and puts the next question.
    #[cfg(feature = "testing")]
    fn answer_waiting(&mut self, kind: PermissionKind, state: PermissionState) {
        let asked = self.permissions.waiting.front().is_some_and(|ask| ask.kind == kind);
        let (answered, kept): (VecDeque<_>, VecDeque<_>) =
            std::mem::take(&mut self.permissions.waiting)
                .into_iter()
                .partition(|ask| ask.kind == kind);
        self.permissions.waiting = kept;
        for ask in answered {
            let command = ask.chain.making(|| (ask.make)(state));
            self.note_answer(crate::runtime::Asking::Permission(kind), ask.to, &*command);
            self.send_answer(ask.to, command, ask.chain);
        }
        // The question of another kind that is open stays the open one.
        if asked {
            self.ask_next();
        }
    }
}

/// The calls a component's `cx` and a model's `cx` share.
macro_rules! permission_calls {
    ($owner:ident, $bound:path) => {
        impl<T: $bound> $owner<T> {
            /// Asks the person for a permission, once the batch is done,
            /// and sends the command `make` builds from its state after
            /// their answer. The person is asked only while it is
            /// [`PermissionState::NotAsked`]; otherwise `make` runs at once
            /// with the present state, so an app cannot nag. Questions are
            /// asked one at a time.
            ///
            /// In a chain begun by a client or a web page nothing is asked,
            /// and `make` runs at once with the present state.
            ///
            /// The answer to a request of the person's own chain begins a
            /// new chain of theirs, so the command `make` builds names in
            /// its `uses` what it uses. The answer to any other goes on in
            /// the chain that asked, which keeps the marks it met.
            pub fn request_permission(
                &mut self,
                request: ReasonedRequest,
                make: impl FnOnce(PermissionState) -> T::Command + 'static,
            ) {
                let ReasonedRequest { kind, reason } = request;
                let chain = &self.core.chain;
                let state = current(kind);
                #[cfg(feature = "testing")]
                self.core.permissions_asked.push(kind);
                if chain.is_outside() {
                    log::info(format_args!(
                        "a permission ({kind:?}) is not asked for in a chain begun by {:?}; it \
                         is answered with its present state",
                        chain.origin()
                    ));
                    if state == PermissionState::NotAsked {
                        chain.note_unopened("permission");
                    }
                }
                if chain.is_outside() || state != PermissionState::NotAsked {
                    self.run_next(make(state));
                    return;
                }
                let (to, chain) = (self.core.me, Arc::clone(chain));
                let make = Box::new(move |state| Box::new(make(state)) as Box<dyn AnyCommand>);
                let ask = PermissionAsk { to, chain, kind, reason, make };
                self.core.permission_calls.push(PermissionCall::Request(ask));
            }

            /// Opens Settings at `page`, once the batch is done:
            /// [`SettingsPage::Permissions`], where the person changes their
            /// mind about what they refused, or a page by the name that
            /// Settings lists it by, `"apps/documents"`.
            ///
            /// It opens as a link does, by the system, so an app in a bundle
            /// may ask for it as well. In a client's or a page's chain
            /// nothing opens.
            pub fn open_settings(&mut self, page: impl Into<SettingsPage>) {
                if self.core.chain.is_outside() {
                    self.core.chain.note_unopened("settings");
                } else {
                    self.core.permission_calls.push(PermissionCall::Settings(page.into()));
                }
            }

            /// Opens the page `page` of the manual, once the batch is done.
            /// It is named as the manual names it, with its section:
            /// `"service.toml(5)"`. It opens as
            /// [`open_settings`](Self::open_settings) does. The name may be
            /// what the person typed: one that no page can have opens
            /// nothing, and the window says so.
            pub fn open_manual(&mut self, page: impl Into<String>) {
                if self.core.chain.is_outside() {
                    self.core.chain.note_unopened("manual");
                } else {
                    self.core.permission_calls.push(PermissionCall::Manual(page.into()));
                }
            }
        }
    };
}

permission_calls!(Cx, Component);
permission_calls!(ModelCx, Model);

crate::recording::kept::own_variants!(PermissionState {
    NotAsked,
    Granted,
    GrantedOnce,
    Denied,
    Restricted
});

crate::recording::kept::own_variants!(PermissionKind {
    Camera,
    Microphone,
    ScreenCapture,
    Location,
    Contacts,
    Calendar,
    Notifications,
    Background,
    Fonts
});
