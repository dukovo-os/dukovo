// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Open WebUI, the catalog's chat interface for Ollama, runs on its own
//! CPython 3.12 and answers 503 until it has an administrator (ADRs 0932 to
//! 0934). Dukovo's root is on a disk grown to 3 GiB, as the bundle is large,
//! and a second disk holds the `.dkv` files `ob ports` packed for Ollama and
//! Open WebUI, the tiny model of the `ollama` test with its Modelfile, and
//! the script that makes the checks. Through elevate, Alice installs both
//! for everyone and enables them: authd makes the accounts ollama and
//! open-webui, and open-webui-server takes the port Spark holds. Until an
//! administrator exists every request, the sign-in's among them, is a 503
//! that says how to make one. `elevate open-webui-server admin`, given the
//! password on its input, makes the administrator; the page then answers.
//! The model `tiny` is made from the Modelfile. A sign-in through Open
//! WebUI's API gives a token, and with it the model is listed and an answer
//! of 16 tokens streams, as server-sent events that end with `[DONE]`.
//! After a restart of the service the same token still works, as the
//! secret key and the database are kept in the data folder. In all that
//! time the service has opened no connection to an address but the
//! machine's own. Stopped, its port refuses. The power button ends it.

use super::super::*;

/// The disk of bundles' label.
const LABEL: &str = "BUNDLES";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// Ollama's and Open WebUI's bundle files.
const OLLAMA: &str = "com.ollama.ollama-0.40.19.dkv";
const OPEN_WEBUI: &str = "com.openwebui.open-webui-0.13.5.dkv";

/// The start of the name of Open WebUI's bundle file.
pub(in crate::test) const BUNDLE_PREFIX: &str = "com.openwebui.open-webui-";

/// The steps' script, by its path on the disk.
const SCRIPT: &str = "/volumes/vdb/open-webui.sh";

/// The room after the root the image makes, which is 512 MiB: with it the
/// root has 3 GiB, for the bundle's 600 MiB or so and its data.
const ROOM_KIB: u64 = 2560 * 1024;

/// What installing the bundle takes under emulation: it is copied and
/// checked file by file, some 40,000 of them.
const INSTALL_SECONDS: u64 = 1200;

/// Dukovo's root on a copy of the test image with room after it, and the
/// two bundles, with the model and the checks' script beside them.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: ROOM_KIB,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: OPEN_WEBUI_FILES, ..bundle_files_disk(768 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "open-webui",
    about: "Open WebUI, the catalog's chat interface for Ollama, runs on the bundle's own CPython 3.12 (ADRs 0932 to 0934): installed for everyone with Ollama on a root grown to 3 GiB and enabled, it runs as its own account on port 8080, which Spark holds; until an administrator exists every request is a 503 that says how to make one; open-webui-server admin, given the password on its input, makes the administrator; a sign-in through the API gives a token, with which the model made from a Modelfile is listed and an answer of 16 tokens streams as server-sent events; after a restart of the service the same token works; the service opened no connection to an address but the machine's own; stopped, its port refuses",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "3G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: open_webui,
    disks: DISKS,
    second: None,
};

/// The steps, a script the test runs from the disk of bundles, one for
/// each argument: it uses the service as an administrator and as a
/// client, and counts the checks that held, which it prints after them.
const STEPS_SCRIPT: &str = r#"# The steps of the open-webui test that the shell takes, one for each
# argument. Each step prints ok-NAME for each check that held and
# FAIL-NAME for each that did not, then how many held, and its commands'
# output goes to /tmp/steps.log. The commands of an administrator go
# through elevate, which the test has unlocked in the pane.
here=$(cd "$(dirname "$0")" && pwd)
page=http://127.0.0.1:8080
email=admin@example.com
password=lantern-river-42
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

# The status of the answer to a request, curl's arguments being given.
status() {
	curl -s -o /dev/null -w '%{http_code}' "$@"
}

# Whether the page answers $1 to a request for /, within $2 seconds: the
# service imports about 150 modules when it starts, which takes a while
# under emulation.
answers() {
	tries=0
	until test "$(status "$page/")" = "$1"; do
		tries=$((tries + 1))
		[ "$tries" -lt "$2" ] || return 1
		sleep 1
	done
}

# A request with the token of the sign-in.
with_token() {
	curl -s -H "Authorization: Bearer $(cat /tmp/token)" "$@"
}

signin() {
	curl -s --max-time 60 "$page/api/v1/auths/signin" -H 'Content-Type: application/json' \
		-d "{\"email\":\"$email\",\"password\":\"$password\"}" >/tmp/signin.json &&
		jq -r '.token' /tmp/signin.json >/tmp/token &&
		test "$(wc -c </tmp/token)" -gt 20 &&
		test "$(jq -r '.role' /tmp/signin.json)" = admin
}

