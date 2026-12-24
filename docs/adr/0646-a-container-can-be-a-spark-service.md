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
  made by `podman network create`), `pull` (`missing`, `always` or
  `never`) and `asker`, the person who asked for it. A file with it leaves out `program` and `arguments`: "a container
  service runs Podman: leave `program` out".
- **The file is checked against its permissions, in one place** (the
  manifest crate's `service::container`, which `service check` and Spark
  both read, so that a file that reads there starts):
  - `image` is a reference in full, a registry, a path and a tag or a
    digest (`@sha256:`), or both; a short name is refused, since its
    resolution can ask a question and Spark cannot answer one (ADR 0645),
    and so is a reference with neither, whose tag Podman would take to be
    `latest`, and one whose registry is the name of a transport
    (`docker-archive:1/x`), which Podman reads as a transport and a path;
  - each `publish` host port is a port `network.listen` names, in any of
    its ranges, and a `network` of `none` publishes nothing;
  - each `volumes` source is exactly one of the places `files.read` (with
    `:ro`), `files.read-write`, `files.mount` or `files.shared` names, or
    is the name of a volume that lives in the service's storage. A source
    below a place is refused: Hull follows links in a bind source, so a
    folder below a place could be replaced with a link to anything the
    view holds, and the file names the folder itself instead. Spark opens
    each source for the view with no link followed at any part, and holds it
    to the person that `asker` names, if the file has one (ADR 1152);
  - `runs-with-your-access` is refused, since it skips the check of each
    volume's source and Hull would open the container's mounts with
    Spark's bypass right, and so is `secrets`, whose folder cannot be a
    volume's source, so that a credential would end up in `-e` on Podman's
    command line and in the `Runs` line of `service status`;
  - a place `files` names is not within a place the container's view holds,
    and does not hold one (the same place is held once, changeable if
    either asks to change it), as the view would hold two places in one;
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

  `STATE` is `/system/state/services/NAME`, in a folder that Spark keeps
  root's with mode 0755 at each start, so that a service with an account
  reaches its own folder in it even after root's Podman made it with its
  0700 (loading an image into a service's storage before its first start
  does), and `LIVE` the service's live
  folder, one of its own so that two container services share no run root
  or temporary folder: `/system/live/containers/services/NAME`, or
  `/system/live/services/ACCOUNT/containers/NAME` with an `account`. The
  container is `service-NAME`, which `podman ps` shows when it is given the
  service's options (`podman --root STATE/storage --runroot LIVE/storage
  --tmpdir LIVE/libpod ps`), since the container lives in the service's own
  storage, and its output is the service's log. A machine without the
  bundle installed for everyone fails the service once, with "install Podman
  for everyone (bundle install io.podman.podman --for-everyone)".
- **The view adds what Podman and Hull need and nothing else**:
  the Podman bundle's folder read-only; `/devices/fuse`, which linuxd
  serves a container's `/proc` through; the service's state folder and
  live folder read-write, which Spark makes first (a folder only when it is
  not there, and the account's if it has one), with a `tmp` folder in the
  state folder for the large files Podman writes while it pulls (`TMPDIR`).
  A container service has no terminal: its view holds neither
  `/devices/pts` nor `/devices/ptmx`, and Hull mounts an empty folder at a
  container's `/dev/pts`. A service without an account holds two places
  that all of root's containers share, read-write: the run folder of root's
  networks, where the database of addresses keeps two containers from being
  given one, and the folder of Podman's lock. Hull keeps root's state in
  `/system/state/hull`, the folder of every root container on the machine,
  with the sockets of their keepers, which accept `exec`; a service without
  an account holds its own folder there instead, `LIVE/hull`, which Spark
  attaches at `/system/state/hull`, so that Hull keeps the service's
  containers in it and Podman's cleanup, which passes Hull no `--root`,
  finds them. With an account, the account's live folder
  (`/system/live/services/ACCOUNT`), which holds the service's own, is the
  place, and `XDG_RUNTIME_DIR` is that folder: Podman keeps a person's
  network address database there, shared by all of the account's Podmans.
  `/system/commands` and `/system/settings` are in every service's view
  already. The folders the view makes for its places, as `/applications`
  for the bundle's, are the view's own, which no view may attach whole:
  Hull gives linuxd's root and a container's binds such a folder entry by
  entry.
- **Its domain may make domains.** A container service has the write right
  on its `SLOT_DOMAIN`, as a person's session has, so that Hull makes each
  container's domain below the service's and the container counts against
  the service's limits and ends with it. It is given no network capability
  its file does not name: Podman publishes the container's ports with the
  rights of `network.listen`, so that other machines reach a published port
  as the firewall's rule for listening programs lets them reach any
  service's (ADR 0334). The kernel takes the rights of a published port
  from every range the capabilities give (`held_authority`), so a
  published port may be in any range `network.listen` names.
- **An account runs Podman rootless.** With an `account`, Spark sets `HOME`
  to the state folder, where Podman makes the `.config` it must own, and
  `XDG_RUNTIME_DIR` to the account's live folder; without one, Podman acts
  as root, as any service without an account does.
- **A stop gives the container its time and Podman ten seconds.** `service
  stop` sends `stop.signal` to Podman, which passes it to the container, and
  Spark waits `stop.timeout` and 10 seconds more before it ends the
  service's domain. Foreground `podman run` enforces no timeout:
  `--stop-timeout` (the same number as `stop.timeout`) applies to `podman
  stop`, which Spark does not run. The margin helps a container that ends
  within `stop.timeout`: Podman then takes it off its network and removes
  it, each a program of its own, and ending the domain sooner would leave
  the container's address taken in the networks' database. A container that
  ignores its signal is ended with the service's domain at `stop.timeout`
  plus the margin, and the next start's `--replace` removes what remained;
  its address stays taken until then (a bounded stop is in
  `docs/deferred.md`). The boot case prints the seconds `service stop` took
  for nginx, from which the margin is set.

## Consequences

- A person who writes the twenty lines of a service file has a website in a
  container that starts at boot, restarts when it fails, shows in `service
  status` with its limits and health check and logs where every service
  does, with no one signed in.
- A container service cannot publish a port below `network.listen`, mount
  a folder its file does not name itself, run with its person's access,
  name secrets or hold a place within another, or pull with no
  `network.outbound`: the refusal is `service check`'s, before the first
  start.
- Two container services never share a run root or a temporary folder, and
  no service's name is another program's folder; a root service's
  containers are in a folder of its own, not the one of every root
  container.
- Podman's database keeps the folders of the first run and refuses a later
  one that names others, so an image for a service without an account is
  loaded as root with the options of its `Runs` line before `load`
  (spark(8)).
- Spark's startup archive (ADR 0427) grows by the argument builder and the
  checks, which `service` shares.
- The boot case `containers-service` starts the service before Podman is
  installed and finds the words that say to install it, loads an nginx
  image into a service's own storage, checks the file and its refusal of a
  published port that `network.listen` does not name, starts the service,
  reaches it on its port from the machine and through the card, finds its
  output in the service's log and Hull's folder for it, stops it and
  prints the seconds that took, runs a second service as an account, whose
  folders are the account's, and reaches the first again after a reboot
  with no one signed in.
- **Not yet:** Quadlet's own files are not read; the service format is
  Dukovo's, and Podman's `kube` and pod commands are not a service.
