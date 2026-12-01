// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Server page of the web console, Dukovo Admin, on a machine with a
//! BMC (ADR 0666): QEMU's ipmi-bmc-sim on a KCS interface, with the sensor
//! data repository and the FRU of the `ipmi` test, and a network card that
//! the firmware names as the board's own (SMBIOS type 41). alice, the
//! owner, is an administrator; bob may use the console and is no
//! administrator.
//!
//! The page. Once metricsd has written its snapshot of the BMC, `GET
//! /api/1/hardware/server` is the same document for bob and for alice, and
//! what `hardware server --json` prints in alice's pane, but for how long
//! the machine has been on: the BMC, QEMU's machine, the board's network
//! card by the name the firmware gives it, the BMC's event log with its
//! size, and no rack location and no rate. `GET /api/1/hardware/firmware`
//! is the same for both, what `hardware firmware --json` prints, and has
//! the BIOS's row and the BMC's.
//!
//! An administrator's reads of the BMC. hardware.bmc, hardware.bmc-users,
//! hardware.bmc-fru, hardware.bmc-power and hardware.bmc-boot are ADM-122
//! for bob and ADM-106 for alice while locked. Unlocked, each answers what
//! the command the console shows for it prints in her pane, but for the
//! clocks and the watchdog's count, which move; or, for what QEMU's BMC
//! does not implement, ADM-123, and the command ends with status 1. The
//! BMC's FRU names the test's board maker.
//!
//! The changes. Each is ADM-122 for bob and ADM-106 for alice while
//! locked. The rack location and the electricity rate, which this machine
//! keeps, are set through their routes, shown by the page and by the
//! command, written to /system/settings/server.toml, and taken away again.
//! The BMC's own: its clock is set to this machine's, which `bmc clock`
//! then shows within two seconds of it; its event log is cleared, after a
//! copy that only root may read is written to
//! /system/state/hardware/bmc-events-cleared.json, and `bmc events` then
//! lists nothing. The next start, the identify light, the BMC's address
//! (unchecked), an account, the power limit and the asset tag do what they
//! say, as the read after each shows, or, for what QEMU's BMC does not
//! implement, are ADM-123 and their commands end with status 1. Last, a
//! reset of the BMC, after which it answers again. The power button ends
//! it.
//!
//! What the pane's commands print reaches the host through nc, to a port
//! on the host's loopback that QEMU's user network gives the guest at
//! 10.0.2.2.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::console_client::{ALICE_PASSWORD, Browser, Console, Pane, Reply, elevated};
use super::super::*;

/// The password of bob, whom alice makes: he may use the console, and is
/// no administrator.
const BOB_PASSWORD: &str = "looking-glass";

/// The name the firmware gives the board's network card.
const ONBOARD: &str = "Embedded NIC 1";

/// The longest metricsd takes to write its first snapshot of the BMC: one
/// step of a minute, and the start.
const SNAPSHOT_SECONDS: u64 = 150;

/// The longest a change of the BMC's that runs as a task takes: the
/// address's check, of two minutes, and the start.
const TASK_SECONDS: u64 = 150;

/// The test.
pub const CASE: Case = Case {
    name: "admin-server",
    about: "The web console's Server page on QEMU's ipmi-bmc-sim: GET /api/1/hardware/server is what hardware server --json prints in alice's pane, for bob and for alice, with the BMC, the board's network card that SMBIOS type 41 names, the event log and no rack or rate; hardware.firmware is what hardware firmware --json prints, with the BIOS and the BMC; the BMC's reads (bmc, users, fru, power, boot) are ADM-122 for bob and ADM-106 for alice locked, and unlocked what their shown commands print, or ADM-123 for what the BMC does not implement with the command ending 1; the rack location and the rate are set, shown and kept in server.toml, and taken away; the BMC's clock is set, its event log cleared with a copy only root reads, and the next start, the identify light, its address, an account, the power limit and the asset tag do what they say or are ADM-123 with their commands ending 1; a reset of the BMC, after which it answers",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, admind and metricsd
    // among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-netdev",
        "user,id=n0",
        "-device",
        "virtio-net-pci,netdev=n0,id=nic0",
        "-smbios",
        "type=41,designation=Embedded NIC 1,kind=ethernet,instance=1,pcidev=nic0",
        "-device",
        IPMI_BMC,
        "-device",
        "isa-ipmi-kcs,bmc=bmc0",
    ],
    script: admin_server,
    disks: &[],
    second: None,
};

