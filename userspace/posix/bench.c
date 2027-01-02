// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The POSIX benchmarks of `ob bench`: one C program, built for Radix on
// mlibc (Spark runs it with --posix) and for Linux with the host's C
// compiler and C library (linux-bench runs it), so both sides make the
// same calls through their C libraries. Each benchmark prints a line in
// the format of the others,
//
//     BENCH name=<name> ns=<nanoseconds per operation> iterations=<count>
//
// and the program prints "posix-bench: done" at the end. It pins itself
// to the first CPU it may run on. With --exit it exits at once: the
// program the exec benchmark runs. With --disk <device> it also reads
// and writes that disk, with nothing cached between (the disk
// benchmarks), and with --nvme <device> that NVMe disk; `ob bench` gives
// both systems the same virtio disk and NVMe disk, files on the host.
// With --disc <device> it reads the disc in that optical drive, a file on
// the host too, in a DVD drive on each system's AHCI controller.
// With --btrfs <directory> it reads, makes and removes files in that
// directory, where `ob bench` has each system mount the same Btrfs disk.
// With --network it also times TCP and UDP over the loopback interface
// (127.0.0.1), which Radix's Spark lets it reach and linux-bench brings
// up on Linux. With --git <program> it times `git status` in a
// repository it makes in /tmp, with that git: the same release on both,
// built for each (ADR 0294). With --scaling it runs nothing but the
// open/close scaling benchmark (`scaling`), for `ob bench --scaling`.
// With --containers <directory>, on Radix only, it runs nothing but the
// container rows `ct_` (`containers`), as alice on a machine with Podman
// installed: `ob bench` boots one for them, and no Spark boot of the
// others' runs them.

#include <arpa/inet.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <semaphore.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef __linux__
#include <linux/dm-ioctl.h>
#include <sys/epoll.h>
#else
#include <sys/event.h>
#endif
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static uint64_t now_ns(void) {
	struct timespec ts;
	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (uint64_t)ts.tv_sec * 1000000000u + (uint64_t)ts.tv_nsec;
}

// The kernel events `ob bench` counts per operation, which Radix's
// /processes/stat lists one a line ("ipis: 12"); Linux's /proc/stat has
// none of them.
static const char *const event_names[] = {"switches", "timer_writes", "ipis", "halts", "polls"};
#define EVENTS (sizeof(event_names) / sizeof(event_names[0]))

// The CPU the benchmarks run on (`main` pins them to it).
static int home_cpu;

// What the kernel says at a moment: its events, and how long the
// benchmarks' CPU and the others had been idle (Radix's per-CPU lines,
// "cpu1: user_ns=... idle_ns=..."), and how many others there are.
struct kernel_state {
	uint64_t events[EVENTS];
	uint64_t idle_here, idle_elsewhere;
	unsigned others;
};

// Where the kernel's counts are, on each system.
#ifdef __radix__
#define KERNEL_STAT "/processes/stat"
#else
#define KERNEL_STAT "/proc/stat"
#endif

// Reads the kernel's state; false if KERNEL_STAT lacks an event.
static int read_events(struct kernel_state *state) {
	memset(state, 0, sizeof(*state));
	FILE *file = fopen(KERNEL_STAT, "r");
	if(!file)
		return 0;
	char line[256];
	unsigned found = 0;
	while(fgets(line, sizeof(line), file)) {
		for(size_t i = 0; i < EVENTS; i++) {
			size_t length = strlen(event_names[i]);
			if(!strncmp(line, event_names[i], length) && line[length] == ':') {
				state->events[i] = strtoull(line + length + 1, NULL, 10);
				found |= 1u << i;
			}
		}
		int cpu;
		const char *idle = strstr(line, " idle_ns=");
		if(sscanf(line, "cpu%d:", &cpu) == 1 && idle) {
			uint64_t ns = strtoull(idle + strlen(" idle_ns="), NULL, 10);
			if(cpu == home_cpu) {
				state->idle_here = ns;
			} else {
				state->idle_elsewhere += ns;
				state->others++;
			}
		}
	}
	fclose(file);
	return found == (1u << EVENTS) - 1;
}

// When a benchmark started, and the kernel's state then.
struct mark {
	uint64_t ns;
	struct kernel_state kernel;
	int counted;
};

// On Radix, Spark copies what the program prints to the kernel log,
// which draws it on the console: a pause before each benchmark lets the
// drawing of what the ones before it printed end before it starts, so
// that its instruction count leaves that drawing out.
static void settle(void) {
	fflush(stdout);
	struct timespec pause = {.tv_sec = 0, .tv_nsec = 100 * 1000 * 1000};
	while(nanosleep(&pause, &pause) != 0 && errno == EINTR) {}
}

// Marks the moment a benchmark starts timing, with no pause before it.
static struct mark mark_now(void) {
	struct mark mark;
	mark.counted = read_events(&mark.kernel);
	mark.ns = now_ns();
	return mark;
}

static struct mark start(void) {
	settle();
	return mark_now();
}

// Prints the time per operation since `started`, and on Radix the
// kernel's events since then as a BENCHCOUNT line, which ob bench divides
// by the rounds, with how long the benchmarks' CPU sat idle and how long
// the other CPUs worked meanwhile. `held` is time the benchmark measured
// itself spending on purpose between operations, which the time per
// operation leaves out.
static void report_less(const char *name, struct mark started, uint64_t count, uint64_t held) {
	uint64_t elapsed = now_ns() - started.ns;
	double ns = (double)(elapsed > held ? elapsed - held : 0) / (double)count;
	// A time under 10 ns, as a clock row's fraction of a nanosecond, gets
	// four decimals: at two, a cycle of 0.195 ns prints as 0.19 or 0.20,
	// 5% apart, and the lab holds the two systems' clocks to 3%.
	printf("BENCH name=%s ns=%.*f iterations=%llu\n", name, ns < 10 ? 4 : 2, ns,
	       (unsigned long long)count);
	struct kernel_state now;
	if(started.counted && read_events(&now)) {
		printf("BENCHCOUNT group=%s rounds=%llu", name, (unsigned long long)count);
		for(size_t i = 0; i < EVENTS; i++)
			printf(" %s=%llu", event_names[i],
			       (unsigned long long)(now.events[i] - started.kernel.events[i]));
		uint64_t idle_elsewhere = now.idle_elsewhere - started.kernel.idle_elsewhere;
		uint64_t elsewhere = (uint64_t)now.others * elapsed;
		printf(" idle_here_ns=%llu busy_elsewhere_ns=%llu\n",
		       (unsigned long long)(now.idle_here - started.kernel.idle_here),
		       (unsigned long long)(elsewhere > idle_elsewhere ? elsewhere - idle_elsewhere : 0));
	}
	fflush(stdout);
}

static void report(const char *name, struct mark started, uint64_t count) {
	report_less(name, started, count, 0);
}

static void fail(const char *what) {
	printf("posix-bench: %s failed: %s\n", what, strerror(errno));
	fflush(stdout);
	exit(1);
}

// The CPUs this process may run on, in order; returns how many.
static int allowed_cpus(int *cpus, int most) {
	cpu_set_t set;
	CPU_ZERO(&set);
	if(sched_getaffinity(0, sizeof(set), &set) != 0)
		fail("sched_getaffinity");
	int count = 0;
	for(int cpu = 0; cpu < CPU_SETSIZE && count < most; cpu++)
		if(CPU_ISSET(cpu, &set))
			cpus[count++] = cpu;
	return count;
}

// Pins the calling thread to `cpu`.
static void pin(int cpu) {
	cpu_set_t set;
	CPU_ZERO(&set);
	CPU_SET(cpu, &set);
	if(sched_setaffinity(0, sizeof(set), &set) != 0)
		fail("sched_setaffinity");
}

// A child that exits at once, and the wait for it.
static void fork_wait(uint64_t rounds) {
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		pid_t child = fork();
		if(child < 0)
			fail("fork");
		if(child == 0)
			_exit(0);
		int status;
		if(waitpid(child, &status, 0) != child || !WIFEXITED(status))
			fail("waitpid");
	}
	report("posix_fork_wait", started, rounds);
}

// A child that runs this program with --exit, and the wait for it.
static void fork_exec_wait(const char *self, uint64_t rounds) {
	char *const argv[] = {(char *)self, "--exit", NULL};
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		pid_t child = fork();
		if(child < 0)
			fail("fork");
		if(child == 0) {
			execv(self, argv);
			_exit(127);
		}
		int status;
		if(waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status))
			fail("exec");
	}
	report("posix_fork_exec_wait", started, rounds);
}

// What a pipe carries per write, and in all.
#define PIPE_CHUNK (64 * 1024)
#define PIPE_TOTAL (256u * 1024 * 1024)
// Where the throughput rows' buffers start: on a page, as the kernel's
// pipe and socket buffers do. The kernel copies a long run backward when
// its destination is a little ahead of its source within a page (Zen's 4K
// aliasing, ADR 0774), and QEMU counts each byte `rep movsb` moves as an
// instruction, so a buffer that other data moved within its page changed
// the rows' instruction counts by a third.
#define PIPE_ALIGN 4096

// A child writes PIPE_TOTAL bytes into a pipe, PIPE_CHUNK at a time, and
// this process reads them, both on this CPU: the time per MiB.
static void pipe_throughput(void) {
	static _Alignas(PIPE_ALIGN) char buffer[PIPE_CHUNK];
	int fds[2];
	if(pipe(fds) != 0)
		fail("pipe");
	struct mark started = start();
	pid_t child = fork();
	if(child < 0)
		fail("fork");
	if(child == 0) {
		close(fds[0]);
		memset(buffer, 'x', sizeof(buffer));
		for(size_t sent = 0; sent < PIPE_TOTAL; sent += PIPE_CHUNK)
			for(size_t done = 0; done < PIPE_CHUNK;) {
				ssize_t n = write(fds[1], buffer + done, PIPE_CHUNK - done);
				if(n <= 0)
					_exit(1);
				done += (size_t)n;
			}
		_exit(0);
	}
	close(fds[1]);
	size_t got = 0;
	for(;;) {
		ssize_t n = read(fds[0], buffer, sizeof(buffer));
		if(n < 0)
			fail("read");
		if(n == 0)
			break;
		got += (size_t)n;
	}
	int status;
	if(waitpid(child, &status, 0) != child || got != PIPE_TOTAL)
		fail("the pipe's writer");
	report("posix_pipe_mib", started, PIPE_TOTAL >> 20);
	close(fds[0]);
}

static volatile sig_atomic_t caught;

static void on_signal(int signal) {
	(void)signal;
	caught++;
}

// A signal this process sends itself, its handler and the return from
// it.
static void signal_delivery(uint64_t rounds) {
	struct sigaction action;
	memset(&action, 0, sizeof(action));
	action.sa_handler = on_signal;
	sigemptyset(&action.sa_mask);
	if(sigaction(SIGUSR1, &action, NULL) != 0)
		fail("sigaction");
	pid_t self = getpid();
	caught = 0;
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++)
		kill(self, SIGUSR1);
	report("posix_signal", started, rounds);
	if((uint64_t)caught != rounds)
		fail("signal delivery");
}

// A chain of additions of a register, each waiting for the one before, so
// one clock cycle each on any x86-64 processor: the time of one is the
// processor's clock cycle, which says how fast each system runs it. The
// register matters: Intel's cores from Golden Cove on fold a chain of
// additions of a constant as they rename it, several in a cycle, so its
// time would say nothing of the clock (ADR 1002). The settle pause
// lets the clock fall, and a processor whose energy preference is the
// default takes tens of milliseconds to climb back, so a row that starts
// right after the pause reads the clock it starts at, while one that
// first runs the additions for `warm_ms` reads the clock the other rows
// run at once they are under way. `ob bench --from` shows the rows beside
// the others (ADR 0124); no row compares them, and the lab compares the
// settled one between the two systems (ADR 0557).
static void clock_row(const char *name, unsigned warm_ms, uint64_t rounds) {
#ifdef __x86_64__
	settle();
	uint64_t x = 0, warmed = 0, one = 1;
	uint64_t end = now_ns() + (uint64_t)warm_ms * 1000000u;
	while(warm_ms && now_ns() < end) {
		for(int i = 0; i < 100000; i++)
			__asm__ volatile(".rept 100\n\taddq %1, %0\n\t.endr" : "+r"(x) : "r"(one));
		warmed += 100000;
	}
	struct mark started = mark_now();
	for(uint64_t i = 0; i < rounds; i++)
		__asm__ volatile(".rept 100\n\taddq %1, %0\n\t.endr" : "+r"(x) : "r"(one));
	report(name, started, rounds * 100);
	if(x != (warmed + rounds) * 100)
		fail(name);
#else
	(void)name;
	(void)warm_ms;
	(void)rounds;
#endif
}

