// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the containers-checkpoint boot test checkpoints beside its probe: a
// native program that has confined itself (radix-process(2)'s `confine`, ADR
// 1400) and runs code from two memory files sealed against writing, one it
// holds open and one that only its mapping keeps. A restore must seal both
// again before its thread starts, or the kernel would find memory that runs
// and could be written, and refuse the thread.
//
// It says `confined: ready`, and for each USR1 that it gets a line for each
// check, `confined: PASS NAME` or `confined: FAIL NAME`, and then `confined:
// round N: M failed`. It ends at the first round that fails.
//
//   runs-held       the code of the file it holds runs
//   runs-mapped     the code of the file it closed runs
//   stays-sealed    the file it holds can still not be written
//   makes-no-code   memory it writes cannot be made to run
//   grows-no-code   what runs is not mapped twice
//   has-no-child    fork is refused

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <radix/address_space.h>
#include <radix/process.h>
#include <radix/startup.h>

#define PAGE 4096

// A function that returns 42.
static const unsigned char CODE[] = {0xb8, 0x2a, 0, 0, 0, 0xc3};

static int failed;

static void check(const char *name, bool passed) {
	printf("confined: %s %s\n", passed ? "PASS" : "FAIL", name);
	if(!passed)
		failed++;
}

static bool runs(void *code) {
	return ((int (*)(void))code)() == 42;
}

// A sealed memory file with `CODE` in it, whose mapping goes to `*code`, or
// -1.
static int sealed_code(const char *name, void **code) {
	int file = memfd_create(name, MFD_CLOEXEC | MFD_ALLOW_SEALING);
	if(file < 0 || ftruncate(file, PAGE) || write(file, CODE, sizeof(CODE)) != sizeof(CODE)
			|| fcntl(file, F_ADD_SEALS, F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW))
		return -1;
	*code = mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_SHARED, file, 0);
	return *code == MAP_FAILED ? -1 : file;
}

int main(void) {
	void *held, *mapped;
	int file = sealed_code("held", &held);
	int closed = sealed_code("mapped", &mapped);
	char *data = mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	sigset_t asked;
	sigemptyset(&asked);
	sigaddset(&asked, SIGUSR1);
	sigprocmask(SIG_BLOCK, &asked, NULL);
	if(file < 0 || closed < 0 || close(closed) || data == MAP_FAILED) {
		printf("confined: FAIL setting-up: %s\n", strerror(errno));
		return 1;
	}
	uint64_t status = radix_process_confine(RADIX_STARTUP_SLOT_PROCESS, 0);
	if(status) {
		printf("confined: FAIL confine: %#llx\n", (unsigned long long)status);
		return 1;
	}
	setvbuf(stdout, NULL, _IOLBF, 0);
	printf("confined: ready\n");
	for(int round = 1; !failed; round++) {
		int got;
		if(sigwait(&asked, &got))
			return 1;
		check("runs-held", runs(held));
		check("runs-mapped", runs(mapped));
		check("stays-sealed", pwrite(file, CODE, 1, 0) == -1 && errno == EPERM);
		memcpy(data, CODE, sizeof(CODE));
		check("makes-no-code",
				mprotect(data, PAGE, PROT_READ | PROT_EXEC) == -1 && errno == EPERM);
		struct radix_address_space_remap_results twice;
		check("grows-no-code", radix_address_space_remap(RADIX_STARTUP_SLOT_SPACE,
				(uint64_t)held, 0, PAGE, RADIX_REMAP_FLAGS_MAY_MOVE, 0, &twice) != 0);
		pid_t child = fork();
		if(!child)
			_exit(0);
		check("has-no-child", child == -1 && errno == EPERM);
		printf("confined: round %d: %d failed\n", round, failed);
	}
	return 1;
}
