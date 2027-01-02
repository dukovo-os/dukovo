// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The accounts boot test (ADR 0218). Spark starts it as root with the
// services, authd(8) among them, and the names capability (`--names`).
// It makes two accounts with user(8), alice an administrator and bob with
// an empty password, and checks the files authd writes, their modes and
// the homes, and what getpwnam(3), getgrnam(3), id(1) and `user list`
// read of them. Then it asks authd over its socket as sign-in will: a
// right password passes; a wrong one, or a name there is not, is
// answered the same way and only after a wait, and tries made at once
// wait their turn. Root changes alice's password with passwd(1). Then it
// starts itself as alice, with a root that acts for her and has no bypass
// right: she changes her own password, given hers, but not bob's, makes
// no account, checks no password but hers, and cannot read the hashes or
// change the account files. Before she starts, root makes a group of
// people's accounts with group(8) (ADR 1114), changes its members and its
// name, and is refused what is not a custom group's to change, a member
// that cannot be one and a line of the group file the C library would
// read in two; alice reads the groups and changes none. Last, root
// changes accounts (ADR 0220): their settings; disabling bob ends what
// runs for him at once, and enabling him opens his account again;
// renaming waits until nothing runs for it, and moves its home, and his
// name in the group; removing him takes him out of it, and retires his
// number, as removing the group retires its own, which no account gets;
// his home is kept, archived or deleted as asked. Accounts end (ADR 1115):
// a last day that is past ends what runs for bob, and his right password
// is refused with the words of ACC-114 until `--expires never`; the last
// administrator who lasts is given no end; a new account's end date and
// mark to change its password are read by root and by the account itself,
// and by no other. The password policy (ADR 1116) turns away a short, a
// common and a name-holding password, in the command and in authd, takes a
// good one, and is root's to change.

#include <dirent.h>
#include <fcntl.h>
#include <grp.h>
#include <pwd.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>

#include "authd.h"
#include "check.h"
#include "names.h"
#include "programs.h"

// This program, beneath the root.
#define PROGRAM "system/tests/posix/accounttest"
#define USER "/system/commands/user"
#define PASSWD "/system/commands/passwd"
#define ID "/system/commands/id"
#define GROUP_COMMAND "/system/commands/group"
#define GROUP_FILE "/system/settings/group"
#define PASSWORDS "/system/state/authd/passwords"
#define RETIRED "/system/state/authd/retired"
// Where bob says he is ready.
#define BOB_READY "/users/bob/ready"
#define ALICE 1000
#define BOB 1001
#define ADMINS 10
// The number of erin, the last account made: the first none has had.
#define ERIN 1006
// The number of the first group people make: the lowest no account has.
#define FAMILY 1002
// Where the password policy is kept when it is on.
#define POLICY_FILE "/system/settings/password-policy"
// The words of the refusal that only an administrator changes groups.
#define NOT_ADMINISTRATOR "group: only an administrator, inside elevate, changes groups"
// What authd answers a wrong password, and a name there is not.
#define WRONG "no the name or the password is wrong\n"
// The wait before that answer, at first, in milliseconds.
#define WAIT_MS 2000

// What a program wrote to its standard error.
static char errors[4096];

