hull(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hull - run OCI containers from a bundle, as runc does

# SYNOPSIS

*hull* [*--root* _dir_] [*--log* _file_] [*--log-format* *text*|*json*] [*--debug*] [*--systemd-cgroup*] [*--rootless* *true*|*false*|*auto*] _command_ [_option_...] [_id_]

# DESCRIPTION

hull is Dukovo's OCI runtime (ADR 0635). It reads a bundle, a folder that
holds _config.json_ and the root filesystem it names, as runc 1.3 reads
one, and runs the container it describes without root: a resource domain
below yours, a number space of its own, a user map, a host name and a
view that is its mount table, with the Linux program served by the
kernel and by *linuxd*(8). Its commands, options and the words of its
failures are runc's, so that Podman, which drives a runtime by its
command line and through *hull-monitor*(8), can name it as its runtime.

A pid or mount namespace left out of _linux.namespaces_ is refused. A uts
namespace left out gives the container the machine's name, and an ipc one
left out gives it your _/devices/shm_.

# COMMANDS

*create* [*--bundle* _dir_] [*--pid-file* _file_] [*--console-socket* _socket_] [*--preserve-fds* _n_] _id_
	Builds the container from the bundle, by default the folder hull
	runs in, and leaves its process unstarted. The steps, in order: the
	domain with the limits of _linux.resources_; the number space, the
	user map of _uidMappings_ and _gidMappings_, and the host name; the
	root filesystem shown through the map; *linuxd*; the view, from the
	root filesystem, _mounts_, the devices, _maskedPaths_ and
	_readonlyPaths_; the keeper (below); and process 1, which the keeper
	makes, joined to the spaces, with the compiled _linux.seccomp_
	filter, the user and capabilities of _process.user_ and
	_process.capabilities_, and the rlimits. The
	prestart, createRuntime and createContainer hooks then run. A
	failure undoes what was built and says which step failed.
	*--pid-file* gets process 1's number as the machine sees it. With
	_process.terminal_, the terminal's main side is sent to
	*--console-socket*. *--no-pivot* and *--no-new-keyring* are read and
	have nothing to change.

*start* _id_
	Runs the startContainer hooks and the program of _process.args_ in
	process 1, looked for along the _PATH_ of _process.env_ when it has no
	slash, then the poststart hooks.

*state* _id_
	Writes the container's state, in the OCI's JSON, with runc's
	_rootfs_, _created_ and _owner_.

*kill* [*--all*] _id_ [_signal_]
	Sends _signal_, by default *TERM*, by name with or without *SIG*, or
	by number, to process 1, or with *--all* to every process of the
	container. A created container, whose process 1 has not run, ends
	at any signal.

*delete* [*--force*] _id_
	Removes a stopped container's state, after its poststop hooks. A
	created or running one is refused without *--force*, which ends it
	first.

*exec* [*--process* _file_ | _argument_...] [*--detach*] [*--pid-file* _file_] [*--console-socket* _socket_] [*--tty*] [*--cwd* _dir_] [*--env* _name_=_value_]... [*--user* _uid_[:_gid_]] [*--preserve-fds* _n_] _id_
	Runs another process in a running container: the keeper starts it
	in the container's domain, view, number space, user map and host
	name, with its filter and linuxd, as process 1 was started. The
	process is _file_, a _process_ object of _config.json_, or the
	arguments with the options, as runc takes them; hull's standard
	input, output and error, or with *--tty* a new terminal, and the
	*--preserve-fds* descriptors from 3 up are its own. Without
	*--detach*, hull waits for it, passes the signals it gets on to it,
	copies between its own terminal and the process's with *--tty*, and
	exits with its status; *--pid-file* gets the process's number. With
	*--detach*, hull leaves a process that waits in its place, passes
	signals on and exits with the process's status, and *--pid-file*
	gets that process's number, as the keeper, not the caller, is the
	parent of the container's process; a terminal then goes to
	*--console-socket*. The keeper kills a process whose waiter ends
	first.

*update* [*--resources* _file_ | *--memory* _n_ *--pids-limit* _n_ *--cpu-share* _n_ *--blkio-weight* _n_] _id_
	Changes the container's limits, from _file_ (*-* for the standard
	input), a _linux.resources_ object, or from the options.

