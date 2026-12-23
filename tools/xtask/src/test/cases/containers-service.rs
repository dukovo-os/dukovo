// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container is a Spark service (Phase 18, ADR 0646): a service file with
//! a `[container]` runs nginx through Podman, and comes back after a reboot
//! with no one signed in. The disks are `containers-podman`'s, and the
//! root, on its disk, is the one the second boot starts from.
//!
//! Before Podman is installed, the first script, as alice with elevate,
//! puts the service file `ctr-web.toml` in place, which `service check`
//! passes, and `service ctr-web start` fails with "install Podman for
//! everyone (bundle install io.podman.podman --for-everyone)", which
//! the status of the service shows as its reason. Alice then installs
//! Podman for everyone through elevate, which allows it to run with root's
//! access at its first run in her pane. The second script, as her with
//! elevate, loads the nginx archive into the service's own storage, with
//! the folders Spark gives Podman (`--root STATE/storage --runroot
//! LIVE/storage --tmpdir LIVE/libpod`, where LIVE is
//! /system/live/containers/services/ctr-web), and checks the file, which
//! as root `service check` says is ok; a second file, whose `publish`
//! names 9090, which `network.listen` does not, is refused with the
//! setting, the port and what to add. Starting the service runs `podman
//! run` in Spark's view: the container is `service-ctr-web` in the
//! service's storage, nginx's page comes at 127.0.0.1:8080, Hull's state
//! for it is in `LIVE/hull`, and its log lines are in the service's log.
//! Stopping it ends the container, and the script prints the seconds the
//! stop took, from which the margin of ADR 0646 is set, and starts it
//! again. A second service, `ctr-acct`, runs as alice's account: a read of
//! its containers before its first start, and that start, which finds no
//! image, make its folders hers, alice loads the image into its storage with
//! the options and environment of the service, and its start answers at
//! 127.0.0.1:8081, its `podman ps` and `containers --service` show the
//! container service-ctr-acct, and its stop ends it. Enabling ctr-web
//! has Spark start it at boot. The test then forwards a port of the host to
//! the card and fetches the page from the host, where the firewall lets in
//! what a running service listens on, powers the machine off, boots it
//! again from the same disks and, with no one signed in, fetches the page
//! from the host again within 900 seconds.
//!
//! The steps wait at most 2700 seconds in all: run the case with `--timeout
//! 3600`. Each check says what it measured on the serial log.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use super::super::*;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// The service, whose name the script and the files on the disk of
/// archives spell out, as the tests check.
#[cfg(test)]
const SERVICE: &str = "ctr-web";
/// The service's files on the disk of archives, and those of the service
/// that runs as an account.
pub(super) const SERVICE_FILE: &str = "ctr-web.toml";
pub(super) const BAD_SERVICE_FILE: &str = "ctr-web-bad.toml";
pub(super) const ACCOUNT_SERVICE_FILE: &str = "ctr-acct.toml";

/// The port the container publishes, and how long a client on the host
/// waits for the page after each boot, in seconds. The service of an
/// account publishes another, which only the machine fetches.
const PORT: u16 = 8080;
const ACCOUNT_PORT: u16 = 8081;
const PAGE_SECONDS: u64 = 900;
const FIRST_BOOT_PAGE_SECONDS: u64 = 120;

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 2700;
/// How long the first script, which needs no Podman, may take.
const EARLY_SECONDS: u64 = 300;

/// The test.
pub const CASE: Case = Case {
    name: "containers-service",
    about: "A container is a Spark service (ADR 0646): with Podman installed for everyone, nginx loaded into the service's own storage and a service file with a [container] that has pull never and port 8080 published and listened on, service check passes it and refuses a file whose publish port network.listen does not name, with the setting, the port and what to add; before Podman is installed service start fails with the words that say to install it; service start runs the container as service-ctr-web, whose page answers at 127.0.0.1 and from the host through the card, whose output is in the service's log and whose Hull state is in its live folder, and service stop takes the seconds it prints; a second service that runs as an account has its folders made as that account's, though containers --service reads them first, runs its container as service-ctr-acct, answers and stops; enabled, ctr-web comes back after a reboot of the machine from the same disks with no one signed in",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, which QEMU forwards the host's port to.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: before_the_reboot,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: nothing_between, script: after_the_reboot }),
};

/// The service file for the image of the fixtures: nginx, its own command,
/// port 8080 published and listened on, no pull.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn service() -> Result<String, String> {
    let nginx = super::super::container_fixtures::fixtures()?["nginx"].reference();
    Ok(format!(
        "service_version = 3
description = \"nginx in a container\"

[container]
image = \"{nginx}\"
publish = [\"{PORT}:80\"]
pull = \"never\"

[permissions]
network.listen = [{PORT}]
network.outbound = true
"
    ))
}

