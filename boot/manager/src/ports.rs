// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which serial ports the text menu runs on, and how they are programmed
//! (design 3.6.7).
//!
//! The ports come from `serial.env` as GRUB names them (`com0` to `com3`,
//! `pci,BB:DD.F`), or from the defaults of `installed.cfg.in`, `live.cfg.in`
//! and `grub.cfg.in` for what the partition starts. [`Spcr`] reads the two
//! fields of ACPI's SPCR table the boot manager needs, from the offsets
//! `kernel/lib/acpi/src/spcr.rs` documents. The program (`serial.rs`) opens
//! what [`wanted`] lists and passes over every port that does not answer.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use slots::serial::{self, MenuPort};

use crate::plan::Kind;

/// The I/O ports of COM1 to COM4, which GRUB's `ns8250` uses for `com0` to
/// `com3`.
pub const COM_BASES: [u16; 4] = [0x3F8, 0x2F8, 0x3E8, 0x2E8];

/// The speed a port runs at when nothing says another, and the clock a
/// 16550's divisor divides.
pub const DEFAULT_SPEED: u32 = 115_200;

/// Where Intel AMT's Serial-over-LAN port is on boards that have it.
const AMT: PortName = PortName::Pci { bus: 0x00, device: 0x16, function: 3 };

/// A port the menu may run on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortName {
    /// `com<n>`, from 0: the 16550 at [`COM_BASES`]`[n]`.
    Com(u8),
    /// `pci,BB:DD.F`: the PCI UART at that place.
    Pci {
        /// The bus.
        bus: u8,
        /// The device.
        device: u8,
        /// The function.
        function: u8,
    },
    /// The port ACPI's SPCR table names, which the stick adds last.
    Spcr,
}

impl PortName {
    /// The port GRUB's `name` names, if it is one the boot manager runs.
    #[must_use]
    pub fn parse(name: &str) -> Option<PortName> {
        if let Some(number) = name.strip_prefix("com") {
            let number: u8 =
                number.parse().ok().filter(|&number| usize::from(number) < COM_BASES.len())?;
            return Some(PortName::Com(number));
        }
        let place = name.strip_prefix("pci,")?;
        let (bus, rest) = place.split_once(':')?;
        let (device, function) = rest.split_once('.')?;
        let hex = |text: &str, digits: usize| {
            (text.len() == digits).then(|| u8::from_str_radix(text, 16).ok()).flatten()
        };
        Some(PortName::Pci {
            bus: hex(bus, 2)?,
            device: hex(device, 2)?,
            function: hex(function, 1)?,
        })
    }

    /// The name in the words GRUB uses, for messages.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            PortName::Com(number) => format!("com{number}"),
            PortName::Pci { bus, device, function } => {
                format!("pci,{bus:02x}:{device:02x}.{function:x}")
            }
            PortName::Spcr => String::from("the SPCR port"),
        }
    }
}

/// A port and the speed to run it at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The port.
    pub name: PortName,
    /// Its speed in baud.
    pub speed: u32,
}

/// The ports the text menu runs on, in the order the menu lists them: those
/// of `serial.env` when the partition has the file, else the defaults of
/// the kind of start. The SPCR port of the stick's menu comes without a
/// speed here; [`Spcr::speed`] gives it.
#[must_use]
pub fn wanted(kind: Kind, settings: Option<&serial::Settings>) -> Vec<Wanted> {
    let at_default = |name| Wanted { name, speed: DEFAULT_SPEED };
    match (kind, settings) {
        (Kind::Installed, Some(settings)) => settings.menu.iter().filter_map(menu_port).collect(),
        (Kind::Installed, None) => [PortName::Com(0), AMT].map(at_default).to_vec(),
        (Kind::Live, _) => [0, 1, 2, 3]
            .map(PortName::Com)
            .into_iter()
            .chain([AMT, PortName::Spcr])
            .map(at_default)
            .collect(),
        (Kind::Tests, _) => Vec::from([at_default(PortName::Com(0))]),
    }
}

fn menu_port(port: &MenuPort) -> Option<Wanted> {
    Some(Wanted { name: PortName::parse(&port.grub)?, speed: port.speed })
}

