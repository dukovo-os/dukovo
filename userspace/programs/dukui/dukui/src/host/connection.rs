// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server's end, and the app's windows on the next one
//! (section 25.4 of the design).
//!
//! windowd is started again when it crashes or is updated, and the app
//! goes on meanwhile: its components, tasks and state stay as they are.
//! What belonged to the connection alone goes with it
//! ([`WindowHost::let_go`]): the popups, a drag under way, the keys and
//! buttons held. The app then tries to connect at once, and again after
//! each of [`TRIES`]. On the new connection each window opens under the
//! lasting name it had, by which windowd shows it where it was, draws its
//! whole content and tells its whole accessibility tree once a reader
//! asks ([`WindowHost::open_again`]). An app that finds no window server
//! for [`GIVE_UP`] saves its windows, as at a sign-out, and ends.
//!
//! When a window does not come back, the app's log says when the
//! connection ended, when there was another, and which window could not
//! open.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui_platform::{
    Claim, DragEnd, Modifiers, Platform, PlatformError, PointerEvent, PointerKind, Role, Source,
    Spots, TabPlace, WindowId, WindowOptions,
};

use super::clock::ClockHeard;
use super::plan::Planner;
use super::taskbar;
use super::windows::{nanos, render_with};
use super::{AppHost, Common, WindowHost};
use crate::context;
use crate::log;
use crate::render::Layering;
use crate::system::{self, Feature};
use crate::time::settings::reread_zone;

/// How long the app waits before each try to connect, the last of them
/// before every further one.
const TRIES: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(5),
];

/// How long the app goes on with no window server. The desktop does not: it
/// is the next one's to start.
const GIVE_UP: Duration = Duration::from_mins(1);

/// The time with no window server, on the frames' clock.
pub(super) struct Away {
    /// When the connection ended.
    since: u64,
    /// How many tries failed.
    failed: usize,
    /// When to try next: none while a try waits for an answer.
    next: Option<u64>,
}

impl Away {
    /// The last try came to nothing at `now`.
    fn failed(&mut self, now: u64) {
        self.failed += 1;
        let wait = TRIES.get(self.failed).or(TRIES.last()).copied().unwrap_or_default();
        self.next = Some(now.saturating_add(nanos(wait)));
    }

    /// When the app gives up.
    fn over(&self) -> u64 {
        self.since.saturating_add(nanos(GIVE_UP))
    }
}

/// A share of a whole drawn at random, from 0 to 1.
pub(super) fn a_share() -> f64 {
    let mut bytes = [0; 4];
    match sysapi::random::fill(&mut bytes) {
        Ok(()) => f64::from(u32::from_ne_bytes(bytes)) / f64::from(u32::MAX),
        Err(_) => 1.0,
    }
}

