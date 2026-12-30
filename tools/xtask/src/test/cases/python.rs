// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Python, the catalog's CPython, runs (ADR 0495), and loads compiled
//! packages through the dynamic linker (ADR 0911). Dukovo's root is on a
//! disk and grows over it, so that the bundles have room, and a second disk
//! holds the .dkv files of Python's two lines, 3.15 and 3.12 (ADR 0917),
//! four wheels the test builds, and the script that checks them. Alice
//! installs both lines for herself, in her own applications folder; python3
//! asks, with a warning, whether it may run with her access, then says it
//! is 3.15.3 on radix, having found its library there. Its modules in C
//! import, and TLS finds the system's root certificates. ctypes calls the C
//! library's strlen and has qsort call a function of Python's, which takes
//! a closure from libffi, and the kernel refuses no program memory that is
//! writable and executable. pip installs the wheels from the disk, with no
//! index: a module of the stable ABI imports and calls into the
//! interpreter; one that needs a library no folder holds fails to import
//! with an ImportError that names it, and the script goes on; two packages
//! hold a module of one file name, and each answers with its own letter.
//! Python writes every page of a mapping of a compressed file of the root
//! to a pipe, each read in by the write's copy, and the kernel stack holds
//! (ADR 0523). The interactive interpreter answers, recalls the previous
//! line with the up arrow through libedit, and so does a script that names
//! it on its #! line. Each line runs by its own name, python3.15 and
//! python3.12, and a folder whose .python-version says 3.12 runs 3.12 as
//! python3. A virtual environment has a pip of its own, which takes wheels
//! for Dukovo and none for Linux, and pip3 runs. A part of CPython's test
//! suite passes, ctypes, mapped files and SQLite's databases among it; the
//! lab's test runs the whole of it.

use super::super::*;
use super::go_toolchain::succeeds;

/// The disk of bundles' label.
const LABEL: &str = "BUNDLES";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The start of the names of Python's bundle files, both lines'.
const BUNDLE_PREFIX: &str = "org.python.python-";

/// The start of the name of the older line's bundle file, which the other
/// tests' disks of bundles leave out, so that they stay small and
/// `org.python.python-*` finds the one file on the `ansible` test's.
pub(in crate::test) const OLDER_LINE_PREFIX: &str = "org.python.python-3.12.";

/// The bundle files of the newest line, 3.15, and the older, 3.12.
pub(in crate::test) const FILE: &str = "org.python.python-3.15.3.dkv";
pub(in crate::test) const FILE_312: &str = "org.python.python-3.12.16.dkv";

/// What the kernel logs the first time a program that may not have memory
/// that is writable and executable asks for it.
const JIT_REFUSED: &str = "asked for memory that is writable and executable";

/// How long, in seconds, a bundle's install, pip's, the checks' and a
/// line's first run may take under emulation.
const INSTALL_SECONDS: u64 = 600;
const PIP_SECONDS: u64 = 600;
const CHECKS_SECONDS: u64 = 300;
const FIRST_RUN_SECONDS: u64 = 120;

/// Test files of CPython's suite that pass on Radix and take seconds
/// each under emulation: the language, its compression and hashing
/// modules, select, paths, terminals, ctypes, mapped files, and the
/// databases of dbm and shelve, which keep SQLite's write-ahead log.
const SUITE: &str = "test_grammar test_re test_zlib test_bz2 test_lzma test_zstd test_hashlib \
                     test_select test_pathlib test_pty test_ctypes test_mmap test_dbm \
                     test_dbm_sqlite3 test_shelve";