/// The memory test's console flag: `installed.cfg.in`'s rule, the first of
/// the menu's ports that is `com0` to `com3` and answered. `answered` lists
/// the ports that answered, in the menu's order.
#[must_use]
pub fn memtest_console(answered: &[Wanted]) -> String {
    answered
        .iter()
        .find_map(|port| match port.name {
            PortName::Com(number) => Some(format!("console=ttyS{number},{}", port.speed)),
            _ => None,
        })
        .unwrap_or_default()
}

/// The registers a 16550 needs for `speed`: the divisor of the latch, which
/// the kernel's UART driver rounds the same way. None for a speed the
/// divisor cannot give.
#[must_use]
pub fn divisor(speed: u32) -> Option<u16> {
    if speed == 0 {
        return None;
    }
    let divisor = u16::try_from((DEFAULT_SPEED + speed / 2) / speed).ok().filter(|&d| d > 0)?;
    let given = DEFAULT_SPEED / u32::from(divisor);
    (given.abs_diff(speed) * 100 <= speed * 3).then_some(divisor)
}

/// What the boot manager reads of ACPI's SPCR table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spcr {
    /// The first I/O port of the port's registers, when they are in I/O
    /// space.
    pub io_port: Option<u16>,
    /// The port's PCI function as bus, device and function, when the table
    /// says it is on PCI.
    pub pci: Option<(u8, u8, u8)>,
    /// The speed in baud; the firmware's own, 115200 by default, when the
    /// table leaves it as it was.
    pub speed: u32,
}

/// The interface types of a 16550: full, a subset, and one accessed as its
/// address says.
const UART_16550: [u8; 3] = [0x00, 0x01, 0x12];

