// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permission list (ADR 0221): every permission a bundle may ask for,
//! the words the system shows for it, which an app cannot reword, how it
//! is asked for, and what it takes. The list defines those this Dukovo
//! gives; the rest are reserved, so that no bundle uses the name for
//! something else, each until the release that brings it. That release
//! defines it here, in the manifest version there is then: a permission
//! is a name, which a system that lacks it refuses by that name, and no
//! change to the manifest's shape (ADR 0842).
//!
//! Those that a person is asked for while the app runs are [`at_use`]'s
//! (ADR 1270).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::Request;

pub mod at_use;

/// The permission to run with everything a person can reach.
pub const YOUR_ACCESS: &str = "runs-with-your-access";

/// How a permission is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Shown when the bundle is installed, and given with it.
    AtInstall,
    /// Asked the first time the app runs, as the sandbox gives it or not
    /// from the start.
    FirstUse,
    /// Asked while the app runs, once the person does what needs it: one
    /// of [`at_use::Kind`].
    AtUse,
    /// Asked with a warning, as it reaches much of what a person has: all
    /// of their files, or what other apps keep.
    Warning,
    /// An administrator's to give, through elevate.
    Admin,
    /// Always given; each person may turn it off for the app.
    Always,
}

impl Tier {
    /// How manifest.json(5) and `bundle check` say it.
    pub fn words(self) -> &'static str {
        match self {
            Tier::AtInstall => "at install",
            Tier::FirstUse => "on first use",
            Tier::AtUse => "when you use what needs it",
            Tier::Warning => "with a warning",
            Tier::Admin => "by an administrator",
            Tier::Always => "always, unless turned off",
        }
    }
}

/// What a permission takes besides `need` and `why`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Nothing more.
    Nothing,
    /// `folders`: your folders ([`PERSONAL_FOLDERS`]), each `read` or
    /// `read-write`.
    PersonalFolders,
    /// `folders`: folders of `/shared` by name, each `read` or
    /// `read-write`.
    SharedFolders,
    /// `ports`: ports and ranges of ports, such as `80` or `"8000-8009"`.
    Ports,
    /// `apps`: the IDs of other bundles.
    Apps,
}

/// A permission of the list.
#[derive(Clone, Copy, Debug)]
pub struct Permission {
    /// Its name, as a manifest writes it.
    pub name: &'static str,
    /// What it lets the program do, as the system says it.
    pub lets: &'static str,
    /// How it is given.
    pub tier: Tier,
    /// What it takes besides `need` and `why`.
    pub takes: Takes,
    /// The Dukovo release that defines it, for a reserved one; none for
    /// one this Dukovo defines.
    pub reserved_until: Option<&'static str>,
}

const fn defined(name: &'static str, lets: &'static str, tier: Tier, takes: Takes) -> Permission {
    Permission { name, lets, tier, takes, reserved_until: None }
}

const fn reserved(
    name: &'static str,
    lets: &'static str,
    tier: Tier,
    release: &'static str,
) -> Permission {
    Permission { name, lets, tier, takes: Takes::Nothing, reserved_until: Some(release) }
}

use Takes::{Apps, Nothing, PersonalFolders, Ports, SharedFolders};
use Tier::{Admin, Always, AtInstall, AtUse, FirstUse, Warning};

