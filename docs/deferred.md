<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Deferred work

Every piece of work that was left for later, in one place, so that none of
it is lost. The [roadmap](roadmap.md) plans whole phases and releases; this
list holds the smaller things those phases left behind: limits a design
note or decision record accepted for now, checks that need real hardware,
features that wait for a port, and questions that wait for a decision.

## How to use this list

- **Adding.** A pull request that leaves something for later adds a row
  here in the same pull request: what is left, why it waits, and what it
  waits on. A row names its source (a decision record, a design note or a
  lab test) so that the reasoning stays with it.
- **Waits on** is one of: a phase or release of the roadmap; real hardware
  (and which); a port or an upstream change; a need (a benchmark or a
  program that asks for it, as the decision records put it); or a
  decision by the maintainers.
- **Closing.** The pull request that does the work removes its row and says
  so in its description. A row that turns out to be wrong is removed the
  same way, with the reason.
- **Reviewing.** Before each phase starts, its planner reads the rows that
  wait on that phase and either takes them into the plan or moves them on
  with a reason. Before each release, the hardware rows are read against
  what the lab can now run.

ADR numbers link to [`docs/adr/`](adr/README.md). A decision record is a
record of its day, so a "not yet" in it may since have been done; this
list is kept current instead.

## Maintainer tasks

| Item | Why it waits | Waits on |
| --- | --- | --- |
| Post-Phase-13 code audit (audit 10) | Planned and scoped; starts only on approval | Decision |
| `ob keys ceremony`: the yearly root signed from a Dukovo stick with networking off, both YubiKeys checked, and one replaced every other year (ADRs 0457, 0780) | `./ob release root` signs the next root on the maintainer's computer, from the keys in `releases/keys/` (ADR 0780) | Before 1.0.0, as the first root expires on 2027-11-17 |
| The handbook's key and incident runbooks followed once, end to end, against a test server and test YubiKeys | The `ob`, system-release and catalog-repo commands they give are tested with stand-in YubiKeys and servers; no one has yet followed a whole page | Before 1.0.0 |
| `ob` commands for a channel's move, a withdrawal and the advisories alone on a YubiKey (ADR 0778) | `system-release fetch`, then `channel`, `pull` or `advisories` with `--yubikey-helper`, then `./ob release deploy` do each by hand | Before 1.0.0 |
| The release train is off: `.github/release-train.json` says `"enabled": false`, so the release-train bot writes what it would do into its job summary and cuts no branch and opens no issue (ADRs 0458, 0534) | The first release branch is cut at 1.0.0, and the backport bot has no release branch to copy to until then | 1.0.0, when a maintainer sets `"enabled": true` |
| The daily scan cannot ask OSV about db1, mandoc, netcat and zip, whose recipes say `[upstream] none`: db1 is Berkeley DB 1.85 as glibc 2.1.3 carried it and only Debian keeps it, mandoc keeps its source in CVS, OpenBSD does not release nc by itself, and Info-ZIP publishes archives alone; `./ob security scan` lists them as not asked about, with their reasons (ADR 0534) | OSV answers for a git commit or a package of an ecosystem, and these projects have no public git repository to take the commit of a release from | A project that publishes git, or a decision by the maintainers to ask by a distribution's source package |
| Send the 27 mlibc and frigg patches upstream | Prepared; planned after the audit's last part | Audit 10 |
| smoltcp's own tests in CI, with its three UDP broadcast tests mended or changed for the kernel's patch (ADR 0182) | CI runs radix-net's tests, which drive the patched stack, but not the crate's own; those three already fail with the patch | Before the smoltcp patch goes upstream |
| Trademark clearance of the project's name | The application for the name is filed; the clearance waits on its examination and a legal review, and the pre-releases do not wait for it | Before 1.0.0 |

## Waiting on real hardware

QEMU cannot show these. Each runs in the lab when it has the machine or
the device, or by hand on a reference machine. The lab has an Intel
machine with AMT, an AMD machine and a laptop; see
[the lab chapter](handbook/src/lab.md).

### Lab machines and harness

