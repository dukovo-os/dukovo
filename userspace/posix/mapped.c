// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Files mapped shared to write them (ADR 1420), as databases do it:
// `mapped [--disk] [<dir>...]` checks in each directory, /tmp without any,
// that a store is in the file at once and on the disk after a sync,
// whatever else goes on: other threads and processes, files cut, grown
// and removed, mappings taken apart. With --disk the directories are on
// disks with room for more than the machine's memory, and it works on that
// much of a file too.
//
// It runs on Linux too, to check the test itself: Linux's answers are the
// ones it expects, but for the rest of a file's last page (`last_page`).

#include <pthread.h>
#include <setjmp.h>
#include <stdatomic.h>
#include <stdint.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/stat.h>

#include "check.h"

#ifdef __radix__
#include <radix/address_space.h>
#include <radix/directory.h>
#include <radix/file.h>
#include <radix/startup.h>
#endif

#define PAGE 4096L

// The directory the checks work in, and whether --disk was given.
static const char *directory;
static int is_disk;

// The path of `name` in the directory: good until the next call but one.
static const char *path_of(const char *name) {
	static char paths[2][256];
	static int turn;
	char *path = paths[turn ^= 1];
	snprintf(path, sizeof(paths[0]), "%s/mapped-%s", directory, name);
	return path;
}

// Makes `name`, `pages` pages of zeros, and opens it to read and write.
static int make(const char *name, long pages) {
	int fd = open(path_of(name), O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0700);
	CHECK(fd >= 0 && ftruncate(fd, pages * PAGE) == 0);
	return fd;
}

// Maps `pages` pages of the file from its page `first`, shared.
static unsigned char *map(int fd, long first, long pages, int prot) {
	void *at = mmap(NULL, pages * PAGE, prot, MAP_SHARED, fd, first * PAGE);
	CHECK(at != MAP_FAILED);
	return at;
}

static unsigned char *map_rw(int fd, long pages) {
	return map(fd, 0, pages, PROT_READ | PROT_WRITE);
}

// The byte of the file at `offset`, as `pread` reads it; -1 for none.
static int byte_at(int fd, off_t offset) {
	unsigned char byte;
	return pread(fd, &byte, 1, offset) == 1 ? byte : -1;
}

static int put_byte(int fd, off_t offset, unsigned char byte) {
	return pwrite(fd, &byte, 1, offset) == 1;
}

// Has the file's pages that are written back read from the disk next time,
// but for a filesystem that keeps its files in memory, whose pages stay;
// returns whether there is a way to ask.
static int forget(int fd) {
#ifdef __radix__
	CHECK(radix_file_forget(RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)fd) == 0);
	return 1;
#else
	// Dukovo has no such call for Linux programs, and keeps the pages.
	int refused = posix_fadvise(fd, 0, 0, POSIX_FADV_DONTNEED);
	CHECK(refused == 0 || refused == ENOSYS);
	return refused == 0;
#endif
}

// Has all of the file's pages read from the disk next time, as `forget`.
static void drop_cache(int fd) {
	CHECK(fsync(fd) == 0);
	forget(fd);
}

// How many of this process's page faults read from a disk.
static long major_faults(void) {
#ifdef __radix__
	long faults = -1;
	char line[128];
	snprintf(line, sizeof(line), "/processes/%d/status", (int)getpid());
	FILE *status = fopen(line, "r");
	while(status && fgets(line, sizeof(line), status))
		if(sscanf(line, "major_faults: %ld", &faults) == 1)
			break;
	if(status)
		fclose(status);
	CHECK(faults >= 0);
	return faults;
#else
	struct rusage usage;
	CHECK(getrusage(RUSAGE_SELF, &usage) == 0);
	return usage.ru_majflt;
#endif
}

// Where `bus_error` goes back to, and what the kernel said of the fault.
static sigjmp_buf back;
static siginfo_t fault;

static void on_fault(int sig, siginfo_t *info, void *context) {
	(void)sig;
	(void)context;
	fault = *info;
	siglongjmp(back, 1);
}

