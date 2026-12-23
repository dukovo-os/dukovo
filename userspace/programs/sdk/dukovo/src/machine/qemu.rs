// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The QEMU of the developer's system: where it is, which version, what
//! speeds it up, the firmware it boots by, and the command line of a test
//! machine.
//!
//! The test machine is a q35 with UEFI firmware, its disk and everything
//! else on virtio, and no USB, so that a snapshot of it can be taken up
//! again. Its network is QEMU's `user` net: the machine reaches out, and
//! nothing reaches in but the port of 127.0.0.1 that SSH is forwarded from,
//! set by [`forward`] after it starts.

use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use app_build::{Context, Error, Result};

use crate::machine::qmp::Address;

/// The oldest QEMU that serves a test machine.
pub const OLDEST: u32 = 9;
/// QEMU's program.
const SYSTEM: &str = "qemu-system-x86_64";
/// The program that makes and converts disks.
const IMAGE: &str = "qemu-img";
/// The name of the snapshot a test machine is started from.
pub const SNAPSHOT: &str = "ready";
/// The id of the network the SSH port is forwarded to.
const NETWORK: &str = "net0";
/// The serial number of the disk that holds what the machine is given at its
/// first start.
const SETUP_DISK: &str = "dukovo-setup";

/// What runs the guest's processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accel {
    /// Linux's KVM.
    Kvm,
    /// macOS's Hypervisor framework.
    Hvf,
    /// Windows' hypervisor platform.
    Whpx,
    /// QEMU's own translation, slower by about ten times.
    Tcg,
}

impl Accel {
    /// The best one a computer of `system` and `processor` has, with `kvm`
    /// saying whether `/dev/kvm` opens. QEMU falls back to its translation
    /// if the hypervisor of macOS or Windows is off.
    #[must_use]
    pub fn of(system: &str, processor: &str, kvm: bool) -> Accel {
        let native = processor == "x86_64";
        match system {
            "linux" if kvm && native => Accel::Kvm,
            "macos" if native => Accel::Hvf,
            "windows" if native => Accel::Whpx,
            _ => Accel::Tcg,
        }
    }

    /// The name QEMU has for it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Accel::Kvm => "kvm",
            Accel::Hvf => "hvf",
            Accel::Whpx => "whpx",
            Accel::Tcg => "tcg",
        }
    }

    /// The `-accel` and `-cpu` arguments.
    fn args(self) -> Vec<&'static str> {
        match self {
            Accel::Kvm => vec!["-accel", "kvm", "-cpu", "host"],
            Accel::Hvf => vec!["-accel", "hvf", "-accel", "tcg", "-cpu", "max"],
            // WHPX's own interrupt controller fails with the guest's
            // interrupts by message.
            Accel::Whpx => {
                vec!["-accel", "whpx,kernel-irqchip=off", "-accel", "tcg", "-cpu", "max"]
            }
            Accel::Tcg => vec!["-accel", "tcg", "-cpu", "max"],
        }
    }
}

/// The model of the processor, which a snapshot is bound to.
#[must_use]
pub fn processor_model(system: &str) -> String {
    let model = match system {
        "linux" => std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|text| {
            let line = text.lines().find(|line| line.starts_with("model name"))?;
            Some(line.split_once(':')?.1.trim().to_string())
        }),
        "macos" => Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()
            .map(|said| String::from_utf8_lossy(&said.stdout).trim().to_string()),
        "windows" => std::env::var("PROCESSOR_IDENTIFIER").ok(),
        _ => None,
    };
    model.filter(|model| !model.is_empty()).unwrap_or_else(|| std::env::consts::ARCH.to_string())
}

/// The command that installs QEMU on `system`.
#[must_use]
pub fn install_hint(system: &str) -> &'static str {
    match system {
        "macos" => "`brew install qemu` brings it.",
        "windows" => "`winget install SoftwareFreedomConservancy.QEMU` brings it.",
        _ => "`sudo apt install qemu-system-x86 qemu-utils ovmf`, or your system's way, brings it.",
    }
}

