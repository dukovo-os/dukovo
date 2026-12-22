// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A DukUI app that follows the machine around it (design sections 18.2,
//! 18.6 and 18.7). alice signs in and has a helper wait as root for the
//! two steps that need root, then starts a window server built for test
//! images, as the `dukui-input` test does, from the same disk of programs,
//! and runs a script as the desktop's command. The script starts one whole
//! DukUI app, `dukui-test time`, which says what it hears; everything goes
//! to the kernel's log, where the host reads it:
//!
//! - the app says a tick each second, with the frames the display showed
//!   it, and holds the kernel's count of the power supplies' changes open;
//! - a file it follows is written, renamed and removed, and it says each;
//! - the driver says that the machine runs on its battery and saves power,
//!   as sessiond would (ADR 1183), then that it is on mains again: the app
//!   hears both;
//! - its window is minimized: the ticks stop, and the app uses next to no
//!   processor time;
//! - the helper sets the clock to 2031: the app hears that the clock was
//!   set and that the day is another, though no tick wakes it;
//! - the helper sets the time zone to Tokyo's: the app hears of it;
//! - Alt+Tab brings the window back, and the ticks go on;
//! - the host pulls the network cable and plugs it in again: netd says so
//!   in its state file, and the app that it is offline, then online
//!   (ADR 1174);
//! - Alt+F4 closes the window, and the desktop ends with the script.

