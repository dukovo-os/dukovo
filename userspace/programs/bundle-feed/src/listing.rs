// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a TUF repository's targets say of the bundles it lists, the same
//! for a catalog (ADR 0381) and for a bundle's own feed (ADR 0390): each a
//! target `bundles/ID-VERSION.dkv` whose `custom` names its ID, version and
//! commands, and its withdrawal once it has one (ADR 0593). bundled(8)
//! reads these fields in `systools`, `bundles/catalogs.rs`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_json::{Value, json};
use tuf::metadata::{Hashes, TargetFile};
use tuf::repo;

/// The extension of the file beside a bundle packed as a version's next
/// build that says why it was built again: `ID-15.2.0_2.reason` beside
/// `ID-15.2.0_2.dkv`. Its one line is signed into the target's
/// `custom.rebuild.reason` (ADR 0595).
pub const REASON_EXTENSION: &str = "reason";

/// The kinds of withdrawal, the lesser first.
pub const WITHDRAWAL_KINDS: [&str; 2] = ["broken", "malicious"];

/// The most bytes a withdrawal's or a rebuild's reason may have.
pub const REASON_MAX: usize = 200;

/// `reason` without the space around it, when it is one line of at most
/// [`REASON_MAX`] bytes; `why` says what an empty one should have said.
///
/// # Errors
///
/// If it is empty, has control characters or is longer.
pub fn checked_reason<'a>(reason: &'a str, why: &str) -> Result<&'a str, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(format!("the reason is empty: say why {why}"));
    }
    if reason.chars().any(char::is_control) {
        return Err("the reason has control characters: give it as one line of text".into());
    }
    if reason.len() > REASON_MAX {
        return Err(format!("the reason is {} bytes; at most {REASON_MAX} are kept", reason.len()));
    }
    Ok(reason)
}

/// The SHA-256 among `hashes`, in hexadecimal: empty when there is none.
#[must_use]
pub fn sha256_of(hashes: &Hashes) -> String {
    hashes
        .0
        .iter()
        .find(|(algorithm, _)| algorithm == "sha256")
        .map_or_else(String::new, |(_, hex)| hex.clone())
}

/// A bundle's target: its path, `bundles/ID-VERSION.dkv`, and what
/// targets lists for it: length, SHA-256, and its ID and version. A
/// bundle with a line is listed by its full ID, `ID@LINE`, so that its
/// updates stay in its line (ADR 0387). A `verified` bundle is one whose
/// ID's publisher the catalog vouches for: its custom fields say
/// `"owner": "verified"` (ADR 0592).
///
/// # Errors
///
/// If `data` is not a bundle with an ID and version.
pub fn bundle_target(data: &[u8], verified: bool) -> Result<(String, Value), String> {
    let manifest = read_manifest(data)?;
    let field = |name: &str| {
        manifest[name].as_str().map(str::to_string).ok_or(format!("manifest.json has no {name}"))
    };
    let (id, version) = (field("id")?, field("version")?);
    let safe = |text: &str| {
        !text.is_empty()
            && !text.starts_with('.')
            && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+~".contains(&b))
    };
    if !safe(&id) || !safe(&version) {
        return Err(format!("{id} {version} cannot name a file"));
    }
    let mut info = repo::file_info(data);
    let full = match manifest["line"].as_str() {
        Some(line) if safe(line) => format!("{id}@{line}"),
        Some(line) => return Err(format!("{id} {version}: line {line} cannot name a bundle")),
        None => id.clone(),
    };
    let mut custom = json!({ "id": full, "version": version });
    if let Ok(name) = field("name") {
        custom["name"] = name.into();
    }
    if verified {
        custom["owner"] = "verified".into();
    }
    let commands = commands_of(&manifest);
    if !commands.is_empty() {
        custom["commands"] = json!(commands);
    }
    info["custom"] = custom;
    Ok((format!("bundles/{id}-{version}.{}", dkv::EXTENSION), info))
}