// poll on a pipe with data to read, which returns at once.
static void poll_ready(uint64_t rounds) {
	int fds[2];
	if(pipe(fds) != 0 || write(fds[1], "x", 1) != 1)
		fail("pipe");
	struct pollfd entry = {.fd = fds[0], .events = POLLIN};
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++)
		if(poll(&entry, 1, 0) != 1)
			fail("poll");
	report("posix_poll", started, rounds);
	close(fds[0]);
	close(fds[1]);
}

// How many idle pipes the event rows have beside the active one, which is
// the last of the pipes.
#define IDLE_PIPES 1000

static int idle_ends[IDLE_PIPES + 1][2];

// Makes the pipes of the event rows. A process may hold 1024 descriptors
// at first, which is fewer than the 2002 these take, so the limit goes up
// to the hard one.
static void open_idle_pipes(void) {
	struct rlimit files;
	if(getrlimit(RLIMIT_NOFILE, &files) != 0)
		fail("getrlimit");
	files.rlim_cur = files.rlim_max;
	if(setrlimit(RLIMIT_NOFILE, &files) != 0)
		fail("setrlimit");
	for(int i = 0; i <= IDLE_PIPES; i++)
		if(pipe(idle_ends[i]) != 0)
			fail("pipe");
}

// Closes the pipes of the event rows, so that the next row starts with the
// descriptors free.
static void close_idle_pipes(void) {
	for(int i = 0; i <= IDLE_PIPES; i++) {
		close(idle_ends[i][0]);
		close(idle_ends[i][1]);
	}
}

// An event queue's wait for one ready pipe among 1000 idle ones, each
// watched for reading with edge triggering (kqueue's EV_CLEAR on Radix,
// epoll's EPOLLET on Linux). A round writes a byte to the active pipe,
// waits without blocking for the one event that makes, and reads the
// byte.
static void events_idle(uint64_t rounds) {
	open_idle_pipes();
#ifdef __linux__
	int queue = epoll_create1(0);
	if(queue < 0)
		fail("epoll_create1");
	for(int i = 0; i <= IDLE_PIPES; i++) {
		struct epoll_event watched = {.events = EPOLLIN | EPOLLET};
		watched.data.fd = idle_ends[i][0];
		if(epoll_ctl(queue, EPOLL_CTL_ADD, idle_ends[i][0], &watched) != 0)
			fail("epoll_ctl");
	}
	struct epoll_event ready[64];
#else
	int queue = kqueue();
	if(queue < 0)
		fail("kqueue");
	static struct kevent changes[IDLE_PIPES + 1];
	for(int i = 0; i <= IDLE_PIPES; i++)
		EV_SET(&changes[i], idle_ends[i][0], EVFILT_READ, EV_ADD | EV_CLEAR, 0, 0, NULL);
	if(kevent(queue, changes, IDLE_PIPES + 1, NULL, 0, NULL) != 0)
		fail("kevent");
	struct kevent ready[64];
	const struct timespec no_wait = {0, 0};
#endif
	int active = IDLE_PIPES;
	char byte;
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		if(write(idle_ends[active][1], "x", 1) != 1)
			fail("write");
#ifdef __linux__
		if(epoll_wait(queue, ready, 64, 0) != 1)
			fail("epoll_wait");
#else
		if(kevent(queue, NULL, 0, ready, 64, &no_wait) != 1)
			fail("kevent");
#endif
		if(read(idle_ends[active][0], &byte, 1) != 1)
			fail("read");
	}
	report("posix_events_idle", started, rounds);
	close(queue);
	close_idle_pipes();
}

// poll on the same 1001 pipes, the active one last: a round writes a
// byte to it, polls for the one that is ready, and reads the byte.
static void poll_idle(uint64_t rounds) {
	open_idle_pipes();
	static struct pollfd entries[IDLE_PIPES + 1];
	for(int i = 0; i <= IDLE_PIPES; i++) {
		entries[i].fd = idle_ends[i][0];
		entries[i].events = POLLIN;
	}
	int active = IDLE_PIPES;
	char byte;
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		if(write(idle_ends[active][1], "x", 1) != 1)
			fail("write");
		if(poll(entries, IDLE_PIPES + 1, 0) != 1)
			fail("poll");
		if(read(idle_ends[active][0], &byte, 1) != 1)
			fail("read");
	}
	report("posix_poll_idle", started, rounds);
	close_idle_pipes();
}

// Two threads passing a turn there and back through two semaphores, as
// futexes wake and wait in both C libraries. Each holds the turn `hold`
// nanoseconds before it passes it on, if `hold` is not 0, and the time
// the answerer held it in the rounds timed is `held`.
struct turns {
	sem_t ask, answer;
	uint64_t rounds;
	uint64_t hold;
	uint64_t held;
	int cpu;
};

// How long a thread of posix_futex_asleep_cross_cpu holds the turn: long
// enough for the other to be asleep in the kernel by then, on either
// system, and short enough that neither system's CPU idles deeper than
// it does between the turns of posix_futex_cross_cpu.
#define ASLEEP_HOLD_NS 5000

// Keeps the CPU busy for `ns` nanoseconds; returns how long it did.
static uint64_t hold_turn(uint64_t ns) {
	uint64_t from = now_ns(), to;
	while((to = now_ns()) - from < ns) {}
	return to - from;
}

static void *answerer(void *argument) {
	struct turns *turns = argument;
	pin(turns->cpu);
	for(uint64_t i = 0; i < turns->rounds; i++) {
		while(sem_wait(&turns->ask) != 0) {}
		if(turns->hold) {
			uint64_t held = hold_turn(turns->hold);
			// The first round is not timed (pass_turns). The passer
			// reads this after the last round's sem_wait, which the
			// sem_post below orders after the write.
			if(i > 0)
				turns->held += held;
		}
		sem_post(&turns->answer);
	}
	return NULL;
}

// Passes the turns to the answerer and back, and reports all but the
// first, which only finds the answerer pinned and waiting, less the time
// both held the turns.
static void pass_turns(const char *name, struct turns *turns) {
	sem_post(&turns->ask);
	while(sem_wait(&turns->answer) != 0) {}
	uint64_t held = 0;
	struct mark started = start();
	for(uint64_t i = 1; i < turns->rounds; i++) {
		if(turns->hold)
			held += hold_turn(turns->hold);
		sem_post(&turns->ask);
		while(sem_wait(&turns->answer) != 0) {}
	}
	report_less(name, started, turns->rounds - 1, held + turns->held);
}

static void futex_pingpong(const char *name, int other, uint64_t rounds, uint64_t hold) {
	struct turns turns = {.rounds = rounds, .hold = hold, .cpu = other};
	if(sem_init(&turns.ask, 0, 0) != 0 || sem_init(&turns.answer, 0, 0) != 0)
		fail("sem_init");
	pthread_t thread;
	if(pthread_create(&thread, NULL, answerer, &turns) != 0)
		fail("pthread_create");
	pass_turns(name, &turns);
	pthread_join(thread, NULL);
	sem_destroy(&turns.ask);
	sem_destroy(&turns.answer);
}

// The same between two processes, through semaphores shared between
// processes in memory both map: the kernel names each futex word by
// that memory, not by its address in one process.
static void futex_processes(const char *name, int other, uint64_t rounds) {
	struct turns *turns = mmap(NULL, sizeof(*turns), PROT_READ | PROT_WRITE,
	                           MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	if(turns == MAP_FAILED)
		fail("mmap");
	turns->rounds = rounds;
	turns->cpu = other;
	if(sem_init(&turns->ask, 1, 0) != 0 || sem_init(&turns->answer, 1, 0) != 0)
		fail("sem_init");
	pid_t child = fork();
	if(child < 0)
		fail("fork");
	if(child == 0) {
		answerer(turns);
		_exit(0);
	}
	pass_turns(name, turns);
	int status;
	if(waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status))
		fail("waitpid");
	sem_destroy(&turns->ask);
	sem_destroy(&turns->answer);
	munmap(turns, sizeof(*turns));
}

// 127.0.0.1 and `port`.
static struct sockaddr_in loopback(unsigned short port) {
	struct sockaddr_in in;
	memset(&in, 0, sizeof(in));
	in.sin_family = AF_INET;
	in.sin_port = htons(port);
	in.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	return in;
}

// A socket of `type` bound to 127.0.0.1 at a port the kernel picks, and
// that port in `port`; a TCP one listens.
static int bound(int type, unsigned short *port) {
	int fd = socket(AF_INET, type, 0);
	if(fd < 0)
		fail("socket");
	struct sockaddr_in at = loopback(0);
	socklen_t length = sizeof(at);
	if(bind(fd, (struct sockaddr *)&at, sizeof(at)) != 0
	   || getsockname(fd, (struct sockaddr *)&at, &length) != 0)
		fail("bind");
	if(type == SOCK_STREAM && listen(fd, 16) != 0)
		fail("listen");
	*port = ntohs(at.sin_port);
	return fd;
}

// A TCP socket connected to 127.0.0.1 `port`, without Nagle's delay, as
// a program that answers each message sets it.
static int tcp_connected(unsigned short port) {
	int fd = socket(AF_INET, SOCK_STREAM, 0);
	if(fd < 0)
		fail("socket");
	int on = 1;
	struct sockaddr_in to = loopback(port);
	if(setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof(on)) != 0)
		fail("TCP_NODELAY");
	if(connect(fd, (struct sockaddr *)&to, sizeof(to)) != 0)
		fail("connect");
	return fd;
}

// A TCP connection made, taken and closed, by one process: its own
// connect, accept, and both ends' close, on one CPU.
static void tcp_connect(uint64_t rounds) {
	unsigned short port;
	int server = bound(SOCK_STREAM, &port);
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		int client = tcp_connected(port);
		int accepted = accept(server, NULL, NULL);
		if(accepted < 0)
			fail("accept");
		close(client);
		close(accepted);
	}
	report("posix_tcp_connect", started, rounds);
	close(server);
}

// A child answers each byte this process sends over a TCP connection,
// or with `datagrams` each UDP datagram, with one of its own, the child
// on `other`: the time of each round trip, but the first.
static void net_roundtrip(const char *name, int datagrams, int other, uint64_t rounds) {
	unsigned short port;
	int listening = bound(datagrams ? SOCK_DGRAM : SOCK_STREAM, &port);
	pid_t child = fork();
	if(child < 0)
		fail("fork");
	if(child == 0) {
		pin(other);
		int fd = listening;
		struct sockaddr_in from;
		socklen_t length = sizeof(from);
		if(!datagrams) {
			fd = accept(listening, NULL, NULL);
			int on = 1;
			if(fd < 0 || setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof(on)) != 0)
				_exit(1);
		}
		char byte;
		for(uint64_t i = 0; i < rounds; i++) {
			if(datagrams) {
				length = sizeof(from);
				if(recvfrom(fd, &byte, 1, 0, (struct sockaddr *)&from, &length) != 1
				   || sendto(fd, &byte, 1, 0, (struct sockaddr *)&from, length) != 1)
					_exit(1);
			} else if(read(fd, &byte, 1) != 1 || write(fd, &byte, 1) != 1) {
				_exit(1);
			}
		}
		_exit(0);
	}
	int fd;
	if(datagrams) {
		fd = socket(AF_INET, SOCK_DGRAM, 0);
		struct sockaddr_in to = loopback(port);
		if(fd < 0 || connect(fd, (struct sockaddr *)&to, sizeof(to)) != 0)
			fail("connect");
	} else {
		fd = tcp_connected(port);
	}
	char byte = 'x';
	if(write(fd, &byte, 1) != 1 || read(fd, &byte, 1) != 1)
		fail("the first round trip");
	struct mark started = start();
	for(uint64_t i = 1; i < rounds; i++)
		if(write(fd, &byte, 1) != 1 || read(fd, &byte, 1) != 1)
			fail("a round trip");
	report(name, started, rounds - 1);
	int status;
	if(waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status))
		fail("the answering child");
	close(fd);
	close(listening);
}

