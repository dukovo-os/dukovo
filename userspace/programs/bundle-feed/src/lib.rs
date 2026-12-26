// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A bundle's own update feed (ADRs 0390 and 1248): a small TUF repository
//! of one publisher, every role signed with the publisher's one minisign
//! key. `bundle feed` signs one in a folder, and `dukovo publish` one on
//! the developer's own site.
//!
//! What a feed serves is all there is of it. [`Feed::read`] reads it back
//! from where it is served and checks every signature, and [`make`] gives
//! the files that are new, for the caller to put there in their order;
//! nothing is kept beside. So a feed goes on from any computer that has the
//! key.
//!
//! The versions of its targets, snapshot and timestamp are the time they
//! were signed at, in seconds since 1970, and always above the ones before.
//! A client refuses metadata older than what it has seen, so a feed whose
//! files were lost, begun again, is still newer to everyone who has it.
//!
//! The client is bundled's, `systools`, `bundles/feeds.rs`.

#![forbid(unsafe_code)]

pub mod listing;
mod served;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use dkv::minisign::{PublicKey, SecretKey};
use serde_json::{Value, json};
use tuf::keys::Key;
use tuf::metadata::{Root, Signed, TargetFile, Targets};
use tuf::repo::{self, Signer};
use tuf::trusted::Trusted;

pub use served::{Address, Folder, Served, is_a_feeds};

/// How long a feed's root is good for, in days. It is signed again when it
/// would end before the rest does.
pub const ROOT_DAYS: i64 = 365;
/// How long a root is good for beyond the rest, at least, in days.
const ROOT_MARGIN_DAYS: i64 = 30;
/// The most bytes the words on what is new in a version may take, which
/// each client of the feed fetches with it.
pub const NOTES_MAX: usize = 4096;
/// Where a feed's first root is, under its address.
pub const FIRST_ROOT: &str = "metadata/1.root.json";
/// The file a client reads first, and the last to be put in its place.
pub const TIMESTAMP: &str = "metadata/timestamp.json";

/// A feed, as it is served, each signature and version checked.
#[derive(Debug, Clone)]
pub struct Feed {
    /// Every root, from the first on, as served.
    roots: Vec<Vec<u8>>,
    root: Signed<Root>,
    targets: Signed<Targets>,
    /// Each target as the file has it, with fields this program does not
    /// know, which signing it again keeps.
    listed: BTreeMap<String, Value>,
    snapshot_version: u64,
    timestamp_version: u64,
    expires: i64,
}

/// A version a feed lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// Its path among the targets.
    pub path: String,
    /// Its bundle's full ID, with its line if it has one.
    pub id: String,
    /// The version.
    pub version: String,
    /// The bytes of its file.
    pub length: u64,
    /// The SHA-256 of its file, in hexadecimal.
    pub sha256: String,
    /// When it was published, in seconds since 1970, if the feed says.
    pub published: Option<i64>,
    /// What is new in it, in its publisher's words.
    pub notes: Option<String>,
    /// Why it was withdrawn, if it was.
    pub withdrawn: Option<String>,
}

/// The keys a feed is signed with.
pub struct Keys {
    now: repo::Ed25519,
    before: Option<repo::Ed25519>,
}

/// What changes in a feed.
#[derive(Default)]
pub struct Changes {
    /// The versions added.
    pub add: Vec<Parcel>,
    /// The versions withdrawn.
    pub withdraw: Vec<Withdrawal>,
}

/// A bundle to list in a feed.
#[derive(Default)]
pub struct Parcel {
    /// Its `.dkv` file.
    pub bytes: Vec<u8>,
    /// What is new in it, in its publisher's words.
    pub notes: Option<String>,
    /// Why it was built again, for a version's later build (ADR 0595).
    pub rebuild: Option<String>,
}

/// A version to withdraw (ADR 0593).
pub struct Withdrawal {
    /// Its bundle's full ID.
    pub id: String,
    /// The version.
    pub version: String,
    /// One of [`listing::WITHDRAWAL_KINDS`].
    pub kind: String,
    /// Why, for the people who have it.
    pub reason: String,
}

