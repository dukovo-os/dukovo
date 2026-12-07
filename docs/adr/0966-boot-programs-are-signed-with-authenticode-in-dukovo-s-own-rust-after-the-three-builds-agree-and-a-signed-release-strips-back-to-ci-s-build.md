<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0966. Boot programs are signed with Authenticode in Dukovo's own Rust, after the three builds agree, and a signed release strips back to CI's build

- Status: Accepted
- Date: 2026-12-04

## Context

The firmware checks a program's Authenticode signature, a PKCS #7 signed
data in the certificate table at the end of a PE file, against its `db`
before it starts the program. Four files of every release are such
programs: the boot manager, the slot's startup image, Rescue's startup
image and the memory test (ADR 0960, 0961). Something has to sign them,
and the signature has to come from the YubiKeys (ADR 0965), which a
release's build cannot reach.

Dukovo's releases are reproducible: CI builds the release twice and the
maintainer a third time, and `ob release sign` signs only when the three
agree (ADR 0457). A signature must not break that, or hide a difference:
if signing could change a program in any way besides adding the
signature, a person who rebuilds the release could not tell a signed
release from a different one.

Every other build, a developer's, CI's and every boot test's, also has to
start with Secure Boot on in QEMU, or the boot tests would never run the
path that matters.

## Decision

- **A crate of Dukovo's own signs and checks.** `authenticode`, in the
  programs workspace beside its users, is written from Microsoft's
  published "Windows Authenticode Portable Executable Signature Format"
  and the UEFI specification's chapters on Secure Boot, with the standard
  library and `ring`, and forbids `unsafe`. `pe` has the image hash, the
  certificate table, `add_signature`, `strip` and `verify`; `pkcs7` the
  signed data; `esl` and `auth2` what the firmware's key variables hold
  and the signed writes that change them (ADR 0967); `cert` and `key`
  read certificates and sign with a key in a file. A `Signer` trait does
  the RSA PKCS #1 v1.5 operation, so that a file key, a YubiKey through
  the helper and the key a machine makes for itself sign through the same
  code. Host tests compare what it makes with `sbverify`, `osslsigncode`
  and `openssl`, which are tools of the tests and never part of a build,
  and the fuzz target `authenticode-parse` holds every reader to a result
  or an error.
- **A signature adds bytes and takes none away.** The image hash skips
  the optional header's `CheckSum`, the certificate table's entry among
  the data directories and the table itself, so a signature is added
  without changing what it signs. The file is signed only when its
  sections follow the headers and each other with no gap and its length
  is a multiple of 8, as `ob`'s programs are. The signature is added at
  the end, 8-byte aligned, and `CheckSum` stays as built, since firmware
  does not read it. A second signature goes beside the first, since the
  firmware takes any one that is trusted and not revoked; the owner's own
  key joins Dukovo's this way (ADR 0967). `strip` truncates at the table
  and clears its entry, and gives back the unsigned file to the byte.
- **A signature checks itself before it is returned.** `pkcs7::authenticode`
  checks the signature the `Signer` gave against the signer's
  certificate, so a YubiKey that signs with another key, or a helper that
  prints something else, never yields a signed file. There is no time
  stamp: firmware does not check time, and a time stamp authority would be
  a server every release depends on.
- **Four files are signed, and one list names them.**
  `system_release::secure_boot::SIGNED_BOOT_FILES` holds their paths in
  the release's list (`boot/dukovo/boot.efi`, `startup/dukovo.efi`,
  `startup/live.efi` and `startup/memtest`). `ob`, `ob release sign`,
  `secureboot sign` and the checks all read it.
- **Every build that is not the project's release signs with the test
  key.** `ob` signs the boot manager, the memory test and each startup
  image as it makes them, with the key and certificate in
  `tools/test-keys/secure-boot/` (ADR 0965). The boot manager and the
  memory test are signed as copies beside what cargo and the memory
  test's build wrote, so that the originals stay as built and the next
  build does not stack a second signature on them. PKCS #1 v1.5 has no
  randomness, so two builds of one commit stay the same bytes, and the
  reproducible builds still compare.
