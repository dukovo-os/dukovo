// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Building the user programs in userspace/, and the boot archive.
//!
//! The test and benchmark programs are linked into one image that the
//! boot loader loads as a module (`usertests`) and the kernel's `user`,
//! `ipc`, `fuzz` and `bench` self-tests start (ADR 0036). Spark and the
//! programs it starts go into the boot archive (`bootfs`), a ustar file
//! the boot loader loads as another module and the kernel starts Spark
//! from (spark(8)), with the C test programs of userspace/posix, the
//! files the ports put there (ADR 0069) and the programs on Rust's
//! standard library of userspace/programs (ADR 0070).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest as _, Sha256};

use crate::config::Profile;
use crate::licenses::{Source, TreeEntry, parse_tree_line};
use crate::ports::{self, Ports};
use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, doctor, patched, shared_dukui};

/// The user programs' target specification, relative to the repository
/// root.
pub const TARGET_SPEC: &str = "userspace/targets/x86_64-radix-user.json";

/// Name Cargo gives the target's output directory.
pub const TARGET_NAME: &str = "x86_64-radix-user";

/// The target of programs on Rust's standard library, relative to the
/// repository root (ADR 0070), and its name, which its output directory
/// has. The compiler takes it by its name, and finds its description in
/// the folder [`STD_TARGET_FOLDER`], which `RUST_TARGET_PATH` names
/// (ADR 1241).
pub const STD_TARGET_SPEC: &str = "userspace/targets/x86_64-unknown-radix.json";
pub const STD_TARGET_NAME: &str = "x86_64-unknown-radix";
pub const STD_TARGET_FOLDER: &str = "userspace/targets";

/// Where the test image goes in a boot image, and the word on its module
/// line that the kernel finds it by.
pub const USERTESTS_PATH: &str = "/boot/usertests";
pub const USERTESTS_WORD: &str = "usertests";

/// Where the boot archive goes in a boot image, and the word on its module
/// line.
pub const BOOTFS_PATH: &str = "/boot/bootfs";
pub const BOOTFS_WORD: &str = "bootfs";

/// Where `ob` writes the startup archive, which an installed system
/// starts from instead of the boot archive (ADR 0307).
pub const STARTUP_PATH: &str = "/boot/startup";

/// The program the startup archive holds: Spark, which mounts the
/// installed system's root and runs everything else from it.
pub const STARTUP_PROGRAM: &str = "system/commands/spark";

/// What the startup archive holds, of the boot archive's files: Spark,
/// [`UNLOCK_ROOT`], and the font its screen writes in, which is on the disk
/// still locked.
const STARTUP_FILES: &[&str] = &[
    STARTUP_PROGRAM,
    "system/commands/unlock-root",
    "system/resources/fonts/noto-sans/NotoSans-Regular.ttf",
];

/// The package of unlock-root(8), which opens the disks of an encrypted
/// root before Spark mounts it (ADR 0978).
const UNLOCK_ROOT: &str = "unlock-root";

/// The Cargo profile a release builds [`UNLOCK_ROOT`] with
/// (userspace/programs/Cargo.toml): for size, as [`SPARK_PROFILE`] is.
const STARTUP_PROFILE: &str = "startup";

/// The Cargo profile a release builds Spark with (userspace/Cargo.toml):
/// for size, so that the startup archive, which stays in memory, keeps
/// inside its budget (ADR 0427).
const SPARK_PROFILE: &str = "spark";

/// What the boot archive holds: each program's path in it, and its
/// package.
pub const ARCHIVE: &[(&str, &str)] = &[
    ("system/commands/spark", "spark"),
    ("system/tests/hello", "hello"),
    ("system/tests/sockets", "sockets"),
    ("system/tests/storage", "storage"),
];

/// Where each release keeps the boot manager, in the boot archive and so in
/// the release's `system` (design 3.2.5).
pub const BOOT_MANAGER_PATH: &str = "system/boot/dukovo/boot.efi";

/// The folder of [`BOOT_MANAGER_PATH`], which also holds the boot menu's
/// speech file, `speech-<hash>.dat`, that the manager of the same release
/// reads.
pub const BOOT_MANAGER_DIR: &str = "system/boot/dukovo";

/// Empty directories of the boot archive: mount points under `/system`
/// for what Spark mounts there (spark(8)).
pub const ARCHIVE_DIRS: &[&str] =
    &["system/boot", "system/live", "system/settings", "system/state"];

/// Symbolic links of the boot archive: Unix's names for folders of
/// `/system`, each leading to the folder that holds what it stands for
/// (ADR 0114), so that `/usr/bin` and `/usr/lib` still lead somewhere.
pub const ARCHIVE_LINKS: &[(&str, &str)] =
    &[("system/bin", "commands"), ("system/lib", "libraries"), ("system/share", "resources")];

/// Symbolic links among the default settings, which Spark copies as
/// links, each until an administrator makes it a file of their own:
/// `/etc/resolv.conf` leads to the one resolved(8) writes, which names
/// it as the server (ADR 0193), as Linux's leads to systemd-resolved's;
/// `/etc/localtime`, the time zone, to UTC's in the time zone database,
/// which timedatectl(1) points elsewhere (ADR 0194); Debian's and
/// Alpine's names for the root certificates lead to the system's (ADR
/// 0192); and `/etc/os-release` to the file each release carries
/// ([`OS_RELEASE`]), as Linux's does.
pub const DEFAULT_LINKS: &[(&str, &str)] = &[
    ("system/resources/default-settings/localtime", "/system/resources/zoneinfo/UTC"),
    ("system/resources/default-settings/os-release", "/usr/lib/os-release"),
    ("system/resources/default-settings/resolv.conf", "/system/live/resolved/resolv.conf"),
    ("system/resources/default-settings/ssl/cert.pem", CERTIFICATES),
    ("system/resources/default-settings/ssl/certs/ca-certificates.crt", CERTIFICATES),
];

/// Where each release keeps its os-release(5): Linux's `/usr/lib/os-release`,
/// since `/usr/lib` leads to `libraries`. It is part of the release, so it
/// names the version that runs; `/etc/os-release` leads to it.
pub const OS_RELEASE: &str = "system/libraries/os-release";

/// The text of os-release(5) for Dukovo `version`, which scripts read to
/// tell which system they run on: Ansible's `distribution` is its `NAME`.
pub fn os_release_text(version: &str) -> String {
    format!(
        "NAME=\"Dukovo\"\n\
         ID=dukovo\n\
         VERSION_ID=\"{version}\"\n\
         VERSION=\"{version}\"\n\
         PRETTY_NAME=\"Dukovo {version}\"\n\
         HOME_URL=\"https://dukovo.org/\"\n\
         SUPPORT_URL=\"https://dukovo.org/support/\"\n\
         BUG_REPORT_URL=\"https://github.com/dukovo-os/dukovo/issues\"\n"
    )
}

/// Writes this build's os-release(5) in `out/os-release`, for the release's
/// `libraries` folder: its path in the boot archive, and the file.
fn os_release(ctx: &Ctx) -> Result<(String, PathBuf)> {
    let dir = ctx.out.join("os-release");
    std::fs::create_dir_all(&dir).context(|| format!("making {}", dir.display()))?;
    let file = dir.join("os-release");
    std::fs::write(&file, os_release_text(crate::VERSION))
        .context(|| format!("writing {}", file.display()))?;
    std::fs::set_permissions(&file, Permissions::from_mode(0o644))
        .context(|| format!("writing {}", file.display()))?;
    Ok((OS_RELEASE.to_string(), file))
}

/// The root certificates the system trusts, which ports/ca-certificates
/// writes (dukovo-certificates(7)).
pub const CERTIFICATES: &str = "/system/resources/certificates/ca-certificates.crt";

/// The `.hidden` file of `/system`: the names of its links, which
/// listings leave out (ADR 0113).
pub const ARCHIVE_HIDDEN: (&str, &str) = ("system/.hidden", "bin\nlib\nshare\n");

/// The programs on Rust's standard library that the boot archive holds:
/// each one's path in it, and its package in userspace/programs, whose
/// program has the package's name.
pub const STD_ARCHIVE: &[(&str, &str)] = &[
    ("system/commands/actions", "actions"),
    ("system/commands/actionsd", "actionsd"),
    ("system/commands/atlas", "atlas"),
    ("system/commands/code-parser", "code-parser"),
    ("system/commands/coded", "coded"),
    ("system/commands/consoled", "consoled"),
    ("system/commands/desktop-reader", "desktop-reader"),
    ("system/commands/desktopd", "desktopd"),
    ("system/commands/docd", "docd"),
    ("system/commands/dukovo-install", "dukovo-install"),
    ("system/commands/file-job", "file-job"),
    ("system/commands/file-worker", "file-worker"),
    ("system/commands/findd", "findd"),
    ("system/commands/help", "help"),
    ("system/commands/inputd", "inputd"),
    ("system/commands/keysd", "keysd"),
    ("system/commands/linuxd", "linuxd"),
    ("system/commands/monitor", "monitor"),
    ("system/commands/nfs", "nfs"),
    ("system/commands/nfsd", "nfsd"),
    ("system/commands/nukesh", "nukesh"),
    ("system/commands/phone-files", "phone-files"),
    ("system/commands/remote-files", "remote-files"),
    ("system/commands/screen-check", "screen-check"),
    ("system/commands/sessiond", "sessiond"),
    ("system/commands/settings", "settings"),
    ("system/commands/sign-in-window", "sign-in-window"),
    ("system/commands/smb", "smb"),
    ("system/commands/smbd", "smbd"),
    ("system/commands/sshd", "sshd"),
    ("system/commands/ssh-agent-keyring", "ssh-agent"),
    ("system/commands/systools", "systools"),
    ("system/commands/terminal", "terminal"),
    ("system/commands/text-editor", "text-editor"),
    ("system/commands/unlock-root", "unlock-root"),
    ("system/commands/web-picture", "web-picture"),
    ("system/commands/windowd", "windowd"),
    ("system/tests/posix/code-test", "code-test"),
    ("system/tests/posix/display-test", "display-test"),
    ("system/tests/posix/fuse-test", "fuse-test"),
    ("system/tests/posix/git-https-test", "git-https-test"),
    ("system/tests/posix/less-test", "less-test"),
    ("system/tests/posix/monitoring-test", "monitoring-test"),
    ("system/tests/posix/netservices-test", "netservices-test"),
    ("system/tests/posix/sqlite-test", "sqlite-test"),
    ("system/tests/posix/std-test", "std-test"),
    ("system/tests/posix/tls-test", "tls-test"),
    ("system/tests/posix/window-test", "window-test"),
    ("system/tests/report/crash-test", "report-test"),
];

/// Symbolic links to those programs in the boot archive: each link's path,
/// and its target. Nukesh is the POSIX shell when it is started as `sh`,
/// a restricted shell as `rnukesh`, and runs bash's scripts as `bash`
/// (nukesh(1), ADR 0103); the native tools are one program, which each
/// tool's name runs (ADR 0096); windowd is the command people type,
/// `desktop` (desktop(1), ADR 0712).
pub const STD_LINKS: &[(&str, &str)] = &[
    ("system/commands/bash", "nukesh"),
    ("system/commands/sh", "nukesh"),
    ("system/commands/rnukesh", "nukesh"),
    ("system/commands/desktop", "windowd"),
    ("system/commands/admin", "systools"),
    ("system/commands/admind", "systools"),
    ("system/commands/alertd", "systools"),
    ("system/commands/alerts", "systools"),
    ("system/commands/at", "systools"),
    ("system/commands/atq", "systools"),
    ("system/commands/atrm", "systools"),
    ("system/commands/audio", "systools"),
    ("system/commands/audiocd", "systools"),
    ("system/commands/audiod", "systools"),
    ("system/commands/authd", "systools"),
    ("system/commands/backup", "systools"),
    ("system/commands/balance", "systools"),
    ("system/commands/batch", "systools"),
    ("system/commands/battery", "systools"),
    ("system/commands/blkid", "systools"),
    ("system/commands/bmc", "systools"),
    ("system/commands/boot-setup", "systools"),
    ("system/commands/braille", "systools"),
    ("system/commands/brailled", "systools"),
    ("system/commands/brightness", "systools"),
    ("system/commands/btrfsck", "systools"),
    ("system/commands/bundle", "systools"),
    ("system/commands/bundled", "systools"),
    ("system/commands/burn", "systools"),
    ("system/commands/cert", "systools"),
    ("system/commands/certd", "systools"),
    ("system/commands/changes", "systools"),
    ("system/commands/chgrp", "systools"),
    ("system/commands/chmod", "systools"),
    ("system/commands/chown", "systools"),
    ("system/commands/cloud-setup", "systools"),
    ("system/commands/column", "systools"),
    ("system/commands/containers", "systools"),
    ("system/commands/crontab", "systools"),
    ("system/commands/database", "systools"),
    ("system/commands/devbox", "systools"),
    ("system/commands/df", "systools"),
    ("system/commands/device", "systools"),
    ("system/commands/dig", "systools"),
    ("system/commands/discover", "systools"),
    ("system/commands/discoverd", "systools"),
    ("system/commands/diskhealth", "systools"),
    ("system/commands/dmesg", "systools"),
    ("system/commands/dukofetch", "systools"),
    ("system/commands/dukovo-check", "systools"),
    ("system/commands/dukovo-rescue", "systools"),
    ("system/commands/dumps", "systools"),
    ("system/commands/e1000d", "systools"),
    ("system/commands/ectool", "systools"),
    ("system/commands/efiboot", "systools"),
    ("system/commands/efibootmgr", "systools"),
    ("system/commands/eject", "systools"),
    ("system/commands/elevate", "systools"),
    ("system/commands/encrypt", "systools"),
    ("system/commands/feature", "systools"),
    ("system/commands/findmnt", "systools"),
    ("system/commands/firewall", "systools"),
    ("system/commands/floppy", "systools"),
    ("system/commands/fsck-btrfs", "systools"),
    ("system/commands/fsck-fat", "systools"),
    ("system/commands/fsck.fat", "systools"),
    ("system/commands/fsck.vfat", "systools"),
    ("system/commands/fstrim", "systools"),
    ("system/commands/free", "systools"),
    ("system/commands/getfacl", "systools"),
    ("system/commands/git-credential-keyring", "systools"),
    ("system/commands/group", "systools"),
    ("system/commands/guest-agent", "systools"),
    ("system/commands/hd", "systools"),
    ("system/commands/halt", "systools"),
    ("system/commands/hardware", "systools"),
    ("system/commands/help-session", "systools"),
    ("system/commands/hexdump", "systools"),
    ("system/commands/host", "systools"),
    ("system/commands/hostnamectl", "systools"),
    ("system/commands/hull", "systools"),
    ("system/commands/hull-monitor", "systools"),
    ("system/commands/hull-dns", "systools"),
    ("system/commands/hull-network", "systools"),
    ("system/commands/hwinfo", "systools"),
    ("system/commands/ionice", "systools"),
    ("system/commands/iostat", "systools"),
    ("system/commands/ip", "systools"),
    ("system/commands/journalctl", "systools"),
    ("system/commands/key-server", "systools"),
    ("system/commands/kdestroy", "systools"),
    ("system/commands/keymap", "systools"),
    ("system/commands/keyring", "systools"),
    ("system/commands/kill", "systools"),
    ("system/commands/kinit", "systools"),
    ("system/commands/klist", "systools"),
    ("system/commands/kvno", "systools"),
    ("system/commands/label", "systools"),
    ("system/commands/last", "systools"),
    ("system/commands/lastb", "systools"),
    ("system/commands/lastlog", "systools"),
    ("system/commands/linux", "systools"),
    ("system/commands/log", "systools"),
    ("system/commands/logd", "systools"),
    ("system/commands/logforward", "systools"),
    ("system/commands/logger", "systools"),
    ("system/commands/login", "systools"),
    ("system/commands/logtrim", "systools"),
    ("system/commands/logturn", "systools"),
    ("system/commands/lsblk", "systools"),
    ("system/commands/lscpu", "systools"),
    ("system/commands/lsmem", "systools"),
    ("system/commands/lsof", "systools"),
    ("system/commands/lspci", "systools"),
    ("system/commands/lsusb", "systools"),
    ("system/commands/metrics", "systools"),
    ("system/commands/metricsd", "systools"),
    ("system/commands/mkfs", "systools"),
    ("system/commands/mkfs-btrfs", "systools"),
    ("system/commands/mkfs-exfat", "systools"),
    ("system/commands/mkfs-fat", "systools"),
    ("system/commands/mkfs.btrfs", "systools"),
    ("system/commands/mkfs.exfat", "systools"),
    ("system/commands/mkfs.fat", "systools"),
    ("system/commands/mkfs.vfat", "systools"),
    ("system/commands/mkiso", "systools"),
    ("system/commands/mkswap", "systools"),
    ("system/commands/mount", "systools"),
    ("system/commands/netcheck", "systools"),
    ("system/commands/netd", "systools"),
    ("system/commands/netlog", "systools"),
    ("system/commands/network", "systools"),
    ("system/commands/nic", "systools"),
    ("system/commands/notifications", "systools"),
    ("system/commands/notify-send", "systools"),
    ("system/commands/notifyd", "systools"),
    ("system/commands/ntfsresize", "systools"),
    ("system/commands/nvme", "systools"),
    ("system/commands/open", "systools"),
    ("system/commands/passwd", "systools"),
    ("system/commands/pgrep", "systools"),
    ("system/commands/pidstat", "systools"),
    ("system/commands/ping", "systools"),
    ("system/commands/pkill", "systools"),
    ("system/commands/power", "systools"),
    ("system/commands/poweroff", "systools"),
    ("system/commands/ps", "systools"),
    ("system/commands/quota", "systools"),
    ("system/commands/rdisk", "systools"),
    ("system/commands/reach", "systools"),
    ("system/commands/reader", "systools"),
    ("system/commands/readerd", "systools"),
    ("system/commands/reboot", "systools"),
    ("system/commands/remount", "systools"),
    ("system/commands/renice", "systools"),
    ("system/commands/replace", "systools"),
    ("system/commands/report", "systools"),
    ("system/commands/reportd", "systools"),
    ("system/commands/resize-ntfs", "systools"),
    ("system/commands/resolvectl", "systools"),
    ("system/commands/resolved", "systools"),
    ("system/commands/rgrub-setup", "systools"),
    ("system/commands/rtrace", "systools"),
    ("system/commands/script", "systools"),
    ("system/commands/scrub", "systools"),
    ("system/commands/search", "systools"),
    ("system/commands/secureboot", "systools"),
    ("system/commands/security-key", "systools"),
    ("system/commands/sensors", "systools"),
    ("system/commands/sendmail", "systools"),
    ("system/commands/serial", "systools"),
    ("system/commands/serial-console", "systools"),
    ("system/commands/service", "systools"),
    ("system/commands/session", "systools"),
    ("system/commands/setfacl", "systools"),
    ("system/commands/share", "systools"),
    ("system/commands/shutdown", "systools"),
    ("system/commands/snap", "systools"),
    ("system/commands/ss", "systools"),
    ("system/commands/ssh-askpass-keyring", "systools"),
    ("system/commands/ssh-server", "systools"),
    ("system/commands/startup", "systools"),
    ("system/commands/storage", "systools"),
    ("system/commands/subvolume", "systools"),
    ("system/commands/sudo", "systools"),
    ("system/commands/swapoff", "systools"),
    ("system/commands/swapon", "systools"),
    ("system/commands/system-release", "systools"),
    ("system/commands/systemctl", "systools"),
    ("system/commands/sysupdate", "systools"),
    ("system/commands/taskset", "systools"),
    ("system/commands/timed", "systools"),
    ("system/commands/timedatectl", "systools"),
    ("system/commands/timerd", "systools"),
    ("system/commands/top", "systools"),
    ("system/commands/tpm", "systools"),
    ("system/commands/traceroute", "systools"),
    ("system/commands/traceroute6", "systools"),
    ("system/commands/trash", "systools"),
    ("system/commands/tree", "systools"),
    ("system/commands/troubleshoot", "systools"),
    ("system/commands/tune", "systools"),
    ("system/commands/umount", "systools"),
    ("system/commands/unlock", "systools"),
    ("system/commands/update", "systools"),
    ("system/commands/updated", "systools"),
    ("system/commands/uptime", "systools"),
    ("system/commands/user", "systools"),
    ("system/commands/users", "systools"),
    ("system/commands/vmstat", "systools"),
    ("system/commands/volumed", "systools"),
    ("system/commands/w", "systools"),
    ("system/commands/watch", "systools"),
    ("system/commands/watchdog", "systools"),
    ("system/commands/website", "systools"),
    ("system/commands/wg", "systools"),
    ("system/commands/wgd", "systools"),
    ("system/commands/which", "systools"),
    ("system/commands/who", "systools"),
    ("system/commands/whois", "systools"),
    ("system/commands/wireguard", "systools"),
    ("system/commands/xxd", "systools"),
];

