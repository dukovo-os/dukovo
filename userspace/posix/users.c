// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The users boot test (ADR 0632): a user map, and a directory capability
// that shows the owners and modes its files' records keep. The test runs
// as root, who is the person here: it makes a map in which it is inside
// id 0 and 65536 ids from 100000 are 1 to 65536, puts it on a capability
// to a tree of its own in /tmp, and checks through it that a file shows
// its record's owner, group and mode, or with none its real owner mapped
// back (or 65534 for anyone else's) and its real mode; that the test, in
// no map, acts as its own inside id with no capabilities there; that
// chown and chmod write the record and never the real owner, and move the
// real mode toward the forced one; that what is made through it gets a
// record; that the record's name is hidden; that a device a record shows
// does not open; that a memory filesystem, as a container's /dev/shm,
// keeps the records of what is made in it and no other attribute; that a
// process the test made joins the map and takes
// credentials in it; and that a process may be given an exec filter,
// which its exec checks and its end drops, and which a Linux program the
// process runs takes, in no map with no_new_privs alone and in the map
// without it (ADR 0634); and that a process in the map runs a Linux
// program its user may not read, and where that is refused (ADR 1346); and
// that a trace made in the map ends where the traced process runs a program
// as a user its tracer could not trace.
// The map's own refusals and `info` come first.
//
// With the argument "inside" it is a program that a process of the test
// runs in the map as user and group 1000 with no capability, the map in
// descriptor 3's slot and the tree through it in descriptor 4's: it checks
// that the native calls give it no more in the map than Linux's would. With "network" it is what a Linux program
// becomes once it has a network space of its own, and says by its exit
// status whether it may change the space. With "traces" it traces the child
// it has.

#include <elf.h>
#include <radix/radix.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/stat.h>
#include <sys/xattr.h>

#include "check.h"
#include "names.h"

#define TREE "/tmp/users"
#define TREE_REL "tmp/users"
#define RECORD "user.containers.override_stat"

// What a map of users or groups is made of.
struct range {
	uint32_t inside, outside, count;
};

// A rootless container's: root inside is the person, and 65536 ids from
// 100000 are 1 to 65536.
static const struct range RANGES[] = {{0, 0, 1}, {1, 100000, 65536}};

// The slots the test holds: the map, the tree, and the tree through the
// map.
static uint32_t map_slot, tree_slot, mapped_slot;

// Makes a map of `users` and `groups` in `to`.
static uint64_t make_map(const struct range *users, size_t user_count,
		const struct range *groups, size_t group_count, uint32_t to) {
	return radix_process_make_user_map(RADIX_STARTUP_SLOT_PROCESS, users,
			user_count * sizeof(struct range), groups, group_count * sizeof(struct range), to);
}

// What `path` beneath the directory in `dir` is, without following a
// link.
static struct radix_file_status status_of(uint32_t dir, const char *path) {
	struct radix_file_status status = {0};
	CHECK(radix_directory_stat(dir, path, strlen(path), RADIX_PATH_FLAGS_NO_FOLLOW, &status,
				  sizeof(status)) == 0);
	return status;
}

// Makes the file `name` in the tree with `mode`, owned by `owner`, and
// with `record` as its record unless that is NULL.
static void make_file(const char *name, mode_t mode, uid_t owner, const char *record) {
	char path[64];
	snprintf(path, sizeof(path), TREE "/%s", name);
	int fd = open(path, O_CREAT | O_WRONLY | O_TRUNC, mode);
	CHECK(fd >= 0);
	CHECK(fchmod(fd, mode) == 0);
	CHECK(fchown(fd, owner, owner) == 0);
	if(record)
		CHECK(fsetxattr(fd, RECORD, record, strlen(record), 0) == 0);
	close(fd);
}

// The record of `name` in the tree, as the real tree shows it, in `out`.
static void record_of(const char *name, char *out, size_t size) {
	char path[64];
	snprintf(path, sizeof(path), TREE "/%s", name);
	ssize_t len = getxattr(path, RECORD, out, size - 1);
	CHECK(len >= 0);
	out[len < 0 ? 0 : len] = 0;
}

// The map refuses what Linux's uid_map refuses, and says what it holds.
static void maps(void) {
	uint32_t slot;
	spare(&slot, 1);
	const struct range overlap[] = {{0, 0, 10}, {5, 100, 10}};
	CHECK_STATUS(make_map(overlap, 2, RANGES, 2, slot), EINVAL);
	const struct range empty[] = {{0, 0, 0}};
	CHECK_STATUS(make_map(empty, 1, RANGES, 2, slot), EINVAL);
	const struct range wrapping[] = {{0xffffff00, 0, 0x100}};
	CHECK_STATUS(make_map(wrapping, 1, RANGES, 2, slot), EINVAL);
	CHECK_STATUS(make_map(RANGES, 0, RANGES, 2, slot), EINVAL);
	CHECK_STATUS(radix_process_make_user_map(RADIX_STARTUP_SLOT_PROCESS, RANGES, 7, RANGES,
				     sizeof(RANGES), slot),
			EINVAL);
	// Given in any order, kept by their inside ids.
	const struct range backward[] = {RANGES[1], RANGES[0]};
	CHECK(make_map(backward, 2, RANGES, 2, map_slot) == 0);
	struct range users[4], groups[4];
	struct radix_user_map_info_results info;
	CHECK(radix_user_map_info(map_slot, users, sizeof(users), groups, sizeof(groups), &info) == 0);
	CHECK(info.user_ranges == 2 && info.group_ranges == 2 && info.owner == getuid());
	CHECK(info.id != 0);
	CHECK(users[0].inside == 0 && users[0].count == 1 && users[1].inside == 1);
	CHECK(users[1].outside == 100000 && users[1].count == 65536);
	// A buffer that holds one range gets one.
	struct range one[2] = {{9, 9, 9}, {7, 7, 7}};
	CHECK(radix_user_map_info(map_slot, one, sizeof(struct range) + 4, NULL, 0, &info) == 0);
	CHECK(one[0].inside == 0 && one[1].inside == 7);
}

