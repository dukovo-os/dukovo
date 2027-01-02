// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

extern crate std;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};

use super::locate::{Step, locate};
use super::*;

/// The security design's worked examples of manifest version 1.
const EXAMPLES: &[(&str, &str)] = &[
    ("nginx", include_str!("examples/nginx.json")),
    ("postgresql", include_str!("examples/postgresql.json")),
    ("git", include_str!("examples/git.json")),
    ("irssi", include_str!("examples/irssi.json")),
    ("node", include_str!("examples/node-version-2.json")),
];

/// Its examples of what later versions bring.
const LATER: &[(&str, &str)] = &[("photos", include_str!("examples/photos-version-3.json"))];

/// A manifest with the fields it must have, then `more`, which starts
/// with a comma.
fn with(more: &str) -> String {
    format!(
        r#"{{
  "manifest_version": 1,
  "id": "org.example.app",
  "name": "App",
  "summary": "Does things",
  "version": "1.0",
  "publisher": {{ "name": "Example" }},
  "license": "MIT",
  "requires_os": "1.0",
  "architectures": ["x86_64"],
  "programs": {{ "app": {{ "path": {{ "x86_64": "bin/app" }} }} }}{more}
}}
"#
    )
}

/// The errors `text` gets, each as `bundle check` says it.
fn errors(text: &str) -> Vec<String> {
    match from_json(text) {
        Ok(_) => vec![],
        Err(errors) => errors.iter().map(ToString::to_string).collect(),
    }
}

/// The one error `text` gets.
fn error(text: &str) -> String {
    let errors = errors(text);
    assert_eq!(errors.len(), 1, "{text}: {errors:?}");
    errors.into_iter().next().unwrap_or_default()
}

#[test]
fn the_worked_examples_read() {
    for (name, text) in EXAMPLES {
        let manifest = from_json(text).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(manifest.id.0.ends_with(&format!(".{name}")), "{name}");
        assert_eq!(manifest.architectures, [Arch::X86_64]);
        assert!(manifest.notes().is_empty(), "{name}: {:?}", manifest.notes());
    }
    let nginx = from_json(EXAMPLES[0].1).unwrap();
    assert_eq!(nginx.version.0, "1.27.3");
    assert_eq!(nginx.publisher.url.as_ref().map(|u| u.0.as_str()), Some("https://dukovo.org"));
    let service = &nginx.services[0];
    assert_eq!(service.arguments, ["-g", "daemon off;"]);
    assert_eq!(service.account.as_ref().map(|a| a.0.as_str()), Some("nginx"));
    assert_eq!(service.restart, Restart::OnFailure);
    assert_eq!(service.limits.memory, Some(512 << 20));
    assert_eq!(service.limits.open_files, Some(65536));
    assert_eq!(service.limits.cpu_weight, 100);
    assert_eq!(service.start, Start::WhenEnabled);
    let listen = nginx.permissions.get("network.listen").unwrap();
    assert_eq!(listen.need, Need::Required);
    assert_eq!(listen.ports.iter().map(ToString::to_string).collect::<Vec<_>>(), ["80", "443"]);
    let shared = nginx.permissions.get("files.shared").unwrap();
    assert_eq!(shared.folders, [("www".to_string(), Access::Read)]);
    assert_eq!(nginx.uses[0].interface.as_ref().unwrap().0, "dukovo.certificates/1");
    assert_eq!(nginx.data, Data { settings: true, cache: true, ..Data::default() });

    let postgres = from_json(EXAMPLES[1].1).unwrap();
    assert_eq!(postgres.programs.len(), 4);
    assert_eq!(postgres.provides[0].socket.as_ref().map(|s| s.0.as_str()), Some("postgresql"));
    assert_eq!(postgres.provides[0].to, To::Approved);

    let irssi = from_json(EXAMPLES[3].1).unwrap();
    let folder = irssi.permissions.get("files.folder").unwrap();
    assert_eq!(folder.folders, [("downloads".to_string(), Access::ReadWrite)]);
    assert_eq!(irssi.commands[0].runs_with, RunsWith::Sandbox);
}

#[test]
fn a_later_version_is_refused_for_what_it_is() {
    for (name, text) in LATER {
        assert_eq!(
            error(text),
            "line 2: this bundle is for manifest version 3, and this Dukovo reads version 2: \
             update Dukovo to install it",
            "{name}"
        );
    }
    assert_eq!(
        error(&with("").replace("\"manifest_version\": 1", "\"manifest_version\": 0")),
        "line 2: manifest_version is 1 to 2, not 0"
    );
    assert_eq!(
        error(&with("").replace("\"manifest_version\": 1", "\"manifest_version\": \"1\"")),
        "line 2: manifest_version is 1 to 2, not \"1\""
    );
    assert_eq!(
        error(&with("").replace("\"manifest_version\": 1,", "")),
        "it has no manifest_version: add \"manifest_version\": 2"
    );
    // Version 1 and version 2 read alike.
    let one = from_json(&with("")).unwrap();
    let two = from_json(&version_two("")).unwrap();
    assert_eq!((one.manifest_version, two.manifest_version), (1, 2));
    assert_eq!((one.runtime, two.runtime), (Runtime::Native, Runtime::Native));
}

/// [`with`], in manifest version 2.
fn version_two(more: &str) -> String {
    with(more).replace("\"manifest_version\": 1", "\"manifest_version\": 2")
}

#[test]
fn a_linux_bundle_says_so_in_version_2() {
    let linux = from_json(&version_two(",\n  \"runtime\": \"linux\"")).unwrap();
    assert_eq!(linux.runtime, Runtime::Linux);
    let native = from_json(&version_two(",\n  \"runtime\": \"native\"")).unwrap();
    assert_eq!(native.runtime, Runtime::Native);
    assert_eq!(
        error(&with(",\n  \"runtime\": \"linux\"")),
        "line 12: runtime comes with manifest version 2: make manifest_version 2"
    );
    assert!(
        error(&version_two(",\n  \"runtime\": \"windows\"")).contains("native"),
        "an unknown runtime names the known ones"
    );
    let service = r#",
  "runtime": "linux",
  "services": [ { "name": "app", "program": "app" } ]"#;
    assert!(error(&version_two(service)).contains("a Linux bundle runs no services yet"));
    let serial = r#",
  "runtime": "linux",
  "permissions": { "devices.serial": { "need": "optional", "why": "It talks to boards" } }"#;
    assert!(
        error(&version_two(serial))
            .ends_with("a Linux bundle's programs are not given devices.serial yet")
    );
    let native = serial.replace("\"linux\"", "\"native\"");
    assert!(from_json(&version_two(&native)).is_ok());
    // memory.jit, asked at install, in either version.
    let jit = r#",
  "permissions": { "memory.jit": { "need": "required", "why": "It compiles as it runs" } }"#;
    for text in [with(jit), version_two(jit)] {
        let manifest = from_json(&text).unwrap();
        assert!(manifest.permissions.get("memory.jit").is_some());
    }
    let asked = permissions::find("memory.jit").unwrap();
    assert_eq!((asked.tier, asked.reserved_until), (permissions::Tier::AtInstall, None));
}

#[test]
fn what_a_manifest_leaves_out() {
    let manifest = from_json(&with("")).unwrap();
    assert!(manifest.description.is_none() && manifest.source.is_none());
    assert!(manifest.commands.is_empty() && manifest.services.is_empty());
    assert!(manifest.permissions.0.is_empty() && manifest.provides.is_empty());
    assert_eq!(manifest.data, Data::default());
    assert_eq!(manifest.requires_os, OsVersion(1, 0, 0));
    for key in REQUIRED.iter().filter(|k| **k != "manifest_version") {
        // The field renamed to a vendor's own, which is read past.
        let text = with("").replace(&format!("\n  \"{key}\":"), &format!("\n  \"x-{key}\":"));
        assert_eq!(error(&text), format!("it has no {key}; manifest.json(5) says what it holds"));
    }
}

#[test]
fn unknown_reserved_and_vendor_fields() {
    assert_eq!(
        error(&with(",\n  \"lines\": 3")),
        "line 12: lines is not a field of a manifest; manifest.json(5) lists them, and a \
         vendor's own fields start with x-"
    );
    assert_eq!(
        error(&with(",\n  \"display\": {}")),
        "line 12: display comes in a later manifest version: version 2 reserves its name"
    );
    for reserved in RESERVED {
        assert!(error(&with(&format!(",\n  \"{reserved}\": 1"))).contains("reserves its name"));
    }
    // A vendor's own fields and $schema are read past, whatever they hold.
    let text = with(",\n  \"x-acme\": { \"anything\": [1, null] },\n  \"$schema\": \"https://x\"");
    assert!(from_json(&text).is_ok());
    assert!(error(&with(",\n  \"$schema\": 1")).starts_with("line 12: "));
    assert_eq!(error(&with(",\n  \"name\": \"Again\"")), "line 12: name is written twice");
    assert_eq!(
        error(
            &with("")
                .replace("{ \"name\": \"Example\" }", "{ \"name\": \"Example\", \"mail\": \"a\" }")
        ),
        "line 7: `mail` is not a field here; manifest.json(5) lists them"
    );
    assert_eq!(error("[2]"), "line 1: a manifest is an object, between { and }");
    assert_eq!(
        error(&with(",\n  \"update\": 1")),
        "line 12: integer `1`, expected an object for Update"
    );
    // What a manifest says is never written to the terminal as it is.
    let message = error(&with(",\n  \"\\u001b[2Jx\": 1"));
    assert!(
        message.contains("\\u{1b}[2Jx is not a field") && !message.contains('\u{1b}'),
        "{message}"
    );
    let message = error(&with(",\n  \"icon\": \"a\\u0007.svg\""));
    assert!(
        message.contains("is not a path in the bundle") && !message.contains('\u{7}'),
        "{message}"
    );
    assert!(error("{").starts_with("line 1: "));
    assert!(!error("").is_empty());
}

