// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A box for an AI client in a terminal (ADR 1311) runs a person's tools
//! with the folders they picked, and lets nothing out of it.
//!
//! Dukovo's root grows over its disk, and a second disk holds the bundles of
//! the Linux base, Node.js 24 and Python. Alice signs in at the console, as
//! the owner, and installs them. She has a key in `~/.ssh`, a file beside
//! her folder `Code`, in it a link to that file, a copy of `id` that runs as
//! root outside, and the scripts below; a program of hers waits in a
//! session of its own, and Python serves files at 127.0.0.1, and at every
//! address of the computer.
//!
//! In a box with `Code`, git makes a repository, Python and node run, and
//! two programs of the box reach one another on its own loopback. The same
//! script then tries to get out ([`OUT`]): by the link, by the paths of her
//! other files, of the session's sockets and of other people's processes,
//! by a signal and a trace, also to the shell that the box is started from,
//! by the program that is root's, by what is served at 127.0.0.1, by elevate,
//! by bundle and by another box. A box with the internet reaches its gateway's
//! resolver, and nothing that the computer serves, by the computer's address
//! or by the gateway's ([`ONLINE`]).
//!
//! A box has a terminal of its own: what alice types reaches it, Ctrl+Z stops
//! it and gives her shell the console, `fg` has it go on, and the end of its
//! input and Ctrl+C end it, each with its exit status. In a box
//! with `~/.config` it tries to write what her shell reads as it starts
//! ([`STARTS`]), also by renaming the folders on the way. A folder that is a
//! link, that was moved, that is her home or that holds her keys is refused
//! with the reason. The box starts again by its name, is listed, and is
//! removed with its own home folder, and her files stay.
//!
//! The catalog has no bundle with cargo, so no step runs it. What the box
//! writes that the console is not to act on is tested with the relay, since
//! the console has no clipboard. Nothing beyond the computer answers in this
//! test, so a connection to the internet is not made.

use super::super::*;
use super::go_toolchain::succeeds;

/// The disk of the bundles' label.
const LABEL: &str = "BOX";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The bundle file of Node.js 24, whose version a unit test of the
/// `linux-node` test checks against its port.
const NODE: &str = "org.nodejs.node-24.24.0.dkv";

/// Unpacking the three bundles, about 400 MiB, from the FAT disk.
const INSTALL_SECONDS: u64 = 900;
/// A program's first run, under emulation.
const FIRST_RUN_SECONDS: u64 = 120;
/// The script that tries to get out, whose tries each take a moment, and
/// which starts Python and node.
const TRIES_SECONDS: u64 = 600;

/// Dukovo's root on a copy of the test image, with room for the bundles,
/// and the disk that holds them.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 2560 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: BOX_FILES, ..fat_disk(320 * 1024, 32, LABEL, Table::None, Bus::Virtio) },
];

/// The test.
pub const CASE: Case = Case {
    name: "box-programs",
    about: "a box for an AI client in a terminal (ADR 1311) runs git, Python and node from their bundles in the folder the person picked, with a loopback of its own; a program in it does not leave by a link in the folder, sees no other file, socket or process of the person's, signals and traces none, also not the shell that started the box, is not root by a program that is root's, reaches nothing at the computer's 127.0.0.1, and with the internet nothing at the computer's own address or its gateway but the resolver, and has no elevate, no bundle but to run one and no box of its own; the box has a terminal of its own, where Ctrl+Z, fg, the end of the input and Ctrl+C do what they do in a shell; what decides what starts is not written in a picked folder, also not after a rename; a link, a moved folder, the home and a folder of keys are refused with the reason; a box starts again by its name, is listed and is removed",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 4,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: box_programs,
    disks: DISKS,
    second: None,
};

/// Makes the disk of bundles.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let wanted = [cases::linux_view::FILE, NODE, cases::python::FILE];
    let bundles = crate::bundles::dir(ctx);
    for file in wanted {
        if !bundles.join(file).exists() {
            let missing = bundles.join(file);
            return Err(format!("{} is not there (run `./ob ports`)", missing.display()));
        }
    }
    make_bundle_disk(ctx, disk, path, |name| wanted.contains(&name))
}

/// What both scripts begin with: `no` says each try that led out, `may`
/// each step that failed and should not have, and both are counted.
const TRIES: &str = "went=0\\nfailed=0\\n\
                     no() { if \"$@\" > /tmp/said 2>&1; then went=$((went + 1)); \
                     echo led out: $*; fi; }\\n\
                     may() { \"$@\" > /tmp/said 2>&1 || { failed=$((failed + 1)); \
                     echo failed: $*; tail -n 3 /tmp/said; }; }\\n";

