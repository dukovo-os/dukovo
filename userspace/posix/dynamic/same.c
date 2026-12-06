// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// same.so, built twice from this file, as lib/a/same.so and lib/b/same.so:
// two different files with one file name, and one name for their SONAME,
// which the `dynamic` test opens by their paths. LETTER is the character
// literal of the folder a file is built for.

// The letter of the folder this file is in.
char which(void) {
	return LETTER;
}
