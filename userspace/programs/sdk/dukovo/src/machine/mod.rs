// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Dukovos that apps run on: the test machine of an SDK, which QEMU
//! runs, and the computers a developer signs in to (ADR 1243).
//!
//! Both are reached over SSH, so what runs an app does not ask which it is.
//! [`open`] gives either as a [`Machine`]. [`commands`] is `dukovo machine`;
//! [`snapshot`] and [`qemu`] are the test machine, [`computers`] the names
//! of the others, [`ssh`], [`sftp`] and [`list`] the way there.

pub mod commands;
mod computers;
mod here;
mod list;
pub mod qemu;
mod qmp;
mod sftp;
mod snapshot;
mod ssh;
mod terminal;
#[cfg(test)]
pub mod testing;

use std::io::IsTerminal;
use std::path::Path;
use std::time::Duration;

use app_build::{Context, Error, Result};

use crate::Env;
use crate::cli::Given;
use crate::home::Home;
use crate::key;
use crate::machine::computers::Computers;
use crate::machine::snapshot::{Files, InUse, Start, Tools};
use crate::machine::ssh::{Client, HostKey, Login, Target};
use crate::machine::terminal::Terminal;
use crate::packages::{self, Part};
use crate::say::{Say, size_in_words};

pub use crate::machine::ssh::ctrl_c;

/// The file of the SDK's `machine` part that test machines boot from.
const IMAGE: &str = "disk.qcow2";
/// The room below which a failed send is put down to a full disk.
const ROOM_LEAST: u64 = 16 * 1024 * 1024;
/// The longest name of a machine: the folder of a test machine holds it,
/// and a socket below it.
const NAME_MAX: usize = 24;
/// The longest name of this computer that a Dukovo is told.
const SHOWN_NAME_MAX: usize = 64;
/// The longest number of an SDK.
const SDK_MAX: usize = 16;

/// Which machine is meant, and how a test machine starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The name `machine add` gave a computer, or `--name` a test machine.
    /// The test machine of the SDK if there is none.
    pub name: Option<String>,
    /// The SDK the app is built with.
    pub sdk: String,
    /// Show no window.
    pub headless: bool,
    /// Its memory in MiB, if not the usual.
    pub memory: Option<u32>,
    /// Its processors, if not the usual.
    pub cpus: Option<u32>,
}

/// Which of a command's two outputs a piece of text is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Standard output.
    Out,
    /// Standard error.
    Err,
}

/// Asks for the end of what a machine runs, once for each `()`: Ctrl+C here
/// ([`ctrl_c`]), or whoever started it.
pub type Stop = tokio::sync::mpsc::Receiver<()>;

/// A machine that is on, and signed in to. One thread may send to it while
/// another waits for what it runs.
pub trait Machine: Send + Sync {
    /// What it is called in news: `the test machine`, `alex@192.168.1.20`.
    fn name(&self) -> &str;

    /// Whether it is a test machine of this SDK, which may do what a
    /// person's computer may not.
    #[cfg_attr(not(test), expect(dead_code, reason = "no command asks yet"))]
    fn is_test_machine(&self) -> bool;

    /// Makes the folder `to` there hold what `from` holds here, sending
    /// only the files that changed, and gives how many bytes were sent. A
    /// relative `to` is below the person's home.
    ///
    /// # Errors
    ///
    /// If a file cannot be read here or written there.
    fn send(&self, from: &Path, to: &str) -> Result<u64>;

