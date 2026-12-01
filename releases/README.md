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

## Making a release

A release is made in Dukovo Ops' release card, on its System releases
page, on the maintainer's computer with one YubiKey, from the dukovo
checkout on main (ADR 0783). Each button runs `./ob release` commands,
which also run by hand in the same order; `./ob release status` says
which comes next, and with `--json` it is what the card reads.

The pull request that bumps the version holds the release's notes,
`releases/notes/VERSION.md`: what is new, the known limits and how to
report a problem, with no title of its own, and the line `<!-- dukovo:
download -->` where the download section goes, which is made from the
release's files. `./ob docs --check` checks them, and `./ob release notes
VERSION` shows them as the release's page will.

1. **Start the release** (`./ob release start VERSION`, then `./ob
   release build`). It pulls main, checks the notes and that this
   computer's LLD and LLVM tools are its Clang's version, starts each
   gate that has not run on the commit, and builds the release here
   while they run. The gates are CI, a full run of the update test
   matrix and the reproducible workflow, whose builds are kept for seven
   days.
2. **The checks.** The card shows each gate and how long it has run. A
   gate that failed runs again with **Re-run the failed jobs** (`./ob
   release rerun VERSION`). Once the reproducible run passed, the card
   compares this computer's build with CI's two. When they differ, it
   names the first line of the two `toolchain.txt` that differs, or the
   files that do: install what CI builds with, and **Build again**.
3. **Review and sign** (`./ob release sign VERSION --preview`), with a
   YubiKey plugged in. It reads what updates.dukovo.org serves and writes
   `out/release-sign/plan.json`, which the review window shows: the
   release, its channel and the release it replaces, the list's SHA-256,
   its files and size, the advisories, the YubiKey, the tag, the four
   files of the release's page and the notes as the page will show them.
4. **Sign and publish** runs, in order:
   - `./ob release sign VERSION --expect DIGEST`, which signs only what
     was reviewed, and nothing if the server serves anything new since:
     the YubiKey asks for its PIN and a touch, and the signature goes to
     Sigstore's Rekor log;
   - `./ob release deploy out/release-sign/VERSION` and `./ob release
     check`;
   - `./ob release images VERSION --expect LIST`, which builds the
     install stick and the ISO of that release, which trust
     `metadata/1.root.json` and carry the release as the server serves
     it, and signs their `SHA256SUMS`: the PIN and a touch again;
   - `./ob release publish VERSION`, which checks the images as a tester
     does, pushes the tag `vVERSION` on the signed commit, and makes the
     GitHub release with the notes and the four files. A version with a
     pre-release part, such as 1.0.0-alpha.2, is a GitHub pre-release.

When a step stops, the card says why and offers the button that goes on
from there: **Deploy and finish**, **Make the images and finish** or
**Publish on GitHub**. `publish` run again does only what is missing,
and a tag is never moved. A fix of the notes that merged after the tag
goes on the page with **Update the notes from main** (`./ob release
publish VERSION --notes-from main`). A signature the Rekor log could not
take is sent again by `publish`, or by `./ob release record VERSION`.

Everything is in `out/`: the signed repository in
`out/release-sign/VERSION`, and in `out/release-images/VERSION` the
stick `dukovo-VERSION-x86_64.img`, the ISO `dukovo-VERSION-x86_64.iso`,
`SHA256SUMS`, its signature `SHA256SUMS.yubikey-SERIAL.sig`, and the
Rekor entry and the log's answer.

## By hand

`./ob release sign VERSION` without `--preview` or `--expect` builds the
release a third time, shows what it will sign and asks for the version
to be typed; `./ob release images VERSION` without `--expect` does the
same. `--channel stable` puts a release on stable, and with both
YubiKeys plugged in, `--serial` names one. When `sign` stops, it says
which gate or build it was; CI's lists are in
`out/release-sign/ci-COMMIT/`.

## Building a release twice

`./ob release build` builds the system as the commit makes it and prints
the SHA-256 of its release list, unsigned, beside `files.txt` and
`toolchain.txt`; CI's `reproducible.yml` runs it twice in different
places, one of them in a terminal, and compares (ADR 0535), and `ob
release sign` compares its own third build with CI's two (ADR 0457). Two
builds of one commit make the same list, so the keys sign it only when
they do.

## Checking a download

A download is checked with two common tools, on any system that has
them, the key's PEM taken from this folder:

```
openssl dgst -sha256 -verify releases/keys/yubikey-SERIAL.pem \
  -signature SHA256SUMS.yubikey-SERIAL.sig SHA256SUMS
sha256sum -c --ignore-missing SHA256SUMS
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
./ob release canaries                         # color, why, last report of each
./ob release canaries --json
./ob release canary add NAME KEY              # KEY is what `sysupdate canary enrol` prints
./ob release canary NAME red REASON           # by hand; wins over its reports
./ob release canary NAME green REASON
./ob release canary NAME auto                 # back to its reports
./ob release canary remove NAME
```

`./ob lab canary NAME`, or Add a canary in Dukovo Ops, installs the
release beta serves on a lab machine from its signed install stick,
enrolls it and prints its `canary add` line (ADR 0784).

The server signs the rollouts again only when the set of canaries that
are not green changes. With no canary enrolled, nothing is held for
canaries. `./ob release rollout canary` no longer exists, and says so.
ob(1) says more, and `tools/update-server/dukovo/README.md` says how a
Dukovo server runs the jobs.
