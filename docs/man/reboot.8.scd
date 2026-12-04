reboot(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

reboot, poweroff, halt - restart, power off or halt the machine

# SYNOPSIS

*reboot* [*-f*] [*--into* _where_] [*--poweroff* | *--halt*]

*poweroff* [*-f*] [*--reboot* | *--halt*]

*halt* [*-f*] [*-p*] [*--reboot* | *--poweroff*]

# DESCRIPTION

Each asks Spark, over its control socket _/system/live/spark/control_
(*spark*(8)), to stop the system now: Spark stops the services, the most
recently started group first, giving each group 5 seconds to end after
SIGTERM before it stops them, and then restarts the machine, powers it
off, or halts it. The Radix kernel writes back every filesystem's
changes first (*radix-power*(2)).

*halt* stops the processors and leaves the machine on, with the
message *the system is halted; it is safe to turn the machine off* on
the screen and in the log. A machine the kernel cannot power off, one
without ACPI, stays running when asked to: *poweroff* says so.

The options are systemd's; sysvinit's *-w*, *-d*, *-n*, *--wtmp-only*,
*--no-wtmp*, *--no-sync* and *--no-wall* are taken and change nothing,
since there is no wtmp file and the kernel always writes the disks back.

# OPTIONS

*-f*, *--force*
	Stop at once, without stopping the services. The filesystems are
	still written back.

*--into* _where_
	With a restart: start once in _where_, and start as usual after
	that. _where_ is one of:

	*firmware*
		The firmware's settings, which the firmware itself offers
		(bit 0 of its *OsIndications* variable). Refused if it does not
		offer them, as a BIOS or some virtual machines do.

	*previous*
		The version before the one that runs, as the boot menu's
		previous version entry starts it. Refused if no previous version is
		kept.

	*rescue*
		Rescue (*dukovo-rescue*(8)).

	*windows*
		Windows Boot Manager, without changing the entry the boot menu
		starts by default.

	Only root may ask for it. *previous*, *rescue* and *windows* are
	choices of Dukovo's boot manager, written for the next start only, so
	they are refused, with nothing written, on a computer that GRUB starts:
	a BIOS, or a UEFI one before the boot manager has taken over
	(*boot-setup status* says which starts it). A choice that is not there
	when the boot manager looks, as *windows* with no Windows on the
	computer, shows the menu with a line that says so. If Spark refuses
	the restart, the choice is taken back.

*--reboot*, *--poweroff*, *--halt*
	Restart, power off or halt, whatever the command's name.

*-p*
	With *halt*: power off instead.

*--help*
	Show the options.

# EXIT STATUS

0 when Spark took the request, 1 when it refused it or could not be
reached, or when *--into* is refused, 2 for an option it does not know.

# KEYS

On the virtual consoles (*consoled*(8)), Ctrl+Alt+Delete shows a menu
whose *R* runs *reboot* and whose *P* runs *poweroff*.

# FILES

_/system/live/spark/control_
	Spark's control socket.

_boot/grub/once_
	On each EFI system partition: the choice of *--into* for the next
	start, which the boot manager reads and writes back empty before it
	acts on it.

# SEE ALSO

*shutdown*(8), *boot-setup*(8), *spark*(8), *consoled*(8), *radix-power*(2), *systools*(1)
