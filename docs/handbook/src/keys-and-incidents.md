<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Keys and incidents

Whoever can sign a Dukovo release can run code on every Dukovo machine.
So the keys that sign are few, kept apart, and each one can be replaced
without the others. This chapter says where each key and account is,
what a thief could do with it, and what the maintainers do, step by
step, when one is lost or broken into. ADRs 0457, 0467, 0538, 0780 and
0782 are the decisions behind it.

The pages that follow are the runbooks:

- [A lost or stolen YubiKey](incident-yubikey.md)
- [A hacked update server or hosting account](incident-server.md)
- [A hacked GitHub account](incident-github.md)
- [When the maintainer is unavailable](incident-maintainer.md)

## The keys

| Key | Where it is | What it signs | What a thief could do with it |
| --- | --- | --- | --- |
| The release key, slot 95 of each YubiKey | Two YubiKeys, either signing alone: one at hand, one kept apart | The system releases' roots and targets: every release, channel move, withdrawal and advisory | With the PIN, and a way to serve machines, sign anything a machine installs. Without the PIN, nothing: three wrong PINs lock it |
| The catalog's key, slot 9c of the same YubiKeys | The same two | The catalog's roots and targets: every bundle | With the PIN, as for the release key, for apps |
| The Secure Boot CA, slot 93 of each YubiKey | The same two, the same key in both | The certificates of the YubiKeys' signing keys, and Dukovo's own updates of Secure Boot's db and dbx | With the PIN, certify a signing key that machines then start boot programs of, once they have enrolled the CA |
| The Secure Boot signing key, slot 94 of each YubiKey | One in each, made there | The boot programs of each release: the boot manager, the startup images and the memory test | With the PIN, sign a boot program that machines which enrolled Dukovo's certificate start |
| An age key on each YubiKey | The same two | Opens the security team's key, which security reports are sealed to (ADR 0531) | With the PIN and the team key's wrapped file, read security reports |
| The system releases' online key | The update server, a file only its jobs read (ADR 0782) | Snapshots, timestamps and rollouts | Keep old releases current, or hold and open the waves. Never add a release or a file |
| The catalog's online key | The update server, the same way | The catalog's snapshots, timestamps, rollouts and list of known flaws | As for the system's, for the catalog |

The public halves are in the source tree: `releases/keys/` and
`releases/metadata/` for the system's releases, `catalog/keys/` and
`catalog/metadata/` for the catalog. The first root's SHA-256 is in
`releases/README.md`; it is how anyone checks the root an install
trusts.

## A Secure Boot signing key is lost

The signing key of a YubiKey, slot 94, is gone with the YubiKey, or is
known to be misused. Machines that enrolled Dukovo's Secure Boot
certificate start what the CA's certificates vouch for, so a lost key is
revoked on them through their dbx, the list of what they refuse. `LOST`
is the YubiKey's serial number, `KEPT` that of the one left, and `NEW`
that of a new one.

1. Take its certificate out of the checkout and keep it for step 3:
   `cp releases/keys/secure-boot/yubikey-LOST.pem /tmp/` and
   `git rm releases/keys/secure-boot/yubikey-LOST.pem`.
2. With a new YubiKey set up (the last step of [A lost or stolen
   YubiKey](incident-yubikey.md)), make its signing key and have the
   YubiKey that is left certify it. The new YubiKey holds no CA, and
   needs none:

   ```
   tools/yubikey-piv.py secure-boot-key NEW > /tmp/new-public.pem
   tools/yubikey-piv.py certify KEPT \
       --subject "Dukovo Secure Boot signing (YubiKey NEW)" \
       < /tmp/new-public.pem > releases/keys/secure-boot/yubikey-NEW.pem
   ```

   Then check the certificates: `target/programs-host/debug/system-release
   secure-boot check-keys --yubikey-helper tools/yubikey-piv.py --dir
   releases/keys/secure-boot`. Without a new YubiKey, skip this step:
   the one left signs alone.
