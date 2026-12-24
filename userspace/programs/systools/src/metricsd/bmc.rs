// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What metricsd reads of the machine's baseboard management controller
//! (ADR 0661): the temperatures, fans and power it measures, as the series
//! `bmc.temp{name}`, `bmc.fan{name}` and `bmc.power{name}`, and, where the
//! BMC has DCMI, the whole machine's draw as `bmc.watts`; and the entries
//! its event log gained since the last look, which go to the log and, when
//! they are critical, to alertd.
//!
//! metricsd is the one regular reader of the BMC: the interface is root's
//! and slow, and each step writes what it read to `/system/live/metrics/bmc`
//! as one JSON document that anyone may read (the snapshot, written to a
//! file beside it and renamed, mode 0644; `metricsd(8)` has its members).
//! A machine with no BMC has no such file, and one that stops answering
//! leaves the last, whose `time` says how old it is.
//!
//! The BMC is asked through the `ipmi` module, over `/devices/ipmi0`. The
//! sensor data repository is read when metricsd starts and again when
//! Get SDR Repository Info says it changed; each step after that sends
//! Get Sensor Reading for every sensor, and Get SEL Info to see whether the
//! log moved. The log is read only when it did. Get Chassis Status and,
//! where there is DCMI, Get Power Reading go at each step, Get Power Limit
//! at every tenth, and Get Device ID with the LAN address at the first and
//! every sixtieth.
//!
//! A blink of the identify light longer than the 255 seconds IPMI counts is
//! kept here: `bmc identify` writes when it is due to `identify-until` of
//! the same folder, and each step sends the BMC the seconds that are left
//! (255 at most) until then, and turns the light off when it is due.
//!
//! The last entry looked at is kept in `bmc-events` of the history's folder,
//! so that a restart tells only of what came after it. With no such file,
//! as on the first run, the entries that are there are taken as seen: a boot
//! does not replay the log. A machine with no `/devices/ipmi0`, or whose
//! BMC the service cannot ask, has no series and no events; the second is
//! said once in the log.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::sample::named;
use crate::alerts::protocol::{About, Alert, Severity as AlertSeverity};
use crate::bmc::{EventView, SensorView};
use crate::ipmi::{
    self, Changed, Entry, Identify, Kind, Limit, Measured, Reading, Sensor, Severity, Transport,
    When,
};
use crate::{json, logd, util};

/// A way to open the BMC's interface.
pub(crate) type Open = Box<dyn FnMut() -> io::Result<Box<dyn Transport>>>;

/// A way to tell alertd of an event.
pub(crate) type Tell = Box<dyn FnMut(&Alert) -> Result<(), String>>;

/// The file of the history's folder that holds the last entry looked at.
const REMEMBERED: &str = "bmc-events";

/// The snapshot, in the folder of the newest row.
const SNAPSHOT: &str = "bmc";

/// Where `bmc identify` writes the end of a blink longer than the BMC
/// counts, in the same folder.
const IDENTIFY_UNTIL: &str = "identify-until";

/// The series of the machine's draw, from DCMI.
const WATTS: &str = "bmc.watts";

/// The entries of the log the snapshot holds, the newest.
const SNAPSHOT_EVENTS: usize = 200;

/// The most seconds the BMC counts an identify interval for.
const IDENTIFY_INTERVAL_MAX: i64 = 255;

/// Every how many steps Get Power Limit is asked.
const CAP_EVERY: u64 = 10;

/// Every how many steps Get Device ID and the LAN address are asked.
const IDENTITY_EVERY: u64 = 60;

/// Bytes of the log's room that one entry takes.
const ENTRY_BYTES: u32 = 16;

/// The last entry of the log that was looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Last {
    pub id: u16,
    /// The entry's time as it is in the record, which tells a record from
    /// one that has the same number after the log was erased.
    pub stamp: u32,
}

impl Last {
    fn of(entry: &Entry) -> Last {
        let stamp = match entry.when {
            Some(When::Clock(seconds) | When::SinceStart(seconds)) => seconds,
            None => 0,
        };
        Last { id: entry.id, stamp }
    }
}

/// How far the log was looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Remembered {
    /// Never: the entries the first look finds are taken as seen.
    Never,
    /// The log had no entry.
    Empty,
    /// The log's last entry was this.
    Entry(Last),
}

impl Remembered {
    /// What the file `path` says, which is [`Remembered::Never`] when the
    /// file is not there or does not make sense.
    fn read(path: &Path) -> Remembered {
        let Ok(text) = fs::read_to_string(path) else { return Remembered::Never };
        let text = text.trim();
        if text == "empty" {
            return Remembered::Empty;
        }
        let parsed = text.split_once(' ').and_then(|(id, stamp)| {
            Some(Last { id: id.parse().ok()?, stamp: stamp.parse().ok()? })
        });
        parsed.map_or(Remembered::Never, Remembered::Entry)
    }

    fn text(self) -> Option<String> {
        match self {
            Remembered::Never => None,
            Remembered::Empty => Some("empty\n".into()),
            Remembered::Entry(last) => Some(format!("{} {}\n", last.id, last.stamp)),
        }
    }
}

/// An entry of the log that is new, as the log says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Event {
    pub id: u16,
    pub severity: Severity,
    /// The sensor it came from, when the repository names it.
    pub sensor: Option<String>,
    /// What happened, in the log's words: `upper critical going high,
    /// asserted`.
    pub text: String,
    /// What happened in a plain sentence, for the events that have one.
    pub said: Option<String>,
    /// When the BMC logged it: RFC 3339 in UTC to the second, `start
    /// +00:01:40` for a BMC whose clock was not set, or `no time`.
    pub when: String,
}

/// What one look at the BMC found.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub series: Vec<(String, f32)>,
    pub events: Vec<Event>,
    /// Why the event log could not be read, when it could not.
    pub log_fault: Option<String>,
}

/// Who the BMC is, for the snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Identity {
    maker: String,
    firmware: String,
    ipmi_version: String,
    lan_address: Option<String>,
}

/// The machine's draw and the range it was over, for the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Power {
    watts: u16,
    minimum: u16,
    maximum: u16,
    average: u16,
    period_seconds: u32,
}

/// The power cap, for the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Cap {
    watts: Option<u16>,
    active: bool,
}

/// How full the BMC's event log is, for the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct LogState {
    entries: u16,
    free_bytes: u16,
    /// The entries it holds now and the room for more.
    capacity: u32,
    overflow: bool,
}