// A child sends PIPE_TOTAL bytes over a TCP connection, PIPE_CHUNK at a
// time, and this process reads them, both on this CPU, as the pipe's
// throughput is measured: the time per MiB.
static void tcp_throughput(void) {
	static _Alignas(PIPE_ALIGN) char buffer[PIPE_CHUNK];
	unsigned short port;
	int listening = bound(SOCK_STREAM, &port);
	struct mark started = start();
	pid_t child = fork();
	if(child < 0)
		fail("fork");
	if(child == 0) {
		close(listening);
		int fd = tcp_connected(port);
		memset(buffer, 'x', sizeof(buffer));
		for(size_t sent = 0; sent < PIPE_TOTAL; sent += PIPE_CHUNK)
			for(size_t done = 0; done < PIPE_CHUNK;) {
				ssize_t n = write(fd, buffer + done, PIPE_CHUNK - done);
				if(n <= 0)
					_exit(1);
				done += (size_t)n;
			}
		_exit(0);
	}
	int fd = accept(listening, NULL, NULL);
	if(fd < 0)
		fail("accept");
	size_t got = 0;
	for(;;) {
		ssize_t n = read(fd, buffer, sizeof(buffer));
		if(n < 0)
			fail("read");
		if(n == 0)
			break;
		got += (size_t)n;
	}
	int status;
	if(waitpid(child, &status, 0) != child || got != PIPE_TOTAL)
		fail("the TCP writer");
	report("posix_tcp_mib", started, PIPE_TOTAL >> 20);
	close(fd);
	close(listening);
}

// The bystanders' sockets, in their process.
static int bystander_fds[5];

// A bystander's thread, the `index`th: blocks on its sockets until the
// process is killed, the fourth polling two of them.
static void *bystander(void *index) {
	char byte;
	if((intptr_t)index == 3) {
		struct pollfd fds[2] = {
		    {.fd = bystander_fds[3], .events = POLLIN},
		    {.fd = bystander_fds[4], .events = POLLIN},
		};
		poll(fds, 2, -1);
	} else {
		recv(bystander_fds[(intptr_t)index], &byte, 1, 0);
	}
	return NULL;
}

// Starts a process whose threads wait on sockets of their own that
// nothing reaches, as an installed system's services wait on theirs: two
// in recv on UDP sockets, one in accept on a TCP socket that listens, and
// one polling another UDP socket and another listening TCP socket. A
// round trip between two other sockets should not wake them (ADR 0550);
// the benchmarks' BENCHCOUNT lines show it if it does. Returns its pid.
static pid_t bystanders(void) {
	int ready[2];
	if(pipe(ready) != 0)
		fail("pipe");
	pid_t child = fork();
	if(child < 0)
		fail("fork");
	if(child == 0) {
		unsigned short port;
		int types[5] = {SOCK_DGRAM, SOCK_DGRAM, SOCK_STREAM, SOCK_DGRAM, SOCK_STREAM};
		for(int i = 0; i < 5; i++)
			bystander_fds[i] = bound(types[i], &port);
		pthread_t thread;
		for(intptr_t i = 0; i < 4; i++)
			if(i != 2 && pthread_create(&thread, NULL, bystander, (void *)i) != 0)
				fail("pthread_create");
		if(write(ready[1], "", 1) != 1)
			fail("write");
		accept(bystander_fds[2], NULL, NULL);
		_exit(0);
	}
	char byte;
	if(read(ready[0], &byte, 1) != 1)
		fail("the bystanders");
	close(ready[0]);
	close(ready[1]);
	return child;
}

// The network benchmarks, over the loopback interface, beside idle
// sockets that others wait on.
static void network(const int *cpus, int count) {
	pid_t idle = bystanders();
	tcp_connect(2000);
	net_roundtrip("posix_tcp_roundtrip_same_cpu", 0, cpus[0], 20000);
	if(count > 1)
		net_roundtrip("posix_tcp_roundtrip_cross_cpu", 0, cpus[1], 20000);
	net_roundtrip("posix_udp_roundtrip_same_cpu", 1, cpus[0], 20000);
	if(count > 1)
		net_roundtrip("posix_udp_roundtrip_cross_cpu", 1, cpus[1], 20000);
	tcp_throughput();
	kill(idle, SIGKILL);
	waitpid(idle, NULL, 0);
}

// How much of the disk the disk benchmarks go through, a transfer after
// the other, before they start again at its beginning: more than the
// largest transfer many times over, and less than the host's cache.
#define DISK_SPAN (32u << 20)

// Transfers of `size` bytes, reads or with `writing` writes, one after
// the other through the first DISK_SPAN bytes of the disk in `fd`.
static void disk_transfers(int fd, const char *name, int writing, size_t size, uint64_t rounds) {
	void *buffer;
	// Linux's O_DIRECT moves data straight between the disk and the
	// program's memory, which must be aligned for it; so does Radix for
	// any transfer on a sector's boundary, and copies the rest.
	if(posix_memalign(&buffer, 4096, size) != 0)
		fail("posix_memalign");
	memset(buffer, 0x5a, size);
	off_t at = 0;
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		ssize_t done = writing ? pwrite(fd, buffer, size, at) : pread(fd, buffer, size, at);
		if(done != (ssize_t)size)
			fail(writing ? "a disk write" : "a disk read");
		at = (at + (off_t)size) % DISK_SPAN;
	}
	report(name, started, rounds);
	free(buffer);
}

// The device a disk option names: a path, as Linux's init gives them, or
// a name alone, Radix's `/devices/<name>`, as Radix's kernel command line
// gives them to fit in the boot's.
static const char *device(const char *given) {
	if(strchr(given, '/'))
		return given;
	static char paths[4][64];
	static int used;
	if(used == 4)
		fail("too many disks");
	snprintf(paths[used], sizeof(paths[used]), "/devices/%s", given);
	return paths[used++];
}

// The kinds of disk the disk benchmarks run on, each with its own rows.
enum disk_kind { DISK_VIRTIO, DISK_NVME, DISK_SD };

// The disk benchmarks on the disk at `path`, opened as Linux's disk
// tools open one to bypass the page cache (Radix's block devices are
// always raw, and its C library takes O_DIRECT and ignores it): a
// virtio disk's rows, an NVMe disk's or an SD card's. An SD card moves
// its data far slower than the others, so it gets a quarter of the
// rounds.
static void disk(const char *path, enum disk_kind kind) {
	static const struct {
		const char *names[3];
		int writing;
		size_t size;
		uint64_t rounds;
	} runs[] = {
		{{"posix_disk_read_4k", "posix_nvme_read_4k", "posix_sd_read_4k"}, 0, 4096, 20000},
		{{"posix_disk_write_4k", "posix_nvme_write_4k", "posix_sd_write_4k"}, 1, 4096, 20000},
		{{"posix_disk_read_64k", "posix_nvme_read_64k", "posix_sd_read_64k"}, 0, 64 * 1024, 5000},
		{{"posix_disk_write_64k", "posix_nvme_write_64k", "posix_sd_write_64k"}, 1, 64 * 1024, 5000},
		{{"posix_disk_read_mib", "posix_nvme_read_mib", "posix_sd_read_mib"}, 0, 1 << 20, 500},
		{{"posix_disk_write_mib", "posix_nvme_write_mib", "posix_sd_write_mib"}, 1, 1 << 20, 500},
	};
	int fd = open(path, O_RDWR | O_DIRECT);
	if(fd < 0)
		fail(path);
	off_t size = lseek(fd, 0, SEEK_END);
	if(size < (off_t)DISK_SPAN) {
		printf("posix-bench: %s holds %lld bytes, fewer than %u\n", path, (long long)size,
		       DISK_SPAN);
		exit(1);
	}
	for(size_t i = 0; i < sizeof(runs) / sizeof(runs[0]); i++) {
		uint64_t rounds = kind == DISK_SD ? runs[i].rounds / 4 : runs[i].rounds;
		disk_transfers(fd, runs[i].names[kind], runs[i].writing, runs[i].size, rounds);
	}
	close(fd);
}

// The key of the encrypted disk the benchmarks make, of AES-256-XTS: any
// bytes whose halves differ.
#define CRYPT_KEY_SIZE 64

static void crypt_key(unsigned char *key) {
	for(int i = 0; i < CRYPT_KEY_SIZE; i++)
		key[i] = (unsigned char)(i * 7 + 1);
}

#ifdef __linux__
// Makes /dev/dm-0 of the disk at `path`, `size` bytes long, encrypted as
// cryptsetup sets one up that it formats today: dm-crypt with
// `aes-xts-plain64` in units of 4096 bytes, and none of its options.
static int crypt_open(const char *path, off_t size) {
	// What the three calls read: a header, and for the second the table's
	// one line.
	static struct {
		struct dm_ioctl header;
		struct dm_target_spec target;
		char line[512];
	} call;
	static const unsigned long steps[] = {DM_DEV_CREATE, DM_TABLE_LOAD, DM_DEV_SUSPEND};
	unsigned char key[CRYPT_KEY_SIZE];
	char hex[2 * CRYPT_KEY_SIZE + 1];
	crypt_key(key);
	for(int i = 0; i < CRYPT_KEY_SIZE; i++)
		snprintf(hex + 2 * i, 3, "%02x", key[i]);
	int control = open("/dev/mapper/control", O_RDWR);
	if(control < 0)
		fail("/dev/mapper/control");
	for(size_t i = 0; i < sizeof(steps) / sizeof(steps[0]); i++) {
		memset(&call, 0, sizeof(call));
		call.header.version[0] = DM_VERSION_MAJOR;
		call.header.data_size = sizeof(call);
		call.header.data_start = sizeof(call.header);
		strcpy(call.header.name, "bench-crypt");
		if(steps[i] == DM_TABLE_LOAD) {
			call.header.target_count = 1;
			call.target.length = (uint64_t)size / 512;
			strcpy(call.target.target_type, "crypt");
			snprintf(call.line, sizeof(call.line),
			         "aes-xts-plain64 %s 0 %s 0 1 sector_size:4096", hex, path);
		}
		if(ioctl(control, steps[i], &call) != 0)
			fail("setting up dm-crypt");
	}
	close(control);
	int fd = open("/dev/dm-0", O_RDWR | O_DIRECT);
	if(fd < 0)
		fail("/dev/dm-0");
	return fd;
}
#else
// Makes `path`-unlocked of the disk at `path`, `size` bytes long, with
// Radix's OPEN_ENCRYPTED (abi/block.ridl), of the cipher and the units of
// Linux's side.
static int crypt_open(const char *path, off_t size) {
	struct {
		uint32_t cipher, flags;
		uint64_t start, size, first;
		uint32_t unit, key_size;
		unsigned char key[CRYPT_KEY_SIZE];
	} call = {.cipher = 1, .size = (uint64_t)size, .unit = 4096, .key_size = CRYPT_KEY_SIZE};
	_Static_assert(sizeof(call) == 104, "what OPEN_ENCRYPTED reads");
	crypt_key(call.key);
	int disk = open(path, O_RDWR);
	if(disk < 0)
		fail(path);
	if(ioctl(disk, _IOW('R', 0x0b, call), &call) != 0)
		fail("OPEN_ENCRYPTED");
	close(disk);
	char unlocked[80];
	snprintf(unlocked, sizeof(unlocked), "%s-unlocked", path);
	int fd = open(unlocked, O_RDWR | O_DIRECT);
	if(fd < 0)
		fail(unlocked);
	return fd;
}
#endif

