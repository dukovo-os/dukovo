// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The validation tests of runtime-tools v0.9.0, the Open Container
//! Initiative's own tests of a runtime, run against Hull, Dukovo's
//! container runtime (Phase 18, ADR 0635).
//! Each test is a Linux program that makes a bundle, unpacking a root
//! file system with tar, runs the runtime that RUNTIME names on it with
//! create, start, state, kill and delete, and says in TAP whether the
//! runtime did what the specification asks; it runs runtimetest inside
//! the container it makes. The tests are static Linux programs that run as
//! they are from alice's shell, as linux-programs' do, with PATH set to
//! her folder of the run and /system/commands and RUNTIME to hull, so
//! that they find Dukovo's tar and Hull there, and a small unshare in the
//! folder, which linux_ns_path_type starts as util-linux's and Dukovo has
//! no program of that name. Not under linux run: its view has the shell
//! and the core commands alone (ADR 0626), and Hull, which builds
//! containers from the person's own files, would see only the view.
//!
//! ob builds the tests on the build machine with Go, as static Linux
//! programs ([`container_fixtures::build_runtime_tools`]), at runtime-tools'
//! v0.9.0 commit, and a disk holds them beside `runtimetest`, the tests'
//! tarball of a root file system, and the container fixtures: busybox and
//! alpine as OCI image layouts, test fixtures that no image or bundle ever
//! holds (credits/oci-fixtures.md). alice, the owner, signs in at the
//! console and runs the tests one at a time, each under a time limit.
//!
//! The list in tools/xtask/src/test/containers-validation.txt has the 58
//! tests: 27 that run, each of which must pass (a test that skips is not a
//! pass, but for the skips the list names, each with why), and 31
//! that wait, each with what Hull or Dukovo lacks or what keeps the test
//! from passing. The test ends when every test has run, so that one run
//! shows all that failed, each with the lines of its TAP output that say
//! why.

use super::super::container_fixtures::{self, Tests};
use super::super::*;

/// The disk's label, and where Spark mounts it: the first virtio disk, as
/// nothing else is on one.
const LABEL: &str = "CONTAINERS";
const VOLUME: &str = "/volumes/vda";

/// Where runtime-tools' programs are on the disk, and where the images are:
/// busybox and alpine, each as an OCI image layout.
const RUNTIME_TOOLS: &str = "runtime-tools";
const SCRIPT_FILE: &str = "run-validation.sh";

/// The small `unshare` on the disk, beside the tests: they start the
/// program of util-linux's name, and Dukovo's commands have none.
const UNSHARE_FILE: &str = "unshare";

/// The C program of [`UNSHARE_FILE`]: the options linux_ns_path_type gives
/// (a namespace of each kind, `--fork`), then the program to run. It asks
/// the kernel for the namespaces as util-linux's does, so a refusal is the
/// kernel's, and the test, which holds the runtime to refusing a path
/// of the wrong type, reads the namespaces of its own process.
const UNSHARE: &str = r#"#define _GNU_SOURCE
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    static const struct {
        const char *option;
        int flag;
    } kinds[] = {
        {"--cgroup", CLONE_NEWCGROUP}, {"--ipc", CLONE_NEWIPC}, {"--mount", CLONE_NEWNS},
        {"--net", CLONE_NEWNET},       {"--pid", CLONE_NEWPID}, {"--user", CLONE_NEWUSER},
        {"--uts", CLONE_NEWUTS},
    };
    const size_t count = sizeof kinds / sizeof kinds[0];
    int flags = 0, fork_first = 0, next = 1;
    for (; next < argc && argv[next][0] == '-'; next++) {
        size_t kind = 0;
        if (strcmp(argv[next], "--fork") == 0) {
            fork_first = 1;
            continue;
        }
        while (kind < count && strcmp(argv[next], kinds[kind].option) != 0) {
            kind++;
        }
        if (kind == count) {
            fprintf(stderr, "unshare: unrecognized option '%s'\n", argv[next]);
            return 2;
        }
        flags |= kinds[kind].flag;
    }
    if (next == argc) {
        fprintf(stderr, "usage: unshare [--cgroup --ipc --mount --net --pid --user --uts --fork] PROGRAM [ARGUMENT]...\n");
        return 2;
    }
    if (unshare(flags) != 0) {
        perror("unshare failed");
        return 1;
    }
    if (fork_first) {
        pid_t child = fork();
        if (child < 0) {
            perror("fork failed");
            return 1;
        }
        if (child > 0) {
            int status = 0;
            if (waitpid(child, &status, 0) < 0) {
                perror("waitpid failed");
                return 1;
            }
            return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
        }
    }
    execvp(argv[next], argv + next);
    perror(argv[next]);
    return 127;
}
"#;

