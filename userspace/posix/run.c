// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The runner of the C test programs (the `posix` boot test): Spark
// starts it on a pseudo-terminal; it makes a session of its own with
// that terminal as the controlling one, then runs each test (those its
// arguments name, or all of them) as a shell runs a job: in a process
// group of its own, in the foreground, with fork and exec. The tests are
// the programs of this directory and the dynamically linked one of
// dynamic/, the test of Rust's standard library
// (std-test, userspace/programs), the shell's (shell), the C library's
// own tests (libc),
// libc-test's (libc-test), Lua's test suite (lua), libuv's (libuv), the
// test of tree-sitter (tree-sitter) and libgit2's test suite (libgit2);
// libc:<name> and libc-test:<name> run only that suite's test <name>,
// with its output as it goes. It prints "posix: <test> passed" or
// "FAILED" for each, and exits with 0 only if every test passed
// (radix-posix(7)).

#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

// Where the tests are.
#define DIRECTORY "/system/tests/posix/"

// A test.
struct test {
	const char *name;
	// The directory it runs in; NULL for the runner's.
	const char *dir;
	// Its program and arguments; NULL for the program DIRECTORY<name>.
	const char *const *argv;
};

// Lua's own suite, as its all.lua runs it for users (_U): without the
// tests that need a shell or C modules, or take long (ports/lua).
static const char *const LUA[] = {"/system/tests/lua/lua", "-e", "_U=true", "all.lua", NULL};

// The C library's own tests, in one program (ports/mlibc-tests).
static const char *const LIBC[] = {"/system/tests/libc/run", NULL};

// libc-test's functional and regression tests, the same way
// (ports/libc-test).
static const char *const LIBC_TEST[] = {"/system/tests/libc-test/run", NULL};

// libuv's own tests, by the script that runs them in a folder of their
// own (ports/libuv).
static const char *const LIBUV[] = {"/system/tests/libuv/run", NULL};

// The test of the tree-sitter library, with its JSON grammar
// (ports/tree-sitter).
static const char *const TREE_SITTER[] = {"/system/tests/tree-sitter/run", NULL};

// libgit2's own tests that need no network, by the script that unpacks
// the repositories they read (ports/libgit2).
static const char *const LIBGIT2[] = {"/system/tests/libgit2/run", NULL};

// Every test, in the order they run.
static const struct test TESTS[] = {
		{"hello", NULL, NULL},
		{"fork", NULL, NULL},
		{"exec", NULL, NULL},
		{"signal", NULL, NULL},
		{"pipe", NULL, NULL},
		{"socket", NULL, NULL},
		{"datagram", NULL, NULL},
		{"seqpacket", NULL, NULL},
		{"inet", NULL, NULL},
		{"poll", NULL, NULL},
		{"events", NULL, NULL},
		{"epoll", NULL, NULL},
		{"tty", NULL, NULL},
		{"job", NULL, NULL},
		{"time", NULL, NULL},
		{"files", NULL, NULL},
		{"locks", NULL, NULL},
		{"shm", NULL, NULL},
		{"mapped", NULL, NULL},
		{"thread", NULL, NULL},
		{"cancel", NULL, NULL},
		{"spawn", NULL, NULL},
		{"limits", NULL, NULL},
		{"format", NULL, NULL},
		{"strings", NULL, NULL},
		{"zones", NULL, NULL},
		{"library", NULL, NULL},
		{"dynamic", NULL, NULL},
		{"cxx", NULL, NULL},
		{"utilities", NULL, NULL},
		{"admin", NULL, NULL},
		{"commands", NULL, NULL},
		{"std-test", NULL, NULL},
		{"shell", NULL, NULL},
		{"libc", NULL, LIBC},
		{"libc-test", NULL, LIBC_TEST},
		{"lua", "/system/tests/lua/testes", LUA},
		{"libuv", NULL, LIBUV},
		{"tree-sitter", NULL, TREE_SITTER},
		{"libgit2", NULL, LIBGIT2},
		// Memory files and their seals (ADR 0614).
		{"memfd", NULL, NULL},
		// What the C library hands a program with a malloc() of its own.
		{"ownmalloc", NULL, NULL},
		// inotify's watch files (ADR 0615).
		{"inotify", NULL, NULL},
		// The kernel's own files: eventfd, timerfd, signalfd and pidfd (ADR 0613).
		{"kernelfiles", NULL, NULL},
		// Number spaces (ADR 0631).
		{"numbers", NULL, NULL},
		// User maps and the owner records they show (ADR 0632).
		{"users", NULL, NULL},
		// A process that confines itself (ADR 1400).
		{"confine", NULL, NULL},
};

