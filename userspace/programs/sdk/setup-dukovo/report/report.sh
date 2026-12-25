#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# `report.sh gather` copies what people may want of a job into a folder and
# says where each is. `report.sh say` writes the report on the page of the
# run, once what was gathered has an address. `dukovo report` makes both.
set -euo pipefail

if ! command -v dukovo >/dev/null; then
    echo "::notice title=setup-dukovo::there is no report, since dukovo was not set up"
    exit
fi
cd "$APP"

# A pull request's files say which it is, and jobs on other systems have
# names of their own.
mark=()
word=${PULL:+pr$PULL}
if [ "$RUNNER_OS" != Linux ]; then word=${word:+$word-}$(echo "$RUNNER_OS" | tr '[:upper:]' '[:lower:]'); fi
if [ -n "$word" ]; then mark=(--mark "$word"); fi

case "$1" in
gather)
    dukovo report --gather "$RUNNER_TEMP/dukovo-gathered" ${mark[@]+"${mark[@]}"} >>"$GITHUB_OUTPUT"
    ;;
say)
    places=(--than "on $BRANCH")
    if [ -n "$PACKAGE" ]; then places+=(--package-at "$PACKAGE"); fi
    if [ -n "$PICTURES" ]; then places+=(--pictures-at "$PICTURES"); fi
    dukovo report "${places[@]}" ${mark[@]+"${mark[@]}"} >>"$GITHUB_STEP_SUMMARY"
    ;;
esac
