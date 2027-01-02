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
//! What asks the person is a `PermissionService`. The system's puts the
//! question for the screen, for the mouse and keys, for Git's settings and for
//! Terminal to the window server (ADR 1270, `host/permissions.rs`), which shows
//! it for the person's own press alone. Nothing asks for the other kinds yet: `Notifications` reads
//! [`PermissionState::Granted`], the rest
//! [`PermissionState::NotAsked`], which a request is answered with. A test
//! has a service that asks for each. When no question shows, the app's log
//! has a line that says why.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::panic::Location;
use std::sync::Arc;

use dukui_platform::permissions::{Outcome, State};

use crate::capture::CaptureAsk;
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::ids::{Address, InstanceId};
use crate::runtime::Runtime;
use crate::system_event::SystemEvent;
use crate::terminal_pane::OpenAsk;
use crate::{Component, Cx, Model, ModelCx, Text, Url, log};

mod pages;

pub(crate) use pages::{help_address, page_of, unopened};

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
    /// To use the person's mouse and keys.
    InputControl,
    /// To read the person's name, email and signing key from Git's settings
    /// ([`git_settings`](crate::git_settings)).
    GitSettings,
    /// To show the system's Terminal in the app's window
    /// ([`Cx::open_terminal`]), which asks for it by itself.
    Terminal,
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
    /// To list every font the person installed. Nobody is asked for it yet,
    /// as a Dukovo has no way to install one.
    Fonts,
}

impl PermissionKind {
    /// Every kind.
    pub(crate) const ALL: [PermissionKind; 12] = [
        PermissionKind::Camera,
        PermissionKind::Microphone,
        PermissionKind::ScreenCapture,
        PermissionKind::InputControl,
        PermissionKind::GitSettings,
        PermissionKind::Terminal,
        PermissionKind::Location,
        PermissionKind::Contacts,
        PermissionKind::Calendar,
        PermissionKind::Notifications,
        PermissionKind::Background,
        PermissionKind::Fonts,
    ];

    /// Its name in an app's manifest.
    pub(crate) fn name(self) -> &'static str {
        match self {
            PermissionKind::Camera => "devices.camera",
            PermissionKind::Microphone => "devices.microphone",
            PermissionKind::ScreenCapture => "screen.capture",
            PermissionKind::InputControl => "input.control",
            PermissionKind::GitSettings => "git.settings",
            PermissionKind::Terminal => "terminal",
            PermissionKind::Location => "location",
            PermissionKind::Contacts => "contacts",
            PermissionKind::Calendar => "calendar",
            PermissionKind::Notifications => "notifications",
            PermissionKind::Background => "background",
            PermissionKind::Fonts => "fonts",
        }
    }

    /// The kind that a manifest names `name`.
    pub(crate) fn of_name(name: &str) -> Option<PermissionKind> {
        PermissionKind::ALL.into_iter().find(|kind| kind.name() == name)
    }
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
    /// The person cannot change it, as where the app's manifest does not
    /// name the permission. The app learns it only once it asks.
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

    /// To use the person's mouse and keys, for this run of the app at most.
    pub fn input_control() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::InputControl }
    }

    /// To read the person's name, email and signing key from Git's
    /// settings, which [`git_settings::read`](crate::git_settings::read)
    /// then gives.
    pub fn git_settings() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::GitSettings }
    }

    /// To show the system's Terminal in the app's window. An app that only
    /// opens one needs no request of its own: [`Cx::open_terminal`] asks.
    pub fn terminal() -> PermissionRequest {
        PermissionRequest { kind: PermissionKind::Terminal }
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

    /// To list every font the person installed
    /// ([`PermissionKind::Fonts`]).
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
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SettingsPage {
    /// What the app has been granted, at the app's own page.
    Permissions,
    /// The page that Settings lists by this name: `apps/documents`. An app
    /// that has the name from its own data, as Help has its pages', gives a
    /// `String`. A name that no page can have opens nothing.
    Named(Cow<'static, str>),
}

impl From<&'static str> for SettingsPage {
    fn from(name: &'static str) -> SettingsPage {
        SettingsPage::Named(Cow::Borrowed(name))
    }
}

impl From<String> for SettingsPage {
    fn from(name: String) -> SettingsPage {
        SettingsPage::Named(Cow::Owned(name))
    }
}

/// What knows the state of each permission and asks the person for one.
pub(crate) trait PermissionService {
    /// Where `kind` stands as the app starts.
    fn state(&self, kind: PermissionKind) -> PermissionState;

    /// Who asks the person for `kind`. The answer comes to
    /// [`Runtime::permission_answered`].
    fn asker(&self, kind: PermissionKind) -> Asker;
}

/// Who puts a question to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The window server, which the question is sent to.
    WindowServer,
    /// A test or a preview, which looks for the question itself.
    #[cfg(feature = "testing")]
    Test,
    /// Nobody asks for this kind.
    Nobody,
}

