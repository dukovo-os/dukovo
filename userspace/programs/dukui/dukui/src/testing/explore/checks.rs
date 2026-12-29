// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds after every step of a run, and the work that waits for its
//! time after a client's command (section 23.6 of the design).
//!
//! What a chain uses and does not declare, and a `returns` command with no
//! reply, fail the step by themselves, since the app panics. The rest is
//! here: the screen reader's rules, what the app offers running, a client's
//! chain reaching no stricter mark, and Undo and Redo. A window is compared
//! as the screen reader reads it, without the focus and the selection, which
//! no undo step holds.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use dukui_platform::Event;
use reading::tree::State;

use super::super::TestApp;
use super::super::restarted::Ending;
use super::steps::{Step, nodes};
use crate::access::Action;
use crate::ids::InstanceId;
use crate::inspector::record::{Ended, Via};
use crate::network::Network;
use crate::runtime::Undone;
use crate::{App, Origin, Recording};

/// How far ahead the next timer is still fired after a client's command:
/// a daily one is, one next week is not.
const TIMERS_WITHIN: Duration = Duration::from_hours(24);

/// How far ahead while a game's loop draws: in a day it would draw five
/// million frames.
const TIMERS_WITHIN_A_GAME: Duration = Duration::from_secs(10);

/// The most undo steps recorded before all of them are undone and compared.
const STEPS_APART: usize = 20;

/// Why a run failed.
pub(super) struct Failure {
    /// The check that failed, by which a shrunk run fails the same way.
    pub(super) kind: &'static str,
    pub(super) message: String,
    /// What entered the app until it failed.
    pub(super) recording: Option<Recording>,
}

impl Failure {
    pub(super) fn new(kind: &'static str, message: String) -> Failure {
        Failure { kind, message, recording: None }
    }

    pub(super) fn panic(message: &str) -> Failure {
        Failure::new("panic", format!("the app panicked: {message}"))
    }
}

/// A command that came, as the runtime recorded it.
pub(super) struct Came {
    id: &'static str,
    /// The command and its inverses as `Debug` writes them.
    pub(super) written: String,
    via: Via,
    by: Origin,
    ended: Ended,
    records_undo: bool,
}

impl Came {
    /// The commands recorded after the one numbered `heard`, which is moved
    /// on to the last.
    pub(super) fn since(app: &mut TestApp, heard: &mut u64) -> Vec<Came> {
        let runtime = app.engine().host.runtime();
        let Some(record) = runtime.recorder() else { return Vec::new() };
        let from = *heard;
        let came = record.commands().iter().filter(|ran| ran.number > from);
        came.map(|ran| {
            *heard = (*heard).max(ran.number);
            Came {
                id: ran.id,
                written: format!("{} {}", ran.what, ran.undo.join(" ")),
                via: ran.via,
                by: ran.by.clone(),
                ended: ran.ended.clone(),
                records_undo: !ran.undo.is_empty(),
            }
        })
        .collect()
    }
}

/// Starts the app and has the runtime record its commands.
pub(super) fn watch(app: &mut TestApp) {
    app.start();
    // No window has this root, so every window's commands are recorded.
    app.engine_mut().host.runtime_mut().start_recording(InstanceId::new());
}

/// The window as the screen reader reads it.
fn read(app: &mut TestApp) -> String {
    // What the app answers about itself, and then what the reader is told.
    let mut out = app.plain_answers();
    for (_, depth, node) in nodes(app) {
        let states: Vec<&State> =
            node.states.iter().filter(|state| !matches!(state, State::Selected)).collect();
        let _ =
            writeln!(out, "{depth} {:?} {:?} {:?} {states:?}", node.role, node.name, node.value);
    }
    out
}

/// A digest of all the reader is told of the window.
fn exact(app: &TestApp) -> u64 {
    let mut hasher = DefaultHasher::new();
    for (id, _, node) in nodes(app) {
        format!("{id} {node:?}").hash(&mut hasher);
    }
    hasher.finish()
}

/// The undo steps of every window.
fn depth(app: &TestApp) -> usize {
    app.engine().host.runtime().steps(None, false).len()
}

/// What a check after a step compares with.
pub(super) struct Before {
    depth: usize,
    chains: usize,
}

impl Before {
    pub(super) fn of(app: &mut TestApp) -> Before {
        let chains = app.engine().host.runtime().chains().len();
        Before { depth: depth(app), chains }
    }
}

/// The checks of section 23.6 that follow every step.
pub(super) fn after(
    app: &mut TestApp,
    step: &Step,
    before: &Before,
    ran: &[Came],
    checked: &mut HashSet<u64>,
) -> Result<(), Failure> {
    if !app.is_running() {
        return Ok(());
    }
    // The rules judge what the reader is told, so a window read before is
    // not judged again: the check takes longer than a step.
    if checked.insert(exact(app)) {
        app.check_accessibility();
    }
    if !matches!(step, Step::Client { .. }) {
        // What a person's control, menu or key sends is offered only while
        // it can run.
        let offered = |came: &&Came| {
            matches!(came.via, Via::Control(_) | Via::Menu | Via::Shortcut | Via::Palette)
                && came.by == Origin::Person
        };
        for came in ran.iter().filter(offered) {
            if let Ended::Refused(why) = &came.ended {
                let env = app.engine().host.shown().tree().env();
                let why = env.text(why);
                return Err(Failure::new(
                    "refused",
                    format!("{} was offered as available, and was refused: {why}", came.id),
                ));
            }
        }
    }
    // Only the chains begun by this step: `TestApp::chains` copies them all.
    for chain in app.engine().host.runtime().chains().iter().skip(before.chains) {
        let outside = !chain.origin().is_person() && *chain.origin() != Origin::App;
        let stricter = chain.seen().stricter.join(", ");
        if outside && !stricter.is_empty() {
            return Err(Failure::new(
                "stricter",
                format!(
                    "{}, which a client can call, reaches {stricter}, which has a stricter mark \
                     than its own",
                    chain.first()
                ),
            ));
        }
    }
    Ok(())
}

