// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An event of the BMC's log in a plain sentence, for the events a person
//! has to act on or should know of: a supply, a fan or a drive that failed,
//! redundancy lost, a reading past its limit, memory and processor errors,
//! the chassis opened, the watchdog, the log itself. [`events`]'s words are
//! the specification's ("upper critical going high, asserted") and stay
//! beside the sentence; an event this module has no sentence for has none,
//! and is shown in those words.
//!
//! The sentence names the part by its sensor's name, as the BMC's sensor
//! repository gives it (`PS2 Status`, `Drive 4`, `Fan1A`), since only the
//! maker knows which part a sensor watches; a sentence that needs a name
//! has none without one.
//!
//! [`events`]: super::events

/// Sensor types (IPMI 2.0 table 42-3).
const TEMPERATURE: u8 = 0x01;
const VOLTAGE: u8 = 0x02;
const CURRENT: u8 = 0x03;
const FAN: u8 = 0x04;
const PHYSICAL_SECURITY: u8 = 0x05;
const PROCESSOR: u8 = 0x07;
const POWER_SUPPLY: u8 = 0x08;
const POWER_UNIT: u8 = 0x09;
const MEMORY: u8 = 0x0C;
const DRIVE_SLOT: u8 = 0x0D;
const EVENT_LOGGING: u8 = 0x10;
const CRITICAL_INTERRUPT: u8 = 0x13;
const WATCHDOG_2: u8 = 0x23;

/// Event/reading types (table 42-1).
const THRESHOLD: u8 = 0x01;
const REDUNDANCY: u8 = 0x0B;
const SENSOR_SPECIFIC: u8 = 0x6F;

/// The sentence for an event: `sensor_type` and `event_type` as the record
/// has them, whether it was asserted, event data 1 (whose low nibble is
/// the offset), and the sensor's name when the repository has it. None
/// for an event with no sentence of its own.
pub(super) fn said(
    sensor_type: u8,
    event_type: u8,
    asserted: bool,
    data1: u8,
    sensor: Option<&str>,
) -> Option<String> {
    let offset = data1 & 0x0F;
    let name = sensor.map(str::trim).filter(|name| !name.is_empty());
    match event_type {
        THRESHOLD => threshold(sensor_type, offset, asserted, name?),
        REDUNDANCY => redundancy(sensor_type, offset, asserted, name),
        SENSOR_SPECIFIC => specific(sensor_type, offset, asserted, name),
        _ => None,
    }
}

/// What a reading is, as a sentence says it: "PSU1 Temp is above ...".
/// None for a sensor type whose limits mean nothing to a person in words.
fn reading_noun(sensor_type: u8) -> Option<&'static str> {
    match sensor_type {
        TEMPERATURE => Some("temperature"),
        VOLTAGE => Some("voltage"),
        CURRENT => Some("current"),
        FAN => Some("speed"),
        _ => None,
    }
}

/// A threshold event (table 42-2, offsets 0 to 11): the reading passed
/// one of its limits, going the way that matters (low for a lower limit,
/// high for an upper). The other way, the reading coming back past a
/// limit it had not crossed, has no sentence.
fn threshold(sensor_type: u8, offset: u8, asserted: bool, name: &str) -> Option<String> {
    const WARNING: &str = "its warning limit";
    const CRITICAL: &str = "its critical limit";
    const DAMAGE: &str = "the limit past which the hardware may be damaged";
    let noun = reading_noun(sensor_type)?;
    let (side, limit) = match offset {
        0 => ("below", WARNING),
        2 => ("below", CRITICAL),
        4 => ("below", DAMAGE),
        7 => ("above", WARNING),
        9 => ("above", CRITICAL),
        11 => ("above", DAMAGE),
        _ => return None,
    };
    Some(if asserted {
        format!("The {noun} of {name} is {side} {limit}.")
    } else {
        format!("The {noun} of {name} is no longer {side} {limit}.")
    })
}

/// What a redundancy sensor keeps redundant, as a sentence names it.
fn redundant_parts(sensor_type: u8) -> Option<&'static str> {
    match sensor_type {
        POWER_SUPPLY | POWER_UNIT => Some("power supplies"),
        FAN => Some("fans"),
        _ => None,
    }
}