/// When a feed is signed, and for how long.
#[derive(Debug, Clone, Copy)]
pub struct Term {
    /// The time, in seconds since 1970.
    pub now: i64,
    /// How many days the feed is good for from then on.
    pub days: i64,
    /// How many versions of each bundle stay served, the newest ones. A
    /// computer fetches the newest alone, and older ones stay listed.
    pub kept: usize,
}

/// A feed signed anew.
pub struct Made {
    /// The feed as it is once its files are served.
    pub feed: Feed,
    /// The files to put under its address, in this order: a client that
    /// reads in between finds the feed as it was.
    pub put: Vec<(String, Vec<u8>)>,
    /// The path of each file that stays served, those put among them. The
    /// last snapshot and targets stay for a client that has read the
    /// timestamp before.
    pub keep: BTreeSet<String>,
}

/// The TUF key of a minisign public key: the same Ed25519 key.
#[must_use]
pub fn tuf_key(public: &PublicKey) -> Key {
    repo::ed25519_key(&public.key)
}

/// What signs as the minisign secret key `secret` does, for TUF: Ed25519
/// over the message itself.
///
/// # Errors
///
/// None in practice: the key is checked as it is made.
pub fn tuf_signer(secret: &SecretKey) -> Result<repo::Ed25519, String> {
    // PKCS #8 version 1 of an Ed25519 key (RFC 8410): its seed alone.
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend_from_slice(&secret.ed25519_seed());
    let signer = repo::Ed25519::from_pkcs8(&der);
    der.fill(0);
    let signer = signer?;
    if signer.key() != &tuf_key(&secret.public()) {
        return Err("the minisign key is not the Ed25519 key it should be".into());
    }
    Ok(signer)
}

/// Whether `root` names `key` alone for its root role, one signature
/// enough.
fn rooted_in(root: &Root, key: &Key) -> bool {
    root.roles.get("root").is_some_and(|role| role.keyids == [key.id()] && role.threshold == 1)
}

/// The root a client that knows a feed's publisher by `key` starts from:
/// the oldest that names that key alone and is signed by it. It is the
/// first root, or a later one once the publisher has moved to a new key;
/// the key before then has no say in what the client reads.
///
/// # Errors
///
/// If a root cannot be read, or none is rooted in `key`.
pub fn start(served: &dyn Served, key: &PublicKey) -> Result<Vec<u8>, String> {
    let limits = tuf::updater::Limits::default();
    let wanted = tuf_key(key);
    for version in 1..=limits.root_rotations {
        let path = root_path(version);
        let Some(bytes) = served.read(&path, limits.root)? else {
            if version == 1 {
                return Err(format!("{path} is not there"));
            }
            break;
        };
        let root = Signed::<Root>::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
        if rooted_in(&root.signed, &wanted) {
            root.verified_by(&root.signed, "root").map_err(|e| format!("{path}: {e}"))?;
            return Ok(bytes);
        }
    }
    Err(format!("none of its roots is rooted in the key its manifest names, {}", key.encoded()))
}

fn root_path(version: u64) -> String {
    format!("metadata/{version}.root.json")
}

fn targets_path(version: u64) -> String {
    format!("metadata/{version}.targets.json")
}

fn snapshot_path(version: u64) -> String {
    format!("metadata/{version}.snapshot.json")
}

