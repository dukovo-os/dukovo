<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1152. `service add` writes a container service's file, and `service remove` removes only a file it wrote

- Status: Accepted
- Date: 2026-12-21

## Context

A container that runs for as long as the machine does is a Spark service
whose file has a `[container]` table (ADR 0646). Until now a person wrote
that file by hand: `service new` and `edit` make and change files, and
nothing wrote a `[container]` one. The file names the container's ports
and folders twice, once in `[container]` and once as permissions
(`network.listen`, `files.read` and `files.read-write`), and `service check`
refuses a file whose two halves do not agree. A request from the web
console or a script has one description of the container, the one
`containers run` takes (ADR 1156), and should not repeat it in another
form.

## Decision

- **`service add NAME --container --spec JSON [--no-outbound] [--dry-run]
  [--json]`** writes a `service.toml` version 3 file from a spec of the
  shape `containers run` takes, without secrets. `restart`, `health` and
  `network = "host"` are refused with the reason: Spark restarts a service
  itself, and `service check` refuses host networking for one.
- **Permissions are derived.** Each published port goes into
  `network.listen`, each folder source, checked as `containers` checks one,
  into `files.read` or `files.read-write`, and a named volume adds nothing.
  `network.outbound = true` is set unless `--no-outbound` is given, since a
  first start pulls the image.
- **Written as `service new` writes.** The file is checked with `service
  check`'s code and created in `/system/settings/spark/services` with
  `create_new`, mode 0644, so it never takes the place of a file that is
  there. A first line `# made by service add` marks it. Environment values
  in it are readable by anyone who reads service files, which `service add`
  says when it is given any.
- **`--dry-run --json`** prints the file and the permissions in words and
  writes nothing.
- **`service remove NAME [--forget] [--json]`** removes only a version 3
  file with a `[container]` table that has the mark, so it cannot remove a
  file a person wrote. It stops the service, removes the file and its
  override in `settings.d`, forgets Spark's last good copy and asks Spark
  to reload, as removing a bundle does (ADR 0591). The service's state
  folder, which holds its Podman store, stays unless `--forget` is given.
  `--forget` removes that folder before the file, so that a removal that
  fails halfway can be asked for again, and removes what an earlier removal
  left when no service has the name.
- **A container service's store can be read.** `hull image flaws` gains
  `--service NAME`, which takes the store from the service's file.

## Consequences

- A person can make a container service from one description and see the
  permissions before the file exists.
- A file made by `service add` is an ordinary service file afterwards:
  `service edit` changes it, and `service remove` still removes it while
  the mark line stays.
- A container service takes no secrets: `[container]` has no key for them
  (`docs/deferred.md`).
