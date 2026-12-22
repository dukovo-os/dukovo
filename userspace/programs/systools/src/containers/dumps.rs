// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules a checkpoint file's `config.dump` and `spec.dump` meet before
//! Podman restores a container from them (ADR 1156): it is one that `run`
//! could have made for the caller.
//!
//! Podman takes a restored container's whole configuration from the first
//! and its whole specification from the second, and does as root whatever
//! they say. So both are read against lists of the fields they may have. A
//! field of no list refuses the file, as does one of a list of empty fields
//! that is not empty, so that a field that a later Podman adds is looked at
//! before it is trusted. Go matches a key whatever its case and serde does
//! not, which the lists settle too: `Mounts` is no field of a specification.
//!
//! Some paths are of the store the file was exported from. Podman's patch
//! `0006-checkpoint-for-radix.patch` takes those out (`forgetPlaces`) and
//! makes them anew, and [`made`] and [`check_mounts`] take only what it
//! takes out.

use std::collections::BTreeMap;

use serde_json::Value;

use super::archive::Dumps;
use super::rules;
use crate::hull::plan::{self, DEFAULT_DEVICES};

/// What the caller's containers may have.
pub struct Allowed<'a> {
    /// A person's user and group, `None` for root.
    pub own: Option<(u32, u32)>,
    /// The folder rule of `run`: the clean path, or why it is refused.
    pub source: &'a dyn Fn(&str) -> Result<String, String>,
    /// The secrets of the caller's store, each name with its ID.
    pub secrets: &'a BTreeMap<String, String>,
}

/// The ids beside their own that a person's containers have (ADR 0641):
/// 65536 from 100000, as the containers/storage patch for Radix gives.
const SUBORDINATE: (u64, u64) = (100_000, 65_536);

/// The fields of `config.dump` that say nothing of the machine outside the
/// container, or that Podman sets anew when it restores one.
const CONFIG_FREE: &[&str] = &[
    "CreateCommand",
    "NOShmShare",
    "NoShm",
    "RawImageName",
    "ShmDir",
    "UseImageHosts",
    "UseImageResolvConf",
    "addCurrentUserPasswdEntry",
    "cgroupManager",
    "cgroupParent",
    "command",
    "createNetNS",
    "createWorkingDir",
    "createdTime",
    "dnsOption",
    "dnsSearch",
    "dnsServer",
    "entrypoint",
    "exposedPorts",
    "groups",
    "healthMaxLogCount",
    "healthMaxLogSize",
    "healthcheck",
    "healthcheck_on_failure_action",
    "hostsAdd",
    "kubeExitCodePropagation",
    "labelopts",
    "labels",
    "lockID",
    "logLabels",
    "logPath",
    "logSize",
    "logTag",
    "mounts",
    "newPortMappings",
    "orderedNetworks",
    "passwd",
    "postConfigureNetNS",
    "readWriteTmpfs",
    "restart_policy",
    "restart_retries",
    "rootfsImageID",
    "runtime",
    "sdnotifyMode",
    "secretsPath",
    "shmSize",
    "shmSizeSystemd",
    "spec",
    "startupHealthCheck",
    "staticDir",
    "stdin",
    "stopSignal",
    "stopTimeout",
    "systemd",
    "timeout",
    "umask",
    "useImageHostname",
    "user",
    "userVolumes",
    "volatile",
];

/// Those that [`check_config`] looks at.
const CONFIG_CHECKED: &[&str] = &[
    "baseHostsFile",
    "cgroupsMode",
    "conmonPidFile",
    "healthLogDestination",
    "id",
    "idMappingsOptions",
    "logDriver",
    "name",
    "namedVolumes",
    "networkMode",
    "pid_file",
    "rootfsImageName",
    "secret_env",
    "timezone",
];

