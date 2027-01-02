// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An AI client works on the desktop, each step as the person allows it (ADR
//! 1271). The client is a script in alice's terminal, which calls the
//! desktop's own actions over one `actions mcp` that it holds, and says in the
//! log what it hears. The screen reader says in the log what each card asks and which button the
//! keyboard is on, and alice answers by her keys.
//!
//! - The client lists the windows of Terminal, Settings and Atlas once alice
//!   allows it, and is not asked about again for that: she ticks the box.
//! - It has the three laid out in quarters, which the next list shows, and
//!   closes Settings, which is gone.
//! - It sets the volume, as the quick settings then say.
//! - While the screen is locked, its call is refused and no card shows.
//! - It turns the dark theme off, and asks to close Atlas. Super+Shift+Escape
//!   ends that call with the card still open, and a card asks what becomes of
//!   the work. "Stop and put back" has the dark theme back, and the client
//!   may do nothing more.
//!
//! Not checked here: the picture on the card of an arrangement and the marks
//! of a client at work, as the screens are pixels, and windows that are
//! private or an administrator's, which the tests of windowd check.

use super::super::*;
use super::atlas_files::{comes_up, opens_atlas};
use super::atlas_settings::comes_to;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::games_play::{MACHINE, said};
use super::session_prompts::{next_terminal, rest_of_line};
use super::session_sign_in::{ALICE_PASSWORD, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "ai-desktop",
    about: "an AI client works on the desktop as the person allows (ADR 1271), found by what the screen reader says: a client in alice's terminal lists the windows, which she then allows without a card, lays three out in quarters, closes one and sets the volume, each after her yes on a card; while the screen is locked its call is refused and no card shows; Super+Shift+Escape ends its call in the middle, and Stop and put back has the dark theme back that it had turned off, after which it may do nothing",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // Settings, Atlas and the screen reader run beside a desktop.
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep reader-log",
        before: nothing_between,
        script: works,
    }),
};

/// How a client of the tests works, before what it does: it holds one `actions
/// mcp` as long as it runs, as an AI client does, since what the person allows a
/// client that they did not type themselves ends with its process. `ask TOOL
/// JSON` has `answer` be the value of a call, or the words of one that failed,
/// and `says WORD TOOL JSON` has the log say it. The service writes the members
/// of an object in the order of their names, so an answer begins with its number
/// and ends with its value, and an error of the protocol begins with that. A value
/// with texts that other people wrote comes as text alone, with a mark in the
/// place of each: `mark TEXT` is that of a text in the last answer, and fails
/// where it has none. `line` is the whole answer.
const HOLDS: &str = r#"mkfifo asks answers
actions mcp < asks > answers &
exec 3> asks 4< answers
number=0
none={}
sends() { printf '%s\n' "{\"jsonrpc\":\"2.0\",$1}" >&3; }
request() { number=$((number + 1)); sends "\"id\":$number,\"method\":\"$1\",\"params\":$2"
while read -r answer <&4; do case $answer in "{\"id\":$number,"*|'{"error":'*",\"id\":$number,"*) return;; esac; done; }
ask() { request tools/call "{\"name\":\"$1\",\"arguments\":${2:-$none}}"; line=$answer; texts=
case $answer in
'{"error":'*) answer=${answer#*'"message":"'}; answer=${answer%%'"},"id":'*};;
*'"structuredContent":'*) answer=${answer#*'"structuredContent":'}; answer=${answer%'}}'};;
*'"text":"'*) answer=${answer#*'"text":"'}; texts=${answer#*'","type":"text"}'}
answer=$(printf '%s\n' "${answer%%'","type":"text"}'*}" | sed 's/\\"/"/g');;
esac; }
mark() { before=${texts%%" = \\\"$1\\\""*}; [ "$before" != "$texts" ] && echo "quoted:${before##*quoted:}"; }
says() { word=$1; shift; ask "$@"; logger "$word: $answer"; }
has() { case $answer in *"$1"*) ;; *) return 1;; esac; }
request initialize '{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"client.sh","version":"1"}}'
sends '"method":"notifications/initialized"'
"#;