/// What metricsd has learned of one BMC: its sensors, how far its log
/// was read, and what the snapshot says of it.
pub(crate) struct Watch {
    /// The sensors of the repository; `None` before it was read.
    sensors: Option<Vec<Sensor>>,
    /// The repository's change times when it was read.
    changed: Option<Changed>,
    remembered: Remembered,
    /// What Get SEL Info said when the log was last read.
    log: Option<(u16, u32, u32)>,
    /// The steps taken, which says when the rarer questions are asked.
    steps: u64,
    /// Whether the BMC has DCMI power management; `None` before it was
    /// asked.
    dcmi: Option<bool>,
    identity: Option<Identity>,
    identify: Option<&'static str>,
    power: Option<Power>,
    cap: Option<Cap>,
    log_state: Option<LogState>,
    /// Every sensor as `bmc sensors --json` has it, as of the last look.
    views: Vec<SensorView>,
    /// The instance each of `views` is kept under (`Inlet Temp` of
    /// `bmc.temp{Inlet Temp}`), none for one that has no series: the
    /// snapshot says it, so that `hardware server` asks for the same.
    series: Vec<Option<String>>,
    /// The newest entries of the log, oldest first.
    recent: Vec<EventView>,
}

/// `None` for what the BMC refuses: a question it cannot answer leaves out
/// that part of the snapshot and is no failure of the look.
fn answered<T>(result: ipmi::Result<T>) -> ipmi::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(ipmi::Error::Completion(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The name of a sensor made safe for a series: braces and control
/// characters would end the instance early or break the line of `metrics
/// now`, so each is an underscore.
fn safe(name: &str) -> String {
    let flat: String = name
        .chars()
        .map(|c| if c.is_control() || c == '{' || c == '}' { '_' } else { c })
        .collect();
    flat.trim().to_string()
}

/// The series of each of `measured`, in order: `bmc.temp{name}`,
/// `bmc.fan{name}` or `bmc.power{name}`, and none for a voltage or a
/// current. Two sensors of one kind with one name are told apart by their
/// numbers: `bmc.temp{Temp #4}`.
pub(crate) fn series_names(measured: &[Measured]) -> Vec<Option<String>> {
    instances(measured)
        .into_iter()
        .map(|kept| kept.map(|(metric, instance)| named(metric, &instance)))
        .collect()
}

/// The metric and the instance of each of `measured`, as
/// [`series_names`] joins them.
fn instances(measured: &[Measured]) -> Vec<Option<(&'static str, String)>> {
    let name_of = |sensor: &Measured| {
        let name = safe(&sensor.name);
        if name.is_empty() { format!("sensor {}", sensor.number) } else { name }
    };
    measured
        .iter()
        .map(|sensor| {
            let metric = match sensor.kind {
                Kind::Temperature => "bmc.temp",
                Kind::Fan => "bmc.fan",
                Kind::Power => "bmc.power",
                Kind::Voltage | Kind::Current => return None,
            };
            let name = name_of(sensor);
            let twins =
                measured.iter().filter(|other| other.kind == sensor.kind && name_of(other) == name);
            let instance =
                if twins.count() > 1 { format!("{name} #{}", sensor.number) } else { name };
            Some((metric, instance))
        })
        .collect()
}

impl Watch {
    /// A watch that goes on from `remembered`.
    pub(crate) fn new(remembered: Remembered) -> Watch {
        Watch {
            sensors: None,
            changed: None,
            remembered,
            log: None,
            steps: 0,
            dcmi: None,
            identity: None,
            identify: None,
            power: None,
            cap: None,
            log_state: None,
            views: Vec::new(),
            series: Vec::new(),
            recent: Vec::new(),
        }
    }

    /// How far the log was looked at.
    pub(crate) fn remembered(&self) -> Remembered {
        self.remembered
    }

    /// Looks at the BMC: what its sensors read, the entries its log
    /// gained, and the rest of what the snapshot says.
    ///
    /// # Errors
    ///
    /// If the BMC does not answer.
    pub(crate) fn look(&mut self, link: &mut dyn Transport) -> ipmi::Result<Look> {
        self.refresh_sensors(link)?;
        let mut series = self.read_sensors(link)?;
        // A log the BMC refuses or garbles takes nothing else with it.
        let (events, log_fault) = match self.new_events(link) {
            Ok(events) => (events, None),
            Err(error @ (ipmi::Error::Completion(_) | ipmi::Error::Malformed(_))) => {
                (Vec::new(), Some(error.to_string()))
            }
            Err(error) => return Err(error),
        };
        self.read_state(link)?;
        series.extend(self.power.map(|power| (WATTS.to_string(), f32::from(power.watts))));
        self.steps += 1;
        Ok(Look { series, events, log_fault })
    }

    /// Reads the sensor data repository when it was not read, or when its
    /// change times moved.
    fn refresh_sensors(&mut self, link: &mut dyn Transport) -> ipmi::Result<()> {
        let changed = match ipmi::repository_changed(link) {
            Ok(changed) => Some(changed),
            // A BMC that does not say when its repository changed keeps
            // what was read at the start.
            Err(ipmi::Error::Completion(_)) => None,
            Err(error) => return Err(error),
        };
        if self.sensors.is_none() || (changed.is_some() && changed != self.changed) {
            self.sensors = Some(ipmi::sensors(link)?);
            self.changed = changed;
        }
        Ok(())
    }

    /// Reads every sensor once: the snapshot has each, and the series are
    /// the temperatures, fans and power among them. The voltages and
    /// currents are in the snapshot only: a series is kept for what the
    /// history is for.
    fn read_sensors(&mut self, link: &mut dyn Transport) -> ipmi::Result<Vec<(String, f32)>> {
        let sensors = self.sensors.as_deref().unwrap_or_default();
        let mut views = Vec::new();
        let mut measured = Vec::new();
        // Which of `measured` each view is, if it is one.
        let mut measures: Vec<Option<usize>> = Vec::new();
        for sensor in sensors {
            let reading = if sensor.readable_here() {
                // A sensor the BMC will not read is unavailable, not a
                // failure of the BMC.
                match ipmi::read_sensor(link, sensor) {
                    Ok(reading) => Some(reading),
                    Err(ipmi::Error::Completion(_)) => Some(Reading::Unavailable),
                    Err(error) => return Err(error),
                }
            } else {
                None
            };
            views.push(SensorView::new(link, sensor, reading.as_ref())?);
            let mut at = None;
            if matches!(sensor.kind(), Some(Kind::Temperature | Kind::Fan | Kind::Power))
                && let Some(one) = ipmi::measured_by(sensor, reading.as_ref())
            {
                at = Some(measured.len());
                measured.push(one);
            }
            measures.push(at);
        }
        self.views = views;
        let kept = instances(&measured);
        self.series = measures
            .iter()
            .map(|at| at.and_then(|at| kept[at].as_ref().map(|(_, instance)| instance.clone())))
            .collect();
        let names = series_names(&measured);
        Ok(measured
            .iter()
            .zip(names)
            .filter_map(|(sensor, name)| Some((name?, sensor.value? as f32)))
            .collect())
    }

    /// Asks the rest of what the snapshot has: the chassis, the power and
    /// the BMC itself.
    fn read_state(&mut self, link: &mut dyn Transport) -> ipmi::Result<()> {
        if self.dcmi.is_none() {
            let found = answered(ipmi::dcmi_capabilities(link))?.flatten();
            self.dcmi = Some(found.is_some_and(|found| found.power_management));
        }
        self.identify = answered(ipmi::chassis_status(link))?
            .and_then(|status| status.identify)
            .map(ipmi::IdentifyState::name);
        if self.dcmi == Some(true) {
            self.read_power(link)?;
        }
        if self.steps.is_multiple_of(IDENTITY_EVERY) {
            self.identity = identity(link)?;
        }
        Ok(())
    }

    /// The draw each step, and the cap at every [`CAP_EVERY`]th.
    fn read_power(&mut self, link: &mut dyn Transport) -> ipmi::Result<()> {
        // A reading the BMC does not measure says nothing.
        self.power = answered(ipmi::power_reading(link))?
            .flatten()
            .filter(|reading| reading.active)
            .map(|reading| Power {
                watts: reading.watts,
                minimum: reading.minimum,
                maximum: reading.maximum,
                average: reading.average,
                period_seconds: reading.period_ms / 1000,
            });
        if self.steps.is_multiple_of(CAP_EVERY) {
            self.cap = answered(ipmi::power_limit(link))?.flatten().map(|limit| match limit {
                Limit::NotSet => Cap { watts: None, active: false },
                Limit::Set(limit) => Cap { watts: Some(limit.watts), active: true },
            });
        }
        Ok(())
    }

    /// The snapshot as a document, for the time `now` in seconds since
    /// 1970.
    fn document(&self, now: i64) -> Result<String, util::Fail> {
        #[derive(Serialize)]
        struct Document<'a> {
            time: String,
            bmc: Option<&'a Identity>,
            identify: Option<&'static str>,
            power: Option<&'a Power>,
            power_cap: Option<&'a Cap>,
            sensors: &'a [SensorView],
            series: &'a [Option<String>],
            log: Option<&'a LogState>,
            events: &'a [EventView],
        }
        json::line(&Document {
            time: json::time(now),
            bmc: self.identity.as_ref(),
            identify: self.identify,
            power: self.power.as_ref(),
            power_cap: self.cap.as_ref(),
            sensors: &self.views,
            series: &self.series,
            log: self.log_state.as_ref(),
            events: &self.recent,
        })
    }

    /// The entries of the log after the one that was last looked at. The
    /// first look takes what is there as seen.
    fn new_events(&mut self, link: &mut dyn Transport) -> ipmi::Result<Vec<Event>> {
        let info = ipmi::log_info(link)?;
        self.log_state = Some(LogState {
            entries: info.entries,
            free_bytes: info.free,
            capacity: u32::from(info.entries) + u32::from(info.free) / ENTRY_BYTES,
            overflow: info.overflow,
        });
        let moved = (info.entries, info.added, info.erased);
        if self.log == Some(moved) && self.remembered != Remembered::Never {
            return Ok(Vec::new());
        }
        let entries = ipmi::read_log(link)?;
        self.log = Some(moved);
        self.recent = recent_events(link, &entries, self.sensors.as_deref().unwrap_or_default())?;
        let after = match self.remembered {
            Remembered::Never => entries.len(),
            Remembered::Empty => 0,
            // An entry that is gone means the log was erased since, and
            // every entry in it is new.
            Remembered::Entry(last) => entries
                .iter()
                .position(|entry| Last::of(entry) == last)
                .map_or(0, |position| position + 1),
        };
        self.remembered =
            entries.last().map_or(Remembered::Empty, |entry| Remembered::Entry(Last::of(entry)));
        let sensors = self.sensors.as_deref().unwrap_or_default();
        Ok(entries[after..].iter().map(|entry| event_of(entry, sensors)).collect())
    }
}

/// Who the BMC is: Get Device ID and the address of its network port.
/// `None` for a BMC that refuses Get Device ID.
fn identity(link: &mut dyn Transport) -> ipmi::Result<Option<Identity>> {
    let Some(id) = answered(ipmi::device_id(link))? else { return Ok(None) };
    let lan_address = match answered(ipmi::find_lan_channel(link))?.flatten() {
        Some(channel) => answered(ipmi::read_lan(link, channel))?
            .and_then(|lan| lan.address)
            .filter(|address| !address.is_unspecified())
            .map(|address| address.to_string()),
        None => None,
    };
    Ok(Some(Identity {
        maker: id.manufacturer_name(),
        firmware: id.firmware,
        ipmi_version: id.ipmi_version,
        lan_address,
    }))
}

/// The newest [`SNAPSHOT_EVENTS`] of `entries` as `bmc events --json` has
/// them.
fn recent_events(
    link: &mut dyn Transport,
    entries: &[Entry],
    sensors: &[Sensor],
) -> ipmi::Result<Vec<EventView>> {
    let newest = &entries[entries.len().saturating_sub(SNAPSHOT_EVENTS)..];
    newest.iter().map(|entry| EventView::new(link, entry, sensors)).collect()
}

/// `entry` as an event, with the sensor of the repository it names.
fn event_of(entry: &Entry, sensors: &[Sensor]) -> Event {
    let when = match entry.when {
        Some(When::Clock(seconds)) => json::time(i64::from(seconds)),
        Some(When::SinceStart(seconds)) => {
            format!("start +{}", util::clock_time(u64::from(seconds)))
        }
        None => "no time".into(),
    };
    let Some(event) = &entry.event else {
        let text = format!("OEM record, type 0x{:02X}", entry.kind);
        return Event {
            id: entry.id,
            severity: Severity::Info,
            sensor: None,
            text,
            said: None,
            when,
        };
    };
    let (words, severity) = event.describe();
    let direction = if event.asserted { "asserted" } else { "deasserted" };
    let sensor = sensors
        .iter()
        .find(|sensor| {
            sensor.number == event.sensor_number && sensor.sensor_type == event.sensor_type
        })
        .map(|sensor| sensor.name.clone());
    let said = event.said(sensor.as_deref());
    Event { id: entry.id, severity, sensor, text: format!("{words}, {direction}"), said, when }
}

/// metricsd's side of the BMC: opens it at each step, writes the events
/// to the log, tells alertd of the critical ones, keeps the place the
/// log was read to, writes the snapshot and keeps a long blink going.
pub(crate) struct Bmc {
    open: Open,
    tell: Tell,
    /// Where the last entry looked at is kept.
    file: PathBuf,
    /// The folder of the snapshot and of the end of a long blink.
    live: PathBuf,
    /// The seconds since 1970, now.
    clock: Box<dyn Fn() -> i64>,
    /// Made when the BMC first opened, from what the file says.
    watch: Option<Watch>,
    /// What the file holds, so that it is written when that changes.
    saved: Remembered,
    said_open: bool,
    said_look: bool,
    said_log: bool,
    said_tell: bool,
    said_save: bool,
    said_snapshot: bool,
    said_keep: bool,
}

impl Bmc {
    /// The BMC as this machine has it, with the file kept in `state` and
    /// the snapshot written to `live`.
    pub(crate) fn system(state: &Path, live: &Path, tell: Tell) -> Bmc {
        let open: Open = Box::new(|| {
            let device = ipmi::Device::open()?;
            Ok(Box::new(device) as Box<dyn Transport>)
        });
        Bmc::new(open, tell, state, live)
    }

    pub(crate) fn new(open: Open, tell: Tell, state: &Path, live: &Path) -> Bmc {
        Bmc {
            open,
            tell,
            file: state.join(REMEMBERED),
            live: live.to_path_buf(),
            clock: Box::new(unix_seconds),
            watch: None,
            saved: Remembered::Never,
            said_open: false,
            said_look: false,
            said_log: false,
            said_tell: false,
            said_save: false,
            said_snapshot: false,
            said_keep: false,
        }
    }

    /// One step: the series the BMC gives now, with its new events
    /// written to the log and the critical ones told to alertd, and the
    /// snapshot written. A machine with no BMC gives nothing.
    pub(crate) fn step(&mut self) -> Vec<(String, f32)> {
        let mut link = match (self.open)() {
            Ok(link) => link,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                if !std::mem::replace(&mut self.said_open, true) {
                    eprintln!(
                        "<4>metricsd: cannot open the BMC at /devices/ipmi0: {}; trying again at \
                         each step",
                        util::strip_os_error(&error)
                    );
                }
                return Vec::new();
            }
        };
        if std::mem::replace(&mut self.said_open, false) {
            println!("metricsd: the BMC opens again");
        }
        self.keep_identify(&mut *link);
        let file = &self.file;
        let watch = self.watch.get_or_insert_with(|| Watch::new(Remembered::read(file)));
        let look = match watch.look(&mut *link) {
            Ok(look) => look,
            Err(error) => {
                if !std::mem::replace(&mut self.said_look, true) {
                    eprintln!(
                        "<4>metricsd: cannot read the BMC: {error}; trying again at each step"
                    );
                }
                return Vec::new();
            }
        };
        if std::mem::replace(&mut self.said_look, false) {
            println!("metricsd: the BMC answers again");
        }
        match &look.log_fault {
            Some(why) if !std::mem::replace(&mut self.said_log, true) => {
                eprintln!(
                    "<4>metricsd: cannot read the BMC's event log: {why}; trying again at each step"
                );
            }
            None if std::mem::replace(&mut self.said_log, false) => {
                println!("metricsd: the BMC's event log reads again");
            }
            _ => {}
        }
        for event in &look.events {
            self.report(event);
        }
        self.save();
        self.write_snapshot();
        look.series
    }

    /// Sends the BMC the seconds that are left of a long blink, at most
    /// what its interval byte holds, and when the blink is due turns the
    /// light off and takes the end away. The BMC counts the interval it was
    /// sent, so that a light that metricsd stops keeping goes off by itself.
    fn keep_identify(&mut self, link: &mut dyn Transport) {
        let file = self.live.join(IDENTIFY_UNTIL);
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => return self.say_keep(&file, &util::strip_os_error(&error)),
        };
        let Some(end) = logd::parse_rfc3339(text.trim()) else {
            return self.say_keep(&file, "it does not hold a time");
        };
        let left = i64::try_from(end / 1_000_000_000).unwrap_or(i64::MAX) - (self.clock)();
        let what = match u8::try_from(left.min(IDENTIFY_INTERVAL_MAX)) {
            Ok(seconds @ 1..) => Identify::Seconds(seconds),
            _ => Identify::Off,
        };
        if let Err(error) = ipmi::identify(link, what) {
            return self.say_keep(&file, &format!("the BMC refused the light: {error}"));
        }
        if what == Identify::Off {
            match fs::remove_file(&file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    self.say_keep(&file, &util::strip_os_error(&error));
                }
                _ => {}
            }
        }
        if std::mem::replace(&mut self.said_keep, false) {
            println!("metricsd: the identify light is kept again");
        }
    }

    /// Says once that the end of a blink cannot be kept.
    fn say_keep(&mut self, file: &Path, why: &str) {
        if !std::mem::replace(&mut self.said_keep, true) {
            eprintln!(
                "<4>metricsd: cannot keep the identify light by {}: {why}; trying again at each \
                 step",
                file.display()
            );
        }
    }

    /// Writes what the BMC was found to be, for whoever reads the
    /// snapshot: beside the file and renamed, so that a reader never has
    /// half of it.
    fn write_snapshot(&mut self) {
        let Some(watch) = &self.watch else { return };
        let file = self.live.join(SNAPSHOT);
        let written = watch
            .document((self.clock)())
            .map_err(|why| io::Error::other(why.message))
            .and_then(|text| {
                fs::create_dir_all(&self.live)?;
                util::replace_whole(&file, &text, 0o644)
            });
        match written {
            Ok(()) => {
                if std::mem::replace(&mut self.said_snapshot, false) {
                    println!("metricsd: {} is written again", file.display());
                }
            }
            Err(error) => {
                if !std::mem::replace(&mut self.said_snapshot, true) {
                    eprintln!(
                        "<4>metricsd: cannot write {}: {}",
                        file.display(),
                        util::strip_os_error(&error)
                    );
                }
            }
        }
    }

    /// Writes `event` to the log, at the priority its severity has, and
    /// tells alertd if it is critical.
    fn report(&mut self, event: &Event) {
        let what = match (&event.said, &event.sensor) {
            (Some(said), _) => said.clone(),
            (None, Some(sensor)) => format!("{sensor}: {}", event.text),
            (None, None) => event.text.clone(),
        };
        // The form logd tells the BMC's source by (ADR 0667).
        let line = format!("metricsd: {}{}, {}: {what}", logd::BMC_LINE, event.id, event.when);
        match event.severity {
            Severity::Info => println!("{line}"),
            Severity::Warning => eprintln!("<4>{line}"),
            Severity::Critical => eprintln!("<3>{line}"),
            Severity::NonRecoverable => eprintln!("<2>{line}"),
        }
        if event.severity < Severity::Critical {
            return;
        }
        let detail = format!(
            "The BMC's event log has it as record {}. `bmc events` shows the log and `bmc \
             sensors` what each sensor reads now.",
            event.id
        );
        let alert = Alert::new(
            format!("bmc-event:{}", event.id),
            AlertSeverity::Critical,
            &format!("BMC: {what}"),
            &detail,
        )
        .about(About::Hardware);
        match (self.tell)(&alert) {
            Ok(()) => {
                if std::mem::replace(&mut self.said_tell, false) {
                    println!("metricsd: alertd takes the BMC's events again");
                }
            }
            Err(why) => {
                if !std::mem::replace(&mut self.said_tell, true) {
                    eprintln!(
                        "<3>metricsd: cannot tell alertd of the BMC's event {}: {why}",
                        event.id
                    );
                }
            }
        }
    }

    /// Writes the place the log was read to, when it moved.
    fn save(&mut self) {
        let Some(watch) = &self.watch else { return };
        let now = watch.remembered();
        if now == self.saved {
            return;
        }
        let Some(text) = now.text() else { return };
        let written = self
            .file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&self.file, text));
        match written {
            Ok(()) => {
                self.saved = now;
                if std::mem::replace(&mut self.said_save, false) {
                    println!("metricsd: {} is written again", self.file.display());
                }
            }
            Err(error) => {
                if !std::mem::replace(&mut self.said_save, true) {
                    eprintln!(
                        "<4>metricsd: cannot write {}: {}; a restart would take the log as seen",
                        self.file.display(),
                        util::strip_os_error(&error)
                    );
                }
            }
        }
    }
}

