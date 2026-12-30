// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A process that confines itself (radix-process(2)'s `confine`, ADR 1400):
// every method it is refused, in the first thread and in another; what a C
// library and its program still need, which works, with a directory it was
// handed and no root too; numbers of other processes, which it cannot tell
// from nobody's; memory that it cannot make
// executable, whether asked to its face, in a race, through a second way to
// write what runs or by growing what runs; what the two flags keep; a
// terminal, by which it signals nobody; that nothing loosens it; and that
// others reach it as before.

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <sys/ioctl.h>
#include <sys/ipc.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <termios.h>
#include <radix/address_space.h>
#include <radix/capability.h>
#include <radix/errors.h>
#include <radix/jit.h>
#include <radix/process.h>
#include <radix/startup.h>
#include <radix/syscalls.h>

#include "check.h"

#ifndef F_SEAL_FUTURE_WRITE
#define F_SEAL_FUTURE_WRITE 0x10
#endif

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

static _Atomic int confined;

static void *waits_then_tries(void *argument) {
	while(!atomic_load(&confined))
		sched_yield();
	return every_other_method(argument);
}

// A thread that ran before is as confined as the one that called.
static void every_thread(void) {
	pid_t child = check_fork();
	if(!child) {
		pthread_t thread;
		CHECK(pthread_create(&thread, NULL, waits_then_tries, NULL) == 0);
		confine(0);
		atomic_store(&confined, 1);
		CHECK(pthread_join(thread, NULL) == 0);
		check_exit_child();
	}
	CHECK_CHILD(child);
}

// A slot that is empty in this process and its children: a descriptor's,
// past those that the test has open at once.
enum { SPARE = RADIX_STARTUP_SLOT_FD_BASE + 100 };

// Puts a second capability to this process in `SPARE`, which a child gets a
// copy of, as it does not of the first. The process has as many slots as its
// descriptors needed until now, so it asks for that one.
static void name_itself(void) {
	struct radix_capability_info_results info;
	struct radix_process_grow_results grown;
	CHECK(radix_process_grow(SELF, SPARE + 1, &grown) == 0);
	CHECK(radix_capability_info(SELF, &info) == 0);
	CHECK(radix_capability_derive(SELF, SPARE, info.rights, 0) == 0);
}