/// The window and the history that undoing every later step must return to.
#[derive(Default)]
pub(super) struct Baseline {
    read: String,
    depth: usize,
}

impl Baseline {
    pub(super) fn of(app: &mut TestApp) -> Baseline {
        if !app.is_running() {
            return Baseline::default();
        }
        Baseline { read: read(app), depth: depth(app) }
    }

    /// Checks Undo and Redo after `step`. A change that no undo step holds,
    /// of a widget's own or of a command that records none, moves the
    /// baseline to the window as it now is.
    pub(super) fn follow(
        &mut self,
        app: &mut TestApp,
        step: &Step,
        before: &Before,
        ran: &[Came],
    ) -> Result<(), Failure> {
        if !app.is_running() {
            return Ok(());
        }
        // A change's report records nothing and holds nothing of its own.
        let unrecorded = ran.iter().any(|came| {
            !came.records_undo
                && came.ended == Ended::Ran
                && !matches!(came.via, Via::Change(_) | Via::Undo | Via::Redo)
        });
        let now = depth(app);
        if ran.is_empty() || unrecorded || now < self.depth {
            *self = Baseline::of(app);
            return Ok(());
        }
        // Undoing here would end a run of edits, and so hide a wrong merge.
        let edits = matches!(
            step,
            Step::Type(_)
                | Step::Perform {
                    action: Action::SetValue(_) | Action::Increment | Action::Decrement,
                    ..
                }
        );
        if now > before.depth && !edits {
            undo_then_redo(app)?;
        }
        if now >= self.depth + STEPS_APART {
            self.check(app)?;
            *self = Baseline::of(app);
        }
        Ok(())
    }

    /// Undoes every step recorded since the baseline, compares the window
    /// with it, and redoes them.
    pub(super) fn check(&self, app: &mut TestApp) -> Result<(), Failure> {
        let steps = depth(app).saturating_sub(self.depth);
        let last = read(app);
        let mut undone = 0;
        while undone < steps && replay(app, false) {
            undone += 1;
        }
        // An undo refused for now leaves nothing to compare.
        if undone == steps && steps > 0 && read(app) != self.read {
            return Err(Failure::new(
                "undo",
                format!(
                    "undoing {steps} steps did not bring the window back:\n{}",
                    differs(&self.read, &read(app))
                ),
            ));
        }
        for _ in 0..undone {
            if !replay(app, true) {
                return Err(Failure::new("redo", "an undone step could not be redone".to_owned()));
            }
        }
        if undone > 0 && undone == steps && read(app) != last {
            return Err(Failure::new(
                "redo",
                format!(
                    "undoing and redoing {steps} steps changed the window:\n{}",
                    differs(&last, &read(app))
                ),
            ));
        }
        Ok(())
    }
}

/// Undoes, or redoes, the last step of any window, and says whether it ran.
fn replay(app: &mut TestApp, redo: bool) -> bool {
    let runtime = app.engine_mut().host.runtime_mut();
    if !runtime.undo_state(None, redo).is_available() {
        return false;
    }
    let ran = if redo { runtime.redo(None) } else { runtime.undo(None) };
    app.settle();
    let fell_short = app.engine_mut().host.runtime_mut().take_fell_short();
    matches!(ran, Undone::Ran) && fell_short.is_none()
}

/// An Undo followed by a Redo leaves the window as it was.
fn undo_then_redo(app: &mut TestApp) -> Result<(), Failure> {
    let last = read(app);
    if !replay(app, false) {
        return Ok(());
    }
    if !replay(app, true) {
        return Err(Failure::new("redo", "a step just undone could not be redone".to_owned()));
    }
    let again = read(app);
    if again == last {
        return Ok(());
    }
    Err(Failure::new(
        "redo",
        format!("an Undo and a Redo changed the window:\n{}", differs(&last, &again)),
    ))
}

/// The lines only one of two readings of a window has.
fn differs(was: &str, is: &str) -> String {
    let only = |from: &str, other: &str, mark: &str| {
        let other: Vec<&str> = other.lines().collect();
        let lines = from.lines().filter(|line| !other.contains(line));
        lines.take(10).fold(String::new(), |mut out, line| {
            let _ = writeln!(out, "  {mark} {line}");
            out
        })
    };
    only(was, is, "-") + &only(is, was, "+")
}

/// Fires the timers that are due, has the network change and the machine
/// wake: what the app does later runs now, in chains of its own, which are
/// held to the marks they meet.
pub(super) fn waiting_work(app: &mut TestApp) {
    let wakes = app.engine_mut().host.runtime_mut().wakes_at();
    let ahead = wakes.since(app.clock.get());
    let plays = app.engine_mut().host.wants_loop_frames();
    if ahead <= if plays { TIMERS_WITHIN_A_GAME } else { TIMERS_WITHIN } {
        app.advance(ahead);
    }
    if app.is_running() {
        // All at once: each settle costs about as much as a step.
        let host = &mut app.engine_mut().host;
        host.network_is(Network::parse("offline"));
        host.network_is(Network::parse("online"));
        host.platform_mut().push(Event::Sleep);
        host.platform_mut().push(Event::Wake);
        app.settle_work();
    }
}

/// Ends the app as a sign-out does, and starts `fresh` over its files.
pub(super) fn restart(app: &mut TestApp, fresh: App) {
    app.start_again(Ending::SignOut, fresh);
    watch(app);
    app.settle();
}
