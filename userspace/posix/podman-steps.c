// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the containers-monitor boot test runs in Podman's place (ADR
// 0636): the steps of Podman's that use hull-monitor's pipes and sockets,
// which a shell cannot make.
//
//     podman-steps sync COUNT PROGRAM [ARGUMENT...]
//
// makes the sync and start pipes, sequenced packet socket pairs, as
// Podman's createOCIContainer does, starts PROGRAM (hull-monitor) with
// their numbers in _OCI_SYNCPIPE and _OCI_STARTPIPE and its standard
// output on the standard error, writes the start byte, and prints each of
// the first COUNT records that come on the sync pipe: `{"data": PID}`
// for a container, and for an exec session `{"data": CODE}` after it.
//
//     podman-steps attach SOCKET SEND EXPECT [LAST]
//
// connects to an attach socket as Podman's attach does, writes the line
// SEND to the container's input once a second until a record of its
// standard output (stream 2) holds EXPECT, prints `attach: EXPECT`, and
// writes the line LAST, if it is given, before it hangs up.
//
// Each wait is bounded by 30 seconds; a step that does not finish in time
// says why on the standard error and exits with 1.

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

// How long each wait may take, in milliseconds.
#define WAIT_MS 30000

// How often `attach` writes its line again, in milliseconds: the
// container may not have read the first, or a resize not been made yet.
#define AGAIN_MS 1000

// The byte that marks a record of the container's standard output on the
// attach socket (Podman's AttachPipeStdout).
#define STREAM_STDOUT 2

// The longest record the monitor sends: the stream byte and 8192 bytes.
#define RECORD_MAX 8193

// How much of the container's output `attach` keeps to look in.
#define SEEN_MAX 65536

static long now_ms(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return now.tv_sec * 1000L + now.tv_nsec / 1000000L;
}

// Reads one record from `fd` into `buffer` within `ms` milliseconds: its
// length, 0 at the end, or -1 when none came in time.
static ssize_t read_within(int fd, char *buffer, size_t size, long ms) {
	struct pollfd wait = {.fd = fd, .events = POLLIN};
	int ready;
	do
		ready = poll(&wait, 1, (int)ms);
	while(ready < 0 && errno == EINTR);
	if(ready != 1)
		return -1;
	return read(fd, buffer, size);
}

// Starts `program` with `sync` and `start` handed down and named in the
// environment, as Podman starts conmon; its standard output is this
// program's standard error, so that this one's holds the sync records
// alone.
static pid_t start_monitor(char **program, int sync, int start) {
	pid_t child = fork();
	if(child != 0)
		return child;
	char number[16];
	snprintf(number, sizeof(number), "%d", sync);
	setenv("_OCI_SYNCPIPE", number, 1);
	snprintf(number, sizeof(number), "%d", start);
	setenv("_OCI_STARTPIPE", number, 1);
	if(fcntl(sync, F_SETFD, 0) < 0 || fcntl(start, F_SETFD, 0) < 0 || dup2(2, 1) < 0)
		_exit(127);
	execvp(program[0], program);
	fprintf(stderr, "podman-steps: %s: %s\n", program[0], strerror(errno));
	_exit(127);
}

static int run_sync(int count, char **program) {
	int sync[2], start[2];
	if(socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, sync) < 0 ||
			socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, start) < 0) {
		fprintf(stderr, "podman-steps: the pipes: %s\n", strerror(errno));
		return 1;
	}
	if(start_monitor(program, sync[1], start[1]) < 0) {
		fprintf(stderr, "podman-steps: starting %s: %s\n", program[0], strerror(errno));
		return 1;
	}
	close(sync[1]);
	close(start[1]);
	// Podman writes the byte once it has put conmon in its cgroup.
	if(write(start[0], "", 1) != 1) {
		fprintf(stderr, "podman-steps: the start byte: %s\n", strerror(errno));
		return 1;
	}
	for(int i = 1; i <= count; i++) {
		char record[512];
		ssize_t got = read_within(sync[0], record, sizeof(record), WAIT_MS);
		if(got <= 0) {
			fprintf(stderr, "podman-steps: record %d of the sync pipe %s\n", i,
					got == 0 ? "never came: the monitor closed it" : "did not come in 30 s");
			return 1;
		}
		fwrite(record, 1, (size_t)got, stdout);
		fflush(stdout);
	}
	return 0;
}

