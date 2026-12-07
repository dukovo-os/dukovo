// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lock of a Python application: a requirements file whose every line
//! pins a project to a version and the SHA-256 of each file of it, as
//! `uv pip compile --universal --generate-hashes` writes it. A universal lock
//! lists a project once for each environment it differs in, each line with
//! the marker that says where it applies (PEP 508).

use std::collections::BTreeSet;

use crate::{Error, Result, bail};

/// One pinned project of a lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    /// The project's normalized name (PEP 503).
    pub name: String,
    pub version: String,
    /// The environment marker after the `;`, which says where the line
    /// applies; none for every environment.
    pub marker: Option<String>,
    /// The SHA-256 of each file the version has on PyPI, in lower case
    /// hexadecimal.
    pub hashes: Vec<String>,
}

/// A project's name as PEP 503 normalizes it: lower case, each run of
/// `-`, `_` and `.` as one `-`.
pub fn normalize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

/// The requirements of the lock `text`; `what` names the file in messages.
///
/// # Errors
///
/// If a line is not a project pinned to a version with SHA-256 hashes, or
/// the lock has an option that changes where files come from.
pub fn parse(text: &str, what: &str) -> Result<Vec<Requirement>> {
    let mut found = Vec::new();
    for (number, line) in logical_lines(text) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let requirement =
            parse_line(line).map_err(|why| Error::new(format!("{what}:{number}: {why}")))?;
        found.push(requirement);
    }
    Ok(found)
}

/// The lines of a requirements file as pip reads them: a line ending in a
/// backslash goes on in the next, and a comment, which starts a line or
/// follows white space, ends at the end of its line. Each with the number
/// of the line it starts at.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let content = without_comment(raw);
        // A comment line ends a line that was going on, as it does for pip.
        let comment_only = content.trim().is_empty() && !raw.trim().is_empty();
        let continues = content.trim_end().ends_with('\\') && !comment_only;
        let part = content.trim_end().trim_end_matches('\\');
        match (&mut current, continues) {
            (Some((_, line)), true) => line.push_str(part),
            (Some(_), false) => {
                let (first, mut line) = current.take().expect("a line was going on");
                line.push_str(part);
                lines.push((first, line));
            }
            (None, true) => current = Some((number, part.to_string())),
            (None, false) => lines.push((number, part.to_string())),
        }
    }
    lines.extend(current);
    lines
}

/// `line` up to its comment: a `#` at its start or after white space.
fn without_comment(line: &str) -> &str {
    let mut before = ' ';
    for (at, c) in line.char_indices() {
        if c == '#' && before.is_whitespace() {
            return &line[..at];
        }
        before = c;
    }
    line
}

/// One logical line: `name==version ; marker --hash=sha256:...`.
fn parse_line(line: &str) -> std::result::Result<Requirement, String> {
    if line.starts_with('-') {
        return Err(format!("`{line}` is an option; a lock holds pinned projects alone"));
    }
    let (requirement, options) = match line.find(" --") {
        Some(at) => line.split_at(at),
        None => (line, ""),
    };
    let (spec, marker) = match requirement.split_once(';') {
        Some((spec, marker)) => (spec.trim(), Some(marker.trim().to_string())),
        None => (requirement.trim(), None),
    };
    let Some((name, version)) = spec.split_once("==") else {
        return Err(format!("`{spec}` is not pinned to a version with `==`"));
    };
    let name = name.trim();
    let name = name.split_once('[').map_or(name, |(name, _extras)| name.trim());
    let version = version.trim();
    let plain = |text: &str, extra: &str| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    };
    if !plain(name, "-_.") || !plain(version, ".+!_-") || version.contains('*') {
        return Err(format!("`{spec}` is not a project's name and version"));
    }
    if marker.as_deref() == Some("") {
        return Err(format!("`{spec}` has a `;` and no marker"));
    }
    let hashes = parse_hashes(options)?;
    if hashes.is_empty() {
        return Err(format!("{name} {version} has no --hash=sha256:; a lock pins every file"));
    }
    Ok(Requirement { name: normalize(name), version: version.to_string(), marker, hashes })
}

/// The SHA-256 of each `--hash=sha256:...` of `options`.
fn parse_hashes(options: &str) -> std::result::Result<Vec<String>, String> {
    let mut hashes = Vec::new();
    for option in options.split_whitespace() {
        let Some(hash) = option.strip_prefix("--hash=") else {
            return Err(format!("`{option}` is not a --hash; a lock holds nothing else"));
        };
        let Some(sum) = hash.strip_prefix("sha256:") else {
            return Err(format!("`{hash}` is not a SHA-256: only sha256 hashes are read"));
        };
        if sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("`{sum}` is not 64 hexadecimal digits"));
        }
        hashes.push(sum.to_ascii_lowercase());
    }
    Ok(hashes)
}

