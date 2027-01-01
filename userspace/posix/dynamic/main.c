// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Dynamic linking, as a bundle uses it (ADR 0071): a program that the
// dynamic linker (/system/libraries/ld.so) starts on the shared C library and a
// private library it finds next to it (lib/libgreet.so, through its run
// path, $ORIGIN/lib), with that library's constructor, data and
// thread-local storage; a library opened with dlopen, and its symbols
// found with dlsym; fork and threads in such a program; and a library that
// calls a function of the program that opens it, and changes its data,
// as PostgreSQL's modules do the server's. A dlopen that fails says why,
// in glibc's words, and leaves the program running and nothing of the file
// loaded: for a library that needs one that is not there, and for one with a
// symbol that nothing defines. Two files of one file name in two folders
// are two libraries. A program run by a relative path finds its libraries,
// and dlopen takes one. Threads open libraries while another walks the loaded
// ones, and each thread has its own dlerror. What a thread that ended leaves
// goes back to the heap it came from. A program that needs a library
// that is not there ends at its start with the dynamic linker's one line and
// status 127 (ADR 0910).

#include <dlfcn.h>
#include <limits.h>
#include <link.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <spawn.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/auxv.h>

#include "check.h"
#include "greet.h"
#include "program.h"

// Where the test's libraries are.
#define LIBRARIES "/system/tests/posix/lib/"

// The program built to need libnothere.so.
#define NEEDS_NOTHERE "/system/tests/posix/needs-nothere"

// What the dynamic linker says, and nothing else, when a library the
// program needs is not there at its start: glibc's line, which begins with
// the path the program was started by.
#define NOTHERE_AT_START \
	NEEDS_NOTHERE ": error while loading shared libraries: libnothere.so: cannot open shared " \
	"object file: No such file or directory\n"

// What dlerror says when a library that a file needs is not there.
#define NOTHERE_IN_DLERROR \
	"libnothere.so: cannot open shared object file: No such file or directory"

// How many plugins many.c is built as, many0.so to many7.so, and how many
// threads open them (tools/xtask/src/userspace.rs builds the same number).
enum { PLUGINS = 8, OPENERS = 8 };

extern char **environ;

// What the loaded objects' names end with, as dl_iterate_phdr finds them.
struct seen {
	int libc;
	int greet;
	int count;
};

int program_shared = 7;

// Nothing in the program calls this: only the plugin does, through the
// program's dynamic symbols.
int program_answer(int number) {
	return number * 3 + program_shared;
}

static int ends_with(const char *name, const char *end) {
	size_t length = strlen(name), size = strlen(end);
	return length >= size && !strcmp(name + length - size, end);
}

static int note_object(struct dl_phdr_info *info, size_t size, void *argument) {
	(void)size;
	struct seen *seen = argument;
	const char *name = info->dlpi_name ? info->dlpi_name : "";
	seen->libc |= ends_with(name, "/libc.so");
	seen->greet |= ends_with(name, "/libgreet.so");
	seen->count++;
	return 0;
}

static void started(void) {
	// The kernel started the dynamic linker, and told it where.
	CHECK(getauxval(AT_BASE) != 0);
	struct seen seen = {0, 0, 0};
	dl_iterate_phdr(note_object, &seen);
	CHECK(seen.libc && seen.greet);
	CHECK(seen.count >= 3);
	// The library's constructor ran before main.
	CHECK(greet_constructed == 1);
}

static void calls(void) {
	char buffer[64];
	CHECK(greet("Duke", buffer, sizeof(buffer)) == 11);
	CHECK(!strcmp(buffer, "hello, Duke"));
	CHECK(greet_shared == 42);
	greet_shared++;
	CHECK(greet_shared == 43);
	greet_shared--;
	CHECK(greet_calls() == 1);
}

static void *other_thread(void *argument) {
	(void)argument;
	char buffer[64];
	// A thread's count starts at nothing, whatever the first thread's is.
	int ok = greet_calls() == 0;
	greet("thread", buffer, sizeof(buffer));
	greet("thread", buffer, sizeof(buffer));
	ok = ok && greet_calls() == 2 && !strcmp(buffer, "hello, thread");
	return (void *)(intptr_t)ok;
}

static void threads(void) {
	int before = greet_calls();
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, other_thread, NULL) == 0);
	void *result = NULL;
	CHECK(pthread_join(thread, &result) == 0);
	CHECK(result == (void *)1);
	CHECK(greet_calls() == before);
}

