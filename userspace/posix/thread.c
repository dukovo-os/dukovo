// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// POSIX threads: creating and joining them, mutexes and condition
// variables, whose signals all arrive, thread-local storage, detached
// threads, where a thread's stack is, signals to a thread, a heap that the
// child of a fork can use, thread names, descriptors two threads open at
// once, the memory of threads that have ended, which the process gets
// back, a process that exits while another of its threads spins, and
// signals to threads that move from CPU to CPU.

#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <ucontext.h>

#include "check.h"

enum { THREADS = 8, ROUNDS = 2000, SIGNAL_ROUNDS = 50 };

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static long counter;
static atomic_long atomic_counter;
static _Thread_local int mine = 7;

static void *count(void *argument) {
	for(int i = 0; i < ROUNDS; i++) {
		pthread_mutex_lock(&lock);
		counter++;
		pthread_mutex_unlock(&lock);
		atomic_fetch_add(&atomic_counter, 1);
	}
	// Each thread has its own copy, which starts as the program's.
	int ok = mine == 7;
	mine = (int)(intptr_t)argument;
	sched_yield();
	ok = ok && mine == (int)(intptr_t)argument;
	return (void *)(intptr_t)(ok ? 100 + (intptr_t)argument : -1);
}

static void counts(void) {
	pthread_t threads[THREADS];
	for(intptr_t i = 0; i < THREADS; i++)
		CHECK(pthread_create(&threads[i], NULL, count, (void *)i) == 0);
	for(intptr_t i = 0; i < THREADS; i++) {
		void *result = NULL;
		CHECK(pthread_join(threads[i], &result) == 0);
		CHECK((intptr_t)result == 100 + i);
	}
	CHECK(counter == THREADS * ROUNDS);
	CHECK(atomic_load(&atomic_counter) == THREADS * ROUNDS);
	CHECK(mine == 7);
}

static pthread_cond_t changed = PTHREAD_COND_INITIALIZER;
static int turn;

static void *ping(void *argument) {
	int me = (int)(intptr_t)argument;
	for(int i = 0; i < 1000; i++) {
		pthread_mutex_lock(&lock);
		while(turn % 2 != me)
			pthread_cond_wait(&changed, &lock);
		turn++;
		pthread_cond_broadcast(&changed);
		pthread_mutex_unlock(&lock);
	}
	return NULL;
}

static void conditions(void) {
	pthread_t threads[2];
	turn = 0;
	for(intptr_t i = 0; i < 2; i++)
		CHECK(pthread_create(&threads[i], NULL, ping, (void *)i) == 0);
	for(int i = 0; i < 2; i++)
		CHECK(pthread_join(threads[i], NULL) == 0);
	CHECK(turn == 2000);
	// A timed wait that times out.
	struct timespec until;
	clock_gettime(CLOCK_REALTIME, &until);
	until.tv_nsec += 20000000;
	if(until.tv_nsec >= 1000000000) {
		until.tv_sec++;
		until.tv_nsec -= 1000000000;
	}
	pthread_mutex_lock(&lock);
	CHECK(pthread_cond_timedwait(&changed, &lock, &until) == ETIMEDOUT);
	pthread_mutex_unlock(&lock);
	CHECK(pthread_mutex_trylock(&lock) == 0);
	CHECK(pthread_mutex_trylock(&lock) == EBUSY);
	pthread_mutex_unlock(&lock);
}

enum { GIVERS = 2, TAKERS = 4, GIVEN = 20000, TAKEN = GIVERS * GIVEN / TAKERS };

// Things that some threads give and others take, with a signal for each.
static struct {
	pthread_mutex_t lock;
	pthread_cond_t some;
	int there;
	atomic_int finished;
} hand = {PTHREAD_MUTEX_INITIALIZER, PTHREAD_COND_INITIALIZER, 0, 0};

