<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1156. `containers` is one command for every container store, with a JSON contract and rules for folders, files and secrets

- Status: Accepted
- Date: 2026-12-21

## Context

A machine's containers are in three kinds of store: a person's own Podman
storage; the machine's, root's (`elevate podman run`, ADR 0946); and one for
each container service, whose folders its service file gives (ADR 0646).
The web console and scripts must reach them all. Podman's own output meets
none of the console's rules for a command: a read answers JSON, a failure's
last line ends in an error ID, a change says whether it changed anything,
and a value that may be a secret is not shown unasked (ADR 0545). Podman
also takes any folder, file and word it is given, which a command that root
runs for a request cannot.

## Decision

### One command, three stores

`containers` is a native command of systools, the only thing that runs
Podman for the console. Without `--service` it works on the caller's own
store: the person's, or root's under `elevate`. `--service NAME` reads the
service file for the store (`/system/state/services/NAME/storage`); only
reads and `image flaws` take it, since a service's changes are Spark's. It
runs the Podman bundle's `podman` with the store's `--root` and
`--runroot`.

Podman makes its folders, locks and database by path wherever it runs, also
to read. Root's Podman in the store of a service that runs as an account
would leave folders of root's that the service's own Podman cannot write, and
would make files as root wherever a link of the account's leads. So the store
of a service with an account is read by Podman run as that account, in the
service's view, which Spark does on root's request (`run`, ADR 0569), with
the folders made as at a start. Spark passes on 256 KiB of an answer that
comes within 30 seconds, and no stream, so `follow` and `logs` refuse such a
store and name `log --service` (CTR-114). `image flaws` asks that Podman for
the image's folder, which has to be in the service's state folder, and reads
it part by part with no link followed.

### The contract

- Each read prints one JSON value with `--json`, of fields `containers`
  chooses, never Podman's document. `follow --output json` prints JSON
  lines.
- Each change prints `{"changed": bool, ...}`, decided from the state read
  before and after: a stop of a stopped container is `changed: false`.
- A failure ends with a CTR ID (CTR-101 to CTR-114) and keeps Podman's
  first line. Exit status is 0, 1 for a failure and 2 for wrong usage.
- `inspect` and `list` name environment variables and leave their values
  out. `env NAME --json` gives them, a read of its own, so that it is
  audited when elevated and is never part of a page's first load.
- Containers, networks and secrets are named as Podman names them:
  `[a-zA-Z0-9][a-zA-Z0-9_.-]*` of at most 253 bytes, or 12 to 64 hex digits
  that start the ID, never starting with `-`. Podman takes any start of an ID
  where no name matches, so `remove db`, asked again once `db` is gone, would
  remove the container whose ID starts with `db`. `containers` therefore
  looks the thing up first, takes only a whole name or 12 digits of the ID,
  and then tells Podman a container's full ID.
  Image references in `run` and `pull` are full (`registry/path:tag` or
  `@sha256:`); a short name is CTR-104. Images are otherwise named by ID.
- `run` takes its whole request as one argument, `--spec JSON`, of at most
  16 KiB with limited rows, so that the console stays within its command
  limits. Unknown fields are refused.

### Podman installed and allowed

Before it runs Podman, `containers` checks that the bundle is installed
(CTR-101) and allowed to run with the caller's access (CTR-102), asking
nothing: the question is asked only on a console's bottom line (ADR 0224),
which neither the web console, SSH nor a devbox can answer. CTR-102's
remedy is `bundle grant io.podman.podman runs-with-your-access` at the
machine's own console.

### Folders a container may be given

One rule serves `run`'s bind mounts, a restored file's mounts and `service
add`'s volumes: an absolute, cleaned path that exists, opened part by part with
no link followed; not `/`, `/users`, `/shared`, `/shared/services` or
`/volumes`, nor under `/system`, `/kernel`, `/devices`, `/processes`,
`/applications`, `/boot`, `/snapshots`, `/shared/services/*`,
`/shared/checkpoints` or another person's `/users/NAME`. Neither is it a volume
that holds a Dukovo system, nor in a subvolume of one or in a disk's snapshots
(`/volumes/VOLUME/@NAME`). For root's containers, every part is also owned by
root or the asking administrator and writable by neither group nor others, so
that no other account can later put a link in it. `service add` also refuses
a folder that the service could not reach (ADR 1152). A refusal is CTR-110
and names the folder and the rule.

### Hull holds root to it at every start

Podman keeps a bind's source path and Hull follows its links again at each
start, so a check at `run` alone would not last. For a container Hull runs
as root that carries the annotation `io.dukovo.asker=NAME`, Hull applies
the rule to every bind source at create and at every start: a symbolic link
at any part is refused, every part is owned by root or NAME and writable by
neither group nor others, the end is not in a refused place, and under
`/users/X` only X = NAME. The refusal names the folder and the rule. A
running container may have a folder on that way to write in, so Hull then
opens the source a part at a time, each from the folder before it, and a link
that has come there since the check is refused, not followed. A root
container without the annotation, as a container service without an account
is, has only what Spark's view of it holds. Spark opens the source of each of
the service's volumes to make that view, at every start, by the same rule: a
part at a time with no link followed and, for the person that the file names
as its `asker`, only through parts that are root's or that person's (ADR
1152).

