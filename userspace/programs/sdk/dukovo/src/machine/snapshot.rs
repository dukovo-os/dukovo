// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test machine's life: its folder, its disk over the SDK's image, its
//! snapshot, and starting, stopping and resetting it.
//!
//! The first start boots the image, waits for the desktop and keeps a
//! snapshot of the whole machine. Each start after that takes the snapshot
//! up, sets the clock and the random numbers of the guest afresh and is done
//! in seconds. The snapshot is made again when what it was made with is no
//! longer so ([`Made`]). The SDK's image is never written to.
//!
//! QEMU keeps no snapshot with every hypervisor: with Windows' it refuses
//! to. The machine then runs without one, and each start is a boot.
//!
//! `running.json` is written as soon as QEMU runs and says when the machine
//! is ready. One whose `dukovo` was ended before that, as by Ctrl+C at its
//! first boot, is half made: the next start makes it anew, and until then
//! its keeper (`machine keep`) ends it.
//!
//! | In the folder | What it is |
//! |---|---|
//! | `running.json` | The QEMU that runs: [`Running`] |
//! | `machine.json` | What the snapshot was made with: [`Made`] |
//! | `disk.qcow2`, `vars.qcow2` | The disk over the image, the firmware's variables |
//! | `setup.img` | What the machine is given at its first start: the key that signs in |
//! | `id_ed25519`, `host_key.pub` | The key that signs in, the key the machine shows |
//! | `qemu.log`, `console.log` | What QEMU said, what the guest wrote to its serial port |
//! | `lock`, `inuse`, `used` | Who changes it, who uses it, when it was last used |
//! | `q` | The socket of QEMU's control |
//!
//! When a machine does not come up, `qemu.log` and `console.log` say why.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use app_build::{Context, Error, Result};
use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hash::hex;
use crate::machine::qemu::{self, Accel, Firmware, Spec};
use crate::machine::qmp::Qmp;
use crate::machine::random;
use crate::machine::ssh::{Ask, Client, HostKey, Login, Target, Unreached};
use crate::outside;
use crate::say::{Say, Tone, printable, size_in_words};
use crate::times::{self, now};

/// Its memory and processors, unless `--memory` and `--cpus` say others.
pub const MEMORY: u32 = 4096;
/// The processors.
pub const CPUS: u32 = 2;
/// Who signs in to it: the account of the image that is signed in with no
/// password.
pub const PERSON: &str = "developer";
/// How long a machine without a window stays on after its last use.
pub const IDLE: Duration = Duration::from_mins(10);
/// What the snapshot and the machine's devices depend on in this program:
/// raised when [`qemu::args`] changes in what the guest sees.
const LAYOUT: u32 = 1;
/// The size of the setup disk.
const SETUP_SIZE: usize = 1024 * 1024;
/// How long QEMU may take until its control answers.
const CONTROL_TIME: Duration = Duration::from_secs(60);
/// How long a machine that was started from its snapshot, or runs, may take
/// until SSH answers.
const BACK_TIME: Duration = Duration::from_secs(60);
/// How long `machine-ready` rests before it is asked again.
const READY_PAUSE: Duration = Duration::from_secs(1);
/// How long QEMU may take to find that the disk it stopped for is full
/// still.
const ROOM_TIME: Duration = Duration::from_millis(500);
/// How often another port is tried when one is taken.
const PORTS_TRIED: usize = 5;
/// The longest path of a Unix socket, short of the 104 bytes of macOS and
/// the 108 of Linux and Windows.
const SOCKET_PATH_MAX: usize = 100;
/// How often a lock is tried before a machine is said to be busy or in use:
/// a keeper that looks holds both for a moment, as does a program another
/// thread is just starting.
const LOCK_LOOKS: usize = 10;
/// The time between two of them.
const LOCK_PAUSE: Duration = Duration::from_millis(20);
/// How long the guest's clock is taken to go right after the machine was
/// used last. It stands still while this computer sleeps.
const CLOCK_TIME: Duration = Duration::from_mins(1);
/// How much of `qemu.log` an error repeats.
const LOG_SAID: usize = 2000;
/// How much of QEMU's reason for keeping no snapshot is repeated.
const SAID: usize = 300;

/// The folder of one test machine.
#[derive(Clone, Debug)]
pub struct Files {
    /// The folder.
    pub folder: PathBuf,
}

impl Files {
    fn at(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Its disk over the image.
    #[must_use]
    pub fn disk(&self) -> PathBuf {
        self.at("disk.qcow2")
    }

    /// The QEMU that runs, if the folder says one does.
    #[must_use]
    pub fn running(&self) -> Option<Running> {
        read_json(&self.at("running.json"))
    }

    /// What the snapshot was made with, if there is one.
    #[must_use]
    pub fn made(&self) -> Option<Made> {
        read_json(&self.at("machine.json"))
    }

    /// How many bytes of the disk `reset` gives back.
    #[must_use]
    pub fn disk_size(&self) -> u64 {
        ["disk.qcow2", "vars.qcow2"]
            .iter()
            .filter_map(|name| fs::metadata(self.at(name)).ok())
            .map(|found| found.len())
            .sum()
    }

    /// The size of everything in the folder.
    #[must_use]
    pub fn size(&self) -> u64 {
        let Ok(found) = fs::read_dir(&self.folder) else { return 0 };
        found.flatten().filter_map(|entry| entry.metadata().ok()).map(|meta| meta.len()).sum()
    }

    /// Makes the folder, for its owner alone.
    fn make(&self) -> Result<()> {
        let making = || format!("making {}", self.folder.display());
        fs::create_dir_all(&self.folder).context(making)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.folder, fs::Permissions::from_mode(0o700)).context(making)?;
        }
        Ok(())
    }

    fn lock_file(&self, name: &str) -> Result<File> {
        let path = self.at(name);
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .context(|| format!("opening {}", path.display()))
    }

    /// Holds off others from starting, stopping and resetting it until
    /// dropped.
    fn lock(&self) -> Result<File> {
        let file = self.lock_file("lock")?;
        file.lock().context(|| format!("locking {}", self.folder.display()))?;
        Ok(file)
    }

    /// The same, which says that it waits if somebody has the machine, as a
    /// first boot takes minutes. It is `called` so.
    fn lock_or_say(&self, called: &str, say: Say) -> Result<File> {
        if let Some(lock) = self.look_for_lock("lock")? {
            return Ok(lock);
        }
        let text = format!("for another `dukovo` that starts or stops {called}");
        say.news(Tone::Faint, "waiting", &text, &[]);
        self.lock()
    }

    /// Says that the machine is used until what it gives is dropped, so that
    /// it does not end itself meanwhile.
    ///
    /// # Errors
    ///
    /// If the folder cannot be written.
    pub fn hold(&self) -> Result<InUse> {
        self.make()?;
        let file = self.lock_file("inuse")?;
        file.lock_shared().context(|| format!("locking {}", self.folder.display()))?;
        Ok(InUse { files: self.clone(), _file: file })
    }

    /// Holds off every other `dukovo` from using it until dropped. None if
    /// one uses it, as [`Self::hold`] has it.
    ///
    /// # Errors
    ///
    /// If the folder cannot be read.
    pub fn alone(&self) -> Result<Option<File>> {
        self.look_for_lock("inuse")
    }

    /// The lock of the file `name`, held until dropped, if nobody has it for
    /// longer than a look takes.
    fn look_for_lock(&self, name: &str) -> Result<Option<File>> {
        for _ in 0..LOCK_LOOKS {
            if let Some(file) = self.try_lock(name)? {
                return Ok(Some(file));
            }
            std::thread::sleep(LOCK_PAUSE);
        }
        Ok(None)
    }

    /// The lock of the file `name`, held until dropped, if nobody has it.
    fn try_lock(&self, name: &str) -> Result<Option<File>> {
        let file = self.lock_file(name)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(why)) => {
                Err(why).context(|| format!("locking {}", self.folder.display()))
            }
        }
    }

    /// Notes the time of its latest use.
    fn used(&self) {
        // A note that is lost ends an idle machine early, which starts again.
        let _ = fs::write(self.at("used"), now().to_string());
    }

    fn idle_for(&self) -> Duration {
        let used = fs::read_to_string(self.at("used")).ok().and_then(|text| text.parse().ok());
        Duration::from_secs(now().saturating_sub(used.unwrap_or(0)))
    }
}