/// The shell's test scripts, with their expected output, and where in
/// the boot archive they go, for the `shell` POSIX test.
pub const SHELL_CASES: &str = "userspace/programs/nukesh/tests/cases";
pub const SHELL_CASES_DIR: &str = "system/tests/shell";

/// The system's own launchers (launchers(5), ADR 1203) with their icons,
/// and where in the boot archive they go: where the desktop reads the apps
/// that are no bundle's. Both editions have the desktop and these.
pub const LAUNCHERS: &str = "userspace/launchers";
pub const LAUNCHERS_DIR: &str = "system/resources/launchers";

/// What each page of Settings may change of the whole computer while an
/// administrator has unlocked it (ADR 1272), and where in the boot archive it
/// goes: the sealed image, where authd reads it.
pub const LEASES: &str = "userspace/leases";
pub const LEASES_DIR: &str = "system/resources/settings/leases";

/// The desktop's own pictures, SVG drawings, and where in the boot archive
/// they go: where desktopd looks for a wallpaper named in desktop.json(5).
pub const WALLPAPERS: &str = "userspace/wallpapers";
pub const WALLPAPERS_DIR: &str = "system/resources/wallpapers";

/// The documents that Atlas's *New* begins from (atlas(1)), and where in the
/// boot archive they go. A person's own are in their home.
pub const TEMPLATES: &str = "userspace/templates";
pub const TEMPLATES_DIR: &str = "system/resources/templates";

/// What the search of Settings finds, as settings(1) prints it with
/// `--search-list`, and where in the boot archive it goes: where the
/// desktop's own search reads it. A test of settings holds it to the pages.
pub const SETTINGS_SEARCH: &str = "userspace/programs/settings/search.json";
pub const SETTINGS_SEARCH_PATH: &str = "system/resources/settings/search.json";

/// The one file of Help's pages (help(1)), which `help-pack` makes from the
/// handbook, the man pages and the answers.
pub const HELP_PAGES_PATH: &str = "system/resources/help/pages.help";

/// The list of kinds of files (types(5), ADR 0760), and where in the boot
/// archive it goes.
pub const TYPES: &str = "userspace/types";
pub const TYPES_DIR: &str = "system/resources/types";

/// The table of Dukovo's own settings files, which the Text editor knows
/// them by, and their JSON Schemas (ADR 1352), and where in the boot
/// archive they go.
pub const TEXT: &str = "userspace/text";
pub const TEXT_DIR: &str = "system/resources/text";
pub const SCHEMAS: &str = "userspace/schemas";
pub const SCHEMAS_DIR: &str = "system/resources/schemas";

/// The system's own default settings (ADR 0090), and where in the boot
/// archive they go: among the ports' defaults, which Spark copies into
/// `/system/settings` (spark(8)).
pub const DEFAULTS: &str = "userspace/defaults";
pub const DEFAULTS_DIR: &str = "system/resources/default-settings";

/// What earlier releases shipped as [`DEFAULTS`], by version (`ob
/// earlier-settings`), where in the boot archive it goes, and the file
/// that tells this build's defaults from another's: what Spark brings the
/// settings of an updated system up to date by (ADR 1362).
pub const EARLIER: &str = "userspace/earlier-settings";
pub const EARLIER_DIR: &str = "system/resources/earlier-settings";
pub const DEFAULTS_SUM: &str = "system/resources/default-settings.sum";

/// The system's features (feature.toml(5), ADR 0316), and where in the
/// boot archive they go, beside the rest of the signed system.
pub const FEATURES: &str = "userspace/features";
pub const FEATURES_DIR: &str = "system/resources/features";

/// The signatures troubleshoot(8) matches (ADR 0474), and where in the
/// boot archive they go, beside the rest of the signed system.
pub const TROUBLESHOOT: &str = "userspace/troubleshoot";
pub const TROUBLESHOOT_DIR: &str = "system/resources/troubleshoot";
/// The performance profiles tune(8) applies (ADR 0476), and where in the
/// boot archive they go, beside the rest of the signed system.
pub const TUNE: &str = "userspace/tune";
pub const TUNE_DIR: &str = "system/resources/tune";

/// A devbox's init (devbox(1), ADR 1154), and where in the boot archive it
/// goes: devbox create gives it to each devbox, read only.
pub const DEVBOX: &str = "userspace/devbox";
pub const DEVBOX_DIR: &str = "system/resources/devbox";

/// The desktop's themes (windowd-theme(5), ADR 0870), and where in the
/// boot archive they go: where windowd looks for a theme the person
/// has no file of. The one built into windowd is there to be read, and
/// copied to begin a theme of one's own from.
pub const THEMES: &str = "userspace/programs/window-frame/themes";
pub const THEMES_DIR: &str = "system/resources/themes";

/// The desktop's sets of pointers (windowd-pointers(5), ADR 0877), and
/// where in the boot archive they go: where windowd looks for a set a
/// person has no folder of. The one built into windowd is there to be
/// looked at, and copied to begin a set of one's own from.
pub const POINTERS: &str = "userspace/programs/window-pointers/pointers";
pub const POINTERS_DIR: &str = "system/resources/pointers";

/// What actionsd(8) reads of the sealed image: `managed`, the commands of
/// its apps that an administrator can set too.
pub const ACTIONS: &str = "userspace/actions";
pub const ACTIONS_DIR: &str = "system/resources/actions";

/// The system's icons (section 15.5 of the DukUI design), and where in the
/// boot archive they go: where DukUI's programs read `index.toml` and the
/// icons it lists. `extract-icons.py` beside the folder writes them from the
/// design specification's sprite.
pub const ICONS: &str = "userspace/programs/dukui/dukui-render/icons";
pub const ICONS_DIR: &str = "system/resources/icons";

/// The security team's key that `report --security` seals reports to
/// (reportd(8), ADR 0531), and where in the boot archive it goes: where
/// reportd looks for it when report.toml(5) names no other file.
pub const REPORT: &str = "userspace/report";
pub const REPORT_DIR: &str = "system/resources/report";

/// The marks that this system finds apps' folders by their short names
/// (bundled(8), ADR 0930) and their data out of each home (ADR 1099), and
/// where in the boot archive they go: where bundled looks for them in the
/// machine's other system.
pub const BUNDLED: &str = "userspace/bundled";
pub const BUNDLED_DIR: &str = "system/resources/bundled";

/// The console's pages (admind(8), ADR 0514), and where in the boot
/// archive they go: the folder admind serves. Its `manifest.txt` lists
/// the SHA-256 of each file, and the folder `tests` beside the pages,
/// with the script tests, is left out.
pub const ADMIN: &str = "userspace/admin";
pub const ADMIN_DIR: &str = "system/resources/admin";
const ADMIN_TESTS: &str = "tests";

/// The error pages, one for each ID, and the folder of the console's
/// pages that the build copies them into, with `index.json`, a list of
/// each page's ID, title and area, for the help pages (`/help/errors`).
const ERROR_PAGES: &str = "docs/errors";
const ERROR_PAGES_DIR: &str = "system/resources/admin/help/errors";

/// The service files of the boot tests that Spark is pointed at with
/// `--service-dir` (spark(8)), and where in the boot archive they go.
pub const TEST_SERVICES: &str = "userspace/spark/tests/services";
pub const TEST_SERVICES_DIR: &str = "system/tests/services";

/// The answers files the install tests install by (ADR 0309), and where
/// they are in the boot archive.
pub const TEST_INSTALL: &str = "userspace/programs/installer/tests/install";
pub const TEST_INSTALL_DIR: &str = "system/tests/install";

/// The C and C++ test programs' sources, and where in the boot archive
/// they go.
pub const POSIX_SOURCES: &str = "userspace/posix";
pub const POSIX_DIR: &str = "system/tests/posix";
/// The C test programs that load a library with dlopen, which only a
/// dynamically linked program can.
const POSIX_DYNAMIC: &[&str] = &["pkcs11test"];
/// The sources of the PKCS #11 module for smart cards (dukovo-pkcs11(7)),
/// and where it is installed.
const PKCS11_SOURCES: &str = "userspace/posix/pkcs11";
const PKCS11_MODULE: &str = "system/libraries/pkcs11/dukovo-cards.so";

/// The user programs, built: the test image, the boot archive and the
/// startup archive.
pub struct Programs {
    /// The test image.
    pub usertests: PathBuf,
    /// The boot archive: the whole system, which a USB stick or a disc
    /// runs from memory.
    pub bootfs: PathBuf,
    /// The startup archive: Spark alone, which an installed system starts
    /// from (ADR 0307).
    pub startup: PathBuf,
    /// The ports, and the toolchain they and the C programs were built
    /// with: what the license manifest lists.
    pub ports: Ports,
}

/// Cargo arguments that build `core` for the user target, with the
/// paths of the checkout, Cargo's crates and Rust's sources written down
/// under names that are the same on every machine (ADR 0535).
pub fn target_args(ctx: &Ctx) -> Vec<String> {
    vec![
        "--target".into(),
        ctx.root.join(TARGET_SPEC).display().to_string(),
        "-Zjson-target-spec".into(),
        "-Zbuild-std=core,compiler_builtins,alloc".into(),
        "-Zbuild-std-features=compiler-builtins-mem".into(),
        "--config".into(),
        format!(
            "target.{TARGET_NAME}.rustflags={}",
            crate::repro::toml_array(&crate::repro::rustc_flags(ctx))
        ),
    ]
}

/// A Cargo command for the userspace workspace, writing to
/// `target/userspace`.
pub fn cargo(ctx: &Ctx, subcommand: &str) -> std::process::Command {
    let mut cmd = process::cargo(ctx);
    cmd.args([subcommand, "--manifest-path", "userspace/Cargo.toml"])
        .arg("--target-dir")
        .arg(ctx.target.join("userspace"))
        .env("CARGO_FUTURE_INCOMPAT_REPORT_FREQUENCY", "never");
    cmd
}

/// A Cargo command for the workspace of programs on Rust's standard
/// library, writing to `target/programs`: the toolchain's Cargo for
/// Radix, which builds for their own target against the sysroot the
/// rust-std port builds, with the crates the ports patch for Radix in
/// place of crates.io's, linked by the Radix C compiler (ADR 0070). It
/// points libsqlite3-sys at the sqlite port's library ([`sqlite_env`]),
/// builds at the ports' time ([`ports::PORT_TIME`]), and runs rustc
/// through `ob` ([`crate::rustc_wrapper`]). The crates the workspace
/// patches are in place first ([`patched::PROGRAMS`]), and the programs of
/// the system share DukUI ([`shared_dukui`]).
///
/// # Errors
///
/// If a patched crate cannot be made.
pub fn std_cargo(ctx: &Ctx, subcommand: &str, toolchain: &ports::Toolchain) -> Result<Command> {
    let cargo = shared_dukui::cargo(ctx, toolchain)?;
    let mut cmd = std_cargo_with(ctx, &cargo, subcommand, Path::new(STD_MANIFEST))?;
    shared_dukui::configure(&mut cmd);
    Ok(cmd)
}

/// [`std_cargo`] for the package whose manifest is `manifest`, which need
/// not be in the programs' workspace, with `cargo` as Cargo for Radix: `ob
/// app` gives an app's own folder, and the toolchain's wrapper for the
/// crates that app takes. What it builds shares no DukUI.
///
/// # Errors
///
/// If a patched crate cannot be made.
pub fn std_cargo_with(
    ctx: &Ctx,
    cargo: &Path,
    subcommand: &str,
    manifest: &Path,
) -> Result<Command> {
    patched::ensure(ctx, &patched::PROGRAMS)?;
    let mut cmd = Command::new(cargo);
    cmd.current_dir(&ctx.root)
        .args([subcommand, "--manifest-path"])
        .arg(manifest)
        .env("CARGO_TARGET_DIR", ctx.target.join("programs"))
        .envs(sqlite_env(&ctx.out.join("sysroot")))
        // A crate that records a time takes this one instead of the
        // clock's or a file's: rust-embed, which age builds its
        // translations in with, records when each file was made, which is
        // when Cargo unpacked the crate (ADR 0535).
        .env("SOURCE_DATE_EPOCH", ports::PORT_TIME);
    // The crates the ports patch for Radix are path dependencies outside
    // this workspace, whose identity Cargo would take from where the
    // checkout is (ADR 0535).
    crate::rustc_wrapper::configure(ctx, &mut cmd);
    Ok(cmd)
}

