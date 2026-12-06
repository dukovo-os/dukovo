<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0910. A dlopen that fails says why and leaves the program running, and the dynamic linker serves one thread at a time

- Status: Accepted
- Date: 2026-12-06

## Context

Python imports a compiled module with `dlopen`, from whatever thread
runs the `import`, and shows `dlerror()` when the module cannot load, so
that `pip` and the program can say which package is broken (ADR 0911).
mlibc's dynamic linker, `ld.so` (ADR 0071), was written for programs
whose libraries are all there:

- A `dlopen` that met a missing dependency, an undefined symbol, a
  symbol version the dependency lacks, a relocation it does not know, a
  program header or dynamic entry it does not know, text relocations or
  a full static TLS block stopped the whole program with a panic.
- Nothing kept two threads apart: `__dlapi_open` said "TODO:
  Thread-safety!", and `dlerror()`'s text was one global.
- A `dlopen` of a path that was not loaded looked the object up by the
  file name alone, so two extension modules of one file name in two
  folders, which Python packages often have, were one object.
- A `dlopen` that found an object loaded already discovered its
  dependencies again.

## Decision

Three patches to mlibc, 0150 to 0152.

- **A failure unwinds** (0150). The first failure is recorded as text in
  glibc's words, and every step returns: `NAME: cannot open shared object
  file: No such file or directory`, `PATH: undefined symbol: NAME`,
  ``PATH: version `V' not found (required by PATH)``, `PATH: cannot
  allocate memory in static TLS block`, `PATH: text relocations are not
  supported`, `PATH: unsupported relocation type N`, `PATH: object file
  has no dynamic section`, and the file's errors (`file too short`,
  `invalid ELF header`, `wrong ELF class or machine`). A `dlopen` that
  fails returns NULL with that text in `dlerror()`, and gives back
  everything it loaded: the objects are taken out of the list and the
  name map, unmapped and freed, and the scope they were put in is as it
  was. An object whose relocations failed is relocated no further, so
  no IFUNC resolver runs in an object half relocated. The TLS map takes
  objects only after their relocations are done, and a new thread's
  static TLS is written from the map, under its lock, not from the
  global scope: a thread made while another thread's `dlopen` links
  never sees an object that may yet fail, and has the static TLS of
  objects loaded into any scope. A closure of TLSDESC data is the only
  memory a failure leaves behind. At startup the same failures end the
  program with one line on its standard error, `PROGRAM: error while
  loading shared libraries: REASON`, and status 127, as glibc's loader
  does; an `LD_PRELOAD` object that cannot load is left out, and a
  function that cannot be bound lazily ends the program with `PROGRAM:
  symbol lookup error: REASON`. `dlsym` keeps a failure it meets to
  itself, and from code in no object, as code made at run time, looks
  in the global scope rather than stopping the program. Program headers
  of other systems and processors, and `PT_NULL`, are ignored, as glibc
  ignores them, as are a shared object's pre-initializers; a weak
  version need is met without the version. The static TLS block keeps
  glibc's 1664 bytes for objects loaded later that need static TLS,
  where it kept 64; one whose alignment is more than the threads'
  pointers have cannot be placed there, and fails.
- **One thread at a time** (0151). `dlopen`, `dlsym`, the program's
  constructors and the destructors at exit hold a recursive lock, which
  constructors may take again. The list of loaded objects changes only
  with a second lock held as well, which is all `dl_iterate_phdr`,
  `_dl_find_object` and `dladdr` take, so an unwinder or a symbolizer on
  one thread does not wait for the constructors another thread's
  `dlopen` runs. `dlerror()` reports each thread its own failure, kept
  in the thread's TCB. `fork` takes none of these locks, as glibc's does
  not, so no lock of the program's, held by a `pthread_atfork` handler
  or a constructor, can deadlock it: the child has them free, but those
  the forking thread held, which it keeps under its new thread ID. A
  child forked while another thread was in a `dlopen` may find the
  dynamic linker's lists half changed, as with glibc; a child of a
  program with threads may call only async-signal-safe functions until
  it runs another program.
- **A path names a file** (0152). An object loaded by path goes by its
  path. A later `dlopen` of a path matches it by that path, or by the
  file's device and inode, never by the file name; a bare name matches
  an object loaded by that name or with that `DT_SONAME`, as with glibc.
  A file found by a bare name that is an object loaded already, by its
  path or as the program or the dynamic linker, is that object, found by
  its device and inode, as glibc finds it, so no file is mapped twice. A
  `dlopen` that finds an object loaded already links nothing again, and
  `RTLD_GLOBAL` moves the object and the objects it needs to the global
  scope.

The design put a check of every relocation before linking. A failure
recorded where it happens, with the objects linked and taken back out
when one occurs, covers every failure the linking can meet with one
code path, and resolves each symbol once.

## Consequences

- A broken package fails its `import` with the reason, and the program
  goes on.
- Every program's TCB grows by 16 bytes, and every thread's static TLS
  block by 1600.
- `dlclose` still unloads nothing (deferred).
- Some malformed files still stop the program in `dlopen`: entry sizes,
  version tables and relocations of shapes no linker writes (deferred).
  Loading a file is running its code, so this is not a boundary of
  trust.
- `$ORIGIN` of the main program is `AT_EXECFN` as given, not the file it
  names, so a program started through a symbolic link looks for its
  libraries beside the link (deferred: it needs the kernel to give the
  program's own file).
- The posix `dynamic` boot test runs each case: a missing dependency, an
  undefined symbol, two plugins of one file name, eight threads opening
  plugins while a ninth walks `dl_iterate_phdr`, `dlerror` per thread,
  and a program that cannot start.