/// The service file of the service that runs as alice's account: nginx
/// again, port 8081, which is listened on. It is not enabled and does not
/// start again, so that its first start, which finds no image, ends.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn account_service() -> Result<String, String> {
    let nginx = super::super::container_fixtures::fixtures()?["nginx"].reference();
    Ok(format!(
        "service_version = 3
description = \"nginx in a container, as an account\"
account = \"alice\"
enabled = false
restart = \"never\"

[container]
image = \"{nginx}\"
publish = [\"{ACCOUNT_PORT}:80\"]
pull = \"never\"

[permissions]
network.listen = [{ACCOUNT_PORT}]
network.outbound = true
"
    ))
}

/// A file as [`service`] but that publishes 9090, which `network.listen`
/// does not name.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn bad_service() -> Result<String, String> {
    Ok(service()?.replace(&format!("[\"{PORT}:80\"]"), "[\"9090:80\"]"))
}

/// The steps before Podman is installed, as alice with elevate unlocked in
/// her pane: the file passes `service check`, and a start fails once with the
/// words that say what to install, which the status of the service keeps as
/// its reason.
pub(super) const EARLY_SCRIPT: &str = r#"file=/system/settings/spark/services/ctr-web.toml

seconds=120
run install elevate cp "$disk/ctr-web.toml" "$file"
exits install 0
run check elevate service check ctr-web
exits check 0
check check "^$file: ok(;|\$)" "$out/check.out"

# Without the bundle the start fails, and the service is marked failed with
# the words that say what to do.
run start elevate service ctr-web start
exits start 1
check start-words 'could not start ctr-web: install Podman for everyone \(bundle install io.podman.podman --for-everyone\)' "$out/start.out"
run status elevate service ctr-web status -n 0
exits status 3
check status-failed 'Active: failed' "$out/status.out"
check status-why 'Why: install Podman for everyone \(bundle install io.podman.podman --for-everyone\)' "$out/status.out"
"#;

/// The steps of this case once Podman is installed, as alice with elevate
/// unlocked in her pane.
pub(super) const SCRIPT: &str = r#"state=/system/state/services/ctr-web
live=/system/live/containers/services/ctr-web
file=/system/settings/spark/services/ctr-web.toml
options="--root $state/storage --runroot $live/storage --tmpdir $live/libpod"

# The image goes into the service's own storage, as root, where the service
# will look for it: --pull=never finds nothing else.
seconds=900
run load elevate podman $options load -i "$disk/nginx.tar"
exits load 0
check load "^Loaded image: $nginx\$" "$out/load.out"
run images elevate podman $options images --format '{{.Repository}}:{{.Tag}}'
exits images 0
check images "^$nginx\$" "$out/images.out"

# The file is checked as it is put in place, as root, who is told what
# applying it does, and a file whose publish port is not listened on is
# refused with the words that say what to change.
seconds=120
run install elevate cp "$disk/ctr-web.toml" "$file"
exits install 0
run check elevate service check ctr-web
exits check 0
check check "^$file: ok(;|\$)" "$out/check.out"
run check-bad service check "$disk/ctr-web-bad.toml"
exits check-bad 1
check check-bad-words 'publishes port 9090, which network.listen does not name' "$out/check-bad.out"
check check-bad-fix 'add 9090 to network.listen' "$out/check-bad.out"

# start: nginx answers, and Spark's status and log say what runs, and Hull
# keeps the container in the service's own folder.
seconds=300
run start elevate service ctr-web start
exits start 0
waits fetch 600 curl -s -m 5 http://127.0.0.1:8080/
check welcome '<title>Welcome to nginx!</title>' "$out/fetch.out"
run status elevate service ctr-web status -n 0
exits status 0
check status-active 'Active: active \(running\)' "$out/status.out"
check status-runs 'service-ctr-web' "$out/status.out"
seconds=120
run ps elevate podman $options ps --format '{{.Names}}'
exits ps 0
check ps '^service-ctr-web$' "$out/ps.out"
waits log 60 sh -c "elevate service ctr-web logs 2>&1 | grep -E 'start worker process'"
waits hull-state 60 sh -c "elevate ls -A $live/hull | grep -q ."

