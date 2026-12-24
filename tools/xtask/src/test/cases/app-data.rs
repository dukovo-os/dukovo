// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app keeps is out of its person's home, and bundled hands it to
//! the app alone (ADR 1099), on a Dukovo root of Btrfs. The first boot sets
//! the machine up as session-sign-in's does. Alice, the owner, installs
//! three apps, and her home has what an older system left: a letter in the
//! data of Mail, a copy of that data for an older version of it, a Linux
//! program's data, a folder that is no app's, and a link by the name of an
//! app. bundled, started again, moves Mail's data and its copy to root's
//! folder `/users/.app-data/1000`, and leaves the rest; the audit log says
//! so, and Mail reads its letter where it always has.
//! What her home has for Mail after that is set aside, and Mail reads its
//! own letter still.
//!
//! Then she tries each way round. appdatatest (userspace/posix), a program
//! of hers, looks for the letter by its path, from the folders it holds,
//! with and without `..`, through a view of its own making, in a snapshot
//! made since, and as a runner of its own that tells bundled it is a run
//! of Mail. `snap restore` does not bring her the letter, the folder of
//! Mail's own `/tmp` is shut, and a runner she starts by hand is none; the
//! one authd starts takes no path to libraries from her. Notes, which has
//! all of her files, finds no letter, nor by `..` from the folder it was
//! given. Previewer, which she lets read Mail's data, reads the letter and
//! adds nothing. `bundle data` is refused at a text console, where no card
//! can ask her.
//!
//! In the second boot she signs in at the screen and opens a terminal.
//! Each `bundle data` that she types shows a card, which she answers with
//! the keyboard. A command that she lets read finds the letter and changes
//! nothing, one that she lets change it does, and one that she refuses
//! does not run. One that reads the snapshot finds the data as it was.
//! While a command that appdatatest had her allow reads the letter,
//! appdatatest finds it nowhere, nor does the `bundle` that it runs hold
//! it. Mail's manifest says that its arguments reach its data: a script
//! that runs it with some, twice, has her asked once, and her own line does
//! not. Over SSH the command is refused, with what to do instead.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::help_session::as_root;
use super::session_prompts::{alice_in_front, by_hand, heard, on_the_card, rest_of_line, terminal};
use super::session_sign_in::{DISKS, prepare};

/// The test.
pub const CASE: Case = Case {
    name: "app-data",
    about: "what an app keeps is out of its person's home, and bundled hands it to the app alone (ADR 1099): data that an older system left in the home moves with its copies, once and never over what the app has; none of the person's programs finds it by its path, from a folder with or without .., through a view of its own, in a snapshot, in the app's /tmp or as a runner of its own; an app given all of the person's files does not see it, and one they let read it reads it and changes nothing; a command that bundle data runs has it once the person allowed that command on a card, only to read when the card said so and in a snapshot, and neither the program that asked nor its bundle has it meanwhile; one they refuse, and one over SSH or at a text console, does not run; a program that runs an app whose arguments reach its data is asked about once",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled and authd among
    // them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: app_data,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: commands }),
};

/// Mail's command: a script that says what its letter is, and what path to
/// libraries it was started with, and keeps the arguments it had last.
const MAIL: &str = "#!/bin/sh\\necho letter: $(cat $HOME/letter)\\necho libraries: \
                    [$LD_LIBRARY_PATH]\\necho $* > $HOME/last\\n";

/// What its manifest says in place of its permissions: it has none, and
/// its arguments reach its data.
const REACHING: &str = r#"{}, "arguments_reach_data": true"#;

/// The keys on a card, from the button that says no: allow it.
const ALLOW: &[&str] = &["left", "ret"];
/// Refuse it.
const REFUSE: &[&str] = &["ret"];

/// How long it takes from the end of a line to the card that it needs: the
/// service that shows it may be started for it, and the command's runner
/// is.
const ASKS: Duration = Duration::from_secs(10);

/// What a command does that reads Mail's data: it says what it found under
/// the name it is given, and whether it could add to that.
const READS: &str = "cd ~/app-data/mail; logger \"$1 [$(cat letter)] [$(cat more 2> /dev/null)]\"; \
                     touch more 2> /dev/null || logger \"$1 shut\"";

/// What one does that changes it.
const CHANGES: &str = "echo hers > ~/app-data/mail/more && logger changes \"$?\"";

/// What a program does that runs Mail with arguments, twice.
const RUNS: &str = "mail export > runs; mail export again >> runs; logger runs \"$(grep -c \
                    letter runs)\"";

