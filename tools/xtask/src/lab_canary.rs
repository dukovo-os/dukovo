// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob lab canary NAME`: makes a real lab machine a canary of the beta
//! channel (ADR 0533), from the release the update server serves there.
//!
//! A canary is installed from the release's signed install stick in a
//! virtual machine, because the machine itself has no keyboard, screen or
//! disk that the lab can reach before it runs Dukovo, and it is enrolled
//! there, because `sysupdate canary enrol` prints the key that the update
//! server's list needs and the key stays on the disk. The disk is then
//! written to the machine by the lab's net-booted writer, as a lab image
//! is, and the machine starts from it.
//!
//! The steps: dukovo-lab updated to the newest; the release beta serves,
//! its images checked as a tester checks them; QEMU installs the stick
//! onto a blank disk, driven over the serial port (the stick's serial
//! console entry, then root's shell in the live system, where
//! `dukovo-install --answers` reads answers typed in); QEMU boots the disk
//! alone, where the `lab` account signs in and runs `sysupdate channel
//! beta` and `sysupdate canary enrol`; the machine's file in dukovo-lab's
//! configuration gets `role = "canary"`; the canary goes on the update
//! server's list with its key, as `ob release canary add` puts it there,
//! because the server refuses a report from a key that is not listed; a
//! `dukovo-lab run --canary` of `updates/canary-start` writes the disk and
//! waits until the machine's sign-in shows on its serial console; and the
//! update server is asked until it has the canary's first report. The one
//! line on the standard output says it is done; everything else goes to
//! the standard error.
//!
//! When it stops in a VM, `out/lab-canary/NAME` holds `boot-install.log`
//! and `boot-enrol.log`, the serial port's bytes. When it stops at the
//! write, the run's bundle is the newest in `dukovo-lab runs`.

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::Digest as _;

use crate::config::{Firmware, Media};
use crate::process::{self, step};
use crate::qemu::{self, Machine, Serial};
use crate::test::{QEMU_EXIT_POWER_OFF, Vm};
use crate::{Context as _, Ctx, Error, Result, account, bail, lab, lab_net, release_publish};
use crate::{catalog_pr, identity, release, release_status};

/// The blank disk's size, in bytes: 8 GiB, which the guided layout fills
/// with the root.
const DISK_BYTES: u64 = 8 << 30;

/// The size of an empty install stick, in bytes: the firmware finds
/// nothing to start on it and goes on to the disk.
const NO_STICK_BYTES: u64 = 1 << 20;

/// Where the live system's shell keeps the answers it is typed.
const ANSWERS_FILE: &str = "/tmp/answers.json";

/// How many characters of the answers one typed line holds, so that a
/// line fits the serial terminal's width and the shell's line.
const CHUNK: usize = 60;

/// The serial terminal the installer's screens are read on, as the boot
/// test `install-serial` has it, and the one the installed system's shell
/// is read on: wide enough that the line `sysupdate canary enrol` prints does not wrap.
const INSTALL_TERMINAL: (usize, usize) = (100, 30);
const SHELL_TERMINAL: (usize, usize) = (200, 30);

/// How long the virtual machines may run in all.
const INSTALL_SECONDS: u64 = 45 * 60;
const ENROL_SECONDS: u64 = 20 * 60;

/// How long each wait may take, in seconds.
const MENU_SECONDS: u64 = 120;
const BOOT_SECONDS: u64 = 180;
const COPY_SECONDS: u64 = 1200;
const SIGN_IN_SECONDS: u64 = 240;
const ANSWER_SECONDS: u64 = 60;

/// The line the kernel prints once the first serial port is a terminal,
/// before any program opens it: the boot manager and the firmware are done
/// with the port then, and a terminal at its far end may answer the system.
const LINE_MADE: &str = "is the terminal /devices/ttyS0, at 115200 baud";

/// The keys a terminal sends, as the boot manager's menu and the installer
/// read them.
const ENTER: &str = "\r";
const UP: &str = "\x1b[A";
const DOWN: &str = "\x1b[B";

/// How many entries the stick's menu has at most: a Down that does not
/// reach the serial console entry in that many is a menu this does not know.
const MENU_ENTRIES: usize = 10;

/// What `ob lab canary` is given: the canary's name and the two options
/// of dukovo-lab that it passes on.
#[derive(Debug, PartialEq, Eq)]
struct Words {
    name: String,
    config: Option<String>,
    store: Option<String>,
}

