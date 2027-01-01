// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which serial ports have a console at this start, and the line each runs
//! at (ADRs 0318, 0480 and 0481): what serial-console(8) keeps its consoles
//! by and what unlock-root(8) asks for the passphrase on, before any console
//! is there.
//!
//! [`choose`] reads the kernel's command line, [`open_line`] opens a port as
//! a new terminal is. When a port has nothing on it, `serial` shows what was
//! chosen at this start.

use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use crate::terminal::{self, When};

/// The kernel flag that asks for a console, with a port's name and
/// Linux's options after a comma: `console=ttyS1,57600n8`.
pub const FLAG: &str = "console=";

/// The kernel flag that gives every port a console, which offers the
/// installer under `install` (ADR 0481).
const ANY: &str = "serial-console=any";

/// The kernel flag that keeps the firmware's console port from being a
/// console when no `console=` is given.
const SPCR_OFF: &str = "spcr=off";

/// How `console=ttyS0,…` asks the line to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// The speed, as its termios code: `B115200`, one of [`SPEEDS`].
    speed: libc::speed_t,
    /// The parity's control flags: none, `PARENB`, or `PARENB | PARODD`.
    parity: libc::tcflag_t,
    /// The character size's: `CS7` or `CS8`.
    size: libc::tcflag_t,
}

impl Format {
    /// 115200n8: what GRUB and the kernel's log run the line at.
    pub const DEFAULT: Format = Format { speed: libc::B115200, parity: 0, size: libc::CS8 };

    /// Linux's console options for the line, whole: `57600n8`.
    pub fn options(self) -> String {
        let baud = SPEEDS.iter().find(|(_, code)| *code == self.speed).map_or(0, |(baud, _)| *baud);
        let parity = match self.parity {
            0 => 'n',
            parity if parity & libc::PARODD != 0 => 'o',
            _ => 'e',
        };
        let bits = if self.size == libc::CS7 { '7' } else { '8' };
        format!("{baud}{parity}{bits}")
    }
}

/// The speeds the PC's serial port runs at, in baud, with their codes:
/// a 16550 divides 115200 baud by a whole number.
const SPEEDS: &[(u32, libc::speed_t)] = &[
    (300, libc::B300),
    (600, libc::B600),
    (1200, libc::B1200),
    (2400, libc::B2400),
    (4800, libc::B4800),
    (9600, libc::B9600),
    (19200, libc::B19200),
    (38400, libc::B38400),
    (57600, libc::B57600),
    (115_200, libc::B115200),
];

/// A serial port a `console=` flag names, and how it asks the port to
/// run.
#[derive(Debug, PartialEq, Eq)]
pub struct Asked {
    /// The port's name: `ttyS1`.
    pub name: String,
    /// Its format, or why its options are not one.
    pub format: Result<Format, String>,
}

impl Asked {
    /// The options the port runs at: its format's, or 115200n8 when its
    /// own were not readable.
    pub fn options(&self) -> String {
        self.format.as_ref().copied().unwrap_or(Format::DEFAULT).options()
    }
}

/// The serial ports the kernel flags of command line `line`, those before
/// a lone `--`, ask for consoles on: each `console=ttyS<n>`, with the
/// options of its last flag, as on Linux, in the order of their last
/// flags. The last is the primary console if it is a serial port's.
pub fn consoles(line: &str) -> Vec<Asked> {
    let mut asked: Vec<Asked> = Vec::new();
    let flags = line.split_whitespace().take_while(|word| *word != "--");
    for value in flags.filter_map(|word| word.strip_prefix(FLAG)) {
        let (name, options) = match value.split_once(',') {
            Some((name, options)) => (name, Some(options)),
            None => (value, None),
        };
        if !is_serial_port(name) {
            continue;
        }
        let format = options.map_or(Ok(Format::DEFAULT), |options| format_of(name, options));
        asked.retain(|earlier| earlier.name != name);
        asked.push(Asked { name: name.to_string(), format });
    }
    asked
}