/// The names of the commands a bundle's `manifest` lists, sorted, each
/// once.
#[must_use]
pub fn commands_of(manifest: &Value) -> Vec<String> {
    let mut names: Vec<String> = manifest["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| command["name"].as_str().map(str::to_string))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// How a word belongs to a bundle: its short name, or a command of it.
/// The short name comes first, so that it is the one said when a bundle
/// has the word both ways.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Belongs {
    ShortName,
    Command,
}

/// Checks that each word of the targets in `listed` names one bundle (ADR
/// 0931). A target's words are its short name, the last label of its
/// `custom.id` without `@LINE`, and its commands. Lines of one base ID
/// share their words.
///
/// # Errors
///
/// If a word belongs to two base IDs: the error names the first such word
/// and both bundles, in order.
pub fn check_words(listed: &BTreeMap<String, Value>) -> Result<(), String> {
    let mut words: BTreeMap<&str, BTreeMap<&str, Belongs>> = BTreeMap::new();
    for target in listed.values() {
        let Some(id) = target["custom"]["id"].as_str() else { continue };
        let base = id.split('@').next().unwrap_or(id);
        let short = base.rsplit('.').next().unwrap_or(base);
        let commands = target["custom"]["commands"].as_array().into_iter().flatten();
        let own = std::iter::once((short, Belongs::ShortName))
            .chain(commands.filter_map(Value::as_str).map(|c| (c, Belongs::Command)));
        for (word, kind) in own {
            let held = words.entry(word).or_default().entry(base).or_insert(kind);
            *held = (*held).min(kind);
        }
    }
    for (word, owners) in &words {
        let mut owners = owners.iter();
        if let (Some(first), Some(second)) = (owners.next(), owners.next()) {
            let say = |(base, how): (&&str, &Belongs)| match how {
                Belongs::ShortName => format!("{base}'s short name"),
                Belongs::Command => format!("a command of {base}"),
            };
            return Err(format!(
                "`{word}` is {} and {}: a word of the catalog names one bundle",
                say(first),
                say(second)
            ));
        }
    }
    Ok(())
}

/// The manifest of the bundle `data`, as the JSON it is.
///
/// # Errors
///
/// If `data` is not a bundle, or its manifest is not JSON.
pub fn read_manifest(data: &[u8]) -> Result<Value, String> {
    let archive = dkv::zip::Archive::read(data)?;
    let entry = archive.file(dkv::MANIFEST).ok_or("no manifest.json")?;
    serde_json::from_slice(&archive.read_small(entry, 1 << 20)?)
        .map_err(|e| format!("manifest.json: {e}"))
}

/// The newest build the targets list of a version: its path, version,
/// build number and target.
pub struct Build<'a> {
    /// Its path among the targets.
    pub path: &'a str,
    /// Its version, with its build number.
    pub version: &'a str,
    /// Its build number: 1 for a version that names none.
    pub build: u32,
    /// What the targets list for it.
    pub target: &'a TargetFile,
}

/// The newest build `listed` has of `release` of the bundle whose full ID
/// is `id`, withdrawn builds among them, so that a withdrawn build's
/// number is never given again; none when it lists no build of it. The
/// builds of an ID's lines and of the ID itself, as it was listed before
/// it had lines, all count: their files are named by the ID alone
/// (`bundles/ID-VERSION.dkv`), so a line's first build of a release the
/// ID was listed with would take a file name the catalog published.
#[must_use]
pub fn newest_build<'a>(
    listed: &'a HashMap<String, TargetFile>,
    id: &str,
    release: &str,
) -> Option<Build<'a>> {
    listed
        .iter()
        .filter_map(|(path, target)| {
            let custom = target.custom.as_ref()?;
            let version = custom.get("version")?.as_str()?;
            let (of, build) = manifest::bundle::split_build(version);
            let same = base_id(custom.get("id")?.as_str()?) == base_id(id);
            (same && of == release).then_some(Build { path, version, build, target })
        })
        .max_by_key(|build| build.build)
}

/// The ID of the full ID `full`, without its line.
fn base_id(full: &str) -> &str {
    full.split_once('@').map_or(full, |(id, _)| id)
}

