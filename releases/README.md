<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The system releases' public keys and first root

The public half of the system's release repository is kept here (ADRs
0457, 0466, 0467 and 0538):

- `keys/online.json`: the update server's online key for the system's
  releases, which signs their snapshot and timestamp. `./ob release
  server setup` writes it the first time it sets the server up; its
  secret half never leaves the server.
- `keys/yubikey-SERIAL.json`: the public half of the release key in slot
  95 of each of the two YubiKeys, which `./ob release key yubikey` writes,
  and `keys/yubikey-SERIAL.pem`, the same key alone in PEM, which checks
  the signature of an install image's checksums with `openssl`. Slot 9c
  of the same YubiKeys holds the catalog's key; the two are kept apart so
  that nothing signed for one repository is taken by the other.
- `keys/secure-boot/`: the certificates of the keys that sign the boot
  programs for Secure Boot, which `./ob release key secure-boot` writes
  (below): `ca.pem` and `ca.der`, the Secure Boot CA's certificate, and
  `yubikey-SERIAL.pem`, the certificate of each YubiKey's signing key,
  which the CA signed. No private key of these is kept anywhere but in a
  YubiKey.
- `metadata/1.root.json`: the first root of the releases the update
  server serves, signed on both YubiKeys in the key ceremony. `./ob
  release deploy` deploys only a repository that starts from it. Each
  root after it is `metadata/N.root.json`, which `./ob release root`
  signs (below).

The ceremony signed the first root on 2026-11-17; its SHA-256 is
`b9b2421ef1cd9f67d376547970bac6dcecd1c85f83a333559ebfb8d6c9345e14`.
`./ob release sign` signs the project's releases on the YubiKeys, and
`./ob release images` makes their install stick and ISO (below). Every
other image a machine builds, with `./ob image` or for the tests, holds
a release signed with that machine's own keys in `.cache/release-keys`,
and nothing those keys sign is deployed.

`stand-in-root.json` is a root made once with `system-release keys`,
whose secret keys were deleted when it was made, so that no one can sign
for it and nothing that trusts it can be updated. `./ob release build`
puts it in the tree it builds, until `metadata/1.root.json` exists and is
used in its place: a tree that held a build machine's own root would differ
from the same tree built on another machine (ADR 0535). Nothing that is
shipped trusts it.

## The key ceremony

Once, on the maintainer's computer running Linux Mint, Debian or Ubuntu,
with the two YubiKeys that already hold the catalog's keys
(`catalog/README.md`). It takes about fifteen minutes. Nothing secret is
typed anywhere but the YubiKeys' own prompts, and no secret half leaves a
YubiKey.

1. Set up the server's key for the system's releases, if
   `keys/online.json` is not here yet: `./ob release server setup`. It
   asks for your password on the server, and writes `keys/online.json`.
2. With one YubiKey plugged in, check that slot 95 is free: `ykman piv
   keys info 95` must fail, saying the slot holds no key. (`ykman piv
   info` is no help here: it lists only slots that hold a certificate,
   and none of these keys has one.)
3. Make the release key on it, so that its secret half never leaves it,
   asking for the PIN once a session and a touch for every signature:
   `ykman piv keys generate --algorithm ECCP256 --pin-policy ONCE
   --touch-policy ALWAYS 95 -`. It asks for the PIN, which unlocks the
   management key the YubiKey keeps behind it.
4. `./ob release key yubikey`. It adds `keys/yubikey-SERIAL.json`.
5. Unplug it, and do steps 2 to 4 with the other YubiKey.
6. Plug both in, and run `./ob release root`. It signs root version 1
   with each, a PIN and a touch for each, writes `metadata/1.root.json`,
   and prints the root's SHA-256 last.
7. Commit `keys/` and `metadata/`. Keep the SHA-256 it printed: it is
   the root's fingerprint, by which anyone can check the root an
   install trusts (ADR 0457).
8. The second YubiKey goes back to its safe place; either one alone
   signs from then on.

The root is good for a year: sign the next one at ten months, as
*Signing the next root* says. A touch
that times out fails with `SW=0x6982`; run the step again. Touching the
wrong YubiKey types a one-time code into the terminal instead of
signing; clear the line and touch the one that asked.

## The Secure Boot ceremony

Once, on the same computer, with the same two YubiKeys, before the first
release whose boot programs are signed. The keys are RSA 2048 because
firmware reads no other (`system-release(8)`, *secure-boot*). Slot 93 of
each YubiKey holds the Secure Boot CA, whose key was made on the
computer, put into both, and thrown away; slot 94 holds that YubiKey's
own signing key, made on the YubiKey, which asks for its PIN once a
session and a touch for each signature, cached for fifteen seconds.
It takes about ten minutes: each YubiKey asks for its PIN for each
step that uses it, and for a touch for each key made and certified.

1. Check that slots 93 and 94 are free on both: `ykman piv keys info 93`
   and `94` must fail, saying the slot holds no key.
