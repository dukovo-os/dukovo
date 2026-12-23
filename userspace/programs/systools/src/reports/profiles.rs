// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What goes over reportd's socket of hardware profiles (ADR 0750), as
//! [`super::protocol`] has it of problem reports. Only an administrator is
//! answered, since a profile is of the whole machine.
//!
//! | ask              | with                                | answer         |
//! |------------------|-------------------------------------|----------------|
//! | `profile`        |                                     | [`Drafted`]    |
//! | `profile-change` | `draft`, `sha256`, `choice`         | [`Drafted`]    |
//! | `profile-send`   | `draft`, `sha256`                   | [`Shared`]     |
//! | `profiles`       |                                     | [`Profiles`]   |
//! | `profile-text`   | `profile`                           | [`KeptText`](super::protocol::KeptText) |
//! | `profile-delete` | `profile`                           | [`Done`](super::protocol::Done) |
//!
//! reportd makes the text, and nothing but a [`Choice`] changes it: which
//! parts are left out, and which devices have problems. `profile-send`
//! sends the draft the ID names, if the hash is still its text's, so that
//! what is sent is what the person read, byte for byte.

use serde::{Deserialize, Serialize};

/// What the person chose: the whole of it each time, by the numbers of the
/// draft's [`Part`]s.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Choice {
    /// The parts that are not sent.
    pub leave_out: Vec<u32>,
    /// The devices that are marked as having problems.
    pub problems: Vec<u32>,
}

/// A profile reportd drafted and keeps for the person who asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drafted {
    /// The draft's ID, and the SHA-256 of its text in hex.
    pub draft: String,
    pub sha256: String,
    /// The host it would be sent to.
    pub server: String,
    /// The exact bytes that would be sent.
    pub text: String,
    /// Every part of the machine that can be in it, those left out too.
    pub parts: Vec<Part>,
    /// The things left out as they held a serial number or a name on this
    /// machine, in words: `board name`.
    pub matched: Vec<String>,
    /// How many devices for personal health were left out: no profile has
    /// one.
    pub health: u32,
    /// How many parts were left out as a profile holds no more.
    pub past_limits: u32,
}

/// Which list of the profile a part is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// A PCI device, or a USB device that is not known to be plugged in.
    Device,
    /// A USB device that can be unplugged, which may say something of its
    /// owner.
    PluggedIn,
    Disk,
    Monitor,
}

/// A part of the machine, as the person is shown it. Only what the
/// profile's text has of it is sent: not its name, its count or the error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Its number in this draft, from 1.
    pub number: u32,
    pub group: Group,
    /// What it is called: `Intel Corporation Ethernet Connection I219-LM`.
    pub name: String,
    /// What kind of thing it is: `Ethernet controller`.
    pub class: Option<String>,
    /// How many of it the machine has; it is in the text once.
    pub count: u32,
    /// Its numbers, `8086:15b7`, for a device.
    pub id: Option<String>,
    /// A device's driver, its state (`working`, `not-told`, `basic`,
    /// `no-driver` or `failed`), and why its driver could not set it up.
    pub driver: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    /// Whether it is in the text, and whether it is marked there.
    pub included: bool,
    pub problems: bool,
}

/// What became of a profile that was sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    /// Its ID: the server's once it is there, reportd's own while it waits.
    pub id: String,
    /// The first day whose totals can count it, `2026-12-02`; none while it
    /// waits.
    pub counted_from: Option<String>,
    /// Why it waits, if it does.
    pub waiting: Option<String>,
}

/// What this machine shared, and whether there is a reason to ask for a
/// profile.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profiles {
    /// Whether report.toml lets profiles be sent. When it does not, no
    /// page asks for one; those sent are still listed.
    pub enabled: bool,
    /// The host they go to.
    pub server: String,
    /// The release that runs, which an offer put off is put off for.
    pub version: String,
    pub offer: Option<Offer>,
    /// Those sent, newest first, and those that wait, oldest first.
    pub sent: Vec<Sent>,
    pub waiting: Vec<Waiting>,
}

/// Why a page may ask for a profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "kebab-case")]
pub enum Offer {
    /// None was ever sent from here.
    First,
    /// A release after the last profile's changed how devices of it are.
    Changed { changes: Vec<Changed> },
}

/// A device whose state is another than in the last profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// A profile the server took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// The server's ID for it, 32 hex digits.
    pub id: String,
    /// When it was sent, in seconds since 1970.
    pub sent: u64,
    pub counted_from: String,
    /// How many devices it lists.
    pub devices: u32,
}

/// A profile the server did not take yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// reportd's own ID for it, 32 hex digits, which `profile-delete` takes
    /// as well.
    pub id: String,
    pub since: u64,
    pub tries: u32,
    /// Why the last try failed, and when the next is.
    pub error: Option<String>,
    pub next: u64,
}
