<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The catalog's TUF repository

What the catalog's YubiKeys sign is kept here (ADR 0381):

- `keys/`: the public half of each key, with the roles it signs for and,
  for a YubiKey's, its serial number. Secret halves are never here.
- `metadata/`: every version of root, `N.root.json`, the newest also as
  `root.json`, and the top-level targets, `targets.json`, which list each
  bundle the catalog carries by its length and SHA-256, with its ID and
  version.

Root and targets are signed offline, on the maintainer's computer, by
either of the two YubiKeys alone. Snapshot and timestamp, which only say
which targets are current and that they still are, are signed on the
update server by its own key (ADR 0382). `./ob catalog` does all of it;
ob(1) says how.

## Setting up a YubiKey

Once for each of the two YubiKeys, on a computer running Debian, Ubuntu or
Linux Mint, one YubiKey plugged in at a time. This uses the YubiKey's PIV
application only, so its sign-ins (FIDO2, and the codes of Yubico
Authenticator) are not touched.

1. Install Yubico's tool: `sudo apt install yubikey-manager`.
2. `ykman info` shows its serial number. Write it on a label.
3. Set a PIN and a PUK of your own: `ykman piv access change-pin`
   (the factory PIN is 123456) and `ykman piv access change-puk` (the
   factory PUK is 12345678). Three wrong PINs lock the key until the PUK
   unlocks it; keep the PUK somewhere other than the YubiKey.
4. Replace the factory management key with a random one the YubiKey keeps
   behind the PIN: `ykman piv access change-management-key --generate
   --protect` (the factory one is 010203…08, three times).
5. Make the signing key on the YubiKey, so that its secret half never
   leaves it, asking for the PIN once a session and a touch for every
   signature: `ykman piv keys generate --algorithm ECCP256 --pin-policy
   ONCE --touch-policy ALWAYS 9c -`.
6. From the top of the source tree: `./ob catalog key yubikey`. It adds
   `keys/yubikey-SERIAL.json`, the key's public half, for root and
   targets.

## Setting up the update server

Once, from the same computer, before the first root, since the root
lists the server's key. The server is updates.dukovo.org, reached over
SSH with your own login there; if that is not the name you use with
`ssh`, set `OB_UPDATE_SSH`, such as `OB_UPDATE_SSH=you@updates.dukovo.org`.

1. Open ports 80 and 443 to everyone in the hosting provider's firewall
   (on DigitalOcean: Networking, Firewalls), for the certificate and for
   clients. SSH stays as it is.
2. `./ob catalog server setup`. It copies the server's files there and
   runs their setup through `sudo`, which asks for your password on the
   server. It installs Caddy, which serves the catalog over https, makes
   the server's own key for snapshot and timestamp, and lets your login
   deploy.
3. It writes the key's public half to `keys/online.json`. Commit it.

Run it again whenever `tools/update-server/` or catalog-repo changes;
the key is kept.

## The first root

With both YubiKeys plugged in and `keys/online.json` in place,
`./ob catalog root` signs root version 1 with each, a PIN and a touch for
each. Commit `keys/` and `metadata/`. The second YubiKey then goes to its
safe place; either one alone signs from then on.

Every image built after that carries `metadata/1.root.json` as the root
of the `dukovo` catalog, among its default settings, so `bundle search`
and `bundle install` read the catalog from it (ADR 0383).

## Signing a batch

`./ob catalog sign` packs the catalog's bundles into `out/bundles/`, as
`./ob ports` does, and builds the wheels into `out/wheels/`, as `./ob
wheels` does, then lists what would change, asks, and signs the next
targets: one PIN and one touch for the whole batch. A batch that changes
the Python packages signs `metadata/python.json` too, with the same
YubiKey and the same PIN: `tools/yubikey-piv.py sign SERIAL --messages 2`
signs both in one session, and the key asks for a touch for each, so
touch it twice (see below). Targets are good for half a year, so sign at
least that often, even when nothing has changed; `./ob catalog status`
warns a month before. Once it is published (below), `./ob catalog pr`
records it in the repository.