// Holds a capability to another process, its parent's, and gets no further.
static void another_process(void) {
	name_itself();
	pid_t child = check_fork();
	if(!child) {
		struct radix_process_info_results info;
		CHECK(radix_process_info(SPARE, &info) == 0);
		confine(0);
		CHECK(is(radix_process_info(SPARE, &info), RADIX_KERNEL_NOT_PERMITTED));
		CHECK(is(radix_process_exit(SPARE, 1), RADIX_KERNEL_NOT_PERMITTED));
		CHECK(radix_process_info(SELF, &info) == 0);
		check_exit_child();
	}
	CHECK_CHILD(child);
	CHECK(radix_capability_delete(SPARE) == 0);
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
			// Whose a file's signals are.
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

// The C library has no mremap(2) of its own: the call it would make, whose
// status is 0 with the mapping in `*moved`.
static uint64_t remap(void *from, size_t size, size_t new_size, uint32_t flags, void *to,
		void **moved) {
	struct radix_address_space_remap_results results = {0};
	uint64_t status = radix_address_space_remap(RADIX_STARTUP_SLOT_SPACE, (uint64_t)from, size,
			new_size, flags, (uint64_t)to, &results);
	*moved = (void *)results.address;
	return status;
}

// Whether `remap` is refused as something that makes code.
static bool is_refused(void *from, size_t size, size_t new_size, uint32_t flags) {
	void *moved;
	return is(remap(from, size, new_size, flags, NULL, &moved), RADIX_KERNEL_NOT_PERMITTED);
}

static bool is_busy(void) {
	return is(radix_process_confine(SELF, 0), RADIX_KERNEL_BUSY);
}

// While what runs can still be written another way, it is not confined.
static void another_way_to_write(void) {
	pid_t child = check_fork();
	if(!child) {
		int file = memfd_create("alias", MFD_CLOEXEC | MFD_ALLOW_SEALING);
		CHECK(file >= 0 && write(file, CODE, sizeof(CODE)) == sizeof(CODE));
		void *shared = mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_SHARED, file, 0);
		CHECK(shared != MAP_FAILED);
		CHECK(is_busy());
		// Nothing changed.
		pid_t other = check_fork();
		if(!other)
			check_exit_child();
		CHECK_CHILD(other);
		// Once nobody can write it, it may run. A seal that lets who maps
		// it go on writing is not enough.
		CHECK(munmap(shared, PAGE) == 0);
		CHECK(fcntl(file, F_ADD_SEALS, F_SEAL_FUTURE_WRITE) == 0);
		shared = mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_SHARED, file, 0);
		CHECK(shared != MAP_FAILED);
		CHECK(is_busy());
		CHECK(munmap(shared, PAGE) == 0);
		// Nor is a mapping of its own: a page of it that is not there yet
		// comes from the file as it is by then.
		void *own = mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_PRIVATE, file, 0);
		CHECK(own != MAP_FAILED);
		CHECK(is_busy());
		CHECK(fcntl(file, F_ADD_SEALS, F_SEAL_WRITE) == 0);
		shared = mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_SHARED, file, 0);
		CHECK(shared != MAP_FAILED);
		// A segment, which nothing seals.
		int segment = shmget(IPC_PRIVATE, PAGE, IPC_CREAT | 0700);
		CHECK(segment >= 0);
		void *attached = shmat(segment, NULL, SHM_RDONLY);
		CHECK(attached != (void *)-1 && shmctl(segment, IPC_RMID, NULL) == 0);
		CHECK(mprotect(attached, PAGE, PROT_READ | PROT_EXEC) == 0);
		CHECK(is_busy());
		CHECK(shmdt(attached) == 0);
		confine(0);
		CHECK(((int (*)(void))shared)() == 42);
		CHECK(((int (*)(void))own)() == 42);
		CHECK_ERROR(write(file, CODE, 1), EPERM);
		CHECK(is_refused(shared, 0, PAGE, RADIX_REMAP_FLAGS_MAY_MOVE));
		check_exit_child();
	}
	CHECK_CHILD(child);
}

