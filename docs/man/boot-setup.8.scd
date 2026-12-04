boot-setup(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

boot-setup - put Dukovo's boot manager and its files on an EFI system partition

# SYNOPSIS

*boot-setup put* [*-d* _directory_] [*--entry* *first*|*try*|*none*] _partition_

*boot-setup slots* *--root* _top_ _partition_

*boot-setup settings* *--root* _uuid_ [*--console* _flag_] [*--cmdline* _flags_] [*--timeout* _seconds_] [*--speech* *on*|*off*] _partition_

*boot-setup status* [*--json*]

# DESCRIPTION

Dukovo's own boot manager is a UEFI program that shows the start menu and
starts a slot from the files on the EFI system partition. boot-setup puts
it there, with what it starts from, as *rgrub-setup*(8) puts GRUB. The
installer, Repair startup and the move from GRUB (*sysupdate*(8)) use it,
so that all three write the same files. _partition_ is a name in
_/devices_, such as _vda1_, or a file. The system leaves EFI system
partitions unmounted (*volumed*(8)): boot-setup writes the FAT with the
kernel's own FAT code, reads back each file it writes, and refuses a
partition in use.

*put*
	Writes the boot manager, the _boot.efi_ of _/system/boot/dukovo_ (or
	of _directory_), as _EFI/Dukovo/boot.efi_ and as _EFI/BOOT/BOOTX64.EFI_,
	the file firmware starts a disk by when it has no entry of its own,
	in place of what is there. The boot manager's voice, the
	_speech-<hash>.dat_ beside it, is written as _EFI/Dukovo/speech-<hash>.dat_
	first, and the voices of other boot managers are removed once both
	paths are written; a release without a voice writes none. With *--entry first*, it also makes the
	firmware's boot entry "Dukovo" for _EFI/Dukovo/boot.efi_ (or finds
	the one there) and puts it first in the firmware's order, deleting
	the firmware's other entries named "Dukovo", as an earlier install
	or GRUB left them; with
	*--entry try*, it sets the entry for the next start alone and leaves
	the order as it is; *none*, the default, makes no entry.

*slots*
	Writes the startup files of each slot of _top_, the top level of the
	Btrfs root (_/volumes/disk_ for the running system), that holds a
	startup image: the folder _EFI/Dukovo/a_ or _EFI/Dukovo/b_ with
	_startup.efi_, _radix_, _archive_, _memtest.efi_ where there is one,
	and _firmware.env_ and _microcode_ where the slot names a firmware
	set. The running system's own root is written under the lock a stage
	holds. The files are the slot's own, checked against the SHA-256 its
	startup image names for each, as the boot manager checks them; a
	stage also checks them against the release's signed list
	(*sysupdate*(8)). A partition with too little room is refused before
	anything is removed (UPD-110), counting the room the slot's old
	folder takes as free.

*settings*
	Writes _boot/grub/start.env_, the machine's start settings the boot
	manager reads: the root's UUID, the console flag and extra command
	line the release and the installer chose, and how many seconds the
	menu waits (_--timeout_, 1 by default). It also makes _boot/grub/once_, the file
	*reboot --into* writes its choice for the next start in, empty where
	it is not there; a choice waiting there is never written over.

	*--speech on* makes the boot menu speak from the start (*start_speech*,
	*dukovo-start*(5)); *--speech off* turns it off. Without *--speech*,
	*settings* keeps what the partition's _start.env_ says now, off where
	it has none, so that a run that changes the root or the timeout never
	turns speech off. The line it prints says "speech on" when it is.

*status*
	Says what started this system (Dukovo's boot manager or GRUB), where
	the move from GRUB is, the firmware's entries that start the boot
	manager, and, for each EFI system partition, whether
	_EFI/Dukovo/boot.efi_ and _EFI/BOOT/BOOTX64.EFI_ are the running
	release's boot manager, another version of it, or another loader,
	and the version each slot's folder holds. It also says whether the
	boot menu speaks from the start, "Speech in the boot menu: on" or
	"off", as the first EFI system partition's _start.env_ has it; the
	JSON field is *speech*, true or false. With *--json*, the same as
	one JSON object, for the web console.

# OPTIONS

*-d*, *--directory* _directory_
	Take _boot.efi_ from _directory_ instead of _/system/boot/dukovo_.

*--entry* *first*|*try*|*none*
	What *put* does to the firmware's boot entries.

*--root* _top_ or _uuid_
	For *slots*, the Btrfs root's top level; for *settings*, the UUID of
	the Btrfs root.

*--console* _flag_, *--cmdline* _flags_, *--timeout* _seconds_
	For *settings*: the kernel's console word, extra words for its
	command line, and the menu's wait.

*--speech* *on*|*off*
	For *settings*: whether the boot menu speaks from the start.

*--json*
	For *status*: JSON.

# EXIT STATUS

0
	It did what was asked, and read it back.

1
	It did not: a file could not be read or written or did not read back,
	the partition is in use or is not an EFI system partition with a
	FAT, or the command line was wrong.

# FILES

_/system/boot/dukovo/boot.efi_
	The boot manager of the running release.

_EFI/Dukovo/boot.efi_, _EFI/BOOT/BOOTX64.EFI_
	Where *put* writes it.

_EFI/Dukovo/speech-<hash>.dat_
	The boot manager's voice, beside the boot manager it was built with.

_EFI/Dukovo/a/_, _EFI/Dukovo/b/_
	A slot's startup files, where *slots* writes them.

_boot/grub/start.env_, _boot/grub/once_
	The start settings and the choice for the next start alone, in
	the 1024-byte format of GRUB's environment block.

_/system/state/boot/move_
	Where the move from GRUB is, which *status* tells.

# SEE ALSO

*sysupdate*(8), *rgrub-setup*(8), *efiboot*(8), *volumed*(8), *dukovo-boot*(7)
