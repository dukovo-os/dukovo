// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Files through the C library: open and its flags, reading, writing and
// seeking, descriptions that share an offset, the lowest free numbers,
// stdio, directories and their descriptors, temporary files, renaming
// and removing, times, symbolic links, `..` beneath directory
// descriptors and fchdir, each form of path, reading into and writing
// from memory not made yet, the root's folders by their names and by
// Unix's, descriptors by their names in /devices/fd, the kernel's count
// of its devices' changes, and owners, groups
// and modes, extended attributes and access lists, on the tmpfs at /tmp
// and the read-only /system; what each refuses, with Linux's errors; the
// owners of descriptions and the modes of stdio streams; absolute links
// beneath directory descriptors, the identity of a named pipe opened by
// its path, a slash after the name an open makes, a slash or a dot after
// a file and mkdir of a dot, close_range, the space a removed tmpfs
// file gives back, a tmpfs folder of 40,000 entries, a file no one may
// write, which refuses writers while programs share its pages, and a name
// that is there at every moment while files are renamed over it.

#include <dirent.h>
#include <fcntl.h>
#include <limits.h>
#include <ctype.h>
#include <stdint.h>
#include <ftw.h>
#include <poll.h>
#include <stdatomic.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/sysmacros.h>
#include <sys/time.h>
#include <sys/uio.h>
#include <sys/xattr.h>

#include "check.h"

static void basics(void) {
	int fd = open("/tmp/files-a", O_RDWR | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0);
	CHECK_ERROR(open("/tmp/files-a", O_RDWR | O_CREAT | O_EXCL, 0644), EEXIST);
	CHECK(write(fd, "hello world", 11) == 11);
	CHECK(lseek(fd, 0, SEEK_CUR) == 11);
	CHECK(lseek(fd, 6, SEEK_SET) == 6);
	char buffer[32] = {0};
	CHECK(read(fd, buffer, sizeof(buffer)) == 5 && !strcmp(buffer, "world"));
	CHECK(read(fd, buffer, sizeof(buffer)) == 0);
	CHECK(lseek(fd, -5, SEEK_END) == 6);
	CHECK_ERROR(lseek(fd, -100, SEEK_SET), EINVAL);
	CHECK(pwrite(fd, "W", 1, 6) == 1 && lseek(fd, 0, SEEK_CUR) == 6);
	memset(buffer, 0, sizeof(buffer));
	CHECK(pread(fd, buffer, 11, 0) == 11 && !strcmp(buffer, "hello World"));
	// Scattered and gathered.
	struct iovec parts[2] = {{"ab", 2}, {"cd", 2}};
	CHECK(lseek(fd, 0, SEEK_SET) == 0 && writev(fd, parts, 2) == 4);
	char one[3] = {0}, two[3] = {0};
	struct iovec into[2] = {{one, 2}, {two, 2}};
	CHECK(lseek(fd, 0, SEEK_SET) == 0 && readv(fd, into, 2) == 4);
	CHECK(!strcmp(one, "ab") && !strcmp(two, "cd"));
	// At an offset, which they leave as it was; a read ends at the end.
	struct iovec more[2] = {{"xy", 2}, {"z", 1}};
	CHECK(pwritev(fd, more, 2, 7) == 3 && lseek(fd, 0, SEEK_CUR) == 4);
	memset(one, 0, sizeof(one));
	memset(two, 0, sizeof(two));
	CHECK(preadv(fd, into, 2, 8) == 3 && lseek(fd, 0, SEEK_CUR) == 4);
	CHECK(!strcmp(one, "yz") && !strcmp(two, "d"));
	CHECK_ERROR(preadv(fd, into, -1, 0), EINVAL);
	CHECK_ERROR(pwritev(fd, more, 2, -1), EINVAL);
	// Sizes.
	struct stat st;
	CHECK(fstat(fd, &st) == 0 && S_ISREG(st.st_mode) && st.st_size == 11);
	CHECK(ftruncate(fd, 4) == 0 && fstat(fd, &st) == 0 && st.st_size == 4);
	CHECK(ftruncate(fd, 10000) == 0 && pread(fd, buffer, 4, 9000) == 4 && !buffer[0]);
	CHECK(stat("/tmp/files-a", &st) == 0 && st.st_size == 10000);
	CHECK(fsync(fd) == 0);
	close(fd);
	// Appending: every write goes at the end.
	fd = open("/tmp/files-a", O_WRONLY | O_TRUNC | O_APPEND);
	CHECK(fd >= 0 && write(fd, "1", 1) == 1);
	CHECK(lseek(fd, 0, SEEK_SET) == 0 && write(fd, "2", 1) == 1);
	CHECK(fstat(fd, &st) == 0 && st.st_size == 2);
	CHECK(fcntl(fd, F_GETFL) & O_APPEND);
	CHECK_ERROR(read(fd, buffer, 1), EBADF);
	close(fd);
	CHECK_ERROR(open("/tmp/nothing", O_RDONLY), ENOENT);
	CHECK_ERROR(open("/tmp/files-a/x", O_RDONLY), ENOTDIR);
	CHECK_ERROR(open("/tmp", O_WRONLY), EISDIR);
	CHECK(unlink("/tmp/files-a") == 0);
	CHECK_ERROR(unlink("/tmp/files-a"), ENOENT);
}

