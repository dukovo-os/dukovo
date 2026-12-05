// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The images people run, whole, under Podman (Phase 18, ADRs 0641 and
//! 0647): debian, ubuntu, nginx, postgres and redis, each loaded from its
//! OCI archive on the third disk and run from its own config, with the
//! entrypoint and the environment its release gives. The disks, the install
//! and the checks are `containers-podman`'s.
//!
//! debian lists its installed packages with `apt list --installed | head`
//! and says its release, ubuntu's `/etc/lsb-release` says 26.04. nginx
//! behind `-p 8080:80` serves its welcome page at 127.0.0.1:8080 and the
//! environment of its image has the version. postgres
//! with `POSTGRES_PASSWORD` runs its entrypoint, which makes the database and
//! restarts the server, and then `pg_isready` answers and `psql -c 'select
//! 1'` through `exec` answers 1. redis answers `redis-cli ping` with PONG.
//!
//! Then `hull image flaws IMAGE --osv FILE` reads the packages of the
//! alpine and debian images through Podman's name for their top layer and
//! checks them against two OSV exports `ob` made by hand, with no network:
//! each holds one advisory for a package the fixture has (musl 1.2.6-r3 of
//! Alpine 3.24, glibc 2.41-12+deb13u5 of Debian 13), one whose fix the
//! installed version already has, and one for another release. The table
//! has the first of them, with its fix and severity and exit status 3,
//! and `--json` says the same of the package.
//!
//! The postgres steps wait up to 1500 seconds for the entrypoint's
//! initialization without KVM, and all the steps 4200: run the case
//! with `--timeout 5400`. Each check says what it measured on the serial log.

use super::super::*;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 4200;

/// The test.
pub const CASE: Case = Case {
    name: "containers-images",
    about: "The images people run run whole under Podman (ADRs 0641, 0647), each from its OCI archive and its own config: debian lists its packages with apt, ubuntu says 26.04 in /etc/lsb-release, nginx behind a published port serves its welcome page and has its version in its environment, postgres with POSTGRES_PASSWORD makes its database through its entrypoint and answers pg_isready and psql select 1 through exec, redis answers PONG; hull image flaws on the alpine and debian images against two OSV exports on the disk, with no network, finds the advisory for musl and for glibc with its fixed version and severity, exits 3, and leaves out the advisory the installed version has the fix of and the one of another release",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, as containers-network has it, for the published port.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: containers_images,
    disks: DISKS,
    second: None,
};

/// The steps of this case.
pub(super) const SCRIPT: &str = r#"# why STEP NAME: after a failed wait, the container's state and last lines.
why() {
	run "$1-why" sh -c "podman ps -a --filter name=^$2\$ --format '{{.Status}}'; podman logs --tail 6 $2"
	shows "$out/$1-why.out"
}
seconds=900
run load-debian podman load -i "$disk/debian.tar"
check load-debian "^Loaded image: $debian\$" "$out/load-debian.out"
run load-ubuntu podman load -i "$disk/ubuntu.tar"
check load-ubuntu "^Loaded image: $ubuntu\$" "$out/load-ubuntu.out"
run load-nginx podman load -i "$disk/nginx.tar"
check load-nginx "^Loaded image: $nginx\$" "$out/load-nginx.out"
run load-postgres podman load -i "$disk/postgres.tar"
check load-postgres "^Loaded image: $postgres\$" "$out/load-postgres.out"
run load-redis podman load -i "$disk/redis.tar"
check load-redis "^Loaded image: $redis\$" "$out/load-redis.out"
run load-alpine podman load -i "$disk/alpine.tar"
check load-alpine "^Loaded image: $alpine\$" "$out/load-alpine.out"

# debian: the package list and the release.
seconds=300
run debian-apt podman run --rm $debian sh -c 'apt list --installed 2> /dev/null | head -n 5'
check debian-apt '^Listing' "$out/debian-apt.out"
check debian-package '/now .* \[installed' "$out/debian-apt.out"
run debian-release podman run --rm $debian cat /etc/debian_version
check debian-release '^13\.8$' "$out/debian-release.out"

