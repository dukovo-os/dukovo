#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Prints a checksum of the LLVM source in the folder $1, of parts that the
# port's patches leave alone and that nearly every fix of LLVM's code
# generator touches. ports/rust compares it with that of the LLVM its own
# source comes with.
set -eu

cd "$1/llvm/lib"
find CodeGen IR MC Transforms -type f | LC_ALL=C sort | xargs -d '\n' sha256sum |
	sha256sum | cut -d ' ' -f 1
