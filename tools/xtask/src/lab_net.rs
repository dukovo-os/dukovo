// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lab network's half of `ob lab` (ADR 0429): what a real lab
//! machine boots from the lab PC before each fresh boot, and the DHCP and
//! TFTP server that boots it.
//!
//! dukovo-lab's `amt` driver asks AMT to boot the machine from the
//! network once, its `redfish` driver asks the server's BMC the same,
//! and its `plug` driver cuts and restores the machine's power, whose
//! firmware boots from the network first; the firmware gets
//! its address and its boot file from dnsmasq on the lab card; the boot
//! file is the network GRUB ([`net_grub`]), which reads the boot script the driver wrote for that
//! boot and loads the writer ([`writer_kit`]) from the driver's own HTTP
//! server; the writer writes the image under test to the machine's disk.
//! A machine whose file says `secure_boot = true` gets Ubuntu's signed
//! chain instead of that GRUB ([`secure`]), and the writer's kernel as
//! Ubuntu signs it.
//! The contract between the two sides is dukovo-os/lab's
//! docs/net-boot.md.
//!
//! Plain `ob lab` sets it up ([`set_up`]) once a machine file names a
//! real machine: it builds the writer and the network GRUB, installs
//! them in `/srv/dukovo-lab`, writes dnsmasq's configuration from the
//! machine files, and runs dnsmasq as a service of its own. Each step
//! that would change nothing is skipped; the ones that change something
//! ask for sudo.
//!
//! dnsmasq answers on the lab card alone: the card that holds the lab
//! PC's address on the lab network (`10.77.0.1/24`), and never one that
//! carries this PC's default route, which would be the home network. It
//! serves no DNS, offers no gateway, and gives addresses only to the
//! machines in the machine files, by their MAC addresses.
//!
//! A canary (`role = "canary"`, ADR 0784) takes its updates from
//! updates.dukovo.org as any computer online does, so it alone gets a way
//! out: dnsmasq names this PC its router and Quad9 its DNS server, and
//! the service `dukovo-lab-canaries` loads an nftables table
//! ([`canaries_nft`]) that forwards and masquerades its DNS, time and
//! HTTPS to the internet, and drops everything else that would be
//! forwarded into or out of the lab card. With no canary left, `ob lab`
//! takes all of it away again. `sudo nft list table inet
//! dukovo_lab_canaries` shows what is loaded.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::process::{self, step};
use crate::{Context as _, Ctx, Error, Result, bail, baseline, bench, grub};

mod check;
mod secure;

pub use check::check;

/// The network GRUB in the TFTP folder, the boot file dnsmasq names.
pub const GRUB_FILE: &str = "dukovo-lab/grubx64.efi";

/// What a machine that starts with Secure Boot on gets as its boot file,
/// in the TFTP folder: Ubuntu's shim, which the machine's firmware checks
/// against Microsoft's certificate in db. The shim fetches Ubuntu's
/// network GRUB beside itself under the name [`SECURE_GRUB_FILE`], which
/// reads [`SECURE_GRUB_CONFIG`] of the server's root: its built-in script
/// sources `grub.cfg` of its prefix `/grub`. Dukovo-lab's docs/net-boot.md
/// has the reading of that package.
const SECURE_SHIM_FILE: &str = "dukovo-lab/secure/shimx64.efi";
const SECURE_GRUB_FILE: &str = "dukovo-lab/secure/grubx64.efi";
const SECURE_GRUB_CONFIG: &str = "grub/grub.cfg";

/// The writer's kernel as Ubuntu signs it, in the writer's kit beside
/// `vmlinuz`, which `kit.toml` names as `signed_kernel`.
const SIGNED_KERNEL: &str = "vmlinuz-signed";

/// The boot scripts' folder in the TFTP folder, which the lab's user
/// writes.
const BOOT_SCRIPTS: &str = "dukovo-lab/boot";

/// The network GRUB's built-in script: the boot script dukovo-lab wrote
/// for this machine's boot, by its MAC address, and otherwise back to the
/// firmware, which goes on to the next boot entry: the disk. Ubuntu's
/// signed network GRUB reads the same text from [`SECURE_GRUB_CONFIG`].
pub const GRUB_SCRIPT: &str = "source (tftp)/dukovo-lab/boot/${net_default_mac}.cfg\nexit\n";

/// The writer's kernel command line, which dukovo-lab adds the console,
/// the boot's URL and the machine's address to. dukovo-lab's kits name
/// the first serial port; the machine file's console comes after it and
/// wins. The kernel says only its warnings, so the console is the
/// writer's.
pub const WRITER_CMDLINE: &str = "console=ttyS0 loglevel=4";

/// What the writer says once it is done, as its kit's `done`.
const WRITER_DONE: &str = "lab-writer: done";

/// The modules the writer loads where the kernel has them as modules, in
/// this order: the disk controllers' and the network cards' of the lab's
/// machines and of most PCs (Intel's and Realtek's cards), and QEMU's for
/// the writer's own check. Realtek's PHY driver goes before r8169: r8169
/// finds its PHY's driver when it binds the card and refuses the card
/// when there is none ("no dedicated PHY driver found"), and the writer
/// has no modprobe to fetch it then. Then a server's (Phase 19): the
/// Broadcom 5720 and Intel 10 to 40 GbE and Broadcom NetXtreme-E cards a
/// Dell rNDC carries, the PERC and SAS HBA drivers, and USB storage, for
/// a lab disk on a server's internal USB port. The 57800 (`bnx2x`) waits:
/// it loads firmware files the writer does not carry.
const WRITER_MODULES: &[&str] = &[
    "ahci",
    "nvme",
    "e1000e",
    "igb",
    "igc",
    "e1000",
    "realtek",
    "r8169",
    "tg3",
    "ixgbe",
    "i40e",
    "bnxt_en",
    "megaraid_sas",
    "mpt3sas",
    "usb-storage",
    "uas",
];

/// What the network GRUB adds to the images' GRUB for x86-64 UEFI (ADR
/// 0306's [`grub::MODULES`] and [`grub::EFI_MODULES`]): the firmware's
/// network card, DHCP's and TFTP's answers and HTTP, which load the
/// writer, Linux's loader, and `exit`, back to the firmware.
const NET_MODULES: &[&str] = &["efinet", "net", "tftp", "http", "linux", "minicmd"];

