// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing a package's folder and signing the index of packages, for
//! `ob sdk` and for tests.
//!
//! A package's bytes depend on the files in its folder alone: entries are
//! sorted, and times, owners and modes are fixed, so that packing the same
//! folder twice gives the same file.
//!
//! The index is signed by the keys of its root. A root is signed once, by a
//! person, and is only read here; the roles below it are signed anew each
//! time, by [`Keys`]. A target that an earlier index in the same folder
//! lists, and that is not packed again, stays listed, so that signing with
//! one SDK built takes none away.
//!
//! When a client refuses what was written, [`write`] has refused it first:
//! it reads the index back as a client does.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tuf::metadata::{Root, Signed, TargetFile, Targets};
use tuf::repo::{self, Ed25519, Signer};
use tuf::{Updater, Url};

use crate::{ARCHIVE, Entry, INDEX_TAG, is_name};

/// The roles below the root, with how many days each is good for. The
/// index is files of a release, with no server to sign it each day, so the
/// timestamp lasts a month: `ob sdk --index --renew` signs it again before
/// then.
pub const EXPIRES: [(&str, i64); 3] = [("targets", 182), ("snapshot", 182), ("timestamp", 30)];

/// How many days a root made here is good for, as the catalog's.
const ROOT_DAYS: i64 = 365;

/// The roles of a root.
const ROLES: [&str; 4] = ["root", "targets", "snapshot", "timestamp"];

/// How hard zstd works: a package is made once and fetched often, and a
/// window of 8 MiB at most is what every reader takes.
const LEVEL: i32 = 19;

/// The deepest a package's folders may go: deeper is a link that leads
/// back into itself.
const DEPTH_MAX: usize = 64;

/// The most targets an index lists: far more than the packages of every
/// SDK a release a month gives.
const TARGETS_MAX: usize = 10_000;

/// What could not be done, in words for the person signing.
pub type Result<T> = std::result::Result<T, String>;

fn on(path: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |err| format!("{}: {err}", path.display())
}

/// Packs the files of `folder` into `archive`, and gives the bytes they
/// take unpacked. What a link leads to is packed in its place: a package
/// holds no links.
///
/// # Errors
///
/// If a file cannot be read, has a name that not every system takes, or the
/// archive cannot be written.
pub fn pack(folder: &Path, archive: &Path) -> Result<u64> {
    let mut paths = BTreeMap::new();
    walk(folder, "", 0, &mut paths)?;
    let mut alike = BTreeMap::new();
    for name in paths.keys() {
        if !is_name(name) {
            return Err(format!("{}: not every system takes the name `{name}`", folder.display()));
        }
        // To macOS and Windows the two are one file.
        if let Some(other) = alike.insert(name.to_lowercase(), name) {
            return Err(format!(
                "{}: `{other}` and `{name}` differ only in case",
                folder.display()
            ));
        }
    }
    let file = File::create(archive).map_err(on(archive))?;
    let encoder = zstd::stream::Encoder::new(file, LEVEL).map_err(on(archive))?;
    let mut builder = tar::Builder::new(encoder);
    let mut unpacked = 0;
    for (name, (path, meta)) in paths {
        let mut header = tar::Header::new_gnu();
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        if meta.is_dir() {
            header.set_entry_type(tar::EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            builder
                .append_data(&mut header, format!("{name}/"), io::empty())
                .map_err(on(archive))?;
        } else {
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(if runs(&meta) { 0o755 } else { 0o644 });
            header.set_size(meta.len());
            let file = File::open(&path).map_err(on(&path))?;
            unpacked += meta.len();
            builder.append_data(&mut header, &name, file).map_err(on(&path))?;
        }
    }
    let mut file =
        builder.into_inner().and_then(zstd::stream::Encoder::finish).map_err(on(archive))?;
    file.flush().map_err(on(archive))?;
    Ok(unpacked)
}

#[cfg(unix)]
fn runs(meta: &fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0
}

#[cfg(not(unix))]
fn runs(_: &fs::Metadata) -> bool {
    false
}

/// Every file and folder below `folder`, by its path in the archive.
fn walk(
    folder: &Path,
    below: &str,
    depth: usize,
    found: &mut BTreeMap<String, (PathBuf, fs::Metadata)>,
) -> Result<()> {
    if depth > DEPTH_MAX {
        return Err(format!("{}: folders {DEPTH_MAX} deep, as of a link loop", folder.display()));
    }
    for entry in fs::read_dir(folder).map_err(on(folder))? {
        let path = entry.map_err(on(folder))?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("{}: its name is not text", path.display()))?;
        let name = format!("{below}{name}");
        let meta = fs::metadata(&path).map_err(on(&path))?;
        if meta.is_dir() {
            walk(&path, &format!("{name}/"), depth + 1, found)?;
        }
        found.insert(name, (path, meta));
    }
    Ok(())
}

