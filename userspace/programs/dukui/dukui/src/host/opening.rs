// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a launch of the app opens (sections 7.1 and 7.7 of the design):
//! the windows of the app's start, and in the app that runs those of each
//! launch after it.
//!
//! Files go to `App::opens_files`, a window for each, and what is left to
//! `App::on_open`, as one command, to the window of its component that the
//! person used last or to its model. A launch with neither has a window:
//! a new one, or for an app of a single window that one. A launch that
//! says nothing of who asked for it opens its windows as a program that
//! starts does, with the keyboard, and leaves an open window that it is
//! for behind the one the person works in.

use std::any::TypeId;
use std::mem;

use dukui_platform::{Claim, Platform, PlatformError};

use super::AppHost;
use super::saving::Saving;
use super::windows::{Opening, or_logged};
use crate::command::AnyCommand;
use crate::component::Component;
use crate::ids::{Address, InstanceId};
use crate::launch::Request;
use crate::launch::single::Serving;
use crate::log;
use crate::notification::NotificationEvent;
use crate::opened::Opened as OpenedWith;
use crate::recording::batch::{Opened, OwnKind};
use crate::recording::kept::Own;
use crate::restore::Restorer;
use crate::window::{MakeRoot, Window, WindowId as PublicId, WindowSpec};
use crate::{Commands, FileRef, Origin, context, inspector};

/// A window the app made and has yet to open.
pub(crate) struct MadeWindow {
    /// The type of its root component, by which `.unique` keys are told
    /// apart.
    pub(super) component: TypeId,
    pub(super) make: MakeRoot,
    pub(super) spec: WindowSpec,
}

impl MadeWindow {
    pub(crate) fn of<C: Component>(window: Window<C>) -> MadeWindow {
        let (component, spec) = window.into_parts();
        let make: MakeRoot = Box::new(move |runtime| runtime.open_root(component));
        MadeWindow { component: TypeId::of::<C>(), make, spec }
    }
}

/// A kind of window the app describes in `main`, which it opens at a
/// command of its own.
pub(crate) struct OwnWindow {
    /// Makes a window of it.
    make: Box<dyn Fn() -> MadeWindow>,
    /// The type of its root component.
    component: TypeId,
}

impl OwnWindow {
    /// The kind of window `make` makes one of each time.
    pub(crate) fn new<C: Component>(make: impl Fn() -> Window<C> + 'static) -> OwnWindow {
        OwnWindow { make: Box::new(move || MadeWindow::of(make())), component: TypeId::of::<C>() }
    }

    /// A new window of the kind.
    pub(super) fn window(&self) -> MadeWindow {
        (self.make)()
    }
}

/// The windows an app describes in `main`.
pub(crate) struct OwnWindows {
    /// The kind the app opens with, which `app.new-window` opens more of.
    pub(crate) first: OwnWindow,
    /// Whether the app has one window of its first kind at most
    /// (`.single_window()`).
    pub(crate) single: bool,
    /// The Preferences window, for an app that has one, which is
    /// `.unique(())`.
    pub(crate) preferences: Option<OwnWindow>,
    /// The About window, which is `.unique(())`.
    pub(crate) about: OwnWindow,
    /// What the app does with the files and links it is opened with.
    pub(crate) opens: Opens,
    /// The components whose windows open again (`App::restores`).
    pub(crate) restorers: Vec<Restorer>,
}

impl OwnWindows {
    /// The kind `which` names, if the app has it.
    pub(super) fn of(&self, which: OwnKind) -> Option<&OwnWindow> {
        match which {
            OwnKind::First => Some(&self.first),
            OwnKind::Preferences => self.preferences.as_ref(),
            OwnKind::About => Some(&self.about),
        }
    }
}

/// What the app does with the files and links it is opened with, as
/// `main` describes it.
#[derive(Default)]
pub(crate) struct Opens {
    /// Makes the window of one file (`App::opens_files`).
    file: Option<Box<dyn Fn(FileRef) -> MadeWindow>>,
    /// Makes a command of the rest (`App::on_open`).
    command: Option<Box<MakeCommand>>,
    /// Makes a command of what became of a notification
    /// (`App::on_notification`).
    pub(super) notified: Option<Box<MakeNotified>>,
}

/// Makes the command that says what became of a notification, and gives the
/// type of its group.
type MakeNotified = dyn Fn(NotificationEvent) -> (TypeId, Box<dyn AnyCommand>);

/// Makes the command that says what the app was opened with, and gives the
/// type of its group.
type MakeCommand = dyn Fn(OpenedWith) -> (TypeId, Box<dyn AnyCommand>);

impl Opens {
    pub(crate) fn files_with<C: Component>(
        &mut self,
        open: impl Fn(FileRef) -> Window<C> + 'static,
    ) {
        self.file = Some(Box::new(move |file| MadeWindow::of(open(file))));
    }

