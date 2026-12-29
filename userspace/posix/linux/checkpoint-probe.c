// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the containers-checkpoint boot test and the lab tests of
// containers/checkpoint and containers/migrate checkpoint and restore
// (ADR 0952): a Linux program that makes one of each thing a checkpoint
// carries, and after a restore says for each whether it came back as it was.
//
//     checkpoint-probe run DIR [--serve PORT] [--outside ADDRESS PORT] [--no-tcp]
//
// makes the things listed below, with its files in DIR (a folder that is not
// a memory filesystem, whose files a restore finds again), says `probe:
// ready` and waits. With --no-tcp it makes no TCP socket and says SKIP for
// the tcp item: Podman refuses --tcp-established with --name, since a
// container restored under a new name gets a new address, so an image that
// is imported under a new name must hold no established connection. On SIGUSR1 it checks every item and says a line for
// each, `probe: PASS ITEM: DETAIL`, `probe: FAIL ITEM: WHY` or `probe: SKIP
// ITEM: WHY`, then `probe: round N: P passed, F failed, S skipped`; each
// check leaves the thing as it found it, so a container that stays running
// after a checkpoint, or is restored twice, is checked again. On SIGTERM it
// ends its threads and children, says what that showed, and exits.
//
//     checkpoint-probe write MIB
//
// takes MIB MiB of memory and writes one of its pages every 2 ms, which a
// pre-dump's pages and the pages written since it show apart. Every 200 ms
// it moves 256 KiB of other memory, which it never writes again, to a place
// where nothing of it was, and says `writer: moved memory is not whole` if it
// is not what it was.
//
//     checkpoint-probe hold lock|tcp|ping|replaced DIR
//
// holds only a file lock, an established TCP connection, an ICMP socket or
// a shared mapping of a file that another took the place of, each of which a
// checkpoint refuses without its option or at all.
//
// The items: threads (a futex wait, a relative and an absolute sleep, an
// epoll wait and a spin, with their names, signal masks, alternate stacks
// and robust lists), memory-pattern, memory-fork (pages shared with a forked
// child, and the copy a write makes), memory-shared (shared anonymous
// memory), memory-memfd (a sealed memory file), memory-private-file,
// memory-shared-file (a file mapped to write and again to read), children (a zombie and a stopped child), numbers, groups (a group whose
// leader ended, a session, a subreaper), pipe, unix-stream,
// unix-seqpacket, unix-datagram, unix-listener (a connection not yet
// accepted), eventfd, timerfd (one pending, one expired and unread),
// signalfd (a pending signal), pidfd, inotify, timers, handlers,
// deleted-file, locks, proc-file, settings (working folder, mode mask,
// limits), seccomp (a filter added with TSYNC), credentials, sysv, tcp
// (a listener, a connection with unread bytes both ways, one not yet
// accepted), udp, pty (a pair with unread bytes both ways), in-flight (a
// descriptor sent on a Unix socket and not yet received), clocks, serve and
// outside.
//
// The clocks item reads the largest gap the spinning thread saw between two
// looks at the clocks since the last check: a restore after a wait of 10 s
// shows CLOCK_REALTIME moved by at least that and the others by little, as
// the container's own clocks stop while it is away.
//
// It is a Linux program, never one of Dukovo's: the boot test builds it as a
// static program with the build machine's C library and runs it in a
// container. It passes by itself on a Linux machine, as `checkpoint-probe
// run DIR` followed by SIGUSR1 and SIGTERM, which is how its expectations are
// known to be Linux's.

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/file.h>
#include <sys/inotify.h>
#include <sys/ioctl.h>
#include <sys/ipc.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/sem.h>
#include <sys/shm.h>
#include <sys/signalfd.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#ifndef SYS_pidfd_open
#define SYS_pidfd_open 434
#endif
#ifndef SYS_pidfd_send_signal
#define SYS_pidfd_send_signal 424
#endif
#ifndef SYS_seccomp
#define SYS_seccomp 317
#endif
#ifndef FUTEX_WAIT_PRIVATE
#define FUTEX_WAIT_PRIVATE 128
#define FUTEX_WAKE_PRIVATE 129
#endif
#ifndef F_GET_SEALS
#define F_ADD_SEALS 1033
#define F_GET_SEALS 1034
#define F_SEAL_SHRINK 0x0002
#define F_SEAL_GROW 0x0004
#endif
#ifndef MFD_ALLOW_SEALING
#define MFD_ALLOW_SEALING 0x0002
#endif

// struct sock_filter and struct sock_fprog (linux/filter.h), here so that the
// program builds with musl, whose headers do not carry Linux's.
struct insn {
	uint16_t code;
	uint8_t jt;
	uint8_t jf;
	uint32_t k;
};
struct fprog {
	unsigned short len;
	const struct insn *filter;
};
#define BPF_LD_W_ABS 0x20
#define BPF_JEQ_K 0x15
#define BPF_RET_K 0x06
#define SECCOMP_MODE_FILTER_SET 1
#define SECCOMP_FILTER_TSYNC 1
#define SECCOMP_RET_ALLOW 0x7fff0000u
#define SECCOMP_RET_ERRNO 0x00050000u
#define AUDIT_ARCH_X86_64_NUMBER 0xc000003eu

// A robust list's head (linux/futex.h).
struct robust_head {
	void *next;
	long offset;
	void *pending;
};

// What a check says.
enum { PASS, FAIL, SKIP };
static const char *const WORDS[] = {"PASS", "FAIL", "SKIP"};

// What the check last said it measured or why it failed.
#define DETAIL_SIZE 320
static char detail[DETAIL_SIZE];

// Gives `outcome` after writing what the caller says into `detail`.
static int note(int outcome, const char *format, ...) __attribute__((format(printf, 2, 3)));
static int note(int outcome, const char *format, ...) {
	va_list arguments;
	va_start(arguments, format);
	vsnprintf(detail, sizeof(detail), format, arguments);
	va_end(arguments);
	return outcome;
}

static void say(const char *format, ...) __attribute__((format(printf, 1, 2)));
static void say(const char *format, ...) {
	va_list arguments;
	va_start(arguments, format);
	vprintf(format, arguments);
	va_end(arguments);
	printf("\n");
	fflush(stdout);
}

static long nanoseconds(clockid_t clock) {
	struct timespec now;
	clock_gettime(clock, &now);
	return now.tv_sec * 1000000000L + now.tv_nsec;
}

static long milliseconds(clockid_t clock) {
	return nanoseconds(clock) / 1000000;
}

// Sleeps for `ms` of the monotonic clock, as long as signals cut it short.
static void sleep_ms(long ms) {
	long end = milliseconds(CLOCK_MONOTONIC) + ms;
	for(long left = ms; left > 0; left = end - milliseconds(CLOCK_MONOTONIC)) {
		struct timespec nap = {left / 1000, (left % 1000) * 1000000L};
		nanosleep(&nap, NULL);
	}
}

// Reads `size` bytes from `fd` into `into`, waiting up to `ms` for each part;
// the bytes read, which fall short at the end of the file or the wait.
static size_t read_exactly(int fd, void *into, size_t size, int ms) {
	size_t got = 0;
	while(got < size) {
		struct pollfd waiting = {fd, POLLIN, 0};
		int ready = poll(&waiting, 1, ms);
		if(ready < 0 && errno == EINTR)
			continue;
		if(ready <= 0)
			break;
		ssize_t n = read(fd, (char *)into + got, size - got);
		if(n < 0 && (errno == EINTR || errno == EAGAIN))
			continue;
		if(n <= 0)
			break;
		got += (size_t)n;
	}
	return got;
}

// Whether `fd` gives exactly `text` within a second.
static int reads(int fd, const char *text) {
	char buffer[256];
	size_t size = strlen(text);
	return size < sizeof(buffer) && read_exactly(fd, buffer, size, 1000) == size
	       && memcmp(buffer, text, size) == 0;
}

static int writes(int fd, const char *text) {
	return write(fd, text, strlen(text)) == (ssize_t)strlen(text);
}

// The state letter of process `pid` in /proc/PID/stat, or 0.
static char state_of(pid_t pid) {
	char path[64], text[512];
	snprintf(path, sizeof(path), "/proc/%d/stat", (int)pid);
	int fd = open(path, O_RDONLY);
	if(fd < 0)
		return 0;
	ssize_t n = read(fd, text, sizeof(text) - 1);
	close(fd);
	char *end = n > 0 ? (text[n] = 0, strrchr(text, ')')) : NULL;
	return end && end[1] == ' ' ? end[2] : 0;
}

// The parent's number in /proc/PID/stat, or -1.
static long parent_of(pid_t pid) {
	char path[64], text[512];
	snprintf(path, sizeof(path), "/proc/%d/stat", (int)pid);
	int fd = open(path, O_RDONLY);
	if(fd < 0)
		return -1;
	ssize_t n = read(fd, text, sizeof(text) - 1);
	close(fd);
	char *end = n > 0 ? (text[n] = 0, strrchr(text, ')')) : NULL;
	return end ? strtol(end + 4, NULL, 10) : -1;
}

static const char *folder;
static char *path_in(const char *name) {
	static char paths[8][512];
	static int next;
	char *path = paths[next++ % 8];
	snprintf(path, sizeof(paths[0]), "%s/%s", folder, name);
	return path;
}

// The pattern memory holds: a word that depends on its place.
static uint32_t pattern(size_t index) {
	return (uint32_t)(index * 2654435761u) ^ 0x5bd1e995u;
}

static void fill(void *at, size_t bytes) {
	for(size_t i = 0; i < bytes / 4; i++)
		((uint32_t *)at)[i] = pattern(i);
}

// The first of the `words` words of `at`, which are the pattern from its
// word number `first` on, that is not, or -1.
static long differs(const uint32_t *at, size_t words, size_t first) {
	for(size_t i = 0; i < words; i++)
		if(at[i] != pattern(first + i))
			return (long)i;
	return -1;
}

// What each thread of the process is made of and says when asked.
enum { WAKERS = 4, WORKERS = 5 };
struct worker {
	const char *name;
	sigset_t extra;
	struct robust_head head;
	char stack[16384];
	// What the thread had at its start.
	sigset_t mask;
	stack_t alternate;
	// What it answered to the last round.
	atomic_long answered;
	char got_name[16];
	sigset_t got_mask;
	stack_t got_alternate;
	void *got_head;
	size_t got_head_size;
	int refused;
	long remaining_ms;
	long slept_ms;
	int woke_by_event;
	pthread_t thread;
};
static struct worker workers[WORKERS] = {
	{.name = "probe-futex"}, {.name = "probe-sleep"}, {.name = "probe-clock"},
	{.name = "probe-epoll"}, {.name = "probe-spin"}};
static atomic_int quit;
static atomic_long round_number;
static atomic_uint futex_word;
static int epoll_wake;
static int epoll_idle;
static atomic_long spin_ticks;
static atomic_long spin_asked;
static atomic_long gap_monotonic_ms, gap_boottime_ms, gap_realtime_ms;
static atomic_int signal_count;
static atomic_int timer_count;
static atomic_int alarm_count;
static const uint64_t EPOLL_DATA = 0xfeed0042;
// How long the sleeping threads sleep: more than a check waits.
#define SLEEP_MS 30000

static void on_usr2(int number, siginfo_t *info, void *context) {
	(void)number;
	(void)info;
	(void)context;
	atomic_fetch_add(&signal_count, 1);
}

static int seccomp_filter_set;