Before it signs, ob reads what updates.dukovo.org serves. If that is a
newer targets or root version than `metadata/` holds, it refuses: this
checkout is behind, so pull main first. A server it cannot read is only
warned of.

To read the list before the touch, run `./ob catalog sign --preview`. It
prints the changes, says which targets version would be signed and until
when, writes the plan to `out/catalog/plan.json` and signs nothing; no key
is needed. The plan holds each change in full and a digest of what would
be signed. `./ob catalog sign --expect DIGEST` lists the batch again and
signs it, with no question, only if its digest is that one; if a bundle
or anything else changed since, it fails with "prepare again" before it
looks for a key. It packs nothing, so the bytes are those that were read.
`--yes`, `--preview` and `--expect` are alternatives. `./ob catalog
withdraw` takes the same three.

`./ob catalog sign --renew` signs the targets again as they are, to renew
their dates. It reads no bundle and packs nothing, and is refused when a
bundle is named or `--remove` is given. It signs `metadata/python.json`
again too, when there is one: one PIN and two touches.

## Python packages

The wheels `./ob wheels` builds for Dukovo (ADR 0915) are signed into a
role of their own, `python`, which the targets delegate to the same keys
(ADR 0916): `metadata/python.json` lists each wheel as
`python/FILE.whl`, with its project, version, tags and the versions of
Python it takes, and, for a package under a license of the GPL's family,
the sdist it was built from as `python/sources/FILE` and, when Dukovo
patches it, the patches as `python/sources/STEM.dukovo-patches.tar` (ADR
0934). `sign` signs the
wheels `out/wheels/wheels.json` lists that the role does not, and their
sdists from `target/wheels/sources/`. A wheel built again as other bytes
is kept as signed, on a line that starts with `=`, as a bundle's version
is; `--remove python/FILE` takes a wheel out, for good:
`metadata/python-removed.json` keeps its path, and a wheel built again
under that path is not signed, as the server and every cache keep the
file it named, so give it a new version. `python.json` is signed good
for twice the targets' days, and a batch signs it again whenever it
would expire before the new targets do, or within 30 days; that batch
is one PIN and two touches. The plan of a batch that signs the role is
of format 2 and lists the wheels in a `python` object; Dukovo Ops shows
them in the review. The server serves each wheel by its
name under `catalog/python/`, and bundled on each computer writes the
index pip reads from the role, once its signatures check.

A bundle whose ID and version the targets list already is never signed
again as other bytes. Every port packs as other bytes after any commit, so
`sign` does not fail on such a version: it lists it on a line that starts
with `=`, keeps the signed bytes and signs the rest. The line says whether
the files are the same (`packed again with the same files; nothing to
publish`), differ (`packed again with other files (bin/rg)`) or were not
compared because the signed bytes are not in `out/catalog/store`.

To publish a version packed again with other files, such as every port
after a fix to the C library, as its next build (`15.2.0_2`):

1. Read the `=` lines and choose the IDs whose files differ.
2. `./ob catalog sign --preview --next-build ID --rebuild-reason "TEXT"`,
   with `--next-build` for each ID. The reason is one line of at most 200
   bytes, which computers show with the update. The plan lists each
   rebuild with the version it replaces and the files that differ.
3. Review the plan, then `./ob catalog sign --expect DIGEST`, which needs
   no more than the digest: the reasons are kept beside the packs.
4. Deploy and `./ob catalog pr` as for any batch.

Dukovo Ops does the same with a tick on each rebuild and a field for the
reason. A build is never given its number twice, a withdrawn one counted
(ADR 0595).