// dup's copies share a description, and its offset; a second open does
// not.
static void descriptions(void) {
	int fd = open("/tmp/files-b", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(write(fd, "0123456789", 10) == 10);
	int copy = dup(fd);
	CHECK(lseek(fd, 3, SEEK_SET) == 3 && lseek(copy, 0, SEEK_CUR) == 3);
	int other = open("/tmp/files-b", O_RDONLY);
	CHECK(lseek(other, 0, SEEK_CUR) == 0);
	char byte;
	CHECK(read(copy, &byte, 1) == 1 && byte == '3' && lseek(fd, 0, SEEK_CUR) == 4);
	CHECK(read(other, &byte, 1) == 1 && byte == '0');
	close(fd);
	close(copy);
	close(other);
	unlink("/tmp/files-b");
}

// A descriptor saved and put back, as a shell does around each
// redirection, far more often than capabilities may be derived from one
// another: it still copies, and a child still gets it.
static void saved_and_restored(void) {
	int fd = open("/devices/null", O_RDONLY);
	CHECK(fd >= 0);
	for(int i = 0; i < 1000; i++) {
		int saved = fcntl(fd, F_DUPFD_CLOEXEC, 10);
		CHECK(saved >= 10 && dup2(saved, fd) == fd && close(saved) == 0);
	}
	int copy = dup(fd);
	CHECK(copy >= 0);
	pid_t pid = check_fork();
	if(pid == 0)
		_exit(fcntl(fd, F_GETFD) < 0);
	CHECK_CHILD(pid);
	close(copy);
	close(fd);
}

// Each new descriptor takes the lowest free number, as POSIX asks; the C
// library picks it from its own table of numbers in use (ADR 0403),
// which must stay right after closes, after dup2 to a high number, past
// the table's first 16 and 64 numbers, and in a forked child.
static void numbers(void) {
	enum { MANY = 100 };
	int fds[MANY];
	for(int i = 0; i < MANY; i++) {
		fds[i] = open("/devices/null", O_RDONLY);
		CHECK(fds[i] >= 0);
		if(fds[i] < 0)
			return;
	}
	// Numbers given out in a row, past 64, are each the next one up:
	// the first open filled any gap below.
	for(int i = 1; i < MANY; i++)
		CHECK(fds[i] == fds[i - 1] + 1);
	// A closed number is the next one given out, the lowest first.
	CHECK(close(fds[70]) == 0 && close(fds[10]) == 0);
	CHECK(open("/devices/null", O_RDONLY) == fds[10]);
	CHECK(open("/devices/null", O_RDONLY) == fds[70]);
	// A pipe takes the two lowest.
	CHECK(close(fds[90]) == 0 && close(fds[20]) == 0);
	int ends[2];
	CHECK(pipe(ends) == 0 && ends[0] == fds[20] && ends[1] == fds[90]);
	// dup2 to a number far above the rest: opens still take the lowest,
	// and F_DUPFD from there skips the number dup2 took until it closes.
	CHECK(dup2(fds[0], 1000) == 1000);
	CHECK(close(fds[30]) == 0);
	CHECK(open("/devices/null", O_RDONLY) == fds[30]);
	CHECK(fcntl(fds[0], F_DUPFD, 1000) == 1001);
	CHECK(close(1001) == 0 && close(1000) == 0);
	CHECK(fcntl(fds[0], F_DUPFD, 1000) == 1000 && close(1000) == 0);
	// A child starts with its parent's numbers, gaps and all.
	CHECK(close(fds[40]) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(open("/devices/null", O_RDONLY) == fds[40]);
		CHECK(open("/devices/null", O_RDONLY) == fds[MANY - 1] + 1);
		check_exit_child();
	}
	CHECK_CHILD(pid);
	// The child's opens were its own.
	CHECK(open("/devices/null", O_RDONLY) == fds[40]);
	for(int i = 0; i < MANY; i++)
		CHECK(close(fds[i]) == 0);
}

static void standard_io(void) {
	FILE *file = fopen("/tmp/files-c", "w+");
	CHECK(file != NULL);
	if(!file)
		return;
	for(int i = 0; i < 1000; i++)
		fprintf(file, "line %d\n", i);
	CHECK(fflush(file) == 0);
	rewind(file);
	char line[64];
	int count = 0, last = -1;
	while(fgets(line, sizeof(line), file)) {
		count++;
		sscanf(line, "line %d", &last);
	}
	CHECK(count == 1000 && last == 999 && feof(file));
	CHECK(fseek(file, 0, SEEK_END) == 0 && ftell(file) == 8890);
	CHECK(fclose(file) == 0);
	CHECK(remove("/tmp/files-c") == 0);
}

static void directories(void) {
	CHECK(mkdir("/tmp/files-dir", 0755) == 0);
	CHECK_ERROR(mkdir("/tmp/files-dir", 0755), EEXIST);
	for(int i = 0; i < 20; i++) {
		char path[64];
		snprintf(path, sizeof(path), "/tmp/files-dir/f%d", i);
		int fd = open(path, O_WRONLY | O_CREAT, 0644);
		CHECK(fd >= 0);
		close(fd);
	}
	DIR *dir = opendir("/tmp/files-dir");
	CHECK(dir != NULL);
	int files = 0, dots = 0;
	struct dirent *entry;
	while(dir && (entry = readdir(dir))) {
		if(!strcmp(entry->d_name, ".") || !strcmp(entry->d_name, ".."))
			dots++;
		else if(entry->d_name[0] == 'f')
			files++;
	}
	if(dir)
		closedir(dir);
	CHECK(files == 20 && dots == 2);
	CHECK_ERROR(rmdir("/tmp/files-dir"), ENOTEMPTY);
	CHECK(rename("/tmp/files-dir/f0", "/tmp/files-dir/g0") == 0);
	struct stat st;
	CHECK(stat("/tmp/files-dir/g0", &st) == 0 && S_ISREG(st.st_mode));
	CHECK_ERROR(stat("/tmp/files-dir/f0", &st), ENOENT);
	for(int i = 0; i < 20; i++) {
		char path[64];
		snprintf(path, sizeof(path), "/tmp/files-dir/%c%d", i ? 'f' : 'g', i);
		CHECK(unlink(path) == 0);
	}
	// The working directory, and paths relative to it.
	char cwd[PATH_MAX];
	CHECK(getcwd(cwd, sizeof(cwd)) != NULL);
	CHECK(chdir("/tmp/files-dir") == 0);
	CHECK(getcwd(cwd, sizeof(cwd)) && !strcmp(cwd, "/tmp/files-dir"));
	int fd = open("relative", O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK(stat("/tmp/files-dir/relative", &st) == 0);
	CHECK(chdir("..") == 0 && getcwd(cwd, sizeof(cwd)) && !strcmp(cwd, "/tmp"));
	CHECK(unlink("files-dir/relative") == 0);
	// A directory removed while it is open takes nothing more.
	int gone = open("files-dir", O_RDONLY | O_DIRECTORY);
	CHECK(gone >= 0);
	CHECK(rmdir("files-dir") == 0);
	CHECK_ERROR(openat(gone, "file", O_WRONLY | O_CREAT, 0644), ENOENT);
	CHECK_ERROR(mkdirat(gone, "sub", 0755), ENOENT);
	close(gone);
	CHECK(chdir("/") == 0);
	CHECK_ERROR(chdir("/nowhere"), ENOENT);
	// /system is read-only.
	CHECK(stat("/system/tests/posix/files", &st) == 0 && S_ISREG(st.st_mode));
	CHECK(stat("/system", &st) == 0 && S_ISDIR(st.st_mode));
	CHECK_ERROR(open("/system/new", O_WRONLY | O_CREAT, 0644), EROFS);
	CHECK_ERROR(utimensat(AT_FDCWD, "/system", NULL, 0), EROFS);
	// Each mount has a device number of its own.
	struct stat tmp;
	CHECK(stat("/tmp", &tmp) == 0 && tmp.st_dev != st.st_dev);
	CHECK(access("/system/tests/posix/files", R_OK) == 0);
	CHECK_ERROR(access("/nowhere", F_OK), ENOENT);
}

// A file's times, as utimensat and futimens set them; reading leaves the
// read time.
static void times(void) {
	int fd = open("/tmp/files-times", O_RDWR | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0);
	struct timespec set[2] = {{.tv_sec = 1000000000, .tv_nsec = 5}, {.tv_sec = 2, .tv_nsec = 7}};
	CHECK(utimensat(AT_FDCWD, "/tmp/files-times", set, 0) == 0);
	struct stat st;
	CHECK(fstat(fd, &st) == 0);
	CHECK(st.st_atim.tv_sec == 1000000000 && st.st_atim.tv_nsec == 5);
	CHECK(st.st_mtim.tv_sec == 2 && st.st_mtim.tv_nsec == 7);
	char byte;
	CHECK(read(fd, &byte, 1) == 0);
	CHECK(fstat(fd, &st) == 0 && st.st_atim.tv_sec == 1000000000);
	// UTIME_NOW and UTIME_OMIT; a write changes the change time.
	time_t now = time(NULL);
	struct timespec omit_now[2] = {{.tv_nsec = UTIME_OMIT}, {.tv_nsec = UTIME_NOW}};
	CHECK(futimens(fd, omit_now) == 0);
	CHECK(fstat(fd, &st) == 0 && st.st_atim.tv_sec == 1000000000 && st.st_mtim.tv_sec >= now);
	CHECK(futimens(fd, set) == 0 && write(fd, "x", 1) == 1);
	CHECK(fstat(fd, &st) == 0 && st.st_mtim.tv_sec >= now && st.st_atim.tv_sec == 1000000000);
	struct timespec bad[2] = {{.tv_nsec = 1000000000}, {.tv_nsec = UTIME_OMIT}};
	CHECK_ERROR(futimens(fd, bad), EINVAL);
	struct timespec early[2] = {{.tv_sec = -1}, {.tv_nsec = UTIME_OMIT}};
	CHECK_ERROR(futimens(fd, early), EINVAL);
	struct timeval older[2] = {{.tv_sec = 3, .tv_usec = 4}, {.tv_sec = 5}};
	CHECK(futimes(fd, older) == 0);
	CHECK(fstat(fd, &st) == 0 && st.st_atim.tv_nsec == 4000 && st.st_mtim.tv_sec == 5);
	CHECK(futimens(fd, set) == 0);
	// When it was made no call sets, and a new name does not change it.
	struct timespec made = st.st_birthtim;
	CHECK(made.tv_sec == st.st_birthtime && made.tv_sec <= now && made.tv_sec > now - 3600);
	CHECK(rename("/tmp/files-times", "/tmp/files-made") == 0);
	CHECK(stat("/tmp/files-made", &st) == 0 && st.st_birthtim.tv_sec == made.tv_sec);
	CHECK(st.st_birthtim.tv_nsec == made.tv_nsec);
	CHECK(rename("/tmp/files-made", "/tmp/files-times") == 0);
	close(fd);
	// A descriptor open to read sets them, and not that of another process,
	// which is handed no more than the reading.
	fd = open("/tmp/files-times", O_RDONLY);
	CHECK(fd >= 0);
	CHECK(futimens(fd, set) == 0 && fstat(fd, &st) == 0 && st.st_mtim.tv_sec == 2);
	pid_t child = check_fork();
	if(!child) {
		CHECK_ERROR(futimens(fd, NULL), EACCES);
		check_exit_child();
	}
	CHECK_CHILD(child);
	close(fd);
	// Directories have times too, and devices none.
	CHECK(utimensat(AT_FDCWD, "/tmp", set, 0) == 0);
	CHECK(stat("/tmp", &st) == 0 && st.st_mtim.tv_sec == 2);
	CHECK_ERROR(utimensat(AT_FDCWD, "/devices/null", NULL, 0), EPERM);
	CHECK(unlink("/tmp/files-times") == 0);
}

// A descriptor of a directory, opened with or without O_DIRECTORY, as
// the calls that take one see it: nftw and fdopendir open directories
// so.
static void directory_descriptors(void) {
	CHECK(mkdir("/tmp/files-dd", 0755) == 0);
	CHECK(mkdir("/tmp/files-dd/sub", 0755) == 0);
	int made = open("/tmp/files-dd/sub/f", O_WRONLY | O_CREAT, 0644);
	CHECK(made >= 0);
	close(made);
	for(int flags = O_RDONLY; flags <= (O_RDONLY | O_DIRECTORY); flags += O_DIRECTORY) {
		int fd = open("/tmp/files-dd", flags);
		CHECK(fd >= 0);
		struct stat st;
		CHECK(fstat(fd, &st) == 0 && S_ISDIR(st.st_mode));
		char byte;
		CHECK_ERROR(read(fd, &byte, 1), EISDIR);
		CHECK_ERROR(write(fd, "x", 1), EBADF);
		CHECK((fcntl(fd, F_GETFL) & O_ACCMODE) == O_RDONLY);
		CHECK(fcntl(fd, F_SETFL, O_NONBLOCK) == 0);
		CHECK(fsync(fd) == 0);
		CHECK_ERROR(ftruncate(fd, 0), EINVAL);
		struct statvfs vfs;
		CHECK(fstatvfs(fd, &vfs) == 0 && vfs.f_bsize > 0);
		CHECK(fstatat(fd, "sub", &st, 0) == 0 && S_ISDIR(st.st_mode));
		DIR *dir = fdopendir(fd);
		CHECK(dir != NULL);
		int entries = 0;
		while(dir && readdir(dir))
			entries++;
		CHECK(entries == 3);
		// Again from the start.
		if(dir)
			rewinddir(dir);
		while(dir && readdir(dir))
			entries--;
		CHECK(entries == 0);
		if(dir)
			closedir(dir);
		else
			close(fd);
	}
	// statvfs of a file tells of its filesystem.
	struct statvfs vfs;
	CHECK(statvfs("/tmp/files-dd/sub/f", &vfs) == 0 && vfs.f_bsize > 0);
	// So does fstatvfs of any descriptor: a file's is its directory's, and a
	// pipe's is a filesystem's too.
	int file = open("/tmp/files-dd/sub/f", O_RDONLY);
	int folder = open("/tmp/files-dd/sub", O_RDONLY | O_DIRECTORY);
	struct statvfs of_file, of_folder;
	CHECK(file >= 0 && folder >= 0);
	CHECK(fstatvfs(file, &of_file) == 0 && fstatvfs(folder, &of_folder) == 0);
	CHECK(of_file.f_bsize == of_folder.f_bsize && of_file.f_blocks == of_folder.f_blocks);
	CHECK(of_file.f_flag == of_folder.f_flag);
	close(file);
	close(folder);
	int ends[2];
	CHECK(pipe(ends) == 0);
	CHECK(fstatvfs(ends[0], &vfs) == 0 && fstatvfs(ends[1], &vfs) == 0);
	close(ends[0]);
	close(ends[1]);
	CHECK(unlink("/tmp/files-dd/sub/f") == 0);
	CHECK(rmdir("/tmp/files-dd/sub") == 0 && rmdir("/tmp/files-dd") == 0);
}

static int visited;

static int count_entry(const char *path, const struct stat *st, int type, struct FTW *ftw) {
	(void)path;
	(void)st;
	(void)ftw;
	visited += type == FTW_F ? 1 : type == FTW_D ? 100 : 10000;
	return 0;
}

static int remove_entry(const char *path, const struct stat *st, int type, struct FTW *ftw) {
	(void)st;
	(void)type;
	(void)ftw;
	return remove(path);
}

// Whether the 6 characters at `x` are letters and digits.
static int letters_and_digits(const char *x) {
	for(int i = 0; i < 6; i++)
		if(!isalnum((unsigned char)x[i]))
			return 0;
	return 1;
}

// Temporary files and directories get names no one can guess: two in a
// row differ, and neither is 000000.
static void temporary_files(void) {
	char first[] = "/tmp/files-XXXXXX";
	char second[] = "/tmp/files-XXXXXX";
	int a = mkstemp(first);
	int b = mkstemp(second);
	CHECK(a >= 0 && b >= 0 && strcmp(first, second));
	CHECK(letters_and_digits(first + 11) && strcmp(first + 11, "000000"));
	close(a);
	close(b);
	CHECK(unlink(first) == 0 && unlink(second) == 0);
	char suffixed[] = "/tmp/files-XXXXXX.txt";
	a = mkstemps(suffixed, 4);
	CHECK(a >= 0 && !strcmp(suffixed + 17, ".txt") && letters_and_digits(suffixed + 11));
	close(a);
	CHECK(unlink(suffixed) == 0);
	char bad[] = "/tmp/files-XXXXX";
	CHECK_ERROR(mkstemp(bad), EINVAL);
	char unused[] = "/tmp/files-XXXXXX";
	CHECK(mktemp(unused) == unused && letters_and_digits(unused + 11));
	struct stat st;
	CHECK_ERROR(stat(unused, &st), ENOENT);
	char dir[] = "/tmp/files-XXXXXX";
	CHECK(mkdtemp(dir) == dir && letters_and_digits(dir + 11));
	// A tree to walk: the directory, a file in it, and a directory with a
	// file in it.
	char path[64];
	snprintf(path, sizeof(path), "%s/file", dir);
	a = creat(path, 0644);
	CHECK(a >= 0);
	close(a);
	snprintf(path, sizeof(path), "%s/sub", dir);
	CHECK(mkdir(path, 0755) == 0);
	snprintf(path, sizeof(path), "%s/sub/file", dir);
	a = creat(path, 0644);
	CHECK(a >= 0);
	close(a);
	visited = 0;
	CHECK(nftw(dir, count_entry, 8, FTW_PHYS) == 0 && visited == 202);
	CHECK(nftw(dir, remove_entry, 8, FTW_DEPTH | FTW_PHYS) == 0);
	CHECK_ERROR(stat(dir, &st), ENOENT);
	FILE *file = tmpfile();
	CHECK(file != NULL);
	if(file) {
		CHECK(fputs("scratch", file) >= 0 && fseek(file, 0, SEEK_SET) == 0);
		char text[8] = {0};
		CHECK(fgets(text, sizeof(text), file) && !strcmp(text, "scratch"));
		fclose(file);
	}
}

// Symbolic links (ADR 0081): made and read, followed by the calls that
// take a path but not by those that work on a link itself, `..` after
// one taken from where it led, links that lead nowhere or round in a
// loop, and the links into /system that Spark makes.
static void links(void) {
	CHECK(mkdir("/tmp/links", 0755) == 0);
	CHECK(mkdir("/tmp/links/a", 0755) == 0);
	CHECK(mkdir("/tmp/links/a/b", 0755) == 0);
	int fd = open("/tmp/links/a/b/file", O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0 && write(fd, "linked", 6) == 6);
	close(fd);
	// A relative target goes on from the link's directory.
	CHECK(symlink("a/b", "/tmp/links/rel") == 0);
	CHECK_ERROR(symlink("x", "/tmp/links/rel"), EEXIST);
	struct stat st;
	CHECK(lstat("/tmp/links/rel", &st) == 0 && S_ISLNK(st.st_mode) && st.st_size == 3);
	CHECK(stat("/tmp/links/rel", &st) == 0 && S_ISDIR(st.st_mode));
	char target[16];
	CHECK(readlink("/tmp/links/rel", target, sizeof(target)) == 3 && !memcmp(target, "a/b", 3));
	// readlink cuts the target short to the buffer, with no NUL added.
	CHECK(readlink("/tmp/links/rel", target, 2) == 2 && !memcmp(target, "a/", 2));
	CHECK_ERROR(readlink("/tmp/links/a", target, sizeof(target)), EINVAL);
	CHECK_ERROR(readlink("/tmp/links/none", target, sizeof(target)), ENOENT);
	char text[8] = {0};
	fd = open("/tmp/links/rel/file", O_RDONLY);
	CHECK(fd >= 0 && read(fd, text, sizeof(text)) == 6 && !strcmp(text, "linked"));
	close(fd);
	// An absolute target; `..` after a link goes up from where it led,
	// not back along the path's text.
	CHECK(symlink("/tmp/links/a/b", "/tmp/links/abs") == 0);
	CHECK(stat("/tmp/links/abs/file", &st) == 0 && S_ISREG(st.st_mode) && st.st_size == 6);
	CHECK(stat("/tmp/links/abs/../b/file", &st) == 0 && S_ISREG(st.st_mode));
	CHECK_ERROR(stat("/tmp/links/abs/../rel", &st), ENOENT);
	// realpath and the working directory name where links lead.
	char real[PATH_MAX];
	CHECK(realpath("/tmp/links/rel/../b/./file", real) && !strcmp(real, "/tmp/links/a/b/file"));
	CHECK(realpath("/tmp/links/abs/", real) && !strcmp(real, "/tmp/links/a/b"));
	errno = 0;
	CHECK(realpath("/tmp/links/rel/none", real) == NULL && errno == ENOENT);
	CHECK(chdir("/tmp/links/abs") == 0);
	CHECK(getcwd(real, sizeof(real)) && !strcmp(real, "/tmp/links/a/b"));
	CHECK(chdir("..") == 0 && getcwd(real, sizeof(real)) && !strcmp(real, "/tmp/links/a"));
	CHECK(readlink("../rel", target, sizeof(target)) == 3);
	CHECK(chdir("/") == 0);
	// The last name of a path is followed unless the call says not to,
	// or a slash after it says to all the same.
	CHECK_ERROR(open("/tmp/links/rel", O_RDONLY | O_NOFOLLOW), ELOOP);
	CHECK(fstatat(AT_FDCWD, "/tmp/links/rel", &st, AT_SYMLINK_NOFOLLOW) == 0 && S_ISLNK(st.st_mode));
	CHECK(lstat("/tmp/links/rel/", &st) == 0 && S_ISDIR(st.st_mode));
	struct timespec set[2] = {{.tv_sec = 5}, {.tv_sec = 6}};
	CHECK(utimensat(AT_FDCWD, "/tmp/links/rel", set, AT_SYMLINK_NOFOLLOW) == 0);
	CHECK(lstat("/tmp/links/rel", &st) == 0 && st.st_mtim.tv_sec == 6);
	CHECK(stat("/tmp/links/rel", &st) == 0 && st.st_mtim.tv_sec != 6);
	// A directory lists a link as one.
	DIR *dir = opendir("/tmp/links");
	CHECK(dir != NULL);
	int listed = 0;
	struct dirent *entry;
	while(dir && (entry = readdir(dir)))
		listed += entry->d_type == DT_LNK;
	if(dir)
		closedir(dir);
	CHECK(listed == 2);
	// A link that leads nowhere: O_CREAT through it makes its target,
	// beneath the root for an absolute one, and O_EXCL refuses it.
	CHECK(symlink("made", "/tmp/links/dangling") == 0);
	CHECK_ERROR(stat("/tmp/links/dangling", &st), ENOENT);
	CHECK(lstat("/tmp/links/dangling", &st) == 0 && S_ISLNK(st.st_mode));
	CHECK_ERROR(open("/tmp/links/dangling", O_WRONLY | O_CREAT | O_EXCL, 0644), EEXIST);
	fd = open("/tmp/links/dangling", O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK(stat("/tmp/links/made", &st) == 0 && S_ISREG(st.st_mode));
	CHECK(symlink("/tmp/links/a/made", "/tmp/links/a/dangling") == 0);
	fd = open("/tmp/links/a/dangling", O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK(stat("/tmp/links/a/made", &st) == 0 && S_ISREG(st.st_mode));
	// Links round in a loop.
	CHECK(symlink("loop2", "/tmp/links/loop1") == 0 && symlink("loop1", "/tmp/links/loop2") == 0);
	CHECK_ERROR(stat("/tmp/links/loop1", &st), ELOOP);
	CHECK_ERROR(open("/tmp/links/loop1", O_RDONLY), ELOOP);
	CHECK_ERROR(open("/tmp/links/loop1", O_WRONLY | O_CREAT, 0644), ELOOP);
	// nftw reports links as links with FTW_PHYS: three directories, three
	// files and six links.
	visited = 0;
	CHECK(nftw("/tmp/links", count_entry, 8, FTW_PHYS) == 0 && visited == 60303);
	// Renaming and removing work on a link, never on its target.
	CHECK(rename("/tmp/links/rel", "/tmp/links/moved") == 0);
	CHECK(lstat("/tmp/links/moved", &st) == 0 && S_ISLNK(st.st_mode));
	CHECK(stat("/tmp/links/a/b", &st) == 0 && S_ISDIR(st.st_mode));
	CHECK(unlink("/tmp/links/moved") == 0 && unlink("/tmp/links/abs") == 0);
	CHECK(stat("/tmp/links/a/b/file", &st) == 0);
	// A hard link to a symbolic link is to the link itself, unless
	// followed; nothing new goes in /system.
	CHECK(symlink("a/b/file", "/tmp/links/to-file") == 0);
	CHECK(link("/tmp/links/to-file", "/tmp/links/hard") == 0);
	CHECK(lstat("/tmp/links/hard", &st) == 0 && S_ISLNK(st.st_mode) && st.st_nlink == 2);
	CHECK(linkat(AT_FDCWD, "/tmp/links/to-file", AT_FDCWD, "/tmp/links/followed",
			AT_SYMLINK_FOLLOW) == 0);
	CHECK(lstat("/tmp/links/followed", &st) == 0 && S_ISREG(st.st_mode) && st.st_nlink == 2);
	CHECK_ERROR(linkat(AT_FDCWD, "/tmp/links/to-file", AT_FDCWD, "/tmp/links/x", 0x10000), EINVAL);
	CHECK_ERROR(symlink("x", "/system/new"), EROFS);
	CHECK_ERROR(link("/tmp/links/a/b/file", "/system/new"), EROFS);
	CHECK(nftw("/tmp/links", remove_entry, 8, FTW_DEPTH | FTW_PHYS) == 0);
	CHECK_ERROR(lstat("/tmp/links", &st), ENOENT);
	// Spark's links to /system, for Unix programs and scripts.
	CHECK(lstat("/bin", &st) == 0 && S_ISLNK(st.st_mode));
	CHECK(readlink("/usr", target, sizeof(target)) == 6 && !memcmp(target, "system", 6));
	CHECK(realpath("/usr/share/../bin", real) && !strcmp(real, "/system/commands"));
	CHECK(stat("/etc", &st) == 0 && S_ISDIR(st.st_mode));
	CHECK(stat("/var", &st) == 0 && S_ISDIR(st.st_mode));
	CHECK(realpath("/sbin/.", real) && !strcmp(real, "/system/commands"));
}

// What the link `abs` of /tmp/files-beneath/d, which leads to the
// directory /tmp/files-beneath/t by its absolute path, gives through the
// descriptor `base` of that directory: the directory it leads to, the
// link itself when not followed, and the file in it.
static void leads_to_target(int base) {
	struct stat want, st;
	CHECK(stat("/tmp/files-beneath/t", &want) == 0);
	CHECK(fstatat(base, "abs", &st, 0) == 0 && S_ISDIR(st.st_mode));
	CHECK(st.st_ino == want.st_ino && st.st_dev == want.st_dev);
	CHECK(fstatat(base, "abs", &st, AT_SYMLINK_NOFOLLOW) == 0 && S_ISLNK(st.st_mode));
	int fd = openat(base, "abs/f", O_RDONLY);
	char text[8] = {0};
	CHECK(fd >= 0 && read(fd, text, sizeof(text)) == 6 && !strcmp(text, "beyond"));
	if(fd >= 0)
		close(fd);
}

// A link with an absolute target, met beneath a directory descriptor, goes
// on from the root as on Linux (ADR 0498): the kernel fails the walk with
// EXDEV, since a descriptor's directory is as far as a walk beneath it
// goes, and the C library makes the call again by the directory's path.
static void links_beneath_descriptors(void) {
	CHECK(mkdir("/tmp/files-beneath", 0755) == 0);
	CHECK(mkdir("/tmp/files-beneath/t", 0755) == 0);
	CHECK(mkdir("/tmp/files-beneath/d", 0755) == 0);
	int made = open("/tmp/files-beneath/t/f", O_WRONLY | O_CREAT, 0644);
	CHECK(made >= 0 && write(made, "beyond", 6) == 6);
	close(made);
	CHECK(symlink("/tmp/files-beneath/t", "/tmp/files-beneath/d/abs") == 0);
	CHECK(symlink("/tmp/files-beneath/t", "/tmp/files-beneath/d/abs2") == 0);
	CHECK(symlink("../t", "/tmp/files-beneath/d/up") == 0);
	CHECK(symlink("/tmp/files-beneath/t/made", "/tmp/files-beneath/d/dangling") == 0);

	int base = open("/tmp/files-beneath/d", O_RDONLY | O_DIRECTORY);
	CHECK(base >= 0);
	struct stat st, want;
	CHECK(stat("/tmp/files-beneath/t", &want) == 0);
	leads_to_target(base);
	const char *t = "/tmp/files-beneath/t";
	char target[64];
	CHECK(readlinkat(base, "abs", target, sizeof(target)) == (ssize_t)strlen(t));
	CHECK(!memcmp(target, t, strlen(t)));
	// A link to a path above the directory leaves it the same way.
	CHECK(fstatat(base, "up", &st, 0) == 0 && S_ISDIR(st.st_mode) && st.st_ino == want.st_ino);

	// Each form of descriptor a program has for a directory.
	int copy = dup(base);
	CHECK(copy >= 0);
	if(copy >= 0) {
		leads_to_target(copy);
		close(copy);
	}
	DIR *listing = opendir("/tmp/files-beneath/d");
	CHECK(listing != NULL);
	if(listing) {
		leads_to_target(dirfd(listing));
		closedir(listing);
	}
	pid_t pid = check_fork();
	if(pid == 0) {
		leads_to_target(base);
		check_exit_child();
	}
	CHECK_CHILD(pid);

	// A change made through the link is made to what it leads to.
	CHECK(fchownat(base, "abs", 1000, 100, 0) == 0);
	CHECK(stat("/tmp/files-beneath/t", &st) == 0 && st.st_uid == 1000 && st.st_gid == 100);
	CHECK(lstat("/tmp/files-beneath/d/abs", &st) == 0 && st.st_uid != 1000);
	struct timespec set[2] = {{.tv_sec = 5}, {.tv_sec = 6}};
	CHECK(utimensat(base, "abs/f", set, 0) == 0);
	CHECK(stat("/tmp/files-beneath/t/f", &st) == 0 && st.st_atim.tv_sec == 5);
	CHECK(st.st_mtim.tv_sec == 6);
	CHECK(mkdirat(base, "abs/new", 0755) == 0);
	CHECK(stat("/tmp/files-beneath/t/new", &st) == 0 && S_ISDIR(st.st_mode));
	CHECK(faccessat(base, "abs/f", R_OK, 0) == 0);
	CHECK_ERROR(faccessat(base, "abs/none", F_OK, 0), ENOENT);
	// A link that leads nowhere: O_CREAT through it makes its target.
	CHECK_ERROR(openat(base, "dangling", O_RDONLY), ENOENT);
	int created = openat(base, "dangling", O_WRONLY | O_CREAT, 0644);
	CHECK(created >= 0);
	close(created);
	CHECK(stat("/tmp/files-beneath/t/made", &st) == 0 && S_ISREG(st.st_mode));
	CHECK(lstat("/tmp/files-beneath/d/dangling", &st) == 0 && S_ISLNK(st.st_mode));
	// A link is renamed and removed itself, and its target stays.
	CHECK(renameat(base, "abs2", base, "abs3") == 0);
	CHECK_ERROR(lstat("/tmp/files-beneath/d/abs2", &st), ENOENT);
	CHECK(lstat("/tmp/files-beneath/d/abs3", &st) == 0 && S_ISLNK(st.st_mode));
	CHECK(unlinkat(base, "abs3", 0) == 0);
	CHECK_ERROR(lstat("/tmp/files-beneath/d/abs3", &st), ENOENT);
	CHECK(stat("/tmp/files-beneath/t/f", &st) == 0);

	// The root's own links go on from the root as before, and a path from
	// the working directory goes by the working directory's path.
	CHECK(stat("/bin", &st) == 0 && S_ISDIR(st.st_mode));
	char saved[PATH_MAX];
	CHECK(getcwd(saved, sizeof(saved)) != NULL);
	CHECK(chdir("/tmp/files-beneath/d") == 0);
	CHECK(stat("abs/f", &st) == 0 && S_ISREG(st.st_mode) && st.st_size == 6);
	CHECK(chdir(saved) == 0);

	CHECK(unlinkat(base, "abs", 0) == 0);
	CHECK_ERROR(lstat("/tmp/files-beneath/d/abs", &st), ENOENT);
	CHECK(stat("/tmp/files-beneath/t/f", &st) == 0);
	close(base);
	CHECK(nftw("/tmp/files-beneath", remove_entry, 8, FTW_DEPTH | FTW_PHYS) == 0);
	CHECK_ERROR(lstat("/tmp/files-beneath", &st), ENOENT);
}

// A file's second name, through which it reads and changes, and which
// it outlives; the change time, which a name and times change and
// reading does not.
static void hard_links(void) {
	CHECK(mkdir("/tmp/hard", 0755) == 0 && mkdir("/tmp/hard/sub", 0755) == 0);
	int fd = open("/tmp/hard/a", O_RDWR | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0 && write(fd, "named", 5) == 5);
	struct stat st, other;
	CHECK(fstat(fd, &st) == 0 && st.st_nlink == 1);
	// A directory says 1, as on Linux's Btrfs.
	CHECK(stat("/tmp/hard/sub", &other) == 0 && other.st_nlink == 1);
	struct timespec old[2] = {{.tv_sec = 5}, {.tv_sec = 5}};
	CHECK(futimens(fd, old) == 0 && fstat(fd, &st) == 0);
	time_t before = st.st_ctim.tv_sec;
	CHECK(st.st_mtim.tv_sec == 5 && before >= time(NULL) - 60);
	CHECK(link("/tmp/hard/a", "/tmp/hard/sub/b") == 0);
	CHECK(stat("/tmp/hard/sub/b", &other) == 0 && other.st_ino == st.st_ino);
	CHECK(other.st_dev == st.st_dev && other.st_nlink == 2 && other.st_ctim.tv_sec >= before);
	CHECK(fstat(fd, &st) == 0 && st.st_nlink == 2);
	CHECK_ERROR(link("/tmp/hard/a", "/tmp/hard/sub/b"), EEXIST);
	CHECK_ERROR(link("/tmp/hard/sub", "/tmp/hard/dir"), EPERM);
	CHECK_ERROR(link("/tmp/hard/none", "/tmp/hard/c"), ENOENT);
	CHECK_ERROR(link("/tmp/hard/a", "/tmp/hard/none/c"), ENOENT);
	// Written through one name, read through the other.
	int second = open("/tmp/hard/sub/b", O_WRONLY | O_APPEND);
	CHECK(second >= 0 && write(second, "!", 1) == 1);
	close(second);
	char text[8] = {0};
	CHECK(pread(fd, text, sizeof(text), 0) == 6 && !strcmp(text, "named!"));
	// Reading leaves the change time; renaming a name onto another of
	// the same file does nothing, as POSIX has it.
	CHECK(fstat(fd, &st) == 0);
	CHECK(rename("/tmp/hard/a", "/tmp/hard/sub/b") == 0);
	CHECK(stat("/tmp/hard/a", &other) == 0 && other.st_nlink == 2);
	CHECK(other.st_ctim.tv_sec == st.st_ctim.tv_sec && other.st_ctim.tv_nsec == st.st_ctim.tv_nsec);
	// The file outlives its first name, and then its second.
	CHECK(unlink("/tmp/hard/a") == 0);
	CHECK(stat("/tmp/hard/sub/b", &other) == 0 && other.st_nlink == 1);
	CHECK(other.st_ctim.tv_sec >= st.st_ctim.tv_sec);
	CHECK(unlink("/tmp/hard/sub/b") == 0);
	CHECK(fstat(fd, &st) == 0 && st.st_nlink == 0);
	CHECK(pread(fd, text, sizeof(text), 0) == 6);
	close(fd);
	CHECK(rmdir("/tmp/hard/sub") == 0 && rmdir("/tmp/hard") == 0);
}

// How long each part of the race below lasts, and how many processes look
// the name up meanwhile.
enum { REPLACE_MS = 300, SEEKERS = 3 };

// What the processes of the race share.
struct seekers {
	atomic_int stop;
	// Lookups that found the name, and those that did not.
	atomic_long found, missed;
};

// Looks `name` up, by stat and by open in turn, until told to stop.
static void seek_name(const char *name, struct seekers *all) {
	while(!atomic_load(&all->stop)) {
		struct stat st;
		int there = stat(name, &st) == 0;
		atomic_fetch_add(there ? &all->found : &all->missed, 1);
		int fd = open(name, O_RDONLY);
		atomic_fetch_add(fd >= 0 ? &all->found : &all->missed, 1);
		if(fd >= 0)
			close(fd);
	}
}

// Renames new files, made as `from`, over `name` for a while. Whoever
// looks `name` up meanwhile finds the old file or the new one: a rename
// over a name never leaves a moment without it (POSIX).
static void replace_name(const char *from, const char *name) {
	struct seekers *all = mmap(NULL, sizeof(*all), PROT_READ | PROT_WRITE,
			MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(all != MAP_FAILED);
	if(all == MAP_FAILED)
		return;
	close(open(name, O_WRONLY | O_CREAT, 0644));
	pid_t pids[SEEKERS];
	for(int i = 0; i < SEEKERS; i++) {
		pids[i] = check_fork();
		if(pids[i] == 0) {
			seek_name(name, all);
			check_exit_child();
		}
	}
	int failed = 0;
	long long end = check_now_ns() + REPLACE_MS * 1000000LL;
	while(!failed && check_now_ns() < end) {
		int fd = open(from, O_WRONLY | O_CREAT | O_EXCL, 0644);
		failed = fd < 0 || close(fd) != 0 || rename(from, name) != 0;
	}
	CHECK(!failed);
	atomic_store(&all->stop, 1);
	for(int i = 0; i < SEEKERS; i++)
		CHECK_CHILD(pids[i]);
	CHECK(atomic_load(&all->found) > 0);
	CHECK(atomic_load(&all->missed) == 0);
	munmap(all, sizeof(*all));
	CHECK(unlink(name) == 0);
}

// From the same folder, and from another.
static void replaced_names(void) {
	CHECK(mkdir("/tmp/replaced", 0755) == 0 && mkdir("/tmp/replaced/from", 0755) == 0);
	replace_name("/tmp/replaced/new", "/tmp/replaced/name");
	replace_name("/tmp/replaced/from/new", "/tmp/replaced/name");
	CHECK(rmdir("/tmp/replaced/from") == 0 && rmdir("/tmp/replaced") == 0);
}

// How long one open of the race below may wait, in seconds.
#define RACE_PATIENCE 10

static void race_alarm(int number) {
	(void)number;
}

// Opens the named pipe the way `mode` says, and moves one byte through it
// and then the end of file: the writer writes one byte and closes, the
// reader reads it and then reads 0. Gives 0 if all of it went right.
static int race_side(int mode) {
	alarm(RACE_PATIENCE);
	int fd = open("/tmp/special/fifo", mode);
	alarm(0);
	if(fd < 0)
		return 1;
	char byte;
	int ok = mode == O_WRONLY ? write(fd, "r", 1) == 1
			: read(fd, &byte, 1) == 1 && read(fd, &byte, 1) == 0;
	close(fd);
	return !ok;
}

// A reader and a writer open the same named pipe at once, `rounds` times,
// the child with `child_mode` and this process with the other. A lost
// wakeup would leave one of them in its open for good, which the alarm
// turns into a failed open. The first round that fails ends the race, so
// that a kernel that loses every one does not hold the suite for each.
static void race_opens(int child_mode, int rounds) {
	int mode = child_mode == O_WRONLY ? O_RDONLY : O_WRONLY;
	int before = check_failures;
	for(int i = 0; i < rounds && check_failures == before; i++) {
		pid_t pid = fork();
		CHECK(pid >= 0);
		if(pid < 0)
			return;
		if(pid == 0)
			_exit(race_side(child_mode));
		CHECK(race_side(mode) == 0);
		CHECK_CHILD(pid);
	}
}

// Named pipes: an open to read waits for a writer and one to write for a
// reader, but not with O_NONBLOCK or both ways; the ends share one pipe
// while any is open. Device nodes open the device of Linux's number for
// them, and a socket's name opens nothing.
static void special_files(void) {
	CHECK(mkdir("/tmp/special", 0755) == 0);
	CHECK(mkfifo("/tmp/special/fifo", 0644) == 0);
	CHECK_ERROR(mkfifo("/tmp/special/fifo", 0644), EEXIST);
	struct stat st;
	CHECK(stat("/tmp/special/fifo", &st) == 0 && S_ISFIFO(st.st_mode) && st.st_size == 0);
	// No reader: a writer that will not wait is refused.
	CHECK_ERROR(open("/tmp/special/fifo", O_WRONLY | O_NONBLOCK), ENXIO);
	int reader = open("/tmp/special/fifo", O_RDONLY | O_NONBLOCK);
	CHECK(reader >= 0);
	char byte;
	CHECK(read(reader, &byte, 1) == 0);
	int writer = open("/tmp/special/fifo", O_WRONLY | O_NONBLOCK);
	CHECK(writer >= 0 && write(writer, "p", 1) == 1);
	CHECK(read(reader, &byte, 1) == 1 && byte == 'p');
	close(writer);
	close(reader);
	// A reader and a writer that wait for each other.
	pid_t pid = fork();
	CHECK(pid >= 0);
	if(pid == 0) {
		int out = open("/tmp/special/fifo", O_WRONLY);
		_exit(out >= 0 && write(out, "hi", 2) == 2 ? 0 : 1);
	}
	reader = open("/tmp/special/fifo", O_RDONLY);
	char text[4] = {0};
	CHECK(reader >= 0 && read(reader, text, sizeof(text)) == 2 && !strcmp(text, "hi"));
	CHECK(read(reader, text, 1) == 0);
	close(reader);
	CHECK_CHILD(pid);
	// Opens that race each other, either end first, are not lost; an open
	// that waits too long is ended by SIGALRM, without SA_RESTART.
	struct sigaction alarm_action = {.sa_handler = race_alarm};
	sigemptyset(&alarm_action.sa_mask);
	struct sigaction alarm_old;
	CHECK(sigaction(SIGALRM, &alarm_action, &alarm_old) == 0);
	race_opens(O_WRONLY, 100);
	race_opens(O_RDONLY, 100);
	sigaction(SIGALRM, &alarm_old, NULL);
	// Both ways at once waits for nothing.
	int both = open("/tmp/special/fifo", O_RDWR);
	CHECK(both >= 0 && write(both, "x", 1) == 1 && read(both, &byte, 1) == 1 && byte == 'x');
	close(both);
	CHECK(mknod("/tmp/special/fifo2", S_IFIFO | 0600, 0) == 0);
	CHECK(lstat("/tmp/special/fifo2", &st) == 0 && S_ISFIFO(st.st_mode));
	// Device nodes, by Linux's numbers.
	CHECK(mknod("/tmp/special/null", S_IFCHR | 0666, makedev(1, 3)) == 0);
	CHECK(mknod("/tmp/special/zero", S_IFCHR | 0666, makedev(1, 5)) == 0);
	CHECK(mknod("/tmp/special/other", S_IFCHR | 0666, makedev(250, 70000)) == 0);
	CHECK(mknod("/tmp/special/disk", S_IFBLK | 0600, makedev(259, 0)) == 0);
	CHECK(stat("/tmp/special/null", &st) == 0 && S_ISCHR(st.st_mode));
	CHECK(major(st.st_rdev) == 1 && minor(st.st_rdev) == 3);
	CHECK(stat("/tmp/special/other", &st) == 0 && major(st.st_rdev) == 250);
	CHECK(minor(st.st_rdev) == 70000);
	CHECK(stat("/tmp/special/disk", &st) == 0 && S_ISBLK(st.st_mode));
	int fd = open("/tmp/special/null", O_RDWR);
	CHECK(fd >= 0 && write(fd, "gone", 4) == 4 && read(fd, text, sizeof(text)) == 0);
	close(fd);
	fd = open("/tmp/special/zero", O_RDONLY);
	memset(text, 'x', sizeof(text));
	CHECK(fd >= 0 && read(fd, text, sizeof(text)) == 4 && !memcmp(text, "\0\0\0\0", 4));
	close(fd);
	CHECK_ERROR(open("/tmp/special/other", O_RDONLY), ENXIO);
	CHECK_ERROR(open("/tmp/special/disk", O_RDONLY), ENXIO);
	CHECK(mknod("/tmp/special/file", S_IFREG | 0644, 0) == 0);
	CHECK(stat("/tmp/special/file", &st) == 0 && S_ISREG(st.st_mode) && st.st_size == 0);
	CHECK(mknod("/tmp/special/socket", S_IFSOCK | 0755, 0) == 0);
	CHECK(lstat("/tmp/special/socket", &st) == 0 && S_ISSOCK(st.st_mode));
	CHECK_ERROR(open("/tmp/special/socket", O_RDONLY), ENXIO);
	CHECK_ERROR(mknod("/tmp/special/dir", S_IFDIR | 0755, 0), EPERM);
	CHECK_ERROR(mknod("/tmp/special/bad", 0170000 | 0644, 0), EINVAL);
	CHECK_ERROR(mkfifo("/system/fifo", 0644), EROFS);
	CHECK(nftw("/tmp/special", remove_entry, 8, FTW_DEPTH | FTW_PHYS) == 0);
}

// Whether `opened` is the file that `named` stands for, as far as stat
// can tell: Python's fwalk and rmtree compare an opened descriptor with
// the entry's lstat to guard against a link swapped in between.
static int same_file(const struct stat *opened, const struct stat *named) {
	return opened->st_dev == named->st_dev && opened->st_ino == named->st_ino
			&& opened->st_mode == named->st_mode && opened->st_nlink == named->st_nlink
			&& opened->st_uid == named->st_uid && opened->st_gid == named->st_gid
			&& opened->st_size == named->st_size && opened->st_atim.tv_sec == named->st_atim.tv_sec
			&& opened->st_atim.tv_nsec == named->st_atim.tv_nsec
			&& opened->st_mtim.tv_sec == named->st_mtim.tv_sec
			&& opened->st_mtim.tv_nsec == named->st_mtim.tv_nsec
			&& opened->st_ctim.tv_sec == named->st_ctim.tv_sec
			&& opened->st_ctim.tv_nsec == named->st_ctim.tv_nsec;
}

// A named pipe's end, opened by the path, tells by fstat what lstat of
// the path tells (ADR 0498), whichever end it is, and is no directory.
static void named_pipe_identity(void) {
	CHECK(mkdir("/tmp/files-identity", 0755) == 0);
	CHECK(mkfifo("/tmp/files-identity/fifo", 0640) == 0);
	CHECK(chown("/tmp/files-identity/fifo", 1000, 100) == 0);
	CHECK(link("/tmp/files-identity/fifo", "/tmp/files-identity/second") == 0);
	struct stat named, opened;
	CHECK(lstat("/tmp/files-identity/fifo", &named) == 0 && S_ISFIFO(named.st_mode));
	CHECK(named.st_uid == 1000 && named.st_gid == 100 && named.st_nlink == 2);
	int reader = open("/tmp/files-identity/fifo", O_RDONLY | O_NONBLOCK);
	CHECK(reader >= 0 && fstat(reader, &opened) == 0);
	CHECK(same_file(&opened, &named) && opened.st_size == 0);
	// The other name of the file, and the other end of the pipe.
	int writer = open("/tmp/files-identity/second", O_WRONLY | O_NONBLOCK);
	CHECK(writer >= 0 && fstat(writer, &opened) == 0 && same_file(&opened, &named));
	// What the pipe holds is not the file's size. (Linux counts a write as
	// a change of the file's times, so the path is looked at again.)
	CHECK(write(writer, "abc", 3) == 3);
	CHECK(lstat("/tmp/files-identity/fifo", &named) == 0 && named.st_size == 0);
	CHECK(fstat(reader, &opened) == 0 && same_file(&opened, &named));
	CHECK(fstat(writer, &opened) == 0 && same_file(&opened, &named));
	// A copy of the descriptor has it too, and is not a directory to list.
	int copy = dup(reader);
	CHECK(copy >= 0 && fstat(copy, &opened) == 0 && same_file(&opened, &named));
	errno = 0;
	DIR *listing = fdopendir(copy);
	if(listing) {
		errno = 0;
		CHECK(readdir(listing) == NULL && errno == ENOTDIR);
		closedir(listing);
	} else {
		CHECK(errno == ENOTDIR);
		close(copy);
	}
	close(writer);
	close(reader);
	// An anonymous pipe has no name to be the same as: its ends are one
	// file, and not another pipe's.
	int ends[2], more[2];
	CHECK(pipe(ends) == 0 && pipe(more) == 0);
	struct stat first, second, other;
	CHECK(fstat(ends[0], &first) == 0 && fstat(ends[1], &second) == 0);
	CHECK(fstat(more[0], &other) == 0 && S_ISFIFO(first.st_mode) && first.st_ino == second.st_ino);
	CHECK(first.st_ino != other.st_ino);
	close(ends[0]);
	close(ends[1]);
	close(more[0]);
	close(more[1]);
	CHECK(unlink("/tmp/files-identity/second") == 0);
	CHECK(unlink("/tmp/files-identity/fifo") == 0);
	CHECK(rmdir("/tmp/files-identity") == 0);
}

// Whether descriptor `fd` is the directory `path`.
static int same_dir(int fd, const char *path) {
	struct stat st, want;
	return fstat(fd, &st) == 0 && stat(path, &want) == 0 && st.st_ino == want.st_ino
			&& st.st_dev == want.st_dev;
}

// Whether the working directory is `path`.
static int in_dir(const char *path) {
	char cwd[PATH_MAX];
	return getcwd(cwd, sizeof(cwd)) && !strcmp(cwd, path);
}

// Whether /processes shows `path` as this process's working directory,
// as the C library has the kernel note it (radix-proc(5)).
static int shown_dir(const char *path) {
	char status[64], text[8192], line[PATH_MAX + 16];
	snprintf(status, sizeof(status), "/processes/%d/status", (int)getpid());
	int fd = open(status, O_RDONLY | O_CLOEXEC);
	if(fd < 0)
		return 0;
	size_t len = 0;
	ssize_t got;
	while(len < sizeof(text) - 1 && (got = read(fd, text + len, sizeof(text) - 1 - len)) > 0)
		len += (size_t)got;
	close(fd);
	text[len] = 0;
	snprintf(line, sizeof(line), "\ndirectory: %s\n", path);
	return strstr(text, line) != NULL;
}

// chdir, one call to the kernel (ADR 0800): into a directory by a link
// and by paths with `.`, `..` and doubled slashes, relative and absolute,
// and into the root, which getcwd and /processes then both say; and a
// file, a link to one, a missing path and the empty one, which fail as on
// Linux and leave the working directory where it was.
static void entering(void) {
	char saved[PATH_MAX];
	CHECK(getcwd(saved, sizeof(saved)) != NULL);
	CHECK(mkdir("/tmp/files-enter", 0755) == 0);
	CHECK(mkdir("/tmp/files-enter/a", 0755) == 0);
	CHECK(mkdir("/tmp/files-enter/a/b", 0755) == 0);
	CHECK(symlink("a/b", "/tmp/files-enter/l") == 0);
	int fd = open("/tmp/files-enter/f", O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK(symlink("f", "/tmp/files-enter/to-f") == 0);
	CHECK(chdir("/tmp/files-enter/l") == 0 && in_dir("/tmp/files-enter/a/b"));
	CHECK(shown_dir("/tmp/files-enter/a/b"));
	CHECK(chdir("../..//./a/") == 0 && in_dir("/tmp/files-enter/a"));
	CHECK(shown_dir("/tmp/files-enter/a"));
	CHECK(chdir("b/../../l") == 0 && in_dir("/tmp/files-enter/a/b"));
	CHECK(chdir("/") == 0 && in_dir("/") && shown_dir("/"));
	CHECK(chdir("tmp/files-enter") == 0 && in_dir("/tmp/files-enter"));
	CHECK_ERROR(chdir("f"), ENOTDIR);
	CHECK_ERROR(chdir("to-f"), ENOTDIR);
	CHECK_ERROR(chdir("f/"), ENOTDIR);
	CHECK_ERROR(chdir("a/nowhere"), ENOENT);
	CHECK_ERROR(chdir(""), ENOENT);
	CHECK(in_dir("/tmp/files-enter") && shown_dir("/tmp/files-enter"));
	CHECK(chdir(saved) == 0 && in_dir(saved) && shown_dir(saved));
	CHECK(unlink("/tmp/files-enter/to-f") == 0);
	CHECK(unlink("/tmp/files-enter/f") == 0);
	CHECK(unlink("/tmp/files-enter/l") == 0);
	CHECK(rmdir("/tmp/files-enter/a/b") == 0);
	CHECK(rmdir("/tmp/files-enter/a") == 0);
	CHECK(rmdir("/tmp/files-enter") == 0);
}

// `..` beneath a directory descriptor, and fchdir, which go by the path
// the C library notes for each one (ADR 0089): up from descriptors
// opened beneath others, with O_PATH as tree walks open them, and from a
// link, in a walk up and down that would outgrow a path if each `..`
// were kept, and from a copy.
static void climbing(void) {
	CHECK(mkdir("/tmp/files-up", 0755) == 0);
	CHECK(mkdir("/tmp/files-up/a", 0755) == 0);
	CHECK(mkdir("/tmp/files-up/a/b", 0755) == 0);
	CHECK(mkdir("/tmp/files-up/c", 0755) == 0);
	CHECK(symlink("a/b", "/tmp/files-up/l") == 0);
	int made = open("/tmp/files-up/a/b/f", O_WRONLY | O_CREAT, 0644);
	CHECK(made >= 0);
	close(made);

	int top = open("/tmp/files-up", O_RDONLY | O_DIRECTORY);
	CHECK(top >= 0);
	int a = openat(top, "a", O_PATH | O_DIRECTORY);
	CHECK(a >= 0 && same_dir(a, "/tmp/files-up/a"));
	int b = openat(a, "b", O_RDONLY | O_DIRECTORY);
	CHECK(b >= 0 && same_dir(b, "/tmp/files-up/a/b"));
	int c = openat(b, "../../c", O_RDONLY | O_DIRECTORY);
	CHECK(c >= 0 && same_dir(c, "/tmp/files-up/c"));
	struct stat st;
	CHECK(fstatat(c, "../a/b/f", &st, 0) == 0 && S_ISREG(st.st_mode));
	// `..` from a link is the parent of where it leads.
	int l = openat(top, "l", O_RDONLY | O_DIRECTORY);
	CHECK(l >= 0);
	int up = openat(l, "..", O_RDONLY | O_DIRECTORY);
	CHECK(up >= 0 && same_dir(up, "/tmp/files-up/a"));
	// 2,000 steps up and down, from a copy.
	int walk = dup(b);
	CHECK(walk >= 0);
	for(int i = 0; walk >= 0 && i < 2000; i++) {
		int next = openat(walk, i % 2 ? "b" : "..", O_RDONLY | O_DIRECTORY);
		close(walk);
		walk = next;
	}
	CHECK(walk >= 0 && same_dir(walk, "/tmp/files-up/a/b"));

	char saved[PATH_MAX];
	CHECK(getcwd(saved, sizeof(saved)) != NULL);
	CHECK(fchdir(walk) == 0 && in_dir("/tmp/files-up/a/b"));
	CHECK(fchdir(l) == 0 && in_dir("/tmp/files-up/a/b"));
	CHECK(fchdir(a) == 0 && in_dir("/tmp/files-up/a"));
	CHECK(chdir("..") == 0 && in_dir("/tmp/files-up"));
	int file = openat(b, "f", O_RDONLY);
	CHECK(file >= 0);
	CHECK_ERROR(fchdir(file), ENOTDIR);
	CHECK_ERROR(fchdir(-1), EBADF);
	CHECK(chdir(saved) == 0);

	int fds[] = {top, a, b, c, l, up, walk, file};
	for(size_t i = 0; i < sizeof(fds) / sizeof(fds[0]); i++)
		close(fds[i]);
	CHECK(unlink("/tmp/files-up/a/b/f") == 0 && unlink("/tmp/files-up/l") == 0);
	CHECK(rmdir("/tmp/files-up/a/b") == 0 && rmdir("/tmp/files-up/a") == 0);
	CHECK(rmdir("/tmp/files-up/c") == 0 && rmdir("/tmp/files-up") == 0);
}

// Whether `path`, from the directory `dirfd` (or AT_FDCWD), opens the
// file /tmp/files-forms/f.
static int opens_f(int dirfd, const char *path) {
	struct stat st, want;
	int fd = openat(dirfd, path, O_RDONLY);
	if(fd < 0)
		return 0;
	int same = fstat(fd, &st) == 0 && stat("/tmp/files-forms/f", &want) == 0
			&& st.st_ino == want.st_ino && st.st_dev == want.st_dev;
	close(fd);
	return same;
}

// Each form of path the C library gives the kernel (ADR 0413): most as
// the program wrote them (absolute ones past their slashes, and those
// beneath a directory descriptor or the root as the working directory),
// and the others joined to the working directory's path.
static void path_forms(void) {
	CHECK(mkdir("/tmp/files-forms", 0755) == 0);
	int made = open("/tmp/files-forms/f", O_WRONLY | O_CREAT | O_EXCL, 0644);
	CHECK(made >= 0);
	close(made);

	int root = open("/", O_RDONLY | O_DIRECTORY);
	CHECK(root >= 0 && same_dir(root, "/"));
	int slashes = open("///", O_RDONLY | O_DIRECTORY);
	CHECK(slashes >= 0 && same_dir(slashes, "/"));
	CHECK(opens_f(AT_FDCWD, "/tmp/files-forms/f"));
	CHECK(opens_f(AT_FDCWD, "//tmp///files-forms//f"));

	char saved[PATH_MAX];
	CHECK(getcwd(saved, sizeof(saved)) != NULL);
	CHECK(chdir("/") == 0);
	CHECK(opens_f(AT_FDCWD, "tmp/files-forms/f"));
	CHECK(chdir("/tmp") == 0);
	CHECK(opens_f(AT_FDCWD, "files-forms/./f"));
	CHECK(opens_f(AT_FDCWD, "files-forms/../files-forms/f"));
	CHECK_ERROR(open("files-forms/g", O_RDONLY), ENOENT);
	CHECK(chdir(saved) == 0);

	int dir = open("/tmp/files-forms", O_RDONLY | O_DIRECTORY);
	CHECK(dir >= 0);
	CHECK(opens_f(dir, "f"));
	CHECK(opens_f(dir, "./f"));
	CHECK(opens_f(dir, "../files-forms/f"));
	CHECK(opens_f(root, "tmp/files-forms/f"));
	// An absolute path leaves the descriptor aside.
	CHECK(opens_f(dir, "/tmp/files-forms/f"));
	CHECK_ERROR(openat(dir, "g", O_RDONLY), ENOENT);
	CHECK_ERROR(openat(dir, "", O_RDONLY), ENOENT);

	close(dir);
	close(slashes);
	close(root);
	CHECK(unlink("/tmp/files-forms/f") == 0 && rmdir("/tmp/files-forms") == 0);
}

// Reading into and writing from memory none of whose pages are there yet,
// so that the copies fault: new anonymous memory, and private mappings of
// the very file read or written, whose faults read that file.
static void mapped(void) {
	enum { SIZE = 3 * 4096 };
	static char pattern[SIZE];
	for(int i = 0; i < SIZE; i++)
		pattern[i] = (char)(i % 251);
	int fd = open("/tmp/mapped", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0 && write(fd, pattern, SIZE) == SIZE);
	char *map = mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
	CHECK(map != MAP_FAILED);
	CHECK(pread(fd, map, SIZE, 0) == SIZE && !memcmp(map, pattern, SIZE));
	char *again = mmap(NULL, SIZE, PROT_READ, MAP_PRIVATE, fd, 0);
	CHECK(again != MAP_FAILED);
	CHECK(pwrite(fd, again, SIZE, SIZE) == SIZE);
	char *fresh = mmap(NULL, 2 * SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(fresh != MAP_FAILED);
	CHECK(pread(fd, fresh, 2 * SIZE, 0) == 2 * SIZE);
	CHECK(!memcmp(fresh, pattern, SIZE) && !memcmp(fresh + SIZE, pattern, SIZE));
	// Copies into memory a little past the file's page within a page, and
	// from memory into the file a little past it, go from the end, and
	// make the pages as they go: memory none of whose pages are there yet,
	// 1, 16 and 511 bytes past, and 512, where the copies go forward.
	static const char none[SIZE];
	static const int ahead[] = {1, 16, 511, 512};
	for(size_t i = 0; i < sizeof(ahead) / sizeof(ahead[0]); i++) {
		int flags = MAP_PRIVATE | MAP_ANONYMOUS;
		char *into = mmap(NULL, SIZE + 4096, PROT_READ | PROT_WRITE, flags, -1, 0);
		char *blank = mmap(NULL, SIZE, PROT_READ | PROT_WRITE, flags, -1, 0);
		CHECK(into != MAP_FAILED && blank != MAP_FAILED);
		char *at = into + ahead[i];
		CHECK(pread(fd, at, SIZE, 0) == SIZE && !memcmp(at, pattern, SIZE));
		CHECK(pwrite(fd, blank, SIZE, ahead[i]) == SIZE);
		CHECK(pread(fd, at, SIZE, ahead[i]) == SIZE && !memcmp(at, none, SIZE));
		CHECK(pwrite(fd, fresh, 2 * SIZE, 0) == 2 * SIZE);
		CHECK(!munmap(into, SIZE + 4096) && !munmap(blank, SIZE));
	}
	// New memory reads as zeros, and writes them.
	char *zeros = mmap(NULL, SIZE, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(zeros != MAP_FAILED);
	// A program not given memory.jit has no memory that is writable and
	// executable at once, mapped so or turned so (ADR 0624).
	int rwx = PROT_READ | PROT_WRITE | PROT_EXEC;
	CHECK(mmap(NULL, SIZE, rwx, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) == MAP_FAILED);
	CHECK(mprotect(zeros, SIZE, rwx) != 0);
	CHECK(pwrite(fd, zeros, SIZE, 0) == SIZE);
	CHECK(pread(fd, fresh, SIZE, 0) == SIZE && !memcmp(fresh, zeros, SIZE));
	CHECK(!munmap(map, SIZE) && !munmap(again, SIZE));
	CHECK(!munmap(fresh, 2 * SIZE) && !munmap(zeros, SIZE));
	CHECK(!close(fd) && !unlink("/tmp/mapped"));
}

// A file no one may write by its mode has its pages kept once for every
// program that maps it, and while they are, opening it to write or to cut
// fails with ETXTBSY, as Linux's open of a program that runs does
// (ADR 0658). A file open to write when it is mapped is mapped as a copy
// for each program, and writes open as before. Reading, renaming, linking
// and changing its mode take no writer.
static void busy_while_shared(void) {
	enum { SIZE = 2 * 4096 };
	static char pattern[SIZE];
	for(int i = 0; i < SIZE; i++)
		pattern[i] = (char)(i % 241);
	const char *path = "/tmp/files-busy";
	int fd = open(path, O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0 && write(fd, pattern, SIZE) == SIZE);
	CHECK(fchmod(fd, 0555) == 0);
	// A handle may write it: each mapping is a copy, and writes open.
	char *copy = mmap(NULL, SIZE, PROT_READ, MAP_PRIVATE, fd, 0);
	CHECK(copy != MAP_FAILED && !memcmp(copy, pattern, SIZE));
	int other = open(path, O_WRONLY);
	CHECK(other >= 0 && close(other) == 0);
	CHECK(munmap(copy, SIZE) == 0 && close(fd) == 0);
	// None may: its pages are kept, and writers are refused.
	fd = open(path, O_RDONLY);
	char *map = mmap(NULL, SIZE, PROT_READ, MAP_PRIVATE, fd, 0);
	CHECK(map != MAP_FAILED && !memcmp(map, pattern, SIZE));
	CHECK_ERROR(open(path, O_WRONLY), ETXTBSY);
	CHECK_ERROR(open(path, O_RDWR), ETXTBSY);
	CHECK_ERROR(open(path, O_RDONLY | O_TRUNC), ETXTBSY);
	CHECK_ERROR(truncate(path, 0), ETXTBSY);
	struct stat st;
	CHECK(stat(path, &st) == 0 && st.st_size == SIZE);
	int reader = open(path, O_RDONLY);
	CHECK(reader >= 0 && close(reader) == 0);
	CHECK(rename(path, "/tmp/files-busy-2") == 0);
	CHECK(link("/tmp/files-busy-2", path) == 0);
	CHECK(chmod(path, 0444) == 0);
	CHECK_ERROR(open("/tmp/files-busy-2", O_WRONLY), ETXTBSY);
	// A child keeps the mapping it was forked with, and the file busy.
	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(!memcmp(map, pattern, SIZE));
		CHECK_ERROR(open(path, O_WRONLY), ETXTBSY);
		check_exit_child();
	}
	int status = 0;
	CHECK(pid > 0 && waitpid(pid, &status, 0) == pid);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	// Busy until the last mapping goes.
	char *second = mmap(NULL, 4096, PROT_READ, MAP_PRIVATE, fd, 4096);
	CHECK(second != MAP_FAILED && !memcmp(second, pattern + 4096, 4096));
	CHECK(munmap(map, SIZE) == 0);
	CHECK_ERROR(open(path, O_WRONLY), ETXTBSY);
	CHECK(munmap(second, 4096) == 0);
	other = open(path, O_WRONLY | O_TRUNC);
	CHECK(other >= 0);
	CHECK(fstat(fd, &st) == 0 && st.st_size == 0);
	CHECK(close(other) == 0 && close(fd) == 0);
	CHECK(unlink(path) == 0 && unlink("/tmp/files-busy-2") == 0);
}

// A fault on a file's kept pages maps those around it that are kept
// already, of the aligned run of 16 that holds it (ADR 0799), as Linux
// maps a program's pages from its page cache: a second mapping of a file
// no one may write, read through, takes a fault for each run rather than
// for each page. The last page, which the file fills only in part, is not
// kept, and reads as the file's bytes and then zeros; and a page made
// writable is copied at its first write, leaving the file and the first
// mapping as they were.
static void kept_around(void) {
	enum { PAGE = 4096, PAGES = 64, TAIL = 100, SIZE = PAGES * PAGE + TAIL, LENGTH = (PAGES + 1) * PAGE };
	static char pattern[SIZE];
	for(int i = 0; i < SIZE; i++)
		pattern[i] = (char)(i % 251);
	const char *path = "/tmp/files-around";
	int fd = open(path, O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0 && write(fd, pattern, SIZE) == SIZE);
	CHECK(fchmod(fd, 0555) == 0 && close(fd) == 0);
	fd = open(path, O_RDONLY);
	CHECK(fd >= 0);
	// The first mapping makes and keeps each whole page.
	char *first = mmap(NULL, LENGTH, PROT_READ, MAP_PRIVATE, fd, 0);
	CHECK(first != MAP_FAILED && !memcmp(first, pattern, SIZE));
	char *second = mmap(NULL, LENGTH, PROT_READ, MAP_PRIVATE, fd, 0);
	CHECK(second != MAP_FAILED);
	long before = check_page_faults();
	int sum = 0, expected = 0;
	for(int i = 0; i <= PAGES; i++)
		sum += second[i * PAGE];
	long faults = check_page_faults() - before;
	for(int i = 0; i <= PAGES; i++)
		expected += pattern[i * PAGE];
	printf("%s: %ld faults for %d pages\n", check_name, faults, PAGES + 1);
	// Four runs of 16, or five where the mapping starts inside one; the
	// tail on its own.
	CHECK(before >= 0 && faults >= PAGES / 16 && faults <= PAGES / 16 + 2);
	CHECK(sum == expected && !memcmp(second, pattern, SIZE));
	int zeros = 1;
	for(int i = SIZE; i < LENGTH; i++)
		zeros &= second[i] == 0;
	CHECK(zeros);
	CHECK(mprotect(second + 3 * PAGE, PAGE, PROT_READ | PROT_WRITE) == 0);
	second[3 * PAGE] = (char)~pattern[3 * PAGE];
	CHECK(first[3 * PAGE] == pattern[3 * PAGE]);
	char byte = 0;
	CHECK(pread(fd, &byte, 1, 3 * PAGE) == 1 && byte == pattern[3 * PAGE]);
	CHECK(!memcmp(second + 4 * PAGE, pattern + 4 * PAGE, PAGE));
	CHECK(munmap(first, LENGTH) == 0 && munmap(second, LENGTH) == 0);
	CHECK(close(fd) == 0 && unlink(path) == 0);
}

// A tmpfs charges a file by the pages it holds, as Linux's does: a byte
// written far past the end costs one page and the hole before it none, so
// a sparse file longer than the limit of /tmp fits (CPython's test_io
// writes at 2 GiB); a longer length costs nothing, and a cut gives back
// the pages it takes. A removed file's pages come back at once, so that a
// program that writes a large file and removes it can write another (the
// directory's name map must not keep the node until an RCU grace period
// ends). Checked against Linux 6.18's tmpfs.
static void tmpfs_space(void) {
	struct statvfs before, now;
	CHECK(statvfs("/tmp", &before) == 0 && before.f_frsize == 4096);
	int fd = open("/tmp/space-sparse", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0);
	// Past the limit of /tmp on any machine with less than 8 GiB of
	// memory, the boot test's among them.
	const off_t far = (off_t)4 << 30;
	struct stat st;
	CHECK(pwrite(fd, "x", 1, far) == 1);
	CHECK(fstat(fd, &st) == 0 && st.st_size == far + 1 && st.st_blocks == 8);
	CHECK(statvfs("/tmp", &now) == 0 && now.f_bfree == before.f_bfree - 1);
	CHECK(ftruncate(fd, 2 * far) == 0);
	CHECK(fstat(fd, &st) == 0 && st.st_size == 2 * far && st.st_blocks == 8);
	char byte = 1;
	CHECK(pread(fd, &byte, 1, far - 1) == 1 && byte == 0);
	CHECK(pwrite(fd, "y", 1, 5) == 1 && fstat(fd, &st) == 0 && st.st_blocks == 16);
	CHECK(ftruncate(fd, far) == 0 && fstat(fd, &st) == 0 && st.st_blocks == 8);
	CHECK(statvfs("/tmp", &now) == 0 && now.f_bfree == before.f_bfree - 1);
	CHECK(!close(fd) && !unlink("/tmp/space-sparse"));
	CHECK(statvfs("/tmp", &now) == 0 && now.f_bfree == before.f_bfree);
	static char block[1 << 20];
	memset(block, 'w', sizeof(block));
	fd = open("/tmp/space-dense", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0 && write(fd, block, sizeof(block)) == sizeof(block));
	CHECK(fstat(fd, &st) == 0 && st.st_blocks == sizeof(block) / 512);
	CHECK(statvfs("/tmp", &now) == 0 && now.f_bfree == before.f_bfree - sizeof(block) / 4096);
	CHECK(!close(fd) && !unlink("/tmp/space-dense"));
	CHECK(statvfs("/tmp", &now) == 0 && now.f_bfree == before.f_bfree);
}

// A tmpfs folder of 40,000 entries, more than the 32,768 it once held:
// each is made, and each is removed as soon as it is listed, as rm -r
// does, so that the folder is empty once every one was listed once.
static void large_folder(void) {
	enum { ENTRIES = 40000 };
	CHECK(mkdir("/tmp/files-large", 0755) == 0);
	int made = 0;
	for(; made < ENTRIES; made++) {
		char path[64];
		snprintf(path, sizeof(path), "/tmp/files-large/%05d", made);
		if(mkdir(path, 0755) != 0)
			break;
	}
	CHECK(made == ENTRIES);
	DIR *dir = opendir("/tmp/files-large");
	CHECK(dir != NULL);
	int listed = 0, removed = 0;
	struct dirent *entry;
	while(dir && (entry = readdir(dir))) {
		if(!strcmp(entry->d_name, ".") || !strcmp(entry->d_name, ".."))
			continue;
		listed++;
		removed += unlinkat(dirfd(dir), entry->d_name, AT_REMOVEDIR) == 0;
	}
	if(dir)
		closedir(dir);
	CHECK(listed == made && removed == made);
	CHECK(rmdir("/tmp/files-large") == 0);
}

// A folder in which each name that is listed has another made: the listing
// ends at the names there were when it began (ADR 1454), here one of many
// calls to the kernel, and one from the start again has them all.
static void growing_folder(void) {
	enum { ENTRIES = 500 };
	CHECK(mkdir("/tmp/files-growing", 0755) == 0);
	char path[64];
	for(int i = 0; i < ENTRIES; i++) {
		snprintf(path, sizeof(path), "/tmp/files-growing/%05d", i);
		CHECK(mkdir(path, 0755) == 0);
	}
	DIR *dir = opendir("/tmp/files-growing");
	CHECK(dir != NULL);
	int listed = 0;
	while(dir && listed <= 2 * ENTRIES && readdir(dir)) {
		snprintf(path, sizeof(path), "/tmp/files-growing/new-%05d", listed++);
		CHECK(mkdir(path, 0755) == 0);
	}
	// With `.` and `..`, for which two were made.
	CHECK(listed == ENTRIES + 2);
	if(dir)
		rewinddir(dir);
	int again = 0;
	struct dirent *entry;
	while(dir && (entry = readdir(dir)))
		again += !strcmp(entry->d_name, ".") || !strcmp(entry->d_name, "..") ||
			unlinkat(dirfd(dir), entry->d_name, AT_REMOVEDIR) == 0;
	if(dir)
		closedir(dir);
	CHECK(again == ENTRIES + listed + 2);
	CHECK(rmdir("/tmp/files-growing") == 0);
}

// The folders by their plain names and by Unix's (ADRs 0113 and 0114):
// each Unix name is a link to the folder that holds what it held, and
// the .hidden of the root and of /system list them, so that ls leaves
// them out.
static void folder_names(void) {
	static const char *const links[][2] = {
		{"/bin", "system/commands"},
		{"/dev", "devices"},
		{"/etc", "system/settings"},
		{"/proc", "processes"},
		{"/run", "system/live"},
		{"/sbin", "system/commands"},
		{"/sys", "kernel"},
		{"/usr", "system"},
		{"/var", "system/state"},
		{"/var/run", "../live"},
		{"/system/bin", "commands"},
		{"/system/lib", "libraries"},
		{"/system/share", "resources"},
	};
	char target[64], real[PATH_MAX];
	for(size_t i = 0; i < sizeof(links) / sizeof(links[0]); i++) {
		ssize_t n = readlink(links[i][0], target, sizeof(target));
		CHECK(n == (ssize_t)strlen(links[i][1]) && !memcmp(target, links[i][1], n));
	}
	CHECK(realpath("/dev/null", real) && !strcmp(real, "/devices/null"));
	CHECK(realpath("/var/run", real) && !strcmp(real, "/system/live"));
	CHECK(realpath("/etc/nanorc", real) && !strcmp(real, "/system/settings/nanorc"));
	CHECK(realpath("/usr/lib/ld.so", real) && !strcmp(real, "/system/libraries/ld.so"));
	CHECK(realpath("/usr/share/man", real) && !strcmp(real, "/system/resources/man"));
	struct stat st, want;
	CHECK(stat("/dev/null", &st) == 0 && stat("/devices/null", &want) == 0);
	CHECK(st.st_ino == want.st_ino && st.st_dev == want.st_dev);
	CHECK(access("/proc/mounts", R_OK) == 0 && access("/sys/version", R_OK) == 0);
	char hidden[128] = {0};
	int fd = open("/.hidden", O_RDONLY);
	CHECK(fd >= 0 && read(fd, hidden, sizeof(hidden) - 1) > 0);
	close(fd);
	CHECK(!strcmp(hidden, "bin\ndev\netc\nproc\nrun\nsbin\nsys\nusr\nvar\n"));
	memset(hidden, 0, sizeof(hidden));
	fd = open("/system/.hidden", O_RDONLY);
	CHECK(fd >= 0 && read(fd, hidden, sizeof(hidden) - 1) > 0);
	close(fd);
	CHECK(!strcmp(hidden, "bin\nlib\nshare\n"));
	// The working directory is where the link led.
	CHECK(chdir("/dev") == 0 && in_dir("/devices"));
	CHECK(chdir("/") == 0);
	// Descriptors by Unix's names for them.
	int fds[2];
	CHECK(pipe(fds) == 0);
	snprintf(target, sizeof(target), "/dev/fd/%d", fds[0]);
	CHECK(stat(target, &st) == 0 && S_ISFIFO(st.st_mode));
	CHECK(stat("/dev/stdin", &st) == 0);
	close(fds[0]);
	close(fds[1]);
}

// Descriptors by their names in /devices/fd, and /devices/stdin,
// /devices/stdout and /devices/stderr: opening one copies the descriptor,
// as dup does, so the copy shares its offset, and never with more access
// than it has.
static void named_descriptors(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	char name[32];
	snprintf(name, sizeof(name), "/devices/fd/%d", fds[0]);
	struct stat st;
	CHECK(stat(name, &st) == 0 && S_ISFIFO(st.st_mode));
	CHECK(access(name, R_OK) == 0);
	int reader = open(name, O_RDONLY | O_CLOEXEC);
	CHECK(reader >= 0 && reader != fds[0]);
	CHECK(fcntl(reader, F_GETFD) & FD_CLOEXEC);
	// The reading end cannot be opened for writing.
	CHECK_ERROR(open(name, O_WRONLY), EACCES);
	CHECK(write(fds[1], "piped", 5) == 5);
	char buffer[16] = {0};
	CHECK(read(reader, buffer, sizeof(buffer)) == 5 && !memcmp(buffer, "piped", 5));
	close(reader);
	// What a shell's process substitution does: a child reads the pipe
	// by its name, as `cat /devices/fd/N` would.
	snprintf(name, sizeof(name), "/devices/fd/%d", fds[1]);
	FILE *out = fopen(name, "w");
	CHECK(out != NULL);
	if(out) {
		CHECK(fputs("through stdio\n", out) >= 0);
		CHECK(fclose(out) == 0);
	}
	CHECK(read(fds[0], buffer, sizeof(buffer)) == 14 && !memcmp(buffer, "through stdio\n", 14));
	close(fds[0]);
	close(fds[1]);
	// A file's copy shares the offset: reading on goes on from it.
	int fd = open("/tmp/named", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0 && write(fd, "0123456789", 10) == 10);
	CHECK(lseek(fd, 4, SEEK_SET) == 4);
	snprintf(name, sizeof(name), "/devices/fd/%d", fd);
	// O_TRUNC does nothing, as on the BSDs.
	int copy = open(name, O_RDWR | O_TRUNC);
	CHECK(copy >= 0);
	CHECK(read(copy, buffer, 3) == 3 && !memcmp(buffer, "456", 3));
	CHECK(lseek(fd, 0, SEEK_CUR) == 7);
	CHECK_ERROR(open(name, O_RDONLY | O_CREAT | O_EXCL, 0644), EEXIST);
	CHECK_ERROR(open(name, O_RDONLY | O_DIRECTORY), ENOTDIR);
	close(copy);
	// The standard ones, and relative to /devices.
	int saved = dup(0);
	CHECK(saved >= 0 && dup2(fd, 0) == 0);
	CHECK(lseek(0, 0, SEEK_SET) == 0);
	int in = open("/devices/stdin", O_RDONLY);
	CHECK(in >= 0 && read(in, buffer, 2) == 2 && !memcmp(buffer, "01", 2));
	close(in);
	CHECK(dup2(saved, 0) == 0);
	close(saved);
	CHECK(chdir("/devices") == 0);
	snprintf(name, sizeof(name), "fd/%d", fd);
	CHECK(stat(name, &st) == 0 && S_ISREG(st.st_mode) && st.st_size == 10);
	CHECK(chdir("/") == 0);
	CHECK(stat("/devices/stdout", &st) == 0 && stat("/devices/stderr", &st) == 0);
	// A descriptor that is not open has no name; nor have others there.
	close(fd);
	snprintf(name, sizeof(name), "/devices/fd/%d", fd);
	CHECK_ERROR(open(name, O_RDONLY), ENOENT);
	CHECK_ERROR(stat("/devices/fd/999", &st), ENOENT);
	CHECK_ERROR(stat("/devices/fd/01", &st), ENOENT);
	CHECK_ERROR(stat("/devices/fd/x", &st), ENOENT);
	CHECK(unlink("/tmp/named") == 0);
}

// A path that goes on from the name of a directory's descriptor is one
// beneath the directory, for every call that takes a path, as on Linux:
// what a program that was handed a directory gives to a library that wants
// a path. It leads there after the directory has another name, and to
// nothing beneath a file or by a descriptor that is not open.
static void names_beneath_descriptors(void) {
	CHECK(mkdir("/tmp/handed", 0755) == 0);
	int dir = open("/tmp/handed", O_RDONLY | O_DIRECTORY);
	CHECK(dir >= 0 && rename("/tmp/handed", "/tmp/handed-on") == 0);
	char name[64], to[64], real[PATH_MAX];
	snprintf(name, sizeof(name), "/devices/fd/%d/file", dir);
	int fd = open(name, O_RDWR | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0 && write(fd, "handed", 6) == 6);
	struct stat st;
	CHECK(stat("/tmp/handed-on/file", &st) == 0 && st.st_size == 6);
	CHECK(realpath(name, real) != NULL && !strcmp(real, name));
	snprintf(to, sizeof(to), "/dev/fd/%d//made", dir);
	CHECK(mkdir(to, 0700) == 0 && access(to, X_OK) == 0);
	snprintf(to, sizeof(to), "/dev/fd/%d/made/./other", dir);
	CHECK(rename(name, to) == 0);
	CHECK_ERROR(access(name, F_OK), ENOENT);
	CHECK(stat("/tmp/handed-on/made/other", &st) == 0 && st.st_size == 6);
	CHECK(unlink(to) == 0);
	snprintf(name, sizeof(name), "/devices/fd/%d/", dir);
	for(int time = 0; time < 2; time++) {
		DIR *listed = opendir(name);
		CHECK(listed != NULL);
		int entries = 0;
		while(listed && readdir(listed))
			entries++;
		// `.`, `..` and the directory made.
		CHECK(entries == 3);
		if(listed)
			closedir(listed);
	}
	name[strlen(name) - 1] = 0;
	CHECK(realpath(name, real) != NULL && !strcmp(real, name));
	snprintf(name, sizeof(name), "/devices/fd/%d/made", dir);
	CHECK(rmdir(name) == 0);
	snprintf(name, sizeof(name), "/devices/fd/%d/x", fd);
	CHECK_ERROR(stat(name, &st), ENOTDIR);
	CHECK_ERROR(fstatat(fd, "x", &st, 0), ENOTDIR);
	CHECK_ERROR(openat(fd, "x", O_RDONLY), ENOTDIR);
	close(fd);
	CHECK_ERROR(fstatat(fd, "x", &st, 0), EBADF);
	CHECK_ERROR(stat(name, &st), ENOENT);
	CHECK_ERROR(rename(name, "/tmp/x"), ENOENT);
	CHECK_ERROR(chdir(name), ENOENT);
	CHECK(realpath(name, real) == NULL && errno == ENOENT);
	CHECK_ERROR(getxattr(name, "user.x", real, sizeof(real)), ENOENT);
	// An absolute link in the directory leads where it does by any other
	// path, and another descriptor given beside the path has no part in it.
	CHECK(mkdir("/tmp/aside", 0755) == 0 && symlink("/tmp/aside", "/tmp/handed-on/away") == 0);
	int aside = open("/tmp/aside", O_RDONLY | O_DIRECTORY);
	int again = open("/tmp/handed-on", O_RDONLY | O_DIRECTORY);
	CHECK(aside >= 0 && again >= 0);
	snprintf(name, sizeof(name), "/devices/fd/%d/away/made", again);
	fd = openat(aside, name, O_WRONLY | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0 && close(fd) == 0);
	CHECK(stat(name, &st) == 0);
	CHECK(realpath(name, real) != NULL && !strcmp(real, "/tmp/aside/made"));
	CHECK(unlink("/tmp/aside/made") == 0);
	snprintf(name, sizeof(name), "/devices/fd/%d", again);
	CHECK(chdir(name) == 0 && getcwd(real, sizeof(real)) != NULL);
	CHECK(!strcmp(real, "/tmp/handed-on") && chdir("/") == 0);
	// Where another directory has its path now, it is not entered.
	CHECK(rename("/tmp/handed-on", "/tmp/moved-on") == 0 && mkdir("/tmp/handed-on", 0755) == 0);
	CHECK_ERROR(chdir(name), ENOENT);
	CHECK(rmdir("/tmp/handed-on") == 0 && rename("/tmp/moved-on", "/tmp/handed-on") == 0);
	close(again);
	close(aside);
	CHECK(unlink("/tmp/handed-on/away") == 0 && rmdir("/tmp/aside") == 0);
	close(dir);
	CHECK(rmdir("/tmp/handed-on") == 0);
}

// /kernel/device_changes (ADR 0821): each open of it reads the count of
// the devices' changes once, then nothing until the count moves, and
// poll finds it readable only while a read would give the count.
static void device_changes(void) {
	// A device that changes between the two reads makes the second give
	// a count too: tried again, as nothing changes devices for long.
	int settled = 0;
	for(int try = 0; try < 20 && !settled; try++) {
		int fd = open("/kernel/device_changes", O_RDONLY);
		CHECK(fd >= 0);
		struct pollfd waited = {.fd = fd, .events = POLLIN};
		// A new open has read no count: there is one to read.
		CHECK(poll(&waited, 1, 0) == 1 && (waited.revents & POLLIN));
		char text[32];
		ssize_t got = read(fd, text, sizeof(text));
		CHECK(got >= 2 && text[got - 1] == '\n');
		for(ssize_t i = 0; i + 1 < got; i++)
			CHECK(isdigit((unsigned char)text[i]));
		ssize_t again = read(fd, text, sizeof(text));
		waited.revents = 0;
		int ready = poll(&waited, 1, 0);
		settled = again == 0 && ready == 0;
		if(settled) {
			// It is no file to seek in, and a buffer too small for the
			// count takes none of it.
			CHECK_ERROR(lseek(fd, 0, SEEK_SET), ESPIPE);
			int other = open("/kernel/device_changes", O_RDONLY);
			CHECK(other >= 0);
			CHECK_ERROR(read(other, text, 1), EINVAL);
			CHECK(read(other, text, sizeof(text)) == got);
			close(other);
		}
		close(fd);
	}
	CHECK(settled);
}

// The permission bits and owners of `path` (without following a link
// there) are `mode`, `uid` and `gid`.
static int has(const char *path, mode_t mode, uid_t uid, gid_t gid) {
	struct stat st;
	return lstat(path, &st) == 0 && (st.st_mode & 07777) == mode && st.st_uid == uid
			&& st.st_gid == gid;
}

// Owners, groups and modes (ADR 0213): what is made gets the mode asked
// for less the umask, chmod and chown change them, a chown takes the
// set-user-ID bit away, a set-group-ID directory passes on its group,
// and a symbolic link's mode cannot change.
static void modes(void) {
	mode_t old = umask(022);
	// The trees Spark makes: /tmp for all, the rest root's.
	CHECK(has("/tmp", 01777, 0, 0));
	CHECK(has("/system", 0755, 0, 0));
	CHECK(has("/system/live", 0755, 0, 0));
	CHECK(has("/system/tests/posix/files", 0755, 0, 0));
	CHECK(has("/devices/null", 0666, 0, 0));
	CHECK(mkdir("/tmp/files-m", 0777) == 0 && has("/tmp/files-m", 0755, 0, 0));
	int fd = open("/tmp/files-m/f", O_RDWR | O_CREAT | O_EXCL, 0666);
	CHECK(fd >= 0 && has("/tmp/files-m/f", 0644, 0, 0));
	// The mask is the process's, and counts at once.
	umask(077);
	CHECK(close(open("/tmp/files-m/p", O_WRONLY | O_CREAT | O_EXCL, 0666)) == 0);
	CHECK(has("/tmp/files-m/p", 0600, 0, 0));
	umask(022);
	// A file that is there keeps its mode, whatever open asks.
	CHECK(close(open("/tmp/files-m/p", O_WRONLY | O_CREAT, 0777)) == 0);
	CHECK(has("/tmp/files-m/p", 0600, 0, 0));
	CHECK(mkfifo("/tmp/files-m/fifo", 0666) == 0 && has("/tmp/files-m/fifo", 0644, 0, 0));
	CHECK(mknod("/tmp/files-m/node", S_IFREG | 0640, 0) == 0);
	CHECK(has("/tmp/files-m/node", 0640, 0, 0));

	// chmod, fchmod and fchmodat; bits past 07777 are dropped.
	CHECK(chmod("/tmp/files-m/f", 04755) == 0 && has("/tmp/files-m/f", 04755, 0, 0));
	CHECK(fchmod(fd, 0600) == 0 && has("/tmp/files-m/f", 0600, 0, 0));
	CHECK(fchmodat(AT_FDCWD, "/tmp/files-m/f", 0640, 0) == 0);
	CHECK(has("/tmp/files-m/f", 0640, 0, 0));
	CHECK(chmod("/tmp/files-m/f", S_IFREG | 0644) == 0 && has("/tmp/files-m/f", 0644, 0, 0));
	// fchmod and fchown take a descriptor open to read, and none that
	// only names the file.
	int read_only = open("/tmp/files-m/f", O_RDONLY);
	CHECK(read_only >= 0);
	CHECK(fchmod(read_only, 0600) == 0 && has("/tmp/files-m/f", 0600, 0, 0));
	CHECK(fchown(read_only, 1000, 100) == 0 && has("/tmp/files-m/f", 0600, 1000, 100));
	CHECK(fchown(read_only, 0, 0) == 0 && fchmod(read_only, 0644) == 0);
	close(read_only);
	int named = open("/tmp/files-m/f", O_PATH);
	CHECK(named >= 0);
	CHECK(fchmod(named, 0600) == -1 && has("/tmp/files-m/f", 0644, 0, 0));
	close(named);

	// chown, with -1 leaving one; a chown takes the set-user-ID bit away,
	// and the set-group-ID bit of a file its group may run, as Linux does,
	// even when nothing else changes.
	CHECK(chmod("/tmp/files-m/f", 06755) == 0);
	CHECK(chown("/tmp/files-m/f", 1000, 100) == 0 && has("/tmp/files-m/f", 0755, 1000, 100));
	CHECK(chown("/tmp/files-m/f", -1, 0) == 0 && has("/tmp/files-m/f", 0755, 1000, 0));
	CHECK(fchown(fd, 0, -1) == 0 && has("/tmp/files-m/f", 0755, 0, 0));
	CHECK(chmod("/tmp/files-m/f", 04755) == 0 && chown("/tmp/files-m/f", -1, -1) == 0);
	CHECK(has("/tmp/files-m/f", 0755, 0, 0));
	CHECK(chmod("/tmp/files-m/f", 02640) == 0 && chown("/tmp/files-m/f", -1, -1) == 0);
	CHECK(has("/tmp/files-m/f", 02640, 0, 0));
	close(fd);

	// A set-group-ID directory keeps its bits through a chown, and passes
	// its group on to what is made in it, and the bit to directories;
	// mkdir takes no set-ID bit from its mode.
	CHECK(chmod("/tmp/files-m", 02775) == 0 && chown("/tmp/files-m", -1, 100) == 0);
	CHECK(has("/tmp/files-m", 02775, 0, 100));
	CHECK(close(open("/tmp/files-m/g", O_WRONLY | O_CREAT, 0644)) == 0);
	CHECK(has("/tmp/files-m/g", 0644, 0, 100));
	CHECK(mkdir("/tmp/files-m/sub", 04777) == 0 && has("/tmp/files-m/sub", 02755, 0, 100));
	CHECK(rmdir("/tmp/files-m/sub") == 0);
	CHECK(chmod("/tmp/files-m", 0755) == 0 && chown("/tmp/files-m", -1, 0) == 0);

	// A symbolic link is 0777; lchown changes it and chown its target,
	// and its own mode cannot change.
	CHECK(symlink("f", "/tmp/files-m/l") == 0 && has("/tmp/files-m/l", 0777, 0, 0));
	CHECK(lchown("/tmp/files-m/l", 1000, -1) == 0 && has("/tmp/files-m/l", 0777, 1000, 0));
	CHECK(has("/tmp/files-m/f", 02640, 0, 0));
	CHECK(chown("/tmp/files-m/l", 1000, -1) == 0 && has("/tmp/files-m/f", 02640, 1000, 0));
	CHECK_ERROR(fchmodat(AT_FDCWD, "/tmp/files-m/l", 0600, AT_SYMLINK_NOFOLLOW), EOPNOTSUPP);
	CHECK(chmod("/tmp/files-m/l", 0600) == 0 && has("/tmp/files-m/f", 0600, 1000, 0));
	CHECK_ERROR(fchmodat(AT_FDCWD, "/tmp/files-m/f", 0600, 0x4000), EINVAL);

	// What cannot change: a read-only filesystem, and a missing file.
	CHECK_ERROR(chmod("/system/tests/posix/files", 0700), EROFS);
	CHECK_ERROR(chown("/system/tests/posix/files", 1000, -1), EROFS);
	CHECK_ERROR(chmod("/tmp/files-m/nowhere", 0600), ENOENT);
	static const char *const MADE[] = {"f", "p", "fifo", "node", "g", "l"};
	for(size_t i = 0; i < sizeof(MADE) / sizeof(MADE[0]); i++) {
		char path[64];
		snprintf(path, sizeof(path), "/tmp/files-m/%s", MADE[i]);
		CHECK(unlink(path) == 0);
	}
	CHECK(rmdir("/tmp/files-m") == 0);
	umask(old);
}

// An access list's attribute value, in Linux's posix_acl_xattr form, of
// `count` entries of tag, permissions and number, into `out`; returns
// its length.
static size_t acl_value(uint8_t *out, int count, const uint32_t (*entries)[3]) {
	const uint32_t version = 2;
	memcpy(out, &version, 4);
	for(int i = 0; i < count; i++) {
		uint16_t tag = (uint16_t)entries[i][0];
		uint16_t perm = (uint16_t)entries[i][1];
		memcpy(out + 4 + i * 8, &tag, 2);
		memcpy(out + 4 + i * 8 + 2, &perm, 2);
		memcpy(out + 4 + i * 8 + 4, &entries[i][2], 4);
	}
	return 4 + (size_t)count * 8;
}

// Linux's tags, and the number of an entry that names no one.
enum { USER_OBJ = 1, USER = 2, GROUP_OBJ = 4, GROUP = 8, MASK = 0x10, OTHER = 0x20 };
#define NO_ID UINT32_MAX

// Extended attributes and access lists (ADR 0256), on the tmpfs, as
// root: `user.` names on files and directories, with XATTR_CREATE and
// XATTR_REPLACE, the size alone for an empty buffer and ERANGE for one
// too short; `trusted.` names, root's; an access list, which sets the
// mode, and a directory's default list, which what is made in it takes,
// the umask left out; and what each refuses, with Linux's errors.
static void attributes(void) {
	int fd = open("/tmp/files-x", O_RDWR | O_CREAT | O_EXCL, 0644);
	CHECK(fd >= 0);
	CHECK(setxattr("/tmp/files-x", "user.origin", "wonderland", 10, 0) == 0);
	char value[64] = {0};
	CHECK(getxattr("/tmp/files-x", "user.origin", value, sizeof(value)) == 10);
	CHECK(!memcmp(value, "wonderland", 10));
	CHECK(getxattr("/tmp/files-x", "user.origin", NULL, 0) == 10);
	CHECK_ERROR(getxattr("/tmp/files-x", "user.origin", value, 4), ERANGE);
	CHECK_ERROR(getxattr("/tmp/files-x", "user.none", value, sizeof(value)), ENODATA);
	CHECK_ERROR(setxattr("/tmp/files-x", "user.origin", "x", 1, XATTR_CREATE), EEXIST);
	CHECK_ERROR(setxattr("/tmp/files-x", "user.none", "x", 1, XATTR_REPLACE), ENODATA);
	CHECK(setxattr("/tmp/files-x", "user.origin", "looking glass", 13, XATTR_REPLACE) == 0);
	CHECK(fsetxattr(fd, "user.empty", "", 0, XATTR_CREATE) == 0);
	CHECK(fgetxattr(fd, "user.empty", value, sizeof(value)) == 0);
	// Listed with a NUL after each.
	char names[256];
	ssize_t n = listxattr("/tmp/files-x", names, sizeof(names));
	CHECK(n == (ssize_t)(sizeof("user.origin") + sizeof("user.empty")));
	CHECK(flistxattr(fd, NULL, 0) == n);
	CHECK_ERROR(listxattr("/tmp/files-x", names, 3), ERANGE);
	int seen = 0;
	for(char *p = names; n > 0 && p < names + n; p += strlen(p) + 1)
		seen += !strcmp(p, "user.origin") + !strcmp(p, "user.empty");
	CHECK(seen == 2);
	CHECK(fremovexattr(fd, "user.empty") == 0);
	CHECK_ERROR(removexattr("/tmp/files-x", "user.empty"), ENODATA);
	// Names of no namespace, with nothing after it, or too long; flags
	// setxattr has not; a value past XATTR_SIZE_MAX.
	CHECK_ERROR(setxattr("/tmp/files-x", "other.name", "x", 1, 0), EOPNOTSUPP);
	CHECK_ERROR(setxattr("/tmp/files-x", "user.", "x", 1, 0), EINVAL);
	char long_name[300];
	memset(long_name, 'a', sizeof(long_name) - 1);
	memcpy(long_name, "user.", 5);
	long_name[sizeof(long_name) - 1] = 0;
	CHECK_ERROR(setxattr("/tmp/files-x", long_name, "x", 1, 0), ERANGE);
	CHECK_ERROR(setxattr("/tmp/files-x", "user.flags", "x", 1, 4), EINVAL);
	static char big[65537];
	CHECK_ERROR(setxattr("/tmp/files-x", "user.big", big, sizeof(big), 0), E2BIG);
	// `user.` names are files' and directories': a link has none, and
	// the calls without l follow it.
	CHECK(symlink("files-x", "/tmp/files-xl") == 0);
	CHECK_ERROR(lgetxattr("/tmp/files-xl", "user.origin", value, sizeof(value)), ENODATA);
	CHECK_ERROR(lsetxattr("/tmp/files-xl", "user.origin", "x", 1, 0), EPERM);
	CHECK(getxattr("/tmp/files-xl", "user.origin", value, sizeof(value)) == 13);
	// `trusted.` names are root's, on anything.
	CHECK(lsetxattr("/tmp/files-xl", "trusted.mark", "1", 1, 0) == 0);
	CHECK(lgetxattr("/tmp/files-xl", "trusted.mark", value, sizeof(value)) == 1);
	CHECK(llistxattr("/tmp/files-xl", names, sizeof(names)) == (ssize_t)sizeof("trusted.mark"));
	CHECK(lremovexattr("/tmp/files-xl", "trusted.mark") == 0);

	// An access list sets the mode's permission bits: the owner's, the
	// mask's for the group's, and the others'.
	static const uint32_t BOB[][3] = {
			{USER_OBJ, 6, NO_ID}, {USER, 7, 1001}, {GROUP_OBJ, 4, NO_ID},
			{MASK, 5, NO_ID}, {OTHER, 0, NO_ID}};
	uint8_t acl[64];
	size_t len = acl_value(acl, 5, BOB);
	CHECK(setxattr("/tmp/files-x", "system.posix_acl_access", acl, len, 0) == 0);
	struct stat st;
	CHECK(stat("/tmp/files-x", &st) == 0 && (st.st_mode & 07777) == 0650);
	// chmod sets the list's owner, mask and others, as it reads back.
	CHECK(fchmod(fd, 0640) == 0);
	uint8_t back[64];
	CHECK(getxattr("/tmp/files-x", "system.posix_acl_access", back, sizeof(back)) == (ssize_t)len);
	CHECK(back[4 + 3 * 8] == MASK && back[4 + 3 * 8 + 2] == 4);
	CHECK(back[4 + 1 * 8] == USER && back[4 + 1 * 8 + 2] == 7);
	// One the mode says all of is not kept; one out of order is refused.
	static const uint32_t PLAIN[][3] = {{USER_OBJ, 6, NO_ID}, {GROUP_OBJ, 4, NO_ID}, {OTHER, 4, NO_ID}};
	len = acl_value(acl, 3, PLAIN);
	CHECK(setxattr("/tmp/files-x", "system.posix_acl_access", acl, len, 0) == 0);
	CHECK_ERROR(getxattr("/tmp/files-x", "system.posix_acl_access", back, sizeof(back)), ENODATA);
	CHECK(stat("/tmp/files-x", &st) == 0 && (st.st_mode & 07777) == 0644);
	static const uint32_t BACKWARDS[][3] = {{OTHER, 4, NO_ID}, {USER_OBJ, 6, NO_ID}, {GROUP_OBJ, 4, NO_ID}};
	len = acl_value(acl, 3, BACKWARDS);
	CHECK_ERROR(setxattr("/tmp/files-x", "system.posix_acl_access", acl, len, 0), EINVAL);
	CHECK_ERROR(lsetxattr("/tmp/files-xl", "system.posix_acl_access", acl, len, 0), EOPNOTSUPP);

	// A default list is a directory's: what is made in it takes it, and
	// it decides the mode, not the umask.
	CHECK(mkdir("/tmp/files-xd", 0755) == 0);
	static const uint32_t SHARED[][3] = {
			{USER_OBJ, 7, NO_ID}, {USER, 6, 1001}, {GROUP_OBJ, 5, NO_ID},
			{MASK, 7, NO_ID}, {OTHER, 0, NO_ID}};
	len = acl_value(acl, 5, SHARED);
	CHECK_ERROR(setxattr("/tmp/files-x", "system.posix_acl_default", acl, len, 0), EACCES);
	CHECK(setxattr("/tmp/files-xd", "system.posix_acl_default", acl, len, 0) == 0);
	CHECK(getxattr("/tmp/files-xd", "system.posix_acl_default", back, sizeof(back)) == (ssize_t)len);
	mode_t old = umask(077);
	int made = open("/tmp/files-xd/f", O_RDWR | O_CREAT | O_EXCL, 0666);
	CHECK(made >= 0);
	CHECK(mkdir("/tmp/files-xd/sub", 0777) == 0);
	umask(old);
	CHECK(fstat(made, &st) == 0 && (st.st_mode & 07777) == 0660);
	CHECK(fgetxattr(made, "system.posix_acl_access", back, sizeof(back)) == (ssize_t)len);
	CHECK(back[4 + 1 * 8] == USER && back[4 + 1 * 8 + 2] == 6);
	CHECK(stat("/tmp/files-xd/sub", &st) == 0 && (st.st_mode & 07777) == 0770);
	CHECK(getxattr("/tmp/files-xd/sub", "system.posix_acl_default", back, sizeof(back)) == (ssize_t)len);
	close(made);
	close(fd);
	CHECK(unlink("/tmp/files-xd/f") == 0);
	CHECK(rmdir("/tmp/files-xd/sub") == 0);
	CHECK(rmdir("/tmp/files-xd") == 0);
	CHECK(unlink("/tmp/files-xl") == 0);
	CHECK(unlink("/tmp/files-x") == 0);
}

// What open, truncation, preallocation and scattered reads and writes
// refuse, with the errors Linux 6.8 gives.
static void refusals(void) {
	CHECK(mkdir("/tmp/files-r", 0755) == 0);
	// Open neither makes nor cuts a directory, and makes none with
	// O_DIRECTORY (Linux 6.4 and later).
	CHECK_ERROR(open("/tmp/files-r", O_RDONLY | O_CREAT, 0644), EISDIR);
	CHECK_ERROR(open("/tmp/files-r", O_RDONLY | O_TRUNC), EISDIR);
	CHECK_ERROR(open("/tmp/files-r", O_RDONLY | O_CREAT | O_DIRECTORY, 0755), EINVAL);
	CHECK_ERROR(open("/tmp/files-r/new", O_RDONLY | O_CREAT | O_DIRECTORY, 0755), EINVAL);
	CHECK_ERROR(access("/tmp/files-r/new", F_OK), ENOENT);
	int fd = open("/tmp/files-r/f", O_RDWR | O_CREAT | O_TRUNC, 0644);
	int read_only = open("/tmp/files-r/f", O_RDONLY);
	CHECK(fd >= 0 && read_only >= 0);
	CHECK_ERROR(ftruncate(fd, -1), EINVAL);
	CHECK_ERROR(truncate("/tmp/files-r/f", -1), EINVAL);
	CHECK_ERROR(ftruncate(read_only, 0), EINVAL);
	// posix_fallocate returns its error.
	CHECK(posix_fallocate(fd, -1, 10) == EINVAL);
	CHECK(posix_fallocate(fd, 0, 0) == EINVAL);
	CHECK(posix_fallocate(fd, 0, -5) == EINVAL);
	CHECK(posix_fallocate(read_only, 0, 10) == EBADF);
	CHECK(posix_fallocate(fd, 1, INT64_MAX) == EFBIG);
	int ends[2];
	CHECK(pipe(ends) == 0);
	CHECK(posix_fallocate(ends[0], 0, 10) == EBADF);
	CHECK(posix_fallocate(ends[1], 0, 10) == ESPIPE);
	close(ends[0]);
	close(ends[1]);
	int dir = open("/tmp/files-r", O_RDONLY);
	CHECK(posix_fallocate(dir, 0, 10) == EBADF);
	close(dir);
	struct stat st;
	CHECK(posix_fallocate(fd, 0, 100) == 0 && fstat(fd, &st) == 0 && st.st_size == 100);
	CHECK(posix_fallocate(fd, 10, 20) == 0 && fstat(fd, &st) == 0 && st.st_size == 100);
	// truncate cuts a regular file by its name, and nothing else: a
	// directory is EISDIR and a named pipe EINVAL, as on Linux.
	CHECK(truncate("/tmp/files-r/f", 1) == 0 && fstat(fd, &st) == 0 && st.st_size == 1);
	CHECK_ERROR(truncate("/tmp/files-r", 0), EISDIR);
	CHECK_ERROR(truncate("/tmp/files-r/none", 0), ENOENT);
	CHECK(mkfifo("/tmp/files-r/fifo", 0644) == 0);
	CHECK_ERROR(truncate("/tmp/files-r/fifo", 0), EINVAL);
	CHECK(unlink("/tmp/files-r/fifo") == 0);
	// More vectors than IOV_MAX, or fewer than none; a sum past
	// SSIZE_MAX fails rather than overrunning anything.
	static struct iovec many[IOV_MAX + 1];
	char byte;
	for(int i = 0; i <= IOV_MAX; i++)
		many[i] = (struct iovec){&byte, 1};
	CHECK_ERROR(readv(fd, many, IOV_MAX + 1), EINVAL);
	CHECK_ERROR(writev(fd, many, IOV_MAX + 1), EINVAL);
	CHECK_ERROR(readv(fd, many, -1), EINVAL);
	char small[4];
	struct iovec huge[2] = {{small, SSIZE_MAX}, {small, SSIZE_MAX}};
	errno = 0;
	CHECK(readv(fd, huge, 2) == -1 && (errno == EINVAL || errno == EFAULT));
	errno = 0;
	CHECK(writev(fd, huge, 2) == -1 && (errno == EINVAL || errno == EFAULT));
	close(read_only);
	close(fd);
	// statvfs of a file tells of its filesystem (and of a named pipe it
	// would not wait for a writer, but Radix has none yet).
	struct statvfs vfs;
	CHECK(statvfs("/tmp/files-r/f", &vfs) == 0 && vfs.f_bsize > 0);
	CHECK(unlink("/tmp/files-r/f") == 0);
	CHECK(rmdir("/tmp/files-r") == 0);
}

// A path that ends in a slash names a directory, and an open that makes
// the name it ends in has none to make: EISDIR before anything is looked
// up, whether or not the name is there (ADR 0498), as on Linux. A path
// that ends in a slash, `/.` or `/..` after a file is not a directory
// (ADR 0352).
static void trailing_slashes(void) {
	CHECK(mkdir("/tmp/files-slash", 0755) == 0);
	CHECK(mkdir("/tmp/files-slash/dir", 0755) == 0);
	int fd = open("/tmp/files-slash/file", O_WRONLY | O_CREAT, 0644);
	CHECK(fd >= 0);
	close(fd);
	CHECK_ERROR(open("/tmp/files-slash/none/", O_CREAT | O_WRONLY, 0644), EISDIR);
	CHECK_ERROR(access("/tmp/files-slash/none", F_OK), ENOENT);
	CHECK_ERROR(open("/tmp/files-slash/file/", O_CREAT | O_WRONLY, 0644), EISDIR);
	CHECK_ERROR(open("/tmp/files-slash/dir/", O_CREAT | O_RDONLY, 0644), EISDIR);
	CHECK_ERROR(open("/tmp/files-slash/none//", O_CREAT | O_WRONLY | O_EXCL, 0644), EISDIR);
	CHECK_ERROR(access("/tmp/files-slash/none", F_OK), ENOENT);
	// Beneath a directory descriptor, and with creat.
	int base = open("/tmp/files-slash", O_RDONLY | O_DIRECTORY);
	CHECK(base >= 0);
	CHECK_ERROR(openat(base, "none/", O_CREAT | O_WRONLY, 0644), EISDIR);
	CHECK_ERROR(openat(base, "file/", O_CREAT | O_WRONLY, 0644), EISDIR);
	CHECK_ERROR(creat("/tmp/files-slash/none/", 0644), EISDIR);
	CHECK_ERROR(faccessat(base, "none", F_OK, 0), ENOENT);
	close(base);
	// Without O_CREAT the slash changes nothing: a directory opens through
	// it, and a name that is not there is not found.
	fd = open("/tmp/files-slash/dir/", O_RDONLY);
	CHECK(fd >= 0);
	close(fd);
	CHECK_ERROR(open("/tmp/files-slash/none/", O_RDONLY), ENOENT);
	// A file, or a link to one, with a slash, `/.` or `/..` after it is
	// not a directory to any call, and a link with a slash after it is the
	// directory it leads to, never the link (ADR 0352).
	CHECK(symlink("file", "/tmp/files-slash/to-file") == 0);
	CHECK(symlink("dir", "/tmp/files-slash/to-dir") == 0);
	struct stat st;
	CHECK_ERROR(stat("/tmp/files-slash/file/", &st), ENOTDIR);
	CHECK_ERROR(stat("/tmp/files-slash/file/.", &st), ENOTDIR);
	CHECK_ERROR(stat("/tmp/files-slash/file/..", &st), ENOTDIR);
	CHECK_ERROR(lstat("/tmp/files-slash/to-file/", &st), ENOTDIR);
	CHECK_ERROR(open("/tmp/files-slash/file/", O_RDONLY), ENOTDIR);
	CHECK_ERROR(access("/tmp/files-slash/to-file/", F_OK), ENOTDIR);
	CHECK_ERROR(chmod("/tmp/files-slash/file/", 0600), ENOTDIR);
	CHECK_ERROR(unlink("/tmp/files-slash/file/"), ENOTDIR);
	CHECK_ERROR(rmdir("/tmp/files-slash/to-dir/"), ENOTDIR);
	CHECK_ERROR(rename("/tmp/files-slash/file/", "/tmp/files-slash/moved"), ENOTDIR);
	CHECK_ERROR(rename("/tmp/files-slash/file", "/tmp/files-slash/moved/"), ENOTDIR);
	CHECK_ERROR(link("/tmp/files-slash/file/", "/tmp/files-slash/other"), ENOTDIR);
	// A new name with a slash after it asks for a directory, which only
	// mkdir makes.
	CHECK_ERROR(link("/tmp/files-slash/file", "/tmp/files-slash/other/"), ENOENT);
	CHECK_ERROR(symlink("file", "/tmp/files-slash/other/"), ENOENT);
	CHECK(lstat("/tmp/files-slash/to-dir", &st) == 0 && S_ISLNK(st.st_mode));
	CHECK(stat("/tmp/files-slash/file", &st) == 0 && S_ISREG(st.st_mode));
	CHECK_ERROR(access("/tmp/files-slash/moved", F_OK), ENOENT);
	CHECK_ERROR(access("/tmp/files-slash/other", F_OK), ENOENT);
	CHECK(rename("/tmp/files-slash/dir/", "/tmp/files-slash/moved/") == 0);
	CHECK(rename("/tmp/files-slash/moved", "/tmp/files-slash/dir") == 0);
	// mkdir of `.`, or of a path that ends in `/.` or `/..`, finds the
	// directory that is there, as `mkdir -p` expects: EEXIST.
	base = open("/tmp/files-slash", O_RDONLY | O_DIRECTORY);
	CHECK(base >= 0);
	CHECK_ERROR(mkdirat(base, ".", 0755), EEXIST);
	CHECK_ERROR(mkdirat(base, "./", 0755), EEXIST);
	CHECK_ERROR(mkdir("/tmp/files-slash/dir/.", 0755), EEXIST);
	CHECK_ERROR(mkdir("/tmp/files-slash/dir/..", 0755), EEXIST);
	CHECK_ERROR(mkdir("/tmp/files-slash/file/.", 0755), ENOTDIR);
	CHECK_ERROR(mkdir("/tmp/files-slash/none/.", 0755), ENOENT);
	close(base);
	CHECK(unlink("/tmp/files-slash/to-file") == 0 && unlink("/tmp/files-slash/to-dir") == 0);
	CHECK(unlink("/tmp/files-slash/file") == 0);
	CHECK(rmdir("/tmp/files-slash/dir") == 0 && rmdir("/tmp/files-slash") == 0);
}

// The owner of a description, which F_SETOWN and F_SETOWN_EX name and
// F_GETOWN and F_GETOWN_EX tell. It is kept for programs to read back; no
// signal is sent to it.
static void owners(void) {
	int fd = open("/tmp/files-owner", O_RDWR | O_CREAT | O_TRUNC, 0600);
	CHECK(fd >= 0);
	struct f_owner_ex owner = {-1, -1};
	CHECK(fcntl(fd, F_GETOWN) == 0);
	CHECK(fcntl(fd, F_GETOWN_EX, &owner) == 0 && owner.type == F_OWNER_TID && owner.pid == 0);
	// A process: the one description, whichever descriptor says so.
	CHECK(fcntl(fd, F_SETOWN, getpid()) == 0);
	CHECK(fcntl(fd, F_GETOWN) == getpid());
	CHECK(fcntl(fd, F_GETOWN_EX, &owner) == 0);
	CHECK(owner.type == F_OWNER_PID && owner.pid == getpid());
	int copy = dup(fd);
	CHECK(copy >= 0 && fcntl(copy, F_GETOWN) == getpid());
	int other = open("/tmp/files-owner", O_RDONLY);
	CHECK(other >= 0 && fcntl(other, F_GETOWN) == 0);
	close(other);
	close(copy);
	// A process group is given by its number made negative.
	CHECK(fcntl(fd, F_SETOWN, -getpgrp()) == 0);
	CHECK(fcntl(fd, F_GETOWN) == -getpgrp());
	CHECK(fcntl(fd, F_GETOWN_EX, &owner) == 0);
	CHECK(owner.type == F_OWNER_PGRP && owner.pid == getpgrp());
	// A thread: F_GETOWN says its number.
	owner = (struct f_owner_ex){F_OWNER_TID, gettid()};
	CHECK(fcntl(fd, F_SETOWN_EX, &owner) == 0);
	owner = (struct f_owner_ex){-1, -1};
	CHECK(fcntl(fd, F_GETOWN_EX, &owner) == 0 && owner.type == F_OWNER_TID);
	CHECK(owner.pid == gettid() && fcntl(fd, F_GETOWN) == gettid());
	owner = (struct f_owner_ex){F_OWNER_PGRP, getpgrp()};
	CHECK(fcntl(fd, F_SETOWN_EX, &owner) == 0 && fcntl(fd, F_GETOWN) == -getpgrp());
	// 0 is no owner.
	CHECK(fcntl(fd, F_SETOWN, 0) == 0 && fcntl(fd, F_GETOWN) == 0);
	CHECK(fcntl(fd, F_GETOWN_EX, &owner) == 0);
	CHECK(owner.type == F_OWNER_PID && owner.pid == 0);

	// An owner has to be there: a process that has been waited for is not.
	pid_t gone = check_fork();
	if(gone == 0)
		_exit(0);
	CHECK_CHILD(gone);
	CHECK_ERROR(fcntl(fd, F_SETOWN, gone), ESRCH);
	owner = (struct f_owner_ex){F_OWNER_PID, gone};
	CHECK_ERROR(fcntl(fd, F_SETOWN_EX, &owner), ESRCH);
	owner = (struct f_owner_ex){F_OWNER_PID, -5};
	CHECK_ERROR(fcntl(fd, F_SETOWN_EX, &owner), ESRCH);
	CHECK_ERROR(fcntl(fd, F_SETOWN, -gone), ESRCH);
	CHECK_ERROR(fcntl(fd, F_SETOWN, INT_MIN), EINVAL);
	owner = (struct f_owner_ex){3, getpid()};
	CHECK_ERROR(fcntl(fd, F_SETOWN_EX, &owner), EINVAL);
	CHECK(fcntl(fd, F_GETOWN) == 0);

	// An owner that ends is none, whatever it was.
	int wait_for[2];
	CHECK(pipe(wait_for) == 0);
	pid_t child = check_fork();
	if(child == 0) {
		close(wait_for[1]);
		char byte;
		read(wait_for[0], &byte, 1);
		_exit(0);
	}
	close(wait_for[0]);
	CHECK(fcntl(fd, F_SETOWN, child) == 0 && fcntl(fd, F_GETOWN) == child);
	close(wait_for[1]);
	CHECK_CHILD(child);
	CHECK(fcntl(fd, F_GETOWN) == 0);
	close(fd);
	CHECK(unlink("/tmp/files-owner") == 0);

	// A pipe's end and a socket take an owner too; a directory has none.
	int ends[2], pair[2];
	CHECK(pipe(ends) == 0 && socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
	CHECK(fcntl(ends[0], F_SETOWN, getpid()) == 0 && fcntl(ends[0], F_GETOWN) == getpid());
	CHECK(fcntl(ends[1], F_GETOWN) == 0);
	CHECK(fcntl(pair[0], F_SETOWN, getpid()) == 0 && fcntl(pair[0], F_GETOWN) == getpid());
	CHECK(fcntl(pair[1], F_GETOWN) == 0);
	close(ends[0]);
	close(ends[1]);
	close(pair[0]);
	close(pair[1]);
	int folder = open("/tmp", O_RDONLY | O_DIRECTORY);
	CHECK(folder >= 0);
	CHECK_ERROR(fcntl(folder, F_GETOWN), EINVAL);
	CHECK_ERROR(fcntl(folder, F_SETOWN, getpid()), EINVAL);
	close(folder);
}

// The modes fopen and fdopen take: a mode that starts with something else
// than r, w or a is EINVAL, and makes no file; characters after the
// first are the library's to read, and unknown ones are left out.
static void stream_modes(void) {
	unlink("/tmp/files-modes");
	CHECK(fopen("/tmp/files-modes", "z") == NULL && errno == EINVAL);
	CHECK(fopen("/tmp/files-modes", "") == NULL && errno == EINVAL);
	CHECK_ERROR(access("/tmp/files-modes", F_OK), ENOENT);
	int fd = open("/tmp/files-modes", O_RDWR | O_CREAT | O_TRUNC, 0600);
	CHECK(fd >= 0);
	errno = 0;
	CHECK(fdopen(fd, "q") == NULL && errno == EINVAL);
	// Still open: no stream took it.
	CHECK(write(fd, "x", 1) == 1);
	close(fd);
	FILE *stream = fopen("/tmp/files-modes", "rq");
	CHECK(stream != NULL);
	if(stream) {
		CHECK(fgetc(stream) == 'x');
		fclose(stream);
	}
	CHECK(unlink("/tmp/files-modes") == 0);
}

// A stream opened only to append ("a") starts at the end of the file, so
// that ftell says where its first write goes, as glibc's does: libedit
// writes its history file's header only when ftell gives 0. One opened to
// read and append ("a+") starts at the beginning, for reading.
static void appending_streams(void) {
	int fd = open("/tmp/files-append", O_WRONLY | O_CREAT | O_TRUNC, 0600);
	CHECK(fd >= 0);
	CHECK(write(fd, "hello", 5) == 5);
	close(fd);
	FILE *append = fopen("/tmp/files-append", "a");
	CHECK(append != NULL);
	if(append) {
		CHECK(ftell(append) == 5);
		CHECK(fputs("!", append) >= 0 && ftell(append) == 6);
		fclose(append);
	}
	FILE *both = fopen("/tmp/files-append", "a+");
	CHECK(both != NULL);
	if(both) {
		CHECK(ftell(both) == 0);
		CHECK(fgetc(both) == 'h');
		fclose(both);
	}
	CHECK(unlink("/tmp/files-append") == 0);
}

// freopen keeps the stream's descriptor, as glibc's does: a program that
// reopens stdout onto a file and then starts another gives it the file as
// its descriptor 1, as flex gives m4. The descriptor the new file was
// opened on is closed again, and a mode with "e" makes the kept one
// close-on-exec. A stream that wrote to a pipe and now writes to a file
// can seek in it.
static void reopened_streams(void) {
	FILE *stream = fopen("/tmp/files-reopen-a", "w");
	CHECK(stream != NULL);
	if(!stream)
		return;
	int fd = fileno(stream);
	// The number the new file opens on, while the stream's is still open.
	int opened = open("/devices/null", O_RDONLY);
	CHECK(opened >= 0 && close(opened) == 0);
	CHECK(freopen("/tmp/files-reopen-b", "w", stream) == stream);
	CHECK(fileno(stream) == fd);
	CHECK_ERROR(fcntl(opened, F_GETFD), EBADF);
	CHECK(fputs("reopened", stream) >= 0 && fflush(stream) == 0);
	struct stat st;
	CHECK(stat("/tmp/files-reopen-a", &st) == 0 && st.st_size == 0);
	CHECK(stat("/tmp/files-reopen-b", &st) == 0 && st.st_size == 8);
	CHECK(freopen("/tmp/files-reopen-a", "we", stream) == stream);
	CHECK(fileno(stream) == fd && (fcntl(fd, F_GETFD) & FD_CLOEXEC));
	fclose(stream);

	int fds[2];
	CHECK(pipe(fds) == 0);
	stream = fdopen(fds[1], "w");
	CHECK(stream != NULL);
	if(stream) {
		CHECK(fputs("x", stream) >= 0 && fflush(stream) == 0);
		CHECK(freopen("/tmp/files-reopen-b", "w+", stream) == stream);
		CHECK(fileno(stream) == fds[1]);
		CHECK(fputs("hello", stream) >= 0 && fseek(stream, 1, SEEK_SET) == 0);
		CHECK(fputc('E', stream) == 'E' && fseek(stream, 0, SEEK_SET) == 0);
		char text[8] = {0};
		CHECK(fgets(text, sizeof text, stream) && strcmp(text, "hEllo") == 0);
		fclose(stream);
	}
	close(fds[0]);
	CHECK(unlink("/tmp/files-reopen-a") == 0 && unlink("/tmp/files-reopen-b") == 0);
}

// A stream whose descriptor dup2 replaces with a pipe goes on working, as
// in glibc: flushing it and fseek's ESPIPE leave no error, and it writes to
// and reads from the pipe. flex's filters put their pipes in the place of
// standard input and output so.
static void replaced_descriptors(void) {
	FILE *out = fopen("/tmp/files-replaced", "w");
	CHECK(out != NULL);
	if(!out)
		return;
	CHECK(fputs("file", out) >= 0 && fflush(out) == 0);
	int fds[2];
	CHECK(pipe(fds) == 0);
	CHECK(dup2(fds[1], fileno(out)) == fileno(out));
	CHECK(fputs("pipe", out) >= 0 && fflush(out) == 0 && !ferror(out));
	char text[8] = {0};
	CHECK(read(fds[0], text, sizeof text) == 4 && strcmp(text, "pipe") == 0);
	fclose(out);
	close(fds[1]);

	FILE *in = fopen("/tmp/files-replaced", "r");
	CHECK(in != NULL);
	if(in) {
		CHECK(fgetc(in) == 'f' && fgets(text, sizeof text, in) && fgetc(in) == EOF);
		int more[2];
		CHECK(pipe(more) == 0);
		CHECK(dup2(more[0], fileno(in)) == fileno(in));
		CHECK(write(more[1], "lines\n", 6) == 6 && close(more[1]) == 0);
		clearerr(in);
		CHECK_ERROR(fseek(in, 0, SEEK_CUR), ESPIPE);
		CHECK(!ferror(in));
		CHECK(fgets(text, sizeof text, in) && strcmp(text, "lines\n") == 0 && !ferror(in));
		fclose(in);
		close(more[0]);
	}
	close(fds[0]);
	CHECK(unlink("/tmp/files-replaced") == 0);
}
// close_range: closes the descriptors from one number to another, or
// sets close-on-exec on them, whatever RLIMIT_NOFILE says, as a child
// between fork and exec needs to when its parent lowered the limit
// (ADR 0498).
static void closing_ranges(void) {
	int below = open("/devices/null", O_RDONLY);
	CHECK(below >= 0);
	int fds[10];
	for(int i = 0; i < 10; i++) {
		fds[i] = open("/devices/null", O_RDONLY);
		CHECK(fds[i] > below);
	}
	// From a number to the end: the ten go, the one below stays.
	CHECK(close_range(fds[0], ~0U, 0) == 0);
	for(int i = 0; i < 10; i++)
		CHECK_ERROR(fcntl(fds[i], F_GETFD), EBADF);
	CHECK(fcntl(below, F_GETFD) == 0);
	// Inside the ends: the descriptors from `first` to `last`, and no
	// more. Closing what is not open is no error.
	for(int i = 0; i < 10; i++)
		fds[i] = open("/devices/null", O_RDONLY);
	CHECK(close_range(fds[3], fds[6], 0) == 0);
	for(int i = 0; i < 10; i++) {
		if(i >= 3 && i <= 6)
			CHECK_ERROR(fcntl(fds[i], F_GETFD), EBADF);
		else
			CHECK(fcntl(fds[i], F_GETFD) == 0);
	}
	CHECK(close_range(fds[3], fds[6], 0) == 0);
	CHECK(close_range(fds[0], fds[9], 0) == 0);
	for(int i = 0; i < 10; i++)
		CHECK_ERROR(fcntl(fds[i], F_GETFD), EBADF);
	// Across the words of the table the C library keeps.
	CHECK(dup2(below, 70) == 70 && dup2(below, 130) == 130 && dup2(below, 200) == 200);
	CHECK(close_range(100, 199, 0) == 0);
	CHECK(fcntl(70, F_GETFD) == 0 && fcntl(200, F_GETFD) == 0);
	CHECK_ERROR(fcntl(130, F_GETFD), EBADF);
	CHECK(close_range(70, 200, 0) == 0);
	CHECK_ERROR(fcntl(70, F_GETFD), EBADF);
	CHECK_ERROR(fcntl(200, F_GETFD), EBADF);
	// Beyond the numbers a process has, there is nothing to close.
	CHECK(close_range(100000, ~0U, 0) == 0);

	// CLOSE_RANGE_CLOEXEC leaves them open, and close-on-exec.
	for(int i = 0; i < 10; i++)
		fds[i] = open("/devices/null", O_RDONLY);
	CHECK(close_range(fds[0], ~0U, CLOSE_RANGE_CLOEXEC) == 0);
	for(int i = 0; i < 10; i++)
		CHECK(fcntl(fds[i], F_GETFD) == FD_CLOEXEC);
	CHECK(fcntl(below, F_GETFD) == 0);
	// Unsharing the table is taken, and a process shares its table with
	// no other.
	CHECK(close_range(fds[0], fds[4], CLOSE_RANGE_UNSHARE) == 0);
	CHECK_ERROR(fcntl(fds[0], F_GETFD), EBADF);
	CHECK(fcntl(fds[5], F_GETFD) == FD_CLOEXEC);
	CHECK(close_range(fds[5], ~0U, CLOSE_RANGE_UNSHARE | CLOSE_RANGE_CLOEXEC) == 0);
	CHECK(fcntl(fds[5], F_GETFD) == FD_CLOEXEC);
	CHECK(close_range(fds[5], ~0U, 0) == 0);
	CHECK_ERROR(fcntl(fds[5], F_GETFD), EBADF);
	// What is refused.
	CHECK_ERROR(close_range(5, 3, 0), EINVAL);
	CHECK_ERROR(close_range(~0U, 0, 0), EINVAL);
	CHECK_ERROR(close_range(0, 10, 1U << 7), EINVAL);
	CHECK_ERROR(close_range(0, 10, 1U << 0), EINVAL);
	CHECK_ERROR(close_range(0, 10, -1), EINVAL);
	CHECK(fcntl(below, F_GETFD) == 0);

	// In a child, with the limit lowered under a descriptor above it,
	// which is what a program that starts another does: the descriptor
	// is closed all the same.
	int high = open("/devices/null", O_RDONLY);
	CHECK(high >= 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(dup2(high, 60) == 60);
		CHECK(fcntl(60, F_GETFD) == 0);
		struct rlimit files;
		CHECK(getrlimit(RLIMIT_NOFILE, &files) == 0);
		struct rlimit lowered = {40, files.rlim_max};
		CHECK(setrlimit(RLIMIT_NOFILE, &lowered) == 0);
		CHECK(close_range(3, ~0U, 0) == 0);
		CHECK_ERROR(fcntl(60, F_GETFD), EBADF);
		// With the limit as it was, so that the answer does not come
		// from the number being above it.
		CHECK(setrlimit(RLIMIT_NOFILE, &files) == 0);
		CHECK_ERROR(fcntl(60, F_GETFD), EBADF);
		CHECK_ERROR(fcntl(high, F_GETFD), EBADF);
		CHECK_ERROR(fcntl(below, F_GETFD), EBADF);
		// The standard descriptors are below the range.
		CHECK(fcntl(0, F_GETFD) >= 0 && fcntl(1, F_GETFD) >= 0 && fcntl(2, F_GETFD) >= 0);
		check_exit_child();
	}
	CHECK_CHILD(pid);
	CHECK(fcntl(high, F_GETFD) == 0 && fcntl(below, F_GETFD) == 0);
	close(high);
	close(below);
}

int main(void) {
	check_start("files");
	RUN(basics);
	RUN(descriptions);
	RUN(saved_and_restored);
	RUN(numbers);
	RUN(standard_io);
	RUN(directories);
	RUN(directory_descriptors);
	RUN(temporary_files);
	RUN(times);
	RUN(links);
	RUN(links_beneath_descriptors);
	RUN(hard_links);
	RUN(replaced_names);
	RUN(special_files);
	RUN(named_pipe_identity);
	RUN(climbing);
	RUN(entering);
	RUN(path_forms);
	RUN(mapped);
	RUN(busy_while_shared);
	RUN(kept_around);
	RUN(tmpfs_space);
	RUN(large_folder);
	RUN(growing_folder);
	RUN(folder_names);
	RUN(named_descriptors);
	RUN(names_beneath_descriptors);
	RUN(device_changes);
	RUN(modes);
	RUN(attributes);
	RUN(refusals);
	RUN(trailing_slashes);
	RUN(owners);
	RUN(stream_modes);
	RUN(appending_streams);
	RUN(reopened_streams);
	RUN(replaced_descriptors);
	RUN(closing_ranges);
	return check_end();
}
