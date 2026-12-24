// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The principals boot test (ADR 0214): names on processes and
// capabilities, and the second gate. Spark starts it as root with the
// names capability as descriptor 3 (`--names`). It makes a tree in /tmp
// for two users, alice and bob, then starts itself as bob, who waits, and
// as alice, each with a root that acts for them and has no bypass right,
// as authd will start a user's shell (13b.5). Alice checks that the
// owners, groups and modes of what she meets narrow what her root
// reaches, as on Linux: she cannot read bob's 0700 home, give her files
// away, remove bob's files from a sticky directory, run a file without an
// execute bit, signal, trace or read more than the status of bob's
// processes, or open the terminal of another by its name. Then root, whose
// root has the bypass right, checks that it reaches everything, and that a
// capability stamped for bob acts for bob.
// Last, root ends carol (ADR 0220), as authd ends a disabled account:
// her processes end, and a capability stamped for her before fails the
// gate, while one stamped after works.

#include <dirent.h>
#include <fcntl.h>
#include <grp.h>
#include <radix/radix.h>
#include <stdint.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>

#include "check.h"
#include "names.h"

#define TREE "/tmp/principals"
// Where root listens, and alice connects.
#define SOCKET TREE "/socket"
// This program, beneath the root.
#define PROGRAM "system/tests/posix/principals"
#define ALICE 1000
#define BOB 1001
#define CAROL 1002
// Where carol says she is ready.
#define CAROL_READY TREE "/carol/ready"
// A group alice is in besides her own.
#define STAFF 100
// How many descriptors alice sends root: her home opened twice, and a view.
#define HANDED 3

// Makes the file `path`, holding `text`, with `mode` and the owner and
// group given.
static void make(const char *path, mode_t mode, uid_t owner, gid_t group, const char *text) {
	int fd = open(path, O_CREAT | O_EXCL | O_WRONLY, mode);
	CHECK(fd >= 0);
	CHECK(write(fd, text, strlen(text)) == (ssize_t)strlen(text));
	CHECK(fchown(fd, owner, group) == 0);
	CHECK(fchmod(fd, mode) == 0);
	close(fd);
}

// Makes the directory `path` with `mode` and the owner and group given.
static void make_dir(const char *path, mode_t mode, uid_t owner, gid_t group) {
	CHECK(mkdir(path, 0700) == 0);
	CHECK(chown(path, owner, group) == 0);
	CHECK(chmod(path, mode) == 0);
}

// Whether `path` has the owner, group and permission bits given.
static int has(const char *path, uid_t owner, gid_t group, mode_t mode) {
	struct stat st;
	if(stat(path, &st) != 0)
		return 0;
	if(st.st_uid != owner || st.st_gid != group || (st.st_mode & 07777) != mode) {
		printf("principals: %s is %u:%u %04o\n", path, (unsigned)st.st_uid, (unsigned)st.st_gid,
				(unsigned)(st.st_mode & 07777));
		return 0;
	}
	return 1;
}

// Reads the file at `path` into `text`; returns its length, or -1 with
// errno.
static ssize_t read_text(const char *path, char *text, size_t room) {
	int fd = open(path, O_RDONLY);
	if(fd < 0)
		return -1;
	ssize_t got = read(fd, text, room - 1);
	int error = errno;
	close(fd);
	if(got >= 0)
		text[got] = '\0';
	errno = error;
	return got;
}

// Makes a pseudo-terminal, whose master stays open, gives it to `owner` as
// sshd's are given to who signs in, and links its node as `name`.
static void terminal(const char *name, uid_t owner) {
	int master = posix_openpt(O_RDWR | O_NOCTTY | O_CLOEXEC);
	CHECK(master >= 0);
	const char *path = ptsname(master);
	CHECK(path && has(path, 0, 0, 0600));
	CHECK(chown(path, owner, owner) == 0 && has(path, owner, owner, 0600));
	char link[64];
	snprintf(link, sizeof(link), TREE "/%s", name);
	CHECK(symlink(path, link) == 0);
}

