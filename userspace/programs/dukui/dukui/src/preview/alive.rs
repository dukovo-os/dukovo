// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app alive in the window of `dukovo preview`: the app host on a stage
//! (`dukui_host`), with the clock, the network and the answers to
//! permission questions that the window says.
//!
//! What enters the app is written down. As the app's next build comes, the
//! window has this one write it into a file ([`Tell::Save`]) and the new
//! one play it ([`Tell::Play`]), which waits until this one has ended
//! ([`Tell::TakeOver`]) before it touches a file or shows.
//!
//! The inspector's line of time asks the window for a copy of the app that
//! shows how it was after a step ([`Say::Past`]): this program once more,
//! which is told so ([`Tell::Past`]) and stands still there.
//!
//! Three threads run beside the app's UI thread: DukUI's render thread, one
//! that paints the stage and sends the pictures, and one that hears the
//! window. What the person does goes to the stage at once. What else the
//! window tells waits for the UI thread, which is woken for it.

use std::cell::Cell;
use std::io::{self, BufReader};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Instant;

use dukui_host::report::HOME;
use dukui_host::serve::{self, Voice};
use dukui_host::shown::{Clock, Shown};
use dukui_host::wire::{Receiver, Say, Sender, Tell, Wants};
use dukui_host::{Desk, Dress, Input, Stage};
use dukui_platform::WindowOptions;
use dukui_render::geometry::Point;

use super::past::Copies;
use super::stay::Stay;
use super::{allow, catalog, kit, no_window, project, shared};
use crate::app::{App, Begin, Folders};
use crate::file::within::keep_within;
use crate::game::{bar, replay};
use crate::host::{AppHost, News, OwnWindows};
use crate::launch::Request;
use crate::permission::{PermissionKind, PermissionState};
use crate::recording::play::GoesOn;
use crate::recording::{Played, Recording};
use crate::rng::Rng;
use crate::stored::store::OWN;
use crate::time::settings;
use crate::window_tree::env::Direction;
use crate::{DateTime, log};

/// Runs `app` until its last window closes, or the window that shows it
/// goes.
///
/// # Errors
///
/// When nobody is at the other end of the pipe, or the app cannot start.
pub(super) fn run(mut app: App) -> io::Result<()> {
    let mut to = Sender::new(sysapi::output::take()?);
    to.greet()?;
    let mut from = Receiver::new(BufReader::new(io::stdin()));
    let mut first = First::default();
    if !first.hear(&mut from, |tell| matches!(tell, Tell::Shown(_)))? {
        return Ok(());
    }
    let stay = Stay::new(std::env::var_os(HOME).map(PathBuf::from))?;
    keep_within(stay.root().to_owned());
    settings::follow_computer();
    // A copy of how the app was is in a window of its own, which is the
    // frame around its first one.
    let is_past = first.plays.as_ref().is_some_and(|(_, step)| step.is_some());
    let dress = if is_past { Dress::Bare } else { Dress::Dukovo };
    let stage = Stage::new(dress, first.shown.look());
    let desk = stage.desk();
    let painting = serve::paint_into(&desk, kit(), to)?;
    let (plays, to) = first.plays.take().unzip();
    let to = to.flatten();
    let recording = match plays.map(|file| Recording::of_app(app.id(), &file)) {
        Some(Err(why)) if to.is_some() => {
            // There is nothing to show, which the window tells the app.
            let stopped = Some(why);
            painting.voice().say(Say::Played { kept: 0, steps: 0, stopped, differs: None });
            return Ok(());
        }
        Some(Err(why)) => {
            // It starts afresh, from the files as the one before leaves them.
            let stopped = Some(why);
            painting.voice().say(Say::Played { kept: 0, steps: 0, stopped, differs: None });
            if !first.hear(&mut from, |tell| *tell == Tell::TakeOver)? {
                return Ok(());
            }
            None
        }
        Some(Ok(recording)) => Some(recording),
        None => None,
    };
    for input in first.inputs {
        desk.input(input);
    }
    if first.room {
        painting.voice().picture_was_shown();
    }
    desk.input(Input::Size(first.shown.size));
    let (tells, told) = mpsc::channel();
    app.begin = match &recording {
        Some(recording) => Begin::Played(recording.clone(), to),
        None => Begin::Recorded,
    };
    if !is_past {
        // The games of the app are held and gone back in from the window, and
        // written down for a test.
        let voice = painting.voice();
        bar::begin(move |game| voice.say(Say::Game(game)));
        replay::write_in(stay.data().join(OWN));
    }
    let started = start(app, stage, &first.shown, &stay);
    let (mut host, windows, clock) = started.map_err(io::Error::other)?;
    let waker = host.waker();
    serve::hear_from(&desk, painting.voice(), from, move |tell| {
        // The app may have ended meanwhile.
        if tells.send(tell).is_ok() {
            waker.wake();
        }
    })?;
    let (past, heard_past) = mpsc::channel();
    let mut alive = Alive {
        desk,
        voice: painting.voice(),
        told,
        past,
        shown: first.shown,
        clock,
        question: 0,
        asked: false,
        ended: false,
    };
    let opened = match recording {
        Some(recording) if to.is_some() => {
            let rehearsed = host.play(windows, &recording);
            host.show_past(rehearsed)
        }
        Some(recording) => {
            let rehearsed = host.play(windows, &recording);
            alive.voice.say(said(&rehearsed.played));
            if !alive.waits_for_its_turn(&mut host) {
                return Ok(());
            }
            host.take_over(rehearsed, GoesOn::AsNext).map(drop)
        }
        None => host.open_first(windows, Request::default()).map(drop),
    };
    opened.map_err(io::Error::other)?;
    if to.is_none() {
        host.shows_beside(Copies::new(&stay.data(), painting.voice(), heard_past));
    }
    host.set_direction(direction(&alive.shown));
    host.run_with(|host| alive.turn(host)).map_err(io::Error::other)
}

