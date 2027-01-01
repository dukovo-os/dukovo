<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1155. The Docker API over SSH starts Podman's service on demand, under a lock

- Status: Accepted
- Date: 2026-12-21

## Context

VS Code's Dev Containers extension, `@devcontainers/cli`, `docker -H ssh://`
and `podman --url ssh://` reach a remote machine's containers by running
`docker system dial-stdio` over SSH, which connects the session's input and
output to the Docker API socket. `docker` is Podman on Dukovo, and nothing
starts its API service: only `podman compose` did (ADR 0644), so the first
`dial-stdio` on a machine found no socket. These clients open several
connections at once, and two processes that each find the socket dead would
each remove it and start a service, one of them taking the other's socket.

## Decision

- **`system dial-stdio` makes sure the service answers first,** as
  `podman compose` does: it starts `podman system service` on
  `$XDG_RUNTIME_DIR/podman/podman.sock` when the socket refuses a
  connection (Podman patch `0008-api-service-on-demand.patch`). The service
  ends after two minutes with no request.
- **Root's service is one administrator's.** Under `elevate` the socket is
  `/system/live/podman/podman-NAME.sock`, NAME the administrator, since the
  service names who asked in the containers it makes and Hull holds their
  folders to that person's (ADR 1156).
- **One lock.** The check holds `flock` on
  `$XDG_RUNTIME_DIR/podman/service.lock`
  (`/system/live/podman/service.lock` for root) from before it tries the
  socket until the new service answers, so that parallel callers start one
  service and none removes another's socket.
- **Podman allowed first.** A person who has not allowed Podman to run with
  their access gets that message on standard error, as from every other way
  to Podman (ADR 1156), since an SSH session cannot ask the question.
- **Nothing else listens.** No daemon runs at boot, and no socket is at
  `/var/run/docker.sock`; the API is reached over the machine's sshd, as
  the person who signed in.

## Consequences

- `docker.host = ssh://alice@duke-nas` in VS Code works with no setting on
  Dukovo.
- `@devcontainers/cli` does not run on Dukovo itself: Node.js runs in a Linux
  view (ADR 0627), which holds no Podman.
- The API acts as the person: its containers are theirs, in their store.
- What needs Docker-in-Docker or privileged features does not work.