#[test]
fn the_fields_check_what_they_hold() {
    let bad = |field: &str, old: &str, new: &str| {
        let text = with("").replace(&format!("\"{field}\": {old}"), &format!("\"{field}\": {new}"));
        assert_ne!(text, with(""), "{field}");
        error(&text)
    };
    for id in ["\"App\"", "\"app\"", "\"org..app\"", "\"org.-x\"", "\"org.ex_ample\""] {
        assert!(bad("id", "\"org.example.app\"", id).contains("reverse DNS"), "{id}");
    }
    assert!(bad("name", "\"App\"", "\"\"").contains("this text is empty"));
    assert!(bad("name", "\"App\"", "\"A\\nB\"").contains("is one line"));
    let long = format!("\"{}\"", "a".repeat(201));
    assert!(bad("summary", "\"Does things\"", &long).contains("longer than 200"));
    for version in [
        "\"1\"",
        "\"17.2\"",
        "\"1.27.3\"",
        "\"1.2.3.4\"",
        "\"1.0.0-beta.1\"",
        "\"1.0+git.5\"",
        "\"15.2.0_2\"",
        "\"15.2.0_9999\"",
        "\"19.0-rc.2_2\"",
        "\"1.0.0+meta_3\"",
    ] {
        let text = with("").replace("\"version\": \"1.0\"", &format!("\"version\": {version}"));
        assert!(from_json(&text).is_ok(), "{version}");
    }
    for version in [
        "\"\"",
        "\"v1\"",
        "\"01.2\"",
        "\"1..2\"",
        "\"1.2.3.4.5\"",
        "\"1.0-\"",
        "\"1.0+a+b\"",
        "\"15.2.0_0\"",
        "\"15.2.0_1\"",
        "\"15.2.0_01\"",
        "\"15.2.0_10000\"",
        "\"15.2.0_\"",
        "\"15.2.0__2\"",
        "\"15.2.0_2_3\"",
        "\"15.2.0_x\"",
        "\"_2\"",
    ] {
        let error = bad("version", "\"1.0\"", version);
        assert!(error.contains("numbers between dots"), "{version}");
        assert!(error.contains("a build number from _2 to _9999"), "{version}");
    }
    assert!(bad("version", "\"1.0\"", "1").starts_with("line 6: "));
    for os in ["\"1\"", "\"1.0.0.0\"", "\"1.x\"", "\"1..0\""] {
        assert!(bad("requires_os", "\"1.0\"", os).contains("Dukovo release"), "{os}");
    }
    let text = with("").replace("\"requires_os\": \"1.0\"", "\"requires_os\": \"1.4.1\"");
    assert_eq!(from_json(&text).unwrap().requires_os.to_string(), "1.4.1");
    assert!(bad("license", "\"MIT\"", "\"MIT AND\"").contains("ends where a license should be"));
    assert!(bad("license", "\"MIT\"", "\"MIT Apache-2.0\"").contains("need `AND` or `OR`"));
    assert!(
        bad("architectures", "[\"x86_64\"]", "[\"arm\"]")
            .contains("architectures must be x86_64, aarch64, riscv64 or wasm, not `arm`")
    );
    let text = with(",\n  \"homepage\": \"http://example.org\"");
    assert!(error(&text).contains("not a web address starting https://"));
    let text = with(",\n  \"icon\": \"/icon.svg\"");
    assert!(error(&text).contains("is not a path in the bundle"));
    for path in ["\"../app\"", "\"bin//app\"", "\"bin/./app\"", "\"\"", "\"bin\\\\app\""] {
        let text = with("").replace("\"bin/app\"", path);
        assert!(error(&text).contains("is not a path in the bundle"), "{path}");
    }
}

#[test]
fn programs_and_architectures_agree() {
    let two = with("").replace("[\"x86_64\"]", "[\"x86_64\", \"aarch64\"]");
    assert_eq!(error(&two), "line 11: program app has no path for aarch64");
    let text = with("").replace("[\"x86_64\"]", "[\"x86_64\", \"x86_64\"]");
    assert_eq!(error(&text), "line 10: architectures names x86_64 twice");
    let text = with("")
        .replace("\"x86_64\": \"bin/app\"", "\"x86_64\": \"bin/app\", \"wasm\": \"app.wasm\"");
    assert_eq!(
        error(&text),
        "line 11: program app has a path for wasm, which architectures does not name"
    );
    let text = with("").replace("[\"x86_64\"]", "[]");
    assert_eq!(errors(&text)[0], "line 10: architectures names at least one, such as x86_64");
    // A bundle of files alone has no program; one that names a command
    // has to have the program it runs.
    let none = "{ \"app\": { \"path\": { \"x86_64\": \"bin/app\" } } }";
    assert!(from_json(&with("").replace(none, "{}")).is_ok());
    let command = ",\n  \"commands\": [{ \"name\": \"app\", \"program\": \"app\", \
                   \"runs_with\": \"sandbox\" }]";
    let text = with(command).replace(none, "{}");
    assert!(errors(&text).iter().any(|e| e.ends_with("programs names at least one program")));
    let text = with("").replace("\"bin/app\" }", "\"bin/app\", \"x86_64\": \"bin/b\" }");
    assert!(error(&text).contains("x86_64 is written twice"));
}

#[test]
fn a_terminal_app_has_a_command_that_runs_in_its_sandbox() {
    assert!(!from_json(&version_two("")).unwrap().terminal);
    let command = |runs_with: &str| {
        format!(
            ",\n  \"terminal\": true,\n  \"commands\": [ {{ \"name\": \"app\", \
             \"program\": \"app\", \"runs_with\": \"{runs_with}\" }} ]"
        )
    };
    assert!(from_json(&version_two(&command("sandbox"))).unwrap().terminal);
    let without = "line 12: terminal needs a command that runs in the sandbox, by which a \
                   terminal finds the app";
    assert_eq!(error(&version_two(",\n  \"terminal\": true")), without);
    assert_eq!(errors(&version_two(&command("your-access")))[0], without);
    assert_eq!(
        error(&with(&command("sandbox"))),
        "line 12: terminal comes with manifest version 2: make manifest_version 2"
    );
}

#[test]
fn commands_and_services_run_its_programs() {
    let command = |name: &str, program: &str| {
        format!(
            "{{ \"name\": \"{name}\", \"program\": \"{program}\", \"runs_with\": \"sandbox\" }}"
        )
    };
    let text = with(&format!(
        ",\n  \"commands\": [\n    {},\n    {}\n  ]",
        command("app", "app"),
        command("app", "tool")
    ));
    assert_eq!(
        errors(&text),
        [
            "line 14: command app is named twice",
            "line 14: command app runs tool, which programs does not name",
        ]
    );
    let text = with(",\n  \"commands\": [ { \"name\": \"app\", \"program\": \"app\" } ]");
    assert_eq!(error(&text), "line 12: missing field `runs_with`");
    let text = with(&format!(",\n  \"commands\": [ {} ]", command("-app", "app")));
    assert!(error(&text).contains("is not a name"));

    let service = with(
        ",\n  \"services\": [ {\n    \"name\": \"app\",\n    \"program\": \"app\",\n    \
         \"health\": { \"socket\": \"app\" }\n  } ]",
    );
    // A socket Spark holds answers before the service runs, so a health
    // check through it would pass a service that never works.
    let held =
        service.replace("\"health\":", "\"sockets\": [ { \"path\": \"app\" } ], \"health\":");
    assert_eq!(
        error(&held),
        "line 15: service app is checked through the socket app, which Spark holds and so \
         answers before the service does: check through a socket the service makes itself, or \
         with health.command"
    );
    let manifest = from_json(&service).unwrap();
    let svc = &manifest.services[0];
    assert_eq!(
        (svc.restart, svc.start, svc.account.clone()),
        (Restart::Always, Start::WhenEnabled, None)
    );
    assert_eq!(svc.limits, Limits::default());

    let in_service = |more: &str| {
        error(&with(&format!(
            ",\n  \"services\": [ {{ \"name\": \"app\", \"program\": \"app\", {more} }} ]"
        )))
    };
    assert!(
        in_service("\"limits\": { \"open_files\": 0 }")
            .contains("open_files is from 1 to 1048576, not 0")
    );
    assert!(
        in_service("\"limits\": { \"cpu_weight\": 0 }")
            .contains("cpu_weight is from 1 to 10000, not 0")
    );
    assert!(in_service("\"limits\": { \"swap\": 0 }").contains("`swap` is not a field here"));
    assert!(in_service("\"secrets\": [\"key\", \"key\"]").contains("secrets names key twice"));
    assert!(
        in_service("\"start\": \"later\"")
            .contains("start must be when-enabled, at-boot or on-connection, not `later`")
    );
    assert!(in_service("\"account\": \"Root\"").contains("is not an account's name"));
    assert!(
        in_service("\"environment\": { \"A=B\": \"c\" }").contains("cannot be a variable's name")
    );
    assert!(in_service("\"needs\": [\"dukovo.network\"]").contains("is not an interface"));
    assert_eq!(
        in_service("\"start\": \"on-connection\""),
        "line 12: service app starts on a connection, but its sockets names none to wait on"
    );
    assert!(
        in_service("\"needs\": [\"a.b/1\", \"a.b/1\"]").contains("service app needs a.b/1 twice")
    );
    let text = with(",\n  \"services\": [ { \"name\": \"Web.Server\", \"program\": \"app\" } ]");
    assert_eq!(
        error(&text),
        "line 12: service Web.Server runs as an account of its name unless it names one, and \
         Web.Server cannot be an account's: add \"account\", such as \"web.server\""
    );
    let text = text.replace("\"program\": \"app\"", "\"program\": \"app\", \"account\": \"web\"");
    assert!(from_json(&text).is_ok());
    let text = with(
        ",\n  \"services\": [\n    { \"name\": \"app\", \"program\": \"app\" },\n    \
         { \"name\": \"app\", \"program\": \"nothing\" }\n  ]",
    );
    assert_eq!(
        errors(&text),
        [
            "line 14: service app is named twice",
            "line 14: service app runs nothing, which programs does not name",
        ]
    );
}

