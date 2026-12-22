// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the BMC's snapshot says (`/system/live/metrics/bmc`, metricsd(8)),
//! as the Server page wants it: the supplies and whether they are
//! redundant, the power, the air and the fans, the voltages, the log and
//! the newest events.
//!
//! metricsd writes the snapshot, so that a person who may not use the BMC
//! reads what it said a minute ago. Its sensors are the objects of `bmc
//! sensors --json`. What kind a sensor is, is told by its type and unit,
//! its readings by `value` and its states by `state` (a numeric sensor)
//! or `asserted` (a discrete one). The snapshot says no event/reading
//! type, so a redundancy sensor, the type 0x0B of IPMI, is told by the
//! states it asserts: "fully redundant", "redundancy lost" and the rest.
//!
//! A sensor the snapshot does not give leaves its part `null` or empty.
//! The series of each sensor is the instance metricsd keeps its history
//! under (`Inlet Temp` of `bmc.temp{Inlet Temp}`), which the snapshot gives
//! beside the sensors, so that the page asks for the right ones.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The snapshot, as much of it as the page reads. A member that is not
/// there is as if the BMC had not said it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Snapshot {
    time: Option<String>,
    bmc: Option<Identity>,
    identify: Option<String>,
    power: Option<Draw>,
    power_cap: Option<Cap>,
    sensors: Vec<Sensor>,
    /// Beside `sensors`: the instance of each one's series, if it has one.
    series: Vec<Option<String>>,
    log: Option<Log>,
    events: Vec<Value>,
}

/// Who the BMC is.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Identity {
    maker: Option<String>,
    firmware: Option<String>,
    ipmi_version: Option<String>,
    lan_address: Option<String>,
}

/// The machine's draw by DCMI.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Draw {
    watts: f64,
}

/// The power cap.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Cap {
    watts: Option<f64>,
    active: bool,
}

/// How full the log is.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Log {
    entries: u64,
    capacity: u64,
    overflow: bool,
}

/// One sensor, as `bmc sensors --json` has it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Sensor {
    number: u8,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    entity: String,
    entity_instance: u8,
    unit: String,
    status: String,
    value: Option<f64>,
    state: Option<String>,
    asserted: Vec<String>,
    thresholds: Limits,
}

/// The two limits above a reading that the page tells.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Limits {
    upper_non_critical: Option<f64>,
    upper_critical: Option<f64>,
}

/// Who the BMC is, and when the snapshot was written.
#[derive(Debug, Serialize)]
pub(crate) struct Bmc {
    maker: Option<String>,
    firmware: Option<String>,
    ipmi_version: Option<String>,
    lan_address: Option<String>,
    /// When metricsd wrote the snapshot, RFC 3339 in UTC.
    read: Option<String>,
}

/// A power supply.
#[derive(Debug, Serialize)]
pub(crate) struct Supply {
    /// `PSU 1`, by the order of the entity instances.
    name: String,
    /// The series of its output sensor, `bmc.power{series}`.
    series: Option<String>,
    /// `on`, `failed`, `no-power`, `warning` or `absent`.
    state: &'static str,
    /// The states the BMC says it is in.
    words: Option<String>,
    watts_in: Option<f64>,
    watts_out: Option<f64>,
    volts_in: Option<f64>,
}

/// The machine's draw and where the number comes from.
#[derive(Debug, Serialize)]
pub(crate) struct Power {
    watts: f64,
    /// `dcmi` or `sensor`.
    from: &'static str,
    cap: Cap,
}

/// A fan.
#[derive(Debug, Serialize)]
pub(crate) struct Fan {
    name: String,
    /// The series of its speed, `bmc.fan{series}`.
    series: Option<String>,
    rpm: Option<f64>,
    /// `ok`, `warning`, `critical`, `absent` or `unknown`.
    state: &'static str,
}

/// The air and the fans.
#[derive(Debug, Default, Serialize)]
pub(crate) struct Cooling {
    inlet: Option<f64>,
    exhaust: Option<f64>,
    /// The inlet's alert limit, in degrees.
    inlet_limit: Option<f64>,
    /// The series of the two temperatures, `bmc.temp{sensor}`.
    inlet_sensor: Option<String>,
    exhaust_sensor: Option<String>,
    pub(crate) fans: Vec<Fan>,
    pub(crate) fans_redundant: Option<&'static str>,
}

