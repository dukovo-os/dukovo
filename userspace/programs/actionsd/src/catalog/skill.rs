// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The skills an app ships (design 43.1, the Skills extension).
//!
//! A client's host sees one server, so a skill is listed under the prefix
//! the client has for its app, and its files are at
//! `skill://PREFIX/NAME/PATH`. Where that prefix is not the app's short
//! name, the `name` and `allowed-tools` of its `SKILL.md` are written with
//! the prefix, and the digests are of the bytes served. Every file is read
//! when it is asked for, and held to the size and SHA-256 the signed
//! manifest gives.

use manifest::bundle::actions::{SKILL_BYTES_MAX, SKILL_FILE, Skill, SkillFile};
use manifest::bundle::skill::Head;
use mcp::resource::{Body, Contents};
use mcp::skills;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::{App, ReadFile};

/// What every address of a skill's file starts with.
pub const SCHEME: &str = "skill://";

/// The longest name the skills' format allows.
const NAME_MOST: usize = 64;

/// The line before and after a `SKILL.md`'s head.
const FENCE: &str = "---";

/// The name the skill goes by for a client that has `prefix` for its app.
fn served_name(app: &App, skill: &Skill, prefix: &str) -> Option<String> {
    let rest = skill.name.0.strip_prefix(&app.short)?;
    let name = format!("{prefix}{rest}");
    (rest.starts_with('-') && name.len() <= NAME_MOST).then_some(name)
}

/// The bytes of `file`, if they are those the manifest names.
fn read(
    app: &App,
    skill: &Skill,
    file: &SkillFile,
    open: &ReadFile<'_>,
) -> Result<Vec<u8>, String> {
    let path = skill.path_of(file);
    let folder = app.folder.to_str().ok_or("its folder's name is not text")?;
    if file.size > SKILL_BYTES_MAX {
        return Err(format!("{path}: too large"));
    }
    let bytes = open(folder, &path, file.size).map_err(|e| format!("{path}: {e}"))?;
    let digest = dkv::sums::hex(&Sha256::digest(&bytes));
    if bytes.len() as u64 != file.size || digest != file.sha256.0 {
        return Err(format!("{path}: changed since it was signed"));
    }
    Ok(bytes)
}

/// The key and the value of a line of a head that [`Head::read`] took.
fn pair(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    let value = value.trim();
    let unquoted =
        ['"', '\''].iter().find_map(|&quote| value.strip_prefix(quote)?.strip_suffix(quote));
    Some((key.trim(), unquoted.unwrap_or(value)))
}

/// Every field of the head of `text`.
fn frontmatter(text: &str) -> Map<String, Value> {
    let mut fields = Map::new();
    let mut table = None;
    for line in text.lines().skip(1).take_while(|line| *line != FENCE) {
        let nested = line.starts_with("  ");
        let Some((key, value)) = pair(line) else { continue };
        match &table {
            Some(of) if nested => {
                if let Some(Value::Object(rows)) = fields.get_mut(of) {
                    rows.insert(key.into(), value.into());
                }
            }
            _ => {
                table = (key == "metadata" && value.is_empty()).then(|| key.to_owned());
                let value = match table {
                    Some(_) => Value::Object(Map::new()),
                    None => value.into(),
                };
                fields.insert(key.into(), value);
            }
        }
    }
    fields
}