/// The paths whose SHA-256 differs between the signed lists of two
/// bundles, or that one lists and the other does not, sorted. The SBOM
/// is left out, since it holds the packing time, and the manifest counts
/// only when it differs in more than its version.
///
/// # Errors
///
/// If either is not a bundle with a signed list of its files.
pub fn changed_files(packed: &[u8], signed: &[u8]) -> Result<Vec<String>, String> {
    let (packed_files, packed_manifest) = listed_files(packed)?;
    let (signed_files, signed_manifest) = listed_files(signed)?;
    let mut changed: Vec<String> = packed_files
        .iter()
        .filter(|(path, sha256)| signed_files.get(*path) != Some(sha256))
        .chain(signed_files.iter().filter(|(path, _)| !packed_files.contains_key(*path)))
        .map(|(path, _)| path.clone())
        .filter(|path| path != dkv::sbom::SBOM && path != dkv::MANIFEST)
        .collect();
    if packed_manifest != signed_manifest {
        changed.push(dkv::MANIFEST.to_string());
    }
    changed.sort();
    Ok(changed)
}

/// What a bundle's signed list says of its files, by path, and its
/// manifest without its version.
fn listed_files(data: &[u8]) -> Result<(BTreeMap<String, [u8; 32]>, Value), String> {
    let archive = dkv::zip::Archive::read(data)?;
    let entry =
        archive.file(dkv::sums::LIST).ok_or(format!("the bundle has no {}", dkv::sums::LIST))?;
    let list = archive.read_small(entry, dkv::signed::LIST_MAX)?;
    let list =
        std::str::from_utf8(&list).map_err(|_| format!("{} is not text", dkv::sums::LIST))?;
    let files = dkv::sums::read(list)?.into_iter().map(|e| (e.path, e.sha256)).collect();
    let mut manifest = read_manifest(data)?;
    if let Some(fields) = manifest.as_object_mut() {
        fields.remove("version");
    }
    Ok((files, manifest))
}

