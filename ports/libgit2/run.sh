#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Runs libgit2's own tests (/system/tests/libgit2/run in the posix boot
# test, radix-posix(7)): those of its utility library, then the library's
# that need no network. With arguments it runs the library's alone, with
# them: -scheckout runs the suites whose names begin with checkout. The
# tests copy the repositories they work on from /tmp/libgit2/resources,
# where build.sh told them to look. The folder stays when a test fails.
set -eu

rm -rf /tmp/libgit2
mkdir /tmp/libgit2
cd /tmp/libgit2
tar -xf /system/tests/libgit2/resources.tar.gz
export CLAR_TMP=/tmp/libgit2
[ $# -gt 0 ] || /system/tests/libgit2/util_tests -q
/system/tests/libgit2/libgit2_tests -q "$@"
cd /
rm -rf /tmp/libgit2
