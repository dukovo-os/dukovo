// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hollama, the catalog's chat page for Ollama, is served behind a password
//! and reaches Ollama for the page (ADRs 0904 to 0906). Dukovo's root is on
//! a disk, and a second disk holds the `.dkv` files `ob ports` packed for
//! Ollama and Hollama, the tiny model of the `ollama` test with its
//! Modelfile, and the script that makes the checks. Through elevate, Alice
//! installs both for everyone and enables them: authd makes the accounts
//! ollama and hollama, and hollama-server takes the port Spark holds. Until
//! a password is set, every request is a 503 that says how to set one, and
//! the log says so; `elevate hollama-server password`, asked the password
//! twice on its input, writes its hash as the account's. Then a request
//! without it is a 401 that asks for it, and with it, under any user name,
//! the page is served: a route of the page is its index, a hashed file
//! comes gzipped and kept a year, and the page's version is a file. Under
//! /ollama/, with a browser's Origin of another host, which Ollama itself
//! refuses, the model is listed, and an answer streams its 16 tokens a
//! line each. Ten wrong passwords make the address wait, the right one
//! too. With the machine's certificate named in its service file and a
//! restart, it serves HTTPS to a client that trusts that certificate, and
//! refuses HTTP. Stopped, its port refuses. The power button ends it.

use super::super::*;

/// The disk of bundles' label.
const LABEL: &str = "BUNDLES";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// Ollama's and Hollama's bundle files.
const OLLAMA: &str = "com.ollama.ollama-0.40.19.dkv";
const HOLLAMA: &str = "io.github.fmaclen.hollama-0.39.0.dkv";

/// The start of the name of Hollama's bundle file.
pub(in crate::test) const BUNDLE_PREFIX: &str = "io.github.fmaclen.hollama-";

/// The steps' script, by its path on the disk.
const SCRIPT: &str = "/volumes/vdb/hollama.sh";

/// Dukovo's root on a copy of the test image, and the two bundles, with
/// the model and the checks' script beside them.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: HOLLAMA_FILES, ..bundle_files_disk(80 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "hollama",
    about: "Hollama, the catalog's chat page for Ollama, is served behind a password and reaches Ollama for the page (ADRs 0904 to 0906): installed for everyone with Ollama and enabled, it runs as its own account on the port Spark holds; without a password every request is a 503 that says how to set one; hollama-server password writes the hash as the account's; then no password is a 401 that asks for it, and with it the page is served, a route of it its index, a hashed file gzipped and kept a year, its version a file; under /ollama/, with an Origin Ollama refuses, the model is listed and an answer streams its tokens; ten wrong passwords make the address wait; with the machine's certificate it serves HTTPS and refuses HTTP; stopped, its port refuses",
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
    script: hollama,
    disks: DISKS,
    second: None,
};

/// The steps, a script the test runs from the disk of bundles, one for
/// each argument: it uses the services as an administrator and as a
/// client, and counts the checks that held, which it prints after them.
const STEPS_SCRIPT: &str = r#"# The steps of the hollama test that the shell takes, one for each
# argument. Each step prints ok-NAME for each check that held and
# FAIL-NAME for each that did not, then how many held, and its commands'
# output goes to /tmp/steps.log. The commands of an administrator go
# through elevate, which the test has unlocked in the pane.
here=$(cd "$(dirname "$0")" && pwd)
conf=/shared/services/io.github.fmaclen.hollama/hollama/conf
service_file=/system/settings/spark/services/hollama.toml
site=/applications/io.github.fmaclen.hollama/share/hollama
page=http://127.0.0.1:4173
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

# Whether the service's log has a line that matches $1, which logd takes
# a moment after the server wrote it.
logged() {
	tries=0
	until elevate log hollama | grep -q -e "$1"; do
		tries=$((tries + 1))
		[ "$tries" -lt 10 ] || return 1
		sleep 1
	done
}

# The status of the answer to a request, curl's arguments being given.
status() {
	curl -s -o /dev/null -w '%{http_code}' "$@"
}

# A request with the password, under a user name of no account's.
with_password() {
	curl -s -u "anyone:$password" "$@"
}

# Whether the page answers $1 to a request for /, within 30 seconds: the
# service may still be starting.
answers() {
	tries=0
	until test "$(status -u "anyone:$password" "$page/")" = "$1"; do
		tries=$((tries + 1))
		[ "$tries" -lt 30 ] || return 1
		sleep 1
	done
}

# Whether a request without the password is a 401, within 5 seconds: the
# server looks at its password file at most once a second, so one just
# set may be a moment from taking effect.
asks_for_it() {
	tries=0
	until test "$(status "$page/")" = 401; do
		tries=$((tries + 1))
		[ "$tries" -lt 5 ] || return 1
		sleep 1
	done
}

set_password() {
	printf '%s\n%s\n' "$password" "$password" | elevate hollama-server password
}

# The headers of the answer to a request with the password for $1,
# gzip taken.
headers() {
	with_password -D - -o /dev/null -H 'Accept-Encoding: gzip' "$page$1" | tr -d '\r'
}

# A hashed file of the page that has a gzipped copy, by its path.
hashed_file() {
	elevate find "$site/_app/immutable" -name '*.js.gz' | head -n 1 | sed -e "s|^$site||" -e 's|\.gz$||'
}

gzipped_and_kept() {
	file=$(hashed_file)
	test -n "$file" || return 1
	headers "$file" >/tmp/headers
	grep -qi '^content-encoding: gzip$' /tmp/headers &&
		grep -qi '^cache-control: public, max-age=31536000, immutable$' /tmp/headers
}

route_is_index() {
	with_password "$page/" >/tmp/index.html &&
		grep -q '<title>Hollama</title>' /tmp/index.html &&
		with_password "$page/sessions/abc" | cmp -s - /tmp/index.html
}