impl Spcr {
    /// The fields of the table `bytes`, or none when it is not an SPCR of a
    /// 16550.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Spcr> {
        if bytes.get(..4)? != b"SPCR" || bytes.len() < 59 {
            return None;
        }
        if !UART_16550.contains(&bytes[36]) {
            return None;
        }
        // The Generic Address Structure at 40: its space (1 is I/O) and
        // the address at 44.
        let in_io = bytes[40] == 1;
        let address = u64::from_le_bytes(bytes[44..52].try_into().ok()?);
        let io_port = u16::try_from(address).ok().filter(|_| in_io);
        let speed = match bytes[58] {
            3 => 9600,
            4 => 19_200,
            6 => 57_600,
            _ => DEFAULT_SPEED,
        };
        let pci = match (bytes.get(64..66), bytes.get(68..71)) {
            (Some(&[low, high]), Some(&[bus, device, function]))
                if u16::from_le_bytes([low, high]) != 0xFFFF =>
            {
                Some((bus, device, function))
            }
            _ => None,
        };
        Some(Spcr { io_port, pci, speed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(ports: &[(&str, u32)]) -> serial::Settings {
        serial::Settings::new(
            ports.iter().map(|&(grub, speed)| MenuPort { grub: grub.into(), speed }).collect(),
        )
    }

    #[test]
    fn grub_names_are_read_and_written_back() {
        assert_eq!(PortName::parse("com0"), Some(PortName::Com(0)));
        assert_eq!(PortName::parse("com3"), Some(PortName::Com(3)));
        assert_eq!(
            PortName::parse("pci,00:16.3"),
            Some(PortName::Pci { bus: 0, device: 0x16, function: 3 })
        );
        assert_eq!(
            PortName::parse("pci,0a:1f.7").map(PortName::label).as_deref(),
            Some("pci,0a:1f.7")
        );
        for odd in ["com4", "com", "com-1", "pci,0:16.3", "pci,00:16", "pci,00:16.33", "usb0", ""] {
            assert_eq!(PortName::parse(odd), None, "{odd}");
        }
    }

    #[test]
    fn an_installed_system_goes_by_serial_env_else_com1_and_amt() {
        let ports =
            wanted(Kind::Installed, Some(&menu(&[("com1", 57_600), ("pci,00:16.3", 9600)])));
        assert_eq!(
            ports,
            [Wanted { name: PortName::Com(1), speed: 57_600 }, Wanted { name: AMT, speed: 9600 },]
        );
        let ports = wanted(Kind::Installed, None);
        assert_eq!(ports.iter().map(|port| port.name).collect::<Vec<_>>(), [PortName::Com(0), AMT]);
        assert!(ports.iter().all(|port| port.speed == 115_200));
    }

    #[test]
    fn a_name_the_boot_manager_cannot_run_is_left_out() {
        let ports = wanted(Kind::Installed, Some(&menu(&[("com9", 9600), ("com2", 9600)])));
        assert_eq!(ports, [Wanted { name: PortName::Com(2), speed: 9600 }]);
    }

    #[test]
    fn the_stick_has_com1_to_com4_amt_and_the_spcr_port_last() {
        let names: Vec<_> = wanted(Kind::Live, None).iter().map(|port| port.name).collect();
        assert_eq!(
            names,
            [
                PortName::Com(0),
                PortName::Com(1),
                PortName::Com(2),
                PortName::Com(3),
                AMT,
                PortName::Spcr
            ]
        );
    }

    #[test]
    fn a_test_image_has_com1() {
        let names: Vec<_> = wanted(Kind::Tests, None).iter().map(|port| port.name).collect();
        assert_eq!(names, [PortName::Com(0)]);
    }

    #[test]
    fn the_memory_test_goes_by_the_first_com_port_that_answered() {
        let answered = [
            Wanted { name: AMT, speed: 115_200 },
            Wanted { name: PortName::Com(2), speed: 57_600 },
            Wanted { name: PortName::Com(0), speed: 115_200 },
        ];
        assert_eq!(memtest_console(&answered), "console=ttyS2,57600");
        assert_eq!(memtest_console(&answered[..1]), "");
        assert_eq!(memtest_console(&[]), "");
    }

    #[test]
    fn divisors_are_rounded_and_refused_when_too_far_off() {
        assert_eq!(divisor(115_200), Some(1));
        assert_eq!(divisor(57_600), Some(2));
        assert_eq!(divisor(9600), Some(12));
        assert_eq!(divisor(300), Some(384));
        assert_eq!(divisor(0), None);
        assert_eq!(divisor(200_000), None);
    }

    fn table(interface: u8, space: u8, address: u64, baud: u8, pci: Option<[u8; 3]>) -> Vec<u8> {
        let mut bytes = alloc::vec![0u8; 80];
        bytes[..4].copy_from_slice(b"SPCR");
        bytes[36] = interface;
        bytes[40] = space;
        bytes[44..52].copy_from_slice(&address.to_le_bytes());
        bytes[58] = baud;
        bytes[64..66].copy_from_slice(&0xFFFFu16.to_le_bytes());
        if let Some([bus, device, function]) = pci {
            bytes[64..66].copy_from_slice(&0x8086u16.to_le_bytes());
            bytes[68..71].copy_from_slice(&[bus, device, function]);
        }
        bytes
    }

    #[test]
    fn spcr_gives_the_io_port_and_the_speed() {
        let spcr = Spcr::parse(&table(0, 1, 0x3F8, 7, None)).unwrap();
        assert_eq!(spcr, Spcr { io_port: Some(0x3F8), pci: None, speed: 115_200 });
        assert_eq!(Spcr::parse(&table(1, 1, 0x2F8, 6, None)).unwrap().speed, 57_600);
        assert_eq!(Spcr::parse(&table(0x12, 1, 0x2F8, 3, None)).unwrap().speed, 9600);
    }

    #[test]
    fn spcr_with_no_speed_runs_at_the_default_and_memory_registers_have_no_io_port() {
        let spcr = Spcr::parse(&table(0, 0, 0xFE03_0000, 0, Some([0, 0x16, 3]))).unwrap();
        assert_eq!(spcr, Spcr { io_port: None, pci: Some((0, 0x16, 3)), speed: 115_200 });
    }

    #[test]
    fn spcr_of_something_that_is_not_a_16550_or_not_a_table_is_refused() {
        assert_eq!(Spcr::parse(&table(3, 1, 0x3F8, 7, None)), None);
        let mut other = table(0, 1, 0x3F8, 7, None);
        other[..4].copy_from_slice(b"DBG2");
        assert_eq!(Spcr::parse(&other), None);
        assert_eq!(Spcr::parse(&table(0, 1, 0x3F8, 7, None)[..40]), None);
        assert_eq!(Spcr::parse(&[]), None);
    }
}