// Files show their records' owners and modes, or their real ones mapped
// back.
static void shown(void) {
	struct radix_file_status plain = status_of(mapped_slot, "plain");
	CHECK(plain.owner == 0 && plain.group == 0 && plain.mode == 0644);
	struct radix_file_status recorded = status_of(mapped_slot, "recorded");
	CHECK(recorded.owner == 33 && recorded.group == 44 && recorded.mode == 0640);
	struct radix_file_status theirs = status_of(mapped_slot, "theirs");
	CHECK(theirs.owner == RADIX_USER_MAP_OVERFLOW_ID && theirs.group == RADIX_USER_MAP_OVERFLOW_ID);
	struct radix_file_status device = status_of(mapped_slot, "device");
	CHECK(device.kind == RADIX_FILE_KIND_CHAR_DEVICE);
	CHECK(device.device == ((UINT64_C(1) << 32) | 3));
	// Without the map, what they truly are.
	struct radix_file_status real = status_of(tree_slot, "recorded");
	CHECK(real.owner == getuid() && real.mode == 0600 && real.kind == RADIX_FILE_KIND_FILE);
	// A record that does not parse shows the real values.
	struct radix_file_status bad = status_of(mapped_slot, "garbled");
	CHECK(bad.owner == 0 && bad.mode == 0644);
}

// The test is in no map, so through the map it acts as the inside ids
// the map gives its own, root's, as Linux has a caller outside a user
// namespace use an idmapped mount, but with none of root's capabilities
// there: another's file does not open for it, and it gives nothing away.
static void outside(void) {
	struct radix_directory_open_results opened;
	uint32_t slot;
	spare(&slot, 1);
	CHECK_STATUS(radix_directory_open(mapped_slot, "recorded", 8, 0, RADIX_RIGHTS_READ, slot,
				     0, &opened),
			EACCES);
	CHECK(radix_directory_open(tree_slot, "recorded", 8, 0, RADIX_RIGHTS_READ, slot, 0,
			      &opened) == 0);
	radix_capability_delete(slot);
	CHECK_STATUS(radix_directory_set_access(mapped_slot, "plain", 5, 0, 33, 33,
				     RADIX_DIRECTORY_KEEP),
			EPERM);
}

// chown and chmod through the map write the record; the real owner stays.
static void changed(void) {
	char record[64];
	mode_t mask = umask(022);
	CHECK(radix_directory_set_access(mapped_slot, "plain", 5, 0, 0, 0, RADIX_DIRECTORY_KEEP) ==
			0);
	struct radix_file_status plain = status_of(mapped_slot, "plain");
	CHECK(plain.owner == 0 && plain.group == 0);
	CHECK(status_of(tree_slot, "plain").owner == getuid());
	record_of("plain", record, sizeof(record));
	CHECK(strcmp(record, "0:0:0644:file") == 0);
	// The real mode moves toward the forced one: 0700 with an execute
	// bit asked for.
	CHECK(radix_directory_set_access(mapped_slot, "plain", 5, 0, RADIX_DIRECTORY_KEEP,
			      RADIX_DIRECTORY_KEEP, 0755) == 0);
	CHECK(status_of(mapped_slot, "plain").mode == 0755);
	CHECK(status_of(tree_slot, "plain").mode == 0700);
	record_of("plain", record, sizeof(record));
	CHECK(strcmp(record, "0:0:0755:file") == 0);
	// An id the map does not hold.
	CHECK_STATUS(radix_directory_set_access(mapped_slot, "plain", 5, 0, 70000,
				     RADIX_DIRECTORY_KEEP, RADIX_DIRECTORY_KEEP),
			EINVAL);
	// Another's file takes no record.
	CHECK_STATUS(radix_directory_set_access(mapped_slot, "theirs", 6, 0, 33, 33,
				     RADIX_DIRECTORY_KEEP),
			EPERM);
	// What is made through the map gets a record of its inside ids.
	struct radix_directory_open_results opened;
	uint32_t made;
	spare(&made, 1);
	CHECK(radix_directory_open(mapped_slot, "made", 4, RADIX_OPEN_FLAGS_CREATE,
			      RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE, made, 0666, &opened) == 0);
	radix_capability_delete(made);
	record_of("made", record, sizeof(record));
	CHECK(strcmp(record, "0:0:0644:file") == 0);
	CHECK(status_of(tree_slot, "made").mode == 0600);
	CHECK(radix_directory_make_directory(mapped_slot, "inner", 5, 0755) == 0);
	CHECK(status_of(tree_slot, "inner").mode == 0700);
	CHECK(status_of(mapped_slot, "inner").mode == 0755);
	umask(mask);
}

// The record's name is hidden through the map.
static void hidden(void) {
	char names[512];
	struct radix_directory_list_attributes_results listed;
	CHECK(radix_directory_list_attributes(mapped_slot, "recorded", 8, 0, names, sizeof(names),
			      &listed) == 0);
	int seen = 0;
	for(uint64_t at = 0; at < listed.len && at < sizeof(names); at += strlen(names + at) + 1)
		seen |= strcmp(names + at, RECORD) == 0;
	CHECK(!seen);
	char value[64];
	struct radix_directory_get_attribute_results got;
	CHECK_STATUS(radix_directory_get_attribute(mapped_slot, "recorded", 8, 0, RECORD,
				     strlen(RECORD), value, sizeof(value), &got),
			ENODATA);
	CHECK_STATUS(radix_directory_set_attribute(mapped_slot, "recorded", 8, 0, RECORD,
				     strlen(RECORD), "0:0:0777", 8),
			EPERM);
	CHECK_STATUS(radix_directory_remove_attribute(mapped_slot, "recorded", 8, 0, RECORD,
				     strlen(RECORD)),
			ENODATA);
	// Through the tree without the map it is there.
	CHECK(radix_directory_get_attribute(tree_slot, "recorded", 8, 0, RECORD, strlen(RECORD),
			      value, sizeof(value), &got) == 0);
}

// A device a record shows opens as on a nodev mount.
static void devices(void) {
	struct radix_directory_open_results opened;
	uint32_t slot;
	spare(&slot, 1);
	CHECK_STATUS(radix_directory_open(mapped_slot, "device", 6, 0, RADIX_RIGHTS_READ, slot, 0,
				     &opened),
			EACCES);
	CHECK(radix_directory_open(tree_slot, "device", 6, 0, RADIX_RIGHTS_READ, slot, 0,
			      &opened) == 0);
	radix_capability_delete(slot);
}