/// How full the BMC's event log is.
#[derive(Debug, Serialize)]
pub(crate) struct LogFill {
    entries: u64,
    capacity: u64,
    overflow: bool,
}

/// A voltage.
#[derive(Debug, Serialize)]
pub(crate) struct Voltage {
    name: String,
    volts: f64,
    /// `ok`, `warning`, `critical`, `absent` or `unknown`.
    state: &'static str,
}

impl LogFill {
    /// Whether it lost entries or is at 90 percent or more.
    pub(crate) fn nearly_full(&self) -> bool {
        self.overflow || (self.capacity > 0 && self.entries * 100 >= self.capacity * 90)
    }
}

impl Supply {
    /// Whether it failed or has no power.
    pub(crate) fn is_down(&self) -> bool {
        matches!(self.state, "failed" | "no-power")
    }
}

/// What the snapshot says of the machine's parts.
#[derive(Debug, Default)]
pub(crate) struct Picture {
    pub(crate) supplies: Vec<Supply>,
    pub(crate) supplies_redundant: Option<&'static str>,
    pub(crate) power: Option<Power>,
    pub(crate) cooling: Cooling,
    pub(crate) log: Option<LogFill>,
    pub(crate) events: Vec<Value>,
    pub(crate) voltages: Vec<Voltage>,
}

/// The snapshot in the file at `path`; none when it is not there, is
/// not readable or is not a snapshot.
pub(crate) fn read_at(path: &Path) -> Option<Snapshot> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// How redundant something is, from the states of a redundancy sensor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Redundancy {
    Redundant,
    Degraded,
    NotRedundant,
}

impl Redundancy {
    /// What a state of a redundancy sensor says, if it is one of them.
    fn of_state(state: &str) -> Option<Redundancy> {
        if state.starts_with("redundancy degraded") {
            Some(Redundancy::Degraded)
        } else if state.starts_with("non-redundant") || state == "redundancy lost" {
            Some(Redundancy::NotRedundant)
        } else if state == "fully redundant" {
            Some(Redundancy::Redundant)
        } else {
            None
        }
    }

    fn word(self) -> &'static str {
        match self {
            Redundancy::Redundant => "redundant",
            Redundancy::Degraded => "degraded",
            Redundancy::NotRedundant => "not-redundant",
        }
    }
}

/// What a numeric sensor measures, as metricsd keeps its series.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    Temperature,
    Fan,
    Power,
}

impl Sensor {
    fn measure(&self) -> Option<Measure> {
        match self.unit.as_str() {
            "°C" | "°F" | "K" => Some(Measure::Temperature),
            "RPM" => Some(Measure::Fan),
            "W" => Some(Measure::Power),
            _ => None,
        }
    }

    /// How redundant the sensor says its parts are; none for a sensor
    /// that is not a redundancy sensor.
    fn redundancy(&self) -> Option<Redundancy> {
        self.asserted.iter().filter_map(|state| Redundancy::of_state(state)).max()
    }

    /// The reading in degrees Celsius.
    fn celsius(&self) -> Option<f64> {
        let value = self.value?;
        Some(match self.unit.as_str() {
            "°F" => (value - 32.0) / 1.8,
            "K" => value - 273.15,
            _ => value,
        })
    }

    /// How the reading stands: the words of a numeric sensor's `state`
    /// in the page's.
    fn level(&self) -> &'static str {
        match (self.status.as_str(), self.state.as_deref()) {
            ("ok", Some("ok") | None) => "ok",
            ("ok", Some(state)) if state.ends_with("non-critical") => "warning",
            ("ok", Some(_)) => "critical",
            ("not_reachable", _) => "unknown",
            _ => "absent",
        }
    }

    /// The upper limit the page draws: the first the sensor has, the
    /// alert before the critical one.
    fn limit(&self) -> Option<f64> {
        self.thresholds.upper_non_critical.or(self.thresholds.upper_critical)
    }

    /// Whether the sensor is the air at the front: the entity 0x37 or 0x40
    /// the IPMI names the inlet, or a name that says so.
    fn is_inlet(&self) -> bool {
        self.measure() == Some(Measure::Temperature)
            && !self.is_exhaust()
            && (self.entity == "air inlet" || self.name.to_lowercase().contains("inlet"))
    }

    fn is_exhaust(&self) -> bool {
        self.measure() == Some(Measure::Temperature) && self.name.to_lowercase().contains("exhaust")
    }
}