/// How long each test may take, in seconds: a test makes a few containers,
/// each started, stopped and deleted, and the script ends one that hangs
/// at this limit so that it is reported by its name.
const TEST_SECONDS: u64 = 120;

/// How long the run may take together, in seconds: each test at its limit,
/// and the script's start.
const RUN_SECONDS: u64 = TEST_SECONDS * 27 + 60;

/// The script that runs the tests, `run-validation.sh`, from the folder of
/// the script: each test of `@TESTS@` from the folder of runtime-tools,
/// in a folder of alice's with her copies of `runtimetest` and the root
/// file system's tarball, which the tests read, alone and for at most
/// `@SECONDS@` seconds, with `PATH=/system/commands` and `RUNTIME` a
/// script that runs Hull and keeps each call, what Hull and the keeper it
/// started said, and its status, in a numbered file of /tmp.
/// A test passes when it ends with status 0, says no `not ok`, skips
/// nothing but the skips of `@KNOWN_SKIPS@` (a TAP skip is a check the
/// runtime was not held to), and says at least one `ok`; or, as the tests
/// of failing hooks do, which say no `ok`, plans no checks (`1..0`) and
/// gives no YAML diagnostic, the error such a test says when it fails; or,
/// as the tests that hold the runtime to refusing a configuration do, says
/// no TAP at all, as such a test says only the runtime's refusal when it
/// came and ends with status 1 when it did not. Each skip is read to the end of
/// its message, which in runtimetest's output nested in a test's own ends
/// at an escaped newline. The script says a line for each test that did not
/// pass, with the first four lines of its output that say why and the last
/// lines of its calls of Hull, each cut to fit the screen, and then either
/// that every test passed or how many did not. Each test's line is also in
/// /tmp/containers-validation.txt.
const SCRIPT: &str = r#"#!/bin/sh
dir=$(cd "$(dirname "$0")" && pwd)/@RUNTIME_TOOLS@
# The tests copy runtimetest into each bundle and give the copy the
# owner of the one they read, which a person may do only for their own:
# so they read alice's copies, not the disk's.
work=/tmp/runtime-tools
rm -rf "$work"
mkdir -p "$work" && cp "$dir/runtimetest" "$dir/rootfs-amd64.tar.gz" "$work/" || exit 1
cp "$dir/@UNSHARE_FILE@" "$work/@UNSHARE_FILE@" && chmod +x "$work/@UNSHARE_FILE@" || exit 1
cd "$work" || exit 1
# Hull through a script that keeps each call with what Hull, and the
# keeper a create starts, said and its status, for a test that fails.
printf '%s\n' '#!/bin/sh' \
	'count=$(($(cat /tmp/containers-hull.count 2>/dev/null || echo 0) + 1))' \
	'echo "$count" >/tmp/containers-hull.count' \
	'said=$(printf /tmp/containers-hull.%03d "$count")' \
	'echo "hull $*" >"$said"' \
	'/system/commands/hull "$@" 2>>"$said"' \
	'status=$?' \
	'sed 1d "$said" >&2' \
	'echo "hull: status $status" >>"$said"' \
	'exit $status' >"$work/hull" && chmod +x "$work/hull" || exit 1
export RUNTIME="$work/hull" PATH="$work:/system/commands"
summary=/tmp/containers-validation.txt
: > "$summary"
count=0
failed=0
for name in @TESTS@; do
	count=$((count + 1))
	log=/tmp/containers-$name.log
	rm -f /tmp/containers-hull.*
	timeout -k 5 @SECONDS@ "$dir/validation/$name.t" >"$log" 2>&1 </dev/null
	status=$?
	said=fail
	if grep -q '^ok' "$log"; then
		said=pass
	elif grep -q '^1\.\.0$' "$log" && ! grep -q '^ *---' "$log"; then
		said=pass
	elif ! grep -q '^TAP version' "$log"; then
		said=pass
	fi
	if [ "$status" -eq 0 ] && [ "$said" = pass ] \
		&& ! grep -q -i -e '^not ok' "$log" \
		&& ! grep -o -i -e '# skip[^\\]*' "$log" @KNOWN_SKIPS@ | grep -q .; then
		echo "containers-validation: $name ok" >> "$summary"
	else
		failed=$((failed + 1))
		echo "containers-validation: $name FAILED, status $status" | tee -a "$summary"
		{
			grep -i -e '^not ok' -e 'error' -e '^failed to' "$log"
			grep -o -i -e '# skip[^\\]*' "$log" @KNOWN_SKIPS@
		} | head -n 4 | cut -c 1-78
		cat /tmp/containers-hull.[0-9]* 2>/dev/null | tail -n 12 | cut -c 1-78
	fi
