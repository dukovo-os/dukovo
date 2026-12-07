<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0918. psutil reads Radix's /processes

- Status: Accepted
- Date: 2026-12-06

## Context

psutil, which Open WebUI uses to report the machine's processes, memory and
CPU, keeps one module for each system it supports: `_pslinux.py` reads
Linux's /proc, `_psbsd.py` asks the BSDs' kernels, and so on, each with a
small C module for what files do not give. It refuses a system it does not
know: `import psutil` on Radix raises `NotImplementedError: platform radix
is not supported`, and its `setup.py` stops.

Radix has no /proc of Linux's formats, but it has /processes
(radix-proc(5)), a read-only filesystem of text that shows every process
and the machine's state as lines of `key: value`, and /kernel
(radix-sysfs(5)) for the network interfaces and the CPUs' frequencies. Its
tools (`ps`, `top`, `free`) read these, and `/processes/net` is in Linux's
formats on purpose, so that ported programs can read it (ADR 0190).
Linux's /proc is a link to it (`/proc`), but its files are not Linux's, so
`_pslinux.py` cannot read them.

## Decision

- **A patch to psutil 7.2.2** (`wheels/psutil/patches/0001-radix-reads-processes.patch`)
  adds Radix as a system: `RADIX = sys.platform == "radix"` in `_common.py`,
  its branch in `__init__.py` (with `PROCFS_PATH = "/processes"`, which the
  platform module reads through `sys.modules` as `_pslinux.py` does), its
  tuples in `_ntuples.py`, and its extension in `setup.py`. The platform
  module is `psutil/_psradix.py`, written for /processes as radix-proc(5)
  documents it, looking each key up by name, as the page asks of a reader.
- **A small C module, `psutil/_psutil_radix.c`**, holds what /processes does
  not give and what every POSIX system of psutil shares (`arch/posix`):
  `net_if_addrs` (the C library's `getifaddrs`, which reads
  /kernel/class/net), `users` (utmpx), `getpagesize` and the nice calls, and
  the version and process number checks of `arch/all`. `arch/posix/net.c`
  includes `<netdb.h>` and `<netinet/in.h>` for Radix as for Linux. Nothing
  else of psutil's C is built.
