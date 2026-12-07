<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0967. Secure Boot starts with Dukovo's certificate in db or with the owner's own keys

- Status: Accepted
- Date: 2026-12-04

## Context

The firmware starts Dukovo's signed boot programs (ADR 0966) only when a
certificate in its `db` vouches for the signature. A PC ships with
Microsoft's certificates and its maker's, not Dukovo's, and Dukovo has
no Microsoft-signed shim yet (`docs/deferred.md`, ADR 0960). Until it
has, the owner puts a key in the firmware, on their own machine, and the
firmware's rules decide how:

- The firmware keeps four variables of keys. `PK`, the platform key, is
  the machine's owner. `KEK` holds the keys that may change `db` and
  `dbx`. `db` holds the certificates and hashes of what it starts, and
  `dbx` those it refuses, which win over `db`.
- A firmware with no `PK` is in setup mode, where it takes any write and
  checks no signature. With one it is in user mode, where a change to
  `KEK`, `db` or `dbx` is taken only when a key it holds signed the
  change, and a change to `PK` only when the current `PK` signed it. The
  firmware's own menu takes `PK` away and so returns it to setup mode.
- Windows, graphics cards' option ROMs and other systems' loaders are
  signed by Microsoft's authorities, so a `db` that lost them starts
  none of those.

Dukovo's kernel can write these variables since ADR 0968, only as signed
writes, so the firmware decides every one. What is left is what the
people who run Dukovo do with it, and what they can recover from.

## Decision

`secureboot` (secureboot(8), in systools) reads the firmware's variables
and writes them through the platform capability, root alone for anything
that changes, anyone for `status`. Every write is read back, and a
refusal says why and that nothing was changed.

- **Two ways to start with Secure Boot on.** *Dukovo's certificate in
  `db`*: `secureboot enroll dukovo`. *The owner's own keys*:
  `secureboot keys create`, `secureboot sign`, `secureboot enroll own`.
  `secureboot enroll file CERT` is the first with another certificate,
  for an owner who signs with a company's CA. A machine with neither
  starts only what its own keys vouch for, which is not Dukovo.
- **`enroll dukovo` needs setup mode and ends it.** If the firmware is
  not in setup mode it refuses and says how to get there, with the menu
  each of Dell, Lenovo and HP gives (`secureboot/words.rs`), and that
  installing with Secure Boot off is fine. It writes four variables in
  this order, each read back: `db` gets Dukovo's CA
  (`/system/boot/secure-boot/dukovo-ca.der`, ADR 0965); `KEK` gets it too,
  so that Dukovo's signed updates of `db` and `dbx` apply; `dbx`, when it
  is empty, gets Dukovo's copy of the revocation list, so that a firmware
  reset does not leave known-bad loaders trusted; and last `PK` gets a
  new RSA-2048 certificate made on the machine, named `Dukovo machine key
  DATE`, signed by its own key, whose private half is dropped. Writing
  `PK` is what ends setup mode, and after it the other writes would need
  the `KEK`'s signature, so it is last. In setup mode the other three are
  appended without a signature; the `PK` write is signed by the key it
  names, as the firmware requires. A failure before `PK` leaves the
  machine in setup mode with what was written, `status` shows it, and a
  second `enroll` skips each certificate already there and completes the
  rest. Nobody holds the machine's `PK`: the firmware's menu, which every
  machine has, is how an owner takes it back.
- **Microsoft's certificates stay, or are put back.** `enroll` checks that
  `db` holds one of Microsoft's UEFI authorities (2011 or 2023) and one
  of Windows' (Windows Production PCA 2011 or Windows UEFI CA 2023). When a
  group is missing, as after the firmware's "delete all keys", it says
  what the group starts and that without it graphics cards' option ROMs
  and Windows may not start, and offers to add Microsoft's `db` and `KEK`
  certificates, with yes the default. `--microsoft` answers yes and
  `--no-microsoft` no. A machine that has them is left as it is, so that
  Windows still starts from it.
- **`dbx` is applied only where it stops nothing.** A revocation list
  names programs by hash and by certificate, and one that names the
  loader a machine starts would stop the machine. `enroll` and
  `secureboot update-dbx` read each boot program of every EFI system
  partition (the boot manager at both paths, each slot's startup image
  and memory test, Rescue's startup image and the Windows Boot Manager
  where there is one), and leave the list out, saying which program names
  it, when it would stop one. `update-dbx` never runs by itself.