3. Make the dbx update that revokes the lost key, signed by the CA in
   the YubiKey that is left:

   ```
   target/programs-host/debug/system-release secure-boot update \
       --var dbx --add-cert /tmp/yubikey-LOST.pem --out dbx-LOST.auth \
       --yubikey-helper tools/yubikey-piv.py --serial KEPT \
       --keys releases/keys/secure-boot
   ```

   The update goes out with the next release, under
   `/system/boot/secure-boot/updates/`, where machines that enrolled
   Dukovo's certificate apply it.
4. Sign a new release as [releases/README.md](https://github.com/dukovo-os/dukovo/blob/main/releases/README.md)
   says, with the YubiKey that is left, so that the newest release's
   boot programs are not signed by the lost key, and say in its release
   notes that a signing key was replaced. Boot programs of older
   releases the lost key signed start on machines until they apply the
   update.
5. Commit `releases/keys/secure-boot/` in a pull request.

## The Secure Boot CA is lost

Both YubiKeys are lost, or their slot 93 was reset: nothing is left that
can certify a signing key or sign a db or dbx update. The signing keys in
slot 94 may still sign, but a CA that cannot certify cannot replace one.
Treat it as a new start for Secure Boot:

1. With two YubiKeys at hand, and the old certificates taken out of the
   tree, run the ceremony again, writing over slots 93 and 94:

   ```
   git rm -r releases/keys/secure-boot
   ./ob release key secure-boot --replace
   ```

   and keep the SHA-256 of the new CA certificate it prints.
2. Sign a new release, whose boot programs the new signing keys sign.
3. Machines that enrolled the old CA's certificate do not start it.
   They enroll the new certificate again, in firmware setup mode. Say so in
   the release notes of the release before the one that changes the
   keys, and in the one that does.
4. Machines that never enrolled Dukovo's certificate, with Secure Boot
   off or with Microsoft's keys only, start every release as before.

Keep the old CA's certificate out of any db of a machine you manage once
the new one is enrolled: remove it in firmware setup.

## The accounts

| Account | What it holds | What a thief could do with it |
| --- | --- | --- |
| GitHub, the `dukovo-os` organization | The source, CI, the website's source, the private security reports | Change code, CI and the website, and read reports. Not sign a release, but what they change goes into the next one signed, unless it is found first |
| The hosting account (DigitalOcean) | The update server's machine, dukovo.org's DNS, and the website | All the server holds, point updates.dukovo.org anywhere, and change the website |
| The update server's login (`$OB_UPDATE_SSH`) | Deploys, and `elevate` on the server | All the server holds |
| Where the domain is registered | dukovo.org itself | Move the domain, and with it every name |

Keep two-factor sign-in on each, with its recovery codes kept apart
from the computer that signs in.

## Who may act

The maintainers in [GOVERNANCE.md](https://github.com/dukovo-os/dukovo/blob/main/GOVERNANCE.md)
may follow any of these pages. While there is one maintainer, the person
they name in writing may act for them when they are unavailable, as
[When the maintainer is unavailable](incident-maintainer.md) says; no one
else. A message that claims to come from a maintainer and asks for a
key, a PIN, a recovery code or an account is not one until they confirm
it in person, or through a channel agreed on before.

## What always holds

- No key that signs a release is ever on a server or in CI. A machine
  installs only what the release keys signed, and checks each file
  against the SHA-256 the signed list gives.
- A machine takes a new root only when the root it trusts signs it, so a
  key dropped from a root signs nothing that machine takes again.
- Every release signed on a YubiKey, and every install image's
  checksums, is also recorded in Sigstore's Rekor log, so that a release
  signed in secret stands out (ADRs 0778 and 0779).

## Checking what is served

`./ob updates status` reads the catalog and the system's releases as a
new computer does, from the first roots in the source tree, and says
when each signature runs out and what needs a maintainer. `./ob release
check` and `./ob catalog check` read each in full. Run them at the end
of every runbook, and whenever something looks wrong.