/// Every project named in `lock`, each once.
pub fn names(lock: &[Requirement]) -> BTreeSet<&str> {
    lock.iter().map(|requirement| requirement.name.as_str()).collect()
}

/// The requirements of `lock` for which `applies` says true, at most one
/// for each project: a universal lock holds one line for each environment
/// a version differs in, and two that both apply cannot both be installed.
///
/// # Errors
///
/// If two lines of one project apply.
pub fn one_of_each(lock: &[Requirement], applies: &[bool]) -> Result<Vec<Requirement>> {
    let mut chosen: Vec<Requirement> = Vec::new();
    for (requirement, _) in lock.iter().zip(applies).filter(|(_, applies)| **applies) {
        if let Some(other) = chosen.iter().find(|other| other.name == requirement.name) {
            bail!(
                "the lock pins {} twice for Radix: {} and {}",
                requirement.name,
                other.version,
                requirement.version
            );
        }
        chosen.push(requirement.clone());
    }
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn names_are_normalized_as_pep_503_has_them() {
        assert_eq!(normalize("Typing_Extensions"), "typing-extensions");
        assert_eq!(normalize("zope.interface"), "zope-interface");
        assert_eq!(normalize("a-._b"), "a-b");
    }

    #[test]
    fn a_requirement_has_its_version_marker_and_each_hash_over_continued_lines() {
        let text = format!(
            "# a comment\n\
             aiohttp==3.13.5 \\\n    --hash=sha256:{A} \\\n    --hash=sha256:{B}\n    # via open-webui\n\
             \n\
             uvloop==0.22.1 ; platform_python_implementation != 'PyPy' and sys_platform != 'win32' \\\n    --hash=sha256:{A}\n    # via\n    #   uvicorn\n\
             Typing_Extensions==4.15.0 --hash=sha256:{B}\n"
        );
        let found = parse(&text, "lock").unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].name, "aiohttp");
        assert_eq!(found[0].version, "3.13.5");
        assert_eq!(found[0].marker, None);
        assert_eq!(found[0].hashes, [A, B]);
        assert_eq!(
            found[1].marker.as_deref(),
            Some("platform_python_implementation != 'PyPy' and sys_platform != 'win32'")
        );
        assert_eq!(found[1].hashes, [A]);
        assert_eq!(found[2].name, "typing-extensions");
    }

    #[test]
    fn a_comment_after_white_space_ends_a_line_and_a_hash_sign_in_a_word_does_not() {
        assert_eq!(without_comment("a==1 # via b"), "a==1 ");
        assert_eq!(without_comment("# whole line"), "");
        assert_eq!(without_comment("a==1;x=='#y'"), "a==1;x=='#y'");
    }

    #[test]
    fn extras_in_a_name_are_not_part_of_the_project() {
        let found =
            parse(&format!("uvicorn[standard]==0.46.0 --hash=sha256:{A}\n"), "lock").unwrap();
        assert_eq!(found[0].name, "uvicorn");
    }

    #[test]
    fn what_a_lock_does_not_pin_is_refused_with_the_line() {
        let refused = |text: &str| parse(text, "lock").unwrap_err().to_string();
        assert!(refused("--index-url https://x/\n").contains("lock:1: "));
        assert!(refused(&format!("a>=1 --hash=sha256:{A}\n")).contains("not pinned"));
        assert!(refused("\n\na==1\n").starts_with("lock:3: "));
        assert!(refused("a==1\n").contains("no --hash"));
        assert!(refused("a==1 --hash=sha512:ff\n").contains("only sha256"));
        assert!(
            refused(&format!("a==1 --hash=sha256:{}\n", "z".repeat(64))).contains("hexadecimal")
        );
        assert!(refused(&format!("a==1.* --hash=sha256:{A}\n")).contains("name and version"));
        assert!(refused(&format!("a==1 ; --hash=sha256:{A}\n")).contains("no marker"));
        assert!(refused(&format!("a==1 --no-binary --hash=sha256:{A}\n")).contains("not a --hash"));
    }

    #[test]
    fn one_line_of_each_project_is_taken_and_two_that_apply_are_refused() {
        let line = |name: &str, version: &str| Requirement {
            name: name.into(),
            version: version.into(),
            marker: None,
            hashes: vec![A.into()],
        };
        let lock = [line("numpy", "1.26"), line("numpy", "2.4"), line("six", "1.17")];
        let chosen = one_of_each(&lock, &[false, true, true]).unwrap();
        assert_eq!(chosen.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["2.4", "1.17"]);
        let err = one_of_each(&lock, &[true, true, false]).unwrap_err().to_string();
        assert_eq!(err, "the lock pins numpy twice for Radix: 1.26 and 2.4");
        assert_eq!(names(&lock).len(), 2);
    }
}
