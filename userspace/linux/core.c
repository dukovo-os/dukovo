// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a static Linux program relies on, asked of the system through the
// calls themselves: threads from the C library and from a raw clone, the
// process calls, the working directory, the memory calls, directories and
// file status, signals that interrupt a blocked read, interval timers,
// POSIX timers, relative sleeps that keep their end across a stop, futexes
// with absolute timeouts, bit sets, requeues and wake-ops, robust futex
// lists, what an unprivileged program may not do, the descriptor and
// identity rules, descriptors made by several threads at once, a
// pseudo-terminal's settings and speeds, waits on thousands of descriptors,
// vectored reads and writes, sendfile, fallocate, a descriptor's owner,
// getcpu, the vDSO, a PID namespace's numbers, sequenced packet sockets, a
// Unix socket's peer as a program in namespaces of its own reads it, the
// interface requests of ioctl, System V shared memory and semaphores, the
// namespace links of /proc/self/ns, user namespaces and their maps, unshare
// and setns of every kind, a child that is process 1 of a new PID
// namespace, bind mounts in a mount namespace of the program's own, and a
// container's credentials, users, host name and seccomp profile.
// Where a C library would hide a call's own rules (the raw clone, brk,
// getcwd, getdents64, statx, futex, the interval timers), the program
// makes the call itself, so that it is the system's answer that is checked.
//
// Each case prints one line, `linux-core: <case> ok`, or says what failed
// and with which errno, or `linux-core: <case> skip (<why>)` when the case
// has nothing to run on. The program ends with `linux-core: all <N> passed`
// and exits with 0, or exits with 1 after saying how many cases failed.
//
// It passes on a Linux machine, which is how its expectations are known to
// be Linux's: ob builds it with glibc and with musl and the `linux-programs`
// boot test runs both on Dukovo, where it runs under the Linux
// personality (ADR 0610). Where Dukovo is known to answer otherwise for
// now, the case says so and tests what each system promises.
//
//   linux-core [--native PROGRAM] [--native-pwd PROGRAM] [--started-in DIR]
//              [--no-files] [CASE...]
//
// With case names it runs only those; `credentials`, `users`, `uts`,
// `exec_filter` and `memory_full` run only when named, in a container.
// `--native` names a program of the Dukovo system that exits with 0 when
// run without arguments, and `--native-pwd` one that prints its working
// directory when given `-P` (the cases exec_native and native_cwd have
// nothing to run without them); `--started-in` names the directory the shell
// that started this program was in (the case started_in); `--no-files` makes
// no directory of files for the run, as `exec_filter` and `memory_full`
// need under a profile that refuses mkdir. `--exit N`, `--cwd` and
// `--runs-as=USER:EFFECTIVE:SECURE` are what the program runs itself with:
// exit with N at once, print the working directory, and exit with 0 if it
// was started as those users and AT_SECURE; `--unread` has it exit with 0
// if it may not read the file it runs from.

#include <errno.h>
#include <dirent.h>
#include <elf.h>
#include <fcntl.h>
#include <ftw.h>
#include <limits.h>
#include <net/if.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <setjmp.h>
#include <signal.h>
#include <stddef.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/auxv.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/select.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/sendfile.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/epoll.h>
#include <sys/ioctl.h>
#include <sys/ipc.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/types.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <sys/utsname.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

// The kernel's own numbers for the futex operations, which the C libraries'
// headers do not all carry (musl's has no linux/futex.h at all).
#define FUTEX_WAIT 0
#define FUTEX_WAKE 1
#define FUTEX_REQUEUE 3
#define FUTEX_CMP_REQUEUE 4
#define FUTEX_WAKE_OP 5
#define FUTEX_WAIT_BITSET 9
#define FUTEX_WAKE_BITSET 10
#define FUTEX_PRIVATE_FLAG 128
#define FUTEX_CLOCK_REALTIME 256
#define FUTEX_BITSET_MATCH_ANY 0xffffffffU
#define FUTEX_OP_SET 0
#define FUTEX_OP_ADD 1
#define FUTEX_OP_OR 2
#define FUTEX_OP_OPARG_SHIFT 8
#define FUTEX_OP_CMP_EQ 0
#define FUTEX_OP_CMP_GT 4
#define FUTEX_OP(op, oparg, cmp, cmparg) \
	((((unsigned)(op) & 0xf) << 28) | (((unsigned)(cmp) & 0xf) << 24) | \
			(((unsigned)(oparg) & 0xfff) << 12) | ((unsigned)(cmparg) & 0xfff))
#define FUTEX_WAITERS 0x80000000U
#define FUTEX_OWNER_DIED 0x40000000U

// The kernel's statx record, as linux/stat.h has it: the C libraries' own
// headers have it only in newer releases, and the call's layout is what the
// case checks.
struct linux_statx_timestamp {
	int64_t tv_sec;
	uint32_t tv_nsec;
	int32_t reserved;
};

struct linux_statx {
	uint32_t stx_mask;
	uint32_t stx_blksize;
	uint64_t stx_attributes;
	uint32_t stx_nlink;
	uint32_t stx_uid;
	uint32_t stx_gid;
	uint16_t stx_mode;
	uint16_t spare0;
	uint64_t stx_ino;
	uint64_t stx_size;
	uint64_t stx_blocks;
	uint64_t stx_attributes_mask;
	struct linux_statx_timestamp stx_atime, stx_btime, stx_ctime, stx_mtime;
	uint32_t stx_rdev_major, stx_rdev_minor, stx_dev_major, stx_dev_minor;
	uint64_t stx_mnt_id;
	uint32_t stx_dio_mem_align, stx_dio_offset_align;
	uint64_t spare3[12];
};

_Static_assert(sizeof(struct linux_statx) == 256, "the statx record is 256 bytes");

#define LINUX_STATX_BASIC_STATS 0x7ffU

#ifndef SYS_io_uring_setup
#define SYS_io_uring_setup 425
#endif
#ifndef ARCH_SET_FS
#define ARCH_SET_FS 0x1002
#define ARCH_GET_FS 0x1003
#endif

#define SOURCE "core.c"
#define PAGE 4096UL

// The longest a case may take before the watchdog ends the program: a
// case that waits for something that never comes must fail by name, not
// hold the boot test for its whole time.
#define CASE_LIMIT_SECONDS 30

// The name of the case that runs, which every line it prints starts with,
// how many checks of it failed, and whether it had nothing to run on.
static const char *volatile case_name = "";
static int case_failures;
static int case_skipped;

// Whether the system says it is Dukovo, in its release and version: a few
// answers are known to differ there for now.
static int on_dukovo;

// The options of the program (see the top of this file).
static const char *native_program;
static const char *native_pwd_program;
static const char *started_in;

// Whether the run makes no directory of files (--no-files).
static int no_files;

// This program's path and the directory it started in, for the cases that
// run it again or come back to where they began.
static char self_path[2 * PATH_MAX];
static char start_dir[PATH_MAX];

// The directory this run's files are in.
static char scratch[256];

// When the running case began, in nanoseconds on the monotonic clock; 0
// between cases.
static atomic_llong case_started;

// Says that a check failed, with its line and the errno it saw, and counts it.
static void check_failed(int line, const char *what, int error) {
	printf("linux-core: %s: FAILED: " SOURCE ":%d: %s (errno %d: %s)\n", case_name, line, what,
			error, strerror(error));
	fflush(stdout);
	case_failures++;
}

// Checks that `condition` holds; if not, says so, with errno as the
// condition left it (the error of the call in it, if one failed).
#define CHECK(condition) \
	do { \
		int check_ok_ = !!(condition); \
		int check_errno_ = errno; \
		if(!check_ok_) \
			check_failed(__LINE__, #condition, check_errno_); \
	} while(0)

// Checks that `call` failed with -1 and errno `error`.
#define CHECK_ERROR(call, error) \
	do { \
		errno = 0; \
		long check_result_ = (long)(call); \
		int check_errno_ = errno; \
		if(check_result_ != -1 || check_errno_ != (error)) \
			check_failed(__LINE__, #call " fails with " #error, check_errno_); \
	} while(0)

// Checks that child `pid` ended by exiting with `code`.
#define CHECK_EXITED(pid, code) \
	do { \
		int check_status_ = wait_raw(pid); \
		CHECK(WIFEXITED(check_status_) && WEXITSTATUS(check_status_) == (code)); \
	} while(0)

// Says something about the running case that is no failure.
static void note(const char *text) {
	printf("linux-core: %s: %s\n", case_name, text);
	fflush(stdout);
}

// Fails the running case, saying `what` is wrong.
#define FAIL(what) check_failed(__LINE__, what, errno)

// Says that the running case has nothing to run on.
static void skip(const char *why) {
	printf("linux-core: %s skip (%s)\n", case_name, why);
	fflush(stdout);
	case_skipped = 1;
}

// Nanoseconds on `clock`.
static long long now_ns(clockid_t clock) {
	struct timespec now;
	clock_gettime(clock, &now);
	return (long long)now.tv_sec * 1000000000LL + now.tv_nsec;
}

// `ns` nanoseconds as the absolute time a futex call takes, on the clock they
// were read from.
static struct timespec timespec_of(long long ns) {
	struct timespec at = {(time_t)(ns / 1000000000LL), (long)(ns % 1000000000LL)};
	return at;
}

// Sleeps for `ms` milliseconds, however often a signal cuts it short.
static void sleep_ms(long ms) {
	struct timespec left = {ms / 1000, (ms % 1000) * 1000000L};
	while(nanosleep(&left, &left) < 0 && errno == EINTR) {
	}
}

// Waits for child `pid` with the raw wait4 call, which also fills in the
// child's resource usage, and returns its wait status, or -1 if waiting
// fails.
static int wait_raw(pid_t pid) {
	int status = 0;
	struct rusage usage;
	long got;
	do {
		got = syscall(SYS_wait4, (long)pid, &status, 0L, &usage);
	} while(got < 0 && errno == EINTR);
	if(got != pid) {
		check_failed(__LINE__, "wait4 returned the child", errno);
		return -1;
	}
	return status;
}

// Runs `body` in a child process that ends with 1 if a check of it failed
// (it says which, with the case's name): what a case does to the
// namespaces of its process is no concern of the cases after it.
static void in_child(void (*body)(void)) {
	fflush(stdout);
	pid_t child = fork();
	if(child == 0) {
		case_failures = 0;
		body();
		fflush(stdout);
		_exit(case_failures ? 1 : 0);
	}
	CHECK(child > 0);
	if(child > 0)
		CHECK_EXITED(child, 0);
}

// The path of `name` in this run's directory, in `buffer`.
static const char *in_scratch(char *buffer, size_t size, const char *name) {
	snprintf(buffer, size, "%s/%s", scratch, name);
	return buffer;
}

// Makes the directory `name` in this run's directory and returns its path
// in `buffer`.
static const char *make_directory(char *buffer, size_t size, const char *name) {
	in_scratch(buffer, size, name);
	CHECK(mkdir(buffer, 0755) == 0);
	return buffer;
}

// Makes the file `path` with `length` bytes of `fill` and mode `mode`.
static void make_file(const char *path, size_t length, char fill, mode_t mode) {
	int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, mode);
	CHECK(fd >= 0);
	if(fd < 0)
		return;
	CHECK(fchmod(fd, mode) == 0);
	char chunk[512];
	memset(chunk, fill, sizeof(chunk));
	for(size_t done = 0; done < length;) {
		size_t part = length - done < sizeof(chunk) ? length - done : sizeof(chunk);
		ssize_t wrote = write(fd, chunk, part);
		CHECK(wrote == (ssize_t)part);
		if(wrote <= 0)
			break;
		done += (size_t)wrote;
	}
	CHECK(close(fd) == 0);
}

// The signal action that a SIGSEGV takes to get back to `fault_jump`.
static sigjmp_buf fault_jump;

// Goes back to the probe in `faults` that expected the SIGSEGV.
static void on_fault(int signal_number) {
	(void)signal_number;
	siglongjmp(fault_jump, 1);
}

// Whether reading the byte at `address` raises SIGSEGV. The signal mask is
// saved and restored by sigsetjmp, so that the next fault is delivered
// too.
static int faults(volatile char *address) {
	struct sigaction act, old;
	memset(&act, 0, sizeof(act));
	act.sa_handler = on_fault;
	sigemptyset(&act.sa_mask);
	sigaction(SIGSEGV, &act, &old);
	int faulted = sigsetjmp(fault_jump, 1) != 0;
	if(!faulted)
		(void)*address;
	sigaction(SIGSEGV, &old, NULL);
	return faulted;
}

// Maps `pages` pages of anonymous private memory, or fails the case.
static char *map_pages(size_t pages) {
	void *at = mmap(NULL, pages * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(at != MAP_FAILED);
	return at == MAP_FAILED ? NULL : at;
}

// Fills page `page` of `at` with `value`.
static void fill_page(char *at, size_t page, char value) {
	memset(at + page * PAGE, value, PAGE);
}

// Whether every byte of page `page` of `at` is `value`.
static int page_is(const char *at, size_t page, char value) {
	for(size_t i = 0; i < PAGE; i++)
		if(at[page * PAGE + i] != value)
			return 0;
	return 1;
}

// Threads. Each thread the C library makes has words of its own in thread
// storage, a thread number of its own, and ends by clearing a word the
// joiner waits on.

static __thread int thread_word;

struct worker {
	int number;
	int word_seen;
	pid_t tid;
};

static atomic_int workers_done;

// What each thread of `libc_threads` does: it keeps a number of its own in
// its thread storage across a yield, and reports it and its thread number.
static void *worker_body(void *argument) {
	struct worker *worker = argument;
	thread_word = worker->number;
	sched_yield();
	worker->word_seen = thread_word;
	worker->tid = (pid_t)syscall(SYS_gettid);
	atomic_fetch_add(&workers_done, 1);
	return (void *)(intptr_t)(worker->number * 2);
}

// Threads made with the C library's pthread_create, which asks for a
// clone with CLONE_VM, FS, FILES, SIGHAND, THREAD, SYSVSEM, SETTLS,
// PARENT_SETTID and CHILD_CLEARTID: four at once, each with its own thread
// storage, and a hundred one after another, each joined by the word its end
// clears.
static void libc_threads(void) {
	enum { COUNT = 4 };
	struct worker workers[COUNT];
	pthread_t threads[COUNT];
	pid_t main_tid = (pid_t)syscall(SYS_gettid);
	thread_word = -1;
	atomic_store(&workers_done, 0);
	for(int i = 0; i < COUNT; i++) {
		workers[i] = (struct worker){.number = i + 1};
		CHECK(pthread_create(&threads[i], NULL, worker_body, &workers[i]) == 0);
	}
	for(int i = 0; i < COUNT; i++) {
		void *result = NULL;
		CHECK(pthread_join(threads[i], &result) == 0);
		CHECK((intptr_t)result == (i + 1) * 2);
		CHECK(workers[i].word_seen == i + 1);
		CHECK(workers[i].tid != main_tid && workers[i].tid != 0);
		for(int j = 0; j < i; j++)
			CHECK(workers[i].tid != workers[j].tid);
	}
	CHECK(atomic_load(&workers_done) == COUNT);
	CHECK(thread_word == -1);
	for(int round = 0; round < 100; round++) {
		struct worker worker = {.number = round};
		pthread_t thread;
		void *result = NULL;
		if(pthread_create(&thread, NULL, worker_body, &worker) != 0 ||
				pthread_join(thread, &result) != 0) {
			FAIL("a thread is made and joined");
			return;
		}
		if((intptr_t)result != round * 2) {
			FAIL("a thread's result reaches its joiner");
			return;
		}
	}
}

// The flags the C library gives pthread_create's clone.
#define THREAD_FLAGS \
	(CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM | \
			CLONE_SETTLS | CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID)

// The first word of the thread storage the raw thread is given, which it
// reads back through %fs.
#define TLS_MAGIC 0x544c53544c53ULL
#define THREAD_MAGIC 0x5a5a5a5aL

// The raw clone call, then the new thread's whole life in assembly: it
// finds the address of `words` on its own stack, writes THREAD_MAGIC to
// the first word and what %fs:0 holds to the second, and ends with the exit
// call, which ends the thread alone and clears the word that CHILD_CLEARTID
// names. The new thread cannot return into the C code that made it: it has
// no frame of that code on its stack. Returns what the call returns: the
// thread's number in the caller, or the negated errno.
static long clone_thread(unsigned long flags, long *stack_top, int *parent_tid, int *child_tid,
		void *tls) {
	register long r10 __asm__("r10") = (long)child_tid;
	register long r8 __asm__("r8") = (long)tls;
	long result;
	__asm__ __volatile__(
			"syscall\n\t"
			"test %%rax, %%rax\n\t"
			"jnz 1f\n\t"
			"pop %%r9\n\t"
			"movq %[magic], %%rax\n\t"
			"movq %%rax, (%%r9)\n\t"
			"movq %%fs:0, %%rax\n\t"
			"movq %%rax, 8(%%r9)\n\t"
			"movl %[exit], %%eax\n\t"
			"xorl %%edi, %%edi\n\t"
			"syscall\n\t"
			"ud2\n\t"
			"1:\n\t"
			: "=a"(result)
			: "0"((long)SYS_clone), "D"(flags), "S"(stack_top), "d"(parent_tid), "r"(r10),
			  "r"(r8), [magic] "i"(THREAD_MAGIC), [exit] "i"(SYS_exit)
			: "rcx", "r11", "r9", "memory");
	return result;
}

// A thread made by a raw clone on a stack of the case's own: its number
// is written to the parent's word before either side runs on, it runs with
// the thread storage it was given, and when it ends with the exit call the
// system clears the word it named and wakes a waiter on it. The kernel
// wakes that word as a shared futex, so the wait is not a private one.
static void raw_thread(void) {
	size_t stack_size = 16 * PAGE;
	char *stack = mmap(NULL, stack_size, PROT_READ | PROT_WRITE,
			MAP_PRIVATE | MAP_ANONYMOUS | MAP_STACK, -1, 0);
	CHECK(stack != MAP_FAILED);
	if(stack == MAP_FAILED)
		return;
	static volatile long words[2];
	static volatile int parent_tid, cleared;
	static long tls_block[8];
	words[0] = words[1] = 0;
	parent_tid = 0;
	cleared = 1;
	tls_block[0] = (long)TLS_MAGIC;
	long *stack_top = (long *)(stack + stack_size);
	*--stack_top = (long)words;
	long tid = clone_thread(THREAD_FLAGS, stack_top, (int *)&parent_tid, (int *)&cleared,
			tls_block);
	CHECK(tid > 0);
	if(tid > 0) {
		CHECK(parent_tid == tid);
		CHECK(tid != getpid());
		long long deadline = now_ns(CLOCK_MONOTONIC) + 10000000000LL;
		struct timespec wait = {1, 0};
		int value;
		while((value = cleared) != 0 && now_ns(CLOCK_MONOTONIC) < deadline)
			syscall(SYS_futex, (int *)&cleared, FUTEX_WAIT, value, &wait, NULL, 0);
		CHECK(cleared == 0);
		CHECK(words[0] == THREAD_MAGIC);
		CHECK(words[1] == (long)TLS_MAGIC);
	}
	if(cleared == 0)
		CHECK(munmap(stack, stack_size) == 0);
}

// The two ways of making threads, the C library's and a raw clone.
static void threads(void) {
	libc_threads();
	raw_thread();
}

// gettid: the first thread's number is the process's, a thread of the
// process has another, and the thread number names a thread to tgkill for
// as long as the thread lives.

struct tid_report {
	pid_t tid;
	pid_t pid;
	atomic_int release;
};

// Tells `gettid_case` its thread number and process number, then waits to
// be released.
static void *report_tid(void *argument) {
	struct tid_report *report = argument;
	report->tid = (pid_t)syscall(SYS_gettid);
	report->pid = getpid();
	while(!atomic_load(&report->release))
		sleep_ms(1);
	return NULL;
}

// The first thread's number is the process's, and a thread of it has another
// that tgkill takes.
static void gettid_case(void) {
	pid_t pid = getpid();
	CHECK(syscall(SYS_gettid) == pid);
	static struct tid_report report;
	atomic_store(&report.release, 0);
	report.tid = 0;
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, report_tid, &report) == 0);
	for(int i = 0; i < 2000 && !report.tid; i++)
		sleep_ms(1);
	CHECK(report.tid != 0 && report.tid != pid);
	CHECK(report.pid == pid);
	CHECK(syscall(SYS_tgkill, (long)pid, (long)report.tid, 0L) == 0);
	CHECK(syscall(SYS_gettid) == pid);
	atomic_store(&report.release, 1);
	CHECK(pthread_join(thread, NULL) == 0);
	CHECK_ERROR(syscall(SYS_tgkill, (long)pid, (long)report.tid, 0L), ESRCH);
}

// fork written as the raw clone call: with CLONE_CHILD_SETTID the child's
// thread number is written in the child's memory and the parent's copy of
// the word stays as it was; the child is the first thread of a new process,
// so its number is its process's. The raw wait4 call gives the child's
// exit code, and no child is left.
static void fork_raw(void) {
	volatile pid_t tid = 0;
	fflush(stdout);
	long pid = syscall(SYS_clone, (long)(SIGCHLD | CLONE_CHILD_SETTID), 0L, 0L, (long)&tid, 0L);
	if(pid == 0)
		_exit(tid != 0 && tid == syscall(SYS_gettid) && tid == getpid() ? 0 : 11);
	CHECK(pid > 0);
	CHECK(tid == 0);
	CHECK_EXITED(pid, 0);
	pid = syscall(SYS_clone, (long)SIGCHLD, 0L, 0L, 0L, 0L);
	if(pid == 0)
		_exit(42);
	CHECK(pid > 0);
	CHECK_EXITED(pid, 42);
	int status;
	CHECK_ERROR(syscall(SYS_wait4, -1L, &status, (long)WNOHANG, 0L), ECHILD);
}

// A vfork whose child waits `delay` and then runs `path`. Nothing but the
// calls the child makes may happen between vfork and the exec: the parent's
// memory may be the child's.
static __attribute__((noinline)) pid_t vfork_exec(const char *path, char *const argv[],
		const struct timespec *delay) {
	pid_t pid = vfork();
	if(pid == 0) {
		(void)syscall(SYS_nanosleep, delay, NULL);
		execv(path, argv);
		_exit(127);
	}
	return pid;
}

// A vfork whose child ends with `code` at once.
static __attribute__((noinline)) pid_t vfork_exit(int code) {
	pid_t pid = vfork();
	if(pid == 0)
		_exit(code);
	return pid;
}

// vfork: the parent does not run again until the child has run another
// program (here this one, which ends with 7 at once) or ended, whatever the
// child does first, and the status is the child's; a child that ends
// without an exec holds its parent just the same.
static void vfork_case(void) {
	char code[] = "7";
	char *const argv[] = {self_path, "--exit", code, NULL};
	struct timespec delay = {0, 200 * 1000000L};
	fflush(stdout);
	long long before = now_ns(CLOCK_MONOTONIC);
	pid_t pid = vfork_exec(self_path, argv, &delay);
	long long held = now_ns(CLOCK_MONOTONIC) - before;
	CHECK(pid > 0);
	CHECK(held >= 180 * 1000000LL);
	CHECK_EXITED(pid, 7);
	pid = vfork_exit(3);
	CHECK(pid > 0);
	CHECK_EXITED(pid, 3);
}

// What a program run as `--cwd` printed, which is its working directory,
// read from `fd` to its end into `buffer`.
static void read_all(int fd, char *buffer, size_t size) {
	size_t got = 0;
	for(;;) {
		ssize_t n = read(fd, buffer + got, size - 1 - got);
		if(n < 0 && errno == EINTR)
			continue;
		if(n <= 0)
			break;
		got += (size_t)n;
	}
	buffer[got] = 0;
}

// Goes to `directory` and back, and puts in `real` where getcwd places it,
// which is the path a program started there is to find.
static void real_path_of(const char *directory, char *real, size_t size) {
	real[0] = 0;
	CHECK(chdir(directory) == 0);
	CHECK(getcwd(real, size) == real);
	CHECK(chdir(start_dir) == 0);
}

// Runs `program` with `argv` in a child that first goes to `directory`, and
// puts what the child writes to its standard output in `printed`. Returns
// the child's exit status, or -1 if it did not exit.
static int run_in(const char *directory, const char *program, char *const argv[], char *printed,
		size_t size) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	fflush(stdout);
	pid_t pid = fork();
	if(pid == 0) {
		if(chdir(directory) != 0 || dup2(fds[1], STDOUT_FILENO) < 0)
			_exit(126);
		close(fds[0]);
		close(fds[1]);
		execv(program, argv);
		_exit(127);
	}
	CHECK(pid > 0);
	close(fds[1]);
	read_all(fds[0], printed, size);
	close(fds[0]);
	int status = wait_raw(pid);
	return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
}

// execve keeps the working directory: a program run from a directory the
// caller went to finds itself there.
static void execve_cwd(void) {
	char directory[512], real[PATH_MAX], printed[PATH_MAX + 2], expected[PATH_MAX + 2];
	make_directory(directory, sizeof(directory), "exec-cwd");
	real_path_of(directory, real, sizeof(real));
	char *const argv[] = {self_path, "--cwd", NULL};
	CHECK(run_in(directory, self_path, argv, printed, sizeof(printed)) == 0);
	snprintf(expected, sizeof(expected), "%s\n", real);
	CHECK(!strcmp(printed, expected));
}

// A program of the Dukovo system, run from here: it starts, ends with 0,
// and a program that is not there is not run.
static void exec_native(void) {
	if(!native_program) {
		skip("no --native program");
		return;
	}
	char *const argv[] = {(char *)native_program, NULL};
	fflush(stdout);
	pid_t pid = fork();
	if(pid == 0) {
		execv(native_program, argv);
		_exit(127);
	}
	CHECK(pid > 0);
	CHECK_EXITED(pid, 0);
	pid = fork();
	if(pid == 0) {
		execv("/linux-core-no-such-program", argv);
		_exit(errno == ENOENT ? 0 : 1);
	}
	CHECK(pid > 0);
	CHECK_EXITED(pid, 0);
}

// The working directory crosses to a program of the Dukovo system: one that
// prints its own, run from a directory this program went to, prints that
// one.
static void native_cwd(void) {
	if(!native_pwd_program) {
		skip("no --native-pwd program");
		return;
	}
	char directory[512], real[PATH_MAX], printed[PATH_MAX + 2], expected[PATH_MAX + 2];
	make_directory(directory, sizeof(directory), "native-cwd");
	real_path_of(directory, real, sizeof(real));
	char *const argv[] = {(char *)native_pwd_program, "-P", NULL};
	CHECK(run_in(directory, native_pwd_program, argv, printed, sizeof(printed)) == 0);
	snprintf(expected, sizeof(expected), "%s\n", real);
	CHECK(!strcmp(printed, expected));
}

// A program started by another system keeps the directory the program that
// started it was in: this one finds itself in `--started-in`.
static void started_in_case(void) {
	if(!started_in) {
		skip("no --started-in directory");
		return;
	}
	CHECK(!strcmp(start_dir, started_in));
}

// The calls of the C library's own thread storage: arch_prctl sets and
// reads the base of %fs. Between the two settings only code that makes no
// call into the C library runs, which reads its thread storage through %fs
// itself.

// The arch_prctl call, made without the C library.
static inline long raw_arch_prctl(long code, unsigned long argument) {
	long result;
	__asm__ __volatile__("syscall"
			: "=a"(result)
			: "0"((long)SYS_arch_prctl), "D"(code), "S"(argument)
			: "rcx", "r11", "memory");
	return result;
}

// The first word at the base of %fs.
static inline unsigned long fs_word(void) {
	unsigned long word;
	__asm__ __volatile__("movq %%fs:0, %0" : "=r"(word));
	return word;
}

// Sets the base of %fs to a buffer whose first word is known, reads the word
// through %fs, asks for the base back, and puts the C library's own back.
// Returns 0 if each step gave what it should, else the number of the step.
static __attribute__((noinline)) int switch_fs(unsigned long *buffer) {
	unsigned long original = 0, current = 0;
	if(raw_arch_prctl(ARCH_GET_FS, (unsigned long)&original) != 0)
		return 1;
	if(raw_arch_prctl(ARCH_SET_FS, (unsigned long)buffer) != 0)
		return 2;
	unsigned long word = fs_word();
	long got = raw_arch_prctl(ARCH_GET_FS, (unsigned long)&current);
	raw_arch_prctl(ARCH_SET_FS, original);
	if(word != buffer[0])
		return 3;
	if(got != 0 || current != (unsigned long)buffer)
		return 4;
	return 0;
}

// arch_prctl sets and reads the base of %fs, and refuses a code it does not
// know.
static void arch_prctl_case(void) {
	static unsigned long buffer[8];
	unsigned long before = 0, after = 0;
	buffer[0] = 0x464c4f4f4f4cUL;
	CHECK(raw_arch_prctl(ARCH_GET_FS, (unsigned long)&before) == 0);
	CHECK(switch_fs(buffer) == 0);
	CHECK(raw_arch_prctl(ARCH_GET_FS, (unsigned long)&after) == 0);
	CHECK(before == after && before != 0);
	// A code the call does not know is refused, as a raw call says it:
	// with the negated errno.
	CHECK(raw_arch_prctl(0x7777, 0) == -EINVAL);
}

// brk, as the raw call makes it: no argument gives the break; the break
// grows by pages that can all be written, shrinks back, and gives up
// the pages above it; an address below where the break began changes
// nothing and gives the break as it is. Nothing allocates between the
// calls, since the C library's allocator keeps its own idea of the break.
static unsigned long raw_brk(unsigned long address) {
	return (unsigned long)syscall(SYS_brk, address);
}

// The program break grows and shrinks as the comment above says: the break
// is the address asked for, the pages between can be written, the pages
// above it are gone, and an address below where it began leaves it as it was.
static void brk_case(void) {
	unsigned long start = raw_brk(0);
	CHECK(start != 0);
	unsigned long grown = raw_brk(start + 3 * PAGE);
	CHECK(grown == start + 3 * PAGE);
	if(grown == start + 3 * PAGE) {
		volatile char *bytes = (volatile char *)start;
		for(unsigned long i = 0; i < 3 * PAGE; i++)
			bytes[i] = (char)(i * 13 + 1);
		unsigned long wrong = 0;
		for(unsigned long i = 0; i < 3 * PAGE; i++)
			wrong += bytes[i] != (char)(i * 13 + 1);
		CHECK(wrong == 0);
	}
	CHECK(raw_brk(0) == grown);
	CHECK(raw_brk(start) == start);
	CHECK(raw_brk(0) == start);
	// The first page boundary at or above the break is not the process's
	// any more.
	CHECK(faults((volatile char *)((start + PAGE - 1) & ~(PAGE - 1))));
	CHECK(raw_brk(PAGE) == start);
	CHECK(raw_brk(0) == start);
}

// madvise(MADV_DONTNEED) on private anonymous memory gives the pages back
// and keeps the mapping: the next read finds zeros, and the pages are
// writable again. An address that is not a page's and advice that does not
// exist are refused.
static void madvise_dontneed(void) {
	char *at = map_pages(2);
	if(!at)
		return;
	fill_page(at, 0, (char)0xaa);
	fill_page(at, 1, (char)0xaa);
	CHECK(page_is(at, 0, (char)0xaa) && page_is(at, 1, (char)0xaa));
	CHECK(madvise(at, 2 * PAGE, MADV_DONTNEED) == 0);
	CHECK(page_is(at, 0, 0) && page_is(at, 1, 0));
	fill_page(at, 1, 0x11);
	CHECK(page_is(at, 1, 0x11) && page_is(at, 0, 0));
	CHECK(madvise(at, PAGE, MADV_DONTNEED) == 0 && page_is(at, 0, 0));
	CHECK(madvise(at, 2 * PAGE, MADV_NORMAL) == 0);
	CHECK_ERROR(madvise(at + 1, PAGE, MADV_DONTNEED), EINVAL);
	CHECK_ERROR(madvise(at, PAGE, 9999), EINVAL);
	CHECK(munmap(at, 2 * PAGE) == 0);
}

// What mremap does to a mapping (ADR 0629): it shrinks and unmaps the
// tail; it grows in place when the pages after it are free, and without
// MREMAP_MAYMOVE fails with ENOMEM when they are not; with MREMAP_MAYMOVE
// it moves, carrying its pages, to a place of its own or the one
// MREMAP_FIXED names; with MREMAP_DONTUNMAP its old place stays mapped and
// empty; with an old size of 0 a shared mapping is mapped a second time.
#ifndef MREMAP_DONTUNMAP
#define MREMAP_DONTUNMAP 4
#endif

static void mremap_shrink(void) {
	char *at = map_pages(4);
	if(!at)
		return;
	for(size_t page = 0; page < 4; page++)
		fill_page(at, page, (char)(0x10 + page));
	void *same = mremap(at, 4 * PAGE, 2 * PAGE, 0);
	CHECK(same == at);
	CHECK(page_is(at, 0, 0x10) && page_is(at, 1, 0x11));
	CHECK(faults(at + 2 * PAGE) && faults(at + 3 * PAGE));
	CHECK(munmap(at, 2 * PAGE) == 0);
}

// Two pages grown to four, with the two pages after them free, stay where
// they are, keep their contents, and the new pages read as zeros and can be
// written.
static void mremap_grow(void) {
	char *at = map_pages(4);
	if(!at)
		return;
	fill_page(at, 0, 0x21);
	fill_page(at, 1, 0x22);
	CHECK(munmap(at + 2 * PAGE, 2 * PAGE) == 0);
	void *same = mremap(at, 2 * PAGE, 4 * PAGE, 0);
	CHECK(same == at);
	if(same != at) {
		CHECK(munmap(at, 2 * PAGE) == 0);
		return;
	}
	CHECK(page_is(at, 0, 0x21) && page_is(at, 1, 0x22));
	CHECK(page_is(at, 2, 0) && page_is(at, 3, 0));
	fill_page(at, 3, 0x24);
	CHECK(page_is(at, 3, 0x24));
	CHECK(munmap(at, 4 * PAGE) == 0);
}

