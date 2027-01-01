# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Every message dukovo-install's screens show, in English (United
# States), in Fluent's syntax (projectfluent.org). A translation is a copy
# of this file named for its language, with each message's text
# translated and its ids and { $variables } left as they are (ADR 0310).

## Around every page

starting = Starting the installer
starting-release = Checking the signed system release…
starting-machine = Looking at this computer's disks and network cards…
starting-setup = Looking for setup files…
cannot-start = The installer cannot start
cannot-start-leave = Enter leaves the installer for a shell
title = Install Dukovo { $version }
title-serial = Install Dukovo { $version } (serial console)
step-of = Step { $step } of { $steps } · { $name }
more = … more
hints = Tab move · Space select · Enter next · Esc back · F1 help · Alt+F2 shell
hints-installing = L shows the log · the shell on Alt+F2 keeps working
hints-recovery = Type the last six digits · Enter next · F1 help · Alt+F2 shell
hints-done = Enter restarts · L shows the log
hints-failed = L shows the log · the shell on Alt+F2 can look further

page-welcome = Welcome
page-setup-file = Install from a setup file
page-network = Network and name
page-disk = Disk
page-encryption = Encryption
page-software = Software
page-you = You
page-review = Review
page-rdisk = Partitions (rdisk)
page-installing = Installing Dukovo
page-recovery = Recovery key
page-done = Dukovo is installed
page-failed = The install did not finish
# The bar of steps at the top names each step in a word, so that the six
# fit an 80-column serial console with their ticks.
bar-welcome = Welcome
bar-network = Network
bar-disk = Disk
bar-software = Software
bar-you = You
bar-review = Review

button-live = Live console
button-back = Back
button-next = Next
button-load = Load
button-install = Install
button-help = Help
button-restart = Restart
button-log = Show log
button-save-setup = Save setup file to the stick

## What the screens tell the screen reader (ADR 0422)

speak-step = { $name }, step { $step } of { $steps }
speak-button = button
speak-choice = choice
speak-of = { $place } of { $count }
speak-chosen = selected
speak-not-chosen = not selected
speak-check-box = check box
speak-checked = checked
speak-not-checked = not checked
speak-edit = edit
speak-password = password
speak-list = list
speak-blank = blank
speak-hidden = { $count ->
    [one] 1 character
   *[other] { $count } characters
}
speak-star = star
speak-deleted = deleted
speak-space = space
speak-partition = Partition { $number }
speak-mounted = mounted at { $mount }

## Welcome

welcome-intro = This installs Dukovo { $version } on this computer. Nothing on any disk changes until you choose Install on the last step.
welcome-language = Language
language-english = English (United States)
welcome-language-note = more languages come in a later release
welcome-keyboard = Keyboard layout
welcome-try = Try your keyboard
welcome-try-hint = type here to check the layout
welcome-how = How do you want to install?
welcome-steps = Step by step
welcome-steps-note = answer six short screens
welcome-file = From a setup file
welcome-file-note = { $medium ->
    [disc] install.json on the web
   *[stick] install.json on this stick's EFI partition or the web
}
welcome-access = Accessibility, here and on the installed system
welcome-reader = Screen reader
welcome-reader-note = speaks every screen; Caps Lock or Insert with other keys reads more
welcome-text-size = Text size
welcome-text-size-note = Ctrl+Alt+Plus and Minus change it anywhere
welcome-sticky = Sticky keys
welcome-sticky-note = Shift, Ctrl and Alt hold for the next key; Shift five times turns them on or off
welcome-slow = Slow keys
welcome-slow-note = a key counts once held for 300 ms
text-size-normal = Normal
text-size-larger = Larger
text-size-largest = Largest

## Setup file