/// The variables that make libsqlite3-sys, without its `bundled` feature,
/// link the sqlite port's `libsqlite3.a` from the sysroot `sysroot` and
/// read its `sqlite3.h` there, so that a program and the system's other
/// SQLite users have one library to update (ADR 0511). `SQLITE3_STATIC`
/// makes the link static, as a program on Radix has its own copy of each
/// library but the C library's and DukUI's, and `SQLITE3_NO_PKG_CONFIG`
/// has the crate link `sqlite3` from `SQLITE3_LIB_DIR`: it asks pkg-config
/// first, which a build for another target does not take an answer from,
/// but a build on Dukovo does. The answer there is the machine's own shared
/// library, which a program that loads none does not start with.
pub fn sqlite_env(sysroot: &Path) -> [(&'static str, PathBuf); 4] {
    [
        ("SQLITE3_LIB_DIR", sysroot.join("system/libraries")),
        ("SQLITE3_INCLUDE_DIR", sysroot.join("system/include")),
        ("SQLITE3_STATIC", PathBuf::from("1")),
        ("SQLITE3_NO_PKG_CONFIG", PathBuf::from("1")),
    ]
}

/// Forgets what `target/programs` built for Radix against other libraries
/// than the ones there now, before Cargo builds there: Rust's standard
/// library, and the ports' static libraries in the sysroot. Cargo does not
/// see either change under it. It would keep crates built against the old
/// standard library, which rustc cannot load (E0463, E0460), and, with no
/// error, programs that hold a port's old library: libsqlite3-sys keeps a
/// copy of `libsqlite3.a` from when it was compiled, and a program linked
/// with `libxkbcommon.a` is not linked again. A port that moves changes
/// them, `ob clean` takes `out/` away and the ports are built afresh
/// beside the old crates, and CI restores a target directory another
/// branch built.
///
/// The libraries themselves say what Cargo built against, not the ports'
/// stamps: a build from the same recipe gives the same stamp, but not the
/// same libraries, and rustc refuses crates built against other bytes.
///
/// # Errors
///
/// If the libraries cannot be read, or the old builds taken away.
pub fn forget_stale_programs(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<()> {
    forget_stale_programs_in(ctx, toolchain, &ctx.target.join("programs"))
}

/// [`forget_stale_programs`] for the programs built into `dir`, a target
/// directory of their own.
///
/// # Errors
///
/// If the libraries cannot be read, or the old builds taken away.
pub fn forget_stale_programs_in(ctx: &Ctx, toolchain: &ports::Toolchain, dir: &Path) -> Result<()> {
    let sums = linked_sums(ctx, toolchain)?;
    let seen = dir.join("linked.sha256");
    if std::fs::read_to_string(&seen).ok().as_deref() == Some(sums.as_str()) {
        return Ok(());
    }
    let built = dir.join(STD_TARGET_NAME);
    if built.exists() {
        step("The libraries that programs link changed: building the programs afresh");
        std::fs::remove_dir_all(&built).context(|| format!("removing {}", built.display()))?;
    }
    process::create_dir(dir)?;
    ports::write_file(&seen, &sums)
}

/// The SHA-256 of each library a program for Radix links: Rust's standard
/// library, as the rust-std port installed it, then the ports' static
/// libraries.
fn linked_sums(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<String> {
    let std = toolchain.rust().join("lib/rustlib").join(STD_TARGET_NAME).join("lib");
    let std_names = file_names(&std)?;
    if std_names.is_empty() {
        return Err(Error::new(format!(
            "{} holds no libraries: build the rust-std port again with \
             `./ob ports --rebuild rust-std`",
            std.display()
        )));
    }
    let ports = ctx.out.join("sysroot/system/libraries");
    let mut port_names = file_names(&ports)?;
    port_names.retain(|name| Path::new(name).extension().is_some_and(|end| end == "a"));
    Ok(sums_of(ctx, &std, &std_names)? + &sums_of(ctx, &ports, &port_names)?)
}

/// The names of what is in the folder `dir`, in order.
fn file_names(dir: &Path) -> Result<Vec<std::ffi::OsString>> {
    let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(dir)
        .context(|| format!("reading {}", dir.display()))?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<_>>()
        .context(|| format!("reading {}", dir.display()))?;
    names.sort();
    Ok(names)
}

/// The SHA-256 of each file of `dir` that `names` names, a line each in
/// `sha256sum`'s form.
fn sums_of(ctx: &Ctx, dir: &Path, names: &[std::ffi::OsString]) -> Result<String> {
    // Given no files, sha256sum reads its standard input instead.
    if names.is_empty() {
        return Ok(String::new());
    }
    let out =
        process::output(ctx, Command::new("sha256sum").arg("--").args(names).current_dir(dir))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The workspace of programs on Rust's standard library.
pub const STD_MANIFEST: &str = "userspace/programs/Cargo.toml";

/// Features that a release build leaves out, each with its package: the
/// package's host tests and Clippy run again with the features on (a
/// comma-separated list, as Cargo's `--features` takes), so that code no
/// release image holds is checked all the same. windowd's test input
/// exists only in test images (ADR 1039), DukUI's `testing` module only in
/// apps' tests, its previews and dukui-host's window of the developer's own
/// system only in what `dukovo` builds of an app (ADR 1246), its widget API
/// only in system apps (ADR 1091), commands by their IDs only in what sends
/// them (ADR 1023), the desktop's panels only in desktopd (ADR 1202) and its
/// counting and telling of frames only in measuring builds, and dukui-text's
/// test fonts only in DukUI's. DukUI's run together: the custom widget's
/// test needs two, and every other test runs with them all.
pub const TEST_FEATURES: &[(&str, &str)] = &[
    ("dukui", "testing,unstable-widget-api,unstable-dynamic,shell,preview,window,measure"),
    ("dukui-host", "window"),
    ("dukui-speed", "measure"),
    ("dukui-text", "testing"),
    ("windowd", "test-input"),
];

/// The programs on Rust's standard library whose unit tests run on the
/// host: what they test does not need Radix.
pub const HOST_TESTED: &[&str] = &[
    "accounts",
    "actions",
    "actionsd",
    "aids",
    "app-build",
    "app-icon",
    "app-watch",
    "atlas",
    "audio",
    "authenticode",
    "bundle-feed",
    "catalog-repo",
    "code-parser",
    "coded",
    "consent",
    "consoled",
    "desktop-keys",
    "desktop-reader",
    "desktopd",
    "dev-pages",
    "disk",
    "display",
    "display-pattern",
    "display-test",
    "dkv",
    "docd",
    "dukovo",
    "dukovo-install",
    "dukui",
    "dukui-code",
    "dukui-code-protocol",
    "dukui-driver",
    "dukui-examples",
    "dukui-gallery",
    "dukui-host",
    "dukui-macros",
    "dukui-notes",
    "dukui-pdf",
    "dukui-platform",
    "dukui-render",
    "dukui-speed",
    "dukui-test",
    "dukui-text",
    "dukui-tokens",
    "dukui-tool",
    "explain",
    "file-inside",
    "file-job",
    "file-kit",
    "file-types",
    "file-versions",
    "file-work",
    "file-worker",
    "findd",
    "finding",
    "folder-server",
    "font-index",
    "function-names",
    "git-https-test",
    "help",
    "help-pack",
    "input",
    "inputd",
    "kerberos",
    "key-server",
    "keymap",
    "keysd",
    "laid-line",
    "launchers",
    "linuxd",
    "luks",
    "manifest",
    "mcp",
    "monitor",
    "netproto",
    "nfs",
    "nfsd",
    "notifications",
    "nukesh",
    "phone-files",
    "processes",
    "reading",
    "remote-files",
    "root-encryption",
    "screen-check",
    "screen-colors",
    "screen-loan",
    "sdk-index",
    "security-key",
    "session-screens",
    "sessiond",
    "settings",
    "settings-file",
    "sftp",
    "sign-in-window",
    "slots",
    "smart-card",
    "smb",
    "smbd",
    "spark-api",
    "ssh-agent",
    "supplies",
    "sysapi",
    "system-release",
    "systools",
    "terminal",
    "test-machine",
    "text-checks",
    "text-compare",
    "text-editor",
    "touchpad",
    "tpm2",
    "trace-model",
    "trace-told",
    "tuf",
    "uninstall",
    "unlock-root",
    "web-client",
    "web-picture",
    "window-frame",
    "window-parts",
    "window-protocols",
    "window-test",
    "windowd",
    "wire-times",
];

/// More such programs, whose tests run apart from the others': each has a
/// window of the developer's own system, and so that system's Wayland
/// library. Cargo builds what one command names with the features that any
/// of them asks for, and through that library, which knows interfaces of C's
/// alone, no other program's tests could speak Dukovo's own protocols.
pub const HOST_TESTED_APART: &[&str] = &["dukovo-preview", "dukovo-trace"];

/// The Cargo.lock of the host builds of the programs on Rust's standard
/// library. They take the crates the ports patch for Radix from
/// crates.io, so they keep a lock of their own: with one lock for both,
/// each build locked the other's crates afresh, to crates.io's newest.
/// `ob app` gives it to an app that has no lock.
pub const HOST_LOCK: &str = "userspace/programs/host/Cargo.lock";

/// The Cargo commands for the workspace of programs on Rust's standard
/// library, building for the host, writing to `target/programs-host`: for
/// the unit tests of [`HOST_TESTED`] and of [`HOST_TESTED_APART`], once the
/// crates they patch are in place ([`patched::PROGRAMS`]).
///
/// # Errors
///
/// If a patched crate cannot be made.
pub fn host_cargo(ctx: &Ctx, subcommand: &str) -> Result<[Command; 2]> {
    let of = |packages| host_cargo_of(ctx, subcommand, packages);
    Ok([of(HOST_TESTED)?, of(HOST_TESTED_APART)?])
}

/// One of [`host_cargo`] for `packages` alone. On Dukovo this machine is
/// the system that the programs are for, so they are built there as the
/// image's are, by the ports' Cargo: crates.io's crates do not know Dukovo
/// (ADR 1445).
///
/// # Errors
///
/// If a patched crate cannot be made, or, on Dukovo, the ports' toolchain
/// or libraries are not there.
pub fn host_cargo_of(ctx: &Ctx, subcommand: &str, packages: &[&str]) -> Result<Command> {
    let target = ctx.target.join("programs-host");
    let mut cmd = if doctor::on_dukovo() {
        let toolchain = ports::find_toolchain(ctx)?;
        forget_stale_programs_in(ctx, &toolchain, &target)?;
        std_cargo(ctx, subcommand, &toolchain)?
    } else {
        patched::ensure(ctx, &patched::PROGRAMS)?;
        let mut cmd = process::cargo(ctx);
        cmd.args([subcommand, "--manifest-path", STD_MANIFEST])
            .arg("--config")
            .arg(format!(r#"resolver.lockfile-path="{}""#, ctx.root.join(HOST_LOCK).display()));
        cmd
    };
    cmd.env("CARGO_TARGET_DIR", &target);
    for package in packages {
        cmd.args(["-p", package]);
    }
    Ok(cmd)
}

/// Builds the program `program` of the package `package` for this machine,
/// optimized with `release`, and gives its path.
///
/// # Errors
///
/// As [`host_cargo_of`], or if the program does not build.
pub fn host_program(ctx: &Ctx, package: &str, program: &str, release: bool) -> Result<PathBuf> {
    let mut cmd = host_cargo_of(ctx, "build", &[package])?;
    cmd.args(["--bin", program]);
    if release {
        cmd.arg("--release");
    }
    process::run(ctx, &mut cmd)?;
    let mut folder = ctx.target.join("programs-host");
    if doctor::on_dukovo() {
        folder.push(STD_TARGET_NAME);
    }
    Ok(folder.join(if release { "release" } else { "debug" }).join(program))
}

/// Builds `packages`, `windowd` among them, optimised and with the window
/// server's test input (ADR 1039), and gives the folder of the programs.
/// They are not built where the images' own are: those have no test input,
/// and it must not get into one. A boot test puts them on a disk of its
/// own, and `ob sdk --machine` in the SDK's test machine (ADR 1243).
///
/// # Errors
///
/// If the ports' toolchain or a program does not build.
pub fn with_test_input(ctx: &Ctx, packages: &[&str]) -> Result<PathBuf> {
    let toolchain = ports::find_toolchain(ctx)?;
    let target = ctx.target.join("programs-test-input");
    forget_stale_programs_in(ctx, &toolchain, &target)?;
    let mut cmd = std_cargo(ctx, "build", &toolchain)?;
    cmd.env("CARGO_TARGET_DIR", &target).args(["--release", "--features", "windowd/test-input"]);
    for package in packages {
        cmd.args(["-p", package]);
    }
    process::run(ctx, &mut cmd)?;
    Ok(target.join(STD_TARGET_NAME).join("release"))
}

/// Builds the program `package` of the workspace of programs on Rust's
/// standard library for Radix, optimised, as it is not one of the
/// image's, and gives its path: the update server's `catalog-repo`, which
/// a Dukovo server runs and builds nothing itself.
///
/// # Errors
///
/// If the ports' toolchain or the program does not build.
pub fn std_program(ctx: &Ctx, package: &str) -> Result<PathBuf> {
    install_headers(ctx)?;
    let ports = ports::build_all(ctx, &[])?;
    forget_stale_programs(ctx, &ports.toolchain)?;
    step(&format!("Building {package} for Radix"));
    let mut cmd = std_cargo(ctx, "build", &ports.toolchain)?;
    cmd.args(["-p", package, "--release"]);
    process::run(ctx, &mut cmd)?;
    check_patched(ctx, &ports.toolchain, &["-p", package])?;
    Ok(ctx.target.join("programs").join(STD_TARGET_NAME).join("release").join(package))
}

/// The name and version of each crate the ports patch for Radix: those the
/// toolchain has a `[patch]` configuration for.
pub fn port_patches(toolchain: &ports::Toolchain) -> Vec<(String, String)> {
    let mut patched = Vec::new();
    for entry in std::fs::read_dir(toolchain.crate_patches()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some((name, version)) = name.strip_suffix(".toml").and_then(|n| n.rsplit_once('-')) {
            patched.push((name.to_string(), version.to_string()));
        }
    }
    patched
}

/// Checks that the programs of a build for Radix take each crate the ports
/// patch from the port, not from crates.io: Cargo keeps a version
/// Cargo.lock names that the port has no patch for. `programs` are the
/// arguments that named them to `cargo build`, their packages and features.
///
/// Cargo says what they take, as Cargo.lock alone does not: it also names
/// the crates that `dukovo` and its preview take on a developer's own
/// computer, where winit makes the window, with a calloop of its own.
fn check_patched(ctx: &Ctx, toolchain: &ports::Toolchain, programs: &[&str]) -> Result<()> {
    let mut cmd = std_cargo(ctx, "tree", toolchain)?;
    cmd.args(programs);
    cmd.args(["-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}|{l}"]);
    let output = process::output(ctx, &mut cmd)?;
    let taken: Vec<TreeEntry> =
        String::from_utf8_lossy(&output.stdout).lines().filter_map(parse_tree_line).collect();
    if taken.is_empty() {
        crate::bail!("`cargo tree` listed no crates for {}", programs.join(" "));
    }
    let patched = port_patches(toolchain);
    let Some((taken, versions)) = unpatched(&taken, &patched) else { return Ok(()) };
    let (name, version) = (&taken.name, &taken.version);
    Err(Error::new(format!(
        "userspace/programs uses {name} {version} from crates.io, not the copy the ports patch"
    ))
    .hint(format!(
        "the ports patch {name} {}: run `cargo update --manifest-path {STD_MANIFEST} -p \
         {name}@{version} --precise {}`",
        versions.join(" and "),
        versions[0]
    )))
}

/// The first of `taken` that comes from crates.io although `patched`, the
/// names and versions of [`port_patches`], has its name, and the versions
/// it has of it.
fn unpatched<'a>(
    taken: &'a [TreeEntry],
    patched: &'a [(String, String)],
) -> Option<(&'a TreeEntry, Vec<&'a str>)> {
    taken.iter().filter(|entry| entry.source == Source::Registry).find_map(|entry| {
        let versions: Vec<&str> =
            patched.iter().filter(|(n, _)| *n == entry.name).map(|(_, v)| v.as_str()).collect();
        (!versions.is_empty()).then_some((entry, versions))
    })
}

/// Where the test image is installed.
pub fn installed(ctx: &Ctx) -> PathBuf {
    ctx.out.join("sysroot").join(USERTESTS_PATH.trim_start_matches('/'))
}

/// The system call interface, compiled from `abi/*.ridl` by ridlc.
pub fn abi(ctx: &Ctx) -> Result<ridlc::Abi> {
    let dir = ctx.root.join("abi");
    ridlc::compile_dir(&dir).map_err(|errors| {
        let lines: Vec<String> = errors.iter().map(|error| format!("    {error}")).collect();
        crate::Error::new(format!(
            "abi/*.ridl has {} problems:\n{}",
            errors.len(),
            lines.join("\n")
        ))
    })
}

/// Writes the C headers of the system call interface into
/// `out/sysroot/system/include/radix/`, where the system's headers are.
pub fn install_headers(ctx: &Ctx) -> Result<PathBuf> {
    let include = ctx.out.join("sysroot/system/include");
    // Every port's stamp counts these headers, so one whose module abi/
    // no longer has must go too (ADR 0920).
    let radix = include.join("radix");
    if radix.exists() {
        std::fs::remove_dir_all(&radix).context(|| format!("removing {}", radix.display()))?;
    }
    for (name, text) in ridlc::c_headers(&abi(ctx)?) {
        let path = include.join(name);
        if let Some(parent) = path.parent() {
            process::create_dir(parent)?;
        }
        std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    }
    step(&format!("C headers of the system call interface in {}", ctx.display(&include)));
    Ok(include)
}

/// Dukovo's own catalog among the default settings, which bundled(8)
/// installs from (ADR 0383): its address, and the first root signed in
/// `catalog/`. None until that root is signed.
fn dukovo_catalog(ctx: &Ctx) -> Result<Vec<(String, PathBuf)>> {
    let first = ctx.root.join(crate::catalog::REPO).join("metadata/1.root.json");
    if !first.is_file() {
        return Ok(Vec::new());
    }
    let dir = ctx.out.join("catalog/default-settings");
    std::fs::create_dir_all(&dir).context(|| format!("making {}", dir.display()))?;
    let url = dir.join("url");
    std::fs::write(&url, format!("{}\n", crate::catalog::URL))
        .context(|| format!("writing {}", url.display()))?;
    std::fs::set_permissions(&url, Permissions::from_mode(0o644))
        .context(|| format!("writing {}", url.display()))?;
    let root = dir.join("root.json");
    std::fs::copy(&first, &root).context(|| format!("copying {}", first.display()))?;
    std::fs::set_permissions(&root, Permissions::from_mode(0o644))
        .context(|| format!("writing {}", root.display()))?;
    let at = format!("{DEFAULTS_DIR}/catalogs/dukovo");
    Ok(vec![(format!("{at}/url"), url), (format!("{at}/root.json"), root)])
}

/// Whom a boot archive is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// People: what is released. [`TESTS_DIR`] is empty in it (ADR 1361).
    People,
    /// The boot tests, the benchmarks and `ob run`: what people get, and the
    /// programs that test it.
    Tests,
    /// The lab's machines: what the boot tests get, with systools' `lab`
    /// feature ([`LAB_FEATURE`]), which gives admind the route the lab's
    /// tests run an elevated command by, `POST /api/1/test/elevate`, and the
    /// console the long action `lab.long` that its task tests run (ADRs 0514
    /// and 0516).
    Lab,
}

impl For {
    /// Where the boot archive is written, beneath the sysroot: one run of
    /// `ob` may make images for people and for the tests, and holds the path
    /// of each archive until its last image is made.
    fn archive(self) -> String {
        match self {
            For::Tests => BOOTFS_PATH.into(),
            For::People => format!("{BOOTFS_PATH}.people"),
            For::Lab => format!("{BOOTFS_PATH}.lab"),
        }
    }
}

/// The folder of the programs, services and files that test the system. It is
/// there in every system: reportd's view has it, and a service whose view has
/// a folder that is not there does not start.
pub const TESTS_DIR: &str = "system/tests";

/// Builds the ports, the C test programs and the user programs, installs
/// the test image as `out/sysroot/boot/usertests`, and writes the boot
/// archive to `out/sysroot/boot/bootfs`: [`build_for`] the tests.
pub fn build(ctx: &Ctx, profile: Profile) -> Result<Programs> {
    build_for(ctx, profile, For::Tests)
}

/// As [`build`], for `whom`. Only the lab image is built with the lab's
/// routes (`ob image --lab`, [`crate::image::build_release`]): a lab test
/// runs on that image alone and needs them. The boot tests' programs are
/// those that people get, so nothing that ships has the routes. A build
/// with the feature and one without it share `target/programs`, and each
/// puts its own systools in place.
pub fn build_for(ctx: &Ctx, profile: Profile, whom: For) -> Result<Programs> {
    let lab = whom == For::Lab;
    install_headers(ctx)?;
    let ports = ports::build_all(ctx, &[])?;
    let mut files = build_posix(ctx, &ports.toolchain)?;
    files.push(build_pkcs11(ctx, &ports.toolchain)?);
    install_tree(ctx, DEFAULTS, DEFAULTS_DIR, &[], &mut files)?;
    install_tree(ctx, EARLIER, EARLIER_DIR, &[], &mut files)?;
    install_tree(ctx, FEATURES, FEATURES_DIR, &[], &mut files)?;
    install_tree(ctx, LAUNCHERS, LAUNCHERS_DIR, &[], &mut files)?;
    install_tree(ctx, LEASES, LEASES_DIR, &[], &mut files)?;
    install_tree(ctx, WALLPAPERS, WALLPAPERS_DIR, &[], &mut files)?;
    install_tree(ctx, TEMPLATES, TEMPLATES_DIR, &[], &mut files)?;
    let search = ctx.out.join("sysroot").join(SETTINGS_SEARCH_PATH);
    process::copy(&ctx.root.join(SETTINGS_SEARCH), &search)?;
    files.push((SETTINGS_SEARCH_PATH.into(), search));
    install_tree(ctx, TYPES, TYPES_DIR, &[], &mut files)?;
    install_tree(ctx, TEXT, TEXT_DIR, &[], &mut files)?;
    install_tree(ctx, SCHEMAS, SCHEMAS_DIR, &[], &mut files)?;
    install_tree(ctx, TROUBLESHOOT, TROUBLESHOOT_DIR, &[], &mut files)?;
    install_tree(ctx, TUNE, TUNE_DIR, &[], &mut files)?;
    install_tree(ctx, DEVBOX, DEVBOX_DIR, &[], &mut files)?;
    install_tree(ctx, REPORT, REPORT_DIR, &[], &mut files)?;
    install_tree(ctx, BUNDLED, BUNDLED_DIR, &[], &mut files)?;
    install_tree(ctx, THEMES, THEMES_DIR, &[], &mut files)?;
    install_tree(ctx, POINTERS, POINTERS_DIR, &[], &mut files)?;
    install_tree(ctx, ICONS, ICONS_DIR, &[], &mut files)?;
    install_tree(ctx, ACTIONS, ACTIONS_DIR, &[], &mut files)?;
    crate::bundles::system::install(ctx, &mut files)?;
    install_admin(ctx, &mut files)?;
    files.extend(dukovo_catalog(ctx)?);
    files.push(os_release(ctx)?);
    // The root this system trusts its releases by (ADR 0308).
    files.push(crate::release::trusted_root(ctx)?);
    install_tree(ctx, TEST_SERVICES, TEST_SERVICES_DIR, &[], &mut files)?;
    install_tree(ctx, TEST_INSTALL, TEST_INSTALL_DIR, &[], &mut files)?;
    for port in &ports.ports {
        files.extend(ports::image_files(ctx, &port.recipe, &ctx.out.join("sysroot"))?);
    }
    // After every port: the index lists the fonts the ports installed.
    files.push(install_font_index(ctx, &files)?);
    files.extend(build_std(ctx, profile, &ports.toolchain, lab)?);
    step(&format!("Building the user programs ({profile})"));
    let mut cmd = cargo(ctx, "build");
    cmd.args(["-p", "usertests"]);
    for (_, package) in ARCHIVE {
        if profile == Profile::Debug || *package != "spark" {
            cmd.args(["-p", package]);
        }
    }
    cmd.args(target_args(ctx));
    if profile == Profile::Release {
        cmd.arg("--release");
    }
    process::run(ctx, &mut cmd)?;
    let built = ctx.target.join("userspace").join(TARGET_NAME).join(profile.dir());
    let spark = match profile {
        Profile::Debug => built.join("spark"),
        Profile::Release => {
            let mut cmd = cargo(ctx, "build");
            cmd.args(["-p", "spark", "--profile", SPARK_PROFILE]);
            cmd.args(target_args(ctx));
            process::run(ctx, &mut cmd)?;
            ctx.target.join("userspace").join(TARGET_NAME).join(SPARK_PROFILE).join("spark")
        }
    };
    let installed = installed(ctx);
    if let Some(parent) = installed.parent() {
        process::create_dir(parent)?;
    }
    let usertests = built.join("usertests");
    std::fs::copy(&usertests, &installed)
        .context(|| format!("copying {} to {}", usertests.display(), installed.display()))?;
    let size = std::fs::metadata(&installed).map_or(0, |m| m.len());
    step(&format!(
        "User test programs installed at {} ({} KiB)",
        ctx.display(&installed),
        size / 1024
    ));
    let bootfs = ctx.out.join("sysroot").join(whom.archive().trim_start_matches('/'));
    for (path, package) in ARCHIVE {
        let file = if *package == "spark" { spark.clone() } else { built.join(package) };
        files.push((path.to_string(), file));
    }
    let programs_pages = crate::manuals::install(ctx, &mut files)?;
    files.push((HELP_PAGES_PATH.into(), help_pages(ctx, &programs_pages)?));
    // Dukovo's boot manager, which the system puts on the EFI system
    // partitions (ADR 0960), and which each release proves before it
    // replaces the one there, and the voice it speaks with, put there
    // before it.
    let boot = crate::boot::build(ctx)?;
    files.push((format!("{BOOT_MANAGER_DIR}/{}", boot.speech_name), boot.speech));
    files.push((BOOT_MANAGER_PATH.to_string(), boot.manager));
    // Microsoft's certificates and signed updates, which secureboot(8)
    // writes to a machine's firmware (ADR 0967).
    files.extend(crate::secure_boot_objects::carried(ctx)?);
    // Dukovo's certificate authority, which `secureboot enroll dukovo`
    // enrolls: the project's once the key ceremony made it, the test
    // authority for every build that signs with the test key.
    files.extend(crate::secure_boot::carried_ca(ctx));
    // GRUB's images, which rgrub-setup(8) puts on disks (ADR 0306).
    let grub = crate::grub::build(ctx)?;
    let images = grub.disk_images(ctx, &ctx.out.join("sysroot").join(crate::grub::SYSTEM_DIR))?;
    for path in [images.boot, images.core, images.efi] {
        let name = path.file_name().expect("an image has a name").to_string_lossy().into_owned();
        files.push((format!("{}/{name}", crate::grub::SYSTEM_DIR), path));
    }
    // The menu dukovo-install(8) puts on the disks it installs (ADR 0309).
    let menu = crate::image::installer_menu(ctx, &ctx.out.join("release-menu"))?;
    files.push((format!("{}/{}", crate::grub::SYSTEM_DIR, crate::image::INSTALLER_MENU), menu));
    // Rescue's menu entry, which it puts beside that menu (ADR 0460).
    files.push((
        format!("{}/rescue.cfg", crate::grub::SYSTEM_DIR),
        ctx.root.join(crate::image::RESCUE_CFG),
    ));
    // The theme that menu draws itself with, from the slot (ADR 0505).
    let theme = ctx.out.join("release-theme");
    for name in crate::grub_theme::write(
        &theme,
        crate::VERSION,
        crate::grub_theme::INSTALLED_ENTRIES,
        crate::grub_theme::Place::Installed,
    )? {
        files.push((format!("system/{}/{name}", crate::image::SLOT_THEME), theme.join(name)));
    }
    files.push(defaults_sum(ctx, &files)?);
    // Every program in the image must say it is Dukovo's, or the kernel
    // runs it as a Linux program (ADR 0610).
    crate::personality::check("the system image", &files)?;
    shared_dukui::check(&files)?;
    let empty = match whom {
        For::People => leave_out_tests(&mut files),
        For::Tests | For::Lab => BTreeSet::new(),
    };
    // A crash report names their functions all the same (ADR 1359).
    if profile == Profile::Release {
        crate::names::pack(ctx, &ports.toolchain, &mut files)?;
    }
    let epoch = crate::image::source_date_epoch(ctx);
    let archive = write_archive(&files, &empty, epoch.clone())?;
    // A debug build's programs are many times as large.
    if profile == Profile::Release {
        check_archive_size(&files, archive.len(), ARCHIVE_BUDGET)?;
    }
    std::fs::write(&bootfs, &archive).context(|| format!("writing {}", bootfs.display()))?;
    step(&format!(
        "Boot archive of {} programs written to {} ({} KiB)",
        files.len(),
        ctx.display(&bootfs),
        archive.len() / 1024
    ));
    let startup = ctx.out.join("sysroot").join(STARTUP_PATH.trim_start_matches('/'));
    let archive = write_startup_archive(&files, epoch)?;
    std::fs::write(&startup, &archive).context(|| format!("writing {}", startup.display()))?;
    step(&format!(
        "Startup archive written to {} ({} KiB)",
        ctx.display(&startup),
        archive.len() / 1024
    ));
    Ok(Programs { usertests: installed, bootfs, startup, ports })
}

/// [`DEFAULTS_SUM`]: a sum of the default settings among `files`, the
/// ports' included, by their paths and what they say.
fn defaults_sum(ctx: &Ctx, files: &[(String, PathBuf)]) -> Result<(String, PathBuf)> {
    let mut defaults: Vec<&(String, PathBuf)> =
        files.iter().filter(|(path, _)| Path::new(path).starts_with(DEFAULTS_DIR)).collect();
    defaults.sort();
    let mut sum = Sha256::new();
    for (path, file) in defaults {
        let text = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
        // Lengths first, so that no two sets of files are read as one.
        for part in [path.as_bytes(), &text] {
            sum.update((part.len() as u64).to_le_bytes());
            sum.update(part);
        }
    }
    let file = ctx.out.join("sysroot").join(DEFAULTS_SUM);
    let hex = crate::identity::hex(&sum.finalize());
    std::fs::write(&file, format!("{hex}\n")).context(|| format!("writing {}", file.display()))?;
    Ok((DEFAULTS_SUM.into(), file))
}

/// Takes what is in [`TESTS_DIR`] out of `files`, the boot archive's by
/// their paths in it, and gives the folders that held it. They stay in the
/// archive, empty: sysupdate(8) up to 1.0.0-alpha.1 stages no release that
/// lacks a folder of the running system with files in it, and the running
/// system's sysupdate stages the next.
fn leave_out_tests(files: &mut Vec<(String, PathBuf)>) -> BTreeSet<String> {
    let mut folders = BTreeSet::new();
    files.retain(|(path, _)| {
        let path = Path::new(path);
        let tests = path.starts_with(TESTS_DIR);
        if tests {
            let above = path.ancestors().skip(1).take_while(|above| above.starts_with(TESTS_DIR));
            folders.extend(above.map(|folder| folder.display().to_string()));
        }
        !tests
    });
    folders
}

/// The most the boot archive may take. The installer's stick has all of it in
/// a computer's memory, and an installed system on its disk in each slot.
///
/// A release that needs more is a decision, made here with its reason, and
/// after a look at what grew: the build names the largest files.
const ARCHIVE_BUDGET: usize = 600 << 20;

/// Fails when the boot archive of `files` takes `size` bytes, more than
/// `budget`, and names the ten largest files.
fn check_archive_size(files: &[(String, PathBuf)], size: usize, budget: usize) -> Result<()> {
    if size <= budget {
        return Ok(());
    }
    let sized = |(path, file): &(String, PathBuf)| {
        Some((std::fs::metadata(file).ok()?.len() / 1024, path.clone()))
    };
    let mut largest: Vec<(u64, String)> = files.iter().filter_map(sized).collect();
    largest.sort_unstable_by(|a, b| b.cmp(a));
    let largest = largest.iter().take(10).map(|(kib, path)| format!("{path} ({kib} KiB)"));
    Err(crate::Error::new(format!(
        "the boot archive takes {} MiB, over its budget of {} MiB (ADR 1359)",
        size.div_ceil(1 << 20),
        budget >> 20
    ))
    .hint(format!("its largest files: {}", largest.collect::<Vec<_>>().join(", "))))
}

/// Where the fonts of the image are in the boot archive, and the index of
/// them beside them (`font_index::PATH`, dukovo-font-index(5)).
const FONTS_DIR: &str = "system/resources/fonts";

/// The font index of the fonts among `files`, which are the boot archive's
/// files as (path in the image, file on the host) pairs: the faces of
/// every `.ttf`, `.otf` and `.ttc` file below [`FONTS_DIR`], with their
/// files named relative to it. Only the files the image holds are listed,
/// not whatever else a port left in `out/sysroot`.
///
/// # Errors
///
/// If a font file cannot be read or is no font.
fn font_index_bytes(files: &[(String, PathBuf)]) -> Result<Vec<u8>> {
    let mut faces = Vec::new();
    for (path, host) in files {
        let Some(relative) = path.strip_prefix(FONTS_DIR).and_then(|rest| rest.strip_prefix('/'))
        else {
            continue;
        };
        let is_font = Path::new(relative).extension().is_some_and(|extension| {
            ["ttf", "otf", "ttc"].iter().any(|kind| extension.eq_ignore_ascii_case(kind))
        });
        if !is_font {
            continue;
        }
        let bytes = std::fs::read(host).context(|| format!("reading {}", host.display()))?;
        faces.extend(
            font_index::describe(&bytes, Path::new(relative))
                .map_err(|err| Error::new(format!("indexing the font {path}: {err}")))?,
        );
    }
    Ok(font_index::Index::new(faces).write())
}

/// The font index of the fonts in `folder`, which stands for the system's
/// folder of fonts on another computer.
///
/// # Errors
///
/// As for [`font_index_bytes`], and if a folder cannot be read.
pub fn font_index_of(folder: &Path) -> Result<Vec<u8>> {
    let mut files = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), FONTS_DIR.to_string())];
    while let Some((folder, place)) = pending.pop() {
        let reading = || format!("reading {}", folder.display());
        for entry in std::fs::read_dir(&folder).context(reading)? {
            let path = entry.context(reading)?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let place = format!("{place}/{name}");
            if path.is_dir() {
                pending.push((path, place));
            } else {
                files.push((place, path));
            }
        }
    }
    font_index_bytes(&files)
}

/// Writes the font index of `files` to `out/sysroot` and gives its place
/// in the boot archive and file.
fn install_font_index(ctx: &Ctx, files: &[(String, PathBuf)]) -> Result<(String, PathBuf)> {
    let bytes = font_index_bytes(files)?;
    let path = font_index::PATH.trim_start_matches('/');
    let installed = ctx.out.join("sysroot").join(path);
    if let Some(parent) = installed.parent() {
        process::create_dir(parent)?;
    }
    std::fs::write(&installed, &bytes).context(|| format!("writing {}", installed.display()))?;
    Ok((path.to_string(), installed))
}

/// Copies the files beneath `source`, a directory of the repository,
/// into `out/sysroot` at `dir`, in name order, and adds each one's place
/// in the boot archive and file to `files`. A directory whose name is in
/// `skip` is left out, wherever it is.
fn install_tree(
    ctx: &Ctx,
    source: &str,
    dir: &str,
    skip: &[&str],
    files: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    let from = ctx.root.join(source);
    let mut entries: Vec<(String, bool)> = std::fs::read_dir(&from)
        .context(|| format!("reading {}", from.display()))?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let is_dir = entry.file_type().ok()?.is_dir();
            Some((entry.file_name().to_string_lossy().into_owned(), is_dir))
        })
        .collect();
    entries.sort();
    for (name, is_dir) in entries {
        if is_dir {
            if !skip.contains(&name.as_str()) {
                let (source, dir) = (format!("{source}/{name}"), format!("{dir}/{name}"));
                install_tree(ctx, &source, &dir, skip, files)?;
            }
            continue;
        }
        let installed = ctx.out.join("sysroot").join(dir).join(&name);
        process::copy(&from.join(&name), &installed)?;
        files.push((format!("{dir}/{name}"), installed));
    }
    Ok(())
}

