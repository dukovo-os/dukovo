<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0916. The catalog publishes Dukovo's wheels, and pip reads them through an index bundled has checked

- Status: Accepted
- Date: 2026-12-06

## Context

`ob wheels` builds Python packages for Dukovo as wheels (ADR 0915), and
pip installs a wheel tagged `dukovo_1_0_x86_64` (ADR 0913), but nothing
publishes them: PyPI has none, and a package with compiled code does not
install. A wheel is a program people run, and the catalog's bundles reach
a computer only as the offline YubiKeys signed them (ADRs 0380 and 0381).
An index of the wheels served over HTTPS by the update server, as PyPI
serves its own, would make the server's TLS key, which lives on that
server, enough to serve a bad wheel.

pip reads its settings from files and `PIP_` variables. A `pip.conf` in
the Python bundle would not reach a virtual environment, whose
`sys.prefix` is the environment's own folder. And bundled keeps what it
reads of each catalog in `/system/state/bundled`, which it makes mode
0700: no one but root reaches it.

## Decision

- **The `python` role.** Each wheel is a TUF target `python/FILE.whl`, and
  the sdist of a package under a license of the GPL's family (psycopg 3
  is `LGPL-3.0-only`) is `python/sources/FILE`, so that its source is
  published beside it. A targets role of their own, `python`, lists them,
  so the top-level `targets.json` stays the size of the bundles. The
  top-level targets delegate it to the root's targets keys, the two
  YubiKeys, with the root's threshold for them (one), terminating, for
  the paths `python/*` and `python/sources/*` (TUF matches a pattern part
  by part, so the sources need one of their own). The delegation is made
  once there is a `python.json`; a catalog with no wheels is as before.
  A wheel's `custom` says its `project` (as PEP 503 compares names), its
  `version`, the `tags` its file name stands for and, when its `METADATA`
  says, `requires_python`; an sdist's says its project and version.
  `dkv::wheels` holds these rules, which the signer and every computer
  apply alike.