// Whether a read of `at`, or a store if `store`, ends in SIGBUS that names
// the address.
static int bus_error(unsigned char *at, int store) {
	struct sigaction action = {.sa_sigaction = on_fault, .sa_flags = SA_SIGINFO}, bus, segv;
	sigaction(SIGBUS, &action, &bus);
	sigaction(SIGSEGV, &action, &segv);
	volatile int faulted = 0;
	if(sigsetjmp(back, 1) == 0) {
		if(store)
			*(volatile unsigned char *)at = 1;
		else
			(void)*(volatile unsigned char *)at;
	} else {
		faulted = 1;
	}
	sigaction(SIGBUS, &bus, NULL);
	sigaction(SIGSEGV, &segv, NULL);
	return faulted && fault.si_signo == SIGBUS && fault.si_code == BUS_ADRERR
			&& fault.si_addr == (void *)at;
}

// A store is in the file and in every mapping of it at once, and what is
// written to the file is in the mappings, in this process and in others.
static void both_ways(void) {
	int fd = make("both", 8);
	unsigned char *one = map_rw(fd, 8), *other = map(fd, 2, 6, PROT_READ);
	for(long n = 0; n < 8; n++) {
		one[n * PAGE + n] = 'a' + n;
		CHECK(byte_at(fd, n * PAGE + n) == 'a' + n);
		CHECK(n < 2 || other[(n - 2) * PAGE + n] == 'a' + n);
		CHECK(put_byte(fd, n * PAGE + 100, 'A' + n));
		CHECK(one[n * PAGE + 100] == 'A' + n);
	}

	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(one[3 * PAGE + 3] == 'd');
		one[3 * PAGE + 3] = 'x';
		// Another open of the file, mapped elsewhere.
		int mine = open(path_of("both"), O_RDWR);
		unsigned char *again = map_rw(mine, 8);
		CHECK(again[3 * PAGE + 3] == 'x' && again[4 * PAGE + 4] == 'e');
		again[4 * PAGE + 4] = 'y';
		CHECK(munmap(one, 8 * PAGE) == 0);
		again[5 * PAGE + 5] = 'z';
		check_exit_child();
	}
	CHECK_CHILD(pid);
	CHECK(one[3 * PAGE + 3] == 'x' && one[4 * PAGE + 4] == 'y' && one[5 * PAGE + 5] == 'z');
	CHECK(other[1 * PAGE + 3] == 'x');
	CHECK(munmap(other, 6 * PAGE) == 0 && munmap(one, 8 * PAGE) == 0 && close(fd) == 0);
}

// A mapping is a buffer as any other, also for the file it shows, whose
// pages the kernel then holds twice over.
static void buffers(void) {
	int fd = make("buffer", 8), second = make("second", 1);
	unsigned char *at = map_rw(fd, 8);
	memset(at, 'a', PAGE);
	memset(at + PAGE, 'b', PAGE);
	// From the mapping to its own file, one page onto the next, a page onto
	// itself, and to pages the file does not have yet.
	CHECK(pwrite(fd, at, PAGE, 2 * PAGE) == PAGE && at[2 * PAGE] == 'a' && at[3 * PAGE - 1] == 'a');
	CHECK(pwrite(fd, at + PAGE, PAGE, PAGE) == PAGE && at[PAGE] == 'b');
	CHECK(pwrite(fd, at, 2 * PAGE, 8 * PAGE) == 2 * PAGE && byte_at(fd, 10 * PAGE - 1) == 'b');
	// Back into it, from its own file and from another that it filled.
	CHECK(pread(fd, at + 4 * PAGE + 10, PAGE, PAGE) == PAGE && byte_at(fd, 5 * PAGE + 9) == 'b');
	CHECK(byte_at(fd, 4 * PAGE + 9) == 0 && byte_at(fd, 5 * PAGE + 10) == 0);
	CHECK(pwrite(second, at, PAGE, 0) == PAGE);
	CHECK(pread(second, at + 6 * PAGE, PAGE, 0) == PAGE && byte_at(fd, 7 * PAGE - 1) == 'a');
	struct stat *status = (struct stat *)(at + 7 * PAGE), plain;
	CHECK(fstat(fd, status) == 0 && fstat(fd, &plain) == 0 && status->st_ino == plain.st_ino);
#ifdef __radix__
	// A folder listed into a page of a file in it, which the kernel must
	// first have from the disk.
	drop_cache(fd);
	int dir = open(directory, O_RDONLY | O_DIRECTORY);
	struct radix_directory_list_results listed;
	CHECK(radix_directory_list(RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)dir, 0,
			at + 3 * PAGE, PAGE, &listed) == 0);
	CHECK(memmem(at + 3 * PAGE, PAGE, "mapped-", 7) != NULL);
	close(dir);