The PIN is asked for on the terminal. With `DUKOVO_PINENTRY` set, or with
no terminal attached, `tools/yubikey-piv.py` asks through pinentry, the
desktop's own PIN window, instead (`sudo apt install pinentry-gnome3` on
Linux Mint); `DUKOVO_PINENTRY` may name the pinentry program. Dukovo Ops
sets it, so that no PIN passes through the app.

## Publishing

`./ob catalog deploy` copies `keys/`, `metadata/` and the bundles just
signed to the server, which signs a snapshot and timestamp, checks the
whole catalog as a new computer would, and only then serves it. It says
whether that worked; when it did not, the server keeps serving what it
served. Then it reads the catalog back from https://updates.dukovo.org
by itself, so no separate `./ob catalog check` is needed after it;
`check` stays for reading the catalog at any other time.

The server signs a new timestamp every six hours by itself. Keep the
bundles in `out/catalog/store/` until they are deployed: they exist
nowhere else.

## Recording it in the repository

Once the signed catalog is live, `./ob catalog pr` opens the pull request
that puts it in main, so that the next signing follows what computers are
served. It needs `gh` installed (`sudo apt install gh`) and signed in
(`gh auth login`), and `git config user.name` and `user.email`, for the
sign-off. In order, it:

1. checks `keys/` and `metadata/` offline, as `./ob catalog verify` does;
2. fetches `origin/main` and takes the files of `keys/` and `metadata/`
   that differ from main's; with none, it says "catalog/ is main's:
   nothing to propose" and stops;
3. refuses when `catalog/` is older than main, when a version main holds
   has other bytes here, or when updates.dukovo.org does not serve what
   `catalog/` holds (run `./ob catalog deploy` first);
4. builds one commit on `origin/main` with those files and a sign-off,
   in an index of its own, and pushes it, never forced, to the branch
   `catalog-targets-N` (`catalog-root-M` when only the root changed);
5. opens the pull request, turns on auto-merge with squash, and stages
   the signed files in your checkout.

Your checkout is not moved: HEAD, the branch and the working tree stay as
they are, and only the staged copies of the signed files change, so the
next `git pull --ff-only` takes main's. If the branch has an open pull
request already, it prints that one. An older open catalog pull request is
named in the new one and left open for you to close. The last two lines
are `Targets version N is live, and this pull request records it:` and its
URL.

`./ob catalog verify` runs the same check as step 1 on its own and prints
one line, such as `catalog: root 1, targets version 2 signed by c81a7cbb…,
9 bundles, good until 2027-05-20`, with the number of wheels after the
bundles' once there are any. CI runs it on every pull request, and a pull
request that changes only `metadata/targets.json`, `metadata/python.json`
and `metadata/python-removed.json` skips the code jobs. It fails once the
targets, the Python packages' role or the root expire, which is what the
warning in `./ob catalog status` a month ahead is for.

## Dukovo Ops

Dukovo Ops runs this whole flow from its Catalog page: prepare (`sign
--preview`, no key), a review of the exact list, signing with one touch,
or two for a batch with wheels (`sign --expect`), deploy and `pr`. Each
step is the command above.

## Waves

The newest version of each bundle goes out to computers in waves (ADR
0544), as a system release does: the project's canary computers on its
first day, then on days 1, 3, 5 and 7 the computers numbered below 10,
100, 500 and 1000. The targets delegate the role `rollout` to the
server's key for the paths `rollout/ID/VERSION.json`, which the next
`./ob catalog sign` puts in; until then no rollout is signed and every
computer takes its updates at once. The server signs each rollout when
it publishes and every six hours, keeping its plan in
`/var/lib/dukovo-catalog/rollout.json`, which is never served. A version
counts from the day the server first sees it; the versions listed when
the server first signs rollouts have every wave open, since every
computer could take them already.

If a new version misbehaves, hold its waves, with a reason computers
show, and free them when it is fixed or known to be fine:

```
$ ./ob catalog rollout pause io.github.burntsushi.ripgrep 15.3.0 "crashes on start"
$ ./ob catalog rollout resume io.github.burntsushi.ripgrep 15.3.0
```

