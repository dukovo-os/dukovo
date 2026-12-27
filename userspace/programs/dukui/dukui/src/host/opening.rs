// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a launch of the app opens (sections 7.1 and 7.7 of the design):
//! the windows of the app's start, and in the app that runs those of each
//! launch after it.
//!
//! A launch that `App::opens_together` has a window for opens that alone.
//! Otherwise files go to `App::opens_files` and links to
//! `App::opens_links`, a window for each, and what is left to
//! `App::on_open`, as one command, to the window of its component that the
//! person used last or to its model. A launch with neither has a window: a
//! new one, or for an app of a single window that one. A launch that says
//! nothing of who asked for it opens its windows as a program that starts
//! does, with the keyboard, and leaves an open window that it is for behind
//! the one the person works in.

use std::any::{TypeId, type_name};
use std::mem;

use dukui_platform::{Claim, Platform, PlatformError};

use super::saving::Saving;
use super::windows::{Opening, or_logged};
use super::{AppHost, WindowHost};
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
use crate::{Commands, FileRef, Origin, Url, context, inspector};

/// A window the app made and has yet to open.
pub(crate) struct MadeWindow {
    /// The type of its root component, by which `.unique` keys are told
    /// apart.
    pub(crate) component: TypeId,
    pub(crate) make: MakeRoot,
    pub(crate) spec: WindowSpec,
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
    /// The name of that type.
    pub(super) component_name: &'static str,
}

impl OwnWindow {
    /// The kind of window `make` makes one of each time.
    pub(crate) fn new<C: Component>(make: impl Fn() -> Window<C> + 'static) -> OwnWindow {
        OwnWindow {
            make: Box::new(move || MadeWindow::of(make())),
            component: TypeId::of::<C>(),
            component_name: type_name::<C>(),
        }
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
    /// Whether the app is to go on now with no window open
    /// (`App::stays_while`).
    pub(crate) stays: Option<Box<dyn Fn() -> bool>>,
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
    /// Makes one window of all of a request, if that has one
    /// (`App::opens_together`).
    together: Option<Box<MakeOfRequest>>,
    /// Makes the window of one file (`App::opens_files`).
    file: Option<Box<MakeOfFile>>,
    /// Whether `--line N` names a line of the files
    /// (`App::opens_files_at`).
    pub(crate) takes_line: bool,
    /// Each makes the window of one link, if it has one
    /// (`App::opens_links`).
    links: Vec<Box<MakeOfLink>>,
    /// Makes a command of the rest, of the group of this type
    /// (`App::on_open`).
    command: Option<(TypeId, Box<MakeCommand>)>,
    /// Makes a command of what became of a notification
    /// (`App::on_notification`).
    pub(super) notified: Option<Box<MakeNotified>>,
}

/// Makes the command that says what became of a notification, and gives the
/// type of its group.
type MakeNotified = dyn Fn(NotificationEvent) -> (TypeId, Box<dyn AnyCommand>);

/// Makes the window of a file, which is to show the line with this number.
type MakeOfFile = dyn Fn(FileRef, Option<u32>) -> MadeWindow;

/// Makes the one window of a request, if it has one.
type MakeOfRequest = dyn Fn(&OpenedWith) -> Option<MadeWindow>;

/// Makes the window of a link, if it has one.
type MakeOfLink = dyn Fn(&Url) -> Option<MadeWindow>;

/// Makes the command that says what the app was opened with.
type MakeCommand = dyn Fn(OpenedWith) -> Box<dyn AnyCommand>;

impl Opens {
    pub(crate) fn together_with<C: Component>(
        &mut self,
        open: impl Fn(&OpenedWith) -> Option<Window<C>> + 'static,
    ) {
        self.together = Some(Box::new(move |opened| open(opened).map(MadeWindow::of)));
    }

    pub(crate) fn files_with<C: Component>(
        &mut self,
        open: impl Fn(FileRef, Option<u32>) -> Window<C> + 'static,
    ) {
        self.file = Some(Box::new(move |file, line| MadeWindow::of(open(file, line))));
    }

