<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0901. A Go port may build its C code with cgo

- Status: Accepted
- Date: 2026-11-30

## Context

`x86_64-radix-go`, Go for the catalog's programs in Go (ADR 0600), builds
with cgo off: a program in pure Go links nothing, and Go for Radix calls
the C library through its own trampolines, as it does on OpenBSD
(ADR 0357). Go's own cgo works on Radix, with `x86_64-radix-cc` in its
`-dynamic` mode as the C compiler; ob builds Go's cgo tests that way.

Ollama has C in packages it builds on every system: the glue that loads
MLX at run time and xgrammar's. With cgo off, those packages do not
build, and neither does Ollama.

## Decision

- **`x86_64-radix-go --cgo` builds the program's C code too**: cgo on,
  `CC` and `CXX` the toolchain's `x86_64-radix-cc` and `x86_64-radix-c++`
  in their `-dynamic` mode, as ob builds Go's cgo tests. Without it, cgo
  stays off, so every Go port builds as before.
- **`--cgo` and `--host` together are refused**: `--host` builds for the
  build machine, with its own C compiler, and `--cgo` names Radix's.
- The go-modules port patches `github.com/containerd/console` v1.0.3 and
  `github.com/charmbracelet/bubbletea` v1.3.10 for Radix (their build
  tags, and containerd's pseudo-terminal calls through x/sys/unix), which
  Ollama's command line uses.

## Consequences

- A program built with `--cgo` is dynamic: it needs, as every Go
  program on Radix does, `/system/libraries/ld.so` and `libc.so`, and
  whatever its C links, which ADR 0900's check holds it to.
- A port opts in by name, so a Go program whose C is optional keeps
  building without it.
