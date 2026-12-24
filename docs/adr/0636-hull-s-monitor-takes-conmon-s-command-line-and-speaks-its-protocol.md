<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0636. Hull's monitor takes conmon's command line and speaks its protocol

- Status: Accepted
- Date: 2026-12-01

## Context

Podman does not run a container itself. For each container it starts a
monitor, conmon, which starts the OCI runtime, tells Podman the
container's process, carries the container's output to a log and to the
people attached, carries their input back, and when the container ends
leaves files that say how. Podman waits for those files and reads those
pipes and sockets, not conmon's process, so anything that makes the same
files and speaks the same protocol can take conmon's place.

Hull (ADR 0635) is Dukovo's OCI runtime. Podman 6.2.1 is told a runtime
and a monitor in `containers.conf`. A monitor with conmon's command line
and protocol lets Podman run its containers on Hull with no change to
Podman, which is what Phase 18's Podman step needs.

conmon is C on GLib. The sources of truth are conmon v2.2.1's `src/`
(Apache-2.0) and Podman 6.2.1's `libpod/oci_conmon_common.go`,
`oci_conmon_linux.go`, `oci_conmon_exec_common.go` and
`oci_conmon_attach_common.go`. Where a test here and Podman disagree,
Podman is right; where a message here and conmon's differ, conmon's is.

## Decision

hull-monitor is a new program in Rust, a command of the systools bundle
(`userspace/programs/systools/src/hull/monitor/`). No conmon code is
copied: what is taken is behavior, which is the arguments, the pipes'
JSON, the files and the socket formats.

### The command line

- **All of conmon's options are read.** `args.rs` has a table of every
  option conmon's `cli.c` defines and reads a line as GLib's option
  parser does, which differs from `getopt_long` in ways Podman's lists
  depend on: a long option's value is the next argument whatever it
  starts with, or follows `=`; a short option's value is always the next
  argument, never the rest of its word; a flag takes no value; an operand
  is ignored, and so is everything after `--`.
- **`--api-version` is a flag.** In conmon 2.2.1 it takes no value, so
  Podman's `--api-version 1` is the flag and a stray operand, and the flag
  means version 1. The sync pipe's JSON has the key `data` from version 1
  on, and the older `pid` and `exit_code` without it.
- **Honored, kept, refused.** The options Podman 6.2.1 passes are
  honored. The rest are read and kept, so that a line conmon takes is
  taken, except two that hull-monitor cannot serve and refuses with the
  kind of text conmon prints and status 1: `--seccomp-notify-socket`,
  since user notification is ENOSYS in the kernel (ADR 0623), and the
  `journald` log driver, until Dukovo has a journal to give it to.
  `--sdnotify-socket`, `--replace-listen-pid` and
  `--seccomp-notify-plugins` are read and do nothing.
- **`--version` and `--help`** print what conmon prints, with the version
  text Podman parses (`conmon version 2.2.1`), and end with status 0.

### Starting

- **As conmon starts.** Unless `--sync` is given, the monitor forks, the
  parent writes `--conmon-pidfile` and ends, and the child leads a session
  of its own and points its standard streams at `/dev/null`, as conmon's
  does: Podman reads a terminal container's monitor's standard error until
  its end, which the child would otherwise hold for as long as the
  container runs; with the `passthrough` log driver it keeps them, as
  conmon does, as they are the container's. The child makes itself the subreaper of its descendants,
  so that the end of the container's process is seen whoever its parent
  was. The monitor is a Dukovo program, which the Linux table's `prctl`
  does not serve, so the process interface gains `adopt_orphans`
  (method 77), which sets the flag that `PR_SET_CHILD_SUBREAPER` sets in
  the kernel's process tree.
- **The pipes.** Podman gives the monitor seqpacket pairs named in the
  environment: `_OCI_SYNCPIPE`, `_OCI_STARTPIPE` and, for an exec session
  with `--exec-attach`, `_OCI_ATTACHPIPE`. The monitor reads one byte from
  the start pipe, which Podman writes once it has moved the monitor to its
  cgroup (`moveConmonToCgroupAndSignal`), before it forks or runs the
  runtime.