listed() {
	with_token --max-time 60 "$page/api/models" | jq -r '.data[].id' | grep -q '^tiny:latest$'
}

# An answer of 16 tokens, streamed as server-sent events: a line for
# each chunk, with the text in it, and the line that ends them.
streamed() {
	with_token -N --max-time 600 "$page/api/chat/completions" \
		-H 'Content-Type: application/json' -d \
		'{"model":"tiny:latest","stream":true,"max_tokens":16,"temperature":0,"seed":1,"messages":[{"role":"user","content":"a"}]}' \
		>/tmp/chat &&
		test "$(grep -c '^data: {' /tmp/chat)" -gt 2 &&
		test "$(tail -n 2 /tmp/chat | grep -c '^data: \[DONE\]')" = 1
}

# The account the token is of, which the page's own check of a token
# answers.
token_works() {
	test "$(with_token --max-time 60 "$page/api/v1/auths/" | jq -r '.email')" = "$email"
}

# The TCP connections of the machine that are not to itself, one a line,
# in any state but listening: a connection out of the machine would be
# one of them, as would an attempt that is not answered.
outside() {
	ss -t -n -H | awk '{ print $5 }' |
		grep -v -e '^127\.' -e '^\[::1\]' -e '^\[::ffff:127\.' -e '^$' || true
}

no_outside() {
	test -z "$(outside)"
}

case "$1" in
gate)
	check unavailable answers 503 300
	check says_how sh -c "curl -s $page/ | grep -q 'open-webui-server admin'"
	check signin_unavailable test "$(status -X POST "$page/api/v1/auths/signin" -H 'Content-Type: application/json' -d '{"email":"a@b.c","password":"x"}')" = 503
	;;
admin)
	check made sh -c "printf '%s\n' '$password' | elevate open-webui-server admin --name Admin --email $email"
	check serves answers 200 120
	check create ollama create tiny -f "$here/Modelfile"
	check signin signin
	;;
chat)
	check listed listed
	check streamed streamed
	;;
restart)
	check restart elevate service open-webui restart
	check serves answers 200 300
	check same_token token_works
	check signin_again signin
	;;
outbound)
	check none no_outside
	;;
stop)
	check stop elevate service open-webui stop
	check refuses sh -c "! curl -s -o /dev/null $page/"
	;;
esac
echo "$1 $held of $checked"
"#;

/// Makes the disk: Ollama's and Open WebUI's bundles, the model and its
/// Modelfile, and the steps' script, `open-webui.sh`.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        name.starts_with(BUNDLE_PREFIX) || name.starts_with(cases::ollama::BUNDLE_PREFIX)
    })?;
    add_disk_files(path, &[("tiny.gguf", gguf::tiny_llama())])?;
    add_disk_files(
        path,
        &[("Modelfile", cases::ollama::MODELFILE), ("open-webui.sh", STEPS_SCRIPT)],
    )
}

fn open_webui(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // The root grows over the disk's room, in use: its partition, then its
    // Btrfs, named by a folder on it.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 3 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;
    // Both for everyone, through elevate, which the unlock above opened: their services
    // wait to be enabled. Open WebUI's installs file by file, which takes
    // a while under emulation.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {OLLAMA} | grep \
             installed; cd"
        ),
    )?;
    vm.expect_screen(&["installed com.ollama.ollama 0.40.19, for everyone"])?;
    run_within(
        vm,
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {OPEN_WEBUI} | grep \
             -e 'as the account' -e installed; cd"
        ),
        INSTALL_SECONDS,
    )?;
    vm.expect_screen(&[
        "open-webui, as the account open-webui, starting once an administrator enables it",
        // The line goes on past the screen's edge.
        "installed com.openwebui.open-webui 0.13.5, for everyone",
    ])?;
    vm.expect_anywhere("authd: made the account open-webui (")?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate service ollama enable && elevate service open-webui enable; echo \"enable $?\"",
    )?;
    vm.expect_screen(&["enable 0"])?;
    // The commands of the catalog's bundles run with the access of whoever
    // runs them, and through elevate with root's: each first run asks, with
    // a warning, in her pane (ADR 0493).
    run_answering_until(vm, "clear; ollama --version", "ollama version is 0.40.19", 120)?;
    unlock(vm)?;
    run_answering_until(vm, "clear; elevate open-webui-server --help", "serve", 120)?;
    run_step(vm, SCRIPT, "gate", 3, 400)?;
    unlock(vm)?;
    // The administrator, and the model: the tiny model's creation is quick.
    run_step(vm, SCRIPT, "admin", 4, 400)?;
    unlock(vm)?;
    // The engine loads the model under emulation in a minute or two.
    run_step(vm, SCRIPT, "chat", 2, 600)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "restart", 4, 600)?;
    run_step(vm, SCRIPT, "outbound", 1, 60)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "stop", 2, 120)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