/// The system's.
pub(crate) struct SystemService;

impl PermissionService for SystemService {
    fn state(&self, kind: PermissionKind) -> PermissionState {
        match kind {
            // Until the notification center asks (section 20.7).
            PermissionKind::Notifications => PermissionState::Granted,
            _ => PermissionState::NotAsked,
        }
    }

    fn asker(&self, kind: PermissionKind) -> Asker {
        match kind {
            PermissionKind::ScreenCapture
            | PermissionKind::InputControl
            | PermissionKind::GitSettings
            | PermissionKind::Terminal => Asker::WindowServer,
            _ => Asker::Nobody,
        }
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
    /// The page of Help with this name: a topic of its own, or of the manual.
    Help(String),
    /// The system's tool with this name.
    Tool(String),
}

/// A request that waits for its answer: who gets it, and how to make it.
pub(crate) struct PermissionAsk {
    to: Address,
    chain: Arc<Chain>,
    kind: PermissionKind,
    reason: Text,
    /// Where the app asks, for what the app's author is told.
    place: &'static Location<'static>,
    then: Then,
}

/// What a request goes on with once the permission stands somewhere.
enum Then {
    /// The command that the app makes of the state.
    Command(Box<dyn FnOnce(PermissionState) -> Box<dyn AnyCommand>>),
    /// The capture that asked, of this window.
    Capture(InstanceId, Box<CaptureAsk>),
    /// The Terminal that was asked for, in this window.
    Terminal(InstanceId, Box<OpenAsk>),
}

/// What the runtime keeps of the permissions.
pub(crate) struct Permissions {
    service: Box<dyn PermissionService>,
    /// The requests, the first of them the one the person is asked.
    waiting: VecDeque<PermissionAsk>,
    /// Whether the first of them is still to be sent to the window server.
    unsent: bool,
    /// While a recording is played: a question is put to nobody, and waits
    /// for the answer it had then.
    held: bool,
    /// The Settings pages asked for, for a test.
    #[cfg(feature = "testing")]
    opened: Vec<SettingsPage>,
    /// Each question that was put to the person, for a test, and what they
    /// answer a kind of question with as it comes.
    #[cfg(feature = "testing")]
    put: Vec<(PermissionKind, Text)>,
    #[cfg(feature = "testing")]
    answers: BTreeMap<PermissionKind, PermissionState>,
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
            unsent: false,
            held: false,
            #[cfg(feature = "testing")]
            opened: Vec::new(),
            #[cfg(feature = "testing")]
            put: Vec::new(),
            #[cfg(feature = "testing")]
            answers: BTreeMap::new(),
        }
    }

    /// Whether questions are put to nobody from now on.
    pub(crate) fn hold_questions(&mut self, held: bool) {
        self.held = held;
    }

    /// Who asked for `kind` first of those that wait, and in which chain,
    /// which waits no more.
    pub(crate) fn take_waiting(&mut self, kind: PermissionKind) -> Option<(Address, Arc<Chain>)> {
        let asks = |ask: &PermissionAsk| ask.kind == kind && matches!(ask.then, Then::Command(_));
        let at = self.waiting.iter().position(asks)?;
        self.waiting.remove(at).map(|ask| (ask.to, ask.chain))
    }

    /// The question the person is asked: its kind and the app's reason.
    #[cfg(feature = "testing")]
    pub(crate) fn question(&self) -> Option<(PermissionKind, &Text)> {
        self.waiting.front().map(|ask| (ask.kind, &ask.reason))
    }

    /// Every question the person was asked, in order.
    #[cfg(feature = "testing")]
    pub(crate) fn questions(&self) -> &[(PermissionKind, Text)] {
        &self.put
    }

    /// The person answers each question for `kind` with `state` from now on.
    #[cfg(feature = "testing")]
    pub(crate) fn answer_with(&mut self, kind: PermissionKind, state: PermissionState) {
        self.answers.insert(kind, state);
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
                self.permissions.opened.push(page.clone());
                match pages::of_settings(&page) {
                    Some(address) => self.open_for_control(address),
                    None => log::bug(format_args!("Settings has no page {page:?}: none opens")),
                }
            }
            PermissionCall::Tool(name) => match pages::of_tool(&name) {
                Some(address) => self.open_for_control(address),
                None => log::bug(format_args!("no app opens a tool {name:?}: none opens")),
            },
            PermissionCall::Manual(page) => self.open_page(pages::of_manual(&page), &page),
            PermissionCall::Help(page) => self.open_page(help_address(&page), &page),
        }
    }

    /// Opens the page of Help at `address`, or says that there is none called
    /// `page`.
    fn open_page(&mut self, address: Option<Url>, page: &str) {
        match address {
            Some(address) => self.open_for_control(address),
            None => {
                if let Some(window) = self.last_used() {
                    self.show_note(window, pages::no_manual(page));
                }
            }
        }
    }

    /// Asks the person, or has `ask` wait while they are asked another. Only
    /// a chain that they began asks: the app's own work, as at its start or
    /// from a timer, follows no press.
    fn permission_asked(&mut self, ask: PermissionAsk) {
        if !ask.chain.origin().is_person() || self.is_from_outside(&ask.chain) {
            log::info(format_args!(
                "a permission ({:?}) is asked for only in answer to what the person does, and \
                 {} asks in the app's own work; it is answered with its present state",
                ask.kind, ask.place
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
        let state = current(ask.kind);
        match ask.then {
            Then::Command(make) => {
                let command = ask.chain.making(|| make(state));
                self.send_in(ask.to, command, ask.chain);
            }
            Then::Capture(window, capture) => self.capture_decided(window, *capture, state),
            Then::Terminal(window, ask) => self.terminal_decided(window, *ask, state),
        }
    }

    /// Goes on with `ask`, whose permission the person put at `state`: with
    /// the answer to it, if `answered`, which a recording keeps.
    fn go_on_with(&mut self, ask: PermissionAsk, state: PermissionState, answered: bool) {
        match ask.then {
            Then::Command(make) => {
                let command = ask.chain.making(|| make(state));
                if answered {
                    let asking = crate::runtime::Asking::Permission(ask.kind);
                    self.note_answer(asking, ask.to, &*command);
                }
                self.send_answer(ask.to, command, ask.chain);
            }
            Then::Capture(window, capture) => self.capture_decided(window, *capture, state),
            Then::Terminal(window, ask) => self.terminal_decided(window, *ask, state),
        }
    }

    /// Asks the person whether the app may capture, for `capture` of the
    /// window `window` and the app's `reason`.
    pub(crate) fn ask_to_capture(&mut self, window: InstanceId, capture: CaptureAsk, reason: Text) {
        let ask = PermissionAsk {
            to: capture.to,
            chain: Arc::clone(&capture.chain),
            kind: PermissionKind::ScreenCapture,
            reason,
            place: capture.place,
            then: Then::Capture(window, Box::new(capture)),
        };
        self.permission_asked(ask);
    }

    /// Asks the person whether the app may show a Terminal in its window
    /// `window`, for `open`. The system's own words say what one is; the app
    /// is quoted with the folder it opens in.
    pub(crate) fn ask_for_terminal(&mut self, window: InstanceId, open: OpenAsk) {
        let name = open.folder.place().file_name().map(|name| name.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| "/".to_owned());
        let ask = PermissionAsk {
            to: open.to,
            chain: Arc::clone(&open.chain),
            kind: PermissionKind::Terminal,
            reason: Text::message("dukui-terminal-ask").arg("folder", Text::data(&name)),
            place: open.place,
            then: Then::Terminal(window, Box::new(open)),
        };
        self.permission_asked(ask);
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
            if !settled {
                let asker = self.permissions.service.asker(kind);
                self.permissions.unsent = asker == Asker::WindowServer && !self.permissions.held;
                if self.permissions.held {
                    return;
                }
                if asker != Asker::Nobody {
                    #[cfg(feature = "testing")]
                    self.question_put();
                    return;
                }
            }
            let Some(ask) = self.permissions.waiting.pop_front() else { return };
            if settled {
                // The person answered it while it waited.
                self.go_on_with(ask, current(kind), false);
            } else {
                log::info(format_args!(
                    "nothing of this system asks for a permission ({kind:?}) yet; it is \
                     answered with its present state"
                ));
                self.answer_in_chain(ask);
            }
        }
    }

    /// The first question that waits was put to the person: a test reads it
    /// back, and may have said what they answer.
    #[cfg(feature = "testing")]
    fn question_put(&mut self) {
        let Some(ask) = self.permissions.waiting.front() else { return };
        let kind = ask.kind;
        self.permissions.put.push((kind, ask.reason.clone()));
        if let Some(state) = self.permissions.answers.get(&kind).copied() {
            self.permission_answered(state);
        }
    }

    /// The person, or whoever set their permissions, put `kind` at
    /// `state`: what read it is read again, who listens for it hears, and
    /// the requests that waited for it are answered.
    pub(crate) fn permission_changed(&mut self, kind: PermissionKind, state: PermissionState) {
        self.hold_permission(kind, state);
        if state != PermissionState::NotAsked {
            self.answer_waiting(kind, state);
        }
    }

    /// The person answered the question open with `state`, which may be
    /// [`PermissionState::NotAsked`] for one they put off. Returns false
    /// when no question is open.
    pub(crate) fn permission_answered(&mut self, state: PermissionState) -> bool {
        let Some(kind) = self.permissions.waiting.front().map(|ask| ask.kind) else {
            return false;
        };
        self.hold_permission(kind, state);
        self.answer_waiting(kind, state);
        true
    }

    /// The question that the window server is to put to the person, once.
    pub(crate) fn permission_to_ask(&mut self) -> Option<(PermissionKind, Text)> {
        let asked = self.permissions.waiting.front()?;
        std::mem::take(&mut self.permissions.unsent).then(|| (asked.kind, asked.reason.clone()))
    }

    /// The question open is not put to the person, or nobody will say what
    /// became of it, as when the window server ends. It is answered with the
    /// present state.
    pub(crate) fn permission_put_off(&mut self) {
        if let Some(kind) = self.permissions.waiting.front().map(|ask| ask.kind) {
            self.answer_waiting(kind, current(kind));
        }
    }

    /// The window server says that `kind` stands at `state`.
    pub(crate) fn permission_stands(&mut self, kind: PermissionKind, state: State) {
        let state = match state {
            State::Granted => PermissionState::Granted,
            State::GrantedOnce => PermissionState::GrantedOnce,
            State::Denied => PermissionState::Denied,
            State::NotAsked => PermissionState::NotAsked,
            // What the app learned as it asked stays so.
            State::Undeclared if current(kind) == PermissionState::Restricted => return,
            State::Undeclared => PermissionState::NotAsked,
        };
        self.permission_changed(kind, state);
    }

    /// The window server says that the question for `kind` came to
    /// `outcome`. One that a new state answered is no longer open.
    pub(crate) fn permission_came_to(&mut self, kind: PermissionKind, outcome: Outcome) {
        let Some(ask) = self.permissions.waiting.front().filter(|ask| ask.kind == kind) else {
            return;
        };
        let (name, place) = (kind.name(), ask.place);
        match outcome {
            // The state came before it.
            Outcome::Decided => {}
            Outcome::NotNow => log::info(format_args!(
                "the person was not asked for {name}, or did not answer: the window server asks \
                 only just after they pressed something in the app"
            )),
            Outcome::NoApp => log::info(format_args!(
                "the person was not asked for {name}: only the first process of an app that \
                 runs from its bundle may ask"
            )),
            Outcome::Undeclared => {
                self.permission_answered(PermissionState::Restricted);
                log::bug(format_args!(
                    "{place} asks for {name}, which the app's manifest does not name: put it in \
                     its `permissions`"
                ));
                return;
            }
        }
        self.answer_waiting(kind, current(kind));
    }

    fn hold_permission(&mut self, kind: PermissionKind, state: PermissionState) {
        #[cfg(feature = "testing")]
        if kind == PermissionKind::GitSettings {
            let may = matches!(state, PermissionState::Granted | PermissionState::GrantedOnce);
            self.git_double().allow(may);
        }
        if hold(kind, state) {
            self.system_changed(crate::inspector::record::SystemValue::Permission);
            self.tell_of_system(SystemEvent::Permission(kind));
        }
    }

    /// Answers every request for `kind` with `state`, the person's answer,
    /// and puts the next question.
    fn answer_waiting(&mut self, kind: PermissionKind, state: PermissionState) {
        let asked = self.permissions.waiting.front().is_some_and(|ask| ask.kind == kind);
        let (answered, kept): (VecDeque<_>, VecDeque<_>) =
            std::mem::take(&mut self.permissions.waiting)
                .into_iter()
                .partition(|ask| ask.kind == kind);
        self.permissions.waiting = kept;
        for ask in answered {
            self.go_on_with(ask, state, true);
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
            /// Only what the person does leads to a question: ask from the
            /// command of the button or key that needs the permission. In a
            /// chain that a client, a web page or the app itself began, as
            /// from a timer, nothing is asked, and `make` runs at once with
            /// the present state; a client whose call it was is told that
            /// only the person can be asked. The same comes of a question that the
            /// person did not answer, or that the system did not put to them
            /// now.
            ///
            /// The answer begins a new chain of the person's, so the command
            /// `make` builds names in its `uses` what it uses.
            ///
            /// # Panics
            ///
            /// In a debug build, once the system says that the app's manifest
            /// does not name the permission.
            #[track_caller]
            pub fn request_permission(
                &mut self,
                request: ReasonedRequest,
                make: impl FnOnce(PermissionState) -> T::Command + 'static,
            ) {
                let place = Location::caller();
                let ReasonedRequest { kind, reason } = request;
                let chain = &self.core.chain;
                let state = current(kind);
                #[cfg(feature = "testing")]
                self.core.permissions_asked.push(kind);
                let has = matches!(state, PermissionState::Granted | PermissionState::GrantedOnce);
                if chain.is_outside() && !has {
                    self.core.for_the_person("permission", "dukui-refused-permission");
                }
                let chain = &self.core.chain;
                if chain.is_outside() || state != PermissionState::NotAsked {
                    self.run_next(make(state));
                    return;
                }
                let (to, chain) = (self.core.me, Arc::clone(chain));
                let make = Box::new(move |state| Box::new(make(state)) as Box<dyn AnyCommand>);
                let then = Then::Command(make);
                let ask = PermissionAsk { to, chain, kind, reason, place, then };
                self.core.permission_calls.push(PermissionCall::Request(ask));
            }

            /// Opens Settings at `page`, once the batch is done:
            /// [`SettingsPage::Permissions`], where the person changes their
            /// mind about what they refused, or a page by the name that
            /// Settings lists it by, `"date-and-time"`.
            ///
            /// It opens as a link does, by the system, so an app in a bundle
            /// may ask for it as well. In a client's or a page's chain
            /// nothing opens, and the client is told so.
            pub fn open_settings(&mut self, page: impl Into<SettingsPage>) {
                if self.core.chain.is_outside() {
                    self.core.for_the_person("settings", "dukui-refused-open-settings");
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
                    self.core.for_the_person("manual", "dukui-refused-open-manual");
                } else {
                    self.core.permission_calls.push(PermissionCall::Manual(page.into()));
                }
            }

            /// Opens Help at `page`, once the batch is done: a topic by its
            /// name, as `"backups"`, or a page of the manual, as
            /// [`Window::help`](crate::Window::help) takes them for F1. It
            /// opens as [`open_manual`](Self::open_manual) does.
            pub fn open_help(&mut self, page: impl Into<String>) {
                if self.core.chain.is_outside() {
                    self.core.for_the_person("manual", "dukui-refused-open-manual");
                } else {
                    self.core.permission_calls.push(PermissionCall::Help(page.into()));
                }
            }

            /// Opens one of the system's tools by its launcher's name, once
            /// the batch is done: `"monitor"`, System monitor. It opens as
            /// [`open_settings`](Self::open_settings) does, and starts with
            /// nothing said to it. Those that an app may open only show
            /// something: launchers(5) lists them.
            pub fn open_tool(&mut self, name: impl Into<String>) {
                if self.core.chain.is_outside() {
                    self.core.for_the_person("tool", "dukui-refused-open-tool");
                } else {
                    self.core.permission_calls.push(PermissionCall::Tool(name.into()));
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
    InputControl,
    GitSettings,
    Location,
    Contacts,
    Calendar,
    Notifications,
    Background,
    Fonts
});