/// What the client does. It begins once Atlas is there, the last of the three.
/// Its lists of windows are lines of JSON, in which a number of 64 bits is in
/// quotes, as the commands take it too.
const CLIENT: &str = r#"of() { mark=$(mark "$1") && printf '%s\n' "$answer" | tr '}' '\n' | grep "\"app\":\"$mark\""; }
number() { of "$1" | sed 's/.*"window":"\([0-9]*\)".*/\1/'; }
behind_lock() { has 'The screen is locked.'; }
place() { of "$1" | sed 's/.*"place":\["\([-0-9]*\)","\([-0-9]*\)",.*/\1 \2/'; }
until pgrep -x atlas > /devices/null; do sleep 1; done
says may request_access '{"app":"desktop"}'
ask desktop_windows; logger "told: $line"
terminal=$(number Terminal); settings=$(number Settings); atlas=$(number Atlas)
logger "windows: $terminal $settings $atlas"
says arranged desktop_arrange_windows "{\"layout\":\"quarters\",\"windows\":[\"$terminal\",\"$settings\",\"$atlas\"]}"
ask desktop_windows
logger "places: $(place Terminal) $(place Settings) $(place Atlas)"
says closes desktop_close_window "{\"window\":\"$settings\"}"
until ask desktop_windows; [ -n "$(mark Terminal)" ] && [ -z "$(mark Settings)" ]; do sleep 1; done
logger "Settings is closed"
says volume desktop_set_volume '{"percent":40}'
until ask desktop_quick_settings; has '"volume":40'; do sleep 1; done
logger "the volume is 40"
until ask desktop_windows; behind_lock; do sleep 1; done
says locked desktop_close_window "{\"window\":\"$atlas\"}"
while ask desktop_windows; behind_lock; do sleep 1; done
says dark desktop_set_dark '{"on":false}'
until grep -q '"light"' ~/.config/windowd.json; do sleep 1; done
says stopped desktop_close_window "{\"window\":\"$atlas\"}"
until ! grep -q '"light"' ~/.config/windowd.json; do sleep 1; done
says after desktop_quick_settings
"#;

/// What a client hears once the person stopped them all.
const STOPPED: &str = "The person stopped every AI client.";

/// The buttons that answer.
pub(super) const ALLOW: &str = "Allow, button";
const PUT_BACK: &str = "Stop and put back, button";

/// How long a card takes no key once it shows (windowd's `cards/press.rs`), and
/// some more, as the reader says a card just before it is on the screen.
const HELD: Duration = Duration::from_secs(2);

/// Dukovo's root, as every test with accounts has it, and the disk of the
/// clients' scripts, which nobody types: a key that was lost in two thousand
/// would show only as a client that says nothing.
pub(super) const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: AI_CLIENT_FILES, ..fat_disk(64 * 1024, 32, "CLIENTS", Table::None, Bus::Virtio) },
];

/// The files on that disk: the client of this test, and that of ai-settings.
const DESKTOP: &str = "desktop.sh";
pub(super) const SETTINGS: &str = "settings.sh";

/// Makes the disk of the clients' scripts.
pub fn make_disk(disk: &Disk, path: &Path) -> Result<(), String> {
    make_empty_fat(disk, path)?;
    let scripts = [
        (DESKTOP, format!("{HOLDS}{CLIENT}")),
        (SETTINGS, format!("{HOLDS}{}", super::ai_settings::CLIENT)),
    ];
    add_disk_files(path, &scripts)
}

/// Has alice, at her console's prompt, take `script` home as `client.sh`.
pub(super) fn takes_home(vm: &mut Vm, script: &str) -> Result<(), String> {
    vm.expect_anywhere("spark: mounted the FAT filesystem of vdb at /volumes/vdb")?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; cp /volumes/vdb/{script} client.sh; echo \"took $?\""),
    )?;
    vm.expect_screen(&["took 0"])
}

/// Waits until the reader says a card with all of `words`, gives it the
/// keyboard, which is then on the button that changes nothing, and presses
/// the button `button`.
pub(super) fn on_the_card(vm: &mut Vm, words: &[&str], button: &str) -> Result<(), String> {
    to_the_card(vm, words)?;
    comes_to(vm, "left", button)?;
    vm.press(&["ret"])
}