/// Those that name something of the machine and that no container of
/// `run`'s has.
const CONFIG_EMPTY: &[&str] = &[
    "Dependencies",
    "HostUsers",
    "MountLabel",
    "ProcessLabel",
    "artifactVolumes",
    "cdiDevices",
    "cgroupNsCtr",
    "chroot_directories",
    "ctrImageVolumes",
    "defaultPause",
    "device_host_src",
    "gpus",
    "group_entry",
    "init_container_type",
    "ipcNsCtr",
    "isService",
    "label_nested",
    "mountAllDevices",
    "mountNsCtr",
    "namespace",
    "netNsCtr",
    "network_options",
    "networks",
    "newNetworks",
    "noCgroups",
    "overlayVolumes",
    "passwd_entry",
    "pause",
    "pidNsCtr",
    "pod",
    "portMappings",
    "preserveFd",
    "preserveFds",
    "privileged",
    "rootfs",
    "rootfs_mapping",
    "rootfs_overlay",
    "sdnotifySocket",
    "secrets",
    "storageOpts",
    "userNsCtr",
    "utsNsCtr",
];

/// The values, besides none at all, of the fields of `config.dump` that
/// may else be a path or a namespace of the machine.
const CONFIG_WORDS: &[(&str, &[&str])] = &[
    ("baseHostsFile", &["none", "image"]),
    ("cgroupsMode", &["enabled"]),
    ("healthLogDestination", &["local", "events_logger"]),
    ("logDriver", &["k8s-file", "json-file", "journald", "none"]),
    ("networkMode", &["bridge", "default", "none", "private"]),
    ("timezone", &["local"]),
];

/// The places where Podman binds a file it makes for the container, all of
/// which `forgetPlaces` takes out.
const OWN_FILES: [&str; 8] = [
    "/dev/shm",
    "/etc/hostname",
    "/etc/hosts",
    "/etc/resolv.conf",
    "/run/.containerenv",
    "/run/secrets",
    "/var/run/.containerenv",
    "/var/run/secrets",
];

/// The places where it binds one for some containers, with the file's name
/// in the container's folder: `forgetPlaces` takes out that file alone.
const SHARED_FILES: [(&str, &str); 3] =
    [("/etc/group", "group"), ("/etc/localtime", "localtime"), ("/etc/passwd", "passwd")];

/// The options, or their names before the `=`, of a mount and of a named
/// volume. Podman acts itself on others: `U` gives the source to the
/// container's user, and `O` mounts an overlay of any two folders. `z` and
/// `Z` are of SELinux, which Dukovo has not, and do nothing.
const MOUNT_OPTIONS: &[&str] = &[
    "Z",
    "bind",
    "copy",
    "dev",
    "exec",
    "gid",
    "mode",
    "newinstance",
    "noatime",
    "nocopy",
    "nodev",
    "nodiratime",
    "noexec",
    "nosuid",
    "notmpcopyup",
    "nr_inodes",
    "private",
    "ptmxmode",
    "rbind",
    "relatime",
    "ro",
    "rprivate",
    "rro",
    "rslave",
    "rw",
    "size",
    "slave",
    "strictatime",
    "suid",
    "tmpcopyup",
    "uid",
    "z",
];

/// The capabilities Podman gives a container by default, which `run` leaves
/// as they are.
const CAPABILITIES: [&str; 11] = [
    "CAP_CHOWN",
    "CAP_DAC_OVERRIDE",
    "CAP_FOWNER",
    "CAP_FSETID",
    "CAP_KILL",
    "CAP_NET_BIND_SERVICE",
    "CAP_SETFCAP",
    "CAP_SETGID",
    "CAP_SETPCAP",
    "CAP_SETUID",
    "CAP_SYS_CHROOT",
];

/// The namespaces every container of `run`'s that can be checkpointed has.
const NAMESPACES: [&str; 6] = ["cgroup", "ipc", "mount", "network", "pid", "uts"];

/// The files of the machine that Podman hides in every container, and those
/// it lets none change.
const MASKED: [&str; 12] = [
    "/proc/acpi",
    "/proc/interrupts",
    "/proc/kcore",
    "/proc/keys",
    "/proc/latency_stats",
    "/proc/sched_debug",
    "/proc/scsi",
    "/proc/timer_list",
    "/proc/timer_stats",
    "/sys/devices/virtual/powercap",
    "/sys/firmware",
    "/sys/fs/selinux",
];
const READ_ONLY: [&str; 6] =
    ["/proc/asound", "/proc/bus", "/proc/fs", "/proc/irq", "/proc/sys", "/proc/sysrq-trigger"];

