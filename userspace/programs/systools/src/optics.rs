// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an SFP+ or QSFP module says of itself and measures: SFF-8472 for
//! SFP and SFP+ (with SFF-8079's first 256 bytes), SFF-8636 for QSFP.
//!
//! The bytes are those of a card's `module` file in `/kernel/class/net`
//! (ADR 0678). network(8)'s `optics` shows what [`parse`] makes of them,
//! and metricsd(8) keeps their history. A module is hardware anyone plugs
//! in, so any byte may hold anything: nothing here panics, and a part
//! whose checksum is wrong is left out.

use serde::Serialize;

/// The bytes of a module's first memory, and of both as the kernel gives
/// them.
const FIRST: usize = 256;
const BOTH: usize = 384;

/// The identifiers of SFF-8024: soldered and pluggable SFPs, then QSFP,
/// QSFP+ and QSFP28.
const SFP: [u8; 2] = [0x02, 0x03];
const QSFP: [u8; 3] = [0x0c, 0x0d, 0x11];

/// What no light reads as, in dBm, in place of minus infinity.
pub(crate) const DARK: f64 = -40.0;

/// A module.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// Whether light carries its link.
    pub is_optical: bool,
    /// What it is, with the wavelength and the reach: `10GBASE-SR, 850
    /// nm, 300 m`.
    pub what: String,
    /// Who made it.
    pub maker: String,
    /// Its maker's part number.
    pub part: String,
    /// Its serial number.
    pub serial: String,
    /// Its part's revision.
    pub revision: String,
    /// The day it was made, `YYYY-MM-DD`.
    pub made: Option<String>,
    /// Its temperature, in degrees Celsius.
    pub temperature: Option<Reading>,
    /// Its supply, in volts.
    pub voltage: Option<Reading>,
    /// What each lane measures, none when it measures nothing.
    pub lanes: Vec<Lane>,
}

/// A lane: one of an SFP's, four of a QSFP's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Lane {
    /// The light sent, in dBm.
    pub transmit: Reading,
    /// The light received, in dBm.
    pub receive: Reading,
    /// The laser's bias current, in mA.
    pub bias: Reading,
}

/// A measurement, with what the module's maker says it should be.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Reading {
    /// As it is.
    pub now: f64,
    /// The bounds of a warning and of an alarm.
    pub limits: Option<Limits>,
}

/// The bounds of a measurement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Limits {
    /// Below this something is wrong.
    pub low_alarm: f64,
    /// Below this something is going wrong.
    pub low_warning: f64,
    /// Above this something is going wrong.
    pub high_warning: f64,
    /// Above this something is wrong.
    pub high_alarm: f64,
}

/// Reads the 256 or 384 bytes of a `module` file: None when it is empty or
/// holds no module's memory.
pub fn parse(bytes: &[u8]) -> Option<Module> {
    let first: &[u8; FIRST] = bytes.first_chunk()?;
    let more: Option<&[u8; BOTH - FIRST]> = bytes[FIRST..].first_chunk();
    if SFP.contains(&first[0]) {
        Some(sfp(first, more))
    } else if QSFP.contains(&first[0]) {
        Some(qsfp(first, more))
    } else {
        None
    }
}

/// Whether the checksum after `covered`, the low byte of their sum, is
/// `stored`.
fn sums(covered: &[u8], stored: u8) -> bool {
    covered.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte)) == stored
}

/// A module with nothing known of it.
fn nothing() -> Module {
    Module {
        is_optical: false,
        what: String::new(),
        maker: String::new(),
        part: String::new(),
        serial: String::new(),
        revision: String::new(),
        made: None,
        temperature: None,
        voltage: None,
        lanes: Vec::new(),
    }
}