/// The folders QEMU may be in: those of `PATH`, then where Homebrew and
/// Windows' installer put it.
#[must_use]
pub fn search_folders(system: &str, variable: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> =
        variable("PATH").map_or_default(|path| std::env::split_paths(&path).collect());
    match system {
        "macos" => {
            folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        "windows" => {
            let programs = variable("ProgramFiles").map(PathBuf::from);
            folders.push(programs.unwrap_or_else(|| r"C:\Program Files".into()).join("qemu"));
        }
        _ => {}
    }
    folders
}

/// Where RHEL and its kin put their QEMU, which is not on the path.
const LIBEXEC: &str = "/usr/libexec/qemu-kvm";

/// Each place `qemu-system-x86_64` may be on `system`, the best first:
/// among `folders`, and where a distribution keeps it off the path.
#[must_use]
pub fn places(system: &str, folders: &[PathBuf]) -> Vec<PathBuf> {
    let name = program(system, SYSTEM);
    let mut places: Vec<PathBuf> = folders.iter().map(|folder| folder.join(&name)).collect();
    if system == "linux" {
        places.push(LIBEXEC.into());
    }
    places
}

/// The file name of the program `name` on `system`.
fn program(system: &str, name: &str) -> String {
    let suffix = if system == "windows" { ".exe" } else { "" };
    format!("{name}{suffix}")
}

/// The programs `qemu-system-x86_64` and `qemu-img` among `folders`.
///
/// # Errors
///
/// If either is not there.
pub fn locate(system: &str, folders: &[PathBuf]) -> Result<(PathBuf, PathBuf)> {
    let find = |name: &str, places: Vec<PathBuf>| {
        places.into_iter().find(|path| path.is_file()).ok_or_else(|| {
            Error::new(format!("QEMU is not installed: `{name}` is not found"))
                .hint(install_hint(system))
        })
    };
    let images = folders.iter().map(|folder| folder.join(program(system, IMAGE))).collect();
    Ok((find(SYSTEM, places(system, folders))?, find(IMAGE, images)?))
}

/// The version `qemu` says it is, `9.0.2`.
///
/// # Errors
///
/// If it cannot be run, or is older than [`OLDEST`].
pub fn version(qemu: &Path, system: &str) -> Result<String> {
    let said = Command::new(qemu)
        .arg("--version")
        .output()
        .context(|| format!("running {}", qemu.display()))?;
    let text = String::from_utf8_lossy(&said.stdout);
    let version = text
        .split_once("version ")
        .and_then(|(_, after)| after.split_whitespace().next())
        .filter(|_| said.status.success())
        .ok_or_else(|| Error::new(format!("{} does not say its version", qemu.display())))?;
    let major: u32 = version
        .split('.')
        .next()
        .and_then(|major| major.parse().ok())
        .ok_or_else(|| Error::new(format!("`{version}` is no version of QEMU")))?;
    if major < OLDEST {
        return Err(Error::new(format!(
            "QEMU {version} is too old: a test machine needs {OLDEST} or later"
        ))
        .hint(install_hint(system)));
    }
    Ok(version.to_string())
}

/// UEFI firmware as QEMU takes it: the code, and the variables a machine
/// gets a copy of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Firmware {
    /// The read-only code.
    pub code: PathBuf,
    /// The empty variable store.
    pub variables: PathBuf,
}

/// Where Linux distributions put OVMF, as (code, variables).
const OVMF_PAIRS: &[(&str, &str)] = &[
    // Debian and Ubuntu, the 4 MiB build, then the older one.
    ("/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd"),
    ("/usr/share/OVMF/OVMF_CODE.fd", "/usr/share/OVMF/OVMF_VARS.fd"),
    // Fedora.
    ("/usr/share/edk2/ovmf/OVMF_CODE.fd", "/usr/share/edk2/ovmf/OVMF_VARS.fd"),
    // Arch Linux.
    ("/usr/share/edk2/x64/OVMF_CODE.4m.fd", "/usr/share/edk2/x64/OVMF_VARS.4m.fd"),
    ("/usr/share/edk2-ovmf/x64/OVMF_CODE.fd", "/usr/share/edk2-ovmf/x64/OVMF_VARS.fd"),
    // openSUSE.
    ("/usr/share/qemu/ovmf-x86_64-code.bin", "/usr/share/qemu/ovmf-x86_64-vars.bin"),
    ("/usr/share/qemu/ovmf-x86_64-4m-code.bin", "/usr/share/qemu/ovmf-x86_64-4m-vars.bin"),
];

