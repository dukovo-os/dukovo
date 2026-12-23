// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::RefCell;

use super::*;
use crate::containers::spec::{Folder, Port, Spec, Variable};

const NGINX: &str = "docker.io/library/nginx:1.29.3";

fn folder(source: Option<&str>, volume: Option<&str>, target: &str, read_only: bool) -> Folder {
    Folder {
        source: source.map(String::from),
        volume: volume.map(String::from),
        target: target.into(),
        read_only,
    }
}

/// A spec with every field a service takes, as checked: the folders are
/// not on the host that runs the test.
fn full() -> Checked {
    let port = |host, container, protocol| Port { host, container, protocol };
    let spec = Spec {
        image: NGINX.into(),
        command: vec!["nginx".into(), "-g".into(), "daemon off;".into()],
        ports: vec![
            port(8082, 80, Protocol::Tcp),
            port(8082, 53, Protocol::Udp),
            port(8081, 81, Protocol::Tcp),
        ],
        folders: vec![
            folder(Some("/shared/www"), None, "/usr/share/nginx/html", true),
            folder(Some("/users/alice/data"), None, "/data", false),
            folder(Some("/users/alice/data"), None, "/again", true),
            folder(None, Some("cache"), "/var/cache/nginx", false),
        ],
        environment: vec![
            Variable { name: "MODE".into(), value: "quiet".into() },
            Variable { name: "MOTD".into(), value: "a \"b\"\n# made by service add\u{7}".into() },
        ],
        memory: Some(1 << 28),
        processes: Some(512),
        ..Spec::default()
    };
    let given = vec![
        Given::Source("/shared/www".into()),
        Given::Source("/users/alice/data".into()),
        Given::Source("/users/alice/data".into()),
        Given::Volume("cache".into()),
    ];
    Checked { spec, network: Network::Named("front".into()), given }
}

const FULL_FILE: &str = r#"# made by service add
service_version = 3
description = "Container of docker.io/library/nginx:1.29.3"
enabled = false

[container]
image = "docker.io/library/nginx:1.29.3"
asker = "alice"
command = ["nginx", "-g", "daemon off;"]
publish = ["8082:80", "8082:53/udp", "8081:81"]
volumes = ["/shared/www:/usr/share/nginx/html:ro", "/users/alice/data:/data", "/users/alice/data:/again:ro", "cache:/var/cache/nginx"]
environment = { MODE = "quiet", MOTD = "a \"b\"\n# made by service add\u0007" }
network = "front"

# The service's limits, which count Podman with its container.
[limits]
memory = 268435456
threads = 512

[permissions]
network.outbound = true
network.listen = [8081, 8082]
files.read = ["/shared/www"]
files.read-write = ["/users/alice/data"]
"#;

#[test]
fn a_full_spec_becomes_a_file_that_service_check_takes() {
    let checked = full();
    let text = file_text(&checked, "alice", true);
    assert_eq!(text, FULL_FILE);
    let file = service::from_toml(&text).unwrap();
    file.check_container_places("web").unwrap();
    let container = file.container.unwrap();
    assert_eq!(container.asker.as_deref(), Some("alice"));
    assert_eq!(container.environment[1].1, "a \"b\"\n# made by service add\u{7}");
    assert_eq!(text.lines().filter(|line| *line == MARK).count(), 1);
    assert_eq!(
        permission_words(&checked, true),
        [
            "listens on port 8081",
            "listens on port 8082",
            "reads /shared/www",
            "reads and changes /users/alice/data",
            "connects out",
        ]
    );
}

#[test]
fn a_spec_of_an_image_alone_asks_to_connect_out_or_nothing() {
    let spec = Spec { image: NGINX.into(), ..Spec::default() };
    let checked = Checked { spec, network: Network::Default, given: Vec::new() };
    assert!(
        file_text(&checked, "alice", true).ends_with("[permissions]\nnetwork.outbound = true\n")
    );
    let closed = file_text(&checked, "alice", false);
    assert!(!closed.contains("[permissions]") && !closed.contains("[limits]"), "{closed}");
    service::from_toml(&closed).unwrap();
    assert!(permission_words(&checked, false).is_empty());
}