#[test]
fn a_service_says_what_it_needs_and_when_it_is_ready() {
    let in_service = |more: &str| {
        errors(&with(&format!(
            ",\n  \"services\": [ {{ \"name\": \"app\", \"program\": \"app\", {more} }} ]"
        )))
        .join("\n")
    };
    let good = with(
        ",\n  \"services\": [ { \"name\": \"app\", \"program\": \"app\", \
         \"requires\": [\"db\"], \"after\": [\"netd\"], \"give_up_after\": 5, \
         \"ready\": { \"when\": \"healthy\", \"timeout\": 30 }, \
         \"health\": { \"command\": { \"program\": \"app\", \"arguments\": [\"--check\"] } } } ]",
    );
    let manifest = from_json(&good).unwrap();
    let svc = &manifest.services[0];
    assert!(svc.uses_version_2());
    assert_eq!(
        svc.ready.as_ref().map(|r| (r.when, r.timeout)),
        Some((ReadyWord::Healthy, Some(30)))
    );
    assert!(!from_json(&with("")).unwrap().services.iter().any(Service::uses_version_2));

    for (more, said) in [
        ("\"requires\": [\"app\"]", "requires names app, the service itself"),
        ("\"wants\": [\"db\", \"db\"]", "wants names db twice"),
        ("\"requires\": [\"db\"], \"after\": [\"db\"]", "db is in requires and after"),
        ("\"give_up_after\": 1001", "give_up_after is from 0 to 1000 failed starts, not 1001"),
        ("\"ready\": { \"when\": \"started\", \"port\": 80 }", "ready.port is for ready.when"),
        ("\"ready\": { \"when\": \"socket\" }", "names its socket in ready.path"),
        (
            "\"ready\": { \"when\": \"listening\", \"path\": \"a.sock\" }",
            "names its socket in ready.path",
        ),
        ("\"ready\": { \"when\": \"started\", \"timeout\": 0 }", "ready.timeout is from 1 to 3600"),
        ("\"ready\": { \"when\": \"healthy\" }", "ready.when = \"healthy\" needs a health.command"),
        ("\"ready\": { \"when\": \"ended\" }", "restart is on-failure or never, not always"),
        ("\"ready\": { \"when\": \"soon\" }", "unknown variant `soon`"),
        ("\"health\": {}", "service app's health names a socket or a command"),
        (
            "\"health\": { \"command\": { \"program\": \"tool\" } }",
            "health.command runs tool, which programs does not name",
        ),
        (
            "\"health\": { \"command\": { \"program\": \"app\", \"every\": 5, \"timeout\": 6 } }",
            "has timeout from 1 to 5 seconds, not 6",
        ),
        (
            "\"health\": { \"command\": { \"program\": \"app\", \"failures\": 0 } }",
            "has failures from 1 to 100 failed checks, not 0",
        ),
        ("\"requires\": [\"-db\"]", "-db"),
    ] {
        let said_now = in_service(more);
        assert!(said_now.contains(said), "{more}: {said_now}");
    }
}

#[test]
fn provides_names_one_thing_each() {
    let provides = |items: &str| with(&format!(",\n  \"provides\": [\n    {items}\n  ]"));
    let text =
        provides("{ \"socket\": \"a\", \"interface\": \"org.example.a/1\", \"to\": \"anyone\" }");
    assert!(error(&text).contains("names a socket or an interface, one of the two"));
    let text = provides("{ \"to\": \"anyone\" }");
    assert!(error(&text).contains("names a socket or an interface, one of the two"));
    let text = provides(
        "{ \"interface\": \"org.example.a/1\", \"to\": \"anyone\" },\n    \
         { \"interface\": \"org.example.a/1\", \"to\": \"system\" }",
    );
    assert_eq!(error(&text), "line 14: provides names it twice");
    let text = provides("{ \"interface\": \"org.example.a/1\", \"to\": \"everyone\" }");
    assert!(error(&text).contains("to must be approved, anyone, publisher or system"));
}

#[test]
fn permissions_take_what_the_list_says() {
    let asking =
        |permissions: &str| with(&format!(",\n  \"permissions\": {{\n    {permissions}\n  }}"));
    let manifest = from_json(&asking(
        "\"network.listen\": { \"ports\": [80, \"8000-8009\"], \"need\": \"required\" },\n    \
         \"files.app-data\": { \"apps\": [\"org.example.other\"], \"need\": \"optional\", \
         \"why\": \"Imports its notes\" },\n    \
         \"admin.logs\": { \"need\": \"optional\", \"why\": \"Shows the service's log\" }",
    ))
    .unwrap();
    let listen = manifest.permissions.get("network.listen").unwrap();
    assert_eq!(
        listen.ports.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["80", "8000-8009"]
    );
    assert_eq!(manifest.permissions.get("files.app-data").unwrap().apps[0].0, "org.example.other");
    assert_eq!(
        manifest.notes(),
        [
            "network.listen has no `why`: people see only the system's words for it, not why App asks"
        ]
    );

    assert_eq!(
        error(&asking("\"network.everything\": { \"need\": \"required\" }")),
        "line 13: network.everything is not a permission; manifest.json(5) lists them"
    );
    assert_eq!(
        error(&asking("\"devices.camera\": { \"need\": \"optional\" }")),
        "line 13: devices.camera comes with Dukovo 1.6.6: this Dukovo reserves its name"
    );
    assert_eq!(error(&asking("\"notifications\": { }")), "line 13: missing field `need`");
    assert_eq!(
        error(&asking("\"network.outbound\": { \"need\": \"required\", \"ports\": [80] }")),
        "line 13: network.outbound takes no ports"
    );
    let cases = [
        ("\"network.listen\": { \"need\": \"required\" }", "names its ports"),
        (
            "\"network.listen\": { \"need\": \"required\", \"ports\": [80, \"79-81\"] }",
            "79-81 overlaps 80",
        ),
        (
            "\"files.folder\": { \"need\": \"required\", \"folders\": { \"secrets\": \"read\" } }",
            "secrets is not one of your folders",
        ),
        (
            "\"files.shared\": { \"need\": \"required\", \"folders\": { \"../x\": \"read\" } }",
            "is not a folder of /shared",
        ),
        (
            "\"files.folder\": { \"need\": \"required\", \"folders\": { \"music\": \"write\" } }",
            "folders must be read or read-write, not `write`",
        ),
        ("\"files.folder\": { \"need\": \"required\", \"folders\": {} }", "names its folders"),
        ("\"files.app-data\": { \"need\": \"required\", \"apps\": [] }", "names the apps"),
        (
            "\"files.app-data\": { \"need\": \"required\", \"apps\": [\"org.a.b\", \"org.a.b\"] }",
            "files.app-data names org.a.b twice",
        ),
        ("\"notifications\": { \"need\": \"sometimes\" }", "need must be required or optional"),
        ("\"notifications\": { \"need\": \"optional\", \"apps\": [\"org.a.b\"] }", "takes no apps"),
        (
            "\"notifications\": { \"need\": \"optional\", \"when\": 1 }",
            "`when` is not a field here",
        ),
        (
            "\"notifications\": { \"need\": \"optional\" },\n    \"notifications\": { \"need\": \"optional\" }",
            "notifications is written twice",
        ),
    ];
    for (permissions, why) in cases {
        let message = error(&asking(permissions));
        assert!(message.contains(why), "{permissions}: {message}");
    }

    // A program narrows itself only to what the bundle asks for.
    let text =
        asking("\"notifications\": { \"need\": \"optional\", \"why\": \"Says when it is done\" }")
            .replace(
                "\"path\": { \"x86_64\": \"bin/app\" }",
                "\"path\": { \"x86_64\": \"bin/app\" }, \"permissions\": [\"network.outbound\"]",
            );
    assert_eq!(
        error(&text),
        "line 11: program app narrows itself to network.outbound, which the bundle does not ask \
         for in permissions"
    );

    // Translations explain only what it asks for.
    let text = with(
        ",\n  \"translations\": {\n    \"de\": { \"name\": \"Anwendung\", \"why\": { \
         \"notifications\": \"Meldet sich\" } }\n  }",
    );
    assert_eq!(
        error(&text),
        "line 13: the de translation explains notifications, which the bundle does not ask for"
    );
    let text = with(
        ",\n  \"uses\": [\n    { \"interface\": \"a.b/1\", \"need\": \"required\" },\n    \
         { \"interface\": \"a.b/1\", \"need\": \"optional\" }\n  ]",
    );
    assert_eq!(error(&text), "line 14: uses names a.b/1 twice");
    let text = with(",\n  \"translations\": { \"German\": {} }");
    assert!(error(&text).contains("is not a language tag"));
}

