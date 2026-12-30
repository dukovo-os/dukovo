hull(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hull - run OCI containers from a bundle, as runc does

# SYNOPSIS

*hull* [*--root* _dir_] [*--log* _file_] [*--log-format* *text*|*json*] [*--debug*] [*--systemd-cgroup*] [*--rootless* *true*|*false*|*auto*] _command_ [_option_...] [_id_]

*hull* *--version*

# DESCRIPTION

hull is Dukovo's OCI runtime (ADR 0635). It reads a bundle, a folder that
holds _config.json_ and the root filesystem it names, as runc 1.3 reads
one, and runs the container it describes without root: a resource domain
below yours, a number space of its own, a user map, a host name, a
network space and a view that is its mount table, with the Linux program
served by the kernel and by *linuxd*(8). Its commands, options and the words of its
failures are runc's, so that Podman, which drives a runtime by its
command line and through *hull-monitor*(8), can name it as its runtime.

A pid namespace left out of _linux.namespaces_ is refused. A mount
namespace left out is the maker's, a uts namespace left out gives the
container the machine's name, an ipc one left out gives it your
_/devices/shm_, and a network one left out gives it your own network. A
*time* namespace is refused: the kernel has one clock. A _devpts_ mount is
a folder of pseudo-terminals of the container's own, as Linux's
_newinstance_ makes one: it shows the terminals the container makes,
numbered from 0, and none of yours, the one *create* makes for a
container with a terminal among them. NAMESPACES AND
NETWORKS, below, says how a namespace with a path is joined and what a
network namespace of its own is.

# COMMANDS

*create* [*--bundle* _dir_] [*--pid-file* _file_] [*--console-socket* _socket_] [*--preserve-fds* _n_] _id_
	Builds the container from the bundle, by default the folder hull
	runs in, and leaves its process unstarted. The steps, in order: the
	domain with the limits of _linux.resources_; the number space, the
	user map of _uidMappings_ and _gidMappings_, and the host name; the
	network space, put on its segment, given the _linux.sysctl_ settings
	and the published ports; the
	root filesystem shown through the map; *linuxd*; the view, from the
	root filesystem, _mounts_, the devices, _maskedPaths_ and
	_readonlyPaths_; the keeper (below); and process 1, which the keeper
	makes, joined to the spaces, with the compiled _linux.seccomp_
	filter, the user and capabilities of _process.user_ and
	_process.capabilities_, and the rlimits. With
	_process.noNewPrivileges_ and no _linux.seccomp_, the filter is one
	that allows every call, as the kernel sets _no\_new\_privs_ with a
	filter: *ps* then shows the seccomp mode 2. The
	prestart, createRuntime and createContainer hooks then run. A
	failure undoes what was built and says which step failed.
	*--pid-file* gets process 1's number as the machine sees it. With
	_process.terminal_, the terminal's main side is sent to
	*--console-socket*. *--no-pivot* and *--no-new-keyring* are read and
	have nothing to change.

*start* _id_
	Runs the startContainer hooks and the program of _process.args_ in
	process 1, looked for along the _PATH_ of _process.env_ when it has no
	slash, past anything there that is not a file it may run, then the
	poststart hooks. The program's file mode mask is _process.user.umask_,
	or 022 without one, as runc's is; *exec*'s are the same.

*state* _id_
	Writes the container's state, in the OCI's JSON, with runc's
	_rootfs_, _created_ and _owner_. A created or running container with a
	network space of its own that has a place on a segment has a _network_
	object too, with the _segment_ and the _ipv4_ and _ipv6_ addresses it
	holds there, which the keeper gives. *list* does not show it.

*pause* _id_
	Freezes the container's processes (ADR 0941): each waits on its way
	back to user mode, and none runs user code until *resume*. A process
	blocked in a call stays blocked, and if its call ends it finishes
	and waits then, so no call fails with EINTR for the pause. Signals
	but *KILL* stay pending until *resume*, and the parent of a process
	sees no stop. The keeper waits up to 10 s for every process to wait;
	if one does not, it thaws the container and the command fails with
	"could not freeze the container's processes within 10 s". It acts on
	a created or running container, and says "container not running" for
	any other. *state* and *list* say *paused*. *exec* in a paused
	container fails with "the container is paused"; *kill* and *delete*
	*--force* work on one, and *KILL* ends its processes at once.

*resume* _id_
	Thaws a paused container's processes, which then run. A container
	restored with *--frozen* first has its sockets made again and its
	network space let speak again. A container that is not paused fails with
	"container not paused".

*checkpoint* [_option_...] _id_
	Writes the container's processes, memory, open files, sockets and
	clocks to an image and, without *--leave-running* or *--pre-dump*,
	stops and deletes the container, as runc does (ADRs 0952 to 0958).
	CHECKPOINT AND RESTORE, below, has the steps, the options and the
	image. *checkpoint --help* exits 0, which is how Podman asks whether
	a runtime can checkpoint.

*restore* [_option_...] _id_
	Makes the container _id_ again from an image and the bundle it was
	made from (the folder hull runs in, by default).
	CHECKPOINT AND RESTORE, below, has the options.

*ps* [*--format* *table*|*json*|*figures*] _id_
	Lists the container's processes but linuxd, from the kernel's own
	figures, so that a container whose image has no *ps* has them too.
	With *table*, the default, the lines of *ps -ef* as runc prints
	them: UID, PID, PPID, C, STIME, TTY, TIME and CMD, with the numbers
	and users of the machine. With *json*, the machine's numbers of the
	processes as a list. With *figures*, a line of 25 fields separated by
	tabs for each process, which the Podman port reads for *podman top*,
	in this order: the number in the container, the parent's number
	in the container (0 for none), the machine's number, the user and
	group it acts for inside the container, those on the machine, its
	real user and group inside, the nice level, the state letter, when
	it started and the CPU time it has used in nanoseconds, the resident
	and virtual sizes in KiB, the terminal (*pts/*_n_, or *?*), the
	process group in the container, its inheritable, permitted,
	effective, bounding and ambient capabilities as 16 hexadecimal
	digits each, the seccomp mode (0 off, 1 strict, 2 filter), the
	program's name, and last the arguments joined by spaces, in which a
	backslash and a newline are written *\\134* and *\\012*, so that a
	tab inside them needs no rule. It acts on a created or running
	container.

*kill* [*--all*] _id_ [_signal_]
	Sends _signal_, by default *TERM*, by name with or without *SIG*, or
	by number, to process 1, or with *--all* to every process of the
	container. A created container, whose process 1 has not run, ends
	at any signal. *--all* to a stopped container does nothing and
	succeeds; a signal to process 1 of one fails. A container whose
	keeper has gone is ending already: *kill* waits for its end, as
	*delete* does, and fails if something of it still runs.

*delete* [*--force*] _id_
	Removes a stopped container's state, after its poststop hooks. A
	created or running one is refused without *--force*, which ends it
	first. The state goes only once the keeper, process 1 and every other
	process of the container's domain have ended. *delete* gives them 10 s,
	kills what is left, and where something still runs 10 s later it keeps
	the state and fails with the process's number on the machine:
	"container web has not ended: process 1 (4242) still runs". A process
	that _state.json_ does not prove to be the container's, such as one that
	has its process 1's number since the machine started again, is left
	alone and not waited for.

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
	first. A process given the variable *HULL\_EXEC\_HANGS\_UP=1* is one
	that ends with its terminal: hull takes the variable out of its
	environment, and on SIGHUP has the keeper send SIGHUP and SIGCONT to
	the process and to what it started in the same session, as the
	container's processes have no session of their own to be told of it.
	*hull-monitor*(8) sends that SIGHUP.

*update* [*--resources* _file_ | *--memory* _n_ *--pids-limit* _n_ *--cpu-share* _n_ *--blkio-weight* _n_ *--cpu-quota* _n_ *--cpu-period* _n_ *--cpu-burst* _n_ *--cpu-idle* _0_|_1_ *--cpuset-cpus* _list_ *--cpuset-mems* _list_] _id_
	Changes the container's limits, from _file_ (*-* for the standard
	input), a _linux.resources_ object, or from the options; an option
	wins over the file. *--cpu-quota* is the microseconds of CPU time the
	container's processes may use together in each period (*-1* takes
	the cap away), *--cpu-period* the period in microseconds (100,000 by
	default), *--cpu-burst* the microseconds of a period's unused quota
	kept for later periods, and *--cpu-idle* 1 gives the container the
	share of the CPUs of Linux's idle class, 3 against a default
	container's 1,024; they are _cpu.quota_, _period_, _burst_ and _idle_
	of _linux.resources_. A period below 1 ms or above 1 s, a quota below
	1 ms, and a burst above the quota fail with the kernel's
	_invalid_argument_. The fields not given stay as they are, so
	*--cpu-quota* alone keeps the period. *--memory* and *--pids-limit*
	of *-1* take the limit away, and so does a rate of 0 in the _blockIO_
	of _file_. The container keeps the devices it was made with, so
	_devices_ in _file_ is ignored with a note. *--cpuset-cpus* and
	*--cpuset-mems* name the CPUs and the memory nodes the container's
	threads run on and take memory from, as _cpus_ and _mems_, in Linux's
	list form (*0-2,5*); a CPU or node the machine lacks fails with
	"Requested CPUs are not available - requested 0-63, available: 0-3"
	or "Requested memory nodes are not available - requested 5,
	available: 0-1", as Docker's does. The fields work in *create* too.
	_cpu.realtimeRuntime_ and _realtimePeriod_ are refused: cgroup v2 has
	no real-time group budget.

*events* *--stats* [*--interval* _duration_] _id_
	Writes one line of JSON with the container's statistics, as runc's
	*events --stats* does and Podman's *stats* reads: _type_ *stats*, the
	_id_, and _data_ with _cpu.usage_ (_total_, _user_ and _kernel_
	nanoseconds of all the container's processes, those that have ended
	and linuxd's included, so that the total never falls), _cpu.throttling_
	(_periods_, _throttledPeriods_ and _throttledTime_, only while the
	container has a CPU quota, and each left out while it is 0, as
	runc's are),
	_memory.usage_ (the bytes charged, the most charged at once and the
	limit, which is the largest number when there is none), _pids_ (the
	threads and their limit, 0 when there is none) and _blkio_ (the bytes
	read and written, as _ioServiceBytesRecursive_ entries _read_ and
	_write_). _network_interfaces_ has an entry for each place of the
	container's network space, in the order of the places: its _name_ and
	_rx_bytes_, _rx_packets_, _rx_errors_, _rx_dropped_ and the _tx_
	figures, from the counters the kernel keeps for the place; a container
	on your own network lists none. It asks the keeper, so it works for
	a container that is created or running. *--interval* is read and
	ignored, with a line on the standard error, as the line is written
	once. *events* without *--stats* is refused.

*list* [*--format* *table*|*json*] [*--quiet*]
	Lists the containers in the root.

*run* [_create's options_] _id_
	Creates and starts the container, waits for process 1 and deletes
	it, passing the signals hull gets on. It exits with process 1's
	status.

*spec* [*--rootless*] [*--bundle* _dir_]
	Writes runc's example _config.json_ in the bundle.

*features*
	Writes what hull supports, in the OCI's JSON, with the annotations
	_org.dukovo.hull.version_, _org.dukovo.hull.namespace-paths_, the types
	a namespace's path may name (*cgroup,ipc,network,pid,user,uts*), and
	_org.dukovo.hull.sysctls_, the _linux.sysctl_ keys hull takes
	(*net.ipv4.ip_forward*, *net.ipv4.ip_local_port_range*,
	*net.ipv4.ip_unprivileged_port_start* and *net.ipv4.ping_group_range*),
	_org.dukovo.hull.cpu-fields_, the _linux.resources.cpu_ fields hull
	takes (*shares,quota,period,burst,cpus,mems,idle*), and
	_org.dukovo.hull.commands_, the commands beyond the lifecycle's
	(*pause,resume,ps*).

*image unpack* _layout_[:_tag_] _dir_
	Unpacks an image from an OCI image layout into _dir_/_layers_, a
	read-only Btrfs snapshot for each layer made from the one below it,
	named for its chain ID, and writes the top layer's chain ID. A second
	*image unpack* into _dir_ waits for the first. Extended attributes are
	kept, but *security.selinux* and POSIX access lists. A person's layers
	also go without the *security.* and *trusted.* ones, which only root
	may set: a file the image gave capabilities (*setcap*) has none then,
	as with rootless Podman on Linux. A sparse file is refused.

*image flaws* [*--json*] [*--refresh*|*--kept*] [*--osv* _file_] [*--service* _name_] _image_|_folder_
	Says which known flaws the packages inside an image have (KNOWN
	FLAWS OF AN IMAGE): a table of each package that has any, its
	version, the version that fixes it, how bad it is, and the
	advisories. _folder_ is an image's or a container's root folder; it
	starts with */*, *./* or *../*, or is *.* or *..*. Anything else is
	the name or ID of an image Podman knows. With *--service* _name_, the
	image is looked up in the store of the container service _name_, read
	from its file (*service*(8), *containers*(1)). For a service with an
	*account*, Podman is asked as that account, through Spark, and the
	image is read only in the service's state folder, through no link.
	Exits 3 when it finds a
	flaw.

*layer create* [*--parent* _parent_] _dir_
	Makes the Btrfs subvolume _dir_, empty, or a writable snapshot of the
	subvolume _parent_. It is what the storage driver of Podman (ADR
	0642) calls to make a layer. It fails, as *image unpack* does, for a
	folder that is not on Btrfs, and for a _dir_ that exists.

*layer apply* _dir_
	Unpacks the tar archive on the standard input, plain or compressed
	with gzip or zstd, into the layer _dir_, with the rules of *image
	unpack*: owners, modes and file types go in the attribute
	_user.containers.override_stat_, whiteouts take away what the layer
	below holds, and an entry that would leave _dir_ fails. It writes the
	sum of the sizes of the archive's entries, which is the size the
	storage library counts for the layer. A layer that fails is left as it
	is, for the caller to remove.

*layer remove* _dir_
	Removes the subvolume _dir_ with all it holds. It fails while a
	program has the folder open ("in use").

*network create* [*--subnet* _cidr_] [*--subnet6* _prefix_] _name_
	Makes a network, whose prefixes are kept in _networks/name.json_
	beneath *--root*. A container's network space joins it when the
	_org.dukovo.hull.network_ annotation names it. The name is 1 to 15
	letters, digits, *.*, *-* and *\_*. *--subnet* is an IPv4 prefix as
	_10.89.0.0/24_, with a length from 1 to 30, and *--subnet6* an IPv6
	one as _fd00:89::/64_, with a length from 1 to 120; each is kept as
	the address of its network, and one left out is the default's. It
	fails if the network exists, and for the name *default*, which is
	built in: 10.88.0.0/16 and fd00:88::/64, the gateway the first host of
	each. It fails for *none* too: that is what a container on no
	segment has for its network, and no network's name.

*network remove* _name_
	Removes a network's file. It fails for *default*, which stays, and
	for a network a container is on ("network NAME is in use by container
	ID").

*network list*
	Lists the networks, *default* first, in a table of NAME, SUBNET and
	SUBNET6.

*network inspect* _name_
	Writes the network as JSON: its _name_, _subnet_ and _subnet6_, and the
	_containers_ on it, each with its _id_, _ipv4_ and _ipv6_.

*network connect* [*--ip* _address_] _name_ _id_
	Puts the network space of a container on one more network, as the
	next place of the space: the first of *eth0*, *eth1*... that is free,
	with the next free host of each prefix, or with the IPv4 or IPv6
	address of *--ip* and the next free host of the other. The default
	route of *eth*_N_ has the metric 100 and _N_, as the first network's
	has, so that the networks with the lower numbers keep the default
	route. It fails, in Podman's words, if the container is on that
	network already ("container ID is already connected to network NAME:
	network is already connected"), for an address that is not a free host
	of the prefix, for one that is the gateway's, and for a container with
	8 places.

*network disconnect* _name_ _id_
	Takes the container's place on the network off, and no other. It fails
	for a container that is not on the network ("container ID is not
	connected to network NAME", as Podman says). The sockets of the place
	are of no use after, and a DHCP lease of the place is given back first.

*network publish* _id_ _host_:_container_[/_proto_]
	Has the machine's port _host_, TCP or with */udp* UDP, take what
	comes to it and give it to the container's port _container_, which
	sees the real client's address. The ports are 1 to 65535. It needs the
	receive right for the port, so that a port below your port range is
	refused. The machine itself reaches the port at once; other machines
	reach it as the firewall's rules allow (*firewall*(8)), and
	*elevate firewall allow tcp* _host_ opens it to them.

*network publish* _id_ [_address_:]_host_ _container_[/_proto_]
	The same, taking what comes to the machine's _address_ alone, as
	_127.0.0.1_ or _[::1]_, or to all its addresses of one family, for
	_0.0.0.0_ or _[::]_. Another address of the machine may have the same
	port for another container, or for another port of this one.

*network unpublish* _id_ [_address_:]_host_[/_proto_]
	Stops publishing the machine's port _host_, TCP unless */udp* is
	given, on _address_, as it was published, or on every address without
	one. Connections made through it go on.

*connect*, *disconnect*, *publish* and *unpublish* act on a container
that is running or created, which holds its network space, and are
refused ("container not running") for one that is not. They are refused
for a container on your own network ("the container is on the person's
own network, and has no network space of its own to change") and for one
that joined another process's network by a path ("the container shares the
network of process N; change that one's").

# CHECKPOINT AND RESTORE

*hull checkpoint* writes a container's state to an image, and *hull
restore* makes the container again from one: on the same machine, after a
reboot, or on another Dukovo machine whose processor has what the image
names. Podman's *podman container checkpoint* and *restore* run them
(ADR 0959). The kernel reads the state of the frozen container as records
and makes objects again from records; hull walks the container and writes
and reads the image (ADR 0952).

*Restore only images you trust.* An image is read as untrusted input, and
restore gives a container nothing that *create* from the same bundle could
not: credentials stay within the user map and the bounding set,
_memory.jit_ is left off unless the keeper allowed it, the bundle's
seccomp filter is the first filter of every thread's chain, files open
through the container's view, and memory counts against the container's
limit. But a restored image runs with the container's rights, as CRIU's
does, as the programs in it did.

*checkpoint* [*--image-path* _dir_] [*--work-path* _dir_] [*--leave-running*] [*--pre-dump*] [*--parent-path* _dir_] [*--tcp-established*] [*--file-locks*] [*--manage-cgroups-mode* _mode_] _id_
	*--image-path* is where the image goes, by default _./checkpoint_,
	and *--work-path* where _dump.log_ and the statistics go, by default
	the image path. Both are made with mode 0700, and the image files
	with 0600, as the image holds the container's memory. An image
	already there is replaced: it is gone from when the first file is
	written, though the checkpoint should fail.

	A container in its maker's IPC namespace, whose System V objects
	are the machine's _/devices/shm_, in the IPC namespace of another
	process, whose objects are that process's, or in the pid namespace
	of another process, which a restore cannot number processes in, is
	refused before anything is frozen; so is, when it is met, a
	network socket of a container on the person's own network.

	The steps, in order: freeze the container's domain if it is not
	paused already, failing if its threads do not stop within 10 s;
	settle it (ADR 0953), waiting up to 5 s for every thread to come
	to rest, and, if some do not, thaw it and fail with how many did
	not; unless this is a pre-dump, make the container's own network
	space quiet (ADR 0958); read every process and, in a full
	checkpoint, ask *linuxd* for its netlink sockets (*linuxd*(8)),
	refusing with a reason, before anything large is written, what
	no record carries; and write the image, _hull.json_ last.
	Without *--leave-running* and *--pre-dump*, the image is synced
	to its disk, and the container's domain then stopped with its
	network space still quiet, so that no FIN or RST goes out, and
	the container is deleted. With them, or when the checkpoint
	fails, the network space is let speak again and the container
	thawed, or left frozen if it was paused. A checkpoint that fails
	removes the image's files it made. A container restored with
	*--frozen* is refused until it is resumed.

	*--leave-running*
		Keeps the container running afterwards.

	*--pre-dump*
		Writes the memory and starts noting which pages are written
		(ADR 0955), with the container running again as soon as the
		dump ends, and leaves it running. It writes no records of
		processes and files, which the final dump does. A later
		checkpoint with *--parent-path*, a pre-dump too or the final
		dump, writes only the private pages written since; shared
		memory is written whole each time.

	*--parent-path* _dir_
		The image of an earlier *--pre-dump* of the same container,
		which this image builds on, by a path relative to
		*--image-path* as runc's is. It must be _../NAME_, a folder
		beside *--image-path*, as Podman keeps its pre-checkpoint:
		hull refuses any other path, at the checkpoint and again when
		a restore reads the parent that _hull.json_ names. The new
		image names it, and lists the pages it takes from it. A
		restore reads through the chain, of at most 16 pre-dumps; a
		checkpoint that would make a longer one, or write over an
		image of the chain, is refused. It should be the
		container's last pre-dump, with no other checkpoint that had
		a parent, and none that failed, since: otherwise which pages
		were written since is not known, and every page is written,
		as _dump.log_ says.

	*--tcp-established*
		Carries established TCP connections (ADR 0958), those that
		wait for a listening socket's _accept_ too. Without it, a
		container with one is refused, naming it.

	*--file-locks*
		Carries the file locks the container holds (_flock_, record
		and open-description locks). Without it, a held lock refuses
		the checkpoint.

	*--manage-cgroups-mode* _mode_
		Read and ignored: hull has no control groups. A mode other
		than *soft*, *full*, *strict* or *ignore* is an error, as
		runc's is.

	*--auto-dedup* and *--tcp-skip-in-flight* are read and do nothing.
	*--ext-unix-sk*, *--shell-job*, *--lazy-pages*, *--page-server*,
	*--status-fd* and *--empty-ns* are refused, each with a sentence that
	says why. Any other option fails with the usage lines.

*restore* [*--image-path* _dir_] [*--work-path* _dir_] [*--bundle* _dir_] [*--detach*] [*--pid-file* _file_] [*--console-socket* _socket_] [*--frozen*] [*--tcp-established*] [*--file-locks*] [*--manage-cgroups-mode* _mode_] _id_
	Reads the image in *--image-path*, by default _./checkpoint_,
	and makes the container _id_ from the bundle's _config.json_,
	checking what *create* checks and building what it builds: the
	domain with the limits of _linux.resources_, the number space,
	with its clocks' offsets set so that they read what they read at
	the checkpoint, the user map, the host name, as *create* names
	it, the view, the memory filesystems, *linuxd* and the keeper.
	The keeper then freezes the empty domain and quiets its own
	network space, if it has one; makes the processes in tree
	order, at their numbers; gives *linuxd* its state
	(*linuxd*(8)); makes the System V objects, then each process's
	memory and threads; makes the open files and their locks, and
	the inet sockets unless *--frozen*, then the epoll entries; and,
	unless *--frozen*, lets the network space speak again and thaws
	the container. Any failure ends the domain and removes what was
	made, and _restore.log_ in *--work-path* says which record
	failed and why; _stats-restore_ goes there too. It refuses a
	pre-dump, an image of a newer format or whose kernel records are
	of another version, a parent that is missing or not _../NAME_, a
	mapped file whose SHA-256 changed, a processor that lacks an
	extended state component or a feature the image names, and an
	image that holds an established TCP connection or a lock it was
	not asked to take. It refuses an image whose processes have another
	filter than the bundle asks for, and so one that an older hull made
	of a container with _process.noNewPrivileges_ and no
	_linux.seccomp_: that hull gave such a container no filter, and its
	processes no _no\_new\_privs_, so make the container again.

	*--pid-file* gets process 1's number as the machine sees it, as
	*create* writes it. With *--detach* (*-d*), hull returns once the
	container is made, with the keeper as process 1's parent, so that
	*hull-monitor*(8) follows it; without it, hull waits for process 1,
	passing signals on to it as *run* does, then deletes the container
	and exits with process 1's status. With a terminal, a new
	pseudo-terminal's main side is sent to *--console-socket*, as
	*create*'s. *-b* is *--bundle*.

	*--frozen*
		Dukovo's own. Leaves the container frozen with its network
		space quiet and its inet sockets not yet made; *state* says
		*paused*. *resume* then makes the sockets, lets the space speak
		again and thaws it. Podman restores this way because it makes
		the container's network after hull has made the container
		(ADR 0959).

	*--tcp-established*
		Makes the established connections again.

	*--file-locks*
		Takes the file locks again.

	*--manage-cgroups-mode* _mode_
		Read and ignored, as at *checkpoint*.

	*--auto-dedup*, *--no-subreaper*, *--no-pivot*, *--no-new-keyring*,
	*--lsm-profile* and *--lsm-mount-context* are read and do nothing.
	*--ext-unix-sk*, *--shell-job*, *--lazy-pages*, *--empty-ns* and
	*--tcp-close* are refused, each with a sentence that says why:
	*--tcp-close* because hull makes each established connection again,
	with *--tcp-established*, or refuses the image. Any other option
	fails with the usage lines.

## The image

The image is a folder of files in hull's own format, version 1, which only
hull reads; it is not CRIU's.

[[ *File*
:[ *Holds*
|  _hull.json_
:  The format, the record versions of hull and the kernel, the container's ID, the options, the clocks (monotonic, boottime and realtime), the processor (extended state components and feature bits), the page size, the parent image and the process tree
|  _process-N.rec_, _thread-N-T.rec_
:  The records of process N and of its thread T, as *radix-checkpoint*(2) defines them
|  _memory-N.json_, _pages-N.img_
:  Process N's mappings and where each one's pages are, and its own pages
|  _shared-K.img_
:  The pages of shared memory by token K, but not those of a memory file or a System V segment, which _files.img_ holds
|  _files.json_, _files.img_
:  The open files by token, which slots of which processes hold each, and their bulk data
|  _ipc.json_
:  The System V segments and semaphore sets, a segment's bytes in _files.img_
|  _linuxd.json_
:  *linuxd*'s netlink sockets, each joined to the file of it in _files.json_ by the file's node number
|  _sockets.json_
:  The inet sockets
|  _mapped.json_
:  The SHA-256 of every file a private mapping reads
|  _stats-dump_, _stats-restore_
:  CRIU's statistics image, for *podman --print-stats*, in the work folder

_hull.json_ is written last: an image without it was not finished, and
Podman looks for it before a restore. _dump.log_ and _restore.log_ in the
work folder say what was written, refused or slow. A restore refuses an
image whose files are missing, truncated or not what they should be; hull
reads each file with its size bounded and every number checked.

## What is carried, and what is not

Carried: every process, at its number in its tree, groups and sessions,
with its threads, registers, signal state, timers, limits, credentials and
seccomp filters; memory, with the pages processes share after *fork* still
shared; shared mappings of files, by the file's path, as what is stored
there is in the file and not in the image; open files, pipes, Unix sockets with the descriptors in flight in
them, event files, epoll sets, memory files, file locks, System V segments
and semaphores; the netlink sockets *linuxd* serves, each of which takes
the network space of the first process that calls on it after a restore;
TCP connections, listeners and UDP sockets; the monotonic and boottime
clocks, which carry on from where the checkpoint left them (a timer due in
5 s is due 5 s after the restore), while the realtime clock is the
machine's; the container's console, on a new pseudo-terminal, and the
pseudo-terminals its programs opened, at the same _/dev/pts_ numbers; and
the sysctls its programs wrote in a network space of its own, but those
the bundle's _linux.sysctl_ names, which keep the bundle's value, as
*create* sets them.

Process 1's standard input, output and error that come from outside the
container are carried as standard descriptors, not as what they are: a
pipe, socket or terminal whose other end no process of the container
holds, and a file opened by a path of the machine's, such as the one a
shell's *>* opened for *create*, whose path names another file in the
container's view, or none. The restored process 1, and any process that
shares the same open file, holds in its place the descriptor of that
number that *restore* was given, as CRIU's *--inherit-fd* gives one, and
the file is not opened again by its path; _dump.log_ names each such file.
A pipe, socket or terminal from outside that process 1 does not hold as
its 0, 1 or 2 is refused. A connected Unix stream socket whose other end was closed,
or shut both ways, is not from outside: *restore* makes the connection
again, puts back what was left to read and then closes the other end, so
the socket reads that, then the end, and its writes fail with EPIPE, as
they did.

Not carried, and refused with a message that names it: a traced process; a
process waiting for a *vfork* child; a process in a number space made
inside the container; a window, a device or a ring a process holds; a
mapping of frames, a ring or a device; a shared mapping of a file that was
removed, or is no longer at the path it was opened by; ping sockets; a TCP socket neither
listening nor connected, or a connection being made, ended or reset; a TCP
connection through the machine's own stacks rather than the container's
network space, such as one a published port took on the machine's
loopback or one to the gateway, which carries it to the machine; device files;
a FUSE file of a server other than the container's own; a Unix socket
bound to a name that is not an absolute path; a Unix socket whose queue
holds the credentials of a process outside the container; a deleted file
of more than 1 MiB; a System V segment no process attaches, or that a
process maps only part of; and a process *exec* started, whose parent is
the keeper.

Left out without a refusal: the files of the container's memory
filesystems (_/dev/shm_ and _tmpfs_ mounts), which a restore makes empty,
so that a file a process holds open or maps there fails the restore; CPU
times, which start again from zero; the datagrams queued in a UDP socket;
inotify's queued events; a folder listing's position; the host and
domain names a container's programs set, which a restore names as
*create* does; the routes and addresses a container's programs added; the
connections the stack drops (half-open and TIME-WAIT); and the content of
a _/proc_ file, which is read again. The console that *create* makes for a
container with a terminal still comes from the machine's pseudo-terminals.

# GLOBAL OPTIONS

*--root* _dir_
	Where the state folders are, by default _/tmp/hull_, in the person's
	own _/tmp_, which goes when the machine stops, and for root
	_/system/state/hull_. No container sees this folder or the default
	one, whose files hull trusts: where a bind mount or the root filesystem
	holds one, an empty read-only folder is in its place, and a bind of the
	folder itself, or of something in it, is refused.

*--log* _file_, *--log-format* *text*|*json*
	Where failures and notes are written as well, in lines as runc's
	logrus writes them.

*--debug*, *--systemd-cgroup*, *--rootless*
	Read as runc reads them. A container's cgroup path is not used: its
	domain is named for its ID (see THE KEEPER).

*--version*, *-v*
	Prints Hull's version and the version of the runtime specification
	it follows, in two lines as runc prints them, which Podman shows in
	*podman info*.

# DEVICES, MASKED PATHS AND MOUNT OPTIONS

*Devices.* Every container has _null_, _zero_, _full_, _random_, _urandom_,
_tty_ and _ptmx_ in its _/dev_. A device of _linux.devices_ is the node of
_/devices_, or of a folder in it, that has its type, _major_ and _minor_,
whatever the last part of its _path_ is; *create* fails if there is none.
Only a few nodes have numbers, the memory devices and the terminals among
them, and the others show 0:0. A disk, or any other of these, is given by
its path, with a bind mount of _/devices/NAME_, which is what Podman's
*--device* makes. An older Podman of Dukovo's wrote such a device into
_linux.devices_ for a container of root's, which *create* refuses for its
number 0:0: remove that container and make it again with the same
*--device*. The rules of _linux.resources.devices_ say what a
container may do with each device of _linux.devices_: one that they do not
let it write is read-only, one that they do not let it read is left out, and
a rule for a device that is not in _linux.devices_ gives nothing. The last
two are noted in the log.

*Masked and read-only paths.* A path of _linux.maskedPaths_ hides a folder
with all that is mounted in it. A path of _linux.readonlyPaths_ takes the
right to write from what is mounted there, and not from the mounts beneath
it. Both work on a _tmpfs_ and on _/dev/shm_ as on a folder of the root
filesystem. What is inside linuxd's _/proc_ and _/sys_ cannot be changed one
by one, so a path there is left with a note. *create* fails for a path that
it cannot mask or make read-only: one inside a _/dev/shm_ that is not the
container's own or inside _/dev/pts_, _/dev/pts_ itself as a read-only path,
and _/_.

*Mount options.* A bind mount or a _tmpfs_ may be read-only (*ro*). Programs,
set-ID files, device nodes and symbolic links work in every mount: *noexec*,
*nosuid*, *nodev*, *nosymfollow* and their recursive forms are read and have
no effect, *features* does not list them, and *create* notes them in the log
for the mounts outside _/dev_. _process.noNewPrivileges_ keeps set-ID programs
from gaining rights in the whole container.

# NAMESPACES AND NETWORKS

*A namespace with a path.* A namespace of _linux.namespaces_ whose _path_
is _/proc/PID/ns/NAME_ or _/proc/self/ns/NAME_ puts the container in
that process's namespace of the type, found through
*radix-process*(2)'s *namespace_of*, as runc joins it. The types are
*network* (_net_), *pid*, *user*, *uts*, *ipc* and *cgroup*, and the link's
name must be the type's, as the specification asks. The process must be
one of yours, as the kernel gives a process's namespaces to its own person
alone, and _self_ is hull's own. A path of any other form is refused, and
so is a _mount_ path: hull builds the container's root in the mount
namespace it has, and cannot do that inside another process's. A user
namespace joined by a path has its own map, so _uidMappings_ and
_gidMappings_ are refused with it, and a uts namespace joined has the
names it has, so _hostname_ and _domainname_ are refused. A joined ipc
namespace gives the container a _/dev/shm_ of its own, as a namespace made
new does.

*A network of its own.* A _network_ namespace without a path is a network
space (*radix-network-space*(2)) made for the container, on the segment
that the annotation _org.dukovo.hull.network_ names, *default* if it is
left out or empty. The value *none* makes the space with *lo* alone, on
no segment: *network connect* puts it on one later. The annotation
_org.dukovo.hull.ports_ lists ports to
publish, _HOST:CONTAINER_ and _/udp_ for UDP (TCP otherwise), separated by
commas, as _8080:80,8053:53/udp_; a machine port listed twice is refused.
A container on a segment has *lo* and *eth0* with its address on it, reaches
the other containers of the segment by theirs, and reaches the machine at
the segment's gateway, the first host: its resolver at port 53 and any
other port at the machine's own address. *hull network* changes it while
the container lives. A container on several networks has a place for each,
*eth0*, *eth1*..., and a default route through the one with the lowest
metric. Both annotations are refused for a container that
joined another process's network or has none of its own. A _network_
namespace left out is your own network: the container shares the
machine's addresses and ports, and none of the *network* commands applies.

The network of a path is that process's space, and it is the process's to
change, so *network connect*, *disconnect*, *publish* and *unpublish*
refuse it.

*A network of the LAN.* Podman's *macvlan* and *ipvlan* networks, made
through *hull-network*(8), give the container a place on a segment of the
machine's LAN, at an address of the LAN. A container on a macvlan network
with no subnet (*--ipam-driver dhcp*) gets its address from the LAN's DHCP
server: the keeper runs a DHCP client for each such place, in the
container's own space and on that place's link alone, which asks with the
container's host name (or its short ID), renews the lease at half its time
and asks any server at seven eighths of it, takes the address away when the
lease ends or is refused, and gives the lease back when the container stops
or the network is disconnected with *network disconnect*. The lease's
router is the place's gateway, and its DNS servers are put in the
container's _/etc/resolv.conf_ and changed there with the lease. *start*
waits ten seconds for the first lease of each, and fails before the program
runs without it: "no DHCP lease for eth1 on SEGMENT within 10 s", where
the segment of a LAN network is *lan* and the first 12 characters of the
network's ID, as *podman network ls* shows it. A network connected while
the container runs is found within a second, and its client starts then.

*Sysctls.* _linux.sysctl_ takes the four settings a network space has:
*net.ipv4.ip_forward* (0 or 1), *net.ipv4.ip_local_port_range* (two
ports from 1 to 65535, the first not above the last),
*net.ipv4.ip_unprivileged_port_start* (a port from 0 to 65535) and
*net.ipv4.ping_group_range* (two group numbers). They are set in the
container's space, or in the one it joined, before the program runs. A
container on your own network takes *net.ipv4.ping_group_range*, which
Podman sets for every container, and records it, and refuses the other
three; every other key is refused, with the ones hull takes named. The
_/proc/sys/net/ipv4_ files of the container show them (*linuxd*(8)).

# MEMORY FILESYSTEMS

Each _tmpfs_ mount is a memory filesystem of its own, and so is _/dev/shm_
when the container has an ipc namespace of its own. What the container
writes there counts against its memory limit, and its option *size=*_n_,
in bytes or with *k*, *m* or *g*, is the most its files hold: a write past
either fails with ENOSPC. *podman run --shm-size* and *--tmpfs* set it.
System V shared memory counts against the memory limit alone, as on Linux.
A page a program maps counts once more for each process that maps it, which
it does not on Linux (*radix-containers*(7)): a program that fills a mapping
of its _/dev/shm_ needs a memory limit of twice that size.
The folder is root's, with the mode 1777. hull takes *mode=*, *uid=*,
*gid=*, *nr_inodes=* and a *size=* in percent and changes nothing for
them, and says so in its log, but for the mode of _/dev_.

# THE KEEPER

*create* starts a keeper, *hull keeper*, which holds what the container
is made of for as long as it lives: process 1, its view, its domain and
spaces, and linuxd. It makes process 1 when *create* asks, as a process
ends with the one that made it and *create* ends first. The other
commands ask it, on a socket in the state folder that only you may use,
to start process 1, to start *exec*'s
processes and say when they end, to signal every process, to set new
limits, to freeze and thaw the domain, to list its processes, to read the
domain's figures and to stop. It starts
linuxd again when linuxd ends, at most five times a minute; one that ends
more often is given up, and the container goes on with a _/proc_ and a
_/sys_ that fail with ENOTCONN and without the calls linuxd answers
(ENOSYS). linuxd goes on in a container whose programs have used all its
memory limit: it may take up to 16 MiB past it, which
_memory.usage_ then shows. When
process 1 ends it ends the container's other processes, as Linux does
when a namespace's init ends. A container does not outlive its keeper: if
the keeper is killed, linuxd ends every process of the container's domain
(*linuxd*(8)). A container that others joined by a path, as a pod's do,
is in a domain of its own, and lives on when one of theirs ends so.

The container's domain, which *ps*(1) shows, is named for its ID. A name
has at most 23 bytes, so a longer ID gives its first 14, a *-* and 8
hexadecimal digits, a hash of *--root* and the ID, which tells apart two
that start alike.

There is no *hull-init*: process 1 waits unstarted, its filter set, and
the keeper runs the container's program in it.

# STATE FOLDER

_<root>/<id>/_ holds:

_state.json_
	The status, process 1's and the keeper's numbers and when each was
	made, the domain's path and its _domain\_id_ (*radix-proc*(5)), the
	bundle and the annotations, written whole each time. A state without
	those times and that ID, of an older hull, is of a container that ended
	with the system it ran on, and *state* says *stopped* of it.

_lock_
	Taken by each command that changes the container.

_config.json_, _process.json_
	The container's configuration and the program *start* runs.

_mounts_
	The mount list linuxd shows in _/proc/self/mounts_.

_keeper_, _keeper.log_
	The keeper's socket, and what the keeper says when something fails
	after *create*.

The folder _<root>/networks/_ beside the containers' holds _name.json_,
the prefixes of each network that *network create* made. No container's ID
may be *networks*.

# ROOT CONTAINERS' BIND MOUNTS

Podman keeps the source path of a bind mount, and hull follows its links
again at every start. For a container that hull runs as root and that carries
the annotation *io.dukovo.asker=*_NAME_, which *containers*(1) and Podman set
on a root container an administrator asks for with *elevate*(8), hull checks
every bind source at *create* and at each start (ADR 1156):

- no part of the path is a symbolic link;
- every part is owned by root or _NAME_, and writable by neither group nor
  others;
- the path does not end at _/_, _/users_, _/shared_, _/shared/services_ or
  _/volumes_, nor under _/system_, _/kernel_, _/devices_, _/processes_,
  _/applications_, _/boot_, _/snapshots_ or _/shared/services/\*_;
- it is no volume that holds a Dukovo system, nor under a volume's
  _@_ subvolumes, such as its snapshots;
- under _/users/X_, _X_ is _NAME_.

The refusal names the folder and the rule. A root container without the
annotation, such as a container service with no account, is bounded by its
service's view and is not checked so.

# KNOWN FLAWS OF AN IMAGE

*hull image flaws* reads the packages an image's folder holds and
matches them with OSV's advisories (ADR 0647), as *bundle*(1) matches a
bundle's components (FLAWS there).

For an image's name or ID, hull asks Podman for the top layer's folder,
_GraphDriver.Data.Dir_ of *podman image inspect*: that folder holds the
whole image, as each layer is a snapshot of the one below it. It is the
one place hull runs Podman. Without Podman, an image is refused with
"give a folder, or install Podman".

The release comes from _etc/os-release_ (else _usr/lib/os-release_), its
_ID_ and _VERSION_ID_: *alpine* is OSV's *Alpine:v3.22* for 3.22.1,
*debian* is *Debian:13*, *ubuntu* is *Ubuntu:24.04*, which matches OSV's
*Ubuntu:24.04:LTS*. Another distribution is refused, and so is a release
whose _os-release_ gives no _VERSION_ID_. The packages are Alpine's
_lib/apk/db/installed_, and Debian's and Ubuntu's _var/lib/dpkg/status_
and each file of _var/lib/dpkg/status.d_, as a distroless image keeps
them, those whose _Status_ is *installed*. The rpm database is not read.
No file is read through a link inside the image's folder: each part of a
path beneath it is opened without following a link, as a link in the
image may lead anywhere on this machine. That refuses a link, which for
_etc/os-release_ means that _usr/lib/os-release_ is read instead. The
folder itself is opened that way for its last name only: a link in a
name above it is followed. A file is read only up to 64 MiB, and the
files of _var/lib/dpkg/status.d_ together too; a folder of more than
100000 names is refused.

OSV names a package of Alpine by its origin (the _o:_ line of the
database, *curl* for *libcurl*), and a package of Debian or Ubuntu by its
source package (_Source:_, with its version when that differs, so *libc6*
2.41-12+b1 is *glibc* 2.41-12). The first line counts these source
packages, each with its version, not the image's own. The table's
PACKAGE is that name, with the image's own names for what is built from
it in brackets, and VERSION is that package's version, which is ordered as *apk* orders Alpine's
versions and *dpkg* Debian's, Ubuntu's included. FIXED is the newest of
the versions that fix the package's advisories, or *-* when one of them
has no fix; SEVERITY is the worst of their CVSS 3 scores. An advisory
with none is *critical* when its ID starts with _MAL-_ (OpenSSF's records
of malicious code), else the word of its *Ubuntu* severity entry (*negligible*
is *low*), else the word of its _database_specific_ _severity_, and
*unknown* when it has none. CVSS 4 scores are not read. Advisories that
are withdrawn are left out.

*Nothing about the image leaves this machine.* OSV's whole export for the
distribution (*https://osv-vulnerabilities.storage.googleapis.com/*
_Alpine_*/all.zip*; _Debian_, _Ubuntu_) is fetched over HTTPS and matched
here. It is kept as _Alpine.zip_ in _~/.cache/hull/osv_, and for root in
_/system/state/hull/osv_. A copy under a day old is used as it is;
*--refresh* fetches a new one anyway. With no network, an older copy is
used, the date of it is on the output's first line, and a note on the
standard error says why a new one was not fetched; with no copy at all
the command fails. *--kept* never fetches: it reads the copy there is,
whatever its age, and fails when there is none. A fetch first removes what
one that was ended left unfinished. The Ubuntu export is about 1 GB: it is
fetched once a day at most, and read without being held in memory. A file in an export
that cannot be read is counted on the standard error and the rest are
used.

*--osv* _file_ reads that export instead, and never fetches: for a
machine that has no network, and for tests, which name an export made in
the shape of OSV's own.

*--json* prints one line of JSON (ADR 0541) in place of the table:

*image*, *release*, *packages*
	The argument, OSV's name for the release, and how many packages the
	image holds.

*osv*
	An object: *made*, when the copy of the export was fetched;
	*advisories*, how many it holds; *unreadable*, how many files in it
	could not be read; and *not_fetched*, why a newer copy was not
	fetched when one was tried, or *null*.

*flaws*
	Each package that has any, an object: *package* and *version*, as
	the table's; *installed*, the image's own names for it; *fixed* and
	*severity*, as the table's (*null* for no fix); and *advisories*,
	each an object with *id*, *aliases*, *severity*, *summary* and
	*fixed*, the worst first.

# EXIT STATUS

0 when the command did what was asked; *run* and *exec* without
*--detach* exit with the status of their process, 128 and the signal's
number for one a signal ended. *image flaws* exits 0 when it found no
known flaw and 3 when it found some. 1 on any failure, whose message is
on the standard error and in the *--log* file.

# EXAMPLES

```
$ top=$(hull image unpack ./busybox-layout ~/containers)
$ mkdir box && cd box && hull spec --rootless
$ sed -i "s|\"rootfs\"|\"$HOME/containers/layers/$top\"|" config.json
$ hull run demo
```

The same bundle on a network of its own, with the container's port 80 at
the machine's port 8080, shown by *state*. _hull spec --rootless_ names a
*network* namespace, so the container is on *default* when it is made;
*create* needs no terminal without *--console-socket*:

```
$ sed -i 's/"terminal": true/"terminal": false/' config.json
$ hull network create --subnet 10.89.0.0/24 lab
$ hull create demo
$ hull network disconnect default demo
$ hull network connect --ip 10.89.0.10 lab demo
$ hull network publish demo 8080:80
$ hull state demo
```

An image's known flaws, from its folder, as a script reads them:

```
$ hull image flaws ~/containers/layers/$top
Alpine:v3.22: 1 of 14 source packages have known flaws, by OSV's list of 2026-11-30.
PACKAGE         VERSION    FIXED      SEVERITY  ADVISORIES
curl (libcurl)  8.14.1-r1  8.14.1-r4  high      ALPINE-CVE-2026-6276
$ hull image flaws --json ~/containers/layers/$top | jq '.flaws[].package'
```

# SEE ALSO

*hull-monitor*(8), *firewall*(8), *linux*(1), *linuxd*(8),
*radix-checkpoint*(2), *radix-containers*(7), *radix-linux*(7),
*radix-network-space*(2), *radix-process*(2), *radix-resource-domain*(2),
*systools*(1)