static void *gives(void *argument) {
	(void)argument;
	for(int i = 0; i < GIVEN; i++) {
		pthread_mutex_lock(&hand.lock);
		hand.there++;
		pthread_mutex_unlock(&hand.lock);
		// With the lock free, a taker may come between.
		pthread_cond_signal(&hand.some);
		// The takers catch up, and wait.
		if(i % 4 == 0)
			sched_yield();
	}
	return NULL;
}

// Takes its share. If `argument` is set, its waits end by their time too.
static void *takes(void *argument) {
	for(int i = 0; i < TAKEN; i++) {
		pthread_mutex_lock(&hand.lock);
		while(!hand.there) {
			struct timespec until;
			clock_gettime(CLOCK_REALTIME, &until);
			until.tv_nsec += 50000;
			if(until.tv_nsec >= 1000000000) {
				until.tv_sec++;
				until.tv_nsec -= 1000000000;
			}
			if(argument)
				pthread_cond_timedwait(&hand.some, &hand.lock, &until);
			else
				pthread_cond_wait(&hand.some, &hand.lock);
		}
		hand.there--;
		pthread_mutex_unlock(&hand.lock);
	}
	atomic_fetch_add(&hand.finished, 1);
	return NULL;
}

// No signal is lost: as many things are taken as were given, and a taker
// that slept through its signal would wait for good.
static void signals_arrive(void) {
	pthread_t givers[GIVERS], takers[TAKERS];
	for(intptr_t i = 0; i < TAKERS; i++)
		CHECK(pthread_create(&takers[i], NULL, takes, (void *)(i % 2)) == 0);
	for(int i = 0; i < GIVERS; i++)
		CHECK(pthread_create(&givers[i], NULL, gives, NULL) == 0);
	for(int i = 0; i < GIVERS; i++)
		CHECK(pthread_join(givers[i], NULL) == 0);
	for(int i = 0; i < 20000 && atomic_load(&hand.finished) < TAKERS; i++)
		check_sleep_ms(1);
	CHECK(atomic_load(&hand.finished) == TAKERS);
	if(atomic_load(&hand.finished) < TAKERS)
		return;
	for(int i = 0; i < TAKERS; i++)
		CHECK(pthread_join(takers[i], NULL) == 0);
	CHECK(hand.there == 0);
}

enum { SLEEPERS = 4, BEDS = 200, OTHERS = 0xa5 };

struct bed {
	pthread_mutex_t lock;
	pthread_cond_t morning;
	int asleep;
	int up;
};

static void *sleeps(void *argument) {
	struct bed *bed = argument;
	pthread_mutex_lock(&bed->lock);
	bed->asleep++;
	while(!bed->up)
		pthread_cond_wait(&bed->morning, &bed->lock);
	pthread_mutex_unlock(&bed->lock);
	return NULL;
}

// A condition is its owner's again as soon as those that wait on it are
// woken, and its memory something else's: they write nothing to it as they
// leave.
static void conditions_end(void) {
	for(int round = 0; round < BEDS; round++) {
		struct bed bed = {.lock = PTHREAD_MUTEX_INITIALIZER, .morning = PTHREAD_COND_INITIALIZER};
		pthread_t threads[SLEEPERS];
		for(int i = 0; i < SLEEPERS; i++)
			CHECK(pthread_create(&threads[i], NULL, sleeps, &bed) == 0);
		pthread_mutex_lock(&bed.lock);
		while(bed.asleep < SLEEPERS) {
			pthread_mutex_unlock(&bed.lock);
			sched_yield();
			pthread_mutex_lock(&bed.lock);
		}
		bed.up = 1;
		CHECK(pthread_cond_broadcast(&bed.morning) == 0);
		CHECK(pthread_cond_destroy(&bed.morning) == 0);
		memset(&bed.morning, OTHERS, sizeof(bed.morning));
		pthread_mutex_unlock(&bed.lock);
		for(int i = 0; i < SLEEPERS; i++)
			CHECK(pthread_join(threads[i], NULL) == 0);
		unsigned char *bytes = (unsigned char *)&bed.morning;
		for(size_t i = 0; i < sizeof(bed.morning); i++)
			CHECK(bytes[i] == OTHERS);
	}
}

