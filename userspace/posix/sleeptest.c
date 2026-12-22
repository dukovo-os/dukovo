// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What a program sees of the machine's sleep (ADRs 1180 and 1181), for the
// `power-sleep` boot test: `sleeptest SECONDS` is started before the
// machine sleeps for about SECONDS, and says once it woke that
//
// - the program stopped where it was and went on there: CLOCK_MONOTONIC
//   stood still, while CLOCK_BOOTTIME and the time of day went on;
// - a timer and a wait on CLOCK_MONOTONIC still had their time to go;
// - those on CLOCK_BOOTTIME, and those for a time of day, that came due
//   meanwhile were over as soon as the machine woke;
// - a connection between two sockets carries on.
//
// The program looks at the clocks every 10 ms, and takes a look at which
// CLOCK_BOOTTIME jumped ahead of CLOCK_MONOTONIC for the end of the sleep.

#include "check.h"

#include <netinet/in.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/socket.h>
#include <sys/timerfd.h>

#define MS 1000000LL
#define SECOND 1000000000LL

// How late a wait may end once the machine woke: the machine under test is
// an emulated one that the host may hold up.
#define LATE (2 * SECOND)

// The timers and waits that are to come due in the middle of the sleep do
// so half its length and this long after the program starts: it sleeps
// sooner than that.
#define LEAD (3 * SECOND)

static long long now(clockid_t clock) {
	struct timespec time;
	clock_gettime(clock, &time);
	return time.tv_sec * SECOND + time.tv_nsec;
}

static struct timespec spec(long long ns) {
	return (struct timespec){.tv_sec = ns / SECOND, .tv_nsec = ns % SECOND};
}

// A timer on `clock` that goes off once, `ns` from now.
static int timer(clockid_t clock, long long ns) {
	int fd = timerfd_create(clock, TFD_NONBLOCK | TFD_CLOEXEC);
	CHECK(fd >= 0);
	struct itimerspec in = {.it_value = spec(ns)};
	CHECK(timerfd_settime(fd, 0, &in, NULL) == 0);
	return fd;
}

// The time the timer `fd` has to go; 0 once it went off.
static long long left(int fd) {
	struct itimerspec left;
	CHECK(timerfd_gettime(fd, &left) == 0);
	return left.it_value.tv_sec * SECOND + left.it_value.tv_nsec;
}

// A thread that waits on `clock` until the time `until`, and notes when, on
// CLOCK_MONOTONIC, its wait was over.
struct waiter {
	clockid_t clock;
	int on_condition;
	long long until;
	_Atomic long long over;
	pthread_t thread;
};

static void *wait_until(void *given) {
	struct waiter *waiter = given;
	struct timespec until = spec(waiter->until);
	if(waiter->on_condition) {
		pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
		pthread_condattr_t attributes;
		pthread_cond_t never;
		pthread_condattr_init(&attributes);
		CHECK(pthread_condattr_setclock(&attributes, waiter->clock) == 0);
		pthread_cond_init(&never, &attributes);
		pthread_mutex_lock(&mutex);
		int error = 0;
		while(!error)
			error = pthread_cond_timedwait(&never, &mutex, &until);
		CHECK(error == ETIMEDOUT);
		pthread_mutex_unlock(&mutex);
	} else {
		CHECK(clock_nanosleep(waiter->clock, TIMER_ABSTIME, &until, NULL) == 0);
	}
	atomic_store(&waiter->over, now(CLOCK_MONOTONIC));
	return NULL;
}

static void start(struct waiter *waiter, clockid_t clock, int on_condition, long long ns) {
	*waiter = (struct waiter){
			.clock = clock, .on_condition = on_condition, .until = now(clock) + ns};
	CHECK(pthread_create(&waiter->thread, NULL, wait_until, waiter) == 0);
}

// A TCP connection over the loopback interface: its two ends.
static void connection(int ends[2]) {
	int listener = socket(AF_INET, SOCK_STREAM, 0);
	struct sockaddr_in at = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
	socklen_t size = sizeof(at);
	CHECK(bind(listener, (struct sockaddr *)&at, sizeof(at)) == 0);
	CHECK(listen(listener, 1) == 0);
	CHECK(getsockname(listener, (struct sockaddr *)&at, &size) == 0);
	ends[0] = socket(AF_INET, SOCK_STREAM, 0);
	CHECK(connect(ends[0], (struct sockaddr *)&at, sizeof(at)) == 0);
	ends[1] = accept(listener, NULL, NULL);
	CHECK(ends[1] >= 0);
	close(listener);
}

int main(int argc, char **argv) {
	check_start("sleeptest");
	long long sleep = (argc > 1 ? atoi(argv[1]) : 5) * SECOND;

	int ends[2];
	connection(ends);
	int stands = timer(CLOCK_MONOTONIC, 60 * SECOND);
	long long due = now(CLOCK_MONOTONIC) + 60 * SECOND;
	struct waiter boot, day, condition;
	printf("sleeptest: ready\n");

	long long mono = now(CLOCK_MONOTONIC), up = now(CLOCK_BOOTTIME), wall = now(CLOCK_REALTIME);
	int went_on = timer(CLOCK_BOOTTIME, LEAD + sleep / 2);
	start(&boot, CLOCK_BOOTTIME, 0, LEAD + sleep / 2);
	start(&day, CLOCK_REALTIME, 0, LEAD + sleep / 2);
	start(&condition, CLOCK_REALTIME, 1, LEAD + sleep / 2);
	long long looks = 0;
	for(long long give_up = mono + 40 * SECOND;; looks++) {
		struct timespec pause = spec(10 * MS);
		nanosleep(&pause, NULL);
		long long mono_now = now(CLOCK_MONOTONIC), up_now = now(CLOCK_BOOTTIME);
		if((up_now - up) - (mono_now - mono) > sleep / 2) {
			long long slept = up_now - up, stood = slept - (mono_now - mono);
			long long day_went = now(CLOCK_REALTIME) - wall;
			printf("sleeptest: slept, with the clock standing for %lld.%lld s of it\n",
					stood / SECOND, stood % SECOND / (SECOND / 10));
			// Nearly all of the sleep, and no more than it.
			CHECK(stood > sleep - SECOND);
			CHECK(mono_now - mono < LATE);
			CHECK(day_went > slept - SECOND && day_went < slept + SECOND);
			mono = mono_now;
			break;
		}
		mono = mono_now, up = up_now, wall = now(CLOCK_REALTIME);
		if(mono > give_up) {
			CHECK(!"the machine slept within 40 seconds");
			return check_end();
		}
	}
	printf("sleeptest: it had looked at the clocks %lld times\n", looks);

	// What stood still has as much to go as before.
	long long to_go = left(stands), expected = due - now(CLOCK_MONOTONIC);
	CHECK(to_go > expected - SECOND && to_go < expected + SECOND);
	// What came due on the clocks that went on is over.
	CHECK(left(went_on) == 0);
	struct waiter *waiters[] = {&boot, &day, &condition};
	for(int which = 0; which < 3; which++) {
		CHECK(pthread_join(waiters[which]->thread, NULL) == 0);
		long long late = atomic_load(&waiters[which]->over) - mono;
		CHECK(late < LATE);
		printf("sleeptest: wait %d was over %lld ms after\n", which, late / MS);
	}

	char word[6] = "";
	CHECK(write(ends[0], "awake", 5) == 5);
	CHECK(read(ends[1], word, 5) == 5 && !strcmp(word, "awake"));
	return check_end();
}
