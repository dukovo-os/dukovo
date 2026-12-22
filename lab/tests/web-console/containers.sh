#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of web-console/containers: gives Podman what one engine's
# run of containers.mjs works on and takes away. It is run by the account
# whose store it fills, so that wc-containers runs it at the console and root
# runs it for the machine's.
#
#   sh containers.sh own|root
#
# alpine and nginx are pulled, or loaded from the archives beside this script
# (pull-or-load.sh says which). wcshop-db is made anew as the one container of
# the Compose project wcshop. With `root`, nginx is also given to the store of
# the service wc-svc, which the test makes, and which has no way to pull it.
set -eu

here=$(dirname "$0")
podman=/applications/io.podman.podman/bin/podman

sh "$here/pull-or-load.sh" alpine docker.io/library/alpine:3.24.4 > /dev/null
sh "$here/pull-or-load.sh" nginx docker.io/library/nginx:1.30.8-alpine > /dev/null
"$podman" rm --force --ignore wcshop-db > /dev/null
"$podman" create --name wcshop-db --label com.docker.compose.project=wcshop \
	docker.io/library/alpine:3.24.4 sh -c 'trap exit TERM; while :; do sleep 1; done' > /dev/null
if [ "$1" = root ]; then
	sh "$here/pull-or-load.sh" nginx docker.io/library/nginx:1.30.8-alpine \
		--root /system/state/services/wc-svc/storage \
		--runroot /system/live/containers/services/wc-svc/storage \
		--tmpdir /system/live/containers/services/wc-svc/libpod > /dev/null
fi
echo "ready: $1"
