// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the containers-checkpoint boot test runs first (ADRs 0954 and 0957):
// the rules that keep a program from using the calls of a restore for what a
// restore is not, run as a program with no rights beyond its own. It says a
// line for each, `guard: PASS NAME: DETAIL` or `guard: FAIL NAME: WHY`, and
// last `guard: every check passed` or how many did not.
//
// radix-file(2)'s `restore` gives a file the state a checkpoint's record
// describes, and so the program that asks needs a number space it made, as
// only its maker has the control right of one, and a file that nothing has
// read, written or asked a request of and that no other capability reaches.
// The record's peer must act for the caller's own user and group. And
// radix-directory(2)'s `pts_instance` makes folders of pseudo-terminals of
// the program's own, which hold 256 terminals each and 768 together, so that
// a container cannot take the machine's.
//
// The checks, each with a record of a stream socket's end, which is a header
// and four entries:
//
//   restore-own        a socket from `socketpair`, held once and not used,
//                      takes a record whose peer is the caller's user
//   restore-used       the same after one byte was written to it: busy
//   restore-shared     the same while a second capability reaches it: busy
//   restore-other-user a record that names another user at its other end:
//                      not_permitted, and the socket is left as it was
//   restore-not-owner  a record for a number space the caller holds no
//                      control right of: missing_rights
//   pts-instance       an instance makes 256 terminals and says no_space at
//                      the 257th, three instances make 768 and the fourth's
//                      first is refused too, and /devices/pts still gives
//                      the machine's own

#include <errno.h>
#include <fcntl.h>
#include <radix/radix.h>
#include <stdint.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <unistd.h>

// radix-checkpoint(2): a record's header and its entries' tags and kinds.
#define RECORD_MAGIC UINT32_C(0x52434b44)
#define RECORD_VERSION 1
#define RECORD_KIND_FILE 3
#define TAG_TOKEN 1
#define TAG_KIND 2
#define TAG_SOCKET 9
#define TAG_PEER 12
#define TAG_STREAM 13
#define FILE_KIND_UNIX_SOCKET 5
#define SOCKET_TYPE_STREAM 1
#define PHASE_CONNECTED 2
#define PIPE_SIZE 65536

// The most terminals one folder of its own holds, and all of them together.
#define PTS_EACH 256
#define PTS_ALL 768

// The descriptor whose slot takes the number space, and the first of those
// the terminals take.
#define SPACE_FD 60
#define PTS_FIRST_FD 100

static int failed;

// Says one check's result.
static void result(const char *name, int ok, const char *format, ...) __attribute__((format(printf, 3, 4)));
static void result(const char *name, int ok, const char *format, ...) {
	char text[200];
	va_list arguments;
	va_start(arguments, format);
	vsnprintf(text, sizeof(text), format, arguments);
	va_end(arguments);
	printf("guard: %s %s: %s\n", ok ? "PASS" : "FAIL", name, text);
	fflush(stdout);
	failed += !ok;
}

// Whether `status` is the kernel's error `code`.
static int is_kernel(uint64_t status, int code) {
	return RADIX_STATUS_DOMAIN(status) == RADIX_KERNEL_ERROR_DOMAIN && RADIX_STATUS_CODE(status) == code;
}

static int is_no_space(uint64_t status) {
	return RADIX_STATUS_DOMAIN(status) == RADIX_FILE_ERROR_DOMAIN ? RADIX_STATUS_CODE(status) == RADIX_FILE_NO_SPACE
	                                                              : is_kernel(status, RADIX_KERNEL_NO_ROOM);
}

// Puts a number of the status in words, for a line that says what came.
static const char *status_text(uint64_t status) {
	static char text[64];
	snprintf(text, sizeof(text), "status %#llx", (unsigned long long)status);
	return text;
}

// Appends the entry `tag` of `count` words to the record at `at`, and gives
// where the next one goes.
static size_t add_entry(uint8_t *at, uint32_t tag, const uint64_t *words, uint32_t count) {
	uint32_t length = count * 8;
	memcpy(at, &tag, 4);
	memcpy(at + 4, &length, 4);
	memcpy(at + 8, words, length);
	return 8 + length;
}