// A page with a free page and then mapped pages after it cannot grow to
// three pages in place, and without MREMAP_MAYMOVE says so; with it, it
// moves, its page with it, and its old place is gone.
static void mremap_blocked(void) {
	char *at = map_pages(4);
	if(!at)
		return;
	fill_page(at, 0, 0x31);
	fill_page(at, 2, 0x33);
	CHECK(munmap(at + PAGE, PAGE) == 0);
	CHECK_ERROR(mremap(at, PAGE, 3 * PAGE, 0), ENOMEM);
	CHECK(page_is(at, 0, 0x31) && page_is(at, 2, 0x33));
	char *moved = mremap(at, PAGE, 3 * PAGE, MREMAP_MAYMOVE);
	CHECK(moved != MAP_FAILED && moved != at);
	if(moved != MAP_FAILED) {
		CHECK(page_is(moved, 0, 0x31) && page_is(moved, 1, 0) && page_is(moved, 2, 0));
		fill_page(moved, 2, 0x35);
		CHECK(page_is(moved, 2, 0x35));
		CHECK(faults(at));
		CHECK(munmap(moved, 3 * PAGE) == 0);
	}
	CHECK(page_is(at, 2, 0x33));
	CHECK(munmap(at + 2 * PAGE, 2 * PAGE) == 0);
}

// Over 2 MiB of memory, in pages a page-table apart, moves whole: what was
// written stays, what was never touched reads as zeros, and a fork after
// the move gives the child the same memory and the parent its own.
static void mremap_large(void) {
	size_t pages = 1100;
	char *at = map_pages(pages + 1);
	if(!at)
		return;
	for(size_t page = 0; page < pages; page += 7)
		at[page * PAGE + 5] = (char)(page % 120 + 1);
	// The page after it is mapped: growing must move.
	char *moved = mremap(at, pages * PAGE, 2 * pages * PAGE, MREMAP_MAYMOVE);
	CHECK(moved != MAP_FAILED && moved != at);
	if(moved == MAP_FAILED) {
		CHECK(munmap(at, (pages + 1) * PAGE) == 0);
		return;
	}
	int same = 1;
	for(size_t page = 0; page < pages; page++) {
		char want = page % 7 == 0 ? (char)(page % 120 + 1) : 0;
		same &= moved[page * PAGE + 5] == want && moved[page * PAGE] == 0;
	}
	CHECK(same);
	CHECK(page_is(moved, 2 * pages - 1, 0));
	pid_t child = fork();
	if(child == 0) {
		moved[5] = 0x7e;
		_exit(moved[7 * PAGE + 5] == 8 ? 0 : 1);
	}
	CHECK_EXITED(child, 0);
	CHECK(moved[5] == 1);
	CHECK(faults(at) && faults(at + (pages - 1) * PAGE));
	CHECK(munmap(moved, 2 * pages * PAGE) == 0);
	CHECK(munmap(at + pages * PAGE, PAGE) == 0);
}

// MREMAP_FIXED puts the mapping where it says, taking away what was there,
// and may shrink it on the way; MREMAP_DONTUNMAP leaves the old place
// mapped and empty.
static void mremap_fixed(void) {
	char *at = map_pages(3);
	char *there = map_pages(4);
	if(!at || !there)
		return;
	for(size_t page = 0; page < 3; page++)
		fill_page(at, page, (char)(0x41 + page));
	fill_page(there, 0, 0x4f);
	char *moved = mremap(at, 3 * PAGE, 2 * PAGE, MREMAP_MAYMOVE | MREMAP_FIXED, there);
	CHECK(moved == there);
	CHECK(page_is(there, 0, 0x41) && page_is(there, 1, 0x42));
	CHECK(page_is(there, 2, 0) && page_is(there, 3, 0));
	CHECK(faults(at) && faults(at + 2 * PAGE));
	char *kept = mremap(there, 2 * PAGE, 2 * PAGE, MREMAP_MAYMOVE | MREMAP_DONTUNMAP);
	CHECK(kept != MAP_FAILED && kept != there);
	if(kept != MAP_FAILED) {
		CHECK(page_is(kept, 0, 0x41) && page_is(kept, 1, 0x42));
		// Still mapped, and as new private memory: zeros.
		CHECK(page_is(there, 0, 0) && page_is(there, 1, 0));
		fill_page(there, 1, 0x48);
		CHECK(page_is(there, 1, 0x48) && page_is(kept, 1, 0x42));
		CHECK(munmap(kept, 2 * PAGE) == 0);
	}
	CHECK(munmap(there, 4 * PAGE) == 0);
}

// What Linux refuses, in its order: flags it does not know, MREMAP_FIXED or
// MREMAP_DONTUNMAP without MREMAP_MAYMOVE, MREMAP_DONTUNMAP that resizes, an
// address within a page, a new size of 0, places that overlap, a fixed
// place within a page, a private mapping's old size of 0 (EINVAL); memory
// not mapped (EFAULT).
static void mremap_refused(void) {
	char *at = map_pages(4);
	if(!at)
		return;
	CHECK_ERROR(mremap(at, PAGE, PAGE, 0x80), EINVAL);
	CHECK_ERROR(mremap(at, PAGE, PAGE, MREMAP_FIXED, at + 2 * PAGE), EINVAL);
	CHECK_ERROR(mremap(at, PAGE, PAGE, MREMAP_DONTUNMAP), EINVAL);
	CHECK_ERROR(mremap(at, PAGE, 2 * PAGE, MREMAP_MAYMOVE | MREMAP_DONTUNMAP), EINVAL);
	CHECK_ERROR(mremap(at + 1, PAGE, PAGE, MREMAP_MAYMOVE), EINVAL);
	CHECK_ERROR(mremap(at, PAGE, 0, MREMAP_MAYMOVE), EINVAL);
	CHECK_ERROR(mremap(at, 2 * PAGE, 2 * PAGE, MREMAP_MAYMOVE | MREMAP_FIXED, at + PAGE), EINVAL);
	CHECK_ERROR(mremap(at, PAGE, PAGE, MREMAP_MAYMOVE | MREMAP_FIXED, at + 2 * PAGE + 1), EINVAL);
	CHECK_ERROR(mremap(at, 0, PAGE, MREMAP_MAYMOVE), EINVAL);
	CHECK(munmap(at, 4 * PAGE) == 0);
	CHECK_ERROR(mremap(at, PAGE, 2 * PAGE, MREMAP_MAYMOVE), EFAULT);
	CHECK_ERROR(mremap(at, PAGE, PAGE, 0), EFAULT);
}

// Shared memory moves as a mapping of the same pages, and an old size of 0
// maps them a second time: a write through one is seen through the other.
static void mremap_shared(void) {
	char *at = mmap(NULL, 2 * PAGE, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(at != MAP_FAILED);
	if(at == MAP_FAILED)
		return;
	fill_page(at, 0, 0x51);
	char *twice = mremap(at, 0, PAGE, MREMAP_MAYMOVE);
	CHECK(twice != MAP_FAILED && twice != at);
	if(twice != MAP_FAILED) {
		CHECK(page_is(twice, 0, 0x51));
		fill_page(twice, 0, 0x52);
		CHECK(page_is(at, 0, 0x52));
	}
	char *there = map_pages(2);
	if(!there)
		return;
	char *moved = mremap(at, 2 * PAGE, 2 * PAGE, MREMAP_MAYMOVE | MREMAP_FIXED, there);
	CHECK(moved == there);
	if(moved != MAP_FAILED) {
		CHECK(page_is(moved, 0, 0x52));
		fill_page(moved, 0, 0x53);
		if(twice != MAP_FAILED)
			CHECK(page_is(twice, 0, 0x53));
		CHECK(faults(at));
		CHECK(munmap(moved, 2 * PAGE) == 0);
	}
	if(twice != MAP_FAILED)
		CHECK(munmap(twice, PAGE) == 0);
}

// The mremap cases.
static void mremap_case(void) {
	mremap_shrink();
	mremap_grow();
	mremap_blocked();
	mremap_large();
	mremap_fixed();
	mremap_refused();
	mremap_shared();
}

// uname answers as Linux does: its sysname and machine are Linux's, and
// each field is there.
static void uname_case(void) {
	struct utsname name;
	CHECK(uname(&name) == 0);
	CHECK(!strcmp(name.sysname, "Linux"));
	CHECK(!strcmp(name.machine, "x86_64"));
	CHECK(name.nodename[0] != 0);
	CHECK(name.release[0] >= '0' && name.release[0] <= '9');
	CHECK(name.version[0] != 0);
	CHECK(name.domainname[0] != 0);
}

// getcwd as the raw call makes it: it gives the length of the path with its
// NUL, fails with ERANGE for a buffer that is one byte too small, and
// follows the directory the program goes to and comes back from.
static void getcwd_case(void) {
	char directory[512], buffer[PATH_MAX], small[PATH_MAX];
	make_directory(directory, sizeof(directory), "cwd");
	char deeper[PATH_MAX];
	snprintf(deeper, sizeof(deeper), "%s/inner", directory);
	CHECK(mkdir(deeper, 0755) == 0);
	CHECK(chdir(deeper) == 0);
	long length = syscall(SYS_getcwd, buffer, sizeof(buffer));
	CHECK(length > 0 && (size_t)length == strlen(buffer) + 1);
	CHECK(!strcmp(buffer + strlen(buffer) - strlen("/cwd/inner"), "/cwd/inner"));
	if(length > 1) {
		CHECK(syscall(SYS_getcwd, small, (size_t)length) == length);
		CHECK(!strcmp(small, buffer));
		CHECK_ERROR(syscall(SYS_getcwd, small, (size_t)length - 1), ERANGE);
	}
	CHECK_ERROR(syscall(SYS_getcwd, small, 1UL), ERANGE);
	CHECK(chdir("..") == 0);
	length = syscall(SYS_getcwd, buffer, sizeof(buffer));
	CHECK(length > 0 && (size_t)length == strlen(buffer) + 1);
	CHECK(!strcmp(buffer + strlen(buffer) - strlen("/cwd"), "/cwd"));
	CHECK(chdir(start_dir) == 0);
	CHECK(syscall(SYS_getcwd, buffer, sizeof(buffer)) > 0 && !strcmp(buffer, start_dir));
}

// getdents64, whose entries are the kernel's own records.
struct linux_dirent64 {
	uint64_t d_ino;
	int64_t d_off;
	unsigned short d_reclen;
	unsigned char d_type;
	char d_name[];
};

struct listing {
	int count;
	char names[16][64];
	unsigned char types[16];
};

// Reads directory `fd` to its end with the raw call, into a buffer so small
// that it takes several calls, and puts each entry in `listing`, checking
// that each record is a multiple of 8 bytes long and holds its name.
static void list_raw(int fd, struct listing *listing) {
	_Alignas(8) char buffer[96];
	listing->count = 0;
	for(;;) {
		long got = syscall(SYS_getdents64, fd, buffer, sizeof(buffer));
		CHECK(got >= 0);
		if(got <= 0)
			return;
		for(long at = 0; at < got;) {
			struct linux_dirent64 *entry = (struct linux_dirent64 *)(buffer + at);
			CHECK(entry->d_reclen % 8 == 0);
			CHECK(entry->d_reclen >= 19 + strlen(entry->d_name) + 1);
			CHECK(entry->d_ino != 0);
			if(listing->count < 16) {
				snprintf(listing->names[listing->count], sizeof(listing->names[0]), "%s",
						entry->d_name);
				listing->types[listing->count] = entry->d_type;
				listing->count++;
			}
			at += entry->d_reclen;
		}
	}
}

// A directory with three files lists "." and "..", the three, each once;
// a file has type DT_REG and the directories DT_DIR; after a seek to the
// start the same list comes again; a buffer too small for any entry, and a
// file where a directory is wanted, are refused.
static void getdents64_case(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "entries");
	static const char *const FILES[] = {"a", "bb", "ccc"};
	for(int i = 0; i < 3; i++) {
		snprintf(path, sizeof(path), "%s/%s", directory, FILES[i]);
		make_file(path, 10, 'x', 0644);
	}
	int fd = open(directory, O_RDONLY | O_DIRECTORY);
	CHECK(fd >= 0);
	if(fd < 0)
		return;
	struct listing first, second;
	list_raw(fd, &first);
	CHECK(first.count == 5);
	int seen_dot = 0, seen_dotdot = 0, seen[3] = {0, 0, 0};
	for(int i = 0; i < first.count; i++) {
		const char *name = first.names[i];
		if(!strcmp(name, ".")) {
			seen_dot++;
			CHECK(first.types[i] == DT_DIR);
		} else if(!strcmp(name, "..")) {
			seen_dotdot++;
			CHECK(first.types[i] == DT_DIR);
		} else {
			for(int j = 0; j < 3; j++)
				if(!strcmp(name, FILES[j])) {
					seen[j]++;
					CHECK(first.types[i] == DT_REG);
				}
		}
	}
	CHECK(seen_dot == 1 && seen_dotdot == 1);
	CHECK(seen[0] == 1 && seen[1] == 1 && seen[2] == 1);
	CHECK(lseek(fd, 0, SEEK_SET) == 0);
	list_raw(fd, &second);
	CHECK(second.count == first.count);
	for(int i = 0; i < first.count && i < second.count; i++)
		CHECK(!strcmp(first.names[i], second.names[i]));
	char tiny[4];
	CHECK(lseek(fd, 0, SEEK_SET) == 0);
	CHECK_ERROR(syscall(SYS_getdents64, fd, tiny, sizeof(tiny)), EINVAL);
	// Nor is a buffer too small for the entry after the first the end.
	char one[24];
	CHECK(syscall(SYS_getdents64, fd, one, sizeof(one)) == sizeof(one));
	CHECK_ERROR(syscall(SYS_getdents64, fd, one, 16), EINVAL);
	CHECK(close(fd) == 0);
	snprintf(path, sizeof(path), "%s/a", directory);
	fd = open(path, O_RDONLY);
	CHECK(fd >= 0);
	CHECK_ERROR(syscall(SYS_getdents64, fd, first.names, sizeof(first.names)), ENOTDIR);
	CHECK(close(fd) == 0);
}

// A file's mode, owner and times change through a descriptor opened only to
// read it, and a directory's too, one its owner may not write in; not
// through one opened to name it, which is EBADF, on Dukovo EACCES.
static void changes_by_descriptor(void) {
	char path[PATH_MAX];
	struct stat status;
	in_scratch(path, sizeof(path), "read-only");
	make_file(path, 1, 'x', 0644);
	int fd = open(path, O_RDONLY);
	CHECK(fd >= 0);
	CHECK(fchmod(fd, 0600) == 0);
	CHECK(fchown(fd, -1, -1) == 0);
	struct timespec times[2] = {{1000, 0}, {2000, 0}};
	CHECK(futimens(fd, times) == 0);
	CHECK(fstat(fd, &status) == 0);
	CHECK((status.st_mode & 07777) == 0600 && status.st_mtim.tv_sec == 2000);
	CHECK(close(fd) == 0);
	fd = open(path, O_PATH);
	CHECK(fd >= 0);
	CHECK(fchmod(fd, 0644) == -1 && (errno == EBADF || errno == EACCES));
	CHECK(close(fd) == 0);
	CHECK(unlink(path) == 0);

	make_directory(path, sizeof(path), "read-only-directory");
	CHECK(chmod(path, 0500) == 0);
	fd = open(path, O_RDONLY | O_DIRECTORY);
	CHECK(fd >= 0);
	CHECK(fchmod(fd, 0700) == 0);
	CHECK(fstat(fd, &status) == 0 && (status.st_mode & 07777) == 0700);
	CHECK(close(fd) == 0);
	CHECK(rmdir(path) == 0);
}

// statx as the raw call makes it: the basic statistics are all given and a
// file's size, type, mode, link count and owner are right; the same
// through a descriptor with AT_EMPTY_PATH, which newfstatat takes too and
// answers as fstat does; a name that is not there is ENOENT.
static void statx_case(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "status");
	snprintf(path, sizeof(path), "%s/file", directory);
	make_file(path, 12345, 'q', 0640);
	struct linux_statx stx;
	memset(&stx, 0xff, sizeof(stx));
	CHECK(syscall(SYS_statx, (long)AT_FDCWD, path, 0L, (long)LINUX_STATX_BASIC_STATS, &stx) ==
			0);
	CHECK((stx.stx_mask & LINUX_STATX_BASIC_STATS) == LINUX_STATX_BASIC_STATS);
	CHECK(stx.stx_size == 12345);
	CHECK(S_ISREG(stx.stx_mode) && (stx.stx_mode & 07777) == 0640);
	CHECK(stx.stx_nlink == 1);
	CHECK(stx.stx_uid == getuid());
	CHECK(stx.stx_ino != 0 && stx.stx_blksize != 0);
	struct linux_statx dir;
	CHECK(syscall(SYS_statx, (long)AT_FDCWD, directory, 0L, (long)LINUX_STATX_BASIC_STATS, &dir) ==
			0);
	CHECK(S_ISDIR(dir.stx_mode));
	int fd = open(path, O_RDONLY);
	CHECK(fd >= 0);
	struct linux_statx by_fd;
	memset(&by_fd, 0xff, sizeof(by_fd));
	CHECK(syscall(SYS_statx, (long)fd, "", (long)AT_EMPTY_PATH, (long)LINUX_STATX_BASIC_STATS,
			    &by_fd) == 0);
	CHECK(by_fd.stx_size == 12345 && by_fd.stx_ino == stx.stx_ino);
	struct stat plain, fstatted;
	memset(&plain, 0xff, sizeof(plain));
	CHECK(syscall(SYS_newfstatat, (long)fd, "", &plain, (long)AT_EMPTY_PATH) == 0);
	CHECK(fstat(fd, &fstatted) == 0);
	CHECK(plain.st_size == 12345 && plain.st_size == fstatted.st_size);
	CHECK(plain.st_mode == fstatted.st_mode && (plain.st_mode & 07777) == 0640);
	CHECK(plain.st_ino == fstatted.st_ino && plain.st_nlink == 1);
	CHECK(close(fd) == 0);
	char missing[PATH_MAX];
	snprintf(missing, sizeof(missing), "%s/missing", directory);
	CHECK_ERROR(syscall(SYS_statx, (long)AT_FDCWD, missing, 0L, (long)LINUX_STATX_BASIC_STATS,
			    &stx),
			ENOENT);
}

// Signals. SIGUSR1 is sent to the thread that waits, and to it alone, by a
// helper thread (tgkill and no timer: kill, tgkill and nanosleep are what a
// Linux program is always given). The helper then writes a byte to a pipe
// the waiting thread reads.

static volatile sig_atomic_t signal_hits;
static volatile sig_atomic_t signal_seen;

// Notes that the signal came, and which one.
static void on_signal(int signal_number, siginfo_t *info, void *context) {
	(void)context;
	signal_seen = info->si_signo == signal_number ? signal_number : -1;
	signal_hits++;
}

struct helper {
	int fd;
	pthread_t target;
	// When, after the helper starts, it signals `target` and when it
	// writes the byte, in milliseconds.
	long signal_ms;
	long write_ms;
};

// What the helper does: signals the waiting thread, then writes the byte.
static void *signal_then_write(void *argument) {
	struct helper *help = argument;
	sleep_ms(help->signal_ms);
	if(pthread_kill(help->target, SIGUSR1) != 0)
		return (void *)1;
	sleep_ms(help->write_ms - help->signal_ms);
	if(write(help->fd, "x", 1) != 1)
		return (void *)1;
	return NULL;
}

// A read blocked on a pipe is cut short by SIGUSR1 one second in. With
// SA_RESTART the handler runs, the read starts again and gets the byte the
// helper writes at 1.5 s; the handler's return goes through the C
// library's restorer, which calls rt_sigreturn, and the program goes on
// where it was.
static void signal_restart(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	struct sigaction act, old;
	memset(&act, 0, sizeof(act));
	act.sa_sigaction = on_signal;
	act.sa_flags = SA_RESTART | SA_SIGINFO;
	sigemptyset(&act.sa_mask);
	CHECK(sigaction(SIGUSR1, &act, &old) == 0);
	signal_hits = 0;
	signal_seen = 0;
	struct helper help = {fds[1], pthread_self(), 1000, 1500};
	pthread_t helper;
	long long before = now_ns(CLOCK_MONOTONIC);
	CHECK(pthread_create(&helper, NULL, signal_then_write, &help) == 0);
	char byte = 0;
	ssize_t got = read(fds[0], &byte, 1);
	long long took = now_ns(CLOCK_MONOTONIC) - before;
	CHECK(got == 1 && byte == 'x');
	CHECK(signal_hits == 1 && signal_seen == SIGUSR1);
	CHECK(took >= 1400 * 1000000LL);
	void *result = NULL;
	CHECK(pthread_join(helper, &result) == 0 && result == NULL);
	CHECK(sigaction(SIGUSR1, &old, NULL) == 0);
	close(fds[0]);
	close(fds[1]);
}

// Without SA_RESTART the same read fails with EINTR once the handler has
// run, and the byte the helper writes later is still in the pipe.
static void signal_interrupts(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	struct sigaction act, old;
	memset(&act, 0, sizeof(act));
	act.sa_sigaction = on_signal;
	act.sa_flags = SA_SIGINFO;
	sigemptyset(&act.sa_mask);
	CHECK(sigaction(SIGUSR1, &act, &old) == 0);
	signal_hits = 0;
	struct helper help = {fds[1], pthread_self(), 500, 1200};
	pthread_t helper;
	CHECK(pthread_create(&helper, NULL, signal_then_write, &help) == 0);
	char byte = 0;
	CHECK_ERROR(read(fds[0], &byte, 1), EINTR);
	CHECK(signal_hits == 1);
	CHECK(read(fds[0], &byte, 1) == 1 && byte == 'x');
	void *result = NULL;
	CHECK(pthread_join(helper, &result) == 0 && result == NULL);
	CHECK(sigaction(SIGUSR1, &old, NULL) == 0);
	close(fds[0]);
	close(fds[1]);
}

// The signal calls take the size of the signal sets, which is 8 bytes for
// 64 signals, and refuse another.
static void signal_set_size(void) {
	sigset_t set;
	sigemptyset(&set);
	CHECK_ERROR(syscall(SYS_rt_sigprocmask, (long)SIG_BLOCK, &set, NULL, 4L), EINVAL);
	CHECK(syscall(SYS_rt_sigprocmask, (long)SIG_BLOCK, &set, NULL, 8L) == 0);
	CHECK_ERROR(syscall(SYS_rt_sigaction, (long)SIGUSR1, NULL, NULL, 4L), EINVAL);
}

// The interval timers, made as raw calls, since glibc's alarm is the alarm
// call and musl's is setitimer. A timer set for 200 ms reads back as set,
// and reading it leaves it set; alarm returns what was left of it rounded
// to a second, never 0 while it was set, and alarm(0) turns it off. A
// timer that is not one of the three, or a time that is not valid, is
// EINVAL. A timer of 20 ms that runs again every 20 ms sends SIGALRM
// again and again, ending a pause each time, until it is turned off,
// which reads its interval back.
static void signal_timers(void) {
	struct sigaction act, old;
	memset(&act, 0, sizeof(act));
	act.sa_sigaction = on_signal;
	act.sa_flags = SA_SIGINFO;
	sigemptyset(&act.sa_mask);
	CHECK(sigaction(SIGALRM, &act, &old) == 0);
	signal_hits = 0;
	signal_seen = 0;
	struct itimerval once = {{0, 0}, {0, 200000}};
	struct itimerval got;
	CHECK(syscall(SYS_setitimer, (long)ITIMER_REAL, &once, NULL) == 0);
	CHECK(syscall(SYS_getitimer, (long)ITIMER_REAL, &got) == 0);
	CHECK(got.it_value.tv_sec == 0 && got.it_value.tv_usec > 0 &&
			got.it_value.tv_usec <= 200000);
	CHECK(got.it_interval.tv_sec == 0 && got.it_interval.tv_usec == 0);
	CHECK(syscall(SYS_alarm, 0L) == 1);
	CHECK(syscall(SYS_getitimer, (long)ITIMER_REAL, &got) == 0);
	CHECK(got.it_value.tv_sec == 0 && got.it_value.tv_usec == 0);
	CHECK(syscall(SYS_alarm, 5L) == 0);
	CHECK(syscall(SYS_alarm, 0L) == 5);
	CHECK_ERROR(syscall(SYS_setitimer, 3L, &once, NULL), EINVAL);
	CHECK_ERROR(syscall(SYS_getitimer, -1L, &got), EINVAL);
	struct itimerval bad = {{0, 0}, {0, 1000000}};
	CHECK_ERROR(syscall(SYS_setitimer, (long)ITIMER_REAL, &bad, NULL), EINVAL);
	struct itimerval every = {{0, 20000}, {0, 20000}};
	CHECK(syscall(SYS_setitimer, (long)ITIMER_REAL, &every, NULL) == 0);
	long long before = now_ns(CLOCK_MONOTONIC);
	CHECK_ERROR(syscall(SYS_pause), EINTR);
	CHECK(signal_hits >= 1);
	while(signal_hits < 3 && now_ns(CLOCK_MONOTONIC) - before < 5000000000LL)
		sleep_ms(10);
	struct itimerval off = {{0, 0}, {0, 0}};
	CHECK(syscall(SYS_setitimer, (long)ITIMER_REAL, &off, &got) == 0);
	CHECK(got.it_interval.tv_sec == 0 && got.it_interval.tv_usec == 20000);
	CHECK(signal_hits >= 3 && signal_seen == SIGALRM);
	CHECK(sigaction(SIGALRM, &old, NULL) == 0);
}

// The four signal cases.
static void signals(void) {
	signal_restart();
	signal_interrupts();
	signal_set_size();
	signal_timers();
}

// The futex calls with a bit set and an absolute timeout: a wait on the
// monotonic clock that nothing wakes ends with ETIMEDOUT no sooner than its
// time, one whose time has passed ends at once, FUTEX_CLOCK_REALTIME
// reads the realtime clock, and FUTEX_WAKE_BITSET wakes a waiter.

// The futex call with its bit set, made without the C library.
static long futex_call(int *word, int operation, int value, const struct timespec *timeout,
		unsigned bits) {
	return syscall(SYS_futex, word, operation, value, timeout, NULL, bits);
}

struct waiter {
	int word;
	atomic_int entering;
	long result;
	int error;
};

// A thread that waits on a futex word for up to ten seconds, and keeps what
// the call answered.
static void *wait_for_wake(void *argument) {
	struct waiter *waiter = argument;
	struct timespec limit = timespec_of(now_ns(CLOCK_MONOTONIC) + 10000000000LL);
	atomic_store(&waiter->entering, 1);
	waiter->result = futex_call(&waiter->word, FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG, 0, &limit,
			FUTEX_BITSET_MATCH_ANY);
	waiter->error = errno;
	return NULL;
}

// WAIT_BITSET with absolute deadlines ends as the comment above says, and a
// WAKE_BITSET wakes a waiter.
static void futex_bitset(void) {
	static int word;
	word = 0;
	long long start = now_ns(CLOCK_MONOTONIC);
	struct timespec at = timespec_of(start + 50 * 1000000LL);
	errno = 0;
	long result = futex_call(&word, FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG, 0, &at,
			FUTEX_BITSET_MATCH_ANY);
	long long took = now_ns(CLOCK_MONOTONIC) - start;
	CHECK(result == -1 && errno == ETIMEDOUT);
	CHECK(took >= 50 * 1000000LL && took < 2000 * 1000000LL);
	at = timespec_of(now_ns(CLOCK_MONOTONIC) - 1000000LL);
	start = now_ns(CLOCK_MONOTONIC);
	CHECK_ERROR(futex_call(&word, FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG, 0, &at,
			    FUTEX_BITSET_MATCH_ANY),
			ETIMEDOUT);
	CHECK(now_ns(CLOCK_MONOTONIC) - start < 1000 * 1000000LL);
	at = timespec_of(now_ns(CLOCK_REALTIME) + 50 * 1000000LL);
	start = now_ns(CLOCK_MONOTONIC);
	CHECK_ERROR(futex_call(&word, FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME, 0,
			    &at, FUTEX_BITSET_MATCH_ANY),
			ETIMEDOUT);
	CHECK(now_ns(CLOCK_MONOTONIC) - start >= 45 * 1000000LL);
	// A word that is not what the caller expects is not waited on.
	CHECK_ERROR(futex_call(&word, FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG, 1, &at,
			    FUTEX_BITSET_MATCH_ANY),
			EAGAIN);

	static struct waiter waiter;
	waiter.word = 0;
	waiter.result = -2;
	atomic_store(&waiter.entering, 0);
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, wait_for_wake, &waiter) == 0);
	while(!atomic_load(&waiter.entering))
		sleep_ms(1);
	// The waiter may not have entered the call yet: wake until one is woken.
	long woken = 0;
	for(int tries = 0; tries < 300 && woken == 0; tries++) {
		sleep_ms(10);
		woken = futex_call(&waiter.word, FUTEX_WAKE_BITSET | FUTEX_PRIVATE_FLAG, 1, NULL,
				FUTEX_BITSET_MATCH_ANY);
	}
	CHECK(woken == 1);
	CHECK(pthread_join(thread, NULL) == 0);
	CHECK(waiter.result == 0);
}

// A futex call with a second word and a second count, made without the C
// library: the count goes where the timeout would.
static long futex_two(int *word, int operation, int count, long count2, int *second,
		unsigned value) {
	return syscall(SYS_futex, word, operation | FUTEX_PRIVATE_FLAG, count, (void *)count2, second,
			value);
}

// How many threads wait on a futex word, with FUTEX_PRIVATE_FLAG or not as
// `private` says: a requeue of the word to itself that wakes none leaves
// them all where they are, and counts them.
static long futex_waiters_as(int *word, int private) {
	return syscall(SYS_futex, word, FUTEX_REQUEUE | private, 0, (void *)(long)INT_MAX, word, 0);
}

static long futex_waiters(int *word) {
	return futex_waiters_as(word, FUTEX_PRIVATE_FLAG);
}

// Waits until `count` threads wait on `word`, for up to three seconds;
// whether they do.
static int until_waiting_as(int *word, long count, int private) {
	for(int tries = 0; tries < 3000; tries++) {
		if(futex_waiters_as(word, private) == count)
			return 1;
		sleep_ms(1);
	}
	return 0;
}

static int until_waiting(int *word, long count) {
	return until_waiting_as(word, count, FUTEX_PRIVATE_FLAG);
}

// A thread that waits on a futex word that holds `expected`, with the bit
// set `bits`, for up to ten seconds, and keeps what the call answered: as
// a private futex, or as a shared one if `private` is 0.
struct sleeper {
	int *word;
	int expected;
	unsigned bits;
	int private;
	pthread_t thread;
	atomic_int done;
	long result;
	int error;
};

static void *sleep_on(void *argument) {
	struct sleeper *sleeper = argument;
	struct timespec limit = timespec_of(now_ns(CLOCK_MONOTONIC) + 10000000000LL);
	sleeper->result = futex_call(sleeper->word, FUTEX_WAIT_BITSET | sleeper->private,
			sleeper->expected, &limit, sleeper->bits);
	sleeper->error = errno;
	atomic_store(&sleeper->done, 1);
	return NULL;
}

// Starts `sleeper` waiting on `word` while it holds `expected`, with
// FUTEX_PRIVATE_FLAG or not as `private` says.
static void start_sleeper_as(struct sleeper *sleeper, int *word, int expected, unsigned bits,
		int private) {
	sleeper->word = word;
	sleeper->expected = expected;
	sleeper->bits = bits;
	sleeper->private = private;
	sleeper->result = -2;
	sleeper->error = 0;
	atomic_store(&sleeper->done, 0);
	CHECK(pthread_create(&sleeper->thread, NULL, sleep_on, sleeper) == 0);
}

// Starts `sleeper` waiting on `word` as a private futex.
static void start_sleeper(struct sleeper *sleeper, int *word, int expected, unsigned bits) {
	start_sleeper_as(sleeper, word, expected, bits, FUTEX_PRIVATE_FLAG);
}

// Joins `sleeper`, and checks that a wake, not its time or an error, ended
// its wait.
static void check_woken(struct sleeper *sleeper) {
	CHECK(pthread_join(sleeper->thread, NULL) == 0);
	CHECK(sleeper->result == 0);
}

// Bit sets: a wake wakes only the waiters whose bit sets share a bit with
// its own, and a set of no bits is EINVAL for a wait and a wake.
static void futex_sets(void) {
	static int word;
	word = 0;
	CHECK_ERROR(futex_call(&word, FUTEX_WAIT_BITSET | FUTEX_PRIVATE_FLAG, 0, NULL, 0), EINVAL);
	CHECK_ERROR(futex_call(&word, FUTEX_WAKE_BITSET | FUTEX_PRIVATE_FLAG, 1, NULL, 0), EINVAL);
	static struct sleeper one, two;
	start_sleeper(&one, &word, 0, 1);
	start_sleeper(&two, &word, 0, 2 | 4);
	CHECK(until_waiting(&word, 2));
	CHECK(futex_call(&word, FUTEX_WAKE_BITSET | FUTEX_PRIVATE_FLAG, INT_MAX, NULL, 8) == 0);
	CHECK(futex_call(&word, FUTEX_WAKE_BITSET | FUTEX_PRIVATE_FLAG, INT_MAX, NULL, 4) == 1);
	check_woken(&two);
	CHECK(!atomic_load(&one.done));
	CHECK(futex_waiters(&word) == 1);
	CHECK(futex_call(&word, FUTEX_WAKE | FUTEX_PRIVATE_FLAG, INT_MAX, NULL, 0) == 1);
	check_woken(&one);
}