- **The runtime's command line** is built as conmon's
  `configure_runtime_args` builds it:

  ```
  RUNTIME [--systemd-cgroup] [RUNTIME-ARG...]
      create|restore --bundle B --pid-file P [--no-pivot] [--no-new-keyring]
      [RUNTIME-OPT...] [--console-socket S] ID
  ```

  or `exec --pid-file P --process SPEC --detach` in place of the
  create's own arguments, for an exec session. `--systemd-cgroup`,
  `--no-pivot` and `--no-new-keyring` go only to create and restore.
- **`--preserve-fds` goes by `--runtime-opt`.** Podman passes
  `--runtime-opt --preserve-fds --runtime-opt N`, and conmon puts such
  options after the command's own, which is where hull-monitor puts them.
  `--preserve-fds` is not an option of the monitor. The monitor opens
  every other descriptor it holds close-on-exec, so the ones Podman names
  are the only ones the runtime inherits.

### Reports

- **The sync pipe** gets one line of JSON for each thing, in conmon's
  format string, so the colon has one space after it and the comma one:
  `{"data": PID}` once the runtime's create has succeeded and its pid file
  is read; `{"data": -1, "message": TEXT}` with the runtime's standard
  error (up to 8191 bytes, escaped as conmon escapes it) when it failed
  before that; and for an exec session a last line `{"data": CODE}` with
  the command's exit status, or `-1` with `command timed out` when
  `--timeout` killed it. After the process number is told, a failure
  goes to the system log only, as there is no one to tell.
- **The terminal.** With `-t` the monitor makes a socket named
  `conmon-term.PID` in the temporary folder (`TMPDIR`, else `/tmp`), as
  conmon does, gives it to the runtime as
  `--console-socket`, and takes the terminal's master from the message
  the runtime sends with the descriptor attached.

### Logs

- **`k8s-file`.** Each line is the time in the monitor's zone with nine
  digits of nanoseconds, `stdout` or `stderr`, `F` for a line that ended
  in a newline or `P` for a partial one, and the text. A partial line is
  the end of a read with no newline; it gets a newline of its own, and the
  rest of the line is the next record with its own time, which Podman
  joins up to the next `F`.
- **Size and rotation.** A record that would pass `--log-size-max` starts
  a new file that replaces the old one by a rename, so that a reader with
  the old one open keeps a whole file. With `--log-rotate` the old file
  becomes `LOG.1` and the older backups move up, as many as
  `--log-max-files` say. `--log-global-size-max` stops the writing for
  good. A log that cannot be written is a warning, and its bytes are lost,
  and so is one that cannot start a new file: a truncation that cannot make
  one empties the old file. A container can bring either about, by filling
  the disk, so neither ends the monitor, only the first of a row of
  failures is told, and a new file is tried again after each tenth of the
  size.
- **`none` and `passthrough`.** `none` reads the output and drops it;
  `passthrough` leaves the container the monitor's own standard streams
  and makes no attach socket.

### Attach

- **The socket and the fifo are in the bundle folder.** `attach` is a
  `SOCK_SEQPACKET` socket of mode 0700 and `ctl` a fifo, both in the
  bundle folder, where conmon 2.2.1 puts them and Podman looks for them.
  Without `--full-attach` the socket is also behind the symlink
  `--socket-dir-path/UUID`, which leads to the bundle and which the
  monitor removes when it ends. A path that does not fit a socket
  address (it must be shorter than 108 bytes) is bound by the socket's
  name from the bundle folder, the monitor's working folder for the bind
  alone, as it has one thread: Dukovo has no `/proc/self/fd` to name the
  folder by.
