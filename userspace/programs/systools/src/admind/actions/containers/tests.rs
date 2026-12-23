// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ffi::OsString;

use serde_json::{Value, json};

use super::super::show;
use super::super::{Prepared, REGISTRY, Registered};
use super::*;
use crate::containers::cli;

/// The actions on containers of one owner: those whose ids start with
/// `area` and a dot.
fn actions(area: &str) -> Vec<&'static dyn Registered> {
    let of = |id: &str| id.split_once('.').is_some_and(|(before, _)| before == area);
    REGISTRY.iter().copied().filter(|action| of(action.id())).collect()
}

/// The action `id`.
fn action(id: &str) -> &'static dyn Registered {
    *REGISTRY.iter().find(|action| action.id() == id).unwrap_or_else(|| panic!("no {id}"))
}

/// The person's action `verb`, prepared with `args`.
fn mine(verb: &str, args: Value) -> Prepared {
    let id = format!("containers.{verb}");
    action(&id).prepare(args).unwrap_or_else(|failure| panic!("{id}: {}", failure.detail))
}

/// The field and the words `args` are refused with.
fn refused(verb: &str, args: &Value) -> (Option<&'static str>, String) {
    let id = format!("containers.{verb}");
    let failure = action(&id).prepare(args.clone()).err().unwrap_or_else(|| panic!("{id} {args}"));
    (failure.field, failure.detail)
}

/// What each good example of every action runs, by its verb.
fn commands() -> Vec<(&'static str, Vec<String>)> {
    let argvs = |action: &'static dyn Registered| {
        let verb = action.id().split_once('.').unwrap().1;
        let (good, _, _) = action.example_values();
        good.into_iter().map(move |args| (verb, action.prepare(args).unwrap().argv))
    };
    actions(AREA).into_iter().flat_map(argvs).collect()
}

#[test]
fn both_owners_have_the_same_verbs_arguments_and_commands_and_differ_in_who_runs_them() {
    let (own, machine) = (actions(AREA), actions(MACHINE_AREA));
    assert_eq!((own.len(), machine.len()), (42, 42));
    for (own, machine) in own.iter().zip(&machine) {
        let id = own.id();
        assert_eq!(id.replacen("containers.", "containers-machine.", 1), machine.id());
        assert_eq!((own.area(), machine.area()), (AREA, MACHINE_AREA), "{id}");
        assert_eq!(own.path().replacen("/mine", "/machine", 1), machine.path(), "{id}");
        assert_eq!(format!("{} (the machine's)", own.title()), machine.title());
        assert_eq!(own.fields(), machine.fields(), "{id}");
        assert_eq!((own.changes(), own.long()), (machine.changes(), machine.long()), "{id}");
        assert_eq!((own.answers(), machine.answers()), (&[0][..], &[0][..]), "{id}");
        assert_eq!(own.secret_answer(), machine.secret_answer(), "{id}");
        let runs = if own.changes() { Runs::InSession } else { Runs::AsThePerson };
        assert_eq!((own.runs(), machine.runs()), (runs, Runs::AsAdministrator), "{id}");
        assert!(own.private() && machine.private(), "{id}");
        let (good, _, undo) = own.example_values();
        for args in good {
            let (own, machine) = (own.prepare(args.clone()), machine.prepare(args));
            let (own, machine) = (own.unwrap(), machine.unwrap());
            assert_eq!(own.argv, machine.argv, "{id}");
            assert_eq!(format!("elevate {}", show::command(&own)), show::command(&machine), "{id}");
        }
        let undone = machine.example_values().2;
        assert_eq!(
            undo.map(|undo| undo.action.replacen("containers.", "containers-machine.", 1)),
            undone.map(|undo| undo.action.to_string()),
            "{id}: its undo is the same owner's"
        );
    }
}

#[test]
fn every_command_is_one_that_containers_reads_and_answers_in_json() {
    for (verb, argv) in commands() {
        assert_eq!(argv[0], "containers", "{verb}");
        let words: Vec<OsString> = argv[1..].iter().map(OsString::from).collect();
        let read = cli::parse(&mut crate::args::Args::new("containers", words))
            .unwrap_or_else(|failure| panic!("{verb} runs {argv:?}: {}", failure.message));
        assert!(read.json && read.service.is_none(), "{verb}");
    }
}

