<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0644. The docker command is Podman's, and Compose runs against Podman's API service, which starts when it is needed

- Status: Accepted
- Date: 2026-12-05

## Context

Most scripts and guides for containers type `docker`, and many describe an
application as a compose file. Dukovo does not plan Docker itself, which is
a daemon that runs as root. Podman takes Docker's commands and, with its
API service, Docker's API, so the work is to give people both names and a
program that reads compose files.

`podman compose` runs an external provider, a program that reads the file,
with `DOCKER_HOST` at Podman's socket, and by default that provider is
`docker-compose`. Docker Compose (Apache-2.0, in Go) talks to the Docker
API, which `podman system service` answers on a socket. On a Linux system
systemd's socket unit starts that service when something connects to the
socket; Dukovo has no such activation for a person's programs, so nothing
would be listening.

A bundle may hold no symbolic link, so `docker` cannot be a link to
`podman`.

## Decision

- **`docker` is a command of the Podman bundle** by the recipe's `aliases`
  (ADR 0492), as `python` is `python3`'s: the bundle's manifest lists it as
  a command of the same program, which is run with the name it was called
  by. Podman behaves as itself whatever its name. `docker run`, `ps`,
  `build`, `compose` and the rest are Podman's.
- **Compose is a bundle of its own.** `com.docker.compose` has the command
  `docker-compose`, built from Docker Compose v5.8.1 at the commit its tag
  names, with Go for Radix and no cgo (ADR 0600). Its patch is the build
  constraints of the folder of its locks and of the cache of remote compose
  files, which take `radix`; its other changes are in the Go modules of
  `ports/go-modules`. The bundle runs with the access of whoever runs it.
  The Podman bundle's `containers.conf` names `docker-compose` as the
  compose provider, and Podman finds it on the person's `PATH`.
- **`podman compose` and `docker compose` make sure the API service
  answers.** Before it runs the provider, the command connects to Podman's
  socket, which is `/system/live/podman/podman.sock` for root and
  `$XDG_RUNTIME_DIR/podman/podman.sock` for a person. If the connection is
  refused, it removes the socket file a killed service left, makes the
  folder, and starts `podman system service --time 120` on that address as
  a child of no one: a process group of its own, standard input from
  `/devices/null` and its output in `service.log` beside the socket. It
  waits up to 10 seconds for the socket, asking every 50 milliseconds. The
  service ends after 120 seconds without a request, so the next `compose`
  after a short pause finds it still serving. A service that already
  serves is used as it is, and so is a `DOCKER_HOST` the person set or a
  remote connection of Podman's. `docker-compose` run alone uses the
  `DOCKER_HOST` it finds and fails if nothing answers there.
- **Builds go through Podman.** `podman compose` sets `DOCKER_BUILDKIT=0`
  as Podman does on every system, so a `build:` section goes to the API's
  build endpoint, which Buildah serves (ADR 0641): its steps run on Hull.
- **Compose's own behavior is not changed.** Its files, its network of each
  project, its volumes and its health checks are Compose's and Podman's;
  the project's network is a Podman network (ADR 0643), and the name of
  each service resolves on it.
- **`docker compose watch` does not work.** Compose watches files with
  fsnotify, which has no backend on Radix (ADR 0600).

## Consequences

- A person types `docker run`, `docker ps` or `docker compose up -d` and
  gets Podman's work, as their own user, with no daemon and no root. The
  Docker CLI and the Docker daemon are not in the system.
- The API service is the person's, and its socket is in their runtime
  folder, which no other person reaches. A program that speaks the Docker
  API (an editor, a build tool) finds it with `DOCKER_HOST` set to that
  socket after `podman system service` has been started by hand or by a
  `compose`; nothing starts it for them.
- The boot case `containers-compose` runs a web server that depends on a
  database with a health check and a named volume, and a service built from
  a Containerfile, with `podman compose up -d`, and then `docker compose
  up -d` once. It checks that the web container finds `db` by name, that
  the published port answers, and that `down -v` leaves no container and no
  volume.
- `docker system dial-stdio`, through which programs on another machine
  reach the Docker API over SSH, starts the API service too (ADR 1155).
- **Not yet:** `compose watch`.
