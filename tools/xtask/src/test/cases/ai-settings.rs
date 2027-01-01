// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An AI client finds, reads and changes settings, each step as the person
//! allows it (ADRs 1271 and 1272). The client is a script in alice's terminal,
//! as in ai-desktop, and what is asked is found by what the screen reader says.
//! No window of Settings is open while the client works.
//!
//! - It finds the taskbar's size with no question, and reads whether the
//!   magnifier is on once alice allows it, on a card that calls the setting
//!   what its page calls it.
//! - It sets two settings by one call, which one card asks about with a line
//!   for each. Alice ticks "Don't ask again", and the next change has no card.
//! - Motion that comes back is an aid that goes off. A card asks about that
//!   all the same, and alice says no.
//! - It has the computer sleep later, which is everyone's: the trusted prompt
//!   asks in the card's place. Escape there changes nothing, and alice's
//!   password, typed at the prompt, does.
//! - It takes back its last change of the taskbar.
//! - When the screen locks is never offered: a search does not find it, and
//!   it is answered for as for a name that no setting has.
//! - Settings runs then, for the client, with no window. A page of it that alice
//!   opens from the Super menu comes in front of her terminal, and so does
//!   another once she went back to the terminal.
//!
//! Not checked here: the class of each setting and what each takes, which the
//! tests of settings(1) check, and what the prompt draws.

use super::super::*;
use super::ai_desktop::{
    ALLOW, SETTINGS, hears, may_use, no_card, on_the_card, relaxes, takes_home,
};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, search};
use super::games_play::{MACHINE, said};
use super::session_prompts::next_terminal;
use super::session_sign_in::{ALICE_PASSWORD, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "ai-settings",
    about: "an AI client uses the settings as the person allows (ADRs 1271, 1272), found by what the screen reader says: a client in alice's terminal finds a setting with no question and reads an aid after her yes; two settings are changed by one card with a line for each, and the next change by none, as she ticked Don't ask again; an aid that goes off is asked about all the same; a setting of the whole computer has the trusted prompt, where Escape changes nothing and her password does; the client takes back its last change; a setting that is never offered looks as if there were none; Settings, which runs for the client with no window, comes in front as alice opens a page of it from the Super menu, and again once its window is behind",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // The screen reader and the prompt with its password check run beside a
    // desktop.
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: super::ai_desktop::DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep reader-log",
        before: nothing_between,
        script: uses_settings,
    }),
};

/// What the client does.
pub(super) const CLIENT: &str = r#"sets() { word=$1; what=$2; shift 2; says "$word" "$what" "{\"settings\":[$(echo "$@" | sed 's/\([^ =]*\)=\([^ ]*\)/{"setting":"\1","value":"\2"}/g; s/ /,/g')]}"; }
is() { says "$1" settings_get "{\"settings\":[\"$2\"]}"; }
counts() { ask settings_find "{\"words\":\"$2\"}"; has '"value":[' && answer=$(echo "$answer" | grep -c "$3"); logger "$1: $answer"; }
says may request_access '{"app":"settings"}'
counts found 'taskbar size' '"setting":"taskbar.size"'
is magnifier magnifier.on
sets two settings_set taskbar.size=48 look.motion=reduced
sets next settings_set taskbar.size=56; change=$answer
is larger taskbar.size
sets motion settings_set look.motion=full
sets refused settings_set_for_everyone power.sleep=7200
is 'sleeps not' power.sleep
sets everyone settings_set_for_everyone power.sleep=7200
is sleeps power.sleep
says undone settings_undo "$change"
is smaller taskbar.size
counts hidden 'lock the screen after' lock_after
is never session.lock_after
is none session.no_such_setting
"#;

/// What a client hears of a name that no setting has.
const NONE: &str = "There is no such setting.";

/// What a client hears once the person said no.
const DECLINED: &str = "The person declined.";

/// How the trusted prompt begins.
const PROMPT: &str = "Change a setting of this computer?";

/// The pages of Settings that alice opens from the Super menu.
const PAGES: [&str; 2] = ["AI assistants", "Permissions"];

/// After how many seconds the client has the computer sleep.
const SLEEP: &str = "7200";

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    takes_home(vm, SETTINGS)?;
    powers_off(vm)
}

