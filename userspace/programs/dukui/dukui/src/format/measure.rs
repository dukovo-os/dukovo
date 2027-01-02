// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `format::measure`: a quantity in the person's measurement system and
//! temperature unit (section 14.3).
//!
//! A measure is converted as it becomes a [`Text`], by what
//! `system::time_settings()` says then, so a view that shows one is built
//! again when the person changes it. The words are DukUI's messages
//! `dukui-measure-*`. When a measure shows the wrong unit, see what
//! `counterpart` answers for the person's system.

use super::Width;
use super::number::scaled;
use crate::Text;
use crate::time::settings::time_settings;
use crate::time::{Measurement, Temperature};

/// A unit of measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Unit {
    /// Millimeters.
    Millimeter,
    /// Centimeters.
    Centimeter,
    /// Meters.
    Meter,
    /// Kilometers.
    Kilometer,
    /// Inches.
    Inch,
    /// Feet.
    Foot,
    /// Yards.
    Yard,
    /// Miles.
    Mile,
    /// Square centimeters.
    SquareCentimeter,
    /// Square meters.
    SquareMeter,
    /// Hectares.
    Hectare,
    /// Square kilometers.
    SquareKilometer,
    /// Square inches.
    SquareInch,
    /// Square feet.
    SquareFoot,
    /// Acres.
    Acre,
    /// Square miles.
    SquareMile,
    /// Milliliters.
    Milliliter,
    /// Liters.
    Liter,
    /// Cubic meters.
    CubicMeter,
    /// Cubic feet.
    CubicFoot,
    /// Fluid ounces.
    FluidOunce,
    /// Cups.
    Cup,
    /// Pints.
    Pint,
    /// Gallons.
    Gallon,
    /// Imperial fluid ounces.
    ImperialFluidOunce,
    /// Imperial pints.
    ImperialPint,
    /// Imperial gallons.
    ImperialGallon,
    /// Milligrams.
    Milligram,
    /// Grams.
    Gram,
    /// Kilograms.
    Kilogram,
    /// Tonnes.
    Tonne,
    /// Ounces.
    Ounce,
    /// Pounds.
    Pound,
    /// Stone.
    Stone,
    /// Degrees Celsius.
    Celsius,
    /// Degrees Fahrenheit.
    Fahrenheit,
    /// Kelvins.
    Kelvin,
    /// Meters per second.
    MeterPerSecond,
    /// Kilometers per hour.
    KilometerPerHour,
    /// Miles per hour.
    MilePerHour,
    /// Knots.
    Knot,
    /// Joules.
    Joule,
    /// Kilojoules.
    Kilojoule,
    /// Kilocalories.
    Kilocalorie,
    /// Watt-hours.
    WattHour,
    /// Kilowatt-hours.
    KilowattHour,
    /// Watts.
    Watt,
    /// Kilowatts.
    Kilowatt,
    /// Megawatts.
    Megawatt,
    /// Hectopascals.
    Hectopascal,
    /// Kilopascals.
    Kilopascal,
    /// Bars.
    Bar,
    /// Pounds per square inch.
    PoundPerSquareInch,
    /// Inches of mercury.
    InchOfMercury,
    /// Hertz.
    Hertz,
    /// Kilohertz.
    Kilohertz,
    /// Megahertz.
    Megahertz,
    /// Gigahertz.
    Gigahertz,
    /// Bytes.
    Byte,
    /// Kilobytes.
    Kilobyte,
    /// Megabytes.
    Megabyte,
    /// Gigabytes.
    Gigabyte,
    /// Terabytes.
    Terabyte,
    /// Petabytes.
    Petabyte,
    /// Bytes per second.
    BytePerSecond,
    /// Kilobytes per second.
    KilobytePerSecond,
    /// Megabytes per second.
    MegabytePerSecond,
    /// Gigabytes per second.
    GigabytePerSecond,
    /// Bits per second.
    BitPerSecond,
    /// Kilobits per second.
    KilobitPerSecond,
    /// Megabits per second.
    MegabitPerSecond,
    /// Gigabits per second.
    GigabitPerSecond,
    /// Milliseconds.
    Millisecond,
    /// Seconds.
    Second,
    /// Minutes.
    Minute,
    /// Hours.
    Hour,
    /// Days.
    Day,
    /// Weeks.
    Week,
    /// Degrees.
    Degree,
    /// Radians.
    Radian,
    /// Revolutions per minute.
    RevolutionPerMinute,
}

