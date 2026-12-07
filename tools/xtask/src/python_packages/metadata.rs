// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an installed distribution says of itself: the `METADATA` file of its
//! `.dist-info` folder (the core metadata of the Python Packaging User
//! Guide), from which the bundle's license manifest takes the name, the
//! version and the license, and the folder's license files, which its
//! credits keep.

use std::path::{Component, Path, PathBuf};

use crate::{Context, Error, Result};

/// The fields of `METADATA` that the license manifest reads.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    pub name: String,
    pub version: String,
    /// `License-Expression`: an SPDX expression (PEP 639).
    pub license_expression: Option<String>,
    /// `License`: free text, or since PEP 639 an old project's own words.
    pub license: Option<String>,
    /// `Classifier`, each of them.
    pub classifiers: Vec<String>,
    /// `License-File`, each of them: a path in the `.dist-info` folder.
    pub license_files: Vec<String>,
}

/// The headers of a `METADATA` file: lines of `Name: value`, the ones that
/// go on being indented, up to the first empty line, which starts the
/// description.
///
/// # Errors
///
/// If it has no `Name` or `Version`.
pub fn parse(text: &str) -> std::result::Result<Metadata, String> {
    let mut metadata = Metadata::default();
    let mut field: Option<(String, String)> = None;
    let mut fields = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = &mut field {
                value.push('\n');
                value.push_str(line.trim());
            }
            continue;
        }
        fields.extend(field.take());
        if let Some((name, value)) = line.split_once(':') {
            field = Some((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    fields.extend(field);
    for (name, value) in fields {
        match name.as_str() {
            "name" => metadata.name = value,
            "version" => metadata.version = value,
            "license-expression" if !value.is_empty() => metadata.license_expression = Some(value),
            "license" if !value.is_empty() => metadata.license = Some(value),
            "classifier" => metadata.classifiers.push(value),
            "license-file" => metadata.license_files.push(value),
            _ => {}
        }
    }
    if metadata.name.is_empty() || metadata.version.is_empty() {
        return Err("its METADATA has no Name or Version".into());
    }
    Ok(metadata)
}

/// The names that older projects give a license in their `License` field,
/// in lower case, and the SPDX identifier each means.
const NAMES: &[(&str, &str)] = &[
    ("mit license", "MIT"),
    ("apache 2.0", "Apache-2.0"),
    ("apache 2", "Apache-2.0"),
    ("apache2.0", "Apache-2.0"),
    ("apache license 2.0", "Apache-2.0"),
    ("apache license, version 2.0", "Apache-2.0"),
    ("apache license version 2.0", "Apache-2.0"),
    ("apache software license 2.0", "Apache-2.0"),
    ("apache-2", "Apache-2.0"),
    ("bsd 3-clause", "BSD-3-Clause"),
    ("bsd 3-clause license", "BSD-3-Clause"),
    ("3-clause bsd license", "BSD-3-Clause"),
    ("bsd-3", "BSD-3-Clause"),
    ("modified bsd license", "BSD-3-Clause"),
    ("bsd 2-clause", "BSD-2-Clause"),
    ("bsd 2-clause license", "BSD-2-Clause"),
    ("2-clause bsd license", "BSD-2-Clause"),
    ("simplified bsd license", "BSD-2-Clause"),
    ("isc license", "ISC"),
    ("isc license (iscl)", "ISC"),
    ("mozilla public license 2.0", "MPL-2.0"),
    ("mozilla public license 2.0 (mpl 2.0)", "MPL-2.0"),
    ("mpl 2.0", "MPL-2.0"),
    ("python software foundation license", "PSF-2.0"),
    ("the unlicense", "Unlicense"),
    ("unlicense", "Unlicense"),
];

/// The trove classifiers of a license that name one SPDX license. The
/// generic ones ("BSD License", "OSI Approved", "Public Domain", "Apache
/// Software License", which has no version, and "LGPLv2", which does not say
/// whether "only" or "or later") are left out: they do not say which, and
/// the recipe's `[python-licenses]` states it.
const CLASSIFIERS: &[(&str, &str)] = &[
    ("License :: OSI Approved :: MIT License", "MIT"),
    ("License :: OSI Approved :: MIT No Attribution License (MIT-0)", "MIT-0"),
    ("License :: OSI Approved :: ISC License (ISCL)", "ISC"),
    ("License :: OSI Approved :: Mozilla Public License 2.0 (MPL 2.0)", "MPL-2.0"),
    ("License :: OSI Approved :: Python Software Foundation License", "PSF-2.0"),
    ("License :: OSI Approved :: zlib/libpng License", "Zlib"),
    ("License :: OSI Approved :: The Unlicense (Unlicense)", "Unlicense"),
    ("License :: OSI Approved :: Boost Software License 1.0 (BSL-1.0)", "BSL-1.0"),
    ("License :: CC0 1.0 Universal (CC0 1.0) Public Domain Dedication", "CC0-1.0"),
    ("License :: OSI Approved :: Eclipse Public License 2.0 (EPL-2.0)", "EPL-2.0"),
    (
        "License :: OSI Approved :: GNU Lesser General Public License v2 or later (LGPLv2+)",
        "LGPL-2.0-or-later",
    ),
    ("License :: OSI Approved :: GNU Lesser General Public License v3 (LGPLv3)", "LGPL-3.0-only"),
    (
        "License :: OSI Approved :: GNU Lesser General Public License v3 or later (LGPLv3+)",
        "LGPL-3.0-or-later",
    ),
    ("License :: OSI Approved :: GNU General Public License v2 (GPLv2)", "GPL-2.0-only"),
    (
        "License :: OSI Approved :: GNU General Public License v2 or later (GPLv2+)",
        "GPL-2.0-or-later",
    ),
    ("License :: OSI Approved :: GNU General Public License v3 (GPLv3)", "GPL-3.0-only"),
    (
        "License :: OSI Approved :: GNU General Public License v3 or later (GPLv3+)",
        "GPL-3.0-or-later",
    ),
    ("License :: OSI Approved :: GNU Affero General Public License v3", "AGPL-3.0-only"),
];

/// The most a `License` field may hold to be a name: more is the text of a
/// license, which is no SPDX expression.
const LONGEST_NAME: usize = 100;

/// The SPDX license expression of a distribution: its `License-Expression`,
/// else its `License` where that is a name this table knows or an SPDX
/// expression (`known` says whether one is, by what the repository keeps
/// the texts of), else the one license its classifiers name.
///
/// # Errors
///
/// If the metadata names no license this way, or its classifiers name more
/// than one, which may be a choice or a sum.
pub fn license(
    metadata: &Metadata,
    known: impl Fn(&str) -> bool,
) -> std::result::Result<String, String> {
    if let Some(expression) = &metadata.license_expression {
        return Ok(expression.clone());
    }
    if let Some(text) = &metadata.license {
        let text = text.trim();
        let by_name = NAMES.iter().find(|(name, _)| *name == text.to_ascii_lowercase());
        if let Some((_, id)) = by_name {
            return Ok((*id).to_string());
        }
        if text.len() <= LONGEST_NAME && !text.contains('\n') && known(text) {
            return Ok(text.to_string());
        }
    }
    let mut named: Vec<&str> = metadata
        .classifiers
        .iter()
        .filter_map(|classifier| {
            CLASSIFIERS.iter().find(|(name, _)| name == classifier).map(|(_, id)| *id)
        })
        .collect();
    named.sort_unstable();
    named.dedup();
    match named.as_slice() {
        [id] => Ok((*id).to_string()),
        [] => Err(format!(
            "no license it names is one ob knows: License {:?}, classifiers {:?}",
            metadata.license.as_deref().map(|text| text.chars().take(60).collect::<String>()),
            metadata.classifiers.iter().filter(|c| c.starts_with("License ::")).collect::<Vec<_>>()
        )),
        many => {
            Err(format!("its classifiers name {} licenses, which may be a choice", many.join(", ")))
        }
    }
}

/// The names, in upper case, that begin the names of a project's license
/// and notice files.
const NOTICE_PREFIXES: &[&str] =
    &["LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "PATENTS"];

/// The license and notice files of the distribution whose folder is
/// `dist_info`, sorted: everything in its `licenses/` (PEP 639), the files
/// its `METADATA` lists as `License-File`, and the files at its top whose
/// names begin like a license's.
///
/// # Errors
///
/// If the folder cannot be read.
pub fn notice_files(dist_info: &Path, listed: &[String]) -> Result<Vec<PathBuf>> {
    let root =
        std::fs::canonicalize(dist_info).context(|| format!("reading {}", dist_info.display()))?;
    let mut files = Vec::new();
    let entries =
        std::fs::read_dir(dist_info).context(|| format!("reading {}", dist_info.display()))?;
    for path in entries.flatten().map(|entry| entry.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_uppercase();
        if path.is_file() && NOTICE_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) {
            files.push(path);
        }
    }
    walk(&dist_info.join("licenses"), &mut files)?;
    for name in listed {
        // A `License-File` is a path inside the folder: an absolute one, or
        // one with `..` in it, is no file of the distribution.
        let relative = Path::new(name);
        let plain = relative.components().all(|part| matches!(part, Component::Normal(_)));
        if plain && !name.is_empty() {
            files.push(dist_info.join(relative));
        }
    }
    // What a link inside the folder leads out of it to is no file of the
    // distribution either.
    files.retain(|path| {
        path.is_file() && std::fs::canonicalize(path).is_ok_and(|real| real.starts_with(&root))
    });
    files.sort();
    files.dedup();
    Ok(files)
}

/// Adds every file beneath `folder`, if it is there.
fn walk(folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            walk(&path, files)?;
        } else if path.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

/// The metadata of the distribution whose `.dist-info` folder is
/// `dist_info`.
///
/// # Errors
///
/// If `METADATA` cannot be read or is no metadata.
pub fn read(dist_info: &Path) -> Result<Metadata> {
    let file = dist_info.join("METADATA");
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    parse(&text).map_err(|why| Error::new(format!("{}: {why}", file.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA: &str = "Metadata-Version: 2.4\nName: Some_Project\nVersion: 1.2.3\n\
        License: Apache Software License\n  with a second line\nClassifier: License :: OSI Approved :: MIT License\n\
        Classifier: Programming Language :: Python\nLicense-File: LICENSE\n\n\
        License: not a header\n";

    fn known(id: &str) -> bool {
        ["BSD-3-Clause", "MIT AND Zlib"].contains(&id)
    }

    #[test]
    fn the_headers_are_read_with_their_continued_lines_and_the_description_is_not() {
        let metadata = parse(METADATA).unwrap();
        assert_eq!(metadata.name, "Some_Project");
        assert_eq!(metadata.version, "1.2.3");
        assert_eq!(
            metadata.license.as_deref(),
            Some("Apache Software License\nwith a second line")
        );
        assert_eq!(metadata.classifiers.len(), 2);
        assert_eq!(metadata.license_files, ["LICENSE"]);
        assert!(parse("Name: x\n").is_err());
    }

    #[test]
    fn the_license_expression_is_used_first_then_the_license_field_then_a_classifier() {
        let mut metadata = parse(
            &METADATA.replace("License: Apache Software License\n  with a second line\n", ""),
        )
        .unwrap();
        assert_eq!(license(&metadata, known).unwrap(), "MIT");
        metadata.license = Some("BSD-3-Clause".into());
        assert_eq!(license(&metadata, known).unwrap(), "BSD-3-Clause");
        metadata.license = Some("Apache License, Version 2.0".into());
        assert_eq!(license(&metadata, known).unwrap(), "Apache-2.0");
        metadata.license_expression = Some("MIT OR Apache-2.0".into());
        assert_eq!(license(&metadata, known).unwrap(), "MIT OR Apache-2.0");
    }

    #[test]
    fn a_license_that_cannot_be_read_is_an_error_that_says_what_the_metadata_has() {
        let mut metadata =
            parse("Name: p\nVersion: 1\nLicense: Permission is hereby granted, free of charge\n")
                .unwrap();
        let err = license(&metadata, known).unwrap_err();
        assert!(err.contains("Permission is hereby"), "{err}");
        metadata.classifiers = vec![
            "License :: OSI Approved :: MIT License".into(),
            "License :: OSI Approved :: ISC License (ISCL)".into(),
        ];
        assert!(license(&metadata, known).unwrap_err().contains("ISC, MIT"));
        // The generic classifiers do not say which license.
        metadata.classifiers = vec!["License :: OSI Approved :: BSD License".into()];
        assert!(license(&metadata, known).is_err());
        // The classifiers with no version, and the one that does not say
        // "only" or "or later", are as generic.
        for name in [
            "License :: OSI Approved :: Apache Software License",
            "License :: OSI Approved :: GNU Lesser General Public License v2 (LGPLv2)",
        ] {
            metadata.classifiers = vec![name.into()];
            assert!(license(&metadata, known).is_err(), "{name}");
        }
        metadata.license = Some("Apache Software License".into());
        assert!(license(&metadata, known).is_err());
        metadata.license = Some("Apache Software License 2.0".into());
        assert_eq!(license(&metadata, known).unwrap(), "Apache-2.0");
    }

    #[test]
    fn the_license_files_are_those_of_licenses_the_metadata_lists_and_the_top_of_the_folder() {
        let root = std::env::temp_dir().join(format!("ob-pymeta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let info = root.join("p-1.dist-info");
        std::fs::create_dir_all(info.join("licenses/vendor")).unwrap();
        for file in [
            "METADATA",
            "RECORD",
            "NOTICE.txt",
            "licenses/LICENSE",
            "licenses/vendor/COPYING",
            "AUTHORS",
        ] {
            std::fs::write(info.join(file), "x").unwrap();
        }
        let found = notice_files(&info, &["AUTHORS".into(), "../escape".into()]).unwrap();
        let names: Vec<String> =
            found.iter().map(|p| p.strip_prefix(&info).unwrap().display().to_string()).collect();
        assert_eq!(names, ["AUTHORS", "NOTICE.txt", "licenses/LICENSE", "licenses/vendor/COPYING"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_license_file_that_leaves_the_folder_by_its_name_or_a_link_is_not_taken() {
        let root = std::env::temp_dir().join(format!("ob-pymeta-escape-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let info = root.join("p-1.dist-info");
        std::fs::create_dir_all(info.join("licenses")).unwrap();
        std::fs::write(info.join("METADATA"), "x").unwrap();
        std::fs::write(info.join("LICENSE"), "ok").unwrap();
        std::fs::write(root.join("secret"), "outside").unwrap();
        std::os::unix::fs::symlink(root.join("secret"), info.join("licenses/LICENSE-link"))
            .unwrap();
        std::os::unix::fs::symlink(root.join("secret"), info.join("COPYING")).unwrap();
        let listed = [
            "/etc/passwd".to_string(),
            "../secret".to_string(),
            "./LICENSE".to_string(),
            format!("{}/secret", root.display()),
            "LICENSE".to_string(),
        ];
        let found = notice_files(&info, &listed).unwrap();
        let names: Vec<String> =
            found.iter().map(|p| p.strip_prefix(&info).unwrap().display().to_string()).collect();
        assert_eq!(names, ["LICENSE"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
