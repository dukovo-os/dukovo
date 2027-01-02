// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// poll, ppoll, select and pselect: readiness, timeouts, the end of a
// pipe, bad descriptors, waking when another process writes, the signal
// mask ppoll and pselect wait with, and more descriptors than the
// kernel's capability cache holds, a poller that sleeps through other
// processes' polls, and one that sleeps through the reads of what it
// wrote.

#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/select.h>
#include <sys/socket.h>

#include "check.h"

static void readiness(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	struct pollfd entries[3] = {
			{.fd = fds[0], .events = POLLIN},
			{.fd = fds[1], .events = POLLOUT},
			{.fd = -1, .events = POLLIN},
	};
	CHECK(poll(entries, 3, 0) == 1);
	CHECK(entries[0].revents == 0 && entries[1].revents == POLLOUT && entries[2].revents == 0);
	CHECK(write(fds[1], "a", 1) == 1);
	CHECK(poll(entries, 3, 0) == 2);
	CHECK(entries[0].revents == POLLIN);
	// The normal-data names are POLLIN's and POLLOUT's.
	struct pollfd normal[2] = {
			{.fd = fds[0], .events = POLLRDNORM},
			{.fd = fds[1], .events = POLLWRNORM},
	};
	CHECK(poll(normal, 2, 0) == 2);
	CHECK(normal[0].revents == POLLRDNORM && normal[1].revents == POLLWRNORM);
	// The end: the reader sees POLLHUP, with the data still to read.
	close(fds[1]);
	CHECK(poll(entries, 1, 0) == 1 && (entries[0].revents & POLLHUP));
	CHECK(entries[0].revents & POLLIN);
	char byte;
	CHECK(read(fds[0], &byte, 1) == 1);
	CHECK(poll(entries, 1, 0) == 1 && entries[0].revents == POLLHUP);
	close(fds[0]);
	// A writer whose reader has gone sees POLLERR.
	CHECK(pipe(fds) == 0);
	close(fds[0]);
	struct pollfd writer = {.fd = fds[1], .events = POLLOUT};
	CHECK(poll(&writer, 1, 0) == 1 && (writer.revents & POLLERR));
	close(fds[1]);
	// A descriptor that is not open.
	struct pollfd bad = {.fd = 900, .events = POLLIN};
	CHECK(poll(&bad, 1, 0) == 1 && bad.revents == POLLNVAL);
}

static void timeouts(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	struct pollfd entry = {.fd = fds[0], .events = POLLIN};
	long long start = check_now_ns();
	CHECK(poll(&entry, 1, 50) == 0);
	long long took = check_now_ns() - start;
	CHECK(took >= 45000000 && took < 2000000000);
	// No descriptors at all: a sleep.
	start = check_now_ns();
	CHECK(poll(NULL, 0, 30) == 0);
	CHECK(check_now_ns() - start >= 25000000);
	// Waking when another process writes.
	pid_t pid = check_fork();
	if(pid == 0) {
		check_sleep_ms(30);
		write(fds[1], "w", 1);
		_exit(0);
	}
	start = check_now_ns();
	CHECK(poll(&entry, 1, -1) == 1 && entry.revents == POLLIN);
	took = check_now_ns() - start;
	CHECK(took >= 20000000 && took < 2000000000);
	CHECK_CHILD(pid);
	close(fds[0]);
	close(fds[1]);
}

