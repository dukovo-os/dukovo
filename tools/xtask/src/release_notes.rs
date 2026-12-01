// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A release's notes (ADR 0783): `releases/notes/VERSION.md`, written and
//! reviewed in the pull request that bumps the version, and published on
//! the release's GitHub page by `ob release publish`.
//!
//! A notes file holds what is new, the known limits and how to report a
//! problem. It holds one line [`DOWNLOAD`] where the download section
//! goes, which is made from the release's files ([`published`]), so the
//! commands a tester copies to check them are never typed by hand. `ob
//! docs --check` checks every notes file ([`problems`]), and `ob release
//! notes VERSION` prints one as it is published.

use std::path::{Path, PathBuf};

use crate::catalog_pr::GITHUB;
use crate::{Context as _, Ctx, Result, bail};

/// The notes files' folder.
pub(crate) const DIR: &str = "releases/notes";

/// The line a notes file holds where the download section goes.
pub(crate) const DOWNLOAD: &str = "<!-- dukovo: download -->";

/// The notes file of `version`.
pub(crate) fn path(ctx: &Ctx, version: &str) -> PathBuf {
    ctx.root.join(DIR).join(format!("{version}.md"))
}

/// What is wrong with the notes `text`, in one sentence, or `None`. The
/// release's page has its name as its title, so the notes have no
/// first-level heading, and the download section is made, so they hold
/// no check command of their own.
pub(crate) fn problem(text: &str) -> Option<String> {
    let mut fenced = false;
    let mut downloads = 0;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with("# ") {
            return Some(format!(
                "it has the heading \"{line}\": the release's page has its name as its title"
            ));
        }
        if line.contains("sha256sum") || line.contains("openssl") {
            return Some(format!(
                "it checks the files itself (\"{}\"): {DOWNLOAD} puts those commands in",
                line.trim()
            ));
        }
        downloads += usize::from(line.trim() == DOWNLOAD);
    }
    match downloads {
        1 => None,
        0 => Some(format!("it has no line {DOWNLOAD}, where the download section goes")),
        _ => {
            Some(format!("it has {downloads} lines {DOWNLOAD}, and the download section goes once"))
        }
    }
}

/// The problems of every notes file, for `ob docs --check`: each is named
/// for a version and passes [`problem`].
///
/// # Errors
///
/// If the folder or a file cannot be read.
pub(crate) fn problems(ctx: &Ctx) -> Result<Vec<String>> {
    let dir = ctx.root.join(DIR);
    let mut problems = Vec::new();
    let entries = std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let path = entry.context(|| format!("reading {}", dir.display()))?.path();
        let shown = ctx.display(&path);
        let named = path.extension().is_some_and(|e| e == "md")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(slots::version::Version::parse)
                .is_some();
        if !named {
            problems
                .push(format!("{shown}: a notes file is named VERSION.md, as 1.0.0-alpha.2.md"));
            continue;
        }
        let text = std::fs::read_to_string(&path).context(|| format!("reading {shown}"))?;
        if let Some(problem) = problem(&text) {
            problems.push(format!("{shown}: {problem}"));
        }
    }
    Ok(problems)
}

/// The notes `text` of `version` as its release's page shows them: the
/// download section in place of [`DOWNLOAD`], for the checksums signed on
/// YubiKey `serial`, whose key is in `releases/keys` at the release's tag.
pub(crate) fn published(text: &str, version: &str, serial: u64) -> String {
    let section = format!(
        "Download the install stick image or the ISO, `SHA256SUMS` and its\n\
         signature `SHA256SUMS.yubikey-{serial}.sig` from the files below, and\n\
         the key that signed it,\n\
         [`yubikey-{serial}.pem`](https://raw.githubusercontent.com/{GITHUB}/v{version}/releases/keys/yubikey-{serial}.pem).\n\
         Check them with two common tools, in the folder that holds them:\n\
         \n\
         ```\n\
         openssl dgst -sha256 -verify yubikey-{serial}.pem \\\n  \
         -signature SHA256SUMS.yubikey-{serial}.sig SHA256SUMS\n\
         sha256sum -c --ignore-missing SHA256SUMS\n\
         ```"
    );
    let mut out = String::with_capacity(text.len() + section.len());
    for line in text.split_inclusive('\n') {
        if line.trim() == DOWNLOAD {
            out.push_str(&section);
            out.push('\n');
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The notes of `version` as published, read from its file.
///
/// # Errors
///
/// If the file is missing or has a [`problem`].
pub(crate) fn read_published(ctx: &Ctx, version: &str, serial: u64) -> Result<String> {
    let path = path(ctx, version);
    let text = read_checked(ctx, &path)?;
    Ok(published(&text, version, serial))
}

/// The notes file at `path`, refused when it has a [`problem`].
///
/// # Errors
///
/// If it is missing or has a problem.
pub(crate) fn read_checked(ctx: &Ctx, path: &Path) -> Result<String> {
    let shown = ctx.display(path);
    let Ok(text) = std::fs::read_to_string(path) else {
        bail!(
            "{shown} is not there: a release's notes are written in the pull request that bumps its version"
        );
    };
    if let Some(problem) = problem(&text) {
        bail!("{shown}: {problem}");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str =
        "The second alpha.\n\n## Installing\n\n<!-- dukovo: download -->\n\nWrite the stick.\n";

    #[test]
    fn a_notes_file_has_one_download_line_no_title_and_no_check_of_its_own() {
        assert_eq!(problem(NOTES), None);
        let titled = format!("# Dukovo 1.0.0-alpha.2\n\n{NOTES}");
        assert!(problem(&titled).unwrap().contains("has its name as its title"));
        let twice = format!("{NOTES}{DOWNLOAD}\n");
        assert!(problem(&twice).unwrap().contains("2 lines"));
        assert!(problem("Nothing to download.\n").unwrap().contains("has no line"));
        let checks = format!("{NOTES}```\nsha256sum -c SHA256SUMS\n```\n");
        assert!(problem(&checks).unwrap().contains("checks the files itself"));
        // A heading inside a code block is the code's.
        let shell = format!("{NOTES}```\n# elevate sysupdate channel beta\n```\n");
        assert_eq!(problem(&shell), None);
    }

    #[test]
    fn the_download_section_names_the_yubikey_that_signed_and_its_key_at_the_tag() {
        let page = published(NOTES, "1.0.0-alpha.2", 38_775_539);
        assert!(!page.contains(DOWNLOAD));
        assert!(page.contains("`SHA256SUMS.yubikey-38775539.sig`"));
        assert!(page.contains(
            "(https://raw.githubusercontent.com/dukovo-os/dukovo/v1.0.0-alpha.2/releases/keys/yubikey-38775539.pem)"
        ));
        assert!(page.contains(
            "openssl dgst -sha256 -verify yubikey-38775539.pem \\\n  -signature SHA256SUMS.yubikey-38775539.sig SHA256SUMS\n"
        ));
        assert!(
            page.contains("sha256sum -c --ignore-missing SHA256SUMS\n```\n\nWrite the stick.\n")
        );
        assert!(
            page.starts_with("The second alpha.\n\n## Installing\n\nDownload the install stick")
        );
    }

    /// Every notes file in the tree is one `ob release publish` takes.
    #[test]
    fn the_trees_notes_files_pass_their_check() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(DIR);
        let mut checked = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(problem(&text), None, "{}", path.display());
            checked += 1;
        }
        assert!(checked >= 1);
    }
}
