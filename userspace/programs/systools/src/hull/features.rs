// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull features`: runtime-spec's features structure (ADR 0635), which
//! tells a caller such as Podman what `config.json` Hull accepts.
//!
//! Every list in it comes from the table the check of `config.json` reads
//! ([`super::plan::NAMESPACES`], [`super::plan::JOINABLE`],
//! [`super::plan::SYSCTLS`], [`super::plan::MOUNT_OPTIONS`],
//! [`super::plan::CAPABILITIES`] and [`Hooks::kinds`]), so what Hull
//! says it accepts is what it accepts. The seccomp names come from the
//! seccomp compiler's own tables ([`seccomp::support`]).
//!
//! The structure describes the runtime, not the machine it runs on, as
//! runtime-spec asks. The cgroup entry says cgroup v2 only, from the
//! domain's own files; AppArmor, SELinux, Intel RDT and id mapped mounts
//! are off, since Hull refuses the fields that use them (`plan.rs` names
//! each), and memory policy is absent for the same reason.
//!
//! The specification's structure has no place for the namespaces a path
//! can join, for the kernel parameters, for the `linux.resources.cpu`
//! fields Hull takes or for the commands beyond the lifecycle's, so Hull
//! lists them in `annotations`: `org.dukovo.hull.namespace-paths`,
//! `org.dukovo.hull.sysctls`, `org.dukovo.hull.cpu-fields` and
//! `org.dukovo.hull.commands`, comma-separated.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Serializer;
use serde_json::ser::PrettyFormatter;

use super::config::Hooks;
use super::plan::{CAPABILITIES, CPU_FIELDS, JOINABLE, MOUNT_OPTIONS, NAMESPACES, SYSCTLS};
use super::seccomp;
use crate::util::{Fail, fail};

/// The oldest `ociVersion` Hull reads.
const VERSION_MIN: &str = "1.0.0";
/// The newest `ociVersion` the features structure names: the specification
/// Hull follows.
const VERSION_MAX: &str = "1.3.0";

/// What `hull --version` prints: Hull's version and the specification it
/// follows, in the lines runc prints, whose first Podman shows.
pub fn version_text() -> String {
    format!("hull version {}\nspec: {VERSION_MAX}\n", env!("CARGO_PKG_VERSION"))
}

/// The commands Hull has beyond what runc's lifecycle needs: what `pause`
/// and `ps` are for a caller that asks.
const COMMANDS: [&str; 3] = ["pause", "resume", "ps"];