impl Feed {
    /// Reads the feed `served` has, from its first root, and checks it as a
    /// client does, but for its age: a feed past its time is signed again
    /// like any other. None when there is no feed there.
    ///
    /// # Errors
    ///
    /// If a file cannot be read or is missing, or fails a check.
    pub fn read(served: &dyn Served) -> Result<Option<Feed>, String> {
        let limits = tuf::updater::Limits::default();
        let Some(first) = served.read(FIRST_ROOT, limits.root)? else { return Ok(None) };
        let named = |path: &str, e: &dyn std::fmt::Display| format!("{path}: {e}");
        let needed = |path: &str, most: u64| {
            served.read(path, most)?.ok_or_else(|| format!("{path} is not there"))
        };
        let mut trusted = Trusted::offline(&first).map_err(|e| named(FIRST_ROOT, &e))?;
        let mut roots = vec![first];
        for version in 2..=limits.root_rotations {
            let path = root_path(version);
            let Some(bytes) = served.read(&path, limits.root)? else { break };
            trusted.update_root(&bytes).map_err(|e| named(&path, &e))?;
            roots.push(bytes);
        }
        let timestamp = needed(TIMESTAMP, limits.timestamp)?;
        trusted.update_timestamp(&timestamp).map_err(|e| named(TIMESTAMP, &e))?;
        let snapshot_version = trusted.timestamp().map_or(0, |t| t.signed.snapshot().version);
        let path = snapshot_path(snapshot_version);
        let snapshot = needed(&path, limits.snapshot)?;
        trusted.update_snapshot(&snapshot, false).map_err(|e| named(&path, &e))?;
        let targets_version =
            trusted.snapshot().and_then(|s| s.signed.meta.get("targets.json")).map(|m| m.version);
        let path = targets_path(targets_version.ok_or("its snapshot lists no targets")?);
        let targets = needed(&path, limits.targets)?;
        trusted.update_targets(&targets, "targets", "root").map_err(|e| named(&path, &e))?;
        let mut file: Value = serde_json::from_slice(&targets).map_err(|e| named(&path, &e))?;
        let listed = serde_json::from_value(file["signed"]["targets"].take())
            .map_err(|e| named(&path, &e))?;
        let (Some(timestamp), Some(snapshot), Some(targets)) =
            (trusted.timestamp(), trusted.snapshot(), trusted.targets("targets"))
        else {
            return Err("its metadata is not whole".into());
        };
        let ends = [trusted.root().expires, timestamp.expires, snapshot.expires, targets.expires];
        Ok(Some(Feed {
            roots,
            root: trusted.root().clone(),
            targets: targets.clone(),
            listed,
            snapshot_version: snapshot.version,
            timestamp_version: timestamp.version,
            expires: ends.into_iter().min().unwrap_or_default(),
        }))
    }

    /// Its version, which grows each time it is signed: the timestamp's.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.timestamp_version
    }

    /// When the first of its signatures ends, in seconds since 1970, and
    /// its updates with it.
    #[must_use]
    pub fn expires(&self) -> i64 {
        self.expires
    }

    /// Whether `key` alone signs it.
    #[must_use]
    pub fn is_signed_by(&self, key: &PublicKey) -> bool {
        rooted_in(&self.root.signed, &tuf_key(key))
    }

    /// Whether `key` alone signed it at some time: one of its roots is `key`'s,
    /// and each later one is from whom that key, or the next, gave it to.
    #[must_use]
    pub fn was_signed_by(&self, key: &PublicKey) -> bool {
        let key = tuf_key(key);
        let mut roots = self.roots.iter().filter_map(|root| Signed::<Root>::parse(root).ok());
        roots.any(|root| rooted_in(&root.signed, &key))
    }

    /// The versions it lists of every bundle, the newest first.
    #[must_use]
    pub fn versions(&self) -> Vec<Version> {
        let mut versions: Vec<Version> = self
            .targets
            .signed
            .targets
            .iter()
            .filter_map(|(path, target)| Version::of(path, target))
            .collect();
        versions.sort_by(|a, b| {
            manifest::bundle::compare_versions(&b.version, &a.version)
                .then_with(|| a.path.cmp(&b.path))
        });
        versions
    }

    /// What its targets list, by path.
    #[must_use]
    pub fn listed(&self) -> &HashMap<String, TargetFile> {
        &self.targets.signed.targets
    }

    /// The path under its address of the file of `version`.
    #[must_use]
    pub fn file_of(version: &Version) -> String {
        format!("targets/{}", listing::served_path(&version.path, &version.sha256))
    }

    /// The path of each file a client may read of it, with `kept` versions
    /// of each bundle.
    fn files(&self, kept: usize) -> BTreeSet<String> {
        let mut files: BTreeSet<String> =
            (1..).zip(&self.roots).map(|(n, _)| root_path(n)).collect();
        files.insert(TIMESTAMP.to_string());
        files.insert(snapshot_path(self.snapshot_version));
        files.insert(targets_path(self.targets.version));
        let mut of_bundle: BTreeMap<String, usize> = BTreeMap::new();
        for version in self.versions().iter().filter(|v| v.withdrawn.is_none()) {
            let seen = of_bundle.entry(version.id.clone()).or_default();
            *seen += 1;
            if *seen <= kept {
                files.insert(Feed::file_of(version));
            }
        }
        files
    }
}

