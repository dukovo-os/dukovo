<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0919. LLVM's C++ runtime is a system library, libc++.so.1

- Status: Accepted
- Date: 2026-12-06

## Context

ADR 0900 made LLVM's C++ runtime a shared library, `libc++.so.1`, with
libc++abi and libunwind inside it, and kept it out of the image: a
bundle that needed it carried its own copy, as Ollama's does.

Python's wheels hold C++ extension modules, such as those built with
pybind11. Every one of them links the C++ runtime. If each carried its
own copy, an exception thrown in one module could not be caught in
another, and a type made in one would not be the same type in another,
which pybind11 depends on: it finds a C++ type by its type information
across modules. The modules share one runtime only if the system has
it, as glibc systems keep `libstdc++.so.6`. A wheel cannot carry a
runtime of its own and share it.

## Decision

- **The image carries `libc++.so.1` in `/system/libraries`**, installed
  by the llvm-runtimes port from the shared build ADR 0900 added: the
  port's recipe lists it in `image`, and its build puts the file in the
  sysroot under its soname. The system keeps its ABI, as a system keeps
  `libstdc++.so.6`: it is built with the same settings as the static
  libraries, and a new version keeps what a program linked with the
  old one uses.
- **There is still no `libc++.so` link in the sysroot or the image.**
  ADR 0900's reason holds: the C++ wrapper's `-dynamic` and `-shared`
  links take `-lc++` before the static library, so a link would be
  taken by every dynamic C++ link of the image's ports. Ports keep
  linking libc++ statically unless they ask, with `-L` naming the
  port's `for-bundles/libraries`, where the link stays.
- **`ob` counts the file as the system's.** Packing a bundle
  (`check_libraries`, ADR 0900) reads the image lists of the ports, so a
  bundle that needs `libc++.so.1` no longer has to carry it.
- **A bundle that carries its own copy still works**: its run path is
  searched before `/system/libraries`, and the soname is the same.
  Ollama's bundle keeps its copy for now (`docs/deferred.md`).
- The license is Apache-2.0 WITH LLVM-exception, which the image's
  license manifest already lists for the llvm-runtimes port.

## Consequences

- A C++ extension module of a Python wheel needs nothing of its own for
  the C++ runtime, and modules share exceptions and type identities.
- The image grows by about 1.7 MB.
- A program that loads both the system's copy and a bundle's copy has two
  runtimes, as before; a bundle gets one by not carrying its own.
- The system owns the runtime's ABI: an update of the runtime must keep
  it, as it does for the C library.