/// A redundancy event (table 42-2, type 0x0B). Of the eight states, the
/// three a person acts on: redundant again, redundancy lost, and the
/// parts left with too little to carry the machine.
fn redundancy(sensor_type: u8, offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    let parts = match (redundant_parts(sensor_type), name) {
        (Some(parts), _) => format!("The {parts}"),
        (None, Some(name)) => format!("The parts {name} watches"),
        (None, None) => return None,
    };
    let sentence = match (offset, asserted) {
        (0, true) => format!("{parts} are redundant again."),
        (1, true) => format!("{parts} are no longer redundant."),
        (2 | 6 | 7, true) => format!("{parts} have less redundancy than they should."),
        (5, true) => format!("{parts} can no longer carry the machine."),
        _ => return None,
    };
    Some(sentence)
}

/// A sensor-specific event (table 42-3).
fn specific(sensor_type: u8, offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    match sensor_type {
        POWER_SUPPLY => power_supply(offset, asserted, name),
        PROCESSOR => processor(offset, asserted, name),
        MEMORY => memory(offset, asserted, name),
        DRIVE_SLOT => drive(offset, asserted, name),
        PHYSICAL_SECURITY => (asserted && offset == 0).then(|| "The chassis was opened.".into()),
        POWER_UNIT => power_unit(offset, asserted),
        EVENT_LOGGING => event_log(offset, asserted),
        CRITICAL_INTERRUPT => interrupt(offset, asserted, name),
        WATCHDOG_2 => watchdog(offset, asserted),
        _ => None,
    }
}

/// `name`, or the words that start a sentence about a part of its kind
/// with no name: "A power supply".
fn part(name: Option<&str>, kind: &str) -> String {
    match name {
        Some(name) => name.to_string(),
        None if kind.starts_with(['a', 'e', 'i', 'o', 'u']) => format!("An {kind}"),
        None => format!("A {kind}"),
    }
}

fn power_supply(offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    let supply = part(name, "power supply");
    let sentence = match (offset, asserted) {
        (0, false) => format!("{supply} was removed."),
        (1, true) => format!("{supply} failed."),
        (1, false) => format!("{supply} works again."),
        (2, true) => format!("{supply} says it is about to fail."),
        (3, true) => format!("{supply} lost its input power."),
        (3 | 4, false) => format!("{supply} has its input power again."),
        (4, true) => format!("{supply} lost its input power, or the input is out of range."),
        (5, true) => format!("The input power of {supply} is out of range."),
        (6, true) => format!("{supply} does not match the others, or is not set up right."),
        _ => return None,
    };
    Some(sentence)
}

fn processor(offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    if !asserted {
        return None;
    }
    let processor = part(name, "processor");
    let sentence = match offset {
        0 => format!("{processor} had an internal error."),
        1 => format!("{processor} overheated, and the machine stopped to protect it."),
        2..=4 => format!("{processor} failed its self-test at start."),
        6 | 11 => format!("{processor} had an error that could not be corrected."),
        10 => format!("{processor} slowed down to keep cool."),
        12 => format!("{processor} corrected an error."),
        _ => return None,
    };
    Some(sentence)
}

fn memory(offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    if !asserted {
        return None;
    }
    let module = part(name, "memory module");
    let sentence = match offset {
        0 => format!("{module} had a memory error that was corrected."),
        1 => format!("{module} had a memory error that could not be corrected."),
        2 => format!("{module} had a parity error."),
        4 => format!("{module} was turned off."),
        5 => format!(
            "{module} had so many corrected memory errors that the BMC stopped logging them."
        ),
        7 => format!("{module} is not set up right, or is in the wrong slot."),
        10 => format!("{module} is too hot."),
        _ => return None,
    };
    Some(sentence)
}

/// A drive slot's event. The slot is the part the sensor watches, so a
/// sentence speaks of the drive in it: "The drive in Drive 4 failed", or
/// "A drive failed" with no name.
fn drive(offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    let (the, a, slot) = match name {
        Some(name) => ("The drive", "the drive", format!(" in {name}")),
        None => ("A drive", "a drive", String::new()),
    };
    let sentence = match (offset, asserted) {
        (0, true) => format!("A drive was put in {}.", name.unwrap_or("a slot")),
        (0, false) => format!("{the}{slot} was taken out."),
        (1, true) => format!("{the}{slot} failed."),
        (1, false) => format!("{the}{slot} no longer reports a fault."),
        (2, true) => format!("{the}{slot} says it is about to fail."),
        (5, true) => format!("{the}{slot} is in an array that has lost its redundancy."),
        (6, true) => format!("{the}{slot} is in an array that failed."),
        (7, true) => format!("The array of {a}{slot} is being rebuilt."),
        (8, true) => format!("The rebuild of {a}{slot} stopped before it ended."),
        _ => return None,
    };
    Some(sentence)
}