/// `text`, a `SKILL.md`, with `name` and the tools of `head` under
/// `prefix`, and every other byte as it was.
fn rewritten(text: &str, head: &Head, short: &str, prefix: &str, name: &str) -> String {
    let tools: Vec<String> = head
        .allowed_tools
        .iter()
        .filter_map(|tool| Some(format!("{prefix}{}", tool.strip_prefix(short)?)))
        .collect();
    let mut out = String::new();
    let mut fences = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        let end = &line[bare.len()..];
        fences += usize::from(bare == FENCE);
        let key = bare.split_once(':').map(|(key, _)| key);
        match key.filter(|_| fences == 1) {
            Some("name") => out.push_str(&format!("name: {name}{end}")),
            Some("allowed-tools") => {
                out.push_str(&format!("allowed-tools: {}{end}", tools.join(" ")));
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// The `SKILL.md` of `skill` as served under `prefix`, checked again as the
/// bundle build checked it: its tools may be only its own app's.
fn head_file(
    app: &App,
    skill: &Skill,
    prefix: &str,
    open: &ReadFile<'_>,
) -> Result<String, String> {
    let file = skill.files.iter().find(|file| file.path.0 == SKILL_FILE);
    let file = file.ok_or_else(|| format!("skill {} has no {SKILL_FILE}", skill.name))?;
    let text = String::from_utf8(read(app, skill, file, open)?)
        .map_err(|_| format!("skill {}: {SKILL_FILE} is not text", skill.name))?;
    let head = Head::read(&text)?;
    head.check(&skill.name.0, &app.short, |tool| {
        super::prefix::offered(app).any(|action| action.name.0 == tool)
    })?;
    if prefix == app.short {
        return Ok(text);
    }
    let name = served_name(app, skill, prefix).ok_or("its name under this prefix is too long")?;
    Ok(rewritten(&text, &head, &app.short, prefix, &name))
}

/// The entry of `skill` for a client that has `prefix` for `app`.
fn entry(
    app: &App,
    skill: &Skill,
    prefix: &str,
    open: &ReadFile<'_>,
) -> Result<skills::Skill, String> {
    let name = served_name(app, skill, prefix).ok_or("its name under this prefix is too long")?;
    let text = head_file(app, skill, prefix, open)?;
    let uri = |path: &str| format!("{SCHEME}{prefix}/{name}/{path}");
    let files = skill.files.iter().map(|file| {
        if file.path.0 == SKILL_FILE {
            skills::SkillFile::of(uri(SKILL_FILE), text.as_bytes())
        } else {
            skills::SkillFile {
                uri: uri(&file.path.0),
                digest: format!("sha256:{}", file.sha256.0),
                size: file.size,
            }
        }
    });
    Ok(skills::Skill {
        uri: uri(SKILL_FILE),
        frontmatter: frontmatter(&text),
        files: files.collect(),
    })
}

/// The skills of `app` under `prefix`. One that does not read as the
/// manifest says is left out.
#[must_use]
pub fn list(app: &App, prefix: &str, open: &ReadFile<'_>) -> Vec<skills::Skill> {
    let skills = app.actions.skills.iter();
    skills.filter_map(|skill| entry(app, skill, prefix, open).ok()).collect()
}

/// The file of a skill of `app` at the address `uri`.
///
/// # Errors
///
/// When there is none, or it is not the file the manifest names.
pub fn file(app: &App, prefix: &str, uri: &str, open: &ReadFile<'_>) -> Result<Contents, String> {
    let none = || "there is no such file".to_string();
    let rest = uri.strip_prefix(SCHEME).and_then(|rest| rest.strip_prefix(prefix));
    let rest = rest.and_then(|rest| rest.strip_prefix('/')).ok_or_else(none)?;
    let (name, path) = rest.split_once('/').ok_or_else(none)?;
    let skill = app.actions.skills.iter();
    let mut skill = skill.filter(|skill| served_name(app, skill, prefix).as_deref() == Some(name));
    let skill = skill.next().ok_or_else(none)?;
    let file = skill.files.iter().find(|file| file.path.0 == path).ok_or_else(none)?;
    let body = if path == SKILL_FILE {
        Body::Text(head_file(app, skill, prefix, open)?)
    } else {
        match String::from_utf8(read(app, skill, file, open)?) {
            Ok(text) => Body::Text(text),
            Err(bytes) => Body::Blob(bytes.into_bytes()),
        }
    };
    let markdown = path.strip_suffix(".md").map(|_| "text/markdown".to_string());
    Ok(Contents { uri: uri.into(), mime_type: markdown, body })
}