2. Plug both YubiKeys in and run `./ob release key secure-boot`. It
   refuses when `keys/secure-boot/ca.pem` is there. It prints each step
   before it runs it:
   1. the CA is made, put into slot 93 of both YubiKeys, and each proves
      it holds it by signing, which `keys/secure-boot/ca.pem` and
      `ca.der` keep;
   2. for each YubiKey, its signing key is made in slot 94 and its
      certificate is signed by the other YubiKey's slot 93, into
      `keys/secure-boot/yubikey-SERIAL.pem`;
   3. `system-release secure-boot check-keys` checks the certificates:
      each chains to the CA and has the extensions firmware needs, and
      each slot 94's public key is the one its certificate names;
   4. the certificates are proposed to main in a pull request, with
      auto-merge on, as `./ob catalog pr` proposes a signing; its
      address is the last line. It needs `gh` signed in, which it checks
      before the CA is made.
3. Keep the CA certificate's SHA-256 it prints: it is how anyone checks
   the CA a machine enrolled. Dukovo Ops shows it with a button that
   copies it.
4. If the pull request could not be opened, `./ob release key
   secure-boot pr` opens it.
5. If it stops after the CA is made and before the certificates are
   checked, `ca.pem` is there and it refuses to run again. The CA is in
   both YubiKeys, so finish by hand with `tools/yubikey-piv.py`, as the
   ceremony ran it: `secure-boot-key SERIAL`, then `certify
   OTHER_SERIAL --subject "Dukovo Secure Boot signing (YubiKey SERIAL)"`
   with the key on the standard input, into `yubikey-SERIAL.pem`, then
   `system-release secure-boot check-keys --yubikey-helper
   tools/yubikey-piv.py --dir releases/keys/secure-boot`, and last
   `./ob release key secure-boot pr`.

## Building a release twice

`./ob release build` builds the system as the commit makes it and prints
the SHA-256 of its release list, unsigned; CI's `reproducible.yml` runs it
twice in different places and compares (ADR 0535), and `ob release sign`
compares its own third build with the last line it printed (ADR 0457).
Two builds of one commit make the same list, so the keys sign it only
when they do.

## Signing a release

On the maintainer's computer, with one YubiKey, from a checkout of the
commit the release is built from, once the version is bumped and the
commit has merged (ADR 0778). It takes about as long as `./ob build`,
and `gh` must be signed in.

1. Check on GitHub that the commit has its gates: `CI passed`; a run of
   the reproducible workflow, whose builds are kept for seven days; and a
   full run of the update test matrix, started on the branch while it is
   at the commit: `gh workflow run update-matrix.yml -R dukovo-os/dukovo
   --ref main -f full=true`.
2. Check that `git status` shows nothing changed and `git log -1` is the
   commit.
3. Plug in a YubiKey and run `./ob release sign VERSION`. A release goes
   on the beta channel unless `--channel stable` names stable; with both
   YubiKeys plugged in, `--serial` names one. It checks the gates,
   downloads CI's two builds, builds the release, and stops unless the
   three are the same.
4. It signs the boot programs for Secure Boot, and says so first: "Secure
   Boot: signs boot.efi, dukovo.efi, live.efi and the memory test on
   YubiKey SERIAL (one PIN, a touch or two)". For each, system-release
   stops unless the program is the file the three builds' list names,
   takes off the test signature, signs it in slot 94, and checks the
   signature against `keys/secure-boot/ca.pem`. `live.efi` is signed
   last, naming Rescue's archive with the signed boot manager in it. The
   YubiKey asks for its PIN once, and for a touch, which it keeps for
   fifteen seconds. Nothing in the tree changes until all four are
   signed. It then lists the tree again, as
   `out/release-build/system-signed.json`.
5. It reads what updates.dukovo.org serves into
   `out/release-sign/VERSION`, shows what it will sign, and asks for the
   version to be typed. The YubiKey then asks for its PIN and a touch.
6. It sends the signature to Sigstore's Rekor log and prints the entry's
   address. If the log could not be reached, `./ob release record
   VERSION` sends it again.
7. `./ob release deploy out/release-sign/VERSION`. The server signs the
   snapshot and timestamp, and the deploy reads the release back.

When it stops, it says which gate or build it was. A build that is not
CI's is read with `diff` of the two `files.txt` it names, which are in
`out/release-sign/ci-COMMIT/`.

Anyone can check that a signed release is the build of its commit: from
a checkout of the tagged commit, `./ob release verify-build VERSION`
builds it, reads the release as updates.dukovo.org serves it, and stops
unless the two are the same in everything but the signatures on the four
boot programs, which it checks against the CA.

## Making the install images

Once the release is deployed, on the same computer, from the same
checkout, with one YubiKey (ADR 0779). It takes about as long as `./ob
build`, and the PIN and a touch once more.

1. Plug in a YubiKey and run `./ob release images VERSION`; with both
   plugged in, `--serial` names one. It builds the release again, reads
   it as updates.dukovo.org serves it, and stops unless the two are the
   same but for the signatures on the boot programs, which it takes from
   the server and checks against the CA. It signs no boot program.