/// As [`on_the_card`], up to the keyboard on the card.
pub(super) fn to_the_card(vm: &mut Vm, words: &[&str]) -> Result<(), String> {
    let card = said(vm, words[0])?;
    if let Some(missing) = words.iter().find(|word| !card.contains(**word)) {
        return Err(format!("the card does not say `{missing}`: `{card}`"));
    }
    std::thread::sleep(HELD);
    vm.press(&["meta_l-a"])?;
    said(vm, ", button").map(drop)
}

/// As [`on_the_card`], with the box ticked that spares alice the next one.
pub(super) fn relaxes(vm: &mut Vm, words: &[&str]) -> Result<(), String> {
    to_the_card(vm, words)?;
    comes_to(vm, "left", "Don't ask again")?;
    vm.press(&["spc"])?;
    said(vm, "checked")?;
    comes_to(vm, "right", ALLOW)?;
    vm.press(&["ret"])
}

/// Waits until the client says what it heard of `call`, which has `words`.
pub(super) fn hears(vm: &mut Vm, call: &str, words: &str) -> Result<String, String> {
    vm.expect(&format!("alice: {call}: "))?;
    let heard = rest_of_line(vm)?;
    if heard.contains(words) {
        return Ok(heard);
    }
    Err(format!("the client heard `{heard}` of {call}, not `{words}`"))
}

/// That no card was said from when the log was `from` bytes long until what
/// was waited for last.
pub(super) fn no_card(vm: &Vm, from: usize) -> Result<(), String> {
    let log = vm.log();
    let since = log.get(from..vm.cursor).unwrap_or_default();
    match since.lines().find(|line| line.contains("says: ") && line.contains(" to answer.")) {
        Some(card) => Err(format!("a card showed: `{card}`")),
        None => Ok(()),
    }
}

/// The client of alice's terminal may use the app that is called `app`: its
/// own card, and the one for the app.
pub(super) fn may_use(vm: &mut Vm, app: &str) -> Result<(), String> {
    on_the_card(vm, &["use your apps with an AI client"], ALLOW)?;
    on_the_card(vm, &["Let Terminal's client use ", app], ALLOW)?;
    hears(vm, "may", "You may use").map(drop)
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    takes_home(vm, DESKTOP)?;
    powers_off(vm)
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("session reader on\n")?;
    vm.expect_ahead("readerd: speaking with ")?;
    vm.type_text("sh client.sh &\n")?;
    comes_up(vm, |vm| start(vm, alice, "settings"))?;
    opens_atlas(vm, alice)?;

    may_use(vm, "the desktop")?;
    relaxes(vm, &["Terminal's client wants to read from ", "See which windows are open"])?;
    arranges(vm)?;
    on_the_card(vm, &["Terminal's client wants to close ", "Settings"], ALLOW)?;
    hears(vm, "closes", "Done")?;
    vm.expect("alice: Settings is closed")?;
    on_the_card(vm, &["Set the volume to 40 percent"], ALLOW)?;
    hears(vm, "volume", "Done")?;
    vm.expect("alice: the volume is 40")?;

    behind_the_lock(vm, alice)?;
    is_stopped(vm)?;
    powers_off(vm)
}

/// The three windows have a quarter each: Settings right of the terminal, and
/// Atlas below it.
fn arranges(vm: &mut Vm) -> Result<(), String> {
    let windows = numbers(&hears(vm, "windows", "")?)?;
    if windows.len() != 3 {
        return Err(format!("the client was told of the windows {windows:?}, not of three"));
    }
    on_the_card(vm, &["wants to arrange 3 windows", "in four quarters", "Bottom left: "], ALLOW)?;
    hears(vm, "arranged", "Done")?;
    match numbers(&hears(vm, "places", "")?)?[..] {
        [x, y, right, beside, below, under]
            if right > x && beside == y && below == x && under > y =>
        {
            Ok(())
        }
        ref places => Err(format!("the windows are not in their quarters: {places:?}")),
    }
}

/// The numbers of `line`.
fn numbers(line: &str) -> Result<Vec<i64>, String> {
    let number = |word: &str| word.parse().map_err(|_| format!("`{line}` is no list of numbers"));
    line.split_whitespace().map(number).collect()
}

