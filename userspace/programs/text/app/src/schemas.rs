// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which schema a file is held to (design section 7.3): the one the person
//! chose for it, else the one Dukovo knows for it, else the one it names
//! beside itself. One on the web is said and never fetched.
//!
//! [`find`] reads from the disk, so it runs on the blocking pool.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use dukui::prelude::*;
use text_checks::{Schema, SchemaError};

/// The most of a schema that is read. `text-checks` refuses one that is
/// longer than this less one.
const SCHEMA_MOST: u64 = (2 << 20) + 1;

/// How much of a text is looked at for the schema that it names.
const NAMED_WITHIN: usize = 16 * 1024;

/// What a file is held to.
#[derive(Clone, Debug, Default)]
pub enum Held {
    /// To no schema.
    #[default]
    None,
    /// To this one, which is called so.
    To(Arc<Schema>, String),
    /// It names one at this address, which is not fetched.
    Web(String),
    /// The person chose one that cannot be read.
    Unread(FileError),
    /// The one that is meant cannot be used.
    Unusable(SchemaError),
}

/// Where a schema may come from, the first that there is.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    /// The one the person chose.
    pub chosen: Option<FileToken>,
    /// The one Dukovo has for the file.
    pub known: Option<PathBuf>,
    /// What the file names, and the folder it is in.
    pub named: Option<(String, PathBuf)>,
}

/// The schema of `sources`.
#[must_use]
pub fn find(sources: Sources) -> Held {
    let Sources { chosen, known, named } = sources;
    if let Some(token) = chosen {
        return match token.open_blocking().and_then(|file| Ok((read(&file)?, file.name()))) {
            Ok((json, name)) => held(&json, name),
            Err(error) => Held::Unread(error),
        };
    }
    if let Some(path) = known {
        let file = FileRef::at(path);
        return read(&file).map_or(Held::None, |json| held(&json, file.name()));
    }
    match named {
        Some((name, _)) if is_on_web(&name) => Held::Web(name),
        Some((name, folder)) => {
            match beside(&folder, &name).and_then(|file| Some((read(&file).ok()?, file.name()))) {
                Some((json, name)) => held(&json, name),
                None => Held::None,
            }
        }
        None => Held::None,
    }
}

fn read(file: &FileRef) -> Result<Vec<u8>, FileError> {
    file.read_part_blocking(0..SCHEMA_MOST)
}

fn held(json: &[u8], name: String) -> Held {
    let json = str::from_utf8(json).map_err(|_| SchemaError::NotJson);
    match json.and_then(Schema::from_json) {
        Ok(schema) => Held::To(Arc::new(schema), name),
        Err(error) => Held::Unusable(error),
    }
}

/// The file `name` in `folder` or below it. A file that a stranger wrote
/// names nothing elsewhere.
fn beside(folder: &Path, name: &str) -> Option<FileRef> {
    let path = Path::new(name);
    let is_below =
        path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    (is_below && path.file_name().is_some()).then(|| FileRef::at(folder.join(path)))
}

fn is_on_web(name: &str) -> bool {
    name.starts_with("https://") || name.starts_with("http://")
}

/// The schema that `text` names with `$schema`, as JSON, TOML and YAML
/// write it, or a TOML file in a comment that starts with `#:schema`. A schema names the language it is written in there, which is
/// none for the file.
#[must_use]
pub fn named(text: &str) -> Option<String> {
    let mut end = text.len().min(NAMED_WITHIN);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text[..end];
    let comment = text.lines().find_map(|line| line.strip_prefix("#:schema "));
    if let Some(name) = comment.map(str::trim) {
        return (!name.is_empty() && !name.contains(char::is_control)).then(|| name.to_owned());
    }
    let (_, rest) = text.split_once("$schema")?;
    let quoted = rest.strip_prefix(['"', '\'']);
    let rest = quoted.unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix([':', '='])?.trim_start();
    let quote = rest.chars().next().filter(|first| ['"', '\''].contains(first));
    let name = match quote {
        Some(quote) => rest[1..].split_once(quote)?.0,
        None if quoted.is_some() => return None,
        None => rest.lines().next()?.trim(),
    };
    let is_language = name.contains("://json-schema.org/");
    (!name.is_empty() && !is_language && !name.contains(char::is_control)).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{beside, named};

    #[test]
    fn a_file_names_its_schema_as_its_kind_writes_it() {
        let says = |text: &str| named(text);
        assert_eq!(says("{\"$schema\": \"./a.json\"}").as_deref(), Some("./a.json"));
        assert_eq!(says("\"$schema\" = 'a.json'\n").as_deref(), Some("a.json"));
        assert_eq!(
            says("$schema: https://example.org/a\nb: 1").as_deref(),
            Some("https://example.org/a")
        );
        assert_eq!(says("{\"$schema\": \"https://json-schema.org/draft/2020-12/schema\"}"), None);
        assert_eq!(says("# A shop\n#:schema ./a.json\nb = 1\n").as_deref(), Some("./a.json"));
        assert_eq!(says("#:schema \nb = 1\n"), None);
        assert_eq!(says("{\"$schema\": 5"), None);
        assert_eq!(says("Read about $schema here"), None);
        assert_eq!(says("$schema: https://example.org/\u{1b}[2J"), None);
    }

    #[test]
    fn a_file_reaches_no_schema_outside_its_folder() {
        let folder = Path::new("/home/alex/shop");
        assert!(beside(folder, "schemas/a.json").is_some());
        for name in ["../a.json", "/system/a.json", "", "a/../../b"] {
            assert!(beside(folder, name).is_none(), "{name}");
        }
    }
}