// Requeues: FUTEX_CMP_REQUEUE checks the word first (EAGAIN), negative
// counts are EINVAL, moved waiters wait on the second word without waking,
// and the call returns how many it woke and moved together.
static void futex_requeue(void) {
	static int first, second;
	first = 0;
	second = 0;
	static struct sleeper sleepers[3];
	for(int i = 0; i < 3; i++)
		start_sleeper(&sleepers[i], &first, 0, FUTEX_BITSET_MATCH_ANY);
	CHECK(until_waiting(&first, 3));
	CHECK_ERROR(futex_two(&first, FUTEX_CMP_REQUEUE, 0, INT_MAX, &second, 1), EAGAIN);
	CHECK_ERROR(futex_two(&first, FUTEX_CMP_REQUEUE, -1, 1, &second, 0), EINVAL);
	CHECK_ERROR(futex_two(&first, FUTEX_REQUEUE, 1, -1, &second, 0), EINVAL);
	CHECK(futex_waiters(&first) == 3);
	// None woken, two moved.
	CHECK(futex_two(&first, FUTEX_CMP_REQUEUE, 0, 2, &second, 0) == 2);
	CHECK(futex_waiters(&first) == 1);
	CHECK(futex_waiters(&second) == 2);
	for(int i = 0; i < 3; i++)
		CHECK(!atomic_load(&sleepers[i].done));
	// One woken on the second word, one moved back.
	CHECK(futex_two(&second, FUTEX_REQUEUE, 1, INT_MAX, &first, 0) == 2);
	CHECK(futex_waiters(&second) == 0);
	CHECK(futex_waiters(&first) == 2);
	CHECK(futex_call(&first, FUTEX_WAKE | FUTEX_PRIVATE_FLAG, INT_MAX, NULL, 0) == 2);
	for(int i = 0; i < 3; i++)
		check_woken(&sleepers[i]);
}

// FUTEX_WAKE_OP: the operation changes the second word, the first word's
// waiters wake, and the second's only if the comparison of its old value
// holds; an unknown operation is ENOSYS, and a second word that cannot be
// written EFAULT.
static void futex_wake_op(void) {
	static int first, second;
	first = 0;
	second = 5;
	CHECK_ERROR(futex_two(&first, FUTEX_WAKE_OP, 1, 1, &second, FUTEX_OP(7, 0, 0, 0)),
			ENOSYS);
	CHECK_ERROR(futex_two(&first, FUTEX_WAKE_OP, 1, 1, NULL, FUTEX_OP(FUTEX_OP_SET, 0, 0, 0)),
			EFAULT);
	CHECK(second == 5);
	static struct sleeper on_first, on_second;
	start_sleeper(&on_first, &first, 0, FUTEX_BITSET_MATCH_ANY);
	start_sleeper(&on_second, &second, 5, FUTEX_BITSET_MATCH_ANY);
	CHECK(until_waiting(&first, 1) && until_waiting(&second, 1));
	// 5 + 2, and 5 > 4: both wake.
	CHECK(futex_two(&first, FUTEX_WAKE_OP, 1, 1, &second,
			      FUTEX_OP(FUTEX_OP_ADD, 2, FUTEX_OP_CMP_GT, 4)) == 2);
	CHECK(second == 7);
	check_woken(&on_first);
	check_woken(&on_second);
	start_sleeper(&on_second, &second, 7, FUTEX_BITSET_MATCH_ANY);
	CHECK(until_waiting(&second, 1));
	// 7 is not 0: the word changes and no one wakes.
	CHECK(futex_two(&first, FUTEX_WAKE_OP, 1, 1, &second,
			      FUTEX_OP(FUTEX_OP_OR | FUTEX_OP_OPARG_SHIFT, 4, FUTEX_OP_CMP_EQ, 0)) == 0);
	CHECK(second == (7 | 16));
	CHECK(!atomic_load(&on_second.done));
	CHECK(futex_waiters(&second) == 1);
	CHECK(futex_call(&second, FUTEX_WAKE | FUTEX_PRIVATE_FLAG, 1, NULL, 0) == 1);
	check_woken(&on_second);
}

// The kernel's robust list records, as linux/futex.h has them.
struct linux_robust_list {
	struct linux_robust_list *next;
};

struct linux_robust_list_head {
	struct linux_robust_list list;
	long futex_offset;
	struct linux_robust_list *list_op_pending;
};

// A robust lock: its list entry, and its word.
struct robust_lock {
	struct linux_robust_list entry;
	int word;
};

// What the owner of the robust locks does: takes the locks, names them in
// its robust list, and ends once told to.
static struct robust_locks {
	struct linux_robust_list_head head;
	struct robust_lock waited, held, other, pending;
	atomic_int ready, go;
	int tid;
	long set;
} robust;

static void *robust_owner(void *argument) {
	(void)argument;
	robust.tid = (int)syscall(SYS_gettid);
	robust.waited.word = robust.tid | (int)FUTEX_WAITERS;
	robust.held.word = robust.tid;
	robust.other.word = 77;
	robust.pending.word = 0;
	robust.head.futex_offset = (long)offsetof(struct robust_lock, word);
	robust.head.list.next = &robust.waited.entry;
	robust.waited.entry.next = &robust.held.entry;
	robust.held.entry.next = &robust.other.entry;
	robust.other.entry.next = &robust.head.list;
	robust.head.list_op_pending = &robust.pending.entry;
	robust.set = syscall(SYS_set_robust_list, &robust.head, sizeof(robust.head));
	atomic_store(&robust.ready, 1);
	while(!atomic_load(&robust.go))
		sleep_ms(1);
	return NULL;
}

// A robust list: when its thread ends, each lock word it owns gets
// FUTEX_OWNER_DIED, keeping FUTEX_WAITERS, and a waiter on one with
// FUTEX_WAITERS wakes; a word another thread owns, and a pending entry's
// word that no one owns, are left as they are. A head of another size is
// EINVAL.
static void robust_list(void) {
	CHECK_ERROR(syscall(SYS_set_robust_list, &robust.head, sizeof(robust.head) + 1), EINVAL);
	memset(&robust, 0, sizeof(robust));
	pthread_t owner;
	CHECK(pthread_create(&owner, NULL, robust_owner, NULL) == 0);
	while(!atomic_load(&robust.ready))
		sleep_ms(1);
	CHECK(robust.set == 0);
	// The kernel wakes a robust lock's waiter as a shared futex's, as a C
	// library's robust mutexes wait.
	static struct sleeper sleeper;
	start_sleeper_as(&sleeper, &robust.waited.word, robust.tid | (int)FUTEX_WAITERS,
			FUTEX_BITSET_MATCH_ANY, 0);
	CHECK(until_waiting_as(&robust.waited.word, 1, 0));
	atomic_store(&robust.go, 1);
	CHECK(pthread_join(owner, NULL) == 0);
	check_woken(&sleeper);
	CHECK((unsigned)robust.waited.word == (FUTEX_WAITERS | FUTEX_OWNER_DIED));
	CHECK((unsigned)robust.held.word == FUTEX_OWNER_DIED);
	CHECK(robust.other.word == 77);
	CHECK(robust.pending.word == 0);
}

// What an unprivileged program may not do. io_uring is not there on Dukovo,
// and Linux may or may not have it, with a call that makes no ring; mount,
// reboot (with a magic number no reboot takes) and sethostname are for a
// privileged user, so they run as an unprivileged one only. A new user
// namespace is made by an unprivileged program on Dukovo and on a Linux
// machine that allows it; one that does not says EPERM.
static void refused(void) {
	struct { unsigned char bytes[120]; } params;
	memset(&params, 0, sizeof(params));
	errno = 0;
	long made = syscall(SYS_io_uring_setup, 0L, &params);
	CHECK(made == -1);
	CHECK(on_dukovo ? errno == ENOSYS : (errno == ENOSYS || errno == EPERM || errno == EINVAL));
	if(geteuid() == 0) {
		note("mount, reboot and sethostname are not tried as the superuser");
	} else {
		CHECK_ERROR(syscall(SYS_mount, "linux-core", scratch, "tmpfs", 0L, NULL), EPERM);
		CHECK_ERROR(syscall(SYS_reboot, 0L, 0L, 0L, NULL), EPERM);
		CHECK_ERROR(syscall(SYS_sethostname, "linux-core", 10L), EPERM);
	}
	fflush(stdout);
	long pid = syscall(SYS_clone, (long)(CLONE_NEWUSER | SIGCHLD), 0L, 0L, 0L, 0L);
	if(pid == 0)
		_exit(0);
	if(pid > 0)
		CHECK_EXITED(pid, 0);
	else
		CHECK(!on_dukovo && errno == EPERM);
}

// The identity calls agree with what the program was started with: the
// auxiliary vector's user and group numbers are the calls', as is the
// real, effective and saved user number, and the page size is 4096. A
// setter that changes nothing succeeds, and one that would change
// something is refused to an unprivileged user.
static void ids(void) {
	errno = 0;
	unsigned long at_uid = getauxval(AT_UID), at_euid = getauxval(AT_EUID);
	unsigned long at_gid = getauxval(AT_GID), at_egid = getauxval(AT_EGID);
	CHECK(errno == 0);
	CHECK(at_uid == getuid() && at_euid == geteuid());
	CHECK(at_gid == getgid() && at_egid == getegid());
	unsigned real, effective, saved;
	CHECK(syscall(SYS_getresuid, &real, &effective, &saved) == 0);
	CHECK(real == getuid() && effective == geteuid());
	CHECK(getauxval(AT_PAGESZ) == PAGE);
	CHECK(getauxval(AT_SECURE) == 0);
	CHECK(getauxval(AT_RANDOM) != 0);
	CHECK(getgroups(0, NULL) >= 0);
	if(geteuid() != 0) {
		CHECK(setuid(getuid()) == 0);
		CHECK_ERROR(setuid(getuid() + 1), EPERM);
		CHECK_ERROR(setgid(getgid() + 1), EPERM);
	}
}

// New descriptors take the lowest free number: with 0 closed an open gives
// 0, a hole in the numbers is filled before any higher number, F_DUPFD
// takes the lowest from its minimum, dup2 onto itself gives the descriptor
// and dup3 refuses it, and O_CLOEXEC shows in the descriptor's flags.
static void fd_lowest(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "descriptors");
	snprintf(path, sizeof(path), "%s/file", directory);
	make_file(path, 1, 'f', 0644);
	int saved = dup(0);
	CHECK(saved >= 3);
	CHECK(close(0) == 0);
	int fd = open(path, O_RDONLY);
	CHECK(fd == 0);
	CHECK(dup2(saved, 0) == 0);
	CHECK(close(saved) == 0);

	int first = open(path, O_RDONLY), second = open(path, O_RDONLY);
	int third = open(path, O_RDONLY);
	CHECK(first >= 0 && second == first + 1 && third == second + 1);
	CHECK(close(second) == 0);
	int again = open(path, O_RDONLY);
	CHECK(again == second);
	CHECK((fcntl(again, F_GETFD) & FD_CLOEXEC) == 0);
	int cloexec = open(path, O_RDONLY | O_CLOEXEC);
	CHECK(cloexec == third + 1);
	CHECK((fcntl(cloexec, F_GETFD) & FD_CLOEXEC) != 0);
	int from_ten = fcntl(first, F_DUPFD, 10);
	CHECK(from_ten >= 10);
	int dup_cloexec = fcntl(first, F_DUPFD_CLOEXEC, 10);
	CHECK(dup_cloexec > from_ten);
	CHECK((fcntl(dup_cloexec, F_GETFD) & FD_CLOEXEC) != 0);
	CHECK(dup2(first, first) == first);
	CHECK_ERROR(dup3(first, first, 0), EINVAL);
	CHECK(dup3(first, third, O_CLOEXEC) == third);
	CHECK((fcntl(third, F_GETFD) & FD_CLOEXEC) != 0);
	int open_fds[] = {first, again, third, cloexec, from_ten, dup_cloexec};
	for(size_t i = 0; i < sizeof(open_fds) / sizeof(open_fds[0]); i++)
		close(open_fds[i]);
}

// How many threads make files at once, and how many each makes.
enum { MAKERS = 4, FILES_EACH = 200 };

struct maker {
	const char *directory;
	int number;
	int failed;
	int error;
};

// Makes new files, each of which only this thread makes, and closes them:
// how many could not be made, and the last errno.
static void *make_files(void *argument) {
	struct maker *maker = argument;
	char path[PATH_MAX];
	for(int i = 0; i < FILES_EACH; i++) {
		snprintf(path, sizeof(path), "%s/%d-%d", maker->directory, maker->number, i);
		int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
		if(fd < 0) {
			maker->failed++;
			maker->error = errno;
			continue;
		}
		close(fd);
	}
	return NULL;
}

// Threads that make files at the same moment do not get in each other's
// way: no open finds that its descriptor went to another thread, and with
// it the file that it has just made.
static void opens_at_once(void) {
	char directory[512];
	make_directory(directory, sizeof(directory), "at-once");
	struct maker makers[MAKERS];
	pthread_t threads[MAKERS];
	int made = 0;
	for(; made < MAKERS; made++) {
		makers[made] = (struct maker){.directory = directory, .number = made};
		if(pthread_create(&threads[made], NULL, make_files, &makers[made]) != 0) {
			FAIL("a thread is made");
			break;
		}
	}
	for(int i = 0; i < made; i++) {
		CHECK(pthread_join(threads[i], NULL) == 0);
		errno = makers[i].error;
		CHECK(makers[i].failed == 0);
	}
}

// umask returns the old mask and sets the new one, which clears bits of the
// mode a file or directory is made with.
static void umask_case(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "umask");
	mode_t old = umask(027);
	CHECK(umask(027) == 027);
	snprintf(path, sizeof(path), "%s/file", directory);
	int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0666);
	CHECK(fd >= 0);
	struct stat st;
	CHECK(fstat(fd, &st) == 0 && (st.st_mode & 0777) == 0640);
	CHECK(close(fd) == 0);
	snprintf(path, sizeof(path), "%s/folder", directory);
	CHECK(mkdir(path, 0777) == 0);
	CHECK(stat(path, &st) == 0 && (st.st_mode & 0777) == 0750);
	CHECK(umask(0) == 027);
	snprintf(path, sizeof(path), "%s/open", directory);
	fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0666);
	CHECK(fd >= 0);
	CHECK(fstat(fd, &st) == 0 && (st.st_mode & 0777) == 0666);
	CHECK(close(fd) == 0);
	CHECK(umask(old) == 0);
}

// Opens a new pseudo-terminal: its master, and the terminal. Returns 0, with
// both closed, where there is none to open.
static int open_terminal(int *master, int *slave) {
	const char *devices = on_dukovo ? "/devices" : "/dev";
	char path[64];
	snprintf(path, sizeof(path), "%s/ptmx", devices);
	*master = open(path, O_RDWR | O_NOCTTY | O_CLOEXEC);
	if(*master < 0) {
		skip("no pseudo-terminals");
		return 0;
	}
	unsigned number = 0;
	int unlock = 0;
	CHECK(ioctl(*master, TIOCGPTN, &number) == 0);
	CHECK(ioctl(*master, TIOCSPTLCK, &unlock) == 0);
	snprintf(path, sizeof(path), "%s/pts/%u", devices, number);
	*slave = open(path, O_RDWR | O_NOCTTY | O_CLOEXEC);
	CHECK(*slave >= 0);
	if(*slave < 0) {
		close(*master);
		return 0;
	}
	return 1;
}

// A pseudo-terminal's settings through the C library's termios calls,
// which move one of the kernel's two records: isatty says yes for the
// terminal and no, with ENOTTY, for a file; a new terminal is canonical and
// echoes; cfmakeraw's settings are kept, and the terminal then hands over
// bytes as they come; tcdrain (TCSBRK) and the window size answer.
static void terminal(void) {
	int master, slave;
	if(!open_terminal(&master, &slave))
		return;
	CHECK(isatty(slave) == 1);
	char directory[512], file[PATH_MAX];
	make_directory(directory, sizeof(directory), "terminal");
	snprintf(file, sizeof(file), "%s/file", directory);
	make_file(file, 1, 'f', 0644);
	int plain = open(file, O_RDONLY | O_CLOEXEC);
	CHECK(plain >= 0);
	errno = 0;
	CHECK(isatty(plain) == 0 && errno == ENOTTY);
	close(plain);

	struct termios settings;
	CHECK(tcgetattr(slave, &settings) == 0);
	CHECK((settings.c_lflag & (ICANON | ECHO)) == (ICANON | ECHO));
	CHECK(settings.c_cc[VINTR] == 3 && settings.c_cc[VEOF] == 4);
	cfmakeraw(&settings);
	settings.c_cc[VMIN] = 1;
	settings.c_cc[VTIME] = 0;
	CHECK(tcsetattr(slave, TCSANOW, &settings) == 0);
	struct termios again;
	memset(&again, 0, sizeof(again));
	CHECK(tcgetattr(slave, &again) == 0);
	CHECK((again.c_lflag & (ICANON | ECHO | ISIG)) == 0);
	CHECK(again.c_iflag == settings.c_iflag && again.c_oflag == settings.c_oflag);
	CHECK(again.c_cc[VMIN] == 1 && again.c_cc[VTIME] == 0);

	CHECK(write(master, "ab", 2) == 2);
	char got[2];
	size_t have = 0;
	while(have < sizeof(got)) {
		ssize_t n = read(slave, got + have, sizeof(got) - have);
		if(n <= 0) {
			FAIL("read from the raw terminal");
			break;
		}
		have += (size_t)n;
	}
	CHECK(have == 2 && memcmp(got, "ab", 2) == 0);
	CHECK(tcdrain(slave) == 0);
	struct winsize size;
	CHECK(ioctl(slave, TIOCGWINSZ, &size) == 0);
	close(slave);
	close(master);
}

// Linux's struct termios2, with the speeds in bits per second, and the
// requests that move it. <asm/termbits.h> has them, and no program may
// include that beside <termios.h>.
struct terminal_settings {
	unsigned iflag, oflag, cflag, lflag;
	unsigned char line, cc[19];
	unsigned ispeed, ospeed;
};
#define GET_SETTINGS _IOR('T', 0x2a, struct terminal_settings)
#define SET_SETTINGS _IOW('T', 0x2b, struct terminal_settings)
#define SET_SETTINGS_SENT _IOW('T', 0x2c, struct terminal_settings)
#define SET_SETTINGS_FLUSH _IOW('T', 0x2d, struct terminal_settings)
// The bits of cflag that hold the speed's code, two codes, and the one that
// says the speed is the record's number. glibc's B9600 is a code only
// before 2.42, and 9600 since.
#define SPEED_CODE 010017u
#define SPEED_9600 015u
#define SPEED_38400 017u
#define SPEED_OTHER 010000u

// A terminal's settings through TCGETS2 and TCSETS2, which glibc asks with
// since 2.42, made directly so that every C library checks them: isatty and
// with it a shell's prompt rest on the first. The speeds are in bits per
// second; any speed is kept, through the older requests too; TCSETSF2 drops
// what was typed and not read, and the other two keep it.
static void terminal_speeds(void) {
	int master, slave;
	if(!open_terminal(&master, &slave))
		return;
	struct terminal_settings settings, again;
	memset(&settings, 0xff, sizeof(settings));
	CHECK(ioctl(slave, GET_SETTINGS, &settings) == 0);
	CHECK((settings.lflag & (ICANON | ECHO)) == (ICANON | ECHO));
	CHECK(settings.cc[VINTR] == 3 && settings.cc[VEOF] == 4);
	CHECK((settings.cflag & SPEED_CODE) == SPEED_38400);
	CHECK(settings.ispeed == 38400 && settings.ospeed == 38400);

	settings.lflag &= ~(unsigned)(ICANON | ECHO);
	settings.cc[VMIN] = 0;
	settings.cc[VTIME] = 0;
	settings.cflag = (settings.cflag & ~SPEED_CODE) | SPEED_OTHER;
	settings.ispeed = settings.ospeed = 250000;
	CHECK(ioctl(slave, SET_SETTINGS, &settings) == 0);
	CHECK(ioctl(slave, GET_SETTINGS, &again) == 0);
	CHECK(memcmp(&again, &settings, sizeof(again)) == 0);

	// The older record has no room for the speed, and setting what it
	// says changes none.
	unsigned char older[64];
	CHECK(ioctl(slave, TCGETS, older) == 0);
	CHECK(memcmp(older, &settings, offsetof(struct terminal_settings, ispeed)) == 0);
	CHECK(ioctl(slave, TCSETS, older) == 0);
	CHECK(ioctl(slave, GET_SETTINGS, &again) == 0);
	CHECK(memcmp(&again, &settings, sizeof(again)) == 0);

	// A code's speed is the code's, whatever the record's numbers say.
	settings.cflag = (settings.cflag & ~SPEED_CODE) | SPEED_9600;
	CHECK(ioctl(slave, SET_SETTINGS_SENT, &settings) == 0);
	CHECK(ioctl(slave, GET_SETTINGS, &again) == 0);
	CHECK((again.cflag & SPEED_CODE) == SPEED_9600);
	CHECK(again.ispeed == 9600 && again.ospeed == 9600);

	char got[4];
	CHECK(write(master, "ab", 2) == 2);
	CHECK(ioctl(slave, SET_SETTINGS, &again) == 0);
	CHECK(ioctl(slave, SET_SETTINGS_SENT, &again) == 0);
	struct pollfd typed = {.fd = slave, .events = POLLIN};
	CHECK(poll(&typed, 1, 5000) == 1);
	CHECK(ioctl(slave, SET_SETTINGS_FLUSH, &again) == 0);
	CHECK(read(slave, got, sizeof(got)) == 0);

	CHECK_ERROR(ioctl(slave, GET_SETTINGS, (void *)1), EFAULT);
	CHECK_ERROR(ioctl(slave, SET_SETTINGS, (void *)1), EFAULT);
	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK_ERROR(ioctl(fds[0], GET_SETTINGS, &again), ENOTTY);
	close(fds[0]);
	close(fds[1]);
	close(slave);
	close(master);
}

// Waiting on many descriptors, vectored I/O and the calls on a descriptor
// that older programs rarely make. Each case makes the call itself where the
// C library's wrapper would hide the rule it checks.

// The soft RLIMIT_NOFILE set to `limit`, and `saved` is what it was; the
// hard limit stays. Returns 0 if the hard limit is below `limit`, which a
// case cannot go on without.
static int set_file_limit(rlim_t limit, struct rlimit *saved) {
	if(getrlimit(RLIMIT_NOFILE, saved) != 0 || saved->rlim_max < limit)
		return 0;
	struct rlimit set = {limit, saved->rlim_max};
	return setrlimit(RLIMIT_NOFILE, &set) == 0;
}

// poll and ppoll take as many entries as the soft RLIMIT_NOFILE says, which
// a program raises to wait on thousands of descriptors, and fail with
// EINVAL past it, even by one entry that a fixed table of 4,096 would
// hold. 4,000 fits under the hard limit of 4,096 that a program has unless
// whoever started it gave it more. An entry with a negative descriptor is
// left out. A socket whose peer has gone reports POLLRDHUP only to a poll
// that asks.
static void poll_many(void) {
	enum { ENTRIES = 4000 };
	struct rlimit saved;
	if(!set_file_limit(ENTRIES, &saved)) {
		skip("the hard limit on descriptors is below 4000");
		return;
	}
	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK(write(fds[1], "x", 1) == 1);
	struct pollfd *list = calloc(ENTRIES + 1, sizeof(*list));
	CHECK(list != NULL);
	if(list) {
		for(int i = 0; i <= ENTRIES; i++)
			list[i].fd = -1;
		list[0].fd = fds[0];
		list[0].events = POLLIN;
		list[ENTRIES - 1].fd = fds[1];
		list[ENTRIES - 1].events = POLLOUT;
		list[ENTRIES / 2].fd = fds[0];
		list[ENTRIES / 2].events = POLLOUT;
		CHECK(poll(list, ENTRIES, 0) == 2);
		CHECK(list[0].revents == POLLIN && list[ENTRIES - 1].revents == POLLOUT);
		CHECK(list[ENTRIES / 2].revents == 0 && list[1].revents == 0);
		CHECK_ERROR(poll(list, ENTRIES + 1, 0), EINVAL);

		struct timespec none = {0, 0};
		CHECK(ppoll(list, ENTRIES, &none, NULL) == 2);
		CHECK(list[0].revents == POLLIN && list[ENTRIES - 1].revents == POLLOUT);
		CHECK_ERROR(ppoll(list, ENTRIES + 1, &none, NULL), EINVAL);
		free(list);
	}
	close(fds[0]);
	close(fds[1]);

	int pair[2];
	CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
	CHECK(close(pair[1]) == 0);
	struct pollfd asked = {pair[0], POLLIN | POLLRDHUP, 0};
	CHECK(poll(&asked, 1, 0) == 1);
	CHECK((asked.revents & POLLRDHUP) != 0);
	struct pollfd unasked = {pair[0], POLLIN, 0};
	CHECK(poll(&unasked, 1, 0) == 1);
	CHECK((unasked.revents & POLLRDHUP) == 0);
	close(pair[0]);
	CHECK(setrlimit(RLIMIT_NOFILE, &saved) == 0);
}

// Sets the bit of descriptor `fd` in the descriptor set of `bytes` bytes.
static void set_bit(unsigned char *set, int fd) {
	set[fd / 8] |= (unsigned char)(1 << (fd % 8));
}

// Whether the bit of descriptor `fd` is set in the descriptor set.
static int bit_is_set(const unsigned char *set, int fd) {
	return (set[fd / 8] >> (fd % 8)) & 1;
}

// select takes as many descriptors as `nfds` says, past FD_SETSIZE, in sets
// the program makes as large as it needs, when it may have that many
// descriptors; a descriptor that is not open is EBADF.
static void select_large(void) {
	enum { NFDS = 2000, FIRST = 1500, SECOND = 1999 };
	struct rlimit saved;
	if(!set_file_limit(NFDS, &saved)) {
		skip("the hard limit on descriptors is below 2000");
		return;
	}
	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK(write(fds[1], "x", 1) == 1);
	CHECK(dup2(fds[0], FIRST) == FIRST);
	CHECK(dup2(fds[1], SECOND) == SECOND);
	size_t bytes = (NFDS + 63) / 64 * 8;
	unsigned char *read_set = calloc(1, bytes), *write_set = calloc(1, bytes);
	CHECK(read_set != NULL && write_set != NULL);
	if(read_set && write_set) {
		struct timeval none = {0, 0};
		set_bit(read_set, FIRST);
		set_bit(write_set, SECOND);
		CHECK(select(NFDS, (fd_set *)read_set, (fd_set *)write_set, NULL, &none) == 2);
		CHECK(bit_is_set(read_set, FIRST) && bit_is_set(write_set, SECOND));

		memset(read_set, 0, bytes);
		set_bit(read_set, FIRST);
		struct timespec at_once = {0, 0};
		long ready = syscall(SYS_pselect6, (long)NFDS, read_set, NULL, NULL, &at_once, NULL);
		CHECK(ready == 1 && bit_is_set(read_set, FIRST));

		memset(read_set, 0, bytes);
		set_bit(read_set, 1700);
		CHECK_ERROR(select(NFDS, (fd_set *)read_set, NULL, NULL, &none), EBADF);
	}
	free(read_set);
	free(write_set);
	close(FIRST);
	close(SECOND);
	close(fds[0]);
	close(fds[1]);
	CHECK(setrlimit(RLIMIT_NOFILE, &saved) == 0);
}

// writev of two buffers is one write: a process blocked in a read of a pipe
// gets both, for a write of up to PIPE_BUF bytes, never the first alone.
// The parent waits for the reader's answer before each round, so that the
// reader is blocked in its read every time.
static void writev_pipe(void) {
	enum { PART = 100, ROUNDS = 200 };
	int data[2], answer[2];
	CHECK(pipe(data) == 0 && pipe(answer) == 0);
	fflush(stdout);
	pid_t pid = fork();
	if(pid == 0) {
		close(data[1]);
		close(answer[0]);
		for(int round = 0; round < ROUNDS; round++) {
			char got[4 * PART];
			ssize_t n = read(data[0], got, sizeof(got));
			char whole = n == 2 * PART ? 'y' : 'n';
			for(int i = 0; whole == 'y' && i < PART; i++)
				if(got[i] != 'a' || got[PART + i] != 'b')
					whole = 'n';
			if(write(answer[1], &whole, 1) != 1)
				_exit(2);
		}
		_exit(0);
	}
	CHECK(pid > 0);
	close(data[0]);
	close(answer[1]);
	char first[PART], second[PART];
	memset(first, 'a', sizeof(first));
	memset(second, 'b', sizeof(second));
	struct iovec parts[2] = {{first, sizeof(first)}, {second, sizeof(second)}};
	for(int round = 0; round < ROUNDS; round++) {
		CHECK(writev(data[1], parts, 2) == 2 * PART);
		char whole = 0;
		CHECK(read(answer[0], &whole, 1) == 1 && whole == 'y');
		if(whole != 'y')
			break;
	}
	CHECK_EXITED(pid, 0);
	close(data[1]);
	close(answer[0]);

	// readv scatters one read over its buffers, and a buffer of no bytes
	// is passed over.
	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK(write(fds[1], "abcdefgh", 8) == 8);
	char one[2], two[3], three[8];
	struct iovec scattered[4] = {{one, sizeof(one)}, {NULL, 0}, {two, sizeof(two)},
			{three, sizeof(three)}};
	CHECK(readv(fds[0], scattered, 4) == 8);
	CHECK(memcmp(one, "ab", 2) == 0 && memcmp(two, "cde", 3) == 0 && memcmp(three, "fgh", 3) == 0);
	CHECK(writev(fds[1], scattered, 0) == 0);
	volatile int negative = -1;
	CHECK_ERROR(writev(fds[1], scattered, negative), EINVAL);
	close(fds[0]);
	close(fds[1]);
}

// F_SETOWN and F_GETOWN keep a description's owner: a process, or with a
// negative number a process group; F_SETOWN_EX and F_GETOWN_EX give it as a
// kind and a number. The owner is kept with the description, so a copy made
// by dup sees it. FIOASYNC, which nginx asks of each channel to a worker,
// is taken on a pipe and a socket, with no owner to signal.
static void owner(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	int fd = fds[0];
	CHECK(fcntl(fd, F_GETOWN) == 0);
	pid_t self = getpid(), group = getpgrp();
	CHECK(fcntl(fd, F_SETOWN, self) == 0);
	CHECK(fcntl(fd, F_GETOWN) == self);
	struct f_owner_ex ex;
	memset(&ex, 0xff, sizeof(ex));
	CHECK(fcntl(fd, F_GETOWN_EX, &ex) == 0);
	CHECK(ex.type == F_OWNER_PID && ex.pid == self);

	CHECK(fcntl(fd, F_SETOWN, -group) == 0);
	CHECK(fcntl(fd, F_GETOWN) == -group);
	CHECK(fcntl(fd, F_GETOWN_EX, &ex) == 0);
	CHECK(ex.type == F_OWNER_PGRP && ex.pid == group);

	pid_t thread = (pid_t)syscall(SYS_gettid);
	ex.type = F_OWNER_TID;
	ex.pid = thread;
	CHECK(fcntl(fd, F_SETOWN_EX, &ex) == 0);
	memset(&ex, 0xff, sizeof(ex));
	CHECK(fcntl(fd, F_GETOWN_EX, &ex) == 0);
	CHECK(ex.type == F_OWNER_TID && ex.pid == thread);
	int copy = dup(fd);
	CHECK(copy >= 0);
	CHECK(fcntl(copy, F_GETOWN) == thread);

	ex.type = 99;
	ex.pid = self;
	CHECK_ERROR(fcntl(fd, F_SETOWN_EX, &ex), EINVAL);
	ex.type = F_OWNER_PID;
	ex.pid = -1;
	CHECK_ERROR(fcntl(fd, F_SETOWN_EX, &ex), ESRCH);
	CHECK_ERROR(fcntl(fd, F_SETOWN_EX, NULL), EFAULT);
	CHECK_ERROR(fcntl(fd, F_GETOWN_EX, NULL), EFAULT);
	CHECK_ERROR(fcntl(fd, F_SETOWN, 2000000000), ESRCH);
	CHECK_ERROR(fcntl(fd, F_SETOWN, INT_MIN), EINVAL);
	CHECK(fcntl(fd, F_GETOWN) == thread);

	CHECK(fcntl(fd, F_SETOWN, 0) == 0);
	CHECK(fcntl(fd, F_GETOWN) == 0);
	CHECK_ERROR(fcntl(-1, F_GETOWN), EBADF);

	int on = 1, off = 0;
	CHECK(ioctl(fd, FIOASYNC, &on) == 0);
	CHECK(ioctl(fd, FIOASYNC, &off) == 0);
	int pair[2];
	CHECK(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	CHECK(ioctl(pair[0], FIOASYNC, &on) == 0);
	CHECK(ioctl(pair[0], FIOASYNC, &off) == 0);
	CHECK_ERROR(ioctl(pair[0], FIOASYNC, NULL), EFAULT);
	close(pair[0]);
	close(pair[1]);
	close(copy);
	close(fds[0]);
	close(fds[1]);
}

// FIONREAD on a file is its size less the description's offset, and no
// offset a read or a seek moves it past the end gives a different count; a
// pread leaves it as it was.
static void fionread_file(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "readable");
	snprintf(path, sizeof(path), "%s/file", directory);
	make_file(path, 1000, 'f', 0644);
	int fd = open(path, O_RDONLY);
	CHECK(fd >= 0);
	int count = -1;
	CHECK(ioctl(fd, FIONREAD, &count) == 0 && count == 1000);
	char chunk[300];
	CHECK(read(fd, chunk, sizeof(chunk)) == (ssize_t)sizeof(chunk));
	CHECK(ioctl(fd, FIONREAD, &count) == 0 && count == 700);
	CHECK(pread(fd, chunk, 10, 0) == 10);
	CHECK(ioctl(fd, FIONREAD, &count) == 0 && count == 700);
	CHECK(lseek(fd, 100, SEEK_SET) == 100);
	CHECK(ioctl(fd, FIONREAD, &count) == 0 && count == 900);
	CHECK(lseek(fd, 0, SEEK_END) == 1000);
	CHECK(ioctl(fd, FIONREAD, &count) == 0 && count == 0);
	close(fd);

	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK(write(fds[1], "hello", 5) == 5);
	CHECK(ioctl(fds[0], FIONREAD, &count) == 0 && count == 5);
	close(fds[0]);
	close(fds[1]);
}

