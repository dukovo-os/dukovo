// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app tables of a theme file as tokens.
//!
//! A theme file holds `[app]` for the dark scheme and `[light.app]` and
//! `[high-contrast.app]` for what differs in the others
//! (windowd-theme(5)). The caller lays the scheme's table over the dark
//! one; this module reads the whole table that results, where each key
//! is a token's name written as a path of tables (`button.fill.1`
//! is the key `1` of the table `fill` of the table `button`).

use toml::{Table, Value as Toml};

use crate::Resolved;
use crate::spec::{SPECS, place};
use crate::value::{Color, Kind, Layer, Value};

/// A key of an app table that was not taken, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The token's name as the keys spell it: `button.fill.9`.
    pub key: String,
    /// Why, in a phrase that follows the key.
    pub why: String,
}

impl Refused {
    fn new(key: &str, why: impl Into<String>) -> Refused {
        Refused { key: key.to_owned(), why: why.into() }
    }
}

/// Every key of `table` that is no table, with the names of the tables
/// it is in joined by dots.
fn leaves<'t>(table: &'t Table, within: &str, found: &mut Vec<(String, &'t Toml)>) {
    for (key, value) in table {
        let name = if within.is_empty() { key.clone() } else { format!("{within}.{key}") };
        match value {
            Toml::Table(inner) => leaves(inner, &name, found),
            other => found.push((name, other)),
        }
    }
}

/// The value `toml` gives the token `name`, which holds `kind`.
fn value_of(name: &str, kind: Kind, toml: &Toml) -> Result<Value, Refused> {
    let wrong = |why: &str| Refused::new(name, why);
    let whole = |toml: &Toml| toml.as_integer().and_then(|whole| u32::try_from(whole).ok());
    let value = match (kind, toml) {
        (Kind::Color, Toml::String(text)) => Value::Color(
            Color::written(text)
                .ok_or_else(|| wrong("is not a color: \"#RRGGBB\" or \"#RRGGBBAA\""))?,
        ),
        (Kind::Color, _) => return Err(wrong("is not a color: \"#RRGGBB\" or \"#RRGGBBAA\"")),
        (Kind::Size, toml) => Value::Size(
            whole(toml).ok_or_else(|| wrong("is not a size: a whole number of pixels"))?,
        ),
        (Kind::Duration, toml) => Value::Duration(
            whole(toml).ok_or_else(|| wrong("is not a time: a whole number of milliseconds"))?,
        ),
        (Kind::Families, Toml::Array(names)) => {
            let names: Option<Vec<String>> =
                names.iter().map(|name| name.as_str().map(str::to_owned)).collect();
            Value::Families(names.ok_or_else(|| wrong("is not a list of family names"))?)
        }
        (Kind::Families, _) => return Err(wrong("is not a list of family names")),
        (Kind::Shadow, Toml::Array(layers)) => Value::Shadow(layers_of(name, layers)?),
        (Kind::Shadow, _) => return Err(wrong("is not a list of shadow layers")),
        (Kind::Ease, Toml::Array(points)) => Value::Ease(points_of(name, points)?),
        (Kind::Ease, _) => return Err(wrong("is not four numbers")),
    };
    if value.is_sound() { Ok(value) } else { Err(wrong("is out of the range a token may have")) }
}

/// The layers of a shadow, each a table of `dx`, `dy`, `blur`, `spread`
/// and `color`.
fn layers_of(name: &str, layers: &[Toml]) -> Result<Vec<Layer>, Refused> {
    let wrong = || Refused::new(name, "is not a list of layers: { dx, dy, blur, spread, color }");
    let mut found = Vec::new();
    for layer in layers {
        let table = layer.as_table().ok_or_else(wrong)?;
        let keys = ["dx", "dy", "blur", "spread", "color"];
        if table.len() != keys.len() || !keys.iter().all(|key| table.contains_key(*key)) {
            return Err(wrong());
        }
        let length = |key: &str| table[key].as_integer().and_then(|n| i32::try_from(n).ok());
        let color = table["color"].as_str().and_then(Color::written);
        let lengths = [length("dx"), length("dy"), length("blur"), length("spread")];
        let ([Some(across), Some(down), Some(blur), Some(spread)], Some(color)) = (lengths, color)
        else {
            return Err(wrong());
        };
        found.push(Layer { across, down, blur, spread, color });
    }
    Ok(found)
}

/// The four numbers of a curve.
fn points_of(name: &str, points: &[Toml]) -> Result<[f32; 4], Refused> {
    let number = |toml: &Toml| match toml {
        Toml::Float(number) => Some(*number as f32),
        Toml::Integer(number) => Some(*number as f32),
        _ => None,
    };
    let numbers: Vec<Option<f32>> = points.iter().map(number).collect();
    match numbers[..] {
        [Some(x1), Some(y1), Some(x2), Some(y2)] => Ok([x1, y1, x2, y2]),
        _ => Err(Refused::new(name, "is not four numbers")),
    }
}

impl Resolved {
    /// The tokens of `app`, the app table of a theme with the scheme's
    /// laid over it.
    ///
    /// # Errors
    ///
    /// The first key that names no token, holds the wrong kind of value
    /// or one out of its range, or the first token the table lacks.
    pub fn from_table(app: &Table) -> Result<Resolved, Refused> {
        let mut found = Vec::new();
        leaves(app, "", &mut found);
        let mut values: Vec<Option<Value>> = vec![None; SPECS.len()];
        for (name, toml) in found {
            let at = place(&name).ok_or_else(|| {
                Refused::new(&name, "is not an app token of the theme (windowd-theme(5))")
            })?;
            values[at] = Some(value_of(&name, SPECS[at].kind, toml)?);
        }
        let mut taken = Vec::with_capacity(values.len());
        for (spec, value) in SPECS.iter().zip(values) {
            taken.push(value.ok_or_else(|| Refused::new(spec.name, "is missing"))?);
        }
        Ok(Resolved::of(taken))
    }
}