/// `ob lab canary NAME [--config DIR] [--store DIR]`, as the words after
/// `ob lab`. `password_file` is `--lab-password`, which names the lab
/// password's file instead of the one in dukovo-lab's configuration.
pub fn command(ctx: &Ctx, words: &[String], password_file: Option<&str>) -> Result<()> {
    let words = read_words(words)?;
    let name = words.name.as_str();
    check_name(name)?;
    qemu::require_qemu()?;
    if !qemu::load_kvm(ctx)? {
        return Err(Error::new(
            "a canary is installed in a virtual machine, which takes hours without KVM, and \
             /dev/kvm is not usable here",
        )
        .hint(qemu::kvm_fix()));
    }
    // The write at the end needs the newest dukovo-lab, and it comes after
    // a long install, so an update that fails stops it here.
    lab::update_tool(ctx, false)?;
    let tool = lab::find_tool()?;
    let config = lab::config_dir(words.config.as_deref())?;
    let file = machine_file(&machines_json(ctx, &tool, &config)?, name)?;
    let password_path = password_file.map_or_else(|| config.join(lab::PASSWORD), PathBuf::from);
    let password = lab::read_password(&password_path)
        .map_err(|err| err.hint("`dukovo-lab key` makes the lab password"))?;
    let password = String::from_utf8(password)
        .map_err(|_| Error::new(format!("{} is not text", password_path.display())))?;

    let work = ctx.out.join("lab-canary").join(name);
    process::create_dir(&work)?;
    let (version, stick) = release_stick(ctx)?;
    let disk = work.join("disk.img");
    File::create(&disk)
        .and_then(|file| file.set_len(DISK_BYTES))
        .context(|| format!("making {}", disk.display()))?;

    let hash = account::hash_password(password.as_bytes())?;
    let answers = answers_json(name, &hash);
    let vms = Vms { stick: &stick, disk: &disk, work: &work, name };
    step(&format!("Installing Dukovo {version} onto {} in QEMU", ctx.display(&disk)));
    install(ctx, &vms, &version, &answers)?;
    step("Starting the installed system in QEMU, to make it a canary");
    let key = enrol(ctx, &vms, &password)?;

    step(&format!("Making {name} a canary in {}", file.display()));
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    let canary = make_canary(&text);
    if canary != text {
        write_atomically(&file, &canary)?;
    }
    lab_net::set_up(ctx, &tool, &config)?;

    // Listed last before the write, so that nothing earlier that stops
    // leaves the server waiting for a canary that is not running.
    step(&format!("Putting {name} on the update server's list of canaries"));
    if release::list_canary(ctx, name, &key)? {
        eprintln!("    note: {name} was listed with the key of an earlier install, now replaced");
    }
    step(&format!("Writing the canary's disk to {name} through the lab"));
    write_to_machine(ctx, &tool, &config, &words, &disk)?;
    wait_for_report(ctx, name)?;
    println!("{name} is a canary of the beta channel, and has reported to the update server");
    Ok(())
}

/// How long the canary's first report may take once its system shows its
/// sign-in: updated checks for updates ten minutes after the system
/// starts, and the report follows that check.
const REPORT_SECONDS: u64 = 30 * 60;

/// How often the update server is asked for the canary's standing.
const REPORT_EVERY: Duration = Duration::from_secs(30);

/// What a canary's standing on the update server says of its first report.
#[derive(Debug, PartialEq, Eq)]
enum FirstReport {
    /// None since it was listed.
    Waiting,
    /// One, and the canary is green.
    Green,
    /// One, and the canary is not green, for these reasons.
    NotGreen(Vec<String>),
}

/// What `standing`, as [`release::canary_standing`] reads it, says of the
/// canary's first report: one made after it was listed, since a report
/// the server kept from an earlier listing does not count.
fn first_report(standing: &Value) -> FirstReport {
    let added = standing["added"].as_i64().unwrap_or(i64::MAX);
    if standing["reported"].as_i64().is_none_or(|at| at < added) {
        return FirstReport::Waiting;
    }
    if standing["green"] == true {
        return FirstReport::Green;
    }
    let reasons = standing["reasons"].as_array().map_or_else(Vec::new, |reasons| {
        reasons.iter().filter_map(Value::as_str).map(String::from).collect()
    });
    FirstReport::NotGreen(reasons)
}

/// Waits until the update server has canary `name`'s first report, and
/// counts it green. The update server is asked, not the machine: once
/// a sign-in holds a serial port, the system's log does not go out on it,
/// so the report's line never reaches the lab. A read that fails is tried
/// again until the time is up.
fn wait_for_report(ctx: &Ctx, name: &str) -> Result<()> {
    step(&format!(
        "Waiting for {name}'s first report to the update server, about ten minutes after it \
         starts"
    ));
    let start = Instant::now();
    let mut minutes_said = 0;
    loop {
        let last_error = match release::canary_standing(ctx, name) {
            Ok(Some(standing)) => match first_report(&standing) {
                FirstReport::Green => return Ok(()),
                FirstReport::NotGreen(reasons) => {
                    return Err(Error::new(format!(
                        "{name} has reported, but the update server does not count it green: {}",
                        reasons.join("; ")
                    ))
                    .hint(
                        "while it is not green it holds the waves: Dukovo Ops' Canaries page \
                         shows it, and its serial console's sign-in, as lab, has \
                         `log dukovo-canary-report`",
                    ));
                }
                FirstReport::Waiting => None,
            },
            Ok(None) => bail!("{name} is no longer on the update server's list of canaries"),
            Err(err) => Some(err.to_string()),
        };
        let minutes = start.elapsed().as_secs() / 60;
        if minutes * 60 >= REPORT_SECONDS {
            let read = last_error.map_or_else(String::new, |err| format!("; its last read: {err}"));
            return Err(Error::new(format!(
                "{name} started, but the update server has no report from it after {minutes} \
                 minutes{read}"
            ))
            .hint(
                "a canary reaches the update server through this PC: `systemctl status \
                 dukovo-lab-canaries`; its serial console's sign-in, as lab, has \
                 `log dukovo-canary-report`",
            ));
        }
        if minutes >= minutes_said + 5 {
            minutes_said = minutes;
            eprintln!("    still waiting for {name}'s first report ({minutes} minutes)");
        }
        std::thread::sleep(REPORT_EVERY);
    }
}