/// The system calls that Podman's filter lets no container with
/// [`CAPABILITIES`] make, but for `setns`, which one of its rules names and
/// another refuses.
const WITHHELD: &str = "\
    acct bdflush bpf cachestat clock_settime clock_settime64 delete_module \
    finit_module init_module io_pgetevents io_pgetevents_time64 ioperm iopl \
    kcmp kexec_file_load kexec_load lookup_dcookie map_shadow_stack \
    migrate_pages move_pages nfsservctl nice oldfstat oldlstat oldolduname \
    oldstat olduname open_by_handle_at pciconfig_iobase pciconfig_read \
    pciconfig_write perf_event_open process_madvise query_module quotactl \
    quotactl_fd setdomainname sethostname settimeofday sgetmask ssetmask \
    stime swapoff swapon syscall sysfs uselib userfaultfd ustat vhangup vm86 \
    vm86old vmsplice";

/// The annotations that containers have. Podman acts on others: it removes
/// the file that `io.podman.annotations.cid-file` names.
const ANNOTATIONS: &[&str] = &[
    "io.container.manager",
    "io.dukovo.asker",
    "io.dukovo.binds",
    "io.dukovo.devbox",
    "io.podman.annotations.autoremove",
    "io.podman.annotations.init",
    "io.podman.annotations.label",
    "io.podman.annotations.pids-limit",
    "io.podman.annotations.publish-all",
    "io.podman.annotations.ulimit",
    "io.podman.annotations.userns",
    "org.opencontainers.image.stopSignal",
    "org.systemd.property.KillSignal",
    "org.systemd.property.TimeoutStopUSec",
    plan::NETWORK_ANNOTATION,
];

/// Checks that the container Podman makes from `dumps` is one that `run`
/// could have made for the caller.
///
/// # Errors
///
/// The rule it breaks, as words that follow "is not restored:".
pub fn check(dumps: &Dumps, allowed: &Allowed) -> Result<(), String> {
    check_config(&dumps.config, allowed)?;
    check_spec(&dumps.config, &dumps.spec, allowed)
}

/// Whether `value` is empty as Go writes it: a field it left out, or the
/// zero value of its type.
fn nothing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(set) => !set,
        Value::Number(number) => number.as_u64() == Some(0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
    }
}

/// Checks that `object`, which `what` names, has no field but those of
/// `known`, and those of `empty` with nothing in them.
fn check_fields(what: &str, object: &Value, known: &[&str], empty: &[&str]) -> Result<(), String> {
    let fields = match object {
        Value::Null => return Ok(()),
        Value::Object(fields) => fields,
        _ => return Err(format!("its {what} is no object")),
    };
    for (field, value) in fields {
        let field = field.as_str();
        if known.contains(&field) {
            continue;
        }
        if !empty.contains(&field) {
            return Err(format!("its {what} has the unknown field {field:?}"));
        }
        if !nothing(value) {
            return Err(format!("its {what} sets {field}, as no container of `run`'s does"));
        }
    }
    Ok(())
}

/// The text of `value`, `""` for none, and `None` for something else.
fn text(value: &Value) -> Option<&str> {
    if value.is_null() { Some("") } else { value.as_str() }
}

/// The items of `value`, an array or null.
fn items<'a>(what: &str, value: &'a Value) -> Result<&'a [Value], String> {
    match value {
        Value::Null => Ok(&[]),
        Value::Array(items) => Ok(items),
        _ => Err(format!("its {what} is no list")),
    }
}

/// The items of `value`, a list of texts or null.
fn texts<'a>(what: &str, value: &'a Value) -> Result<Vec<&'a str>, String> {
    let not_text = || format!("its {what} has an item that is no text");
    items(what, value)?.iter().map(|item| item.as_str().ok_or_else(not_text)).collect()
}

/// The container's ID in `config`, which names its folder in the store.
fn id(config: &Value) -> &str {
    config["id"].as_str().unwrap_or("")
}

/// Whether `path` is that of the file `name` in the folder that Podman made
/// for the container `config` describes, in whichever store it was. The
/// folder above is named for the store's driver, such as `btrfs-containers`.
fn made(config: &Value, path: &str, name: &str) -> bool {
    path.ends_with(&format!("-containers/{}/userdata/{name}", id(config)))
}

