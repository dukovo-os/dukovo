// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's command line, and the requests that make it (ADR 0961).
//!
//! [`kernel_line`] is what the stub does: the request's `before`, the words
//! `loader=dukovo` and `image=<version>`, the image's `.flags` unless the
//! request leaves them out, then `after`. The builders make the request for
//! each way the boot manager starts an image, so that the boot manager and the
//! tests share one definition of the order. It is the order of `dukovo_start`
//! in `image/grub/menu.cfg` for an installed system, and of
//! `image/grub/live.cfg.in` for the stick, which the BIOS menus still use: the
//! `command_line_order` test holds the two to each other.
//!
//! GRUB splits what a variable holds into words and puts one space between
//! them, so empty parts leave no gap; the same holds here. The test image's
//! start has no builder: its request is [`Request::default`] and its flags are
//! the machine's own, written into the image.
//!
//! If a kernel does not get the flags a start meant, read the kernel's
//! command line in its first log line (`Command line:`) and compare it with
//! these builders' output.

use alloc::format;
use alloc::string::String;

use crate::request::Request;

/// The word the stub adds to say which boot loader started the kernel;
/// Spark reads it.
pub const LOADER_WORD: &str = "loader=dukovo";

/// The kernel's command line for `request` and an image whose `.flags` are
/// `flags` and whose `.about` version is `version`: the request's `before`,
/// `loader=dukovo` and `image=<version>` (left out without a version), the
/// image's flags unless the request leaves them out, then the request's
/// `after`, joined by single spaces with no empty parts.
///
/// `loader=` and `image=` come at the end of `before` so that they stay ahead
/// of a lone `--`, after which the kernel's words are a program's arguments.
pub fn kernel_line(request: &Request, flags: &str, version: Option<&str>) -> String {
    let mut line = String::new();
    push_words(&mut line, &request.before);
    push_words(&mut line, LOADER_WORD);
    if let Some(version) = version {
        push_words(&mut line, &format!("image={version}"));
    }
    if request.image_flags {
        push_words(&mut line, flags);
    }
    push_words(&mut line, &request.after);
    line
}

/// Adds the words of `text` to `line`, each after a single space unless it is
/// the first.
fn push_words(line: &mut String, text: &str) {
    for word in text.split_ascii_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
}

/// The words of every part, in order, joined by single spaces.
fn words(parts: &[&str]) -> String {
    let mut line = String::new();
    for part in parts {
        push_words(&mut line, part);
    }
    line
}

/// What starts a slot's system: the usual start, a fallback, startup trouble
/// and the troubleshooting entries.
#[derive(Clone, Copy, Debug)]
pub struct SlotStart<'a> {
    /// The entry's first word: `fallback=<slot>`, `startup-trouble`,
    /// `essentials`, `no-desktop`, `firmware-from=<slot>`, or empty.
    pub word: &'a str,
    /// The root's Btrfs UUID.
    pub root: &'a str,
    /// The slot, `a` or `b`.
    pub slot: &'a str,
    /// Whether the startup screen shows in place of the kernel's log
    /// (`quiet`).
    pub quiet: bool,
    /// The console's flag, such as `console=ttyS0`, or empty.
    pub console: &'a str,
    /// The machine's own kernel flags.
    pub machine_flags: &'a str,
}

/// A slot's system, started as `dukovo_start` starts it: the entry's word,
/// the root, the slot, `panic=10` so that a machine nobody is at restarts
/// itself, `quiet` and the console's flag, then the slot's own flags (the
/// image's), then the machine's.
pub fn slot_start(start: &SlotStart<'_>) -> Request {
    let root = format!("root=UUID={}", start.root);
    let slot = format!("slot={}", start.slot);
    let quiet = if start.quiet { "quiet" } else { "" };
    Request {
        before: words(&[start.word, &root, &slot, "panic=10", quiet, start.console]),
        after: words(&[start.machine_flags]),
        ..Request::default()
    }
}

/// A try of changes bisect, as `dukovo_start` starts a `given` one: `trial=`
/// and its number, the root, the slot and `panic=10`, then the options the try
/// names, in place of the console's flag, the slot's flags and the machine's.
pub fn trial_start(number: &str, root: &str, slot: &str, options: &str) -> Request {
    let (trial, root, slot) =
        (format!("trial={number}"), format!("root=UUID={root}"), format!("slot={slot}"));
    Request {
        before: words(&[&trial, &root, &slot, "panic=10", options]),
        image_flags: false,
        ..Request::default()
    }
}

/// Rescue: the live image's own flags (`live`), then `rescue=` and the root,
/// the console's flag and the machine's flags.
pub fn rescue_start(root: &str, console: &str, machine_flags: &str) -> Request {
    let rescue = format!("rescue={root}");
    Request { after: words(&[&rescue, console, machine_flags]), ..Request::default() }
}

/// An entry of the install stick or DVD: the live image's own flags (`live`),
/// then the entry's words, `console-sign-in=off` and the flags `ob` gave the
/// image.
pub fn stick_start(entry_words: &str, image_cmdline: &str) -> Request {
    Request {
        after: words(&[entry_words, "console-sign-in=off", image_cmdline]),
        ..Request::default()
    }
}

#[cfg(test)]
mod tests;
