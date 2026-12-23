// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Containers page of the web console, Dukovo Admin, over its HTTP API
//! (ADRs 1150 and 1151), on the disks of `containers-podman`: Podman for
//! everyone and the fixture images as archives, so that no step needs the
//! network. alice is an administrator; bob may use the console, is none,
//! and signs in on tty2, where he allows Podman and loads his images; carol
//! may use the console and owns nothing.
//!
//! bob runs, stops, starts, pauses, renames and removes a container of his
//! own, which lives in his resource domain, `people/bob`, under the memory
//! limit he gave it. Its secret is in no answer, task, journal row or log.
//! The machine's containers are ADM-106 for alice while her session is
//! locked and ADM-122 for bob; unlocked, hers name her as who started them
//! and live below `people/alice`. bob's task and journal row are his and
//! an administrator's to read, and not carol's, whose page is not told of
//! the events of his task either. Each read of the registry
//! whose route this test calls gives the JSON that its shown command prints
//! at a terminal, and each such change is called, for both owners; a change
//! that can be made twice says the second time that it changed nothing. A
//! wrong argument is ADM-125 with its field, a short image name in a spec
//! among them. An API token for `containers`
//! reaches its owner's containers alone, and an MCP client is offered none
//! of the changes that run in a person's session. The follows tell what
//! containers use and say, and end when the container stops or the session
//! locks. A Terminal pane runs a shell in a container as the container's
//! user, and a pane that is closed or locked leaves no shell in it. A
//! container service is planned, which leaves no journal row, then added,
//! read and removed. A prune removes named volumes too. A checkpoint file
//! is restored under a new name, and under a taken one is CTR-106.
//!
//! admind's log lines are on the serial log, and the console's own log
//! (`log --all`) is searched in alice's pane. When a step fails, look there
//! first; the screen shows tty1 or tty2, whichever the step typed in. Run
//! the case with `--timeout 3600`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::console_client::{
    ALICE_PASSWORD, Browser, Console, Events, Pane, Reply, Socket, events_named,
};
use super::super::*;
use super::containers_podman::{ARCHIVES, DISKS, PODMAN_FILE, first_run, install, ready};

const BOB_PASSWORD: &str = "looking-glass";
const CAROL_PASSWORD: &str = "mock-turtle";

/// The value of every container's secret, `TOKEN`, which nothing may show.
const SECRET: &str = "cheshire-7f3a91";

/// `SECRET` as a pattern of grep, so that the command line that searches
/// for it, which the audit log keeps, is not itself a match.
const SECRET_PATTERN: &str = "cheshire-7f3a9[1]";

/// The memory limit a container is given, 64 MiB.
const MEMORY: u64 = 64 << 20;

/// The port the container service publishes.
const PORT: u16 = 8085;

/// The name of the container service, and of the container Spark makes.
const SERVICE: &str = "web";

/// The size of a Terminal pane as the page opens one.
const SIZE: (u32, u32) = (80, 24);

/// How long the client reads after a shell drew its prompt before it types,
/// as `admin-terminal` does: longer than a shell's wait for a cursor answer.
const SETTLE: u64 = 5;

/// This test's name, as an action's `tests.route` names the boot test that
/// calls its route.
const ROUTE: &str = "admin-containers";

/// The verbs of the contract that read, for each owner.
const READS: [&str; 15] = [
    "list",
    "stats",
    "inspect",
    "env",
    "processes",
    "logs",
    "images",
    "image-flaws",
    "search",
    "networks",
    "volumes",
    "secrets",
    "checkpoints",
    "trust",
    "usage",
];

/// The verbs that change, for each owner.
const CHANGES: [&str; 27] = [
    "start",
    "stop",
    "restart",
    "pause",
    "resume",
    "remove",
    "health",
    "rename",
    "connect",
    "disconnect",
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
    "network-create",
    "network-remove",
    "volume-create",
    "volume-remove",
    "volume-prune",
    "secret-remove",
];

/// The changes that answer with a task.
const TASKS: [&str; 16] = [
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
];

/// The services' actions that the Containers page adds, and whether each
/// changes something.
const SERVICE_ACTIONS: [(&str, bool); 6] = [
    ("service.container", false),
    ("service.container-flaws", false),
    ("service.plan-container", false),
    ("service.container-check", true),
    ("service.add-container", true),
    ("service.remove", true),
];

/// The command of the shell that a pane in a container runs, as
/// `containers processes` shows it. The standing container's own command is
/// `sh -c`, so the two do not meet.
const PANE_SHELL: &str = "/bin/sh";

/// A program that shell runs and waits for, which goes with the pane too.
const PANE_PROGRAM: &str = "sleep 301";

/// One it runs in the background, as a person starts a server and forgets
/// it: in a process group of its own, which no terminal's end reaches.
const PANE_BACKGROUND: &str = "sleep 302";

/// How long a container may still run the shell of a pane that has ended:
/// Hull hangs the shell up at once and kills what ignores that 5 s later.
const SHELL_ENDS: Duration = Duration::from_secs(15);

/// How long the program typed in a pane may take to start.
const PROGRAM_STARTS: Duration = Duration::from_secs(15);

/// The test.
pub const CASE: Case = Case {
    name: "admin-containers",
    about: "The web console's Containers page over its API (ADRs 1150 and 1151), with no network: bob, no administrator, runs, lists, inspects, measures, stops (changed, then unchanged), starts, pauses, renames and removes a container of his own in his resource domain, and its secret is in no answer, task, journal row or log; the machine's containers are ADM-106 for alice locked and ADM-122 for bob, and unlocked they name alice as who started them and are below her domain; bob's task and journal row are read by him and alice and not by carol; every read of the registry that this test calls answers the JSON its shown command prints, and every such change is called for both owners; a wrong argument is ADM-125 with its field; an API token for containers reads and changes its owner's and is refused the machine's, and an MCP client is offered no change that runs in a person's session; follows tell stats and log lines and end with container-stopped, or locked for the machine's; a Terminal pane in a container runs its user's shell; a task's event reaches its owner's page and not carol's; panes of the machine's that are closed or locked leave no shell; a spec with a short image name is ADM-125; a prune removes unused named volumes; a container service is planned with no row, added, started, read and removed; a checkpoint file is restored under a new name and a second time under it is CTR-106",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: admin_containers,
    disks: DISKS,
    second: None,
};

/// Whose containers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Mine,
    Machine,
}

impl Owner {
    /// The start of its actions' IDs.
    fn prefix(self) -> &'static str {
        match self {
            Owner::Mine => "containers",
            Owner::Machine => "containers-machine",
        }
    }

    /// Who the test asks as: bob for his own, alice for the machine's.
    fn who(self) -> Who {
        match self {
            Owner::Mine => Who::Bob,
            Owner::Machine => Who::Alice,
        }
    }

    /// The container that stays through the reads, follows and terminals.
    fn standing(self) -> &'static str {
        match self {
            Owner::Mine => "cache",
            Owner::Machine => "db",
        }
    }

    /// The domain below which its containers run.
    fn domain(self) -> &'static str {
        match self {
            Owner::Mine => "people/bob/",
            Owner::Machine => "people/alice/",
        }
    }

    /// The word of the follow's and the terminal's `owner`.
    fn word(self) -> &'static str {
        match self {
            Owner::Mine => "mine",
            Owner::Machine => "machine",
        }
    }
}

/// Who asks the console.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Who {
    Alice,
    Bob,
    Carol,
}

impl Who {
    fn name(self) -> &'static str {
        match self {
            Who::Alice => "alice",
            Who::Bob => "bob",
            Who::Carol => "carol",
        }
    }
}

/// An action as the list gives it.
struct Action {
    path: String,
    posts: bool,
    changes: bool,
    route: String,
}

/// What the test keeps from one section to the next.
struct Test {
    console: Console,
    pane: Pane,
    alice: Browser,
    bob: Browser,
    carol: Browser,
    actions: BTreeMap<String, Action>,
    /// The actions that ran, or were read, as this test's route.
    done: BTreeSet<String>,
    /// The console the screen shows, 1 or 2.
    tty: u8,
    /// The fixtures' full names.
    alpine: String,
    nginx: String,
    busybox: String,
}

impl Test {
    fn browser(&mut self, who: Who) -> &mut Browser {
        match who {
            Who::Alice => &mut self.alice,
            Who::Bob => &mut self.bob,
            Who::Carol => &mut self.carol,
        }
    }

    /// Shows console `tty`, whose shell takes what is typed next.
    fn switch(&mut self, vm: &mut Vm, tty: u8) -> Result<(), String> {
        if self.tty != tty {
            vm.press(&[if tty == 1 { "alt-f1" } else { "alt-f2" }])?;
            self.tty = tty;
        }
        Ok(())
    }

    /// alice's pane, with elevate unlocked.
    fn root(&mut self, vm: &mut Vm) -> Result<(), String> {
        self.switch(vm, 1)?;
        unlock(vm)
    }

    /// Keeps alice's web session unlocked for at least two minutes more.
    fn unlocked(&mut self) -> Result<(), String> {
        let session = self.get(Who::Alice, "/api/1/session")?.must("her session", 200)?;
        if session.json()?["unlock_seconds"].as_u64().is_some_and(|left| left > 120) {
            return Ok(());
        }
        let unlock = json!({"kind": "password", "password": ALICE_PASSWORD});
        self.post(Who::Alice, "/api/1/unlock", &unlock)?.must("her unlocking", 200)?;
        Ok(())
    }

