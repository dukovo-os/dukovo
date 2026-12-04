<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Secure Boot

Secure Boot is a feature of a computer's firmware that starts only
programs that carry a signature it trusts. Dukovo's boot programs are
signed, so a computer can start Dukovo with Secure Boot on, and the
kernel then locks itself down. This chapter says what that gives you and
what it does not, the two ways to set a computer up for it, and what to
do when a computer stops starting. The full references are secureboot(8),
dukovo-boot(7), dukovo-start(5) and system-release(8); ADRs 0965 to 0969
record the design.

Secure Boot is optional. A computer that starts Dukovo with Secure Boot
off, as every computer did before release 1.2, works the same, and so
does a computer with BIOS firmware, which has no Secure Boot.

## What it is for, and what it is not

With Secure Boot on, the firmware checks the signature of each program it
starts against the certificates it holds. Dukovo signs four files: the
boot manager, each slot's startup image (the small program that loads
the slot's kernel), Rescue's startup image and the memory test. A boot
manager or a startup image that was changed by one byte is refused by
the firmware, which says so, and the boot manager starts the other slot,
as for any start that fails
([Updates](updates.md#troubleshooting-at-start)). The startup image
checks the kernel and the files it loads by their SHA-256, and then the
kernel locks itself down, so that nothing run as root can change the
running kernel. Together they mean that what starts is what Dukovo or
you signed, up to the kernel's first instruction, and that it stays so
until the next restart.

It does not do more than that:

- It does not encrypt your files or hide them from a person who has the
  computer.
- It does not stop a person who can open the firmware's setup menu: that
  menu can turn Secure Boot off or clear its keys, which is how you undo
  everything below.
- It does not protect your files, your settings or the programs you run
  from what runs as you.
- It checks the programs the firmware starts. What those programs then
  load is checked by their own rules (the startup image's hashes, the
  signed release, lockdown), not by the firmware.

## Two ways to start with Secure Boot on

A computer ships with Microsoft's certificates and its maker's, not
Dukovo's, so the firmware refuses Dukovo until you put a certificate in
it that vouches for Dukovo's signature. There are two ways:

| | Dukovo's certificate | Your own keys |
| --- | --- | --- |
| What you put in the firmware | Dukovo's certificate authority, and a platform key made on the computer | Keys you make: a platform key, a key exchange key and a database key |
| Commands | `secureboot enroll dukovo` | `secureboot keys create`, `secureboot sign`, `secureboot enroll own` |
| Updates | Start by themselves, as always | Start by themselves with `--keep-dukovo`; wait for `secureboot sign` without it |
| Who can change the firmware's keys later | Dukovo's own signed updates of `db` and `dbx`, and the firmware's menu: the platform key made on the computer is thrown away | You, with your passphrase; Dukovo's signed updates too, with `--keep-dukovo`; and the firmware's menu |
| Use it when | You want Secure Boot on and nothing to look after | You sign your own programs too, or do not want to trust Dukovo's signing keys |

Both leave Windows and other systems that Microsoft's certificates vouch
for working, unless you tell the second way to drop them.

## Putting the firmware in setup mode

Both ways write the firmware's keys, which it allows without a signature
only in **setup mode**: the state in which it holds no platform key. A
computer starts in user mode, with the maker's platform key, and its
setup menu is where the key is cleared. The names differ. For the
common makers:

| Maker | Menu |
| --- | --- |
| Dell | Secure Boot, Expert Key Management, Delete PK ("Delete All Keys" is not needed) |
| Lenovo | Security, Secure Boot, Reset to Setup Mode |
| HP | Advanced, Secure Boot Configuration, Clear Secure Boot Keys |

Other makers call the step "Delete PK", "Clear Secure Boot keys" or
"Setup mode"; the firmware's own help says which. If a command says the
firmware is not in setup mode, it prints these steps.

Clearing the platform key does not turn Secure Boot on: a computer in
setup mode checks nothing, and so it starts Dukovo, the install stick
included, whether or not Dukovo's certificate is in it. That is what lets
you start Dukovo to enroll it.

`secureboot status` says which mode the firmware is in:

```
$ secureboot status
Secure Boot: off, setup mode (no platform key is set, so the firmware checks nothing; `secureboot enroll` sets one)
Started by: Dukovo's boot manager, signed by Dukovo Secure Boot signing (YubiKey 38775519)
Keys: setup mode (the firmware holds no platform key; any key can be written)
  PK:  empty
  KEK: empty
  db:  Microsoft Windows Production PCA 2011, Microsoft Corporation UEFI CA 2011
  dbx: empty
Microsoft UEFI CA 2023: not in db
Lockdown: off
```

## Dukovo's certificate

With the firmware in setup mode and Dukovo started, run, as an
administrator:

```
$ elevate secureboot enroll dukovo
```

It reads what the firmware holds and, if the firmware's `db` lacks
Microsoft's certificates (after "Delete All Keys", say), tells you what
would stop starting without them: Windows, other systems' loaders and
graphics cards' option ROMs. It asks "Add Microsoft's certificates too?",
and yes is the answer if you only press Enter. `--microsoft` and
`--no-microsoft` answer for you. It then says each write it will make
and asks "Write them?", unless you gave `--yes`. The writes, in this
order, each read back:

1. **db** gets Dukovo's certificate authority, and Microsoft's db
   certificates if you said yes. The firmware then starts what they
   vouch for.
2. **KEK**, the keys that may change `db` and `dbx`, gets Dukovo's
   certificate authority, so that a signed update of `db` or `dbx` from
   Dukovo applies, and Microsoft's key exchange keys if you said yes, so
   that updates Microsoft signs do.
3. **dbx**, the list of what the firmware refuses, gets the revocation
   list Dukovo carries, if it holds nothing. If a program on this
   computer is named by the list, the command leaves it out, says which,
   and `secureboot update-dbx` applies it later.
4. **PK**, the platform key, gets a new key made on the computer, named
   `Dukovo machine key` and the date. The key is signed by itself and its
   private half is thrown away. Writing it ends setup mode, which is why
   it is last: afterward the firmware would want a signature for the rest.

The command ends by telling you to restart, and to turn Secure Boot on in
the firmware's menu if it is off; most computers turn it on when the
platform key is set, some keep a switch. If the command stops part way
(the firmware refused a write, or the power went), the firmware is still
in setup mode with what was written: `secureboot status` shows it, and
running `secureboot enroll dukovo` again skips what is there and finishes.

After the restart:

```
$ secureboot status
Secure Boot: on, user mode (the firmware checks what it starts)
Started by: Dukovo's boot manager, signed by Dukovo Secure Boot signing (YubiKey 38775519)
Keys: Dukovo's certificate in db; Microsoft's keys kept
  PK:  1 certificate (Dukovo machine key 2026-12-04, made on this machine)
  KEK: Microsoft Corporation KEK CA 2011, Dukovo Secure Boot CA 2026
  db:  Microsoft Windows Production PCA 2011, Microsoft Corporation UEFI CA 2011, Dukovo Secure Boot CA 2026
  dbx: 431 hashes, 3 certificates (the revocation list of 2026-09-09)
Microsoft UEFI CA 2023: not in db
Lockdown: on (integrity)
```

Nobody holds the private half of the platform key this made. To change
the computer's keys afterward, clear the platform key in the firmware's
menu, which puts it in setup mode again.

`secureboot enroll file CERT` does the same with the certificate in the
file `CERT` (PEM or DER), in place of Dukovo's: for a company that signs
its own programs with its own authority.

## Your own keys

With your own keys, you are the one who vouches for what starts. Three
commands, with the firmware in setup mode for the last:

```
$ elevate secureboot keys create
$ elevate secureboot sign
$ elevate secureboot enroll own --keep-dukovo
```

**`keys create`** makes three RSA-2048 keys, a platform key, a key
exchange key and a database key, with self-signed certificates named
`HOSTNAME Secure Boot PK DATE`, `... KEK DATE` and `... db DATE`. It asks
for a passphrase twice, with nothing shown, and keeps the keys in
`/system/state/secureboot/`, which only root reads: the certificates as
PEM, and each private key encrypted under the passphrase. It never
writes over keys that are there. Keep the passphrase: nothing else
decrypts the keys, and a computer whose keys cannot be used can only be
changed again through the firmware's menu.

**`sign`** asks for the passphrase and adds your database key's
signature to each boot program on every EFI system partition of the
computer, beside Dukovo's. It checks each against the certificate and
says, for each file, whether it signed it, found it signed already or
left it alone and why. It leaves a loader that
is not Dukovo's boot manager at the firmware's fallback path
(`EFI/BOOT/BOOTX64.EFI`) alone, and names it. If it stops at a file, it
says which files it had signed, and running it again finishes.

**`enroll own`** needs setup mode, and refuses, changing nothing, unless
every one of those programs is signed with your database key: a firmware
that holds no certificate for what is on the disk is a computer that does
not start. It asks for the passphrase, says what it will write and asks,
then writes `db`, `KEK`, `dbx` (when it is empty) and `PK` as writes
your keys sign, the platform key last. What goes in is your choice:

| Option | What it does |
| --- | --- |
| `--keep-dukovo` | Keeps Dukovo's certificate authority beside yours in `db` and `KEK`, so Dukovo's signature still starts a program |
| `--keep-microsoft` | Keeps what the firmware came with, and adds Microsoft's certificates where they are missing, so Windows, other systems and graphics cards' option ROMs still start |
| neither | `db` and `KEK` hold your certificates alone: only what you signed starts |

The command says what each option you left out will cost before it asks.
Without `--keep-microsoft`, Windows and many graphics cards' option ROMs
do not start.

### Updates with your own keys

An update is written signed by Dukovo alone. With `--keep-dukovo` the
firmware still starts it, and updates need nothing from you, so that is
the form to choose if you want your own platform key and the updates to
go on by themselves.

Without `--keep-dukovo`, the firmware starts only what you signed, so
Dukovo holds back each boot program it would write until you sign it:

- `sysupdate stage` builds the spare slot and writes its startup files,
  but does not offer the slot at the next restart. It says that the update
  is held until it is signed for Secure Boot, and sends a notification
  that the update is ready to sign. `sysupdate status` says so as well.
- A newer boot manager, and a newer Rescue, wait the same way.
- `secureboot sign` asks for the passphrase, signs what waits, and then
  offers the update, as the stage would have. After it, restart as for any
  update ([Updates](updates.md#staging-an-update)).

If you change a boot program by hand (`boot-setup` writes the startup
files, for one), run `secureboot sign` before the next restart.

`--passphrase-file FILE`, for `keys create`, `sign` and `enroll own`,
reads the passphrase from the first line of a file instead of asking. It
is for scripts, and refused unless only root owns the file and may read or
write it.

## Microsoft's 2023 certificates

Microsoft has published signed updates that add its 2023 certificate
authorities to `db`. `secureboot add-microsoft-2023` adds Windows UEFI CA 2023, Microsoft UEFI CA 2023 and
Microsoft Option ROM UEFI CA 2023, those `db` lacks, from the updates
Dukovo carries, which it checks against the SHA-256 it was built with.
Microsoft signed them with its key exchange key of 2011, so the command
refuses unless `KEK` holds it. It says what it will add and asks first
(`--yes` skips the question), appends, and reads `db` back.

Nothing is removed. The command never runs by itself, and `secureboot
status` says whether Microsoft UEFI CA 2023 is in `db`.

## The revocation list

`dbx` is the list of hashes and certificates the firmware refuses, and
refusing wins over trusting. `secureboot update-dbx` appends the list
Microsoft publishes for x64, which Dukovo carries (or a file you name: one
of Dukovo's own signed updates, which a release carries under
`/system/boot/secure-boot/updates/` and uses to revoke a signing key that
was lost). Before it appends, it reads each boot program on every EFI
system partition of the computer, Windows' too, and refuses, changing
nothing, if the list names one: appended, the list would stop the
computer from starting it. It lists each program it would stop. The
firmware itself refuses a list that no key in `KEK` signed.

It never runs by itself. After it, `secureboot status` shows the list's
date after `dbx`.

## What lockdown changes

With Secure Boot on, the kernel locks itself down, as Linux does at its
integrity level: nothing run as root may change the running kernel. You
see it in these places:

- `cat /kernel/security/lockdown` shows `none [integrity]` under
  lockdown and `[none] integrity` otherwise, and the kernel's log says
  `Lockdown: on (integrity): Secure Boot is on`.
- The kernel ignores the command-line flags that weaken it, whoever put
  them there: `kdb`, `nokaslr`, `norandmaps`, `iommu=off`, the values
  that turn a CPU flaw's protection off (`mitigations=off`, `nopti` and
  the others), and the flags the tests use. The log names each one, as
  `Lockdown: ignored the flag iommu=off: it weakens the kernel under
  Secure Boot`. A stronger value of the same flag is taken. dukovo-boot(7)
  marks each flag it refuses. The boot manager's editor is shut, so the
  start options are the entry's.
- Spark gives a device's cards only to the system's own drivers: a program
  under `/system` that no account runs. A service of an app, or of your
  own, whose file names cards (`devices.pci`) is not started, and Spark
  says "Secure Boot is on: only the system's own drivers may drive a card".

A person who needs `kdb` or `nokaslr` turns Secure Boot off in the
firmware's menu. Lockdown is not lowered while the computer runs.

## The installer's offer

When the firmware is in setup mode at the installer's Disk step, the
installer offers "Turn on Secure Boot with Dukovo's certificate", off
unless you choose it. If you do, it runs `secureboot enroll dukovo
--microsoft --yes` after the install and before the restart, and shows
what it did. A failure does not fail the install: the system starts with
Secure Boot off, and you can run the command from the installed system. If
the stick started with Secure Boot on, nothing changes.

The stick starts with Secure Boot on only when the firmware holds Dukovo's
certificate already. Otherwise turn Secure Boot off in the firmware's menu
to start it, or put the firmware in setup mode, which checks nothing.

## Cloud images and virtual machines

`ob image --cloud` writes the keys that a Google Cloud or AWS image
takes beside the image, so that a machine made from it starts with Secure
Boot on and Dukovo's certificate, with nothing to enroll ([Secure Boot in
the cloud](cloud.md#secure-boot-in-the-cloud)). A virtual machine whose
firmware holds no platform key is in setup mode, and is enrolled as a
computer is.

## Reading `secureboot status`

Anyone can run `secureboot status`; `--json` gives the same to a program.
Each line:

- **Secure Boot** is the firmware's own account: on or off, and its
  mode. *Setup mode* holds no platform key and checks nothing; *user mode*
  holds one; in *audit mode* the firmware records what it would refuse;
  in *deployed mode* the platform key cannot be cleared by software.
- **Started by** is what started this system: Dukovo's boot manager, and
  the certificates that signed its file `/system/boot/dukovo/boot.efi`, or
  GRUB. It says when the file is missing or has no signature.
- **Keys** is the way the computer starts: *Dukovo's certificate in db*;
  *the owner's own keys*, with whether Dukovo's certificate is kept;
  *firmware's keys only*, which means Dukovo cannot start with Secure Boot
  on; or *setup mode*. It also says when no Microsoft certificate is in
  `db`, so that Windows and many graphics cards' option ROMs will not
  start.
- **PK, KEK, db and dbx** each list their certificates by name, and what
  else they hold by count. The date after `dbx` is the newest revocation
  list Dukovo carries whose entries `dbx` holds whole; when it holds
  none, the line says it is older than the newest Dukovo carries.
- **Microsoft UEFI CA 2023** says whether the certificate `secureboot
  add-microsoft-2023` adds is in `db`.
- **Lockdown** is the kernel's, from `/kernel/security/lockdown`.

## Troubleshooting

A computer that stops starting, whatever the reason, starts again when the
firmware stops checking: open the firmware's setup menu, turn **Secure
Boot** off (a computer may call it "Custom" or "Disabled"), and start.
Then run `secureboot status` to see what the firmware holds, and the rows
below for what to do.

| What you see | What it means and what to do |
| --- | --- |
| The computer starts nothing, or the firmware shows a message about security or a violation, after you turned Secure Boot on | The firmware does not trust what it was asked to start. Turn Secure Boot off in its menu, start, and read `secureboot status`: if `Keys` says *firmware's keys only*, Dukovo's certificate is not in `db`, so enroll it. With your own keys, a boot program that you did not sign is the usual cause: run `secureboot sign`. |
| `Secure Boot refused \EFI\Dukovo\b\startup.efi: its signature is not one this computer trusts, or the file was changed` | The firmware refused that startup image: its signature is not one `db` trusts, or the file was changed after it was signed. The words in parentheses at the end are the firmware's own (`Access Denied` or `Security Violation`). The other slot starts next. With your own keys, run `secureboot sign` if you changed a boot program. If you changed nothing, report it ([Reporting a problem](reporting-a-problem.md)). |
| `revoked: this version's startup image has a known flaw` | A later release raised the lowest version of the startup image's stub that the computer starts, and this slot's image is older. The other slot starts next. Stage the newest release, which has a newer image ([Updates](updates.md)). |
| `refused: this startup image's .sbat section cannot be read, which Secure Boot needs` | The image carries no readable record of its stub's version. Update, or turn Secure Boot off to start it. |
| `secureboot enroll` says the firmware is not in setup mode | It holds a platform key. Clear it in the firmware's menu, as the table of makers above says, and run the command again. Installing and running with Secure Boot off is fine. |
| `secureboot enroll` says the firmware is in audit mode | Enrolling now would put the firmware in deployed mode, which some firmware never leaves. Leave audit mode in the firmware's menu first. |
| `secureboot enroll own` says to run `secureboot sign` first | A boot program is not signed with your database key. Run `secureboot sign`, then `enroll own` again. |
| `status` says *firmware's keys only* | `db` does not hold Dukovo's certificate, so Dukovo cannot start with Secure Boot on. Put the firmware in setup mode and enroll. |
| `status` says no Microsoft key is in `db` | Windows and many graphics cards' option ROMs will not start. `secureboot enroll dukovo` offers to add Microsoft's certificates when the firmware is in setup mode, and `--keep-microsoft` keeps them with your own keys. |
| Windows or a graphics card stopped working after enrolling | The firmware lacks the certificate that vouches for it. Turn Secure Boot off to use it, then enroll again with Microsoft's certificates. |
| An update is held until it is signed | You enrolled your own keys without `--keep-dukovo`. Run `secureboot sign`, which asks for your passphrase and offers it. |
| `Lockdown: ignored the flag ...` in the kernel's log | The flag weakens the kernel under Secure Boot. Take it out of the start options, or turn Secure Boot off if you need it. |
| `Start options cannot be changed while Secure Boot is on` | The boot manager's editor is shut under Secure Boot, so that a keyboard cannot add a flag. The machine's own flags are set with `boot-setup settings --cmdline` (boot-setup(8)); lockdown still ignores the refused ones. |
| A driver service did not start: `Secure Boot is on: only the system's own drivers may drive a card` | A service whose file names PCI cards is not one of the system's. Under lockdown only a program under `/system` that no account runs gets a card. Turn Secure Boot off to use it. |
| `secureboot update-dbx` refuses because a boot program is named by the list | Applying it would stop that program. Replace the file with a signed one (an update, or `secureboot sign`) and run it again. |
| `secureboot add-microsoft-2023` refuses because `KEK` does not hold Microsoft Corporation KEK CA 2011 | The updates are signed by that key, so the firmware would refuse them. Nothing is changed. |
| You forgot the passphrase of your own keys | The keys cannot be decrypted. Clear the platform key in the firmware's menu, which puts the computer in setup mode, and enroll Dukovo's certificate. |

A computer that never started Dukovo with Secure Boot on is no worse for
having it off: the system, its updates and Rescue work as before, and
only the firmware's check and the kernel's lockdown are missing.
