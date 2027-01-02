// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's Terminal in an app's window (ADR 1476), by an app of the
//! SDK, `dukui-test pane`, in a bundle that asks for `files.in-place` and
//! for `terminal`. The first boot sets the machine up, installs the app and
//! makes a folder that holds what some programs run as they come into one:
//! an `.envrc`, a `.git/config` that names a program, and a hook.
//!
//! In the second boot alice chooses the folder in the app and has it open
//! Terminal. She is asked once, and it opens by itself after her yes. Ctrl+`
//! takes her keys there, where her own shell is in the folder and outside of
//! the app's sandbox, and nothing that lies in the folder has run. A line that
//! the app puts at the prompt has not run until she presses Enter, and the app
//! hears that a command ended. Then the app is killed with SIGKILL while a
//! program of hers runs there: that goes on, in a window of its own. Of a
//! shell at its prompt nothing is left.
//!
//! Not checked here: that the app's picture of itself has nothing of it, and
//! where the keys go, which windowd's host tests hold.

use super::super::*;
use super::atlas_files::{goes_to, keys, opens_a_chooser};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, search};
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_actions::disk_with;
use super::dukui_window::{LABEL, VOLUME};
use super::help_session::as_root;
use super::session_prompts::{next_terminal, on_the_card};
use super::session_sign_in::powers_off;
use crate::app::OfTheTree;

/// The app.
const APP: &str = "org.example.pane";

/// The app's command. What the program says goes to the file `said` of the
/// app's data, which `window-test relays` passes on to the log.
const ENTRY: &str =
    "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" pane >>\"$HOME/said\" 2>&1\n";

/// The app's `bundle.toml`.
const SAYS: &str = r#"
id = "org.example.pane"
name = "Pane"
icon = "notes"

[permissions]
files.in-place = "Opens a prompt in your folders."
"terminal" = { why = "Shows a prompt beside your files." }
"#;

/// Makes the folder. Each of its traps writes a file that only it makes. The
/// folder in it shows in the chooser, where the list is then a stop for the
/// keys.
const MAKES: &[&str] = &[
    "mkdir -p w/yard && cd w/yard && git init -q . && mkdir src",
    "echo 'touch ~/ran-envrc' >.envrc",
    "git config core.fsmonitor 'touch ~/ran-fsmonitor; false'",
    "printf '#!/bin/sh\\ntouch ~/ran-hook\\n' >.git/hooks/post-checkout",
    "chmod +x .git/hooks/post-checkout; cd; echo \"made $?\"",
];

/// The folder.
const YARD: &str = "/users/alice/w/yard";

/// Allow it: the card has two buttons, and the keys start at the one that says
/// no.
const ALLOW: &[&str] = &["left", "ret"];

/// What a shell in a tab of Terminal is started with, and the line that looks
/// for it is not.
const SHELLS: &str = "[-]-lines-from ";

/// What the person types in Terminal's place waits this long after the keys
/// went there: a press counts only where what it goes to has been seen.
const SHOWS: Duration = Duration::from_secs(3);

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DESKTOP_PANE_FILES, ..dukui_files_disk(96 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-pane",
    about: "the system's Terminal in the window of an app of the SDK (ADR 1476): alice is asked once and it opens after her yes, with her own shell in the folder that the app has open, where no .envrc, no program that .git/config names and no hook has run; a line that the app puts at the prompt runs when she presses Enter, and the app hears that a command ended; when the app is killed a program that runs there goes on in a window of its own, and a shell at its prompt is gone",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "2G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: works }),
};

