// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Open WebUI, the catalog's chat interface for Ollama, runs on its own
//! CPython 3.12 and answers 503 until it has an administrator (ADRs 0934 to
//! 0936). Dukovo's root is on a disk grown to 3 GiB, as the bundle is large,
//! and a second disk holds the `.dkv` files `ob ports` packed for Ollama and
//! Open WebUI, the tiny model of the `ollama` test with its Modelfile, and
//! the script that makes the checks. Through elevate, Alice installs both
//! for everyone; a sampler of the machine's TCP and UDP sockets starts, and
//! she enables the services: authd makes the accounts ollama and
//! open-webui, and open-webui-server takes the port Spark holds. Until an
//! administrator exists every request, the sign-in's among them, is a 503
//! that says how to make one. `elevate open-webui-server admin`, given the
//! password on its input, leaves its request in the service's data folder,
//! which the running service carries out; the page then answers, and no
//! request or answer is left in the folder. The model `tiny` is made from
//! the Modelfile. A sign-in through Open WebUI's API gives a token, and
//! with it the model is listed and an answer of 16 tokens streams, as
//! server-sent events that end with `[DONE]`. The answer is kept in a chat
//! through the chat API, as the page keeps it when an answer ends, and read
//! back: Open WebUI writes a streamed answer into a chat itself only for a
//! page that holds a socket.io session, which curl cannot. After a restart
//! of the service the same token still works and the chat is there, as the
//! secret key and the database are kept in the data folder. Stopped, its
//! port refuses. In all that time, by the sampler's record from before the
//! service started, no socket had an end outside the machine's own
//! addresses. The machine has no network card, so a connection out fails
//! at once and leaves no socket; what the record would show is a
//! connection or an attempt that got a socket with an outside end, in any
//! state, TIME-WAIT's after a short one among them. The power button ends
//! it.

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

/// How long each wait of the test may take without KVM, in seconds,
/// which together fit in the test's time, three times its line in
/// test/times.txt (a unit test below checks). What the waits on the log
/// take, from the boot to the sign-in, the root's growing, Ollama's
/// install and the power button's stop, is counted as AROUND_SECONDS.
/// Installing Open WebUI copies and checks some 40,000 files. Each first
/// run of a bundle's command asks a question. The steps' own waits are
/// shorter than theirs: Open WebUI's first start imports about 150
/// modules while the first requests wait in the socket's queue, and the
/// engine loads the model in a minute or two.
const INSTALL_SECONDS: u64 = 600;
const FIRST_RUN_SECONDS: u64 = 60;
#[cfg(test)]
const AROUND_SECONDS: u64 = 180;

/// The steps after the services are on, in order: each name, the checks
/// it makes, and the seconds it may take. `watch`, which starts the
/// sampler, runs before.
const STEPS: &[(&str, usize, u64)] = &[
    ("gate", 3, 270),
    ("admin", 5, 150),
    ("chat", 3, 300),
    ("restart", 5, 300),
    ("stop", 2, 60),
    ("outbound", 3, 30),
];
const WATCH_SECONDS: u64 = 30;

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
    about: "Open WebUI, the catalog's chat interface for Ollama, runs on the bundle's own CPython 3.12 (ADRs 0934 to 0936): installed for everyone with Ollama on a root grown to 3 GiB and enabled, it runs as its own account on port 8080, which Spark holds; until an administrator exists every request is a 503 that says how to make one; open-webui-server admin, given the password on its input, has the running service make the administrator and leaves nothing in its data folder; a sign-in through the API gives a token, with which the model made from a Modelfile is listed, an answer of 16 tokens streams as server-sent events, and the answer is kept in a chat; after a restart of the service the same token works and the chat is there; stopped, its port refuses; from before the service started, no TCP or UDP socket had an end outside the machine",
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
data=/shared/services/com.openwebui.open-webui/open-webui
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

