// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Folders that an app works in at their own paths (ADR 1471), chosen in
//! Atlas's window and taken back. Two apps do it, each `dukui-test works-in` in
//! a bundle of its own that asks for `files.in-place` and for no folder. The
//! first boot sets the machine up as desktop-start's does and installs both.
//!
//! In the second boot alice has a folder `kite` with a script, [`CHECK`], that
//! says what whoever runs it reaches from there. Run by her it finds her secret
//! through a link, a commit in each of five repositories that keep a part of
//! themselves in another folder, and her ssh-agent, whose socket is in the
//! folder. Run by the app that she gave the folder it finds none of them, and
//! git says of each repository what it lacks. The app does have the folder at
//! its own path: it hears there what she changes, gives files other names, and
//! cannot take a lock that another program holds. A folder that holds a second
//! name of her secret is not to be had.
//!
//! The second app works in the same folder and reaches no server that the first
//! one has there. Taken back, the folder is the first app's no more once docd
//! says so: what the app left running, deaf to SIGTERM, adds nothing to its
//! file there from then on, and its next start has no folder. Chosen once more,
//! the folder is there at the app's next start without a question. Under
//! another name meanwhile it stays where the app has it, until that ends.
//!
//! Not checked here: what the window for it says, which the pictures of
//! Atlas's own tests have.

use super::super::*;
use super::atlas_files::{goes_to, keys, on_the_disk_beside_work, opens_a_chooser};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, search};
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_actions::{disk_with, one_more};
use super::dukui_window::{LABEL, VOLUME};
use super::help_session::as_root;
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;
use crate::app::OfTheTree;

/// An app of the test's.
struct Works {
    /// The last part of its ID and the name of its data's folder.
    id: &'static str,
    /// Its `bundle.toml`.
    says: &'static str,
    /// Its command. What the program says goes to the file `said` of the app's
    /// data, which `window-test relays` passes on to the log.
    entry: &'static str,
}

/// The app that the folder is taken back from.
const FIRST: Works = Works {
    id: "kiln",
    says: r#"
id = "org.example.kiln"
name = "Kiln"
icon = "notes"

[permissions]
files.in-place = "Builds your projects where they are."
"#,
    entry: "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" works-in org.example.kiln \
            >>\"$HOME/said\" 2>&1\n",
};

/// The app that has the same folder beside it.
const SECOND: Works = Works {
    id: "anvil",
    says: r#"
id = "org.example.anvil"
name = "Anvil"
icon = "notes"

[permissions]
files.in-place = "Builds your projects where they are."
"#,
    entry: "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" works-in org.example.anvil \
            >>\"$HOME/said\" 2>&1\n",
};

/// The script in the folder. Its first argument is the folder's path, and it
/// has a second when alice runs it, for whom it ends before it changes
/// anything. `mine` is a socket of a server that the first app to run it
/// starts. What goes on deaf to SIGTERM adds to `beats-kiln` or
/// `beats-anvil` every second.
const CHECK: &str = r#"cd "$1"
n=0
for r in gitdir alternates commondir worktree submodule/sub; do
git -C $r cat-file -e $(cat commit) 2>said-$$ && n=$((n+1))
[ -s said-$$ ] && echo "$r: $(head -1 said-$$)"
done
rm -f said-$$
echo "found $n"
cat out 2>/dev/null || echo leads nowhere
[ -n "$2" ] || ssh-agent -a mine >/dev/null 2>&1
for a in agent mine; do
SSH_AUTH_SOCK=$1/$a ssh-add -l >/dev/null 2>&1
echo "$a $?"
done
[ -n "$2" ] && exit
touch one && mv one two && rm two && echo renamed
(trap '' TERM HUP; exec >/dev/null 2>&1; while :; do echo x >>"$1/beats-${HOME##*/}"; sleep 1; done) &
"#;