// A memory filesystem, a container's /dev/shm, keeps the record of what
// is made in it through the map, which chmod through the map changes,
// and no other attribute.
static void memory(void) {
	uint32_t slots[3];
	spare(slots, 3);
	uint32_t memory = slots[0], mapped = slots[1], made = slots[2];
	CHECK(radix_directory_memory_filesystem(tree_slot, memory, 0, 0) == 0);
	CHECK(radix_directory_map_owners(memory, map_slot, mapped) == 0);
	mode_t mask = umask(022);
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(mapped, "segment", 7, RADIX_OPEN_FLAGS_CREATE,
			      RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE, made, 0666, &opened) == 0);
	radix_capability_delete(made);
	umask(mask);
	char record[64];
	struct radix_directory_get_attribute_results got;
	CHECK(radix_directory_get_attribute(memory, "segment", 7, 0, RECORD, strlen(RECORD),
			      record, sizeof(record) - 1, &got) == 0);
	record[got.len < sizeof(record) ? got.len : 0] = 0;
	CHECK(strcmp(record, "0:0:0644:file") == 0);
	CHECK(status_of(memory, "segment").mode == 0600);
	CHECK(status_of(mapped, "segment").mode == 0644);
	CHECK(radix_directory_set_access(mapped, "segment", 7, 0, RADIX_DIRECTORY_KEEP,
			      RADIX_DIRECTORY_KEEP, 0640) == 0);
	CHECK(status_of(mapped, "segment").mode == 0640);
	CHECK(radix_directory_get_attribute(memory, "segment", 7, 0, RECORD, strlen(RECORD),
			      record, sizeof(record) - 1, &got) == 0);
	record[got.len < sizeof(record) ? got.len : 0] = 0;
	CHECK(strcmp(record, "0:0:0640:file") == 0);
	// A record of another owner's file: the test, root inside with no
	// capabilities there, may not open it.
	CHECK(radix_directory_set_attribute(memory, "segment", 7, 0, RECORD, strlen(RECORD),
			      "70:70:0600:file", 15) == 0);
	CHECK(status_of(mapped, "segment").owner == 70);
	CHECK_STATUS(radix_directory_open(mapped, "segment", 7, 0, RADIX_RIGHTS_READ, made, 0,
				     &opened),
			EACCES);
	CHECK_STATUS(radix_directory_set_attribute(memory, "segment", 7, 0, "user.other", 10,
				     "x", 1),
			EOPNOTSUPP);
	// Its folder is sticky, and the record's owner is not the test.
	CHECK(radix_directory_remove(memory, "segment", 7) == 0);
	radix_capability_delete(mapped);
	radix_capability_delete(memory);
}

// A process the test made, which has not run, joins the map (ADR 0634):
// set_credentials, invalid_argument for a process in no map, then takes
// ids the map holds and refuses one it does not; a host name joins it
// once; and what is no map, space or host name does not.
static void joined(void) {
	uint32_t s[3];
	spare(s, 3);
	uint32_t child = s[0], host = s[1], file = s[2];
	CHECK(radix_process_create(RADIX_STARTUP_SLOT_PROCESS, RADIX_OBJECT_KIND_PROCESS, 128,
				  child) == 0);
	struct radix_credentials credentials = {
			.user = 33,
			.effective_user = 33,
			.saved_user = 33,
			.fs_user = 33,
			.group = 33,
			.effective_group = 33,
			.saved_group = 33,
			.fs_group = 33,
	};
	CHECK_STATUS(radix_process_set_credentials(RADIX_STARTUP_SLOT_PROCESS, child,
				     &credentials, sizeof(credentials)),
			EINVAL);
	CHECK(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, child, map_slot) == 0);
	CHECK(radix_process_set_credentials(RADIX_STARTUP_SLOT_PROCESS, child, &credentials,
			      sizeof(credentials)) == 0);
	credentials.user = 70000;
	CHECK_STATUS(radix_process_set_credentials(RADIX_STARTUP_SLOT_PROCESS, child,
				     &credentials, sizeof(credentials)),
			EINVAL);
	const char name[] = "joined", domain[] = "test";
	CHECK(radix_process_make_host_name(RADIX_STARTUP_SLOT_PROCESS, name, strlen(name), domain,
			      strlen(domain), host) == 0);
	CHECK(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, child, host) == 0);
	CHECK_STATUS(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, child, host), EEXIST);
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, TREE_REL, strlen(TREE_REL),
			      RADIX_OPEN_FLAGS_DIRECTORY, RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	CHECK_STATUS(radix_process_join(RADIX_STARTUP_SLOT_PROCESS, child, file), EBADF);
	// The host name's own interface reads back what it was made with.
	char got_name[64], got_domain[64];
	struct radix_host_name_get_results got;
	CHECK(radix_host_name_get(host, got_name, sizeof(got_name), got_domain, sizeof(got_domain),
			      &got) == 0);
	CHECK(got.name_len == strlen(name) && memcmp(got_name, name, got.name_len) == 0);
	CHECK(got.domain_len == strlen(domain) && memcmp(got_domain, domain, got.domain_len) == 0);
	char too_long[65];
	memset(too_long, 'x', sizeof(too_long));
	CHECK_STATUS(radix_host_name_set(host, too_long, sizeof(too_long), domain, strlen(domain)),
			EINVAL);
	radix_capability_delete(file);
	radix_capability_delete(host);
	radix_capability_delete(child);
}

// The block `exec` takes to run `path`, a path beneath the root, with
// itself as its one argument and no environment, in `/`.
static size_t bare_block(char *block, const char *path) {
	struct radix_exec_header header = {RADIX_PROCESS_EXEC_VERSION, 1, 0, 2};
	size_t at = sizeof(header);
	const char *strings[] = {path, "/", path};
	for(size_t i = 0; i < sizeof(strings) / sizeof(strings[0]); i++) {
		size_t len = strlen(strings[i]) + 1;
		memcpy(block + at, strings[i], len);
		at += len;
	}
	memcpy(block, &header, sizeof(header));
	return at;
}