/// Dukovo's root on a copy of the test image with room after it, since the
/// 512 MiB of an image do not hold the system and both lines, and the bundles
/// with the wheels and the script that checks them.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 512 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: PYTHON_FILES, ..bundle_files_disk(192 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "python",
    about: "Python, the catalog's CPython, runs (ADR 0495): both lines, 3.15 and 3.12 (ADR 0917), installed for one person from their .dkv files, python3 asks whether it may run with her access and finds its library in her applications folder; its modules in C import, TLS finds the root certificates, ctypes calls the C library and is called back through a closure without memory that is writable and executable, pip installs wheels from a disk, one of which imports into the interpreter, one fails to import for a library it needs and Python goes on, and two hold modules of one file name that answer differently (ADR 0911); the interactive interpreter recalls a line with the up arrow, a script run by its #! line answers, python3.15 and python3.12 run their lines and a .python-version picks one for python3, a virtual environment has its own pip with Dukovo's platform tag, and a part of CPython's test suite passes",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // Each of the suite's two workers runs Python programs of its own.
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: python,
    disks: DISKS,
    second: None,
};

/// Makes the disk of bundles: Python's two lines, the wheels the test builds
/// (ADR 0913) in `wheels`, and the script that checks Python's use of them.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| name.starts_with(BUNDLE_PREFIX))?;
    let bundles = crate::bundles::dir(ctx);
    for file in [FILE, FILE_312] {
        if !bundles.join(file).exists() {
            return Err(format!(
                "{} is not there (run `./ob ports`)",
                bundles.join(file).display()
            ));
        }
    }
    // The wheels in a folder of their own name, which mcopy takes over whole.
    let staging = path.with_extension("wheels");
    let copied = (|| {
        let folder = staging.join(wheels::FOLDER);
        std::fs::create_dir_all(&folder)
            .map_err(|err| format!("making {}: {err}", folder.display()))?;
        for (name, bytes) in wheels::build(ctx)? {
            std::fs::write(folder.join(&name), bytes)
                .map_err(|err| format!("writing {name}: {err}"))?;
        }
        host_tool(
            std::process::Command::new("mcopy")
                .args(["-s", "-i"])
                .arg(path)
                .arg(&folder)
                .arg("::/"),
        )
    })();
    let _ = std::fs::remove_dir_all(&staging);
    copied?;
    add_disk_files(path, &[(wheels::CHECKS_FILE, wheels::CHECKS)])
}

/// Fails if the kernel has said that a program asked for memory that is
/// writable and executable, which a program without memory.jit may not
/// have: Python's closures, which ctypes makes, come from libffi's static
/// trampolines, mapped from a file, and need none.
fn no_jit_refused(vm: &Vm) -> Result<(), String> {
    match vm.log().lines().find(|line| line.contains(JIT_REFUSED)) {
        Some(line) => Err(format!("the kernel refused a program memory it may not have: {line}")),
        None => Ok(()),
    }
}

/// Runs the checks of one `group` of the script on the disk, which print
/// `GROUP N of M` last, and shows what did not hold and that line.
fn checks(vm: &mut Vm, group: &str, count: usize) -> Result<(), String> {
    run_within(
        vm,
        &format!("clear; python3 {VOLUME}/{} {group} > /tmp/{group} 2>&1", wheels::CHECKS_FILE),
        CHECKS_SECONDS,
    )?;
    answer_prompt(vm, "$", &format!("clear; grep -v '^ok-' /tmp/{group}"))?;
    vm.expect_screen(&[&format!("{group} {count} of {count}")])
}