// A condition counts its signals in its first four bytes. One that brings
// the count from its last number to 0 wakes too.
static void signals_wrap(void) {
	struct bed bed = {.lock = PTHREAD_MUTEX_INITIALIZER, .morning = PTHREAD_COND_INITIALIZER};
	memset(&bed.morning, 0xff, sizeof(uint32_t));
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, sleeps, &bed) == 0);
	pthread_mutex_lock(&bed.lock);
	while(!bed.asleep) {
		pthread_mutex_unlock(&bed.lock);
		check_sleep_ms(1);
		pthread_mutex_lock(&bed.lock);
	}
	bed.up = 1;
	CHECK(pthread_cond_signal(&bed.morning) == 0);
	pthread_mutex_unlock(&bed.lock);
	CHECK(pthread_join(thread, NULL) == 0);
}

static atomic_int detached_ran;

static void *detached(void *argument) {
	(void)argument;
	atomic_store(&detached_ran, 1);
	pthread_exit(NULL);
}

static void *self(void *argument) {
	*(pthread_t *)argument = pthread_self();
	return NULL;
}

static void lives(void) {
	pthread_attr_t attr;
	pthread_attr_init(&attr);
	pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
	pthread_t thread;
	CHECK(pthread_create(&thread, &attr, detached, NULL) == 0);
	pthread_attr_destroy(&attr);
	for(int i = 0; i < 1000 && !atomic_load(&detached_ran); i++)
		check_sleep_ms(1);
	CHECK(atomic_load(&detached_ran));
	pthread_t seen;
	CHECK(pthread_create(&thread, NULL, self, &seen) == 0);
	CHECK(pthread_join(thread, NULL) == 0);
	CHECK(pthread_equal(seen, thread) && !pthread_equal(seen, pthread_self()));
	// A thread with a stack size of its own.
	pthread_attr_init(&attr);
	CHECK(pthread_attr_setstacksize(&attr, 1 << 20) == 0);
	CHECK(pthread_create(&thread, &attr, self, &seen) == 0);
	CHECK(pthread_join(thread, NULL) == 0);
	pthread_attr_destroy(&attr);
	// The first thread has the process's number, as on Linux.
	CHECK(gettid() == getpid());
}

// What pthread_getattr_np says of the calling thread's stack: a range that
// holds this call's frame.
static void own_stack(char **lowest, size_t *size, size_t *guard) {
	pthread_attr_t attr;
	void *address = NULL;
	CHECK(pthread_getattr_np(pthread_self(), &attr) == 0);
	CHECK(pthread_attr_getstack(&attr, &address, size) == 0);
	CHECK(pthread_attr_getguardsize(&attr, guard) == 0);
	CHECK(pthread_attr_destroy(&attr) == 0);
	*lowest = address;
	char *here = __builtin_frame_address(0);
	CHECK(here > *lowest && here < *lowest + *size);
}

static void *touches_its_stack(void *argument) {
	size_t *asked = argument;
	char *lowest;
	size_t size, guard;
	own_stack(&lowest, &size, &guard);
	CHECK(size == *asked && guard > 0);
	// Its lowest byte is the thread's to use, not the guard's.
	*(volatile char *)lowest = 1;
	return NULL;
}

static void *given_a_stack(void *argument) {
	char *lowest;
	size_t size, guard;
	own_stack(&lowest, &size, &guard);
	CHECK(lowest == argument && guard == 0);
	return NULL;
}