/// A use of a test machine.
#[derive(Debug)]
pub struct InUse {
    files: Files,
    _file: File,
}

impl Drop for InUse {
    fn drop(&mut self) {
        self.files.used();
    }
}

/// A QEMU that runs a test machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// Its process.
    pub pid: u32,
    /// The port of 127.0.0.1 its SSH is at, 0 until one is forwarded.
    pub port: u16,
    /// The socket its control listens on.
    pub control: PathBuf,
    /// What names this run of it.
    pub uuid: String,
    /// When it started, in seconds since 1970.
    pub started: u64,
    /// Whether its start came to its end, so that apps can run on it.
    pub ready: bool,
    /// The developer key whose apps it runs.
    pub developer_key: String,
    /// Whether it has no window.
    pub headless: bool,
    /// Its memory in MiB.
    pub memory: u32,
    /// Its processors.
    pub cpus: u32,
}

/// What a snapshot was made with. It is no good for another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    layout: u32,
    qemu: String,
    processor: String,
    accel: String,
    memory: u32,
    cpus: u32,
    /// The SDK's image, by its size and time.
    image: (u64, u64),
    /// The firmware's code, by its size and time.
    firmware: (u64, u64),
    /// The developer key the machine was given, without the comment of its
    /// file: that has this computer's name, which may change.
    developer_key: String,
}

/// The programs and facts of the developer's computer a machine starts with.
#[derive(Clone, Debug)]
pub struct Tools {
    /// `qemu-system-x86_64`.
    pub qemu: PathBuf,
    /// `qemu-img`.
    pub image_tool: PathBuf,
    /// The version QEMU says it is.
    pub version: String,
    /// The system, as `std::env::consts::OS` names it.
    pub system: String,
    /// The UEFI firmware.
    pub firmware: Firmware,
    /// What runs the guest's processor.
    pub accel: Accel,
    /// The processor's model.
    pub processor: String,
    /// Whether a window can be shown.
    pub display: bool,
    /// The program that ends a machine that is half made, or has no window
    /// and is not used.
    pub keeper: Option<PathBuf>,
    /// How long the first boot may take.
    pub boot_time: Duration,
}

/// What is asked of a start.
#[derive(Clone, Debug)]
pub struct Start {
    /// The SDK, `1.1`.
    pub sdk: String,
    /// The name of the machine besides the SDK's, from `--name`.
    pub name: Option<String>,
    /// The SDK's image.
    pub image: PathBuf,
    /// Show no window.
    pub headless: bool,
    /// Its memory in MiB, if not [`MEMORY`].
    pub memory: Option<u32>,
    /// Its processors, if not [`CPUS`].
    pub cpus: Option<u32>,
    /// The public developer key, which the machine takes for its own.
    pub developer_key: String,
}

impl Start {
    fn title(&self) -> String {
        match &self.name {
            None => format!("Dukovo test machine, SDK {}", self.sdk),
            Some(name) => format!("Dukovo test machine, SDK {} ({name})", self.sdk),
        }
    }

    /// What news calls it.
    #[must_use]
    pub fn called(&self) -> String {
        match &self.name {
            None => "the test machine".to_string(),
            Some(name) => format!("the test machine {name}"),
        }
    }
}

/// The folder's name of a test machine, which `machine keep` is given.
#[must_use]
pub fn folder_name(sdk: &str, name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{sdk}-{name}"),
        None => sdk.to_string(),
    }
}

/// Nobody is asked anything on the way into a test machine.
struct Nobody;

impl Ask for Nobody {
    fn trust(&self, _: &str, _: &str, _: &str) -> bool {
        false
    }

    fn passphrase(&self, _: &Path) -> Option<String> {
        None
    }

    fn password(&self, _: &str) -> Option<String> {
        None
    }
}

/// The test machine of `files`, on and signed in to: taken as it runs, or
/// started from its snapshot, or booted and kept as one.
///
/// # Errors
///
/// If it cannot be started or does not answer.
pub fn start(files: &Files, tools: &Tools, asked: &Start, say: Say) -> Result<Client> {
    let began = Instant::now();
    files.make()?;
    let _lock = files.lock_or_say(&asked.called(), say)?;
    if let Some((running, mut control)) = alive(files)? {
        if running.ready && resume(files, &mut control)? {
            fits(&running, asked)?;
            drop(control);
            if running.headless && !asked.headless && tools.display {
                let text =
                    format!("{} has no window while another `dukovo` uses it", asked.called());
                say.news(Tone::Notice, "note", &text, &[]);
            }
            return taken(files, running, asked);
        }
        quit(files, &running, control)?;
    }
    forget_running(files);
    if !asked.headless && !tools.display {
        return Err(Error::new("there is no display to show the test machine's window on")
            .hint("`dukovo machine start --headless` starts it without one."));
    }
    let made = made_with(tools, asked)?;
    let client = match files.made() {
        Some(kept) if kept == made && files.disk().is_file() => {
            match boot(files, tools, asked, &made, say) {
                Ok(client) => client,
                Err(why) => {
                    say.news(
                        Tone::Notice,
                        "remaking",
                        &format!("the snapshot, which is no longer taken up: {why}"),
                        &[],
                    );
                    fresh_disk(files, tools, asked)?;
                    boot(files, tools, asked, &made, say)?
                }
            }
        }
        _ => {
            let first = if files.disk().is_file() { "" } else { " for the first time" };
            let text = format!("{}{first}, which takes a while", asked.called());
            say.news(Tone::Notice, "booting", &text, &[]);
            fresh_disk(files, tools, asked)?;
            boot(files, tools, asked, &made, say)?
        }
    };
    let took = began.elapsed().as_secs_f32();
    say.news(
        Tone::Good,
        "started",
        &format!("{}, SDK {}, in {took:.1} s", asked.called(), asked.sdk),
        &[("sdk", json!(asked.sdk)), ("name", json!(asked.name)), ("seconds", json!(took))],
    );
    files.used();
    Ok(client)
}

