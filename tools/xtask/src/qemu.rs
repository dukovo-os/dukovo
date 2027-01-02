// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starting QEMU, for `ob run` and the boot tests.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::account;
use crate::config::{Firmware, Media};
use crate::image::{self, Overrides};
use crate::process::{self, step};
use crate::{Args, Context, Ctx, Error, Result, kernel};

/// Locations distributions install OVMF to, as (code, variables) pairs.
const OVMF_PATHS: &[(&str, &str)] = &[
    // Debian and Ubuntu (4 MiB build, then the older 2 MiB build)
    ("/usr/share/OVMF/OVMF_CODE_4M.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd"),
    ("/usr/share/OVMF/OVMF_CODE.fd", "/usr/share/OVMF/OVMF_VARS.fd"),
    // Fedora
    ("/usr/share/edk2/ovmf/OVMF_CODE.fd", "/usr/share/edk2/ovmf/OVMF_VARS.fd"),
    // Arch Linux
    ("/usr/share/edk2/x64/OVMF_CODE.4m.fd", "/usr/share/edk2/x64/OVMF_VARS.4m.fd"),
    ("/usr/share/edk2-ovmf/x64/OVMF_CODE.fd", "/usr/share/edk2-ovmf/x64/OVMF_VARS.fd"),
];

/// Locations distributions install OVMF's Secure Boot build to, as (code,
/// variables) pairs. The variable store is the empty one, with no platform
/// key: the firmware starts in setup mode and `secureboot enroll` ends it.
const OVMF_SECURE_PATHS: &[(&str, &str)] = &[
    // Debian and Ubuntu (4 MiB build, then the older 2 MiB build)
    ("/usr/share/OVMF/OVMF_CODE_4M.secboot.fd", "/usr/share/OVMF/OVMF_VARS_4M.fd"),
    ("/usr/share/OVMF/OVMF_CODE.secboot.fd", "/usr/share/OVMF/OVMF_VARS.fd"),
    // Fedora
    ("/usr/share/edk2/ovmf/OVMF_CODE.secboot.fd", "/usr/share/edk2/ovmf/OVMF_VARS.fd"),
    // Arch Linux
    ("/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd", "/usr/share/edk2/x64/OVMF_VARS.4m.fd"),
];

/// TCP port of QEMU's GDB stub for `ob run --gdb`.
pub const GDB_PORT: u16 = 1234;

/// Finds OVMF's code and variable-store images.
pub fn find_ovmf() -> Option<(PathBuf, PathBuf)> {
    if let (Some(code), Some(vars)) =
        (std::env::var_os("OB_OVMF_CODE"), std::env::var_os("OB_OVMF_VARS"))
    {
        return Some((code.into(), vars.into()));
    }
    OVMF_PATHS
        .iter()
        .map(|&(code, vars)| (PathBuf::from(code), PathBuf::from(vars)))
        .find(|(code, vars)| code.is_file() && vars.is_file())
        .or_else(|| firmware_of_qemu("edk2-x86_64-code.fd"))
}

