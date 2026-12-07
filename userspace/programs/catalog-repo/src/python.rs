// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's Python packages (ADR 0916): the wheels `ob wheels`
//! builds (ADR 0915), listed by the targets role `python`, which the
//! top-level targets delegate to their own keys. A wheel is the target
//! `python/FILE.whl`, whose custom fields say its project, version, tags
//! and the versions of Python it takes ([`dkv::wheels`]); a package under
//! a license of the GPL's family publishes the sdist it was built from
//! beside it, as `python/sources/FILE`, and the patches Dukovo applies to
//! it, when it does, as the one file `python/sources/STEM.dukovo-patches.tar`
//! (ADR 0934): the sdist alone is not the wheel's Corresponding Source.
//!
//! The role is signed with the targets, by the same YubiKey in one call:
//! one PIN, and two touches, as the keys ask for one each signature. Both
//! are made and checked before either file is written. It is signed good
//! for twice as long as the targets, and again with any batch whose
//! targets would outlive it, so that it never runs out first. A path once
//! signed is never signed again as other bytes, as a bundle's version is
//! not; a wheel leaves the catalog only when `--remove` names it, and the
//! paths taken out are kept in [`REMOVED`], never to be signed again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dkv::wheels::{self, Wheel, WheelName};
use serde_json::{Value, json};
use tuf::metadata::{Root, Signed, Targets};
use tuf::repo;

use crate::{Loaded, Repo, read, sha256_of, sha256_of_data};

/// The role.
pub const ROLE: &str = wheels::ROLE;

/// The file in `out/wheels/` that lists what `ob wheels` built.
pub const LIST: &str = "wheels.json";

/// The file in `metadata/` that keeps each path the role has had taken
/// out, with the SHA-256 it was signed as: none is signed again, so that
/// a path the server and every cache keep as immutable never changes
/// bytes.
pub const REMOVED: &str = "python-removed.json";

/// How many times the targets' days the role is signed good for.
pub const LIFETIMES: i64 = 2;

/// The days the role is signed good for when the targets are signed for
/// `targets_days`.
#[must_use]
pub fn days(targets_days: i64) -> i64 {
    targets_days.saturating_mul(LIFETIMES)
}

/// What a batch changes in the `python` role.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Python {
    /// The role's version the batch follows: 0 for none.
    pub after: u64,
    /// Paths added, with what they list: length, hashes and custom fields.
    pub added: BTreeMap<String, Value>,
    /// Where the bytes of each added path are read from.
    pub files: BTreeMap<String, PathBuf>,
    /// Paths taken out.
    pub removed: Vec<String>,
    /// Wheels built again as other bytes than those the role lists. They
    /// sign nothing: a path, once signed, is never signed again as
    /// something else.
    pub rebuilt: Vec<Rebuilt>,
    /// Whether the role is signed again with what it lists: when the
    /// targets are renewed, when the root's targets keys are no longer
    /// those that signed it, or when it would run out before the targets
    /// signed with it, or within [`crate::WARN_DAYS`].
    pub renew: bool,
}

/// A wheel built again as other bytes than those the role lists, or a
/// path built again that was taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebuilt {
    /// Its path among the targets.
    pub path: String,
    /// The SHA-256 of the bytes signed, in hex.
    pub signed_sha256: String,
    /// The SHA-256 of the bytes built, in hex.
    pub built_sha256: String,
    /// Whether the path was taken out of the role, and so is not signed
    /// again, whatever its bytes.
    pub taken_out: bool,
}

impl Python {
    /// Whether the batch signs the role.
    #[must_use]
    pub fn signs(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty() || self.renew
    }

