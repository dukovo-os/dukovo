// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use serde_json::json;

use super::*;

/// What Podman 6.2.1 on Dukovo wrote for a container of alice's with a
/// secret, which `containers run` made; of the filter, a few rules.
const CONFIG: &str = include_str!("config.dump.json");
const SPEC: &str = include_str!("spec.dump.json");

/// What it wrote for a machine container that alice made, with a port, a
/// folder, a volume, a secret, limits, a health check and a restart policy.
const ROOT_CONFIG: &str = include_str!("root.config.dump.json");
const ROOT_SPEC: &str = include_str!("root.spec.dump.json");

/// Podman's filter as its project ships it, a rule for each capability.
const PROFILE: &str = include_str!("../../hull/podman-seccomp.json");

const ID: &str = "dfb8e465994a1ded958d50984517b230e7df75eb0e4364f3aa878c37c2d23117";
const STORE: &str = "/users/alice/.local/share/containers/storage";

/// The ID of the secret that the container was made with.
const KEEP: &str = "aba05b022aeb90b36de61b93e";
/// And of the machine container's.
const FULL: &str = "a4386a3120c97583c7b693416";

fn parsed(config: &str, spec: &str) -> Dumps {
    let [config, spec] = [config, spec].map(|dump| serde_json::from_str(dump).unwrap());
    Dumps { config, spec }
}

/// Alice's dumps with a volume, a folder and a user more, as `-v` and
/// `--user` give.
fn alices() -> Dumps {
    let Dumps { mut config, mut spec } = parsed(CONFIG, SPEC);
    let volume = json!({"volumeName": "data", "dest": "/data", "options": ["rw", "nosuid"]});
    set(&mut config, "/namedVolumes", json!([volume]));
    for (source, at) in [
        (format!("{STORE}/btrfs-containers/{ID}/userdata/passwd"), "/etc/passwd"),
        (format!("{STORE}/volumes/data/_data"), "/data"),
        ("/users/alice/web".into(), "/web"),
    ] {
        set(&mut spec, "/mounts/-", bind(&source, at));
    }
    Dumps { config, spec }
}

/// A bind mount.
fn bind(source: &str, at: &str) -> Value {
    json!({"destination": at, "type": "bind", "source": source, "options": ["rbind", "Z"]})
}

/// `dumps` checked for alice, or for root when `own` is `None`.
fn judged(dumps: &Dumps, own: Option<(u32, u32)>) -> Result<(), String> {
    let secrets = [("cck-KEEP", KEEP), ("db-PASSWORD", "0c2d"), ("full-PASSWORD", FULL)];
    let secrets = secrets.map(|(name, id)| (name.to_string(), id.to_string())).into();
    let source = |path: &str| match rules::clean_path(path) {
        Some(clean) if clean.starts_with("/users/alice/") => Ok(clean),
        _ => Err(format!("{path} is the system's own")),
    };
    check(dumps, &Allowed { own, source: &source, secrets: &secrets })
}

const ALICE: Option<(u32, u32)> = Some((1000, 1000));

