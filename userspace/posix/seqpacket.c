// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// AF_UNIX sequenced packet sockets (ADR 0633): stream sockets whose
// connection keeps the bounds of the records sent on it. Their making and
// SO_TYPE; records kept whole, by every call that sends and receives;
// truncation, with MSG_TRUNC in msg_flags and as a flag; empty records;
// the largest record, and the room a sender waits for; descriptors that
// ride with their record; a named socket that listens and accepts, and
// connects only to its own type; shutdown and the end, which read as 0,
// and SIGPIPE, which a record never raises; and poll.

#include <fcntl.h>
#include <poll.h>
#include <stddef.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/uio.h>
#include <sys/un.h>

#include "check.h"

// The names the tests bind.
#define NAME "/tmp/seqpacket-test"
#define STREAM "/tmp/seqpacket-stream"

// What each way of a connection holds (radix-posix(7)): the largest
// record, and how many records wait at most.
#define RECORD_MAX 65536
#define RECORDS_MAX 512

// How long a part of the test may take, in seconds, before the alarm ends
// the test: every call that waits for something that should be there is
// under it.
#define PATIENCE 60

// Runs part `part` under the alarm.
#define PART(part) \
	do { \
		alarm(PATIENCE); \
		RUN(part); \
		alarm(0); \
	} while(0)

// How many SIGPIPE have come.
static volatile sig_atomic_t pipes;

static void on_pipe(int number) {
	(void)number;
	pipes++;
}

// An AF_UNIX address for `path`, and its length.
static socklen_t address_of(const char *path, struct sockaddr_un *addr) {
	memset(addr, 0, sizeof(*addr));
	addr->sun_family = AF_UNIX;
	strcpy(addr->sun_path, path);
	return (socklen_t)(offsetof(struct sockaddr_un, sun_path) + strlen(path) + 1);
}

// A connected pair of sequenced packet sockets, with `flags` on the type.
static void pair_of(int flags, int *p) {
	CHECK(socketpair(AF_UNIX, SOCK_SEQPACKET | flags, 0, p) == 0);
}

// Whether `text` went from `fd` as one record, all of it.
static int sent(int fd, const char *text) {
	return send(fd, text, strlen(text), 0) == (ssize_t)strlen(text);
}

// Whether the next record of `fd`, received with `flags`, is `text`.
static int received(int fd, int flags, const char *text) {
	char buffer[256];
	return recv(fd, buffer, sizeof(buffer), flags) == (ssize_t)strlen(text)
			&& !memcmp(buffer, text, strlen(text));
}

// Whether `fd` has no record waiting.
static int drained(int fd) {
	char byte;
	errno = 0;
	return recv(fd, &byte, 1, MSG_DONTWAIT) == -1 && errno == EAGAIN;
}

// The events poll finds on `fd` of `events`, at once.
static short events_of(int fd, short events) {
	struct pollfd poller = {.fd = fd, .events = events};
	CHECK(poll(&poller, 1, 0) >= 0);
	return poller.revents;
}

// SO_TYPE of `fd`, or -1.
static int type_of(int fd) {
	int value = -1;
	socklen_t size = sizeof(value);
	if(getsockopt(fd, SOL_SOCKET, SO_TYPE, &value, &size) != 0 || size != sizeof(value))
		return -1;
	return value;
}

// Sends the `size` bytes at `data` from `fd` as one record with the
// `count` descriptors of `fds` (at most 4).
static ssize_t send_with(int fd, const void *data, size_t size, const int *fds, int count) {
	union {
		struct cmsghdr header;
		char room[CMSG_SPACE(4 * sizeof(int))];
	} control;
	memset(&control, 0, sizeof(control));
	struct iovec iov = {(void *)data, size};
	struct msghdr message = {.msg_iov = &iov, .msg_iovlen = 1};
	if(count) {
		message.msg_control = control.room;
		message.msg_controllen = CMSG_SPACE(count * sizeof(int));
		struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message);
		cmsg->cmsg_level = SOL_SOCKET;
		cmsg->cmsg_type = SCM_RIGHTS;
		cmsg->cmsg_len = CMSG_LEN(count * sizeof(int));
		memcpy(CMSG_DATA(cmsg), fds, count * sizeof(int));
	}
	return sendmsg(fd, &message, 0);
}

