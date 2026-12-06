// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the containers-monitor and containers-network boot tests run in
// Podman's place (ADRs 0636 and 0643): the steps of Podman's that a shell
// cannot make, those that use hull-monitor's pipes and sockets and a
// network's name server.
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
//     podman-steps names SEGMENT NAME ADDRESS [SECONDS]
//
// does what aardvark-dns does for a network of Podman's: makes a network
// space that serves the names of the person's segment SEGMENT at its
// gateway (radix-network-space(2)'s `serve_names`) and binds its sockets
// at port 53 straight after: a UDP one for each version of IP, and a TCP
// one at the gateway's IPv4 address. It prints `names: from port 80 of the
// gateway to MEMBER: udp UDP, tcp TCP`, what a datagram and a connection
// from that port to the segment's first member's address did, which the
// kernel refuses as `unreachable`, as the name server is on the segment at
// port 53 alone; then `names: serving SEGMENT at GATEWAY`, the address its
// place has; and for SECONDS (60 if not given) it answers what the
// segment's other spaces send to the gateway's port 53. A DNS question over
// UDP for the IPv4 address of NAME gets ADDRESS, one of another type for
// NAME no answer, and one for another name NXDOMAIN; a TCP connection gets
// the line `names PEER LOCAL`, its socket's two addresses, as the
// containers' servers answer, and is closed at once. It prints a line for
// each, `names: udp PEER asked TYPE NAME: ANSWER` or `names: tcp PEER at
// LOCAL`.
//
// Each wait is bounded by 30 seconds; a step that does not finish in time
// says why on the standard error and exits with 1.

#include <arpa/inet.h>
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <radix/radix.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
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

// What `names` serves at: the port of DNS.
#define DNS_PORT 53

// DNS's numbers (RFC 1035): the length of a message's header, the types
// and the class of a question, the codes of an answer, and the largest
// message over UDP without EDNS, which is all a question here needs.
#define DNS_HEADER 12
#define DNS_A 1
#define DNS_AAAA 28
#define DNS_IN 1
#define DNS_NXDOMAIN 3
#define DNS_UDP_MAX 512

// How long the address `names` gives may be kept, in seconds.
#define NAMES_TTL 60

// The port of the gateway's that `names` sends from to show that it may
// not: one the gateway carries to the machine.
#define PROBE_PORT 80

// How long `names` sleeps when nothing came, in milliseconds.
#define IDLE_MS 20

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

// The errno a status of the kernel's or of a file maps to.
static int status_errno(uint64_t status) {
	if(RADIX_STATUS_DOMAIN(status) == RADIX_FILE_ERROR_DOMAIN)
		return radix_file_errno(status);
	return radix_kernel_errno(status);
}

// What a status says, for a line on the standard error.
static const char *status_text(uint64_t status) {
	return strerror(status_errno(status));
}

static void sleep_ms(long ms) {
	struct timespec pause = {.tv_sec = ms / 1000, .tv_nsec = (ms % 1000) * 1000000L};
	while(nanosleep(&pause, &pause) != 0 && errno == EINTR) {}
}

// Puts `count` empty slots in `slots`, at most 8: those of descriptors
// that are free now, which nothing takes while `names` runs, as it opens
// no file. -1 if there are not as many.
static int spare(uint32_t *slots, int count) {
	int fds[8], made = 0;
	while(made < count && (fds[made] = dup(STDOUT_FILENO)) >= 0) {
		slots[made] = RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[made];
		made++;
	}
	for(int i = 0; i < made; i++)
		close(fds[i]);
	return made == count ? 0 : -1;
}

// Writes the address `address` holds, without its port, into `text`.
static void address_text(const struct radix_address *address, char *text, size_t size) {
	int family = address->family == RADIX_ADDRESS_FAMILY_IPV6 ? AF_INET6 : AF_INET;
	if(!inet_ntop(family, address->ip, text, (socklen_t)size))
		snprintf(text, size, "?");
}