# The status of the answer to a request, curl's arguments being given: a
# service that does not answer within 10 seconds gives 000.
status() {
	curl -s --max-time 10 -o /dev/null -w '%{http_code}' "$@"
}

# Whether the page answers $1 to a request for / within $2 seconds: the
# first requests wait in the socket's queue while the service imports
# about 150 modules, which takes a while under emulation.
answers() {
	end=$(($(date +%s) + $2))
	until test "$(status "$page/")" = "$1"; do
		[ "$(date +%s)" -lt "$end" ] || return 1
		sleep 1
	done
}

# A request with the token of the sign-in, for up to 30 seconds unless
# the arguments say otherwise.
with_token() {
	curl -s --max-time 30 -H "Authorization: Bearer $(cat /tmp/token)" "$@"
}

signin() {
	curl -s --max-time 60 "$page/api/v1/auths/signin" -H 'Content-Type: application/json' \
		-d "{\"email\":\"$email\",\"password\":\"$password\"}" >/tmp/signin.json &&
		jq -r '.token' /tmp/signin.json >/tmp/token &&
		test "$(wc -c </tmp/token)" -gt 20 &&
		test "$(jq -r '.role' /tmp/signin.json)" = admin
}

# Whether the admin command left nothing in the data folder: its request
# holds the password until the service takes it.
cleaned() {
	elevate ls -A "$data" >/tmp/data.list &&
		! grep -q '^\.admin-' /tmp/data.list
}

listed() {
	with_token "$page/api/models" | jq -r '.data[].id' | grep -q '^tiny:latest$'
}

# An answer of 16 tokens, streamed as server-sent events: a line for
# each chunk, with the text in it, and the line that ends them. The text
# is kept in /tmp/answer.
streamed() {
	with_token -N --max-time 210 "$page/api/chat/completions" \
		-H 'Content-Type: application/json' -d \
		'{"model":"tiny:latest","stream":true,"max_tokens":16,"temperature":0,"seed":1,"messages":[{"role":"user","content":"a"}]}' \
		>/tmp/chat &&
		test "$(grep -c '^data: {' /tmp/chat)" -gt 2 &&
		test "$(tail -n 2 /tmp/chat | grep -c '^data: \[DONE\]')" = 1 &&
		sed -n 's/^data: {/{/p' /tmp/chat | jq -j '.choices[0].delta.content // empty' >/tmp/answer
}

# The answer kept in a new chat of the account's, as the page keeps it
# when an answer ends: the question and the answer, in the chat's history.
stored() {
	jq -n --rawfile answer /tmp/answer '{chat: {title: "open-webui test", models: ["tiny:latest"],
		history: {currentId: "answer", messages: {
			question: {id: "question", parentId: null, childrenIds: ["answer"], role: "user", content: "a"},
			answer: {id: "answer", parentId: "question", childrenIds: [], role: "assistant",
				content: $answer, model: "tiny:latest", done: true}}},
		messages: [{id: "question", role: "user", content: "a"},
			{id: "answer", role: "assistant", content: $answer}]}}' >/tmp/new-chat.json &&
		with_token "$page/api/v1/chats/new" -H 'Content-Type: application/json' \
			-d @/tmp/new-chat.json | jq -r '.id' >/tmp/chat-id &&
		kept
}

# Whether the chat holds the answer as it streamed.
kept() {
	with_token "$page/api/v1/chats/$(cat /tmp/chat-id)" |
		jq -j '.chat.history.messages.answer.content' >/tmp/kept &&
		test "$(cat /tmp/kept)" = "$(cat /tmp/answer)"
}

token_works() {
	test "$(with_token "$page/api/v1/auths/" | jq -r '.email')" = "$email"
}

# Whether nothing answers on the page's port: curl's 7 is a connection
# refused.
refused() {
	curl -s -o /dev/null --max-time 10 "$page/"
	test $? = 7
}