#endif
	CHECK(munmap(at, 8 * PAGE) == 0 && close(fd) == 0 && close(second) == 0);
}

// What may be mapped to write, and for how long that counts as writing.
static void rights(void) {
	int fd = make("rights", 2);
	int reader = open(path_of("rights"), O_RDONLY), writer = open(path_of("rights"), O_WRONLY);
	CHECK_ERROR(mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_SHARED, reader, 0), EACCES);
	CHECK_ERROR(mmap(NULL, PAGE, PROT_WRITE, MAP_SHARED, writer, 0), EACCES);
	CHECK(close(writer) == 0);
	unsigned char *seen = map(reader, 0, 2, PROT_READ);
	CHECK(put_byte(fd, PAGE, 'w') && seen[PAGE] == 'w');
	CHECK_ERROR(mprotect(seen, PAGE, PROT_READ | PROT_WRITE), EACCES);
	unsigned char *own = mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE, reader, PAGE);
	CHECK(own != MAP_FAILED && own[0] == 'w');
	own[0] = 'o';
	CHECK(seen[PAGE] == 'w' && munmap(own, PAGE) == 0);

	// The mapping keeps the file, and leave to write it, past the close.
	unsigned char *at = map_rw(fd, 2);
	CHECK(close(fd) == 0);
	at[5] = 'k';
	CHECK(byte_at(reader, 5) == 'k' && unlink(path_of("rights")) == 0);
	at[PAGE + 5] = 'l';
	CHECK(byte_at(reader, PAGE + 5) == 'l');
	CHECK(munmap(at, 2 * PAGE) == 0 && munmap(seen, 2 * PAGE) == 0 && close(reader) == 0);
}

// Programs share the pages of a file no one may write, by its mode, while
// no one has it open to write (ADR 0658). A mapping that may write it
// counts as such an open, past the close, so that a program's copy from
// before a store is never what a later one gets.
static void beside_programs(void) {
	int fd = make("program", 2);
	unsigned char *at = map_rw(fd, 2);
	at[0] = 'p';
	CHECK(fchmod(fd, 0555) == 0 && close(fd) == 0);
	int reader = open(path_of("program"), O_RDONLY);
	unsigned char *early = mmap(NULL, PAGE, PROT_READ, MAP_PRIVATE, reader, 0);
	CHECK(early != MAP_FAILED && early[0] == 'p');
	at[0] = 'q';
	unsigned char *late = mmap(NULL, PAGE, PROT_READ, MAP_PRIVATE, reader, 0);
	CHECK(late != MAP_FAILED && late[0] == 'q');
	CHECK(munmap(at, 2 * PAGE) == 0 && munmap(early, PAGE) == 0 && munmap(late, PAGE) == 0);
	late = mmap(NULL, PAGE, PROT_READ, MAP_PRIVATE, reader, 0);
	CHECK(late != MAP_FAILED && late[0] == 'q' && munmap(late, PAGE) == 0);
	CHECK(close(reader) == 0);
}

// Past the end of the file there is nothing to read or store to, and what
// was there when it is cut goes from every mapping, in every process.
static void ends(void) {
	int fd = make("ends", 3);
	CHECK(ftruncate(fd, 2 * PAGE + 10) == 0);
	unsigned char *at = map_rw(fd, 6);
	at[2 * PAGE + 9] = 'e';
	CHECK(bus_error(at + 3 * PAGE + 7, 0) && bus_error(at + 5 * PAGE, 1));
	CHECK(ftruncate(fd, 5 * PAGE) == 0);
	at[3 * PAGE + 7] = 'g';
	CHECK(byte_at(fd, 3 * PAGE + 7) == 'g' && bus_error(at + 5 * PAGE, 0));

	int turns[2][2];
	CHECK(pipe(turns[0]) == 0 && pipe(turns[1]) == 0);
	char go = 0;
	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(at[3 * PAGE + 7] == 'g' && write(turns[0][1], &go, 1) == 1);
		CHECK(read(turns[1][0], &go, 1) == 1);
		CHECK(bus_error(at + 3 * PAGE + 7, 0) && bus_error(at + PAGE, 1));
		CHECK(ftruncate(fd, 0) == 0);
		check_exit_child();
	}
	CHECK(read(turns[0][0], &go, 1) == 1 && ftruncate(fd, PAGE) == 0);
	CHECK(bus_error(at + 3 * PAGE + 7, 1));
	CHECK_ERROR(pread(fd, at + 2 * PAGE, 1, 0), EFAULT);
	CHECK(write(turns[1][1], &go, 1) == 1);
	CHECK_CHILD(pid);
	CHECK(bus_error(at, 0) && ftruncate(fd, 6 * PAGE) == 0);
	CHECK(at[2 * PAGE + 9] == 0 && at[3 * PAGE + 7] == 0);
	for(int i = 0; i < 4; i++)
		close(turns[i / 2][i % 2]);
	CHECK(munmap(at, 6 * PAGE) == 0 && close(fd) == 0);
}