# A browser's page from another host, which Ollama refuses itself and
# hollama-server passes on as its own request.
elsewhere='Origin: http://elsewhere.example'

refused_directly() {
	test "$(status -H "$elsewhere" http://127.0.0.1:11434/api/tags)" = 403
}

listed() {
	with_password -H "$elsewhere" "$page/ollama/api/tags" | jq -r '.models[].name' | grep -q '^tiny:latest$'
}

# An answer of 16 tokens, streamed: a line for each token and one that
# ends it, as Ollama sends them.
streamed() {
	with_password -N -H "$elsewhere" "$page/ollama/api/generate" -d \
		'{"model":"tiny","prompt":"a","options":{"num_predict":16,"seed":1,"temperature":0}}' >/tmp/chat &&
		test "$(wc -l </tmp/chat)" -gt 2 &&
		test "$(tail -n 1 /tmp/chat | jq -r '.done')" = true &&
		test "$(tail -n 1 /tmp/chat | jq -r '.eval_count')" = 16
}

wrong_passwords() {
	for i in 1 2 3 4 5 6 7 8 9 10; do
		test "$(status -u anyone:wrong "$page/")" = 401 || return 1
	done
}

# As hollama-server(8) says: the machine's own certificate in its service
# file, and a restart, which has Spark copy it.
https_set_up() {
	elevate sed -i '/^secrets = /a certificates = ["this-machine"]' "$service_file" &&
		elevate service hollama restart &&
		cert show this-machine --pem >/tmp/cert.pem
}

# The page over HTTPS, for a client that trusts the machine's certificate
# alone and checks that it names localhost, within 30 seconds.
serves_https() {
	tries=0
	until with_password --cacert /tmp/cert.pem https://localhost:4173/ | grep -q '<title>Hollama</title>'; do
		tries=$((tries + 1))
		[ "$tries" -lt 30 ] || return 1
		sleep 1
	done
}

case "$1" in
password)
	check no_password answers 503
	check says_how sh -c "curl -s $page/ | grep -q 'elevate hollama-server password'"
	check logged_none logged 'no password is set'
	check set set_password
	check file test "$(elevate stat -c '%U %a' "$conf/password")" = "hollama 600"
	check asks asks_for_it
	check served answers 200
	;;
page)
	check route route_is_index
	check gzipped gzipped_and_kept
	check version sh -c "curl -s -u 'anyone:$password' $page/api/metadata | jq -e '.currentVersion == \"0.39.0\"'"
	check settings test "$(elevate stat -c '%U %a' "$conf/hollama.conf")" = "hollama 600"
	;;
ollama)
	check create ollama create tiny -f "$here/Modelfile"
	check refused_directly refused_directly
	check listed listed
	check streamed streamed
	;;
waits)
	check wrong wrong_passwords
	check waits test "$(status -u "anyone:$password" "$page/")" = 429
	check logged logged 'gave 10 wrong passwords within a minute'
	;;
https)
	check set_up https_set_up
	check https serves_https
	check no_http test "$(status -u "anyone:$password" "$page/")" = 400
	check logged logged 'serving HTTPS with the certificate this-machine'
	;;
stop)
	check stop elevate service hollama stop
	check refuses sh -c "! curl -s -o /dev/null $page/"
	;;
esac
echo "$1 $held of $checked"
"#;

/// Makes the disk: Ollama's and Hollama's bundles, the model and its
/// Modelfile, and the steps' script, `hollama.sh`.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| {
        name.starts_with(BUNDLE_PREFIX) || name.starts_with(cases::ollama::BUNDLE_PREFIX)
    })?;
    add_disk_files(path, &[("tiny.gguf", gguf::tiny_llama())])?;
    add_disk_files(path, &[("Modelfile", cases::ollama::MODELFILE), ("hollama.sh", STEPS_SCRIPT)])
}

fn hollama(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // Both for everyone, through elevate, which asks once: their services
    // wait to be enabled.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {OLLAMA} | grep \
             installed; cd"
        ),
    )?;
    answer_prompt(vm, &format!("{OLLAMA}:"), "queen of hearts")?;
    vm.expect_screen(&["installed com.ollama.ollama 0.40.19, for everyone"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd {VOLUME}; elevate bundle install --for-everyone --yes {HOLLAMA} | grep -e \
             'as the account' -e installed; cd"
        ),
    )?;
    vm.expect_screen(&[
        "hollama, as the account hollama, starting once an administrator enables it",
        // The line goes on past the screen's edge.
        "installed io.github.fmaclen.hollama 0.39.0, for everyone",
    ])?;
    vm.expect_anywhere("authd: made the account hollama (")?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate service ollama enable && elevate service hollama enable; echo \"enable $?\"",
    )?;
    vm.expect_screen(&["enable 0"])?;
    vm.expect_anywhere("Listening on 127.0.0.1:11434 (version 0.40.19)")?;
    vm.expect_anywhere("hollama-server: serving HTTP: the password crosses the network")?;
    // The commands of the catalog's bundles run with the access of whoever
    // runs them, and through elevate with root's: each first run asks, with
    // a warning, in her pane (ADR 0493).
    run_answering_until(vm, "clear; ollama --version", "ollama version is 0.40.19", 120)?;
    unlock(vm)?;
    run_answering_until(vm, "clear; elevate hollama-server --help", "sets the page's password", 120)?;
    run_step(vm, SCRIPT, "password", 7, 120)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "page", 4, 120)?;
    // The engine loads the model under emulation in a minute or two.
    run_step(vm, SCRIPT, "ollama", 4, 600)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "waits", 3, 120)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "https", 4, 300)?;
    unlock(vm)?;
    run_step(vm, SCRIPT, "stop", 2, 120)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