setup-intro = A setup file (install.json) answers every question, so the install runs by itself once you confirm it. { $medium ->
    [disc] A disc holds none: it is downloaded from the web.
   *[stick] It is looked for at the top of this stick's EFI partition, which any computer can write.
}
setup-none = { $medium ->
    [disc] The install disc holds no setup file.
   *[stick] No setup file was found on this stick.
}
setup-ready = found, and every answer checks
setup-on-stick = { $file } on this USB stick
setup-no-esp = This stick has no EFI partition for a setup file.
setup-saved = Saved as install.json on the stick, with the passwords' hashes.
setup-saved-no-hashes = Saved as install.json on the stick, without the passwords' hashes: add them (dukovo-install --hash-password) before it installs.
setup-saved-no-passphrase = Saved as install.json on the stick, without the disk's passphrase: add it (encryption.passphrase), and the passwords' hashes if missing, before it installs.
setup-web = Download it from a web address
setup-web-note = HTTPS only
setup-web-address-label = Address
setup-web-address-hint = https://
setup-web-sha-label = SHA-256 (optional)
setup-web-sha-hint = 64 digits, as sha256sum prints them
setup-web-explain = With a SHA-256, the file is checked before it is used, and refused if it differs.
setup-web-downloading = Downloading the setup file…
setup-web-not-https = Only https:// addresses are used, so the file can't be changed on the way.
setup-web-address = That is not a web address: https://, the server's name, then the file's path.
setup-web-sha = A SHA-256 is 64 hexadecimal digits, 0 to 9 and a to f, as sha256sum prints it.
setup-web-mismatch = The SHA-256 does not match the downloaded file. It was not used.
setup-web-too-large = The file is larger than 1 MiB, far more than a setup file, so it was not used.
setup-web-failed = The setup file could not be downloaded: { $why }
setup-web-not-answers = The downloaded file is not a setup file: { $why }
setup-web-checked = Downloaded from { $address }, and its SHA-256 matches.
setup-web-unchecked = Downloaded from { $address }, not checked: no SHA-256 was given.

## Network

network-cards = Network cards found:
network-no-cards = No network card was found. An install needs none.
network-cable = cable in
network-cable-speed = cable in, { $speed } Mb/s
network-no-cable = no cable
network-dhcp = Automatic (DHCP)
network-dhcp-note = asks the network for an address
network-dhcp-got = got { $address }
network-fixed = Fixed address
network-fixed-note = type it in below
network-address = Address/prefix
network-gateway = Gateway
network-dns = DNS servers
network-hostname = Computer name
network-zone = Time zone
network-zone-note = Left and Right, or type the start of its name
network-offline = An offline install needs no network: the installed system uses it for updates and features.

## Disk

disk-which = Which disk should Dukovo go on?
disk-stick = the install stick, can't be chosen
disk-too-small = too small: the install needs { $size }
disk-none = { $medium ->
    [disc] No disk can take Dukovo: each is too small.
   *[stick] No disk can take Dukovo: each is the stick or too small.
}
disk-empty = no partitions
disk-windows = { $count ->
    [one] Windows, 1 partition
   *[other] Windows, { $count } partitions
}
disk-dukovo = { $count ->
    [one] Dukovo, 1 partition
   *[other] Dukovo, { $count } partitions
}
disk-linux = { $count ->
    [one] Linux, 1 partition
   *[other] Linux, { $count } partitions
}
disk-partitions = { $count ->
    [one] 1 partition
   *[other] { $count } partitions
}
disk-how = How should it be set up?
disk-guided = Erase the disk and use the guided layout
disk-guided-note = recommended
disk-beside = Install next to Windows
disk-beside-note = shrinks Windows; a menu picks at startup
disk-beside-none = no Windows on { $disk }
disk-beside-refused = Windows can't be shrunk yet: see below
disk-beside-bios = { $medium ->
    [disc] needs the disc started by UEFI
   *[stick] needs the stick started by UEFI
}
disk-beside-full = Windows has too little free space: { $size } to give, and Dukovo needs 20 GiB
disk-mirror = Mirror two disks (Btrfs RAID1)
disk-mirror-note = recommended for servers
disk-mirror-sizes = the smaller disk sets the size
disk-mirror-alone = needs a second disk
disk-mirror-onto = Mirror onto
disk-mirror-both = Both disks are erased. If one fails, Dukovo keeps running from the other and tells you.
disk-space = Space for Dukovo (GiB)
disk-space-note = { $least } to { $most }; Windows keeps the rest of its { $size } and uses { $used }
disk-space-range = Give Dukovo between { $least } and { $most } GiB, so that Windows keeps 10 GiB free.
disk-space-root = Leave at least { $gib } GiB beyond the swap for Dukovo itself.
disk-windows-ready = ✓ BitLocker is off on C:   ✓ Fast Startup is off   ✓ Windows was shut down fully
disk-windows-bitlocker = BitLocker encrypts Windows (C:). Turn BitLocker off in Windows' settings, let it finish decrypting, then start the installer again.
disk-windows-fast-startup = Windows was hibernated, or shut down with Fast Startup, so it still holds C: open. Turn Fast Startup off in Windows' power options (Choose what the power buttons do), shut Windows down, then start the installer again.
disk-windows-dirty = Windows did not finish with C: and must check it first. In Windows, run chkdsk C: /f, restart, shut Windows down, then start the installer again.
disk-windows-damaged = The check of C: found a problem ({ $problem }). In Windows, run chkdsk C: /f, restart, shut Windows down, then start the installer again.
disk-windows-other = C: can't be shrunk: { $why }.
disk-windows-bios = { $medium ->
    [disc] This computer started the disc by BIOS, and Dukovo needs a UEFI boot entry next to Windows. Choose the disc's UEFI entry in the firmware's boot menu.
   *[stick] This computer started the stick by BIOS, and Dukovo needs a UEFI boot entry next to Windows. Choose the stick's UEFI entry in the firmware's boot menu.
}
disk-free = Use the free space and keep what is there
disk-free-note = { $size } free in one piece
disk-manual = Manual: choose the partitions yourself
disk-manual-note = opens the rdisk screen
## The encryption page, on the disk step's way