static void selects(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	fd_set read_set, write_set;
	FD_ZERO(&read_set);
	FD_ZERO(&write_set);
	FD_SET(fds[0], &read_set);
	FD_SET(fds[1], &write_set);
	struct timeval timeout = {0, 0};
	CHECK(select(fds[1] + 1, &read_set, &write_set, NULL, &timeout) == 1);
	CHECK(!FD_ISSET(fds[0], &read_set) && FD_ISSET(fds[1], &write_set));
	CHECK(write(fds[1], "s", 1) == 1);
	FD_SET(fds[0], &read_set);
	FD_SET(fds[1], &write_set);
	CHECK(select(fds[1] + 1, &read_set, &write_set, NULL, &timeout) == 2);
	CHECK(FD_ISSET(fds[0], &read_set) && FD_ISSET(fds[1], &write_set));
	// A timeout with nothing ready.
	char byte;
	CHECK(read(fds[0], &byte, 1) == 1);
	FD_ZERO(&read_set);
	FD_SET(fds[0], &read_set);
	timeout.tv_usec = 30000;
	long long start = check_now_ns();
	CHECK(select(fds[0] + 1, &read_set, NULL, NULL, &timeout) == 0);
	CHECK(check_now_ns() - start >= 25000000);
	CHECK(!FD_ISSET(fds[0], &read_set));
	// Sets may end with the word that holds the last descriptor asked
	// for, so what is after it is not written.
	FD_SET(fds[0], &read_set);
	FD_SET((fds[0] / 64 + 1) * 64, &read_set);
	timeout.tv_usec = 0;
	CHECK(select(fds[0] + 1, &read_set, NULL, NULL, &timeout) == 0);
	CHECK(!FD_ISSET(fds[0], &read_set));
	CHECK(FD_ISSET((fds[0] / 64 + 1) * 64, &read_set));
	FD_ZERO(&read_set);
	// The end of the pipe is something to read.
	close(fds[1]);
	FD_SET(fds[0], &read_set);
	timeout.tv_usec = 0;
	CHECK(select(fds[0] + 1, &read_set, NULL, NULL, &timeout) == 1);
	close(fds[0]);
	// A descriptor that is not open.
	FD_ZERO(&read_set);
	FD_SET(900, &read_set);
	CHECK_ERROR(select(901, &read_set, NULL, NULL, &timeout), EBADF);
}

static volatile sig_atomic_t caught;

static void on_signal(int signal) {
	(void)signal;
	caught++;
}

// ppoll and pselect wait with the mask they are given, so a signal the
// program blocks can end the wait without a race.
static void masks(void) {
	struct sigaction action = {0};
	action.sa_handler = on_signal;
	sigemptyset(&action.sa_mask);
	sigaction(SIGUSR1, &action, NULL);
	sigset_t block, old, during;
	sigemptyset(&block);
	sigaddset(&block, SIGUSR1);
	sigprocmask(SIG_BLOCK, &block, &old);
	sigemptyset(&during);
	int fds[2];
	CHECK(pipe(fds) == 0);
	pid_t parent = getpid();
	for(int round = 0; round < 2; round++) {
		caught = 0;
		pid_t pid = check_fork();
		if(pid == 0) {
			check_sleep_ms(20);
			kill(parent, SIGUSR1);
			_exit(0);
		}
		if(round == 0) {
			struct pollfd entry = {.fd = fds[0], .events = POLLIN};
			struct timespec timeout = {5, 0};
			CHECK_ERROR(ppoll(&entry, 1, &timeout, &during), EINTR);
		} else {
			fd_set read_set;
			FD_ZERO(&read_set);
			FD_SET(fds[0], &read_set);
			struct timespec timeout = {5, 0};
			CHECK_ERROR(pselect(fds[0] + 1, &read_set, NULL, NULL, &timeout, &during), EINTR);
		}
		CHECK(caught == 1);
		sigset_t now;
		sigprocmask(SIG_BLOCK, NULL, &now);
		CHECK(sigismember(&now, SIGUSR1));
		CHECK_CHILD(pid);
	}
	sigprocmask(SIG_SETMASK, &old, NULL);
	signal(SIGUSR1, SIG_DFL);
	close(fds[0]);
	close(fds[1]);
}

// Files are always ready.
static void files(void) {
	int fd = open("/tmp/poll-file", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0);
	struct pollfd entry = {.fd = fd, .events = POLLIN | POLLOUT};
	CHECK(poll(&entry, 1, 0) == 1 && entry.revents == (POLLIN | POLLOUT));
	close(fd);
	unlink("/tmp/poll-file");
}