/// What an archive holds, as far as the index says it.
#[derive(Debug, PartialEq, Eq)]
pub struct Contents {
    /// The bytes of its files.
    pub unpacked: u64,
    /// The text of its `kit.toml`, which a `rust` package has.
    pub kit: Option<String>,
}

/// Reads what the archive `archive` holds.
///
/// # Errors
///
/// If it cannot be read, or is not a tar file compressed with zstd.
pub fn contents(archive: &Path) -> Result<Contents> {
    let file = File::open(archive).map_err(on(archive))?;
    let mut tar = tar::Archive::new(zstd::stream::Decoder::new(file).map_err(on(archive))?);
    let (mut unpacked, mut kit) = (0, None);
    for entry in tar.entries().map_err(on(archive))? {
        let mut entry = entry.map_err(on(archive))?;
        unpacked += entry.size();
        if entry.path().map_err(on(archive))?.as_os_str() == "kit.toml" {
            let mut text = String::new();
            entry.read_to_string(&mut text).map_err(on(archive))?;
            kit = Some(text);
        }
    }
    Ok(Contents { unpacked, kit })
}

/// The keys that sign an index, and its root.
pub struct Keys {
    /// The root's file, the newest.
    pub root: Vec<u8>,
    /// The roots before it, by their versions, for a client that trusts
    /// one of them.
    pub earlier: Vec<(u64, Vec<u8>)>,
    /// What can sign.
    pub signers: Vec<Box<dyn Signer>>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys: Vec<String> = self.signers.iter().map(|signer| signer.key().id()).collect();
        f.debug_struct("Keys").field("signers", &keys).finish_non_exhaustive()
    }
}

impl Keys {
    /// The keys in `dir`, as the release tool keeps them: `root.json`, the
    /// newest root, with `N.root.json` for those before it, and `ROLE.key`
    /// for each role whose secret half is a file (Ed25519, PKCS #8).
    ///
    /// # Errors
    ///
    /// If there is no root, or a key's file is not a key.
    pub fn read(dir: &Path) -> Result<Keys> {
        let path = dir.join("root.json");
        let root = fs::read(&path).map_err(on(&path))?;
        let mut earlier = Vec::new();
        let mut signers: Vec<Box<dyn Signer>> = Vec::new();
        for entry in fs::read_dir(dir).map_err(on(dir))? {
            let path = entry.map_err(on(dir))?.path();
            let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            if let Some(version) =
                name.strip_suffix(".root.json").and_then(|version| version.parse().ok())
            {
                earlier.push((version, fs::read(&path).map_err(on(&path))?));
            } else if path.extension().is_some_and(|extension| extension == "key") {
                let der = fs::read(&path).map_err(on(&path))?;
                let key = Ed25519::from_pkcs8(&der)
                    .map_err(|why| format!("{}: {why}", path.display()))?;
                signers.push(Box::new(key));
            }
        }
        earlier.sort_by_key(|(version, _)| *version);
        Ok(Keys { root, earlier, signers })
    }

    /// Keys made now and kept nowhere but in `dir`'s files, each role with
    /// one of its own, and their root: for tests and for trying things.
    /// Nothing that trusts the project's root takes what they sign.
    ///
    /// # Errors
    ///
    /// If `dir` cannot be written.
    pub fn throwaway(dir: &Path, now: i64) -> Result<Keys> {
        fs::create_dir_all(dir).map_err(on(dir))?;
        let mut made = Vec::new();
        for role in ROLES {
            let (key, secret) = Ed25519::generate()?;
            let path = dir.join(format!("{role}.key"));
            write_private(&path, &secret).map_err(on(&path))?;
            made.push((role, key));
        }
        let roles: Vec<(&str, Vec<&tuf::keys::Key>, u64)> =
            made.iter().map(|(role, key)| (*role, vec![key.key()], 1)).collect();
        let expires = tuf::time::format(now + ROOT_DAYS * 86_400);
        let signed = repo::root(1, &expires, &roles, true);
        let signer: &dyn Signer = &made[0].1;
        let root = repo::sign(&signed, &[signer])?;
        let path = dir.join("root.json");
        fs::write(&path, &root).map_err(on(&path))?;
        Keys::read(dir)
    }

