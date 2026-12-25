// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// What the exec test runs: it checks what it was given, as its first
// argument says, and exits with how many checks failed.

#include <fcntl.h>
#include <limits.h>

#include "check.h"

extern char **environ;

// The CPU time its process has used, in nanoseconds.
static long long cpu_ns(void) {
	struct timespec used;
	clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &used);
	return used.tv_sec * 1000000000LL + used.tv_nsec;
}

int main(int argc, char **argv) {
	check_start("exec-helper");
	const char *mode = argc > 1 ? argv[1] : "";
	if(!strcmp(mode, "args")) {
		// exec-helper args one "two words" ""
		CHECK(argc == 5);
		CHECK(argc == 5 && !strcmp(argv[2], "one") && !strcmp(argv[3], "two words")
				&& !strcmp(argv[4], ""));
		CHECK(argv[argc] == NULL);
	} else if(!strcmp(mode, "many")) {
		// exec-helper many x x x...
		int others = 0;
		for(int i = 2; i < argc; i++)
			others += !strcmp(argv[i], "x");
		CHECK(argc > 100000 && others == argc - 2);
	} else if(!strcmp(mode, "env")) {
		CHECK(getenv("DUKOVO_TEST") && !strcmp(getenv("DUKOVO_TEST"), "yes"));
		int count = 0;
		while(environ[count])
			count++;
		CHECK(count == 2);
	} else if(!strcmp(mode, "fds")) {
		// exec-helper fds <kept> <closed>
		int kept = atoi(argv[2]), closed = atoi(argv[3]);
		CHECK(fcntl(kept, F_GETFD) == 0);
		CHECK_ERROR(fcntl(closed, F_GETFD), EBADF);
		CHECK(write(kept, "kept", 4) == 4);
		// The C library starts with the numbers the program was given
		// (ADR 0403): new ones go around them.
		CHECK(fcntl(0, F_DUPFD, kept) > kept);
		int fresh = open("/devices/null", O_RDONLY);
		CHECK(fresh > 2 && fresh != kept);
	} else if(!strcmp(mode, "signals")) {
		struct sigaction action;
		CHECK(sigaction(SIGUSR1, NULL, &action) == 0 && action.sa_handler == SIG_DFL);
		CHECK(sigaction(SIGUSR2, NULL, &action) == 0 && action.sa_handler == SIG_IGN);
		sigset_t mask;
		CHECK(sigprocmask(SIG_BLOCK, NULL, &mask) == 0);
		CHECK(sigismember(&mask, SIGINT) && !sigismember(&mask, SIGUSR1));
		// What was pending stays pending.
		sigset_t pending;
		CHECK(sigpending(&pending) == 0 && sigismember(&pending, SIGINT));
	} else if(!strcmp(mode, "same")) {
		// exec-helper same <pid> <parent> <cwd>
		CHECK(getpid() == atoi(argv[2]));
		CHECK(getppid() == atoi(argv[3]));
		char cwd[PATH_MAX];
		CHECK(getcwd(cwd, sizeof(cwd)) && !strcmp(cwd, argv[4]));
	} else if(!strcmp(mode, "alone")) {
		// exec-helper alone <times>: it runs itself that many times, and
		// each time it is its process's one thread from the start, though
		// the one that called exec may not have ended yet.
		char path[64], text[4096], left[16];
		snprintf(path, sizeof(path), "/processes/%d/threads", (int)getpid());
		int fd = open(path, O_RDONLY | O_CLOEXEC);
		ssize_t got = read(fd, text, sizeof(text) - 1);
		CHECK(got > 0);
		text[got > 0 ? got : 0] = '\0';
		CHECK(strchr(text, '\n') == text + strlen(text) - 1);
		if(check_failures)
			printf("%s", text);
		int times = atoi(argv[2]);
		if(times > 0 && !check_failures) {
			// A thread that has had more than its share of the CPU gives
			// it up to one that wakes, as the new program's does: it runs
			// for up to 3 ms first.
			long long until = cpu_ns() + times % 4 * 1000000LL;
			while(cpu_ns() < until) {
			}
			snprintf(left, sizeof(left), "%d", times - 1);
			execl(argv[0], argv[0], mode, left, (char *)NULL);
			CHECK(!"it runs itself");
		}
	} else if(!strcmp(mode, "script")) {
		// From "#!/system/tests/posix/exec-helper script" in <path>, run
		// as <path> extra.
		CHECK(argc == 4);
		CHECK(argc == 4 && !strcmp(argv[2], "/tmp/script") && !strcmp(argv[3], "extra"));
	} else if(!strcmp(mode, "spawned")) {
		// From posix_spawn with a group, a mask and default signals.
		CHECK(getpgrp() == getpid());
		sigset_t mask;
		CHECK(sigprocmask(SIG_BLOCK, NULL, &mask) == 0 && sigismember(&mask, SIGINT));
		struct sigaction action;
		CHECK(sigaction(SIGUSR2, NULL, &action) == 0 && action.sa_handler == SIG_DFL);
	} else if(!strcmp(mode, "exit")) {
		return atoi(argv[2]);
	} else {
		CHECK(!"a mode it knows");
	}
	fflush(stdout);
	return check_failures;
}
