// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app alive in the window of `dukovo preview`: the app host on a stage
//! (`dukui_host`), with the clock, the network and the answers to
//! permission questions that the window says.
//!
//! Three threads run beside the app's UI thread: DukUI's render thread, one
//! that paints the stage and sends the pictures, and one that hears the
//! window. What the person does goes to the stage at once. What else the
//! window tells waits for the UI thread, which is woken for it.

use std::cell::Cell;
use std::io::{self, BufReader};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Instant;

use dukui_host::serve::{self, Voice};
use dukui_host::shown::{Clock, Shown};
use dukui_host::wire::{Receiver, Say, Sender, Tell};
use dukui_host::{Desk, Dress, Input, Stage};
use dukui_platform::WindowOptions;

use super::stay::Stay;
use super::{allow, catalog, named_fonts, shared};
use crate::app::{App, Folders};
use crate::host::AppHost;
use crate::launch::Request;
use crate::permission::{PermissionKind, PermissionState};
use crate::rng::Rng;
use crate::window_tree::env::Direction;
use crate::{DateTime, log};

/// Runs `app` until its last window closes, or the window that shows it
/// goes.
///
/// # Errors
///
/// When nobody is at the other end of the pipe, or the app cannot start.
pub(super) fn run(app: App) -> io::Result<()> {
    let mut to = Sender::new(sysapi::output::take()?);
    to.greet()?;
    let mut from = Receiver::new(BufReader::new(io::stdin()));
    let Some(first) = First::hear(&mut from)? else { return Ok(()) };
    let stay = Stay::new()?;
    let stage = Stage::new(Dress::Dukovo, first.shown.look());
    let desk = stage.desk();
    for input in first.inputs {
        desk.input(input);
    }
    desk.input(Input::Size(first.shown.size));
    let painting = serve::paint_into(&desk, named_fonts(), to)?;
    let (tells, told) = mpsc::channel();
    let started = start(app, stage, &first.shown, &stay);
    let (mut host, clock) = started.map_err(io::Error::other)?;
    let waker = host.waker();
    serve::hear_from(&desk, painting.voice(), from, move |tell| {
        // The app may have ended meanwhile.
        if tells.send(tell).is_ok() {
            waker.wake();
        }
    })?;
    let mut alive = Alive {
        desk,
        voice: painting.voice(),
        told,
        shown: first.shown,
        clock,
        question: 0,
        asked: false,
        ended: false,
    };
    host.run_with(|host| alive.turn(host)).map_err(io::Error::other)
}

/// What the window told before the app starts.
struct First {
    shown: Shown,
    inputs: Vec<Input>,
}

impl First {
    /// Hears the window until it said what the preview is shown with. None
    /// if it went before.
    fn hear(from: &mut Receiver<BufReader<io::Stdin>>) -> io::Result<Option<First>> {
        let mut inputs = Vec::new();
        while let Some(tell) = from.told()? {
            match tell {
                Tell::Shown(shown) => return Ok(Some(First { shown: *shown, inputs })),
                Tell::Input(input) => inputs.push(input),
                Tell::End => return Ok(None),
                other => log::info(format_args!("told too early: {other:?}")),
            }
        }
        Ok(None)
    }
}

/// Starts `app` on `stage` as it starts on Dukovo, with its files in
/// `stay`, and gives the clock it reads.
fn start(
    app: App,
    stage: Stage,
    shown: &Shown,
    stay: &Stay,
) -> crate::Result<(AppHost<Stage>, Rc<Cell<Reading>>)> {
    let clock = Rc::new(Cell::new(Reading::of(&shown.clock)));
    let reads = Rc::clone(&clock);
    let id = app.id().to_owned();
    let shared = shared(app.image_cache_size());
    let title = crate::app::opening_title(&id, &shared.catalog);
    let folders = Folders::in_data(stay.data());
    let (_, mut runtime, windows) =
        app.start_with_window(Box::new(move || reads.get().now()), Rng::from_system(), folders);
    let Some(windows) = windows else {
        return Err(crate::Error::new(
            format!("{id} has no window to show"),
            "`App::window` names the function that makes the app's first window",
        ));
    };
    runtime.use_test_permissions();
    runtime.keep_choosers_within(stay.home());
    let options = WindowOptions { title, app_id: id.clone(), ..WindowOptions::default() };
    let failed = |error| crate::Error::new(format!("{id} could not start"), error);
    let mut host = AppHost::start(stage, runtime, shared, options, sysapi::time::monotonic_ns)
        .map_err(failed)?;
    allow(&mut host, shown);
    host.open_first(windows, Request::default()).map_err(failed)?;
    host.set_direction(direction(shown));
    Ok((host, clock))
}