/// What a unit measures: units of one quantity convert into each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quantity {
    Length,
    Area,
    Volume,
    Mass,
    Temperature,
    Speed,
    Energy,
    Power,
    Pressure,
    Frequency,
    Data,
    ByteRate,
    BitRate,
    Time,
    Angle,
    Rotation,
}

/// Each unit, in the order of [`Unit`]: what it measures, how many of the
/// quantity's base unit it is, and its part of a message's ID.
const UNITS: [(Unit, Quantity, f64, &str); 81] = [
    (Unit::Millimeter, Quantity::Length, 0.001, "millimeter"),
    (Unit::Centimeter, Quantity::Length, 0.01, "centimeter"),
    (Unit::Meter, Quantity::Length, 1.0, "meter"),
    (Unit::Kilometer, Quantity::Length, 1000.0, "kilometer"),
    (Unit::Inch, Quantity::Length, 0.0254, "inch"),
    (Unit::Foot, Quantity::Length, 0.3048, "foot"),
    (Unit::Yard, Quantity::Length, 0.9144, "yard"),
    (Unit::Mile, Quantity::Length, 1609.344, "mile"),
    (Unit::SquareCentimeter, Quantity::Area, 0.0001, "square-centimeter"),
    (Unit::SquareMeter, Quantity::Area, 1.0, "square-meter"),
    (Unit::Hectare, Quantity::Area, 10_000.0, "hectare"),
    (Unit::SquareKilometer, Quantity::Area, 1_000_000.0, "square-kilometer"),
    (Unit::SquareInch, Quantity::Area, 0.000_645_16, "square-inch"),
    (Unit::SquareFoot, Quantity::Area, 0.092_903_04, "square-foot"),
    (Unit::Acre, Quantity::Area, 4_046.856_422_4, "acre"),
    (Unit::SquareMile, Quantity::Area, 2_589_988.110_336, "square-mile"),
    (Unit::Milliliter, Quantity::Volume, 0.001, "milliliter"),
    (Unit::Liter, Quantity::Volume, 1.0, "liter"),
    (Unit::CubicMeter, Quantity::Volume, 1000.0, "cubic-meter"),
    (Unit::CubicFoot, Quantity::Volume, 28.316_846_592, "cubic-foot"),
    (Unit::FluidOunce, Quantity::Volume, 0.029_573_529_562_5, "fluid-ounce"),
    (Unit::Cup, Quantity::Volume, 0.236_588_236_5, "cup"),
    (Unit::Pint, Quantity::Volume, 0.473_176_473, "pint"),
    (Unit::Gallon, Quantity::Volume, 3.785_411_784, "gallon"),
    (Unit::ImperialFluidOunce, Quantity::Volume, 0.028_413_062_5, "imperial-fluid-ounce"),
    (Unit::ImperialPint, Quantity::Volume, 0.568_261_25, "imperial-pint"),
    (Unit::ImperialGallon, Quantity::Volume, 4.546_09, "imperial-gallon"),
    (Unit::Milligram, Quantity::Mass, 0.000_001, "milligram"),
    (Unit::Gram, Quantity::Mass, 0.001, "gram"),
    (Unit::Kilogram, Quantity::Mass, 1.0, "kilogram"),
    (Unit::Tonne, Quantity::Mass, 1000.0, "tonne"),
    (Unit::Ounce, Quantity::Mass, 0.028_349_523_125, "ounce"),
    (Unit::Pound, Quantity::Mass, 0.453_592_37, "pound"),
    (Unit::Stone, Quantity::Mass, 6.350_293_18, "stone"),
    (Unit::Celsius, Quantity::Temperature, 1.0, "celsius"),
    (Unit::Fahrenheit, Quantity::Temperature, 1.0, "fahrenheit"),
    (Unit::Kelvin, Quantity::Temperature, 1.0, "kelvin"),
    (Unit::MeterPerSecond, Quantity::Speed, 1.0, "meter-per-second"),
    (Unit::KilometerPerHour, Quantity::Speed, 1.0 / 3.6, "kilometer-per-hour"),
    (Unit::MilePerHour, Quantity::Speed, 0.447_04, "mile-per-hour"),
    (Unit::Knot, Quantity::Speed, 1852.0 / 3600.0, "knot"),
    (Unit::Joule, Quantity::Energy, 1.0, "joule"),
    (Unit::Kilojoule, Quantity::Energy, 1000.0, "kilojoule"),
    (Unit::Kilocalorie, Quantity::Energy, 4184.0, "kilocalorie"),
    (Unit::WattHour, Quantity::Energy, 3600.0, "watt-hour"),
    (Unit::KilowattHour, Quantity::Energy, 3_600_000.0, "kilowatt-hour"),
    (Unit::Watt, Quantity::Power, 1.0, "watt"),
    (Unit::Kilowatt, Quantity::Power, 1000.0, "kilowatt"),
    (Unit::Megawatt, Quantity::Power, 1_000_000.0, "megawatt"),
    (Unit::Hectopascal, Quantity::Pressure, 100.0, "hectopascal"),
    (Unit::Kilopascal, Quantity::Pressure, 1000.0, "kilopascal"),
    (Unit::Bar, Quantity::Pressure, 100_000.0, "bar"),
    (Unit::PoundPerSquareInch, Quantity::Pressure, 6_894.757_293_168, "pound-per-square-inch"),
    (Unit::InchOfMercury, Quantity::Pressure, 3_386.389, "inch-of-mercury"),
    (Unit::Hertz, Quantity::Frequency, 1.0, "hertz"),
    (Unit::Kilohertz, Quantity::Frequency, 1e3, "kilohertz"),
    (Unit::Megahertz, Quantity::Frequency, 1e6, "megahertz"),
    (Unit::Gigahertz, Quantity::Frequency, 1e9, "gigahertz"),
    (Unit::Byte, Quantity::Data, 1.0, "byte"),
    (Unit::Kilobyte, Quantity::Data, 1e3, "kilobyte"),
    (Unit::Megabyte, Quantity::Data, 1e6, "megabyte"),
    (Unit::Gigabyte, Quantity::Data, 1e9, "gigabyte"),
    (Unit::Terabyte, Quantity::Data, 1e12, "terabyte"),
    (Unit::Petabyte, Quantity::Data, 1e15, "petabyte"),
    (Unit::BytePerSecond, Quantity::ByteRate, 1.0, "byte-per-second"),
    (Unit::KilobytePerSecond, Quantity::ByteRate, 1e3, "kilobyte-per-second"),
    (Unit::MegabytePerSecond, Quantity::ByteRate, 1e6, "megabyte-per-second"),
    (Unit::GigabytePerSecond, Quantity::ByteRate, 1e9, "gigabyte-per-second"),
    (Unit::BitPerSecond, Quantity::BitRate, 1.0, "bit-per-second"),
    (Unit::KilobitPerSecond, Quantity::BitRate, 1e3, "kilobit-per-second"),
    (Unit::MegabitPerSecond, Quantity::BitRate, 1e6, "megabit-per-second"),
    (Unit::GigabitPerSecond, Quantity::BitRate, 1e9, "gigabit-per-second"),
    (Unit::Millisecond, Quantity::Time, 0.001, "millisecond"),
    (Unit::Second, Quantity::Time, 1.0, "second"),
    (Unit::Minute, Quantity::Time, 60.0, "minute"),
    (Unit::Hour, Quantity::Time, 3600.0, "hour"),
    (Unit::Day, Quantity::Time, 86_400.0, "day"),
    (Unit::Week, Quantity::Time, 604_800.0, "week"),
    (Unit::Degree, Quantity::Angle, 1.0, "degree"),
    (Unit::Radian, Quantity::Angle, 1.0, "radian"),
    (Unit::RevolutionPerMinute, Quantity::Rotation, 1.0, "revolution-per-minute"),
];

