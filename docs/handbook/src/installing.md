<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Installing

This chapter describes installing Dukovo onto a computer's disk from the
install stick with `dukovo-install`, whose screens ask a few questions
and install, or which installs from an answers file, a JSON file that
answers every question the screens ask. The full references are
dukovo-install(8) and install-answers(5) ([ADR
0309](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0309-dukovo-install-installs-the-signed-release-as-an-answers-file-says.md),
[ADR
0310](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0310-the-installer-s-screens.md),
[ADR
0311](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0311-the-free-space-and-manual-layouts-and-swap-at-every-start.md),
[ADR
0314](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0314-installing-next-to-windows.md),
[ADR
0318](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0318-the-serial-console-ttys0-and-serial-only-installs.md),
[ADR
0481](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0481-the-boot-menu-follows-the-serial-console-and-the-stick-installs-on-any-port.md),
[ADR
0319](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0319-setup-files-from-the-web-over-https-checked-by-sha-256.md)).

The guided layout **erases the disk it installs onto**. The layout next
to Windows shrinks Windows and keeps its files, the free-space layout
keeps what the disk holds, and the manual layout changes only what you
choose.

## Installing with the screens

1. Start the computer from the install stick
   ([Creating USB install media](usb-media.md)) and choose *Install
   Dukovo Desktop* or, for a server, *Install Dukovo Server* in its
   menu. The first entry, *Try Dukovo*, which starts in a few seconds if
   nothing is chosen, starts the live system without installing.
2. Answer the six steps: the keyboard layout, the network and the
   computer's name, the disk, what the machine is for (Desktop or
   Server, with Cloud setup under Server, and features such as File
   sharing to tick), your account, and the
   review. Tab moves,
   Space chooses, Enter goes on, Esc goes back, and F1 explains the page.
   On the time zone, type the start of its name, such as `america/den`.
3. At the review, check what will be erased or changed, type the
   disk's name in the box, and choose Install.
4. If you chose to encrypt the disk, write down the recovery key or take
   a picture of it, keep it away from the computer, and type its last
   six digits. It is shown only now.
5. When the Done page shows, remove the stick and press Enter to
   restart, then sign in with the account you made.

To hear the installer, start the stick and wait for a short rising tune
from the computer's speaker: the menu is showing. Press S for *Install
Dukovo with speech*, and the screen reader says each screen as it shows,
in English, through the computer's sound output or a USB headset. Hold
Caps Lock and press H for the reader's keys ([The screen
reader](screen-reader.md)). A computer with no PC speaker plays no tune;
press S a few seconds after starting from the stick.

