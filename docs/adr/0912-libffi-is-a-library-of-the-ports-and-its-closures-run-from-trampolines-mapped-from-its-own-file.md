<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0912. libffi is a library of the ports, and its closures run from trampolines mapped from its own file

- Status: Accepted
- Date: 2026-12-06

## Context

Python's `ctypes` and the `cffi` package call C functions whose types
are known only when the program runs, through libffi, and make
closures: C function pointers that call back into Python. A closure
needs code made at run time, which libffi writes into a page that is
writable and executable, or into a file it maps twice, once to write and
once to run. Radix maps no page writable and executable at once, and
maps a file shared and writable only in `/devices/shm`.

libffi 3.4 and later can instead take closures' code from static
trampolines: a table of code in libffi's own text, which it maps again
from its own file, read and execute only, beside a page of data the
trampolines read. libffi turns them on for Linux and Cygwin only, and
finds its own file through `/proc/<pid>/maps`, which Radix does not
have.

## Decision

- **ports/libffi** builds libffi 3.8.2's static library, position
  independent, from its release archive, and installs it with its
  headers in the sysroot. Nothing of it goes in the image by itself:
  the modules that use it link it in (Python's `_ctypes`, ADR 0911, and
  `cffi`'s `_cffi_backend`).
- **Patch 0001** turns static trampolines on for `x86_64-*-radix*`, and
  takes the closure path that uses them. libffi finds its own file with
  `dl_iterate_phdr`: the object whose loaded segment holds the
  trampoline code table names the file and, by its program header, the
  table's offset in it. Each code table it maps from that file is used
  only when it is byte for byte the one in libffi's text segment: a
  private file mapping on Radix is a copy made when it is mapped, so a
  table that matches stays libffi's whatever happens to the file later.
- **No other way.** There is no temporary file and no page that is
  writable and executable. When libffi is linked into the main program,
  whose name `dl_iterate_phdr` does not give, or its file cannot be
  mapped, there are no static trampolines, and `ffi_closure_alloc`
  returns NULL without trying another mapping, whatever the kernel would
  answer: a program that needs closures fails cleanly, and calls without
  closures work.
- configure finds `memfd_create`, which only the temporary file uses; the
  build tells it there is none.
- The license is MIT and CC0-1.0: the allocator libffi builds in for
  closures, Doug Lea's dlmalloc, is dedicated to the public domain.

## Consequences

- `ctypes` callbacks (`CFUNCTYPE`, `qsort` with a Python key) and `cffi`
  callbacks work, and Python's boot test runs one.
- A program that links libffi into its own executable has no closures
  on Radix; libffi in a shared object, as in Python's modules, has them.
- The `__radix__` cases are self-contained, and can go upstream.
