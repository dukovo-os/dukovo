// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder in alice's home that she shares from Atlas with bob, who has the
//! other account of the machine. The first boot sets it up as desktop-start's
//! does.
//!
//! In the second boot bob is signed in at console 2, where he says after each
//! of her steps what he can do: nothing at first, as her home is closed. By
//! the Share sheet he may look into the folder, and still sees nothing else of
//! hers on the way to it, also of what is open to everybody by its own mode.
//! Then he may change it: alice can write to what he
//! makes there, and he can read what she pastes there, though only she could
//! before (ADR 1264). After she took him out he can do nothing again.
//!
//! The network gets the folder with an administrator's password, which turns
//! the server on too (ADR 1265). In the folder of everyone on the computer
//! (ADR 1234) alice deletes a file of bob's and brings it back, and it is his
//! as it was.
//!
//! Not checked here: how another computer opens the shared folder, which are
//! smbd's and atlas-network's.

use super::super::*;
use super::atlas_files::{SHOWS, goes_to, keys, on_the_disk, opens_atlas};
use super::desktop_start::{alice_has_a_desktop, boot_untouched};
use super::session_prompts::{CARD_SHOWS, next_terminal};
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, DISKS, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "atlas-sharing",
    about: "sharing a folder from Atlas: bob, at another console, can do nothing with a folder in alice's home, then look into it and at nothing beside it, then change it, with what each puts there open to the other (ADR 1264), and nothing again once she took him out; an administrator's password shares it on the network and turns the server on (ADR 1265); and in the folder of everyone here a file of bob's that alice deleted comes back as his (ADR 1234)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The firewall lets in the networks that the computer is on, so it has to
    // be on one.
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
        "-device",
        "virtio-tablet-pci,display=gpu0",
        "-netdev",
        "user,id=user0",
        "-device",
        "virtio-net-pci,netdev=user0",
    ],
    script: boot_untouched,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: shares }),
};

/// What bob's shell says of him, in its order: that he can read the shared
/// file, make one beside it that is called as the step is, read what alice
/// puts there later, look into her home, read a file there that is hers
/// alone and one whose mode lets everybody read it, and look into the folder
/// of both and into another one of hers.
const LOOKS: &str = "h=/users/alice; d=$h/w; can() { if \"$@\" >/dev/null 2>&1; then printf y; \
                     else printf n; fi; }; look() { logger \"$1 $(can cat $d/trip/plan.txt)$(can \
                     touch $d/trip/$1)$(can cat $d/trip/own.txt)$(can ls $h)$(can cat \
                     $d/own.txt)$(can cat $d/open.txt)$(can ls $d)$(can ls $h/other)\"; }";

fn shares(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text(
        "mkdir -p w/trip other; echo by alice >w/trip/plan.txt; echo her own >w/own.txt; \
         chmod 600 w/own.txt; echo open >w/open.txt; chmod 644 w/open.txt; \
         chmod 755 w other; logger made $?\n",
    )?;
    vm.expect("alice: made 0")?;
    bob_signs_in(vm)?;
    bob_can(vm, alice, "before", "nnnnnnnn")?;

    opens_atlas(vm, alice)?;
    with_bob(vm, alice)?;
    on_the_network(vm, alice)?;
    for_everyone(vm, alice)?;
    powers_off(vm)
}

/// Bob signs in at console 2, which stays on the screen.
fn bob_signs_in(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["ctrl-alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    answer_prompt(vm, "$", LOOKS)?;
    answer_prompt(vm, "$", "logger ready $?")?;
    vm.expect("bob: ready 0")
}

/// Has bob look, at his console, and goes back to alice's desktop. He is to
/// be able to do what has a `y` in `can`, in the order of [`LOOKS`].
fn bob_can(vm: &mut Vm, alice: u64, step: &str, can: &str) -> Result<(), String> {
    bob_runs(vm, alice, &format!("look {step}"), &format!("{step} {can}"))
}

fn bob_runs(vm: &mut Vm, alice: u64, line: &str, says: &str) -> Result<(), String> {
    vm.press(&["ctrl-alt-f2"])?;
    answer_prompt(vm, "$", line)?;
    vm.expect(&format!("bob: {says}\n"))?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Opens the Share sheet of the folder that is chosen, presses `first` one
/// after another, as each opens or closes a list, and then `then`. The keys are
/// those of the test `keys_alone_share_a_folder_and_take_it_back` of Atlas.
fn sheet(vm: &mut Vm, first: &[&str], then: &[&str]) -> Result<(), String> {
    keys(vm, &["shift-f10", "s", "ret"])?;
    keys(vm, first)?;
    vm.press(then)
}

fn with_bob(vm: &mut Vm, alice: u64) -> Result<(), String> {
    goes_to(vm, "~/w")?;
    vm.type_text("trip")?;
    // Bob is the first who can be added.
    sheet(vm, &["spc", "ret"], &["tab", "tab", "tab", "ret"])?;
    on_the_disk(vm, "shared", "getfacl w/trip | grep -q ^user:bob:r-x", "echo to look")?;
    bob_can(vm, alice, "looks", "ynnnnnnn")?;

    sheet(vm, &["down", "down", "ret"], &["tab", "tab", "tab", "ret"])?;
    on_the_disk(vm, "open", "getfacl w/trip | grep -q ^user:bob:rwx", "echo to change")?;
    vm.type_text("own")?;
    keys(vm, &["ctrl-c"])?;
    goes_to(vm, "~/w/trip")?;
    keys(vm, &["ctrl-v"])?;
    on_the_disk(vm, "pasted", "cmp w/own.txt w/trip/own.txt", "echo hers")?;
    bob_can(vm, alice, "changes", "yyynnnnn")?;
    on_the_disk(vm, "both", "echo hers >>w/trip/changes", "stat -c %U w/trip/changes")?;
    vm.expect("bob")?;

    goes_to(vm, "~/w")?;
    vm.type_text("trip")?;
    sheet(vm, &["down", "end", "ret"], &["tab", "tab", "ret"])?;
    on_the_disk(vm, "closed", "! getfacl . w w/trip | grep -q ^user:bob", "echo again")?;
    bob_can(vm, alice, "after", "nnnnnnnn")
}

/// The folder is still the one that is chosen.
fn on_the_network(vm: &mut Vm, alice: u64) -> Result<(), String> {
    sheet(vm, &["tab", "spc"], &["tab", "ret"])?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    std::thread::sleep(CARD_SHOWS);
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    on_the_disk(
        vm,
        "served",
        "share | grep -q '^trip  */users/alice/w/trip  *read-only'",
        "echo $(share | grep -c '^Sharing is on') $(share here)",
    )?;
    vm.expect("1 trip")
}

fn for_everyone(vm: &mut Vm, alice: u64) -> Result<(), String> {
    let note = "/shared/everyone/note.txt";
    bob_runs(vm, alice, &format!("echo by bob >{note}; logger left $?"), "left 0")?;
    goes_to(vm, "/shared/everyone")?;
    vm.type_text("note")?;
    keys(vm, &["delete"])?;
    on_the_disk(vm, "gone", &format!("[ ! -e {note} ]"), &format!("trash --list | grep -c {note}"))?;
    vm.expect("1")?;
    keys(vm, &["ctrl-z"])?;
    let changes = format!("echo and alice >>{note}");
    on_the_disk(vm, "back", &format!("[ -e {note} ] && {changes}"), &format!("stat -c %U {note}"))?;
    vm.expect("bob")
}
