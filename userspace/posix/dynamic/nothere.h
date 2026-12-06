// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// libnothere.so, a library that no folder holds, for the files of the
// `dynamic` test that must need one. The build makes a stub of it (nothere.c)
// to link them against and does not install it, so the dynamic linker finds
// no libnothere.so for any of them. The `python` boot test's probe modules
// link against the same stub (tools/xtask/src/test/wheels.rs).
//
// The linker leaves out a library that nothing refers to (the toolchain's
// compilers link with --as-needed), so a file that needs libnothere.so calls
// its function.

#ifndef POSIX_DYNAMIC_NOTHERE_H
#define POSIX_DYNAMIC_NOTHERE_H

// The one function of libnothere.so.
int nothere_answer(void);

#endif