    pub(crate) fn notified_with<G: Commands>(
        &mut self,
        make: impl Fn(NotificationEvent) -> G + 'static,
    ) {
        self.notified = Some(Box::new(move |event| (TypeId::of::<G>(), Box::new(make(event)))));
    }

    pub(crate) fn command_with<G: Commands>(&mut self, make: impl Fn(OpenedWith) -> G + 'static) {
        self.command = Some(Box::new(move |opened| (TypeId::of::<G>(), Box::new(make(opened)))));
    }
}

impl<P: Platform> AppHost<P> {
    /// Opens the windows the app's last run left to be opened again, and
    /// what the launch asks for in `request`; with neither, the app's
    /// first window, of the first kind of `own`, whose windows the app's
    /// own commands open from then on.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(crate) fn open_first(
        &mut self,
        own: OwnWindows,
        mut request: Request,
    ) -> Result<(), PlatformError> {
        let claim = request.claim();
        let files = own.opens.file.is_some() && !request.opened.files.is_empty();
        self.take_own(own);
        let sent = !request.opened.links.is_empty() || (!files && !request.opened.is_empty());
        // The window of what the launch opens comes in front of those that
        // open again. With no claim to give, a window can only be opened in
        // front, never brought there, so the windows open as they would.
        let given = files || (sent && claim.is_some());
        self.open_saved(if given { Some(&Claim::Nobody) } else { claim.as_ref() });
        self.open_files(&mut request, claim.as_ref());
        if self.windows.is_empty() {
            self.open_own(OwnKind::First, claim.clone())?;
        }
        if sent
            && let Some(window) = self.send_opened(request)
            && let Some(claim) = claim
        {
            self.bring_forward(window, claim);
        }
        if inspector::asked_for()
            && let Some(first) = self.windows.first()
        {
            self.inspect(first.public, false);
        }
        Ok(())
    }

    /// The app describes the windows `own` in `main`.
    pub(super) fn take_own(&mut self, mut own: OwnWindows) {
        self.saving = Saving::new(mem::take(&mut own.restorers));
        self.app.new_window = !own.single;
        self.app.preferences = own.preferences.is_some();
        self.own = Some(own);
    }

    /// Whether the app opens with windows of the component of type
    /// `component` and may have another, where `alone` says whether that
    /// would be its only one.
    pub(super) fn opens_afresh(&self, component: TypeId, alone: bool) -> bool {
        let own = self.own.as_ref();
        own.is_some_and(|own| own.first.component == component && (alone || !own.single))
    }

    /// Opens a new window of the component of type `component`, if the app
    /// opens with that kind and may have another, and returns its root.
    pub(super) fn open_afresh(
        &mut self,
        component: TypeId,
        claim: Option<Claim>,
    ) -> Option<InstanceId> {
        if !self.opens_afresh(component, self.windows.is_empty()) {
            return None;
        }
        let before = self.windows.len();
        or_logged(self.open_own(OwnKind::First, claim));
        self.windows.get(before).map(|window| window.root)
    }

    /// Opens a window of the kind `which` of those the app
    /// describes in `main`, or brings forward the open one of a kind there
    /// is one of, on behalf of whom `claim` says.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(super) fn open_own(
        &mut self,
        which: OwnKind,
        claim: Option<Claim>,
    ) -> Result<(), PlatformError> {
        let own = self.own.as_ref().and_then(|own| own.of(which));
        let Some(window) = own.map(OwnWindow::window) else { return Ok(()) };
        self.open_made(window, claim, Some(Opened::Own(which)))
    }

    /// Opens what the launches that came ask for. An app that quits, or
    /// that a sign-out is ending, leaves them unanswered: each waits, and
    /// is the app itself once this process has ended.
    pub(super) fn answer_launches(&mut self) {
        let runs = self.open_count() > 0 || self.is_quiet_start();
        if !runs || self.leaving.is_some() || self.is_closing() {
            return;
        }
        let launches = self.serving.as_ref().map_or_else(Vec::new, Serving::take);
        for mut launch in launches {
            let request = mem::take(&mut launch.request);
            // For a client it is enough that the app runs.
            if !request.quiet {
                if self.is_quiet_start() {
                    self.wake_quiet(request);
                } else {
                    self.open_request(request);
                }
            }
            launch.taken();
        }
    }

    /// Opens what `request`, of a launch while the app runs, asks for.
    pub(crate) fn open_request(&mut self, mut request: Request) {
        let claim = request.claim();
        let opened = self.open_files(&mut request, claim.as_ref());
        if !request.opened.is_empty()
            && let Some(window) = self.send_opened(request)
        {
            return self.bring_forward(window, claim.unwrap_or(Claim::Nobody));
        }
        if opened {
            return;
        }
        let single = self.own.as_ref().is_some_and(|own| own.single);
        match self.used_last().filter(|_| single) {
            Some(index) => {
                self.bring_forward(self.windows[index].public, claim.unwrap_or(Claim::Nobody));
            }
            None => or_logged(self.open_own(OwnKind::First, claim)),
        }
    }

    /// Opens a window for each file of `request`, which it takes, if the app
    /// opens them so, the last in front. A window for a file a client or a
    /// page sent begins with their mark. Returns whether it did.
    fn open_files(&mut self, request: &mut Request, claim: Option<&Claim>) -> bool {
        if self.own.as_ref().is_none_or(|own| own.opens.file.is_none()) {
            return false;
        }
        let files = mem::take(&mut request.opened.files);
        let last = files.len();
        for (index, file) in files.into_iter().enumerate() {
            let in_front = index + 1 == last;
            let claim = if in_front { claim.cloned() } else { Some(Claim::Nobody) };
            // One that no recording holds ends the playing there.
            let path = Own::keep(&file).unwrap_or_default();
            let opened = Opened::File { path, by: (&request.by).into() };
            if let Some(window) = self.window_of_file(file, &request.by) {
                or_logged(self.open_made(window, claim, Some(opened)));
            }
        }
        last > 0
    }

    /// The window the app opens for `file`, which `by` sent, if it opens
    /// one for each.
    pub(super) fn window_of_file(&self, file: FileRef, by: &Origin) -> Option<MadeWindow> {
        let open = self.own.as_ref()?.opens.file.as_ref()?;
        let MadeWindow { component, make, spec } = open(file);
        if by.is_person() {
            return Some(MadeWindow { component, make, spec });
        }
        let marks = self.app.runtime.opened_by(by.clone()).carried();
        let make: MakeRoot = Box::new(move |runtime| runtime.made_with(marks, make));
        Some(MadeWindow { component, make, spec })
    }

    /// Sends the files and links of `request` to the app, as the command
    /// `App::on_open` makes of them. Returns the window it went to, or for
    /// a model's command the one the person used last.
    fn send_opened(&mut self, request: Request) -> Option<PublicId> {
        let Some(make) = self.own.as_ref().and_then(|own| own.opens.command.as_ref()) else {
            log::info(format_args!(
                "the app was opened with files or links and does nothing with them: \
                 `App::opens_files` and `App::on_open` say what it does"
            ));
            return None;
        };
        let (group, command) = make(request.opened);
        self.send_made(group, command, request.by, "`App::on_open`")
    }

    /// Sends `command` of the group `group`, which `what` made, to who runs
    /// that group, opening the app's first window if none does. Returns the
    /// window it went to, or for a model's command the one the person used
    /// last.
    pub(super) fn send_made(
        &mut self,
        group: TypeId,
        command: Box<dyn AnyCommand>,
        by: Origin,
        what: &str,
    ) -> Option<PublicId> {
        let mut to = self.receiver(group);
        if to.is_none() {
            or_logged(self.open_own(OwnKind::First, Some(Claim::Nobody)));
            to = self.receiver(group);
        }
        let Some(to) = to else {
            log::bug(format_args!(
                "{what} makes a {}, which neither the app's first window nor a model of the app \
                 runs",
                command.group_name()
            ));
            return None;
        };
        self.app.runtime.send_opened(to, command, by);
        let window = match to {
            Address::Instance(root) => self.windows.iter().position(|window| window.root == root),
            Address::Model(_) => self.used_last(),
        };
        window.map(|index| self.windows[index].public)
    }

    /// Who runs the commands of `group`: the component of the open window
    /// the person used last of those that do, or a model of the app.
    fn receiver(&self, group: TypeId) -> Option<Address> {
        let window = self.app.runtime.window_running(group).map(Address::Instance);
        window.or_else(|| self.app.runtime.model_running(group))
    }

    /// Opens `window`, or brings forward the open one of its kind and key,
    /// on behalf of whom `claim` says. A recording has it as `opened`,
    /// if it is one of the app's own.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(super) fn open_made(
        &mut self,
        MadeWindow { component, make, spec }: MadeWindow,
        claim: Option<Claim>,
        opened: Option<Opened>,
    ) -> Result<(), PlatformError> {
        if let Some(open) =
            spec.unique.as_ref().and_then(|key| context::unique_window(component, key))
        {
            self.bring_forward(open, claim.unwrap_or(Claim::Nobody));
            return Ok(());
        }
        let public = PublicId::new();
        context::window_asked(public, component, spec.unique.clone());
        if let Some(opened) = opened {
            self.app.runtime.note_open(opened);
        }
        let root = make(&mut self.app.runtime);
        self.open_window(public, root, &spec, Opening { claim, ..Opening::default() })
    }
}