// The tree the users meet:
//   alice/          0700 alice    her home
//     foreign       0644 alice:bob's group
//   bob/            0700 bob      his home
//     secret        0600 bob
//   shared/        02775 root:staff
//   sticky/        01777 root
//     bobs          0644 bob
//     open          0666 bob
//   noexec          0644 root     a script without an execute bit
//   root's, given            links to a pseudo-terminal root keeps and
//                            to one it gave alice
static void setup(void) {
	umask(0);
	make_dir(TREE, 0755, 0, 0);
	make_dir(TREE "/alice", 0700, ALICE, ALICE);
	make(TREE "/alice/foreign", 0644, ALICE, BOB, "");
	make_dir(TREE "/bob", 0700, BOB, BOB);
	make(TREE "/bob/secret", 0600, BOB, BOB, "bob's\n");
	make_dir(TREE "/shared", 02775, 0, STAFF);
	make_dir(TREE "/sticky", 01777, 0, 0);
	make(TREE "/sticky/bobs", 0644, BOB, BOB, "bob's\n");
	make(TREE "/sticky/open", 0666, BOB, BOB, "anyone's\n");
	make(TREE "/noexec", 0644, 0, 0, "#!/bin/sh\nexit 0\n");
	CHECK(has(TREE "/shared", 0, STAFF, 02775));
	CHECK(has(TREE "/bob/secret", BOB, BOB, 0600));
	terminal("root's", 0);
	terminal("given", ALICE);
}

// The address of SOCKET.
static socklen_t socket_address(struct sockaddr_un *address) {
	memset(address, 0, sizeof(*address));
	address->sun_family = AF_UNIX;
	strcpy(address->sun_path, SOCKET);
	return (socklen_t)sizeof(*address);
}

// Sends the descriptors `fds` with a byte through the socket `s`.
static void send_handed(int s, const int fds[HANDED]) {
	char byte = 'a', control[CMSG_SPACE(HANDED * sizeof(int))];
	memset(control, 0, sizeof(control));
	struct iovec part = {&byte, 1};
	struct msghdr message = {.msg_iov = &part,
			.msg_iovlen = 1,
			.msg_control = control,
			.msg_controllen = sizeof(control)};
	struct cmsghdr *header = CMSG_FIRSTHDR(&message);
	header->cmsg_level = SOL_SOCKET;
	header->cmsg_type = SCM_RIGHTS;
	header->cmsg_len = CMSG_LEN(HANDED * sizeof(int));
	memcpy(CMSG_DATA(header), fds, HANDED * sizeof(int));
	CHECK(sendmsg(s, &message, 0) == 1);
}

// Takes what `send_handed` sent through `s` in `fds`; whether all came.
static int receive_handed(int s, int fds[HANDED]) {
	char byte, control[CMSG_SPACE(HANDED * sizeof(int))];
	struct iovec part = {&byte, 1};
	struct msghdr message = {.msg_iov = &part,
			.msg_iovlen = 1,
			.msg_control = control,
			.msg_controllen = sizeof(control)};
	if(recvmsg(s, &message, 0) != 1)
		return 0;
	struct cmsghdr *header = CMSG_FIRSTHDR(&message);
	if(!header || header->cmsg_type != SCM_RIGHTS ||
			header->cmsg_len != CMSG_LEN(HANDED * sizeof(int)))
		return 0;
	memcpy(fds, CMSG_DATA(header), HANDED * sizeof(int));
	return 1;
}

// Opens `path` beneath the directory in `dir` with `flags` and `rights`,
// and lets go of it.
static uint64_t opens_in(uint32_t dir, const char *path, uint32_t flags, uint64_t rights) {
	uint32_t slot;
	spare(&slot, 1);
	struct radix_directory_open_results opened;
	uint64_t status =
			radix_directory_open(dir, path, strlen(path), flags, rights, slot, 0600, &opened);
	if(status == 0)
		radix_capability_delete(slot);
	return status;
}

// Checks that `view`, made from what was received, reads `home/foreign` and
// has no right to change it, or to make a file beside it.
static void only_reads(uint32_t view) {
	const uint64_t rw = RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE;
	CHECK(!(rights_of(view) & RADIX_RIGHTS_WRITE));
	CHECK(opens_in(view, "home/foreign", 0, RADIX_RIGHTS_READ) == 0);
	CHECK_STATUS(opens_in(view, "home/foreign", 0, rw), EACCES);
	CHECK_STATUS(opens_in(view, "home/planted", RADIX_OPEN_FLAGS_CREATE, rw), EACCES);
}