    fn lock(&mut self) -> Result<(), String> {
        self.post(Who::Alice, "/api/1/lock", &json!({}))?.must("lock", 200)?;
        Ok(())
    }

    fn get(&mut self, who: Who, path: &str) -> Result<Reply, String> {
        let browser = match who {
            Who::Alice => &mut self.alice,
            Who::Bob => &mut self.bob,
            Who::Carol => &mut self.carol,
        };
        no_secret(path, self.console.get(browser, path)?)
    }

    fn post(&mut self, who: Who, path: &str, body: &Value) -> Result<Reply, String> {
        let browser = match who {
            Who::Alice => &mut self.alice,
            Who::Bob => &mut self.bob,
            Who::Carol => &mut self.carol,
        };
        no_secret(path, self.console.post(browser, path, body)?)
    }

    /// The method, address and body of the route of `id` with `args`, by
    /// the list's `path` and `method`.
    fn request(&self, id: &str, args: &Value) -> Result<(bool, String, Value), String> {
        let action = self.actions.get(id).ok_or_else(|| format!("the list has no {id}"))?;
        let (path, rest) = fill(&action.path, args)?;
        if action.posts {
            Ok((true, path, rest))
        } else {
            Ok((false, format!("{path}{}", query(&rest)), Value::Null))
        }
    }

    /// Calls the route of `id` for `who`, whatever the answer.
    fn call(&mut self, who: Who, id: &str, args: &Value) -> Result<Reply, String> {
        let (posts, path, body) = self.request(id, args)?;
        if posts { self.post(who, &path, &body) } else { self.get(who, &path) }
    }

    /// The JSON of the read `verb` of `owner`, which must be answered 200.
    fn read(&mut self, owner: Owner, verb: &str, args: &Value) -> Result<Value, String> {
        if owner == Owner::Machine {
            self.unlocked()?;
        }
        let id = format!("{}.{verb}", owner.prefix());
        self.call(owner.who(), &id, args)?.must(&format!("{id} with {args}"), 200)?.json()
    }

    /// Waits up to `seconds` for the task `id` to end, and gives it.
    fn task(&mut self, who: Who, id: i64, seconds: u64) -> Result<Value, String> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            let path = format!("/api/1/tasks/{id}");
            let task = self.get(who, &path)?.must(&path, 200)?.json()?;
            if !matches!(task["state"].as_str(), Some("waiting" | "running")) {
                return Ok(task);
            }
            if Instant::now() >= deadline {
                return Err(format!("task {id} has not ended in {seconds} s: {task}"));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Calls the change `id` for `who`: the answer is 200 with `changed`,
    /// or 202 with a task that must be done. Gives the answer, or the
    /// task.
    fn changed_by(&mut self, who: Who, id: &str, args: &Value) -> Result<Value, String> {
        let reply = self.call(who, id, args)?;
        let what = format!("{id} with {args} by {}", who.name());
        let answer = if reply.status == 202 {
            let task = reply.json()?["task"].as_i64().ok_or("a 202 with no task number")?;
            let task = self.task(who, task, 600)?;
            if task["state"] != json!("done") {
                return Err(format!("{what} ended as {task}, not done"));
            }
            task
        } else {
            reply.must(&what, 200)?.json()?
        };
        self.done.insert(id.to_string());
        Ok(answer)
    }

    /// Calls the change `verb` of `owner`, which answers with a task just
    /// when the contract says so, and gives the answer or the task.
    fn change(&mut self, owner: Owner, verb: &str, args: &Value) -> Result<Value, String> {
        if owner == Owner::Machine {
            self.unlocked()?;
        }
        let id = format!("{}.{verb}", owner.prefix());
        let answer = self.changed_by(owner.who(), &id, args)?;
        if answer.get("state").is_some() != TASKS.contains(&verb) {
            return Err(format!("{id} is answered {answer}: a task and an answer are mixed up"));
        }
        Ok(answer)
    }

    /// [`Test::change`], which must say that `changed` is `want`.
    fn expect(&mut self, owner: Owner, verb: &str, args: &Value, want: bool) -> Result<(), String> {
        let answer = self.change(owner, verb, args)?;
        if answer["changed"] != json!(want) {
            return Err(format!(
                "{}.{verb} with {args} says changed {}, not {want}: {answer}",
                owner.prefix(),
                answer["changed"]
            ));
        }
        Ok(())
    }

    /// The change `args` is made, then asked again and changes nothing.
    fn twice(&mut self, owner: Owner, verb: &str, args: &Value) -> Result<(), String> {
        self.expect(owner, verb, args, true)?;
        self.expect(owner, verb, args, false)
    }

    /// The change fails with an error ID that starts with `error`: at once
    /// with 422, or as a failed task whose note or log says it.
    fn fails(&mut self, owner: Owner, verb: &str, args: &Value, error: &str) -> Result<(), String> {
        if owner == Owner::Machine {
            self.unlocked()?;
        }
        let id = format!("{}.{verb}", owner.prefix());
        let reply = self.call(owner.who(), &id, args)?;
        self.done.insert(id.clone());
        if reply.status == 202 {
            let task = reply.json()?["task"].as_i64().ok_or("a 202 with no task number")?;
            let task = self.task(owner.who(), task, 300)?;
            let said = format!("{} {}", task["note"], task["log"]);
            if task["state"] != json!("failed") || !said.contains(error) {
                return Err(format!("{id} with {args} ended as {task}, not failed with {error}"));
            }
            return Ok(());
        }
        let said = reply.json()?["error"]["id"].as_str().unwrap_or_default().to_string();
        if reply.status != 422 || !said.starts_with(error) {
            return Err(format!(
                "{id} with {args} was answered {} {}, not {error} with 422",
                reply.status, reply.body
            ));
        }
        Ok(())
    }

    /// The ID of the image `name` of `owner`'s store, without `sha256:`.
    fn image_id(&mut self, owner: Owner, name: &str) -> Result<String, String> {
        let images = self.read(owner, "images", &json!({}))?;
        let id = images
            .as_array()
            .into_iter()
            .flatten()
            .find(|image| {
                image["names"].as_array().is_some_and(|all| all.iter().any(|n| n == name))
            })
            .and_then(|image| image["id"].as_str())
            .ok_or_else(|| format!("{} images has no {name}: {images}", owner.prefix()))?;
        Ok(id.trim_start_matches("sha256:").to_string())
    }
}

/// `reply`, unless it holds the secret's value.
fn no_secret(path: &str, reply: Reply) -> Result<Reply, String> {
    if reply.body.contains(SECRET) {
        return Err(format!("the answer of {path} holds the secret's value"));
    }
    Ok(reply)
}

/// The address of `template` with each `{name}` part filled in from `args`,
/// and the arguments the address does not hold.
fn fill(template: &str, args: &Value) -> Result<(String, Value), String> {
    let mut rest = args.as_object().cloned().unwrap_or_default();
    let mut parts = Vec::new();
    for part in template.split('/') {
        match part.strip_prefix('{').and_then(|inner| inner.strip_suffix('}')) {
            Some(name) => {
                let value = rest.remove(name);
                let value = value.as_ref().and_then(Value::as_str);
                let value = value.ok_or_else(|| format!("{args} has no {name} for {template}"))?;
                parts.push(value.to_string());
            }
            None => parts.push(part.to_string()),
        }
    }
    Ok((parts.join("/"), Value::Object(rest)))
}

/// The query of a read's address for `args`. The test's values need no
/// escapes: names, numbers and a term with a slash.
fn query(args: &Value) -> String {
    let pairs: Vec<String> = args
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| match value {
            Value::String(text) => format!("{name}={text}"),
            other => format!("{name}={other}"),
        })
        .collect();
    if pairs.is_empty() { String::new() } else { format!("?{}", pairs.join("&")) }
}

/// The spec of a container `name` that runs until it is stopped, ends at
/// once on SIGTERM, and whose command line holds `mark-name`.
fn spec(alpine: &str, name: &str) -> Value {
    let command =
        format!(": mark-{name}; trap exit TERM; echo started-{name}; while :; do sleep 1; done");
    json!({"image": alpine, "name": name, "command": ["sh", "-c", command]})
}

/// The arguments of `run` for a container with an environment value, a
/// secret, a health check and a memory limit.
fn run_args(alpine: &str, name: &str) -> Value {
    let mut spec = spec(alpine, name);
    spec["environment"] = json!([{"name": "GREETING", "value": "hi-there"}]);
    spec["secret_names"] = json!(["TOKEN"]);
    spec["health"] = json!({"command": ["true"], "every": 30});
    spec["memory"] = json!(MEMORY);
    json!({"spec": spec.to_string(), "secrets": json!({"TOKEN": SECRET}).to_string()})
}

/// Runs `command` in the pane shown, which must end with status 0.
fn typed(vm: &mut Vm, command: &str, seconds: u64) -> Result<(), String> {
    run_within(vm, &format!("clear; {command}; echo \"status $?\""), seconds)?;
    vm.expect_screen(&["status 0"])
}

