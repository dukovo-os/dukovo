// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app's commands folder says of its settings, for its pages in
//! Settings (ADR 1273), and of the keys it asks to have everywhere.
//!
//! `#[derive(Settings)]` makes each setting a command, so the folder has
//! its type, its range and its choices already; `[stored.NAME]` beside them
//! says in which file the app keeps them and what each is at first. The
//! folder is written from the code and compared with it by the app's tests,
//! so nobody writes any of this by hand.

use std::collections::BTreeMap;
use std::path::Path;

use super::folder::{Entry, Folder, Group, Shape, Type};
use super::{COMMANDS, Findings, schema};

/// How often one newtype is looked through for the type it is of.
const NEWTYPES_MOST: usize = 4;

/// What an app declares that is drawn or asked for outside of its windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// Its models of settings, by the names of their files.
    pub models: BTreeMap<String, KeptModel>,
    /// The commands that anyone may send, by their IDs.
    pub commands: BTreeMap<String, Named>,
    /// The commands that ask for a key everywhere: the ID and the key.
    pub everywhere: Vec<(String, String)>,
}

/// A command, as far as something outside of the app names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The Fluent ID of its message.
    pub message: String,
    /// Whether it has arguments, which a button has none to give for.
    pub has_arguments: bool,
}

/// A model of settings, which the app keeps in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptModel {
    /// The version of the file's form.
    pub version: u32,
    /// Whether the app holds the values to a rule of its own, which no
    /// fact here says.
    pub checked: bool,
    /// Its settings, by their keys in the file.
    pub settings: BTreeMap<String, KeptSetting>,
}

/// One setting.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptSetting {
    /// The Fluent ID of its message.
    pub message: String,
    /// What it can be and what it is at first, or why no row can show it.
    pub value: Result<KeptValue, String>,
}

/// What a setting can be, and what it is until the person changes it.
#[derive(Clone, Debug, PartialEq)]
pub enum KeptValue {
    /// On or off.
    Switch(bool),
    /// A number from one end to the other.
    Number {
        /// The least and the most it can be.
        ends: (f64, f64),
        /// What it is at first.
        default: f64,
        /// Whether it has no places after the point, whatever its ends.
        whole: bool,
    },
    /// One of a few, each with the Fluent ID of its message.
    Choice {
        /// What can be chosen, in the order of the code.
        choices: Vec<(String, String)>,
        /// What is chosen at first.
        default: String,
    },
    /// Text of the person's.
    Text(String),
}

/// What the commands folder of the app in `app` says of its settings.
///
/// # Errors
///
/// If a file cannot be read, or is none of the folder's.
pub fn kept(app: &Path) -> Result<Kept, String> {
    let mut findings = Findings::default();
    let folder = Folder::read(&app.join(COMMANDS), COMMANDS, &mut findings)?;
    if let Some(wrong) = findings.0.first() {
        return Err(wrong.message.clone());
    }
    let mut kept = Kept::default();
    for group in &folder.groups {
        for (name, command) in &group.commands {
            let id = format!("{}.{name}", group.prefix);
            if let Some(keys) = &command.global_shortcut {
                kept.everywhere.push((id.clone(), keys.clone()));
            }
            let named =
                Named { message: message(group, name), has_arguments: !command.args.is_empty() };
            kept.commands.insert(id, named);
        }
        for (name, stored) in &group.stored {
            let settings = stored.defaults.iter().map(|(key, default)| {
                let value = value(&folder, group, key, default);
                (key.clone(), KeptSetting { message: format!("{}-{key}", group.prefix), value })
            });
            let model = KeptModel {
                version: stored.version.unwrap_or(1),
                checked: stored.checked,
                settings: settings.collect(),
            };
            if kept.models.insert(name.clone(), model).is_some() {
                return Err(format!("two models of {COMMANDS}/ are kept in {name}.toml"));
            }
        }
    }
    Ok(kept)
}

