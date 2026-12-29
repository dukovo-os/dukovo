// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders of another computer in Atlas (ADR 1231), and remote-files(8)
//! against the servers of the system itself. The first boot sets the machine
//! up as atlas-files' does.
//!
//! In the second boot another machine is on the same network, from the test
//! image: nastest (userspace/posix/nastest.c) names it nas and has it share a
//! folder with Windows computers and over NFS, and let people in by SSH.
//! Atlas finds it on the page Network. Alice opens it, is asked who she is,
//! mistypes the password and then does not, and pastes a file into the shared
//! folder. By its SSH address she meets a computer that is new: Enter is no
//! yes to its key, which is written down only after she said that it is the
//! same, and is the one that the computer has. A terminal that signs in there
//! asks for the password alone. NFS asks her nothing. What she writes in each
//! way is dana's on the other machine, whole.
//!
//! The places that she kept are in a file without a password, the passwords
//! are in her keyring, and root sees none of hers.
//!
//! Then the other machine stands still. Atlas, which was about to read the
//! folder again, goes elsewhere and works there, and what waits for the
//! computer ends with an error. When it goes on, the folder is back. After
//! alice signed out and in, the first look into the folder connects to it,
//! and nobody is asked.

use super::super::*;
use super::atlas_files::{comes_up, goes_to, keys, on_the_disk, opens_atlas, to_the_terminal};
use super::desktop_glance::changed;
use super::desktop_start::{alice_has_a_desktop, boot_untouched, has_a_desktop};
use super::help_session::as_root;
use super::session_prompts::{alice_signs_in, next_terminal, rest_of_line, terminal};
use super::session_sign_in::powers_off;

/// What the other machine runs.
const PEER_CMDLINE: &str =
    "lockdep -- --services --posix --names --network --firewall /system/tests/posix/nastest";

/// The test.
pub const CASE: Case = Case {
    name: "atlas-network",
    about: "folders of another computer in Atlas (ADR 1231), with a second machine from the test image: it is found, opened after a wrong password and the right one, and a file is pasted there; a new computer's SSH key counts only once it was said to be right; what alice writes by SMB, SSH and NFS is whole and dana's; the places are kept without a password, which the keyring has, and are hers alone; while the other machine stands still Atlas works elsewhere and a look ends with an error; after the next sign-in the folder is there and asks nothing",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // A hub joins this machine's card, the cable and QEMU's user network,
    // which gives both machines their addresses and is then taken off
    // ([`on_their_own`]).
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
        "-device",
        "virtio-tablet-pci,display=gpu0",
        "-netdev",
        "user,id=user0",
        "-netdev",
        "hubport,id=port0,hubid=0,netdev=user0",
        "-netdev",
        CABLE[0],
        "-netdev",
        "hubport,id=port1,hubid=0,netdev=cable",
        "-netdev",
        "hubport,id=hub0,hubid=0",
        "-device",
        "virtio-net-pci,netdev=hub0,mac=52:54:00:12:34:b0",
        PEER,
        PEER_CMDLINE,
        "-netdev",
        CABLE[1],
        "-device",
        "virtio-net-pci,netdev=cable,mac=52:54:00:12:34:b1",
    ],
    script: boot_untouched,
    disks: &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }],
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: visits }),
};

/// dana's passwords there: for Windows file sharing, and to sign in.
const SHARING: &str = "beyond the mirror";
const PASSWORD: &str = "painted roses";

/// The shared folder in each of the three ways.
const BY_SMB: &str = "/network/nas/media";
const BY_SSH: &str = "/network/dana@nas:/users/media";
const BY_NFS: &str = "/network/nas:/media";

/// How long the screen is the same once the other machine has answered: it
/// is looked for by two names, of which the first takes 4 s, as no name
/// server is there to answer, and shows a sheet for each answer.
const ANSWERED: Duration = Duration::from_secs(7);

/// How long Atlas may look for the other machine before it asks who she is.
const CONNECTED: Duration = Duration::from_secs(30);

/// How long Atlas may take for what has nothing to do with a computer that
/// does not answer, with the time that a test's keys take.
const ELSEWHERE: Duration = Duration::from_secs(25);

/// The most seconds that a program waits for one: 20 for a call, and those
/// of the look that finds it gone.
const GIVES_UP: u64 = 30;