// What one recvmsg gave: the bytes (or -1), the message's flags, and the
// descriptors that came.
struct received {
	ssize_t got;
	int flags;
	int fds[4];
	int count;
};

// Receives one record from `fd` into the `size` bytes at `buffer`, with
// room for four descriptors, with `flags`.
static void receive(int fd, void *buffer, size_t size, int flags, struct received *r) {
	union {
		struct cmsghdr header;
		char room[CMSG_SPACE(4 * sizeof(int))];
	} space;
	memset(&space, 0, sizeof(space));
	memset(r, 0, sizeof(*r));
	struct iovec iov = {buffer, size};
	struct msghdr message = {.msg_iov = &iov, .msg_iovlen = 1};
	message.msg_control = space.room;
	message.msg_controllen = sizeof(space.room);
	r->got = recvmsg(fd, &message, flags);
	r->flags = message.msg_flags;
	if(r->got < 0)
		return;
	for(struct cmsghdr *cmsg = CMSG_FIRSTHDR(&message); cmsg; cmsg = CMSG_NXTHDR(&message, cmsg)) {
		if(cmsg->cmsg_level != SOL_SOCKET || cmsg->cmsg_type != SCM_RIGHTS)
			continue;
		int n = (int)((cmsg->cmsg_len - CMSG_LEN(0)) / sizeof(int));
		CHECK(r->count + n <= 4);
		memcpy(r->fds + r->count, CMSG_DATA(cmsg), n * sizeof(int));
		r->count += n;
	}
}

static void made(void) {
	int fd = socket(AF_UNIX, SOCK_SEQPACKET, 0);
	CHECK(fd >= 0);
	struct stat st;
	CHECK(fstat(fd, &st) == 0 && S_ISSOCK(st.st_mode));
	CHECK(type_of(fd) == SOCK_SEQPACKET);
	// Neither named nor connected: it sends and receives nothing.
	char byte;
	CHECK_ERROR(send(fd, "x", 1, 0), ENOTCONN);
	CHECK_ERROR(recv(fd, &byte, 1, MSG_DONTWAIT), ENOTCONN);
	int value = -1;
	socklen_t size = sizeof(value);
	CHECK(getsockopt(fd, SOL_SOCKET, SO_ACCEPTCONN, &value, &size) == 0 && value == 0);
	close(fd);
	// Non-blocking and close-on-exec, as the type says.
	fd = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_NONBLOCK | SOCK_CLOEXEC, PF_UNIX);
	CHECK(fd >= 0);
	CHECK(fcntl(fd, F_GETFL) & O_NONBLOCK);
	CHECK(fcntl(fd, F_GETFD) & FD_CLOEXEC);
	close(fd);
	int p[2];
	pair_of(SOCK_NONBLOCK | SOCK_CLOEXEC, p);
	CHECK(fcntl(p[0], F_GETFL) & O_NONBLOCK);
	CHECK(fcntl(p[1], F_GETFD) & FD_CLOEXEC);
	CHECK(type_of(p[0]) == SOCK_SEQPACKET && type_of(p[1]) == SOCK_SEQPACKET);
	CHECK_ERROR(recv(p[0], &byte, 1, 0), EAGAIN);
	CHECK_ERROR(read(p[0], &byte, 1), EAGAIN);
	close(p[0]);
	close(p[1]);
	CHECK_ERROR(socket(AF_UNIX, SOCK_SEQPACKET, 99), EPROTONOSUPPORT);
	CHECK_ERROR(socketpair(AF_UNIX, SOCK_SEQPACKET, 99, p), EPROTONOSUPPORT);
	// Linux has no network sequenced packet sockets without SCTP.
	CHECK_ERROR(socket(AF_INET, SOCK_SEQPACKET, 0), ESOCKTNOSUPPORT);
}