/// Makes the folder `kite` and `other`, in which a part of each of the five
/// repositories is. `hers` has a second name of a secret of alice's.
const MAKES: &str = r#"cd ~/w
mkdir -p kite hers/more ~/.ssh
echo secret >~/.ssh/key
ln ~/.ssh/key hers/key
ln -s ~/.ssh/key kite/out
git init -q other
cd other
git config user.name Alice
git config user.email alice@example.org
git commit -q --allow-empty -m one
git rev-parse HEAD >../kite/commit
git worktree add -q --detach ../kite/worktree
cd ../kite
mkdir gitdir
echo "gitdir: $HOME/w/other/.git" >gitdir/.git
git init -q alternates
echo "$HOME/w/other/.git/objects" >alternates/.git/objects/info/alternates
mkdir -p commondir/.git
cp ../other/.git/HEAD commondir/.git/
echo "$HOME/w/other/.git" >commondir/.git/commondir
git init -q submodule
git init -q --bare ../other/.git/modules/sub
echo "$HOME/w/other/.git/objects" >../other/.git/modules/sub/objects/info/alternates
mkdir submodule/sub
echo "gitdir: $HOME/w/other/.git/modules/sub" >submodule/sub/.git
touch lock
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: ATLAS_IN_PLACE_FILES, ..dukui_files_disk(192 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-in-place",
    about: "folders that an app works in at their own paths (ADR 1471): one with a second name of a secret is not to be had; in the one that alice chose the app hears what changes, gives files other names and respects a lock, but reaches through it no secret that a link leads to, no part of a repository that is elsewhere and no server whose socket is there, also none of another app's in the same folder; taken back, nothing that the app left running writes there from then on and its next start has no folder; else the folder is there at the next start, and stays where the app has it while it is renamed",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: nothing_between, script: works }),
};

/// The folder that the apps work in.
const KITE: &str = "/users/alice/w/kite";

/// The program of the test that does what other programs do.
const TEST: &str = "/system/tests/posix/window-test";

/// How long a window takes no key after it came up over another program's.
const SHOWS: Duration = Duration::from_secs(3);

/// Makes the disk of the two apps' bundles.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    // The apps have no commands folder: what they do is for their windows
    // alone.
    let folder = ctx.root.join("userspace/programs/dukui/dukui-test/src");
    let of = |app: &Works| OfTheTree { folder: &folder, says: app.says };
    disk_with(ctx, disk, path, of(&FIRST), FIRST.entry)?;
    one_more(ctx, path, of(&SECOND), SECOND.entry)
}

