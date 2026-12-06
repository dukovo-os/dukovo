// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Docker Compose runs a web server with its database under Podman (Phase
//! 18, ADR 0644). The disks and the install are `containers-podman`'s, with
//! the Compose bundle installed beside Podman's, and the script runs as
//! alice from a copy of the folder `compose` of the disk of archives in her
//! home.
//!
//! Its Compose file has `web`, nginx behind port 8081 that waits for `db`,
//! which is postgres with a named volume and a health check, and for the
//! image `tiny`, built from a Dockerfile of busybox in the folder beside it,
//! as Compose names it. `podman compose up -d` starts the API service on
//! demand, since Compose speaks to its socket, builds `tiny` through Podman's
//! build endpoint, and makes the three containers on a network of the
//! project's own. The case waits for both health checks, which hull-monitor
//! runs on Podman's timer, to say healthy (postgres's once its entrypoint
//! has set the database up), asks `web` for `db` by name with the
//! command `getent hosts db`, fetches nginx's page through the published
//! port, lists and logs the project with `compose ps` and `logs`, and
//! checks that `compose down -v` leaves no container and no volume. Then
//! the case runs `docker compose up -d` and `down` once, as the same
//! commands under another name.
//!
//! The postgres steps wait up to 1500 seconds for the health check without
//! KVM, and all the steps 4200: run the case with `--timeout 5400`. Each
//! check says what it measured on the serial log.

use super::super::*;
use super::containers_podman::{
    COMPOSE_FILE, DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script,
};

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 4200;

/// The test.
pub const CASE: Case = Case {
    name: "containers-compose",
    about: "Docker Compose runs a web server with its database under Podman (ADR 0644): podman compose up -d starts Podman's API service on demand, builds a third service from a Dockerfile through Podman's build endpoint and makes nginx, which depends on postgres, and postgres with a named volume and a health check, on a network of the project's own; both health checks say healthy, the web container finds db by name, nginx's page comes through the published port, compose ps and logs list and show the project, and compose down -v leaves no container and no volume; docker compose up -d and down then do the same under the other name",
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
    script: containers_compose,
    disks: DISKS,
    second: None,
};