/// An SFP or SFP+ module, from SFF-8472's first memory and, if it measures
/// itself, the first half of its second.
fn sfp(about: &[u8; FIRST], measured: Option<&[u8; BOTH - FIRST]>) -> Module {
    let mut module = nothing();
    let described = sums(&about[..63], about[63]);
    if described {
        (module.what, module.is_optical) = sfp_kind(about);
        module.maker = ascii(&about[20..36]);
        module.part = ascii(&about[40..56]);
        module.revision = ascii(&about[56..60]);
    }
    // The second checksum covers the serial number, the date and whether it
    // measures anything.
    if sums(&about[64..95], about[95]) {
        module.serial = ascii(&about[68..84]);
        module.made = date(&about[84..90]);
        let kind = about[92];
        let measures = kind & 0x40 != 0;
        if let Some(measured) = measured
            && measures
        {
            sfp_measures(&mut module, measured, kind & 0x10 != 0);
        }
    }
    // Only an optical module has light to read, or says so when nothing
    // else does.
    if !described {
        module.is_optical = !module.lanes.is_empty();
    }
    module
}

/// The constants that turn a module's own units into SFF-8472's, when it
/// is calibrated from outside (table 9-6).
struct Calibration {
    /// The receive power's polynomial, the fourth power first.
    receive: [f64; 5],
    /// Slope and offset of the bias, the light sent, the temperature and
    /// the voltage.
    bias: (f64, f64),
    transmit: (f64, f64),
    temperature: (f64, f64),
    voltage: (f64, f64),
}

impl Calibration {
    /// The constants at 56 to 91 of the second memory: None if one of the
    /// polynomial's is no number.
    fn read(measured: &[u8]) -> Option<Calibration> {
        let mut receive = [0.0; 5];
        for (at, constant) in receive.iter_mut().enumerate() {
            let at = 56 + at * 4;
            let bytes = [measured[at], measured[at + 1], measured[at + 2], measured[at + 3]];
            *constant = f64::from(f32::from_be_bytes(bytes));
        }
        if !receive.iter().all(|constant| constant.is_finite()) {
            return None;
        }
        // An unsigned slope in 256ths and a signed offset.
        let line = |at| {
            let slope = f64::from(word(measured, at)) / 256.0;
            (slope, f64::from(word(measured, at + 2).cast_signed()))
        };
        Some(Calibration {
            receive,
            bias: line(76),
            transmit: line(80),
            temperature: line(84),
            voltage: line(88),
        })
    }
}

/// What each of SFF-8472's five measurements is: where its limits and its
/// value are in the second memory, and its place among them.
#[derive(Clone, Copy)]
enum Quantity {
    Temperature,
    Voltage,
    Bias,
    Transmit,
    Receive,
}

/// Adds what an SFP module measures. With `outside` the module's numbers
/// are its converter's, to be calibrated with the constants it gives.
fn sfp_measures(module: &mut Module, measured: &[u8], outside: bool) {
    let checked = sums(&measured[..95], measured[95]);
    let calibration = if outside {
        // Its numbers say nothing without the constants.
        match Calibration::read(measured).filter(|_| checked) {
            Some(calibration) => Some(calibration),
            None => return,
        }
    } else {
        None
    };
    let reading = |quantity: Quantity| {
        let index = quantity as usize;
        let value = |raw: u16| {
            let raw = match &calibration {
                Some(constants) => calibrated(constants, quantity, raw),
                None => raw,
            };
            unit_of(quantity, raw)
        };
        // High alarm, low alarm, high warning, low warning.
        let limit = |which: usize| word(measured, index * 8 + which * 2);
        let stated = checked && (0..4).any(|which| limit(which) != 0);
        Reading {
            now: value(word(measured, 96 + index * 2)),
            limits: stated.then(|| Limits {
                high_alarm: value(limit(0)),
                low_alarm: value(limit(1)),
                high_warning: value(limit(2)),
                low_warning: value(limit(3)),
            }),
        }
    };
    module.temperature = Some(reading(Quantity::Temperature));
    module.voltage = Some(reading(Quantity::Voltage));
    module.lanes = vec![Lane {
        transmit: reading(Quantity::Transmit),
        receive: reading(Quantity::Receive),
        bias: reading(Quantity::Bias),
    }];
}

