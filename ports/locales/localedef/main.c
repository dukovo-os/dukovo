/* SPDX-FileCopyrightText: 2026 The Dukovo contributors */
/* SPDX-License-Identifier: Apache-2.0 OR MIT */

/*
 * localedef: glibc's compiler of locales, for ports/locales alone.
 *
 * usage: localedef SOURCE CHARMAP FOLDER
 *
 * Compiles the locale source SOURCE, whose characters CHARMAP encodes, into
 * the files of FOLDER, which ends in a slash and is there. It is made of
 * glibc's own reader and writer of each category (locale/programs), with
 * this in place of its main program: that one's options, its archive of
 * locales and its links between folders, which the port does not use, need
 * a good deal of glibc's own library. I18NPATH names the folder where the
 * sources that a locale copies are, as for glibc's.
 *
 * It fails on a warning too: the port's locales have none.
 */
#include <assert.h>
#include <errno.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "charmap.h"
#include "localedef.h"
#include "locfile.h"
#include "record-status.h"

/* What the parts of glibc's localedef read and call of its main program's
 * and of its messages': no map of the characters' names besides the charmap,
 * no archive, no links. */
const char *repertoire_global;
const char *alias_file;
int max_locarchive_open_retry;
bool no_archive = true;
bool hard_links = false;

int recorded_warning_count;
int recorded_error_count;
int be_quiet;
int verbose;
bool warn_ascii = true;
bool warn_int_curr_symbol = true;

/* Prints what is wrong, at `line` of `file` if it is not 0. */
static void report(const char *kind, int errnum, const char *file, unsigned int line,
		   const char *format, va_list args)
{
	fputs("localedef: ", stderr);
	if (line != 0) {
		fprintf(stderr, "%s:%u: ", file, line);
	}
	fputs(kind, stderr);
	vfprintf(stderr, format, args);
	if (errnum != 0) {
		fprintf(stderr, ": %s", strerror(errnum));
	}
	fputc('\n', stderr);
}

void record_verbose(FILE *stream, const char *format, ...)
{
	(void)stream;
	(void)format;
}

void record_warning(const char *format, ...)
{
	recorded_warning_count++;
	va_list args;
	va_start(args, format);
	report("warning: ", 0, NULL, 0, format, args);
	va_end(args);
}

void record_error(int status, int errnum, const char *format, ...)
{
	recorded_error_count++;
	va_list args;
	va_start(args, format);
	report("error: ", errnum, NULL, 0, format, args);
	va_end(args);
	if (status != 0) {
		exit(status);
	}
}

void record_error_at_line(int status, int errnum, const char *file, unsigned int line,
			  const char *format, ...)
{
	recorded_error_count++;
	va_list args;
	va_start(args, format);
	report("error: ", errnum, file, line, format, args);
	va_end(args);
	if (status != 0) {
		exit(status);
	}
}

struct locale_state push_locale(void)
{
	return (struct locale_state){ NULL };
}

void pop_locale(struct locale_state state)
{
	(void)state;
}

/* The locales read so far: the one asked for, and those it copies from. */
static struct localedef_t *locales;

/* The locale `name`, noted as one whose `category` is needed. Its categories
 * are read when `generate` says so, or are `copied`'s. */
struct localedef_t *add_to_readlist(int category, const char *name, const char *repertoire,
				    int generate, struct localedef_t *copied)
{
	struct localedef_t **at = &locales;
	while (*at != NULL && strcmp((*at)->name, name) != 0) {
		at = &(*at)->next;
	}
	if (*at == NULL) {
		assert(generate);
		*at = xcalloc(1, sizeof(**at));
		(*at)->name = name;
		(*at)->repertoire_name = repertoire;
	}
	struct localedef_t *locale = *at;
	int bit = 1 << category;
	if (generate && (locale->needed & bit) != 0 && (locale->avail & bit) == 0) {
		record_error(5, 0, "%s: its category %d is copied from itself", name, category);
	}
	if (copied != NULL) {
		if (locale->categories[category].generic != NULL) {
			record_error(5, 0, "%s: its category %d is read twice", name, category);
		}
		locale->categories[category].generic = copied->categories[category].generic;
	}
	locale->needed |= bit;
	return locale;
}

/* Reads `locale`'s source. */
static void read_source(struct localedef_t *locale, const struct charmap_t *charmap)
{
	if (locfile_read(locale, charmap) != 0) {
		record_error(4, errno, "%s: cannot read the source", locale->name);
	}
}

/* The locale `name`, which was read before or is read now. */
static struct localedef_t *with_category(struct localedef_t *locale, int category,
					 const struct charmap_t *charmap)
{
	if ((locale->avail & (1 << category)) == 0) {
		read_source(locale, charmap);
	}
	return locale;
}

struct localedef_t *find_locale(int category, const char *name, const char *repertoire,
				const struct charmap_t *charmap)
{
	return with_category(add_to_readlist(category, name, repertoire, 0, NULL), category,
			     charmap);
}

struct localedef_t *load_locale(int category, const char *name, const char *repertoire,
				const struct charmap_t *charmap, struct localedef_t *copied)
{
	return with_category(add_to_readlist(category, name, repertoire, 1, copied), category,
			     charmap);
}

/* The archive of locales, which is never asked for. */
void open_archive(struct locarhandle *archive, bool readonly)
{
	(void)archive;
	(void)readonly;
	abort();
}

void close_archive(struct locarhandle *archive)
{
	(void)archive;
	abort();
}

int add_locale_to_archive(struct locarhandle *archive, const char *name, locale_data_t data,
			  bool replace)
{
	(void)archive;
	(void)name;
	(void)data;
	(void)replace;
	abort();
}

void *__md5_buffer(const char *data, size_t size, void *sum)
{
	(void)data;
	(void)size;
	(void)sum;
	abort();
}

/* The first locale with a category that is needed and not read yet. */
static struct localedef_t *unread(void)
{
	struct localedef_t *locale = locales;
	while (locale != NULL && (locale->needed & locale->avail) == locale->needed) {
		locale = locale->next;
	}
	return locale;
}

int main(int argc, char **argv)
{
	if (argc != 4) {
		fputs("usage: localedef SOURCE CHARMAP FOLDER\n", stderr);
		return 2;
	}
	struct charmap_t *charmap = charmap_read(argv[2], 0, 1, 0, 1);
	struct localedef_t asked = { .name = argv[1], .needed = ALL_LOCALES };
	locales = &asked;
	read_source(&asked, charmap);
	for (struct localedef_t *locale; (locale = unread()) != NULL;) {
		read_source(locale, charmap);
	}
	check_all_categories(locales, charmap);
	if (recorded_error_count != 0 || recorded_warning_count != 0) {
		fprintf(stderr, "localedef: %s has %d errors and %d warnings\n", argv[1],
			recorded_error_count, recorded_warning_count);
		return 1;
	}
	write_all_categories(locales, charmap, argv[3], argv[3]);
	return recorded_error_count != 0;
}