static void stacks(void) {
	char *lowest;
	size_t size, guard;
	own_stack(&lowest, &size, &guard);
	CHECK(size >= 1 << 20);
	pthread_attr_t attr;
	pthread_t thread;
	size_t asked = 256 << 10;
	CHECK(pthread_attr_init(&attr) == 0);
	CHECK(pthread_attr_setstacksize(&attr, asked) == 0);
	CHECK(pthread_create(&thread, &attr, touches_its_stack, &asked) == 0);
	CHECK(pthread_join(thread, NULL) == 0);
	// A stack of the caller's own has no guard.
	void *mine_to_give = mmap(NULL, asked, PROT_READ | PROT_WRITE,
			MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(mine_to_give != MAP_FAILED);
	CHECK(pthread_attr_setstack(&attr, mine_to_give, asked) == 0);
	CHECK(pthread_create(&thread, &attr, given_a_stack, mine_to_give) == 0);
	CHECK(pthread_join(thread, NULL) == 0);
	CHECK(munmap(mine_to_give, asked) == 0);
	CHECK(pthread_attr_destroy(&attr) == 0);
}

static volatile pthread_t caught_on;
static atomic_int caught;

static void on_signal(int signal) {
	(void)signal;
	caught_on = pthread_self();
	atomic_store(&caught, 1);
}

static atomic_int stop;

static void *waits(void *argument) {
	(void)argument;
	while(!atomic_load(&stop))
		check_sleep_ms(1);
	return NULL;
}

// A signal sent to a thread runs its handler on that thread, even one
// sent right after pthread_create, which the C library holds until the
// thread is set up: a handler that ran earlier would find no thread
// pointer, and pthread_self in it would fault.
static void signals(void) {
	signal(SIGUSR1, on_signal);
	for(int round = 0; round < SIGNAL_ROUNDS; round++) {
		atomic_store(&caught, 0);
		pthread_t thread;
		CHECK(pthread_create(&thread, NULL, waits, NULL) == 0);
		CHECK(pthread_kill(thread, SIGUSR1) == 0);
		for(int i = 0; i < 1000 && !atomic_load(&caught); i++)
			check_sleep_ms(1);
		CHECK(atomic_load(&caught) && pthread_equal(caught_on, thread));
		atomic_store(&stop, 1);
		CHECK(pthread_join(thread, NULL) == 0);
		// For the next one that waits (names' waiter, which must not
		// end while it is named).
		atomic_store(&stop, 0);
	}
	signal(SIGUSR1, SIG_DFL);
}

// fork in a program with threads: the child has only the thread that
// called fork.
static void *forks(void *argument) {
	(void)argument;
	pid_t pid = fork();
	if(pid == 0)
		_exit(counter == THREADS * ROUNDS ? 0 : 1);
	int status;
	waitpid(pid, &status, 0);
	return (void *)(intptr_t)(WIFEXITED(status) && WEXITSTATUS(status) == 0);
}

static void forking(void) {
	pthread_t thread;
	fflush(stdout);
	CHECK(pthread_create(&thread, NULL, forks, NULL) == 0);
	void *result = NULL;
	CHECK(pthread_join(thread, &result) == 0 && result == (void *)1);
}

enum { FORKS = 500, ALLOCATING = 2, HELD = 32, LARGEST = 8192 };

// Allocates and frees blocks of many sizes until the test stops it.
static void *allocates(void *argument) {
	unsigned int random = (unsigned int)(intptr_t)argument;
	// Volatile, or the compiler may leave out the blocks that nothing uses.
	void *volatile held[HELD] = {NULL};
	while(!atomic_load_explicit(&stop, memory_order_relaxed)) {
		random = random * 1103515245 + 12345;
		int slot = random >> 8 & (HELD - 1);
		free(held[slot]);
		held[slot] = malloc(1 + (random >> 13) % LARGEST);
	}
	for(int i = 0; i < HELD; i++)
		free(held[i]);
	return NULL;
}

// The child of a fork can allocate, whatever the other threads of the
// program did with the heap at that moment, as it can with glibc and musl:
// execvp allocates, and so do most programs that run another. A child that
// waits for a thread it does not have is ended by its alarm.
static void children_allocate(void) {
	pthread_t threads[ALLOCATING];
	for(intptr_t i = 0; i < ALLOCATING; i++)
		CHECK(pthread_create(&threads[i], NULL, allocates, (void *)(i + 1)) == 0);
	int before = check_failures;
	for(int i = 0; i < FORKS && check_failures == before; i++) {
		pid_t pid = check_fork();
		if(pid == 0) {
			alarm(10);
			for(size_t size = 16; size <= 16 * LARGEST; size *= 2) {
				void *volatile block = malloc(size);
				CHECK(block != NULL);
				free(block);
			}
			check_exit_child();
		}
		CHECK_CHILD(pid);
	}
	atomic_store(&stop, 1);
	for(int i = 0; i < ALLOCATING; i++)
		CHECK(pthread_join(threads[i], NULL) == 0);
	atomic_store(&stop, 0);
}

static void *named(void *argument) {
	char name[16];
	// A new thread has its process's name, until it names itself.
	int ok = pthread_getname_np(pthread_self(), name, sizeof(name)) == 0 && !strcmp(name, "thread");
	ok = ok && pthread_setname_np(pthread_self(), (const char *)argument) == 0;
	return (void *)(intptr_t)ok;
}

// pthread_setname_np and pthread_getname_np, with Linux's limit of 15
// bytes.
static void names(void) {
	char name[16];
	CHECK(pthread_getname_np(pthread_self(), name, sizeof(name)) == 0);
	CHECK(!strcmp(name, "thread"));
	CHECK(pthread_setname_np(pthread_self(), "main thread") == 0);
	CHECK(pthread_getname_np(pthread_self(), name, sizeof(name)) == 0);
	CHECK(!strcmp(name, "main thread"));
	CHECK(pthread_getname_np(pthread_self(), name, 11) == ERANGE);
	CHECK(pthread_getname_np(pthread_self(), name, 12) == 0 && !strcmp(name, "main thread"));
	CHECK(pthread_setname_np(pthread_self(), "fifteen bytes!!") == 0);
	CHECK(pthread_setname_np(pthread_self(), "sixteen bytes!!!") == ERANGE);
	CHECK(pthread_setname_np(pthread_self(), "\xff") == EINVAL);
	CHECK(pthread_setname_np(pthread_self(), "naïve") == 0);
	CHECK(pthread_getname_np(pthread_self(), name, sizeof(name)) == 0 && !strcmp(name, "naïve"));
	// A thread names itself, and this one names another.
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, named, "worker") == 0);
	void *result = NULL;
	CHECK(pthread_join(thread, &result) == 0 && result == (void *)1);
	CHECK(pthread_create(&thread, NULL, waits, NULL) == 0);
	CHECK(pthread_setname_np(thread, "waiter") == 0);
	CHECK(pthread_getname_np(thread, name, sizeof(name)) == 0 && !strcmp(name, "waiter"));
	atomic_store(&stop, 1);
	CHECK(pthread_join(thread, NULL) == 0);
	atomic_store(&stop, 0);
}