/// The most fraction digits `.places` asks for.
const MOST_PLACES: u8 = 6;

/// The digits a measure keeps without `.places`.
const MEANINGFUL: i32 = 3;

/// A quantity to show, as [`measure`] makes it. It becomes a [`Text`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    value: f64,
    unit: Unit,
    exact: bool,
    width: Width,
    places: Option<u8>,
}

/// `value` of `unit`, in the unit the person reads it in: 5 kilometers are
/// "3.11 mi" in the United States. It keeps three meaningful digits. Data
/// is shown as [`bytes`](super::bytes) shows a size, in the largest unit
/// that keeps it above one.
#[must_use]
pub fn measure(value: f64, unit: Unit) -> Measure {
    Measure { value, unit, exact: false, width: Width::Short, places: None }
}

impl Measure {
    /// Shows the unit given, unconverted, for a value whose unit is the
    /// point, such as a recipe's "250 g" or a paper size.
    #[must_use]
    pub fn exact(mut self) -> Measure {
        self.exact = true;
        self
    }

    /// The unit as a sign, "km", which is the default, or in words,
    /// "kilometers".
    #[must_use]
    pub fn width(mut self, width: Width) -> Measure {
        self.width = width;
        self
    }

    /// Shows that many digits after the point, at most six.
    #[must_use]
    pub fn places(mut self, places: u8) -> Measure {
        self.places = Some(places.min(MOST_PLACES));
        self
    }

