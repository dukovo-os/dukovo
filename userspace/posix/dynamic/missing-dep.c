// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// missing-dep.so, which the `dynamic` test opens with dlopen and cannot:
// it needs libnothere.so (nothere.h), which no folder holds.

#include "nothere.h"

// What the library would answer if it could be opened.
int missing_dep_answer(void) {
	return nothere_answer() + 1;
}