/// The Fluent ID of the message of the command `name` of `group`.
fn message(group: &Group, name: &str) -> String {
    let own = group.commands.get(name).and_then(|command| command.message.clone());
    own.unwrap_or_else(|| format!("{}-{name}", group.prefix))
}

/// What the setting `key` can be, whose command `group` has, and is at
/// first, which the file would hold as `default`.
fn value(
    folder: &Folder,
    group: &Group,
    key: &str,
    default: &toml::Value,
) -> Result<KeptValue, String> {
    // A command that has another name than its setting names the message,
    // which is the setting's.
    let as_message = format!("{}-{key}", group.prefix);
    let mut commands = group.commands.iter().chain(&group.internal);
    let command = commands
        .find(|(name, command)| match &command.message {
            Some(message) => *message == as_message,
            None => *name == key,
        })
        .map(|(_, command)| command)
        .ok_or("no command sets it")?;
    let [argument] = command.args.as_slice() else {
        return Err("its command has more than its value".into());
    };
    if argument.choices.is_some() {
        return Err("what it can be is known only while the app runs".into());
    }
    let (mut ty, mut name) = (&argument.ty, "");
    for _ in 0..NEWTYPES_MOST {
        let Type::Named(its) = ty else { break };
        name = its;
        match folder.types.get(name) {
            Some(Shape::Newtype(inner)) => ty = inner,
            _ => break,
        }
    }
    if !matches!(ty, Type::Named(_)) {
        return Err("a list, a pair or a value that may be missing is no single row".into());
    }
    if let Some(Shape::Variants(variants)) = folder.types.get(name) {
        if variants.iter().any(|variant| !variant.fields.is_empty()) {
            return Err("one of its choices holds more than its name".into());
        }
        let choices = variants.iter().map(|v| (v.name.clone(), format!("{name}-{}", v.name)));
        let default = default.as_str().ok_or("its default is none of its choices")?.to_owned();
        return Ok(KeptValue::Choice { choices: choices.collect(), default });
    }
    match (name, default) {
        ("bool", toml::Value::Boolean(on)) => Ok(KeptValue::Switch(*on)),
        ("string", toml::Value::String(text)) => Ok(KeptValue::Text(text.clone())),
        ("f32" | "f64", toml::Value::Float(at)) => {
            let ends = ends(command)?.ok_or(
                "a number with places after the point needs its ends: #[setting(range = 0.5..=4.0)]",
            )?;
            Ok(KeptValue::Number { ends, default: *at, whole: false })
        }
        (name, toml::Value::Integer(at)) => {
            let of_type: (i64, i64) = match name {
                "u8" => (0, u8::MAX.into()),
                "u16" => (0, u16::MAX.into()),
                "u32" => (0, u32::MAX.into()),
                "i8" => (i8::MIN.into(), i8::MAX.into()),
                "i16" => (i16::MIN.into(), i16::MAX.into()),
                "i32" => (i32::MIN.into(), i32::MAX.into()),
                _ => return Err(no_row(name)),
            };
            // Each of these is exact as a `f64`.
            let whole = |n: i64| n as f64;
            let ends = ends(command)?.unwrap_or((whole(of_type.0), whole(of_type.1)));
            Ok(KeptValue::Number { ends, default: whole(*at), whole: true })
        }
        ("u64" | "i64" | "u128" | "i128", _) => {
            Err("a number of 64 bits is kept as text: a u32 or an i32 fits a row".into())
        }
        _ => Err(no_row(name)),
    }
}

fn no_row(name: &str) -> String {
    format!("no row shows a {name}")
}

/// The ends of the range that `command` gives its value.
fn ends(command: &Entry) -> Result<Option<(f64, f64)>, String> {
    let Some(written) = &command.range else { return Ok(None) };
    let ends = schema::range(command)
        .and_then(|(low, high)| Some((low.as_f64()?, high.as_f64()?)))
        .ok_or_else(|| {
            format!("its range is read as two numbers, such as 8..=72, and it is {written}")
        })?;
    Ok(Some(ends))
}
