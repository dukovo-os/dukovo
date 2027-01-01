systools(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

systools - Dukovo's administration tools, in one program

# SYNOPSIS

_tool_ [_argument_ ...]

*systools* _tool_ [_argument_ ...]

*systools --list*

# DESCRIPTION

systools is the program behind the commands an administrator expects
from Linux whose Linux versions read Linux's _/proc_, its utmp file or
its system calls, which Radix does not have: Dukovo has its own, written
in Rust for Radix, with the Linux tools' names, options and output, so
that what people type and what scripts read stay the same.

Each command is a link to _/system/commands/systools_ by its name, and
systools runs the tool its name says. *systools* _tool_ runs a tool by
name, and *systools --list* lists them.

The tools that show processes read *radix-proc*(5); *lsof*(8) lists the
capabilities each process holds; *rtrace*(1) reads a trace of a
process's system calls (*radix-trace*(2)); *dmesg*(1) reads the kernel's
log through _/devices/kmsg_ (*radix-files*(7)), and *logd*(8) keeps it
as the system's log and its audit log, which *log*(1) and
*journalctl*(1) read, *logtrim*(8) trims and *logger*(1) writes a line
to, and *logforward*(8) sends to syslog servers; *dumps*(8) saves and
reads the dump the kernel writes when it panics (*radix-debug*(7));
*notifyd*(8) passes the
notifications *notify-send*(1) sends to the console, and
*notifications*(1) lists them; *metricsd*(8) keeps the machine's history
and warns early, *metrics*(1) shows it, and it answers a Prometheus
server; *alertd*(8) keeps the alerts that services and root's scripts
raise and tells the owner of each on the screen, by email and to
webhooks, and *alerts*(8) shows them and tests where they go; *ip*(8)
and *ss*(8) read the network's
interfaces and sockets from *radix-sysfs*(5) and *radix-proc*(5), and
*ip*(8) sets the interfaces up through the network capability
(*radix-network*(2)), as *netd*(8) does by DHCP or as *network*(5) says;
*shutdown*(8), *reboot*(8), *poweroff*(8), *halt*(8) and *service*(8)
ask Spark over its control socket (*spark*(8)); *authd*(8) keeps the
accounts, which *user*(8) makes and lists, *group*(8) puts in groups, and whose passwords
*passwd*(1) changes, starts the sessions of those who sign in with
*login*(1), records them for *last*(1), *lastb*(1) and *lastlog*(8),
and runs the commands an administrator runs with *elevate*(8), or
*sudo*(8), as root; *bundled*(8) installs, seals and removes the
bundles *bundle*(1) makes, and *bundle run* runs them in their sandbox,
as does a bundle's command, a link to _/system/commands/bundle_ by its
name. *certd*(8) keeps the machine's own certificate, and *cert*(8)
lists, adds, removes and renews the certificates that Spark copies for the
services that name them (*spark*(8)). The user columns show the user each
process acts for (*radix-names*(2)).

A mistake in the command line makes a tool fail with exit status 2 (1
for those whose Linux versions use 1), after a message on standard
error that starts with the tool's name.

# TOOLS

[[ *Tool*
:- *What it does*
|  *admin*(8)
:  the web console's address, its actions and the API tokens of the person who types it
|  *alertd*(8)
:  keep the alerts and tell the owner of them
|  *alerts*(8)
:  show the alerts, test where they go, and raise them from a script
|  *balance*(8)
:  move a Btrfs filesystem's chunks, converting them to another profile
|  *at*(1), *atq*(1), *atrm*(1), *batch*(1)
:  run commands once, at a time, and list and remove the jobs
|  *audiocd*(1)
:  list, play and rip the music CD in an optical drive
|  *authd*(8)
:  keep the accounts and check passwords
|  *battery*(1)
:  how full the batteries are, what they are doing and how long they last
|  *blkid*(8)
:  what each disk and partition holds: filesystems, labels and UUIDs
|  *bmc*(8)
:  a server's baseboard management controller: sensors, event log, inventory and network
|  *bundle*(1)
:  make, check, sign and pack bundles; install, list, remove and run them
|  *bundled*(8)
:  install, seal and remove bundles
|  *brightness*(1)
:  the laptop panel's brightness, which sessiond keeps
|  *burn*(1)
:  write a CD, DVD or Blu-ray disc, of files or of music
|  *cert*(8)
:  list, add, remove and renew the machine's certificates
|  *certd*(8)
:  keep the machine's own certificate, and watch those added by hand
|  *chgrp*(1), *chmod*(1), *chown*(1)
:  change a file's group, mode or owner
|  *containers*(1)
:  look at and change containers: a person's, the machine's and a service's
|  *crontab*(1)
:  a person's crontab, and whether their jobs run while they are signed out
|  *column*(1)
:  put lines in columns, or a table
|  *devbox*(1)
:  a Linux distribution's tools in a container that shares the home folder
|  *df*(1)
:  the space of each filesystem
|  *device*(8)
:  add disks to a Btrfs filesystem and remove them
|  *discover*(1)
:  what the local networks have: their services and devices
|  *discoverd*(8)
:  the machine's name on the local networks, and what they offer
|  *dig*(1)
:  ask a name server about a name, and show its whole answer
|  *diskhealth*(8)
:  what each disk says of its health: SMART and the NVMe health log
|  *dmesg*(1)
:  the kernel's log
|  *dukofetch*(1)
:  the system at a glance, beside Duke
|  *dukovo-check*(8)
:  look at the computer's security and health, and keep what it finds
|  *dumps*(8)
:  save, list, show and delete the kernel's crash dumps
|  *ectool*(8)
:  set the embedded controller's fans, fan curves, LEDs and ARGB header
|  *efiboot*(8), *efibootmgr*(8)
:  list and change the firmware's boot entries
|  *eject*(1)
:  unmount a volume so that its disk can be pulled out
|  *elevate*(8)
:  run a command as an administrator
|  *findmnt*(8)
:  the mounts, as a tree, or the one sought
|  *firewall*(8)
:  the firewall's rules, what listens, and the addresses blocked for guessing passwords
|  *floppy*(1)
:  list floppy drives, look for a disk in one, and format its disk
|  *fstrim*(8)
:  discard what a mounted filesystem does not use
|  *free*(1)
:  memory in use and free
|  *getfacl*(1), *setfacl*(1)
:  show and change files' access lists
|  *group*(8)
:  make groups of people's accounts and set their members
|  *halt*(8), *poweroff*(8), *reboot*(8)
:  halt, power off or restart the machine
|  *hardware*(8)
:  check the memory, disks, processors, sensors, battery and network cards for faults
|  *hexdump*(1), *hd*(1)
:  a file's bytes, in hexadecimal or other formats
|  *host*(1)
:  look a name or an address up in the DNS
|  *hostnamectl*(1)
:  the machine's name and what it runs on, and set the name
|  *hwinfo*(8)
:  what the machine is, as its firmware's SMBIOS tables say
|  *ionice*(1)
:  a process's I/O class and level
|  *iostat*(1)
:  what the CPUs and the disks have done, per second
|  *ip*(8)
:  the network interfaces, their addresses and routes, and set them
|  *journalctl*(1), *log*(1)
:  the system's log
|  *keymap*(1)
:  the keyboard layout the consoles type in
|  *kill*(1)
:  send a signal
|  *kinit*(1), *klist*(1), *kvno*(1), *kdestroy*(1)
:  get, list, take for services and throw away Kerberos tickets
|  *label*(1)
:  what a volume is called, and call it something else
|  *last*(1), *lastb*(1)
:  who signed in, when and for how long, and the wrong passwords
|  *lastlog*(8)
:  each account's last sign-in
|  *linux*(1)
:  run a Linux program in a sandbox of its own
|  *logd*(8)
:  keep the system's log
|  *logforward*(8)
:  send the system's log to syslog servers over TLS, TCP or UDP
|  *logger*(1)
:  write a line to the system's log
|  *login*(1)
:  sign in at a console
|  *logturn*(8)
:  turn over the log files services write themselves
|  *logtrim*(8)
:  trim the system's log
|  *lsblk*(8)
:  the disks and their partitions, as a tree
|  *lscpu*(1)
:  what the processor is
|  *lsmem*(1)
:  the machine's RAM in memory blocks
|  *lsof*(8)
:  what each process holds open
|  *lspci*(8)
:  the PCI functions
|  *lsusb*(8)
:  the USB devices, or the tree of their buses and ports
|  *metrics*(1)
:  show the machine now and its history
|  *metricsd*(8)
:  keep the machine's history, warn early and answer Prometheus
|  *mkiso*(1)
:  make a disc image of a folder
|  *mkswap*(8)
:  make a swap area on a disk or partition
|  *netcheck*(8)
:  find the layer where the network stops working
|  *netd*(8)
:  set the network cards up, by DHCP or as their settings say
|  *netlog*(8)
:  send the log to another computer as it is written
|  *network*(8)
:  show the network cards, their addresses and the settings netd gives them
|  *nic*(8)
:  a network card's link, driver, rings, offloads and counts, as ethtool
|  *notifications*(1)
:  the notifications notifyd keeps
|  *notify-send*(1)
:  send a notification
|  *notifyd*(8)
:  pass notifications to the screen
|  *nvme*(8)
:  the NVMe namespaces, and a drive's SMART / Health Information log
|  *passwd*(1)
:  change a password
|  *pgrep*(1), *pkill*(1)
:  find or signal processes by name
|  *pidstat*(1)
:  what each process uses
|  *ping*(8)
:  ask a machine whether it answers, and how soon
|  *power*(8)
:  put the machine to sleep, keep it awake, and say how it last slept
|  *ps*(1)
:  the processes
|  *quota*(8)
:  turn a Btrfs filesystem's simple quotas on and off, show and limit them
|  *reach*(1)
:  who can reach a file: which accounts, and which of your apps
|  *remount*(8)
:  mount a volume at /volumes again, to write or only to read
|  *renice*(1)
:  a process's nice level
|  *replace*(8)
:  put a new disk in the place of one of a Btrfs filesystem's
|  *report*(1)
:  write a problem report, read all of it, and send it, save it or hand it to a phone
|  *resolvectl*(1)
:  look names up, and show what resolved asks and how
|  *resolved*(8)
:  the DNS resolver every program asks
|  *rtrace*(1)
:  trace a process's system calls
|  *script*(1)
:  record a terminal session
|  *sensors*(1)
:  the machine's temperatures and fan speeds
|  *service*(8)
:  start, stop and look at the services
|  *shutdown*(8)
:  stop the system, now or later
|  *ss*(8)
:  the TCP and UDP sockets
|  *scrub*(8)
:  read and check every block of a Btrfs filesystem
|  *sendmail*(8)
:  send a message through the mail account alerts.toml names
|  *ssh-server*(8)
:  SSH's settings, and whether sshd is on
|  *storage*(8)
:  the disks, Btrfs volumes and other filesystems with their health, and give a grown disk's room to its last partition and filesystem
|  *subvolume*(8)
:  make, snapshot and remove Btrfs subvolumes
|  *sudo*(8)
:  *elevate*(8) by sudo's name
|  *swapon*(8), *swapoff*(8)
:  turn swap areas on and off, and list them
|  *systemctl*(1)
:  *service*(8) by systemctl's verbs
|  *taskset*(1)
:  the CPUs a process may run on
|  *timerd*(8)
:  start services at their times, and run people's jobs
|  *timed*(8)
:  keep the clock right from the network
|  *timedatectl*(1)
:  the clock, the time zone, and how timed keeps the time
|  *top*(1)
:  the processes, refreshed
|  *tpm*(8)
:  the TPM, its registers and what the start measured into them
|  *traceroute*(8), *traceroute6*(8)
:  the routers on the way to a machine, one hop at a time
|  *trash*(1)
:  put files in the Trash, list what is there, and put it back
|  *tree*(1)
:  directories as a tree
|  *unlock*(8)
:  unlock a BitLocker volume with its password or recovery key
|  *uptime*(1)
:  how long the system has been up
|  *user*(8)
:  make and list accounts
|  *users*(1), *w*(1), *who*(1)
:  who is logged in, and what they are doing
|  *vmstat*(8)
:  memory, CPU and disk activity
|  *volumed*(8)
:  mount the volumes plugged in after boot by their labels
|  *watch*(1)
:  run a command again and again
|  *watchdog*(8)
:  the hardware watchdog Spark pets
|  *wg*(8)
:  WireGuard's keys, and what its interfaces have
|  *wgd*(8)
:  the WireGuard tunnels
|  *which*(1)
:  where a command is
|  *whois*(1)
:  who holds a domain, an address or an AS number
|  *wireguard*(8)
:  private access to this machine over WireGuard, and its devices
|  *xxd*(1)
:  a hex dump, and back

# SEE ALSO

*radix-proc*(5), *radix-posix*(7), *nukesh*(1), *spark*(8)