// The disk benchmarks on the disk at `path` once more, encrypted: what
// encryption adds to the rows of the same disk. Its bytes are written
// before they are read, though any would do.
static void encrypted_disk(const char *path) {
	int fd = open(path, O_RDONLY);
	if(fd < 0)
		fail(path);
	off_t size = lseek(fd, 0, SEEK_END);
	close(fd);
	fd = crypt_open(path, size);
	disk_transfers(fd, "posix_crypt_write_mib", 1, 1 << 20, 500);
	disk_transfers(fd, "posix_crypt_read_mib", 0, 1 << 20, 500);
	disk_transfers(fd, "posix_crypt_write_4k", 1, 4096, 20000);
	disk_transfers(fd, "posix_crypt_read_4k", 0, 4096, 20000);
	close(fd);
}

// The disc benchmarks on the optical drive at `path`, opened as the disk
// benchmarks open a disk, read only: a disc is read 2,048 bytes a sector,
// and a drive reads a sector's whole, so 64 KiB and 1 MiB at a time, as
// a copy from a disc asks for (ADR 0434).
static void disc(const char *path) {
	static const struct {
		const char *name;
		size_t size;
		uint64_t rounds;
	} runs[] = {
		{"posix_disc_read_64k", 64 * 1024, 5000},
		{"posix_disc_read_mib", 1 << 20, 500},
	};
	int fd = open(path, O_RDONLY | O_DIRECT);
	if(fd < 0)
		fail(path);
	off_t size = lseek(fd, 0, SEEK_END);
	if(size < (off_t)DISK_SPAN) {
		printf("posix-bench: %s holds %lld bytes, fewer than %u\n", path, (long long)size,
		       DISK_SPAN);
		exit(1);
	}
	for(size_t i = 0; i < sizeof(runs) / sizeof(runs[0]); i++)
		disk_transfers(fd, runs[i].name, 0, runs[i].size, runs[i].rounds);
	close(fd);
}

// The files of the Btrfs disk `ob bench` makes with Linux's mkfs.btrfs,
// each BTRFS_FILE bytes: `plain/<n>`, of bytes that do not compress, and
// `zstd/<n>`, of text that zstd compresses, in 128 KiB extents as Linux
// writes compressed files.
#define BTRFS_FILES 32
#define BTRFS_FILE (1u << 20)

// What a read of a file asks for at a time: what cp and cat ask for.
#define BTRFS_READ (128u << 10)

// Reads each of the files `dir`/`kind`/<n> once, whole, BTRFS_READ bytes
// at a time: from the disk, as nothing has read them since the machine
// started.
static void btrfs_reads(const char *dir, const char *kind, const char *name) {
	char *buffer = malloc(BTRFS_READ);
	if(!buffer)
		fail("malloc");
	char path[256];
	struct mark started = start();
	for(int i = 0; i < BTRFS_FILES; i++) {
		snprintf(path, sizeof(path), "%s/%s/%d", dir, kind, i);
		int fd = open(path, O_RDONLY);
		if(fd < 0)
			fail(path);
		size_t total = 0;
		ssize_t n;
		while((n = read(fd, buffer, BTRFS_READ)) > 0)
			total += (size_t)n;
		if(n < 0 || total != BTRFS_FILE)
			fail(path);
		close(fd);
	}
	report(name, started, BTRFS_FILES);
	free(buffer);
}

// Makes a file in `dir`, writes 4 KiB to it, closes it and removes it,
// `rounds` times: changes that the filesystem keeps in memory, as nothing
// syncs them.
static void btrfs_create(const char *dir, uint64_t rounds) {
	char path[256];
	static char data[4096];
	memset(data, 0x5a, sizeof(data));
	snprintf(path, sizeof(path), "%s/made", dir);
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
		if(fd < 0 || write(fd, data, sizeof(data)) != (ssize_t)sizeof(data))
			fail("making a file");
		close(fd);
		if(unlink(path) != 0)
			fail("removing a file");
	}
	report("posix_btrfs_create", started, rounds);
}

// Writes 4 KiB to a file in `dir` and makes it durable with fsync,
// `rounds` times, each to the next of its first 16 blocks: what a
// database's log does. Linux and Radix write the change to Btrfs's log
// of fsyncs (ADR 0154); Radix commits at the first, for the new file.
static void btrfs_fsync(const char *dir, uint64_t rounds) {
	char path[256];
	static char data[4096];
	uint32_t state = 0x9e3779b9;
	for(size_t i = 0; i < sizeof(data); i++) {
		state = state * 1664525 + 1013904223;
		data[i] = (char)(state >> 24);
	}
	snprintf(path, sizeof(path), "%s/synced", dir);
	int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
	if(fd < 0)
		fail(path);
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++) {
		off_t at = (off_t)(i % 16) * (off_t)sizeof(data);
		if(pwrite(fd, data, sizeof(data), at) != (ssize_t)sizeof(data) || fsync(fd) != 0)
			fail("writing and syncing a file");
	}
	report("posix_btrfs_fsync", started, rounds);
	close(fd);
}

// Maps a file of `dir` of MAPPED_MIB MiB of noise that is in memory, reads
// a byte of each page of it, and unmaps it, `reads` times; then stores to
// each page of it through one mapping and makes that durable with msync,
// `writes` times, as a database that maps its file does.
#define MAPPED_MIB 16
static void btrfs_mapped(const char *dir, uint64_t reads, uint64_t writes) {
	const size_t size = MAPPED_MIB << 20;
	char path[256];
	static char data[1 << 20];
	uint32_t state = 0x9e3779b9;
	snprintf(path, sizeof(path), "%s/mapped", dir);
	int fd = open(path, O_RDWR | O_CREAT | O_EXCL, 0644);
	if(fd < 0)
		fail(path);
	for(int mib = 0; mib < MAPPED_MIB; mib++) {
		for(size_t i = 0; i < sizeof(data); i++) {
			state = state * 1664525 + 1013904223;
			data[i] = (char)(state >> 24);
		}
		if(write(fd, data, sizeof(data)) != (ssize_t)sizeof(data))
			fail(path);
	}
	if(fsync(fd) != 0)
		fail("syncing a file");
	struct mark started = start();
	for(uint64_t i = 0; i < reads; i++) {
		volatile char *at = mmap(NULL, size, PROT_READ, MAP_SHARED, fd, 0);
		if(at == MAP_FAILED)
			fail("mapping a file");
		for(size_t page = 0; page < size; page += 4096)
			(void)at[page];
		munmap((void *)at, size);
	}
	report("posix_map_file_read", started, reads * MAPPED_MIB);
	volatile char *at = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if(at == MAP_FAILED)
		fail("mapping a file to write it");
	started = start();
	for(uint64_t i = 0; i < writes; i++) {
		for(size_t page = 0; page < size; page += 4096)
			at[page] = (char)i;
		if(msync((void *)at, size, MS_SYNC) != 0)
			fail("syncing a mapped file");
	}
	report("posix_map_file_write", started, writes * MAPPED_MIB);
	munmap((void *)at, size);
	close(fd);
}

// Writes BTRFS_FILES files `dir`/written/<n>, each the text of `zstd/0`,
// BTRFS_READ bytes at a time, and then has the filesystem write them to
// the disk: compressed, as the disk is mounted to compress with zstd
// (Linux's `compress=zstd:1`, Spark's `--compress`). On Radix, syncing a
// directory syncs its filesystem, as syncfs does on Linux.
static void btrfs_writes(const char *dir) {
	char *text = malloc(BTRFS_FILE);
	if(!text)
		fail("malloc");
	char path[256];
	snprintf(path, sizeof(path), "%s/zstd/0", dir);
	int fd = open(path, O_RDONLY);
	if(fd < 0 || read(fd, text, BTRFS_FILE) != (ssize_t)BTRFS_FILE)
		fail(path);
	close(fd);
	snprintf(path, sizeof(path), "%s/written", dir);
	if(mkdir(path, 0755) != 0)
		fail(path);
	struct mark started = start();
	for(int i = 0; i < BTRFS_FILES; i++) {
		snprintf(path, sizeof(path), "%s/written/%d", dir, i);
		fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
		if(fd < 0)
			fail(path);
		for(size_t at = 0; at < BTRFS_FILE; at += BTRFS_READ)
			if(write(fd, text + at, BTRFS_READ) != (ssize_t)BTRFS_READ)
				fail(path);
		close(fd);
	}
	snprintf(path, sizeof(path), "%s/written", dir);
	fd = open(path, O_RDONLY | O_DIRECTORY);
#ifdef __linux__
	if(fd < 0 || syncfs(fd) != 0)
#else
	if(fd < 0 || fsync(fd) != 0)
#endif
		fail("syncing the written files");
	report("posix_btrfs_write_zstd_mib", started, BTRFS_FILES);
	close(fd);
	free(text);
}

// The Btrfs benchmarks, in the directory `dir` where the Btrfs disk is.
static void btrfs(const char *dir) {
	btrfs_reads(dir, "plain", "posix_btrfs_read_mib");
	btrfs_reads(dir, "zstd", "posix_btrfs_read_zstd_mib");
	btrfs_create(dir, 5000);
	btrfs_fsync(dir, 200);
	btrfs_mapped(dir, 50, 8);
	btrfs_writes(dir);
}

// The repository of the git benchmark: GIT_FOLDERS folders of
// GIT_FILES files each, every one committed.
#define GIT_FOLDERS 10
#define GIT_FILES 100

// Runs git with `args` in the repository `dir`, its output thrown away,
// and fails unless it succeeds.
static void run_git(const char *git, const char *dir, const char *const *args) {
	const char *argv[16] = {git, "-C", dir};
	size_t n = 3;
	for(size_t i = 0; args[i] && n < 15; i++)
		argv[n++] = args[i];
	argv[n] = NULL;
	pid_t child = fork();
	if(child < 0)
		fail("fork");
	if(child == 0) {
		int null = open("/dev/null", O_WRONLY);
		if(null >= 0) {
			dup2(null, 1);
			dup2(null, 2);
		}
		execv(git, (char *const *)argv);
		_exit(127);
	}
	int status;
	if(waitpid(child, &status, 0) != child || !WIFEXITED(status) || WEXITSTATUS(status)) {
		errno = 0;
		fail(args[0]);
	}
}

// Removes `path` and everything beneath it.
static void remove_tree(const char *path) {
	DIR *dir = opendir(path);
	if(dir) {
		struct dirent *entry;
		while((entry = readdir(dir))) {
			if(!strcmp(entry->d_name, ".") || !strcmp(entry->d_name, ".."))
				continue;
			char below[512];
			snprintf(below, sizeof(below), "%s/%s", path, entry->d_name);
			remove_tree(below);
		}
		closedir(dir);
		rmdir(path);
	} else {
		unlink(path);
	}
}

// `git status` in a repository of 1,000 files in 10 folders, all
// committed and none changed since: git reads its index, looks at each
// file's status against it, and finds nothing to say. Both systems run
// it with no settings of the system's or the user's.
static void git_status(const char *git, uint64_t rounds) {
	mkdir("/tmp", 01777);
	char dir[] = "/tmp/posix-bench-git-XXXXXX";
	if(!mkdtemp(dir))
		fail("making the git benchmark's folder");
	char path[256];
	for(int d = 0; d < GIT_FOLDERS; d++) {
		snprintf(path, sizeof(path), "%s/folder%d", dir, d);
		if(mkdir(path, 0755) != 0)
			fail(path);
		for(int f = 0; f < GIT_FILES; f++) {
			snprintf(path, sizeof(path), "%s/folder%d/file%d.c", dir, d, f);
			FILE *file = fopen(path, "w");
			if(!file)
				fail(path);
			fprintf(file, "// File %d of folder %d.\nint value_%d_%d = %d;\n", f, d, d, f, d * f);
			fclose(file);
		}
	}
	static const char *const env[][2] = {{"GIT_CONFIG_NOSYSTEM", "1"},
			{"GIT_CONFIG_GLOBAL", "/dev/null"}, {"GIT_AUTHOR_NAME", "Bench"},
			{"GIT_AUTHOR_EMAIL", "bench@dukovo.org"}, {"GIT_COMMITTER_NAME", "Bench"},
			{"GIT_COMMITTER_EMAIL", "bench@dukovo.org"},
			{"GIT_AUTHOR_DATE", "2026-11-01T12:00:00Z"},
			{"GIT_COMMITTER_DATE", "2026-11-01T12:00:00Z"}};
	for(size_t i = 0; i < sizeof(env) / sizeof(env[0]); i++)
		setenv(env[i][0], env[i][1], 1);
	setenv("HOME", dir, 1);
	run_git(git, dir, (const char *const[]){"init", "-q", "-b", "main", NULL});
	run_git(git, dir, (const char *const[]){"add", "-A", NULL});
	run_git(git, dir, (const char *const[]){"commit", "-q", "-m", "Files", NULL});
	// Once before timing, so that the index's times are settled and
	// every file's status is in the file cache, as when one works.
	const char *const status[] = {"status", "--porcelain", NULL};
	run_git(git, dir, status);
	struct mark started = start();
	for(uint64_t i = 0; i < rounds; i++)
		run_git(git, dir, status);
	report("posix_git_status", started, rounds);
	remove_tree(dir);
}