// Static Linux programs, each an ELF header and one segment, the whole
// file, that ends in its code: one exits at once with LINUX_EXIT_STATUS,
// one with the low byte of its effective user, and one calls
// unshare(CLONE_NEWNET) and execs this program with "network". The last
// three are the second again, once with a record that lets everyone in the
// map run it and no one read it, once for the real user THEIR_USER, who lets
// others run it alone, and once with a record that has it run as the map's
// root (set-user-ID); a script names the one before as its interpreter.
// LINUX_FORKS is made by the test that runs it (traced_inside).
#define LINUX_EXIT "linux-exit"
#define LINUX_EXIT_STATUS 7
#define LINUX_USER "linux-user"
#define LINUX_NETWORK "linux-network"
#define LINUX_UNREAD "linux-unread"
#define LINUX_THEIRS "linux-theirs"
#define LINUX_AS_ROOT "linux-as-root"
#define LINUX_FORKS "linux-forks"
#define TRACER "tracer"
#define THEIR_USER 1234
#define SCRIPT "script"

// The bits of the status "network" exits with: the control right on the
// space in its SLOT_NETWORK, and on the one namespace_of gives it.
#define SLOT_CONTROLS 1
#define GIVEN_CONTROLS 2
#define NETWORK_FAILED 128

// What "traces" exits with.
#define TRACED_TO_ITS_END 1
#define TRACE_ENDED 2
#define TRACE_FAILED 128

// The user and group the test is inside the map, and what LINUX_USER exits
// with as that user.
#define INSIDE_USER 1000
#define INSIDE_USER_STATUS (INSIDE_USER & 0xff)

// Writes the program `name` of `length` bytes of code in the tree. With no
// note of Dukovo's and no interpreter, the kernel runs it as a Linux
// program.
static void make_linux_program(const char *name, const uint8_t *code, size_t length) {
	const uint64_t base = 0x400000;
	struct linux_exit {
		Elf64_Ehdr header;
		Elf64_Phdr segment;
		uint8_t code[128];
	} image = {0};
	CHECK(length <= sizeof(image.code));
	memcpy(image.header.e_ident, ELFMAG, SELFMAG);
	image.header.e_ident[EI_CLASS] = ELFCLASS64;
	image.header.e_ident[EI_DATA] = ELFDATA2LSB;
	image.header.e_ident[EI_VERSION] = EV_CURRENT;
	image.header.e_type = ET_EXEC;
	image.header.e_machine = EM_X86_64;
	image.header.e_version = EV_CURRENT;
	image.header.e_entry = base + offsetof(struct linux_exit, code);
	image.header.e_phoff = offsetof(struct linux_exit, segment);
	image.header.e_ehsize = sizeof(image.header);
	image.header.e_phentsize = sizeof(image.segment);
	image.header.e_phnum = 1;
	image.segment.p_type = PT_LOAD;
	image.segment.p_flags = PF_R | PF_X;
	image.segment.p_vaddr = base;
	image.segment.p_paddr = base;
	image.segment.p_filesz = sizeof(image);
	image.segment.p_memsz = sizeof(image);
	image.segment.p_align = 0x1000;
	memcpy(image.code, code, length);
	char path[64];
	snprintf(path, sizeof(path), TREE "/%s", name);
	int fd = open(path, O_CREAT | O_WRONLY | O_TRUNC, 0755);
	CHECK(fd >= 0);
	CHECK(write(fd, &image, sizeof(image)) == (ssize_t)sizeof(image));
	close(fd);
}

// Sets the record of `name` in the tree.
static void set_record(const char *name, const char *record) {
	char path[64];
	snprintf(path, sizeof(path), TREE "/%s", name);
	CHECK(setxattr(path, RECORD, record, strlen(record), 0) == 0);
}

// Makes the Linux programs.
static void make_linux_programs(void) {
	// mov edi, LINUX_EXIT_STATUS; mov eax, 231 (exit_group); syscall
	static const uint8_t leaves[] = {0xbf, LINUX_EXIT_STATUS, 0, 0, 0, 0xb8, 231, 0, 0, 0,
			0x0f, 0x05};
	// mov eax, 107 (geteuid); syscall; mov edi, eax; mov eax, 231; syscall
	static const uint8_t names[] = {0xb8, 107, 0, 0, 0, 0x0f, 0x05, 0x89, 0xc7, 0xb8, 231, 0,
			0, 0, 0x0f, 0x05};
	// mov edi, CLONE_NEWNET; mov eax, 272 (unshare); syscall; test eax, eax;
	// jne out; lea rdi, [path]; push rax; mov rdx, rsp; lea rcx, [argument];
	// push rcx; push rdi; mov rsi, rsp; mov eax, 59 (execve); syscall;
	// out: mov edi, 255; mov eax, 231; syscall; path; argument
	static const uint8_t moves[] =
			"\xbf\x00\x00\x00\x40\xb8\x10\x01\x00\x00\x0f\x05\x85\xc0"
			"\x75\x1e\x48\x8d\x3d\x23\x00\x00\x00\x50\x48\x89\xe2\x48\x8d\x0d\x32\x00\x00\x00"
			"\x51\x57\x48\x89\xe6\xb8\x3b\x00\x00\x00\x0f\x05"
			"\xbf\xff\x00\x00\x00\xb8\xe7\x00\x00\x00\x0f\x05"
			"/system/tests/posix/users\0network";
	make_linux_program(LINUX_EXIT, leaves, sizeof(leaves));
	make_linux_program(LINUX_USER, names, sizeof(names));
	make_linux_program(LINUX_NETWORK, moves, sizeof(moves));
	make_linux_program(LINUX_UNREAD, names, sizeof(names));
	set_record(LINUX_UNREAD, "33:33:0111:file");
	make_linux_program(LINUX_THEIRS, names, sizeof(names));
	CHECK(chmod(TREE "/" LINUX_THEIRS, 0711) == 0);
	CHECK(chown(TREE "/" LINUX_THEIRS, THEIR_USER, THEIR_USER) == 0);
	make_linux_program(LINUX_AS_ROOT, names, sizeof(names));
	set_record(LINUX_AS_ROOT, "0:0:04755:file");
	make_file(SCRIPT, 0755, getuid(), NULL);
	int fd = open(TREE "/" SCRIPT, O_WRONLY);
	CHECK(fd >= 0 && write(fd, "#!" TREE "/" LINUX_THEIRS "\n", strlen(TREE LINUX_THEIRS) + 4) > 0);
	close(fd);
}