fn admin_containers(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    vm.expect_anywhere("netd: net0 has 10.0.2.15/24")?;
    vm.expect_anywhere("admind: answers at ")?;
    let fixtures = super::super::container_fixtures::fixtures()?;
    let name = |image: &str| -> Result<String, String> {
        Ok(fixtures.get(image).ok_or_else(|| format!("no fixture {image}"))?.reference())
    };
    let (alpine, nginx, busybox) = (name("alpine")?, name("nginx")?, name("busybox")?);

    install(vm, PODMAN_FILE, true)?;
    unlock(vm)?;
    first_run(vm, "elevate podman --version", "podman version 6.2.1")?;
    machine_is_prepared(vm, &alpine, &busybox)?;
    let pane = Pane::open()?;
    bob_is_prepared(vm, &alpine, &busybox)?;

    let mut test = Test {
        console: Console::open(vm)?,
        pane,
        alice: Browser::default(),
        bob: Browser::default(),
        carol: Browser::default(),
        actions: BTreeMap::new(),
        done: BTreeSet::new(),
        tty: 2,
        alpine,
        nginx,
        busybox,
    };
    for (who, password) in
        [(Who::Alice, ALICE_PASSWORD), (Who::Bob, BOB_PASSWORD), (Who::Carol, CAROL_PASSWORD)]
    {
        let browser = match who {
            Who::Alice => &mut test.alice,
            Who::Bob => &mut test.bob,
            Who::Carol => &mut test.carol,
        };
        test.console.sign_in(browser, who.name(), password)?;
        test.console.read_session(browser)?;
    }
    the_list(&mut test)?;

    let bobs_run = lifecycle(vm, &mut test, Owner::Mine)?;
    standing(&mut test, Owner::Mine)?;
    lifecycle(vm, &mut test, Owner::Machine)?;
    standing(&mut test, Owner::Machine)?;
    not_bobs_list(&mut test)?;
    who_may(&mut test)?;
    tasks_and_journal(&mut test, bobs_run)?;
    checkpoints(&mut test, Owner::Mine)?;
    checkpoints(&mut test, Owner::Machine)?;
    let service_image = service_is_added(vm, &mut test)?;
    reads_as_commands(vm, &mut test, &service_image)?;
    follows(&mut test)?;
    terminals(vm, &mut test)?;
    tokens_and_clients(vm, &mut test)?;
    wrong_arguments(&mut test)?;
    other_changes(&mut test, Owner::Mine)?;
    other_changes(&mut test, Owner::Machine)?;
    service_is_removed(vm, &mut test)?;
    secret_nowhere(vm, &mut test)?;
    every_action_ran(&test)?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// On tty1, alice makes bob and carol, and loads the machine's images and
/// OSV's exports, a Compose project's container and a secret of no
/// container's. Root's image flaws read the exports with no network, as
/// copies made now are fresh.
fn machine_is_prepared(vm: &mut Vm, alpine: &str, busybox: &str) -> Result<(), String> {
    unlock(vm)?;
    for (name, password) in [("bob", BOB_PASSWORD), ("carol", CAROL_PASSWORD)] {
        typed(
            vm,
            &format!(
                "elevate sh -c 'echo {password} | user add {name}; user set --yes --console {name}'"
            ),
            120,
        )?;
    }
    unlock(vm)?;
    typed(vm, &format!("elevate podman load -i {ARCHIVES}/alpine.tar"), 900)?;
    typed(vm, &format!("elevate podman load -i {ARCHIVES}/busybox.tar"), 900)?;
    unlock(vm)?;
    typed(
        vm,
        &format!(
            "elevate mkdir -p /system/state/hull/osv && elevate cp {ARCHIVES}/Alpine.zip \
             {ARCHIVES}/Debian.zip /system/state/hull/osv/"
        ),
        300,
    )?;
    typed(
        vm,
        &format!(
            "elevate podman create --name worker --label com.docker.compose.project=shop {alpine} \
             sh -c 'trap exit TERM; while :; do sleep 1; done' && elevate sh -c 'printf x | \
             podman secret create loose -' && elevate podman images {busybox}"
        ),
        300,
    )
}

/// On tty2, bob signs in and prepares what is his: Podman allowed to run
/// with his access, which only a console can ask, his images, an OSV
/// export, a project's container, one that runs as user 33 for the
/// Terminal, and a secret of no container's.
fn bob_is_prepared(vm: &mut Vm, alpine: &str, busybox: &str) -> Result<(), String> {
    vm.press(&["alt-f2"])?;
    vm.expect_anywhere("consoled: started /system/commands/login on tty2 as process ")?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    vm.expect_anywhere("authd: bob signed in on pts/")?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    typed(vm, &format!("podman load -i {ARCHIVES}/alpine.tar"), 900)?;
    typed(vm, &format!("podman load -i {ARCHIVES}/busybox.tar && podman images {busybox}"), 900)?;
    typed(
        vm,
        &format!("mkdir -p ~/.cache/hull/osv && cp {ARCHIVES}/Alpine.zip ~/.cache/hull/osv/"),
        300,
    )?;
    typed(
        vm,
        &format!(
            "podman create --name worker --label com.docker.compose.project=shop {alpine} sh -c \
             'trap exit TERM; while :; do sleep 1; done' && podman run -d --name user33 --user 33 \
             {alpine} sh -c 'trap exit TERM; while :; do sleep 1; done' && printf x | podman \
             secret create loose -"
        ),
        300,
    )
}

/// Takes the actions of GET /api/1/actions, which must have each verb of
/// the contract for both owners, each naming this test as the one that
/// calls its route, and the services' own.
fn the_list(test: &mut Test) -> Result<(), String> {
    let list = test.get(Who::Alice, "/api/1/actions")?.must("the action list", 200)?.json()?;
    for row in list.as_array().ok_or("the action list is no array")? {
        let text = |key: &str| {
            row[key].as_str().map(str::to_string).ok_or_else(|| format!("{row} has no {key}"))
        };
        let action = Action {
            path: text("path")?,
            posts: text("method")? == "POST",
            changes: row["changes"].as_bool().ok_or_else(|| format!("{row} has no changes"))?,
            route: row["tests"]["route"].as_str().unwrap_or_default().to_string(),
        };
        test.actions.insert(text("id")?, action);
    }
    let owners = [Owner::Mine, Owner::Machine];
    let wanted = owners.iter().flat_map(|owner| {
        let reads = READS.iter().map(move |verb| (format!("{}.{verb}", owner.prefix()), false));
        let changes = CHANGES.iter().map(move |verb| (format!("{}.{verb}", owner.prefix()), true));
        reads.chain(changes)
    });
    let services = SERVICE_ACTIONS.iter().map(|(id, changes)| (id.to_string(), *changes));
    // Which boot test calls a service's route is the registry's to say.
    let wrong: Vec<String> = wanted
        .filter(|(id, changes)| {
            test.actions.get(id).is_none_or(|a| a.changes != *changes || a.route != ROUTE)
        })
        .chain(
            services
                .filter(|(id, changes)| test.actions.get(id).is_none_or(|a| a.changes != *changes)),
        )
        .map(|(id, _)| id)
        .collect();
    if wrong.is_empty() {
        return Ok(());
    }
    Err(format!("the list lacks, or has with another kind or boot test: {}", wrong.join(", ")))
}

/// A container `web` of `owner`, from run to remove: what each read says of
/// it, where it runs, and each change of its state, twice where the second
/// changes nothing. Gives the number of the task that ran it.
fn lifecycle(vm: &mut Vm, test: &mut Test, owner: Owner) -> Result<i64, String> {
    let name = json!({"name": "web"});
    let run = test.change(owner, "run", &run_args(&test.alpine, "web"))?;
    let task = run["id"].as_i64().ok_or_else(|| format!("run's task has no id: {run}"))?;
    if run["changed"] != json!(true) {
        return Err(format!("{}.run says it changed nothing: {run}", owner.prefix()));
    }
    reads_of_a_container(test, owner, "web")?;
    in_its_domain(vm, test, owner, "web")?;

    test.twice(owner, "stop", &name)?;
    let stopped = test.read(owner, "inspect", &name)?;
    if !matches!(stopped["state"].as_str(), Some("exited" | "stopped")) {
        return Err(format!("web is not stopped after stop: {stopped}"));
    }
    test.twice(owner, "start", &name)?;
    test.twice(owner, "pause", &name)?;
    test.twice(owner, "resume", &name)?;
    test.expect(owner, "rename", &json!({"name": "web", "new": "web-2"}), true)?;
    test.expect(owner, "rename", &json!({"name": "web-2", "new": "web-2"}), false)?;
    test.expect(owner, "rename", &json!({"name": "web-2", "new": "web"}), true)?;
    let remove = json!({"name": "web", "force": true, "volumes": true});
    test.expect(owner, "remove", &remove, true)?;
    let list = test.read(owner, "list", &json!({}))?;
    if row_named(&list, "web").is_some() {
        return Err(format!("web is listed after remove: {list}"));
    }
    Ok(task)
}

/// The row of `list` whose name is `name`.
fn row_named<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find(|row| row["name"] == name)
}

