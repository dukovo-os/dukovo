// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Launchers that an app adds to the menus, each with the person's yes
//! (ADR 1408), by the keyboard. The app is window-test's `library`, which
//! says what the window server tells it in a file of its own data, where a
//! program that runs as root passes it on to the log.
//!
//! The first boot sets the machine up as desktop-start's does, and alice
//! installs the app. In the second she runs it from a terminal. It asks for
//! a launcher, a card asks her, and she allows it. The Super menu then
//! finds it by its name, and Enter starts the app for that launcher. She
//! refuses another one, which the app is told and no menu has.
//!
//! The line of the launcher's own menu that removes it asks, and Enter says
//! yes, while the app does not run. The app is told so the next time it
//! runs, and only then: after that it has no launcher, and hears of none.
//!
//! What the card, the menus and the dialog draw is their own tests'.

use super::super::*;
use super::desktop_start::{PANEL_SHOWS, alice_has_a_desktop, prepare_untouched, search, start};
use super::desktop_windows::CARD_AND_TABLET;
use super::help_session::as_root;
use super::session_prompts::{heard, on_the_card, terminal};
use super::session_sign_in::{DISKS, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "added-launchers",
    about: "launchers that an app adds to the menus (ADR 1408): alice runs an app that asks for one, allows it on a card, and the Super menu finds and starts it, the app in its sandbox with the launcher's ID; one that she refuses is in no menu; she removes the first from its menu while the app does not run, and the app is told so once, the next time it runs",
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
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: adds }),
};

/// The app's command, a script beside the program it runs.
const APP: &str = "#!/bin/sh\\nexec $(dirname $0)/window-test library \"$@\"\\n";

/// What its manifest asks for and says, for `sed` to put in the place of no
/// permissions.
const ASKS: &str = "\"permissions\": {\"display\": {\"need\": \"required\"}}, \"entries\": \
                    {\"added_launchers\": {\"program\": \"library\", \"arguments\": [\"open\", \
                    \"{id}\"]}}";

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle new org.example.library library > /dev/null; cp \
             /system/tests/posix/window-test library/bin/; printf '{APP}' > library/bin/library; \
             chmod 755 library/bin/library; sed -i 's/\"permissions\": {{}}/{ASKS}/' \
             library/manifest.json; bundle pack library -o library.dkv > /dev/null; bundle \
             install --yes library.dkv | tail -1; rm -r library library.dkv"
        ),
    )?;
    vm.expect_screen(&["installed org.example.library 0.1.0, for you"])?;
    unlock(vm)?;
    powers_off(vm)
}

fn adds(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;
    let relays = as_root(
        "/system/tests/posix/window-test relays library /users/.app-data/1000/library/said",
    );
    vm.type_text(&format!("{relays} > /dev/null 2>&1 &\n"))?;

    vm.type_text("bundle run org.example.library add maps Maps\n")?;
    heard(vm, "library: knows its launchers")?;
    heard(vm, "library: asks for maps")?;
    // The button that says no has the keyboard.
    on_the_card(vm, &["left", "ret"])?;
    heard(vm, "library: has added maps")?;
    start(vm, alice, "maps")?;
    heard(vm, "library: is started for maps")?;
    heard(vm, "library: has maps")?;
    heard(vm, "library: knows its launchers")?;

    vm.type_text("bundle run org.example.library add news News\n")?;
    heard(vm, "library: asks for news")?;
    on_the_card(vm, &["ret"])?;
    heard(vm, "library: is refused news: Declined")?;
    is_in_the_menus(vm, "maps", true)?;
    is_in_the_menus(vm, "news", false)?;

    removes_maps(vm)?;
    is_in_the_menus(vm, "maps", false)?;
    vm.type_text("bundle run org.example.library\n")?;
    heard(vm, "library: is told that maps is gone")?;
    heard(vm, "library: knows its launchers")?;
    let told = vm.cursor;
    vm.type_text("bundle run org.example.library\n")?;
    heard(vm, "library: knows its launchers")?;
    if vm.log().get(told..vm.cursor).is_some_and(|said| said.contains("maps")) {
        return Err("the app was told of its launcher again".to_owned());
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Checks whether the launcher `word` of the app's is among those that the
/// desktop shows alice.
fn is_in_the_menus(vm: &mut Vm, word: &str, is: bool) -> Result<(), String> {
    // A line starts with `launcher`, a tab and the ID.
    vm.type_text(&format!(
        "logger menus-{word} $(printf 'launchers\\t1000\\n' | nc -U /system/live/bundled/socket | \
         grep -c '^launcher.org.example.library/{word}')\n"
    ))?;
    vm.expect(&format!("alice: menus-{word} {}\n", u8::from(is)))
}

/// Removes the launcher from its menu in the Super menu.
fn removes_maps(vm: &mut Vm) -> Result<(), String> {
    search(vm, "maps")?;
    vm.press(&["shift-f10"])?;
    std::thread::sleep(PANEL_SHOWS);
    // The last line is "Edit this menu", and the one before it removes.
    for key in ["end", "up", "ret"] {
        vm.press(&[key])?;
    }
    std::thread::sleep(PANEL_SHOWS);
    vm.press(&["ret"])?;
    std::thread::sleep(PANEL_SHOWS);
    Ok(())
}