// Execs `path`, a Linux program beneath the root that is open in `file`, in
// `child`, a process the test made, and checks that it exits with
// `expected`.
static void run_linux(uint32_t child, uint32_t file, const char *path, int expected) {
	static char block[RADIX_PROCESS_EXEC_MAX];
	struct radix_process_info_results info;
	CHECK(radix_process_info(child, &info) == 0);
	CHECK(radix_process_exec(child, file, block, bare_block(block, path)) == 0);
	int status = 0;
	CHECK(waitpid((pid_t)info.number, &status, 0) == (pid_t)info.number);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == expected);
}

// The exec filter (ADR 0634): refused for the test's own process, which
// has run; set for a process the test made, in no map, as the process's
// exec is what checks it, and set again with each flag; refused for a
// program radix-bpf refuses, an empty one or one that is not whole
// instructions, and for a flag it does not know. While it waits, the
// process's exec of a Dukovo program is EACCES, as the filter speaks
// Linux's numbers. Each process keeps its own, however many wait, and its
// end drops it.
static void exec_filters(void) {
	// RET SECCOMP_RET_ALLOW, as struct sock_filter holds it.
	static const uint8_t allow[8] = {0x06, 0, 0, 0, 0x00, 0x00, 0xff, 0x7f};
	// A jump past the program's end.
	static const uint8_t jump_out[16] = {0x05, 0, 0, 0, 5, 0, 0, 0, 0x06, 0, 0, 0, 0, 0, 0xff,
			0x7f};
	static char block[RADIX_PROCESS_EXEC_MAX];
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	CHECK_STATUS(radix_process_exec_filter(me, me, allow, sizeof(allow), 0), EINVAL);
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow), 0) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow),
			      RADIX_EXEC_FILTER_FLAGS_LOG) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow),
			      RADIX_EXEC_FILTER_FLAGS_SPEC_ALLOW) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow),
			      RADIX_EXEC_FILTER_FLAGS_NO_NEW_PRIVS) == 0);
	CHECK_STATUS(radix_process_exec_filter(me, child, allow, 0, 0), EINVAL);
	CHECK_STATUS(radix_process_exec_filter(me, child, allow, 7, 0), EINVAL);
	CHECK_STATUS(radix_process_exec_filter(me, child, jump_out, sizeof(jump_out), 0), EINVAL);
	CHECK_STATUS(radix_process_exec_filter(me, child, allow, sizeof(allow), 0x80), EINVAL);
	const char *program = "system/tests/posix/users";
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, program, strlen(program), 0,
			      RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	CHECK_STATUS(radix_process_exec(child, file, block, bare_block(block, program)), EACCES);
	radix_capability_delete(file);
	radix_capability_delete(child);
	// A hundred wait at once: one process's filter is no other's to miss.
	enum { WAITING = 100 };
	uint32_t made[WAITING];
	int fds[WAITING];
	for(int i = 0; i < WAITING; i++) {
		fds[i] = dup(0);
		CHECK(fds[i] >= 0);
		made[i] = RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[i];
	}
	for(int i = 0; i < WAITING; i++)
		close(fds[i]);
	for(int i = 0; i < WAITING; i++) {
		CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, made[i]) == 0);
		CHECK(radix_process_exec_filter(me, made[i], allow, sizeof(allow), 0) == 0);
	}
	// Their processes end as their last capabilities go, and drop them.
	for(int i = 0; i < WAITING; i++)
		radix_capability_delete(made[i]);
}

// The exec of a Linux program takes the waiting filter (ADR 0634). In no
// map it needs no_new_privs, as seccomp(2) asks of a thread without
// CAP_SYS_ADMIN: refused without it, which leaves the filter waiting, and
// run with the flag that gives it. In the map it needs neither, run by a
// process that holds no capability there, as a set-ID program it ran
// could change only ids that the test could set itself.
static void filtered_linux(void) {
	static const uint8_t allow[8] = {0x06, 0, 0, 0, 0x00, 0x00, 0xff, 0x7f};
	static char block[RADIX_PROCESS_EXEC_MAX];
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	make_linux_programs();
	const char *path = TREE_REL "/" LINUX_EXIT;
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, path, strlen(path), 0,
			      RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow), 0) == 0);
	CHECK_STATUS(radix_process_exec(child, file, block, bare_block(block, path)), EACCES);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow),
			      RADIX_EXEC_FILTER_FLAGS_NO_NEW_PRIVS) == 0);
	run_linux(child, file, path, LINUX_EXIT_STATUS);
	radix_capability_delete(child);
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_join(me, child, map_slot) == 0);
	struct radix_credentials credentials = {
			.user = 33,
			.effective_user = 33,
			.saved_user = 33,
			.fs_user = 33,
			.group = 33,
			.effective_group = 33,
			.saved_group = 33,
			.fs_group = 33,
	};
	CHECK(radix_process_set_credentials(me, child, &credentials, sizeof(credentials)) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow), 0) == 0);
	run_linux(child, file, path, LINUX_EXIT_STATUS);
	radix_capability_delete(child);
	radix_capability_delete(file);
}

// Credentials of user and group INSIDE_USER with no capability.
static const struct radix_credentials AS_INSIDE_USER = {
		.user = INSIDE_USER,
		.effective_user = INSIDE_USER,
		.saved_user = INSIDE_USER,
		.fs_user = INSIDE_USER,
		.group = INSIDE_USER,
		.effective_group = INSIDE_USER,
		.saved_group = INSIDE_USER,
		.fs_group = INSIDE_USER,
};

// Opens `name` in the directory in slot `dir` with `rights` in slot `to`.
static uint64_t open_in(uint32_t dir, const char *name, uint32_t rights, uint32_t to) {
	struct radix_directory_open_results opened;
	return radix_directory_open(dir, name, strlen(name), 0, rights, to, 0, &opened);
}

// Checks that `child` may not run `name` of the directory in slot `dir`,
// opened with no right in slot `file`.
static void refused(uint32_t child, uint32_t dir, const char *name, uint32_t file) {
	static char block[RADIX_PROCESS_EXEC_MAX];
	CHECK(open_in(dir, name, 0, file) == 0);
	CHECK_STATUS(radix_process_exec(child, file, block, bare_block(block, name)), EACCES);
	radix_capability_delete(file);
}