encrypt-question = Encrypt this computer's disk?
encrypt-note = Nobody can read the disk without the passphrase, not even in another computer.
encrypt-bios = Encryption is not offered: this computer starts with BIOS, and an encrypted disk needs UEFI.
encrypt-passphrase = Passphrase
encrypt-repeat = Repeat passphrase
encrypt-short = At least 8 characters.
encrypt-weak = ! This passphrase is easy to guess. You can keep it.
encrypt-mismatch = The two passphrases differ: type the same passphrase twice.
encrypt-tpm = Open it with this computer's TPM, without asking at each start?
encrypt-pin = PIN (optional)
encrypt-pin-hint = 6 characters at least
encrypt-pin-repeat = Repeat PIN
encrypt-pin-mismatch = The two PINs differ: type the same PIN twice.
disk-secure-boot-on = Secure Boot is on in the firmware.
disk-secure-boot-off = Secure Boot is off in the firmware.
disk-secure-boot = Turn on Secure Boot with Dukovo's certificate
disk-secure-boot-note = the firmware then starts only programs signed by Dukovo or Microsoft; secureboot changes it later
disk-swap = Swap size (GiB)
disk-swap-note = Swap the size of memory, at most 8 GiB, is suggested; 0 makes none.
disk-erase-windows = Erasing { $disk } deletes Windows and everything on it.
disk-erase = Erasing { $disk } deletes everything on it.
disk-untouched = { $count ->
    [one] { $disks } stays untouched: format it later with rdisk and use it under /volumes.
   *[other] { $disks } stay untouched: format them later with rdisk and use them under /volumes.
}

## The rdisk screen: the manual layout

hints-rdisk = Up Down choose · N new · D delete · F format · G guided · U undo · Tab disk · Enter done · Esc back · F1 help
rdisk-disks = Disks:
rdisk-tab = (Tab switches disk)
rdisk-new-gpt = no partition table yet: a new GPT is made
rdisk-name = Name
rdisk-filesystem = File system
rdisk-size = Size
rdisk-mount = Mount
rdisk-change = Change
rdisk-keep = keep
rdisk-delete = DELETE
rdisk-new = NEW
rdisk-format = FORMAT
rdisk-empty = (no partitions)
rdisk-free = Free space
rdisk-pending = Pending changes: { $count }
rdisk-nothing-yet = Nothing is written until Install.
rdisk-data = Data
rdisk-use-root = Dukovo root: Btrfs at /
rdisk-use-efi = EFI system: FAT32 at /system/boot
rdisk-use-swap = Swap
rdisk-use-bios-boot = BIOS boot, for GRUB on a BIOS
rdisk-use-btrfs = Data: Btrfs
rdisk-use-exfat = Data: exFAT
rdisk-use-fat32 = Data: FAT32
rdisk-use-empty = Empty, for later
rdisk-new-title = New partition
rdisk-format-title = Format a partition
rdisk-form-size = Size
rdisk-form-size-hint = 20 GiB, or 512 MiB
rdisk-form-use = Use
rdisk-form-name = Name
hint-partition = Tab moves · Left and Right choose the use · Enter does it · Esc cancels
rdisk-did-new = make { $name } on { $disk }, { $size }
rdisk-did-format = format partition { $number } as { $use }
rdisk-did-delete = delete partition { $number }, { $name }
rdisk-did-keep = keep partition { $number }
rdisk-did-drop = drop the new { $name }
rdisk-did-guided = guided layout on { $disk }
rdisk-no-room = No free space on { $disk }: D deletes a partition first.
rdisk-size-unit = Give the size with its unit: 20 GiB, or 512 MiB.
rdisk-not-on-mbr = An MBR table cannot hold that: Dukovo's disk needs a GPT, which G makes.
rdisk-new-table = The disk gets a new table, so its old partitions cannot be kept: U undoes that.
rdisk-space-used = A new partition uses its space: D drops that one first.
rdisk-need-root = Make a Dukovo root partition first: N, or G for the guided layout.
rdisk-one-root = Only one disk can hold the Dukovo root.
rdisk-need-efi = { $disk } also needs an EFI system partition, beside the root.
rdisk-need-gpt = { $disk } has an MBR table: Dukovo needs a GPT, which G makes.
rdisk-root-small = The Dukovo root needs { $size } at least.
rdisk-on-target = The EFI system and swap partitions go on { $disk }, with the root.
rdisk-efi-second = A BIOS's GRUB looks on partition 2 of { $disk }: make the EFI system partition partition 2, or take out the BIOS boot partition.