// Makes a network space in slot `space` through the first network
// capability that allows it, as Hull does, and opens the person's segment
// `name` in slot `segment` through the same one: 0, or the status of the
// last that refused.
static uint64_t space_and_segment(uint32_t space, const char *name, uint32_t segment) {
	uint64_t status = 0;
	for(uint32_t i = 0; i < RADIX_STARTUP_NETWORK_SLOTS; i++) {
		uint32_t slot = RADIX_STARTUP_SLOT_NETWORK + i;
		status = radix_network_make_space(slot, space);
		if(status == 0)
			return radix_network_open_segment(slot, name, strlen(name), NULL, 0, NULL, 0, segment);
	}
	return status;
}

// Reads the question of the DNS message `query` of `size` bytes: its name
// into `name`, dotted and in lower case, and its type into `type`; returns
// where the question ends, or 0 for a message that is not a query of one
// question with a name of labels alone.
static size_t question_of(const uint8_t *query, size_t size, char *name, size_t name_size,
		unsigned *type) {
	// A response (QR) or another opcode than QUERY's, or not one question.
	if(size < DNS_HEADER || (query[2] & 0xf8) != 0 || query[4] != 0 || query[5] != 1)
		return 0;
	size_t at = DNS_HEADER, length = 0;
	while(at < size && query[at] != 0) {
		size_t label = query[at];
		// A pointer, or a label past the end or past what `name` holds.
		if(label > 63 || at + 1 + label > size || length + label + 2 > name_size)
			return 0;
		if(length > 0)
			name[length++] = '.';
		for(size_t i = 0; i < label; i++)
			name[length++] = (char)tolower(query[at + 1 + i]);
		at += 1 + label;
	}
	// The root's zero byte, the type and the class.
	if(at + 5 > size)
		return 0;
	name[length] = '\0';
	*type = (unsigned)query[at + 1] << 8 | query[at + 2];
	return at + 5;
}

// Writes into `reply` the answer to `query`, whose question ends at
// `asked`: with `rcode`, and with `address`, an IPv4 address, as the answer
// if it is not NULL. Returns its length, at most `asked` and 16 bytes.
static size_t answer_of(const uint8_t *query, size_t asked, int rcode, const uint8_t *address,
		uint8_t *reply) {
	memcpy(reply, query, asked);
	// A response (QR), authoritative (AA), with the query's opcode and RD.
	reply[2] = (uint8_t)(0x80 | 0x04 | (query[2] & 0x79));
	reply[3] = (uint8_t)rcode;
	// One question, the answers, and no other records: the query's
	// additional ones are left out.
	memset(reply + 6, 0, 6);
	reply[7] = address ? 1 : 0;
	size_t at = asked;
	if(address) {
		// The question's name (a pointer to it), A, IN, the TTL, 4 bytes.
		const uint8_t record[] = {0xc0, DNS_HEADER, 0, DNS_A, 0, DNS_IN, 0, 0, 0, NAMES_TTL, 0, 4};
		memcpy(reply + at, record, sizeof(record));
		memcpy(reply + at + sizeof(record), address, 4);
		at += sizeof(record) + 4;
	}
	return at;
}