# ubuntu: the release.
run ubuntu-lsb podman run --rm $ubuntu cat /etc/lsb-release
check ubuntu-lsb '^DISTRIB_RELEASE=26\.04$' "$out/ubuntu-lsb.out"

# nginx: its entrypoint starts it, a published port reaches it, and its
# environment is the image's own.
seconds=180
run nginx podman run -d --name ngx -p 8080:80 $nginx
exits nginx 0
waits_on ngx nginx-fetch 120 curl -s -m 5 http://127.0.0.1:8080/ || why nginx-fetch ngx
check nginx-welcome '<title>Welcome to nginx!</title>' "$out/nginx-fetch.out"
run nginx-env podman exec ngx printenv NGINX_VERSION
check nginx-env '^1\.30\.8$' "$out/nginx-env.out"
run nginx-stop podman stop -t 10 ngx
exits nginx-stop 0
run nginx-rm podman rm -f ngx
exits nginx-rm 0

# postgres: the entrypoint makes the database and restarts the server; each
# wait has room for the emulated machine.
seconds=300
run postgres podman run -d --name pg -e POSTGRES_PASSWORD=secret $postgres
exits postgres 0
waits_on pg postgres-init 1500 sh -c "podman logs pg 2>&1 | grep -F 'PostgreSQL init process complete'" || why postgres-init pg
waits_on pg postgres-ready 600 podman exec pg pg_isready -h 127.0.0.1 -U postgres || why postgres-ready pg
check postgres-isready 'accepting connections' "$out/postgres-ready.out"
run postgres-select podman exec -e PGPASSWORD=secret pg psql -h 127.0.0.1 -U postgres -tAc 'select 1'
check postgres-select '^1$' "$out/postgres-select.out"
run postgres-version podman exec pg postgres --version
check postgres-version '^postgres \(PostgreSQL\) 19\.0' "$out/postgres-version.out"
seconds=120
run postgres-stop podman stop -t 60 pg
exits postgres-stop 0
run postgres-rm podman rm -f pg
exits postgres-rm 0

# redis.
seconds=180
run redis podman run -d --name rds $redis
exits redis 0
waits_on rds redis-ping 180 podman exec rds redis-cli ping || why redis-ping rds
check redis-pong '^PONG$' "$out/redis-ping.out"
run redis-rm podman rm -f rds
exits redis-rm 0

# Known flaws, from the export on the disk: the advisory of the package the
# image has, with its fix and severity, and not the other two.
seconds=180
run flaws-alpine hull image flaws --osv "$disk/Alpine.zip" $alpine
exits flaws-alpine 3
check flaws-alpine-head '^Alpine:v3\.24: 1 of [0-9]+ source packages have known flaws' "$out/flaws-alpine.out"
check flaws-alpine-row '^musl .*1\.2\.6-r3 +1\.2\.6-r9 +critical +ALPINE-CVE-2026-0001' "$out/flaws-alpine.out"
lacks flaws-alpine-others 'ALPINE-CVE-2026-000[23]' "$out/flaws-alpine.out"
run flaws-alpine-json hull image flaws --json --osv "$disk/Alpine.zip" $alpine
exits flaws-alpine-json-exit 3
json=$(grep '^{' "$out/flaws-alpine-json.out" | head -n 1)
equals flaws-alpine-json "1.2.6-r3 1.2.6-r9 critical ALPINE-CVE-2026-0001" "$(echo "$json" | jq -r '.flaws[] | select(.package == "musl") | "\(.version) \(.fixed) \(.severity) \(.advisories[0].id)"' 2>&1)"
run flaws-debian hull image flaws --osv "$disk/Debian.zip" $debian
exits flaws-debian 3
check flaws-debian-head '^Debian:13: 1 of [0-9]+ source packages have known flaws' "$out/flaws-debian.out"
check flaws-debian-row '^glibc .*2\.41-12\+deb13u5 +2\.41-12\+deb13u9 +medium +DEBIAN-CVE-2026-0001' "$out/flaws-debian.out"
lacks flaws-debian-others 'DEBIAN-CVE-2026-000[23]' "$out/flaws-debian.out"
run flaws-debian-json hull image flaws --json --osv "$disk/Debian.zip" $debian
exits flaws-debian-json-exit 3
json=$(grep '^{' "$out/flaws-debian-json.out" | head -n 1)
equals flaws-debian-json "2.41-12+deb13u5 2.41-12+deb13u9 medium DEBIAN-CVE-2026-0001" "$(echo "$json" | jq -r '.flaws[] | select(.package == "glibc") | "\(.version) \(.fixed) \(.severity) \(.advisories[0].id)"' 2>&1)"
"#;

