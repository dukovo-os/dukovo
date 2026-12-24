// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines a controller's [`control`](super::control) file takes: a verb
//! and `key=value` fields apart by tabs, as the driver's `Change::parse`
//! reads them. `storage raid` and admind ask for a change with these.

use std::fmt::Write as _;

use super::{Disk, Volume};

/// The longest name a volume has.
const NAME_MAX: usize = 15;

/// Whether `name` can be a volume's: at most 15 printable ASCII
/// characters, with no space at its ends.
///
/// # Errors
///
/// What is wrong with it.
pub(crate) fn check_name(name: &str) -> Result<(), &'static str> {
    if name.len() > NAME_MAX {
        return Err("a volume's name has at most 15 characters");
    }
    // A tab or a newline would also end the field.
    let printable = name.bytes().all(|b| (b' '..=b'~').contains(&b));
    if !printable || name.starts_with(' ') || name.ends_with(' ') {
        return Err("a volume's name is printable ASCII, with no space at its ends");
    }
    Ok(())
}

/// The bytes of `text`, the size given for `option` (`size` or `stripe`).
///
/// # Errors
///
/// It is not a size, or is none at all.
pub(crate) fn size_given(option: &str, text: &str) -> Result<u64, String> {
    crate::util::parse_size(text)
        .filter(|bytes| *bytes > 0)
        .ok_or_else(|| format!("--{option} is a size such as 256K or 1T, not {text}"))
}

/// A volume to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Create {
    /// `raid0` to `raid60`.
    pub(crate) level: &'static str,
    /// The device IDs of its disks, span after span.
    pub(crate) disks: Vec<u32>,
    pub(crate) spans: usize,
    /// Bytes; as large as the disks allow if not given.
    pub(crate) size: Option<u64>,
    /// Bytes; the driver's own, 256 KiB, if not given.
    pub(crate) stripe: Option<u64>,
    pub(crate) write_back: Option<bool>,
    pub(crate) read_ahead: Option<bool>,
    /// Every block is written before the volume is used.
    pub(crate) full: bool,
    /// Checked with [`check_name`].
    pub(crate) name: Option<String>,
}

/// The state a disk is put in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    Offline,
    Online,
    Rebuild,
    Ready,
    Jbod,
}

/// What to set of a volume.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    pub(crate) write_back: Option<bool>,
    pub(crate) read_ahead: Option<bool>,
    /// `on`, `off` or `default`.
    pub(crate) disk_cache: Option<&'static str>,
    /// Checked with [`check_name`].
    pub(crate) name: Option<String>,
}

/// When patrol reads run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Schedule {
    /// `auto`, `manual` or `off`.
    pub(crate) mode: &'static str,
    /// Seconds apart, and from now to the next; only for `auto`.
    pub(crate) every: Option<u32>,
    pub(crate) next: Option<u32>,
}

/// A volume as the controller's files showed it. Its number may be another
/// volume's by the time a person has typed its name, so the driver is told
/// what it was, and refuses the change if it is not that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SeenVolume {
    target: u32,
    name: Option<String>,
    size: Option<u64>,
}

impl From<&Volume> for SeenVolume {
    fn from(volume: &Volume) -> SeenVolume {
        SeenVolume { target: volume.target, name: volume.name.clone(), size: volume.size }
    }
}

/// A disk as the controller's files showed it: as [`SeenVolume`], since a
/// new disk in a bay has the number of the one before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SeenDisk {
    id: u32,
    serial: Option<String>,
}

impl From<&Disk> for SeenDisk {
    fn from(disk: &Disk) -> SeenDisk {
        SeenDisk { id: disk.id, serial: disk.serial.clone() }
    }
}

