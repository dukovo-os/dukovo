/* SPDX-FileCopyrightText: 2026 The Dukovo contributors */
/* SPDX-License-Identifier: Apache-2.0 OR MIT */

#include "libintl.h"

#include <stddef.h>

char *dcgettext(const char *domain, const char *text, int category)
{
	(void)domain;
	(void)category;
	return (char *)text;
}

char *dgettext(const char *domain, const char *text)
{
	return dcgettext(domain, text, 0);
}

char *gettext(const char *text)
{
	return dcgettext(NULL, text, 0);
}

char *dcngettext(const char *domain, const char *one, const char *many, unsigned long count,
		 int category)
{
	(void)domain;
	(void)category;
	return (char *)(count == 1 ? one : many);
}

char *dngettext(const char *domain, const char *one, const char *many, unsigned long count)
{
	return dcngettext(domain, one, many, count, 0);
}

char *ngettext(const char *one, const char *many, unsigned long count)
{
	return dcngettext(NULL, one, many, count, 0);
}

/* The domain in use, and the folder and character set of one: what was
 * asked for, as if it were set. */
char *textdomain(const char *domain)
{
	return (char *)(domain != NULL && *domain != '\0' ? domain : "messages");
}

char *bindtextdomain(const char *domain, const char *folder)
{
	(void)domain;
	return (char *)(folder != NULL ? folder : "/system/resources/locale");
}

char *bind_textdomain_codeset(const char *domain, const char *codeset)
{
	(void)domain;
	return (char *)(codeset != NULL ? codeset : "UTF-8");
}