    /// The metadata of `role`, signed by those of the signers that `root`
    /// names for it.
    fn sign(&self, root: &Root, role: &str, signed: &Value) -> Result<Vec<u8>> {
        let listed = root.roles.get(role).ok_or_else(|| format!("the root has no role {role}"))?;
        let signers: Vec<&dyn Signer> = self
            .signers
            .iter()
            .filter(|signer| listed.keyids.contains(&signer.key().id()))
            .map(AsRef::as_ref)
            .collect();
        if (signers.len() as u64) < listed.threshold {
            return Err(format!(
                "{} of the {} keys the root asks of {role} can sign here",
                signers.len(),
                listed.threshold
            ));
        }
        repo::sign(signed, &signers)
    }
}

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file =
        fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(data)
}

#[cfg(not(unix))]
fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    // The folder of a person's own profile is theirs alone.
    fs::write(path, data)
}

/// A file to put in the index, with what the index says of it.
#[derive(Clone, Debug)]
pub struct Target {
    /// What the index says.
    pub entry: Entry,
    /// The package's archive, or the program.
    pub file: PathBuf,
}

/// What the index of the folder `repository` lists already, by path, and
/// the newest version any of its files has. The index comes from where it was
/// published, and what it lists is signed again: `root`'s keys must have
/// signed it, or whoever can write there would have their files signed.
fn listed(repository: &Path, root: &Root) -> Result<(BTreeMap<String, Value>, u64)> {
    let index = repository.join(INDEX_TAG);
    let mut newest: Option<(u64, PathBuf)> = None;
    let mut version = 0;
    let entries = match fs::read_dir(&index) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok((BTreeMap::new(), 0)),
        Err(err) => return Err(on(&index)(err)),
    };
    for entry in entries {
        let path = entry.map_err(on(&index))?.path();
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let number = |suffix: &str| name.strip_suffix(suffix)?.parse::<u64>().ok();
        if let Some(found) = number(".targets.json") {
            version = version.max(found);
            if newest.as_ref().is_none_or(|(newest, _)| found > *newest) {
                newest = Some((found, path.clone()));
            }
        } else if let Some(found) = number(".snapshot.json") {
            version = version.max(found);
        }
    }
    let Some((_, path)) = newest else { return Ok((BTreeMap::new(), version)) };
    let bytes = fs::read(&path).map_err(on(&path))?;
    let targets = Signed::<Targets>::parse(&bytes)
        .and_then(|targets| targets.verified_by(root, "targets").map(|()| targets))
        .map_err(|why| {
            format!(
                "{}: {why}. What it lists is not signed again: fetch the index published last, or \
                 take the folder {INDEX_TAG} away and pack every SDK",
                path.display()
            )
        })?;
    let targets = targets.signed.targets.iter();
    Ok((targets.map(|(path, target)| (path.clone(), listing(target))).collect(), version))
}

/// What the index of the folder `repository` lists, each path with its
/// file's SHA-256 in hex: nothing when there is no index.
///
/// # Errors
///
/// If it cannot be read, or the root of `keys` did not sign it.
pub fn listing_of(repository: &Path, keys: &Keys) -> Result<BTreeMap<String, String>> {
    let root = Signed::<Root>::parse(&keys.root).map_err(|why| format!("the root: {why}"))?;
    let (listed, _) = listed(repository, &root.signed)?;
    let sha256 = |info: &Value| info["hashes"]["sha256"].as_str().unwrap_or_default().to_string();
    Ok(listed.into_iter().map(|(path, info)| (path, sha256(&info))).collect())
}

/// A target as targets metadata lists it.
fn listing(target: &TargetFile) -> Value {
    let hashes: serde_json::Map<String, Value> =
        target.hashes.0.iter().map(|(name, hex)| (name.clone(), hex.as_str().into())).collect();
    let mut value = json!({ "length": target.length, "hashes": hashes });
    if let Some(custom) = &target.custom {
        value["custom"] = custom.clone();
    }
    value
}