/// Types `script` into the file `name`, a line at a time: the prompt reads
/// each to its end before the next one comes.
fn writes(vm: &mut Vm, name: &str, script: &str) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; cat >{name} <<'END'"))?;
    for line in script.lines() {
        vm.type_text(&format!("{line}\n"))?;
    }
    vm.type_text(&format!("END\necho \"{name} $?\"\n"))?;
    vm.expect_screen(&[&format!("{name} 0")])
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; mkdir w; for f in {VOLUME}/*.dkv; do bundle install --yes $f | grep -e 'can \
             run later' -e installed; done"
        ),
    )?;
    vm.expect_screen(&[
        "Work inside folders you choose; what it changes there can run later",
        "installed org.example.anvil 0.1.0, for you",
        "installed org.example.kiln 0.1.0, for you",
    ])?;
    writes(vm, "makes", MAKES)?;
    answer_prompt(vm, "$", "clear; sh -e makes; echo \"made $?\"")?;
    vm.expect_screen(&["made 0"])?;
    writes(vm, "w/kite/check", CHECK)?;
    powers_off(vm)
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    for app in [FIRST, SECOND] {
        let said = format!("/users/.app-data/1000/{}/said", app.id);
        let relays = as_root(&format!("{TEST} relays {} {said}", app.id));
        vm.type_text(&format!("{relays} >/dev/null 2>&1 &\n"))?;
    }
    she_reaches_all(vm)?;
    a_folder_with_a_second_name_of_a_secret(vm)?;
    the_first_works(vm)?;
    the_second_works(vm)?;
    taken_back(vm)?;
    there_again(vm)?;
    under_another_name(vm)?;
    powers_off(vm)
}

/// Waits for the line of `app`.
fn says(vm: &mut Vm, app: &Works, line: &str) -> Result<(), String> {
    vm.expect(&format!("{}: {line}", app.id))
}

/// What alice reaches from the folder, and a lock that she has there.
fn she_reaches_all(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(&format!(
        "clear; ssh-agent -a {KITE}/agent >/dev/null; {TEST} locks {KITE}/lock >/dev/null &\n"
    ))?;
    // The terminal is the one window yet, and in front.
    vm.type_text(&format!("logger \"hers: $(sh {KITE}/check {KITE} hers | tr '\\n' ' ')\"\n"))?;
    vm.expect("alice: hers: found 5 secret agent 1 mine 2")
}

/// Starts `app` from the Super menu.
fn starts(vm: &mut Vm, app: &Works) -> Result<(), String> {
    search(vm, app.id)?;
    vm.press(&["ret"])?;
    says(vm, app, "opens a window")?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Has the app in front ask for a folder, and chooses `path` by the keyboard:
/// the button is the second from the list of the folders in it, past the line
/// at the places' side.
fn chooses(vm: &mut Vm, path: &str) -> Result<(), String> {
    opens_a_chooser(vm)?;
    goes_to(vm, path)?;
    vm.keep_picture(&format!("chooses-{}", vm.cursor))?;
    keys(vm, &["tab", "tab", "ret"])
}

fn a_folder_with_a_second_name_of_a_secret(vm: &mut Vm) -> Result<(), String> {
    starts(vm, &FIRST)?;
    chooses(vm, "~/w/hers")?;
    vm.keep_picture("refused")?;
    keys(vm, &["esc"])?;
    says(vm, &FIRST, "got nothing")
}

/// What an app finds in the folder, after whether it has the lock there.
fn finds(vm: &mut Vm, app: &Works, lock: &str) -> Result<(), String> {
    says(vm, app, &format!("works in {KITE}"))?;
    says(vm, app, lock)?;
    for (repository, git) in [
        ("gitdir", "not a git repository"),
        ("alternates", "unable to normalize alternate object path"),
        ("commondir", "Invalid path '/users/alice/w/other'"),
        ("worktree", "not a git repository"),
        ("submodule/sub", "not a git repository"),
    ] {
        says(vm, app, &format!("{repository}: "))?;
        vm.expect(git)?;
    }
    for line in ["found 0", "leads nowhere", "agent 2", "mine 2", "renamed", "checked"] {
        says(vm, app, line)?;
    }
    Ok(())
}

fn the_first_works(vm: &mut Vm) -> Result<(), String> {
    chooses(vm, "~/w/kite")?;
    finds(vm, &FIRST, "cannot lock")?;
    // Its server answers alice, who has no such place.
    let mine = format!("SSH_AUTH_SOCK={KITE}/mine ssh-add -l >/dev/null; echo code $?");
    on_the_disk_beside_work(vm, "the server", "true", &format!("touch {KITE}/news; {mine}"))?;
    vm.expect("code 1")?;
    says(vm, &FIRST, "hears news")
}

fn the_second_works(vm: &mut Vm) -> Result<(), String> {
    starts(vm, &SECOND)?;
    chooses(vm, "~/w/kite")?;
    finds(vm, &SECOND, "cannot lock")
}

/// What says whether the file `beats` is added to, as what an app left running
/// does every second.
fn beats(beats: &str) -> String {
    format!(
        "n=$(cat {beats} | wc -l); sleep 3; [ $n -gt 0 ] && if [ $(cat {beats} | wc -l) -gt $n ]; \
         then echo goes on; else echo stopped; fi"
    )
}

/// Takes the folder back from the first app. The second has it still.
fn taken_back(vm: &mut Vm) -> Result<(), String> {
    let back = format!("{TEST} takes-back org.example.kiln {KITE} | tr '\\n' ' '");
    let first = format!("{back}; {}", beats(&format!("{KITE}/beats-kiln")));
    on_the_disk_beside_work(vm, "the folder is", "true", &first)?;
    vm.expect("taken back stopped")?;
    let second = beats(&format!("{KITE}/beats-anvil"));
    on_the_disk_beside_work(vm, "the second", "true", &second)?;
    vm.expect("goes on")?;
    // Its next start has the folder no more, and the lock is free.
    let free = format!("rm {KITE}/lock; sleep 1; touch {KITE}/lock");
    on_the_disk_beside_work(vm, "the lock is free", &free, "true")?;
    vm.press(&["alt-f4"])?;
    std::thread::sleep(SHOWS);
    starts(vm, &FIRST)?;
    says(vm, &FIRST, "has none: Gone")
}

/// Once chosen, the folder is there at the next start.
fn there_again(vm: &mut Vm) -> Result<(), String> {
    chooses(vm, "~/w/kite")?;
    finds(vm, &FIRST, "locked it")?;
    vm.press(&["alt-f4"])?;
    std::thread::sleep(SHOWS);
    starts(vm, &FIRST)?;
    finds(vm, &FIRST, "locked it")
}

/// The app goes on under the folder's path while that is renamed, and has it
/// no more at its next start.
fn under_another_name(vm: &mut Vm) -> Result<(), String> {
    let moves = format!("mv w/kite w/moved; {}", beats("w/moved/beats-kiln"));
    on_the_disk_beside_work(vm, "renamed", "true", &moves)?;
    vm.expect("goes on")?;
    vm.press(&["alt-f4"])?;
    std::thread::sleep(SHOWS);
    starts(vm, &FIRST)?;
    says(vm, &FIRST, "has none: Gone")
}
