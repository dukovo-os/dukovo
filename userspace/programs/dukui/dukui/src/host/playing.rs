// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's windows while a recording is played (section 24.4 of the
//! design). None is on the screen, laid out or drawn: each is its root
//! component and how it is to open, and those the recording leaves open
//! are opened as it ends. Thousands of commands play in the time of one
//! frame so.
//!
//! The runtime plays what its components and its models took in
//! (`runtime/playing.rs`), and here are the windows that open and close. A
//! window a command of the app's asked for waits, as it did then, for the
//! app host to come to it: the recording has a mark there.
//!
//! An app that takes the place of one that still runs plays first
//! ([`AppHost::play`]), and takes over once the other has ended
//! ([`AppHost::take_over`]): until then nothing of it shows or reaches a
//! file.

use std::collections::VecDeque;
use std::sync::Arc;

use dukui_platform::{Claim, Platform, PlatformError};

use super::AppHost;
use super::opening::{MadeWindow, OwnWindows};
use super::saving::Returning;
use super::windows::Opening;
use crate::context;
use crate::ids::InstanceId;
use crate::inspector::record::SystemValue;
use crate::opened::Opened as OpenedWith;
use crate::recording::batch::{Batch, Input, Opened, OwnKind};
use crate::recording::kept::Own as _;
use crate::recording::play::{GoesOn, Misfit, Played};
use crate::recording::{Left, Recording};
use crate::time::settings;
use crate::window::{WindowCall, WindowId as PublicId, WindowSpec};
use crate::{FileRef, Origin, i18n};

/// A window that is open in the recording.
struct Shown {
    public: PublicId,
    root: InstanceId,
    spec: WindowSpec,
    opening: Opening,
}

/// What the playing of a recording came to, for the app to go on from.
pub(crate) struct Rehearsed {
    windows: Playing,
    /// How far it went. Until the app takes over, no window is open.
    pub(crate) played: Played,
}

/// The windows of the app as far as the recording was played.
#[derive(Default)]
struct Playing {
    windows: Vec<Shown>,
    /// What the app asked of its windows and the app host has not come to.
    calls: Asked,
}

/// What an app asks of its windows, each with the root of the window that
/// asks, or none where a model does.
pub(super) type Asked = VecDeque<(Option<InstanceId>, WindowCall)>;

impl Playing {
    /// Closes the windows that closed themselves, up to the next one that
    /// is to open, which waits for its mark in the recording.
    fn close_asked<P: Platform>(&mut self, host: &mut AppHost<P>) {
        while let Some((from, call)) = self.calls.pop_front() {
            match call {
                WindowCall::Open { .. } => {
                    self.calls.push_front((from, call));
                    return;
                }
                WindowCall::Close(None) => self.close(host, from),
                WindowCall::Rekey(key) => {
                    if let Some(window) = self.windows.iter_mut().find(|had| Some(had.root) == from)
                    {
                        context::rekey_window(window.public, key.clone());
                        window.spec.unique = key;
                    }
                }
                // The recording has what the other window did then.
                WindowCall::Close(Some(_))
                | WindowCall::Focus { .. }
                | WindowCall::TakeKeyboard { .. }
                | WindowCall::Undo
                | WindowCall::Palette
                | WindowCall::Standard(_) => {}
            }
        }
    }

    fn close<P: Platform>(&mut self, host: &mut AppHost<P>, root: Option<InstanceId>) {
        let its = |window: &Shown| Some(window.root) == root;
        let Some(at) = self.windows.iter().position(its) else { return };
        let window = self.windows.remove(at);
        host.app.runtime.close_root(window.root);
        context::window_gone(window.public);
    }

    /// Makes the window `call` asks for, from the window of `from`.
    fn open_asked<P: Platform>(
        &mut self,
        host: &mut AppHost<P>,
        (from, call): (Option<InstanceId>, WindowCall),
    ) {
        let WindowCall::Open { id, make, spec, origin: _ } = call else { return };
        let root = make(&mut host.app.runtime);
        let owner = from.filter(|_| spec.owned);
        self.windows.push(Shown {
            public: id,
            root,
            spec: *spec,
            opening: Opening { owner, ..Opening::default() },
        });
    }