/// Notes' command, which has all of alice's files: it looks for Mail's
/// letter in her home, and from the folder it was given.
const NOTES: &str = "#!/bin/sh\\ncat /users/alice/note\\ncat /users/alice/app-data/mail/letter\\necho \
                     read $?\\nexec $(dirname $0)/appdatatest inside mail\\n";

/// Its permissions, as its manifest writes them.
pub(super) const ALL_FILES: &str = r#"{"files.home": {"need": "required"}}"#;

/// Previewer's command, which may read Mail's data: it reads the letter,
/// and tries to add one and to replace it. In its own folder it may.
const PREVIEWER: &str = "#!/bin/sh\\nmail=/users/alice/app-data/mail\\necho reads: $(cat \
                         $mail/letter)\\ntouch $mail/more\\necho added $?\\necho draft > \
                         $HOME/mine\\nmv -f $HOME/mine $mail/letter\\necho moved $?\\nmv \
                         $HOME/mine $HOME/other\\necho beside $?\\necho then: $(cat \
                         $mail/letter)\\n";

/// Its permissions.
const READS_MAIL: &str =
    r#"{"files.app-data": {"need": "required", "apps": ["org.example.mail"]}}"#;

/// What alice types for what an older system left in her home. The link is
/// no data of an app's, whatever its name.
const LEFT: &str = "clear; cd; mkdir -p app-data/mail app-data/.snapshots/mail/0.0.9 \
                    app-data/linux/tool app-data/scraps; echo from before > app-data/mail/letter; \
                    echo earlier > app-data/.snapshots/mail/0.0.9/letter; echo 0.0.9 > \
                    app-data/.snapshots/mail/.ran; ln -s ../documents app-data/previewer; echo hers > \
                    note; echo \"left $?\"";

/// What alice types to make the app `org.example.NAME`, whose command is
/// `script` and whose permissions are `permissions`, with appdatatest
/// beside its command, and to install it for herself.
pub(super) fn install(name: &str, script: &str, permissions: &str) -> String {
    let test = format!("cp /system/tests/posix/appdatatest {name}/bin/; ");
    installs(name, script, permissions, &test)
}

/// As [`install`], with nothing beside its command, for a home in memory:
/// it has room for a script and not for a program.
pub(super) fn install_script(name: &str, script: &str, permissions: &str) -> String {
    installs(name, script, permissions, "")
}

/// What makes and installs the app, with `beside` run before it is packed.
fn installs(name: &str, script: &str, permissions: &str, beside: &str) -> String {
    format!(
        "clear; cd; bundle new org.example.{name} > /dev/null; printf '{script}' > \
         {name}/bin/{name}; chmod 755 {name}/bin/{name}; {beside}sed -i 's/\"permissions\": \
         {{}}/\"permissions\": {permissions}/' {name}/manifest.json; bundle pack {name} -o \
         {name}.dkv > /dev/null; bundle install --yes {name}.dkv | tail -1; rm -r {name} {name}.dkv"
    )
}

/// Starts bundled again, which looks for data in the homes, and waits for
/// `said` in the log.
fn bundled_looks(vm: &mut Vm, said: &[&str]) -> Result<(), String> {
    vm.skip_output();
    let restart = as_root("service bundled restart");
    answer_prompt(vm, "$", &format!("clear; {restart} > /dev/null; echo \"restarted $?\""))?;
    vm.expect_screen(&["restarted 0"])?;
    for line in said {
        vm.expect_ahead(line)?;
    }
    Ok(())
}

fn app_data(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere("asks for passwords on the consoles")?;
    for (name, script, permissions) in [
        ("mail", MAIL, REACHING),
        ("notes", NOTES, ALL_FILES),
        ("previewer", PREVIEWER, READS_MAIL),
    ] {
        answer_prompt(vm, "$", &install(name, script, permissions))?;
        vm.expect_screen(&[&format!("installed org.example.{name} 0.1.0, for you")])?;
    }
    moves(vm)?;
    her_own_programs(vm)?;
    her_other_apps(vm)?;
    // Nobody can ask her here.
    answer_prompt(vm, "$", "clear; bundle data mail -- touch ran; echo \"ran $?\"; ls ran")?;
    // The console breaks the line within `elevate(8)`.
    vm.expect_screen(&[
        "no card can ask you here",
        "An administrator reaches the data of apps with",
        "(8), in /users/.app-data.",
        "ran 1",
        "No such file",
    ])?;
    powers_off(vm)
}