// Answers the next DNS question that waits on the UDP socket in slot
// `udp`, if one does, through the space in `space`: `address` for an A
// question for `name`, no answer for another type, and NXDOMAIN for
// another name. Whether one waited.
static int answer_question(uint32_t udp, uint32_t space, const char *name,
		const uint8_t *address) {
	uint8_t query[DNS_UDP_MAX];
	struct radix_address from = {0};
	struct radix_file_receive_from_results got;
	uint64_t status = radix_file_receive_from(udp, query, sizeof(query), &from, sizeof(from),
			RADIX_SOCKET_FLAGS_DONT_WAIT, &got);
	if(status) {
		if(status_errno(status) != EAGAIN)
			fprintf(stderr, "podman-steps: receiving on port 53: %s\n", status_text(status));
		return 0;
	}
	char peer[INET6_ADDRSTRLEN];
	address_text(&from, peer, sizeof(peer));
	size_t size = got.count < sizeof(query) ? (size_t)got.count : sizeof(query);
	char asked[256];
	unsigned type = 0;
	size_t end = question_of(query, size, asked, sizeof(asked), &type);
	if(end == 0) {
		printf("names: udp %s sent %zu bytes that are no question\n", peer, size);
		return 1;
	}
	char said[INET_ADDRSTRLEN + 16] = "no answer";
	int rcode = 0;
	const uint8_t *answer = NULL;
	if(strcasecmp(asked, name) != 0) {
		rcode = DNS_NXDOMAIN;
		snprintf(said, sizeof(said), "NXDOMAIN");
	} else if(type == DNS_A) {
		answer = address;
		inet_ntop(AF_INET, address, said, sizeof(said));
	}
	uint8_t reply[DNS_UDP_MAX + 16];
	size_t length = answer_of(query, end, rcode, answer, reply);
	struct radix_file_send_to_results sent;
	status = radix_file_send_to(udp, space, &from, sizeof(from), reply, length, 0, &sent);
	char kind[16];
	if(type == DNS_A)
		snprintf(kind, sizeof(kind), "A");
	else if(type == DNS_AAAA)
		snprintf(kind, sizeof(kind), "AAAA");
	else
		snprintf(kind, sizeof(kind), "TYPE%u", type);
	if(status)
		printf("names: udp %s asked %s %s: %s did not go: %s\n", peer, kind, asked, said,
				status_text(status));
	else
		printf("names: udp %s asked %s %s: %s\n", peer, kind, asked, said);
	return 1;
}

// Takes the next connection that waits at the listening socket in slot
// `tcp`, if one does, into slot `connection`: writes it the line `names
// PEER LOCAL` and closes it. The connection, left to end on the segment's
// stack, keeps the space's table of ports and not the space, which goes
// with the program's last socket and capability and gives port 53 back to
// the machine's resolver at once. Whether one waited.
static int take_connection(uint32_t tcp, uint32_t connection) {
	uint64_t status = radix_file_accept(tcp, connection, RADIX_PIPE_FLAGS_NON_BLOCKING);
	if(status) {
		if(status_errno(status) != EAGAIN)
			fprintf(stderr, "podman-steps: accepting on port 53: %s\n", status_text(status));
		return 0;
	}
	struct radix_address ends[2] = {{0}, {0}};
	struct radix_file_socket_name_results named;
	char peer[INET6_ADDRSTRLEN] = "?", local[INET6_ADDRSTRLEN] = "?";
	if(radix_file_socket_name(connection, true, &ends[0], sizeof(ends[0]), &named) == 0)
		address_text(&ends[0], peer, sizeof(peer));
	if(radix_file_socket_name(connection, false, &ends[1], sizeof(ends[1]), &named) == 0)
		address_text(&ends[1], local, sizeof(local));
	char line[2 * INET6_ADDRSTRLEN + 16];
	int length = snprintf(line, sizeof(line), "names %s %s\n", peer, local);
	struct radix_file_send_results sent;
	status = radix_file_send(connection, line, (size_t)length, RADIX_SOCKET_FLAGS_NO_SIGNAL, &sent);
	if(status)
		printf("names: tcp %s at %s: the line did not go: %s\n", peer, local, status_text(status));
	else
		printf("names: tcp %s at %s\n", peer, local);
	radix_capability_delete(connection);
	return 1;
}