// A UDP socket bound to a port of 127.0.0.1 that the kernel picks.
static int udp_socket(void) {
	int fd = socket(AF_INET, SOCK_DGRAM, 0);
	CHECK(fd >= 0);
	struct sockaddr_in any;
	memset(&any, 0, sizeof(any));
	any.sin_family = AF_INET;
	any.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	CHECK(bind(fd, (struct sockaddr *)&any, sizeof(any)) == 0);
	return fd;
}

// Sends the UDP socket `fd` a datagram from itself.
static void send_to_self(int fd) {
	struct sockaddr_in self;
	socklen_t len = sizeof(self);
	CHECK(getsockname(fd, (struct sockaddr *)&self, &len) == 0);
	CHECK(sendto(fd, "d", 1, 0, (struct sockaddr *)&self, len) == 1);
}

// Whether each of the `count` entries got what `expected` says, naming
// each one that did not.
static int all_as_expected(const struct pollfd *entries, const short *expected, int count) {
	int wrong = 0;
	for(int i = 0; i < count; i++) {
		if(entries[i].revents != expected[i]) {
			printf("poll: entry %d (descriptor %d) got %#x, not %#x\n", i, entries[i].fd,
					entries[i].revents, expected[i]);
			wrong++;
		}
	}
	return wrong == 0;
}

// More entries than the kernel's capability cache holds (16): the kernel
// looks at them with the descriptor table locked once, and holds the
// network sockets, whose look waits for a lock of their own, eight at a
// time to look at with it let go (ADR 0354). Each kind of entry, wherever
// it is among the others, gets what it would get alone.
static void many(void) {
	enum { PAIRS = 10, ENTRIES = 4 * PAIRS + 5 };
	int pipes[PAIRS][2], udp[PAIRS];
	struct pollfd entries[ENTRIES];
	short expected[ENTRIES];
	int count = 0;
	for(int i = 0; i < PAIRS; i++) {
		CHECK(pipe(pipes[i]) == 0);
		udp[i] = udp_socket();
		// Every other pipe and socket has something to read.
		short readable = 0;
		if(i % 2 == 0) {
			CHECK(write(pipes[i][1], "p", 1) == 1);
			send_to_self(udp[i]);
			struct pollfd arrived = {.fd = udp[i], .events = POLLIN};
			CHECK(poll(&arrived, 1, 5000) == 1);
			readable = POLLIN;
		}
		entries[count] = (struct pollfd){.fd = pipes[i][0], .events = POLLIN};
		expected[count++] = readable;
		entries[count] = (struct pollfd){.fd = udp[i], .events = POLLIN};
		expected[count++] = readable;
		entries[count] = (struct pollfd){.fd = pipes[i][1], .events = POLLOUT};
		expected[count++] = POLLOUT;
		entries[count] = (struct pollfd){.fd = udp[i], .events = POLLOUT};
		expected[count++] = POLLOUT;
	}
	int pair[2];
	CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
	CHECK(write(pair[1], "u", 1) == 1);
	int directory = open("/tmp", O_RDONLY | O_DIRECTORY);
	CHECK(directory >= 0);
	int closed = dup(directory);
	CHECK(closed >= 0 && close(closed) == 0);
	entries[count] = (struct pollfd){.fd = pair[0], .events = POLLIN | POLLOUT};
	expected[count++] = POLLIN | POLLOUT;
	entries[count] = (struct pollfd){.fd = directory, .events = POLLIN};
	expected[count++] = POLLIN;
	entries[count] = (struct pollfd){.fd = -1, .events = POLLIN};
	expected[count++] = 0;
	entries[count] = (struct pollfd){.fd = closed, .events = POLLIN};
	expected[count++] = POLLNVAL;
	// Past the last slot of the descriptor table.
	entries[count] = (struct pollfd){.fd = 60000, .events = POLLIN};
	expected[count++] = POLLNVAL;
	CHECK(count == ENTRIES);
	int ready = 0;
	for(int i = 0; i < count; i++)
		ready += expected[i] != 0;
	CHECK(poll(entries, count, 0) == ready);
	CHECK(all_as_expected(entries, expected, count));

	// A wait on more than 16 holds every object at once, and wakes when
	// another process makes a pipe ready, then a socket.
	char byte;
	for(int i = 0; i < PAIRS; i += 2) {
		CHECK(read(pipes[i][0], &byte, 1) == 1);
		CHECK(recv(udp[i], &byte, 1, 0) == 1);
	}
	struct pollfd idle[2 * PAIRS + 1];
	short woken[2 * PAIRS + 1];
	int idle_count = 0;
	for(int i = 0; i < PAIRS; i++) {
		idle[idle_count++] = (struct pollfd){.fd = pipes[i][0], .events = POLLIN};
		idle[idle_count++] = (struct pollfd){.fd = udp[i], .events = POLLIN};
	}
	idle[idle_count++] = (struct pollfd){.fd = -1, .events = POLLIN};
	for(int round = 0; round < 2; round++) {
		// Pipe 7's read end, then socket 7.
		int target = 2 * 7 + round;
		memset(woken, 0, sizeof(woken));
		woken[target] = POLLIN;
		pid_t pid = check_fork();
		if(pid == 0) {
			check_sleep_ms(30);
			if(round == 0)
				CHECK(write(pipes[7][1], "w", 1) == 1);
			else
				send_to_self(udp[7]);
			check_exit_child();
		}
		CHECK(poll(idle, idle_count, 5000) == 1);
		CHECK(all_as_expected(idle, woken, idle_count));
		CHECK_CHILD(pid);
		if(round == 0)
			CHECK(read(pipes[7][0], &byte, 1) == 1);
		else
			CHECK(recv(udp[7], &byte, 1, 0) == 1);
	}
	for(int i = 0; i < PAIRS; i++) {
		close(pipes[i][0]);
		close(pipes[i][1]);
		close(udp[i]);
	}
	close(pair[0]);
	close(pair[1]);
	close(directory);
}