/// One change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Blink { disks: Vec<u32>, on: bool },
    Create(Create),
    Delete { volume: SeenVolume },
    Set { volume: u32, settings: Settings },
    Spare { disk: SeenDisk, volume: Option<u32> },
    Unspare { disk: SeenDisk },
    Disk { disk: SeenDisk, to: To },
    Power { disk: SeenDisk, on: bool },
    Patrol { on: bool },
    Schedule(Schedule),
    Import,
    ClearForeign,
    Test { disk: u32, kind: &'static str },
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn list(ids: &[u32]) -> String {
    ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

/// Adds the field `key`, if it has a value.
fn field(line: &mut String, key: &str, value: Option<impl std::fmt::Display>) {
    if let Some(value) = value {
        // Writing to a String cannot fail.
        let _ = write!(line, "\t{key}={value}");
    }
}

/// Adds the disk a change is about.
fn disk_fields(line: &mut String, disk: &SeenDisk) {
    field(line, "disk", Some(disk.id));
    field(line, "serial", disk.serial.as_ref());
}

fn cache_fields(line: &mut String, write_back: Option<bool>, read_ahead: Option<bool>) {
    field(line, "write", write_back.map(|back| if back { "back" } else { "through" }));
    field(line, "read", read_ahead.map(|ahead| if ahead { "ahead" } else { "none" }));
}

fn create_line(create: &Create) -> String {
    let mut line = format!(
        "create\tlevel={}\tdisks={}\tspans={}",
        create.level,
        list(&create.disks),
        create.spans
    );
    field(&mut line, "size", create.size);
    field(&mut line, "stripe", create.stripe);
    cache_fields(&mut line, create.write_back, create.read_ahead);
    field(&mut line, "start", Some(if create.full { "full" } else { "fast" }));
    field(&mut line, "name", create.name.as_ref());
    line
}

impl Change {
    /// The line that asks for it.
    pub(crate) fn line(&self) -> String {
        match self {
            Change::Blink { disks, on } => {
                format!("blink\tdisk={}\tto={}", list(disks), on_off(*on))
            }
            Change::Create(create) => create_line(create),
            Change::Delete { volume } => {
                let mut line = format!("delete\tvolume={}", volume.target);
                field(&mut line, "size", volume.size);
                // One without a name has the dash its file shows.
                field(&mut line, "name", Some(volume.name.as_deref().unwrap_or("-")));
                line
            }
            Change::Set { volume, settings } => {
                let mut line = format!("set\tvolume={volume}");
                cache_fields(&mut line, settings.write_back, settings.read_ahead);
                field(&mut line, "disk-cache", settings.disk_cache);
                field(&mut line, "name", settings.name.as_ref());
                line
            }
            Change::Spare { disk, volume } => {
                let mut line = "spare".to_string();
                disk_fields(&mut line, disk);
                field(&mut line, "volume", *volume);
                line
            }
            Change::Unspare { disk } => {
                let mut line = "unspare".to_string();
                disk_fields(&mut line, disk);
                line
            }
            Change::Disk { disk, to } => {
                let to = match to {
                    To::Offline => "offline",
                    To::Online => "online",
                    To::Rebuild => "rebuild",
                    To::Ready => "ready",
                    To::Jbod => "jbod",
                };
                let mut line = "disk".to_string();
                disk_fields(&mut line, disk);
                field(&mut line, "to", Some(to));
                line
            }
            Change::Power { disk, on } => {
                let mut line = "power".to_string();
                disk_fields(&mut line, disk);
                field(&mut line, "to", Some(on_off(*on)));
                line
            }
            Change::Patrol { on } => {
                format!("patrol\tto={}", if *on { "start" } else { "stop" })
            }
            Change::Schedule(schedule) => {
                let mut line = format!("patrol\tmode={}", schedule.mode);
                field(&mut line, "every", schedule.every);
                field(&mut line, "next", schedule.next);
                line
            }
            Change::Import => "import".to_string(),
            Change::ClearForeign => "clear-foreign".to_string(),
            Change::Test { disk, kind } => format!("test\tdisk={disk}\tkind={kind}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_change_is_the_line_the_driver_reads() {
        let create = Create {
            level: "raid50",
            disks: vec![0, 1, 2, 3, 4, 5],
            spans: 2,
            size: Some(1_000_000),
            stripe: Some(65536),
            write_back: Some(false),
            read_ahead: Some(false),
            full: true,
            name: Some("my data".into()),
        };
        let settings =
            Settings { disk_cache: Some("off"), name: Some("n".into()), ..Settings::default() };
        let disk = |serial: Option<&str>| SeenDisk { id: 7, serial: serial.map(str::to_string) };
        let cases = [
            (Change::Blink { disks: vec![4, 9], on: false }, "blink\tdisk=4,9\tto=off"),
            (
                Change::Create(create),
                "create\tlevel=raid50\tdisks=0,1,2,3,4,5\tspans=2\tsize=1000000\tstripe=65536\t\
                 write=through\tread=none\tstart=full\tname=my data",
            ),
            (
                Change::Delete { volume: SeenVolume { target: 3, name: None, size: Some(512) } },
                "delete\tvolume=3\tsize=512\tname=-",
            ),
            (Change::Set { volume: 0, settings }, "set\tvolume=0\tdisk-cache=off\tname=n"),
            (Change::Spare { disk: disk(None), volume: None }, "spare\tdisk=7"),
            (
                Change::Spare { disk: disk(Some("S 1")), volume: Some(1) },
                "spare\tdisk=7\tserial=S 1\tvolume=1",
            ),
            (Change::Unspare { disk: disk(Some("S1")) }, "unspare\tdisk=7\tserial=S1"),
            (
                Change::Disk { disk: disk(Some("S1")), to: To::Jbod },
                "disk\tdisk=7\tserial=S1\tto=jbod",
            ),
            (
                Change::Power { disk: disk(Some("S1")), on: false },
                "power\tdisk=7\tserial=S1\tto=off",
            ),
            (Change::Patrol { on: true }, "patrol\tto=start"),
            (
                Change::Schedule(Schedule { mode: "auto", every: Some(604_800), next: Some(60) }),
                "patrol\tmode=auto\tevery=604800\tnext=60",
            ),
            (Change::Import, "import"),
            (Change::ClearForeign, "clear-foreign"),
            (Change::Test { disk: 4, kind: "extended" }, "test\tdisk=4\tkind=extended"),
        ];
        for (change, line) in cases {
            assert_eq!(change.line(), line);
        }
    }

    #[test]
    fn a_name_that_would_break_the_line_is_refused() {
        assert_eq!(check_name("data 1"), Ok(()));
        assert_eq!(check_name(""), Ok(()));
        for bad in ["a\tb", "a\nb", " a", "a ", "é", "0123456789abcdef"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