/// Makes Help's pages with `help-pack`, built for this machine, with the
/// manual pages of the ports that lie as HTML in `programs`.
fn help_pages(ctx: &Ctx, programs: &Path) -> Result<PathBuf> {
    let program = host_program(ctx, "help-pack", "help-pack", false)?;
    let out = ctx.out.join("sysroot").join(HELP_PAGES_PATH);
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    }
    let mut pack = std::process::Command::new(program);
    for folder in ["docs/handbook/src", "docs/man", "docs/help/answers"] {
        pack.arg(ctx.root.join(folder));
    }
    pack.arg(&out).arg(programs);
    process::run(ctx, &mut pack)?;
    Ok(out)
}

/// Installs the console's pages like [`install_tree`], less their tests,
/// with the error pages and their `index.json` ([`install_error_pages`]),
/// and writes `manifest.txt` beside them, which admind checks the files
/// against when it starts (`systools/src/admind/files.rs`) and lists
/// every one of them in.
fn install_admin(ctx: &Ctx, files: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let first = files.len();
    install_tree(ctx, ADMIN, ADMIN_DIR, &[ADMIN_TESTS], files)?;
    install_error_pages(ctx, files)?;
    let manifest = admin_manifest(ctx, &files[first..])?;
    let path = ctx.out.join("sysroot").join(ADMIN_DIR).join("manifest.txt");
    std::fs::write(&path, manifest).context(|| format!("writing {}", path.display()))?;
    files.push((format!("{ADMIN_DIR}/manifest.txt"), path));
    Ok(())
}

/// One error page, as the help pages list it.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
struct ErrorPage {
    /// The ID, such as `ADM-123`, which names the page's file.
    id: String,
    /// The page's heading after the ID.
    title: String,
    /// The area of the ID's letters, in `docs/errors/README.md`'s table.
    area: String,
}