#[test]
fn each_command_is_what_a_person_would_type() {
    let shown: Vec<String> = commands()
        .into_iter()
        .map(|(verb, argv)| {
            let words = argv[1..argv.len() - 1].join(" ");
            format!("{verb}: {words}")
        })
        .collect();
    let expected = [
        "list: list",
        "stats: stats",
        "inspect: inspect web",
        "env: env web",
        "processes: processes web",
        "logs: logs web",
        "logs: logs web --lines 50",
        "images: images",
        "image-flaws: image flaws 0123456789ab --kept",
        "search: search docker.io/nginx",
        "networks: networks",
        "volumes: volumes",
        "secrets: secrets",
        "checkpoints: checkpoints",
        "trust: trust",
        "usage: usage",
        "start: start web",
        "stop: stop web",
        "restart: restart web",
        "pause: pause web",
        "resume: resume web",
        "remove: remove web",
        "remove: remove web --force --volumes",
        "health: health web",
        "rename: rename web site",
        "connect: connect lan web",
        "disconnect: disconnect lan web",
        "checkpoint: checkpoint web",
        "checkpoint: checkpoint web --leave-running --tcp-established --to-file",
        "restore: restore web",
        "restore-file: restore --from-file web-20260102-030405.tar.gz --name site",
        "project-start: project start shop",
        "project-stop: project stop shop",
        "project-restart: project restart shop",
        "run: run --spec {\"image\":\"docker.io/library/nginx:1.29.3\",\"name\":\"web\"}",
        "pull: pull docker.io/library/nginx:1.29.3",
        "image-check: image flaws 0123456789ab",
        "image-remove: image remove 0123456789ab",
        "image-prune: image prune",
        "image-prune: image prune --all",
        "network-create: network create --spec {\"name\":\"lan\",\"subnet\":\"10.89.7.0/24\"}",
        "network-remove: network remove lan",
        "volume-create: volume create data",
        "volume-remove: volume remove data",
        "volume-prune: volume prune",
        "secret-remove: secret remove web-API_KEY",
    ];
    assert_eq!(shown, expected);
    // A flag that is false is as one left out.
    let args = json!({ "name": "web", "force": false, "volumes": true });
    assert_eq!(mine("remove", args).argv, ["containers", "remove", "web", "--volumes", "--json"]);
}

#[test]
fn what_may_take_long_is_a_task_and_a_change_says_itself_whether_it_changed_anything() {
    let tasks: Vec<&str> = actions(AREA)
        .iter()
        .filter(|action| action.long())
        .map(|action| action.id().split_once('.').unwrap().1)
        .collect();
    assert_eq!(
        tasks,
        [
            "stop",
            "restart",
            "remove",
            "health",
            "checkpoint",
            "restore",
            "restore-file",
            "project-start",
            "project-stop",
            "project-restart",
            "run",
            "pull",
            "image-check",
            "image-remove",
            "image-prune",
            "volume-prune",
        ]
    );
    for action in actions(MACHINE_AREA) {
        // The check of an image answers with its flaws alone.
        let tells = action.changes() && action.id() != "containers-machine.image-check";
        assert_eq!(action.changed_from_answer(), tells, "{}", action.id());
    }
}

#[test]
fn a_task_of_a_playbook_takes_changed_from_the_answer() {
    let stop = mine("stop", json!({ "name": "web" })).ansible;
    assert_eq!(stop.register, Some("answer"));
    assert_eq!(stop.changed_when.as_deref(), Some("(answer.stdout | from_json).changed"));
    assert!(!stop.become_root);
    let machine = action("containers-machine.stop").prepare(json!({ "name": "web" })).unwrap();
    assert!(machine.ansible.become_root);
    let list = mine("list", json!({})).ansible;
    assert_eq!(list.changed_when.as_deref(), Some("false"));
    // The check of an image cannot say.
    let check = mine("image-check", json!({ "id": "0123456789ab" })).ansible;
    assert_eq!((check.changed_when, check.failed_when), (None, None));
}

/// The request to run a container with the secrets `names`.
fn spec(names: &[&str]) -> String {
    json!({ "image": "docker.io/library/nginx:1.29.3", "name": "web", "secret_names": names })
        .to_string()
}

#[test]
fn the_secrets_of_a_container_go_to_its_command_s_input_as_pairs_and_nowhere_else() {
    let secrets = json!({ "PEM": "marker one\nmarker two\n", "API_KEY": "marker \"three\"" });
    let args = json!({ "spec": spec(&["PEM", "API_KEY"]), "secrets": secrets.to_string() });
    let run = mine("run", args);
    assert_eq!(
        run.input.as_ref().unwrap().bytes(),
        b"API_KEY\0marker \"three\"\0PEM\0marker one\nmarker two\n\0"
    );
    assert_eq!(run.args["secrets"], "(secret)");
    let shown = show::shown(&run, "https://nas.example:9090");
    let everywhere = format!("{:?} {} {shown:?}", run.argv, run.args);
    assert!(!everywhere.contains("marker"), "{everywhere}");
    // The command does not read the JSON the action takes, so what it does
    // read is said.
    assert_eq!(
        shown["typed"],
        "with each secret's name and value on its input, each ended by a NUL"
    );
    // A playbook makes the same pairs from a dictionary, with no line end
    // after them, and shows none of it.
    let task = &run.ansible;
    assert!(task.no_log);
    assert_eq!(task.params["stdin_add_newline"], false);
    assert_eq!(
        task.params["stdin"],
        "{% for name, value in secrets.items() %}{{ name }}{{ '\\0' }}{{ value }}{{ '\\0' }}\
         {% endfor %}"
    );
    // Without secrets the command reads nothing.
    let plain = mine("run", json!({ "spec": spec(&[]) }));
    assert!(plain.input.is_none() && !plain.ansible.no_log);
    assert!(plain.ansible.params.get("stdin").is_none() && show::typed(&plain).is_none());
}

