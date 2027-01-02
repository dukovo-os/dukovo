<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Manual pages

Every Dukovo command, file format and interface has a manual page.
`./ob docs` compiles them into `out/docs/man/`; read one with
`man -l out/docs/man/man1/ob.1`. The sources are in `docs/man/`, except
for section 2, which `ridlc` generates from the interface definitions in
`abi/*.ridl` so that the pages always match the code.

| Page | Describes |
| --- | --- |
| `ob(1)` | The build tool: every command and option |
| `dukovo.toml(5)` | The build configuration file |
| `radix-proc(5)` | `/processes`: the processes, the mounts, memory and uptime as text |
| `radix-sysfs(5)` | `/kernel`: the kernel's view of the hardware and its settings, one value per file, in Linux's layout |
| `dukovo-boot(7)` | How Dukovo boots, its consoles, the kernel command line and microcode |
| `dukovo-start(5)` | The startup image, the start request, `start.env` and the startup files on the EFI system partition |
| `radix-debug(7)` | Panic reports, the crash log and crash dump, the kernel debugger, the lock checker, GDB and trace points |
| `radix-capabilities(7)` | Capabilities: object kinds, rights, badges, sealing, delegation and revocation |
| `radix-scheduling(7)` | Threads, scheduling classes, priority inheritance, RCU, resource domains and the out-of-memory policy |
| `radix-ipc(7)` | User mode, the system calls, endpoints, notifications, channels, rings and the random capability |
| `radix-processes(7)` | Processes, program loading, the address space layout and the boot archive |
| `radix-files(7)` | Files, directory capabilities, paths, filesystems, the page cache, the directory hierarchy and `/volumes` |
| `radix-posix(7)` | POSIX programs: the C library and toolchain, fork and exec, signals, descriptors and paths, pipes, terminals, timers, threads, limits, file locks, dynamic linking and Rust's standard library |
| `linux(1)`, `linuxd(8)` | Running a Linux program in a sandbox of its own, and the server beside it that answers the calls and files the kernel does not |
| `radix-linux(7)` | Linux programs: which programs run as Linux programs, what they are told at start, and how their calls are served |
| `radix-containers(7)` | Containers: number spaces, user maps, owner records, host names and the mapped gate, and the order a runtime makes a container's first process in |
| `spark(8)` | Spark, the first program, which starts and supervises every other |
| `sysupdate(8)`, `updates.toml(5)`, `health.toml(5)` | Updates of the system: channels, checking and downloading from the update server, update files, the two slots, staging an update, trying and proving it, the health check and what it asks, falling back, rolling back, and the boot menu |
| `encrypt(8)`, `unlock-root(8)`, `unlock(8)`, `tpm(8)` | Encrypted disks: the system disk and what opens it while the computer starts, other volumes, and the TPM |
| `snap(1)`, `snap.toml(5)` | Snapshots: the hourly and daily ones of `/users`, `/shared` and `/system/settings` in `/snapshots`, how many are kept, and restoring a file from one |
| `service(8)`, `shutdown(8)`, `reboot(8)` | Starting, stopping and looking at services; stopping, restarting or powering off the machine |
| `systemctl(1)`, `hostnamectl(1)`, `sendmail(8)` | Linux's front ends for services, the machine's name and mail from scripts: what each takes and what to run for the rest |
| `tune(8)` | Performance profiles: the kernel's settings for speed, power and waiting, chosen together, what each sets while the machine runs on its battery, and which fits the machine |
| `power(8)` | Putting the machine to sleep, keeping it awake, how it last slept, and which programs use its power |
| `consoled(8)` | The virtual consoles on the screen and keyboard, and their keys |
| `inputd(8)` | Handing the keyboards, mice and other input devices to the program that has the screens: who is handed them, the exchange on its socket, and what each device is called |
| `security-key(1)`, `keysd(8)` | Security keys and smart cards: what is plugged in, their PINs and unlocking a card, and the service that speaks to them: who may ask it, its limits and its log lines |
| `authd(8)`, `user(8)`, `group(8)`, `passwd(1)`, `login(1)` | Accounts: the service that keeps them, checks passwords and starts sessions, making and listing accounts, making groups of them, changing a password, signing in at a console, and who may sign in to the web console |
| `admind(8)`, `admin(8)`, `admin.toml(5)`, `dukovo-admin(7)` | The web console: reaching it and the first visit, who signs in and how, the sign-in rules, second steps, unlocking, sessions, what the server checks and limits, and the errors it gives; and the command that shows its address, certificate fingerprint and actions, and makes API tokens |
| `elevate(8)`, `sudo(8)` | Running a command as an administrator, after the password once in each terminal pane every 15 minutes, and what elevate says in a help screen |
| `help-session(1)` | Letting a helper who has no account work in your screen over SSH: starting a session with a code or a key, what the helper sees and cannot do, ending it with Ctrl-], the transcript, allowing elevate, and opening SSH for the session |
| `firewall(8)`, `blocking.toml(5)` | The firewall's rules and what listens, and blocking the addresses that guess passwords: when one is blocked and for how long, the networks that never are, what a block stops, listing and lifting blocks |
| `bundle(1)`, `bundled(8)`, `manifest.json(5)` | Bundles: making and checking a bundle's manifest, each field and permission it may hold, signing, packing and unpacking bundles, the service that installs, seals and removes them, and running them in their sandbox |
| `nukesh(1)` | Nukesh, the shell: options, start-up files, scripts, the line editor, history, completion, job control, POSIX mode and its limits |
| `coreutils(1)`, `7zz(1)` | What the ported core utilities and 7-Zip do on Dukovo |
| `systools(1)`, `ps(1)`, `top(1)`, `free(1)`, `df(1)`, `uptime(1)`, `w(1)`, `who(1)`, `last(1)`, `lastlog(8)`, `pidstat(1)`, `vmstat(8)`, `lsof(8)`, `scrub(8)`, `subvolume(8)`, `mkswap(8)`, `swapon(8)`, `swapoff(8)`, `dmesg(1)`, `kill(1)`, `pgrep(1)`, `renice(1)`, `ionice(1)`, `taskset(1)`, `watch(1)`, `tree(1)`, `hexdump(1)`, `xxd(1)`, `column(1)`, `which(1)`, `script(1)`, `chmod(1)`, `chown(1)`, `getfacl(1)`, `setfacl(1)`, `reach(1)` | Dukovo's own administration tools, with the Linux tools' names, options and output |
| `rdisk(8)`, `rdisk-layout(5)`, `mkfs(8)`, `mkfs-fat(8)`, `mkfs-exfat(8)`, `fsck-fat(8)`, `mkfs-btrfs(8)`, `fsck-btrfs(8)`, `resize-ntfs(8)`, `rgrub-setup(8)`, `boot-setup(8)`, `efiboot(8)`, `secureboot(8)` | Partitioning disks at a prompt or from a layout file, making and checking FAT, exFAT and Btrfs filesystems, checking and shrinking NTFS volumes, putting GRUB or Dukovo's boot manager on disks, the firmware's boot entries, and Secure Boot's keys |
| `cloud-setup(8)`, `cloud-config(5)` | Setting a cloud machine up at its first boot from its config disk or its cloud's metadata service, and the user data it reads |
| `guest-agent(8)` | Answering a virtual machine's host in QEMU's guest agent protocol: its addresses and system, and a clean shutdown |
| `logd(8)`, `log(1)`, `journalctl(1)`, `logger(1)`, `logtrim(8)`, `log(5)` | The system's log and its audit log: what logd keeps, who reads what, how to read it by service, level, time and boot, how a script writes to it, and how much it keeps |
| `timerd(8)`, `crontab(1)`, `crontab(5)`, `at(1)`, `atq(1)`, `atrm(1)`, `batch(1)`, `logturn(8)` | Service timers, a person's crontab and `at` jobs, and the turnover of a service's log files: how times are written, what runs while someone is signed out, and what is kept |
| `dumps(8)` | The kernel's crash dumps: what a panic leaves, saving, listing, showing and deleting the dumps, and testing that a panic is saved |
| `dukovo-check(8)` | Checking the computer's security and health: what each check looks at, the ID of each warning, the exit status, the result that is kept, and its JSON format |
| `hardware(8)`, `server.toml(5)` | Checking the machine for failing hardware: the memory, disks, processors, sensors, battery and network cards, the full check, the result that is kept, and the ID of each warning and failure; and a server's parts, firmware, rack location and electricity rate |
| `logforward(8)`, `logforward.toml(5)` | Sending the log to syslog servers over TLS, TCP or UDP: the destinations and what each is sent, the certificate check, how a server that was away is sent what it missed, and the commands that show where each stands and test it |
| `metricsd(8)`, `metrics(1)`, `metrics.toml(5)` | The machine's history and its early warnings: what is kept and for how long, showing it now and over any time range, the warnings and when each is raised and cleared, and the Prometheus endpoint |
| `cert(8)`, `certd(8)`, `dukovo-certificates(7)` | Certificates: the machine's own certificate and how to trust it by its fingerprint, adding one from an authority with its chain checked, renewing and removing them, the services that are given them and read them again, and what the commands say when something is wrong |
| `notifyd(8)`, `notify-send(1)`, `notifications(1)` | Notifications: sending them, how they are kept and shown, listing them, and choosing which show |
| `coded(8)`, `code-parser(8)` | The colors, folds and brackets of code in apps: how an app gets a process that reads its text, what that process may do, and what ends it |
| `alertd(8)`, `alerts(8)`, `alerts.toml(5)` | Alerts: what raises one and what is told, the notice at sign-in, email and webhooks with their retries, the command that lists, tests, raises and clears them, and the file that names where alerts go |
| `report(1)`, `reportd(8)`, `report.toml(5)`, `radix-crashes(4)` | Problem reports: the questions and the preview, saving a report to a file or handing it to a phone, the service that keeps the crashes and sends the reports, the file that names the server and the security team's keys, and the kernel's records of crashes; hardware profiles go through the same service and file ([Sharing a hardware profile](hardware-check.md#sharing-a-hardware-profile)) |
| `dukovo-pkcs11(7)` | The PKCS #11 module for smart cards: its path, which programs take it, how the PIN is asked, and what to do when a card or its keys are not listed |
| `dukovo-privacy(7)` | The privacy promise: what Dukovo keeps on the machine and what it sends on its own |
| `rtrace(1)` | Tracing a process's system calls and capability messages |
| `dukui(1)`, `dukovo-font-index(5)` | Writing, building and opening a DukUI app on a development machine, and the index of the system's fonts that DukUI programs read |
| `radix_cap_call(2)`, `radix_send(2)`, `radix_recv(2)`, `radix_reply_recv(2)`, `radix_notify(2)`, `radix_wait(2)`, `radix_yield(2)`, `radix_map(2)`, `radix_unmap(2)`, `radix_ring_setup(2)`, `radix_ring_enter(2)`, `radix_debug_log(2)` | The twelve system calls, one page each, with their registers and errors |
| `radix-capability(2)`, `radix-memory(2)`, `radix-address-space(2)`, `radix-thread(2)`, `radix-endpoint(2)`, `radix-notification(2)`, `radix-random(2)`, `radix-ring(2)`, `radix-kernel-log(2)`, `radix-process(2)`, `radix-signal(2)`, `radix-terminal(2)`, `radix-directory(2)`, `radix-file(2)`, `radix-resource-domain(2)`, `radix-kernel-settings(2)`, `radix-display(2)`, `radix-input(2)`, `radix-power(2)`, `radix-network(2)`, `radix-network-space(2)`, `radix-checkpoint(2)`, `radix-names(2)`, `radix-trace(2)`, `radix-startup(2)`, `radix-errors(2)` | The interfaces of each kind of object, the start-up page and the kernel's errors |

The software Dukovo ports from elsewhere brings its own pages, such as
`grep(1)`, `sed(1)`, `tmux(1)`, `nano(1)` and `bsdtar(1)`, and `man -k`
searches them all with Dukovo's own.

Sections follow the usual convention: 1 user commands, 2 system calls,
3 library interfaces, 4 devices and drivers, 5 file formats, 7 overviews
and concepts, 8 administration.

## On the web

Every page listed here, with the rest of this handbook, the design notes
and the decision records, is also in the support center at
[dukovo.org/support](https://dukovo.org/support), with search. `./ob docs
site` builds it into `out/docs/site/` from the same files, so the pages on
the web and the pages on your machine never differ.

Examples marked as tests in the handbook are typed at a test system's
console by the `docs-examples` boot test, so the output they show is the
output you get.
