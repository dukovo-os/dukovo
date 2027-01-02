#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# check-port-stamps.sh STAMPS: whether every port that the file lists, as
# `./ob ports stamps` printed it before the build, is built to its stamp.
#
# The ports' cache is saved under those stamps, so the stamps the build wrote
# must be those. They differ if something a port's build makes went into a
# stamp, which would name every cache wrongly from then on, and one is missing
# if the port was built by no job.
set -eu

status=0
while read -r port stamp; do
	built=$(cat "out/ports/$port.stamp" 2>/dev/null || echo none)
	if [ "$built" != "$stamp" ]; then
		echo "::error::Port $port was built to stamp $built, but ./ob ports stamps gave $stamp"
		status=1
	fi
done <"$1"
exit "$status"