    pub(crate) fn links_with<C: Component>(
        &mut self,
        open: impl Fn(&Url) -> Option<Window<C>> + 'static,
    ) {
        self.links.push(Box::new(move |link| open(link).map(MadeWindow::of)));
    }

    /// The windows that files and links of `request` have, which it takes,
    /// each with what a recording has of it.
    fn windows_of(&self, request: &mut Request) -> Vec<(MadeWindow, Opened)> {
        let Request { opened, by, line, .. } = request;
        let by = &*by;
        if let Some(window) = self.window_of_request(opened) {
            // One that no recording holds ends the playing there.
            let kept = Own::keep(&mem::take(opened)).unwrap_or_default();
            return vec![(window, Opened::Together { opened: kept, by: by.into() })];
        }
        let mut windows = Vec::new();
        if let Some(open) = &self.file {
            for file in mem::take(&mut opened.files) {
                let path = Own::keep(&file).unwrap_or_default();
                windows.push((open(file, *line), Opened::File { path, by: by.into() }));
            }
        }
        opened.links.retain(|link| {
            let Some(window) = self.window_of_link(link) else { return true };
            windows.push((window, Opened::Link { link: link.clone(), by: by.into() }));
            false
        });
        windows
    }

    fn window_of_request(&self, opened: &OpenedWith) -> Option<MadeWindow> {
        self.together.as_ref().filter(|_| !opened.is_empty())?(opened)
    }

    fn window_of_link(&self, link: &Url) -> Option<MadeWindow> {
        self.links.iter().find_map(|open| open(link))
    }

    pub(crate) fn notified_with<G: Commands>(
        &mut self,
        make: impl Fn(NotificationEvent) -> G + 'static,
    ) {
        self.notified = Some(Box::new(move |event| (TypeId::of::<G>(), Box::new(make(event)))));
    }

