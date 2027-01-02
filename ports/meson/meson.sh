#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# meson: the bundle's Meson, beside this script's folder wherever the
# bundle is, on the Python that PATH finds.
if ! command -v python3 >/dev/null 2>&1; then
	echo "meson: needs Python: run bundle install org.python.python" >&2
	exit 127
fi
exec python3 "${0%/*}/../lib/meson/meson.py" "$@"