## Software

software-intro = What is this machine for?
software-minimal = Minimal
software-desktop = Desktop
software-desktop-note = for a person at this machine: the desktop and the terminal; nothing listening; pick features below
software-server = Server
software-server-note = the web console, set to run unattended: updates at 03:30; pick features below
software-cloud = Cloud setup
software-cloud-note = set up at first boot from the cloud's data; web console off
software-base = Both have Go, WireGuard, sqlite3, git and the admin commands, and run in a virtual machine as on hardware. Nothing is locked in: feature add and feature remove change it later.
software-features = Features:
software-none = This release offers no features yet.
software-turns-on = turns on { $services }
software-after = after installing: feature add { $id }
software-web-console = Turn on Dukovo Admin, the web console
software-web-console-note = port 9090, to this network alone

## You

you-intro = The administrator account. It signs in like any other and can elevate to change the system.
you-name = Your name
you-user = User name
you-password = Password
you-repeat = Repeat password
you-short = ! This password is short. You can keep it.
you-keep = Keep the password hashes in answers.json
you-keep-note = so a repeat install sets the same passwords
you-others = Other people (optional):
you-none-yet = none yet
you-person-note = Delete removes
you-add = Add a person…
you-mismatch = The two passwords differ: type the same password twice.
you-taken = { $user } is taken: choose another user name.
person-title = Add a person
hint-person = Tab moves · Enter adds · Esc cancels

## The recovery key of an encrypted disk

recovery-intro = This recovery key opens the disk if the passphrase is forgotten or the TPM does not open it.
recovery-keep = Write it down or take a picture, and keep it away from this computer. It is shown only now.
recovery-typed = Last six digits
recovery-wrong = Those are not its last six digits.

## Review