/// What list, inspect, env, stats, processes and logs say of the running
/// container `name`, made by [`run_args`].
fn reads_of_a_container(test: &mut Test, owner: Owner, name: &str) -> Result<(), String> {
    let asked = json!({"name": name});
    let list = test.read(owner, "list", &json!({}))?;
    let started_by = match owner {
        Owner::Mine => Value::Null,
        Owner::Machine => json!("alice"),
    };
    if !row_named(&list, name)
        .is_some_and(|row| row["state"] == "running" && row["started_by"] == started_by)
    {
        return Err(format!("{name} is not running, started_by {started_by}, in {list}"));
    }
    let inspect = test.read(owner, "inspect", &asked)?;
    let hidden = inspect["environment"]
        .as_array()
        .is_some_and(|all| all.iter().all(|one| one["value"].is_null()));
    if inspect["limits"]["memory"] != json!(MEMORY) || !hidden {
        return Err(format!("inspect has not the limit {MEMORY}, or shows a value: {inspect}"));
    }
    let env = test.read(owner, "env", &asked)?;
    let has = |variable: &str, value: &Value, secret: bool| {
        env.as_array().is_some_and(|all| {
            all.iter()
                .any(|v| v["name"] == variable && &v["value"] == value && v["secret"] == secret)
        })
    };
    if !has("GREETING", &json!("hi-there"), false) || !has("TOKEN", &Value::Null, true) {
        return Err(format!("env is not GREETING=hi-there and a hidden TOKEN: {env}"));
    }
    let stats = test.read(owner, "stats", &json!({}))?;
    let counted = stats.as_array().is_some_and(|all| {
        all.iter().any(|row| {
            row["id"] == inspect["id"]
                && row["memory_limit"] == json!(MEMORY)
                && row["processes"].as_u64().is_some_and(|count| count > 0)
        })
    });
    if !counted {
        return Err(format!("stats has no row of {name} with its limit and processes: {stats}"));
    }
    let processes = test.read(owner, "processes", &asked)?;
    if !processes.as_array().is_some_and(|all| all.iter().any(|p| commands_hold(p, "sleep"))) {
        return Err(format!("processes of {name} lists no sleep: {processes}"));
    }
    let logs = test.read(owner, "logs", &json!({"name": name, "lines": 20}))?;
    let started = format!("started-{name}");
    if !logs.as_array().is_some_and(|all| all.iter().any(|line| line["text"] == json!(started))) {
        return Err(format!("the log of {name} has no line {started}: {logs}"));
    }
    Ok(())
}

/// Whether a row of `processes` has `word` in its command.
fn commands_hold(row: &Value, word: &str) -> bool {
    row["command"].as_str().is_some_and(|command| command.contains(word))
}

/// Root's ps shows the container's shell in a domain below its owner's,
/// where its limits are set and its use is counted.
fn in_its_domain(vm: &mut Vm, test: &mut Test, owner: Owner, name: &str) -> Result<(), String> {
    test.root(vm)?;
    // The bracket keeps grep's own command line from matching.
    let (head, last) = name.split_at(name.len() - 1);
    let ps = test
        .pane
        .output(vm, &format!("elevate ps -e -o domain,args | grep 'mark-{head}[{last}]'"))?;
    let below = owner.domain();
    let all_below = !ps.trim().is_empty()
        && ps
            .lines()
            .all(|line| line.split_whitespace().next().is_some_and(|d| d.starts_with(below)));
    if !all_below {
        return Err(format!("{name}'s processes are not in a domain below {below}: {ps:?}"));
    }
    Ok(())
}

/// Makes what the reads, follows and terminals need of `owner`: the
/// standing container, a volume and the advisories' check of alpine.
fn standing(test: &mut Test, owner: Owner) -> Result<(), String> {
    test.change(owner, "run", &run_args(&test.alpine, owner.standing()))?;
    test.expect(owner, "volume-create", &json!({"volume": "data"}), true)?;
    let alpine = test.alpine.clone();
    let id = test.image_id(owner, &alpine)?;
    test.change(owner, "image-check", &json!({"id": id}))?;
    Ok(())
}

/// bob's list is of his containers, and the machine's are not in it.
fn not_bobs_list(test: &mut Test) -> Result<(), String> {
    let list = test.read(Owner::Mine, "list", &json!({}))?;
    if row_named(&list, Owner::Machine.standing()).is_some()
        || row_named(&list, Owner::Mine.standing()).is_none()
    {
        return Err(format!("bob's list is not his containers alone: {list}"));
    }
    Ok(())
}

/// Arguments that read well, for a change or read that must be refused
/// before anything runs.
fn any_args(verb: &str, image: &str, id: &str) -> Value {
    match verb {
        "inspect" | "env" | "processes" | "logs" | "start" | "stop" | "restart" | "pause"
        | "resume" | "remove" | "health" | "checkpoint" | "restore" => json!({"name": "db"}),
        "rename" => json!({"name": "db", "new": "db-2"}),
        "connect" | "disconnect" => json!({"name": "db", "network": "backend"}),
        "restore-file" => json!({"file": "db-20260101-000000.tar.gz"}),
        "project-start" | "project-stop" | "project-restart" => json!({"project": "shop"}),
        "run" => json!({"spec": spec(image, "other").to_string()}),
        "pull" => json!({"image": image}),
        "image-flaws" | "image-check" | "image-remove" => json!({"id": id}),
        "search" => json!({"term": "alpine"}),
        "network-create" => json!({"spec": json!({"name": "backend"}).to_string()}),
        "network-remove" => json!({"network": "backend"}),
        "volume-create" | "volume-remove" => json!({"volume": "data"}),
        "secret-remove" => json!({"secret": "loose"}),
        _ => json!({}),
    }
}

/// Every read and change of the machine's containers is ADM-122 for bob and
/// ADM-106 for alice while her session is locked, and nothing is run.
fn who_may(test: &mut Test) -> Result<(), String> {
    let alpine = test.alpine.clone();
    let id = test.image_id(Owner::Machine, &alpine)?;
    let before = test.read(Owner::Machine, "list", &json!({}))?;
    test.lock()?;
    for verb in READS.iter().chain(&CHANGES) {
        let action = format!("containers-machine.{verb}");
        let args = any_args(verb, &alpine, &id);
        test.call(Who::Bob, &action, &args)?.refused(
            &format!("{action} by bob"),
            403,
            "ADM-122",
        )?;
        test.call(Who::Alice, &action, &args)?.refused(
            &format!("{action} by alice, locked"),
            403,
            "ADM-106",
        )?;
    }
    let after = test.read(Owner::Machine, "list", &json!({}))?;
    if names_and_states(&before) != names_and_states(&after) {
        return Err(format!("refused calls changed the machine's: {before} became {after}"));
    }
    Ok(())
}

/// The names and states of a list of containers, in order of name.
fn names_and_states(list: &Value) -> Vec<String> {
    let mut all: Vec<String> = list
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| format!("{} {}", row["name"], row["state"]))
        .collect();
    all.sort();
    all
}

/// The task that ran bob's container, and its journal row, are read by bob
/// and by alice, an administrator, and by no one else.
fn tasks_and_journal(test: &mut Test, task: i64) -> Result<(), String> {
    let path = format!("/api/1/tasks/{task}");
    for who in [Who::Bob, Who::Alice] {
        let read = test.get(who, &path)?.must(&format!("bob's task for {}", who.name()), 200)?;
        let read = read.json()?;
        if read["who"] != json!("bob") || read["action"] != json!("containers.run") {
            return Err(format!("{} reads bob's task as {read}", who.name()));
        }
    }
    test.get(Who::Carol, &path)?.refused("bob's task for carol", 404, "ADM-127")?;
    for who in [Who::Bob, Who::Alice, Who::Carol] {
        let listed = test.get(who, "/api/1/tasks?limit=200")?.must("the tasks", 200)?.json()?;
        let has_task =
            listed["tasks"].as_array().is_some_and(|all| all.iter().any(|t| t["id"] == task));
        let journal =
            test.get(who, "/api/1/changes?limit=200")?.must("the journal", 200)?.json()?;
        let rows = journal["changes"].as_array().ok_or("the journal has no changes")?;
        let has_row = rows.iter().any(|row| row["task"] == task && row["who"] == "bob");
        let sees = who != Who::Carol;
        if has_task != sees || has_row != sees {
            return Err(format!(
                "{} is listed bob's task: {has_task}, and its row: {has_row}; wanted {sees} of both",
                who.name()
            ));
        }
        let bobs = |row: &Value| {
            row["who"] == "bob"
                && row["action"].as_str().is_some_and(|id| id.starts_with("containers."))
        };
        if !sees && rows.iter().any(bobs) {
            return Err(format!("carol reads rows of bob's containers: {journal}"));
        }
    }
    task_events(test)
}

/// The events of a task of bob's reach his open page and not carol's.
fn task_events(test: &mut Test) -> Result<(), String> {
    let bobs = test.console.events(&test.bob)?;
    let carols = test.console.events(&test.carol)?;
    // Both streams have begun before the task does.
    for stream in [&bobs, &carols] {
        event(stream, "unlock", 30, |_| true)?;
    }
    let name = json!({"name": Owner::Mine.standing()});
    let task = test.change(Owner::Mine, "health", &name)?;
    let task = task["id"].as_i64().ok_or_else(|| format!("health's task has no id: {task}"))?;
    event(&bobs, "task", 30, |told| told["id"] == task && told["state"] == "done")?;
    let row = journal_row(test, |row| row["task"] == task && row["who"] == "bob")?;
    // Carol's stream is told of every row that she may read, in their
    // order, and of a task before the rows that came with it: once it has a
    // later row, one of bob's task or its row would be there too.
    test.unlocked()?;
    let restart = json!({"name": "diskhealth"});
    test.call(Who::Alice, "service.restart", &restart)?.must("service.restart", 200)?;
    let later = journal_row(test, |other| {
        other["action"] == "service.restart" && other["id"].as_i64() > Some(row)
    })?;
    carols.change(later, 30)?;
    let told = carols.text();
    if events_named(&told, "task").iter().any(|told| told["id"] == task)
        || events_named(&told, "change").iter().any(|told| told["id"] == row)
    {
        return Err(format!("carol's page is told of bob's task {task} or its row {row}: {told:?}"));
    }
    Ok(())
}