| Item | Why it waits | Waits on |
| --- | --- | --- |
| A restart of the lab PC during `stress/server-week` ends the run: the lab does not pick a run up again, and the log it wrote as it went keeps what was done | A run that survives a restart of the lab PC | Lab harness |
| The installer's tests on a real lab machine: booting it from the install stick or DVD | The `amt` driver boots only the lab image, written to the disk by the net-booted writer (ADR 0429); a stick a person plugs in still needs the machine told to boot from it | Lab harness |
| The security range's attacker on a real lab machine | The attacker runs on a private QEMU network; a real machine needs a second network of its own for it | Lab harness |
| The power button and a graceful off on a real lab machine (`power = "button"` and `"off"`) | AMT asks the system to shut down only when an agent in the system answers AMT, which Dukovo has none of | A decision by the maintainers |
| Lab machines with Secure Boot on, for Secure Boot's tests on real hardware | The network GRUB and the pinned Linux kernel the writer runs on are not signed (ADR 0429) | A need: Secure Boot's lab tests |
| AMD lab machine set up as a lab target (no AMT: a smart plug, network boot and network logs) | Need the machine | AMD lab machine |
| The lab PC's half of `sharing/nfs-server` | Needs a kernel NFS client, which the build container lacks | A run on the lab PC |
| The lab test of Repair startup (`boot/repair-startup`, ADR 0503): the installed system's menu taken off its EFI system partition, then the install stick's Repair startup puts it back | A test plugs in a stick only as a file beside the test or a blank one; the install stick is started only by `boot = "stick"`, which comes with a blank disk | Lab harness: a step that plugs in the install stick mid-test |
| The lab test of troubleshoot for a start that failed on bad firmware (`troubleshoot/bad-firmware`, ADR 0474): a firmware set with damaged microcode staged and tried, and troubleshoot naming FW-101 | `boot/troubleshoot` matches the shipped signatures against facts a file holds, and `boot/startup` runs startup; a real failed start needs a firmware set made damaged for the test and a restart that the health check fails | Lab harness: a damaged firmware set for a test (lab PR 10) |
| Tests that need two disks besides the stick, such as installing the mirror layout (`install/mirror-needs-two`, ADR 0315) | The lab gives a test one disk | Lab harness |
| A lab test of a PostgreSQL standby: streaming replication between two machines (`libpqwalreceiver` is built and `pg_basebackup` is in the bundle, ADRs 0521, 0522) | The lab gives a test one machine, and a standby needs a second server | Lab harness |
| A lab image without the lab account, to test the first boot's "no account yet" page (ADR 0401) | The lab image always has its account | Lab harness |
| A Stop for one test, which skips the test that is running and goes on with the run (`dukovo-lab stop` ends a whole run, and a run refuses a machine another run holds) | Left out of the harness's first parts | Lab harness |
| A lab test of a keyring entry set and read back | Needs a console sign-in with a password, which tests cannot type yet | Lab harness |
| A real lab machine's console over Intel AMT's Serial-over-LAN for a whole run, with no serial cable (lab `amt` driver, dukovo-os/lab's docs/real-machines.md) | On the lab's OptiPlex 7040 (AMT 11.8, I219-LM), the net-booted writer's download stalled at 40 to 50% of the image in all five boots of the first run with a session open, where the cable takes 14 seconds; its Linux says `Reset blocked by ME` as e1000e starts. The lab's one AMT machine keeps its serial cable | Real hardware: an AMT machine without a serial port |
| A lab test of `whois` | Needs a reachable whois server | Lab harness |
| Receive-side scaling, checksum and segmentation offloads for the server cards and virtio-net; GSO and multi-queue tunnels (ADR 0339) | Measured against Linux on 10 GbE, and the lab's network is 1 GbE; moved out of Phase 16 so it does not hold 1.0.0-alpha.1 | Phase 19 step 12 (a queue per CPU, RSS and offloads), measured on the reference server's 10 GbE ports |
| Intel's I217, I218 and I219s of Cannon Lake and later, and Realtek's RTL8127, on real chips (ADRs 0580, 0581) | No lab machine has one and QEMU emulates none; the unit tests check FreeBSD's and OpenBSD's sequences | A machine or card with one |
| `services/log-forward` on the Mint lab PC, where it skips: AppArmor's profile for rsyslogd lets it read no configuration outside /etc; a local rule in `/etc/apparmor.d/local/usr.sbin.rsyslogd` allowing `/run/user/*/dukovo-lab/** rw,` lets it run | AppArmor's rules are the lab PC owner's to change, never a test's | A local AppArmor rule on the lab PC |

### Installer, boot and cloud (Phase 14)

| Item | Why it waits | Waits on |
| --- | --- | --- |
| Quiet boot on real machines: the look, and Shift, Esc and F4 at GRUB (`boot/quiet-boot`, ADR 0426) | Firmware and screens differ | Lab, Dell, Framework |
| Boot to sign-in within 10 s and idle memory within 256 MiB on real machines (`performance/boot-time`, `performance/idle-memory`, ADR 0427) | CI checks these under KVM only | Lab, Dell, Framework |
| Seven-day soak with `ob soak` before each release (ADR 0427) | Runs on the lab PC | Lab PC, before each release |
| Hyper-V and Azure, Azure accelerated networking, and VMware guests (`hardware/hyperv`, `hardware/azure-accelerated`, `hardware/vmware`, `install/azure`, ADRs 0423 to 0425) | QEMU has no synthetic devices, MANA or VMware devices | Accounts on those platforms |
| Cloud images on AWS, DigitalOcean and Proxmox (ADR 0328) | Need real clouds | Cloud accounts |
| Installing next to a real Windows (`install/next-to-windows`, ADR 0314) | The lab has no Windows disk image, and Dukovo makes no NTFS from nothing | A Windows disk in the lab |
| A burned install DVD starting a real PC (`install/from-dvd`, ADR 0433) | Needs a real drive and a burned disc | Lab drive |
| The Dell's exit from an SSH session and a mount of a Windows share, checked by hand | Left from Phase 13's wrap-up | Dell |
| DHCP on the Dell's built-in Ethernet, and iperf3 against Linux on real hardware | Left from Phase 12's wrap-up | Dell, lab |

### Removable media (roadmap 11h)

| Item | Why it waits | Waits on |
| --- | --- | --- |
| Real SATA, USB and IDE DVD and Blu-ray drives; multisession discs; the tray lock and the eject button (ADRs 0431, 0432) | QEMU's drives are simulated | Real drives in the lab |
| A real music CD: ripping, playing and its CD-Text (ADR 0447) | The tests use `ob disc-drive` | A real drive and disc |
| Finalizing DVD+R and BD-R discs (close function 6) on real drives (ADR 0449) | Checked only against the emulated drive | Real burners |
| A real floppy drive (ADRs 0435, 0436) | QEMU's floppy controller is simulated | A floppy drive |
| SD readers: UHS-I speeds, eMMC, the write-protect switch, MSI on SD host controllers (ADRs 0437 to 0439) | QEMU 8.2 cannot show these; unit tests cover them | Real readers |
| Ricoh and JMicron readers' quirks (ADR 0445) | Written from other systems' descriptions | Real readers |
| O2 Micro readers are driven as standard SD host controllers | No BSD-licensed description of their quirks exists | A real reader; a description Dukovo can use |
| Realtek PCI readers on real chips (ADR 0448) | QEMU has no rtsx | Real readers |
| CompactFlash cards that run well by DMA, to be listed (ADR 0446) | Every card runs by PIO until one is shown to work | Real cards |

### Reference machines' firmware and devices

| Item | Why it waits | Waits on |
| --- | --- | --- |
| The fixed ACPI power button on both reference machines (ADR 0142) | Firmware differs | Dell, Framework |
| MWAIT idle on real CPUs (scheduler design note), and the deeper C-states the firmware's `_CST` gives: MWAIT states on Intel, I/O-port states on AMD's Zen, the C1E promotion turned off, and the idle governor's choices (ADR 0795) | QEMU does not offer MWAIT or `_CST`, so boot tests exercise HLT alone | OptiPlex 7040, Lenovo M75q, Dell, Framework |
| HWP and CPPC frequency control, thermal zones, embedded controller events, batteries and lids (ADRs 0201 to 0203) | QEMU emulates none of them | Dell, Framework |
| Speed control through the firmware's P-states (ADR 0796) | QEMU offers neither Enhanced SpeedStep nor hardware P-states, and the lab's desktops have HWP or CPPC | The R740 with its BIOS's power management set to the operating system and HWP off |
| The Framework Desktop's embedded controller, fans and ARGB header (ADRs 0207, 0208) | Tested against a simulated EC | Framework |
| Corrected-error interrupts (CMCI on the Dell, Zen 5's counters) and Zen's scalable machine-check banks (ADRs 0169, 0204) | QEMU's CPUs have neither | Dell, Framework |
| The chipset watchdogs: the Dell's TCO timer behind its SMBus controller, and the AMD FCH's (ADR 0167), and an update that hangs falling back through them (ADR 0453; the boot test `update-hang` proves it on QEMU's i6300esb, and the lab's QEMU machines have no watchdog) | Phase 15's rollback relies on them; not proven on hardware | Dell, Framework, AMD lab machine |
| The Dell's touchpad over Intel GPIO, I2C and HID over I2C (ADRs 0233 to 0235) | Tested against simulated controllers | Dell |
| The Dell's DDR4 modules' SPD data (ADR 0232) | QEMU has no SPD EEPROMs | Dell |
| The console over the xHCI Debug Capability (ADR 0160) | QEMU has no Debug Capability | A debug cable |
| VT-d's blocking of compatibility-format interrupts (ADR 0166) | QEMU passes them through | Dell |
| Machine checks that end only the program that read bad memory (ADR 0168) | Not checked on a machine yet | A machine with error injection |
| The jitter entropy test's strict limit (random design note) | If real machines fail it, adopt jitterentropy's rules | Real machines |
| HD Audio and USB audio on real codecs and devices (`sound/hda`, `sound/usb`, ADRs 0322, 0323) | QEMU's codecs are simulated | Lab |
| The MegaRAID Fusion transport on a real card: the PERC H740P's bring-up, LD I/O, the pass-through of SMART and log pages to member disks, the event wait, the battery and the cache flush at shutdown (ADR 0664) | QEMU models only the older MFI parts; Fusion is tested against the crate's simulated firmware | The reference server (Dell PowerEdge R740) |

## Waiting on a phase

### Phase 15: atomic updates and snapshots

| Item | Why it waits | Waits on |
| --- | --- | --- |
| USB repair, which also rewrites GRUB and the EFI system partition, and the installer's reinstall that keeps data (ADRs 0459, 0460) | Rescue covers a machine whose EFI system partition still starts | The installer's next changes |
| Rescue resetting the settings to their defaults (ADR 0460) | Putting back the settings from before the last update covers a bad update | A need |
| Each slot's release list kept beside it, so that `sysupdate check` reads none of the slot's files (ADR 0466) | A check reads the running slot's files whose size matches a wanted one, as a stage does | A need |
| The three cloud canaries (ADRs 0456, 0533) | The reference machine and the lab machines are the canaries: each reports every hour, and one that fails or goes quiet holds the waves | Buying the cloud machines, before 1.0.0-beta.1 |
| Firmware that drivers load for their cards, in firmware sets, with a per-device check that the driver loaded it (ADR 0468) | Sets hold CPU microcode only; no driver Dukovo has loads firmware yet | A port: the first driver that needs firmware (Wi-Fi, release 1.11) |
| Disks other than the root's in the health check's device record (ADR 0468) | Data disks, USB disks and discs come and go with their owner, so a missing one says nothing of the update | A need |
| A summary of the last starts on the EFI system partition, for a root Rescue cannot mount (ADRs 0500, 0501) | Rescue reads the root's records, and says how many starts the boot menu counted as not seen through | A need |
| A boot test that starts Repair startup from the install stick's menu entry, on the hotkey R, and one of a repair that finds the partition readable, with only GRUB or its menu gone (ADR 0503) | The `repair-startup` boot test runs the repair from the live system's shell, on a partition whose FAT is overwritten with zeros, and restarts from the stick in place; the entry and the readable case have unit tests, and the lab test waits too (Lab machines and harness) | When the boot tests gain a third boot |
| How far a start got before Spark, in the kernel or mounting the root, written as it is reached (ADR 0503) | Spark marks the starts that reached their services; Rescue tells the rest from the boot menu's count | A need, with the starts' summary on the EFI system partition |
| Rescue, Repair startup and the memory test unlocking an encrypted root with its recovery key or passphrase (ADR 0501) | No root is encrypted yet | Disk encryption, release 1.2 |
| Unattended updates limited to security fixes, and the security advisories each update fixes, shown by `update` (ADR 0502) | Unattended updates take every release, through the waves; the release notes name fixes | The channel listing advisories per release, 16b |
| Pinning the system so that no newer version is taken (ADR 0502) | `update hold` skips one version and `update later` puts a reminder off | A need |
| SFTP in Rescue, to copy files off over the network (ADR 0540) | Rescue's menu copies the users' and shared files to another disk, and its shell is there over SSH; the only session over SSH is the menu, so that no program that faces the network reads the root's files, and sshd refuses SFTP, commands and forwarding there | A need, after the outside security review of SSH into Rescue (16e) |
| A help session across a home router, through a relay (ADR 0540) | `help-session` needs SSH to reach the computer: the same network, a VPN, or a port the router forwards to it; nothing leaves the network or passes through a server that is not the owner's | A decision by the maintainers, on who runs a relay and what it may see |
| A start without graphics on the Troubleshooting menu, and the window manager's screen check (ADR 0501) | No graphical start yet: every start is text | 1.1, with the window manager |
| `changes --since` a date (ADR 0500) | `--between` and `--list` compare any two starts kept | A need |
| Settings migrations, run before the services start, each with tests in both directions (ADR 0454) | No release has changed a settings format yet | The first release that does |
| On a mirror, a try GRUB counts on one disk's EFI system partition is not counted on the other's until the system next writes the state (ADR 0452) | A machine must start from each disk in turn to try an update more than three times | A need |
| When GRUB cannot write the slot state, the menu still titles the try that it then does not start (ADR 0452) | The default starts, as it should; only the title is wrong | A need |
| The failed attempt's crash log kept beside its settings (ADR 0453) | The log of the fallback says what failed | A need |
| Installs made before 0.15.0 keep a menu that starts `@system.a` directly, and are reinstalled to take updates (ADR 0451) | No public install exists before 1.0.0-alpha.1 | A need |
| Rolling a whole place back to a snapshot, such as all of `/users` (ADR 0461) | Restoring by file or folder covers mistakes; a whole place goes back only with every program that writes there stopped | Rescue's next changes |
| Apps restoring their own data from a snapshot (ADR 0461) | An app's view has no snapshot; a person restores its folder with `snap restore` | A portal for apps |
| Retention set place by place in `snap.toml` (ADR 0461) | One retention serves the default places | A need |
| `BTRFS_IOC_GET_SUBVOL_INFO` on a descriptor of a file that is not a folder (ADR 0461) | The C library asks a folder's `subvolume` method; `ls` and `snap` ask of folders | A need |
| Backups encrypted to post-quantum recipients as well as X25519 (ADR 0463) | The age crate's release with them needs another version of `ml-kem` than the one the build already locks | A port: an age release on the locked `ml-kem` |
| Backups to servers that offer SFTP alone, without a shell (ADRs 0463 and 0465) | The server runs `find`, `cat`, `dd`, `mv` and `rm` over SSH, as any POSIX server can, for streams and restic repositories alike | A need |
| Backup keys in the system key store in place of files readable by root alone (ADR 0463) | The key store comes later | Release 1.2 |
| Restoring a whole machine from the installer, for a computer with no Dukovo on it yet (ADR 0464) | `backup restore --machine` runs on an installed system, so a fresh install comes first | A decision: the installer's restore screen |
| Tags checked when Linux's `age` and `btrfs receive` restore a backup (ADR 0464) | The tag is an HMAC-SHA256 beside each file; Linux's tools read the backup without it | A need |
| Checking who wrote a backup with another of its keys, not the recovery key (ADR 0464) | The tag key comes from the destination's own key; other recipients restore with `--unchecked` | A need |
| A local cache of a restic repository's indexes and snapshots, so that a round to remote storage reads less (ADR 0465) | Each round reads the repository's indexes from the destination | A need: a benchmark of rounds to S3 storage |
| Restic's lock files, so that Linux's `restic prune` never runs on a repository during a round (ADR 0465) | rustic's library writes no locks; backup(8) says not to prune from elsewhere while the machine backs up | A port: a rustic_core release that keeps restic's locks |
| S3 addresses in the virtual-hosted style, and temporary credentials with a session token (ADR 0465) | Path-style addresses and an access key's ID and secret are what every S3-compatible store takes | A need |
| Restic destinations on restic's REST server (`rest:` addresses) (ADR 0465) | A share, SSH and S3 cover the servers people have | A need |
| Owner, mode and times of a place's top folder kept when Linux's `restic` restores it (ADR 0465) | restic sets the top folder of a restore itself; Dukovo's own restore keeps them | An upstream change in restic |
| Which advisories a bundle's update fixes, shown before it is taken (ADR 0389) | The sign-in screens list installed versions with known flaws, and the sheet names the version that fixes each (ADR 0504) | The catalog listing fixes per version, 16b |
| The legal checks of the web console (ADR 0514): the terms of use of CISA's Known Exploited Vulnerabilities catalog and of FIRST's EPSS scores, read before the console shows data from them; an accessibility conformance report that states only what testing shows; no comparison of the console with another product that is not proved; and a patent check of its features | Each needs a person's reading or judgement, and none is code; the console ships nothing that one of them has not cleared | A maintainer, before the console ships |

### Phase 16: server platform and web console

| Item | Why it waits | Waits on |
| --- | --- | --- |
| A bundle that offers a socket its program makes itself, as PostgreSQL makes `.s.PGSQL.5432`: ADR 0477 offers only a socket Spark holds, and a program that takes no inherited socket cannot serve on one | Spark would set the group and mode of the socket once the service has made it; the catalog's PostgreSQL is reached over TCP meanwhile | The first bundle that offers such a socket, 16a |
| `batch`: jobs that wait for a low load (ADR 0478) | `at` and `crontab` run jobs at a time; a job that waits for the load to fall needs the load average the scheduler can read, and no job asks for it yet | 16a |
| updated's and backup's own schedules moved to timers (ADR 0478) | They keep their own clocks, which work; a timer in each service's file is the same schedule in one place, and moves them when their settings do | 16a |
| The system's own service files using service_version 2's keys: `requires`, `wants`, `after`, `[ready]` and `[health]` for the system's services, and `service new`'s template writing version 2 (ADR 0470) | A release writes only what the one before it reads (ADR 0454), and 0.15 reads service_version 1 alone; the system's services start by `order` meanwhile, as before | The release after 1.0.0-alpha.1 |
| bundled refusing a bundle whose `requires_os` is newer than the system, with a message to update (ADR 0470) | `requires_os` is informational; a bundle whose service uses version 2's keys says 1.0, and alpha.1 is the first release any machine runs | Before the first release after 1.0.0-alpha.1 |
| A second process started before the first ends (zero-downtime restarts for programs that cannot take an inherited socket) (ADR 0477) | Spark empties a service's domain before it starts the next process, and Spark's held sockets keep the connections waiting meanwhile | 16a |
| A person's own programs reaching a socket a bundle offers to approved programs (`bundle allow`), and approving a bundle's use of one after it was installed (ADR 0477) | No catalog bundle offers a socket to people's programs yet; a bundle installed without the approval is installed again to ask | 16a |
| sshd taking Spark's socket (ADR 0477) | sshd listens for itself and refuses connections while it restarts | 16a |
| The services that still hold the whole tree (`runs-with-your-access`): authd, backup, bundled, cloud-setup, consoled, firewall, guest-agent, serial-console, and updated for the apps it updates (ADR 0473) | Each needs a view that holds what it reaches and no more, which the finer views now make possible; narrowed one at a time where a view suffices | 16a, in A5 to A8 |
| The update server publishing the troubleshoot signatures as the target `troubleshoot/signatures.toml`, an update file carrying them, and the `update-online` boot test checking that a served set is kept (ADR 0474) | The machine's side is done: the daily check and a stage from an update file or a repository read the target, keep it when its version is newer and refuse a file that does not parse; the repository's `publish_with` writes one, but `updates::publish` and the update server's scripts do not yet, so no server has one to offer | Phase 16, with the update server on Dukovo (16e) |
| The Ubuntu update server's files (`tools/update-server/setup.sh`, its systemd units and Caddy's settings) removed (ADR 0542) | They stay beside `tools/update-server/dukovo/` until the move to Dukovo is done, so that going back is the DNS record alone | After the move, `docs/runbooks/update-server-move.md` |
| Accounts for services that no bundle installs, such as the update server's jobs (ADR 0542) | The jobs run as root without its right to pass owners and modes, each in a view of the folders its file names; the incoming folders are the deploying login's | Phase 17 |
| The `server` preset's web console reachable from private networks, and SSH with keys only once a key is added | The preset sets authd's jobs, `tune`, unattended updates at 03:30 and `dukovo-check`; the console's reach comes with its pages (C3) | Ready to do: `console.reach` arrived with the Security page (ADR 0562) |
| The facts of troubleshoot's planted faults saved from machines that really had each fault (ADR 0474) | Each shipped signature is proved by facts written by hand to match what the kernel, Spark and the health check say; a fault made on a machine and saved with `troubleshoot --save-facts` would also prove that what they say is what the signature reads | Real hardware, for the firmware and disk faults; a boot test that makes the others |
| Rescue naming the cause of a root that does not mount from more than its own line (BOOT-105, ADR 0474) | The starts' records and logs are on the root, which Rescue cannot read then; a short summary of the last starts kept on the EFI system partition would give it more to match | A decision by the maintainers |
| troubleshoot of an older start matching on which services had failed and how full the disks were (ADR 0474) | Spark's states and the filesystems' fullness are read as they are now, so only the newest start has them; an older start matches by its record, what changed and its log | A need: a record of each start's failed services and fullness |
| The `catalog-waves` boot test planting a high flaw whose fix goes ahead of the waves (ADR 0544) | The test bundles carry no SBOM, so the test catalog can list no flaw for them; the rule is proved by `fixes_a_flaw`'s unit tests alone | A test bundle with an SBOM, and advisories for its parts |
| A bundle's own feed going out in waves (ADR 0544) | A feed is signed by its publisher's key and served from the publisher's own host, where we run no signer; its updates reach every machine at once | A need |
| The installer installing the install stick's firmware set, and update files carrying one (ADR 0468) | A machine takes the firmware package by staging a set from the update server or a repository folder after it is installed | Phase 16, with the installer's question (16c) |
| A change of the serial console's settings acting at once (ADR 0481) | `serial` writes the settings for the next start: the kernel and serial-console read the command line, which a start makes | A way to change the kernel's serial settings in a running system, which no plan item asks for yet |
| GRUB's menu on the second port of a PCI function, on a port at a parity or 7 data bits, on a fifth port, and on a PCI domain other than 0000 (ADR 0481) | GRUB's `pciserial` runs BAR 0's first port only, GRUB's `serial` 8 data bits and no parity, and the menu has four slots; `serial` says which console is left off the menu and why | A GRUB that runs them, or a boot loader of Dukovo's own |
| The speed of the SPCR's "as the firmware left it" read from the UART's divisor (ADR 0481) | Taken as 115200 baud, as GRUB takes it | A machine in the lab whose firmware leaves another speed and gives none |
| elevate in the web console, with comments kept by its settings editor (ADRs 0216, 0219) | Dukovo Admin | 16c |
| A page for logforward in the web console: its destinations, their status, their TLS and a test record (ADR 0482) | logforward(8) is set up at a terminal; no board of the console shows it yet | A board for it, then 16c's console |
| TLS and a password for the Prometheus endpoint (ADR 0484) | The endpoint is plain HTTP, answering only the networks `allow` names, as most node_exporter setups run it | A need |
| A bundle's service raising alerts (ADR 0485) | alertd serves root's processes and the system's services alone, which covers every shipped service; a bundle's service runs as an account of its own | A need |
| A certificate authority of its own for a webhook in alerts.toml(5) (ADR 0485) | Webhooks trust the system's roots; a private authority is added to them as dukovo-certificates(7) says | A need |
| A mail queue for sendmail(8) (ADR 0478) | sendmail sends a message at once through the submission server alerts.toml(5) names, and a message that cannot go is the command's failure, with sysexits(3)'s status and a line in the log; cron's mail and a script's are lost unless the caller tries again | A need |
| Silencing an alert for a while (ADR 0485) | An alert is told only when it changes, so one that stays does not repeat; `severity` and `cleared` in alerts.toml(5) quiet a channel | A need |
| A check-in from a second Dukovo server, which alerts when this one stops checking in (ADR 0485) | A machine that stops sends nothing: alertd runs on the machine it watches, and nothing outside it notices | The web console managing more than one server; a lab test with two machines |
| DNS providers' APIs, so that a certificate proved by DNS-01 (a wildcard, or a name on a machine no router forwards port 80 to) renews by itself (ADR 0513) | `cert get --dns` has a person add the TXT records, and certd does not renew a certificate proved that way: each provider has its own API and credentials | A later phase, which picks the providers most people use |
| External Account Binding, which ZeroSSL and Google Trust Services ask for before they make an account (ADR 0513) | `cert get --directory` reaches any other ACME authority that makes an account without it | A later phase |
| `cert get` answering Let's Encrypt's check over HTTP through Caddy (ADRs 0513, 0601) | It binds a free port 80 or writes the answers where nginx serves them, and refuses when another service holds the port; Caddy's settings serve that folder, but its handbook section has it prove names by DNS until `cert get` knows Caddy as it knows nginx | A need |
| TLS-ALPN-01, the check of a name made over port 443 (ADR 0513) | It needs port 443 free or a TLS hook in nginx; HTTP-01 and DNS-01 cover the cases | A later phase, if an authority comes to ask for it |
| Certificates for IP addresses (ADR 0513) | Let's Encrypt gives them only on its short-lived profile; `cert get` asks for DNS names | A later phase, with `--profile` |
| A service's choice of being restarted instead of sent SIGHUP when its certificates change (ADR 0512) | Every server Dukovo ships reads its certificates again on SIGHUP: nginx, PostgreSQL and admind | Zero-downtime restarts (A4) |
| A second step at SSH and at the consoles' text sign-in (ADR 0514) | The console's sign-in rules and each account's second steps are authd's, where the consoles' and SSH's sign-ins already are, so a later change adds the step to `login` and to sshd's keyboard-interactive sign-in without moving anything; `second-step` in admin.toml(5) rules the web console alone meanwhile | A need, before 1.0.0-beta.1 |
| The keyring opened by a sign-in to the web console (ADR 0514) | authd opens a keyring when a person signs in with their password at a console or over SSH; the console's sign-in checks the password and opens none, and the console's pages use no keyring entry; `keyring unlock` opens it at a terminal | A page that needs an entry of the keyring |
| Web fonts for the console (ADR 0514) | None ships: the console's style falls back to the system's fonts, and its security policy allows fonts from its own folder alone | A decision by the maintainers |
| Terminals that outlive admind, and `term list` and `term attach` from SSH (ADR 0517) | A terminal's panes are admind's, and end when the console restarts or stops; the routes and the socket's messages are shaped so that a keeper process can take the terminals over without the page changing | A keeper process, to be made after the console's pages and before 1.0.0-beta.1 |
| A pane's exit status on the Terminal page (ADR 0517) | authd reaps the shell and admind holds only its terminal, so a pane that ends as `exited` has no `status`; authd's audit log has the status | A need |
| The browser's language for a pane's shell (ADR 0517) | admind asks for each shell with no language, so it starts in the machine's; authd takes language settings when they come | The console in languages other than English |
| A look at keys typed while nukesh waits for a cursor answer after a resize (the boot test admin-terminal, the lab test web-console/terminal) | After a resize, nukesh's line editor draws its prompt again, asks where the cursor is and waits up to 2 s for the answer; a line typed in that wait did not reach the shell, from a test client that had not answered and, once, from the Terminal page in Chromium, which answers at once. The boot test reads for 5 s before it types, and the lab test waits until the screen has not changed for 2 s. A pane resized again within that wait may also have its prompt drawn over the lines above it, its last output among them: the lab test lost a line so when it chose a layout less than a second after the one before, and now waits until no pane's screen has changed for 2 s after each | A need: a person who loses keys or output after splitting a pane, changing the layout or resizing the window |
| WebAuthn attestation checking (ADR 0514) | authd takes any passkey of a kind it checks, ES256, EdDSA or RS256, and does not check who made the key, so it cannot limit passkeys to certain makes | A need, for an organisation that allows only certain keys |
| Modules of the `dukovo.system` Ansible collection for the actions that have none: `certificate.renew`, `console.reach` and `console.certificate` (ADRs 0515, 0545, 0567) | Show's task for the services' changes is the collection's `dukovo.system.service`, which reports "changed" only when it changed something; the task for these is `ansible.builtin.command`, which cannot tell a change from no change, so it reports "changed" on its second run too, and the lab test web-console/ansible says so | A need: a playbook that renews a certificate, sets the console's reach or sets the certificate the console serves and must report no change when there is none |
| The web console's lab tests run on QEMU in CI for every PR (ADR 0510) | CI runs no lab tests yet; they run on QEMU before each PR that changes the console | A CI job that runs lab tests on QEMU |
| Screenshots of the real web console for dukovo.org, saved by the lab's web-console category at each release: the duke-nas demo data, dark and light, of the boards the site shows (Overview, Services with Show commands, Reliability, Firewall, the phone views and Move to new hardware); then a clickable demo mode of the console (ADR 0510) | The site shows drawn pictures of the console's boards | The console's pages (C3 to C6) for the screenshots; 1.0.0-alpha.1 for the demo mode |
| Changing a service's file, limits or timer from the Services page (ADR 0518) | No command sets one key of a service file; `service try NAME` opens an editor, so the page shows the limits, the file's path and the command to change them | A `service NAME set KEY VALUE` command, after the console's last page PR |
| Keeping or undoing a `service try` trial from the Services page (ADR 0518) | The page shows the trial and the commands that keep or undo it, since it cannot begin one (the row above) | The row above |
| A per-person view of the Services page | Spark runs no services for a person, only the system's | A need |
| The rest of network(5) from the Networking page: IPv6 choices, temporary addresses, the DHCP server and its reservations | `network set` leaves those keys as they are | A need |
| The rest of a kernel crash dump sent with a problem report, with the person's consent (ADRs 0483, 0531) | A report of a kernel panic holds the dump's `== Panic` section, the report and backtrace the consoles showed; the sections with the kernel's stacks, threads and locks hold what the kernel held, secrets too, and stay on the machine | A need |
| Tests of displays in `hardware check`: colours and patterns that show dead or stuck pixels, and the backlight (ADR 0488) | A test draws on the screen and needs the person to look at it, which takes the window manager (windowd) | Release 1.1, with the window manager |
| `hardware check` saying that a network link is slower than the card and its partner both offer, HW-151 (ADR 0488) | The kernel shows a card's current speed and duplex alone, not the speeds the card offers or its partner does, so a cable that makes a link negotiate down looks like a slow port | A driver that reports what the card and its partner offer |
| `hardware check` counting a card's receive errors, HW-153, on a driver that does (ADR 0488) | The check reads `rx_errors` of each card, which the kernel gives as 0 for every card, since its drivers count only the frames they drop | Drivers that count frames with a bad checksum or length |
| A panic of a program that no service runs, in a problem report (ADR 0531) | reportd finds a panic in the log lines that services write; a command or an app that panics prints to its terminal and leaves no record | A need |
| Attachments to a problem report, such as a screenshot or a file (ADR 0531) | A report is text, and the server takes text alone | A need, and for screenshots the window manager (release 1.1) |
| The status of a sent report checked with the update check, and the update notes saying that an update "fixes a problem you reported" (ADR 0531) | `report status` asks the server when it is run; updated does not ask it | 16b, with the reports server |
| The Report a problem page saying that the reports server keeps no IP address and deletes reports after a year (ADR 0531) | The page says what is sent and where, and the privacy chapter states the server's rules; no report desk exists that the page could state them for, and reportd only sends | 16b, with the reports server |
| Outbound rules that limit reportd to its server (ADR 0531) | reportd may reach any address, as its service file gives the network whole; the firewall's rules do not name a service | A need, with the firewall's rules per service |
| The phone download's port opened in the firewall for the download alone, and closed after it (ADR 0532) | The console's Report a problem page hands the text to a phone by a one-time link on the console's own port, which needs no rule. `report`'s own download at a terminal (`P`, or `--save` with no file) listens on a port of its own, which is for the machine alone: report prints the command that allows the port, and `--port` lets an administrator allow it first | A need, with rules that last as long as a socket |
| Taking back a report that waits in the queue (ADR 0531) | A report waits until it is sent or 30 days pass; `report list` shows it | A need |
| `changes bisect` undoing a change to the settings, a service file or a setting edited by hand, from the snapshots (ADR 0475) | A try leaves out the slot, the boot options and an app's services; the start record holds no settings, which `service check` and `try` cover meanwhile | A need: a failed start that no change in the record explains |
| `changes bisect` finding two changes that break a start only together (ADR 0475) | The search names one change; when the start still fails with that one left out, it says so and `changes --failed` lists every change, and trying pairs takes more restarts | A need: a search that ends so |
| `changes bisect` after an update fell back (ADR 0475) | The update's slot is then neither the default nor the previous version, which the boot menu starts, so a try cannot start it; the failure notice offers no search, and the log says why the update failed | A need |
| A setting for the 60 seconds between a try's verdict and the next restart of `changes bisect`, for a machine nobody sits at (ADR 0475) | The wait lets whoever is at the machine stop the search, and no machine has asked for another | A need |
| A website that passes requests to a program, or sends visitors to another address, added from the web console | nginx's `network.outbound` is optional and is given only with `bundle grant` at a terminal, so the Add a website page cannot make a site that reaches a program or another address | A way for an administrator to give a service bundle's permission from the web console |
| The catalog's summaries and categories in the search of Add an app | The catalog's index holds an app's ID, version and name only, so the search matches those and the titles of the setups | A new index format of the catalog (ADR 0383) |
| The check of a backup opening a database's copy, to see that `pg_restore` reads it (ADR 0570) | `backup verify --restore` restores the newest backup of `/shared` and compares each file with the snapshot it was made from, a database's copy among them, and nothing opens a copy; a copy is tested by restoring it as a new database | A need |
| A copy of a database on a schedule of its own, apart from backups (ADR 0570) | A database is copied before each backup and never on its own, so a machine with no backup place has no copies, and what a database changes between two backups is in no copy. A timer that runs `postgresql-backup` would make them, with a decision where they are kept and for how long | A need |
| A restore that brings back the subscriptions of the copy (ADR 0570) | `database restore` passes `--no-subscriptions` to `pg_restore`, since a subscription connects to another server as soon as it is made, and a restore into a new database beside the first would connect it as well. It would take a choice for each subscription, asked of the person | A need |
| The retry of a certificate that could not be got, tried against an authority that grants it (ADR 0570) | The boot test `admin-certificates` makes a record by hand and has certd try it, which fails because the name leads nowhere, and so tests the schedule, the history and the alerts; no test has a try get a certificate from an authority, the lab's or a public one, whose limits and `Retry-After` the retry has to follow | A need, with a lab machine that the internet reaches on port 80 by a name that leads to it |
| The counts of the days a machine was off, for a website (ADR 0570) | `website count` counts one day a run, yesterday's, and logturn keeps two turned copies of a site's log, so a machine that was off for more than a day counts only the last day, and the older turned logs are cut to two. A count of each day the turned files still hold, with a record of the days counted, would fill the days between | A need |
| A service's `logs` taking more than one entry, each with its own number of turned files to keep (ADR 0570) | A service has one `logs` entry and one `keep`, so the `keep = 2` that nginx's service file sets for the websites' request logs, which are kept for about two days, also cuts any log file of nginx's own that an administrator names in `logs/*.log` from the usual 14 turned copies to 2. With an entry for each pattern, nginx's own files keep 14 while the sites' keep 2: the manifest's service schema, Spark and logturn change | A need: the next change to logturn or to the service schema |
| The Updates page saying that Rescue is being written, and Go back waiting for it (ADR 0454) | After an update proves itself, Rescue is written again from it, which holds the slot state for a few minutes, and `update undo` waits for it; the console runs the command for at most 30 seconds, so Go back pressed meanwhile says that the command did not end in time, and works when pressed again once Rescue is written. The lab test `web-console/updates` waits for the write before it goes back | `sysupdate status --json` telling a write of Rescue under way, so that the page can say so and the action can wait for it as a task |
| Audit lines kept whole: the kernel's log keeps the first 200 bytes of a line, so authd's line for a long elevated command loses its end, and the web console's journal cannot name who changed a file that such a command names after them (ADRs 0210, 0516) | Found by the lab tests `web-console/journal` and `web-console/overview`, whose hand edits are now each a short command of its own; a person who edits a file names it early in a short command, as `elevate vi PATH` does | A decision: a longer record in the kernel's log, or a way for authd's audit lines to reach logd whole |

### Phase 17: Go

| Item | Why it waits | Waits on |
| --- | --- | --- |
| An interface's multicast groups: radix-sysfs does not show the groups an interface has joined, so Go's `net.Interface.MulticastAddrs` lists none, and Go's interface tests name Radix among the systems that list none (ADR 0355) | No program found that reads them | Need |
| cgo on Dukovo itself: the bundle's `go` builds with `CGO_ENABLED=0`, so a package with C code builds only with `ob` on the build machine (ADRs 0356, 0357) | Dukovo has no C compiler for `go` to call | Release 1.17 of the roadmap (Clang) |
| Go's race detector, `go build -race` and `go test -race` (ADR 0357) | No race runtime for Radix | An upstream race runtime for Radix, or a port of it |
| `go build` as fast as on Linux, held in `ob bench` | The bench's Linux machine has no Go toolchain to compare with | A Go toolchain in the bench's Linux machine |
| Go's build modes `c-archive`, `c-shared`, `shared` and `plugin` (ADR 0357) | Go's table of platforms does not enable them for Radix, and Dukovo loads no library at run time for Go code | Need |
| File watching in Go programs: fsnotify has no backend for Radix, so micro and lazygit do not see a file another program changes until they are asked to look again (ADR 0600) | Radix's kqueue has no `EVFILT_VNODE`, and Radix has no inotify (ADR 0353) | Need |
| A clipboard for micro and lazygit: their clipboard modules take their "unsupported" paths (ADR 0600) | Dukovo has no display server | Release 1.1 of the roadmap (windowd) |
| Caddy as a choice of the admin app's Websites and of `website(8)`, beside nginx (ADR 0601) | nginx serves them (ADR 0491) | Need |
| HTTP/3 from Caddy's service, over a UDP socket on port 443 that Spark holds and Caddy binds as `fdgram/N` (ADR 0601) | Spark's UDP sockets are not yet tried with Caddy | Need |
| Zero-copy file transfers in Go programs (`sendfile`, `splice`, `copy_file_range`): `io.Copy` between files and sockets reads and writes through a buffer (ADR 0350) | The C library has none of them | Need |
| `go test -fuzz` for Radix: Go's fuzzing shares memory with a mapped file between processes (ADR 0350) | Shared writable mappings of files (see Files and storage) | Need |

### Phase 18: Linux compatibility and containers

| Item | Why it waits | Waits on |
| --- | --- | --- |
| Neovim and Midnight Commander, as their official Linux builds | Moved off the native port list | 18a |
| Linux's ALSA programs playing sound (ADR 0320) | Need the compatibility layer | 18a |
| nginx on the kernel's event queue, with sendfile and thread pools: it waits with `poll` and copies files through its buffers (ADR 0491) | Built as for a POSIX system until Radix has them | 18a |
| Valkey on the kernel's event queue: it waits with `poll`, on an event loop of the port's own (ADR 0492) | Built as for a POSIX system until Radix has one | 18a |
| The `data` of the event queue's read and write events, which `kevent` reports as 0: the bytes to read, the room to write, the connections waiting (ADR 0353) | nginx's kqueue module reads them, and nginx moves to the event queue with the nginx row above | 18a |
| The event queue's timer, signal, process and file filters (`EVFILT_TIMER`, `EVFILT_SIGNAL`, `EVFILT_PROC`, `EVFILT_VNODE`): a change that names one fails with EINVAL, so PostgreSQL's wait on events, libevent and Python's `select.kqueue`, which name them, are built without kqueue and wait with `poll` (ADR 0353) | Built with `timerfd`, `signalfd` and `pidfd` on the queue | 18a |
| Linux programs: `mremap` with `MREMAP_DONTUNMAP` of shared memory or a file's shared mapping is EINVAL, as before Linux 5.13, and the old range must lie in one mapping, though adjacent ones Linux would merge into one (ADR 0629) | userfaultfd, which `MREMAP_DONTUNMAP` serves, needs only private memory; C libraries move the blocks they mapped themselves | A need: a program that moves shared memory so |
| gVisor's system call tests (`test/syscalls`) in `ob test linux-suite`, beside LTP's: their Bazel build fetches its toolchains and libraries from the network as it goes (ADR 0628) | LTP's tests and the seccomp differential judge the Linux view meanwhile; gVisor's would need their dependencies pinned and fetched by ob, or the built tests kept | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Dukovo's C library's `realloc` of a block it mapped copies it, where the address space's `remap` would move its pages (ADR 0629) | An mlibc patch, measured on a benchmark of large reallocations | A need: a native program that grows large blocks often |
| Linux programs: the priority-inheritance futex operations (`FUTEX_LOCK_PI`, `FUTEX_UNLOCK_PI`, `FUTEX_TRYLOCK_PI`, `FUTEX_WAIT_REQUEUE_PI`, `FUTEX_CMP_REQUEUE_PI`) are ENOSYS, as on a Linux built without them, and a robust list's entry marked for priority inheritance has its word marked `FUTEX_OWNER_DIED` but wakes no one; a `FUTEX_CLOCK_REALTIME` deadline is taken as a monotonic time once, as the wait begins, so setting the clock does not move it; an unknown `FUTEX_WAKE_OP` comparison is refused before the word is changed, where Linux changes it first; private and shared waits of one word are not told apart; a requeue onto a word of other memory than the waiters' wakes them instead of moving them, as their frames hold their own word's memory (ADRs 0617, 0798) | The C libraries use priority inheritance only for `PTHREAD_PRIO_INHERIT` mutexes, which fall back to plain ones; the rest no program depends on | A need: a program that asks for priority inheritance |
| Linux programs: `dup2` and `dup3` close the old descriptor and make the new one as two steps, so another thread that opens a file between them can take the number, and after 8 such races the call fails with EBUSY, as Linux's can; `lseek` with `SEEK_DATA` or `SEEK_HOLE` is two seeks, and a directory's cursor takes only `SEEK_SET` and a `SEEK_CUR` of 0 | A slot method that replaces what a slot holds in one step | A need: a program that races them |
| Linux programs: signal-driven I/O: `fcntl`'s `F_SETSIG` is EINVAL, and `O_ASYNC` in `F_SETFL` and the `ioctl` FIOASYNC are taken and send nothing; the owner `F_SETOWN` names is kept for `F_GETOWN` and sent no SIGIO | Programs that use it fall back to `poll` or epoll, which servers wait with | A need: a program that asks for it |
| Linux programs: raw sockets (`SOCK_RAW`) are EPERM, also in a container given `CAP_NET_RAW`, so BusyBox's `ping`, which opens a raw ICMP socket only, fails, as it does on Linux without that capability; iputils' `ping` takes a ping socket, which works | A raw socket writes and reads whole IP packets, which the kernel's stack takes from no program | A need, with raw ICMP sockets for a holder of a right that stands for `CAP_NET_RAW` |
| Linux programs: `close_range` with `CLOSE_RANGE_UNSHARE` in a process of more than one thread, whose threads share one table, and `pipe2` with `O_DIRECT` (a pipe of packets) are EINVAL; `renameat2` with any flag (`RENAME_NOREPLACE`, `RENAME_EXCHANGE`) is EINVAL, as the directory's `rename` has no flags and each filesystem would take them under its own lock; `faccessat2` with `AT_EMPTY_PATH` on a file is ENOTDIR, as a file has no `check_access` | The C libraries, coreutils and Node fall back on EINVAL, and no program Dukovo runs asks the others; a `rename` with flags in tmpfs, Btrfs and ext4, and a file's `check_access` | Phase 19, with the Linux suites' results |
| Linux programs: `AF_UNIX` sockets have no abstract names (a `sun_path` that starts with a NUL) and no names the kernel picks (`bind` of an empty name), which are EINVAL; network sockets keep no queue of errors (`MSG_ERRQUEUE`) and no urgent data (`MSG_OOB`), which are EOPNOTSUPP; `recvmsg` on a network socket gives no control messages, even when `IP_PKTINFO` or `IPV6_RECVPKTINFO` is set, and a network `sendmsg` with one is EOPNOTSUPP | Abstract names need a namespace of their own, which the Linux view brings; the rest are the native `receive_message` and `receive_error`, which the table does not call yet | Phase 18, the Linux view step |
| Linux programs: the socket options the kernel does not have are ENOPROTOOPT, among them `SO_BINDTODEVICE`, `IP_MULTICAST_IF`, the multicast membership options (which Dukovo's C library gives through `socket_group`), `TCP_CORK`, `TCP_DEFER_ACCEPT` and `IP_MTU_DISCOVER`; `SO_ERROR` on a Unix socket is always 0 | Most programs go on without an option they set; the membership options are the native `socket_group` to call | Phase 18, the Linux view step |
| Linux programs: `POLLMSG` is never reported, as no file has messages of that kind | Linux reports it for no file either but a STREAMS one | A need |
| Linux programs: `prctl`'s timer slack is taken and not kept, `PR_CAPBSET_DROP` is EPERM even for root, and a thread's name must be UTF-8; options other than the name, dumpable, parent-death signal, child subreaper, bounding set, timer slack, `PR_SET_MM` and seccomp's are EINVAL; capabilities are root's all or none, which `capset` cannot change; `sysinfo` gives no load averages, swap or process count, `getrusage` gives only the CPU times, and `waitid`'s `si_uid` is the caller's own user | Capabilities a process can drop come with Dukovo's own privilege model; the Linux view's `/proc` brings the counts | Phase 19, with the Linux suites' results |
| Linux programs: seccomp makes no listener for `USER_NOTIF`, so `SECCOMP_FILTER_FLAG_NEW_LISTENER`, `SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV` and `SECCOMP_GET_NOTIF_SIZES` are EINVAL, and no tracer takes `TRACE`, whose call fails with ENOSYS; refusals are logged on the kernel log's `seccomp:` lines, not as audit records, and the actions logged cannot be changed (`/proc/sys/kernel/seccomp/actions_logged`) (ADR 0623) | A listener is a file whose reader answers another process's calls; container runtimes go on without one, as on a kernel without it | A need: a container runtime or sandbox that requires a listener |
| Linux programs: an epoll instance cannot watch another (EINVAL), as the event queue refuses to watch a queue, where Linux allows nesting up to 5 deep (ADR 0612) | Nested queues need a change of a queue to reach the queues watching it, with a check for loops | A need: a program that nests them |
| Linux programs: in `/proc/PID/fd` of another process, linuxd's links name eventfd, timerfd, signalfd, pidfd and inotify descriptors by the kinds `/processes/PID/files` gives, not by Linux's `anon_inode:` names; a process's own descriptors have Linux's names (ADRs 0613, 0620) | `/processes/PID/files` says what kind of file a descriptor is, not which of the kernel's own files | A need: a tool that reads another process's descriptors by these names |
| Linux programs: `signalfd`'s `ssi_uid` is 0, as the native record of a signal keeps no sender's user; `PIDFD_THREAD`, `pidfd_send_signal`'s thread flags and `TFD_IOC_SET_TICKS` are EINVAL or ENOTTY, and `rt_tgsigqueueinfo` (`pthread_sigqueue`) is ENOSYS; `pidfd_getfd` is EPERM, as `ptrace` is; the alarm clocks of `timerfd_create` are EPERM, as for a program without `CAP_WAKE_ALARM`; a signal `pidfd_send_signal` or `rt_sigqueueinfo` queues with a record names the caller as its sender, with `SI_QUEUE`, not the record's (ADR 0613) | Programs go on without them; a sender's user comes with the signal record's next change | A need |
| Dukovo's C library copies the records of `timerfd_settime`, `signalfd` and `pidfd_send_signal` itself, so a bad pointer faults in the program where Linux gives EFAULT (ADR 0613) | The C library's calls take what a program passes, as glibc's do | A need |
| Ports built without epoll, eventfd, signalfd, timerfd and `memfd_create`, though the C library has them: libevent (and tmux on it), curl, Python, PHP, PostgreSQL, BRLTTY and Tcl (`ports/*/build.sh`, ADR 0612 to 0614) | Each takes them with a boot test of its path over them | Phase 18, one port at a time |
| Linux programs: radix-trace(2) does not record their calls (ADR 0610) | The trace's records name Radix's calls | A need: tracing a Linux program |
| Linux programs: `MADV_WIPEONFORK` and `MADV_REMOVE` are EINVAL, as on a Linux without them, so libraries fall back; `SS_AUTODISARM` for `sigaltstack` is EINVAL | Programs fall back without them | A need |
| memory.jit for a native command of a bundle that runs with your access: it runs in the process that started it, and a process does not give memory.jit to itself, so it runs without (ADR 0624). Sandboxed programs and a Linux bundle's commands get it | No native bundle asks for it; starting such a command as a child of `bundle run` that waits for it, as the sandbox's programs are, would give it | A need: a native JIT command |
| memory.jit for a service: Spark gives a service whose file asks for it the jit capability, to give programs it starts, never memory.jit itself (ADR 0624) | No service needs one yet; PHP's and PostgreSQL's JITs are not built | A need: a service with a JIT |
| A Linux bundle's services: a manifest with `"runtime": "linux"` and services is refused, as its programs run only in a Linux view a person's run makes (ADR 0625) | Spark starts a service in a view of its own, with no linuxd beside it | Phase 18 PR 6, Podman |
| A Linux bundle may not ask for `devices.serial` or `keyring.shared` (ADR 0625) | A Linux view has no serial ports, and a Linux program does not reach authd's keyring | A need: a Linux program that talks to a board, or one that keeps secrets in the keyring |
| Linux programs: glibc's `posix_spawn` returns 0 for a program that is not there, and the child ends with 127, since its `vfork` child reports the failure in memory that on Dukovo is a copy (ADR 0611); musl's reports it through a pipe | `vfork` shares no memory, by design | A need: a program that depends on it |
| Linux programs: thread and process numbers past 2^31, which a Linux `pid_t` cannot hold (the kernel's numbers are 64-bit) | No system reaches them | A need |
| Linux programs: a signal does not cut short a call linuxd has received, and a forwarded call that would wait on Linux (a blocking `recvmsg` on a netlink socket) answers at once, with EAGAIN or what it has; the call's capability cannot write to a shared mapping of a file, which fails with EFAULT (ADR 0618) | linuxd's calls are short and answer at once; an interruptible forwarded call needs an INTERRUPT message to linuxd, and a write to a shared file mapping needs the page cache's dirtying from outside the mapping's space | A need: a program that waits in a forwarded call |
| Linux programs: `/proc/self/exe` opens the program again by its path, so a file replaced since the program started opens as the new one, and opening `/proc/self/fd/<n>` shares the descriptor's open file description (its offset and status flags), as `dup` does, where Linux makes a new one for a regular file (ADR 0620) | The kernel keeps the program's path, not its node; a new description needs the descriptor's node opened again with its path's rights | A need: a program that depends on either |
| Linux programs: linuxd's netlink sockets send no events, so joining a multicast group changes nothing and a program that waits for a change of the network waits for ever; a request that would change the network is refused (ADR 0621) | Events need the kernel to tell linuxd of changes to interfaces, addresses and routes, and a receive that waits (a FUSE poll of the socket's file) | A need: a program that follows the network's changes |
| Linux programs: linuxd's `/proc` is read-only (`/proc/sys` cannot be written), `environ` is empty, `limits` shows the kernel's defaults rather than the process's own, `/proc/stat`'s `processes` counts the processes there are rather than those made since start, a gone process's files answer ENOENT rather than ESRCH, and, outside a container, the cgroup files under `/sys/fs/cgroup` show no limits (ADR 0621; a container's show its domain's, ADR 0635) | The kernel keeps no environment and no per-process limits table in `/processes`; a `linux run`'s linuxd does not read its domain's limits | A need |
| Linux programs: `linux run` asks to let a program read a path among its arguments only at a terminal (ADR 0622) | The graphical session has no prompt for it yet | The desktop's portals (release 1.7) |
| A bundle of files alone: manifest.json(5) names at least one program, so `org.dukovo.linux-base`, which holds libraries only, carries a program, `linux-base`, that says what the bundle is (ADR 0622) | Letting a manifest name none changes the format the catalog and the installer check | When a second bundle of files alone is wanted, such as a runtime of the SDK (release 1.5) |
| Linux programs that need libraries beyond the Linux base (glibc, the C++ runtime, zlib, zstd, xz, bzip2, libffi, expat, libuuid, libcrypt), such as GTK, Qt or a distribution's OpenSSL, do not find them (ADR 0622) | The base is kept small for servers' programs | Release 1.15 (Linux desktop apps) |
| Linux programs: linuxd serves no `/proc/config.gz`, so a program that reads which options the kernel was built with, as LTP's cases do before they start (those of eventfd and pidfd among them), finds none | The options a Linux kernel offering what the table offers would be built with need choosing, and keeping true as the table grows | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `uname` names Linux 6.1 (`6.1.0-dukovo`), so a program that asks for a later Linux before it uses that Linux's calls goes without them | The release named is one whose calls the table has; a later one is named as the table gains its calls | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `listen`, and `bind` to a port the program names, are EACCES under `linux run`, which gives a program the outbound and local networks and not `network.listen` (ADR 0622) | A person's Linux program that serves needs a way to be given the ports it may take, as a bundle's manifest names them | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: files of `/proc/sys` and `/proc/sysvipc` that linuxd does not serve are ENOENT, among them `kernel/tainted`, `kernel/core_pattern`, `fs/pipe-max-size`, `fs/pipe-user-pages-soft`, `fs/inotify/max_queued_events`, `kernel/shmmax`, `kernel/shmmni`, `kernel/shmall` and `sysvipc/shm` (ADR 0621) | Each is served when the kernel keeps what it says | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `IPC_SET` in a user map changes only an object's mode; a change of its owner or group is EPERM (ADR 0634) | The System V core keeps real owners, every one of them the map's maker, and has nowhere to keep the inside ids a change would show, as a file's owner record keeps them (ADR 0632) | A need: a container's program that gives its objects to another of its users |
| Linux programs: the kernel's keyrings (`add_key`, `request_key`, `keyctl`) are ENOSYS | A person's secrets are authd's keyring's, which a Linux program does not reach (ADR 0625) | A need: a Linux program that keeps its keys in the kernel |
| Linux programs: POSIX message queues (`mq_open`, `mq_timedsend`, `mq_timedreceive`, `mq_notify`) are ENOSYS | No program Dukovo runs uses them; they would be files of a memory filesystem, as Linux's `/dev/mqueue` holds them | A need |
| Linux programs: copying between descriptors in the kernel with `splice`, `tee`, `vmsplice` and `copy_file_range` is ENOSYS, so programs copy through buffers of their own, as libuv and coreutils fall back to doing; `sendfile`, which nginx does not fall back from, copies a file through the kernel's memory a piece at a time, not from its cached pages | Each is the kernel's reads and writes in a loop; moving a pipe's or a file's pages without a copy needs pipes that hold pages | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: POSIX timers (`timer_create`, `timer_settime`, `timer_gettime`, `timer_getoverrun`, `timer_delete`) are ENOSYS; `setitimer` and `timerfd` work | Each is a kernel timer that sends a signal, as `setitimer`'s does | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `ptrace` is ENOSYS, so no debugger or tracer such as gdb or strace runs on them | Tracing needs the kernel to stop a thread and give another its registers and memory, which Radix offers no program | A need: a debugger for Linux programs |
| Linux programs: `sched_setparam`, `sched_setscheduler`, `sched_setattr`, `sched_getattr`, `ioprio_get` and `ioprio_set` are ENOSYS | Linux's policies and priorities would map to the scheduler's weights and classes and the disks' I/O weights (ADR 0476) | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: setting and removing extended attributes (`setxattr`, `fsetxattr`, `removexattr` and the like, `file_setattr`, `file_getattr`) are ENOSYS | The table does not call the filesystems' extended attributes yet | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: other calls the table does not have are ENOSYS: `fadvise64`, `readahead`, `cachestat`, `mlock`, `mlockall`, `munlockall`, `mincore`, `adjtimex`'s modes, `fchmodat2`, `kcmp`, `mseal`, `name_to_handle_at`, `openat2`, `remap_file_pages`, `sync_file_range`, `sysfs`, `ustat`, `futex_waitv` and `membarrier` | Programs go on without most of them; each is added with LTP's cases for it | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: memory both writable and executable is EACCES but for the anonymous private memory of a process given memory.jit, which `linux run` gives with `--allow-jit` (ADR 0624) | No page of a file is ever writable and executable | A need: a program that maps a file so |
| Linux programs: a `time` namespace: `unshare` and `clone` with `CLONE_NEWTIME` and `setns` of a time namespace are EINVAL, and `/proc/PID/ns/time` shows the machine's id in a container too (ADR 0634, ADR 0639) | The kernel has one clock for every container | A need, with the `time` namespace row under Containers |
| Linux programs: leases (`F_SETLEASE`, `F_GETLEASE`) are EINVAL, and `F_GETLK`, when several of another process's locks are in the way, may name one other than the first in the file, which Linux names | A lease is broken by a signal to its holder, which waits on signal-driven I/O (its row above) | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: a process that shares its parent's memory, descriptors, folders or signal handlers (`CLONE_VM`, `CLONE_FILES`, `CLONE_FS` or `CLONE_SIGHAND` without `CLONE_THREAD`), or one made with `CLONE_PARENT`, is EINVAL: Dukovo's threads share all of them and its processes none | A process that shares some of them would need the kernel's process to hold them apart from its threads | A need: a program that shares so |
| Linux programs: a descriptor opened with `O_PATH` reads as one opened to read, and the calls that take an open file take it (`accept`, `epoll_ctl`), where Linux's give EBADF; `O_PATH` with `O_NOFOLLOW` of a symbolic link is ELOOP, where Linux opens the link | Radix has no right narrower than reading to name a file by | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `pread`, `pwrite`, `preadv` and `pwritev` (and their `2` forms) on a pipe or FIFO read or write it where Linux's are ESPIPE, so one of an empty pipe waits; `pwrite` to a file opened with `O_APPEND` writes at the offset given, where Linux's appends | The table passes the offset to the file, which a pipe ignores | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: a program's file can be opened to write while it runs, and a file open to write can be run, where Linux's are ETXTBSY | Radix keeps no count of a file's writers for `exec` to check | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `fallocate` takes no room ahead of writes: mode 0 only makes the file longer, `FALLOC_FL_KEEP_SIZE` does nothing, and holes and zeroed, collapsed, inserted and unshared ranges are EOPNOTSUPP | No filesystem of Radix keeps room for a file it does not hold, nor frees a range inside one (see `posix_fallocate(3)` under Files and storage) | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: a working folder renamed while a program is in it leaves the program's relative names at the old path, which is ENOENT | The working folder is kept as a path, not a node | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `ioctl`s the table does not have are ENOTTY: `SIOCGIFCONF` on a socket, `RNDGETENTCNT` on `/dev/urandom`, `PROCMAP_QUERY`, and `PIDFD_GET_INFO`'s `PIDFD_INFO_EXIT` | Programs ask netlink for interfaces, or an interface's index, name, flags and queue length by `ioctl`, which linuxd answers; the rest no program Dukovo runs asks | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: calls given an argument of the wrong kind fail with another error than Linux's, or succeed: `accept` of a datagram socket (EINVAL), `getsockopt` of an unknown level (ENOPROTOOPT), a terminal's `ioctl` with a bad address (ENOTTY), `mmap` of a closed descriptor (EINVAL), `fsync` and `fdatasync` of a pipe, socket or FIFO (no error), `linkat` (EBADF where Linux gives ENOTDIR), `socket` of an unknown protocol (EPERM), `socketpair` of a family or protocol it lacks (EOPNOTSUPP), `settimeofday` of a bad time (EPERM before EINVAL), `dup2` past the descriptor limit; and `signal` of SIGKILL, one of `statx`'s bad arguments, `FUTEX_CMP_REQUEUE` to a word not mapped and `tgkill` past `RLIMIT_SIGPENDING` succeed, and `writev` with a bad buffer after a good one writes the good one and still fails | Each is put right with LTP's case for it | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `/proc/PID/maps` shows memory that may only be written as readable too, as write implies read in Radix's rights; there is no `/proc/PID/pagemap`; `MAP_GROWSDOWN` memory does not grow; `MAP_32BIT` is ENOMEM and there are no huge pages; `/dev/zero` does not map shared; `mprotect` at address 0 is EINVAL, not ENOMEM; and `fstat` of a memfd gives another size than Linux's in one of LTP's steps | Each is put right with LTP's case for it, or recorded as Radix's own | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `SA_RESETHAND` clears `SA_SIGINFO` with the handler; a process past its `RLIMIT_CPU` is sent no SIGXCPU; and `rt_sigqueueinfo` to a thread's number other than the process's is ESRCH | Each is put right with LTP's case for it | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: `dup` fails before a process holds as many descriptors as `RLIMIT_NOFILE` allows | The limit `getrlimit` gives and the room of the process's table are to be brought together | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: smaller differences LTP's cases find: a signal that dumps core on Linux leaves no core file, as a crash record is kept instead (ADR 0530); `personality` refuses `ADDR_LIMIT_32BIT`, `STICKY_TIMEOUTS` and `UNAME26`; `ARCH_SET_CPUID` works though `/proc/cpuinfo` has no `cpuid_fault`; `getgroups` leaves out the process's own group; `EPOLLEXCLUSIVE` wakes more waiters than one; SCTP is EPROTONOSUPPORT; inotify reports two watches' events in another order and `/proc/PID/fdinfo` shows no watches; a `/proc/PID` folder's descriptor is not taken as a pidfd | Each is put right with LTP's case for it, or recorded as Radix's own | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: LTP's cases whose logs do not yet say why they fail on Dukovo: `clock_nanosleep01`, `epoll_wait06`, `getpgid01`, `signal06`, `utime07` and `waitpid01` | Each case's whole log (`out/test/linux-suite-failed.log`) is read first | Phase 18: working down the Linux suite's skips (ADR 0628) |
| Linux programs: the LTP cases of credentials and capabilities in a container (`linux-suite-container.txt`), and linux-core's `credentials`, `uts` and `exec_filter` cases, run in no boot test: they need a container, whose first process a runtime puts in a user map and a host name with radix-process(2)'s `join`, and gives its profile with `exec_filter` (ADR 0632, ADR 0634) | No boot test makes a container yet | Phase 18 PR 5, the container runtime |
| Containers: a CPU quota (`cpu.max`) and CPU sets for a container, which `linux.resources.cpu.quota`, `period`, `burst`, `cpus`, `mems` and `idle` ask for and Hull refuses by name; the kernel only weighs domains against each other (ADR 0635) | A resource domain has a CPU weight and no quota, and the scheduler has no CPU sets; the runtime-tools' `linux_cgroups_cpus` and `linux_cgroups_relative_cpus` wait on them | A need, with the CPU quota row under Kernel and memory |
| Containers: pause, resume and checkpoint: `hull pause`, `resume`, `checkpoint`, `restore` and `ps` are read and refused (ADR 0635) | The kernel cannot freeze a domain's processes or save one's state | A need |
| Containers: a log in the journal. hull-monitor refuses the `journald` log driver and keeps `k8s-file` logs (ADR 0636) | Dukovo has no journal service that takes a container's output as a stream with its labels | A need, with a journal that takes them |
| Containers: a `time` namespace, SELinux and AppArmor labels (`linux.timeOffsets`, `process.selinuxLabel`, `process.apparmorProfile`, `linux.mountLabel`), huge page, RDMA and network class limits, NUMA memory policy and scheduler settings, which Hull refuses by name (ADR 0635) | The kernel has one clock for every container, no labels, and none of the others; the runtime-tools' `linux_process_apparmor_profile`, `linux_mount_label`, `linux_cgroups_hugetlb`, `linux_cgroups_relative_hugetlb`, `linux_cgroups_network` and `linux_cgroups_relative_network` wait on them | A need |
| Containers: the runtime-tools' `linux_cgroups_devices` and `linux_cgroups_relative_devices` (a control group's device rules, which a container's view does by its devices) and `linux_rootfs_propagation` (Hull takes the propagation and ignores it, which the test sees as wrong) wait with their reasons in `tools/xtask/src/test/containers-validation.txt` | Each needs something Hull or Dukovo lacks | A need |
| Containers: a mask or a read-only place beneath linuxd's `/proc` or `/sys` (`maskedPaths` such as `/proc/kcore`, `readonlyPaths` such as `/proc/sys`) is left out with a note, as Hull puts no folder under a view's folder of linuxd's (ADR 0640); runtime-tools' `linux_masked_paths`, `linux_readonly_paths` and `linux_devices` wait for a run as root, as they make device nodes | Hull reads the root filesystem's and the person's folders to lay out a view, and not linuxd's; device nodes need root | A need: a container that must not read what such a mask hides; a root run of the validation tests |
| Containers: `hull image` has `unpack` and `flaws` only, with no command to list images or to remove a container's folder (the module's `remove_container`, which fails while the folder is open); the compiler of seccomp profiles answers by the profile's order where libseccomp lets a rule with no argument tests win and orders overlapping tests by its own tree, so a profile with overlapping rules of different actions may differ from libseccomp's (ADR 0637); and Podman's profile in the tree is containers/common v0.64.2's, whose differences from the pin PR 6 uses are to be listed in the test when it moves | The commands that name an image come with Podman's storage, which keeps and removes images itself; Podman's own profile has no such rules | Phase 18 PR 6, Podman |
| Containers: `hull image flaws` reads the package databases of Alpine, Debian and Ubuntu and leaves out rpm's, so an image of Fedora, Red Hat, SUSE or Amazon Linux is refused with its distribution's name (ADR 0647) | rpm's database is an SQLite or Berkeley DB file, and its versions have an order of their own (rpmvercmp), which the flaws reader of `dkv` does not have; the images Podman's tests pull (alpine, debian, ubuntu, and the nginx, postgres and redis images on them) need only the other two | A need: an image of an rpm distribution that someone asks for |
| Containers: a domain keeps the CPU time of the processes that have ended: `hull events --stats` and linuxd's `cpu.stat` sum the `user_ns` and `system_ns` of the processes alive now, so a container's total falls when one ends, and Podman reads a fall as a restart (ADR 0642) | A resource domain has no counter of its own for CPU time; `/processes` lists the live processes only | A need, with a CPU counter in the resource domain that outlives its processes |
| Containers: `podman stats` shows 0 for the network: `hull events --stats` prints no `network_interfaces` (rx and tx bytes, packets, errors and drops of the container's interface), as a network space keeps no counters (ADR 0642) | The kernel counts nothing for a space's `eth0` or a segment | A need, with the kernel counting a space's traffic |
| Containers: Podman commands Dukovo's build leaves out or refuses: `podman machine` and `podman farm` are not built (`cmd/podman/main_machine.go`); a person's `podman mount` and `podman image mount` are refused ("cannot mount using driver btrfs in rootless mode"), and `podman unshare` runs its command as the person with no namespace, so it does not lift that; a person's `--userns` of `private`, `auto`, `keep-id` or `nomap` is refused, as a person's container has the person's own map; Quadlet's own `.container` files are not read (ADR 0646) | A machine and a farm need a virtual machine manager and a fleet of builders; Linux mounts a rootless layer only inside the user namespace `podman unshare` makes, which Dukovo never makes (ADR 0632); a map of a container's own makes storage give its layer other owners by chown, where Dukovo keeps a container's owners in records; Dukovo's container services are `service.toml` files | A need: a person's mount could give the layer's own folder, which the person owns |
| Containers: `podman top` runs the image's own `ps` in the container, so an image with none (a distroless one) has no `top`, and the columns are the ones that `ps` takes: the default leaves out `pcpu`, which BusyBox's refuses (ADR 0641) | Linux's Podman reads the container's processes from the machine's /proc, which Radix does not have; the keeper knows its domain's processes but gives no figures for each | Phase 18's step after step 7, with the keeper giving each process's user, parent, times and command |
| Containers: the Podman boot tests have no pod step: a pod needs the Kubernetes pause image from `registry.k8s.io`, which `ob` does not fetch from, and Docker Hub holds no current one (`containers-podman`) | No pause image is pinned as a fixture | A pause fixture from a registry `ob` can reach |
| Containers: no boot test checks an image's signature: `podman load` of an `oci-archive` carries none, so `podman image trust` and signed pulls need a registry or a signature store (`containers-images`) | A signature is read on a pull from a registry, and the fixtures are loaded from archives | A test registry on the disk or a signature fixture |
| Containers: a container is on one network segment at most: `hull network connect` is refused for a container on a network already ("disconnect it first"), and `join_segment` of a space with a place is `exists` (ADR 0638) | A space has one `eth0`, one address and one gateway | A need: a container that is on two networks |
| Containers: the containers of a segment reach one another by their addresses on any port, and no firewall rule applies between them: the members of a segment reach one another through it directly, never through the machine's cards or its firewall (ADR 0638) | The firewall's rules are for what comes through the machine's cards | A need: a container that must not reach its neighbors |
| Containers: Podman's networks (`hull-network`, `hull-dns`): macvlan and ipvlan networks, a network with no way out (`internal`), a bridge option (`mtu`, `vlan`, `isolate`, `mode`), static routes, the `dhcp` and `none` address assignments, a fixed MAC address for a container and a container on two networks are refused with their reasons; the MAC address shown is made from the IPv4 address; a network has one IPv4 subnet and at most one IPv6 one; a network that is up with other subnets than the ones Podman holds for it fails to open, and the error names Podman's subnets only, as the kernel does not tell a live segment's | A segment has one prefix of each family, a gateway that is its first host, one place for a space and no link layer or way to be cut off from the machine's network | A need, with the kernel giving a segment more than that |
| Containers: a container on a network with an IPv4 subnet only also gets an IPv6 address on the segment, which Podman does not show | A space's place on a segment takes an address of each family the segment has | A need, with the kernel letting a place leave a family out |
| Linux programs and containers: mount propagation. `MS_SHARED`, `MS_SLAVE`, `MS_PRIVATE` and `MS_UNBINDABLE` at the root of a view or an attachment are taken and change nothing, as no mount propagates; Hull takes `rootfsPropagation` and ignores it (ADR 0639) | A mount made in one view is not shown in another | A need: a program that relies on a mount appearing in another namespace |
| Linux programs: `pivot_root` changes the root of the caller only, where Linux's changes the root of every process of the mount namespace that has the old one; the caller's root must be its mount namespace's root, or the call is EINVAL (ADR 0639) | A process's root is its own view; the other processes keep theirs | A need: a program that pivots the root for the processes beside it |
| Linux programs: `mount` of a block device, and of any filesystem but `tmpfs`, `proc`, `sysfs` and `cgroup2`, is EPERM, `mqueue` among them; the `data` of a mount is not read (ADR 0639) | A view attaches folders and those four filesystems | A need: a program that mounts a disk or an image |
| Linux programs: a `proc` mount in a nested number space shows the processes of the container's number space, where Linux's shows the number space it is made in (ADR 0639) | The mount shows the `/proc` the view shows, which linuxd serves for the container's number space | A need: a program that mounts `proc` in a number space it made |
| Linux programs: joining a namespace by a file bind-mounted from a `/proc/PID/ns` link is not made: `setns` takes a link in `/proc/PID/ns` or a process file (a pidfd), and Hull takes `/proc/PID/ns/NAME` paths (ADR 0639) | A namespace is reached by a process's link in `/proc/PID/ns` or a process file | A need: a program or a runtime that keeps a namespace by a bound file |
| Linux programs: `unshare(CLONE_NEWNS)` in a process of several threads is EINVAL, as is `setns` of a user or mount namespace in one, where Linux changes the calling thread alone (ADR 0639) | A process's threads share its view | A need: a threaded program that gives one thread a mount namespace |
| Containers: the runtime-tools' `linux_ns_path` waits for a run as root: it runs `unshare --ipc` (and `--mount`, `--net`, `--pid`, `--uts`) without a user namespace, which Linux allows only to root; the case `containers-runtime` checks the same join by path as a person who is not root, with `unshare --user --net` (ADR 0639) | A person who is not root cannot make those namespaces without a user namespace, on Linux or here | A root run of the validation tests, as for `linux_masked_paths` |
| Linux programs: `umount2` with `MNT_EXPIRE` is EINVAL, where Linux marks a mount expired on the first call and unmounts it on the second if it was not used between (ADR 0639) | Dukovo keeps no list of expired mounts | A need: a program that expires mounts |
| Linux programs: `mount` with `MS_REMOUNT` and without `MS_BIND`, which changes a filesystem's own flags, is EPERM; a remount that makes a locked read-only attachment writable is EPERM too, as Linux's `can_change_locked_flags` has it (ADR 0639) | A remount with `MS_BIND` changes an attachment's read-only flag, which is all a view keeps of an attachment's flags | A need: a program that remounts a filesystem with its flags |
| Linux programs: a mount over the root of the view itself is EBUSY; `pivot_root` puts a new root there (ADR 0639) | The root of a view is not an attachment, so nothing is put over it | A need: a program that mounts over its own root |
| Linux programs: Linux's `verify_root_map` is not made: writing the `uid_map` of a user namespace that maps the parent's id 0 needs CAP_SETFCAP in Linux and does not here (ADR 0639) | The write of a map checks the ranges and CAP_SETUID and CAP_SETGID, not CAP_SETFCAP | A need, with file capabilities for programs of a user map |
| Linux programs: a program run from a user map made below the capability's (a program's own `unshare --user` in a container) gets no set-user-ID, set-group-ID or file capabilities from the file it runs (ADR 0632, ADR 0639) | A file's set-ID bits and capabilities are not applied in a map a program made | A need: a set-user-ID program run inside a user namespace a program made |
| Linux programs: a namespace a program makes with `unshare --user` below the machine's map shows the person's files by the ids of its own map, and the real gate decides what it may do: a capability it holds there, such as CAP_DAC_OVERRIDE, does not read a file of the person's own whose mode refuses the person (ADR 0632, ADR 0639) | The real gate decides what a caller in a map it made below the machine's may do, and the mapped gate only narrows (ADR 0632) | A need: a program that relies on such a capability over the person's files |
| Containers: joining another process's `mount` namespace by path (`/proc/PID/ns/mnt` in `linux.namespaces`) is refused by Hull: it sets up a container's root in a mount namespace of its own or its maker's, and cannot set one up inside another process's (ADR 0639) | A view is built from the bundle's `root`, which a joined view would replace | A need: a container that joins a running container's mounts |
| Containers: a container with no `pid` namespace of its own (`--pid=host`) is refused, as Hull numbers a container's processes in a number space of its own and linuxd shows them by it; the runtime-tools' `linux_ns_itype`, which removes the pid and user namespaces too, waits for it: a container with no `user` namespace runs in a map of the person's own id, whose link is not the person's (ADR 0635, ADR 0639) | Hull numbers every container's processes in a number space of its own, and linuxd shows them by it | A need: a container that shares the machine's process numbers |
| Linux programs: linuxd's netlink changes `lo`'s addresses and `IFF_UP` and nothing else: `RTM_SETLINK`, `RTM_NEWLINK` without `IFF_UP`, any change of `eth0`, and routes are EOPNOTSUPP, and `RTM_NEWADDR` of an address `lo` has is EEXIST with or without `NLM_F_REPLACE` (ADR 0638) | `eth0`'s addresses and state are the segment's | A need: a program that renames a link or gives it another address |
| Linux programs: a process with CAP_NET_ADMIN that is not root of the container's user map cannot write the files of `/proc/sys/net/ipv4`, which are 0644 and root's, where Linux lets it (ADR 0638) | A write is allowed by the file's mode, 0644 and root's | A need: a non-root program that sets a network setting in a space it made |
| Containers: a container's `/proc/net/tcp` and `/proc/net/udp` list the sockets on its `lo` and on its segment; a connection it makes through the gateway or out of the machine is on the machine's stack and is listed in the machine's files, with the machine's address, where Linux lists it in the container's with the container's address (`getsockname` shows the container's address) (ADR 0638) | A space's listing walks its own interfaces, and a carried socket keeps no mark of the space it belongs to | A need: a tool in a container that lists its outgoing connections |
| Containers: a bounded stop of a container service whose container ignores its signal. Foreground `podman run` passes the stop signal to the container and enforces no timeout (`--stop-timeout` applies to `podman stop`), so such a container is ended with the service's domain at `stop.timeout` plus `STOP_MARGIN`, and the next start's `--replace` removes what remained; its address in the networks' database stays taken until then (ADR 0646) | Spark sends one signal and waits; a container that ignores it needs `podman stop`'s own signal and kill | A need: Spark running `podman stop` with the service's options, or a stop command in service files |
| Containers: a container with a terminal, or one that can make terminals (its maker has `/devices/ptmx`), sees every pseudo-terminal of its maker's in `/dev/pts`, as Hull attaches the maker's `/devices/pts` there; a container that has none and can make none gets an empty folder (hull(1)) | Radix has one pseudo-terminal folder for the machine, where Linux mounts a devpts of its own for each container (`newinstance`) | A devpts instance of the kernel's for each view |

### Phase 19: server hardware

| Item | Why it waits | Waits on |
| --- | --- | --- |
| Native PCIe hot-plug through `_OSC` (ADR 0660, ADR 0663) | Each host bridge's `_OSC` is asked for AER, the PCIe capability and DPC, which the kernel handles; taking hot-plug before anything handles it would leave slots the firmware runs today unattended | Phase 19 step 10 (disk hot-swap) |
| More than 256 CPU threads and more than 8 NUMA nodes (ADR 0660) | Each address space's 4 KiB frame holds one 64-bit word per CPU to track which CPUs loaded its TLB generation (`Space::seen`), and that frame is full at 256 CPUs; the array needs a new design before the limit can rise | Phase 19's second part (19b) |
| Correcting a TSC warp between packages (ADR 0660) | The kernel measures the first CPU of each other package against the boot CPU and logs the result, but does not correct it, as Linux's `tsc_sync` does; no machine seen so far shows a warp to test a correction on | A machine that shows a warp between packages |
| NUMA tested beyond QEMU's emulated nodes: every device on its node, and memory placement, on two sockets | QEMU's nodes are emulated, and the lab has no two-socket machine yet | Phase 19 step 13, on the reference server |
| Machine-check errors named by DIMM slot where the firmware does not report them: AMD's UMC banks by chip select, Intel's by the ADXL address translation (ADR 0662) | The firmware's reports name the DIMM (step 4); the CPUs' own banks still name a bank and channel | A machine whose firmware leaves memory errors to the kernel; the R740's is checked in Phase 19 step 13 |
| The ERST, the firmware's store of error records kept across boots, and EINJ, its error injection (ADR 0662) | The BERT gives the errors that ended the last boot; injection is for tests the lab's QEMU tables already cover | A need, or the R740's firmware runs in step 13 |
| GHES sources signalled by an external interrupt or a GSIV routed to their interrupt, instead of read every second (ADR 0662) | Every second is soon enough for a record the firmware keeps until it is read, and no machine seen so far uses them | A machine that does |
| A GHES block that the firmware moves after the kernel mapped it (ADR 0662) | The address is read once and the block mapped for good; a move is logged once and its records are not read | A machine that moves them |
| The second memory error section format of UEFI 2.10 (ADR 0662) | Recorded as a memory error, not decoded; firmware seen so far uses the first | A machine that uses it |
| Arm's GHES notifications: GPIO, SEA, SEI and SDEI (ADR 0662) | Dukovo is x86-64 until 1.17 | Arm servers (1.17) |
| The raw record of a hardware error in the web console: a machine check's bank and registers, a PCIe error's status registers, shown when its row is chosen (ADR 0662) | `/kernel/ras/errors` keeps each error's decoded line, not the record it came from; a PCIe error's line names each status bit and holds its header log (ADR 0663), and `hardware errors` and the Hardware errors card show that line | A need the decoded line does not meet |
| Driver recovery after a fatal PCIe error or a containment (DPC): the kernel marks the device failed and its driver cannot use it until the machine restarts (ADR 0663) | Recovering a device means resetting it, restoring its configuration and having its driver start it again, which is the work of disk hot-swap and hot-plug | Phase 19 step 10, with hot-plug |
| Enhanced DPC and root port programmed I/O (RP PIO) errors: the kernel turns on DPC's trigger on ERR_FATAL only, and a root port that reports a programmed I/O error is not given its own handling (ADR 0663) | No machine in the lab or in QEMU has eDPC to test it on | A machine with eDPC |
| ECRC: end-to-end CRC checking and generation are left as the firmware set them (ADR 0663) | Linux turns them on only on request, and the errors they report are counted as any other | A need: a device or a setting that asks for it |
| Native PCIe power management events (PME) and latency tolerance reporting (LTR): `_OSC` does not ask for them, so the firmware keeps them (ADR 0663) | Nothing in the kernel handles a PME message or reports a latency | A need: wake from a PCIe device, or power management that uses LTR |
| Error Disconnect Recover (EDR): the firmware's way to have the system software recover a port after DPC, through an ACPI notification (ADR 0663) | The kernel handles DPC itself where `_OSC` gives it; a platform that keeps DPC and asks for EDR is not handled | A machine that uses it |
| Self-tests of SCSI and SAS disks: starting and aborting one (SEND DIAGNOSTIC) through `SELF_TEST`, and following it (ADR 0665) | `SELF_TEST` knows only SATA and NVMe; a SCSI disk's log of tests is shown with its health, but nothing starts a test | Phase 19 step 13, once the SAS disks of the reference server are in the lab |
| Changing a MegaRAID controller's configuration: making and deleting volumes, hot spares, starting a patrol read or a check, importing a foreign configuration (ADR 0664) | The driver shows what the firmware has; changing it needs its own commands, their checks and the console's forms | Phase 19 step 9 (RAID on the Storage page) |
| MegaRAID volumes and pass-through disks made or added while the machine runs (ADR 0664) | The controller's thread logs the event, and the disk is used from the next boot; adding a disk at run time is disk hot-swap's work | Phase 19 step 10 |
| Resetting a MegaRAID controller whose firmware faulted, and taking its commands back (ADR 0664) | A fault is shown in `/kernel/raid/<n>/controller` and its disks fail their commands until the next boot; a reset needs a card to fault on | Phase 19 step 13, on the reference server's H740P |
| SFP+ modules: their information, and fiber ports | No driver reads a module's EEPROM, and the cards with cages are the server cards | Phase 19 step 12 |
| IPMI over SMBus (SSIF) (ADR 0661) | The kernel finds the BMC through its KCS ports only, and the SMBus controller drivers that SSIF rides on are not written | A server whose BMC offers SSIF alone, and an SMBus controller driver |
| IPMI's BT interface and memory-mapped KCS (ADR 0661) | Only KCS on I/O ports is found, from ACPI and SMBIOS; QEMU's `isa-ipmi-bt` and a mapped KCS are not tried | A machine that has one |
| The SPMI table as a way to find the BMC (ADR 0661) | ACPI's `IPI0001` device and SMBIOS's type 38 find every BMC seen so far, so SPMI is not read | A BMC that only SPMI describes |
| IPMB bridging to other controllers (ADR 0661) | Only the system interface, the BMC itself, is addressed; a sensor owned by another controller is listed in `bmc sensors` and `hardware sensors` as not reachable, and `ipmitool` commands to another address fail with EOPNOTSUPP | Phase 19 step 13, on a server with sensors behind another controller |
| The ACPI IPMI operation region (ADR 0661) | Firmware's AML that reaches the BMC through the region gets no answer, which the kernel only notes in its debug log | A machine whose AML needs it |
| The BMC's asynchronous events (ADR 0661) | `IPMICTL_SET_GETS_EVENTS_CMD` is accepted and no event is delivered; metricsd looks at the event log each minute instead | A program that needs an event at once |
| FRU devices other than 0, and FRU multi-records (ADR 0661) | `bmc fru` reads the inventory of device 0 and its chassis, board and product areas, which every server seen so far puts its inventory in | A server whose inventory is elsewhere |
| The maker's own boot menu (a one-time boot menu, the lifecycle controller) as a Restart into choice on the Server page (ADR 0666) | IPMI's boot flags name the firmware's setup, the network, a disk and a CD; a maker's menu is an OEM parameter of each maker's own | A need, with the maker's documented parameter |
| A network card's firmware version on the Server page's Firmware card (ADR 0666) | No network driver reads its card's firmware version yet, so the card has no row for it | Phase 19 step 12 (the X710 driver) |
| A power supply's rating, model and firmware on the Server page (ADR 0666) | IPMI's sensors give a supply's state and the watts it gives, not what it is rated for; the supplies' own FRU devices or Redfish hold the rest | FRU devices other than 0 (above), or Redfish |
| The BMC's network port: whether it is a port of its own or shares one of the machine's, and its link speed (ADR 0666) | IPMI's LAN parameters do not say; each maker has an OEM command for it | A need, with the maker's command, or Redfish |
| Removing a BMC account, and changing an account's name (ADR 0666) | `bmc users` adds, turns on and off, and changes the password and rights of an account; IPMI frees a number by setting an empty name, which some BMCs refuse, so an account is turned off instead | A need, with the BMCs that take an empty name known |

### Speculation flaws before 1.0.0-beta.1

| Item | Why it waits | Waits on |
| --- | --- | --- |
| A program's own speculation controls, `prctl(PR_SET_SPECULATION_CTRL)` and seccomp's, for Speculative Store Bypass and IBPB between programs (ADR 0790) | Speculative Store Bypass is closed only for every program at once (`spec_store_bypass_disable=on`), and IBPB between programs only with `spectre_v2_user=on` | Phase 18's `prctl` |

### Releases after 1.0

These come from finished work; the releases themselves are in the
[roadmap](roadmap.md#post-10-roadmap).

| Item | Why it waits | Waits on |
| --- | --- | --- |
| The graphical sign-in, its startup-trouble menu and its elevate prompt; the version on the graphical sign-in (ADRs 0251, 0253, 0254, 0261) | Need the window manager, and come with its lock screen | Release 1.3 |
| The Precision Touchpad's reports (fingers, scrolling, gestures), touchpad sleep and wake (ADR 0235) | The desktop reads them | Release 1.3 |
| The lid lock, brightness keys and sleep; the sleep button; wake events (ADRs 0142, 0201) | Power management with the desktop | Release 1.3 |
| Mouse selection in the consoles, and fonts beyond Spleen's (ADR 0100) | Console polish | Release 1.1 or a need |
| Console layouts whose letters are not Latin, with a second group (ADR 0149) | Needs group switching in the consoles | Release 1.31 (languages) or a need |
| A sound server that mixes, as the one player (ADR 0320) | Full audio | Release 1.13 |
| Version 2 of the bundle manifest: `entries`, `actions` and `display` (ADR 0221) | Desktop integration | Releases 1.3 and 1.4 |
| The Trash for deleted bundle data; installing by dropping a file into `~/applications` (ADR 0223) | The file manager | Release 1.7 |
| Optional permissions asked through the desktop's portals (ADR 0224) | Portals | Release 1.7 |
| Secrets sealed by the TPM (ADR 0217) | TPM support | Release 1.2 |
| Password reset with the recovery key once disks are encrypted (ADR 0253) | Disk encryption | Release 1.2 |
| Bundle signing keys with passwords (ADR 0222) | Key store | Release 1.2 |
| zellij | Needs Wasmtime | Release 1.19 |
| Ogg Opus and Vorbis for music CDs (ADR 0447) | Needs the media service's libopus port | The media service |
| Crash dumps of all the kernel's memory, which a post-mortem tool reads with the kernel's symbols (ADR 0483) | The text dump holds the state a person reads without a tool; a dump of memory is as large as the RAM and needs somewhere to be written from the panic path | Release 1.27 |

## Waiting on a port, an upstream or a description

| Item | Why it waits | Waits on |
| --- | --- | --- |
| The rest of the Rust batch: fd, hyperfine (Linux perf events gated off), dust, delta, eza, zoxide, tealdeer, starship (Radix sources for `sysinfo` and the battery crate) | Paused after ripgrep and bat | Approval to continue |
| The C and C++ batches: make, bash, zsh, fish, Vim, Perl, GnuPG, htop, btop with a Radix collector, ncdu 1.x, mosh, an IRC or Matrix client | Follow the Rust batch | Approval to continue |
| delta in the catalog | Needs libgit2; its xdiff is LGPL, to be checked | License review |
| yazi in the catalog | Needs tokio support | Port work |
| socket2's Radix patch to offer TCP keep-alive's interval and count, then admind's own setsockopt for TCP_KEEPINTVL (`probe_every` in admind/serve.rs) removed | The patch predates the kernel's TCP_KEEPINTVL and TCP_KEEPCNT (#360) and leaves them out for Radix; changing it rebuilds the toolchain's crates | The next change to ports/rust-crates |
| nmap in the catalog | NPSL license | Legal review |
| Advisories for ecosystems other than crates.io (ADR 0389) | Each ecosystem's advisories need a source of their own; npm's export no longer waits on the `.dkv` format (ADR 0590) | A need |
| mlibc functions with no code, which end the program (posix design note) | Each is written when a port needs it, upstream where general | A port |
| `crypt(3)`, for nginx's `auth_basic` with `$5$` and `$6$` hashes (ADR 0491) | The C library has none; nginx's own schemes, `$apr1$` among them, work | A port that needs it, or upstream |
| jemalloc for Valkey, with its active defragmentation: Valkey uses the C library's allocator (ADR 0492) | jemalloc has no port for Radix | A jemalloc port |
| Valkey's own test suite (`runtest --host`) run against the machine from the lab PC; the lab test `services/valkey` stores and reads back keys with a client of its own meanwhile (ADR 0492) | Needs Tcl and Valkey's tests at the bundle's version on the lab PC; many of them need the `DEBUG` command, which Valkey keeps off unless its settings turn it on | A lab step that fetches them |
| Python's modules that need a library Dukovo has no port of: `dbm.gnu` and `dbm.ndbm` (GDBM, Berkeley DB), `uuid`'s C part (libuuid), `tkinter` and IDLE (Tk) (ADR 0495; `ctypes` and `readline` are built, ADR 0911) | Each module is built into `python3` when its library is | A port of each library |
| Python packages with code in C or Rust, installed by `pip` (ADRs 0495 and 0911) | Python loads them (ADR 0911), but PyPI has no wheels for Dukovo's platform (ADR 0913), and Dukovo has no compiler to build one from its source | Wheels built by the ports, and the catalog's index of them |
| Dukovo's platform tag, `dukovo_1_0_x86_64`, in `packaging` upstream (ADR 0913) | pip vendors `packaging`, which knows no Dukovo, so each Python line patches pip | Upstream |
| The kernel's gaps CPython's suite finds (ADR 0495, `lab/tests/services/python-skips.txt`): `mmap(2)` of tmpfs files; multiprocessing's three suites, which needed Unix-domain sockets passed with `SCM_RIGHTS` (ADR 0525 gives them) and wait for a run of them that passes; RFC 3542 IPv6 ancillary data, and urgent data sent with `MSG_OOB` (ftplib's `abort()`), which smoltcp does not carry (ADR 0496); `scandir` results | Found by the suite, not by a program that needs them yet | Kernel work, each removing its lines from the skip list |
| PHP's extensions that need a library Dukovo has no port of: `gd` (libgd, with libpng, libjpeg-turbo, libwebp and FreeType), `intl` (ICU, which PostgreSQL's ICU collations need too, ADR 0521), `zip` (libzip), `sodium` (libsodium), `gmp` (GMP), `iconv` (the C library has no `iconv(3)`) and mbstring's regular expressions, `mb_ereg` (Oniguruma) (ADR 0499) | Each is built into `php` when its library is | A port of each library, and `iconv(3)` in the C library |
| PHP's `sqlite3` and `pdo_sqlite` (ADR 0499) | They needed SQLite, which is now ported (ADR 0511); PHP's build does not turn them on yet | Ready to do: PHP's build |
| PHP's JIT, for PCRE and for opcache (ADR 0499) | Both want memory that is writable and executable at once, which only a program given memory.jit has (ADR 0624), and no service is given it; nginx's PCRE2 is built without JIT as well (ADR 0491) | memory.jit for a service, or a JIT that does without |
| PHP's `dl()`, and extensions from PECL (ADR 0499) | `php` is a static program that loads no library at run time | Loading libraries, or building PHP with `-dynamic` (ADR 0071) for a catalog that needs extensions of its own |
| PHP's `dns_get_record`, `dns_check_record` (`checkdnsrr`) and `dns_get_mx` (`getmxrr`) (ADR 0499) | They need `res_search(3)`, which the C library lacks | `res_search(3)` in the C library, or a resolver of PHP's own |
| The system's gaps PHP's suite finds (ADR 0499, `lab/tests/services/php-skips.txt`): the C library's `gethostbyname_r(3)` finds nothing (PHP is built to use `gethostbyname(3)`, which does), nor do its `getprotobyname(3)` and `getprotobynumber(3)`; its `getservbyport(3)` ignores the protocol, `wait3(2)` is not implemented and `sysconf(3)` lacks some names; the socket options `TCP_CONGESTION`, `SO_ZEROCOPY`, `IPV6_PKTINFO` and `IPV6_RECVPKTINFO`; `getaddrinfo(3)` of an empty name, which glibc refuses; the machine's own datagrams to an interface-local IPv6 multicast group one of its sockets joined; the ioctl that gives an interface's address by its number; a SIGCHLD's sender's user number; `fsync(2)` of a descriptor that is not a file; `utimes(2)` of a time before 1970; `getcwd(3)` in a removed folder; `iconv(3)`, without which libxml2 reads and writes only the encodings it knows itself, not Windows-1251 or SHIFT_JIS; a `locale(1)` command | Found by the suite, not by a program that needs them yet | Kernel and C library work, each removing its lines from the skip list |
| PHP-FPM's slow log, `request_slowlog_timeout` (ADR 0520) | It reads a worker's stack with `ptrace` or `/proc/PID/mem`, which Radix does not offer | `ptrace` or `/proc/PID/mem` |
| Installing a service bundle's commands for one person, without its services: PHP's `php` and PostgreSQL's `psql` (ADR 0385, ADR 0520, ADR 0522) | A bundle with services installs only for everyone, so a person who is not an administrator cannot have PHP's command line or `psql` for themselves | A decision by the maintainers on how a bundle offers its commands alone |
| PHP-FPM pools that run as different accounts (ADR 0520) | PHP-FPM must start as root to give a pool another account, and a bundle's service never runs as root (ADR 0385); every pool runs as `php` | A decision to let a service start as root and drop to accounts of its own |
| PostgreSQL's PL/Perl, PL/Python and PL/Tcl (ADR 0521) | There is no Perl port, Python's interpreter is linked into `python3` and no bundle ships a `libpython` beside its embedder (ADR 0911), and Tcl is ported but PostgreSQL is built `--without-tcl` | A Perl port, a PostgreSQL bundle that ships `libpython`, and PostgreSQL's build for PL/Tcl |
| PostgreSQL's JIT compilation of queries, which uses LLVM (ADR 0521) | There is no port of LLVM's libraries | An LLVM port |
| PostgreSQL's contrib modules `uuid-ossp` (libuuid), `xml2` (libxslt) and `sepgsql` (SELinux) (ADR 0521) | Each is built into the bundle when its library is; Dukovo has no SELinux | Ports of libuuid and libxslt |
| PostgreSQL's `io_method = io_uring` (ADR 0521) | Radix has rings of its own, not Linux's `io_uring`; PostgreSQL reads asynchronously through its worker processes meanwhile | A decision to offer Linux's `io_uring`, or a PostgreSQL that uses Radix's rings |
| PostgreSQL's TAP tests, `src/test/*/t` and the contrib modules' (ADR 0521): recovery, replication, authentication, `pg_upgrade`, `pg_basebackup` and the programs' own | They are Perl scripts, and there is no Perl port | A Perl port |
| PostgreSQL's messages in languages other than English, `--enable-nls` (ADR 0521) | The ports are built without native language support | A need |
| What PostgreSQL's build works around (ADR 0521, `ports/postgresql/build.sh`): the processes' titles in `ps`, such as `postgres: checkpointer`, which Radix has no way to set; `sync_file_range(2)`, without which the `*_flush_after` settings are 0; and `backtrace(3)`, which looks for a `libgcc_s` that a bundle does not have, so backtraces are off | Found by the build, not by a program that needs them yet | Kernel and C library work, each removing its workaround |
| Ollama on a GPU: ggml's CUDA, ROCm and Vulkan backends, and Ollama's MLX engine (ADR 0902) | The bundle builds the CPU backends only: Radix has no compute drivers for GPUs | GPU compute drivers |
| A folder for a service's cache, the manifest's `data.cache`, which backups and the copy an update keeps for going back leave out (ADR 0902) | The manifest takes `cache`, but nothing makes the folder, so Ollama keeps its models, which `ollama pull` downloads again, in its data folder, which both copy | A decision on where a service's cache lives |
| A service's memory limit as programs see it, as Linux's cgroup `memory.max` (ADR 0902) | Ollama fits models to the machine's free memory, from `/processes/meminfo`; a limit in the service's file is not there for it to read | A place in `/processes` for a program's own limits |
| Hollama's chats kept on the server, with accounts, documents and web search, as Open WebUI has them (ADR 0905) | Hollama keeps chats in each browser; Open WebUI is a Python server whose packages with compiled code have no wheels for Dukovo yet | Wheels of its packages, then an Open WebUI port |
| A web page of a bundle behind the web console's sign-in, with Dukovo's accounts, instead of a password of its own (ADR 0906) | hollama-server asks for one password for everyone; admind serves only the console | A way for admind to put a bundle's page behind its sign-in |
| A bundle's service naming the certificate it serves, as `certificates` in its manifest (ADR 0906) | The administrator adds `certificates = ["this-machine"]` with `service edit`, for Hollama as for nginx and Caddy | A manifest field, and a decision on which certificate a bundle may ask for |
| ggml's NUMA placement on machines of two sockets, `llama-server --numa` (ADR 0902) | ggml reads the nodes from Linux's `/sys/devices/system/node`; Ollama does not ask for it on Linux either | Nodes in sysfs, and a measurement on a two-socket machine |
| A cap on the memory a user's pipes hold (Linux's `pipe-user-pages-soft`) (ADR 0497) | Pipe buffers are kernel memory, not yet charged to a resource domain | Charging kernel memory to resource domains |
| The RTS5260 card reader; UHS-I, MultiMediaCards and Memory Sticks on Realtek readers (ADR 0448) | Only GPL drivers describe them | Realtek's documentation or a BSD driver |
| The RTL8127ATF, the RTL8127 with an SFP+ cage (ADR 0581) | rge(4) refuses it: OpenBSD's driver sets up no SerDes for the cage, and Linux's setup is under the GPL | A BSD-licensed description of its SerDes setup |
| AML fixes reach Dukovo when uACPI is vendored again (ADR 0200) | `aml=off` works around a firmware table uACPI cannot run until then | Upstream |
| eSpeak NG is pinned to a commit of master after 1.52.0 (`ports/espeak-ng`, version `1.53.0~git20261108`); the pin moves to the 1.53.0 release | No release holds the fixes of nine memory-safety flaws that OSS-Fuzz's records name, and `ob ports outdated` does not watch a port pinned to a commit alone, so the move is done when the release is tagged | The 1.53.0 release |

## Waiting on a need

The decision records leave these until a benchmark, a program or a
machine asks for them.

### Kernel and memory

| Item | Source |
| --- | --- |
| `dlclose(3)` unloading an object: it keeps every object loaded, as before | ADR 0910 |
| `dlopen(3)` of a malformed file failing in every case: the dynamic linker still stops the program at entry sizes, version tables and relocations of shapes no linker writes | ADR 0910 |
| `$ORIGIN` of the main program as the file it names, not `AT_EXECFN` as given, so that a program started through a symbolic link finds the libraries beside its file: needs the kernel to give a program its own file | ADR 0910 |
| Spark's pet of the hardware watchdog came more than 10 s late while nginx served the lab PC's load on the OptiPlex 7040: what holds Spark's loop up (nginx's access log copied into the system's log is the first suspect) | Lab, services/nginx on the OptiPlex, 2026-11-13 |
| Transparent huge pages for anonymous memory | ADR 0121 |
| Idle states for Intel processors whose firmware gives no `_CST`, or a poor one, from the kernel's own table of each model's states | ADR 0795 |
| Turning an idle state off while the system runs, through `cpuidle/state*/disable`, and a latency limit that programs ask for, as Linux's PM QoS | ADR 0795 |
| The firmware's P-states where `_PCT` names I/O ports rather than the processor's registers, `_PSD`'s software coordination of a domain's CPUs, a `_PPC` that changes while the system runs (its Notify 0x80), AMD's Core Performance Boost under `cpu.boost`, and CPPC through `_CPC`'s shared memory | ADR 0796 |
| Batched and lazy TLB shootdowns | ADR 0020 |
| `getrusage`'s `ru_maxrss`, a process's peak resident memory in KiB, as on Linux and the BSDs: the C library leaves it 0, as the kernel keeps no peak, so Go's `runtime/pprof` heap profiles say `MaxRSS = 0` | Go's test suite, ADR 0358 |
| `/devices/shm`'s directory keeps its names in one array in the order they were made, with an index sorted by name, as tmpfs did before ADR 0367 kept its entries in pieces: it holds at most 32,768 shared memory objects, and removing one moves every one after it | ADR 0367 |
| Frames grouped by how long they live, and compaction that moves pages to join free blocks, so that large blocks stay likely as memory breaks up: for the heap's slabs, blocks of up to 32 KiB, and for devices' memory; the heap's large requests already fall back to areas | ADR 0524 |
| A lazy IOMMU mode | ADR 0164 |
| Memory hot-plug | memory design note |
| Swap files; zram or zswap; read-ahead on swap-in; reading the dirty bit so clean pages are not written | ADR 0152, memory design note |
| Lower page tables charged to the process's resource domain | processes design note |
| Kernel objects (threads, page tables) retyped from a process's own memory | capabilities design note |
| radix-rt's heap giving memory back | processes design note |
| The boot archive mapped from its module's pages rather than copied | ADR 0049 |
| Cold pages of programs' files that every process shares (kept pages) dropped under memory pressure and read again from the file when touched; they are shared, so never swapped out, and stay while a process maps them | ADR 0563 |
| A kept page of a program's file whose memory went bad taken from every space that maps it, to be read again from the file at the next fault, rather than each process that reads it getting SIGBUS | ADR 0563, ADR 0168 |
| Reseeding the random number generator from fresh entropy | random design note |
| A tree in place of scanned run-queue vectors | scheduler design note |
| The tree lock under heavy capability passing on many CPUs | ipc design note |
| Queued messages charged to a resource domain | ipc design note |
| A process's handles freed before its parent is told it ended | ADR 0309 |
| System V message queues (`msgget`, `msgsnd`, `msgrcv`), which PHP's `sysvmsg` extension needs; libc-test's `ipc_msg`; the Linux table has none either, so a container's programs get ENOSYS (ADR 0634) | ADR 0490, ADR 0499 |
| Folders and symbolic links in `/dev/shm`, the machine's and a container's: making one there fails | ADR 0490 |
| A memory filesystem, and so System V keys, for each account or view, as Linux's IPC namespaces: every service shares `/devices/shm`, as Linux's services share one namespace unless told otherwise | ADRs 0490, 0522 |
| `ipcs` and `ipcrm`; `IPC_INFO`, `SHM_INFO`, `SEM_INFO` and the `*_STAT` commands that take an index | ADR 0490 |
| `shmat`'s `SHM_EXEC` with write access, which Radix never maps together | ADR 0490 |
| An event queue's watches ending when one descriptor of their description is closed, as on the BSDs: Radix ends a watch with the description, as Linux's `epoll` does | ADR 0353 |
| An event queue watching another event queue: adding one to a queue fails with EINVAL | ADR 0353 |
| The crash dump written to a disk from the panic path through polled drivers, so that a power cycle or a firmware that clears the RAM keeps it | ADR 0483 |
| A CPU quota for a resource domain (`cpu_max`, as cgroups' `cpu.max`), beside its weight, which only shares the CPUs while they are busy | ADR 0476 |
| More than 4,032 descriptors in one process, whatever `open_files` says: the capability space's room for them | ADR 0476 |
| A `cpu.idle` kernel setting: how deep the CPUs' idle states may go | ADR 0476 |
| A `driver` file for each PCI function in `/kernel/bus/pci/devices`, so that `hardware devices` and the web console's Devices card name the driver of every device: the kernel shows the driver of a network card (`/kernel/class/net/*/card`) and of a USB interface, and for the rest the console says "Not told"; it is a kernel change of its own, since a change under `kernel/` runs the boot tests' broad sample, which a console change should not carry | hardware(8) |

### Files and storage

| Item | Source |
| --- | --- |
| Names relative to a working folder whose path is longer than `PATH_MAX` (4,096 bytes): the C library joins a relative path to the working folder it keeps, as the kernel keeps none, so `mkdir` or `open` of a short name in such a folder fails with `ENAMETOOLONG`, where Linux resolves it from the folder (Go's `TestGetwdDeep`, `userspace/go/skips.txt`) | ADR 0350 |
| A name cache for path lookups | storage design note |
| Shared writable mappings of files other than `/dev/shm`'s, and `msync`, which SQLite's WAL between connections and its memory-mapped I/O need (ADR 0511) | posix design note, ADRs 0110, 0490, 0511, `lab/tests/services/sqlite-skips.txt` |
| Read-ahead in the background; write clustering; `O_DIRECT` for files | storage design note, ADR 0133 |
| FAT read-ahead | storage design note |
| Disk I/O rates for each disk: a domain's rates count across all disks together | ADR 0476 |
| A disk I/O weight for the page cache's writeback: its requests are the kernel's, so no domain's weight decides their share of a disk, and no rate holds them | ADR 0476 |
| A disk queue depth for weights that follows the disk: while domains have weights, every disk lets 8 requests go at once, which costs an NVMe disk's small random reads some speed | ADR 0476 |
| Btrfs: trim as blocks are freed (`discard`), small files inline, compression of small files, a per-CPU compression workspace, removing empty block groups, deleting a subvolume in the background, scrubbing in a thread of its own, a log of fsyncs a path at a time, tree blocks read whole | storage design note, ADRs 0130, 0158 |
| Btrfs RAID5 and RAID6 | Never planned (storage design note) |
| Removing a subvolume with a file of it open, or the default subvolume | ADR 0138 |
| Btrfs send streams of version 2 (compressed data sent as it is, `fallocate`, file flags), sent and received | ADR 0462 |
| `subvolume send -c` (clone sources), and the sender finding data a file shares with another to send as a clone | ADR 0462 |
| `subvolume receive` finding a stream's parent anywhere on the filesystem, through its UUID tree, rather than in the folder received into | ADR 0462 |
| `subvolume receive` refusing a stream's path that passes through a symbolic link, as Linux's `RESOLVE_NO_SYMLINKS` would; the subvolume's capability keeps such a path inside it meanwhile | ADR 0462 |
| `user.` extended attributes on device nodes, pipes and sockets left out of a send, or refused as Linux refuses them, so that Linux receives every stream Dukovo sends | ADR 0462 |
| `subvolume send --no-data` and `subvolume receive --max-errors` | ADR 0462 |
| ext4: several syncs in one transaction, and bench rows | ADR 0141 |
| `posix_fallocate(3)`, and Linux programs' `fallocate`, only set a file's length and take no room, so a later write into the range can still fail with ENOSPC, on a disk or a tmpfs, where Linux's `fallocate(2)` takes the blocks or pages first; and as they look at the length and then set it, a write that makes the file longer in between is cut back to the range's end | C library (`Sysdeps<Fallocate>`), storage design note |
| FUSE and share mounts: a page cache with writeback | ADR 0226 |
| A page or partition written raw through two different nodes at once | storage design note |
| MegaRAID's fast path: reads and writes of a volume sent straight to its disks by the controller's RAID map, as Linux's driver does, and a reply queue for each CPU | ADR 0664: every request goes through the firmware, one reply queue; waits on a benchmark on the reference server that shows the firmware's path is the limit |
| MegaRAID tri-mode cards' NVMe disks, and the older MFI parts' own read and write frames for volumes | ADR 0664: a tri-mode card with NVMe disks, or an MFI card that refuses SCSI I/O frames for volumes |
| A QEMU MegaRAID pass-through disk at a LUN other than 0 | ADR 0664: QEMU numbers a pass-through disk by its SCSI ID and LUN, and the driver asks LUN 0, which every real controller uses |
| Ending the controller's wait for its next event at shutdown, before its firmware is shut down | ADR 0664: real firmware ends the wait as it shuts down; QEMU's model holds it, which does no harm |
| A claim on a block device that keeps others from mounting it, as Linux's `O_EXCL` open of one does: `mkfs` and `floppy format` refuse a device that is mounted, but nothing keeps volumed(8) from mounting one while they write it, as it may a floppy disk in the moment between the kernel's look at it and the last write of its new filesystem | floppy(1), volumed(8), ADR 0435 |
| Linux programs in a user map: at most 32 other groups, where Linux takes 65,536; a file whose owner record shows a device does not open, as on a `nodev` mount; a node made through a mapped capability gets no access list from its directory's default one; System V IPC objects, snapshots and the auxiliary vector's `AT_UID` and `AT_GID` use the person's ids, not the ids inside the map | ADR 0632 |

### Networking and sharing

| Item | Source |
| --- | --- |
| A `net.tcp_buffer_kib` kernel setting: the size of TCP sockets' buffers | ADR 0476 |
| A TCP connection that outlives a moment in which its interface lacks its address, as on Linux: smoltcp ends it at the stack's next poll, without a reset, though the doc of the kernel's `Stack::configure` says it stays. netd keeps the addresses that stay through a reload, and those a card set to DHCP had until its lease comes, so a change of the settings no longer does this to them | Lab test `web-console/networking` (Phase 16) |
| An interface MTU below 1500 from DHCP's option 26 | ADR 0197 |
| A ping socket bound to an address its echo requests do not go from: Radix sends them from the outgoing interface's own address, where Linux sends from the bound one or refuses with EINVAL when no route goes from it, so the routers' errors about them do not reach the socket (mtr's was, bound to 127.0.0.1, until its patch 0002) | ADR 0345 |
| RSA keys made by certd: `this-machine` has an ECDSA P-256 key, since ring makes no RSA keys and every browser takes ECDSA; a certificate with an RSA key added by `cert add` works | ADR 0512 |
| ENA's low-latency queues; gVNIC's DQO queue format; fiber and SerDes gigabit cards | ADR 0197 |
| Legacy INTx interrupts through `_PRT`, for cards and SD controllers without MSI | ADRs 0197, 0198, 0437 |
| MSI-X with several queues in driver programs | ADR 0198 |
| Intel PCH Ethernet: Energy Efficient Ethernet, wake on LAN, jumbo frames, 82577 and 82578 | ADRs 0361, 0580 |
| K1 kept off on the two Meteor Lake laptops Linux lists for it (Dell Pro 16 Plus PB16250, ThinkPad P14s Gen 5): the list goes by the machine's DMI names, which the driver does not see | ADR 0580 |
| Promiscuous mode for packet capture | ADR 0346 |
| Firewall rules for outbound traffic and rate limits | ADR 0334 |
| `netcheck` saying that a firewall rule stops this machine's own DNS, HTTPS or time (NET-151): the firewall filters only what other machines start, so no rule can until it has outbound rules | ADR 0334, ADR 0489 |
| Routing beyond a tunnel's subnet before the routing table | ADR 0339 |
| Private access to the networks the machine is on: a device added with `wireguard add` reaches the server's address on the tunnel alone, as the kernel does not forward between network cards; forwarding, with firewall rules for it, would let a device reach the other machines there | ADR 0562 |
| timed: choosing among servers, training the clock's frequency, `CLOCK_REALTIME` timers after a step, authenticated fallback, leap seconds | ADRs 0194, 0487 |
| `AF_UNIX` sequenced packet sockets' limits: a record of at most 64 KiB, the pipe's size, where Linux takes up to its send buffer's 212,960 bytes; at most 512 records waiting each way; and a receive into memory it cannot write keeps the record, which Linux loses | ADR 0633 |
| `AF_UNIX` abstract names (a leading NUL byte) and autobind (`bind` with only the family), which Linux has and Radix refuses | ADRs 0091, 0525 |
| `SCM_CREDENTIALS` naming another process, which Linux lets a process with `CAP_SYS_ADMIN` or `CAP_SETUID` send: Radix gives `EPERM` | ADR 0525 |
| A stream socket's `SCM_CREDENTIALS` are those of the connection's peer, as `SO_PEERCRED` gives them, where Linux gives those of the process that wrote each piece; only a stream passed to another process between writes tells | ADR 0525 |
| A Unix socket sent with `SCM_RIGHTS` while a queue it reads holds a socket not yet received, or into a queue it reads (a connection's other end sent over that connection): `ETOOMANYREFS`, where Linux allows both and collects the sockets that end up holding each other open | ADR 0525 |
| `ECONNRESET` for the datagram socket that is connected to another when that one reconnects or disconnects and throws its queue away (Linux's `unix_dgram_disconnected`) | ADR 0525 |
| A per-person setting for low ports | ADR 0257 |
| SMB: pipelined reads and writes, a page cache, leases and oplocks, change notices, locks other sessions see, `LsarQueryInformationPolicy` | ADRs 0227 to 0229 |
| NFS: locks the server sees, delegations, a page cache, several calls at once, an account-mapping table, `SP4_MACH_CRED`, contexts kept across a restart | ADRs 0344, 0399 |
| Kerberos: FAST, PKINIT, cross-realm tickets, renewing in place, finding KDCs by DNS; GSS-API for SSH and SMB | ADRs 0397, 0398 |
| SSH: `PermitOpen`, `PermitListen`, X11 and agent forwarding, Unix sockets, listen addresses by name, keyboard-interactive | ADRs 0348, 0349 |
| nginx's HTTP/3 (QUIC) | ADR 0491 |
| SYN cookies, and connections queued for `accept` without their 128 KiB of buffers, as Linux's request sockets are, for backlogs past 128 on an interface | ADR 0494 |
| logforward: RFC 3164 (BSD) messages, for receivers that do not read RFC 5424 | ADR 0482 |
| logforward: RELP, which has the receiver acknowledge each message, in place of the 10-second wait before a position counts as delivered | ADR 0482 |
| logforward: structured data beyond MSGID, such as the boot and the user a record has | ADR 0482 |
| Receiving logs from other machines: a syslog server on Dukovo | ADR 0482 |
| A DHCPv6 server and router advertisements: IPv6 computers keep the addresses their network's router has them make | ADR 0486 |
| DHCP relay agents: a request with `giaddr` set is ignored, and netd's log says so once | ADR 0486 |
| An ICMP probe of an address before netd's DHCP server offers it: a client's DECLINE covers a conflict (RFC 2131, section 3.1.5) | ADR 0486 |
| `netcheck` saying that another machine on the network has a card's address (NET-112): netd neither probes an address before it uses it nor reports a conflict (RFC 5227), so the address layer has nothing to read | ADR 0489 |
| Detecting another DHCP server on a card's network | ADR 0486 |
| NTS keys shared between several time servers (RFC 8915, section 6): the cookies of timed's server work at that server alone | ADR 0487 |

### Devices and firmware

| Item | Source |
| --- | --- |
| IOMMU: devices behind a PCIe-to-PCI bridge, the display controller's DMA, 5- and 6-level AMD tables, HPET MSIs, posted interrupts, 128-bit AMD-Vi entries | ADRs 0164 to 0166 |
| Watchdogs of Intel Atom SoCs and AMD SB700 and SB800 | ADR 0167 |
| Machine checks: bad pages dropped from the file cache, a kernel copy from user memory ending its call, Zen's data-fabric address translation and deferred-error interrupt, retiring a page after many corrected errors, resetting the counts | ADRs 0168, 0169, 0204 |
| ACPI: the ECDT, controllers in GPE block devices, burst mode, battery alarms and charge limits | ADR 0201 |
| CPU frequency: writable preference and range, HWP interrupts, energy-performance bias, preferred cores in the scheduler, CPPC through shared memory | ADR 0202 |
| Thermal: active trip points and fans, `_PSL`, throttling states, hibernating at the hot trip point, writable modes | ADR 0203 |
| Tdie on early Ryzen and Threadripper models | ADR 0205 |
| SMBus: block transfers, host notify, alerts, the FCH's other ports, older AMD chipsets and PIIX4, `i2c-dev` | ADR 0206 |
| Framework's Intel laptops' MEC embedded controllers; EC events, charge limits, keyboard backlight, EC firmware updates; a settings page for fans and the ARGB header; finer rights | ADRs 0207, 0208 |
| SPD: SPD5118 behind a write-disable bit, I2C block reads, module temperature sensors, LPDDR layouts | ADR 0232 |
| GPIO: other Intel PCHs, debounce and pulls, outputs, a GPIO device for programs | ADR 0233 |
| I2C: other Intel PCHs, fast mode plus and high speed, the controller's interrupt, the AMD PSP's semaphore, I2C as SMBus, `/dev/i2c-N` | ADR 0234 |
| HID over I2C devices whose interrupt is not a GPIO pin's, and output reports | ADR 0235 |
| DMI: `modalias` and `/sys/firmware/dmi/entries` | ADR 0231 |
| USB-C: swapping roles, alternate modes, UCSI over I2C | ADR 0248 |
| ASIX adapters' interrupt endpoint | ADR 0362 |
| HD Audio: microphones, line in, HDMI and DisplayPort audio, more than two channels, S/PDIF, interrupts | ADR 0322 |
| USB audio: microphones, implicit feedback, more than two channels, UAC3, vendor requests | ADR 0323 |
| Braille displays that are HID or USB-bulk devices | ADR 0326 |
| Hyper-V: disks added while running, the mouse, the video device, dynamic memory, key-value exchange | ADR 0423 |
| virtio-scsi: the event queue for hot-plugged disks, and task management | ADR 0327 |
| Floppy drives 2 and 3, 5.25-inch drives, and 2.88 MB disks | ADRs 0435, 0436 |
| CompactFlash in PCMCIA and CardBus adapters | ADR 0446 |
| MS-JIS CD-Text | ADR 0447 |
| Writing CD-Text when burning a CD | ADR 0449 |
| Serial ports: typing by INTx on PCI ports without MSI, and by MSI-X on functions that have only that (they are polled); COM3's interrupt, which is COM1's (it is polled); memory-mapped 16550s, such as AMD's `AMDI0020` and Intel's LPSS UARTs (not used); the AX99100's 256-byte FIFO and rates above 115200 | ADRs 0360, 0480 |
| FLAC with linear prediction, a few per cent smaller | ADR 0447 |

### Accounts, bundles and the console

| Item | Source |
| --- | --- |
| An elevated command in the person's view; clearing a person's `/tmp` after their last session | ADR 0255 |
| An app's entries in a person's keyring moved with it when bundled moves an unlined bundle to a line: they stay under the old ID, which bundled cannot rename without the person's unlocked keyring | ADR 0917 |
| Sign-in records kept for a time; notices of a failed sign-in streak | ADRs 0253, 0254 |
| The administrator set split into named areas for delegation | ADR 0219 |
| A user's own services and their lines in their log; a group that reads the whole log | ADR 0252 |
| `sh -c 'program'` runs the program in a child and waits, where bash and dash run it in the shell's place: a caller that ends the program by the number it was given (PHP's `proc_terminate`, which run-tests uses for a test that takes too long) ends the shell and the program goes on, and a program that a signal ends gets "Terminated" printed on the stderr it shares with the shell | Lab, `services/php`, 2026-11-21 |
| Valkey's, PHP-FPM's and PostgreSQL's Unix sockets reached by other bundles' services, as they are on Linux: a bundle offers only a socket that Spark makes and holds for its service (ADR 0477), and these servers make their own sockets in their data or live folders, which are their accounts' alone, so they talk over TCP on the machine itself: nginx and PHP-FPM on 127.0.0.1:9000, where any program on the machine may connect, and PHP's `pgsql` reaches PostgreSQL over 127.0.0.1 with a role's password | ADRs 0477, 0492, 0520, 0522 |
| Rich and NFSv4 access lists; Btrfs properties | ADR 0256 |
| Bundles: grants before install (`--grant`), resource limits for the sandbox, programs for other architectures, read-only subvolumes and reflink sharing for sealed bundles, asking people about their data when a bundle is removed for everyone | ADRs 0223 to 0225 |
| The copy of a service's data folder that an update of its bundle makes while the service is stopped is a whole copy, where a reflink would share the data, so an update of a bundle with a large database, PostgreSQL's, keeps the service down for as long as the copy takes | ADRs 0386, 0522 |
| Moving a PostgreSQL cluster to the next major version with `pg_upgrade` when the bundle has two lines (ADR 0387): the catalog has one major version | ADR 0387, ADR 0522 |
| Views: detaching an entry; devices attached one by one | ADR 0215 |
| Manual pages inside bundles on `MANPATH` | ADR 0370 |
| Removing an everyone's line also removes each person's add-ons | ADR 0388 |
| The proof of a domain for a third-party app's publisher: a file at `https://DOMAIN/.well-known/dukovo-app-ids` that lists the IDs the domain's owner publishes, which a catalog checks before it vouches for the IDs (ADR 0592). Every bundle Dukovo's catalog lists is built from Dukovo's own ports, so the catalog vouches for those IDs itself | ADR 0592; comes with the first third-party app the catalog takes |
| A wavy underline in the consoles | ADR 0258 |
| Pairing unpaired diff runs in git's word marks | ADR 0293 |
| Pseudo-terminal packet mode, `TIOCSTI` and BSD line disciplines | ADR 0066 |
| Cloud first boot: Google Cloud and OpenStack metadata, NoCloud from the command line or SMBIOS, `bootcmd`, `timezone`, `ssh_pwauth`, `chpasswd` lists, bonds, bridges and VLANs | ADR 0328 |
| The guest agent's other commands | ADR 0329 |
| Installer translations | ADR 0310 |
| GRUB's menu refreshed when Windows is added or moved later | ADR 0314 |
| Rebuilding a mirror onto a new disk without manual steps | ADR 0315 |
| The filesystem, label and ID of a partition that is not mounted, in `storage show` as a person: blkid must open the device, which only an administrator may, so the console's Storage page, which reads as the person, shows such a partition with no filesystem; an unlocked administrator's page could read them through `elevate` | storage(8) |
| `ls --app` naming the app that downloaded a file (needs provenance tags) | ADR 0442 |
| Disk and ISO images compared byte for byte between machines (the tree, its release list and each image's identifiers are, ADR 0535): the images `ob image` makes hold a release signed with the machine's own keys; those `./ob release images` makes hold nothing of a machine's own (ADR 0779), and no second machine makes them yet | ADR 0010, ADR 0382, ADR 0535, ADR 0779 |
| A git settings page in Settings (on hold) | Git work, ADR 0287 |
| An app's own settings file and its own update rule: a bundle's manifest names neither, so an app's page shows its data folder, the page of its service and the one rule that every app installed for everyone follows | bundle(1) |
| A version of an app older than the one kept: bundled keeps one version back, so an app's page lists the version it runs, the one on offer and the one kept | bundled(8) |
| A new alert rule tried on last week's history before it is on: no alert rule is the owner's to write, and a script raises an alert with `alerts raise`, so this waits until rules exist | ADR 0485 |
| An alert when an administrator signs in from a new place or device, and Sign-ins as a kind of alert: no program raises an alert for a sign-in, since authd blocks an address that fails too often but keeps no record of where each administrator signs in from; it waits on a record in authd of the places and devices each administrator signs in from, with its own privacy note | ADR 0485, ADR 0566 |
| Ops' catalog prepare does not see a lab round reading out/: the lab tool keeps its run lock in its own store, which Ops does not read, so the prepare window warns instead | ADR 0594 |

### Not scheduled

The roadmap lists these as [not scheduled](roadmap.md#not-scheduled).
Each waits on programs or users asking for it.

#### Language runtimes

Each waits on programs or users asking for more than the Linux builds
give.

| Item | Source |
| --- | --- |
| A native OpenJDK port (Java and the JVM languages), with HotSpot's own operating-system layer for Dukovo and its JIT within W^X, for speed and DukUI integration. Until then the official Linux builds run through the Linux compatibility layer, once Phase 18 lets a program ask for JIT memory | Roadmap, not scheduled |
| A native .NET port (C# and F#), with the runtime's platform layer and native shims for Dukovo and its JIT within W^X, for speed and DukUI integration. Until then the official Linux builds run through the Linux compatibility layer, once Phase 18 lets a program ask for JIT memory | Roadmap, not scheduled |
| CPython built with profile-guided optimization, which needs the build to run the interpreter it makes, on Dukovo | ADR 0911 |
| CPython's JIT (`--enable-experimental-jit`), which needs `memory.jit` for `python3` and every program that embeds it | ADR 0911 |
| Python without the global interpreter lock (free-threaded, `python3.15t`) as a line of its own | ADR 0917 |

#### Device classes

| Item | Source |
| --- | --- |
| Dukovo as a tablet operating system in place of Android: a touch-first shell on DukUI, touchscreen and pen input, and the AArch64 port; an x86-64 tablet such as a Surface Pro first, phones (modem, carrier, telephony) later | Roadmap, not scheduled |

### Benchmarks

| Item | Source |
| --- | --- |
| `posix_git_status` reported, not gated, until parity | ADR 0294 |
| `lx_syscall_null`, `lx_clone_thread`, `lx_fork_exec_wait`, `lx_epoll_wait`, `lx_futex_wake`, `lx_clock_gettime`, `lx_forwarded_null`, `lx_seccomp_null` and `lx_seccomp_filtered` are reported, not gated: `ob bench` now runs the same static `linux-bench --only linux` on Radix, under `linux run`, so each has a Radix number, and a row is held to parity once a run shows it at 1.00 of Linux or better (the numbers come from the first CI run of the gate); the seccomp rows are the ones Phase 18 PR 5's bench gate needs | ADRs 0610, 0623 |
| `ct_start`, `ct_exec`, `ct_tcp_segment`, `ct_tcp_carried`, `ct_podman_run` and `ct_nginx` have a number on each side, Dukovo's from a machine of its own with Podman installed that runs the benchmark program (`container-bench`, under KVM only) and the runner's Linux's from runc or crun, namespaces joined by a veth pair, and Podman with crun, and are reported, not gated (`Gate::Yet`): the ratio each is held to comes from CI's numbers, the four of the first rows at or under Linux's over three runs, and a row over it keeps its measured ratio in its reason here | ADRs 0635, 0638, 0641 |
| `posix_poll_idle` reported, not gated, until parity: `poll` on 1,001 pipes takes 1.52 times Linux's time on CI's runners (9.6 µs against 6.3 µs), from 12.7 before ADR 0354, about 130 instructions a descriptor. Each descriptor reads five cache lines, its slot, its record, the file, the pipe's end and the pipe, where Linux reads two or three; next, the address kept in the slot as well as the record, and a pipe's end named by the address itself | ADR 0354 |
| On an AMD EPYC 9V45 runner, an event queue's wait for one ready pipe among 1,000 idle ones (`posix_events_idle`) takes 1.10 times Linux's time (326 ns against epoll's 297 ns), where Intel 6975P-C runners give 0.90 to 0.92: the gate on the second runner fails when it lands on that machine. Its first AMD run came with ADR 0354, which does not touch the wait; next, a count of its instructions and cache misses there against epoll's | ADR 0353 |
| Optical reads reported, not gated, until parity; USB storage rows | ADR 0434 |
| `git status` takes about 2.5 times Linux's time (5.0 ms against 1.98 ms on 1,000 files, with 15 context switches); no work is planned to close it yet | ADR 0294 |
| Rows still above the 0.90 margin target, though under Linux: Btrfs zstd write, unmapping a page on another CPU, NVMe 1 MiB read (0.92 to 0.94) | Benchmark margin work |
| smoltcp goes through every socket of an interface's stack for each packet and each poll: an idle socket costs about 110 instructions a round trip on the host, having been passed over in the send loop since it has nothing to send (the network benchmarks run beside 11, ADR 0550), where Linux looks a socket up by its address | ADR 0550 |
| On some Intel Xeon 6975P-C runner hosts, with the vCPUs pinned, a forked process's open and close takes about 70 ns more than a thread's: one process 585 against 512 ns, 1.10 times Linux's 530, which fails the scaling gate's one-process row there. The kernel before ADR 0555 does the same in one job, and other hosts of the same CPU give 511 to 515 ns. In the child a chain of SSE adds takes 3 cycles rather than 2 while integer multiplies are unchanged, as when the vector registers' upper halves are held as in use. A 1 ms sleep or a second thread before the child pins itself made it fast; VZEROUPPER at the child's start, reading XINUSE before the fork or before the loop, and a kernel that drops all-zero upper halves from each save did not | ADR 0554 |
| On real hardware (OptiPlex 7040, i5-6500), on 2026-11-20: fork, exec and wait 1.12 times Linux's time, and the UDP round trip on one CPU 1.16 before ADR 0553; the lab's next run there confirms both | Lab, performance/loopback and processes on the OptiPlex; mlibc patches 0092 and 0093 |
| TLS rows of the server benchmarks (nginx over HTTPS, PostgreSQL over TLS): the handshake and record costs are OpenSSL's arithmetic, the same code on both systems, and the Linux kit's servers are built without OpenSSL | ADR 0546 |
| The server benchmarks over the network card: they run client and server on the machine, over the loopback or a Unix socket, so that they need no peer; the card's path is measured by its own rows | ADR 0546 |
| In QEMU on the lab PC (an AMD Zen 5 host, which gives the virtual machine no PCIDs), some server rows take longer than Linux's in the same virtual machine: PostgreSQL's select 2.0 to 2.6 times Linux's time, TPC-B 2.0 to 2.1, and serverbench's wait for one ready pipe among idle ones 1.9, where PHP-FPM is level with Linux and on the OptiPlex 7040 every server row is at or under Linux's time. The profiles put the extra time in switching between programs and in the return from interrupts, each of which costs more in the virtual machine. 1.0.0-alpha.1 holds the server rows to Linux's time on the OptiPlex; 1.0.0-beta.1 holds them in QEMU too | Lab, performance/server-profile, php and postgresql on QEMU; ADR 0770 |
| At the CPUs' default clocks, Dukovo's and Linux's differed on real hardware: Dukovo idled in C1 with the firmware's C1E promotion left on and no deeper state, so idle cores counted as active and the busy core reached the four-core turbo level (3.3 GHz on the OptiPlex 7040) where Linux, whose intel_idle turns the promotion off and uses deeper states, can reach 3.6 GHz. ADR 0795 brings the firmware's deeper states and turns the promotion off where the firmware lists C1E; whether the busy core now reaches 3.6 GHz, and what the default clocks cost, is measured with `cpu_cycle_cold`, `cpu_cycle` and `cpu_cycle_end`. The lab's performance tests hold both systems at the base frequency meanwhile | ADR 0557, ADR 0795; an OptiPlex run with the default clocks |

## Lab findings to confirm

Seen while the lab harness was built, before findings were recorded in the
lab's results. Each is checked on the current system and either filed as a
finding or removed.

| Item | Source |
| --- | --- |
| virtio-net's link going up or down is not logged on the serial console | Lab harness, part 4 |
| PHP's file tests skipped for a slash after a file's name (`lab/tests/services/php-skips.txt`, the Files group) should pass since ADR 0352: drop each that passes on the next run of PHP's suite | ADR 0352 |
| A redirected subshell sent to the background in Nukesh keeps an SSH session open | Lab harness, part 7 |
| No AMT OS agent: a graceful power-off asked through AMT is not seen, so `boot/power-button` fails on the Intel lab machine | Lab, first real-machine runs |
| authd's errors (stderr) reach the console but not log(1); log lines longer than one write are split and the pieces lose their priority and tag | Lab, first real-machine runs |
| `lsof -i` lists no sockets and `ss -p` is not supported | Lab, first real-machine runs |
| timedatectl prints its name twice in errors; sudo's refusal names "Phase 13d"; timed says "Unknown error (6)" for a failed lookup and "()" when no NTS server answered | Lab, first real-machine runs |
| A lab test for COM1 as the serial console (console=ttyS0): serial-console running on it and a sign-in over it; hardware/serial-port covers COM1 only when it is not the console | Lab, first real-machine runs |
| SSH: RSA and P-521 keys and authorized_keys options are not taken; sshd_config takes eight keywords (no `Port`, `ListenAddress`, `MaxAuthTries`); ssh is built without OpenSSL, so ssh-keygen makes ed25519 keys alone | Lab, first real-machine runs |
| "[elevate] password for lab:" is printed into the output of commands run with sudo -S | Lab, first real-machine runs |

## Waiting on a decision

| Item | Why it waits |
| --- | --- |
| `radix_abi`'s generated wrappers that pass the kernel a buffer as an address and a length made `unsafe`, or made to take a slice, so that a crate that forbids `unsafe` cannot give the kernel an address of its own making (ADR 0730) | The kernel touches only the caller's memory through such an address, so a wrong one spoils only that program; sysapi's `kernel::control` is the safe way to pass a buffer meanwhile. Which of the two suits the generator, ridlc, is open |
| The SD 64 KiB and 1 MiB benchmark rows: printed but not gated (ADR 0552) | QEMU's SD emulation takes nearly all of both systems' time, and its speed moves with the runner; a real reader in the lab would show each system's own work |
| Printing: the design's open questions | Drafted for a release after 1.0 |
| Known weak spots to plan for: Wi-Fi, Bluetooth and webcams; large desktop apps; Btrfs maturity | Raised, not yet discussed |
| Nightly system releases after 1.0.0, and the key that signs them (ADR 0781) | There are none before 1.0.0: a nightly release would be signed at every merge with nobody there, and ADR 0457 keeps every key that signs a release off servers and out of CI |
| A build taken out of the targets with `--remove` could be given its number again (ADR 0595) | Removing a signed target is rare, and a number given again is still ordered right: it is above every build the targets list |

## Documentation to bring up to date

| Item | Why |
| --- | --- |
| Support center pages built from the settings schemas (each field with the release it arrived in and its stability) and stability labels on the pages ridlc writes from `abi/*.ridl` (ADR 0419) | `ob docs site` renders the docs in the tree first; these generators follow it |
| A scheduled check of the support center's links to other sites (ADR 0420) | Pull requests check only the links between the site's own pages; outside links need a job of their own |
| The *Known limits* sections of `docs/design/posix.md` and `docs/design/storage.md`, and radix-posix(7) | They still describe Phases 7 to 9: no network sockets, no users, no hot plug, no exFAT, no Btrfs quotas, locales "until Phase 12" |
| The roadmap's Phase 16 status paragraph | It lists the work up to the web console's sign-in (ADR 0514); the console's pages, PostgreSQL, PHP, nginx, Valkey, certificates, the update server on Dukovo, Ansible and problem reports have merged since |