done
if [ "$failed" -eq 0 ]; then
	echo "containers-validation: every test passed"
else
	echo "containers-validation: $failed of $count tests FAILED"
fi
"#;

/// The script with the tests of `tests`, the limit of each and the skips
/// they may say: a filter that leaves out each skip's message, or nothing.
fn script(tests: &Tests) -> String {
    let known: Vec<String> =
        tests.skips.iter().map(|(message, _)| format!("-e '{message}'")).collect();
    let filter =
        if known.is_empty() { String::new() } else { format!("| grep -v -F {}", known.join(" ")) };
    SCRIPT
        .replace("@RUNTIME_TOOLS@", RUNTIME_TOOLS)
        .replace("@UNSHARE_FILE@", UNSHARE_FILE)
        .replace("@TESTS@", &tests.run.join(" "))
        .replace("@SECONDS@", &TEST_SECONDS.to_string())
        .replace("@KNOWN_SKIPS@", &filter)
}

/// A disk for the programs and the images, which take about 200 MiB: a
/// FAT32 with room to spare.
const DISKS: &[Disk] = &[containers_files_disk(384 * 1024, LABEL)];

/// The test.
pub const CASE: Case = Case {
    name: "containers-validation",
    about: "runtime-tools v0.9.0's validation tests, built with Go as static Linux programs, run against Hull, Dukovo's container runtime, from alice's shell with RUNTIME=hull, finding Dukovo's tar and Hull in /system/commands (ADR 0635): 27 of its 58 tests, which create, start, query, kill and delete containers, and run a program that writes at the top of the root, with a signal it traps; set the process, its user, capabilities, resource limits and OOM score; set the host name, mounts and a read-only root; map users and install a seccomp filter; leave a namespace out of the file or join one by its path, as the type's name asks, and set the network's sysctls; and stop a container, or carry on, as the specification asks when its prestart, poststart or poststop hook fails, and run its poststart and poststop hooks; each must pass, and a skip is not a pass but for those the list names with why: runtimetest's skips of what it checks for no runtime; the other 31 wait in tools/xtask/src/test/containers-validation.txt, each with what is missing; busybox and alpine, as OCI image layouts, are on the disk as test fixtures",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // Not lockdep: each test makes several containers, and the limit of a
    // test is in seconds.
    cmdline: "",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: containers_validation,
    disks: DISKS,
    second: None,
};

