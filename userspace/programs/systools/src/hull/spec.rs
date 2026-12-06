// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull spec`: the `config.json` a person starts from (ADR 0635).
//!
//! It is runc's own default, from `libcontainer/specconv/example.go`
//! (runc v1.3.7): `Example()` for a container made by an administrator
//! and `ToRootless()` for one made by a person, which is the one Hull's
//! callers use. The two differ from runc's in the places where Hull
//! refuses or lacks what runc's file holds, and each place says why:
//!
//! - the `ociVersion` is the specification Hull follows, 1.3.0;
//! - the cgroup namespace is always there, since the only hierarchy is
//!   cgroup v2's;
//! - the rootless file keeps the `sysfs` mount at `/sys`: runc replaces it
//!   with a bind of the host's `/sys`, which a person on Dukovo has no
//!   folder for, while Hull's `sysfs` is served to every container.
//!
//! The text is indented with tabs and has no newline at its end, as
//! runc's `json.MarshalIndent` and `os.WriteFile` leave it.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde::Serialize;
use serde_json::Serializer;
use serde_json::ser::PrettyFormatter;

use super::config::DeviceRule;
use super::config::{
    Capabilities, Config, IdMapping, Linux, Mount, Namespace, Process, Resources, Rlimit, Root,
    User,
};
use super::plan::Ids;
use crate::util::{Fail, fail};

/// The file `hull spec` writes, in the bundle folder.
const FILE: &str = "config.json";

/// The specification version Hull follows.
const OCI_VERSION: &str = "1.3.0";

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|item| (*item).to_string()).collect()
}

fn mount(destination: &str, kind: &str, source: &str, options: &[&str]) -> Mount {
    Mount {
        destination: destination.into(),
        kind: Some(kind.into()),
        source: Some(source.into()),
        options: strings(options),
        ..Mount::default()
    }
}

/// runc's `Example()`: a read-only root, `sh` with a terminal, the default
/// mounts, masked and read-only paths, and the namespaces of a container
/// with a network of its own.
#[must_use]
pub fn example() -> Config {
    let capabilities = strings(&["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"]);
    let namespaces = ["pid", "network", "ipc", "uts", "mount", "cgroup"]
        .map(|kind| Namespace { kind: kind.into(), path: None });
    Config {
        oci_version: OCI_VERSION.into(),
        process: Some(Process {
            terminal: true,
            user: User::default(),
            args: strings(&["sh"]),
            env: strings(&[
                "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                "TERM=xterm",
            ]),
            cwd: "/".into(),
            capabilities: Some(Capabilities {
                bounding: capabilities.clone(),
                permitted: capabilities.clone(),
                effective: capabilities,
                ..Capabilities::default()
            }),
            rlimits: vec![Rlimit { kind: "RLIMIT_NOFILE".into(), hard: 1024, soft: 1024 }],
            no_new_privileges: true,
            ..Process::default()
        }),
        root: Some(Root { path: "rootfs".into(), readonly: true }),
        hostname: Some("runc".into()),
        mounts: vec![
            mount("/proc", "proc", "proc", &[]),
            mount("/dev", "tmpfs", "tmpfs", &["nosuid", "strictatime", "mode=755", "size=65536k"]),
            mount(
                "/dev/pts",
                "devpts",
                "devpts",
                &["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620", "gid=5"],
            ),
            mount(
                "/dev/shm",
                "tmpfs",
                "shm",
                &["nosuid", "noexec", "nodev", "mode=1777", "size=65536k"],
            ),
            mount("/dev/mqueue", "mqueue", "mqueue", &["nosuid", "noexec", "nodev"]),
            mount("/sys", "sysfs", "sysfs", &["nosuid", "noexec", "nodev", "ro"]),
            mount(
                "/sys/fs/cgroup",
                "cgroup",
                "cgroup",
                &["nosuid", "noexec", "nodev", "relatime", "ro"],
            ),
        ],
        linux: Some(Linux {
            resources: Some(Resources {
                devices: vec![DeviceRule {
                    allow: false,
                    kind: None,
                    major: None,
                    minor: None,
                    access: Some("rwm".into()),
                }],
                ..Resources::default()
            }),
            namespaces: namespaces.to_vec(),
            masked_paths: strings(&[
                "/proc/acpi",
                "/proc/asound",
                "/proc/kcore",
                "/proc/keys",
                "/proc/latency_stats",
                "/proc/timer_list",
                "/proc/timer_stats",
                "/proc/sched_debug",
                "/sys/firmware",
                "/proc/scsi",
            ]),
            readonly_paths: strings(&[
                "/proc/bus",
                "/proc/fs",
                "/proc/irq",
                "/proc/sys",
                "/proc/sysrq-trigger",
            ]),
            ..Linux::default()
        }),
        ..Config::default()
    }
}