- **The project's release signs after the three builds agree.** In
  `ob release sign`, once `same_builds` has shown the three alike,
  system-release's `secure-boot sign` runs on the tree of the third
  build. For each of the four files it stops unless the file is the one
  the agreed list names, takes off the test signature, signs the bytes
  that are left in slot 94 of the YubiKey (one PIN, and a touch the
  YubiKey keeps for 15 seconds), and checks the signature against
  `releases/keys/secure-boot/ca.pem`. Nothing is written until all four
  are signed and checked, and then each is written beside the old file
  and moved over it. `ob` lists the tree again, as `system-signed.json`,
  and `offer` signs that list.
- **A release is reviewed as its build and held to that review once
  signed.** The guided release (ADR 0783) reviews with `ob release sign
  --preview`, which signs nothing: its plan is of the list the three
  builds agreed on, and it prints the line the signing of the boot
  programs starts with, which Dukovo Ops shows in its review. `--expect
  DIGEST` signs the boot programs, lists the tree again and offers
  that list, and system-release's `offer --expect DIGEST --list
  system.json` signs only when the offer, with the build's list in
  place of the signed one, has the reviewed digest, and the two lists
  differ in nothing but the four programs' hashes and sizes. So the
  review holds the signing to the same server, channel, advisories and
  build, and a signature can change nothing else. A signing that stops
  after the boot programs are signed needs a new review, since the
  reviewed build's programs are signed then.
- **Rescue's startup image is signed last, and changes by one hash.**
  Rescue's boot archive holds the release's files, the boot manager among
  them, and `live.efi` names the archive by SHA-256 (ADR 0961). Once the
  boot manager is signed the archive is another, so `live.efi` names the
  new archive, in its `.modules` section, before it is signed, and
  nothing else of it changes.
- **Anyone can check that a release is its commit's build.** `ob release
  verify-build VERSION` builds the checkout and has `system-release
  secure-boot verify-build` fetch the release as the update server
  serves it, check each signed file against the list and the CA, strip
  it, and compare it with the local build, `live.efi` made to name the
  archive as above. The two must differ in nothing but the four
  signatures. `ob release images` takes the install stick's and DVD's
  files from the signed release (`secure-boot fetch`), so it signs
  nothing, and `system-release medium` refuses a boot program that does
  not verify against the CA.

## Consequences

- A signed release's boot programs have the same bytes as CI's, less the
  signature, so "signed" never hides "different", and the release list
  records nothing new: what is stripped is computed, not stored.
- A signature changes a file's hash, so everything that names a boot
  program by hash is made after it or made again: the release list
  (listed again after signing) and `live.efi`'s name of Rescue's archive.
  A new file that names a signed boot program by hash must be added to
  that step.
- The YubiKey asks for one PIN and one touch for the four files. A touch
  that times out leaves the tree as it was.
- Under Secure Boot a startup image changed by one byte is refused by the
  firmware (`Access Denied` from OVMF, `Security Violation` from firmware
  that defers a refused image), the boot manager's could-not-start screen
  says that Secure Boot refused it, and the fall-back of ADR 0960 starts
  the other slot.
- Dukovo carries its own signer in the trusted path of every release, so
  its tests are the contract: the oracles run on CI and fail there when
  one of the tools is missing, and skip with a note on a developer's
  machine.
- The test key is public, so an image built with it starts on a machine
  that enrolled the test CA and on no other. A build that trusts the
  production root signs only through the YubiKeys.

## Alternatives considered

- **Sign with `sbsigntools` or `osslsigncode`.** Their signatures would
  sit in the trusted path of every release as programs Dukovo does not
  build or test, and `strip` giving back the exact bytes would depend on
  how each lays out the file. A signer of Dukovo's own is a small crate
  with oracle tests against both.
- **Sign in CI.** The keys would have to leave the YubiKeys.
- **Sign inside the builds.** CI's two builds cannot reach a YubiKey, so
  they would be unsigned and the maintainer's third signed, and the
  three would no longer be alike. Signing after they agree makes what the
  touch approves the thing that was compared.
- **Keep the signatures out of the release list.** The list names every
  file by its hash, and an update checks each file against it. A file
  that is not named is not checked.
- **A time stamp countersignature.** Firmware ignores it, and it would
  need a network service at signing time.
