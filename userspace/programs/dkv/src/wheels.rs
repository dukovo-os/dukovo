// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's Python packages (ADR 0916): the wheels `ob wheels` builds
//! for Dukovo (ADR 0915), which a catalog lists in the targets role
//! [`ROLE`], and what each one's target says. catalog-repo writes a
//! wheel's target with [`custom`] and checks every target with
//! [`Wheel::of`] before it signs or verifies; bundled(8) checks each with
//! the same function before it writes the index pip reads, so the signer
//! and every computer read a wheel's name alike.
//!
//! A wheel's file name (PEP 427) says its project, its version and its
//! tags. Its target's `custom` says them again, with the versions of
//! Python it takes (`requires_python`, from the wheel's own `METADATA`),
//! and must agree with the name. A package under a license of the GPL's
//! family publishes the sdist it was built from beside it, under
//! [`SOURCES`], which no index lists.

use serde_json::{Value, json};

use crate::zip::Archive;

/// The role a catalog's top-level targets delegate its Python packages
/// to, signed with the same keys as the targets.
pub const ROLE: &str = "python";

/// The target paths the top-level targets delegate to [`ROLE`]. TUF
/// matches a pattern part by part, so the sources' paths, of three parts,
/// need a pattern of their own.
pub const PATHS: [&str; 2] = ["python/*", "python/sources/*"];

/// What a wheel's target path is before its file name; the update server
/// serves the file at the same path under the catalog's address, where
/// pip's links point.
pub const PREFIX: &str = "python/";

/// What the target path of a package's sdist is before its file name.
pub const SOURCES: &str = "python/sources/";

/// What the name of the patches Dukovo applies to a package's sdist ends
/// with, after the sdist's stem: published beside the sdist under
/// [`SOURCES`] when a package under a license of the GPL's family is built
/// with patches (ADR 0934).
pub const PATCHES_SUFFIX: &str = ".dukovo-patches.tar";

/// A wheel's extension.
pub const EXTENSION: &str = ".whl";

/// The most bytes a target's `requires_python` may have.
pub const REQUIRES_MAX: usize = 200;

/// The most bytes of a wheel's `METADATA` that are read.
const METADATA_MAX: u64 = 1 << 20;

/// Whether `name` may be the name of a file of the catalog's `python/`
/// folder: letters, digits and `._-+!`, not starting with a dot. Every
/// wheel's and sdist's name on PyPI is such a name.
#[must_use]
pub fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+!".contains(&b))
}

/// A project's name as PEP 503 compares names: in lower case, with each
/// run of `-`, `_` and `.` made one `-`. An index's page of a project is
/// named so.
#[must_use]
pub fn normalize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut run = false;
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            if !run {
                out.push('-');
            }
            run = true;
        } else {
            out.push(c.to_ascii_lowercase());
            run = false;
        }
    }
    out
}

/// A wheel's file name, read as PEP 427 writes it:
/// `DISTRIBUTION-VERSION(-BUILD)?-PYTHON-ABI-PLATFORM.whl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WheelName {
    /// The distribution as the name writes it, `_` in place of `-`.
    pub distribution: String,
    /// The version as the name writes it, `_` in place of `-`.
    pub version: String,
    /// Each tag the name stands for, `PYTHON-ABI-PLATFORM`. A name may give
    /// a set of each part, joined by dots (`py2.py3-none-any`), which
    /// stands for every combination of them.
    pub tags: Vec<String>,
}

impl WheelName {
    /// Reads `file`, a wheel's name.
    ///
    /// # Errors
    ///
    /// If it is not a wheel's name.
    pub fn parse(file: &str) -> Result<WheelName, String> {
        let not = |why: &str| format!("{file:?} is not a wheel's name: {why}");
        let stem = file.strip_suffix(EXTENSION).ok_or_else(|| not("it does not end in .whl"))?;
        if !is_file_name(file) {
            return Err(not("it has characters a wheel's name does not"));
        }
        let parts: Vec<&str> = stem.split('-').collect();
        let (distribution, version, tag) = match parts.as_slice() {
            [d, v, py, abi, platform] => (*d, *v, [*py, *abi, *platform]),
            [d, v, build, py, abi, platform]
                if build.bytes().next().is_some_and(|b| b.is_ascii_digit()) =>
            {
                (*d, *v, [*py, *abi, *platform])
            }
            _ => return Err(not("it has not five or six parts, the sixth a build number")),
        };
        if distribution.is_empty()
            || !distribution.bytes().all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
        {
            return Err(not("its project is not a distribution's name"));
        }
        if version.is_empty() || tag.iter().any(|part| part.split('.').any(str::is_empty)) {
            return Err(not("a part of it is empty"));
        }
        let mut tags = Vec::new();
        for python in tag[0].split('.') {
            for abi in tag[1].split('.') {
                for platform in tag[2].split('.') {
                    tags.push(format!("{python}-{abi}-{platform}"));
                }
            }
        }
        Ok(WheelName { distribution: distribution.into(), version: version.into(), tags })
    }