# stop: the seconds it takes are printed, so that the margin Spark waits
# beyond stop.timeout (ADR 0646) can be set from them.
began=$(date +%s)
run stop elevate service ctr-web stop
took=$(($(date +%s) - began))
exits stop 0
pass stop-seconds "service ctr-web stop took $took s"
run stopped elevate service ctr-web status -n 0
exits stopped 3
check stopped 'Active: inactive' "$out/stopped.out"
run ps-stopped elevate podman $options ps -a --format '{{.Names}}'
exits ps-stopped 0
lacks ps-stopped-none '^service-ctr-web$' "$out/ps-stopped.out"
seconds=300
run restart elevate service ctr-web start
exits restart 0
waits fetch-again 600 curl -s -m 5 http://127.0.0.1:8080/
check welcome-again '<title>Welcome to nginx!</title>' "$out/fetch-again.out"

# An account: the same Podman as alice, in folders that are hers. Its first
# start finds no image and ends, which is how Spark makes the folders; alice
# then loads the image with the options and the environment the service
# has.
astate=/system/state/services/ctr-acct
alive=/system/live/services/alice/containers/ctr-acct
aoptions="--root $astate/storage --runroot $alive/storage --tmpdir $alive/libpod"
aenv="HOME=$astate TMPDIR=$astate/tmp XDG_RUNTIME_DIR=/system/live/services/alice"
seconds=120
run acct-install elevate cp "$disk/ctr-acct.toml" /system/settings/spark/services/ctr-acct.toml
exits acct-install 0
run acct-check elevate service check ctr-acct
exits acct-check 0
check acct-check '^/system/settings/spark/services/ctr-acct.toml: ok(;|$)' "$out/acct-check.out"
# Its containers are read before it ever started: Podman runs as alice for it,
# so nothing of root's is left for its first start to find.
run acct-early elevate containers --service ctr-acct list --json
exits acct-early 0
run acct-first elevate service ctr-acct start
waits acct-first-ended 120 sh -c "elevate service ctr-acct status -n 0 | grep -E 'Active: (inactive|failed)'"
run acct-owners elevate stat -c %U "$astate" "$astate/tmp" /system/live/services/alice /system/live/services/alice/containers "$alive"
exits acct-owners 0
equals acct-owners-alice "alice alice alice alice alice" "$(grep -v '^exit-status' "$out/acct-owners.out" | tr '\n' ' ' | sed 's/ $//')"
run acct-stores elevate stat -c %U "$astate/storage" "$alive/storage" "$alive/libpod"
exits acct-stores 0
equals acct-stores-alice "alice alice alice" "$(grep -v '^exit-status' "$out/acct-stores.out" | tr '\n' ' ' | sed 's/ $//')"
seconds=900
run acct-load env $aenv podman $aoptions load -i "$disk/nginx.tar"
exits acct-load 0
check acct-load "^Loaded image: $nginx\$" "$out/acct-load.out"
seconds=300
run acct-start elevate service ctr-acct start
exits acct-start 0
waits acct-fetch 600 curl -s -m 5 http://127.0.0.1:8081/
check acct-welcome '<title>Welcome to nginx!</title>' "$out/acct-fetch.out"
seconds=120
run acct-ps env $aenv podman $aoptions ps --format '{{.Names}}'
exits acct-ps 0
check acct-ps '^service-ctr-acct$' "$out/acct-ps.out"
run acct-inspect elevate containers --service ctr-acct inspect service-ctr-acct --json
exits acct-inspect 0
check acct-inspected '"name":"service-ctr-acct"' "$out/acct-inspect.out"
run acct-stats elevate containers --service ctr-acct stats --json
exits acct-stats 0
check acct-measured '"memory_bytes":[1-9]' "$out/acct-stats.out"
# The image's packages are read before the list of known flaws, which is not
# kept here.
acct_image=$(sed -n 's/.*"image_id":"\([0-9a-f]*\)".*/\1/p' "$out/acct-inspect.out")
run acct-flaws elevate containers --service ctr-acct image flaws "$acct_image" --kept --json
exits acct-flaws 1
check acct-flaws-read 'no list of known flaws is kept' "$out/acct-flaws.out"
run acct-status elevate service ctr-acct status -n 0
exits acct-status 0
check acct-runs "Runs: .*--runroot $alive/storage" "$out/acct-status.out"
run acct-stop elevate service ctr-acct stop
exits acct-stop 0
run acct-ps-after env $aenv podman $aoptions ps -a --format '{{.Names}}'
exits acct-ps-after 0
lacks acct-gone '^service-ctr-acct$' "$out/acct-ps-after.out"

# enable: Spark starts it at boot, which the next boot shows.
run enable elevate service ctr-web enable
exits enable 0
run list service list
exits list 0
check list '^ctr-web +running +on ' "$out/list.out"
sync
"#;