/// Who asks the console.
#[derive(Clone, Copy)]
enum Who {
    Alice,
    Bob,
}

/// What the test keeps from one step to the next.
struct Test {
    console: Console,
    pane: Pane,
    alice: Browser,
    bob: Browser,
}

impl Test {
    fn get(&mut self, who: Who, path: &str) -> Result<Reply, String> {
        let console = &self.console;
        let browser = match who {
            Who::Alice => &mut self.alice,
            Who::Bob => &mut self.bob,
        };
        console.get(browser, path)
    }

    fn post(&mut self, who: Who, path: &str, body: &Value) -> Result<Reply, String> {
        let console = &self.console;
        let browser = match who {
            Who::Alice => &mut self.alice,
            Who::Bob => &mut self.bob,
        };
        console.post(browser, path, body)
    }

    /// What `path` says to `who`, which must be 200.
    fn read(&mut self, who: Who, path: &str) -> Result<Value, String> {
        self.get(who, path)?.must(path, 200)?.json()
    }

    /// Unlocks alice's session with her password, if it is locked or has
    /// less than two minutes left.
    fn unlocked(&mut self) -> Result<(), String> {
        let session =
            self.console.get(&mut self.alice, "/api/1/session")?.must("her session", 200)?;
        if session.json()?["unlock_seconds"].as_u64().is_some_and(|left| left > 120) {
            return Ok(());
        }
        let unlock = json!({"kind": "password", "password": ALICE_PASSWORD});
        self.console.post(&mut self.alice, "/api/1/unlock", &unlock)?.must("her unlocking", 200)?;
        Ok(())
    }

    /// Locks alice's session, as the page's Lock does.
    fn locked(&mut self) -> Result<(), String> {
        self.post(Who::Alice, "/api/1/lock", &json!({}))?.must("alice's lock", 200).map(drop)
    }

    /// The command the console shows for the action `id` with `args`.
    fn shown(&mut self, id: &str, args: &Value) -> Result<String, String> {
        let body = json!({"action": id, "args": args});
        let shown =
            self.post(Who::Alice, "/api/1/show", &body)?.must(&format!("showing {id}"), 200)?;
        let command = shown.json()?["command"].as_str().unwrap_or_default().to_string();
        if command.is_empty() {
            return Err(format!("the console shows no command for {id}"));
        }
        Ok(command)
    }

    /// What `command`, which prints JSON, prints in the pane.
    fn typed(&self, vm: &mut Vm, command: &str) -> Result<Value, String> {
        let text = self.pane.output(vm, command)?;
        serde_json::from_str(text.trim()).map_err(|err| format!("{command} printed {text:?}: {err}"))
    }