// What runs may move, and shrink, and neither grow nor be mapped twice.
static void growth(void) {
	int file = memfd_create("growth", MFD_CLOEXEC | MFD_ALLOW_SEALING);
	CHECK(file >= 0 && ftruncate(file, 4 * PAGE) == 0);
	CHECK(fcntl(file, F_ADD_SEALS, F_SEAL_WRITE) == 0);
	for(int private = 0; private < 2; private++) {
		pid_t child = check_fork();
		if(!child) {
			int how = private ? MAP_PRIVATE : MAP_SHARED;
			char *page = mmap(NULL, 2 * PAGE, PROT_READ | PROT_EXEC, how, file, 0);
			char *bare = mmap(NULL, PAGE, PROT_READ | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS,
					-1, 0);
			CHECK(page != MAP_FAILED && bare != MAP_FAILED);
			confine(0);
			char *place = mmap(NULL, PAGE, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
			CHECK(place != MAP_FAILED);
			void *moved;
			CHECK(is_refused(page, 2 * PAGE, 3 * PAGE, RADIX_REMAP_FLAGS_MAY_MOVE));
			CHECK(is_refused(page, 2 * PAGE, 3 * PAGE, 0));
			// The old place would fill again, from the file or with zeros.
			uint32_t twice = RADIX_REMAP_FLAGS_MAY_MOVE | RADIX_REMAP_FLAGS_KEEP_OLD;
			CHECK(is_refused(page, 2 * PAGE, 2 * PAGE, twice));
			CHECK(is_refused(bare, PAGE, PAGE, twice));
			CHECK(remap(page, 2 * PAGE, PAGE, 0, NULL, &moved) == 0 && moved == page);
			CHECK(remap(page, PAGE, PAGE,
					RADIX_REMAP_FLAGS_MAY_MOVE | RADIX_REMAP_FLAGS_FIXED, place, &moved) == 0);
			CHECK(moved == place);
			// What does not run grows, and leaves its old place, as before.
			char *data = mmap(NULL, PAGE, PROT_READ | PROT_WRITE,
					MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
			CHECK(data != MAP_FAILED);
			CHECK(remap(data, PAGE, 2 * PAGE, RADIX_REMAP_FLAGS_MAY_MOVE, NULL, &moved) == 0);
			CHECK(remap(moved, PAGE, PAGE, twice, NULL, &moved) == 0);
			check_exit_child();
		}
		CHECK_CHILD(child);
	}
	CHECK(close(file) == 0);
}

// Lets the caller have memory that is writable and executable: a child of
// its, which holds a capability to it, gives it memory.jit. Whether the
// test holds what that takes, as the boot test's `--jit` has it.
static bool take_jit(void) {
	struct radix_capability_info_results info;
	bool holds = !radix_capability_info(RADIX_STARTUP_SLOT_JIT, &info);
	CHECK(holds && "the jit capability is held");
	if(!holds)
		return false;
	name_itself();
	pid_t child = check_fork();
	if(!child) {
		CHECK(radix_jit_allow(RADIX_STARTUP_SLOT_JIT, SPARE) == 0);
		check_exit_child();
	}
	CHECK_CHILD(child);
	CHECK(radix_capability_delete(SPARE) == 0);
	return true;
}

#define BOTH (PROT_READ | PROT_WRITE | PROT_EXEC)

static void *map_both(size_t size) {
	return mmap(NULL, size, BOTH, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
}

static void writable_code(void) {
	pid_t child = check_fork();
	if(!child) {
		if(!take_jit())
			check_exit_child();
		// A page of three, which is a mapping of its own from then on.
		char *pages = mmap(NULL, 3 * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS,
				-1, 0);
		CHECK(pages != MAP_FAILED && mprotect(pages + PAGE, PAGE, BOTH) == 0);
		CHECK(is_busy());
		char status[4096];
		char path[64];
		snprintf(path, sizeof(path), "/processes/%d/status", (int)getpid());
		int file = open(path, O_RDONLY);
		ssize_t length = read(file, status, sizeof(status) - 1);
		CHECK(length > 0);
		status[length > 0 ? length : 0] = '\0';
		CHECK(strstr(status, "\nconfined: no\n"));
		CHECK(close(file) == 0);
		// To keep the making of code is to keep this too.
		pid_t keeps = check_fork();
		if(!keeps) {
			confine(RADIX_CONFINE_FLAGS_KEEP_CODE);
			void *more = map_both(PAGE);
			CHECK(more != MAP_FAILED);
			CHECK(is_busy());
			check_exit_child();
		}
		CHECK_CHILD(keeps);
		CHECK(mprotect(pages + PAGE, PAGE, PROT_READ | PROT_EXEC) == 0);
		confine(0);
		CHECK_ERROR(map_both(PAGE), EPERM);
		CHECK_ERROR(mprotect(pages + PAGE, PAGE, BOTH), EPERM);
		CHECK_ERROR(mprotect(pages, PAGE, BOTH), EPERM);
		check_exit_child();
	}
	CHECK_CHILD(child);
}

static _Atomic int racing, closed;

static void *makes_writable_code(void *argument) {
	(void)argument;
	atomic_store(&racing, 1);
	for(;;) {
		void *page = map_both(PAGE);
		if(page == MAP_FAILED)
			break;
		// While the page is there, `confine` does not succeed, or it missed
		// it. Most of the time goes by here, for it to try.
		for(int i = 0; i < 50; i++) {
			CHECK(!atomic_load(&closed));
			sched_yield();
		}
		if(munmap(page, PAGE))
			break;
	}
	return NULL;
}

// A thread that makes such pages all the while has none once this process is
// confined. What keeps the two apart is the kernel's lock. A kernel without it
// fails here only by chance, more surely the longer it takes between its look
// and the change.
static void race(void) {
	for(int turn = 0; turn < 40; turn++) {
		pid_t child = check_fork();
		if(!child) {
			if(!take_jit())
				check_exit_child();
			pthread_t thread;
			CHECK(pthread_create(&thread, NULL, makes_writable_code, NULL) == 0);
			while(!atomic_load(&racing))
				sched_yield();
			int tries = 0;
			while(is_busy() && ++tries < 1000000)
				;
			atomic_store(&closed, 1);
			CHECK(tries < 1000000);
			// The thread's next page is refused, which ends it.
			CHECK(pthread_join(thread, NULL) == 0);
			// It holds the root still, and opens files by it.
			char path[64];
			snprintf(path, sizeof(path), "/processes/%d/maps", (int)getpid());
			FILE *maps = fopen(path, "r");
			CHECK(maps);
			char line[512];
			while(maps && fgets(line, sizeof(line), maps))
				CHECK(!strstr(line, " rwx"));
			check_exit_child();
		}
		CHECK_CHILD(child);
	}
}

// Its controlling terminal shows what it writes; it neither changes it nor
// signals its group by it.
static void terminal(void) {
	pid_t child = check_fork();
	if(!child) {
		CHECK(setsid() > 0);
		int master = posix_openpt(O_RDWR | O_NOCTTY);
		CHECK(master >= 0 && grantpt(master) == 0 && unlockpt(master) == 0);
		int side = open(ptsname(master), O_RDWR);
		CHECK(side >= 0 && tcgetpgrp(side) == getpgid(0));
		struct winsize size = {.ws_row = 5, .ws_col = 6};
		struct termios settings;
		// What a background group writes stops it, as what it reads does.
		CHECK(tcgetattr(side, &settings) == 0);
		settings.c_lflag |= TOSTOP;
		CHECK(tcsetattr(side, TCSANOW, &settings) == 0);
		pid_t background = check_fork();
		if(!background) {
			// A background group of two, whose other member would stop too.
			CHECK(setpgid(0, 0) == 0);
			pid_t beside = check_fork();
			if(!beside) {
				for(;;)
					pause();
			}
			pid_t reads = check_fork();
			if(!reads) {
				confine(0);
				char got;
				CHECK_ERROR(read(side, &got, 1), EIO);
				CHECK_ERROR(write(side, "x", 1), EIO);
				check_exit_child();
			}
			CHECK_CHILD(reads);
			int how;
			CHECK(waitpid(beside, &how, WNOHANG | WUNTRACED) == 0);
			CHECK(kill(beside, SIGKILL) == 0);
			check_wait(beside);
			check_exit_child();
		}
		CHECK_CHILD(background);
		confine(0);
		CHECK(isatty(side) && tcgetattr(side, &settings) == 0);
		CHECK(write(side, "shown", 5) == 5);
		char got[8];
		CHECK(read(master, got, sizeof(got)) == 5);
		// The interrupt, quit and suspend characters, which would end or stop
		// this very process.
		CHECK(write(master, "\x03\x1c\x1a", 3) == 3);
		CHECK_ERROR(ioctl(side, TIOCSWINSZ, &size), EPERM);
		CHECK_ERROR(ioctl(master, TIOCSWINSZ, &size), EPERM);
		CHECK_ERROR(tcsetattr(side, TCSANOW, &settings), EPERM);
		CHECK_ERROR(tcsetpgrp(side, somebody), EPERM);
		CHECK_ERROR(tcsetpgrp(side, NOBODY), EPERM);
		CHECK_ERROR(tcgetpgrp(side), EPERM);
		CHECK_ERROR(ioctl(side, TIOCNOTTY), EPERM);
		check_exit_child();
	}
	CHECK_CHILD(child);
}

static void sockets(void) {
	pid_t child = check_fork();
	if(!child) {
		confine(RADIX_CONFINE_FLAGS_KEEP_SOCKETS);
		int stream = socket(AF_UNIX, SOCK_STREAM, 0);
		CHECK(stream >= 0 && close(stream) == 0);
		int datagrams = socket(AF_UNIX, SOCK_DGRAM, 0);
		CHECK(datagrams >= 0 && close(datagrams) == 0);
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

// The path of `name` beneath the directory that descriptor `dir` holds.
static const char *within(int dir, const char *name) {
	static char paths[2][64];
	static int next;
	char *path = paths[next++ % 2];
	snprintf(path, sizeof(paths[0]), "/devices/fd/%d/%s", dir, name);
	return path;
}

// A process that has let go of its root finds a file in a directory that it
// was handed, by a path from the directory's descriptor, and by no other.
static void handed_directory(void) {
	CHECK(mkdir("/tmp/handed", 0755) == 0);
	CHECK(symlink("/tmp/beside", "/tmp/handed/there") == 0);
	int beside = open("/tmp/beside", O_WRONLY | O_CREAT, 0644);
	CHECK(beside >= 0 && close(beside) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		int dir = open("/tmp/handed", O_RDONLY | O_DIRECTORY);
		CHECK(dir >= 0 && radix_capability_delete(RADIX_STARTUP_SLOT_ROOT) == 0);
		confine(0);
		char path[64], real[PATH_MAX];
		snprintf(path, sizeof(path), "/devices/fd/%d/kept", dir);
		FILE *file = fopen(path, "w");
		CHECK(file && fputs("kept", file) >= 0 && fclose(file) == 0);
		struct stat st;
		CHECK(stat(path, &st) == 0 && st.st_size == 4);
		CHECK(realpath(path, real) && !strcmp(real, path));
		CHECK_ERROR(stat("/tmp/handed/kept", &st), ENOENT);
		CHECK_ERROR(access("/", F_OK), ENOENT);
		CHECK_ERROR(open("kept", O_RDONLY), ENOENT);
		CHECK_ERROR(rename(path, "/tmp/kept"), ENOENT);
		// Nor does one lead out of the directory: not by `..`, not by a
		// link of the directory's own making, and not by a link that was
		// there.
		CHECK(mkdir(within(dir, "sub"), 0755) == 0);
		CHECK_ERROR(stat(within(dir, ".."), &st), EXDEV);
		CHECK_ERROR(stat(within(dir, "sub/../../beside"), &st), EXDEV);
		CHECK_ERROR(open(within(dir, "../beside"), O_RDWR | O_CREAT, 0644), EXDEV);
		CHECK(symlink("/tmp/beside", within(dir, "absolute")) == 0);
		CHECK_ERROR(open(within(dir, "absolute"), O_RDONLY), EXDEV);
		CHECK(symlink("../beside", within(dir, "relative")) == 0);
		CHECK_ERROR(open(within(dir, "relative"), O_RDONLY), EXDEV);
		CHECK_ERROR(open(within(dir, "there"), O_RDONLY), EXDEV);
		CHECK_ERROR(link(within(dir, "../beside"), within(dir, "taken")), EXDEV);
		CHECK(chdir(within(dir, "")) == -1);
		CHECK_ERROR(openat(dir, "../beside", O_RDONLY), EXDEV);
		// Within it, both work.
		CHECK(stat(within(dir, "sub/../kept"), &st) == 0);
		CHECK(symlink("sub/../kept", within(dir, "inside")) == 0);
		CHECK(stat(within(dir, "inside"), &st) == 0 && st.st_size == 4);
		CHECK(unlink(within(dir, "inside")) == 0);
		check_exit_child();
	}
	CHECK_CHILD(pid);
	CHECK(unlink("/tmp/handed/kept") == 0 && rmdir("/tmp/handed/sub") == 0);
	CHECK(unlink("/tmp/handed/absolute") == 0 && unlink("/tmp/handed/relative") == 0);
	CHECK(unlink("/tmp/handed/there") == 0 && rmdir("/tmp/handed") == 0);
	CHECK(unlink("/tmp/beside") == 0);
}

int main(void) {
	check_start("confine");
	somebody = getpid();
	RUN(refusals);
	RUN(every_thread);
	RUN(another_process);
	RUN(what_is_left);
	RUN(handed_directory);
	RUN(numbers);
	RUN(code);
	RUN(another_way_to_write);
	RUN(growth);
	RUN(writable_code);
	RUN(race);
	RUN(terminal);
	RUN(sockets);
	RUN(from_outside);
	return check_end();
}
