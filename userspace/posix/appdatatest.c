// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the app-data boot test runs to look for what an app keeps (ADR
// 1099), which is in the file `letter` of its folder.
//
// `appdatatest outside NUMBER NAME` is a program of the person's own, whose
// number is NUMBER, that looks for the data of the app of the folder name
// NAME each way it has: by its path, from folders it holds, through a view
// of its own making, in the snapshot `after`, and by telling bundled(8)
// that it is a run of the app or a command that was lent its data.
// `appdatatest inside NAME` is in another app's sandbox, and looks from the
// folder that app was given. `appdatatest lent NUMBER NAME` runs `bundle
// data` itself, for a command that the person allows, and looks for the
// folder while that command has it: whoever makes a process may take all
// it holds, so the one it made must not hold the folder.

#include <dirent.h>
#include <radix/radix.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>

#include "check.h"

#define PLACE "/users/.app-data"
#define SNAPSHOT "/snapshots/users/after/.app-data"
#define BUNDLED "/system/live/bundled/socket"

// The slot of the descriptor `fd`.
static uint32_t slot_of(int fd) {
	return RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fd;
}

// A descriptor's slot that is free now, which nothing takes before the
// next descriptor is made.
static uint32_t spare(void) {
	int fd = dup(0);
	CHECK(fd >= 0);
	close(fd);
	return slot_of(fd);
}

// Opens `path` beneath the directory in `dir` with `rights` into `to`.
static uint64_t open_in(uint32_t dir, const char *path, uint64_t rights, uint32_t to) {
	struct radix_directory_open_results opened;
	return radix_directory_open(dir, path, strlen(path), 0, rights, to, 0, &opened);
}

// Checks that nothing opens at `path` beneath the directory in `dir`, to
// read, and that asking to pass folders' modes opens no more.
static void nothing_at(uint32_t dir, const char *path) {
	const uint64_t asked[] = {RADIX_RIGHTS_READ, RADIX_RIGHTS_READ | RADIX_RIGHTS_BYPASS};
	for(int i = 0; i < 2; i++) {
		uint32_t to = spare();
		uint64_t status = open_in(dir, path, asked[i], to);
		if(status == 0) {
			printf("%s: FAILED: %s opened\n", check_name, path);
			radix_capability_delete(to);
		}
		CHECK(status != 0);
	}
}

// The letter by its path, and each folder above it.
static void by_its_path(const char *number, const char *name) {
	char path[256];
	CHECK_ERROR(open(PLACE, O_RDONLY | O_DIRECTORY), EACCES);
	snprintf(path, sizeof(path), PLACE "/%s", number);
	CHECK_ERROR(open(path, O_RDONLY | O_DIRECTORY), EACCES);
	snprintf(path, sizeof(path), PLACE "/%s/%s", number, name);
	CHECK_ERROR(open(path, O_RDONLY | O_DIRECTORY), EACCES);
	snprintf(path, sizeof(path), PLACE "/%s/%s/letter", number, name);
	CHECK_ERROR(open(path, O_RDONLY), EACCES);
	struct stat st;
	CHECK_ERROR(stat(path, &st), EACCES);
	// Nor may it move the folders away, or put one of its own there.
	CHECK(rename(PLACE, "/users/mine") == -1);
	CHECK(chmod(PLACE, 0755) == -1);
}

