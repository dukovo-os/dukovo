<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0965. Dukovo's Secure Boot keys: a CA on both YubiKeys and a signing key on each

- Status: Accepted
- Date: 2026-12-04

## Context

With Secure Boot on, the firmware starts a program only when a
certificate in its `db` vouches for the program's signature, so release
1.2 needs keys that sign Dukovo's boot programs (ADR 0966) and
certificates that a machine can enroll (ADR 0967). The project already
signs on two YubiKeys: slot 9c holds the catalog's key (ADR 0381) and
slot 95 the system releases' (ADR 0538), both ECDSA P-256, and
`tools/yubikey-piv.py` is the only code that speaks to a YubiKey (ADR
0538). Those keys cannot sign boot programs. The UEFI specification
makes ECDSA and keys larger than 2048 bits optional, and RSA-2048 with
SHA-256 is the one kind every firmware can be counted on to check, so
Secure Boot needs RSA keys of its own. Keeping them apart from the
repositories' keys also keeps a signature made for one purpose from being
taken for another's, as ADR 0538 does for the two repositories.

Two properties decide the design. A machine that enrolled Dukovo's
certificate holds it in `db` for as long as it runs Dukovo, and asking
every owner to enroll again whenever a YubiKey is lost is not acceptable.
And a boot program is signed at the end of every release, four files at
once, on a person's touch.

## Decision

- **Dukovo Secure Boot CA.** One RSA-2048 key in slot 93 of both
  YubiKeys, with the PIN asked for every signature and a touch for every
  signature. Its certificate is self-signed, named `CN=Dukovo Secure Boot
  CA 2026, O=Dukovo`, signed with SHA-256, valid from 2026-12-01 to
  2046-11-30. It is a CA with a path length of 0 (basic constraints,
  critical) whose key usage is certificate signing and CRL signing
  (critical), and it carries a subject key identifier. A path length of
  0 means that it certifies signing keys and nothing below them.
- **Signing key.** Each YubiKey makes its own RSA-2048 key in slot 94 and
  the key never leaves it. The PIN is asked once a session, and a touch
  is asked and then kept for 15 seconds, so that one touch signs the
  release's boot programs together. Its certificate is signed by the CA,
  named `CN=Dukovo Secure Boot signing (YubiKey SERIAL), O=Dukovo`, valid
  as the CA is, with basic constraints marking it not a CA (critical), the
  key usage digital signature (critical), the extended key usage code
  signing, an authority key identifier that is the CA's and a subject key
  identifier. Its serial number is 16 random bytes.
- **The CA is made once, in the ceremony, and put into both YubiKeys.**
  `ob release key secure-boot` runs `tools/yubikey-piv.py`'s
  `secure-boot-ca`, which makes the key in its own memory on the signing
  computer, imports it into slot 93 of each YubiKey, has each prove the
  import by signing a message that the certificate verifies, and drops
  the key. This is the one moment a Dukovo key exists outside a YubiKey:
  seconds, in the memory of the helper, never in a file. `public` checks
  each key came to its slot as the slot's keys do: it says that slot 93's
  was imported in the ceremony and refuses one that was made on the
  YubiKey, and it refuses a slot 94 key that was imported.
- **Why the CA is in both.** A signing key must be certifiable for a new
  YubiKey after either one is lost, or every machine that enrolled
  Dukovo's certificate would have to enroll a new one. With the CA in
  both, the YubiKey that is left certifies the new one's key, and the one
  certificate in `db` stays good for the CA's life.
- **The CA is also Dukovo's KEK entry.** `secureboot enroll dukovo` puts
  the CA's certificate in `KEK` as well as `db` (ADR 0967), so a `db` or
  `dbx` update that slot 93 signed applies on those machines: the way to
  revoke a signing key that was lost or misused, by adding its
  certificate to `dbx` (`system-release secure-boot update`, ADR 0966).
  One key in two roles is a choice. Microsoft keeps its KEK and its UEFI
  authority apart, but this CA signs only certificates and such updates,
  rarely, and always by the same two YubiKeys, so a second key would need
  a second enrollment and would change who can use it for nothing.
