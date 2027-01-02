// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bundles run in a sandbox of their own (ADR 0225). Alice
//! signs in, as the owner, and installs two bundles of her own. The first
//! asks for no permission; its command is a script that runs in its
//! sandbox: its home is its data folder, which it may change and her
//! other programs do not reach (ADR 1099); it sees only its own folders of
//! alice's home, not her files; it cannot change the system's settings;
//! it holds no network capability, so it cannot make a socket; and it
//! finds no process outside its run (netgrant none apart, ADR 1481).
//! authd starts it, beside the run that asked (ADR 1098), and it is a job
//! of her shell's all the same: it takes a pipe, Ctrl+Z stops it, *fg* and
//! its next line go on, its exit status is the command's, and Ctrl+C ends
//! it. Two other programs of hers, one in the shell's session and one in
//! its own, it neither finds nor ends. A signal sent to the
//! process beside the `bundle run` alone reaches the command, and killing
//! that `bundle run` hangs the command up. It never asks for a program with
//! less than it has, so nothing runs beside it that would start one (ADR
//! 1472). The second asks to connect out
//! and to listen on ports 8000 to 8009 and 9000, and gets exactly that,
//! without the inbound right that would let other machines reach its
//! ports through the firewall (netgrant bundle, ADR 0334), or the local
//! right, so that it does not see discoverd's folder. The third asks for
//! the local network alone, network.local, which she allows on its first
//! run: it gets the local right and discoverd's folder, whose socket it
//! asks (netgrant nearby, ADRs 0337 and 0338). Each command is on her
//! PATH, a link to bundle(1) in her applications/commands, run by its
//! name or by bundle run.
//! A fourth says that it works in a terminal too (*terminal*): typed by
//! its name on the console, where no display is, it gets its arguments
//! and the terminal's input, output and error output, and its exit status
//! is the command's.
//! Unsealed by an administrator, a bundle no longer runs; removing one
//! removes its command. The power button ends it.

use super::super::*;
use super::help_session::as_root;

/// The test.
pub const CASE: Case = Case {
    name: "bundle-run",
    about: "bundles run in a sandbox of their own (ADR 0225): one that asks for no permission cannot make a socket, sees only its own data of alice's home and cannot change the system's settings, and is a job of the shell's that runs it, with its pipes, Ctrl+Z, fg, Ctrl+C, signals and exit status (ADR 1098); one that asks to connect out and listen on ports gets exactly that; one that asks for the local network gets the local right and discoverd once allowed (ADRs 0337, 0338); commands are on PATH as links to bundle(1); an app that works in a terminal too gets its arguments and the terminal's streams where no display is; an unsealed bundle does not run",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: bundle_run,
    disks: &[],
    second: None,
};

/// The first bundle's command: a script that tells what its sandbox
/// holds, then runs netgrant, which it carries, to check that it holds no
/// network capability and finds no process but its own. As `offline pass`
/// it passes its input on in capitals, as `offline wait` it waits for a
/// line, as `offline told` it says that it runs, and which signal ends it,
/// and as `offline reach` it runs [`REACH`].
const OFFLINE: &str = "#!/bin/sh\\ncase $1 in pass) exec tr a-z A-Z;; wait) echo waits; read line; \
                       echo heard $line; exit 7;; told) for s in HUP TERM; do trap \"echo told \
                       $s; exit 5\" $s; done; echo runs; while :; do sleep 1; done;; \
                       reach) shift; exec $(dirname $0)/reach $*;; \
                       esac\\necho home $HOME\\nls /users/alice\\ncat /users/alice/secret.txt\\n\
                       echo secret $?\\ntouch $HOME/kept\\necho data $?\\ntouch /system/settings/x\\n\
                       echo settings $?\\nexec $(dirname $0)/netgrant none apart\\n";

/// A script that says whether an app finds its own process, and which of
/// those whose numbers it is given it finds and can end: an x for each.
pub(super) const REACH: &str = "#!/bin/sh\\nall=/processes\\ntest -d $all || all=/proc\\n\
                                test -e $all/$$ && own=x\\nfor n; do test -e $all/$n && \
                                finds=x$finds; kill $n && ends=x$ends; done\\necho own \
                                ${own:-none}, finds ${finds:-none}, ends ${ends:-none}\\n";

/// The second bundle's permissions, as its manifest writes them.
const ONLINE: &str = r#"{"network.outbound": {"need": "required"}, "network.listen": {"need": "required", "ports": ["8000-8009", 9000]}}"#;

