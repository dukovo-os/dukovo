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
// the program's own, which hold 256 terminals each and 768 together with the
// machine's own, so that a container cannot take the 256 kept for the
// machine.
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
//                      the 257th, three instances make 768 with the
//                      terminals the machine has open, counted before and
//                      after, and the fourth's first is refused too, and
//                      /devices/pts still gives the machine's own
//   load-moves         `load_pages` fills the memory of a program that has
//                      not started from a file while a thread unmaps and
//                      maps it again: each call fills it all or says why
//                      not, and none of the file's bytes land in memory
//                      this program took meanwhile
//   share-moves        `share_pages` takes the memory of one such program
//                      for another while a thread puts the vDSO in its
//                      place: the same, and the clock the vDSO reads goes on

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <radix/radix.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

// radix-checkpoint(2): a record's header and its entries' tags and kinds.
#define RECORD_MAGIC UINT32_C(0x52434b44)
#define RECORD_VERSION 2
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
// A peer's Linux id that the container's user map has none for.
#define NO_ID UINT64_C(0xffffffff)

// The most terminals one folder of its own holds, and all of them together
// with the machine's own.
#define PTS_EACH 256
#define PTS_ALL 768

// The descriptor whose slot takes the number space, and the first of those
// the terminals take.
#define SPACE_FD 60
#define RACE_FD 61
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
// its peer acting for `user` and `group` and no Linux ids. Gives its length.
static size_t socket_record(uint8_t *record, uint32_t user, uint32_t group) {
	const uint64_t token[] = {UINT64_C(0x5eed)};
	const uint64_t kind[] = {FILE_KIND_UNIX_SOCKET};
	const uint64_t state[] = {SOCKET_TYPE_STREAM, PHASE_CONNECTED, 0, 0, 0, 0};
	const uint64_t peer[] = {0, user, group, NO_ID, NO_ID, NO_ID, NO_ID};
	const uint64_t stream[] = {1, 2, PIPE_SIZE, PIPE_SIZE, 0};
	size_t length = 16;
	length += add_entry(record + length, TAG_TOKEN, token, 1);
	length += add_entry(record + length, TAG_KIND, kind, 1);
	length += add_entry(record + length, TAG_SOCKET, state, 6);
	length += add_entry(record + length, TAG_PEER, peer, 7);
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

	// Its own buffer: `record` stays the caller's own for the second try.
	uint8_t foreign[512];
	size_t other = socket_record(foreign, user + 1, group);
	fresh_pair(ends);
	status = restore(ends[0], foreign, other, space);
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

// How many terminals the machine's own folder holds now: its entries but
// `ptmx`, each named by its number. They count toward the 768.
static int machine_terminals(void) {
	DIR *folder = opendir("/devices/pts");
	if(!folder)
		return -1;
	int count = 0;
	struct dirent *entry;
	while((entry = readdir(folder)))
		count += entry->d_name[0] >= '0' && entry->d_name[0] <= '9';
	closedir(folder);
	return count;
}

// Makes four folders of their own in the first four of `slots` and fills
// them in order, the first with one more than it holds, the fourth with
// one, the terminals taking the slots after: how many each made, and the
// status that ended each. Gives the slots used, or -1 having said why not.
static int fill_folders(const uint32_t *slots, int made[4], uint64_t refusals[4]) {
	int used = 4;
	for(int i = 0; i < 4; i++) {
		uint64_t status = radix_directory_pts_instance(RADIX_STARTUP_SLOT_ROOT, slots[i]);
		if(status != 0) {
			result("pts-instance", 0, "pts_instance %d: %s", i, status_text(status));
			for(int made_folder = 0; made_folder < i; made_folder++)
				radix_capability_delete(slots[made_folder]);
			return -1;
		}
	}
	const int most[4] = {PTS_EACH + 1, PTS_EACH, PTS_EACH, 1};
	for(int i = 0; i < 4; i++)
		made[i] = fill_folder(slots[i], slots, &used, most[i], &refusals[i]);
	return used;
}

// Closes the terminals and the folders `fill_folders` made.
static void empty_folders(const uint32_t *slots, int used) {
	for(int i = 4; i < used; i++)
		radix_capability_delete(slots[i]);
	for(int i = 0; i < 4; i++)
		radix_capability_delete(slots[i]);
}

static void pts_checks(void) {
	enum { SLOTS = PTS_ALL + PTS_EACH + 16, TRIES = 3 };
	// The capability space grows as the C library opens descriptors, and
	// these slots are past any it has opened: it is grown to hold them.
	uint32_t want = slot_of(PTS_FIRST_FD + SLOTS);
	struct radix_process_grow_results grown;
	uint64_t status = radix_process_grow(RADIX_STARTUP_SLOT_PROCESS, want, &grown);
	if(status != 0 || grown.slots < want) {
		result("pts-instance", 0, "the capability space did not grow to %u slots: %s", want, status_text(status));
		return;
	}
	uint32_t *slots = calloc(SLOTS, sizeof(uint32_t));
	if(!slots || spare_slots(PTS_FIRST_FD, slots, SLOTS) != 0) {
		result("pts-instance", 0, "no %d free slots to open terminals in", SLOTS);
		free(slots);
		return;
	}
	// The machine's terminals count toward the 768, so a program that
	// opens or closes one while the folders fill changes what the third
	// takes: they are counted again after the fourth's refusal, and the
	// folders made and filled again until both counts agree.
	int machine = -1, after = -1, used = 0, made[4];
	uint64_t refusals[4];
	for(int attempt = 0; attempt < TRIES; attempt++) {
		if(attempt > 0)
			empty_folders(slots, used);
		machine = machine_terminals();
		if(machine < 0 || machine > PTS_ALL - 2 * PTS_EACH) {
			result("pts-instance", 0, "the machine has %d terminals open, too many to fill three folders", machine);
			free(slots);
			return;
		}
		used = fill_folders(slots, made, refusals);
		if(used < 0) {
			free(slots);
			return;
		}
		after = machine_terminals();
		if(after == machine)
			break;
	}
	result("pts-instance-each", made[0] == PTS_EACH && is_no_space(refusals[0]), "one folder made %d terminals and then said: %s",
	       made[0], status_text(refusals[0]));
	if(after != machine) {
		result("pts-instance-all", 0, "the machine's terminals went from %d to %d while the folders filled, in each of %d tries",
		       machine, after, TRIES);
	} else {
		// The third takes what the machine's terminals leave of its 256.
		result("pts-instance-all",
		       made[1] == PTS_EACH && made[2] == PTS_ALL - 2 * PTS_EACH - machine && made[3] == 0 &&
		               is_no_space(refusals[3]),
		       "three folders made %d, %d and %d terminals with the machine's %d, and the fourth's first said: %s", made[0],
		       made[1], made[2], machine, status_text(refusals[3]));
	}
	int own = open("/devices/pts/ptmx", O_RDWR | O_NOCTTY);
	result("pts-machine", own >= 0, "the machine's own /devices/pts still gives a terminal: %s", own >= 0 ? "yes" : strerror(errno));
	if(own >= 0)
		close(own);
	empty_folders(slots, used);
	free(slots);
}

// The memory a thread changes while a restore's calls work on it, in a
// program that has not started: where it is, and how much.
#define PAGE UINT64_C(4096)
#define RACE_AT UINT64_C(0x100000000)
#define RACE_PAGES UINT64_C(1024)
#define RACE_MS 2000
// What every word of the file that is loaded holds.
#define RACE_WORD UINT64_C(0x5eed5eed5eed5eed)

struct race {
	uint32_t space;
	// Whether the vDSO takes the memory's place between two rounds.
	int vdso;
	atomic_int over;
};

static uint64_t map_race(uint32_t space) {
	struct radix_address_space_map_anonymous_results mapped;
	return radix_address_space_map_anonymous(space, RACE_AT, RACE_PAGES * PAGE, RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE,
	                                         RADIX_MAP_FLAGS_FIXED, &mapped);
}

static void *change_memory(void *argument) {
	struct race *race = argument;
	while(!atomic_load(&race->over)) {
		map_race(race->space);
		usleep(300);
		radix_address_space_discard(race->space, RACE_AT, RACE_PAGES * PAGE);
		if(race->vdso) {
			// Another build's vDSO, one entry of which the program calls: this
			// kernel's is mapped.
			struct radix_address_space_map_vdso_results same;
			radix_address_space_map_vdso(race->space, RACE_AT + RACE_PAGES / 2 * PAGE, "guard", 5, 1, &same);
			usleep(300);
		}
	}
	return NULL;
}

static long clock_ms(void) {
	struct timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

// Whether `status` is what a call says of memory that changed under it.
static int says_changed(uint64_t status) {
	return is_kernel(status, RADIX_KERNEL_NOT_MAPPED) || is_kernel(status, RADIX_KERNEL_WRONG_KIND) ||
	       is_kernel(status, RADIX_KERNEL_BAD_ADDRESS);
}

// Loads the file in slot `file` into the memory of the program whose space
// is `space`, or, with `into`, shares it with the space `into`, for as long
// as RACE_MS while a thread changes it, and says what came as `name`.
static void race_checks(const char *name, uint32_t space, uint32_t file, uint32_t into) {
	struct race race = {.space = space, .vdso = into != 0};
	pthread_t thread;
	if(pthread_create(&thread, NULL, change_memory, &race) != 0) {
		result(name, 0, "no thread");
		return;
	}
	int whole = 0, changed = 0, strays = 0;
	uint64_t other = 0;
	for(long end = clock_ms() + RACE_MS; clock_ms() < end;) {
		// Memory of this program's own, which takes frames the thread's
		// unmapping frees: it holds zeros until it is written.
		uint64_t *own = mmap(NULL, RACE_PAGES * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
		for(uint64_t page = 0; own != MAP_FAILED && page < RACE_PAGES; page++)
			*(volatile uint64_t *)&own[page * PAGE / 8] = 0;
		uint64_t status;
		if(into) {
			map_race(into);
			status = radix_address_space_share_pages(into, space, RACE_AT, RACE_AT, RACE_PAGES);
			radix_address_space_discard(into, RACE_AT, RACE_PAGES * PAGE);
		} else {
			status = radix_address_space_load_pages(space, RACE_AT, file, 0, RACE_PAGES);
		}
		whole += status == 0;
		changed += says_changed(status);
		if(status != 0 && !says_changed(status))
			other = status;
		if(own != MAP_FAILED) {
			for(uint64_t word = 0; word < RACE_PAGES * PAGE / 8; word++)
				strays += own[word] != 0;
			munmap(own, RACE_PAGES * PAGE);
		}
	}
	atomic_store(&race.over, 1);
	pthread_join(thread, NULL);
	radix_address_space_discard(space, RACE_AT, RACE_PAGES * PAGE);
	long before = clock_ms();
	usleep(20000);
	long passed = clock_ms() - before;
	result(name, changed > 0 && other == 0 && strays == 0 && passed >= 10 && passed < 10000,
	       "%d calls went through and %d said the memory changed; other %s, %d words of this program's memory changed, 20 ms took %ld ms",
	       whole, changed, status_text(other), strays, passed);
}

// The checks of memory that changes, with two programs that never start.
static void memory_checks(void) {
	enum { FIRST, FIRST_SPACE, SECOND, SECOND_SPACE, COUNT };
	uint32_t slots[COUNT];
	if(spare_slots(RACE_FD, slots, COUNT) != 0) {
		result("load-moves", 0, "no free slots");
		return;
	}
	for(int i = FIRST; i < COUNT; i += 2) {
		uint64_t status = radix_process_create(RADIX_STARTUP_SLOT_PROCESS, RADIX_OBJECT_KIND_PROCESS, 128, slots[i]);
		if(status == 0)
			status = radix_process_address_space(slots[i], slots[i + 1]);
		if(status != 0) {
			result("load-moves", 0, "no program to fill: %s", status_text(status));
			return;
		}
	}
	int file = memfd_create("guard", 0);
	uint64_t words[PAGE / 8];
	for(uint64_t word = 0; word < PAGE / 8; word++)
		words[word] = RACE_WORD;
	for(uint64_t page = 0; page < RACE_PAGES; page++) {
		if(write(file, words, PAGE) != (ssize_t)PAGE) {
			result("load-moves", 0, "the file: %s", strerror(errno));
			return;
		}
	}
	race_checks("load-moves", slots[FIRST_SPACE], slot_of(file), 0);
	race_checks("share-moves", slots[FIRST_SPACE], 0, slots[SECOND_SPACE]);
	close(file);
	for(int i = COUNT - 1; i >= 0; i--)
		radix_capability_delete(slots[i]);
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
	memory_checks();
	pts_checks();
	if(failed == 0)
		printf("guard: every check passed\n");
	else
		printf("guard: %d checks failed\n", failed);
	fflush(stdout);
	return failed != 0;
}