// Runs `argv` given `input`, as run_program does, with what it writes to
// its standard error in `errors`.
static int run_both(const char *const argv[], const char *input) {
	char path[64];
	snprintf(path, sizeof(path), "/tmp/accounttest-%d.err", (int)getpid());
	int fd = open(path, O_RDWR | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
	int saved = dup(STDERR_FILENO);
	CHECK(fd >= 0 && saved >= 0);
	dup2(fd, STDERR_FILENO);
	int status = run_program(argv, input, strlen(input));
	dup2(saved, STDERR_FILENO);
	close(saved);
	ssize_t got = pread(fd, errors, sizeof(errors) - 1, 0);
	errors[got > 0 ? got : 0] = 0;
	close(fd);
	unlink(path);
	return status;
}

// Checks that `argv` given `input` exits with `status`, writes exactly
// `out`, and writes `err` among its errors.
static void account(const char *file, int line, int status, const char *input, const char *out,
		const char *err, const char *const argv[]) {
	int got = run_both(argv, input);
	if(got != status || strcmp(output, out) || !strstr(errors, err)) {
		char what[1024];
		snprintf(what, sizeof(what), "%s %s exited with %d, wrote \"%.300s\" and \"%.300s\"",
				argv[0], argv[1] ? argv[1] : "", got, output, errors);
		check_failed(file, line, what, 0);
	}
}

#define ACCOUNT(status, input, out, err, ...) \
	account(__FILE__, __LINE__, status, input, out, err, (const char *const[]){__VA_ARGS__, NULL})

// Checks that authd answers `request` with `expected`, after at least
// `at_least` milliseconds.
static void asks(const char *file, int line, const char *request, size_t len, const char *expected,
		long long at_least) {
	long long start = check_now_ns();
	char answer[256];
	read_answer(send_request(request, len), answer, sizeof(answer));
	long long took = (check_now_ns() - start) / 1000000;
	if(strcmp(answer, expected) || took < at_least) {
		char what[512];
		snprintf(what, sizeof(what), "authd answered \"%.200s\" after %lld ms", answer, took);
		check_failed(file, line, what, 0);
	}
}

#define ASKS(request, expected, at_least) \
	asks(__FILE__, __LINE__, REQUEST(request), expected, at_least)

// Checks that authd answers `request` with `expected` and then the number
// of seconds, as the answer of `lifecycle` ends.
static void asks_seconds(const char *file, int line, const char *request, size_t len,
		const char *expected) {
	char answer[256];
	read_answer(send_request(request, len), answer, sizeof(answer));
	size_t head = strlen(expected);
	size_t digits = strspn(answer + head, "0123456789");
	if(strncmp(answer, expected, head) || digits == 0 || strcmp(answer + head + digits, "\n")) {
		char what[512];
		snprintf(what, sizeof(what), "authd answered \"%.200s\"", answer);
		check_failed(file, line, what, 0);
	}
}

#define ASKS_SECONDS(request, expected) asks_seconds(__FILE__, __LINE__, REQUEST(request), expected)

// Whether the file `path` holds `text`.
static int holds(const char *path, const char *text) {
	static char data[8192];
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	if(fd < 0)
		return 0;
	ssize_t len = read(fd, data, sizeof(data) - 1);
	close(fd);
	data[len > 0 ? len : 0] = 0;
	return strstr(data, text) != NULL;
}

// Checks that `path` is a directory or file of `mode`, `owner`'s, in
// `owner`'s group.
static void owned(const char *file, int line, const char *path, mode_t mode, uid_t owner) {
	struct stat st;
	if(stat(path, &st) != 0 || (st.st_mode & 07777) != mode || st.st_uid != owner ||
			st.st_gid != owner) {
		char what[256];
		snprintf(what, sizeof(what), "%s is %o, of %d:%d", path, st.st_mode & 07777,
				(int)st.st_uid, (int)st.st_gid);
		check_failed(file, line, what, errno);
	}
}

#define OWNED(path, mode, owner) owned(__FILE__, __LINE__, path, mode, owner)

// user(8) makes accounts, and refuses names that are taken or cannot be
// names.
static void making(void) {
	ACCOUNT(0, "wonderland\n", "Made alice, number 1000, home /users/alice\n", "", USER, "add",
			"--admin", "--full-name", "Alice Liddell", "alice");
	// No rules: an empty password is taken, with a warning.
	ACCOUNT(0, "\n", "Made bob, number 1001, home /users/bob\n",
			"With no password, anyone at this machine can sign in as bob.", USER, "add", "bob");
	ACCOUNT(1, "x\n", "", "user: there is an account called alice already", USER, "add", "alice");
	ACCOUNT(1, "x\n", "", "user: there is an account called root already", USER, "add", "root");
	ACCOUNT(1, "x\n", "", "user: there is a group admins already", USER, "add", "admins");
	// The names the system keeps for its groups are no account's.
	ACCOUNT(1, "x\n", "", "user: console is kept for the system's own groups", USER, "add",
			"console");
	ACCOUNT(1, "x\n", "", "user: nobody is kept for the system's own groups", USER, "add",
			"nobody");
	ACCOUNT(1, "x\n", "", "user: `Mallory` cannot be a name", USER, "add", "Mallory");
	ACCOUNT(1, "x\n", "", "no colon or line break", USER, "add", "--full-name", "a:b", "carol");
	ACCOUNT(1, "", "", "the standard input ended before a password", USER, "add", "carol");
}

// The account files authd wrote, and the homes it made.
static void files(void) {
	const char *passwd = "/system/settings/passwd";
	CHECK(holds(passwd, "\nalice:x:1000:1000:Alice Liddell:/users/alice:/system/commands/nukesh\n"));
	CHECK(holds(passwd, "\nbob:x:1001:1001::/users/bob:/system/commands/nukesh\n"));
	CHECK(!holds(passwd, "argon2"));
	const char *group = "/system/settings/group";
	CHECK(holds(group, "\nadmins:x:10:alice\n"));
	CHECK(holds(group, "\nalice:x:1000:\nbob:x:1001:\n"));
	OWNED(passwd, 0644, 0);
	OWNED(group, 0644, 0);
	// The hashes, which only authd reads: Argon2id at RFC 9106's second
	// recommendation, and none for an empty password.
	OWNED("/system/state/authd", 0700, 0);
	OWNED(PASSWORDS, 0600, 0);
	CHECK(holds(PASSWORDS, "alice:$argon2id$v=19$m=65536,t=3,p=4$"));
	CHECK(holds(PASSWORDS, "\nbob::\n"));
	CHECK(!holds(PASSWORDS, "wonderland"));
	OWNED("/users/alice", 0700, ALICE);
	OWNED("/users/alice/documents", 0755, ALICE);
	OWNED("/users/alice/applications", 0755, ALICE);
	OWNED("/users/bob", 0700, BOB);
}

// What the C library and the tools read of the accounts.
static void reading(void) {
	struct passwd *pw = getpwnam("alice");
	CHECK(pw && pw->pw_uid == ALICE && pw->pw_gid == ALICE);
	CHECK(pw && !strcmp(pw->pw_dir, "/users/alice") && !strcmp(pw->pw_gecos, "Alice Liddell"));
	CHECK(pw && !strcmp(pw->pw_shell, "/system/commands/nukesh"));
	pw = getpwuid(BOB);
	CHECK(pw && !strcmp(pw->pw_name, "bob"));
	struct group *gr = getgrnam("admins");
	CHECK(gr && gr->gr_gid == ADMINS && gr->gr_mem[0] && !strcmp(gr->gr_mem[0], "alice"));
	CHECK(gr && gr->gr_mem[0] && !gr->gr_mem[1]);
	CONTAINS("uid=1000(alice) gid=1000(alice) groups=1000(alice),10(admins)", ID, "alice");
	CONTAINS("uid=1001(bob) gid=1001(bob) groups=1001(bob)", ID, "bob");
	char expected[512];
	snprintf(expected, sizeof(expected),
			"%-16s %6s  %-13s  %-8s  %-20s %s\n%-16s %6d  %-13s  %-8s  %-20s %s\n"
			"%-16s %6d  %-13s  %-8s  %s\n",
			"NAME", "NUMBER", "KIND", "STATE", "HOME", "FULL NAME", "alice", ALICE,
			"administrator", "enabled", "/users/alice", "Alice Liddell", "bob", BOB, "user",
			"enabled", "/users/bob");
	ACCOUNT(0, "", expected, "", USER, "list");
}

// authd's answers on its socket, to root, as sign-in will ask.
static void checking(void) {
	ASKS("check\0alice\0wonderland\0", "ok\n", 0);
	ASKS("check\0bob\0\0", "ok\n", 0);
	// A wrong password, and a name there is not, are answered alike, and
	// only after a wait.
	ASKS("check\0bob\0x\0", WRONG, WAIT_MS);
	ASKS("check\0nobody\0x\0", WRONG, WAIT_MS);
	// Tries at once wait their turn: the second is answered a wait after
	// the first.
	long long start = check_now_ns();
	int first = send_request(REQUEST("check\0alice\0wrong\0"));
	int second = send_request(REQUEST("check\0alice\0wrong again\0"));
	char answer[256];
	read_answer(first, answer, sizeof(answer));
	long long took_first = (check_now_ns() - start) / 1000000;
	CHECK(!strcmp(answer, WRONG) && took_first >= WAIT_MS);
	read_answer(second, answer, sizeof(answer));
	long long took_second = (check_now_ns() - start) / 1000000;
	CHECK(!strcmp(answer, WRONG) && took_second >= 2 * WAIT_MS);
	if(took_first < WAIT_MS || took_second < 2 * WAIT_MS)
		printf("accounttest: the wrong passwords took %lld and %lld ms\n", took_first,
				took_second);
	// The right one still opens it, once its turn comes.
	ASKS("check\0alice\0wonderland\0", "ok\n", 0);
	ASKS("bogus\0", "no a request authd does not know\n", 0);
}

// Root changes a password without the one it had.
static void changing(void) {
	ACCOUNT(0, "looking-glass\n", "", "The password of alice is changed.", PASSWD, "alice");
	ASKS("check\0alice\0looking-glass\0", "ok\n", 0);
	ASKS("check\0alice\0wonderland\0", WRONG, WAIT_MS);
	ACCOUNT(1, "x\n", "", "passwd: there is no account called nobody", PASSWD, "nobody");
}

// What `group list` writes when the one custom group is `name`, number
// `number`, with `members`.
static void group_table(char *table, size_t size, const char *name, int number,
		const char *members) {
	snprintf(table, size, "%-16s %6s  %s\n%-16s %6d  %s\n", "NAME", "NUMBER", "MEMBERS", name,
			number, members);
}

// Makes a hand-made group, `wide`, whose line of the group file is 506
// bytes: it fits, and one more name in it would not.
static void make_wide_group(void) {
	char line[600];
	size_t len = snprintf(line, sizeof(line), "wide:x:1500:");
	for(int i = 1; i <= 99; i++)
		len += snprintf(line + len, sizeof(line) - len, i < 99 ? "m%03d," : "m%03d\n", i);
	CHECK(len == 506 + 1);
	FILE *file = fopen(GROUP_FILE, "a");
	CHECK(file != NULL);
	CHECK(fputs(line, file) >= 0);
	CHECK(fclose(file) == 0);
}

// group(8) makes a group of people's accounts and changes its members and
// name, and refuses what it does not change (ADR 1114).
static void grouping(void) {
	char table[512];
	ACCOUNT(0, "",
			"Made the group family, number 1002.\n"
			"Its members: alice, bob. Each has it from their next sign-in.\n",
			"", GROUP_COMMAND, "add", "--members", "alice,bob", "family");
	CHECK(holds(GROUP_FILE, "\nfamily:x:1002:alice,bob\n"));
	OWNED(GROUP_FILE, 0644, 0);
	struct group *gr = getgrnam("family");
	CHECK(gr && gr->gr_gid == FAMILY && gr->gr_mem[0] && !strcmp(gr->gr_mem[0], "alice"));
	CHECK(gr && gr->gr_mem[0] && gr->gr_mem[1] && !strcmp(gr->gr_mem[1], "bob") &&
			!gr->gr_mem[2]);
	CONTAINS("1002(family)", ID, "bob");

	// What anyone reads of the groups: the custom ones in the list, any
	// one by its name, and the JSON the console reads.
	group_table(table, sizeof(table), "family", FAMILY, "alice, bob");
	OUTPUT("", table, GROUP_COMMAND, "list");
	OUTPUT("", "Name:     family\nNumber:   1002\nKind:     custom\nMembers:  alice, bob\n",
			GROUP_COMMAND, "show", "family");
	OUTPUT("", "Name:     admins\nNumber:   10\nKind:     system\nMembers:  alice\n",
			GROUP_COMMAND, "show", "admins");
	OUTPUT("",
			"Name:     bob\nNumber:   1001\nKind:     account (the own group of the account "
			"bob)\nMembers:  none\n",
			GROUP_COMMAND, "show", "bob");
	OUTPUT("",
			"{\"groups\":[{\"name\":\"family\",\"number\":1002,"
			"\"members\":[\"alice\",\"bob\"]}]}\n",
			GROUP_COMMAND, "list", "--json");
	OUTPUT("",
			"{\"name\":\"family\",\"number\":1002,\"kind\":\"custom\","
			"\"members\":[\"alice\",\"bob\"]}\n",
			GROUP_COMMAND, "show", "--json", "family");

	// Members out, the same out again, and the name changed, which keeps
	// its number.
	OUTPUT("", "family's members: bob. A change counts from each person's next sign-in.\n",
			GROUP_COMMAND, "members", "--remove", "alice", "family");
	CHECK(holds(GROUP_FILE, "\nfamily:x:1002:bob\n"));
	OUTPUT("", "family's members: bob. A change counts from each person's next sign-in.\n",
			GROUP_COMMAND, "members", "--remove", "alice", "family");
	OUTPUT("", "Renamed the group family to household.\n", GROUP_COMMAND, "rename", "family",
			"household");
	CHECK(holds(GROUP_FILE, "\nhousehold:x:1002:bob\n") && !holds(GROUP_FILE, "family"));
	// A group that is not there is no error.
	errno = 0;
	CHECK(getgrnam("family") == NULL && errno == 0);
	struct group entry;
	struct group *found = &entry;
	char strings[512];
	CHECK(getgrnam_r("family", &entry, strings, sizeof(strings), &found) == 0 && found == NULL);
	found = &entry;
	CHECK(getgrgid_r(64999, &entry, strings, sizeof(strings), &found) == 0 && found == NULL);
	gr = getgrnam("household");
	CHECK(gr && gr->gr_gid == FAMILY && gr->gr_mem[0] && !strcmp(gr->gr_mem[0], "bob"));
	CONTAINS("1002(household)", ID, "bob");

	// Members in at the end, set, and none.
	OUTPUT("",
			"household's members: bob, alice. A change counts from each person's next "
			"sign-in.\n",
			GROUP_COMMAND, "members", "household", "--add", "alice");
	OUTPUT("", "household's members: bob. A change counts from each person's next sign-in.\n",
			GROUP_COMMAND, "members", "household", "--remove", "alice");
	OUTPUT("", "household has no members.\n", GROUP_COMMAND, "members", "--set", "",
			"household");
	CHECK(holds(GROUP_FILE, "\nhousehold:x:1002:\n"));
	OUTPUT("",
			"household's members: bob, alice. A change counts from each person's next "
			"sign-in.\n",
			GROUP_COMMAND, "members", "household", "--set", "bob, alice");
	OUTPUT("", "household's members: bob. A change counts from each person's next sign-in.\n",
			GROUP_COMMAND, "members", "household", "--set", "bob");
	OUTPUT("", "household's members: bob. A change counts from each person's next sign-in.\n",
			GROUP_COMMAND, "members", "household");
	CHECK(holds(GROUP_FILE, "\nhousehold:x:1002:bob\n"));

	// A group that is not there is found by the command (ACC-110).
	const char *none = "group: there is no group called nothing; `group list` shows the groups "
			   "(ACC-110)";
	ACCOUNT(1, "", "", none, GROUP_COMMAND, "show", "nothing");
	ACCOUNT(1, "", "", none, GROUP_COMMAND, "remove", "nothing");
	ACCOUNT(1, "", "", none, GROUP_COMMAND, "rename", "nothing", "other");
	ACCOUNT(1, "", "", none, GROUP_COMMAND, "members", "nothing", "--add", "alice");
	// Names that are taken or kept (ACC-111).
	ACCOUNT(1, "", "", "there is a group called bob already: choose another name (ACC-111)",
			GROUP_COMMAND, "add", "bob");
	ACCOUNT(1, "", "", "there is a group called household already", GROUP_COMMAND, "add",
			"household");
	ACCOUNT(1, "", "", "admins is kept for the system's own groups: choose another name (ACC-111)",
			GROUP_COMMAND, "add", "admins");
	ACCOUNT(1, "", "", "nogroup is kept for the system's own groups", GROUP_COMMAND, "add",
			"nogroup");
	ACCOUNT(1, "", "",
			"names that end in -socket are kept for apps' socket groups: choose another name "
			"(ACC-111)",
			GROUP_COMMAND, "add", "web-socket");
	ACCOUNT(1, "", "", "(ACC-111)", GROUP_COMMAND, "rename", "household", "bob");
	// Groups the command does not change (ACC-112).
	ACCOUNT(1, "", "", "admins is a system group: `user set --admin NAME` puts an account in it",
			GROUP_COMMAND, "members", "admins", "--add", "bob");
	ACCOUNT(1, "", "", "alice is the own group of the account alice, which goes with it",
			GROUP_COMMAND, "remove", "alice");
	ACCOUNT(1, "", "", "admins is a system group", GROUP_COMMAND, "rename", "admins", "other");
	// Members that cannot be (ACC-113), and accounts there are not
	// (ACC-101); nothing changes.
	ACCOUNT(1, "", "", "root is not a person's account (ACC-113)", GROUP_COMMAND, "members",
			"household", "--add", "root");
	ACCOUNT(1, "", "", "root is not a person's account (ACC-113)", GROUP_COMMAND, "add",
			"--members", "alice,root", "zzz");
	ACCOUNT(1, "", "", "there is no account called nobody", GROUP_COMMAND, "members",
			"household", "--add", "nobody");
	CHECK(!holds(GROUP_FILE, "zzz") && holds(GROUP_FILE, "\nhousehold:x:1002:bob\n"));
	// A mistake in the command line has no ID, and exits with 2.
	ACCOUNT(2, "", "", "group: --set gives all the members, so it cannot go with --add",
			GROUP_COMMAND, "members", "household", "--set", "bob", "--add", "alice");
	ACCOUNT(2, "", "", "cannot be a name", GROUP_COMMAND, "add", "Mallory");
	ACCOUNT(2, "", "", "which? list, show, add, remove, rename or members", GROUP_COMMAND);

	// A line the C library would read in two is refused, and the file
	// stays as it was.
	make_wide_group();
	ACCOUNT(1, "", "", "programs read 511 at most", GROUP_COMMAND, "members", "wide", "--add",
			"alice");
	CHECK(holds(GROUP_FILE, ",m098,m099\n") && !holds(GROUP_FILE, "m099,alice"));
	CONTAINS("Removed the group wide. Its number, 1500, is never given again",
			GROUP_COMMAND, "remove", "wide");
	CHECK(!holds(GROUP_FILE, "wide") && holds(RETIRED, "1500:wide:"));
	// What is left is the one group, bob its only member.
	group_table(table, sizeof(table), "household", FAMILY, "bob");
	OUTPUT("", table, GROUP_COMMAND, "list");
}

// As alice, with a root that acts for her.
static int alice(void) {
	check_start("accounttest (alice)");
	CHECK(getuid() == ALICE && getgid() == ALICE);
	// Her own password, given hers: from the standard input, the one she
	// has, then the new one.
	ACCOUNT(1, "wrong\nqueen of hearts\n", "", "passwd: the name or the password is wrong",
			PASSWD);
	ACCOUNT(0, "looking-glass\nqueen of hearts\n", "", "The password of alice is changed.",
			PASSWD);
	ACCOUNT(1, "queen of hearts\nx\n", "",
			"passwd: only its owner, or an administrator inside elevate, changes a password",
			PASSWD, "bob");
	ACCOUNT(1, "x\n", "", "user: only an administrator, inside elevate, makes accounts", USER,
			"add", "carol");
	// She checks her own password, as a screen lock does, and no one
	// else's, whether the account is there or not.
	ASKS("check\0alice\0queen of hearts\0", "ok\n", 0);
	const char *only = "no a program checks only the password of the user it runs for\n";
	ASKS("check\0bob\0\0", only, 0);
	ASKS("check\0nobody\0x\0", only, 0);
	// The hashes are root's alone, and the account files only authd's to
	// change.
	CHECK_ERROR(open(PASSWORDS, O_RDONLY | O_CLOEXEC), EACCES);
	CHECK_ERROR(open("/system/settings/passwd", O_WRONLY | O_CLOEXEC), EACCES);
	CHECK(holds("/system/settings/passwd", "\nalice:x:1000:"));
	// She reads the groups, and changes none.
	char table[512];
	group_table(table, sizeof(table), "household", FAMILY, "bob");
	ACCOUNT(0, "", table, "", GROUP_COMMAND, "list");
	ACCOUNT(1, "", "", NOT_ADMINISTRATOR, GROUP_COMMAND, "add", "x");
	ACCOUNT(1, "", "", NOT_ADMINISTRATOR, GROUP_COMMAND, "members", "household", "--add", "alice");
	ACCOUNT(1, "", "", NOT_ADMINISTRATOR, GROUP_COMMAND, "remove", "household");
	ACCOUNT(1, "", "", NOT_ADMINISTRATOR, GROUP_COMMAND, "rename", "household", "mine");
	CHECK(holds(GROUP_FILE, "\nhousehold:x:1002:bob\n") && !holds(GROUP_FILE, "\nx:"));
	// She reads the password policy, and cannot turn it on.
	ACCOUNT(0, "", "The password policy is off: a new password gets a warning if it is empty, "
			"short or common, and its person decides.\n", "", USER, "policy");
	ACCOUNT(1, "", "", "only an administrator, inside elevate, changes the password policy",
			USER, "policy", "on");
	CHECK_ERROR(access(POLICY_FILE, F_OK), ENOENT);
	// Her home is hers, and bob's is closed to her.
	CHECK(access("/users/alice/documents", W_OK) == 0);
	CHECK_ERROR(open("/users/bob", O_RDONLY | O_DIRECTORY | O_CLOEXEC), EACCES);
	return check_end();
}

// As erin: she reads her own end date and mark, and no one else's.
static int erin(void) {
	check_start("accounttest (erin)");
	CHECK(getuid() == ERIN);
	ASKS_SECONDS("lifecycle\0erin\0", "ok expires=2099-12-31 change-password=yes password-changed=");
	const char *only = "no only an administrator, inside elevate, or the account itself reads its "
			   "end date\n";
	ASKS("lifecycle\0alice\0", only, 0);
	ASKS("lifecycle\0nobody\0", only, 0);
	return check_end();
}

// As bob: he makes a child, says he is ready, and waits with it.
static int bob(void) {
	pid_t child = fork();
	CHECK(child >= 0);
	if(child == 0)
		for(;;)
			pause();
	int fd = open(BOB_READY, O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC, 0644);
	CHECK(fd >= 0);
	close(fd);
	for(;;)
		pause();
}

// The name of the archive of carol's home in /users/.removed, in `path`.
static int carol_archive(char *path, size_t size) {
	DIR *dir = opendir("/users/.removed");
	if(!dir)
		return 0;
	struct dirent *entry;
	int found = 0;
	while(!found && (entry = readdir(dir))) {
		size_t len = strlen(entry->d_name);
		if(!strncmp(entry->d_name, "carol-", 6) && len > 8 &&
				!strcmp(entry->d_name + len - 8, ".tar.zst"))
			found = snprintf(path, size, "/users/.removed/%s", entry->d_name) < (int)size;
	}
	closedir(dir);
	return found;
}

// Starts what bob runs, a process and a child, once he says he is ready.
static pid_t start_bob(void) {
	unlink(BOB_READY);
	char *const bob_args[] = {"accounttest", "bob", NULL};
	pid_t pid = start_as(PROGRAM, BOB, BOB, NULL, 0, bob_args);
	for(int i = 0; i < 1000 && access(BOB_READY, F_OK) != 0; i++)
		check_sleep_ms(10);
	CHECK(access(BOB_READY, F_OK) == 0);
	return pid;
}

// A last day that is past ends what runs for bob at once, as disabling
// him does, and his right password is refused until he has no end date
// (ADR 1115).
static void ending(void) {
	pid_t pid = start_bob();
	// A day that is past ends the account at once, which a script must say.
	ACCOUNT(1, "", "",
			"bob's account would end at once, as its last day, 2020-01-01, is past: say --yes "
			"to end it",
			USER, "set", "--expires", "2020-01-01", "bob");
	int status = 0;
	CHECK(waitpid(pid, &status, WNOHANG) == 0);
	OUTPUT("", "bob is changed: ended after 2020-01-01, 2 of its processes ended.\n", USER,
			"set", "--expires", "2020-01-01", "--yes", "bob");
	CHECK(waitpid(pid, &status, 0) == pid && WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
	ASKS("check\0bob\0\0",
			"no the account bob has ended: its last day was 2020-01-01; an administrator gives "
			"it a new end date with elevate user set --expires DATE bob, or none with "
			"--expires never (ACC-114)\n",
			0);
	char line[256];
	snprintf(line, sizeof(line), "%-16s %6d  %-13s  %-8s  %-20s %s\n", "bob", BOB, "user",
			"ended", "/users/bob", "Bob Smith");
	CONTAINS(line, USER, "list");
	OUTPUT("", "bob is changed: never ends.\n", USER, "set", "--expires", "never", "bob");
	ASKS("check\0bob\0\0", "ok\n", 0);
	// The last administrator who lasts is given no end date.
	ACCOUNT(1, "", "",
			"that would leave no administrator: alice is the only one whose account is enabled "
			"and has no end date, and Rescue and recovery need one; make another account an "
			"administrator first (ACC-102)",
			USER, "set", "--expires", "2099-12-31", "alice");
	CHECK(!holds("/system/state/authd/lifecycle", " expires "));
}

// With the password policy on, a short, a common and a name-holding
// password are refused, by passwd(1) before it asks authd and by authd
// itself, and a good one is taken (ADR 1116).
static void refusing(void) {
	ACCOUNT(0, "", "The password policy is off: a new password gets a warning if it is empty, "
			"short or common, and its person decides.\n", "", USER, "policy");
	OUTPUT("",
			"The password policy is on: a new password has 8 characters at least, and is "
			"refused if it is one of the passwords people use most or holds the account's "
			"name.\n",
			USER, "policy", "on", "--least", "8");
	CHECK(holds(POLICY_FILE, "\nleast 8\n"));
	const char *short_words =
			"the password policy refuses it: it has 5 characters, and the policy asks for 8 at "
			"least (ACC-116)";
	const char *common_words =
			"the password policy refuses it: it is one of the passwords people use most, which "
			"are tried first (ACC-116)";
	const char *name_words = "the password policy refuses it: it holds the account's name (ACC-116)";
	ACCOUNT(1, "short\n", "", short_words, PASSWD, "bob");
	ACCOUNT(1, "password1\n", "", common_words, PASSWD, "bob");
	ACCOUNT(1, "xbobx-wagon-7\n", "", name_words, PASSWD, "bob");
	// The command looks first, so authd is asked what it does of the same.
	ASKS("passwd\0bob\0\0short\0",
			"no the password policy refuses it: it has 5 characters, and the policy asks for 8 "
			"at least (ACC-116)\n",
			0);
	ASKS("passwd\0bob\0\0password1\0",
			"no the password policy refuses it: it is one of the passwords people use most, "
			"which are tried first (ACC-116)\n",
			0);
	ASKS("passwd\0bob\0\0xbobx-wagon-7\0",
			"no the password policy refuses it: it holds the account's name (ACC-116)\n", 0);
	ASKS("check\0bob\0\0", "ok\n", 0);
	// A good one is taken.
	ACCOUNT(0, "violet-otter-42\n", "", "The password of bob is changed.", PASSWD, "bob");
	ASKS("check\0bob\0violet-otter-42\0", "ok\n", 0);
	CONTAINS("\"on\":true,\"least\":8", USER, "policy", "--json");
	OUTPUT("",
			"The password policy is off: a new password gets a warning if it is empty, short or "
			"common, and its person decides.\n",
			USER, "policy", "off");
	CHECK_ERROR(access(POLICY_FILE, F_OK), ENOENT);
	// Off, a common password gets a warning, and is taken.
	ACCOUNT(0, "password1\n", "",
			"This is one of the passwords people use most, which are tried first.", PASSWD,
			"bob");
	ASKS("check\0bob\0password1\0", "ok\n", 0);
	ACCOUNT(0, "\n", "", "The password of bob is changed.", PASSWD, "bob");
	ASKS("check\0bob\0\0", "ok\n", 0);
}

// Accounts changed, disabled, renamed and removed (ADR 0220).
static void lifecycle(void) {
	// Settings: the full name, and being an administrator, but not
	// taking away the last one's: authd refuses that (ACC-102), whoever
	// asks.
	OUTPUT("", "bob is changed: full name \"Bob Smith\".\n", USER, "set", "--full-name",
			"Bob Smith", "bob");
	CHECK(holds("/system/settings/passwd", "\nbob:x:1001:1001:Bob Smith:/users/bob:"));
	OUTPUT("", "bob is changed: an administrator.\n", USER, "set", "--admin", "bob");
	CHECK(holds("/system/settings/group", "\nadmins:x:10:alice,bob\n"));
	OUTPUT("", "bob is changed: not an administrator.\n", USER, "set", "--no-admin", "bob");
	CHECK(holds("/system/settings/group", "\nadmins:x:10:alice\n"));
	ACCOUNT(1, "", "", "user: that would leave no administrator: alice is the only one", USER,
			"set", "--no-admin", "alice");
	ACCOUNT(1, "", "", "user: that would leave no administrator: alice is the only one", USER,
			"disable", "alice");
	ACCOUNT(1, "", "", "user: root is not a person's account", USER, "disable", "root");

	// While bob runs something, his account is not renamed; disabled, it
	// all ends at once, and nothing signs in to it until it is enabled.
	pid_t pid = start_bob();
	ACCOUNT(1, "", "", "user: bob is running 2 processes: rename the account once bob has", USER,
			"rename", "bob", "robert");
	OUTPUT("", "bob is disabled: 2 of its processes ended. user enable bob enables it again.\n",
			USER, "disable", "bob");
	int status = 0;
	CHECK(waitpid(pid, &status, 0) == pid && WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
	CHECK(holds(PASSWORDS, "\nbob:!:\n"));
	ASKS("check\0bob\0\0",
			"no the account bob is disabled: an administrator enables it with elevate user "
			"enable bob\n",
			0);
	char line[256];
	snprintf(line, sizeof(line), "%-16s %6d  %-13s  %-8s  %-20s %s\n", "bob", BOB, "user",
			"disabled", "/users/bob", "Bob Smith");
	CONTAINS(line, USER, "list");
	OUTPUT("", "bob is enabled again.\n", USER, "enable", "bob");
	OUTPUT("", "bob was not disabled.\n", USER, "enable", "bob");
	ASKS("check\0bob\0\0", "ok\n", 0);
	ending();
	refusing();

	// Renamed, with his group and his home.
	OUTPUT("", "Renamed bob to robert, home /users/robert.\n", USER, "rename", "bob", "robert");
	CHECK(holds("/system/settings/passwd", "\nrobert:x:1001:1001:Bob Smith:/users/robert:"));
	CHECK(holds("/system/settings/group", "\nrobert:x:1001:\n"));
	// His name is changed in the groups he is in, too.
	CHECK(holds(GROUP_FILE, "\nhousehold:x:1002:robert\n"));
	CHECK(holds(PASSWORDS, "\nrobert::\n"));
	OWNED("/users/robert", 0700, BOB);
	CHECK_ERROR(access("/users/bob", F_OK), ENOENT);
	ASKS("check\0robert\0\0", "ok\n", 0);

	// Removed: its number is never given again, and its home goes as
	// asked, which a script must say.
	ACCOUNT(1, "", "", "say what becomes of its home", USER, "remove", "robert");
	OUTPUT("", "robert is removed: its home, /users/robert, is deleted.\n", USER, "remove",
			"--delete-home", "robert");
	CHECK(!holds("/system/settings/passwd", "robert") && !holds(PASSWORDS, "robert"));
	CHECK(!holds("/system/settings/group", "robert"));
	CHECK(holds(GROUP_FILE, "\nhousehold:x:1002:\n"));
	CHECK(holds(RETIRED, "1001:robert:"));
	OWNED(RETIRED, 0600, 0);
	CHECK_ERROR(access("/users/robert", F_OK), ENOENT);
	// A removed group's number is retired as an account's is, and the
	// next account made does not get it.
	OUTPUT("",
			"Removed the group household. Its number, 1002, is never given again: files of the "
			"group keep it until chgrp gives them another.\n",
			GROUP_COMMAND, "remove", "household");
	CHECK(!holds(GROUP_FILE, "household") && holds(RETIRED, "1002:household:"));
	ACCOUNT(0, "\n", "Made carol, number 1003, home /users/carol\n", "With no password", USER,
			"add", "carol");
	CONTAINS("carol is removed: its home is archived in /users/.removed/carol-", USER, "remove",
			"--archive-home", "carol");
	OWNED("/users/.removed", 0700, 0);
	char archive[256];
	CHECK(carol_archive(archive, sizeof(archive)));
	OWNED(archive, 0600, 0);
	CONTAINS("carol/documents/", "/system/commands/tar", "-tf", archive);
	CHECK_ERROR(access("/users/carol", F_OK), ENOENT);
	// A home kept is still the removed account's, and a new account of
	// the same name is told so.
	ACCOUNT(0, "\n", "Made dave, number 1004, home /users/dave\n", "", USER, "add", "dave");
	OUTPUT("",
			"dave is removed: its home, /users/dave, is kept, its files still number 1004's, "
			"which no account gets again.\n",
			USER, "remove", "--keep-home", "dave");
	OWNED("/users/dave", 0700, 1004);
	ACCOUNT(0, "\n",
			"Made dave, number 1005, home /users/dave; its home was there already, and is user "
			"1004's: `elevate chown -R dave: /users/dave` gives it to dave\n",
			"", USER, "add", "dave");
}

// An account made with an end date and the mark to change its password
// (ADR 1115): root reads them, as the account itself does, and no other
// account.
static void marked(void) {
	ACCOUNT(0, "\n", "Made erin, number 1006, home /users/erin\n", "", USER, "add", "--expires",
			"2099-12-31", "--change-password", "erin");
	ASKS_SECONDS("lifecycle\0erin\0", "ok expires=2099-12-31 change-password=yes password-changed=");
	ASKS_SECONDS("lifecycle\0alice\0", "ok expires=- change-password=no password-changed=");
	CONTAINS("\"expires\":\"2099-12-31\",\"change_password\":true", USER, "show", "--json",
			"erin");
	char *const erin_args[] = {"accounttest", "erin", NULL};
	pid_t pid = start_as(PROGRAM, ERIN, ERIN, NULL, 0, erin_args);
	CHECK_CHILD(pid);
}

int main(int argc, char **argv) {
	if(argc == 2 && !strcmp(argv[1], "alice"))
		return alice();
	if(argc == 2 && !strcmp(argv[1], "erin"))
		return erin();
	if(argc == 2 && !strcmp(argv[1], "bob")) {
		check_start("accounttest (bob)");
		return bob();
	}
	check_start("accounttest");
	authd_answers();
	RUN(making);
	RUN(files);
	RUN(reading);
	RUN(checking);
	RUN(changing);
	RUN(grouping);
	// She notes the commands she runs, for the `commands` test, too.
	int notes = open(COMMANDS_RUN, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0644);
	CHECK(notes >= 0 && fchmod(notes, 0666) == 0);
	close(notes);
	char *const alice_args[] = {"accounttest", "alice", NULL};
	const uint32_t admins[] = {ADMINS};
	pid_t pid = start_as(PROGRAM, ALICE, ALICE, admins, 1, alice_args);
	CHECK_CHILD(pid);
	// What she set opens her account.
	ASKS("check\0alice\0queen of hearts\0", "ok\n", 0);
	RUN(lifecycle);
	RUN(marked);
	return check_end();
}