/// The third's.
const NEARBY: &str = r#"{"network.local": {"need": "required"}}"#;

/// The fourth's command: a script that tells its arguments, the display it
/// was given and the line it read, and writes to the error output.
const TERMINAL: &str = "#!/bin/sh\\necho words $*\\necho display ${WAYLAND_DISPLAY:-none}\\n\
                        read line\\necho read $line\\necho to the error output >&2\\nexit 3\\n";

/// What the fourth's manifest adds, the display being one it does without.
const WINDOWLESS: &str = r#""terminal": true, "permissions": {"display": {"need": "optional"}}"#;

fn bundle_run(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // The first: no permission, a script, and netgrant beside it. The
    // test image's homes are in the root's tmpfs, 1 MiB in all, so what
    // is installed goes as soon as it is.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; echo secret > secret.txt; bundle new org.example.offline offline > \
             /dev/null; cp /system/tests/posix/netgrant offline/bin/; printf '{OFFLINE}' > \
             offline/bin/offline; printf '{REACH}' > offline/bin/reach; chmod 755 \
             offline/bin/offline offline/bin/reach; bundle pack offline -o \
             offline.dkv > /dev/null; bundle install --yes offline.dkv | tail -1; rm -r offline \
             offline.dkv"
        ),
    )?;
    vm.expect_screen(&["installed org.example.offline 0.1.0, for you"])?;
    answer_prompt(vm, "$", "clear; bundle run org.example.offline; echo \"status $?\"")?;
    vm.expect_screen(&[
        "home /users/alice/app-data/offline",
        "app-data  applications",
        "secret 1",
        "data 0",
        "settings 1",
        "netgrant: Spark gave it no network",
        "netgrant: every check passed",
        "status 0",
    ])?;
    // Its data is out of alice's home, where she has no folder for it and
    // an administrator finds it (ADR 1099); its command is on her PATH.
    // The pane is locked again, for the password that is asked for later.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; ls app-data /users/.app-data 2>&1 | cut -d: -f3; {}; elevate -k; command -v \
             offline; readlink applications/commands/offline",
            as_root("ls /users/.app-data/1000/offline")
        ),
    )?;
    vm.expect_screen(&[
        "No such file or directory",
        "Permission denied",
        "kept",
        "/users/alice/applications/commands/offline",
        "/system/commands/bundle",
    ])?;
    is_a_job(vm)?;
    runs_apart(vm, "offline reach")?;
    // Unsealed by an administrator, it no longer runs.
    answer_prompt(
        vm,
        "$",
        "clear; sudo chmod 755 applications/offline; offline; echo \"status $?\"",
    )?;
    answer_prompt(vm, "chmod 755 applications/offline:", "queen of hearts")?;
    vm.expect_screen(&["is not sealed", "status 1"])?;
    // Removing it removes its command.
    answer_prompt(
        vm,
        "$",
        "clear; bundle remove --purge org.example.offline; echo \"links $(ls \
         applications/commands | wc -l)\"",
    )?;
    vm.expect_screen(&["removed org.example.offline 0.1.0, and its data", "links 0"])?;
    // The second: to connect out and listen on its ports, and no more.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle new org.example.online online > /dev/null; cp \
             /system/tests/posix/netgrant online/bin/online; sed -i 's/\"permissions\": \
             {{}}/\"permissions\": {ONLINE}/' online/manifest.json; bundle pack online -o \
             online.dkv > /dev/null; bundle install --yes online.dkv | grep -e Accept -e \
             installed; rm -r online online.dkv"
        ),
    )?;
    vm.expect_screen(&[
        "Accept connections on these ports: 8000-8009, 9000 (at install)",
        "installed org.example.online 0.1.0, for you",
    ])?;
    answer_prompt(vm, "$", "clear; online bundle; echo \"status $?\"")?;
    vm.expect_screen(&[
        "netgrant: Spark gave it the network to connect out and to listen on ports",
        "netgrant: every check passed",
        "status 0",
    ])?;
    // The third: the local network, asked about on its first run. The
    // second goes first, as the homes have no room for both.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle remove --purge org.example.online > /dev/null; bundle new \
             org.example.nearby nearby > /dev/null; cp \
             /system/tests/posix/netgrant nearby/bin/nearby; sed -i 's/\"permissions\": \
             {{}}/\"permissions\": {NEARBY}/' nearby/manifest.json; bundle pack nearby -o \
             nearby.dkv > /dev/null; bundle install --yes nearby.dkv | grep -e local -e \
             installed; rm -r nearby nearby.dkv"
        ),
    )?;
    vm.expect_screen(&[
        "Reach devices on your local network and see what discovery finds (on first use)",
        "installed org.example.nearby 0.1.0, for you",
    ])?;
    answer_prompt(vm, "$", "clear; nearby nearby; echo \"status $?\"")?;
    vm.expect_screen(&["[permission] ", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_anywhere("bundled: alice allowed org.example.nearby network.local")?;
    vm.expect_screen(&[
        "netgrant: Spark gave it the local network and discoverd",
        "netgrant: every check passed",
        "status 0",
    ])?;
    works_in_a_terminal(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The fourth bundle is an app that works in a terminal too: typed by its
/// name where no display is, it has the terminal as any command does. The
/// third goes first, as the homes have no room for both.
fn works_in_a_terminal(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle remove --purge org.example.nearby > /dev/null; bundle new \
             org.example.greet greet > /dev/null; printf '{TERMINAL}' > greet/bin/greet; chmod \
             755 greet/bin/greet; sed -i 's/\"permissions\": {{}}/{WINDOWLESS}/' \
             greet/manifest.json; bundle pack greet -o greet.dkv > /dev/null; bundle install \
             --yes greet.dkv | grep -e windows -e installed; rm -r greet greet.dkv"
        ),
    )?;
    vm.expect_screen(&[
        "works in a terminal without them",
        "installed org.example.greet 0.1.0, for you",
    ])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo typed | greet --help 2> said.txt; echo \"status $?\"; echo \"error: $(cat \
         said.txt)\"",
    )?;
    vm.expect_screen(&[
        "words --help",
        "display none",
        "read typed",
        "status 3",
        "error: to the error output",
    ])
}