fn power_unit(offset: u8, asserted: bool) -> Option<String> {
    if !asserted {
        return None;
    }
    let sentence = match offset {
        4 => "The machine lost its power.",
        5 => "The power button or the BMC could not turn the machine off or on.",
        6 => "A power unit failed.",
        7 => "A power unit says it is about to fail.",
        _ => return None,
    };
    Some(sentence.into())
}

fn event_log(offset: u8, asserted: bool) -> Option<String> {
    if !asserted {
        return None;
    }
    let sentence = match offset {
        2 => "The BMC's event log was cleared.",
        4 => "The BMC's event log is full, and new events are not kept.",
        5 => "The BMC's event log is almost full.",
        _ => return None,
    };
    Some(sentence.into())
}

fn interrupt(offset: u8, asserted: bool, name: Option<&str>) -> Option<String> {
    if !asserted {
        return None;
    }
    let at = name.map_or(String::new(), |name| format!(" ({name})"));
    let sentence = match offset {
        4 => format!("A PCI device reported a parity error{at}."),
        5 => format!("A PCI device reported a system error{at}."),
        7 => format!("A bus error was corrected{at}."),
        8 | 10 => format!("A bus error could not be corrected{at}."),
        9 => format!("The machine stopped on a fatal error{at}."),
        _ => return None,
    };
    Some(sentence)
}