/// The names of the firmware QEMU itself carries, as Homebrew, Windows'
/// installer and some distributions have it.
const EDK2: (&str, &str) = ("edk2-x86_64-code.fd", "edk2-i386-vars.fd");

/// The firmware for the QEMU at `qemu`.
///
/// # Errors
///
/// If there is none.
pub fn firmware(system: &str, qemu: &Path, is_file: &dyn Fn(&Path) -> bool) -> Result<Firmware> {
    let pair = |code: PathBuf, variables: PathBuf| {
        (is_file(&code) && is_file(&variables)).then_some(Firmware { code, variables })
    };
    let system_pairs = OVMF_PAIRS.iter().filter(|_| system == "linux");
    let mut found = system_pairs
        .map(|(code, variables)| (PathBuf::from(code), PathBuf::from(variables)))
        .find_map(|(code, variables)| pair(code, variables));
    // Beside QEMU: `share` next to the program on Windows, `../share/qemu`
    // from `bin` elsewhere.
    let folder = qemu.parent().unwrap_or(Path::new("."));
    let shares = [folder.join("share"), folder.join("..").join("share").join("qemu")];
    let homebrew = ["/opt/homebrew/share/qemu", "/usr/local/share/qemu", "/usr/share/qemu"];
    for share in shares.into_iter().chain(homebrew.map(PathBuf::from)) {
        found = found.or_else(|| pair(share.join(EDK2.0), share.join(EDK2.1)));
    }
    found.ok_or_else(|| {
        let error = Error::new("UEFI firmware for QEMU is not installed");
        error.hint(if system == "linux" {
            "It is the `ovmf` or `edk2-ovmf` package."
        } else {
            install_hint(system)
        })
    })
}

/// A test machine's parts and how it starts.
#[derive(Clone, Debug)]
pub struct Spec<'a> {
    /// The title of its window.
    pub title: &'a str,
    /// The system QEMU runs on, which names its window system.
    pub system: &'a str,
    /// What runs its processor.
    pub accel: Accel,
    /// Its memory in MiB.
    pub memory: u32,
    /// Its processors.
    pub cpus: u32,
    /// Show no window.
    pub headless: bool,
    /// What names this run of it, to tell it from another program.
    pub uuid: &'a str,
    /// The firmware.
    pub code: &'a Path,
    /// Its own variables, in qcow2 so that a snapshot holds them.
    pub variables: &'a Path,
    /// Its disk over the SDK's image.
    pub disk: &'a Path,
    /// What it is given at its first start.
    pub setup: &'a Path,
    /// Where its serial port writes.
    pub console: &'a Path,
    /// Where QMP listens.
    pub qmp: &'a Address,
    /// Start from the snapshot.
    pub restore: bool,
}