// The open/close scaling benchmark (`ob bench --scaling`): 1, 4 and 8
// workers, and one worker for each CPU the process may run on when there
// are more than 8, threads of this process or processes of their own, open
// and close a file at once, each its own file in its own directory, so that
// no file or directory is shared and what they share is the kernel's:
// on Radix the capability store, on Linux the descriptor table (threads
// only). Each worker is pinned to a CPU in turn. A row's time runs from
// the moment the workers are let go together until the last of them is
// done, per open and close: how long the work of all of them takes, the
// same as one worker's alone up to a worker a CPU if nothing is shared,
// and twice that with two a CPU (ADR 0416). Which of two workers on a
// CPU happens to start first and end last does not move it.
//
// SCALING_MOST bounds the worker count: it sizes the arrays below and
// caps the run with a worker for each CPU. 256 workers use about 7 KiB of
// stack in `scaling_run`, so nothing needs static storage.
#define SCALING_MOST 256
#define SCALING_ROUNDS 50000

struct scaling {
	int ready, go;
	int workers, threads;
	int cpus[SCALING_MOST], cpu_count;
	int dirs[SCALING_MOST];
	// When the workers were let go, and when each was done.
	uint64_t started, ended[SCALING_MOST];
};

// The kernel's counts that show where workers wait for each other, as
// Radix's /processes/stat lists them: context switches, halts and
// interprocessor interrupts, kernel mutexes found taken, sleeps for them,
// handoffs of them and let-gos to their waiters, and stale capability
// caches. Linux has none of them by these names, so it prints no counts.
static const char *const scaling_count_names[] = {"switches", "ipis", "halts", "mutex_contended",
		"mutex_waits", "mutex_handoffs", "mutex_wakes", "cap_cache_flushes"};
#define SCALING_COUNTS (sizeof(scaling_count_names) / sizeof(scaling_count_names[0]))

// Reads the counts of `scaling_count_names`; false unless all are there.
static int read_scaling_counts(uint64_t *counts) {
	FILE *file = fopen(KERNEL_STAT, "r");
	if(!file)
		return 0;
	char line[256];
	unsigned found = 0;
	while(fgets(line, sizeof(line), file)) {
		for(size_t i = 0; i < SCALING_COUNTS; i++) {
			size_t length = strlen(scaling_count_names[i]);
			if(!strncmp(line, scaling_count_names[i], length) && line[length] == ':') {
				counts[i] = strtoull(line + length + 1, NULL, 10);
				found |= 1u << i;
			}
		}
	}
	fclose(file);
	return found == (1u << SCALING_COUNTS) - 1;
}

struct scaling_worker {
	struct scaling *shared;
	int index;
};

static void scaling_work(struct scaling *shared, int index) {
	pin(shared->cpus[index % shared->cpu_count]);
	int dir = shared->dirs[index];
	__atomic_add_fetch(&shared->ready, 1, __ATOMIC_SEQ_CST);
	while(!__atomic_load_n(&shared->go, __ATOMIC_ACQUIRE))
		sched_yield();
	for(uint64_t i = 0; i < SCALING_ROUNDS; i++) {
		int fd = openat(dir, "file", O_RDONLY | O_CLOEXEC);
		if(fd < 0)
			fail("openat");
		close(fd);
	}
	shared->ended[index] = now_ns();
}

static void *scaling_thread(void *argument) {
	struct scaling_worker *worker = argument;
	scaling_work(worker->shared, worker->index);
	return NULL;
}

static void scaling_run(struct scaling *shared, int workers, int threads) {
	shared->ready = 0;
	shared->go = 0;
	shared->workers = workers;
	shared->threads = threads;
	memset(shared->ended, 0, sizeof(shared->ended));
	pthread_t thread[SCALING_MOST];
	struct scaling_worker worker[SCALING_MOST];
	pid_t child[SCALING_MOST];
	settle();
	uint64_t before[SCALING_COUNTS], after[SCALING_COUNTS];
	int counted = read_scaling_counts(before);
	for(int i = 0; i < workers; i++) {
		if(threads) {
			worker[i] = (struct scaling_worker){shared, i};
			if(pthread_create(&thread[i], NULL, scaling_thread, &worker[i]) != 0)
				fail("pthread_create");
		} else {
			child[i] = fork();
			if(child[i] < 0)
				fail("fork");
			if(child[i] == 0) {
				scaling_work(shared, i);
				_exit(0);
			}
		}
	}
	while(__atomic_load_n(&shared->ready, __ATOMIC_ACQUIRE) < workers)
		sched_yield();
	shared->started = now_ns();
	__atomic_store_n(&shared->go, 1, __ATOMIC_RELEASE);
	for(int i = 0; i < workers; i++) {
		if(threads) {
			pthread_join(thread[i], NULL);
		} else {
			int status;
			if(waitpid(child[i], &status, 0) != child[i] || !WIFEXITED(status)
			   || WEXITSTATUS(status))
				fail("waitpid");
		}
	}
	counted = counted && read_scaling_counts(after);
	uint64_t last = shared->started;
	for(int i = 0; i < workers; i++)
		if(shared->ended[i] > last)
			last = shared->ended[i];
	const char *kind = threads ? "threads" : "processes";
	printf("BENCH name=posix_open_close_%s_%d ns=%.2f iterations=%llu\n", kind, workers,
	       (double)(last - shared->started) / (double)SCALING_ROUNDS,
	       (unsigned long long)SCALING_ROUNDS);
	// The counts cover every worker's opens and closes, and the starting
	// and ending of the workers, which is small next to them.
	if(counted) {
		printf("BENCHCOUNT group=posix_open_close_%s_%d rounds=%llu", kind, workers,
		       (unsigned long long)SCALING_ROUNDS * (unsigned long long)workers);
		for(size_t i = 0; i < SCALING_COUNTS; i++)
			printf(" %s=%llu", scaling_count_names[i],
			       (unsigned long long)(after[i] - before[i]));
		printf("\n");
	}
	fflush(stdout);
}

