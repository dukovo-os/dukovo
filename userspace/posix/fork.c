// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// fork and wait: the child is a copy whose writes the parent does not
// see, except in shared memory, which both see and whose futexes wake
// across them, and the parent waits for its children in every way
// waitpid has. The child's descriptors are capabilities derived from the
// parent's, which the parent can revoke while the child uses them. An
// orphan goes to the nearest ancestor that adopts orphans, if any. A
// signal that reaches a child as it starts is the child's to take. A
// child is under /processes from its fork until its parent waits for it,
// and a zombie there only once the parent can. /processes/<n>/memory tells
// the pages a process alone holds from those it shares with a child, with a
// shared mapping or with every program that maps the same file.

#include <dirent.h>
#include <fcntl.h>
#include <pthread.h>
#include <radix/radix.h>
#include <sched.h>
#include <semaphore.h>
#include <stdatomic.h>
#include <stdint.h>
#include <sys/mman.h>
#include <sys/stat.h>

#include "check.h"

static int global = 1;

// The child gets a copy of the parent's memory: what it writes, the
// parent does not see.
static void copies(void) {
	int local = 2;
	int *heap = malloc(sizeof(int));
	*heap = 3;
	size_t big = 4 << 20;
	unsigned char *pattern = malloc(big);
	CHECK(pattern != NULL);
	for(size_t i = 0; i < big; i++)
		pattern[i] = (unsigned char)(i * 7);
	pid_t parent = getpid();
	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(getppid() == parent);
		CHECK(getpid() != parent);
		CHECK(global == 1 && local == 2 && *heap == 3);
		size_t wrong = 0;
		for(size_t i = 0; i < big; i++)
			wrong += pattern[i] != (unsigned char)(i * 7);
		CHECK(wrong == 0);
		global = 10;
		local = 20;
		*heap = 30;
		memset(pattern, 0xee, big);
		CHECK(global == 10 && local == 20 && *heap == 30 && pattern[big - 1] == 0xee);
		check_exit_child();
	}
	CHECK(pid > 0);
	CHECK_CHILD(pid);
	CHECK(global == 1 && local == 2 && *heap == 3);
	size_t wrong = 0;
	for(size_t i = 0; i < big; i++)
		wrong += pattern[i] != (unsigned char)(i * 7);
	CHECK(wrong == 0);
	free(pattern);
	free(heap);
}

// Shared memory stays shared: a MAP_SHARED anonymous mapping is the same
// memory in both.
static void shares(void) {
	volatile int *shared =
			mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(shared != MAP_FAILED);
	if(shared == MAP_FAILED)
		return;
	*shared = 1;
	pid_t pid = check_fork();
	if(pid == 0) {
		*shared = 2;
		check_exit_child();
	}
	CHECK_CHILD(pid);
	CHECK(*shared == 2);
	munmap((void *)shared, 4096);
}