/// The machine that is `running`, signed in to, with its clock set and this
/// computer's developer key.
fn taken(files: &Files, mut running: Running, asked: &Start) -> Result<Client> {
    let client = sign_in(files, running.port, BACK_TIME, None)?;
    awake(&client)?;
    if running.developer_key != asked.developer_key {
        add_key(&client, &asked.developer_key)?;
        running.developer_key.clone_from(&asked.developer_key);
        running.note(files)?;
    }
    files.used();
    Ok(client)
}

/// Ends the machine if it runs without a window and nobody uses it, as one
/// that `dukovo test` left on, so that the start that is `asked` shows it in
/// one.
///
/// # Errors
///
/// If it does not end.
pub fn end_without_window(files: &Files, tools: &Tools, asked: &Start) -> Result<()> {
    if asked.headless || !tools.display || !files.folder.is_dir() {
        return Ok(());
    }
    let Some(_alone) = files.alone()? else { return Ok(()) };
    let _lock = files.lock()?;
    match alive(files)? {
        Some((running, control)) if running.headless => quit(files, &running, control),
        _ => Ok(()),
    }
}

/// Starts the process that ends the machine of `folder` when it is half made
/// or idle.
fn watch(keeper: &Path, folder: &str) -> Result<()> {
    let mut command = Command::new(keeper);
    command
        .args(["machine", "keep", folder])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    qemu::detach(&mut command);
    command.spawn().context(|| format!("starting {}", keeper.display()))?;
    Ok(())
}

/// That a machine that runs is what was asked for.
fn fits(running: &Running, asked: &Start) -> Result<()> {
    let other = asked.memory.is_some_and(|memory| memory != running.memory)
        || asked.cpus.is_some_and(|cpus| cpus != running.cpus);
    if other {
        return Err(Error::new(format!(
            "{} runs already, with {} MB and {} processors",
            asked.called(),
            running.memory,
            running.cpus
        ))
        .hint("`dukovo machine stop` first, then start it with what you want."));
    }
    Ok(())
}

/// What a snapshot of this start would be made with.
fn made_with(tools: &Tools, asked: &Start) -> Result<Made> {
    let stamp = |path: &Path| -> Result<(u64, u64)> {
        let found = fs::metadata(path).context(|| format!("reading {}", path.display()))?;
        Ok((found.len(), found.modified().map_or(0, times::seconds)))
    };
    Ok(Made {
        layout: LAYOUT,
        qemu: tools.version.clone(),
        processor: tools.processor.clone(),
        accel: tools.accel.name().to_string(),
        memory: asked.memory.unwrap_or(MEMORY),
        cpus: asked.cpus.unwrap_or(CPUS),
        image: stamp(&asked.image)?,
        firmware: stamp(&tools.firmware.code)?,
        developer_key: asked.developer_key.lines().last().unwrap_or_default().to_string(),
    })
}

impl Running {
    /// Writes it to the machine's folder.
    fn note(&self, files: &Files) -> Result<()> {
        write_json(&files.at("running.json"), self)
    }
}

/// The QEMU that runs this machine, with a connection to it. A note of one
/// that is gone, or whose address now serves another, is no machine.
///
/// # Errors
///
/// If it is there and does not answer: it keeps its memory and the disk, and
/// without its note nothing would find it again.
fn alive(files: &Files) -> Result<Option<(Running, Qmp)>> {
    let Some(running) = files.running() else { return Ok(None) };
    let asked = Qmp::connect(&running.control)
        .and_then(|mut control| Ok((control.execute("query-uuid", &json!({}))?, control)));
    match asked {
        Ok((uuid, control)) => {
            let ours = uuid.get("UUID").and_then(Value::as_str) == Some(running.uuid.as_str());
            Ok(ours.then_some((running, control)))
        }
        Err(_) if Qmp::listens(&running.control) => Err(Error::new(format!(
            "the test machine does not answer: QEMU is process {}",
            running.pid
        ))
        .hint("It may go on by itself. If it does not, end that process.")),
        Err(_) => Ok(None),
    }
}

/// Wakes a machine that was paused or suspended. False if it cannot go on,
/// as after the guest's end.
fn resume(files: &Files, control: &mut Qmp) -> Result<bool> {
    let status = control.execute("query-status", &json!({}))?;
    match status.get("status").and_then(Value::as_str) {
        Some("running") => Ok(true),
        Some("paused" | "prelaunch") => {
            control.execute("cont", &json!({}))?;
            Ok(true)
        }
        Some("suspended") => {
            control.execute("system_wakeup", &json!({}))?;
            Ok(true)
        }
        // Room may have been made since: QEMU writes again what it could not.
        Some("io-error") => {
            control.execute("cont", &json!({}))?;
            std::thread::sleep(ROOM_TIME);
            if is_full(control)? { Err(full_disk(files)) } else { Ok(true) }
        }
        _ => Ok(false),
    }
}

/// What is said when the developer's disk has no room for the machine's.
fn full_disk(files: &Files) -> Error {
    Error::new("the test machine stopped: this computer's disk is full").hint(format!(
        "`dukovo machine reset` gives back {}. Then start it again.",
        size_in_words(files.disk_size())
    ))
}

/// Whether QEMU stopped the machine because it cannot write its disk.
fn is_full(control: &mut Qmp) -> Result<bool> {
    let status = control.execute("query-status", &json!({}))?;
    Ok(status.get("status").and_then(Value::as_str) == Some("io-error"))
}

/// Why the machine does not answer, if that is this computer's full disk.
#[must_use]
pub fn stopped_for_room(files: &Files) -> Option<Error> {
    let (_, mut control) = alive(files).ok()??;
    is_full(&mut control).ok()?.then(|| full_disk(files))
}