fn check_config(config: &Value, allowed: &Allowed) -> Result<(), String> {
    if config["privileged"].as_bool() == Some(true) {
        return Err("it was made with --privileged".into());
    }
    let known: Vec<&str> = [CONFIG_FREE, CONFIG_CHECKED].concat();
    check_fields("config.dump", config, &known, CONFIG_EMPTY)?;
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    if id(config).len() != 64 || !id(config).bytes().all(hex) {
        return Err("its config.dump has no container ID".into());
    }
    let name = config["name"].as_str().unwrap_or("");
    rules::check_name("container", name).map_err(|fail| fail.message)?;
    let image = config["rootfsImageName"].as_str().unwrap_or("");
    rules::check_image(image, true).map_err(|fail| fail.message)?;
    for (field, words) in CONFIG_WORDS {
        match text(&config[*field]) {
            Some(word) if word.is_empty() || words.contains(&word) => {}
            _ => return Err(format!("its config.dump sets {field} to {}", config[*field])),
        }
    }
    for (field, name) in [("conmonPidFile", "conmon.pid"), ("pid_file", "pidfile")] {
        match text(&config[field]) {
            Some(path) if path.is_empty() || made(config, path, name) => {}
            _ => return Err(format!("it writes its process ID to {}", config[field])),
        }
    }
    check_volumes(&config["namedVolumes"])?;
    check_secrets(&config["secret_env"], allowed.secrets)?;
    let ids = &config["idMappingsOptions"];
    check_fields(
        "idMappingsOptions",
        ids,
        &["AutoUserNsOpts", "GIDMap", "HostGIDMapping", "HostUIDMapping", "UIDMap"],
        &["AutoUserNs"],
    )?;
    check_maps([&ids["UIDMap"], &ids["GIDMap"]], ["container_id", "host_id", "size"], allowed.own)
}

/// Checks the named volumes: each has a name of its own, which Podman makes
/// the volume by, and options that `-v` gives.
fn check_volumes(volumes: &Value) -> Result<(), String> {
    for volume in items("namedVolumes", volumes)? {
        let known = ["dest", "noCreate", "options", "setAnonymous", "volumeName"];
        check_fields("namedVolumes", volume, &known, &["SubPath"])?;
        let name = volume["volumeName"].as_str().unwrap_or("");
        rules::check_name("volume", name).map_err(|fail| fail.message)?;
        if volume["dest"].as_str().is_none_or(|dest| !dest.starts_with('/')) {
            return Err(format!("its volume {name} has no place in the container"));
        }
        check_options(&format!("volume {name}"), &volume["options"])?;
    }
    Ok(())
}

/// Checks the options of `what`, a mount or a volume.
fn check_options(what: &str, options: &Value) -> Result<(), String> {
    for option in texts(&format!("{what}'s options"), options)? {
        let name = option.split_once('=').map_or(option, |(name, _)| name);
        if !MOUNT_OPTIONS.contains(&name) {
            return Err(format!("its {what} has the option {option:?}"));
        }
    }
    Ok(())
}

/// Checks that each secret in the environment is the very one it was made
/// with. The file gives the names, so a name alone could be that of another
/// container's secret.
fn check_secrets(given: &Value, store: &BTreeMap<String, String>) -> Result<(), String> {
    let given = match given {
        Value::Null => return Ok(()),
        Value::Object(given) => given,
        _ => return Err("its secret_env is no object".into()),
    };
    for (variable, secret) in given {
        let known = [
            "createdAt",
            "driver",
            "driverOptions",
            "id",
            "labels",
            "metadata",
            "name",
            "updatedAt",
        ];
        check_fields("secret_env", secret, &known, &[])?;
        let name = secret["name"].as_str().unwrap_or("");
        let own = store.get(name).is_some_and(|id| secret["id"].as_str() == Some(id));
        if !own {
            return Err(format!(
                "its variable {variable} is the secret {name:?} that it was made with, which is \
                 not among yours"
            ));
        }
    }
    Ok(())
}

/// Checks the user and the group map, `maps`, whose ranges have the fields
/// `[first inside, first outside, size]`. A person's lead to their own ids
/// alone, and root's containers have the machine's ids as they are: another
/// account that a map gave the container's files to could change them.
fn check_maps(
    maps: [&Value; 2],
    [inside, outside, size]: [&str; 3],
    own: Option<(u32, u32)>,
) -> Result<(), String> {
    for (which, map) in maps.into_iter().enumerate() {
        for range in items("id map", map)? {
            check_fields("id map", range, &[inside, outside, size], &[])?;
            let number = |field: &str| range[field].as_u64();
            let (Some(inner), Some(first), Some(size @ 1..)) =
                (number(inside), number(outside), number(size))
            else {
                return Err("its id map has a range with no ids".into());
            };
            let last = first.saturating_add(size - 1);
            let fits = match own {
                None => first == inner,
                Some((user, group)) => {
                    let id = u64::from(if which == 0 { user } else { group });
                    let (start, count) = SUBORDINATE;
                    (first == id && size == 1) || (first >= start && last < start + count)
                }
            };
            if !fits {
                return Err(format!(
                    "its id map gives it the ids {first} to {last}, which are not the caller's"
                ));
            }
        }
    }
    Ok(())
}