// What makes a thread's block, with its thread-local data, one of 16 KiB.
static _Thread_local volatile char wide[9000];

// The threads that are there at once: the first ones fill more than one
// piece of the heap, and the second ones more than the first ones left.
enum { FIRST_THREADS = 20, SECOND_THREADS = 40 };

static pthread_key_t key;
static pthread_barrier_t all_there;
// A block of malloc's, which the first threads' values lie around.
static char *neighbor;

// The piece of a heap that `address` is in: a heap cuts small blocks out of
// pieces of 256 KiB, each with blocks of one size.
static uintptr_t piece_of(const void *address) {
	return (uintptr_t)address / (256 * 1024);
}

// A thread with a value of its own for `key`, which stays until all are
// there. Returns whether its block is in a piece that malloc's are from.
static void *thread_with_key(void *argument) {
	wide[0] = 1;
	int set = pthread_setspecific(key, argument);
	pthread_barrier_wait(&all_there);
	return (void *)(intptr_t)(set != 0 || piece_of((void *)pthread_self()) == piece_of(neighbor));
}

static void run_threads_with_key(int count) {
	pthread_t threads[SECOND_THREADS];
	CHECK(pthread_barrier_init(&all_there, NULL, (unsigned)count) == 0);
	for(int i = 0; i < count; i++) {
		// The others wait for every one.
		if(pthread_create(&threads[i], NULL, thread_with_key, &threads[i])) {
			printf("dynamic: thread %d of %d did not start\n", i + 1, count);
			exit(1);
		}
	}
	int strangers = 0;
	for(int i = 0; i < count; i++) {
		void *result = NULL;
		CHECK(pthread_join(threads[i], &result) == 0);
		strangers += result != NULL;
	}
	if(strangers)
		printf("dynamic: %d of %d threads are in malloc's memory\n", strangers, count);
	CHECK(strangers == 0);
	CHECK(pthread_barrier_destroy(&all_there) == 0);
}

// The C library and the dynamic linker have a heap each, with locks of its
// own. A thread's values for its keys, 16 KiB, are from the C library's, and
// its thread-local data is from the linker's. Once the linker took both back,
// and gave new threads blocks out of pieces of the other heap while malloc
// did too, which broke such a piece when both were at it at once: the Rust
// compiler, whose threads' data is as large, ended so every other time.
static void heaps_of_ended_threads(void) {
	CHECK(pthread_key_create(&key, NULL) == 0);
	neighbor = malloc(16000);
	CHECK(neighbor != NULL);
	run_threads_with_key(FIRST_THREADS);
	run_threads_with_key(SECOND_THREADS);
	free(neighbor);
	CHECK(pthread_key_delete(key) == 0);
}

static void forks(void) {
	pid_t pid = check_fork();
	if(pid == 0) {
		char buffer[64];
		CHECK(greet("child", buffer, sizeof(buffer)) == 12);
		CHECK(!strcmp(buffer, "hello, child"));
		check_exit_child();
	}
	CHECK_CHILD(pid);
}

static void *plugin_thread(void *argument) {
	int (*use)(void) = (int (*)(void))argument;
	// A new thread's copy of the plugin's thread-local data.
	return (void *)(intptr_t)(use() == 101 && use() == 102);
}

