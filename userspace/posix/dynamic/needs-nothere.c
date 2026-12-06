// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The program that the `dynamic` test starts with posix_spawn, built to need
// libnothere.so (nothere.h). The dynamic linker finds no such library, says
// so, and ends the program before main.

#include "nothere.h"

int main(void) {
	return nothere_answer();
}
