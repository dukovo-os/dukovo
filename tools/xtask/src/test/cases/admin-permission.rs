// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's permission, allowed from the web console of a server that
//! nobody has a screen for (ADR 1430), on the disks of `containers-podman`.
//! Podman is installed for everyone and nobody answers its question on a
//! console. alice is an administrator; bob may use the console and is none.
//! Both sign in over SSH with one key of the test's.
//!
//! bob is refused `podman info` over SSH and sent to the web console.
//! There the question gives the words of the app's version. Nothing is
//! given by `bundle permission-give` run by hand, as bob or as root, by an
//! API token of his (ADM-124), or by a yes with no proof, with a wrong
//! password, to another version than the one read, or for the machine.
//! With his password it is given: `podman info` works at once, the grant
//! shows in `bundle info`, and authd and bundled write it in the audit
//! log. The refused answers stay refused. He takes it away again, in the
//! console and with `bundle revoke`. alice allows the machine's with her
//! password, her session locked, and takes it away once she has unlocked
//! it. She allows it again and removes Podman for everyone with its data:
//! installed again, the machine is asked anew, and bob's answer stays.
//! bob's next sign-in on a console tells him of the yes.
//!
//! When a step fails, look for authd's, bundled's and admind's lines on the
//! serial log. The route is admind/routes/permission.rs, the proof
//! authd/console/permission.rs, and the words and the grant bundled/web.rs.

use std::path::PathBuf;
use std::process::Output;

use serde_json::{Value, json};

use super::super::console_client::{ALICE_PASSWORD, Browser, Console, Reply};
use super::super::*;
use super::containers_podman::{DISKS, PODMAN_FILE, install, ready};
use super::help_session::{as_root, free_port, keys, scan_host_key, ssh, sshd_on, with_alice_key};

const BOB_PASSWORD: &str = "looking-glass";

const APP: &str = "io.podman.podman";
const PERMISSION: &str = "runs-with-your-access";

const QUESTION: &str = "/api/1/permissions/question";
const ANSWER: &str = "/api/1/permissions/answer";

/// The test.
pub const CASE: Case = Case {
    name: "admin-permission",
    about: "a permission allowed from the web console (ADR 1430): Podman is installed for everyone and unanswered, so bob's podman info over SSH is refused and names the web console; the hidden command run by hand as bob or root, an API token, no proof, a wrong password, another version and the machine's access for bob give nothing; with his password it is given, podman info works, bundle info and the audit log show it, and he takes it away; alice allows the machine's with her password while locked and takes it away unlocked; allowed again and removed for everyone with its data, a new Podman asks the machine anew while bob's answer stays; bob's next console sign-in tells him",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: admin_permission,
    disks: DISKS,
    second: None,
};

/// The host's ssh to the guest, with the test's key for either account.
struct Ssh {
    dir: PathBuf,
    port: u16,
}

impl Ssh {
    /// Runs `command` as `who`, with no terminal.
    fn run(&self, who: &str, command: &str) -> Result<Output, String> {
        with_alice_key(&mut ssh(&self.dir, self.port), &self.dir)
            .arg(format!("{who}@127.0.0.1"))
            .arg(command)
            .output()
            .map_err(|err| format!("the test needs the host's ssh: {err}"))
    }