    /// Runs `words` there and gives its exit code. `hear` is given what it
    /// writes as it comes. The first that `stop` receives ends it there, and
    /// the call then returns with the code that gives; the second leaves it.
    ///
    /// # Errors
    ///
    /// If it cannot be started, or the machine is gone.
    fn run(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32>;

    /// Whether the last [`Self::run`] was told to end.
    fn interrupted(&self) -> bool;

    /// Runs `words` there with this program's own standard input, output and
    /// error, and gives its exit code. Where those are a terminal, it has one
    /// too, and Ctrl+C is the program's.
    ///
    /// # Errors
    ///
    /// If it cannot be started, or the machine is gone.
    fn terminal(&self, words: &[String]) -> Result<i32>;

    /// The file `path` there, of at most `most` bytes.
    ///
    /// # Errors
    ///
    /// If it is not there, is larger, or the machine is gone.
    fn read(&self, path: &str, most: u64) -> Result<Vec<u8>>;
}

/// The machine that is `wanted`, started and signed in to.
///
/// # Errors
///
/// If there is none of that name, or it cannot be reached.
pub fn open(env: &Env, wanted: &Wanted) -> Result<Box<dyn Machine>> {
    Ok(Box::new(reach(env, wanted)?))
}

/// The computer that `client` is signed in to, called `name`, for the tests
/// of what runs on a machine.
#[cfg(test)]
pub fn stand_in(client: Client, name: &str) -> Box<dyn Machine> {
    Box::new(Reached { client, name: name.to_string(), test: None })
}

/// This computer, which is a Dukovo, as a machine to run apps on.
///
/// # Errors
///
/// If it is no Dukovo as new as `sdk`.
pub fn here(sdk: &str) -> Result<Box<dyn Machine>> {
    let home = std::env::home_dir()
        .ok_or_else(|| Error::new("this system does not say where your home folder is"))?;
    let machine = here::Here::new(home);
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    check_release(&release, sdk, machine.name()).map_err(|error| {
        if std::env::consts::OS == "radix" {
            error
        } else {
            error.hint("`--here` runs on this computer, which must be a Dukovo.")
        }
    })?;
    Ok(Box::new(machine))
}

/// Whether `name` is a computer `dukovo machine add` kept.
///
/// # Errors
///
/// If the list of computers cannot be read.
pub fn is_computer(home: &Home, name: &str) -> Result<bool> {
    Ok(Computers::read(home.config())?.find(name).is_some())
}

/// Whether there is a test machine of `sdk` called `name`.
#[must_use]
pub fn has_test_machine(home: &Home, sdk: &str, name: &str) -> bool {
    files_of(home, sdk, Some(name)).folder.is_dir()
}

/// Stops the test machine `wanted` if it runs and no `dukovo` uses it, so
/// that the next [`open`] takes it up from its snapshot as it was made.
///
/// # Errors
///
/// If another `dukovo` uses it, or it cannot be stopped.
pub fn end_for_a_clean_start(home: &Home, wanted: &Wanted) -> Result<()> {
    let files = files_of(home, &wanted.sdk, wanted.name.as_deref());
    if !files.folder.is_dir() {
        return Ok(());
    }
    // Held until it has ended, so that no other `dukovo` takes it up on the
    // way.
    let Some(_alone) = files.alone()? else {
        return Err(Error::new("the test machine is in use, and tests start it anew")
            .hint("End the other `dukovo run` or `dukovo test` with Ctrl+C first."));
    };
    snapshot::stop(&files).map(drop)
}

/// The test machine whose folder is `folder`: the room it takes.
#[must_use]
pub fn room_of_test_machine(folder: &Path) -> u64 {
    Files { folder: folder.to_path_buf() }.size()
}

/// Ends the test machine of the folder `folder` and removes it.
///
/// # Errors
///
/// If it cannot be stopped or removed.
pub fn remove_test_machine(folder: &Path) -> Result<()> {
    snapshot::remove(&Files { folder: folder.to_path_buf() }).map(drop)
}

/// The number `--memory` gives, in MiB.
///
/// # Errors
///
/// If it is not one a machine can have.
pub fn memory_asked(given: &Given) -> Result<Option<u32>> {
    number_asked(given, "memory", 512, 262_144)
}

/// The number `--cpus` gives.
///
/// # Errors
///
/// If it is not one a machine can have.
pub fn cpus_asked(given: &Given) -> Result<Option<u32>> {
    number_asked(given, "cpus", 1, 64)
}

fn number_asked(given: &Given, name: &str, least: u32, most: u32) -> Result<Option<u32>> {
    given
        .value(name)
        .map(|text| {
            text.parse().ok().filter(|number| (least..=most).contains(number)).ok_or_else(|| {
                Error::new(format!("--{name} is a number from {least} to {most}, not `{text}`"))
            })
        })
        .transpose()
}

/// A machine reached over SSH.
struct Reached {
    client: Client,
    name: String,
    /// What a test machine has besides, held while it is used.
    test: Option<(Files, InUse)>,
}

/// [`open`], keeping what kind of machine it is.
fn reach(env: &Env, wanted: &Wanted) -> Result<Reached> {
    if let Some(name) = &wanted.name {
        check_name(name)?;
        if let Some(computer) = Computers::read(env.home.config())?.find(name) {
            return reach_computer(&Target::parse(&computer.address)?, &wanted.sdk);
        }
    }
    reach_test_machine(env, wanted)
}

fn reach_computer(target: &Target, sdk: &str) -> Result<Reached> {
    let client = connect(target)?;
    let machine = Reached { client, name: target.address(), test: None };
    check_release(&release_of(&machine)?, sdk, &machine.name)?;
    Ok(machine)
}

/// Signs in to a person's computer as they do with `ssh`.
fn connect(target: &Target) -> Result<Client> {
    let known = std::env::home_dir()
        .ok_or_else(|| Error::new("this system does not say where your home folder is"))?
        .join(".ssh")
        .join("known_hosts");
    let host_key = HostKey::Known(known);
    let client =
        Client::connect(target, &Login::own(), &host_key, &Terminal::new(), ssh::ANSWER_TIME)?;
    Ok(client)
}

/// The text of os-release(5) there.
fn release_of(machine: &dyn Machine) -> Result<String> {
    let text = machine.read("/etc/os-release", 16 * 1024)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// The Dukovo version `release` says, if it is as new as `sdk`.
fn check_release(release: &str, sdk: &str, name: &str) -> Result<String> {
    let value = |key: &str| {
        release.lines().find_map(|line| {
            let value = line.strip_prefix(key)?.strip_prefix('=')?;
            Some(value.trim_matches(['"', '\'']))
        })
    };
    let version = value("VERSION_ID").filter(|_| value("ID") == Some("dukovo"));
    let Some(version) = version.filter(|v| !v.chars().any(char::is_control) && v.len() <= 64)
    else {
        return Err(Error::new(format!("{name} is not a Dukovo")));
    };
    if numbers(version) < numbers(sdk) {
        return Err(Error::new(format!("{name} has Dukovo {version}, older than SDK {sdk}"))
            .hint("`system-update` there brings it up to date."));
    }
    Ok(version.to_string())
}

/// The major and minor number of a version such as `1.1.0-beta.1`.
fn numbers(version: &str) -> (u32, u32) {
    let mut parts = version.split(['.', '-']).map(|part| part.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// That `name` may name a machine: a folder and a key of a file.
fn check_name(name: &str) -> Result<()> {
    if is_plain(name, NAME_MAX) {
        return Ok(());
    }
    Err(Error::new(format!("`{name}` is no name for a machine")).hint(format!(
        "A name is at most {NAME_MAX} letters, digits, `-`, `_` and `.`, and begins with a \
         letter or digit."
    )))
}

/// Whether `name` may be the folder of a test machine, as
/// [`snapshot::folder_name`] makes it: the SDK's number, and maybe a name.
fn is_folder_name(name: &str) -> bool {
    is_plain(name, SDK_MAX + 1 + NAME_MAX)
}

/// Whether `name` is of at most `most` characters that are safe in a path, a
/// line and a command.
fn is_plain(name: &str, most: usize) -> bool {
    let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    name.len() <= most
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(fine)
}

/// That `sdk` is an SDK's number, which names a folder.
fn check_sdk(sdk: &str) -> Result<()> {
    if sdk.len() <= SDK_MAX && sdk.parse::<sdk_index::Number>().is_ok() {
        return Ok(());
    }
    Err(Error::new(format!("`{sdk}` is no SDK's number, which is as `1.1`")))
}

/// The folder of the test machine of `sdk` named `name`.
fn files_of(home: &Home, sdk: &str, name: Option<&str>) -> Files {
    Files { folder: home.machines().join(snapshot::folder_name(sdk, name)) }
}

/// The public half of the developer key, which a machine takes to run apps
/// signed with it. The key is made if there is none yet. It comes with this
/// computer's name, by which a person tells the keys of theirs apart there.
fn developer_key(env: &Env) -> Result<String> {
    Ok(key_of(&key::get(env)?.public.encoded(), computer_name().as_deref()))
}

/// The file of the public key `encoded` of the computer `name`: `bundle
/// develop --add-key` takes the comment for the computer's name, unless it is
/// the one that minisign writes.
fn key_of(encoded: &str, name: Option<&str>) -> String {
    // `localhost` is every computer that was given no name.
    let name = name.map(shown_name).filter(|name| !name.is_empty() && name != "localhost");
    let comment = name.unwrap_or_else(|| "minisign public key".to_string());
    format!("untrusted comment: {comment}\n{encoded}\n")
}

/// The computer's name `name` as a Dukovo takes it: its first label, in one
/// line of characters that show.
fn shown_name(name: &str) -> String {
    let label = name.trim().split('.').next().unwrap_or_default();
    let shown: String = manifest::unseen::seen(label).chars().take(SHOWN_NAME_MAX).collect();
    shown.trim().to_string()
}

/// What this computer is called, if it says so.
fn computer_name() -> Option<String> {
    if cfg!(windows) {
        return std::env::var("COMPUTERNAME").ok();
    }
    let said = std::process::Command::new("uname").arg("-n").output().ok()?;
    String::from_utf8(said.stdout).ok().filter(|_| said.status.success())
}

/// That this system can run a test machine.
fn check_host(system: &str) -> Result<()> {
    if system == "radix" {
        return Err(Error::new(
            "there is no test machine on Dukovo until it runs virtual machines",
        )
        .hint("`dukovo run` uses this computer, and `--on NAME` another one."));
    }
    Ok(())
}

/// What a test machine of this computer runs on.
fn accel() -> qemu::Accel {
    let kvm = std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok();
    qemu::Accel::of(std::env::consts::OS, std::env::consts::ARCH, kvm)
}

/// Whether a test machine runs on this computer's processor itself, and not
/// translated, which takes about ten times as long.
#[must_use]
pub fn is_fast() -> bool {
    accel() != qemu::Accel::Tcg
}

/// The programs a test machine runs by, on this computer.
fn find_tools() -> Result<Tools> {
    let system = std::env::consts::OS;
    let folders = qemu::search_folders(system, &|name| std::env::var_os(name));
    let (qemu, image_tool) = qemu::locate(system, &folders)?;
    let version = qemu::version(&qemu, system)?;
    let firmware = qemu::firmware(system, &qemu, &Path::is_file)?;
    let accel = accel();
    // Translated, a boot takes about ten times as long.
    let minutes = if accel == qemu::Accel::Tcg { 20 } else { 5 };
    Ok(Tools {
        qemu,
        image_tool,
        version,
        system: system.to_string(),
        firmware,
        accel,
        processor: qemu::processor_model(system),
        display: has_display(system, &|name| {
            std::env::var_os(name).is_some_and(|value| !value.is_empty())
        }),
        keeper: std::env::current_exe().ok(),
        boot_time: Duration::from_mins(minutes),
    })
}

/// Whether a window can be shown: Linux says so by its variables.
fn has_display(system: &str, set: &dyn Fn(&str) -> bool) -> bool {
    system != "linux" || set("DISPLAY") || set("WAYLAND_DISPLAY")
}

fn reach_test_machine(env: &Env, wanted: &Wanted) -> Result<Reached> {
    check_host(std::env::consts::OS)?;
    check_sdk(&wanted.sdk)?;
    let files = files_of(&env.home, &wanted.sdk, wanted.name.as_deref());
    let tools = find_tools()?;
    let sdk = packages::need(env, &wanted.sdk, &[Part::Machine])?;
    let image = sdk.join(Part::Machine.name()).join(IMAGE);
    if !image.is_file() {
        return Err(Error::new(format!(
            "the test machine's image of SDK {} is not there: {}",
            wanted.sdk,
            image.display()
        )));
    }
    let asked = Start {
        sdk: wanted.sdk.clone(),
        name: wanted.name.clone(),
        image,
        headless: wanted.headless,
        memory: wanted.memory,
        cpus: wanted.cpus,
        developer_key: developer_key(env)?,
    };
    start_test_machine(&files, &tools, &asked, env.say)
}

fn start_test_machine(files: &Files, tools: &Tools, asked: &Start, say: Say) -> Result<Reached> {
    snapshot::end_without_window(files, tools, asked)?;
    let in_use = files.hold()?;
    let client = snapshot::start(files, tools, asked, say)?;
    Ok(Reached { client, name: asked.called(), test: Some((files.clone(), in_use)) })
}

impl Reached {
    /// Why sending failed, if a full disk is the reason.
    fn why_not_sent(&self, why: Error) -> Error {
        let Some((files, _)) = &self.test else { return why };
        if let Some(full) = snapshot::stopped_for_room(files) {
            return full;
        }
        // A connection that is gone says nothing about the disk.
        let room = self.client.with_sftp(async |sftp| Ok(sftp.room(".").await.ok().flatten()));
        let room = room.ok().flatten();
        if room.is_some_and(|room| room < ROOM_LEAST) {
            return Error::new("the test machine's disk is full").hint(format!(
                "`dukovo machine reset` gives back {}.",
                size_in_words(files.disk_size())
            ));
        }
        why
    }
}

impl Machine for Reached {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_test_machine(&self) -> bool {
        self.test.is_some()
    }

    fn send(&self, from: &Path, to: &str) -> Result<u64> {
        let send = || {
            // A watch may send its next build after this computer slept.
            if let Some((files, _)) = &self.test {
                snapshot::keep_time(files, &self.client)?;
            }
            self.client.with_sftp(async |sftp| list::send(sftp, from, to).await)
        };
        send().map_err(|why| self.why_not_sent(why))
    }

    fn run(
        &self,
        words: &[String],
        hear: &mut dyn FnMut(Stream, &[u8]),
        stop: &mut Stop,
    ) -> Result<i32> {
        self.client.run_until(words, hear, stop)
    }

    fn interrupted(&self) -> bool {
        self.client.stopped()
    }

    fn terminal(&self, words: &[String]) -> Result<i32> {
        let pty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        terminal::run(&self.client, words, pty)
    }

    fn read(&self, path: &str, most: u64) -> Result<Vec<u8>> {
        let what = || format!("reading {path} on {}", self.name);
        self.client.with_sftp(async |sftp| {
            let found = sftp.stat(path).await.context(what)?;
            let found =
                found.ok_or_else(|| Error::new(format!("{path} is not on {}", self.name)))?;
            let large = || Error::new(format!("{path} on {} is over {most} bytes", self.name));
            if found.size.is_some_and(|size| size > most) {
                return Err(large());
            }
            sftp.read_file(path, most).await.context(what)?.ok_or_else(large)
        })
    }
}

/// The words of a command as one line for the shell there, each quoted if
/// the shell would read it otherwise.
fn quoted(words: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    let one = |word: &String| {
        if !word.is_empty() && word.chars().all(plain) {
            word.clone()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        }
    };
    words.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// `N` random bytes.
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|why| Error::new(format!("cannot get random bytes: {why}")))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::testing::{Faults, Folder, Script, Server, client_of};

    #[test]
    fn a_machine_takes_a_folder_runs_a_program_and_gives_a_file() {
        let folder = Folder::new("machine");
        let server = Server::start(folder.path().join("guest"));
        server.script("app --flag", Script::ok("hello"));
        server.put("etc/notes", "0123456789");
        let client = client_of(&server, &folder);
        let machine: Box<dyn Machine> =
            Box::new(Reached { client, name: "alex@desk".into(), test: None });
        assert_eq!((machine.name(), machine.is_test_machine()), ("alex@desk", false));
        let here = folder.path().join("here");
        std::fs::create_dir(&here).unwrap();
        std::fs::write(here.join("f"), "abc").unwrap();
        assert_eq!(machine.send(&here, "app").unwrap(), 3);
        let mut out = Vec::new();
        let words = ["app", "--flag"].map(String::from);
        let code = machine
            .run(&words, &mut |_, bytes| out.extend_from_slice(bytes), &mut ctrl_c())
            .unwrap();
        assert_eq!((code, out.as_slice()), (0, b"hello".as_slice()));
        assert_eq!(machine.read("etc/notes", 10).unwrap(), b"0123456789");
        assert!(machine.read("etc/notes", 9).unwrap_err().message.contains("over 9 bytes"));
        assert!(machine.read("etc/none", 9).unwrap_err().message.ends_with("is not on alex@desk"));
        server.faults(Faults { full: true, ..Faults::default() });
        std::fs::write(here.join("f"), "abcd").unwrap();
        let error = machine.send(&here, "app").unwrap_err();
        assert!(!error.message.contains("disk is full"), "a person's computer has no reset");
    }

    #[cfg(unix)]
    #[test]
    fn a_full_test_machine_says_how_much_reset_gives_back() {
        use crate::machine::qemu::{Accel, Firmware};
        use crate::machine::testing::FakeQemu;
        use crate::say::Form;

        let folder = Folder::new("fulltest");
        let fake = FakeQemu::new(folder.path());
        let path = |name: &str| folder.path().join(name);
        let tools = Tools {
            qemu: path("qemu-system-x86_64"),
            image_tool: path("qemu-img"),
            version: "9.1.0".into(),
            system: "linux".into(),
            firmware: Firmware { code: path("code"), variables: path("vars") },
            accel: Accel::Tcg,
            processor: "Some CPU".into(),
            display: true,
            keeper: None,
            boot_time: Duration::from_secs(30),
        };
        let files = Files { folder: path("m") };
        let asked = Start {
            sdk: "1.1".into(),
            name: Some("two".into()),
            image: path("image"),
            headless: true,
            memory: None,
            cpus: None,
            developer_key: "KEY".into(),
        };
        let say = Say::new(Form::Quiet, true);
        let machine = start_test_machine(&files, &tools, &asked, say).unwrap();
        assert_eq!(machine.name(), "the test machine two");
        assert!(machine.is_test_machine());
        let name = fake.args(0);
        assert!(name.contains(&"Dukovo test machine,, SDK 1.1 (two)".into()), "{name:?}");
        std::fs::write(files.disk(), vec![0; 7000]).unwrap();
        let here = folder.path().join("here");
        std::fs::create_dir(&here).unwrap();
        std::fs::write(here.join("f"), "abc").unwrap();
        // The fake's guest is a server of its own process: a folder that
        // cannot be written to stands in its disk's way.
        std::fs::create_dir_all(folder.path().join("guest/to.dukovo-sent.dukovo-new")).unwrap();
        let error = machine.send(&here, "to").unwrap_err();
        assert!(error.message.starts_with("writing "), "{error}");
        fake.put("status", "io-error");
        let error = machine.send(&here, "to").unwrap_err();
        assert!(error.message.contains("this computer's disk is full"), "{error}");
        assert!(error.hint.unwrap().contains("gives back 7 KB"));
        drop(machine);
        snapshot::stop(&files).unwrap();
    }

    #[test]
    fn words_reach_the_shell_there_as_they_are() {
        let words: Vec<String> =
            ["cat", "-n", "a b", "it's", "", "$x", "k=v"].map(String::from).to_vec();
        assert_eq!(quoted(&words), r"cat -n 'a b' 'it'\''s' '' '$x' k=v");
    }

    #[test]
    fn a_computer_must_be_a_dukovo_as_new_as_the_sdk() {
        let release = |version| format!("NAME=\"Dukovo\"\nID=dukovo\nVERSION_ID=\"{version}\"\n");
        assert_eq!(check_release(&release("1.1.0-beta.1"), "1.1", "desk").unwrap(), "1.1.0-beta.1");
        assert!(check_release(&release("1.10.0"), "1.9", "desk").is_ok());
        assert!(check_release(&release("1.0.3"), "1.1", "desk").is_err());
        for other in ["ID=debian\nVERSION_ID=13\n", "", "ID=dukovo\n"] {
            let error = check_release(other, "1.1", "desk").unwrap_err();
            assert_eq!(error.message, "desk is not a Dukovo");
        }
    }

    #[test]
    fn there_is_no_test_machine_on_dukovo_and_no_window_without_a_display() {
        assert!(check_host("radix").unwrap_err().hint.unwrap().contains("--on NAME"));
        check_host("linux").unwrap();
        let none = |_: &str| false;
        assert!(!has_display("linux", &none));
        assert!(has_display("linux", &|name| name == "WAYLAND_DISPLAY"));
        assert!(has_display("macos", &none));
    }

    #[test]
    fn a_key_goes_to_a_machine_with_this_computers_name() {
        let comment = |name: Option<&str>| {
            let file = key_of("RWkey", name);
            let (first, rest) = file.split_once('\n').unwrap();
            assert_eq!(rest, "RWkey\n");
            first.strip_prefix("untrusted comment: ").unwrap().to_string()
        };
        assert_eq!(comment(Some("laptop\n")), "laptop");
        assert_eq!(comment(Some("Alexs-MacBook.local")), "Alexs-MacBook");
        assert_eq!(comment(Some("lap\u{202e}top\u{ad}\nx")), "laptopx");
        assert_eq!(comment(Some(&"n".repeat(200))).len(), SHOWN_NAME_MAX);
        // One without a name is told as another computer there.
        for none in [None, Some(""), Some(" \n"), Some("\u{3164}"), Some("localhost\n")] {
            assert_eq!(comment(none), "minisign public key");
        }
        assert!(computer_name().is_some_and(|name| !name.trim().is_empty()));
    }

    #[test]
    fn two_sdks_and_two_names_have_folders_of_their_own() {
        assert_eq!(snapshot::folder_name("1.1", None), "1.1");
        assert_eq!(snapshot::folder_name("1.2", None), "1.2");
        assert_eq!(snapshot::folder_name("1.1", Some("two")), "1.1-two");
        for sdk in ["../1", "1.", "", "1.1-beta"] {
            assert!(check_sdk(sdk).is_err(), "{sdk}");
        }
        check_sdk("1.10").unwrap();
        check_sdk("1.2-beta.1").unwrap();
        let longest = snapshot::folder_name("1.2-beta.1", Some(&"n".repeat(NAME_MAX)));
        assert!(is_folder_name(&longest), "a machine of the longest name is kept and listed");
        assert!(!is_folder_name("../1.1") && !is_folder_name(""));
    }
}