/// The project's Compose file for the images of the fixtures.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn compose_file() -> Result<String, String> {
    let fixtures = super::super::container_fixtures::fixtures()?;
    let (nginx, postgres) = (fixtures["nginx"].reference(), fixtures["postgres"].reference());
    Ok(format!(
        "name: demo
services:
  web:
    image: {nginx}
    ports:
      - \"8081:80\"
    depends_on:
      - db
    healthcheck:
      test: [\"CMD-SHELL\", \"wget -q -O /dev/null http://127.0.0.1/ || exit 1\"]
      interval: 10s
      timeout: 5s
      retries: 30
  db:
    image: {postgres}
    environment:
      POSTGRES_PASSWORD: secret
    volumes:
      - dbdata:/var/lib/postgresql
    healthcheck:
      test: [\"CMD-SHELL\", \"pg_isready -h 127.0.0.1 -U postgres\"]
      interval: 10s
      timeout: 5s
      retries: 120
  tiny:
    build: ./tiny
volumes:
  dbdata: {{}}
"
    ))
}

/// The Dockerfile of `tiny`: busybox, saying it is up and waiting. Compose
/// looks for `Dockerfile` in a build's folder and knows no `Containerfile`.
///
/// # Errors
///
/// If the fixtures do not read.
pub(super) fn tiny_dockerfile() -> Result<String, String> {
    let busybox = super::super::container_fixtures::fixtures()?["busybox"].reference();
    Ok(format!("FROM {busybox}\nCMD [\"sh\", \"-c\", \"echo tiny-up; sleep 3600\"]\n"))
}

/// The steps of this case.
pub(super) const SCRIPT: &str = r#"seconds=900
run load-nginx podman load -i "$disk/nginx.tar"
check load-nginx "^Loaded image: $nginx\$" "$out/load-nginx.out"
run load-postgres podman load -i "$disk/postgres.tar"
check load-postgres "^Loaded image: $postgres\$" "$out/load-postgres.out"
run load-busybox podman load -i "$disk/busybox.tar"
check load-busybox "^Loaded image: $busybox\$" "$out/load-busybox.out"
rm -rf "$HOME/demo"
cp -R "$disk/compose" "$HOME/demo"
cd "$HOME/demo" || fail project "no folder $HOME/demo"
equals project-files "compose.yaml tiny" "$(ls | tr '\n' ' ' | sed 's/ $//')"

# up: the API service, the build of tiny and the three containers.
seconds=1200
run up podman compose up -d
exits up 0
run ps-up podman ps --format '{{.Names}}'
check up-web '^demo-web-1$' "$out/ps-up.out"
check up-db '^demo-db-1$' "$out/ps-up.out"
check up-tiny '^demo-tiny-1$' "$out/ps-up.out"
run volumes-up podman volume ls --format '{{.Name}}'
exits volumes-up 0
check up-volume '^demo_dbdata$' "$out/volumes-up.out"
waits_on demo-db-1 db-healthy 1500 sh -c "podman inspect demo-db-1 --format '{{.State.Health.Status}}' | grep -x healthy"
waits_on demo-web-1 web-healthy 300 sh -c "podman inspect demo-web-1 --format '{{.State.Health.Status}}' | grep -x healthy"

# web reaches db by its name, and the host reaches web at the published
# port.
seconds=120
run web-db podman exec demo-web-1 getent hosts db
check web-db '^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+ +db' "$out/web-db.out"
waits fetch 60 curl -s -m 5 http://127.0.0.1:8081/
check fetch-welcome '<title>Welcome to nginx!</title>' "$out/fetch.out"
run db-select podman exec -e PGPASSWORD=secret demo-db-1 psql -h 127.0.0.1 -U postgres -tAc 'select 1'
check db-select '^1$' "$out/db-select.out"

# ps and logs.
run compose-ps podman compose ps
check compose-ps-web 'demo-web-1' "$out/compose-ps.out"
check compose-ps-db 'demo-db-1' "$out/compose-ps.out"
check compose-ps-tiny 'demo-tiny-1' "$out/compose-ps.out"
run compose-logs-tiny podman compose logs tiny
check compose-logs-tiny 'tiny-up' "$out/compose-logs-tiny.out"
run compose-logs-db podman compose logs db
check compose-logs-db 'database system is ready to accept connections' "$out/compose-logs-db.out"

# down -v: no container and no volume of the project is left.
seconds=600
run down podman compose down -v
exits down 0
run ps-down podman ps -a --format '{{.Names}}'
exits ps-down 0
lacks down-containers '^demo-' "$out/ps-down.out"
run volumes-down podman volume ls --format '{{.Name}}'
exits volumes-down 0
lacks down-volumes '^demo_dbdata$' "$out/volumes-down.out"

# The same commands as docker: up with the images and the build there, and
# down.
seconds=1200
run docker-up docker compose up -d
exits docker-up 0
waits docker-ps 120 sh -c "docker ps --format '{{.Names}}' | grep -x demo-web-1"
seconds=600
run docker-down docker compose down
exits docker-down 0
run ps-end podman ps -a --format '{{.Names}}'
exits ps-end 0
lacks docker-down-containers '^demo-' "$out/ps-end.out"
cd "$HOME"
rm -rf "$HOME/demo"
"#;

fn containers_compose(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, false)?;
    install(vm, COMPOSE_FILE, false)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    first_run(vm, "docker-compose --version", "Docker Compose version v5.8.1")?;
    run_script(vm, "run-compose.sh", "containers-compose", RUN_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compose_file_has_web_depending_on_db_with_a_volume_a_check_and_a_build() {
        let text = compose_file().unwrap();
        assert!(text.starts_with("name: demo\n"));
        for want in [
            "image: docker.io/library/nginx:1.30.8-alpine",
            "image: docker.io/library/postgres:19.0-alpine3.24",
            "\"8081:80\"",
            "depends_on:\n      - db",
            "dbdata:/var/lib/postgresql",
            "healthcheck:",
            "build: ./tiny",
            "volumes:\n  dbdata: {}\n",
        ] {
            assert!(text.contains(want), "{want}");
        }
        assert_eq!(text.matches("healthcheck:").count(), 2);
    }

    #[test]
    fn tiny_builds_from_the_busybox_fixture_and_says_it_is_up() {
        let text = tiny_dockerfile().unwrap();
        assert!(text.starts_with("FROM docker.io/library/busybox:1.38.0\n"));
        assert!(text.contains("echo tiny-up"));
        assert!(SCRIPT.contains("'tiny-up'"));
    }

    #[test]
    fn the_script_waits_for_both_health_checks_and_every_wait_is_bounded() {
        assert!(SCRIPT.contains("waits_on demo-db-1 db-healthy 1500 "));
        assert!(SCRIPT.contains("waits_on demo-web-1 web-healthy 300 "));
        for wait in SCRIPT.lines() {
            let seconds = match wait.split(' ').collect::<Vec<_>>()[..] {
                ["waits", _, seconds, ..] | ["waits_on", _, _, seconds, ..] => seconds,
                _ => continue,
            };
            let seconds: u64 = seconds.parse().unwrap();
            assert!((1..=1500).contains(&seconds), "{wait}");
        }
        const { assert!(RUN_SECONDS < 5400) };
        // The script goes up, down, and up and down again as docker.
        for command in
            ["podman compose up -d", "podman compose down -v", "docker compose up -d", "docker compose down"]
        {
            assert!(SCRIPT.contains(command), "{command}");
        }
    }
}