/// Makes the disk of the app's bundle.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    // The app has no commands folder: what it does is for its window alone.
    let folder = ctx.root.join("userspace/programs/dukui/dukui-test/src");
    disk_with(ctx, disk, path, OfTheTree { folder: &folder, says: SAYS }, ENTRY)
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    let install = format!("clear; bundle install --yes {VOLUME}/{APP}-0.1.0.dkv | tail -1");
    answer_prompt(vm, "$", &install)?;
    vm.expect_screen(&[&format!("installed {APP} 0.1.0, for you")])?;
    for line in MAKES {
        answer_prompt(vm, "$", &format!("clear; {line}"))?;
    }
    vm.expect_screen(&["made 0"])?;
    powers_off(vm)
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    let relays =
        as_root("/system/tests/posix/window-test relays pane /users/.app-data/1000/pane/said");
    vm.type_text(&format!("{relays} >/dev/null 2>&1 &\n"))?;

    opens_in_the_yard(vm)?;
    on_the_card(vm, ALLOW)?;
    says(vm, "terminal Open")?;
    enters(vm)?;
    std::thread::sleep(SHOWS);
    vm.keep_picture("open")?;
    her_shell_is_in_the_folder(vm)?;
    a_line_of_the_apps(vm)?;

    // What she left running is there when the app is not.
    vm.type_text("sleep 4242\n")?;
    std::thread::sleep(SHOWS);
    the_app_is_killed(vm)?;
    vm.keep_picture("goes-on")?;
    let sleeps = counted(vm, "sleeps", "^sleep 4242")?;
    if sleeps != "1" {
        return Err(format!("{sleeps} of the programs in the app's Terminal are left"));
    }

    // Of a shell that waits at its prompt nothing is.
    let before = counted(vm, "before", SHELLS)?;
    opens_in_the_yard(vm)?;
    says(vm, "terminal Open")?;
    enters(vm)?;
    the_app_is_killed(vm)?;
    let after = counted(vm, "after", SHELLS)?;
    if before != after {
        return Err(format!("of {before} shells there are {after} after the app was killed"));
    }
    powers_off(vm)
}

/// Waits for the line of the app.
fn says(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.expect(&format!("pane: {line}"))
}

/// Starts the app, chooses the folder and has it open Terminal there.
fn opens_in_the_yard(vm: &mut Vm) -> Result<(), String> {
    search(vm, "pane")?;
    vm.press(&["ret"])?;
    says(vm, "opens a window")?;
    std::thread::sleep(SHOWS);
    opens_a_chooser(vm)?;
    goes_to(vm, "~/w/yard")?;
    vm.keep_picture("chooses")?;
    keys(vm, &["tab", "tab", "ret"])?;
    says(vm, &format!("works in {YARD}"))?;
    keys(vm, &["ctrl-1"])?;
    says(vm, "terminal Opening")
}

/// Takes the keys from the app into its Terminal.
fn enters(vm: &mut Vm) -> Result<(), String> {
    std::thread::sleep(SHOWS);
    keys(vm, &["ctrl-grave_accent"])
}

fn her_shell_is_in_the_folder(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("logger \"in $PWD as $(id -un)\"\n")?;
    vm.expect(&format!("alice: in {YARD} as alice"))?;
    // The app hears that it ended, and not what it was.
    says(vm, "looks again")?;
    // Her home is not in the app's sandbox.
    vm.type_text("logger \"traps $(ls ~ | grep -c ^ran-), makes $(ls ~ | grep -c ^w$)\"\n")?;
    vm.expect("alice: traps 0, makes 1")
}

/// A line that the app puts at the prompt is there, and runs by her Enter.
fn a_line_of_the_apps(vm: &mut Vm) -> Result<(), String> {
    keys(vm, &["ctrl-f6"])?;
    keys(vm, &["ctrl-2"])?;
    says(vm, "line There")?;
    std::thread::sleep(SHOWS);
    vm.keep_picture("line")?;
    vm.skip_output();
    if vm.log().contains("alice: by-app") {
        return Err("the app's line ran before the person pressed Enter".to_owned());
    }
    keys(vm, &["ctrl-f6", "ret"])?;
    vm.expect("alice: by-app laid")
}

/// Kills the app from her other terminal, which is in front afterwards.
fn the_app_is_killed(vm: &mut Vm) -> Result<(), String> {
    // From the desktop's own terminal, a window of its own.
    keys(vm, &["alt-tab"])?;
    vm.type_text("clear; pkill -KILL -f 'dukui-test pane'; logger \"killed $?\"\n")?;
    vm.expect("alice: killed 0")?;
    // Terminal has a second to say what runs in it.
    std::thread::sleep(SHOWS);
    Ok(())
}

/// How many programs run whose command line has `what` in it, as the log has
/// it after `mark`.
fn counted(vm: &mut Vm, mark: &str, what: &str) -> Result<String, String> {
    vm.type_text(&format!("logger \"{mark} $(ps -eo args= | grep -c -e '{what}')\"\n"))?;
    vm.expect(&format!("alice: {mark} "))?;
    let from = vm.cursor;
    vm.expect("\n")?;
    Ok(vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use app_build::bundle::Bundle;

    use super::*;

    #[test]
    fn the_app_names_the_permissions_that_it_needs() {
        let bundle = Bundle::parse(SAYS).unwrap();
        assert_eq!(bundle.id, APP);
        let named: Vec<&str> = bundle.permissions.keys().map(String::as_str).collect();
        assert_eq!(named, ["files.in-place", "terminal"]);
    }
}