/// runc's `ToRootless()`: the network namespace goes (the person's own
/// network is used), a user namespace maps root to `own`, the `gid=` and
/// `uid=` options of mounts go, and the cgroup settings go.
pub fn to_rootless(config: &mut Config, own: Ids) {
    let Some(linux) = config.linux.as_mut() else { return };
    linux.namespaces.retain(|namespace| !matches!(namespace.kind.as_str(), "network" | "user"));
    linux.namespaces.push(Namespace { kind: "user".into(), path: None });
    linux.uid_mappings = vec![IdMapping { container_id: 0, host_id: own.uid, size: 1 }];
    linux.gid_mappings = vec![IdMapping { container_id: 0, host_id: own.gid, size: 1 }];
    linux.resources = None;
    for mount in &mut config.mounts {
        mount.options.retain(|option| !option.starts_with("gid=") && !option.starts_with("uid="));
    }
}

/// The text of `config.json` for `hull spec`, rootless for a person whose
/// numbers are `rootless`.
///
/// # Errors
///
/// If the file cannot be written as JSON, which the example's values
/// cannot cause.
pub fn document(rootless: Option<Ids>) -> Result<String, Fail> {
    let mut config = example();
    if let Some(own) = rootless {
        to_rootless(&mut config, own);
    }
    let mut bytes = Vec::new();
    let formatter = PrettyFormatter::with_indent(b"\t");
    let mut serializer = Serializer::with_formatter(&mut bytes, formatter);
    config.serialize(&mut serializer).map_err(|error| fail(format!("spec: {error}")))?;
    String::from_utf8(bytes).map_err(|error| fail(format!("spec: {error}")))
}