/// QEMU's arguments for `spec`.
#[must_use]
pub fn args(spec: &Spec) -> Vec<String> {
    let drive = |id: &str, more: &str, path: &Path| {
        format!("if=none,id={id},{more},file={}", option_value(path))
    };
    let pflash = |more: &str, path: &Path| format!("if=pflash,{more},file={}", option_value(path));
    let qmp = match spec.qmp {
        #[cfg(unix)]
        Address::Unix(path) => format!("unix:{},server=on,wait=off", option_value(path)),
        Address::Tcp(port) => format!("tcp:127.0.0.1:{port},server=on,wait=off"),
    };
    let display = match (spec.headless, spec.system) {
        (true, _) => "none",
        (false, "macos") => "cocoa,zoom-to-fit=on",
        (false, "windows") => "sdl",
        (false, _) => "gtk,zoom-to-fit=on",
    };
    let mut args: Vec<String> = vec!["-M".into(), "q35".into()];
    args.extend(spec.accel.args().into_iter().map(String::from));
    let mut add = |name: &str, value: String| args.extend([name.to_string(), value]);
    add("-m", spec.memory.to_string());
    add("-smp", spec.cpus.to_string());
    // A comma ends a value unless it is doubled.
    add("-name", spec.title.replace(',', ",,"));
    add("-uuid", spec.uuid.to_string());
    add("-drive", pflash("format=raw,readonly=on", spec.code));
    add("-drive", pflash("format=qcow2", spec.variables));
    add("-drive", drive("disk", "format=qcow2,discard=unmap", spec.disk));
    add("-device", "virtio-blk-pci,drive=disk,bootindex=0".into());
    add("-drive", drive("setup", "format=raw,readonly=on", spec.setup));
    add("-device", format!("virtio-blk-pci,drive=setup,serial={SETUP_DISK}"));
    add("-netdev", format!("user,id={NETWORK}"));
    add("-device", format!("virtio-net-pci,netdev={NETWORK}"));
    add("-device", "vmgenid,guid=auto".into());
    add("-vga", "none".into());
    add("-device", "virtio-gpu-pci,id=gpu0,xres=1600,yres=1000".into());
    add("-device", "virtio-keyboard-pci,display=gpu0".into());
    add("-device", "virtio-tablet-pci,display=gpu0".into());
    add("-display", display.into());
    add("-serial", format!("file:{}", option_value(spec.console)));
    add("-monitor", "none".into());
    add("-qmp", qmp);
    if spec.restore {
        add("-loadvm", SNAPSHOT.into());
    }
    args
}

/// The monitor command that forwards `port` of 127.0.0.1 to the machine's
/// SSH.
#[must_use]
pub fn forward(port: u16) -> String {
    format!("hostfwd_add {NETWORK} tcp:127.0.0.1:{port}-:22")
}

/// `path` as the value of a QEMU option, where a comma ends the value unless
/// it is doubled.
#[must_use]
pub fn option_value(path: &Path) -> String {
    path.display().to_string().replace(',', ",,")
}

/// Keeps a program running when the terminal that started it is closed or
/// sends Ctrl+C.
pub fn detach(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(
            command,
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
        );
    }
}