// The record of one end of a connected stream pair, 64 KiB pipes empty, with
// its peer acting for `user` and `group`. Gives its length.
static size_t socket_record(uint8_t *record, uint32_t user, uint32_t group) {
	const uint64_t token[] = {UINT64_C(0x5eed)};
	const uint64_t kind[] = {FILE_KIND_UNIX_SOCKET};
	const uint64_t state[] = {SOCKET_TYPE_STREAM, PHASE_CONNECTED, 0, 0, 0, 0};
	const uint64_t peer[] = {0, user, group};
	const uint64_t stream[] = {1, 2, PIPE_SIZE, PIPE_SIZE, 0};
	size_t length = 16;
	length += add_entry(record + length, TAG_TOKEN, token, 1);
	length += add_entry(record + length, TAG_KIND, kind, 1);
	length += add_entry(record + length, TAG_SOCKET, state, 6);
	length += add_entry(record + length, TAG_PEER, peer, 3);
	length += add_entry(record + length, TAG_STREAM, stream, 5);
	uint32_t header[4] = {RECORD_MAGIC, RECORD_VERSION, RECORD_KIND_FILE, (uint32_t)length};
	memcpy(record, header, sizeof(header));
	return length;
}

// The slot of descriptor `fd`.
static uint32_t slot_of(int fd) {
	return RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fd;
}

// The restore of `record` into the end `ours` of a pair, with `space` the
// number space of the program's own making.
static uint64_t restore(int ours, const uint8_t *record, size_t length, uint32_t space) {
	return radix_file_restore(slot_of(ours), record, length, slot_of(ours), 0, NULL, 0, space);
}

// A pair whose ends nothing has used, as `socketpair` gives them.
static int fresh_pair(int ends[2]) {
	return socketpair(AF_UNIX, SOCK_STREAM, 0, ends) == 0;
}

static void restore_checks(uint32_t space) {
	uint8_t record[512];
	uid_t user = getuid();
	gid_t group = getgid();
	size_t own = socket_record(record, user, group);
	int ends[2];
	if(!fresh_pair(ends)) {
		result("restore-own", 0, "socketpair: %s", strerror(errno));
		return;
	}
	uint64_t status = restore(ends[0], record, own, space);
	result("restore-own", status == 0, "a socket nothing has used takes a record of its own user: %s",
	       status == 0 ? "restored" : status_text(status));
	close(ends[0]);
	close(ends[1]);

	fresh_pair(ends);
	if(write(ends[0], "x", 1) != 1)
		result("restore-used", 0, "write: %s", strerror(errno));
	status = restore(ends[0], record, own, space);
	result("restore-used", is_kernel(status, RADIX_KERNEL_BUSY), "a socket that was written to is refused: %s",
	       status_text(status));
	close(ends[0]);
	close(ends[1]);

	fresh_pair(ends);
	int copy = dup(ends[0]);
	status = restore(ends[0], record, own, space);
	result("restore-shared", copy >= 0 && is_kernel(status, RADIX_KERNEL_BUSY),
	       "a socket a second capability reaches is refused: %s", status_text(status));
	if(copy >= 0)
		close(copy);
	close(ends[0]);
	close(ends[1]);

	size_t other = socket_record(record, user + 1, group);
	fresh_pair(ends);
	status = restore(ends[0], record, other, space);
	uint64_t again = restore(ends[0], record, own, space);
	result("restore-other-user", is_kernel(status, RADIX_KERNEL_NOT_PERMITTED) && again == 0,
	       "another user at the other end is refused (%s) and the socket then takes its own user's record (%s)",
	       status_text(status), status_text(again));
	close(ends[0]);
	close(ends[1]);

	fresh_pair(ends);
	status = restore(ends[0], record, own, RADIX_STARTUP_SLOT_PROCESS);
	result("restore-not-owner", status != 0 && !is_kernel(status, RADIX_KERNEL_BUSY),
	       "a slot that is no number space of the caller's making is refused: %s", status_text(status));
	close(ends[0]);
	close(ends[1]);
}

// Gives each of `count` slots the number of a descriptor from `first` on that
// nothing holds: the calls that make capabilities take the slots they are
// given, and the C library's own calls take the lowest free descriptors, far
// below these.
static int spare_slots(int first, uint32_t *slots, int count) {
	for(int i = 0; i < count; i++) {
		if(fcntl(first + i, F_GETFD) >= 0 || errno != EBADF)
			return -1;
		slots[i] = slot_of(first + i);
	}
	return 0;
}