    /// The number and the unit that show.
    fn shown(self) -> (f64, Unit) {
        let (quantity, factor, _) = facts(self.unit);
        if self.exact {
            return (self.value, self.unit);
        }
        if let Quantity::Data | Quantity::ByteRate | Quantity::BitRate = quantity {
            let of_quantity = || UNITS.iter().filter(move |(_, other, ..)| *other == quantity);
            let (value, step) = scaled(self.value * factor, 1000.0, of_quantity().count());
            let unit = of_quantity().nth(step);
            return unit.map_or((self.value, self.unit), |(unit, ..)| (value, *unit));
        }
        let settings = time_settings();
        let to = match quantity {
            Quantity::Temperature => degrees(self.unit, settings.temperature()),
            _ => counterpart(self.unit, settings.measurement()),
        };
        (converted(self.value, self.unit, to), to)
    }
}

impl From<Measure> for Text {
    fn from(measure: Measure) -> Text {
        let (value, unit) = measure.shown();
        let (quantity, _, key) = facts(unit);
        let data = matches!(quantity, Quantity::Data | Quantity::ByteRate | Quantity::BitRate);
        // The message reads fewer than no places as "as many as there are".
        let (value, places) = match measure.places {
            // The words count what shows: 1.2 miles without places are 1 mile.
            Some(places) => (to_places(value, places), i64::from(places)),
            // Data keeps one digit after the point, as a size does.
            None if data => ((value * 10.0).round() / 10.0, -1),
            None => (meaningful(value), -1),
        };
        // Minus nothing reads as nothing.
        let value = value + 0.0;
        let number =
            Text::message("dukui-measure-number").arg("value", value).arg("places", places);
        let id = match measure.width {
            Width::Short | Width::Narrow => format!("dukui-measure-{key}"),
            Width::Long => format!("dukui-measure-{key}-long"),
        };
        Text::message(id).arg("number", number).arg("value", value)
    }
}

