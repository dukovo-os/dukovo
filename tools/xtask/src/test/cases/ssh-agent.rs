// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SSH agent over the keyring, ssh-agent-keyring(1) (ADR 0987). Alice's
//! account is made at the first boot, which opens her keyring. `keyring ssh
//! new` makes a key there, whose public line goes into her authorized
//! keys, and ssh signs in to this computer with it, with no file of a
//! private key and nothing asked: authd started the agent at that first
//! connection. ssh-add lists the key, and adds one to the agent's memory
//! and takes it away. git signs a commit with the keyring's key, and checks
//! it. `ssh -A` forwards the agent: from that session she signs in to a
//! second one. With the keyring locked there is no key.
//!
//! Each command's words come back in capitals where they are checked, so
//! that the typed line cannot answer for the program.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "ssh-agent",
    about: "the SSH agent over the keyring (ADR 0987): a key made with keyring ssh new signs in to this computer with nothing asked and no file; ssh-add lists it and adds and removes a key in memory; git signs a commit with it and verifies it; ssh -A forwards the agent to a second sign-in; a locked keyring offers no key, which authd's log says",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: ssh_agent,
    disks: &[],
    second: None,
};

/// ssh to this computer, asking nothing.
const SSH: &str = "ssh -o BatchMode=yes -o StrictHostKeyChecking=accept-new -o LogLevel=ERROR";

/// Types `command`, and waits for the prompt that follows it, up to two
/// minutes: a sign-in takes a while without a processor's help.
fn run_long(vm: &mut Vm, command: &str) -> Result<(), String> {
    answer_prompt(vm, "$", command)?;
    answer_prompt_within(vm, "$", "", 120)
}

fn ssh_agent(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect("authd: keyring of alice: open")?;
    answer_prompt(
        vm,
        "$",
        "clear; mkdir -m 700 -p ~/.ssh && keyring ssh new work > ~/.ssh/authorized_keys && \
         chmod 600 ~/.ssh/authorized_keys; echo \"made: $?\" | tr a-z A-Z",
    )?;
    vm.expect_screen(&["MADE: 0"])?;
    answer_prompt(vm, "$", "clear; elevate service sshd enable; echo \"enable $?\"")?;
    answer_prompt(vm, "sshd enable:", "queen of hearts")?;
    vm.expect_screen(&["enable 0"])?;

    run_long(vm, &format!("clear; {SSH} alice@127.0.0.1 'echo by-the-agent' | tr a-z A-Z"))?;
    vm.expect_screen(&["BY-THE-AGENT"])?;
    vm.expect_anywhere("authd: started the SSH agent of alice, process ")?;

    // A key in the agent's memory, beside the keyring's.
    answer_prompt(
        vm,
        "$",
        "clear; ssh-keygen -q -t ed25519 -N '' -C spare -f ~/spare && ssh-add -q ~/spare; \
         ssh-add -l | tr a-z A-Z",
    )?;
    vm.expect_screen(&["SPARE (ED25519)", "WORK (ED25519)"])?;
    answer_prompt(vm, "$", "clear; ssh-add -q -d ~/spare; ssh-add -l | tr a-z A-Z")?;
    vm.expect_screen(&["WORK (ED25519)"])?;
    vm.expect_screen_without("SPARE (ED25519)")?;

    run_long(
        vm,
        "clear; git init -q ~/repo && cd ~/repo && git config user.name Alice && \
         git config user.email alice@here && git config gpg.format ssh && \
         git config user.signingkey \"key::$(keyring ssh public work)\" && \
         git commit -q -S --allow-empty -m signed; \
         echo \"alice@here $(keyring ssh public work)\" > ~/allowed; \
         git -c gpg.ssh.allowedSignersFile=/users/alice/allowed verify-commit HEAD; \
         echo \"verified: $?\" | tr a-z A-Z; cd",
    )?;
    vm.expect_screen(&["VERIFIED: 0"])?;

    // The first session's programs reach the agent through the forwarder's
    // socket, and sign in with it again.
    run_long(
        vm,
        &format!(
            "clear; {SSH} -A alice@127.0.0.1 'echo $SSH_AUTH_SOCK; ssh-add -l; \
             {SSH} alice@127.0.0.1 echo twice-forwarded' | tr a-z A-Z"
        ),
    )?;
    vm.expect_screen(&["/SSH-AGENT.", "WORK (ED25519)", "TWICE-FORWARDED"])?;

    answer_prompt(vm, "$", "clear; keyring lock; ssh-add -l | tr a-z A-Z")?;
    vm.expect_screen(&["THE AGENT HAS NO IDENTITIES."])?;
    vm.expect_anywhere("authd: the SSH agent of alice got no keys: their keyring is locked")?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