impl Version {
    fn of(path: &str, target: &TargetFile) -> Option<Version> {
        let custom = target.custom.as_ref()?;
        let text = |key: &str| custom.get(key)?.as_str().map(str::to_string);
        let withdrawn = custom.get("withdrawn").map(|w| {
            w.get("reason").and_then(Value::as_str).unwrap_or("its withdrawal does not read").into()
        });
        Some(Version {
            path: path.to_string(),
            id: text("id")?,
            version: text("version")?,
            length: target.length,
            sha256: listing::sha256_of(&target.hashes),
            published: custom.get("published").and_then(Value::as_i64),
            notes: text("notes"),
            withdrawn,
        })
    }
}

impl Keys {
    /// Signs with `now`, the publisher's key, and with `before`, the one
    /// the feed was signed with until the publisher moved to `now`.
    ///
    /// # Errors
    ///
    /// None in practice: the keys are checked as they are made.
    pub fn new(now: &SecretKey, before: Option<&SecretKey>) -> Result<Keys, String> {
        Ok(Keys { now: tuf_signer(now)?, before: before.map(tuf_signer).transpose()? })
    }
}

/// The version after `before` of a file signed at `now`.
fn next_version(before: Option<u64>, now: i64) -> u64 {
    before.map_or(1, |version| version + 1).max(u64::try_from(now).unwrap_or(1))
}

/// The next root, when the feed needs one: it has none, its key changes, or
/// the one it has would end too soon after the rest.
fn next_root(old: Option<&Feed>, keys: &Keys, term: Term) -> Result<Option<Vec<u8>>, String> {
    let key = keys.now.key();
    let mut signers: Vec<&dyn Signer> = vec![&keys.now];
    if let Some(old) = old {
        let lasts = old.root.expires - term.now >= (term.days + ROOT_MARGIN_DAYS) * 86_400;
        if rooted_in(&old.root.signed, key) {
            if lasts {
                return Ok(None);
            }
        } else {
            let before = keys
                .before
                .as_ref()
                .filter(|before| rooted_in(&old.root.signed, before.key()))
                .ok_or("this feed is signed by another key: sign with that one")?;
            signers.push(before);
        }
    }
    let version = old.map_or(1, |old| old.root.version + 1);
    let expires =
        tuf::time::format(term.now + ROOT_DAYS.max(term.days + ROOT_MARGIN_DAYS) * 86_400);
    let roles: Vec<_> = ["root", "targets", "snapshot", "timestamp"]
        .iter()
        .map(|role| (*role, vec![key], 1))
        .collect();
    repo::sign(&repo::root(version, &expires, &roles, true), &signers).map(Some)
}

/// The `custom` fields a feed adds to those every repository has: when a
/// version was published and what is new in it.
fn describe(target: &mut Value, parcel: &Parcel, now: i64) -> Result<(), String> {
    target["custom"]["published"] = now.into();
    if let Some(reason) = &parcel.rebuild {
        target["custom"]["rebuild"] = json!({ "reason": reason });
    }
    let Some(notes) = parcel.notes.as_deref().map(str::trim).filter(|notes| !notes.is_empty())
    else {
        return Ok(());
    };
    if notes.len() > NOTES_MAX {
        return Err(format!(
            "the words on what is new are {} bytes; a feed takes at most {NOTES_MAX}",
            notes.len()
        ));
    }
    if notes.chars().any(|c| c.is_control() && c != '\n') {
        return Err("the words on what is new hold control characters".into());
    }
    target["custom"]["notes"] = notes.into();
    Ok(())
}

