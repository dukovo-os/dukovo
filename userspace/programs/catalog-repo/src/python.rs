// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's Python packages (ADR 0916): the wheels `ob wheels`
//! builds (ADR 0915), listed by the targets role `python`, which the
//! top-level targets delegate to their own keys. A wheel is the target
//! `python/FILE.whl`, whose custom fields say its project, version, tags
//! and the versions of Python it takes ([`dkv::wheels`]); a package under
//! a license of the GPL's family publishes the sdist it was built from
//! beside it, as `python/sources/FILE`.
//!
//! The role is signed with the targets, by the same YubiKey: two
//! signatures, so two touches, as the keys ask for one each. Both are
//! made and checked before either file is written. A path once signed is
//! never signed again as other bytes, as a bundle's version is not, and a
//! wheel leaves the catalog only when `--remove` names it.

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
    /// targets are renewed, or when the root's targets keys are no longer
    /// those that signed it.
    pub renew: bool,
}

/// A wheel built again as other bytes than those the role lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebuilt {
    /// Its path among the targets.
    pub path: String,
    /// The SHA-256 of the bytes listed, in hex.
    pub signed_sha256: String,
    /// The SHA-256 of the bytes built, in hex.
    pub built_sha256: String,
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
            let what = if path.starts_with(wheels::SOURCES) {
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
            format!(
                "= {}: built again as other bytes; the signed wheel stays, as a path is never \
                 signed again as others",
                rebuilt.path
            )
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
        if !wheels::is_file_name(&file)
            || python.is_empty()
            || !python.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            return Err(named(format!("{file} of Python {python} cannot name a file")));
        }
        built.push(Built {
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

    /// What signing the wheels `wheels.json` in `wheels` lists, with the
    /// sdists in `sources` of those whose license asks for it, and taking
    /// out `remove` would change in the `python` role. With `renew`, the
    /// role is signed again though nothing changes, when there is one; so
    /// it is when the root's targets keys did not sign it.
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
    ) -> Result<Python, String> {
        let old = self.python()?;
        let listed = old.as_ref().map_or_default(|p| p.signed.signed.targets.clone());
        let mut changes =
            Python { after: old.as_ref().map_or(0, |p| p.signed.version), ..Python::default() };
        let mut consider = |path: String, info: Value, file: PathBuf| match listed.get(&path) {
            Some(old)
                if sha256_of(&old.hashes)
                    == info["hashes"]["sha256"].as_str().unwrap_or_default()
                    && info["length"] == old.length => {}
            Some(old) => changes.rebuilt.push(Rebuilt {
                signed_sha256: sha256_of(&old.hashes),
                built_sha256: info["hashes"]["sha256"].as_str().unwrap_or_default().into(),
                path,
            }),
            None => {
                changes.files.insert(path.clone(), file);
                changes.added.insert(path, info);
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
            }
        }
        for path in remove {
            if !listed.contains_key(path) {
                return Err(format!("{path} is not listed"));
            }
            changes.removed.push(path.clone());
        }
        changes.removed.sort();
        // An sdist stays while a wheel built from it does.
        for path in changes.removed.iter().filter(|p| p.starts_with(wheels::SOURCES)) {
            let of = |custom: Option<&Value>| {
                custom.map(|c| (c["project"].clone(), c["version"].clone()))
            };
            let source = of(listed[path].custom.as_ref());
            let kept = listed.iter().find(|(other, target)| {
                !other.starts_with(wheels::SOURCES)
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
            changes.renew = renew || unsigned;
        }
        Ok(changes)
    }

    /// The role's next `signed` part, with `changes`, after `old`, to be
    /// signed with the targets.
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
        Ok(repo::targets(version, &repo::expires_in(days), &listed))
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
        std::fs::write(dir.join(LIST), r#"{"wheels": [{"file": "../x.whl", "python": "3.12"}]}"#)
            .unwrap();
        assert!(read_built(&dir).is_err());
        std::fs::write(dir.join(LIST), r#"{"wheels": [{"file": "x.whl", "python": ".."}]}"#)
            .unwrap();
        assert!(read_built(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