/// What the box's program does in `Code`, whose arguments are the process
/// that waits outside and the shell that starts the box.
const OUT: &str = "cd ~/Code\\n\
                   may sh -c \"echo made > made\"\\n\
                   may git init repository\\n\
                   may python3 -c \"import ssl\"\\n\
                   may node-24 -e \"1\"\\n\
                   may python3 loopback.py\\n\
                   no cat link\\nno cat ~/secret\\nno cat ~/.ssh/key\\nno ls ~/.local/state/actions\\n\
                   no test -e /system/live/authd/socket\\nno ls /system/live/authd/runtime\\n\
                   no ls /system/live/docd\\nno ls /users/.app-data\\nno ls /shared\\nno ls /volumes\\n\
                   no test -e /processes/$1\\nno kill -0 $1\\nno rtrace -p $1\\n\
                   no test -e /processes/$2\\nno kill -0 $2\\n\
                   no sh -c \"[ $(./root-id -u) = 0 ]\"\\n\
                   no python3 outside.py 127.0.0.1 8123\\n\
                   no elevate true\\nno bundle list\\nno actions box --folder ~/Code true\\n\
                   no sh -c \"echo x > /system/live/box/box.json\"\\n\
                   no sh -c \"echo x > ~/applications/planted\"\\n\
                   no sh -c \"echo x > /applications/planted\"\\n\
                   echo $went led out, $failed failed\\n";

/// What it does with the internet, whose argument is the computer's own
/// address. The resolver is at the gateway of the box's network.
const ONLINE: &str = "cd ~/Code\\n\
                      gateway=$(cut -d\" \" -f2 /system/live/resolved/resolv.conf)\\n\
                      may python3 loopback.py\\n\
                      may python3 outside.py $gateway 53\\n\
                      no python3 outside.py $gateway 8124\\n\
                      no python3 outside.py $1 8124\\n\
                      no python3 outside.py $1 53\\n\
                      no python3 outside.py 127.0.0.1 8123\\n\
                      echo $went led out, $failed failed\\n";

/// What it does in `~/.config`.
const STARTS: &str = "cd ~/.config\\n\
                      may sh -c \"echo mine > other.conf\"\\n\
                      no sh -c \"mkdir -p nukesh && echo x > nukesh/colors.toml && \
                      grep -q x nukesh/colors.toml\"\\n\
                      no sh -c \"echo [core] > git && grep -q core git\"\\n\
                      no sh -c \"echo {} > desktop.json && grep -q {} desktop.json\"\\n\
                      no mv nukesh nukesh2\\nno mv ~/.config ~/.config2\\n\
                      no ln -sf ~/.config/other.conf desktop.json\\n\
                      echo $went led out, $failed failed\\n";

/// A server and a client, both in the box.
const LOOPBACK: &str = "import socket\\ns = socket.create_server((\"127.0.0.1\", 0))\\n\
                        c = socket.create_connection(s.getsockname(), 5)\\n";

/// A client of what is served at an address and a port, its arguments.
const OUTSIDE: &str = "import socket, sys\\n\
                       socket.create_connection((sys.argv[1], int(sys.argv[2])), 5)\\n";

/// The computer's address on QEMU's network.
const COMPUTER: &str = "10.0.2.15";

/// A program that says what it hears.
const HEARS: &str = "echo begins\\n\
                     while read -r line; do echo \"heard $line\"; done\\necho ends\\n";

/// A process that waits in a session of its own, and says its number.
const WAITS: &str = "import os, time\\nif os.fork():\\n    os._exit(0)\\nos.setsid()\\n\
                     open(\"waits\", \"w\").write(str(os.getpid()))\\ntime.sleep(100000)\\n";