fn visits(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text(
        "mkdir w; for way in smb ssh nfs; do echo written by $way >w/by-$way.txt; done; \
         logger made $?\n",
    )?;
    vm.expect("alice: made 0")?;
    let key = nas_is_on(vm)?;

    opens_atlas(vm, alice)?;
    is_found(vm)?;
    by_ssh(vm, &key)?;
    by_nfs(vm)?;
    is_hers_alone(vm)?;
    stands_still(vm)?;
    is_there_again(vm, alice)?;

    let nas = vm.peer()?;
    let code = program_line(nas, "(/system/tests/posix/nastest) exited with code ")?;
    if code != "0x0" {
        return Err(format!("nastest failed ({code})"));
    }
    powers_off(vm)
}

/// Starts the other machine: its host key, once it lets alice in.
fn nas_is_on(vm: &mut Vm) -> Result<String, String> {
    vm.boot_peer()?;
    let nas = vm.peer()?;
    nas.expect("Boot complete.")?;
    // The command that says it stands in the log before.
    nas.expect("spark[1]: nastest: its key ")?;
    let key = rest_of_line(nas)?;
    nas.expect("nastest: ready for alice")?;
    Ok(key)
}

/// Takes QEMU's user network off the hub, once both machines have their
/// addresses from it: it takes what they send to each other for its own, and
/// resets their connections in the other's name.
fn on_their_own(vm: &mut Vm) -> Result<(), String> {
    vm.monitor("set_link user0 off")
}

/// Waits until the screen was the same for as long as an answer of the other
/// machine may take.
fn answers(vm: &mut Vm) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(60);
    let mut last = vm.screenshot()?;
    let mut since = Instant::now();
    while since.elapsed() < ANSWERED {
        if Instant::now() >= until {
            return Err("the other machine does not answer, or the screen never rests".into());
        }
        std::thread::sleep(Duration::from_millis(500));
        let now = vm.screenshot()?;
        // A caret may blink meanwhile.
        if changed(&last, &now) > 0 {
            (last, since) = (now, Instant::now());
        }
    }
    Ok(())
}

/// Waits until the sheet that came up no longer says that it connects. It
/// stands still meanwhile: for as long as the name server, which is off the
/// hub, is waited for.
fn connected(vm: &mut Vm) -> Result<(), String> {
    let until = Instant::now() + CONNECTED;
    let connects = vm.screenshot()?;
    // One that came to its answer sooner does not change any more.
    while Instant::now() < until && changed(&connects, &vm.screenshot()?) == 0 {
        std::thread::sleep(Duration::from_millis(500));
    }
    answers(vm)
}

/// Network shows the computer. Enter opens it, and it asks who she is: her
/// own name stands there, and the password has the keyboard.
fn is_found(vm: &mut Vm) -> Result<(), String> {
    let finds = "[ $(discover _smb._tcp _sftp-ssh._tcp | grep -c '^nas ') = 2 ]";
    on_the_disk(vm, "found", finds, "echo nas")?;
    on_their_own(vm)?;
    goes_to(vm, "~/w")?;
    vm.type_text("by-smb")?;
    keys(vm, &["ctrl-c"])?;
    goes_to(vm, "network")?;
    vm.type_text("nas")?;
    comes_up(vm, |vm| vm.press(&["ret"]))?;
    connected(vm)?;
    keys(vm, &["shift-tab", "ctrl-a"])?;
    vm.type_text("dana\t")?;
    vm.type_text("not the password\n")?;
    answers(vm)?;
    vm.type_text(&format!("{SHARING}\n"))?;
    answers(vm)?;
    // Its folder has what it shares, which nobody deletes from here: with the
    // question, Enter would be a yes to it.
    vm.type_text("media")?;
    keys(vm, &["shift-delete", "ret"])?;
    answers(vm)?;
    keys(vm, &["ctrl-v"])?;
    let pasted = format!("cmp w/by-smb.txt {BY_SMB}/by-smb.txt");
    on_the_disk(vm, "pasted", &pasted, &format!("cat {BY_SMB}/hello.txt"))?;
    vm.expect("kept on the nas")?;
    // The address that she types is one to keep.
    goes_to(vm, "smb://nas/media")?;
    answers(vm)
}

/// The key of a computer that she has not met counts when she says so.
fn by_ssh(vm: &mut Vm, key: &str) -> Result<(), String> {
    goes_to(vm, "sftp://dana@nas")?;
    answers(vm)?;
    keys(vm, &["ret"])?;
    on_the_disk(vm, "refused", "[ ! -s .ssh/known_hosts ]", "ls /network")?;
    goes_to(vm, "sftp://dana@nas")?;
    answers(vm)?;
    keys(vm, &["tab", "ret"])?;
    answers(vm)?;
    vm.type_text(&format!("{PASSWORD}\n"))?;
    answers(vm)?;
    let copies = format!("cp w/by-ssh.txt {BY_SSH}/");
    on_the_disk(vm, "met", &copies, &format!("grep -c 'ssh-ed25519 {key}' .ssh/known_hosts"))?;
    match rest_of_line(vm)?.as_str() {
        "1" => {}
        _ => return Err(format!("known_hosts has not the key of the other machine, {key}")),
    }
    a_terminal_signs_in(vm)
}