- **What is read from where.**
  - A process, from `/processes/<n>/status`: `name`, `parent`, `run` (as
    the status), `started_ns` (since the kernel started, and with
    `boot_time_ns` of `stat` the create time), `cpu_ns`, `user_ns` and
    `system_ns`, `resident_memory` and `virtual_memory` (KiB), `threads`,
    `nice`, `io_class` and `io_level`, `voluntary_switches` and
    `involuntary_switches`, `read_bytes`, `written_bytes`,
    `disk_read_bytes` and `disk_written_bytes`, `program` (the exe),
    `directory` (the working directory), `terminal` (`pts/N`, which is
    `/devices/pts/N`), `user` and `user_group`. Its `cmdline`, its
    `threads` (a thread's `user_ns` and `system_ns`, and `cpu`) and its
    `files` (`fd=N kind=file` lines for `open_files` and `num_fds`).
  - The machine: `meminfo` (`total`, `free`, `page_cache`, `swap_total`,
    `swap_free`), `stat` (per CPU and summed times, `switches`, the disks'
    sums, `swap_ins` and `swap_outs`, `boot_time_ns`), `loadavg`, `mounts`,
    and `net/dev`, `net/tcp`, `net/udp`, `net/tcp6` and `net/udp6`, which
    are in Linux's formats and which psutil's parser of `/proc/net` reads
    as it does there (copied into `_psradix.py`: `_pslinux.py` imports a C
    module that Radix does not have, so it cannot be imported).
  - /kernel: `class/net/<name>/{mtu,flags,operstate,speed,duplex}` for
    `net_if_stats`, and `devices/system/cpu/cpufreq/policy*` for
    `cpu_freq`.
- **The tuples differ from Linux's where Radix keeps less**:
  `cpu_times` is `user, system, idle`; `virtual_memory` is `total,
  available, percent, used, free, cached` (the page cache counts as
  available, as `free(1)` counts it); `Process.memory_info` is `rss, vms`;
  `io_counters` is `read_bytes, write_bytes, read_chars, write_chars`;
  `open_files` has Linux's five fields, with `flags` 0.
- **What is not there, and what psutil does about it.** A function or method
  that psutil guards with `hasattr` is not defined, so the name is not in the
  module; one it calls on every system raises `NotImplementedError`, which
  `Process.as_dict()` and `process_iter` skip, or answers what Radix knows.

  | psutil | On Radix |
  |---|---|
  | `pids`, `pid_exists`, `process_iter`, `Process` of a process, `name`, `exe`, `cmdline`, `cwd`, `status`, `ppid`, `parent`, `children`, `create_time`, `cpu_times`, `cpu_percent`, `cpu_num`, `memory_info`, `memory_percent`, `num_threads`, `threads`, `num_ctx_switches`, `num_fds`, `open_files`, `io_counters`, `nice`, `ionice` (get), `terminal`, `uids`, `gids`, `username`, `wait`, `kill`, `suspend`, `resume`, `oneshot` | work |
  | `cpu_times`, `cpu_count`, `cpu_percent`, `cpu_stats`, `cpu_freq`, `getloadavg`, `virtual_memory`, `swap_memory`, `boot_time`, `disk_usage`, `disk_partitions`, `net_io_counters`, `net_connections` (inet), `net_if_addrs`, `net_if_stats`, `users` | work |
  | `cpu_count(logical=False)` | `None`: nothing says which CPUs are threads of one core |
  | `cpu_stats` | `ctx_switches` only; `interrupts`, `soft_interrupts` and `syscalls` are 0 |
  | `Process.cpu_times` | `children_user` and `children_system` are 0: the time of children that ended is not kept |
  | `disk_io_counters` | the disks' sums from `stat`, times 0; with `perdisk=True`, `{}`: no figures per disk |
  | `net_connections` | TCP and UDP of IPv4 and IPv6, with `pid` None and `fd` -1: the lines have no inode; `kind="unix"` is empty |
  | `Process.net_connections`, `memory_full_info`, `memory_maps` | `NotImplementedError`: a process's sockets are not numbered as `/processes/net`'s are, and nothing gives a process's unique, proportional or per-region resident memory (`maps` has the regions only) |
  | `Process.environ`, `rlimit`, `cpu_affinity` | not defined: /processes does not hold the environment, the limits or the affinity of a process |
  | `Process.ionice` (set) | `NotImplementedError`: `ionice(1)` sets it |
  | `sensors_temperatures`, `sensors_fans`, `sensors_battery`, `heap_info`, `heap_trim` | not defined; the sensors are in /kernel but not in psutil's form (deferred) |
  | `AF_LINK` addresses in `net_if_addrs` | none: `getifaddrs` on Radix lists the interfaces' IP addresses only (a MAC address is in `/kernel/class/net/<name>/address`) |
  | another user's process | `AccessDenied` for what its directory keeps at mode 0400 (`cmdline`, `files`, `threads`), as radix-proc(5) says |

- **A process is identified by when it started since the kernel started**
  (`started_ns`), as psutil does on Linux, since the kernel works the boot
  time out as the wall clock less the monotonic one at each read and it moves
  between reads: the create time `boot_time() + started` is for people, and
  `boot_time()` is read once and rounded to a hundredth of a second, so
  that it stays the same for the life of the program. Without this
  `is_running()` would be false for a live process and a reused PID would be
  found by luck.
- **A key radix-proc(5) leaves out is not an error of the program.** A
  zombie has no address space and no threads (no memory, no nice or
  scheduling), a process with no POSIX place has no `parent` (its `ppid()`
  is 0), and a process that went between the lookup and the open has an
  empty file: the first raises `ZombieProcess` for what needs the key, the
  last `NoSuchProcess`. `name`, `exe` and `cwd` are unescaped as the manual
  writes them.

- **The wheel** is built for each line, not once for the stable ABI as
  PyPI's Linux wheels are: `setup.py` takes the stable ABI for Linux and
  macOS only, and Dukovo's lines are two.

## Consequences

- `import psutil` works on Radix, and Open WebUI's `psutil.virtual_memory()`,
  `psutil.cpu_percent()`, `psutil.Process().memory_info()` and the rest of what
  it calls are answered from /processes.
- psutil's own test suite is Linux's and does not run on Radix; the recipe's
  smoke check and the `python-wheels` boot test import the wheel and read the
  machine and this process through it (ADR 0915).
- The patch is ours, and a later psutil takes it by rebase. It changes only
  what an unknown system could not run. The version `_psutil_radix` carries
  (`PSUTIL_VERSION`) is checked at import, so a Python half and a C half of
  different psutils fail at `import psutil`, not later. Offering it to
  psutil is a deferred row.
- Reading is one file open for each key set, as on Linux, and every file is
  written when it is opened (radix-proc(5)): `oneshot()` keeps the `status`
  of one process for the calls it covers.