// Reads `count` bytes from `fd` into `buffer`: 1 if every one of them is
// `fill`, else 0.
static int read_filled(int fd, char *buffer, size_t count, char fill) {
	size_t done = 0;
	while(done < count) {
		ssize_t got = read(fd, buffer + done, count - done);
		if(got <= 0)
			return 0;
		done += (size_t)got;
	}
	for(size_t i = 0; i < count; i++)
		if(buffer[i] != fill)
			return 0;
	return 1;
}

// sendfile copies a file to a socket or to another file: from the offset
// it is given, which moves past what was sent while the file's own offset
// stays, or with none from the file's offset, which moves. A count past
// the end stops there, and at the end it sends nothing. A negative offset
// and a destination that appends are EINVAL, and a source not open for
// reading is EBADF. nginx's images serve their files with it.
static void sendfile_case(void) {
	char directory[512], path[PATH_MAX], copied[PATH_MAX], appended[PATH_MAX];
	make_directory(directory, sizeof(directory), "sent");
	snprintf(path, sizeof(path), "%s/file", directory);
	snprintf(copied, sizeof(copied), "%s/copy", directory);
	snprintf(appended, sizeof(appended), "%s/appended", directory);
	make_file(path, 10000, 's', 0644);
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	int pair[2];
	CHECK(fd >= 0 && socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
	if(fd < 0)
		return;
	char got[3000];
	off_t at = 1000;
	CHECK(sendfile(pair[0], fd, &at, 3000) == 3000);
	CHECK(at == 4000 && lseek(fd, 0, SEEK_CUR) == 0);
	CHECK(read_filled(pair[1], got, 3000, 's'));
	CHECK(sendfile(pair[0], fd, NULL, 2000) == 2000);
	CHECK(lseek(fd, 0, SEEK_CUR) == 2000);
	CHECK(read_filled(pair[1], got, 2000, 's'));
	at = 9000;
	CHECK(sendfile(pair[0], fd, &at, 3000) == 1000);
	CHECK(at == 10000);
	CHECK(read_filled(pair[1], got, 1000, 's'));
	CHECK(sendfile(pair[0], fd, &at, 10) == 0);
	CHECK(sendfile(pair[0], fd, NULL, 0) == 0);

	int copy = open(copied, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0644);
	CHECK(copy >= 0);
	at = 0;
	CHECK(sendfile(copy, fd, &at, 2500) == 2500);
	struct stat status;
	CHECK(fstat(copy, &status) == 0 && status.st_size == 2500);

	at = -1;
	CHECK_ERROR(sendfile(pair[0], fd, &at, 10), EINVAL);
	int appending = open(appended, O_WRONLY | O_CREAT | O_EXCL | O_APPEND | O_CLOEXEC, 0644);
	CHECK(appending >= 0);
	CHECK_ERROR(sendfile(appending, fd, NULL, 10), EINVAL);
	CHECK_ERROR(sendfile(pair[0], copy, NULL, 10), EBADF);
	close(appending);
	close(copy);
	close(pair[0]);
	close(pair[1]);
	close(fd);
}

// Whether the `count` bytes at `bytes` are all `value`.
static int filled_with(const char *bytes, size_t count, char value) {
	for(size_t i = 0; i < count; i++)
		if(bytes[i] != value)
			return 0;
	return 1;
}

// fallocate with mode 0 makes a file at least as long as the range, whose
// new bytes read as zeros, and never shorter; with FALLOC_FL_KEEP_SIZE it
// leaves the length. Its errors come in Linux's order: a range that is not
// one, a mode it has not, a descriptor not open for writing, a pipe, a
// device and an end past the largest offset. Dukovo punches no holes.
static void fallocate_case(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "allocated");
	snprintf(path, sizeof(path), "%s/file", directory);
	make_file(path, 100, 'f', 0644);
	int fd = open(path, O_RDWR | O_CLOEXEC);
	CHECK(fd >= 0);
	if(fd < 0)
		return;
	struct stat status;
	CHECK(syscall(SYS_fallocate, fd, 0, 0L, 50L) == 0);
	CHECK(fstat(fd, &status) == 0 && status.st_size == 100);
	CHECK(syscall(SYS_fallocate, fd, 0, 90L, 4000L) == 0);
	CHECK(fstat(fd, &status) == 0 && status.st_size == 4090);
	char got[4000];
	CHECK(pread(fd, got, 10, 90) == 10 && filled_with(got, 10, 'f'));
	CHECK(pread(fd, got, 3990, 100) == 3990 && filled_with(got, 3990, 0));
	CHECK(syscall(SYS_fallocate, fd, 0x01, 0L, 10000L) == 0);
	CHECK(fstat(fd, &status) == 0 && status.st_size == 4090);
	if(on_dukovo)
		CHECK_ERROR(syscall(SYS_fallocate, fd, 0x03, 0L, 10L), EOPNOTSUPP);

	CHECK_ERROR(syscall(SYS_fallocate, fd, 0, -1L, 10L), EINVAL);
	CHECK_ERROR(syscall(SYS_fallocate, fd, 0, 0L, 0L), EINVAL);
	CHECK_ERROR(syscall(SYS_fallocate, fd, 0x100, 0L, 10L), EOPNOTSUPP);
	CHECK_ERROR(syscall(SYS_fallocate, fd, 0, INT64_MAX - 10, 100L), EFBIG);
	int reading = open(path, O_RDONLY | O_CLOEXEC);
	CHECK(reading >= 0);
	CHECK_ERROR(syscall(SYS_fallocate, reading, 0, 0L, 0L), EINVAL);
	CHECK_ERROR(syscall(SYS_fallocate, reading, 0, 0L, 10L), EBADF);
	int ends[2];
	CHECK(pipe2(ends, O_CLOEXEC) == 0);
	CHECK_ERROR(syscall(SYS_fallocate, ends[1], 0, 0L, 10L), ESPIPE);
	int null = open("/dev/null", O_WRONLY | O_CLOEXEC);
	CHECK(null >= 0);
	CHECK_ERROR(syscall(SYS_fallocate, null, 0, 0L, 10L), ENODEV);
	CHECK_ERROR(syscall(SYS_fallocate, 9999, 0, -1L, 10L), EBADF);
	close(null);
	close(ends[0]);
	close(ends[1]);
	close(reading);
	close(fd);
}

// The NUMA node whose directory in /sys lists CPU `cpu`; -1 if none does,
// as where there is no /sys.
static int node_of_cpu(unsigned cpu) {
	for(int node = 0; node < 64; node++) {
		char path[64];
		snprintf(path, sizeof(path), "/sys/devices/system/node/node%d/cpulist", node);
		FILE *list = fopen(path, "r");
		if(!list)
			continue;
		unsigned first, last;
		int found = 0;
		while(!found && fscanf(list, "%u", &first) == 1) {
			last = first;
			int next = fgetc(list);
			if(next == '-') {
				if(fscanf(list, "%u", &last) != 1)
					break;
				next = fgetc(list);
			}
			found = cpu >= first && cpu <= last;
			if(next != ',')
				break;
		}
		fclose(list);
		if(found)
			return node;
	}
	return -1;
}

// getcpu names the CPU the thread runs on, which a thread pinned to one
// finds again, and that CPU's NUMA node; either pointer may be null, and
// one that cannot be written is EFAULT.
static void getcpu_case(void) {
	unsigned cpu = ~0u, node = ~0u;
	CHECK(syscall(SYS_getcpu, &cpu, &node, NULL) == 0);
	CHECK(cpu < 4096 && node < 1024);
	CHECK(syscall(SYS_getcpu, &cpu, NULL, NULL) == 0);
	CHECK(syscall(SYS_getcpu, NULL, &node, NULL) == 0);
	CHECK(syscall(SYS_getcpu, NULL, NULL, NULL) == 0);
	CHECK_ERROR(syscall(SYS_getcpu, (unsigned *)8, NULL, NULL), EFAULT);
	CHECK_ERROR(syscall(SYS_getcpu, NULL, (unsigned *)8, NULL), EFAULT);

	cpu_set_t allowed;
	CHECK(sched_getaffinity(0, sizeof(allowed), &allowed) == 0);
	int first = -1, last = -1;
	for(int i = 0; i < CPU_SETSIZE; i++) {
		if(!CPU_ISSET(i, &allowed))
			continue;
		if(first < 0)
			first = i;
		last = i;
	}
	CHECK(first >= 0);
	int wanted[2] = {first, last};
	for(int round = 0; first >= 0 && round < 2; round++) {
		cpu_set_t only;
		CPU_ZERO(&only);
		CPU_SET(wanted[round], &only);
		CHECK(sched_setaffinity(0, sizeof(only), &only) == 0);
		// The thread is on the CPU as the call returns on Linux; give
		// another system a moment to move it.
		for(int tries = 0; tries < 100; tries++) {
			cpu = node = ~0u;
			CHECK(syscall(SYS_getcpu, &cpu, &node, NULL) == 0);
			if(cpu == (unsigned)wanted[round])
				break;
			sleep_ms(1);
		}
		CHECK(cpu == (unsigned)wanted[round]);
		int listed = node_of_cpu(cpu);
		CHECK(listed < 0 || node == (unsigned)listed);
	}
	CHECK(sched_setaffinity(0, sizeof(allowed), &allowed) == 0);
}

// The address of the function `name` the vDSO exports, or null: looked up
// through its hash table, as a C library looks it up.
static void *vdso_function(const char *name) {
	uintptr_t base = getauxval(AT_SYSINFO_EHDR);
	if(!base)
		return NULL;
	const Elf64_Ehdr *header = (const Elf64_Ehdr *)base;
	const Elf64_Phdr *segments = (const Elf64_Phdr *)(base + header->e_phoff);
	const Elf64_Dyn *dynamic = NULL;
	uintptr_t bias = 0;
	int loaded = 0;
	for(int i = 0; i < header->e_phnum; i++) {
		if(segments[i].p_type == PT_LOAD && !loaded) {
			bias = base + segments[i].p_offset - segments[i].p_vaddr;
			loaded = 1;
		} else if(segments[i].p_type == PT_DYNAMIC) {
			dynamic = (const Elf64_Dyn *)(base + segments[i].p_offset);
		}
	}
	if(!loaded || !dynamic)
		return NULL;
	const uint32_t *hash = NULL;
	const Elf64_Sym *symbols = NULL;
	const char *strings = NULL;
	for(; dynamic->d_tag != DT_NULL; dynamic++) {
		uintptr_t at = bias + dynamic->d_un.d_ptr;
		if(dynamic->d_tag == DT_HASH)
			hash = (const uint32_t *)at;
		else if(dynamic->d_tag == DT_SYMTAB)
			symbols = (const Elf64_Sym *)at;
		else if(dynamic->d_tag == DT_STRTAB)
			strings = (const char *)at;
	}
	if(!hash || !symbols || !strings)
		return NULL;
	for(uint32_t i = 1; i < hash[1]; i++) {
		if(symbols[i].st_shndx != SHN_UNDEF && !strcmp(strings + symbols[i].st_name, name))
			return (void *)(bias + symbols[i].st_value);
	}
	return NULL;
}

static long long timespec_ns(const struct timespec *ts) {
	return ts->tv_sec * 1000000000LL + ts->tv_nsec;
}

// The vDSO (ADR 0616): AT_SYSINFO_EHDR names it, it exports Linux's
// functions, and what they read agrees with the system calls around
// them, in the program and in a child it forks. On Dukovo the clock page
// below it can be read but not written, and neither can it be made
// writable.
static void vdso_case(void) {
	uintptr_t base = getauxval(AT_SYSINFO_EHDR);
	CHECK(base != 0 && base % PAGE == 0);
	int (*gettime)(clockid_t, struct timespec *) = vdso_function("__vdso_clock_gettime");
	int (*getres)(clockid_t, struct timespec *) = vdso_function("__vdso_clock_getres");
	int (*timeofday)(struct timeval *, void *) = vdso_function("__vdso_gettimeofday");
	time_t (*seconds)(time_t *) = vdso_function("__vdso_time");
	long (*cpu_of)(unsigned *, unsigned *, void *) = vdso_function("__vdso_getcpu");
	CHECK(gettime && getres && timeofday && seconds && cpu_of);
	if(!gettime || !getres || !timeofday || !seconds || !cpu_of)
		return;
	static const clockid_t clocks[] = {CLOCK_MONOTONIC, CLOCK_MONOTONIC_RAW, CLOCK_BOOTTIME};
	for(size_t i = 0; i < sizeof(clocks) / sizeof(clocks[0]); i++) {
		struct timespec before, read, after;
		CHECK(syscall(SYS_clock_gettime, clocks[i], &before) == 0);
		CHECK(gettime(clocks[i], &read) == 0);
		CHECK(syscall(SYS_clock_gettime, clocks[i], &after) == 0);
		CHECK(timespec_ns(&before) <= timespec_ns(&read));
		CHECK(timespec_ns(&read) <= timespec_ns(&after));
		CHECK(read.tv_nsec >= 0 && read.tv_nsec < 1000000000);
	}
	// The time of day, to the second: a clock set in between moves it.
	struct timespec wall;
	CHECK(gettime(CLOCK_REALTIME, &wall) == 0);
	time_t now = syscall(SYS_time, NULL);
	CHECK(now - wall.tv_sec >= 0 && now - wall.tv_sec <= 1);
	time_t told = 0;
	CHECK(seconds(&told) - now >= 0 && told - now <= 1);
	struct timeval tv;
	CHECK(timeofday(&tv, NULL) == 0 && tv.tv_sec - now >= 0 && tv.tv_sec - now <= 1);
	CHECK(tv.tv_usec >= 0 && tv.tv_usec < 1000000);
	// What it cannot read it asks the kernel for.
	struct timespec cpu_time, res, kernel_res;
	CHECK(gettime(CLOCK_PROCESS_CPUTIME_ID, &cpu_time) == 0);
	CHECK(gettime(12345, &cpu_time) == -EINVAL);
	CHECK(getres(CLOCK_MONOTONIC, &res) == 0);
	CHECK(syscall(SYS_clock_getres, CLOCK_MONOTONIC, &kernel_res) == 0);
	CHECK(timespec_ns(&res) == timespec_ns(&kernel_res));
	// The CPU it runs on, pinned there.
	cpu_set_t allowed, only;
	CHECK(sched_getaffinity(0, sizeof(allowed), &allowed) == 0);
	unsigned here = ~0u, cpu = ~0u, node = ~0u, node_here = ~0u;
	CHECK(syscall(SYS_getcpu, &here, NULL, NULL) == 0);
	CPU_ZERO(&only);
	CPU_SET(here, &only);
	if(sched_setaffinity(0, sizeof(only), &only) == 0) {
		for(int tries = 0; tries < 100 && cpu != here; tries++) {
			CHECK(cpu_of(&cpu, &node, NULL) == 0);
			if(cpu != here)
				sleep_ms(1);
		}
		CHECK(cpu == here);
		CHECK(syscall(SYS_getcpu, NULL, &node_here, NULL) == 0);
		CHECK(node == node_here);
		CHECK(sched_setaffinity(0, sizeof(allowed), &allowed) == 0);
	}
	// A child reads it too, from where the parent's clock was.
	struct timespec parent;
	CHECK(gettime(CLOCK_MONOTONIC, &parent) == 0);
	pid_t child = fork();
	if(child == 0) {
		struct timespec mine;
		_exit(gettime(CLOCK_MONOTONIC, &mine) == 0 && timespec_ns(&mine) >= timespec_ns(&parent)
				? 0 : 1);
	}
	CHECK(child > 0 && wait_raw(child) == 0);
	if(on_dukovo) {
		volatile char *page = (volatile char *)(base - PAGE);
		CHECK(!faults(page));
		CHECK(mprotect((void *)(base - PAGE), PAGE, PROT_READ | PROT_WRITE) != 0);
		CHECK(mprotect((void *)base, PAGE, PROT_READ | PROT_WRITE) != 0);
	}
}

#ifndef RWF_HIPRI
#define RWF_HIPRI 0x1
#define RWF_DSYNC 0x2
#define RWF_SYNC 0x4
#define RWF_APPEND 0x10
#endif

// preadv2 and pwritev2 with the raw call, whose offset is a whole number.
static ssize_t preadv2_raw(int fd, const struct iovec *parts, int count, long long offset, int flags) {
	return syscall(SYS_preadv2, (long)fd, parts, (long)count, (long)offset, 0L, (long)flags);
}

static ssize_t pwritev2_raw(int fd, const struct iovec *parts, int count, long long offset,
		int flags) {
	return syscall(SYS_pwritev2, (long)fd, parts, (long)count, (long)offset, 0L, (long)flags);
}

// preadv2 and pwritev2 move their buffers at the offset they are given, or
// at the description's for -1, which then moves; the flags that are only
// hints, and those that sync or append a write, are taken, and one nobody
// knows is EOPNOTSUPP.
static void vectored_flags(void) {
	char directory[512], path[PATH_MAX];
	make_directory(directory, sizeof(directory), "vectored");
	snprintf(path, sizeof(path), "%s/file", directory);
	int fd = open(path, O_RDWR | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0);
	CHECK(write(fd, "0123456789", 10) == 10);
	CHECK(lseek(fd, 0, SEEK_SET) == 0);

	char a[3], b[3];
	struct iovec parts[2] = {{a, sizeof(a)}, {b, sizeof(b)}};
	CHECK(preadv2_raw(fd, parts, 2, 2, 0) == 6);
	CHECK(memcmp(a, "234", 3) == 0 && memcmp(b, "567", 3) == 0);
	CHECK(lseek(fd, 0, SEEK_CUR) == 0);
	CHECK(preadv2_raw(fd, parts, 2, -1, 0) == 6);
	CHECK(memcmp(a, "012", 3) == 0 && memcmp(b, "345", 3) == 0);
	CHECK(lseek(fd, 0, SEEK_CUR) == 6);
	CHECK(preadv2_raw(fd, parts, 2, 4, RWF_HIPRI) == 6);
	CHECK(memcmp(a, "456", 3) == 0 && memcmp(b, "789", 3) == 0);
	CHECK_ERROR(preadv2_raw(fd, parts, 2, 0, 0x8000), EOPNOTSUPP);
	CHECK_ERROR(preadv2_raw(fd, parts, 2, -2, 0), EINVAL);

	char text[10];
	struct iovec out[2] = {{"AB", 2}, {"C", 1}};
	CHECK(pwritev2_raw(fd, out, 2, 2, 0) == 3);
	CHECK(pread(fd, text, 10, 0) == 10 && memcmp(text, "01ABC56789", 10) == 0);
	CHECK(lseek(fd, 0, SEEK_CUR) == 6);
	CHECK(pwritev2_raw(fd, out, 2, -1, RWF_DSYNC) == 3);
	CHECK(lseek(fd, 0, SEEK_CUR) == 9);
	CHECK(pwritev2_raw(fd, out, 2, 0, RWF_SYNC | RWF_HIPRI) == 3);
	CHECK_ERROR(pwritev2_raw(fd, out, 2, 0, 0x8000), EOPNOTSUPP);

	// An append goes to the end whatever the offset, and leaves the
	// description's offset where it was; with -1 it moves it to the end.
	struct iovec tail[1] = {{"Z", 1}};
	CHECK(pwritev2_raw(fd, tail, 1, 0, RWF_APPEND) == 1);
	struct stat st;
	CHECK(fstat(fd, &st) == 0 && st.st_size == 11);
	CHECK(lseek(fd, 0, SEEK_CUR) == 9);
	CHECK(pwritev2_raw(fd, tail, 1, -1, RWF_APPEND) == 1);
	CHECK(fstat(fd, &st) == 0 && st.st_size == 12);
	CHECK(lseek(fd, 0, SEEK_CUR) == 12);
	CHECK(pread(fd, text, 2, 10) == 2 && memcmp(text, "ZZ", 2) == 0);
	close(fd);
}

// Arms a one-shot SIGALRM in `ms` milliseconds, which on_signal notes.
static void alarm_in(long ms) {
	struct itimerval once = {{0, 0}, {ms / 1000, (ms % 1000) * 1000}};
	CHECK(syscall(SYS_setitimer, (long)ITIMER_REAL, &once, NULL) == 0);
}

// What the waits that give back their time left say when a signal cuts them
// short: ppoll, pselect6 and select write the time left in their timeout, so
// that the call made again waits only that, and poll fails with EINTR. Each
// is the system call itself: musl's select hands the kernel a copy of the
// timeout and gives back none of it.
static void wait_time_left(void) {
	struct sigaction act, old;
	memset(&act, 0, sizeof(act));
	act.sa_sigaction = on_signal;
	act.sa_flags = SA_SIGINFO;
	sigemptyset(&act.sa_mask);
	CHECK(sigaction(SIGALRM, &act, &old) == 0);
	const long long whole = 2000000000LL, least = 500000000LL, spent = 50000000LL;

	signal_hits = 0;
	struct timespec left = {2, 0};
	alarm_in(100);
	CHECK_ERROR(syscall(SYS_ppoll, NULL, 0L, &left, NULL, 8L), EINTR);
	long long ns = (long long)left.tv_sec * 1000000000LL + left.tv_nsec;
	CHECK(signal_hits == 1 && ns < whole - spent && ns > least);

	left.tv_sec = 2;
	left.tv_nsec = 0;
	alarm_in(100);
	CHECK_ERROR(syscall(SYS_pselect6, 0L, NULL, NULL, NULL, &left, NULL), EINTR);
	ns = (long long)left.tv_sec * 1000000000LL + left.tv_nsec;
	CHECK(signal_hits == 2 && ns < whole - spent && ns > least);

	struct timeval time = {2, 0};
	alarm_in(100);
	CHECK_ERROR(syscall(SYS_select, 0L, NULL, NULL, NULL, &time), EINTR);
	ns = ((long long)time.tv_sec * 1000000 + time.tv_usec) * 1000;
	CHECK(signal_hits == 3 && ns < whole - spent && ns > least);

	alarm_in(100);
	CHECK_ERROR(poll(NULL, 0, 2000), EINTR);
	CHECK(signal_hits == 4);
	CHECK(sigaction(SIGALRM, &old, NULL) == 0);
}

// A signal that is not in the set a rt_sigtimedwait waits for ends the wait
// with EINTR, which the call never makes again.
static void sigtimedwait_eintr(void) {
	struct sigaction act, old;
	memset(&act, 0, sizeof(act));
	act.sa_sigaction = on_signal;
	act.sa_flags = SA_SIGINFO | SA_RESTART;
	sigemptyset(&act.sa_mask);
	CHECK(sigaction(SIGALRM, &act, &old) == 0);
	sigset_t waited, before;
	sigemptyset(&waited);
	sigaddset(&waited, SIGUSR2);
	CHECK(pthread_sigmask(SIG_BLOCK, &waited, &before) == 0);
	signal_hits = 0;
	struct timespec limit = {2, 0};
	long long began = now_ns(CLOCK_MONOTONIC);
	alarm_in(100);
	CHECK_ERROR(syscall(SYS_rt_sigtimedwait, &waited, NULL, &limit, 8L), EINTR);
	CHECK(signal_hits == 1);
	CHECK(now_ns(CLOCK_MONOTONIC) - began < 1500 * 1000000LL);
	CHECK(pthread_sigmask(SIG_SETMASK, &before, NULL) == 0);
	CHECK(sigaction(SIGALRM, &old, NULL) == 0);
}

// The relative sleeps sleep_across_stop makes, one to a thread.
enum { STOP_SLEEPERS = 4, STOP_SLEEP_MS = 1500 };
static const char *const STOP_SLEEP_NAMES[STOP_SLEEPERS] = {
	"nanosleep", "clock_nanosleep", "poll", "futex wait",
};

// What the sleepers of sleep_across_stop share with the process that stops
// them: how many are about to sleep, and what each call answered and how
// long it took.
struct stop_sleeps {
	atomic_int ready;
	long result[STOP_SLEEPERS];
	int error[STOP_SLEEPERS];
	long long elapsed_ns[STOP_SLEEPERS];
};

static struct stop_sleeps *stop_sleeps;
static int stop_futex_word;

// Sleeper `which` of sleep_across_stop: one relative sleep of
// STOP_SLEEP_MS, made with the call itself.
static void *stop_sleeper(void *argument) {
	int which = (int)(intptr_t)argument;
	struct timespec asked = {STOP_SLEEP_MS / 1000, (STOP_SLEEP_MS % 1000) * 1000000L}, left;
	atomic_fetch_add(&stop_sleeps->ready, 1);
	long long began = now_ns(CLOCK_MONOTONIC);
	long got;
	if(which == 0)
		got = syscall(SYS_nanosleep, &asked, &left);
	else if(which == 1)
		got = syscall(SYS_clock_nanosleep, (long)CLOCK_MONOTONIC, 0L, &asked, &left);
	else if(which == 2)
		got = syscall(SYS_poll, NULL, 0L, (long)STOP_SLEEP_MS);
	else
		got = syscall(SYS_futex, &stop_futex_word, FUTEX_WAIT | FUTEX_PRIVATE_FLAG, 0, &asked,
				NULL, 0);
	stop_sleeps->error[which] = got < 0 ? errno : 0;
	stop_sleeps->result[which] = got;
	stop_sleeps->elapsed_ns[which] = now_ns(CLOCK_MONOTONIC) - began;
	return NULL;
}

