#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Runs libuv's own tests (/system/tests/libuv/run in the posix boot test,
# radix-posix(7)): all of them, or the one its argument names. They make
# their files in the folder they run in and read test/fixtures there, so
# they run in a folder of their own under /tmp. They run as root, which
# they refuse unless UV_RUN_AS_ROOT is set. A test is given five seconds
# unless UV_TEST_TIMEOUT_MULTIPLIER gives more, and those of a name that
# does not exist take ten in the boot test's machine, which has no network
# to ask.
set -eu

rm -rf /tmp/libuv
mkdir /tmp/libuv
ln -s /system/tests/libuv/test /tmp/libuv/test
cd /tmp/libuv
export UV_RUN_AS_ROOT=1 UV_TEST_TIMEOUT_MULTIPLIER=3
exec /system/tests/libuv/uv_run_tests_a "$@"