/// The writer's kit: the folder dukovo-lab's `amt.writer` names.
const KIT_FILE: &str = "kit.toml";

/// The writer's initramfs, in the kit.
const WRITER_INITRD: &str = "lab-writer.cpio";

/// dnsmasq's configuration for the lab network, and the service that
/// runs it.
const DNSMASQ_CONF: &str = "/etc/dukovo-lab/dnsmasq.conf";
const SERVICE: &str = "dukovo-lab-dnsmasq.service";
const SERVICE_FILE: &str = "/etc/systemd/system/dukovo-lab-dnsmasq.service";

/// dnsmasq, as Debian's, Ubuntu's and Mint's dnsmasq-base install it:
/// NetworkManager needs it, so it is there already as a rule.
const DNSMASQ: &str = "/usr/sbin/dnsmasq";

/// The canaries' way out: the nftables table, the script that loads it
/// and takes it away, and the service that runs the script at each boot.
const CANARIES_TABLE: &str = "dukovo_lab_canaries";
const CANARIES_NFT: &str = "/etc/dukovo-lab/canaries.nft";
const CANARIES_SCRIPT: &str = "/etc/dukovo-lab/canaries.sh";
const CANARIES_SERVICE: &str = "dukovo-lab-canaries.service";
const CANARIES_SERVICE_FILE: &str = "/etc/systemd/system/dukovo-lab-canaries.service";

/// nft, as Debian's, Ubuntu's and Mint's nftables install it.
const NFT: &str = "/usr/sbin/nft";

/// The DNS servers dnsmasq names to the canaries: Quad9's, which keep no
/// addresses of those who ask.
const CANARY_DNS: [&str; 2] = ["9.9.9.9", "149.112.112.112"];

/// What a canary reaches: DNS on UDP and TCP, time (NTP, and NTS's key
/// exchange) and HTTPS.
const CANARY_UDP_PORTS: &str = "53, 123";
const CANARY_TCP_PORTS: &str = "53, 443, 4460";

/// The addresses a canary never reaches, though they are not the lab
/// network's: the private and shared ranges, the home network among them.
const NOT_THE_INTERNET: &str =
    "10.0.0.0/8, 100.64.0.0/10, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16";

/// Builds the writer as a static program, which runs on any x86-64 Linux,
/// and returns it.
fn writer_static(ctx: &Ctx) -> Result<PathBuf> {
    let target = ctx.target.join("linux-guest");
    let mut cmd = process::cargo(ctx);
    cmd.args(["build", "--quiet", "--release", "-p", "lab-writer"])
        .args(["--target", "x86_64-unknown-linux-gnu"])
        .env("CARGO_TARGET_DIR", &target)
        .env("RUSTFLAGS", "-C target-feature=+crt-static");
    process::run(ctx, &mut cmd)?;
    Ok(target.join("x86_64-unknown-linux-gnu/release/lab-writer"))
}

/// Builds the writer's kit and gives its folder, `out/lab-writer`: the
/// pinned Linux of the benchmarks (ADR 0290), an initramfs whose init is
/// the writer with the modules [`WRITER_MODULES`] names, and `kit.toml`
/// naming them in the form dukovo-lab reads. With `secure_boot`, the kit
/// also holds the kernel as Ubuntu signs it, for the machines whose files
/// say `secure_boot = true`.
pub fn writer_kit(ctx: &Ctx, secure_boot: bool) -> Result<PathBuf> {
    step("Building the lab's disk writer, which real lab machines boot from the lab network");
    let dir = ctx.out.join("lab-writer");
    process::create_dir(&dir)?;
    let program = writer_static(ctx)?;
    let init = std::fs::read(&program).context(|| format!("reading {}", program.display()))?;
    let linux = baseline::fetch(ctx)?;
    let mut modules = Vec::new();
    let paths = bench::linux_modules(&linux.kernel, Some(&linux.modules), WRITER_MODULES)?;
    for (i, path) in paths.iter().enumerate() {
        let file = path.file_name().map_or_default(|name| name.to_string_lossy());
        let bytes = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
        modules.push((format!("{i:02}-{file}"), bytes));
    }
    let initrd = dir.join(WRITER_INITRD);
    std::fs::write(&initrd, initramfs(&init, &modules))
        .context(|| format!("writing {}", initrd.display()))?;
    process::copy(&linux.kernel, &dir.join("vmlinuz"))?;
    let signed = dir.join(SIGNED_KERNEL);
    if secure_boot {
        process::copy(&baseline::fetch_signed(ctx)?, &signed)?;
    } else if signed.exists() {
        std::fs::remove_file(&signed).context(|| format!("removing {}", signed.display()))?;
    }
    std::fs::write(dir.join(KIT_FILE), kit_file(secure_boot))
        .context(|| format!("writing {}", dir.join(KIT_FILE).display()))?;
    Ok(dir)
}

/// The writer's `kit.toml`.
fn kit_file(secure_boot: bool) -> String {
    let signed =
        if secure_boot { format!("signed_kernel = \"{SIGNED_KERNEL}\"\n") } else { String::new() };
    format!(
        "# The Dukovo Lab's disk writer (ADR 0429), which real lab machines boot\n\
         # from the lab network: `ob lab` makes this folder.\n\
         kernel = \"vmlinuz\"\n\
         {signed}\
         initrd = \"{WRITER_INITRD}\"\n\
         cmdline = \"{WRITER_CMDLINE}\"\n\
         done = \"{WRITER_DONE}\"\n"
    )
}

/// The writer's initramfs: the console device, the writer as `/init`,
/// and `modules`, by name, in `/modules`.
fn initramfs(init: &[u8], modules: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    bench::newc_entry(&mut out, 1, "dev", 0o040_755, (0, 0), &[]);
    bench::newc_entry(&mut out, 2, "dev/console", 0o020_600, (5, 1), &[]);
    bench::newc_entry(&mut out, 3, "init", 0o100_755, (0, 0), init);
    bench::newc_entry(&mut out, 4, "modules", 0o040_755, (0, 0), &[]);
    for (ino, (name, bytes)) in (5..).zip(modules) {
        bench::newc_entry(&mut out, ino, &format!("modules/{name}"), 0o100_644, (0, 0), bytes);
    }
    bench::newc_entry(&mut out, 0, "TRAILER!!!", 0, (0, 0), &[]);
    out
}