// A relative sleep that a stop cuts short keeps its end: nanosleep,
// clock_nanosleep, poll and a futex wait run again when the process is
// continued, as Linux runs them again through restart_syscall, and end when
// they would have ended had the process never stopped, not a whole sleep
// after it went on.
static void sleep_across_stop(void) {
	stop_sleeps = mmap(NULL, sizeof(*stop_sleeps), PROT_READ | PROT_WRITE,
			MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(stop_sleeps != MAP_FAILED);
	if(stop_sleeps == MAP_FAILED)
		return;
	memset(stop_sleeps, 0, sizeof(*stop_sleeps));
	fflush(stdout);
	pid_t child = fork();
	if(child == 0) {
		pthread_t threads[STOP_SLEEPERS];
		for(int i = 0; i < STOP_SLEEPERS; i++)
			if(pthread_create(&threads[i], NULL, stop_sleeper, (void *)(intptr_t)i) != 0)
				_exit(2);
		for(int i = 0; i < STOP_SLEEPERS; i++)
			pthread_join(threads[i], NULL);
		_exit(0);
	}
	CHECK(child > 0);
	if(child < 0) {
		munmap(stop_sleeps, sizeof(*stop_sleeps));
		return;
	}

	// Each sleeper says it is ready just before it sleeps; 200 ms on, the
	// child stops for 800 ms, so that a sleep that keeps its end takes
	// 1500 ms and one made again in full at least 2500 ms.
	long long give_up = now_ns(CLOCK_MONOTONIC) + 5000000000LL;
	while(atomic_load(&stop_sleeps->ready) < STOP_SLEEPERS && now_ns(CLOCK_MONOTONIC) < give_up)
		sleep_ms(10);
	CHECK(atomic_load(&stop_sleeps->ready) == STOP_SLEEPERS);
	sleep_ms(200);
	CHECK(kill(child, SIGSTOP) == 0);
	int status = 0;
	CHECK(waitpid(child, &status, WUNTRACED) == child && WIFSTOPPED(status) &&
			WSTOPSIG(status) == SIGSTOP);
	sleep_ms(800);
	CHECK(kill(child, SIGCONT) == 0);
	CHECK_EXITED(child, 0);

	for(int i = 0; i < STOP_SLEEPERS; i++) {
		long long ms = stop_sleeps->elapsed_ns[i] / 1000000;
		if(ms < STOP_SLEEP_MS || ms >= STOP_SLEEP_MS + 600) {
			char text[96];
			snprintf(text, sizeof(text), "%s of %d ms took %lld ms", STOP_SLEEP_NAMES[i],
					STOP_SLEEP_MS, ms);
			FAIL(text);
		}
	}
	CHECK(stop_sleeps->result[0] == 0 && stop_sleeps->result[1] == 0);
	CHECK(stop_sleeps->result[2] == 0);
	CHECK(stop_sleeps->result[3] == -1 && stop_sleeps->error[3] == ETIMEDOUT);
	munmap(stop_sleeps, sizeof(*stop_sleeps));
}

// The kernel's `struct sigevent`, which the C libraries' headers name
// apart: its value, signal and notification, then the thread
// SIGEV_THREAD_ID signals, in 64 bytes.
struct kernel_sigevent {
	union sigval value;
	int signo;
	int notify;
	int tid;
	char pad[44];
};

// Linux's SIGEV_THREAD_ID, which not every C library's header has.
#define LINUX_SIGEV_THREAD_ID 4

// A POSIX timer of the kernel's, by `timer_t`, the `int` the calls take.
static int timer_make(clockid_t clock, struct kernel_sigevent *event, int *id) {
	return (int)syscall(SYS_timer_create, (long)clock, event, id);
}

// Sets timer `id` to expire after `value_ns`, then every `interval_ns`.
static int timer_arm(int id, int flags, long long value_ns, long long interval_ns,
		struct itimerspec *old) {
	struct itimerspec spec = {
		{interval_ns / 1000000000LL, interval_ns % 1000000000LL},
		{value_ns / 1000000000LL, value_ns % 1000000000LL},
	};
	return (int)syscall(SYS_timer_settime, (long)id, (long)flags, &spec, old);
}

// Waits up to 2 seconds for `signal`, blocked, and gives what it carried.
static int timer_signal(int signal, siginfo_t *info) {
	sigset_t set;
	sigemptyset(&set);
	sigaddset(&set, signal);
	struct timespec limit = {2, 0};
	return sigtimedwait(&set, info, &limit);
}

// POSIX timers, made with the calls themselves: a timer's signal carries
// SI_TIMER, the timer's number and its value, to the process or to one
// thread; expiries missed while the signal waited are its overrun; a timer
// made with no sigevent sends SIGALRM with its number as its value; one
// with SIGEV_NONE is only read; the time left and the interval read back,
// on the clock with TIMER_ABSTIME; a timer_t that cannot be written leaves
// no timer; and the refusals are Linux's, in its order.
static void posix_timers(void) {
	sigset_t blocked, before;
	sigemptyset(&blocked);
	sigaddset(&blocked, SIGUSR2);
	sigaddset(&blocked, SIGALRM);
	CHECK(pthread_sigmask(SIG_BLOCK, &blocked, &before) == 0);
	struct kernel_sigevent event;
	memset(&event, 0, sizeof(event));
	event.value.sival_int = 0x5eed;
	event.signo = SIGUSR2;
	event.notify = SIGEV_SIGNAL;
	int id = -1;
	CHECK(timer_make(CLOCK_MONOTONIC, &event, &id) == 0 && id >= 0);
	siginfo_t info;
	CHECK(timer_arm(id, 0, 20000000LL, 0, NULL) == 0);
	CHECK(timer_signal(SIGUSR2, &info) == SIGUSR2);
	CHECK(info.si_code == SI_TIMER && info.si_timerid == id && info.si_value.sival_int == 0x5eed);
	CHECK(info.si_overrun == 0);

	// Every millisecond for 50 while the signal waits.
	CHECK(timer_arm(id, 0, 1000000LL, 1000000LL, NULL) == 0);
	struct timespec wait = {0, 50000000L};
	nanosleep(&wait, NULL);
	CHECK(timer_signal(SIGUSR2, &info) == SIGUSR2);
	CHECK(info.si_overrun >= 10 && syscall(SYS_timer_getoverrun, (long)id) == info.si_overrun);

	struct itimerspec left;
	CHECK(timer_arm(id, 0, 5000000000LL, 1000000000LL, NULL) == 0);
	CHECK(syscall(SYS_timer_gettime, (long)id, &left) == 0);
	CHECK(left.it_value.tv_sec == 4 && left.it_interval.tv_sec == 1 && left.it_interval.tv_nsec == 0);
	CHECK(timer_arm(id, 0, 0, 0, &left) == 0 && left.it_value.tv_sec == 4 && left.it_interval.tv_sec == 1);
	CHECK(syscall(SYS_timer_gettime, (long)id, &left) == 0);
	CHECK(left.it_value.tv_sec == 0 && left.it_value.tv_nsec == 0 && left.it_interval.tv_sec == 0);
	CHECK(timer_arm(id, TIMER_ABSTIME, now_ns(CLOCK_MONOTONIC) + 20000000LL, 0, NULL) == 0);
	CHECK(timer_signal(SIGUSR2, &info) == SIGUSR2 && info.si_timerid == id);
	CHECK(syscall(SYS_timer_delete, (long)id) == 0);
	CHECK_ERROR(syscall(SYS_timer_gettime, (long)id, &left), EINVAL);

	event.notify = LINUX_SIGEV_THREAD_ID;
	event.tid = (int)syscall(SYS_gettid);
	CHECK(timer_make(CLOCK_REALTIME, &event, &id) == 0);
	CHECK(timer_arm(id, 0, 10000000LL, 0, NULL) == 0);
	CHECK(timer_signal(SIGUSR2, &info) == SIGUSR2 && info.si_timerid == id);
	CHECK(syscall(SYS_timer_delete, (long)id) == 0);

	CHECK(timer_make(CLOCK_MONOTONIC, NULL, &id) == 0);
	CHECK(timer_arm(id, 0, 10000000LL, 0, NULL) == 0);
	CHECK(timer_signal(SIGALRM, &info) == SIGALRM);
	CHECK(info.si_code == SI_TIMER && info.si_timerid == id && info.si_value.sival_int == id);
	CHECK(syscall(SYS_timer_delete, (long)id) == 0);

	event.notify = SIGEV_NONE;
	CHECK(timer_make(CLOCK_PROCESS_CPUTIME_ID, &event, &id) == 0);
	CHECK(syscall(SYS_timer_delete, (long)id) == 0);
	CHECK(timer_make(CLOCK_BOOTTIME, &event, &id) == 0);
	CHECK(timer_arm(id, 0, 3000000000LL, 2000000000LL, NULL) == 0);
	CHECK(syscall(SYS_timer_gettime, (long)id, &left) == 0);
	CHECK(left.it_value.tv_sec == 2 && left.it_interval.tv_sec == 2);

	struct itimerspec bad = {{0, 0}, {0, 1000000000L}};
	CHECK_ERROR(syscall(SYS_timer_settime, (long)id, 0L, NULL, NULL), EINVAL);
	CHECK_ERROR(syscall(SYS_timer_settime, (long)id, 0L, &bad, NULL), EINVAL);
	CHECK_ERROR(syscall(SYS_timer_settime, (long)id, 0L, (void *)8, NULL), EFAULT);
	CHECK_ERROR(syscall(SYS_timer_gettime, (long)id, (void *)8), EFAULT);
	CHECK(syscall(SYS_timer_delete, (long)id) == 0);
	CHECK_ERROR(syscall(SYS_timer_gettime, -1L, &left), EINVAL);
	CHECK_ERROR(syscall(SYS_timer_getoverrun, -1L), EINVAL);
	CHECK_ERROR(syscall(SYS_timer_delete, (long)id), EINVAL);

	// The call that cannot write its timer_t takes the number after the
	// first timer's and leaves no timer by it, which Dukovo, giving each
	// timer the lowest number free, gives the next timer. An alarm clock
	// is refused only after the number is written.
	int next = -1;
	CHECK(timer_make(CLOCK_MONOTONIC, NULL, &id) == 0);
	CHECK_ERROR(timer_make(CLOCK_MONOTONIC, NULL, (int *)8), EFAULT);
	CHECK_ERROR(syscall(SYS_timer_gettime, (long)id + 1, &left), EINVAL);
	CHECK(timer_make(CLOCK_MONOTONIC, NULL, &next) == 0 && (!on_dukovo || next == id + 1));
	CHECK_ERROR(timer_make(CLOCK_REALTIME_ALARM, NULL, (int *)8), EFAULT);
	CHECK_ERROR(syscall(SYS_timer_gettime, (long)next + 1, &left), EINVAL);
	CHECK(syscall(SYS_timer_delete, (long)next) == 0 && syscall(SYS_timer_delete, (long)id) == 0);
	// No process on Dukovo has the capability to wake the machine; what
	// Linux says depends on its alarm clock and the caller's capabilities.
	if(on_dukovo)
		CHECK_ERROR(timer_make(CLOCK_BOOTTIME_ALARM, NULL, &id), EPERM);

	CHECK_ERROR(timer_make(CLOCK_MONOTONIC_RAW, NULL, &id), EOPNOTSUPP);
	CHECK_ERROR(timer_make(CLOCK_REALTIME_COARSE, NULL, &id), EOPNOTSUPP);
	// The clock of file 0, (~0 << 3) | 3, which has no timers.
	CHECK_ERROR(timer_make(-5, NULL, &id), EOPNOTSUPP);
	// A thread's CPU time, whose clock Dukovo's timers do not count
	// (docs/deferred.md); Linux's do.
	if(on_dukovo)
		CHECK_ERROR(timer_make(CLOCK_THREAD_CPUTIME_ID, NULL, &id), EOPNOTSUPP);
	CHECK_ERROR(timer_make(99, NULL, &id), EINVAL);
	CHECK_ERROR(timer_make(CLOCK_MONOTONIC, (void *)8, &id), EFAULT);
	event.notify = SIGEV_SIGNAL;
	event.signo = 0;
	CHECK_ERROR(timer_make(CLOCK_MONOTONIC, &event, &id), EINVAL);
	event.signo = 65;
	CHECK_ERROR(timer_make(CLOCK_MONOTONIC, &event, &id), EINVAL);
	event.signo = SIGUSR2;
	event.notify = 3;
	CHECK_ERROR(timer_make(CLOCK_MONOTONIC, &event, &id), EINVAL);
	event.notify = LINUX_SIGEV_THREAD_ID;
	event.tid = 0;
	CHECK_ERROR(timer_make(CLOCK_MONOTONIC, &event, &id), EINVAL);
	CHECK(pthread_sigmask(SIG_SETMASK, &before, NULL) == 0);
}

// prctl's options, as linux/prctl.h numbers them; the C libraries'
// headers do not all have the newer ones.
#define LINUX_PR_SET_PDEATHSIG 1
#define LINUX_PR_GET_PDEATHSIG 2
#define LINUX_PR_GET_DUMPABLE 3
#define LINUX_PR_SET_DUMPABLE 4
#define LINUX_PR_CAPBSET_READ 23
#define LINUX_PR_SET_TIMERSLACK 29
#define LINUX_PR_GET_TIMERSLACK 30
#define LINUX_PR_SET_MM 35
#define LINUX_PR_SET_CHILD_SUBREAPER 36
#define LINUX_PR_GET_CHILD_SUBREAPER 37
#define LINUX_PR_SET_NO_NEW_PRIVS 38
#define LINUX_PR_GET_NO_NEW_PRIVS 39

// prctl, made without the C library's wrapper, whose arguments differ
// between them.
static long raw_prctl(long option, unsigned long a2, unsigned long a3) {
	return syscall(SYS_prctl, option, a2, a3, 0UL, 0UL);
}

// prctl answers the options a Linux program asks of it and refuses the
// rest as Linux does.
static void prctl_case(void) {
	int value = -1;
	CHECK(raw_prctl(LINUX_PR_SET_PDEATHSIG, SIGUSR1, 0) == 0);
	CHECK(raw_prctl(LINUX_PR_GET_PDEATHSIG, (unsigned long)&value, 0) == 0 && value == SIGUSR1);
	CHECK(raw_prctl(LINUX_PR_SET_PDEATHSIG, 0, 0) == 0);
	CHECK(raw_prctl(LINUX_PR_GET_PDEATHSIG, (unsigned long)&value, 0) == 0 && value == 0);
	CHECK_ERROR(raw_prctl(LINUX_PR_SET_PDEATHSIG, 65, 0), EINVAL);
	CHECK_ERROR(raw_prctl(LINUX_PR_GET_PDEATHSIG, 8, 0), EFAULT);
	CHECK(raw_prctl(LINUX_PR_GET_CHILD_SUBREAPER, (unsigned long)&value, 0) == 0 && value == 0);
	CHECK(raw_prctl(LINUX_PR_SET_CHILD_SUBREAPER, 1, 0) == 0);
	CHECK(raw_prctl(LINUX_PR_GET_CHILD_SUBREAPER, (unsigned long)&value, 0) == 0 && value == 1);
	CHECK(raw_prctl(LINUX_PR_SET_CHILD_SUBREAPER, 0, 0) == 0);
	CHECK(raw_prctl(LINUX_PR_GET_DUMPABLE, 0, 0) == 1);
	// Every capability is in the bounding set, and one past the last is
	// no capability.
	CHECK(raw_prctl(LINUX_PR_CAPBSET_READ, 0, 0) == 1);
	CHECK_ERROR(raw_prctl(LINUX_PR_CAPBSET_READ, 1000, 0), EINVAL);
	CHECK(raw_prctl(LINUX_PR_SET_TIMERSLACK, 100000, 0) == 0);
	CHECK(raw_prctl(LINUX_PR_GET_TIMERSLACK, 0, 0) > 0);
	CHECK(raw_prctl(LINUX_PR_SET_TIMERSLACK, 0, 0) == 0);
	if(geteuid() != 0)
		CHECK_ERROR(raw_prctl(LINUX_PR_SET_MM, 1, 0), EPERM);
	CHECK_ERROR(raw_prctl(0x7777, 0, 0), EINVAL);
}

// Ends the program with 0 if SIGUSR1 comes from `from` within 5 seconds
// and this process's parent is `parent` then; the codes after say which
// part failed. SIGUSR1 is blocked.
static void await_parent_death(pid_t from, pid_t parent) {
	sigset_t set;
	sigemptyset(&set);
	sigaddset(&set, SIGUSR1);
	struct timespec limit = {5, 0};
	siginfo_t info;
	if(sigtimedwait(&set, &info, &limit) != SIGUSR1)
		_exit(10);
	if(info.si_code != SI_USER || info.si_pid != from)
		_exit(11);
	_exit(getppid() == parent ? 0 : 12);
}

// A process that asked for a signal when its parent ends gets it, and a
// subreaper adopts the orphans of its descendants, ended or not, and
// waits for them as their parent would have.
static void orphans(void) {
	pid_t self = getpid();
	CHECK(raw_prctl(LINUX_PR_SET_CHILD_SUBREAPER, 1, 0) == 0);
	// The middle process tells the case its child's number on one pipe,
	// and the child tells the middle it is ready on the other.
	int to_case[2], to_middle[2];
	CHECK(pipe(to_case) == 0 && pipe(to_middle) == 0);
	sigset_t set, before;
	sigemptyset(&set);
	sigaddset(&set, SIGUSR1);
	CHECK(sigprocmask(SIG_BLOCK, &set, &before) == 0);
	// A middle process whose child asks for SIGUSR1 when it ends.
	pid_t grandchild = -1;
	pid_t middle = fork();
	if(middle == 0) {
		pid_t child = fork();
		if(child == 0) {
			if(raw_prctl(LINUX_PR_SET_PDEATHSIG, SIGUSR1, 0) != 0)
				_exit(13);
			if(write(to_middle[1], "r", 1) != 1)
				_exit(14);
			await_parent_death(getppid(), self);
		}
		char got;
		if(child < 0 || write(to_case[1], &child, sizeof(child)) != sizeof(child) ||
				read(to_middle[0], &got, 1) != 1)
			_exit(1);
		_exit(0);
	}
	CHECK(middle > 0);
	CHECK(read(to_case[0], &grandchild, sizeof(grandchild)) == sizeof(grandchild));
	CHECK_EXITED(middle, 0);
	// The grandchild is this process's to wait for now.
	if(grandchild > 0)
		CHECK_EXITED(grandchild, 0);
	// A child that ended before its parent did: adopted as it is, to be
	// waited for here.
	middle = fork();
	if(middle == 0) {
		pid_t child = fork();
		if(child == 0)
			_exit(7);
		siginfo_t info;
		memset(&info, 0, sizeof(info));
		if(child < 0 || waitid(P_PID, (id_t)child, &info, WEXITED | WNOWAIT) != 0)
			_exit(1);
		if(write(to_case[1], &child, sizeof(child)) != sizeof(child))
			_exit(1);
		_exit(0);
	}
	CHECK(middle > 0);
	CHECK(read(to_case[0], &grandchild, sizeof(grandchild)) == sizeof(grandchild));
	CHECK_EXITED(middle, 0);
	if(grandchild > 0)
		CHECK_EXITED(grandchild, 7);
	CHECK(raw_prctl(LINUX_PR_SET_CHILD_SUBREAPER, 0, 0) == 0);
	CHECK(sigprocmask(SIG_SETMASK, &before, NULL) == 0);
	for(int i = 0; i < 2; i++) {
		close(to_case[i]);
		close(to_middle[i]);
	}
}

// The capability header and data records of capget and capset, as
// linux/capability.h has them.
#define LINUX_CAP_VERSION_1 0x19980330
#define LINUX_CAP_VERSION_3 0x20080522

struct cap_header {
	uint32_t version;
	int pid;
};

struct cap_data {
	uint32_t effective, permitted, inheritable;
};

// capget says which version it has and what the process may do; capset
// may set what is there, and nothing more.
static void capabilities(void) {
	struct cap_header header = {0, 0};
	struct cap_data data[2];
	CHECK_ERROR(syscall(SYS_capget, &header, data), EINVAL);
	CHECK(header.version == LINUX_CAP_VERSION_3);
	header.version = 0;
	CHECK(syscall(SYS_capget, &header, NULL) == 0);
	CHECK(header.version == LINUX_CAP_VERSION_3);
	memset(data, 0xff, sizeof(data));
	CHECK(syscall(SYS_capget, &header, data) == 0);
	if(geteuid() != 0) {
		for(int i = 0; i < 2; i++)
			CHECK(!data[i].effective && !data[i].permitted && !data[i].inheritable);
	}
	// The parent's, which a capget may read and a capset may not set.
	struct cap_data parents[2];
	header.pid = getppid();
	CHECK(syscall(SYS_capget, &header, parents) == 0);
	CHECK_ERROR(syscall(SYS_capset, &header, data), EPERM);
	header.pid = -1;
	CHECK_ERROR(syscall(SYS_capget, &header, data), EINVAL);
	// What there is may be set again; more may not.
	header.pid = 0;
	CHECK(syscall(SYS_capset, &header, data) == 0);
	if(geteuid() != 0) {
		struct cap_data more[2];
		memcpy(more, data, sizeof(more));
		more[0].effective = 1;
		more[0].permitted = 1;
		CHECK_ERROR(syscall(SYS_capset, &header, more), EPERM);
	}
	// The first version has one record: the second is left as it was.
	header.version = LINUX_CAP_VERSION_1;
	struct cap_data one[2];
	memset(one, 0xee, sizeof(one));
	CHECK(syscall(SYS_capget, &header, one) == 0);
	CHECK(one[0].effective == data[0].effective && one[1].effective == 0xeeeeeeeeU);
	// A process that has ended is no process to ask about.
	pid_t gone = fork();
	if(gone == 0)
		_exit(0);
	CHECK_EXITED(gone, 0);
	header.version = LINUX_CAP_VERSION_3;
	header.pid = gone;
	CHECK_ERROR(syscall(SYS_capget, &header, data), ESRCH);
}

// The kernel's struct statfs, as asm/statfs.h has it for x86-64.
struct linux_statfs {
	long f_type, f_bsize, f_blocks, f_bfree, f_bavail, f_files, f_ffree;
	int f_fsid[2];
	long f_namelen, f_frsize, f_flags, f_spare[4];
};

_Static_assert(sizeof(struct linux_statfs) == 120, "the statfs record is 120 bytes");

#define LINUX_ST_VALID 0x20

// statfs and fstatfs say the same of one filesystem, a file's and its
// folder's alike, and refuse a path that leads nowhere and a descriptor
// that is not open. statfs opens nothing: a file it may not read and a pipe
// that nobody has open answer too.
static void statfs_case(void) {
	struct linux_statfs by_path, by_fd, of_file;
	memset(&by_path, 0xaa, sizeof(by_path));
	CHECK(syscall(SYS_statfs, scratch, &by_path) == 0);
	CHECK(by_path.f_bsize > 0 && by_path.f_frsize > 0 && by_path.f_namelen >= 255);
	CHECK(by_path.f_bfree <= by_path.f_blocks && by_path.f_bavail <= by_path.f_bfree);
	CHECK(by_path.f_flags & LINUX_ST_VALID);
	int dir = open(scratch, O_RDONLY | O_DIRECTORY);
	CHECK(dir >= 0);
	CHECK(syscall(SYS_fstatfs, dir, &by_fd) == 0);
	CHECK(by_fd.f_type == by_path.f_type && by_fd.f_bsize == by_path.f_bsize);
	char path[512];
	int file = open(in_scratch(path, sizeof(path), "statfs-file"), O_RDWR | O_CREAT | O_TRUNC, 0600);
	CHECK(file >= 0);
	CHECK(syscall(SYS_fstatfs, file, &of_file) == 0);
	CHECK(of_file.f_type == by_path.f_type && of_file.f_blocks == by_path.f_blocks);
	CHECK(fchmod(file, 0) == 0);
	CHECK(syscall(SYS_statfs, path, &of_file) == 0 && of_file.f_type == by_path.f_type);
	close(file);
	close(dir);
	CHECK(unlink(path) == 0);
	CHECK(mkfifo(path, 0200) == 0);
	CHECK(syscall(SYS_statfs, path, &of_file) == 0 && of_file.f_type == by_path.f_type);
	CHECK(unlink(path) == 0);
	CHECK_ERROR(syscall(SYS_statfs, in_scratch(path, sizeof(path), "nothing-here"), &by_path),
			ENOENT);
	CHECK_ERROR(syscall(SYS_fstatfs, 9999, &by_fd), EBADF);
}

// epoll_wait with an array that ends at memory it cannot write returns the
// events before that, and reports the others to the next call, those of
// registrations that are told of an event once among them; only with no
// event written is it EFAULT.
static void epoll_short_array(void) {
	long page = sysconf(_SC_PAGESIZE);
	char *memory = mmap(NULL, 2 * page, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(memory != MAP_FAILED);
	if(memory == MAP_FAILED)
		return;
	CHECK(mprotect(memory + page, page, PROT_NONE) == 0);
	int epfd = epoll_create1(EPOLL_CLOEXEC), fds[2][2];
	CHECK(epfd >= 0);
	static const uint32_t ONCE[2] = {EPOLLIN | EPOLLET, EPOLLIN | EPOLLONESHOT};
	for(int i = 0; i < 2; i++) {
		CHECK(pipe(fds[i]) == 0);
		CHECK(write(fds[i][1], "x", 1) == 1);
		struct epoll_event event = {.events = ONCE[i], .data = {.u64 = 1 + i}};
		CHECK(epoll_ctl(epfd, EPOLL_CTL_ADD, fds[i][0], &event) == 0);
	}
	struct epoll_event *end = (struct epoll_event *)(void *)(memory + page);
	CHECK_ERROR(epoll_wait(epfd, end, 2, 0), EFAULT);
	CHECK(epoll_wait(epfd, end - 1, 2, 0) == 1);
	struct epoll_event rest[2];
	CHECK(epoll_wait(epfd, rest, 2, 0) == 1);
	CHECK(end[-1].data.u64 + rest[0].data.u64 == 3);
	CHECK(epoll_wait(epfd, rest, 2, 0) == 0);
	for(int i = 0; i < 2; i++) {
		close(fds[i][0]);
		close(fds[i][1]);
	}
	close(epfd);
	CHECK(munmap(memory, 2 * page) == 0);
}

#ifndef SYS_close_range
#define SYS_close_range 436
#endif
#define LINUX_CLOSE_RANGE_UNSHARE 2

// close_range with CLOSE_RANGE_UNSHARE closes in a table of the caller's
// own, which a process of one thread has: run in a child, as this
// program's watchdog is a second thread.
static void close_range_unshare(void) {
	pid_t child = fork();
	if(child == 0) {
		int fd = open("/", O_RDONLY | O_DIRECTORY);
		if(fd < 0)
			_exit(1);
		if(syscall(SYS_close_range, fd, fd, LINUX_CLOSE_RANGE_UNSHARE) != 0)
			_exit(2);
		_exit(fcntl(fd, F_GETFD) == -1 && errno == EBADF ? 0 : 3);
	}
	CHECK(child > 0);
	CHECK_EXITED(child, 0);
	CHECK_ERROR(syscall(SYS_close_range, 5, 4, 0), EINVAL);
	CHECK_ERROR(syscall(SYS_close_range, 0, 0, 1U << 8), EINVAL);
}

// The alarm on each wait of the numbers case, in seconds: a wait that
// never ends fails the case by its signal, not by the watchdog.
#define NUMBERS_WAIT_SECONDS 10

// What the numbers case's SIGCHLD handler saw: the child's number as
// si_pid gave it.
static volatile sig_atomic_t numbers_si_pid;

static void numbers_on_child(int signal, siginfo_t *info, void *context) {
	(void)signal;
	(void)context;
	numbers_si_pid = info->si_pid;
}

// Waits for child `pid` with an alarm of NUMBERS_WAIT_SECONDS, returning
// what wait4 returned and the status in `status`.
static pid_t numbers_wait(pid_t pid, int *status) {
	alarm(NUMBERS_WAIT_SECONDS);
	pid_t got = (pid_t)syscall(SYS_wait4, pid, status, 0, NULL);
	alarm(0);
	return got;
}

// A PID namespace seen from inside, as `hull run` makes one (ADR 0631):
// this program is process 1 there, and its parent is outside, so 0; a
// child has a number of the namespace's own, which wait4 and si_pid give;
// an orphan comes to process 1; SIGKILL from inside does not reach process
// 1; and a number the namespace never gave is ESRCH. A program that is not
// process 1 of a namespace has nothing to run on.
static void numbers(void) {
	if(getpid() != 1) {
		skip("not process 1 of a PID namespace: hull run runs it so");
		return;
	}
	CHECK(getppid() == 0);
	CHECK(syscall(SYS_gettid) == 1);
	struct sigaction action, before;
	memset(&action, 0, sizeof(action));
	action.sa_sigaction = numbers_on_child;
	action.sa_flags = SA_SIGINFO;
	sigemptyset(&action.sa_mask);
	CHECK(sigaction(SIGCHLD, &action, &before) == 0);
	// A child: its own number, and 1 as its parent's.
	int to_case[2];
	CHECK(pipe(to_case) == 0);
	pid_t child = fork();
	if(child == 0) {
		pid_t mine = getpid();
		_exit(mine > 1 && getppid() == 1 && write(to_case[1], &mine, sizeof(mine)) ==
				sizeof(mine) ? 0 : 1);
	}
	CHECK(child > 1);
	pid_t told = 0;
	CHECK(read(to_case[0], &told, sizeof(told)) == sizeof(told));
	CHECK(told == child);
	int status = 0;
	CHECK(numbers_wait(child, &status) == child);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	CHECK(numbers_si_pid == child);
	// An orphan comes to process 1, with no subreaper asked for.
	pid_t middle = fork();
	if(middle == 0) {
		pid_t orphan = fork();
		if(orphan == 0) {
			alarm(NUMBERS_WAIT_SECONDS);
			while(getppid() != 1)
				sleep_ms(1);
			_exit(5);
		}
		_exit(orphan > 0 && write(to_case[1], &orphan, sizeof(orphan)) == sizeof(orphan) ?
						0 : 1);
	}
	CHECK(middle > 1);
	pid_t orphan = 0;
	CHECK(read(to_case[0], &orphan, sizeof(orphan)) == sizeof(orphan));
	CHECK(numbers_wait(middle, &status) == middle);
	CHECK(orphan > 1 && numbers_wait(orphan, &status) == orphan);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 5);
	// SIGKILL from inside the namespace does not reach process 1.
	pid_t killer = fork();
	if(killer == 0)
		_exit(kill(1, SIGKILL) == 0 ? 0 : 1);
	CHECK(numbers_wait(killer, &status) == killer);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	CHECK(kill(1, 0) == 0);
	// A number the namespace has not given.
	CHECK_ERROR(kill(4000000, 0), ESRCH);
	CHECK_ERROR(syscall(SYS_wait4, 4000000, &status, WNOHANG, NULL), ECHILD);
	CHECK(sigaction(SIGCHLD, &before, NULL) == 0);
	close(to_case[0]);
	close(to_case[1]);
}

// How many SIGPIPE the seqpacket case has seen.
static volatile sig_atomic_t seqpacket_pipes;

static void on_seqpacket_pipe(int signal_number) {
	(void)signal_number;
	seqpacket_pipes++;
}

// Sends the `size` bytes at `data` from `fd` as one record, with
// descriptor `fd_sent` riding on it if it is not -1.
static ssize_t send_record(int fd, const void *data, size_t size, int fd_sent) {
	union {
		struct cmsghdr header;
		char room[CMSG_SPACE(sizeof(int))];
	} control;
	memset(&control, 0, sizeof(control));
	struct iovec iov = {(void *)data, size};
	struct msghdr message = {.msg_iov = &iov, .msg_iovlen = 1};
	if(fd_sent >= 0) {
		message.msg_control = control.room;
		message.msg_controllen = sizeof(control.room);
		struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message);
		cmsg->cmsg_level = SOL_SOCKET;
		cmsg->cmsg_type = SCM_RIGHTS;
		cmsg->cmsg_len = CMSG_LEN(sizeof(int));
		memcpy(CMSG_DATA(cmsg), &fd_sent, sizeof(int));
	}
	return sendmsg(fd, &message, 0);
}

// Receives one record from `fd` into the `size` bytes at `buffer`, with
// `flags`: what recvmsg returned, its msg_flags in `got_flags`, and the
// descriptor that came in `fd_got`, or -1.
static ssize_t receive_record(int fd, void *buffer, size_t size, int flags, int *got_flags,
		int *fd_got) {
	union {
		struct cmsghdr header;
		char room[CMSG_SPACE(sizeof(int))];
	} control;
	memset(&control, 0, sizeof(control));
	struct iovec iov = {buffer, size};
	struct msghdr message = {.msg_iov = &iov, .msg_iovlen = 1};
	message.msg_control = control.room;
	message.msg_controllen = sizeof(control.room);
	ssize_t got = recvmsg(fd, &message, flags);
	*got_flags = message.msg_flags;
	*fd_got = -1;
	struct cmsghdr *cmsg = got >= 0 ? CMSG_FIRSTHDR(&message) : NULL;
	if(cmsg && cmsg->cmsg_level == SOL_SOCKET && cmsg->cmsg_type == SCM_RIGHTS)
		memcpy(fd_got, CMSG_DATA(cmsg), sizeof(int));
	return got;
}

// AF_UNIX sequenced packet sockets keep the bounds of each send: a receive
// takes one record, cut short with MSG_TRUNC in msg_flags, or with the
// whole length when MSG_TRUNC is asked for; an empty record reads as 0 with
// the connection open; a record larger than any send buffer is EMSGSIZE;
// descriptors ride with their record; and a receive waits no longer than
// SO_RCVTIMEO. A named one listens and accepts as a stream socket, and
// refuses a stream socket's connect. The end reads as 0, and a send after
// it fails with EPIPE without SIGPIPE.
static void seqpacket(void) {
	int p[2];
	CHECK(socketpair(AF_UNIX, SOCK_SEQPACKET, 0, p) == 0);
	int type = -1;
	socklen_t size = sizeof(type);
	CHECK(getsockopt(p[0], SOL_SOCKET, SO_TYPE, &type, &size) == 0 && type == SOCK_SEQPACKET);
	char buffer[64];
	CHECK(send(p[0], "one", 3, 0) == 3);
	CHECK(write(p[0], "two", 3) == 3);
	CHECK(send(p[0], "", 0, 0) == 0);
	CHECK(send(p[0], "hello world", 11, MSG_EOR) == 11);
	CHECK(send(p[0], "hello world", 11, 0) == 11);
	CHECK(send(p[0], "hello world", 11, 0) == 11);
	CHECK(recv(p[1], buffer, sizeof(buffer), 0) == 3 && !memcmp(buffer, "one", 3));
	CHECK(read(p[1], buffer, sizeof(buffer)) == 3 && !memcmp(buffer, "two", 3));
	CHECK(recv(p[1], buffer, sizeof(buffer), MSG_DONTWAIT) == 0);
	int flags, fd_got;
	CHECK(receive_record(p[1], buffer, 5, 0, &flags, &fd_got) == 5);
	CHECK((flags & MSG_TRUNC) && !memcmp(buffer, "hello", 5));
	CHECK(recv(p[1], buffer, 5, MSG_TRUNC) == 11);
	CHECK(receive_record(p[1], buffer, 5, MSG_TRUNC, &flags, &fd_got) == 11);
	CHECK(flags & MSG_TRUNC);
	errno = 0;
	CHECK(recv(p[1], buffer, sizeof(buffer), MSG_DONTWAIT) == -1 && errno == EAGAIN);

	// A receive waits no longer than SO_RCVTIMEO says, which reads back.
	struct timeval limit = {.tv_usec = 100000};
	CHECK(setsockopt(p[1], SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit)) == 0);
	CHECK_ERROR(setsockopt(p[1], SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof(int)), EINVAL);
	long long began = now_ns(CLOCK_MONOTONIC);
	CHECK_ERROR(recv(p[1], buffer, sizeof(buffer), 0), EAGAIN);
	CHECK(now_ns(CLOCK_MONOTONIC) - began >= 99 * 1000000LL);
	memset(&limit, 0, sizeof(limit));
	size = sizeof(limit);
	CHECK(getsockopt(p[1], SOL_SOCKET, SO_RCVTIMEO, &limit, &size) == 0);
	CHECK(size == sizeof(limit) && limit.tv_sec == 0 && limit.tv_usec == 100000);
	limit.tv_usec = 0;
	CHECK(setsockopt(p[1], SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit)) == 0);

	size_t huge = 4 << 20;
	char *big = calloc(1, huge);
	CHECK(big != NULL);
	if(big)
		CHECK_ERROR(send(p[0], big, huge, 0), EMSGSIZE);
	free(big);

	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK(send_record(p[0], "a", 1, fds[1]) == 1);
	CHECK(send_record(p[0], "b", 1, -1) == 1);
	CHECK(send_record(p[0], "", 0, fds[0]) == 0);
	close(fds[0]);
	close(fds[1]);
	CHECK(receive_record(p[1], buffer, sizeof(buffer), 0, &flags, &fd_got) == 1);
	int writer = fd_got;
	CHECK(writer >= 0 && buffer[0] == 'a');
	CHECK(receive_record(p[1], buffer, sizeof(buffer), 0, &flags, &fd_got) == 1);
	CHECK(fd_got == -1 && buffer[0] == 'b');
	CHECK(receive_record(p[1], buffer, sizeof(buffer), 0, &flags, &fd_got) == 0);
	int reader = fd_got;
	CHECK(reader >= 0);
	CHECK(write(writer, "z", 1) == 1);
	CHECK(read(reader, buffer, 1) == 1 && buffer[0] == 'z');
	close(writer);
	close(reader);

	struct sigaction pipe_action = {.sa_handler = on_seqpacket_pipe};
	struct sigaction old_action;
	CHECK(sigaction(SIGPIPE, &pipe_action, &old_action) == 0);
	seqpacket_pipes = 0;
	CHECK(send(p[0], "last", 4, 0) == 4);
	CHECK(shutdown(p[0], SHUT_WR) == 0);
	CHECK_ERROR(send(p[0], "x", 1, 0), EPIPE);
	CHECK(recv(p[1], buffer, sizeof(buffer), 0) == 4);
	struct pollfd poller = {p[1], POLLIN | POLLRDHUP, 0};
	CHECK(poll(&poller, 1, 0) == 1 && (poller.revents & POLLRDHUP));
	CHECK(recv(p[1], buffer, sizeof(buffer), 0) == 0);
	close(p[1]);
	CHECK_ERROR(send(p[0], "x", 1, 0), EPIPE);
	CHECK(seqpacket_pipes == 0);
	CHECK(sigaction(SIGPIPE, &old_action, NULL) == 0);
	close(p[0]);

	struct sockaddr_un addr = {.sun_family = AF_UNIX};
	char path[512];
	in_scratch(path, sizeof(path), "seqpacket.sock");
	CHECK(strlen(path) < sizeof(addr.sun_path));
	if(strlen(path) >= sizeof(addr.sun_path))
		return;
	memcpy(addr.sun_path, path, strlen(path) + 1);
	int listener = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
	CHECK(listener >= 0);
	CHECK(bind(listener, (struct sockaddr *)&addr, sizeof(addr)) == 0);
	CHECK(listen(listener, 4) == 0);
	int stream = socket(AF_UNIX, SOCK_STREAM, 0);
	CHECK_ERROR(connect(stream, (struct sockaddr *)&addr, sizeof(addr)), EPROTOTYPE);
	close(stream);
	int client = socket(AF_UNIX, SOCK_SEQPACKET, 0);
	CHECK(connect(client, (struct sockaddr *)&addr, sizeof(addr)) == 0);
	int server = accept(listener, NULL, NULL);
	CHECK(server >= 0);
	type = -1;
	size = sizeof(type);
	CHECK(getsockopt(server, SOL_SOCKET, SO_TYPE, &type, &size) == 0 && type == SOCK_SEQPACKET);
	CHECK(send(client, "first", 5, 0) == 5);
	CHECK(send(client, "second", 6, 0) == 6);
	CHECK(recv(server, buffer, sizeof(buffer), 0) == 5 && !memcmp(buffer, "first", 5));
	CHECK(recv(server, buffer, sizeof(buffer), 0) == 6 && !memcmp(buffer, "second", 6));
	struct ucred cred;
	size = sizeof(cred);
	CHECK(getsockopt(server, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0
			&& cred.pid == getpid());
	close(server);
	close(client);
	close(listener);
	CHECK(unlink(addr.sun_path) == 0);
}

// Sends the byte `byte` on `fd` with an SCM_CREDENTIALS message that names
// process `pid`, user `uid` and group `gid`: what sendmsg returned.
static ssize_t send_credentials(int fd, char byte, pid_t pid, uid_t uid, gid_t gid) {
	union {
		struct cmsghdr header;
		char room[CMSG_SPACE(sizeof(struct ucred))];
	} control;
	memset(&control, 0, sizeof(control));
	struct ucred cred = {pid, uid, gid};
	struct iovec iov = {&byte, 1};
	struct msghdr message = {.msg_iov = &iov, .msg_iovlen = 1};
	message.msg_control = control.room;
	message.msg_controllen = sizeof(control.room);
	struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message);
	cmsg->cmsg_level = SOL_SOCKET;
	cmsg->cmsg_type = SCM_CREDENTIALS;
	cmsg->cmsg_len = CMSG_LEN(sizeof(struct ucred));
	memcpy(CMSG_DATA(cmsg), &cred, sizeof(cred));
	return sendmsg(fd, &message, 0);
}

// Receives one byte from `fd`, a socket that passes credentials, into
// `byte`, and the SCM_CREDENTIALS message that came with it into `cred`:
// 1 if both came, else 0.
static int receive_credentials(int fd, char *byte, struct ucred *cred) {
	union {
		struct cmsghdr header;
		char room[CMSG_SPACE(sizeof(struct ucred))];
	} control;
	memset(&control, 0, sizeof(control));
	struct iovec iov = {byte, 1};
	struct msghdr message = {.msg_iov = &iov, .msg_iovlen = 1};
	message.msg_control = control.room;
	message.msg_controllen = sizeof(control.room);
	if(recvmsg(fd, &message, 0) != 1)
		return 0;
	struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message);
	if(!cmsg || cmsg->cmsg_level != SOL_SOCKET || cmsg->cmsg_type != SCM_CREDENTIALS ||
			cmsg->cmsg_len != CMSG_LEN(sizeof(struct ucred)))
		return 0;
	memcpy(cred, CMSG_DATA(cmsg), sizeof(*cred));
	return 1;
}

// Whether the credentials `cred` are of process `pid`, user `uid` and
// group `gid`.
static int ucred_is(const struct ucred *cred, pid_t pid, uid_t uid, gid_t gid) {
	return cred->pid == pid && cred->uid == uid && cred->gid == gid;
}