/// Lists the parcels of `changes` in `listed`, and gives each one's file
/// under the feed's address.
fn add(
    listed: &mut BTreeMap<String, Value>,
    parcels: Vec<Parcel>,
    now: i64,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut files = Vec::new();
    for parcel in parcels {
        let (path, mut target) = listing::bundle_target(&parcel.bytes, false)?;
        let sha256 = target["hashes"]["sha256"].as_str().unwrap_or_default().to_string();
        match listed.get(&path) {
            // The same file once more, as when a publish was cut short.
            Some(old) if old["hashes"] == target["hashes"] && old["length"] == target["length"] => {
            }
            Some(old) => {
                return Err(format!(
                    "{} {} is in the feed already, as another file: a version that is \
                     published never changes, so this one needs a higher number",
                    old["custom"]["id"].as_str().unwrap_or(&path),
                    old["custom"]["version"].as_str().unwrap_or_default()
                ));
            }
            None => {
                describe(&mut target, &parcel, now)?;
                listed.insert(path.clone(), target);
            }
        }
        files.push((format!("targets/{}", listing::served_path(&path, &sha256)), parcel.bytes));
    }
    listing::check_words(listed)?;
    Ok(files)
}

/// Marks each of `withdrawn` in `listed`.
fn withdraw(
    listed: &mut BTreeMap<String, Value>,
    withdrawn: &[Withdrawal],
    now: i64,
) -> Result<(), String> {
    let since = u64::try_from(now).unwrap_or_default();
    for Withdrawal { id, version, kind, reason } in withdrawn {
        let targets = serde_json::from_value(json!(listed)).map_err(|e| e.to_string())?;
        for (path, field) in listing::withdrawals(&targets, id, version, kind, reason, since)? {
            if let Some(target) = listed.get_mut(&path) {
                target["custom"]["withdrawn"] = field;
            }
        }
    }
    Ok(())
}

/// Signs the feed after `old`, with `changes`, or the first one when there
/// is none yet. Signed again without changes, it is good for longer.
///
/// # Errors
///
/// If `old` is signed by a key that is none of `keys`, a file added is no
/// bundle or a version `old` lists as another file, a word of the feed would
/// name two bundles, a withdrawal names no version there, or a client would
/// refuse what was made.
pub fn make(old: Option<&Feed>, changes: Changes, keys: &Keys, term: Term) -> Result<Made, String> {
    let mut metadata = Vec::new();
    if let Some(root) = next_root(old, keys, term)? {
        metadata.push((root_path(old.map_or(1, |old| old.root.version + 1)), root));
    }
    let mut listed = old.map_or_default(|old| old.listed.clone());
    let mut put = add(&mut listed, changes.add, term.now)?;
    withdraw(&mut listed, &changes.withdraw, term.now)?;

    let expires = tuf::time::format(term.now + term.days * 86_400);
    let sign = |signed: &Value| repo::sign(signed, &[&keys.now]);
    let version = next_version(old.map(|old| old.targets.version), term.now);
    let targets = sign(&repo::targets(version, &expires, &listed))?;
    let meta = BTreeMap::from([("targets.json".to_string(), repo::meta(version, &targets))]);
    metadata.push((targets_path(version), targets));
    let version = next_version(old.map(|old| old.snapshot_version), term.now);
    let snapshot = sign(&repo::snapshot(version, &expires, &meta))?;
    let stamped = next_version(old.map(|old| old.timestamp_version), term.now);
    let timestamp = sign(&repo::timestamp(stamped, &expires, version, &snapshot))?;
    metadata.push((snapshot_path(version), snapshot));
    metadata.push((TIMESTAMP.to_string(), timestamp));

    let feed = check(old, &metadata, term.now)?;
    let mut keep = feed.files(term.kept);
    keep.extend(put.iter().map(|(path, _)| path.clone()));
    if let Some(old) = old {
        keep.extend([snapshot_path(old.snapshot_version), targets_path(old.targets.version)]);
    }
    put.extend(metadata);
    Ok(Made { feed, put, keep })
}

/// Reads the feed back as a client would find it, from the roots of `old`
/// and the files of `metadata`, and checks that it is good at `now`.
fn check(old: Option<&Feed>, metadata: &[(String, Vec<u8>)], now: i64) -> Result<Feed, String> {
    let mut files: BTreeMap<String, Vec<u8>> = metadata.iter().cloned().collect();
    for (version, root) in (1..).zip(old.map_or_default(|old| old.roots.as_slice())) {
        files.insert(root_path(version), root.clone());
    }
    let refused = |why: String| format!("a client would refuse this feed: {why}");
    let feed = Feed::read(&files).map_err(refused)?.ok_or("the feed has no root")?;
    if feed.expires <= now {
        return Err(refused("it has ended already".into()));
    }
    Ok(feed)
}