/// Builds the network GRUB and gives its path, `out/lab-net/grubx64.efi`:
/// the images' GRUB (ADR 0306) for x86-64 UEFI, with [`NET_MODULES`] and
/// [`GRUB_SCRIPT`] built in, and no files of its own to read.
pub fn net_grub(ctx: &Ctx) -> Result<PathBuf> {
    let grub = grub::build(ctx)?;
    step("Building the network GRUB that real lab machines boot from the lab network");
    let dir = ctx.out.join("lab-net");
    process::create_dir(&dir)?;
    let script = dir.join("grub-net.cfg");
    std::fs::write(&script, GRUB_SCRIPT).context(|| format!("writing {}", script.display()))?;
    let image = dir.join("grubx64.efi");
    let mut cmd = Command::new(&grub.mkimage);
    cmd.args(["-O", "x86_64-efi", "-d"])
        .arg(&grub.efi)
        .args(["-p", "(tftp)/dukovo-lab", "-o"])
        .arg(&image)
        .arg("-c")
        .arg(&script)
        .args(grub::MODULES)
        .args(grub::EFI_MODULES)
        .args(NET_MODULES);
    process::run(ctx, &mut cmd)?;
    Ok(image)
}

/// A real machine, from dukovo-lab's machine files, as the lab network
/// knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Host {
    name: String,
    /// Whether the machine file says `secure_boot = true`: its firmware
    /// starts only what is signed.
    secure_boot: bool,
    mac: String,
    address: String,
    lab_address: String,
    tftp: PathBuf,
    writer: PathBuf,
    /// Whether its machine file says `role = "canary"`.
    canary: bool,
}

/// The real machines in `dukovo-lab machines --json`'s answer: those whose
/// driver is `amt`, `plug` or `redfish`, each with its settings under its
/// driver's name, and its role, which is there for a canary alone. All
/// three drivers boot from the lab network, so dnsmasq gives each machine
/// its address.
pub(crate) fn real_machines(json: &str) -> Result<Vec<Host>> {
    let value: Value = serde_json::from_str(json)
        .map_err(|err| Error::new(format!("dukovo-lab's list of machines is not JSON: {err}")))?;
    let mut hosts = Vec::new();
    let machines = value.get("machines").and_then(Value::as_array).cloned().unwrap_or_default();
    for machine in &machines {
        let Some(driver) = machine
            .get("driver")
            .and_then(Value::as_str)
            .filter(|driver| matches!(*driver, "amt" | "plug" | "redfish"))
        else {
            continue;
        };
        let name = machine.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
        let text = |key: &str| {
            machine
                .get(driver)
                .and_then(|settings| settings.get(key))
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| Error::new(format!("the machine {name} has no {driver}.{key}")))
        };
        let mac = text("mac")?.to_ascii_lowercase();
        if !is_mac(&mac) {
            bail!(
                "the machine {name}'s {driver}.mac is {mac}: put in its network card's MAC address"
            );
        }
        hosts.push(Host {
            secure_boot: machine.get("secure_boot").and_then(Value::as_bool).unwrap_or(false),
            mac,
            address: text("machine_address")?,
            lab_address: text("lab_address")?,
            tftp: PathBuf::from(text("tftp")?),
            writer: PathBuf::from(text("writer")?),
            canary: machine.get("role").and_then(Value::as_str) == Some("canary"),
            name,
        });
    }
    hosts.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(hosts)
}

/// Whether `mac` is a network card's address as the machine files write
/// it: six pairs of hexadecimal digits, not the placeholder's zeros.
fn is_mac(mac: &str) -> bool {
    let pairs: Vec<&str> = mac.split(':').collect();
    pairs.len() == 6
        && pairs.iter().all(|pair| pair.len() == 2 && pair.bytes().all(|b| b.is_ascii_hexdigit()))
        && pairs.iter().any(|pair| *pair != "00")
}

/// A network card of this PC's with an IPv4 address on it.
#[derive(Debug, PartialEq, Eq)]
struct Address {
    card: String,
    address: String,
    prefix: u8,
}

/// The IPv4 addresses in `ip -4 -o address show`'s answer, one a line:
/// `2: enp3s0    inet 10.77.0.1/24 brd ... scope global enp3s0 ...`.
fn addresses(text: &str) -> Vec<Address> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let card = words.nth(1)?.split('@').next()?.to_string();
            if words.next()? != "inet" {
                return None;
            }
            let (address, prefix) = words.next()?.split_once('/')?;
            Some(Address { card, address: address.into(), prefix: prefix.parse().ok()? })
        })
        .collect()
}

/// The cards in `ip -4 route show default`'s answer: those this PC's
/// default routes leave through.
fn default_cards(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let at = words.iter().position(|word| *word == "dev")?;
            Some(words.get(at + 1)?.to_string())
        })
        .collect()
}

/// The lab card: the one card holding `lab_address` with a /24, and no
/// default route.
fn lab_card(addresses: &[Address], default_cards: &[String], lab_address: &str) -> Result<String> {
    let holding: Vec<&Address> = addresses.iter().filter(|a| a.address == lab_address).collect();
    let card = match holding.as_slice() {
        [] => {
            return Err(Error::new(format!(
                "no network card of this PC has the lab network's address {lab_address}"
            ))
            .hint(format!(
                "give the lab card (the one cabled to the lab switch) that address, with no \
                 gateway: `nmcli connection add type ethernet ifname <card> con-name dukovo-lab \
                 ipv4.method manual ipv4.addresses {lab_address}/24 ipv4.never-default yes \
                 ipv6.method disabled`, then ./ob lab again"
            )));
        }
        [one] => one,
        many => bail!(
            "{} cards have the lab network's address {lab_address}: {}",
            many.len(),
            many.iter().map(|a| a.card.as_str()).collect::<Vec<_>>().join(", ")
        ),
    };
    if default_cards.contains(&card.card) {
        return Err(Error::new(format!(
            "{} holds the lab network's address {lab_address} but also carries this PC's \
             default route, so it is not a lab card of its own; dnsmasq would answer the \
             home network there",
            card.card
        ))
        .hint("the lab network needs a card of its own, cabled to the lab switch alone"));
    }
    if card.prefix != 24 {
        bail!(
            "{}'s address {lab_address} is a /{}; the lab network is a /24",
            card.card,
            card.prefix
        );
    }
    Ok(card.card.clone())
}

