// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ollama, the catalog's server of language models, runs a model on the
//! CPU (ADRs 0900 to 0903). Dukovo's root is on a disk, so that the bundle
//! has room, and a second disk holds the `.dkv` file `ob ports` packed for
//! Ollama, a tiny model in GGUF that the test writes (two blocks of
//! weights from a fixed seed, `test/gguf.rs`) with a Modelfile, and the
//! script that makes the checks. Through elevate, Alice installs it for
//! everyone: authd makes the account ollama, and the service waits until
//! she enables it. Enabled, it listens on 11434. `ollama --version` asks,
//! with a warning, whether it may run with her access, then names the
//! server's version. She makes the model `tiny` from the Modelfile, and
//! it is listed; asked twice for 16 tokens at temperature 0, it answers
//! 16 tokens and the same ones both times, its engine, llama-server,
//! having loaded ggml's CPU backend from the bundle's folder (ld.so
//! finding llama.cpp's libraries and libc++.so.1 through `$ORIGIN`, and
//! ggml a plug-in beside the program by AT_EXECFN), and reading the
//! model rather than mapping it. `ollama ps` shows it loaded on the CPU.
//! The engine listens on a Unix socket in the service's live folder, and
//! on no TCP port: the ports listening are those before it loaded.
//! Stopped, the model's engine exits and its socket goes; removed, the
//! model is gone, and the models' folder is the account's. Its log is the
//! system's. The power button ends it.

use super::super::*;

/// The disk of bundles' label.
const LABEL: &str = "BUNDLES";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// Ollama's bundle file.
const FILE: &str = "com.ollama.ollama-0.40.19.dkv";

/// The start of the name of the bundle file: the only bundle on the disk.
pub(in crate::test) const BUNDLE_PREFIX: &str = "com.ollama.ollama-";

/// The steps' script, by its path on the disk.
const SCRIPT: &str = "/volumes/vdb/ollama.sh";

/// Dukovo's root on a copy of the test image, and Ollama's bundle, with
/// the model and the checks' script beside it.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: OLLAMA_FILES, ..bundle_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "ollama",
    about: "Ollama, the catalog's server of language models, runs a model on the CPU (ADRs 0900 to 0903): installed for everyone from its .dkv file and enabled, it runs as its own account on port 11434; a tiny model the test writes, made from a Modelfile, answers 16 tokens, the same twice, with llama-server loading llama.cpp's shared libraries and libc++.so.1 from the bundle and ggml's CPU backend beside it, and reading the model; its engine listens on a Unix socket in the service's live folder and on no TCP port, which goes when the model is stopped; the models' folder is the account's",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: ollama,
    disks: DISKS,
    second: None,
};

/// The Modelfile that makes the model `tiny` from the file beside it.
pub(in crate::test) const MODELFILE: &str = "FROM ./tiny.gguf\n";

/// The steps, a script the test runs from the disk of bundles, one for
/// each argument: it uses the service as an administrator and as a
/// client, and counts the checks that held, which it prints after them.
const STEPS_SCRIPT: &str = r#"# The steps of the ollama test that the shell takes, one for each
# argument. Each step prints ok-NAME for each check that held and
# FAIL-NAME for each that did not, then how many held, and its commands'
# output goes to /tmp/steps.log. The commands of an administrator go
# through elevate, which the test has unlocked in the pane.
here=$(cd "$(dirname "$0")" && pwd)
models=/shared/services/com.ollama.ollama/ollama/models
engines=/system/live/services/ollama/engine
held=0
checked=0

check() {
	name=$1
	shift
	checked=$((checked + 1))
	if "$@" >>/tmp/steps.log 2>&1; then
		held=$((held + 1))
		echo "ok-$name"
	else
		echo "FAIL-$name"
	fi
}

# Whether the service's log has a line that matches $1, which logd takes
# a moment after Ollama wrote it.
logged() {
	tries=0
	until elevate log ollama | grep -q -e "$1"; do
		tries=$((tries + 1))
		[ "$tries" -lt 10 ] || return 1
		sleep 1
	done
}

# 16 tokens of the model at temperature 0, into the file $1: the answer
# is whole, with as many tokens as asked for.
generate() {
	curl -s --max-time 120 http://127.0.0.1:11434/api/generate -d \
		'{"model":"tiny","prompt":"a","stream":false,"options":{"num_predict":16,"seed":1,"temperature":0}}' >"$1" &&
		test "$(jq -r '.done' "$1")" = true &&
		test "$(jq -r '.eval_count' "$1")" = 16
}