/// The canary's name and the options in the words `ob lab` was given,
/// which start with `canary`.
fn read_words(words: &[String]) -> Result<Words> {
    let usage = "usage: ./ob lab canary NAME [--config DIR] [--store DIR]";
    let mut operands = Vec::new();
    let mut words_left = words.iter();
    while let Some(word) = words_left.next() {
        match word.as_str() {
            "--config" | "--store" => {
                words_left.next();
            }
            option if option.starts_with('-') => bail!("{usage}, not {option}"),
            operand => operands.push(operand),
        }
    }
    let ["canary", name] = operands[..] else { bail!("{usage}") };
    Ok(Words {
        name: name.to_string(),
        config: lab::option_value(words, "--config").map(str::to_string),
        store: lab::option_value(words, "--store").map(str::to_string),
    })
}

/// Refuses a name that cannot be a canary's, before anything slow is
/// done. The rule is the update server's (`system_release::canary::
/// valid_name`), and the name is also the machine's host name, which may
/// not end with a dash.
fn check_name(name: &str) -> Result<()> {
    let plain = (1..=32).contains(&name.len())
        && !name.starts_with('-')
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !plain {
        bail!("`{name}` is not a canary's name: 1 to 32 of a-z, 0-9 and -, not starting with -");
    }
    if name.ends_with('-') {
        bail!("`{name}` is the canary's host name too, which may not end with -");
    }
    if matches!(name, "add" | "remove" | "red" | "green" | "auto") {
        bail!("`{name}` is a word of `./ob release canary`: name the canary otherwise");
    }
    Ok(())
}

/// What `dukovo-lab machines --json` says, from `config`'s machine files.
fn machines_json(ctx: &Ctx, tool: &Path, config: &Path) -> Result<String> {
    let mut list = Command::new(tool);
    list.arg("--config").arg(config).args(["machines", "--json"]);
    let listed = process::output(ctx, &mut list)?;
    Ok(String::from_utf8_lossy(&listed.stdout).into_owned())
}

/// The machine file of the machine `name` in `json`, dukovo-lab's list of
/// machines, which a canary can be: one whose driver boots it from the lab
/// network (`amt`, `plug` or `redfish`). The lab network's setup, which
/// refuses a machine it cannot serve, reads the list first, so that a
/// mistake in a machine file stops this before the hours in the VMs.
fn machine_file(json: &str, name: &str) -> Result<PathBuf> {
    lab_net::real_machines(json)?;
    let list: Value = serde_json::from_str(json).map_err(|err| Error::new(err.to_string()))?;
    let Some(machine) = list["machines"]
        .as_array()
        .and_then(|all| all.iter().find(|machine| machine["name"] == name))
    else {
        bail!("dukovo-lab has no machine called {name}: `dukovo-lab machines` lists them");
    };
    let driver = machine["driver"].as_str().unwrap_or("none");
    if !matches!(driver, "amt" | "plug" | "redfish") {
        bail!(
            "{name} is a {driver} machine, and only a machine that boots from the lab network (an \
             amt, plug or redfish driver) can be a canary"
        );
    }
    machine["file"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| Error::new(format!("dukovo-lab reads {name} from no machine file")))
}

/// The version beta serves and the path of its install stick, checked as
/// a tester checks it: from `out/release-images` or `out/lab-canary`
/// where the four files are there already, else downloaded from the
/// release's page on GitHub.
fn release_stick(ctx: &Ctx) -> Result<(String, PathBuf)> {
    step("Reading which release the update server serves on the beta channel");
    let Some(version) = release_status::served(ctx)? else {
        return Err(Error::new("the update server serves no release on the beta channel yet")
            .hint(
                "a canary takes the release beta serves: `./ob release status` says where it is",
            ));
    };
    let tag = release_publish::tag(&version);
    let stick_name = release_publish::asset_names(&version, 0)[0].clone();
    let held = ["release-images", "lab-canary"]
        .map(|folder| ctx.out.join(folder).join(&version))
        .into_iter()
        .find(|dir| dir.join(&stick_name).is_file());
    let images = match held {
        Some(dir) => dir,
        None => download(ctx, &version, &tag)?,
    };
    let Some(serial) = release_publish::images_serial(&images) else {
        bail!(
            "{} holds no SHA256SUMS.yubikey-SERIAL.sig, the signature of the checksums",
            images.display()
        );
    };
    // The key the signature is checked with is the one the release's tag
    // holds.
    let mut fetch = Command::new("git");
    fetch.current_dir(&ctx.root).args(["fetch", "--quiet", "origin", "tag", &tag]);
    process::run(ctx, &mut fetch)?;
    release_publish::check_images(ctx, &images, &version, serial, &tag)?;
    let stick = images.join(stick_name);
    Ok((version, stick))
}