// Writes into `did` what a socket of `kind` made in slot `slot` of the
// space in `space`, bound to PROBE_PORT of the gateway's address
// `gateway`, did when it sent a datagram or connected to `member`:
// `unreachable` when the kernel refused it, `went` when it did not, why
// else it did not go, or the step before that failed and why. The socket
// is taken away again.
static void from_the_gateway(uint32_t space, uint32_t slot, enum radix_socket_type kind,
		const struct radix_address *gateway, const struct radix_address *member, char *did,
		size_t size) {
	struct radix_address at = *gateway;
	at.port = PROBE_PORT;
	const char *step = "made";
	uint64_t status = radix_network_space_socket(space, slot, RADIX_ADDRESS_FAMILY_IPV4, kind,
			RADIX_PIPE_FLAGS_NON_BLOCKING);
	if(status == 0) {
		step = "bound";
		status = radix_file_bind_address(slot, space, &at, sizeof(at));
	}
	int sending = status == 0;
	if(sending && kind == RADIX_SOCKET_TYPE_DATAGRAM) {
		struct radix_file_send_to_results sent;
		status = radix_file_send_to(slot, space, member, sizeof(*member), "names\n", 6, 0, &sent);
	} else if(sending) {
		status = radix_file_connect_address(slot, space, member, sizeof(*member));
	}
	radix_capability_delete(slot);
	if(!sending)
		snprintf(did, size, "not %s: %s", step, status_text(status));
	else if(status == 0 || status_errno(status) == EINPROGRESS)
		snprintf(did, size, "went");
	else if(status_errno(status) == ENETUNREACH)
		snprintf(did, size, "unreachable");
	else
		snprintf(did, size, "%s", status_text(status));
}

// Makes the space in slot `space` the name server of the segment `name`
// and binds the sockets in slots `udp`, to any IPv4 address, `udp6`, to
// any IPv6 address and to IPv6 alone, and `tcp`, to the gateway's IPv4
// address, at port 53, straight after, as a question that comes before is
// refused: writes the gateway's address into `gateway`, or says on the
// standard error which step failed and returns -1.
static int serve(const char *name, uint32_t space, uint32_t segment, uint32_t udp, uint32_t udp6,
		uint32_t tcp, struct radix_address *gateway) {
	uint64_t status = space_and_segment(space, name, segment);
	if(status) {
		fprintf(stderr, "podman-steps: a space on %s: %s\n", name, status_text(status));
		return -1;
	}
	status = radix_network_space_serve_names(space, segment);
	// The place keeps the segment.
	radix_capability_delete(segment);
	if(status) {
		fprintf(stderr, "podman-steps: serving the names of %s: %s\n", name, status_text(status));
		return -1;
	}
	struct radix_space_info info;
	struct radix_network_space_info_results got;
	status = radix_network_space_info(space, &info, sizeof(info), &got);
	if(status || !got.has_place) {
		fprintf(stderr, "podman-steps: the place on %s: %s\n", name,
				status ? status_text(status) : "none");
		return -1;
	}
	*gateway = (struct radix_address){.family = RADIX_ADDRESS_FAMILY_IPV4, .port = DNS_PORT};
	memcpy(gateway->ip, info.v4, sizeof(info.v4));
	struct radix_address any = {.family = RADIX_ADDRESS_FAMILY_IPV4, .port = DNS_PORT};
	struct radix_address any6 = {.family = RADIX_ADDRESS_FAMILY_IPV6, .port = DNS_PORT};
	const struct {
		uint32_t slot;
		enum radix_socket_type kind;
		const struct radix_address *at;
		const char *called;
	} sockets[] = {
		{udp, RADIX_SOCKET_TYPE_DATAGRAM, &any, "UDP"},
		{udp6, RADIX_SOCKET_TYPE_DATAGRAM, &any6, "IPv6 UDP"},
		{tcp, RADIX_SOCKET_TYPE_STREAM, gateway, "TCP"},
	};
	for(size_t i = 0; i < sizeof(sockets) / sizeof(sockets[0]); i++) {
		int v6 = sockets[i].at->family == RADIX_ADDRESS_FAMILY_IPV6;
		status = radix_network_space_socket(space, sockets[i].slot,
				v6 ? RADIX_ADDRESS_FAMILY_IPV6 : RADIX_ADDRESS_FAMILY_IPV4, sockets[i].kind,
				RADIX_PIPE_FLAGS_NON_BLOCKING);
		// IPv6 alone, so that it and the IPv4 socket each hold port 53.
		struct radix_file_socket_option_results was;
		if(status == 0 && v6)
			status = radix_file_socket_option(sockets[i].slot, RADIX_SOCKET_OPTION_V6_ONLY, true,
					1, &was);
		if(status == 0)
			status = radix_file_bind_address(sockets[i].slot, space, sockets[i].at,
					sizeof(*sockets[i].at));
		if(status == 0 && sockets[i].kind == RADIX_SOCKET_TYPE_STREAM)
			status = radix_file_listen(sockets[i].slot, 8);
		if(status) {
			fprintf(stderr, "podman-steps: the %s socket on port 53: %s\n", sockets[i].called,
					status_text(status));
			return -1;
		}
	}
	return 0;
}

