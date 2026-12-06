// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Number spaces (ADR 0631), through the native calls: a space made below
// the machine's, what its capability tells, and the rules of a process in
// one, as Linux's PID namespaces have them. The parts that put a process
// in a space need radix-process(2)'s `join`, and are built once the
// interface has it; until then the test says so and checks the space
// alone.
//
// With the argument "inside" it is the process 1 of a space its parent
// made, holding the space in descriptor 3's slot: it checks what it sees
// from there and waits to be killed.

#include <radix/radix.h>
#include <stdint.h>

#include "check.h"
#include "names.h"

// A space's capability, as the test holds it.
static uint32_t space_slot;

// Makes a space below the test's own in a spare slot.
static void make(void) {
	uint32_t s[1];
	spare(s, 1);
	space_slot = s[0];
	CHECK(radix_process_make_number_space(RADIX_STARTUP_SLOT_PROCESS, space_slot) == 0);
	CHECK_STATUS(radix_process_make_number_space(RADIX_STARTUP_SLOT_PROCESS, space_slot), EEXIST);
}

// A new space: level 1, below the machine's; no process 1 yet; no
// numbers; an id; every right.
static void empty(void) {
	struct radix_number_space_info_results info;
	CHECK(radix_number_space_info(space_slot, &info) == 0);
	CHECK(info.level == 1);
	CHECK(info.first == 0);
	CHECK(info.count == 0);
	CHECK(info.id != 0);
	struct radix_process_info_results me;
	CHECK(radix_process_info(RADIX_STARTUP_SLOT_PROCESS, &me) == 0);
	struct radix_number_space_local_results local;
	CHECK_STATUS(radix_number_space_local(space_slot, me.number, &local), ENOENT);
	struct radix_number_space_machine_results machine;
	CHECK_STATUS(radix_number_space_machine(space_slot, 1, &machine), ENOENT);
	struct radix_number_pair pairs[4];
	struct radix_number_space_list_results list;
	CHECK(radix_number_space_list(space_slot, pairs, sizeof(pairs), &list) == 0);
	CHECK(list.count == 0);
	uint64_t rights = rights_of(space_slot);
	CHECK(rights & RADIX_RIGHTS_READ);
	CHECK(rights & RADIX_RIGHTS_WRITE);
	// Without the read right, it tells nothing.
	uint32_t s[1];
	spare(s, 1);
	CHECK(radix_capability_derive(space_slot, s[0], RADIX_RIGHTS_WRITE, 0) == 0);
	CHECK_STATUS(radix_number_space_info(s[0], &info), EACCES);
	radix_capability_delete(s[0]);
}

#ifdef RADIX_PROCESS_JOIN

// The machine number of the process in `slot`.
static uint64_t machine_of(uint32_t slot) {
	struct radix_process_info_results info;
	CHECK(radix_process_info(slot, &info) == 0);
	return info.number;
}

// The number in the test's space of machine number `machine`, 0 for none.
static uint64_t local_of(uint64_t machine) {
	struct radix_number_space_local_results local;
	return radix_number_space_local(space_slot, machine, &local) ? 0 : local.number;
}

// Starts this program with "inside" as process 1 of the test's space,
// holding the space in descriptor 3's slot, and returns its process
// capability's slot.
static uint32_t start_inside(void) {
	uint32_t s[2];
	spare(s, 2);
	uint32_t file = s[0], child = s[1];
	const char *program = "system/tests/posix/numbers";
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, program, strlen(program), 0,
				  RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	CHECK(radix_process_create(RADIX_STARTUP_SLOT_PROCESS, RADIX_OBJECT_KIND_PROCESS, 128,
				  child) == 0);
	CHECK(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, child, space_slot) == 0);
	// Joined once: a second join is refused.
	CHECK_STATUS(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, child, space_slot), EINVAL);
	const uint32_t shares[][2] = {
			{RADIX_STARTUP_SLOT_ROOT, RADIX_STARTUP_SLOT_ROOT},
			{RADIX_STARTUP_SLOT_LOG, RADIX_STARTUP_SLOT_LOG},
			{RADIX_STARTUP_SLOT_FD_BASE, RADIX_STARTUP_SLOT_FD_BASE},
			{RADIX_STARTUP_SLOT_FD_BASE + 1, RADIX_STARTUP_SLOT_FD_BASE + 1},
			{RADIX_STARTUP_SLOT_FD_BASE + 2, RADIX_STARTUP_SLOT_FD_BASE + 2},
			{space_slot, RADIX_STARTUP_SLOT_FD_BASE + 3},
	};
	for(size_t i = 0; i < sizeof(shares) / sizeof(shares[0]); i++)
		CHECK(radix_process_share(child, shares[i][0], shares[i][1], rights_of(shares[i][0]),
					  0) == 0);
	char *argv[] = {"numbers", "inside", NULL};
	static char block[RADIX_PROCESS_EXEC_MAX];
	size_t len = exec_block(block, program, argv);
	CHECK(radix_process_exec(child, file, block, len) == 0);
	radix_capability_delete(file);
	return child;
}