fn powers_off(vm: &mut Vm) -> Result<(), String> {
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// What an older system left in her home moves out of it, once.
fn moves(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", LEFT)?;
    vm.expect_screen(&["left 0"])?;
    bundled_looks(
        vm,
        &[
            "bundled: moved /users/alice/app-data/mail to /users/.app-data/1000/mail",
            "stays there: previewer: it is not a folder of theirs",
        ],
    )?;
    // What is no app's stays; the two folders above the app's are root's.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; echo \"home: [$(ls -A app-data | tr '\\n' ' ' | sed 's/ $//')]\"; {}",
            as_root("stat -c '%U %a %n' /users/.app-data /users/.app-data/1000")
        ),
    )?;
    vm.expect_screen(&[
        "home: [linux previewer scraps]",
        "root 700 /users/.app-data",
        "root 700 /users/.app-data/1000",
    ])?;
    // Mail finds its letter where it always has, and the copy that its
    // older version left was beside it: this version leaves another.
    answer_prompt(vm, "$", "clear; mail")?;
    vm.expect_screen(&["kept a copy of the data 0.0.9 left", "letter: from before"])?;
    // What comes into the home later is not taken for the app's.
    let planted =
        "clear; mkdir app-data/mail; echo planted > app-data/mail/letter; echo \"put $?\"";
    answer_prompt(vm, "$", planted)?;
    vm.expect_screen(&["put 0"])?;
    bundled_looks(
        vm,
        &[
            "bundled: set /users/alice/app-data/mail aside, in /users/.app-data/1000/.set-aside/mail-",
        ],
    )?;
    answer_prompt(vm, "$", "clear; mail; test ! -e app-data/mail; echo \"went $?\"")?;
    vm.expect_screen(&["letter: from before", "went 0"])
}