/// Makes the disk of fixtures and tests: FAT32 holding runtime-tools'
/// programs, and the small unshare, in a folder of their own, busybox's and
/// alpine's layouts, and the script.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let staged = container_fixtures::staging(ctx).map_err(|err| err.to_string())?;
    let tests = Tests::listed()?;
    container_fixtures::build_runtime_tools(ctx, &tests, &staged.join(RUNTIME_TOOLS))
        .map_err(|err| err.to_string())?;
    super::containers_runtime::build_static_c(
        ctx,
        UNSHARE_FILE,
        UNSHARE,
        &staged.join(RUNTIME_TOOLS).join(UNSHARE_FILE),
    )?;
    for (name, fixture) in container_fixtures::hull_fixtures()? {
        container_fixtures::write_layout(ctx, &name, &fixture, &staged.join(&name))
            .map_err(|err| err.to_string())?;
    }
    let script_file = staged.join(SCRIPT_FILE);
    std::fs::write(&script_file, script(&tests))
        .map_err(|err| format!("writing {}: {err}", script_file.display()))?;

    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&staged)
        .map_err(|err| format!("reading {}: {err}", staged.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    let mut copy = std::process::Command::new("mcopy");
    copy.args(["-s", "-i"]).arg(path).args(&entries).arg("::/");
    host_tool(&mut copy).map(drop)
}

/// The last lines the screen shows, for a message about what it lacks.
fn screen_tail(screen: &[String]) -> String {
    let shown: Vec<&str> =
        screen.iter().map(String::as_str).filter(|line| !line.is_empty()).collect();
    shown[shown.len().saturating_sub(24)..].join(" | ")
}

fn containers_validation(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vda at {VOLUME}"))?;

    run_within(vm, &format!("clear; sh {VOLUME}/{SCRIPT_FILE}"), RUN_SECONDS)?;
    let screen = vm.screen()?;
    if !screen.iter().any(|line| line.trim() == "containers-validation: every test passed") {
        let failed: Vec<&str> = screen
            .iter()
            .map(|line| line.trim())
            .filter(|line| line.starts_with("containers-validation: "))
            .collect();
        return Err(format!(
            "runtime-tools' tests did not all pass on Hull: {}; the screen shows: {}",
            failed.join("; "),
            screen_tail(&screen)
        ));
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_runs_each_listed_test_and_no_other() {
        let tests = Tests::listed().unwrap();
        let script = script(&tests);
        // A placeholder is `@NAME@`; the script's own `"$@"` is not one.
        let parts: Vec<&str> = script.split('@').collect();
        let placeholder = parts[1..parts.len() - 1].iter().find(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
        });
        assert_eq!(placeholder, None, "a placeholder is left in the script");
        let line = script.lines().find(|line| line.starts_with("for name in ")).unwrap();
        let named: Vec<&str> = line["for name in ".len()..].trim_end_matches("; do").split(' ').collect();
        assert_eq!(named.len(), 27);
        assert!(named.contains(&"prestart_fail") && named.contains(&"linux_uid_mappings"));
        assert!(named.contains(&"killsig") && named.contains(&"poststop"));
        assert!(named.contains(&"linux_ns_nopath") && named.contains(&"linux_ns_path_type"));
        assert!(named.contains(&"linux_sysctl"));
        assert!(named.contains(&"config_updates_without_affect"));
        for (waiting, _) in &tests.wait {
            assert!(!named.contains(&waiting.as_str()), "{waiting} waits");
        }
        assert!(script.contains("'/system/commands/hull \"$@\" 2>>\"$said\"'"));
        assert!(script.contains("export RUNTIME=\"$work/hull\" PATH=\"$work:/system/commands\""));
        assert!(script.contains(&format!("cp \"$dir/{UNSHARE_FILE}\" \"$work/{UNSHARE_FILE}\"")));
    }

    #[test]
    fn a_skipped_check_is_not_a_pass_unless_the_list_names_it() {
        // The script fails a test that skips, so a test that cannot run
        // without root waits with its reason instead; the list's skips
        // alone are left out, by their messages.
        let tests = Tests::listed().unwrap();
        let script = script(&tests);
        assert!(script.contains("! grep -o -i -e '# skip[^\\\\]*' \"$log\" | grep -v -F -e '"));
        assert!(script.contains("! grep -q -i -e '^not ok'"));
        // A test that says no `ok` passes on an empty plan and no error,
        // and one that refuses a configuration on saying no TAP.
        assert!(script.contains("elif ! grep -q '^TAP version' \"$log\"; then"));
        assert!(script.contains("elif grep -q '^1\\.\\.0$' \"$log\" && ! grep -q '^ *---' \"$log\"; then"));
        for (message, _) in &tests.skips {
            assert!(script.contains(&format!("-e '{message}'")), "{message}");
        }
        let none = Tests { skips: Vec::new(), ..Tests::listed().unwrap() };
        assert!(super::script(&none).contains("'# skip[^\\\\]*' \"$log\"  | grep -q ."));
    }

    #[test]
    fn the_run_may_take_each_test_its_limit() {
        let tests = Tests::listed().unwrap();
        assert_eq!(RUN_SECONDS, TEST_SECONDS * tests.run.len() as u64 + 60);
    }

    #[test]
    fn the_case_says_how_many_tests_it_runs_and_waits_for() {
        let tests = Tests::listed().unwrap();
        let (run, wait) = (tests.run.len(), tests.wait.len());
        assert!(CASE.about.contains(&format!("{run} of its {} tests", run + wait)));
        assert!(CASE.about.contains(&format!("the other {wait} wait")));
    }

    #[test]
    fn the_disk_is_the_one_the_harness_makes_for_this_test() {
        assert_eq!(DISKS.len(), 1);
        assert_eq!(DISKS[0].fat, CONTAINERS_FILES);
        assert_eq!(CONTAINERS_FILES, 53);
    }
}