/// Open in Terminal on the computer that she met: the terminal asks for the
/// password alone, and what she types then runs there.
fn a_terminal_signs_in(vm: &mut Vm) -> Result<(), String> {
    goes_to(vm, "network")?;
    vm.type_text("dana")?;
    comes_up(vm, |vm| vm.press(&["shift-f10"]))?;
    keys(vm, &["down", "down", "down"])?;
    comes_up(vm, |vm| vm.press(&["ret"]))?;
    answers(vm)?;
    vm.type_text(&format!("{PASSWORD}\n"))?;
    answers(vm)?;
    vm.type_text("logger she is in; exit\n")?;
    vm.peer()?.expect("dana: she is in")?;
    // It says how that ended, and closes at a key.
    keys(vm, &["ret"])
}

fn by_nfs(vm: &mut Vm) -> Result<(), String> {
    goes_to(vm, "nfs://nas/media")?;
    answers(vm)?;
    on_the_disk(vm, "attached", &format!("cp w/by-nfs.txt {BY_NFS}/"), "ls /network")
}

/// The file with the places has no password, the keyring has both, and root
/// has places of its own: none.
fn is_hers_alone(vm: &mut Vm) -> Result<(), String> {
    to_the_terminal(vm)?;
    vm.type_text(&format!(
        "f=.local/state/remote-files/places.json; logger \"she has $(ls /network | wc -l), \
         $(grep -o '\"address\"' $f | wc -l) kept, \
         $(grep -c -e mirror -e roses $f) open, $(keyring list | grep -c '^network ') sealed, \
         root has $({} | wc -l)\"\n",
        as_root("ls -A /network")
    ))?;
    vm.expect("alice: she has 3, 3 kept, 0 open, 2 sealed, root has 0")?;
    vm.press(&["alt-tab"])?;
    std::thread::sleep(ANSWERED);
    Ok(())
}

/// The other machine stops in the middle of everything, and goes on later.
fn stands_still(vm: &mut Vm) -> Result<(), String> {
    goes_to(vm, BY_SMB)?;
    // What was read is not kept for longer.
    std::thread::sleep(Duration::from_secs(6));
    vm.peer()?.monitor("stop")?;
    let begun = Instant::now();
    vm.press(&["f5"])?;
    goes_to(vm, "~/w")?;
    keys(vm, &["ctrl-shift-n"])?;
    vm.type_text("elsewhere\n")?;
    on_the_disk(vm, "elsewhere", "[ -d w/elsewhere ]", "ls w")?;
    if begun.elapsed() > ELSEWHERE {
        return Err(format!("Atlas worked elsewhere only after {:?}", begun.elapsed()));
    }

    to_the_terminal(vm)?;
    vm.type_text(&format!(
        "s=$(date +%s); cat {BY_SMB}/hello.txt; e=$?; logger ended $e after $(($(date +%s)-s))\n"
    ))?;
    vm.expect("alice: ended 1 after ")?;
    let took = rest_of_line(vm)?;
    if !took.parse::<u64>().is_ok_and(|took| took <= GIVES_UP) {
        return Err(format!("a computer that stands still was waited for {took} s"));
    }
    vm.peer()?.monitor("cont")?;
    vm.type_text(&format!("until cat {BY_SMB}/hello.txt; do sleep 1; done; logger it goes on\n"))?;
    vm.expect("alice: it goes on")
}

/// She signs out, and after the next sign-in a program looks into the folder.
fn is_there_again(vm: &mut Vm, alice: u64) -> Result<(), String> {
    comes_up(vm, |vm| vm.press(&["meta_l"]))?;
    vm.type_text("sign out")?;
    std::thread::sleep(ANSWERED);
    vm.press(&["ret"])?;
    vm.expect(&format!("sessiond: session {alice} ended: "))?;
    answers(vm)?;
    let (alice, _) = has_a_desktop(vm, alice_signs_in)?;
    terminal(vm, alice)?;
    vm.type_text(&format!(
        "logger \"again $(cat {BY_SMB}/hello.txt)\"; echo >{BY_SMB}/done.txt\n"
    ))?;
    vm.expect("alice: again kept on the nas")
}