#[test]
fn every_permission_of_the_list() {
    for permission in permissions::LIST {
        let takes = match permission.takes {
            Takes::Nothing => "",
            Takes::PersonalFolders => ", \"folders\": { \"documents\": \"read\" }",
            Takes::SharedFolders => ", \"folders\": { \"media\": \"read-write\" }",
            Takes::Ports => ", \"ports\": [8080]",
            Takes::Apps => ", \"apps\": [\"org.example.other\"]",
        };
        let text = with(&format!(
            ",\n  \"permissions\": {{ \"{}\": {{ \"need\": \"optional\", \"why\": \"Because\"{takes} }} }}",
            permission.name
        ));
        match permission.reserved_until {
            None => assert!(from_json(&text).is_ok(), "{}: {:?}", permission.name, errors(&text)),
            Some(release) => {
                assert!(error(&text).contains(&format!("comes with Dukovo {release}")));
            }
        }
    }
    // Each name once, and each one's words short enough for a prompt.
    for (i, permission) in permissions::LIST.iter().enumerate() {
        assert!(
            permissions::LIST[..i].iter().all(|p| p.name != permission.name),
            "{}",
            permission.name
        );
        assert!(
            permission.lets.len() <= 70 && !permission.lets.ends_with('.'),
            "{}",
            permission.name
        );
        assert_eq!(permissions::find(permission.name).map(|p| p.name), Some(permission.name));
    }
}

#[test]
fn a_gnu_license_links_to_its_source() {
    let text = with("").replace("\"MIT\"", "\"GPL-3.0-or-later\"");
    assert_eq!(
        error(&text),
        "line 8: a bundle under GPL-3.0-or-later links to its exact source: add \"source\", such \
         as \"https://example.org/source/app-1.0.tar.xz\""
    );
    let text = with("").replace("\"MIT\"", "\"MIT OR LGPL-2.1-only\"");
    assert!(error(&text).contains("LGPL-2.1-only"));
    let text = with(",\n  \"source\": \"https://example.org/app.tar.xz\"")
        .replace("\"MIT\"", "\"AGPL-3.0-only\"");
    assert!(from_json(&text).is_ok());
    assert!(from_json(&with(",\n  \"icon\": \"resources/app.png\"")).is_ok());
    let text = with(",\n  \"icon\": \"resources/app.jpg\"");
    assert_eq!(
        error(&text),
        "line 12: icon is an SVG or PNG file in the bundle, not resources/app.jpg"
    );
}

#[test]
fn an_update_feed_and_its_key() {
    // minisign's own example key.
    let key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    let feed = |key: &str| {
        with(&format!(
            ",\n  \"update\": {{ \"feed\": \"https://example.org/feed\", \"key\": \"{key}\" }}"
        ))
    };
    assert_eq!(from_json(&feed(key)).unwrap().update.unwrap().key.0, key);
    assert!(error(&feed("RWQf6LRCGA9i53mlYecO4IzT")).contains("is not a minisign public key"));
    assert!(error(&feed(&key.replace("RW", "Rw"))).contains("is not a minisign public key"));
    let text = with(",\n  \"update\": { \"feed\": \"https://example.org/feed\" }");
    assert_eq!(error(&text), "line 12: missing field `key`");
    // Its feed is signed, so plain http does too (ADR 0390).
    let at = |feed: &str| {
        with(&format!(",\n  \"update\": {{ \"feed\": \"{feed}\", \"key\": \"{key}\" }}"))
    };
    assert_eq!(
        from_json(&at("http://10.0.2.100/feed.json")).unwrap().update.unwrap().feed.0,
        "http://10.0.2.100/feed.json"
    );
    for bad in ["file:///feed.json", "ftp://example.org/feed", "http://", "https://a b"] {
        assert!(
            error(&at(bad)).contains("is not a web address starting https:// or http://"),
            "{bad}"
        );
    }
}

#[test]
fn a_line_and_the_files_that_choose_it() {
    let text = with(",\n  \"line\": \"1\",\n  \"line_files\": [\".app-version\", \".apprc\"]");
    let manifest = from_json(&text).unwrap();
    assert_eq!(manifest.line.as_ref().map(|l| l.0.as_str()), Some("1"));
    assert_eq!(manifest.full_id(), "org.example.app@1");
    let files: Vec<&str> = manifest.line_files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(files, [".app-version", ".apprc"]);
    assert_eq!(from_json(&with("")).unwrap().full_id(), "org.example.app");
    // Its version is of its line, and its files choose a line.
    assert_eq!(
        error(&with(",\n  \"line\": \"2\"")),
        "line 12: version 1.0 is not of line 2: a line's versions start with it, as 2.1 does"
    );
    for bad in ["01", "1.0.0.0", "v1", "", "1."] {
        let text = with(&format!(",\n  \"line\": \"{bad}\""));
        assert!(error(&text).contains("is a major version line"), "{bad}");
    }
    assert_eq!(
        error(&with(",\n  \"line_files\": [\".apprc\"]")),
        "line 12: line_files chooses a line, so it needs a line"
    );
    for bad in ["a/b", "..", ""] {
        let text = with(&format!(",\n  \"line\": \"1\",\n  \"line_files\": [\"{bad}\"]"));
        assert!(error(&text).contains("is not a file's name"), "{bad}");
    }
    let twice = with(",\n  \"line\": \"1\",\n  \"line_files\": [\".apprc\", \".apprc\"]");
    assert!(error(&twice).contains("line_files names .apprc twice"));
}

#[test]
fn add_ons_for_each_person_of_a_line() {
    let commands = ",\n  \"commands\": [{ \"name\": \"app\", \"program\": \"app\", \"runs_with\": \"your-access\" }]";
    let add_ons =
        ",\n  \"add_ons\": { \"variables\": [\"NPM_CONFIG_PREFIX\"], \"commands\": \"bin\" }";
    let text = with(&format!(",\n  \"line\": \"1\"{add_ons}{commands}"));
    let manifest = from_json(&text).unwrap();
    let got = manifest.add_ons.unwrap();
    assert_eq!(got.variables, [VariableName("NPM_CONFIG_PREFIX".into())]);
    assert_eq!(got.commands.0, "bin");
    // Kept for each line, and installed by a command with your access.
    assert_eq!(
        error(&with(&format!("{add_ons}{commands}"))),
        "line 12: add_ons are kept for each line, so they need a line"
    );
    assert_eq!(
        error(&with(&format!(",\n  \"line\": \"1\"{add_ons}"))),
        "line 13: add_ons are installed by a command that runs with your access, and none does"
    );
    // Variables the system sets are not a bundle's to name.
    for bad in ["PATH", "LD_PRELOAD", "LC_ALL", "BUNDLE_LINES", "npm_prefix", "1A", ""] {
        let text = with(&format!(
            ",\n  \"line\": \"1\",\n  \"add_ons\": {{ \"variables\": [\"{bad}\"], \"commands\": \"bin\" }}{commands}"
        ));
        assert!(!errors(&text).is_empty(), "{bad}");
    }
    let none = ",\n  \"line\": \"1\",\n  \"add_ons\": { \"variables\": [], \"commands\": \"bin\" }";
    assert!(error(&with(&format!("{none}{commands}"))).contains("add_ons names 1 to 4 variables"));
    for bad in ["../bin", "/bin", "a/b/c/d", "bin/", "."] {
        let text = with(&format!(
            ",\n  \"line\": \"1\",\n  \"add_ons\": {{ \"variables\": [\"A\"], \"commands\": \"{bad}\" }}{commands}"
        ));
        assert!(error(&text).contains("is not a folder in another"), "{bad}");
    }
}

#[test]
fn support_is_an_email_or_a_web_address() {
    for good in ["bugs@example.org", "a.b+c@mail.example.co.uk", "https://example.org/issues"] {
        let manifest = from_json(&with(&format!(",\n  \"support\": \"{good}\""))).unwrap();
        assert_eq!(manifest.support.map(|s| s.0), Some(good.to_string()));
    }
    for bad in
        ["bugs", "@example.org", "bugs@localhost", "http://example.org", "a b@c.d", "x@-a.org"]
    {
        let text = with(&format!(",\n  \"support\": \"{bad}\""));
        assert!(error(&text).contains("is neither an email address"), "{bad}");
    }
}

#[test]
fn versions_lines_and_full_ids() {
    assert!(in_line("22.11.0", "22"));
    assert!(in_line("22", "22"));
    assert!(in_line("22.0.0-rc.1", "22"));
    assert!(in_line("3.13.1", "3.13"));
    assert!(!in_line("3.12.1", "3.13"));
    assert!(!in_line("220.1.0", "22"));
    assert!(!in_line("3", "3.13"));
    assert!(in_line("3.13.1_2", "3.13"));
    assert!(in_line("22.0.0-rc.1_2", "22"));
    assert!(!in_line("3.14.0_2", "3.13"));
    assert_eq!(split_full_id("org.nodejs.node@22"), Ok(("org.nodejs.node", Some("22"))));
    assert_eq!(split_full_id("org.nodejs.node"), Ok(("org.nodejs.node", None)));
    assert_eq!(full_id("org.nodejs.node", Some("22")), "org.nodejs.node@22");
    for bad in ["org.nodejs.node@", "@22", "org.nodejs.node@v22", "org.nodejs.node@22@1", "node@22"]
    {
        assert!(check_full_id(bad).is_err(), "{bad}");
    }
    // What a project's file asks for.
    let node = ["20", "22"];
    assert_eq!(wished_line("v22.11.0\n", &node), Wish::Line("22".into()));
    assert_eq!(wished_line("20 # the LTS", &node), Wish::Line("20".into()));
    assert_eq!(wished_line("18.20.4", &node), Wish::Missing("18.20.4".into()));
    assert_eq!(wished_line("lts/iron", &node), Wish::Nothing);
    assert_eq!(wished_line("node", &node), Wish::Nothing);
    assert_eq!(wished_line("", &node), Wish::Nothing);
    let python = ["3.12", "3.13"];
    assert_eq!(wished_line("3.12.4", &python), Wish::Line("3.12".into()));
    assert_eq!(wished_line("3", &python), Wish::Line("3.13".into()));
    assert_eq!(wished_line("3.11", &python), Wish::Missing("3.11".into()));
}

