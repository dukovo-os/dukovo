// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A program with a malloc() of its own, as browsers and databases have. What
// the C library hands it to free() must come from that malloc(), or its free()
// meets memory it does not know: the copies of strdup, wcsdup and asprintf, the
// lines of getline and getdelim, the text of open_memstream, the paths of
// realpath and getcwd and the names of scandir.

#include <dirent.h>
#include <limits.h>
#include <stdint.h>
#include <wchar.h>

#include "check.h"

// The memory malloc() gives, from the start on. None is given twice: this
// program is a short one.
#define HEAP (8u << 20)
static _Alignas(16) unsigned char heap[HEAP];
static size_t used;
// How often free() was handed something that is not of `heap`.
static int strangers;

// Before each block lies its size, in the 16 bytes that keep it aligned.
#define HEADER 16

static int is_ours(const void *block) {
	uintptr_t at = (uintptr_t)block;
	return at >= (uintptr_t)heap + HEADER && at < (uintptr_t)heap + HEAP;
}

void *malloc(size_t size) {
	size_t whole = HEADER + ((size + 15) & ~(size_t)15);
	size_t at = __atomic_fetch_add(&used, whole, __ATOMIC_RELAXED);
	if(size > HEAP || at + whole > HEAP) {
		errno = ENOMEM;
		return NULL;
	}
	memcpy(heap + at, &size, sizeof size);
	return heap + at + HEADER;
}

void free(void *block) {
	if(block && !is_ours(block))
		strangers++;
}

void *calloc(size_t count, size_t size) {
	size_t whole;
	if(__builtin_mul_overflow(count, size, &whole)) {
		errno = ENOMEM;
		return NULL;
	}
	// Memory that was never given is zero.
	return malloc(whole);
}

void *realloc(void *block, size_t size) {
	if(block && !is_ours(block)) {
		strangers++;
		return NULL;
	}
	void *larger = malloc(size);
	if(larger && block) {
		size_t before;
		memcpy(&before, (unsigned char *)block - HEADER, sizeof before);
		memcpy(larger, block, before < size ? before : size);
	}
	return larger;
}

// Checks that `block`, which the C library made, is of malloc()'s, and frees it.
static void give_back(const char *what, void *block) {
	if(!block || !is_ours(block))
		printf("ownmalloc: the memory of %s is not malloc's\n", what);
	CHECK(block && is_ours(block));
	free(block);
}

static void copies(void) {
	give_back("strdup", strdup("text"));
	give_back("strndup", strndup("text", 2));
	give_back("wcsdup", wcsdup(L"text"));
	char *made = NULL;
	CHECK(asprintf(&made, "%d", 42) == 2);
	give_back("asprintf", made);
}

static void lines(void) {
	char text[3000];
	memset(text, 'x', sizeof text);
	text[4] = '\n';
	text[2000] = ';';
	FILE *file = fmemopen(text, sizeof text, "r");
	CHECK(file != NULL);
	if(!file)
		return;

	char *line = NULL;
	size_t size = 0;
	CHECK(getline(&line, &size, file) == 5);
	CHECK(is_ours(line));
	// The same line grows.
	CHECK(getdelim(&line, &size, ';', file) == 1996);
	CHECK(line && line[0] == 'x' && line[1995] == ';');
	give_back("getdelim", line);

	// A buffer of the program's own grows too.
	size = 8;
	line = malloc(size);
	CHECK(getline(&line, &size, file) == 999);
	give_back("getline", line);
	fclose(file);
}

static void streams(void) {
	char *text = NULL;
	size_t length = 0;
	FILE *file = open_memstream(&text, &length);
	CHECK(file != NULL);
	if(!file)
		return;
	for(int i = 0; i < 1000; i++)
		CHECK(fprintf(file, "%03d,", i) == 4);
	CHECK(fclose(file) == 0);
	CHECK(length == 4000 && text && strcmp(text + 3992, "998,999,") == 0);
	give_back("open_memstream", text);
}

static void paths(void) {
	char *path = realpath("/tmp/..", NULL);
	CHECK(path && strcmp(path, "/") == 0);
	give_back("realpath", path);
	give_back("getcwd", getcwd(NULL, 0));

	struct dirent **names = NULL;
	int count = scandir("/", &names, NULL, alphasort);
	CHECK(count > 0);
	for(int i = 0; i < count; i++)
		give_back("a name of scandir", names[i]);
	give_back("scandir", names);
}

int main(void) {
	check_start("ownmalloc");
	RUN(copies);
	RUN(lines);
	RUN(streams);
	RUN(paths);
	CHECK(strangers == 0);
	return check_end();
}