- **Records.** To each client the monitor sends one record for each read
  of the container's output: the byte 2 for standard output or 3 for
  standard error (Podman's `AttachPipeStdout` and `AttachPipeStderr`),
  then up to 8192 bytes, so a record is at most 8193 bytes. A container
  with a terminal has one stream, 2. What a client sends is raw bytes,
  which go to the container's input as they come, with no framing. A
  client's end closes the input when `-i` was given and
  `--leave-stdin-open` was not, but never a terminal's. The client still
  gets the output until it closes: Podman shuts its side for writing at
  once when it attaches with no input, and conmon keeps writing to it. A
  client that has done that and closes is dropped, though nothing is
  written.
- **A terminal no one holds open is not at its end.** Its master fails
  with EIO until a process opens the terminal again, which one of the
  container's may do, so the monitor reads it again a tenth of a second
  later.
- **The fifo takes lines of three numbers.** `1 HEIGHT WIDTH` resizes the
  terminal (Podman writes the height first), and `2 0 0` reopens the log,
  where the height and width mean nothing but must be there, as conmon
  2.2.1's `read_from_ctrl_buffer` reads it. Any other line is a warning.
  The fifo is opened for writing as well as reading, as conmon does, so
  that it reports no end each time Podman closes its side.
- **A slow client loses a record.** A client that cannot take a record at
  once loses it and the container goes on; the container must not wait for
  a person's terminal. A client whose connection fails is dropped.

### Health checks

- **The monitor keeps the health check timer.** On Linux, systemd runs a
  container's health checks: Podman's `createTimer` makes a transient
  timer that runs `podman healthcheck run --ignore-result ID` an interval
  after the last check ended (`--on-unit-inactive`), `startTimer` runs a
  check at once, and `removeTransientFiles` stops the timer. Dukovo has no
  systemd, and a `podman run -d` ends at once, so the container's monitor,
  which lives exactly as long as the container, keeps the timer. Podman
  on Radix (`libpod/healthcheck_radix.go`) names the command that runs one
  check with `--healthcheck-command` and its `--healthcheck-command-arg`s,
  options of hull-monitor's own, and sets, starts and stops the timer with
  lines of hull-monitor's own on the `ctl` fifo, numbered past conmon's:
  `11 MILLISECONDS STARTUP` sets it, in place of any timer before;
  `12 0 0` starts it; `13 STARTUP 0` stops it if it is the startup check's
  timer (STARTUP 1) or the regular one (0), as Podman stops the old timer
  after it set the new one.
- **One check runs at a time.** The next check starts an interval after
  the last one ended. A start that comes while a check runs, as when a
  startup check that passed has Podman swap the startup timer for the
  regular one from within that check, runs the next check as soon as the
  running one ends, where systemd would restart the check's unit. A
  timer that stops lets its running check finish. The check's output
  goes nowhere: Podman keeps each result in the container's health log.
- **A container whose log passes through has the fifo too.** conmon
  makes the `ctl` fifo with the attach socket, which `passthrough` has
  not; the monitor makes the fifo for a container with a health check all
  the same.
- **The timer ends with the container.** A Podman that writes to the fifo
  of a monitor that has ended (no reader, or no fifo) has no timer left to
  set or stop, and goes on.

### The end

- **Exit files.** When the container's process ends, the monitor reads
  what is left of the output (not after a timeout, as a process that
  holds the pipes open would hold the monitor too) and writes
  `PERSIST-DIR/exit` and then `EXIT-DIR/ID`, each whole by a rename, with
  the status as decimal text and no newline: the exit code, 128 and the
  signal's number for a process a signal ended, or -1 for a container
  `--timeout` killed. What is left is bounded to 1 MiB of each stream and
  a second, as a process left behind may still write. The files are written
  and the exit command runs whatever fails once the pid is told: Podman
  waits for both, and a failure of the loop kills the container first.
- **Out of memory.** Dukovo has no cgroup to watch. The keeper reads the
  count of the container's resource domain when process 1 has ended, as
  `hull events --stats` does, and leaves `memory-end` in the state folder:
  `stopped` for a container stopped at its limit, `limit` where a mapping
  was refused there and no one asked for the container to be killed, which
  counts only if process 1 ended by SIGKILL, as Spark's supervisor counts
  it. The monitor finds the state folder by the `--root` in
  `--runtime-arg`, or Hull's default, and makes the empty file `oom` in the
  persist folder and in the bundle, which Podman's `OOMKilled` reads,
  before the exit files. A child of process 1 that the limit ends does not
  count.
- **The exit command** runs after `--exit-delay` seconds and once the
  files are written, as its path and `--exit-command-arg`s, with no
  terminal; the monitor waits for it.
- **`--timeout`** kills the container's process group after that many
  seconds with SIGKILL, or the process alone when it shares the monitor's
  own group, as a kill of that group would take the monitor and its exit
  files with it. SIGTERM and SIGINT sent to the monitor go on to the
  container's process; the monitor itself ends when the container does.

### Where it differs from conmon

- The console socket is a seqpacket socket, where conmon's is a stream
  socket, as every local socket of the monitor's is (ADR 0633).
- A client that cannot take a record loses it, where conmon keeps it
  waiting.
- An out-of-memory end is learned from Hull's keeper when the container
  ends, not from a cgroup's `memory.events`, and only with Hull as the
  runtime.
- The monitor logs only warnings and errors, as `[conmon:w]:` and
  `[conmon:e]:` lines, to its standard error until the child lets go of
  it and to the system log (`/devices/kmsg`) after;
  `--log-level`, `--syslog` and `--log-tag` are read and do not change
  that.
- The journald driver and the seccomp notification options are refused,
  and `--sdnotify-socket` and `--replace-listen-pid` do nothing, as above.
- It runs the container's health checks, which systemd does on Linux, as
  above.

### What the design asked for and this does otherwise

Each of these follows conmon 2.2.1 and Podman 6.2.1:

- The attach socket and the `ctl` fifo are in the bundle folder, not the
  persist folder.
- The ctl fifo's message that reopens the log is `2 0 0`: conmon reads
  three numbers of every message.
- `--preserve-fds` reaches the runtime by `--runtime-opt`, as Podman
  passes it, and is not an option of the monitor.
- `--api-version` is a flag; the `1` after it is an operand.
- A path for the attach socket that is 108 bytes or longer is bound
  from its folder by its name: a socket address holds 107 bytes and a
  terminating zero.
- The driver of the boot case `containers-monitor`, podman-steps, is a C
  test program (`userspace/posix/podman-steps.c`), not a Rust one in
  `userspace/usertests`: that crate is the kernel self-tests' program on
  libradix, without the sockets and the environment the driver needs,
  and the C test programs are in every image, the lab's among them. It
  takes only the steps a shell cannot: it makes the sync and start pipes
  and starts the monitor, and it writes to and reads the attach socket.
  The script does the rest with `hull`, as Podman would.

## Consequences

- Podman can be told to use Hull as its runtime and hull-monitor as its
  monitor and find what it looks for. PR 6 runs real Podman against it.
- The host tests check the protocol byte for byte: a table of the command
  lines Podman 6.2.1 builds, one row for each way it starts conmon; the
  `k8s-file` line format and partial lines; rotation; the sync pipe's
  JSON; the attach record framing; the ctl fifo's parser; and the exit
  files, the oom files and the timeout's target. A test of the whole
  monitor runs it as a process against a runtime made of a shell script,
  with the pipes as seqpacket pairs, and checks the attach socket, the
  log, the exit files, the exit command and a health check timer set,
  started and stopped through the `ctl` fifo from outside. The fork and the
  `--conmon-pidfile` of a monitor that detaches are not covered there, as
  the test program has more than one thread.
- The boot case `containers-monitor` and the lab test `containers/monitor`
  take Podman's steps on Dukovo with Hull as the runtime: the sync pipe's
  record of the pid, the log, an exec session's line and exit code, a line
  sent to a `cat` container through the attach socket and read back on
  stream 2, a resize through the `ctl` fifo that `stty size` sees, and
  the exit file and the exit command after `hull kill`. Each monitor
  there forks, as it does for Podman.
- hull-monitor(8) (`docs/man/hull-monitor.8.scd`) is the page for the
  program.