/// A folder of the four [`Places`], made empty.
fn places(test: &str) -> (PathBuf, Places) {
    let base = std::env::temp_dir().join(format!("service-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let places = Places {
        services: base.join("services"),
        defaults: base.join("defaults"),
        good: base.join("good"),
        states: base.join("states"),
    };
    for folder in [&places.services, &places.defaults, &places.good, &places.states] {
        fs::create_dir_all(folder).unwrap();
    }
    (base, places)
}

fn request<'a>(name: &'a str, spec: &'a str, dry_run: bool) -> Add<'a> {
    Add { name, spec, outbound: true, dry_run, json: false }
}

fn caller() -> Caller {
    Caller { uid: 0, asker: 0, home: None }
}

fn spec_of(rest: &str) -> String {
    format!(r#"{{"image": "{NGINX}"{rest}}}"#)
}

#[test]
fn add_writes_once_and_a_dry_run_writes_nothing() {
    let (base, places) = places("add");
    let spec = spec_of(r#", "ports": [{"host": 8082, "container": 80}]"#);
    let looked = add_in(&places, &request("web", &spec, true), &caller()).unwrap();
    assert!(looked.text.contains("network.listen = [8082]"), "{}", looked.text);
    assert!(looked.text.contains("\nasker = \"root\"\n"), "{}", looked.text);
    let shown = serde_json::to_value(review(&looked)).unwrap();
    assert_eq!(shown["changed"], false);
    assert_eq!((shown["file"].as_str(), looked.permissions.len()), (Some(&*looked.text), 2));
    assert!(!looked.environment);
    assert_eq!(fs::read_dir(&places.services).unwrap().count(), 0);

    let added = add_in(&places, &request("web", &spec, false), &caller()).unwrap();
    assert_eq!(fs::read_to_string(&added.path).unwrap(), added.text);
    assert_eq!(added.text, looked.text);
    for dry_run in [false, true] {
        let again = add_in(&places, &request("web", &spec, dry_run), &caller()).unwrap_err();
        assert!(again.message.ends_with("(CTR-106)"), "{}", again.message);
    }
    fs::write(places.defaults.join("sshd.toml"), "").unwrap();
    let system = add_in(&places, &request("sshd", &spec, false), &caller()).unwrap_err();
    assert!(system.message.ends_with("(CTR-106)"), "{}", system.message);
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn add_refuses_what_a_service_does_not_take_and_says_why() {
    let (base, places) = places("refuse");
    for (rest, why) in [
        (r#", "name": "x""#, "called service-web"),
        (r#", "restart": "always""#, "Spark restarts a service"),
        (r#", "health": {"command": ["true"], "every": 5}"#, "health is not taken"),
        (r#", "secret_names": ["TOKEN"]"#, "no secrets"),
        (r#", "network": "host""#, "machine's network"),
        (r#", "cpus": 1"#, "cpus is not taken"),
        (r#", "folders": [{"source": "/system/settings", "target": "/s"}]"#, "CTR-110"),
        // What only `service check` knows.
        (r#", "network": "bridge""#, "network modes"),
        (r#", "network": "none", "ports": [{"host": 8082, "container": 80}]"#, "needs a network"),
    ] {
        let spec = spec_of(rest);
        let refused = add_in(&places, &request("web", &spec, false), &caller()).unwrap_err();
        assert!(refused.message.contains(why), "{rest}: {}", refused.message);
    }
    let id = r#"{"image": "0123456789ab"}"#;
    let refused = add_in(&places, &request("web", id, false), &caller()).unwrap_err();
    assert!(refused.message.contains("in full"), "{}", refused.message);
    let name = add_in(&places, &request("../web", &spec_of(""), false), &caller()).unwrap_err();
    assert!(name.usage, "{}", name.message);
    assert_eq!(fs::read_dir(&places.services).unwrap().count(), 0);
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn add_takes_its_options() {
    let words = |items: &[&str]| items.iter().map(ToString::to_string).collect::<Vec<_>>();
    let all =
        words(&["web", "--container", "--spec", "{}", "--no-outbound", "--dry-run", "--json"]);
    let want = Add { name: "web", spec: "{}", outbound: false, dry_run: true, json: true };
    assert_eq!(add_options(&all).unwrap(), want);
    for wrong in [
        &["web", "--spec", "{}"][..],
        &["web", "--container"],
        &["web", "--container", "--spec"],
        &["--container", "--spec", "{}"],
        &["web", "api", "--container", "--spec", "{}"],
        &["web", "--container", "--spec", "{}", "--force"],
    ] {
        assert!(add_options(&words(wrong)).unwrap_err().usage, "{wrong:?}");
    }
}

#[test]
fn remove_takes_only_a_file_that_add_wrote() {
    let (base, places) = places("remove");
    let stopped = RefCell::new(Vec::new());
    let stop = |name: &str| {
        stopped.borrow_mut().push(name.to_string());
        Ok(())
    };
    let container =
        format!("service_version = 3\ndescription = \"x\"\n[container]\nimage = \"{NGINX}\"\n");
    let plain = format!("{MARK}\nservice_version = 1\nprogram = \"/system/commands/true\"\n");
    for text in [&container, &plain] {
        fs::write(places.file("web"), text).unwrap();
        let refused = remove_in(&places, "web", true, &stop).unwrap_err().message;
        assert!(refused.contains("so it is not removed"), "{refused}");
        assert!(places.file("web").exists());
    }
    let gone = remove_in(&places, "api", false, &stop).unwrap_err().message;
    assert!(gone.ends_with("(CTR-103)"), "{gone}");
    assert!(stopped.borrow().is_empty());

    let ours = format!("{MARK}\n{container}");
    let over = places.services.join(service::OVERRIDES);
    let state = places.states.join("web");
    let files = [places.file("web"), over.join("web.toml"), places.good.join("web.toml")];
    for forget in [false, true] {
        fs::create_dir_all(&over).unwrap();
        fs::create_dir_all(state.join("storage/volumes")).unwrap();
        fs::write(state.join("storage/volumes/kept"), "x").unwrap();
        for file in &files {
            fs::write(file, &ours).unwrap();
        }
        remove_in(&places, "web", forget, &stop).unwrap();
        assert!(files.iter().all(|file| !file.exists()));
        assert_eq!(state.exists(), !forget);
    }
    assert_eq!(*stopped.borrow(), ["web", "web"]);

    // What an earlier removal left is still there to forget, and no folder
    // but one that a container service left.
    fs::create_dir_all(state.join("storage")).unwrap();
    assert!(remove_in(&places, "web", false, &stop).is_err());
    let default = places.defaults.join("web.toml");
    fs::write(&default, "").unwrap();
    assert!(remove_in(&places, "web", true, &stop).is_err());
    fs::remove_file(&default).unwrap();
    remove_in(&places, "web", true, &stop).unwrap();
    assert!(!state.exists());
    fs::create_dir_all(places.states.join("alerts")).unwrap();
    assert!(remove_in(&places, "alerts", true, &stop).is_err());
    assert!(places.states.join("alerts").exists());

    // A service that does not stop keeps its file.
    fs::write(places.file("web"), &ours).unwrap();
    let busy = |_: &str| Err(fail("web goes on stopping".into()));
    assert!(remove_in(&places, "web", false, &busy).is_err());
    assert!(places.file("web").exists());
    fs::remove_dir_all(&base).unwrap();
}