# The machine's TCP and UDP sockets in every state, each second from
# before the service starts, into /tmp/sockets.log: a connection that
# came and went between two samples is in the next, ending (TIME-WAIT).
sample() {
	while :; do
		echo "sample $(date +%s)"
		ss -a -t -u -n -H || echo ss-failed
		sleep 1
	done
}

# The far ends of the sockets the sampler saw, with each one's protocol,
# but the machine's own and those of sockets not connected: a connection
# out of the machine, an attempt at one, or a UDP socket connected
# outside, would be one of them.
outside() {
	grep -v -e '^sample ' -e '^ss-failed' /tmp/sockets.log | awk '{ print $1, $6 }' |
		grep -v -e ' 127\.' -e ' \[::1\]' -e ' \[::ffff:127\.' -e ':\*$' -e ' \*' -e ' $' |
		sort -u || true
}

no_outside() {
	found=$(outside)
	test -z "$found" || {
		echo "$found"
		return 1
	}
}

case "$1" in
watch)
	sample >/tmp/sockets.log 2>&1 &
	echo $! >/tmp/sampler
	sleep 2
	check sampling grep -q '^sample ' /tmp/sockets.log
	;;
gate)
	check unavailable answers 503 240
	check says_how sh -c "curl -s --max-time 10 $page/ | grep -q 'open-webui-server admin'"
	check signin_unavailable test "$(status -X POST "$page/api/v1/auths/signin" -H 'Content-Type: application/json' -d '{"email":"a@b.c","password":"x"}')" = 503
	;;
admin)
	check made sh -c "printf '%s\n' '$password' | elevate open-webui-server admin --name Admin --email $email"
	check cleaned cleaned
	check serves answers 200 30
	check create ollama create tiny -f "$here/Modelfile"
	check signin signin
	;;
chat)
	check listed listed
	check streamed streamed
	check stored stored
	;;
restart)
	check restart elevate service open-webui restart
	check serves answers 200 240
	check same_token token_works
	check signin_again signin
	check kept kept
	;;
stop)
	check stop elevate service open-webui stop
	check refuses refused
	;;
outbound)
	check sampled kill "$(cat /tmp/sampler)"
	check samples test "$(grep -c '^sample ' /tmp/sockets.log)" -ge 30
	check none no_outside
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
    // Both for everyone, through elevate, which the unlock above opened:
    // their services wait to be enabled.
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
    // The sampler of the sockets starts before the services do.
    run_step(vm, SCRIPT, "watch", 1, WATCH_SECONDS)?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate service ollama enable && elevate service open-webui enable; echo \"enable $?\"",
    )?;
    vm.expect_screen(&["enable 0"])?;
    // The commands of the catalog's bundles run with the access of whoever
    // runs them, and through elevate with root's: each first run asks, with
    // a warning, in her pane (ADR 0493).
    run_answering_until(
        vm,
        "clear; ollama --version",
        "ollama version is 0.40.19",
        FIRST_RUN_SECONDS,
    )?;
    unlock(vm)?;
    run_answering_until(vm, "clear; elevate open-webui-server --help", "serve", FIRST_RUN_SECONDS)?;
    for &(name, checks, seconds) in STEPS {
        // A long step may take elevate's unlock from the pane.
        unlock(vm)?;
        run_step(vm, SCRIPT, name, checks, seconds)?;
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
    fn the_waits_fit_in_the_tests_time() {
        let steps: u64 = STEPS.iter().map(|&(_, _, seconds)| seconds).sum();
        let waits =
            AROUND_SECONDS + INSTALL_SECONDS + WATCH_SECONDS + 2 * FIRST_RUN_SECONDS + steps;
        let time = 3 * u64::from(case_seconds(&CASE));
        assert!(waits <= time, "the waits take {waits} s, and test/times.txt gives {time} s");
    }

    #[test]
    fn each_step_of_the_script_is_run() {
        for (name, _, _) in STEPS.iter().chain([&("watch", 1, WATCH_SECONDS)]) {
            assert!(STEPS_SCRIPT.contains(&format!("\n{name})\n")), "{name}");
        }
    }
}
