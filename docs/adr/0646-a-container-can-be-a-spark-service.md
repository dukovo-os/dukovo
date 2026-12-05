<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0646. A container can be a Spark service

- Status: Accepted
- Date: 2026-12-05

## Context

A container that serves a website or a database is meant to run for as long
as the machine does. On a Linux server a person makes it a systemd unit,
or a Quadlet file that Podman turns into one. Dukovo's services are
Spark's (ADR 0101): a file that says what to run, what it may reach and
when it is ready, which the `service` command checks, starts, stops and
shows, and which starts at boot with no one signed in. A service runs in a
view of what its file declares (ADR 0217), and a container service
should have no more than any other: the same permission names, the same
`service` commands, the same firewall rule for the ports it listens on (ADR
0334).

A service's view has none of what Podman needs. Podman's program is in a
bundle's folder, its settings are beside it, it runs Hull, hull-monitor and
linuxd, which are in `/system/commands`, it needs `/devices/fuse` for a
container's `/proc`, and it makes a resource domain for each container
below the service's own (ADR 0630). Podman's own `podman` command asks
`bundled` and the person first, which a service has neither of.

## Decision

- **`service.toml` version 3 has a `[container]` table**
  (service.toml(5)): `image`, and optionally `command`, `publish`
  (`HOST:CONTAINER`, with `/udp` for UDP, and an address before the host's
  port),
  `volumes` (`SOURCE:DESTINATION` with `:ro`), `environment` (the
  container's, not Podman's), `network` (`default`, `none`, or a network
  made by `podman network create`) and `pull` (`missing`, `always` or
  `never`). A file with it leaves out `program` and `arguments`: "a container
  service runs Podman: leave `program` out".
- **The file is checked against its permissions, in one place** (the
  manifest crate's `service::container`, which `service check` and Spark
  both read, so that a file that reads there starts):
  - `image` is a reference in full, a registry, a path and a tag, which a
    digest may pin; a short name is refused, since its resolution can ask a
    question and Spark cannot answer one (ADR 0645).
  - each `publish` host port is a port `network.listen` names, and a
    `network` of `none` publishes nothing;
  - each `volumes` source is in `files.read` (with `:ro`) or
    `files.read-write`, or is the name of a volume that lives in the
    service's storage;
  - Podman's own network modes (`host`, `bridge`, `pasta` and the rest) are
    not a `network`.
  Each refusal names the key, the value and what to add or change, in the
  style of the file's other errors. The container's connections out and the
  pull need `network.outbound`, which the check does not ask for.
- **Spark runs the Podman bundle's program, not the command.** The program
  is `/applications/io.podman.podman/bin/podman`, which the view holds
  read-only, in the foreground, with the arguments one function builds and
  `service status` shows as the service's `Runs` line:

  ```
  podman --root STATE/storage --runroot LIVE/storage --tmpdir LIVE/libpod
    run --name service-NAME --replace --rm --pull=PULL --sdnotify=ignore
    --log-driver=passthrough --stop-timeout=SECONDS
    [-p PORT]... [-v MOUNT]... [-e VARIABLE=value]...
    [--network NETWORK] IMAGE [COMMAND...]
  ```

  `STATE` is `/system/state/services/NAME` and `LIVE` the live folder
  (`/system/live/NAME`, or `/system/live/services/ACCOUNT` with an
  `account`). The container is `service-NAME`, so `podman ps` shows which
  service it is, and its output is the service's log. A machine without the
  bundle installed for everyone fails the service once, with "install Podman
  for everyone (bundle install io.podman.podman --for-everyone)".
- **The view adds what Podman and Hull need and nothing else**:
  the Podman bundle's folder read-only; `/devices/fuse` and
  `/devices/pts`, which linuxd and Hull attach; the service's state and
  live folders read-write, which Spark makes first, with a `tmp` folder
  for the large files Podman writes while it pulls (`TMPDIR`). A service
  without an account holds three places that all of root's containers
  share, read-write: Hull's state for root, the run folder of root's
  networks, where the database of addresses keeps two containers from being
  given one, and the folder of Podman's lock. `/system/commands` and
  `/system/settings` are in every service's view already.
- **Its domain may make domains.** A container service has the write right
  on its `SLOT_DOMAIN`, as a person's session has, so that Hull makes each
  container's domain below the service's and the container counts against
  the service's limits and ends with it. It is given no network capability
  its file does not name: Podman publishes the container's ports with the
  rights of `network.listen`, so that other machines reach a published port
  as the firewall's rule for listening programs lets them reach any
  service's (ADR 0334). The kernel takes the ports a container's space may
  receive on from the first range of the capabilities, and the container's
  published ports are in that range.
- **An account runs Podman rootless.** With an `account`, Spark sets `HOME`
  to the state folder, where Podman makes the `.config` it must own, and
  `XDG_RUNTIME_DIR` to the live folder; without one, Podman acts as root, as
  any service without an account does.
- **A stop gives the container its time and Podman ten seconds.** `service
  stop` sends `stop.signal` to Podman, which passes it to the container and
  gives it `stop.timeout` (`--stop-timeout` is the same number), and Spark
  waits `stop.timeout` and 10 seconds more before it ends the service's
  domain, for Podman to take the container off its network and remove
  it: ending the domain sooner leaves the container's address taken until
  the next start replaces it.

## Consequences

- A person who writes the twenty lines of a service file has a website in a
  container that starts at boot, restarts when it fails, shows in `service
  status` with its limits and health check and logs where every service
  does, with no one signed in.
- A container service cannot publish a port below `network.listen`, mount
  a place its file does not hold, or pull with no `network.outbound`: the
  refusal is `service check`'s, before the first start.
- Podman's database keeps the folders of the first run and refuses a later
  one that names others, so an image for a service without an account is
  loaded as root with the options of its `Runs` line before `load`
  (spark(8)).
- The kernel takes a published port's rights from the first listening
  range only, so a container whose port is in a later range does not start;
  the file's ranges are to be made one.
- Spark's startup archive (ADR 0427) grows by the argument builder and the
  checks, which `service` shares.
- The boot case `containers-service` loads an nginx image into a service's
  own storage, checks the file and its refusal of a published port that
  `network.listen` does not name, starts the service, reaches it on its port
  from the machine and through the card, finds its output in the service's
  log, and reaches it again after a reboot with no one signed in.
- **Not yet:** Quadlet's own files are not read; the service format is
  Dukovo's, and Podman's `kube` and pod commands are not a service.