// What the native calls make from a received directory, whose rights still
// have the write right, or from it opened again, without: a view of it, the
// directory through a user map of the receiver's own, and a filesystem or a
// folder of terminals made in its name.
static void made_from_received(uint32_t received) {
	static const uint32_t OWN[] = {0, 0, 1};
	uint32_t s[5];
	spare(s, 5);
	uint32_t view = s[0], map = s[1], mapped = s[2], again = s[3], none = s[4];
	CHECK(rights_of(received) & RADIX_RIGHTS_WRITE);
	CHECK(radix_process_make_user_map(RADIX_STARTUP_SLOT_PROCESS, OWN, sizeof(OWN), OWN,
				  sizeof(OWN), map) == 0);
	CHECK(radix_directory_map_owners(received, map, mapped) == 0);
	CHECK(rights_of(mapped) & RADIX_RIGHTS_READ);
	CHECK(!(rights_of(mapped) & RADIX_RIGHTS_WRITE));
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(received, ".", 1, RADIX_OPEN_FLAGS_DIRECTORY, RADIX_RIGHTS_READ,
				  again, 0, &opened) == 0);
	const uint32_t from[] = {received, again};
	for(int i = 0; i < 2; i++) {
		CHECK(radix_directory_make_view(from[i], view) == 0);
		CHECK(radix_directory_attach(view, "home", 4, received, false) == 0);
		only_reads(view);
		radix_capability_delete(view);
		CHECK_STATUS(radix_directory_memory_filesystem(from[i], none, 0, 0), EACCES);
		CHECK_STATUS(radix_directory_pts_instance(from[i], none), EACCES);
	}
	radix_capability_delete(again);
	radix_capability_delete(mapped);
	radix_capability_delete(map);
}

// A received directory attached to a view that acts for alice and has the
// write right, as root makes one with the names capability: read-only there,
// however it is attached.
static void attached_received(uint32_t received) {
	static const char *const AT[] = {"plain/foreign", "names/foreign", "under/foreign",
			"over/foreign"};
	static const uint32_t staff[] = {STAFF};
	uint32_t s[3];
	spare(s, 3);
	uint32_t stamped = s[0], hers = s[1], view = s[2];
	CHECK(radix_names_stamp(NAMES, RADIX_STARTUP_SLOT_ROOT, stamped, ALICE, ALICE, staff,
				  sizeof(staff)) == 0);
	CHECK(radix_capability_derive(stamped, hers,
				  rights_of(stamped) & ~(uint64_t)RADIX_RIGHTS_BYPASS, 0) == 0);
	CHECK(radix_directory_make_view(hers, view) == 0);
	CHECK(rights_of(view) & RADIX_RIGHTS_WRITE);
	CHECK(radix_directory_attach(view, "plain", 5, received, false) == 0);
	CHECK(radix_directory_attach_names(view, "names", 5, received, "foreign", 8, false) == 0);
	CHECK(radix_directory_attach_under(view, "under", 5, received, false) == 0);
	CHECK(radix_directory_attach_over(view, "over", 4, received, 0) == 0);
	for(size_t i = 0; i < sizeof(AT) / sizeof(AT[0]); i++) {
		CHECK(opens_in(view, AT[i], 0, RADIX_RIGHTS_READ) == 0);
		CHECK_STATUS(opens_in(view, AT[i], 0, RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE), EROFS);
	}
	radix_capability_delete(view);
	radix_capability_delete(hers);
	radix_capability_delete(stamped);
}

// A directory opened to read, or only to name it, and sent to a process of
// another person: that one reads beneath it, and changes nothing there with
// the right its sender has to make files beneath it, nor with what it makes
// from the directory. The third is a view, with the home in it as `home`.
static void received_directories(const int fds[HANDED]) {
	for(int i = 0; i < 2; i++) {
		int foreign = openat(fds[i], "foreign", O_RDONLY);
		CHECK(foreign >= 0);
		close(foreign);
		CHECK_ERROR(openat(fds[i], "planted", O_CREAT | O_WRONLY, 0600), EACCES);
		CHECK_ERROR(openat(fds[i], "foreign", O_WRONLY), EACCES);
		CHECK_ERROR(mkdirat(fds[i], "planted", 0700), EACCES);
		CHECK_ERROR(unlinkat(fds[i], "foreign", 0), EACCES);
		CHECK_ERROR(renameat(fds[i], "foreign", fds[i], "moved"), EACCES);
		CHECK_ERROR(fchmodat(fds[i], "foreign", 0666, 0), EACCES);
		// Nor through a directory opened again beneath it.
		int again = openat(fds[i], ".", O_RDONLY | O_DIRECTORY);
		CHECK(again >= 0);
		CHECK_ERROR(mkdirat(again, "planted", 0700), EACCES);
		close(again);
		made_from_received(RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[i]);
		attached_received(RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[i]);
		close(fds[i]);
	}
	uint32_t view = RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fds[2], copy;
	spare(&copy, 1);
	CHECK(rights_of(view) & RADIX_RIGHTS_WRITE);
	CHECK(radix_directory_copy_view(view, copy) == 0);
	only_reads(copy);
	radix_capability_delete(copy);
	close(fds[2]);
	CHECK(has(TREE "/alice/foreign", ALICE, BOB, 0755));
}

