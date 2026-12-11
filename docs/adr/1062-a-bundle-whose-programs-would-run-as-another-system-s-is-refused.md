<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1062. A bundle whose programs would run as another system's is refused

- Status: Accepted
- Date: 2026-12-10

## Context

Since ADR 0610 `exec` runs a program as Dukovo's only when it carries
Dukovo's note or names Dukovo's dynamic linker; every other x86-64
program runs as Linux. Programs built before the note have neither when
they are static, as Dukovo's Rust and C programs are. Such a program
runs as Linux, its first Radix call, the C library's setting of its
thread pointer, is not one, and mlibc stops it with `ud2`: the person
sees *ended with status 132: it was stopped by signal SIGILL*, and a
crash report from inside mlibc's start-up.

That is how the terminal, from a bundle built on 2026-12-02 before the
note, died on a Precision 3660 running main. The bundles of catalog
targets 7, built for 1.0.0-alpha.1, are the same: ripgrep, bat, valkey
and nginx, among others, are static and carry no note.

ADR 0625 already has `bundle check` and `bundle sign` refuse a Dukovo
program in a Linux bundle. Nothing looked at a native bundle's programs
after `ob build`, and nothing at install.

## Decision

- `bundle check`, `bundle sign` and `bundle install` read the headers of
  each program a bundle's manifest names, as `exec` would, with the
  kernel's own reader (`radix-elf`), for either runtime. A native
  bundle's program that would run as Linux is refused, naming it and
  saying it was built for an earlier Dukovo; a Linux bundle's program
  that would run as Dukovo's is refused as before. Scripts and
  WebAssembly modules are not looked at.
- bundled checks at install, on the unpacked and checked folder, so that
  a bundle from any source, a catalog's or a file, is refused before it
  is sealed, with the reason on its sheet.

## Consequences

- A stale or pre-note bundle fails to install with a sentence, not later
  with SIGILL.
- Catalog targets 7 does not install on a system with the note: its
  bundles need a rebuild and a new signing before 1.0.0-alpha.2. Bundles already
  installed before the system update keep failing until the catalog's
  rebuild replaces them.