// The voluntary_switches of process `pid` from /processes/<pid>/status;
// -1 if it cannot be read.
static long voluntary_switches(pid_t pid) {
	char path[64];
	snprintf(path, sizeof(path), "/processes/%d/status", (int)pid);
	FILE *status = fopen(path, "r");
	if(!status)
		return -1;
	char line[128];
	long switches = -1;
	while(fgets(line, sizeof(line), status))
		if(sscanf(line, "voluntary_switches: %ld", &switches) == 1)
			break;
	fclose(status);
	return switches;
}

// Waits until process `pid` is asleep, which it is once its voluntary
// switches stop moving, and returns them.
static long switches_asleep(pid_t pid) {
	long switches = voluntary_switches(pid);
	long long deadline = check_now_ns() + 2000000000LL;
	for(;;) {
		check_sleep_ms(50);
		long now = voluntary_switches(pid);
		if(now >= 0 && now == switches)
			return switches;
		switches = now;
		if(check_now_ns() >= deadline) {
			CHECK(0 && "the sleeper's voluntary_switches stopped moving");
			return switches;
		}
	}
}

// A poll wakes only for what it polls. Before ADR 0558 every change to a
// polled pipe woke every poller in the system, so a process asleep in
// poll on a pipe nothing writes woke twice for each round of two other
// processes. Here the child sleeps in poll on such a pipe while the parent
// and a second child pass a byte back and forth over two other pipes,
// each waiting in poll before it reads; the sleeper's voluntary switches
// may move by at most 2 (a late first sleep) over all the rounds.
static void bystanders(void) {
	enum { ROUNDS = 2000 };
	int idle[2], to_child[2], to_parent[2];
	CHECK(pipe(idle) == 0);
	CHECK(pipe(to_child) == 0);
	CHECK(pipe(to_parent) == 0);
	pid_t sleeper = check_fork();
	if(sleeper == 0) {
		struct pollfd entry = {.fd = idle[0], .events = POLLIN};
		poll(&entry, 1, -1);
		check_exit_child();
	}
	CHECK(sleeper > 0);
	long switches = switches_asleep(sleeper);
	pid_t partner = check_fork();
	if(partner == 0) {
		struct pollfd entry = {.fd = to_child[0], .events = POLLIN};
		char byte;
		for(int round = 0; round < ROUNDS; round++) {
			CHECK(poll(&entry, 1, 5000) == 1);
			CHECK(read(to_child[0], &byte, 1) == 1);
			CHECK(write(to_parent[1], &byte, 1) == 1);
		}
		check_exit_child();
	}
	CHECK(partner > 0);
	struct pollfd entry = {.fd = to_parent[0], .events = POLLIN};
	char byte = 'b';
	for(int round = 0; round < ROUNDS; round++) {
		CHECK(write(to_child[1], &byte, 1) == 1);
		if(poll(&entry, 1, 5000) != 1 || read(to_parent[0], &byte, 1) != 1) {
			CHECK(0 && "a round of bytes between the parent and its partner");
			break;
		}
	}
	long after = voluntary_switches(sleeper);
	CHECK(after >= 0 && after - switches <= 2);
	CHECK_CHILD(partner);
	kill(sleeper, SIGKILL);
	waitpid(sleeper, NULL, 0);
	close(idle[0]);
	close(idle[1]);
	close(to_child[0]);
	close(to_child[1]);
	close(to_parent[0]);
	close(to_parent[1]);
}