enum { FILES_MADE = 10000 };

static atomic_int opening;

// Opens a directory and closes it again until `opening` is 0, each time
// in the lowest free descriptor, as the other thread's opens are too.
// Returns how many times it did, or -1 if an open failed.
static void *opens(void *argument) {
	(void)argument;
	intptr_t times = 0;
	while(atomic_load(&opening)) {
		int fd = open("/tmp", O_RDONLY | O_DIRECTORY);
		if(fd < 0)
			return (void *)-1;
		close(fd);
		times++;
	}
	return (void *)times;
}

// Two threads open files at once, each in the lowest free descriptor: a
// file made with O_EXCL is made by one open, which succeeds. The C
// library once let both threads choose the same descriptor, and the open
// that lost it, its file already made, chose another and opened again,
// to fail with EEXIST on its own file.
static void descriptors(void) {
	atomic_store(&opening, 1);
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, opens, NULL) == 0);
	char path[64];
	for(int i = 0; i < FILES_MADE; i++) {
		snprintf(path, sizeof(path), "/tmp/thread-file-%d", i);
		int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0644);
		CHECK(fd >= 0);
		if(fd >= 0)
			close(fd);
		CHECK(unlink(path) == 0);
		if(fd < 0)
			break;
	}
	atomic_store(&opening, 0);
	void *times = NULL;
	CHECK(pthread_join(thread, &times) == 0);
	CHECK((intptr_t)times > 0);
}