/// None of the ways a program of hers has leads to the letter.
fn her_own_programs(vm: &mut Vm) -> Result<(), String> {
    let after = as_root("snap create --name after /users");
    let there = as_root("cat /snapshots/users/after/.app-data/1000/mail/letter");
    answer_prompt(vm, "$", &format!("clear; {after} > /dev/null; {there}; echo \"made $?\""))?;
    vm.expect_screen(&["from before", "made 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; /system/tests/posix/appdatatest outside 1000 mail; echo \"outside $?\"",
    )?;
    vm.expect_screen(&["appdatatest: every check passed", "outside 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; snap restore --from after --to taken /users/.app-data/1000/mail/letter; test -e \
         taken; echo \"taken $?\"; ls /system/live/bundled/tmp/1000",
    )?;
    vm.expect_screen(&["taken 1", "Permission denied"])?;
    // A runner that authd did not start has no connection to be given the
    // folder on, and the one it starts gets no environment of hers.
    answer_prompt(
        vm,
        "$",
        "clear; bundle run-started org.example.mail; LD_LIBRARY_PATH=/users/alice/lies mail",
    )?;
    vm.expect_screen(&["bundle run-started is authd's", "letter: from before", "libraries: []"])
}

/// An app that has all of her files does not see another's data, and one
/// that she lets read it changes nothing.
fn her_other_apps(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", "clear; notes; echo \"notes $?\"")?;
    vm.expect_screen(&["[warning] ", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_anywhere("bundled: alice allowed org.example.notes files.home")?;
    vm.expect_screen(&["hers", "read 1", "appdatatest: every check passed", "notes 0"])?;
    answer_prompt(vm, "$", "clear; previewer")?;
    vm.expect_screen(&["[warning] ", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_anywhere("bundled: alice allowed org.example.previewer files.app-data")?;
    vm.expect_screen(&[
        "reads: from before",
        "added 1",
        "moved 1",
        "beside 0",
        "then: from before",
    ])
}

/// Types `line` in the terminal, all at once.
fn types(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.type_text(&format!("{line}\n"))
}

/// Answers the card that the line just typed shows with `keys`.
fn asked(vm: &mut Vm, keys: &[&str]) -> Result<(), String> {
    std::thread::sleep(ASKS);
    on_the_card(vm, keys)
}

/// The second boot: `bundle data` in a terminal of hers.
fn commands(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let alice = alice_in_front(vm)?;
    terminal(vm, alice)?;
    // The terminal's shell starts in `/`.
    types(vm, "cd")?;
    for (file, script) in [("reads", READS), ("changes", CHANGES), ("runs.sh", RUNS)] {
        types(vm, &format!("echo '{script}' > {file}"))?;
    }
    lines_of_hers(vm)?;
    a_program_that_asks(vm)?;
    arguments_that_reach_data(vm)?;
    over_ssh(vm)?;
    powers_off(vm)
}

/// Types `line`, which lends her a command the data, by hand, and allows it
/// on its card. The command says `says`, in this order, and ends well. If
/// it does not, the test ends at once, and the picture of the screen shows
/// what it wrote: a line that redirects that is none she typed (nukesh(1)),
/// and a terminal's programs get three such cards an hour (actionsd(8)).
fn lent(vm: &mut Vm, name: &str, line: &str, says: &[&str]) -> Result<(), String> {
    by_hand(vm, line)?;
    asked(vm, ALLOW)?;
    types(vm, &format!("logger {name}-ended \"$?\""))?;
    let ended = format!("alice: {name}-ended ");
    for said in says {
        if vm.expect_first(&[said, &ended])? == 1 {
            return Err(format!("`{line}` ended with {}, not \"{said}\"", rest_of_line(vm)?));
        }
    }
    vm.expect(&ended)?;
    match rest_of_line(vm)?.as_str() {
        "0" => Ok(()),
        status => Err(format!("`{line}` ended with {status}")),
    }
}

/// She types each of these, and each shows a card.
fn lines_of_hers(vm: &mut Vm) -> Result<(), String> {
    let first = ["alice: first [from before] []", "alice: first shut"];
    lent(vm, "first", "bundle data mail -- sh reads first", &first)?;
    lent(vm, "changes", "bundle data mail --change -- sh changes", &["alice: changes 0"])?;

    by_hand(vm, "bundle data mail -- sh reads second")?;
    asked(vm, REFUSE)?;
    types(vm, "logger refused \"$?\"")?;
    match vm.expect_first(&["alice: refused 1", "alice: second"])? {
        0 => {}
        _ => return Err("a command that she refused ran".into()),
    }

    // The snapshot is of before the change.
    let then = ["alice: then [from before] []", "alice: then shut"];
    lent(vm, "then", "bundle data mail --snapshot after -- sh reads then", &then)?;
    let now = ["alice: now [from before] [hers]"];
    lent(vm, "now", "bundle data mail -- sh reads now", &now)
}

/// A program has her allow a command, and does not have the data itself.
fn a_program_that_asks(vm: &mut Vm) -> Result<(), String> {
    types(
        vm,
        "/system/tests/posix/appdatatest lent 1000 mail > lent 2>&1; logger lent \"$(tail -1 \
         lent) $(grep FAILED lent)\"",
    )?;
    asked(vm, ALLOW)?;
    heard(vm, "alice: lent appdatatest: every check passed")
}

/// A script is asked about once for as long as it runs, and she is not when
/// the line is hers.
fn arguments_that_reach_data(vm: &mut Vm) -> Result<(), String> {
    types(vm, "sh runs.sh")?;
    asked(vm, ALLOW)?;
    heard(vm, "alice: runs 2")?;
    let last = as_root("cat /users/.app-data/1000/mail/last");
    types(vm, &format!("logger last \"$({last})\""))?;
    heard(vm, "alice: last export again")?;
    // A card would leave the next line waiting.
    by_hand(vm, "mail typed")?;
    types(vm, &format!("logger last \"$({last})\""))?;
    heard(vm, "alice: last typed")
}

/// A sign-in of hers over SSH has no desktop, though she has one.
fn over_ssh(vm: &mut Vm) -> Result<(), String> {
    types(
        vm,
        "mkdir -m 700 -p .ssh; ssh-keygen -q -t ed25519 -N '' -f .ssh/id_ed25519; cp \
         .ssh/id_ed25519.pub .ssh/authorized_keys; chmod 600 .ssh/authorized_keys",
    )?;
    types(vm, &format!("{}; logger sshd \"$?\"", as_root("service sshd enable > /dev/null")))?;
    heard(vm, "alice: sshd 0")?;
    types(
        vm,
        "ssh -o StrictHostKeyChecking=no localhost bundle data mail -- sh reads far > far 2>&1; \
         logger ssh \"$?\" \"$(grep -c elevate far)\"; \
         grep -q elevate far || logger ssh said \"$(tail -n 1 far)\"",
    )?;
    match vm.expect_first(&["alice: ssh 1 1", "alice: ssh said", "alice: far"])? {
        0 => Ok(()),
        1 => Err("bundle data over SSH was refused in other words: `alice: ssh said`".into()),
        _ => Err("bundle data over SSH was not refused as it should be".into()),
    }
}