/// The reason in the file beside `bundle`, a version's next build, that
/// says why it was built again ([`REASON_EXTENSION`]), or `None` when
/// there is no such file, as beside a feed's bundle.
///
/// # Errors
///
/// If the file cannot be read, or is not one line ([`checked_reason`]).
pub fn rebuild_reason(bundle: &Path) -> Result<Option<String>, String> {
    let file = bundle.with_extension(REASON_EXTENSION);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    checked_reason(&text, "it was built again")
        .map(|reason| Some(reason.to_string()))
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// What withdrawing version `version` of the bundle whose full ID, as a
/// target's `custom.id` has it, is `id`, as `kind` (`broken` or
/// `malicious`), since `since` seconds after 1970, puts in the `custom` of
/// each of `listed` it is for, by path, as `withdrawn` (ADR 0593).
///
/// # Errors
///
/// If no target lists that ID and version, `kind` is neither word, the
/// reason is empty, has control characters or is over [`REASON_MAX`]
/// bytes, or the version is withdrawn already as `kind` or worse: a
/// malicious withdrawal is never made broken again.
pub fn withdrawals(
    listed: &HashMap<String, TargetFile>,
    id: &str,
    version: &str,
    kind: &str,
    reason: &str,
    since: u64,
) -> Result<BTreeMap<String, Value>, String> {
    let rank = |word: &str| WITHDRAWAL_KINDS.iter().position(|k| *k == word);
    let new_rank = rank(kind).ok_or(format!("{kind:?} is neither broken nor malicious"))?;
    let reason = checked_reason(reason, "the version is withdrawn")?;
    let mut withdrawn = BTreeMap::new();
    for (path, target) in listed {
        let custom = target.custom.as_ref();
        let text = |key: &str| custom.and_then(|c| c.get(key)?.as_str());
        if text("id") != Some(id) || text("version") != Some(version) {
            continue;
        }
        // A field that does not read counts as broken, as clients read
        // it, so that it can still be made malicious.
        let old_rank = custom
            .and_then(|c| c.get("withdrawn"))
            .map(|w| w.get("kind").and_then(Value::as_str).and_then(rank).unwrap_or_default());
        if let Some(old) = old_rank.filter(|old| *old >= new_rank) {
            return Err(format!(
                "{id} {version} is withdrawn already as {}; it cannot be withdrawn as {kind}",
                WITHDRAWAL_KINDS[old]
            ));
        }
        withdrawn.insert(path.clone(), json!({ "kind": kind, "reason": reason, "since": since }));
    }
    if withdrawn.is_empty() {
        return Err(format!("no target lists {id} {version}"));
    }
    Ok(withdrawn)
}

/// Where a repository with consistent snapshots serves the target `path`,
/// whose SHA-256 is `sha256`, under its `targets/`: the hash before the
/// file's name.
#[must_use]
pub fn served_path(path: &str, sha256: &str) -> String {
    match path.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/{sha256}.{name}"),
        None => format!("{sha256}.{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::bundle;

    #[test]
    fn a_verified_bundle_is_listed_as_owned() {
        let data = bundle("org.dukovo.ripgrep", "14.1.1", "", b"rg");
        let (_, plain) = bundle_target(&data, false).unwrap();
        assert_eq!(plain["custom"].get("owner"), None);
        let (_, owned) = bundle_target(&data, true).unwrap();
        assert_eq!(owned["custom"]["owner"], "verified");
        assert_eq!(owned["custom"]["id"], "org.dukovo.ripgrep");
    }

    #[test]
    fn a_bundles_commands_are_listed_by_name_sorted_and_once() {
        let commands = |names: &[&str]| {
            let named: Vec<Value> = names.iter().map(|n| json!({ "name": n })).collect();
            let extra = format!(r#", "commands": {}"#, json!(named));
            let data = bundle("org.example.tools", "1.0.0", &extra, b"x");
            let (_, info) = bundle_target(&data, false).unwrap();
            info["custom"].get("commands").cloned()
        };
        assert_eq!(commands(&["zip", "ab", "zip", "ab"]), Some(json!(["ab", "zip"])));
        assert_eq!(commands(&["one"]), Some(json!(["one"])));
        assert_eq!(commands(&[]), None);
        let plain = bundle("org.example.plain", "1.0.0", "", b"x");
        let (_, info) = bundle_target(&plain, false).unwrap();
        assert_eq!(info["custom"].get("commands"), None);
    }

    /// Targets of `words`, each a full ID and its commands.
    fn listing(words: &[(&str, &[&str])]) -> BTreeMap<String, Value> {
        words
            .iter()
            .enumerate()
            .map(|(n, (id, commands))| {
                let custom = json!({"id": id, "version": "1.0.0", "commands": commands});
                (format!("bundles/{n}.dkv"), json!({"length": 1, "hashes": {}, "custom": custom}))
            })
            .collect()
    }

    #[test]
    fn a_word_that_two_bundles_have_is_refused_by_name() {
        let refused = |words: &[(&str, &[&str])]| check_words(&listing(words)).unwrap_err();
        assert_eq!(
            refused(&[("org.example.notes", &[]), ("com.example.jot", &["notes"])]),
            "`notes` is a command of com.example.jot and org.example.notes's short name: a word \
             of the catalog names one bundle"
        );
        assert_eq!(
            refused(&[("org.b.tool", &["rg"]), ("org.a.tool2", &["rg"])]),
            "`rg` is a command of org.a.tool2 and a command of org.b.tool: a word of the \
             catalog names one bundle"
        );
        assert_eq!(
            refused(&[("org.b.notes", &[]), ("org.a.notes", &[])]),
            "`notes` is org.a.notes's short name and org.b.notes's short name: a word of the \
             catalog names one bundle"
        );
        // The same targets give the same error, in whatever order.
        let first = refused(&[("org.b.x", &["w"]), ("org.a.y", &["w"]), ("org.c.z", &["w"])]);
        let second = refused(&[("org.c.z", &["w"]), ("org.a.y", &["w"]), ("org.b.x", &["w"])]);
        assert_eq!(first, second);
    }

    #[test]
    fn lines_of_one_id_share_their_words() {
        assert!(
            check_words(&listing(&[
                ("org.nodejs.node@20", &["node", "npm"]),
                ("org.nodejs.node@22", &["node", "npm"]),
                ("org.nodejs.node@22", &["node", "npx"]),
                ("org.example.other", &["other-tool"]),
            ]))
            .is_ok()
        );
        // A bundle whose command is its own short name is one bundle's.
        assert!(check_words(&listing(&[("org.example.rg", &["rg"])])).is_ok());
    }

    #[test]
    fn a_file_is_served_by_its_hash_in_its_folder() {
        assert_eq!(served_path("bundles/a-1.0.dkv", "ff"), "bundles/ff.a-1.0.dkv");
        assert_eq!(served_path("notice.txt", "ff"), "ff.notice.txt");
    }
}