    /// One line for each change.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (path, info) in &self.added {
            let custom = &info["custom"];
            let (project, version) = (
                custom["project"].as_str().unwrap_or("?"),
                custom["version"].as_str().unwrap_or("?"),
            );
            let what = if path.ends_with(wheels::PATCHES_SUFFIX) {
                format!("Dukovo's patches to the sdist of {project} {version}")
            } else if path.starts_with(wheels::SOURCES) {
                format!("sdist of {project} {version}")
            } else {
                let python = custom["requires_python"]
                    .as_str()
                    .map_or_else(String::new, |requires| format!(", Python {requires}"));
                format!("{project} {version}{python}")
            };
            lines.push(format!("+ {path} ({what}, {} bytes)", info["length"]));
        }
        lines.extend(self.removed.iter().map(|path| format!("- {path}")));
        lines.extend(self.rebuilt.iter().map(|rebuilt| {
            if rebuilt.taken_out {
                format!(
                    "= {}: taken out of the catalog before, so it is not signed again: give it \
                     a new version",
                    rebuilt.path
                )
            } else {
                format!(
                    "= {}: built again as other bytes; the signed wheel stays, as a path is \
                     never signed again as others",
                    rebuilt.path
                )
            }
        }));
        if self.renew && self.added.is_empty() && self.removed.is_empty() {
            lines.push(format!("~ {ROLE}.json signed again as it is"));
        }
        lines
    }
}

/// A wheel `ob wheels` built, as `wheels.json` lists it.
struct Built {
    file: String,
    path: PathBuf,
    sha256: String,
    size: u64,
    project: String,
    version: String,
    license: String,
    sdist: String,
    sdist_sha256: String,
    /// The file of Dukovo's patches to the sdist and its SHA-256, when the
    /// wheel has some and its license is of the GPL's family.
    patches: Option<(String, String)>,
}

/// The wheels `wheels.json` in `dir` lists, each in `dir/LINE/`; none when
/// there is no such file, as before `ob wheels` has run.
fn read_built(dir: &Path) -> Result<Vec<Built>, String> {
    let list = dir.join(LIST);
    let text = match std::fs::read(&list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", list.display())),
    };
    let named = |e: String| format!("{}: {e}", list.display());
    let value: Value = serde_json::from_slice(&text).map_err(|e| named(e.to_string()))?;
    let entries = value["wheels"].as_array().ok_or_else(|| named("it lists no wheels".into()))?;
    let mut built = Vec::new();
    for entry in entries {
        let text = |key: &str| {
            entry[key]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| named(format!("a wheel has no {key}")))
        };
        let (file, python) = (text("file")?, text("python")?);
        if !wheels::is_file_name(&file) || !is_python_line(&python) {
            return Err(named(format!("{file} of Python {python} cannot name a file")));
        }
        let optional = |key: &str| entry[key].as_str().map(str::to_string);
        let patches = match (optional("patches"), optional("patches_sha256")) {
            (Some(name), Some(sha256)) => Some((name, sha256)),
            (None, None) => None,
            _ => return Err(named(format!("{file} has only one of patches and patches_sha256"))),
        };
        built.push(Built {
            patches,
            path: dir.join(&python).join(&file),
            sha256: text("sha256")?,
            size: entry["size"].as_u64().ok_or_else(|| named(format!("{file} has no size")))?,
            project: text("project")?,
            version: text("version")?,
            license: text("license")?,
            sdist: text("sdist")?,
            sdist_sha256: text("sdist_sha256")?,
            file,
        });
    }
    Ok(built)
}

