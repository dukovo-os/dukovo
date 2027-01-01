// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A client's commands: which the app has and what arguments they take,
//! read from the commands folder beside the crate's `Cargo.toml`, and
//! arguments made to fit them.
//!
//! An ID among the arguments is one a command of the app named, so that it
//! names something that exists. An app without a commands folder is sent
//! no client's commands.

use std::collections::BTreeMap;
use std::path::PathBuf;

use toml::Value;

use super::super::TestApp;
use super::steps::WORDS;
use crate::dynamic;
use crate::folder::{TypeRef, Types};
use crate::rng::Rng;

/// The IDs seen, by the name of their type as `Debug` writes it.
#[derive(Default)]
pub(super) struct Ids(BTreeMap<String, Vec<u64>>);

impl Ids {
    /// Notes each `Name(number)` in `written`, a command as `Debug` writes
    /// it: an ID is a newtype of a number.
    pub(super) fn note(&mut self, written: &str) {
        for (at, _) in written.match_indices('(') {
            let name = written[..at]
                .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or_default();
            let digits: String =
                written[at + 1..].chars().take_while(char::is_ascii_digit).collect();
            let closed = written[at + 1 + digits.len()..].starts_with(')');
            let (false, true, Ok(number)) = (name.is_empty(), closed, digits.parse()) else {
                continue;
            };
            let seen = self.0.entry(name.to_owned()).or_default();
            if !seen.contains(&number) {
                seen.push(number);
            }
        }
    }

    /// Notes the IDs that the app's own queries list, of each type the
    /// folder declares.
    pub(super) fn learn(&mut self, folder: &Folder, app: &mut TestApp) {
        let runtime = app.engine_mut().host.runtime_mut();
        for kind in folder.types.keys() {
            let seen = self.0.entry(rust_name(kind)).or_default();
            for number in runtime.listed_ids(kind) {
                if !seen.contains(&number) {
                    seen.push(number);
                }
            }
        }
    }

    /// The IDs of the type the folder calls `id`, `note-id` for `NoteId`.
    fn of(&self, id: &str) -> &[u64] {
        self.0.get(&rust_name(id)).map_or(&[], Vec::as_slice)
    }
}

fn rust_name(id: &str) -> String {
    id.split('-')
        .flat_map(|word| {
            let mut letters = word.chars();
            letters.next().map(|first| first.to_ascii_uppercase()).into_iter().chain(letters)
        })
        .collect()
}

/// Now and then a query a client could ask and arguments for it, each a value that the
/// app offers for it (a choice, an ID one of its queries lists, a variant
/// or a `bool`), as JSON. None when an argument it needs has no such value.
pub(super) fn query(
    folder: &Folder,
    app: &mut TestApp,
    rng: &mut Rng,
    skip: &[String],
) -> Option<(String, String)> {
    let runtime = app.engine_mut().host.runtime_mut();
    let mut offered = Vec::new();
    for owner in runtime.owners() {
        let Some(queries) = runtime.offering_of(owner).and_then(|of| of.queries) else {
            continue;
        };
        for query in (queries.schemas)(&mut Types::default()) {
            let id = format!("{}.{}", queries.prefix, query.name);
            let is_private = query.flags.contains(&"private");
            if folder.queries.contains(&id) && !is_private && !skip.contains(&id) {
                offered.push((id, query.args));
            }
        }
    }
    // Nothing is drawn in an app with no query, so its runs stay the same.
    if offered.is_empty() {
        return None;
    }
    let mut below = |n: usize| usize::try_from(rng.next_u64() % n.max(1) as u64).unwrap_or(0);
    if below(4) != 0 {
        return None;
    }
    let (id, args) = offered.get(below(offered.len()))?;
    let mut arguments = serde_json::Map::new();
    for argument in args {
        let optional = matches!(&argument.ty, TypeRef::Of { kind: "option", .. });
        let (values, _) = runtime.complete(id, &argument.name, "");
        if optional && (values.is_empty() || below(3) == 0) {
            continue;
        }
        let value = values.get(below(values.len()))?;
        let text = matches!(&argument.ty, TypeRef::Builtin("string"));
        let number = serde_json::from_str::<serde_json::Value>(value).ok().filter(|_| !text);
        arguments.insert(argument.name.clone(), number.unwrap_or_else(|| value.clone().into()));
    }
    Some((id.clone(), serde_json::Value::Object(arguments).to_string()))
}

