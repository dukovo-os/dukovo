<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0911. Python is a dynamic program that imports compiled modules through the dynamic linker

- Status: Accepted
- Date: 2026-12-06

## Context

Python's bundle (ADR 0495) is a static program with every module of the
standard library in C built in. A package with code in C or Rust, which
most packages that do real work have (pydantic-core, cryptography,
numpy, psutil, lxml), cannot be imported: its compiled modules are
shared objects, which `python3` loads with `dlopen`, and a static program
has no dynamic linker. `ctypes`, which calls C functions of a library
named when the program runs, was missing for the same reason and for
want of libffi; `readline` waited on the build only, as libedit is
ported.

Radix runs dynamic programs and loads shared objects (ADR 0071), and the
dynamic linker now fails a `dlopen` cleanly and serves several threads
(ADR 0910).

## Decision

- **`python3` is a dynamic program with the interpreter linked in.** It
  is linked with `-dynamic -Wl,--export-dynamic`, so that the extension
  modules it loads find the C API in it, and link nothing of Python's,
  as on Linux; there is no `libpython` beside it. This is how Debian and
  Ubuntu build it, for speed, and a `python3` that needed a `libpython`
  from `$ORIGIN/../lib` would not find it from a virtual environment,
  whose `bin/python3` is a symbolic link (`$ORIGIN` of the main program,
  ADR 0910). It needs `libc.so` alone.
- **The standard library stays built in, but for `_ctypes`.** `_ctypes`
  (with libffi linked in, ADR 0912) and the test module `_ctypes_test`
  are files in `lib/python3.X/lib-dynload`, so that libffi's trampolines
  are mapped from `_ctypes`'s own file. Every other module is part of
  `python3`, so importing one costs no `dlopen`.
- **Extension modules are named `.cpython-3X-x86_64-radix.so`** (patch
  0008, `sys.implementation._multiarch` is `x86_64-radix`), so that a
  folder two interpreters share never offers Dukovo's a Linux module it
  cannot load.
- **`readline`** is built on libedit (`--with-readline=editline`).
- **The build is optimized by ThinLTO** with `-fno-semantic-interposition`.
  Profile-guided optimization needs the build to run the interpreter it
  makes, which a cross build cannot (deferred).
- **`ctypes.util.find_library`** looks where the dynamic linker does,
  `LD_LIBRARY_PATH`'s folders and then `/system/libraries`, and gives
  `libc.so` for `c`, `m`, `dl`, `pthread`, `rt`, `util` and `resolv`, which
  Dukovo's C library holds (patch 0010).
- **The sysconfig data carries no path of the build machine.** It keeps
  the compiler's flags, which cross builds of packages read, with the
  toolchain's wrappers by their bare names and the build's folders
  under `/build`, and the build stops if a path of the build machine is
  left. CPython's headers are kept in the port's output, for building
  packages, not in the bundle: Dukovo has no compiler.
- The build stops when what it makes is not this: `dlopen` found, the
  modules loaded from files, `python3` linked dynamically and exporting
  the C API, the suffix, `readline` on libedit, `_ctypes` built, LTO on.

The two lines of Python (ADR 0917) are built by this one script.

## Consequences

- A package with compiled modules works when it is installed from a
  wheel built for Dukovo (ADR 0913). A module that cannot load fails its
  `import` with the dynamic linker's reason, and the program goes on.
- `ctypes` works, callbacks included; `readline` edits lines and keeps
  history in the interactive interpreter.
- `python3` starts the dynamic linker, which loads `libc.so`: its start
  costs that more than the static program's did.
- PostgreSQL's PL/Python still waits: it needs a `libpython` to embed,
  which no bundle ships (deferred).
- CPython's JIT and free-threaded Python are not built (deferred).
- The boot test `python` imports compiled modules from probe wheels: one
  that calls into the interpreter, one whose library is missing, and two
  of one file name in two packages.