- **The owner's own keys.** `keys create` makes the owner's `PK`, `KEK` and
  `db` keys, RSA-2048 with self-signed certificates named `HOSTNAME Secure
  Boot PK DATE` (and `KEK`, `db`), and keeps them in
  `/system/state/secureboot/`, which only root reads: the certificates as
  PEM, and each private key encrypted with the `age` format under one
  passphrase, asked twice, at a fixed scrypt cost of 2^18 (256 MiB of
  memory, about half a second): age's own cost is timed on the machine
  and asks 1 GiB or more on a fast one. It never overwrites a key. `sign` asks for the
  passphrase and adds the owner's `db` signature beside Dukovo's on each
  boot program of every EFI system partition, as a second signature
  (ADR 0966), and checks each against `db`'s certificate; it signs
  `EFI/BOOT/BOOTX64.EFI` only when that file is Dukovo's boot manager. `enroll
  own` refuses until every one of those programs verifies against the
  owner's `db` certificate, since a `db` that holds no certificate for
  what is on disk is a machine that does not start. It writes `db`, `KEK`
  and `PK` as signed writes, `db` by the `KEK` key, `KEK` by the `PK` key
  and `PK` by itself, and the firmware then holds the owner's keys.
  `--passphrase-file` reads the passphrase from a file that only root may
  read, for tests and automation.
- **What stays in `db` and `KEK` is the owner's choice.** `--keep-dukovo`
  keeps Dukovo's CA beside the owner's certificate, so that Dukovo's
  signature still starts a program; `--keep-microsoft` keeps what the
  firmware holds and adds Microsoft's where it is missing. Without
  `--keep-microsoft` the two variables hold the owner's certificates
  alone, and Windows and graphics cards' option ROMs do not start; the
  command says so before it asks.
- **Without `--keep-dukovo`, updates wait for the owner.** The firmware
  then starts only programs the owner signed, and the system writes
  boot programs signed by Dukovo alone: a staged update's slot folder, a
  newer boot manager, a newer Rescue. `secureboot enroll own` leaves a
  note in `/system/state/secureboot/` that says which way it was done,
  and while the note says Dukovo's signature alone does not start a
  program, each of those writers holds what it would write and says how to
  release it. `sysupdate stage` writes the spare slot's folder and
  does not offer the slot until `secureboot sign` has added the owner's
  signature, and then offers it; `sysupdate status` and a notification
  say so. The recommended form for an owner who wants automatic updates
  is `--keep-dukovo`, which the prompt says.
- **Microsoft's 2023 certificates and the revocation list are the
  owner's to apply.** Microsoft publishes signed updates that add its
  2023 authorities to `db`. `secureboot add-microsoft-2023` appends Windows UEFI CA 2023, Microsoft UEFI CA 2023
  and Microsoft Option ROM UEFI CA 2023, those `db` lacks, using the
  updates Microsoft signed with its KEK CA 2011. It refuses unless `KEK`
  holds that certificate, says what it adds, asks, appends and reads `db`
  back. It never runs by itself. `status` says whether Microsoft UEFI CA
  2023 is in `db`.
- **Dukovo carries Microsoft's public objects under their license.** A
  release carries, in `/system/boot/secure-boot/microsoft/`, Microsoft's
  public certificates (the KEK and `db` authorities) and its signed
  updates (the three 2023 authorities for `db`, and the revocation list
  of `dbx` for x64), from Microsoft's `secureboot_objects` repository at
  one pinned commit. The repository's license is BSD-2-Clause-Patent,
  whose first condition asks that a redistribution keep its notice, and
  the repository's `License.txt` travels with the files. `ob` fetches the
  repository at the commit, checks each file against a SHA-256 pinned in
  `tools/xtask/src/secure_boot_objects.rs`, as it does for a port's
  source, and refuses a file that differs. The source tree holds none of
  the files, so `LICENSES/` and `REUSE.toml` have no entry for them; the
  release's `manifest.json` names the repository, the commit and each
  file's SHA-256, which `secureboot` checks again before it writes the
  file.
- **Dukovo's own updates are carried the same way.** An update of `db` or
  `dbx` signed by the CA (ADR 0965, `system-release secure-boot update`)
  goes in a release under `/system/boot/secure-boot/updates/`, and
  `secureboot update-dbx` applies it. It is how a lost signing key is
  revoked on machines that enrolled the CA.
- **`status` says what is true.** `secureboot status` shows the firmware's
  state, who signed the boot manager that started the system, the way
  the machine starts (Dukovo's certificate in `db`, the owner's own keys,
  the firmware's keys only, or setup mode), each variable's certificates
  by name and its other entries by count, the newest revocation list
  `dbx` holds whole, whether Microsoft UEFI CA 2023 is in `db`, and the
  kernel's lockdown. `--json` gives the same facts to the web console.
- **The installer offers it.** On a machine whose firmware is in setup
  mode, the installer's Disk step offers "Turn on Secure Boot with
  Dukovo's certificate", off by default, and runs `secureboot enroll
  dukovo --microsoft --yes` after the install and before the restart. A
  failure does not fail the install: the system starts with Secure Boot
  off. When the stick started with Secure Boot on, nothing changes.
- **Cloud images carry the keys in the form the cloud takes.** `ob image
  --cloud` writes a folder `secure-boot/` beside the image: for Google
  Cloud, `pk.der` (Dukovo's CA as the platform key, so only Dukovo, with a
  YubiKey, changes the keys of a machine made from the image),
  `kek-dukovo.der`, `kek-microsoft-2011.der`, `kek-microsoft-2023.der`,
  `db-dukovo.der`, `dbx.bin` and `gcloud.txt`, the `gcloud compute images
  create` line that names them; for AWS, the same keys as the signature
  lists the variables hold (`pk.esl`, `kek.esl`, `db.esl`, with
  `dbx.bin`) and `aws.txt`. AWS takes the four variables in one blob,
  `aws ec2 register-image --uefi-data`, and documents how to make it with
  its own tool, `uefivars.py` of python-uefivars, not how the blob is laid
  out; `aws.txt` gives that tool's command and then `register-image`, so
  `ob` writes no blob it could not check against what AWS reads. Each
  cloud replaces its default keys with the ones given, so the image
  starts with Dukovo's certificate and nothing else needs enrolling. `ob`
  uploads nothing. The keys come from the system tree the image was made
  from, not from the checkout, so that the folder matches what the image
  starts.

## Consequences

- A machine with Secure Boot on starts Dukovo and, with Microsoft's keys
  kept, Windows too. A machine whose owner deleted every key can be put
  back by `enroll dukovo --microsoft`.
- Dukovo adds a root-only program that writes a machine's keys, and the
  kernel's allow-list lets it (ADR 0968). Every write is signed or made
  in setup mode, so a program running as root cannot change the keys of
  a machine in user mode without a key that the firmware holds: the
  owner's keys are encrypted at rest, and the machine's own `PK` has no
  private half.
- Machines with the owner's own keys and no `--keep-dukovo` hold updates
  until the owner signs them with a passphrase, once for each update,
  until the TPM can seal the key (`docs/deferred.md`).
- An enrollment is undone in the firmware's own menu: clearing `PK`
  returns the firmware to setup mode, and `secureboot status` says what
  it holds.
- What only real machines confirm is each maker's behavior: a firmware
  that keeps its Secure Boot switch off after `PK` is set, one that takes
  writes in setup mode differently, option ROMs of a graphics card with
  Microsoft's `db` kept, and Windows after `enroll dukovo`. The boot tests
  `secure-boot` and `secure-boot-own-keys` run the commands on OVMF.
- Microsoft's objects are carried at the pinned commit. A newer revocation
  list or update means a new commit and new hashes in the same file.

## Alternatives considered

- **A Microsoft-signed shim.** It would start Dukovo on a PC with
  Microsoft's keys alone, without enrolling anything. The certificate
  costs more than Dukovo's use justifies now, and the boot manager is
  ready for it (ADR 0960).
- **Keep the machine key and sign later updates of `db` with it.** The
  key would have to live on the machine, where the root account can use
  it, which is the problem the firmware's check is meant to answer.
- **Leave the owner to enroll keys with another system's tool.** Dukovo
  has none. The order of the writes, the read-back and the owner's
  signature on every boot program, which updates need, belong with the
  code that writes the boot programs.
- **Write Microsoft's certificates from Dukovo's update server.** The
  files are public and signed, and the release can carry them under their
  license, so a machine needs no network to enroll.