/// How the app's clock reads the time.
#[derive(Clone, Copy)]
enum Reading {
    Now,
    /// This instant, and the time since it was said.
    From(DateTime, Instant),
}

impl Reading {
    fn of(clock: &Clock) -> Reading {
        match clock {
            Clock::Now => Reading::Now,
            Clock::From(instant) => match instant.parse() {
                Ok(instant) => Reading::From(instant, Instant::now()),
                Err(error) => {
                    log::info(format_args!("{instant} is no time ({error}); it is now"));
                    Reading::Now
                }
            },
        }
    }

    fn now(self) -> DateTime {
        match self {
            Reading::Now => DateTime::now(),
            Reading::From(instant, said) => instant.checked_add(said.elapsed()).unwrap_or(instant),
        }
    }
}

/// What stands between the window and the app that runs.
struct Alive {
    desk: Desk,
    voice: Voice,
    told: mpsc::Receiver<Tell>,
    shown: Shown,
    clock: Rc<Cell<Reading>>,
    /// The number of the last permission question, and whether it is open.
    question: u64,
    asked: bool,
    ended: bool,
}

impl Alive {
    /// Does what the window told, and tells it what the app asks. Returns
    /// whether the app goes on.
    fn turn(&mut self, host: &mut AppHost<Stage>) -> bool {
        while let Ok(tell) = self.told.try_recv() {
            self.hear(host, tell);
        }
        if !self.asked
            && let Some((permission, reason)) = host.permission_asked()
        {
            self.question += 1;
            self.asked = true;
            let permission = name_of(permission).to_owned();
            self.voice.say(Say::Asks { question: self.question, permission, reason });
        }
        !self.ended
    }

    fn hear(&mut self, host: &mut AppHost<Stage>, tell: Tell) {
        match tell {
            Tell::Shown(shown) => self.show_with(host, *shown),
            Tell::Answer { question, allow, once } => {
                if self.asked && question == self.question {
                    self.asked = false;
                    host.runtime_mut().permission_answered(match (allow, once) {
                        (true, true) => PermissionState::GrantedOnce,
                        (true, false) => PermissionState::Granted,
                        (false, _) => PermissionState::Denied,
                    });
                }
            }
            Tell::Reread(_) => host.read_again(catalog()),
            Tell::End => self.ended = true,
            // The stage hears what the person does by itself, and the
            // painting thread that a picture was shown.
            Tell::Input(_) | Tell::Painted => {}
            Tell::Pressed { .. } | Tell::Save(_) | Tell::Play(_) => {}
        }
    }

    /// Shows the app with `shown` from now on.
    fn show_with(&mut self, host: &mut AppHost<Stage>, shown: Shown) {
        let before = std::mem::replace(&mut self.shown, shown);
        let now = &self.shown;
        if now.look() != before.look() {
            self.desk.input(Input::Look(Box::new(now.look())));
        }
        if now.size != before.size {
            self.desk.input(Input::Size(now.size));
        }
        if now.right_to_left != before.right_to_left {
            host.set_direction(direction(now));
        }
        if now.clock != before.clock {
            self.clock.set(Reading::of(&now.clock));
            host.runtime_mut().clock_was_set();
        }
        if now.allowed != before.allowed {
            allow(host, now);
        }
    }
}

/// The direction `shown` lays the app out in, over its language's.
fn direction(shown: &Shown) -> Option<Direction> {
    let right_to_left = shown.right_to_left?;
    Some(if right_to_left { Direction::RightToLeft } else { Direction::LeftToRight })
}

/// The name of a permission in the manifest.
fn name_of(kind: PermissionKind) -> &'static str {
    match kind {
        PermissionKind::Camera => "devices.camera",
        PermissionKind::Microphone => "devices.microphone",
        PermissionKind::ScreenCapture => "screen.capture",
        PermissionKind::Location => "location",
        PermissionKind::Contacts => "contacts",
        PermissionKind::Calendar => "calendar",
        PermissionKind::Notifications => "notifications",
        PermissionKind::Background => "background",
        PermissionKind::Fonts => "fonts",
    }
}