#[test]
fn spdx_expressions() {
    for (text, ids) in [
        ("MIT", &["MIT"][..]),
        ("MIT OR Apache-2.0", &["MIT", "Apache-2.0"]),
        ("(MIT OR Apache-2.0) AND BSD-3-Clause", &["MIT", "Apache-2.0", "BSD-3-Clause"]),
        ("GPL-2.0-or-later WITH Classpath-exception-2.0", &["GPL-2.0-or-later"]),
        ("GPL-2.0+", &["GPL-2.0+"]),
        ("LicenseRef-Proprietary", &["LicenseRef-Proprietary"]),
        ("DocumentRef-spdx:LicenseRef-Mine", &["DocumentRef-spdx:LicenseRef-Mine"]),
        ("((MIT))", &["MIT"]),
        ("mit or apache-2.0", &["mit", "apache-2.0"]),
    ] {
        assert_eq!(spdx::check(text).as_deref(), Ok(ids), "{text}");
    }
    for (text, why) in [
        ("", "license is empty"),
        ("MIT AND", "it ends where a license should be"),
        ("AND MIT", "an operator stands"),
        ("(MIT", "a `(` is not closed"),
        ("MIT)", "a `)` closes nothing"),
        ("()", "a `)` closes nothing"),
        ("MIT Apache-2.0", "need `AND` or `OR`"),
        ("MIT WITH", "`WITH` takes an exception"),
        ("MIT/Apache-2.0", "is not a license identifier"),
        ("DocumentRef-:LicenseRef-x", "is not a license identifier"),
    ] {
        let err = spdx::check(text).unwrap_err();
        assert!(err.contains(why), "{text}: {err}");
    }
    assert!(spdx::needs_source("GPL-2.0-only") && spdx::needs_source("LGPL-3.0-or-later"));
    assert!(!spdx::needs_source("MIT") && !spdx::needs_source("MPL-2.0"));
}

#[test]
fn locate_finds_keys_and_elements() {
    let text = "{\n \"a\": [1, {\"b\": \"x\\\"]\"}, [2]],\n \"c\": {\"d\": {}, \"e\": 5}\n}";
    let at = |path: &[Step<'_>]| locate(text, path).map(|at| &text[at..at + 3]);
    assert_eq!(locate(text, &[Step::Key("a")]).map(|at| crate::line_of(text, at)), Some(2));
    assert_eq!(
        locate(text, &[Step::Key("c"), Step::Key("e")]).map(|at| crate::line_of(text, at)),
        Some(3)
    );
    assert_eq!(at(&[Step::Key("c"), Step::Key("e")]), Some("\"e\""));
    assert_eq!(at(&[Step::Key("a"), Step::Index(2)]), Some("[2]"));
    assert_eq!(at(&[Step::Key("a"), Step::Index(1), Step::Key("b")]), Some("\"b\""));
    assert_eq!(locate(text, &[Step::Key("a"), Step::Index(3)]), None);
    assert_eq!(locate(text, &[Step::Key("z")]), None);
    assert_eq!(locate(text, &[Step::Index(0)]), None);
    assert_eq!(locate("[]", &[Step::Index(0)]), None);
    assert_eq!(locate("", &[Step::Key("a")]), None);
}

#[test]
fn the_template_reads() {
    let text =
        template("org.example.notes", "Notes \"2\"", "Example Ltd", "LicenseRef-Proprietary");
    let manifest = from_json(&text).unwrap_or_else(|e| panic!("{text}\n{e:?}"));
    assert_eq!(manifest.name.0, "Notes \"2\"");
    assert_eq!(manifest.commands[0].name.0, "notes");
    let program = manifest.programs.get("notes").unwrap();
    assert_eq!(program.path.get(&Arch::X86_64).unwrap().0, "bin/notes");
    assert_eq!(manifest.version.0, "0.1.0");
    assert!(manifest.notes().is_empty());
}

#[cfg(feature = "schema")]
#[test]
fn the_schema_has_every_field_and_permission() {
    let schema: serde_json::Value = serde_json::from_str(&schema()).unwrap();
    assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert_eq!(schema["$id"], "https://dukovo.org/schemas/manifest-2.json");
    let properties = schema["properties"].as_object().unwrap();
    let mut keys: Vec<&str> = properties.keys().map(String::as_str).collect();
    let mut want: Vec<&str> = KEYS.iter().copied().chain(["$schema"]).collect();
    keys.sort_unstable();
    want.sort_unstable();
    assert_eq!(keys, want);
    let required = schema["required"].as_array().unwrap();
    let mut required: Vec<&str> = required.iter().filter_map(|v| v.as_str()).collect();
    let mut want = REQUIRED.to_vec();
    required.sort_unstable();
    want.sort_unstable();
    assert_eq!(required, want);
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["patternProperties"]["^x-"], true);

    // The permissions version 1 defines, and no other.
    let defs = schema["$defs"].as_object().unwrap();
    let permissions = defs["Permissions"]["properties"].as_object().unwrap();
    let defined: Vec<&str> =
        permissions::LIST.iter().filter(|p| p.reserved_until.is_none()).map(|p| p.name).collect();
    assert_eq!(permissions.len(), defined.len());
    for name in defined {
        assert!(permissions.contains_key(name), "{name}");
    }
    // Every type the schema refers to, it defines.
    let text = schema.to_string();
    for (at, _) in text.match_indices("\"$ref\":\"#/$defs/") {
        let name = &text[at + 16..];
        let name = &name[..name.find('"').unwrap()];
        assert!(defs.contains_key(name), "{name}");
    }
}

/// A small, fast random number generator (xorshift64*), as nukesh's
/// fuzzing has.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn damaged_manifests_get_errors_not_panics() {
    for (_, example) in EXAMPLES {
        damaged(example, 4000 / EXAMPLES.len());
    }
}

