/* SPDX-FileCopyrightText: 2026 The Dukovo contributors */
/* SPDX-License-Identifier: Apache-2.0 OR MIT */

/* gettext's calls, of which each gives back the text it was given: no
 * program of Dukovo's has translations. */
#ifndef LIBINTL_H
#define LIBINTL_H

#ifdef __cplusplus
extern "C" {
#endif

/* A text that is a format gives a format back, which the compiler then
 * checks against its arguments. */
#define INTL_FORMAT(argument) __attribute__((format_arg(argument)))

char *gettext(const char *text) INTL_FORMAT(1);
char *dgettext(const char *domain, const char *text) INTL_FORMAT(2);
char *dcgettext(const char *domain, const char *text, int category) INTL_FORMAT(2);
char *ngettext(const char *one, const char *many, unsigned long count) INTL_FORMAT(1)
	INTL_FORMAT(2);
char *dngettext(const char *domain, const char *one, const char *many, unsigned long count)
	INTL_FORMAT(2) INTL_FORMAT(3);
char *dcngettext(const char *domain, const char *one, const char *many, unsigned long count,
		 int category) INTL_FORMAT(2) INTL_FORMAT(3);
char *textdomain(const char *domain);
char *bindtextdomain(const char *domain, const char *folder);
char *bind_textdomain_codeset(const char *domain, const char *codeset);

#ifdef __cplusplus
}
#endif

#endif