/// The seconds since 1970, now.
fn unix_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use std::rc::Rc;

    use super::*;
    use crate::ipmi::sim::{self, Sim};

    /// A BMC the test changes between steps and the daemon asks.
    #[derive(Clone)]
    struct Shared(Rc<RefCell<Sim>>);

    impl Transport for Shared {
        fn request(&mut self, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<Vec<u8>> {
            self.0.borrow_mut().request(netfn, cmd, data)
        }
    }

    fn record(id: u16, number: u8, name: &str, sensor_type: u8, unit: u8) -> Vec<u8> {
        let mut bytes = sim::full_record(id, number, name);
        bytes[12] = sensor_type;
        bytes[21] = unit;
        bytes
    }

    /// A BMC with an inlet temperature, a fan, a voltage, a power sensor
    /// and a power supply's states, and a log of two entries.
    fn bmc() -> Shared {
        let mut bmc = Sim::new();
        bmc.sdr = vec![
            record(1, 4, "Inlet Temp", 0x01, 1),
            record(2, 5, "Fan1", 0x04, 18),
            record(3, 6, "12V", 0x02, 4),
            record(4, 7, "Pwr Consumption", 0x0B, 6),
            sim::compact_record(5, 9, "PS Status", 1),
        ];
        // Raw 100 is 30 in the unit of these records.
        for number in [4, 5, 6, 7] {
            bmc.readings.insert(number, vec![100, 0x40, 0]);
        }
        bmc.sel = vec![
            sim::sel_entry(1, 100, 0x08, 9, 0x6F, [0x00, 0, 0]),
            sim::sel_entry(2, 1_794_000_000, 0x01, 4, 0x01, [0x59, 0x5A, 0x55]),
        ];
        Shared(Rc::new(RefCell::new(bmc)))
    }

    /// A threshold event of the inlet sensor, at offset `offset` of event
    /// data 1: 0x07 is upper non-critical going high, 0x09 upper critical
    /// going high and 0x0B upper non-recoverable going high.
    fn heat(id: u16, offset: u8) -> [u8; 16] {
        sim::sel_entry(id, 1_794_000_100, 0x01, 4, 0x01, [0x50 | offset, 0x5A, 0x55])
    }

    fn open(bmc: &Shared) -> Open {
        let bmc = bmc.clone();
        Box::new(move || Ok(Box::new(bmc.clone()) as Box<dyn Transport>))
    }

    /// The alerts that were told.
    fn alerts() -> (Tell, Rc<RefCell<Vec<Alert>>>) {
        let told = Rc::new(RefCell::new(Vec::new()));
        let sink = told.clone();
        let tell: Tell = Box::new(move |alert| {
            sink.borrow_mut().push(alert.clone());
            Ok(())
        });
        (tell, told)
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("metricsd-bmc-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_temperatures_fans_and_power_are_series_named_by_their_sensors() {
        let bmc = bmc();
        let mut watch = Watch::new(Remembered::Never);
        let look = watch.look(&mut bmc.clone()).unwrap();
        assert_eq!(
            look.series,
            [
                ("bmc.temp{Inlet Temp}".to_string(), 30.0),
                ("bmc.fan{Fan1}".to_string(), 30.0),
                ("bmc.power{Pwr Consumption}".to_string(), 30.0),
            ]
        );
    }

    #[test]
    fn names_are_made_safe_and_twins_are_told_apart_by_number() {
        let measured = |number, name: &str, kind| Measured {
            number,
            name: name.to_string(),
            kind,
            unit: String::new(),
            value: Some(1.0),
            status: ipmi::Status::Ok,
        };
        let names = series_names(&[
            measured(1, "Temp {1}", Kind::Temperature),
            measured(2, "Temp", Kind::Temperature),
            measured(3, "Temp", Kind::Temperature),
            measured(4, "Temp", Kind::Fan),
            measured(5, "12V", Kind::Voltage),
            measured(6, "", Kind::Power),
            measured(7, "Line\nbreak", Kind::Power),
        ]);
        assert_eq!(
            names,
            [
                Some("bmc.temp{Temp _1_}".to_string()),
                Some("bmc.temp{Temp #2}".to_string()),
                Some("bmc.temp{Temp #3}".to_string()),
                Some("bmc.fan{Temp}".to_string()),
                None,
                Some("bmc.power{sensor 6}".to_string()),
                Some("bmc.power{Line_break}".to_string()),
            ]
        );
    }

    /// A BMC with no event log to give: it refuses Get SEL Info.
    struct NoLog(Shared);

    impl Transport for NoLog {
        fn request(&mut self, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<Vec<u8>> {
            if (netfn, cmd) == (0x0A, 0x40) {
                return Ok(vec![0xC1]);
            }
            self.0.request(netfn, cmd, data)
        }
    }

    #[test]
    fn a_log_that_cannot_be_read_takes_no_series_with_it() {
        let mut watch = Watch::new(Remembered::Never);
        let look = watch.look(&mut NoLog(bmc())).unwrap();
        assert_eq!(look.series.len(), 3);
        assert!(look.log_fault.unwrap().contains("0xC1"));
        assert!(watch.document(0).unwrap().contains("Inlet Temp"));
    }

    #[test]
    fn the_repository_is_read_once_and_again_when_it_changes() {
        let bmc = bmc();
        let mut watch = Watch::new(Remembered::Never);
        watch.look(&mut bmc.clone()).unwrap();
        let reads = bmc.0.borrow().reservations;
        assert_eq!(reads, 1);
        watch.look(&mut bmc.clone()).unwrap();
        watch.look(&mut bmc.clone()).unwrap();
        assert_eq!(bmc.0.borrow().reservations, 1);
        // A sensor added to the repository moves its change time.
        {
            let mut sim = bmc.0.borrow_mut();
            sim.sdr.push(record(6, 8, "Exhaust Temp", 0x01, 1));
            sim.readings.insert(8, vec![120, 0x40, 0]);
            sim.sdr_added = 77;
        }
        let look = watch.look(&mut bmc.clone()).unwrap();
        assert_eq!(bmc.0.borrow().reservations, 2);
        assert!(look.series.contains(&("bmc.temp{Exhaust Temp}".to_string(), 40.0)));
    }

    #[test]
    fn the_first_look_takes_the_log_as_seen_and_a_later_one_tells_what_came() {
        let bmc = bmc();
        let mut watch = Watch::new(Remembered::Never);
        let first = watch.look(&mut bmc.clone()).unwrap();
        assert!(first.events.is_empty());
        assert_eq!(watch.remembered(), Remembered::Entry(Last { id: 2, stamp: 1_794_000_000 }));
        // Nothing new, and the log is not read again.
        let before = bmc.0.borrow().sel.len();
        assert!(watch.look(&mut bmc.clone()).unwrap().events.is_empty());
        assert_eq!(before, 2);
        {
            let mut sim = bmc.0.borrow_mut();
            sim.sel.push(heat(3, 0x09));
            sim.sel.push(sim::sel_entry(4, 1_794_000_200, 0x23, 0, 0xEF, [0xC1, 0x04, 0]));
            sim.sel_added = 5;
        }
        let events = watch.look(&mut bmc.clone()).unwrap().events;
        let ids: Vec<u16> = events.iter().map(|event| event.id).collect();
        assert_eq!(ids, [3, 4]);
        assert_eq!(events[0].severity, Severity::Critical);
        assert_eq!(events[0].sensor.as_deref(), Some("Inlet Temp"));
        assert_eq!(events[0].text, "upper critical going high, asserted");
        assert_eq!(events[1].severity, Severity::Info);
        // They are told once.
        assert!(watch.look(&mut bmc.clone()).unwrap().events.is_empty());
    }

    #[test]
    fn a_restart_goes_on_from_the_entry_it_remembered_and_an_erased_log_is_all_new() {
        let bmc = bmc();
        {
            let mut sim = bmc.0.borrow_mut();
            sim.sel.push(heat(3, 0x07));
        }
        let mut watch = Watch::new(Remembered::Entry(Last { id: 2, stamp: 1_794_000_000 }));
        let events = watch.look(&mut bmc.clone()).unwrap().events;
        assert_eq!(events.iter().map(|event| event.id).collect::<Vec<_>>(), [3]);
        assert_eq!(events[0].severity, Severity::Warning);
        // The remembered entry is no longer in the log: it was erased, and
        // what is there now is new.
        let mut watch = Watch::new(Remembered::Entry(Last { id: 9, stamp: 5 }));
        let events = watch.look(&mut bmc.clone()).unwrap().events;
        assert_eq!(events.len(), 3);
        // A log that was empty has only new entries.
        let mut watch = Watch::new(Remembered::Empty);
        assert_eq!(watch.look(&mut bmc.clone()).unwrap().events.len(), 3);
    }

    #[test]
    fn a_critical_event_is_logged_and_told_to_alertd_as_hardware() {
        let bmc = bmc();
        let dir = folder("alert");
        let (tell, told) = alerts();
        let mut daemon = Bmc::new(open(&bmc), tell, &dir, &dir.join("live"));
        let series = daemon.step();
        assert_eq!(series.len(), 3);
        assert!(told.borrow().is_empty());
        {
            let mut sim = bmc.0.borrow_mut();
            sim.sel.push(heat(3, 0x07));
            sim.sel.push(heat(4, 0x09));
            sim.sel.push(heat(5, 0x0B));
            sim.sel_added = 9;
        }
        daemon.step();
        let told = told.borrow();
        // The warning is only logged.
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!(told[0].key, "bmc-event:4");
        // The title is the event's plain sentence.
        assert_eq!(told[0].title, "BMC: The temperature is above its critical limit (Inlet Temp).");
        assert_eq!(told[0].kind(), Some(About::Hardware));
        assert_eq!(told[0].severity, AlertSeverity::Critical);
        assert!(told[0].detail.contains("record 4"), "{}", told[0].detail);
        assert_eq!(told[1].key, "bmc-event:5");
        assert!(
            told[1].title.contains("past which the hardware may be damaged"),
            "{}",
            told[1].title
        );
    }

    #[test]
    fn what_was_looked_at_is_kept_so_that_a_restart_does_not_replay_the_log() {
        let bmc = bmc();
        let dir = folder("restart");
        let (tell, told) = alerts();
        let mut first = Bmc::new(open(&bmc), tell, &dir, &dir.join("live"));
        first.step();
        assert_eq!(fs::read_to_string(dir.join("bmc-events")).unwrap(), "2 1794000000\n");
        // metricsd restarts; the log has gained a critical entry while it
        // was away, and only that is new.
        {
            let mut sim = bmc.0.borrow_mut();
            sim.sel.push(heat(3, 0x09));
            sim.sel_added = 3;
        }
        let (tell, told_again) = alerts();
        let mut second = Bmc::new(open(&bmc), tell, &dir, &dir.join("live"));
        second.step();
        assert!(told.borrow().is_empty());
        assert_eq!(told_again.borrow().len(), 1);
        assert_eq!(told_again.borrow()[0].key, "bmc-event:3");
        assert_eq!(fs::read_to_string(dir.join("bmc-events")).unwrap(), "3 1794000100\n");
        // A third start with the log as it is tells nothing.
        let (tell, told_third) = alerts();
        Bmc::new(open(&bmc), tell, &dir, &dir.join("live")).step();
        assert!(told_third.borrow().is_empty());
    }

    #[test]
    fn a_machine_with_no_bmc_has_no_series_and_no_file() {
        let dir = folder("none");
        let (tell, told) = alerts();
        let open: Open = Box::new(|| Err(io::Error::from(io::ErrorKind::NotFound)));
        let mut daemon = Bmc::new(open, tell, &dir, &dir.join("live"));
        assert!(daemon.step().is_empty());
        assert!(daemon.step().is_empty());
        assert!(!dir.join("bmc-events").exists());
        assert!(told.borrow().is_empty());
    }

    #[test]
    fn an_interface_that_cannot_be_opened_is_said_once_and_tried_again() {
        let bmc = bmc();
        let dir = folder("denied");
        let (tell, _) = alerts();
        let allowed = Rc::new(RefCell::new(false));
        let gate = allowed.clone();
        let inner = open(&bmc);
        let mut inner = inner;
        let open: Open = Box::new(move || {
            if *gate.borrow() {
                inner()
            } else {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            }
        });
        let mut daemon = Bmc::new(open, tell, &dir, &dir.join("live"));
        assert!(daemon.step().is_empty());
        assert!(daemon.said_open);
        *allowed.borrow_mut() = true;
        assert_eq!(daemon.step().len(), 3);
        assert!(!daemon.said_open);
    }

    #[test]
    fn a_bmc_that_stops_answering_gives_nothing_and_goes_on_when_it_answers() {
        let bmc = bmc();
        let dir = folder("silent");
        let (tell, _) = alerts();
        let calls = Rc::new(RefCell::new(0));
        let counted = calls.clone();
        let shared = bmc.clone();
        let open: Open = Box::new(move || {
            *counted.borrow_mut() += 1;
            let link = shared.clone();
            if *counted.borrow() == 2 {
                return Ok(Box::new(Refuses) as Box<dyn Transport>);
            }
            Ok(Box::new(link) as Box<dyn Transport>)
        });
        let mut daemon = Bmc::new(open, tell, &dir, &dir.join("live"));
        assert_eq!(daemon.step().len(), 3);
        assert!(daemon.step().is_empty());
        assert!(daemon.said_look);
        assert_eq!(daemon.step().len(), 3);
        assert!(!daemon.said_look);
    }

    /// A link whose BMC never answers.
    struct Refuses;

    impl Transport for Refuses {
        fn request(&mut self, _: u8, _: u8, _: &[u8]) -> io::Result<Vec<u8>> {
            Err(io::Error::from(io::ErrorKind::TimedOut))
        }
    }

    #[test]
    fn the_remembered_place_is_read_from_its_file_and_a_file_that_does_not_read_is_never() {
        let dir = folder("file");
        let path = dir.join("bmc-events");
        assert_eq!(Remembered::read(&path), Remembered::Never);
        fs::write(&path, "empty\n").unwrap();
        assert_eq!(Remembered::read(&path), Remembered::Empty);
        fs::write(&path, "7 1794000000\n").unwrap();
        assert_eq!(
            Remembered::read(&path),
            Remembered::Entry(Last { id: 7, stamp: 1_794_000_000 })
        );
        for wrong in ["", "7", "x y", "70000 1", "1 -1"] {
            fs::write(&path, wrong).unwrap();
            assert_eq!(Remembered::read(&path), Remembered::Never, "{wrong:?}");
        }
    }

    fn live(dir: &Path) -> PathBuf {
        dir.join("live")
    }

    fn document(dir: &Path) -> serde_json::Value {
        let text = fs::read_to_string(live(dir).join("bmc")).unwrap();
        assert!(text.ends_with('\n') || !text.contains('\n'), "one line");
        serde_json::from_str(&text).unwrap()
    }

    fn with_dcmi(bmc: &Shared) {
        let mut sim = bmc.0.borrow_mut();
        sim.dcmi = true;
        sim.readings.insert(9, vec![0, 0xC0, 0x03, 0x00]);
    }

    #[test]
    fn the_snapshot_has_the_bmc_its_power_sensors_log_and_events() {
        let bmc = bmc();
        with_dcmi(&bmc);
        bmc.0.borrow_mut().power_limit = Some((0x11, 350, 1000, 1));
        let dir = folder("snapshot");
        let (tell, _) = alerts();
        let mut daemon = Bmc::new(open(&bmc), tell, &dir, &live(&dir));
        daemon.clock = Box::new(|| 1_794_000_000);
        let series = daemon.step();
        assert!(series.contains(&("bmc.watts".to_string(), 312.0)), "{series:?}");
        let found = document(&dir);
        assert_eq!(found["format"], 1);
        assert_eq!(found["time"], "2026-11-06T21:20:00Z");
        assert_eq!(
            found["bmc"],
            serde_json::json!({"maker":"Dell","firmware":"3.20","ipmi_version":"2.0","lan_address":"10.1.2.3"})
        );
        assert_eq!(found["identify"], "off");
        assert_eq!(
            found["power"],
            serde_json::json!({"watts":312,"minimum":288,"maximum":388,"average":319,"period_seconds":86400})
        );
        assert_eq!(found["power_cap"], serde_json::json!({"watts":350,"active":true}));
        assert_eq!(found["sensors"].as_array().unwrap().len(), 5);
        assert_eq!(found["sensors"][0]["name"], "Inlet Temp");
        // Beside each sensor, the instance its series is kept under: each
        // one a series of the step, and every sensor's series one of them.
        let kept: Vec<&str> =
            found["series"].as_array().unwrap().iter().filter_map(|one| one.as_str()).collect();
        assert_eq!(found["series"].as_array().unwrap().len(), 5);
        assert_eq!(kept[0], "Inlet Temp");
        let sensors: Vec<&String> =
            series.iter().map(|(name, _)| name).filter(|name| *name != "bmc.watts").collect();
        assert_eq!(kept.len(), sensors.len(), "{kept:?} {sensors:?}");
        for instance in kept {
            let wanted = format!("{{{instance}}}");
            assert!(sensors.iter().any(|name| name.ends_with(&wanted)), "{instance}");
        }
        // Two entries of 16 bytes in a log of 0x0F00.
        assert_eq!(
            found["log"],
            serde_json::json!({"entries":2,"free_bytes":3808,"capacity":240,"overflow":false})
        );
        let ids: Vec<u64> =
            found["events"].as_array().unwrap().iter().map(|e| e["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [1, 2]);
        assert_eq!(found["events"][1]["time"], "2026-11-06T21:20:00Z");
    }

    #[test]
    fn a_bmc_without_dcmi_has_no_power_and_no_watts_series() {
        let bmc = bmc();
        let dir = folder("no-dcmi");
        let (tell, _) = alerts();
        let mut daemon = Bmc::new(open(&bmc), tell, &dir, &live(&dir));
        let series = daemon.step();
        assert!(series.iter().all(|(name, _)| name != "bmc.watts"));
        let found = document(&dir);
        assert!(found["power"].is_null() && found["power_cap"].is_null());
        assert_eq!(live(&dir).join("bmc").metadata().unwrap().permissions().mode() & 0o777, 0o644);
        assert!(!live(&dir).join("bmc.partial").exists());
    }

    #[test]
    fn a_bmc_that_refuses_chassis_status_still_has_a_snapshot() {
        let bmc = bmc();
        bmc.0.borrow_mut().chassis_status = None;
        let dir = folder("no-status");
        let (tell, _) = alerts();
        let mut daemon = Bmc::new(open(&bmc), tell, &dir, &live(&dir));
        assert_eq!(daemon.step().len(), 3);
        assert!(document(&dir)["identify"].is_null());
    }

    #[test]
    fn only_the_newest_200_events_are_in_the_snapshot_oldest_first() {
        let bmc = bmc();
        {
            let mut sim = bmc.0.borrow_mut();
            sim.sel =
                (1..=230).map(|id| sim::sel_entry(id, 100, 0x08, 9, 0x6F, [0, 0, 0])).collect();
        }
        let dir = folder("many");
        let (tell, _) = alerts();
        Bmc::new(open(&bmc), tell, &dir, &live(&dir)).step();
        let found = document(&dir);
        let events = found["events"].as_array().unwrap();
        assert_eq!(
            (events.len(), events[0]["id"].as_u64(), events[199]["id"].as_u64()),
            (200, Some(31), Some(230))
        );
    }

    #[test]
    fn the_cap_is_asked_every_tenth_step_and_the_bmc_itself_every_sixtieth() {
        let bmc = bmc();
        with_dcmi(&bmc);
        let dir = folder("rare");
        let (tell, _) = alerts();
        let mut daemon = Bmc::new(open(&bmc), tell, &dir, &live(&dir));
        daemon.step();
        assert_eq!(document(&dir)["power_cap"]["watts"], serde_json::Value::Null);
        {
            let mut sim = bmc.0.borrow_mut();
            sim.power_limit = Some((0x11, 350, 1000, 1));
            sim.device_id[2] = 0x04;
        }
        for _ in 1..10 {
            daemon.step();
        }
        let found = document(&dir);
        assert_eq!(found["power_cap"]["watts"], serde_json::Value::Null);
        daemon.step();
        assert_eq!(document(&dir)["power_cap"]["watts"], 350);
        assert_eq!(document(&dir)["bmc"]["firmware"], "3.20");
        for _ in 11..60 {
            daemon.step();
        }
        assert_eq!(document(&dir)["bmc"]["firmware"], "3.20");
        daemon.step();
        assert_eq!(document(&dir)["bmc"]["firmware"], "4.20");
    }

    #[test]
    fn a_bmc_that_stops_answering_leaves_the_last_snapshot_with_its_time() {
        let bmc = bmc();
        let dir = folder("stale");
        let (tell, _) = alerts();
        let calls = Rc::new(RefCell::new(0));
        let counted = calls.clone();
        let shared = bmc.clone();
        let open: Open = Box::new(move || {
            *counted.borrow_mut() += 1;
            if *counted.borrow() == 2 {
                return Ok(Box::new(Refuses) as Box<dyn Transport>);
            }
            Ok(Box::new(shared.clone()) as Box<dyn Transport>)
        });
        let mut daemon = Bmc::new(open, tell, &dir, &live(&dir));
        daemon.clock = Box::new(|| 1_794_000_000);
        daemon.step();
        daemon.clock = Box::new(|| 1_794_000_600);
        assert!(daemon.step().is_empty());
        assert_eq!(document(&dir)["time"], "2026-11-06T21:20:00Z");
    }

    #[test]
    fn a_machine_with_no_bmc_has_no_snapshot() {
        let dir = folder("no-file");
        let (tell, _) = alerts();
        let open: Open = Box::new(|| Err(io::Error::from(io::ErrorKind::NotFound)));
        Bmc::new(open, tell, &dir, &live(&dir)).step();
        assert!(!live(&dir).join("bmc").exists());
    }

    /// A daemon whose clock a test sets, and the identify requests the
    /// BMC got.
    fn keeper(name: &str) -> (Bmc, Shared, PathBuf, Rc<RefCell<i64>>) {
        let bmc = bmc();
        let dir = folder(name);
        let (tell, _) = alerts();
        let mut daemon = Bmc::new(open(&bmc), tell, &dir, &live(&dir));
        let now = Rc::new(RefCell::new(1_794_000_000));
        let clock = now.clone();
        daemon.clock = Box::new(move || *clock.borrow());
        let until = live(&dir).join("identify-until");
        fs::create_dir_all(live(&dir)).unwrap();
        (daemon, bmc, until, now)
    }

    #[test]
    fn a_blink_of_300_seconds_is_sent_as_255_then_45_and_then_ends() {
        let (mut daemon, bmc, until, now) = keeper("keeper");
        fs::write(&until, "2026-11-06T21:25:00Z\n").unwrap();
        daemon.step();
        *now.borrow_mut() += 255;
        daemon.step();
        assert!(until.exists());
        *now.borrow_mut() += 45;
        daemon.step();
        assert!(!until.exists());
        // The last is the light turned off, which the 45 seconds had done.
        assert_eq!(bmc.0.borrow().identifies, [vec![255], vec![45], vec![0]]);
        daemon.step();
        assert_eq!(bmc.0.borrow().identifies.len(), 3);
    }

    #[test]
    fn a_blink_the_bmc_refuses_is_kept_for_the_next_step_and_a_bad_file_is_left() {
        let (mut daemon, bmc, until, _) = keeper("keeper-refused");
        fs::write(&until, "2026-11-06T21:25:00Z\n").unwrap();
        bmc.0.borrow_mut().identify_refused = true;
        daemon.step();
        assert!(until.exists() && daemon.said_keep);
        bmc.0.borrow_mut().identify_refused = false;
        daemon.step();
        assert!(!daemon.said_keep);
        assert_eq!(bmc.0.borrow().identifies, [vec![255]]);
        fs::write(&until, "soon").unwrap();
        daemon.step();
        assert!(until.exists() && daemon.said_keep);
        assert_eq!(bmc.0.borrow().identifies.len(), 1);
    }

    #[test]
    fn the_when_of_an_event_is_utc_to_the_second_or_the_time_since_start_or_none() {
        let entry = |stamp: u32, kind: u8| {
            let mut bytes = sim::sel_entry(7, stamp, 0x08, 9, 0x6F, [0, 0, 0]);
            bytes[2] = kind;
            let mut bmc = Sim::new();
            bmc.sel = vec![bytes];
            ipmi::read_log(&mut bmc).unwrap().remove(0)
        };
        assert_eq!(event_of(&entry(1_794_000_000, 0x02), &[]).when, "2026-11-06T21:20:00Z");
        assert_eq!(event_of(&entry(100, 0x02), &[]).when, "start +00:01:40");
        assert_eq!(event_of(&entry(0, 0xF0), &[]).when, "no time");
    }
}