/// `value` as the page reads a number: rounded to 2 decimals, so that a
/// conversion's dust does not show.
fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The states, said as a sentence's start: the first letter a capital.
fn words(states: &[String]) -> Option<String> {
    let text = states.join(", ");
    let mut letters = text.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// What a power supply's states say of it.
fn supply_state(states: &[String]) -> &'static str {
    let has = |part: &str| states.iter().any(|state| state.contains(part));
    if has("failure detected") {
        "failed"
    } else if has("input lost") {
        "no-power"
    } else if has("predictive failure") || has("out of range") || has("configuration error") {
        "warning"
    } else if has("presence detected") || has("in standby") {
        "on"
    } else {
        "absent"
    }
}

impl Snapshot {
    /// The BMC and when it was read.
    pub(crate) fn bmc(&self) -> Bmc {
        let who = self.bmc.clone().unwrap_or_default();
        Bmc {
            maker: who.maker,
            firmware: who.firmware,
            ipmi_version: who.ipmi_version,
            lan_address: who.lan_address,
            read: self.time.clone(),
        }
    }

    /// What the light is doing: `off`, `on`, `timed`, or none when the BMC
    /// does not say.
    pub(crate) fn identify(&self) -> Option<&str> {
        self.identify.as_deref()
    }

    /// The BMC's maker and firmware, for the table of firmware.
    pub(crate) fn who(&self) -> (Option<&str>, Option<&str>) {
        let who = self.bmc.as_ref();
        (who.and_then(|who| who.maker.as_deref()), who.and_then(|who| who.firmware.as_deref()))
    }

    /// The series of each sensor, in order, as metricsd wrote them beside
    /// the sensors; none for each when the two lists do not match, as a
    /// snapshot that does not give them.
    fn series(&self) -> Vec<Option<String>> {
        if self.series.len() == self.sensors.len() {
            self.series.clone()
        } else {
            vec![None; self.sensors.len()]
        }
    }

