// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the limits boot test runs as a service with a memory limit
// (ADR 0851): it makes a memory file with no name and writes it a MiB at
// a time. The file's pages are charged to the domain of the program that
// made it, so the limit refuses one: the write fails with ENOSPC, as on a
// full filesystem, and the program goes on. It then cuts the file to
// half, which gives the other half back, and fills it again; closes it,
// which gives all of it back, and fills a second file as far. It says
// what it found, and ends with 0 if every check passed.
//
// The limit is its own memory's too: the kernel ends a program that
// touches a new page of its own when its domain is full, as it ends the
// memory hog. So the program touches nothing new while a file is full.
//
// Its argument is the limit in MiB, which no file may reach.

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define MIB (1L << 20)
#define NEW "/devices/memory/new"

// Writes `fd` a MiB at a time from its MiB `from`, until a write fails
// or it holds `most` MiB; returns the whole MiB it holds then. errno is
// the failed write's, or 0.
static long fill(int fd, long from, long most) {
	static char block[1 << 20];
	memset(block, 'm', sizeof block);
	for(long mib = from; mib < most; mib++) {
		size_t done = 0;
		while(done < sizeof block) {
			off_t at = (off_t)(mib * MIB) + (off_t)done;
			ssize_t wrote = pwrite(fd, block + done, sizeof block - done, at);
			if(wrote <= 0)
				return mib;
			done += (size_t)wrote;
		}
	}
	errno = 0;
	return most;
}

int main(int argc, char **argv) {
	long limit = argc > 1 ? strtol(argv[1], NULL, 10) : 0;
	if(limit < 4) {
		printf("memoryfile: FAILED: give the limit in MiB, 4 or more\n");
		return 2;
	}
	// At the limit there is no page left for the program itself, and one
	// it then touched for the first time would end it. So what it uses
	// while a file is full is touched now: the page errno is in, and
	// the standard output's buffer. Nothing is printed while one is full.
	errno = 0;
	printf("memoryfile: filling a memory file with no name\n");
	fflush(stdout);
	int fd = open(NEW, O_RDWR | O_CLOEXEC);
	if(fd < 0) {
		printf("memoryfile: FAILED: %s: %s\n", NEW, strerror(errno));
		return 1;
	}
	// Twice the limit is asked for: the limit stops it, not the loop.
	long full = fill(fd, 0, 2 * limit);
	int why = errno;
	int cut = ftruncate(fd, (off_t)(full / 2 * MIB)) == 0;
	long again = fill(fd, full / 2, 2 * limit);
	int why_again = errno;
	close(fd);
	int second = open(NEW, O_RDWR | O_CLOEXEC);
	long other = second < 0 ? -1 : fill(second, 0, 2 * limit);
	int why_other = errno;
	if(second >= 0)
		close(second);
	printf("memoryfile: full at %ld MiB (%s), at %ld again once cut to half (%s), and a "
	       "second file at %ld (%s)\n",
			full, strerror(why), again, strerror(why_again), other, strerror(why_other));
	// A page or two of the program's own may come or go between fills,
	// so a fill may end one MiB apart from another.
	int ok = full >= limit / 2 && full < limit && why == ENOSPC && cut
			&& again >= full - 1 && again <= full && why_again == ENOSPC
			&& other >= full - 1 && other <= full && why_other == ENOSPC;
	printf(ok ? "memoryfile: every check passed\n" : "memoryfile: FAILED\n");
	fflush(stdout);
	return ok ? 0 : 1;
}