On a computer that starts with UEFI, press Ctrl+Alt+S at the menu
instead: the menu itself speaks, and what you start follows with speech
on ([From power-on](screen-reader.md#from-power-on)).

The first page's *Accessibility* fields take effect at once and are
kept on the installed system: *Screen reader* turns speech on or off,
*Text size* makes the text larger (Ctrl+Alt+Plus and Ctrl+Alt+Minus do
the same anywhere), *Sticky keys* lets Shift, Ctrl and Alt hold for the
next key, and *Slow keys* counts a key only once it is held for a
moment ([Text size and keys](text-size-and-keys.md)). With the reader
on, the installer says each page, the field with the focus and what
each key changes in it; it never says what a password field holds. The
field with the focus is marked with › in the margin as well as by its
colours.

Nothing is written to any disk before the review's Install. *Live
console* on the first page leaves the installer for a shell, where
`dukovo-install` starts it again, and the shell on Alt+F2 works
throughout.

## Choosing the layout

The Disk step offers five layouts:

- **The guided layout** erases the disk and gives it a BIOS boot
  partition, an EFI system partition, the swap asked for and the Dukovo
  root, and puts Dukovo's boot manager on it for UEFI and GRUB for legacy
  BIOS, so the disk starts either way.
- **Install next to Windows** shrinks Windows' C: and puts Dukovo in
  the space it gives: an EFI system partition of Dukovo's own, the swap
  and the root. Type the space for Dukovo, at least 20 GiB; Windows
  keeps 10 GiB free beyond what its files use. Before you start the
  installer, in Windows: turn BitLocker off on C:, turn Fast Startup
  off (Control Panel, Power Options, *Choose what the power buttons
  do*), and shut Windows down; the page says which of these is left.
  Start the stick by UEFI, from the firmware's boot menu. At each start
  a menu then offers Dukovo, *Windows Boot Manager* and the firmware's
  settings, and picks the one you chose last. Windows checks C: once at
  its first start after the install.
- **Mirror two disks** erases the disk chosen and a second one, which
  *Mirror onto* picks with Left and Right, and gives each the guided
  layout and the boot loaders. The two roots are one Btrfs RAID1, with a copy of
  everything on each disk, as big as the smaller disk; the larger one's
  extra space stays free. If a disk fails, the computer starts from the
  other, Dukovo runs as before and the kernel log warns that a disk is
  missing. Rebuilding the mirror onto a new disk is done by hand for
  now: rdisk(8) gives it the same partitions, replace(8) rebuilds the
  root onto it, and boot-setup(8) and rgrub-setup(8) put the boot manager
  and GRUB on it. Each disk has its
  own swap.
- **Use the free space** keeps every partition on the disk and makes the
  same four in its largest free space. It is for a disk of data: one
  that starts a system already, with an EFI system partition or a BIOS
  boot partition as a Windows or Linux disk has, needs Manual, and the
  page says why it cannot be chosen.
- **Manual** opens the rdisk screen, which lists each disk's partitions
  as they are and as they will be. Choose a partition with Up and Down,
  then: N makes one in the free space, D takes one out (D again keeps
  it), F formats one, G lays out the guided partitions on the disk, and
  U undoes the last change; Tab shows the next disk. Each new or
  formatted partition has a use: the Dukovo root, the EFI system
  partition, swap, BIOS boot, data on Btrfs, exFAT or FAT32, or empty.
  Dukovo needs a root and an EFI system partition on the same GPT disk;
  without a BIOS boot partition, the disk starts by UEFI alone, and
  with one, the EFI system partition must be partition 2, as the screen
  numbers a new one where it can.

Swap partitions on the disk that holds Dukovo are turned on at every
start, and every data partition is mounted under `/volumes`, named for
its partition, such as `/volumes/nvme0n1p5`.

The Done page can also save your answers on the stick as a setup file,
`install.json`, without the passwords unless you asked to keep their
hashes. On the next computer, choose *From a setup file* on the first
page: the installer goes straight to the review.

A setup file can also be on a web server, which suits many machines
with a file each. On the *From a setup file* page, choose *Download it
from a web address*, type its `https://` address and, to be sure it is
the file you meant, its SHA-256, which `sha256sum install.json` prints
where you wrote it. The installer downloads it over HTTPS only, so that
nobody can change it on the way, refuses it if its SHA-256 differs, and
the review then says where it came from and whether it was checked.

## Encrypting the disk

The Disk step asks *Encrypt this computer's disk?*, off by default.
With it on, nobody can read the disk without the passphrase, also not
in another computer. It needs a computer that starts with UEFI. Type a
passphrase of at least 8 characters twice. If the computer has a TPM
2.0, you can let it open the disk at each start without asking, and set
a PIN of at least 6 characters that it asks for. If the TPM cannot be
set up during the install, the first start asks for the passphrase.

Only the Dukovo root is encrypted, on both disks of a mirror; the EFI
system partition, swap and data partitions are not. An answers file
asks for the same with its `encryption` key (install-answers(5)). It
makes no recovery key: make one afterwards with `encrypt recovery-key`.

## Writing the answers

An answers file names the disk, the machine's name, its time zone and
keyboard, any network cards with fixed addresses, and the accounts:

```json
{
  "version": 1,
  "keyboard": "us",
  "disk": { "layout": "guided", "target": "/dev/nvme0n1", "swap_gib": 8 },
  "hostname": "web01",
  "time_zone": "America/Denver",
  "admin": {
    "name": "Alice Liddell",
    "user": "alice",
    "password_hash": "$argon2id$v=19$m=65536,t=3,p=4$..."
  }
}
```

The file holds the password's hash, never the password. Make the hash on
any Dukovo system, the live system included, without the password being
shown or kept:

```sh
read -s pw; echo "$pw" | dukovo-install --hash-password; unset pw
```

`lsblk` lists the disks, to find the target's name. The layout is
`guided` or `free`, as on the screens; `beside`, next to Windows, with
`space_gib`, the space Dukovo takes from Windows; `mirror`, with
`mirror` naming the second disk; or `manual`, whose
`changes` list each partition taken out, made or formatted, as the rdisk
screen saves them: install-answers(5) describes them.

## Installing over a serial port

A server with no screen installs over any of its serial ports, or over a
BMC's serial-over-LAN, which most boards show as COM2:

1. Connect a terminal program on another computer to the port at
   115200 baud, 8 data bits, no parity and one stop bit, as
   `screen /dev/ttyUSB0 115200` or PuTTY does, or open the BMC's
   serial-over-LAN. Make its window at least 80 columns by 24 rows. The
   stick's menu shows on COM1 to COM4 and on Intel AMT's port at that
   speed as it does on a screen, and on the port the firmware sends its
   own console to, at the firmware's speed, so a BMC at 57600 baud needs
   no setting.
2. Choose *Install Dukovo (serial console)*, the fifth entry. Every
   serial port shows *Press Enter to install Dukovo on this port
   (ttyS1).* Press Enter on the port you are using. The installer's
   screens show there, the size of the terminal's window, and take the
   same keys. The other ports say where the installer is running, and
   give root's shell.
3. Install as with the screens. The review's settings line mentions the
   serial console: the installed system keeps the port you pressed Enter
   on, at the speed it ran at, for its sign-in and for its boot menu,
   which shows there too.

*Live console* on the first page gives root's shell on the port, where
`dukovo-install` starts the installer again. An answers file's
`serial_console` key makes the same choice for an install from a file
(install-answers(5)). serial-console(8) describes the port's console.

An install started with a `console=` of its own, such as `console=ttyS1`
for a BMC's Serial-over-LAN on COM2 or `console=ttyS4` for Intel AMT's,
runs the screens on that port, and the installed system keeps it.
[Supported hardware](hardware.md#serial-ports) lists the ports' names,
and `serial` changes the port, its speed and the boot menu's ports after
the install.

## Installing from an answers file

1. Start the computer from the install stick
   ([Creating USB install media](usb-media.md)) and choose *Try Dukovo
   (live console)*.
2. Put the answers file where the live system can read it: a second USB
   stick plugged in once the live system has started appears in
   `/volumes`, or type the file with `cat > answers.json`.
3. Install:

   ```sh
   dukovo-install --answers /volumes/MYSTICK/answers.json
   ```

The answers file can also come from a web server, over HTTPS only,
checked against its SHA-256 if you give it; a file that differs is
refused before anything is installed:

```sh
dukovo-install --answers https://setup.example.org/web01.json --sha256 "$(cat web01.json.sha256)"
```

The server's certificate must be from an authority the system trusts:
any public one, or your own once it is added as dukovo-certificates(7)
says.

The installer checks the whole answers file first, and names each
problem by its key, before it touches the disk. It then checks the
signatures of the release on the stick, partitions the disk, makes the
filesystems, copies the system, checking every file against the signed
list as it writes it, writes the settings and accounts, and puts the
boot manager (and, for a BIOS, GRUB) on the disk. It ends with:

```text
dukovo-install: Dukovo 1.0.0-alpha.2 is installed on nvme0n1. Remove the install stick, then restart.
```

Remove the stick and restart: the computer starts the installed system,
and the administrator signs in at the console with the password whose
hash the answers gave.

## What the Server profile sets

The Server edition, and Server with Cloud setup, set up from the
cloud's data, write four settings besides the web console and the
features you tick, for a machine nobody sits at. The answers file's
`"profile": "server"` writes them too, and a Cloud image has them from
its first boot ([Cloud and virtual machines](cloud.md)). Each is a file
that says in its first lines what it sets, and each is changed afterwards
as the table says:

| What | Where | To change it |
| --- | --- | --- |
| Jobs of `crontab` and `at` run while their owner is signed out | `/system/settings/jobs.toml`: `keep_running = true` | Set it to `false`, or choose for one person with `crontab --keep-running off`, or bar an account with `elevate user set --jobs-signed-out never NAME` ([Scheduled jobs](scheduled-jobs.md)) |
| The performance profile is `throughput`, or `vm-guest` when the computer runs under a hypervisor | `/system/settings/tune.toml` | `elevate tune set balanced` goes back to the default; `tune list` shows the others ([Performance profiles](performance.md)) |
| Updates stage by themselves, and the machine restarts into one at 03:30, local time | `/system/settings/sysupdate/updates.toml`: `unattended = true` and `restart = "03:30"` | Edit the file: `unattended = false` makes an update wait for `elevate update apply`; another `restart` time moves the restart, and removing it leaves the restart to you ([Updates](updates.md)) |
| `dukovo-check` looks at the computer's security and health each morning | `/system/settings/spark/services/settings.d/dukovo-check.toml`: `enabled = true` | `elevate service dukovo-check disable` stops it; `dukovo-check --last` shows what it found ([Hardening](hardening.md)) |

The Minimal profile writes none of them. To get them on a machine that
was installed without, write the same lines.

## Starting the installed system

An installed system starts quietly. The boot menu stays hidden, and
after the firmware's logo the screen shows Dukovo's name and a bar that
fills as the system starts, then the sign-in. To see the menu, hold
Shift as the computer starts, or press Esc in the second after the
firmware's logo; on a computer with Windows the menu always shows. To
see the messages the system prints as it starts, press Esc on the
startup screen. They show by themselves when something goes wrong, and
`dmesg` shows them afterwards (ADR 0426).

## When something goes wrong

Every step, every command the installer ran and what it printed are in
the install log, `/tmp/install.log`; read it from its end, from the
shell on another console (Alt+F2). A stick that fails the release's
check, or a file that does not match its signed size and SHA-256, stops
the install: write the stick again.

The installed system keeps the log as `/system/state/log/install.log`,
and its answers, without the passwords' hashes, as
`/system/settings/install/answers.json`: copy that file, change the
host name, and it installs the next machine the same way.