// A listening Unix stream socket at `name` in this run's directory, its
// address in `addr`; -1 if it could not be made.
static int listen_at(const char *name, struct sockaddr_un *addr) {
	char path[512];
	in_scratch(path, sizeof(path), name);
	memset(addr, 0, sizeof(*addr));
	addr->sun_family = AF_UNIX;
	if(strlen(path) >= sizeof(addr->sun_path)) {
		FAIL("the socket's path fits in sun_path");
		return -1;
	}
	memcpy(addr->sun_path, path, strlen(path) + 1);
	unlink(path);
	int listener = socket(AF_UNIX, SOCK_STREAM, 0);
	CHECK(listener >= 0);
	CHECK(bind(listener, (struct sockaddr *)addr, sizeof(*addr)) == 0);
	CHECK(listen(listener, 4) == 0);
	return listener;
}

// The connection that comes next to `listener`, waited for for ten seconds
// at most; -1 if none came.
static int accept_soon(int listener) {
	struct pollfd poller = {listener, POLLIN, 0};
	if(poll(&poller, 1, 10000) != 1) {
		FAIL("a connection comes within ten seconds");
		return -1;
	}
	int conn = accept(listener, NULL, NULL);
	CHECK(conn >= 0);
	return conn;
}

// A Unix stream socket connected to `addr`; -1, said, if it could not be.
static int connected_to(const struct sockaddr_un *addr) {
	int fd = socket(AF_UNIX, SOCK_STREAM, 0);
	if(fd < 0 || connect(fd, (const struct sockaddr *)addr, sizeof(*addr)) != 0) {
		FAIL("the child connects to the program's socket");
		if(fd >= 0)
			close(fd);
		return -1;
	}
	return fd;
}

// A thread that takes a connection, and the descriptor accept gave it.
struct taker {
	int listener;
	int conn;
};

static void *take_connection(void *argument) {
	struct taker *taker = argument;
	taker->conn = accept(taker->listener, NULL, NULL);
	return NULL;
}

// dup2 as the system answers it: musl's makes the call again for as long as
// the answer is EBUSY.
static int dup2_once(int fd, int number) {
	return (int)syscall(SYS_dup2, fd, number);
}

// The number that a call of another thread has set aside, waited for for up
// to ten seconds: `lowest`, the lowest that was free, or the one after it,
// if the call came while this looked at `lowest`. A copy of `fd` goes onto
// each in turn and is closed again, until one is refused. -1 if none is.
static int number_set_aside(int fd, int lowest) {
	for(int tries = 0; tries < 5000; tries++) {
		for(int number = lowest; number <= lowest + 1; number++) {
			if(dup2_once(fd, number) != number)
				return errno == EBUSY ? number : -1;
			close(number);
		}
		sleep_ms(2);
	}
	return -1;
}

// A call that waits has its new descriptor's number from the start: while
// a thread waits in accept, dup2 onto the number is EBUSY, however often,
// it is not open, new descriptors of another thread pass it over, and the
// connection that comes at last has it.
static void fd_set_aside(void) {
	struct sockaddr_un addr;
	struct taker taker = {.listener = listen_at("set-aside", &addr), .conn = -1};
	if(taker.listener < 0)
		return;
	int lowest = dup(taker.listener);
	CHECK(lowest >= 0 && close(lowest) == 0);
	pthread_t thread;
	if(pthread_create(&thread, NULL, take_connection, &taker) != 0) {
		FAIL("a thread is made");
		return;
	}
	int held = number_set_aside(taker.listener, lowest);
	CHECK(held >= 0);
	CHECK_ERROR(dup2_once(taker.listener, held), EBUSY);
	CHECK_ERROR(fcntl(held, F_GETFD), EBADF);
	int next = dup(taker.listener), after = dup(taker.listener);
	CHECK(next == (held == lowest ? lowest + 1 : lowest));
	CHECK(after == lowest + 2);
	int conn = connected_to(&addr);
	CHECK(conn == lowest + 3);
	CHECK(pthread_join(thread, NULL) == 0);
	CHECK(taker.conn == held);
	const int open_fds[] = {next, after, conn, taker.conn, taker.listener};
	for(size_t i = 0; i < sizeof(open_fds) / sizeof(open_fds[0]); i++)
		close(open_fds[i]);
}

// What a child that has made itself user `real` with effective user
// `effective` (and group 0) does at the socket `addr`: it connects, reads
// this process at the other end as the user it is (root of the namespace),
// waits for the byte on `go` that says this process's end passes
// credentials, and sends one byte. It ends with 0, or 1 if a check failed.
static int peer_child(const struct sockaddr_un *addr, int go, uid_t real, uid_t effective) {
	case_failures = 0;
	CHECK(setresuid(real, effective, real) == 0);
	int fd = connected_to(addr);
	if(fd < 0)
		return 1;
	struct ucred cred;
	socklen_t size = sizeof(cred);
	CHECK(getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0);
	CHECK(size == sizeof(cred) && ucred_is(&cred, getppid(), 0, 0));
	char byte = 0;
	CHECK(read(go, &byte, 1) == 1);
	CHECK(send(fd, "u", 1, 0) == 1);
	close(fd);
	fflush(stdout);
	return case_failures ? 1 : 0;
}

// A peer that is another user of the namespace this runs in, which maps
// user 33: a child that becomes user 33 connects to this process, root
// there, and reads as 33, as it was when it connected (SO_PEERCRED, the
// effective user) and as it sends (SCM_CREDENTIALS, the real user), never
// as the person the namespace's root stands for. A child whose effective
// user alone is 33 reads as 33 at SO_PEERCRED and as root in its messages.
static void peer_as_another_user(void) {
	struct sockaddr_un addr;
	int listener = listen_at("another-user.sock", &addr);
	if(listener < 0)
		return;
	// Another user connects only to a socket it may write.
	CHECK(chmod(addr.sun_path, 0777) == 0);
	const uid_t users[2][2] = {{33, 33}, {0, 33}};
	for(int i = 0; i < 2; i++) {
		uid_t real = users[i][0], effective = users[i][1];
		int go[2];
		CHECK(pipe(go) == 0);
		fflush(stdout);
		pid_t child = fork();
		if(child == 0) {
			close(go[1]);
			_exit(peer_child(&addr, go[0], real, effective));
		}
		close(go[0]);
		int conn = accept_soon(listener);
		if(conn < 0) {
			close(go[1]);
			wait_raw(child);
			break;
		}
		struct ucred cred;
		socklen_t size = sizeof(cred);
		CHECK(getsockopt(conn, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0);
		CHECK(size == sizeof(cred) && ucred_is(&cred, child, effective, 0));
		int on = 1;
		CHECK(setsockopt(conn, SOL_SOCKET, SO_PASSCRED, &on, sizeof(on)) == 0);
		CHECK(write(go[1], "g", 1) == 1);
		char byte = 0;
		CHECK(receive_credentials(conn, &byte, &cred) && byte == 'u');
		CHECK(ucred_is(&cred, child, real, 0));
		close(go[1]);
		close(conn);
		CHECK_EXITED(child, 0);
	}
	close(listener);
	unlink(addr.sun_path);
}

// Whether the user namespace this runs in maps `id` (inside), by
// /proc/self/uid_map; -1 if it cannot be read.
static int map_holds(uint32_t id) {
	FILE *map = fopen("/proc/self/uid_map", "r");
	if(!map)
		return -1;
	unsigned long inside, outside, count;
	int holds = 0;
	while(fscanf(map, "%lu %lu %lu", &inside, &outside, &count) == 3)
		holds |= id >= inside && id - inside < count;
	fclose(map);
	return holds;
}

// Whether this runs in a user namespace of its own: one whose map is not
// the whole of the ids.
static int in_container(void) {
	FILE *map = fopen("/proc/self/uid_map", "r");
	if(!map)
		return 0;
	unsigned long inside, outside, count;
	int whole = fscanf(map, "%lu %lu %lu", &inside, &outside, &count) == 3 && inside == 0 &&
			outside == 0 && count == 4294967295UL;
	fclose(map);
	return !whole;
}

// A process's credentials inside a container (ADR 0632): root there, with
// the OCI runtime's capability sets; a user it becomes is checked as that
// user, and a Unix socket's peer reads as that user; an id outside the map
// is EINVAL; and setgroups after `deny` is EPERM. Run outside a container
// it has nothing to run on.
static void credentials(void) {
	if(!in_container()) {
		skip("not in a container's user namespace");
		return;
	}
	CHECK(getuid() == 0 && geteuid() == 0 && getgid() == 0);
	// The OCI runtime's sets: whatever they are, root's effective set is
	// its permitted one, and both hold what setuid and setgid need.
	struct cap_header header = {LINUX_CAP_VERSION_3, 0};
	struct cap_data data[2];
	CHECK(syscall(SYS_capget, &header, data) == 0);
	CHECK(data[0].effective == data[0].permitted && data[1].effective == data[1].permitted);
	CHECK(data[0].effective & (1U << 6) && data[0].effective & (1U << 7));
	CHECK(raw_prctl(LINUX_PR_CAPBSET_READ, 7, 0) == 1);
	// An id the map does not hold.
	if(map_holds(70000) == 0)
		CHECK_ERROR(setuid(70000), EINVAL);
	// A file of root's that only root may write.
	char path[PATH_MAX];
	int fd = open(in_scratch(path, sizeof(path), "roots"), O_WRONLY | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK(chmod(path, 0644) == 0);
	CHECK(chmod(scratch, 0755) == 0);
	pid_t child = fork();
	if(child == 0) {
		if(setresuid(33, 33, 33) != 0)
			_exit(2);
		uid_t real, effective, saved;
		if(getresuid(&real, &effective, &saved) != 0 || real != 33 || saved != 33)
			_exit(3);
		struct cap_data none[2];
		if(syscall(SYS_capget, &header, none) != 0 || none[0].effective || none[0].permitted)
			_exit(4);
		errno = 0;
		int opened = open(path, O_WRONLY);
		_exit(opened < 0 && errno == EACCES ? 0 : 5);
	}
	CHECK_EXITED(child, 0);
	// setgroups in a namespace whose setgroups file says deny.
	child = fork();
	if(child == 0) {
		if(syscall(SYS_unshare, (long)CLONE_NEWUSER) != 0)
			_exit(0);
		int file = open("/proc/self/setgroups", O_WRONLY);
		if(file < 0 || write(file, "deny", 4) != 4)
			_exit(6);
		close(file);
		_exit(syscall(SYS_setgroups, 0L, NULL) == -1 && errno == EPERM ? 0 : 7);
	}
	CHECK_EXITED(child, 0);
	unlink(path);
	peer_as_another_user();
}

// The user the case `users` starts most of its children as, and another; a
// group of the same number each.
#define ONE_USER 1000
#define OTHER_USER 33

// Makes the calling process user and group `id`, root no longer. 1 if it
// is.
static int become(uid_t id) {
	return setresgid(id, id, id) == 0 && setresuid(id, id, id) == 0;
}

// Runs `body` as user `id` in a child process, as in_child does.
static void as_user(uid_t id, void (*body)(void)) {
	fflush(stdout);
	pid_t child = fork();
	if(child == 0) {
		case_failures = 0;
		CHECK(become(id));
		if(!case_failures)
			body();
		fflush(stdout);
		_exit(case_failures ? 1 : 0);
	}
	CHECK(child > 0);
	if(child > 0)
		CHECK_EXITED(child, 0);
}

// The process the bodies below reach for: a child that is ONE_USER.
static pid_t resting;

// A child that becomes ONE_USER, makes a user namespace of its own if
// `apart`, and rests until it is killed. Its /proc files are its own, as
// they are root's of a process that has changed its user and does not say
// that it may be looked at (PR_SET_DUMPABLE).
static pid_t start_resting(int apart) {
	int ready[2];
	CHECK(pipe(ready) == 0);
	fflush(stdout);
	pid_t child = fork();
	if(child == 0) {
		if(!become(ONE_USER) || raw_prctl(LINUX_PR_SET_DUMPABLE, 1, 0) != 0)
			_exit(2);
		if(apart && syscall(SYS_unshare, CLONE_NEWUSER) != 0)
			_exit(3);
		if(write(ready[1], "r", 1) != 1)
			_exit(4);
		for(;;)
			pause();
	}
	CHECK(child > 0);
	close(ready[1]);
	char byte;
	CHECK(read(ready[0], &byte, 1) == 1);
	close(ready[0]);
	return child;
}

// Ends the child start_resting made.
static void end_resting(pid_t child) {
	CHECK(kill(child, SIGKILL) == 0);
	int status = wait_raw(child);
	CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
}

// The file `name` of the resting process's folder in /proc.
static const char *of_resting(const char *name) {
	static char path[64];
	snprintf(path, sizeof(path), "/proc/%d/%s", (int)resting, name);
	return path;
}

// The links of /proc that lead into a process.
static const char *const INTO[] = {"cwd", "root", "exe", "fd/0"};

// The files of the resting process in /proc are its user's, as the calling
// user sees them.
static void resting_owns_its_files(void) {
	static const char *const files[] = {"", "status", "maps", "fd", "task"};
	struct stat held;
	for(size_t i = 0; i < sizeof(files) / sizeof(files[0]); i++) {
		CHECK(stat(of_resting(files[i]), &held) == 0);
		CHECK(held.st_uid == ONE_USER && held.st_gid == ONE_USER);
	}
}

// Another user of the container's reaches none of ONE_USER's processes: not
// with a signal but SIGCONT in its session, nor to change its scheduling
// or read its limits, nor to see its memory's places, its files and where
// it is in the file system. What /proc shows everyone it reads.
static void another_users_process(void) {
	struct rlimit limit;
	char target[PATH_MAX];
	resting_owns_its_files();
	CHECK_ERROR(open(of_resting("maps"), O_RDONLY), EACCES);
	CHECK_ERROR(open(of_resting("environ"), O_RDONLY), EACCES);
	CHECK_ERROR(open(of_resting("fd"), O_RDONLY | O_DIRECTORY), EACCES);
	for(size_t i = 0; i < sizeof(INTO) / sizeof(INTO[0]); i++)
		CHECK_ERROR(readlink(of_resting(INTO[i]), target, sizeof(target)), EACCES);
	int status = open(of_resting("status"), O_RDONLY);
	CHECK(status >= 0 && read(status, target, sizeof(target)) > 0);
	close(status);
	CHECK_ERROR(kill(resting, 0), EPERM);
	CHECK_ERROR(kill(resting, SIGTERM), EPERM);
	CHECK(kill(resting, SIGCONT) == 0);
	CHECK_ERROR(setpriority(PRIO_PROCESS, (id_t)resting, 5), EPERM);
	CHECK_ERROR(setpriority(PRIO_USER, ONE_USER, 5), EPERM);
	CHECK_ERROR(syscall(SYS_prlimit64, (long)resting, (long)RLIMIT_NOFILE, NULL, &limit), EPERM);
}

// The same user's process it may reach; and PRIO_USER names the user's own
// processes, by the user's number here or by 0.
static void own_users_process(void) {
	struct rlimit limit;
	char target[PATH_MAX];
	resting_owns_its_files();
	int maps = open(of_resting("maps"), O_RDONLY);
	CHECK(maps >= 0 && read(maps, target, sizeof(target)) > 0);
	close(maps);
	for(size_t i = 0; i < sizeof(INTO) / sizeof(INTO[0]); i++)
		CHECK(readlink(of_resting(INTO[i]), target, sizeof(target)) > 0);
	CHECK(kill(resting, 0) == 0);
	CHECK(syscall(SYS_prlimit64, (long)resting, (long)RLIMIT_NOFILE, NULL, &limit) == 0);
	CHECK(setpriority(PRIO_PROCESS, (id_t)resting, 3) == 0);
	CHECK(getpriority(PRIO_PROCESS, (id_t)resting) == 3);
	CHECK(setpriority(PRIO_USER, 0, 4) == 0);
	CHECK(getpriority(PRIO_PROCESS, (id_t)resting) == 4 && getpriority(PRIO_PROCESS, 0) == 4);
	CHECK(setpriority(PRIO_USER, ONE_USER, 6) == 0);
	CHECK(getpriority(PRIO_PROCESS, (id_t)resting) == 6 && getpriority(PRIO_PROCESS, 0) == 6);
	CHECK_ERROR(setpriority(PRIO_USER, 54321, 6), ESRCH);
}

#ifndef SYS_faccessat2
#define SYS_faccessat2 439
#endif
#define LINUX_AT_EACCESS 0x200

// access asks for the real user, as a set-user-ID program calls it to learn
// what its caller may do, and AT_EACCESS for the effective one.
static void access_as_the_real_user(void) {
	char path[PATH_MAX];
	int fd = open(in_scratch(path, sizeof(path), "roots-own"), O_WRONLY | O_CREAT | O_TRUNC, 0600);
	CHECK(fd >= 0);
	close(fd);
	CHECK(setresuid(ONE_USER, 0, 0) == 0);
	fd = open(path, O_RDONLY);
	CHECK(fd >= 0);
	close(fd);
	CHECK_ERROR(syscall(SYS_access, path, (long)R_OK), EACCES);
	CHECK_ERROR(syscall(SYS_faccessat, (long)AT_FDCWD, path, (long)R_OK), EACCES);
	CHECK_ERROR(syscall(SYS_faccessat2, (long)AT_FDCWD, path, (long)R_OK, 0L), EACCES);
	CHECK(syscall(SYS_faccessat2, (long)AT_FDCWD, path, (long)R_OK, (long)LINUX_AT_EACCESS) == 0);
	CHECK(unlink(path) == 0);
}

// A process that becomes another user has the signal it asked for at its
// parent's end no longer.
static void another_user_leaves_its_parent(void) {
	int value = -1;
	CHECK(raw_prctl(LINUX_PR_SET_PDEATHSIG, SIGUSR1, 0) == 0);
	CHECK(become(ONE_USER));
	CHECK(raw_prctl(LINUX_PR_GET_PDEATHSIG, (unsigned long)&value, 0) == 0 && value == 0);
	CHECK(raw_prctl(LINUX_PR_SET_PDEATHSIG, SIGUSR1, 0) == 0);
	CHECK(raw_prctl(LINUX_PR_GET_PDEATHSIG, (unsigned long)&value, 0) == 0 && value == SIGUSR1);
}

// A write to a map file is judged by who opened the file as well as by who
// writes: root maps nothing for a user it has opened the file as, but that
// user's own id.
static void map_opened_by_another_user(void) {
	pid_t apart = start_resting(1);
	char path[64];
	snprintf(path, sizeof(path), "/proc/%d/uid_map", (int)apart);
	CHECK(seteuid(ONE_USER) == 0);
	int fd = open(path, O_WRONLY);
	CHECK(fd >= 0);
	CHECK(seteuid(0) == 0);
	CHECK_ERROR(write(fd, "0 0 1\n", 6), EPERM);
	CHECK(write(fd, "0 1000 1\n", 9) == 9);
	close(fd);
	end_resting(apart);
}

// Exits with 0 if the program was started as `users`, which is
// `USER:EFFECTIVE:SECURE`: the calls, and the auxiliary vector a C library
// goes by, which a set-user-ID program's is told AT_SECURE in.
static int runs_as(const char *users) {
	unsigned user, effective, secure;
	if(sscanf(users, "%u:%u:%u", &user, &effective, &secure) != 3)
		return 2;
	if(getuid() != user || geteuid() != effective)
		return 3;
	if(getauxval(AT_UID) != user || getauxval(AT_EUID) != effective)
		return 4;
	if(getauxval(AT_GID) != getgid() || getauxval(AT_EGID) != getegid())
		return 5;
	return getauxval(AT_SECURE) == secure ? 0 : 6;
}

// Runs `path` with the one argument `argument`, if there is one, as user
// ONE_USER: what it exited with.
static int run_as_one_user(const char *path, const char *argument) {
	fflush(stdout);
	pid_t child = fork();
	if(child == 0) {
		if(!become(ONE_USER))
			_exit(20);
		execl(path, path, argument, (char *)NULL);
		_exit(21);
	}
	int status = wait_raw(child);
	return WIFEXITED(status) ? WEXITSTATUS(status) : 100;
}

// Copies this program to `path`, as user `owner`'s with mode `mode`.
static void copy_self(const char *path, uid_t owner, mode_t mode) {
	int from = open(self_path, O_RDONLY), to = open(path, O_WRONLY | O_CREAT | O_EXCL, 0700);
	CHECK(from >= 0 && to >= 0);
	char buffer[4096];
	ssize_t got;
	while((got = read(from, buffer, sizeof(buffer))) > 0)
		if(write(to, buffer, (size_t)got) != got)
			break;
	CHECK(got == 0);
	CHECK(fchown(to, owner, owner) == 0 && fchmod(to, mode) == 0);
	close(from);
	close(to);
}

// Makes the script `path`, OTHER_USER's with the set-user-ID bit, whose
// interpreter `interpreter` checks that it runs as `users`.
static void make_script(const char *path, const char *interpreter, const char *users) {
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0700);
	CHECK(fd >= 0);
	dprintf(fd, "#!%s --runs-as=%s\n", interpreter, users);
	CHECK(fchown(fd, OTHER_USER, OTHER_USER) == 0 && fchmod(fd, 04755) == 0);
	close(fd);
}

// Whether a set-user-ID bit counts in this run's directory, which Linux may
// have mounted nosuid.
static int set_user_ids_count(void) {
	struct statvfs held;
	return statvfs(scratch, &held) == 0 && (on_dukovo || !(held.f_flag & ST_NOSUID));
}

// A set-user-ID program runs as its owner and is told so (AT_SECURE); a
// program without the bit runs as its runner; a script's own bit gives
// nothing, and its interpreter's does.
static void set_user_id_programs(void) {
	if(!set_user_ids_count()) {
		note("set-user-ID programs are not tried in a file system mounted nosuid");
		return;
	}
	char plain[PATH_MAX], set[PATH_MAX], script[PATH_MAX];
	copy_self(in_scratch(plain, sizeof(plain), "plain"), OTHER_USER, 0755);
	copy_self(in_scratch(set, sizeof(set), "set-user-id"), OTHER_USER, 04755);
	in_scratch(script, sizeof(script), "script");
	CHECK(run_as_one_user(plain, "--runs-as=1000:1000:0") == 0);
	CHECK(run_as_one_user(set, "--runs-as=1000:33:1") == 0);
	make_script(script, plain, "1000:1000:0");
	CHECK(run_as_one_user(script, NULL) == 0);
	make_script(script, set, "1000:33:1");
	CHECK(run_as_one_user(script, NULL) == 0);
	CHECK(unlink(plain) == 0 && unlink(set) == 0 && unlink(script) == 0);
}

// Exits with 0 if the program may not read its own file.
static int unread(void) {
	int fd = open("/proc/self/exe", O_RDONLY);
	return fd < 0 && errno == EACCES ? 0 : 7;
}

// The program that no user but root may read, and each may run.
static char run_only[PATH_MAX];

// It stays closed to a user who may not read it.
static void no_read_of_run_only(void) {
	CHECK(access(run_only, X_OK) == 0);
	CHECK_ERROR(access(run_only, R_OK), EACCES);
	CHECK_ERROR(open(run_only, O_RDONLY), EACCES);
	CHECK_ERROR(open(run_only, O_RDWR), EACCES);
}

// On Dukovo a program that its user may not read is refused to a process
// with no_new_privs, and to one in a user namespace made inside the
// container (ADR 1346); on Linux both run it.
static void run_only_without_new_privileges(void) {
	CHECK(raw_prctl(LINUX_PR_SET_NO_NEW_PRIVS, 1, 0) == 0);
	if(on_dukovo)
		CHECK_ERROR(execl(run_only, run_only, "--unread", (char *)NULL), EACCES);
}
static void run_only_in_a_namespace_of_its_own(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	if(on_dukovo)
		CHECK_ERROR(execl(run_only, run_only, "--unread", (char *)NULL), EACCES);
}

// A user runs a program that they may not read, as a distribution's sudo
// is, with the set-user-ID bit and without, as a program, as a script and as
// a script's interpreter, and still cannot read it. What is no program is
// refused with EACCES, at once for a pipe that nobody writes.
static void run_only_programs(void) {
	char plain[PATH_MAX], script[PATH_MAX], fifo[PATH_MAX];
	copy_self(in_scratch(plain, sizeof(plain), "plain"), OTHER_USER, 0755);
	in_scratch(script, sizeof(script), "script");
	copy_self(in_scratch(run_only, sizeof(run_only), "run-only"), OTHER_USER, 0111);
	CHECK(run_as_one_user(run_only, "--runs-as=1000:1000:0") == 0);
	CHECK(run_as_one_user(run_only, "--unread") == 0);
	as_user(ONE_USER, no_read_of_run_only);
	as_user(ONE_USER, run_only_without_new_privileges);
	as_user(ONE_USER, run_only_in_a_namespace_of_its_own);
	make_script(script, run_only, "1000:1000:0");
	CHECK(run_as_one_user(script, NULL) == 0);
	make_script(script, plain, "1000:1000:0");
	CHECK(chmod(script, 0111) == 0);
	CHECK(run_as_one_user(script, NULL) == 0);
	if(set_user_ids_count()) {
		CHECK(chmod(run_only, 04111) == 0);
		CHECK(run_as_one_user(run_only, "--runs-as=1000:33:1") == 0);
		CHECK(run_as_one_user(run_only, "--unread") == 0);
	}
	CHECK(chmod(run_only, 0) == 0);
	CHECK(run_as_one_user(run_only, "--unread") == 21);
	CHECK(mkfifo(in_scratch(fifo, sizeof(fifo), "fifo"), 0111) == 0);
	CHECK(run_as_one_user(fifo, NULL) == 21);
	CHECK(unlink(plain) == 0 && unlink(run_only) == 0 && unlink(script) == 0 && unlink(fifo) == 0);
}

// Two users of a container, whom its user namespace maps, keep apart as two
// users of a Linux machine do, though each process of the container acts
// for the one person who runs it: what a process may do to another's and
// see of it in /proc, whom `access` asks for, what a set-user-ID program is
// told, that a program they may not read runs, and what root may do with a
// map file it opened as a user. Run outside a container it has nothing to
// run on.
static void users(void) {
	if(!in_container() || map_holds(ONE_USER) != 1 || map_holds(OTHER_USER) != 1) {
		skip("not in a container's user namespace with users of its own");
		return;
	}
	CHECK(chmod(scratch, 0755) == 0);
	resting = start_resting(0);
	as_user(OTHER_USER, another_users_process);
	as_user(ONE_USER, own_users_process);
	// Root here reaches every user's.
	CHECK(setpriority(PRIO_USER, ONE_USER, 7) == 0);
	CHECK(getpriority(PRIO_PROCESS, (id_t)resting) == 7 && getpriority(PRIO_PROCESS, 0) == 0);
	CHECK(kill(resting, 0) == 0);
	end_resting(resting);
	in_child(access_as_the_real_user);
	in_child(another_user_leaves_its_parent);
	in_child(map_opened_by_another_user);
	set_user_id_programs();
	run_only_programs();
}

// In a user namespace a program made inside a container it is privileged
// over nothing of the container's: not over the host name, nor over the
// network's interfaces.
static void container_from_below(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK_ERROR(sethostname("linux-core-below", 16), EPERM);
	int udp = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
	struct ifreq request;
	memset(&request, 0, sizeof(request));
	strcpy(request.ifr_name, "lo");
	// A program with no linuxd has none of the interface requests.
	if(udp >= 0 && ioctl(udp, SIOCGIFFLAGS, &request) == 0)
		CHECK_ERROR(ioctl(udp, SIOCSIFFLAGS, &request), EPERM);
	close(udp);
}

// A container's host name (ADR 0634): uname gives the name the container
// was given, and sethostname and setdomainname change it for the
// container alone, which the test that runs the case checks outside. A
// name longer than 64 bytes is EINVAL, and a program in a user namespace of
// its own below the container's changes nothing of it. Run outside a
// container it has nothing to run on.
static void uts(void) {
	if(!in_container()) {
		skip("not in a container's user namespace");
		return;
	}
	struct utsname before;
	CHECK(uname(&before) == 0);
	CHECK(sethostname("linux-core-uts", 14) == 0);
	CHECK(setdomainname("linux-core.test", 15) == 0);
	struct utsname after;
	CHECK(uname(&after) == 0);
	CHECK(strcmp(after.nodename, "linux-core-uts") == 0);
	CHECK(strcmp(after.domainname, "linux-core.test") == 0);
	char name[65];
	CHECK(gethostname(name, sizeof(name)) == 0 && strcmp(name, "linux-core-uts") == 0);
	// A child shares it, as it shares the namespace.
	pid_t child = fork();
	if(child == 0) {
		struct utsname seen;
		_exit(uname(&seen) == 0 && strcmp(seen.nodename, "linux-core-uts") == 0 ? 0 : 1);
	}
	CHECK_EXITED(child, 0);
	char long_name[66];
	memset(long_name, 'n', sizeof(long_name));
	CHECK_ERROR(sethostname(long_name, 65), EINVAL);
	CHECK(sethostname(long_name, 64) == 0);
	in_child(container_from_below);
	CHECK(gethostname(name, sizeof(name)) == 0 && strlen(name) == 64);
	CHECK(sethostname(before.nodename, strlen(before.nodename)) == 0);
	CHECK(setdomainname(before.domainname, strlen(before.domainname)) == 0);
}

// How much of a container's memory the case `memory_full` leaves for
// itself once it has filled the rest, and the netlink sockets and requests
// on each whose answers linuxd is to keep then, which take more than that.
#define FULL_ROOM (64 * 1024)
#define FULL_SOCKETS 16
#define FULL_REQUESTS 128

// Writes to `file` until the system has no room for more.
static void fill(int file) {
	static char block[65536];
	memset(block, 1, sizeof(block));
	for(size_t size = sizeof(block); size >= 4096; size /= 2)
		while(write(file, block, size) == (ssize_t)size)
			;
	CHECK(errno == ENOSPC);
}

// In a container whose memory is full, /proc and netlink still answer: what
// linuxd takes to do it is not the container's to use up. A memory file that
// takes all there is fills it. Linux ends a program of the container there
// instead of the write, and has no linuxd; run elsewhere it has nothing to
// run on.
static void memory_full(void) {
	if(!in_container() || !on_dukovo) {
		skip("not in a container of Dukovo's");
		return;
	}
	// RTM_GETLINK of the first interface, lo, by its number: the headers of
	// musl do not have it.
	struct {
		uint32_t length;
		uint16_t type, flags;
		uint32_t sequence, port;
		uint8_t family, padding;
		uint16_t kind;
		int32_t index;
		uint32_t state, change;
	} request = {.length = sizeof(request), .type = 18, .flags = 1, .index = 1};
	int sockets[FULL_SOCKETS];
	for(int i = 0; i < FULL_SOCKETS; i++) {
		sockets[i] = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, 0);
		CHECK(sockets[i] >= 0);
	}
	const char *path = "/dev/shm/linux-core-full";
	int file = open(path, O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
	CHECK(file >= 0);
	fill(file);
	CHECK(ftruncate(file, lseek(file, 0, SEEK_CUR) - FULL_ROOM) == 0);
	int refused = 0;
	for(int turn = 0; turn < FULL_REQUESTS; turn++)
		for(int i = 0; i < FULL_SOCKETS; i++)
			refused += send(sockets[i], &request, sizeof(request), 0) != sizeof(request);
	CHECK(refused == 0);
	char text[2048];
	int meminfo = open("/proc/meminfo", O_RDONLY | O_CLOEXEC);
	CHECK(meminfo >= 0 && read(meminfo, text, sizeof(text)) > 9);
	CHECK(!memcmp(text, "MemTotal:", 9));
	close(meminfo);
	for(int i = 0; i < FULL_SOCKETS; i++) {
		// RTM_NEWLINK, from the very linuxd that was asked.
		CHECK(recv(sockets[i], text, sizeof(text), 0) > 32 && text[4] == 16);
		close(sockets[i]);
	}
	close(file);
	CHECK(unlink(path) == 0);
}

// A container's seccomp profile that refuses mkdir with EPERM, which the
// runtime set with radix-process(2)'s exec_filter before this program's
// first instruction (ADR 0634): mkdir fails with EPERM, and getpid, which
// the profile allows, works. Run with --no-files, as under such a profile
// the program can make no directory of its own; in no container it has
// nothing to run on.
static void exec_filter(void) {
	if(!in_container()) {
		skip("not in a container's user namespace");
		return;
	}
	CHECK_ERROR(mkdir("/tmp/linux-core-refused", 0755), EPERM);
	CHECK(getpid() > 0);
	CHECK(syscall(SYS_getpid) == getpid());
}

// System V shared memory and semaphores (ADR 0634): a segment made,
// attached, written in a child and read in the parent, its status, a
// detach and IPC_RMID; a semaphore a child takes with SEM_UNDO comes back
// when it exits, IPC_NOWAIT and semtimedop give up with EAGAIN, and a set
// removed is gone.
static void sysv(void) {
	int id = shmget(IPC_PRIVATE, 2 * PAGE, IPC_CREAT | 0600);
	CHECK(id >= 0);
	if(id < 0)
		return;
	char *shared = shmat(id, NULL, 0);
	CHECK(shared != (void *)-1);
	if(shared == (void *)-1) {
		shmctl(id, IPC_RMID, NULL);
		return;
	}
	pid_t child = fork();
	if(child == 0) {
		strcpy(shared + PAGE, "written by the child");
		_exit(0);
	}
	CHECK_EXITED(child, 0);
	CHECK(strcmp(shared + PAGE, "written by the child") == 0);
	struct shmid_ds status;
	CHECK(shmctl(id, IPC_STAT, &status) == 0);
	CHECK(status.shm_segsz == 2 * PAGE && status.shm_nattch == 1);
	CHECK(status.shm_cpid == getpid() && (status.shm_perm.mode & 0777) == 0600);
	CHECK(status.shm_perm.uid == geteuid() && status.shm_perm.cuid == geteuid());
	// Attached twice, read only the second time.
	const char *again = shmat(id, NULL, SHM_RDONLY);
	CHECK(again != (void *)-1 && strcmp(again + PAGE, "written by the child") == 0);
	CHECK(shmctl(id, IPC_STAT, &status) == 0 && status.shm_nattch == 2);
	CHECK(shmdt(again) == 0);
	CHECK_ERROR(shmdt(shared + 1), EINVAL);
	CHECK(shmdt(shared) == 0);
	CHECK_ERROR(shmdt(shared), EINVAL);
	CHECK(shmctl(id, IPC_RMID, NULL) == 0);
	CHECK_ERROR(shmctl(id, IPC_STAT, &status), EINVAL);
	CHECK_ERROR(shmat(id, NULL, 0), EINVAL);

	int set = semget(IPC_PRIVATE, 2, IPC_CREAT | 0600);
	CHECK(set >= 0);
	if(set < 0)
		return;
	CHECK(semctl(set, 0, SETVAL, 1) == 0);
	CHECK(semctl(set, 0, GETVAL) == 1 && semctl(set, 1, GETVAL) == 0);
	child = fork();
	if(child == 0) {
		struct sembuf take = {0, -1, SEM_UNDO};
		if(semop(set, &take, 1) != 0)
			_exit(2);
		_exit(semctl(set, 0, GETVAL) == 0 && semctl(set, 0, GETPID) == getpid() ? 0 : 3);
	}
	CHECK_EXITED(child, 0);
	// Its undo gave the semaphore back as it exited.
	CHECK(semctl(set, 0, GETVAL) == 1);
	struct sembuf wait_zero = {1, -1, IPC_NOWAIT};
	CHECK_ERROR(semop(set, &wait_zero, 1), EAGAIN);
	struct sembuf take = {1, -1, 0};
	struct timespec short_wait = {0, 20 * 1000 * 1000};
	long long before = now_ns(CLOCK_MONOTONIC);
	CHECK_ERROR(semtimedop(set, &take, 1, &short_wait), EAGAIN);
	CHECK(now_ns(CLOCK_MONOTONIC) - before >= 15 * 1000 * 1000);
	unsigned short values[2] = {4, 5};
	CHECK(semctl(set, 0, SETALL, values) == 0);
	values[0] = values[1] = 0;
	CHECK(semctl(set, 0, GETALL, values) == 0 && values[0] == 4 && values[1] == 5);
	struct semid_ds set_status;
	CHECK(semctl(set, 0, IPC_STAT, &set_status) == 0 && set_status.sem_nsems == 2);
	CHECK(semctl(set, 0, IPC_RMID) == 0);
	CHECK_ERROR(semctl(set, 0, GETVAL), EINVAL);
}

// The name and number of namespace link `kind` of this process, as
// readlink gives it: `kind:[number]`; 0 if it is not one.
static unsigned long namespace_number(const char *kind) {
	char path[64], link[96], expected[32];
	snprintf(path, sizeof(path), "/proc/self/ns/%s", kind);
	ssize_t len = readlink(path, link, sizeof(link) - 1);
	if(len <= 0)
		return 0;
	link[len] = 0;
	unsigned long number = 0;
	int end = 0;
	snprintf(expected, sizeof(expected), "%s:[%%lu]%%n", kind);
	if(sscanf(link, expected, &number, &end) != 1 || end != len)
		return 0;
	return number;
}

// Linux's fixed number of the machine's own PID namespace.
#define MACHINE_PID_NAMESPACE 4026531836UL

// The links of /proc/self/ns (ADR 0634): each reads `kind:[number]`; a
// child's PID namespace is its parent's; an open one is a file whose
// inode is that number, which `setns` with its own namespace takes; and
// in a container the PID namespace is not the machine's.
static void ns_links(void) {
	static const char *const kinds[] = {"pid", "pid_for_children", "user", "uts", "ipc",
			"mnt", "net", "cgroup", "time", "time_for_children"};
	const char *link_kind[] = {"pid", "pid", "user", "uts", "ipc", "mnt", "net", "cgroup",
			"time", "time"};
	char path[64], link[96];
	for(size_t i = 0; i < sizeof(kinds) / sizeof(kinds[0]); i++) {
		snprintf(path, sizeof(path), "/proc/self/ns/%s", kinds[i]);
		ssize_t len = readlink(path, link, sizeof(link) - 1);
		CHECK(len > 0);
		if(len <= 0)
			continue;
		link[len] = 0;
		size_t name = strlen(link_kind[i]);
		CHECK(strncmp(link, link_kind[i], name) == 0 && link[name] == ':');
	}
	unsigned long pid = namespace_number("pid");
	CHECK(pid != 0);
	int pipes[2];
	CHECK(pipe(pipes) == 0);
	pid_t child = fork();
	if(child == 0) {
		unsigned long seen = namespace_number("pid");
		_exit(write(pipes[1], &seen, sizeof(seen)) == sizeof(seen) ? 0 : 1);
	}
	CHECK_EXITED(child, 0);
	unsigned long childs = 0;
	CHECK(read(pipes[0], &childs, sizeof(childs)) == sizeof(childs) && childs == pid);
	close(pipes[0]);
	close(pipes[1]);
	int fd = open("/proc/self/ns/pid", O_RDONLY | O_CLOEXEC);
	CHECK(fd >= 0);
	if(fd >= 0) {
		struct stat st;
		CHECK(fstat(fd, &st) == 0 && st.st_ino == pid);
		CHECK(syscall(SYS_setns, fd, (long)CLONE_NEWPID) == 0 || errno == EPERM);
		close(fd);
	}
	if(in_container())
		CHECK(pid != MACHINE_PID_NAMESPACE);
	else if(on_dukovo)
		CHECK(pid == MACHINE_PID_NAMESPACE);
	CHECK_ERROR(readlink("/proc/self/ns/none", link, sizeof(link)), ENOENT);
}

// What linux/sched.h, linux/mount.h, linux/capability.h and the kernel's
// overflow ids call what the namespace cases use.
#ifndef CLONE_NEWCGROUP
#define CLONE_NEWCGROUP 0x02000000
#endif
#ifndef SYS_pidfd_open
#define SYS_pidfd_open 434
#endif
#define LINUX_CAP_SYS_ADMIN 21
#define LINUX_OVERFLOW_ID 65534U
#define LINUX_MS_BIND 4096UL
#define LINUX_MS_REC 16384UL
#define LINUX_MNT_DETACH 2UL
#define LINUX_MS_PRIVATE (1UL << 18)
#define LINUX_UMOUNT_NOFOLLOW 8UL
#define LINUX_NS_GET_OWNER_UID 0xb704UL

// The number in the namespace link `name` of /proc/self/ns, which reads
// `kind:[number]`, 0 if it is not one: `pid_for_children` reads `pid`.
static unsigned long link_number(const char *name, const char *kind) {
	char path[64], link[96], expected[32];
	snprintf(path, sizeof(path), "/proc/self/ns/%s", name);
	ssize_t len = readlink(path, link, sizeof(link) - 1);
	if(len <= 0)
		return 0;
	link[len] = 0;
	unsigned long number = 0;
	int end = 0;
	snprintf(expected, sizeof(expected), "%s:[%%lu]%%n", kind);
	if(sscanf(link, expected, &number, &end) != 1 || end != len)
		return 0;
	return number;
}

// Whether this program holds CAP_SYS_ADMIN in the user namespace it is in:
// the superuser of a Linux machine does, an unprivileged program does not
// until it makes a namespace of its own.
static int has_admin(void) {
	struct cap_header header = {LINUX_CAP_VERSION_3, 0};
	struct cap_data data[2];
	return syscall(SYS_capget, &header, data) == 0 &&
			(data[0].effective & (1U << LINUX_CAP_SYS_ADMIN)) != 0;
}

// Writes `text` to the file `path` in one write from its start, as the
// files of a user map are written; 0 if it was all taken, else -1 with the
// errno of the open or the write.
static int write_once(const char *path, const char *text) {
	int fd = open(path, O_WRONLY);
	if(fd < 0)
		return -1;
	size_t len = strlen(text);
	ssize_t wrote = write(fd, text, len);
	int saved = errno;
	close(fd);
	errno = saved;
	return wrote == (ssize_t)len ? 0 : -1;
}

// Makes the user namespace this program is in map the user and group it
// was in the one outside, `uid` and `gid`, to root: an unprivileged
// program may map only its own ids, and its groups only after setgroups
// says deny. 0, or -1 with the errno of the write that was refused.
static int map_to_root(uid_t uid, gid_t gid) {
	char line[64];
	if(write_once("/proc/self/setgroups", "deny") != 0)
		return -1;
	snprintf(line, sizeof(line), "0 %u 1\n", (unsigned)gid);
	if(write_once("/proc/self/gid_map", line) != 0)
		return -1;
	snprintf(line, sizeof(line), "0 %u 1\n", (unsigned)uid);
	return write_once("/proc/self/uid_map", line);
}

// Whether a program may make user namespaces and be privileged in them. On
// Dukovo it may; on a Linux machine it may unless the machine forbids it
// (a container's profile, or Ubuntu's AppArmor, which takes the privilege
// away unless kernel.apparmor_restrict_unprivileged_userns is 0), and a
// case that has none to run on says so.
static int namespaces_allowed(void) {
	fflush(stdout);
	pid_t child = fork();
	if(child == 0)
		_exit(syscall(SYS_unshare, CLONE_NEWUSER) == 0 &&
						syscall(SYS_unshare, CLONE_NEWUTS) == 0
				? 0
				: 1);
	CHECK(child > 0);
	if(child < 0)
		return 0;
	int status = wait_raw(child);
	if(WIFEXITED(status) && WEXITSTATUS(status) == 0)
		return 1;
	if(on_dukovo)
		FAIL("a program makes a user namespace and is privileged in it");
	else
		skip("this machine does not let a program make a user namespace");
	return 0;
}

static atomic_int idle_stop;

// A thread that does nothing until `idle_stop` is set.
static void *idle_thread(void *argument) {
	(void)argument;
	while(!atomic_load(&idle_stop))
		sleep_ms(5);
	return NULL;
}

// A user namespace is no one a process of several threads can make for
// one thread: EINVAL, whatever the program's privilege.
static void unshare_user_threads(void) {
	pthread_t thread;
	atomic_store(&idle_stop, 0);
	CHECK(pthread_create(&thread, NULL, idle_thread, NULL) == 0);
	unsigned long before = namespace_number("user");
	CHECK_ERROR(syscall(SYS_unshare, CLONE_NEWUSER), EINVAL);
	CHECK(namespace_number("user") == before);
	atomic_store(&idle_stop, 1);
	pthread_join(thread, NULL);
}

#ifndef SYS_seccomp
#define SYS_seccomp 317
#endif

// Sets a seccomp filter that allows every call, as seccomp(2) with
// SECCOMP_SET_MODE_FILTER: a program of one BPF_RET.
static long allow_every_call(void) {
	struct {
		uint16_t code;
		uint8_t jump_true, jump_false;
		uint32_t value;
	} allow = {0x06, 0, 0, 0x7fff0000};
	struct {
		unsigned short length;
		void *filter;
	} program = {1, &allow};
	return syscall(SYS_seccomp, 1L, 0L, &program);
}

// A new user namespace has no ids mapped: every id is the overflow id and
// the program is privileged in it: it may set a seccomp filter without
// giving up new privileges first. Its maps are written once and the ids an
// unprivileged program may map are its own.
static void unshare_user_map(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	unsigned long before = namespace_number("user");
	CHECK(before != 0);
	int given_up = raw_prctl(LINUX_PR_GET_NO_NEW_PRIVS, 0, 0) == 1;
	if(!has_admin() && !given_up)
		CHECK_ERROR(allow_every_call(), EACCES);
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(allow_every_call() == 0);
	CHECK((raw_prctl(LINUX_PR_GET_NO_NEW_PRIVS, 0, 0) == 1) == given_up);
	unsigned long after = namespace_number("user");
	CHECK(after != 0 && after != before);
	CHECK(getuid() == LINUX_OVERFLOW_ID && geteuid() == LINUX_OVERFLOW_ID);
	CHECK(getgid() == LINUX_OVERFLOW_ID && getegid() == LINUX_OVERFLOW_ID);
	CHECK(has_admin());
	CHECK(map_holds(0) == 0);
	char line[64];
	// What a map file does not take.
	CHECK_ERROR(write_once("/proc/self/uid_map", "junk\n"), EINVAL);
	CHECK_ERROR(write_once("/proc/self/uid_map", "0 0 0\n"), EINVAL);
	if(uid != 0) {
		// Only the program's own id, and its group's only after setgroups
		// says deny.
		CHECK_ERROR(write_once("/proc/self/uid_map", "0 0 1\n"), EPERM);
		snprintf(line, sizeof(line), "0 %u 1\n", (unsigned)gid);
		CHECK_ERROR(write_once("/proc/self/gid_map", line), EPERM);
	}
	CHECK(map_to_root(uid, gid) == 0);
	CHECK(getuid() == 0 && geteuid() == 0 && getgid() == 0 && getegid() == 0);
	CHECK(map_holds(0) == 1 && map_holds(1) == 0);
	// A map is written once.
	snprintf(line, sizeof(line), "0 %u 1\n", (unsigned)uid);
	CHECK_ERROR(write_once("/proc/self/uid_map", line), EPERM);
	CHECK_ERROR(write_once("/proc/self/gid_map", line), EPERM);
	// Mapped, the program makes another user namespace in this one.
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(namespace_number("user") != after);
}

// unshare(CLONE_NEWUSER): not in a process of several threads, and what
// the new namespace gives and takes.
static void unshare_user(void) {
	if(!namespaces_allowed())
		return;
	in_child(unshare_user_threads);
	in_child(unshare_user_map);
}

// The namespaces unshare makes besides the user's, and the link of
// /proc/self/ns that names each: a new process number space is the
// children's, which Linux's link shows only once one has been made.
static const struct {
	unsigned long flag;
	const char *name, *kind;
} KINDS[] = {
	{CLONE_NEWUTS, "uts", "uts"},
	{CLONE_NEWIPC, "ipc", "ipc"},
	{CLONE_NEWNET, "net", "net"},
	{CLONE_NEWCGROUP, "cgroup", "cgroup"},
	{CLONE_NEWNS, "mnt", "mnt"},
	{CLONE_NEWPID, NULL, NULL},
};

enum { KIND_COUNT = sizeof(KINDS) / sizeof(KINDS[0]) };

// Without a user namespace of its own an unprivileged program may make
// none of the others, and a call that asks for two makes neither.
static void unshare_kinds_refused(void) {
	unsigned long uts = namespace_number("uts"), ipc = namespace_number("ipc");
	for(int i = 0; i < KIND_COUNT; i++)
		CHECK_ERROR(syscall(SYS_unshare, KINDS[i].flag), EPERM);
	CHECK_ERROR(syscall(SYS_unshare, CLONE_NEWUTS | CLONE_NEWIPC), EPERM);
	CHECK(namespace_number("uts") == uts && namespace_number("ipc") == ipc);
	// A flag it does not take is refused before anything is made.
	CHECK_ERROR(syscall(SYS_unshare, CLONE_NEWUSER | CLONE_PARENT), EINVAL);
	CHECK(syscall(SYS_unshare, 0L) == 0);
}

// In a user namespace of its own the program makes each of the others, and
// each one's link names a number it did not have; the user's stays. A new
// process number space has the process it makes next as its process 1.
static void unshare_kinds_each(void) {
	char old_host[65], host[65];
	CHECK(gethostname(old_host, sizeof(old_host)) == 0);
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	unsigned long user = namespace_number("user");
	CHECK(user != 0);
	for(int i = 0; i < KIND_COUNT; i++) {
		if(!KINDS[i].name)
			continue;
		unsigned long before = link_number(KINDS[i].name, KINDS[i].kind);
		CHECK(before != 0);
		CHECK(syscall(SYS_unshare, KINDS[i].flag) == 0);
		unsigned long after = link_number(KINDS[i].name, KINDS[i].kind);
		CHECK(after != 0 && after != before);
	}
	CHECK(namespace_number("user") == user);
	// The new host name space has the name the old one had, and a name
	// set in it is its own.
	CHECK(gethostname(host, sizeof(host)) == 0 && strcmp(host, old_host) == 0);
	CHECK(sethostname("linux-core-ns", 13) == 0);
	CHECK(gethostname(host, sizeof(host)) == 0 && strcmp(host, "linux-core-ns") == 0);
	// The process's own number space stays, and its child's is a new one.
	unsigned long outer = namespace_number("pid");
	CHECK(syscall(SYS_unshare, CLONE_NEWPID) == 0);
	CHECK(namespace_number("pid") == outer);
	fflush(stdout);
	pid_t child = fork();
	if(child == 0)
		_exit(getpid() == 1 && namespace_number("pid") != outer &&
						namespace_number("pid") != 0
				? 0
				: 1);
	CHECK(child > 1);
	if(child > 0)
		CHECK_EXITED(child, 0);
}

// One call makes the user namespace first, so that the others it asks for
// are the new one's to make.
static void unshare_kinds_together(void) {
	unsigned long user = namespace_number("user"), uts = namespace_number("uts");
	unsigned long net = namespace_number("net");
	CHECK(syscall(SYS_unshare, CLONE_NEWNET | CLONE_NEWUTS | CLONE_NEWUSER) == 0);
	CHECK(namespace_number("user") != user);
	CHECK(namespace_number("uts") != uts);
	CHECK(namespace_number("net") != net);
}

// What the second thread of unshare_kinds_threads does: it waits until
// `go`, and leaves its working directory in `path`.
struct directory_seen {
	atomic_int go;
	char path[PATH_MAX];
};

static void *see_directory(void *argument) {
	struct directory_seen *seen = argument;
	while(!atomic_load(&seen->go))
		sleep_ms(1);
	if(syscall(SYS_getcwd, seen->path, sizeof(seen->path)) <= 0)
		seen->path[0] = 0;
	return NULL;
}

// In a process of several threads Linux gives the calling thread alone what
// unshare and setns make its own. Dukovo's processes have one of each, so
// that a call answers EINVAL and never that a thread has its own.
static void unshare_kinds_threads(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(chdir(scratch) == 0);
	static struct directory_seen seen;
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, see_directory, &seen) == 0);
	if(on_dukovo) {
		CHECK_ERROR(syscall(SYS_unshare, CLONE_FS), EINVAL);
		CHECK_ERROR(syscall(SYS_unshare, CLONE_FILES), EINVAL);
		for(int i = 0; i < KIND_COUNT; i++)
			CHECK_ERROR(syscall(SYS_unshare, KINDS[i].flag), EINVAL);
		CHECK(syscall(SYS_unshare, 0L) == 0);
	} else {
		CHECK(syscall(SYS_unshare, CLONE_FS) == 0);
		CHECK(chdir("/") == 0);
	}
	atomic_store(&seen.go, 1);
	CHECK(pthread_join(thread, NULL) == 0);
	CHECK(strcmp(seen.path, scratch) == 0);
}

