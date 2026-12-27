// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of code (ADR 1358), with code-test
//! (`userspace/programs/code-test`) as the app that shows some. Spark starts
//! coded(8) when the app connects, coded starts a code-parser(8) for it, and
//! a number in the app's text gets its color.
//!
//! The parser reads what anybody may have written, so it holds no more than
//! its thread, its memory, random numbers and the socket to the app: no
//! folder, no network, no log and no way to start a program. Then coded is
//! started again, which ends the parser: a signal from the console does not
//! reach a service's process. The app goes on, gets another parser, and what
//! is typed has its color. Once the app ended, no parser is left.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "code-service",
    about: "the colors of code (ADR 1358): coded starts with the first app that asks, and a number in the app's text gets its color from a parser that holds its thread, its memory, random numbers and one socket to the app and nothing else; coded starts again, which ends the parser, and another colors what the app types; with the app the parser ends",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: code_service,
    disks: &[],
    second: None,
};

/// The app, which types a number once the file `/tmp/type` is there, and then
/// ends. Its words go to a file, so that no line comes into one that is typed.
const APP: &str = "(until [ -e /tmp/type ]; do sleep 0.1; done; echo) | \
                   /system/tests/posix/code-test >/tmp/said 2>&1 &";

/// What the parser holds, without its own thread, memory and random numbers.
const HOLDS: &str = "lsof -c code-parser | tail -n +2 | grep -Evw 'thd|spc|rnd|cwd'";

/// Runs `command` at the console and waits until it shows `wanted`, which the
/// command must not have in it.
fn shows(vm: &mut Vm, command: &str, wanted: &str) -> Result<(), String> {
    answer_prompt(vm, "#", &format!("clear; {command}"))?;
    vm.expect_screen(&[wanted])
}

/// The shell's words that wait until `condition` holds, ten seconds at most.
fn until(condition: &str) -> String {
    format!("i=0; until {condition} || [ $i = 100 ]; do sleep 0.1; i=$((i + 1)); done")
}

fn code_service(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    shows(vm, "echo \"$(pgrep -c -x coded) run before\"", "0 run before")?;

    let colored = until("grep -q color /tmp/said");
    shows(
        vm,
        &format!("{APP} {colored}; cat /tmp/said"),
        "code-test: numbers with their color: 1",
    )?;
    vm.expect_anywhere("spark: started coded (/system/commands/coded) as process ")?;
    shows(
        vm,
        &format!(
            "{HOLDS}; echo \"$(pgrep -c -x code-parser) holds $({HOLDS} | wc -l), \
             $({HOLDS} | grep -c -i sock) of them sockets\""
        ),
        "1 holds 1, 1 of them sockets",
    )?;

    let another = until("{ p=$(pgrep -x code-parser) && [ \"$p\" != $first ]; }");
    shows(
        vm,
        &format!(
            "first=$(pgrep -x code-parser); service coded restart -q; {another}; \
             echo \"another: $([ -n \"$p\" ] && [ \"$p\" != $first ] && echo it runs)\""
        ),
        "another: it runs",
    )?;
    let colored = until("grep -q 2 /tmp/said");
    shows(
        vm,
        &format!("touch /tmp/type; {colored}; cat /tmp/said"),
        "code-test: numbers with their color: 2",
    )?;
    let gone = until("! pgrep -x code-parser >/dev/null");
    shows(vm, &format!("{gone}; echo \"$(pgrep -c -x code-parser) left\""), "0 left")?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
