// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A process that confines itself (radix-process(2)'s `confine`, ADR 1400):
// every method it is refused, in the first thread and in another; what a C
// library and its program still need, which works; numbers of other
// processes, which it cannot tell from nobody's; memory that it cannot make
// executable; what the two flags keep; that nothing loosens it; and that
// others reach it as before.

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <radix/errors.h>
#include <radix/jit.h>
#include <radix/process.h>
#include <radix/startup.h>
#include <radix/syscalls.h>

#include "check.h"

#define PAGE 4096
#define SELF RADIX_STARTUP_SLOT_PROCESS

// A process there is, and a number that no process has.
static pid_t somebody;
#define NOBODY 0x3fffff

static bool is(uint64_t status, unsigned int code) {
	return RADIX_STATUS_DOMAIN(status) == RADIX_KERNEL_ERROR_DOMAIN
			&& RADIX_STATUS_CODE(status) == code;
}

static void confine(uint32_t flags) {
	CHECK(radix_process_confine(SELF, flags) == 0);
}

// Calls the method numbered `number` of radix-process(2) with no arguments,
// which a method that is refused never looks at.
static uint64_t bare(uint32_t number) {
	uint64_t arguments[10] = {SELF, RADIX_PROCESS_INTERFACE << 16 | number};
	uint64_t results[10];
	return radix_syscall(RADIX_SYSCALL_CAP_CALL, arguments, results);
}

// Whether `confine` leaves a process the method.
static bool is_left(uint32_t number) {
	switch(RADIX_PROCESS_INTERFACE << 16 | number) {
	case RADIX_PROCESS_KEEP:
	case RADIX_PROCESS_START:
	case RADIX_PROCESS_EXIT:
	case RADIX_PROCESS_INFO:
	case RADIX_PROCESS_IDS:
	case RADIX_PROCESS_SIGNAL_ACTION:
	case RADIX_PROCESS_TIMES:
	case RADIX_PROCESS_PIPE:
	case RADIX_PROCESS_POLL:
	case RADIX_PROCESS_CLOCK:
	case RADIX_PROCESS_SLOTS_USED:
	case RADIX_PROCESS_GROW:
	case RADIX_PROCESS_SIGNAL_RETURN:
	case RADIX_PROCESS_SIGNAL_MASK:
	case RADIX_PROCESS_SIGNAL_PENDING:
	case RADIX_PROCESS_SIGNAL_STACK:
	case RADIX_PROCESS_SIGNAL_SUSPEND:
	case RADIX_PROCESS_SIGNAL_WAIT:
	case RADIX_PROCESS_SIGNAL_THREAD:
	case RADIX_PROCESS_EXIT_THREAD:
	case RADIX_PROCESS_SET_THREAD_POINTER:
	case RADIX_PROCESS_THREAD_ID:
	case RADIX_PROCESS_PRIORITY:
	case RADIX_PROCESS_SCHEDULING:
	case RADIX_PROCESS_LIMITS:
	case RADIX_PROCESS_SET_THREAD_NAME:
	case RADIX_PROCESS_THREAD_NAME:
	case RADIX_PROCESS_SOCKET_PAIR:
	case RADIX_PROCESS_AFFINITY:
	case RADIX_PROCESS_IDENTITY:
	case RADIX_PROCESS_CPU_TIME:
	case RADIX_PROCESS_DATAGRAM_PAIR:
	case RADIX_PROCESS_EXIT_THREAD_WAKING:
	case RADIX_PROCESS_EVENT_COUNTER:
	case RADIX_PROCESS_TIMER_FILE:
	case RADIX_PROCESS_MEMORY_FILE:
	case RADIX_PROCESS_EVENT_QUEUE:
	case RADIX_PROCESS_CONFINE:
		return true;
	default:
		return false;
	}
}

// Methods past the last that there is count as methods of later versions.
enum { LAST = RADIX_PROCESS_CONFINE & 0xffff, BEYOND = 10 };

static void *every_other_method(void *argument) {
	(void)argument;
	for(uint32_t number = 0; number <= LAST + BEYOND; number++) {
		if(is_left(number))
			continue;
		uint64_t status = bare(number);
		if(!is(status, RADIX_KERNEL_NOT_PERMITTED)) {
			printf("confine: method %u gives %#llx\n", (unsigned int)number,
					(unsigned long long)status);
			CHECK(!"it is refused");
		}
	}
	return NULL;
}

