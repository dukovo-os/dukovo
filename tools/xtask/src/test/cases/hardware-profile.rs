// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hardware profiles (ADR 0750): *hardware share* drafts the list of the
//! machine's parts, and reportd(8) sends it as it was read to a reports
//! server, here the test's own on the host, as in problem-report. The
//! machine has an e1000 card with a MAC address of the test's, an NVMe disk
//! and a USB stick with serial numbers, a CCID reader that no driver takes,
//! a virtio disk without the modern interface that its driver needs, and
//! serial numbers in the firmware's tables. The firmware's model has the
//! NVMe disk's serial number in it, its family the host name, the board's
//! maker the owner's last name and its name the board's serial number.
//!
//! The kernel's files say what each PCI function's driver is, or why it has
//! none, how each disk is connected and whether a USB device can be
//! unplugged. The draft leaves the four fields with something private out
//! and says so, and no serial number, address, host name, account name or
//! machine ID is in the text, which *--save* writes at mode 600. A server
//! that takes no profiles gets none (RPT-106), and `profiles = false` in
//! report.toml(5) refuses them (RPT-107). A part is left out and a device
//! marked, the hash of the text before that is refused (RPT-102), and the
//! server keeps byte for byte what was read. *hardware share list* and
//! *text* show it again, and *delete* takes it off the server. With the
//! server away a profile sent from the preview waits, and reportd sends it
//! once the server is back, as no longer the machine's first. bob, who is
//! no administrator, is refused.

use std::fs;

use sha2::{Digest, Sha256};

use super::super::*;
use super::problem_report::{
    Host, SEND_SECONDS, hash_after, owner_signs_in, run, set_up, shown_within,
    wait_for_end,
};

pub const CASE: Case = Case {
    name: "hardware-profile",
    about: "hardware profiles (ADR 0750): hardware share drafts a profile of a QEMU machine with no serial number, address, host or account name in it, leaves out and marks parts, and reportd sends the host's staging server over TLS the bytes that were read; list, text and delete; RPT-106 from a server that takes none and RPT-107 with profiles = false; one that waits for the server goes later; a user who is no administrator is refused; the kernel's driver, bind_error, removable and transport files",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[
        "-netdev",
        "user,id=n0",
        "-device",
        "e1000,netdev=n0,mac=52:54:00:9a:7b:3c",
        "-device",
        "qemu-xhci,id=xhci",
        "-drive",
        "driver=null-co,if=none,id=stick,size=16M,read-zeroes=on",
        "-device",
        "usb-storage,bus=xhci.0,drive=stick,serial=HWPSTICK3141",
        "-device",
        "usb-ccid,bus=xhci.0",
        "-drive",
        "driver=null-co,if=none,id=solid,size=64M,read-zeroes=on",
        "-device",
        "nvme,drive=solid,serial=HWPNVME7Q4X",
        "-drive",
        "driver=null-co,if=none,id=legacy,size=16M,read-zeroes=on",
        "-device",
        "virtio-blk-pci,drive=legacy,disable-modern=on,disable-legacy=off",
        "-smbios",
        "type=1,manufacturer=Test Maker,product=Model HWPNVME7Q4X,family=Pinetree7 towers,\
         serial=HWPSYS5521,uuid=8c2f1e5a-90d3-4b6f-a1c2-6e7f8a9b0c1d",
        "-smbios",
        "type=2,manufacturer=Liddell Works,product=Board HWPBRD7781,serial=HWPBRD7781",
        "-smbios",
        "type=3,serial=HWPCHS1190",
        "-smbios",
        "type=17,manufacturer=Test Maker,serial=HWPMEM4402",
    ],
    script: hardware_profile,
    disks: &[],
    second: None,
};

/// Where the test keeps its files on the host, from the top of the tree.
const DIR: &str = "out/test/hardware-profile";

/// The host name the machine is given, which the firmware's family holds.
const HOST_NAME: &str = "pinetree7";
/// bob's password.
const BOB_PASSWORD: &str = "white rabbit";

