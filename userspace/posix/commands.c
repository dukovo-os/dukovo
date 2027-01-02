// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Every program in /system/commands was run by the tests before this one, the
// utilities' and the administration tools': each of them notes the
// programs it runs in /tmp/posix-commands (programs.h), and this reads
// what they noted. A few run in other boot tests instead, each for the
// reason given. So the scripted suite of Phase 9's exit runs every
// command, and a new command comes with its tests.

#include <dirent.h>
#include <fcntl.h>

#include "check.h"

// The programs that other boot tests run, and why not this one.
static const char *const ELSEWHERE[][2] = {
		{"spark", "the first program, which every boot test starts"},
		{"consoled", "the consoles boot test's service: another would take the screen and keyboard"},
		{"keymap", "the consoles boot test's: the layout it sets is the one consoled types in"},
		{"inputd", "the inputd boot test's service: it hands the input devices to a program that has the screens, which that test's display-test is"},
		{"windowd", "the desktop-window boot test's: the window server, which borrows the screens consoled has and the devices inputd hands out"},
		{"desktop", "the desktop-window boot test's: windowd by the name a person starts a desktop with"},
		{"sessiond", "the session-sign-in boot test's service: it draws the sign-in on the screen consoled lends it and takes the input devices inputd hands out"},
		{"session", "the session-sign-in boot test's: it asks sessiond for the state of a screen session, locks it, and lists them"},
		{"battery", "the laptop lab tests': it says the battery's charge, which a machine with no battery has none of"},
		{"power", "the power-sleep boot test's: it puts the machine to sleep, which stops every program until something wakes it"},
		{"brightness", "the laptop lab tests': it asks sessiond for the panel's brightness, which a machine with no backlight has none of"},
		{"desktop-reader", "the desktop-reader boot test's: the desktop's screen reader, which the window server starts with its connection"},
		{"text-editor", "the text-editor boot test's: the Text editor, which needs a window server to show its window"},
		{"help", "the help boot test's: the window with the answers, the handbook and the man pages, which needs a window server"},
		{"monitor", "the system-monitor boot test's: System monitor, which needs a window server to show its window"},
		{"terminal", "the desktop-terminal boot test's: the desktop's terminal, which needs a window server to show its window"},
		{"screen-check", "the hardware-screens boot test's: the pictures of hardware check screens, which the check shows in a desktop and a person answers"},
		{"volumed", "the volumes boot test's service: it mounts a stick plugged in after boot"},
		{"eject", "the volumes boot test's: it unmounts the stick volumed mounted"},
		{"remount", "the volumes boot test's: it mounts the stick volumed mounted again"},
		{"label", "the atlas-drives boot test's: it calls a stick something else, which volumed mounted"},
		{"unlock", "the bitlocker boot test's: it unlocks a stick BitLocker encrypted, at the console"},
		{"logd", "the logging boot test's service: it keeps the log the services write"},
		{"log", "the logging boot test's: it reads the log through logd"},
		{"journalctl", "the logging and admin-commands boot tests': it reads the log through logd"},
		{"systemctl", "the admin-commands boot test's: it asks Spark about the services, as service does"},
		{"hostnamectl", "the admin-commands boot test's: it shows the machine's name and sets it"},
		{"sendmail", "the admin-commands boot test's: it sends a message through a submission server on lo"},
		{"logtrim", "the logging boot test's: it asks logd to trim the log"},
		{"timerd", "the timers boot test's service: it starts services by their timers and runs crontab and at jobs"},
		{"crontab", "the crontab boot test's: it installs, lists and refuses a person's crontab through timerd"},
		{"at", "the crontab boot test's: it queues a job for a time"},
		{"atq", "the crontab boot test's: it lists the queued jobs"},
		{"atrm", "the crontab boot test's: it removes a queued job"},
		{"batch", "at's name for a job that waits for a low load, which is deferred (docs/deferred.md)"},
		{"logturn", "the log-turnover and nginx boot tests': it turns over a service's log files"},
		{"notifyd", "the logging and consoles boot tests' service: consoled shows its notifications"},
		{"notify-send", "the logging and consoles boot tests': it sends notifyd a notification"},
		{"notifications", "the logging and consoles boot tests': it lists notifyd's notifications"},
		{"authd", "the accounts boot test's service: it keeps the accounts and checks passwords"},
		{"user", "the accounts boot test's: it makes and lists accounts through authd"},
		{"passwd", "the accounts boot test's: it changes passwords through authd"},
		{"group", "the accounts boot test's: it makes groups and sets their members through authd"},
		{"login", "the signin boot test's: consoled runs it on each console to sign people in"},
		{"elevate", "the elevate boot test's: it runs commands as an administrator through authd"},
		{"sudo", "the elevate boot test's: it runs elevate as sudo"},
		{"logger", "the signin boot test's: a user writes a line to the log with it"},
		{"last", "the signin and elevate boot tests': it reads authd's sign-in records"},
		{"lastb", "the signin boot test's: it reads the wrong passwords authd recorded"},
		{"lastlog", "the signin and elevate boot tests': it reads each account's last sign-in"},
		{"linux", "the linux-view boot test's: it runs a Linux program in its sandbox"},
		{"linuxd", "the linux-view boot test's: linux starts it beside each Linux program"},
		{"hull", "the containers-runtime boot test's: it runs OCI containers from images that test unpacks into a person's Btrfs home"},
		{"hull-monitor", "the containers-monitor boot test's: it watches a container hull starts, as Podman starts conmon"},
		{"hull-network", "the containers-podman boot test's: Podman runs it as netavark, to make a network and to put a container on it"},
		{"hull-dns", "the containers-podman boot test's: hull-network starts it, as netavark starts aardvark-dns, to answer the containers' names"},
		{"containers", "the containers-cli boot test's: it runs a person's and root's containers from images that test loads into their Btrfs storage"},
		{"devbox", "the containers-devbox boot test's: it makes a container for work in a person's Btrfs home and opens a shell in it"},
		{"setfacl", "the signin boot test's: alice shares a folder with bob"},
		{"getfacl", "the signin boot test's: it shows the list a file took of its folder"},
		{"netd", "the dhcp boot test's service: it sets a card up by DHCP, which only QEMU's network answers"},
		{"network", "the web console's networking lab test's: it shows the network cards, which the console asks for as a person, and changes their settings as an administrator"},
		{"storage", "the admin-storage boot test's: it shows the disks and volumes, and grows a disk, which need the extra disks that test attaches"},
		{"ssh-server", "the admin-security boot test's: it shows SSH's settings and changes them as an administrator, which needs sshd's service and its file"},
		{"bundled", "the bundles and bundle-run boot tests' service: it installs, seals and removes bundles"},
		{"reach", "the ls-grants boot test's: it names the apps a person allowed, which needs bundled and a bundle installed"},
		{"ssh", "the ssh boot test's: it signs in to the host's sshd, which only QEMU's network reaches"},
		{"scp", "the ssh boot test's: it copies files to and from the host's sshd"},
		{"sftp", "the ssh boot test's: it fetches a file from the host's sshd"},
		{"ssh-keyscan", "the ssh boot test's: it reads the host's sshd's key"},
		{"ssh-keygen", "the ssh boot test's: it makes the key the host's sshd lets in"},
		{"ssh-agent", "the ssh boot test's: it keeps that key"},
		{"ssh-add", "the ssh boot test's: it gives ssh-agent that key"},
		{"smb", "the smb boot test's: it mounts and lists shares of the host's smbd, which only QEMU's network reaches"},
		{"nfs", "the nfs boot test's: it mounts and lists folders the host's Linux NFS server exports, which only QEMU's network reaches"},
		{"resolved", "the network-services boot test's service: it asks that test's DNS servers on lo"},
		{"resolvectl", "the network-services boot test's: it shows resolved's servers and looks names up through it"},
		{"timed", "the network-services boot test's service: it sets the clock from that test's NTS server"},
		{"timedatectl", "the network-services boot test's: it shows the clock and sets the time zone"},
		{"tpm", "the tpm boot test's: it reads the registers of the TPM only that test's machine has"},
		{"unlock-root", "the encrypted-root boot test's: it opens the system's disk before the root is mounted"},
		{"key-server", "the key-server boot test's: it serves keys to a second machine"},
		{"keysd", "the security-keys boot test's service: it speaks to the security key and smart card only that test has"},
		{"security-key", "the security-keys boot test's: it sets that key's PIN and unlocks its card"},
		{"netlog", "the network-services boot test's service: it sends the log to that test's listener"},
		{"serial", "the serial-firmware and install-serial boot tests': it lists the serial ports and changes the console's settings on an installed system's boot menu"},
		{"logforward", "the log-forward boot test's service: it sends the log to that test's syslog servers"},
		{"metricsd", "the monitoring boot test's service: it keeps the history that test's metrics commands read"},
		{"metrics", "the monitoring boot test's: it lists the series metricsd keeps and shows their points"},
		{"curl", "the network-services boot test's: it fetches a page from that test's HTTPS server"},
		{"e1000d", "the userspace-e1000 boot test's service: it drives the cards only e1000=program leaves it"},
		{"discoverd", "the network-discovery boot test's service: it answers for the machine's name to the other machine on a cable"},
		{"discover", "the network-discovery boot test's: it lists what the other machine on the cable offers"},
		{"wgd", "the network-wireguard boot test's service: it carries WireGuard to the other machine on a cable"},
		{"wg", "the network-wireguard boot test's: it shows and changes wgd's interfaces, and makes keys"},
		{"wireguard", "the admin-security boot test's: it sets private access up and shows and removes its devices, which needs wgd's service and its file"},
		{"firewall", "the network-pair boot test's: it needs the firewall capability and another machine to reach this one"},
		{"rdisk", "the rdisk boot test's: it partitions a blank disk, which no other test has"},
		{"cloud-setup", "the cloud boot tests' service: it sets a cloud machine up from its config disk or metadata"},
		{"guest-agent", "the guest-agent boot test's service: it answers QEMU's guest agent on a virtio port"},
		{"floppy", "the floppy-format boot test's: it formats disks in floppy drives, which no other test has"},
		{"audiocd", "the audio-cd boot test's: it reads a music CD, which only that test's emulated drive holds"},
		{"mkfs", "the rdisk boot test's: it makes filesystems on the partitions rdisk made"},
		{"mkfs-fat", "the rdisk boot test's: it makes a FAT filesystem on a partition rdisk made"},
		{"mkfs.fat", "the rdisk boot test's: it runs mkfs-fat by dosfstools' name"},
		{"mkfs.vfat", "the rdisk boot test's: it runs mkfs-fat by dosfstools' other name"},
		{"mkfs-exfat", "the rdisk boot test's: it makes an exFAT filesystem on a partition rdisk made"},
		{"mkfs.exfat", "the rdisk boot test's: it runs mkfs-exfat by exfatprogs' name"},
		{"fsck-fat", "the rdisk boot test's: it checks the FAT filesystem mkfs-fat made"},
		{"fsck.fat", "the rdisk boot test's: it runs fsck-fat by dosfstools' name"},
		{"fsck.vfat", "the rdisk boot test's: it runs fsck-fat by dosfstools' other name"},
		{"mkfs-btrfs", "the btrfs-tools boot test's: it makes a Btrfs on a blank disk"},
		{"mkfs.btrfs", "the btrfs-tools boot test's: it runs mkfs-btrfs by btrfs-progs' name"},
		{"fsck-btrfs", "the btrfs-tools boot test's: it checks the Btrfs mkfs-btrfs made"},
		{"btrfsck", "the btrfs-tools boot test's: it runs fsck-btrfs by btrfs-progs' old name"},
		{"resize-ntfs", "the ntfs-resize boot test's: it shrinks an NTFS disk the host made, which no other test has"},
		{"ntfsresize", "the ntfs-resize boot test's: it runs resize-ntfs by ntfs-3g's name"},
		{"burn", "the disc-burn boot test's: it writes discs in a burner, which only that test's emulated drive is"},
		{"mkiso", "the disc-burn boot test's: it makes the image of a folder that test burns onto a DVD+RW"},
		{"efiboot", "the efi-boot-entries boot test's: it writes the firmware's boot entries, which only a UEFI machine with an EFI memory map has"},
		{"efibootmgr", "the efi-boot-entries boot test's: it runs efiboot by efibootmgr's name"},
		{"smbd", "the smbd boot test's service: the host's smbclient reaches it only through QEMU's network"},
		{"share", "the smbd and nfsd boot tests': they share folders, set sharing passwords and turn smbd and nfsd on and off"},
		{"feature", "the feature boot test's: it turns File sharing's smbd and nfsd on and off, and Spark runs them"},
		{"serial-console", "the install-serial boot test's service: it runs the installer, a shell and the sign-in on ttyS0"},
		{"nfsd", "the nfsd boot test's service: the host's NFS client reaches it only through QEMU's network"},
		{"sshd", "the sshd boot test's service: the host's OpenSSH client reaches it only through QEMU's network"},
		{"rgrub-setup", "the rgrub-setup boot test's: it puts GRUB on a blank disk, which then boots"},
		{"system-release", "the live-uefi and live-bios boot tests': it checks the signed release that only the install stick carries"},
		{"dukovo-install", "the install-uefi and install-bios boot tests': it installs Dukovo onto a blank disk from the install stick"},
		{"sysupdate", "the update boot tests': it stages, proves and rolls back updates of a system installed on a disk, which this test's is not"},
		{"secureboot", "the secure-boot boot tests': it enrolls keys in the firmware of a machine in setup mode and says what the firmware checks, which this test's has no Secure Boot to do"},
		{"boot-setup", "the boot-manager-move boot tests': it puts the boot manager on the EFI system partitions of a system installed on a disk, which this test's is not"},
		{"changes", "the firmware-fallback boot test's: it shows what changed between the starts of a system installed on a disk, which this test's is not"},
		{"update", "the update-online boot test's: it checks and applies the system's, the firmware's and the apps' updates of a system installed on a disk, which this test's is not"},
		{"updated", "the update-online boot test's service, run there with --once: it checks the update server, which this test has none of"},
		{"snap", "the snapshots boot test's: it keeps snapshots of a Btrfs root's subvolumes, which this test's system in memory has none of"},
		{"backup", "the backup boot test's: it backs a Btrfs root's snapshots up to a disk or a server, which this test's system in memory has none of"},
		{"dukovo-check", "the dukovo-check boot test's: it needs an administrator, and it checks the whole system, which this test's is not"},
		{"help-session", "the help-session boot test's: it shares a person's screen with a helper who signs in over SSH from the other machine, which this test has none of"},
		{"dukovo-rescue", "the rescue boot test's: it runs only in Rescue, started by an installed system's boot menu, and repairs the root it names"},
		{"nc", "the network-tools boot test's: it connects to and listens for the other machine on a cable"},
		{"iperf3", "the network-tools boot test's: it measures the cable to the other machine, which runs iperf3 -s"},
		{"dig", "the network-tools boot test's: it asks that test's name server, on the other machine"},
		{"host", "the network-tools boot test's: it looks names up on that test's name server"},
		{"whois", "the network-tools boot test's: it asks that test's WHOIS servers, on the other machine"},
		{"openssl", "the network-tools boot test's: it makes keys and a certificate, and its s_client reaches s_server across the cable"},
		{"netcheck", "the netcheck boot test's: it checks the layers of the network that test's machine has, with a fault planted in each"},
		{"nic", "the network-tools boot test's: it shows an e1000e card's negotiated link and a virtio card's"},
		{"traceroute", "the network-trace boot test's: it finds the routers that test plays on a tunnel"},
		{"traceroute6", "the network-trace boot test's: it finds those routers by IPv6"},
		{"mtr", "the network-trace boot test's: it measures each of those routers, with mtr-packet"},
		{"mtr-packet", "the network-trace boot test's: mtr runs it to send its probes"},
		{"ipmitool", "the ipmi boot test's: it asks the BMC QEMU simulates, which only a machine with an IPMI interface has"},
		{"bmc", "the ipmi boot test's: it shows the BMC QEMU simulates, which only a machine with an IPMI interface has"},
		{"tcpdump", "the network-capture boot test's: it captures lo, a tunnel, a card and every interface"},
		{"keyring", "the keyring boot test's: it keeps secrets in the keyring authd opens at a sign-in with a password"},
		{"git-credential-keyring", "the git-keyring boot test's: git runs it to keep its https tokens in the keyring"},
		{"ssh-askpass-keyring", "the ssh-keyring boot test's: ssh-add runs it for a key's passphrase, which it keeps in the keyring"},
		{"ssh-agent-keyring", "the ssh-agent boot test's: authd starts it at a program's first connection to SSH_AUTH_SOCK"},
		{"kinit", "the kerberos boot test's: it reaches the host's KDC, which only QEMU's network reaches"},
		{"klist", "the kerberos boot test's: it lists the tickets kinit keeps in the keyring"},
		{"kvno", "the kerberos boot test's: it asks the host's KDC for a service ticket"},
		{"kdestroy", "the kerberos boot test's: it removes the tickets kinit keeps in the keyring"},
		{"audio", "the audio-virtio boot test's: it plays through the virtio sound card only that test has"},
		{"audiod", "the audio-virtio boot test's service: it gives that test's sound card its volume and reads the volume keys"},
		{"readerd", "the screen-reader boot test's service: it speaks on the sound card only that test has"},
		{"reader", "the screen-reader boot test's: it asks readerd to speak, and how it is set"},
		{"espeak-ng", "the screen-reader boot test's: readerd runs it for each thing it says"},
		{"brailled", "the braille boot test's service: it finds the braille display only that test plugs in"},
		{"braille", "the braille boot test's: it shows whether brailled found that display"},
		{"brltty", "the braille boot test's: brailled runs it for that display"},
		{"cert", "the certificates boot test's: it lists, adds and checks the certificates certd keeps"},
		{"certd", "the certificates boot test's service: it makes the machine's own certificate and tells Spark"},
		{"dumps", "the crash-dump boot test's service and command: it saves, lists and shows the dump a panic left, which needs a restart that keeps RAM"},
		{"alertd", "the monitoring boot test's service: it keeps the alerts and sends them to that test's mail and webhook receivers"},
		{"alerts", "the monitoring boot test's: it lists, raises, clears and tests alerts through alertd"},
		{"hardware", "the hardware-check boot test's: it needs an administrator, and a check takes minutes"},
		{"reportd", "the problem-report boot test's service: it keeps the crashes that test makes and sends their reports to that test's staging server"},
		{"report", "the problem-report boot test's: it drafts, shows and sends reports through reportd"},
		{"troubleshoot", "the troubleshoot boot test's: it names the likely cause of a start that failed, from the records and log of a system installed on a disk, which this test's is not"},
		{"startup", "the startup boot test's: it says why a start of a system installed on a disk took as long as it did, from the times the health check keeps there, which this test's has none of"},
		{"admin", "the admin-actions boot test's: it lists and shows actions and makes API tokens through authd"},
		{"admind", "the admin boot test's service: it serves the web console over HTTPS and signs people in through authd"},
		{"actions", "the dukui-actions boot test's: it joins AI clients to the apps of a desktop session and shows what they did"},
		{"atlas", "the atlas-files boot test's: the file manager, which needs a desktop to open its windows on"},
		{"open", "the open-files boot test's: it hands a person's files to their apps, through bundled and docd"},
		{"docd", "the atlas-files boot test's: a person's file service, which authd starts when a program of theirs first asks it, and which nobody starts by hand"},
		{"trash", "the atlas-files boot test's: it asks docd, whose one Trash and one undo it shares with Atlas"},
		{"file-job", "the atlas-files boot test's: one piece of work on files, which docd starts and tells what to do"},
		{"file-worker", "the atlas-find boot test's: it reads the inside of one file, which docd, findd and file-job hand it through a socket"},
		{"web-picture", "the pictures boot test's: it fetches one picture from the web for an app, which needs a server outside the machine"},
		{"coded", "the code-service boot test's service: it gives each app that asks a process that reads the code the app shows"},
		{"code-parser", "the code-service boot test's: it reads the code of one app for its colors, and coded starts it with a socket"},
		{"findd", "the atlas-find boot test's: it keeps the index of a person's files, which docd starts and nobody starts by hand"},
		{"search", "the atlas-find boot test's: it asks findd for a person's files, which root has no home and no findd for"},
		{"phone-files", "the atlas-phone boot test's: a person's phones and cameras as folders, which authd starts as one is plugged in, or as a program of theirs looks for it"},
		{"remote-files", "the atlas-network boot test's: the folders of other computers in a person's /network, which authd starts as a program of theirs looks into it"},
		{"desktopd", "the desktop-start boot test's: the desktop itself, which the window server of a graphical session starts and no one else"},
		{"actionsd", "the dukui-actions boot test's service: it answers AI clients, one for each desktop session"},
		{"tune", "the tune boot test's service and command: it sets the kernel's settings through a capability only that service holds"},
		{"database", "the admin-websites boot test's: it adds websites to nginx and databases to PostgreSQL, which this test's system in memory has neither of"},
		{"website", "the admin-websites boot test's: it adds websites to nginx and databases to PostgreSQL, which this test's system in memory has neither of"},
};