    /// The task `reply`, which must be 202, started, once it has ended.
    fn task_of(&mut self, what: &str, reply: Reply) -> Result<Value, String> {
        let started = reply.must(what, 202)?.json()?;
        let id = started["task"].as_i64().ok_or_else(|| format!("{what} was answered {started}, with no task"))?;
        let deadline = Instant::now() + Duration::from_secs(TASK_SECONDS);
        loop {
            let task = self.read(Who::Alice, &format!("/api/1/tasks/{id}"))?;
            if !matches!(task["state"].as_str(), Some("waiting" | "running")) {
                return Ok(task);
            }
            if Instant::now() >= deadline {
                return Err(format!("the task of {what} has not ended after {TASK_SECONDS} s: {task}"));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// A change that runs as a task, as alice, which must be done.
    fn done_as_task(&mut self, what: &str, path: &str, body: &Value) -> Result<(), String> {
        let reply = self.post(Who::Alice, path, body)?;
        let task = self.task_of(what, reply)?;
        if task["state"] != "done" {
            return Err(format!("the task of {what} ended as {task}, not done"));
        }
        Ok(())
    }

    /// `path` is refused to bob, ADM-122, and to alice while locked,
    /// ADM-106: a read when `body` is None, else a change with it. Alice is
    /// unlocked again after.
    fn refused_to_both(&mut self, what: &str, path: &str, body: Option<&Value>) -> Result<(), String> {
        self.locked()?;
        for (who, name, status, id) in
            [(Who::Bob, "bob", 403, "ADM-122"), (Who::Alice, "alice, locked", 403, "ADM-106")]
        {
            let reply = match body {
                Some(body) => self.post(who, path, body)?,
                None => self.get(who, path)?,
            };
            reply.refused(&format!("{what} asked by {name}"), status, id)?;
        }
        self.unlocked()
    }
}

/// Makes bob, in group console and no administrator, once the owner alice
/// is signed in at the console, and starts the console's sessions for
/// alice and bob; alice's pane is elevated.
fn people(vm: &mut Vm) -> Result<Test, String> {
    vm.expect_anywhere("netd: net0 has 10.0.2.15/24")?;
    vm.expect_anywhere("admind: answers at ")?;
    let mut test = Test {
        console: Console::open(vm)?,
        pane: Pane::open()?,
        alice: Browser::default(),
        bob: Browser::default(),
    };
    elevated(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'echo {BOB_PASSWORD} | user add bob; user set --yes --console \
             bob'"
        ),
    )?;
    vm.expect_screen(&["Made bob"])?;
    for (who, name, password) in [(Who::Alice, "alice", ALICE_PASSWORD), (Who::Bob, "bob", BOB_PASSWORD)] {
        let console = &test.console;
        let browser = match who {
            Who::Alice => &mut test.alice,
            Who::Bob => &mut test.bob,
        };
        console.sign_in(browser, name, password)?;
        console.read_session(browser)?;
    }
    Ok(test)
}

/// The test.
fn admin_server(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    let mut test = people(vm)?;

    the_page(vm, &mut test)?;
    the_bmc_read(vm, &mut test)?;
    this_machine_keeps(vm, &mut test)?;
    the_bmc_changed(vm, &mut test)?;
    the_bmc_reset(vm, &mut test)?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The page's document without what moves from one read to the next: how
/// long the machine has been on.
fn settled(server: &Value) -> Value {
    let mut server = server.clone();
    server["machine"]["up_seconds"] = Value::Null;
    server
}

/// Reads `path` for bob and alice, and the command that prints it in the
/// pane, until the three agree once `settle` has taken out what moves; a
/// snapshot written between the reads gives one more try. Gives bob's.
fn read_as_printed(
    vm: &mut Vm,
    test: &mut Test,
    path: &str,
    command: &str,
    settle: fn(&Value) -> Value,
) -> Result<Value, String> {
    let mut problem = String::new();
    for _ in 0..2 {
        let bob = test.read(Who::Bob, path)?;
        let alice = test.read(Who::Alice, path)?;
        let typed = test.typed(vm, command)?;
        if settle(&bob) != settle(&alice) {
            problem = format!("{path} is {bob} for bob, and {alice} for alice");
        } else if settle(&typed) != settle(&bob) {
            problem = format!("`{command}` printed {typed}, and {path} said {bob}");
        } else {
            return Ok(bob);
        }
    }
    Err(problem)
}

/// Step 1: what everyone sees, once metricsd has read the BMC.
fn the_page(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(SNAPSHOT_SECONDS);
    while test.read(Who::Bob, "/api/1/hardware/server")?["bmc"].is_null() {
        if Instant::now() >= deadline {
            return Err(format!("hardware server has no BMC after {SNAPSHOT_SECONDS} s"));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let server =
        read_as_printed(vm, test, "/api/1/hardware/server", "hardware server --json", settled)?;
    if server["format"] != json!(1) {
        return Err(format!("hardware server has the format {}, not 1", server["format"]));
    }
    if server["bmc"]["ipmi_version"] != json!("2.0") {
        return Err(format!("the BMC speaks IPMI 2.0, and the page says {}", server["bmc"]));
    }
    if server["machine"]["maker"] != json!("QEMU") {
        return Err(format!("the machine is QEMU's, and the page says {}", server["machine"]));
    }
    for member in ["rack", "rate"] {
        if !server["machine"][member].is_null() {
            return Err(format!("nothing set the {member}, and the page has {}", server["machine"]));
        }
    }
    let onboard = server["onboard"].as_array().cloned().unwrap_or_default();
    if !onboard.iter().any(|card| card["name"] == json!(ONBOARD)) {
        return Err(format!("the firmware names {ONBOARD}, and the page's onboard is {onboard:?}"));
    }
    if server["log"]["capacity"].as_u64().is_none_or(|capacity| capacity == 0) {
        return Err(format!("the BMC's log has a size, and the page says {}", server["log"]));
    }

    let firmware = read_as_printed(
        vm,
        test,
        "/api/1/hardware/firmware",
        "hardware firmware --json",
        Value::clone,
    )?;
    let rows = firmware["firmware"].as_array().cloned().unwrap_or_default();
    // The BIOS from the firmware's tables, and the BMC from the snapshot.
    for (part, from) in [("BIOS", "firmware-tables"), ("BMC", "bmc")] {
        if !rows.iter().any(|row| row["from"] == json!(from)) {
            return Err(format!("hardware firmware has no row of the {part}: {firmware}"));
        }
    }
    Ok(())
}

/// What an administrator's read of the BMC answers without what moves:
/// the clocks and the watchdog's count.
fn without_the_clocks(value: &Value) -> Value {
    let mut value = value.clone();
    value["clock"] = Value::Null;
    if value["watchdog"].is_object() {
        value["watchdog"]["remaining"] = Value::Null;
    }
    value
}

/// An administrator's read of the BMC: refused to bob and to alice locked;
/// unlocked, what its shown command prints, or ADM-123 for what the BMC
/// does not implement, and the command ends with status 1. Gives the
/// answer, or None.
fn admin_read(vm: &mut Vm, test: &mut Test, id: &str, path: &str) -> Result<Option<Value>, String> {
    test.refused_to_both(id, path, None)?;
    let command = test.shown(id, &json!({}))?;
    let reply = test.get(Who::Alice, path)?;
    if reply.status == 422 {
        reply.refused(&format!("{id} asked by alice"), 422, "ADM-123")?;
        let status = test.pane.status(vm, &format!("{command} < /dev/null"))?;
        if status != 1 {
            return Err(format!("{id} is refused, and `{command}` ended with status {status}"));
        }
        return Ok(None);
    }
    let answer = reply.must(&format!("{id} asked by alice"), 200)?.json()?;
    let typed = test.typed(vm, &command)?;
    if without_the_clocks(&typed) != without_the_clocks(&answer) {
        return Err(format!("`{command}` printed {typed}, and {path} said {answer}"));
    }
    Ok(Some(answer))
}

/// Step 2: the BMC itself, as an administrator reads it.
fn the_bmc_read(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    test.unlocked()?;
    let bmc = admin_read(vm, test, "hardware.bmc", "/api/1/hardware/bmc")?
        .ok_or("hardware.bmc is refused: the BMC answers bmc")?;
    if bmc["ipmi_version"] != json!("2.0") {
        return Err(format!("bmc --json says IPMI {}", bmc["ipmi_version"]));
    }
    let fru = admin_read(vm, test, "hardware.bmc-fru", "/api/1/hardware/bmc/fru")?
        .ok_or("hardware.bmc-fru is refused: the BMC has the test's FRU")?;
    if fru["board"]["manufacturer"] != json!(cases::ipmi::BOARD_FIELDS[0]) {
        return Err(format!("the board's maker is {}, and bmc fru says {fru}", cases::ipmi::BOARD_FIELDS[0]));
    }
    admin_read(vm, test, "hardware.bmc-users", "/api/1/hardware/bmc/users")?;
    admin_read(vm, test, "hardware.bmc-power", "/api/1/hardware/bmc/power")?;
    admin_read(vm, test, "hardware.bmc-boot", "/api/1/hardware/bmc/boot")?;
    Ok(())
}

/// A change: refused to bob and to alice locked, then made by alice.
fn change(test: &mut Test, id: &str, path: &str, body: &Value) -> Result<Reply, String> {
    test.refused_to_both(id, path, Some(body))?;
    test.post(Who::Alice, path, body)
}

/// Step 3: the rack location and the rate, which this machine keeps.
fn this_machine_keeps(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    let rack = "Row 3, rack B4, U12";
    let set = json!({"rack": rack});
    change(test, "hardware.server-rack", "/api/1/hardware/server/rack", &set)?
        .must("hardware.server-rack", 200)?;
    let rate = json!({"per_kwh": "0.25", "currency": "EUR"});
    change(test, "hardware.server-rate", "/api/1/hardware/server/rate", &rate)?
        .must("hardware.server-rate", 200)?;
    let server =
        read_as_printed(vm, test, "/api/1/hardware/server", "hardware server --json", settled)?;
    let wanted = json!({"currency": "EUR", "per_kwh": 0.25});
    if server["machine"]["rack"] != json!(rack) || server["machine"]["rate"] != wanted {
        return Err(format!("the rack and the rate were set, and the page says {}", server["machine"]));
    }
    let kept = test.pane.output(vm, "cat /system/settings/server.toml")?;
    if !kept.contains(rack) || !kept.contains("EUR") {
        return Err(format!("server.toml holds {kept:?}"));
    }

    test.post(Who::Alice, "/api/1/hardware/server/rack", &json!({}))?
        .must("taking the rack location away", 200)?;
    test.post(Who::Alice, "/api/1/hardware/server/rate", &json!({}))?
        .must("taking the rate away", 200)?;
    let server =
        read_as_printed(vm, test, "/api/1/hardware/server", "hardware server --json", settled)?;
    if !server["machine"]["rack"].is_null() || !server["machine"]["rate"].is_null() {
        return Err(format!("the rack and the rate were taken away, and the page says {}", server["machine"]));
    }
    Ok(())
}

/// A change of the BMC's: Ok(true) when it was made; Ok(false) when the
/// BMC does not implement it, ADM-123, or for a change that runs as a
/// task (the address and the reset), its task failed with the command's
/// status 1; and its shown command typed ends with status 1 too.
fn bmc_change(vm: &mut Vm, test: &mut Test, id: &str, path: &str, body: &Value) -> Result<bool, String> {
    let reply = change(test, id, path, body)?;
    match reply.status {
        200 => return Ok(true),
        202 => {
            let task = test.task_of(id, reply)?;
            match (task["state"].as_str(), task["status"].as_i64()) {
                (Some("done"), _) => return Ok(true),
                (Some("failed"), Some(1)) => {}
                _ => return Err(format!("the task of {id} ended as {task}")),
            }
        }
        _ => {
            reply.refused(&format!("{id} asked by alice"), 422, "ADM-123")?;
        }
    }
    let command = test.shown(id, body)?;
    let status = test.pane.status(vm, &format!("{command} < /dev/null"))?;
    if status != 1 {
        return Err(format!("{id} is refused, and `{command}` ended with status {status}"));
    }
    Ok(false)
}

/// What an administrator's read of the BMC prints, unlocked.
fn bmc_read(test: &mut Test, path: &str) -> Result<Value, String> {
    test.unlocked()?;
    test.read(Who::Alice, path)
}

/// Step 4: the BMC's own changes.
fn the_bmc_changed(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    // The clock, which QEMU's BMC keeps: set to this machine's.
    if !bmc_change(vm, test, "hardware.bmc-clock", "/api/1/hardware/bmc/clock", &json!({}))? {
        return Err("hardware.bmc-clock is refused: QEMU's BMC sets its clock".into());
    }
    let clock = test.typed(vm, "elevate bmc clock --json")?;
    if clock["behind_seconds"].as_i64().is_none_or(|behind| behind.abs() > 2) {
        return Err(format!("the BMC's clock was set, and bmc clock says {clock}"));
    }

    // The event log, which QEMU's BMC clears, after a copy only root reads.
    let path = "/api/1/hardware/bmc/events/clear";
    if !bmc_change(vm, test, "hardware.bmc-events-clear", path, &json!({}))? {
        return Err("hardware.bmc-events-clear is refused: QEMU's BMC clears its log".into());
    }
    let events = test.typed(vm, "elevate bmc events --json")?;
    if events["events"] != json!([]) {
        return Err(format!("the log was cleared, and bmc events says {events}"));
    }
    let copy = "/system/state/hardware/bmc-events-cleared.json";
    let mode = test.pane.output(vm, &format!("elevate stat -c %a {copy}"))?;
    if mode.trim() != "600" {
        return Err(format!("the cleared log's copy has the mode {mode:?}, not 600"));
    }
    let kept = test.typed(vm, &format!("elevate cat {copy}"))?;
    if kept["cleared"] != json!(false) || !kept["events"].is_array() {
        return Err(format!("the cleared log's copy holds {kept}"));
    }

    // The next start, there and back.
    let boot = "/api/1/hardware/bmc/boot";
    if bmc_change(vm, test, "hardware.boot-next", boot, &json!({"device": "setup"}))? {
        let next = bmc_read(test, boot)?;
        if next["next"] != json!("setup") {
            return Err(format!("the next start was set to setup, and bmc boot says {next}"));
        }
        test.post(Who::Alice, boot, &json!({"device": "none"}))?.must("the next start as usual", 200)?;
        if bmc_read(test, boot)?["next"] != json!("none") {
            return Err("the next start was set back, and bmc boot does not say none".into());
        }
    }

    // The identify light, on and off.
    let identify = "/api/1/hardware/bmc/identify";
    if bmc_change(vm, test, "hardware.identify", identify, &json!({"length": "15s"}))? {
        test.post(Who::Alice, identify, &json!({"length": "off"}))?.must("the light off", 200)?;
    }

    // The address, unchecked, since nothing on this machine answers for
    // QEMU's BMC; and back.
    let address = "/api/1/hardware/bmc/address";
    let before = bmc_read(test, "/api/1/hardware/bmc")?["lan"].clone();
    let static_one = json!({"mode": "static", "address": "10.0.9.20", "prefix": 24, "check": false});
    if bmc_change(vm, test, "hardware.bmc-address", address, &static_one)? {
        let lan = bmc_read(test, "/api/1/hardware/bmc")?["lan"].clone();
        if lan["address"] != json!("10.0.9.20") || lan["prefix"] != json!(24) {
            return Err(format!("the BMC's address was set, and bmc lan says {lan}"));
        }
        if let (Some(old), Some(prefix)) = (before["address"].as_str(), before["prefix"].as_u64()) {
            let back = json!({"mode": "static", "address": old, "prefix": prefix, "check": false});
            test.done_as_task("the BMC's address put back", address, &back)?;
        }
    }

    // An account, turned off at once.
    let add = json!({"name": "lab-ops", "may": "operate", "password": "lab-bmc-pass-1"});
    if bmc_change(vm, test, "hardware.bmc-user-add", "/api/1/hardware/bmc/users", &add)? {
        let users = bmc_read(test, "/api/1/hardware/bmc/users")?;
        let found = users["users"].as_array().into_iter().flatten().find(|user| user["name"] == json!("lab-ops"));
        if found.is_none_or(|user| user["privilege"] != json!("operate")) {
            return Err(format!("lab-ops was added, and bmc users says {users}"));
        }
        test.post(Who::Alice, "/api/1/hardware/bmc/users/lab-ops/off", &json!({}))?
            .must("lab-ops turned off", 200)?;
    }

    // The power limit and the asset tag, through DCMI.
    let cap = "/api/1/hardware/bmc/power-cap";
    if bmc_change(vm, test, "hardware.power-cap", cap, &json!({"watts": 450}))? {
        let power = bmc_read(test, "/api/1/hardware/bmc/power")?;
        if power["cap"]["watts"] != json!(450) {
            return Err(format!("the power limit was set, and bmc power says {power}"));
        }
        test.post(Who::Alice, cap, &json!({}))?.must("no power limit", 200)?;
    }
    let tag = "/api/1/hardware/bmc/asset-tag";
    if bmc_change(vm, test, "hardware.asset-tag", tag, &json!({"tag": "LAB-0042"}))? {
        let shown = test.typed(vm, "elevate bmc asset-tag --json")?;
        if shown["asset_tag"] != json!("LAB-0042") {
            return Err(format!("the asset tag was set, and bmc asset-tag says {shown}"));
        }
        test.post(Who::Alice, tag, &json!({}))?.must("no asset tag", 200)?;
    }
    Ok(())
}

/// Step 5: the BMC restarts, and answers again.
fn the_bmc_reset(vm: &mut Vm, test: &mut Test) -> Result<(), String> {
    if !bmc_change(vm, test, "hardware.bmc-reset", "/api/1/hardware/bmc/reset", &json!({}))? {
        return Err("hardware.bmc-reset is refused: QEMU's BMC takes a cold reset".into());
    }
    let bmc = bmc_read(test, "/api/1/hardware/bmc")?;
    if bmc["ipmi_version"] != json!("2.0") {
        return Err(format!("the BMC was reset, and bmc --json says {bmc}"));
    }
    Ok(())
}