// A program whose descriptors are all taken makes namespaces and changes
// its root all the same.
static void unshare_kinds_full(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	int next = dup(0);
	CHECK(next > 0 && close(next) == 0);
	struct rlimit full;
	CHECK(getrlimit(RLIMIT_NOFILE, &full) == 0);
	full.rlim_cur = (rlim_t)next;
	CHECK(setrlimit(RLIMIT_NOFILE, &full) == 0);
	CHECK_ERROR(dup(0), EMFILE);
	CHECK(syscall(SYS_unshare, CLONE_NEWUTS | CLONE_NEWNET | CLONE_NEWNS) == 0);
	CHECK(chroot("/") == 0);
	CHECK_ERROR(dup(0), EMFILE);
}

// Network namespaces made one inside the other: Dukovo has at most 32, and
// says ENOSPC for one more. Linux keeps no count of them.
static void unshare_kinds_deep(void) {
	enum { TRIES = 40, DEEPEST = 32 };
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	int made = 0;
	errno = 0;
	while(made < TRIES && syscall(SYS_unshare, CLONE_NEWNET) == 0)
		made++;
	if(on_dukovo)
		CHECK(made > 0 && made <= DEEPEST && errno == ENOSPC);
	else
		CHECK(made == TRIES);
}

// unshare of the other namespaces: EPERM without privilege, a new
// namespace for each in a user namespace of the program's own, and a host
// name the old space does not see change; with a second thread, with no
// descriptor left, and network namespaces one inside the other.
static void unshare_kinds(void) {
	if(!namespaces_allowed())
		return;
	char host[65], now[65];
	CHECK(gethostname(host, sizeof(host)) == 0);
	if(has_admin())
		note("the refusals are not tried as the superuser");
	else
		in_child(unshare_kinds_refused);
	in_child(unshare_kinds_each);
	in_child(unshare_kinds_together);
	if(no_files)
		note("a second thread is not tried without a directory of files");
	else
		in_child(unshare_kinds_threads);
	in_child(unshare_kinds_full);
	in_child(unshare_kinds_deep);
	CHECK(gethostname(now, sizeof(now)) == 0 && strcmp(now, host) == 0);
}

// setns joins a namespace a file names: the net namespace the program was
// in when it kept the file, after it went to another; and those of another
// process, named by a descriptor of it, all or none.
static void setns_back_body(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER | CLONE_NEWNET) == 0);
	unsigned long first = namespace_number("net");
	int saved = open("/proc/self/ns/net", O_RDONLY | O_CLOEXEC);
	CHECK(saved >= 0);
	CHECK(syscall(SYS_unshare, CLONE_NEWNET) == 0);
	unsigned long second = namespace_number("net");
	CHECK(first != 0 && second != 0 && second != first);
	CHECK(syscall(SYS_setns, saved, CLONE_NEWNET) == 0);
	CHECK(namespace_number("net") == first);
	CHECK(syscall(SYS_unshare, CLONE_NEWNET) == 0);
	CHECK(syscall(SYS_setns, saved, 0L) == 0);
	CHECK(namespace_number("net") == first);
	close(saved);
	// Another process that stays in the namespaces this one is in now, the
	// host names' one made by this program's user namespace too: a
	// namespace is joined with privilege over the user namespace that made
	// it.
	CHECK(syscall(SYS_unshare, CLONE_NEWUTS) == 0);
	int hold[2];
	CHECK(pipe(hold) == 0);
	fflush(stdout);
	pid_t keeper = fork();
	if(keeper == 0) {
		char byte;
		close(hold[1]);
		_exit(read(hold[0], &byte, 1) >= 0 ? 0 : 1);
	}
	CHECK(keeper > 0);
	close(hold[0]);
	int pidfd = (int)syscall(SYS_pidfd_open, (long)keeper, 0L);
	CHECK(pidfd >= 0);
	unsigned long uts = namespace_number("uts");
	CHECK(syscall(SYS_unshare, CLONE_NEWUTS | CLONE_NEWNET) == 0);
	unsigned long net = namespace_number("net");
	CHECK(namespace_number("uts") != uts && net != first);
	// The IPC namespace is the machine's, which this program has no
	// privilege over: the call joins none of the namespaces it names.
	CHECK_ERROR(syscall(SYS_setns, pidfd, CLONE_NEWNET | CLONE_NEWIPC), EPERM);
	CHECK(namespace_number("net") == net);
	CHECK(syscall(SYS_setns, pidfd, CLONE_NEWNET | CLONE_NEWUTS) == 0);
	CHECK(namespace_number("uts") == uts && namespace_number("net") == first);
	close(pidfd);
	close(hold[1]);
	if(keeper > 0)
		CHECK_EXITED(keeper, 0);
}

// A program leaves a namespace and goes back to it by a file it kept.
static void setns_back(void) {
	if(!namespaces_allowed())
		return;
	in_child(setns_back_body);
}

// A network socket is made in a net namespace of the program's own, and
// a listening one takes a port of its tables, its loopback down as a new
// namespace's is.
static void net_namespace_sockets_body(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER | CLONE_NEWNET) == 0);
	int datagram = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
	CHECK(datagram >= 0);
	close(datagram);
	int listener = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
	CHECK(listener >= 0);
	struct sockaddr_in any = {.sin_family = AF_INET};
	CHECK(bind(listener, (struct sockaddr *)&any, sizeof(any)) == 0);
	CHECK(listen(listener, 1) == 0);
	struct sockaddr_in bound;
	socklen_t length = sizeof(bound);
	CHECK(getsockname(listener, (struct sockaddr *)&bound, &length) == 0);
	CHECK(bound.sin_port != 0);
	close(listener);
}

static void net_namespace_sockets(void) {
	if(!namespaces_allowed())
		return;
	in_child(net_namespace_sockets_body);
}

// What setns refuses: a file that is no namespace's or no file, a kind
// that is not the file's, flags a process descriptor does not take, the
// user namespace the program is in, and a process number space above the
// one it is in.
static void setns_errors_body(void) {
	char path[PATH_MAX];
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	int net = open("/proc/self/ns/net", O_RDONLY | O_CLOEXEC);
	int user = open("/proc/self/ns/user", O_RDONLY | O_CLOEXEC);
	CHECK(net >= 0 && user >= 0);
	// A kind that is not the file's, and a file that is not a namespace's.
	CHECK_ERROR(syscall(SYS_setns, net, CLONE_NEWUTS), EINVAL);
	CHECK_ERROR(syscall(SYS_setns, -1L, 0L), EBADF);
	int plain = open(in_scratch(path, sizeof(path), "setns-plain"), O_RDWR | O_CREAT | O_TRUNC,
			0600);
	CHECK(plain >= 0);
	CHECK_ERROR(syscall(SYS_setns, plain, 0L), EINVAL);
	CHECK_ERROR(syscall(SYS_setns, plain, CLONE_NEWNET), EINVAL);
	close(plain);
	unlink(path);
	// The user namespace it is in: joining it would gain nothing.
	CHECK_ERROR(syscall(SYS_setns, user, CLONE_NEWUSER), EINVAL);
	CHECK_ERROR(syscall(SYS_setns, user, 0L), EINVAL);
	// A process descriptor takes flags, and some of them.
	int pidfd = (int)syscall(SYS_pidfd_open, (long)getpid(), 0L);
	if(pidfd >= 0) {
		CHECK_ERROR(syscall(SYS_setns, pidfd, 0L), EINVAL);
		CHECK_ERROR(syscall(SYS_setns, pidfd, 1L), EINVAL);
		close(pidfd);
	}
	close(net);
	close(user);
	// A number space above: the namespace the program is a process of was
	// made by the user namespace it is in, so that it may ask to join it.
	CHECK(syscall(SYS_unshare, CLONE_NEWPID) == 0);
	fflush(stdout);
	pid_t first = fork();
	if(first == 0) {
		int above = open("/proc/self/ns/pid", O_RDONLY | O_CLOEXEC);
		if(above < 0 || syscall(SYS_unshare, CLONE_NEWPID) != 0)
			_exit(2);
		pid_t second = fork();
		if(second == 0) {
			errno = 0;
			long joined = syscall(SYS_setns, above, CLONE_NEWPID);
			_exit(joined == -1 && errno == EINVAL ? 0 : 3);
		}
		int status = wait_raw(second);
		_exit(WIFEXITED(status) ? WEXITSTATUS(status) : 4);
	}
	CHECK(first > 0);
	if(first > 0)
		CHECK_EXITED(first, 0);
}

// setns refuses what Linux's does.
static void setns_errors(void) {
	if(!namespaces_allowed())
		return;
	in_child(setns_errors_body);
}

// A child made with CLONE_NEWPID is process 1 of a new number space, which
// the program's own number for it is not.
static void clone_newpid_body(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	unsigned long outer = namespace_number("pid");
	int pipes[2];
	CHECK(pipe(pipes) == 0);
	fflush(stdout);
	long pid = syscall(SYS_clone, (long)(CLONE_NEWPID | SIGCHLD), 0L, 0L, 0L, 0L);
	if(pid == 0) {
		close(pipes[0]);
		int code = 0;
		if(getpid() != 1)
			code |= 1;
		if(namespace_number("pid") == outer || namespace_number("pid") == 0)
			code |= 2;
		// Its number is its own to give capset and the CPU-time clocks,
		// and one that no process here has names no clock.
		struct cap_header header = {LINUX_CAP_VERSION_3, getpid()};
		struct cap_data data[2];
		if(syscall(SYS_capget, &header, data) != 0 || syscall(SYS_capset, &header, data) != 0)
			code |= 8;
		struct timespec used;
		clockid_t none = ~(clockid_t)1234567 * 8 | 2;
		if(syscall(SYS_clock_gettime, (long)(~(clockid_t)getpid() * 8 | 2), &used) != 0 ||
				syscall(SYS_clock_gettime, (long)none, &used) != -1 || errno != EINVAL)
			code |= 16;
		// What it makes is process 2.
		pid_t next = (pid_t)syscall(SYS_clone, (long)SIGCHLD, 0L, 0L, 0L, 0L);
		if(next == 0)
			_exit(getpid() == 2 ? 0 : 1);
		int status = wait_raw(next);
		if(next != 2 || !WIFEXITED(status) || WEXITSTATUS(status) != 0)
			code |= 4;
		char byte = (char)code;
		if(write(pipes[1], &byte, 1) != 1)
			_exit(5);
		_exit(code);
	}
	CHECK(pid > 1);
	close(pipes[1]);
	char byte = 99;
	CHECK(read(pipes[0], &byte, 1) == 1 && byte == 0);
	close(pipes[0]);
	if(pid > 0)
		CHECK_EXITED(pid, 0);
	// This program's own number space is the one it had.
	CHECK(namespace_number("pid") == outer);
	CHECK(getpid() != 1);
}

// clone(CLONE_NEWPID) in a user namespace of the program's own.
static void clone_newpid(void) {
	if(!namespaces_allowed())
		return;
	in_child(clone_newpid_body);
}

// Process 1 of a PID namespace, which leads a session on a terminal of its
// own: the terminal's process group and session are the numbers getpgrp and
// getsid give there, which a shell compares before it prompts, and the group
// a shell puts in the foreground is one of the namespace's. It ends with 0,
// or 1 if a check failed.
static int terminal_numbers_child(void) {
	case_failures = 0;
	const char *devices = on_dukovo ? "/devices" : "/dev";
	char path[64];
	snprintf(path, sizeof(path), "%s/ptmx", devices);
	int master = open(path, O_RDWR | O_NOCTTY | O_CLOEXEC);
	unsigned number = 0;
	int unlock = 0;
	CHECK(ioctl(master, TIOCGPTN, &number) == 0);
	CHECK(ioctl(master, TIOCSPTLCK, &unlock) == 0);
	CHECK(setsid() == 1);
	snprintf(path, sizeof(path), "%s/pts/%u", devices, number);
	int slave = open(path, O_RDWR | O_CLOEXEC);
	CHECK(slave >= 0);
	CHECK(getpgrp() == 1 && tcgetpgrp(slave) == 1);
	CHECK(tcgetsid(slave) == 1);
	// The other side is told of any terminal it holds.
	CHECK(tcgetpgrp(master) == 1);

	int hold[2];
	CHECK(pipe(hold) == 0);
	fflush(stdout);
	pid_t job = fork();
	if(job == 0) {
		char byte;
		close(hold[1]);
		_exit(read(hold[0], &byte, 1) == 0 ? 0 : 1);
	}
	close(hold[0]);
	CHECK(job == 2);
	CHECK(setpgid(job, job) == 0);
	CHECK(tcsetpgrp(slave, job) == 0);
	CHECK(tcgetpgrp(slave) == job);
	// From the background now, which SIGTTOU would stop.
	signal(SIGTTOU, SIG_IGN);
	CHECK(tcsetpgrp(slave, 1) == 0);
	CHECK(tcgetpgrp(slave) == 1);
	pid_t none = 4000000, negative = -2;
	CHECK_ERROR(ioctl(slave, TIOCSPGRP, &none), ESRCH);
	CHECK_ERROR(ioctl(slave, TIOCSPGRP, &negative), EINVAL);
	close(hold[1]);
	CHECK_EXITED(job, 0);
	fflush(stdout);
	return case_failures ? 1 : 0;
}

static void terminal_numbers_body(void) {
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	fflush(stdout);
	long child = syscall(SYS_clone, (long)(CLONE_NEWPID | SIGCHLD), 0L, 0L, 0L, 0L);
	if(child == 0)
		_exit(terminal_numbers_child());
	CHECK(child > 1);
	if(child > 0)
		CHECK_EXITED((pid_t)child, 0);
}

// A terminal's process numbers, in a PID namespace.
static void terminal_numbers(void) {
	if(!namespaces_allowed())
		return;
	if(access(on_dukovo ? "/devices/ptmx" : "/dev/ptmx", R_OK | W_OK) != 0) {
		skip("no pseudo-terminals");
		return;
	}
	in_child(terminal_numbers_body);
}

// What a child that is process 1 of a PID namespace of its own does at the
// socket `addr`, root of this program's user namespace still: it connects,
// reads the listening process outside its PID namespace as process 0 and
// as root, and gives up its capabilities. Then, once the byte on `go` says
// the other end passes credentials, it sends credentials that name a user
// or group the namespace does not map (EINVAL, which Linux checks first),
// another process (EPERM, for a process without CAP_SYS_ADMIN), and then
// its own, followed by a byte with none. It ends with 0, or 1 if a check
// failed.
static int peer_numbers_child(const struct sockaddr_un *addr, int go) {
	case_failures = 0;
	int fd = connected_to(addr);
	if(fd < 0)
		return 1;
	struct ucred cred;
	socklen_t size = sizeof(cred);
	CHECK(getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0);
	CHECK(size == sizeof(cred) && ucred_is(&cred, 0, 0, 0));
	struct cap_header header = {LINUX_CAP_VERSION_3, 0};
	struct cap_data none[2] = {{0, 0, 0}, {0, 0, 0}};
	CHECK(syscall(SYS_capset, &header, none) == 0);
	char byte = 0;
	CHECK(read(go, &byte, 1) == 1);
	CHECK_ERROR(send_credentials(fd, 'x', 1, 1, 0), EINVAL);
	CHECK_ERROR(send_credentials(fd, 'x', 1, 0, 1), EINVAL);
	CHECK_ERROR(send_credentials(fd, 'x', 2, 1, 0), EINVAL);
	CHECK_ERROR(send_credentials(fd, 'x', 2, 0, 0), EPERM);
	CHECK(send_credentials(fd, 'c', getpid(), getuid(), getgid()) == 1);
	CHECK(send(fd, "p", 1, 0) == 1);
	close(fd);
	fflush(stdout);
	return case_failures ? 1 : 0;
}

