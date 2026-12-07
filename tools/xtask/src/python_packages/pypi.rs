// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wheels of Python alone that a lock pins, fetched from PyPI by the
//! SHA-256 the lock gives. PyPI's JSON API for a version lists its files
//! with their digests, and the file whose digest the lock holds is the one
//! that was locked; its bytes are checked against that digest before ob
//! uses them, so a mirror or a changed file cannot give a build something
//! else. Each is kept once in `target/ports/sources/pypi/<sha256>/`, where
//! CI's cache keeps the other sources.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::process::{self, step};
use crate::wheels::WheelName;
use crate::{Context, Ctx, Error, Result, bail};

/// Where PyPI serves a version's description.
const API: &str = "https://pypi.org/pypi";

/// The start of the address of a project's page on PyPI, which a package's
/// download location is: the same whether its wheel was fetched now or
/// found among the sources, so that a build is the same on every run.
pub const PROJECT_PAGE: &str = "https://pypi.org/project/";

/// Where PyPI's files are served from: a file's address must start with it.
const FILES: &str = "https://files.pythonhosted.org/";

/// Where the fetched wheels are kept.
pub fn sources(ctx: &Ctx) -> PathBuf {
    ctx.target.join("ports/sources/pypi")
}

/// A file of a release, as PyPI's JSON API lists it.
#[derive(Debug, Deserialize)]
struct Listed {
    filename: String,
    url: String,
    packagetype: String,
    digests: Digests,
}

#[derive(Debug, Deserialize)]
struct Digests {
    sha256: String,
}

/// A release, as PyPI's JSON API gives it.
#[derive(Debug, Deserialize)]
struct Release {
    urls: Vec<Listed>,
}

/// A wheel of Python alone that the lock pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wheel {
    pub filename: String,
    pub url: String,
    pub sha256: String,
}

/// What a lock's hashes find among a release's files.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    /// A wheel for every line of Python 3 that the lock pins.
    Pure(Wheel),
    /// The lock pins wheels for particular systems and none of Python
    /// alone: the project has compiled code, and needs a recipe in
    /// `wheels/`.
    Compiled,
    /// The lock pins the release's source distribution alone: building it
    /// is the one thing ob does not do on its own.
    SdistOnly,
    /// The lock pins a wheel of Python alone for a later line of Python
    /// than the one asked for, and nothing compiled.
    LaterLine,
    /// No file of the release has a hash the lock holds.
    NotListed,
}

/// Whether the wheel `filename` runs on every system with Python 3.`minor`:
/// no ABI, no platform, and a Python tag of 3 or of a line up to `minor`.
fn is_pure(filename: &str, minor: u32) -> bool {
    let Ok(name) = WheelName::parse(filename) else {
        return false;
    };
    let line_ok = |tag: &str| {
        tag == "py3"
            || tag
                .strip_prefix("py3")
                .or_else(|| tag.strip_prefix("cp3"))
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|n| n <= minor)
    };
    name.abi == "none" && name.platform == "any" && name.python.split('.').any(line_ok)
}

/// Whether `filename` is safe to write into a folder of ob's and is the wheel
/// of `project` at `version`: PyPI's answer names the file, and curl writes
/// what the name says, so a name with a path in it, or one that is a
/// hidden file, or one of another project or version than the lock's, is
/// refused before anything is written.
fn check_filename(filename: &str, project: &str, version: &str) -> Result<()> {
    if filename.contains(['/', '\\']) || filename.starts_with('.') {
        bail!("PyPI lists a file named {filename:?} for {project} {version}; not using it");
    }
    let name = WheelName::parse(filename).map_err(Error::new)?;
    if super::lock::normalize(&name.distribution) != project || name.version != version {
        bail!(
            "PyPI lists {filename} for {project} {version}, which is the wheel of another \
             project or version; not using it"
        );
    }
    Ok(())
}

/// The file of the release `json` of `project` at `version` that the lock's
/// `hashes` pin, as a wheel of Python alone for Python 3.`minor` if there
/// is one.
///
/// # Errors
///
/// If `json` is not a release of PyPI's, or its file is not on PyPI's file
/// host or is not named as the wheel of that project and version.
pub fn choose(
    json: &str,
    project: &str,
    version: &str,
    hashes: &[String],
    minor: u32,
) -> Result<Choice> {
    let release: Release =
        serde_json::from_str(json).map_err(|err| Error::new(format!("PyPI's answer: {err}")))?;
    let locked: Vec<&Listed> =
        release.urls.iter().filter(|file| hashes.contains(&file.digests.sha256)).collect();
    if locked.is_empty() {
        return Ok(Choice::NotListed);
    }
    let mut pure: Vec<&Listed> = locked
        .iter()
        .copied()
        .filter(|file| file.packagetype == "bdist_wheel" && is_pure(&file.filename, minor))
        .collect();
    pure.sort_by(|a, b| a.filename.cmp(&b.filename));
    if let Some(file) = pure.first() {
        if !file.url.starts_with(FILES) {
            bail!("PyPI lists {} at {}, which is not on {FILES}", file.filename, file.url);
        }
        check_filename(&file.filename, project, version)?;
        return Ok(Choice::Pure(Wheel {
            filename: file.filename.clone(),
            url: file.url.clone(),
            sha256: file.digests.sha256.clone(),
        }));
    }
    let wheels: Vec<&&Listed> =
        locked.iter().filter(|file| file.packagetype == "bdist_wheel").collect();
    let compiled = wheels.iter().any(|file| !is_pure(&file.filename, u32::MAX));
    Ok(if compiled {
        Choice::Compiled
    } else if wheels.is_empty() {
        Choice::SdistOnly
    } else {
        Choice::LaterLine
    })
}