enum { ENDED = 300, STACK_USED = 16384 };

static atomic_int ended;

// Uses STACK_USED bytes of its stack, as a thread that does some work
// does, and counts itself among the ended.
static void *works(void *argument) {
	volatile char used[STACK_USED];
	memset((char *)used, 1, sizeof(used));
	atomic_fetch_add(&ended, 1);
	return argument;
}

// Waits until `count` threads in all have run works, for at most 10 s.
static void wait_ended(int count) {
	for(int i = 0; i < 10000 && atomic_load(&ended) < count; i++)
		check_sleep_ms(1);
	CHECK(atomic_load(&ended) >= count);
}

// Threads that end, joined, detached before they end and detached after
// they ended, ENDED of each, while the process's memory holds still: the
// C library gives back each thread's stack, its guard, its TLS and its
// key slots; kept, they would grow a server that starts a thread for each
// connection by some 25 KiB a connection for as long as it runs. A
// thread on a stack of its caller's (pthread_attr_setstack) leaves that
// stack to the caller, who can use it after the join.
static void given_back(void) {
	pthread_t thread;
	pthread_attr_t detach;
	pthread_attr_init(&detach);
	pthread_attr_setdetachstate(&detach, PTHREAD_CREATE_DETACHED);
	// The first round takes what the heap keeps for TCBs from then on.
	for(int i = 0; i < 20; i++) {
		CHECK(pthread_create(&thread, NULL, works, NULL) == 0);
		CHECK(pthread_join(thread, NULL) == 0);
	}
	atomic_store(&ended, 0);
	long before = check_anonymous_pages();
	CHECK(before > 0);
	for(int i = 0; i < ENDED; i++) {
		void *result = NULL;
		CHECK(pthread_create(&thread, NULL, works, &ended) == 0);
		CHECK(pthread_join(thread, &result) == 0 && result == &ended);
	}
	for(int i = 0; i < ENDED; i++) {
		CHECK(pthread_create(&thread, &detach, works, NULL) == 0);
		wait_ended(ENDED + i + 1);
	}
	for(int i = 0; i < ENDED; i++) {
		CHECK(pthread_create(&thread, NULL, works, NULL) == 0);
		wait_ended(2 * ENDED + i + 1);
		CHECK(pthread_detach(thread) == 0);
	}
	// The last detached threads' TCBs are freed by the next create.
	CHECK(pthread_create(&thread, NULL, works, NULL) == 0);
	CHECK(pthread_join(thread, NULL) == 0);
	long after = check_anonymous_pages();
	// 900 threads that kept what they used would hold over 5000 pages.
	if(after - before > 64)
		fprintf(stderr, "thread: %ld pages before %d threads ended, %ld after\n", before,
				3 * ENDED, after);
	CHECK(after - before <= 64);
	pthread_attr_destroy(&detach);

	static char own_stack[1 << 16] __attribute__((aligned(16)));
	pthread_attr_t attr;
	pthread_attr_init(&attr);
	CHECK(pthread_attr_setstack(&attr, own_stack, sizeof(own_stack)) == 0);
	CHECK(pthread_create(&thread, &attr, works, NULL) == 0);
	CHECK(pthread_join(thread, NULL) == 0);
	pthread_attr_destroy(&attr);
	memset(own_stack, 2, sizeof(own_stack));
	CHECK(own_stack[0] == 2 && own_stack[sizeof(own_stack) - 1] == 2);
}