// Process 1 of the space: it is 1 there, its orphans come to it, and
// SIGKILL from inside does not reach it. Prints "ready" with the
// machine number of an orphan it adopted, and waits to be killed.
static int inside(void) {
	check_start("numbers (inside)");
	space_slot = RADIX_STARTUP_SLOT_FD_BASE + 3;
	uint64_t me = machine_of(RADIX_STARTUP_SLOT_PROCESS);
	CHECK(local_of(me) == 1);
	struct radix_number_space_info_results info;
	CHECK(radix_number_space_info(space_slot, &info) == 0);
	CHECK(info.first == me);
	// A child whose own child outlives it: the orphan comes here.
	int ready[2];
	CHECK(pipe(ready) == 0);
	pid_t child = fork();
	if(child == 0) {
		pid_t grandchild = fork();
		if(grandchild == 0) {
			close(ready[0]);
			char byte = 0;
			// Wait until the parent has ended, then say so.
			while(getppid() != (pid_t)me)
				usleep(1000);
			if(write(ready[1], &byte, 1) != 1)
				_exit(1);
			pause();
			_exit(0);
		}
		_exit(0);
	}
	close(ready[1]);
	// Its child has a number here until it is waited for.
	CHECK(local_of((uint64_t)child) >= 2);
	CHECK(waitpid(child, NULL, 0) == child);
	char byte;
	CHECK(read(ready[0], &byte, 1) == 1);
	// SIGKILL and SIGSTOP from inside do not reach process 1.
	CHECK(kill(getpid(), SIGKILL) == 0);
	CHECK(kill(getpid(), SIGSTOP) == 0);
	printf("numbers (inside): ready\n");
	fflush(stdout);
	for(;;)
		pause();
}

// A process in a space, seen from outside: its machine number, and 1
// there; its end ends every member of the space and closes it.
static void process_one(void) {
	uint32_t child = start_inside();
	uint64_t one = machine_of(child);
	struct radix_number_space_info_results info;
	// It has adopted the orphan once the space holds two processes, the
	// second numbered 3 or more: on the way there it holds process 1 and
	// the child (2), then the grandchild too, then the child's end.
	struct radix_number_pair settled[8];
	struct radix_number_space_list_results seen_list;
	for(int i = 0; i < 1000; i++) {
		CHECK(radix_number_space_list(space_slot, settled, sizeof(settled), &seen_list) == 0);
		if(seen_list.count == 2 && settled[1].number >= 3)
			break;
		usleep(10000);
	}
	CHECK(radix_number_space_info(space_slot, &info) == 0);
	CHECK(info.count == 2);
	CHECK(info.first == one);
	CHECK(local_of(one) == 1);
	// Its space, as a runtime that joins a running container takes it
	// (ADR 0634): the same space, where process 1 is 1. This process is in
	// the machine's, which is none to take, and has no host name.
	uint32_t taken[1];
	spare(taken, 1);
	CHECK(radix_process_namespace_of(RADIX_STARTUP_SLOT_PROCESS, one,
			      RADIX_NAMESPACE_KIND_NUMBERS, taken[0]) == 0);
	struct radix_number_space_local_results seen;
	CHECK(radix_number_space_local(taken[0], one, &seen) == 0 && seen.number == 1);
	radix_capability_delete(taken[0]);
	uint64_t me = machine_of(RADIX_STARTUP_SLOT_PROCESS);
	CHECK_STATUS(radix_process_namespace_of(RADIX_STARTUP_SLOT_PROCESS, me,
			     RADIX_NAMESPACE_KIND_NUMBERS, taken[0]),
			EINVAL);
	CHECK_STATUS(radix_process_namespace_of(RADIX_STARTUP_SLOT_PROCESS, one,
			     RADIX_NAMESPACE_KIND_HOST, taken[0]),
			EINVAL);
	CHECK_STATUS(radix_process_namespace_of(RADIX_STARTUP_SLOT_PROCESS, 4000000000,
			     RADIX_NAMESPACE_KIND_USERS, taken[0]),
			ESRCH);
	struct radix_number_pair pairs[8];
	struct radix_number_space_list_results list;
	CHECK(radix_number_space_list(space_slot, pairs, sizeof(pairs), &list) == 0);
	CHECK(list.count == info.count);
	CHECK(pairs[0].number == 1 && pairs[0].machine == one);
	uint64_t orphan = pairs[list.count - 1].machine;
	// From outside, SIGKILL reaches it, and its end ends the orphan too.
	CHECK(kill((pid_t)one, SIGKILL) == 0);
	int status;
	CHECK(waitpid((pid_t)one, &status, 0) == (pid_t)one);
	CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
	for(int i = 0; i < 1000 && kill((pid_t)orphan, 0) == 0; i++)
		usleep(10000);
	CHECK_ERROR(kill((pid_t)orphan, 0), ESRCH);
	// No process joins it again, as Linux's fork fails with ENOMEM.
	uint32_t s[1];
	spare(s, 1);
	CHECK(radix_process_create(RADIX_STARTUP_SLOT_PROCESS, RADIX_OBJECT_KIND_PROCESS, 128, s[0]) ==
			0);
	CHECK_STATUS(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, s[0], space_slot), ENOMEM);
	radix_capability_delete(s[0]);
	// A number the space never gave is not found.
	struct radix_number_space_machine_results machine;
	CHECK_STATUS(radix_number_space_machine(space_slot, 4000000, &machine), ENOENT);
	radix_capability_delete(child);
}

#endif

int main(int argc, char **argv) {
#ifdef RADIX_PROCESS_JOIN
	if(argc > 1 && strcmp(argv[1], "inside") == 0)
		return inside();
#else
	(void)argc;
	(void)argv;
#endif
	check_start("numbers");
	RUN(make);
	RUN(empty);
#ifdef RADIX_PROCESS_JOIN
	RUN(process_one);
#else
	printf("numbers: radix-process(2) has no join yet: a process in a space is not checked\n");
#endif
	radix_capability_delete(space_slot);
	return check_end();
}
