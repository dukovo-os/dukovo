/* SPDX-FileCopyrightText: 2026 The Dukovo contributors */
/* SPDX-License-Identifier: Apache-2.0 OR MIT */

/* What glibc's localedef takes for granted of the library it is a part of,
 * read before each of its sources (build.sh). */
#ifndef PORTS_LOCALES_GLIBC_H
#define PORTS_LOCALES_GLIBC_H

#include <features.h>

/* What glibc's headers say of its functions with. */
#ifndef __BEGIN_DECLS
#define __BEGIN_DECLS
#define __END_DECLS
#endif
#ifndef __THROW
#define __THROW
#endif
#ifndef __attribute_malloc__
#define __attribute_malloc__
#endif
#ifndef __attribute_alloc_size__
#define __attribute_alloc_size__(arguments)
#endif
#ifndef __attr_dealloc_free
#define __attr_dealloc_free
#endif
#ifndef __returns_nonnull
#define __returns_nonnull
#endif
#ifndef __flexarr
#define __flexarr []
#endif
#ifndef __attribute_pure__
#define __attribute_pure__
#endif

#include <locale.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>

#ifndef __GLIBC__
/* localeinfo.h looks into a locale_t, in functions nothing here calls. */
#include <bits/types/__locale_t.h>
#include <ctype.h>
#include <time.h>
#include <wchar.h>
#define locale_t __locale_t

/* The bit of each class of characters, as glibc's ctype.h and wctype.h have
 * them for a processor that keeps the low byte first, in the 16 and 32 bits
 * that a locale's file has of a character. */
#define _ISbit(bit) ((bit) < 8 ? (1 << (bit)) << 8 : (1 << (bit)) >> 8)
#define _ISdigit _ISbit(3)
#define _ISwbit(bit) ((int)__builtin_bswap32(1U << (bit)))
#define _ISwdigit _ISwbit(3)

typedef int (*__compar_fn_t)(const void *, const void *);

#define __isleap(year) ((year) % 4 == 0 && ((year) % 100 != 0 || (year) % 400 == 0))

/* Sizes of files have 64 bits without a name for it. */
#define dirent64 dirent
#define readdir64 readdir
#define fstat64 fstat
#define stat64 stat
#define lstat64 lstat
#endif

/* One past the last category, LC_IDENTIFICATION. */
#define __LC_LAST 13

#define attribute_hidden
#define attribute_tls_model_ie

/* Messages are in English. */
#define _(text) (text)
#define N_(text) (text)
#define gettext(text) (text)
#define dcgettext(domain, text, category) ((char *)(text))

/* Where the sources, the charmaps and the names of characters are: what
 * localedef is given are paths, and nothing is looked for. */
#define CHARMAP_PATH ""
#define REPERTOIREMAP_PATH ""
#define LOCSRCDIR ""
#define DEFAULT_CHARMAP "UTF-8"

struct obstack;
int obstack_printf(struct obstack *stack, const char *format, ...)
	__attribute__((format(printf, 2, 3)));

#endif