// SO_PEERCRED gives the user each end acted for (ADR 0218): alice, who
// connects, sees root, who listened, and root sees her. She sends root her
// home, which she makes files beneath through the same descriptors, and a
// view of it, opened as the C library opens every directory.
static void alice_peer(void) {
	int s = socket(AF_UNIX, SOCK_STREAM, 0);
	CHECK(s >= 0);
	struct sockaddr_un address;
	socklen_t len = socket_address(&address);
	CHECK(connect(s, (struct sockaddr *)&address, len) == 0);
	struct ucred cred;
	socklen_t size = sizeof(cred);
	CHECK(getsockopt(s, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0);
	CHECK(cred.uid == 0 && cred.gid == 0 && cred.pid == getppid());
	int home[HANDED] = {open(TREE "/alice", O_RDONLY | O_DIRECTORY),
			open(TREE "/alice", O_PATH)};
	for(int i = 0; i < 2; i++) {
		CHECK(home[i] >= 0);
		CHECK(mkdirat(home[i], "hers", 0700) == 0);
		CHECK(unlinkat(home[i], "hers", AT_REMOVEDIR) == 0);
	}
	uint32_t slots[2];
	spare(slots, 2);
	uint32_t view = slots[0], opened = slots[1];
	CHECK(radix_directory_make_view(RADIX_STARTUP_SLOT_ROOT, view) == 0);
	CHECK(radix_directory_attach(view, "home", 4,
				  RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)home[0], false) == 0);
	struct radix_directory_open_results results;
	CHECK(radix_directory_open(view, ".", 1,
				  RADIX_OPEN_FLAGS_DIRECTORY | RADIX_OPEN_FLAGS_WRITES_BY_USER,
				  RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE, opened, 0, &results) == 0);
	radix_capability_delete(view);
	home[2] = (int)(opened - RADIX_STARTUP_SLOT_FD_BASE);
	send_handed(s, home);
	for(int i = 0; i < HANDED; i++)
		close(home[i]);
	close(s);
}

// Alice's name: getuid and its kin, and that it cannot change.
static void alice_ids(void) {
	CHECK(getuid() == ALICE && geteuid() == ALICE);
	CHECK(getgid() == ALICE && getegid() == ALICE);
	gid_t groups[4];
	CHECK(getgroups(0, NULL) == 1);
	CHECK(getgroups(4, groups) == 1 && groups[0] == STAFF);
	CHECK(setuid(ALICE) == 0 && setgid(ALICE) == 0 && seteuid(ALICE) == 0);
	CHECK(setgroups(1, groups) == 0);
	CHECK_ERROR(setuid(0), EPERM);
	CHECK_ERROR(setgid(0), EPERM);
	CHECK_ERROR(seteuid(BOB), EPERM);
	CHECK_ERROR(setgroups(0, NULL), EPERM);
	// Her root acts for her, and has no bypass right; the names
	// capability stayed with root.
	CHECK(!(rights_of(RADIX_STARTUP_SLOT_ROOT) & RADIX_RIGHTS_BYPASS));
	CHECK_ERROR(fcntl(3, F_GETFD), EBADF);
}

// What bob keeps to himself.
static void alice_privacy(void) {
	CHECK_ERROR(open(TREE "/bob/secret", O_RDONLY), EACCES);
	struct stat st;
	CHECK_ERROR(stat(TREE "/bob/secret", &st), EACCES);
	CHECK_ERROR(access(TREE "/bob/secret", F_OK), EACCES);
	// Listing his home, or going in, fails as on Linux.
	errno = 0;
	CHECK(opendir(TREE "/bob") == NULL && errno == EACCES);
	CHECK_ERROR(chdir(TREE "/bob"), EACCES);
	// Naming it only, it may be opened, as statvfs does, but what is in
	// it stays out of reach through that descriptor too.
	int named = open(TREE "/bob", O_PATH | O_DIRECTORY);
	CHECK(named >= 0);
	CHECK_ERROR(openat(named, "notes", O_CREAT | O_RDONLY, 0644), EACCES);
	CHECK_ERROR(mkdirat(named, "notes", 0755), EACCES);
	close(named);
	CHECK_ERROR(open(TREE "/mine", O_CREAT | O_WRONLY, 0644), EACCES);
	CHECK_ERROR(mkdir(TREE "/bob/mine", 0755), EACCES);
	// His notes are 0644, but in his 0700 home: no call that names them
	// reaches them, or says whether they are there, as on Linux.
	CHECK_ERROR(open(TREE "/bob/notes", O_RDONLY), EACCES);
	CHECK_ERROR(open(TREE "/bob/notes", O_CREAT | O_RDONLY, 0644), EACCES);
	CHECK_ERROR(mkdir(TREE "/bob/notes", 0755), EACCES);
	CHECK_ERROR(symlink("anywhere", TREE "/bob/notes"), EACCES);
	CHECK_ERROR(mkfifo(TREE "/bob/notes", 0644), EACCES);
	CHECK_ERROR(link(TREE "/alice/foreign", TREE "/bob/notes"), EACCES);
	CHECK_ERROR(rename(TREE "/alice/foreign", TREE "/bob/notes"), EACCES);
	CHECK_ERROR(unlink(TREE "/bob/missing"), EACCES);
	CHECK_ERROR(rename(TREE "/bob/missing", TREE "/alice/missing"), EACCES);
	// Root's tree is hers to read.
	CHECK(stat(TREE "/noexec", &st) == 0 && st.st_uid == 0);
}