/// Downloads the files of `version`'s GitHub release into
/// `out/lab-canary/VERSION`.
fn download(ctx: &Ctx, version: &str, tag: &str) -> Result<PathBuf> {
    catalog_pr::gh_ready(ctx, "the release's install images are downloaded")?;
    let dir = ctx.out.join("lab-canary").join(version);
    process::create_dir(&dir)?;
    step(&format!("Downloading Dukovo {version}'s install images from GitHub"));
    let mut download = Command::new("gh");
    download
        .args(["release", "download", tag, "-R", catalog_pr::GITHUB, "--clobber", "--dir"])
        .arg(&dir)
        .stdout(Stdio::from(std::io::stderr()));
    process::run(ctx, &mut download)?;
    Ok(dir)
}

/// The answers file that installs Dukovo onto the VM's disk as the lab
/// machine's system: the lab account as the administrator, the whole disk
/// laid out as the guided layout does, and DHCP on every card.
fn answers_json(name: &str, hash: &str) -> String {
    json!({
        "version": 1,
        "disk": { "layout": "guided", "target": GUEST_DISK, "swap_gib": 0 },
        "hostname": name,
        "time_zone": "UTC",
        "profile": "minimal",
        "admin": { "name": lab::FULL_NAME, "user": lab::ACCOUNT, "password_hash": hash },
    })
    .to_string()
}

/// The VM's virtio disk, as the installer names it.
const GUEST_DISK: &str = "vda";

/// The lines that type `answers` into the live system's shell as the file
/// [`ANSWERS_FILE`], a piece at a time. Each holds its piece in single
/// quotes, where nothing is expanded.
fn typed_answers(answers: &str) -> String {
    let characters: Vec<char> = answers.chars().collect();
    let mut lines = String::new();
    for (number, piece) in characters.chunks(CHUNK).enumerate() {
        let redirect = if number == 0 { ">" } else { ">>" };
        let piece: String = piece.iter().collect();
        lines.push_str(&format!("printf '%s' '{piece}' {redirect} {ANSWERS_FILE}\r"));
    }
    lines
}

/// What the virtual machines of one canary are made of.
struct Vms<'a> {
    /// The install stick the first boot starts from.
    stick: &'a Path,
    /// The blank disk the install writes and the second boot starts from.
    disk: &'a Path,
    work: &'a Path,
    name: &'a str,
}

/// The VM of the canary `vms` makes: UEFI, KVM, the serial port on
/// QEMU's standard input and output, `boot` as the USB stick and the
/// disk as a virtio disk, behind it in the firmware's order. `phase` names
/// the machine's logs and its own copy of the firmware's variables.
fn start_vm(ctx: &Ctx, vms: &Vms<'_>, boot: &Path, phase: &str, seconds: u64) -> Result<Vm> {
    let machine = Machine {
        firmware: Firmware::Uefi,
        media: Media::Usb,
        image: boot.to_path_buf(),
        ovmf: Some(qemu::prepare_ovmf(
            ctx,
            Firmware::Uefi,
            &format!("canary-{}-{phase}", vms.name),
        )?),
        memory: "2G".into(),
        cpus: 2,
        kvm: true,
        cpu_model: None,
        serial: Serial::Pipe,
        display: false,
        reboot: false,
        gdb: false,
        qmp: Some(vms.work.join(format!("{phase}.qmp"))),
        extra: [
            "-vga",
            "none",
            "-drive",
            &format!("if=none,id=target,format=raw,file={}", qemu::option_value(vms.disk)),
            "-device",
            "virtio-blk-pci,drive=target,bootindex=1",
            "-netdev",
            "user,id=n0",
            "-device",
            "virtio-net-pci,netdev=n0",
        ]
        .map(String::from)
        .to_vec(),
        direct: None,
        write_log: None,
        keeps_image: false,
    };
    Vm::start(ctx, &machine, vms.work, phase, Duration::from_secs(seconds)).map_err(Error::new)
}