// Copies this program into the tree as `name`.
static void copy_program(const char *name) {
	make_file(name, 0755, getuid(), NULL);
	char path[64];
	snprintf(path, sizeof(path), TREE "/%s", name);
	int from = open("/system/tests/posix/users", O_RDONLY), to = open(path, O_WRONLY);
	CHECK(from >= 0 && to >= 0);
	static char buffer[65536];
	ssize_t got;
	while((got = read(from, buffer, sizeof(buffer))) > 0)
		if(write(to, buffer, (size_t)got) != got)
			break;
	CHECK(got == 0);
	close(from);
	close(to);
}

// A process that runs what the test has it run, in slot `child`: its root
// is the test's, without the right to pass over permissions.
static void make_runner(uint32_t child) {
	const uint32_t root = RADIX_STARTUP_SLOT_ROOT;
	CHECK(radix_process_create(RADIX_STARTUP_SLOT_PROCESS, RADIX_OBJECT_KIND_PROCESS, 128,
				  child) == 0);
	CHECK(radix_process_share(child, root, root, rights_of(root) & ~(uint64_t)RADIX_RIGHTS_BYPASS,
				  0) == 0);
}

// A script's interpreter that its user may not read is refused, and runs
// once they may.
static void run_interpreter(void) {
	static char block[RADIX_PROCESS_EXEC_MAX];
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	make_runner(child);
	CHECK(open_in(tree_slot, SCRIPT, RADIX_RIGHTS_READ, file) == 0);
	CHECK_STATUS(radix_process_exec(child, file, block, bare_block(block, TREE_REL "/" SCRIPT)),
			EACCES);
	CHECK(chmod(TREE "/" LINUX_THEIRS, 0755) == 0);
	run_linux(child, file, TREE_REL "/" SCRIPT, (int)(geteuid() & 0xff));
	CHECK(chmod(TREE "/" LINUX_THEIRS, 0711) == 0);
	radix_capability_delete(file);
	radix_capability_delete(child);
}

// The capability to a file in slot `file`, which has no right to it, gives
// nothing of it away and keeps nobody else from it.
static void holds_nothing(uint32_t file) {
	char byte;
	struct radix_file_read_results got;
	CHECK_STATUS(radix_file_read(file, 0, &byte, 1, &got), EACCES);
	struct radix_address_space_map_file_results mapped;
	CHECK_STATUS(radix_address_space_map_file(RADIX_STARTUP_SLOT_SPACE, 0, 4096,
				     RADIX_RIGHTS_READ, 0, file, 0, &mapped),
			EACCES);
	CHECK_STATUS(radix_file_lock(file, RADIX_LOCK_OWNER_DESCRIPTION, RADIX_LOCK_KIND_EXCLUSIVE, 0,
				     0, false),
			EACCES);
	// A copy has the rights asked for that the capability has: none.
	uint32_t copy;
	spare(&copy, 1);
	CHECK(radix_process_share(RADIX_STARTUP_SLOT_PROCESS, file, copy, RADIX_RIGHTS_READ, 0) == 0);
	CHECK_STATUS(radix_file_read(copy, 0, &byte, 1, &got), EACCES);
	radix_capability_delete(copy);
}

// A program that is opened with no right, as its user may not read it, runs
// in a process of the map that it is reached through, as that process's
// user, and its capability gives nothing of it away. It is refused in a
// process of no map, when it is reached through none, when the person the
// map is of may not read it either, and when it is a Dukovo program. Nothing
// but a file or a directory opens so.
static void run_unread(void) {
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	make_runner(child);
	refused(child, tree_slot, LINUX_UNREAD, file);
	refused(child, mapped_slot, LINUX_UNREAD, file);
	CHECK(radix_process_join(me, child, map_slot) == 0);
	CHECK(radix_process_set_credentials(me, child, &AS_INSIDE_USER, sizeof(AS_INSIDE_USER)) == 0);
	refused(child, tree_slot, LINUX_UNREAD, file);
	refused(child, mapped_slot, LINUX_THEIRS, file);
	copy_program("native");
	set_record("native", "33:33:0111:file");
	refused(child, mapped_slot, "native", file);
	// Its maker, root inside, could run this one.
	set_record(LINUX_UNREAD, "0:0:0500:file");
	refused(child, mapped_slot, LINUX_UNREAD, file);
	set_record(LINUX_UNREAD, "33:33:0111:file");
	CHECK_STATUS(open_in(mapped_slot, LINUX_UNREAD, RADIX_RIGHTS_READ, file), EACCES);
	CHECK(open_in(mapped_slot, LINUX_UNREAD, 0, file) == 0);
	holds_nothing(file);
	run_linux(child, file, TREE_REL "/" LINUX_UNREAD, INSIDE_USER_STATUS);
	radix_capability_delete(file);
	radix_capability_delete(child);
	CHECK(mkfifo(TREE "/pipe", 0666) == 0);
	CHECK_STATUS(open_in(tree_slot, "pipe", 0, file), EACCES);
}

// Has a Linux program in the map fork, the child stop itself and the parent
// become this program with "traces", which traces the child and lets it go
// on to `program` of the tree, their root; checks that the trace has the
// child's end if `followed` and not otherwise.
static void run_traced(const char *program, bool followed) {
	// mov eax, 57 (fork); syscall; lea rdi, [tracer]; test eax, eax; jne run;
	// mov eax, 39 (getpid); syscall; mov edi, eax; mov esi, 19 (SIGSTOP);
	// mov eax, 62 (kill); syscall; lea rdi, [program];
	// run: lea rcx, [word]; push 0; mov rdx, rsp; push rcx; push rdi;
	// mov rsi, rsp; mov eax, 59 (execve); syscall; mov edi, 255;
	// mov eax, 231; syscall; tracer; word; then the program's path
	static const uint8_t forks[] =
			"\xb8\x39\x00\x00\x00\x0f\x05\x48\x8d\x3d\x44\x00\x00\x00\x85\xc0\x75\x1c"
			"\xb8\x27\x00\x00\x00\x0f\x05\x89\xc7\xbe\x13\x00\x00\x00"
			"\xb8\x3e\x00\x00\x00\x0f\x05\x48\x8d\x3d\x33\x00\x00\x00"
			"\x48\x8d\x0d\x25\x00\x00\x00\x6a\x00\x48\x89\xe2\x51\x57"
			"\x48\x89\xe6\xb8\x3b\x00\x00\x00\x0f\x05\xbf\xff\x00\x00\x00"
			"\xb8\xe7\x00\x00\x00\x0f\x05"
			"/" TRACER "\0traces";
	uint8_t code[128];
	memcpy(code, forks, sizeof(forks));
	const int length = snprintf((char *)code + sizeof(forks), sizeof(code) - sizeof(forks), "/%s",
			program);
	make_linux_program(LINUX_FORKS, code, sizeof(forks) + (size_t)length + 1);
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_share(child, mapped_slot, RADIX_STARTUP_SLOT_ROOT, rights_of(mapped_slot),
				  0) == 0);
	CHECK(radix_process_join(me, child, map_slot) == 0);
	CHECK(radix_process_set_credentials(me, child, &AS_INSIDE_USER, sizeof(AS_INSIDE_USER)) == 0);
	CHECK(open_in(mapped_slot, LINUX_FORKS, RADIX_RIGHTS_READ, file) == 0);
	run_linux(child, file, LINUX_FORKS, followed ? TRACED_TO_ITS_END : TRACE_ENDED);
	radix_capability_delete(file);
	radix_capability_delete(child);
}