/// Starts QEMU and signs in: from the snapshot, or on a fresh disk by a boot
/// that ends in one.
fn boot(files: &Files, tools: &Tools, asked: &Start, made: &Made, say: Say) -> Result<Client> {
    let uuid = uuid()?;
    let control = control_path(files)?;
    let title = asked.title();
    let args = qemu::args(&Spec {
        title: &title,
        system: &tools.system,
        accel: tools.accel,
        memory: made.memory,
        cpus: made.cpus,
        headless: asked.headless,
        uuid: &uuid,
        code: &tools.firmware.code,
        variables: &files.at("vars.qcow2"),
        disk: &files.disk(),
        setup: &files.at("setup.img"),
        console: &files.at("console.log"),
        qmp: &control,
        restore: files.made().is_some(),
    });
    let mut child = qemu::spawn(&tools.qemu, &args, &files.at("qemu.log"))?;
    let running = Running {
        pid: child.id(),
        port: 0,
        control,
        uuid,
        started: now(),
        ready: false,
        developer_key: asked.developer_key.clone(),
        headless: asked.headless,
        memory: made.memory,
        cpus: made.cpus,
    };
    let started = bring_up(files, tools, asked, made, running, &mut child, say);
    if started.is_err() {
        // It may have ended already.
        let _ = child.kill();
        let _ = child.wait();
        forget_running(files);
    }
    started
}

/// Signs in to the QEMU that `child` just started, and makes it a machine
/// that apps run on.
fn bring_up(
    files: &Files,
    tools: &Tools,
    asked: &Start,
    made: &Made,
    mut running: Running,
    child: &mut Child,
    say: Say,
) -> Result<Client> {
    // Both come first: should this program be ended on the way, the note is
    // what the machine is found by, and the keeper what ends it.
    running.note(files)?;
    if let Some(keeper) = &tools.keeper {
        watch(keeper, &folder_name(&asked.sdk, asked.name.as_deref()))?;
    }
    running.port = forwarded(files, child, &running.control)?;
    running.note(files)?;
    let client = if files.made().is_some() {
        let client = sign_in(files, running.port, BACK_TIME, Some(child))?;
        awake(&client)?;
        client
    } else {
        let client = sign_in(files, running.port, tools.boot_time, Some(child))?;
        wait_for_desktop(&client, tools.boot_time)?;
        add_key(&client, &asked.developer_key)?;
        // The snapshot holds no session.
        drop(client);
        keep_snapshot(files, made, &running.control, say)?;
        sign_in(files, running.port, BACK_TIME, Some(child))?
    };
    running.ready = true;
    running.note(files)?;
    Ok(client)
}

/// Waits until the machine has all that a developer uses. `machine-ready`
/// gives up after two minutes, which a computer that emulates the machine
/// may need more than, so it is asked until `limit` has passed.
fn wait_for_desktop(client: &Client, limit: Duration) -> Result<()> {
    let began = Instant::now();
    loop {
        let said = client.capture(&words(&["machine-ready"]), &[], limit)?;
        // It ends with 1 when something was not there yet.
        if said.code != 1 || began.elapsed() >= limit {
            return expect_success("machine-ready", &said);
        }
        std::thread::sleep(READY_PAUSE);
    }
}

/// Has the machine run the apps signed with the developer key `key`.
fn add_key(client: &Client, key: &str) -> Result<()> {
    let input = format!("{}\n", key.trim_end());
    let add = words(&["bundle", "develop", "--add-key"]);
    let added = client.capture(&add, input.as_bytes(), BACK_TIME)?;
    expect_success("bundle develop --add-key", &added)
}

/// Keeps the snapshot, and what it was made with. Where QEMU can keep none,
/// the machine runs on without.
fn keep_snapshot(files: &Files, made: &Made, control: &Path, say: Say) -> Result<()> {
    let said = Qmp::connect(control)?.monitor(&format!("savevm {}", qemu::SNAPSHOT))?;
    if said.is_empty() {
        return write_json(&files.at("machine.json"), made);
    }
    let why = printable(&said, SAID);
    let text = format!("QEMU keeps no snapshot of the machine, so each start boots it: {why}");
    say.news(Tone::Notice, "note", &text, &[]);
    Ok(())
}

fn expect_success(command: &str, output: &crate::machine::ssh::Output) -> Result<()> {
    if output.code == 0 {
        return Ok(());
    }
    let said: String = String::from_utf8_lossy(&output.err)
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(LOG_SAID)
        .collect();
    Err(Error::new(format!(
        "`{command}` on the test machine failed with {}: {}",
        output.code,
        said.trim()
    )))
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

/// Sets the guest's clock and random numbers, which a snapshot holds old
/// ones of.
fn awake(client: &Client) -> Result<()> {
    let seed = hex(&random::<32>()?);
    let words = words(&["machine-awake", &now().to_string(), &seed]);
    let output = client.capture(&words, &[], BACK_TIME)?;
    expect_success("machine-awake", &output)
}

/// Sets the guest's clock again if the machine was used last so long ago that
/// this computer may have slept since.
///
/// # Errors
///
/// If the machine does not answer.
pub fn keep_time(files: &Files, client: &Client) -> Result<()> {
    if files.idle_for() >= CLOCK_TIME {
        awake(client)?;
        files.used();
    }
    Ok(())
}

/// A disk over the image, variables of the firmware, the setup disk and the
/// keys, in place of what there was.
fn fresh_disk(files: &Files, tools: &Tools, asked: &Start) -> Result<()> {
    discard(files)?;
    let mut create = Command::new(&tools.image_tool);
    create.args(["create", "-f", "qcow2", "-F", "qcow2", "-b"]).arg(&asked.image).arg(files.disk());
    run_tool(create)?;
    let mut convert = Command::new(&tools.image_tool);
    convert
        .args(["convert", "-f", "raw", "-O", "qcow2"])
        .arg(&tools.firmware.variables)
        .arg(files.at("vars.qcow2"));
    run_tool(convert)?;
    let key = key_of(files)?;
    let mut setup = key
        .public_key()
        .to_openssh()
        .context(|| "writing the test machine's key".to_string())?
        .into_bytes();
    setup.push(b'\n');
    setup.resize(SETUP_SIZE, 0);
    let path = files.at("setup.img");
    fs::write(&path, setup).context(|| format!("writing {}", path.display()))
}

fn run_tool(mut command: Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let said = command.output().context(|| format!("running {program}"))?;
    if said.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&said.stderr);
    Err(Error::new(format!("{program} failed: {}", why.trim())))
}

/// The key that signs in to this machine, made at its first start and kept.
fn key_of(files: &Files) -> Result<PrivateKey> {
    let path = files.at("id_ed25519");
    let reading = || format!("reading {}", path.display());
    match fs::read(&path) {
        Ok(text) => return PrivateKey::from_openssh(&text).context(reading),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).context(reading),
    }
    let writing = || format!("writing {}", path.display());
    let pair = KeypairData::Ed25519(Ed25519Keypair::from_seed(&random::<32>()?));
    let key = PrivateKey::new(pair, "dukovo test machine").context(writing)?;
    let text = key.to_openssh(LineEnding::LF).context(writing)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&path).context(writing)?;
    file.write_all(text.as_bytes()).context(writing)?;
    Ok(key)
}