fn python(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // The root grows over the disk's room, in use: its partition, then its
    // Btrfs, named by a folder on it.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;
    // For herself: in ~/applications, not /applications. Both lines, each a
    // bundle of its own, in a folder named for its line.
    for (name, file) in [("newest", FILE), ("older", FILE_312)] {
        succeeds(vm, name, &format!("cd {VOLUME}; bundle install --yes {file}"), INSTALL_SECONDS)?;
    }
    answer_prompt(vm, "$", "clear; cd; ls -d ~/applications/python*")?;
    vm.expect_screen(&[
        "/users/alice/applications/python@3.12",
        "/users/alice/applications/python@3.15",
    ])?;
    // python3 runs with the access of whoever runs it, and runs the newest
    // line: its first run asks, with a warning.
    answer_prompt(
        vm,
        "$",
        "clear; python3 -c 'import sys; print(sys.platform, sys.version_info[:3])'",
    )?;
    vm.expect_screen(&["[warning] ", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_screen(&["radix (3, 15, 3)"])?;
    // Its modules in C are built in; TLS trusts the system's roots.
    answer_prompt(
        vm,
        "$",
        "clear; python3 -c 'import ssl, zlib, bz2, lzma, curses, decimal, pyexpat, \
         compression.zstd; print(\"roots\", ssl.create_default_context().cert_store_stats()[\"x509_ca\"] \
         > 100)'",
    )?;
    vm.expect_screen(&["roots True"])?;
    // Writes from a mapping of a file of the root that nothing has read,
    // smb(1), which the test never runs, compressed like every file of the
    // root: each write's copy faults, and the fault reads the page in
    // through the compressed extent on the thread's kernel stack, below the
    // system call (ADR 0523). The lock checker fails the test if a thread
    // sleeps near the end of its stack.
    answer_prompt(
        vm,
        "$",
        "clear; python3 -c 'import mmap, os; m = mmap.mmap(os.open(\"/system/commands/smb\", 0), \
         0, prot=mmap.PROT_READ); r, w = os.pipe(); v = memoryview(m); print(\"copied\", \
         all(os.write(w, v[i:i + 4096]) and os.read(r, 4096) == m[i:i + 4096] for i in range(0, \
         len(m), 4096)))'",
    )?;
    vm.expect_screen(&["copied True"])?;
    // ctypes: a function of the C library, and qsort calling back a
    // function of Python's, which takes a closure of libffi's, made without
    // memory that is writable and executable.
    checks(vm, "ctypes", wheels::CTYPES_CHECKS)?;
    no_jit_refused(vm)?;
    // The wheels the test built, from the disk with no index, for herself:
    // the one for a module that calls into the interpreter, the one whose
    // module needs a library no folder holds, and two packages with a module
    // of one file name each. Importing the second fails, and Python goes on.
    succeeds(
        vm,
        "pip",
        &format!(
            "pip3 install --no-index --find-links {VOLUME}/{} probe probe_missing probe_a probe_b",
            wheels::FOLDER
        ),
        PIP_SECONDS,
    )?;
    checks(vm, "probes", wheels::PROBE_CHECKS)?;
    // The interactive interpreter.
    answer_prompt(vm, "$", "clear; python3")?;
    vm.expect_screen(&[">>>"])?;
    vm.type_text("6 * 7\n")?;
    vm.expect_screen(&["42"])?;
    vm.type_text("exit()\n")?;
    // Line editing is libedit's through the readline module, which 3.15's
    // own prompt does not use: the basic prompt, which does, recalls the
    // line before with the up arrow and runs it again, which counts on.
    answer_prompt(
        vm,
        "$",
        "clear; python3 -c 'import readline; print(\"readline\", readline.backend)'",
    )?;
    vm.expect_screen(&["readline editline"])?;
    answer_prompt(vm, "$", "clear; env PYTHON_BASIC_REPL=1 python3")?;
    vm.expect_screen(&[">>>"])?;
    vm.type_text("c = iter(range(1, 9))\n")?;
    vm.type_text("print('up', next(c))\n")?;
    vm.expect_screen(&["up 1"])?;
    vm.press(&["up", "ret"])?;
    vm.expect_screen(&["up 2"])?;
    vm.type_text("exit()\n")?;
    // A script that names it on its #! line ("\043\041" to printf) finds
    // its library too: the path the kernel gives is the script's then.
    answer_prompt(
        vm,
        "$",
        "clear; printf '\\043\\041%s\\nimport sys; print(\"exe\", sys.executable)\\n' \
         ~/applications/python@3.15/bin/python3 > s",
    )?;
    answer_prompt(vm, "$", "clear; chmod +x s; ./s")?;
    vm.expect_screen(&["exe /users/alice/applications/python@3.15/bin/python3"])?;
    // Each line by its own name, the older asking on its first run as the
    // newest did; and a folder whose .python-version says 3.12 runs it as
    // python3, where python3 elsewhere is the newest.
    run_answering_until(
        vm,
        "clear; echo \"older: $(python3.12 --version)\"",
        "older: Python",
        FIRST_RUN_SECONDS,
    )?;
    vm.expect_screen(&["older: Python 3.12.16"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo \"newest: $(python3.15 --version)\"; echo \"plain: $(python3 --version)\"",
    )?;
    vm.expect_screen(&["newest: Python 3.15.3", "plain: Python 3.15.3"])?;
    answer_prompt(
        vm,
        "$",
        "clear; mkdir ~/project && cd ~/project && echo 3.12 > .python-version && echo \"here: \
         $(python3 --version)\"; cd",
    )?;
    vm.expect_screen(&["here: Python 3.12.16"])?;
    // A virtual environment, with its own pip, and the bundle's pip3.
    // Making it installs pip into it, which takes a while under emulation.
    answer_prompt(
        vm,
        "$",
        "clear; python3 -m venv /tmp/v && /tmp/v/bin/pip --version | cut -d' ' -f1,2,4 | sed \
         's/^/venv /' > /tmp/pips; pip3 --version | cut -d' ' -f1,2 >> /tmp/pips",
    )?;
    answer_prompt_within(vm, "$", "clear; cat /tmp/pips", 300)?;
    vm.expect_screen(&["venv pip 26.3 /tmp/v/lib/python3.15/site-packages/pip", "pip 26.3"])?;
    // That pip takes wheels for Dukovo 1.0, which every later release
    // runs, and none for Linux.
    answer_prompt(
        vm,
        "$",
        "clear; /tmp/v/bin/python -c 'from pip._vendor.packaging.tags import sys_tags; t = \
         [str(x) for x in sys_tags()]; print(\"tag\", any(x.endswith(\"dukovo_1_0_x86_64\") \
         for x in t), not any(\"linux\" in x for x in t), t[0])'",
    )?;
    vm.expect_screen(&["tag True True"])?;
    // A part of CPython's own test suite.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; python3 -m test -j2 {SUITE} > /tmp/suite 2>&1; tail -n 1 /tmp/suite > /tmp/result"
        ),
    )?;
    answer_prompt_within(vm, "$", "clear; cat /tmp/result", 900)?;
    vm.expect_screen(&["Result: SUCCESS"])?;
    no_jit_refused(vm)?;
    vm.press_power_button()?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The repository's root, from this crate's folder.
    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn read(path: &str) -> String {
        std::fs::read_to_string(root().join(path)).expect(path)
    }

    #[test]
    fn the_files_are_the_lines_of_the_ports() {
        for (port, version, line, file) in
            [("python", "3.15.3", "3.15", FILE), ("python3.12", "3.12.16", "3.12", FILE_312)]
        {
            let recipe = read(&format!("ports/{port}/recipe.toml"));
            assert!(recipe.contains(&format!("version = \"{version}\"")), "{port}");
            assert!(recipe.contains(&format!("line = \"{line}\"")), "{port} has no line {line}");
            assert!(recipe.contains("id = \"org.python.python\""), "{port}");
            assert_eq!(file, format!("{BUNDLE_PREFIX}{version}.dkv"));
        }
        assert!(FILE_312.starts_with(OLDER_LINE_PREFIX));
        assert!(!FILE.starts_with(OLDER_LINE_PREFIX));
    }

    #[test]
    fn the_disk_has_room_for_both_lines() {
        // The bundles of two lines of one program, which hold the standard
        // library and its test suite, with the wheels beside them.
        assert!(DISKS[1].kib >= 128 * 1024);
        assert_eq!(DISKS[1].fat, PYTHON_FILES);
    }
}