static void records(void) {
	int p[2];
	pair_of(0, p);
	// Each send is a record, and each receive takes one, by whichever call.
	CHECK(sent(p[0], "one"));
	CHECK(write(p[0], "two", 3) == 3);
	CHECK(send(p[0], "three", 5, MSG_EOR) == 5);
	int pending = -1;
	CHECK(ioctl(p[1], FIONREAD, &pending) == 0 && pending == 11);
	char buffer[64];
	CHECK(received(p[1], 0, "one"));
	CHECK(read(p[1], buffer, sizeof(buffer)) == 3 && !memcmp(buffer, "two", 3));
	CHECK(received(p[1], MSG_WAITALL, "three"));
	CHECK(drained(p[1]));
	// The buffers of one send are one record, and those of one receive
	// take one record, however many there are.
	struct iovec out[3] = {{"ab", 2}, {"cd", 2}, {"ef", 2}};
	CHECK(writev(p[0], out, 3) == 6);
	struct msghdr message = {.msg_iov = out, .msg_iovlen = 3};
	CHECK(sendmsg(p[0], &message, 0) == 6);
	CHECK(sent(p[0], "gh"));
	char first[4], second[4];
	struct iovec in[2] = {{first, 4}, {second, 4}};
	memset(first, 0, sizeof(first));
	memset(second, 0, sizeof(second));
	CHECK(readv(p[1], in, 2) == 6);
	CHECK(!memcmp(first, "abcd", 4) && !memcmp(second, "ef", 2));
	struct msghdr into = {.msg_iov = in, .msg_iovlen = 2};
	CHECK(recvmsg(p[1], &into, 0) == 6 && into.msg_flags == 0);
	CHECK(!memcmp(first, "abcd", 4) && !memcmp(second, "ef", 2));
	CHECK(received(p[1], 0, "gh"));
	// Both ways at once.
	CHECK(sent(p[1], "back"));
	CHECK(received(p[0], MSG_DONTWAIT, "back"));
	// A peek leaves the record whole.
	CHECK(sent(p[0], "peeked"));
	CHECK(recv(p[1], buffer, 2, MSG_PEEK) == 2 && !memcmp(buffer, "pe", 2));
	CHECK(received(p[1], MSG_PEEK, "peeked"));
	CHECK(received(p[1], 0, "peeked"));
	// sendto's address is not asked on a connection, as on Linux.
	struct sockaddr_un addr;
	socklen_t len = address_of("/tmp/seqpacket-nowhere", &addr);
	CHECK(sendto(p[0], "named", 5, 0, (struct sockaddr *)&addr, len) == 5);
	CHECK(received(p[1], 0, "named"));
	close(p[0]);
	close(p[1]);
}

static void truncated(void) {
	int p[2];
	pair_of(0, p);
	char buffer[64];
	// What a receive has no room for is lost; the next receive takes the
	// next record.
	CHECK(sent(p[0], "hello world"));
	CHECK(sent(p[0], "next"));
	CHECK(recv(p[1], buffer, 5, 0) == 5 && !memcmp(buffer, "hello", 5));
	CHECK(received(p[1], 0, "next"));
	// recvmsg says so in msg_flags.
	CHECK(sent(p[0], "hello world"));
	struct received r;
	receive(p[1], buffer, 5, 0, &r);
	CHECK(r.got == 5 && (r.flags & MSG_TRUNC) && !memcmp(buffer, "hello", 5));
	CHECK(sent(p[0], "fits"));
	receive(p[1], buffer, sizeof(buffer), 0, &r);
	CHECK(r.got == 4 && !(r.flags & MSG_TRUNC));
	// With MSG_TRUNC, the record's whole length comes back.
	CHECK(sent(p[0], "hello world"));
	CHECK(recv(p[1], buffer, 5, MSG_TRUNC) == 11);
	CHECK(sent(p[0], "hello world"));
	receive(p[1], buffer, 5, MSG_TRUNC, &r);
	CHECK(r.got == 11 && (r.flags & MSG_TRUNC));
	// Into no room at all, as a peek and as a receive.
	CHECK(sent(p[0], "hello world"));
	CHECK(recv(p[1], buffer, 0, MSG_PEEK | MSG_TRUNC) == 11);
	CHECK(recv(p[1], NULL, 0, MSG_TRUNC) == 11);
	CHECK(drained(p[1]));
	close(p[0]);
	close(p[1]);
}