// A read wakes only who waits to write (ADR 0830): a process that waits
// for the other end of its socket to write sleeps through that end's
// reads of what the process wrote itself. Here the child writes into a
// socket and sleeps in poll for an answer while the parent reads what it
// wrote a byte at a time; the sleeper's voluntary switches may move by at
// most 2 (a late first sleep) over all the reads. A poll that waits to
// write still hears of a read: the parent fills the socket, and its poll
// for room ends when a child reads.
static void readers(void) {
	enum { READS = 2000, PIECE = 4096 };
	int pair[2];
	CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
	pid_t sleeper = check_fork();
	if(sleeper == 0) {
		char bytes[READS];
		memset(bytes, 'r', sizeof(bytes));
		CHECK(write(pair[1], bytes, sizeof(bytes)) == READS);
		struct pollfd entry = {.fd = pair[1], .events = POLLIN};
		poll(&entry, 1, -1);
		check_exit_child();
	}
	CHECK(sleeper > 0);
	long switches = switches_asleep(sleeper);
	char byte;
	for(int i = 0; i < READS; i++) {
		if(read(pair[0], &byte, 1) != 1) {
			CHECK(0 && "a byte the sleeper wrote");
			break;
		}
	}
	long after = voluntary_switches(sleeper);
	CHECK(after >= 0 && after - switches <= 2);
	kill(sleeper, SIGKILL);
	waitpid(sleeper, NULL, 0);
	// Full: not one more piece fits.
	CHECK(fcntl(pair[0], F_SETFL, O_NONBLOCK) == 0);
	char piece[PIECE];
	memset(piece, 'w', sizeof(piece));
	int pieces = 0;
	while(write(pair[0], piece, sizeof(piece)) == PIECE)
		pieces++;
	CHECK(pieces > 0);
	// The same socket twice, once to read and once to write: only the
	// entry that waits to write is woken, by the read that makes room.
	struct pollfd entries[2] = {
			{.fd = pair[0], .events = POLLIN},
			{.fd = pair[0], .events = POLLOUT},
	};
	CHECK(poll(entries, 2, 0) == 0);
	pid_t reader = check_fork();
	if(reader == 0) {
		check_sleep_ms(30);
		for(int i = 0; i < pieces; i++)
			CHECK(read(pair[1], piece, sizeof(piece)) == PIECE);
		check_exit_child();
	}
	CHECK(reader > 0);
	CHECK(poll(entries, 2, 5000) == 1);
	CHECK(entries[0].revents == 0 && entries[1].revents == POLLOUT);
	CHECK_CHILD(reader);
	close(pair[0]);
	close(pair[1]);
}

int main(void) {
	check_start("poll");
	RUN(readiness);
	RUN(timeouts);
	RUN(selects);
	RUN(masks);
	RUN(files);
	RUN(many);
	RUN(bystanders);
	RUN(readers);
	return check_end();
}