static void refusals(void) {
	pid_t child = check_fork();
	if(!child) {
		confine(0);
		every_other_method(NULL);
		pthread_t thread;
		CHECK(pthread_create(&thread, NULL, every_other_method, NULL) == 0);
		CHECK(pthread_join(thread, NULL) == 0);
		// As a program meets them.
		CHECK_ERROR(fork(), EPERM);
		CHECK_ERROR(kill(getppid(), 0), EPERM);
		CHECK_ERROR(kill(getpid(), SIGUSR1), EPERM);
		CHECK_ERROR(setsid(), EPERM);
		CHECK_ERROR(socket(AF_UNIX, SOCK_STREAM, 0), EPERM);
		struct rlimit limit;
		CHECK(getrlimit(RLIMIT_AS, &limit) == 0);
		CHECK_ERROR(setrlimit(RLIMIT_AS, &limit), EPERM);
		check_exit_child();
	}
	CHECK_CHILD(child);
}

static volatile sig_atomic_t caught;

static void on_signal(int signal) {
	caught = signal;
}

static void *adds(void *argument) {
	CHECK(pthread_setname_np(pthread_self(), "confined") == 0);
	CHECK(setpriority(PRIO_PROCESS, 0, 5) == 0);
	*(int *)argument += 1;
	return NULL;
}

// What a program that draws a page goes on doing.
static void what_is_left(void) {
	pid_t child = check_fork();
	if(!child) {
		confine(0);
		int count = 0;
		for(int i = 0; i < 20; i++) {
			pthread_t thread;
			CHECK(pthread_create(&thread, NULL, adds, &count) == 0);
			CHECK(pthread_join(thread, NULL) == 0);
		}
		CHECK(count == 20);
		int ends[2];
		CHECK(pipe2(ends, O_CLOEXEC) == 0);
		CHECK(write(ends[1], "x", 1) == 1);
		struct pollfd ready = {.fd = ends[0], .events = POLLIN};
		CHECK(poll(&ready, 1, -1) == 1);
		CHECK(socketpair(AF_UNIX, SOCK_SEQPACKET, 0, ends) == 0);
		CHECK(send(ends[0], "abc", 3, 0) == 3);
		char got[4];
		CHECK(recv(ends[1], got, sizeof(got), 0) == 3);
		int memory = memfd_create("confined", MFD_CLOEXEC);
		CHECK(memory >= 0 && ftruncate(memory, PAGE) == 0);
		char *shared = mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_SHARED, memory, 0);
		CHECK(shared != MAP_FAILED && (shared[0] = 1));
		struct sigaction action = {.sa_handler = on_signal};
		CHECK(sigaction(SIGUSR1, &action, NULL) == 0);
		CHECK(pthread_kill(pthread_self(), SIGUSR1) == 0 && caught == SIGUSR1);
		struct timespec now, nap = {.tv_nsec = 1000000};
		CHECK(clock_gettime(CLOCK_THREAD_CPUTIME_ID, &now) == 0);
		CHECK(nanosleep(&nap, NULL) == 0);
		char *block = malloc(8 << 20);
		CHECK(block);
		memset(block, 1, 8 << 20);
		free(block);
		CHECK(getpid() == gettid() && getppid() > 0);
		check_exit_child();
	}
	CHECK_CHILD(child);
}

// A number of somebody's gives the same answer as one of nobody's.
static void numbers(void) {
	pid_t child = check_fork();
	if(!child) {
		int ends[2];
		CHECK(pipe(ends) == 0);
		confine(0);
		pid_t others[] = {somebody, NOBODY};
		for(int i = 0; i < 2; i++) {
			pid_t other = others[i];
			CHECK_ERROR(getpgid(other), ESRCH);
			CHECK_ERROR(getsid(other), ESRCH);
			CHECK_ERROR(setpriority(PRIO_PROCESS, (id_t)other, 1), ESRCH);
			CHECK_ERROR(setpriority(PRIO_PGRP, (id_t)other, 1), ESRCH);
			struct radix_process_cpu_time_results time;
			CHECK(is(radix_process_cpu_time(SELF, (uint64_t)other, true, &time),
					RADIX_KERNEL_NO_SUCH_PROCESS));
			CHECK(is(radix_process_signal_thread(SELF, (uint64_t)other, SIGKILL),
					RADIX_KERNEL_NO_SUCH_PROCESS));
			// A file signals its owner.
			CHECK_ERROR(fcntl(ends[0], F_SETOWN, other), ESRCH);
			CHECK_ERROR(fcntl(ends[0], F_SETOWN, -other), ESRCH);
		}
		CHECK_ERROR(setpriority(PRIO_USER, 0, 1), ESRCH);
		CHECK(fcntl(ends[0], F_SETOWN, getpid()) == 0);
		CHECK(getpgid(getpid()) == getpgid(0));
		check_exit_child();
	}
	CHECK_CHILD(child);
}