static void empty(void) {
	int p[2];
	pair_of(0, p);
	char buffer[16];
	// An empty record is one: it is readable, and received as 0 with the
	// connection still open.
	CHECK(send(p[0], "", 0, 0) == 0);
	CHECK(events_of(p[1], POLLIN) == POLLIN);
	CHECK(recv(p[1], buffer, sizeof(buffer), MSG_DONTWAIT) == 0);
	CHECK(drained(p[1]));
	CHECK(write(p[0], "", 0) == 0);
	struct received r;
	receive(p[1], buffer, sizeof(buffer), MSG_DONTWAIT, &r);
	CHECK(r.got == 0 && r.flags == 0);
	struct msghdr message = {0};
	CHECK(sendmsg(p[0], &message, 0) == 0);
	CHECK(sent(p[0], "after"));
	CHECK(recv(p[1], buffer, sizeof(buffer), MSG_DONTWAIT) == 0);
	CHECK(received(p[1], MSG_DONTWAIT, "after"));
	// A read of no bytes takes no record, and a receive of none takes one,
	// as on Linux.
	CHECK(sent(p[0], "kept"));
	CHECK(read(p[1], buffer, 0) == 0);
	CHECK(received(p[1], 0, "kept"));
	CHECK(sent(p[0], "taken"));
	CHECK(recv(p[1], buffer, 0, 0) == 0);
	CHECK(drained(p[1]));
	close(p[0]);
	close(p[1]);
}

static char big[RECORD_MAX + 1];
static char back[RECORD_MAX + 1];

static void limits(void) {
	int p[2];
	pair_of(SOCK_NONBLOCK, p);
	// The largest record is what a way of the connection holds; a larger
	// one never fits.
	memset(big, 'x', sizeof(big));
	CHECK_ERROR(send(p[0], big, RECORD_MAX + 1, 0), EMSGSIZE);
	CHECK(send(p[0], big, RECORD_MAX, 0) == RECORD_MAX);
	// A record goes whole or not at all.
	CHECK_ERROR(send(p[0], "x", 1, 0), EAGAIN);
	CHECK(recv(p[1], back, sizeof(back), 0) == RECORD_MAX && !memcmp(back, big, RECORD_MAX));
	// Records wait until the bytes or the count are used up.
	int count = 0;
	while(send(p[0], big, 10000, 0) == 10000)
		count++;
	CHECK(errno == EAGAIN && count == RECORD_MAX / 10000);
	while(recv(p[1], back, sizeof(back), 0) == 10000)
		count--;
	CHECK(errno == EAGAIN && count == 0);
	while(send(p[0], "", 0, 0) == 0)
		count++;
	CHECK(errno == EAGAIN && count == RECORDS_MAX);
	CHECK(recv(p[1], back, sizeof(back), 0) == 0);
	CHECK(send(p[0], "", 0, 0) == 0);
	close(p[0]);
	close(p[1]);
	// A sender that waits for room goes on once a record is taken.
	pair_of(0, p);
	CHECK(send(p[0], big, RECORD_MAX - 10, 0) == RECORD_MAX - 10);
	pid_t pid = check_fork();
	if(pid == 0) {
		alarm(PATIENCE);
		check_sleep_ms(200);
		CHECK(recv(p[1], back, sizeof(back), 0) == RECORD_MAX - 10);
		CHECK(received(p[1], 0, "waited"));
		check_exit_child();
	}
	CHECK(sent(p[0], "waited"));
	CHECK_CHILD(pid);
	close(p[0]);
	close(p[1]);
}