// What the spinning thread and the test share, across the fork.
struct spinner {
	atomic_int spinning; // The thread has begun to spin.
	atomic_int release; // The test waited long enough and lets it go.
	atomic_int escaped; // The thread was let go: the exit never stopped it.
	cpu_set_t there; // The CPU it spins on.
};

static struct spinner *spinner;

// Spins on its own CPU, making no call to the kernel, until the process
// ends or the test lets it go.
static void *spins(void *argument) {
	(void)argument;
	if(CPU_COUNT(&spinner->there))
		CHECK(pthread_setaffinity_np(pthread_self(), sizeof(spinner->there), &spinner->there)
				== 0);
	atomic_store(&spinner->spinning, 1);
	while(!atomic_load_explicit(&spinner->release, memory_order_relaxed)) {
	}
	atomic_store(&spinner->escaped, 1);
	return NULL;
}

// A process ends while another of its threads spins on another CPU,
// making no call to the kernel: the kernel interrupts that CPU to stop
// the thread, which, running alone there, has no timer to bring it into
// the kernel. A child that has not ended in 10 s is let go, so a kernel
// that misses the thread fails the test and does not hold it.
static void spinning(void) {
	spinner = mmap(NULL, sizeof(*spinner), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS,
			-1, 0);
	CHECK(spinner != MAP_FAILED);
	if(spinner == MAP_FAILED)
		return;
	// The exiting thread on the first CPU and the spinning one on the
	// second, when there are two.
	cpu_set_t all, here;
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
	CPU_ZERO(&spinner->there);
	if(second >= 0) {
		CPU_SET(first, &here);
		CPU_SET(second, &spinner->there);
	}
	pid_t pid = check_fork();
	if(pid == 0) {
		if(second >= 0)
			CHECK(sched_setaffinity(0, sizeof(here), &here) == 0);
		pthread_t thread;
		CHECK(pthread_create(&thread, NULL, spins, NULL) == 0);
		long long deadline = check_now_ns() + 5000000000LL;
		while(!atomic_load(&spinner->spinning) && check_now_ns() < deadline)
			check_sleep_ms(1);
		CHECK(atomic_load(&spinner->spinning));
		exit(check_failures > 125 ? 125 : check_failures);
	}
	long long deadline = check_now_ns() + 10000000000LL;
	int status;
	pid_t got;
	while((got = waitpid(pid, &status, WNOHANG)) == 0 && check_now_ns() < deadline)
		check_sleep_ms(1);
	if(got != pid) {
		atomic_store(&spinner->release, 1);
		status = check_wait(pid);
	}
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	CHECK(!atomic_load(&spinner->escaped));
	munmap(spinner, sizeof(*spinner));
}

enum { MOVERS = 6, MOVED_CPUS = 16, MOVED_MS = 2000 };

// How the process of `moving` ends once a thread's registers, or the
// signal it sent itself, are not its own.
enum { WRONG_REGISTERS = 2, WRONG_THREAD = 3 };

static pthread_t movers[MOVERS];
static pthread_barrier_t movers_ready;
static atomic_int movers_stop;
static int moved_cpus[MOVED_CPUS];
static int moved_cpu_count;

// Where the thread's own stack is, and how many of its own signals it has
// handled.
static _Thread_local char *own_stack_near;
static _Thread_local volatile int own_handled;

// Ends the process if the registers that the handler returns to are not
// the thread's own: their stack pointer is then far from its stack.
static void on_moved(int signal, siginfo_t *info, void *context) {
	(void)info;
	const ucontext_t *state = context;
	intptr_t away = (intptr_t)state->uc_mcontext.gregs[REG_RSP] - (intptr_t)own_stack_near;
	if(away < -65536 || away > 65536)
		_exit(WRONG_REGISTERS);
	if(signal == SIGUSR1)
		own_handled++;
}