/// The socket QEMU's control is to listen on.
fn control_path(files: &Files) -> Result<PathBuf> {
    let path = files.at("q");
    if path.as_os_str().len() > SOCKET_PATH_MAX {
        return Err(Error::new(format!("{} is too long a path for a socket", path.display()))
            .hint("Set DUKOVO_HOME to a folder with a shorter path."));
    }
    // A socket a killed QEMU left is in the way of the new one.
    let _ = fs::remove_file(&path);
    Ok(path)
}

/// A port of 127.0.0.1 that nothing listens on.
fn free_port() -> Result<u16> {
    let finding = || "finding a free port".to_string();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context(finding)?;
    Ok(listener.local_addr().context(finding)?.port())
}

/// Waits for QEMU's control and forwards a port to the machine's SSH, which
/// it gives. A port that is taken is changed.
fn forwarded(files: &Files, child: &mut Child, control: &Path) -> Result<u16> {
    let began = Instant::now();
    let mut control = loop {
        if let Some(status) = child.try_wait().context(|| "waiting for QEMU".to_string())? {
            return Err(ended(files, &status.to_string()));
        }
        match Qmp::connect(control) {
            Ok(control) => break control,
            Err(why) if began.elapsed() > CONTROL_TIME => return Err(why),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let mut said = String::new();
    for _ in 0..PORTS_TRIED {
        let port = free_port()?;
        said = control.monitor(&qemu::forward(port))?;
        if said.is_empty() {
            return Ok(port);
        }
    }
    Err(Error::new(format!("no port can be forwarded to the test machine: {said}")))
}

/// Why QEMU ended, from what it wrote.
fn ended(files: &Files, status: &str) -> Error {
    let log = fs::read(files.at("qemu.log")).unwrap_or_default();
    let from = log.len().saturating_sub(LOG_SAID);
    let said: String = String::from_utf8_lossy(&log[from..])
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    Error::new(format!("QEMU ended ({status}): {}", said.trim()))
}

/// Signs in to the machine on `port`, waiting up to `limit` for SSH to
/// answer while `child` runs.
fn sign_in(
    files: &Files,
    port: u16,
    limit: Duration,
    mut child: Option<&mut Child>,
) -> Result<Client> {
    let target = Target { user: PERSON.to_string(), host: "127.0.0.1".to_string(), port };
    let login = Login::key(files.at("id_ed25519"));
    let host_key = HostKey::Kept(files.at("host_key.pub"));
    let began = Instant::now();
    loop {
        let answer = Duration::from_secs(5);
        match Client::connect(&target, &login, &host_key, &Nobody, answer) {
            Ok(client) => return Ok(client),
            Err(Unreached { error, silent: false }) => return Err(error),
            Err(Unreached { error, .. }) if began.elapsed() > limit => {
                return Err(Error::new(format!(
                    "the test machine does not answer after {} s: {error}",
                    limit.as_secs()
                ))
                .hint(format!(
                    "{} says what it did. `dukovo machine stop` ends it, and the next start takes \
                     it up as it was made.",
                    files.at("console.log").display()
                )));
            }
            Err(_) => {}
        }
        if let Some(child) = child.as_deref_mut()
            && let Some(status) = child.try_wait().context(|| "waiting for QEMU".to_string())?
        {
            return Err(ended(files, &status.to_string()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Ends the machine's QEMU, if it runs. Whether it did.
///
/// # Errors
///
/// If it does not end.
pub fn stop(files: &Files) -> Result<bool> {
    if !files.folder.is_dir() {
        return Ok(false);
    }
    let _lock = files.lock()?;
    stop_locked(files)
}

fn stop_locked(files: &Files) -> Result<bool> {
    let Some((running, control)) = alive(files)? else {
        forget_running(files);
        return Ok(false);
    };
    quit(files, &running, control)?;
    Ok(true)
}

/// Ends the QEMU of `running` and waits until its control is gone.
fn quit(files: &Files, running: &Running, mut control: Qmp) -> Result<()> {
    // QEMU may be gone before it answers. Whether it ended is seen below.
    let _ = control.execute("quit", &json!({}));
    drop(control);
    let began = Instant::now();
    while Qmp::listens(&running.control) {
        if began.elapsed() > Duration::from_secs(10) {
            return Err(Error::new(format!(
                "the test machine does not end: QEMU is process {}",
                running.pid
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    forget_running(files);
    Ok(())
}

fn forget_running(files: &Files) {
    // Neither may be there.
    let _ = fs::remove_file(files.at("running.json"));
    let _ = fs::remove_file(files.at("q"));
}

/// Removes the disk, the snapshot and what goes with them.
fn discard(files: &Files) -> Result<()> {
    for name in ["machine.json", "disk.qcow2", "vars.qcow2", "host_key.pub", "setup.img"] {
        let path = files.at(name);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).context(|| format!("removing {}", path.display())),
        }
    }
    Ok(())
}

/// Stops the machine and throws away its disk, so that the next start boots
/// the image anew. Gives how many bytes that freed.
///
/// # Errors
///
/// If it cannot be stopped or removed.
pub fn reset(files: &Files) -> Result<u64> {
    if !files.folder.is_dir() {
        return Ok(0);
    }
    let _lock = files.lock()?;
    stop_locked(files)?;
    let freed = files.disk_size();
    discard(files)?;
    Ok(freed)
}

/// Stops the machine and removes its folder. Gives how many bytes that
/// freed.
///
/// # Errors
///
/// If it cannot be stopped or removed.
pub fn remove(files: &Files) -> Result<u64> {
    stop(files)?;
    let freed = files.size();
    let folder = &files.folder;
    fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    Ok(freed)
}

/// Watches the machine, looking every `every`, and ends it if whoever
/// started it is gone before it was ready, or once nothing has used it for
/// `idle`. One that does not answer is asked again at each look, as nothing
/// else would end it. Returns when that machine runs no more, or has a window,
/// which a person closes.
///
/// # Errors
///
/// If its folder cannot be read.
pub fn keep(files: &Files, idle: Duration, every: Duration) -> Result<()> {
    let Some(watched) = files.running() else { return Ok(()) };
    loop {
        std::thread::sleep(every);
        // Both are only tried: whoever starts it holds them in turn.
        let in_use = files.try_lock("inuse")?;
        let lock = files.try_lock("lock")?;
        let running = files.running().filter(|running| running.uuid == watched.uuid);
        let Some(running) = running else { return Ok(()) };
        if running.ready && !running.headless {
            return Ok(());
        }
        let left = in_use.is_some() && lock.is_some();
        let ends = left && (!running.ready || files.idle_for() >= idle);
        // This fails only while its QEMU is there: of one that is gone the
        // note is removed.
        if ends && stop_locked(files).is_ok() {
            return Ok(());
        }
    }
}

/// Where the guest's screen is written as a PNG.
///
/// # Errors
///
/// If the machine does not run or cannot write it.
pub fn screen(files: &Files, to: &Path) -> Result<()> {
    let idle =
        || Error::new("the test machine is not running").hint("`dukovo machine start` starts it.");
    // A machine that was never started has no folder to lock.
    if !files.folder.is_dir() {
        return Err(idle());
    }
    let _lock = files.lock()?;
    let Some((_, mut control)) = alive(files)? else {
        return Err(idle());
    };
    let arguments = json!({ "filename": to.display().to_string(), "format": "png" });
    control.execute("screendump", &arguments)?;
    files.used();
    Ok(())
}

/// What the machine does, without waiting for whoever starts or stops it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It runs.
    Running,
    /// It does not.
    Stopped,
    /// Somebody is starting, stopping or resetting it.
    Busy,
}

/// The state of the machine of `files`.
#[must_use]
pub fn state(files: &Files) -> State {
    let Ok(lock) = files.lock_file("lock") else { return State::Stopped };
    for _ in 0..LOCK_LOOKS {
        match lock.try_lock() {
            // One that does not answer runs as well.
            Ok(()) if !matches!(alive(files), Ok(None)) => return State::Running,
            Ok(()) | Err(TryLockError::Error(_)) => return State::Stopped,
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_PAUSE),
        }
    }
    State::Busy
}

/// Random bytes as a UUID's text.
fn uuid() -> Result<String> {
    let text = hex(&random::<16>()?);
    let parts = [&text[..8], &text[8..12], &text[12..16], &text[16..20], &text[20..]];
    Ok(parts.join("-"))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes `value` to `path` whole, by way of a file beside it.
fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let text =
        serde_json::to_vec_pretty(value).context(|| format!("writing {}", path.display()))?;
    outside::replace(path, &text)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::machine::testing::{FakeQemu, Folder};
    use crate::say::{Form, hold};

    const KEY: &str = "untrusted comment: laptop\nRWKEY\n";

    struct Setting {
        folder: Folder,
        fake: FakeQemu,
        files: Files,
        tools: Tools,
    }

    fn setting(name: &str) -> Setting {
        let folder = Folder::new(name);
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
            display: false,
            keeper: Some(path("keeper")),
            boot_time: Duration::from_secs(30),
        };
        let files = Files { folder: path("m") };
        Setting { folder, fake, files, tools }
    }

    impl Setting {
        fn asked(&self) -> Start {
            Start {
                sdk: "1.1".into(),
                name: None,
                image: self.folder.path().join("image"),
                headless: true,
                memory: None,
                cpus: None,
                developer_key: KEY.into(),
            }
        }

        fn start(&self, asked: &Start) -> Result<Client> {
            start(&self.files, &self.tools, asked, Say::new(Form::Quiet, true))
        }

        /// The guest's commands, with the clock and seed of `machine-awake`
        /// taken out.
        fn guest(&self) -> Vec<String> {
            self.fake
                .lines("guest.log")
                .into_iter()
                .map(|line| match line.split_once(' ') {
                    Some(("machine-awake", rest)) => {
                        let (seconds, seed) = rest.split_once(' ').unwrap();
                        assert!(now() - seconds.parse::<u64>().unwrap() < 600);
                        assert_eq!(seed.len(), 64);
                        "machine-awake".to_string()
                    }
                    _ => line,
                })
                .collect()
        }
    }

    impl Drop for Setting {
        fn drop(&mut self) {
            // Ends the fake QEMU.
            let _ = stop(&self.files);
        }
    }

    #[test]
    fn a_first_start_boots_and_keeps_a_snapshot_that_later_starts_take_up() {
        let s = setting("first");
        s.start(&s.asked()).unwrap();
        assert_eq!(
            s.guest(),
            ["machine-ready", "bundle develop --add-key <untrusted comment: laptop\\nRWKEY\\n"]
        );
        let images = s.fake.lines("images");
        assert!(images[0].starts_with("create -f qcow2 -F qcow2 -b"), "{images:?}");
        assert!(images[0].ends_with("disk.qcow2"));
        assert!(images[1].starts_with("convert -f raw -O qcow2"), "{images:?}");
        assert!(!s.fake.args(0).contains(&"-loadvm".into()));
        assert!(s.fake.lines("qmp.log").contains(&"human-monitor-command savevm ready".into()));
        assert!(s.files.made().is_some());
        let running = s.files.running().unwrap();
        assert!(running.headless && running.ready);
        let setup = fs::read(s.files.folder.join("setup.img")).unwrap();
        assert!(setup.starts_with(b"ssh-ed25519 ") && setup.len() == SETUP_SIZE);
        // The keeper is its own process and writes in its own time.
        for _ in 0..100 {
            if !s.fake.lines("kept").is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(s.fake.lines("kept"), ["machine keep 1.1"]);

        // One that runs is taken as it is, with its clock set.
        s.start(&s.asked()).unwrap();
        assert_eq!(s.fake.lines("starts").len(), 1);
        assert_eq!(s.guest().last().unwrap(), "machine-awake");

        let key = fs::read(s.files.folder.join("id_ed25519")).unwrap();
        assert!(stop(&s.files).unwrap());
        assert!(s.files.running().is_none() && !stop(&s.files).unwrap());
        s.start(&s.asked()).unwrap();
        assert!(s.fake.args(1).windows(2).any(|pair| pair == ["-loadvm", "ready"]));
        assert_eq!(s.guest()[3..], ["machine-awake"], "nothing runs before the clock is set");
        assert_eq!(fs::read(s.files.folder.join("id_ed25519")).unwrap(), key);
    }

    #[test]
    fn a_paused_machine_is_woken_and_another_memory_asked_of_it_refused() {
        let s = setting("paused");
        s.start(&s.asked()).unwrap();
        s.fake.put("status", "paused");
        s.start(&s.asked()).unwrap();
        assert!(s.fake.lines("qmp.log").contains(&"cont ".into()));
        let other = Start { memory: Some(2048), ..s.asked() };
        let error = s.start(&other).err().unwrap();
        assert!(error.message.contains("runs already, with 4096 MB"), "{error}");
        stop(&s.files).unwrap();
        s.start(&other).unwrap();
        assert!(!s.fake.args(1).contains(&"-loadvm".into()), "the snapshot is made again");
        assert_eq!(s.files.made().unwrap().memory, 2048);
    }

    #[test]
    fn a_taken_port_is_changed_and_a_snapshot_that_does_not_load_made_again() {
        let s = setting("port");
        s.fake.put("port-taken", "");
        s.start(&s.asked()).unwrap();
        let added = s.fake.lines("qmp.log");
        let added: Vec<_> = added.iter().filter(|line| line.contains("hostfwd_add")).collect();
        assert_eq!(added.len(), 2);
        assert_ne!(added[0], added[1]);
        stop(&s.files).unwrap();
        s.fake.put("bad-snapshot", "");
        s.start(&s.asked()).unwrap();
        assert_eq!(s.fake.lines("starts").len(), 3);
        assert!(!s.fake.args(2).contains(&"-loadvm".into()));
    }

    #[test]
    fn a_note_of_a_machine_that_is_gone_or_another_is_not_believed() {
        let s = setting("stale");
        s.start(&s.asked()).unwrap();
        let mut running = s.files.running().unwrap();
        let real = running.clone();
        running.uuid = "someone-else".into();
        write_json(&s.files.folder.join("running.json"), &running).unwrap();
        assert_eq!(state(&s.files), State::Stopped, "what answers there is not ours");
        write_json(&s.files.folder.join("running.json"), &real).unwrap();
        assert_eq!(state(&s.files), State::Running);
        let lock = s.files.lock().unwrap();
        assert_eq!(state(&s.files), State::Busy);
        drop(lock);
        stop(&s.files).unwrap();
        write_json(&s.files.folder.join("running.json"), &real).unwrap();
        assert_eq!(state(&s.files), State::Stopped, "nothing listens there");
        s.start(&s.asked()).unwrap();
        assert_ne!(s.files.running().unwrap().uuid, real.uuid);
    }

    #[test]
    fn a_machine_that_does_not_answer_is_not_forgotten() {
        let s = setting("silent");
        s.start(&s.asked()).unwrap();
        let real = s.files.running().unwrap();
        // It takes connections and says nothing, as a QEMU that is held.
        let silent = s.folder.path().join("silent");
        let _listener = std::os::unix::net::UnixListener::bind(&silent).unwrap();
        Running { control: silent, ..real.clone() }.note(&s.files).unwrap();
        for ended in [stop(&s.files).map(drop), s.start(&s.asked()).map(drop)] {
            let error = ended.unwrap_err();
            assert!(error.message.contains(&format!("process {}", real.pid)), "{error}");
            assert_eq!(s.files.running().unwrap().uuid, real.uuid);
        }
        assert_eq!(state(&s.files), State::Running);
        real.note(&s.files).unwrap();
        assert!(stop(&s.files).unwrap(), "it answers again");
    }

    #[test]
    fn a_start_says_that_it_waits_for_another() {
        let s = setting("waits");
        s.files.make().unwrap();
        let lock = s.files.lock().unwrap();
        let other = std::thread::spawn(move || {
            std::thread::sleep(LOCK_PAUSE * 20);
            drop(lock);
        });
        let (client, said) =
            hold(|| start(&s.files, &s.tools, &s.asked(), Say::uncolored(Form::Lines)).map(drop));
        client.unwrap();
        other.join().unwrap();
        assert!(
            said[0].contains("another `dukovo` that starts or stops the test machine"),
            "{said:?}"
        );
    }

    #[test]
    fn a_machine_that_was_not_used_for_a_while_has_its_clock_set_again() {
        let s = setting("clock");
        let client = s.start(&s.asked()).unwrap();
        let set = || s.guest().iter().filter(|line| *line == "machine-awake").count();
        keep_time(&s.files, &client).unwrap();
        assert_eq!(set(), 0, "it was set as the machine started");
        fs::write(s.files.at("used"), (now() - CLOCK_TIME.as_secs()).to_string()).unwrap();
        keep_time(&s.files, &client).unwrap();
        keep_time(&s.files, &client).unwrap();
        assert_eq!(set(), 1);
    }

    #[test]
    fn a_full_disk_is_said_with_what_reset_gives_back() {
        let s = setting("full");
        s.start(&s.asked()).unwrap();
        fs::write(s.files.disk(), vec![0; 5000]).unwrap();
        s.fake.put("status", "io-error");
        s.fake.put("still-full", "");
        let error = s.start(&s.asked()).err().unwrap();
        assert!(error.message.contains("disk is full"), "{error}");
        assert!(error.hint.unwrap().contains("gives back 5 KB"));
        assert!(stopped_for_room(&s.files).is_some());
        fs::remove_file(s.folder.path().join("still-full")).unwrap();
        s.start(&s.asked()).expect("it goes on once there is room");
    }

    #[test]
    fn a_qemu_that_keeps_no_snapshot_runs_the_machine_and_boots_it_each_time() {
        let s = setting("none");
        s.fake.put("no-snapshot", "");
        let (client, said) =
            hold(|| start(&s.files, &s.tools, &s.asked(), Say::uncolored(Form::Lines)).map(drop));
        client.unwrap();
        let said = said.join("\n");
        assert!(said.contains("each start boots it: Error: State blocked"), "{said}");
        assert!(s.files.made().is_none() && s.files.running().unwrap().ready);
        s.start(&s.asked()).unwrap();
        assert_eq!(s.fake.lines("starts").len(), 1, "it is taken as it runs");
        stop(&s.files).unwrap();
        s.start(&s.asked()).unwrap();
        assert!(!s.fake.args(1).contains(&"-loadvm".into()));
    }

    #[test]
    fn a_machine_that_is_half_made_is_made_anew() {
        let s = setting("half");
        s.start(&s.asked()).unwrap();
        // As Ctrl+C before the snapshot leaves it.
        let half = Running { ready: false, port: 0, ..s.files.running().unwrap() };
        half.note(&s.files).unwrap();
        fs::remove_file(s.files.at("machine.json")).unwrap();
        s.start(&s.asked()).unwrap();
        assert_eq!(s.fake.lines("starts").len(), 2);
        assert!(!s.fake.args(1).contains(&"-loadvm".into()));
        let made = s.files.running().unwrap();
        assert!(made.ready && made.uuid != half.uuid);
    }

    #[test]
    fn a_machine_whose_starter_is_gone_is_ended_window_or_not() {
        let s = setting("gone");
        s.start(&s.asked()).unwrap();
        let ready = Running { headless: false, ..s.files.running().unwrap() };
        ready.note(&s.files).unwrap();
        keep(&s.files, Duration::ZERO, Duration::from_millis(1)).unwrap();
        assert_eq!(state(&s.files), State::Running, "a person closes a window");
        Running { ready: false, ..ready }.note(&s.files).unwrap();
        // Whoever starts it holds the lock.
        let starting = s.files.lock().unwrap();
        let files = s.files.clone();
        let keeper = std::thread::spawn(move || {
            keep(&files, IDLE, Duration::from_millis(20)).unwrap();
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(!keeper.is_finished() && s.files.running().is_some());
        drop(starting);
        keeper.join().unwrap();
        assert_eq!(state(&s.files), State::Stopped);
    }

    #[test]
    fn a_keeper_asks_a_machine_that_does_not_answer_again() {
        let s = setting("asks");
        s.start(&s.asked()).unwrap();
        let real = s.files.running().unwrap();
        let silent = s.folder.path().join("silent");
        let listener = std::os::unix::net::UnixListener::bind(&silent).unwrap();
        Running { control: silent, ..real.clone() }.note(&s.files).unwrap();
        let files = s.files.clone();
        let keeper = std::thread::spawn(move || {
            keep(&files, Duration::ZERO, LOCK_PAUSE * 10).unwrap();
        });
        // It asks, and is given no answer.
        let (asked, _) = listener.accept().unwrap();
        let lock = loop {
            assert!(!keeper.is_finished(), "it gave up");
            if let Some(lock) = s.files.try_lock("lock").unwrap() {
                break lock;
            }
            std::thread::sleep(LOCK_PAUSE);
        };
        real.note(&s.files).unwrap();
        drop((asked, listener, lock));
        keeper.join().unwrap();
        assert_eq!(state(&s.files), State::Stopped);
        assert!(s.fake.lines("qmp.log").contains(&"quit ".into()));
    }

    #[test]
    fn a_computer_that_changes_its_name_keeps_the_snapshot() {
        let s = setting("renamed");
        s.start(&s.asked()).unwrap();
        stop(&s.files).unwrap();
        let renamed = KEY.replace("laptop", "desk");
        s.start(&Start { developer_key: renamed, ..s.asked() }).unwrap();
        assert!(s.fake.args(1).contains(&"-loadvm".into()));
        stop(&s.files).unwrap();
        let other = "untrusted comment: laptop\nRWOTHER\n".to_string();
        s.start(&Start { developer_key: other, ..s.asked() }).unwrap();
        assert!(!s.fake.args(2).contains(&"-loadvm".into()), "another key is another machine");
    }

    #[test]
    fn a_machine_that_runs_takes_a_developer_key_made_since() {
        let s = setting("key");
        s.start(&s.asked()).unwrap();
        let other = Start { developer_key: "RWOTHER\n".into(), ..s.asked() };
        s.start(&other).unwrap();
        s.start(&other).unwrap();
        assert_eq!(s.fake.lines("starts").len(), 1);
        let guest = s.guest();
        assert_eq!(guest[2..4], ["machine-awake", "bundle develop --add-key <RWOTHER\\n"]);
        assert_eq!(guest[4..], ["machine-awake"], "it is given once");
    }

    #[test]
    fn a_machine_without_a_window_is_ended_for_a_start_that_shows_one() {
        let mut s = setting("window");
        s.start(&s.asked()).unwrap();
        let window = Start { headless: false, ..s.asked() };
        end_without_window(&s.files, &s.tools, &window).unwrap();
        assert_eq!(state(&s.files), State::Running, "there is no display to show it on");
        s.tools.display = true;
        end_without_window(&s.files, &s.tools, &s.asked()).unwrap();
        let in_use = s.files.hold().unwrap();
        end_without_window(&s.files, &s.tools, &window).unwrap();
        assert_eq!(state(&s.files), State::Running, "somebody uses it");
        drop(in_use);
        end_without_window(&s.files, &s.tools, &window).unwrap();
        assert_eq!(state(&s.files), State::Stopped);
        s.start(&window).unwrap();
        end_without_window(&s.files, &s.tools, &window).unwrap();
        assert_eq!(state(&s.files), State::Running, "it has its window");
    }

    #[test]
    fn a_guest_that_does_not_get_ready_leaves_no_qemu_behind() {
        let mut s = setting("ready");
        s.tools.boot_time = Duration::from_secs(3);
        s.fake.put("no-ready", "");
        let error = s.start(&s.asked()).err().unwrap();
        assert!(error.message.contains("machine-ready"), "{error}");
        assert!(error.message.contains("no desktop"), "{error}");
        assert!(s.guest().len() > 1, "it is asked again until the time is over");
        assert!(s.files.running().is_none() && s.files.made().is_none());
    }

    #[test]
    fn a_qemu_that_ends_says_why() {
        let s = setting("ends");
        crate::machine::testing::script(&s.tools.qemu, "echo 'no such device' >&2\nexit 1\n");
        let error = s.start(&s.asked()).err().unwrap();
        assert!(error.message.contains("no such device"), "{error}");
    }

    #[test]
    fn reset_throws_the_disk_and_snapshot_away_and_remove_the_folder() {
        let s = setting("reset");
        s.start(&s.asked()).unwrap();
        fs::write(s.files.disk(), vec![0; 3000]).unwrap();
        assert_eq!(reset(&s.files).unwrap(), 3000);
        assert!(!s.files.disk().exists() && s.files.made().is_none());
        assert!(s.files.folder.join("id_ed25519").is_file(), "the key stays");
        s.start(&s.asked()).unwrap();
        assert!(!s.fake.args(1).contains(&"-loadvm".into()));
        assert!(remove(&s.files).unwrap() > 0);
        assert!(!s.files.folder.exists());
        assert_eq!(reset(&s.files).unwrap(), 0);
    }

    #[test]
    fn a_window_needs_a_display_only_when_qemu_is_started() {
        let s = setting("display");
        let window = Start { headless: false, ..s.asked() };
        let error = s.start(&window).err().unwrap();
        assert!(error.hint.unwrap().contains("--headless"));
        s.start(&s.asked()).unwrap();
        s.start(&window).unwrap();
    }

    #[test]
    fn a_picture_is_written_of_a_machine_that_runs() {
        let s = setting("screen");
        let never = screen(&s.files, &s.folder.path().join("never.png")).unwrap_err();
        assert!(never.hint.unwrap().contains("machine start"));
        let to = s.folder.path().join("shot.png");
        s.start(&s.asked()).unwrap();
        screen(&s.files, &to).unwrap();
        assert!(to.is_file());
        stop(&s.files).unwrap();
        assert!(screen(&s.files, &to).unwrap_err().hint.unwrap().contains("machine start"));
    }

    #[test]
    fn an_idle_machine_is_ended_and_one_in_use_is_not() {
        let s = setting("idle");
        s.start(&s.asked()).unwrap();
        let in_use = s.files.hold().unwrap();
        let files = s.files.clone();
        let keeper = std::thread::spawn(move || {
            keep(&files, Duration::ZERO, Duration::from_millis(20)).unwrap();
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(!keeper.is_finished() && state(&s.files) == State::Running);
        drop(in_use);
        keeper.join().unwrap();
        assert_eq!(state(&s.files), State::Stopped);
        // A keeper of a machine that runs no more has nothing to do.
        keep(&s.files, Duration::ZERO, Duration::from_millis(1)).unwrap();
    }
}