It asks for your password on the server, and needs no YubiKey. A
computer running a version with a known high or critical flaw takes the
version that ends it at once, whatever its wave, and `bundle update
ID` takes any version at once. Paused waves do not take back what the
computers reached already: `bundle rollback` does that, one computer at
a time.

### Canaries

The canaries (ADR 0533) are the project's own computers that take a new
version first. Each reports to the update server every hour, and the
server holds every wave not yet open, for the newest version of every
bundle and for every system release, while one is not green: it is red
by hand, has never reported, has been silent for two hours, failed its
health check or fell back from an update, `dukovo-check` found failures
or a service failed. A canary that has not taken a newer system release
holds the system's waves only, not the catalog's. The rollout then says
`canaries not green: NAME`, and `bundle update --check` shows it. The list
is the same for both, and `ob release` changes it:

```
$ ./ob release canaries
$ ./ob release canary add my-canary KEY
$ ./ob release canary my-canary red "swapping to disk"
$ ./ob release canary my-canary auto
$ ./ob release canary remove my-canary
```

`canaries` shows each canary's colour and why, when it last reported
and what it runs; `add` enrols one with the key `sysupdate canary
enrol` prints on the canary; `red` and `green` set a colour by hand,
which wins over its reports until `auto`; `remove` takes it off the
list. The server signs the rollouts again only when the set of canaries
that are not green changes: `dukovo-catalog-canaries` looks when a
report or the list changes and every 15 minutes (every 5 on a Dukovo
server, which has no way to watch a file), for a canary that went
quiet. `./ob catalog rollout canary` is refused, naming these commands.
With no canary enrolled nothing is held for canaries.

## Withdrawing a version

Pausing the waves does not take back what computers have reached. A
version that is broken, or harms, is withdrawn (ADR 0593):

```
$ ./ob catalog withdraw io.github.burntsushi.ripgrep 15.3.0 --kind broken --reason "crashes on start"
$ ./ob catalog deploy
```

`withdraw` takes the bundle's ID as the targets list it, which for a
bundle with a line is `ID@LINE`, and the version. It lists the change,
asks, and signs the next targets with a YubiKey, as `sign` does; the
target stays listed, with the `kind`, the `reason` (at most 200 bytes,
one line) and the time. Commit `metadata/targets.json` and deploy as
after `sign`. It refuses a version no target lists, and one withdrawn
already as the same kind or a worse one: a version withdrawn as
malicious is never made broken again, but a broken one may be made
malicious.

Every computer that reads the catalog keeps the withdrawal for good,
installs and updates to that version nowhere, and leaves it: a broken
version is replaced by the version kept beside it, or by the next good
one at once, ahead of the waves; a malicious one is stopped first.
`bundle list` and `bundle info` say which of a computer's bundles were
withdrawn, and why.

## When the server or its key is lost

Remove `/var/lib/dukovo-catalog/online.key` on the server, or start a
new server, and run `./ob catalog server setup`. It makes a new key and
stops, because `keys/online.json` is the old one: replace that file with
the new key, from `/usr/local/share/dukovo-catalog/online.json` on the
server, sign the next root with a YubiKey, `./ob catalog root`, then the
targets again as they are, `./ob catalog sign --renew`, so that they
delegate the rollouts and the list of flaws to the new key, and deploy.
Clients stop trusting the old key once they read that root. The
handbook's *A hacked update server or hosting account* says the whole of
it.

## When a YubiKey is lost

Plug in the other one, take the lost key's file out of `keys/`, add a
new YubiKey's with `./ob catalog key yubikey`, and sign the next root
with `./ob catalog root`, then the targets again with `./ob catalog sign
--renew`, as the lost one may have signed them last: clients take a new
root only when the old root's keys sign it, so the lost key can sign
nothing more once they have it. The handbook's *A lost or stolen
YubiKey* says the whole of it, for the system's releases too.