- **Signing.** `ob catalog sign` builds the wheels as `ob wheels` does,
  after the ports, and signs those `out/wheels/wheels.json` lists that the
  role does not, read from their own bytes and checked against the list
  (SHA-256, size, project and version), with the sdists of
  `target/wheels/sources/` their licenses ask for. A batch that changes
  the role signs `python.json` with `targets.json`, by the same YubiKey
  in one session: `tools/yubikey-piv.py sign SERIAL --messages 2` reads
  both, each its length on a line then its bytes, asks for the PIN once,
  and prints a signature a line. The keys' PIN policy, ONCE, lets one PIN
  serve both; their touch policy, ALWAYS, asks for a touch each (ADR
  0381), and the helper says which it waits for ("Touch YubiKey SERIAL now
  (1 of 2)."). So a batch with wheels is one PIN and two touches, and a
  batch of bundles alone one of each, as before; a key file signs each in
  turn. Both are made and checked before either is written. A path once
  signed is never signed again as other bytes: a wheel built again is
  kept as signed and named, as a bundle packed again is. A wheel leaves
  the catalog only with `--remove python/FILE`, and an sdist only with
  the wheels built from it, and a path that left is never signed again,
  whatever its bytes: the server's store keeps the file it named
  (`publish.sh` never replaces one), and every cache of `python/` may
  too. `catalog/metadata/python-removed.json`, which the batch that
  takes a path out writes, keeps each such path with the SHA-256 it was
  signed as, and a wheel built again after it left needs a new version.
  `sign --renew` signs `python.json` again too, and so does any batch
  after the root's targets keys change, so that it follows from the new
  targets.
- **Expiry.** `python.json` is signed good for twice the targets' days,
  and any batch signs it again when it would expire before the new
  targets do, or within `WARN_DAYS` (30), so that it never runs out
  while the targets it follows are good: the client refuses the whole
  catalog when a role it was delegated has expired. A batch of bundles
  alone, the usual one, so stays one touch for months. `ob updates` and
  Dukovo Ops warn of it as of the targets, amber within `WARN_DAYS` and
  red once it has expired, and `served --json` lists a role the client
  refuses, with whether it expired, rather than failing whole.
- **The plan** (ADR 0594) of a batch that signs the role is of format 2,
  with a `python` object: the role's version it follows and the one it
  makes, its expiry, each wheel or sdist added (path, project, version,
  tags, `requires_python`, length, SHA-256, whether its project is new),
  taken out or built again (and whether it was taken out before), and
  whether it is renewed. The digest covers it, and the SHA-256 of the
  `targets.json` and `python.json` the batch follows: `sign --expect`
  refuses a batch whose metadata changed since its plan was reviewed. Any other plan is of format 1, as before, so a reader of format 1
  alone, as Dukovo Ops was, refuses a plan with wheels rather than show
  it without them.
- **Publishing.** `deploy` sends the store's wheels and sdists the server
  lacks, which `publish.sh` adds to its store and never replaces. The
  server serves `python.json` by its version, each of its targets by its
  hash under `targets/`, as TUF has them, and the same file at its path,
  `python/FILE`, which pip's links name: pip takes a package's name from
  the last part of its link. A path never changes bytes, so `python/` is
  cached as immutable. `publish` reads every one back with the client, and
  checks the files served by name, before the server serves them; `ob
  catalog check URL` fetches them by name too.
  `verify` checks `python.json` against the targets' delegation, its
  expiry and each target's custom fields.
- **The index pip reads.** Each time bundled reads a catalog anew (ADR
  0383) and its targets delegate `python`, it loads the role through the
  client, which checks it against the delegation's keys, the snapshot and
  its expiry, and checks each target as the signer did: a path the
  delegation gives it, custom fields that say what the wheel's name does,
  a SHA-256. It then writes a simple index (PEP 503) in
  `/system/state/catalogs/NAME/python/simple/`, a folder that everyone
  reaches (folders 0755, pages 0644): a page of every project, and one of
  each project's wheels, each link the catalog's own address followed by
  `python/FILE#sha256=SUM`, with `data-requires-python`, escaped as HTML.
  The pages are written whole in a new folder named by their SHA-256, and
  the link `simple` is pointed at it with one rename; the same pages are
  not written again, and a project the role no longer lists leaves with
  the old folder. A role that fails a check, or a catalog that delegates
  none, takes the pages away and says why in the log; a catalog that
  cannot be read leaves them until the metadata they were written from
  expires. bundled reads daily each catalog that has pages, which keeps
  that metadata new, and takes away, as it starts and daily, the pages
  whose metadata has expired, read or not. Removing a catalog, or
  turning it off, removes them. `/system/state` is root's, mode 0755,
  so no one but root can make `/system/state/catalogs`, which bundled
  makes.
- **pip's default** (pip patch 0002, in both lines): on Radix, for a
  command with `--index-url`, when bundled has written the index, no
  configuration file or `PIP_` variable sets `index-url`,
  `extra-index-url` or `no-index`, and the command line gives none of
  them, pip adds `file:///system/state/catalogs/dukovo/python/simple/` as
  an extra index and turns `prefer-binary` on, unless a file or variable
  sets it. `prefer-binary` keeps pip from choosing a newer sdist on PyPI,
  which it cannot build without a compiler, over Dukovo's wheel of an
  older version. A person's own index replaces it. The index has pages
  only of the projects built for Dukovo, so pip says that it lacks one
  only with `--verbose`; any other place pip is given that is not there
  is still warned of.
- **Accepted:** a requirements file keeps pip's own rules, which pip
  applies after the command line, so the parser cannot see them: an
  `--index-url` there replaces every index, Dukovo's too, and an
  `--extra-index-url` adds to Dukovo's, and in both `prefer-binary` stays
  on. The handbook says so, and that `PIP_PREFER_BINARY=0` turns it off.

## Consequences

- pip on Dukovo installs packages with compiled code from Dukovo's
  catalog, in a virtual environment as anywhere, and checks each wheel's
  SHA-256 against a page that only what the YubiKeys signed can write. A
  server that is compromised, or its TLS key alone, serves nothing pip
  accepts from Dukovo's index.
- A computer that cannot reach the catalog keeps the index until the
  metadata it came from expires, and pip then finds the wheels there but
  cannot fetch them; with no index, pip reads PyPI alone, as elsewhere,
  and says nothing of Dukovo's.
- pip says the index it reads beside PyPI on each install, as it does for
  any index but PyPI's.
- A batch with wheels is one PIN and two touches of the YubiKey, and a
  batch that renews `python.json` is too.
- A wheel taken out of the catalog by mistake comes back only as a new
  version.
- Dukovo Ops shows the wheels in a plan's review, and a `wheels.json`
  that names a file missing or changed, which `status --json` reports
  rather than failing whole (dukovo-os/infra).
- Deferred: a boot test that installs a wheel from a served catalog
  through pip, withdrawing a wheel as a bundle's version is withdrawn,
  publishing a wheel built again under a build tag, `since` naming the
  changes of the `python` role, and offering a third-party catalog's
  index to pip.