    /// Its project, as PEP 503 compares names.
    #[must_use]
    pub fn project(&self) -> String {
        normalize(&self.distribution)
    }
}

/// The `custom` of a wheel's target: its project as PEP 503 compares
/// names, its version, the tags its name stands for and, when it says
/// which, the versions of Python it takes.
#[must_use]
pub fn custom(name: &WheelName, version: &str, requires_python: Option<&str>) -> Value {
    let mut custom = json!({ "project": name.project(), "version": version, "tags": name.tags });
    if let Some(requires) = requires_python {
        custom["requires_python"] = requires.into();
    }
    custom
}

/// A wheel as its target lists it, checked against its file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wheel {
    /// Its file name, the last part of its path.
    pub file: String,
    /// Its project, as PEP 503 compares names.
    pub project: String,
    /// Its version.
    pub version: String,
    /// The versions of Python it takes, as its `METADATA` says them, if it
    /// does: one line, at most [`REQUIRES_MAX`] bytes.
    pub requires_python: Option<String>,
    /// The tags its name stands for.
    pub tags: Vec<String>,
    /// Its SHA-256, in lower-case hex.
    pub sha256: String,
}

impl Wheel {
    /// The wheel the target at `path` is, whose `custom` is `custom` and
    /// SHA-256, in hex, `sha256`; none when `path` is a package's sdist,
    /// under [`SOURCES`].
    ///
    /// # Errors
    ///
    /// If `path` is neither a wheel's nor an sdist's under [`PREFIX`], or
    /// the target's `custom` or SHA-256 is not what a wheel's must be.
    pub fn of(
        path: &str,
        custom: Option<&Value>,
        sha256: Option<&str>,
    ) -> Result<Option<Wheel>, String> {
        if let Some(file) = path.strip_prefix(SOURCES) {
            return if is_file_name(file) {
                Ok(None)
            } else {
                Err(format!("{path} is not an sdist's path, {SOURCES}FILE"))
            };
        }
        let file = path
            .strip_prefix(PREFIX)
            .filter(|file| !file.contains('/'))
            .ok_or_else(|| format!("{path} is not a Python package's path, {PREFIX}FILE"))?;
        let name = WheelName::parse(file)?;
        let wrong = |what: &str| format!("{path}: its target's {what} is not its name's");
        let text = |key: &str| custom?.get(key)?.as_str();
        let project = text("project").ok_or_else(|| format!("{path} lists no project"))?;
        if project != name.project() {
            return Err(wrong("project"));
        }
        let version = text("version").ok_or_else(|| format!("{path} lists no version"))?;
        if version.replace('-', "_") != name.version {
            return Err(wrong("version"));
        }
        let tags: Option<Vec<&str>> = custom
            .and_then(|c| c.get("tags")?.as_array())
            .map(|tags| tags.iter().filter_map(Value::as_str).collect());
        if tags.as_deref()
            != Some(name.tags.iter().map(String::as_str).collect::<Vec<_>>().as_slice())
        {
            return Err(wrong("tags"));
        }
        let requires_python = match custom.and_then(|c| c.get("requires_python")) {
            None => None,
            Some(value) => {
                let text = value.as_str().filter(|text| usable_requires(text));
                Some(text.ok_or_else(|| format!("{path}: its requires_python is not one line"))?)
            }
        };
        let sha256 = sha256
            .filter(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| format!("{path} lists no SHA-256"))?;
        Ok(Some(Wheel {
            file: file.into(),
            project: project.into(),
            version: version.into(),
            requires_python: requires_python.map(String::from),
            tags: name.tags,
            sha256: sha256.to_ascii_lowercase(),
        }))
    }
}