2. It builds the install stick and the ISO, which trust
   `metadata/1.root.json` and carry the release as the server serves
   it, so that a system installed from one updates from the server.
3. It shows their `SHA256SUMS` and the YubiKey that will sign, and asks
   for the version to be typed. The YubiKey then asks for its PIN and a
   touch.
4. It sends the signature to the Rekor log, as `sign` does; `./ob
   release record VERSION` sends it again.

Everything is in `out/release-images/VERSION`: the stick
`dukovo-VERSION-x86_64.img`, the ISO `dukovo-VERSION-x86_64.iso`,
`SHA256SUMS`, its signature `SHA256SUMS.yubikey-SERIAL.sig`, and the
Rekor entry and the log's answer. Publish the first four beside the
release notes. When it stops at the server's release, the release is
not deployed yet or the checkout is not its commit.

A download is checked with two common tools, on any system that has
them, the key's PEM taken from this folder:

```
openssl dgst -sha256 -verify releases/keys/yubikey-SERIAL.pem \
  -signature SHA256SUMS.yubikey-SERIAL.sig SHA256SUMS
sha256sum -c SHA256SUMS
```

## Changing a channel by hand

A channel's move, a withdrawal and the advisories alone are signed on a
YubiKey by hand, with the system-release that `./ob release` builds in
`target/programs-host/debug/`: `system-release fetch --root
releases/metadata/1.root.json --roots releases/metadata --out DIR
https://updates.dukovo.org/system/`, which adds the roots after the first
that the server does not serve yet,
then `system-release channel`, `pull` or `advisories` with `--repo DIR
--yubikey-helper tools/yubikey-piv.py` (system-release(8)), then `./ob
release deploy DIR`.

## Setting up the update server

Once, from the maintainer's computer, the same way as for the catalog
(`catalog/README.md`, which says how to open the server's ports and
reach it over SSH):

1. `./ob release server setup`, which is `./ob catalog server setup`:
   it updates the server's files and programs, and makes the online key
   for the system's releases the first time.
2. It writes the key's public half to `keys/online.json`. Commit it.

Run it again whenever `tools/update-server/`, catalog-repo or
system-release changes; the keys are kept.

## Signing the next root

A root names the release key of each YubiKey for every role, and the
online key in `keys/online.json` for snapshot and timestamp too, either
of which signs alone, so that install sticks and update files, signed
offline, still check (ADR 0780). With a YubiKey the root names plugged
in:

```
./ob release root
```

reads what the server serves into `out/release-root/N`, `N` being the
next root's version, from the roots here, and makes root `N` from
`keys/` as it is now. It shows what the root names, which keys it drops
and which YubiKeys sign it, and signs once `root N` is typed. A YubiKey
new to the root signs it too, so it must be plugged in. Then it signs
the targets again as they are, with a key the new root names, and
writes `metadata/N.root.json`. Deploy it with `./ob release deploy
out/release-root/N`, and commit `keys/` and `metadata/`.

`./ob release root --repo DIR` signs it into the repository at `DIR`
instead of reading the server, for a server that cannot be read. A root
is signed at ten months, when a YubiKey is lost or replaced, and when the
server's online key is: the handbook's *Keys and incidents* has a page
for each. A deploy whose newest root does not name the server's key is
refused by the server, which says so.

## Deploying

`./ob release deploy REPOSITORY` copies an update repository made with
`system-release add` and `channel` to the server, which publishes it and
says whether that worked; then `./ob release check` reads what it serves
from `metadata/1.root.json`. ob(1) says more.

## A lost or stolen online key

The handbook's *A hacked update server or hosting account* says how to
replace both online keys on a new server. Its short form: take
`keys/online.json` and `catalog/keys/online.json` out, set the new server
up with `./ob release server setup`, which makes new keys and writes
their public halves to both files, sign the next roots with `./ob
release root --repo DIR` and `./ob catalog root` followed by `./ob
catalog sign --renew`, and deploy both.

## Canaries

A release's waves open on schedule only while every canary is green
(ADR 0533). The canaries are the project's own machines: each reports to
the update server every hour, and the server holds the waves of every
release and of the catalog's bundles while one is red by hand, has never
reported, has been silent for two hours, failed its health check, fell
back from an update, has a failed service or failed `dukovo-check`, or
has not taken a release its channel has offered for more than six hours.
The list of canaries is root's on the server, and `ob` changes it:

```
./ob release canaries                         # colour, why, last report of each
./ob release canaries --json
./ob release canary add NAME KEY              # KEY is what `sysupdate canary enrol` prints
./ob release canary NAME red REASON           # by hand; wins over its reports
./ob release canary NAME green REASON
./ob release canary NAME auto                 # back to its reports
./ob release canary remove NAME
```

The server signs the rollouts again only when the set of canaries that
are not green changes. With no canary enrolled, nothing is held for
canaries. `./ob release rollout canary` no longer exists, and says so.
ob(1) says more, and `tools/update-server/dukovo/README.md` says how a
Dukovo server runs the jobs.