/// The SHA-256 of `bytes`, in lower case hexadecimal.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes).iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// A wheel kept in [`sources`] that one of `hashes` pins, with its bytes
/// checked against it again.
fn cached(ctx: &Ctx, hashes: &[String]) -> Result<Option<(PathBuf, String)>> {
    for hash in hashes {
        let folder = sources(ctx).join(hash);
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            let bytes = std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
            if sha256_hex(&bytes) == *hash && path.extension().is_some_and(|ext| ext == "whl") {
                return Ok(Some((path, hash.clone())));
            }
        }
    }
    Ok(None)
}

/// A wheel fetched, or what the lock's hashes found instead of one.
#[derive(Debug, PartialEq, Eq)]
pub enum Fetched {
    /// The wheel, and its SHA-256.
    Wheel { path: PathBuf, sha256: String },
    /// A reason there is no wheel of Python alone; never [`Choice::Pure`].
    Absent(Choice),
}

/// The wheel of Python alone that `hashes` pin of `name` at `version`, from
/// [`sources`] or, once, from PyPI; `port` names the port in messages.
///
/// # Errors
///
/// If PyPI cannot be asked, or serves bytes whose SHA-256 is not the pinned
/// one.
pub fn fetch(
    ctx: &Ctx,
    port: &str,
    name: &str,
    version: &str,
    hashes: &[String],
    minor: u32,
) -> Result<Fetched> {
    if let Some((path, sha256)) = cached(ctx, hashes)? {
        return Ok(Fetched::Wheel { path, sha256 });
    }
    let address = format!("{API}/{name}/{}/json", version.replace('+', "%2B"));
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD).arg(&address);
    let answer = process::output(ctx, &mut cmd).map_err(|err| {
        Error::new(format!("port {port}: asking PyPI for {name} {version}: {err}"))
    })?;
    let json = String::from_utf8_lossy(&answer.stdout);
    let wheel = match choose(&json, name, version, hashes, minor)? {
        Choice::Pure(wheel) => wheel,
        other => return Ok(Fetched::Absent(other)),
    };
    step(&format!("Fetching {} for port {port} from PyPI", wheel.filename));
    let folder = sources(ctx).join(&wheel.sha256);
    process::create_dir(&folder)?;
    let partial = folder.join(format!("{}.partial", wheel.filename));
    let mut cmd = Command::new("curl");
    cmd.args(process::CURL_DOWNLOAD).arg("-o").arg(&partial).arg(&wheel.url);
    process::run(ctx, &mut cmd)?;
    let bytes = std::fs::read(&partial).context(|| format!("reading {}", partial.display()))?;
    let sum = sha256_hex(&bytes);
    if sum != wheel.sha256 {
        let _ = std::fs::remove_file(&partial);
        bail!(
            "{} has SHA-256 {sum}, not the {} the lock pins; not using it",
            wheel.url,
            wheel.sha256
        );
    }
    let file = folder.join(&wheel.filename);
    std::fs::rename(&partial, &file).context(|| format!("moving it to {}", file.display()))?;
    Ok(Fetched::Wheel { path: file, sha256: wheel.sha256 })
}