/// `raw`, a converter's number, in SFF-8472's units, held within what a
/// word can say.
fn calibrated(constants: &Calibration, quantity: Quantity, raw: u16) -> u16 {
    let signed = matches!(quantity, Quantity::Temperature);
    let read = if signed { f64::from(raw.cast_signed()) } else { f64::from(raw) };
    let line = |(slope, offset): (f64, f64)| slope * read + offset;
    let value = match quantity {
        Quantity::Temperature => line(constants.temperature),
        Quantity::Voltage => line(constants.voltage),
        Quantity::Bias => line(constants.bias),
        Quantity::Transmit => line(constants.transmit),
        Quantity::Receive => constants.receive.iter().fold(0.0, |sum, &next| sum * read + next),
    };
    if signed {
        (value.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16).cast_unsigned()
    } else {
        value.round().clamp(0.0, f64::from(u16::MAX)) as u16
    }
}

/// A word in SFF-8472's and SFF-8636's units as degrees, volts, mA or dBm.
fn unit_of(quantity: Quantity, raw: u16) -> f64 {
    let value = f64::from(raw);
    match quantity {
        Quantity::Temperature => rounded(f64::from(raw.cast_signed()) / 256.0, 100.0),
        // Steps of 100 µV.
        Quantity::Voltage => rounded(value / 10_000.0, 1000.0),
        // Steps of 2 µA.
        Quantity::Bias => rounded(value / 500.0, 1000.0),
        // Steps of 0.1 µW.
        Quantity::Transmit | Quantity::Receive => {
            if raw == 0 {
                DARK
            } else {
                rounded(10.0 * (value / 10_000.0).log10(), 100.0)
            }
        }
    }
}

/// `value` to the nearest `1 / steps`.
fn rounded(value: f64, steps: f64) -> f64 {
    (value * steps).round() / steps
}

/// The big-endian word at `at`.
fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// What an SFP module is, and whether it is optical, from SFF-8472's
/// compliance codes (and SFF-8024's extended ones at byte 36).
fn sfp_kind(about: &[u8; FIRST]) -> (String, bool) {
    let extended = about[36];
    let metres = u32::from(about[18]);
    if about[8] & 0x0c != 0 || matches!(extended, 0x0b..=0x0d) {
        let optical = matches!(extended, 0x01 | 0x18);
        let cable = if optical {
            "Active optical cable"
        } else if about[8] & 0x08 != 0 {
            "Active direct attach cable"
        } else {
            "Direct attach copper"
        };
        return (with_reach(cable.to_string(), metres), optical);
    }
    if matches!(extended, 0x16 | 0x1c) {
        return ("10GBASE-T".to_string(), false);
    }
    if about[6] & 0x08 != 0 {
        return ("1000BASE-T".to_string(), false);
    }
    let name = match extended {
        0x02 => "25GBASE-SR",
        0x03 => "25GBASE-LR",
        0x04 => "25GBASE-ER",
        _ if about[3] & 0x10 != 0 => "10GBASE-SR",
        _ if about[3] & 0x20 != 0 => "10GBASE-LR",
        _ if about[3] & 0x40 != 0 => "10GBASE-LRM",
        _ if about[3] & 0x80 != 0 => "10GBASE-ER",
        _ if about[6] & 0x01 != 0 => "1000BASE-SX",
        _ if about[6] & 0x02 != 0 => "1000BASE-LX",
        _ if about[6] & 0x40 != 0 => "1000BASE-BX10",
        _ => "",
    };
    let wavelength = u32::from(word(about, 60));
    // Single mode in km, or else in hundreds of meters; multimode in tens,
    // by the fiber: OM3, OM4, OM2, OM1.
    let single = match (u32::from(about[14]), u32::from(about[15])) {
        (0, hundreds) => hundreds * 100,
        (kilometres, _) => kilometres * 1000,
    };
    let multi = [19, 18, 16, 17].iter().map(|&at| u32::from(about[at]) * 10);
    let reach = if single != 0 { single } else { multi.clone().find(|&m| m != 0).unwrap_or(0) };
    optical(name, "SFP module", wavelength, reach)
}

/// A module that is no cable and not twisted pair: `name`, or what its
/// wavelength says it is at least.
fn optical(name: &str, other: &str, wavelength: u32, reach: u32) -> (String, bool) {
    let lit = wavelength != 0;
    let name = match name {
        "" if lit => "Optical",
        "" => other,
        name => name,
    };
    let is_optical = lit || name != other;
    let mut what = name.to_string();
    if lit {
        what = format!("{what}, {wavelength} nm");
    }
    (with_reach(what, reach), is_optical)
}