- **Touch is cached on slot 94 and always on slot 93.** The CA signs
  rarely and its use is always a decision. The signing key signs four
  boot programs for each release (the boot manager, the slot's startup
  image, Rescue's startup image and the memory test), and a touch for
  each would be four.
- **The certificates are in the source tree** under
  `releases/keys/secure-boot/`: `ca.pem` and `ca.der` (the form
  firmware menus take) and `yubikey-SERIAL.pem` for each YubiKey. A
  release carries the CA's certificate at
  `/system/boot/secure-boot/dukovo-ca.der`, which `secureboot enroll
  dukovo` writes to `db` and `secureboot status` compares `db` with. Every
  build that does not trust the project's production root carries the
  test CA instead, `tools/test-keys/secure-boot/ca.der`: a CA and a
  signing key that the tree holds, public, that nothing but test machines
  trusts, so that CI and the boot tests start images with Secure Boot on
  in QEMU.
- **The helper has two new kinds of slot.** `tools/yubikey-piv.py` takes
  slots 93 and 94 beside 9c and 95, signs with RSA PKCS #1 v1.5 over
  SHA-256 in them, and gains `secure-boot-ca`, `secure-boot-key` and
  `certify`, so that the one program that speaks to a YubiKey still does,
  and `yubikey.rs` in system-release signs through it as it did.
  `system-release secure-boot check-keys` checks each certificate against
  the CA and, with the helper, against the key in its slot, and prints the
  CA certificate's SHA-256, which the runbook records.
- **The ceremony** is `ob release key secure-boot` with both YubiKeys
  plugged in: the CA is made and imported, then each YubiKey makes its
  signing key and the other's slot 93 certifies it, then `check-keys`
  runs. It refuses when `ca.pem` exists. `releases/README.md` is the
  runbook, and the handbook's "Keys and incidents" chapter says what to
  do when a signing key or the CA is lost.

## Consequences

- A signing key is replaced without a new enrollment: the YubiKey that is
  left certifies the new one's key, and a `dbx` update signed by slot 93
  revokes the lost one, which machines that enrolled Dukovo's certificate
  apply with `secureboot update-dbx`. A boot program the lost key signed
  before then still starts on a machine that has not applied the update.
- A lost CA cannot certify or revoke. The ceremony runs again with a new
  CA, and every machine that enrolled the old certificate enrolls the new
  one in firmware setup mode. The release notes say so. Machines that
  never enrolled Dukovo's certificate start as before.
- Two YubiKeys that hold the CA are two places it can be stolen from, and
  the CA's key exists once in the memory of the signing computer. The PIN
  and a touch for every use, and the three wrong PINs that lock a
  YubiKey, are what stand in the way of a thief; the handbook's table of
  keys says what one could do with each.
- A signature of slot 94 vouches for a boot program on every machine that
  enrolled the CA. The release's three builds must agree before it signs
  (ADR 0966), so that what the touch approves is the build anyone can
  reproduce.
- The CA's certificate is valid until 2046-11-30. The firmware does not
  check a certificate's dates, so nothing stops on that day; the date is
  the certificate's own limit.
- Slots 93 and 94 are among the retired slots that age-plugin-yubikey
  fills from 82 upward (ADR 0538). The ceremony and `secure-boot-key`
  refuse a slot that holds a key unless told to replace it, so neither
  writes over a key that is there.
- A YubiKey needs firmware 5.3 or later: the helper reads each slot's
  metadata to tell a key made on the YubiKey from an imported one, and
  older firmware cannot say.

## Alternatives considered

- **Sign boot programs with the slot 95 or 9c keys.** They are P-256,
  which not every firmware checks, and a signature of the repositories'
  keys would vouch for boot programs.
- **Make the CA on one YubiKey.** A lost YubiKey would take the CA with
  it, and every machine would have to enroll a new certificate.
- **Enroll the signing keys' certificates in `db` instead of the CA's.**
  A new YubiKey would need a new enrollment on every machine, and the
  list of keys `db` holds would grow with every one.
- **A CA key that lives on a file, offline.** A file is copied; two
  YubiKeys with the PIN and a touch are the two places a key is kept for
  the catalog and the releases already.
- **A separate key for `KEK`.** It would be a second key on the same two
  YubiKeys, enrolled separately, for the same people.