// What a program stores past the end of the file, in the rest of its last
// page, never becomes part of the file. Linux may show it once the file
// grows, if nothing wrote the page back before.
static void last_page(void) {
	int fd = make("last", 1);
	CHECK(ftruncate(fd, 100) == 0);
	unsigned char *at = map_rw(fd, 1);
	at[99] = 'i';
	at[100] = 'o';
	at[PAGE - 1] = 'o';
	CHECK(msync(at, PAGE, MS_SYNC) == 0);
	at[200] = 'o';
	CHECK(ftruncate(fd, PAGE) == 0);
	CHECK(at[99] == 'i' && at[100] == 0 && at[200] == 0 && at[PAGE - 1] == 0);
	CHECK(munmap(at, PAGE) == 0);
	drop_cache(fd);
	CHECK(byte_at(fd, 99) == 'i' && byte_at(fd, 100) == 0 && byte_at(fd, 200) == 0);
	CHECK(close(fd) == 0);
}

static int is_later(struct timespec a, struct timespec b) {
	return a.tv_sec > b.tv_sec || (a.tv_sec == b.tv_sec && a.tv_nsec > b.tv_nsec);
}

// msync's answers, and what it leaves on the disk.
static void syncs(void) {
	int fd = make("syncs", 4);
	unsigned char *at = map_rw(fd, 4);
	for(long n = 0; n < 4; n++)
		at[n * PAGE] = 's';
	CHECK_ERROR(msync(at + 1, PAGE, MS_SYNC), EINVAL);
	CHECK_ERROR(msync(at, PAGE, MS_SYNC | MS_ASYNC), EINVAL);
	CHECK_ERROR(msync(at, PAGE, 0x100), EINVAL);
	CHECK(msync(at, 0, MS_SYNC) == 0 && msync(at, 2 * PAGE + 1, MS_ASYNC) == 0);
	CHECK(msync(at, 4 * PAGE, MS_SYNC | MS_INVALIDATE) == 0);
	CHECK(munmap(at + PAGE, PAGE) == 0);
	at[3 * PAGE] = 't';
	CHECK_ERROR(msync(at, 4 * PAGE, MS_SYNC), ENOMEM);
	CHECK_ERROR(msync(at + PAGE, PAGE, MS_ASYNC), ENOMEM);
	CHECK(at[0] == 's' && byte_at(fd, PAGE) == 's' && byte_at(fd, 3 * PAGE) == 't');

	// The first store to a page after it was written back changes the
	// file's time, past the two seconds that FAT keeps times in. A page that
	// has no disk to go to is never written back.
	struct stat before, after;
	CHECK(msync(at + 2 * PAGE, 2 * PAGE, MS_SYNC) == 0 && fstat(fd, &before) == 0);
	check_sleep_ms(2100);
	at[2 * PAGE] = 'u';
	CHECK(msync(at + 2 * PAGE, PAGE, MS_SYNC) == 0 && fstat(fd, &after) == 0);
	if(is_disk)
		CHECK(is_later(after.st_mtim, before.st_mtim) && is_later(after.st_ctim, before.st_ctim));
	CHECK(munmap(at, 4 * PAGE) == 0);

	// The page is on the disk, with no fsync: it is read from there, where
	// one that is not written back would have stayed in memory.
	if(forget(fd) && is_disk) {
		at = map(fd, 0, 4, PROT_READ);
		long faults = major_faults();
		CHECK(at[2 * PAGE] == 'u' && major_faults() > faults);
		CHECK(munmap(at, 4 * PAGE) == 0);
	}
	drop_cache(fd);
	CHECK(byte_at(fd, 0) == 's' && byte_at(fd, 2 * PAGE) == 'u' && byte_at(fd, 3 * PAGE) == 't');
	CHECK(close(fd) == 0);
}

