#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# What the containers' round of web-console/ansible works on, made in the
# store of the account that runs this: the lab account's, and root's for the
# machine's.
#
#   sh ansible-containers.sh own|root
#
# alpine is pulled or loaded (pull-or-load.sh says which). wc-ansible runs,
# with a health check; wc-net is a network with no container; wcshop-db is
# a stopped container of the Compose project wcshop.
set -eu

podman=/applications/io.podman.podman/bin/podman

sh "$(dirname "$0")/podman-images/pull-or-load.sh" alpine docker.io/library/alpine:3.24.4 > /dev/null
"$podman" rm --force --ignore wc-ansible wcshop-db > /dev/null
"$podman" network rm --force wc-net > /dev/null 2>&1 || :
"$podman" network create wc-net > /dev/null
"$podman" run --detach --name wc-ansible --health-cmd true --health-interval 30s \
	docker.io/library/alpine:3.24.4 sh -c 'trap exit TERM; while :; do sleep 1; done' > /dev/null
"$podman" create --name wcshop-db --label com.docker.compose.project=wcshop \
	docker.io/library/alpine:3.24.4 sh -c 'trap exit TERM; while :; do sleep 1; done' > /dev/null
echo "ready: $1"