/// `what` with the reach of `metres`, if the module says one.
fn with_reach(what: String, metres: u32) -> String {
    match metres {
        0 => what,
        1000.. if metres.is_multiple_of(1000) => format!("{what}, {} km", metres / 1000),
        _ => format!("{what}, {metres} m"),
    }
}

/// A QSFP module, from SFF-8636's lower memory and page 0, and page 3 with
/// the limits if it has it.
fn qsfp(memory: &[u8; FIRST], limits: Option<&[u8; BOTH - FIRST]>) -> Module {
    let mut module = nothing();
    // What kind of transmitter it has: the copper ones are 0xa and up.
    let copper = memory[147] >> 4 >= 0xa;
    let described = sums(&memory[128..191], memory[191]);
    if described {
        (module.what, module.is_optical) = qsfp_kind(memory, copper);
        module.maker = ascii(&memory[148..164]);
        module.part = ascii(&memory[168..184]);
        module.revision = ascii(&memory[184..186]);
    }
    if sums(&memory[192..223], memory[223]) {
        module.serial = ascii(&memory[196..212]);
        module.made = date(&memory[212..218]);
    }
    // Page 3's thresholds are high alarm, low alarm, high warning and low
    // warning, from the address given.
    let reading = |quantity: Quantity, now: usize, at: usize| {
        let limit = |which: usize| limits.map_or(0, |page| word(page, at - 128 + which * 2));
        let stated = (0..4).any(|which| limit(which) != 0);
        Reading {
            now: unit_of(quantity, word(memory, now)),
            limits: stated.then(|| Limits {
                high_alarm: unit_of(quantity, limit(0)),
                low_alarm: unit_of(quantity, limit(1)),
                high_warning: unit_of(quantity, limit(2)),
                low_warning: unit_of(quantity, limit(3)),
            }),
        }
    };
    // A module that measures nothing leaves its readings at 0.
    let powered = word(memory, 26) != 0;
    if powered {
        module.temperature = Some(reading(Quantity::Temperature, 22, 128));
        module.voltage = Some(reading(Quantity::Voltage, 26, 144));
    }
    if powered && !copper {
        module.lanes = (0..4)
            .map(|lane| Lane {
                transmit: reading(Quantity::Transmit, 50 + lane * 2, 192),
                receive: reading(Quantity::Receive, 34 + lane * 2, 176),
                bias: reading(Quantity::Bias, 42 + lane * 2, 184),
            })
            .collect();
    }
    if !described {
        module.is_optical = !module.lanes.is_empty();
    }
    module
}

/// What a QSFP module is, and whether it is optical, from SFF-8636's
/// compliance codes.
fn qsfp_kind(memory: &[u8; FIRST], copper: bool) -> (String, bool) {
    let codes = memory[131];
    // The extended code says something only when this bit does.
    let extended = if codes & 0x80 != 0 { memory[192] } else { 0 };
    let length = u32::from(memory[146]);
    if copper {
        let cable = if memory[147] >> 4 >= 0xc {
            "Active direct attach cable"
        } else {
            "Direct attach copper"
        };
        return (with_reach(cable.to_string(), length), false);
    }
    if codes & 0x01 != 0 || matches!(extended, 0x01 | 0x18) {
        return (with_reach("Active optical cable".to_string(), length), true);
    }
    let name = match extended {
        0x02 => "100GBASE-SR4",
        0x03 => "100GBASE-LR4",
        0x04 => "100GBASE-ER4",
        0x06 => "100G CWDM4",
        0x07 => "100G PSM4",
        0x10 => "40GBASE-ER4",
        0x11 => "4x10GBASE-SR",
        _ if codes & 0x02 != 0 => "40GBASE-LR4",
        _ if codes & 0x04 != 0 => "40GBASE-SR4",
        _ => "",
    };
    // In twentieths of a nanometer.
    let wavelength = u32::from(word(memory, 186)) / 20;
    // Single mode in km; OM3 and OM4 in 2 m, OM2 and OM1 in meters.
    let reach = [(142, 1000), (143, 2), (146, 2), (144, 1), (145, 1)]
        .iter()
        .map(|&(at, step)| u32::from(memory[at]) * step)
        .find(|&metres| metres != 0)
        .unwrap_or(0);
    optical(name, "QSFP module", wavelength, reach)
}

