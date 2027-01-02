containers(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

containers - look at and change containers, the person's, the machine's and
a service's

# SYNOPSIS

*containers* [*--service* _name_] *list* [*--json*]

*containers* [*--service* _name_] *stats* [*--json*]

*containers* [*--service* _name_] *inspect*|*env*|*processes* _container_ [*--json*]

*containers* [*--service* _name_] *follow* [_container_] [*--stats*] [*--logs*] [*--lines* _n_] *--output json*

*containers* [*--service* _name_] *logs* _container_ [*--lines* _n_] [*--json*]

*containers images* [*--json*]

*containers image flaws* _id_ [*--kept*] [*--json*]

*containers image remove* _id_ [*--force*] [*--json*]

*containers image prune* [*--all*] [*--json*]

*containers pull* _reference_ [*--json*]

*containers search* _term_ [*--json*]

*containers networks* [*--json*]

*containers network create* *--spec* _json_ [*--json*]

*containers network remove* _network_ [*--json*]

*containers volumes* [*--json*]

*containers volume create*|*remove* _volume_ [*--json*]

*containers volume prune* [*--json*]

*containers secrets* [*--json*]

*containers secret remove* _secret_ [*--json*]

*containers checkpoints* [*--json*]

*containers trust*|*usage* [*--json*]

*containers start*|*stop*|*restart*|*pause*|*resume*|*remove*|*health* _container_ [*--force*] [*--volumes*] [*--json*]

*containers rename* _container_ _new_ [*--json*]

*containers project start*|*stop*|*restart* _project_ [*--json*]

*containers connect*|*disconnect* _network_ _container_ [*--json*]

*containers checkpoint* _container_ [*--leave-running*] [*--tcp-established*] [*--to-file*] [*--json*]

*containers restore* _container_ [*--tcp-established*] [*--json*]

*containers restore* *--from-file* _file_ [*--name* _new_] [*--tcp-established*] [*--json*]

*containers run* *--spec* _json_ [*--json*]

*containers shell* _container_

# DESCRIPTION

containers is one command for every container store of the machine, for a
person at a terminal, for scripts and for the web console (ADR 1156). It runs
the Podman bundle's *podman*, and turns its answers into JSON, error IDs and
a *changed* field.

Without *--service* it works on the caller's own store: a person's
containers, in their home folder, or root's under *elevate*(8), which are the
machine's. *--service* _name_ reads the file of the service _name_ for its
store, in _/system/state/services/name/storage_, and takes only the reads and
*image flaws*: a service's containers are changed with *service*(8)
(*service* _name_ *start*, *stop* and *restart*). What its container writes is
in the service's log (*log --service* _name_, *log*(1)). The store of a
service with an *account* is read by Podman run as that account, by Spark on
root's request (*spark*(8), *run*), so that root makes nothing in folders that
are the account's. Such a read fails after 30 seconds or when its answer is
longer than 256 KiB, and there is no *follow* and no *logs* of it (CTR-114).

Podman must be installed for everyone (CTR-101) and allowed to run with the
caller's access (CTR-102). containers asks nothing. A person who has not
allowed it opens the server's web console, then *Apps*, *Podman*,
*Allow*, or runs *bundle grant io.podman.podman runs-with-your-access* at
the machine's own screen. If the web console is off, an administrator can
turn it on.

*shell* runs _/bin/sh_ in a running container on the terminal it is typed at
(CTR-113 for one that does not run). The shell ends when that terminal goes,
as when its window or its pane in the web console is closed: it is sent
SIGHUP, and killed if it has not ended 5 seconds later. When the shell ends,
by itself too, what it started and left in the background is sent SIGHUP. A
program that is to go on is started in a session of its own, as *setsid*
starts one. Every key is the shell's, Ctrl+P too, so nothing typed
detaches from it as Podman's keys do.

A _container_, a _network_ or a _secret_ is a name,
*[a-zA-Z0-9][a-zA-Z0-9\_.-]\**, of at most 253 bytes, or the 12 to 64 hex
digits that its ID starts with; it never starts with *-*. A name is the whole
name: fewer digits of an ID, which *podman*(1) takes, name nothing here
(CTR-103). Images are named by ID. An image reference given to *pull* or *run* is full,
_registry/path:tag_ or _registry/path@sha256:..._; a short name is refused
with CTR-104.

# OUTPUT

A read prints a table or a line, or with *--json* one JSON value of the
fields below, never Podman's own document. *follow --output json* prints
JSON lines. A change prints what it did, and with *--json* an object with
*changed*, which says whether anything changed, from the state before and
after: a stop of a stopped container prints *{"changed": false}* and exits
0.

*list*
	An array of *id*, *name*, *image*, *image_id*, *state*, *exit_code*,
	*stopped_by_person*, *health*, *started*, *finished*, *created*,
	*ports* (each *host_ip*, *host*, *container*, *protocol*),
	*networks*, *network_mode*, *project*, *pod*, *devbox*, *started_by*
	and *labels*. *state* is Podman's: *created*, *running*, *paused*,
	*stopping*, *exited*, *removing*, *stopped* or *unknown*.
	*stopped_by_person* is true when the last stop came from a stop
	command, so that an exit status of 137 or 143 after one is not a
	failure. *devbox* is true for a container *devbox*(1) made.
	*started_by* is the administrator that one of the machine's
	containers was made for through *elevate*(8), else *null*. Times here
	and below are in RFC 3339.

*stats*
	An array of *id*, *cpu_percent*, *memory_bytes*, *memory_limit*,
	*net_in*, *net_out*, *block_read*, *block_write*, *processes* and
	*processes_limit*. *cpu_percent* is the use now, in percent of one
	processor: over half a second for *stats* and the first line of
	*follow*, and since the line before for its later ones.

*inspect*
	The fields of *list*, with *command*, *entrypoint*, *working_dir*,
	*user*, *restart*, *limits*, *mounts* (each *type*, *source*,
	*destination*, *read_only*), *environment* (each *name*, *value*,
	always *null*, and *secret*), *network_details* (each *name*,
	*addresses*, none while it does not run, and *names*, which the others
	on the network find it by), *health_check* (*command* and *every*, in
	seconds; *null* without a check), *health_log* (each *start*, *end*,
	*exit_code* and *output*), *checkpointed* and *can_checkpoint*, with
	*why* when it cannot. *limits* has *cpus*, *memory* and *processes*,
	each *null* where there is none.

*env*
	An array of *name*, *value* and *secret*: the environment's values,
	which *inspect* and *list* leave out. A secret's is *null* here too.

*processes*
	An array of *pid*, *user*, *cpu* (a percentage), *memory* (bytes),
	*elapsed* and *command*.

*logs*
	An array of *at*, *stream* (*out* or *err*) and *text*. It holds at
	most 900 KiB: of a longer log, the oldest of the lines asked for are
	left out.

*images*
	An array of *id*, *names*, *size*, *created*, *containers* and
	*flaws*, which is *null*: *image flaws* _id_ checks them.

*image flaws*
	The document of *hull image flaws --json* (*hull*(1)). Flaws found
	are an answer, and containers exits 0. OSV's list is fetched first
	when the one kept is a day old or there is none. With *--kept* it is
	never fetched: the one kept is read whatever its age, which
	*osv.made* tells, and with none the command fails (CTR-114).

*search*
	An array of *name*, *index*, *description*, *stars* and *official*.

*networks*
	An array of *name*, *id*, *driver*, *interface*, *created*, *subnets*
	(each *subnet* and *gateway*), *ipv6*, *internal*, *dns* and *labels*.
	*created* is *null* for the network *podman*, which Podman has from the
	start.

*volumes*
	An array of *name*, *driver*, *mountpoint*, *created* and *labels*.

*secrets*
	An array of *name*, *id*, *container* and *created*, by name.
	*container* is the one *run* made the secret for, else *null*.

*checkpoints*
	The checkpoint files (CHECKPOINTS), newest first: an array of *file*
	(its name), *path*, *size* (bytes) and *made*.

*trust*
	An array of *transport*, *scope*, *type* and *keys*: the signature
	policy's rules.

*usage*
	Disk use in bytes: *totals* (each *type*, *total*, *active*, *size*
	and *reclaimable*), *images* as *images* gives them, and *volumes*
	(each *name*, *size* and *containers*).

*volume prune*
	*changed*. It removes every volume that no container uses, those with
	a name too, with their data.

*health*
	*changed* and *health*, the container's health after the check. A
	check that fails is an answer, and containers exits 0.

*follow* prints JSON lines until it is ended or the container ends. With
*--stats*, a line *{"kind":"stats","at":...,"rows":[...]}* every 5 s, for the
named container or for every one. With *--logs* and a container, first the
last _n_ lines of its log (*--lines*, 0 to 5000, default 200), then each new
one, as *{"kind":"line","at":...,"stream":"out"|"err","text":...}*; a line
is cut at 8 KiB. When the container stops or is removed, a line
*{"kind":"ended","why":"stopped"|"removed"}*, and containers exits 0.

# RUNNING A CONTAINER

*run* takes the whole request as one argument, *--spec* _json_, of at most
16 KiB:

```
{
  "image": "docker.io/library/nginx:1.29.3",
  "name": "web",
  "command": ["nginx", "-g", "daemon off;"],
  "ports": [{"host": 8080, "container": 80, "protocol": "tcp"}],
  "folders": [{"source": "/users/alice/www", "target": "/usr/share/nginx/html",
               "read_only": true}],
  "environment": [{"name": "NGINX_PORT", "value": "80"}],
  "secret_names": ["API_KEY"],
  "network": "default",
  "restart": "on-failure"
}
```

Only *image* is needed. A *folders* row names a *source* folder of the
machine or a *volume*. *network* is *default*, *none*, *host* or a network's
name; *restart* is *no*, *on-failure* or *always*. *cpus*, *memory*,
*processes* and *health* (*command* and *every*) are the other fields.
Unknown fields are refused. There are at most 16 ports, 16 folders and 32
environment names. A port is 1 to 65535; a host port below 1024 is root's
alone (CTR-107). An environment name is *[A-Za-z\_][A-Za-z0-9\_]\**.
*macvlan*, *ipvlan* and internal networks are for root. The restart policy
acts while the machine runs; only a service starts a container at boot
(*service*(8), *add*).

The values of *secret_names* are read from the standard input, as
NAME\\0VALUE\\0 pairs, byte for byte, with no newline added. Each
becomes a Podman secret _container_-_VAR_ and an environment variable _VAR_,
so *run* with a secret needs a *name* (CTR-105). Podman reads a secret at
every start, so it stays as long as its container does: *remove* removes the
ones made for the container, also after a *rename*, but for one that a copy
restored from its checkpoint has too. A container needs its secrets also for
each program run in it, a health check too, so use *secret remove* only after
its container is gone. *secrets* lists their names and containers, never
their values.

A *run* that fails, also at the container's start, or that SIGHUP, SIGINT or
SIGTERM stops, leaves neither the container nor its secrets behind.

# NETWORKS

*network create* takes *--spec* _json_ too:

```
{
  "name": "lan",
  "driver": "macvlan",
  "subnet": "192.168.1.0/24",
  "gateway": "192.168.1.1",
  "parent": "eth0"
}
```

Only *name* is needed. *driver* is *bridge*, *macvlan* or *ipvlan*; *parent*,
the machine's interface, is for the last two. *internal* and *ipv6* are true
or false. See *hull-network*(8).

# FOLDERS

A folder given to a container, by *run*, by a restored file or by *service
add*, is an absolute, cleaned path that exists, reached with no symbolic link
at any step. It is not _/_, _/users_, _/shared_, _/shared/services_ or
_/volumes_, and nothing under _/system_, _/kernel_, _/devices_, _/processes_,
_/applications_, _/boot_, _/snapshots_, _/shared/services/\*_,
_/shared/checkpoints_ or another person's _/users/_ folder. Nor is it a volume
that holds a Dukovo system or a disk's snapshots. For root's containers every
step is also owned by root or the administrator who asked and writable by no
one else. A refused folder is CTR-110, which names the folder and the rule.
*hull*(1) checks a root container's folders again at every start. In a folder
of the administrator's own, a root container reads what everyone may read and
writes only what everyone may write. *service add* also refuses a folder that
the service could not reach, as one in a home folder (*service*(8)), and Spark
checks a service's folders again at every start (*service.toml*(5)).

# CHECKPOINTS

*checkpoint* saves a running container's state, and *restore* starts it
again from it (*hull*(1), CHECKPOINT AND RESTORE). A container on the
machine's network cannot be checkpointed (CTR-112); *inspect* says so in
*can_checkpoint*.

With *--to-file* the checkpoint is a file
_name-YYYYMMDD-HHMMSS.tar.gz_, mode 0600, in _~/checkpoints_, or in
_/shared/checkpoints_ for root, and the command prints its path. It holds the
container's memory, with any passwords in it. The folder is the caller's
own, mode 0700; containers makes it when it is missing and refuses one that
is not so (CTR-111). *restore --from-file* takes a regular file of the
caller's directly in that folder. The file must be one that *run* could have
made for the caller, and anything else in it refuses it (CTR-111): a folder
the rule above refuses, *--privileged*, added devices or capabilities, hooks,
a namespace shared with or joined from elsewhere, a user map other than the
caller's, or a setting that containers does not know. A container with
secrets is restored only where the same secrets still are, as it reads them
again at every start. The file also has the content of the container's
volumes, and is refused where one of them still exists (CTR-106), so that
nothing in it is lost: remove the volume first. A restore that fails leaves
neither the container nor its volumes behind.

# EXIT STATUS

0 on success, also for a change that had nothing to change, 1 on failure and
2 for a wrong command line. A failure ends with an error ID, CTR-101 to
CTR-114, and keeps Podman's own message.

# FILES

_~/checkpoints/_, _/shared/checkpoints/_
	The checkpoint files.

_~/checkpoints/.work/_, _/shared/checkpoints/.work/_
	The private folder a checkpoint file passes through. A *checkpoint* or
	a *restore* that a signal stops takes its file away. One that was
	killed cannot, and the next to use the folder removes what it left.

# EXAMPLES

```
$ containers list
$ containers stop web
$ containers run --spec '{"image":"docker.io/library/alpine:3.22","command":["sleep","600"]}'
$ elevate containers list --json
$ elevate containers --service web inspect service-web
```

A secret, read from a file that holds the value alone:

```
$ printf 'API_KEY\\0%s\\0' "$(cat key)" | containers run --spec '{"image":"docker.io/library/alpine:3.22","name":"job","secret_names":["API_KEY"],"command":["sleep","600"]}'
```

In Ansible, register the output and take *changed* from it:

```
- ansible.builtin.command: containers stop web --json
  register: stop
  changed_when: (stop.stdout | from_json).changed
```

# SEE ALSO

*admind*(8), *devbox*(1), *hull*(1), *podman*(1), *service*(8), *bundle*(1), *elevate*(8)