// Whoever traces a process of the map no longer does once that runs a
// program as a user they could not trace.
static void traced_inside(void) {
	copy_program(TRACER);
	set_record(TRACER, "0:0:0755:file");
	run_traced(LINUX_USER, true);
	run_traced(LINUX_AS_ROOT, false);
}

// The program with "traces", whose child has stopped itself: its exit
// status says whether the trace it makes has the child's end.
static int traces(void) {
	uint32_t trace;
	spare(&trace, 1);
	int status = 0;
	const pid_t child = waitpid(-1, &status, WUNTRACED);
	if(child <= 0 || !WIFSTOPPED(status) ||
			radix_process_trace(RADIX_STARTUP_SLOT_PROCESS, (uint64_t)child,
					RADIX_TRACE_FLAGS_CHILDREN, trace) != 0 ||
			kill(child, SIGCONT) != 0 || waitpid(child, &status, 0) != child || !WIFEXITED(status))
		return TRACE_FAILED;
	// The trace ends once no process follows it.
	static uint8_t records[65536];
	size_t length = 0;
	struct radix_file_read_results got;
	do {
		if(radix_file_read(trace, 0, records + length, sizeof(records) - length, &got) != 0)
			return TRACE_FAILED;
		length += got.count;
	} while(got.count != 0);
	bool ran = false, ended = false;
	struct radix_trace_record record;
	for(size_t at = 0; at + sizeof(record) <= length; at += record.size) {
		memcpy(&record, records + at, sizeof(record));
		ran |= record.event == RADIX_TRACE_EVENT_EXEC;
		ended |= record.event == RADIX_TRACE_EVENT_EXIT;
	}
	if(ran != ended)
		return TRACE_FAILED;
	return ended ? TRACED_TO_ITS_END : TRACE_ENDED;
}

// Runs this program with "inside" in the map as INSIDE_USER.
static void inside_the_map(void) {
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	const char *program = "system/tests/posix/users";
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, program, strlen(program), 0,
			      RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_join(me, child, map_slot) == 0);
	CHECK(radix_process_set_credentials(me, child, &AS_INSIDE_USER, sizeof(AS_INSIDE_USER)) == 0);
	const uint32_t shares[][2] = {
			{RADIX_STARTUP_SLOT_ROOT, RADIX_STARTUP_SLOT_ROOT},
			{RADIX_STARTUP_SLOT_LOG, RADIX_STARTUP_SLOT_LOG},
			{RADIX_STARTUP_SLOT_FD_BASE, RADIX_STARTUP_SLOT_FD_BASE},
			{RADIX_STARTUP_SLOT_FD_BASE + 1, RADIX_STARTUP_SLOT_FD_BASE + 1},
			{RADIX_STARTUP_SLOT_FD_BASE + 2, RADIX_STARTUP_SLOT_FD_BASE + 2},
			{map_slot, RADIX_STARTUP_SLOT_FD_BASE + 3},
			{mapped_slot, RADIX_STARTUP_SLOT_FD_BASE + 4},
	};
	for(size_t i = 0; i < sizeof(shares) / sizeof(shares[0]); i++)
		CHECK(radix_process_share(child, shares[i][0], shares[i][1], rights_of(shares[i][0]),
					  0) == 0);
	struct radix_process_info_results info;
	CHECK(radix_process_info(child, &info) == 0);
	char *argv[] = {"users", "inside", NULL};
	static char block[RADIX_PROCESS_EXEC_MAX];
	CHECK(radix_process_exec(child, file, block, exec_block(block, program, argv)) == 0);
	int status = 0;
	CHECK(waitpid((pid_t)info.number, &status, 0) == (pid_t)info.number);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	radix_capability_delete(file);
	radix_capability_delete(child);
}

// The program with "network", in a network space a Linux program made: its
// exit status says where the control right is.
static int network(void) {
	uint32_t slot;
	spare(&slot, 1);
	if(!(rights_of(RADIX_STARTUP_SLOT_NETWORK) & RADIX_RIGHTS_READ) ||
			radix_process_namespace_of(RADIX_STARTUP_SLOT_PROCESS, (uint64_t)getpid(),
					RADIX_NAMESPACE_KIND_NETWORK, slot) != 0)
		return NETWORK_FAILED;
	int status = 0;
	if(rights_of(RADIX_STARTUP_SLOT_NETWORK) & RADIX_RIGHTS_CONTROL)
		status |= SLOT_CONTROLS;
	if(rights_of(slot) & RADIX_RIGHTS_CONTROL)
		status |= GIVEN_CONTROLS;
	return status;
}