/// Installs Dukovo onto the VM's disk from the stick's serial console
/// entry: the installer's screens offer themselves on the port, Live
/// console leaves them for root's shell, the answers are typed into a file
/// there and `dukovo-install --answers` reads it, checked against its
/// SHA-256 so that a key lost on the line stops the install before it
/// writes a disk.
fn install(ctx: &Ctx, vms: &Vms<'_>, version: &str, answers: &str) -> Result<()> {
    let mut vm = start_vm(ctx, vms, vms.stick, "install", INSTALL_SECONDS)?;
    choose_serial_entry(&mut vm, version)?;
    wait_log(&vm, LINE_MADE, 0, BOOT_SECONDS, "the first serial port as a terminal")?;
    vm.serial_terminal(INSTALL_TERMINAL.0, INSTALL_TERMINAL.1);
    let press_enter = "Press Enter to install Dukovo on this port (ttyS0).";
    vm.expect_terminal_within(&[press_enter], BOOT_SECONDS).map_err(Error::new)?;
    vm.send(ENTER).map_err(Error::new)?;
    vm.expect_terminal_within(&["How do you want to install?"], BOOT_SECONDS)
        .map_err(Error::new)?;
    // Live console, the button three before the first field.
    vm.send(&[UP, UP, UP, ENTER].concat()).map_err(Error::new)?;
    vm.expect_terminal_within(&["root@dukovo /"], ANSWER_SECONDS).map_err(Error::new)?;

    let sha256 = identity::hex(&sha2::Sha256::digest(answers.as_bytes()));
    vm.send(&typed_answers(answers)).map_err(Error::new)?;
    // The shell shows each command as it is typed, so the sum it prints
    // is a line the command line does not hold.
    vm.send(&format!(
        "dukovo-install --answers {ANSWERS_FILE} --sha256 {sha256} > /tmp/out 2>&1; \
         echo \"install: $((100 + $?))\"\r"
    ))
    .map_err(Error::new)?;
    vm.expect_terminal_within(&["install: 1"], COPY_SECONDS).map_err(Error::new)?;
    let rows = vm.terminal_lines().map_err(Error::new)?;
    if !rows.iter().any(|row| row.trim() == "install: 100") {
        vm.send("clear; tail -n 8 /tmp/install.log\r").map_err(Error::new)?;
        // Waits for the log's lines that say what went wrong, and shows
        // whatever is there if they do not come.
        let _ = vm.expect_terminal_within(&["problem: "], 10);
        let shown = vm.terminal_lines().map_err(Error::new)?;
        let shown: Vec<&str> =
            shown.iter().map(String::as_str).filter(|row| !row.is_empty()).collect();
        bail!("dukovo-install failed in the virtual machine: {}", shown.join(" | "));
    }
    vm.send("poweroff\r").map_err(Error::new)?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF).map_err(Error::new)
}

/// Moves the boot manager's menu on the serial port, which marks the
/// chosen entry with `>` (`boot_manager::text`), to the entry *Install
/// Dukovo VERSION (serial console)* and starts it. The menu counts down
/// from its first entry, so any key stops that.
fn choose_serial_entry(vm: &mut Vm, version: &str) -> Result<()> {
    let entry = format!("Install Dukovo {version} (serial console)");
    wait_log(vm, &entry, 0, MENU_SECONDS, &format!("the boot menu's entry \"{entry}\""))?;
    let chosen = format!("> {entry}");
    for _ in 0..MENU_ENTRIES {
        let printed = vm.log().len();
        vm.send(DOWN).map_err(Error::new)?;
        if wait_log(vm, &chosen, printed, 2, &chosen).is_ok() {
            return vm.send(ENTER).map_err(Error::new);
        }
    }
    bail!("the boot menu never chose \"{entry}\" in {MENU_ENTRIES} keys down; see boot-install.log")
}

/// Waits up to `seconds` for `needle` in the serial log after its byte
/// `from`, and gives the place after it. `what` names it in the error.
fn wait_log(vm: &Vm, needle: &str, from: usize, seconds: u64, what: &str) -> Result<usize> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let log = vm.log();
        if let Some(at) = log.get(from..).and_then(|rest| rest.find(needle)) {
            return Ok(from + at + needle.len());
        }
        if Instant::now() >= deadline {
            bail!("no {what} on the serial port within {seconds} s");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Starts the installed disk alone, signs in as the lab account on the
/// serial console, makes the system follow beta and a canary, and gives
/// the canary's key, which `sysupdate canary enrol` prints. The VM is
/// powered off after.
fn enrol(ctx: &Ctx, vms: &Vms<'_>, password: &str) -> Result<String> {
    let name = vms.name;
    let no_stick = vms.work.join("no-stick.img");
    File::create(&no_stick)
        .and_then(|file| file.set_len(NO_STICK_BYTES))
        .context(|| format!("making {}", no_stick.display()))?;
    let mut vm = start_vm(ctx, vms, &no_stick, "enrol", ENROL_SECONDS)?;
    wait_log(&vm, LINE_MADE, 0, BOOT_SECONDS, "the first serial port as a terminal")?;
    vm.serial_terminal(SHELL_TERMINAL.0, SHELL_TERMINAL.1);
    vm.expect_terminal_within(&["(ttyS0)", "Name:"], SIGN_IN_SECONDS).map_err(Error::new)?;
    vm.send(&format!("{}\r", lab::ACCOUNT)).map_err(Error::new)?;
    vm.expect_terminal_within(&["Password:"], ANSWER_SECONDS).map_err(Error::new)?;
    vm.send(&format!("{password}\r")).map_err(Error::new)?;
    let prompt = format!("{}@{name} ~", lab::ACCOUNT);
    vm.expect_terminal_within(&[&prompt], ANSWER_SECONDS).map_err(Error::new)?;

    // One elevated shell, so that elevate asks for the password once.
    vm.send(&format!("elevate sh -c 'sysupdate channel beta && sysupdate canary enrol {name}'\r"))
        .map_err(Error::new)?;
    vm.expect_terminal_within(&[&format!("password for {}:", lab::ACCOUNT)], ANSWER_SECONDS)
        .map_err(Error::new)?;
    vm.send(&format!("{password}\r")).map_err(Error::new)?;
    vm.expect_terminal_within(&[&format!("./ob release canary add {name} ")], ANSWER_SECONDS)
        .map_err(Error::new)?;
    let rows = vm.terminal_lines().map_err(Error::new)?;
    let Some(key) = enrol_key(&rows, name) else {
        bail!(
            "sysupdate printed no `./ob release canary add {name} KEY` line the key can be read from"
        );
    };
    vm.press_power_button().map_err(Error::new)?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF).map_err(Error::new)?;
    Ok(key)
}