/// What the window told before the app starts.
#[derive(Default)]
struct First {
    shown: Shown,
    inputs: Vec<Input>,
    /// It has room for a picture.
    room: bool,
    /// The recording the app begins with, and for a copy that shows how it
    /// was the step it stands after.
    plays: Option<(PathBuf, Option<usize>)>,
}

impl First {
    /// Hears the window until it told what `last` is true of. Returns
    /// whether it did before it went.
    fn hear(
        &mut self,
        from: &mut Receiver<BufReader<io::Stdin>>,
        last: impl Fn(&Tell) -> bool,
    ) -> io::Result<bool> {
        while let Some(tell) = from.told()? {
            let is_last = last(&tell);
            match tell {
                Tell::Shown(shown) => self.shown = *shown,
                Tell::Input(input) => self.inputs.push(input),
                Tell::Painted => self.room = true,
                Tell::Play(file) => self.plays = Some((file, None)),
                Tell::Past { file, step } => {
                    self.plays = Some((file, Some(usize::try_from(step).unwrap_or(usize::MAX))));
                }
                Tell::End => return Ok(false),
                _ if is_last => {}
                other => log::info(format_args!("told too early: {other:?}")),
            }
            if is_last {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// How far a recording was played, for the window.
fn said(played: &Played) -> Say {
    let number = |steps| u64::try_from(steps).unwrap_or(u64::MAX);
    Say::Played {
        kept: number(played.steps()),
        steps: number(played.of),
        stopped: played.misfit(),
        differs: played.differs_from().map(number),
    }
}

/// Starts `app` on `stage` as it starts on Dukovo, with its files in
/// `stay`, and gives its windows, none of which is open yet, and the clock
/// it reads.
pub(super) fn start(
    app: App,
    stage: Stage,
    shown: &Shown,
    stay: &Stay,
) -> crate::Result<(AppHost<Stage>, OwnWindows, Rc<Cell<Reading>>)> {
    let clock = Rc::new(Cell::new(Reading::of(&shown.clock)));
    let reads = Rc::clone(&clock);
    let id = app.id().to_owned();
    let shared = shared(app.image_cache_size());
    let title = crate::app::opening_title(&id, &shared.catalog);
    let folders = Folders::in_data(stay.data());
    let (_, mut runtime, windows) =
        app.start_with_window(Box::new(move || reads.get().now()), Rng::from_system(), folders);
    let Some(windows) = windows else {
        return Err(no_window(&id));
    };
    runtime.use_test_permissions();
    runtime.keep_choosers_within(stay.home());
    if let Some(project) = project() {
        runtime.open_developer_s_choosers_in(project);
    }
    let options = WindowOptions { title, app_id: id.clone(), ..WindowOptions::default() };
    let mut host = AppHost::start(stage, runtime, shared, options, sysapi::time::monotonic_ns)
        .map_err(|error| crate::Error::new(format!("{id} could not start"), error))?;
    allow(&mut host, shown);
    Ok((host, windows, clock))
}

/// How the app's clock reads the time.
#[derive(Clone, Copy)]
pub(super) enum Reading {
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
    /// What the copy of the app that shows how it was came to, for the
    /// inspector.
    past: mpsc::Sender<News>,
    shown: Shown,
    clock: Rc<Cell<Reading>>,
    /// The number of the last permission question, and whether it is open.
    question: u64,
    asked: bool,
    ended: bool,
}

impl Alive {
    /// Waits until the one before it has ended. Returns whether the app is
    /// to go on.
    fn waits_for_its_turn(&mut self, host: &mut AppHost<Stage>) -> bool {
        while let Ok(tell) = self.told.recv() {
            match tell {
                Tell::TakeOver => return true,
                Tell::End => return false,
                tell => self.hear(host, tell),
            }
        }
        false
    }

    /// Does what the window told, and tells it what the app asks. Returns
    /// whether the app goes on.
    fn turn(&mut self, host: &mut AppHost<Stage>) -> bool {
        while let Ok(tell) = self.told.try_recv() {
            self.hear(host, tell);
        }
        if let Some(played) = host.take_past_shown() {
            self.voice.say(said(&played));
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
            Tell::Pressed { .. } => {}
            Tell::Element { at, wants } => self.element(host, at, wants),
            Tell::Game(plays) => {
                if let Some(bar) = bar::of_this_app() {
                    bar.tell(plays);
                }
            }
            Tell::Save(file) => self.voice.say(match host.recording() {
                Some(recording) => match recording.save(&file) {
                    Ok(()) => Say::Saved { steps: recording.steps() as u64 },
                    Err(error) => Say::NotSaved(error.to_string()),
                },
                None => Say::NotSaved("the app keeps no recording".to_owned()),
            }),
            Tell::PastShows { kept, stopped, differs } => {
                self.hear_of_past(host, News::shown(kept, stopped.as_deref(), differs));
            }
            Tell::PastClosed => self.hear_of_past(host, News::Closed),
            Tell::PastFailed(why) => self.hear_of_past(host, News::not_started(&why)),
            // Each is told once, before the app shows.
            Tell::Play(_) | Tell::Past { .. } | Tell::TakeOver => {}
        }
    }

    /// Does what the developer `wants` of the element at the place `at` of
    /// the picture, or of the one with the focus.
    fn element(&self, host: &mut AppHost<Stage>, at: Option<(f64, f64)>, wants: Wants) {
        let place = |at| self.desk.window_at(at).map(|(on, (x, y))| (on, Point::new(x, y)));
        let pointed = match at.map(place) {
            // The place is no app's.
            Some(None) => None,
            on => host.pointed(on.flatten()),
        };
        let Some(pointed) = pointed else {
            self.voice.say(Say::NoElement);
            return;
        };
        self.voice.say(match (wants, pointed.made) {
            (Wants::Inspector, _) => {
                host.inspect_pointed(&pointed);
                return;
            }
            (Wants::Code, Some(made)) => {
                Say::Made { file: made.file().into(), line: made.line(), column: made.column() }
            }
            (Wants::Code, None) => Say::NoElement,
            (Wants::Path, _) => Say::Path(pointed.path),
        });
    }

    fn hear_of_past(&self, host: &AppHost<Stage>, news: News) {
        // An app that is a copy itself asks for none, and takes none.
        if self.past.send(news).is_ok() {
            // The host asks for it in its next turn, which is now.
            host.waker().wake();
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