/// Whether `name` is an error ID: two to five capitals, a hyphen and three
/// digits.
fn is_error_id(name: &str) -> bool {
    let Some((letters, digits)) = name.split_once('-') else { return false };
    (2..=5).contains(&letters.len())
        && letters.bytes().all(|b| b.is_ascii_uppercase())
        && digits.len() == 3
        && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The area of each ID's letters in the table of `readme`, such as
/// `` | `UPD` | Updates of the system | 0.15.0 | ``: the area's name, which
/// is its words up to the first colon.
fn error_areas(readme: &str) -> std::collections::BTreeMap<String, String> {
    let mut areas = std::collections::BTreeMap::new();
    for line in readme.lines() {
        let Some(row) = line.strip_prefix('|') else { continue };
        let mut cells = row.split('|').map(str::trim);
        let (Some(letters), Some(area)) = (cells.next(), cells.next()) else { continue };
        let letters = letters.trim_matches('`');
        let named = area.split(':').next().unwrap_or(area).trim();
        let is_letters =
            (2..=5).contains(&letters.len()) && letters.bytes().all(|b| b.is_ascii_uppercase());
        if is_letters && !named.is_empty() {
            areas.insert(letters.to_string(), named.to_string());
        }
    }
    areas
}

/// The title of the page `text` of the error `id`: what follows the ID in
/// its first heading, `# ID: The title`.
fn error_title(id: &str, text: &str) -> Option<String> {
    let heading = text.lines().find_map(|line| line.strip_prefix("# "))?;
    let title = heading.strip_prefix(id)?.strip_prefix(':')?.trim();
    (!title.is_empty()).then(|| title.to_string())
}

/// Copies each page of `docs/errors` (`UPD-101.md`, and not the README)
/// into [`ERROR_PAGES_DIR`] and writes `index.json` beside them: a list
/// of `{id, title, area}` in the order of the IDs, for the help pages.
/// Each file goes into `files` as [`install_tree`] puts its own, so the
/// manifest lists them. A page whose heading does not give its title, or
/// whose ID's letters are in no row of the README's table, stops the
/// build: the help pages cannot list it.
fn install_error_pages(ctx: &Ctx, files: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let from = ctx.root.join(ERROR_PAGES);
    let readme_path = from.join("README.md");
    let readme = std::fs::read_to_string(&readme_path)
        .context(|| format!("reading {}", readme_path.display()))?;
    let areas = error_areas(&readme);
    let mut names: Vec<String> = std::fs::read_dir(&from)
        .context(|| format!("reading {}", from.display()))?
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.strip_suffix(".md").is_some_and(is_error_id))
        .collect();
    names.sort();
    let into = ctx.out.join("sysroot").join(ERROR_PAGES_DIR);
    let mut index = Vec::with_capacity(names.len());
    for name in names {
        let id = name.trim_end_matches(".md");
        let page = from.join(&name);
        let text =
            std::fs::read_to_string(&page).context(|| format!("reading {}", page.display()))?;
        let title = error_title(id, &text).ok_or_else(|| {
            Error::new(format!(
                "{}: the first heading is not `# {id}: The title`, which the console's help \
                 pages list the error by",
                page.display()
            ))
        })?;
        let letters = id.split_once('-').map_or(id, |(letters, _)| letters);
        let area = areas.get(letters).ok_or_else(|| {
            Error::new(format!(
                "{}: the letters {letters} are in no row of {}'s table, which gives the error \
                 pages' areas",
                page.display(),
                readme_path.display()
            ))
        })?;
        let installed = into.join(&name);
        process::copy(&page, &installed)?;
        files.push((format!("{ERROR_PAGES_DIR}/{name}"), installed));
        index.push(ErrorPage { id: id.to_string(), title, area: area.clone() });
    }
    let path = into.join("index.json");
    let mut json = serde_json::to_string(&index).expect("a list of strings is JSON");
    json.push('\n');
    std::fs::write(&path, json).context(|| format!("writing {}", path.display()))?;
    files.push((format!("{ERROR_PAGES_DIR}/index.json"), path));
    Ok(())
}

/// The text of the console's `manifest.txt` for `pages`, the files of
/// [`ADMIN_DIR`] as [`install_tree`] listed them: a line for each in the
/// order of their paths, the SHA-256 in hexadecimal, two spaces and the
/// path inside the folder, as `sha256sum` writes it.
fn admin_manifest(ctx: &Ctx, pages: &[(String, PathBuf)]) -> Result<String> {
    let mut lines = Vec::with_capacity(pages.len());
    for (place, file) in pages {
        let inside = place.strip_prefix(ADMIN_DIR).and_then(|rest| rest.strip_prefix('/'));
        let inside =
            inside.expect("install_tree lists each file beneath the folder it installs into");
        lines.push((inside.to_string(), process::sha256(ctx, file)?));
    }
    lines.sort();
    let lines: Vec<String> = lines.iter().map(|(path, sum)| format!("{sum}  {path}\n")).collect();
    Ok(lines.concat())
}

/// Runs the script tests of the console's pages with Node's own test
/// runner. They are plain ES modules, so there is nothing to install.
pub fn test_admin_scripts(ctx: &Ctx) -> Result<()> {
    match doctor::node_installed() {
        None => {
            return Err(Error::new(format!(
                "the console's script tests need Node {} or later, and node is not installed",
                doctor::node_minimum()
            ))
            .hint(doctor::NODE_HINT));
        }
        Some(version) if !doctor::node_is_new_enough(&version) => {
            return Err(Error::new(format!(
                "the console's script tests need Node {} or later, and this node is {version}",
                doctor::node_minimum()
            ))
            .hint(doctor::NODE_HINT));
        }
        Some(_) => {}
    }
    let dir = ctx.root.join(ADMIN).join(ADMIN_TESTS);
    let mut tests = Vec::new();
    for entry in std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))? {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        if path.to_string_lossy().ends_with(".test.mjs") {
            tests.push(path);
        }
    }
    tests.sort();
    // Node 22 does not take a folder, so each file is named.
    let mut cmd = Command::new("node");
    cmd.arg("--test").args(&tests).current_dir(&ctx.root);
    process::run(ctx, &mut cmd)
}

/// The feature of systools that [`build_for`] turns on for the lab image,
/// in the form Cargo takes in a workspace, `PACKAGE/FEATURE`
/// (userspace/programs/systools/Cargo.toml).
pub const LAB_FEATURE: &str = "systools/lab";

/// The arguments, after `build` and the manifest, of the Cargo command that
/// builds the programs of [`STD_ARCHIVE`]: each one's package, the lab
/// feature when `lab` is true ([`LAB_FEATURE`]), and `--release` for a
/// release, which builds [`UNLOCK_ROOT`] by itself ([`STARTUP_PROFILE`]).
fn std_build_args(profile: Profile, lab: bool) -> Vec<&'static str> {
    let mut args = Vec::new();
    for (_, package) in STD_ARCHIVE {
        if profile == Profile::Debug || *package != UNLOCK_ROOT {
            args.extend(["-p", package]);
        }
    }
    if lab {
        args.extend(["--features", LAB_FEATURE]);
    }
    if profile == Profile::Release {
        args.push("--release");
    }
    args
}

