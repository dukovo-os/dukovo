// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `boot/grub/start.env`: the machine's start settings (design 3.5.2).
//!
//! The file is a GRUB environment block that `boot-setup` and `ob` write
//! whole. A block that is missing, is not GRUB's, or holds a value the boot
//! manager cannot use is one case, [`Settings::decode`] returning `None`, and
//! the plan then says so on the menu.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use slots::envblock;

/// The most extra entries a test image's menu has.
pub const MAX_EXTRAS: usize = 4;

/// The longest timeout a block may ask for, in seconds, so that a damaged
/// value cannot hold a machine at its menu for hours.
const MAX_TIMEOUT: u32 = 3600;

/// What the files on a partition start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An installed system's EFI system partition.
    Installed,
    /// An install stick or DVD.
    Live,
    /// A boot test's image.
    Tests,
}

/// Which entry of the stick's menu starts when nobody chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveDefault {
    /// The installer.
    Install,
    /// The live console.
    Try,
}

/// A test image's extra entry: the disk check's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extra {
    /// The entry's title.
    pub title: String,
    /// The kernel words it adds after the image's flags.
    pub flags: String,
}

/// What `start.env` holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `start_kind`.
    pub kind: Kind,
    /// `start_root`: the root's Btrfs UUID. Empty on a stick.
    pub root: String,
    /// `start_console`: ` console=ttyS0` or empty.
    pub console: String,
    /// `start_cmdline`: the machine's own flags.
    pub cmdline: String,
    /// `start_timeout`: the menu's timeout in seconds.
    pub timeout: u32,
    /// `start_default`, for a stick.
    pub default: LiveDefault,
    /// `start_extra1_title` and `start_extra1_flags`, and the three after.
    pub extras: Vec<Extra>,
    /// `start_speech`: whether the menu speaks from the start (design 1.2
    /// step 1c, 2). `on`, or off when absent; any other value is off, as
    /// speech is never a reason to call the whole block missing.
    pub speech: bool,
}

impl Settings {
    /// What the plan goes by when a stick or a test image has no block: the
    /// installer, no extra entries and a timeout that shows the menu.
    #[must_use]
    pub fn fallback(kind: Kind) -> Settings {
        Settings {
            kind,
            root: String::new(),
            console: String::new(),
            cmdline: String::new(),
            timeout: 10,
            default: LiveDefault::Install,
            extras: Vec::new(),
            speech: false,
        }
    }

    /// The settings a block holds, if it is whole: GRUB's signature, a kind
    /// this reads, a root for an installed system, a timeout in digits, and
    /// a title for every extra entry that has flags.
    #[must_use]
    pub fn decode(block: &[u8]) -> Option<Settings> {
        let variables = envblock::parse(block)?;
        let get = |name: &str| envblock::get(&variables, name);
        let kind = match get("start_kind")? {
            "installed" => Kind::Installed,
            "live" => Kind::Live,
            "tests" => Kind::Tests,
            _ => return None,
        };
        let root = String::from(get("start_root").unwrap_or(""));
        if kind == Kind::Installed && root.is_empty() {
            return None;
        }
        let timeout = get("start_timeout")?;
        let timeout = timeout
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| timeout.parse::<u32>().ok())
            .flatten()
            .filter(|&seconds| seconds <= MAX_TIMEOUT)?;
        let default = match get("start_default") {
            None | Some("" | "install") => LiveDefault::Install,
            Some("try") => LiveDefault::Try,
            Some(_) => return None,
        };
        let mut extras = Vec::new();
        for number in 1..=MAX_EXTRAS {
            let flags = get(&format!("start_extra{number}_flags")).unwrap_or("");
            match get(&format!("start_extra{number}_title")) {
                Some(title) if !title.is_empty() => {
                    extras.push(Extra { title: String::from(title), flags: String::from(flags) });
                }
                _ if flags.is_empty() => {}
                _ => return None,
            }
        }
        Some(Settings {
            kind,
            root,
            console: String::from(get("start_console").unwrap_or("")),
            cmdline: String::from(get("start_cmdline").unwrap_or("")),
            timeout,
            default,
            extras,
            speech: get("start_speech") == Some("on"),
        })
    }
}