/// Whether `text` may be a target's `requires_python`: one line of
/// printable text, not empty, at most [`REQUIRES_MAX`] bytes.
fn usable_requires(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= REQUIRES_MAX && !text.chars().any(char::is_control)
}

/// What a wheel's `METADATA` says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// Its project, as the wheel writes it.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The versions of Python it takes, if it says.
    pub requires_python: Option<String>,
}

/// Reads the `METADATA` of the wheel `data`: the one file of that name in
/// its one `.dist-info` folder.
///
/// # Errors
///
/// If `data` is not a zip archive with one such file, or the file does not
/// say the project's name and version, or says the versions of Python it
/// takes in other than one line.
pub fn metadata(data: &[u8]) -> Result<Metadata, String> {
    let archive = Archive::read(data)?;
    let mut found = archive.entries.iter().filter(|e| {
        !e.folder
            && e.path
                .split_once('/')
                .is_some_and(|(top, rest)| top.ends_with(".dist-info") && rest == "METADATA")
    });
    let (Some(entry), None) = (found.next(), found.next()) else {
        return Err("the wheel has not one .dist-info/METADATA".into());
    };
    let bytes = archive.read_small(entry, METADATA_MAX)?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{} is not text", entry.path))?;
    let mut name = None;
    let mut version = None;
    let mut requires_python = None;
    // The headers end at the first empty line; the description follows.
    for line in text.lines().take_while(|line| !line.is_empty()) {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim().to_string();
        match key.to_ascii_lowercase().as_str() {
            "name" => name = Some(value),
            "version" => version = Some(value),
            "requires-python" => requires_python = Some(value),
            _ => {}
        }
    }
    if let Some(requires) = &requires_python
        && !usable_requires(requires)
    {
        return Err(format!("{}: its Requires-Python is not one line", entry.path));
    }
    Ok(Metadata {
        name: name.ok_or_else(|| format!("{} names no project", entry.path))?,
        version: version.ok_or_else(|| format!("{} gives no version", entry.path))?,
        requires_python,
    })
}