static void opens(void) {
	void *plugin = dlopen(LIBRARIES "plugin.so", RTLD_NOW | RTLD_LOCAL);
	if(!plugin)
		printf("dynamic: dlopen: %s\n", dlerror());
	CHECK(plugin != NULL);
	if(!plugin)
		return;
	int (*answer)(void) = (int (*)(void))dlsym(plugin, "plugin_answer");
	int (*use)(void) = (int (*)(void))dlsym(plugin, "plugin_use");
	int (*plugin_greet)(const char *, char *, size_t) =
			(int (*)(const char *, char *, size_t))dlsym(plugin, "plugin_greet");
	CHECK(answer && use && plugin_greet);
	if(!answer || !use || !plugin_greet)
		return;
	// It and the library it needs are constructed, and it shares the
	// program's copy of that library.
	CHECK(answer() == 43);
	char buffer[64];
	int before = greet_calls();
	CHECK(plugin_greet("Duke", buffer, sizeof(buffer)) > 0);
	CHECK(!strcmp(buffer, "hello, Duke, from the plugin"));
	CHECK(greet_calls() == before + 1);
	CHECK(use() == 101);
	CHECK(use() == 102);
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, plugin_thread, (void *)use) == 0);
	void *result = NULL;
	CHECK(pthread_join(thread, &result) == 0);
	CHECK(result == (void *)1);
	CHECK(use() == 103);
	// Symbols of the program's libraries, found from anywhere.
	CHECK(dlsym(RTLD_DEFAULT, "greet") == (void *)greet);
	CHECK(dlsym(RTLD_DEFAULT, "plugin_answer") == NULL);
	CHECK(dlsym(plugin, "no_such_symbol") == NULL);
	CHECK(dlerror() != NULL);
	// The program's own function and data, which the plugin finds in the
	// program's dynamic symbols.
	int (*ask_program)(int) = (int (*)(int))dlsym(plugin, "plugin_ask_program");
	int (*change_program)(void) = (int (*)(void))dlsym(plugin, "plugin_change_program");
	CHECK(ask_program && change_program);
	if(ask_program && change_program) {
		CHECK(ask_program(5) == 5 * 3 + 7);
		CHECK(change_program() == 8);
		CHECK(program_shared == 8);
		CHECK(ask_program(5) == 5 * 3 + 8);
	}
	CHECK(dlsym(RTLD_DEFAULT, "program_answer") == (void *)program_answer);
	CHECK(dlclose(plugin) == 0);
	// A library that is not there.
	CHECK(dlopen(LIBRARIES "missing.so", RTLD_NOW) == NULL);
	CHECK(dlerror() != NULL);
}

// How many objects whose path ends with `end` the dynamic linker lists.
struct count {
	const char *end;
	int objects;
};

static int count_object(struct dl_phdr_info *info, size_t size, void *argument) {
	(void)size;
	struct count *count = argument;
	count->objects += info->dlpi_name && ends_with(info->dlpi_name, count->end);
	return 0;
}

// How many loaded objects have a path that ends with `end`.
static int loaded(const char *end) {
	struct count count = {end, 0};
	dl_iterate_phdr(count_object, &count);
	return count.objects;
}

// Checks that dlerror says exactly `want`, and then says nothing more: a
// message is given once.
static void expect_error(const char *want) {
	const char *message = dlerror();
	if(!message || strcmp(message, want))
		printf("dynamic: dlerror said \"%s\", not \"%s\"\n", message ? message : "(nothing)",
				want);
	CHECK(message && !strcmp(message, want));
	CHECK(dlerror() == NULL);
}

// Waits for up to 20 seconds until `flag` is set, and says whether it was.
static int wait_for(atomic_int *flag) {
	for(int waited = 0; waited < 20000 && !atomic_load(flag); waited++)
		check_sleep_ms(1);
	return atomic_load(flag);
}

// A library that needs another that is not there: dlopen fails with
// glibc's words and leaves nothing of the file loaded, so a second try
// fails the same way, and the program goes on.
static void missing_dependency(void) {
	for(int attempt = 0; attempt < 2; attempt++) {
		CHECK(dlopen(LIBRARIES "missing-dep.so", RTLD_NOW) == NULL);
		expect_error(NOTHERE_IN_DLERROR);
		CHECK(loaded("/missing-dep.so") == 0);
		CHECK(loaded("/libnothere.so") == 0);
	}
	void *plugin = dlopen(LIBRARIES "plugin.so", RTLD_NOW | RTLD_LOCAL);
	CHECK(plugin != NULL);
	if(!plugin)
		return;
	int (*answer)(void) = (int (*)(void))dlsym(plugin, "plugin_answer");
	CHECK(answer && answer() == 43);
}

// A library that calls a function that nothing defines: dlopen fails, naming
// the file and the symbol, and leaves nothing of the file loaded, as it does
// the second time too.
static void undefined_symbol(void) {
	for(int attempt = 0; attempt < 2; attempt++) {
		CHECK(dlopen(LIBRARIES "undefined.so", RTLD_NOW) == NULL);
		expect_error(LIBRARIES "undefined.so: undefined symbol: not_defined_anywhere");
		CHECK(loaded("/undefined.so") == 0);
	}
}