/// Writes the index of `targets`, and of what `repository` lists already,
/// signed by `keys` at the time `now`, with each file where a release has
/// it. The roles' versions are `now`, or one past the newest in the folder:
/// a signing from a folder that has lost the index is still newer than the
/// ones before it, which a client would refuse otherwise.
///
/// # Errors
///
/// If a file cannot be read or written, a role has too few keys here, or a
/// client would refuse what was written.
pub fn write(repository: &Path, targets: &[Target], keys: &Keys, now: i64) -> Result<()> {
    let root = Signed::<Root>::parse(&keys.root).map_err(|why| format!("the root: {why}"))?;
    if root.expired(now) {
        let expired = tuf::time::format(root.expires);
        return Err(format!(
            "the root expired at {expired}, and a client refuses it: sign a new one"
        ));
    }
    let (mut listed, newest) = listed(repository, &root.signed)?;
    let mut files = BTreeSet::new();
    for target in targets {
        let data = fs::read(&target.file).map_err(on(&target.file))?;
        let mut info = repo::file_info(&data);
        let sha256 = info["hashes"]["sha256"].as_str().unwrap_or_default().to_string();
        info["custom"] = serde_json::to_value(&target.entry).map_err(|err| err.to_string())?;
        let path = target.entry.path();
        let (release, name) =
            target.entry.file(&sha256).ok_or_else(|| format!("{path}: it cannot name a file"))?;
        let folder = repository.join(release);
        fs::create_dir_all(&folder).map_err(on(&folder))?;
        let to = folder.join(name);
        fs::write(&to, &data).map_err(on(&to))?;
        files.insert(path.clone());
        listed.insert(path, info);
    }
    if listed.len() > TARGETS_MAX {
        return Err(format!("the index would list more than {TARGETS_MAX} files"));
    }
    let version = u64::try_from(now).unwrap_or(0).max(newest + 1);
    let expires = |role: &str| {
        let days = EXPIRES.iter().find(|(known, _)| *known == role).map_or(1, |(_, days)| *days);
        tuf::time::format(now + days * 86_400)
    };
    let targets_file =
        keys.sign(&root.signed, "targets", &repo::targets(version, &expires("targets"), &listed))?;
    let meta = BTreeMap::from([("targets.json".to_string(), repo::meta(version, &targets_file))]);
    let snapshot_file =
        keys.sign(&root.signed, "snapshot", &repo::snapshot(version, &expires("snapshot"), &meta))?;
    let timestamp = repo::timestamp(version, &expires("timestamp"), version, &snapshot_file);
    let timestamp_file = keys.sign(&root.signed, "timestamp", &timestamp)?;

    let index = repository.join(INDEX_TAG);
    fs::create_dir_all(&index).map_err(on(&index))?;
    let put = |name: String, data: &[u8]| {
        let path = index.join(name);
        fs::write(&path, data).map_err(on(&path))
    };
    for (version, root) in &keys.earlier {
        put(format!("{version}.root.json"), root)?;
    }
    put(format!("{}.root.json", root.version), &keys.root)?;
    let ours = [format!("{version}.targets.json"), format!("{version}.snapshot.json")];
    put(ours[0].clone(), &targets_file)?;
    put(ours[1].clone(), &snapshot_file)?;
    put("timestamp.json".into(), &timestamp_file)?;
    // The versions before are of no more use to anybody, but until the new
    // ones are there they alone say what was listed.
    for entry in fs::read_dir(&index).map_err(on(&index))? {
        let path = entry.map_err(on(&index))?.path();
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let versioned = name.ends_with(".targets.json") || name.ends_with(".snapshot.json");
        if versioned && !ours.iter().any(|ours| ours == name) {
            fs::remove_file(&path).map_err(on(&path))?;
        }
    }
    read_back(repository, &keys.root)
}

/// Reads the index of `repository` as a client that trusts `root` does, but
/// for expiry, which the time of signing gives.
fn read_back(repository: &Path, root: &[u8]) -> Result<()> {
    let scratch = repository.join(".read-back");
    let done = (|| {
        tuf::init(&scratch, root).map_err(|why| why.to_string())?;
        let index = fs::canonicalize(repository).map_err(on(repository))?.join(INDEX_TAG);
        let url = Url::from_file_path(&index)
            .ok_or_else(|| format!("{}: its path is not text", index.display()))?;
        let mut updater = Updater::offline(&scratch, &url, None).map_err(|why| why.to_string())?;
        updater.refresh().map_err(|why| format!("a client would refuse the index: {why}"))
    })();
    let _ = fs::remove_dir_all(&scratch);
    done
}

