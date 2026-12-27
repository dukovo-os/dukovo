// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An AI client finds files and works on them through Atlas (ADRs 1266 and
//! 1268). The first boot sets the machine up as atlas-files' does.
//!
//! In the second boot alice starts `window-test mcp files` in her terminal,
//! which is one client. It asks for Atlas, and its first look at a folder
//! starts Atlas with no window. Each look at her files and each change has a
//! card. She declines a copy, and nothing is copied. She lets the client
//! throw a file away, find it in the Trash and put it back. Each other action
//! has its turn: the drives, a new folder, another name, a move, the details,
//! a ZIP, a script that is not started, and a search. Last it makes the copy.
//! The client itself looks on the disk for each.
//!
//! What only shows a file has no card, and opens a window of Atlas behind
//! her terminal. There she undoes the client's copy with Ctrl+Z, as a copy
//! of her own.
//!
//! Then the client is hostile. It starts an Atlas of its own, for which the
//! call is refused, and listens where Atlas would, where it hears nothing of
//! a call and is not taken for Atlas. authd starts Atlas then, and nobody
//! else can answer that call.
//!
//! Not checked here: what the cards say, as the screens are pixels; the
//! tests of Atlas hold their words.

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_actions::{ALLOW, REFUSE};
use super::session_prompts::{heard, next_terminal, on_the_card};
use super::session_sign_in::powers_off;
use crate::screen::Image;

/// The test.
pub const CASE: Case = Case {
    name: "atlas-client",
    about: "an AI client uses Atlas (ADRs 1266, 1268): its first look at a folder starts Atlas with no window, each look at the person's files and each change asks on a card, a copy that is declined copies nothing, a file goes into the Trash, is found there and comes back, every other action does what it says and a script is not started, and a file is shown in a window that opens behind the terminal, where the person undoes the client's copy; a call for an Atlas that the client started itself is refused, and a program that listens where Atlas would hears nothing and is not taken for it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }],
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: uses_atlas }),
};

/// The share of the screen, in percent, that a window which opens changes at
/// the least, and that two pictures with no other window differ by at the
/// most.
const A_WINDOW: usize = 5;
const NO_WINDOW: usize = 2;

/// How long a window may take to show, and how long one that is not to come
/// is waited for.
const OPENS_WITHIN: Duration = Duration::from_secs(30);
const WOULD_OPEN: Duration = Duration::from_secs(5);

/// How long a window that comes to the front may take to have the keyboard.
const COMES_FORWARD: Duration = Duration::from_secs(3);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

/// The share of the pixels that differ between two pictures, in percent.
fn differ(before: &Image, after: &Image) -> usize {
    let all = before.width * before.height;
    let differ = (0..before.height)
        .flat_map(|y| (0..before.width).map(move |x| (x, y)))
        .filter(|&(x, y)| before.pixel(x, y) != after.pixel(x, y))
        .count();
    differ * 100 / all.max(1)
}

/// Waits for the client's line that it is about to call `action`, answers
/// the card with `keys`, and waits for the line `then`.
fn asked(vm: &mut Vm, action: &str, keys: &[&str], then: &str) -> Result<(), String> {
    heard(vm, &format!("mcp: asks {action}"))?;
    on_the_card(vm, keys)?;
    heard(vm, &format!("mcp: {then}"))
}

fn uses_atlas(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    // Taken before the client starts, whose cards for Atlas come one right
    // after another.
    std::thread::sleep(WOULD_OPEN);
    let before = vm.screenshot()?;
    vm.type_text(
        "mkdir -p helper/into; echo one > helper/one.txt; echo two > helper/two.txt; \
         echo touch ~/helper/ran > helper/run.sh; chmod +x helper/run.sh; clear; \
         /system/tests/posix/window-test mcp files &\n",
    )?;
    heard(vm, "mcp: asks for files")?;
    // The client's card, and the app's.
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: may use Atlas")?;

    asked(vm, "files.at", ALLOW, "found the folder")?;
    asked(vm, "files.list", ALLOW, "listed the folder")?;
    asked(vm, "files.copy", REFUSE, "was declined, and nothing is copied")?;
    asked(vm, "files.trash", ALLOW, "threw the file away")?;
    asked(vm, "files.trashed", ALLOW, "found it in the Trash")?;
    asked(vm, "files.put-back", ALLOW, "put it back")?;
    asked(vm, "files.drives", ALLOW, "read the drives")?;
    asked(vm, "files.new-folder", ALLOW, "made a folder")?;
    asked(vm, "files.rename", ALLOW, "renamed the file")?;
    asked(vm, "files.move", ALLOW, "moved the file")?;
    asked(vm, "files.details", ALLOW, "read the details")?;
    asked(vm, "files.compress", ALLOW, "packed the folder")?;
    heard(vm, "mcp: asks files.at")?;
    on_the_card(vm, ALLOW)?;
    asked(vm, "files.open", ALLOW, "could not start a script")?;
    asked(vm, "files.search", ALLOW, "found the file again")?;
    asked(vm, "files.copy", ALLOW, "copied the file")?;
    std::thread::sleep(WOULD_OPEN);
    let after = vm.screenshot()?;
    let changed = differ(&before, &after);
    if changed > NO_WINDOW {
        return Err(format!("{changed} % of the screen changed, as if a window had opened"));
    }

    vm.type_text("touch go-show\n")?;
    heard(vm, "mcp: showed the file")?;
    let until = Instant::now() + OPENS_WITHIN;
    while differ(&after, &vm.screenshot()?) < A_WINDOW {
        if Instant::now() > until {
            return Err("no window of Atlas shows".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    // Atlas is the first on the taskbar.
    vm.press(&["meta_l-1"])?;
    std::thread::sleep(COMES_FORWARD);
    vm.press(&["ctrl-z"])?;
    heard(vm, "mcp: saw the person undo the copy")?;

    heard(vm, "mcp: was told no of an Atlas of its own")?;
    // The only one that may answer in place of the one that poses.
    heard(vm, "authd: alice started the system's atlas for an AI client in screen session ")?;
    heard(vm, "mcp: was not taken for Atlas")?;
    powers_off(vm)
}