/// dnsmasq's configuration: DHCP and TFTP on `card` alone, for `hosts`.
fn dnsmasq_conf(card: &str, lab_address: &str, tftp: &Path, hosts: &[Host]) -> String {
    let network = match lab_address.rsplit_once('.') {
        Some((first, _)) => format!("{first}.0"),
        None => lab_address.to_string(),
    };
    let mut conf = format!(
        "# The Dukovo Lab's network (ADR 0429): DHCP and TFTP for the lab's real\n\
         # machines on {card} alone. `ob lab` writes this file from dukovo-lab's\n\
         # machine files; a change by hand is lost the next time.\n\
         \n\
         # No DNS server.\n\
         port=0\n\
         # The lab card alone, on its own address.\n\
         interface={card}\n\
         bind-dynamic\n\
         # Addresses for the machines in the machine files alone, by their MAC\n\
         # addresses, with no gateway and no DNS server.\n\
         dhcp-range={network},static,255.255.255.0,1h\n"
    );
    for host in hosts {
        let secure_boot = if host.secure_boot { "set:secureboot," } else { "" };
        let canary = if host.canary { "set:canary," } else { "" };
        conf.push_str(&format!(
            "dhcp-host={},{secure_boot}{canary}{},{}\n",
            host.mac, host.address, host.name
        ));
    }
    conf.push_str("dhcp-option=3\ndhcp-option=6\n");
    if hosts.iter().any(|host| host.canary) {
        // After the lines that send none: dnsmasq takes the tagged option.
        conf.push_str(&format!(
            "# A canary takes its updates from the internet: this PC is its router,\n\
             # which lets its DNS, time and HTTPS out (canaries.nft).\n\
             dhcp-option=tag:canary,option:router,{lab_address}\n\
             dhcp-option=tag:canary,option:dns-server,{}\n",
            CANARY_DNS.join(",")
        ));
    }
    conf.push_str(&format!(
        "# x86-64 UEFI firmware boots the network GRUB.\n\
         dhcp-match=set:efi-x86_64,option:client-arch,7\n\
         dhcp-match=set:efi-x86_64,option:client-arch,9\n\
         {}\
         enable-tftp={card}\n\
         tftp-root={}\n\
         log-dhcp\n",
        boot_files(hosts),
        tftp.display()
    ));
    conf
}

/// dnsmasq's boot file lines. A machine that starts with Secure Boot on is
/// tagged `secureboot` and gets the signed shim, and every other machine
/// the network GRUB `ob lab` builds; with no such machine there is the
/// one line.
fn boot_files(hosts: &[Host]) -> String {
    if !hosts.iter().any(|host| host.secure_boot) {
        return format!("dhcp-boot=tag:efi-x86_64,{GRUB_FILE}\n");
    }
    format!(
        "# A machine whose firmware starts only what is signed gets Ubuntu's shim.\n\
         dhcp-boot=tag:efi-x86_64,tag:!secureboot,{GRUB_FILE}\n\
         dhcp-boot=tag:efi-x86_64,tag:secureboot,{SECURE_SHIM_FILE}\n"
    )
}