/// The name of the archive of the package `part`.
#[must_use]
pub fn archive_name(part: &str) -> String {
    format!("{part}{ARCHIVE}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Package;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sdk-index-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(path: &Path, data: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn target(dir: &Path, part: &str) -> Target {
        put(&dir.join(part).join("a/b"), part.as_bytes());
        let file = dir.join(archive_name(part));
        let unpacked = pack(&dir.join(part), &file).unwrap();
        let entry = Entry::Package(Package {
            sdk: "1.1".parse().unwrap(),
            part: part.into(),
            unpacked,
            dukovo: "1.0.0".into(),
            rust: None,
        });
        Target { entry, file }
    }

    #[test]
    fn a_folder_packs_to_the_same_bytes_whenever_and_wherever_it_is() {
        let dir = scratch("pack");
        for root in ["one", "two"] {
            put(&dir.join(root).join("b/long").join("n".repeat(150)), b"long name");
            put(&dir.join(root).join("kit.toml"), b"rust = \"nightly\"");
            put(&dir.join(root).join("a"), b"first");
        }
        let time = std::time::SystemTime::now() - std::time::Duration::from_hours(24);
        File::options().write(true).open(dir.join("two/a")).unwrap().set_modified(time).unwrap();
        let unpacked = pack(&dir.join("one"), &dir.join("one.tar.zst")).unwrap();
        pack(&dir.join("two"), &dir.join("two.tar.zst")).unwrap();
        assert_eq!(unpacked, 30);
        assert_eq!(
            fs::read(dir.join("one.tar.zst")).unwrap(),
            fs::read(dir.join("two.tar.zst")).unwrap()
        );
        let held = contents(&dir.join("one.tar.zst")).unwrap();
        assert_eq!(held, Contents { unpacked, kit: Some("rust = \"nightly\"".into()) });
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn signing_again_keeps_what_is_listed_and_is_newer() {
        let dir = scratch("again");
        let repository = dir.join("repository");
        let now = tuf::time::now();
        let keys = Keys::throwaway(&dir.join("keys"), now).unwrap();
        write(&repository, &[target(&dir, "rust")], &keys, now).unwrap();
        write(&repository, &[target(&dir, "dev")], &keys, now).unwrap();
        let root = Signed::<Root>::parse(&keys.root).unwrap().signed;
        let (found, version) = listed(&repository, &root).unwrap();
        assert_eq!(found.keys().collect::<Vec<_>>(), ["1.1/dev.tar.zst", "1.1/rust.tar.zst"]);
        assert_eq!(version, u64::try_from(now).unwrap() + 1, "one past, at the same second");
        let files = fs::read_dir(repository.join("index")).unwrap().count();
        assert_eq!(files, 4, "the root, the timestamp, one targets and one snapshot");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_other_keys_listed_is_not_signed_again() {
        let dir = scratch("other-keys");
        let repository = dir.join("repository");
        let now = tuf::time::now();
        let theirs = Keys::throwaway(&dir.join("theirs"), now).unwrap();
        write(&repository, &[target(&dir, "rust")], &theirs, now).unwrap();
        let ours = Keys::throwaway(&dir.join("ours"), now).unwrap();
        let why = write(&repository, &[target(&dir, "dev")], &ours, now).unwrap_err();
        assert!(why.contains("targets.json") && why.contains("not signed again"), "{why}");
        fs::remove_dir_all(repository.join(INDEX_TAG)).unwrap();
        write(&repository, &[target(&dir, "dev")], &ours, now).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_expired_root_signs_nothing() {
        let dir = scratch("expired-root");
        let now = tuf::time::now();
        let keys = Keys::throwaway(&dir.join("keys"), now - (ROOT_DAYS + 1) * 86_400).unwrap();
        let why = write(&dir.join("repository"), &[], &keys, now).unwrap_err();
        assert!(why.contains("the root expired"), "{why}");
        assert!(!dir.join("repository").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_package_no_other_system_could_unpack_is_not_packed() {
        let dir = scratch("names");
        put(&dir.join("device/src/aux.rs"), b"");
        let why = pack(&dir.join("device"), &dir.join("a.tar.zst")).unwrap_err();
        assert!(why.contains("`src/aux.rs`"), "{why}");
        put(&dir.join("case/Lib.rs"), b"");
        put(&dir.join("case/lib.rs"), b"");
        // A Mac's own disk holds only one of them.
        if fs::read_dir(dir.join("case")).unwrap().count() == 2 {
            let why = pack(&dir.join("case"), &dir.join("b.tar.zst")).unwrap_err();
            assert!(why.contains("differ only in case"), "{why}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_is_written_that_the_keys_cannot_sign() {
        let dir = scratch("unsigned");
        let now = tuf::time::now();
        let keys = Keys::throwaway(&dir.join("keys"), now).unwrap();
        fs::remove_file(dir.join("keys/snapshot.key")).unwrap();
        drop(keys);
        let keys = Keys::read(&dir.join("keys")).unwrap();
        let why = write(&dir.join("repository"), &[], &keys, now).unwrap_err();
        assert!(why.contains("snapshot"), "{why}");
        assert!(!dir.join("repository/index").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