/// Whether `line` is a line of Python as `ob wheels` names its folders:
/// numbers with a dot between each, such as `3.12`.
fn is_python_line(line: &str) -> bool {
    line.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// A wheel's target, `python/FILE.whl`, and what the role lists for it,
/// read from the wheel's own bytes `data` and checked against what
/// `wheels.json` says of it and against what every computer checks.
fn wheel_target(data: &[u8], built: &Built) -> Result<(String, Value), String> {
    let path = format!("{}{}", wheels::PREFIX, built.file);
    let sha256 = sha256_of_data(data);
    if sha256 != built.sha256 || data.len() as u64 != built.size {
        return Err(format!(
            "{}: not the bytes {LIST} lists for it: run `./ob wheels` again",
            built.path.display()
        ));
    }
    let name = WheelName::parse(&built.file)?;
    let metadata = wheels::metadata(data).map_err(|e| format!("{}: {e}", built.file))?;
    if wheels::normalize(&metadata.name) != name.project()
        || wheels::normalize(&built.project) != name.project()
    {
        return Err(format!(
            "{}: its METADATA names {}, and {LIST} {}",
            built.file, metadata.name, built.project
        ));
    }
    if metadata.version != built.version || metadata.version.replace('-', "_") != name.version {
        return Err(format!(
            "{}: its METADATA says version {}, and {LIST} {}",
            built.file, metadata.version, built.version
        ));
    }
    let mut info = repo::file_info(data);
    info["custom"] = wheels::custom(&name, &metadata.version, metadata.requires_python.as_deref());
    Wheel::of(&path, Some(&info["custom"]), Some(&sha256))?;
    Ok((path, info))
}

/// The target of the sdist `built` was built from, `python/sources/FILE`,
/// what the role lists for it, and its file in `sources`, where `ob
/// wheels` fetched it.
fn source_target(sources: &Path, built: &Built) -> Result<(String, Value, PathBuf), String> {
    let name = built.sdist.rsplit('/').next().unwrap_or_default();
    if !wheels::is_file_name(name) {
        return Err(format!("{}: its sdist's address names no file", built.file));
    }
    let file = sources.join(name);
    let data = std::fs::read(&file)
        .map_err(|e| format!("{}: {e} (`./ob wheels` fetches it)", file.display()))?;
    if sha256_of_data(&data) != built.sdist_sha256 {
        return Err(format!("{}: not the sdist its recipe pins", file.display()));
    }
    let path = format!("{}{name}", wheels::SOURCES);
    let mut info = repo::file_info(&data);
    info["custom"] =
        json!({ "project": wheels::normalize(&built.project), "version": built.version });
    Ok((path, info, file))
}

/// The target of the patches `built` was built with, `python/sources/FILE`,
/// what the role lists for it, and its file in `sources`, where `ob wheels`
/// wrote it; none when there are none. It is the sdist's custom, and so is
/// kept and taken out as the sdist is.
fn patches_target(
    sources: &Path,
    built: &Built,
) -> Result<Option<(String, Value, PathBuf)>, String> {
    let Some((name, sha256)) = &built.patches else {
        return Ok(None);
    };
    let sdist = built.sdist.rsplit('/').next().unwrap_or_default();
    let stem = sdist.split_once(".tar").map_or(sdist, |(stem, _)| stem);
    let stem = stem.strip_suffix(".zip").unwrap_or(stem);
    if !wheels::is_file_name(name)
        || !name.ends_with(wheels::PATCHES_SUFFIX)
        || !name.starts_with(stem)
    {
        return Err(format!("{}: {name:?} is not the name of its sdist's patches", built.file));
    }
    let file = sources.join(name);
    let data = std::fs::read(&file)
        .map_err(|e| format!("{}: {e} (`./ob wheels` writes it)", file.display()))?;
    if sha256_of_data(&data) != *sha256 {
        return Err(format!(
            "{}: not the patches {LIST} lists for {}: run `./ob wheels` again",
            file.display(),
            built.file
        ));
    }
    let mut info = repo::file_info(&data);
    info["custom"] =
        json!({ "project": wheels::normalize(&built.project), "version": built.version });
    Ok(Some((format!("{}{name}", wheels::SOURCES), info, file)))
}

/// The targets of the role in `bytes`, as their JSON, to sign again with
/// changes.
fn listed_json(bytes: &[u8]) -> Result<BTreeMap<String, Value>, String> {
    let file: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    serde_json::from_value(file["signed"]["targets"].clone()).map_err(|e| e.to_string())
}

/// Checks each target of the role as a computer does: a wheel's custom
/// fields say what its name does, an sdist is under `python/sources/`.
///
/// # Errors
///
/// Names the first target that does not hold.
pub fn check_role(role: &Targets) -> Result<usize, String> {
    let mut wheels = 0;
    for (path, target) in &role.targets {
        let sha256 = sha256_of(&target.hashes);
        if Wheel::of(path, target.custom.as_ref(), Some(&sha256))?.is_some() {
            wheels += 1;
        }
    }
    Ok(wheels)
}

/// The delegation of the role in the targets: to the keys the root gives
/// the targets, as many as it asks of them, for [`wheels::PATHS`] alone.
pub(crate) fn delegation(root: &Root) -> Result<(Value, Value), String> {
    let targets = root.roles.get("targets").ok_or("the root names no targets keys")?;
    let mut keys = serde_json::Map::new();
    for id in &targets.keyids {
        let key = root.keys.get(id).ok_or(format!("the root lists no key {id}"))?;
        keys.insert(id.clone(), serde_json::to_value(key).map_err(|e| e.to_string())?);
    }
    let role = json!({
        "name": ROLE,
        "keyids": targets.keyids,
        "threshold": targets.threshold,
        "paths": wheels::PATHS,
        "terminating": true,
    });
    Ok((Value::Object(keys), role))
}

impl Repo {
    /// The `python` role, if one has been signed.
    ///
    /// # Errors
    ///
    /// If it cannot be read or is not targets metadata.
    pub fn python(&self) -> Result<Option<Loaded<Targets>>, String> {
        read(&self.metadata(&format!("{ROLE}.json")))
    }

    /// The paths the role has had taken out, each with the SHA-256 it was
    /// signed as ([`REMOVED`]); none before any was.
    ///
    /// # Errors
    ///
    /// If the file cannot be read or is not such a map.
    pub fn python_removed(&self) -> Result<BTreeMap<String, String>, String> {
        let file = self.metadata(REMOVED);
        match std::fs::read(&file) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    /// Adds the paths `changes` takes out of the role `old` to [`REMOVED`],
    /// each with the SHA-256 `old` lists for it.
    pub(crate) fn record_python_removed(
        &self,
        changes: &Python,
        old: Option<&Loaded<Targets>>,
    ) -> Result<(), String> {
        if changes.removed.is_empty() {
            return Ok(());
        }
        let listed = old.map_or_default(|old| old.signed.signed.targets.clone());
        let mut removed = self.python_removed()?;
        for path in &changes.removed {
            let target = listed.get(path).ok_or(format!("{path} is not listed"))?;
            removed.insert(path.clone(), sha256_of(&target.hashes));
        }
        let mut bytes = serde_json::to_vec_pretty(&removed).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        crate::write(&self.metadata(REMOVED), &bytes)
    }

    /// What signing the wheels `wheels.json` in `wheels` lists, with the
    /// sdists in `sources` of those whose license asks for it, and taking
    /// out `remove` would change in the `python` role, with targets signed
    /// for `days`. A path the role took out before is not signed again. With
    /// `renew`, the role is signed again though nothing changes, when there
    /// is one; so it is when the root's targets keys did not sign it, and
    /// when it would run out before the targets signed with it would, or
    /// within [`crate::WARN_DAYS`].
    ///
    /// # Errors
    ///
    /// If a wheel is not the bytes `wheels.json` lists, its name, its
    /// `METADATA` and the list disagree, an sdist asked for is missing or
    /// not the one pinned, or a path to take out is not listed, or is an
    /// sdist that a wheel kept still needs.
    pub fn python_changes(
        &self,
        wheels: Option<&Path>,
        sources: Option<&Path>,
        remove: &[String],
        renew: bool,
        days: i64,
    ) -> Result<Python, String> {
        let old = self.python()?;
        let listed = old.as_ref().map_or_default(|p| p.signed.signed.targets.clone());
        let taken_out = self.python_removed()?;
        let mut changes =
            Python { after: old.as_ref().map_or(0, |p| p.signed.version), ..Python::default() };
        let mut consider = |path: String, info: Value, file: PathBuf| {
            let built = info["hashes"]["sha256"].as_str().unwrap_or_default().to_string();
            match (listed.get(&path), taken_out.get(&path)) {
                (Some(old), _)
                    if sha256_of(&old.hashes) == built && info["length"] == old.length => {}
                (Some(old), _) => changes.rebuilt.push(Rebuilt {
                    signed_sha256: sha256_of(&old.hashes),
                    built_sha256: built,
                    path,
                    taken_out: false,
                }),
                (None, Some(signed)) => changes.rebuilt.push(Rebuilt {
                    signed_sha256: signed.clone(),
                    built_sha256: built,
                    path,
                    taken_out: true,
                }),
                (None, None) => {
                    changes.files.insert(path.clone(), file);
                    changes.added.insert(path, info);
                }
            }
        };
        for built in wheels.map(read_built).transpose()?.unwrap_or_default() {
            let data =
                std::fs::read(&built.path).map_err(|e| format!("{}: {e}", built.path.display()))?;
            let (path, info) = wheel_target(&data, &built)?;
            consider(path, info, built.path.clone());
            if wheels::copyleft(&built.license) {
                let sources = sources.ok_or(format!(
                    "{}: its license, {}, asks that its sdist be published beside it: give \
                     --sources DIR",
                    built.file, built.license
                ))?;
                let (path, info, file) = source_target(sources, &built)?;
                consider(path, info, file);
                if let Some((path, info, file)) = patches_target(sources, &built)? {
                    consider(path, info, file);
                }
            }
        }
        for path in remove {
            if !listed.contains_key(path) {
                return Err(format!("{path} is not listed"));
            }
            changes.removed.push(path.clone());
        }
        changes.removed.sort();
        // An sdist stays while a wheel built from it does, and with its
        // patches, which are its sdist's custom: each leaves with the rest.
        for path in changes.removed.iter().filter(|p| p.starts_with(wheels::SOURCES)) {
            let of = |custom: Option<&Value>| {
                custom.map(|c| (c["project"].clone(), c["version"].clone()))
            };
            let source = of(listed[path].custom.as_ref());
            let kept = listed.iter().find(|(other, target)| {
                *other != path
                    && !changes.removed.contains(other)
                    && of(target.custom.as_ref()) == source
            });
            if let Some((wheel, _)) = kept {
                return Err(format!("{path} is the source of {wheel}, which stays: take both out"));
            }
        }
        if let Some(old) = &old {
            let root = self.root()?.ok_or("there is no root yet")?;
            let unsigned = old.signed.verified_by(&root.signed.signed, "targets").is_err();
            // Signed again before it would run out while the targets hold,
            // which would take the whole catalog down with it.
            let now = tuf::time::now();
            let until = now.saturating_add(days.max(crate::WARN_DAYS).saturating_mul(86_400));
            changes.renew = renew || unsigned || old.signed.expires < until;
        }
        Ok(changes)
    }

    /// The role's next `signed` part, with `changes`, after `old`, to be
    /// signed with targets good for `days`.
    pub(crate) fn next_python(
        changes: &Python,
        old: Option<&Loaded<Targets>>,
        days: i64,
    ) -> Result<Value, String> {
        let version = old.map_or(1, |old| old.signed.version + 1);
        let mut listed = match old {
            Some(old) => listed_json(&old.bytes)?,
            None => BTreeMap::new(),
        };
        for path in &changes.removed {
            listed.remove(path);
        }
        listed.extend(changes.added.clone());
        Ok(repo::targets(version, &repo::expires_in(self::days(days)), &listed))
    }

    /// Checks `bytes`, the role signed anew, against `targets`, the targets
    /// signed with it.
    pub(crate) fn check_python(bytes: &[u8], targets: &Targets) -> Result<(), String> {
        let new = Signed::<Targets>::parse(bytes).map_err(|e| e.to_string())?;
        new.verified_by(targets, ROLE).map_err(|e| format!("{ROLE}.json: {e}"))?;
        check_role(&new.signed).map(|_| ())
    }

    /// Puts the bytes of each path `changes` adds in `store`, checked
    /// against what it lists.
    pub(crate) fn store_python(changes: &Python, store: &Path) -> Result<(), String> {
        for (path, file) in &changes.files {
            let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let listed = &changes.added[path];
            let info = repo::file_info(&data);
            if listed["length"] != info["length"] || listed["hashes"] != info["hashes"] {
                return Err(format!(
                    "{}: other bytes than those listed for {path}: list the changes again",
                    file.display()
                ));
            }
            crate::write(&store.join(path), &data)?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A wheel of `project` `version` for any Python, whose `METADATA`
    /// says it takes `requires`, in `dir/3.12/`, listed in `dir/wheels.json`
    /// with the others there, under `license`. Its content is `content`.
    pub(crate) fn wheel(
        dir: &Path,
        project: &str,
        version: &str,
        license: &str,
        content: &[u8],
    ) -> PathBuf {
        let file = format!("{project}-{version}-py3-none-any.whl");
        let mut zip = dkv::zip::Writer::new(Vec::new());
        let metadata = format!(
            "Metadata-Version: 2.1\nName: {project}\nVersion: {version}\nRequires-Python: >=3.9\n"
        );
        let info = format!("{project}-{version}.dist-info/METADATA");
        for (path, data) in
            [(format!("{project}/__init__.py"), content), (info, metadata.as_bytes())]
        {
            zip.add(&dkv::zip::Input { path: &path, executable: false, data }).unwrap();
        }
        let data = zip.finish().unwrap();
        let path = dir.join("3.12").join(&file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &data).unwrap();
        let sdist = format!("{project}-{version}.tar.gz");
        let sdist_data = format!("the source of {project} {version}");
        std::fs::create_dir_all(dir.join("sources")).unwrap();
        std::fs::write(dir.join("sources").join(&sdist), &sdist_data).unwrap();
        let list = dir.join(LIST);
        let mut index: Value = std::fs::read(&list)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_else(|| json!({ "wheels": [] }));
        let wheels = index["wheels"].as_array_mut().unwrap();
        wheels.retain(|entry| entry["file"] != file.as_str());
        wheels.push(json!({
            "file": file,
            "sha256": sha256_of_data(&data),
            "size": data.len(),
            "project": project,
            "version": version,
            "python": "3.12",
            "license": license,
            "sdist": format!("https://files.pythonhosted.org/packages/{sdist}"),
            "sdist_sha256": sha256_of_data(sdist_data.as_bytes()),
        }));
        std::fs::write(&list, serde_json::to_vec_pretty(&index).unwrap()).unwrap();
        path
    }

    /// Lists in `dir/wheels.json` that the wheel of `project` `version` is
    /// built with patches, whose file `data` is in `dir/sources/`, named as
    /// `ob wheels` names it; its path.
    pub(crate) fn patches(dir: &Path, project: &str, version: &str, data: &[u8]) -> PathBuf {
        let name = format!("{project}-{version}{}", wheels::PATCHES_SUFFIX);
        let path = dir.join("sources").join(&name);
        std::fs::write(&path, data).unwrap();
        let list = dir.join(LIST);
        let mut index: Value = serde_json::from_slice(&std::fs::read(&list).unwrap()).unwrap();
        for entry in index["wheels"].as_array_mut().unwrap() {
            if entry["project"] == project && entry["version"] == version {
                entry["patches"] = name.clone().into();
                entry["patches_sha256"] = sha256_of_data(data).into();
            }
        }
        std::fs::write(&list, serde_json::to_vec_pretty(&index).unwrap()).unwrap();
        path
    }

    #[test]
    fn the_patches_of_a_wheel_are_a_target_beside_its_sdist_and_checked_as_listed() {
        let dir = std::env::temp_dir().join(format!("catalog-repo-patches-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        wheel(&dir, "psycopg-c", "3.3.4", "LGPL-3.0-only", b"a");
        // A wheel that lists none has none.
        let built = read_built(&dir).unwrap();
        assert!(patches_target(&dir.join("sources"), &built[0]).unwrap().is_none());
        let file = patches(&dir, "psycopg-c", "3.3.4", b"the patches");
        let built = read_built(&dir).unwrap();
        let (path, info, found) = patches_target(&dir.join("sources"), &built[0]).unwrap().unwrap();
        assert_eq!(path, "python/sources/psycopg-c-3.3.4.dukovo-patches.tar");
        assert_eq!(found, file);
        assert_eq!(info["custom"], json!({ "project": "psycopg-c", "version": "3.3.4" }));
        wheels::Wheel::of(&path, Some(&info["custom"]), None).unwrap();
        // Other bytes than those listed, and a missing file, are refused.
        std::fs::write(&file, "changed").unwrap();
        let err = patches_target(&dir.join("sources"), &built[0]).unwrap_err();
        assert!(err.contains("run `./ob wheels` again"), "{err}");
        std::fs::remove_file(&file).unwrap();
        assert!(patches_target(&dir.join("sources"), &built[0]).unwrap_err().contains("writes it"));
        // A name that is not its sdist's patches is refused, as is half a pair.
        let mut other = read_built(&dir).unwrap().remove(0);
        other.patches = Some(("evil.dukovo-patches.tar".into(), "ab".into()));
        assert!(patches_target(&dir.join("sources"), &other).unwrap_err().contains("not the name"));
        other.patches = Some(("psycopg-c-3.3.4.tar".into(), "ab".into()));
        assert!(patches_target(&dir.join("sources"), &other).is_err());
        let text = std::fs::read_to_string(dir.join(LIST)).unwrap();
        std::fs::write(dir.join(LIST), text.replace("\"patches_sha256\"", "\"patches_sha\""))
            .unwrap();
        assert!(read_built(&dir).err().unwrap().contains("only one of"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wheels_target_is_read_from_its_bytes_and_checked_against_the_list() {
        let dir = std::env::temp_dir().join(format!("catalog-repo-wheel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = wheel(&dir, "markupsafe", "3.0.4", "BSD-3-Clause", b"a");
        let built = read_built(&dir).unwrap();
        let data = std::fs::read(&file).unwrap();
        let (path, info) = wheel_target(&data, &built[0]).unwrap();
        assert_eq!(path, "python/markupsafe-3.0.4-py3-none-any.whl");
        assert_eq!(
            info["custom"],
            json!({
                "project": "markupsafe", "version": "3.0.4", "tags": ["py3-none-any"],
                "requires_python": ">=3.9"
            })
        );
        // Other bytes than those listed are refused, as is a list that
        // names another project or version.
        assert!(wheel_target(b"other", &built[0]).unwrap_err().contains("run `./ob wheels`"));
        let mut other = read_built(&dir).unwrap().remove(0);
        other.project = "jinja2".into();
        assert!(wheel_target(&data, &other).unwrap_err().contains("METADATA names"));
        let mut other = read_built(&dir).unwrap().remove(0);
        other.version = "3.0.5".into();
        assert!(wheel_target(&data, &other).unwrap_err().contains("version"));
        let (path, info, _) = source_target(&dir.join("sources"), &built[0]).unwrap();
        assert_eq!(path, "python/sources/markupsafe-3.0.4.tar.gz");
        assert_eq!(info["custom"], json!({ "project": "markupsafe", "version": "3.0.4" }));
        std::fs::write(dir.join("sources/markupsafe-3.0.4.tar.gz"), "changed").unwrap();
        assert!(source_target(&dir.join("sources"), &built[0]).unwrap_err().contains("pins"));
        // No list is no wheels; a list that names a file outside is refused.
        assert!(read_built(&dir.join("none")).unwrap().is_empty());
        // Each entry has every field, so that only the one changed is wrong.
        let listed: Value =
            serde_json::from_slice(&std::fs::read(dir.join(LIST)).unwrap()).unwrap();
        let entry = listed["wheels"][0].clone();
        let with = |key: &str, value: &str| {
            let mut entry = entry.clone();
            entry[key] = value.into();
            std::fs::write(dir.join(LIST), json!({ "wheels": [entry] }).to_string()).unwrap();
            read_built(&dir)
        };
        assert!(with("python", "3.13").is_ok());
        assert!(with("file", "../markupsafe-3.0.4-py3-none-any.whl").is_err());
        for line in ["..", ".", "", "3.", ".12", "3..12", "3.12/..", "3.1a"] {
            let err = with("python", line).err().unwrap_or_else(|| panic!("{line:?} is taken"));
            assert!(err.contains("cannot name a file"), "{line:?}: {err}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
