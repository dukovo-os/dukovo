// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The computer that the atlas-network boot test connects to (ADR 1231),
// beside the machine with the desktop: Spark starts this as root with the
// services, the names capability, the network and the firewall. It names
// the computer nas and makes the account of dana. `share set` shares a
// folder of theirs with Windows computers and over NFS, and sshd(8) lets
// them in by their password. It says the computer's host key, which the
// other machine must have written down once it connected. Then it waits
// for what alice writes from there, a file in each of the three ways, and
// checks that each came whole and is dana's.

#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>

#include "authd.h"
#include "check.h"

// The folder that is shared. It is not in /tmp, of which each person has
// their own. Its files are small: without a disk /users is in the root,
// which holds at most a megabyte.
#define MEDIA "/users/media"
#define HOST_KEY "/system/state/sshd/ssh_host_ed25519_key.pub"
// How long this machine's own services may take, and alice, in seconds.
#define SERVICES_SECONDS 60
#define ALICE_SECONDS 1200

// Whether the shell's `command` ends with 0.
static int is_true(const char *command) {
	int status = system(command);
	return WIFEXITED(status) && WEXITSTATUS(status) == 0;
}

// Runs the shell's `command`, which the log shows, and checks that it ends
// with 0.
static void run(const char *command) {
	printf("nastest: $ %s\n", command);
	if(!is_true(command))
		check_failed(__FILE__, __LINE__, command, 0);
}

// Checks that `command` ends with 0 within `seconds`.
static void within(int seconds, const char *command) {
	long long deadline = check_now_ns() + seconds * 1000000000LL;
	while(!is_true(command)) {
		if(check_now_ns() > deadline) {
			check_failed(__FILE__, __LINE__, command, 0);
			return;
		}
		check_sleep_ms(500);
	}
}

// dana's account. NFS goes by numbers, so theirs is that of alice on the
// other machine, the first of a person.
static void account(void) {
	run("echo painted roses | user add dana");
	run("test $(id -u dana) = 1000");
	run("echo beyond the mirror | share password dana");
	run("mkdir -m 755 " MEDIA "; echo kept on the nas >" MEDIA "/hello.txt; "
			"chown -R 1000:1000 " MEDIA);
}

// The three ways in. `share set` opens the firewall to the networks that
// the computer is on, so it has to be on one.
static void open_up(void) {
	within(SERVICES_SECONDS, "ip -4 address show dev net0 | grep -q 'inet 10.0.2.'");
	run("share set --nfs here media " MEDIA);
	run("echo PasswordAuthentication yes >/system/settings/ssh/sshd_config");
	run("service sshd enable");
	within(SERVICES_SECONDS, "test -s " HOST_KEY);
	run("echo \"nastest: its key $(cut -d ' ' -f 2 " HOST_KEY ")\"");
}

// What alice wrote, in whichever way, is dana's.
static void written(void) {
	within(ALICE_SECONDS, "test -f " MEDIA "/done.txt");
	run("cd " MEDIA "; for way in smb nfs ssh; do "
			"test \"$(cat by-$way.txt)\" = \"written by $way\" && "
			"test $(stat -c %u by-$way.txt) = 1000 || exit 1; done");
}

int main(void) {
	check_start("nastest");
	authd_answers();
	// discoverd says the name that it started with.
	run("hostname nas && service discoverd restart");
	RUN(account);
	RUN(open_up);
	// Alice does not wait for a computer that shares nothing.
	if(check_failures > 0)
		return check_end();
	printf("nastest: ready for alice\n");
	RUN(written);
	return check_end();
}
