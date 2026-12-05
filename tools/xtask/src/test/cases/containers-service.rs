// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container is a Spark service (Phase 18, ADR 0646): a service file with
//! a `[container]` runs nginx through Podman, and comes back after a reboot
//! with no one signed in. The disks are `containers-podman`'s, and the
//! root, on its disk, is the one the second boot starts from.
//!
//! Alice installs Podman for everyone through elevate, which allows it to
//! run with root's access at its first run in her pane. The script, as her
//! with elevate, loads the nginx archive into the service's own storage,
//! with the folders Spark gives Podman (`--root STATE/storage --runroot
//! LIVE/storage --tmpdir LIVE/libpod`), writes the service file
//! `ctr-web.toml` (`pull = "never"`, port 8080 published and named in
//! `network.listen`) and checks it with `service check`; a second
//! file, whose `publish` names 9090, which `network.listen` does not, is
//! refused with the setting, the port and what to add. `service ctr-web
//! start` runs `podman run` in Spark's view: the container
//! is `service-ctr-web` in the service's storage, nginx's page comes at
//! 127.0.0.1:8080 and its log lines are in the service's log. `service
//! ctr-web enable` has Spark start it at boot. The test then forwards a
//! port of the host to the card and fetches the page from the host, where
//! the firewall lets in what a running service listens on, powers the
//! machine off, boots it again from the same disks and, with no one signed
//! in, fetches the page from the host again within 900 seconds.
//!
//! The steps wait at most 1800 seconds in all: run the case with `--timeout
//! 2700`. Each check says what it measured on the serial log.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use super::super::*;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// The service, whose name the script and the files on the disk of
/// archives spell out, as the tests check.
#[cfg(test)]
const SERVICE: &str = "ctr-web";
/// The service's files on the disk of archives.
pub(super) const SERVICE_FILE: &str = "ctr-web.toml";
pub(super) const BAD_SERVICE_FILE: &str = "ctr-web-bad.toml";

/// The port the container publishes, and how long a client on the host
/// waits for the page after each boot, in seconds.
const PORT: u16 = 8080;
const PAGE_SECONDS: u64 = 900;
const FIRST_BOOT_PAGE_SECONDS: u64 = 120;

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 1800;

/// The test.
pub const CASE: Case = Case {
    name: "containers-service",
    about: "A container is a Spark service (ADR 0646): with Podman installed for everyone, nginx loaded into the service's own storage and a service file with a [container] that has pull never and port 8080 published and listened on, service check passes it and refuses a file whose publish port network.listen does not name, with the setting, the port and what to add; service start runs the container as service-ctr-web, whose page answers at 127.0.0.1 and from the host through the card, and whose output is in the service's log; enabled, it comes back after a reboot of the machine from the same disks with no one signed in",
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

/// A file as [`service`] but that publishes 9090, which `network.listen`
/// does not name.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn bad_service() -> Result<String, String> {
    Ok(service()?.replace(&format!("[\"{PORT}:80\"]"), "[\"9090:80\"]"))
}

/// The steps of this case, as alice with elevate unlocked in her pane.
pub(super) const SCRIPT: &str = r#"state=/system/state/services/ctr-web
live=/system/live/ctr-web
file=/system/settings/spark/services/ctr-web.toml

# The image goes into the service's own storage, as root, where the service
# will look for it: --pull=never finds nothing else.
seconds=900
run load elevate podman --root $state/storage --runroot $live/storage --tmpdir $live/libpod load -i "$disk/nginx.tar"
check load "^Loaded image: $nginx\$" "$out/load.out"
run images elevate podman --root $state/storage --runroot $live/storage --tmpdir $live/libpod images --format '{{.Repository}}:{{.Tag}}'
check images "^$nginx\$" "$out/images.out"

# The file is checked as it is put in place, and a file whose publish port
# is not listened on is refused with the words that say what to change.
seconds=120
run install elevate cp "$disk/ctr-web.toml" "$file"
exits install 0
run check service check ctr-web
check check "^$file: ok\$" "$out/check.out"
run check-bad service check "$disk/ctr-web-bad.toml"
exits check-bad 1
check check-bad-words 'publishes port 9090, which network.listen does not name' "$out/check-bad.out"
check check-bad-fix 'add 9090 to network.listen' "$out/check-bad.out"

# start: nginx answers, and Spark's status and log say what runs.
seconds=300
run start elevate service ctr-web start
exits start 0
waits fetch 600 curl -s -m 5 http://127.0.0.1:8080/
check welcome '<title>Welcome to nginx!</title>' "$out/fetch.out"
run status elevate service ctr-web status -n 0
check status-active 'Active: active \(running\)' "$out/status.out"
check status-runs 'service-ctr-web' "$out/status.out"
seconds=120
run ps elevate podman --root $state/storage --runroot $live/storage --tmpdir $live/libpod ps --format '{{.Names}}'
check ps '^service-ctr-web$' "$out/ps.out"
waits log 60 sh -c "elevate service ctr-web logs 2>&1 | grep -E 'start worker process'"

# enable: Spark starts it at boot, which the next boot shows.
run enable elevate service ctr-web enable
exits enable 0
run list service list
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
    install(vm, PODMAN_FILE, true)?;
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
    fn the_service_is_loaded_and_run_in_one_storage_named_as_spark_names_it() {
        // STATE is /system/state/services/NAME and LIVE /system/live/NAME for
        // a service with no account (service.toml(5), CONTAINERS).
        assert!(SCRIPT.contains(&format!("state=/system/state/services/{SERVICE}\n")));
        assert!(SCRIPT.contains(&format!("live=/system/live/{SERVICE}\n")));
        assert!(SCRIPT.contains(&format!("file=/system/settings/spark/services/{SERVICE}.toml\n")));
        assert_eq!(SERVICE_FILE, format!("{SERVICE}.toml"));
        assert!(SCRIPT.contains("^service-ctr-web$"));
        assert!(SCRIPT.contains("--root $state/storage --runroot $live/storage --tmpdir $live/libpod load"));
    }

    #[test]
    fn the_second_boot_is_from_the_same_disks_and_waits_longer_than_the_first() {
        let second = CASE.second.as_ref().unwrap();
        assert_eq!(second.cmdline, CASE.cmdline);
        const { assert!(PAGE_SECONDS > FIRST_BOOT_PAGE_SECONDS) };
        const { assert!(RUN_SECONDS < 2700) };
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