#[test]
fn secrets_that_are_not_those_the_request_names_are_refused_without_being_repeated() {
    let marker = "marker-7c1d";
    for (names, secrets) in [
        (vec![], json!({ "KEY": marker }).to_string()),
        (vec!["KEY", "PEM"], json!({ "KEY": marker }).to_string()),
        (vec!["KEY"], json!({ "KEY": 7 }).to_string()),
        (vec!["KEY"], format!("{{\"KEY\": {marker}}}")),
        (vec!["KEY"], json!([marker]).to_string()),
        (vec!["KEY"], json!({ "KEY": format!("{marker}\0") }).to_string()),
    ] {
        let args = json!({ "spec": spec(&names), "secrets": secrets });
        let (field, why) = refused("run", &args);
        assert_eq!(field, Some("secrets"), "{names:?}: {why}");
        assert!(why.ends_with("Nothing was run.") && !why.contains(marker), "{why}");
    }
    // One that is named and not given is as wrong.
    assert_eq!(refused("run", &json!({ "spec": spec(&["KEY"]) })).0, Some("secrets"));
}

#[test]
fn a_request_is_read_before_anything_runs() {
    let (field, why) = refused("run", &json!({ "spec": r#"{"image":"a","privileged":true}"# }));
    assert_eq!(field, Some("spec"));
    assert!(why.contains("privileged"), "{why}");
    let long = json!({ "image": "x".repeat(17 << 10) }).to_string();
    assert_eq!(refused("run", &json!({ "spec": long })).0, Some("spec"));
    // The rules of a request that need no caller are met too.
    let image = "docker.io/library/nginx:1.29.3";
    let port = |host: u16| json!({ "host": host, "container": 80 });
    for (spec, words) in [
        (json!({ "image": "nginx" }), "is a short name"),
        (json!({ "image": image, "ports": [port(8080), port(8080)] }), "publish 8080/tcp twice"),
        (json!({ "image": image, "folders": [{ "source": "data", "target": "/d" }] }), "full path"),
    ] {
        let (field, why) = refused("run", &json!({ "spec": spec.to_string() }));
        assert_eq!(field, Some("spec"), "{why}");
        assert!(why.contains(words), "{why}");
    }
    // Those that need one are the command's: root may publish port 80, and
    // whether a folder may be given depends on whose it is.
    let folders = json!([{ "source": "/users/bob/data", "target": "/data" }]);
    let asked = json!({ "image": image, "ports": [port(80)], "folders": folders });
    mine("run", json!({ "spec": asked.to_string() }));
    let (field, why) = refused("network-create", &json!({ "spec": r#"{"name":"-l"}"# }));
    assert_eq!(field, Some("spec"));
    assert!(why.contains("network name"), "{why}");
    // The kinds of network that are root's alone are the command's to
    // refuse.
    mine("network-create", json!({ "spec": r#"{"name":"lan","driver":"macvlan"}"# }));
}

#[test]
fn an_image_to_pull_is_named_in_full() {
    for image in ["nginx", "library/nginx:1", "docker.io/library/NGINX"] {
        let (field, why) = refused("pull", &json!({ "image": image }));
        assert_eq!(field, Some("image"), "{image}");
        assert!(why.contains("CTR-104"), "{why}");
    }
}

#[test]
fn a_follow_that_is_checked_is_what_authd_is_asked_for() {
    let asked: Follow = serde_json::from_value(
        json!({ "owner": "machine", "name": "web", "logs": true, "lines": 9 }),
    )
    .unwrap();
    let (asked, words) = asked.checked().unwrap();
    assert_eq!((asked.owner, asked.lines), (Owner::Machine, 9));
    assert_eq!(words.join(" "), "containers follow web --logs --lines 9 --output json");
    let nothing: Follow = serde_json::from_value(json!({ "owner": "mine" })).unwrap();
    assert_eq!(nothing.checked().unwrap_err().field, "stats");
}
