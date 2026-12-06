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
// without it (ADR 0634). The map's own refusals and `info` come first.

#include <elf.h>
#include <radix/radix.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/stat.h>
#include <sys/xattr.h>

#include "check.h"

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

// The errno a status of the kernel's or of a file maps to.
static int status_errno(uint64_t status) {
	if(RADIX_STATUS_DOMAIN(status) == RADIX_FILE_ERROR_DOMAIN)
		return radix_file_errno(status);
	return radix_kernel_errno(status);
}

// Checks that `call`, a Radix call, failed with `error`, an errno.
#define CHECK_STATUS(call, error) \
	do { \
		uint64_t check_status_ = (call); \
		if(check_status_ == 0 || status_errno(check_status_) != (error)) \
			check_failed(__FILE__, __LINE__, #call " fails with " #error, \
					check_status_ ? status_errno(check_status_) : 0); \
	} while(0)

// The slots the test holds: the map, the tree, and the tree through the
// map.
static uint32_t map_slot, tree_slot, mapped_slot;

// Puts `count` empty slots in `slots`: those of descriptors that are free
// now, which nothing else takes while the test holds them.
static void spare(uint32_t *slots, int count) {
	int fds[4];
	for(int i = 0; i < count; i++) {
		fds[i] = dup(0);
		CHECK(fds[i] >= 0);
		slots[i] = RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[i];
	}
	for(int i = 0; i < count; i++)
		close(fds[i]);
}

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
	CHECK(radix_directory_memory_filesystem(tree_slot, memory) == 0);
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

// How many processes may have an exec filter waiting at once.
#define EXEC_FILTERS_MAX 64

// A static Linux program that exits at once with LINUX_EXIT_STATUS: an
// ELF header and one segment, the whole file, that ends in its code.
#define LINUX_EXIT "linux-exit"
#define LINUX_EXIT_STATUS 7

// Writes the program LINUX_EXIT in the tree. With no note of Dukovo's and
// no interpreter, the kernel runs it as a Linux program.
static void make_linux_exit(void) {
	// mov edi, LINUX_EXIT_STATUS; mov eax, 231 (exit_group); syscall
	static const uint8_t code[] = {0xbf, LINUX_EXIT_STATUS, 0, 0, 0, 0xb8, 231, 0, 0, 0,
			0x0f, 0x05};
	const uint64_t base = 0x400000;
	struct linux_exit {
		Elf64_Ehdr header;
		Elf64_Phdr segment;
		uint8_t code[sizeof(code)];
	} image = {0};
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
	memcpy(image.code, code, sizeof(code));
	int fd = open(TREE "/" LINUX_EXIT, O_CREAT | O_WRONLY | O_TRUNC, 0755);
	CHECK(fd >= 0);
	CHECK(write(fd, &image, sizeof(image)) == (ssize_t)sizeof(image));
	close(fd);
}

// Execs LINUX_EXIT, open in `file`, in `child`, a process the test made
// with an exec filter that allows every call waiting, and checks that it
// ran under it to its end.
static void run_linux_exit(uint32_t child, uint32_t file) {
	static char block[RADIX_PROCESS_EXEC_MAX];
	const char *path = TREE_REL "/" LINUX_EXIT;
	struct radix_process_info_results info;
	CHECK(radix_process_info(child, &info) == 0);
	CHECK(radix_process_exec(child, file, block, bare_block(block, path)) == 0);
	int status = 0;
	CHECK(waitpid((pid_t)info.number, &status, 0) == (pid_t)info.number);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == LINUX_EXIT_STATUS);
}

// The exec filter (ADR 0634): refused for the test's own process, which
// has run; set for a process the test made, in no map, as the process's
// exec is what checks it, and set again with each flag; refused for a
// program radix-bpf refuses, an empty one or one that is not whole
// instructions, and for a flag it does not know. While it waits, the
// process's exec of a Dukovo program is EACCES, as the filter speaks
// Linux's numbers. At most EXEC_FILTERS_MAX processes have one waiting
// (EAGAIN past that), and a process's end drops its own.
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
	// Fill the table, with nothing else's in it but by chance.
	uint32_t made[EXEC_FILTERS_MAX + 1];
	int fds[EXEC_FILTERS_MAX + 1];
	for(int i = 0; i <= EXEC_FILTERS_MAX; i++) {
		fds[i] = dup(0);
		CHECK(fds[i] >= 0);
		made[i] = RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[i];
	}
	for(int i = 0; i <= EXEC_FILTERS_MAX; i++)
		close(fds[i]);
	int count = 0;
	uint64_t refused = 0;
	while(count <= EXEC_FILTERS_MAX && refused == 0) {
		CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, made[count]) == 0);
		refused = radix_process_exec_filter(me, made[count], allow, sizeof(allow), 0);
		count++;
	}
	CHECK(refused != 0 && status_errno(refused) == EAGAIN);
	// Their processes end as their last capabilities go, and drop them.
	for(int i = 0; i < count; i++)
		radix_capability_delete(made[i]);
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow), 0) == 0);
	radix_capability_delete(child);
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
	make_linux_exit();
	const char *path = TREE_REL "/" LINUX_EXIT;
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(RADIX_STARTUP_SLOT_ROOT, path, strlen(path), 0,
			      RADIX_RIGHTS_READ, file, 0, &opened) == 0);
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, child) == 0);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow), 0) == 0);
	CHECK_STATUS(radix_process_exec(child, file, block, bare_block(block, path)), EACCES);
	CHECK(radix_process_exec_filter(me, child, allow, sizeof(allow),
			      RADIX_EXEC_FILTER_FLAGS_NO_NEW_PRIVS) == 0);
	run_linux_exit(child, file);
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
	run_linux_exit(child, file);
	radix_capability_delete(child);
	radix_capability_delete(file);
}

int main(void) {
	check_start("users");
	uint32_t slots[3];
	spare(slots, 3);
	map_slot = slots[0];
	tree_slot = slots[1];
	mapped_slot = slots[2];
	mkdir(TREE, 0755);
	make_file("plain", 0644, getuid(), NULL);
	make_file("recorded", 0600, getuid(), "33:44:0640:file");
	make_file("theirs", 0644, 1234, NULL);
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
	radix_capability_delete(mapped_slot);
	radix_capability_delete(tree_slot);
	radix_capability_delete(map_slot);
	const char *names[] = {"plain", "recorded", "theirs", "device", "garbled", "made",
			LINUX_EXIT};
	for(size_t i = 0; i < sizeof(names) / sizeof(names[0]); i++) {
		char path[64];
		snprintf(path, sizeof(path), TREE "/%s", names[i]);
		unlink(path);
	}
	rmdir(TREE "/inner");
	rmdir(TREE);
	return check_end();
}
