// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A desktop that ends or hangs is started again, and takes no window with
//! it (ADR 1201).
//!
//! No signal reaches a program of a screen session from outside it, an
//! administrator's neither, so nobody can end desktopd there. alice starts
//! the window server built for test images, with the feature `test-input`,
//! at a console instead: told to, that one has desktopd too, and the script
//! it runs as the desktop's command may end it, as one of alice's programs
//! in the same session. `dukui-test window --name one` says what it hears,
//! and `dukui-driver` presses the keys.
//!
//! The script ends the first desktopd: the window server says so and starts
//! another, and the window is there with the keyboard. It stops the second
//! one without ending it, and presses the Super key. That one does not
//! answer, so the window server shows its own list of windows, ends it and
//! starts a third, which it asks to do without the pictures that may have
//! ended the two before it. Escape puts the list away. The third has the
//! Super key: once its menu shows, what is typed is not the window's, until
//! Escape.
//!
//! What a person sees and can do in the time between, and what becomes of
//! a desktopd that ends again and again, is the window server's own tests'.

use super::super::*;
use super::desktop_start::drawn;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs. Its steps, and what the window says, go to
/// the kernel's log, where the host reads them; what the window server says
/// is in the file that its standard error is sent to.
///
/// `heard` waits until the window said a line, for a minute, and `quiet`
/// waits a second and fails when it did. `drew` waits until as many desktops
/// were drawn as it is given, and `desktopd` is the process of the last one
/// started. `keyboard` waits until 1 window has the keyboard, or 0.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
W=$HOME/windowd.said
O=${XDG_RUNTIME_DIR:-/tmp}/desktop-restart.said
: >$O
heard() { n=0; until grep -qs "$1" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "desktop-restart: no $1" >$L; return 1; fi; sleep 0.2; done; }
quiet() { sleep 1; if grep -qs "$1" $O; then echo "desktop-restart: the window heard $1" >$L; exit 1; fi; }
drew() { n=0; until [ "$(grep -c 'desktopd drew the desktop' $W)" -ge "$1" ]; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "desktop-restart: desktop $1 is not drawn" >$L; exit 1; fi; sleep 0.2; done; }
desktopd() { grep -o 'desktopd is started: process [0-9]*' $W | tail -n 1 | cut -d ' ' -f 5; }
keyboard() { n=0; until [ "$($D/dukui-driver windows 2>&1 | grep -c '^\*')" = "$1" ]; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "desktop-restart: $1 windows never had the keyboard" >$L; $D/dukui-driver windows >$L 2>&1; exit 1; fi; sleep 0.5; done; }
$D/dukui-test window --name one 2>&1 | tee -a $O >$L &
$D/dukui-driver wait org.dukovo.DukuiTest 60 >$L 2>&1
drew 1
keyboard 1
$D/dukui-driver keys a >$L 2>&1
heard 'key one a'
echo 'desktop-restart: ends the first' >$L
kill -KILL $(desktopd)
drew 2
keyboard 1
$D/dukui-driver keys b >$L 2>&1
heard 'key one b'
echo 'desktop-restart: stops the second' >$L
kill -STOP $(desktopd)
$D/dukui-driver keys super >$L 2>&1
drew 3
$D/dukui-driver keys escape >$L 2>&1
keyboard 1
$D/dukui-driver keys c >$L 2>&1
heard 'key one c'
echo 'desktop-restart: opens the Super menu' >$L
$D/dukui-driver keys super >$L 2>&1
keyboard 0
$D/dukui-driver keys d >$L 2>&1
quiet 'key one d'
$D/dukui-driver keys escape >$L 2>&1
$D/dukui-driver keys escape >$L 2>&1
keyboard 1
$D/dukui-driver keys e >$L 2>&1
heard 'key one e'
$D/dukui-driver tell one quit >$L 2>&1
wait
echo 'desktop-restart: done' >$L
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DESKTOP_RESTART_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-restart",
    about: "a desktop that ends or hangs is started again and takes no window with it (ADR 1201): a window server built with the feature test-input, from a disk, runs desktopd beside a script; the script ends desktopd, and the next one is started and the window has the keyboard still; that one, stopped without being ended, answers no more and is ended by the window server, which starts the third without the pictures that may have ended two; the Super key opens the third's menu, which has the keyboard until Escape",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: comes_back,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn comes_back(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; env WINDOWD_TEST_DESKTOPD=1 {VOLUME}/windowd sh {VOLUME}/run.sh \
             2>~/windowd.said; echo \"desktop $?\""
        ),
    )?;

    let (first, plain) = drawn(vm, None)?;
    if plain {
        return Err("the first desktopd is started without its pictures".to_owned());
    }
    vm.expect("desktopd ended: ")?;
    let (second, plain) = drawn(vm, Some(first))?;
    if plain {
        return Err("a desktopd that ended once is started without its pictures".to_owned());
    }
    vm.expect("desktopd does not answer, and is killed")?;
    let (_, plain) = drawn(vm, Some(second))?;
    if !plain {
        return Err("a desktopd is started with its pictures after two have ended".to_owned());
    }
    vm.expect_anywhere("desktop-restart: done")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_shell_and_finds_the_last_desktopd_started() {
        let checked =
            std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));

        let said = std::env::temp_dir().join(format!("desktop-restart-{}", std::process::id()));
        std::fs::write(
            &said,
            "desktop: desktopd is started: process 93\n\
             desktop: desktopd drew the desktop within 700 ms\n\
             desktop: desktopd ended: signal: 9 (SIGKILL)\n\
             desktop: desktopd is started: process 107, plain\n",
        )
        .unwrap();
        let function = SCRIPT.lines().find(|line| line.starts_with("desktopd()")).unwrap();
        let script = format!("W={}\n{function}\ndesktopd\n", said.display());
        let ran = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
        std::fs::remove_file(&said).unwrap();
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "107\n");
    }
}