// Opens lib/a/same.so, then lib/b/same.so as `scope` says (RTLD_LOCAL or
// RTLD_GLOBAL): two files of one file name, and of one SONAME, are two
// libraries, each answering with its own letter.
static void open_both(int scope) {
	void *first = dlopen(LIBRARIES "a/same.so", RTLD_NOW | RTLD_LOCAL);
	CHECK(first != NULL);
	// RTLD_NOLOAD by a path finds that file only, not another of its name.
	CHECK(dlopen(LIBRARIES "b/same.so", RTLD_NOW | RTLD_NOLOAD) == NULL);
	CHECK(dlopen(LIBRARIES "a/same.so", RTLD_NOW | RTLD_NOLOAD) == first);
	void *second = dlopen(LIBRARIES "b/same.so", RTLD_NOW | scope);
	CHECK(second != NULL && second != first);
	if(!first || !second)
		return;
	char (*which_first)(void) = (char (*)(void))dlsym(first, "which");
	char (*which_second)(void) = (char (*)(void))dlsym(second, "which");
	CHECK(which_first && which_second && which_first != which_second);
	if(!which_first || !which_second)
		return;
	CHECK(which_first() == 'a');
	CHECK(which_second() == 'b');
	CHECK(loaded("/a/same.so") == 1 && loaded("/b/same.so") == 1);
	// Opened again by its path, each is the same library as before.
	CHECK(dlopen(LIBRARIES "a/same.so", RTLD_NOW) == first);
	CHECK(dlopen(LIBRARIES "b/same.so", RTLD_NOW) == second);
	// Only an RTLD_GLOBAL library is found from everywhere, and it is the
	// second, not the first whose file name it shares.
	void *anywhere = dlsym(RTLD_DEFAULT, "which");
	if(scope == RTLD_GLOBAL)
		CHECK(anywhere == (void *)which_second);
	else
		CHECK(anywhere == NULL);
}

// The two files of one file name, each in a process of its own, as the
// libraries a process has opened stay in it.
static void same_file_name(void) {
	for(int scope = 0; scope < 2; scope++) {
		pid_t pid = check_fork();
		if(pid == 0) {
			open_both(scope ? RTLD_GLOBAL : RTLD_LOCAL);
			check_exit_child();
		}
		CHECK_CHILD(pid);
	}
}

// Whether `info` is an object as it should be listed whole: a name and
// program headers that can be read, with a segment to load and the
// dynamic section.
static int whole_object(const struct dl_phdr_info *info, size_t size) {
	if(size < offsetof(struct dl_phdr_info, dlpi_phnum) + sizeof(info->dlpi_phnum))
		return 0;
	if(!info->dlpi_name || strnlen(info->dlpi_name, PATH_MAX) == PATH_MAX)
		return 0;
	if(!info->dlpi_phdr || info->dlpi_phnum == 0 || info->dlpi_phnum > 64)
		return 0;
	int loads = 0, dynamics = 0;
	for(int i = 0; i < info->dlpi_phnum; i++) {
		loads += info->dlpi_phdr[i].p_type == PT_LOAD;
		dynamics += info->dlpi_phdr[i].p_type == PT_DYNAMIC;
	}
	return loads > 0 && dynamics > 0;
}

// From the folder this program is in, by relative paths: the program again,
// whose $ORIGIN is then relative too, and a plugin. Both begin at the working
// directory, which the dynamic linker knows from the start and after a chdir.
static void relative_paths(void) {
	char before[PATH_MAX];
	CHECK(getcwd(before, sizeof(before)) != NULL);
	CHECK(chdir(LIBRARIES "..") == 0);
	char *argv[] = {"./dynamic", "again", NULL};
	pid_t pid;
	int spawned = posix_spawn(&pid, argv[0], NULL, NULL, argv, environ);
	CHECK(spawned == 0);
	if(spawned == 0) {
		int status = check_wait(pid);
		CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 0);
	}
	void *plugin = dlopen("lib/plugin.so", RTLD_NOW);
	if(!plugin)
		printf("dynamic: dlopen: %s\n", dlerror());
	CHECK(plugin != NULL);
	if(plugin)
		CHECK(dlclose(plugin) == 0);
	CHECK(chdir(before) == 0);
}

// What the thread that walks the loaded objects finds.
struct walker {
	atomic_int stop;
	long walks;
	int objects;
	int broken;
};

static int walk_object(struct dl_phdr_info *info, size_t size, void *argument) {
	struct walker *walker = argument;
	walker->objects++;
	walker->broken += !whole_object(info, size);
	return 0;
}