/// The key in the line `sysupdate canary enrol` prints for the canary
/// `name`, `./ob release canary add NAME KEY`, among a terminal's `rows`:
/// 64 lower-case hexadecimal digits.
fn enrol_key(rows: &[String], name: &str) -> Option<String> {
    rows.iter().find_map(|row| {
        let words: Vec<&str> = row.split_whitespace().collect();
        match words[..] {
            ["./ob", "release", "canary", "add", added, key]
                if added == name
                    && key.len() == 64
                    && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
            {
                Some(key.to_string())
            }
            _ => None,
        }
    })
}

/// A machine file's text with `role = "canary"` and no `pool` or `spare`,
/// since a canary in a pool is a load error. Every other byte stays: the
/// role goes where the file has one, else after `driver`, and a comment
/// after a replaced role stays too. Only the keys above the file's first
/// table are read.
fn make_canary(text: &str) -> String {
    let has_role = top_level(text).any(|(key, _)| key == "role");
    let mut canary = String::with_capacity(text.len() + 20);
    let mut in_tables = false;
    for line in text.split_inclusive('\n') {
        in_tables |= line.trim_start().starts_with('[');
        let key = if in_tables { None } else { key_value(line) };
        match key {
            Some(("pool" | "spare", _)) => {}
            Some(("role", value)) => canary.push_str(&canary_role(line, value)),
            Some(("driver", _)) if !has_role => {
                canary.push_str(line);
                let end = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
                if line.ends_with('\n') {
                    canary.push_str(ROLE_LINE);
                    canary.push_str(end);
                } else {
                    canary.push_str(end);
                    canary.push_str(ROLE_LINE);
                }
            }
            _ => canary.push_str(line),
        }
    }
    canary
}

/// The line that makes a machine a canary.
const ROLE_LINE: &str = "role = \"canary\"";

/// The key and the text after the `=` of each line of `text` above its
/// first table.
fn top_level(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().take_while(|line| !line.trim_start().starts_with('[')).filter_map(key_value)
}

/// The key and the text after the `=` of `line`, if it sets a key.
fn key_value(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    if line.starts_with('#') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    Some((key.trim_end(), value))
}

/// The role `line` sets, whose value is the text `value` after its `=`,
/// as `role = "canary"`: the line itself where it says that already, and
/// else the new role with the comment that followed the old one.
fn canary_role(line: &str, value: &str) -> String {
    let quoted = value.trim_start().strip_prefix('"').and_then(|rest| rest.split_once('"'));
    if quoted.is_some_and(|(role, _)| role == "canary") {
        return line.to_string();
    }
    let end = &line[line.trim_end_matches(['\r', '\n']).len()..];
    let comment = quoted.map_or("", |(_, rest)| rest.trim_end_matches(['\r', '\n']));
    format!("{ROLE_LINE}{comment}{end}")
}