use super::super::*;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs, and with the word `helper` the root one's
/// steps: each waits for a file that the desktop's script makes in alice's
/// home, which both see, as each account has a `/tmp` of its own.
///
/// `phase` says which step begins, and has `heard` look only at what the
/// app says from there on. `busy` is the nanoseconds of processor time the
/// app has used, and `ticks` how many ticks it has said.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
H=/users/alice/dukui-time
wanted() { n=0; until [ -e $H/$1 ]; do n=$((n + 1)); if [ $n -gt 1800 ]; then echo "dukui-time: nobody wanted $1" >$L; exit 1; fi; sleep 0.2; done; }
helper() {
service timed stop
echo "dukui-time: helper $?" >$L
wanted clock
timedatectl set-time '2031-03-04 05:06:07'
echo "dukui-time: set the clock $?" >$L
wanted zone
timedatectl set-timezone Asia/Tokyo
echo "dukui-time: set the zone $?" >$L
}
if [ "$1" = helper ]; then trap '' HUP; helper </dev/null >$L 2>&1 & exit 0; fi
O=$H/said
S=0
: >$O
phase() { S=$(wc -l <$O); echo "dukui-time: $1" >$L; }
since() { tail -n +$((S + 1)) $O; }
heard() { n=0; until since | grep -q "$1"; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "dukui-time: no $1" >$L; return 1; fi; sleep 0.2; done; }
busy() { sed -n 's/^cpu_ns: //p' /processes/$P/status; }
ticks() { grep -c '^tick ' $O; }
echo one >$H/plans.txt
phase start
$D/dukui-test time $H/plans.txt 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiTime 60 >$L 2>&1
heard '^tick [0-9]* frames [1-9]' && echo 'dukui-time: ticks' >$L
heard '^network Online' && echo 'dukui-time: online' >$L
P=$(pgrep -f 'dukui-test time')
grep -q /kernel/supply_changes /processes/$P/files && echo 'dukui-time: follows the supplies' >$L
phase file
echo two, longer >$H/plans.txt
heard '^file changed' && mv $H/plans.txt $H/notes.txt &&
heard '^file renamed notes.txt' && rm $H/notes.txt &&
heard '^file removed' && echo 'dukui-time: followed the file' >$L
phase battery
$D/dukui-driver power battery saving >$L 2>&1
heard '^power Battery saving true' && echo 'dukui-time: on battery' >$L
$D/dukui-driver power mains >$L 2>&1
heard '^power Mains saving false' && echo 'dukui-time: on mains' >$L
phase minimize
$D/dukui-driver keys super+down >$L 2>&1
sleep 3
T=$(ticks) B=$(busy)
sleep 5
T=$(($(ticks) - T)) B=$((($(busy) - B) / 1000000))
echo "dukui-time: minimized, $T ticks and $B ms in 5 s" >$L
[ $T -eq 0 ] && [ $B -lt 25 ] && echo 'dukui-time: rests' >$L
phase clock
: >$H/clock
heard '^heard ClockChanged' && heard '^heard DayChanged' &&
heard '^clock .* 2031-03-04$' && echo 'dukui-time: heard the clock' >$L
phase zone
: >$H/zone
heard '^clock Asia/Tokyo ' && echo 'dukui-time: heard the zone' >$L
phase restore
$D/dukui-driver keys alt+tab >$L 2>&1
heard '^tick ' && echo 'dukui-time: shows again' >$L
phase unplug
heard '^network Offline' && echo 'dukui-time: heard the cable go' >$L
phase plug
heard '^network Online' && echo 'dukui-time: heard the cable come' >$L
phase close
$D/dukui-driver keys alt+f4 >$L 2>&1
wait
echo 'dukui-time: done' >$L
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_TIME_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-time",
    about: "a DukUI app that follows the machine around it: dukui-test time says a tick each second and what became of a file that is written, renamed and removed; it hears that the machine runs on its battery and saves power, and that it is on mains again; with its window minimized the ticks stop and it uses next to no processor time, and it hears the clock set to another day and the time zone changed all the same; the ticks go on once Alt+Tab brings it back; it hears the network cable pulled and plugged in, which netd says in /system/live/network/state (ADR 1174); Alt+F4 closes it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The desktop tests' card and tablet, and a network card whose cable
    // the host pulls.
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
        "-device",
        "virtio-tablet-pci,display=gpu0",
        "-netdev",
        "user,id=n0",
        "-device",
        "virtio-net-pci,netdev=n0",
    ],
    script: dukui_time,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn dukui_time(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    vm.expect_anywhere("netd: net0 has 10.0.2.15/24")?;

    // The helper outlives the command that starts it, whose terminal hangs
    // up as it ends.
    answer_prompt(vm, "$", "clear; mkdir ~/dukui-time; elevate -v; echo \"unlocked $?\"")?;
    answer_prompt(vm, "unlock elevate in this pane:", "queen of hearts")?;
    vm.expect_screen(&["unlocked 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; elevate sh {VOLUME}/run.sh helper; echo \"helper $?\""),
    )?;
    vm.expect_screen(&["helper 0"])?;
    vm.expect_anywhere("dukui-time: helper 0")?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // The window shows, counts the seconds and follows its file.
    for marker in ["start", "ticks", "online", "follows the supplies", "followed the file"] {
        vm.expect_anywhere(&format!("dukui-time: {marker}"))?;
    }

    // What the window server says of the power reaches it.
    for marker in ["battery", "on battery", "on mains"] {
        vm.expect_anywhere(&format!("dukui-time: {marker}"))?;
    }

    // Nobody can see it, and it does nothing.
    for marker in ["minimize", "rests"] {
        vm.expect_anywhere(&format!("dukui-time: {marker}"))?;
    }

    // The clock and the zone are set while no tick wakes the app, which
    // would find a new day by itself.
    for marker in ["set the clock 0", "heard the clock", "set the zone 0", "heard the zone"] {
        vm.expect_anywhere(&format!("dukui-time: {marker}"))?;
    }
    vm.expect_anywhere("dukui-time: shows again")?;

    // The cable is pulled, and plugged in again.
    vm.expect_anywhere("dukui-time: unplug")?;
    vm.monitor("set_link n0 off")?;
    vm.expect_anywhere("dukui-time: heard the cable go")?;
    // The script listens from this line on.
    vm.expect_anywhere("dukui-time: plug")?;
    vm.monitor("set_link n0 on")?;
    vm.expect_anywhere("dukui-time: heard the cable come")?;

    // The window is closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-time: done")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str =
        include_str!("../../../../../userspace/programs/dukui/dukui-test/src/time.rs");
    const THIS: &str = include_str!("dukui-time.rs");

    #[test]
    fn the_script_is_shell() {
        let checked =
            std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    }

    /// What the script says of a step that went well, the host waits for.
    #[test]
    fn the_host_waits_for_all_the_script_says_went_well() {
        let said = SCRIPT.split("&& echo 'dukui-time: ").skip(1);
        let markers: Vec<&str> = said.filter_map(|rest| rest.split('\'').next()).collect();
        assert_eq!(markers.len(), 12, "{markers:?}");
        let host = THIS.split("fn dukui_time(").nth(1).expect("the test's function");
        for marker in markers {
            assert!(host.contains(marker), "{marker}");
        }
    }

    #[test]
    fn the_script_waits_for_lines_the_app_says() {
        for line in [
            "tick ",
            "network ",
            "power ",
            "file changed",
            "file renamed ",
            "file removed",
            "clock ",
        ] {
            assert!(SCRIPT.contains(&format!("'^{line}")), "{line}");
            assert!(APP.contains(&format!("\"{line}")), "{line}");
        }
        assert!(APP.contains("\"org.dukovo.DukuiTime\"") && SCRIPT.contains("org.dukovo.DukuiTime"));
    }
}
