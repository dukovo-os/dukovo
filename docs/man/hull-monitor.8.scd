hull-monitor(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hull-monitor - watch a container for Podman, as conmon does

# SYNOPSIS

*hull-monitor* *-c* _id_ *-u* _uuid_ *-r* _runtime_ [_option_...]

# DESCRIPTION

hull-monitor is the program Podman starts in the place of conmon 2.2.1
(ADR 0636). It takes conmon's command line, makes the pipes, files and
sockets that conmon makes, and speaks the protocol Podman 6.2.1 speaks
to it, so that Podman needs no change to run its containers on *hull*(1).
It is not a command for a person to run. It lives for as long as its
container does: it starts the runtime, tells Podman the container's
process, carries the container's output to the log and to the people
attached, carries their input back, and when the container ends it
leaves the files that say how.

The options are conmon's, all of them read as GLib reads them: a long
option's value is the next argument whatever it starts with, a short
option's value is never the rest of its word, and an operand is ignored,
which is how *--api-version* 1 works, as a flag and a stray operand. The
ones Podman 6.2.1 passes are honored; the others are read and kept, except
*--seccomp-notify-socket* and the *journald* log driver, which are
refused with conmon's own text. A line that is not accepted ends the
monitor with status 1 and conmon's message on its standard error.

*--version* and *--help* print what conmon prints and end with status 0.

# START

Unless *--sync* is given, the monitor forks and its parent writes
*--conmon-pidfile*, the child's number, and ends, so that Podman, which
waits for its child, goes on. The child leads a session of its own, points
its standard streams at _/dev/null_, as conmon's does, takes the pipes
Podman made, and becomes the subreaper of its descendants, so that the end
of the container's process is seen whoever its parent was. Podman reads
the standard error of a container's monitor with a terminal until its end,
which a child that kept it would hold back for as long as the container
runs. With the *passthrough* log driver the child keeps its streams, which
are the container's.

The pipes are seqpacket pairs whose numbers the environment gives:

_\_OCI\_SYNCPIPE_
	Where the monitor says what became of the container, one line of
	JSON for each thing.

_\_OCI\_STARTPIPE_
	Where Podman writes one byte when it has put the monitor in its
	cgroup. The monitor reads it before it does anything else. For an
	exec session with *--exec-attach* it waits for a second byte before it
	runs the runtime, so that Podman can attach first and no output is
	lost.

_\_OCI\_ATTACHPIPE_
	For an exec session with *--exec-attach*: the monitor writes
	*{"data": 0}* when the attach socket is ready.

The runtime is run as

```
RUNTIME [--systemd-cgroup] [RUNTIME-ARG...] create --bundle BUNDLE
    --pid-file FILE [--no-pivot] [--no-new-keyring] [RUNTIME-OPT...]
    [--console-socket SOCKET] ID
```

or, for an exec session, with *exec* *--pid-file* _file_ *--process*
_spec_ *--detach* in the place of the create's own arguments, or, with
*--restore*, *restore*. Podman's *--preserve-fds* reaches it as
*--runtime-opt*, and the descriptors it names stay open in the runtime,
since the monitor opens every other descriptor it holds with
close-on-exec.

# THE SYNC PIPE

The monitor writes the container's process number as *{"data": PID}* once
the runtime's create has succeeded and the pid file is read. A failure
before that is *{"data": -1, "message": TEXT}*, where the text is what the
runtime wrote on its standard error (up to 8191 bytes), escaped as conmon
escapes it. After the number the pipe is closed, unless the session is an
exec, whose last line is *{"data": CODE}* with the command's exit
status, or -1 and *command timed out* when *--timeout* killed it. The
key is *data* from API version 1, which is every version Podman 6.2.1
passes; the older keys, *pid* and *exit_code*, are kept for the old
version.

# OUTPUT AND INPUT

Without *-t*, the runtime's standard output and standard error are pipes
that the container inherits, and the monitor reads both. With *-t* the
monitor makes a socket named *conmon-term.*_pid_ in the temporary folder
(*TMPDIR*, else _/tmp_), as conmon does, tells the runtime of it with *--console-socket*, and takes the terminal's
master from the message the runtime sends it with the descriptor
attached. The socket is a *SOCK_SEQPACKET* socket, where conmon's is a
stream socket. With *-i* the container has input, a pipe or the
terminal.

*--log* names the driver: *k8s-file:*_path_ writes the log (*LOG*
below), *none:* reads the output and drops it, and *passthrough:* leaves
the container the monitor's own standard streams and makes no attach
socket. *journald:* is refused until Dukovo has a journal to give it to.

## Log

Each line of the *k8s-file* log is the time in the monitor's zone with
nine digits of nanoseconds, the stream (*stdout* or *stderr*), *F* for a
line that ended in a newline or *P* for a partial one, and the text. A
partial line is the end of a read that had no newline; it gets a newline
of its own, and the rest of the line is the next record, with its own
time.

*--log-size-max* limits the file: a record that would pass it starts a
new file in the place of the old one, or with *--log-rotate* the old one
becomes _path_.1 and the older backups move up, as many as
*--log-max-files* say. *--log-global-size-max* stops the writing for good.
A log that cannot be written is a warning on the monitor's standard
error, and its bytes are lost. So is a new file that cannot be started: a
truncation then empties the old file in place, and where that fails too, or
a rotation does, the old file grows, a new one is tried again after each
tenth of *--log-size-max*, and the container and its monitor go on. Of a row
of such failures only the first is told.

# THE ATTACH SOCKET AND THE CTL FIFO

*attach* in the bundle folder is a *SOCK_SEQPACKET* socket of mode 0700,
and *ctl* beside it is a fifo. Without *--full-attach* the socket is
behind the symlink *--socket-dir-path*/_uuid_ that points to the bundle,
which the monitor removes when it ends. A path that does not fit the
socket address, 107 bytes, is bound by the socket's name from the bundle
folder.

To each client the monitor sends one record for each read of the
container's output: the byte 2 for standard output or 3 for standard
error, then up to 8192 bytes. A container with a terminal has one stream,
2. A client that cannot take a record at once loses it, and the container
goes on. What a client sends is raw bytes, which go to the container's
input as they come; a client that ends closes the input when *-i* was
given and *--leave-stdin-open* was not, but never a terminal's. A client
that ends what it sends still gets the output until it closes, as Podman
ends its side at once when it attaches with no input. A client that both
ends what it sends and closes is dropped at once.

A terminal that no process of the container holds open is read again a
tenth of a second later, since the container may open it again.

An exec session on a terminal goes on when its clients have gone, as
conmon's does, unless the process in *--exec-process-spec* has the variable
*HULL\_EXEC\_HANGS\_UP=1* in its environment, as the shells of
*containers*(1) and *devbox*(1) have. Then, once a client has come and the
last one has gone, the monitor closes the terminal's master and sends SIGHUP
to the *hull exec* it started, which has the process and what it started
hung up (*hull*(1)). A process that has not ended 5 seconds later is killed,
and its status is 137. A session no client has come to yet is left alone.

The fifo takes lines of three numbers: *1* _height_ _width_ sets the
terminal's size, and *2* 0 0 reopens the log, which a rotation tool asks
for. *11*, *12* and *13* drive the health check timer (see HEALTH CHECKS).
A line that is not one of these is a warning, and so is a line too long to
be one.

# HEALTH CHECKS

The monitor keeps a container's health check timer, which systemd keeps
on Linux. *--healthcheck-command* _path_ and its
*--healthcheck-command-arg*s name the command that runs one check, which
Podman makes *podman healthcheck run --ignore-result* _id_ with its global
options. Podman drives the timer with lines on the *ctl* fifo:

*11* _milliseconds_ _startup_
	Sets the timer: a check runs that long after the last one ended. It
	replaces any timer before, and runs nothing until it is started.
	_startup_ is 1 for the startup check's timer and 0 for the regular
	one.

*12* 0 0
	Starts the timer: a check runs at once, or as soon as the running one
	ends.

*13* _startup_ 0
	Stops the timer if it is the one _startup_ names. A check that runs
	finishes.

One check runs at a time, with no terminal and its output dropped. A
container whose log passes through has the *ctl* fifo all the same when it
has a health check command. The timer ends with the container.

# THE END

When the container's process ends, the monitor reads what is left of its
output and writes the exit files, each whole by a rename: *--persist-dir*/*exit*
and *--exit-dir*/_id_ hold the status as decimal text with no newline. The
status is the exit code, 128 and the signal's number for a process a
signal ended, or -1 for a container that *--timeout* killed. An exec
session also writes its line to the sync pipe, and the monitor ends with
that exit code. Of what is left of the output at most 1 MiB of each stream is
read, for at most a second, as a process left behind may still be writing.

The files are written and the exit command is run whatever fails once the
container's process number has been told: a log that cannot be written, and
a failure of the monitor's own loop, which kills the container first.

A container has run out of memory when *hull*(1)'s keeper says so in the
file *memory-end* of the container's state folder, below the *--root* that
*--runtime-arg* gives: the container was stopped at its memory limit, or a
mapping was refused at the limit and the container's first process ended by
a SIGKILL that nothing asked for. The monitor then makes the empty file *oom*
in *--persist-dir* and in the bundle, which Podman's *OOMKilled* reads,
before it writes the exit files. A process other than the first that the
limit ends does not count, and neither does a runtime other than Hull.

*--timeout* _seconds_ kills the container's process group after that time
with SIGKILL, or the process alone when it shares the monitor's own group,
and does not read the output that is left, as a process that holds the
pipes open would hold the monitor too.
SIGTERM and SIGINT sent to the monitor go on to the container's process.

*--exit-command* is run as its path and its *--exit-command-arg*s after
*--exit-delay* seconds and once the exit files are written, with no
terminal, and the monitor waits for it.

# DIFFERENCES FROM CONMON

The console socket is a seqpacket socket. A client that cannot take a
record loses it, where conmon keeps it waiting. An exec session can be asked
to end with its last client (*HULL\_EXEC\_HANGS\_UP*). *oom* is made at the
container's end from what Hull's keeper says, not from *memory.events* of a
cgroup, which Dukovo has not. *--sdnotify-socket*,
*--replace-listen-pid* and the seccomp notification options are read and
do nothing, and *journald* is refused. The monitor runs the health checks
that systemd runs on Linux. The monitor does not set a log
level beyond warnings: what it says goes to its standard error as
*[conmon:e]:* and *[conmon:w]:* lines, and once the child has let go of
its streams, to the system log (_/devices/kmsg_, as *logger*(1) writes),
with or without *--syslog*.

# EXIT STATUS

0 when the container ended and the monitor did its work, 1 when it could
not start the runtime or read its command line, and for an exec session
the command's exit code.

# SEE ALSO

*hull*(1), *radix-ipc*(7), *radix-processes*(7), *systools*(1)