static int run_names(const char *segment, const char *name, const char *address, long seconds) {
	uint8_t answer[4];
	if(inet_pton(AF_INET, address, answer) != 1 || seconds <= 0) {
		fprintf(stderr, "podman-steps: names takes an IPv4 ADDRESS and SECONDS above 0\n");
		return 2;
	}
	// Each line as it is printed: the test waits for them in a file.
	setvbuf(stdout, NULL, _IOLBF, 0);
	uint32_t s[6];
	if(spare(s, 6) < 0) {
		fprintf(stderr, "podman-steps: no free descriptors: %s\n", strerror(errno));
		return 1;
	}
	uint32_t space = s[0], udp = s[2], udp6 = s[3], tcp = s[4], connection = s[5];
	struct radix_address gateway;
	if(serve(segment, space, s[1], udp, udp6, tcp, &gateway) < 0)
		return 1;
	// The segment's first member is the host after the gateway.
	struct radix_address member = gateway;
	member.port = PROBE_PORT;
	member.ip[3]++;
	char by_udp[96], by_tcp[96], to[INET6_ADDRSTRLEN];
	from_the_gateway(space, connection, RADIX_SOCKET_TYPE_DATAGRAM, &gateway, &member, by_udp,
			sizeof(by_udp));
	from_the_gateway(space, connection, RADIX_SOCKET_TYPE_STREAM, &gateway, &member, by_tcp,
			sizeof(by_tcp));
	address_text(&member, to, sizeof(to));
	printf("names: from port %d of the gateway to %s: udp %s, tcp %s\n", PROBE_PORT, to, by_udp,
			by_tcp);
	char at[INET6_ADDRSTRLEN];
	address_text(&gateway, at, sizeof(at));
	printf("names: serving %s at %s\n", segment, at);
	long until = now_ms() + seconds * 1000L;
	while(now_ms() < until) {
		int busy = answer_question(udp, space, name, answer);
		busy |= answer_question(udp6, space, name, answer);
		busy |= take_connection(tcp, connection);
		if(!busy)
			sleep_ms(IDLE_MS);
	}
	printf("names: served %ld seconds\n", seconds);
	return 0;
}

int main(int argc, char **argv) {
	if(argc >= 4 && strcmp(argv[1], "sync") == 0 && atoi(argv[2]) > 0)
		return run_sync(atoi(argv[2]), argv + 3);
	if((argc == 5 || argc == 6) && strcmp(argv[1], "attach") == 0)
		return run_attach(argv[2], argv[3], argv[4], argc == 6 ? argv[5] : NULL);
	if((argc == 5 || argc == 6) && strcmp(argv[1], "names") == 0)
		return run_names(argv[2], argv[3], argv[4], argc == 6 ? atol(argv[5]) : 60);
	fprintf(stderr, "usage: podman-steps sync COUNT PROGRAM [ARGUMENT...]\n"
			"       podman-steps attach SOCKET SEND EXPECT [LAST]\n"
			"       podman-steps names SEGMENT NAME ADDRESS [SECONDS]\n");
	return 2;
}