/// Starts QEMU, which outlives this program, with what it says written to
/// `log`.
///
/// # Errors
///
/// If it cannot be started.
pub fn spawn(qemu: &Path, args: &[String], log: &Path) -> Result<Child> {
    let writing = || format!("writing {}", log.display());
    let out = File::create(log).context(writing)?;
    let mut command = Command::new(qemu);
    command.args(args).stdin(Stdio::null()).stdout(out.try_clone().context(writing)?).stderr(out);
    detach(&mut command);
    command.spawn().context(|| format!("starting {}", qemu.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec<'a>(system: &'a str, accel: Accel, qmp: &'a Address) -> Spec<'a> {
        Spec {
            title: "Dukovo test machine, SDK 1.1",
            system,
            accel,
            memory: 4096,
            cpus: 2,
            headless: false,
            uuid: "u",
            code: Path::new("/fw/code,1.fd"),
            variables: Path::new("/m/vars.qcow2"),
            disk: Path::new("/m/disk.qcow2"),
            setup: Path::new("/m/setup.img"),
            console: Path::new("/m/console.log"),
            qmp,
            restore: false,
        }
    }

    fn value<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
        args.windows(2).filter(|pair| pair[0] == name).map(|pair| pair[1].as_str()).collect()
    }

    #[test]
    fn a_test_machine_has_virtio_devices_a_vmgenid_and_no_usb_or_way_in() {
        let qmp = Address::Tcp(4000);
        let args = args(&spec("linux", Accel::Kvm, &qmp));
        assert_eq!(value(&args, "-accel"), ["kvm"]);
        assert_eq!(value(&args, "-cpu"), ["host"]);
        assert_eq!(value(&args, "-name"), ["Dukovo test machine,, SDK 1.1"]);
        assert_eq!((value(&args, "-m"), value(&args, "-smp")), (vec!["4096"], vec!["2"]));
        assert_eq!(value(&args, "-netdev"), ["user,id=net0"]);
        let devices = value(&args, "-device");
        for device in [
            "virtio-blk-pci,drive=disk,bootindex=0",
            "virtio-net-pci,netdev=net0",
            "vmgenid,guid=auto",
            "virtio-gpu-pci,id=gpu0,xres=1600,yres=1000",
            "virtio-tablet-pci,display=gpu0",
        ] {
            assert!(devices.contains(&device), "{device}");
        }
        assert!(!args.iter().any(|arg| arg.contains("usb") || arg.contains("hostfwd")));
        assert_eq!(
            value(&args, "-drive")[0],
            "if=pflash,format=raw,readonly=on,file=/fw/code,,1.fd"
        );
        assert_eq!(value(&args, "-qmp"), ["tcp:127.0.0.1:4000,server=on,wait=off"]);
        assert!(value(&args, "-loadvm").is_empty());
    }

    #[test]
    fn the_window_and_the_speed_up_are_those_of_the_host() {
        let qmp = Address::Tcp(1);
        for (system, accel, display) in [
            ("linux", Accel::Tcg, "gtk,zoom-to-fit=on"),
            ("macos", Accel::Hvf, "cocoa,zoom-to-fit=on"),
            ("windows", Accel::Whpx, "sdl"),
        ] {
            let mut spec = spec(system, accel, &qmp);
            assert_eq!(value(&args(&spec), "-display"), [display]);
            spec.headless = true;
            spec.restore = true;
            let args = args(&spec);
            assert_eq!(value(&args, "-display"), ["none"]);
            assert_eq!(value(&args, "-loadvm"), [SNAPSHOT]);
        }
        assert_eq!(Accel::of("linux", "x86_64", true), Accel::Kvm);
        assert_eq!(Accel::of("linux", "x86_64", false), Accel::Tcg);
        assert_eq!(Accel::of("macos", "aarch64", false), Accel::Tcg);
        assert_eq!(Accel::of("windows", "x86_64", false), Accel::Whpx);
        let whpx = args(&spec("windows", Accel::Whpx, &qmp));
        assert_eq!(value(&whpx, "-accel"), ["whpx,kernel-irqchip=off", "tcg"]);
    }

    #[test]
    fn qemu_is_looked_for_in_the_path_and_where_installers_put_it() {
        let set = |name: &str| (name == "PATH").then(|| "/a".into());
        assert_eq!(search_folders("linux", &set), [PathBuf::from("/a")]);
        assert!(search_folders("macos", &set).contains(&"/opt/homebrew/bin".into()));
        let windows = search_folders("windows", &set);
        assert!(windows.last().unwrap().ends_with("qemu"));
        let folders = [PathBuf::from("/usr/bin")];
        assert_eq!(
            places("linux", &folders),
            [PathBuf::from("/usr/bin/qemu-system-x86_64"), PathBuf::from(LIBEXEC)]
        );
        assert!(places("windows", &folders)[0].ends_with("qemu-system-x86_64.exe"));
        let error = locate("macos", &[]).unwrap_err();
        assert!(error.hint.unwrap().contains("brew install qemu"));
    }

    #[test]
    fn firmware_is_taken_as_a_pair_from_each_place_systems_put_it() {
        let has = |wanted: &'static [&str]| {
            move |path: &Path| wanted.iter().any(|name| path == Path::new(name))
        };
        let debian = has(&["/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd"]);
        let found = firmware("linux", Path::new("/usr/bin/q"), &debian).unwrap();
        assert!(found.code.ends_with("OVMF_CODE_4M.fd"));
        let brew = has(&[
            "/brew/bin/../share/qemu/edk2-x86_64-code.fd",
            "/brew/bin/../share/qemu/edk2-i386-vars.fd",
        ]);
        let found = firmware("macos", Path::new("/brew/bin/q"), &brew).unwrap();
        assert!(found.variables.ends_with("edk2-i386-vars.fd"));
        let half = has(&["/usr/share/OVMF/OVMF_CODE.fd"]);
        assert!(firmware("linux", Path::new("/usr/bin/q"), &half).is_err());
    }
}