enum { ELSEWHERE_COUNT = sizeof(ELSEWHERE) / sizeof(ELSEWHERE[0]) };

// What the tests noted, a name a line.
static char noted[65536];

// Whether `name` is a line of `noted`.
static int was_run(const char *name) {
	size_t len = strlen(name);
	for(const char *line = noted; *line;) {
		const char *end = strchr(line, '\n');
		size_t line_len = end ? (size_t)(end - line) : strlen(line);
		if(line_len == len && !strncmp(line, name, len))
			return 1;
		if(!end)
			break;
		line = end + 1;
	}
	return 0;
}

// The reason `name` runs in another boot test, or NULL.
static const char *elsewhere(const char *name) {
	for(size_t i = 0; i < ELSEWHERE_COUNT; i++)
		if(!strcmp(ELSEWHERE[i][0], name))
			return ELSEWHERE[i][1];
	return NULL;
}

static void every_program(void) {
	int fd = open(COMMANDS_RUN, O_RDONLY | O_CLOEXEC);
	CHECK(fd >= 0);
	if(fd < 0) {
		printf("commands: nothing was noted: run utilities and admin first\n");
		return;
	}
	size_t len = 0;
	ssize_t got;
	while(len < sizeof(noted) - 1 && (got = read(fd, noted + len, sizeof(noted) - 1 - len)) > 0)
		len += got;
	noted[len] = 0;
	close(fd);
	CHECK(len < sizeof(noted) - 1);

	DIR *bin = opendir("/system/commands");
	CHECK(bin != NULL);
	if(!bin)
		return;
	int programs = 0, missed = 0;
	struct dirent *entry;
	while((entry = readdir(bin))) {
		const char *name = entry->d_name;
		if(name[0] == '.')
			continue;
		programs++;
		if(was_run(name) || elsewhere(name))
			continue;
		printf("commands: no test ran %s\n", name);
		missed++;
	}
	closedir(bin);
	CHECK(programs > 200);
	CHECK(missed == 0);
	// Each exception is a program there.
	for(size_t i = 0; i < ELSEWHERE_COUNT; i++) {
		char path[64];
		snprintf(path, sizeof(path), "/system/commands/%s", ELSEWHERE[i][0]);
		CHECK(access(path, X_OK) == 0);
	}
	printf("commands: %d programs in /system/commands, %d of them run in other boot tests\n",
			programs, (int)ELSEWHERE_COUNT);
}

int main(void) {
	check_start("commands");
	RUN(every_program);
	return check_end();
}
