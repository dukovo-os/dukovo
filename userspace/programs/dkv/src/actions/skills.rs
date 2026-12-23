// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The skills an app ships: a folder of `skills` for each, with a
//! `SKILL.md` and its files, which the manifest lists with their digests
//! and sizes, so that what a client is served is what the bundle's signer
//! packed.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use manifest::bundle::actions::{
    SKILL_BYTES_MAX, SKILL_FILE, SKILL_FILES_MAX, SKILLS, SKILLS_BYTES_MAX,
};
use manifest::bundle::skill::Head;
use manifest::unseen::hides_characters;
use serde_json::{Value, json};

use super::folder::entries;
use super::{Finding, Findings};
use crate::sums;

/// How many folders deep a skill's files may be.
const DEPTH_MAX: usize = 8;

/// The skills in `app`'s folder `skills`, as the manifest lists them.
/// `short` is the app's short name, and `tools` the names, without it, of
/// the tools that clients are offered.
///
/// # Errors
///
/// Why a file cannot be read from the disk.
pub(super) fn read(
    app: &Path,
    short: &str,
    tools: &BTreeSet<&str>,
    findings: &mut Findings,
) -> Result<Vec<Value>, String> {
    let mut skills = Vec::new();
    let mut total = 0;
    for (name, path) in entries(&app.join(SKILLS))? {
        let shown = format!("{SKILLS}/{name}");
        let mut files = Vec::new();
        if !walk(&path, "", 0, &mut files)? {
            findings.push(Finding::refuses(
                "skill-file",
                format!(
                    "{shown} is not a folder of files alone: a skill has no links, at most \
                     {DEPTH_MAX} folders inside each other, and {SKILLS} holds a folder for \
                     each skill."
                ),
            ));
            continue;
        }
        let read = files
            .iter()
            .map(|(name, path)| {
                let bytes = fs::read(path)
                    .map_err(|err| format!("{} cannot be read: {err}", path.display()))?;
                Ok((name.as_str(), bytes))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let bytes = read.iter().map(|(_, bytes)| bytes.len() as u64).sum::<u64>();
        total += bytes;
        sizes(&shown, read.len(), bytes, findings);
        texts(&shown, &read, findings);
        if let Some(head) = head(&shown, &name, &read, (short, tools), findings) {
            let files = read.iter().map(|(path, bytes)| {
                let sha256 = sums::hex(&sums::sha256(bytes));
                json!({"path": path, "sha256": sha256, "size": bytes.len()})
            });
            skills.push(json!({
                "name": name,
                "description": head.description,
                "files": files.collect::<Vec<_>>(),
            }));
        }
    }
    if total > SKILLS_BYTES_MAX {
        findings.push(Finding::refuses(
            "skills-too-big",
            format!(
                "The app's skills have {total} bytes together, and {SKILLS_BYTES_MAX} fit. Take \
                 files out of {SKILLS}."
            ),
        ));
    }
    Ok(skills)
}

/// Adds the files under `dir` by their paths in the skill, and gives
/// whether it is a folder of files and folders alone.
fn walk(
    dir: &Path,
    below: &str,
    depth: usize,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<bool, String> {
    let kind = fs::symlink_metadata(dir)
        .map_err(|err| format!("{} cannot be read: {err}", dir.display()))?;
    if !kind.is_dir() || depth > DEPTH_MAX {
        return Ok(false);
    }
    for (name, path) in entries(dir)? {
        let kind = fs::symlink_metadata(&path)
            .map_err(|err| format!("{} cannot be read: {err}", path.display()))?;
        if kind.is_file() {
            files.push((format!("{below}{name}"), path));
        } else if !walk(&path, &format!("{below}{name}/"), depth + 1, files)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn sizes(shown: &str, count: usize, bytes: u64, findings: &mut Findings) {
    if count > SKILL_FILES_MAX || bytes > SKILL_BYTES_MAX {
        findings.push(Finding::refuses(
            "skill-too-big",
            format!(
                "{shown} has {count} files of {bytes} bytes together, and a skill has at most \
                 {SKILL_FILES_MAX} files and {SKILL_BYTES_MAX} bytes. Take files out of it."
            ),
        ));
    }
}

/// Refuses a text that holds characters the person would not see: a
/// skill's files reach a client's model as a description does.
fn texts(shown: &str, files: &[(&str, Vec<u8>)], findings: &mut Findings) {
    for (path, bytes) in files {
        if hides_characters(path) {
            findings.push(Finding::refuses(
                "skill-characters",
                format!(
                    "{shown} has a file whose name holds a character that does not show: \
                     `{}`. Rename it: a client is told the names.",
                    path.escape_debug()
                ),
            ));
        }
        let Ok(text) = std::str::from_utf8(bytes) else { continue };
        if text.split(['\n', '\r', '\t']).any(hides_characters) {
            findings.push(Finding::refuses(
                "skill-characters",
                format!(
                    "{shown}/{path} holds a character that does not show, such as a control \
                     character or one that turns the text's direction. Take it out: a client's \
                     model would read what the person cannot see."
                ),
            ));
        }
    }
}

/// The head of the skill's `SKILL.md`, when it may be shipped.
fn head(
    shown: &str,
    name: &str,
    files: &[(&str, Vec<u8>)],
    (short, tools): (&str, &BTreeSet<&str>),
    findings: &mut Findings,
) -> Option<Head> {
    let Some((_, bytes)) = files.iter().find(|(path, _)| *path == SKILL_FILE) else {
        findings.push(Finding::refuses(
            "skill-file",
            format!("{shown} has no {SKILL_FILE}, which says what a skill is. Add it."),
        ));
        return None;
    };
    let read = std::str::from_utf8(bytes)
        .map_err(|_| "it is not UTF-8 text".to_owned())
        .and_then(Head::read)
        .and_then(|head| head.check(name, short, |tool| tools.contains(tool)).map(|()| head));
    match read {
        Ok(head) => Some(head),
        Err(why) => {
            findings.push(Finding::refuses(
                "skill-head",
                format!("{shown}/{SKILL_FILE} cannot be shipped: {why}."),
            ));
            None
        }
    }
}