/// Whether the SPDX license expression `license` names a license of the
/// GPL's family (the GPL, the LGPL or the AGPL), whose terms ask that the
/// source be offered beside what was built from it.
#[must_use]
pub fn copyleft(license: &str) -> bool {
    license
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .any(|id| ["GPL-", "LGPL-", "AGPL-"].iter().any(|family| id.starts_with(family)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_as_pep_503_says() {
        assert_eq!(normalize("MarkupSafe"), "markupsafe");
        assert_eq!(normalize("pydantic_core"), "pydantic-core");
        assert_eq!(normalize("zope.interface"), "zope-interface");
        assert_eq!(normalize("A-_.b"), "a-b");
    }

    #[test]
    fn a_wheels_name_gives_its_project_version_and_tags() {
        let name = WheelName::parse("markupsafe-3.0.4-cp312-cp312-dukovo_1_0_x86_64.whl").unwrap();
        assert_eq!(name.distribution, "markupsafe");
        assert_eq!(name.version, "3.0.4");
        assert_eq!(name.tags, ["cp312-cp312-dukovo_1_0_x86_64"]);
        let name = WheelName::parse("Pydantic_Core-2.0_rc1-1b-py2.py3-none-any.whl").unwrap();
        assert_eq!(name.project(), "pydantic-core");
        assert_eq!(name.version, "2.0_rc1");
        assert_eq!(name.tags, ["py2-none-any", "py3-none-any"]);
        for bad in [
            "markupsafe-3.0.4.tar.gz",
            "markupsafe-3.0.4-cp312-dukovo_1_0_x86_64.whl",
            "markupsafe-3.0.4-x-cp312-cp312-dukovo_1_0_x86_64.whl",
            "markup-safe-3.0.4-1-cp312-cp312-any.whl",
            "markupsafe-3.0.4-cp312..cp313-cp312-any.whl",
            ".markupsafe-3.0.4-cp312-cp312-any.whl",
            "markup/safe-3.0.4-cp312-cp312-any.whl",
        ] {
            assert!(WheelName::parse(bad).is_err(), "{bad}");
        }
    }

    fn target(custom: &Value) -> Result<Option<Wheel>, String> {
        let sha = "a".repeat(64);
        Wheel::of(
            "python/markupsafe-3.0.4-cp312-abi3-dukovo_1_0_x86_64.whl",
            Some(custom),
            Some(&sha),
        )
    }

    #[test]
    fn a_wheels_target_must_say_what_its_name_says() {
        let name = WheelName::parse("markupsafe-3.0.4-cp312-abi3-dukovo_1_0_x86_64.whl").unwrap();
        let good = custom(&name, "3.0.4", Some(">=3.9"));
        let wheel = target(&good).unwrap().unwrap();
        assert_eq!(wheel.project, "markupsafe");
        assert_eq!(wheel.requires_python.as_deref(), Some(">=3.9"));
        assert_eq!(wheel.tags, ["cp312-abi3-dukovo_1_0_x86_64"]);
        assert!(target(&custom(&name, "3.0.4", None)).unwrap().unwrap().requires_python.is_none());
        let changed = |key: &str, value: Value| {
            let mut custom = good.clone();
            custom[key] = value;
            target(&custom).unwrap_err()
        };
        assert!(changed("project", "MarkupSafe".into()).contains("project"));
        assert!(changed("project", "jinja2".into()).contains("project"));
        assert!(changed("version", "3.0.5".into()).contains("version"));
        assert!(changed("tags", json!(["py3-none-any"])).contains("tags"));
        assert!(changed("tags", Value::Null).contains("tags"));
        assert!(changed("requires_python", ">=3.9\n<4".into()).contains("one line"));
        assert!(changed("requires_python", 3.into()).contains("one line"));
        let sha = "a".repeat(64);
        let path = "python/markupsafe-3.0.4-cp312-abi3-dukovo_1_0_x86_64.whl";
        assert!(Wheel::of(path, Some(&good), Some("abc")).unwrap_err().contains("SHA-256"));
        assert!(Wheel::of(path, None, Some(&sha)).unwrap_err().contains("no project"));
    }

    #[test]
    fn only_paths_under_python_are_packages_and_sources_are_no_wheels() {
        let sha = "a".repeat(64);
        let source = Wheel::of("python/sources/psycopg-3.2.1.tar.gz", None, Some(&sha));
        assert_eq!(source, Ok(None));
        for bad in [
            "bundles/org.dukovo.ripgrep-15.2.0.dkv",
            "python/a/b-1.0-py3-none-any.whl",
            "python/sources/.hidden",
            "python/sources/a/b.tar.gz",
            "python/README",
        ] {
            assert!(Wheel::of(bad, Some(&json!({})), Some(&sha)).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_gpls_family_asks_for_sources() {
        assert!(copyleft("LGPL-3.0-only"));
        assert!(copyleft("MIT AND (GPL-2.0-or-later WITH Classpath-exception-2.0)"));
        assert!(copyleft("AGPL-3.0-only"));
        assert!(!copyleft("BSD-3-Clause"));
        assert!(!copyleft("Apache-2.0 OR MIT"));
        assert!(!copyleft("MPL-2.0"));
    }

    fn wheel_with(metadata: &str) -> Vec<u8> {
        let mut zip = crate::zip::Writer::new(Vec::new());
        let files = [
            ("markupsafe/__init__.py", b"".as_slice()),
            ("markupsafe-3.0.4.dist-info/METADATA", metadata.as_bytes()),
        ];
        for (path, data) in files {
            zip.add(&crate::zip::Input { path, executable: false, data }).unwrap();
        }
        zip.finish().unwrap()
    }

    #[test]
    fn metadata_gives_the_name_version_and_pythons() {
        let data = wheel_with(
            "Metadata-Version: 2.1\nName: MarkupSafe\nVersion: 3.0.4\nRequires-Python: >=3.9\n\
             \nRequires-Python: not a header\n",
        );
        let read = metadata(&data).unwrap();
        assert_eq!(
            read,
            Metadata {
                name: "MarkupSafe".into(),
                version: "3.0.4".into(),
                requires_python: Some(">=3.9".into()),
            }
        );
        let none = metadata(&wheel_with("Name: a\nVersion: 1\n")).unwrap();
        assert_eq!(none.requires_python, None);
        assert!(metadata(&wheel_with("Version: 1\n")).unwrap_err().contains("names no project"));
        assert!(metadata(b"not a zip").is_err());
    }
}