// Sends itself a signal, and the next thread another signal and to another
// CPU, again and again. The next thread is then most often in the kernel,
// on its way into a handler or out of one.
static void *moves(void *argument) {
	int index = (int)(intptr_t)argument;
	char here;
	own_stack_near = &here;
	pthread_barrier_wait(&movers_ready);
	pthread_t next = movers[(index + 1) % MOVERS];
	for(unsigned round = 0; !atomic_load(&movers_stop); round++) {
		int before = own_handled;
		pthread_kill(pthread_self(), SIGUSR1);
		if(own_handled != before + 1)
			_exit(WRONG_THREAD);
		cpu_set_t one;
		CPU_ZERO(&one);
		CPU_SET(moved_cpus[(round + (unsigned)index) % (unsigned)moved_cpu_count], &one);
		pthread_setaffinity_np(next, sizeof(one), &one);
		if(round % 8 == 0)
			pthread_kill(next, SIGUSR2);
	}
	// No thread ends while the one before it may still send it a signal.
	pthread_barrier_wait(&movers_ready);
	return NULL;
}

// A thread that moves to another CPU while the kernel sets up a handler
// for it, or returns from one, goes on with its own registers. The threads
// are a child's, which has 20 s, since a thread with wrong registers can
// end its process or never end.
static void moving(void) {
	cpu_set_t all;
	CPU_ZERO(&all);
	CHECK(sched_getaffinity(0, sizeof(all), &all) == 0);
	for(int cpu = 0; cpu < CPU_SETSIZE && moved_cpu_count < MOVED_CPUS; cpu++)
		if(CPU_ISSET(cpu, &all))
			moved_cpus[moved_cpu_count++] = cpu;
	CHECK(moved_cpu_count > 0);
	if(moved_cpu_count == 0)
		return;
	pid_t pid = check_fork();
	if(pid == 0) {
		struct sigaction action;
		memset(&action, 0, sizeof(action));
		action.sa_sigaction = on_moved;
		action.sa_flags = SA_SIGINFO | SA_RESTART;
		sigemptyset(&action.sa_mask);
		CHECK(sigaction(SIGUSR1, &action, NULL) == 0);
		CHECK(sigaction(SIGUSR2, &action, NULL) == 0);
		CHECK(pthread_barrier_init(&movers_ready, NULL, MOVERS + 1) == 0);
		for(intptr_t i = 0; i < MOVERS; i++)
			CHECK(pthread_create(&movers[i], NULL, moves, (void *)i) == 0);
		pthread_barrier_wait(&movers_ready);
		check_sleep_ms(MOVED_MS);
		atomic_store(&movers_stop, 1);
		pthread_barrier_wait(&movers_ready);
		for(int i = 0; i < MOVERS; i++)
			CHECK(pthread_join(movers[i], NULL) == 0);
		exit(check_failures != 0);
	}
	long long deadline = check_now_ns() + 20000000000LL;
	int status;
	pid_t got;
	while((got = waitpid(pid, &status, WNOHANG)) == 0 && check_now_ns() < deadline)
		check_sleep_ms(10);
	CHECK(got == pid);
	if(got != pid) {
		kill(pid, SIGKILL);
		check_wait(pid);
		return;
	}
	if(WIFSIGNALED(status))
		printf("thread: signal %d ended the threads that move\n", WTERMSIG(status));
	CHECK(WIFEXITED(status));
	CHECK(WEXITSTATUS(status) != WRONG_REGISTERS);
	CHECK(WEXITSTATUS(status) != WRONG_THREAD);
	CHECK(WEXITSTATUS(status) == 0);
}

int main(void) {
	check_start("thread");
	RUN(counts);
	RUN(conditions);
	RUN(signals_arrive);
	RUN(conditions_end);
	RUN(signals_wrap);
	RUN(lives);
	RUN(stacks);
	RUN(signals);
	RUN(forking);
	RUN(children_allocate);
	RUN(names);
	RUN(descriptors);
	RUN(given_back);
	RUN(spinning);
	RUN(moving);
	return check_end();
}