// A Unix socket's peer as a program in a user namespace of its own reads
// it, which Linux gives in the reader's namespaces (SO_PEERCRED and
// SCM_CREDENTIALS): a child that is process 1 of a PID namespace of its own
// reads this process, outside that namespace, as process 0, and this
// process reads the child by the number it has for it; each reads the
// other as root of the user namespace, which both are; and a message's
// credentials are checked in the child's namespace.
static void peer_numbers_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	struct sockaddr_un addr;
	int listener = listen_at("peer-numbers.sock", &addr);
	if(listener < 0)
		return;
	int go[2];
	CHECK(pipe(go) == 0);
	fflush(stdout);
	long child = syscall(SYS_clone, (long)(CLONE_NEWPID | SIGCHLD), 0L, 0L, 0L, 0L);
	if(child == 0) {
		close(go[1]);
		_exit(peer_numbers_child(&addr, go[0]));
	}
	CHECK(child > 1);
	close(go[0]);
	int conn = child > 1 ? accept_soon(listener) : -1;
	if(conn < 0) {
		close(go[1]);
		close(listener);
		if(child > 0)
			wait_raw((pid_t)child);
		return;
	}
	struct ucred cred;
	socklen_t size = sizeof(cred);
	CHECK(getsockopt(conn, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0);
	CHECK(size == sizeof(cred) && ucred_is(&cred, (pid_t)child, 0, 0));
	int on = 1;
	CHECK(setsockopt(conn, SOL_SOCKET, SO_PASSCRED, &on, sizeof(on)) == 0);
	CHECK(write(go[1], "g", 1) == 1);
	char byte = 0;
	CHECK(receive_credentials(conn, &byte, &cred) && byte == 'c');
	CHECK(ucred_is(&cred, (pid_t)child, 0, 0));
	CHECK(receive_credentials(conn, &byte, &cred) && byte == 'p');
	CHECK(ucred_is(&cred, (pid_t)child, 0, 0));
	close(go[1]);
	close(conn);
	close(listener);
	unlink(addr.sun_path);
	CHECK_EXITED((pid_t)child, 0);
}

// A Unix socket's peer in a user and PID namespace of the program's own.
// The namespace maps the program's own id alone, as an unprivileged
// program's does, so a peer of another user is the `credentials` case's,
// in a container.
static void peer_numbers(void) {
	if(!namespaces_allowed())
		return;
	in_child(peer_numbers_body);
}

// The paths the mount rules use, made before the program leaves its
// namespaces: `source` with a file in it, an empty `target`, and `tree`
// with a place `tree/mounted` to mount on.
static char mount_source[512], mount_target[512], mount_tree[512];
static char mount_inner[640], mount_file[640], mount_through[640];

// Whether the file made in `source` is there through `directory`.
static int shows_file(const char *directory) {
	char path[1024];
	snprintf(path, sizeof(path), "%s/file", directory);
	return access(path, F_OK) == 0;
}

// What a mount namespace of the program's own allows: a bind of a
// directory to another, undone by umount2, then the rules a copy of the
// namespace made by another user namespace adds: what was mounted before
// is locked there, a plain bind of a directory with a locked mount in it
// is EINVAL, and the recursive bind has the lock still on the copy.
static void mount_rules_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	CHECK(syscall(SYS_unshare, CLONE_NEWNS) == 0);
	// A bind shows the directory at the target, and a lookup of a path
	// that is not there fails.
	CHECK(syscall(SYS_mount, mount_source, mount_target, NULL, LINUX_MS_BIND, NULL) == 0);
	CHECK(shows_file(mount_target));
	CHECK(syscall(SYS_umount2, mount_target, 0L) == 0);
	CHECK(!shows_file(mount_target));
	CHECK_ERROR(syscall(SYS_umount2, mount_target, 0L), EINVAL);
	char missing[640];
	snprintf(missing, sizeof(missing), "%s/missing", mount_target);
	CHECK_ERROR(syscall(SYS_mount, mount_source, missing, NULL, LINUX_MS_BIND, NULL), ENOENT);
	CHECK_ERROR(syscall(SYS_mount, missing, mount_target, NULL, LINUX_MS_BIND, NULL), ENOENT);
	CHECK(syscall(SYS_mount, mount_source, mount_target, NULL, LINUX_MS_BIND | LINUX_MS_REC,
				  NULL) == 0);
	CHECK(shows_file(mount_target));
	CHECK(syscall(SYS_umount2, mount_target, LINUX_MNT_DETACH) == 0);
	CHECK(!shows_file(mount_target));
	// A mount a program of this namespace made, which the namespace made
	// next by another user namespace holds locked.
	CHECK(syscall(SYS_mount, mount_source, mount_inner, NULL, LINUX_MS_BIND, NULL) == 0);
	CHECK(shows_file(mount_inner));
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER | CLONE_NEWNS) == 0);
	CHECK(shows_file(mount_inner));
	CHECK_ERROR(syscall(SYS_umount2, mount_inner, 0L), EINVAL);
	CHECK_ERROR(syscall(SYS_mount, mount_tree, mount_target, NULL, LINUX_MS_BIND, NULL), EINVAL);
	CHECK(!shows_file(mount_target));
	CHECK(syscall(SYS_mount, mount_tree, mount_target, NULL, LINUX_MS_BIND | LINUX_MS_REC,
				  NULL) == 0);
	snprintf(mount_through, sizeof(mount_through), "%s/mounted", mount_target);
	CHECK(shows_file(mount_through));
	// The copy keeps the lock on what lay beneath, and the tree's top may
	// go only with what is on it.
	CHECK_ERROR(syscall(SYS_umount2, mount_through, 0L), EINVAL);
	CHECK_ERROR(syscall(SYS_umount2, mount_target, 0L), EBUSY);
	CHECK(syscall(SYS_umount2, mount_target, LINUX_MNT_DETACH) == 0);
	CHECK(!shows_file(mount_through));
	CHECK(shows_file(mount_inner));
}

// mount's bind and recursive bind, and umount2, in a mount namespace made
// by a user namespace of the program's own.
static void mount_rules(void) {
	if(no_files) {
		skip("no directory of files");
		return;
	}
	if(!namespaces_allowed())
		return;
	make_directory(mount_source, sizeof(mount_source), "mount-source");
	snprintf(mount_file, sizeof(mount_file), "%s/file", mount_source);
	make_file(mount_file, 1, 'm', 0644);
	make_directory(mount_target, sizeof(mount_target), "mount-target");
	make_directory(mount_tree, sizeof(mount_tree), "mount-tree");
	snprintf(mount_inner, sizeof(mount_inner), "%s/mounted", mount_tree);
	CHECK(mkdir(mount_inner, 0755) == 0);
	in_child(mount_rules_body);
	// None of it reached the namespace the program is in.
	CHECK(!shows_file(mount_target));
	CHECK(!shows_file(mount_inner));
	unlink(mount_file);
	rmdir(mount_inner);
	rmdir(mount_tree);
	rmdir(mount_target);
	rmdir(mount_source);
}

// The line of the map file `path` (one line), as its three numbers; 0, or -1
// if it cannot be read or is not one.
static int read_map_line(const char *path, unsigned long line[3]) {
	FILE *map = fopen(path, "r");
	if(!map)
		return -1;
	int got = fscanf(map, "%lu %lu %lu", &line[0], &line[1], &line[2]);
	fclose(map);
	return got == 3 ? 0 : -1;
}

// A user namespace made inside another maps through it: the outside ids of
// its lines are the other's, a map file shows them as the reader's
// namespace numbers them, and the namespace's owner is the id it has there.
// Opening the other's `setgroups` to write needs privilege over it, and a
// namespace made in one that maps no id for its maker is refused.
static void unshare_nested_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	char path[PATH_MAX], other[96];
	unsigned long line[3];
	in_scratch(path, sizeof(path), "nested-file");
	make_file(path, 1, 'n', 0644);
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	// A process that stays in the first namespace while this one makes the
	// second.
	int hold[2];
	CHECK(pipe(hold) == 0);
	fflush(stdout);
	pid_t keeper = fork();
	if(keeper == 0) {
		char byte;
		close(hold[1]);
		_exit(read(hold[0], &byte, 1) >= 0 ? 0 : 1);
	}
	CHECK(keeper > 0);
	close(hold[0]);
	// The second maps its root to the first's, which is the program's own
	// id there.
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(0, 0) == 0);
	CHECK(getuid() == 0 && getgid() == 0);
	// Its own map shows the lines as written, in its parent's ids.
	CHECK(read_map_line("/proc/self/uid_map", line) == 0);
	CHECK(line[0] == 0 && line[1] == 0 && line[2] == 1);
	// The first one's, read from inside this one, shows the id this one
	// gives the person it maps: the machine's id is not what shows.
	snprintf(other, sizeof(other), "/proc/%d/uid_map", (int)keeper);
	CHECK(read_map_line(other, line) == 0);
	CHECK(line[0] == 0 && line[1] == 0 && line[2] == 1);
	// The owner of this namespace is who made it: root in it, however the
	// person is numbered outside.
	int user = open("/proc/self/ns/user", O_RDONLY | O_CLOEXEC);
	CHECK(user >= 0);
	unsigned int owner = LINUX_OVERFLOW_ID;
	CHECK(ioctl(user, LINUX_NS_GET_OWNER_UID, &owner) == 0 && owner == 0);
	close(user);
	// The program's own file is root's here, whoever it is outside.
	struct stat st;
	CHECK(stat(path, &st) == 0 && st.st_uid == 0 && st.st_gid == 0);
	// Writing the first one's setgroups needs privilege over it, which this
	// namespace's program does not have, though it has over its own.
	snprintf(other, sizeof(other), "/proc/%d/setgroups", (int)keeper);
	CHECK_ERROR(open(other, O_WRONLY), EACCES);
	int own = open("/proc/self/setgroups", O_WRONLY);
	CHECK(own >= 0);
	if(own >= 0)
		close(own);
	// A third is made with the second mapped, and none can be made in it
	// before its own map is written: no id of its maker is mapped there.
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK_ERROR(syscall(SYS_unshare, CLONE_NEWUSER), EPERM);
	close(hold[1]);
	if(keeper > 0)
		CHECK_EXITED(keeper, 0);
	unlink(path);
}

// unshare(CLONE_NEWUSER) in a namespace of the program's own.
static void unshare_nested(void) {
	if(no_files) {
		skip("no directory of files");
		return;
	}
	if(!namespaces_allowed())
		return;
	in_child(unshare_nested_body);
}

// The paths the root cases use: a directory with a file `marker` in it, or
// a place for a memory filesystem that will have one.
static char root_dir[512], root_marker[640];

// What `pivot_root(".", ".")` is for, as runc and crun call it: with the
// working directory in the new root, the old root lies on top of it, and
// `umount2(".", MNT_DETACH)` lets go of it; then `/` is the new root and
// the working directory in it.
static void pivot_root_dot_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER | CLONE_NEWNS) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	CHECK(syscall(SYS_mount, NULL, "/", NULL, LINUX_MS_REC | LINUX_MS_PRIVATE, NULL) == 0);
	CHECK(syscall(SYS_mount, "tmpfs", root_dir, "tmpfs", 0UL, NULL) == 0);
	snprintf(root_marker, sizeof(root_marker), "%s/marker", root_dir);
	make_file(root_marker, 1, 'r', 0644);
	CHECK(chdir(root_dir) == 0);
	CHECK(syscall(SYS_pivot_root, ".", ".") == 0);
	// The working directory is the new root, and nothing has `/marker` yet
	// by the old root's names.
	char cwd[PATH_MAX];
	CHECK(getcwd(cwd, sizeof(cwd)) != NULL && strcmp(cwd, "/") == 0);
	CHECK(access("/marker", F_OK) == 0);
	// The old root goes with MNT_DETACH, which Dukovo asks for, as it has
	// no count of what else is using it.
	if(on_dukovo)
		CHECK_ERROR(syscall(SYS_umount2, ".", 0L), EBUSY);
	CHECK(syscall(SYS_umount2, ".", LINUX_MNT_DETACH) == 0);
	CHECK(chdir("/") == 0);
	CHECK(access("/marker", F_OK) == 0);
	CHECK(getcwd(cwd, sizeof(cwd)) != NULL && strcmp(cwd, "/") == 0);
	// Nothing of the old root is stacked now, and the root is no mount
	// Dukovo takes away.
	if(on_dukovo)
		CHECK_ERROR(syscall(SYS_umount2, "/", LINUX_MNT_DETACH), EINVAL);
}

// pivot_root(".", ".") in a mount namespace of the program's own.
static void pivot_root_dot(void) {
	if(no_files) {
		skip("no directory of files");
		return;
	}
	if(!namespaces_allowed())
		return;
	make_directory(root_dir, sizeof(root_dir), "pivot-root");
	in_child(pivot_root_dot_body);
	// The memory filesystem was the child's.
	CHECK(rmdir(root_dir) == 0);
}

// chroot to the working directory, which a program that has gone into a
// directory does: it is `/` then, with its marker, and the working
// directory in it. The mount namespace a chrooted program makes keeps it
// there.
static void chroot_dot_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	char cwd[PATH_MAX];
	CHECK(chdir(root_dir) == 0);
	CHECK(syscall(SYS_chroot, ".") == 0);
	CHECK(access("/marker", F_OK) == 0);
	CHECK(getcwd(cwd, sizeof(cwd)) != NULL && strcmp(cwd, "/") == 0);
	// A mount namespace made in the chroot is a copy of the whole one with
	// the program at the same place in it; a user namespace is refused.
	CHECK_ERROR(syscall(SYS_unshare, CLONE_NEWUSER), EPERM);
	CHECK(syscall(SYS_unshare, CLONE_NEWNS) == 0);
	CHECK(access("/marker", F_OK) == 0);
	CHECK(getcwd(cwd, sizeof(cwd)) != NULL && strcmp(cwd, "/") == 0);
}

// chroot(".") in a user namespace of the program's own.
static void chroot_dot(void) {
	if(no_files) {
		skip("no directory of files");
		return;
	}
	if(!namespaces_allowed())
		return;
	make_directory(root_dir, sizeof(root_dir), "chroot-root");
	snprintf(root_marker, sizeof(root_marker), "%s/marker", root_dir);
	make_file(root_marker, 1, 'c', 0644);
	in_child(chroot_dot_body);
	// The program's own root is as it was.
	CHECK(access(root_marker, F_OK) == 0);
	unlink(root_marker);
	rmdir(root_dir);
}

// A bind mount through a symbolic link goes where the link leads: `link`
// to `real`, and a bind onto `link/sub` is seen at `real/sub`, as the
// lookup of Linux finds it, and goes by either name.
static void bind_through_link_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	char through[640], real[640];
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	CHECK(syscall(SYS_unshare, CLONE_NEWNS) == 0);
	snprintf(through, sizeof(through), "%s/link/sub", scratch);
	snprintf(real, sizeof(real), "%s/real/sub", scratch);
	CHECK(!shows_file(real));
	CHECK(syscall(SYS_mount, mount_source, through, NULL, LINUX_MS_BIND, NULL) == 0);
	CHECK(shows_file(real));
	CHECK(shows_file(through));
	CHECK(syscall(SYS_umount2, through, 0L) == 0);
	CHECK(!shows_file(real));
	// Where the link itself is, and not followed, there is no mount.
	char link[640];
	snprintf(link, sizeof(link), "%s/link", scratch);
	CHECK_ERROR(syscall(SYS_umount2, link, LINUX_UMOUNT_NOFOLLOW), EINVAL);
}

// mount through a symbolic link.
static void bind_through_link(void) {
	if(no_files) {
		skip("no directory of files");
		return;
	}
	if(!namespaces_allowed())
		return;
	char path[512];
	make_directory(mount_source, sizeof(mount_source), "link-source");
	snprintf(mount_file, sizeof(mount_file), "%s/file", mount_source);
	make_file(mount_file, 1, 'l', 0644);
	make_directory(path, sizeof(path), "real");
	snprintf(mount_inner, sizeof(mount_inner), "%s/sub", path);
	CHECK(mkdir(mount_inner, 0755) == 0);
	snprintf(mount_through, sizeof(mount_through), "%s/link", scratch);
	CHECK(symlink("real", mount_through) == 0);
	in_child(bind_through_link_body);
	unlink(mount_through);
	rmdir(mount_inner);
	rmdir(path);
	unlink(mount_file);
	rmdir(mount_source);
}

// A namespace is owned by the user namespace that made it, whatever the
// program is in later: made in the first of two, the second's programs
// have no privilege over it, though they are in a child of the one that
// made it and a namespace of their own is theirs to join.
static void setns_owner_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER | CLONE_NEWNET) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	unsigned long first = namespace_number("net");
	// The second user namespace, with the first's network namespace still
	// the program's.
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(0, 0) == 0);
	CHECK(namespace_number("net") == first);
	pid_t parent = getpid();
	fflush(stdout);
	pid_t child = fork();
	if(child == 0) {
		char path[64];
		snprintf(path, sizeof(path), "/proc/%d/ns/net", (int)parent);
		int fd = open(path, O_RDONLY | O_CLOEXEC);
		if(fd < 0)
			_exit(2);
		if(syscall(SYS_unshare, CLONE_NEWNET) != 0)
			_exit(3);
		unsigned long own = namespace_number("net");
		errno = 0;
		long joined = syscall(SYS_setns, fd, CLONE_NEWNET);
		if(joined != -1 || errno != EPERM)
			_exit(4);
		_exit(namespace_number("net") == own && own != first ? 0 : 5);
	}
	CHECK(child > 0);
	if(child > 0)
		CHECK_EXITED(child, 0);
}

// setns refuses a namespace a program is not privileged over, by the user
// namespace that was the owner's when it was made.
static void setns_owner(void) {
	if(!namespaces_allowed())
		return;
	in_child(setns_owner_body);
}

// A file a program made, in a user namespace below the one it made first:
// it opens for its owner, who is inside id 0 there whoever the owner is
// outside; stat shows that id; chown takes it, or any other id the map
// holds, and is EINVAL for an id it does not, as 5 is here (ADR 0639). On
// Dukovo it holds in a container, through the directory capability that
// was given the container's map, and outside one, for the real ids of the
// files.
static void nested_owner_body(void) {
	uid_t uid = geteuid();
	gid_t gid = getegid();
	char path[PATH_MAX];
	in_scratch(path, sizeof(path), "owned-file");
	make_file(path, 1, 'o', 0600);
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(uid, gid) == 0);
	CHECK(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
	CHECK(map_to_root(0, 0) == 0);
	CHECK(getuid() == 0 && getgid() == 0);
	int fd = open(path, O_RDWR);
	CHECK(fd >= 0);
	if(fd >= 0) {
		struct stat st;
		CHECK(fstat(fd, &st) == 0 && st.st_uid == 0 && st.st_gid == 0);
		CHECK(fchown(fd, 0, 0) == 0);
		CHECK_ERROR(fchown(fd, 5, 5), EINVAL);
		CHECK_ERROR(fchown(fd, 5, (gid_t)-1), EINVAL);
		CHECK_ERROR(fchown(fd, (uid_t)-1, 5), EINVAL);
		CHECK(fstat(fd, &st) == 0 && st.st_uid == 0 && st.st_gid == 0);
		close(fd);
	}
	unlink(path);
}

static void nested_owner(void) {
	if(no_files) {
		skip("no directory of files");
		return;
	}
	if(!namespaces_allowed())
		return;
	in_child(nested_owner_body);
}

// A `struct ifreq` that names interface `name` and holds nothing else.
static void ifreq_named(struct ifreq *request, const char *name) {
	memset(request, 0, sizeof(*request));
	snprintf(request->ifr_name, sizeof(request->ifr_name), "%s", name);
}

// What a program that is run by its name gets of the interface requests: it
// has no linuxd to forward them to, so each is ENOTTY, as it is of any
// descriptor that takes no such request.
static void interfaces_without_linuxd(int udp) {
	struct ifreq request;
	ifreq_named(&request, "lo");
	CHECK_ERROR(ioctl(udp, SIOCGIFINDEX, &request), ENOTTY);
	CHECK_ERROR(ioctl(udp, SIOCGIFFLAGS, &request), ENOTTY);
	CHECK_ERROR(ioctl(udp, SIOCSIFFLAGS, &request), ENOTTY);
	CHECK_ERROR(ioctl(udp, SIOCGIFTXQLEN, &request), ENOTTY);
	request.ifr_ifindex = 1;
	CHECK_ERROR(ioctl(udp, SIOCGIFNAME, &request), ENOTTY);
	errno = 0;
	CHECK(if_nametoindex("lo") == 0 && errno == ENOTTY);
	char name[IF_NAMESIZE];
	errno = 0;
	CHECK(if_indextoname(1, name) == NULL && errno == ENOTTY);
}

// What Linux answers, and what a program run through `linux run`, which has
// a linuxd, gets: the loopback is interface 1, found by its name and named
// again by its number; its flags are up and loopback; a name or a number that
// no interface has is ENODEV (ENXIO from if_indextoname); a request to set the
// flags needs CAP_NET_ADMIN before it looks for the interface, which is not
// tried as the superuser; and a descriptor that is no socket takes none of
// the requests.
static void interfaces_answered(int udp) {
	struct ifreq request;
	ifreq_named(&request, "lo");
	CHECK(ioctl(udp, SIOCGIFINDEX, &request) == 0 && request.ifr_ifindex == 1);
	CHECK(if_nametoindex("lo") == 1);
	char name[IF_NAMESIZE];
	CHECK(if_indextoname(1, name) == name && !strcmp(name, "lo"));
	errno = 0;
	CHECK(if_nametoindex("nonexistent") == 0 && errno == ENODEV);
	errno = 0;
	CHECK(if_indextoname(1000000, name) == NULL && errno == ENXIO);

	ifreq_named(&request, "lo");
	CHECK(ioctl(udp, SIOCGIFFLAGS, &request) == 0);
	CHECK((request.ifr_flags & IFF_UP) && (request.ifr_flags & IFF_LOOPBACK));
	short flags = request.ifr_flags;
	ifreq_named(&request, "lo");
	CHECK(ioctl(udp, SIOCGIFTXQLEN, &request) == 0 && request.ifr_qlen >= 0);
	ifreq_named(&request, "nonexistent");
	CHECK_ERROR(ioctl(udp, SIOCGIFFLAGS, &request), ENODEV);
	CHECK_ERROR(ioctl(udp, SIOCGIFINDEX, &request), ENODEV);
	CHECK_ERROR(ioctl(udp, SIOCGIFTXQLEN, &request), ENODEV);
	request.ifr_ifindex = 1000000;
	CHECK_ERROR(ioctl(udp, SIOCGIFNAME, &request), ENODEV);

	if(geteuid() == 0) {
		note("SIOCSIFFLAGS is not tried as the superuser");
	} else {
		ifreq_named(&request, "lo");
		request.ifr_flags = flags;
		CHECK_ERROR(ioctl(udp, SIOCSIFFLAGS, &request), EPERM);
		ifreq_named(&request, "nonexistent");
		CHECK_ERROR(ioctl(udp, SIOCSIFFLAGS, &request), EPERM);
	}

	int pipes[2];
	CHECK(pipe(pipes) == 0);
	ifreq_named(&request, "lo");
	CHECK_ERROR(ioctl(pipes[0], SIOCGIFFLAGS, &request), ENOTTY);
	close(pipes[0]);
	close(pipes[1]);
}

// Whether the program has a linuxd to answer what the kernel does not:
// Linux always does, and on Dukovo a program that `linux run` started, which
// gets a netlink route socket from it; one run by its name gets
// EAFNOSUPPORT.
static int has_linuxd(void) {
	if(!on_dukovo)
		return 1;
	int netlink = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, 0);
	if(netlink < 0) {
		CHECK(errno == EAFNOSUPPORT);
		return 0;
	}
	close(netlink);
	return 1;
}

// The interface requests of ioctl, which a program makes where it does not
// ask netlink: musl's if_nametoindex and if_indextoname, busybox's `ip` and
// `ifconfig`. On Dukovo they are linuxd's to answer (ADR 0638), which a
// program run by its name does not have.
static void interfaces(void) {
	int udp = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
	CHECK(udp >= 0);
	if(udp < 0)
		return;
	if(has_linuxd())
		interfaces_answered(udp);
	else
		interfaces_without_linuxd(udp);
	close(udp);
}

struct test_case {
	const char *name;
	void (*run)(void);
};

static const struct test_case CASES[] = {
	{"threads", threads},
	{"gettid", gettid_case},
	{"fork", fork_raw},
	{"vfork", vfork_case},
	{"execve_cwd", execve_cwd},
	{"exec_native", exec_native},
	{"native_cwd", native_cwd},
	{"started_in", started_in_case},
	{"arch_prctl", arch_prctl_case},
	{"brk", brk_case},
	{"madvise_dontneed", madvise_dontneed},
	{"mremap", mremap_case},
	{"uname", uname_case},
	{"getcwd", getcwd_case},
	{"getdents64", getdents64_case},
	{"changes_by_descriptor", changes_by_descriptor},
	{"statx", statx_case},
	{"signals", signals},
	{"futex_bitset", futex_bitset},
	{"futex_sets", futex_sets},
	{"futex_requeue", futex_requeue},
	{"futex_wake_op", futex_wake_op},
	{"robust_list", robust_list},
	{"refused", refused},
	{"ids", ids},
	{"fd_lowest", fd_lowest},
	{"opens_at_once", opens_at_once},
	{"umask", umask_case},
	{"terminal", terminal},
	{"terminal_speeds", terminal_speeds},
	{"poll_many", poll_many},
	{"select_large", select_large},
	{"writev_pipe", writev_pipe},
	{"owner", owner},
	{"fionread_file", fionread_file},
	{"sendfile", sendfile_case},
	{"fallocate", fallocate_case},
	{"getcpu", getcpu_case},
	{"vdso", vdso_case},
	{"vectored_flags", vectored_flags},
	{"wait_time_left", wait_time_left},
	{"sigtimedwait_eintr", sigtimedwait_eintr},
	{"sleep_across_stop", sleep_across_stop},
	{"posix_timers", posix_timers},
	{"prctl", prctl_case},
	{"orphans", orphans},
	{"capabilities", capabilities},
	{"close_range_unshare", close_range_unshare},
	{"statfs", statfs_case},
	{"epoll_short_array", epoll_short_array},
	{"numbers", numbers},
	{"seqpacket", seqpacket},
	{"sysv", sysv},
	{"ns_links", ns_links},
	{"unshare_user", unshare_user},
	{"unshare_kinds", unshare_kinds},
	{"setns_back", setns_back},
	{"net_namespace_sockets", net_namespace_sockets},
	{"setns_errors", setns_errors},
	{"clone_newpid", clone_newpid},
	{"terminal_numbers", terminal_numbers},
	{"fd_set_aside", fd_set_aside},
	{"peer_numbers", peer_numbers},
	{"mount_rules", mount_rules},
	{"unshare_nested", unshare_nested},
	{"pivot_root_dot", pivot_root_dot},
	{"chroot_dot", chroot_dot},
	{"bind_through_link", bind_through_link},
	{"setns_owner", setns_owner},
	{"nested_owner", nested_owner},
	{"interfaces", interfaces},
};

enum { CASE_COUNT = sizeof(CASES) / sizeof(CASES[0]) };

// The cases that run only when named, as they need what a boot of the
// system alone does not give: a container's user namespace, which the
// tests of containers run them in.
static const struct test_case NAMED_ONLY[] = {
	{"credentials", credentials},
	{"users", users},
	{"uts", uts},
	{"exec_filter", exec_filter},
	{"memory_full", memory_full},
};

enum { NAMED_COUNT = sizeof(NAMED_ONLY) / sizeof(NAMED_ONLY[0]) };

// Ends the program when a case takes longer than CASE_LIMIT_SECONDS. Every
// signal is blocked in this thread, so that none of them is ever its to
// take.
static void *watchdog(void *argument) {
	(void)argument;
	for(;;) {
		sleep_ms(250);
		long long started = atomic_load(&case_started);
		if(started && now_ns(CLOCK_MONOTONIC) - started > CASE_LIMIT_SECONDS * 1000000000LL) {
			printf("linux-core: %s: FAILED: it took more than %d seconds\n", case_name,
					CASE_LIMIT_SECONDS);
			fflush(stdout);
			_exit(3);
		}
	}
	return NULL;
}

// Starts the watchdog thread, with every signal blocked in it.
static void start_watchdog(void) {
	sigset_t all, before;
	sigfillset(&all);
	pthread_sigmask(SIG_BLOCK, &all, &before);
	pthread_t thread;
	int made = pthread_create(&thread, NULL, watchdog, NULL);
	pthread_sigmask(SIG_SETMASK, &before, NULL);
	if(made != 0)
		printf("linux-core: no watchdog: pthread_create failed with %d\n", made);
	else
		pthread_detach(thread);
}

// Removes one entry of this run's directory, deepest first.
static int remove_entry(const char *path, const struct stat *st, int type, struct FTW *where) {
	(void)st;
	(void)type;
	(void)where;
	return remove(path);
}

// Runs case `test` and says how it went; returns whether it passed.
static int run_case(const struct test_case *test) {
	case_name = test->name;
	case_failures = 0;
	case_skipped = 0;
	atomic_store(&case_started, now_ns(CLOCK_MONOTONIC));
	test->run();
	atomic_store(&case_started, 0);
	if(case_failures) {
		printf("linux-core: %s FAILED\n", test->name);
		fflush(stdout);
		return 0;
	}
	if(!case_skipped)
		printf("linux-core: %s ok\n", test->name);
	fflush(stdout);
	return 1;
}

// Finds this program's path from `argv0`, which names it as the shell that
// ran it did: a path, absolute or from the working directory.
static int find_self(const char *argv0) {
	if(argv0[0] == '/')
		snprintf(self_path, sizeof(self_path), "%s", argv0);
	else if(strchr(argv0, '/'))
		snprintf(self_path, sizeof(self_path), "%s/%s", start_dir, argv0);
	else
		return -1;
	return 0;
}

// Runs the cases the arguments name, or all of them, and ends with how many
// passed, skipped or failed.
int main(int argc, char **argv) {
	if(argc == 3 && !strcmp(argv[1], "--exit"))
		_exit(atoi(argv[2]));
	if(argc >= 2 && !strncmp(argv[1], "--runs-as=", 10))
		return runs_as(argv[1] + 10);
	if(argc == 2 && !strcmp(argv[1], "--unread"))
		return unread();
	if(argc == 2 && !strcmp(argv[1], "--cwd")) {
		char directory[PATH_MAX];
		if(!getcwd(directory, sizeof(directory)))
			return 1;
		printf("%s\n", directory);
		return 0;
	}
	setvbuf(stdout, NULL, _IOLBF, 0);
	if(!getcwd(start_dir, sizeof(start_dir))) {
		printf("linux-core: cannot find the working directory: %s\n", strerror(errno));
		return 2;
	}
	if(find_self(argv[0]) != 0) {
		printf("linux-core: run it by its path, which the cases run again\n");
		return 2;
	}
	int selected[CASE_COUNT] = {0};
	int named[NAMED_COUNT] = {0};
	int some_selected = 0;
	for(int i = 1; i < argc; i++) {
		if(i + 1 < argc && !strcmp(argv[i], "--native")) {
			native_program = argv[++i];
		} else if(i + 1 < argc && !strcmp(argv[i], "--native-pwd")) {
			native_pwd_program = argv[++i];
		} else if(i + 1 < argc && !strcmp(argv[i], "--started-in")) {
			started_in = argv[++i];
		} else if(!strcmp(argv[i], "--no-files")) {
			no_files = 1;
		} else {
			int found = 0;
			for(int j = 0; j < CASE_COUNT; j++)
				if(!strcmp(argv[i], CASES[j].name))
					selected[j] = found = some_selected = 1;
			for(int j = 0; j < NAMED_COUNT; j++)
				if(!strcmp(argv[i], NAMED_ONLY[j].name))
					named[j] = found = some_selected = 1;
			if(!found) {
				printf("linux-core: there is no case named %s\n", argv[i]);
				return 2;
			}
		}
	}
	struct utsname name;
	if(uname(&name) == 0)
		on_dukovo = strstr(name.release, "dukovo") || strstr(name.version, "Dukovo");
	const char *base = getenv("TMPDIR");
	if(!base || !*base)
		base = "/tmp";
	if(strlen(base) + sizeof("/linux-core-XXXXXX") > sizeof(scratch)) {
		printf("linux-core: %s is too long a name for the directory of the files\n", base);
		return 2;
	}
	snprintf(scratch, sizeof(scratch), "%s/linux-core-XXXXXX", base);
	if(!no_files && !mkdtemp(scratch)) {
		printf("linux-core: cannot make a directory in %s: %s\n", base, strerror(errno));
		return 2;
	}
	printf("linux-core: running on %s\n", on_dukovo ? "Dukovo" : "Linux");
	start_watchdog();
	int ran = 0, failed = 0, skipped = 0;
	for(int i = 0; i < CASE_COUNT; i++) {
		if(some_selected && !selected[i])
			continue;
		ran++;
		if(!run_case(&CASES[i]))
			failed++;
		skipped += case_skipped;
	}
	for(int i = 0; i < NAMED_COUNT; i++) {
		if(!named[i])
			continue;
		ran++;
		if(!run_case(&NAMED_ONLY[i]))
			failed++;
		skipped += case_skipped;
	}
	if(!no_files)
		nftw(scratch, remove_entry, 16, FTW_DEPTH | FTW_PHYS);
	if(failed) {
		printf("linux-core: %d of %d failed\n", failed, ran);
		return 1;
	}
	if(skipped)
		printf("linux-core: all %d passed, %d skipped\n", ran, skipped);
	else
		printf("linux-core: all %d passed\n", ran);
	return 0;
}