// Walks the loaded objects again and again, until it is told to stop or
// has gone on for 30 seconds.
static void *walk_loop(void *argument) {
	struct walker *walker = argument;
	long long end = check_now_ns() + 30000000000LL;
	while(!atomic_load(&walker->stop) && check_now_ns() < end) {
		walker->objects = 0;
		dl_iterate_phdr(walk_object, walker);
		walker->walks++;
		sched_yield();
	}
	return NULL;
}

// A thread that opens the plugins, and what went wrong if it could not.
struct opener {
	int first;
	int ok;
	char problem[256];
};

static atomic_int openers_started;

// Opens every plugin, beginning with the opener's first, once all the
// openers have started, so that their opens overlap.
static void *open_plugins(void *argument) {
	struct opener *opener = argument;
	atomic_fetch_add(&openers_started, 1);
	for(int waited = 0; waited < 10000 && atomic_load(&openers_started) < OPENERS; waited++)
		check_sleep_ms(1);
	for(int i = 0; i < PLUGINS; i++) {
		int number = (opener->first + i) % PLUGINS;
		char path[128];
		snprintf(path, sizeof(path), LIBRARIES "many%d.so", number);
		void *plugin = dlopen(path, RTLD_NOW | RTLD_LOCAL);
		if(!plugin) {
			const char *message = dlerror();
			snprintf(opener->problem, sizeof(opener->problem), "%s",
					message ? message : "dlopen failed without a message");
			return NULL;
		}
		int (*many_number)(void) = (int (*)(void))dlsym(plugin, "many_number");
		if(!many_number || many_number() != number) {
			snprintf(opener->problem, sizeof(opener->problem), "%s is not its constructed self",
					path);
			return NULL;
		}
	}
	opener->ok = 1;
	return NULL;
}

// Eight threads open the same eight plugins, each beginning with another,
// while a ninth walks the loaded objects: every open succeeds, each plugin
// is loaded once, and every object the walk meets is whole.
static void many_threads(void) {
	struct walker walker = {0};
	pthread_t walking;
	CHECK(pthread_create(&walking, NULL, walk_loop, &walker) == 0);
	struct opener openers[OPENERS] = {{0}};
	pthread_t threads[OPENERS];
	int created[OPENERS] = {0};
	for(int i = 0; i < OPENERS; i++) {
		openers[i].first = i;
		created[i] = pthread_create(&threads[i], NULL, open_plugins, &openers[i]) == 0;
		CHECK(created[i]);
	}
	for(int i = 0; i < OPENERS; i++) {
		if(!created[i])
			continue;
		CHECK(pthread_join(threads[i], NULL) == 0);
		if(!openers[i].ok)
			printf("dynamic: opener %d: %s\n", i, openers[i].problem);
		CHECK(openers[i].ok);
	}
	atomic_store(&walker.stop, 1);
	CHECK(pthread_join(walking, NULL) == 0);
	CHECK(walker.walks > 0);
	CHECK(walker.broken == 0);
	for(int i = 0; i < PLUGINS; i++) {
		char end[32];
		snprintf(end, sizeof(end), "/many%d.so", i);
		CHECK(loaded(end) == 1);
	}
}

static atomic_int first_failed;
static atomic_int second_finished;

// The second thread of errors_per_thread: a good open and then a bad one,
// while the first thread's failure waits to be read.
static void *other_errors(void *argument) {
	(void)argument;
	int ok = wait_for(&first_failed);
	// The first thread's failure is not this thread's.
	ok = ok && dlopen(LIBRARIES "plugin.so", RTLD_NOW | RTLD_LOCAL) != NULL;
	ok = ok && dlerror() == NULL;
	ok = ok && dlopen(LIBRARIES "no-such-second.so", RTLD_NOW) == NULL;
	const char *own = dlerror();
	ok = ok && own && strstr(own, "no-such-second.so: cannot open shared object file")
			&& !strstr(own, "no-such-first.so");
	atomic_store(&second_finished, 1);
	return (void *)(intptr_t)ok;
}

// A dlopen that fails in one thread, and a good one and a bad one in
// another: the first thread's dlerror still holds its own message.
static void errors_per_thread(void) {
	pthread_t thread;
	CHECK(pthread_create(&thread, NULL, other_errors, NULL) == 0);
	CHECK(dlopen(LIBRARIES "no-such-first.so", RTLD_NOW) == NULL);
	atomic_store(&first_failed, 1);
	CHECK(wait_for(&second_finished));
	const char *message = dlerror();
	CHECK(message && strstr(message, "no-such-first.so: cannot open shared object file"));
	CHECK(message && !strstr(message, "no-such-second.so"));
	CHECK(dlerror() == NULL);
	void *result = NULL;
	CHECK(pthread_join(thread, &result) == 0);
	CHECK(result == (void *)1);
}