// A function that returns 42.
static const unsigned char CODE[] = {0xb8, 0x2a, 0, 0, 0, 0xc3};

// Private memory with `CODE` in it that has yet to be made executable.
static void *written(void) {
	void *page = mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(page != MAP_FAILED);
	memcpy(page, CODE, sizeof(CODE));
	return page;
}

static void code(void) {
	void *before = written();
	CHECK(mprotect(before, PAGE, PROT_READ | PROT_EXEC) == 0);
	int file = memfd_create("code", MFD_CLOEXEC);
	CHECK(file >= 0 && write(file, CODE, sizeof(CODE)) == sizeof(CODE));
	for(int keep = 0; keep < 2; keep++) {
		pid_t child = check_fork();
		if(!child) {
			confine(keep ? RADIX_CONFINE_FLAGS_KEEP_CODE : 0);
			// What was code is.
			CHECK(((int (*)(void))before)() == 42);
			void *page = written();
			if(keep) {
				CHECK(mprotect(page, PAGE, PROT_READ | PROT_EXEC) == 0);
				CHECK(((int (*)(void))page)() == 42);
			} else {
				CHECK_ERROR(mprotect(page, PAGE, PROT_READ | PROT_EXEC), EPERM);
				CHECK_ERROR(mprotect(before, PAGE, PROT_READ | PROT_EXEC), EPERM);
				CHECK_ERROR(mmap(NULL, PAGE, PROT_READ | PROT_EXEC,
						MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), EPERM);
				CHECK_ERROR(mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_PRIVATE, file, 0),
						EPERM);
				CHECK_ERROR(mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_SHARED, file, 0),
						EPERM);
			}
			check_exit_child();
		}
		CHECK_CHILD(child);
	}
	CHECK(close(file) == 0);
	CHECK(munmap(before, PAGE) == 0);
}

static void sockets(void) {
	pid_t child = check_fork();
	if(!child) {
		confine(RADIX_CONFINE_FLAGS_KEEP_SOCKETS);
		int stream = socket(AF_UNIX, SOCK_STREAM, 0);
		CHECK(stream >= 0 && close(stream) == 0);
		CHECK_ERROR(fork(), EPERM);
		// Less can be kept later, and never more.
		confine(RADIX_CONFINE_FLAGS_KEEP_CODE);
		CHECK_ERROR(socket(AF_UNIX, SOCK_STREAM, 0), EPERM);
		CHECK_ERROR(mprotect(written(), PAGE, PROT_READ | PROT_EXEC), EPERM);
		confine(RADIX_CONFINE_FLAGS_KEEP_CODE | RADIX_CONFINE_FLAGS_KEEP_SOCKETS);
		CHECK_ERROR(socket(AF_UNIX, SOCK_STREAM, 0), EPERM);
		CHECK_ERROR(mprotect(written(), PAGE, PROT_READ | PROT_EXEC), EPERM);
		CHECK(is(radix_process_confine(SELF, 1u << 2), RADIX_KERNEL_INVALID_ARGUMENT));
		check_exit_child();
	}
	CHECK_CHILD(child);
}

// Its parent watches, stops and ends it as before.
static void from_outside(void) {
	int ends[2];
	CHECK(pipe(ends) == 0);
	pid_t child = check_fork();
	if(!child) {
		confine(RADIX_CONFINE_FLAGS_KEEP_CODE);
		CHECK(write(ends[1], "x", 1) == 1);
		for(;;)
			pause();
	}
	char got;
	CHECK(read(ends[0], &got, 1) == 1);
	char path[64], status[4096];
	snprintf(path, sizeof(path), "/processes/%d/status", (int)child);
	int file = open(path, O_RDONLY);
	ssize_t length = read(file, status, sizeof(status) - 1);
	CHECK(file >= 0 && length > 0);
	status[length > 0 ? length : 0] = '\0';
	CHECK(strstr(status, "\nconfined: keep-code\n"));
	CHECK(close(file) == 0);
	CHECK(getpgid(child) == getpgid(0));
	CHECK(kill(child, SIGSTOP) == 0);
	int how;
	CHECK(waitpid(child, &how, WUNTRACED) == child && WIFSTOPPED(how));
	CHECK(kill(child, SIGKILL) == 0);
	how = check_wait(child);
	CHECK(WIFSIGNALED(how) && WTERMSIG(how) == SIGKILL);
	CHECK(close(ends[0]) == 0 && close(ends[1]) == 0);
}

int main(void) {
	check_start("confine");
	somebody = getpid();
	RUN(refusals);
	RUN(what_is_left);
	RUN(numbers);
	RUN(code);
	RUN(sockets);
	RUN(from_outside);
	return check_end();
}