// Linux's mremap, which only Linux's own C libraries offer: gives the
// mapping of `pages` pages at `at` another size, wherever it fits.
static unsigned char *remap(unsigned char *at, long pages, long size) {
#ifdef __radix__
	struct radix_address_space_remap_results moved;
	uint64_t status = radix_address_space_remap(RADIX_STARTUP_SLOT_SPACE, (uint64_t)at,
			pages * PAGE, size * PAGE, RADIX_REMAP_FLAGS_MAY_MOVE, 0, &moved);
	return status ? MAP_FAILED : (unsigned char *)moved.address;
#else
	return mremap(at, pages * PAGE, size * PAGE, MREMAP_MAYMOVE);
#endif
}

// The parts of a mapping go their own ways, each still the file's.
static void pieces(void) {
	int fd = make("pieces", 16);
	unsigned char *at = map_rw(fd, 16);
	for(long n = 0; n < 16; n++)
		at[n * PAGE] = 'a' + n;
	CHECK(mprotect(at + 4 * PAGE, 4 * PAGE, PROT_NONE) == 0);
	CHECK_ERROR(pread(fd, at + 4 * PAGE, 1, 0), EFAULT);
	CHECK(put_byte(fd, 4 * PAGE, 'P'));
	CHECK(mprotect(at + 4 * PAGE, 4 * PAGE, PROT_READ | PROT_WRITE) == 0 && at[4 * PAGE] == 'P');
	CHECK(munmap(at + 8 * PAGE, 4 * PAGE) == 0);
	CHECK(madvise(at, 2 * PAGE, MADV_DONTNEED) == 0 && at[PAGE] == 'b');
	at[PAGE] = 'B';
	at[12 * PAGE] = 'M';
	CHECK(byte_at(fd, PAGE) == 'B' && byte_at(fd, 12 * PAGE) == 'M');

	// The last piece moves, and so does the first, which then shows what
	// each of the others does.
	unsigned char *last = remap(at + 12 * PAGE, 4, 8);
	CHECK(last != MAP_FAILED && last[0] == 'M' && bus_error(last + 4 * PAGE, 0));
	unsigned char *first = remap(at, 4, 16);
	CHECK(first != MAP_FAILED && first[8 * PAGE] == 'i' && first[12 * PAGE] == 'M');
	at[4 * PAGE] = 'Q';
	CHECK(first[4 * PAGE] == 'Q' && munmap(at + 4 * PAGE, 4 * PAGE) == 0);
	first[13 * PAGE] = 'N';
	CHECK(last[PAGE] == 'N' && fsync(fd) == 0);
	last[2 * PAGE] = 'O';
	CHECK(first[14 * PAGE] == 'O' && byte_at(fd, 14 * PAGE) == 'O');
	// An old size of 0 maps the same pages once more.
	unsigned char *twin = remap(first, 0, 2);
	CHECK(twin != MAP_FAILED && twin[PAGE] == 'B');
	twin[1] = '2';
	CHECK(first[1] == '2');
	CHECK(ftruncate(fd, PAGE) == 0);
	CHECK(bus_error(first + 13 * PAGE, 0) && bus_error(last, 1) && bus_error(twin + PAGE, 1));
	CHECK(first[1] == '2' && twin[0] == 'a');
	CHECK(munmap(first, 16 * PAGE) == 0 && munmap(last, 8 * PAGE) == 0);
	CHECK(munmap(twin, 2 * PAGE) == 0 && close(fd) == 0);
}

// What two processes keep in a file they map: a lock, what it guards and
// a condition, as databases do.
struct meeting {
	pthread_mutex_t lock;
	pthread_cond_t changed;
	long turn, sum;
};
enum { TURNS = 2000 };