static atomic_int inside_walk;
static atomic_int walk_may_end;

// Holds the walk, and with it the dynamic linker's lock, until the test has
// forked.
static int hold_walk(struct dl_phdr_info *info, size_t size, void *argument) {
	(void)info;
	(void)size;
	(void)argument;
	atomic_store(&inside_walk, 1);
	for(int waited = 0; waited < 10000 && !atomic_load(&walk_may_end); waited++)
		check_sleep_ms(1);
	return 1;
}

static void *walk_and_hold(void *argument) {
	(void)argument;
	dl_iterate_phdr(hold_walk, NULL);
	return NULL;
}

// A fork while another thread holds the dynamic linker's lock: the child has
// the lock free, as glibc's does, and opens a library and finds a symbol.
// It ends with SIGALRM if it waits for a lock that no thread of its own
// holds.
static void forks_during_walk(void) {
	pthread_t walking;
	CHECK(pthread_create(&walking, NULL, walk_and_hold, NULL) == 0);
	CHECK(wait_for(&inside_walk));
	pid_t pid = check_fork();
	if(pid == 0) {
		alarm(30);
		CHECK(dlsym(RTLD_DEFAULT, "greet") == (void *)greet);
		CHECK(dlopen(LIBRARIES "many0.so", RTLD_NOW | RTLD_LOCAL) != NULL);
		check_exit_child();
	}
	atomic_store(&walk_may_end, 1);
	CHECK_CHILD(pid);
	CHECK(pthread_join(walking, NULL) == 0);
}

// A program that needs a library that is not there, started with
// posix_spawn: the dynamic linker says so in one line on its standard
// error, and the program ends with status 127, as a program of glibc's
// does.
static void missing_at_start(void) {
	int errors[2];
	CHECK(pipe(errors) == 0);
	posix_spawn_file_actions_t actions;
	CHECK(posix_spawn_file_actions_init(&actions) == 0);
	CHECK(posix_spawn_file_actions_adddup2(&actions, errors[1], STDERR_FILENO) == 0);
	CHECK(posix_spawn_file_actions_addclose(&actions, errors[0]) == 0);
	CHECK(posix_spawn_file_actions_addclose(&actions, errors[1]) == 0);
	char *argv[] = {NEEDS_NOTHERE, NULL};
	pid_t pid;
	int spawned = posix_spawn(&pid, NEEDS_NOTHERE, &actions, NULL, argv, environ);
	CHECK(spawned == 0);
	posix_spawn_file_actions_destroy(&actions);
	close(errors[1]);
	if(spawned != 0) {
		close(errors[0]);
		return;
	}
	char heard[512] = {0};
	size_t length = 0;
	struct pollfd waiting = {errors[0], POLLIN, 0};
	while(length < sizeof(heard) - 1) {
		int ready = poll(&waiting, 1, 20000);
		if(ready == 0) {
			printf("dynamic: %s said nothing in 20 seconds\n", NEEDS_NOTHERE);
			kill(pid, SIGKILL);
			break;
		}
		ssize_t got = read(errors[0], heard + length, sizeof(heard) - 1 - length);
		if(got <= 0)
			break;
		length += (size_t)got;
	}
	close(errors[0]);
	int status = check_wait(pid);
	CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 127);
	if(strcmp(heard, NOTHERE_AT_START))
		printf("dynamic: the program said \"%s\", not \"%s\"\n", heard, NOTHERE_AT_START);
	CHECK(!strcmp(heard, NOTHERE_AT_START));
}

int main(int argc, char **argv) {
	(void)argv;
	// Run by relative_paths(): that it began is all there is to see.
	if(argc > 1)
		return 0;
	check_start("dynamic");
	RUN(started);
	RUN(calls);
	RUN(threads);
	RUN(heaps_of_ended_threads);
	RUN(forks);
	RUN(opens);
	RUN(missing_dependency);
	RUN(undefined_symbol);
	RUN(same_file_name);
	RUN(relative_paths);
	RUN(many_threads);
	RUN(errors_per_thread);
	RUN(forks_during_walk);
	RUN(missing_at_start);
	return check_end();
}