    pub(crate) fn command_with<G: Commands>(&mut self, make: impl Fn(OpenedWith) -> G + 'static) {
        self.command = Some((TypeId::of::<G>(), Box::new(move |opened| Box::new(make(opened)))));
    }
}

impl<P: Platform> AppHost<P> {
    /// Opens the windows the app's last run left to be opened again, and
    /// what the launch asks for in `request`; with neither, the app's
    /// first window, of the first kind of `own`, whose windows the app's
    /// own commands open from then on. Gives the windows of the launch's
    /// files and links.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(crate) fn open_first(
        &mut self,
        own: OwnWindows,
        mut request: Request,
    ) -> Result<Vec<PublicId>, PlatformError> {
        let claim = request.claim();
        let windows = own.opens.windows_of(&mut request);
        self.take_own(own);
        let sent = !request.opened.is_empty();
        // The window of what the launch opens comes in front of those that
        // open again. With no claim to give, a window can only be opened in
        // front, never brought there, so the windows open as they would.
        let given = !windows.is_empty() || (sent && claim.is_some());
        self.open_saved(if given { Some(&Claim::Nobody) } else { claim.as_ref() });
        let opened = self.open_each(windows, &request.by, claim.as_ref());
        self.goes_to_line(&opened, request.line, &request.by);
        if self.windows.is_empty() {
            self.open_own(OwnKind::First, claim.clone())?;
            request.opened.has_new_window = true;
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
        Ok(opened)
    }

    /// The app describes the windows `own` in `main`.
    pub(super) fn take_own(&mut self, mut own: OwnWindows) {
        self.saving = Saving::new(mem::take(&mut own.restorers));
        // New makes the next window of an app with documents.
        self.app.new_window = !own.single && context::desk().is_none();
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
        self.open_made(window, Opening::by(claim), Some(Opened::Own(which))).map(drop)
    }

    /// Opens what the launches that came ask for. An app that quits, or
    /// that a sign-out is ending, leaves them unanswered: each waits, and
    /// is the app itself once this process has ended.
    pub(super) fn answer_launches(&mut self) {
        self.let_waiting_go();
        let runs = self.open_count() > 0 || self.goes_on_unseen();
        if !runs || self.leaving.is_some() || self.is_closing() {
            return;
        }
        let launches = self.serving.as_ref().map_or_else(Vec::new, Serving::take);
        for mut launch in launches {
            let request = mem::take(&mut launch.request);
            let (quiet, waits) = (request.quiet, request.waits);
            // For a client it is enough that the app runs.
            let windows = if quiet {
                Vec::new()
            } else if self.is_quiet_start() {
                self.wake_quiet(request)
            } else {
                self.open_request(request)
            };
            if waits {
                self.waiting.push((windows, launch.taken_and_waits()));
            } else {
                launch.taken();
            }
        }
    }

    /// Lets each launch end whose windows are closed.
    fn let_waiting_go(&mut self) {
        let open = &self.windows;
        let is_open = |id: &PublicId| open.iter().any(|window| window.public == *id);
        self.waiting.retain(|(windows, _)| windows.iter().any(is_open));
    }

    /// Has the window that shows a new document with nothing in it show the
    /// first file of `request` in its place, if there is one, and returns
    /// that window.
    fn fill_blank(&mut self, request: &mut Request) -> Option<PublicId> {
        let desk = context::desk()?;
        let file = request.opened.files.first()?.clone();
        let (window, root, command) = self.by_use().into_iter().rev().find_map(|index| {
            let WindowHost { public, root, open: true, .. } = self.windows[index] else {
                return None;
            };
            let goes = self.app.runtime.with_component(root, |shown| desk.go_to(shown, &file));
            Some((public, root, goes.flatten()?))
        })?;
        request.opened.files.remove(0);
        let by = request.by.clone();
        self.app.runtime.send_opened(Address::Instance(root), command, by);
        Some(window)
    }

    /// Opens what `request`, of a launch while the app runs, asks for.
    /// Gives the windows of its files and links.
    pub(crate) fn open_request(&mut self, mut request: Request) -> Vec<PublicId> {
        let claim = request.claim();
        let filled = self.fill_blank(&mut request);
        let own = self.own.as_ref();
        let windows = own.map_or_default(|own| own.opens.windows_of(&mut request));
        let opened = self.open_each(windows, &request.by, claim.as_ref());
        self.goes_to_line(filled.as_slice(), request.line, &request.by);
        self.goes_to_line(&opened, request.line, &request.by);
        if !request.opened.is_empty()
            && let Some(window) = self.send_opened(request)
        {
            self.bring_forward(window, claim.unwrap_or(Claim::Nobody));
            return opened;
        }
        if !opened.is_empty() {
            return opened;
        }
        if let Some(window) = filled {
            self.bring_forward(window, claim.unwrap_or(Claim::Nobody));
            return vec![window];
        }
        let single = self.own.as_ref().is_some_and(|own| own.single);
        match self.used_last().filter(|_| single) {
            Some(index) => {
                self.bring_forward(self.windows[index].public, claim.unwrap_or(Claim::Nobody));
            }
            None => or_logged(self.open_own(OwnKind::First, claim)),
        }
        opened
    }

    /// Has the documents in `windows` show the line `line`, if `by` led to
    /// one. Windows that the app itself makes for files are given theirs.
    fn goes_to_line(&mut self, windows: &[PublicId], line: Option<u32>, by: &Origin) {
        let Some((line, desk)) = line.zip(context::desk()) else { return };
        for window in windows {
            let open = self.windows.iter().find(|open| open.public == *window);
            let Some(root) = open.map(|open| open.root) else { continue };
            let command = self.app.runtime.with_component(root, |shown| desk.to_line(shown, line));
            if let Some(command) = command.flatten() {
                self.app.runtime.send_opened(Address::Instance(root), command, by.clone());
            }
        }
    }

    /// Opens `windows`, of files and links that `by` sent, the last in front.
    /// Gives those that are open.
    fn open_each(
        &mut self,
        windows: Vec<(MadeWindow, Opened)>,
        by: &Origin,
        claim: Option<&Claim>,
    ) -> Vec<PublicId> {
        let last = windows.len();
        let mut open = Vec::new();
        for (index, (window, opened)) in windows.into_iter().enumerate() {
            let in_front = index + 1 == last;
            let claim = if in_front { claim.cloned() } else { Some(Claim::Nobody) };
            let window = self.sent_by(window, by);
            let made = self.open_made(window, Opening::by(claim), Some(opened));
            or_logged(made.map(|window| open.push(window)));
        }
        open
    }

    /// The one window the app opens for all of `opened`, which `by` sent, if
    /// it has one.
    pub(super) fn window_of_request(&self, opened: &OpenedWith, by: &Origin) -> Option<MadeWindow> {
        let window = self.own.as_ref()?.opens.window_of_request(opened)?;
        Some(self.sent_by(window, by))
    }

    /// The window the app opens for `file`, which `by` sent, if it opens
    /// one for each.
    pub(super) fn window_of_file(&self, file: FileRef, by: &Origin) -> Option<MadeWindow> {
        let open = self.own.as_ref()?.opens.file.as_ref()?;
        Some(self.sent_by(open(file, None), by))
    }

    /// The window the app opens for `link`, which `by` sent, if it has one.
    pub(super) fn window_of_link(&self, link: &Url, by: &Origin) -> Option<MadeWindow> {
        let window = self.own.as_ref()?.opens.window_of_link(link)?;
        Some(self.sent_by(window, by))
    }

    /// `window`, which begins with the mark of `by` where a client or a page
    /// asked for it.
    fn sent_by(&self, window: MadeWindow, by: &Origin) -> MadeWindow {
        if by.is_person() {
            return window;
        }
        let MadeWindow { component, make, spec } = window;
        let marks = self.app.runtime.opened_by(by.clone()).carried();
        let make: MakeRoot = Box::new(move |runtime| runtime.made_with(marks, make));
        MadeWindow { component, make, spec }
    }

    /// Sends the files and links of `request` to the app, as the command
    /// `App::on_open` makes of them. Returns the window it went to, or for
    /// a model's command the one the person used last.
    fn send_opened(&mut self, mut request: Request) -> Option<PublicId> {
        let own = self.own.as_ref();
        let Some((group, make)) = own.and_then(|own| own.opens.command.as_ref()) else {
            log::info(format_args!(
                "the app was opened with files or links and does nothing with them: \
                 `App::opens_files`, `App::opens_links` and `App::on_open` say what it does"
            ));
            return None;
        };
        let group = *group;
        // The first window opens where nobody runs it yet.
        request.opened.has_new_window |= self.receiver(group).is_none();
        let command = make(request.opened);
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
        let window = match self.app.runtime.window_of(to) {
            Some(root) => self.windows.iter().position(|window| window.root == root),
            None => self.used_last(),
        };
        window.map(|index| self.windows[index].public)
    }

    /// Who runs the commands of `group`: the component of the open window
    /// the person used last of those that do, or a model of the app.
    fn receiver(&self, group: TypeId) -> Option<Address> {
        let window = self.app.runtime.runner_in_use(group).map(Address::Instance);
        window.or_else(|| self.app.runtime.model_running(group))
    }

    /// Opens `window`, or brings forward the open one of its kind and key,
    /// on behalf of whom `claim` says. A recording has it as `opened`,
    /// if it is one of the app's own. Gives the window.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(super) fn open_made(
        &mut self,
        MadeWindow { component, make, spec }: MadeWindow,
        opening: Opening,
        opened: Option<Opened>,
    ) -> Result<PublicId, PlatformError> {
        if let Some(open) =
            spec.unique.as_ref().and_then(|key| context::unique_window(component, key))
        {
            self.bring_forward(open, opening.claim.unwrap_or(Claim::Nobody));
            return Ok(open);
        }
        let public = PublicId::new();
        context::window_asked(public, component, spec.unique.clone());
        if let Some(opened) = opened {
            self.app.runtime.note_open(opened);
        }
        let root = make(&mut self.app.runtime);
        self.open_window(public, root, &spec, opening).map(|()| public)
    }
}