/// Every permission, in the order manifest.json(5) lists them.
pub const LIST: &[Permission] = &[
    defined("files.folder", "Use these folders of yours", FirstUse, PersonalFolders),
    defined("files.volumes", "Use drives you plug in", FirstUse, Nothing),
    defined("files.shared", "Use these folders of /shared", FirstUse, SharedFolders),
    // The start-up files of the shell are among them. What the desktop itself
    // starts is not: the app only reads that (ADR 1214).
    defined(
        "files.home",
        "Use all of your files, and can change what starts with your terminal",
        Warning,
        Nothing,
    ),
    // At its real path, where the person's own programs find what it wrote: what
    // it leaves there can run with everything they can reach (ADR 1471).
    defined(
        "files.in-place",
        "Work inside folders you choose; what it changes there can run later",
        AtInstall,
        Nothing,
    ),
    defined("files.app-data", "Read these other apps' private data", Warning, Apps),
    // An app reaches its own keyring entries with no permission (ADR 0396).
    defined(
        "keyring.shared",
        "Use every secret in your keyring, other apps' too",
        Warning,
        Nothing,
    ),
    defined(
        "network.outbound",
        "Connect to the internet and to services on this computer",
        AtInstall,
        Nothing,
    ),
    defined("network.listen", "Accept connections on these ports", AtInstall, Ports),
    defined(
        "network.local",
        "Reach devices on your local network and see what discovery finds",
        FirstUse,
        Nothing,
    ),
    defined("network.raw", "Send raw packets and capture network traffic", Admin, Nothing),
    defined("devices.serial", "Use a serial port or USB serial device", FirstUse, Nothing),
    // Memory that is writable and executable at once (ADR 0624).
    defined(
        "memory.jit",
        "Make machine code as it runs, as JavaScript engines do",
        AtInstall,
        Nothing,
    ),
    defined("start-at-login", "Start when you sign in", AtInstall, Nothing),
    defined("notifications", "Show notifications", Always, Nothing),
    defined(
        "notifications.critical",
        "Show urgent notifications that come through do not disturb",
        AtInstall,
        Nothing,
    ),
    defined("display", "Show windows", AtInstall, Nothing),
    defined("clipboard.read", "Read the clipboard while not in front", FirstUse, Nothing),
    defined(
        "screen.capture",
        "Ask you to share a window or the screen, which you pick each time",
        AtUse,
        Nothing,
    ),
    defined("input.control", "Ask to use your mouse and keys, each time anew", AtUse, Nothing),
    defined(
        "git.settings",
        "Ask to read your name, email and signing key from Git's settings",
        AtUse,
        Nothing,
    ),
    defined("terminal", "Ask to show Terminal in its window", AtUse, Nothing),
    defined("processes.debug", "Trace or debug your other programs", Warning, Nothing),
    defined(YOUR_ACCESS, "Run with everything you can reach, without a sandbox", Warning, Nothing),
    defined("admin.users", "Administer accounts", Admin, Nothing),
    defined("admin.services", "Administer services", Admin, Nothing),
    defined("admin.network", "Administer the network", Admin, Nothing),
    defined("admin.firewall", "Administer the firewall", Admin, Nothing),
    defined("admin.storage", "Administer disks and volumes", Admin, Nothing),
    defined("admin.updates", "Administer updates", Admin, Nothing),
    defined("admin.apps", "Administer apps for everyone", Admin, Nothing),
    defined("admin.logs", "Read the logs", Admin, Nothing),
    defined("admin.settings", "Change the system's settings", Admin, Nothing),
    defined("admin.power", "Shut down and restart the computer", Admin, Nothing),
    defined("admin.printers", "Administer printers", Admin, Nothing),
    defined("admin.hardware", "Drive the computer's fans, LEDs and lights", Admin, Nothing),
    defined("admin.time", "Set the computer's clock", Admin, Nothing),
    defined("admin.users-files", "Reach every person's files", Admin, Nothing),
    reserved("devices.usb", "Use a USB device directly", FirstUse, "1.6"),
    reserved("devices.camera", "Use a camera", FirstUse, "1.6.6"),
    reserved("devices.microphone", "Record sound", FirstUse, "1.7"),
    reserved("devices.bluetooth", "Use Bluetooth devices", FirstUse, "1.6.5"),
    reserved("devices.scanner", "Use a scanner directly", FirstUse, "1.7.1"),
    reserved("devices.gpu-compute", "Compute on the GPU or NPU without a window", AtInstall, "1.6"),
    reserved("devices.hardware", "Drive hardware directly, as a driver", Admin, "1.8"),
    // Until bundled lists what a person installed: a yes would give nothing.
    reserved("fonts", "List the fonts you installed", AtUse, "1.5.2"),
    reserved(
        "shortcuts.global",
        "Use its own keyboard shortcuts while another app is in front",
        FirstUse,
        "1.5",
    ),
    reserved("background", "Keep running when its windows are closed", AtInstall, "1.6"),
    reserved("location", "Know where the computer is", FirstUse, "1.6"),
    reserved("contacts", "Use your contacts", FirstUse, "1.5.6"),
    reserved("calendar", "Use your calendars", FirstUse, "1.5.6"),
    reserved("reminders", "Use your reminders", FirstUse, "1.5.6"),
    reserved("mail", "Use your mail", FirstUse, "1.5.6"),
    reserved("ai.ask", "Ask the local assistant", FirstUse, "1.10"),
];

/// What `request` asks for, in words, sorted: `NAME=read` or
/// `NAME=read-write` for each folder, the ID of each app; none for a
/// permission that takes nothing more. Ports are not words: they are
/// given at install, with the permission.
#[must_use]
pub fn words(request: &Request) -> Vec<String> {
    let mut words: Vec<String> =
        request.folders.iter().map(|(name, access)| format!("{name}={}", access.word())).collect();
    words.extend(request.apps.iter().map(|id| id.0.clone()));
    words.sort();
    words.dedup();
    words
}

/// What a permission given with `words` lets the app do, as the prompts
/// say it after "asks to:".
#[must_use]
pub fn phrase(permission: &Permission, request: Option<&Request>, words: &[String]) -> String {
    let folders = |shared: bool| {
        let each: Vec<String> = words
            .iter()
            .filter_map(|w| {
                let (name, access) = w.split_once('=')?;
                let what = if access == "read-write" { "read and change it" } else { "read it" };
                Some(if shared {
                    format!("the folder /shared/{name}, to {what}")
                } else {
                    format!("your {name} folder, to {what}")
                })
            })
            .collect();
        format!("use {}", each.join(", and "))
    };
    match permission.name {
        "files.folder" if !words.is_empty() => folders(false),
        "files.shared" if !words.is_empty() => folders(true),
        "files.app-data" if !words.is_empty() => {
            format!("read the private data of {}", words.join(", "))
        }
        "keyring.shared" => {
            "use every secret in your keyring: your tokens and passphrases, and other apps'".into()
        }
        YOUR_ACCESS => "run with everything you can reach, without a sandbox".into(),
        "network.listen" if request.is_some_and(|r| !r.ports.is_empty()) => {
            let ports: Vec<String> =
                request.map_or(&[][..], |r| &r.ports).iter().map(ToString::to_string).collect();
            format!("accept connections on ports {}", ports.join(", "))
        }
        _ => {
            let mut chars = permission.lets.chars();
            let first = chars.next().map_or_else(String::new, |c| c.to_lowercase().to_string());
            first + chars.as_str()
        }
    }
}

/// The permission `name`, if the list has it.
pub fn find(name: &str) -> Option<&'static Permission> {
    LIST.iter().find(|p| p.name == name)
}

/// Your folders, which `files.folder` names: those every home has.
pub const PERSONAL_FOLDERS: &[&str] =
    &["documents", "downloads", "desktop", "development", "music", "pictures", "videos"];