static void scaling(void) {
	struct scaling *shared = mmap(NULL, sizeof(*shared), PROT_READ | PROT_WRITE,
	                              MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	if(shared == MAP_FAILED)
		fail("mmap");
	memset(shared, 0, sizeof(*shared));
	shared->cpu_count = allowed_cpus(shared->cpus, SCALING_MOST);
	if(shared->cpu_count == 0)
		fail("finding a CPU");
	// The worker counts to run: the fixed ones, and a worker for each
	// CPU where there are more than 8, which shows what a machine with
	// many cores does that 8 workers cannot.
	int counts[4] = {1, 4, 8};
	size_t count_total = 3;
	if(shared->cpu_count > 8)
		counts[count_total++] = shared->cpu_count;
	// Only the directories the largest run uses are made.
	int most = counts[count_total - 1];
	mkdir("/tmp", 01777);
	char path[64];
	for(int i = 0; i < most; i++) {
		snprintf(path, sizeof(path), "/tmp/posix-bench-scaling-%d", i);
		if(mkdir(path, 0755) != 0 && errno != EEXIST)
			fail(path);
		shared->dirs[i] = open(path, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
		if(shared->dirs[i] < 0)
			fail(path);
		int fd = openat(shared->dirs[i], "file", O_WRONLY | O_CREAT | O_CLOEXEC, 0644);
		if(fd < 0 || write(fd, "scaling\n", 8) != 8)
			fail("making a file to open");
		close(fd);
	}
	printf("posix-bench: open/close scaling on %d CPUs\n", shared->cpu_count);
	for(int threads = 1; threads >= 0; threads--)
		for(size_t c = 0; c < count_total; c++)
			scaling_run(shared, counts[c], threads);
	for(int i = 0; i < most; i++)
		close(shared->dirs[i]);
	munmap(shared, sizeof(*shared));
}

#ifdef __radix__
// The container benchmarks (`--containers DIRECTORY`): Dukovo's side of the
// ct_ rows of `ob bench`, whose Linux side tools/xtask/src/bench_containers.rs
// measures on the runner. `ob bench` boots Dukovo with Podman installed for
// alice and the disk of tools/xtask/src/test/container_bench.rs mounted at
// DIRECTORY, and runs this program as her with this option alone, which
// makes it run nothing else. Each row does what the Linux side does, the
// same number of times:
//
//   ct_start         `hull run` of busybox's `true`, CT_ROUNDS times
//   ct_exec          `hull exec` of `true` in a container that runs,
//                    CT_ROUNDS times
//   ct_tcp_segment   `pingpong` in one container serving and in another on
//                    the same segment timing CT_EXCHANGES exchanges
//   ct_tcp_carried   `pingpong` in a container timing CT_EXCHANGES
//                    exchanges with this program's own server, which it
//                    reaches at the segment's gateway
//   ct_freeze        `hull pause` and `hull resume` of a container of 64
//                    busy processes, CT_ROUNDS times
//   sched_switch_limited
//                    `pingpong pipes` in a container whose CPU quota is
//                    four CPUs: a byte through two pipes between two CPUs
//   ct_podman_run    `podman run --rm` of busybox's `true`, CT_ROUNDS
//                    times after one that is not counted
//   ct_nginx         `serverbench --http` against nginx in a container,
//                    behind a published port
//   ct_checkpoint    `podman container checkpoint --leave-running` of a
//                    container that holds CT_HOLD_MIB MiB of written
//                    memory, CT_CHECKPOINT_ROUNDS times
//   ct_restore       `podman container restore` of the same container
//                    after a checkpoint that stopped it, as often
//
// A program is started with posix_spawn and timed from before it starts
// to the end of the wait. A row that cannot be measured says why on the
// screen and in the kernel log, as `posix-bench: ROW: WHY`, and prints no
// BENCH line.
#include <spawn.h>
#include <stdarg.h>

extern char **environ;

#define CT_ROUNDS 20
#define CT_EXCHANGES 20000
#define CT_EXCHANGE_BYTES 64
#define CT_PORT 7000
#define CT_NGINX_PORT "18090"
#define CT_WAIT_SECONDS 60
#define CT_ARGUMENTS 32
// How long one command of a container row may run, in seconds: Hull's and
// Podman's take seconds, and the longest, a client's 20,000 exchanges, a
// few. One still running then is stuck: the kernel log shows its
// container's threads, twice CT_LOOK_SECONDS apart, and it is killed, so
// that its row says why and the rows after it are measured all the same.
#define CT_STEP_SECONDS 300
#define CT_LOOK_SECONDS 2
// The most lines of threads one look shows.
#define CT_LOOK_LINES 24

// The files of the disk: busybox's image as an OCI layout, the program of
// the TCP rows, the OCI archives of the images named in `images`, nginx's
// settings, and the `config.json` of each bundle, which holds @ROOTFS@ and
// @DIR@ where this machine's folders go and "@UID@" and "@GID@" where
// alice's numbers go.
#define CT_LAYOUT "busybox"
#define CT_PINGPONG "pingpong"
#define CT_IMAGES "images"
#define CT_NGINX_CONF "nginx-conf"
#define CT_CONFIGS "configs"

// The network of the TCP rows: hull makes it with this prefix, whose
// gateway is the first host and whose first container's address is the
// next.
#define CT_SEGMENT "ctbench"
#define CT_PREFIX "10.99.0.0/24"
#define CT_FIRST "10.99.0.2"

#define CT_HULL "/system/commands/hull"
#define CT_PODMAN "podman"
#define CT_SERVERBENCH "/system/tests/posix/serverbench"
#define CT_NGINX_NAME "ob-bench-nginx"
#define CT_CHECKPOINT_NAME "ob-bench-checkpoint"
#define CT_HOLD_MIB "64"
#define CT_CHECKPOINT_ROUNDS 5

// The disk's folder, this run's folder in alice's home, the folder of the
// layers that hull makes, the root folder of busybox's container, and the
// full names of the two images.
static const char *ct_dir, *ct_work, *ct_store, *ct_rootfs;
static char *ct_busybox, *ct_nginx_image;

// Writes a line on the screen and in the kernel log, whose copy the serial
// log keeps whole.
static void ct_log(const char *text, ...) __attribute__((format(printf, 1, 2)));
static void ct_log(const char *text, ...) {
	char line[512];
	va_list arguments;
	va_start(arguments, text);
	vsnprintf(line, sizeof(line) - 1, text, arguments);
	va_end(arguments);
	strcat(line, "\n");
	fputs(line, stdout);
	fflush(stdout);
	int log = open("/devices/kmsg", O_WRONLY);
	if(log < 0)
		return;
	if(write(log, line, strlen(line)) < 0) {
		// The screen has the line.
	}
	close(log);
}

// Says why a row has no number.
static void ct_why(const char *row, const char *text, ...) __attribute__((format(printf, 2, 3)));
static void ct_why(const char *row, const char *text, ...) {
	char why[400];
	va_list arguments;
	va_start(arguments, text);
	vsnprintf(why, sizeof(why), text, arguments);
	va_end(arguments);
	ct_log("posix-bench: %s: %s", row, why);
}

static void ct_row(const char *row, double ns, uint64_t iterations) {
	ct_log("BENCH name=%s ns=%.2f iterations=%llu", row, ns, (unsigned long long)iterations);
}

// A string made like printf makes one. The program is short-lived and
// never frees these.
static char *ct_format(const char *text, ...) __attribute__((format(printf, 1, 2)));
static char *ct_format(const char *text, ...) {
	va_list arguments;
	va_start(arguments, text);
	int length = vsnprintf(NULL, 0, text, arguments);
	va_end(arguments);
	char *result = malloc((size_t)length + 1);
	if(!result)
		fail("memory");
	va_start(arguments, text);
	vsnprintf(result, (size_t)length + 1, text, arguments);
	va_end(arguments);
	return result;
}

// What the file `path` holds, or NULL if it cannot be read.
static char *ct_read(const char *path) {
	FILE *file = fopen(path, "r");
	if(!file)
		return NULL;
	size_t size = 0, capacity = 4096;
	char *text = malloc(capacity);
	while(text) {
		size += fread(text + size, 1, capacity - size - 1, file);
		if(size < capacity - 1)
			break;
		capacity *= 2;
		text = realloc(text, capacity);
	}
	fclose(file);
	if(text)
		text[size] = 0;
	return text;
}

// The last line of the file `path`, for a reason.
static const char *ct_last_line(const char *path) {
	char *text = ct_read(path);
	if(!text)
		return "it printed nothing";
	size_t length = strlen(text);
	while(length > 0 && (text[length - 1] == '\n' || text[length - 1] == ' '))
		text[--length] = 0;
	char *line = strrchr(text, '\n');
	if(length == 0)
		return "it printed nothing";
	return line ? line + 1 : text;
}

// Where the last command's output went.
static char *ct_output(void) {
	return ct_format("%s/output.txt", ct_work);
}

// Starts `argv`, a program by its path or by a name PATH leads to, with
// no standard input and its output and error in the descriptor `output`,
// or on the null device if that is -1. Gives its number, or -1.
static pid_t ct_spawn(char *const argv[], int output) {
	int null = open("/devices/null", O_RDWR);
	if(null < 0)
		return -1;
	posix_spawn_file_actions_t actions;
	posix_spawn_file_actions_init(&actions);
	int into = output >= 0 ? output : null;
	posix_spawn_file_actions_adddup2(&actions, null, 0);
	posix_spawn_file_actions_adddup2(&actions, into, 1);
	posix_spawn_file_actions_adddup2(&actions, into, 2);
	pid_t pid;
	int error = posix_spawnp(&pid, argv[0], &actions, NULL, argv, environ);
	posix_spawn_file_actions_destroy(&actions);
	close(null);
	return error ? -1 : pid;
}

// The last command started, its program's name and the arguments after
// its folders, which the kernel log names if it is stuck, and its number.
static char ct_command[160];
static pid_t ct_command_pid = -1;

// Starts the program `first`, then `prefix`'s `count` arguments and the
// NULL-ended `arguments`, with its output in the file `into`, or on the
// null device if that is NULL. Gives its number, or -1.
static pid_t ct_vstart(const char *into, const char *const *prefix, size_t count, va_list arguments) {
	const char *argv[CT_ARGUMENTS];
	for(size_t i = 0; i < count; i++)
		argv[i] = prefix[i];
	size_t given = count;
	for(const char *argument; (argument = va_arg(arguments, const char *)) && count < CT_ARGUMENTS - 1;)
		argv[count++] = argument;
	argv[count] = NULL;
	const char *name = strrchr(argv[0], '/');
	int at = snprintf(ct_command, sizeof(ct_command), "%s", name ? name + 1 : argv[0]);
	for(size_t i = given; i < count && at >= 0 && (size_t)at < sizeof(ct_command); i++)
		at += snprintf(ct_command + at, sizeof(ct_command) - (size_t)at, " %s", argv[i]);
	ct_command_pid = -1;
	int output = -1;
	if(into) {
		output = open(into, O_WRONLY | O_CREAT | O_TRUNC, 0600);
		if(output < 0)
			return -1;
	}
	pid_t pid = ct_spawn((char *const *)argv, output);
	if(output >= 0)
		close(output);
	ct_command_pid = pid;
	return pid;
}

// Whether the command `ct_wait` waits for has run for CT_STEP_SECONDS.
static volatile sig_atomic_t ct_overdue;

// Marks the wait overdue, which ends it with EINTR, and comes again a
// little later in case the wait had not begun.
static void ct_alarm(int signal) {
	(void)signal;
	ct_overdue = 1;
	alarm(1);
}

// The value of `key` in a line of `/processes/N/threads`, `key=VALUE`
// among words, or "-".
static const char *ct_field(const char *line, const char *key) {
	size_t length = strlen(key);
	for(const char *at = line; (at = strstr(at, key)); at += length) {
		if((at == line || at[-1] == ' ') && at[length] == '=') {
			at += length + 1;
			return ct_format("%.*s", (int)strcspn(at, " "), at);
		}
	}
	return "-";
}

// Logs the threads of the processes in the containers' domains, those
// below the person's own (`people/NAME/CONTAINER`, and below), as
// `posix-bench: ct_stuck:` lines short enough for the kernel log's 200
// bytes: what each waits for, the CPU it last ran on, its CPU time in
// user mode and in the kernel, and its switches, voluntary and not.
static void ct_show_threads(void) {
	DIR *processes = opendir("/processes");
	if(!processes)
		return;
	int shown = 0;
	for(struct dirent *entry; shown < CT_LOOK_LINES && (entry = readdir(processes));) {
		if(entry->d_name[0] < '0' || entry->d_name[0] > '9')
			continue;
		char *status = ct_read(ct_format("/processes/%s/status", entry->d_name));
		char *domain = status ? strstr(status, "domain: people/") : NULL;
		if(!domain)
			continue;
		domain += strlen("domain: people/");
		domain[strcspn(domain, "\n")] = 0;
		char *container = strchr(domain, '/');
		if(!container)
			continue;
		char *threads = ct_read(ct_format("/processes/%s/threads", entry->d_name));
		for(char *line = threads ? strtok(threads, "\n") : NULL; line && shown < CT_LOOK_LINES;
		    line = strtok(NULL, "\n"), shown++) {
			const char *waits = ct_field(line, "waits");
			const char *doing = strcmp(waits, "-") != 0 ? ct_format("waits=%s", waits) : ct_field(line, "run");
			ct_log("posix-bench: ct_stuck: %.23s %s/%s %s %s cpu=%s u=%s k=%s sw=%s/%s", container + 1,
			       entry->d_name, ct_field(line, "number"), ct_field(line, "name"), doing, ct_field(line, "cpu"),
			       ct_field(line, "user_ns"), ct_field(line, "system_ns"), ct_field(line, "voluntary_switches"),
			       ct_field(line, "involuntary_switches"));
		}
	}
	closedir(processes);
	if(shown == 0)
		ct_log("posix-bench: ct_stuck: no container's process is listed");
}

// Waits for `pid` and gives its exit status, or -1 if it did not exit or
// ran for CT_STEP_SECONDS: then the kernel log names it and shows the
// containers' threads, and it is killed.
static int ct_wait(pid_t pid) {
	struct sigaction action = {.sa_handler = ct_alarm};
	sigemptyset(&action.sa_mask);
	ct_overdue = 0;
	if(sigaction(SIGALRM, &action, NULL) != 0)
		fail("sigaction");
	alarm(CT_STEP_SECONDS);
	int status;
	pid_t done;
	while((done = waitpid(pid, &status, 0)) < 0 && errno == EINTR && !ct_overdue)
		;
	alarm(0);
	if(ct_overdue && done != pid) {
		ct_log("posix-bench: ct_stuck: %s has run for %d s, and is killed",
		       pid == ct_command_pid ? ct_command : ct_format("process %d", (int)pid), CT_STEP_SECONDS);
		ct_show_threads();
		sleep(CT_LOOK_SECONDS);
		ct_show_threads();
		kill(pid, SIGKILL);
		while((done = waitpid(pid, &status, 0)) < 0 && errno == EINTR)
			;
		return -1;
	}
	if(done != pid)
		return -1;
	return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
}

// Starts hull with the state of this run, and then the NULL-ended
// `arguments`, its output in the file `into` or on the null device if that
// is NULL: its number, or -1.
static pid_t ct_hull_vstart(const char *into, va_list arguments) {
	const char *prefix[] = {CT_HULL, "--root", NULL};
	prefix[2] = ct_format("%s/hull", ct_work);
	return ct_vstart(into, prefix, 3, arguments);
}

static pid_t ct_hull_start(const char *into, ...) {
	va_list arguments;
	va_start(arguments, into);
	pid_t pid = ct_hull_vstart(into, arguments);
	va_end(arguments);
	return pid;
}

// Runs hull to its end: its exit status, or -1.
static int ct_hull(const char *into, ...) {
	va_list arguments;
	va_start(arguments, into);
	pid_t pid = ct_hull_vstart(into, arguments);
	va_end(arguments);
	return pid < 0 ? -1 : ct_wait(pid);
}

// Podman with the folders of this run, and then the NULL-ended arguments,
// run to its end; its exit status, or -1. It is given the cgroup manager
// and the event log of the Linux side's Podman, which are Dukovo's own
// settings too.
static int ct_podman(const char *into, ...) {
	const char *prefix[] = {CT_PODMAN, "--root", NULL, "--runroot", NULL, "--cgroup-manager",
	                        "cgroupfs", "--events-backend", "file"};
	prefix[2] = ct_format("%s/podman/storage", ct_work);
	prefix[4] = ct_format("%s/podman/run", ct_work);
	va_list arguments;
	va_start(arguments, into);
	pid_t pid = ct_vstart(into, prefix, sizeof(prefix) / sizeof(prefix[0]), arguments);
	va_end(arguments);
	return pid < 0 ? -1 : ct_wait(pid);
}

// The text with each `token` in it put as `value`, in a new string.
static char *ct_replace(const char *text, const char *token, const char *value) {
	size_t count = 0, token_length = strlen(token);
	for(const char *at = text; (at = strstr(at, token)); at += token_length)
		count++;
	char *result = malloc(strlen(text) + count * strlen(value) + 1), *to = result;
	if(!result)
		fail("memory");
	while(*text) {
		if(!strncmp(text, token, token_length)) {
			size_t length = strlen(value);
			memcpy(to, value, length);
			to += length;
			text += token_length;
		} else {
			*to++ = *text++;
		}
	}
	*to = 0;
	return result;
}

// Makes the bundle `name` in this run's folder from the disk's `config.json`
// for it, with this machine's folders and alice's numbers put in. Gives its
// folder, or NULL with the reason in `why`.
static char *ct_bundle(const char *name, char *why, size_t why_size) {
	char *source = ct_format("%s/%s/%s.json", ct_dir, CT_CONFIGS, name);
	char *text = ct_read(source);
	if(!text) {
		snprintf(why, why_size, "the disk has no %s", source);
		return NULL;
	}
	text = ct_replace(text, "\"@UID@\"", ct_format("%u", (unsigned)getuid()));
	text = ct_replace(text, "\"@GID@\"", ct_format("%u", (unsigned)getgid()));
	text = ct_replace(text, "@ROOTFS@", ct_rootfs);
	text = ct_replace(text, "@DIR@", ct_dir);
	char *folder = ct_format("%s/bundles/%s", ct_work, name);
	char *config = ct_format("%s/config.json", folder);
	char *bundles = ct_format("%s/bundles", ct_work);
	if((mkdir(bundles, 0700) != 0 && errno != EEXIST) || (mkdir(folder, 0700) != 0 && errno != EEXIST)) {
		snprintf(why, why_size, "cannot make %s: %s", folder, strerror(errno));
		return NULL;
	}
	FILE *file = fopen(config, "w");
	if(!file || fputs(text, file) < 0 || fclose(file) != 0) {
		snprintf(why, why_size, "cannot write %s: %s", config, strerror(errno));
		return NULL;
	}
	return folder;
}

// Unpacks busybox's image into this run's folder of layers and finds the
// folder of its root: `hull image unpack` writes the top layer's chain id.
static int ct_unpack(char *why, size_t why_size) {
	char *layout = ct_format("%s/%s", ct_dir, CT_LAYOUT);
	ct_store = ct_format("%s/containers", ct_work);
	char *output = ct_output();
	char *chain = NULL;
	if(ct_hull(output, "image", "unpack", layout, ct_store, NULL) == 0)
		chain = ct_read(output);
	if(!chain || !chain[0]) {
		snprintf(why, why_size, "hull image unpack of %s failed: %s", layout, ct_last_line(output));
		return -1;
	}
	chain[strcspn(chain, "\n")] = 0;
	ct_rootfs = ct_format("%s/layers/%s", ct_store, chain);
	return 0;
}

// `ct_start`: the average of `hull run` over CT_ROUNDS runs, each a
// container made, started, waited for and deleted.
static void ct_start(const char *bundle) {
	uint64_t began = now_ns();
	for(int round = 0; round < CT_ROUNDS; round++) {
		int status = ct_hull(NULL, "run", "--bundle", bundle, ct_format("ob-bench-%d", round), NULL);
		if(status != 0) {
			ct_why("ct_start", "hull run ended with status %d in round %d", status, round);
			return;
		}
	}
	ct_row("ct_start", (double)(now_ns() - began) / CT_ROUNDS, CT_ROUNDS);
}

// `ct_exec`: the average of `hull exec` of `true` over CT_ROUNDS runs in a
// container that is created and started first and killed and deleted last.
static void ct_exec(const char *bundle) {
	const char *id = "ob-bench-exec";
	int running = ct_hull(NULL, "create", "--bundle", bundle, id, NULL) == 0
	              && ct_hull(NULL, "start", id, NULL) == 0;
	int failed = !running;
	uint64_t began = now_ns();
	for(int round = 0; !failed && round < CT_ROUNDS; round++)
		failed = ct_hull(NULL, "exec", id, "/bin/busybox", "true", NULL) != 0;
	uint64_t ended = now_ns();
	ct_hull(NULL, "kill", id, "KILL", NULL);
	ct_hull(NULL, "delete", "--force", id, NULL);
	if(failed)
		ct_why("ct_exec", "%s", running ? "hull exec of true failed in the running container"
		                                : "hull could not create and start the container");
	else
		ct_row("ct_exec", (double)(ended - began) / CT_ROUNDS, CT_ROUNDS);
}

// `ct_freeze`: the average of `hull pause` and then `hull resume` over
// CT_ROUNDS rounds, of a container that is created and started first and
// killed and deleted last.
static void ct_freeze(const char *bundle) {
	const char *id = "ob-bench-freeze";
	int running = ct_hull(NULL, "create", "--bundle", bundle, id, NULL) == 0
	              && ct_hull(NULL, "start", id, NULL) == 0;
	int failed = !running;
	uint64_t began = now_ns();
	for(int round = 0; !failed && round < CT_ROUNDS; round++)
		failed = ct_hull(NULL, "pause", id, NULL) != 0 || ct_hull(NULL, "resume", id, NULL) != 0;
	uint64_t ended = now_ns();
	ct_hull(NULL, "kill", id, "KILL", NULL);
	ct_hull(NULL, "delete", "--force", id, NULL);
	if(failed)
		ct_why("ct_freeze", "%s", running ? "hull pause or hull resume failed in the running container"
		                                  : "hull could not create and start the container");
	else
		ct_row("ct_freeze", (double)(ended - began) / CT_ROUNDS, CT_ROUNDS);
}

// The server of `ct_tcp_carried`, on this machine: a child that takes one
// connection and answers each request of CT_EXCHANGE_BYTES bytes with as
// many, as pingpong's server does, then exits. Gives its number, or -1.
static pid_t ct_serve(void) {
	int listener = socket(AF_INET, SOCK_STREAM, 0);
	int on = 1;
	struct sockaddr_in to = {.sin_family = AF_INET, .sin_port = htons(CT_PORT)};
	if(listener < 0 || setsockopt(listener, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on)) != 0
	   || bind(listener, (struct sockaddr *)&to, sizeof(to)) != 0 || listen(listener, 1) != 0)
		return -1;
	pid_t pid = fork();
	if(pid != 0) {
		close(listener);
		return pid;
	}
	int fd = accept(listener, NULL, NULL);
	if(fd < 0 || setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof(on)) != 0)
		_exit(1);
	char buffer[CT_EXCHANGE_BYTES];
	for(;;) {
		size_t done = 0;
		while(done < sizeof(buffer)) {
			ssize_t n = read(fd, buffer + done, sizeof(buffer) - done);
			if(n <= 0)
				_exit(0);
			done += (size_t)n;
		}
		if(write(fd, buffer, sizeof(buffer)) != (ssize_t)sizeof(buffer))
			_exit(0);
	}
}