// A page of shared memory first touched after the fork is the same page
// on both sides, whichever side touches it first.
static void shares_new_pages(void) {
	volatile int *shared =
			mmap(NULL, 3 * 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(shared != MAP_FAILED);
	if(shared == MAP_FAILED)
		return;
	int go[2];
	CHECK(pipe(go) == 0);
	// One child writes the second page and ends; another reads the third
	// once the parent has written it.
	pid_t writer = check_fork();
	if(writer == 0) {
		shared[1024] = 41;
		check_exit_child();
	}
	pid_t reader = check_fork();
	if(reader == 0) {
		close(go[1]);
		char byte;
		CHECK(read(go[0], &byte, 1) == 1);
		CHECK(shared[2048] == 42);
		CHECK(shared[1024] == 41);
		check_exit_child();
	}
	close(go[0]);
	CHECK_CHILD(writer);
	CHECK(shared[1024] == 41);
	shared[2048] = 42;
	CHECK(write(go[1], "x", 1) == 1);
	close(go[1]);
	CHECK_CHILD(reader);
	CHECK(shared[0] == 0);
	munmap((void *)shared, 3 * 4096);
}

// Two semaphores in shared memory (pshared), passed back and forth with
// another process: each wake reaches a waiter in the other process.
struct turns {
	sem_t ask, answer;
};

static int turn(sem_t *sem) {
	struct timespec until;
	clock_gettime(CLOCK_REALTIME, &until);
	until.tv_sec += 10;
	int result;
	while((result = sem_timedwait(sem, &until)) != 0 && errno == EINTR) {}
	return result;
}

static void shared_semaphores(void) {
	struct turns *turns =
			mmap(NULL, sizeof(*turns), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(turns != MAP_FAILED);
	if(turns == MAP_FAILED)
		return;
	CHECK(sem_init(&turns->ask, 1, 0) == 0);
	CHECK(sem_init(&turns->answer, 1, 0) == 0);
	enum { ROUNDS = 200 };
	pid_t pid = check_fork();
	if(pid == 0) {
		for(int i = 0; i < ROUNDS; i++) {
			if(turn(&turns->ask) != 0) {
				CHECK(!"the parent's post woke this process");
				break;
			}
			sem_post(&turns->answer);
		}
		check_exit_child();
	}
	int answered = 0;
	for(int i = 0; i < ROUNDS; i++) {
		sem_post(&turns->ask);
		if(turn(&turns->answer) != 0)
			break;
		answered++;
	}
	CHECK(answered == ROUNDS);
	CHECK_CHILD(pid);
	sem_destroy(&turns->ask);
	sem_destroy(&turns->answer);
	munmap(turns, sizeof(*turns));
}

// A mutex in shared memory (PTHREAD_PROCESS_SHARED) keeps two processes'
// increments of a counter apart, sleeping and waking across them.
struct counted {
	pthread_mutex_t lock;
	long count;
};

static void shared_mutex(void) {
	struct counted *counted =
			mmap(NULL, sizeof(*counted), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(counted != MAP_FAILED);
	if(counted == MAP_FAILED)
		return;
	pthread_mutexattr_t attr;
	CHECK(pthread_mutexattr_init(&attr) == 0);
	CHECK(pthread_mutexattr_setpshared(&attr, PTHREAD_PROCESS_SHARED) == 0);
	CHECK(pthread_mutex_init(&counted->lock, &attr) == 0);
	pthread_mutexattr_destroy(&attr);
	enum { EACH = 20000 };
	pid_t pid = check_fork();
	for(int i = 0; i < EACH; i++) {
		pthread_mutex_lock(&counted->lock);
		long seen = counted->count;
		// Long enough inside for the other process to find it locked.
		if(i % 64 == 0)
			sched_yield();
		counted->count = seen + 1;
		pthread_mutex_unlock(&counted->lock);
	}
	if(pid == 0)
		check_exit_child();
	CHECK_CHILD(pid);
	CHECK(counted->count == 2 * EACH);
	pthread_mutex_destroy(&counted->lock);
	munmap(counted, sizeof(*counted));
}

// Exit codes and wait statuses.
static void statuses(void) {
	for(int code = 0; code < 256; code += 51) {
		pid_t pid = check_fork();
		if(pid == 0)
			_exit(code);
		int status = check_wait(pid);
		CHECK(WIFEXITED(status) && WEXITSTATUS(status) == code);
	}
	// exit() runs the atexit handlers and flushes stdio; _exit does not.
	int fds[2];
	CHECK(pipe(fds) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		close(fds[0]);
		dup2(fds[1], STDOUT_FILENO);
		setvbuf(stdout, NULL, _IOFBF, 4096);
		fputs("flushed at exit", stdout);
		exit(7);
	}
	close(fds[1]);
	char buffer[64] = {0};
	ssize_t n = 0, got;
	while((got = read(fds[0], buffer + n, sizeof(buffer) - 1 - n)) > 0)
		n += got;
	close(fds[0]);
	CHECK(strcmp(buffer, "flushed at exit") == 0);
	int status = check_wait(pid);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 7);
}

// waitpid for any child, for none, and without waiting.
static void waits(void) {
	enum { CHILDREN = 8 };
	pid_t pids[CHILDREN];
	for(int i = 0; i < CHILDREN; i++) {
		pids[i] = check_fork();
		if(pids[i] == 0)
			_exit(100 + i);
	}
	int seen = 0;
	for(int i = 0; i < CHILDREN; i++) {
		int status;
		pid_t got = waitpid(-1, &status, 0);
		for(int j = 0; j < CHILDREN; j++) {
			if(got == pids[j] && WIFEXITED(status) && WEXITSTATUS(status) == 100 + j)
				seen |= 1 << j;
		}
	}
	CHECK(seen == (1 << CHILDREN) - 1);
	CHECK_ERROR(waitpid(-1, NULL, 0), ECHILD);
	CHECK_ERROR(waitpid(-1, NULL, WNOHANG), ECHILD);
	CHECK_ERROR(wait(NULL), ECHILD);
	// A child still running: WNOHANG returns 0 until it ends.
	int fds[2];
	CHECK(pipe(fds) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		close(fds[1]);
		char byte;
		_exit(read(fds[0], &byte, 1) == 1 && byte == 'x' ? 0 : 1);
	}
	close(fds[0]);
	int status;
	CHECK(waitpid(pid, &status, WNOHANG) == 0);
	CHECK(write(fds[1], "x", 1) == 1);
	close(fds[1]);
	CHECK_CHILD(pid);
	// A child that is not ours.
	CHECK_ERROR(waitpid(getpid(), NULL, 0), ECHILD);
	// waitid sees it too, and WNOWAIT leaves it to be waited for again.
	pid = check_fork();
	if(pid == 0)
		_exit(5);
	siginfo_t info;
	memset(&info, 0, sizeof(info));
	CHECK(waitid(P_PID, pid, &info, WEXITED | WNOWAIT) == 0);
	CHECK(info.si_pid == pid && info.si_code == CLD_EXITED && info.si_status == 5);
	CHECK(waitpid(pid, &status, 0) == pid && WEXITSTATUS(status) == 5);
	// waitid without WEXITED passes over children that ended, as on
	// Linux: WSTOPPED alone hears of a stop, and the ended child stays.
	pid = check_fork();
	if(pid == 0)
		_exit(6);
	pid_t stopper = check_fork();
	if(stopper == 0) {
		raise(SIGSTOP);
		_exit(0);
	}
	memset(&info, 0, sizeof(info));
	CHECK(waitid(P_ALL, 0, &info, WSTOPPED) == 0);
	CHECK(info.si_pid == stopper && info.si_code == CLD_STOPPED && info.si_status == SIGSTOP);
	CHECK(waitid(P_PID, pid, &info, WSTOPPED | WNOHANG) == 0 && info.si_pid == 0);
	CHECK_ERROR(waitid(P_ALL, 0, &info, WNOHANG), EINVAL);
	CHECK(kill(stopper, SIGCONT) == 0);
	CHECK_CHILD(stopper);
	CHECK(waitpid(pid, &status, 0) == pid && WEXITSTATUS(status) == 6);
}

// How much memory each child of `listed_until_waited` writes: the kernel
// frees it while it finishes the child, which then lasts long enough for
// the parent's looks to fall in it.
#define ENDING_BYTES (16 << 20)

// Whether /processes lists process `pid`.
static int listed(pid_t pid) {
	char name[24];
	snprintf(name, sizeof(name), "%d", (int)pid);
	DIR *dir = opendir("/processes");
	CHECK(dir != NULL);
	if(!dir)
		return 0;
	int found = 0;
	for(struct dirent *entry; !found && (entry = readdir(dir));)
		found = !strcmp(entry->d_name, name);
	closedir(dir);
	return found;
}

// Looks at child `pid` in /processes until its status says it is a
// zombie, for at most 10 seconds: by its status, and at every other look
// in the listing, which ps(1) walks. Whether it said so; a look that does
// not find the child fails the check.
static int watched_to_zombie(pid_t pid) {
	char path[64], text[4096] = "";
	snprintf(path, sizeof(path), "/processes/%d/status", (int)pid);
	long long deadline = check_now_ns() + 10000000000LL;
	for(int look = 0; check_now_ns() < deadline; look++) {
		if(look % 2) {
			if(!listed(pid)) {
				CHECK(!"the child is in the listing of /processes");
				return 0;
			}
			continue;
		}
		int fd = open(path, O_RDONLY | O_CLOEXEC);
		CHECK(fd >= 0);
		if(fd < 0)
			return 0;
		ssize_t got = read(fd, text, sizeof(text) - 1);
		close(fd);
		text[got > 0 ? got : 0] = 0;
		if(strstr(text, "\nrun: zombie\n"))
			return 1;
	}
	CHECK(strstr(text, "\nrun: zombie\n") != NULL);
	return 0;
}

// A child is under /processes from its fork until its parent waits for
// it, as on Linux, also while the kernel finishes its end, and its status
// says zombie only once waitpid can take it (ADR 0927). Each child exits
// on another CPU than this process, which looks at it meanwhile.
static void listed_until_waited(void) {
	cpu_set_t all, here, there;
	CPU_ZERO(&all);
	CHECK(sched_getaffinity(0, sizeof(all), &all) == 0);
	int first = -1, second = -1;
	for(int cpu = 0; cpu < CPU_SETSIZE && second < 0; cpu++) {
		if(!CPU_ISSET(cpu, &all))
			continue;
		if(first < 0)
			first = cpu;
		else
			second = cpu;
	}
	CPU_ZERO(&here);
	CPU_ZERO(&there);
	if(second >= 0) {
		CPU_SET(first, &here);
		CPU_SET(second, &there);
		CHECK(sched_setaffinity(0, sizeof(here), &here) == 0);
	}
	for(int round = 0; round < 8; round++) {
		int gate[2];
		CHECK(pipe(gate) == 0);
		pid_t pid = check_fork();
		if(pid == 0) {
			close(gate[1]);
			if(second >= 0 && sched_setaffinity(0, sizeof(there), &there) != 0)
				_exit(1);
			char *memory = mmap(NULL, ENDING_BYTES, PROT_READ | PROT_WRITE,
					MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
			if(memory == MAP_FAILED)
				_exit(2);
			memset(memory, 1, ENDING_BYTES);
			char byte;
			// The memory is read, so that its writes are not left out.
			_exit(read(gate[0], &byte, 1) == 1 && memory[ENDING_BYTES - 1] == 1 ? 0 : 3);
		}
		close(gate[0]);
		CHECK(write(gate[1], "x", 1) == 1);
		close(gate[1]);
		int status = 0;
		pid_t waited = 0;
		if(watched_to_zombie(pid)) {
			// A zombie is a child its parent can wait for at once.
			waited = waitpid(pid, &status, WNOHANG);
			CHECK(waited == pid);
		}
		if(waited != pid)
			status = check_wait(pid);
		CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
		if(waited != pid || !WIFEXITED(status) || WEXITSTATUS(status) != 0) {
			printf("%s: round %d's child %d failed\n", check_name, round, (int)pid);
			break;
		}
	}
	CHECK(sched_setaffinity(0, sizeof(all), &all) == 0);
}

// Descriptors are copied, and a copy shares its description's offset.
static void descriptors(void) {
	int fd = open("/tmp/fork-offset", O_RDWR | O_CREAT | O_TRUNC, 0644);
	CHECK(fd >= 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		CHECK(write(fd, "child", 5) == 5);
		check_exit_child();
	}
	CHECK_CHILD(pid);
	CHECK(lseek(fd, 0, SEEK_CUR) == 5);
	CHECK(write(fd, "parent", 6) == 6);
	char buffer[16] = {0};
	CHECK(pread(fd, buffer, sizeof(buffer) - 1, 0) == 11);
	CHECK(strcmp(buffer, "childparent") == 0);
	close(fd);
	unlink("/tmp/fork-offset");
}

// A child's descriptor is a capability derived from its parent's, so the
// parent's revoke takes it from the child, even while the child's calls
// use it. The child has one thread, so each of its calls on the
// directory borrows it without counting a reference, and the revoke
// waits for those calls to count theirs before it deletes (ADR 0414): the
// child's opens then fail, and the parent's own descriptor stays.
static void revoked_while_used(void) {
	CHECK(mkdir("/tmp/fork-revoke", 0755) == 0);
	int made = open("/tmp/fork-revoke/f", O_WRONLY | O_CREAT | O_EXCL, 0644);
	CHECK(made >= 0);
	close(made);
	int dir = open("/tmp/fork-revoke", O_RDONLY | O_DIRECTORY);
	CHECK(dir >= 0);
	int fds[2];
	CHECK(pipe(fds) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		close(fds[0]);
		// Opens beneath it until it goes, for 60 s at most.
		struct timespec start, now;
		clock_gettime(CLOCK_MONOTONIC, &start);
		for(long opened = 1;; opened++) {
			int fd = openat(dir, "f", O_RDONLY);
			if(fd < 0)
				_exit(opened > 100 && errno == EBADF ? 0 : 1);
			close(fd);
			if(opened == 100)
				CHECK(write(fds[1], "r", 1) == 1);
			clock_gettime(CLOCK_MONOTONIC, &now);
			if(now.tv_sec - start.tv_sec > 60)
				_exit(2);
		}
	}
	close(fds[1]);
	char ready;
	CHECK(read(fds[0], &ready, 1) == 1);
	CHECK(radix_capability_revoke(RADIX_STARTUP_SLOT_FD_BASE + (uint32_t)dir) == 0);
	CHECK_CHILD(pid);
	int fd = openat(dir, "f", O_RDONLY);
	CHECK(fd >= 0);
	close(fd);
	close(fds[0]);
	close(dir);
	CHECK(unlink("/tmp/fork-revoke/f") == 0 && rmdir("/tmp/fork-revoke") == 0);
}

// A child whose parent ends loses its parent, and its process group and
// session stay.
static void orphans(void) {
	int fds[2];
	CHECK(pipe(fds) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		pid_t middle = getpid();
		pid_t grandchild = fork();
		if(grandchild == 0) {
			close(fds[0]);
			// Until its parent has gone.
			while(getppid() == middle)
				check_sleep_ms(5);
			pid_t ids[3] = {getppid(), getpgrp(), getsid(0)};
			write(fds[1], ids, sizeof(ids));
			_exit(0);
		}
		_exit(grandchild > 0 ? 0 : 1);
	}
	close(fds[1]);
	CHECK_CHILD(pid);
	pid_t ids[3];
	CHECK(read(fds[0], ids, sizeof(ids)) == sizeof(ids));
	CHECK(ids[0] != pid);
	CHECK(ids[1] == getpgrp() && ids[2] == getsid(0));
	close(fds[0]);
}

// A process that adopts orphans (adopt_orphans, Linux's
// PR_SET_CHILD_SUBREAPER) becomes the parent of a grandchild whose parent
// ends, and waits for it: the method says what the flag was before.
static void adopted(void) {
	pid_t pid = check_fork();
	if(pid == 0) {
		struct radix_process_adopt_orphans_results was;
		if(radix_process_adopt_orphans(RADIX_STARTUP_SLOT_PROCESS, true, &was) != 0 || was.was)
			_exit(1);
		if(radix_process_adopt_orphans(RADIX_STARTUP_SLOT_PROCESS, true, &was) != 0 || !was.was)
			_exit(2);
		pid_t reaper = getpid();
		pid_t middle = fork();
		if(middle == 0) {
			pid_t grandchild = fork();
			if(grandchild == 0) {
				// Until its parent has gone, and it is the reaper's.
				while(getppid() != reaper)
					check_sleep_ms(5);
				_exit(9);
			}
			_exit(grandchild > 0 ? 0 : 1);
		}
		int status;
		if(middle < 0 || waitpid(middle, &status, 0) != middle || !WIFEXITED(status) ||
				WEXITSTATUS(status) != 0)
			_exit(3);
		// The grandchild is this process's child now.
		pid_t ended = waitpid(-1, &status, 0);
		if(ended <= 0 || ended == middle || !WIFEXITED(status) || WEXITSTATUS(status) != 9)
			_exit(4);
		if(radix_process_adopt_orphans(RADIX_STARTUP_SLOT_PROCESS, false, &was) != 0 || !was.was)
			_exit(5);
		_exit(0);
	}
	CHECK_CHILD(pid);
}

// What the handler of a round's child found, in memory the round's parent
// sees: getpid() there, and what pthread_kill(pthread_self(), 0) gave.
struct child_found {
	_Atomic pid_t pid;
	_Atomic int self;
};
static struct child_found *found;

// The handler of a child that a signal reaches as it starts: notes what
// it finds itself to be, then ends its process as the signal's default
// would, as PHP's handlers do.
static void end_as_default(int number) {
	atomic_store(&found->pid, getpid());
	atomic_store(&found->self, pthread_kill(pthread_self(), 0));
	struct sigaction action;
	memset(&action, 0, sizeof(action));
	action.sa_handler = SIG_DFL;
	sigaction(number, &action, NULL);
	sigset_t set;
	sigemptyset(&set);
	sigaddset(&set, number);
	sigprocmask(SIG_UNBLOCK, &set, NULL);
	kill(getpid(), number);
}

// A round of `signal_at_start`, in a child of the test: forks a child
// that spins, as PHP's pcntl test does, and sends it SIGTERM at once.
// Exits 0 if the child ended by it, its handler having found the child's
// own numbers, and otherwise with what went wrong.
static void signal_round(void) {
	struct sigaction action;
	memset(&action, 0, sizeof(action));
	action.sa_handler = end_as_default;
	sigemptyset(&action.sa_mask);
	if(sigaction(SIGTERM, &action, NULL) != 0)
		_exit(10);
	atomic_store(&found->pid, 0);
	atomic_store(&found->self, -1);
	pid_t pid = fork();
	if(pid == 0) {
		long long deadline = check_now_ns() + 2000000000LL;
		while(check_now_ns() < deadline) {
		}
		_exit(3);
	}
	if(pid < 0 || kill(pid, SIGTERM) != 0)
		_exit(11);
	int status;
	pid_t got;
	do {
		got = waitpid(pid, &status, 0);
	} while(got < 0 && errno == EINTR);
	if(got != pid || !WIFSIGNALED(status) || WTERMSIG(status) != SIGTERM)
		_exit(12);
	if(atomic_load(&found->pid) != pid)
		_exit(13);
	if(atomic_load(&found->self) != 0)
		_exit(14);
	_exit(0);
}

// A signal that reaches a child as it starts, before it has run a line of
// its own, is taken by the child as itself: its handler finds the child's
// process and thread numbers, so one that ends its process as the
// signal's default would, with kill(getpid()), as PHP's handlers do, ends
// the child and not the parent (PHP's ext/pcntl/tests/001.phpt). In most
// rounds the signal comes before the child has run; half run on one CPU
// and half on all, which order parent and child differently. Each round's
// parent is a child of the test, so a signal that went astray ends that
// parent, not the test, and the round's child spins for 2 s at most.
static void signal_at_start(void) {
	found = mmap(NULL, sizeof(*found), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(found != MAP_FAILED);
	if(found == MAP_FAILED)
		return;
	cpu_set_t all, one;
	CPU_ZERO(&all);
	CHECK(sched_getaffinity(0, sizeof(all), &all) == 0);
	int first = 0;
	while(first < CPU_SETSIZE - 1 && !CPU_ISSET(first, &all))
		first++;
	CPU_ZERO(&one);
	CPU_SET(first, &one);
	for(int round = 0; round < 40; round++) {
		pid_t parent = check_fork();
		if(parent == 0) {
			if(round % 2 && sched_setaffinity(0, sizeof(one), &one) != 0)
				_exit(15);
			signal_round();
		}
		int status = check_wait(parent);
		if(!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
			printf("%s: round %d's parent ended with status %#x\n", check_name, round, status);
			CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
			break;
		}
	}
	CHECK(munmap(found, sizeof(*found)) == 0);
}

// Many forks one after another: each child's memory comes back.
static void many(void) {
	for(int i = 0; i < 200; i++) {
		pid_t pid = fork();
		if(pid == 0)
			_exit(i & 0x7f);
		if(pid < 0) {
			CHECK(pid > 0);
			return;
		}
		int status = check_wait(pid);
		if(!WIFEXITED(status) || WEXITSTATUS(status) != (i & 0x7f)) {
			CHECK(WIFEXITED(status) && WEXITSTATUS(status) == (i & 0x7f));
			return;
		}
	}
}

// What /processes/<pid>/memory says of `pid`, in KiB.
struct memory {
	long own, program, shared;
};

static struct memory memory_of(pid_t pid) {
	char path[64], text[256];
	snprintf(path, sizeof(path), "/processes/%d/memory", (int)pid);
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	ssize_t got = fd < 0 ? -1 : read(fd, text, sizeof(text) - 1);
	if(fd >= 0)
		close(fd);
	text[got < 0 ? 0 : got] = 0;
	struct memory memory;
	CHECK(sscanf(text, "private_memory: %ld KiB\nprogram_memory: %ld KiB\nshared_memory: %ld KiB\n",
			&memory.own, &memory.program, &memory.shared) == 3);
	return memory;
}

// Whether `now` is `by` KiB more than `before`, give or take the few pages
// a call or two may touch.
static int grew(long before, long now, long by) {
	long off = now - before - by;
	return off >= -64 && off <= 64;
}

static void touch(unsigned char *from, size_t length) {
	for(size_t at = 0; at < length; at += 4096)
		from[at] = (unsigned char)(at >> 12);
}

// A process's own pages, those it shares with a child until either writes
// them, and a shared mapping's.
static void held_alone_or_shared(void) {
	enum { KIB = 4096 };
	struct memory before = memory_of(getpid());
	unsigned char *own = mmap(NULL, KIB << 10, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	unsigned char *both = mmap(NULL, KIB << 10, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
	CHECK(own != MAP_FAILED && both != MAP_FAILED);
	struct memory untouched = memory_of(getpid());
	CHECK(grew(before.own, untouched.own, 0) && grew(before.shared, untouched.shared, 0));
	touch(own, KIB << 10);
	touch(both, KIB << 10);
	struct memory touched = memory_of(getpid());
	CHECK(grew(before.own, touched.own, KIB) && grew(before.shared, touched.shared, KIB));

	int go[2], done[2];
	CHECK(pipe(go) == 0 && pipe(done) == 0);
	pid_t pid = check_fork();
	if(pid == 0) {
		char byte = 0;
		CHECK(read(go[0], &byte, 1) == 1);
		touch(own, KIB << 10);
		CHECK(write(done[1], &byte, 1) == 1);
		CHECK(read(go[0], &byte, 1) == 1);
		check_exit_child();
	}
	char byte = 0;
	// The two share every page neither has written since.
	struct memory parent = memory_of(getpid()), child = memory_of(pid);
	CHECK(parent.own < 1024 && parent.shared >= 2 * KIB);
	CHECK(child.own < 1024 && child.shared >= 2 * KIB);
	CHECK(write(go[1], &byte, 1) == 1 && read(done[0], &byte, 1) == 1);
	// The child copied the 4 MiB it wrote, which leaves the first pages the
	// parent's alone. What both write of a shared mapping stays shared.
	parent = memory_of(getpid()), child = memory_of(pid);
	CHECK(parent.own >= KIB && child.own >= KIB);
	CHECK(parent.shared >= KIB && child.shared >= KIB);
	CHECK(write(go[1], &byte, 1) == 1);
	CHECK_CHILD(pid);
	struct memory after = memory_of(getpid());
	CHECK(grew(touched.own, after.own, 0) && grew(touched.shared, after.shared, 0));
	munmap(own, KIB << 10);
	munmap(both, KIB << 10);
	after = memory_of(getpid());
	CHECK(grew(before.own, after.own, 0) && grew(before.shared, after.shared, 0));
	for(int end = 0; end < 2; end++) {
		close(go[end]);
		close(done[end]);
	}
}

// The pages of a program's file that cannot change are the program's, until
// the process makes one writable and writes it.
static void held_of_a_program(void) {
	enum { KIB = 4096 };
	int fd = open("/system/commands/systools", O_RDONLY | O_CLOEXEC);
	CHECK(fd >= 0);
	struct memory before = memory_of(getpid());
	CHECK(before.program > 0);
	unsigned char *file = mmap(NULL, KIB << 10, PROT_READ, MAP_PRIVATE, fd, 0);
	close(fd);
	CHECK(file != MAP_FAILED);
	unsigned sum = 0;
	for(size_t at = 0; at < KIB << 10; at += 4096)
		sum += ((volatile unsigned char *)file)[at];
	CHECK(sum > 0);
	struct memory now = memory_of(getpid());
	CHECK(grew(before.program, now.program, KIB) && grew(before.own, now.own, 0));
	CHECK(mprotect(file, KIB << 10, PROT_READ | PROT_WRITE) == 0);
	now = memory_of(getpid());
	CHECK(grew(before.program, now.program, KIB) && grew(before.own, now.own, 0));
	touch(file, KIB << 9);
	now = memory_of(getpid());
	CHECK(grew(before.program, now.program, KIB / 2) && grew(before.own, now.own, KIB / 2));
	munmap(file, KIB << 10);
	now = memory_of(getpid());
	CHECK(grew(before.program, now.program, 0) && grew(before.own, now.own, 0));
}

int main(void) {
	check_start("fork");
	RUN(copies);
	RUN(shares);
	RUN(shares_new_pages);
	RUN(shared_semaphores);
	RUN(shared_mutex);
	RUN(statuses);
	RUN(waits);
	RUN(listed_until_waited);
	RUN(descriptors);
	RUN(revoked_while_used);
	RUN(orphans);
	RUN(adopted);
	RUN(signal_at_start);
	RUN(many);
	RUN(held_alone_or_shared);
	RUN(held_of_a_program);
	return check_end();
}