review-intro = This is the only step that changes this computer. Nothing has been written yet.
review-erase = Erase
review-erase-windows = (Windows and all its files are deleted)
review-erase-all = (everything on it is deleted)
review-add = Add to
review-keeps = { $count ->
    [one] (its partition is kept)
   *[other] (its { $count } partitions are kept)
}
review-change = Change
review-new-table = (a new GPT replaces its table: everything on it is deleted)
review-delete = delete
review-new = make
review-format = format
review-create = Create
review-on = on { $disk }:
review-bios-boot = BIOS boot
review-efi = EFI system
review-efi-note = FAT32
review-swap = Swap
review-swap-note = swap
review-root = Dukovo root
review-root-note = Btrfs, at /
review-subvolumes = Btrfs subvolumes: @system.a @settings @state @applications @users @shared @snapshots
review-install = Install
review-release = { $medium ->
    [disc] Dukovo { $version }, the disc's signed system release
   *[stick] Dukovo { $version }, the stick's signed system release
}
review-encrypted-no = Encrypted: no
review-encrypted = Encrypted: yes, the passphrase at each start
review-encrypted-tpm = Encrypted: yes, opened by the TPM
review-encrypted-pin = Encrypted: yes, opened by the TPM with a PIN
review-boot-encrypted = Dukovo's boot manager for UEFI (an encrypted disk does not start by BIOS)
review-boot-encrypted-mirror = Dukovo's boot manager for UEFI on both disks (an encrypted disk does not start by BIOS)
review-boot = Dukovo's boot manager for UEFI, and GRUB for a BIOS
review-boot-uefi = Dukovo's boot manager for UEFI (the disk has no BIOS boot partition)
review-boot-mirror = Dukovo's boot manager for UEFI, and GRUB for a BIOS, on both disks, so that either starts the computer
review-mirror-note = Btrfs RAID1, at /
review-boot-beside = Dukovo's boot manager for UEFI on Dukovo boot, and a UEFI boot entry "Dukovo"; Windows' boot files are not touched
review-shrink = Shrink
review-shrink-windows = Windows (C:) on { $disk } from { $from } to { $to } ({ $used } in use; its files are kept)
review-keep = Keep
review-boot-menu = A boot menu at startup chooses Dukovo or Windows (Windows Boot Manager found on { $partition })
review-settings = Settings
review-dhcp = { $card } DHCP
review-keyboard = keyboard { $layout }
review-accounts = Accounts
review-software = Software
review-web-console-on = web console on
review-web-console-off = web console off
review-serial-console = serial console ttyS0
review-secure-boot = Secure Boot on with Dukovo's certificate
review-reader = screen reader
review-text-size = { $size } text
review-sticky = sticky keys
review-slow = slow keys
review-admin = { $user } ({ $name }), administrator
review-untouched = Untouched
review-confirm = Type { $disk } to confirm
review-type = Type { $disk } in the box to confirm that it is erased.
review-type-change = Type { $disk } in the box to confirm the changes to it.

## The install's steps, as the screens list them and the console prints them

step-release = Checking the signatures of the system release
step-disk = Checking { $disk }
step-shrink = Shrinking Windows (C:) on { $disk }
step-partition = Partitioning { $disk }
step-format = Making the filesystems
step-encrypt = Encrypting the root
step-mirror = Mirroring the root on both disks (Btrfs RAID1)
step-subvolumes = Making the subvolumes
step-copy = Copying Dukovo { $version } into its slot, checking every file
step-settings = Writing the settings and accounts
step-startup = Installing the boot loaders
step-rescue = Putting Rescue on the EFI system partition, checking every file
step-save = Saving the answers and the install log
secure-boot-enrolling = Turning on Secure Boot with Dukovo's certificate
secure-boot-done = Secure Boot is on, with Dukovo's certificate and Microsoft's.
secure-boot-failed = Secure Boot was not turned on, so the system starts with it off. The command said: { $why }
installed-line = { $medium ->
    [disc] Dukovo { $version } is installed on { $disk }. Remove the install disc, then restart.
   *[stick] Dukovo { $version } is installed on { $disk }. Remove the install stick, then restart.
}
done-unsealed = The first start asks for the disk's passphrase and then sets the TPM up: { $why }
done-saved = Your answers were saved as /system/settings/install/answers.json.
done-remove = { $medium ->
    [disc] Remove the install disc, then restart.
   *[stick] Remove the install stick, then restart.
}
done-share = Once Dukovo is running, you can share this machine's list of parts with its developers from the web console's Hardware page or with "hardware share". Nothing is sent unless you choose to.
failed-log = Nothing more is written. The log is { $log }: L shows it, and the shell on Alt+F2 can read it whole.

## Help

help-title = Help
hint-close = Esc closes
hint-log = Up, Down, Page Up and Page Down scroll · Esc closes
help-welcome =
    Tab and Shift+Tab, or Up and Down, move between the fields and the buttons. Space chooses, Enter goes on, Esc goes back.
    Left and Right change the keyboard layout; the keys type in it at once, so try them in the box below it.
    Step by step asks six short screens. { $medium ->
        [disc] A setup file answers them all: install.json on a web server.
       *[stick] A setup file answers them all: install.json on this stick's EFI partition, as the Done page saves one, or on a web server.
    }
    Live console leaves the installer for a shell, where dukovo-install starts it again.
    The accessibility choices take effect at once and the installed system keeps them: the screen reader, the text size, sticky keys and slow keys. Ctrl stops the screen reader for a moment; Caps Lock or Insert with H lists its keys.