/// The number of the newest row that `is` finds in the journal, as alice
/// reads it.
fn journal_row(test: &mut Test, is: impl Fn(&Value) -> bool) -> Result<i64, String> {
    let journal = test.get(Who::Alice, "/api/1/changes?limit=200")?.must("the journal", 200)?;
    let journal = journal.json()?;
    let rows = journal["changes"].as_array();
    rows.and_then(|rows| rows.iter().find(|row| is(row))?["id"].as_i64())
        .ok_or_else(|| format!("alice's journal has no such row: {journal}"))
}

/// Checkpoints of `owner`: kept by Podman and restored, then to a file in
/// the checkpoints folder and restored under a new name, which a second
/// restore finds taken.
fn checkpoints(test: &mut Test, owner: Owner) -> Result<(), String> {
    let name = json!({"name": "web"});
    test.expect(owner, "run", &json!({"spec": spec(&test.alpine, "web").to_string()}), true)?;
    test.expect(owner, "checkpoint", &name, true)?;
    let held = test.read(owner, "inspect", &name)?;
    if held["state"] == "running" || held["checkpointed"] != json!(true) {
        return Err(format!("web is not checkpointed: {held}"));
    }
    test.twice(owner, "restore", &name)?;
    test.expect(owner, "checkpoint", &json!({"name": "web", "to_file": true}), true)?;
    let files = test.read(owner, "checkpoints", &json!({}))?;
    let file = files[0]["file"].as_str().filter(|file| file.starts_with("web-"));
    let file = file.ok_or_else(|| format!("checkpoints lists no file of web: {files}"))?;
    let restore = json!({"file": file, "name": "web-copy"});
    test.expect(owner, "restore-file", &restore, true)?;
    let copy = test.read(owner, "inspect", &json!({"name": "web-copy"}))?;
    if copy["state"] != "running" {
        return Err(format!("web-copy does not run after its restore: {copy}"));
    }
    test.fails(owner, "restore-file", &restore, "CTR-106")?;
    for name in ["web-copy", "web"] {
        let remove = json!({"name": name, "force": true, "volumes": true});
        test.expect(owner, "remove", &remove, true)?;
    }
    Ok(())
}

/// Adds the container service `web`: its plan first, which writes nothing,
/// says its permissions and leaves no row, then for real, with the image in
/// the service's own store; starts it, and reads it as the services page and
/// the command do. Gives the ID of its image.
fn service_is_added(vm: &mut Vm, test: &mut Test) -> Result<String, String> {
    let ports = json!([{"host": PORT, "container": 80, "protocol": "tcp"}]);
    let spec = json!({"image": test.nginx, "ports": ports}).to_string();
    let add = json!({"name": SERVICE, "spec": spec});
    test.unlocked()?;
    let short = json!({"name": SERVICE, "spec": json!({"image": "nginx"}).to_string()});
    for id in ["service.plan-container", "service.add-container"] {
        let reply = test.call(Who::Alice, id, &short)?;
        let reply = reply.refused(&format!("{id} of a short name"), 400, "ADM-125")?;
        if reply.json()?["error"]["field"] != json!("spec") {
            return Err(format!("{id} of a short name does not name spec: {}", reply.body));
        }
    }
    let plan = test.call(Who::Alice, "service.plan-container", &add)?;
    let plan = plan.must("service.plan-container", 200)?.json()?;
    let permissions = json!([format!("listens on port {PORT}"), "connects out"]);
    let marked =
        plan["file"].as_str().is_some_and(|file| file.starts_with("# made by service add\n"));
    if plan["changed"] != json!(false) || plan["permissions"] != permissions || !marked {
        return Err(format!("the plan is not the unwritten file with {permissions}: {plan}"));
    }
    let added_rows = |test: &mut Test| -> Result<usize, String> {
        let journal = test.get(Who::Alice, "/api/1/changes?limit=200")?;
        let journal = journal.must("the journal", 200)?.json()?;
        let rows = journal["changes"].as_array().ok_or("the journal has no changes")?;
        let ours = ["service.plan-container", "service.add-container"];
        Ok(rows.iter().filter(|row| ours.iter().any(|id| row["action"] == *id)).count())
    };
    if added_rows(test)? != 0 {
        return Err("the plan, or a refused spec, has a row in the journal".into());
    }
    let file = format!("/system/settings/spark/services/{SERVICE}.toml");
    test.root(vm)?;
    if test.pane.status(vm, &format!("elevate test ! -e {file}"))? != 0 {
        return Err("the plan wrote the service's file".into());
    }
    let state = format!("/system/state/services/{SERVICE}");
    let live = format!("/system/live/containers/services/{SERVICE}");
    typed(
        vm,
        &format!(
            "elevate podman --root {state}/storage --runroot {live}/storage --tmpdir {live}/libpod \
             load -i {ARCHIVES}/nginx.tar"
        ),
        900,
    )?;

    test.unlocked()?;
    let added = &test.changed_by(Who::Alice, "service.add-container", &add)?["answer"];
    if added["changed"] != json!(true)
        || added["name"] != json!(SERVICE)
        || added["file"] != json!(file)
    {
        return Err(format!("service.add-container is answered {added}, not the file {file}"));
    }
    // What the search for rows after the plan looks for is what a row holds.
    if added_rows(test)? != 1 {
        return Err("the service that was made has not one row in the journal".into());
    }
    test.unlocked()?;
    let start = format!("/api/1/services/{SERVICE}/start");
    let started = test.post(Who::Alice, &start, &json!({}))?.must("the service's start", 200)?;
    started.json()?;
    test.root(vm)?;
    // Spark's start returns before nginx listens.
    typed(
        vm,
        &format!(
            "sh -c 'i=0; until curl -s -m 5 http://127.0.0.1:{PORT}/ | grep -q \"Welcome to \
             nginx\"; do i=$((i+1)); [ $i -lt 90 ] || exit 1; sleep 2; done'"
        ),
        900,
    )?;

    let services = test.get(Who::Alice, "/api/1/services")?.must("the services", 200)?.json()?;
    let row =
        services["services"].as_array().and_then(|all| all.iter().find(|s| s["name"] == SERVICE));
    let container = json!({"image": test.nginx, "ports": [format!("{PORT}:80")]});
    if row.map(|row| &row["container"]) != Some(&container) {
        return Err(format!(
            "service.list's {SERVICE} has not the container {container}: {services}"
        ));
    }
    test.unlocked()?;
    let shown = test.call(Who::Alice, "service.container", &json!({"name": SERVICE}))?;
    let shown = shown.must("service.container", 200)?.json()?;
    if shown["name"] != json!(format!("service-{SERVICE}")) || shown["state"] != "running" {
        return Err(format!("service.container is not the running service-{SERVICE}: {shown}"));
    }

    // Both failed once on a real machine, for Podman was run on the
    // service's store with options it does not take there.
    test.root(vm)?;
    let stats =
        test.pane.output(vm, &format!("elevate containers --service {SERVICE} stats --json"))?;
    let stats: Value = serde_json::from_str(stats.trim())
        .map_err(|err| format!("containers --service stats printed {stats:?}: {err}"))?;
    let used = stats[0]["memory_bytes"].as_u64().is_some_and(|bytes| bytes > 0);
    if !used {
        return Err(format!("containers --service stats says no memory in use: {stats}"));
    }
    let processes = test.pane.output(
        vm,
        &format!("elevate containers --service {SERVICE} processes service-{SERVICE} --json"),
    )?;
    let processes: Value = serde_json::from_str(processes.trim())
        .map_err(|err| format!("containers --service processes printed {processes:?}: {err}"))?;
    if !processes.as_array().is_some_and(|all| all.iter().any(|p| commands_hold(p, "nginx"))) {
        return Err(format!("containers --service processes lists no nginx: {processes}"));
    }
    let id = shown["image_id"].as_str().ok_or("service.container has no image_id")?;
    let id = id.trim_start_matches("sha256:").to_string();
    test.unlocked()?;
    let check = json!({"name": SERVICE, "id": id});
    test.changed_by(Who::Alice, "service.container-check", &check)?;
    Ok(id)
}

/// Removes the service, with its file.
fn service_is_removed(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    test.unlocked()?;
    let removed = test.changed_by(Who::Alice, "service.remove", &json!({"name": SERVICE}))?;
    if removed["changed"] != json!(true) {
        return Err(format!("service.remove says it changed nothing: {removed}"));
    }
    test.root(vm)?;
    let file = format!("/system/settings/spark/services/{SERVICE}.toml");
    if test.pane.status(vm, &format!("elevate test ! -e {file}"))? != 0 {
        return Err(format!("{file} is there after service.remove"));
    }
    Ok(())
}

/// What two answers a moment apart have in common.
fn projection(verb: &str, answer: &Value) -> Value {
    let mut answer = answer.clone();
    let without = |row: &mut Value, keys: &[&str]| {
        if let Value::Object(fields) = row {
            fields.retain(|key, _| !keys.contains(&key.as_str()));
        }
    };
    match verb {
        // A health check runs every 30 s.
        "list" => answer.as_array_mut().into_iter().flatten().for_each(|row| {
            without(row, &["health"]);
        }),
        "inspect" | "container" => without(&mut answer, &["health", "health_log"]),
        // The figures move; which containers have them does not.
        "stats" => {
            let mut ids: Vec<String> =
                answer.as_array().into_iter().flatten().map(|r| r["id"].to_string()).collect();
            ids.sort();
            return json!(ids);
        }
        // The loop's sleep is another process each second.
        "processes" => {
            let commands: BTreeSet<String> = answer
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| !commands_hold(row, "sleep 1") || commands_hold(row, "trap"))
                .map(|row| row["command"].to_string())
                .collect();
            return json!(commands);
        }
        // Sizes move as containers write.
        "usage" => {
            let of = |key: &str, field: &str| -> Vec<Value> {
                answer[key].as_array().into_iter().flatten().map(|r| r[field].clone()).collect()
            };
            return json!([of("totals", "type"), of("images", "id"), of("volumes", "name")]);
        }
        _ => {}
    }
    answer
}