/// Writes `config.json` in `bundle`, the current folder when none is
/// named.
///
/// # Errors
///
/// `File config.json exists. Remove it first`, as runc says it, if the
/// bundle has one; or the failure to write it.
pub fn write(bundle: Option<&Path>, rootless: Option<Ids>) -> Result<(), Fail> {
    let text = document(rootless)?;
    let path = bundle.unwrap_or(Path::new(".")).join(FILE);
    // Mode 0o666 before the umask, as runc's `os.WriteFile` leaves it.
    let mut file = match OpenOptions::new().write(true).create_new(true).mode(0o666).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return Err(fail(format!("File {FILE} exists. Remove it first")));
        }
        Err(error) => return Err(fail(format!("{}: {error}", path.display()))),
    };
    file.write_all(text.as_bytes()).map_err(|error| fail(format!("{}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::hull::plan::{self, Network};

    const OWN: Ids = Ids { uid: 1000, gid: 1001, pid: 4242 };

    fn parsed(rootless: Option<Ids>) -> Value {
        serde_json::from_str(&document(rootless).unwrap()).unwrap()
    }

    #[test]
    fn the_default_file_is_runcs_example() {
        let file = parsed(None);
        assert_eq!(file["ociVersion"], "1.3.0");
        assert_eq!(file["root"], json!({"path": "rootfs", "readonly": true}));
        assert_eq!(file["hostname"], "runc");
        assert_eq!(file["process"]["terminal"], true);
        assert_eq!(file["process"]["args"], json!(["sh"]));
        assert_eq!(file["process"]["user"], json!({"uid": 0, "gid": 0}));
        assert_eq!(file["process"]["cwd"], "/");
        assert_eq!(file["process"]["noNewPrivileges"], true);
        assert_eq!(
            file["process"]["rlimits"],
            json!([{"type": "RLIMIT_NOFILE", "hard": 1024, "soft": 1024}])
        );
        assert_eq!(
            file["process"]["capabilities"]["bounding"],
            json!(["CAP_AUDIT_WRITE", "CAP_KILL", "CAP_NET_BIND_SERVICE"])
        );
        let destinations: Vec<&str> = file["mounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["destination"].as_str().unwrap())
            .collect();
        assert_eq!(
            destinations,
            ["/proc", "/dev", "/dev/pts", "/dev/shm", "/dev/mqueue", "/sys", "/sys/fs/cgroup"]
        );
        let kinds: Vec<&str> = file["linux"]["namespaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["type"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["pid", "network", "ipc", "uts", "mount", "cgroup"]);
        assert_eq!(
            file["linux"]["resources"],
            json!({"devices": [{"allow": false, "access": "rwm"}]})
        );
        assert_eq!(file["linux"]["maskedPaths"].as_array().unwrap().len(), 10);
        assert_eq!(file["linux"]["readonlyPaths"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn the_rootless_file_drops_the_network_and_maps_the_persons_ids() {
        let file = parsed(Some(OWN));
        let kinds: Vec<&str> = file["linux"]["namespaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["type"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["pid", "ipc", "uts", "mount", "cgroup", "user"]);
        assert_eq!(
            file["linux"]["uidMappings"],
            json!([{"containerID": 0, "hostID": 1000, "size": 1}])
        );
        assert_eq!(
            file["linux"]["gidMappings"],
            json!([{"containerID": 0, "hostID": 1001, "size": 1}])
        );
        assert!(file["linux"].get("resources").is_none());
        let pts = file["mounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["destination"] == "/dev/pts")
            .unwrap();
        assert_eq!(
            pts["options"],
            json!(["nosuid", "noexec", "newinstance", "ptmxmode=0666", "mode=0620"])
        );
        let sys =
            file["mounts"].as_array().unwrap().iter().find(|m| m["destination"] == "/sys").unwrap();
        assert_eq!(sys["type"], "sysfs");
    }

    #[test]
    fn the_text_is_tab_indented_with_no_newline_at_its_end() {
        let text = document(None).unwrap();
        assert!(text.starts_with(
            "{\n\t\"ociVersion\": \"1.3.0\",\n\t\"process\": {\n\t\t\"terminal\": true,"
        ));
        assert!(text.ends_with('}'));
    }

    #[test]
    fn the_fields_come_in_the_order_runc_writes_them() {
        let text = document(Some(OWN)).unwrap();
        let at = |name: &str| text.find(&format!("\n\t\"{name}\":")).unwrap();
        assert!(at("ociVersion") < at("process"));
        assert!(at("process") < at("root"));
        assert!(at("root") < at("hostname"));
        assert!(at("hostname") < at("mounts"));
        assert!(at("mounts") < at("linux"));
    }

    #[test]
    fn hull_accepts_both_files_it_writes() {
        for rootless in [None, Some(OWN)] {
            let text = document(rootless).unwrap();
            let plan = plan::from_json(text.as_bytes(), OWN).unwrap();
            assert!(plan.root_read_only);
            assert_eq!(plan.mounts.len(), 7);
            assert!(plan.namespaces.cgroup.is_new());
            assert_eq!(plan.namespaces.user.is_new(), rootless.is_some());
            // runc's file asks for a network of its own, which here is a
            // space on the default segment.
            let space = Network::Space { segment: Some("default".into()), publish: Vec::new() };
            let network = if rootless.is_some() { Network::Host } else { space };
            assert_eq!(plan.network, network);
            assert!(plan.notes.is_empty(), "{:?}", plan.notes);
        }
    }

    /// A folder of its own, removed when the test ends.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn writing_makes_the_file_once() {
        let folder = std::env::temp_dir().join(format!("hull-spec-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let scratch = Scratch(folder);
        write(Some(&scratch.0), Some(OWN)).unwrap();
        let written = std::fs::read_to_string(scratch.0.join("config.json")).unwrap();
        assert_eq!(written, document(Some(OWN)).unwrap());
        let again = write(Some(&scratch.0), None).unwrap_err();
        assert_eq!(again.message, "File config.json exists. Remove it first");
        assert_eq!(std::fs::read_to_string(scratch.0.join("config.json")).unwrap(), written);
    }

    #[test]
    fn writing_to_a_missing_bundle_names_the_path() {
        let missing = Path::new("/nonexistent-hull-bundle");
        let error = write(Some(missing), None).unwrap_err();
        assert!(
            error.message.starts_with("/nonexistent-hull-bundle/config.json: "),
            "{}",
            error.message
        );
    }
}