/// The file's name in `path`.
pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PURE: &str = "11111111111111111111111111111111111111111111111111111111111111aa";
    const SDIST: &str = "22222222222222222222222222222222222222222222222222222222222222bb";
    const MANY: &str = "33333333333333333333333333333333333333333333333333333333333333cc";

    /// A release of PyPI's with a wheel of Python alone, a source
    /// distribution, a compiled wheel and a wheel for Python 3.14 alone.
    fn release() -> String {
        let file = |name: &str, kind: &str, sum: &str| {
            format!(
                r#"{{"filename": "{name}", "packagetype": "{kind}",
                   "url": "https://files.pythonhosted.org/packages/{name}",
                   "digests": {{"sha256": "{sum}", "md5": "x"}}, "yanked": false}}"#
            )
        };
        format!(
            r#"{{"info": {{}}, "urls": [{}, {}, {}, {}]}}"#,
            file("p-1.0-py3-none-any.whl", "bdist_wheel", PURE),
            file("p-1.0.tar.gz", "sdist", SDIST),
            file("p-1.0-cp312-cp312-manylinux_2_17_x86_64.whl", "bdist_wheel", MANY),
            file("p-1.0-py314-none-any.whl", "bdist_wheel", &"4".repeat(64)),
        )
    }

    fn hashes(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_wheel_of_python_alone_whose_hash_the_lock_holds_is_chosen() {
        let chosen = choose(&release(), "p", "1.0", &hashes(&[SDIST, PURE, MANY]), 12).unwrap();
        let Choice::Pure(wheel) = chosen else {
            panic!("{chosen:?}");
        };
        assert_eq!(wheel.filename, "p-1.0-py3-none-any.whl");
        assert_eq!(wheel.sha256, PURE);
    }

    #[test]
    fn a_lock_without_the_pure_wheel_says_what_it_pins_instead() {
        assert_eq!(
            choose(&release(), "p", "1.0", &hashes(&[SDIST, MANY]), 12).unwrap(),
            Choice::Compiled
        );
        assert_eq!(
            choose(&release(), "p", "1.0", &hashes(&[SDIST]), 12).unwrap(),
            Choice::SdistOnly
        );
        assert_eq!(
            choose(&release(), "p", "1.0", &hashes(&["5".repeat(64).as_str()]), 12).unwrap(),
            Choice::NotListed
        );
    }

    #[test]
    fn a_wheel_for_a_later_line_of_python_is_not_one_for_this_line() {
        let later = "4".repeat(64);
        assert_eq!(
            choose(&release(), "p", "1.0", std::slice::from_ref(&later), 12).unwrap(),
            Choice::LaterLine
        );
        assert!(matches!(choose(&release(), "p", "1.0", &[later], 14).unwrap(), Choice::Pure(_)));
    }

    #[test]
    fn what_makes_a_wheel_of_python_alone() {
        for name in ["a-1-py3-none-any.whl", "a-1-py2.py3-none-any.whl", "a-1-py312-none-any.whl"] {
            assert!(is_pure(name, 12), "{name}");
        }
        for name in [
            "a-1-py2-none-any.whl",
            "a-1-py313-none-any.whl",
            "a-1-cp312-cp312-linux_x86_64.whl",
            "a-1-py3-none-linux_x86_64.whl",
            "a-1-py3-abi3-any.whl",
            "a-1.tar.gz",
        ] {
            assert!(!is_pure(name, 12), "{name}");
        }
    }

    #[test]
    fn a_file_name_with_a_path_or_of_another_project_or_version_is_refused_before_a_write() {
        let with = |name: &str| release().replace("p-1.0-py3-none-any.whl", name);
        for name in [
            "../p-1.0-py3-none-any.whl",
            "a/p-1.0-py3-none-any.whl",
            "a\\\\p-1.0-py3-none-any.whl",
            ".p-1.0-py3-none-any.whl",
            "q-1.0-py3-none-any.whl",
            "p-2.0-py3-none-any.whl",
        ] {
            let err = choose(&with(name), "p", "1.0", &hashes(&[PURE]), 12).unwrap_err();
            assert!(err.to_string().contains("not using it"), "{name}: {err}");
        }
        // The name is the project's in any spelling PEP 503 equates.
        assert!(choose(&with("P-1.0-py3-none-any.whl"), "p", "1.0", &hashes(&[PURE]), 12).is_ok());
    }

    #[test]
    fn a_file_off_pypi_s_file_host_is_refused() {
        let json = release().replace("https://files.pythonhosted.org/", "https://example.org/");
        let err = choose(&json, "p", "1.0", &hashes(&[PURE]), 12).unwrap_err().to_string();
        assert!(err.contains("not on https://files.pythonhosted.org/"), "{err}");
        assert!(choose("[]", "p", "1.0", &[], 12).is_err());
    }

    #[test]
    fn a_fetched_wheel_is_found_again_by_its_hash_and_only_if_its_bytes_are_right() {
        let root = std::env::temp_dir().join(format!("ob-pypi-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let sum = sha256_hex(b"wheel");
        let folder = sources(&ctx).join(&sum);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a-1-py3-none-any.whl"), b"wheel").unwrap();
        let (path, found) = cached(&ctx, std::slice::from_ref(&sum)).unwrap().unwrap();
        assert_eq!((file_name(&path), found), ("a-1-py3-none-any.whl".to_string(), sum.clone()));
        std::fs::write(folder.join("a-1-py3-none-any.whl"), b"changed").unwrap();
        assert_eq!(cached(&ctx, &[sum]).unwrap(), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