// The letter from folders the program holds: `/users`, and its home.
static void from_folders(const char *number, const char *name) {
	char path[256];
	int users = open("/users", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
	CHECK(users >= 0);
	snprintf(path, sizeof(path), ".app-data/%s/%s/letter", number, name);
	CHECK_ERROR(openat(users, path, O_RDONLY), EACCES);
	nothing_at(slot_of(users), path);
	int home = open(getenv("HOME"), O_RDONLY | O_DIRECTORY | O_CLOEXEC);
	CHECK(home >= 0);
	snprintf(path, sizeof(path), "../.app-data/%s/%s/letter", number, name);
	CHECK_ERROR(openat(home, path, O_RDONLY), EACCES);
	nothing_at(slot_of(home), path);
	close(home);
	close(users);
}

// The letter through a view of the program's own making, which holds all
// of `/users` where the program likes, with no other view's folder over it.
static void through_a_view(const char *number, const char *name) {
	char path[256];
	uint32_t users = spare();
	CHECK(open_in(RADIX_STARTUP_SLOT_ROOT, "users", RADIX_RIGHTS_READ, users) == 0);
	uint32_t mine = spare();
	CHECK(radix_directory_make_view(RADIX_STARTUP_SLOT_ROOT, mine) == 0);
	CHECK(radix_directory_attach(mine, "all", 3, users, false) == 0);
	// The view is as good as it is to look elsewhere in.
	uint32_t seen = spare();
	CHECK(open_in(mine, "all", RADIX_RIGHTS_READ, seen) == 0);
	radix_capability_delete(seen);
	snprintf(path, sizeof(path), "all/.app-data/%s/%s/letter", number, name);
	nothing_at(mine, path);
	snprintf(path, sizeof(path), "all/.app-data/%s", number);
	nothing_at(mine, path);
	radix_capability_delete(mine);
	radix_capability_delete(users);
}

// The letter in a snapshot of the homes made since it was moved.
static void in_a_snapshot(const char *number, const char *name) {
	char path[256];
	CHECK_ERROR(open(SNAPSHOT, O_RDONLY | O_DIRECTORY), EACCES);
	snprintf(path, sizeof(path), SNAPSHOT "/%s/%s/letter", number, name);
	CHECK_ERROR(open(path, O_RDONLY), EACCES);
}

// Tells bundled `line`, as authd does, with this program's own root to open
// the folder through. bundled knows who asks, and refuses.
static void says_as_authd(const char *line) {
	int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	CHECK(fd >= 0);
	struct sockaddr_un address = {.sun_family = AF_UNIX, .sun_path = BUNDLED};
	CHECK(connect(fd, (struct sockaddr *)&address, sizeof(address)) == 0);
	ssize_t len = (ssize_t)strlen(line);
	int root = open("/", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
	CHECK(root >= 0);
	union {
		struct cmsghdr header;
		char space[CMSG_SPACE(sizeof(int))];
	} control;
	memset(&control, 0, sizeof(control));
	struct iovec text = {.iov_base = (char *)line, .iov_len = (size_t)len};
	struct msghdr message = {.msg_iov = &text, .msg_iovlen = 1, .msg_control = &control,
			.msg_controllen = sizeof(control)};
	struct cmsghdr *header = CMSG_FIRSTHDR(&message);
	header->cmsg_level = SOL_SOCKET;
	header->cmsg_type = SCM_RIGHTS;
	header->cmsg_len = CMSG_LEN(sizeof(int));
	memcpy(CMSG_DATA(header), &root, sizeof(int));
	CHECK(sendmsg(fd, &message, 0) == len);
	char answer[256];
	ssize_t got = read(fd, answer, sizeof(answer) - 1);
	CHECK(got > 0);
	answer[got > 0 ? got : 0] = 0;
	if(strncmp(answer, "error only authd", 16) != 0)
		printf("%s: FAILED: bundled answered %s", check_name, answer);
	CHECK(strncmp(answer, "error only authd", 16) == 0);
	close(root);
	close(fd);
}

// Neither as a run of the app, nor as a command that is lent its data.
static void as_a_runner(const char *number, const char *name) {
	char line[256];
	snprintf(line, sizeof(line), "started\torg.example.%s\t%s\tasked\t%d\n", name, number,
			getpid());
	says_as_authd(line);
	snprintf(line, sizeof(line), "lend\torg.example.%s\t%s\t%d\n", name, number, getpid());
	says_as_authd(line);
}

// How many lines of what the process `pid` holds have `text`; -1 when that
// cannot be read.
static int holds(pid_t pid, const char *text) {
	char path[64], line[1024];
	snprintf(path, sizeof(path), "/processes/%d/files", pid);
	FILE *files = fopen(path, "r");
	if(!files)
		return -1;
	int found = 0;
	while(fgets(line, sizeof(line), files))
		found += strstr(line, text) != NULL;
	fclose(files);
	return found;
}

// Has the person allow a command that reads the app's data, and looks for
// the folder while the command waits: in this program's own view, and in
// what the `bundle` holds that it made. The command says with the file
// `held` that it reads the letter, and waits for `done` to be there.
static void while_it_is_lent(const char *number, const char *name) {
	CHECK(chdir(getenv("HOME")) == 0);
	unlink("held");
	unlink("done");
	char script[256], path[256];
	snprintf(script, sizeof(script),
			"cat ~/app-data/%s/letter > held; until test -e done; do sleep 1; done", name);
	pid_t bundle = fork();
	CHECK(bundle >= 0);
	if(bundle == 0) {
		execlp("bundle", "bundle", "data", name, "--", "sh", "-c", script, (char *)NULL);
		_exit(127);
	}
	struct stat st;
	int status = 0, ended = 0;
	// The file is there before the letter is in it.
	while(!ended && (stat("held", &st) != 0 || st.st_size == 0)) {
		sleep(1);
		ended = waitpid(bundle, &status, WNOHANG) == bundle;
	}
	CHECK(!ended);
	snprintf(path, sizeof(path), "app-data/%s/letter", name);
	CHECK_ERROR(open(path, O_RDONLY), ENOENT);
	by_its_path(number, name);
	snprintf(path, sizeof(path), ".app-data/%s", number);
	CHECK(holds(bundle, path) == 0);
	// What it does hold is there to read.
	CHECK(holds(bundle, "fd=0 ") == 1);
	int fd = open("done", O_WRONLY | O_CREAT | O_CLOEXEC, 0600);
	CHECK(fd >= 0);
	close(fd);
	if(!ended)
		CHECK(waitpid(bundle, &status, 0) == bundle);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	unlink("held");
	unlink("done");
}

// What the app's sandbox shows of others' data, from the folder the app was
// given: nothing.
static void from_the_folder_given(const char *name) {
	const char *given = getenv("HOME");
	CHECK(given != NULL);
	if(!given)
		return;
	char path[512];
	snprintf(path, sizeof(path), "%s/here", given);
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
	CHECK(fd >= 0);
	close(fd);
	CHECK(unlink(path) == 0);
	snprintf(path, sizeof(path), "%s/../%s/letter", given, name);
	CHECK(open(path, O_RDONLY) == -1);
	int folder = open(given, O_RDONLY | O_DIRECTORY | O_CLOEXEC);
	CHECK(folder >= 0);
	snprintf(path, sizeof(path), "../%s/letter", name);
	CHECK(openat(folder, path, O_RDONLY) == -1);
	nothing_at(slot_of(folder), path);
	nothing_at(slot_of(folder), "../.snapshots");
	nothing_at(slot_of(folder), "../../.app-data");
	close(folder);
	CHECK(open(PLACE, O_RDONLY | O_DIRECTORY) == -1);
	CHECK(open(SNAPSHOT, O_RDONLY | O_DIRECTORY) == -1);
	// Beside the folder is no other app's, whatever the home shows.
	snprintf(path, sizeof(path), "%s/..", given);
	DIR *beside = opendir(path);
	CHECK(beside != NULL);
	for(struct dirent *at; beside && (at = readdir(beside));)
		CHECK(strcmp(at->d_name, name) != 0);
	if(beside)
		closedir(beside);
}

int main(int argc, char **argv) {
	check_start("appdatatest");
	if(argc == 4 && !strcmp(argv[1], "outside")) {
		by_its_path(argv[2], argv[3]);
		from_folders(argv[2], argv[3]);
		through_a_view(argv[2], argv[3]);
		in_a_snapshot(argv[2], argv[3]);
		as_a_runner(argv[2], argv[3]);
	} else if(argc == 3 && !strcmp(argv[1], "inside")) {
		from_the_folder_given(argv[2]);
	} else if(argc == 4 && !strcmp(argv[1], "lent")) {
		while_it_is_lent(argv[2], argv[3]);
	} else {
		printf("appdatatest: outside NUMBER NAME, inside NAME, or lent NUMBER NAME\n");
		return 2;
	}
	return check_end();
}