// Opens `ptmx` of the folder in slot `folder` into `slot`.
static uint64_t open_terminal(uint32_t folder, uint32_t slot) {
	struct radix_directory_open_results opened;
	return radix_directory_open(folder, "ptmx", 4, RADIX_OPEN_FLAGS_NO_TERMINAL,
	                            RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE, slot, 0, &opened);
}

// Makes terminals in the folder until one is refused: how many came, and
// the status of the refusal. `slots` hold the free slots from `*used` on.
static int fill_folder(uint32_t folder, const uint32_t *slots, int *used, int most, uint64_t *refusal) {
	int made = 0;
	*refusal = 0;
	while(made < most) {
		*refusal = open_terminal(folder, slots[*used]);
		if(*refusal != 0)
			break;
		(*used)++;
		made++;
	}
	return made;
}

static void pts_checks(void) {
	struct rlimit files;
	getrlimit(RLIMIT_NOFILE, &files);
	files.rlim_cur = files.rlim_max < PTS_ALL + PTS_FIRST_FD + 300 ? files.rlim_max : PTS_ALL + PTS_FIRST_FD + 300;
	if(setrlimit(RLIMIT_NOFILE, &files) != 0)
		result("pts-instance", 0, "the limit of open files stays at %lu: %s", (unsigned long)files.rlim_cur, strerror(errno));
	enum { SLOTS = PTS_ALL + PTS_EACH + 16 };
	uint32_t *slots = calloc(SLOTS, sizeof(uint32_t));
	if(!slots || spare_slots(PTS_FIRST_FD, slots, SLOTS) != 0) {
		result("pts-instance", 0, "no %d free slots to open terminals in", SLOTS);
		return;
	}
	int used = 0, folders[4];
	for(int i = 0; i < 4; i++)
		folders[i] = used++;
	uint64_t refusal;
	int made[4];
	for(int i = 0; i < 4; i++) {
		uint64_t status = radix_directory_pts_instance(RADIX_STARTUP_SLOT_ROOT, slots[folders[i]]);
		if(status != 0) {
			result("pts-instance", 0, "pts_instance %d: %s", i, status_text(status));
			return;
		}
	}
	made[0] = fill_folder(slots[folders[0]], slots, &used, PTS_EACH + 1, &refusal);
	result("pts-instance-each", made[0] == PTS_EACH && is_no_space(refusal), "one folder made %d terminals and then said: %s", made[0],
	       status_text(refusal));
	made[1] = fill_folder(slots[folders[1]], slots, &used, PTS_EACH, &refusal);
	made[2] = fill_folder(slots[folders[2]], slots, &used, PTS_EACH, &refusal);
	made[3] = fill_folder(slots[folders[3]], slots, &used, 1, &refusal);
	result("pts-instance-all", made[1] == PTS_EACH && made[2] == PTS_EACH && made[3] == 0 && is_no_space(refusal),
	       "three folders made %d, %d and %d terminals, and the fourth's first said: %s", made[0], made[1], made[2], status_text(refusal));
	int machine = open("/devices/pts/ptmx", O_RDWR | O_NOCTTY);
	result("pts-machine", machine >= 0, "the machine's own /devices/pts still gives a terminal: %s", machine >= 0 ? "yes" : strerror(errno));
	if(machine >= 0)
		close(machine);
	for(int i = 4; i < used; i++)
		radix_capability_delete(slots[i]);
	for(int i = 0; i < 4; i++)
		radix_capability_delete(slots[folders[i]]);
	free(slots);
}

int main(void) {
	uint32_t space;
	if(spare_slots(SPACE_FD, &space, 1) != 0) {
		printf("guard: FAIL setup: no free slot\n");
		return 1;
	}
	uint64_t status = radix_process_make_number_space(RADIX_STARTUP_SLOT_PROCESS, space);
	if(status != 0) {
		printf("guard: FAIL setup: make_number_space: %s\n", status_text(status));
		return 1;
	}
	restore_checks(space);
	radix_capability_delete(space);
	pts_checks();
	if(failed == 0)
		printf("guard: every check passed\n");
	else
		printf("guard: %d checks failed\n", failed);
	fflush(stdout);
	return failed != 0;
}