fn containers_images(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, false)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    // hull runs podman by its name, which is the person's command too.
    run_script(vm, "run-images.sh", "containers-images", RUN_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::container_fixtures::{ALPINE_HIT, DEBIAN_HIT, Hit};

    /// `text` as a pattern of `grep -E`: its dots and pluses are plain.
    fn pattern(text: &str) -> String {
        text.replace('.', "\\.").replace('+', "\\+")
    }

    #[test]
    fn the_flaw_rows_the_script_looks_for_are_the_exports_advisories() {
        for (hit, row, head) in [
            (&ALPINE_HIT, "flaws-alpine-row", "Alpine:v3\\.24"),
            (&DEBIAN_HIT, "flaws-debian-row", "Debian:13"),
        ] {
            let Hit { id, package, installed, fixed, severity } = hit;
            let want = format!(
                "check {row} '^{package} .*{} +{} +{severity} +{id}'",
                pattern(installed),
                pattern(fixed)
            );
            assert!(SCRIPT.contains(&want), "{want}");
            assert!(SCRIPT.contains(&format!("'^{head}: 1 of ")), "{head}");
        }
        for (hit, json) in [
            (&ALPINE_HIT, "\"1.2.6-r3 1.2.6-r9 critical ALPINE-CVE-2026-0001\""),
            (&DEBIAN_HIT, "\"2.41-12+deb13u5 2.41-12+deb13u9 medium DEBIAN-CVE-2026-0001\""),
        ] {
            let said = format!("{} {} {} {}", hit.installed, hit.fixed, hit.severity, hit.id);
            assert_eq!(json, format!("\"{said}\""));
            assert!(SCRIPT.contains(json), "{json}");
        }
    }

    #[test]
    fn every_image_the_script_runs_is_loaded_first_from_its_archive() {
        for name in ["debian", "ubuntu", "nginx", "postgres", "redis", "alpine"] {
            let load = format!("podman load -i \"$disk/{name}.tar\"");
            let run = SCRIPT.find(&load).unwrap_or(usize::MAX);
            let used = SCRIPT.rfind(&format!("${name}")).unwrap_or(0);
            assert!(run < used, "{name} is used before it is loaded");
        }
        assert!(SCRIPT.contains("\"$disk/Alpine.zip\"") && SCRIPT.contains("\"$disk/Debian.zip\""));
    }

    #[test]
    fn the_postgres_waits_have_room_and_every_wait_names_its_seconds() {
        assert!(SCRIPT.contains("waits_on pg postgres-init 1500 "));
        assert!(SCRIPT.contains("waits_on pg postgres-ready 600 "));
        for wait in SCRIPT.lines() {
            let seconds = match wait.split(' ').collect::<Vec<_>>()[..] {
                ["waits", _, seconds, ..] | ["waits_on", _, _, seconds, ..] => seconds,
                _ => continue,
            };
            let seconds: u64 = seconds.parse().unwrap();
            assert!((1..=1500).contains(&seconds), "{wait}");
        }
        const { assert!(RUN_SECONDS < 5400) };
        assert!(PODMAN_FILE.starts_with("io.podman.podman-"));
    }
}