    /// The most redundant-ness that the sensors of these types say.
    fn redundancy(&self, kinds: &[&str]) -> Option<&'static str> {
        let worst = self
            .sensors
            .iter()
            .filter(|sensor| kinds.contains(&sensor.kind.as_str()))
            .filter_map(Sensor::redundancy)
            .max()?;
        Some(worst.word())
    }

    /// The power supplies: the sensors of type power supply, by the
    /// instance of their entity, with the numeric sensors of the same
    /// entity.
    fn supplies(&self, series: &[Option<String>]) -> Vec<Supply> {
        let mut by_instance: BTreeMap<u8, Vec<String>> = BTreeMap::new();
        for sensor in &self.sensors {
            if sensor.kind == "power supply" && sensor.redundancy().is_none() {
                by_instance
                    .entry(sensor.entity_instance)
                    .or_default()
                    .extend(sensor.asserted.clone());
            }
        }
        let mut supplies = Vec::new();
        for (instance, states) in by_instance {
            let mine: Vec<(usize, &Sensor)> = self
                .sensors
                .iter()
                .enumerate()
                .filter(|(_, sensor)| {
                    sensor.entity == "power supply"
                        && sensor.entity_instance == instance
                        && sensor.value.is_some()
                })
                .collect();
            let numeric = |unit: &str, input: bool| {
                mine.iter().copied().find(|(_, sensor)| {
                    sensor.unit == unit && sensor.name.to_lowercase().contains("input") == input
                })
            };
            let output = numeric("W", false);
            supplies.push(Supply {
                name: format!("PSU {}", supplies.len() + 1),
                series: output.and_then(|(at, _)| series[at].clone()),
                state: supply_state(&states),
                words: words(&states),
                watts_in: numeric("W", true).and_then(|(_, sensor)| sensor.value).map(rounded),
                watts_out: output.and_then(|(_, sensor)| sensor.value).map(rounded),
                volts_in: numeric("V", false).and_then(|(_, sensor)| sensor.value).map(rounded),
            });
        }
        supplies
    }

    /// The machine's draw: the BMC's DCMI reading, else a power sensor of
    /// the machine, else what its supplies deliver together.
    fn power(&self, supplies: &[Supply]) -> Option<Power> {
        let cap = self.power_cap.clone().unwrap_or_default();
        if let Some(draw) = &self.power {
            return Some(Power { watts: draw.watts, from: "dcmi", cap });
        }
        let machine = self.sensors.iter().find(|sensor| {
            sensor.measure() == Some(Measure::Power)
                && sensor.entity != "power supply"
                && sensor.value.is_some()
        });
        let delivered: Vec<f64> = supplies.iter().filter_map(|supply| supply.watts_out).collect();
        let watts = match machine.and_then(|sensor| sensor.value) {
            Some(watts) => watts,
            None if delivered.is_empty() => return None,
            None => delivered.iter().sum(),
        };
        Some(Power { watts: rounded(watts), from: "sensor", cap })
    }

    fn cooling(&self, series: &[Option<String>]) -> Cooling {
        let first = |wanted: fn(&Sensor) -> bool| {
            self.sensors.iter().enumerate().find(|(_, sensor)| wanted(sensor))
        };
        let inlet = first(Sensor::is_inlet);
        let exhaust = first(Sensor::is_exhaust);
        let fans = self
            .sensors
            .iter()
            .enumerate()
            .filter(|(_, sensor)| sensor.measure() == Some(Measure::Fan))
            .map(|(at, sensor)| Fan {
                name: sensor.name.clone(),
                series: series[at].clone(),
                rpm: sensor.value.map(rounded),
                state: sensor.level(),
            })
            .collect();
        Cooling {
            inlet: inlet.and_then(|(_, sensor)| sensor.celsius()).map(rounded),
            exhaust: exhaust.and_then(|(_, sensor)| sensor.celsius()).map(rounded),
            inlet_limit: inlet.and_then(|(_, sensor)| sensor.limit()).map(rounded),
            inlet_sensor: inlet.and_then(|(at, _)| series[at].clone()),
            exhaust_sensor: exhaust.and_then(|(at, _)| series[at].clone()),
            fans,
            fans_redundant: self.redundancy(&["fan", "cooling device"]),
        }
    }

    fn voltages(&self) -> Vec<Voltage> {
        self.sensors
            .iter()
            .filter(|sensor| sensor.unit == "V")
            .filter_map(|sensor| {
                Some(Voltage {
                    name: sensor.name.clone(),
                    volts: rounded(sensor.value?),
                    state: sensor.level(),
                })
            })
            .collect()
    }

    /// What the snapshot says of the machine's parts.
    pub(crate) fn picture(&self) -> Picture {
        let series = self.series();
        let supplies = self.supplies(&series);
        Picture {
            supplies_redundant: self.redundancy(&["power supply", "power unit"]),
            power: self.power(&supplies),
            supplies,
            cooling: self.cooling(&series),
            log: self.log.as_ref().map(|log| LogFill {
                entries: log.entries,
                capacity: log.capacity,
                overflow: log.overflow,
            }),
            events: self.events.clone(),
            voltages: self.voltages(),
        }
    }
}

impl Supply {
    /// The supply as a line of text.
    pub(crate) fn line(&self) -> String {
        let mut line = format!("{}: {}", self.name, self.state);
        if let Some(watts) = self.watts_out {
            line.push_str(&format!(", {watts} W out"));
        }
        if let Some(watts) = self.watts_in {
            line.push_str(&format!(", {watts} W in"));
        }
        if let Some(volts) = self.volts_in {
            line.push_str(&format!(", {volts} V in"));
        }
        line
    }
}

impl Fan {
    /// The fan as a line of text.
    pub(crate) fn line(&self) -> String {
        match self.rpm {
            Some(rpm) => format!("{}: {rpm} RPM, {}", self.name, self.state),
            None => format!("{}: {}", self.name, self.state),
        }
    }
}

impl Voltage {
    /// The voltage as a line of text.
    pub(crate) fn line(&self) -> String {
        format!("{}: {} V, {}", self.name, self.volts, self.state)
    }
}

impl Cap {
    /// The cap in words.
    pub(crate) fn text(&self) -> String {
        match (self.watts, self.active) {
            (Some(watts), true) => format!("capped at {watts} W"),
            (Some(watts), false) => format!("a cap of {watts} W is set but off"),
            (None, _) => "no cap".to_string(),
        }
    }
}

impl Power {
    /// The draw as a line of text.
    pub(crate) fn text(&self) -> String {
        let from = if self.from == "dcmi" { "the BMC's power reading" } else { "a power sensor" };
        format!("{} W, from {from}; {}", self.watts, self.cap.text())
    }
}