/// Whether `name` is a serial port's, as the kernel names them: `ttyS`
/// and a number, with no leading zero.
fn is_serial_port(name: &str) -> bool {
    name.strip_prefix("ttyS").is_some_and(|digits| {
        !digits.is_empty()
            && digits.bytes().all(|byte| byte.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'))
    })
}

/// Which serial ports serial-console keeps a console on, and why.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    /// `serial-console=any`: every port, none of them the primary console.
    Any(Vec<Asked>),
    /// The ports the `console=` flags name.
    Flags(Vec<Asked>),
    /// The port the firmware sends its console to, which is no primary
    /// console.
    Firmware(Asked),
    /// No port: the serial console has nothing to do.
    Nothing,
}

/// The ports to keep a console on, by the kernel flags of command line
/// `line`, among the serial `ports` the kernel lists, by number, each with
/// the options of its line if the firmware sends its console there.
///
/// A `console=` flag of any kind, a screen's too, and `spcr=off` keep the
/// firmware's port from being a console, as they do in the kernel
/// (`CommandLine::firmware_console`), so that the line the kernel runs the
/// port at and the one its console runs at agree.
pub fn choose(line: &str, ports: &[(String, Option<String>)]) -> Choice {
    let console_flag =
        line.split_whitespace().take_while(|word| *word != "--").any(|word| word.starts_with(FLAG));
    let firmware = !console_flag && !has_flag(line, SPCR_OFF);
    let at_firmware_line = |name: &str, options: &str| Asked {
        name: name.to_string(),
        format: format_of(name, options),
    };
    // Rescue runs on the primary console alone.
    if has_flag(line, ANY) && !words(line).any(|word| word.starts_with("rescue=")) {
        let every = ports.iter().map(|(name, options)| match options {
            Some(options) if firmware => at_firmware_line(name, options),
            _ => Asked { name: name.clone(), format: Ok(Format::DEFAULT) },
        });
        return Choice::Any(every.collect());
    }
    let asked = consoles(line);
    if !asked.is_empty() {
        return Choice::Flags(asked);
    }
    if firmware
        && let Some((name, Some(options))) = ports.iter().find(|(_, options)| options.is_some())
    {
        return Choice::Firmware(at_firmware_line(name, options));
    }
    Choice::Nothing
}

/// Whether the kernel flags of command line `line` make serial port
/// `name` the primary console: the last `console=` is its.
pub fn is_primary(line: &str, name: &str) -> bool {
    let flags = line.split_whitespace().take_while(|word| *word != "--");
    flags
        .filter_map(|word| word.strip_prefix(FLAG))
        .last()
        .is_some_and(|value| value.split_once(',').map_or(value, |(port, _)| port) == name)
}

/// The format Linux's console options `options` for port `name` give:
/// the speed in baud, then optionally the parity, `n`, `o` or `e`, and
/// the data bits, `7` or `8`, as in `115200n8`. A final `r`, RTS/CTS flow
/// control, is passed over: the PC's serial ports do none (ADR 0318).
pub fn format_of(name: &str, options: &str) -> Result<Format, String> {
    let flag = format!("{FLAG}{name}");
    let flag = flag.as_str();
    let digits = options.find(|c: char| !c.is_ascii_digit()).unwrap_or(options.len());
    let (speed, rest) = options.split_at(digits);
    let speed = speed
        .parse::<u32>()
        .ok()
        .and_then(|baud| SPEEDS.iter().find(|(speed, _)| *speed == baud))
        .map(|(_, code)| *code)
        .ok_or_else(|| {
            format!("{flag},{options}: the speed must be one of 300, 600, 1200, ... 57600, 115200")
        })?;
    let mut rest = rest.chars();
    let parity = match rest.next() {
        None | Some('n') => 0,
        Some('o') => libc::PARENB | libc::PARODD,
        Some('e') => libc::PARENB,
        Some(other) => {
            return Err(format!("{flag},{options}: the parity must be n, o or e, not {other}"));
        }
    };
    let size = match rest.next() {
        None | Some('8') => libc::CS8,
        Some('7') => libc::CS7,
        Some(other) => {
            return Err(format!("{flag},{options}: the data bits must be 7 or 8, not {other}"));
        }
    };
    // Only flow control may follow, which is passed over.
    let flow: String = rest.collect();
    if !flow.is_empty() && flow != "r" {
        return Err(format!("{flag},{options}: more than a speed, a parity, data bits and r"));
    }
    Ok(Format { speed, parity, size })
}