/// The structure `hull features` prints.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Features {
    oci_version_min: String,
    oci_version_max: String,
    hooks: Vec<String>,
    mount_options: Vec<String>,
    linux: Linux,
    annotations: BTreeMap<String, String>,
    potentially_unsafe_config_annotations: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Linux {
    namespaces: Vec<String>,
    capabilities: Vec<String>,
    cgroup: Cgroup,
    seccomp: Seccomp,
    apparmor: Enabled,
    selinux: Enabled,
    intel_rdt: Enabled,
    mount_extensions: MountExtensions,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // the specification's own five flags
struct Cgroup {
    v1: bool,
    v2: bool,
    systemd: bool,
    systemd_user: bool,
    rdma: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Seccomp {
    enabled: bool,
    actions: Vec<String>,
    operators: Vec<String>,
    archs: Vec<String>,
    known_flags: Vec<String>,
    supported_flags: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Enabled {
    enabled: bool,
}

#[derive(Debug, Serialize)]
struct MountExtensions {
    idmap: Enabled,
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_string()).collect()
}

/// The structure for this Hull.
#[must_use]
pub fn features() -> Features {
    let seccomp = seccomp::support();
    let hooks = Hooks::default().kinds().iter().map(|(name, _)| (*name).to_string()).collect();
    Features {
        oci_version_min: VERSION_MIN.into(),
        oci_version_max: VERSION_MAX.into(),
        hooks,
        mount_options: names(&MOUNT_OPTIONS),
        linux: Linux {
            namespaces: names(&NAMESPACES),
            capabilities: names(&CAPABILITIES),
            cgroup: Cgroup {
                v1: false,
                v2: true,
                systemd: false,
                systemd_user: false,
                rdma: false,
            },
            seccomp: Seccomp {
                enabled: true,
                actions: seccomp.actions,
                operators: seccomp.operators,
                archs: seccomp.archs,
                known_flags: seccomp.known_flags,
                supported_flags: seccomp.supported_flags,
            },
            apparmor: Enabled { enabled: false },
            selinux: Enabled { enabled: false },
            intel_rdt: Enabled { enabled: false },
            mount_extensions: MountExtensions { idmap: Enabled { enabled: false } },
        },
        annotations: BTreeMap::from([
            ("org.dukovo.hull.version".to_string(), env!("CARGO_PKG_VERSION").to_string()),
            ("org.dukovo.hull.namespace-paths".to_string(), JOINABLE.join(",")),
            ("org.dukovo.hull.sysctls".to_string(), SYSCTLS.map(|(key, _)| key).join(",")),
            ("org.dukovo.hull.cpu-fields".to_string(), CPU_FIELDS.join(",")),
            ("org.dukovo.hull.commands".to_string(), COMMANDS.join(",")),
        ]),
        potentially_unsafe_config_annotations: Vec::new(),
    }
}

/// The structure as `hull features` prints it: JSON indented by 4 spaces,
/// as runc's encoder writes it, with a newline at the end.
///
/// # Errors
///
/// If the structure cannot be written as JSON.
pub fn json(features: &Features) -> Result<String, Fail> {
    let mut bytes = Vec::new();
    let formatter = PrettyFormatter::with_indent(b"    ");
    let mut serializer = Serializer::with_formatter(&mut bytes, formatter);
    features.serialize(&mut serializer).map_err(|error| fail(format!("features: {error}")))?;
    bytes.push(b'\n');
    String::from_utf8(bytes).map_err(|error| fail(format!("features: {error}")))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::hull::plan::{self, Ids, Plan};

    fn document() -> Value {
        serde_json::from_str(&json(&features()).unwrap()).unwrap()
    }

    #[test]
    fn the_version_names_hull_first_and_the_specification_second() {
        let text = version_text();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [format!("hull version {}", env!("CARGO_PKG_VERSION")).as_str(), "spec: 1.3.0"]
        );
        assert_eq!(document()["ociVersionMax"], "1.3.0");
    }

    /// The type of a field in runtime-spec's features.md and
    /// features-linux.md.
    enum Shape {
        Text,
        Flag,
        TextList,
        TextMap,
        Object(&'static [(&'static str, Shape, bool)]),
    }

    const ENABLED: Shape = Shape::Object(&[("enabled", Shape::Flag, false)]);

    /// features.md: each field, its type, and whether it is required.
    const FEATURES: Shape = Shape::Object(&[
        ("ociVersionMin", Shape::Text, true),
        ("ociVersionMax", Shape::Text, true),
        ("hooks", Shape::TextList, false),
        ("mountOptions", Shape::TextList, false),
        (
            "linux",
            Shape::Object(&[
                ("namespaces", Shape::TextList, false),
                ("capabilities", Shape::TextList, false),
                (
                    "cgroup",
                    Shape::Object(&[
                        ("v1", Shape::Flag, false),
                        ("v2", Shape::Flag, false),
                        ("systemd", Shape::Flag, false),
                        ("systemdUser", Shape::Flag, false),
                        ("rdma", Shape::Flag, false),
                    ]),
                    false,
                ),
                (
                    "seccomp",
                    Shape::Object(&[
                        ("enabled", Shape::Flag, false),
                        ("actions", Shape::TextList, false),
                        ("operators", Shape::TextList, false),
                        ("archs", Shape::TextList, false),
                        ("knownFlags", Shape::TextList, false),
                        ("supportedFlags", Shape::TextList, false),
                    ]),
                    false,
                ),
                ("apparmor", ENABLED, false),
                ("selinux", ENABLED, false),
                ("intelRdt", ENABLED, false),
                ("mountExtensions", Shape::Object(&[("idmap", ENABLED, false)]), false),
            ]),
            false,
        ),
        ("annotations", Shape::TextMap, false),
        ("potentiallyUnsafeConfigAnnotations", Shape::TextList, false),
    ]);

    /// Checks `value` against `shape`, naming the first field that is
    /// not in the specification, is the wrong type, or is missing.
    fn conforms(path: &str, value: &Value, shape: &Shape) -> Result<(), String> {
        match (shape, value) {
            (Shape::Text, Value::String(_)) | (Shape::Flag, Value::Bool(_)) => Ok(()),
            (Shape::TextList, Value::Array(items)) => items
                .iter()
                .all(Value::is_string)
                .then_some(())
                .ok_or_else(|| format!("{path} has an entry that is not a string")),
            (Shape::TextMap, Value::Object(fields)) => fields
                .values()
                .all(Value::is_string)
                .then_some(())
                .ok_or_else(|| format!("{path} has a value that is not a string")),
            (Shape::Object(fields), Value::Object(members)) => {
                for name in members.keys() {
                    if !fields.iter().any(|(known, _, _)| known == name) {
                        return Err(format!("{path}.{name} is not in the specification"));
                    }
                }
                for (name, shape, required) in *fields {
                    match members.get(*name) {
                        Some(member) => conforms(&format!("{path}.{name}"), member, shape)?,
                        None if *required => return Err(format!("{path}.{name} is missing")),
                        None => {}
                    }
                }
                Ok(())
            }
            _ => Err(format!("{path} has the wrong type")),
        }
    }

    #[test]
    fn the_structure_has_the_shape_runtime_spec_gives_it() {
        assert_eq!(conforms("features", &document(), &FEATURES), Ok(()));
    }

    #[test]
    fn the_checker_finds_a_field_the_specification_lacks_and_a_wrong_type() {
        let mut extra = document();
        extra["linux"]["cgroup"]["v3"] = Value::Bool(true);
        assert_eq!(
            conforms("features", &extra, &FEATURES),
            Err("features.linux.cgroup.v3 is not in the specification".into())
        );
        let mut wrong = document();
        wrong["ociVersionMax"] = Value::from(3);
        assert_eq!(
            conforms("features", &wrong, &FEATURES),
            Err("features.ociVersionMax has the wrong type".into())
        );
        let mut missing = document();
        missing.as_object_mut().unwrap().remove("ociVersionMin");
        assert_eq!(
            conforms("features", &missing, &FEATURES),
            Err("features.ociVersionMin is missing".into())
        );
    }

    #[test]
    fn hull_says_what_the_design_says_it_is() {
        let document = document();
        assert_eq!(document["ociVersionMin"], "1.0.0");
        assert_eq!(document["ociVersionMax"], "1.3.0");
        assert_eq!(document["potentiallyUnsafeConfigAnnotations"], Value::Array(Vec::new()));
        let linux = &document["linux"];
        assert_eq!(linux["cgroup"]["v2"], true);
        assert_eq!(linux["cgroup"]["v1"], false);
        assert_eq!(linux["cgroup"]["systemd"], false);
        assert_eq!(linux["apparmor"]["enabled"], false);
        assert_eq!(linux["selinux"]["enabled"], false);
        assert_eq!(linux["seccomp"]["enabled"], true);
    }

    #[test]
    fn the_cpu_fields_and_the_commands_beyond_the_lifecycle_are_annotations() {
        let annotations = &document()["annotations"];
        assert_eq!(
            annotations["org.dukovo.hull.cpu-fields"],
            "shares,quota,period,burst,cpus,mems,idle"
        );
        assert_eq!(annotations["org.dukovo.hull.commands"], "pause,resume,ps");
    }

    #[test]
    fn the_seccomp_lists_are_what_the_compiler_reads() {
        let document = document();
        let seccomp = &document["linux"]["seccomp"];
        let support = seccomp::support();
        assert_eq!(strings(&seccomp["actions"]), support.actions);
        assert_eq!(strings(&seccomp["operators"]), support.operators);
        assert_eq!(strings(&seccomp["archs"]), support.archs);
        assert_eq!(strings(&seccomp["knownFlags"]), support.known_flags);
        assert_eq!(strings(&seccomp["supportedFlags"]), support.supported_flags);
    }

    fn profile(action: &str, operator: &str, architecture: &str, flag: &str) -> String {
        serde_json::json!({
            "defaultAction": action,
            "architectures": [architecture],
            "flags": [flag],
            "syscalls": [{
                "names": ["read"],
                "action": "SCMP_ACT_ALLOW",
                "args": [{ "index": 0, "value": 1, "valueTwo": 1, "op": operator }],
            }],
        })
        .to_string()
    }

    #[test]
    fn every_name_the_features_list_is_taken_by_the_compiler() {
        let document = document();
        let seccomp = &document["linux"]["seccomp"];
        let first = |list: &str| strings(&seccomp[list])[0].clone();
        for action in strings(&seccomp["actions"]) {
            let text = profile(&action, &first("operators"), &first("archs"), &first("knownFlags"));
            assert!(seccomp::Profile::from_json(&text).is_ok(), "{action}");
        }
        for operator in strings(&seccomp["operators"]) {
            let text = profile(&first("actions"), &operator, &first("archs"), &first("knownFlags"));
            assert!(seccomp::Profile::from_json(&text).is_ok(), "{operator}");
        }
        for flag in strings(&seccomp["supportedFlags"]) {
            let text = profile(&first("actions"), &first("operators"), &first("archs"), &flag);
            assert!(seccomp::Profile::from_json(&text).is_ok(), "{flag}");
        }
    }

    #[test]
    fn a_known_flag_that_is_not_supported_is_refused_by_the_compiler() {
        let document = document();
        let seccomp = &document["linux"]["seccomp"];
        let supported = strings(&seccomp["supportedFlags"]);
        let known = strings(&seccomp["knownFlags"]);
        let refused: Vec<_> = known.iter().filter(|flag| !supported.contains(flag)).collect();
        assert!(!refused.is_empty());
        for flag in refused {
            let text = profile("SCMP_ACT_ALLOW", "SCMP_CMP_EQ", "SCMP_ARCH_X86_64", flag);
            assert!(seccomp::Profile::from_json(&text).is_err(), "{flag}");
        }
    }

    #[test]
    fn an_architecture_the_features_list_changes_the_filter() {
        let document = document();
        let archs = strings(&document["linux"]["seccomp"]["archs"]);
        let program = |arch: &str| {
            let text = profile("SCMP_ACT_ALLOW", "SCMP_CMP_EQ", arch, "SECCOMP_FILTER_FLAG_LOG");
            seccomp::Profile::from_json(&text).unwrap().compile().unwrap().instructions
        };
        let unnamed = program("SCMP_ARCH_NO_SUCH");
        for arch in archs.iter().filter(|arch| *arch != "SCMP_ARCH_X86_64") {
            assert_ne!(program(arch), unnamed, "{arch}");
        }
        assert_eq!(program("SCMP_ARCH_X86_64"), unnamed);
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn the_lists_are_the_tables_the_checks_read() {
        let document = document();
        assert_eq!(strings(&document["linux"]["namespaces"]), NAMESPACES);
        assert_eq!(strings(&document["linux"]["capabilities"]), CAPABILITIES);
        assert_eq!(strings(&document["mountOptions"]), MOUNT_OPTIONS);
        assert_eq!(
            strings(&document["hooks"]),
            [
                "prestart",
                "createRuntime",
                "createContainer",
                "startContainer",
                "poststart",
                "poststop"
            ]
        );
    }

    fn plan_of(text: &str) -> Result<Plan, plan::ConfigError> {
        plan::from_json(text.as_bytes(), Ids { uid: 1, gid: 1, pid: 4242 })
    }

    #[test]
    fn everything_the_structure_lists_is_accepted_by_a_config() {
        let document = document();
        for version in [&document["ociVersionMin"], &document["ociVersionMax"]] {
            let text = format!(
                r#"{{"ociVersion": {version}, "root": {{"path": "r"}},
                    "process": {{"cwd": "/", "args": ["x"]}}}}"#
            );
            assert!(plan_of(&text).is_ok(), "{version}");
        }
        let namespaces: Vec<String> = strings(&document["linux"]["namespaces"])
            .iter()
            .map(|kind| format!(r#"{{"type": "{kind}"}}"#))
            .collect();
        let options = strings(&document["mountOptions"]);
        let capabilities = strings(&document["linux"]["capabilities"]);
        let text = format!(
            r#"{{"ociVersion": "1.3.0", "root": {{"path": "r"}},
                "mounts": [{{"destination": "/d", "source": "/s", "options": {options:?}}}],
                "process": {{"cwd": "/", "args": ["x"],
                             "capabilities": {{"bounding": {capabilities:?}}}}},
                "hostname": "h",
                "linux": {{"namespaces": [{}],
                           "uidMappings": [{{"containerID": 0, "hostID": 1, "size": 1}}],
                           "gidMappings": [{{"containerID": 0, "hostID": 1, "size": 1}}]}}}}"#,
            namespaces.join(",")
        );
        let plan = plan_of(&text).unwrap();
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    }

    #[test]
    fn the_namespace_paths_and_sysctls_the_features_list_are_accepted() {
        let document = document();
        let listed = |name: &str| -> Vec<String> {
            document["annotations"][name].as_str().unwrap().split(',').map(str::to_string).collect()
        };
        let joinable = listed("org.dukovo.hull.namespace-paths");
        let types = strings(&document["linux"]["namespaces"]);
        assert_eq!(joinable, JOINABLE);
        // Every type but the mount namespace is joined by its path.
        assert_eq!(joinable, ["cgroup", "ipc", "network", "pid", "user", "uts"]);
        assert!(types.iter().any(|kind| kind == "mount"));
        for kind in &types {
            let name = match kind.as_str() {
                "mount" => "mnt",
                "network" => "net",
                other => other,
            };
            let text = format!(
                r#"{{"ociVersion": "1.3.0", "root": {{"path": "r"}},
                    "process": {{"cwd": "/", "args": ["x"]}},
                    "linux": {{"namespaces": [{{"type": "{kind}", "path": "/proc/77/ns/{name}"}}]}}}}"#
            );
            // A type the features list as joinable by path is accepted;
            // one they do not is refused, with the reason.
            assert_eq!(plan_of(&text).is_ok(), joinable.contains(kind), "{kind}");
        }
        let keys = listed("org.dukovo.hull.sysctls");
        assert_eq!(keys, SYSCTLS.map(|(key, _)| key));
        for key in keys {
            let value = if key.ends_with("forward") { "1" } else { "1024 2048" };
            let value = if key.ends_with("start") { "1024" } else { value };
            let text = format!(
                r#"{{"ociVersion": "1.3.0", "root": {{"path": "r"}},
                    "process": {{"cwd": "/", "args": ["x"]}},
                    "linux": {{"namespaces": [{{"type": "network"}}],
                               "sysctl": {{"{key}": "{value}"}}}}}}"#
            );
            assert!(plan_of(&text).is_ok(), "{key}");
        }
    }

    #[test]
    fn the_json_is_indented_by_four_spaces_and_ends_in_a_newline() {
        let text = json(&features()).unwrap();
        assert!(text.starts_with(
            "{\n    \"ociVersionMin\": \"1.0.0\",\n    \"ociVersionMax\": \"1.3.0\",\n"
        ));
        assert!(text.ends_with("}\n"));
    }
}
