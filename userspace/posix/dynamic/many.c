// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// many0.so to many7.so, built from this file with NUMBER set to each one's
// number: the plugins that the `dynamic` test's eight threads open at once.
// Each needs libgreet.so, as plugin.so does, and its constructor runs after
// that library's.

#include "greet.h"

static int constructed;

__attribute__((constructor)) static void construct(void) {
	constructed = greet_constructed;
}

// NUMBER, once this plugin's constructor and libgreet's have run; -1 before.
int many_number(void) {
	return constructed ? NUMBER : -1;
}