    /// What `command` printed, which must have ended well.
    fn works(&self, who: &str, command: &str) -> Result<String, String> {
        let out = self.run(who, command)?;
        if !out.status.success() {
            return Err(format!("{who}'s `{command}` ended with {}: {}", out.status, said(&out)));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// `command` must fail and say `needle`.
    fn refused(&self, who: &str, command: &str, needle: &str) -> Result<(), String> {
        let out = self.run(who, command)?;
        let said = said(&out);
        if out.status.success() || !said.contains(needle) {
            return Err(format!(
                "{who}'s `{command}` ended with {}, not refused with \"{needle}\": {said}",
                out.status
            ));
        }
        Ok(())
    }
}

/// Both of a command's outputs as one line, so that a needle is found
/// however the words were wrapped.
fn said(out: &Output) -> String {
    let both = [&out.stdout[..], &out.stderr[..]].concat();
    String::from_utf8_lossy(&both).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A yes to the version `list`, with `password` as its proof.
fn yes(whose: &str, list: &str, password: &str) -> Value {
    json!({
        "whose": whose, "id": APP, "permission": PERMISSION, "list": list,
        "proof": {"kind": "password", "password": password},
    })
}

/// The question about `whose` access, which must say that the account said
/// `before`. Gives the version it is about.
fn asked(
    console: &Console,
    browser: &mut Browser,
    whose: &str,
    before: Option<&str>,
) -> Result<String, String> {
    let body = json!({"whose": whose, "id": APP, "permission": PERMISSION});
    let words = console.post(browser, QUESTION, &body)?.must("the question", 200)?.json()?;
    if words["id"] != json!(APP) || words["said"] != json!(before) {
        return Err(format!("the question about {whose} is {words}, not said {before:?}"));
    }
    match words["list"].as_str() {
        Some(list) if list.len() == 64 => Ok(list.to_string()),
        _ => Err(format!("the question names no version: {words}")),
    }
}

/// Sends `body` as a yes, which must be answered as `status` and `id`.
fn not_allowed(
    console: &Console,
    browser: &mut Browser,
    body: &Value,
    status: u16,
    id: &str,
) -> Result<Reply, String> {
    console.post(browser, ANSWER, body)?.refused(&format!("the yes {body}"), status, id)
}

/// Sends the yes `body`, which must be kept.
fn allowed(console: &Console, browser: &mut Browser, body: &Value) -> Result<(), String> {
    let done = console.post(browser, ANSWER, body)?.must("the yes", 200)?.json()?;
    if done != json!({"allowed": true}) {
        return Err(format!("the yes was answered {done}"));
    }
    Ok(())
}

/// Takes the permission away through `action`, `revoke` or `revoke-machine`.
fn revoke(console: &Console, browser: &mut Browser, action: &str) -> Result<Reply, String> {
    let path = format!("/api/1/apps/{APP}/{action}");
    console.post(browser, &path, &json!({"permission": PERMISSION}))
}

/// Runs `command` in alice's pane, which must end with status 0.
fn typed(vm: &mut Vm, command: &str) -> Result<(), String> {
    run_within(vm, &format!("clear; {command}; echo \"status $?\""), 300)?;
    vm.expect_screen(&["status 0"])
}

/// alice turns sshd on and makes bob, and both get the test's key.
fn accounts_over_ssh(vm: &mut Vm) -> Result<Ssh, String> {
    let dir = vm.dir().join("ssh");
    let key = keys(&dir)?;
    let port = free_port()?;
    unlock(vm)?;
    typed(
        vm,
        &format!(
            "elevate sh -c 'echo {BOB_PASSWORD} | user add bob; user set --yes --console bob'"
        ),
    )?;
    typed(
        vm,
        &format!(
            "elevate sh -c 'mkdir -p /users/bob/.ssh && echo \"{key}\" > \
             /users/bob/.ssh/authorized_keys && chown -R bob:bob /users/bob/.ssh'"
        ),
    )?;
    sshd_on(vm, &key, port)?;
    let known = dir.join("known_hosts");
    std::fs::write(&known, format!("{}\n", scan_host_key(port)?))
        .map_err(|err| format!("writing {}: {err}", known.display()))?;
    Ok(Ssh { dir, port })
}

/// bob, who is refused over SSH, allows Podman in the web console and takes
/// it away again.
fn bobs_own(vm: &mut Vm, console: &Console, ssh: &Ssh) -> Result<(), String> {
    let info = "podman info";
    ssh.refused("bob", info, "web console")?;
    let mut bob = Browser::default();
    console.sign_in(&mut bob, "bob", BOB_PASSWORD)?;
    console.read_session(&mut bob)?;
    let list = asked(console, &mut bob, "mine", None)?;
    let other = if list.starts_with('0') { "1".repeat(64) } else { "0".repeat(64) };

    let give = format!("bundle permission-give 1001 {APP} {PERMISSION} {list}");
    ssh.refused("bob", &give, "only authd")?;
    ssh.refused("alice", &as_root(&give), "nobody allowed this in the web console")?;
    vm.expect_anywhere(&format!("a yes to {APP} for user 1001: nobody proved it"))?;

    let add = format!("echo {BOB_PASSWORD} | admin token add boxes --scope containers");
    let printed = ssh.works("bob", &add)?;
    let token = printed
        .split_whitespace()
        .find(|word| word.starts_with("dkv_"))
        .ok_or_else(|| format!("admin token add printed no token: {printed}"))?;
    let body = json!({"whose": "mine", "id": APP, "permission": PERMISSION});
    console.with_token(token, "POST", QUESTION, Some(&body))?.refused(
        "bob's token asking",
        403,
        "ADM-124",
    )?;
    let right = yes("mine", &list, BOB_PASSWORD);
    console.with_token(token, "POST", ANSWER, Some(&right))?.refused(
        "bob's token saying yes",
        403,
        "ADM-124",
    )?;

    let mut unproved = right.clone();
    if let Some(fields) = unproved.as_object_mut() {
        fields.remove("proof");
    }
    let wrong = yes("mine", &list, "not-his-password");
    let changed = yes("mine", &other, BOB_PASSWORD);
    not_allowed(console, &mut bob, &unproved, 400, "ADM-108")?;
    not_allowed(console, &mut bob, &wrong, 401, "ADM-101")?;
    not_allowed(console, &mut bob, &changed, 422, "ADM-123")?;
    not_allowed(console, &mut bob, &yes("machine", &list, BOB_PASSWORD), 403, "ADM-122")?;
    let machine = json!({"whose": "machine", "id": APP, "permission": PERMISSION});
    console.post(&mut bob, QUESTION, &machine)?.refused(
        "bob asking for the machine",
        403,
        "ADM-122",
    )?;
    asked(console, &mut bob, "mine", None)?;
    ssh.refused("bob", info, "web console")?;

    allowed(console, &mut bob, &right)?;
    vm.expect_anywhere(&format!(
        "authd: bob proved a yes to {APP} {PERMISSION} for user 1001 in the web console session "
    ))?;
    vm.expect_anywhere(&format!("bundled: bob allowed {APP} {PERMISSION}"))?;
    ssh.works("bob", info)?;
    let shown = ssh.works("bob", &format!("bundle info {APP} --json"))?;
    let shown: Value = serde_json::from_str(&shown)
        .map_err(|err| format!("bundle info's {shown:?} is not JSON: {err}"))?;
    let granted = shown["grants"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|grant| grant["permission"] == PERMISSION && grant["said"] == "allow");
    if !granted {
        return Err(format!("bundle info does not show the grant: {shown}"));
    }
    asked(console, &mut bob, "mine", Some("allow"))?;
    not_allowed(console, &mut bob, &wrong, 401, "ADM-101")?;
    not_allowed(console, &mut bob, &changed, 422, "ADM-123")?;

    let done = revoke(console, &mut bob, "revoke")?.must("bob taking it away", 200)?.json()?;
    if done["changed"] != json!(true) {
        return Err(format!("taking it away says it changed nothing: {done}"));
    }
    asked(console, &mut bob, "mine", Some("never"))?;
    ssh.refused("bob", info, "web console")?;

    // The command that the action shows does the same.
    allowed(console, &mut bob, &right)?;
    ssh.works("bob", &format!("bundle revoke {APP} {PERMISSION}"))?;
    asked(console, &mut bob, "mine", Some("never"))?;
    let again = revoke(console, &mut bob, "revoke")?.must("taking it away again", 200)?.json()?;
    if again["changed"] != json!(false) {
        return Err(format!("taking it away twice says it changed something: {again}"));
    }
    Ok(())
}

/// alice allows Podman for the machine, which takes her password though she
/// is an administrator, and takes it away, which takes an unlock. Gives her
/// browser, with the machine allowed again.
fn the_machines(console: &Console, ssh: &Ssh) -> Result<Browser, String> {
    let info = as_root("podman info");
    ssh.refused("alice", &info, "web console")?;
    let mut alice = Browser::default();
    console.sign_in(&mut alice, "alice", ALICE_PASSWORD)?;
    console.read_session(&mut alice)?;
    let list = asked(console, &mut alice, "machine", None)?;
    let mut unproved = yes("machine", &list, ALICE_PASSWORD);
    if let Some(fields) = unproved.as_object_mut() {
        fields.remove("proof");
    }
    not_allowed(console, &mut alice, &unproved, 400, "ADM-108")?;
    allowed(console, &mut alice, &yes("machine", &list, ALICE_PASSWORD))?;
    asked(console, &mut alice, "machine", Some("allow"))?;
    ssh.works("alice", &info)?;

    revoke(console, &mut alice, "revoke-machine")?.refused("revoke, locked", 403, "ADM-106")?;
    let unlock = json!({"kind": "password", "password": ALICE_PASSWORD});
    console.post(&mut alice, "/api/1/unlock", &unlock)?.must("her unlocking", 200)?;
    revoke(console, &mut alice, "revoke-machine")?.must("revoke, unlocked", 200)?;
    asked(console, &mut alice, "machine", Some("never"))?;
    ssh.refused("alice", &info, "web console")?;

    allowed(console, &mut alice, &yes("machine", &list, ALICE_PASSWORD))?;
    Ok(alice)
}

/// Podman is removed for everyone with its data while the machine allows it,
/// and installed again: the machine's answer is gone, and bob's stays, as
/// what he keeps of Podman does.
fn removed_with_its_data(
    vm: &mut Vm,
    console: &Console,
    alice: &mut Browser,
) -> Result<(), String> {
    unlock(vm)?;
    typed(vm, &format!("elevate bundle remove --for-everyone --purge {APP}"))?;
    install(vm, PODMAN_FILE, true)?;
    asked(console, alice, "machine", None)?;
    let mut bob = Browser::default();
    console.sign_in(&mut bob, "bob", BOB_PASSWORD)?;
    console.read_session(&mut bob)?;
    asked(console, &mut bob, "mine", Some("never"))?;
    Ok(())
}

fn admin_permission(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    vm.expect_anywhere("netd: net0 has 10.0.2.15/24")?;
    vm.expect_anywhere("admind: answers at ")?;
    install(vm, PODMAN_FILE, true)?;
    let ssh = accounts_over_ssh(vm)?;
    let console = Console::open(vm)?;
    bobs_own(vm, &console, &ssh)?;
    let mut alice = the_machines(&console, &ssh)?;
    removed_with_its_data(vm, &console, &mut alice)?;

    vm.press(&["alt-f2"])?;
    vm.expect_anywhere("consoled: started /system/commands/login on tty2 as process ")?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    vm.expect_screen(&[&format!("{APP} was allowed {PERMISSION} for your")])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