fn check_spec(config: &Value, spec: &Value, allowed: &Allowed) -> Result<(), String> {
    check_fields(
        "spec.dump",
        spec,
        &[
            "annotations",
            "domainname",
            "hostname",
            "linux",
            "mounts",
            "ociVersion",
            "process",
            "root",
        ],
        &["freebsd", "hooks", "solaris", "vm", "windows", "zos"],
    )?;
    check_fields("root", &spec["root"], &["path", "readonly"], &[])?;
    check_process(&spec["process"])?;
    check_mounts(config, &spec["mounts"], allowed)?;
    let annotations = &spec["annotations"];
    check_fields("annotations", annotations, ANNOTATIONS, &[plan::PORTS_ANNOTATION])?;
    // Podman puts a container on its networks after it is made.
    match text(&annotations[plan::NETWORK_ANNOTATION]) {
        Some("" | "none") => {}
        _ => return Err("it is on a network before Podman puts it on one".into()),
    }
    check_linux(&spec["linux"], allowed)
}

fn check_process(process: &Value) -> Result<(), String> {
    check_fields(
        "process",
        process,
        &[
            "args",
            "capabilities",
            "consoleSize",
            "cwd",
            "env",
            "noNewPrivileges",
            "oomScoreAdj",
            "rlimits",
            "terminal",
            "user",
        ],
        &[
            "apparmorProfile",
            "commandLine",
            "execCPUAffinity",
            "ioPriority",
            "scheduler",
            "selinuxLabel",
        ],
    )?;
    let sets = ["ambient", "bounding", "effective", "inheritable", "permitted"];
    let capabilities = &process["capabilities"];
    check_fields("capabilities", capabilities, &sets, &[])?;
    for set in sets {
        for capability in texts("capabilities", &capabilities[set])? {
            if !CAPABILITIES.contains(&capability) {
                return Err(format!("it was made with the added capability {capability}"));
            }
        }
    }
    Ok(())
}

/// Checks the mounts: each is one that Podman takes out and makes again, or
/// none of the machine's folders and files but what the folder rule gives.
fn check_mounts(config: &Value, mounts: &Value, allowed: &Allowed) -> Result<(), String> {
    let volumes = items("namedVolumes", &config["namedVolumes"])?;
    for mount in items("mounts", mounts)? {
        let known = ["destination", "options", "source", "type"];
        check_fields("mounts", mount, &known, &["gidMappings", "uidMappings"])?;
        let Some(at) = mount["destination"].as_str() else {
            return Err("it has a mount with no destination".into());
        };
        let source = text(&mount["source"]).unwrap_or("");
        let kind = mount["type"].as_str();
        // Podman keeps Hull's memory filesystem at /dev/shm, whatever else
        // it makes again there.
        let kept = at == "/dev/shm" && kind == Some("tmpfs");
        let remade = OWN_FILES.contains(&at)
            || SHARED_FILES.iter().any(|(file, name)| at == *file && made(config, source, name))
            || volumes.iter().any(|volume| volume["dest"].as_str() == Some(at));
        if remade && !kept {
            continue;
        }
        check_options(&format!("mount at {at}"), &mount["options"])?;
        let options = texts("mounts", &mount["options"])?;
        let binds = options.iter().any(|option| matches!(*option, "bind" | "rbind"));
        if !binds && kind != Some("bind") {
            // Podman looks a user up in the source of a mount of any type at
            // /etc/passwd.
            if source.contains('/') {
                return Err(format!("its mount at {at} is no bind and names {source}"));
            }
            continue;
        }
        (allowed.source)(source).map_err(|why| format!("its mount at {at}: {why}"))?;
    }
    Ok(())
}