// The error of `getpriority`, which the filter added with TSYNC refuses with
// EPERM and which no container's own profile does; 0 when the call works.
static int refused_error(void) {
	errno = 0;
	syscall(SYS_getpriority, PRIO_PROCESS, 0);
	return errno;
}

// A thread tells what it has: name, mask, alternate stack and robust list.
static void report(struct worker *w) {
	prctl(PR_GET_NAME, (unsigned long)w->got_name, 0, 0, 0);
	pthread_sigmask(SIG_BLOCK, NULL, &w->got_mask);
	sigaltstack(NULL, &w->got_alternate);
	w->got_head = NULL;
	w->got_head_size = 0;
	syscall(SYS_get_robust_list, 0, &w->got_head, &w->got_head_size);
	w->refused = seccomp_filter_set ? refused_error() : 0;
	atomic_store(&w->answered, atomic_load(&round_number));
}

// What every thread does first: it takes its name, mask, alternate stack and
// robust list.
static void worker_start(struct worker *w) {
	prctl(PR_SET_NAME, (unsigned long)w->name, 0, 0, 0);
	pthread_sigmask(SIG_BLOCK, &w->extra, NULL);
	pthread_sigmask(SIG_BLOCK, NULL, &w->mask);
	stack_t alternate = {.ss_sp = w->stack, .ss_size = sizeof(w->stack)};
	sigaltstack(&alternate, NULL);
	sigaltstack(NULL, &w->alternate);
	w->head.next = &w->head;
	syscall(SYS_set_robust_list, &w->head, sizeof(w->head));
}

static void *futex_worker(void *argument) {
	struct worker *w = argument;
	worker_start(w);
	unsigned seen = 0;
	while(!atomic_load(&quit)) {
		while(atomic_load(&futex_word) == seen && !atomic_load(&quit))
			syscall(SYS_futex, &futex_word, FUTEX_WAIT_PRIVATE, seen, NULL, NULL, 0);
		seen = atomic_load(&futex_word);
		if(!atomic_load(&quit))
			report(w);
	}
	return NULL;
}

// Sleeps for SLEEP_MS relative, until a signal cuts it short and it says how
// much was left.
static void *sleep_worker(void *argument) {
	struct worker *w = argument;
	worker_start(w);
	while(!atomic_load(&quit)) {
		struct timespec request = {SLEEP_MS / 1000, 0}, left = {0, 0};
		long armed = milliseconds(CLOCK_MONOTONIC);
		int slept = nanosleep(&request, &left);
		w->slept_ms = milliseconds(CLOCK_MONOTONIC) - armed;
		w->remaining_ms = slept == 0 ? -1 : left.tv_sec * 1000 + left.tv_nsec / 1000000;
		if(!atomic_load(&quit))
			report(w);
	}
	return NULL;
}

// Sleeps until an absolute time of the monotonic clock, SLEEP_MS after it
// begins, and says how long was left when a signal cut it short.
static void *clock_worker(void *argument) {
	struct worker *w = argument;
	worker_start(w);
	while(!atomic_load(&quit)) {
		long until = nanoseconds(CLOCK_MONOTONIC) + SLEEP_MS * 1000000L;
		struct timespec deadline = {until / 1000000000L, until % 1000000000L};
		int status;
		while((status = clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &deadline, NULL)) == EINTR
		      && !atomic_load(&quit) && atomic_load(&w->answered) == atomic_load(&round_number))
			;
		w->remaining_ms = status == 0 ? -1 : (until - nanoseconds(CLOCK_MONOTONIC)) / 1000000;
		if(!atomic_load(&quit))
			report(w);
	}
	return NULL;
}

static void *epoll_worker(void *argument) {
	struct worker *w = argument;
	worker_start(w);
	while(!atomic_load(&quit)) {
		struct epoll_event event;
		int n = epoll_wait(epoll_idle, &event, 1, -1);
		if(n != 1 || atomic_load(&quit))
			continue;
		uint64_t value;
		if(read(epoll_wake, &value, sizeof(value)) != (ssize_t)sizeof(value))
			continue;
		w->woke_by_event = event.data.u64 == EPOLL_DATA;
		report(w);
	}
	return NULL;
}

// Spins in user mode, counting, and looks at the clocks every million
// counts, keeping the largest gap between two looks: the container's clocks
// that a restore moved show here.
static void *spin_worker(void *argument) {
	struct worker *w = argument;
	worker_start(w);
	long last[3] = {nanoseconds(CLOCK_MONOTONIC), nanoseconds(CLOCK_BOOTTIME),
	                nanoseconds(CLOCK_REALTIME)};
	long answered = 0;
	for(unsigned long count = 0; !atomic_load_explicit(&quit, memory_order_relaxed); count++) {
		if((count & 0xfffff) != 0)
			continue;
		atomic_fetch_add(&spin_ticks, 1);
		long now[3] = {nanoseconds(CLOCK_MONOTONIC), nanoseconds(CLOCK_BOOTTIME),
		               nanoseconds(CLOCK_REALTIME)};
		atomic_long *gaps[3] = {&gap_monotonic_ms, &gap_boottime_ms, &gap_realtime_ms};
		for(int i = 0; i < 3; i++) {
			long gap = (now[i] - last[i]) / 1000000;
			if(gap > atomic_load(gaps[i]))
				atomic_store(gaps[i], gap);
			last[i] = now[i];
		}
		long asked = atomic_load(&spin_asked);
		if(asked != answered) {
			answered = asked;
			report(w);
		}
	}
	return NULL;
}

static void *(*const BODIES[WORKERS])(void *) = {futex_worker, sleep_worker, clock_worker,
                                                 epoll_worker, spin_worker};

static int differs_set(const sigset_t *a, const sigset_t *b) {
	for(int number = 1; number < 65; number++) {
		// glibc keeps signals 32 and 33 for itself and answers an error for them.
		if(number >= 32 && number < SIGRTMIN)
			continue;
		if(sigismember(a, number) != sigismember(b, number))
			return number;
	}
	return 0;
}

static int setup_threads(void) {
	sigset_t blocked;
	sigemptyset(&blocked);
	sigaddset(&blocked, SIGALRM);
	sigaddset(&blocked, SIGRTMIN);
	sigaddset(&blocked, SIGURG);
	pthread_sigmask(SIG_BLOCK, &blocked, NULL);
	epoll_wake = eventfd(0, 0);
	epoll_idle = epoll_create1(0);
	struct epoll_event event = {.events = EPOLLIN, .data.u64 = EPOLL_DATA};
	if(epoll_wake < 0 || epoll_idle < 0 || epoll_ctl(epoll_idle, EPOLL_CTL_ADD, epoll_wake, &event) != 0)
		return note(FAIL, "no epoll set: %s", strerror(errno));
	// Each thread blocks one more signal than the others, and none blocks the one
	// that cuts its sleep short.
	static const int extra[WORKERS] = {SIGHUP, SIGPIPE, SIGCHLD, SIGWINCH, SIGTTIN};
	for(int i = 0; i < WORKERS; i++) {
		sigemptyset(&workers[i].extra);
		sigaddset(&workers[i].extra, extra[i]);
		int status = pthread_create(&workers[i].thread, NULL, BODIES[i], &workers[i]);
		if(status != 0)
			return note(FAIL, "thread %s: %s", workers[i].name, strerror(status));
	}
	sleep_ms(300);
	return PASS;
}

// Whether `w` says what it had at its start, as `detail` words it.
static int worker_differs(struct worker *w) {
	if(strcmp(w->got_name, w->name) != 0)
		return note(FAIL, "%s is named %s", w->name, w->got_name);
	int number = differs_set(&w->got_mask, &w->mask);
	if(number != 0)
		return note(FAIL, "%s: signal %d is blocked differently", w->name, number);
	if(w->got_alternate.ss_sp != w->alternate.ss_sp || w->got_alternate.ss_size != w->alternate.ss_size)
		return note(FAIL, "%s has another alternate stack", w->name);
	if(w->got_head != &w->head || w->got_head_size != sizeof(w->head))
		return note(FAIL, "%s has another robust list", w->name);
	if(seccomp_filter_set && w->refused != EPERM)
		return note(FAIL, "%s: getpriority gave error %d, the filter's is %d", w->name, w->refused, EPERM);
	return PASS;
}

// Asks each thread what it has and checks each: the four that wait are woken
// out of their waits, the spinner is asked.
static int verify_threads(void) {
	long round = atomic_fetch_add(&round_number, 1) + 1;
	atomic_fetch_add(&futex_word, 1);
	syscall(SYS_futex, &futex_word, FUTEX_WAKE_PRIVATE, 1, NULL, NULL, 0);
	pthread_kill(workers[1].thread, SIGUSR2);
	pthread_kill(workers[2].thread, SIGUSR2);
	uint64_t one = 1;
	if(write(epoll_wake, &one, sizeof(one)) != (ssize_t)sizeof(one))
		return note(FAIL, "the epoll set's eventfd takes no write");
	long ticks = atomic_load(&spin_ticks);
	atomic_store(&spin_asked, round);
	long end = milliseconds(CLOCK_MONOTONIC) + 10000;
	for(int i = 0; i < WORKERS; i++) {
		while(atomic_load(&workers[i].answered) != round) {
			if(milliseconds(CLOCK_MONOTONIC) > end)
				return note(FAIL, "%s did not answer within 10 s", workers[i].name);
			sleep_ms(5);
		}
	}
	for(int i = 0; i < WORKERS; i++)
		if(worker_differs(&workers[i]) == FAIL)
			return FAIL;
	if(atomic_load(&spin_ticks) <= ticks)
		return note(FAIL, "the spinning thread counts no more");
	struct worker *sleeper = &workers[1];
	long expected = SLEEP_MS - sleeper->slept_ms;
	if(sleeper->remaining_ms < 0 || labs(sleeper->remaining_ms - expected) > 1500)
		return note(FAIL, "nanosleep had %ld ms left, %ld ms were expected", sleeper->remaining_ms, expected);
	struct worker *absolute = &workers[2];
	if(absolute->remaining_ms <= 0 || absolute->remaining_ms > SLEEP_MS)
		return note(FAIL, "clock_nanosleep had %ld ms left of %d", absolute->remaining_ms, SLEEP_MS);
	if(!workers[3].woke_by_event)
		return note(FAIL, "epoll_wait woke with another event");
	return note(PASS, "5 threads: names, masks, alternate stacks, robust lists; nanosleep %ld ms left", sleeper->remaining_ms);
}

// Memory.
#define PATTERN_BYTES (4u << 20)
#define FORKED_BYTES (32u << 20)
static uint32_t *pattern_memory;
static uint32_t *sparse_memory;
static uint32_t *forked_memory;
struct shared_page {
	atomic_long counter;
	atomic_long stopped_count;
};
static struct shared_page *shared;
static pid_t forked_child;
static int forked_commands[2], forked_answers[2];
static const uint32_t PARENT_MARK = 0x70617265;

