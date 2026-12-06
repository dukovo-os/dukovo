docker-compose(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

docker-compose - run the services of a compose file

# SYNOPSIS

*docker-compose* [*-f* _file_] [*-p* _project_] _command_ [_options_]

*podman compose* [_options_] _command_

# DESCRIPTION

*docker-compose* reads a compose file (_compose.yaml_) that names the
services of an application, with their images, networks and volumes, and
brings them up, takes them down, builds their images and shows their
logs and state. It does this through the Docker API, which on Dukovo is
Podman's API service (*podman*(1)), which runs the containers on Hull.

Run it as *podman compose*, which starts the API service if none answers
on Podman's socket (_/system/live/podman/podman.sock_ for root, else
_$XDG_RUNTIME_DIR/podman/podman.sock_), sets *DOCKER_HOST* to it, and
then runs *docker-compose*. Run alone, *docker-compose* uses the
*DOCKER_HOST* it finds, and fails if it names nothing that answers.

It comes in the bundle *com.docker.compose* of the Dukovo catalog, and
runs with the access of whoever runs it.

# COMMANDS

*up*, *down*, *start*, *stop*, *restart*, *ps*, *logs*, *build*, *pull*,
*exec*, *run*, *config*
	The commands most used. *docker-compose --help* lists them all, and
	*docker-compose* _command_ *--help* the options of one.

# ENVIRONMENT

*DOCKER_HOST*
	The API to talk to, as _unix:///path_ of a socket.

*COMPOSE_FILE*, *COMPOSE_PROJECT_NAME*
	The compose files and the project name, in place of *-f* and *-p*.

# LIMITS ON DUKOVO

*docker-compose watch* does not work: Compose watches files with fsnotify,
which has no backend for Radix.
Building images (*build:* in a compose file) is done by Podman's builder
(*podman-build*(1)), whose steps (*RUN*) run in containers of Hull's, on the
person's default network.

# SEE ALSO

*podman*(1), *podman-system-service*(1)

Compose's own documentation is at https://docs.docker.com/compose/.