fn check_linux(linux: &Value, allowed: &Allowed) -> Result<(), String> {
    check_fields(
        "linux",
        linux,
        &[
            "cgroupsPath",
            "devices",
            "gidMappings",
            "maskedPaths",
            "namespaces",
            "readonlyPaths",
            "resources",
            "rootfsPropagation",
            "seccomp",
            "sysctl",
            "uidMappings",
        ],
        &["intelRdt", "memoryPolicy", "mountLabel", "netDevices", "personality", "timeOffsets"],
    )?;
    check_maps(
        [&linux["uidMappings"], &linux["gidMappings"]],
        ["containerID", "hostID", "size"],
        allowed.own,
    )?;
    let device_fields = ["fileMode", "gid", "major", "minor", "path", "type", "uid"];
    for device in items("devices", &linux["devices"])? {
        check_fields("devices", device, &device_fields, &[])?;
        let path = device["path"].as_str().unwrap_or("?");
        let default =
            path.strip_prefix("/dev/").is_some_and(|name| DEFAULT_DEVICES.contains(&name));
        if !default {
            return Err(format!("it was made with the added device {path}"));
        }
    }
    let namespaces = items("namespaces", &linux["namespaces"])?;
    for namespace in namespaces {
        check_fields("namespaces", namespace, &["path", "type"], &[])?;
        if !nothing(&namespace["path"]) {
            let kind = namespace["type"].as_str().unwrap_or("?");
            return Err(format!("it joins the {kind} namespace at {}", namespace["path"]));
        }
    }
    let has = |kind: &str| namespaces.iter().any(|space| space["type"].as_str() == Some(kind));
    if let Some(kind) = NAMESPACES.iter().find(|kind| !has(kind)) {
        return Err(format!("it shares the machine's {kind} namespace"));
    }
    if !matches!(text(&linux["rootfsPropagation"]), Some("" | "private" | "rprivate")) {
        return Err(format!("its mounts are {}", linux["rootfsPropagation"]));
    }
    for (field, paths) in [("maskedPaths", &MASKED[..]), ("readonlyPaths", &READ_ONLY[..])] {
        let given = texts(field, &linux[field])?;
        if let Some(open) = paths.iter().find(|path| !given.contains(*path)) {
            return Err(format!("its {field} leave out {open}"));
        }
        // A path of the file's own could lead through a link of its volumes.
        let known = |path: &str| paths.contains(&path) || field == "maskedPaths" && masks(path);
        if let Some(own) = given.iter().find(|path| !known(path)) {
            return Err(format!("its {field} name {own}"));
        }
    }
    check_filter(&linux["seccomp"])
}

/// Whether Podman hides `path` in the containers of some machines, besides
/// [`MASKED`]: each processor's `thermal_throttle`, and `/sys/kernel` where
/// it binds the machine's `/sys`.
fn masks(path: &str) -> bool {
    let processor = path
        .strip_prefix("/sys/devices/system/cpu/cpu")
        .and_then(|rest| rest.strip_suffix("/thermal_throttle"));
    path == "/sys/kernel"
        || processor
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Checks the filter of system calls: it refuses what it does not name, and
/// lets none of [`WITHHELD`] through.
fn check_filter(filter: &Value) -> Result<(), String> {
    check_fields(
        "seccomp",
        filter,
        &["architectures", "defaultAction", "defaultErrno", "defaultErrnoRet", "flags", "syscalls"],
        &["listenerMetadata", "listenerPath"],
    )?;
    let refuses = |action: &Value| {
        matches!(
            action.as_str(),
            Some("SCMP_ACT_ERRNO" | "SCMP_ACT_KILL" | "SCMP_ACT_KILL_PROCESS")
        )
    };
    if !refuses(&filter["defaultAction"]) {
        return Err("it was made with no filter of system calls".into());
    }
    let fields = ["action", "args", "comment", "errno", "errnoRet", "names"];
    for rule in items("syscalls", &filter["syscalls"])? {
        check_fields("syscalls", rule, &fields, &["excludes", "includes", "name"])?;
        let names = texts("syscalls", &rule["names"])?;
        let withheld = names.iter().find(|name| WITHHELD.split(' ').any(|one| one == **name));
        if let Some(name) = withheld.filter(|_| !refuses(&rule["action"])) {
            return Err(format!("its filter of system calls lets {name} through"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
