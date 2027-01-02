// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Testing an app: a component's or a model's command run alone (section
//! 23.1 of the design), and a whole app run headless and driven as a
//! person and the screen reader drive it (sections 23.2 to 23.4).
//!
//! [`run`] gives the owner's `run` a `Cx` or `ModelCx` that records its
//! calls instead of doing them, and returns them as [`Effects`]. Nothing
//! else happens: a task is recorded and never started, a command sent or
//! queued is recorded and never delivered, and the owner's own
//! `command_state` is asked first, as the runtime asks it.
//!
//! The clock is fixed ([`run_at`] sets it) and the generator is seeded the
//! same way on every run, so `cx.now()`, `cx.new_id()` and `cx.random()`
//! give the same values in every run of a test. [`run_as`] sets the chain's
//! origin, so a test reads what `cx.origin()` changes.
//!
//! [`TestApp`] runs an app's window on the platform with no screen
//! (`app.rs`): elements are found in the tree the screen reader keeps
//! (`found.rs`), input goes in as the platform's events (`input.rs`, `keyboard.rs` for the layouts,
//! `typing.rs` for the input method's text and the primary selection),
//! the window is compared with golden images (`pictures.rs`), its frames
//! are timed (`times.rs`), and `check_accessibility` holds the tree to
//! the screen reader's rules (`check.rs`).
//! [`TestApp::explore`] uses the app at random and checks it after each
//! step (`explore.rs`), and [`TestApp::mcp_call`] calls it as an AI client
//! does, with the person's cards for the test to answer (`service.rs`).
//! [`TestChildren`] plays the programs that the app starts with less than it
//! has (`children.rs`).
//! A test that wants a real Dukovo drives the app there with [`MachineApp`]
//! instead (`machine.rs`).
//! The desktop's app has its screens and hears its window server from the
//! test (`shell.rs`).
//!
//! When a test misbehaves, start with the panic message: a refused command
//! names its ID and the reason `command_state` gave, and a search names
//! what it looked for and prints the tree where it looked. A reply of
//! another type than the one read, and a `Cx` call that DukUI itself
//! refuses, are reported where the call is made and are not part of
//! [`Effects`]. `effects.rs` reads the recorded calls back by type, and
//! `owner.rs` runs a component or a model. [`layout_of`] runs a layout of
//! an app's own alone, over children of given sizes (section 11.10).