impl Cooling {
    /// The air as a line of text, or none when no temperature is told.
    pub(crate) fn air_text(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(inlet) = self.inlet {
            parts.push(format!("inlet {inlet} °C"));
        }
        if let Some(exhaust) = self.exhaust {
            parts.push(format!("exhaust {exhaust} °C"));
        }
        if parts.is_empty() {
            return None;
        }
        let mut line = parts.join(", ");
        if let Some(limit) = self.inlet_limit {
            line.push_str(&format!(" (the inlet alerts at {limit} °C)"));
        }
        Some(line)
    }
}

impl Bmc {
    /// The BMC as a line of text.
    pub(crate) fn text(&self) -> String {
        let mut parts = vec![self.maker.clone().unwrap_or_else(|| "unknown maker".to_string())];
        if let Some(firmware) = &self.firmware {
            parts.push(format!("firmware {firmware}"));
        }
        if let Some(version) = &self.ipmi_version {
            parts.push(format!("IPMI {version}"));
        }
        if let Some(address) = &self.lan_address {
            parts.push(format!("address {address}"));
        }
        if let Some(read) = &self.read {
            parts.push(format!("read {read}"));
        }
        parts.join(", ")
    }
}

impl LogFill {
    /// The log as a line of text.
    pub(crate) fn text(&self) -> String {
        let full = if self.overflow { "; it is full and has stopped recording" } else { "" };
        format!("{} of {} entries{full}", self.entries, self.capacity)
    }
}

/// Redundancy as a phrase, for a line of text.
pub(crate) fn redundancy_words(word: Option<&str>) -> &'static str {
    match word {
        Some("redundant") => "redundant",
        Some("not-redundant") => "not redundant",
        Some("degraded") => "degraded",
        _ => "not told",
    }
}