fn uses_settings(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("session reader on\n")?;
    vm.expect_ahead("readerd: speaking with ")?;
    vm.type_text("sh client.sh &\n")?;

    may_use(vm, "Settings")?;
    let from = vm.log().len();
    hears(vm, "found", "1")?;
    no_card(vm, from)?;
    let reads = [
        "Terminal's client wants to read from ",
        "what these settings are",
        "Setting: Magnify the screen",
    ];
    on_the_card(vm, &reads, ALLOW)?;
    hears(vm, "magnifier", "\"now\":\"off\"")?;

    changes(vm)?;
    for_everyone(vm, alice)?;
    on_the_card(vm, &["Take back changes to settings", "56 to 48"], ALLOW)?;
    hears(vm, "undone", "\"changes\":[")?;
    hears(vm, "smaller", "\"now\":\"48\"")?;

    let from = vm.log().len();
    hears(vm, "hidden", "0")?;
    hears(vm, "never", NONE)?;
    hears(vm, "none", NONE)?;
    no_card(vm, from)?;
    comes_in_front(vm)?;
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    for (words, name) in [
        ("ai assistants", "page-ai-assistants"),
        ("permissions", "page-permissions"),
        ("installed apps", "page-installed-apps"),
        ("settings", "page-settings"),
    ] {
        vm.press(&["meta_l"])?;
        std::thread::sleep(Duration::from_secs(3));
        vm.type_text(words)?;
        std::thread::sleep(Duration::from_secs(4));
        vm.keep_screen(&folder.join(format!("{name}-search.ppm")))?;
        vm.press(&["ret"])?;
        std::thread::sleep(Duration::from_secs(9));
        vm.keep_screen(&folder.join(format!("{name}.ppm")))?;
    }
    powers_off(vm)
}

/// Each page that alice opens from the Super menu is in front of her terminal:
/// the first in the first window of the Settings that runs for the client, and
/// the second in that window, which is behind by then.
fn comes_in_front(vm: &mut Vm) -> Result<(), String> {
    for page in PAGES {
        search(vm, page)?;
        vm.press(&["ret"])?;
        said(vm, "Settings, window").map_err(|why| format!("{page}: {why}"))?;
        vm.press(&["alt-tab"])?;
        said(vm, "Terminal, window")?;
    }
    Ok(())
}

/// Two changes with one card, the next with none, and an aid that goes off
/// with one all the same.
fn changes(vm: &mut Vm) -> Result<(), String> {
    relaxes(vm, &["Change 2 settings", "40 to 48", "Full to Less"])?;
    let from = vm.log().len();
    hears(vm, "two", "\"changes\":[")?;
    hears(vm, "next", "\"changes\":[")?;
    hears(vm, "larger", "\"now\":\"56\"")?;
    no_card(vm, from)?;
    on_the_card(vm, &["Change a setting", "Less to Full"], "Don't allow, button")?;
    hears(vm, "motion", DECLINED).map(drop)
}

/// A setting of the whole computer has the trusted prompt and no card. A no
/// there changes nothing, and alice's password does.
fn for_everyone(vm: &mut Vm, alice: u64) -> Result<(), String> {
    let from = vm.log().len();
    let prompted = |vm: &mut Vm| {
        // The reader may say it before sessiond says that it shows.
        vm.expect_ahead(&format!("sessiond: the screens show the prompt of session {alice}"))?;
        said(vm, PROMPT).map(drop)
    };
    prompted(vm)?;
    vm.press(&["esc"])?;
    hears(vm, "refused", DECLINED)?;
    let kept = hears(vm, "sleeps not", "\"now\":")?;
    if kept.contains(SLEEP) {
        return Err(format!("the no at the prompt changed the setting: `{kept}`"));
    }
    prompted(vm)?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    hears(vm, "everyone", "\"done\":true")?;
    hears(vm, "sleeps", &format!("\"now\":\"{SLEEP}\""))?;
    no_card(vm, from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str =
        include_str!("../../../../../userspace/programs/settings/i18n/en-US/settings.ftl");
    const CLASSES: &str =
        include_str!("../../../../../userspace/programs/settings/src/ai/classes.txt");
    const HEARD: &str = include_str!("../../../../../userspace/programs/actionsd/src/told.rs");
    const PLANS: &str =
        include_str!("../../../../../userspace/programs/systools/src/authd/plans/kinds.rs");

    #[test]
    fn the_test_waits_for_the_words_that_are_said() {
        for (file, words) in [
            (SETTINGS, "Take back changes to settings"),
            (SETTINGS, "what these settings are"),
            (SETTINGS, NONE),
            (SETTINGS, "motion-full = Full"),
            (SETTINGS, "motion-reduced = Less"),
            (SETTINGS, "client-setting = Setting"),
            (SETTINGS, "= Magnify the screen"),
            (SETTINGS, &format!("= {}", PAGES[0])),
            (SETTINGS, &format!("= {}", PAGES[1])),
            (HEARD, DECLINED),
            (PLANS, PROMPT),
        ] {
            assert!(file.contains(words), "{words}");
        }
    }

    #[test]
    fn the_client_uses_a_setting_of_each_class() {
        for line in [
            "taskbar: taskbar.size: Change",
            "colors: look.motion: Change",
            "accessibility: magnifier.on: Change, read when asked",
            "power: power.sleep: Ask, for everyone",
            "power: session.lock_after: Never",
        ] {
            assert!(CLASSES.lines().any(|its| its == line), "{line}");
        }
        assert!(CLIENT.contains(&format!("power.sleep={SLEEP}")));
    }
}