/// Reads `base` damaged in `rounds` ways, with bytes taken out, pieces put
/// in and lines doubled: each reads, or fails with errors on lines the text
/// has. The seed is fixed, so a failure repeats; `MANIFEST_FUZZ_SEED`
/// changes it.
pub(super) fn damaged(base: &str, rounds: usize) {
    let seed = std::env::var("MANIFEST_FUZZ_SEED").ok().and_then(|s| s.parse().ok());
    let mut rng = Rng(seed.unwrap_or(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..rounds {
        let mut text = String::from(base);
        for _ in 0..=rng.below(4) {
            damage(&mut text, &mut rng);
        }
        if let Err(errors) = from_json(&text) {
            assert!(!errors.is_empty());
            let lines = text.lines().count() + 1;
            for error in &errors {
                assert!(
                    error.line.is_none_or(|line| (1..=lines).contains(&line)),
                    "{text}\n{error}"
                );
                assert!(!error.message.is_empty());
            }
        }
    }
}

fn damage(text: &mut String, rng: &mut Rng) {
    let pieces =
        ["{", "}", "[", "]", ",", ":", "\"", "\\", "1", "-", " ", "x-", "null", "\"a\"", "\u{e9}"];
    let mut at = rng.below(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    match rng.below(3) {
        0 => {
            let mut end = (at + 1 + rng.below(8)).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            text.replace_range(at..end, "");
        }
        1 => text.insert_str(at, pieces[rng.below(pieces.len())]),
        _ => {
            let line = text[at..].lines().next().unwrap_or("").to_string();
            text.insert_str(at, &line);
        }
    }
}

#[test]
fn a_service_names_its_timer_and_its_logs() {
    let in_service = |more: &str| {
        errors(&with(&format!(
            ",\n  \"services\": [ {{ \"name\": \"app\", \"program\": \"app\", {more} }} ]"
        )))
        .join("\n")
    };
    let good = with(
        ",\n  \"services\": [ { \"name\": \"app\", \"program\": \"app\", \
         \"timer\": { \"at\": [\"daily\"], \"every\": \"6h\", \"spread\": \"1h\" }, \
         \"logs\": { \"files\": [\"logs/*.log\"], \"reopen\": \"SIGUSR1\", \"keep\": 7 } } ]",
    );
    let manifest = from_json(&good).unwrap();
    let svc = &manifest.services[0];
    let timer = svc.timer.as_ref().unwrap();
    assert_eq!(
        (timer.at.as_slice(), timer.every.as_deref()),
        (&["daily".to_string()][..], Some("6h"))
    );
    assert_eq!(svc.logs.as_ref().unwrap().keep, 7);
    assert!(from_json(&with("")).unwrap().services.iter().all(|s| s.timer.is_none()));

    for (more, said) in [
        ("\"timer\": {}", "a timer needs `at` or `every`"),
        ("\"timer\": { \"at\": [\"daily\"], \"after_boot\": \"1m\" }", "after_boot goes with"),
        ("\"timer\": { \"at\": [\"61 * * * *\"] }", "timer.at item 1"),
        ("\"timer\": { \"every\": \"soon\" }", "timer.every"),
        ("\"timer\": { \"every\": \"1h\", \"time_zone\": \"../x\" }", "time zone"),
        ("\"logs\": { \"files\": [] }", "logs.files names 1 to 16"),
        ("\"logs\": { \"files\": [\"a.log\"], \"keep\": 0 }", "logs.keep"),
        ("\"logs\": { \"files\": [\"a.log\"], \"reopen\": \"USR1\" }", "logs.reopen"),
        ("\"logs\": { \"files\": [\"a/*/b.log\"] }", "logs.files"),
    ] {
        let said_now = in_service(more);
        assert!(said_now.contains(said), "{more}: {said_now}");
    }
}

/// A manifest whose one service has `more` after its program, with the
/// permission to listen on port 80 and 8080.
fn with_service(more: &str, rest: &str) -> String {
    with(&format!(
        ",\n  \"permissions\": {{ \"network.listen\": {{ \"ports\": [80, 8080], \"need\": \
         \"required\" }} }},\n  \"services\": [ {{ \"name\": \"app\", \"program\": \"app\"{more} }} \
         ]{rest}"
    ))
}

#[test]
fn a_service_names_its_sockets_as_a_service_file_does() {
    let text = with_service(
        ", \"start\": \"on-connection\", \"sockets\": [ \
         { \"port\": 80, \"address\": \"0.0.0.0\" }, { \"port\": 80, \"address\": \"::\", \
         \"name\": \"web6\", \"backlog\": 64 }, { \"port\": 8080, \"udp\": true }, \
         { \"path\": \"echo\" } ]",
        ",\n  \"provides\": [ { \"socket\": \"echo\", \"to\": \"approved\" } ]",
    );
    let manifest = from_json(&text).unwrap();
    let svc = &manifest.services[0];
    assert_eq!(svc.start, Start::OnConnection);
    assert_eq!(svc.sockets.len(), 4);
    assert_eq!(svc.sockets[1].name.as_deref(), Some("web6"));
    assert_eq!(svc.sockets[1].backlog, Some(64));
    assert_eq!(
        svc.sockets[1].address.and_then(service::SocketAddress::text).as_deref(),
        Some("::")
    );
    assert_eq!(svc.sockets[2].udp, Some(true));
    // The same checks as a service file's, each at the socket it is about.
    for (sockets, said) in [
        ("{ \"port\": 81 }", "service app: port 81 is none of network.listen's ports"),
        ("{ \"port\": 80, \"path\": \"a\" }", "a socket has a port or a path, not both"),
        ("{ \"name\": \"a\" }", "a socket needs a port or a path"),
        ("{ \"path\": \"a\", \"udp\": true }", "udp is for a socket with a port alone"),
        ("{ \"path\": \"a/b\" }", "a socket's path is a plain name"),
        ("{ \"port\": 80, \"address\": \"all\" }", "a socket's address is"),
        ("{ \"port\": 80, \"name\": \"a:b\" }", "a socket's name is 1 to 64"),
        ("{ \"port\": 80, \"backlog\": 0 }", "a socket's backlog is from 1 to 65535"),
        ("{ \"port\": 80 }, { \"port\": 80, \"udp\": true }", "two sockets are named 80"),
    ] {
        let said_now =
            errors(&with_service(&format!(", \"sockets\": [ {sockets} ]"), "")).join("\n");
        assert!(said_now.contains(said), "{sockets}: {said_now}");
    }
    let many: Vec<String> = (0..17).map(|n| format!("{{ \"path\": \"s{n}\" }}")).collect();
    let text = with_service(&format!(", \"sockets\": [ {} ]", many.join(", ")), "");
    assert!(error(&text).contains("names 17 sockets, and at most 16 are allowed"));
    // Without the permission no port is listened on.
    let text = with(
        ",\n  \"services\": [ { \"name\": \"app\", \"program\": \"app\", \"sockets\": [ { \
         \"port\": 80 } ] } ]",
    );
    assert!(error(&text).contains("port 80 is none of network.listen's ports"));
}

#[test]
fn a_provided_socket_is_a_path_socket_of_a_service() {
    let provides = ",\n  \"provides\": [ { \"socket\": \"echo\", \"to\": \"anyone\" } ]";
    let by_port = with_service(", \"sockets\": [ { \"port\": 80, \"name\": \"echo\" } ]", provides);
    assert!(
        error(&by_port).contains(
            "provides offers the socket echo, which no service's sockets makes as a path"
        )
    );
    let none = with_service("", provides);
    assert!(error(&none).contains("provides offers the socket echo"));
    let by_path = with_service(", \"sockets\": [ { \"path\": \"echo\" } ]", provides);
    assert!(from_json(&by_path).is_ok());
    // Offered to the publisher's bundles, it has a group of its account's
    // name and `-socket`, which fits in 32 characters.
    let account = |name: &str, to: &str| {
        with_service(
            &format!(", \"account\": \"{name}\", \"sockets\": [ {{ \"path\": \"echo\" }} ]"),
            &format!(",\n  \"provides\": [ {{ \"socket\": \"echo\", \"to\": \"{to}\" }} ]"),
        )
    };
    let longest = "a".repeat(SOCKET_GROUP_ACCOUNT_MAX);
    assert!(from_json(&account(&longest, "publisher")).is_ok());
    let longer = "a".repeat(SOCKET_GROUP_ACCOUNT_MAX + 1);
    assert!(error(&account(&longer, "approved")).contains("that account's name has at most 25"));
    // Offered to anyone, it has no group.
    assert!(from_json(&account(&longer, "anyone")).is_ok());
    let on_connection = with_service(", \"start\": \"on-connection\"", "");
    assert!(error(&on_connection).contains("starts on a connection, but its sockets names none"));
    // Who connects is provides' to say, not the socket's.
    for key in ["\"to\": \"anyone\"", "\"group\": \"echo-socket\""] {
        let text =
            with_service(&format!(", \"sockets\": [ {{ \"path\": \"echo\", {key} }} ]"), provides);
        assert!(error(&text).contains("a bundle's socket has no "), "{key}: {}", error(&text));
    }
}

#[test]
fn uses_names_an_interface_or_a_socket_of_another_bundle() {
    let uses = |items: &str| with(&format!(",\n  \"uses\": [\n    {items}\n  ]"));
    let text = uses(
        "{ \"interface\": \"dukovo.certificates/1\", \"need\": \"required\" },\n    \
         { \"socket\": \"org.php.php-fpm/fpm\", \"need\": \"optional\" }",
    );
    let manifest = from_json(&text).unwrap();
    assert_eq!(manifest.uses[0].what(), "dukovo.certificates/1");
    assert_eq!(manifest.uses[1].what(), "org.php.php-fpm/fpm");
    assert_eq!(manifest.uses[1].need, Need::Optional);
    assert!(manifest.uses[1].interface.is_none());
    for (item, said) in [
        ("{ \"need\": \"required\" }", "names a socket or an interface, one of the two"),
        (
            "{ \"socket\": \"a.b.c/x\", \"interface\": \"a.b/1\", \"need\": \"required\" }",
            "names a socket or an interface, one of the two",
        ),
        ("{ \"socket\": \"fpm\", \"need\": \"required\" }", "is not a socket"),
        ("{ \"socket\": \"Org.Php/fpm\", \"need\": \"required\" }", "is not a socket"),
        ("{ \"socket\": \"org.php.fpm/\", \"need\": \"required\" }", "is not a socket"),
        ("{ \"socket\": \"org.php.fpm/a/b\", \"need\": \"required\" }", "is not a socket"),
    ] {
        let said_now = error(&uses(item));
        assert!(said_now.contains(said), "{item}: {said_now}");
    }
    let twice = uses(
        "{ \"socket\": \"org.php.fpm/fpm\", \"need\": \"required\" },\n    \
         { \"socket\": \"org.php.fpm/fpm\", \"need\": \"optional\" }",
    );
    assert!(error(&twice).contains("uses names org.php.fpm/fpm twice"));
}

#[test]
fn a_service_stops_and_backs_up_as_a_service_file_says() {
    let text = with_service(
        ", \"stop\": { \"signal\": \"SIGQUIT\", \"timeout\": 30 }, \"backup\": { \"before\": { \
         \"program\": \"app\", \"arguments\": [\"checkpoint\"] }, \"time_limit\": 60 }",
        "",
    );
    let manifest = from_json(&text).unwrap();
    let svc = &manifest.services[0];
    let stop = svc.stop.as_ref().unwrap();
    assert_eq!((stop.signal, stop.timeout), (Some(service::Signal::Quit), Some(30)));
    let backup = svc.backup.as_ref().unwrap();
    assert_eq!(backup.before.as_ref().unwrap().arguments, ["checkpoint"]);
    assert!(backup.after.is_none() && backup.time_limit == Some(60));
    // stop is version 2's, backup is not.
    assert!(svc.uses_version_2());
    let backup_only = with_service(", \"backup\": { \"after\": { \"program\": \"app\" } }", "");
    assert!(!from_json(&backup_only).unwrap().services[0].uses_version_2());
    let defaults = with_service(", \"stop\": {}", "");
    let stop = from_json(&defaults).unwrap().services[0].stop.clone().unwrap();
    assert_eq!((stop.signal, stop.timeout), (None, None));
    for (more, said) in [
        ("\"stop\": { \"signal\": \"SIGHUP\" }", "`service reload` sends"),
        ("\"stop\": { \"signal\": \"SIGKILL\" }", "which a program cannot take as a request"),
        ("\"stop\": { \"signal\": \"QUIT\" }", "stop.signal must be SIGTERM, SIGINT"),
        ("\"stop\": { \"timeout\": 0 }", "stop.timeout is from 1 to 3600 seconds, not 0"),
        ("\"stop\": { \"timeout\": 3601 }", "stop.timeout is from 1 to 3600 seconds, not 3601"),
        ("\"stop\": { \"soon\": 1 }", "`soon` is not a field here"),
        (
            "\"backup\": { \"before\": { \"program\": \"tool\" } }",
            "before runs tool, which programs does not name",
        ),
        ("\"backup\": { \"time_limit\": 0 }", "time_limit from 1 to 3600 seconds, not 0"),
        ("\"backup\": { \"after\": { \"program\": \"app\" }, \"time_limit\": 3601 }", "not 3601"),
    ] {
        let said_now = errors(&with_service(&format!(", {more}"), "")).join("\n");
        assert!(said_now.contains(said), "{more}: {said_now}");
    }
}

/// A version 2 manifest whose one launcher holds `fields`.
fn with_launcher(fields: &str) -> String {
    version_two(&format!(",\n  \"entries\": {{ \"launchers\": [{{ {fields} }}] }}"))
}

/// The one error a launcher of `fields` gets, without its line.
fn launcher_error(fields: &str) -> String {
    let said = error(&with_launcher(fields));
    said.split_once(": ").map_or(said.clone(), |(_, why)| why.into())
}

const MAIN: &str = r#""id": "main", "program": "app""#;

#[test]
fn a_launcher_reads_with_every_key() {
    let text = with_launcher(
        r#""id": "main", "name": "Mosaic", "summary": "Clear the board without a guess",
           "program": "app", "arguments": ["--x"], "icon": "icons/mosaic.svg",
           "keywords": ["mines", "puzzle"], "terminal": true,
           "tasks": [{ "id": "daily", "name": "Today's board", "arguments": ["--daily"] }]"#,
    );
    let launchers = from_json(&text).unwrap().launchers();
    let [launcher] = launchers.as_slice() else { panic!("{launchers:?}") };
    assert_eq!(launcher.id.0, "main");
    assert_eq!(launcher.name.as_ref().unwrap().0, "Mosaic");
    assert_eq!(launcher.icon.as_ref().unwrap().0, "icons/mosaic.svg");
    assert!(launcher.terminal);
    assert_eq!(launcher.tasks[0].arguments[0].0, "--daily");
}

#[test]
fn a_launcher_takes_the_bundles_name_summary_and_icon_where_it_names_none() {
    let long = "N".repeat(60);
    let text = with_launcher(MAIN)
        .replace("\"name\": \"App\"", &format!("\"name\": \"{long}\""))
        .replace("\"license\"", "\"icon\": \"app.svg\", \"license\"");
    let launcher = from_json(&text).unwrap().launchers().remove(0);
    assert_eq!(launcher.name.unwrap().0, "N".repeat(launchers::NAME_MAX));
    assert_eq!(launcher.summary.unwrap().0, "Does things");
    assert_eq!(launcher.icon.unwrap().0, "app.svg");
}

#[test]
fn a_launchers_name_hides_nothing() {
    // It would pass for the calculator's, or turn what stands after it.
    for hidden in ["\\u200b", "\\u202e", "\\u00ad"] {
        let named = with_launcher(&format!(r#"{MAIN}, "name": "Calcu{hidden}lator""#));
        let why = format!("{:?}", from_json(&named).unwrap_err());
        assert!(why.contains("does not show"), "{why}");
        let bundles = with_launcher(MAIN).replace("\"App\"", &format!("\"Calcu{hidden}lator\""));
        let launcher = from_json(&bundles).unwrap().launchers().remove(0);
        assert_eq!(launcher.name.unwrap().0, "Calculator");
        let bare = with_launcher(MAIN).replace("\"App\"", &format!("\"{hidden}\""));
        let launcher = from_json(&bare).unwrap().launchers().remove(0);
        assert_eq!(launcher.name.unwrap().0, "app", "its program's");
    }
}

#[test]
fn only_a_bundle_with_display_and_no_launcher_gets_one_made() {
    let display = r#",
  "permissions": { "display": { "need": "required" } }"#;
    let made = from_json(&with(display)).unwrap().launchers();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].id.0.as_str(), made[0].program.as_str()), ("main", "app"));
    assert!(from_json(&with("")).unwrap().launchers().is_empty());
    let own = version_two(&format!(
        "{display},\n  \"entries\": {{ \"launchers\": [{{ \"id\": \"own\", \"program\": \"app\" }}] }}"
    ));
    let own = from_json(&own).unwrap().launchers();
    assert_eq!(own.iter().map(|l| l.id.0.as_str()).collect::<Vec<_>>(), ["own"]);
}

#[test]
fn entries_is_of_version_two_and_has_these_keys() {
    assert_eq!(
        error(&with(",\n  \"entries\": {}")),
        "line 12: entries comes with manifest version 2: make manifest_version 2"
    );
    let empty = r#", "entries": { "launchers": [], "opens": [], "types": [] }"#;
    assert!(from_json(&version_two(empty)).is_ok());
    let unknown = error(&version_two(",\n  \"entries\": { \"menus\": [] }"));
    assert!(unknown.contains("`menus` is not a field here"), "{unknown}");
    let twice = error(&version_two(",\n  \"entries\": { \"opens\": [], \"opens\": [] }"));
    assert!(twice.contains("opens"), "{twice}");
    assert!(error(&with_launcher(&format!("{MAIN}, \"listed\": false"))).contains("listed"));
}

/// A version 2 manifest with the launcher `main` and with `more` in its
/// entries.
fn with_entries(more: &str) -> String {
    version_two(&format!(",\n  \"entries\": {{ \"launchers\": [{{ {MAIN} }}], {more} }}"))
}

#[test]
fn what_an_app_opens_reads_with_every_key() {
    let manifest = from_json(&with_entries(
        r#""opens": [
             { "types": ["video/mp4", "audio/*"], "role": "view", "related": ["NAME.srt", "."] },
             { "schemes": ["http", "web+notes"], "launcher": "main" }
           ],
           "types": [{
             "type": "application/x-app-list", "words": "App list", "also": ["text/x-app-list"],
             "endings": ["applist", "app.list"], "icon": "icons/list.svg", "parent": "text/plain"
           }]"#,
    ))
    .unwrap();
    let opens = manifest.opens();
    let main = Some(launchers::LauncherId("main".into()));
    assert!(opens.iter().all(|opens| opens.launcher == main), "the only one is filled in");
    assert_eq!(opens[0].types[1].0, "audio/*");
    assert_eq!((opens[0].role, opens[0].related.len()), (Some(opens::Role::View), 2));
    assert_eq!(opens[1].schemes[1].0, "web+notes");
    let own = &manifest.entries.unwrap().types[0];
    assert_eq!((own.name.0.as_str(), own.words.0.as_str()), ("application/x-app-list", "App list"));
    assert_eq!(own.endings[1].0, "app.list");
}

#[test]
fn a_bundle_whose_launcher_is_made_opens_with_it() {
    let text = version_two(
        r#", "permissions": { "display": { "need": "required" } },
        "entries": { "opens": [{ "types": ["image/png"], "role": "edit" }] }"#,
    );
    let opens = from_json(&text).unwrap().opens();
    assert_eq!(opens[0].launcher.as_ref().unwrap().0, launchers::MADE_ID);
}

#[test]
fn every_rule_of_what_an_app_opens_has_its_own_message() {
    let own = |fields: &str| format!(r#""types": [{{ "type": "a/x", "words": "X", {fields} }}]"#);
    let rules = [
        (r#""opens": [{ "types": ["PNG"], "role": "edit" }]"#, "`PNG` is not a media type"),
        (r#""opens": [{ "types": ["image/PNG"], "role": "edit" }]"#, "is not a media type"),
        (r#""opens": [{ "types": ["image/*/*"], "role": "edit" }]"#, "is no group of types"),
        (r#""opens": [{ "types": ["application/*"], "role": "edit" }]"#, "the groups are audio/*"),
        (r#""opens": [{ "types": ["*/*"], "role": "edit" }]"#, "is no group of types"),
        (r#""opens": [{ "types": ["image/png"] }]"#, "edit or view"),
        (r#""opens": [{ "types": ["image/png"], "role": "own" }]"#, "own"),
        (r#""opens": [{ "role": "edit" }]"#, "names types or schemes"),
        (
            r#""opens": [{ "types": ["image/png"], "role": "edit", "schemes": ["mailto"] }]"#,
            "and not both",
        ),
        (r#""opens": [{ "schemes": ["mailto"], "role": "edit" }]"#, "are of files"),
        (r#""opens": [{ "schemes": ["mailto:"] }]"#, "without the colon"),
        (r#""opens": [{ "schemes": ["javascript"] }]"#, "no app opens javascript: links"),
        (r#""opens": [{ "schemes": ["atlas"] }]"#, "no app opens atlas: links"),
        (r#""opens": [{ "schemes": ["settings"] }]"#, "no app opens settings: links"),
        (r#""opens": [{ "schemes": ["manual"] }]"#, "no app opens manual: links"),
        (
            r#""opens": [{ "types": ["image/png"], "role": "edit", "related": ["../a"] }]"#,
            "is neither NAME.srt",
        ),
        (
            r#""opens": [{ "types": ["image/png"], "role": "edit", "related": ["NAME./a"] }]"#,
            "is not an ending",
        ),
        (r#""opens": [{ "schemes": ["mailto"], "launcher": "own" }]"#, "there is no launcher own"),
        (r#""opens": [{ "schemes": ["mailto"] }, { "schemes": ["mailto"] }]"#, "mailto twice"),
        (&own(r#""endings": []"#), "a/x has no endings"),
        (&own(r#""endings": [".x"]"#), "without the first dot"),
        (&own(r#""endings": ["x", "x"]"#), "the ending x is there twice"),
        (&own(r#""endings": ["x"], "also": ["a/x"]"#), "two types are a/x"),
        (&own(r#""endings": ["x"], "parent": "a/x""#), "a/x is not a kind of itself"),
        (&own(r#""endings": ["x"], "icon": "x.png""#), "the icon of a/x is an SVG file"),
        (r#""types": [{ "type": "a/*", "words": "X", "endings": ["x"] }]"#, "is not a media type"),
    ];
    for (entries, why) in rules {
        let said = error(&with_entries(entries));
        assert!(said.contains(why), "{entries}: {said}");
    }
    let none = version_two(r#", "entries": { "opens": [{ "schemes": ["mailto"] }] }"#);
    assert!(error(&none).contains("give it a launcher"));
    let two = version_two(&format!(
        r#", "entries": {{ "launchers": [{{ {MAIN} }}, {{ "id": "b", "program": "app" }}],
        "opens": [{{ "schemes": ["mailto"] }}] }}"#
    ));
    assert!(error(&two).contains("the bundle has 2 launchers: say which"));
}

#[test]
fn what_an_app_opens_is_bounded() {
    let many =
        |n: usize, one: &dyn Fn(usize) -> String| (0..n).map(one).collect::<Vec<_>>().join(", ");
    let types = |n| {
        let types = many(n, &|i| format!("\"image/x-{i}\""));
        with_entries(&format!(r#""opens": [{{ "types": [{types}], "role": "view" }}]"#))
    };
    assert!(from_json(&types(opens::OPENED_MAX)).is_ok());
    assert!(error(&types(opens::OPENED_MAX + 1)).contains("at most 128 types"));
    let items = |n| {
        let items = many(n, &|i| format!("{{ \"schemes\": [\"a{i}\"] }}"));
        with_entries(&format!("\"opens\": [{items}]"))
    };
    assert!(from_json(&items(opens::OPENS_MAX)).is_ok());
    assert!(error(&items(opens::OPENS_MAX + 1)).contains("at most 32 items"));
    let own = |n| {
        let own = |i| format!(r#"{{ "type": "a/{i}", "words": "X", "endings": ["e{i}"] }}"#);
        with_entries(&format!("\"types\": [{}]", many(n, &own)))
    };
    assert!(from_json(&own(opens::TYPES_MAX)).is_ok());
    assert!(error(&own(opens::TYPES_MAX + 1)).contains("at most 64 types"));
}

#[test]
fn every_rule_of_a_launcher_has_its_own_message() {
    let rules = [
        (r#""id": "two words", "program": "app""#, "is not a launcher's or a task's id"),
        (r#""id": "main", "program": "other""#, "runs other, which programs does not name"),
        (r#""id": "main", "program": "app", "name": """#, "this text is empty"),
        (r#""id": "main", "program": "app", "name": "a\tb""#, "without control characters"),
        (r#""id": "main", "program": "app", "summary": "a\u0007""#, "without control characters"),
        (r#""id": "main", "program": "app", "arguments": ["a\nb"]"#, "holds a control character"),
        (r#""id": "main", "program": "app", "keywords": ["a\u001bb"]"#, "without control"),
        (r#""id": "main", "program": "app", "icon": "icon.png""#, "icon is an SVG file"),
        (r#""id": "main", "program": "app", "icon": "../icon.svg""#, "is not a path in the bundle"),
        (
            r#""id": "main", "program": "app", "tasks": [{ "id": "a", "name": "A" }, { "id": "a", "name": "B" }]"#,
            "has two tasks a",
        ),
    ];
    for (fields, why) in rules {
        let said = launcher_error(fields);
        assert!(said.contains(why), "{fields}: {said}");
    }
    let long = "x".repeat(launchers::NAME_MAX + 1);
    assert!(launcher_error(&format!("{MAIN}, \"name\": \"{long}\"")).contains("longer than 40"));
    let twice = version_two(&format!(
        ",\n  \"entries\": {{ \"launchers\": [{{ {MAIN} }}, {{ {MAIN} }}] }}"
    ));
    assert!(error(&twice).contains("two launchers are main"));
}

#[test]
fn a_launchers_counts_are_bounded() {
    let many =
        |n: usize, one: &dyn Fn(usize) -> String| (0..n).map(one).collect::<Vec<_>>().join(", ");
    let launcher = |i: usize| format!("{{ \"id\": \"l{i}\", \"program\": \"app\" }}");
    let bundle = |n| {
        version_two(&format!(",\n  \"entries\": {{ \"launchers\": [{}] }}", many(n, &launcher)))
    };
    assert!(from_json(&bundle(16)).is_ok());
    assert!(error(&bundle(17)).contains("at most 16 launchers"));
    let task = |i: usize| format!("{{ \"id\": \"t{i}\", \"name\": \"T\" }}");
    let tasks = |n| format!("{MAIN}, \"tasks\": [{}]", many(n, &task));
    assert!(from_json(&with_launcher(&tasks(12))).is_ok());
    assert!(launcher_error(&tasks(13)).contains("at most 12 tasks"));
    let word = |_: usize| "\"w\"".to_string();
    for (key, why) in [("keywords", "at most 16 keywords"), ("arguments", "at most 16 arguments")] {
        let fields = |n| format!("{MAIN}, \"{key}\": [{}]", many(n, &word));
        assert!(from_json(&with_launcher(&fields(16))).is_ok(), "{key}");
        assert!(launcher_error(&fields(17)).contains(why), "{key}");
    }
}

/// A version 2 manifest whose app adds launchers as `fields` say.
fn with_added(fields: &str) -> String {
    version_two(&format!(",\n  \"entries\": {{ \"added_launchers\": {{ {fields} }} }}"))
}

#[test]
fn an_added_launcher_starts_the_program_with_its_id_in_the_arguments() {
    let text = with_added(r#""program": "app", "arguments": ["--site={id}", "--quiet"]"#);
    let manifest = from_json(&text).unwrap();
    let added = manifest.added_launchers().unwrap();
    assert_eq!(added.arguments_of("maps-2"), ["--site=maps-2", "--quiet"]);
    // An app that says nothing of them adds none.
    assert!(from_json(&with_launcher(MAIN)).unwrap().added_launchers().is_none());
}

#[test]
fn added_launchers_run_a_program_of_the_bundle_and_give_it_the_id_once() {
    for (fields, why) in [
        (
            r#""program": "other", "arguments": ["{id}"]"#,
            "added launchers run other, which programs does not name",
        ),
        (
            r#""program": "app", "arguments": ["--site"]"#,
            "one argument of added launchers holds {id}, and once",
        ),
        (
            r#""program": "app", "arguments": ["{id}", "{id}"]"#,
            "one argument of added launchers holds {id}, and once",
        ),
    ] {
        let said = error(&with_added(fields));
        assert!(said.ends_with(why), "{said}");
    }
    let many = vec![r#""a""#; launchers::ARGUMENTS_MAX].join(", ");
    let said = error(&with_added(&format!(r#""program": "app", "arguments": ["{{id}}", {many}]"#)));
    assert!(said.ends_with("added launchers give at most 16 arguments"), "{said}");
}

#[test]
fn the_id_of_an_added_launcher_is_one_word_and_longer_than_a_launchers() {
    let longest = "a".repeat(launchers::ADDED_ID_MAX);
    for id in ["maps", "0-9", &longest] {
        assert_eq!(launchers::check_added_id(id), Ok(()), "{id}");
    }
    for id in ["", "-maps", "Maps", "a/b", "a.b", &format!("{longest}a")] {
        assert!(launchers::check_added_id(id).is_err(), "{id}");
    }
    assert!(launchers::check_launcher_id(&longest).is_err());
}

/// What `entries`, `data` and a translation hold in manifest version 2, one
/// field a line, without the words that describe them.
#[cfg(feature = "schema")]
fn frozen_fields() -> String {
    use serde_json::Value;

    fn shape(value: &Value) -> Value {
        match value {
            Value::Object(object) => object
                .iter()
                .filter(|(key, _)| *key != "description")
                .map(|(key, value)| (key.clone(), shape(value)))
                .collect(),
            Value::Array(items) => items.iter().map(shape).collect(),
            other => other.clone(),
        }
    }
    fn references(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    match value.as_str() {
                        Some(name) if key == "$ref" => {
                            found.push(name.rsplit('/').next().unwrap_or(name).into());
                        }
                        _ => references(value, found),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| references(item, found)),
            _ => {}
        }
    }

    let schema: Value = serde_json::from_str(&schema()).expect("the schema is JSON");
    let mut next: Vec<String> = ["Entries", "Data", "Translation"].map(String::from).into();
    let mut lines = alloc::collections::BTreeMap::new();
    while let Some(name) = next.pop() {
        if lines.contains_key(&name) {
            continue;
        }
        let definition = &schema["$defs"][&name];
        assert!(!definition.is_null(), "the schema defines no {name}");
        references(definition, &mut next);
        lines.insert(name, shape(definition).to_string());
    }
    lines
        .into_iter()
        .map(|(name, fields)| format!("{name} {fields}\n"))
        .collect::<Vec<_>>()
        .concat()
}

#[cfg(feature = "schema")]
#[test]
fn what_version_2_holds_changes_only_with_the_version() {
    assert_eq!(VERSION, 2, "a new version has a file of its own beside frozen/version-2.txt");
    let now = frozen_fields();
    let kept: String = include_str!("frozen/version-2.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(|line| [line, "\n"])
        .collect();
    assert!(
        now == kept,
        "a field of manifest version 2 changed. What a released version means stays: give the \
         manifest a new version. Before Dukovo 1.0.0, a change that only adds may be put into \
         frozen/version-2.txt, which would then read:\n{now}"
    );
}