/// The newest `count` events of the snapshot as lines: when, what the
/// sensor was and what happened.
pub(crate) fn event_lines(events: &[Value], count: usize) -> Vec<String> {
    let field = |event: &Value, key: &str| event[key].as_str().map(str::to_string);
    let skip = events.len().saturating_sub(count);
    events[skip..]
        .iter()
        .map(|event| {
            let when = field(event, "time")
                .or_else(|| {
                    event["since_start"].as_u64().map(|seconds| format!("start +{seconds} s"))
                })
                .unwrap_or_else(|| "no time".to_string());
            let sensor = field(event, "sensor").or_else(|| field(event, "sensor_type"));
            let what = field(event, "event").unwrap_or_default();
            match (sensor, field(event, "severity")) {
                (Some(sensor), Some(severity)) => format!("{when}  {sensor}: {what} ({severity})"),
                (Some(sensor), None) => format!("{when}  {sensor}: {what}"),
                (None, _) => format!("{when}  {what}"),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::fixture::{reading, states};
    use super::*;

    /// A snapshot of `sensors`, with their series as metricsd writes them.
    fn snapshot(sensors: &[Value]) -> Snapshot {
        let series = super::super::fixture::series(sensors);
        serde_json::from_value(json!({"sensors": sensors, "series": series})).unwrap()
    }

    fn supply(asserted: &[&str]) -> &'static str {
        let sensors = vec![states(1, "PS Status", "power supply", ("power supply", 1), asserted)];
        snapshot(&sensors).picture().supplies[0].state
    }

    #[test]
    fn a_supply_is_told_by_the_states_its_status_sensor_asserts() {
        assert_eq!(supply(&["presence detected"]), "on");
        assert_eq!(supply(&["presence detected", "in standby"]), "on");
        assert_eq!(supply(&["presence detected", "input lost (AC or DC)"]), "no-power");
        assert_eq!(supply(&["presence detected", "input lost or out of range"]), "no-power");
        assert_eq!(supply(&["presence detected", "failure detected"]), "failed");
        assert_eq!(supply(&["failure detected", "input lost (AC or DC)"]), "failed");
        assert_eq!(supply(&["presence detected", "predictive failure"]), "warning");
        assert_eq!(supply(&["presence detected", "input out of range, but present"]), "warning");
        assert_eq!(supply(&["presence detected", "configuration error"]), "warning");
        assert_eq!(supply(&[]), "absent");
        assert_eq!(supply(&["state 9"]), "absent");
    }

    #[test]
    fn a_supply_has_its_words_its_volts_and_the_watts_of_its_output_sensor() {
        let sensors = vec![
            states(
                1,
                "PS1 Status",
                "power supply",
                ("power supply", 0x61),
                &["presence detected", "input lost (AC or DC)"],
            ),
            reading(2, "Input Watts", ("current", "W"), ("power supply", 0x61), 80.0),
            reading(3, "Pwr Consumption", ("current", "W"), ("power supply", 0x61), 71.5),
            reading(4, "PS1 Voltage", ("voltage", "V"), ("power supply", 0x61), 229.004),
            reading(5, "PS2 Voltage", ("voltage", "V"), ("power supply", 0x62), 230.0),
            states(6, "PS2 Status", "power supply", ("power supply", 0x62), &["presence detected"]),
        ];
        let supplies = snapshot(&sensors).picture().supplies;
        let found = serde_json::to_value(&supplies).unwrap();
        assert_eq!(
            found[0],
            json!({
                "name": "PSU 1", "series": "Pwr Consumption", "state": "no-power",
                "words": "Presence detected, input lost (AC or DC)",
                "watts_in": 80.0, "watts_out": 71.5, "volts_in": 229.0
            })
        );
        assert_eq!(found[1]["name"], "PSU 2");
        assert_eq!(
            (&found[1]["series"], &found[1]["watts_out"], &found[1]["volts_in"]),
            (&Value::Null, &Value::Null, &json!(230.0))
        );
    }

    #[test]
    fn a_redundancy_sensor_is_told_by_its_states_and_the_worst_one_wins() {
        let found = |kind: &str, asserted: &[&str]| {
            let sensor = states(1, "Redundancy", kind, ("power supply", 1), asserted);
            snapshot(&[sensor]).picture().supplies_redundant
        };
        assert_eq!(found("power unit", &["fully redundant"]), Some("redundant"));
        assert_eq!(found("power supply", &["redundancy lost"]), Some("not-redundant"));
        assert_eq!(
            found("power unit", &["non-redundant, insufficient resources"]),
            Some("not-redundant")
        );
        assert_eq!(
            found("power unit", &["non-redundant, sufficient resources from redundant"]),
            Some("not-redundant")
        );
        assert_eq!(found("power unit", &["redundancy degraded"]), Some("degraded"));
        assert_eq!(
            found("power unit", &["redundancy degraded from non-redundant"]),
            Some("degraded")
        );
        assert_eq!(found("power unit", &["presence detected"]), None);
        assert_eq!(found("memory", &["fully redundant"]), None);
        let two = vec![
            states(1, "A", "power unit", ("power supply", 1), &["fully redundant"]),
            states(2, "B", "power unit", ("power supply", 2), &["redundancy degraded"]),
        ];
        assert_eq!(snapshot(&two).picture().supplies_redundant, Some("degraded"));
    }

    #[test]
    fn a_redundancy_sensor_is_no_supply_and_the_fans_have_their_own() {
        let sensors = vec![
            states(1, "PS Redundancy", "power supply", ("power supply", 9), &["fully redundant"]),
            states(2, "Fan Redundancy", "fan", ("fan or cooling device", 9), &["redundancy lost"]),
        ];
        let picture = snapshot(&sensors).picture();
        assert!(picture.supplies.is_empty());
        assert_eq!(picture.supplies_redundant, Some("redundant"));
        assert_eq!(picture.cooling.fans_redundant, Some("not-redundant"));
    }

    #[test]
    fn the_inlet_is_the_air_inlet_or_the_name_and_the_exhaust_is_by_name_the_first_of_each() {
        let temperature = |number, name: &str, entity, value| {
            reading(number, name, ("temperature", "°C"), (entity, 1), value)
        };
        let sensors = vec![
            temperature(1, "CPU1 Temp", "processor", 60.0),
            temperature(2, "Exhaust Temp", "air inlet", 38.0),
            temperature(3, "Ambient", "air inlet", 22.0),
            temperature(4, "Inlet Temp", "system board", 99.0),
            temperature(5, "Exhaust 2", "system board", 99.0),
        ];
        let cooling = snapshot(&sensors).picture().cooling;
        assert_eq!((cooling.inlet, cooling.exhaust), (Some(22.0), Some(38.0)));
        assert_eq!(cooling.inlet_sensor.as_deref(), Some("Ambient"));
        assert_eq!(cooling.exhaust_sensor.as_deref(), Some("Exhaust Temp"));
        let named = vec![temperature(1, "Front Inlet", "system board", 21.0)];
        assert_eq!(snapshot(&named).picture().cooling.inlet, Some(21.0));
        let none = vec![temperature(1, "CPU1 Temp", "processor", 60.0)];
        let cooling = snapshot(&none).picture().cooling;
        assert_eq!((cooling.inlet, cooling.exhaust, cooling.inlet_limit), (None, None, None));
        assert_eq!((cooling.inlet_sensor, cooling.exhaust_sensor), (None, None));
    }

    #[test]
    fn the_inlet_limit_is_the_alert_and_else_the_critical_one() {
        let mut inlet = reading(1, "Inlet Temp", ("temperature", "°C"), ("air inlet", 1), 23.0);
        inlet["thresholds"]["upper_critical"] = json!(47.0);
        assert_eq!(snapshot(&[inlet.clone()]).picture().cooling.inlet_limit, Some(47.0));
        inlet["thresholds"]["upper_non_critical"] = json!(42.0);
        assert_eq!(snapshot(&[inlet]).picture().cooling.inlet_limit, Some(42.0));
    }

    #[test]
    fn temperatures_are_degrees_celsius_whatever_the_sensor_counts_in() {
        let sensors = vec![
            reading(1, "Inlet Temp", ("temperature", "°F"), ("air inlet", 1), 73.4),
            reading(2, "Exhaust Temp", ("temperature", "K"), ("air inlet", 2), 311.15),
        ];
        let cooling = snapshot(&sensors).picture().cooling;
        assert_eq!((cooling.inlet, cooling.exhaust), (Some(23.0), Some(38.0)));
    }

    #[test]
    fn a_fan_has_its_speed_its_state_and_its_series_and_a_fan_that_reads_nothing_is_absent() {
        let mut slow = reading(2, "Fan 2", ("fan", "RPM"), ("fan or cooling device", 2), 900.0);
        slow["state"] = json!("lower non-critical");
        let mut stopped = reading(3, "Fan 3", ("fan", "RPM"), ("fan or cooling device", 3), 0.0);
        stopped["state"] = json!("lower critical");
        let mut gone = reading(4, "Fan 4", ("fan", "RPM"), ("fan or cooling device", 4), 0.0);
        gone["status"] = json!("unavailable");
        gone["value"] = Value::Null;
        gone["state"] = Value::Null;
        let mut far = reading(5, "Fan 5", ("fan", "RPM"), ("fan or cooling device", 5), 0.0);
        far["status"] = json!("not_reachable");
        let sensors = vec![
            reading(1, "Fan 1", ("fan", "RPM"), ("fan or cooling device", 1), 5520.0),
            slow,
            stopped,
            gone,
            far,
        ];
        let fans = serde_json::to_value(&snapshot(&sensors).picture().cooling.fans).unwrap();
        assert_eq!(
            fans[0],
            json!({"name": "Fan 1", "series": "Fan 1", "rpm": 5520.0, "state": "ok"})
        );
        let said: Vec<&str> =
            fans.as_array().unwrap().iter().map(|fan| fan["state"].as_str().unwrap()).collect();
        assert_eq!(said, ["ok", "warning", "critical", "absent", "unknown"]);
        assert_eq!(fans[3]["rpm"], Value::Null);
    }

    #[test]
    fn the_series_are_the_ones_the_snapshot_gives_beside_its_sensors() {
        let sensors = vec![
            reading(1, "Temp", ("temperature", "°C"), ("processor", 1), 50.0),
            reading(2, "Fan1", ("fan", "RPM"), ("fan or cooling device", 1), 5000.0),
            reading(3, "Volts", ("voltage", "V"), ("power supply", 1), 5.0),
        ];
        let given: Snapshot = serde_json::from_value(json!({
            "sensors": sensors,
            "series": ["Temp #1", "Fan1", null],
        }))
        .unwrap();
        let picture = given.picture();
        assert_eq!(picture.cooling.fans[0].series.as_deref(), Some("Fan1"));
        assert_eq!(given.series(), [Some("Temp #1".into()), Some("Fan1".into()), None]);
        // A snapshot whose series are not one for each sensor has none.
        let none: Snapshot = serde_json::from_value(json!({"sensors": sensors})).unwrap();
        assert_eq!(none.series(), [None, None, None]);
        let short: Snapshot =
            serde_json::from_value(json!({"sensors": sensors, "series": ["Temp"]})).unwrap();
        assert_eq!(short.series(), [None, None, None]);
    }

    #[test]
    fn the_power_is_the_bmcs_reading_else_a_machine_sensor_else_what_the_supplies_deliver() {
        let supplies = || {
            vec![
                states(1, "PS1", "power supply", ("power supply", 1), &["presence detected"]),
                reading(2, "Draw 1", ("current", "W"), ("power supply", 1), 100.25),
                states(3, "PS2", "power supply", ("power supply", 2), &["presence detected"]),
                reading(4, "Draw 2", ("current", "W"), ("power supply", 2), 50.0),
            ]
        };
        let sum = snapshot(&supplies()).picture().power.unwrap();
        assert_eq!((sum.watts, sum.from), (150.25, "sensor"));
        let mut with_system = supplies();
        with_system.push(reading(5, "System Level", ("current", "W"), ("system board", 1), 160.0));
        assert_eq!(snapshot(&with_system).picture().power.unwrap().watts, 160.0);
        let dcmi: Snapshot = serde_json::from_value(json!({
            "power": {"watts": 312}, "power_cap": {"watts": 450, "active": true}
        }))
        .unwrap();
        let power = serde_json::to_value(dcmi.picture().power.unwrap()).unwrap();
        assert_eq!(
            power,
            json!({"watts": 312.0, "from": "dcmi", "cap": {"watts": 450.0, "active": true}})
        );
        assert!(snapshot(&[]).picture().power.is_none());
        let uncapped = serde_json::to_value(sum.cap).unwrap();
        assert_eq!(uncapped, json!({"watts": null, "active": false}));
    }

    #[test]
    fn the_voltages_are_the_volt_sensors_that_read_something() {
        let mut high = reading(2, "5V", ("voltage", "V"), ("system board", 1), 5.6);
        high["state"] = json!("upper critical");
        let mut none = reading(3, "Gone", ("voltage", "V"), ("system board", 1), 0.0);
        none["value"] = Value::Null;
        let sensors =
            vec![reading(1, "3.3V", ("voltage", "V"), ("system board", 1), 3.3099), high, none];
        let found = serde_json::to_value(snapshot(&sensors).picture().voltages).unwrap();
        assert_eq!(
            found,
            json!([{"name": "3.3V", "volts": 3.31, "state": "ok"}, {"name": "5V", "volts": 5.6, "state": "critical"}])
        );
    }

    #[test]
    fn a_snapshot_with_less_in_it_leaves_those_parts_out() {
        let bare: Snapshot = serde_json::from_str(r#"{"time": "2026-11-30T14:05:00Z"}"#).unwrap();
        let bmc = serde_json::to_value(bare.bmc()).unwrap();
        assert_eq!(bmc["read"], "2026-11-30T14:05:00Z");
        assert_eq!(bmc["maker"], Value::Null);
        let picture = bare.picture();
        assert!(
            picture.supplies.is_empty() && picture.voltages.is_empty() && picture.events.is_empty()
        );
        assert!(picture.log.is_none() && picture.power.is_none());
        assert_eq!(bare.identify(), None);
        // A member this reader does not know is ignored.
        let more: Snapshot = serde_json::from_str(r#"{"future": [1], "sensors": []}"#).unwrap();
        assert!(more.picture().supplies.is_empty());
    }

    #[test]
    fn the_log_says_how_full_it_is_without_its_free_bytes() {
        let seen: Snapshot = serde_json::from_value(json!({
            "log": {"entries": 348, "free_bytes": 10704, "capacity": 1024, "overflow": true}
        }))
        .unwrap();
        let log = seen.picture().log.unwrap();
        assert_eq!(
            serde_json::to_value(&log).unwrap(),
            json!({"entries": 348, "capacity": 1024, "overflow": true})
        );
        assert_eq!(log.text(), "348 of 1024 entries; it is full and has stopped recording");
    }

    #[test]
    fn the_newest_events_are_lines_that_say_when_what_and_how_bad() {
        let events = vec![
            json!({"time": "2026-11-29T22:47:00Z", "sensor": "PS2 Status", "event": "input lost", "severity": "critical"}),
            json!({"time": null, "since_start": 90, "sensor": null, "sensor_type": "memory", "event": "correctable ECC", "severity": null}),
            json!({"event": "log cleared"}),
        ];
        assert_eq!(
            event_lines(&events, 5),
            [
                "2026-11-29T22:47:00Z  PS2 Status: input lost (critical)",
                "start +90 s  memory: correctable ECC",
                "no time  log cleared"
            ]
        );
        assert_eq!(event_lines(&events, 1), ["no time  log cleared"]);
        assert!(event_lines(&[], 3).is_empty());
    }
}