/// A client on the host: the page of nginx at the host's `port`, which
/// QEMU forwards to the machine's card.
///
/// # Errors
///
/// A connection that is refused or an answer that does not come in 10
/// seconds.
fn fetch_page(port: u16) -> Result<String, String> {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let limit = Duration::from_secs(10);
    let mut stream = TcpStream::connect_timeout(&address, limit)
        .map_err(|err| format!("no connection to {address}: {err}"))?;
    stream.set_read_timeout(Some(limit)).map_err(|err| err.to_string())?;
    stream
        .write_all(b"GET / HTTP/1.0\r\nHost: dukovo\r\n\r\n")
        .map_err(|err| format!("no request to {address}: {err}"))?;
    let mut text = Vec::new();
    match stream.read_to_end(&mut text) {
        Ok(_) => Ok(String::from_utf8_lossy(&text).into_owned()),
        Err(err) if !text.is_empty() => {
            Ok(format!("{} ({err})", String::from_utf8_lossy(&text)))
        }
        Err(err) => Err(format!("no answer from {address}: {err}")),
    }
}

/// Forwards a free port of the host to the container's port on the card and
/// asks for the page, every two seconds, until nginx's welcome comes or
/// `seconds` have gone, and says what it last measured if not.
fn the_host_fetches_the_page(vm: &mut Vm, seconds: u64) -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|err| format!("no free port: {err}"))?;
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    drop(listener);
    vm.monitor(&format!("hostfwd_add n0 tcp:127.0.0.1:{port}-:{PORT}"))?;
    let started = Instant::now();
    let deadline = started + Duration::from_secs(seconds);
    loop {
        let measured = fetch_page(port);
        if measured.as_deref().is_ok_and(|page| page.contains("Welcome to nginx!")) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let said = measured.unwrap_or_else(|err| err);
            let said: String = said.chars().take(200).collect();
            return Err(format!(
                "the page of nginx did not come to the host in {:?}: last measured \"{said}\"",
                started.elapsed()
            ));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn before_the_reboot(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    // Elevate is unlocked, and the bundle is not installed yet.
    run_script(vm, "run-service-early.sh", "containers-service-early", EARLY_SECONDS)?;
    install(vm, PODMAN_FILE, true)?;
    // Podman runs with the access of whoever runs it, and through elevate
    // with root's: each first run asks, with a warning, in her pane (ADR
    // 0493), hers first, as the other bundles' cases ask. Alice runs
    // Podman herself to load the image of the account's service.
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    unlock(vm)?;
    first_run(vm, "elevate podman --version", "podman version 6.2.1")?;
    // The script's steps as root go through elevate, which the pane has
    // unlocked for another 15 minutes.
    unlock(vm)?;
    run_script(vm, "run-service.sh", "containers-service", RUN_SECONDS)?;
    the_host_fetches_the_page(vm, FIRST_BOOT_PAGE_SECONDS)?;
    power_off(vm)
}

fn after_the_reboot(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    // No one signs in: Spark starts the service, which starts Podman.
    the_host_fetches_the_page(vm, PAGE_SECONDS)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_file_pulls_never_and_publishes_a_port_it_listens_on() {
        let text = service().unwrap();
        for want in [
            "service_version = 3\n",
            "image = \"docker.io/library/nginx:1.30.8-alpine\"\n",
            "publish = [\"8080:80\"]\n",
            "pull = \"never\"\n",
            "network.listen = [8080]\n",
        ] {
            assert!(text.contains(want), "{want}");
        }
        let bad = bad_service().unwrap();
        assert!(bad.contains("publish = [\"9090:80\"]\n") && bad.contains("network.listen = [8080]"));
        assert!(SCRIPT.contains(&format!("\"$disk/{SERVICE_FILE}\"")));
        assert!(SCRIPT.contains(&format!("\"$disk/{BAD_SERVICE_FILE}\"")));
    }

    #[test]
    fn the_account_s_service_is_not_enabled_and_does_not_start_again() {
        let text = account_service().unwrap();
        for want in [
            "service_version = 3\n",
            "account = \"alice\"\n",
            "enabled = false\n",
            "restart = \"never\"\n",
            "publish = [\"8081:80\"]\n",
            "pull = \"never\"\n",
            "network.listen = [8081]\n",
        ] {
            assert!(text.contains(want), "{want}");
        }
        assert_ne!(PORT, ACCOUNT_PORT);
        assert!(SCRIPT.contains(&format!("\"$disk/{ACCOUNT_SERVICE_FILE}\"")));
        assert!(SCRIPT.contains("http://127.0.0.1:8081/"));
    }

    #[test]
    fn the_services_are_loaded_and_run_in_the_storage_and_live_folders_spark_names() {
        // STATE is /system/state/services/NAME, and LIVE is
        // /system/live/containers/services/NAME for a service with no
        // account and /system/live/services/ACCOUNT/containers/NAME with
        // one (service.toml(5), CONTAINERS).
        assert!(SCRIPT.contains(&format!("state=/system/state/services/{SERVICE}\n")));
        assert!(SCRIPT.contains(&format!("live=/system/live/containers/services/{SERVICE}\n")));
        assert!(SCRIPT.contains("astate=/system/state/services/ctr-acct\n"));
        assert!(SCRIPT.contains("alive=/system/live/services/alice/containers/ctr-acct\n"));
        assert!(SCRIPT.contains(&format!("file=/system/settings/spark/services/{SERVICE}.toml\n")));
        assert!(
            SCRIPT.contains("options=\"--root $state/storage --runroot $live/storage --tmpdir $live/libpod\"\n")
        );
        assert!(SCRIPT.contains(
            "aoptions=\"--root $astate/storage --runroot $alive/storage --tmpdir $alive/libpod\"\n"
        ));
        // Podman's environment as Spark gives it to a service with an
        // account: the state folder is its home, and the account's live
        // folder its runtime folder.
        assert!(SCRIPT.contains(
            "aenv=\"HOME=$astate TMPDIR=$astate/tmp XDG_RUNTIME_DIR=/system/live/services/alice\"\n"
        ));
        assert_eq!(SERVICE_FILE, format!("{SERVICE}.toml"));
        assert!(SCRIPT.contains("^service-ctr-web$"));
        assert!(SCRIPT.contains("^service-ctr-acct$"));
        // No folder of the old names, which collided with other programs'.
        for script in [SCRIPT, EARLY_SCRIPT] {
            assert!(!script.contains("/system/live/ctr-web"), "{script}");
        }
    }

    #[test]
    fn every_command_whose_output_is_checked_has_its_exit_status_checked() {
        // `acct-first` asks for the start of a service that ends at once for
        // want of an image, which is how Spark makes its folders; what
        // follows it checks the state it left.
        const UNCHECKED: &[&str] = &["acct-first"];
        for script in [SCRIPT, EARLY_SCRIPT] {
            for line in script.lines().filter(|line| line.starts_with("run ")) {
                let step = line.split(' ').nth(1).unwrap();
                let checked = script.lines().any(|other| other.starts_with(&format!("exits {step} ")));
                assert!(checked || UNCHECKED.contains(&step), "{step}");
            }
        }
    }

    #[test]
    fn a_start_before_podman_is_installed_fails_with_the_words_that_say_to_install_it() {
        let source = include_str!("../../../../../userspace/programs/manifest/src/service/container.rs");
        assert!(source.contains(
            "install Podman for everyone (bundle install io.podman.podman --for-everyone)"
        ));
        assert!(EARLY_SCRIPT.contains(
            "could not start ctr-web: install Podman for everyone \\(bundle install io.podman.podman --for-everyone\\)"
        ));
        // The checks of the file read as root, whose answer says what
        // applying it does after `ok`.
        for script in [SCRIPT, EARLY_SCRIPT] {
            assert!(script.contains("^$file: ok(;|\\$)"));
            assert!(!script.contains("ok\\$\""));
        }
    }

    #[test]
    fn the_script_prints_the_seconds_a_stop_takes() {
        assert!(SCRIPT.contains("began=$(date +%s)\nrun stop elevate service ctr-web stop\n"));
        assert!(SCRIPT.contains("pass stop-seconds \"service ctr-web stop took $took s\"\n"));
    }

    #[test]
    fn the_second_boot_is_from_the_same_disks_and_waits_longer_than_the_first() {
        let second = CASE.second.as_ref().unwrap();
        assert_eq!(second.cmdline, CASE.cmdline);
        const { assert!(PAGE_SECONDS > FIRST_BOOT_PAGE_SECONDS) };
        const { assert!(RUN_SECONDS < 3600) };
        for wait in SCRIPT.lines().filter(|line| line.starts_with("waits ")) {
            let seconds: u64 = wait.split(' ').nth(2).unwrap().parse().unwrap();
            assert!((1..=600).contains(&seconds), "{wait}");
        }
    }

    #[test]
    fn the_refusal_the_script_looks_for_is_the_words_the_check_gives() {
        // The words are those of check_publish in the service file crate.
        let source = include_str!("../../../../../userspace/programs/manifest/src/service/container.rs");
        assert!(source.contains("publishes port {host}, which network.listen does not"));
        assert!(source.contains("add {host} to network.listen"));
        assert!(SCRIPT.contains("publishes port 9090, which network.listen does not name"));
    }
}
