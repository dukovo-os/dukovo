<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0900. A bundle may carry LLVM's C++ runtime as a shared library, and ob checks it has every library it needs

- Status: Accepted
- Date: 2026-11-30

## Context

Every program in `/system` is static, and the catalog's bundles so far
are too, or link only the C library, `/system/libraries/libc.so`, with
their own libraries beside them (PostgreSQL's `libpq.so.5`, ADR 0521).
The llvm-runtimes port builds libc++, libc++abi and libunwind as static
libraries only (ADR 0090).

llama.cpp, which Ollama runs as its engine (ADR 0902), is C++ in shared
libraries: `libggml-base`, `libggml`, `libllama`, `libmtmd` and the
server's, and one plug-in of ggml's CPU code for each level of the
x86-64 instruction set, of which ggml loads the best the processor has
with `dlopen`. Each of these is C++. Linked with the static libc++, each
would carry its own copy of the C++ runtime: its own exception tables'
unwinder, its own `operator new`, its own type information, so that an
exception thrown in one library and caught in another, or a `std::string`
made in one and freed in another, would cross two runtimes. Building
llama.cpp static instead gives one program per level of the instruction
set, each with all of llama.cpp in it, about 14 times the size, and
loses the plug-ins that make one build run its best on any x86-64.

`x86_64-radix-c++` links `-lc++ -lc++abi -lunwind` after the objects. In
its `-dynamic` and `-shared` modes those come after `-Bdynamic`, so a
`libc++.so` in a folder named by `-L` is taken before the sysroot's
`libc++.a`. A `libc++.so` in the sysroot's `/system/libraries` would be
taken by every dynamic C++ link of the image's own ports, which the image
does not carry.

A bundle's files are found by ld.so, mlibc's dynamic linker, through
each file's run path, of which it understands `$ORIGIN` written that way
only, then `/system/libraries`, which holds only what the image's ports
list. A library found in neither fails only on the machine the bundle is
installed on, when the program starts or when it loads a plug-in.

## Decision

- **The llvm-runtimes port builds the runtime a second time, as one
  shared library, `libc++.so.1`**, with libc++abi and libunwind inside
  it and exported (`LIBCXX_ENABLE_STATIC_ABI_LIBRARY`,
  `LIBCXXABI_ENABLE_STATIC_UNWINDER`, `LIBUNWIND_HIDE_SYMBOLS=OFF`), so
  that a process has one unwinder and one exception runtime whichever
  of its libraries throws and catches. Both builds take the same
  settings but those that say what is shared, so they have the same ABI
  and the same headers; the static libraries and headers in the sysroot
  are as before, byte for byte. It needs only `libc.so`.
- **It is kept for bundles, never put in the sysroot** (since ADR 0919
  the sysroot and the image have `libc++.so.1` under its soname, but
  still no `libc++.so` link, and a bundle need not carry it): in
  `$PORT_INFO/for-bundles/libraries/`, beside the port's stamp, as
  OpenSSL's libraries are (ADR 0491), with a `libc++.so` link there for
  `-lc++`. A bundle's port links with `-L` naming that folder and
  carries `libc++.so.1` beside its libraries, under its soname, as a
  bundle has no links.
- **Packing checks every ELF file of a bundle against what ld.so would
  find** (`tools/xtask/src/bundles/libraries.rs`): each library it
  needs must be in a folder its run path names that is in the bundle,
  or in `/system/libraries` as the image's ports' `image` lists have
  it. A run path entry must begin with `$ORIGIN` and stay in the
  bundle; an absolute or relative folder, `${ORIGIN}`, or one that
  climbs out is refused, as is a needed name with a slash. ob reads the
  dynamic section itself (`elf.rs`), and the error names each file and
  what it lacks.
- **It checks the files ld.so loads, programs and shared libraries for
  x86-64** (ELF64, little-endian, `ET_EXEC` or `ET_DYN`, `EM_X86_64`).
  Another processor's ELF file, or an object file to link, is data to
  ld.so and is passed over. A recipe's `[bundle]` names its folders of
  test data in `test-data`, whose files are passed over too: Go's
  bundle carries the standard library's tests, of which those of
  `debug/dwarf` and `debug/elf` read programs and a library made for
  Linux, which need glibc's `libc.so.6`. Each folder must be one of the
  bundle's, so a name that goes stale fails the bundle.

## Consequences

- A bundle may hold C++ in shared libraries and plug-ins, with one C++
  runtime in the process. Ollama's bundle carries `libc++.so.1`, about
  1.7 MB, once, for its engine's 20 libraries.
- Each bundle that uses it carries its own copy of `libc++.so.1`: an
  update of the runtime reaches a bundle when the bundle is built again,
  as OpenSSL's does.
- A bundle that would fail to start on an installed machine for want of
  a library fails to pack instead, for every bundle, those before this
  one included.