/// Builds the programs of [`STD_ARCHIVE`] into `out/sysroot`, with their
/// links and the shell's test scripts, and returns each one's place in the
/// boot archive and file. With `lab` true, systools has the lab's routes
/// ([`build_for`]).
fn build_std(
    ctx: &Ctx,
    profile: Profile,
    toolchain: &ports::Toolchain,
    lab: bool,
) -> Result<Vec<(String, PathBuf)>> {
    forget_stale_programs(ctx, toolchain)?;
    let routes = if lab { ", with the lab's routes" } else { "" };
    step(&format!("Building the programs on Rust's standard library ({profile}{routes})"));
    let mut cmd = std_cargo(ctx, "build", toolchain)?;
    cmd.args(std_build_args(profile, lab));
    process::run(ctx, &mut cmd)?;
    if profile == Profile::Release {
        let mut cmd = std_cargo(ctx, "build", toolchain)?;
        cmd.args(["-p", UNLOCK_ROOT, "--profile", STARTUP_PROFILE]);
        process::run(ctx, &mut cmd)?;
    }
    // `cargo tree` knows no `--release`, which changes nothing it lists.
    check_patched(ctx, toolchain, &std_build_args(Profile::Debug, lab))?;
    let programs = ctx.target.join("programs").join(STD_TARGET_NAME);
    let mut files = Vec::new();
    let usual = programs.join(profile.dir());
    let startup = programs.join(STARTUP_PROFILE);
    for (path, package) in STD_ARCHIVE {
        let built = match profile {
            Profile::Release if *package == UNLOCK_ROOT => &startup,
            _ => &usual,
        };
        let installed = ctx.out.join("sysroot").join(path);
        // A program that an older build left as a link to another is
        // written as its own file, and not through the link into the
        // other program's.
        if installed.is_symlink() {
            std::fs::remove_file(&installed)
                .context(|| format!("removing {}", installed.display()))?;
        }
        process::copy(&built.join(package), &installed)?;
        files.push((path.to_string(), installed));
    }
    let library = ctx.out.join("sysroot").join(shared_dukui::PATH);
    process::copy(&usual.join(shared_dukui::FILE), &library)?;
    files.push((shared_dukui::PATH.to_string(), library));
    for (path, target) in STD_LINKS {
        let link = ctx.out.join("sysroot").join(path);
        if link.symlink_metadata().is_ok() {
            std::fs::remove_file(&link).context(|| format!("removing {}", link.display()))?;
        }
        std::os::unix::fs::symlink(target, &link)
            .context(|| format!("linking {} to {target}", link.display()))?;
        files.push((path.to_string(), link));
    }
    let cases = ctx.root.join(SHELL_CASES);
    let mut names: Vec<String> = std::fs::read_dir(&cases)
        .context(|| format!("reading {}", cases.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|name| matches!(Path::new(name).extension(), Some(e) if e == "sh" || e == "out"))
        .collect();
    names.sort();
    for name in names {
        let installed = ctx.out.join("sysroot").join(SHELL_CASES_DIR).join(&name);
        process::copy(&cases.join(&name), &installed)?;
        files.push((format!("{SHELL_CASES_DIR}/{name}"), installed));
    }
    Ok(files)
}

/// Builds each C test program of [`POSIX_SOURCES`] (one per `.c` file,
/// with the headers there), and each C++ one (one per `.cpp` file, on
/// libc++, ADR 0090), into `out/sysroot/system/tests/posix`, and
/// the dynamically linked one of its `dynamic` directory (ADR 0071), and
/// returns each one's place in the boot archive and file.
fn build_posix(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<Vec<(String, PathBuf)>> {
    let sources = ctx.root.join(POSIX_SOURCES);
    let out = ctx.out.join("sysroot").join(POSIX_DIR);
    process::create_dir(&out)?;
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&sources)
        .context(|| format!("reading {}", sources.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "c" || e == "cpp"))
        .collect();
    programs.sort();
    step(&format!("Building {} C and C++ test programs", programs.len()));
    let mut files = Vec::new();
    for source in programs {
        let name = source.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let program = out.join(&name);
        let (compiler, standard) = if source.extension().is_some_and(|e| e == "cpp") {
            (toolchain.cxx(), "-std=c++23")
        } else {
            (toolchain.cc(), "-std=c11")
        };
        let mut cmd = Command::new(compiler);
        cmd.args([standard, "-D_GNU_SOURCE"])
            .args(["-O2", "-g", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&sources)
            .arg("-o")
            .arg(&program)
            .arg(&source);
        if POSIX_DYNAMIC.contains(&name.as_str()) {
            cmd.arg("-dynamic");
        }
        process::run(ctx, &mut cmd)?;
        files.push((format!("{POSIX_DIR}/{name}"), program));
    }
    files.extend(build_dynamic(ctx, toolchain)?);
    Ok(files)
}

/// The `.c` files of the folder `sources`, in the order of their names.
fn c_sources(sources: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(sources)
        .context(|| format!("reading {}", sources.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "c"))
        .collect();
    files.sort();
    Ok(files)
}

/// Builds the PKCS #11 module, a shared library that needs the C library
/// alone and exports `C_GetFunctionList` only, and returns its place in the
/// boot archive and file.
fn build_pkcs11(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<(String, PathBuf)> {
    let module = ctx.out.join("sysroot").join(PKCS11_MODULE);
    if let Some(parent) = module.parent() {
        process::create_dir(parent)?;
    }
    step("Building the PKCS #11 module for smart cards");
    let mut cmd = Command::new(toolchain.cc());
    cmd.args(["-shared", "-std=c11", "-D_GNU_SOURCE", "-O2", "-g"])
        .args(["-Wall", "-Wextra", "-Wconversion", "-Werror"])
        .args(["-fPIC", "-fvisibility=hidden", "-Wl,-soname,dukovo-cards.so"])
        .arg("-o")
        .arg(&module)
        .args(c_sources(&ctx.root.join(PKCS11_SOURCES))?);
    process::run(ctx, &mut cmd)?;
    Ok((PKCS11_MODULE.to_string(), module))
}

/// How many plugins `many.c` is built as, `many0.so` and on: the eight
/// that userspace/posix/dynamic/main.c opens (its `PLUGINS`).
const DYNAMIC_PLUGINS: usize = 8;

/// A file of the `dynamic` test: its path, whether it links `-shared` or
/// `-dynamic`, its source in userspace/posix/dynamic, and further arguments.
type DynamicPart = (PathBuf, &'static str, &'static str, Vec<String>);

/// The files of the `dynamic` test, the programs in `out` and the libraries
/// in `out/lib`: the program and its private library, the libraries it opens
/// with dlopen, and a program for it to start that needs a library that no
/// folder holds.
fn dynamic_parts(out: &Path) -> Vec<DynamicPart> {
    let lib = out.join("lib");
    let own = |args: &[&str]| args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>();
    let mut parts = vec![
        (lib.join("libgreet.so"), "-shared", "greet.c", own(&["-fPIC", "-Wl,-soname,libgreet.so"])),
        (
            lib.join("plugin.so"),
            "-shared",
            "plugin.c",
            own(&["-fPIC", "-lgreet", "-Wl,-rpath,$ORIGIN"]),
        ),
        (lib.join("missing-dep.so"), "-shared", "missing-dep.c", own(&["-fPIC", "-lnothere"])),
        (lib.join("undefined.so"), "-shared", "undefined.c", own(&["-fPIC"])),
    ];
    // The two files of one file name share their SONAME too, so that a
    // lookup of a loaded library by SONAME finds the wrong one as readily as
    // a lookup by file name.
    for folder in ["a", "b"] {
        let letter = format!("-DLETTER='{folder}'");
        let args = own(&["-fPIC", "-Wl,-soname,same.so", &letter]);
        parts.push((lib.join(folder).join("same.so"), "-shared", "same.c", args));
    }
    for number in 0..DYNAMIC_PLUGINS {
        let defined = format!("-DNUMBER={number}");
        let args = own(&["-fPIC", "-lgreet", "-Wl,-rpath,$ORIGIN", &defined]);
        parts.push((lib.join(format!("many{number}.so")), "-shared", "many.c", args));
    }
    parts.push((out.join("needs-nothere"), "-dynamic", "needs-nothere.c", own(&["-lnothere"])));
    let program_args = own(&["-lgreet", "-Wl,-rpath,$ORIGIN/lib", "-Wl,--export-dynamic"]);
    parts.push((out.join("dynamic"), "-dynamic", "main.c", program_args));
    parts
}

/// Builds the `dynamic` test as a bundle's program is built (ADR 0071):
/// the program, on the shared C library, with its private library in
/// `lib` beside it, found through its run path, and the libraries it opens
/// with dlopen there too ([`dynamic_parts`]). The program exports its
/// symbols (`--export-dynamic`) for a plugin to call, as PostgreSQL's server
/// does for its modules.
fn build_dynamic(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<Vec<(String, PathBuf)>> {
    let posix = ctx.root.join(POSIX_SOURCES);
    let sources = posix.join("dynamic");
    let out = ctx.out.join("sysroot").join(POSIX_DIR);
    let lib = out.join("lib");
    let stub = ctx.target.join("posix-dynamic");
    for folder in ["a", "b"] {
        process::create_dir(&lib.join(folder))?;
    }
    process::create_dir(&stub)?;
    step("Building the dynamically linked C test program and its libraries");
    let compile = |file: &Path, mode: &str, source: &str, args: &[String]| -> Result<()> {
        let mut cmd = Command::new(toolchain.cc());
        cmd.arg(mode)
            .args(["-std=c11", "-D_GNU_SOURCE"])
            .args(["-O2", "-g", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&posix)
            .arg("-I")
            .arg(&sources)
            .arg("-o")
            .arg(file)
            .arg(sources.join(source))
            .arg("-L")
            .arg(&lib)
            .arg("-L")
            .arg(&stub)
            .args(args);
        process::run(ctx, &mut cmd)
    };
    // missing-dep.so and needs-nothere need libnothere.so, which no folder
    // holds: they are linked against a stub of it, which stays out of the
    // boot archive. The toolchain's compilers link with --as-needed, which
    // leaves out a library that nothing refers to, so each of the two calls
    // the stub's function, as a program or library comes to need another.
    // Turning --as-needed off for them would also do, but would pin every
    // other library on their link lines too.
    let stub_args = ["-fPIC", "-Wl,-soname,libnothere.so"].map(String::from);
    compile(&stub.join("libnothere.so"), "-shared", "nothere.c", &stub_args)?;
    let mut files = Vec::new();
    for (file, mode, source, args) in dynamic_parts(&out) {
        compile(&file, mode, source, &args)?;
        let inside = file.strip_prefix(ctx.out.join("sysroot")).unwrap_or(&file);
        files.push((inside.to_string_lossy().into_owned(), file));
    }
    Ok(files)
}

/// What a path of the boot archive is.
enum Entry<'a> {
    Directory,
    /// A file, or a symbolic link, on the host.
    File(&'a Path),
    /// A symbolic link with this target.
    Link(&'a str),
    /// A file with this text.
    Text(&'a str),
}

/// The boot archive: `files`, each a path in the archive and the file
/// it holds (a symbolic link stays one, with its target), the
/// directories above them, those of [`ARCHIVE_DIRS`] and `empty`, the
/// links of [`ARCHIVE_LINKS`] and [`DEFAULT_LINKS`] and [`ARCHIVE_HIDDEN`],
/// owned by root and dated `epoch` (the commit's time), so the same programs make the same
/// bytes. A file is 0755 if its source may be run by anyone (a program
/// or a script), and 0644 otherwise (settings, manual pages, a test's
/// expected output), as Linux installs them. No file may be under one of
/// the links: it belongs in the folder the link leads to.
fn write_archive(
    files: &[(String, PathBuf)],
    empty: &BTreeSet<String>,
    epoch: Option<String>,
) -> Result<Vec<u8>> {
    let mtime = epoch.and_then(|epoch| epoch.parse().ok()).unwrap_or(0);
    let mut entries: Vec<(String, Entry<'_>)> = Vec::new();
    for dir in ARCHIVE_DIRS.iter().copied().chain(empty.iter().map(String::as_str)) {
        entries.push((dir.to_string(), Entry::Directory));
    }
    let mut leaves: Vec<(String, Entry<'_>)> = Vec::new();
    for (link, target) in ARCHIVE_LINKS.iter().chain(DEFAULT_LINKS) {
        leaves.push((link.to_string(), Entry::Link(target)));
    }
    leaves.push((ARCHIVE_HIDDEN.0.to_string(), Entry::Text(ARCHIVE_HIDDEN.1)));
    for (path, file) in files {
        if let Some((link, _)) = ARCHIVE_LINKS
            .iter()
            .find(|(link, _)| path.strip_prefix(link).is_some_and(|rest| rest.starts_with('/')))
        {
            return Err(crate::Error::new(format!(
                "the boot archive: {path} is under the link /{link}"
            )));
        }
        leaves.push((path.clone(), Entry::File(file)));
    }
    for (path, entry) in leaves {
        // Each directory above it, once.
        for (end, _) in path.match_indices('/') {
            let dir = &path[..end];
            if !entries.iter().any(|(seen, _)| seen == dir) {
                entries.push((dir.to_string(), Entry::Directory));
            }
        }
        entries.push((path, entry));
    }
    // A directory before what is in it, as the archive's reader wants.
    entries.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    let mut writer = radix_bootfs::write::Writer::new();
    for (path, entry) in &entries {
        let written = match entry {
            Entry::Directory => writer.directory(path, 0o755, mtime),
            Entry::Link(target) => writer.symlink(path, target, mtime),
            Entry::Text(text) => writer.file(path, 0o644, mtime, text.as_bytes()),
            Entry::File(file) if file.is_symlink() => {
                let target =
                    std::fs::read_link(file).context(|| format!("reading {}", file.display()))?;
                let target = target.to_str().ok_or_else(|| {
                    crate::Error::new(format!("the link {} is not UTF-8", file.display()))
                })?;
                writer.symlink(path, target, mtime)
            }
            Entry::File(file) => {
                let data = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
                let mode = if is_executable(file)? { 0o755 } else { 0o644 };
                writer.file(path, mode, mtime, &data)
            }
        };
        written.map_err(|err| crate::Error::new(format!("the boot archive: {path}: {err}")))?;
    }
    let archive = writer.finish();
    // The kernel checks the archive before it uses any of it, and stops
    // the boot when it does not pass: check it as the kernel will.
    radix_bootfs::open(&archive).map_err(|err| {
        crate::Error::new(format!("the boot archive of {} entries: {err}", entries.len()))
    })?;
    Ok(archive)
}

/// The startup archive (ADR 0307): what [`STARTUP_FILES`] names of `files`,
/// the boot archive's, and the directories of [`ARCHIVE_DIRS`], which Spark
/// mounts memory on if no disk holds the root it is told to mount, dated
/// `epoch` as the boot archive is. Everything else comes from the installed
/// system's root, so the archive the boot loader keeps in memory for the
/// machine's whole life holds of its programs only what is loaded
/// ([`loaded_part`]), and all but Spark, which the kernel starts from the
/// archive itself, packed as Rescue's files are (ADR 0939).
fn write_startup_archive(files: &[(String, PathBuf)], epoch: Option<String>) -> Result<Vec<u8>> {
    let mtime = epoch.and_then(|epoch| epoch.parse().ok()).unwrap_or(0);
    let mut entries: BTreeMap<Vec<&str>, Option<Vec<u8>>> =
        ARCHIVE_DIRS.iter().map(|dir| (dir.split('/').collect(), None)).collect();
    for path in STARTUP_FILES {
        let (_, file) = files.iter().find(|(held, _)| held == path).ok_or_else(|| {
            crate::Error::new(format!("the startup archive: no {path} among the system's files"))
        })?;
        let mut data = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
        if path.starts_with("system/commands/") {
            data = loaded_part(data, *path == STARTUP_PROGRAM)
                .map_err(|why| crate::Error::new(format!("{}: {why}", file.display())))?;
        }
        entries.insert(path.split('/').collect(), Some(data));
    }
    let names: Vec<Vec<&str>> = entries.keys().cloned().collect();
    for name in &names {
        for end in 1..name.len() {
            entries.entry(name[..end].to_vec()).or_insert(None);
        }
    }
    let mut writer = radix_bootfs::write::Writer::new();
    // In path order, a directory before what is in it, as the archive's
    // reader wants.
    for (name, data) in &entries {
        let path = name.join("/");
        let mode = if path.starts_with("system/resources/") { 0o644 } else { 0o755 };
        let written = match data {
            Some(data) if path == STARTUP_PROGRAM => writer.file(&path, mode, mtime, data),
            Some(data) => {
                let packed = system_release::rescue::packed(data)
                    .map_err(|why| crate::Error::new(format!("packing /{path}: {why}")))?;
                writer.packed(&path, mode, mtime, &packed)
            }
            None => writer.directory(&path, 0o755, mtime),
        };
        written.map_err(|err| crate::Error::new(format!("the startup archive: {path}: {err}")))?;
    }
    Ok(writer.finish())
}

/// The program `elf` without what no segment of it loads: its symbol table
/// and its sections' headers, which are at its end, a quarter of Spark. The
/// kernel starts a program by its segments alone, and whoever wants Spark's
/// names reads them in `/system/commands/spark` on the system's root, which
/// keeps them.
///
/// The kernel loads the `first` program itself, and reads the others as
/// `exec` does, which takes what the first may not have: thread-local
/// storage, which Rust's library and the C library set up. None may name an
/// interpreter, as the archive holds no dynamic linker.
///
/// # Errors
///
/// If the kernel would not take `elf`, whole or cut.
fn loaded_part(mut elf: Vec<u8>, first: bool) -> std::result::Result<Vec<u8>, String> {
    /// Where a 64-bit ELF file's header has `e_shoff`, and the two bytes
    /// each of `e_shentsize`, `e_shnum` and `e_shstrndx`.
    const SECTIONS_AT: std::ops::Range<usize> = 0x28..0x30;
    const SECTIONS_NUMBERS: std::ops::Range<usize> = 0x3a..0x40;
    let image_of = |elf: &[u8]| {
        let image = if first {
            radix_elf::read(elf)
        } else {
            radix_elf::read_program(elf, elf.len() as u64).and_then(|program| {
                match program.interpreter {
                    Some(_) => Err(radix_elf::ElfError::Dynamic),
                    None => Ok(program.image),
                }
            })
        };
        image.map_err(|err| format!("not a program the kernel starts: {err}"))
    };
    let image = image_of(&elf)?;
    let end = image.segments().map(|segment| segment.offset + segment.filesz).max();
    elf.truncate(usize::try_from(end.unwrap_or(0)).unwrap_or(usize::MAX));
    elf[SECTIONS_AT].fill(0);
    elf[SECTIONS_NUMBERS].fill(0);
    image_of(&elf)?;
    Ok(elf)
}

/// Whether the file at `path` has an execute bit set.
fn is_executable(path: &Path) -> Result<bool> {
    use std::os::unix::fs::PermissionsExt as _;
    let meta = std::fs::metadata(path).context(|| format!("reading {}", path.display()))?;
    Ok(meta.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// The fonts DukUI's text tests use, as the image would hold them.
    fn test_fonts() -> Vec<(String, PathBuf)> {
        let testdata = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../userspace/programs/dukui/dukui-text/testdata");
        [
            ("jetbrains-mono/JetBrainsMono-Subset.ttf", "JetBrainsMono-Subset.ttf"),
            ("noto-sans-arabic/NotoSansArabic-Subset.ttf", "NotoSansArabic-Subset.ttf"),
        ]
        .map(|(inside, file)| (format!("{FONTS_DIR}/{inside}"), testdata.join(file)))
        .into()
    }

    #[test]
    fn a_program_with_a_window_of_the_developers_system_is_tested_apart() {
        let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs");
        let read = |folder: &Path| -> toml::Table {
            toml::from_str(&std::fs::read_to_string(folder.join("Cargo.toml")).unwrap()).unwrap()
        };
        let asks = |dependencies: Option<&toml::Value>| {
            let dukui = dependencies.and_then(|all| all.get("dukui")?.get("features")?.as_array());
            dukui.is_some_and(|features| features.iter().any(|one| one.as_str() == Some("window")))
        };
        let workspace = read(&programs);
        let members = workspace["workspace"]["members"].as_array().unwrap();
        let mut with_a_window = Vec::new();
        for member in members {
            let manifest = read(&programs.join(member.as_str().unwrap()));
            let mut systems =
                manifest.get("target").and_then(toml::Value::as_table).into_iter().flatten();
            if asks(manifest.get("dependencies"))
                || systems.any(|(_, system)| asks(system.get("dependencies")))
            {
                with_a_window.push(manifest["package"]["name"].as_str().unwrap().to_owned());
            }
        }
        with_a_window.sort();
        assert_eq!(with_a_window, HOST_TESTED_APART);
        assert!(HOST_TESTED_APART.iter().all(|name| !HOST_TESTED.contains(name)));
    }

    #[test]
    fn the_font_index_lists_the_image_s_fonts_and_the_reader_reads_it() {
        let index = font_index::Index::read(&font_index_bytes(&test_fonts()).unwrap()).unwrap();
        let faces: Vec<_> =
            index.faces().iter().map(|face| (face.family.as_str(), &face.file)).collect();
        assert_eq!(
            faces,
            [
                ("JetBrains Mono", &PathBuf::from("jetbrains-mono/JetBrainsMono-Subset.ttf")),
                ("Noto Sans Arabic", &PathBuf::from("noto-sans-arabic/NotoSansArabic-Subset.ttf")),
            ]
        );
        assert!(index.faces()[0].monospace && !index.faces()[1].monospace);
        assert!(index.faces()[1].scripts.contains(b"Arab"));
    }

    #[test]
    fn a_folder_of_fonts_has_the_index_the_system_has_of_them() {
        let (ctx, _) = std_tree("font-index-folder");
        for (place, font) in test_fonts() {
            let copy = ctx.root.join(place);
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::copy(font, copy).unwrap();
        }
        let index = font_index_of(&ctx.root.join(FONTS_DIR)).unwrap();
        assert_eq!(index, font_index_bytes(&test_fonts()).unwrap());
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_font_index_leaves_out_what_the_image_does_not_hold_as_a_font() {
        let mut files = test_fonts();
        let notice = files[0].1.with_file_name("not-read.txt");
        files.push((format!("{FONTS_DIR}/noto-sans/OFL.txt"), notice.clone()));
        files.push((format!("{FONTS_DIR}/index"), notice.clone()));
        files.push(("system/resources/icons/a.ttf".to_string(), notice));
        let once = font_index_bytes(&test_fonts()).unwrap();
        assert_eq!(font_index_bytes(&files).unwrap(), once, "the same fonts give the same bytes");
    }

    #[test]
    fn the_font_index_refuses_a_font_that_is_no_font() {
        let (ctx, _) = std_tree("font-index-damaged");
        let broken = ctx.root.join("broken.ttf");
        std::fs::create_dir_all(&ctx.root).unwrap();
        std::fs::write(&broken, "not a font").unwrap();
        let files = vec![(format!("{FONTS_DIR}/broken/broken.ttf"), broken)];
        let said = font_index_bytes(&files).unwrap_err().to_string();
        assert!(said.contains("broken/broken.ttf"), "{said}");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_font_index_is_written_into_the_sysroot_beside_the_fonts() {
        let (ctx, _) = std_tree("font-index-install");
        let (path, installed) = install_font_index(&ctx, &test_fonts()).unwrap();
        assert_eq!(format!("/{path}"), font_index::PATH);
        assert_eq!(installed, ctx.out.join("sysroot/system/resources/fonts/index"));
        let index = font_index::Index::read(&std::fs::read(&installed).unwrap()).unwrap();
        assert_eq!(index.faces().len(), 2);
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    /// An empty checkout named for the test `name`, and its toolchain.
    fn std_tree(name: &str) -> (Ctx, ports::Toolchain) {
        let root = std::env::temp_dir().join(format!("ob-std-{name}-{}", std::process::id()));
        // Only a run that stopped part way leaves a tree here.
        let _ = std::fs::remove_dir_all(&root);
        let ctx = Ctx {
            root: root.clone(),
            out: root.join("out"),
            target: root.join("target"),
            config: crate::config::Config::default(),
            verbose: false,
        };
        std::fs::create_dir_all(ctx.out.join("sysroot/system/libraries")).unwrap();
        let toolchain = ports::Toolchain::bare(ctx.out.join("toolchain"));
        (ctx, toolchain)
    }

    /// Rust's standard library for Radix, as the rust-std port installs
    /// it: one library, of `bytes`.
    fn put_std(toolchain: &ports::Toolchain, bytes: &str) {
        let lib = toolchain.rust().join("lib/rustlib").join(STD_TARGET_NAME).join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("libcore-0123456789abcdef.rlib"), bytes).unwrap();
    }

    /// A program built against the standard library, as Cargo leaves it.
    fn build_program(ctx: &Ctx) -> PathBuf {
        let program = ctx.target.join("programs").join(STD_TARGET_NAME).join("release/nukesh");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "program").unwrap();
        program
    }

    /// The module's tests are C (pkcs11/tests/unit.c): the host's compiler
    /// builds them with the sanitizers, and they run against a keysd of
    /// their own.
    #[test]
    fn the_pkcs11_module_passes_its_own_tests() {
        let cc = process::find_program("cc").expect("a C compiler of the host");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sources = root.join(PKCS11_SOURCES);
        let folder = std::env::temp_dir().join(format!("ob-pkcs11-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let built = Command::new(cc)
            .args(["-std=c11", "-D_GNU_SOURCE", "-O1", "-g", "-Wall", "-Wextra", "-Werror"])
            .args(["-fsanitize=address,undefined", "-fno-sanitize-recover=all", "-pthread"])
            // A short name in the folder it runs in: a socket's path has room
            // for 107 bytes.
            .arg("-DKEYSD_SOCKET=\"unit.sock\"")
            .args(c_sources(&sources).unwrap())
            .arg(sources.join("tests/unit.c"))
            .arg("-o")
            .arg(folder.join("unit"))
            .status()
            .unwrap();
        assert!(built.success(), "unit.c does not build");
        let ran = Command::new(folder.join("unit")).current_dir(&folder).output().unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success(), "{said}{}", String::from_utf8_lossy(&ran.stderr));
    }

    #[test]
    fn programs_are_built_afresh_when_the_standard_library_is() {
        let (ctx, toolchain) = std_tree("rebuilt");
        put_std(&toolchain, "first build");
        forget_stale_programs(&ctx, &toolchain).unwrap();
        let program = build_program(&ctx);
        forget_stale_programs(&ctx, &toolchain).unwrap();
        assert!(program.exists(), "the same library forgot the programs built against it");
        // The same recipe, built again after `ob clean`: the same names and
        // the same length, but other bytes.
        put_std(&toolchain, "other build");
        forget_stale_programs(&ctx, &toolchain).unwrap();
        let _ = std::fs::remove_dir_all(&ctx.root);
        assert!(!program.exists(), "kept programs built against another library");
    }

    #[test]
    fn programs_are_built_afresh_when_a_port_s_static_library_changes() {
        let (ctx, toolchain) = std_tree("port");
        put_std(&toolchain, "std");
        let libraries = ctx.out.join("sysroot/system/libraries");
        std::fs::write(libraries.join("libsqlite3.a"), "3.54.1").unwrap();
        forget_stale_programs(&ctx, &toolchain).unwrap();
        let program = build_program(&ctx);
        // What no program links into itself: a build of the system writes it.
        std::fs::write(libraries.join("os-release"), "VERSION=1.0.0").unwrap();
        forget_stale_programs(&ctx, &toolchain).unwrap();
        assert!(program.exists(), "a file that is no static library forgot the programs");
        std::fs::write(libraries.join("libsqlite3.a"), "3.55.0").unwrap();
        forget_stale_programs(&ctx, &toolchain).unwrap();
        let _ = std::fs::remove_dir_all(&ctx.root);
        assert!(!program.exists(), "kept programs that hold a port's old library");
    }

    #[test]
    fn a_standard_library_of_no_libraries_is_an_error() {
        let (ctx, toolchain) = std_tree("empty");
        let lib = toolchain.rust().join("lib/rustlib").join(STD_TARGET_NAME).join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let err = forget_stale_programs(&ctx, &toolchain).unwrap_err().to_string();
        let _ = std::fs::remove_dir_all(&ctx.root);
        assert!(err.contains("holds no libraries"), "{err}");
    }

    /// The tools systools starts itself, from its own program, and never
    /// by a name in /system/commands: cert's responder of HTTP-01 (ADR
    /// 0513).
    const STARTED_BY_SYSTOOLS: [&str; 1] = ["acme-answer"];

    /// Every tool in systools' table has a link in /system/commands, so a
    /// new one is in the image; a tool left out is not found at boot.
    #[test]
    fn each_systools_tool_has_its_command() {
        let library = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../userspace/programs/systools/src/lib.rs");
        let text = std::fs::read_to_string(&library).unwrap();
        let start = text.find("const TOOLS: &[(&str, Tool)] = &[").expect("systools' table");
        let table = &text[start..start + text[start..].find("\n];").expect("the table's end")];
        let tools: Vec<&str> = table
            .lines()
            .filter_map(|line| line.trim().strip_prefix("(\"")?.split('"').next())
            .collect();
        assert!(tools.len() > 100, "read {} tools", tools.len());
        let missing: Vec<&str> = tools
            .into_iter()
            .filter(|tool| !STARTED_BY_SYSTOOLS.contains(tool))
            .filter(|tool| {
                !STD_LINKS.contains(&(format!("system/commands/{tool}").as_str(), "systools"))
            })
            .collect();
        assert!(missing.is_empty(), "add these to STD_LINKS: {missing:?}");
    }

    /// bundled refuses to install a bundle that adds a command by the name
    /// of one of the system's, so the catalog holds none.
    #[test]
    fn no_bundle_of_the_catalog_adds_a_command_the_system_has() {
        const COMMANDS: &str = "system/commands/";
        let ports = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports");
        let mut system: BTreeSet<String> = STD_ARCHIVE
            .iter()
            .chain(STD_LINKS)
            .filter_map(|(path, _)| path.strip_prefix(COMMANDS))
            .map(str::to_string)
            .collect();
        let mut added = Vec::new();
        for folder in std::fs::read_dir(ports).unwrap() {
            let recipe = folder.unwrap().path().join("recipe.toml");
            let Ok(text) = std::fs::read_to_string(&recipe) else { continue };
            let recipe: crate::ports::Recipe = toml::from_str(&text).unwrap();
            let image = recipe.image.iter().filter_map(|path| path.strip_prefix(COMMANDS));
            system.extend(image.map(str::to_string));
            if let Some(bundle) = &recipe.bundle {
                let names = bundle.commands.iter().chain(bundle.aliases.keys());
                added.extend(names.map(|name| (name.clone(), recipe.name.clone())));
            }
        }
        assert!(system.contains("bash") && added.len() > 100, "{} commands", added.len());
        added.retain(|(name, _)| system.contains(name));
        assert!(added.is_empty(), "the system has these commands of ports' bundles: {added:?}");
    }

    #[test]
    fn programs_on_std_link_the_sysroots_sqlite() {
        let env = sqlite_env(Path::new("/build/out/sysroot"));
        assert_eq!(
            env,
            [
                ("SQLITE3_LIB_DIR", PathBuf::from("/build/out/sysroot/system/libraries")),
                ("SQLITE3_INCLUDE_DIR", PathBuf::from("/build/out/sysroot/system/include")),
                ("SQLITE3_STATIC", PathBuf::from("1")),
                ("SQLITE3_NO_PKG_CONFIG", PathBuf::from("1")),
            ]
        );
        assert!(STD_ARCHIVE.contains(&("system/tests/posix/sqlite-test", "sqlite-test")));
    }

    /// What Cargo says a program for Radix takes, and one for the
    /// developer's computer, whose window has a calloop of its own.
    #[test]
    fn a_crate_the_ports_patch_must_not_come_from_crates_io() {
        let patched = [("calloop", "0.14.5"), ("nix", "0.30.1"), ("nix", "0.31.3")]
            .map(|(name, version)| (name.to_string(), version.to_string()));
        let read = |tree: &str| -> Vec<TreeEntry> {
            let taken: Vec<TreeEntry> = tree.lines().filter_map(parse_tree_line).collect();
            assert_eq!(taken.len(), tree.lines().count(), "{tree}");
            taken
        };
        let radix = read(
            "windowd v1.0.0 (/dukovo/userspace/programs/windowd)|Apache-2.0 OR MIT\n\
             calloop v0.14.5 (/dukovo/userspace/programs/.radix-rust/crates/calloop-0.14.5)|MIT\n\
             polling v3.11.0|Apache-2.0 OR MIT\n\
             polling v3.11.0|Apache-2.0 OR MIT (*)",
        );
        assert_eq!(unpatched(&radix, &patched), None);
        let computer = read("winit v0.30.13|Apache-2.0\ncalloop v0.13.0|MIT (*)");
        let (taken, versions) = unpatched(&computer, &patched).unwrap();
        assert_eq!((taken.name.as_str(), taken.version.as_str()), ("calloop", "0.13.0"));
        assert_eq!(versions, ["0.14.5"]);
        let nix = read("nix v0.29.0|MIT");
        assert_eq!(unpatched(&nix, &patched).unwrap().1, ["0.30.1", "0.31.3"]);
    }

    #[test]
    fn the_lab_feature_is_on_the_command_line_of_a_lab_build_alone() {
        let people = std_build_args(Profile::Debug, false);
        assert!(!people.contains(&"--features"), "{people:?}");
        assert!(!people.iter().any(|a| a.contains("lab")), "{people:?}");
        let lab = std_build_args(Profile::Debug, true);
        let at = lab.iter().position(|a| *a == "--features");
        assert_eq!(at.map(|i| lab[i + 1]), Some("systools/lab"), "{lab:?}");
        assert_eq!(lab.iter().filter(|a| a.contains("lab")).count(), 1, "{lab:?}");
        // The feature's package is one of those Cargo builds, or it refuses.
        let packages: Vec<&str> = lab.windows(2).filter(|w| w[0] == "-p").map(|w| w[1]).collect();
        assert_eq!(packages.len(), STD_ARCHIVE.len());
        assert!(packages.contains(&LAB_FEATURE.split('/').next().unwrap()));
        // Nothing else changes: the same packages, in the same order.
        let without: Vec<&str> =
            lab.iter().copied().filter(|a| *a != "--features" && *a != LAB_FEATURE).collect();
        assert_eq!(without, people);
    }

    #[test]
    fn an_archive_for_people_has_the_folders_of_the_tests_and_nothing_in_them() {
        let folder = std::env::temp_dir().join(format!("ob-archive-people-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("program");
        std::fs::write(&program, "a program").unwrap();
        let mut files: Vec<(String, PathBuf)> =
            ["system/commands/atlas", "system/tests/hello", "system/tests/posix/bench"]
                .map(|path| (path.to_string(), program.clone()))
                .into();
        let empty = leave_out_tests(&mut files);
        let bytes = write_archive(&files, &empty, None).unwrap();
        let archive = radix_bootfs::open(&bytes).unwrap();
        let below = |folder: &str| -> Vec<String> {
            let paths = archive.entries().map(|entry| entry.path().to_string());
            paths.filter(|path| path.trim_start_matches('/').starts_with(folder)).collect()
        };
        assert_eq!(below("system/commands").len(), 2);
        assert_eq!(below(TESTS_DIR), ["system/tests", "system/tests/posix"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_archive_over_its_budget_names_its_largest_files() {
        let folder = std::env::temp_dir().join(format!("ob-archive-budget-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, kib: usize| {
            let path = folder.join(name);
            std::fs::write(&path, vec![0; kib << 10]).unwrap();
            (format!("system/commands/{name}"), path)
        };
        let files = [file("small", 1), file("large", 3), file("middle", 2)];
        assert!(check_archive_size(&files, 1 << 20, 1 << 20).is_ok());
        let error = check_archive_size(&files, (1 << 20) + 1, 1 << 20).unwrap_err();
        assert!(error.message.contains("takes 2 MiB, over its budget of 1 MiB"), "{error}");
        let hint = error.hint.unwrap();
        let at = |name: &str| hint.find(name).unwrap_or_else(|| panic!("{name}: {hint}"));
        assert!(at("large (3 KiB)") < at("middle (2 KiB)") && at("middle") < at("small (1 KiB)"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_release_adds_its_flag_to_either_build() {
        for lab in [false, true] {
            let debug = std_build_args(Profile::Debug, lab);
            let release = std_build_args(Profile::Release, lab);
            assert!(!debug.contains(&"--release"), "{debug:?}");
            assert_eq!(release.last(), Some(&"--release"), "{release:?}");
            // Built by itself, for size.
            let at = debug.iter().position(|a| *a == UNLOCK_ROOT).expect("unlock-root is built");
            let others = [&debug[..at - 1], &debug[at + 1..]].concat();
            assert_eq!(release[..release.len() - 1], others, "{lab}");
        }
    }

    /// A wrong name is found only once the kernel and the ports are built.
    #[test]
    fn every_program_of_the_boot_archive_is_a_package_whose_program_has_its_name() {
        let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs");
        let manifest = |folder: &str| -> toml::Value {
            toml::from_str(&std::fs::read_to_string(programs.join(folder)).unwrap()).unwrap()
        };
        let workspace = manifest("Cargo.toml");
        let mut built = Vec::new();
        for member in workspace["workspace"]["members"].as_array().unwrap() {
            let package = manifest(&format!("{}/Cargo.toml", member.as_str().unwrap()));
            let name = package["package"]["name"].as_str().unwrap().to_string();
            let bins = package.get("bin").and_then(toml::Value::as_array);
            // Without a `[[bin]]`, the program has the package's name.
            if bins.is_none_or(|bins| bins.iter().any(|bin| bin["name"].as_str() == Some(&name))) {
                built.push(name);
            }
        }
        for (path, package) in STD_ARCHIVE {
            assert!(built.iter().any(|name| name == package), "{path}: no program {package}");
        }
    }

    /// Cargo for Radix gives the programs' build each crate the ports
    /// patch whose name their Cargo.lock holds (`Toolchain::write`), and
    /// Cargo writes a patch the build does not use into Cargo.lock as
    /// `[[patch.unused]]`. A lock that differs from that changes in every
    /// build, and the build CI saves for pull requests then describes no
    /// commit (ADR 0928): getrandom 0.3.4, patched for the wheels, did.
    #[test]
    fn the_programs_cargo_lock_holds_every_patch_cargo_for_radix_gives_them() {
        let lock: toml::Value =
            toml::from_str(include_str!("../../../userspace/programs/Cargo.lock")).unwrap();
        let entries = |list: Option<&toml::Value>| -> Vec<(String, String, bool)> {
            let list = list.and_then(toml::Value::as_array).cloned().unwrap_or_default();
            list.iter()
                .map(|entry| {
                    let field = |key: &str| entry.get(key).and_then(toml::Value::as_str);
                    let name = field("name").unwrap().to_string();
                    (name, field("version").unwrap().to_string(), field("source").is_some())
                })
                .collect()
        };
        let packages = entries(lock.get("package"));
        let unused = entries(lock.get("patch").and_then(|patch| patch.get("unused")));
        let mut patched = Vec::new();
        for text in [
            include_str!("../../../ports/rust-crates/recipe.toml"),
            include_str!("../../../ports/rust-std/recipe.toml"),
        ] {
            let recipe: ports::Recipe = toml::from_str(text).unwrap();
            patched.extend(recipe.crates.into_iter().map(|c| (c.name, c.version)));
        }
        let named = |name: &str| packages.iter().chain(&unused).any(|(n, _, _)| n == name);
        for (name, version) in &patched {
            if !named(name) {
                continue;
            }
            let used =
                packages.iter().any(|(n, v, registry)| (n, v) == (name, version) && !registry);
            let listed = unused.iter().any(|(n, v, _)| (n, v) == (name, version));
            assert!(
                used != listed,
                "userspace/programs/Cargo.lock must either use {name} {version}, which the ports \
                 patch, or list it under [[patch.unused]], not both or neither"
            );
        }
        for (name, version, _) in &unused {
            assert!(
                patched.iter().any(|(n, v)| (n, v) == (name, version)),
                "userspace/programs/Cargo.lock lists {name} {version} under [[patch.unused]], \
                 which no port patches"
            );
        }
        // Cargo takes one of two versions that could stand for each other. A
        // lock put together from two others may hold both, the patched one
        // and the newest, and then builds nowhere but on a host.
        let mut kept = BTreeMap::new();
        for (name, version, _) in &packages {
            let numbers: Vec<&str> = version.split('.').collect();
            let first = numbers.iter().position(|number| *number != "0").unwrap_or(2);
            let other = kept.insert((name, numbers[..=first.min(2)].join(".")), version);
            assert_eq!(other, None, "userspace/programs/Cargo.lock has {name} {version} as well");
        }
    }

    /// The names of the packages each program of this workspace needs, by
    /// the program's name, as the lock file `text` has them. A package that
    /// comes from elsewhere has a `source`, and one the ports patch has the
    /// version of the crate it stands for.
    fn needs_of_the_programs(text: &str) -> BTreeMap<String, BTreeSet<String>> {
        let lock: toml::Value = toml::from_str(text).unwrap();
        let ours = env!("CARGO_PKG_VERSION");
        let packages = lock["package"].as_array().unwrap().iter();
        packages
            .filter(|package| {
                package.get("source").is_none() && package["version"].as_str() == Some(ours)
            })
            .map(|package| {
                let needs = package.get("dependencies").and_then(toml::Value::as_array);
                // `name`, or `name version` where there are several.
                let name = |need: &toml::Value| {
                    need.as_str().unwrap().split(' ').next().unwrap().to_string()
                };
                let needs = needs.into_iter().flatten().map(name).collect();
                (package["name"].as_str().unwrap().to_string(), needs)
            })
            .collect()
    }

    #[test]
    fn an_app_links_no_tls_for_the_pictures_from_the_web() {
        for lock in [
            include_str!("../../../userspace/programs/Cargo.lock"),
            include_str!("../../../userspace/programs/host/Cargo.lock"),
        ] {
            let needs = needs_of_the_programs(lock);
            let mut reached = BTreeSet::new();
            let mut left = vec!["dukui".to_owned()];
            while let Some(name) = left.pop() {
                if reached.insert(name.clone()) {
                    left.extend(needs.get(&name).into_iter().flatten().cloned());
                }
            }
            assert!(reached.contains("file-inside"), "the walk is broken: {reached:?}");
            assert!(!reached.contains("ring") && !reached.contains("rustls"), "{reached:?}");
        }
    }

    /// The programs have a lock file for Radix and one for the host's tests
    /// ([`HOST_LOCK`]). A dependency added while testing on the host is
    /// written to the second alone, and the image's build, which is
    /// `--locked`, stops at the first.
    #[test]
    fn both_lock_files_have_the_same_needs_of_each_program() {
        let radix = needs_of_the_programs(include_str!("../../../userspace/programs/Cargo.lock"));
        let host =
            needs_of_the_programs(include_str!("../../../userspace/programs/host/Cargo.lock"));
        assert!(radix.len() > 100, "{} programs are too few", radix.len());
        for (program, needs) in &host {
            assert_eq!(
                radix.get(program),
                Some(needs),
                "userspace/programs/Cargo.lock (left) has other needs of {program} than \
                 userspace/programs/host/Cargo.lock"
            );
        }
        assert_eq!(radix.len(), host.len());
    }

    #[test]
    fn systools_has_the_feature_the_lab_build_turns_on() {
        let (package, feature) = LAB_FEATURE.split_once('/').unwrap();
        let path =
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../userspace/programs/systools/Cargo.toml");
        let manifest = std::fs::read_to_string(path).unwrap();
        assert_eq!(package, "systools");
        let features = manifest.split("\n[features]\n").nth(1).expect("a [features] table");
        let table = features.split("\n[").next().unwrap();
        assert!(
            table.lines().any(|line| line.trim_start().starts_with(&format!("{feature} = "))),
            "{table}"
        );
    }

    #[test]
    fn the_archive_holds_the_programs_under_their_directories() {
        let dir = std::env::temp_dir().join(format!("ob-archive-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut files = Vec::new();
        for (path, package) in ARCHIVE {
            std::fs::write(dir.join(package), format!("the {package} program")).unwrap();
            std::fs::set_permissions(dir.join(package), Permissions::from_mode(0o755)).unwrap();
            files.push((path.to_string(), dir.join(package)));
        }
        std::fs::write(dir.join("hosts"), "127.0.0.1 localhost\n").unwrap();
        std::fs::set_permissions(dir.join("hosts"), Permissions::from_mode(0o644)).unwrap();
        files.push(("system/settings/hosts".to_string(), dir.join("hosts")));
        std::os::unix::fs::symlink("spark", dir.join("init")).unwrap();
        files.push(("system/commands/init".to_string(), dir.join("init")));
        let bytes = write_archive(&files, &BTreeSet::new(), Some("1700000000".into())).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let archive = radix_bootfs::open(&bytes).unwrap();
        let paths: Vec<String> = archive.entries().map(|e| e.path().to_string()).collect();
        assert_eq!(
            paths,
            [
                "system",
                "system/.hidden",
                "system/bin",
                "system/boot",
                "system/commands",
                "system/commands/init",
                "system/commands/spark",
                "system/lib",
                "system/live",
                "system/resources",
                "system/resources/default-settings",
                "system/resources/default-settings/localtime",
                "system/resources/default-settings/os-release",
                "system/resources/default-settings/resolv.conf",
                "system/resources/default-settings/ssl",
                "system/resources/default-settings/ssl/cert.pem",
                "system/resources/default-settings/ssl/certs",
                "system/resources/default-settings/ssl/certs/ca-certificates.crt",
                "system/settings",
                "system/settings/hosts",
                "system/share",
                "system/state",
                "system/tests",
                "system/tests/hello",
                "system/tests/sockets",
                "system/tests/storage"
            ]
        );
        let spark = archive.find("/system/commands/spark").unwrap();
        assert_eq!(spark.data, b"the spark program");
        assert_eq!((spark.mode, spark.mtime), (0o755, 1_700_000_000));
        assert_eq!(archive.find("/system/settings/hosts").unwrap().mode, 0o644);
        let init = archive.find("/system/commands/init").unwrap();
        assert_eq!((init.kind, init.data), (radix_bootfs::Kind::Symlink, &b"spark"[..]));
        let bin = archive.find("/system/bin").unwrap();
        assert_eq!((bin.kind, bin.data), (radix_bootfs::Kind::Symlink, &b"commands"[..]));
        let resolv = archive.find("/system/resources/default-settings/resolv.conf").unwrap();
        let stub = &b"/system/live/resolved/resolv.conf"[..];
        assert_eq!((resolv.kind, resolv.data), (radix_bootfs::Kind::Symlink, stub));
        let os_release = archive.find("/system/resources/default-settings/os-release").unwrap();
        let usr_lib = &b"/usr/lib/os-release"[..];
        assert_eq!((os_release.kind, os_release.data), (radix_bootfs::Kind::Symlink, usr_lib));
        let localtime = archive.find("/system/resources/default-settings/localtime").unwrap();
        let utc = &b"/system/resources/zoneinfo/UTC"[..];
        assert_eq!((localtime.kind, localtime.data), (radix_bootfs::Kind::Symlink, utc));
        for name in ["ssl/cert.pem", "ssl/certs/ca-certificates.crt"] {
            let link = archive.find(&format!("/system/resources/default-settings/{name}")).unwrap();
            let roots = CERTIFICATES.as_bytes();
            assert_eq!((link.kind, link.data), (radix_bootfs::Kind::Symlink, roots), "{name}");
        }
        let hidden = archive.find("/system/.hidden").unwrap();
        assert_eq!((hidden.mode, hidden.data), (0o644, &b"bin\nlib\nshare\n"[..]));
        assert_eq!(
            write_archive(&files, &BTreeSet::new(), None).ok(),
            None,
            "the programs are gone"
        );
        let under_a_link = [("system/bin/ls".to_string(), dir.join("ls"))];
        assert!(
            write_archive(&under_a_link, &BTreeSet::new(), None).is_err(),
            "a file under /system/bin"
        );
    }

    #[test]
    fn the_consoles_pages_are_installed_with_a_manifest_and_without_their_tests() {
        let root = std::env::temp_dir().join(format!("ob-admin-test-{}", std::process::id()));
        let pages = root.join(ADMIN);
        std::fs::create_dir_all(pages.join("css")).unwrap();
        std::fs::create_dir_all(pages.join("tests")).unwrap();
        std::fs::write(pages.join("index.html"), "<html>").unwrap();
        std::fs::write(pages.join("app.js"), "console.log(1)").unwrap();
        std::fs::write(pages.join("css/console.css"), "body{}").unwrap();
        std::fs::write(pages.join("tests/app.test.mjs"), "a test").unwrap();
        let errors = root.join(ERROR_PAGES);
        std::fs::create_dir_all(&errors).unwrap();
        for (name, text) in ERROR_FIXTURE {
            std::fs::write(errors.join(name), text).unwrap();
        }
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let other = PathBuf::from("a file that is not a page");
        let mut files = vec![("system/commands/spark".to_string(), other.clone())];
        let installed = install_admin(&ctx, &mut files);
        let placed: Vec<&str> = files.iter().map(|(place, _)| place.as_str()).collect();
        let sysroot = root.join("out/sysroot").join(ADMIN_DIR);
        let manifest = std::fs::read_to_string(sysroot.join("manifest.txt"));
        let left_out = sysroot.join(ADMIN_TESTS).exists();
        let index = std::fs::read_to_string(sysroot.join("help/errors/index.json"));
        let copied = std::fs::read_to_string(sysroot.join("help/errors/ADM-101.md"));
        let readme_copied = sysroot.join("help/errors/README.md").exists();
        let notes_copied = sysroot.join("help/errors/notes.md").exists();
        std::fs::remove_dir_all(&root).unwrap();
        installed.unwrap();
        assert_eq!(
            placed,
            [
                "system/commands/spark",
                "system/resources/admin/app.js",
                "system/resources/admin/css/console.css",
                "system/resources/admin/index.html",
                "system/resources/admin/help/errors/ADM-101.md",
                "system/resources/admin/help/errors/UPD-101.md",
                "system/resources/admin/help/errors/index.json",
                "system/resources/admin/manifest.txt",
            ]
        );
        assert!(!left_out, "the tests folder is not installed");
        // The error pages are copied as they are, the README and a file
        // that is no page are not, and the index lists each page.
        assert_eq!(copied.unwrap(), ERROR_FIXTURE[1].1);
        assert!(!readme_copied && !notes_copied);
        assert_eq!(
            index.unwrap(),
            "[{\"id\":\"ADM-101\",\"title\":\"The name or the password is wrong\",\
             \"area\":\"The web console, Dukovo Admin\"},\
             {\"id\":\"UPD-101\",\"title\":\"The update does not fit: free space\",\
             \"area\":\"Updates of the system\"}]\n"
        );
        // The sums are `sha256sum`'s, for the files' contents; the line of
        // a file in a folder names its path inside the pages' folder, and the
        // manifest lists the error pages and their index, and does not list
        // itself or files that are not pages.
        assert_eq!(
            manifest.unwrap(),
            "0a286891c11c056e1ab5bfc25bf5d6b2f5b06d38eac10944f678fd8a2e70c393  app.js\n\
             7c98040a541657584690ae2a1cc3b42a8b53b159cc60c5d3abbfecbaeac6c94a  css/console.css\n\
             352ef3b530c670a4dd3483bd9589d50c82593ec34a66fa886984754df3d2ea43  help/errors/ADM-101.md\n\
             f73461180c58f3179e5c504a880f3b4540e7dc542c5c112d1fa487d96555def7  help/errors/UPD-101.md\n\
             80a9bb19e975d1c0922a597ecf9aeadbedb678e76ce8344aa1cee074c28718ef  help/errors/index.json\n\
             b7d082ee12e91b756ea22e8513b8594eebcf5d39fab813da3cb55794dc888ad7  index.html\n"
        );
        assert_eq!(files[0].1, other);
    }

    /// The files of a `docs/errors` for the tests: a README with the table
    /// of areas, two pages, and a file that is no page.
    const ERROR_FIXTURE: [(&str, &str); 4] = [
        (
            "README.md",
            "# Error pages\n\n| Letters | Area | Since |\n| --- | --- | --- |\n\
             | `ADM` | The web console, Dukovo Admin: its sign-in | 0.16.0 |\n\
             | `UPD` | Updates of the system | 0.15.0 |\n",
        ),
        ("ADM-101.md", "# ADM-101: The name or the password is wrong\n\nWhat it means.\n"),
        ("UPD-101.md", "# UPD-101: The update does not fit: free space\n\nWhat it means.\n"),
        ("notes.md", "# Notes\n"),
    ];

    /// A context whose root holds `docs/errors` of `files`, in a folder of
    /// the test's own.
    fn errors_ctx(what: &str, files: &[(&str, &str)]) -> Ctx {
        let root = std::env::temp_dir().join(format!("ob-errors-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let errors = root.join(ERROR_PAGES);
        std::fs::create_dir_all(&errors).unwrap();
        for (name, text) in files {
            std::fs::write(errors.join(name), text).unwrap();
        }
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    #[test]
    fn an_error_is_named_by_its_letters_and_three_digits() {
        for id in ["ADM-101", "UPD-101", "FW-101", "ABCDE-999"] {
            assert!(is_error_id(id), "{id}");
        }
        for odd in [
            "README",
            "adm-101",
            "A-101",
            "ABCDEF-101",
            "ADM-10",
            "ADM-1011",
            "ADM-10a",
            "ADM",
            "-101",
            "",
        ] {
            assert!(!is_error_id(odd), "{odd}");
        }
    }

    #[test]
    fn the_areas_are_the_names_in_the_readmes_table_up_to_the_first_colon() {
        let areas = error_areas(ERROR_FIXTURE[0].1);
        assert_eq!(areas.len(), 2);
        assert_eq!(areas["ADM"], "The web console, Dukovo Admin");
        assert_eq!(areas["UPD"], "Updates of the system");
        // The header and the rule are no rows, and words that are not
        // capitals are not letters.
        let text = "| Letters | Area | Since |\n| --- | --- | --- |\n| `x` | no | 1 |\n\
                    | `NET` | Networking: the layers | 0.16.0 |\n| `HW` |\n";
        let areas = error_areas(text);
        assert_eq!(areas.keys().collect::<Vec<_>>(), ["NET"]);
        assert_eq!(areas["NET"], "Networking");
    }

    #[test]
    fn a_title_is_what_follows_the_id_in_the_first_heading() {
        let id = "ADM-105";
        let page = |text: &str| error_title(id, text);
        assert_eq!(
            page("# ADM-105: Too many tries: wait a moment\n\ntext"),
            Some("Too many tries: wait a moment".into())
        );
        assert_eq!(page("<!-- c -->\n\n# ADM-105:   Spaced  \n"), Some("Spaced".into()));
        assert_eq!(page("text\n# ADM-105: Later heading\n"), Some("Later heading".into()));
        for odd in [
            "",
            "# ADM-105\n",
            "# ADM-105:\n",
            "# ADM-105:  \n",
            "# ADM-106: Another\n",
            "## ADM-105: Second level\n",
            "ADM-105: no hash\n",
        ] {
            assert_eq!(page(odd), None, "{odd:?}");
        }
    }

    #[test]
    fn a_page_the_help_pages_cannot_list_stops_the_build() {
        let readme = ERROR_FIXTURE[0].1;
        let adm = ERROR_FIXTURE[1];
        // A page with no title.
        let ctx = errors_ctx("no-title", &[("README.md", readme), ("ADM-101.md", "# ADM-101\n")]);
        let said = install_error_pages(&ctx, &mut Vec::new()).unwrap_err().to_string();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert!(said.contains("ADM-101.md") && said.contains("# ADM-101: The title"), "{said}");
        // An area that the table does not have.
        let ctx = errors_ctx(
            "no-area",
            &[("README.md", readme), adm, ("XYZ-101.md", "# XYZ-101: A title\n")],
        );
        let said = install_error_pages(&ctx, &mut Vec::new()).unwrap_err().to_string();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert!(said.contains("XYZ-101.md") && said.contains("the letters XYZ"), "{said}");
        // No README, and no folder.
        let ctx = errors_ctx("no-readme", &[adm]);
        let said = install_error_pages(&ctx, &mut Vec::new()).unwrap_err().to_string();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert!(said.contains("README.md"), "{said}");
        let ctx = errors_ctx("no-folder", &[]);
        std::fs::remove_dir_all(ctx.root.join(ERROR_PAGES)).unwrap();
        let said = install_error_pages(&ctx, &mut Vec::new()).unwrap_err().to_string();
        std::fs::remove_dir_all(&ctx.root).unwrap();
        assert!(said.contains("reading "), "{said}");
    }

    /// The tree's own pages are what the build takes: each has a title and
    /// an area, so that `ob build` does not stop at one.
    #[test]
    fn every_error_page_of_the_tree_has_a_title_and_an_area_the_help_pages_can_list() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ctx = errors_ctx("tree", &[]);
        let ctx = Ctx { root, ..ctx };
        let mut files = Vec::new();
        let done = install_error_pages(&ctx, &mut files);
        let index = std::fs::read_to_string(
            ctx.out.join("sysroot").join(ERROR_PAGES_DIR).join("index.json"),
        );
        let _ = std::fs::remove_dir_all(ctx.out.parent().unwrap());
        done.unwrap();
        let index: Vec<serde_json::Value> = serde_json::from_str(&index.unwrap()).unwrap();
        // One page for each ID, and the index with them.
        assert_eq!(files.len(), index.len() + 1);
        assert!(index.len() > 70, "{}", index.len());
        let ids: Vec<&str> = index.iter().map(|page| page["id"].as_str().unwrap()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted);
        for page in &index {
            let id = page["id"].as_str().unwrap();
            assert!(is_error_id(id), "{id}");
            for key in ["title", "area"] {
                assert!(!page[key].as_str().unwrap().is_empty(), "{id} {key}");
            }
        }
        let adm = index.iter().find(|page| page["id"] == "ADM-129").unwrap();
        assert_eq!(adm["title"], "This server does not have that command yet");
        assert_eq!(adm["area"], "The web console, Dukovo Admin");
    }

    #[test]
    fn os_release_names_dukovo_and_its_version_in_the_files_grammar() {
        let text = os_release_text("0.15.0");
        let pairs: Vec<(&str, &str)> =
            text.lines().map(|line| line.split_once('=').expect("NAME=value")).collect();
        let get = |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        assert_eq!(get("ID"), Some("dukovo"));
        assert_eq!(get("NAME"), Some("\"Dukovo\""));
        assert_eq!(get("VERSION_ID"), Some("\"0.15.0\""));
        assert_eq!(get("VERSION"), Some("\"0.15.0\""));
        assert_eq!(get("PRETTY_NAME"), Some("\"Dukovo 0.15.0\""));
        for name in ["HOME_URL", "SUPPORT_URL", "BUG_REPORT_URL"] {
            assert!(get(name).is_some_and(|url| url.starts_with("\"https://")), "{name}");
        }
        for (name, value) in &pairs {
            let valid_name = name.starts_with(|c: char| c.is_ascii_uppercase())
                && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            assert!(valid_name, "{name} is not a variable name");
            let quoted = value.starts_with('"') && value.ends_with('"');
            assert!(quoted || !value.contains(' '), "{name}: a value with a space is quoted");
        }
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn the_release_carries_os_release_where_usr_lib_leads() {
        // /usr leads to /system and /system/lib to libraries.
        let lib = ARCHIVE_LINKS.iter().find(|(link, _)| *link == "system/lib").unwrap();
        assert_eq!(OS_RELEASE, format!("system/{}/os-release", lib.1));
        let link = DEFAULT_LINKS.iter().find(|(link, _)| link.ends_with("/os-release")).unwrap();
        assert_eq!(link.1, "/usr/lib/os-release");
    }

    /// An x86-64 program of one segment that holds its headers and `text`,
    /// and then what a linker puts at the end: the names and the headers of
    /// the sections, which nothing loads.
    fn program_with_names(text: &[u8]) -> (Vec<u8>, usize) {
        /// `PT_NULL`, which nobody reads.
        const UNUSED: u32 = 0;
        program_with_a_header(text, UNUSED)
    }

    /// The same, with a second program header of the type `kind` that
    /// covers `text`.
    fn program_with_a_header(text: &[u8], kind: u32) -> (Vec<u8>, usize) {
        const HEADERS: u64 = 64 + 2 * 56;
        const LINKED_AT: u64 = 0x40_0000;
        let loaded = HEADERS + text.len() as u64;
        let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
        elf.resize(16, 0);
        // An executable for x86-64, version 1.
        elf.extend([2, 0, 62, 0, 1, 0, 0, 0]);
        for number in [LINKED_AT + HEADERS, 64, loaded] {
            elf.extend(number.to_le_bytes());
        }
        // No flags; the sizes and numbers of the headers.
        elf.extend([0; 4]);
        for number in [64_u16, 56, 2, 64, 5, 4] {
            elf.extend(number.to_le_bytes());
        }
        // A segment to load, which can be read and run.
        elf.extend([1, 0, 0, 0, 5, 0, 0, 0]);
        for number in [0, LINKED_AT, LINKED_AT, loaded, loaded, 0x1000] {
            elf.extend(number.to_le_bytes());
        }
        elf.extend(kind.to_le_bytes());
        elf.extend([4, 0, 0, 0]);
        let (at, size) = (LINKED_AT + HEADERS, text.len() as u64);
        for number in [HEADERS, at, at, size, size, 8] {
            elf.extend(number.to_le_bytes());
        }
        elf.extend(text);
        elf.extend(b"spark::run".repeat(100));
        (elf, usize::try_from(loaded).unwrap())
    }

    #[test]
    fn a_program_in_the_startup_archive_is_what_its_segments_load() {
        let (elf, loaded) = program_with_names(b"the spark program");
        let cut = loaded_part(elf.clone(), true).unwrap();
        assert_eq!(cut.len(), loaded);
        assert!(cut.ends_with(b"the spark program"));
        // The same program to the kernel, with no section named.
        assert_eq!(radix_elf::read(&cut), radix_elf::read(&elf));
        assert_eq!((&cut[..0x28], &cut[0x30..0x3a]), (&elf[..0x28], &elf[0x30..0x3a]));
        assert_eq!((&cut[0x28..0x30], &cut[0x3a..0x40]), (&[0; 8][..], &[0; 6][..]));
        assert_eq!(&cut[0x40..], &elf[0x40..loaded]);
        for first in [true, false] {
            assert!(loaded_part(b"the spark program".to_vec(), first).is_err());
        }
        assert_eq!(loaded_part(elf, false).unwrap(), cut);
    }

    #[test]
    fn only_the_first_program_is_refused_for_thread_local_storage() {
        const INTERPRETER: u32 = 3;
        const THREAD_LOCAL: u32 = 7;
        let (elf, loaded) = program_with_a_header(b"each thread's own", THREAD_LOCAL);
        let refused = loaded_part(elf.clone(), true).unwrap_err();
        assert!(refused.contains("thread-local storage"), "{refused}");
        let cut = loaded_part(elf.clone(), false).unwrap();
        assert_eq!((&cut[0x40..], cut.len()), (&elf[0x40..loaded], loaded));
        // No program of the archive can wait for a dynamic linker.
        let (elf, _) = program_with_a_header(b"/system/libraries/ld.so\0", INTERPRETER);
        for first in [true, false] {
            assert!(loaded_part(elf.clone(), first).is_err());
        }
    }

    #[test]
    fn the_startup_archive_holds_its_programs_and_the_mount_points_alone() {
        let dir = std::env::temp_dir().join(format!("ob-startup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spark = dir.join("spark");
        let (elf, loaded) = program_with_names(b"the spark program");
        std::fs::write(&spark, &elf).unwrap();
        let files: Vec<(String, PathBuf)> = ["system/commands/other", "system/commands/spark"]
            .into_iter()
            .chain(STARTUP_FILES.iter().copied().filter(|path| *path != STARTUP_PROGRAM))
            .map(|path| (path.to_string(), spark.clone()))
            .collect();
        let bytes = write_startup_archive(&files, Some("1700000000".into())).unwrap();
        assert!(write_startup_archive(&files[..1], None).is_err(), "no Spark to put in");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(write_startup_archive(&files, None).is_err(), "Spark's file is gone");
        let archive = radix_bootfs::open(&bytes).unwrap();
        let paths: Vec<String> = archive.entries().map(|e| e.path().to_string()).collect();
        assert_eq!(
            paths,
            [
                "system",
                "system/boot",
                "system/commands",
                "system/commands/spark",
                "system/commands/unlock-root",
                "system/live",
                "system/resources",
                "system/resources/fonts",
                "system/resources/fonts/noto-sans",
                "system/resources/fonts/noto-sans/NotoSans-Regular.ttf",
                "system/settings",
                "system/state"
            ]
        );
        let program = archive.find("/system/commands/spark").unwrap();
        assert_eq!(program.data.len(), loaded);
        assert!(program.data.ends_with(b"the spark program"));
        assert_eq!((program.mode, program.mtime), (0o755, 1_700_000_000));
        // Only a program is cut to what is loaded of it.
        let font = archive.find("/system/resources/fonts/noto-sans/NotoSans-Regular.ttf").unwrap();
        assert_eq!((font.size(), font.mode), (elf.len() as u64, 0o644));
    }

    #[test]
    fn each_kind_of_image_has_a_boot_archive_of_its_own() {
        let mut paths = [For::People, For::Tests, For::Lab].map(For::archive);
        assert_eq!(paths[1], BOOTFS_PATH);
        paths.sort();
        assert!(paths.windows(2).all(|two| two[0] != two[1]), "{paths:?}");
    }
}