help-setup-file =
    A setup file is an answers file (install-answers(5)) called install.json, { $medium ->
        [disc] downloaded from a web server over HTTPS only, so that it cannot be changed on the way.
       *[stick] at the top of the stick's EFI partition, or downloaded from a web server over HTTPS only, so that it cannot be changed on the way.
    }
    Give its SHA-256 (sha256sum install.json) and it is checked before it is used: a file that differs is refused.
    Load checks every answer and shows the review; nothing is written before you confirm it there.
help-network =
    The installed system asks DHCP for an address on every card unless a card is given a fixed one.
    The computer's name is letters, digits and -, not at its start or end.
    The time zone sets the clock the system shows; it keeps UTC inside.
help-disk =
    The guided layout erases the disk and makes a BIOS boot partition, an EFI system partition, swap, and the Dukovo root on Btrfs, which starts under UEFI and a BIOS alike.
    Use the free space keeps every partition on the disk and makes the same ones in its largest free space. It is for a disk of data: a disk that starts a system already needs Manual.
    Install next to Windows checks that BitLocker and Fast Startup are off and that Windows was shut down fully, shrinks Windows (C:) by the space you give Dukovo, keeping its files, and puts Dukovo in that space with its own small boot partition. A menu at startup chooses Dukovo or Windows. Windows keeps 10 GiB free, and Windows' own boot files are not touched.
    Mirror two disks erases both and gives each the guided layout, GRUB included; the two roots are one Btrfs RAID1, a copy of everything on each disk, as big as the smaller disk. If a disk fails, Dukovo starts and runs from the other and warns. Swap is made on each disk.
    Manual opens the rdisk screen, where you choose every partition yourself.
    Other disks stay as they are. { $medium ->
        [disc] Optical drives are not listed.
       *[stick] The install stick cannot be chosen.
    }
help-encryption =
    An encrypted Dukovo root is readable only with the passphrase, or the recovery key shown once at the end of the install. Data partitions and other disks stay as they are.
    With the TPM, this computer opens it at each start without asking, as long as nobody changes what starts it; a PIN has it ask for that instead of the passphrase.
    An encrypted disk starts by UEFI alone. The keys type in the layout chosen on the first page, at each start too.
help-rdisk =
    The same disk engine as rdisk on the command line. Every change goes into the pending list, and nothing is written until Install.
    Up and Down choose a partition. N makes one in the free space. D marks one for deletion; D again keeps it. F formats one for a use. G lays out the guided partitions on this disk. U undoes the last change. Tab shows the next disk.
    Dukovo needs a Dukovo root and an EFI system partition on the same GPT disk. Swap is optional, and a BIOS boot partition lets a BIOS start the disk. Data partitions are mounted at /volumes/<partition>.
    Enter is done. Esc goes back to the Disk step and keeps the changes.
help-software =
    Desktop is for a person at the machine: nothing listens, and the desktop and the terminal are there, as in every Dukovo. Server adds the web console and runs unattended. Cloud setup is Server, set up at first boot from the cloud's metadata, with the web console off.
    A feature turns on the services it lists, which open their own ports in the firewall while they run. Features that install bundles from a catalog are added after the first boot, with feature add.
    Nothing is locked in: feature list, feature add and feature remove change all of this on the installed system.
    Dukovo Admin, the web console, answers on port 9090 from this network alone. On the installed system, service disable admind turns it off and service enable admind turns it on.
help-you =
    The administrator signs in like anyone and elevates to change the system.
    The installed system keeps your answers without the passwords' hashes unless you ask it to keep them, for a repeat install.
    An empty password means none: anyone at the keyboard can then sign in as you.
help-review =
    Type the disk's name to confirm that it is erased, then Install. A mirror asks for the first disk's name, and erases both.
    Each step's commands go to the install log, /tmp/install.log, which L shows during the install.
help-installing =
    The install runs each step with the system's own tools. L shows the log; Alt+F2 has a shell.
help-recovery =
    Write the 48 digits down, or photograph the code, and keep it away from this computer: whoever has it and the disk can read the disk.
    Type the last six digits to go on. Later, encrypt recovery-key on the installed system makes a new key.
help-done =
    Remove the install stick or disc, then restart: the computer starts Dukovo from the disk.
help-failed =
    The log names the step that failed and why. Nothing is written after a failure; the disk must be installed again.