/// Each read of the registry whose route this test calls answers the JSON
/// its shown command prints: bob's typed in his shell on tty2, the
/// machine's and the services' in alice's pane.
fn reads_as_commands(vm: &mut Vm, test: &mut Test, service_image: &str) -> Result<(), String> {
    let reads: Vec<String> = test
        .actions
        .iter()
        .filter(|(_, action)| !action.changes && action.route == ROUTE)
        .map(|(id, _)| id.clone())
        .collect();
    let mut wrong = Vec::new();
    for id in reads {
        if let Err(why) = read_as_command(vm, test, &id, service_image) {
            wrong.push(format!("{id}: {why}"));
        }
    }
    if wrong.is_empty() { Ok(()) } else { Err(format!("reads as commands: {}", wrong.join("; "))) }
}

/// The arguments that read something of what the test made.
fn read_args(test: &mut Test, id: &str, service_image: &str) -> Result<(Owner, Value), String> {
    let (prefix, verb) = id.split_once('.').ok_or_else(|| format!("no dot in {id}"))?;
    let owner = if prefix == Owner::Mine.prefix() { Owner::Mine } else { Owner::Machine };
    let args = match (prefix, verb) {
        ("service", "container") => json!({"name": SERVICE}),
        ("service", "container-flaws") => json!({"name": SERVICE, "id": service_image}),
        // A name that no service has, since a plan for a taken one is CTR-106.
        ("service", "plan-container") => {
            json!({"name": "web-next", "spec": json!({"image": test.nginx}).to_string()})
        }
        (_, "inspect" | "env" | "processes") => json!({"name": owner.standing()}),
        (_, "logs") => json!({"name": owner.standing(), "lines": 20}),
        (_, "image-flaws") => {
            let alpine = test.alpine.clone();
            json!({"id": test.image_id(owner, &alpine)?})
        }
        (_, "search") => json!({"term": "localhost/alpine"}),
        _ if READS.contains(&verb) => json!({}),
        _ => return Err(format!("the test does not know what arguments {id} takes")),
    };
    Ok((owner, args))
}

fn read_as_command(
    vm: &mut Vm,
    test: &mut Test,
    id: &str,
    service_image: &str,
) -> Result<(), String> {
    let (owner, args) = read_args(test, id, service_image)?;
    let verb = id.rsplit('.').next().unwrap_or_default();
    let who = owner.who();
    if owner == Owner::Machine {
        test.unlocked()?;
    }
    let shown = test.post(who, "/api/1/show", &json!({"action": id, "args": args}))?;
    let command = shown.must("its showing", 200)?.json()?["command"]
        .as_str()
        .ok_or("the showing has no command")?
        .to_string();
    let elevated = command.starts_with("elevate ");
    if elevated != (owner == Owner::Machine) {
        return Err(format!("its command is `{command}`, elevated for the wrong owner"));
    }
    let reply = test.call(who, id, &args)?;
    if owner == Owner::Machine {
        test.root(vm)?;
    } else {
        test.switch(vm, 2)?;
    }
    // A search needs a registry, and there may be none to reach: the
    // route and the command then both fail.
    if verb == "search" && reply.status == 422 {
        if test.pane.status(vm, &command)? == 0 {
            return Err(format!("the route says {}, and `{command}` ended well", reply.body));
        }
        test.done.insert(id.to_string());
        return Ok(());
    }
    let answer = reply.must("the route", 200)?.json()?;
    let printed = test.pane.output(vm, &command)?;
    let printed: Value = serde_json::from_str(printed.trim())
        .map_err(|err| format!("`{command}` printed {printed:?}, which is not JSON: {err}"))?;
    if answer.as_array().is_some_and(Vec::is_empty) && verb != "search" {
        return Err("the route gives an empty list, which compares nothing".into());
    }
    let (route, typed) = (projection(verb, &answer), projection(verb, &printed));
    if route != typed {
        return Err(format!("`{command}` prints {typed}, and the route answers {route}"));
    }
    test.done.insert(id.to_string());
    Ok(())
}