fn facts(unit: Unit) -> (Quantity, f64, &'static str) {
    let (_, quantity, factor, key) = UNITS[unit as usize];
    (quantity, factor, key)
}

/// `value` of `from` as a value of `to`, a unit of the same quantity.
fn converted(value: f64, from: Unit, to: Unit) -> f64 {
    if from == to {
        return value;
    }
    match (from, to) {
        (Unit::Celsius, Unit::Fahrenheit) => value * 9.0 / 5.0 + 32.0,
        (Unit::Fahrenheit, Unit::Celsius) => (value - 32.0) * 5.0 / 9.0,
        _ => value * facts(from).1 / facts(to).1,
    }
}

/// The unit of temperature `unit` is read in. Kelvins are read as they
/// are.
fn degrees(unit: Unit, chosen: Temperature) -> Unit {
    match (unit, chosen) {
        (Unit::Kelvin, _) => Unit::Kelvin,
        (_, Temperature::Celsius) => Unit::Celsius,
        (_, Temperature::Fahrenheit) => Unit::Fahrenheit,
    }
}

/// The unit that `system` reads `unit` in.
fn counterpart(unit: Unit, system: Measurement) -> Unit {
    use Unit::*;
    match system {
        Measurement::Us => match unit {
            Millimeter | Centimeter => Inch,
            Meter => Foot,
            Kilometer => Mile,
            SquareCentimeter => SquareInch,
            SquareMeter => SquareFoot,
            Hectare => Acre,
            SquareKilometer => SquareMile,
            Milliliter | ImperialFluidOunce => FluidOunce,
            ImperialPint => Pint,
            Liter | ImperialGallon => Gallon,
            CubicMeter => CubicFoot,
            Gram => Ounce,
            Kilogram | Tonne | Stone => Pound,
            KilometerPerHour | MeterPerSecond => MilePerHour,
            Hectopascal => InchOfMercury,
            Kilopascal | Bar => PoundPerSquareInch,
            other => other,
        },
        // The United Kingdom keeps its miles, stones and pints, and reads
        // the rest in metric.
        Measurement::Uk => match unit {
            Kilometer => Mile,
            KilometerPerHour => MilePerHour,
            Mile | MilePerHour | Stone | ImperialPint => unit,
            other => metric(other),
        },
        Measurement::Metric => metric(unit),
    }
}

/// The metric unit for `unit`.
fn metric(unit: Unit) -> Unit {
    use Unit::*;
    match unit {
        Inch => Centimeter,
        Foot | Yard => Meter,
        Mile => Kilometer,
        SquareInch => SquareCentimeter,
        SquareFoot => SquareMeter,
        Acre => Hectare,
        SquareMile => SquareKilometer,
        FluidOunce | Cup | ImperialFluidOunce => Milliliter,
        Pint | Gallon | ImperialPint | ImperialGallon => Liter,
        CubicFoot => CubicMeter,
        Ounce => Gram,
        Pound | Stone => Kilogram,
        MilePerHour => KilometerPerHour,
        PoundPerSquareInch => Kilopascal,
        InchOfMercury => Hectopascal,
        other => other,
    }
}

/// `value` to that many digits after the point.
fn to_places(value: f64, places: u8) -> f64 {
    let step = 10f64.powi(i32::from(places));
    let steps = (value * step).round();
    // A number too large for the step has no digits after the point.
    if steps.is_finite() { steps / step } else { value }
}

/// `value` to three meaningful digits.
fn meaningful(value: f64) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    // A finite number's magnitude is within a few hundred.
    let power = value.abs().log10().floor() as i32 - (MEANINGFUL - 1);
    // Dividing by a whole power of ten keeps 3.11 from reading 3.1100000001.
    if power < 0 {
        let step = 10f64.powi(-power);
        (value * step).round() / step
    } else {
        let step = 10f64.powi(power);
        (value / step).round() * step
    }
}

#[cfg(test)]
mod tests;
