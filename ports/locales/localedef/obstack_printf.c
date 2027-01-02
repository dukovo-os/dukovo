/* SPDX-FileCopyrightText: 2026 The Dukovo contributors */
/* SPDX-License-Identifier: Apache-2.0 OR MIT */

/* obstack_printf(3) of glibc, for a C library without it. */
#include <obstack.h>
#include <stdio.h>
#include <stdlib.h>

int obstack_printf(struct obstack *stack, const char *format, ...)
{
	char *text;
	va_list args;
	va_start(args, format);
	int length = vasprintf(&text, format, args);
	va_end(args);
	if (length < 0) {
		abort();
	}
	obstack_grow(stack, text, length);
	free(text);
	return length;
}
