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
    "labelopts",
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
const NAMESPACES: [&str; 5] = ["ipc", "mount", "network", "pid", "uts"];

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
/// [`CAPABILITIES`] make, but for those of other processors than x86-64.
const WITHHELD: &[&str] = &[
    "acct",
    "bpf",
    "cachestat",
    "clock_settime",
    "delete_module",
    "finit_module",
    "init_module",
    "io_pgetevents",
    "ioperm",
    "iopl",
    "kcmp",
    "kexec_file_load",
    "kexec_load",
    "lookup_dcookie",
    "map_shadow_stack",
    "migrate_pages",
    "move_pages",
    "nfsservctl",
    "open_by_handle_at",
    "perf_event_open",
    "process_madvise",
    "query_module",
    "quotactl",
    "quotactl_fd",
    "setdomainname",
    "sethostname",
    "setns",
    "settimeofday",
    "swapoff",
    "swapon",
    "sysfs",
    "uselib",
    "userfaultfd",
    "ustat",
    "vhangup",
    "vmsplice",
];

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
/// for the container `config` describes, in whichever store it was.
fn made(config: &Value, path: &str, name: &str) -> bool {
    path.ends_with(&format!("/overlay-containers/{}/userdata/{name}", id(config)))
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
        // Hull's memory filesystem at /dev/shm is a mount as any other.
        let own = OWN_FILES.contains(&at) && !(at == "/dev/shm" && kind == Some("tmpfs"));
        let remade = own
            || SHARED_FILES.iter().any(|(file, name)| at == *file && made(config, source, name))
            || volumes.iter().any(|volume| volume["dest"].as_str() == Some(at));
        if remade {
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
    }
    check_filter(&linux["seccomp"])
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
        let withheld = names.iter().find(|name| WITHHELD.contains(name));
        if let Some(name) = withheld.filter(|_| !refuses(&rule["action"])) {
            return Err(format!("its filter of system calls lets {name} through"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const STORE: &str = "/users/alice/.local/share/containers/storage";
    const RUN: &str = "/system/live/authd/run/1000/containers";

    /// The dumps of a container that alice made with a folder, a volume and
    /// a secret.
    fn alices() -> Dumps {
        let own =
            |store: &str, name: &str| format!("{store}/overlay-containers/{ID}/userdata/{name}");
        let bind = |source: String, at: &str| {
            json!({"destination": at, "type": "bind", "source": source,
                   "options": ["bind", "rprivate"]})
        };
        let maps = json!([
            {"containerID": 0, "hostID": 1000, "size": 1},
            {"containerID": 1, "hostID": 100_000, "size": 65_536},
        ]);
        let config = json!({
            "spec": {"hooks": "not read"},
            "id": ID,
            "name": "web",
            "lockID": 3,
            "CreateCommand": ["podman", "container", "create"],
            "idMappingsOptions": {
                "HostUIDMapping": true, "HostGIDMapping": true, "UIDMap": null, "GIDMap": null,
                "AutoUserNs": false, "AutoUserNsOpts": {"Size": 0},
            },
            "rootfsImageID": ID,
            "rootfsImageName": "docker.io/library/alpine:3.22",
            "staticDir": own(STORE, "").trim_end_matches('/'),
            "namedVolumes": [
                {"volumeName": "data", "dest": "/data", "options": ["rw", "rprivate", "nosuid"]},
            ],
            "secrets": [],
            "secret_env": {"TOKEN": {"name": "web-TOKEN", "id": "0a1b", "driver": "file"}},
            "privileged": false,
            "netNsCtr": "",
            "networkMode": "bridge",
            "logDriver": "k8s-file",
            "conmonPidFile": own(RUN, "conmon.pid"),
            "healthLogDestination": "local",
            "preserveFds": 0,
        });
        let spec = json!({
            "ociVersion": "1.2.1",
            "process": {
                "args": ["sh"], "cwd": "/", "user": {"uid": 0, "gid": 0},
                "capabilities": {"bounding": ["CAP_CHOWN"], "effective": ["CAP_SYS_CHROOT"]},
            },
            "root": {"path": "/x/merged"},
            "mounts": [
                {"destination": "/proc", "type": "proc", "source": "proc", "options": ["nosuid"]},
                {"destination": "/dev", "type": "tmpfs", "source": "tmpfs",
                 "options": ["nosuid", "strictatime", "mode=755", "size=65536k"]},
                {"destination": "/dev/shm", "type": "tmpfs", "source": "shm",
                 "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=65536000"]},
                bind(own(RUN, "hosts"), "/etc/hosts"),
                bind(own(STORE, "passwd"), "/etc/passwd"),
                bind(format!("{STORE}/volumes/data/_data"), "/data"),
                bind("/users/alice/web".into(), "/web"),
            ],
            "annotations": {
                "io.container.manager": "libpod", "org.dukovo.hull.network": "none",
            },
            "linux": {
                "uidMappings": maps,
                "gidMappings": maps,
                "devices": [{"path": "/dev/null", "type": "c", "major": 1, "minor": 3}],
                "namespaces": [
                    {"type": "pid"}, {"type": "network", "path": ""}, {"type": "ipc"},
                    {"type": "uts"}, {"type": "mount"}, {"type": "user"}, {"type": "cgroup"},
                ],
                "maskedPaths": MASKED,
                "readonlyPaths": READ_ONLY,
                "seccomp": {"defaultAction": "SCMP_ACT_ERRNO", "syscalls": [
                    {"names": ["bpf"], "action": "SCMP_ACT_ERRNO", "errnoRet": 1},
                    {"names": ["read", "write"], "action": "SCMP_ACT_ALLOW"},
                ]},
            },
        });
        Dumps { config, spec }
    }

    /// `dumps` checked for alice, or for root when `own` is `None`.
    fn judged(dumps: &Dumps, own: Option<(u32, u32)>) -> Result<(), String> {
        let secrets = BTreeMap::from(
            [("web-TOKEN", "0a1b"), ("db-PASSWORD", "0c2d")]
                .map(|(name, id)| (name.to_string(), id.to_string())),
        );
        let source = |path: &str| match rules::clean_path(path) {
            Some(clean) if clean.starts_with("/users/alice/") => Ok(clean),
            _ => Err(format!("{path} is the system's own")),
        };
        check(dumps, &Allowed { own, source: &source, secrets: &secrets })
    }

    const ALICE: Option<(u32, u32)> = Some((1000, 1000));

    /// Sets the value at `path`, keys and indexes with a `/` before each,
    /// in `value`; an index past the end adds an item.
    fn set(value: &mut Value, path: &str, new: Value) {
        let (above, last) = path.rsplit_once('/').unwrap();
        match value.pointer_mut(above).unwrap() {
            Value::Array(items) => match items.get_mut(last.parse::<usize>().unwrap()) {
                Some(item) => *item = new,
                None => items.push(new),
            },
            above => above[last] = new,
        }
    }

    /// Each change, a path and its value, makes the file one that is
    /// refused with its words.
    fn refuses(part: fn(&mut Dumps) -> &mut Value, changes: Vec<(&str, Value, &str)>) {
        for (path, new, why) in changes {
            let mut dumps = alices();
            set(part(&mut dumps), path, new.clone());
            let refused = judged(&dumps, ALICE).err().unwrap_or_default();
            assert!(refused.contains(why), "{path} = {new}: {refused:?} has no {why:?}");
        }
    }

    #[test]
    fn a_container_that_run_made_passes() {
        assert_eq!(judged(&alices(), ALICE), Ok(()));
        let mut root = alices();
        for map in ["/linux/uidMappings", "/linux/gidMappings"] {
            assert!(judged(&root, None).is_err(), "alice's ids are not root's to give");
            set(
                &mut root.spec,
                map,
                json!([{"containerID": 0, "hostID": 0, "size": 4_294_967_295_u64}]),
            );
        }
        assert_eq!(judged(&root, None), Ok(()));
        set(&mut root.spec, "/linux/uidMappings", Value::Null);
        assert_eq!(judged(&root, None), Ok(()));
    }

    #[test]
    fn a_field_that_nobody_looked_at_refuses_the_file() {
        refuses(
            |dumps| &mut dumps.config,
            vec![
                ("/Privileged", json!(true), "unknown field \"Privileged\""),
                ("/namedvolumes", json!([]), "unknown field \"namedvolumes\""),
                ("/namedVolumes/0/VolumeName", json!("db"), "unknown field \"VolumeName\""),
                ("/secret_env/TOKEN/Name", json!("db"), "unknown field \"Name\""),
                ("/namedVolumes", json!("x"), "is no list"),
                ("/namedVolumes/0/options", json!([1]), "is no text"),
            ],
        );
        refuses(
            |dumps| &mut dumps.spec,
            vec![
                ("/Mounts", json!([]), "unknown field \"Mounts\""),
                ("/mounts/0/Source", json!("/system"), "unknown field \"Source\""),
                ("/linux/Devices", json!([]), "unknown field \"Devices\""),
                ("/linux/namespaces/0/Path", json!("/x"), "unknown field \"Path\""),
                ("/process/Capabilities", json!({}), "unknown field \"Capabilities\""),
                ("/linux", json!([]), "is no object"),
            ],
        );
    }

    #[test]
    fn a_configuration_that_reaches_the_machine_is_refused() {
        let elsewhere = format!("/tmp/overlay-containers/{ID}/userdata/pidfile/x");
        refuses(
            |dumps| &mut dumps.config,
            vec![
                ("/privileged", json!(true), "--privileged"),
                ("/netNsCtr", json!("0123abc"), "sets netNsCtr"),
                ("/Dependencies", json!(["0123abc"]), "sets Dependencies"),
                ("/id", json!("../../../x"), "no container ID"),
                ("/id", json!(ID.to_uppercase()), "no container ID"),
                ("/name", json!("--all"), "is no container name"),
                ("/rootfsImageName", json!("dir:/system"), "is no image name"),
                ("/rootfs", json!("/system"), "sets rootfs"),
                ("/networkMode", json!("ns:/processes/1/ns/net"), "sets networkMode"),
                ("/networkMode", json!("host"), "sets networkMode"),
                ("/baseHostsFile", json!("/system/settings/shadow"), "sets baseHostsFile"),
                ("/healthLogDestination", json!("/system/settings"), "sets healthLogDestination"),
                ("/timezone", json!("../../settings/shadow"), "sets timezone"),
                ("/conmonPidFile", json!("/system/settings/passwd"), "writes its process ID"),
                ("/pid_file", json!(elsewhere), "writes its process ID"),
                ("/secrets", json!([{"name": "db-PASSWORD"}]), "sets secrets"),
                ("/preserveFds", json!(3), "sets preserveFds"),
                ("/sdnotifySocket", json!("/system/live/x"), "sets sdnotifySocket"),
                ("/namedVolumes/0/volumeName", json!("../x"), "is no volume name"),
                ("/namedVolumes/0/SubPath", json!("../x"), "sets SubPath"),
                ("/namedVolumes/0/dest", json!("data"), "no place in the container"),
                (
                    "/namedVolumes/0/options/0",
                    json!("volume-opt=device=/system"),
                    "option \"volume-opt=device=/system\"",
                ),
                ("/namedVolumes/0/options/0", json!("O"), "option \"O\""),
                ("/idMappingsOptions/AutoUserNs", json!(true), "sets AutoUserNs"),
                (
                    "/idMappingsOptions/UIDMap",
                    json!([{"container_id": 0, "host_id": 0, "size": 1}]),
                    "the ids 0 to 0",
                ),
            ],
        );
    }

    #[test]
    fn a_secret_is_the_one_it_was_made_with_and_no_other_of_the_name() {
        refuses(
            |dumps| &mut dumps.config,
            vec![
                ("/secret_env/TOKEN/name", json!("db-PASSWORD"), "\"db-PASSWORD\" that it was"),
                ("/secret_env/TOKEN/name", json!("gone"), "not among yours"),
                ("/secret_env/TOKEN/id", json!("0c2d"), "not among yours"),
                ("/secret_env/TOKEN/id", Value::Null, "not among yours"),
                ("/secret_env", json!(["TOKEN"]), "is no object"),
            ],
        );
    }

    #[test]
    fn a_specification_that_reaches_the_machine_is_refused() {
        let hook = json!({"prestart": [{"path": "/users/alice/x"}]});
        refuses(
            |dumps| &mut dumps.spec,
            vec![
                ("/hooks", hook, "sets hooks"),
                (
                    "/process/capabilities/effective/0",
                    json!("CAP_SYS_ADMIN"),
                    "added capability CAP_SYS_ADMIN",
                ),
                ("/annotations/io.podman.annotations.cid-file", json!("/x"), "unknown field"),
                ("/annotations/org.dukovo.hull.network", json!("lab"), "on a network before"),
                ("/annotations/org.dukovo.hull.ports", json!("22:22"), "hull.ports"),
                ("/linux/devices/0/path", json!("/dev/fuse"), "added device /dev/fuse"),
                ("/linux/devices/0/path", json!("/data/null"), "added device /data/null"),
                (
                    "/linux/namespaces/1/path",
                    json!("/processes/1/ns/net"),
                    "joins the network namespace at",
                ),
                ("/linux/namespaces/0/type", json!("time"), "shares the machine's pid namespace"),
                ("/linux/netDevices", json!({"eth0": {}}), "sets netDevices"),
                ("/linux/rootfsPropagation", json!("shared"), "its mounts are"),
                ("/linux/maskedPaths/2", json!("/x"), "maskedPaths leave out /proc/kcore"),
                ("/linux/readonlyPaths", Value::Null, "readonlyPaths leave out /proc/asound"),
                ("/linux/seccomp", Value::Null, "no filter of system calls"),
                (
                    "/linux/seccomp/defaultAction",
                    json!("SCMP_ACT_ALLOW"),
                    "no filter of system calls",
                ),
                ("/linux/seccomp/listenerPath", json!("/x"), "sets listenerPath"),
                (
                    "/linux/seccomp/syscalls/9",
                    json!({"names": ["read", "bpf"], "action": "SCMP_ACT_ALLOW"}),
                    "lets bpf through",
                ),
                (
                    "/linux/seccomp/syscalls/9",
                    json!({"names": ["bpf"], "action": "SCMP_ACT_NOTIFY"}),
                    "lets bpf through",
                ),
            ],
        );
    }

    #[test]
    fn a_mount_gives_no_more_than_the_folder_rule() {
        let bind = |source: &str, at: &str| json!({"destination": at, "type": "bind", "source": source, "options": ["rbind"]});
        let own = format!("{STORE}/overlay-containers/{ID}/userdata/shadow");
        let store = format!("{STORE}/db.sql");
        let volume = format!("{STORE}/volumes/other/_data");
        refuses(
            |dumps| &mut dumps.spec,
            vec![
                ("/mounts/9", bind("/system/settings", "/x"), "its mount at /x: /system/settings"),
                ("/mounts/9", bind("/users/alice/../../system", "/x"), "its mount at /x"),
                ("/mounts/9", bind("/system/settings/passwd", "/etc/passwd"), "/etc/passwd: "),
                ("/mounts/9", bind("/system/settings", "/etc/hosts/"), "its mount at /etc/hosts/"),
                ("/mounts/6/source", Value::Null, "its mount at /web"),
                ("/mounts/6/destination", Value::Null, "no destination"),
                ("/mounts/6/uidMappings", json!([{"hostID": 0}]), "sets uidMappings"),
                ("/mounts/6/options/0", json!("U"), "option \"U\""),
                ("/mounts/0/options/0", json!("idmap=uids=0-0-1"), "option \"idmap="),
                ("/mounts/0/options/0", json!("subpath=x"), "option \"subpath=x\""),
                (
                    "/mounts/9",
                    json!({"destination": "/etc/passwd", "type": "tmpfs", "source": "/system/x"}),
                    "is no bind and names /system/x",
                ),
                (
                    "/mounts/9",
                    json!({"destination": "/dev/shm", "type": "tmpfs", "source": "/system/x"}),
                    "is no bind and names /system/x",
                ),
                (
                    "/mounts/9",
                    json!({"destination": "/x", "type": "none", "source": "/system",
                           "options": ["bind"]}),
                    "its mount at /x: /system",
                ),
            ],
        );
        // What is Podman's own goes by the place in the container: a file of
        // the store bound elsewhere, by any store's path, is none.
        for source in [own, store, volume] {
            let mut dumps = alices();
            set(&mut dumps.spec, "/mounts/9", bind(&source, "/x"));
            let refused = check(
                &dumps,
                &Allowed {
                    own: ALICE,
                    source: &|path| Err(format!("{path} is Podman's")),
                    secrets: &BTreeMap::from([("web-TOKEN".to_string(), "0a1b".to_string())]),
                },
            )
            .unwrap_err();
            assert!(refused.contains("is Podman's"), "{refused}");
        }
    }

    #[test]
    fn a_persons_ids_are_their_own_and_their_containers() {
        let range =
            |first: u64, size: u64| json!([{"containerID": 0, "hostID": first, "size": size}]);
        refuses(
            |dumps| &mut dumps.spec,
            vec![
                ("/linux/uidMappings", range(0, 1), "ids 0 to 0"),
                ("/linux/uidMappings", range(1000, 2), "ids 1000 to 1001"),
                ("/linux/gidMappings", range(100_000, 65_537), "ids 100000 to 165536"),
                ("/linux/gidMappings", range(99_999, 2), "ids 99999 to 100000"),
                ("/linux/uidMappings", range(u64::MAX, 2), "the ids 18446744073709551615"),
                ("/linux/uidMappings", range(1000, 0), "a range with no ids"),
                ("/linux/uidMappings/0/hostID", json!(-1), "a range with no ids"),
            ],
        );
    }
}