/// The serial numbers, the UUID and the MAC address the machine was given,
/// none of which may be in a profile, however it is written.
const SECRETS: [&str; 8] = [
    "HWPNVME7Q4X",
    "HWPSTICK3141",
    "HWPSYS5521",
    "HWPBRD7781",
    "HWPCHS1190",
    "HWPMEM4402",
    "8c2f1e5a-90d3-4b6f-a1c2-6e7f8a9b0c1d",
    "52:54:00:9a:7b:3c",
];
/// The names on the machine, which no profile has as words.
const NAMES: [&str; 4] = [HOST_NAME, "alice", "liddell", "bob"];

/// The IDs of QEMU's e1000 card, USB stick and CCID reader.
const CARD: &str = "8086:100e";
const STICK: &str = "46f4:0001";
const READER: &str = "08e6:4433";

/// How long a profile that is due may take to reach the server: reportd
/// looks every half minute.
const RETRY_SECONDS: u64 = 150;

/// Makes the profile that waits due now, as reportd holds it for up to 3
/// hours, longer than a test waits.
const DUE_SCRIPT: &str = r#"f=$(echo /system/state/reports/profiles/waiting/*.json)
sed "s/\"next\": [0-9]*/\"next\": $(date +%s)/" "$f" > /tmp/due.json
cat /tmp/due.json > "$f"
"#;