/// An app whose command `reach` runs [`REACH`] finds and ends neither a
/// program of the same POSIX session nor ssh-agent, which has one of its
/// own, and alice's shell ends both after it (ADR 1481).
pub(super) fn runs_apart(vm: &mut Vm, reach: &str) -> Result<(), String> {
    let run = format!(
        "clear; eval $(ssh-agent) > /dev/null; sleep 600 & {reach} $! $SSH_AGENT_PID; for n in $! \
         $SSH_AGENT_PID; do kill $n && left=x$left; done; echo \"left ${{left:-none}}\"; \
         unset left"
    );
    answer_prompt(vm, "$", &run)?;
    vm.expect_screen(&["own x, finds none, ends none", "left xx"])
}

/// The first bundle's command is a job of alice's shell as any program is,
/// though authd started what runs in the sandbox (ADR 1098).
fn is_a_job(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", "clear; echo by pipe | offline pass; echo \"status $?\"")?;
    vm.expect_screen(&["BY PIPE", "status 0"])?;
    answer_prompt(vm, "$", "clear; offline wait")?;
    vm.expect_screen(&["waits"])?;
    vm.press(&["ctrl-z"])?;
    vm.expect_screen(&["Stopped"])?;
    answer_prompt(vm, "$", "clear; fg")?;
    vm.expect_screen(&["offline wait"])?;
    vm.type_text("again\n")?;
    vm.expect_screen(&["heard again"])?;
    answer_prompt(vm, "$", "echo \"status $?\"")?;
    vm.expect_screen(&["status 7"])?;
    answer_prompt(vm, "$", "clear; offline wait")?;
    vm.expect_screen(&["waits"])?;
    vm.press(&["ctrl-c"])?;
    answer_prompt(vm, "$", "echo \"status $?\"")?;
    vm.expect_screen(&["status 130"])?;
    // The runner is sent a signal, then the app itself, which is the first
    // process of its domain, and then the program that asked for it is
    // killed, which can pass nothing on.
    for (ends, told, status) in [
        ("pkill -f run-started", "told TERM", "status 5"),
        (
            r"kill $(ps -o pid,domain | sed -n 's/^ *\([0-9]*\).*\/app-.*/\1/p' | head -1)",
            "told TERM",
            "status 5",
        ),
        ("kill -9 $!", "told HUP", "status 137"),
    ] {
        let run = format!(
            "clear; offline told > told.txt & until grep -qs runs told.txt; do sleep 1; done; \
             echo \"asks $(pgrep -f run-less | wc -l)\"; {ends}; wait $!; echo \"status $?\"; \
             sleep 2; cat told.txt; rm told.txt; echo \"left $(pgrep -f run-started | wc -l)\""
        );
        answer_prompt(vm, "$", &run)?;
        vm.expect_screen(&["asks 0", told, status, "left 0"])?;
    }
    Ok(())
}