    fn made<P: Platform>(&mut self, host: &mut AppHost<P>, made: MadeWindow, opening: Opening) {
        let MadeWindow { component, make, spec } = made;
        let public = PublicId::new();
        context::window_asked(public, component, spec.unique.clone());
        let root = make(&mut host.app.runtime);
        self.windows.push(Shown { public, root, spec, opening });
    }

    /// Takes in `input`, from before a batch.
    fn take_in<P: Platform>(&mut self, host: &mut AppHost<P>, input: &Input) -> Result<(), Misfit> {
        match input {
            Input::Open(opened) => {
                let (made, opening) = host.window_as(opened)?;
                self.made(host, made, opening);
            }
            Input::OpenAsked => {
                let asked = self.calls.pop_front().ok_or(Misfit::NoWindow)?;
                self.open_asked(host, asked);
            }
            Input::Close(window) => {
                let root = host.app.runtime.root_of(*window)?;
                self.close(host, Some(root));
            }
            _ => host.app.runtime.play(input)?,
        }
        Ok(())
    }

    /// Plays `batch`, and what came before it. What does not fit the app
    /// ends the playing; what came before that is played.
    fn play<P: Platform>(
        &mut self,
        host: &mut AppHost<P>,
        batch: &Batch,
        line: &Arc<str>,
    ) -> Result<(), Misfit> {
        self.close_asked(host);
        for (at, input) in batch.before.iter().enumerate() {
            let Err(why) = self.take_in(host, input) else {
                self.close_asked(host);
                continue;
            };
            let before = batch.before[..at].to_vec();
            // Nothing is left of it that could not fit.
            let cut = Batch { before, rounds: Vec::new(), steps: 0, check: None, ..batch.clone() };
            let line = serde_json::to_string(&cut).unwrap_or_default().into();
            let _ = host.app.runtime.play_batch(&cut, &line);
            self.calls.extend(host.app.runtime.take_window_calls());
            return Err(why);
        }
        let played = host.app.runtime.play_batch(batch, line);
        self.calls.extend(host.app.runtime.take_window_calls());
        played
    }
}

impl<P: Platform> AppHost<P> {
    /// What entered the app so far, if that is kept, with what its windows
    /// show now.
    pub(crate) fn recording(&mut self) -> Option<Recording> {
        let mut left = Left::default();
        for window in self.windows.iter_mut().filter(|window| window.open) {
            if let Some(nth) = self.app.runtime.nth_window(window.root) {
                window.enter();
                left.windows.insert(nth, window.exact_place());
            }
        }
        self.app.runtime.recording(left)
    }

    /// Plays `recording` in the app, which has just started and whose
    /// runtime was told of it. `own` is the app's own windows, which open at
    /// its commands once it took over.
    pub(crate) fn play(&mut self, own: OwnWindows, recording: &Recording) -> Rehearsed {
        self.take_own(own);
        self.keep_files();
        self.app.runtime.hold_recorded();
        let mut playing = Playing::default();
        let mut misfit = None;
        for (batch, line) in recording.batches() {
            // One that runs nothing changes no more than what is shown. The
            // first opens the window, before any command.
            let runs = batch.steps > 0 && !playing.windows.is_empty();
            if runs && self.app.runtime.play_is_over() {
                break;
            }
            misfit = playing.play(self, &batch, line).err();
            if misfit.is_some() {
                break;
            }
        }
        if misfit.is_none() && recording.has_more() && !self.app.runtime.play_is_over() {
            misfit = Some(Misfit::NoRoom);
        }
        for window in &mut playing.windows {
            let nth = self.app.runtime.nth_window(window.root);
            if let Some(place) = nth.and_then(|nth| recording.left(nth)) {
                window.opening.returning = Some(match window.opening.returning.take() {
                    Some(returning) => returning.at(place.clone()),
                    None => Returning::to(place.clone()),
                });
            }
        }
        let differs = self.app.runtime.play_differs();
        let steps = self.app.runtime.steps_run();
        let played = Played { steps, of: recording.steps(), misfit, differs };
        Rehearsed { windows: playing, played }
    }