/// A field of text, which the standards pad with spaces; what is not
/// printable ASCII is a `?`.
fn ascii(bytes: &[u8]) -> String {
    let text: String = bytes
        .iter()
        .map(|&byte| if byte == b' ' || byte.is_ascii_graphic() { char::from(byte) } else { '?' })
        .collect();
    text.trim().to_string()
}

/// The date `YYMMDD`, a year of this century.
fn date(code: &[u8]) -> Option<String> {
    let number = |pair: &[u8]| {
        let digits = pair.iter().all(u8::is_ascii_digit);
        digits.then(|| u32::from(pair[0] - b'0') * 10 + u32::from(pair[1] - b'0'))
    };
    let (year, month, day) = (number(&code[..2])?, number(&code[2..4])?, number(&code[4..6])?);
    let real = (1..=12).contains(&month) && (1..=31).contains(&day);
    real.then(|| format!("20{year:02}-{month:02}-{day:02}"))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn words(bytes: &mut [u8], at: usize, values: &[u16]) {
        for (index, value) in values.iter().enumerate() {
            put(bytes, at + index * 2, &value.to_be_bytes());
        }
    }

    fn checksum(bytes: &mut [u8], from: usize, at: usize) {
        bytes[at] = bytes[from..at].iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
    }

    /// Writes the three checksums of an SFP module's memory.
    fn seal(bytes: &mut [u8]) {
        checksum(bytes, 0, 63);
        checksum(bytes, 64, 95);
        checksum(bytes, 256, 256 + 95);
    }

    /// A 10GBASE-SR module that measures itself.
    pub fn short_reach() -> Vec<u8> {
        let mut bytes = vec![0; BOTH];
        bytes[0] = 3;
        bytes[3] = 0x10;
        bytes[19] = 30;
        put(&mut bytes, 20, b"Intel Corp      ");
        put(&mut bytes, 40, b"FTLX8574D3BCV   ");
        put(&mut bytes, 56, b"A   ");
        words(&mut bytes, 60, &[850]);
        put(&mut bytes, 68, b"ABC123          ");
        put(&mut bytes, 84, b"180402  ");
        // Measures, calibrated by itself.
        bytes[92] = 0x68;
        // Temperature, voltage, bias, transmit, receive: high and low
        // alarm, high and low warning.
        words(&mut bytes, 256, &[75 << 8, (-13i16 << 8) as u16, 70 << 8, (-8i16 << 8) as u16]);
        words(&mut bytes, 264, &[36_000, 30_000, 35_000, 31_000]);
        words(&mut bytes, 272, &[6000, 1000, 5500, 1500]);
        words(&mut bytes, 280, &[10_000, 1000, 8000, 1500]);
        words(&mut bytes, 288, &[10_000, 100, 8000, 200]);
        words(&mut bytes, 256 + 96, &[38 << 8, 33_000, 3000, 5000, 0]);
        seal(&mut bytes);
        bytes
    }

    fn close(value: f64, expected: f64) -> bool {
        (value - expected).abs() < 0.006
    }

    #[test]
    fn an_sfp_module_says_what_it_is_and_what_it_measures() {
        let module = parse(&short_reach()).unwrap();
        assert_eq!(module.what, "10GBASE-SR, 850 nm, 300 m");
        assert!(module.is_optical);
        assert_eq!((module.maker.as_str(), module.part.as_str()), ("Intel Corp", "FTLX8574D3BCV"));
        assert_eq!((module.serial.as_str(), module.revision.as_str()), ("ABC123", "A"));
        assert_eq!(module.made.as_deref(), Some("2018-04-02"));
        let temperature = module.temperature.unwrap();
        assert!(close(temperature.now, 38.0));
        let limits = temperature.limits.unwrap();
        assert_eq!((limits.low_alarm, limits.high_alarm), (-13.0, 75.0));
        assert!(close(module.voltage.unwrap().now, 3.3));
        let [lane] = module.lanes[..] else { panic!("{:?}", module.lanes) };
        assert!(close(lane.bias.now, 6.0));
        assert!(close(lane.transmit.now, -3.01));
        // No light is not minus infinity.
        assert_eq!(lane.receive.now, -40.0);
        assert!(close(lane.receive.limits.unwrap().low_warning, -16.99));
    }

    #[test]
    fn a_calibration_from_outside_is_applied_to_values_and_limits() {
        let mut bytes = short_reach();
        bytes[92] = 0x58;
        // Rx: 0 x^4 + 0 x^3 + 0 x^2 + 2 x + 100.
        put(&mut bytes, 256 + 68, &2.0f32.to_be_bytes());
        put(&mut bytes, 256 + 72, &100.0f32.to_be_bytes());
        // Bias, transmit: twice and one and a half times. Temperature:
        // slope 1 and an offset of 2 degrees. Voltage: as it is, less 100.
        words(&mut bytes, 256 + 76, &[0x200, 0, 0x180, 0, 0x100, 2 << 8, 0x100, -100i16 as u16]);
        words(&mut bytes, 256 + 104, &[450]);
        seal(&mut bytes);
        let module = parse(&bytes).unwrap();
        assert!(close(module.temperature.unwrap().now, 40.0));
        assert!(close(module.temperature.unwrap().limits.unwrap().high_alarm, 77.0));
        assert!(close(module.voltage.unwrap().now, 3.29));
        let lane = module.lanes[0];
        assert!(close(lane.bias.now, 12.0));
        assert!(close(lane.transmit.now, -1.25));
        assert!(close(lane.receive.now, -10.0));
        // A polynomial that is no number leaves nothing measured.
        put(&mut bytes, 256 + 56, &f32::NAN.to_be_bytes());
        seal(&mut bytes);
        let module = parse(&bytes).unwrap();
        assert_eq!((module.temperature, module.lanes.len()), (None, 0));
    }

    #[test]
    fn a_wrong_checksum_leaves_out_what_it_covers() {
        let good = short_reach();
        let mut bytes = good.clone();
        bytes[20] ^= 1;
        let module = parse(&bytes).unwrap();
        assert_eq!((module.what.as_str(), module.maker.as_str()), ("", ""));
        assert_eq!((module.serial.as_str(), module.lanes.len()), ("ABC123", 1));
        assert!(module.is_optical);

        let mut bytes = good.clone();
        bytes[70] ^= 1;
        let module = parse(&bytes).unwrap();
        assert_eq!((module.serial.as_str(), module.made, module.temperature), ("", None, None));
        assert_eq!(module.part, "FTLX8574D3BCV");

        let mut bytes = good.clone();
        bytes[257] ^= 1;
        let module = parse(&bytes).unwrap();
        assert_eq!(module.temperature.unwrap().limits, None);
        assert_eq!(module.lanes[0].receive.limits, None);
        // Without the constants, numbers that need them say nothing.
        bytes[92] = 0x58;
        checksum(&mut bytes, 64, 95);
        assert_eq!(parse(&bytes).unwrap().lanes, []);
    }

    #[test]
    fn cables_and_copper_are_not_optical_and_measure_nothing() {
        let kind = |edit: &dyn Fn(&mut [u8])| {
            let mut bytes = vec![0; FIRST];
            bytes[0] = 3;
            edit(&mut bytes);
            checksum(&mut bytes, 0, 63);
            checksum(&mut bytes, 64, 95);
            let module = parse(&bytes).unwrap();
            assert_eq!(module.lanes, []);
            (module.what, module.is_optical)
        };
        let cable = kind(&|b| (b[8], b[18]) = (0x04, 3));
        assert_eq!(cable, ("Direct attach copper, 3 m".to_string(), false));
        let active = kind(&|b| (b[8], b[36], b[18]) = (0x08, 0x01, 10));
        assert_eq!(active, ("Active optical cable, 10 m".to_string(), true));
        assert_eq!(kind(&|b| (b[6], b[18]) = (0x08, 100)), ("1000BASE-T".to_string(), false));
        assert_eq!(kind(&|b| b[36] = 0x16), ("10GBASE-T".to_string(), false));
        let long = kind(&|b| {
            (b[3], b[14], b[15]) = (0x20, 10, 100);
            words(b, 60, &[1310]);
        });
        assert_eq!(long, ("10GBASE-LR, 1310 nm, 10 km".to_string(), true));
        let unnamed = kind(&|b| words(b, 60, &[1270]));
        assert_eq!(unnamed, ("Optical, 1270 nm".to_string(), true));
        assert_eq!(kind(&|_| ()), ("SFP module".to_string(), false));
    }

    #[test]
    fn a_qsfp_module_has_four_lanes_and_page_3s_limits() {
        let mut bytes = vec![0; BOTH];
        bytes[0] = 0x11;
        words(&mut bytes, 22, &[35 << 8]);
        words(&mut bytes, 26, &[32_900]);
        words(&mut bytes, 34, &[10_000, 5000, 0, 1000]);
        words(&mut bytes, 42, &[3000; 4]);
        words(&mut bytes, 50, &[10_000; 4]);
        (bytes[128], bytes[131], bytes[143], bytes[192]) = (0x11, 0x80, 35, 0x02);
        put(&mut bytes, 148, b"Acme            ");
        put(&mut bytes, 168, b"Q28-SR4         ");
        words(&mut bytes, 186, &[850 * 20]);
        put(&mut bytes, 196, b"Q1              ");
        put(&mut bytes, 212, b"250101  ");
        // Page 3: receive power's limits at address 176.
        words(&mut bytes, 256 + 48, &[20_000, 100, 10_000, 500]);
        checksum(&mut bytes, 128, 191);
        checksum(&mut bytes, 192, 223);
        let module = parse(&bytes).unwrap();
        assert_eq!(module.what, "100GBASE-SR4, 850 nm, 70 m");
        assert_eq!((module.maker.as_str(), module.part.as_str()), ("Acme", "Q28-SR4"));
        assert_eq!((module.serial.as_str(), module.made.as_deref()), ("Q1", Some("2025-01-01")));
        let receive: Vec<f64> = module.lanes.iter().map(|lane| lane.receive.now).collect();
        assert_eq!(receive, [0.0, -3.01, -40.0, -10.0]);
        assert_eq!(module.lanes[0].receive.limits.unwrap().low_warning, -13.01);
        assert_eq!(module.lanes[0].transmit.limits, None);
        assert!(close(module.temperature.unwrap().now, 35.0));
        // A copper cable without page 3 measures no light.
        bytes[147] = 0xa0;
        bytes[146] = 2;
        checksum(&mut bytes, 128, 191);
        let cable = parse(&bytes[..FIRST]).unwrap();
        assert_eq!((cable.what.as_str(), cable.is_optical), ("Direct attach copper, 2 m", false));
        assert_eq!(cable.lanes, []);
    }

    #[test]
    fn what_is_no_module_is_none() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[3; 255]), None);
        assert_eq!(parse(&[0; FIRST]), None);
        assert_eq!(parse(&[0xff; BOTH]), None);
        // Text that is not printable is not passed on.
        let mut bytes = short_reach();
        bytes[20] = 0x1b;
        seal(&mut bytes);
        assert_eq!(parse(&bytes).unwrap().maker, "?ntel Corp");
    }

    #[test]
    fn no_bytes_at_all_make_it_panic() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..20_000 {
            let mut bytes: Vec<u8> = (0..BOTH).map(|_| next() as u8).collect();
            bytes[0] = [2, 3, 0x0c, 0x0d, 0x11, 0][round % 6];
            // Half with checksums that hold, to reach what they guard.
            if round % 2 == 0 {
                seal(&mut bytes);
                checksum(&mut bytes, 128, 191);
                checksum(&mut bytes, 192, 223);
            }
            let length = [BOTH, FIRST, next() as usize % (BOTH + 1)][round % 3];
            if let Some(module) = parse(&bytes[..length]) {
                for lane in module.lanes {
                    assert!(lane.receive.now.is_finite() && lane.transmit.now.is_finite());
                }
            }
        }
    }
}