/// Sets the value at `path`, keys and indexes with a `/` before each,
/// in `value`; `-` adds an item to a list.
fn set(value: &mut Value, path: &str, new: Value) {
    let (above, last) = path.rsplit_once('/').unwrap();
    match value.pointer_mut(above).unwrap() {
        Value::Array(items) if last == "-" => items.push(new),
        Value::Array(items) => items[last.parse::<usize>().unwrap()] = new,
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
fn a_machine_container_with_every_option_passes_and_its_folder_is_checked() {
    let mut full = parsed(ROOT_CONFIG, ROOT_SPEC);
    assert_eq!(judged(&full, None), Ok(()));
    set(&mut full.spec, "/mounts/0/source", json!("/system/settings"));
    assert!(judged(&full, None).is_err_and(|why| why.contains("/system/settings")));
}

#[test]
fn a_field_that_nobody_looked_at_refuses_the_file() {
    refuses(
        |dumps| &mut dumps.config,
        vec![
            ("/Privileged", json!(true), "unknown field \"Privileged\""),
            ("/namedvolumes", json!([]), "unknown field \"namedvolumes\""),
            ("/namedVolumes/0/VolumeName", json!("db"), "unknown field \"VolumeName\""),
            ("/secret_env/KEEP/Name", json!("db"), "unknown field \"Name\""),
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
    let elsewhere = format!("/tmp/btrfs-containers/{ID}/userdata/pidfile/x");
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
            ("/secret_env/KEEP/name", json!("db-PASSWORD"), "\"db-PASSWORD\" that it was"),
            ("/secret_env/KEEP/name", json!("gone"), "not among yours"),
            ("/secret_env/KEEP/id", json!("0c2d"), "not among yours"),
            ("/secret_env/KEEP/id", Value::Null, "not among yours"),
            ("/secret_env", json!(["KEEP"]), "is no object"),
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
            ("/linux/devices", json!([{"path": "/dev/fuse"}]), "added device /dev/fuse"),
            ("/linux/devices", json!([{"path": "/data/null"}]), "added device /data/null"),
            (
                "/linux/namespaces/1/path",
                json!("/processes/1/ns/net"),
                "joins the network namespace at",
            ),
            ("/linux/namespaces/0/type", json!("time"), "shares the machine's pid namespace"),
            ("/linux/netDevices", json!({"eth0": {}}), "sets netDevices"),
            ("/linux/rootfsPropagation", json!("shared"), "its mounts are"),
            ("/linux/maskedPaths/1", json!("/x"), "maskedPaths leave out /proc/kcore"),
            ("/linux/readonlyPaths", Value::Null, "readonlyPaths leave out /proc/asound"),
            ("/linux/readonlyPaths/-", json!("/data/s/x"), "readonlyPaths name /data/s/x"),
            ("/linux/readonlyPaths/-", json!("/sys/kernel"), "readonlyPaths name /sys/kernel"),
            ("/linux/maskedPaths/-", json!("/data/s/x"), "maskedPaths name /data/s/x"),
            (
                "/linux/maskedPaths/-",
                json!("/sys/devices/system/cpu/cpu0/../thermal_throttle"),
                "maskedPaths name /sys/devices",
            ),
            ("/linux/seccomp", Value::Null, "no filter of system calls"),
            ("/linux/seccomp/defaultAction", json!("SCMP_ACT_ALLOW"), "no filter of system calls"),
            ("/linux/seccomp/listenerPath", json!("/x"), "sets listenerPath"),
            (
                "/linux/seccomp/syscalls/-",
                json!({"names": ["read", "bpf"], "action": "SCMP_ACT_ALLOW"}),
                "lets bpf through",
            ),
            (
                "/linux/seccomp/syscalls/-",
                json!({"names": ["bpf"], "action": "SCMP_ACT_NOTIFY"}),
                "lets bpf through",
            ),
        ],
    );
}

#[test]
fn a_path_that_podman_hides_on_some_machines_passes() {
    for path in ["/sys/kernel", "/sys/devices/system/cpu/cpu11/thermal_throttle"] {
        let mut dumps = alices();
        set(&mut dumps.spec, "/linux/maskedPaths/-", json!(path));
        assert_eq!(judged(&dumps, ALICE), Ok(()), "{path}");
    }
}

#[test]
fn a_volume_at_dev_shm_hides_no_mount_that_podman_keeps() {
    let mut dumps = alices();
    set(&mut dumps.config, "/namedVolumes/0/dest", json!("/dev/shm"));
    let shm = json!({"destination": "/dev/shm", "type": "tmpfs", "source": "/system/settings",
                     "options": ["bind"]});
    set(&mut dumps.spec, "/mounts/-", shm);
    let refused = judged(&dumps, ALICE).unwrap_err();
    assert!(refused.contains("its mount at /dev/shm: /system/settings"), "{refused}");
}

#[test]
fn a_mount_gives_no_more_than_the_folder_rule() {
    let own = format!("{STORE}/btrfs-containers/{ID}/userdata/passwd");
    let store = format!("{STORE}/db.sql");
    let volume = format!("{STORE}/volumes/other/_data");
    refuses(
        |dumps| &mut dumps.spec,
        vec![
            ("/mounts/-", bind("/system/settings", "/x"), "its mount at /x: /system/settings"),
            ("/mounts/-", bind("/users/alice/../../system", "/x"), "its mount at /x"),
            ("/mounts/-", bind("/system/settings/passwd", "/etc/passwd"), "/etc/passwd: "),
            ("/mounts/-", bind("/system/settings", "/etc/hosts/"), "its mount at /etc/hosts/"),
            ("/mounts/11/source", Value::Null, "its mount at /web"),
            ("/mounts/11/destination", Value::Null, "no destination"),
            ("/mounts/11/uidMappings", json!([{"hostID": 0}]), "sets uidMappings"),
            ("/mounts/11/options/0", json!("U"), "option \"U\""),
            ("/mounts/0/options/0", json!("idmap=uids=0-0-1"), "option \"idmap="),
            ("/mounts/0/options/0", json!("subpath=x"), "option \"subpath=x\""),
            (
                "/mounts/-",
                json!({"destination": "/etc/passwd", "type": "tmpfs", "source": "/system/x"}),
                "is no bind and names /system/x",
            ),
            (
                "/mounts/-",
                json!({"destination": "/dev/shm", "type": "tmpfs", "source": "/system/x"}),
                "is no bind and names /system/x",
            ),
            (
                "/mounts/-",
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
        set(&mut dumps.spec, "/mounts/-", bind(&source, "/x"));
        let refused = check(
            &dumps,
            &Allowed {
                own: ALICE,
                source: &|path| Err(format!("{path} is Podman's")),
                secrets: &BTreeMap::from([("cck-KEEP".to_string(), KEEP.to_string())]),
            },
        )
        .unwrap_err();
        assert!(refused.contains("is Podman's"), "{refused}");
    }
}

#[test]
fn a_persons_ids_are_their_own_and_their_containers() {
    let range = |first: u64, size: u64| json!([{"containerID": 0, "hostID": first, "size": size}]);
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

#[test]
fn the_filter_that_podman_gives_passes_and_its_withheld_calls_are_the_lists() {
    let profile: Value = serde_json::from_str(PROFILE).unwrap();
    let caps = |rule: &Value, when: &str| {
        let caps = rule[when]["caps"].as_array().into_iter().flatten();
        caps.map(|cap| CAPABILITIES.contains(&cap.as_str().unwrap())).collect::<Vec<bool>>()
    };
    let rules = profile["syscalls"].as_array().unwrap().iter().filter(|rule| {
        !caps(rule, "includes").contains(&false) && !caps(rule, "excludes").contains(&true)
    });
    let (mut given, mut withheld) = (Vec::new(), Vec::new());
    for rule in rules {
        let names = rule["names"].as_array().cloned().unwrap_or(vec![rule["name"].clone()]);
        let (action, args) = (&rule["action"], &rule["args"]);
        if action == "SCMP_ACT_ERRNO" && args.as_array().is_none_or(Vec::is_empty) {
            withheld.extend(names.iter().map(|name| name.as_str().unwrap().to_string()));
        }
        given.push(json!({"names": names, "action": action, "args": args}));
    }
    let mut dumps = alices();
    set(&mut dumps.spec, "/linux/seccomp/syscalls", json!(given));
    assert_eq!(judged(&dumps, ALICE), Ok(()));
    // The project's file is older than the Podman of the ports, which lets
    // these through.
    let newer = ["futex_requeue", "futex_wait", "futex_waitv", "futex_wake"];
    withheld.retain(|name| name != "setns" && !newer.contains(&name.as_str()));
    withheld.sort();
    withheld.dedup();
    assert_eq!(withheld.join(" "), WITHHELD);
}