// Runs the client container of `bundle`, which prints `ns_per_exchange N`,
// and reports `row` from it.
static void ct_client(const char *row, const char *bundle) {
	char *output = ct_output();
	int status = ct_hull(output, "run", "--bundle", bundle, "ob-bench-client", NULL);
	char *text = ct_read(output);
	const char *line = text ? strstr(text, "ns_per_exchange ") : NULL;
	if(status == 0 && line)
		ct_row(row, strtod(line + strlen("ns_per_exchange "), NULL), CT_EXCHANGES);
	else
		ct_why(row, "the client container ended with status %d: %s", status, ct_last_line(output));
}

// Whether the container `id` runs on its segment at `address`, as `hull
// state` says it.
static int ct_listening(const char *id, const char *address) {
	char *output = ct_output();
	if(ct_hull(output, "state", id, NULL) != 0)
		return 0;
	char *text = ct_read(output);
	return text && strstr(text, "\"status\": \"running\"")
	       && strstr(text, ct_format("\"ipv4\": \"%s\"", address));
}

// `ct_tcp_segment`: pingpong in a container serves on the segment, and
// pingpong in another container on it times its exchanges with it.
static void ct_tcp_segment(const char *server, const char *client) {
	const char *id = "ob-bench-server";
	pid_t pid = ct_hull_start(NULL, "run", "--bundle", server, id, NULL);
	if(pid < 0) {
		ct_why("ct_tcp_segment", "hull could not start the server's container: %s",
		       strerror(errno));
		return;
	}
	int up = 0;
	for(int tries = 0; !up && tries < CT_WAIT_SECONDS; tries++) {
		up = ct_listening(id, CT_FIRST);
		if(!up)
			sleep(1);
	}
	if(up)
		ct_client("ct_tcp_segment", client);
	else
		ct_why("ct_tcp_segment", "the server's container did not run at %s within %d s", CT_FIRST,
		       CT_WAIT_SECONDS);
	ct_hull(NULL, "kill", id, "KILL", NULL);
	ct_wait(pid);
	ct_hull(NULL, "delete", "--force", id, NULL);
}

// `ct_tcp_carried`: pingpong in a container times its exchanges with this
// program's own server, which it reaches at the segment's gateway.
static void ct_tcp_carried(const char *client) {
	pid_t server = ct_serve();
	if(server < 0) {
		ct_why("ct_tcp_carried", "this program cannot serve on port %d: %s", CT_PORT,
		       strerror(errno));
		return;
	}
	ct_client("ct_tcp_carried", client);
	kill(server, SIGKILL);
	ct_wait(server);
}

// The rows of hull: a container's start and exec, each from a bundle of
// busybox's image, and the TCP rows on a network that hull makes.
static void ct_hull_rows(void) {
	char why[400];
	if(ct_unpack(why, sizeof(why)) != 0) {
		for(const char *const *row = (const char *const[]){"ct_start", "ct_exec", "ct_freeze",
		                                                  "sched_switch_limited", "ct_tcp_segment",
		                                                  "ct_tcp_carried", NULL};
		    *row; row++)
			ct_why(*row, "%s", why);
		return;
	}
	char *run = ct_bundle("run", why, sizeof(why));
	if(run)
		ct_start(run);
	else
		ct_why("ct_start", "%s", why);
	char *exec = ct_bundle("exec", why, sizeof(why));
	if(exec)
		ct_exec(exec);
	else
		ct_why("ct_exec", "%s", why);
	char *freeze = ct_bundle("freeze", why, sizeof(why));
	if(freeze)
		ct_freeze(freeze);
	else
		ct_why("ct_freeze", "%s", why);
	char *program = ct_format("%s/%s", ct_dir, CT_PINGPONG);
	char *limited = ct_bundle("limited", why, sizeof(why));
	if(limited && access(program, F_OK) == 0)
		ct_client("sched_switch_limited", limited);
	else
		ct_why("sched_switch_limited", "%s", limited ? "the disk has no pingpong" : why);
	char *server = ct_bundle("server", why, sizeof(why));
	char *segment_client = server ? ct_bundle("client", why, sizeof(why)) : NULL;
	char *carried_client = segment_client ? ct_bundle("carried", why, sizeof(why)) : NULL;
	if(carried_client && access(program, F_OK) != 0)
		snprintf(why, sizeof(why), "the disk has no %s, which ob bench builds with a C compiler",
		         program);
	else if(carried_client && ct_hull(ct_output(), "network", "create", "--subnet", CT_PREFIX,
	                                  CT_SEGMENT, NULL) != 0)
		snprintf(why, sizeof(why), "hull network create failed: %s", ct_last_line(ct_output()));
	else if(carried_client) {
		ct_tcp_segment(server, segment_client);
		ct_tcp_carried(carried_client);
		return;
	}
	ct_why("ct_tcp_segment", "%s", why);
	ct_why("ct_tcp_carried", "%s", why);
}

// The images' full names, from the disk's file of `busybox NAME` and
// `nginx NAME` lines; false if it lacks either.
static int ct_images(void) {
	char *text = ct_read(ct_format("%s/%s", ct_dir, CT_IMAGES));
	if(!text)
		return 0;
	for(char *line = strtok(text, "\n"); line; line = strtok(NULL, "\n")) {
		if(!strncmp(line, "busybox ", 8))
			ct_busybox = line + 8;
		else if(!strncmp(line, "nginx ", 6))
			ct_nginx_image = line + 6;
	}
	return ct_busybox && ct_nginx_image;
}