/// The app's commands folder: each command's table by its ID, and the
/// types the files declare.
pub(super) struct Folder {
    commands: BTreeMap<String, Value>,
    internal: Vec<String>,
    queries: Vec<String>,
    types: BTreeMap<String, Value>,
}

impl Folder {
    /// The folder of the crate under test, which Cargo names to the test it
    /// runs, as it does for the app's messages.
    pub(super) fn read() -> Folder {
        let mut folder = Folder {
            commands: BTreeMap::new(),
            internal: Vec::new(),
            queries: Vec::new(),
            types: BTreeMap::new(),
        };
        let Some(manifest) = std::env::var_os("CARGO_MANIFEST_DIR") else { return folder };
        let Ok(entries) = std::fs::read_dir(PathBuf::from(manifest).join("commands")) else {
            return folder;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "toml"))
            .collect();
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{} could not be read: {error}", path.display()));
            let file: toml::Table = text
                .parse()
                .unwrap_or_else(|error| panic!("{} is not TOML: {error}", path.display()));
            folder.add(&file);
        }
        folder
    }

    fn add(&mut self, file: &toml::Table) {
        let prefix = file.get("prefix").and_then(Value::as_str).unwrap_or_default();
        let table = |key: &str| file.get(key).and_then(Value::as_table).into_iter().flatten();
        let id_of = |name: &str, command: &Value| {
            let fixed = command.get("id").and_then(Value::as_str);
            fixed.map_or_else(|| format!("{prefix}.{name}"), str::to_owned)
        };
        for (name, command) in table("commands") {
            self.commands.insert(id_of(name, command), command.clone());
        }
        for (name, command) in table("internal") {
            self.internal.push(id_of(name, command));
        }
        for (name, query) in table("queries") {
            self.queries.push(id_of(name, query));
        }
        for (name, shape) in table("types") {
            self.types.insert(name.clone(), shape.clone());
        }
    }

    /// Whether the folder has a command or a query of the ID `id`.
    pub(super) fn has(&self, id: &str) -> bool {
        let named = self.internal.iter().chain(&self.queries).any(|named| named == id);
        named || self.commands.contains_key(id)
    }

    fn flagged(command: &Value, flag: &str) -> bool {
        let flags = command.get("flags").and_then(Value::as_array);
        flags.is_some_and(|flags| flags.iter().any(|had| had.as_str() == Some(flag)))
    }

    /// The IDs of the commands a client can send to the app's window now:
    /// those of the folder the window or a model takes, but for the ones
    /// that are not scriptable.
    pub(super) fn scriptable(&self, app: &mut TestApp) -> Vec<String> {
        let engine = app.engine_mut();
        let root = engine.host.shown().root();
        let runtime = engine.host.runtime_mut();
        self.commands
            .iter()
            .filter(|(_, command)| !Folder::flagged(command, "not-scriptable"))
            .filter(|(id, _)| {
                let asked = dynamic::Command::new(id.as_str(), Vec::new());
                runtime.read_command(root, &asked).is_some()
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn strings<'a>(command: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
        command.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
    }

    /// Every shortcut a command of the folder declares.
    pub(super) fn shortcuts(&self) -> impl Iterator<Item = &str> {
        self.commands.values().flat_map(|command| Folder::strings(command, "shortcuts"))
    }

    pub(super) fn keys_of(&self, id: &str) -> Vec<String> {
        let command = self.commands.get(id).into_iter();
        command
            .flat_map(|command| Folder::strings(command, "shortcuts"))
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn standard_of(&self, id: &str) -> Option<&str> {
        self.commands.get(id)?.get("standard")?.as_str()
    }
}

/// An argument before it is encoded.
enum Made {
    Null,
    Bool(bool),
    Unsigned(u128),
    Negative(i128),
    F32(f32),
    F64(f64),
    Text(String),
    Array(Vec<Made>),
    Map(Vec<(String, Made)>),
}

impl Made {
    /// Writes it in DukUI's encoding (section 27.5 of the design), with a
    /// map's keys in the order of their bytes.
    fn write(&self, to: &mut Vec<u8>) {
        match self {
            Made::Null => to.push(0xf6),
            Made::Bool(value) => to.push(0xf4 + u8::from(*value)),
            Made::Unsigned(value) => head(to, 0, *value),
            // A negative `n` is written as `-1 - n`, its bits turned over.
            Made::Negative(value) => head(to, 1, (!*value).cast_unsigned()),
            Made::F32(value) => {
                to.push(0xfa);
                to.extend(value.to_be_bytes());
            }
            Made::F64(value) => {
                to.push(0xfb);
                to.extend(value.to_be_bytes());
            }
            Made::Text(text) => {
                head(to, 3, text.len() as u128);
                to.extend(text.as_bytes());
            }
            Made::Array(items) => {
                head(to, 4, items.len() as u128);
                items.iter().for_each(|item| item.write(to));
            }
            Made::Map(fields) => {
                head(to, 5, fields.len() as u128);
                let mut written: Vec<(Vec<u8>, &Made)> = fields
                    .iter()
                    .map(|(name, value)| {
                        let mut key = Vec::new();
                        Made::Text(name.clone()).write(&mut key);
                        (key, value)
                    })
                    .collect();
                written.sort_by(|one, other| one.0.cmp(&other.0));
                for (key, value) in written {
                    to.extend(key);
                    value.write(to);
                }
            }
        }
    }
}

/// A size of the `size` type, twice as wide as high.
fn sides(small: u64) -> Made {
    Made::Map(vec![
        ("width".to_owned(), Made::F64(small as f64 * 2.0)),
        ("height".to_owned(), Made::F64(small as f64)),
    ])
}

/// An item's head: its major type and its count in the shortest form. No
/// argument made here is past 64 bits.
fn head(to: &mut Vec<u8>, major: u8, count: u128) {
    let count = u64::try_from(count).unwrap_or(u64::MAX);
    let bytes = count.to_be_bytes();
    let first = major << 5;
    let (low, from) = match count {
        0..24 => (bytes[7], 8),
        24..=0xff => (24, 7),
        0x100..=0xffff => (25, 6),
        0x1_0000..=0xffff_ffff => (26, 4),
        _ => (27, 0),
    };
    to.push(first | low);
    to.extend(&bytes[from..]);
}

/// The arguments of the command `id`, encoded, or none when one is of a
/// type no value is made for.
pub(super) fn arguments(folder: &Folder, id: &str, ids: &Ids, rng: &mut Rng) -> Option<Vec<u8>> {
    let command = folder.commands.get(id)?;
    let mut maker = Maker { folder, ids, rng };
    let record = maker.record(command.get("args"))?;
    let mut bytes = Vec::new();
    record.write(&mut bytes);
    Some(bytes)
}

struct Maker<'a> {
    folder: &'a Folder,
    ids: &'a Ids,
    rng: &'a mut Rng,
}

impl Maker<'_> {
    fn below(&mut self, n: u64) -> u64 {
        self.rng.next_u64() % n
    }

    /// The record of `fields`, an array of names and types.
    fn record(&mut self, fields: Option<&Value>) -> Option<Made> {
        let fields = fields.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let mut record = Vec::new();
        for field in fields {
            let name = field.get("name")?.as_str()?;
            record.push((name.to_owned(), self.value(field)?));
        }
        Some(Made::Map(record))
    }

    /// A value of the type `ty` names: a string, or a table with `type` and
    /// `of`.
    fn value(&mut self, ty: &Value) -> Option<Made> {
        let (name, of) = match ty.as_str() {
            Some(name) => (name, None),
            None => (ty.get("type")?.as_str()?, ty.get("of")),
        };
        match name {
            "option" if self.below(3) == 0 => Some(Made::Null),
            "option" => self.value(of?),
            "keys" | "list" => {
                let mut items = Vec::new();
                let mut written = Vec::new();
                for _ in 0..self.below(3) {
                    let item = self.value(of?)?;
                    let mut bytes = Vec::new();
                    item.write(&mut bytes);
                    // `keys` hold each key once.
                    if name == "list" || !written.contains(&bytes) {
                        written.push(bytes);
                        items.push(item);
                    }
                }
                Some(Made::Array(items))
            }
            "tuple" => of?
                .as_array()?
                .iter()
                .map(|item| self.value(item))
                .collect::<Option<_>>()
                .map(Made::Array),
            _ => match self.folder.types.get(name) {
                Some(shape) => self.declared(name, shape),
                None => self.builtin(name),
            },
        }
    }

    fn declared(&mut self, id: &str, shape: &Value) -> Option<Made> {
        if let Some(variants) = shape.get("variants").and_then(Value::as_array) {
            let at = usize::try_from(self.below(variants.len().max(1) as u64)).ok()?;
            let variant = variants.get(at)?;
            return match variant.as_str() {
                Some(name) => Some(Made::Text(name.to_owned())),
                None => {
                    let name = variant.get("name")?.as_str()?.to_owned();
                    let fields = self.record(variant.get("fields"))?;
                    Some(Made::Map(vec![(name, fields)]))
                }
            };
        }
        if shape.get("fields").is_some() {
            return self.record(shape.get("fields"));
        }
        let seen = self.ids.of(id);
        // Mostly an ID that exists, and now and then one that may not.
        if !seen.is_empty() && self.below(8) != 0 {
            let at = usize::try_from(self.below(seen.len() as u64)).ok()?;
            return Some(Made::Unsigned(u128::from(seen[at])));
        }
        self.value(shape)
    }

    fn builtin(&mut self, name: &str) -> Option<Made> {
        const DAY: u128 = 86_400 * 1_000_000_000;
        let small = self.below(8);
        let text = |text: &str| Some(Made::Text(text.to_owned()));
        match name {
            "bool" => Some(Made::Bool(small.is_multiple_of(2))),
            "u8" | "u16" | "u32" | "u64" | "u128" => Some(Made::Unsigned(u128::from(small))),
            "i8" | "i16" | "i32" | "i64" | "i128" if small < 4 => {
                Some(Made::Negative(i128::from(small) - 4))
            }
            "i8" | "i16" | "i32" | "i64" | "i128" => Some(Made::Unsigned(u128::from(small - 4))),
            "f32" => Some(Made::F32(small as f32 / 4.0)),
            "f64" => Some(Made::F64(small as f64 / 4.0)),
            "string" => text(WORDS[usize::try_from(small).ok()?]),
            "char" => text(["a", "Z", "7", " "][usize::try_from(small % 4).ok()?]),
            "duration" => Some(Made::Unsigned(u128::from(small) * 1_000_000_000)),
            // Days of 2026 from 1970.
            "date" => Some(Made::Unsigned(u128::from(20_454 + self.below(365)))),
            "time" => Some(Made::Unsigned(u128::from(self.below(86_400)) * 1_000_000_000)),
            "date-time" => Some(Made::Unsigned(u128::from(20_454 + self.below(365)) * DAY)),
            "time-zone" => {
                text(["UTC", "Europe/Paris", "America/Denver"][usize::try_from(small % 3).ok()?])
            }
            "weekday" => text(["Monday", "Friday", "Sunday"][usize::try_from(small % 3).ok()?]),
            "hour-cycle" => text(["H12", "H23"][usize::try_from(small % 2).ok()?]),
            "key-code" => text(["KeyW", "Space", "ArrowLeft"][usize::try_from(small % 3).ok()?]),
            "decimal" => text(["0", "1", "-2.5", "1000000"][usize::try_from(small % 4).ok()?]),
            "url" => text("https://example.org/"),
            "font-family" => {
                text(["Noto Sans", "JetBrains Mono"][usize::try_from(small % 2).ok()?])
            }
            "color" => text(["#000000", "#ff8800"][usize::try_from(small % 2).ok()?]),
            "point" | "vector" => Some(Made::Map(vec![
                ("x".to_owned(), Made::F64(small as f64)),
                ("y".to_owned(), Made::F64(self.below(8) as f64)),
            ])),
            "size" => Some(sides(small)),
            "rect" => Some(Made::Map(vec![
                ("origin".to_owned(), self.builtin("point")?),
                ("size".to_owned(), sides(small)),
            ])),
            "rich-text" => {
                let word = WORDS[usize::try_from(small).ok()?];
                text(&format!(r#"[{{"kind":"paragraph","words":[{{"text":"{word}"}}]}}]"#))
            }
            _ => None,
        }
    }
}