/// The service that runs dnsmasq for the lab network.
fn service_file() -> String {
    format!(
        "# The Dukovo Lab's network (ADR 0429), written by `ob lab`.\n\
         [Unit]\n\
         Description=DHCP and TFTP for the Dukovo Lab's network\n\
         After=network.target\n\
         \n\
         [Service]\n\
         ExecStart={DNSMASQ} --keep-in-foreground --conf-file={DNSMASQ_CONF} \
         --pid-file=/run/dukovo-lab-dnsmasq.pid\n\
         Restart=on-failure\n\
         RestartSec=5s\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    )
}

/// The nftables table that lets the canaries at `canaries` on the lab
/// card `card` out to the internet, for DNS, time and HTTPS, masqueraded
/// as this PC, and drops everything else this PC would forward into or
/// out of the lab card. Loading it replaces the one loaded before.
fn canaries_nft(card: &str, canaries: &[&str]) -> String {
    format!(
        "# The Dukovo Lab's canaries (ADR 0784), written by `ob lab` from\n\
         # dukovo-lab's machine files; a change by hand is lost the next time.\n\
         table inet {CANARIES_TABLE}\n\
         delete table inet {CANARIES_TABLE}\n\
         table inet {CANARIES_TABLE} {{\n\
         \tset canaries {{\n\
         \t\ttype ipv4_addr\n\
         \t\telements = {{ {} }}\n\
         \t}}\n\
         \tset not_the_internet {{\n\
         \t\ttype ipv4_addr\n\
         \t\tflags interval\n\
         \t\telements = {{ {NOT_THE_INTERNET} }}\n\
         \t}}\n\
         \tchain forward {{\n\
         \t\ttype filter hook forward priority filter; policy accept;\n\
         \t\tiifname \"{card}\" ip saddr @canaries ip daddr != @not_the_internet udp dport {{ {CANARY_UDP_PORTS} }} accept\n\
         \t\tiifname \"{card}\" ip saddr @canaries ip daddr != @not_the_internet tcp dport {{ {CANARY_TCP_PORTS} }} accept\n\
         \t\toifname \"{card}\" ip daddr @canaries ct state established,related accept\n\
         \t\tiifname \"{card}\" drop\n\
         \t\toifname \"{card}\" drop\n\
         \t}}\n\
         \tchain postrouting {{\n\
         \t\ttype nat hook postrouting priority srcnat; policy accept;\n\
         \t\tip saddr @canaries oifname != \"{card}\" masquerade\n\
         \t}}\n\
         }}\n",
        canaries.join(", ")
    )
}

/// The script that lets the canaries out (`start`) and takes that away
/// (`stop`). Forwarding is on for this PC as a whole, as Docker turns it
/// on too: [`canaries_nft`] drops every forward into or out of the lab
/// card but the canaries'. A packet passes only if every firewall's
/// forward hook accepts it, so where a firewall's forward policy drops, as
/// Docker's does, it gets a rule that accepts the lab card's packets,
/// which canaries.nft has filtered.
fn canaries_script(card: &str) -> String {
    format!(
        "#!/bin/sh\n\
         # The Dukovo Lab's canaries (ADR 0784), written by `ob lab`; a change by\n\
         # hand is lost the next time. {CANARIES_SERVICE} runs it.\n\
         set -eu\n\
         lab='{card}'\n\
         case \"${{1:-start}}\" in\n\
         start)\n    \
             sysctl -q -w net.ipv4.ip_forward=1\n    \
             nft -f {CANARIES_NFT}\n    \
             if command -v iptables >/dev/null 2>&1; then\n        \
                 if iptables -S DOCKER-USER >/dev/null 2>&1; then\n            \
                     chain=DOCKER-USER\n        \
                 elif iptables -S FORWARD | grep -qx -- '-P FORWARD DROP'; then\n            \
                     chain=FORWARD\n        \
                 else\n            \
                     chain=\n        \
                 fi\n        \
                 for way in -i -o; do\n            \
                     if [ -n \"$chain\" ] && ! iptables -C \"$chain\" \"$way\" \"$lab\" -j ACCEPT 2>/dev/null; then\n                \
                         iptables -I \"$chain\" 1 \"$way\" \"$lab\" -j ACCEPT\n            \
                     fi\n        \
                 done\n    \
             fi\n    \
             ;;\n\
         stop)\n    \
             if command -v iptables >/dev/null 2>&1; then\n        \
                 for chain in DOCKER-USER FORWARD; do\n            \
                     for way in -i -o; do\n                \
                         while iptables -D \"$chain\" \"$way\" \"$lab\" -j ACCEPT 2>/dev/null; do :; done\n            \
                     done\n        \
                 done\n    \
             fi\n    \
             nft delete table inet {CANARIES_TABLE} 2>/dev/null || true\n    \
             ;;\n\
         esac\n"
    )
}

/// The service that runs [`canaries_script`] at each boot, after Docker's
/// firewall is there, and takes it away when it is stopped.
fn canaries_service() -> String {
    format!(
        "# The Dukovo Lab's canaries (ADR 0784), written by `ob lab`.\n\
         [Unit]\n\
         Description=A way out of the Dukovo Lab's network for its canaries\n\
         After=network-online.target docker.service\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         RemainAfterExit=yes\n\
         ExecStart=/bin/sh {CANARIES_SCRIPT} start\n\
         ExecStop=/bin/sh {CANARIES_SCRIPT} stop\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    )
}

/// One file to put in place with sudo, unless it is there already.
struct Install {
    from: PathBuf,
    to: PathBuf,
}

/// Sets up the lab network for the real machines in dukovo-lab's machine
/// files (`tool`'s, in `config`), as plain `ob lab` does: nothing without
/// one.
pub fn set_up(ctx: &Ctx, tool: &Path, config: &Path) -> Result<()> {
    let mut list = Command::new(tool);
    list.arg("--config").arg(config).args(["machines", "--json"]);
    let listed = process::output(ctx, &mut list)?;
    let hosts = real_machines(&String::from_utf8_lossy(&listed.stdout))?;
    let Some(first) = hosts.first() else { return Ok(()) };
    for host in &hosts[1..] {
        if (&host.lab_address, &host.tftp, &host.writer)
            != (&first.lab_address, &first.tftp, &first.writer)
        {
            bail!(
                "the machines {} and {} name different lab addresses, TFTP folders or writers; \
                 the lab network has one of each",
                first.name,
                host.name
            );
        }
    }
    let names: Vec<&str> = hosts.iter().map(|host| host.name.as_str()).collect();
    step(&format!("Setting up the lab network for {}", names.join(", ")));
    if !Path::new(DNSMASQ).is_file() {
        return Err(Error::new(format!("the lab network needs dnsmasq, at {DNSMASQ}"))
            .hint("`sudo apt install dnsmasq-base`, then ./ob lab again"));
    }
    if process::find_program("systemctl").is_none() {
        bail!("the lab network runs dnsmasq as a systemd service, and this PC has no systemctl");
    }
    let mut show = Command::new("ip");
    show.args(["-4", "-o", "address", "show"]);
    let shown = process::output(ctx, &mut show)?;
    let mut routes = Command::new("ip");
    routes.args(["-4", "route", "show", "default"]);
    let routed = process::output(ctx, &mut routes)?;
    let card = lab_card(
        &addresses(&String::from_utf8_lossy(&shown.stdout)),
        &default_cards(&String::from_utf8_lossy(&routed.stdout)),
        &first.lab_address,
    )?;

    let canaries: Vec<&str> =
        hosts.iter().filter(|host| host.canary).map(|host| host.address.as_str()).collect();
    if !canaries.is_empty() && !Path::new(NFT).is_file() {
        return Err(Error::new(format!("the lab's canaries need nftables, at {NFT}"))
            .hint("`sudo apt install nftables`, then ./ob lab again"));
    }
    // The card's name goes into a script root runs.
    if !card.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
        bail!("the lab card's name {card:?} is not one ob writes into a script");
    }

    let secure_boot = hosts.iter().any(|host| host.secure_boot);
    let kit = writer_kit(ctx, secure_boot)?;
    let grub = net_grub(ctx)?;
    let signed = if secure_boot { Some(secure::chain(ctx)?) } else { None };
    let staged = ctx.out.join("lab-net");
    let conf = staged.join("dnsmasq.conf");
    std::fs::write(&conf, dnsmasq_conf(&card, &first.lab_address, &first.tftp, &hosts))
        .context(|| format!("writing {}", conf.display()))?;
    let service = staged.join(SERVICE);
    std::fs::write(&service, service_file())
        .context(|| format!("writing {}", service.display()))?;
    let mut files = vec![
        Install { from: grub, to: first.tftp.join(GRUB_FILE) },
        Install { from: conf, to: DNSMASQ_CONF.into() },
        Install { from: service, to: SERVICE_FILE.into() },
    ];
    for name in [KIT_FILE, "vmlinuz", WRITER_INITRD] {
        files.push(Install { from: kit.join(name), to: first.writer.join(name) });
    }
    if let Some(chain) = signed {
        let config = staged.join("signed-grub.cfg");
        std::fs::write(&config, GRUB_SCRIPT).context(|| format!("writing {}", config.display()))?;
        files.push(Install { from: kit.join(SIGNED_KERNEL), to: first.writer.join(SIGNED_KERNEL) });
        files.push(Install { from: chain.shim, to: first.tftp.join(SECURE_SHIM_FILE) });
        files.push(Install { from: chain.grub, to: first.tftp.join(SECURE_GRUB_FILE) });
        files.push(Install { from: config, to: first.tftp.join(SECURE_GRUB_CONFIG) });
    }
    let canary_files = [
        (canaries_nft(&card, &canaries), CANARIES_NFT),
        (canaries_script(&card), CANARIES_SCRIPT),
        (canaries_service(), CANARIES_SERVICE_FILE),
    ];
    if !canaries.is_empty() {
        for (text, to) in &canary_files {
            let from = staged.join(Path::new(to).file_name().unwrap_or_default());
            std::fs::write(&from, text).context(|| format!("writing {}", from.display()))?;
            files.push(Install { from, to: to.into() });
        }
    }
    let changed: Vec<&Install> = files.iter().filter(|file| !same(&file.from, &file.to)).collect();
    let scripts = first.tftp.join(BOOT_SCRIPTS);
    let writable = writable(&scripts);
    if !changed.is_empty() || !writable {
        step("Installing the lab network's files, which takes sudo");
    }
    for file in &changed {
        let mut install = Command::new("sudo");
        install.args(["install", "-D", "-m", "644"]).arg(&file.from).arg(&file.to);
        process::run(ctx, &mut install)?;
    }
    if !writable {
        let mut whoami = Command::new("id");
        whoami.arg("-un");
        let user =
            String::from_utf8_lossy(&process::output(ctx, &mut whoami)?.stdout).trim().to_string();
        let mut folder = Command::new("sudo");
        folder.args(["install", "-d", "-m", "755", "-o", &user]).arg(&scripts);
        process::run(ctx, &mut folder)?;
    }
    let service_changed = changed.iter().any(|file| {
        file.to.as_path() == Path::new(DNSMASQ_CONF) || file.to.as_path() == Path::new(SERVICE_FILE)
    });
    if service_changed {
        for args in [
            &["systemctl", "daemon-reload"][..],
            &["systemctl", "enable", SERVICE],
            &["systemctl", "restart", SERVICE],
        ] {
            process::run(ctx, Command::new("sudo").args(args))?;
        }
    } else {
        let mut active = Command::new("systemctl");
        active.args(["is-active", "--quiet", SERVICE]);
        if !process::status(ctx, &mut active)?.success() {
            step("Starting dnsmasq for the lab network, which takes sudo");
            process::run(ctx, Command::new("sudo").args(["systemctl", "start", SERVICE]))?;
        }
    }
    let canaries_changed = changed
        .iter()
        .any(|file| canary_files.iter().any(|(_, to)| file.to.as_path() == Path::new(to)));
    if canaries.is_empty() {
        take_canaries_out(ctx)?;
    } else if canaries_changed {
        step("Letting the lab's canaries out through this PC, which takes sudo");
        for args in [
            &["systemctl", "daemon-reload"][..],
            &["systemctl", "enable", CANARIES_SERVICE],
            &["systemctl", "restart", CANARIES_SERVICE],
        ] {
            process::run(ctx, Command::new("sudo").args(args))?;
        }
    } else {
        let mut active = Command::new("systemctl");
        active.args(["is-active", "--quiet", CANARIES_SERVICE]);
        if !process::status(ctx, &mut active)?.success() {
            step("Letting the lab's canaries out through this PC, which takes sudo");
            process::run(ctx, Command::new("sudo").args(["systemctl", "start", CANARIES_SERVICE]))?;
        }
    }
    eprintln!(
        "    note: dnsmasq answers on {card} alone, for {}; `dukovo-lab machines check` checks \
         the rest",
        names.join(", ")
    );
    let canary_names: Vec<&str> =
        hosts.iter().filter(|host| host.canary).map(|host| host.name.as_str()).collect();
    if !canary_names.is_empty() {
        eprintln!(
            "    note: {} reach DNS, time and HTTPS on the internet through this PC, and \
             nothing else leaves the lab network",
            canary_names.join(", ")
        );
    }
    Ok(())
}

/// Takes the canaries' way out away, once no machine file names a
/// canary: the service's stop takes the table and the firewall's rules
/// away, and its files go.
fn take_canaries_out(ctx: &Ctx) -> Result<()> {
    if !Path::new(CANARIES_SERVICE_FILE).exists() {
        return Ok(());
    }
    step("Closing the lab network's way out, as no canary is left, which takes sudo");
    process::run(
        ctx,
        Command::new("sudo").args(["systemctl", "disable", "--now", CANARIES_SERVICE]),
    )?;
    process::run(
        ctx,
        Command::new("sudo").args([
            "rm",
            "-f",
            CANARIES_SERVICE_FILE,
            CANARIES_SCRIPT,
            CANARIES_NFT,
        ]),
    )?;
    process::run(ctx, Command::new("sudo").args(["systemctl", "daemon-reload"]))
}

/// Whether `to` holds what `from` does.
fn same(from: &Path, to: &Path) -> bool {
    match (std::fs::read(from), std::fs::read(to)) {
        (Ok(from), Ok(to)) => from == to,
        _ => false,
    }
}

/// Whether this user can write in `folder`.
fn writable(folder: &Path) -> bool {
    let probe = folder.join(".ob-lab-probe");
    let wrote = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    wrote
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The TFTP folder, as dukovo-lab's machine files have it unless they
    /// say otherwise.
    const DEFAULT_TFTP: &str = "/srv/dukovo-lab/tftp";

    fn host(name: &str, mac: &str, address: &str) -> Host {
        Host {
            name: name.into(),
            secure_boot: false,
            mac: mac.into(),
            address: address.into(),
            lab_address: "10.77.0.1".into(),
            tftp: DEFAULT_TFTP.into(),
            writer: "/srv/dukovo-lab/writer".into(),
            canary: false,
        }
    }

    #[test]
    fn reads_the_real_machines_from_dukovo_labs_list() {
        let json = r#"{"machines": [
            {"name": "qemu", "driver": "qemu", "qemu": {}},
            {"name": "optiplex", "driver": "amt", "amt": {
                "address": "10.77.0.10", "mac": "AA:BB:CC:00:11:22", "machine_address": "10.77.0.2",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer", "password_file": "p"}}]}"#;
        assert_eq!(
            real_machines(json).unwrap(),
            [host("optiplex", "aa:bb:cc:00:11:22", "10.77.0.2")]
        );
        let placeholder = json.replace("AA:BB:CC:00:11:22", "00:00:00:00:00:00");
        let err = real_machines(&placeholder).unwrap_err().to_string();
        assert!(err.contains("put in its network card's MAC address"), "{err}");
        assert!(real_machines(r#"{"machines": []}"#).unwrap().is_empty());
        // A plug machine boots from the lab network too, by its own settings.
        let with_plug = json.replace(
            "]}",
            r#", {"name": "m75q", "driver": "plug", "plug": {
                "shelly": "192.168.1.3", "mac": "04:7B:CB:45:B6:ED", "machine_address": "10.77.0.3",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer"}}]}"#,
        );
        assert_eq!(
            real_machines(&with_plug).unwrap(),
            [
                host("m75q", "04:7b:cb:45:b6:ed", "10.77.0.3"),
                host("optiplex", "aa:bb:cc:00:11:22", "10.77.0.2"),
            ]
        );
        // So does a server whose BMC the redfish driver asks for a network
        // boot: its MAC is the card it boots from, not the BMC's own.
        let with_server = with_plug.replace(
            "]}",
            r#", {"name": "r740-1", "driver": "redfish", "redfish": {
                "address": "10.77.0.11", "user": "root", "password_file": "p",
                "mac": "24:6E:96:D8:A4:E5", "machine_address": "10.77.0.7",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer"}}]}"#,
        );
        assert_eq!(
            real_machines(&with_server).unwrap(),
            [
                host("m75q", "04:7b:cb:45:b6:ed", "10.77.0.3"),
                host("optiplex", "aa:bb:cc:00:11:22", "10.77.0.2"),
                host("r740-1", "24:6e:96:d8:a4:e5", "10.77.0.7"),
            ]
        );
    }

    #[test]
    fn finds_the_lab_card_and_refuses_the_home_one() {
        let shown = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever\n\
                     2: wlp2s0    inet 192.168.1.20/24 brd 192.168.1.255 scope global dynamic wlp2s0\n\
                     3: enp3s0    inet 10.77.0.1/24 brd 10.77.0.255 scope global noprefixroute enp3s0\n";
        let routes = "default via 192.168.1.1 dev wlp2s0 proto dhcp src 192.168.1.20 metric 600\n";
        let (shown, routes) = (addresses(shown), default_cards(routes));
        assert_eq!(shown.len(), 3);
        assert_eq!(routes, ["wlp2s0"]);
        assert_eq!(lab_card(&shown, &routes, "10.77.0.1").unwrap(), "enp3s0");
        let err = lab_card(&shown, &routes, "10.77.0.5").unwrap_err().to_string();
        assert!(err.contains("no network card"), "{err}");
        let home = default_cards("default via 10.77.0.254 dev enp3s0\n");
        let err = lab_card(&shown, &home, "10.77.0.1").unwrap_err().to_string();
        assert!(err.contains("default route"), "{err}");
        let wide = addresses("3: enp3s0    inet 10.77.0.1/16 scope global enp3s0\n");
        assert!(lab_card(&wide, &[], "10.77.0.1").unwrap_err().to_string().contains("/16"));
    }

    #[test]
    fn the_kit_of_a_lab_with_secure_boot_machines_names_the_signed_kernel() {
        let kit = kit_file(true);
        assert!(
            kit.contains("kernel = \"vmlinuz\"\nsigned_kernel = \"vmlinuz-signed\"\n"),
            "{kit}"
        );
        assert!(kit.contains("initrd = \"lab-writer.cpio\"\n"));
    }

    #[test]
    fn a_machine_file_that_says_secure_boot_marks_its_host() {
        let json = r#"{"machines": [
            {"name": "optiplex", "driver": "amt", "secure_boot": true, "amt": {
                "address": "10.77.0.10", "mac": "AA:BB:CC:00:11:22", "machine_address": "10.77.0.2",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer", "password_file": "p"}},
            {"name": "m75q", "driver": "plug", "plug": {
                "shelly": "192.168.1.3", "mac": "04:7B:CB:45:B6:ED", "machine_address": "10.77.0.3",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer"}}]}"#;
        let hosts = real_machines(json).unwrap();
        let marked: Vec<(&str, bool)> =
            hosts.iter().map(|host| (host.name.as_str(), host.secure_boot)).collect();
        assert_eq!(marked, [("m75q", false), ("optiplex", true)]);
    }

    #[test]
    fn dnsmasq_hands_a_secure_boot_machine_the_signed_shim_and_the_others_the_network_grub() {
        let mut secure = host("optiplex", "aa:bb:cc:00:11:22", "10.77.0.2");
        secure.secure_boot = true;
        let hosts = [host("m75q", "04:7b:cb:45:b6:ed", "10.77.0.3"), secure];
        let conf = dnsmasq_conf("enp3s0", "10.77.0.1", Path::new(DEFAULT_TFTP), &hosts);
        for line in [
            "dhcp-host=04:7b:cb:45:b6:ed,10.77.0.3,m75q\n",
            "dhcp-host=aa:bb:cc:00:11:22,set:secureboot,10.77.0.2,optiplex\n",
            "dhcp-boot=tag:efi-x86_64,tag:!secureboot,dukovo-lab/grubx64.efi\n",
            "dhcp-boot=tag:efi-x86_64,tag:secureboot,dukovo-lab/secure/shimx64.efi\n",
            "tftp-root=/srv/dukovo-lab/tftp\n",
        ] {
            assert!(conf.contains(line), "no {line:?} in:\n{conf}");
        }
        // Without such a machine the one boot file line is the only one.
        let plain = dnsmasq_conf("enp3s0", "10.77.0.1", Path::new(DEFAULT_TFTP), &hosts[..1]);
        assert_eq!(plain.matches("dhcp-boot=").count(), 1, "{plain}");
        assert!(!plain.contains("secure"), "{plain}");
    }

    #[test]
    fn the_signed_grub_reads_the_same_script_as_the_network_grub_and_beside_the_shim() {
        let folder = |file: &str| Path::new(file).parent().unwrap().to_path_buf();
        assert_eq!(folder(SECURE_SHIM_FILE), folder(SECURE_GRUB_FILE));
        assert!(SECURE_GRUB_FILE.ends_with("/grubx64.efi") && SECURE_GRUB_FILE != GRUB_FILE);
        assert_eq!(SECURE_GRUB_CONFIG, "grub/grub.cfg");
        assert!(GRUB_SCRIPT.starts_with("source (tftp)/dukovo-lab/boot/${net_default_mac}.cfg"));
    }

    #[test]
    fn dnsmasq_answers_the_lab_card_and_its_machines_alone() {
        let hosts = [host("optiplex", "aa:bb:cc:00:11:22", "10.77.0.2")];
        let conf = dnsmasq_conf("enp3s0", "10.77.0.1", Path::new(DEFAULT_TFTP), &hosts);
        for line in [
            "port=0\n",
            "interface=enp3s0\n",
            "bind-dynamic\n",
            "dhcp-range=10.77.0.0,static,255.255.255.0,1h\n",
            "dhcp-host=aa:bb:cc:00:11:22,10.77.0.2,optiplex\n",
            "dhcp-option=3\n",
            "dhcp-option=6\n",
            "dhcp-boot=tag:efi-x86_64,dukovo-lab/grubx64.efi\n",
            "enable-tftp=enp3s0\n",
            "tftp-root=/srv/dukovo-lab/tftp\n",
        ] {
            assert!(conf.contains(line), "no {line:?} in:\n{conf}");
        }
        assert!(service_file().contains(&format!("--conf-file={DNSMASQ_CONF}")));
    }

    #[test]
    fn a_canary_alone_is_told_this_pc_is_its_router_and_given_a_dns_server() {
        let json = r#"{"machines": [
            {"name": "optiplex-4", "driver": "plug", "role": "canary", "plug": {
                "shelly": "192.168.1.6", "mac": "18:66:DA:1F:E0:6F", "machine_address": "10.77.0.6",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer"}},
            {"name": "optiplex-2", "driver": "plug", "plug": {
                "shelly": "192.168.1.4", "mac": "18:66:da:00:00:02", "machine_address": "10.77.0.4",
                "lab_address": "10.77.0.1", "tftp": "/srv/dukovo-lab/tftp",
                "writer": "/srv/dukovo-lab/writer"}}]}"#;
        let hosts = real_machines(json).unwrap();
        assert_eq!(hosts.iter().map(|host| host.canary).collect::<Vec<_>>(), [false, true]);
        let conf = dnsmasq_conf("enp3s0", "10.77.0.1", Path::new(DEFAULT_TFTP), &hosts);
        assert!(conf.contains("dhcp-host=18:66:da:00:00:02,10.77.0.4,optiplex-2\n"), "{conf}");
        assert!(conf.contains("dhcp-host=18:66:da:1f:e0:6f,set:canary,10.77.0.6,optiplex-4\n"));
        // The tagged options come after the ones that send none.
        let none = conf.find("dhcp-option=3\n").unwrap();
        let router = conf.find("dhcp-option=tag:canary,option:router,10.77.0.1\n").unwrap();
        assert!(none < router, "{conf}");
        assert!(
            conf.contains("dhcp-option=tag:canary,option:dns-server,9.9.9.9,149.112.112.112\n")
        );
        let tests_only = dnsmasq_conf("enp3s0", "10.77.0.1", Path::new(DEFAULT_TFTP), &hosts[..1]);
        assert!(!tests_only.contains("tag:canary"), "{tests_only}");
    }

    #[test]
    fn the_canaries_table_lets_them_alone_out_and_drops_the_rest_of_the_lab_cards_forwards() {
        let table = canaries_nft("enp3s0", &["10.77.0.6", "10.77.0.8"]);
        // Loading it again replaces it.
        assert!(table.starts_with(
            "# The Dukovo Lab's canaries (ADR 0784), written by `ob lab` from\n\
             # dukovo-lab's machine files; a change by hand is lost the next time.\n\
             table inet dukovo_lab_canaries\n\
             delete table inet dukovo_lab_canaries\n\
             table inet dukovo_lab_canaries {\n"
        ));
        for line in [
            "\t\telements = { 10.77.0.6, 10.77.0.8 }\n",
            "\t\tiifname \"enp3s0\" ip saddr @canaries ip daddr != @not_the_internet udp dport { 53, 123 } accept\n",
            "\t\tiifname \"enp3s0\" ip saddr @canaries ip daddr != @not_the_internet tcp dport { 53, 443, 4460 } accept\n",
            "\t\toifname \"enp3s0\" ip daddr @canaries ct state established,related accept\n",
            "\t\tip saddr @canaries oifname != \"enp3s0\" masquerade\n",
        ] {
            assert!(table.contains(line), "no {line:?} in:\n{table}");
        }
        // The drops come after every accept.
        let last_accept = table.rfind(" accept\n").unwrap();
        assert!(table.find("\t\tiifname \"enp3s0\" drop\n").unwrap() > last_accept);
        assert!(table.find("\t\toifname \"enp3s0\" drop\n").unwrap() > last_accept);
        assert!(table.contains("192.168.0.0/16"), "the home network is not the internet");
    }

    #[test]
    fn the_canaries_service_starts_after_dockers_firewall_and_stops_by_the_script() {
        let script = canaries_script("enp3s0");
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("lab='enp3s0'\n"));
        assert!(script.contains("nft -f /etc/dukovo-lab/canaries.nft\n"));
        assert!(script.contains("iptables -S DOCKER-USER"));
        assert!(script.contains("nft delete table inet dukovo_lab_canaries"));
        // Stopping takes the firewall's accepts away before the table.
        let stop = script.find("stop)").unwrap();
        assert!(
            script[stop..].find("iptables -D").unwrap()
                < script[stop..].find("nft delete").unwrap()
        );
        let service = canaries_service();
        assert!(service.contains("After=network-online.target docker.service\n"));
        assert!(service.contains("ExecStart=/bin/sh /etc/dukovo-lab/canaries.sh start\n"));
        assert!(service.contains("ExecStop=/bin/sh /etc/dukovo-lab/canaries.sh stop\n"));
        assert!(service.contains("RemainAfterExit=yes\n"));
    }

    #[test]
    fn the_writers_kit_is_one_dukovo_lab_reads() {
        let kit = kit_file(false);
        assert!(kit.contains("kernel = \"vmlinuz\"\n"));
        assert!(!kit.contains("signed_kernel"), "{kit}");
        assert!(kit.contains("initrd = \"lab-writer.cpio\"\n"));
        // dukovo-lab's kits name the first serial port.
        assert!(kit.contains("cmdline = \"console=ttyS0 "), "{kit}");
        let cpio = initramfs(b"INIT", &[("00-ahci.ko.zst".into(), b"MOD".to_vec())]);
        let text = String::from_utf8_lossy(&cpio);
        for name in ["dev/console", "init", "modules/00-ahci.ko.zst", "TRAILER!!!"] {
            assert!(text.contains(name), "no {name} in the initramfs");
        }
    }
}
