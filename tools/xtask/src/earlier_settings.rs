// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob earlier-settings`: the default settings that the releases from
//! before the record shipped, which go with the image so that a system
//! updated from one of them can tell a setting its administrator edited
//! from one nobody did (ADR 1362). A system of any later release keeps
//! that record itself. `userspace/earlier-settings/VERSION/` holds them,
//! taken from the releases' tags; a text that a newer one of them shipped
//! too is only in the newest one's folder. `--check`, which CI runs, fails
//! when a tag's are missing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use slots::version::Version;

use crate::process::{self, step};
use crate::userspace::{DEFAULTS, EARLIER};
use crate::{Context as _, Ctx, Result, bail};

/// The first release that updates itself, slot by slot (ADR 0451): no
/// system updates from one before it.
const FIRST: &str = "0.15.0";

/// The last release that keeps no record of what it shipped: each one
/// after it does, in `/system/settings/spark/shipped`.
const LAST: &str = "1.0.0-alpha.1";

/// A default setting of a release: its path beneath [`DEFAULTS`] and its
/// blob in git.
type Setting = (String, String);

/// Runs `ob earlier-settings`, which writes the files, or with `check`
/// says which are missing.
pub fn command(ctx: &Ctx, check: bool) -> Result<()> {
    let tags = process::output(ctx, git(ctx).args(["tag", "--list", "v*"]))?;
    let versions = releases(&String::from_utf8_lossy(&tags.stdout));
    if versions.is_empty() {
        bail!("this clone has no release's tag; `git fetch --tags` brings them");
    }
    let folder = ctx.root.join(EARLIER);
    let mut kept = BTreeSet::new();
    let mut missing = Vec::new();
    for version in &versions {
        for (path, blob) in settings_of(ctx, version)? {
            if !kept.insert((path.clone(), blob.clone())) {
                continue;
            }
            let file = folder.join(version).join(&path);
            if check {
                if !holds(ctx, &file, &blob)? {
                    missing.push(format!("{EARLIER}/{version}/{path}"));
                }
                continue;
            }
            let text = process::output(ctx, git(ctx).args(["cat-file", "blob", &blob]))?;
            if let Some(parent) = file.parent() {
                process::create_dir(parent)?;
            }
            std::fs::write(&file, text.stdout).context(|| format!("writing {}", file.display()))?;
        }
    }
    if let Some(first) = missing.first() {
        bail!(
            "{} default settings of earlier releases are missing or not as they shipped, {first} \
             first: run `./ob earlier-settings` and commit what it writes",
            missing.len()
        );
    }
    let done = if check { "are all in" } else { "written to" };
    step(&format!(
        "{} default settings of {} releases, {FIRST} to {}, {done} {EARLIER}",
        kept.len(),
        versions.len(),
        versions[0]
    ));
    Ok(())
}

/// Git in the repository.
fn git(ctx: &Ctx) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(&ctx.root);
    cmd
}

/// The versions of the releases among `tags`, one to a line, that a system
/// can be updated from and that keep no record: the newest first.
fn releases(tags: &str) -> Vec<String> {
    let first = Version::parse(FIRST).expect("a version");
    let last = Version::parse(LAST).expect("a version");
    let mut versions: Vec<(Version<'_>, &str)> = tags
        .lines()
        .filter_map(|tag| tag.strip_prefix('v'))
        .filter_map(|text| Some((Version::parse(text)?, text)))
        .filter(|(version, _)| *version >= first && *version <= last)
        .collect();
    versions.sort_by(|a, b| b.cmp(a));
    versions.into_iter().map(|(_, text)| text.to_owned()).collect()
}

/// The default settings that release `version` shipped.
fn settings_of(ctx: &Ctx, version: &str) -> Result<Vec<Setting>> {
    let from = format!("v{version}:{DEFAULTS}");
    let listed = process::output(ctx, git(ctx).args(["ls-tree", "-r", &from]))?;
    Ok(listed_settings(&String::from_utf8_lossy(&listed.stdout)))
}

/// The files `git ls-tree -r` lists: each line has a mode, a kind and a
/// blob, then a tab and the path.
fn listed_settings(listed: &str) -> Vec<Setting> {
    listed
        .lines()
        .filter_map(|line| {
            let (about, path) = line.split_once('\t')?;
            let blob = about.split_whitespace().nth(2)?;
            Some((path.to_owned(), blob.to_owned()))
        })
        .collect()
}

/// Whether `file` is there and holds what `blob` does.
fn holds(ctx: &Ctx, file: &Path, blob: &str) -> Result<bool> {
    if !file.is_file() {
        return Ok(false);
    }
    // The bytes as they are, whatever a clone's settings would make of
    // line ends.
    let mut cmd = git(ctx);
    cmd.args(["hash-object", "--no-filters"]).arg(PathBuf::from(file));
    let hash = process::output(ctx, &mut cmd)?;
    Ok(String::from_utf8_lossy(&hash.stdout).trim() == blob)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_releases_of_before_the_record_come_newest_first() {
        let tags = "v0.14.1\nv0.15.0\nv0.9.0-part.1\nv1.0.0-alpha.1\nv1.0.0-alpha.2\nv0.16.0\n\
                    v1.0.0\nvscode\n";
        assert_eq!(releases(tags), ["1.0.0-alpha.1", "0.16.0", "0.15.0"]);
    }

    #[test]
    fn a_listing_gives_each_path_and_blob() {
        let listed = "100644 blob 1a2b\tadmin.toml\n100644 blob 3c4d\tspark/services/authd.toml\n";
        assert_eq!(
            listed_settings(listed),
            [
                ("admin.toml".into(), "1a2b".into()),
                ("spark/services/authd.toml".into(), "3c4d".into())
            ]
        );
    }
}