static void descriptors(void) {
	int p[2];
	pair_of(0, p);
	int fds[2];
	CHECK(pipe(fds) == 0);
	// Each record brings its own descriptors, an empty one too, and a
	// record without any brings none.
	CHECK(send_with(p[0], "a", 1, &fds[1], 1) == 1);
	CHECK(sent(p[0], "b"));
	CHECK(send_with(p[0], "", 0, &fds[0], 1) == 0);
	CHECK(send_with(p[0], "cut short", 9, fds, 2) == 9);
	CHECK(close(fds[0]) == 0 && close(fds[1]) == 0);
	char buffer[16];
	struct received r;
	receive(p[1], buffer, sizeof(buffer), 0, &r);
	CHECK(r.got == 1 && buffer[0] == 'a' && r.count == 1);
	int writer = r.count == 1 ? r.fds[0] : -1;
	receive(p[1], buffer, sizeof(buffer), 0, &r);
	CHECK(r.got == 1 && buffer[0] == 'b' && r.count == 0);
	receive(p[1], buffer, sizeof(buffer), 0, &r);
	CHECK(r.got == 0 && r.count == 1);
	int reader = r.count == 1 ? r.fds[0] : -1;
	// They are the pipe's ends.
	CHECK(write(writer, "z", 1) == 1);
	CHECK(read(reader, buffer, 1) == 1 && buffer[0] == 'z');
	// A record cut short brings its descriptors all the same, and a peek
	// brings copies, leaving them with the record.
	receive(p[1], buffer, 3, MSG_PEEK, &r);
	CHECK(r.got == 3 && r.count == 2);
	for(int i = 0; i < r.count; i++)
		close(r.fds[i]);
	receive(p[1], buffer, 3, 0, &r);
	CHECK(r.got == 3 && (r.flags & MSG_TRUNC) && r.count == 2);
	for(int i = 0; i < r.count; i++)
		close(r.fds[i]);
	close(writer);
	close(reader);
	close(p[0]);
	close(p[1]);
}