/// While the screen is locked, the client's call is refused with no card.
fn behind_the_lock(vm: &mut Vm, alice: u64) -> Result<(), String> {
    let from = vm.log().len();
    vm.press(&["meta_l-l"])?;
    hears(vm, "locked", "The screen is locked.")?;
    no_card(vm, from)?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect_ahead(&format!("sessiond: session {alice} is unlocked"))
}

/// Super+Shift+Escape in the middle of a call, and what the client did goes
/// back.
fn is_stopped(vm: &mut Vm) -> Result<(), String> {
    on_the_card(vm, &["Turn the dark theme off"], ALLOW)?;
    hears(vm, "dark", "Done")?;
    to_the_card(vm, &["Terminal's client wants to close ", "Atlas"])?;
    // The reader and the client say what each heard in an order of their own.
    let stops = vm.cursor;
    vm.press(&["meta_l-shift-esc"])?;
    hears(vm, "stopped", STOPPED)?;
    vm.cursor = stops;
    let asks = ["What becomes of their work?", "Terminal's client", "changed 1 setting"];
    on_the_card(vm, &asks, PUT_BACK)?;
    let goes_back = vm.cursor;
    said(vm, "1 setting is as it was.")?;
    vm.cursor = goes_back;
    // The clients stay stopped.
    hears(vm, "after", STOPPED).map(drop)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::Instant;

    use super::*;

    const CARDS: &str =
        include_str!("../../../../../userspace/programs/windowd/src/consent/words.rs");
    const ACTS: &str =
        include_str!("../../../../../userspace/programs/windowd/src/consent/words/acts.rs");
    const AFTER: &str =
        include_str!("../../../../../userspace/programs/windowd/src/consent/after/words.rs");
    const DESKTOP: &str =
        include_str!("../../../../../userspace/programs/desktopd/i18n/en-US/desktopd.ftl");
    const HEARD: &str = include_str!("../../../../../userspace/programs/actionsd/src/told.rs");
    /// What the service answers, which a test of actionsd(8) holds to its code.
    const ANSWERS: &str =
        include_str!("../../../../../userspace/programs/actionsd/src/serve/recorded/desktop.jsonl");

    /// `actions mcp` for the script: it notes each request, and answers with
    /// the line of the file `recorded` that the state of the desktop asks for.
    /// The screen locks once the volume is set, and unlocks a moment after a
    /// window was not closed for that.
    const ACTIONS: &str = r#"#!/bin/sh
dark=$HOME/.config/windowd.json
while read -r request; do
printf '%s\n' "$request" >> requests
case $request in
*'"id":'*) ;;
*) continue;;
esac
case $request in
*'"desktop_windows"'*) line=1; [ ! -e arranged ] || line=2; [ ! -e closed ] || line=3
if [ -e locked ]; then line=6; [ ! -e refused ] || rm locked; fi;;
*'"desktop_arrange_windows"'*) : > arranged; line=4;;
*'"desktop_close_window"'*'"window":"12"}'*) : > closed; line=4;;
*'"desktop_set_volume"'*) : > locked; line=4;;
*'"desktop_quick_settings"'*) line=5; [ ! -e stopped ] || line=7;;
*'"desktop_close_window"'*) line=4; [ ! -e locked ] || { : > refused; line=6; }
if [ -e on ]; then : > stopped; echo '{}' > "$dark"; line=7; fi;;
*'"desktop_set_dark"'*) line=6; [ -e locked ] || { : > on; echo '{"theme":"light"}' > "$dark"; line=4; };;
*) line=4;;
esac
number=${request#*'"id":'}
sed -n "${line}s/\"id\":[0-9]*/\"id\":${number%%,*}/p" recorded
done
"#;

    /// Runs `script` as a client of the host, whose desktop is [`ACTIONS`]
    /// with `answers`: what it had the log say, and its requests.
    fn runs(name: &str, script: &str, answers: &str) -> (Vec<String>, String) {
        let folder = std::env::temp_dir().join(format!("client-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join(".config")).unwrap();
        let commands = [
            ("actions", ACTIONS),
            ("logger", "#!/bin/sh\nprintf '%s\\n' \"$*\" >> said\n"),
            ("pgrep", "#!/bin/sh\n"),
        ];
        for (command, does) in commands {
            fs::write(folder.join(command), does).unwrap();
            fs::set_permissions(folder.join(command), fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(folder.join("recorded"), answers).unwrap();
        fs::write(folder.join("client.sh"), script.replace("/devices/null", "/dev/null")).unwrap();
        let path = format!("{}:{}", folder.display(), std::env::var("PATH").unwrap());
        let mut client = Command::new("sh");
        client.arg("client.sh").current_dir(&folder).env("PATH", path).env("HOME", &folder);
        let mut client = client.spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        while client.try_wait().unwrap().is_none() {
            if Instant::now() > until {
                client.kill().unwrap();
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let read = |file| fs::read_to_string(folder.join(file)).unwrap_or_default();
        let (said, requests) = (read("said"), read("requests"));
        fs::remove_dir_all(&folder).unwrap();
        (said.lines().map(str::to_owned).collect(), requests)
    }

    #[test]
    fn the_client_understands_what_the_service_answers() {
        let (said, requests) = runs("desktop", &format!("{HOLDS}{CLIENT}"), ANSWERS);
        let told = said.iter().position(|line| line.starts_with("told: ")).unwrap();
        assert!(said[told].contains("quoted:1 = "), "{}", said[told]);
        let done = "{\"done\":true}";
        assert_eq!(
            said[told + 1..],
            [
                "windows: 3 12 9",
                &format!("arranged: {done}"),
                "places: 0 0 640 0 0 376",
                &format!("closes: {done}"),
                "Settings is closed",
                &format!("volume: {done}"),
                "the volume is 40",
                "locked: The screen is locked.",
                &format!("dark: {done}"),
                &format!("stopped: {STOPPED} Do nothing more until they say that you may."),
                &format!("after: {STOPPED} Do nothing more until they say that you may."),
            ]
        );
        assert!(requests.contains(r#""windows":["3","12","9"]"#), "{requests}");
    }

    #[test]
    fn a_client_hears_an_error_of_the_protocol_too() {
        let error = r#"{"error":{"code":-32000,"message":"Nothing now."},"id":1,"jsonrpc":"2.0"}"#;
        let (said, _) = runs("error", &format!("{HOLDS}says heard anything\n"), &format!("{error}\n").repeat(4));
        assert_eq!(said, ["heard: Nothing now."]);
    }

    #[test]
    fn the_client_of_the_settings_understands_what_the_service_answers() {
        let script = format!("{HOLDS}{}", super::super::ai_settings::CLIENT);
        let always = |line: &str| format!("{line}\n").repeat(4);
        let found = r#"{"value":[{"setting":"taskbar.size"}]}"#;
        let holds = "\"structuredContent\":";
        let (before, _) = ANSWERS.lines().nth(4).unwrap().split_once(holds).unwrap();
        let answers = always(&format!("{before}{holds}{found}}}}}"));
        let (said, requests) = runs("settings", &script, &answers);
        for words in ["found: 1", "hidden: 0", &format!("magnifier: {found}")] {
            assert!(said.iter().any(|line| line == words), "{words}: {said:?}");
        }
        assert!(requests.contains(&format!("\"name\":\"settings_undo\",\"arguments\":{found}")));
        // A call that failed is no list with nothing in it.
        let refusal = always(ANSWERS.lines().nth(5).unwrap());
        let (said, _) = runs("settings-refused", &script, &refusal);
        assert!(said.iter().any(|line| line == "hidden: The screen is locked."), "{said:?}");
    }

    #[test]
    fn the_test_waits_for_the_words_of_the_cards() {
        for (file, words) in [
            (CARDS, "use your apps with an AI client"),
            (CARDS, " wants to read from "),
            (CARDS, "\"Allow\""),
            (ACTS, "in four quarters"),
            (ACTS, "Bottom left"),
            (ACTS, "\"close \""),
            (AFTER, "What becomes of their work?"),
            (AFTER, "\"Stop and put back\""),
            (AFTER, "1 setting is as it was."),
            (DESKTOP, "See which windows are open"),
            (DESKTOP, "Set the volume to "),
            (DESKTOP, "Turn the dark theme off"),
            (DESKTOP, "The screen is locked."),
            (HEARD, STOPPED),
        ] {
            assert!(file.contains(words), "{words}");
        }
    }
}