/// Waits up to `seconds` for the stream to tell an event `name` that
/// `wanted` holds of. A refusal is in the text, and fails at once.
fn event(
    stream: &Events,
    name: &str,
    seconds: u64,
    wanted: impl Fn(&Value) -> bool,
) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let text = stream.text();
        if let Some(found) = events_named(&text, name).into_iter().find(|data| wanted(data)) {
            return Ok(found);
        }
        let refused = text.starts_with("HTTP/") && !text.starts_with("HTTP/1.1 200");
        if refused || Instant::now() >= deadline {
            return Err(format!("the follow told no {name} in {seconds} s: {text:?}"));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Whether a `stats` event has a container that uses memory.
fn uses_memory(data: &Value) -> bool {
    data["rows"].as_array().is_some_and(|rows| {
        rows.iter().any(|row| row["memory_bytes"].as_u64().is_some_and(|bytes| bytes > 0))
    })
}

/// bob's follow of his standing container, beside a follow of the log in
/// the same session, ends when the container stops; one of the machine's
/// ends when alice's session locks. A lab build ends a follow after a
/// minute, so each is read and ended within that.
fn follows(test: &mut Test) -> Result<(), String> {
    let name = Owner::Mine.standing();
    let log = test.console.stream(&test.bob, "/api/1/logs/follow")?;
    event(&log, "command", 30, |_| true)?;
    let path =
        format!("/api/1/containers/follow?owner=mine&name={name}&stats=true&logs=true&lines=20");
    let follow = test.console.stream(&test.bob, &path)?;
    let command = event(&follow, "command", 30, |_| true)?;
    let shown = command["shown"].as_str().unwrap_or_default();
    if !shown.starts_with("containers follow ") {
        return Err(format!("bob's follow runs {command}"));
    }
    event(&follow, "stats", 30, uses_memory)?;
    let started = json!(format!("started-{name}"));
    event(&follow, "line", 30, |line| line["text"] == started)?;
    test.expect(Owner::Mine, "stop", &json!({"name": name}), true)?;
    let ended = event(&follow, "ended", 30, |_| true)?;
    if ended["why"] != json!("container-stopped") {
        return Err(format!("the follow of a container that stopped ended as {ended}"));
    }
    if !events_named(&log.text(), "ended").is_empty() {
        return Err(format!("the follow of the log ended beside it: {:?}", log.text()));
    }
    drop((follow, log));
    test.expect(Owner::Mine, "start", &json!({"name": name}), true)?;

    let path = format!(
        "/api/1/containers/follow?owner=machine&name={}&stats=true",
        Owner::Machine.standing()
    );
    test.get(Who::Bob, &path)?.refused("a follow of the machine's by bob", 403, "ADM-122")?;
    test.lock()?;
    test.get(Who::Alice, &path)?.refused("a follow of the machine's, locked", 403, "ADM-106")?;
    test.unlocked()?;
    let follow = test.console.stream(&test.alice, &path)?;
    let command = event(&follow, "command", 30, |_| true)?;
    if !command["shown"].as_str().is_some_and(|line| line.starts_with("elevate containers follow "))
    {
        return Err(format!("alice's follow of the machine's runs {command}"));
    }
    event(&follow, "stats", 30, uses_memory)?;
    test.lock()?;
    let ended = event(&follow, "ended", 20, |_| true)?;
    if ended["why"] != json!("locked") {
        return Err(format!("the machine's follow ended at the lock as {ended}"));
    }
    Ok(())
}

/// Opens a Terminal pane of `who`'s in the container `name`, checks that
/// the answer names it, and attaches a socket, which has drawn the prompt
/// that ends with `prompt`.
fn pane_in(
    vm: &Vm,
    test: &mut Test,
    owner: Owner,
    name: &str,
    prompt: &str,
) -> Result<(Socket, u64), String> {
    let container = json!({"owner": owner.word(), "name": name});
    let body = json!({"cols": SIZE.0, "rows": SIZE.1, "container": container});
    let who = owner.who();
    let made = test.post(who, "/api/1/terminals", &body)?.must("a pane in a container", 200)?;
    let made = made.json()?;
    let pane = &made["terminal"]["panes"][0];
    if pane["container"] != container {
        return Err(format!("the pane does not say it is in {container}: {made}"));
    }
    let pane = pane["id"].as_u64().ok_or_else(|| format!("no pane in {made}"))?;
    let headers = test.browser(who).socket_headers();
    let (mut socket, answer) = Socket::open(vm, &test.console, &headers)?;
    if answer["status"] != json!(101) || answer["accept_ok"] != json!(true) {
        return Err(format!("the answer to the socket is {answer}"));
    }
    socket.attach(pane, SIZE, None)?;
    socket.wait_output(pane, prompt, 90)?;
    socket.wait_quiet(SETTLE)?;
    Ok((socket, pane))
}

/// The host name of a container: the start of its ID.
fn host_of(test: &mut Test, owner: Owner, name: &str) -> Result<String, String> {
    let inspect = test.read(owner, "inspect", &json!({"name": name}))?;
    let id = inspect["id"].as_str().and_then(|id| id.get(..12));
    Ok(id.ok_or_else(|| format!("no ID in {inspect}"))?.to_string())
}

/// A pane in bob's container that runs as user 33 answers a command as that
/// user, and ends when its shell does; one in the machine's is closed by the
/// console and one ends at the lock, and neither leaves its shell in the
/// container; a wrong name opens no shell.
fn terminals(vm: &Vm, test: &mut Test) -> Result<(), String> {
    let host = host_of(test, Owner::Mine, "user33")?;
    let (mut socket, pane) = pane_in(vm, test, Owner::Mine, "user33", "$")?;
    // What is typed holds the variables, so only the shell's answer matches.
    socket.type_in(pane, "echo; echo \"me $(id -u) at $HOSTNAME\"\r")?;
    socket.wait_output(pane, &format!("\r\nme 33 at {host}\r\n"), 60)?;
    socket.type_in(pane, "exit\r")?;
    let ended = socket.wait_said("ended", 30)?;
    if ended["ended"] != json!(pane) || ended["why"] != json!("exited") {
        return Err(format!("the pane of a shell that exited ended as {ended}"));
    }
    drop(socket);

    let before = test.get(Who::Bob, "/api/1/terminals")?.must("bob's terminals", 200)?.json()?;
    let body = json!({
        "cols": SIZE.0,
        "rows": SIZE.1,
        "container": {"owner": "mine", "name": "a b"},
    });
    let refused = test.post(Who::Bob, "/api/1/terminals", &body)?;
    let refused = refused.refused("a pane in `a b`", 400, "ADM-125")?;
    if refused.json()?["error"]["field"] != json!("container") {
        return Err(format!("the refusal does not name the field container: {}", refused.body));
    }
    let after = test.get(Who::Bob, "/api/1/terminals")?.must("bob's terminals", 200)?.json()?;
    if before["terminals"].as_array().map(Vec::len) != after["terminals"].as_array().map(Vec::len) {
        return Err(format!("a refused pane left a terminal: {before} became {after}"));
    }

    let name = Owner::Machine.standing();
    test.unlocked()?;
    let host = host_of(test, Owner::Machine, name)?;
    let (mut socket, pane) = pane_in(vm, test, Owner::Machine, name, "#")?;
    socket.type_in(pane, "echo; echo \"at $HOSTNAME\"\r")?;
    socket.wait_output(pane, &format!("\r\nat {host}\r\n"), 60)?;
    // Ctrl+C reaches the program the shell waits for, and not the shell.
    socket.type_in(pane, &format!("echo; echo going; {PANE_PROGRAM}\r"))?;
    socket.wait_output(pane, "\r\ngoing\r\n", 30)?;
    program_runs(test, name)?;
    socket.type_in(pane, "\u{3}")?;
    socket.type_in(pane, "echo; echo back-$((40+2))\r")?;
    socket.wait_output(pane, "\r\nback-42\r\n", 30)?;
    shell_runs(test, name)?;
    let end = format!("/api/1/terminals/panes/{pane}/end");
    test.post(Who::Alice, &end, &json!({}))?.must("the pane's close", 200)?;
    shell_is_gone(test, name, "the pane was closed")?;
    drop(socket);

    test.unlocked()?;
    let (mut socket, pane) = pane_in(vm, test, Owner::Machine, name, "#")?;
    shell_runs(test, name)?;
    socket.type_in(pane, &format!("{PANE_BACKGROUND} &\r"))?;
    socket.type_in(pane, &format!("echo; echo going; {PANE_PROGRAM}\r"))?;
    socket.wait_output(pane, "\r\ngoing\r\n", 30)?;
    test.lock()?;
    let ended = socket.wait_said("ended", 10)?;
    if ended["ended"] != json!(pane) || ended["why"] != json!("locked") {
        return Err(format!("the pane in the machine's ended at the lock as {ended}"));
    }
    shell_is_gone(test, name, "the console locked")
}

/// Whether the machine's container `name` runs one of `commands`, and its
/// processes as they were read.
fn runs_any(test: &mut Test, name: &str, commands: &[&str]) -> Result<(bool, Value), String> {
    let processes = test.read(Owner::Machine, "processes", &json!({"name": name}))?;
    let rows = processes.as_array().ok_or_else(|| format!("no processes: {processes}"))?;
    let runs = rows
        .iter()
        .filter_map(|row| row["command"].as_str())
        .any(|command| commands.contains(&command));
    Ok((runs, processes))
}

/// Whether it runs the shell of a pane, or a program typed there.
fn pane_shell(test: &mut Test, name: &str) -> Result<(bool, Value), String> {
    runs_any(test, name, &[PANE_SHELL, PANE_PROGRAM, PANE_BACKGROUND])
}

/// Waits until the container `name` runs [`PANE_PROGRAM`]. A Ctrl+C
/// that comes while the shell starts the program finds a process that is
/// still the shell's, and is lost.
fn program_runs(test: &mut Test, name: &str) -> Result<(), String> {
    let deadline = Instant::now() + PROGRAM_STARTS;
    loop {
        let (runs, processes) = runs_any(test, name, &[PANE_PROGRAM])?;
        if runs {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("{name} does not run {PANE_PROGRAM}: {processes}"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The shell of an open pane is in the list, without which its absence
/// later would say nothing.
fn shell_runs(test: &mut Test, name: &str) -> Result<(), String> {
    match pane_shell(test, name)? {
        (true, _) => Ok(()),
        (false, processes) => Err(format!("{name} lists no {PANE_SHELL} of a pane: {processes}")),
    }
}

/// Waits [`SHELL_ENDS`] for the container `name` to run no shell of a pane.
fn shell_is_gone(test: &mut Test, name: &str, after: &str) -> Result<(), String> {
    let deadline = Instant::now() + SHELL_ENDS;
    loop {
        let (runs, processes) = pane_shell(test, name)?;
        if !runs {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let seconds = SHELL_ENDS.as_secs();
            return Err(format!(
                "{name} still runs a shell {seconds} s after {after}: {processes}"
            ));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The line of `text` that is a token of the kind `start`.
fn token_in(text: &str, start: &str) -> Result<String, String> {
    let line = text.lines().map(str::trim).find(|line| line.starts_with(start));
    line.map(str::to_string).ok_or_else(|| format!("no {start} token in {text:?}"))
}

/// API tokens for `containers` alone read and change their owner's
/// containers and are refused the machine's, an administrator's too; an MCP
/// client for `containers` is offered the reads and no change that runs in
/// a person's session.
fn tokens_and_clients(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    test.switch(vm, 2)?;
    let add = format!("echo {BOB_PASSWORD} | admin token add boxes-bob --scope containers");
    let bobs = token_in(&test.pane.output(vm, &add)?, "dkv_")?;
    test.switch(vm, 1)?;
    let add = format!("echo '{ALICE_PASSWORD}' | admin token add boxes --scope containers");
    let alices = token_in(&test.pane.output(vm, &add)?, "dkv_")?;

    let name = json!({"name": Owner::Mine.standing()});
    let (_, path, _) = test.request("containers.list", &json!({}))?;
    let list = test.console.with_token(&bobs, "GET", &path, None)?;
    let list = list.must("bob's token reading", 200)?.json()?;
    if row_named(&list, Owner::Mine.standing()).is_none()
        || row_named(&list, Owner::Machine.standing()).is_some()
    {
        return Err(format!("bob's token does not list his containers alone: {list}"));
    }
    let (_, path, body) = test.request("containers.stop", &name)?;
    let reply = test.console.with_token(&bobs, "POST", &path, Some(&body))?;
    let id = reply.must("bob's token stopping", 202)?.json()?["task"].as_i64().ok_or("no task")?;
    let task = test.task(Who::Bob, id, 120)?;
    if task["state"] != json!("done") || task["changed"] != json!(true) {
        return Err(format!("the token's stop ended as {task}"));
    }
    let (_, path, body) = test.request("containers.start", &name)?;
    let reply = test.console.with_token(&bobs, "POST", &path, Some(&body))?;
    if reply.must("bob's token starting", 200)?.json()?["changed"] != json!(true) {
        return Err("the token's start says it changed nothing".into());
    }
    for (token, whose) in [(&bobs, "bob's"), (&alices, "alice's")] {
        let (_, path, _) = test.request("containers-machine.list", &json!({}))?;
        let reply = test.console.with_token(token, "GET", &path, None)?;
        reply.refused(&format!("{whose} token reading the machine's"), 403, "ADM-124")?;
        let machines = json!({"name": Owner::Machine.standing()});
        let (_, path, body) = test.request("containers-machine.start", &machines)?;
        let reply = test.console.with_token(token, "POST", &path, Some(&body))?;
        reply.refused(&format!("{whose} token changing the machine's"), 403, "ADM-124")?;
    }

    test.switch(vm, 1)?;
    let add = format!(
        "echo '{ALICE_PASSWORD}' | admin mcp add boxes-mcp --https --scope containers --days 1"
    );
    let client = token_in(&test.pane.output(vm, &add)?, "dkc_")?;
    let offered = tool(test, &client, "actions", &json!({"area": "containers"}))?;
    let ids: Vec<&str> = offered["structuredContent"]["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|action| action["id"].as_str())
        .collect();
    let changes: Vec<&&str> =
        ids.iter().filter(|id| test.actions.get(**id).is_none_or(|a| a.changes)).collect();
    if !ids.contains(&"containers.list") || !changes.is_empty() {
        return Err(format!("the MCP client is offered {ids:?}, with changes {changes:?}"));
    }
    let ask = json!({"action": "containers.stop", "arguments": name, "reason": "a test"});
    let asked = tool(test, &client, "ask", &ask)?;
    if asked["isError"] != json!(true)
        || asked["structuredContent"]["error"]["id"] != json!("ADM-144")
    {
        return Err(format!("an MCP client's ask of containers.stop is answered {asked}"));
    }
    Ok(())
}

/// The result of the MCP tool `name` called with `arguments`.
fn tool(test: &Test, token: &str, name: &str, arguments: &Value) -> Result<Value, String> {
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    });
    let reply = test.console.with_token(token, "POST", "/mcp", Some(&call))?;
    let answer = reply.must(&format!("the MCP tool {name}"), 200)?.json()?;
    if !answer["result"].is_object() {
        return Err(format!("the MCP tool {name} is answered {answer}"));
    }
    Ok(answer["result"].clone())
}

/// A wrong argument is ADM-125 with its field, and nothing runs.
fn wrong_arguments(test: &mut Test) -> Result<(), String> {
    let alpine = test.alpine.clone();
    let with_secret = run_args(&alpine, "other");
    let wrong = [
        ("run", json!({"spec": "{"}), "spec"),
        ("run", json!({"spec": json!({"image": "nginx"}).to_string()}), "spec"),
        ("run", json!({"spec": with_secret["spec"], "secrets": "{\"OTHER\": \"x\"}"}), "secrets"),
        ("rename", json!({"name": Owner::Mine.standing(), "new": "a b"}), "new"),
        ("logs", json!({"name": Owner::Mine.standing(), "lines": 5001}), "lines"),
        ("image-remove", json!({"id": "xyz"}), "id"),
        ("connect", json!({"name": Owner::Mine.standing(), "network": "-x"}), "network"),
        ("network-create", json!({"spec": "[]"}), "spec"),
    ];
    let tasks = |test: &mut Test| -> Result<usize, String> {
        let tasks = test.get(Who::Bob, "/api/1/tasks?limit=200")?.must("his tasks", 200)?.json()?;
        Ok(tasks["tasks"].as_array().map_or(0, Vec::len))
    };
    let before = (tasks(test)?, names_and_states(&test.read(Owner::Mine, "list", &json!({}))?));
    for (verb, args, field) in wrong {
        let id = format!("containers.{verb}");
        let reply = test.call(Who::Bob, &id, &args)?;
        let reply = reply.refused(&format!("{id} with {args}"), 400, "ADM-125")?;
        if reply.json()?["error"]["field"] != json!(field) {
            return Err(format!(
                "{id} with {args} does not name the field {field}: {}",
                reply.body
            ));
        }
    }
    let after = (tasks(test)?, names_and_states(&test.read(Owner::Mine, "list", &json!({}))?));
    if before != after {
        return Err(format!("wrong arguments ran something: {before:?} became {after:?}"));
    }
    Ok(())
}

/// The changes of `owner` that [`lifecycle`] and [`checkpoints`] have not
/// made, ending with the removal of the standing container.
fn other_changes(test: &mut Test, owner: Owner) -> Result<(), String> {
    let name = owner.standing();
    test.expect(owner, "restart", &json!({"name": name}), true)?;
    // The first run of the check may or may not move the health.
    test.change(owner, "health", &json!({"name": name}))?;
    test.expect(owner, "health", &json!({"name": name}), false)?;

    let spec = json!({"spec": json!({"name": "backend"}).to_string()});
    test.expect(owner, "network-create", &spec, true)?;
    let on = json!({"name": name, "network": "backend"});
    test.twice(owner, "connect", &on)?;
    test.twice(owner, "disconnect", &on)?;
    test.expect(owner, "network-remove", &json!({"network": "backend"}), true)?;

    let shop = json!({"project": "shop"});
    test.twice(owner, "project-start", &shop)?;
    test.expect(owner, "project-restart", &shop, true)?;
    test.twice(owner, "project-stop", &shop)?;

    // Nothing listens on the machine's own registry port, so the pull fails
    // with no network at all.
    test.fails(owner, "pull", &json!({"image": "localhost/dukovo-absent:1"}), "CTR-")?;
    // What there is to prune is Podman's to say the first time.
    test.change(owner, "image-prune", &json!({}))?;
    test.expect(owner, "image-prune", &json!({}), false)?;

    test.expect(owner, "volume-create", &json!({"volume": "scratch"}), true)?;
    test.expect(owner, "volume-remove", &json!({"volume": "scratch"}), true)?;
    // Named volumes that no container uses go too: this one, and `data`.
    test.expect(owner, "volume-create", &json!({"volume": "keepsake"}), true)?;
    test.expect(owner, "volume-prune", &json!({}), true)?;
    let volumes = test.read(owner, "volumes", &json!({}))?;
    if row_named(&volumes, "keepsake").is_some() || row_named(&volumes, "data").is_some() {
        return Err(format!("volume-prune left an unused named volume: {volumes}"));
    }
    test.expect(owner, "volume-prune", &json!({}), false)?;
    test.expect(owner, "secret-remove", &json!({"secret": "loose"}), true)?;

    let busybox = test.busybox.clone();
    let id = test.image_id(owner, &busybox)?;
    test.expect(owner, "image-remove", &json!({"id": id}), true)?;
    let remove = json!({"name": name, "force": true, "volumes": true});
    test.expect(owner, "remove", &remove, true)
}

/// The secret's value is in no log: not in what the machine printed on its
/// serial line, nor in the log or the audit log that alice reads. The
/// journal's rows and the tasks' logs went through [`no_secret`] as they
/// were read, and are read once more now that every change is made.
fn secret_nowhere(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    test.unlocked()?;
    test.get(Who::Alice, "/api/1/changes?limit=200")?.must("the journal", 200)?;
    let tasks = test.get(Who::Alice, "/api/1/tasks?limit=200")?.must("the tasks", 200)?.json()?;
    for task in tasks["tasks"].as_array().into_iter().flatten() {
        let path = format!("/api/1/tasks/{}", task["id"]);
        test.get(Who::Alice, &path)?.must(&path, 200)?;
    }
    if vm.log().contains(SECRET) {
        return Err("the serial log holds the secret's value".into());
    }
    // Each log with words it must have: without them, a log that could not
    // be read would hold no secret either.
    for (log, there) in [
        ("elevate log --all", "containers[.]run is task"),
        ("elevate log --audit", "/system/commands/containers"),
    ] {
        test.root(vm)?;
        let found = test.pane.output(vm, &format!("{log} | grep -c '{there}'"))?;
        if found.trim().parse::<u64>().map_or(true, |lines| lines == 0) {
            return Err(format!("`{log}` has no line with {there:?}: it printed {found:?}"));
        }
        let found = test.pane.output(vm, &format!("{log} | grep -c '{SECRET_PATTERN}'"))?;
        if found.trim() != "0" {
            return Err(format!("`{log}` has {} lines with the secret's value", found.trim()));
        }
    }
    Ok(())
}

/// Every action of the registry whose route this test calls has run.
fn every_action_ran(test: &Test) -> Result<(), String> {
    let missed: Vec<&str> = test
        .actions
        .iter()
        .filter(|(id, action)| action.route == ROUTE && !test.done.contains(*id))
        .map(|(id, _)| id.as_str())
        .collect();
    if missed.is_empty() {
        return Ok(());
    }
    Err(format!("the test names these as its own and did not call them: {}", missed.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_filled_and_the_rest_goes_in_the_body_or_the_query() {
        let template = "/api/1/containers/mine/container/{name}/logs";
        let (path, rest) = fill(template, &json!({"name": "web", "lines": 20})).unwrap();
        assert_eq!(path, "/api/1/containers/mine/container/web/logs");
        assert_eq!(query(&rest), "?lines=20");
        assert_eq!(query(&json!({"term": "localhost/alpine"})), "?term=localhost/alpine");
        assert_eq!(query(&json!({})), "");
        assert!(fill(template, &json!({})).is_err());
    }

    #[test]
    fn every_task_is_a_change_and_every_verb_has_arguments_to_be_refused_with() {
        assert!(TASKS.iter().all(|verb| CHANGES.contains(verb)));
        for verb in READS.iter().chain(&CHANGES) {
            let none_needed = [
                "list",
                "stats",
                "images",
                "networks",
                "volumes",
                "secrets",
                "checkpoints",
                "trust",
                "usage",
                "image-prune",
                "volume-prune",
            ];
            let args = any_args(verb, "image", "id");
            assert_eq!(args == json!({}), none_needed.contains(verb), "{verb}");
        }
    }

    #[test]
    fn what_moves_between_two_answers_is_left_out() {
        let list = |health: &str| json!([{"name": "web", "health": health}]);
        assert_eq!(projection("list", &list("starting")), projection("list", &list("healthy")));
        let sleeps = |pid: u64| json!([{"pid": 1, "command": "sh -c trap; sleep 1"}, {"pid": pid, "command": "sleep 1"}]);
        assert_eq!(projection("processes", &sleeps(5)), projection("processes", &sleeps(9)));
        let rows = |bytes: u64| json!([{"id": "a", "memory_bytes": bytes}]);
        assert_eq!(projection("stats", &rows(1)), projection("stats", &rows(2)));
    }

    #[test]
    fn a_secret_s_value_is_not_matched_by_the_pattern_s_own_text() {
        assert!(!SECRET_PATTERN.contains(SECRET));
        assert_eq!(SECRET_PATTERN.replace("[1]", "1"), SECRET);
    }
}