// Loads the image archive `NAME.tar` of the disk into Podman's storage.
static int ct_load(const char *name) {
	return ct_podman(ct_output(), "load", "-i", ct_format("%s/%s.tar", ct_dir, name), NULL);
}

// `ct_podman_run`: the average of `podman run --rm busybox true` over
// CT_ROUNDS runs after one that is not counted.
static void ct_podman_run(void) {
	if(ct_podman(ct_output(), "run", "--rm", ct_busybox, "true", NULL) != 0) {
		ct_why("ct_podman_run", "podman could not run busybox: %s", ct_last_line(ct_output()));
		return;
	}
	uint64_t began = now_ns();
	for(int round = 0; round < CT_ROUNDS; round++) {
		if(ct_podman(NULL, "run", "--rm", ct_busybox, "true", NULL) != 0) {
			ct_why("ct_podman_run", "podman run of busybox failed in round %d", round);
			return;
		}
	}
	ct_row("ct_podman_run", (double)(now_ns() - began) / CT_ROUNDS, CT_ROUNDS);
}

// Starts nginx's container, with the settings of the disk in place of the
// image's default server and its port published, and waits until nginx
// says its workers started. Gives the reason if it cannot.
static const char *ct_nginx_start(void) {
	if(ct_load("nginx") != 0)
		return "podman could not load the nginx image";
	char *conf = ct_format("%s/%s:/etc/nginx/conf.d:ro", ct_dir, CT_NGINX_CONF);
	if(ct_podman(ct_output(), "run", "--detach", "--name", CT_NGINX_NAME, "-p",
	             CT_NGINX_PORT ":80", "-v", conf, ct_nginx_image, NULL) != 0)
		return "podman could not run nginx's container";
	for(int tries = 0; tries < CT_WAIT_SECONDS; tries++) {
		char *logs = ct_output();
		if(ct_podman(logs, "logs", CT_NGINX_NAME, NULL) != 0)
			return "podman could not read nginx's log";
		char *text = ct_read(logs);
		if(text && strstr(text, "start worker process"))
			return NULL;
		sleep(1);
	}
	return "nginx did not start";
}

// Runs `program` and then the NULL-ended arguments to its end, as ct_hull
// does.
static int ct_program(const char *into, const char *program, ...) {
	const char *prefix[] = {program};
	va_list arguments;
	va_start(arguments, program);
	pid_t pid = ct_vstart(into, prefix, 1, arguments);
	va_end(arguments);
	return pid < 0 ? -1 : ct_wait(pid);
}

// `ct_nginx`: the passes of `serverbench --http` against nginx in the
// container, whose lines for the row are printed as they come.
static void ct_nginx(void) {
	const char *why = ct_nginx_start();
	if(!why) {
		char *output = ct_output();
		int status = ct_program(output, CT_SERVERBENCH, "--http", CT_NGINX_PORT, "index.html",
		                        "ct_nginx", NULL);
		char *text = ct_read(output);
		int rows = 0;
		for(char *line = text ? strtok(text, "\n") : NULL; line; line = strtok(NULL, "\n")) {
			if(!strncmp(line, "BENCH name=ct_nginx ", strlen("BENCH name=ct_nginx "))) {
				ct_log("%s", line);
				rows++;
			}
		}
		if(!rows)
			why = ct_format("serverbench ended with status %d: %s", status, ct_last_line(output));
	}
	if(why)
		ct_why("ct_nginx", "%s", why);
	// A container that never started is not there to remove.
	ct_podman(NULL, "rm", "--force", CT_NGINX_NAME, NULL);
}

// Starts the container of the checkpoint rows, which writes CT_HOLD_MIB MiB
// and says so, with the disk for its program. Gives the reason if it cannot.
static const char *ct_checkpoint_start(void) {
	char *disk = ct_format("%s:/bench:ro", ct_dir);
	char *program = ct_format("/bench/%s", CT_PINGPONG);
	char *held = ct_format("held %s MiB", CT_HOLD_MIB);
	if(access(ct_format("%s/%s", ct_dir, CT_PINGPONG), F_OK) != 0)
		return "the disk has no pingpong, which ob bench builds with a C compiler";
	if(ct_podman(ct_output(), "run", "--detach", "--name", CT_CHECKPOINT_NAME, "-v", disk,
	             ct_busybox, program, "hold", CT_HOLD_MIB, NULL) != 0)
		return "podman could not run the container that holds memory";
	for(int tries = 0; tries < CT_WAIT_SECONDS; tries++) {
		char *logs = ct_output();
		if(ct_podman(logs, "logs", CT_CHECKPOINT_NAME, NULL) != 0)
			return "podman could not read the log of the container that holds memory";
		char *text = ct_read(logs);
		if(text && strstr(text, held))
			return NULL;
		sleep(1);
	}
	return "the container did not hold its memory";
}

// `ct_checkpoint` and `ct_restore`: the average of a checkpoint that leaves
// the container running, and of a restore after a checkpoint that stops it,
// which is not counted.
static void ct_checkpoint_rows(void) {
	const char *why = ct_checkpoint_start();
	uint64_t checkpointed = 0, restored = 0;
	for(int round = 0; !why && round < CT_CHECKPOINT_ROUNDS; round++) {
		uint64_t began = now_ns();
		if(ct_podman(ct_output(), "container", "checkpoint", "--leave-running",
		             CT_CHECKPOINT_NAME, NULL) != 0)
			why = "podman could not checkpoint the container";
		checkpointed += now_ns() - began;
	}
	for(int round = 0; !why && round < CT_CHECKPOINT_ROUNDS; round++) {
		if(ct_podman(ct_output(), "container", "checkpoint", CT_CHECKPOINT_NAME, NULL) != 0) {
			why = "podman could not checkpoint the container and stop it";
			break;
		}
		uint64_t began = now_ns();
		if(ct_podman(ct_output(), "container", "restore", CT_CHECKPOINT_NAME, NULL) != 0)
			why = "podman could not restore the container";
		restored += now_ns() - began;
	}
	if(why) {
		ct_why("ct_checkpoint", "%s: %s", why, ct_last_line(ct_output()));
		ct_why("ct_restore", "%s", why);
	} else {
		ct_row("ct_checkpoint", (double)checkpointed / CT_CHECKPOINT_ROUNDS, CT_CHECKPOINT_ROUNDS);
		ct_row("ct_restore", (double)restored / CT_CHECKPOINT_ROUNDS, CT_CHECKPOINT_ROUNDS);
	}
	// A container that never started is not there to remove.
	ct_podman(NULL, "rm", "--force", CT_CHECKPOINT_NAME, NULL);
}

// The rows of Podman, which loads the images once, untimed.
static void ct_podman_rows(void) {
	const char *why = NULL;
	if(!ct_images())
		why = "the disk's file of images names no busybox and nginx";
	else if(ct_load("busybox") != 0)
		why = ct_format("podman could not load the busybox image: %s", ct_last_line(ct_output()));
	if(why) {
		ct_why("ct_podman_run", "%s", why);
		ct_why("ct_nginx", "%s", why);
		ct_why("ct_checkpoint", "%s", why);
		ct_why("ct_restore", "%s", why);
		return;
	}
	ct_podman_run();
	ct_nginx();
	ct_checkpoint_rows();
}

// Makes a folder of this run's, which may be there.
static void ct_make(const char *path) {
	if(mkdir(path, 0700) != 0 && errno != EEXIST)
		fail(path);
}

// Runs the rows with the disk mounted at `dir`, in a folder of alice's home
// that the machine does not keep: it is powered off after the run.
static void containers(const char *dir) {
	const char *home = getenv("HOME");
	ct_dir = dir;
	ct_work = ct_format("%s/ct-bench", home && home[0] ? home : "/tmp");
	ct_make(ct_work);
	ct_make(ct_format("%s/hull", ct_work));
	ct_make(ct_format("%s/podman", ct_work));
	ct_hull_rows();
	ct_podman_rows();
}
#endif

int main(int argc, char **argv) {
	if(argc > 1 && !strcmp(argv[1], "--exit"))
		return 0;
	if(argc > 1 && !strcmp(argv[1], "--scaling")) {
		scaling();
		printf("posix-bench: done\n");
		fflush(stdout);
		return 0;
	}
	const char *disk_path = NULL, *nvme_path = NULL, *sd_path = NULL, *disc_path = NULL;
	const char *btrfs_path = NULL;
	const char *git = NULL;
	const char *containers_path = NULL;
	int networked = 0;
	for(int i = 1; i < argc; i++) {
		if(!strcmp(argv[i], "--network"))
			networked = 1;
		else if(i + 1 < argc && !strcmp(argv[i], "--disk"))
			disk_path = device(argv[++i]);
		else if(i + 1 < argc && !strcmp(argv[i], "--nvme"))
			nvme_path = device(argv[++i]);
		else if(i + 1 < argc && !strcmp(argv[i], "--sd"))
			sd_path = device(argv[++i]);
		else if(i + 1 < argc && !strcmp(argv[i], "--disc"))
			disc_path = device(argv[++i]);
		else if(i + 1 < argc && !strcmp(argv[i], "--btrfs"))
			btrfs_path = argv[++i];
		else if(i + 1 < argc && !strcmp(argv[i], "--git"))
			git = argv[++i];
		else if(i + 1 < argc && !strcmp(argv[i], "--containers"))
			containers_path = argv[++i];
	}
	const char *self = argv[0];
	if(!self || !strchr(self, '/')) {
		printf("posix-bench: run me by my path, which the exec benchmark runs again\n");
		return 2;
	}
	if(containers_path) {
#ifdef __radix__
		containers(containers_path);
		printf("posix-bench: done\n");
		fflush(stdout);
		return 0;
#else
		printf("posix-bench: --containers runs Dukovo's side of the container rows\n");
		return 2;
#endif
	}
	int cpus[2];
	int count = allowed_cpus(cpus, 2);
	if(count == 0)
		fail("finding a CPU");
	home_cpu = cpus[0];
	pin(home_cpu);
	clock_row("cpu_cycle_cold", 0, 100000);
	clock_row("cpu_cycle", 250, 1000000);
	fork_wait(2000);
	fork_exec_wait(self, 500);
	pipe_throughput();
	signal_delivery(100000);
	poll_ready(100000);
	futex_pingpong("posix_futex_same_cpu", cpus[0], 50000, 0);
	if(count > 1) {
		futex_pingpong("posix_futex_cross_cpu", cpus[1], 50000, 0);
		// A pair that does nothing between turns can pass a turn back
		// before the other thread is asleep, and then never sleep, if
		// the wake-ups are quick enough; this row times only wake-ups
		// of a thread that is.
		futex_pingpong("posix_futex_asleep_cross_cpu", cpus[1], 20000, ASLEEP_HOLD_NS);
	}
	futex_processes("posix_futex_shared_same_cpu", cpus[0], 50000);
	if(count > 1)
		futex_processes("posix_futex_shared_cross_cpu", cpus[1], 50000);
	if(disk_path)
		disk(disk_path, DISK_VIRTIO);
	if(nvme_path)
		disk(nvme_path, DISK_NVME);
	if(sd_path)
		disk(sd_path, DISK_SD);
	if(disc_path)
		disc(disc_path);
	// The virtio disk again, which stays encrypted from here on.
	if(disk_path)
		encrypted_disk(disk_path);
	if(btrfs_path)
		btrfs(btrfs_path);
	if(git)
		git_status(git, 50);
	// After the disks: the process of idle sockets beside the network rows
	// frees its memory when it ends, which leaves the pages a later row
	// gets apart. An SD card's transfer takes a descriptor for each run of
	// pages that lie together, and QEMU's emulation of each costs time.
	if(networked)
		network(cpus, count);
	// After the network rows: each event row makes 1,001 pipes of 64 KiB,
	// whose freeing leaves pages apart in the same way; TCP's throughput
	// took 46% more instructions per MiB after them.
	events_idle(20000);
	poll_idle(2000);
	// Last: the settled clock again, which shows whether it held through
	// the run.
	clock_row("cpu_cycle_end", 250, 1000000);
	printf("posix-bench: done\n");
	fflush(stdout);
	return 0;
}