// Whether `text` is in the `size` bytes at `seen`.
static int holds(const char *seen, size_t size, const char *text) {
	size_t length = strlen(text);
	for(size_t at = 0; at + length <= size; at++) {
		if(memcmp(seen + at, text, length) == 0)
			return 1;
	}
	return 0;
}

// Writes `line` and a line feed to the container's input in one write,
// which the monitor passes on as it comes.
static int write_line(int fd, const char *line) {
	char buffer[1024];
	int length = snprintf(buffer, sizeof(buffer), "%s\n", line);
	if(length < 0 || (size_t)length >= sizeof(buffer))
		return -1;
	return write(fd, buffer, (size_t)length) == length ? 0 : -1;
}

static int connect_attach(const char *path) {
	struct sockaddr_un address = {.sun_family = AF_UNIX};
	if(strlen(path) >= sizeof(address.sun_path)) {
		fprintf(stderr, "podman-steps: %s: longer than a socket address holds\n", path);
		return -1;
	}
	memcpy(address.sun_path, path, strlen(path) + 1);
	int fd = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
	if(fd < 0 || connect(fd, (const struct sockaddr *)&address, sizeof(address)) < 0) {
		fprintf(stderr, "podman-steps: %s: %s\n", path, strerror(errno));
		if(fd >= 0)
			close(fd);
		return -1;
	}
	return fd;
}

static int run_attach(const char *path, const char *send, const char *expect, const char *last) {
	int fd = connect_attach(path);
	if(fd < 0)
		return 1;
	static char seen[SEEN_MAX];
	size_t seen_size = 0;
	long began = now_ms(), sent = began - AGAIN_MS;
	while(!holds(seen, seen_size, expect)) {
		long now = now_ms();
		if(now - began >= WAIT_MS) {
			fprintf(stderr, "podman-steps: no \"%s\" came on %s in 30 s\n", expect, path);
			return 1;
		}
		if(now - sent >= AGAIN_MS) {
			if(write_line(fd, send) < 0) {
				fprintf(stderr, "podman-steps: writing to %s: %s\n", path, strerror(errno));
				return 1;
			}
			sent = now;
		}
		char record[RECORD_MAX];
		ssize_t got = read_within(fd, record, sizeof(record), 100);
		if(got == 0) {
			fprintf(stderr, "podman-steps: the monitor closed %s\n", path);
			return 1;
		}
		if(got <= 1 || record[0] != STREAM_STDOUT)
			continue;
		size_t data = (size_t)got - 1;
		// The latest output is kept when it fills the buffer.
		if(seen_size + data > sizeof(seen)) {
			memmove(seen, seen + seen_size / 2, seen_size - seen_size / 2);
			seen_size -= seen_size / 2;
		}
		memcpy(seen + seen_size, record + 1, data);
		seen_size += data;
	}
	printf("attach: %s\n", expect);
	if(last && write_line(fd, last) < 0) {
		fprintf(stderr, "podman-steps: writing to %s: %s\n", path, strerror(errno));
		return 1;
	}
	close(fd);
	return 0;
}

int main(int argc, char **argv) {
	if(argc >= 4 && strcmp(argv[1], "sync") == 0 && atoi(argv[2]) > 0)
		return run_sync(atoi(argv[2]), argv + 3);
	if((argc == 5 || argc == 6) && strcmp(argv[1], "attach") == 0)
		return run_attach(argv[2], argv[3], argv[4], argc == 6 ? argv[5] : NULL);
	fprintf(stderr, "usage: podman-steps sync COUNT PROGRAM [ARGUMENT...]\n"
			"       podman-steps attach SOCKET SEND EXPECT [LAST]\n");
	return 2;
}