// Adds to the sum each time the turn is `me`'s, of the two.
static void take_turns(struct meeting *with, int me) {
	for(int i = 0; i < TURNS; i++) {
		CHECK(pthread_mutex_lock(&with->lock) == 0);
		while(with->turn % 2 != me)
			CHECK(pthread_cond_wait(&with->changed, &with->lock) == 0);
		with->sum += with->turn++;
		CHECK(pthread_cond_broadcast(&with->changed) == 0);
		CHECK(pthread_mutex_unlock(&with->lock) == 0);
	}
}

static void locks(void) {
	int fd = make("locks", 2);
	struct meeting *here = (struct meeting *)(map_rw(fd, 2) + PAGE);
	pthread_mutexattr_t lock;
	pthread_condattr_t changed;
	CHECK(pthread_mutexattr_init(&lock) == 0 && pthread_condattr_init(&changed) == 0);
	CHECK(pthread_mutexattr_setpshared(&lock, PTHREAD_PROCESS_SHARED) == 0);
	CHECK(pthread_condattr_setpshared(&changed, PTHREAD_PROCESS_SHARED) == 0);
	CHECK(pthread_mutex_init(&here->lock, &lock) == 0);
	CHECK(pthread_cond_init(&here->changed, &changed) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		// Its own open and mapping, at another address.
		int mine = open(path_of("locks"), O_RDWR);
		take_turns((struct meeting *)map(mine, 1, 1, PROT_READ | PROT_WRITE), 1);
		check_exit_child();
	}
	take_turns(here, 0);
	CHECK_CHILD(pid);
	CHECK(here->turn == 2 * TURNS && here->sum == (2L * TURNS) * (2 * TURNS - 1) / 2);
	CHECK(munmap((unsigned char *)here - PAGE, 2 * PAGE) == 0 && close(fd) == 0);
}

// Threads that store while others have the file written back.
enum { WRITERS = 4, SHARE = 1024 };
static struct race {
	int fd;
	unsigned char *at;
	atomic_int stop;
} race;

// Stores to each page of one writer's share once.
static void *store_once(void *number) {
	long first = (long)number * SHARE;
	for(long n = first; n < first + SHARE; n++)
		*(long *)(race.at + n * PAGE + (n % 500) * 8) = n + 1;
	return NULL;
}

// Stores to its share's pages over and over, a number one higher each time.
static void *store_on(void *number) {
	long first = (long)number * SHARE;
	for(long round = 1; !race.stop; round++)
		for(long n = first; n < first + 16; n++)
			*(volatile long *)(race.at + n * PAGE) = round;
	return NULL;
}

static void *write_back(void *unused) {
	(void)unused;
	while(!race.stop)
		CHECK(fsync(race.fd) == 0);
	return NULL;
}

// A store beside a write-back is on the disk after the next one: a page
// that lost its mark would show the store until it is read again. Each
// page is stored to once, as a second store would hide it.
static void races(void) {
	race.fd = make("races", WRITERS * SHARE);
	race.at = map_rw(race.fd, WRITERS * SHARE);
	pthread_t writers[WRITERS], other;
	for(int round = 0; round < 2; round++) {
		race.stop = 0;
		CHECK(pthread_create(&other, NULL, write_back, NULL) == 0);
		for(long i = 0; i < WRITERS; i++)
			CHECK(pthread_create(&writers[i], NULL, round ? store_on : store_once, (void *)i) == 0);
		if(round) {
			check_sleep_ms(1500);
			race.stop = 1;
		}
		for(int i = 0; i < WRITERS; i++)
			pthread_join(writers[i], NULL);
		race.stop = 1;
		pthread_join(other, NULL);
		if(round) {
			long last[WRITERS];
			for(int i = 0; i < WRITERS; i++)
				last[i] = *(long *)(race.at + i * SHARE * PAGE);
			CHECK(munmap(race.at, WRITERS * SHARE * PAGE) == 0);
			drop_cache(race.fd);
			for(int i = 0; i < WRITERS; i++) {
				long kept = 0;
				CHECK(pread(race.fd, &kept, 8, i * SHARE * PAGE) == 8 && kept == last[i]);
			}
			break;
		}
		CHECK(munmap(race.at, WRITERS * SHARE * PAGE) == 0);
		drop_cache(race.fd);
		long lost = 0;
		for(long n = 0; n < WRITERS * SHARE; n++) {
			long kept = 0;
			lost += pread(race.fd, &kept, 8, n * PAGE + (n % 500) * 8) != 8 || kept != n + 1;
		}
		CHECK(lost == 0);
		race.at = map_rw(race.fd, WRITERS * SHARE);
	}
	CHECK(close(race.fd) == 0);
}