/// The firmware that QEMU brings itself, as its bundle on Dukovo does:
/// `code` and the empty variable store, in one of the folders QEMU says it
/// reads its own files from.
fn firmware_of_qemu(code: &str) -> Option<(PathBuf, PathBuf)> {
    let out = Command::new("qemu-system-x86_64").args(["-L", "help"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|folder| Path::new(folder.trim()))
        .map(|folder| (folder.join(code), folder.join("edk2-i386-vars.fd")))
        .find(|(code, vars)| code.is_file() && vars.is_file())
}

/// Finds the code and the empty variable store of OVMF's Secure Boot build:
/// `OB_OVMF_SECURE_CODE` and `OB_OVMF_SECURE_VARS` together, or else a pair
/// of [`OVMF_SECURE_PATHS`], or QEMU's own. The two are taken as a pair,
/// never one from each place: a store of another build's size is a firmware
/// that does not start.
pub fn find_ovmf_secure() -> Option<(PathBuf, PathBuf)> {
    secure_ovmf(
        std::env::var_os("OB_OVMF_SECURE_CODE"),
        std::env::var_os("OB_OVMF_SECURE_VARS"),
        Path::is_file,
    )
    .or_else(|| firmware_of_qemu("edk2-x86_64-secure-code.fd"))
}

/// [`find_ovmf_secure`] with the environment's two variables and the test
/// for a file given.
fn secure_ovmf(
    code: Option<std::ffi::OsString>,
    vars: Option<std::ffi::OsString>,
    is_file: impl Fn(&Path) -> bool,
) -> Option<(PathBuf, PathBuf)> {
    if let (Some(code), Some(vars)) = (code, vars) {
        return Some((code.into(), vars.into()));
    }
    OVMF_SECURE_PATHS
        .iter()
        .map(|&(code, vars)| (PathBuf::from(code), PathBuf::from(vars)))
        .find(|(code, vars)| is_file(code) && is_file(vars))
}

/// `path` as the value of a QEMU option such as `-drive file=`, where a
/// comma ends the value unless it is doubled.
pub fn option_value(path: &Path) -> String {
    path.display().to_string().replace(',', ",,")
}

/// Whether this user can open /dev/kvm for hardware acceleration.
pub fn kvm_available() -> bool {
    std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm").is_ok()
}

/// What makes /dev/kvm usable here, when [`kvm_available`] says it is not.
pub fn kvm_fix() -> String {
    kvm_fix_for(Path::new("/dev/kvm").exists(), &cpuinfo())
}

/// Loads the CPU's KVM module with sudo when there is no /dev/kvm, as
/// after a restart on a PC whose distribution blocks the module from
/// loading by itself (a blocked module still loads by name), and waits
/// for udev to give the device its group. Says whether /dev/kvm opens.
pub fn load_kvm(ctx: &Ctx) -> Result<bool> {
    if kvm_available() {
        return Ok(true);
    }
    let Some(module) = kvm_module(&cpuinfo()).filter(|_| !Path::new("/dev/kvm").exists()) else {
        return Ok(false);
    };
    step(&format!("Loading {module}, the KVM module, which this PC does not load by itself"));
    process::run(ctx, Command::new("sudo").args(["modprobe", module]))?;
    for _ in 0..50 {
        if kvm_available() {
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(false)
}

fn cpuinfo() -> String {
    std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default()
}

/// The module that gives the CPU /proc/cpuinfo describes its /dev/kvm, or
/// none when it shows no virtualization, which the firmware turns off.
fn kvm_module(cpuinfo: &str) -> Option<&'static str> {
    let flags = cpuinfo
        .lines()
        .find_map(|line| line.strip_prefix("flags")?.trim_start().strip_prefix(':'))
        .unwrap_or_default();
    let has = |flag: &str| flags.split_whitespace().any(|word| word == flag);
    if has("svm") {
        Some("kvm_amd")
    } else if has("vmx") {
        Some("kvm_intel")
    } else {
        None
    }
}

/// What makes /dev/kvm usable, from whether it `exists` and the CPU as
/// /proc/cpuinfo describes it.
fn kvm_fix_for(exists: bool, cpuinfo: &str) -> String {
    if exists {
        return "this user may not open /dev/kvm: `sudo adduser $USER kvm`, then sign in again"
            .into();
    }
    match kvm_module(cpuinfo) {
        Some(module) => format!(
            "the KVM module is not loaded: `sudo modprobe {module}`, which lasts until a restart"
        ),
        None => "the CPU shows no virtualization: turn on SVM (AMD) or VT-x (Intel) in the \
                 firmware's settings"
            .into(),
    }
}

/// Where the guest's first serial port goes.
pub enum Serial {
    /// This terminal, multiplexed with the QEMU monitor (Ctrl-A C).
    Terminal,
    /// QEMU's standard input and output, for a test that reads and types.
    Pipe,
}

/// A kernel QEMU loads itself, with an initramfs and a command line,
/// instead of an image booted through firmware: how `ob bench` runs Linux.
pub struct DirectBoot {
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    pub cmdline: String,
}

/// What OVMF's Secure Boot build needs of the machine. It keeps the
/// variables in SMM, so the machine needs System Management Mode, and its
/// flash must refuse a write that does not come from SMM. S3 is off because
/// that build does not support resuming from it.
const SECURE_BOOT_OPTIONS: [&str; 6] = [
    "-machine",
    "smm=on",
    "-global",
    "driver=cfi.pflash01,property=secure,value=on",
    "-global",
    "ICH9-LPC.disable_s3=1",
];

/// One virtual machine.
pub struct Machine {
    /// Firmware to boot through.
    pub firmware: Firmware,
    /// How the image is attached.
    pub media: Media,
    /// Boot image.
    pub image: PathBuf,
    /// Writable copy of the OVMF variable store, for UEFI.
    pub ovmf: Option<(PathBuf, PathBuf)>,
    /// Guest memory.
    pub memory: String,
    /// Virtual CPUs.
    pub cpus: u32,
    /// Use KVM.
    pub kvm: bool,
    /// CPU model instead of the default (`host` with KVM, `max` without).
    pub cpu_model: Option<String>,
    /// Serial port destination.
    pub serial: Serial,
    /// Open a window for the screen.
    pub display: bool,
    /// Let a guest restart instead of making QEMU exit.
    pub reboot: bool,
    /// Wait for GDB on [`GDB_PORT`] before running the firmware.
    pub gdb: bool,
    /// QMP control socket, for screenshots in the boot tests.
    pub qmp: Option<PathBuf>,
    /// Extra arguments passed straight to QEMU.
    pub extra: Vec<String>,
    /// Boot this kernel directly; `firmware`, `media` and `image` are then
    /// not used.
    pub direct: Option<DirectBoot>,
    /// Log every write, discard and flush to the boot image in this file
    /// (QEMU's `blklogwrites`, read by [`crate::writelog`]). The image is
    /// then attached without `snapshot=on`, as the log is the record of
    /// what reaches it: it must be a copy made for this run, which the
    /// guest changes.
    pub write_log: Option<PathBuf>,
    /// What the guest writes to the boot image stays in its file, for the
    /// host to look at; otherwise QEMU drops it.
    pub keeps_image: bool,
}

impl Machine {
    /// QEMU's arguments for this machine.
    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = vec!["-M".into(), "q35".into()];
        if self.firmware == Firmware::UefiSecure {
            args.extend(SECURE_BOOT_OPTIONS.iter().map(ToString::to_string));
        }
        // An IOMMU translates only the devices made after it.
        let iommu = self.extra.windows(2).position(|pair| {
            pair[0] == "-device"
                && (pair[1].starts_with("intel-iommu") || pair[1].starts_with("amd-iommu"))
        });
        if let Some(at) = iommu {
            args.extend(self.extra[at..at + 2].iter().cloned());
            // KVM's own interrupt controllers cannot have an IOMMU remap
            // their interrupts; QEMU's I/O APIC, with KVM's local APICs, can.
            if self.kvm && self.extra[at + 1].contains("intremap=on") {
                args.extend(["-machine".into(), "kernel-irqchip=split".into()]);
            }
        }
        args.extend(["-m".into(), self.memory.clone(), "-smp".into(), self.cpus.to_string()]);
        let (accel, default_cpu) = if self.kvm { ("kvm", "host") } else { ("tcg", "max") };
        let cpu = self.cpu_model.as_deref().unwrap_or(default_cpu);
        args.extend(["-accel".into(), accel.into(), "-cpu".into(), cpu.into()]);
        if let Some(direct) = &self.direct {
            args.extend(["-kernel".into(), direct.kernel.display().to_string()]);
            args.extend(["-initrd".into(), direct.initrd.display().to_string()]);
            args.extend(["-append".into(), direct.cmdline.clone()]);
        } else {
            self.image_args(&mut args);
        }
        // Radix leaves QEMU through this device when booted with `qemu-exit`.
        args.extend(["-device".into(), "isa-debug-exit,iobase=0xf4,iosize=0x04".into()]);
        args.extend(["-nic".into(), "none".into()]);
        if !self.reboot {
            args.push("-no-reboot".into());
        }
        match &self.serial {
            Serial::Terminal => args.extend(["-serial".into(), "mon:stdio".into()]),
            Serial::Pipe => {
                args.extend(["-serial".into(), "stdio".into(), "-monitor".into(), "none".into()]);
            }
        }
        if let Some(socket) = &self.qmp {
            args.extend([
                "-qmp".into(),
                format!("unix:{},server=on,wait=off", option_value(socket)),
            ]);
        }
        if self.gdb {
            args.extend(["-gdb".into(), format!("tcp:localhost:{GDB_PORT}"), "-S".into()]);
        }
        if !self.display {
            args.extend(["-display".into(), "none".into()]);
        }
        let skip = iommu.map_or(0..0, |at| at..at + 2);
        args.extend(
            self.extra
                .iter()
                .enumerate()
                .filter(|(i, _)| !skip.contains(i))
                .map(|(_, a)| a.clone()),
        );
        args
    }

    /// The firmware and the boot image.
    fn image_args(&self, args: &mut Vec<String>) {
        if let (Firmware::Uefi | Firmware::UefiSecure, Some((code, vars))) =
            (self.firmware, &self.ovmf)
        {
            args.push("-drive".into());
            args.push(format!("if=pflash,format=raw,readonly=on,file={}", option_value(code)));
            args.push("-drive".into());
            args.push(format!("if=pflash,format=raw,file={}", option_value(vars)));
        }
        let image = option_value(&self.image);
        let drive = match &self.write_log {
            Some(log) => format!(
                "if=none,id=boot,driver=blklogwrites,file.driver=file,file.filename={image},\
                 log.driver=file,log.filename={},log-sector-size=512,log-append=off",
                option_value(log)
            ),
            None if self.keeps_image => format!("if=none,id=boot,format=raw,file={image}"),
            // `snapshot=on` keeps the image file unchanged whatever the guest writes.
            None => format!("if=none,id=boot,format=raw,snapshot=on,file={image}"),
        };
        args.extend(["-drive".into(), drive]);
        match self.media {
            Media::Usb | Media::UsbIso => args.extend([
                "-device".into(),
                "qemu-xhci,id=xhci".into(),
                "-device".into(),
                "usb-storage,bus=xhci.0,drive=boot,removable=on,bootindex=0".into(),
            ]),
            Media::Cdrom => args.extend(["-device".into(), "ide-cd,drive=boot,bootindex=0".into()]),
            // q35 has no IDE controller of its own: a PIIX3's, with the
            // drive as its secondary channel's master, where a PC has it.
            Media::IdeCdrom => args.extend([
                "-device".into(),
                "piix3-ide,id=boot-ide".into(),
                "-device".into(),
                "ide-cd,drive=boot,bus=boot-ide.1,unit=0,bootindex=0".into(),
            ]),
            Media::Disk => args.extend(["-device".into(), "ide-hd,drive=boot,bootindex=0".into()]),
        }
    }

    /// A ready-to-spawn QEMU command. What the guest writes to an image that
    /// is to stay as it is (`snapshot=on`) QEMU keeps in a file without a
    /// name: on Linux in /var/tmp, and on Dukovo, whose `/tmp` is in memory,
    /// in `dir`.
    pub fn command(&self, dir: &Path) -> Command {
        let mut cmd = Command::new("qemu-system-x86_64");
        cmd.args(self.args());
        if crate::doctor::on_dukovo() {
            cmd.env("TMPDIR", dir);
        }
        cmd
    }
}

/// Copies OVMF for a machine named `name`; each run starts with fresh NVRAM.
/// For [`Firmware::UefiSecure`] the code is the Secure Boot build, and the
/// copy of the empty store is the machine's setup mode: it keeps what
/// `secureboot enroll` writes for as long as the copy lives, so a case that
/// starts more machines with one copy starts them with Secure Boot on.
pub fn prepare_ovmf(ctx: &Ctx, firmware: Firmware, name: &str) -> Result<(PathBuf, PathBuf)> {
    let (code, vars) = if firmware == Firmware::UefiSecure {
        find_ovmf_secure().ok_or_else(|| {
            Error::new("OVMF's Secure Boot build is not installed").hint(
                "install the ovmf package (OVMF_CODE_4M.secboot.fd), or name the code with \
                 OB_OVMF_SECURE_CODE and its build's empty variable store with \
                 OB_OVMF_SECURE_VARS",
            )
        })?
    } else {
        find_ovmf().ok_or_else(|| {
            Error::new("OVMF (UEFI firmware for QEMU) is not installed")
                .hint("run `./ob doctor`, or use --bios to boot through SeaBIOS")
        })?
    };
    let copy = ctx.out.join("qemu").join(format!("{name}-vars.fd"));
    process::copy_to_write(&vars, &copy)?;
    Ok((code, copy))
}

/// Fails early, with a hint, when QEMU is missing.
pub fn require_qemu() -> Result<()> {
    if process::find_program("qemu-system-x86_64").is_none() {
        return Err(Error::new("qemu-system-x86_64 is not installed")
            .hint("run `./ob doctor` to see what is missing"));
    }
    Ok(())
}

/// Whether QEMU can open a window. Dukovo's QEMU has none to open, on a
/// desktop either (ADR 1444).
fn has_display() -> bool {
    !crate::doctor::on_dukovo()
        && (std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some())
}

/// The GDB script `ob run --gdb` writes: it loads the kernel's symbols,
/// connects to QEMU and stops at the first Rust function of the kernel.
pub fn gdb_script(kernel: &Path) -> String {
    format!(
        "# Written by `./ob run --gdb`; see radix-debug(7).\n\
         set architecture i386:x86-64\n\
         file {}\n\
         target remote localhost:{GDB_PORT}\n\
         # A hardware breakpoint survives the switch from the boot loader to\n\
         # the kernel's page tables.\n\
         hbreak radix_arch_entry\n\
         continue\n",
        kernel.display()
    )
}

/// `cmdline` with `flag` added, unless it is there already.
fn with_flag(cmdline: &str, flag: &str) -> String {
    if cmdline.split_ascii_whitespace().any(|word| word == flag) {
        cmdline.to_string()
    } else {
        format!("{} {flag}", cmdline.trim()).trim_start().to_string()
    }
}

/// The host port `ob run` forwards to the guest's SSH port.
const RUN_SSH_PORT: u16 = 2222;

/// The network card `ob run` gives the guest unless told otherwise: a
/// virtio card on QEMU's user network, which hands out an address by DHCP
/// and reaches the outside through the host, with the guest's SSH port
/// forwarded to localhost.
const RUN_NIC: [&str; 4] =
    ["-netdev", "user,id=n0,hostfwd=tcp:127.0.0.1:2222-:22", "-device", "virtio-net-pci,netdev=n0"];

/// Whether extra QEMU arguments set up a network of their own.
fn sets_network(extra: &[String]) -> bool {
    extra.iter().any(|a| a == "-nic" || a == "-netdev" || a == "-net")
}

/// `ob run`.
pub fn run_command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    let firmware = match (args.flag("--bios"), args.flag("--uefi")) {
        (true, true) => crate::bail!("--bios and --uefi cannot be combined"),
        (true, false) => Firmware::Bios,
        (false, true) => Firmware::Uefi,
        (false, false) => ctx.config.run.firmware,
    };
    let installed = args.flag("--installed");
    let media = match args.value("--media")? {
        Some(value) => Media::parse(&value)?,
        // An installed system is on a machine's own disk.
        None if installed => Media::Disk,
        None => ctx.config.run.media,
    };
    if installed && media.is_iso() {
        crate::bail!("an installed system's disk is not a CD-ROM; give --media usb or disk");
    }
    let headless = args.flag("--headless") || !has_display();
    let gdb = args.flag("--gdb");
    let mut overrides = Overrides {
        cmdline: args.value("--cmdline")?,
        microcode: args.value("--microcode")?,
        disk_check: None,
        tests: true,
        account: None,
        lab: None,
        release: None,
    };
    let account = account::Options::from_args(args)?;
    if !installed && account.any() {
        crate::bail!(
            "--user makes an account in an installed system's root, so it needs --installed: \
             the stick runs the live system, which keeps no accounts"
        );
    }
    if gdb {
        // GDB's symbols are at the link address, so the kernel must stay
        // there.
        let cmdline = overrides.cmdline.as_deref().unwrap_or(&ctx.config.boot.cmdline);
        overrides.cmdline = Some(with_flag(cmdline, "nokaslr"));
    }
    let no_net = args.flag("--no-net");
    let profile = args.profile(&ctx.config)?;
    let mut extra = args.take_passthrough();
    args.finish()?;
    let net = !no_net && !sets_network(&extra);
    if net {
        let mut nic: Vec<String> = RUN_NIC.iter().map(ToString::to_string).collect();
        nic.append(&mut extra);
        extra = nic;
    }
    overrides.account = account.account(ctx)?;

    require_qemu()?;
    // A CD-ROM holds the ISO, and so does a stick it was written to; a
    // USB stick or a disk the disk image.
    let kind = match media {
        Media::Cdrom | Media::IdeCdrom | Media::UsbIso => image::Kind::Iso,
        _ if installed => image::Kind::Installed,
        _ => image::Kind::Stick,
    };
    let image_path = image::build_release(ctx, profile, kind, &overrides)?;
    let machine = Machine {
        firmware,
        media,
        ovmf: match firmware {
            Firmware::Uefi | Firmware::UefiSecure => Some(prepare_ovmf(ctx, firmware, "run")?),
            Firmware::Bios => None,
        },
        image: image_path,
        memory: ctx.config.run.memory.clone(),
        cpus: ctx.config.run.cpus,
        kvm: kvm_available(),
        cpu_model: None,
        serial: Serial::Terminal,
        display: !headless,
        // A restart boots the image again, as on a real machine, so the
        // next boot can show the crash log.
        reboot: true,
        gdb,
        qmp: None,
        extra,
        write_log: None,
        keeps_image: false,
        direct: None,
    };
    let accel = if machine.kvm { "KVM" } else { "no KVM, so it runs slower" };
    step(&format!(
        "Booting {} from {media} under {firmware} in QEMU ({accel})",
        ctx.display(&machine.image)
    ));
    if gdb {
        let script = ctx.out.join("qemu/radix.gdb");
        process::create_dir(script.parent().expect("the script has a parent"))?;
        std::fs::write(&script, gdb_script(&kernel::installed(ctx)))
            .context(|| format!("writing {}", script.display()))?;
        eprintln!("    QEMU waits for GDB on localhost:{GDB_PORT}. In another terminal run:");
        eprintln!("        gdb -x {}", ctx.display(&script));
        eprintln!("    GDB stops at radix_arch_entry, the kernel's first Rust function.");
        eprintln!("    KASLR is off (nokaslr), so the kernel runs where GDB's symbols say.");
    }
    eprintln!("    Serial console follows. Press Ctrl-A then X to quit QEMU.");
    if headless {
        eprintln!("    No QEMU window: no display found or --headless given.");
    }
    if net {
        eprintln!(
            "    Network: a virtio card on QEMU's user network; ssh -p {RUN_SSH_PORT} <user>@localhost reaches the guest's port 22."
        );
    }
    eprintln!();
    let dir = ctx.out.join("qemu");
    std::fs::create_dir_all(&dir).context(|| format!("creating {}", dir.display()))?;
    let status = process::status(ctx, &mut machine.command(&dir))?;
    match status.code() {
        // 33 is a clean exit through isa-debug-exit (the `qemu-exit` flag).
        Some(0 | 33) => Ok(()),
        Some(35) => crate::bail!("the kernel panicked; the serial output above shows why"),
        _ => crate::bail!("QEMU exited with {status}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_missing_dev_kvm_names_the_module_of_the_cpu_and_one_present_names_the_group() {
        let amd = "processor\t: 0\nvendor_id\t: AuthenticAMD\nflags\t\t: fpu vme svm sse2\n";
        let intel = "processor\t: 0\nflags\t\t: fpu vmx sse2\n";
        let neither = "processor\t: 0\nflags\t\t: fpu svm_lock sse2\n";
        assert!(super::kvm_fix_for(false, amd).contains("`sudo modprobe kvm_amd`"));
        assert!(super::kvm_fix_for(false, intel).contains("`sudo modprobe kvm_intel`"));
        assert!(super::kvm_fix_for(false, neither).contains("firmware"));
        assert!(super::kvm_fix_for(false, "").contains("firmware"));
        assert!(super::kvm_fix_for(true, amd).contains("`sudo adduser $USER kvm`"));
    }

    #[test]
    fn run_nic_forwards_the_ssh_port() {
        assert!(RUN_NIC[1].contains(&format!(":{RUN_SSH_PORT}-:22")));
    }

    #[test]
    fn own_network_arguments_replace_the_run_nic() {
        let own = |a: &[&str]| sets_network(&a.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert!(own(&["-nic", "user"]));
        assert!(own(&["-netdev", "tap,id=t0"]));
        assert!(!own(&["-d", "int"]));
    }

    use super::*;

    fn machine(firmware: Firmware, media: Media) -> Machine {
        Machine {
            firmware,
            media,
            image: "out/test.img".into(),
            ovmf: Some(("code.fd".into(), "vars.fd".into())),
            memory: "1G".into(),
            cpus: 2,
            kvm: false,
            cpu_model: None,
            serial: Serial::Terminal,
            display: false,
            reboot: false,
            gdb: false,
            qmp: None,
            extra: vec!["-s".into()],
            write_log: None,
            keeps_image: false,
            direct: None,
        }
    }

    #[test]
    fn option_values_double_their_commas() {
        assert_eq!(option_value(Path::new("/a,b/c.img")), "/a,,b/c.img");
        assert_eq!(option_value(Path::new("plain.img")), "plain.img");
    }

    #[test]
    fn uefi_usb_machine() {
        let args = machine(Firmware::Uefi, Media::Usb).args().join(" ");
        assert!(args.contains("if=pflash,format=raw,readonly=on,file=code.fd"));
        assert!(args.contains("usb-storage,bus=xhci.0,drive=boot"));
        assert!(args.contains("snapshot=on"));
        assert!(args.contains("-no-reboot"));
        assert!(args.contains("-serial mon:stdio"));
        assert!(args.contains("-accel tcg -cpu max"));
        assert!(args.ends_with("-display none -s"));
    }

    #[test]
    fn secure_boot_firmware_gets_smm_and_a_flash_that_refuses_writes_from_outside_it() {
        let mut m = machine(Firmware::UefiSecure, Media::Disk);
        m.ovmf = Some(("secboot.fd".into(), "vars.fd".into()));
        let args = m.args();
        assert_eq!(&args[..2], ["-M", "q35"]);
        let joined = args.join(" ");
        assert!(joined.contains("-machine smm=on"));
        assert!(joined.contains("-global driver=cfi.pflash01,property=secure,value=on"));
        assert!(joined.contains("-global ICH9-LPC.disable_s3=1"));
        assert!(joined.contains("if=pflash,format=raw,readonly=on,file=secboot.fd"));
        assert!(joined.contains("-drive if=pflash,format=raw,file=vars.fd"));
        // One flash drive for the code and one for the variables.
        assert_eq!(args.iter().filter(|arg| arg.starts_with("if=pflash")).count(), 2);
    }

    #[test]
    fn firmware_that_does_not_check_signatures_has_no_smm() {
        for firmware in [Firmware::Uefi, Firmware::Bios] {
            let joined = machine(firmware, Media::Disk).args().join(" ");
            assert!(!joined.contains("smm=on"));
            assert!(!joined.contains("cfi.pflash01"));
            assert!(!joined.contains("disable_s3"));
        }
    }

    #[test]
    fn secure_boot_firmware_keeps_the_iommu_and_the_extra_arguments() {
        let mut m = machine(Firmware::UefiSecure, Media::Disk);
        m.kvm = true;
        m.extra = vec!["-device".into(), "intel-iommu,intremap=on".into(), "-s".into()];
        let args = m.args().join(" ");
        assert!(args.contains("-device intel-iommu,intremap=on"));
        assert!(args.contains("-machine kernel-irqchip=split"));
        assert!(args.contains("-machine smm=on"));
        assert!(args.ends_with("-display none -s"));
    }

    fn secure_files(present: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |path| present.iter().any(|file| Path::new(file) == path)
    }

    #[test]
    fn the_secure_code_is_found_with_the_empty_store_of_its_build() {
        let found = secure_ovmf(
            None,
            None,
            secure_files(&[
                "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd",
                "/usr/share/OVMF/OVMF_VARS_4M.fd",
            ]),
        );
        assert_eq!(
            found,
            Some((
                "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd".into(),
                "/usr/share/OVMF/OVMF_VARS_4M.fd".into()
            ))
        );
        // A build whose store is missing is not taken.
        let code_only = secure_files(&["/usr/share/OVMF/OVMF_CODE_4M.secboot.fd"]);
        assert_eq!(secure_ovmf(None, None, code_only), None);
    }

    #[test]
    fn the_environment_names_the_secure_code_and_the_store_together() {
        let none = secure_files(&[]);
        assert_eq!(secure_ovmf(Some("/a/code.fd".into()), None, &none), None);
        assert_eq!(
            secure_ovmf(Some("/a/code.fd".into()), Some("/a/vars.fd".into()), &none),
            Some(("/a/code.fd".into(), "/a/vars.fd".into()))
        );
        // One alone is not mixed with the installed build's other file.
        let installed = secure_files(&[
            "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd",
            "/usr/share/OVMF/OVMF_VARS_4M.fd",
        ]);
        let pair = Some((
            "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd".into(),
            "/usr/share/OVMF/OVMF_VARS_4M.fd".into(),
        ));
        assert_eq!(secure_ovmf(Some("/a/code.fd".into()), None, &installed), pair);
        assert_eq!(secure_ovmf(None, Some("/a/vars.fd".into()), &installed), pair);
    }

    #[test]
    fn a_write_log_attaches_the_image_through_blklogwrites_without_a_snapshot() {
        let mut m = machine(Firmware::Uefi, Media::Disk);
        m.write_log = Some("out/test/replay/a,b.log".into());
        let args = m.args();
        let drive = args.iter().find(|arg| arg.starts_with("if=none,id=boot")).unwrap();
        assert_eq!(
            drive,
            "if=none,id=boot,driver=blklogwrites,file.driver=file,\
             file.filename=out/test.img,log.driver=file,log.filename=out/test/replay/a,,b.log,\
             log-sector-size=512,log-append=off"
        );
        assert!(!args.join(" ").contains("snapshot=on"));
        assert!(args.join(" ").contains("ide-hd,drive=boot,bootindex=0"));
    }

    #[test]
    fn what_the_guest_writes_to_the_image_is_dropped_unless_it_is_kept() {
        let mut m = machine(Firmware::Uefi, Media::Disk);
        assert!(
            m.args().contains(&"if=none,id=boot,format=raw,snapshot=on,file=out/test.img".into())
        );
        m.keeps_image = true;
        assert!(m.args().contains(&"if=none,id=boot,format=raw,file=out/test.img".into()));
    }

    #[test]
    fn bios_never_loads_ovmf() {
        let args = machine(Firmware::Bios, Media::Cdrom).args().join(" ");
        assert!(!args.contains("pflash"));
        assert!(args.contains("ide-cd,drive=boot,bootindex=0"));
    }

    #[test]
    fn test_options() {
        let mut m = machine(Firmware::Bios, Media::Usb);
        m.reboot = true;
        m.serial = Serial::Pipe;
        m.qmp = Some("/tmp/qmp.sock".into());
        m.cpu_model = Some("qemu64,vendor=GenuineIntel".into());
        m.gdb = true;
        let args = m.args().join(" ");
        assert!(!args.contains("-no-reboot"));
        assert!(args.contains("-serial stdio -monitor none"));
        assert!(args.contains("-qmp unix:/tmp/qmp.sock,server=on,wait=off"));
        assert!(args.contains("-cpu qemu64,vendor=GenuineIntel"));
        assert!(args.contains(&format!("-gdb tcp:localhost:{GDB_PORT} -S")));
    }

    #[test]
    fn direct_boot_skips_the_image() {
        let mut m = machine(Firmware::Uefi, Media::Usb);
        m.direct = Some(DirectBoot {
            kernel: "/tmp/vmlinuz".into(),
            initrd: "/tmp/init.cpio".into(),
            cmdline: "console=ttyS0 panic=-1".into(),
        });
        let args = m.args();
        let joined = args.join(" ");
        assert!(joined.contains("-kernel /tmp/vmlinuz -initrd /tmp/init.cpio -append"));
        assert!(args.contains(&"console=ttyS0 panic=-1".to_string()));
        assert!(!joined.contains("pflash"));
        assert!(!joined.contains("out/test.img"));
    }

    #[test]
    fn gdb_turns_kaslr_off_once() {
        assert_eq!(with_flag("", "nokaslr"), "nokaslr");
        assert_eq!(with_flag("loglevel=debug", "nokaslr"), "loglevel=debug nokaslr");
        assert_eq!(with_flag("nokaslr kdb", "nokaslr"), "nokaslr kdb");
    }

    #[test]
    fn gdb_script_stops_in_the_kernel() {
        let script = gdb_script(Path::new("/src/out/sysroot/boot/radix"));
        assert!(script.contains("file /src/out/sysroot/boot/radix\n"));
        assert!(script.contains(&format!("target remote localhost:{GDB_PORT}\n")));
        assert!(script.contains("hbreak radix_arch_entry\n"));
    }
}