/// Sets the line as a new terminal is, at `format`'s speed and character
/// format: what the last session changed, a program left in raw mode or
/// a stty(1), is undone.
pub fn set_line(line: impl AsFd, format: Format) -> io::Result<()> {
    let settings = new_terminal(terminal::attributes(&line)?, format);
    terminal::set_attributes(&line, When::Now, &settings)
}

/// `settings` made a new terminal's, as Radix makes one and as agetty(8)
/// leaves a line, at `format`'s speed and character format. CLOCAL keeps
/// the line up with no modem signals, and no HUPCL leaves DTR raised for
/// the kernel's log (ADR 0318).
pub fn new_terminal(mut settings: terminal::Attributes, format: Format) -> terminal::Attributes {
    settings.c_iflag = libc::ICRNL | libc::IXON | libc::IUTF8;
    settings.c_oflag = libc::OPOST | libc::ONLCR;
    settings.c_cflag = format.speed | format.size | format.parity | libc::CREAD | libc::CLOCAL;
    settings.c_lflag = libc::ISIG
        | libc::ICANON
        | libc::ECHO
        | libc::ECHOE
        | libc::ECHOK
        | libc::ECHOCTL
        | libc::ECHOKE
        | libc::IEXTEN;
    settings.c_cc = [0; libc::NCCS];
    for (index, key) in [
        (libc::VINTR, 0x03),    // Ctrl+C
        (libc::VQUIT, 0x1c),    // Ctrl+backslash
        (libc::VERASE, 0x7f),   // Backspace, as terminals send it
        (libc::VKILL, 0x15),    // Ctrl+U
        (libc::VEOF, 0x04),     // Ctrl+D
        (libc::VMIN, 1),        // a read waits for one byte,
        (libc::VTIME, 0),       // however long it takes
        (libc::VSTART, 0x11),   // Ctrl+Q
        (libc::VSTOP, 0x13),    // Ctrl+S
        (libc::VSUSP, 0x1a),    // Ctrl+Z
        (libc::VREPRINT, 0x12), // Ctrl+R
        (libc::VWERASE, 0x17),  // Ctrl+W
        (libc::VLNEXT, 0x16),   // Ctrl+V
    ] {
        settings.c_cc[index] = key;
    }
    settings.c_ispeed = format.speed;
    settings.c_ospeed = format.speed;
    settings
}

/// The words of the kernel's command line `line` that are its flags: those
/// before a lone `--`.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split_whitespace().take_while(|word| *word != "--")
}

fn has_flag(line: &str, flag: &str) -> bool {
    words(line).any(|word| word == flag)
}

/// The serial ports that `class`, _/kernel/class/tty_, lists, by number,
/// each with the options of its line if the firmware sends its console
/// there: what [`choose`] picks from.
#[must_use]
pub fn ports(class: &Path) -> Vec<(String, Option<String>)> {
    let mut names: Vec<(u32, String)> = std::fs::read_dir(class)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| Some((name.strip_prefix("ttyS")?.parse().ok()?, name)))
        .collect();
    names.sort();
    let firmware = |name: &str| {
        let text = std::fs::read_to_string(class.join(name).join("firmware_console")).ok()?;
        Some(text.trim().to_string())
    };
    names.into_iter().map(|(_, name)| (name.clone(), firmware(&name))).collect()
}