/// Writes `text` as the file `path`, whole or not at all: a file beside
/// it with the old file's mode, then a rename, which never shows a
/// half-written machine file to dukovo-lab.
fn write_atomically(path: &Path, text: &str) -> Result<()> {
    let mode = std::fs::metadata(path)
        .context(|| format!("reading the mode of {}", path.display()))?
        .permissions();
    let new = path.with_extension("toml.new");
    let mut file = File::create(&new).context(|| format!("writing {}", new.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.set_permissions(mode))
        .and_then(|()| file.sync_all())
        .context(|| format!("writing {}", new.display()))?;
    std::fs::rename(&new, path)
        .context(|| format!("putting {} in place of {}", new.display(), path.display()))
}

/// Writes `disk` to the canary through the lab: `dukovo-lab run --canary`
/// of `updates/canary-start`, which writes the image as it does for a
/// test and waits until the system's sign-in shows on the serial console.
/// Its progress goes to the standard error.
fn write_to_machine(
    ctx: &Ctx,
    tool: &Path,
    config: &Path,
    words: &Words,
    disk: &Path,
) -> Result<()> {
    let mut run = Command::new(tool);
    run.arg("--tests").arg(ctx.root.join("lab/tests")).arg("--config").arg(config);
    if let Some(store) = &words.store {
        run.arg("--store").arg(store);
    }
    run.args(["run", "--canary", "--machine", &words.name, "--image"])
        .arg(disk)
        .arg(CANARY_TEST)
        .stdout(Stdio::from(std::io::stderr()));
    let status = process::status(ctx, &mut run)?;
    if !status.success() {
        let name = &words.name;
        return Err(Error::new(format!(
            "dukovo-lab's run of {CANARY_TEST} on {name} ended with {status}: the canary is not \
             started, and the update server holds the waves until it reports"
        ))
        .hint(format!(
            "the run is the newest in `dukovo-lab runs`, and its bundle says why; \
             ./ob lab canary {name} again installs it all again, and \
             ./ob release canary remove {name} lets the waves go on without it"
        )));
    }
    Ok(())
}

/// The only test a canary runs, which dukovo-lab insists on.
const CANARY_TEST: &str = "updates/canary-start";

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    /// A machine of the lab network's, with what its setup needs.
    fn net_booted(name: &str, driver: &str, mac: &str) -> String {
        format!(
            r#"{{"name": "{name}", "file": "/home/lab/.config/dukovo-lab/machines/{name}.toml",
                "driver": "{driver}", "{driver}": {{"mac": "{mac}", "machine_address": "10.77.0.3",
                "lab_address": "10.77.0.1", "tftp": "/srv/tftp", "writer": "/srv/writer"}}}}"#
        )
    }

    fn machines(list: &[String]) -> String {
        format!(r#"{{"machines": [{}]}}"#, list.join(", "))
    }

    #[test]
    fn the_name_is_the_one_word_after_canary() {
        assert_eq!(
            read_words(&words(&["--config", "/lab", "canary", "bird", "--store", "/store"]))
                .unwrap(),
            Words {
                name: "bird".into(),
                config: Some("/lab".into()),
                store: Some("/store".into()),
            }
        );
        for refused in [&["canary"][..], &["canary", "a", "b"], &["canary", "bird", "--all"]] {
            let err = read_words(&words(refused)).unwrap_err().to_string();
            assert!(err.starts_with("usage: ./ob lab canary NAME"), "{err}");
        }
    }

    #[test]
    fn a_name_the_update_server_would_refuse_is_refused_before_anything_slow() {
        assert!(check_name("bird-2").is_ok());
        for name in ["", "Bird", "bird_2", "-bird", &"a".repeat(33), "bird.lab"] {
            let err = check_name(name).unwrap_err().to_string();
            assert!(err.contains("is not a canary's name"), "{name}: {err}");
        }
        let err = check_name("bird-").unwrap_err().to_string();
        assert!(err.contains("host name"), "{err}");
        let err = check_name("remove").unwrap_err().to_string();
        assert!(err.contains("a word of `./ob release canary`"), "{err}");
    }

    #[test]
    fn a_machine_that_boots_from_the_lab_network_is_a_canary_to_be() {
        let json = machines(&[
            r#"{"name": "qemu", "file": null, "driver": "qemu", "qemu": {}}"#.into(),
            net_booted("bird", "plug", "04:7B:CB:45:B6:ED"),
        ]);
        assert_eq!(
            machine_file(&json, "bird").unwrap(),
            PathBuf::from("/home/lab/.config/dukovo-lab/machines/bird.toml")
        );
        let err = machine_file(&json, "ghost").unwrap_err().to_string();
        assert!(err.contains("no machine called ghost"), "{err}");
        let err = machine_file(&json, "qemu").unwrap_err().to_string();
        assert!(err.contains("a qemu machine") && err.contains("amt, plug or redfish"), "{err}");
    }

    #[test]
    fn a_machine_file_the_lab_network_cannot_serve_stops_it_before_the_vms() {
        let json = machines(&[
            net_booted("bird", "plug", "04:7B:CB:45:B6:ED"),
            net_booted("nest", "amt", "00:00:00:00:00:00"),
        ]);
        let err = machine_file(&json, "bird").unwrap_err().to_string();
        assert!(err.contains("nest's amt.mac is 00:00:00:00:00:00"), "{err}");
        let json = machines(&[r#"{"name": "owl", "driver": "redfish", "redfish": {}}"#.into()]);
        let err = machine_file(&json, "owl").unwrap_err().to_string();
        assert!(err.contains("owl has no redfish.mac"), "{err}");
        assert!(machine_file("[]", "bird").unwrap_err().to_string().contains("no machine"));
        assert!(machine_file("no", "bird").unwrap_err().to_string().contains("not JSON"));
    }

    #[test]
    fn the_answers_install_the_lab_account_on_the_virtio_disk_with_dhcp() {
        let hash = "$argon2id$v=19$m=65536,t=3,p=4$c2FsdA$aGFzaA";
        let parsed: Value = serde_json::from_str(&answers_json("bird", hash)).unwrap();
        assert_eq!(
            parsed,
            json!({
                "version": 1,
                "disk": { "layout": "guided", "target": "vda", "swap_gib": 0 },
                "hostname": "bird",
                "time_zone": "UTC",
                "profile": "minimal",
                "admin": { "name": "Dukovo Lab", "user": "lab", "password_hash": hash },
            })
        );
        // A card with no entry asks DHCP.
        assert!(parsed.get("network").is_none());
    }

    #[test]
    fn the_typed_answers_are_a_file_made_of_quoted_pieces() {
        let answers = answers_json("bird", "$argon2id$v=19$m=65536,t=3,p=4$c2FsdA$aGFzaA");
        let typed = typed_answers(&answers);
        let lines: Vec<&str> = typed.split_terminator('\r').collect();
        assert!(lines.len() > 2, "{typed}");
        assert!(lines[0].ends_with(" > /tmp/answers.json"), "{}", lines[0]);
        assert!(lines[1..].iter().all(|line| line.ends_with(" >> /tmp/answers.json")));
        let mut joined = String::new();
        for line in &lines {
            let piece = line.strip_prefix("printf '%s' '").unwrap();
            let (piece, _) = piece.split_once("' >").unwrap();
            assert!(piece.chars().count() <= CHUNK);
            assert!(line.len() < 100, "{line}");
            joined.push_str(piece);
        }
        assert_eq!(joined, answers);
    }

    #[test]
    fn a_machine_file_becomes_a_canary_and_keeps_everything_else() {
        let file = "# A machine on a plug.\n\
                    about = \"M75q\"  # the lab's second\n\
                    driver = \"plug\"\n\
                    pool = \"m75q\"\n\
                    spare = true\n\
                    \n\
                    [plug]\n\
                    # The plug's address.\n\
                    shelly = \"192.168.1.3\"\n\
                    mac = \"04:7b:cb:45:b6:ed\"\n";
        assert_eq!(
            make_canary(file),
            "# A machine on a plug.\n\
             about = \"M75q\"  # the lab's second\n\
             driver = \"plug\"\n\
             role = \"canary\"\n\
             \n\
             [plug]\n\
             # The plug's address.\n\
             shelly = \"192.168.1.3\"\n\
             mac = \"04:7b:cb:45:b6:ed\"\n"
        );
    }

    #[test]
    fn a_machine_files_own_role_is_replaced_with_its_comment_kept() {
        let file = "driver = \"amt\"\nrole = \"test\" # changed by ob lab canary\npool = \"x\"\n";
        assert_eq!(
            make_canary(file),
            "driver = \"amt\"\nrole = \"canary\" # changed by ob lab canary\n"
        );
    }

    #[test]
    fn a_pool_or_spare_inside_a_table_is_not_the_machines() {
        let file = "driver = \"amt\"\n[amt]\npool = \"kept\"\nspare = 1\n";
        assert_eq!(
            make_canary(file),
            "driver = \"amt\"\nrole = \"canary\"\n[amt]\npool = \"kept\"\nspare = 1\n"
        );
    }

    #[test]
    fn a_file_that_is_a_canary_already_is_left_as_it_is() {
        for file in [
            "driver = \"amt\"\nrole = \"canary\"\n",
            "driver = \"amt\"\nrole=\"canary\"   # as it was\n[amt]\nmac = \"x\"\n",
        ] {
            assert_eq!(make_canary(file), file);
        }
    }

    #[test]
    fn a_driver_on_the_last_line_without_a_newline_gets_its_role_after_it() {
        assert_eq!(make_canary("driver = \"amt\""), "driver = \"amt\"\nrole = \"canary\"");
        assert_eq!(
            make_canary("driver = \"amt\"\r\npool = \"p\"\r\n"),
            "driver = \"amt\"\r\nrole = \"canary\"\r\n"
        );
    }

    #[test]
    fn a_machine_file_is_written_whole_with_its_mode() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("ob-lab-canary-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bird.toml");
        std::fs::write(&file, "driver = \"amt\"\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        write_atomically(&file, "driver = \"amt\"\nrole = \"canary\"\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "driver = \"amt\"\nrole = \"canary\"\n"
        );
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!dir.join("bird.toml.new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_first_report_counts_only_when_made_after_the_canary_was_listed() {
        let standing = |reported: Option<i64>, green: bool, reasons: &[&str]| {
            let mut standing = json!({"name": "bird", "green": green, "reasons": reasons,
                "added": 1_000});
            if let Some(at) = reported {
                standing["reported"] = json!(at);
            }
            standing
        };
        let none = &["no report since it was added"];
        assert_eq!(first_report(&standing(None, false, none)), FirstReport::Waiting);
        assert_eq!(first_report(&standing(Some(999), true, &[])), FirstReport::Waiting);
        assert_eq!(first_report(&standing(Some(1_000), true, &[])), FirstReport::Green);
        assert_eq!(
            first_report(&standing(Some(1_600), false, &["a service has failed: cupsd"])),
            FirstReport::NotGreen(vec!["a service has failed: cupsd".into()])
        );
        assert_eq!(first_report(&json!({"name": "bird", "reported": 5})), FirstReport::Waiting);
    }

    #[test]
    fn the_key_is_read_from_the_line_enrolling_the_canary_prints() {
        let key = "ab12".repeat(16);
        let rows = vec![
            "lab@bird ~ elevate sh -c 'sysupdate canary enrol bird'".to_string(),
            "sysupdate: this machine is the canary bird: run this on the maintainer's machine:"
                .to_string(),
            format!("./ob release canary add bird {key}"),
        ];
        assert_eq!(enrol_key(&rows, "bird"), Some(key));
    }

    #[test]
    fn a_line_of_another_canary_or_with_a_key_that_is_not_one_is_not_the_enrollment_line() {
        let key = "ab12".repeat(16);
        let rows = |line: String| vec![line];
        assert_eq!(enrol_key(&rows(format!("./ob release canary add owl {key}")), "bird"), None);
        assert_eq!(
            enrol_key(&rows(format!("./ob release canary add bird {}", &key[1..])), "bird"),
            None
        );
        assert_eq!(
            enrol_key(
                &rows(format!("./ob release canary add bird {}", key.to_uppercase())),
                "bird"
            ),
            None
        );
        assert_eq!(
            enrol_key(&rows(format!("./ob release canary add bird {key} more")), "bird"),
            None
        );
        assert_eq!(enrol_key(&[], "bird"), None);
    }
}