static void named(void) {
	unlink(NAME);
	unlink(STREAM);
	int listener = socket(AF_UNIX, SOCK_SEQPACKET, 0);
	CHECK(listener >= 0);
	struct sockaddr_un addr;
	socklen_t len = address_of(NAME, &addr);
	CHECK(bind(listener, (struct sockaddr *)&addr, len) == 0);
	CHECK(listen(listener, 4) == 0);
	int value = -1;
	socklen_t size = sizeof(value);
	CHECK(getsockopt(listener, SOL_SOCKET, SO_ACCEPTCONN, &value, &size) == 0 && value == 1);
	int client = socket(AF_UNIX, SOCK_SEQPACKET, 0);
	CHECK(client >= 0);
	CHECK(connect(client, (struct sockaddr *)&addr, len) == 0);
	CHECK(events_of(listener, POLLIN) == POLLIN);
	int server = accept(listener, NULL, NULL);
	CHECK(server >= 0);
	CHECK(type_of(server) == SOCK_SEQPACKET);
	// The accepted socket keeps records too, both ways.
	CHECK(sent(client, "first"));
	CHECK(sent(client, "second"));
	CHECK(received(server, 0, "first"));
	CHECK(received(server, 0, "second"));
	CHECK(sent(server, "reply"));
	CHECK(received(client, 0, "reply"));
	// The process at each end, as for a stream.
	struct ucred cred;
	size = sizeof(cred);
	CHECK(getsockopt(client, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0
			&& size == sizeof(cred) && cred.pid == getpid() && cred.uid == getuid());
	struct sockaddr_un name;
	socklen_t name_len = sizeof(name);
	CHECK(getpeername(client, (struct sockaddr *)&name, &name_len) == 0
			&& !strcmp(name.sun_path, NAME));
	// A stream socket and a datagram socket are of another type, either
	// way round, as Linux's EPROTOTYPE.
	int other = socket(AF_UNIX, SOCK_STREAM, 0);
	CHECK_ERROR(connect(other, (struct sockaddr *)&addr, len), EPROTOTYPE);
	close(other);
	other = socket(AF_UNIX, SOCK_DGRAM, 0);
	CHECK_ERROR(connect(other, (struct sockaddr *)&addr, len), EPROTOTYPE);
	close(other);
	int stream = socket(AF_UNIX, SOCK_STREAM, 0);
	struct sockaddr_un stream_addr;
	socklen_t stream_len = address_of(STREAM, &stream_addr);
	CHECK(bind(stream, (struct sockaddr *)&stream_addr, stream_len) == 0);
	CHECK(listen(stream, 1) == 0);
	other = socket(AF_UNIX, SOCK_SEQPACKET, 0);
	CHECK_ERROR(connect(other, (struct sockaddr *)&stream_addr, stream_len), EPROTOTYPE);
	close(other);
	close(stream);
	close(server);
	close(client);
	close(listener);
	unlink(NAME);
	unlink(STREAM);
}

static void ending(void) {
	CHECK(signal(SIGPIPE, on_pipe) != SIG_ERR);
	pipes = 0;
	int p[2];
	pair_of(0, p);
	char buffer[16];
	// Shut for writing: what was sent comes, then the end, as 0, which
	// poll says with POLLRDHUP. Sends fail with EPIPE and no SIGPIPE.
	CHECK(sent(p[0], "last"));
	CHECK(shutdown(p[0], SHUT_WR) == 0);
	CHECK_ERROR(send(p[0], "x", 1, 0), EPIPE);
	CHECK(pipes == 0);
	CHECK(received(p[1], 0, "last"));
	CHECK((events_of(p[1], POLLIN | POLLRDHUP) & (POLLIN | POLLRDHUP)) == (POLLIN | POLLRDHUP));
	CHECK(recv(p[1], buffer, sizeof(buffer), 0) == 0);
	CHECK(recv(p[1], buffer, sizeof(buffer), MSG_DONTWAIT) == 0);
	close(p[0]);
	close(p[1]);
	// A receiver that waits wakes at the end.
	pair_of(0, p);
	pid_t pid = check_fork();
	if(pid == 0) {
		alarm(PATIENCE);
		CHECK(recv(p[1], buffer, sizeof(buffer), 0) == 0);
		check_exit_child();
	}
	check_sleep_ms(200);
	CHECK(shutdown(p[0], SHUT_WR) == 0);
	CHECK_CHILD(pid);
	close(p[0]);
	close(p[1]);
	// A peer that is closed: the end, and EPIPE without SIGPIPE, with
	// MSG_NOSIGNAL or without it.
	pair_of(0, p);
	close(p[1]);
	CHECK(recv(p[0], buffer, sizeof(buffer), 0) == 0);
	CHECK_ERROR(send(p[0], "x", 1, 0), EPIPE);
	CHECK_ERROR(write(p[0], "x", 1), EPIPE);
	CHECK_ERROR(send(p[0], "x", 1, MSG_NOSIGNAL), EPIPE);
	CHECK(pipes == 0);
	CHECK((events_of(p[0], POLLIN | POLLOUT) & POLLHUP) == POLLHUP);
	close(p[0]);
	CHECK(signal(SIGPIPE, SIG_DFL) != SIG_ERR);
}

static void polled(void) {
	int p[2];
	pair_of(SOCK_NONBLOCK, p);
	// Writable while what waits is at most a quarter of what a way holds,
	// as Linux's; readable while a record waits, an empty one too.
	CHECK(events_of(p[0], POLLIN | POLLOUT) == POLLOUT);
	CHECK(send(p[0], big, RECORD_MAX / 4, 0) == RECORD_MAX / 4);
	CHECK(events_of(p[0], POLLOUT) == POLLOUT);
	CHECK(events_of(p[1], POLLIN) == POLLIN);
	CHECK(send(p[0], "", 0, 0) == 0);
	CHECK(send(p[0], "x", 1, 0) == 1);
	CHECK(events_of(p[0], POLLOUT) == 0);
	CHECK(recv(p[1], back, sizeof(back), 0) == RECORD_MAX / 4);
	CHECK(events_of(p[0], POLLOUT) == POLLOUT);
	CHECK(recv(p[1], back, sizeof(back), 0) == 0);
	CHECK(events_of(p[1], POLLIN) == POLLIN);
	CHECK(recv(p[1], back, sizeof(back), 0) == 1);
	CHECK(events_of(p[1], POLLIN) == 0);
	close(p[0]);
	close(p[1]);
}

int main(void) {
	check_start("seqpacket");
	PART(made);
	PART(records);
	PART(truncated);
	PART(empty);
	PART(limits);
	PART(descriptors);
	PART(named);
	PART(ending);
	PART(polled);
	return check_end();
}
