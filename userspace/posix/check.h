// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What every C test program of userspace/posix uses: CHECK, which
// reports a check that failed and goes on, and the helpers the tests
// share. A test program prints "<name>: every check passed" and exits
// with 0, or exits with how many checks failed (radix-posix(7)).

#ifndef POSIX_CHECK_H
#define POSIX_CHECK_H

#include <errno.h>
#include <fcntl.h>
#include <link.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

// Where the tests that run programs (programs.h) note each program of
// /system/commands they run, a name a line: the `commands` test checks that
// every program there was run.
#define COMMANDS_RUN "/tmp/posix-commands"

// The test's name, which every line it prints starts with.
static const char *check_name = "posix";
// How many checks have failed in this process.
static int check_failures;

static inline void check_failed(const char *file, int line, const char *what, int error) {
	printf("%s: FAILED: %s:%d: %s (errno %d: %s)\n", check_name, file, line, what, error,
			strerror(error));
	fflush(stdout);
	check_failures++;
}

// Checks that `condition` holds; if not, says so, with errno as the
// condition left it (the error of the call in it, if one failed).
#define CHECK(condition) \
	do { \
		int check_ok_ = !!(condition); \
		int check_errno_ = errno; \
		if(!check_ok_) \
			check_failed(__FILE__, __LINE__, #condition, check_errno_); \
	} while(0)

// Checks that `call` failed with -1 and errno `error`.
#define CHECK_ERROR(call, error) \
	do { \
		errno = 0; \
		long check_result_ = (long)(call); \
		int check_errno_ = errno; \
		if(check_result_ != -1 || check_errno_ != (error)) \
			check_failed(__FILE__, __LINE__, #call " fails with " #error, check_errno_); \
	} while(0)

// Runs part `part` of the test, saying so first, so that a test that
// hangs shows where.
#define RUN(part) \
	do { \
		printf("%s: %s\n", check_name, #part); \
		part(); \
	} while(0)

// Starts the test called `name`.
static inline void check_start(const char *name) {
	check_name = name;
	// Each line whole, even when the test's children print too.
	setvbuf(stdout, NULL, _IOLBF, 0);
}

// Ends the test: says how it went, and returns its exit code.
static inline int check_end(void) {
	if(check_failures)
		printf("%s: %d checks failed\n", check_name, check_failures);
	else
		printf("%s: every check passed\n", check_name);
	fflush(stdout);
	return check_failures > 125 ? 125 : check_failures;
}

// Ends a child the test forked, with how many of its checks failed.
static inline void check_exit_child(void) {
	fflush(stdout);
	_exit(check_failures > 125 ? 125 : check_failures);
}

// fork(), with stdout flushed first so that the child does not print
// what the parent had buffered. The child counts only its own failures.
static inline pid_t check_fork(void) {
	fflush(stdout);
	pid_t pid = fork();
	if(pid < 0)
		check_failed(__FILE__, __LINE__, "fork()", errno);
	if(pid == 0)
		check_failures = 0;
	return pid;
}

// Waits for child `pid` and returns its wait status (-1 if waiting fails).
static inline int check_wait(pid_t pid) {
	int status;
	pid_t got;
	do {
		got = waitpid(pid, &status, 0);
	} while(got < 0 && errno == EINTR);
	if(got != pid) {
		check_failed(__FILE__, __LINE__, "waitpid(pid, &status, 0) == pid", errno);
		return -1;
	}
	return status;
}

// Checks that the child `pid` exited with 0: no check of its failed.
#define CHECK_CHILD(pid) \
	do { \
		int check_status_ = check_wait(pid); \
		if(!WIFEXITED(check_status_) || WEXITSTATUS(check_status_) != 0) { \
			printf("%s: child %d ended with status %#x\n", check_name, (int)(pid), \
					check_status_); \
			check_failed(__FILE__, __LINE__, "the child passed", 0); \
		} \
	} while(0)

// Nanoseconds on the monotonic clock.
static inline long long check_now_ns(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return (long long)now.tv_sec * 1000000000LL + now.tv_nsec;
}

// Sleeps for `ms` milliseconds.
static inline void check_sleep_ms(long ms) {
	struct timespec ts = {ms / 1000, (ms % 1000) * 1000000L};
	while(nanosleep(&ts, &ts) < 0 && errno == EINTR) {
	}
}

// The pages of anonymous memory the process holds, from
// /processes/<pid>/status; -1 if it cannot be read.
static inline long check_anonymous_pages(void) {
	char path[64];
	snprintf(path, sizeof(path), "/processes/%d/status", (int)getpid());
	FILE *status = fopen(path, "r");
	if(!status)
		return -1;
	char line[128];
	long pages = -1;
	while(fgets(line, sizeof(line), status))
		if(sscanf(line, "anonymous_memory: %ld pages", &pages) == 1)
			break;
	fclose(status);
	return pages;
}

// The page faults the process has taken by now, minor and major, from
// /processes/<pid>/status; -1 if they cannot be read. It reads into a
// buffer it touched first, through no buffer of the C library's, whose
// first use would map pages.
static inline long check_read_page_faults(void) {
	static char text[8192];
	memset(text, 0, sizeof(text));
	char path[64];
	snprintf(path, sizeof(path), "/processes/%d/status", (int)getpid());
	int fd = open(path, O_RDONLY);
	if(fd < 0)
		return -1;
	size_t length = 0;
	ssize_t got;
	while(length < sizeof(text) - 1 && (got = read(fd, text + length, sizeof(text) - 1 - length)) > 0)
		length += (size_t)got;
	close(fd);
	text[length] = 0;
	const char *minor = strstr(text, "\nminor_faults: ");
	const char *major = strstr(text, "\nmajor_faults: ");
	if(!minor || !major)
		return -1;
	return strtol(minor + strlen("\nminor_faults: "), NULL, 10) + strtol(major + strlen("\nmajor_faults: "), NULL, 10);
}

// Reads a byte of each page of an object's code, so that all of it is mapped.
static inline int check_map_code(struct dl_phdr_info *object, size_t size, void *data) {
	(void)size;
	(void)data;
	for(int i = 0; i < object->dlpi_phnum; i++) {
		if(object->dlpi_phdr[i].p_type != PT_LOAD || !(object->dlpi_phdr[i].p_flags & PF_X))
			continue;
		const volatile char *code = (const volatile char *)(object->dlpi_addr + object->dlpi_phdr[i].p_vaddr);
		size_t length = object->dlpi_phdr[i].p_memsz;
		for(size_t at = 0; at < length; at += 4096)
			(void)code[at];
		if(length)
			(void)code[length - 1];
	}
	return 0;
}

// The page faults the process has taken, for a count of those between two
// calls: neither the calls nor the code between them take one that such a
// count has in it. So the first call maps the program's code, which goes on
// to a new page wherever the compiler put it, and is done twice, as it reads
// data of the C library's after the text is made.
static inline long check_page_faults(void) {
	static int is_mapped;
	if(!is_mapped) {
		dl_iterate_phdr(check_map_code, NULL);
		is_mapped = check_read_page_faults() >= 0;
	}
	return check_read_page_faults();
}

#endif