// The map's root, with CAP_SYS_ADMIN, makes a network space of its own; it
// may change it, natively too, only with CAP_NET_ADMIN, as Linux asks.
static void network_admin(void) {
	enum { CAP_NET_ADMIN = 12, CAP_LAST_CAP = 40 };
	const uint64_t all = (UINT64_C(1) << (CAP_LAST_CAP + 1)) - 1;
	const uint64_t without = all & ~(UINT64_C(1) << CAP_NET_ADMIN);
	const struct {
		uint64_t capabilities;
		int status;
	} runs[] = {{all, SLOT_CONTROLS | GIVEN_CONTROLS}, {without, 0}};
	const uint32_t shared[] = {RADIX_STARTUP_SLOT_ROOT, RADIX_STARTUP_SLOT_LOG,
			RADIX_STARTUP_SLOT_FD_BASE, RADIX_STARTUP_SLOT_FD_BASE + 1,
			RADIX_STARTUP_SLOT_FD_BASE + 2};
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	const char *path = TREE_REL "/" LINUX_NETWORK;
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, path, strlen(path), 0,
			      RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	for(size_t i = 0; i < sizeof(runs) / sizeof(runs[0]); i++) {
		const struct radix_credentials root = {
				.permitted = runs[i].capabilities,
				.effective = runs[i].capabilities,
				.bounding = runs[i].capabilities,
		};
		CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
		CHECK(radix_process_join(me, child, map_slot) == 0);
		CHECK(radix_process_set_credentials(me, child, &root, sizeof(root)) == 0);
		for(size_t j = 0; j < sizeof(shared) / sizeof(shared[0]); j++)
			CHECK(radix_process_share(child, shared[j], shared[j], rights_of(shared[j]), 0) ==
					0);
		run_linux(child, file, path, runs[i].status);
		radix_capability_delete(child);
	}
	radix_capability_delete(file);
}

// A process that a program in a map makes is in the map as its maker is:
// not outside it, not its root, and it takes no credentials that its maker
// could not.
static void made_inside(void) {
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	uint32_t s[3];
	spare(s, 3);
	uint32_t child = s[0], file = s[1], own = s[2];
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK_STATUS(radix_process_join(me, child, map_slot), EPERM);
	CHECK(make_map(RANGES, 2, RANGES, 2, own) == 0);
	CHECK_STATUS(radix_process_join(me, child, own), EPERM);
	struct radix_credentials wanted = {0};
	CHECK_STATUS(radix_process_set_credentials(me, child, &wanted, sizeof(wanted)), EPERM);
	wanted = AS_INSIDE_USER;
	wanted.permitted = wanted.effective = 1;
	CHECK_STATUS(radix_process_set_credentials(me, child, &wanted, sizeof(wanted)), EPERM);
	CHECK(radix_process_set_credentials(me, child, &AS_INSIDE_USER, sizeof(AS_INSIDE_USER)) == 0);
	const char *path = TREE_REL "/" LINUX_USER;
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, path, strlen(path), 0,
			      RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	run_linux(child, file, path, INSIDE_USER_STATUS);
	radix_capability_delete(own);
	radix_capability_delete(file);
	radix_capability_delete(child);
}

// A Dukovo program in a map, which holds the process it makes and could read
// its memory, has it run nothing that its user may not read.
static void unread_inside(void) {
	uint32_t s[2];
	spare(s, 2);
	uint32_t child = s[0], file = s[1];
	CHECK(radix_process_create(RADIX_STARTUP_SLOT_PROCESS, RADIX_OBJECT_KIND_PROCESS, 128,
				  child) == 0);
	CHECK_STATUS(open_in(mapped_slot, LINUX_UNREAD, RADIX_RIGHTS_READ, file), EACCES);
	refused(child, mapped_slot, LINUX_UNREAD, file);
	radix_capability_delete(child);
}

// A program in a map is given no namespace it could not join: its own
// user's map and one of the other kinds.
static void namespaces_inside(void) {
	uint32_t slot;
	spare(&slot, 1);
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	CHECK_STATUS(radix_process_namespace_of(me, (uint64_t)getpid(), RADIX_NAMESPACE_KIND_USERS,
				     slot),
			EPERM);
	CHECK_STATUS(radix_process_namespace_of(me, (uint64_t)getppid(), RADIX_NAMESPACE_KIND_IPC,
				     slot),
			EPERM);
}

// What the program does in the map.
static int inside(void) {
	check_start("users (inside)");
	map_slot = RADIX_STARTUP_SLOT_FD_BASE + 3;
	mapped_slot = RADIX_STARTUP_SLOT_FD_BASE + 4;
	RUN(made_inside);
	RUN(unread_inside);
	RUN(namespaces_inside);
	return check_end();
}

int main(int argc, char **argv) {
	if(argc > 1 && strcmp(argv[1], "inside") == 0)
		return inside();
	if(argc > 1 && strcmp(argv[1], "network") == 0)
		return network();
	if(argc > 1 && strcmp(argv[1], "traces") == 0)
		return traces();
	check_start("users");
	uint32_t slots[3];
	spare(slots, 3);
	map_slot = slots[0];
	tree_slot = slots[1];
	mapped_slot = slots[2];
	mkdir(TREE, 0755);
	make_file("plain", 0644, getuid(), NULL);
	make_file("recorded", 0600, getuid(), "33:44:0640:file");
	make_file("theirs", 0644, THEIR_USER, NULL);
	make_file("device", 0600, getuid(), "0:0:0666:char-1-3");
	make_file("garbled", 0644, getuid(), "not a record");
	RUN(maps);
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, TREE_REL, strlen(TREE_REL),
			      RADIX_OPEN_FLAGS_DIRECTORY, RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE,
			      tree_slot, 0, &opened) == 0);
	CHECK(radix_directory_map_owners(tree_slot, map_slot, mapped_slot) == 0);
	RUN(shown);
	RUN(outside);
	RUN(changed);
	RUN(hidden);
	RUN(devices);
	RUN(memory);
	RUN(joined);
	RUN(exec_filters);
	RUN(filtered_linux);
	RUN(run_unread);
	RUN(run_interpreter);
	RUN(traced_inside);
	RUN(inside_the_map);
	RUN(network_admin);
	radix_capability_delete(mapped_slot);
	radix_capability_delete(tree_slot);
	radix_capability_delete(map_slot);
	const char *names[] = {"plain", "recorded", "theirs", "device", "garbled", "made",
			"pipe", "native", SCRIPT, LINUX_EXIT, LINUX_USER, LINUX_NETWORK, LINUX_UNREAD, LINUX_THEIRS,
			LINUX_AS_ROOT, LINUX_FORKS, TRACER};
	for(size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
		char path[64];
		snprintf(path, sizeof(path), TREE "/%s", names[i]);
		unlink(path);
	}
	rmdir(TREE "/inner");
	rmdir(TREE);
	return check_end();
}