    /// The app goes on from what it `rehearsed`, as `goes_on` says: what was
    /// still open starts, and its windows show. Where the recording leaves
    /// none open, as one whose first window the app has no more, the app
    /// opens its first.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(crate) fn take_over(
        &mut self,
        rehearsed: Rehearsed,
        goes_on: GoesOn,
    ) -> Result<Played, PlatformError> {
        let is_whole = rehearsed.played.is_whole();
        let by_itself = matches!(goes_on, GoesOn::AsNext | GoesOn::Apart);
        if by_itself && !is_whole {
            self.keep_later_drafts(&rehearsed.windows);
        }
        self.app.runtime.end_play(goes_on, is_whole);
        if by_itself {
            self.hear_machine();
        }
        let claim = |in_front: bool| (!in_front).then_some(Claim::Nobody);
        let (played, calls) = self.open_rehearsed(rehearsed, claim)?;
        // What the app asked for last, and had no batch for any more.
        for (from, call) in calls {
            self.carry_out(from, call);
        }
        if self.open_count() == 0 {
            self.open_own(OwnKind::First, claim(true))?;
        }
        Ok(played)
    }

    /// A part of a recording was played: the drafts of the documents that
    /// `playing` shows may hold what the person wrote after it, and nothing
    /// goes over that.
    fn keep_later_drafts(&mut self, playing: &Playing) {
        let Some(desk) = context::desk() else { return };
        desk.part_was_played();
        for window in &playing.windows {
            self.app.runtime.with_component(window.root, |window| desk.set_draft_aside(window));
        }
    }

    /// The app reads the machine's clock, language, power and network again,
    /// and hears of their changes: a recording said what they were.
    fn hear_machine(&mut self) {
        settings::give(None);
        i18n::set_person(self.app.shared.translations.languages());
        self.power_is(self.app.machine.power);
        self.network_is(self.app.machine.network);
        self.app.runtime.system_changed(SystemValue::Look);
    }

    /// Opens the windows of what the app `rehearsed`, each on whose behalf
    /// `claim` says of the one used last and of the others. Returns what the
    /// app still asks of its windows.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(super) fn open_rehearsed(
        &mut self,
        rehearsed: Rehearsed,
        claim: impl Fn(bool) -> Option<Claim>,
    ) -> Result<(Played, Asked), PlatformError> {
        // They open in the order they did then, for one may belong to
        // another, with the one used last in front.
        let Playing { windows, calls } = rehearsed.windows;
        let used = self.app.runtime.used_last();
        let front = used.or_else(|| windows.last().map(|window| window.root));
        for Shown { public, root, spec, mut opening } in windows {
            opening.claim = claim(front == Some(root));
            self.open_window(public, root, &spec, opening)?;
        }
        Ok((rehearsed.played, calls))
    }

    /// The window that opened with what `opened` says, and how.
    fn window_as(&mut self, opened: &Opened) -> Result<(MadeWindow, Opening), Misfit> {
        let made = match opened {
            Opened::Own(which) => {
                let own = self.own.as_ref().and_then(|own| own.of(*which));
                own.ok_or(Misfit::NoWindow)?.window()
            }
            Opened::File { path, by } => {
                let file = FileRef::back(path).ok_or(Misfit::NoWindow)?;
                let by = by.origin().unwrap_or(Origin::App);
                self.window_of_file(file, &by).ok_or(Misfit::NoWindow)?
            }
            Opened::Link { link, by } => {
                let by = by.origin().unwrap_or(Origin::App);
                self.window_of_link(link, &by).ok_or(Misfit::NoWindow)?
            }
            Opened::Together { opened, by } => {
                let opened = OpenedWith::back(opened).ok_or(Misfit::NoWindow)?;
                let by = by.origin().unwrap_or(Origin::App);
                self.window_of_request(&opened, &by).ok_or(Misfit::NoWindow)?
            }
            Opened::Again { window, owner } => {
                let owner = match owner {
                    Some(owner) => Some(self.app.runtime.root_of(*owner)?),
                    None => None,
                };
                let saved = toml::from_str(window).map_err(|_| Misfit::NoWindow)?;
                let (made, returning) = self.window_again(saved).ok_or(Misfit::NoWindow)?;
                let returning = Some(returning);
                return Ok((made, Opening { owner, returning, ..Opening::default() }));
            }
        };
        Ok((made, Opening::default()))
    }
}