/// What the shell is told: the kernel's files, a draft and its hash, a
/// part's number, and every serial number and address the machine's files
/// give, looked for in a text. The labels it prints are in no command the
/// test types.
const SHELL_FUNCTIONS: &str = r#"export PAGER=cat
field() { sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" "$2"; }
draft() {
	hardware share draft --json > /tmp/d.json
	D=$(field draft /tmp/d.json)
	H=$(field sha256 /tmp/d.json)
}
part() { grep -o "{\"number\":[0-9]*,[^}]*\"id\":\"$1\"" /tmp/d.json | cut -d: -f2 | cut -d, -f1; }
digest() { sha256sum "$1" | cut -c1-64; }
function_of() {
	for d in /kernel/bus/pci/devices/*; do
		[ "$(cat $d/vendor) $(cat $d/device)" = "$1" ] && echo $d
	done
}
kernel_files() {
	echo "card $(basename $(readlink $(function_of '0x8086 0x100e')/driver))"
	echo "solid $(basename $(readlink $(function_of '0x1b36 0x0010')/driver))"
	old=$(function_of '0x1af4 0x1001')
	[ ! -e $old/driver ] && echo "unbound $(cat $old/bind_error)"
	both=0
	for d in /kernel/bus/pci/devices/*; do
		[ -e $d/driver ] && [ -e $d/bind_error ] && both=$((both + 1))
	done
	echo "both $both"
	echo "attached $(cat /kernel/block/sda/transport /kernel/block/sdb/transport /kernel/block/nvme0n1/transport | tr '\n' ' ')"
	echo "ports $(cat /kernel/bus/usb/devices/*/removable | tr '\n' ' ')"
}
leaks() {
	found=0
	read=0
	for file in /kernel/block/*/device/serial /kernel/bus/usb/devices/*/serial /kernel/class/net/*/address /etc/machine-id; do
		[ -f "$file" ] || continue
		value=$(cat "$file" 2> /dev/null)
		echo "$value" | grep -q '.....' && [ "$value" != 00:00:00:00:00:00 ] || continue
		read=$((read + 1))
		grep -qiF -e "$value" "$1" && found=$((found + 1))
	done
	for value in "$(hostname)" alice bob; do
		grep -qiwF -e "$value" "$1" && found=$((found + 1))
	done
	[ $read -ge 4 ] && echo "leaks $found of all"
}
"#;

/// What the machine runs as root to get its name.
fn name_script() -> String {
    format!("hostnamectl set-hostname {HOST_NAME}\n")
}

/// What the machine runs as root to set `profiles = false`, and to take it
/// back; reportd reads its settings again when it starts.
const OFF_SCRIPT: &str = "echo 'profiles = false' >> /system/settings/report.toml\n\
                          service reportd restart\nsleep 2\n";
const ON_SCRIPT: &str = "grep -v '^profiles' /system/settings/report.toml > /tmp/report.toml\n\
                         cat /tmp/report.toml > /system/settings/report.toml\n\
                         service reportd restart\nsleep 2\n";

fn hardware_profile(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let mut host = Host::start(DIR)?;
    for (name, text) in [
        ("hardware.sh", SHELL_FUNCTIONS),
        ("name.sh", &name_script()),
        ("off.sh", OFF_SCRIPT),
        ("due.sh", DUE_SCRIPT),
        ("on.sh", ON_SCRIPT),
    ] {
        host.put_file(name, text)?;
    }
    owner_signs_in(vm)?;
    set_up(vm, &host)?;
    prepare(vm, &host)?;
    the_kernel_says_what_the_profile_reads(vm)?;
    a_draft_names_nothing_private(vm, &host)?;
    a_server_without_profiles_gets_none(vm, &mut host)?;
    a_machine_set_to_send_none_sends_none(vm, &host)?;
    let id = the_server_keeps_what_was_read(vm, &host)?;
    a_profile_is_listed_and_deleted(vm, &host, &id)?;
    a_profile_waits_for_the_server(vm, &mut host)?;
    one_who_is_no_administrator_is_refused(vm, &host)?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Fetches `script` from the host and runs it as root, which elevate asks
/// no password for after [`set_up`]'s.
fn as_root(vm: &mut Vm, host: &Host, script: &str) -> Result<(), String> {
    let command = format!(
        "curl -sf http://10.0.2.2:{}/{script} -o {script}; elevate sh {script} && echo \"ran \
         $((6 * 7))\"",
        host.files_port
    );
    run(vm, &command, SEND_SECONDS, &["ran 42"])
}

/// The machine's name, the shell's functions, and bob, who is no
/// administrator.
fn prepare(vm: &mut Vm, host: &Host) -> Result<(), String> {
    as_root(vm, host, "name.sh")?;
    let functions = format!(
        "curl -sf http://10.0.2.2:{}/hardware.sh -o hardware.sh; . ./hardware.sh; echo \"loaded \
         $((6 * 7))\"",
        host.files_port
    );
    run(vm, &functions, 30, &["loaded 42"])?;
    answer_prompt(vm, "$", "clear; elevate user add bob")?;
    answer_prompt(vm, "New password:", BOB_PASSWORD)?;
    answer_prompt(vm, "The same again:", BOB_PASSWORD)?;
    shown_within(vm, &["Made bob, number 1001, home /users/bob"], SEND_SECONDS)
}

/// The e1000 card and the NVMe disk have their drivers, the old virtio disk
/// has why it has none, and no function has both; the boot disk, the stick
/// and the NVMe disk say how they are attached, and the two USB devices
/// that they can be unplugged.
fn the_kernel_says_what_the_profile_reads(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        "kernel_files",
        30,
        &[
            "card radix-intel-net",
            "solid radix-nvme",
            "unbound radix-virtio: no modern transport",
            "both 0",
            "attached sata usb nvme",
            "ports removable removable",
        ],
    )?;
    run(
        vm,
        "echo \"closing $(hardware devices | grep -c 'developers whic[h]')\"",
        30,
        &["closing 1"],
    )?;
    // The monitors' serial numbers are root's alone.
    run(
        vm,
        "f=/kernel/class/display/serials; echo \"serials $(stat -c %a $f)\"; cat $f; echo \"read $?\"",
        30,
        &["serials 400", "read 1"],
    )
}

/// The draft says which fields it left out, and the text that `--save`
/// writes has its hash, holds nothing private, and stays on the machine.
fn a_draft_names_nothing_private(vm: &mut Vm, host: &Host) -> Result<(), String> {
    run(
        vm,
        "draft; echo \"matched $(grep -cF '\"matched\":[\"machine model\",\"machine \
         family\",\"board maker\",\"board name\"]' /tmp/d.json)\"",
        SEND_SECONDS,
        &["matched 1"],
    )?;
    run(
        vm,
        "hardware share --save /tmp/p.json; echo \"mode $(stat -c %a /tmp/p.json)\"; [ \"$(digest \
         /tmp/p.json)\" = \"$H\" ] && echo \"same $((6 * 7))\"; leaks /tmp/p.json",
        SEND_SECONDS,
        &["Nothing was sent.", "mode 600", "same 42", "leaks 0 of all"],
    )?;
    run(
        vm,
        "hardware share --save /tmp/p.json; echo \"again $?\"",
        SEND_SECONDS,
        &["exists already", "again 3"],
    )?;
    expect_profiles(host, 0)
}

/// A staging server that knows nothing of profiles answers 404: the send
/// is refused, and nothing waits.
fn a_server_without_profiles_gets_none(vm: &mut Vm, host: &mut Host) -> Result<(), String> {
    host.stop_server();
    host.start_server_with(&["--profiles", "off"])?;
    run(vm, "hardware share send $D --sha256 $H --json", SEND_SECONDS, &["(RPT-106)"])?;
    run(
        vm,
        "echo \"kept $(hardware share list --json | grep -c '\"sent\":\\[\\],\"waiting\":\\[\\]')\"",
        SEND_SECONDS,
        &["kept 1"],
    )?;
    host.stop_server();
    host.start_server()
}

/// With `profiles = false` nothing is drafted, and no page is to ask for a
/// profile.
fn a_machine_set_to_send_none_sends_none(vm: &mut Vm, host: &Host) -> Result<(), String> {
    as_root(vm, host, "off.sh")?;
    run(vm, "hardware share draft --json", SEND_SECONDS, &["(RPT-107)"])?;
    run(
        vm,
        "echo \"off $(hardware share list --json | grep -c '\"enabled\":false')\"",
        SEND_SECONDS,
        &["off 1"],
    )?;
    as_root(vm, host, "on.sh")
}

/// The stick is left out and the card marked. The hash of the text before
/// that sends nothing; the new one sends the bytes it names, which are
/// also what `--save` writes for the same choice. Returns the server's ID.
fn the_server_keeps_what_was_read(vm: &mut Vm, host: &Host) -> Result<String, String> {
    run(
        vm,
        &format!(
            "draft; S=$(part {STICK}); C=$(part {CARD}); hardware share change $D --sha256 $H \
             --leave-out $S --problems $C --json > /tmp/c.json; N=$(field sha256 /tmp/c.json); \
             clear; echo \"chosen $N\""
        ),
        SEND_SECONDS,
        &["chosen "],
    )?;
    let chosen = hash_after(vm, "chosen")?;
    run(vm, "hardware share send $D --sha256 $H --json", SEND_SECONDS, &["(RPT-102)"])?;
    expect_profiles(host, 0)?;
    run(
        vm,
        "hardware share --leave-out $S --problems $C --save /tmp/chosen.json; [ \"$(digest \
         /tmp/chosen.json)\" = \"$N\" ] && echo \"alike $((6 * 7))\"",
        SEND_SECONDS,
        &["alike 42"],
    )?;
    run(
        vm,
        "hardware share send $D --sha256 $N --json",
        SEND_SECONDS,
        &["\"counted_from\":\""],
    )?;
    let (id, sent) = the_profile(host)?;
    if format!("{:x}", Sha256::digest(&sent)) != chosen {
        return Err("the server's profile is not the bytes of the draft that was sent".into());
    }
    let text = String::from_utf8(sent).map_err(|_| "the server's profile is not UTF-8")?;
    check_profile(&text, true)?;
    Ok(id)
}

/// What the server's profile must say: nothing private, the four fields
/// that had something null, the card marked, the reader without a driver,
/// the stick left out, and no disk on USB. `first` is whether it says it
/// is the machine's first.
fn check_profile(text: &str, first: bool) -> Result<(), String> {
    let leaked = private_in(text);
    if !leaked.is_empty() {
        return Err(format!("the profile holds {}: {text}", leaked.join(", ")));
    }
    for wanted in [
        "\"format\": \"dukovo-hardware-profile 1\"".to_string(),
        format!("\"first_share\": {first}"),
        "\"maker\": \"Test Maker\", \"model\": null, \"family\": null".to_string(),
        "\"board\": {\"maker\": null, \"name\": null}".to_string(),
        "\"bus\": \"nvme\"".to_string(),
    ] {
        if !text.contains(&wanted) {
            return Err(format!("the profile lacks {wanted}: {text}"));
        }
    }
    let line = |id: &str| text.lines().find(|line| line.contains(&format!("\"id\": \"{id}\"")));
    let reader = line(READER).ok_or_else(|| format!("the profile lacks the reader: {text}"))?;
    if !reader.contains("\"driver\": null, \"state\": \"no-driver\"") {
        return Err(format!("the reader has no driver: {reader}"));
    }
    let card = line(CARD).ok_or_else(|| format!("the profile lacks the card: {text}"))?;
    if card.contains("\"marked\": \"problems\"") != first {
        return Err(format!("the card is marked in the first profile alone: {card}"));
    }
    if line(STICK).is_some() == first {
        return Err(format!("the stick is left out of the first profile alone: {text}"));
    }
    if text.contains("\"bus\": \"usb\", \"model\"") {
        return Err(format!("the profile has a disk on USB: {text}"));
    }
    Ok(())
}

/// Which of the machine's secrets and names are in `text`: a serial number
/// or an address with any punctuation or none, a name as a word.
fn private_in(text: &str) -> Vec<&'static str> {
    let squeezed = |text: &str| -> String {
        text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase()
    };
    let whole = squeezed(text);
    let lower = text.to_ascii_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let secrets = SECRETS.into_iter().filter(|secret| whole.contains(&squeezed(secret)));
    secrets.chain(NAMES.into_iter().filter(|name| words.contains(name))).collect()
}

/// The profiles the server keeps: each one's ID and bytes.
fn profiles(host: &Host) -> Result<Vec<(String, Vec<u8>)>, String> {
    let folder = host.reports().join("profiles");
    let entries = fs::read_dir(&folder).map_err(|err| format!("{}: {err}", folder.display()))?;
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.map_err(|err| err.to_string())?.path();
        if path.extension().is_some_and(|kind| kind == "json") {
            let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let bytes = fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            found.push((id, bytes));
        }
    }
    Ok(found)
}

fn expect_profiles(host: &Host, count: usize) -> Result<(), String> {
    let kept = profiles(host)?.len();
    if kept != count {
        return Err(format!("the server keeps {kept} profiles, not {count}"));
    }
    Ok(())
}

/// The one profile the server keeps.
fn the_profile(host: &Host) -> Result<(String, Vec<u8>), String> {
    let mut kept = profiles(host)?;
    match (kept.pop(), kept.is_empty()) {
        (Some(profile), true) => Ok(profile),
        _ => Err("the server does not keep exactly one profile".into()),
    }
}

/// `hardware share list` has the profile by the first 8 digits of its ID,
/// `text` gives its bytes again, and `delete` takes it off the server.
fn a_profile_is_listed_and_deleted(vm: &mut Vm, host: &Host, id: &str) -> Result<(), String> {
    let short = &id[..8];
    run(vm, "hardware share list", SEND_SECONDS, &[short])?;
    run(
        vm,
        &format!(
            "hardware share text {short} > /tmp/t.json; [ \"$(digest /tmp/t.json)\" = \"$N\" ] && \
             echo \"kept $((6 * 7))\""
        ),
        SEND_SECONDS,
        &["kept 42"],
    )?;
    run(
        vm,
        &format!("hardware share delete {short}"),
        SEND_SECONDS,
        &["Deleted. If it was counted, it leaves the totals with the next count."],
    )?;
    expect_profiles(host, 0)
}

/// With the server stopped, S at the preview leaves the profile waiting;
/// reportd sends it once the server is back. It says that it is not the
/// machine's first, though the first one is deleted, and holds the stick
/// again.
fn a_profile_waits_for_the_server(vm: &mut Vm, host: &mut Host) -> Result<(), String> {
    host.stop_server();
    answer_prompt(vm, "$", "clear; hardware share")?;
    wait_for_end(vm, "or Q to quit:", SEND_SECONDS)?;
    vm.type_text("S")?;
    shown_within(vm, &["The profile waits to be sent"], SEND_SECONDS)?;
    run(
        vm,
        "echo \"waits $(hardware share list --json | grep -c '\"tries\":')\"",
        SEND_SECONDS,
        &["waits 1"],
    )?;
    host.start_server()?;
    as_root(vm, host, "due.sh")?;
    let deadline = Instant::now() + Duration::from_secs(RETRY_SECONDS);
    while profiles(host)?.is_empty() {
        if Instant::now() >= deadline {
            return Err(format!("the profile did not go within {RETRY_SECONDS} s"));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let (_, sent) = the_profile(host)?;
    check_profile(&String::from_utf8_lossy(&sent), false)?;
    run(
        vm,
        "echo \"waits $(hardware share list --json | grep -c '\"tries\":')\"",
        SEND_SECONDS,
        &["waits 0"],
    )
}

/// bob may not draft a profile of the machine, nor see what was sent.
fn one_who_is_no_administrator_is_refused(vm: &mut Vm, host: &Host) -> Result<(), String> {
    vm.press(&["alt-f2"])?;
    vm.expect_anywhere("consoled: started /system/commands/login on tty2 as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION}")])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    vm.expect_anywhere("authd: bob signed in on pts/")?;
    for (command, status) in
        [("hardware share draft --json", "draft 3"), ("hardware share list", "list 3")]
    {
        let label = status.split(' ').next().unwrap_or_default();
        run(
            vm,
            &format!("{command}; echo \"{label} $?\""),
            SEND_SECONDS,
            &["only an administrator shares", status],
        )?;
    }
    expect_profiles(host, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_found_however_it_is_written_and_a_name_as_a_word() {
        assert_eq!(private_in("Model hwp-nvme 7q4x"), ["HWPNVME7Q4X"]);
        assert_eq!(private_in("NIC 5254009A7B3C"), ["52:54:00:9a:7b:3c"]);
        assert_eq!(private_in("Alice's PC, Pinetree7"), ["pinetree7", "alice"]);
        assert!(private_in("Bobcat Lake, Test Maker, 8086:100e").is_empty());
    }

    #[test]
    fn a_profile_with_the_parts_and_fields_the_test_wants_passes() {
        let text = concat!(
            "\"format\": \"dukovo-hardware-profile 1\",\n\"first_share\": true,\n",
            "{\"maker\": \"Test Maker\", \"model\": null, \"family\": null}\n",
            "\"board\": {\"maker\": null, \"name\": null}\n",
            "{\"bus\": \"pci\", \"id\": \"8086:100e\", \"marked\": \"problems\"}\n",
            "{\"bus\": \"usb\", \"id\": \"08e6:4433\", \"driver\": null, \"state\": \
             \"no-driver\"}\n{\"bus\": \"nvme\", \"model\": \"QEMU NVMe Ctrl\"}\n",
        );
        assert_eq!(check_profile(text, true), Ok(()));
        assert!(check_profile(text, false).is_err());
        let with_stick = format!("{text}{{\"bus\": \"usb\", \"id\": \"46f4:0001\"}}\n");
        assert!(check_profile(&with_stick, true).is_err());
        assert!(check_profile(&format!("{text}serial HWPSYS5521\n"), true).is_err());
    }
}