*list* [*--format* *table*|*json*] [*--quiet*]
	Lists the containers in the root.

*run* [_create's options_] _id_
	Creates and starts the container, waits for process 1 and deletes
	it, passing the signals hull gets on. It exits with process 1's
	status.

*spec* [*--rootless*] [*--bundle* _dir_]
	Writes runc's example _config.json_ in the bundle.

*features*
	Writes what hull supports, in the OCI's JSON.

*image unpack* _layout_[:_tag_] _dir_
	Unpacks an image from an OCI image layout into _dir_/_layers_, a
	read-only Btrfs snapshot for each layer made from the one below it,
	named for its chain ID, and writes the top layer's chain ID.

*network create* [*--subnet* _cidr_] [*--subnet6* _prefix_] _name_
	Makes a network, whose prefixes are kept in _networks/name.json_
	beneath *--root*. A container's network space joins it when the
	_org.dukovo.hull.network_ annotation names it.

*network remove* _name_, *network list*, *network inspect* _name_
	Remove a network that no container is on, list the networks, and
	show one with the containers on it.

*network connect* [*--ip* _address_] _name_ _id_, *network disconnect* _name_ _id_
	Put a running container's network space on a network, and take it
	off.

*network publish* _id_ _host_:_container_[/_proto_], *network unpublish* _id_ _host_[/_proto_]
	Publish a machine port to a port of the container's network space,
	and stop.

*pause*, *resume*, *checkpoint*, *restore* and *ps* fail with "Hull
cannot pause or checkpoint a container yet".

# GLOBAL OPTIONS

*--root* _dir_
	Where the state folders are, by default _/tmp/hull_, in the person's
	own _/tmp_, which goes when the machine stops, and for root
	_/system/state/hull_.

*--log* _file_, *--log-format* *text*|*json*
	Where failures and notes are written as well, in lines as runc's
	logrus writes them.

*--debug*, *--systemd-cgroup*, *--rootless*
	Read as runc reads them. A container's cgroup path is not used: its
	domain is named for its ID.

# THE KEEPER

*create* starts a keeper, *hull keeper*, which holds what the container
is made of for as long as it lives: process 1, its view, its domain and
spaces, and linuxd. It makes process 1 when *create* asks, as a process
ends with the one that made it and *create* ends first. The other
commands ask it, on a socket in the state folder that only you may use,
to start process 1, to start *exec*'s
processes and say when they end, to signal every process, to set new
limits and to stop. It starts
linuxd again when linuxd ends, at most five times a minute, and when
process 1 ends it ends the container's other processes, as Linux does
when a namespace's init ends.

There is no *hull-init*: process 1 waits unstarted, its filter set, and
the keeper runs the container's program in it.

# STATE FOLDER

_<root>/<id>/_ holds:

_state.json_
	The status, process 1's and the keeper's numbers, the bundle and
	the annotations, written whole each time.

_lock_
	Taken by each command that changes the container.

_config.json_, _process.json_
	The container's configuration and the program *start* runs.

_mounts_
	The mount list linuxd shows in _/proc/self/mounts_.

_keeper_, _keeper.log_
	The keeper's socket, and what the keeper says when something fails
	after *create*.

# EXIT STATUS

0 when the command did what was asked; *run* and *exec* without
*--detach* exit with the status of their process, 128 and the signal's
number for one a signal ended. 1 on any failure, whose message is on the
standard error and in the *--log* file.

# EXAMPLES

```
$ top=$(hull image unpack ./busybox-layout ~/containers)
$ mkdir box && cd box && hull spec --rootless
$ sed -i "s|\"rootfs\"|\"$HOME/containers/layers/$top\"|" config.json
$ hull run demo
```

# SEE ALSO

*hull-monitor*(8), *linux*(1), *linuxd*(8), *radix-linux*(7),
*systools*(1)