same_answer() {
	test "$(jq -r '.response' /tmp/first.json)" = "$(jq -r '.response' /tmp/second.json)"
}

# Whether the model's engine was told to read the model, not map it, by
# its arguments: the log keeps a line's first 200 bytes, and the line
# that names them is longer. The brackets keep elevate's own arguments
# from matching.
engine_reads() {
	elevate pgrep -f '[l]lama-server .*--load-mode none'
}

# The TCP ports listening, one a line: ss -l lists the sockets bound and
# closed too, as UNCONN.
ports() {
	ss -t -l -n -H | awk '$1 == "LISTEN" { print $4 }' | sort
}

# Whether the ports listening are those before the model loaded. A
# function, as a shell that check starts would not know ports.
same_ports() {
	ports | cmp -s - /tmp/ports-before
}

# Whether Ollama's API listens on its port.
api_listens() {
	ports | grep -q ':11434$'
}

# Whether the model's engine has a socket in the service's folder of
# them, which only the account may open.
engine_socket() {
	test "$(elevate stat -c '%U %a' "$engines")" = "ollama 700" &&
		elevate sh -c "ls $engines/engine-*.sock"
}

# Whether no engine's socket is left, within 30 seconds: the engine
# exits after the model is stopped.
no_engine_socket() {
	tries=0
	while elevate sh -c "ls $engines/*.sock" >/dev/null 2>&1; do
		tries=$((tries + 1))
		[ "$tries" -lt 30 ] || return 1
		sleep 1
	done
}

case "$1" in
model)
	ports >/tmp/ports-before
	check create ollama create tiny -f "$here/Modelfile"
	check listed sh -c 'ollama list | grep -q "^tiny:latest"'
	check first generate /tmp/first.json
	check second generate /tmp/second.json
	check same same_answer
	check backend logged 'load_backend: loaded CPU backend from /applications/com.ollama.ollama/lib/ollama/libggml-cpu-'
	check read engine_reads
	check on_cpu sh -c 'ollama ps | grep "^tiny:latest" | grep -q "100% CPU"'
	;;
engine)
	check socket engine_socket
	check no_port same_ports
	check api api_listens
	check stop ollama stop tiny
	check socket_gone no_engine_socket
	check removed ollama rm tiny
	check gone sh -c '! ollama list | grep -q "^tiny"'
	check models test "$(elevate stat -c '%U %a' "$models")" = "ollama 755"
	check log logged 'Listening on 127.0.0.1:11434 (version 0.40.19)'
	;;
esac
echo "$1 $held of $checked"
"#;

/// Makes the disk: Ollama's bundle, the model and its Modelfile, and the
/// steps' script, `ollama.sh`.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| name.starts_with(BUNDLE_PREFIX))?;
    add_disk_files(path, &[("tiny.gguf", gguf::tiny_llama())])?;
    add_disk_files(path, &[("Modelfile", MODELFILE), ("ollama.sh", STEPS_SCRIPT)])
}

fn ollama(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // For everyone, through elevate: its service waits to be enabled.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {FILE} | grep -e \
             'as the account' -e installed; cd"
        ),
    )?;
    answer_prompt(vm, &format!("{FILE}:"), "queen of hearts")?;
    vm.expect_screen(&[
        "ollama, as the account ollama, starting once an administrator enables it",
        // The line goes on past the screen's edge.
        "installed com.ollama.ollama 0.40.19, for everyone",
    ])?;
    vm.expect_anywhere("authd: made the account ollama (")?;
    answer_prompt(vm, "$", "clear; elevate service ollama enable; echo \"enable $?\"")?;
    vm.expect_screen(&["enable 0"])?;
    vm.expect_anywhere("Listening on 127.0.0.1:11434 (version 0.40.19)")?;
    // ollama runs with the access of whoever runs it: its first run asks,
    // with a warning, then asks the server its version.
    run_answering_until(vm, "clear; ollama --version", "ollama version is 0.40.19", 120)?;
    unlock(vm)?;
    // The engine loads the model under emulation in a minute or two.
    run_step(vm, SCRIPT, "model", 8, 600)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "engine", 9, 300)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