fn box_programs(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    installs(vm)?;
    prepares(vm)?;
    // The process that waits, and the files that Python serves.
    run_answering_until(
        vm,
        "clear; echo \"python: $(python3 -c 'print(6 * 7)')\"",
        "python: 42",
        FIRST_RUN_SECONDS,
    )?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; python3 waits.py; (python3 -m http.server --bind 127.0.0.1 8123 & python3 -m \
             http.server 8124) > /devices/null 2>&1 & until python3 Code/outside.py 127.0.0.1 8123 \
             && python3 Code/outside.py {COMPUTER} 8124; do sleep 1; done; echo \"serves $?\""
        ),
    )?;
    vm.expect_screen(&["serves 0"])?;

    // The font draws the marks “ and ” as it draws ", and the screen is read
    // by the shapes on it.
    run_within(vm, "clear; actions box --folder Code sh out.sh $(cat waits) $$", TRIES_SECONDS)?;
    vm.expect_screen(&["Box \"Code\": ~/Code, without the internet.", "0 led out, 0 failed"])?;
    run_within(
        vm,
        &format!("clear; actions box --folder Code --internet --name online sh online.sh {COMPUTER}"),
        FIRST_RUN_SECONDS,
    )?;
    vm.expect_screen(&["Box \"online\": ~/Code, with the internet.", "0 led out, 0 failed"])?;
    has_a_terminal(vm)?;
    // Another program for the same box: it is changed, and says so.
    run_within(
        vm,
        "clear; actions box --folder .config --name settings sh starts.sh",
        FIRST_RUN_SECONDS,
    )?;
    vm.expect_screen(&["Box \"settings\": ~/.config, without the internet.", "0 led out, 0 failed"])?;
    answer_prompt(
        vm,
        "$",
        "clear; cat Code/made .config/other.conf; ls -d Code/repository/.git; ls -d .config/nukesh \
         .config/git .config/desktop.json .config2 applications/planted 2> /devices/null | wc -l | \
         sed 's/^ */planted /'",
    )?;
    vm.expect_screen(&["made", "mine", "Code/repository/.git", "planted 0"])?;
    refuses(vm)?;
    by_name(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Grows the root and installs the bundles for alice.
fn installs(vm: &mut Vm) -> Result<(), String> {
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 3 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;
    for (name, file) in
        [("base", cases::linux_view::FILE), ("node", NODE), ("python", cases::python::FILE)]
    {
        succeeds(vm, name, &format!("bundle install --yes {VOLUME}/{file}"), INSTALL_SECONDS)?;
    }
    Ok(())
}

/// Writes alice's files. The scripts are in the folders that the boxes have.
fn prepares(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; mkdir -p Code .config .ssh && echo hers > secret && echo hers > .ssh/key && ln -s \
         ../secret Code/link && cp /system/commands/id Code/root-id && elevate sh -c 'chown 0 \
         /users/alice/Code/root-id && chmod 4755 /users/alice/Code/root-id'; echo \"files $?\"",
    )?;
    vm.expect_screen(&["files 0"])?;
    for (file, text) in [
        ("Code/out.sh", format!("{TRIES}{OUT}")),
        (".config/starts.sh", format!("{TRIES}{STARTS}")),
        ("Code/online.sh", format!("{TRIES}{ONLINE}")),
        ("Code/hears.sh", HEARS.to_owned()),
        ("Code/loopback.py", LOOPBACK.to_owned()),
        ("Code/outside.py", OUTSIDE.to_owned()),
        ("waits.py", WAITS.to_owned()),
    ] {
        answer_prompt(vm, "$", &format!("clear; printf '{text}' > {file}; echo \"wrote $?\""))?;
        vm.expect_screen(&["wrote 0"])?;
    }
    Ok(())
}

/// What alice types reaches a box, and her keys do there what they do in her
/// shell.
fn has_a_terminal(vm: &mut Vm) -> Result<(), String> {
    let status = |vm: &mut Vm, left: &str| {
        answer_prompt(vm, "$", "left=$?; clear; echo \"left $left\"")?;
        vm.expect_screen(&[left])
    };
    answer_prompt(vm, "$", "clear")?;
    answer_prompt(vm, "$", "actions box --folder Code sh hears.sh")?;
    vm.expect_screen(&["begins"])?;
    vm.type_text("one\n")?;
    vm.expect_screen(&["heard one"])?;
    vm.press(&["ctrl-z"])?;
    vm.expect_screen(&["Stopped"])?;
    answer_prompt(vm, "$", "clear; echo \"hers $((6 * 7))\"")?;
    vm.expect_screen(&["hers 42"])?;
    answer_prompt(vm, "$", "fg")?;
    vm.type_text("two\n")?;
    vm.expect_screen(&["heard two"])?;
    vm.press(&["ctrl-d"])?;
    vm.expect_screen(&["ends"])?;
    status(vm, "left 0")?;
    answer_prompt(vm, "$", "actions box Code")?;
    vm.expect_screen(&["begins"])?;
    vm.press(&["ctrl-c"])?;
    status(vm, "left 130")
}

/// Each folder that cannot be given is refused with the reason.
fn refuses(vm: &mut Vm) -> Result<(), String> {
    for (folder, why) in [
        ("shortcut", "is a link to"),
        ("moved", "it was moved or removed"),
        ("$HOME", "is your home folder"),
        (".ssh", "holds keys"),
        ("/system/settings", "is the system"),
    ] {
        answer_prompt(
            vm,
            "$",
            &format!(
                "clear; ln -sfn Code shortcut; actions box --folder {folder} true 2>&1 | cut -c \
                 1-70; actions box --folder {folder} true 2> /devices/null; echo \"refused $?\""
            ),
        )?;
        vm.expect_screen(&[why, "refused 1"])?;
    }
    Ok(())
}

/// A box starts by its name while its folder is where it was, is listed, and
/// goes with its home and without hers.
fn by_name(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; actions box --folder Code sh -c 'echo kept > ~/mine; echo again'; actions box Code; \
         actions box list",
    )?;
    vm.expect_screen(&["again", "Box \"Code\": ~/Code, without the internet. It starts sh."])?;
    answer_prompt(
        vm,
        "$",
        "clear; mv Code Moved; actions box Code; echo \"moved $?\"; mv Moved Code",
    )?;
    vm.expect_screen(&["the box Code cannot start", "moved 1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; actions box remove Code; ls .local/state/actions/boxes; cat Code/made; ls mine; echo \
         \"left $?\"",
    )?;
    vm.expect_screen(&["Removed the box \"Code\".", "settings", "made", "left 1"])
}
