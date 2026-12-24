<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0914. A Rust program may build a shared library for Radix, and maturin builds Python packages in Rust

- Status: Accepted
- Date: 2026-12-06

## Context

A Python package in Rust (pydantic-core, and others that Open WebUI
needs) is a shared library that Python loads: a `cdylib` that links the
shared C library, as the packages in C do (ADR 0911). Rust's target for
Radix, `x86_64-unknown-radix` (ADR 0070), said `"dynamic-linking":
false`, so rustc refused to make one: "the target does not support these
crate types". Programs in Rust on Radix are static (ADR 0005), and stay
so.

Two more things stand between a Rust package and a wheel (ADR 0913):

- Packages in Rust name their build tool, maturin, in their
  `pyproject.toml`. maturin reads the target's triple with the
  target-lexicon crate, which does not know the operating system `radix`
  and stops with "Unknown target triple"; it then picks the wheel's
  platform tag by operating system, and has none for Radix.
- PyO3, the crate a package in Rust is written with, reads the same
  triple (pyo3-build-config), and must not link `libpython` for an
  extension module, as on Linux, where a module takes Python's symbols
  from the program that loads it.

## Decision

- **The target says `"dynamic-linking": true`.** Nothing else in it
  changes: programs are still static (`crt-static-default`). A `cdylib`
  builds with `-C target-feature=-crt-static`, which the target honors
  (`crt-static-respected`): rustc then links it with `x86_64-radix-cc
  -shared`, against `libc.so`. Without that flag rustc still says that
  the target does not support a `cdylib`, as a static C library cannot be
  in one.
- **Programs come out as they did.** The programs of the image were
  built before and after the change, as `ob` builds them (with its
  rustc wrapper, ADR 0535), against a standard library built for each
  form of the target: std-test and nukesh are byte for byte the same.
  Cargo's own crate identities differ with the target's description, as
  rustc's name for the target carries a hash of it, but the identities
  `ob` gives rustc do not depend on it. The boot tests prove the
  programs as they always do. A change to the target's description now
  builds the rust-std port again (it is part of the port's stamp), and
  with it every program in Rust, once.
- **Cargo for Radix takes `--target`.** Given `--target
  x86_64-unknown-radix` (or `--target=`), as maturin gives it, the
  wrapper builds for that target only, with no second `--target`. The
  target goes by its name, with `-Zunstable-options` among its rustflags:
  rustc finds a description by name in `RUST_TARGET_PATH`, which the
  wrapper sets, or in the toolchain's own folder, as an SDK's toolchain
  holds it (ADR 1241). The standard library is built by the name too, so
  a compiler with another description of the target, such as the SDK's,
  which names `rust-lld` as the linker, can use it. `cargo metadata
  --filter-platform` takes the name. The caller's own
  `CARGO_ENCODED_RUSTFLAGS` follow the wrapper's flags, which is how
  maturin gives `-C target-feature=-crt-static`.
- **target-lexicon 0.13.5 joins ports/rust-crates** (ADR 0080), with one
  patch: `OperatingSystem::Radix`, parsed from and shown as `radix`, ELF,
  with the System V calling convention of the other Unix systems (and so
  LP64). It is one version of the 0.13 line: the wheel builder moves a
  package's `Cargo.lock` to 0.13.5. The crate has no list of families,
  so Radix's being Unix needs nothing else.
- **pyo3-build-config 0.28.3, 0.29.3 and 0.30.1 need no patch.** Each
  decides by the triple: `is_linking_libpython_for_target` lists Windows,
  AIX, Android, Cygwin and iOS, and links `libpython` for any other
  target only when the crate is not an extension module, so Radix links
  none, as Linux; `cross_compiling_from_to` takes any triple that differs
  from the host's as cross compiling, and then reads the interpreter's
  `_sysconfigdata_*.py` from `PYO3_CROSS_LIB_DIR`, whichever file there
  names the target's architecture. A module of each version builds for
  `x86_64-unknown-radix` with the patched target-lexicon, and the wheel
  maturin makes of it is tagged `cp315-cp315-dukovo_1_0_x86_64` and
  needs `libc.so` alone. maturin prefers a `build-details.json` in that
  folder, which the python port's 3.15 now writes with the module suffix
  of Dukovo's Python (`.cpython-315-x86_64-radix.so`), so the wheel
  builder gives it a folder with the `_sysconfigdata_*.py` file and that
  one (ADR 0915).
- **maturin 1.16.0 is a toolchain port**, `ports/maturin`, built for the
  build machine from its crates.io source with the patched target-lexicon
  and one patch: the operating system `Os::Dukovo`, from
  `OperatingSystem::Radix`, x86_64 only, a Unix. Its wheels are tagged
  `dukovo_1_0_x86_64`, or the name `_PYTHON_HOST_PLATFORM` gives, as for
  every cross target. maturin makes no manylinux or musllinux audit for
  it, as it makes none for any system but Linux: what a wheel may link
  is checked by `ob wheels` (ADR 0915). A library of Rust is built with
  `-C target-feature=-crt-static`, as maturin does for musl, and
  maturin reads a package's metadata through `$CARGO` for this target
  (it uses plain `cargo` for the others). maturin is
  built with only the features a build of a wheel needs: no Zig or
  Windows cross compiler, no upload, no scaffolding. The program is
  `out/toolchain/maturin/bin/maturin`; `ob wheels` runs it with
  `CARGO=x86_64-radix-cargo`.

## Consequences

- A package in Rust builds into a wheel for Dukovo with maturin, and its
  shared object needs `libc.so` and nothing else the system does not
  have. A Rust shared library's own copy of Rust's standard library is
  in it (and its unwinder's `_Unwind_*` functions are exported, as the
  standard library for Radix has no separate `libgcc_s`).
- The target is one description for programs and for libraries, so a
  change to it rebuilds every program in Rust.
- Two patches of ours, to target-lexicon and maturin, carry Radix and
  Dukovo until the projects take them (deferred): each wheel built
  names Dukovo by the patched maturin only.
- `cargo update -p target-lexicon --precise 0.13.5` is a change to a
  package's `Cargo.lock` that the wheel builder makes and logs.
- A package in Rust that depends on a crate with an operating-system
  list that lacks `radix` (`notify`, `nix` 0.29, `parking_lot_core`) is
  patched in ports/rust-crates when its wheel is built (ADR 0915).