#[cfg(test)]
mod across_tests;
mod administrator;
#[cfg(test)]
mod administrator_tests;
#[cfg(test)]
mod administrators_work_tests;
mod app;
#[cfg(test)]
mod app_host_tests;
#[cfg(test)]
mod calling_client_tests;
mod capture;
mod chains;
#[cfg(test)]
mod chains_tests;
mod check;
mod children;
#[cfg(test)]
mod children_tests;
mod chooser;
#[cfg(test)]
mod chooser_tests;
#[cfg(test)]
mod client_told_tests;
mod clipboard;
mod contrast;
mod documents;
mod drag;
#[cfg(feature = "preview")]
mod drawn;
mod effects;
mod emoji;
mod explore;
#[cfg(test)]
mod explore_tests;
mod files;
mod find_window;
#[cfg(test)]
mod find_window_tests;
#[cfg(test)]
mod floating_tests;
#[cfg(test)]
mod following_tests;
mod found;
mod git_settings;
mod global_shortcuts;
#[cfg(test)]
mod glue_tests;
#[cfg(test)]
mod help_tests;
#[cfg(test)]
mod insets_tests;
#[cfg(test)]
mod inspector_tests;
// The test programs' own, which `dukui-test` draws through: no app's
// test uses them, so an app's documentation does not list them.
#[cfg(test)]
mod confirm_tests;
#[cfg(test)]
mod damage_tests;
#[cfg(test)]
mod desktop_chooser_tests;
#[cfg(test)]
mod dialog_part_tests;
#[cfg(test)]
mod dialog_tests;
#[doc(hidden)]
pub mod frames;
mod game;
mod image;
mod input;
#[cfg(test)]
mod kept_tests;
mod keyboard;
#[cfg(test)]
mod keys_tests;
mod layout;
mod left;
#[cfg(test)]
mod locale_tests;
#[cfg(test)]
mod long_press_tests;
mod machine;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod modal_tests;
#[cfg(test)]
mod motion_tests;
mod network;
#[cfg(test)]
mod network_tests;
mod notes;
#[cfg(test)]
mod notification_tests;
mod notifications;
mod opening;
#[cfg(test)]
mod opening_tests;
mod owner;
#[cfg(test)]
mod pan_tests;
mod permission;
#[cfg(test)]
mod permission_tests;
#[cfg(test)]
mod permission_wire_tests;
mod pictures;
mod popups;
mod power;
#[cfg(test)]
mod power_tests;
mod preview;
mod print;
mod query;
#[cfg(test)]
mod reconnect_tests;
mod recorded;
mod recording;
#[cfg(test)]
mod recording_tests;
#[cfg(test)]
mod region_tests;
mod repository;
#[cfg(test)]
mod repository_tests;
mod restarted;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod secret_tests;
mod server;
mod service;
#[cfg(test)]
mod service_tests;
mod session;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod settings_tests;
mod shell;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod showing_tests;
#[cfg(feature = "preview")]
mod shown;
mod sign_in;
#[cfg(test)]
mod sign_in_tests;
mod stored;
#[cfg(test)]
mod stored_tests;
#[cfg(test)]
mod stream_tests;
mod streams;
#[cfg(test)]
mod subscription_tests;
#[cfg(test)]
mod surface_input_tests;
#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod tabs_tests;
mod taken_back;
mod terminal_pane;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod time_tests;
mod times;
#[cfg(test)]
mod tip_tests;
#[cfg(test)]
mod title_bar_tests;
#[cfg(test)]
mod touch_tests;
#[cfg(test)]
mod turn_tests;
mod typing;
#[cfg(test)]
mod undo_bar_tests;
mod voice;
mod web;
#[cfg(test)]
mod windows_tests;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub use administrator::AdministratorQuestion;
pub(crate) use administrator::Before;
pub use app::{TestApp, TestWindow, advanced};
pub use capture::CaptureChoice;
pub use chains::{ChainMark, ChainRecord, OpenedLink};
pub use children::{AskedChild, PlayedChild, TestChildren};
pub(crate) use children::{Playing, played};
pub use contrast::{assert_shape_shows, assert_words_read};
pub use dukui_text::Direction;
pub use effects::{Effects, SpawnedTask};
pub use explore::{Explore, Step};
pub use files::{TestFile, TestFolder, file_ref};
pub use found::{Found, Moving, MovingKind};
pub(crate) use game::key_at;
pub use game::{FrameCost, FrameCosts, FrameReport, TestFrame};
pub(crate) use git_settings::GitDouble;
pub use image::snapshot_image;
pub use input::Modifiers;
pub use keyboard::KeyboardLayout;
pub use layout::layout_of;
pub use machine::{MachineApp, on_machine};
pub use network::TestNetwork;
pub use notes::ShownNote;
pub use notifications::PostedNotification;
pub use pictures::Variants;
pub use power::TestPower;
pub use preview::Preview;
#[doc(hidden)]
pub use preview::{Previewed, run_preview};
pub use print::PrintDialog;
pub use repository::{Repository, TestCommit};
pub use restarted::Ending;
pub use serde_json::json;
pub use service::{Answer, CallResult, ShownCard, TestCall};
pub use session::SignOut;
#[cfg(any(test, feature = "shell"))]
pub use shell::screen;
pub use sign_in::PendingAuthentication;
pub use streams::TestStream;
pub(crate) use taken_back::BackDouble;
pub use times::{FrameTimes, budget};
pub use voice::{Announcement, ScanStop};
pub use web::{BridgeCall, TestWebPage};

pub use crate::access::Role;
pub use crate::chain::DialogKind;
pub use crate::web::stand_in::TestWeb;
#[doc(hidden)]
pub use layout::{LaidNode, lay_out_in_window};
use owner::{Owner, Recording};

use crate::chain::{Chain, WorkOf};
use crate::command::uses;
use crate::cx::{CxCore, TaskSeam, UiCall};
use crate::rng::Rng;
use crate::task::Inbox;
use crate::task::tasks::chain_priority;
use crate::{Commands, DateTime, Origin};

