// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// undefined.so, which the `dynamic` test opens with dlopen and cannot: it
// calls a function that neither it nor any library it needs defines. A shared
// library links with such a symbol, as it does on Linux, and the dynamic
// linker finds the lack when it opens the file.

int not_defined_anywhere(void);

// What the library would answer if it could be opened.
int undefined_answer(void) {
	return not_defined_anywhere();
}
