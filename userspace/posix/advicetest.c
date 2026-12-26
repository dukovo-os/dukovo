// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The app of the sdk-advice boot test, and what reads the news of it (ADR
// 1245).
//
// `advicetest alone` runs in the sandbox of an app that asks for no
// permission, and does a thing for each permission that a refused call
// shows the lack of, and some that no permission opens. `advicetest online`
// is given network.outbound alone, and does what takes the other two of the
// network. `advicetest news FILE alone` and `advicetest news FILE online`
// read what `bundle develop --news` wrote of such a run: each thing is in it
// once, with its permission, its words, how often it came and a place in the
// program, which is to be in the function that did it; and nothing else is.
// `advicetest installed` checks that nobody follows it, as nobody follows an
// installed app. `advicetest rules`, outside every sandbox, checks whose
// stack the kernel shows, and to whom.
//
// Each thing is done by a function of its own, in a section of its own: the
// linker names both ends of such a section, so that a place in the program
// is known to be in the function, whatever the compiler made of it.

#include <arpa/inet.h>
#include <elf.h>
#include <netdb.h>
#include <netinet/in.h>
#include <stdbool.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>

#include "names.h"

#define DOES(thing) \
	extern const char __start_in_##thing[], __stop_in_##thing[]; \
	__attribute__((noinline, section("in_" #thing))) static void thing(void)

// The program's own header, which the linker names.
extern const Elf64_Ehdr __ehdr_start;

// An address of IPv4.
static struct sockaddr_in at(const char *ip, unsigned short port) {
	struct sockaddr_in in = {.sin_family = AF_INET, .sin_port = htons(port)};
	CHECK(inet_pton(AF_INET, ip, &in.sin_addr) == 1);
	return in;
}

// Without a permission of the network the C library makes no socket, for a
// name's lookup neither.
DOES(looks_a_name_up) {
	struct addrinfo *found = NULL;
	CHECK(getaddrinfo("sync.example.org", "443", NULL, &found) != 0);
}

DOES(opens_a_connection) {
	CHECK_ERROR(socket(AF_INET, SOCK_STREAM, 0), EACCES);
}

DOES(reads_a_picture) {
	CHECK(open("/users/alice/pictures/cat.txt", O_RDONLY) < 0);
}

DOES(changes_a_letter) {
	CHECK(open("/users/alice/letters/anna.txt", O_WRONLY | O_CREAT, 0600) < 0);
}

DOES(makes_code) {
	void *code = mmap(NULL, 4096, PROT_READ | PROT_WRITE | PROT_EXEC,
			MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	CHECK(code == MAP_FAILED);
}

DOES(shows_a_notification) {
	int fd = socket(AF_UNIX, SOCK_STREAM, 0);
	CHECK(fd >= 0);
	struct sockaddr_un to = {.sun_family = AF_UNIX, .sun_path = "/system/live/notify/socket"};
	CHECK(connect(fd, (struct sockaddr *)&to, sizeof(to)) != 0);
	close(fd);
}

// What every program looks for, and no permission opens.
static void looks_for_what_is_not_there(void) {
	CHECK(open("/system/settings/advicetest.conf", O_RDONLY) < 0);
	CHECK(open("/users/alice/letters/none/there.txt", O_RDONLY) < 0);
	CHECK(open("/users/alice/app-data/notes-dev/first-run", O_RDONLY) < 0);
	CHECK(mkdir("/system/resources/advicetest", 0700) != 0);
}

// This machine, which network.outbound reaches.
static void connects_out(void) {
	int fd = socket(AF_INET, SOCK_DGRAM, 0);
	CHECK(fd >= 0);
	struct sockaddr_in to = at("127.0.0.1", 9);
	CHECK(connect(fd, (struct sockaddr *)&to, sizeof(to)) == 0);
	close(fd);
}

// An address of the network the machine is on, whichever that is.
DOES(connects_nearby) {
	int fd = socket(AF_INET, SOCK_STREAM, 0);
	CHECK(fd >= 0);
	struct sockaddr_in to = at("169.254.1.9", 445);
	CHECK(connect(fd, (struct sockaddr *)&to, sizeof(to)) != 0);
	close(fd);
}

DOES(listens) {
	int fd = socket(AF_INET, SOCK_STREAM, 0);
	CHECK(fd >= 0);
	struct sockaddr_in to = at("127.0.0.1", 8080);
	CHECK_ERROR(bind(fd, (struct sockaddr *)&to, sizeof(to)), EACCES);
	close(fd);
}

// Whether the kernel traces this program, as /processes says.
static bool traced(void) {
	char path[64];
	snprintf(path, sizeof(path), "/processes/%d/status", (int)getpid());
	FILE *status = fopen(path, "r");
	CHECK(status != NULL);
	char line[128];
	int said = -1;
	while(status && fgets(line, sizeof(line), status))
		if(strncmp(line, "traced: ", 8) == 0)
			said = strcmp(line + 8, "yes\n") == 0;
	if(status)
		fclose(status);
	CHECK(said >= 0);
	return said == 1;
}

static void alone(void) {
	CHECK(traced());
	looks_for_what_is_not_there();
	looks_a_name_up();
	opens_a_connection();
	reads_a_picture();
	// Said once, and counted.
	reads_a_picture();
	reads_a_picture();
	changes_a_letter();
	makes_code();
	shows_a_notification();
}

static void online(void) {
	CHECK(traced());
	connects_out();
	connects_nearby();
	listens();
}

static void installed(void) {
	CHECK(!traced());
	opens_a_connection();
	reads_a_picture();
}

// Where in a program a call was made, a refused one or any, is told with
// what is on its stack. So it is told to the maker of a process that has not
// run; of a program that runs, nobody is told.
static void rules(void) {
	const uint32_t me = RADIX_STARTUP_SLOT_PROCESS;
	const uint32_t refused = RADIX_TRACE_FLAGS_REFUSED;
	const uint32_t callers = refused | RADIX_TRACE_FLAGS_CALLER;
	uint32_t s[3];
	spare(s, 3);
	uint32_t made = s[0], trace = s[1], other = s[2];
	CHECK(radix_process_create(me, RADIX_OBJECT_KIND_PROCESS, 128, made) == 0);
	CHECK_STATUS(radix_process_trace_new(me, made, RADIX_TRACE_FLAGS_REACHED, trace), EINVAL);
	CHECK(rights_of(trace) == 0);
	// Of the refusals, and of all its calls.
	const uint32_t of[] = {callers, RADIX_TRACE_FLAGS_CALLER};
	for(int i = 0; i < 2; i++) {
		CHECK(radix_process_trace_new(me, made, of[i], trace) == 0);
		CHECK(rights_of(trace) != 0);
		CHECK_STATUS(radix_process_trace_new(me, made, of[i], other), EBUSY);
		// Nobody can read it any more, so the next may be made.
		radix_capability_delete(trace);
	}
	radix_capability_delete(made);

	CHECK_STATUS(radix_process_trace_new(me, me, callers, trace), EBUSY);
	pid_t child = fork();
	if(child == 0) {
		pause();
		_exit(0);
	}
	CHECK(child > 0);
	for(int i = 0; i < 2; i++)
		CHECK_STATUS(radix_process_trace(me, (uint64_t)child, of[i], trace), EINVAL);
	CHECK(rights_of(trace) == 0);
	CHECK(radix_process_trace(me, (uint64_t)child, refused, trace) == 0);
	radix_capability_delete(trace);
	CHECK(kill(child, SIGKILL) == 0);
	CHECK(waitpid(child, NULL, 0) == child);
}

// What the news is to say of a thing.
struct thing {
	const char *permission, *words;
	// How often it came; 0 for as often as the C library tries it.
	int count;
	// The function that did it.
	const char *start, *stop;
};

#define DONE_BY(thing) __start_in_##thing, __stop_in_##thing

static const struct thing ALONE[] = {
		{"network.outbound", "look up a name on the network", 0, DONE_BY(looks_a_name_up)},
		{"network.outbound", "open a network connection", 1, DONE_BY(opens_a_connection)},
		{"files.folder", "read ~/pictures", 3, DONE_BY(reads_a_picture)},
		{"files.home", "change ~/letters", 1, DONE_BY(changes_a_letter)},
		{"memory.jit", "make memory that is writable and executable", 1, DONE_BY(makes_code)},
		{"notifications", "1 notification not shown", 1, DONE_BY(shows_a_notification)},
};

static const struct thing ONLINE[] = {
		{"network.local", "connect to 169.254.1.9, port 445", 1, DONE_BY(connects_nearby)},
		{"network.listen", "listen on port 8080", 1, DONE_BY(listens)},
};

// Whether the address `place` of the program's file is in the function of
// `thing`. A program that can be loaded anywhere has its header at 0 in its
// file, and one that cannot is where its file says.
static bool is_in(uint64_t place, const struct thing *thing) {
	uint64_t load = __ehdr_start.e_type == ET_DYN ? (uint64_t)&__ehdr_start : 0;
	return (uint64_t)thing->start - load <= place && place <= (uint64_t)thing->stop - load;
}

// Where `line` has `"key":` and what follows, or an empty text.
static const char *value(const char *line, const char *key) {
	char name[64];
	snprintf(name, sizeof(name), "\"%s\":", key);
	const char *found = strstr(line, name);
	return found ? found + strlen(name) : "";
}

// Whether `text` starts with the string `wanted`, in quotes.
static bool is(const char *text, const char *wanted) {
	size_t length = strlen(wanted);
	return text[0] == '"' && strncmp(text + 1, wanted, length) == 0 && text[1 + length] == '"';
}

// The next number of the list at `*list`, which it then points behind; -1 at
// its end.
static long long next(const char **list) {
	if(**list != '[' && **list != ',')
		return -1;
	char *end;
	long long number = strtoll(*list + 1, &end, 10);
	if(end == *list + 1)
		return -1;
	*list = end;
	return number;
}

// Checks the line of news about the thing refused as the `n`th of `things`.
static void check_refused(const char *line, const struct thing *things, int count, int n) {
	if(n >= count || !is(value(line, "permission"), things[n].permission) ||
			!is(value(line, "what"), things[n].words)) {
		printf("%s: not the refusal that comes here: %s", check_name, line);
		CHECK(!"another refusal");
		return;
	}
	CHECK(strncmp(value(line, "asked"), "false", 5) == 0);
	// The first place in one of the functions is in the one that did it:
	// before it come those in the C library.
	const char *frames = value(line, "frames");
	long long place;
	while((place = next(&frames)) >= 0) {
		for(int i = 0; i < count; i++) {
			if(!is_in((uint64_t)place, &things[i]))
				continue;
			if(i != n)
				printf("%s: \"%s\" is said of the function that did \"%s\"\n", check_name,
						things[n].words, things[i].words);
			CHECK(i == n);
			return;
		}
	}
	printf("%s: no place in the program: %s", check_name, line);
	CHECK(!"a refusal without its place");
}

// Checks the news in `path` of a run that was to be refused `things`, and
// that it says that it used `used`.
static void check_news(const char *path, const struct thing *things, int count, const char *used) {
	FILE *news = fopen(path, "r");
	CHECK(news != NULL);
	if(!news)
		return;
	static char line[256 << 10];
	int refused = 0;
	bool ended = false;
	while(fgets(line, sizeof(line), news)) {
		const char *kind = value(line, "kind");
		if(is(kind, "refused")) {
			check_refused(line, things, count, refused);
			refused++;
		} else if(is(kind, "out") && strstr(line, "FAILED")) {
			printf("%s: the app: %s", check_name, line);
			CHECK(!"a check of the app's failed");
		} else if(is(kind, "ended")) {
			ended = true;
			const char *counts = value(line, "refused");
			for(int i = 0; i < count; i++) {
				long long came = next(&counts);
				CHECK(things[i].count ? came == things[i].count : came > 0);
			}
			CHECK(next(&counts) == -1);
			CHECK(strncmp(value(line, "used"), used, strlen(used)) == 0);
		}
	}
	fclose(news);
	CHECK(refused == count);
	CHECK(ended);
}

#define COUNT(things) ((int)(sizeof(things) / sizeof((things)[0])))

int main(int argc, char **argv) {
	check_start("advicetest");
	const char *what = argc > 1 ? argv[1] : "";
	if(argc == 2 && strcmp(what, "alone") == 0)
		RUN(alone);
	else if(argc == 2 && strcmp(what, "online") == 0)
		RUN(online);
	else if(argc == 2 && strcmp(what, "installed") == 0)
		RUN(installed);
	else if(argc == 2 && strcmp(what, "rules") == 0)
		RUN(rules);
	else if(argc == 4 && strcmp(what, "news") == 0 && strcmp(argv[3], "alone") == 0)
		check_news(argv[2], ALONE, COUNT(ALONE), "[]");
	else if(argc == 4 && strcmp(what, "news") == 0 && strcmp(argv[3], "online") == 0)
		check_news(argv[2], ONLINE, COUNT(ONLINE), "[\"network.outbound\"]");
	else
		check_failed(__FILE__, __LINE__, "its arguments are those its first lines name", EINVAL);
	return check_end();
}