/// Opens the serial line at `path`, not as its process's controlling
/// terminal, set as a new terminal is at `format`, and root's alone, as
/// agetty(8) makes it: the last session's person was given it, and must not
/// open it under the next one.
///
/// # Errors
///
/// If it cannot be opened or set.
pub fn open_line(path: &str, format: Format) -> io::Result<File> {
    let line = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC)
        .open(path)?;
    std::os::unix::fs::fchown(&line, Some(0), Some(0))?;
    line.set_permissions(Permissions::from_mode(0o600))?;
    set_line(&line, format)?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(name: &str, format: Format) -> Asked {
        Asked { name: name.to_string(), format: Ok(format) }
    }

    #[test]
    fn every_console_port_is_found_once_primary_last() {
        assert!(consoles("live install quiet").is_empty());
        assert!(consoles("console=tty0 quiet").is_empty());
        assert!(consoles("console=ttyS00 console=ttyS console=ttyS1x").is_empty());
        // After `--` the words are Spark's.
        assert!(consoles("quiet -- console=ttyS0").is_empty());
        assert_eq!(consoles("live console=ttyS0 install"), [asked("ttyS0", Format::DEFAULT)]);
        // A port's last flag counts, and its place among the others is
        // that of its last.
        let nine = Format { speed: libc::B9600, ..Format::DEFAULT };
        assert_eq!(consoles("console=ttyS0 console=ttyS0,9600"), [asked("ttyS0", nine)]);
        let line = "console=ttyS4 console=ttyS1,9600 console=tty0 console=ttyS4,115200n8";
        assert_eq!(consoles(line), [asked("ttyS1", nine), asked("ttyS4", Format::DEFAULT)]);
        assert_eq!(consoles("console=ttyS12"), [asked("ttyS12", Format::DEFAULT)]);
        // Options no port runs are said, not passed over.
        assert!(consoles("console=ttyS1,fast")[0].format.is_err());
        // The primary console is the last `console=`, a serial port's or
        // not.
        assert!(is_primary(line, "ttyS4"));
        assert!(!is_primary(line, "ttyS1"));
        assert!(!is_primary("console=ttyS0 console=tty0", "ttyS0"));
        assert!(is_primary("console=ttyS1,57600 quiet -- console=ttyS0", "ttyS1"));
        assert!(!is_primary("quiet", "ttyS0"));
    }

    fn ports(listed: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        listed
            .iter()
            .map(|(name, options)| (name.to_string(), options.map(str::to_string)))
            .collect()
    }

    fn named(choice: &Choice) -> Vec<(&str, String)> {
        let asked = match choice {
            Choice::Any(asked) | Choice::Flags(asked) => asked.iter().collect(),
            Choice::Firmware(asked) => vec![asked],
            Choice::Nothing => Vec::new(),
        };
        asked.into_iter().map(|asked| (asked.name.as_str(), asked.options())).collect()
    }

    #[test]
    fn serial_console_any_gives_every_port_a_console_by_number() {
        let listed = ports(&[("ttyS0", None), ("ttyS1", Some("57600n8")), ("ttyS4", None)]);
        let choice = choose("live install serial-console=any console-sign-in=off", &listed);
        assert!(matches!(choice, Choice::Any(_)));
        // The firmware's port runs at the firmware's line, the others at 115200n8.
        let expected = [("ttyS0", "115200n8"), ("ttyS1", "57600n8"), ("ttyS4", "115200n8")];
        assert_eq!(named(&choice), expected.map(|(port, options)| (port, options.to_string())));
        // A console= flag turns the firmware's line off, as the kernel does, and no
        // port is the primary console.
        let choice = choose("serial-console=any console=ttyS0,9600", &listed);
        assert!(matches!(choice, Choice::Any(_)));
        assert_eq!(named(&choice)[1], ("ttyS1", "115200n8".to_string()));
        let choice = choose("serial-console=any spcr=off", &listed);
        assert_eq!(named(&choice)[1], ("ttyS1", "115200n8".to_string()));
        // Rescue runs on the primary console alone: the word is passed over.
        assert_eq!(
            choose("rescue=0a1b serial-console=any", &listed),
            Choice::Firmware(Asked {
                name: "ttyS1".to_string(),
                format: Ok(Format { speed: libc::B57600, ..Format::DEFAULT }),
            })
        );
        assert_eq!(
            choose("rescue=0a1b serial-console=any console=ttyS0", &listed),
            choose("console=ttyS0", &listed)
        );
        // After `--` the words are Spark's.
        assert!(!matches!(choose("quiet -- serial-console=any", &listed), Choice::Any(_)));
        assert!(!matches!(choose("quiet serial-console=all", &listed), Choice::Any(_)));
    }

    #[test]
    fn console_flags_beat_the_firmwares_port() {
        let listed = ports(&[("ttyS0", None), ("ttyS1", Some("57600n8"))]);
        let choice = choose("console=ttyS0,9600", &listed);
        assert!(matches!(choice, Choice::Flags(_)));
        assert_eq!(named(&choice), [("ttyS0", "9600n8".to_string())]);
        assert_eq!(
            choose("console=ttyS0,9600", &listed),
            Choice::Flags(consoles("console=ttyS0,9600"))
        );
    }

    #[test]
    fn the_firmwares_port_is_a_console_when_no_console_flag_says_otherwise() {
        let listed = ports(&[("ttyS0", None), ("ttyS1", Some("57600n8"))]);
        let choice = choose("lockdep console-sign-in=off", &listed);
        assert!(matches!(choice, Choice::Firmware(_)));
        assert_eq!(named(&choice), [("ttyS1", "57600n8".to_string())]);
        // After `--` the words are Spark's.
        assert!(matches!(choose("quiet -- console=ttyS0", &listed), Choice::Firmware(_)));
    }

    #[test]
    fn nothing_is_chosen_without_a_flag_a_firmware_port_or_with_either_turned_off() {
        let none = ports(&[("ttyS0", None), ("ttyS1", None)]);
        let firmware = ports(&[("ttyS0", None), ("ttyS1", Some("57600n8"))]);
        assert_eq!(choose("quiet", &none), Choice::Nothing);
        assert_eq!(choose("quiet", &[]), Choice::Nothing);
        assert_eq!(choose("spcr=off", &firmware), Choice::Nothing);
        // A console= of any kind, a screen's too, turns the firmware's port off.
        assert_eq!(choose("console=tty0", &firmware), Choice::Nothing);
        assert_eq!(choose("console=ttyS00", &firmware), Choice::Nothing);
        assert_eq!(choose("serial-console=any", &[]), Choice::Any(Vec::new()));
    }

    #[test]
    fn the_options_of_a_format_are_linuxs_whole_options() {
        for options in ["115200n8", "57600n8", "9600e7", "9600o8", "300n7"] {
            assert_eq!(format_of("ttyS0", options).unwrap().options(), options);
        }
        assert_eq!(format_of("ttyS0", "57600").unwrap().options(), "57600n8");
        assert_eq!(format_of("ttyS0", "57600n8r").unwrap().options(), "57600n8");
        assert_eq!(Format::DEFAULT.options(), "115200n8");
    }

    #[test]
    fn linux_console_options_give_the_format() {
        let format_of = |options| format_of("ttyS1", options);
        assert_eq!(format_of("115200n8"), Ok(Format::DEFAULT));
        assert_eq!(format_of("115200"), Ok(Format::DEFAULT));
        assert_eq!(format_of("115200n8r"), Ok(Format::DEFAULT));
        assert_eq!(
            format_of("9600e7"),
            Ok(Format { speed: libc::B9600, parity: libc::PARENB, size: libc::CS7 })
        );
        assert_eq!(
            format_of("57600o"),
            Ok(Format {
                speed: libc::B57600,
                parity: libc::PARENB | libc::PARODD,
                size: libc::CS8
            })
        );
        for bad in ["", "n8", "230400", "115200x8", "115200n9", "115200n8rr", "fast"] {
            assert!(format_of(bad).is_err(), "{bad}");
        }
        // The flag in the message is the port's own.
        assert!(format_of("fast").unwrap_err().starts_with("console=ttyS1,fast: "));
    }

    #[test]
    fn a_new_terminal_is_made_whatever_the_last_session_left() {
        let pty = terminal::open_pty(None).unwrap();
        let mut left = terminal::attributes(&pty.terminal).unwrap();
        left.c_lflag = libc::ECHO;
        left.c_cflag = libc::B9600 | libc::CS7 | libc::HUPCL | libc::CRTSCTS;
        left.c_cc[libc::VINTR] = b'x';
        let made = new_terminal(left, Format::DEFAULT);
        assert_eq!(made.c_cflag, libc::B115200 | libc::CS8 | libc::CREAD | libc::CLOCAL);
        assert_ne!(made.c_lflag & libc::ICANON, 0);
        assert_ne!(made.c_iflag & libc::ICRNL, 0);
        assert_ne!(made.c_oflag & libc::ONLCR, 0);
        assert_eq!(made.c_cc[libc::VINTR], 0x03);
        assert_eq!(made.c_cc[libc::VERASE], 0x7f);
        assert_eq!(made.c_cc[libc::VMIN], 1);
        assert_eq!(made.c_ospeed, libc::B115200);
    }
}