impl<P: Platform> AppHost<P> {
    /// Waits until something wakes the loop: the platform, a task's
    /// result, the render thread, the clock, the battery or the network, or
    /// `until` passes. A connection the wait finds gone is made again in the
    /// turns that follow.
    ///
    /// # Errors
    ///
    /// When the loop cannot wait.
    pub(crate) fn wait(&mut self, until: Instant) -> Result<(), PlatformError> {
        let mut until = until;
        if self.clock.set_to(self.app.runtime.wakes_at()) {
            // `until` was worked out by the clock as it was.
            self.app.runtime.clock_was_set();
            until = Instant::now();
        }
        let timer = self.app.event_loop.at(until);
        let mut sources = self.clock.sources();
        let clocks = sources.len();
        sources.extend(self.charge.source());
        let clocks_and_charge = sources.len();
        sources.extend(self.network.source());
        let waited = self.app.event_loop.wait_with(&mut self.app.platform, &mut sources);
        let heard_in = |mut part: std::slice::Iter<'_, Source<'_>>| part.any(Source::readable);
        let clock = heard_in(sources[..clocks].iter());
        let charge = heard_in(sources[clocks..clocks_and_charge].iter());
        let network = heard_in(sources[clocks_and_charge..].iter());
        drop(sources);
        self.app.event_loop.cancel(timer);
        if charge {
            self.charge.changed((self.app.clock)(), a_share());
        }
        if network && self.network.changed() {
            self.network_is(self.network.network());
        }
        let heard = if clock { self.clock.heard() } else { ClockHeard::default() };
        if heard.set {
            self.app.runtime.clock_was_set();
        }
        if heard.zone {
            reread_zone();
        }
        match waited {
            Ok(_) => Ok(()),
            Err(error) if matches!(error, PlatformError::Gone) || self.away.is_some() => {
                self.connection_ended(&error);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// The connection ended, or the one being made did, as `error` says.
    pub(super) fn connection_ended(&mut self, error: &PlatformError) {
        let now = (self.app.clock)();
        if let Some(away) = &mut self.away {
            log::debug(format_args!("no new connection yet: {error}"));
            return away.failed(now);
        }
        log::info(format_args!("{error}: the app's windows open again on the next one"));
        // What the render thread still says is of windows that are gone.
        self.app.reports = Arc::default();
        if self.app.drag.is_some() {
            self.drag_ended(DragEnd::Nowhere);
        }
        self.app.runtime.clipboard_changed(Vec::new());
        self.app.runtime.names_are_gone();
        self.app.runtime.permission_put_off();
        self.app.runtime.verifications_ended();
        self.app.runtime.captures_ended();
        self.app.runtime.terminals_ended();
        for window in self.windows.iter_mut().filter(|window| window.open) {
            window.enter();
            window.let_go(&mut self.app);
            window.color_asked = None;
        }
        self.away = Some(Away { since: now, failed: 0, next: Some(now) });
    }

    /// Tries to connect to the window server, if it is time to at `now`.
    ///
    /// # Errors
    ///
    /// When there was none for too long: the app has saved its windows
    /// for its next start, and is to end.
    pub(super) fn turn_connection(&mut self, now: u64) -> Result<(), PlatformError> {
        let Some(away) = &mut self.away else { return Ok(()) };
        // An app that already waits for its writes goes on waiting.
        if (self.desktop.is_some() || away.over() <= now) && self.leaving.is_none() {
            log::info(format_args!(
                "there is no window server: the app saves its windows and ends"
            ));
            self.save_for_sign_out();
            self.finish()?;
            return Err(PlatformError::Gone);
        }
        if away.next.take_if(|next| *next <= now).is_some()
            && let Err(error) = self.app.platform.reconnect()
        {
            self.connection_ended(&error);
        }
        Ok(())
    }

    /// When, on the frames' clock, [`AppHost::turn_connection`] has work
    /// to do next.
    pub(super) fn connection_due(&self) -> Option<u64> {
        let away = self.away.as_ref()?;
        if self.leaving.is_some() {
            return away.next;
        }
        Some(away.next.map_or(away.over(), |next| next.min(away.over())))
    }

    /// A window server answered: a new render thread presents to it, and
    /// every window opens on it again, each after the one it belongs to.
    ///
    /// # Errors
    ///
    /// When the render thread cannot be started, or the window server
    /// lacks what a window needs.
    pub(super) fn connected(&mut self) -> Result<(), PlatformError> {
        if self.away.take().is_none() {
            return Ok(());
        }
        log::info(format_args!("connected to a window server again"));
        // A new window server knows nothing of a sign-out.
        self.session_again();
        let app = &mut self.app;
        (app.render, app.reports) = render_with(app.platform.presenter()?, &app.event_loop)?;
        system::report(Feature::PointerLock, app.platform.holds_pointers());
        crate::controls::color::report_eyedropper(app.platform.picks_colors());
        app.runtime.attach_clipboard(app.platform.clipboard());
        app.runtime.shortcuts.propose_again();
        // What was asked while there was none went nowhere.
        app.runtime.permission_put_off();
        // It was told nothing of the taskbar button either.
        self.told_taskbar = taskbar::Told::default();
        for index in 0..self.windows.len() {
            let owner = self.windows[index].owner;
            let owner = self.windows.iter().find(|w| w.open && Some(w.public) == owner);
            let owner = owner.map(|owner| owner.id);
            let window = &mut self.windows[index];
            if window.open {
                window.enter();
                // The thread before this one has ended, with its games' loops.
                window.loops_ended(&mut self.app);
                window.open_again(&mut self.app, &self.options, owner)?;
            }
        }
        Ok(())
    }

    /// Whether the app has a window server.
    #[cfg(feature = "testing")]
    pub(crate) fn is_connected(&self) -> bool {
        self.away.is_none()
    }
}

impl WindowHost {
    /// The connection ended: what was only on it ends as the window server
    /// would have ended it. The pointer and the keyboard leave, a drag is
    /// canceled, the popups close, and what the render thread moved is
    /// where it was going. No frame is built until the window is
    /// configured on another connection.
    fn let_go<P: Platform>(&mut self, app: &mut Common<P>) {
        self.cancel_drag(app);
        self.pointer_layer = None;
        let nowhere = PointerEvent {
            window: self.id,
            kind: PointerKind::Leave,
            x: 0.0,
            y: 0.0,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        };
        self.pointer_lock.person_left();
        self.pointer_free(app);
        self.pointer(app, &nowhere);
        self.pointer.cursor = None;
        self.had_keyboard = context::window_let_go(self.public);
        self.tree.keyboard_away(true);
        self.tell_focus_within(app);
        self.dismiss_popups(app);
        self.carry_out_effects(app);
        self.focus_moved(app);
        self.tree.stop_scrolls();
        self.reader = false;
        self.configured = false;
        self.configure = None;
        self.due = None;
        self.input = None;
    }

    /// Opens the window again on a new connection, as `base` has every
    /// window of the app and it was itself, belonging to the window
    /// `owner`, and its dialogs with it. All of it is drawn in its first
    /// frame, and all of it told to whoever asks.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    fn open_again<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        base: &WindowOptions,
        owner: Option<WindowId>,
    ) -> Result<(), PlatformError> {
        // The new render thread knows of no slower rate yet.
        self.rate = None;
        self.id = app.platform.open(&WindowOptions {
            title: self.title.clone(),
            name: self.named.clone(),
            size: self.size,
            limits: self.sizes.limits(self.tree.env().text_size),
            role: owner.map_or(base.role, |parent| Role::Dialog { parent, modal: false }),
            above: self.state.above,
            hints: self.hints,
            // Each has its place among the tabs with its lasting name.
            tabs: self.tabs.again(),
            // The keyboard is to be in the window it was in, whichever
            // app's that is.
            claim: (!self.had_keyboard).then_some(Claim::Nobody),
            ..base.clone()
        })?;
        if self.full_screen
            && let Err(error) = app.platform.set_full_screen(self.id, true)
        {
            log::info(format_args!("the window could not fill its screen again: {error}"));
        }
        // It hears of its place where that is another than the first.
        self.tabs.place = TabPlace::default();
        self.layering = Layering::default();
        self.base = None;
        self.planner = Planner::default();
        self.resized = true;
        self.spots = (self.id, Spots::default());
        self.typing.untold();
        self.keys.held_in = None;
        if self.mods.progress.is_some() {
            // The view says what it said before, so no change would send it.
            taskbar::said(app.platform.set_progress(self.id, self.mods.progress));
        }
        self.tree.draw_anew();
        self.surfaces_again(app);
        Ok(())
    }
}