// The KiB of memory that is free.
static long free_kib(void) {
	FILE *info = fopen("/proc/meminfo", "r");
	char line[128];
	long kib = 0;
	while(info && fgets(line, sizeof(line), info))
		if(sscanf(line, "MemFree: %ld", &kib) == 1 || sscanf(line, "free: %ld", &kib) == 1)
			break;
	if(info)
		fclose(info);
	CHECK(kib > 0);
	return kib;
}

// Maps and takes away single pages of the file, beside the program that
// works through it.
static void *map_on(void *pages) {
	for(long n = 0; !race.stop; n = (n * 5 + 1) % (long)pages) {
		unsigned char *at = map(race.fd, n, 1, PROT_READ);
		long found = at == MAP_FAILED ? 0 : *(volatile long *)at;
		CHECK(found == 0 || found == n + 1);
		munmap(at, PAGE);
	}
	return NULL;
}

// Twice as much of a file as memory has room for is stored to and read back
// through one mapping, its pages going to the disk and coming back.
static void short_memory(void) {
	long pages = free_kib() / 2;
	race.fd = make("large", pages);
	race.stop = 0;
	unsigned char *at = map_rw(race.fd, pages);
	pthread_t other;
	CHECK(pthread_create(&other, NULL, map_on, (void *)pages) == 0);
	for(long n = 0; n < pages; n++)
		*(long *)(at + n * PAGE) = n + 1;
	long wrong = 0;
	for(long n = 0; n < pages; n++)
		wrong += *(long *)(at + n * PAGE) != n + 1;
	race.stop = 1;
	pthread_join(other, NULL);
	printf("%s: %ld pages of a file, %ld wrong\n", check_name, pages, wrong);
	CHECK(wrong == 0 && munmap(at, pages * PAGE) == 0);
	CHECK(close(race.fd) == 0 && unlink(path_of("large")) == 0);
}

// What is stored to a file without a name goes to the disk like any other,
// so that its pages can go when memory is needed.
static void removed(void) {
	long pages = free_kib() / 8;
	int fd = make("removed", pages);
	unsigned char *at = map_rw(fd, pages);
	CHECK(unlink(path_of("removed")) == 0 && close(fd) == 0);
	for(long n = 0; n < pages; n++)
		*(long *)(at + n * PAGE) = n + 1;
	int other = make("other", 0);
	static char block[1 << 16];
	long long start = check_now_ns();
	for(int i = 0; i < 256; i++)
		CHECK(write(other, block, sizeof(block)) == sizeof(block));
	CHECK(check_now_ns() - start < 30000000000LL);
	long wrong = 0;
	for(long n = 0; n < pages; n++)
		wrong += *(long *)(at + n * PAGE) != n + 1;
	CHECK(wrong == 0 && munmap(at, pages * PAGE) == 0 && close(other) == 0);
}

int main(int argc, char **argv) {
	check_start("mapped");
	int first = 1;
	if(argc > 1 && !strcmp(argv[1], "--disk")) {
		is_disk = 1;
		first = 2;
	}
	static char *const DEFAULT[] = {"/tmp", NULL};
	for(char *const *dir = first < argc ? argv + first : DEFAULT; *dir; dir++) {
		directory = *dir;
		printf("%s: in %s\n", check_name, directory);
		RUN(both_ways);
		RUN(buffers);
		RUN(rights);
		RUN(beside_programs);
		RUN(ends);
		RUN(last_page);
		RUN(syncs);
		RUN(pieces);
		RUN(locks);
		RUN(races);
		if(is_disk) {
			RUN(short_memory);
			RUN(removed);
		}
		static const char *const MADE[] = {"both", "buffer", "second", "program", "ends", "last",
				"syncs", "pieces", "locks", "races", "other"};
		for(size_t i = 0; i < sizeof(MADE) / sizeof(MADE[0]); i++)
			unlink(path_of(MADE[i]));
	}
	// The boot test looks at the disks once this ends: everything goes there.
	if(is_disk)
		sync();
	return check_end();
}