/// The instant `cx.now()` gives when a test sets none.
const CLOCK: &str = "2026-12-12T12:00:00Z";

/// The seed of the generator behind `cx.new_id()` and `cx.random()`, in
/// a command run alone and in a `TestApp`.
const SEED: u64 = 0x6475_6b75_6921;

/// Runs `command` in `owner`, a component or a model, as the person would
/// send it, and returns what it asked for. The clock reads
/// `2026-12-12T12:00:00Z`.
///
/// # Panics
///
/// If the value the command carries is outside its `range`, or the owner's
/// `command_state` refuses the command and the command is not `internal`:
/// `run` itself would never be called. The message names the command and
/// the reason.
pub fn run<K, T: Owner<K>>(owner: &mut T, command: T::Command) -> Effects<T::Command> {
    run_with(Origin::Person, owner, command, fixed_clock())
}

/// As [`run`], with `cx.now()` giving `when`.
///
/// # Panics
///
/// As [`run`].
pub fn run_at<K, T: Owner<K>>(
    owner: &mut T,
    command: T::Command,
    when: DateTime,
) -> Effects<T::Command> {
    run_with(Origin::Person, owner, command, when)
}

/// As [`run`], with `cx.origin()` giving `origin`: `Origin::client("Terminal")`
/// for a client the actions service names, or `Origin::page(&url)` for a
/// web page's origin.
///
/// # Panics
///
/// As [`run`].
pub fn run_as<K, T: Owner<K>>(
    origin: Origin,
    owner: &mut T,
    command: T::Command,
) -> Effects<T::Command> {
    run_with(origin, owner, command, fixed_clock())
}

/// Runs `work` with the loops of `dukui::par` on this thread taking the CPU
/// pool's size as `workers`, so a test of a parallel split gives the same
/// result on a machine of any size.
pub fn with_workers<T>(workers: usize, work: impl FnOnce() -> T) -> T {
    crate::pool::with_workers(workers, work)
}

fn fixed_clock() -> DateTime {
    CLOCK.parse().expect("the test clock is an RFC 3339 instant")
}

/// Why a test's command that carries a value outside its range fails.
fn out_of_range(id: &str) -> String {
    format!("{id} carries a value outside its range, so it is refused and never run")
}

fn run_with<K, T: Owner<K>>(
    origin: Origin,
    owner: &mut T,
    command: T::Command,
    now: DateTime,
) -> Effects<T::Command> {
    let attributes = command.attributes();
    assert!(command.in_range(), "{}", out_of_range(command.id()));
    if !attributes.internal {
        let state = owner.state_of(&command);
        assert!(
            state.is_available(),
            "{} is refused by command_state, so `run` is never called with it: {:?}",
            command.id(),
            state.reason()
        );
    }
    let chain = Arc::new(Chain::begun(origin, &command));
    let seam = TaskSeam {
        priority: chain_priority(&chain),
        inbox: Arc::new(Inbox::default()),
        life: Arc::new(AtomicBool::new(true)),
    };
    let core = CxCore::new(Recording::address::<K, T>(), chain, now, Rng::seeded(SEED), seam)
        .running(&command);
    let (priority, work) = (core.priority, WorkOf::command(command.id(), &attributes));
    let core = owner.run_in(command, Recording(core)).0;
    core.chain.note_command(work.id);
    for _ in &core.links {
        core.chain.note_use(work, uses::LINK_OPEN);
    }
    for used in core.ui.iter().filter_map(UiCall::uses) {
        core.chain.note_use(work, used);
    }
    // A client's or a page's chain opens no sign-in, so it sends nothing.
    for _ in &core.sign_ins {
        if core.chain.is_outside() {
            core.chain.note_canceled(DialogKind::SignIn);
        } else {
            core.chain.note_use(work, uses::NETWORK_OUTBOUND);
        }
    }
    recorded::leave_records([&core.chain]);
    let faults = std::mem::take(&mut core.chain.seen().faults);
    assert!(faults.is_empty(), "{}", faults.join("; "));
    Effects::of(core, priority)
}