enum { COUNT = sizeof(TESTS) / sizeof(TESTS[0]) };

// Runs `test` as a foreground job; returns whether it passed.
static int run(const struct test *test) {
	const char *name = test->name;
	char path[256];
	snprintf(path, sizeof(path), DIRECTORY "%s", name);
	char *alone[] = {path, NULL};
	char *const *argv = test->argv ? (char *const *)test->argv : alone;
	fflush(stdout);
	pid_t pid = fork();
	if(pid < 0) {
		printf("posix: %s: fork failed: %s\n", name, strerror(errno));
		return 0;
	}
	if(pid == 0) {
		// As a shell's child: its own group, in the foreground, with the
		// signals the shell ignores back to their defaults.
		setpgid(0, 0);
		tcsetpgrp(STDIN_FILENO, getpid());
		signal(SIGTTOU, SIG_DFL);
		signal(SIGTTIN, SIG_DFL);
		signal(SIGTSTP, SIG_DFL);
		if(test->dir && chdir(test->dir) < 0) {
			printf("posix: %s: cannot go to %s: %s\n", name, test->dir, strerror(errno));
			_exit(127);
		}
		execv(argv[0], argv);
		printf("posix: %s: exec failed: %s\n", name, strerror(errno));
		_exit(127);
	}
	// Both set the group, so that it is set whichever runs first.
	setpgid(pid, pid);
	tcsetpgrp(STDIN_FILENO, pid);
	int status;
	pid_t got;
	do {
		got = waitpid(pid, &status, WUNTRACED);
	} while(got < 0 && errno == EINTR);
	tcsetpgrp(STDIN_FILENO, getpgrp());
	if(got != pid) {
		printf("posix: %s: waitpid failed: %s\n", name, strerror(errno));
		return 0;
	}
	if(WIFEXITED(status) && WEXITSTATUS(status) == 0) {
		printf("posix: %s passed\n", name);
		return 1;
	}
	if(WIFEXITED(status))
		printf("posix: %s FAILED: it exited with %d\n", name, WEXITSTATUS(status));
	else if(WIFSIGNALED(status))
		printf("posix: %s FAILED: signal %d (%s) ended it\n", name, WTERMSIG(status),
				strsignal(WTERMSIG(status)));
	else if(WIFSTOPPED(status)) {
		printf("posix: %s FAILED: signal %d stopped it\n", name, WSTOPSIG(status));
		kill(pid, SIGKILL);
		waitpid(pid, &status, 0);
	}
	return 0;
}

int main(int argc, char **argv) {
	setvbuf(stdout, NULL, _IOLBF, 0);
	// A session of its own, whose controlling terminal is the one Spark
	// gave it, and the job control signals a shell ignores.
	if(setsid() < 0 || ioctl(STDIN_FILENO, TIOCSCTTY, 0) < 0) {
		printf("posix: cannot take the terminal: %s\n", strerror(errno));
		return 1;
	}
	signal(SIGTTOU, SIG_IGN);
	signal(SIGTTIN, SIG_IGN);
	signal(SIGTSTP, SIG_IGN);
	int count = argc > 1 ? argc - 1 : COUNT;
	int passed = 0;
	for(int i = 0; i < count; i++) {
		// With names, &TESTS[i] could point past the array.
		const struct test *test = argc > 1 ? NULL : &TESTS[i];
		const char *one[] = {NULL, NULL, NULL};
		struct test suite_one = {argc > 1 ? argv[i + 1] : NULL, NULL, one};
		if(argc > 1 && !strncmp(argv[i + 1], "libc:", 5)) {
			one[0] = LIBC[0];
			one[1] = argv[i + 1] + 5;
			test = &suite_one;
		} else if(argc > 1 && !strncmp(argv[i + 1], "libc-test:", 10)) {
			one[0] = LIBC_TEST[0];
			one[1] = argv[i + 1] + 10;
			test = &suite_one;
		} else if(argc > 1) {
			test = NULL;
			for(int j = 0; j < COUNT && !test; j++)
				if(!strcmp(TESTS[j].name, argv[i + 1]))
					test = &TESTS[j];
		}
		if(test)
			passed += run(test);
		else
			printf("posix: %s FAILED: there is no such test\n", argv[i + 1]);
	}
	printf("posix: %d of %d tests passed\n", passed, count);
	return passed == count ? 0 : 1;
}
