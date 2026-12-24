#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Brings `dukovo` to the runner of a job, and QEMU for its test machine.
#
# Takes APP, MACHINE and PROGRAM, inputs of action.yml. The file
# `programs` beside this one has the SHA-256 of the `dukovo` for each system,
# so that a job runs the very program this release of the Action was tested
# with, whatever a download server or a cache holds. The SDK comes through
# `dukovo`, which checks it against its signed index.
set -euo pipefail

releases=https://github.com/dukovo-os/sdk/releases/download

fail() {
    echo "::error title=setup-dukovo::$1"
    exit 1
}

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
case "$RUNNER_OS" in
Linux) os=linux ;;
macOS) os=macos ;;
Windows) os=windows ;;
*) fail "there is no dukovo for $RUNNER_OS" ;;
esac
case "$RUNNER_ARCH" in
X64) system=$os-x86_64 ;;
ARM64) system=$os-aarch64 ;;
*) fail "there is no dukovo for $RUNNER_ARCH" ;;
esac
suffix=
if [ "$os" = windows ]; then suffix=.exe; fi

# A path as this shell writes it, and as every other program does.
temp=$RUNNER_TEMP
native() { printf '%s\n' "$1"; }
if [ "$os" = windows ]; then
    temp=$(cygpath -u "$RUNNER_TEMP")
    native() { cygpath -w "$1"; }
fi

bin=$temp/dukovo-bin
mkdir -p "$bin"
if [ -n "$PROGRAM" ]; then
    cp "$PROGRAM" "$bin/dukovo$suffix"
else
    line=$(grep -E "^[^#]\S* $system [0-9a-f]{64}\$" "$here/programs") ||
        fail "this release of setup-dukovo has no dukovo for $system"
    read -r version _ hash <<<"$line"
    curl --proto '=https' --fail --silent --show-error --location --retry 5 --retry-all-errors \
        --output "$bin/dukovo$suffix" \
        "$releases/dukovo-$version/$hash.dukovo-$system$suffix"
    if [ "$os" = macos ]; then
        found=$(shasum -a 256 "$bin/dukovo")
    else
        found=$(sha256sum "$bin/dukovo$suffix")
    fi
    # GNU's writes a backslash before the hash of a file with one in its name.
    found=${found#\\}
    if [ "${found%% *}" != "$hash" ]; then
        rm "$bin/dukovo$suffix"
        fail "the dukovo that was downloaded is not the one this release of setup-dukovo names"
    fi
fi
chmod +x "$bin/dukovo$suffix"
native "$bin" >>"$GITHUB_PATH"
"$bin/dukovo$suffix" --version

home=$(native "$temp/dukovo")
{
    echo "DUKOVO_HOME=$home"
    echo "DUKOVO_REPORT=$(native "$temp/dukovo-report")"
} >>"$GITHUB_ENV"

[ -f "$APP/bundle.toml" ] ||
    fail "there is no bundle.toml in $APP: check the repository out first, or say \`folder:\`"
sdk=$(sed -n 's/^[[:space:]]*sdk[[:space:]]*=[[:space:]]*"\([0-9A-Za-z.-]*\)".*/\1/p' "$APP/bundle.toml")
{
    echo "home=$home"
    echo "sdk=${sdk%%$'\n'*}"
    echo "month=$(date -u +%Y-%m)"
    echo "week=$(date -u +%G-%V)"
} >>"$GITHUB_OUTPUT"

case "$MACHINE" in
false) exit ;;
auto) grep -rqsE --include='*.rs' '(^|[^A-Za-z_])test\([^)]*machine' "$APP" || exit 0 ;;
true) ;;
*) fail "machine: is auto, true or false, not $MACHINE" ;;
esac
if [ "$os" != linux ]; then
    [ "$MACHINE" = auto ] || fail "a test machine needs a Linux runner"
    echo "::notice title=setup-dukovo::the tests that want a Dukovo run on a Linux runner only"
    exit
fi

if [ -e /dev/kvm ] && ! { [ -r /dev/kvm ] && [ -w /dev/kvm ]; }; then
    echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' |
        sudo tee /etc/udev/rules.d/99-kvm-for-dukovo.rules >/dev/null
    sudo udevadm control --reload-rules
    sudo udevadm trigger --name-match=kvm --settle
fi
if command -v qemu-system-x86_64 >/dev/null && [ -d /usr/share/OVMF ]; then exit; fi
command -v apt-get >/dev/null || fail "QEMU 8 or later and OVMF have to be on this runner"

apt=(sudo DEBIAN_FRONTEND=noninteractive apt-get -qq -o Acquire::Retries=3
    -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30)
packages=(qemu-system-x86 qemu-utils ovmf)
# Of the runner's other package sources one may refuse, which is no matter
# as long as Ubuntu's own has these. Both steps get so many seconds.
download() {
    timeout "$1" "${apt[@]}" update || true
    timeout "$1" "${apt[@]}" install -y --no-install-recommends --download-only "${packages[@]}"
}
# The mirror near the runner is now and then too slow to wait for, and apt
# leaves a mirror only when it fails.
if ! download 120; then
    echo "::notice title=setup-dukovo::the runner's Ubuntu mirror did not answer in time, trying Ubuntu's own"
    sudo find /etc/apt -type f \( -name '*.list' -o -name '*.sources' -o -name '*mirrors*' \) \
        -exec sed -i -E 's#https?://[a-z0-9.-]+\.archive\.ubuntu\.com#http://archive.ubuntu.com#g' {} +
    download 900 || fail "QEMU could not be downloaded: run the job again"
fi
"${apt[@]}" install -y --no-install-recommends "${packages[@]}" >/dev/null