// What she may change about her files, and not about bob's.
static void alice_ownership(void) {
	umask(0);
	int fd = open(TREE "/alice/own", O_CREAT | O_EXCL | O_WRONLY, 0640);
	CHECK(fd >= 0);
	close(fd);
	CHECK(has(TREE "/alice/own", ALICE, ALICE, 0640));
	CHECK_ERROR(chown(TREE "/alice/own", BOB, -1), EPERM);
	CHECK_ERROR(chown(TREE "/alice/own", -1, BOB), EPERM);
	CHECK(chown(TREE "/alice/own", ALICE, STAFF) == 0);
	CHECK(chown(TREE "/alice/own", -1, -1) == 0);
	CHECK(chmod(TREE "/alice/own", 0600) == 0);
	CHECK(has(TREE "/alice/own", ALICE, STAFF, 0600));
	// Not a group of hers: the set-group-ID bit goes, as on Linux.
	CHECK(chmod(TREE "/alice/foreign", 02755) == 0);
	CHECK(has(TREE "/alice/foreign", ALICE, BOB, 0755));
	CHECK_ERROR(chmod(TREE "/sticky/bobs", 0666), EPERM);
	CHECK_ERROR(chown(TREE "/sticky/bobs", ALICE, -1), EPERM);
	// A chown that changes nothing changes nothing for anyone, as on Linux.
	CHECK(chown(TREE "/sticky/bobs", -1, -1) == 0);
}