fn watchdog(offset: u8, asserted: bool) -> Option<String> {
    if !asserted {
        return None;
    }
    let sentence = match offset {
        0 => "The watchdog ran out of time, and did nothing.",
        1 => "The watchdog restarted the machine, which had stopped answering it.",
        2 => "The watchdog turned the machine off, which had stopped answering it.",
        3 => "The watchdog turned the machine off and on, which had stopped answering it.",
        _ => return None,
    };
    Some(sentence.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: bool = true;
    const OFF: bool = false;

    fn sentence(sensor_type: u8, event_type: u8, asserted: bool, data1: u8, name: &str) -> String {
        said(sensor_type, event_type, asserted, data1, Some(name)).unwrap()
    }

    #[test]
    fn a_supply_a_drive_and_redundancy_say_what_happened_to_the_part() {
        assert_eq!(
            sentence(0x08, 0x6F, ON, 0x03, "PS2 Status"),
            "PS2 Status lost its input power."
        );
        assert_eq!(sentence(0x08, 0x6F, ON, 0x01, "PS1 Status"), "PS1 Status failed.");
        assert_eq!(sentence(0x08, 0x6F, OFF, 0x01, "PS1 Status"), "PS1 Status works again.");
        assert_eq!(sentence(0x0D, 0x6F, ON, 0x01, "Drive 4"), "The drive in Drive 4 failed.");
        assert_eq!(
            sentence(0x08, 0x0B, ON, 0x01, "PS Redundancy"),
            "The power supplies are no longer redundant."
        );
        assert_eq!(
            sentence(0x04, 0x0B, ON, 0x00, "Fan Redundancy"),
            "The fans are redundant again."
        );
        assert_eq!(
            sentence(0x0C, 0x6F, ON, 0x05, "DIMM A1"),
            "DIMM A1 had so many corrected memory errors that the BMC stopped logging them."
        );
    }

    #[test]
    fn a_reading_past_its_limit_says_which_limit_and_the_way_back() {
        assert_eq!(
            sentence(0x01, 0x01, ON, 0x09, "Inlet Temp"),
            "The temperature of Inlet Temp is above its critical limit."
        );
        assert_eq!(
            sentence(0x01, 0x01, OFF, 0x07, "Inlet Temp"),
            "The temperature of Inlet Temp is no longer above its warning limit."
        );
        assert_eq!(
            sentence(0x04, 0x01, ON, 0x02, "Fan1A"),
            "The speed of Fan1A is below its critical limit."
        );
        assert_eq!(
            sentence(0x02, 0x01, ON, 0x0B, "PS1 Voltage 1"),
            "The voltage of PS1 Voltage 1 is above the limit past which the hardware may be \
             damaged."
        );
        // Event data 1's high bits say what data 2 and 3 hold; the offset
        // is the low nibble.
        assert_eq!(
            said(0x01, 0x01, ON, 0x59, Some("Inlet Temp")),
            said(0x01, 0x01, ON, 0x09, Some("Inlet Temp"))
        );
        // The way that does not matter, a sensor with no name, and a kind
        // of reading with no words have none.
        assert_eq!(said(0x01, 0x01, ON, 0x01, Some("Inlet Temp")), None);
        assert_eq!(said(0x01, 0x01, ON, 0x09, None), None);
        assert_eq!(said(0x01, 0x01, ON, 0x09, Some("  ")), None);
        assert_eq!(said(0x0B, 0x01, ON, 0x09, Some("Other Units")), None);
    }

    #[test]
    fn a_part_with_no_name_is_said_by_its_kind() {
        assert_eq!(said(0x08, 0x6F, ON, 0x01, None).unwrap(), "A power supply failed.");
        assert_eq!(said(0x07, 0x6F, ON, 0x00, None).unwrap(), "A processor had an internal error.");
        assert_eq!(said(0x0D, 0x6F, ON, 0x01, None).unwrap(), "A drive failed.");
        assert_eq!(
            said(0x0D, 0x6F, ON, 0x07, None).unwrap(),
            "The array of a drive is being rebuilt."
        );
        assert_eq!(said(0x0D, 0x6F, ON, 0x00, None).unwrap(), "A drive was put in a slot.");
        assert_eq!(
            said(0x0C, 0x6F, ON, 0x01, None).unwrap(),
            "A memory module had a memory error that could not be corrected."
        );
        assert_eq!(said(0x0B, 0x0B, ON, 0x01, None), None);
        assert_eq!(
            said(0x0B, 0x0B, ON, 0x01, Some("Redundancy 3")).unwrap(),
            "The parts Redundancy 3 watches are no longer redundant."
        );
    }

    #[test]
    fn the_machine_s_own_events_need_no_name() {
        assert_eq!(said(0x05, 0x6F, ON, 0x00, None).unwrap(), "The chassis was opened.");
        assert_eq!(said(0x10, 0x6F, ON, 0x02, None).unwrap(), "The BMC's event log was cleared.");
        assert_eq!(said(0x09, 0x6F, ON, 0x04, None).unwrap(), "The machine lost its power.");
        assert_eq!(
            said(0x23, 0x6F, ON, 0xC1, Some("OS Watchdog")).unwrap(),
            "The watchdog restarted the machine, which had stopped answering it."
        );
        assert_eq!(
            said(0x13, 0x6F, ON, 0x05, Some("PCIE Fatal Err")).unwrap(),
            "A PCI device reported a system error (PCIE Fatal Err)."
        );
    }

    #[test]
    fn an_event_with_no_sentence_has_none() {
        // A deasserted state that says nothing new, a reserved offset, an
        // OEM sensor type and an OEM event type.
        assert_eq!(said(0x07, 0x6F, OFF, 0x00, Some("CPU1 Status")), None);
        assert_eq!(said(0x0C, 0x6F, ON, 0x0F, Some("DIMM A1")), None);
        assert_eq!(said(0xC1, 0x6F, ON, 0x01, Some("OEM")), None);
        assert_eq!(said(0x08, 0x70, ON, 0x01, Some("PS1 Status")), None);
        assert_eq!(said(0x04, 0x6F, ON, 0x01, Some("Fan1A")), None);
    }

    #[test]
    fn every_sentence_is_one_sentence_that_starts_with_a_capital() {
        for sensor_type in 0..=0x2C {
            for event_type in [THRESHOLD, REDUNDANCY, SENSOR_SPECIFIC] {
                for offset in 0..16 {
                    for asserted in [ON, OFF] {
                        for name in [None, Some("Part 1")] {
                            let Some(text) = said(sensor_type, event_type, asserted, offset, name)
                            else {
                                continue;
                            };
                            let at = (sensor_type, event_type, offset, asserted, name);
                            assert!(
                                text.starts_with(|c: char| c.is_ascii_uppercase()),
                                "{at:?}: {text}"
                            );
                            assert!(
                                text.ends_with('.') && text.matches(". ").count() == 0,
                                "{at:?}: {text}"
                            );
                            assert!(text.len() <= 100, "{at:?}: {text}");
                        }
                    }
                }
            }
        }
    }
}