Hull opens the folder with root's rights, so it may be in the
administrator's private home folder. The container's processes do not have
them: they act as the machine's root without its bypass right (ADR 0632), so
they read there what everyone may read, and write only where root's or
everyone's permission lets them.

`containers` run as root takes the asker from `SUDO_USER`, which
`elevate`(8) sets, and gives every root `run` the annotation. Podman patch
`0009-root-containers-name-who-asked.patch` gives it to a root `podman
create` and `run` too when `SUDO_USER` is set and the caller gave none, so
that `elevate podman run -v` is checked the same way. A container restored
from a file as root gets the annotation of who restores it, whatever the
file says, since the file may come from another machine.

### Checkpoint files

The checkpoints folder is `~/checkpoints`, and `/shared/checkpoints` for
root. Each use opens it without following a link and requires a folder of
the caller's, mode 0700, making it when missing (CTR-111 otherwise). Podman
never gets a path another account could change. `checkpoint --to-file` has
Podman export into the work folder `.work` in the checkpoints folder, held
to the same rule and on the same file system, then links the file into the
checkpoints folder as `NAME-YYYYMMDD-HHMMSS.tar.gz` (UTC) with `linkat`,
which never replaces a name, mode 0600.

A file in the work folder goes with the command that made it: `checkpoint`,
`restore` and `run` hold SIGHUP, SIGINT and SIGTERM, which a terminal, a
closed session and the console's stop of a task send, wait for the Podman at
work and put away what they made. A command that is killed cannot. Each use
of the work folder holds a lock on it, so one that finds nobody else there
first removes the files that killed commands left, which hold a container's
memory.

`restore --from-file` takes a regular file of the caller's directly in that
folder. The file may come from anyone, and Podman takes the restored
container's configuration and specification from its `config.dump` and
`spec.dump` and does as root what they say: run a hook, bind a folder, give
a secret, remove a file. So:

- **Podman gets a file written anew.** `containers` reads the file through
  its descriptor and writes, into the work folder, only the files and
  folders Podman puts in an export, under their plain names, private to the
  caller and with no link or device among them. The two dumps, each there
  once, are written from the JSON values that were checked, so no second
  reading of a repeated key or an odd name can differ from the first.
- **The dumps are read against lists.** A field in no list refuses the
  file, also one that differs in case, which Go would take. Of the listed
  ones, those that reach outside the container must be empty or have a
  value that `run` could have given. The tests read dumps that Podman wrote
  on Dukovo.
- **A file is one that `run` could have made for the caller.** Refused with
  CTR-111 are hooks, `--privileged`, added capabilities and devices, a
  namespace shared or joined by path, a mount the folder rule refuses, a
  mount or volume option that Podman acts on itself, a system path left
  unmasked, a masked or read-only path that Podman does not name itself, a
  system call filter that is missing, lets unnamed calls through or allows a
  call that Podman's filter refuses by name, and a person's user map onto ids
  other than their own and their containers' 65536.
- **A secret must be the store's own,** of the same name and ID as when the
  container was made, so that a file cannot ask for another container's by
  name. A container with secrets is thus restored where its secrets are.
- **The store's places are Podman's to give.** Patch
  `0006-checkpoint-for-radix.patch` forgets the paths of the store that the
  file came from (the container's own `hosts`, `passwd` and like files, its
  volumes' folders, its process ID files) and makes them anew.

The file has the content of the container's volumes, so a volume that is
there already refuses it (CTR-106): the file's content would have to replace
the volume's. A restored volume is what the file has: nothing of the image is
copied into it, and its folder keeps its owner. A restore that fails removes
the container and the volumes it made. Podman does this itself (patch 0006),
as only the process that made them can tell them from those that another
restore or `run` made under the same names meanwhile.

### Secrets

`run` reads secret values from standard input as `NAME\0VALUE\0` pairs,
byte for byte, so that no argument and no log holds one. Each becomes a
Podman secret `CONTAINER-VAR`, labelled
`io.dukovo.containers.for=CONTAINER`, given as an environment variable. A
`run` that fails, or that a signal stops, removes the container and the
secrets it made. `remove NAME` removes the secrets made for that container:
those its own creating command names that carry the label, so that a rename
changes nothing, and that no other container, such as a copy restored from
its checkpoint, is given too.
`secrets --json` lists names and containers, never values.

## Consequences

- The console, scripts and a person at a terminal act through the same
  command and meet the same rules.
- Podman's own command line is unchanged for a person, except that a root
  container made by someone who asked with `elevate` has its binds checked
  by Hull at every start.
- A root bind of a folder that another account can write is refused,
  also where the person knows the folder to be safe.
- Networks, volumes and images of other people are not reached: root cannot
  open another person's rootless storage.