static int setup_pattern(void) {
	pattern_memory = mmap(NULL, PATTERN_BYTES, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	sparse_memory = mmap(NULL, 16 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	if(pattern_memory == MAP_FAILED || sparse_memory == MAP_FAILED)
		return note(FAIL, "no memory: %s", strerror(errno));
	fill(pattern_memory, PATTERN_BYTES);
	sparse_memory[0] = 0x11111111;
	sparse_memory[15 * 1024] = 0x22222222;
	return PASS;
}

static int verify_pattern(void) {
	long bad = differs(pattern_memory, PATTERN_BYTES / 4, 0);
	if(bad >= 0)
		return note(FAIL, "word %ld of the 4 MiB differs", bad);
	if(sparse_memory[0] != 0x11111111 || sparse_memory[15 * 1024] != 0x22222222)
		return note(FAIL, "the written pages of the sparse mapping differ");
	for(size_t page = 1; page < 15; page++)
		if(sparse_memory[page * 1024] != 0 || sparse_memory[page * 1024 + 1023] != 0)
			return note(FAIL, "page %zu of the sparse mapping, never written, is not zero", page);
	return note(PASS, "4 MiB and a sparse mapping as written");
}

// The child that shares the pages of the parent's, and the page of shared
// anonymous memory. It answers each byte of its commands with its check: it
// has the pattern in all but the first page, which the parent changed after
// the fork, and the counter of the shared page one more than the parent
// last wrote, which it takes one higher.
static void forked_child_body(void) {
	close(forked_commands[1]);
	close(forked_answers[0]);
	char command;
	while(read(forked_commands[0], &command, 1) == 1) {
		long last = atomic_load(&shared->counter);
		int own = forked_memory[0] == pattern(0) && differs(forked_memory + 1, FORKED_BYTES / 4 - 1, 1) < 0;
		atomic_store(&shared->counter, last + 1);
		char answer = own ? 'y' : 'n';
		if(write(forked_answers[1], &answer, 1) != 1)
			break;
	}
	_exit(0);
}

static int setup_fork(void) {
	forked_memory = mmap(NULL, FORKED_BYTES, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	shared = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	if(forked_memory == MAP_FAILED || shared == MAP_FAILED || pipe(forked_commands) != 0
	   || pipe(forked_answers) != 0)
		return note(FAIL, "no memory or pipe: %s", strerror(errno));
	fill(forked_memory, FORKED_BYTES);
	atomic_store(&shared->counter, 100);
	forked_child = fork();
	if(forked_child < 0)
		return note(FAIL, "fork: %s", strerror(errno));
	if(forked_child == 0)
		forked_child_body();
	close(forked_commands[0]);
	close(forked_answers[1]);
	// The parent's copy of the first page changes, the child's does not.
	forked_memory[0] = PARENT_MARK;
	return PASS;
}

// Asks the forked child to check its pages and bumps the shared counter.
static int ask_forked(char *answer, long *before, long *after) {
	*before = atomic_load(&shared->counter);
	if(write(forked_commands[1], "v", 1) != 1 || read_exactly(forked_answers[0], answer, 1, 10000) != 1)
		return -1;
	*after = atomic_load(&shared->counter);
	return 0;
}

static int verify_fork(void) {
	char answer;
	long before, after;
	if(ask_forked(&answer, &before, &after) != 0)
		return note(FAIL, "the forked child does not answer");
	if(answer != 'y')
		return note(FAIL, "the forked child's pages are not the pattern, or its first page is the parent's");
	if(forked_memory[0] != PARENT_MARK || differs(forked_memory + 1, FORKED_BYTES / 4 - 1, 1) >= 0)
		return note(FAIL, "the parent's pages changed");
	return note(PASS, "32 MiB shared with a child, its first page copied apart");
}

static int verify_shared(void) {
	char answer;
	long before, after;
	if(ask_forked(&answer, &before, &after) != 0)
		return note(FAIL, "the forked child does not answer");
	if(after != before + 1)
		return note(FAIL, "the shared counter went from %ld to %ld, one more was expected", before, after);
	return note(PASS, "shared anonymous page: counter %ld", after);
}

static int memfd_descriptor;
static uint32_t *memfd_memory;
static int setup_memfd(void) {
	memfd_descriptor = (int)syscall(SYS_memfd_create, "probe-memory", MFD_ALLOW_SEALING);
	if(memfd_descriptor < 0)
		return note(SKIP, "memfd_create: %s", strerror(errno));
	if(ftruncate(memfd_descriptor, 16384) != 0)
		return note(FAIL, "ftruncate: %s", strerror(errno));
	memfd_memory = mmap(NULL, 16384, PROT_READ | PROT_WRITE, MAP_SHARED, memfd_descriptor, 0);
	if(memfd_memory == MAP_FAILED)
		return note(FAIL, "mmap of a memory file: %s", strerror(errno));
	fill(memfd_memory, 16384);
	if(fcntl(memfd_descriptor, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW) != 0)
		return note(FAIL, "sealing: %s", strerror(errno));
	return PASS;
}

static int verify_memfd(void) {
	struct stat state;
	if(fstat(memfd_descriptor, &state) != 0 || state.st_size != 16384)
		return note(FAIL, "the memory file's size is %ld", (long)state.st_size);
	int seals = fcntl(memfd_descriptor, F_GET_SEALS);
	if(seals != (F_SEAL_SHRINK | F_SEAL_GROW))
		return note(FAIL, "the seals are %#x", seals);
	if(differs(memfd_memory, 16384 / 4, 0) >= 0)
		return note(FAIL, "the mapped memory file's content differs");
	uint32_t again[4];
	if(pread(memfd_descriptor, again, sizeof(again), 4096) != (ssize_t)sizeof(again) || again[0] != pattern(1024))
		return note(FAIL, "the memory file read by position differs");
	return note(PASS, "16 KiB sealed against shrinking and growing, mapped shared");
}

static uint8_t *private_map;
static int setup_private_file(void) {
	int fd = open(path_in("private-map"), O_RDWR | O_CREAT | O_TRUNC, 0666);
	uint8_t page[8192];
	memset(page, 0xa5, sizeof(page));
	if(fd < 0 || write(fd, page, sizeof(page)) != (ssize_t)sizeof(page))
		return note(FAIL, "the file to map: %s", strerror(errno));
	private_map = mmap(NULL, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
	close(fd);
	if(private_map == MAP_FAILED)
		return note(FAIL, "mmap of the file: %s", strerror(errno));
	memset(private_map + 4096, 0x3c, 4096);
	return PASS;
}

static int verify_private_file(void) {
	for(size_t i = 0; i < 4096; i++)
		if(private_map[i] != 0xa5 || private_map[4096 + i] != 0x3c)
			return note(FAIL, "byte %zu of the private mapping differs", i);
	uint8_t first;
	int fd = open(path_in("private-map"), O_RDONLY);
	if(fd < 0 || pread(fd, &first, 1, 4096) != 1 || first != 0xa5) {
		if(fd >= 0)
			close(fd);
		return note(FAIL, "the file itself holds what the mapping wrote");
	}
	close(fd);
	return note(PASS, "a file mapped private, its second page written");
}

// A file of 12 KiB and 100 bytes, mapped whole to write, and its second page
// again to read alone, with no descriptor left. The rounds are counted in
// it, as a restore has them from the file alone.
#define SHARED_FILE_PAGES 4
static uint32_t *shared_file, *shared_file_read;
static uint32_t shared_file_rounds;
static int setup_shared_file(void) {
	int fd = open(path_in("shared-map"), O_RDWR | O_CREAT | O_TRUNC, 0666);
	int to_read = open(path_in("shared-map"), O_RDONLY);
	if(fd < 0 || to_read < 0 || ftruncate(fd, (SHARED_FILE_PAGES - 1) * 4096 + 100) != 0)
		return note(FAIL, "the file to map: %s", strerror(errno));
	shared_file = mmap(NULL, SHARED_FILE_PAGES * 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	shared_file_read = mmap(NULL, 4096, PROT_READ, MAP_SHARED, to_read, 4096);
	close(fd);
	close(to_read);
	if(shared_file == MAP_FAILED || shared_file_read == MAP_FAILED)
		return note(FAIL, "mmap of the file: %s", strerror(errno));
	fill(shared_file, 2 * 4096);
	// The page after them is never touched, and is a hole of the file.
	shared_file[3 * 1024] = 0;
	return PASS;
}

static int verify_shared_file(void) {
	if(shared_file[3 * 1024] != shared_file_rounds)
		return note(FAIL, "the file counts %u rounds, not %u", shared_file[3 * 1024], shared_file_rounds);
	if(differs(shared_file, 2 * 1024, 0) >= 0 || differs(shared_file_read, 1024, 1024) >= 0)
		return note(FAIL, "what was stored in the file's first pages differs");
	if(shared_file[2 * 1024] != 0)
		return note(FAIL, "the file's hole is not zeros");
	shared_file[3 * 1024] = ++shared_file_rounds;
	// Both mappings and the file at its path are one.
	uint32_t count = 0;
	int fd = open(path_in("shared-map"), O_RDWR);
	if(fd < 0 || pread(fd, &count, sizeof(count), 3 * 4096) != (ssize_t)sizeof(count)
	   || count != shared_file_rounds) {
		if(fd >= 0)
			close(fd);
		return note(FAIL, "the file at its path does not have what its mapping stored");
	}
	uint32_t mark = ~pattern(1024), was = pattern(1024);
	int seen = pwrite(fd, &mark, sizeof(mark), 4096) == (ssize_t)sizeof(mark)
	           && *(volatile uint32_t *)&shared_file[1024] == mark
	           && *(volatile uint32_t *)shared_file_read == mark;
	seen &= pwrite(fd, &was, sizeof(was), 4096) == (ssize_t)sizeof(was);
	close(fd);
	if(!seen)
		return note(FAIL, "a mapping of the file does not have what was written to it");
	if(mprotect(shared_file_read, 4096, PROT_READ | PROT_WRITE) != -1 || errno != EACCES)
		return note(FAIL, "the mapping made to read can be made to write");
	if(msync(shared_file, SHARED_FILE_PAGES * 4096, MS_SYNC) != 0)
		return note(FAIL, "msync: %s", strerror(errno));
	return note(PASS, "a file mapped shared to write and to read, round %u in it", shared_file_rounds);
}

// Processes.
static pid_t zombie, stopped, leaver, orphan, session_child, undo_child;
static pid_t first_pid, first_group, first_session;

// A child that stops itself over and over, counting each time.
static void stopped_child_body(void) {
	for(;;) {
		atomic_fetch_add(&shared->stopped_count, 1);
		raise(SIGSTOP);
	}
}

static int setup_children(void) {
	zombie = fork();
	if(zombie == 0)
		_exit(7);
	stopped = fork();
	if(stopped == 0)
		stopped_child_body();
	if(zombie < 0 || stopped < 0)
		return note(FAIL, "fork: %s", strerror(errno));
	return PASS;
}

static int verify_children(void) {
	char state = state_of(zombie);
	if(state != 'Z')
		return note(FAIL, "the child that ended is in state %c, not Z", state ? state : '?');
	long counted = atomic_load(&shared->stopped_count);
	long end = milliseconds(CLOCK_MONOTONIC) + 5000;
	while(state_of(stopped) != 'T' && milliseconds(CLOCK_MONOTONIC) < end)
		sleep_ms(20);
	if(state_of(stopped) != 'T')
		return note(FAIL, "the stopped child is in state %c", state_of(stopped));
	kill(stopped, SIGCONT);
	while(atomic_load(&shared->stopped_count) == counted && milliseconds(CLOCK_MONOTONIC) < end)
		sleep_ms(20);
	while(state_of(stopped) != 'T' && milliseconds(CLOCK_MONOTONIC) < end)
		sleep_ms(20);
	if(atomic_load(&shared->stopped_count) == counted || state_of(stopped) != 'T')
		return note(FAIL, "the stopped child did not run after SIGCONT and stop again");
	return note(PASS, "a zombie and a stopped child that runs on SIGCONT (stopped %ld times)",
	            atomic_load(&shared->stopped_count));
}

static int setup_groups(void) {
	prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
	int info[2];
	if(pipe(info) != 0)
		return note(FAIL, "pipe: %s", strerror(errno));
	leaver = fork();
	if(leaver == 0) {
		setpgid(0, 0);
		pid_t member = fork();
		if(member == 0) {
			close(info[0]);
			close(info[1]);
			for(;;)
				pause();
		}
		if(write(info[1], &member, sizeof(member)) != (ssize_t)sizeof(member))
			_exit(1);
		_exit(0);
	}
	session_child = fork();
	if(session_child == 0) {
		setsid();
		for(;;)
			pause();
	}
	close(info[1]);
	int status;
	if(leaver < 0 || session_child < 0 || waitpid(leaver, &status, 0) != leaver
	   || read_exactly(info[0], &orphan, sizeof(orphan), 5000) != sizeof(orphan))
		return note(FAIL, "the process tree was not made: %s", strerror(errno));
	close(info[0]);
	// The leader is gone, as is its number; its member keeps the group.
	sleep_ms(200);
	return PASS;
}

static int setup_numbers(void) {
	first_pid = getpid();
	first_group = getpgrp();
	first_session = getsid(0);
	return PASS;
}

static int verify_numbers(void) {
	if(getpid() != first_pid || (pid_t)syscall(SYS_gettid) != first_pid)
		return note(FAIL, "the process number is %d, not %d", (int)getpid(), (int)first_pid);
	if(getpgrp() != first_group || getsid(0) != first_session)
		return note(FAIL, "the group is %d and the session %d, not %d and %d", (int)getpgrp(),
		            (int)getsid(0), (int)first_group, (int)first_session);
	return note(PASS, "process %d, group %d, session %d", (int)first_pid, (int)first_group, (int)first_session);
}

static int verify_groups(void) {
	if(getpgid(orphan) != leaver)
		return note(FAIL, "the member of a group whose leader ended is in group %d, not %d",
		            (int)getpgid(orphan), (int)leaver);
	if(kill(-leaver, 0) != 0)
		return note(FAIL, "kill of the group %d: %s", (int)leaver, strerror(errno));
	if(getsid(session_child) != session_child)
		return note(FAIL, "the session leader is in session %d", (int)getsid(session_child));
	int subreaper = 0;
	prctl(PR_GET_CHILD_SUBREAPER, (unsigned long)&subreaper, 0, 0, 0);
	if(!subreaper || parent_of(orphan) != getpid())
		return note(FAIL, "the orphan's parent is %ld, not %d, or the subreaper flag is %d", parent_of(orphan),
		            (int)getpid(), subreaper);
	return note(PASS, "group %d without its leader, session %d, a subreaper's orphan", (int)leaver, (int)session_child);
}

// Pipes and sockets with bytes queued.
static int the_pipe[2];
static int stream[2], seqpacket[2], datagram[2], listener, backlog_client;

static int setup_pipe(void) {
	if(pipe(the_pipe) != 0 || fcntl(the_pipe[0], F_SETPIPE_SZ, 131072) < 0)
		return note(FAIL, "pipe: %s", strerror(errno));
	return writes(the_pipe[1], "pipe-bytes-unread") ? PASS : note(FAIL, "write: %s", strerror(errno));
}

static int verify_pipe(void) {
	int size = fcntl(the_pipe[0], F_GETPIPE_SZ);
	if(size != 131072)
		return note(FAIL, "the pipe holds %d bytes, not 131072", size);
	if(!reads(the_pipe[0], "pipe-bytes-unread"))
		return note(FAIL, "the pipe's unread bytes are not what was written");
	writes(the_pipe[1], "pipe-bytes-unread");
	return note(PASS, "17 unread bytes in a pipe of 128 KiB");
}

static int setup_stream(void) {
	if(socketpair(AF_UNIX, SOCK_STREAM, 0, stream) != 0)
		return note(FAIL, "socketpair: %s", strerror(errno));
	return writes(stream[0], "stream-a-to-b") && writes(stream[1], "stream-b-to-a") ? PASS
	                                                                                  : note(FAIL, "write: %s", strerror(errno));
}

static int verify_stream(void) {
	struct ucred peer;
	socklen_t size = sizeof(peer);
	if(getsockopt(stream[0], SOL_SOCKET, SO_PEERCRED, &peer, &size) != 0 || peer.pid != getpid() || peer.uid != getuid())
		return note(FAIL, "the peer's credentials are process %d user %d", (int)peer.pid, (int)peer.uid);
	if(!reads(stream[1], "stream-a-to-b") || !reads(stream[0], "stream-b-to-a"))
		return note(FAIL, "the queued bytes differ");
	writes(stream[0], "stream-a-to-b");
	writes(stream[1], "stream-b-to-a");
	return note(PASS, "a stream pair with bytes queued both ways, peer %d", (int)peer.pid);
}

static int setup_seqpacket(void) {
	if(socketpair(AF_UNIX, SOCK_SEQPACKET, 0, seqpacket) != 0)
		return note(FAIL, "socketpair: %s", strerror(errno));
	if(!writes(seqpacket[0], "record-one") || !writes(seqpacket[0], "record-two-is-longer")
	   || !writes(seqpacket[1], "record-back"))
		return note(FAIL, "write: %s", strerror(errno));
	return PASS;
}

static int verify_seqpacket(void) {
	char buffer[64];
	ssize_t first = recv(seqpacket[1], buffer, sizeof(buffer), 0);
	int one = first == (ssize_t)strlen("record-one") && memcmp(buffer, "record-one", (size_t)first) == 0;
	ssize_t second = recv(seqpacket[1], buffer, sizeof(buffer), 0);
	int two = second == (ssize_t)strlen("record-two-is-longer") && memcmp(buffer, "record-two-is-longer", (size_t)second) == 0;
	ssize_t back = recv(seqpacket[0], buffer, sizeof(buffer), 0);
	int three = back == (ssize_t)strlen("record-back") && memcmp(buffer, "record-back", (size_t)back) == 0;
	if(!one || !two || !three)
		return note(FAIL, "the records came as %zd, %zd and %zd bytes, not 10, 20 and 11", first, second, back);
	writes(seqpacket[0], "record-one");
	writes(seqpacket[0], "record-two-is-longer");
	writes(seqpacket[1], "record-back");
	return note(PASS, "three records of a sequenced pair, their ends kept");
}

static int setup_datagram(void) {
	if(socketpair(AF_UNIX, SOCK_DGRAM, 0, datagram) != 0)
		return note(FAIL, "socketpair: %s", strerror(errno));
	return writes(datagram[0], "datagram-one") && writes(datagram[1], "datagram-two") ? PASS : note(FAIL, "write: %s", strerror(errno));
}

static int verify_datagram(void) {
	if(!reads(datagram[1], "datagram-one") || !reads(datagram[0], "datagram-two"))
		return note(FAIL, "the queued datagrams differ");
	writes(datagram[0], "datagram-one");
	writes(datagram[1], "datagram-two");
	return note(PASS, "a datagram pair with one datagram queued each way");
}

// Connects a Unix client to the listening socket, sends `text` and leaves
// the connection waiting to be accepted.
static int connect_waiting(const char *text) {
	struct sockaddr_un at = {.sun_family = AF_UNIX};
	snprintf(at.sun_path, sizeof(at.sun_path), "%s", path_in("listen.sock"));
	int client = socket(AF_UNIX, SOCK_STREAM, 0);
	if(client < 0 || connect(client, (struct sockaddr *)&at, sizeof(at)) != 0 || !writes(client, text)) {
		if(client >= 0)
			close(client);
		return -1;
	}
	return client;
}

static int setup_listener(void) {
	struct sockaddr_un at = {.sun_family = AF_UNIX};
	snprintf(at.sun_path, sizeof(at.sun_path), "%s", path_in("listen.sock"));
	unlink(at.sun_path);
	listener = socket(AF_UNIX, SOCK_STREAM, 0);
	if(listener < 0 || bind(listener, (struct sockaddr *)&at, sizeof(at)) != 0 || listen(listener, 4) != 0)
		return note(FAIL, "the listening socket: %s", strerror(errno));
	backlog_client = connect_waiting("backlog-bytes");
	return backlog_client >= 0 ? PASS : note(FAIL, "the waiting connection: %s", strerror(errno));
}

static int verify_listener(void) {
	struct pollfd waiting = {listener, POLLIN, 0};
	if(poll(&waiting, 1, 3000) != 1)
		return note(FAIL, "no connection waits at the listening socket");
	int accepted = accept(listener, NULL, NULL);
	if(accepted < 0 || !reads(accepted, "backlog-bytes")) {
		if(accepted >= 0)
			close(accepted);
		return note(FAIL, "the accepted connection's bytes differ");
	}
	close(accepted);
	close(backlog_client);
	backlog_client = connect_waiting("backlog-bytes");
	if(backlog_client >= 0)
		return note(PASS, "a connection that waited to be accepted, with its bytes");
	int error = errno;
	struct stat name;
	if(lstat(path_in("listen.sock"), &name) != 0)
		return note(FAIL, "a new waiting connection: %s, and lstat: %s", strerror(error), strerror(errno));
	// A connect needs write permission on the name, which a restore makes
	// again: its mode and owner say why a connect is refused.
	return note(FAIL, "a new waiting connection: %s; the name has mode %04o, owner %u:%u, and the probe is %u:%u",
	            strerror(error), (unsigned)(name.st_mode & 07777), (unsigned)name.st_uid, (unsigned)name.st_gid,
	            (unsigned)geteuid(), (unsigned)getegid());
}

// Event files.
static int counter_file, timer_pending, timer_expired, signal_file;
static long timer_armed_ms;

static int setup_eventfd(void) {
	counter_file = eventfd(42, EFD_NONBLOCK);
	return counter_file >= 0 ? PASS : note(FAIL, "eventfd: %s", strerror(errno));
}

static int verify_eventfd(void) {
	uint64_t value = 0;
	if(read(counter_file, &value, sizeof(value)) != (ssize_t)sizeof(value) || value != 42)
		return note(FAIL, "the counter reads %llu, not 42", (unsigned long long)value);
	value = 42;
	if(write(counter_file, &value, sizeof(value)) != (ssize_t)sizeof(value))
		return note(FAIL, "the counter takes no write");
	return note(PASS, "the counter holds 42");
}

// Arms the expired timer for 100 ms and waits until it has run out.
static void arm_expired_timer(void) {
	struct itimerspec soon = {.it_value = {0, 100000000}};
	timerfd_settime(timer_expired, 0, &soon, NULL);
	sleep_ms(300);
}

static int setup_timerfd(void) {
	timer_pending = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
	timer_expired = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
	struct itimerspec later = {.it_value = {SLEEP_MS / 1000, 0}};
	if(timer_pending < 0 || timer_expired < 0 || timerfd_settime(timer_pending, 0, &later, NULL) != 0)
		return note(FAIL, "timerfd: %s", strerror(errno));
	timer_armed_ms = milliseconds(CLOCK_MONOTONIC);
	arm_expired_timer();
	return PASS;
}

static int verify_timerfd(void) {
	struct itimerspec left;
	timerfd_gettime(timer_pending, &left);
	long left_ms = left.it_value.tv_sec * 1000 + left.it_value.tv_nsec / 1000000;
	long expected = SLEEP_MS - (milliseconds(CLOCK_MONOTONIC) - timer_armed_ms);
	if(left_ms <= 0 || labs(left_ms - expected) > 1500)
		return note(FAIL, "the pending timer has %ld ms left, %ld ms were expected", left_ms, expected);
	uint64_t count = 0;
	if(read(timer_expired, &count, sizeof(count)) != (ssize_t)sizeof(count) || count < 1)
		return note(FAIL, "the expired timer's count is unread: %s", strerror(errno));
	arm_expired_timer();
	return note(PASS, "a timer due in %ld ms, and an expired one with %llu unread", left_ms, (unsigned long long)count);
}

static int setup_signalfd(void) {
	sigset_t pending;
	sigemptyset(&pending);
	sigaddset(&pending, SIGURG);
	signal_file = signalfd(-1, &pending, SFD_NONBLOCK);
	if(signal_file < 0)
		return note(FAIL, "signalfd: %s", strerror(errno));
	raise(SIGURG);
	return PASS;
}

static int verify_signalfd(void) {
	sigset_t pending;
	sigpending(&pending);
	if(!sigismember(&pending, SIGURG))
		return note(FAIL, "SIGURG is not pending");
	struct signalfd_siginfo info;
	if(read(signal_file, &info, sizeof(info)) != (ssize_t)sizeof(info) || info.ssi_signo != SIGURG
	   || info.ssi_pid != (uint32_t)getpid())
		return note(FAIL, "the signal file gives signal %u from %u", info.ssi_signo, info.ssi_pid);
	raise(SIGURG);
	return note(PASS, "SIGURG pending, read from the signal file, sent by process %u", info.ssi_pid);
}

static int process_file;
static int setup_pidfd(void) {
	process_file = (int)syscall(SYS_pidfd_open, forked_child, 0);
	return process_file >= 0 ? PASS : note(SKIP, "pidfd_open: %s", strerror(errno));
}

static int verify_pidfd(void) {
	if(syscall(SYS_pidfd_send_signal, process_file, 0, NULL, 0) != 0)
		return note(FAIL, "a null signal through the process file: %s", strerror(errno));
	struct pollfd ended = {process_file, POLLIN, 0};
	if(poll(&ended, 1, 0) != 0)
		return note(FAIL, "the process file says the child ended");
	return note(PASS, "the process file reaches process %d", (int)forked_child);
}

static int watch_file;
static int setup_inotify(void) {
	watch_file = inotify_init1(IN_NONBLOCK);
	if(watch_file < 0 || inotify_add_watch(watch_file, folder, IN_CREATE | IN_DELETE) < 0)
		return note(FAIL, "inotify: %s", strerror(errno));
	return PASS;
}

static int verify_inotify(void) {
	char buffer[1024];
	// What other items made in the folder since the watch began goes first.
	while(read(watch_file, buffer, sizeof(buffer)) > 0)
		;
	char *path = path_in("watched");
	int fd = open(path, O_CREAT | O_WRONLY, 0666);
	if(fd < 0)
		return note(FAIL, "creating a file in the watched folder: %s", strerror(errno));
	close(fd);
	unlink(path);
	struct pollfd ready = {watch_file, POLLIN, 0};
	if(poll(&ready, 1, 2000) != 1 || read(watch_file, buffer, sizeof(buffer)) < (ssize_t)sizeof(struct inotify_event))
		return note(FAIL, "no event for a file made in the watched folder");
	struct inotify_event *event = (struct inotify_event *)buffer;
	if(!(event->mask & IN_CREATE) || event->len == 0 || strcmp(event->name, "watched") != 0)
		return note(FAIL, "the event is %#x for %s", event->mask, event->len ? event->name : "nothing");
	// What is left of the events goes.
	while(read(watch_file, buffer, sizeof(buffer)) > 0)
		;
	return note(PASS, "an event for a file made in the watched folder");
}

static timer_t posix_timer;
static void on_alarm(int number) {
	(void)number;
	atomic_fetch_add(&alarm_count, 1);
}
static void on_timer(int number) {
	(void)number;
	atomic_fetch_add(&timer_count, 1);
}

static int setup_timers(void) {
	struct sigaction alarm_action = {.sa_handler = on_alarm, .sa_flags = SA_RESTART};
	struct sigaction timer_action = {.sa_handler = on_timer, .sa_flags = SA_RESTART};
	sigaction(SIGALRM, &alarm_action, NULL);
	sigaction(SIGRTMIN, &timer_action, NULL);
	struct sigevent event = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGRTMIN};
	struct itimerspec every = {.it_interval = {0, 500000000}, .it_value = {0, 500000000}};
	struct itimerval second = {{1, 0}, {1, 0}};
	if(timer_create(CLOCK_MONOTONIC, &event, &posix_timer) != 0 || timer_settime(posix_timer, 0, &every, NULL) != 0
	   || setitimer(ITIMER_REAL, &second, NULL) != 0)
		return note(FAIL, "timers: %s", strerror(errno));
	// The signals are for this thread alone.
	sigset_t wanted;
	sigemptyset(&wanted);
	sigaddset(&wanted, SIGALRM);
	sigaddset(&wanted, SIGRTMIN);
	pthread_sigmask(SIG_UNBLOCK, &wanted, NULL);
	return PASS;
}

static int verify_timers(void) {
	int alarms = atomic_load(&alarm_count), timers = atomic_load(&timer_count);
	sleep_ms(2600);
	struct itimerval second;
	getitimer(ITIMER_REAL, &second);
	if(second.it_interval.tv_sec != 1 || second.it_value.tv_sec > 1)
		return note(FAIL, "ITIMER_REAL's interval is %ld s", (long)second.it_interval.tv_sec);
	if(atomic_load(&alarm_count) - alarms < 2 || atomic_load(&timer_count) - timers < 4)
		return note(FAIL, "in 2.6 s the interval timer ticked %d times, and the POSIX timer %d", atomic_load(&alarm_count) - alarms,
		            atomic_load(&timer_count) - timers);
	return note(PASS, "ITIMER_REAL every second and a POSIX timer every 500 ms keep ticking");
}

static int setup_handlers(void) {
	struct sigaction without = {.sa_sigaction = on_usr2, .sa_flags = SA_SIGINFO};
	sigemptyset(&without.sa_mask);
	sigaction(SIGUSR2, &without, NULL);
	signal(SIGHUP, SIG_IGN);
	signal(SIGPIPE, SIG_IGN);
	return PASS;
}

static int verify_handlers(void) {
	struct sigaction old;
	sigaction(SIGUSR2, NULL, &old);
	if(old.sa_sigaction != on_usr2 || (old.sa_flags & SA_RESTART) || !(old.sa_flags & SA_SIGINFO))
		return note(FAIL, "the handler of SIGUSR2 or its flags changed (flags %#x)", old.sa_flags);
	sigaction(SIGALRM, NULL, &old);
	if(old.sa_handler != on_alarm || !(old.sa_flags & SA_RESTART))
		return note(FAIL, "the handler of SIGALRM lost its SA_RESTART (flags %#x)", old.sa_flags);
	sigaction(SIGHUP, NULL, &old);
	if(old.sa_handler != SIG_IGN)
		return note(FAIL, "SIGHUP is no longer ignored");
	int before = atomic_load(&signal_count);
	pthread_kill(pthread_self(), SIGUSR2);
	if(atomic_load(&signal_count) != before + 1)
		return note(FAIL, "SIGUSR2 sent to this thread did not run its handler");
	return note(PASS, "handlers with and without SA_RESTART, SIGHUP ignored, SIGUSR2 runs");
}

// Files. The second deleted file is open only to write, which the
// checkpoint still carries by its content.
static const char write_only_text[] = "written-only-content";
static int ghost, write_only_ghost, locked_file, flocked_file;
static int setup_deleted(void) {
	ghost = open(path_in("ghost"), O_RDWR | O_CREAT | O_TRUNC, 0666);
	if(ghost < 0 || !writes(ghost, "ghost-content-1234567890") || unlink(path_in("ghost")) != 0 || lseek(ghost, 6, SEEK_SET) != 6)
		return note(FAIL, "the deleted file: %s", strerror(errno));
	write_only_ghost = open(path_in("ghost-write-only"), O_WRONLY | O_CREAT | O_TRUNC, 0600);
	if(write_only_ghost < 0 || !writes(write_only_ghost, write_only_text) || unlink(path_in("ghost-write-only")) != 0)
		return note(FAIL, "the deleted file open only to write: %s", strerror(errno));
	return PASS;
}

static int verify_deleted(void) {
	struct stat state;
	if(fstat(ghost, &state) != 0 || state.st_nlink != 0)
		return note(FAIL, "the deleted file has %ld links", (long)state.st_nlink);
	if(lseek(ghost, 0, SEEK_CUR) != 6 || !reads(ghost, "content-1234567890"))
		return note(FAIL, "the deleted file's offset or content differs");
	lseek(ghost, 6, SEEK_SET);
	off_t size = (off_t)strlen(write_only_text);
	if(fstat(write_only_ghost, &state) != 0 || state.st_nlink != 0 || state.st_size != size)
		return note(FAIL, "the deleted file open only to write has %ld links and %ld bytes",
				(long)state.st_nlink, (long)state.st_size);
	if((fcntl(write_only_ghost, F_GETFL) & O_ACCMODE) != O_WRONLY || lseek(write_only_ghost, 0, SEEK_CUR) != size)
		return note(FAIL, "the deleted file open only to write lost its mode or offset");
	return note(PASS, "an unlinked file, its content and offset 6; one open only to write, its size and offset");
}

static int setup_locks(void) {
	locked_file = open(path_in("locked"), O_RDWR | O_CREAT | O_TRUNC, 0666);
	flocked_file = open(path_in("flocked"), O_RDWR | O_CREAT | O_TRUNC, 0666);
	struct flock whole = {.l_type = F_WRLCK, .l_whence = SEEK_SET, .l_start = 0, .l_len = 10};
	if(locked_file < 0 || flocked_file < 0 || fcntl(locked_file, F_SETLK, &whole) != 0 || flock(flocked_file, LOCK_EX) != 0)
		return note(FAIL, "the locks: %s", strerror(errno));
	return PASS;
}

// What a child that opens the files again finds: the record lock held by
// `parent`, and the whole-file lock refused.
static int locks_seen_by_child(pid_t parent) {
	int fd = open(path_in("locked"), O_RDWR);
	int other = open(path_in("flocked"), O_RDWR);
	struct flock asked = {.l_type = F_WRLCK, .l_whence = SEEK_SET, .l_start = 0, .l_len = 10};
	if(fd < 0 || other < 0 || fcntl(fd, F_GETLK, &asked) != 0 || asked.l_type != F_WRLCK || asked.l_pid != parent)
		return 1;
	return flock(other, LOCK_EX | LOCK_NB) == 0 || errno != EWOULDBLOCK;
}

static int verify_locks(void) {
	pid_t parent = getpid();
	pid_t child = fork();
	if(child == 0)
		_exit(locks_seen_by_child(parent));
	int status = 0;
	if(child < 0 || waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status) != 0)
		return note(FAIL, "another process does not find the record lock held by %d and the flock", (int)parent);
	return note(PASS, "a record lock held by %d and a flock, seen from another process", (int)parent);
}

static int proc_file;
static int setup_proc_file(void) {
	char text[3];
	proc_file = open("/proc/self/status", O_RDONLY);
	if(proc_file < 0 || read(proc_file, text, sizeof(text)) != (ssize_t)sizeof(text))
		return note(FAIL, "/proc/self/status: %s", strerror(errno));
	return PASS;
}

static int verify_proc_file(void) {
	char text[2], again[2];
	if(lseek(proc_file, 0, SEEK_CUR) != 3)
		return note(FAIL, "the offset of /proc/self/status is %ld, not 3", (long)lseek(proc_file, 0, SEEK_CUR));
	int fresh = open("/proc/self/status", O_RDONLY);
	if(read(proc_file, text, sizeof(text)) != (ssize_t)sizeof(text) || fresh < 0
	   || pread(fresh, again, sizeof(again), 3) != (ssize_t)sizeof(again) || memcmp(text, again, sizeof(text)) != 0)
		return note(FAIL, "/proc/self/status read again differs from a new open's");
	close(fresh);
	lseek(proc_file, 3, SEEK_SET);
	return note(PASS, "/proc/self/status at offset 3, read again");
}

static int setup_settings(void) {
	struct rlimit files, core = {0, 0};
	getrlimit(RLIMIT_NOFILE, &files);
	files.rlim_cur = 777;
	if(chdir(folder) != 0 || setrlimit(RLIMIT_NOFILE, &files) != 0 || setrlimit(RLIMIT_CORE, &core) != 0)
		return note(FAIL, "settings: %s", strerror(errno));
	umask(0027);
	return PASS;
}

static int verify_settings(void) {
	char here[512];
	struct rlimit files, core;
	getrlimit(RLIMIT_NOFILE, &files);
	getrlimit(RLIMIT_CORE, &core);
	mode_t mask = umask(0027);
	if(!getcwd(here, sizeof(here)) || strcmp(here, folder) != 0)
		return note(FAIL, "the working folder is %s, not %s", here, folder);
	if(mask != 0027 || files.rlim_cur != 777 || core.rlim_cur != 0 || core.rlim_max != 0)
		return note(FAIL, "mask %o, open files %lu, core %lu/%lu", mask, (unsigned long)files.rlim_cur, (unsigned long)core.rlim_cur,
		            (unsigned long)core.rlim_max);
	return note(PASS, "working folder %s, mask 0027, 777 open files, no core", here);
}

static int setup_seccomp(void) {
	// Allows everything but getpriority, which fails with EPERM; a filter for another
	// architecture is killed, as it is in a real profile.
	struct insn program[] = {
		{BPF_LD_W_ABS, 0, 0, 4},
		{BPF_JEQ_K, 1, 0, AUDIT_ARCH_X86_64_NUMBER},
		{BPF_RET_K, 0, 0, 0},
		{BPF_LD_W_ABS, 0, 0, 0},
		{BPF_JEQ_K, 0, 1, SYS_getpriority},
		{BPF_RET_K, 0, 0, SECCOMP_RET_ERRNO | EPERM},
		{BPF_RET_K, 0, 0, SECCOMP_RET_ALLOW},
	};
	struct fprog filter = {sizeof(program) / sizeof(program[0]), program};
	if(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0)
		return note(FAIL, "no_new_privs: %s", strerror(errno));
	if(syscall(SYS_seccomp, SECCOMP_MODE_FILTER_SET, SECCOMP_FILTER_TSYNC, &filter) != 0)
		return note(FAIL, "seccomp with TSYNC: %s", strerror(errno));
	seccomp_filter_set = 1;
	return PASS;
}

// The `Seccomp:` number of /proc/self/status, or -1.
static int seccomp_mode(void) {
	FILE *status = fopen("/proc/self/status", "r");
	char line[256];
	int mode = -1;
	while(status && fgets(line, sizeof(line), status))
		if(sscanf(line, "Seccomp: %d", &mode) == 1)
			break;
	if(status)
		fclose(status);
	return mode;
}

static int verify_seccomp(void) {
	if(refused_error() != EPERM)
		return note(FAIL, "getpriority gives error %d, the filter's is %d", refused_error(), EPERM);
	if(seccomp_mode() != 2)
		return note(FAIL, "/proc/self/status says Seccomp: %d", seccomp_mode());
	return note(PASS, "a filter added with TSYNC: getpriority fails with EPERM in every thread, mode 2");
}

static uid_t changed_user;
static int setup_credentials(void) {
	if(getuid() != 0)
		return note(SKIP, "not run as root");
	if(setresgid(1000, 1000, 1000) != 0 || setresuid(1000, 1000, 1000) != 0)
		return note(SKIP, "user 1000 is not in the container's map: %s", strerror(errno));
	changed_user = 1000;
	return PASS;
}

static int verify_credentials(void) {
	uid_t real, effective, saved;
	getresuid(&real, &effective, &saved);
	if(real != 1000 || effective != 1000 || saved != 1000 || getgid() != 1000 || getegid() != 1000)
		return note(FAIL, "the user is %u/%u/%u and the group %u", real, effective, saved, getgid());
	return note(PASS, "user and group 1000");
}

static int shm_id, sem_id, sysv_made;
static char *shm_memory;
static int setup_sysv(void) {
	shm_id = shmget(IPC_PRIVATE, 8192, IPC_CREAT | 0666);
	if(shm_id < 0)
		return note(SKIP, "shmget: %s", strerror(errno));
	shm_memory = shmat(shm_id, NULL, 0);
	sem_id = semget(IPC_PRIVATE, 1, IPC_CREAT | 0666);
	if(shm_memory == (void *)-1 || sem_id < 0 || semctl(sem_id, 0, SETVAL, 5) != 0)
		return note(FAIL, "System V objects: %s", strerror(errno));
	fill(shm_memory, 8192);
	undo_child = fork();
	if(undo_child == 0) {
		struct sembuf add = {0, 1, SEM_UNDO};
		if(semop(sem_id, &add, 1) != 0)
			_exit(1);
		for(;;)
			pause();
	}
	long end = milliseconds(CLOCK_MONOTONIC) + 3000;
	while(semctl(sem_id, 0, GETVAL) != 6 && milliseconds(CLOCK_MONOTONIC) < end)
		sleep_ms(10);
	sysv_made = 1;
	return semctl(sem_id, 0, GETVAL) == 6 ? PASS : note(FAIL, "the child's semop did not add");
}

static int verify_sysv(void) {
	struct shmid_ds segment;
	if(shmctl(shm_id, IPC_STAT, &segment) != 0 || segment.shm_segsz != 8192 || segment.shm_nattch != 2)
		return note(FAIL, "segment %d has %lu attached and %lu bytes, the parent and its child, and 8192", shm_id,
		            (unsigned long)segment.shm_nattch, (unsigned long)segment.shm_segsz);
	if(differs((uint32_t *)shm_memory, 8192 / 4, 0) >= 0)
		return note(FAIL, "the segment's content differs");
	int value = semctl(sem_id, 0, GETVAL);
	if(value != 6)
		return note(FAIL, "semaphore set %d holds %d, not 6", sem_id, value);
	return note(PASS, "segment %d and semaphore set %d with the value 6", shm_id, sem_id);
}

// TCP and UDP on the loopback.
static int tcp_left_out;
static int tcp_listener, tcp_client, tcp_server, tcp_waiting, udp;
static in_port_t tcp_port, tcp_client_port, udp_port;

static in_port_t port_of(int fd) {
	struct sockaddr_in at;
	socklen_t size = sizeof(at);
	return getsockname(fd, (struct sockaddr *)&at, &size) == 0 ? at.sin_port : 0;
}

// A TCP client connected to the loopback listener, `text` sent.
static int tcp_connect_to_listener(const char *text) {
	struct sockaddr_in at = {.sin_family = AF_INET, .sin_port = tcp_port, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
	int client = socket(AF_INET, SOCK_STREAM, 0);
	if(client < 0 || connect(client, (struct sockaddr *)&at, sizeof(at)) != 0 || (text && !writes(client, text))) {
		if(client >= 0)
			close(client);
		return -1;
	}
	return client;
}

static int setup_tcp(void) {
	struct sockaddr_in at = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
	int on = 1;
	tcp_listener = socket(AF_INET, SOCK_STREAM, 0);
	setsockopt(tcp_listener, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on));
	if(tcp_listener < 0 || bind(tcp_listener, (struct sockaddr *)&at, sizeof(at)) != 0 || listen(tcp_listener, 4) != 0)
		return note(FAIL, "the TCP listener: %s", strerror(errno));
	tcp_port = port_of(tcp_listener);
	tcp_client = tcp_connect_to_listener(NULL);
	tcp_client_port = port_of(tcp_client);
	tcp_server = accept(tcp_listener, NULL, NULL);
	if(tcp_client < 0 || tcp_server < 0)
		return note(FAIL, "the loopback connection: %s", strerror(errno));
	if(!writes(tcp_client, "tcp-client-to-server") || !writes(tcp_server, "tcp-server-to-client"))
		return note(FAIL, "write: %s", strerror(errno));
	tcp_waiting = tcp_connect_to_listener("tcp-waiting-bytes");
	return tcp_waiting >= 0 ? PASS : note(FAIL, "the waiting connection: %s", strerror(errno));
}

// The tcp item's setup, which --no-tcp leaves out.
static int setup_tcp_item(void) {
	if(tcp_left_out)
		return note(SKIP, "left out by --no-tcp");
	return setup_tcp();
}

static int verify_tcp(void) {
	if(port_of(tcp_listener) != tcp_port || port_of(tcp_client) != tcp_client_port)
		return note(FAIL, "the ports are %u and %u, not %u and %u", ntohs(port_of(tcp_listener)), ntohs(port_of(tcp_client)),
		            ntohs(tcp_port), ntohs(tcp_client_port));
	if(!reads(tcp_server, "tcp-client-to-server") || !reads(tcp_client, "tcp-server-to-client"))
		return note(FAIL, "the unread bytes of the loopback connection differ");
	if(!writes(tcp_client, "tcp-client-to-server") || !writes(tcp_server, "tcp-server-to-client"))
		return note(FAIL, "the loopback connection takes no write after the restore: %s", strerror(errno));
	struct pollfd ready = {tcp_listener, POLLIN, 0};
	if(poll(&ready, 1, 3000) != 1)
		return note(FAIL, "no connection waits at the TCP listener");
	int accepted = accept(tcp_listener, NULL, NULL);
	if(accepted < 0 || !reads(accepted, "tcp-waiting-bytes")) {
		if(accepted >= 0)
			close(accepted);
		return note(FAIL, "the connection that waited has other bytes");
	}
	close(accepted);
	close(tcp_waiting);
	tcp_waiting = tcp_connect_to_listener("tcp-waiting-bytes");
	return tcp_waiting >= 0 ? note(PASS, "a listener at port %u, a connection with bytes unread both ways, one that waited", ntohs(tcp_port))
	                        : note(FAIL, "a new waiting connection: %s", strerror(errno));
}

static int setup_udp(void) {
	struct sockaddr_in at = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
	udp = socket(AF_INET, SOCK_DGRAM, 0);
	if(udp < 0 || bind(udp, (struct sockaddr *)&at, sizeof(at)) != 0)
		return note(FAIL, "the UDP socket: %s", strerror(errno));
	udp_port = port_of(udp);
	return PASS;
}

static int verify_udp(void) {
	struct sockaddr_in me = {.sin_family = AF_INET, .sin_port = udp_port, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
	char buffer[16];
	if(port_of(udp) != udp_port)
		return note(FAIL, "the UDP port is %u, not %u", ntohs(port_of(udp)), ntohs(udp_port));
	if(sendto(udp, "udp-ping", 8, 0, (struct sockaddr *)&me, sizeof(me)) != 8)
		return note(FAIL, "sendto: %s", strerror(errno));
	struct pollfd ready = {udp, POLLIN, 0};
	if(poll(&ready, 1, 2000) != 1 || recv(udp, buffer, sizeof(buffer), 0) != 8 || memcmp(buffer, "udp-ping", 8) != 0)
		return note(FAIL, "a datagram sent to the socket does not come back to it");
	return note(PASS, "a socket at port %u that sends and receives", ntohs(udp_port));
}

// A pair of pseudo-terminals.
static int pty_master, pty_slave;
static char pty_name[64];
static int setup_pty(void) {
	pty_master = posix_openpt(O_RDWR | O_NOCTTY);
	if(pty_master < 0 || grantpt(pty_master) != 0 || unlockpt(pty_master) != 0 || ptsname_r(pty_master, pty_name, sizeof(pty_name)) != 0)
		return note(SKIP, "no pseudo-terminal: %s", strerror(errno));
	pty_slave = open(pty_name, O_RDWR | O_NOCTTY);
	struct winsize size = {.ws_row = 31, .ws_col = 97};
	if(pty_slave < 0 || ioctl(pty_slave, TIOCSWINSZ, &size) != 0 || !writes(pty_master, "typed-input\n"))
		return note(FAIL, "the pseudo-terminal pair: %s", strerror(errno));
	return PASS;
}

static int verify_pty(void) {
	char name[64];
	struct winsize size;
	if(ptsname_r(pty_master, name, sizeof(name)) != 0 || strcmp(name, pty_name) != 0)
		return note(FAIL, "the other side is %s, not %s", name, pty_name);
	if(ioctl(pty_slave, TIOCGWINSZ, &size) != 0 || size.ws_row != 31 || size.ws_col != 97)
		return note(FAIL, "the window is %ux%u, not 31x97", size.ws_row, size.ws_col);
	if(!reads(pty_slave, "typed-input\n") || !reads(pty_master, "typed-input\r\n"))
		return note(FAIL, "the unread input and its echo are not what was typed");
	writes(pty_master, "typed-input\n");
	return note(PASS, "%s, a window of 31x97, input waiting for the slave and its echo for the master", pty_name);
}

// A descriptor sent and not yet received.
static int flight[2], flight_writer;
static int send_descriptor(int carried) {
	char byte = 'f';
	struct iovec chunk = {&byte, 1};
	union {
		struct cmsghdr header;
		char space[CMSG_SPACE(sizeof(int))];
	} control;
	memset(&control, 0, sizeof(control));
	struct msghdr message = {.msg_iov = &chunk, .msg_iovlen = 1, .msg_control = control.space, .msg_controllen = sizeof(control.space)};
	struct cmsghdr *header = CMSG_FIRSTHDR(&message);
	header->cmsg_level = SOL_SOCKET;
	header->cmsg_type = SCM_RIGHTS;
	header->cmsg_len = CMSG_LEN(sizeof(int));
	memcpy(CMSG_DATA(header), &carried, sizeof(int));
	return sendmsg(flight[0], &message, 0) == 1 ? 0 : -1;
}

static int receive_descriptor(void) {
	char byte;
	struct iovec chunk = {&byte, 1};
	union {
		struct cmsghdr header;
		char space[CMSG_SPACE(sizeof(int))];
	} control;
	struct msghdr message = {.msg_iov = &chunk, .msg_iovlen = 1, .msg_control = control.space, .msg_controllen = sizeof(control.space)};
	struct pollfd ready = {flight[1], POLLIN, 0};
	if(poll(&ready, 1, 3000) != 1 || recvmsg(flight[1], &message, 0) != 1)
		return -1;
	struct cmsghdr *header = CMSG_FIRSTHDR(&message);
	int received = -1;
	if(header && header->cmsg_level == SOL_SOCKET && header->cmsg_type == SCM_RIGHTS)
		memcpy(&received, CMSG_DATA(header), sizeof(int));
	return received;
}

static int setup_in_flight(void) {
	int carried[2];
	if(socketpair(AF_UNIX, SOCK_STREAM, 0, flight) != 0 || pipe(carried) != 0 || !writes(carried[1], "in-flight-pipe"))
		return note(FAIL, "the pair: %s", strerror(errno));
	if(send_descriptor(carried[0]) != 0)
		return note(FAIL, "sendmsg: %s", strerror(errno));
	// No process holds the read end now: the queue does. The write end stays,
	// to give the next check its bytes.
	close(carried[0]);
	flight_writer = carried[1];
	return PASS;
}

static int verify_in_flight(void) {
	int received = receive_descriptor();
	if(received < 0 || !reads(received, "in-flight-pipe"))
		return note(FAIL, "the descriptor that was in flight is not a pipe with the bytes");
	writes(flight_writer, "in-flight-pipe");
	int again = send_descriptor(received);
	close(received);
	return again == 0 ? note(PASS, "a pipe sent on a Unix socket and not received, with its bytes")
	                  : note(FAIL, "the descriptor cannot be sent again: %s", strerror(errno));
}

// The largest gaps since the last check, which a restore after a wait of 10
// s shows: the real-time clock moves by the wait and the others do not.
static int verify_clocks(void) {
	long monotonic = atomic_exchange(&gap_monotonic_ms, 0), boottime = atomic_exchange(&gap_boottime_ms, 0);
	long real = atomic_exchange(&gap_realtime_ms, 0);
	if(monotonic >= 3000 || boottime >= 3000)
		return note(FAIL, "the clocks moved: monotonic %ld ms, boottime %ld ms, real %ld ms", monotonic, boottime, real);
	return note(PASS, "largest gap: monotonic %ld ms, boottime %ld ms, real %ld ms", monotonic, boottime, real);
}

// Connections of the container with the outside, which the case or the lab
// test makes or answers.
static atomic_long served_ticks, served_connections, served_errors;
static atomic_long outside_sent, outside_errors;
static int serve_port;
static const char *outside_address;
static int outside_port;

static void *serve_connection(void *argument) {
	int fd = (int)(intptr_t)argument;
	char head[] = "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\n";
	atomic_fetch_add(&served_connections, 1);
	if(write(fd, head, sizeof(head) - 1) != (ssize_t)sizeof(head) - 1)
		atomic_fetch_add(&served_errors, 1);
	for(long tick = 1;; tick++) {
		char line[48];
		int size = snprintf(line, sizeof(line), "tick %ld\n", tick);
		if(write(fd, line, (size_t)size) != size) {
			atomic_fetch_add(&served_errors, 1);
			break;
		}
		atomic_fetch_add(&served_ticks, 1);
		sleep_ms(200);
	}
	close(fd);
	return NULL;
}

static void *serve_worker(void *unused) {
	(void)unused;
	int listening = socket(AF_INET, SOCK_STREAM, 0), on = 1;
	struct sockaddr_in at = {.sin_family = AF_INET, .sin_port = htons((uint16_t)serve_port), .sin_addr.s_addr = htonl(INADDR_ANY)};
	setsockopt(listening, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on));
	if(listening < 0 || bind(listening, (struct sockaddr *)&at, sizeof(at)) != 0 || listen(listening, 4) != 0) {
		say("probe: serve: no listener at port %d: %s", serve_port, strerror(errno));
		return NULL;
	}
	for(;;) {
		int fd = accept(listening, NULL, NULL);
		pthread_t thread;
		if(fd >= 0 && pthread_create(&thread, NULL, serve_connection, (void *)(intptr_t)fd) == 0)
			pthread_detach(thread);
	}
}

static void *outside_worker(void *unused) {
	(void)unused;
	struct sockaddr_in at = {.sin_family = AF_INET, .sin_port = htons((uint16_t)outside_port)};
	int fd = -1;
	inet_pton(AF_INET, outside_address, &at.sin_addr);
	for(int tries = 0; tries < 60 && fd < 0; tries++) {
		fd = socket(AF_INET, SOCK_STREAM, 0);
		if(connect(fd, (struct sockaddr *)&at, sizeof(at)) != 0) {
			close(fd);
			fd = -1;
			sleep_ms(500);
		}
	}
	for(long number = 1; fd >= 0; number++) {
		char line[48];
		int size = snprintf(line, sizeof(line), "out %ld\n", number);
		if(write(fd, line, (size_t)size) != size)
			atomic_fetch_add(&outside_errors, 1);
		else
			atomic_fetch_add(&outside_sent, 1);
		sleep_ms(200);
	}
	atomic_fetch_add(&outside_errors, 1);
	return NULL;
}

static int setup_serve(void) {
	pthread_t thread;
	if(serve_port == 0)
		return note(SKIP, "no --serve PORT given");
	return pthread_create(&thread, NULL, serve_worker, NULL) == 0 ? PASS : note(FAIL, "the serving thread: %s", strerror(errno));
}

// Whether `counter` rises by at least 3 in a second while `errors` stays.
static int goes_on(atomic_long *counter, atomic_long *errors, long *sent) {
	long before = atomic_load(counter), failed = atomic_load(errors);
	sleep_ms(1000);
	*sent = atomic_load(counter) - before;
	return *sent >= 3 && atomic_load(errors) == failed;
}

static int verify_serve(void) {
	long sent;
	if(serve_port == 0)
		return note(SKIP, "no --serve PORT given");
	if(atomic_load(&served_connections) == 0)
		return note(SKIP, "no client has connected to port %d", serve_port);
	if(!goes_on(&served_ticks, &served_errors, &sent))
		return note(FAIL, "the stream to the client at port %d sent %ld lines in a second, with %ld errors", serve_port, sent,
		            atomic_load(&served_errors));
	return note(PASS, "%ld lines in a second to %ld clients, no error", sent, atomic_load(&served_connections));
}

static int setup_outside(void) {
	pthread_t thread;
	if(!outside_address)
		return note(SKIP, "no --outside ADDRESS PORT given");
	return pthread_create(&thread, NULL, outside_worker, NULL) == 0 ? PASS : note(FAIL, "the connecting thread: %s", strerror(errno));
}

static int verify_outside(void) {
	long sent;
	if(!outside_address)
		return note(SKIP, "no --outside ADDRESS PORT given");
	if(!goes_on(&outside_sent, &outside_errors, &sent))
		return note(FAIL, "the connection to %s:%d sent %ld lines in a second, with %ld errors", outside_address, outside_port, sent,
		            atomic_load(&outside_errors));
	return note(PASS, "%ld lines in a second to %s:%d, no error", sent, outside_address, outside_port);
}

struct item {
	const char *name;
	int (*setup)(void);
	int (*verify)(void);
};

// In the order they are made: the threads first, then the change of user,
// which every process made after it has too (one that is not root may not
// signal a root process, so no child may be older), and the filter, which
// every thread of the process takes with TSYNC, last.
static const struct item ITEMS[] = {
	{"threads", setup_threads, verify_threads},
	{"credentials", setup_credentials, verify_credentials},
	{"memory-pattern", setup_pattern, verify_pattern},
	{"memory-fork", setup_fork, verify_fork},
	{"memory-shared", NULL, verify_shared},
	{"memory-memfd", setup_memfd, verify_memfd},
	{"memory-private-file", setup_private_file, verify_private_file},
	{"memory-shared-file", setup_shared_file, verify_shared_file},
	{"numbers", setup_numbers, verify_numbers},
	{"children", setup_children, verify_children},
	{"groups", setup_groups, verify_groups},
	{"pipe", setup_pipe, verify_pipe},
	{"unix-stream", setup_stream, verify_stream},
	{"unix-seqpacket", setup_seqpacket, verify_seqpacket},
	{"unix-datagram", setup_datagram, verify_datagram},
	{"unix-listener", setup_listener, verify_listener},
	{"eventfd", setup_eventfd, verify_eventfd},
	{"timerfd", setup_timerfd, verify_timerfd},
	{"signalfd", setup_signalfd, verify_signalfd},
	{"pidfd", setup_pidfd, verify_pidfd},
	{"inotify", setup_inotify, verify_inotify},
	{"handlers", setup_handlers, verify_handlers},
	{"timers", setup_timers, verify_timers},
	{"deleted-file", setup_deleted, verify_deleted},
	{"locks", setup_locks, verify_locks},
	{"proc-file", setup_proc_file, verify_proc_file},
	{"settings", setup_settings, verify_settings},
	{"sysv", setup_sysv, verify_sysv},
	{"tcp", setup_tcp_item, verify_tcp},
	{"udp", setup_udp, verify_udp},
	{"pty", setup_pty, verify_pty},
	{"in-flight", setup_in_flight, verify_in_flight},
	{"serve", setup_serve, verify_serve},
	{"outside", setup_outside, verify_outside},
	{"seccomp", setup_seccomp, verify_seccomp},
	{"clocks", NULL, verify_clocks},
};
#define ITEM_COUNT (sizeof(ITEMS) / sizeof(ITEMS[0]))

static int setup_outcome[ITEM_COUNT];
static char setup_detail[ITEM_COUNT][DETAIL_SIZE];
static int commands[2];

static void on_command(int number) {
	char command = number == SIGUSR1 ? 'V' : 'T';
	if(write(commands[1], &command, 1) < 0)
		return;
}

// Makes each thing; one that cannot be made says why and is not checked.
static int make_all(void) {
	int made = 0;
	for(size_t i = 0; i < ITEM_COUNT; i++) {
		if(ITEMS[i].setup) {
			setup_outcome[i] = ITEMS[i].setup();
			memcpy(setup_detail[i], detail, DETAIL_SIZE);
		}
		if(setup_outcome[i] == FAIL)
			say("probe: FAIL %s: setting it up: %s", ITEMS[i].name, setup_detail[i]);
		made += setup_outcome[i] == PASS;
	}
	return made;
}

static void check_all(long round) {
	int counts[3] = {0, 0, 0};
	for(size_t i = 0; i < ITEM_COUNT; i++) {
		int outcome;
		if(setup_outcome[i] != PASS && ITEMS[i].setup) {
			outcome = setup_outcome[i] == SKIP ? SKIP : FAIL;
			memcpy(detail, setup_detail[i], DETAIL_SIZE);
		} else {
			outcome = ITEMS[i].verify();
		}
		counts[outcome]++;
		say("probe: %s %s: %s", WORDS[outcome], ITEMS[i].name, detail);
	}
	say("probe: round %ld: %d passed, %d failed, %d skipped", round, counts[PASS], counts[FAIL], counts[SKIP]);
}

// Ends the threads and children, and says what that showed: every thread
// ends and is joined (its clear-child address works), the zombie's status is
// seven, and the semaphore gives back what its child's undo entry took.
static int finish(void) {
	int failed = 0;
	atomic_store(&quit, 1);
	atomic_fetch_add(&futex_word, 1);
	syscall(SYS_futex, &futex_word, FUTEX_WAKE_PRIVATE, 1, NULL, NULL, 0);
	pthread_kill(workers[1].thread, SIGUSR2);
	pthread_kill(workers[2].thread, SIGUSR2);
	uint64_t one = 1;
	if(write(epoll_wake, &one, sizeof(one)) < 0)
		failed++;
	int joined = 0;
	for(int i = 0; i < WORKERS; i++) {
		struct timespec limit;
		clock_gettime(CLOCK_REALTIME, &limit);
		limit.tv_sec += 5;
		joined += pthread_timedjoin_np(workers[i].thread, NULL, &limit) == 0;
	}
	say("probe: %s threads-exit: %d of %d threads ended and were joined", joined == WORKERS ? "PASS" : "FAIL", joined, WORKERS);
	failed += joined != WORKERS;
	int status = 0;
	int reaped = waitpid(zombie, &status, 0) == zombie && WIFEXITED(status) && WEXITSTATUS(status) == 7;
	say("probe: %s zombie-exit: the child that ended gives status 7 to wait", reaped ? "PASS" : "FAIL");
	failed += !reaped;
	if(sysv_made) {
		kill(undo_child, SIGKILL);
		waitpid(undo_child, NULL, 0);
		int value = semctl(sem_id, 0, GETVAL);
		say("probe: %s sysv-undo: the semaphore holds %d after the child with an undo entry ended, 5 expected",
		    value == 5 ? "PASS" : "FAIL", value);
		failed += value != 5;
		shmctl(shm_id, IPC_RMID, NULL);
		semctl(sem_id, 0, IPC_RMID);
	}
	pid_t others[] = {stopped, orphan, session_child, forked_child};
	for(size_t i = 0; i < sizeof(others) / sizeof(others[0]); i++) {
		kill(others[i], SIGKILL);
		waitpid(others[i], NULL, 0);
	}
	return failed;
}

static int run(int argc, char **argv) {
	if(argc < 1)
		return 2;
	folder = argv[0];
	for(int i = 1; i < argc; i++) {
		if(!strcmp(argv[i], "--serve") && i + 1 < argc) {
			serve_port = atoi(argv[++i]);
		} else if(!strcmp(argv[i], "--outside") && i + 2 < argc) {
			outside_address = argv[++i];
			outside_port = atoi(argv[++i]);
		} else if(!strcmp(argv[i], "--no-tcp")) {
			tcp_left_out = 1;
		} else {
			fprintf(stderr, "checkpoint-probe: %s is not an option of run\n", argv[i]);
			return 2;
		}
	}
	if(pipe(commands) != 0)
		return 1;
	umask(0);
	// So that the files of the folder can be made by the user the probe changes to.
	chmod(folder, 01777);
	int made = make_all();
	// After the children are made, which would otherwise inherit them.
	struct sigaction command = {.sa_handler = on_command, .sa_flags = SA_RESTART};
	sigaction(SIGUSR1, &command, NULL);
	sigaction(SIGTERM, &command, NULL);
	sigaction(SIGINT, &command, NULL);
	say("probe: ready: %d of %zu items made, process %d", made, ITEM_COUNT, (int)getpid());
	long round = 0;
	char byte;
	while(read(commands[0], &byte, 1) == 1) {
		if(byte == 'V')
			check_all(++round);
		else
			break;
	}
	int failed = finish();
	say("probe: finished: %d failed", failed);
	return failed != 0;
}

// Memory that moves with mremap: a part of a range of addresses that only
// the moves use, from one part to the next, so that a place is used again
// only after minutes.
#define MOVED_BYTES (64 * 4096ul)
#define MOVED_PLACES 1024ul
static char *move_range;
static size_t moved_to;

// Takes the range, and makes the memory in its first part.
static int start_moving(void) {
	move_range = mmap(NULL, MOVED_BYTES * MOVED_PLACES, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
	if(move_range == MAP_FAILED || mprotect(move_range, MOVED_BYTES, PROT_READ | PROT_WRITE) != 0)
		return -1;
	fill(move_range, MOVED_BYTES);
	return 0;
}

// Checks the memory and moves it on. Says once that it is not whole, and
// then lets it be.
static void move_memory(void) {
	if(moved_to == MOVED_PLACES)
		return;
	size_t next = (moved_to + 1) % MOVED_PLACES;
	char *from = move_range + moved_to * MOVED_BYTES, *to = move_range + next * MOVED_BYTES;
	long wrong = differs((const uint32_t *)from, MOVED_BYTES / 4, 0);
	if(wrong >= 0 || mremap(from, MOVED_BYTES, MOVED_BYTES, MREMAP_MAYMOVE | MREMAP_FIXED, to) != to) {
		say("writer: moved memory is not whole: %s, word %ld", wrong < 0 ? strerror(errno) : "changed", wrong);
		moved_to = MOVED_PLACES;
		return;
	}
	moved_to = next;
}

// Takes `mib` MiB, touches every page and goes on writing: one page every 2
// ms, each a different one, with other memory moved now and then.
static int write_memory(const char *mib) {
	size_t pages = (size_t)atol(mib) * 256;
	char *memory = mmap(NULL, pages * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	if(pages == 0 || memory == MAP_FAILED || start_moving() != 0) {
		fprintf(stderr, "checkpoint-probe: no %s MiB of memory\n", mib);
		return 1;
	}
	for(size_t page = 0; page < pages; page++)
		memory[page * 4096] = (char)page;
	say("writer: ready %s MiB", mib);
	for(size_t page = 0, step = 7919 % pages, turn = 1;; page = (page + step) % pages, turn++) {
		memory[page * 4096 + 1]++;
		if(turn % 100 == 0)
			move_memory();
		sleep_ms(2);
	}
}

// Holds one thing a checkpoint refuses, and says so.
static int hold(const char *kind, const char *where) {
	folder = where;
	if(!strcmp(kind, "lock")) {
		int fd = open(path_in("held-lock"), O_RDWR | O_CREAT, 0666);
		if(fd < 0 || flock(fd, LOCK_EX) != 0) {
			fprintf(stderr, "checkpoint-probe: no lock: %s\n", strerror(errno));
			return 1;
		}
	} else if(!strcmp(kind, "tcp")) {
		if(setup_tcp() != PASS) {
			fprintf(stderr, "checkpoint-probe: no connection: %s\n", detail);
			return 1;
		}
	} else if(!strcmp(kind, "ping")) {
		int fd = socket(AF_INET, SOCK_RAW, IPPROTO_ICMP);
		if(fd < 0)
			fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP);
		if(fd < 0) {
			fprintf(stderr, "checkpoint-probe: no raw or ICMP socket: %s\n", strerror(errno));
			return 3;
		}
	} else if(!strcmp(kind, "replaced")) {
		// As a program replaces a database that another still has mapped.
		if(setup_shared_file() != PASS) {
			fprintf(stderr, "checkpoint-probe: no mapping: %s\n", detail);
			return 1;
		}
		int fd = open(path_in("newer-map"), O_RDWR | O_CREAT | O_TRUNC, 0666);
		if(fd < 0 || rename(path_in("newer-map"), path_in("shared-map")) != 0) {
			fprintf(stderr, "checkpoint-probe: no other file: %s\n", strerror(errno));
			return 1;
		}
		close(fd);
	} else {
		fprintf(stderr, "checkpoint-probe: hold lock, tcp, ping or replaced\n");
		return 2;
	}
	say("hold: %s ready", kind);
	for(;;)
		pause();
}

int main(int argc, char **argv) {
	setvbuf(stdout, NULL, _IOLBF, 0);
	if(argc >= 3 && !strcmp(argv[1], "run"))
		return run(argc - 2, argv + 2);
	if(argc == 3 && !strcmp(argv[1], "write"))
		return write_memory(argv[2]);
	if(argc == 4 && !strcmp(argv[1], "hold"))
		return hold(argv[2], argv[3]);
	fprintf(stderr,
	        "usage: checkpoint-probe run DIR [--serve PORT] [--outside ADDRESS PORT] [--no-tcp]\n"
	        "       checkpoint-probe write MIB\n"
	        "       checkpoint-probe hold lock|tcp|ping|replaced DIR\n");
	return 2;
}