// A sticky directory, and hard links to others' files.
static void alice_sticky(void) {
	CHECK_ERROR(unlink(TREE "/sticky/bobs"), EPERM);
	CHECK_ERROR(unlink(TREE "/sticky/open"), EPERM);
	CHECK_ERROR(rename(TREE "/sticky/open", TREE "/sticky/mine"), EPERM);
	CHECK_ERROR(rename(TREE "/sticky/open", TREE "/alice/open"), EPERM);
	int fd = open(TREE "/sticky/alices", O_CREAT | O_EXCL | O_WRONLY, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK(rename(TREE "/sticky/alices", TREE "/sticky/hers") == 0);
	CHECK(unlink(TREE "/sticky/hers") == 0);
	// fs.protected_hardlinks: a link to a file she may not write fails.
	CHECK_ERROR(link(TREE "/sticky/bobs", TREE "/alice/link"), EPERM);
	CHECK(link(TREE "/sticky/open", TREE "/alice/link") == 0);
	CHECK(unlink(TREE "/alice/link") == 0);
}

// utimensat: now with write permission, given times only as the owner.
static void alice_times(void) {
	CHECK(utimensat(AT_FDCWD, TREE "/sticky/open", NULL, 0) == 0);
	struct timespec now[2] = {{0, UTIME_NOW}, {0, UTIME_NOW}};
	CHECK(utimensat(AT_FDCWD, TREE "/sticky/open", now, 0) == 0);
	struct timespec given[2] = {{1000, 0}, {1000, 0}};
	CHECK_ERROR(utimensat(AT_FDCWD, TREE "/sticky/open", given, 0), EPERM);
	CHECK_ERROR(utimensat(AT_FDCWD, TREE "/sticky/bobs", NULL, 0), EACCES);
	CHECK(utimensat(AT_FDCWD, TREE "/alice/own", given, 0) == 0);
	struct stat st;
	CHECK(stat(TREE "/alice/own", &st) == 0 && st.st_mtim.tv_sec == 1000);
}

// access(2) and faccessat(2) ask the same gate.
static void alice_access(void) {
	CHECK(access(TREE "/sticky/bobs", R_OK) == 0);
	CHECK_ERROR(access(TREE "/sticky/bobs", W_OK), EACCES);
	CHECK(access(TREE "/sticky/open", R_OK | W_OK) == 0);
	CHECK_ERROR(access(TREE "/noexec", X_OK), EACCES);
	CHECK(access(TREE "/alice/own", R_OK | W_OK) == 0);
	CHECK(access(TREE "/sticky", W_OK | X_OK) == 0);
	CHECK_ERROR(access(TREE, W_OK), EACCES);
	CHECK_ERROR(faccessat(AT_FDCWD, TREE, 8, 0), EINVAL);
}

// A directory with the set-group-ID bit gives what is made in it its
// group, and its directories that bit.
static void alice_shared(void) {
	umask(0);
	int fd = open(TREE "/shared/notes", O_CREAT | O_EXCL | O_WRONLY, 0664);
	CHECK(fd >= 0);
	close(fd);
	CHECK(has(TREE "/shared/notes", ALICE, STAFF, 0664));
	CHECK(mkdir(TREE "/shared/plans", 0775) == 0);
	CHECK(has(TREE "/shared/plans", ALICE, STAFF, 02775));
}

// exec needs an execute bit; a program others may run runs for her.
static void alice_running(void) {
	pid_t child = check_fork();
	if(!child) {
		execl(TREE "/noexec", "noexec", (char *)NULL);
		CHECK(errno == EACCES);
		check_exit_child();
	}
	CHECK_CHILD(child);
	child = check_fork();
	if(!child) {
		execl("/system/commands/true", "true", (char *)NULL);
		_exit(127);
	}
	CHECK_CHILD(child);
}

// Bob's processes and root's: not hers to signal or trace, and only their
// status hers to read.
static void alice_processes(pid_t bob, pid_t root) {
	CHECK_ERROR(kill(bob, 0), EPERM);
	CHECK_ERROR(kill(bob, SIGTERM), EPERM);
	CHECK_ERROR(kill(root, 0), EPERM);
	pid_t child = check_fork();
	if(!child) {
		for(;;)
			pause();
	}
	CHECK(kill(child, SIGKILL) == 0);
	int status = check_wait(child);
	CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
	uint32_t trace;
	spare(&trace, 1);
	CHECK_STATUS(radix_process_trace(RADIX_STARTUP_SLOT_PROCESS, (uint64_t)bob, 0, trace), EPERM);
	CHECK_STATUS(radix_process_trace(RADIX_STARTUP_SLOT_PROCESS, (uint64_t)root, 0, trace),
			EPERM);

	char path[64], text[2048];
	snprintf(path, sizeof(path), "/processes/%d/status", (int)bob);
	CHECK(read_text(path, text, sizeof(text)) > 0);
	CHECK(strstr(text, "\nuser: 1001\n") != NULL);
	snprintf(path, sizeof(path), "/processes/%d/cmdline", (int)bob);
	CHECK_ERROR(read_text(path, text, sizeof(text)), EACCES);
	snprintf(path, sizeof(path), "/processes/%d/files", (int)bob);
	CHECK_ERROR(read_text(path, text, sizeof(text)), EACCES);
	snprintf(path, sizeof(path), "/processes/%d", (int)bob);
	CHECK(has(path, BOB, BOB, 0555));
	snprintf(path, sizeof(path), "/processes/%d/cmdline", (int)getpid());
	CHECK(read_text(path, text, sizeof(text)) > 0 && strcmp(text, "principals") == 0);
	snprintf(path, sizeof(path), "/processes/%d", (int)getpid());
	CHECK(has(path, ALICE, ALICE, 0555));
}

// A terminal is its owner's to open by its name: her own and the one root
// gave her, whose mode she sets as mesg(1) does, and no one else's, a PC's
// serial port among them.
static void alice_terminals(void) {
	CHECK_ERROR(open(TREE "/root's", O_RDWR | O_NOCTTY), EACCES);
	CHECK_ERROR(open(TREE "/root's", O_RDONLY | O_NOCTTY), EACCES);
	CHECK_ERROR(chmod(TREE "/root's", 0666), EPERM);
	int given = open(TREE "/given", O_RDWR | O_NOCTTY);
	CHECK(given >= 0 && isatty(given));
	close(given);

	int master = posix_openpt(O_RDWR | O_NOCTTY);
	CHECK(master >= 0);
	const char *path = ptsname(master);
	CHECK(path && has(path, ALICE, ALICE, 0600));
	int own = open(path, O_RDWR | O_NOCTTY);
	CHECK(own >= 0);
	CHECK(fchmod(own, 0620) == 0 && has(path, ALICE, ALICE, 0620));
	CHECK_ERROR(fchown(own, BOB, BOB), EPERM);
	close(own);
	close(master);

	if(access("/devices/ttyS0", F_OK) == 0)
		CHECK_ERROR(open("/devices/ttyS0", O_RDONLY | O_NOCTTY | O_NONBLOCK), EACCES);
}

static int alice(pid_t bob, pid_t root) {
	RUN(alice_ids);
	RUN(alice_privacy);
	RUN(alice_ownership);
	RUN(alice_sticky);
	RUN(alice_times);
	RUN(alice_access);
	RUN(alice_shared);
	RUN(alice_running);
	RUN(alice_terminals);
	RUN(alice_peer);
	alice_processes(bob, root);
	fflush(stdout);
	return check_failures > 125 ? 125 : check_failures;
}

static void on_term(int signal) {
	(void)signal;
	_exit(check_failures > 125 ? 125 : check_failures);
}

// Bob checks his name, leaves a note in his home for root to see that he
// is ready, and waits for root's SIGTERM.
static int bob(void) {
	struct sigaction action;
	memset(&action, 0, sizeof(action));
	action.sa_handler = on_term;
	CHECK(sigaction(SIGTERM, &action, NULL) == 0);
	CHECK(getuid() == BOB && getgid() == BOB && getgroups(0, NULL) == 0);
	umask(022);
	int fd = open(TREE "/bob/notes", O_CREAT | O_EXCL | O_WRONLY, 0666);
	CHECK(fd >= 0);
	close(fd);
	fflush(stdout);
	for(;;)
		pause();
}

// Root's root has the bypass right: it reaches what the others cannot.
// A capability stamped for bob acts for him: with the bypass right too it
// reaches alice's files, and what it makes is his; without, it does not.
static void root_reaches(void) {
	CHECK(has(TREE "/bob/notes", BOB, BOB, 0644));
	char text[64];
	CHECK(read_text(TREE "/bob/secret", text, sizeof(text)) > 0);
	CHECK(read_text(TREE "/alice/own", text, sizeof(text)) == 0);
	CHECK(unlink(TREE "/sticky/bobs") == 0);

	uint32_t s[3];
	spare(s, 3);
	uint32_t as_bob = s[0], plain = s[1], file = s[2];
	CHECK(radix_names_stamp(NAMES, RADIX_STARTUP_SLOT_ROOT, as_bob, BOB, BOB, NULL, 0) == 0);
	struct radix_directory_open_results opened;
	const char *own = TREE "/alice/own";
	CHECK(radix_directory_open(as_bob, own + 1, strlen(own + 1), 0, RADIX_RIGHTS_READ, file, 0,
				  &opened) == 0);
	radix_capability_delete(file);
	const char *made = TREE "/made";
	CHECK(radix_directory_open(as_bob, made + 1, strlen(made + 1), RADIX_OPEN_FLAGS_CREATE,
				  RADIX_RIGHTS_READ | RADIX_RIGHTS_WRITE, file, 0640, &opened) == 0);
	radix_capability_delete(file);
	CHECK(has(made, BOB, BOB, 0640));
	CHECK(radix_capability_derive(as_bob, plain, rights_of(as_bob) & ~RADIX_RIGHTS_BYPASS, 0) ==
			0);
	CHECK_STATUS(radix_directory_open(plain, own + 1, strlen(own + 1), 0, RADIX_RIGHTS_READ,
						 file, 0, &opened),
			EACCES);
	const char *secret = TREE "/bob/secret";
	CHECK(radix_directory_open(plain, secret + 1, strlen(secret + 1), 0, RADIX_RIGHTS_READ, file,
				  0, &opened) == 0);
	// A name has GROUPS_MAX other groups at most.
	uint32_t groups[RADIX_NAMES_GROUPS_MAX + 1] = {0};
	CHECK_STATUS(radix_names_stamp(NAMES, RADIX_STARTUP_SLOT_ROOT, file, 1, 1, groups,
						 sizeof(groups)),
			EINVAL);
	for(int i = 0; i < 3; i++)
		radix_capability_delete(s[i]);
}

// Carol makes a child, says she is ready, and waits with it until root
// ends her.
static int carol(void) {
	pid_t child = fork();
	CHECK(child >= 0);
	if(child == 0)
		for(;;)
			pause();
	int fd = open(CAROL_READY, O_CREAT | O_EXCL | O_WRONLY, 0644);
	CHECK(fd >= 0);
	close(fd);
	fflush(stdout);
	for(;;)
		pause();
}

// Ending carol ends her and her child, both acting for her; a capability
// stamped for her before fails the gate, even with the bypass right, and
// one stamped after works. Root is never ended.
static void root_ends(void) {
	make_dir(TREE "/carol", 0700, CAROL, CAROL);
	char *carol_args[] = {"principals", "carol", NULL};
	uint32_t s[3];
	spare(s, 3);
	uint32_t before = s[0], after = s[1], file = s[2];
	CHECK(radix_names_stamp(NAMES, RADIX_STARTUP_SLOT_ROOT, before, CAROL, CAROL, NULL, 0) == 0);
	pid_t carol_pid = start_as(PROGRAM, CAROL, CAROL, NULL, 0, carol_args);
	for(int i = 0; i < 1000 && access(CAROL_READY, F_OK) != 0; i++)
		check_sleep_ms(10);
	CHECK(access(CAROL_READY, F_OK) == 0);
	const char *made = TREE "/made";
	struct radix_directory_open_results opened;
	CHECK(radix_directory_open(before, made + 1, strlen(made + 1), 0, RADIX_RIGHTS_READ, file, 0,
				  &opened) == 0);
	radix_capability_delete(file);

	struct radix_names_end_results ended;
	CHECK(radix_names_end(NAMES, CAROL, &ended) == 0);
	CHECK(ended.ended == 2);
	CHECK(radix_names_end(NAMES, CAROL, &ended) == 0 && ended.ended == 0);
	int status = 0;
	CHECK(waitpid(carol_pid, &status, 0) == carol_pid);
	CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
	CHECK_STATUS(radix_directory_open(before, made + 1, strlen(made + 1), 0, RADIX_RIGHTS_READ,
						 file, 0, &opened),
			EACCES);
	CHECK(radix_names_stamp(NAMES, RADIX_STARTUP_SLOT_ROOT, after, CAROL, CAROL, NULL, 0) == 0);
	CHECK(radix_directory_open(after, made + 1, strlen(made + 1), 0, RADIX_RIGHTS_READ, file, 0,
				  &opened) == 0);
	radix_capability_delete(file);
	// Root's names, and bob's, are as they were.
	CHECK(access(made, R_OK) == 0);
	CHECK_STATUS(radix_names_end(NAMES, 0, &ended), EINVAL);
	for(int i = 0; i < 3; i++)
		radix_capability_delete(s[i]);
}

int main(int argc, char **argv) {
	check_start("principals");
	if(argc == 4 && strcmp(argv[1], "alice") == 0)
		return alice((pid_t)atoi(argv[2]), (pid_t)atoi(argv[3]));
	if(argc == 2 && strcmp(argv[1], "bob") == 0)
		return bob();
	if(argc == 2 && strcmp(argv[1], "carol") == 0)
		return carol();
	struct radix_capability_info_results info;
	if(radix_capability_info(NAMES, &info) != 0 || info.kind != RADIX_OBJECT_KIND_NAMES) {
		printf("principals: FAILED: descriptor 3 is not the names capability (spark --names)\n");
		return 1;
	}
	CHECK(getuid() == 0 && getgid() == 0 && getgroups(0, NULL) == 0);
	RUN(setup);

	char *bob_args[] = {"principals", "bob", NULL};
	pid_t bob_pid = start_as(PROGRAM, BOB, BOB, NULL, 0, bob_args);
	// Bob is ready when his note is there.
	for(int i = 0; i < 1000 && access(TREE "/bob/notes", F_OK) != 0; i++)
		check_sleep_ms(10);
	CHECK(access(TREE "/bob/notes", F_OK) == 0);

	char bob_number[24], root_number[24];
	snprintf(bob_number, sizeof(bob_number), "%d", (int)bob_pid);
	snprintf(root_number, sizeof(root_number), "%d", (int)getpid());
	char *alice_args[] = {"principals", "alice", bob_number, root_number, NULL};
	const uint32_t staff[] = {STAFF};
	int listener = socket(AF_UNIX, SOCK_STREAM, 0);
	struct sockaddr_un address;
	socklen_t len = socket_address(&address);
	CHECK(listener >= 0 && bind(listener, (struct sockaddr *)&address, len) == 0);
	CHECK(chmod(SOCKET, 0777) == 0 && listen(listener, 1) == 0);
	pid_t alice_pid = start_as(PROGRAM, ALICE, ALICE, staff, 1, alice_args);
	CHECK_CHILD(alice_pid);
	// Her connection waited for the accept; it gives her name.
	int from_alice = accept(listener, NULL, NULL);
	CHECK(from_alice >= 0);
	struct ucred cred;
	socklen_t size = sizeof(cred);
	CHECK(getsockopt(from_alice, SOL_SOCKET, SO_PEERCRED, &cred, &size) == 0);
	CHECK(cred.uid == ALICE && cred.gid == ALICE && cred.pid == alice_pid);
	int home[HANDED];
	if(receive_handed(from_alice, home))
		received_directories(home);
	else
		check_failed(__FILE__, __LINE__, "alice's home came", errno);
	close(from_alice);
	close(listener);
	// Bob was started by root, so root may stop him.
	CHECK(kill(bob_pid, SIGTERM) == 0);
	CHECK_CHILD(bob_pid);

	RUN(root_reaches);
	RUN(root_ends);
	return check_end();
}
