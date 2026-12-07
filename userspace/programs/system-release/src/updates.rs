// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The update repository (ADR 0466): every release a server offers, with
//! the channels that name one each, laid out as an install stick's
//! release is (ADR 0308) and read by the same TUF client:
//!
//! ```text
//! metadata/N.root.json, root.json        every root, by version, and the newest
//! metadata/N.targets.json                every release offered, and the channels
//! metadata/N.snapshot.json, timestamp.json
//! targets/system/<sha256>.<version>.json each release's list
//! targets/firmware/<sha256>.<version>.json each firmware set's list (ADR 0468)
//! targets/channels/<sha256>.<name>.json  a channel: the release it offers,
//!                                        and the firmware set
//! targets/advisories/<sha256>.index.json the security advisories' index
//! targets/advisories/<sha256>.DKSA-YYYY-NNNN.json  each advisory (ADR 0534)
//! files/<sha256>                         every file of every release and set, once
//! ```
//!
//! [`offer`] adds a release that `./ob release build` made and points a
//! channel at it, in one targets version, as the project's releases are
//! signed on a YubiKey (ADR 0778). [`add`] adds a release that `make`
//! signed, [`add_firmware`] a firmware set, [`set_channel`] points a
//! channel at a release and [`set_channel_firmware`] at a set,
//! [`set_advisories`] signs the security advisories (a channel's change
//! can sign them in the same targets version), and [`refresh`] signs a new
//! snapshot and timestamp, as a server does every few hours. Each signs
//! the next version of what it changes and writes the timestamp last, so
//! that a client reading the repository while it changes sees the old one
//! or the new one.
//!
//! [`pack`] writes one release as an update file ([`crate::archive`]),
//! and [`open_file`] reads one back as a computer does, from the root it
//! trusts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use slots::version::Version;
use tuf::repo as signing;

use crate::advisory::{self, Source};
use crate::archive::{Archive, Writer};
use crate::canary;
use crate::firmware::{self, Load, Set};
use crate::list::{Release, hex, sha256_file};
use crate::repo::{self, Keys, Published, expires};
use crate::rollout;
use crate::store::Checked;

/// The channels a machine follows one of (ADR 0456): stable, the default;
/// beta, two weeks before each stable; and nightly, every merge.
pub const CHANNELS: [&str; 3] = ["stable", "beta", "nightly"];

/// The folders an update file holds.
const FOLDERS: [&str; 3] = ["metadata", "targets", "files"];

/// Where the channel `name` is among the targets.
#[must_use]
pub fn channel_path(name: &str) -> String {
    format!("channels/{name}.json")
}

/// A channel's file: the release it offers now, and the firmware set,
/// for machines that take the optional firmware package (ADR 0468).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    /// Its name, which must be the one asked for, so that a file signed
    /// for one channel is not taken for another's.
    pub channel: String,
    /// The version of the release it offers.
    pub version: String,
    /// The version of the firmware set it offers, if it offers one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
}

impl Channel {
    /// Reads a channel's file, which must be the channel `name`'s.
    ///
    /// # Errors
    ///
    /// If it is not a channel's file, or is another channel's.
    pub fn parse(bytes: &[u8], name: &str) -> Result<Channel, String> {
        let channel: Channel = serde_json::from_slice(bytes)
            .map_err(|err| format!("the {name} channel's file is malformed: {err}"))?;
        if channel.channel != name {
            return Err(format!("the {name} channel's file is the {} channel's", channel.channel));
        }
        Ok(channel)
    }

    /// The file as it is signed.
    ///
    /// # Panics
    ///
    /// Never: its fields are all JSON's.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(self).expect("a channel is JSON");
        bytes.push(b'\n');
        bytes
    }
}

/// What the repository's metadata says now.
struct Current {
    /// Every target, by path, as the newest targets list it.
    targets: BTreeMap<String, Value>,
    /// The newest targets', snapshot's and timestamp's versions, 0 for
    /// none: a repository whose snapshot and timestamp the update server
    /// signs has none here.
    targets_version: u64,
    snapshot_version: u64,
    timestamp_version: u64,
    /// The targets version the newest snapshot lists, and when that
    /// snapshot expires.
    snapshot: Option<(u64, i64)>,
    /// The rollout role's version the newest snapshot lists, if it lists
    /// one (ADR 0469).
    rollout_listed: Option<u64>,
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    // Whole or not at all, for a server that serves it as it changes; and
    // a new file, never the old one written over, which a copy of the
    // folder made of hard links may share.
    let partial = path.with_extension("partial");
    std::fs::write(&partial, bytes)
        .and_then(|()| std::fs::rename(&partial, path))
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// The version of the metadata file `name` that `signed` lists in its
/// `meta`.
fn listed_version(signed: &Value, name: &str) -> Option<u64> {
    signed["signed"]["meta"][name]["version"].as_u64()
}

/// The newest version of `role`'s metadata in the folder `metadata`, by
/// the names `N.role.json`, or 0.
fn newest(metadata: &Path, role: &str) -> Result<u64, String> {
    let entries = match std::fs::read_dir(metadata) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(format!("{}: {err}", metadata.display())),
    };
    let suffix = format!(".{role}.json");
    let mut found = 0;
    for entry in entries {
        let entry = entry.map_err(|err| format!("{}: {err}", metadata.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(version) = name.strip_suffix(&suffix).and_then(|n| n.parse::<u64>().ok()) {
            found = found.max(version);
        }
    }
    Ok(found)
}

/// The version of the newest targets of the repository at `dir`, or 0
/// when it offers nothing yet.
///
/// # Errors
///
/// If its metadata folder cannot be read.
pub fn targets_version(dir: &Path) -> Result<u64, String> {
    newest(&dir.join("metadata"), "targets")
}

/// Reads what the repository at `dir` says now, if it offers anything.
fn current(dir: &Path) -> Result<Option<Current>, String> {
    let metadata = dir.join("metadata");
    let targets_version = newest(&metadata, "targets")?;
    if targets_version == 0 {
        return Ok(None);
    }
    let json = |name: String| -> Result<Value, String> {
        let path = metadata.join(&name);
        serde_json::from_slice(&read(&path)?).map_err(|err| format!("{}: {err}", path.display()))
    };
    let malformed = |name: &str| format!("{}: {name} is malformed", metadata.display());
    let snapshot_version = newest(&metadata, "snapshot")?;
    let mut rollout_listed = None;
    let snapshot = if snapshot_version == 0 {
        None
    } else {
        let snapshot = json(format!("{snapshot_version}.snapshot.json"))?;
        let lists =
            listed_version(&snapshot, "targets.json").ok_or_else(|| malformed("the snapshot"))?;
        let expires = snapshot["signed"]["expires"]
            .as_str()
            .and_then(tuf::time::parse)
            .ok_or_else(|| malformed("the snapshot"))?;
        rollout_listed = listed_version(&snapshot, &format!("{}.json", rollout::ROLE));
        Some((lists, expires))
    };
    let timestamp_version = if metadata.join("timestamp.json").exists() {
        json("timestamp.json".into())?["signed"]["version"]
            .as_u64()
            .ok_or_else(|| malformed("timestamp.json"))?
    } else {
        0
    };
    let targets = json(format!("{targets_version}.targets.json"))?;
    let targets = targets["signed"]["targets"]
        .as_object()
        .ok_or_else(|| malformed("the targets"))?
        .iter()
        .map(|(path, info)| (path.clone(), info.clone()))
        .collect();
    Ok(Some(Current {
        targets,
        targets_version,
        snapshot_version,
        timestamp_version,
        snapshot,
        rollout_listed,
    }))
}

/// Writes every root of `keys` into the metadata folder `metadata`, by
/// version, and the newest as `root.json`, leaving those already there
/// as they are. Gives whether there was a root to write.
fn write_roots(metadata: &Path, keys: &Keys) -> Result<bool, String> {
    let mut files: Vec<(String, &[u8])> = keys
        .roots()
        .iter()
        .enumerate()
        .map(|(n, root)| (format!("{}.root.json", n + 1), root.as_slice()))
        .collect();
    files.push(("root.json".into(), keys.root()));
    let mut wrote = false;
    for (name, bytes) in files {
        let path = metadata.join(name);
        if std::fs::read(&path).ok().as_deref() != Some(bytes) {
            write(&path, bytes)?;
            wrote = true;
        }
    }
    Ok(wrote)
}

/// What [`sign`] signed.
enum Signed {
    /// The targets, and every root: the update server signs the snapshot
    /// and timestamp, as these keys do not.
    Targets,
    /// The snapshot and timestamp too, of these versions.
    All { snapshot: u64, timestamp: u64 },
}

/// Signs the repository at `dir` anew at `now`: the targets `targets` as
/// the next version, if given, delegating the rollouts to the key the
/// newest root gives timestamp, and every root of `keys`; then, if `keys`
/// sign for them, the rollouts of `plans`, and the next snapshot and
/// timestamp.
fn sign(
    dir: &Path,
    keys: &Keys,
    current: Option<&Current>,
    targets: Option<&BTreeMap<String, Value>>,
    plans: Option<&mut rollout::Plans>,
    now: i64,
) -> Result<Signed, String> {
    let metadata = dir.join("metadata");
    let (targets_version, snapshot_version, timestamp_version) =
        current.map_or((0, 0, 0), |c| (c.targets_version, c.snapshot_version, c.timestamp_version));
    let (targets_version, targets_bytes) = match targets {
        Some(targets) => {
            let version = targets_version + 1;
            let mut signed = signing::targets(version, &expires(now, "targets"), targets);
            signed["delegations"] = rollout::delegation(keys.root())?;
            let bytes = repo::sign_role(&signed, keys, "targets")?;
            write(&metadata.join(format!("{version}.targets.json")), &bytes)?;
            (version, bytes)
        }
        None => (targets_version, read(&metadata.join(format!("{targets_version}.targets.json")))?),
    };
    write_roots(&metadata, keys)?;
    if !repo::ONLINE.iter().all(|role| keys.has(role)) {
        return Ok(Signed::Targets);
    }
    let mut meta = BTreeMap::from([(
        "targets.json".to_string(),
        signing::meta(targets_version, &targets_bytes),
    )]);
    if let Some(role) = sign_rollout(dir, keys, plans, now)? {
        meta.insert(format!("{}.json", rollout::ROLE), signing::meta(role.version, &role.bytes));
    }
    let snapshot_version = snapshot_version + 1;
    let snapshot = repo::sign_role(
        &signing::snapshot(snapshot_version, &expires(now, "snapshot"), &meta),
        keys,
        "snapshot",
    )?;
    write(&metadata.join(format!("{snapshot_version}.snapshot.json")), &snapshot)?;
    let timestamp =
        sign_timestamp(&metadata, keys, timestamp_version + 1, snapshot_version, &snapshot, now)?;
    Ok(Signed::All { snapshot: snapshot_version, timestamp })
}

/// The rollout role as [`sign_rollout`] left it.
struct RolloutRole {
    /// Its version.
    version: u64,
    /// Its bytes, as signed.
    bytes: Vec<u8>,
}

/// How long the rollout role must still be good for a refresh to leave
/// it as it is: two refreshes.
const ROLLOUT_MARGIN: i64 = 12 * 3600;

/// Signs the rollout of each release and firmware set a channel of the
/// repository at `dir` offers, as `plans` hold it at `now`, with the online key of `keys`
/// (ADR 0469), and the rollout role that lists them, if the targets
/// delegate one: anew when what it lists changed or it expires within
/// twelve hours. Without `plans`, it lists none, which holds back no
/// release. A release a channel offers for the first time is added to
/// `plans`, released now.
fn sign_rollout(
    dir: &Path,
    keys: &Keys,
    plans: Option<&mut rollout::Plans>,
    now: i64,
) -> Result<Option<RolloutRole>, String> {
    let Some(current) = current(dir)? else { return Ok(None) };
    let metadata = dir.join("metadata");
    let targets_bytes = read(&metadata.join(format!("{}.targets.json", current.targets_version)))?;
    let delegator = tuf::metadata::Signed::<tuf::metadata::Targets>::parse(&targets_bytes)
        .map_err(|err| format!("the targets: {err}"))?;
    if delegator
        .signed
        .delegations
        .as_ref()
        .and_then(|d| d.roles.as_ref())
        .is_none_or(|roles| !roles.iter().any(|role| role.name == rollout::ROLE))
    {
        return Ok(None);
    }
    let mut listed = BTreeMap::new();
    if let Some(plans) = plans {
        // Each release and firmware set a channel offers (ADR 0544).
        let mut offered = Vec::new();
        for name in CHANNELS {
            let Some(channel) = held_channel(dir, &current, name)? else { continue };
            let set = channel.firmware.as_deref().map(rollout::firmware_name);
            for name in std::iter::once(channel.version).chain(set) {
                if !offered.contains(&name) {
                    offered.push(name);
                }
            }
        }
        for version in offered {
            let plan = plans.releases.entry(version.clone()).or_insert(rollout::Plan {
                released: now,
                open: 0,
                paused: None,
            });
            let signed = rollout::next(&version, plan, &plans.red, now);
            plan.open = signed.wave;
            let mut bytes = serde_json::to_vec_pretty(&signed).expect("a rollout serialises");
            bytes.push(b'\n');
            let sha256 = hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref());
            write(&dir.join(format!("targets/rollout/{sha256}.{version}.json")), &bytes)?;
            listed.insert(rollout::target_path(&version), signing::file_info(&bytes));
        }
    }
    let name = |version: u64| metadata.join(format!("{version}.{}.json", rollout::ROLE));
    let version = newest(&metadata, rollout::ROLE)?;
    if version > 0 {
        let bytes = read(&name(version))?;
        let old: Value = serde_json::from_slice(&bytes)
            .map_err(|err| format!("{}: {err}", name(version).display()))?;
        let same = old["signed"]["targets"] == serde_json::json!(listed);
        let fresh = old["signed"]["expires"]
            .as_str()
            .and_then(tuf::time::parse)
            .is_some_and(|expires| expires > now + ROLLOUT_MARGIN);
        if same && fresh {
            return Ok(Some(RolloutRole { version, bytes }));
        }
    }
    let version = version + 1;
    let bytes = repo::sign_role(
        &signing::targets(version, &expires(now, rollout::ROLE), &listed),
        keys,
        "timestamp",
    )?;
    tuf::metadata::Signed::<tuf::metadata::Targets>::parse(&bytes)
        .and_then(|signed| signed.verified_by(&delegator.signed, rollout::ROLE))
        .map_err(|err| format!("the rollouts do not check against the targets: {err}"))?;
    write(&name(version), &bytes)?;
    Ok(Some(RolloutRole { version, bytes }))
}

/// Signs and writes the timestamp `version`, naming the snapshot
/// `snapshot_version`, whose bytes are `snapshot`.
fn sign_timestamp(
    metadata: &Path,
    keys: &Keys,
    version: u64,
    snapshot_version: u64,
    snapshot: &[u8],
    now: i64,
) -> Result<u64, String> {
    let timestamp = repo::sign_role(
        &signing::timestamp(version, &expires(now, "timestamp"), snapshot_version, snapshot),
        keys,
        "timestamp",
    )?;
    write(&metadata.join("timestamp.json"), &timestamp)?;
    Ok(version)
}

/// What [`add`] did.
#[derive(Debug)]
pub struct Added {
    /// The release, as read back from the repository.
    pub published: Published,
    /// How many of its files the store did not hold already.
    pub new_files: usize,
    /// Whether the repository offered it already, with the same list.
    pub already: bool,
}

/// Adds the release in `release_dir`, a repository that `make` signed
/// with `keys`, to the update repository at `dir`, made if it is not
/// there: its list among the targets, and its files in the store, each
/// once. Then signs the targets, snapshot and timestamp anew, and reads
/// the release back from the first root.
///
/// # Errors
///
/// If the release does not read back from the first root of `keys`, a
/// file of it is missing or damaged, the repository offers the version
/// already with another list (a version is never used twice), or a
/// write fails.
pub fn add(dir: &Path, keys: &Keys, release_dir: &Path, now: i64) -> Result<Added, String> {
    let first = &keys.roots()[0];
    let published = repo::open(release_dir, first, None)?;
    let release = &published.release;
    repo::check_files(release_dir, release).map_err(|problems| problems.join("\n"))?;
    let current = current(dir)?;
    let mut targets = current.as_ref().map_or_else(BTreeMap::new, |c| c.targets.clone());
    let path = repo::target_path(&release.version);
    let list_name = format!("system/{}.{}.json", published.name, release.version);
    let list = read(&release_dir.join("targets").join(&list_name))?;
    let info = signing::file_info(&list);
    if let Some(offered) = targets.get(&path) {
        if *offered != info {
            return Err(format!(
                "{} offers Dukovo {} already, with another list: a version is never used twice",
                dir.display(),
                release.version
            ));
        }
        return Ok(Added { published, new_files: 0, already: true });
    }
    let mut new_files = 0;
    let files = dir.join("files");
    std::fs::create_dir_all(&files).map_err(|err| format!("{}: {err}", files.display()))?;
    let mut seen = std::collections::HashSet::new();
    for (sha256, _) in release.files.iter().filter_map(crate::list::Entry::file) {
        let to = files.join(sha256);
        if !seen.insert(sha256) || to.exists() {
            continue;
        }
        // Each file whole or not at all: a server may be serving the store.
        let partial = files.join(format!(".{sha256}.partial"));
        let from = release_dir.join("files").join(sha256);
        std::fs::copy(&from, &partial)
            .and_then(|_| std::fs::rename(&partial, &to))
            .map_err(|err| format!("{}: {err}", to.display()))?;
        new_files += 1;
    }
    write(&dir.join("targets").join(&list_name), &list)?;
    targets.insert(path, info);
    let signed = sign(dir, keys, current.as_ref(), Some(&targets), None, now)?;
    // Signed through, it reads back here; else the update server reads it
    // back once it signs the snapshot and timestamp.
    let published = match signed {
        Signed::All { .. } => repo::open(dir, first, Some(&release.version))?,
        Signed::Targets => published,
    };
    Ok(Added { published, new_files, already: false })
}

/// A release to offer, as `./ob release build` leaves it: the tree its
/// files are in and its list, unsigned, which the three builds agree on
/// (ADR 0457).
pub struct NewRelease<'a> {
    /// The staged tree the list was made of.
    pub tree: &'a Path,
    /// The release list, as `system-release list` wrote it.
    pub list: &'a [u8],
    /// The channel that offers it from now on, one of [`CHANNELS`].
    pub channel: &'a str,
    /// The security advisories, signed in the same targets version.
    pub advisories: Option<&'a [Source]>,
}

/// What [`offer`] is about to sign, for the person who signs it to read
/// before the YubiKey asks for the touch.
#[derive(Debug)]
pub struct Proposal {
    /// The release's version.
    pub version: String,
    /// The SHA-256 of its list, which names it.
    pub name: String,
    /// The commit it was built from.
    pub commit: String,
    /// How many files it has.
    pub files: usize,
    /// Their total size in bytes.
    pub bytes: u64,
    /// The channel that will offer it.
    pub channel: String,
    /// The release that channel offers until then, if any.
    pub replaces: Option<String>,
    /// The targets version to be signed.
    pub targets_version: u64,
    /// When that version expires.
    pub expires: String,
    /// What the advisories change, when they are signed too.
    pub advised: Option<Advised>,
    /// The SHA-256 of what the signature covers, which another offer of
    /// the same release on the same server gives again: see
    /// [`signed_digest`].
    pub digest: String,
}

/// An offer made in the repository and shown, not signed yet: what
/// [`prepare`] gives and [`Prepared::sign`] signs.
pub struct Prepared {
    /// What will be signed, for the person who signs it.
    pub proposal: Proposal,
    current: Option<Current>,
    targets: BTreeMap<String, Value>,
    new_files: usize,
}

/// What [`offer`] signed.
#[derive(Debug)]
pub struct Offering {
    /// What was shown before it was signed.
    pub proposal: Proposal,
    /// How many of the release's files the store did not hold already.
    pub new_files: usize,
    /// The targets metadata as signed, whose signature Rekor records.
    pub targets: Vec<u8>,
}

/// Offers a new release in the update repository at `dir` (ADR 0457): its
/// files from `new.tree` in the store, each checked against its list as
/// it is copied, its list among the targets, and the channel `new.channel`
/// pointed at it, keeping the firmware set the channel offers, all in one
/// new version of the targets, so one touch of a YubiKey. `confirm` is
/// shown what will be signed first, and nothing is signed unless it says
/// yes. The targets are then checked against the newest root; with keys
/// that sign the snapshot and timestamp too, the release is read back
/// from the first root.
///
/// # Errors
///
/// If the list is not one `system-release list` writes, the repository
/// offers this version or a newer one already (a version is never used
/// twice, and a channel never goes back), a file of the tree is not what
/// the list says, `confirm` says no, a signature fails, or a write fails.
pub fn offer(
    dir: &Path,
    keys: &Keys,
    new: &NewRelease,
    now: i64,
    confirm: impl FnOnce(&Proposal) -> Result<(), String>,
) -> Result<Offering, String> {
    let prepared = prepare(dir, new, now)?;
    confirm(&prepared.proposal)?;
    prepared.sign(dir, keys, now)
}

/// The first half of [`offer`]: the release's files in the store of the
/// repository at `dir`, its list and the channel's move among the targets
/// to be signed, and what signing them will mean, with nothing signed.
///
/// # Errors
///
/// As [`offer`]'s, but for the signature.
pub fn prepare(dir: &Path, new: &NewRelease, now: i64) -> Result<Prepared, String> {
    let release = Release::parse(new.list)?;
    if release.to_bytes() != new.list {
        return Err("the release list is not as system-release writes one: it was changed".into());
    }
    if !CHANNELS.contains(&new.channel) {
        return Err(format!("no channel called {}; they are {}", new.channel, CHANNELS.join(", ")));
    }
    let current = current(dir)?;
    let mut targets = current.as_ref().map_or_else(BTreeMap::new, |c| c.targets.clone());
    newer_than_offered(&targets, &release.version)?;
    let held = match &current {
        Some(current) => held_channel(dir, current, new.channel)?,
        None => None,
    };
    let new_files = crate::store::Store::at(&dir.join("files")).add_tree(new.tree, &release)?;
    let path = repo::target_path(&release.version);
    write(&repo::target_file(dir, &path, new.list), new.list)?;
    targets.insert(path, signing::file_info(new.list));
    let channel = Channel {
        channel: new.channel.into(),
        version: release.version.clone(),
        firmware: held.as_ref().and_then(|held| held.firmware.clone()),
    };
    let bytes = channel.to_bytes();
    write(&repo::target_file(dir, &channel_path(new.channel), &bytes), &bytes)?;
    targets.insert(channel_path(new.channel), signing::file_info(&bytes));
    let advised = new.advisories.map(|s| put_advisories(dir, &mut targets, s)).transpose()?;
    let targets_version = current.as_ref().map_or(0, |c| c.targets_version) + 1;
    let digest = signed_digest(&release.version, targets_version, &targets, &repo::roots_in(dir)?)?;
    let proposal = Proposal {
        name: hex(ring::digest::digest(&ring::digest::SHA256, new.list).as_ref()),
        commit: release.commit.clone(),
        files: release.files.iter().filter(|e| e.file().is_some()).count(),
        bytes: release.bytes(),
        channel: new.channel.into(),
        replaces: held.map(|held| held.version),
        targets_version,
        expires: expires(now, "targets"),
        advised,
        version: release.version.clone(),
        digest,
    };
    Ok(Prepared { proposal, current, targets, new_files })
}

impl Prepared {
    /// The digest the review of this offer saw when it was made with the
    /// list `reviewed` in place of the one offered: [`Proposal::digest`]
    /// of the same repository, channel and advisories. `ob release sign
    /// --preview` reviews the list the three builds agreed on, and
    /// `--expect` offers it once its boot programs are signed for Secure
    /// Boot, which changes their hashes and so the list (ADR 0966); the
    /// caller checks that the two lists differ in nothing else
    /// ([`crate::secure_boot::beyond_signatures`]).
    ///
    /// # Errors
    ///
    /// If `reviewed` is not a release list of the version offered, or the
    /// repository's roots cannot be read.
    pub fn digest_as_reviewed(&self, dir: &Path, reviewed: &[u8]) -> Result<String, String> {
        let release = Release::parse(reviewed)?;
        if release.version != self.proposal.version {
            return Err(format!(
                "the release reviewed is Dukovo {}, not {}, the one offered",
                release.version, self.proposal.version
            ));
        }
        let mut targets = self.targets.clone();
        targets.insert(repo::target_path(&release.version), signing::file_info(reviewed));
        signed_digest(
            &release.version,
            self.proposal.targets_version,
            &targets,
            &repo::roots_in(dir)?,
        )
    }

    /// Signs the targets [`prepare`] made in the repository at `dir`, as
    /// the second half of [`offer`].
    ///
    /// # Errors
    ///
    /// If a signature fails, the targets do not check, or a write fails.
    pub fn sign(self, dir: &Path, keys: &Keys, now: i64) -> Result<Offering, String> {
        let Prepared { mut proposal, current, targets, new_files } = self;
        let signed = sign(dir, keys, current.as_ref(), Some(&targets), None, now)?;
        let version = proposal.targets_version;
        let metadata = read(&dir.join(format!("metadata/{version}.targets.json")))?;
        signed_as_shown(&metadata, keys, &targets)?;
        if let Signed::All { .. } = signed {
            repo::open(dir, &keys.roots()[0], Some(&proposal.version))?;
        }
        if let Some(advised) = proposal.advised.as_mut() {
            advised.signed = true;
        }
        Ok(Offering { proposal, new_files, targets: metadata })
    }
}

/// The SHA-256 of what an offer of `version` signs: the targets, as
/// `targets_version`, and the roots of the repository (`roots`, from the
/// first), which a root added with the release is among. It leaves out
/// the time the targets expire, which moves with the clock, so that an
/// offer made again a minute later on the same server has the same
/// digest, and one made after the server served anything new has another
/// (`ob release sign --expect`, ADR 0783).
///
/// # Errors
///
/// If the targets cannot be written as JSON.
pub fn signed_digest(
    version: &str,
    targets_version: u64,
    targets: &BTreeMap<String, Value>,
    roots: &[Vec<u8>],
) -> Result<String, String> {
    let roots: Vec<String> = roots
        .iter()
        .map(|root| hex(ring::digest::digest(&ring::digest::SHA256, root).as_ref()))
        .collect();
    let signed = serde_json::json!({
        "format": 1,
        "version": version,
        "targets_version": targets_version,
        "targets": targets,
        "roots": roots,
    });
    let bytes = serde_json::to_vec(&signed).map_err(|err| format!("the targets: {err}"))?;
    Ok(hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref()))
}

/// Signs the targets of the repository at `dir` again, as they are, as
/// their next version, with `keys` under their newest root, and gives
/// that version, or `None` when the repository offers nothing yet: after
/// a new root, so that what the repository offers is signed by a key that
/// root names and its rollouts are delegated to the keys it names for
/// timestamp (ADR 0780). It changes nothing a machine is offered.
///
/// # Errors
///
/// If the targets cannot be signed or do not check against the newest
/// root.
pub fn sign_targets_again(dir: &Path, keys: &Keys, now: i64) -> Result<Option<u64>, String> {
    let Some(current) = current(dir)? else { return Ok(None) };
    let version = current.targets_version + 1;
    sign(dir, keys, Some(&current), Some(&current.targets), None, now)?;
    let metadata = read(&dir.join(format!("metadata/{version}.targets.json")))?;
    signed_as_shown(&metadata, keys, &current.targets)?;
    Ok(Some(version))
}

/// Refuses `version` unless it is newer than every release `targets`
/// offer: a version is never used twice, even after a pull, and a channel
/// never goes back (ADR 0450).
fn newer_than_offered(targets: &BTreeMap<String, Value>, version: &str) -> Result<(), String> {
    let new = Version::parse(version).ok_or_else(|| format!("{version} is not a version"))?;
    for path in targets.keys() {
        let Some(offered) = path.strip_prefix("system/").and_then(|p| p.strip_suffix(".json"))
        else {
            continue;
        };
        if Version::parse(offered).is_none_or(|offered| offered >= new) {
            return Err(format!(
                "the repository offers Dukovo {offered} already, and {version} is not newer: a \
                 version is never used twice"
            ));
        }
    }
    Ok(())
}

/// Checks that `metadata`, the targets just signed, are `targets`, signed
/// as the newest root of `keys` asks.
fn signed_as_shown(
    metadata: &[u8],
    keys: &Keys,
    targets: &BTreeMap<String, Value>,
) -> Result<(), String> {
    use tuf::metadata::{Root, Signed as Metadata, Targets};
    let root = Metadata::<Root>::parse(keys.root()).map_err(|err| format!("the root: {err}"))?;
    let signed =
        Metadata::<Targets>::parse(metadata).map_err(|err| format!("the targets: {err}"))?;
    signed.verified_by(&root.signed, "targets").map_err(|err| format!("the targets: {err}"))?;
    let listed: Value = serde_json::from_slice(metadata).map_err(|err| err.to_string())?;
    if listed["signed"]["targets"] != serde_json::to_value(targets).map_err(|e| e.to_string())? {
        return Err("the targets signed are not the ones shown".into());
    }
    Ok(())
}

/// Points the channel `channel` of the repository at `dir` at its release
/// `version`, keeping the firmware set it offers, and signs the targets,
/// snapshot and timestamp anew.
///
/// # Errors
///
/// If `channel` is not one of [`CHANNELS`], the repository does not offer
/// `version`, or a write fails.
pub fn set_channel(
    dir: &Path,
    keys: &Keys,
    channel: &str,
    version: &str,
    now: i64,
) -> Result<(), String> {
    set_channel_with(dir, keys, channel, version, None, now).map(|_| ())
}

/// [`set_channel`], with the security advisories `advisories` among the
/// targets it signs, as [`set_advisories`] puts them: one new version of
/// the targets, so one touch of the hardware keys. Gives what the
/// advisories changed, when they were given.
///
/// # Errors
///
/// As [`set_channel`], or if an advisory cannot be written.
pub fn set_channel_with(
    dir: &Path,
    keys: &Keys,
    channel: &str,
    version: &str,
    advisories: Option<&[Source]>,
    now: i64,
) -> Result<Option<Advised>, String> {
    if !CHANNELS.contains(&channel) {
        return Err(format!("no channel called {channel}; they are {}", CHANNELS.join(", ")));
    }
    let current = current(dir)?.ok_or_else(|| format!("{} offers no release", dir.display()))?;
    if !current.targets.contains_key(&repo::target_path(version)) {
        return Err(format!("{} does not offer Dukovo {version}", dir.display()));
    }
    let firmware = held_channel(dir, &current, channel)?.and_then(|held| held.firmware);
    let channel = Channel { channel: channel.into(), version: version.into(), firmware };
    write_channel(dir, keys, &current, &channel, advisories, now)
}

/// Points the channel `channel` of the repository at `dir`, which offers
/// a release already, at its firmware set `firmware`, or at none, and
/// signs the targets, snapshot and timestamp anew (ADR 0468).
///
/// # Errors
///
/// If the channel offers no release yet, the repository does not offer
/// the set, or a write fails.
pub fn set_channel_firmware(
    dir: &Path,
    keys: &Keys,
    channel: &str,
    firmware: Option<&str>,
    now: i64,
) -> Result<(), String> {
    set_channel_firmware_with(dir, keys, channel, firmware, None, now).map(|_| ())
}

/// [`set_channel_firmware`], with the security advisories `advisories`
/// signed in the same targets version, as [`set_channel_with`] does.
///
/// # Errors
///
/// As [`set_channel_firmware`], or if an advisory cannot be written.
pub fn set_channel_firmware_with(
    dir: &Path,
    keys: &Keys,
    channel: &str,
    firmware: Option<&str>,
    advisories: Option<&[Source]>,
    now: i64,
) -> Result<Option<Advised>, String> {
    let current = current(dir)?.ok_or_else(|| format!("{} offers no release", dir.display()))?;
    let held = held_channel(dir, &current, channel)?.ok_or_else(|| {
        format!("the {channel} channel of {} offers no release yet", dir.display())
    })?;
    if let Some(version) = firmware
        && !current.targets.contains_key(&firmware::target_path(version))
    {
        return Err(format!("{} does not offer firmware {version}", dir.display()));
    }
    let channel = Channel { firmware: firmware.map(String::from), ..held };
    write_channel(dir, keys, &current, &channel, advisories, now)
}

/// Writes `channel`'s file among the targets of the repository at `dir`,
/// and signs them anew, with the advisories `advisories`, if given.
fn write_channel(
    dir: &Path,
    keys: &Keys,
    current: &Current,
    channel: &Channel,
    advisories: Option<&[Source]>,
    now: i64,
) -> Result<Option<Advised>, String> {
    let bytes = channel.to_bytes();
    let name = hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref());
    write(&dir.join(format!("targets/channels/{name}.{}.json", channel.channel)), &bytes)?;
    let mut targets = current.targets.clone();
    targets.insert(channel_path(&channel.channel), signing::file_info(&bytes));
    let mut advised =
        advisories.map(|sources| put_advisories(dir, &mut targets, sources)).transpose()?;
    sign(dir, keys, Some(current), Some(&targets), None, now)?;
    if let Some(advised) = advised.as_mut() {
        advised.signed = true;
    }
    Ok(advised)
}

/// What [`set_advisories`] did to the advisories among the targets.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Advised {
    /// How many advisories the repository offers now.
    pub count: usize,
    /// The ids offered now that were not before.
    pub added: Vec<String>,
    /// The ids offered before and now, whose file is another.
    pub changed: Vec<String>,
    /// The ids offered before and not now.
    pub removed: Vec<String>,
    /// Whether the targets were signed anew: [`set_advisories`] signs
    /// nothing when they held these advisories already.
    pub signed: bool,
}

/// The targets under `advisories/`.
fn advisory_targets(targets: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    targets
        .iter()
        .filter(|(path, _)| path.starts_with("advisories/"))
        .map(|(path, info)| (path.clone(), info.clone()))
        .collect()
}

/// Makes the advisories among `targets` those of `sources` and no others:
/// each advisory's file and the index that lists them are written under
/// their hash among the files of `dir`, and are a target each. An
/// advisory that is not in `sources` leaves the targets.
fn put_advisories(
    dir: &Path,
    targets: &mut BTreeMap<String, Value>,
    sources: &[Source],
) -> Result<Advised, String> {
    let before = advisory_targets(targets);
    targets.retain(|path, _| !path.starts_with("advisories/"));
    let index = advisory::Index::of(sources).to_bytes();
    let mut files = vec![(advisory::INDEX_TARGET.to_string(), "index.json", index.as_slice())];
    for source in sources {
        files.push((
            advisory::target_path(&source.advisory.id),
            source.file.as_str(),
            source.bytes.as_slice(),
        ));
    }
    for (path, name, bytes) in files {
        let sha256 = hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref());
        let file = dir.join(format!("targets/advisories/{sha256}.{name}"));
        // Named by its hash: a file there is this one.
        if !file.exists() {
            write(&file, bytes)?;
        }
        targets.insert(path, signing::file_info(bytes));
    }
    let now = advisory_targets(targets);
    let id_of = |path: &String| advisory::id_of_target(path).map(str::to_string);
    let mut advised = Advised::default();
    for (path, info) in &now {
        let Some(id) = id_of(path) else { continue };
        advised.count += 1;
        match before.get(path) {
            None => advised.added.push(id),
            Some(old) if old != info => advised.changed.push(id),
            Some(_) => {}
        }
    }
    advised.removed =
        before.keys().filter(|path| !now.contains_key(*path)).filter_map(id_of).collect();
    Ok(advised)
}

/// Signs the security advisories `sources` as targets of the repository at
/// `dir`, in one new version of the targets (ADR 0534): the index
/// `advisories/index.json`, which lists them, and `advisories/<id>.json`
/// for each, written under their hash like every target. An advisory that
/// is not in `sources` leaves the targets, and sources that are those the
/// targets hold already sign nothing new. The repository need not offer a
/// release yet.
///
/// # Errors
///
/// If a file cannot be written or the repository's metadata cannot be
/// read.
pub fn set_advisories(
    dir: &Path,
    keys: &Keys,
    sources: &[Source],
    now: i64,
) -> Result<Advised, String> {
    let current = current(dir)?;
    let mut targets = current.as_ref().map_or_else(BTreeMap::new, |c| c.targets.clone());
    let mut advised = put_advisories(dir, &mut targets, sources)?;
    if current.as_ref().is_some_and(|c| c.targets == targets) {
        return Ok(advised);
    }
    sign(dir, keys, current.as_ref(), Some(&targets), None, now)?;
    advised.signed = true;
    Ok(advised)
}

/// The file of the channel `name` that the newest targets of the
/// repository at `dir` list, if they list one.
fn held_channel(dir: &Path, current: &Current, name: &str) -> Result<Option<Channel>, String> {
    let Some(info) = current.targets.get(&channel_path(name)) else { return Ok(None) };
    let sha256 = info["hashes"]["sha256"]
        .as_str()
        .ok_or_else(|| format!("{}: the {name} channel is listed without a hash", dir.display()))?;
    let bytes = read(&dir.join(format!("targets/channels/{sha256}.{name}.json")))?;
    Channel::parse(&bytes, name).map(Some)
}

/// The releases the channels of the repository at `dir` offer, each with
/// the time `plans` say a channel first offered it: what the canaries'
/// rule on a release not taken needs (ADR 0533). A release the plans do
/// not know yet was not offered long enough to judge, and one the release
/// keys withdrew is never staged, so a canary that did not take it is
/// not behind. Firmware sets are left out. None for a repository that
/// offers nothing.
///
/// # Errors
///
/// If the repository's metadata cannot be read.
pub fn offers(dir: &Path, plans: &rollout::Plans) -> Result<Vec<canary::Offer>, String> {
    let Some(current) = current(dir)? else { return Ok(Vec::new()) };
    let mut offers = Vec::new();
    for name in CHANNELS {
        let Some(channel) = held_channel(dir, &current, name)? else { continue };
        let withdrawn = current.targets.contains_key(&rollout::withdrawal_path(&channel.version));
        if let Some(plan) = plans.releases.get(&channel.version).filter(|_| !withdrawn) {
            offers.push(canary::Offer {
                channel: name.to_string(),
                version: channel.version,
                since: plan.released,
            });
        }
    }
    Ok(offers)
}

/// What [`add_firmware`] did.
#[derive(Debug)]
pub struct AddedFirmware {
    /// The set, as signed.
    pub set: Set,
    /// How many of its files the store did not hold already.
    pub new_files: usize,
    /// Whether the repository offered it already, with the same list.
    pub already: bool,
}

/// One file to add to a firmware set: where it is, how it is loaded and
/// its license.
pub struct FirmwareFile<'a> {
    /// The file.
    pub path: &'a Path,
    /// How it is loaded.
    pub load: Load,
    /// Its license, as an SPDX expression.
    pub license: &'a str,
}

/// Adds the firmware set `version` of `files` to the update repository
/// at `dir`, made if it is not there: its list among the targets, signed
/// with `keys` as a release's is, and its files in the store, each once,
/// each named in the list by its file name (ADR 0468).
///
/// # Errors
///
/// If a file cannot be read, the set does not check, the repository
/// offers the version already with another list (a version is never
/// used twice), or a write fails.
pub fn add_firmware(
    dir: &Path,
    keys: &Keys,
    version: &str,
    files: &[FirmwareFile<'_>],
    now: i64,
) -> Result<AddedFirmware, String> {
    let mut listed = Vec::new();
    for file in files {
        let name = file
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| format!("{}: not a file", file.path.display()))?;
        let size = std::fs::metadata(file.path)
            .map_err(|err| format!("{}: {err}", file.path.display()))?
            .len();
        listed.push(firmware::File {
            name,
            load: file.load,
            sha256: sha256_file(file.path)?,
            size,
            license: file.license.to_string(),
        });
    }
    let set = Set { firmware: version.to_string(), files: listed };
    set.check()?;
    let list = set.to_bytes();
    let info = signing::file_info(&list);
    let current = current(dir)?;
    let mut targets = current.as_ref().map_or_else(BTreeMap::new, |c| c.targets.clone());
    let path = firmware::target_path(version);
    if let Some(offered) = targets.get(&path) {
        if *offered != info {
            return Err(format!(
                "{} offers firmware {version} already, with another list: a version is never \
                 used twice",
                dir.display()
            ));
        }
        return Ok(AddedFirmware { set, new_files: 0, already: true });
    }
    let store = dir.join("files");
    std::fs::create_dir_all(&store).map_err(|err| format!("{}: {err}", store.display()))?;
    let mut new_files = 0;
    for (file, listed) in files.iter().zip(&set.files) {
        let to = store.join(&listed.sha256);
        if to.exists() {
            continue;
        }
        let partial = store.join(format!(".{}.partial", listed.sha256));
        if copy_hashing(file.path, &partial)? != listed.sha256 {
            let _ = std::fs::remove_file(&partial);
            return Err(format!("{}: it changed while it was read", file.path.display()));
        }
        std::fs::rename(&partial, &to).map_err(|err| format!("{}: {err}", to.display()))?;
        new_files += 1;
    }
    let sha256 = hex(ring::digest::digest(&ring::digest::SHA256, &list).as_ref());
    write(&dir.join(format!("targets/firmware/{sha256}.{version}.json")), &list)?;
    targets.insert(path, info);
    sign(dir, keys, current.as_ref(), Some(&targets), None, now)?;
    Ok(AddedFirmware { set, new_files, already: false })
}

/// Withdraws the release `version` of the repository at `dir` (ADR
/// 0469): a withdrawal signed with `keys` among the targets, which every
/// machine reads before it stages the release, and the version is never
/// used again.
///
/// # Errors
///
/// If the repository does not offer the release, withdrew it already
/// for another reason, or a write fails.
pub fn withdraw(
    dir: &Path,
    keys: &Keys,
    version: &str,
    reason: &str,
    advice: rollout::Advice,
    now: i64,
) -> Result<(), String> {
    let withdrawal = rollout::Withdrawal { release: version.into(), reason: reason.into(), advice };
    let bytes = withdrawal.to_bytes();
    rollout::Withdrawal::parse(&bytes)?;
    let current = current(dir)?;
    let mut targets = current.as_ref().map_or_else(BTreeMap::new, |c| c.targets.clone());
    if !targets.contains_key(&repo::target_path(version)) {
        return Err(format!("{} does not offer Dukovo {version}", dir.display()));
    }
    let path = rollout::withdrawal_path(version);
    let info = signing::file_info(&bytes);
    match targets.get(&path) {
        Some(signed) if *signed == info => return Ok(()),
        Some(_) => return Err(format!("{} withdrew Dukovo {version} already", dir.display())),
        None => {}
    }
    let sha256 = hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref());
    write(&dir.join(format!("targets/withdrawn/{sha256}.{version}.json")), &bytes)?;
    targets.insert(path, info);
    sign(dir, keys, current.as_ref(), Some(&targets), None, now)?;
    Ok(())
}

/// What [`refresh`] signed.
#[derive(Debug, PartialEq, Eq)]
pub enum Refreshed {
    /// A timestamp alone, of this version: the snapshot lists the newest
    /// targets and is good for two more days.
    Timestamp(u64),
    /// A snapshot and a timestamp, of these versions.
    All {
        /// The snapshot's version.
        snapshot: u64,
        /// The timestamp's version.
        timestamp: u64,
    },
}

/// How long a snapshot must still be good for a refresh to sign a
/// timestamp alone, as the catalog's (ADR 0382).
const SNAPSHOT_MARGIN: i64 = 2 * 86_400;

/// Signs the repository at `dir` again as of `now`, the targets as they
/// are: a timestamp alone while the snapshot lists the newest targets,
/// is good for two more days and no new root has replaced a key, or else
/// a snapshot and a timestamp, as the update server does every six hours
/// with `keys`, its online key.
///
/// # Errors
///
/// If the repository offers nothing, `keys` do not sign for snapshot and
/// timestamp, or a write fails.
pub fn refresh(
    dir: &Path,
    keys: &Keys,
    mut plans: Option<&mut rollout::Plans>,
    now: i64,
) -> Result<Refreshed, String> {
    let current = current(dir)?.ok_or_else(|| format!("{} offers no release", dir.display()))?;
    for role in repo::ONLINE {
        keys.signer(role)?;
    }
    let metadata = dir.join("metadata");
    let new_root = write_roots(&metadata, keys)?;
    let rollout = sign_rollout(dir, keys, plans.as_deref_mut(), now)?;
    let rollout_listed =
        rollout.as_ref().is_none_or(|role| current.rollout_listed == Some(role.version));
    if let Some((lists, expires)) = current.snapshot
        && lists == current.targets_version
        && expires > now + SNAPSHOT_MARGIN
        && !new_root
        && rollout_listed
    {
        let snapshot = read(&metadata.join(format!("{}.snapshot.json", current.snapshot_version)))?;
        let version = sign_timestamp(
            &metadata,
            keys,
            current.timestamp_version + 1,
            current.snapshot_version,
            &snapshot,
            now,
        )?;
        return Ok(Refreshed::Timestamp(version));
    }
    match sign(dir, keys, Some(&current), None, plans, now)? {
        Signed::All { snapshot, timestamp } => Ok(Refreshed::All { snapshot, timestamp }),
        Signed::Targets => Err("these keys do not sign for snapshot and timestamp".into()),
    }
}

/// What [`publish`] published.
#[derive(Debug)]
pub struct Deployed {
    /// The versions of every release offered, oldest first.
    pub releases: Vec<String>,
    /// The versions of every firmware set offered, oldest first.
    pub firmware: Vec<String>,
    /// Each channel, and the release and firmware set it offers.
    pub channels: Vec<Channel>,
    /// Every security advisory offered, by id (ADR 0534).
    pub advisories: Vec<advisory::Entry>,
    /// How many files of the deploy the store did not hold already.
    pub new_files: usize,
    /// How the repository was signed.
    pub signed: Refreshed,
}

/// Publishes what a deploy left in `incoming` into the update server's
/// repository at `dir`, with its online key `secret` (ADR 0467): the
/// roots and targets the release keys signed, the release lists and
/// channels, and the files, each checked against its SHA-256 as it is
/// copied, into a store that never replaces one. Then signs a snapshot
/// and timestamp, and reads every release and channel back as a computer
/// online does, from the first root, and checks that the store holds
/// every file each release lists, of its size.
///
/// # Errors
///
/// If a file of the deploy would replace one with other bytes (the first
/// root above all: every later root and targets must follow from it), is
/// not what its name says, the newest root does not name `secret`'s key,
/// or what was signed does not read back. What was written stays in
/// `dir`, which the server then does not serve.
pub fn publish(
    dir: &Path,
    incoming: &Path,
    secret: &[u8],
    plans: Option<&mut rollout::Plans>,
    now: i64,
) -> Result<Deployed, String> {
    take_metadata(&incoming.join("metadata"), &dir.join("metadata"))?;
    for folder in [
        "targets/system",
        "targets/firmware",
        "targets/channels",
        "targets/withdrawn",
        "targets/advisories",
    ] {
        take_named(&incoming.join(folder), &dir.join(folder), false)?;
    }
    let new_files = take_named(&incoming.join("files"), &dir.join("files"), true)?;
    let keys = server_keys(dir, secret)?;
    let first = keys.roots()[0].clone();
    let signed = refresh(dir, &keys, plans, now)?;
    let store = dir.join("files");
    let Offered { releases, firmware, channels, advisories } =
        offered(repo::read_targets(dir, &first)?, Some(&store))?;
    Ok(Deployed { releases, firmware, channels, advisories, new_files, signed })
}

/// What a repository offers, as a computer reads it.
#[derive(Debug)]
pub struct Offered {
    /// The versions of every release, oldest first.
    pub releases: Vec<String>,
    /// The versions of every firmware set, oldest first.
    pub firmware: Vec<String>,
    /// Each channel, and the release and firmware set it offers.
    pub channels: Vec<Channel>,
    /// Every security advisory, by id (ADR 0534).
    pub advisories: Vec<advisory::Entry>,
}

/// Reads the repository an update server serves at `base` as a computer
/// online does, from `root`: every release list and channel, each
/// checked (ADR 0467).
///
/// # Errors
///
/// If the client refuses what is served, a list or channel is malformed,
/// or a channel offers a release the repository does not.
pub fn served(base: &tuf::Url, root: &[u8]) -> Result<Offered, String> {
    offered(repo::read_served(base, root)?, None)
}

/// What a repository serves, for a program that shows it: the roles'
/// versions and expiry, and each release, firmware set and channel with
/// its rollout and withdrawal.
#[derive(Debug, Serialize)]
pub struct ServedStatus {
    /// The address it was read at.
    pub url: String,
    /// When it was read, in seconds since 1970.
    pub checked: i64,
    /// The roles the client trusts.
    pub roles: Vec<repo::RoleStatus>,
    /// Every release, oldest first.
    pub releases: Vec<ReleaseStatus>,
    /// Every firmware set, oldest first.
    pub firmware: Vec<FirmwareStatus>,
    /// Every channel.
    pub channels: Vec<ChannelStatus>,
    /// Every security advisory, by id (ADR 0534).
    pub advisories: Vec<advisory::Entry>,
}

/// A rollout as the update server signed it.
#[derive(Debug, Serialize)]
pub struct RolloutStatus {
    /// The highest wave open.
    pub wave: u8,
    /// Why no further wave opens, if one is held.
    pub held: Option<String>,
}

/// A withdrawal as the release keys signed it.
#[derive(Debug, Serialize)]
pub struct WithdrawnStatus {
    /// Why the release was withdrawn.
    pub reason: String,
    /// What a machine running it is told to do.
    pub advice: rollout::Advice,
}

/// A release, with its rollout, if a channel offers it, and its
/// withdrawal, if it was withdrawn.
#[derive(Debug, Serialize)]
pub struct ReleaseStatus {
    /// Its version.
    pub version: String,
    /// Its withdrawal.
    pub withdrawn: Option<WithdrawnStatus>,
    /// Its rollout.
    pub rollout: Option<RolloutStatus>,
}

/// A firmware set, with its rollout, if a channel offers it.
#[derive(Debug, Serialize)]
pub struct FirmwareStatus {
    /// Its version.
    pub version: String,
    /// Its rollout.
    pub rollout: Option<RolloutStatus>,
}

/// A channel and what it offers.
#[derive(Debug, Serialize)]
pub struct ChannelStatus {
    /// Its name.
    pub channel: String,
    /// The version of the release it offers.
    pub version: String,
    /// The version of the firmware set it offers, if any.
    pub firmware: Option<String>,
}

/// Reads the repository an update server serves at `base` as [`served`]
/// does, and also each role's version and expiry, the rollout of each
/// release and firmware set, and the withdrawals.
///
/// # Errors
///
/// As [`served`], or if a rollout or withdrawal is malformed.
pub fn status(base: &tuf::Url, root: &[u8]) -> Result<ServedStatus, String> {
    let read = repo::read_served_more(base, root, |targets| {
        let Ok(offered) = offered(targets.to_vec(), None) else { return Vec::new() };
        let sets = offered.firmware.iter().map(|set| rollout::firmware_name(set));
        offered
            .releases
            .iter()
            .cloned()
            .chain(sets)
            .map(|name| rollout::target_path(&name))
            .collect()
    })?;
    let rollout_of = |name: &str| -> Result<Option<RolloutStatus>, String> {
        let path = rollout::target_path(name);
        let Some((_, bytes)) = read.more.iter().find(|(p, _)| *p == path) else { return Ok(None) };
        let signed: rollout::Rollout =
            serde_json::from_slice(bytes).map_err(|err| format!("{path}: {err}"))?;
        Ok(Some(RolloutStatus { wave: signed.wave, held: signed.held }))
    };
    let mut withdrawn = BTreeMap::new();
    for (path, bytes) in read.targets.iter().filter(|(p, _)| p.starts_with("withdrawn/")) {
        let withdrawal =
            rollout::Withdrawal::parse(bytes).map_err(|err| format!("{path}: {err}"))?;
        withdrawn.insert(withdrawal.release, (withdrawal.reason, withdrawal.advice));
    }
    let offered = offered(read.targets.clone(), None)?;
    let mut releases = Vec::new();
    for version in &offered.releases {
        releases.push(ReleaseStatus {
            version: version.clone(),
            withdrawn: withdrawn.get(version).map(|(reason, advice)| WithdrawnStatus {
                reason: reason.clone(),
                advice: *advice,
            }),
            rollout: rollout_of(version)?,
        });
    }
    let mut firmware = Vec::new();
    for version in &offered.firmware {
        firmware.push(FirmwareStatus {
            version: version.clone(),
            rollout: rollout_of(&rollout::firmware_name(version))?,
        });
    }
    let channels = offered
        .channels
        .iter()
        .map(|c| ChannelStatus {
            channel: c.channel.clone(),
            version: c.version.clone(),
            firmware: c.firmware.clone(),
        })
        .collect();
    Ok(ServedStatus {
        url: base.to_string(),
        checked: tuf::time::now(),
        roles: read.roles,
        releases,
        firmware,
        channels,
        advisories: offered.advisories,
    })
}

/// The releases, firmware sets, channels and advisories among `targets`,
/// as the client read them: each list where its version says, each
/// channel offering a release and a set listed, each advisory the one its
/// path and the index say, and, with `store`, every file of every release
/// and set there, of its size.
fn offered(targets: Vec<(String, Vec<u8>)>, store: Option<&Path>) -> Result<Offered, String> {
    let advisories = advisory::check_served(&targets)?;
    let held = |sha256: &str, size: u64| {
        store.is_none_or(|store| {
            std::fs::metadata(store.join(sha256)).is_ok_and(|m| m.len() == size)
        })
    };
    let mut firmware = Vec::new();
    for (set, _) in firmware::sets(&targets)? {
        if let Some(file) = set.files.iter().find(|f| !held(&f.sha256, f.size)) {
            return Err(format!(
                "firmware {}: the store holds no file {} of {} bytes",
                set.firmware, file.sha256, file.size
            ));
        }
        firmware.push(set.firmware);
    }
    let mut releases = Vec::new();
    let mut channels = Vec::new();
    for (path, bytes) in targets {
        if let Some(name) = path.strip_prefix("channels/").and_then(|p| p.strip_suffix(".json")) {
            channels.push(Channel::parse(&bytes, name)?);
        } else if path.starts_with("system/") {
            let release = Release::parse(&bytes)?;
            if repo::target_path(&release.version) != path {
                return Err(format!("{path} holds the list of release {}", release.version));
            }
            for (sha256, size) in release
                .files
                .iter()
                .filter_map(crate::list::Entry::file)
                .filter(|_| store.is_some())
            {
                let held = store
                    .and_then(|store| std::fs::metadata(store.join(sha256)).ok())
                    .map(|m| m.len());
                if held != Some(size) {
                    return Err(format!(
                        "Dukovo {}: the store holds no file {sha256} of {size} bytes",
                        release.version
                    ));
                }
            }
            releases.push(release.version);
        }
    }
    for channel in &channels {
        if !releases.contains(&channel.version) {
            return Err(format!(
                "the {} channel offers Dukovo {}, which the repository does not",
                channel.channel, channel.version
            ));
        }
        if let Some(set) = channel.firmware.as_ref().filter(|set| !firmware.contains(set)) {
            return Err(format!(
                "the {} channel offers firmware {set}, which the repository does not",
                channel.channel
            ));
        }
    }
    releases.sort_by(|a, b| match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        _ => a.cmp(b),
    });
    Ok(Offered { releases, firmware, channels, advisories })
}

/// The update server's keys for the repository at `dir`: its online key,
/// whose secret half is `secret`, with the repository's roots.
///
/// # Errors
///
/// If the repository has no root, or the newest does not name the key
/// for snapshot and timestamp.
pub fn server_keys(dir: &Path, secret: &[u8]) -> Result<Keys, String> {
    let metadata = dir.join("metadata");
    let mut roots = Vec::new();
    for version in 1..=newest(&metadata, "root")? {
        roots.push(read(&metadata.join(format!("{version}.root.json")))?);
    }
    if roots.is_empty() {
        return Err(format!("{} has no root", dir.display()));
    }
    Keys::online(roots, secret)
}

/// Copies the roots, `N.root.json`, and targets, `N.targets.json`, from
/// the deploy's `from` into `to`; one already there must be the same
/// bytes. Nothing else of the deploy's metadata is read: the snapshot and
/// timestamp are the server's own.
fn take_metadata(from: &Path, to: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(from).map_err(|err| format!("{}: {err}", from.display()))?;
    let mut names = Vec::new();
    for entry in entries {
        let name = entry
            .map_err(|err| format!("{}: {err}", from.display()))?
            .file_name()
            .to_string_lossy()
            .into_owned();
        let numbered = |role: &str| {
            name.strip_suffix(&format!(".{role}.json"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        if numbered("root") || numbered("targets") {
            names.push(name);
        }
    }
    names.sort();
    for name in names {
        let bytes = read(&from.join(&name))?;
        let path = to.join(&name);
        match std::fs::read(&path) {
            Ok(held) if held == bytes => {}
            Ok(_) if name == "1.root.json" => {
                return Err(
                    "1.root.json is not the first root this server published; nothing was \
                     published"
                        .into(),
                );
            }
            Ok(_) => {
                return Err(format!(
                    "{name} is not the {name} this server published; nothing was published"
                ));
            }
            Err(_) => write(&path, &bytes)?,
        }
    }
    let newest = newest(to, "root")?;
    if newest > 0 {
        let root = read(&to.join(format!("{newest}.root.json")))?;
        write_if_changed(&to.join("root.json"), &root)?;
    }
    Ok(())
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if std::fs::read(path).ok().as_deref() == Some(bytes) { Ok(()) } else { write(path, bytes) }
}

/// Copies each file in the deploy's folder `from` that `to` does not hold
/// yet, named by its SHA-256 (`sha256` for the store, `sha256.rest` for a
/// list or a channel), checked against it as it is copied. Gives how
/// many were copied; none is ever replaced.
fn take_named(from: &Path, to: &Path, store: bool) -> Result<usize, String> {
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(format!("{}: {err}", from.display())),
    };
    std::fs::create_dir_all(to).map_err(|err| format!("{}: {err}", to.display()))?;
    let mut copied = 0;
    for entry in entries {
        let entry = entry.map_err(|err| format!("{}: {err}", from.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let sha256 = if store { name.as_str() } else { name.split('.').next().unwrap_or("") };
        let named = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        // Lists and channels are written `.json`, and only so.
        let json = Path::new(&name).extension().is_some_and(|ext| ext == "json");
        if !named || (!store && !json) {
            return Err(format!("{}: {name} is not part of a deploy", from.display()));
        }
        let path = to.join(&name);
        if path.exists() {
            continue;
        }
        let partial = to.join(format!(".{name}.partial"));
        let found = copy_hashing(&entry.path(), &partial)?;
        if found != sha256 {
            let _ = std::fs::remove_file(&partial);
            return Err(format!("{}: {name} is not the file its name says", from.display()));
        }
        std::fs::rename(&partial, &path).map_err(|err| format!("{}: {err}", path.display()))?;
        copied += 1;
    }
    Ok(copied)
}

/// Copies `from` to `to`, giving its SHA-256 in hex.
fn copy_hashing(from: &Path, to: &Path) -> Result<String, String> {
    use std::io::{Read as _, Write as _};
    let mut source =
        std::fs::File::open(from).map_err(|err| format!("{}: {err}", from.display()))?;
    let mut out = std::fs::File::create(to).map_err(|err| format!("{}: {err}", to.display()))?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0; 1 << 16];
    loop {
        let n = source.read(&mut buffer).map_err(|err| format!("{}: {err}", from.display()))?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(|err| format!("{}: {err}", to.display()))?;
    }
    out.sync_all().map_err(|err| format!("{}: {err}", to.display()))?;
    Ok(hex(digest.finish().as_ref()))
}

/// What [`pack`] wrote.
#[derive(Debug)]
pub struct Packed {
    /// The release.
    pub published: Published,
    /// How many of its files the update file holds, each once.
    pub files: usize,
    /// The update file's length in bytes.
    pub bytes: u64,
}

/// Writes the release `version` of the repository at `dir` as an update
/// file at `out`: the repository's metadata, every root included, the
/// release's list and every file it lists, once each, in an order that
/// is always the same. The release is read from `root` first.
///
/// # Errors
///
/// If the release does not read back from `root`, a file is missing, or
/// a write fails.
pub fn pack(dir: &Path, root: &[u8], version: &str, out: &Path) -> Result<Packed, String> {
    let published = repo::open(dir, root, Some(version))?;
    let release = &published.release;
    let current = current(dir)?.ok_or_else(|| format!("{} offers no release", dir.display()))?;
    let mut roots: Vec<(u64, String)> = std::fs::read_dir(dir.join("metadata"))
        .map_err(|err| format!("{}: {err}", dir.join("metadata").display()))?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name.strip_suffix(".root.json")?.parse().ok()?;
            Some((version, name))
        })
        .collect();
    roots.sort();
    let mut metadata: Vec<String> = roots.into_iter().map(|(_, name)| name).collect();
    metadata.extend([
        "root.json".to_string(),
        "timestamp.json".to_string(),
        format!("{}.snapshot.json", current.snapshot_version),
        format!("{}.targets.json", current.targets_version),
    ]);
    let list = format!("system/{}.{}.json", published.name, release.version);
    let mut files: Vec<(&str, u64)> =
        release.files.iter().filter_map(crate::list::Entry::file).collect();
    files.sort_unstable();
    files.dedup();

    let partial = out.with_extension("partial");
    let mtime = tuf::time::parse(&release.built).map_or(0, |s| u64::try_from(s).unwrap_or(0));
    let file =
        std::fs::File::create(&partial).map_err(|err| format!("{}: {err}", partial.display()))?;
    let mut writer = Writer::new(std::io::BufWriter::new(file), mtime);
    type Out = Writer<std::io::BufWriter<std::fs::File>>;
    let add = |writer: &mut Out, name: String, path: PathBuf| -> Result<(), String> {
        let mut source =
            std::fs::File::open(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let size = source.metadata().map_err(|err| format!("{}: {err}", path.display()))?.len();
        writer.file(&name, size, &mut source).map_err(|err| format!("{}: {err}", out.display()))
    };
    for folder in ["metadata", "targets", "targets/system", "files"] {
        writer.folder(folder)?;
    }
    for name in &metadata {
        add(&mut writer, format!("metadata/{name}"), dir.join("metadata").join(name))?;
    }
    add(&mut writer, format!("targets/{list}"), dir.join("targets").join(&list))?;
    for (sha256, _) in &files {
        add(&mut writer, format!("files/{sha256}"), dir.join("files").join(sha256))?;
    }
    writer.finish()?;
    std::fs::rename(&partial, out).map_err(|err| format!("{}: {err}", out.display()))?;
    let bytes = std::fs::metadata(out).map_err(|err| format!("{}: {err}", out.display()))?.len();
    // Read back as a computer would.
    let (again, archive) = open_file(out, root, Some(version))?;
    if again.release != published.release {
        return Err(format!("{}: the release read back is not the one written", out.display()));
    }
    check_archive(&archive, &published.release).map_err(|problems| problems.join("\n"))?;
    let files = files.len();
    Ok(Packed { published, files, bytes })
}

/// Reads the update file at `file` with the TUF client from `root`, the
/// root this computer trusts, offline, as an install stick's release is
/// read: the release of `version`, or the only one there. Gives the
/// release and the archive to copy its files from.
///
/// # Errors
///
/// If it is not an update file, or its release does not read from
/// `root`, in words for the person installing.
pub fn open_file(
    file: &Path,
    root: &[u8],
    version: Option<&str>,
) -> Result<(Published, Archive), String> {
    let archive = Archive::open(file)?;
    if let Some(name) =
        archive.names().find(|name| !FOLDERS.iter().any(|f| name.starts_with(&format!("{f}/"))))
    {
        return Err(format!("{}: {name} is not part of an update file", file.display()));
    }
    // The repository's metadata names every release it offers; the file
    // holds the list of one, which is the one to open unless another is
    // asked for.
    let held = archive
        .names()
        .filter_map(|name| name.strip_prefix("targets/system/")?.strip_suffix(".json"))
        .filter_map(|name| Some(name.split_once('.')?.1.to_string()))
        .collect::<Vec<_>>();
    let version = match (version, held.as_slice()) {
        (Some(version), _) => Some(version.to_string()),
        (None, [one]) => Some(one.clone()),
        (None, _) => None,
    };
    let work = repo::scratch_dir();
    let opened = (|| {
        archive.unpack("metadata", &work)?;
        archive.unpack("targets", &work)?;
        repo::open(&work, root, version.as_deref())
    })();
    let _ = std::fs::remove_dir_all(&work);
    let published = opened.map_err(|err| {
        format!("{}: {}", file.display(), err.replace(&format!("{}: ", work.display()), ""))
    })?;
    Ok((published, archive))
}

/// Checks every file of `release` in the update file `archive`: there,
/// of its size and SHA-256.
///
/// # Errors
///
/// Each file that is missing or damaged, by its path in the release.
pub fn check_archive(archive: &Archive, release: &Release) -> Result<Checked, Vec<String>> {
    let mut problems = Vec::new();
    let mut checked = std::collections::HashMap::new();
    let (mut files, mut bytes) = (0, 0);
    for entry in &release.files {
        let Some((sha256, size)) = entry.file() else { continue };
        files += 1;
        bytes += size;
        let name = format!("files/{sha256}");
        let result = checked.entry(sha256).or_insert_with(|| match archive.size(&name) {
            None => Err("missing".to_string()),
            Some(found) if found != size => Err(format!("{found} bytes, not {size}")),
            Some(_) => match archive.sha256(&name) {
                Ok(found) if found == sha256 => Ok(()),
                Ok(_) => Err("damaged: its SHA-256 differs".to_string()),
                Err(err) => Err(err),
            },
        });
        if let Err(why) = result {
            problems.push(format!("/system/{}: {why}", entry.path));
        }
    }
    if problems.is_empty() { Ok(Checked { files, bytes }) } else { Err(problems) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The target `path` of the repository at `dir`, found through the
    /// delegations as a computer finds it, from `root`.
    fn delegated(dir: &Path, root: &[u8], path: &str) -> Option<Vec<u8>> {
        let work = repo::scratch_dir();
        tuf::init(&work, root).unwrap();
        let base =
            tuf::Url::parse(&format!("file://{}/", std::path::absolute(dir).unwrap().display()))
                .unwrap();
        let mut updater = tuf::Updater::new(
            &work,
            &base.resolve("metadata/").unwrap(),
            Some(&base.resolve("targets/").unwrap()),
        )
        .unwrap();
        updater.refresh().unwrap();
        let found = updater.target(path).unwrap().map(|target| {
            let file = work.join("target");
            updater.download_target(path, &target, &file).unwrap();
            std::fs::read(&file).unwrap()
        });
        std::fs::remove_dir_all(&work).unwrap();
        found
    }
    use crate::list::About;
    use crate::list::tests::{scratch, tree};

    const BUILT: i64 = 1_793_923_200;

    pub(crate) fn about(version: &str, updates_from: &str) -> About {
        About {
            version: version.into(),
            commit: "01d66b7".into(),
            toolchain: "nightly-2026-10-15".into(),
            built: BUILT,
            updates_from: updates_from.into(),
        }
    }

    /// A release of the tree at `slot`, signed by `keys`, in `out`.
    fn made(keys: &Keys, slot: &Path, version: &str, out: &Path) {
        let release = Release::of_tree(slot, about(version, "0.14.0")).unwrap();
        repo::publish(keys, slot, &release, out).unwrap();
    }

    #[test]
    fn releases_and_channels_are_offered_and_read_back() {
        let dir = scratch("updates");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        std::fs::write(dir.join("slot/commands/spark"), b"spark, newer").unwrap();
        made(&keys, &dir.join("slot"), "0.15.1", &dir.join("r2"));
        let repo_dir = dir.join("repo");
        let now = tuf::time::now();
        let first = add(&repo_dir, &keys, &dir.join("r1"), now).unwrap();
        assert_eq!((first.new_files, first.already), (2, false));
        let second = add(&repo_dir, &keys, &dir.join("r2"), now).unwrap();
        assert_eq!((second.new_files, second.already), (1, false));
        assert!(add(&repo_dir, &keys, &dir.join("r2"), now).unwrap().already);
        // Both read back; the store holds each file once.
        for version in ["0.15.0", "0.15.1"] {
            assert_eq!(
                repo::open(&repo_dir, keys.root(), Some(version)).unwrap().release.version,
                version
            );
        }
        assert_eq!(std::fs::read_dir(repo_dir.join("files")).unwrap().count(), 3);
        // A version is never used twice.
        std::fs::write(dir.join("slot/commands/spark"), b"spark, other").unwrap();
        made(&keys, &dir.join("slot"), "0.15.1", &dir.join("r3"));
        assert!(
            add(&repo_dir, &keys, &dir.join("r3"), now).unwrap_err().contains("never used twice")
        );
        // Channels.
        set_channel(&repo_dir, &keys, "stable", "0.15.1", now).unwrap();
        assert!(
            set_channel(&repo_dir, &keys, "lts", "0.15.1", now).unwrap_err().contains("no channel")
        );
        assert!(
            set_channel(&repo_dir, &keys, "beta", "0.16.0", now)
                .unwrap_err()
                .contains("does not offer")
        );
        let before = current(&repo_dir).unwrap().unwrap().timestamp_version;
        assert_eq!(refresh(&repo_dir, &keys, None, now).unwrap(), Refreshed::Timestamp(before + 1));
        let current = current(&repo_dir).unwrap().unwrap();
        assert!(current.targets.contains_key("channels/stable.json"));
        assert_eq!(current.targets.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The project's keys, as the key ceremony leaves them: two YubiKeys
    /// behind the helper at `helper`, the first root they signed, and the
    /// update server's online key, whose secret half is given.
    pub(crate) fn ceremony(dir: &Path) -> (PathBuf, Vec<u8>, Vec<u8>) {
        use crate::ceremony::{add_yubikey, sign_first_root};
        let helper = crate::ceremony::tests::fake_yubikeys(dir);
        let keys = dir.join("releases/keys");
        let (online, secret) = signing::Ed25519::generate().unwrap();
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(
            keys.join("online.json"),
            serde_json::to_vec(signing::Signer::key(&online)).unwrap(),
        )
        .unwrap();
        for serial in [1001, 1002] {
            add_yubikey(&keys, &helper, Some(serial)).unwrap();
        }
        let metadata = dir.join("releases/metadata");
        let root = sign_first_root(&keys, &metadata, &helper, tuf::time::now()).unwrap();
        (helper, root, secret)
    }

    /// The release key of YubiKey `serial`, for the repository at `dir`.
    pub(crate) fn yubikey_keys(dir: &Path, helper: &Path, serial: u64) -> Keys {
        let yubikey = crate::yubikey::release_key(helper, Some(serial)).unwrap();
        Keys::hardware(repo::roots_in(dir).unwrap(), &yubikey, &["targets"]).unwrap()
    }

    /// An update server in `dir/server`, of a key ceremony's first root,
    /// whose source tree is `dir/releases`.
    pub(crate) struct Server {
        pub(crate) dir: PathBuf,
        pub(crate) helper: PathBuf,
        pub(crate) first: Vec<u8>,
        /// The secret half of the server's online key.
        pub(crate) secret: Vec<u8>,
        pub(crate) url: tuf::Url,
    }

    impl Server {
        pub(crate) fn new(dir: &Path) -> Server {
            let (helper, first, secret) = ceremony(dir);
            let url =
                tuf::Url::parse(&format!("file://{}/", dir.join("server").display())).unwrap();
            Server { dir: dir.to_path_buf(), helper, first, secret, url }
        }

        /// The source tree's keys and roots.
        pub(crate) fn keys(&self) -> PathBuf {
            self.dir.join("releases/keys")
        }

        pub(crate) fn metadata(&self) -> PathBuf {
            self.dir.join("releases/metadata")
        }

        /// What the server serves, in the new folder `work`, with the
        /// source tree's roots it does not serve yet, as `./ob release
        /// sign` and `root` fetch it.
        pub(crate) fn fetch(&self, work: &Path) {
            repo::fetch(&self.url, &self.first, work).unwrap();
            repo::add_roots(work, &self.metadata()).unwrap();
        }

        /// Signs the release of `slot` as Dukovo `version` on YubiKey
        /// `serial`, from what the server serves, and deploys it, as
        /// `./ob release sign` and `deploy` do. Gives its list.
        pub(crate) fn sign_and_serve(&self, slot: &Path, version: &str, serial: u64) -> Vec<u8> {
            let list = Release::of_tree(slot, about(version, "0.14.1")).unwrap().to_bytes();
            let work = self.dir.join(format!("work-{version}"));
            self.fetch(&work);
            let keys = yubikey_keys(&work, &self.helper, serial);
            let new = NewRelease { tree: slot, list: &list, channel: "beta", advisories: None };
            let now = tuf::time::now();
            offer(&work, &keys, &new, now, |_| Ok(())).unwrap();
            self.deploy(&work, &self.secret).unwrap();
            list
        }

        /// Publishes the repository `work` with the online key `secret`,
        /// as the server does once a deploy is ready.
        pub(crate) fn deploy(&self, work: &Path, secret: &[u8]) -> Result<Deployed, String> {
            publish(&self.dir.join("server"), work, secret, None, tuf::time::now())
        }
    }

    #[test]
    fn an_offer_made_again_later_has_the_same_digest_and_one_after_the_server_moved_has_another() {
        let dir = scratch("updates-digest");
        let (helper, first, secret) = ceremony(&dir);
        let server = dir.join("server");
        let url = tuf::Url::parse(&format!("file://{}/", server.display())).unwrap();
        let slot = dir.join("slot");
        tree(&slot);
        let list = Release::of_tree(&slot, about("0.18.0", "0.14.1")).unwrap().to_bytes();
        let new = NewRelease { tree: &slot, list: &list, channel: "beta", advisories: None };
        let now = tuf::time::now();
        let prepared_in = |work: &str, now: i64| {
            let work = dir.join(work);
            repo::fetch(&url, &first, &work).unwrap();
            (prepare(&work, &new, now).unwrap(), work)
        };
        // The review and the signing, a minute apart, as `ob release sign
        // --preview` and `--expect` make them.
        let (review, _) = prepared_in("review", now);
        let (signing, work) = prepared_in("signing", now + 60);
        assert_eq!(review.proposal.digest, signing.proposal.digest);
        assert_ne!(review.proposal.expires, signing.proposal.expires);
        assert_eq!(review.proposal.digest.len(), 64);
        // Another channel is another offer.
        let stable = NewRelease { channel: "stable", ..new };
        let other_work = dir.join("stable");
        repo::fetch(&url, &first, &other_work).unwrap();
        let other = prepare(&other_work, &stable, now).unwrap();
        assert_ne!(other.proposal.digest, review.proposal.digest);
        // Once the server serves the release, what is offered next follows
        // another targets version, whatever it holds.
        let keys = yubikey_keys(&work, &helper, 1001);
        signing.sign(&work, &keys, now).unwrap();
        publish(&server, &work, &secret, None, now).unwrap();
        std::fs::write(slot.join("commands/spark"), b"spark, newer").unwrap();
        let next = Release::of_tree(&slot, about("0.18.1", "0.14.1")).unwrap().to_bytes();
        let after = |work: &str| {
            let work = dir.join(work);
            repo::fetch(&url, &first, &work).unwrap();
            let next = NewRelease { tree: &slot, list: &next, channel: "beta", advisories: None };
            prepare(&work, &next, now).unwrap().proposal
        };
        let (one, two) = (after("after-1"), after("after-2"));
        assert_eq!((one.targets_version, one.digest.as_str()), (2, two.digest.as_str()));
        assert_ne!(one.digest, review.proposal.digest);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_release_is_offered_from_what_the_server_serves_and_signed_on_a_yubikey() {
        let dir = scratch("updates-offer");
        let (helper, first, secret) = ceremony(&dir);
        let server = dir.join("server");
        let url = tuf::Url::parse(&format!("file://{}/", server.display())).unwrap();
        let slot = dir.join("slot");
        tree(&slot);
        let list = Release::of_tree(&slot, about("0.18.0", "0.14.1")).unwrap().to_bytes();
        let now = tuf::time::now();

        // Nothing is served yet: the first release starts from the first
        // root alone, and is shown before it is signed.
        let work = dir.join("work-1");
        let fetched = repo::fetch(&url, &first, &work).unwrap();
        assert_eq!(fetched, repo::Fetched { root: 1, targets: 0, listed: 0 });
        let keys = yubikey_keys(&work, &helper, 1001);
        let new = NewRelease { tree: &slot, list: &list, channel: "beta", advisories: None };
        let mut shown = None;
        let offered = offer(&work, &keys, &new, now, |proposal| {
            shown = Some(format!("{proposal:?}"));
            Ok(())
        })
        .unwrap();
        let proposal = &offered.proposal;
        assert_eq!(shown, Some(format!("{proposal:?}")));
        assert_eq!((proposal.version.as_str(), proposal.channel.as_str()), ("0.18.0", "beta"));
        assert_eq!((proposal.replaces.as_deref(), proposal.targets_version), (None, 1));
        assert_eq!((proposal.files, offered.new_files), (2, 2));
        let entry = crate::rekor::entry(&offered.targets, keys.signer("targets").unwrap().key());
        assert!(entry.is_ok(), "{entry:?}");
        // The server signs the snapshot and timestamp, and a computer reads
        // the release from the first root.
        let deployed = publish(&server, &work, &secret, None, now).unwrap();
        assert_eq!(deployed.releases, ["0.18.0"]);
        assert_eq!(repo::open(&server, &first, Some("0.18.0")).unwrap().release.version, "0.18.0");

        // The next starts from what is served, signed on the other YubiKey;
        // nothing is signed until the version is confirmed.
        std::fs::write(slot.join("commands/spark"), b"spark, newer").unwrap();
        let list = Release::of_tree(&slot, about("0.18.1", "0.14.1")).unwrap().to_bytes();
        let work = dir.join("work-2");
        let fetched = repo::fetch(&url, &first, &work).unwrap();
        assert_eq!(fetched, repo::Fetched { root: 1, targets: 1, listed: 2 });
        assert!(repo::fetch(&url, &first, &work).unwrap_err().contains("is there already"));
        let keys = yubikey_keys(&work, &helper, 1002);
        let new = NewRelease { list: &list, ..new };
        let refused = offer(&work, &keys, &new, now, |_| Err("not typed".into()));
        assert_eq!(refused.unwrap_err(), "not typed");
        assert!(!work.join("metadata/2.targets.json").exists());
        // The files the refused offer copied stay in the store.
        let offered = offer(&work, &keys, &new, now, |_| Ok(())).unwrap();
        assert_eq!(offered.proposal.replaces.as_deref(), Some("0.18.0"));
        assert_eq!((offered.proposal.targets_version, offered.new_files), (2, 0));
        let deployed = publish(&server, &work, &secret, None, now).unwrap();
        assert_eq!(deployed.releases, ["0.18.0", "0.18.1"]);
        assert_eq!(deployed.new_files, 1);
        let beta = Channel { channel: "beta".into(), version: "0.18.1".into(), firmware: None };
        assert_eq!(deployed.channels, [beta]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_offer_is_refused_before_anything_is_signed() {
        let dir = scratch("updates-offer-refused");
        let (helper, first, _) = ceremony(&dir);
        let work = dir.join("work");
        let url = tuf::Url::parse(&format!("file://{}/", dir.join("server").display())).unwrap();
        repo::fetch(&url, &first, &work).unwrap();
        let slot = dir.join("slot");
        tree(&slot);
        let list = Release::of_tree(&slot, about("0.18.0", "0.14.1")).unwrap().to_bytes();
        let keys = yubikey_keys(&work, &helper, 1001);
        let now = tuf::time::now();
        let shown = |_: &Proposal| -> Result<(), String> { panic!("nothing is to be shown") };
        let refused = |new: &NewRelease| offer(&work, &keys, new, now, shown).unwrap_err();

        // A YubiKey whose release key the root does not name.
        let stranger = signing::Signer::key(&crate::ceremony::tests::P256::new()).clone();
        let stranger = crate::yubikey::YubiKey::new(&helper, 1003, "95", stranger);
        let Err(error) = Keys::hardware(repo::roots_in(&work).unwrap(), &stranger, &["targets"])
        else {
            panic!("a YubiKey the root does not name signs nothing")
        };
        assert!(error.contains("does not name YubiKey 1003's key"), "{error}");
        // A list changed after it was made, a channel there is not, and a
        // tree that is not the list's.
        let mut changed = list.clone();
        changed.insert(1, b' ');
        let new = NewRelease { tree: &slot, list: &changed, channel: "beta", advisories: None };
        assert!(refused(&new).contains("it was changed"));
        assert!(refused(&NewRelease { list: &list, channel: "lts", ..new }).contains("no channel"));
        std::fs::write(slot.join("commands/spark"), b"spark, changed").unwrap();
        let error = refused(&NewRelease { list: &list, ..new });
        assert!(error.contains("changed since it was listed"), "{error}");
        std::fs::write(slot.join("commands/spark"), b"spark's bytes").unwrap();
        // A version offered already, or older than one offered.
        offer(&work, &keys, &NewRelease { list: &list, ..new }, now, |_| Ok(())).unwrap();
        for version in ["0.18.0", "0.17.9"] {
            let older = Release::of_tree(&slot, about(version, "0.14.1")).unwrap().to_bytes();
            let error = refused(&NewRelease { list: &older, ..new });
            assert!(error.contains("is not newer"), "{error}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn offers_are_the_releases_the_channels_name_that_the_plans_know() {
        let dir = scratch("updates-offers");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        std::fs::write(dir.join("slot/commands/spark"), b"spark, newer").unwrap();
        made(&keys, &dir.join("slot"), "0.15.1", &dir.join("r2"));
        let repo_dir = dir.join("repo");
        let now = tuf::time::now();
        let plan = |released| rollout::Plan { released, open: 0, paused: None };
        let mut plans = rollout::Plans::default();
        // A repository that offers nothing has no offers.
        assert!(offers(&repo_dir, &plans).unwrap().is_empty());
        add(&repo_dir, &keys, &dir.join("r1"), now).unwrap();
        add(&repo_dir, &keys, &dir.join("r2"), now).unwrap();
        set_channel(&repo_dir, &keys, "stable", "0.15.1", now).unwrap();
        set_channel(&repo_dir, &keys, "beta", "0.15.0", now).unwrap();
        // A release the plans do not know was not offered long enough to
        // judge.
        assert!(offers(&repo_dir, &plans).unwrap().is_empty());
        plans.releases.insert("0.15.1".into(), plan(1000));
        plans.releases.insert("0.15.0".into(), plan(500));
        // Firmware sets, which the plans name beside the releases, are
        // not offers.
        plans.releases.insert(rollout::firmware_name("2026.11.12"), plan(7));
        let offered = |plans: &rollout::Plans| {
            offers(&repo_dir, plans)
                .unwrap()
                .into_iter()
                .map(|o| (o.channel, o.version, o.since))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            offered(&plans),
            [
                ("stable".to_string(), "0.15.1".to_string(), 1000),
                ("beta".to_string(), "0.15.0".to_string(), 500)
            ]
        );
        // A withdrawn release is never staged, so none is behind on it.
        withdraw(&repo_dir, &keys, "0.15.1", "boots badly", rollout::Advice::Stay, now).unwrap();
        assert_eq!(offered(&plans), [("beta".to_string(), "0.15.0".to_string(), 500)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Adds the firmware set `version` of one microcode file holding
    /// `bytes` to the repository at `dir`.
    fn firmware_set(dir: &Path, keys: &Keys, version: &str, bytes: &[u8]) -> AddedFirmware {
        let file = dir.with_extension(format!("{version}.bin"));
        std::fs::write(&file, bytes).unwrap();
        let listed =
            FirmwareFile { path: &file, load: Load::Microcode, license: "LicenseRef-Test" };
        add_firmware(dir, keys, version, &[listed], tuf::time::now()).unwrap()
    }

    #[test]
    fn firmware_sets_are_offered_beside_releases() {
        let dir = scratch("updates-firmware");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        let repo_dir = dir.join("repo");
        let now = tuf::time::now();
        add(&repo_dir, &keys, &dir.join("r1"), now).unwrap();
        let added = firmware_set(&repo_dir, &keys, "2026.11.12", b"microcode, first");
        assert_eq!((added.new_files, added.already), (1, false));
        assert!(firmware_set(&repo_dir, &keys, "2026.11.12", b"microcode, first").already);
        let err = add_firmware(&repo_dir, &keys, "2026.11.12", &[], now).unwrap_err();
        assert!(err.contains("never used twice"), "{err}");
        // A channel offers a set only beside a release, and keeps it when
        // it moves to another release.
        let err = set_channel_firmware(&repo_dir, &keys, "stable", Some("2026.11.12"), now);
        assert!(err.unwrap_err().contains("offers no release yet"));
        set_channel(&repo_dir, &keys, "stable", "0.15.0", now).unwrap();
        let err = set_channel_firmware(&repo_dir, &keys, "stable", Some("2026.11.13"), now);
        assert!(err.unwrap_err().contains("does not offer firmware 2026.11.13"));
        set_channel_firmware(&repo_dir, &keys, "stable", Some("2026.11.12"), now).unwrap();
        set_channel(&repo_dir, &keys, "stable", "0.15.0", now).unwrap();
        let read = |repo_dir: &Path| {
            let offered =
                offered(repo::read_targets(repo_dir, keys.root()).unwrap(), None).unwrap();
            (offered.firmware, offered.channels[0].firmware.clone())
        };
        assert_eq!(read(&repo_dir), (vec!["2026.11.12".into()], Some("2026.11.12".into())));
        let (set, _) = firmware::open(&repo_dir, keys.root(), None).unwrap();
        assert_eq!(set.microcode().unwrap().size, 16);
        set_channel_firmware(&repo_dir, &keys, "stable", None, now).unwrap();
        // A withdrawal, once, of a release the repository offers.
        let advice = rollout::Advice::Rollback;
        let err = withdraw(&repo_dir, &keys, "0.16.0", "never made", advice, now).unwrap_err();
        assert!(err.contains("does not offer"), "{err}");
        withdraw(&repo_dir, &keys, "0.15.0", "corrupts settings", advice, now).unwrap();
        withdraw(&repo_dir, &keys, "0.15.0", "corrupts settings", advice, now).unwrap();
        let err = withdraw(&repo_dir, &keys, "0.15.0", "other", advice, now).unwrap_err();
        assert!(err.contains("already"), "{err}");
        let targets = repo::read_targets(&repo_dir, keys.root()).unwrap();
        let path = rollout::withdrawal_path("0.15.0");
        let (_, bytes) = targets.iter().find(|(p, _)| *p == path).unwrap();
        assert_eq!(rollout::Withdrawal::parse(bytes).unwrap().advice, advice);
        assert_eq!(read(&repo_dir).1, None);
        // A set whose file the store lacks is not offered.
        let file = repo_dir.join("files").join(&set.files[0].sha256);
        std::fs::remove_file(&file).unwrap();
        let targets = repo::read_targets(&repo_dir, keys.root()).unwrap();
        let err = offered(targets, Some(&repo_dir.join("files"))).unwrap_err();
        assert!(err.contains("firmware 2026.11.12: the store holds no file"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rotated_key_is_walked_to_from_the_first_root() {
        let dir = scratch("updates-rotate");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        let first = keys.root().to_vec();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        let repo_dir = dir.join("repo");
        let now = tuf::time::now();
        add(&repo_dir, &keys, &dir.join("r1"), now).unwrap();
        let keys = Keys::rotate(&dir.join("keys"), "timestamp", now).unwrap();
        let keys = {
            drop(keys);
            Keys::rotate(&dir.join("keys"), "root", now).unwrap()
        };
        assert_eq!(keys.roots().len(), 3);
        assert_eq!(Keys::load(&dir.join("keys")).unwrap().roots().len(), 3);
        refresh(&repo_dir, &keys, None, now).unwrap();
        // A computer that trusts the first root walks to the third.
        assert_eq!(
            repo::open(&repo_dir, &first, Some("0.15.0")).unwrap().release.version,
            "0.15.0"
        );
        assert!(Keys::rotate(&dir.join("keys"), "mirror", now).err().unwrap().contains("no role"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_server_publishes_a_deploy_with_its_own_key() {
        let dir = scratch("updates-server");
        let keys_dir = dir.join("keys");
        Keys::create(&keys_dir, BUILT).unwrap();
        let (online, secret) = signing::Ed25519::generate().unwrap();
        let now = tuf::time::now();
        let keys = Keys::set_online(&keys_dir, signing::Signer::key(&online), now).unwrap();
        assert!(keys.has("snapshot") && keys.has("timestamp"));
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        let maintainer = dir.join("maintainer");
        add(&maintainer, &keys, &dir.join("r1"), now).unwrap();
        set_channel(&maintainer, &keys, "stable", "0.15.0", now).unwrap();
        firmware_set(&maintainer, &keys, "2026.11.12", b"microcode");
        set_channel_firmware(&maintainer, &keys, "stable", Some("2026.11.12"), now).unwrap();

        // The server takes the roots, targets, lists and files, and signs
        // its own snapshot and timestamp, which a computer reads from the
        // first root.
        let server = dir.join("server");
        let deployed = publish(&server, &maintainer, &secret, None, now).unwrap();
        assert_eq!(deployed.releases, ["0.15.0"]);
        assert_eq!(deployed.firmware, ["2026.11.12"]);
        let stable = Channel {
            channel: "stable".into(),
            version: "0.15.0".into(),
            firmware: Some("2026.11.12".into()),
        };
        assert_eq!(deployed.channels, [stable]);
        assert_eq!(deployed.new_files, 3);
        assert_eq!(deployed.signed, Refreshed::All { snapshot: 1, timestamp: 1 });
        let timestamp: Value =
            serde_json::from_slice(&read(&server.join("metadata/timestamp.json")).unwrap())
                .unwrap();
        assert_eq!(timestamp["signatures"][0]["keyid"], signing::Signer::key(&online).id());
        let first = keys.roots()[0].clone();
        assert_eq!(repo::open(&server, &first, Some("0.15.0")).unwrap().release.version, "0.15.0");

        // The same deploy again copies nothing and signs a timestamp; so
        // does a refresh, until the snapshot has two days left.
        let again = publish(&server, &maintainer, &secret, None, now).unwrap();
        assert_eq!((again.new_files, again.signed), (0, Refreshed::Timestamp(2)));
        let online_keys = server_keys(&server, &secret).unwrap();
        assert_eq!(refresh(&server, &online_keys, None, now).unwrap(), Refreshed::Timestamp(3));
        assert_eq!(
            refresh(&server, &online_keys, None, now + 6 * 86_400).unwrap(),
            Refreshed::All { snapshot: 2, timestamp: 4 }
        );

        // The rollouts (ADR 0469): the stable channel's release opens to
        // the canaries on its first day and to wave 1 on its second; a
        // pause holds it there; a refresh with nothing new signs a
        // timestamp alone.
        let mut plans = rollout::Plans::default();
        let rollout_at = |when: i64, plans: &mut rollout::Plans| {
            refresh(&server, &online_keys, Some(plans), when).unwrap();
            let bytes = delegated(&server, &first, &rollout::target_path("0.15.0")).unwrap();
            serde_json::from_slice::<rollout::Rollout>(&bytes).unwrap()
        };
        assert_eq!((rollout_at(now, &mut plans).wave, plans.releases["0.15.0"].released), (0, now));
        assert_eq!(
            refresh(&server, &online_keys, Some(&mut plans), now).unwrap(),
            Refreshed::Timestamp(6)
        );
        assert_eq!(rollout_at(now + 86_400, &mut plans).wave, 1);
        plans.releases.get_mut("0.15.0").unwrap().paused = Some("disk errors".into());
        let held = rollout_at(now + 3 * 86_400, &mut plans);
        assert_eq!((held.wave, held.held.as_deref()), (1, Some("paused: disk errors")));
        assert_eq!(delegated(&server, &first, "rollout/0.14.0.json"), None);
        // The channel's firmware set has its own rollout, beside the
        // release's, which the release's pause does not hold (ADR 0544).
        let set = rollout::firmware_name("2026.11.12");
        let bytes = delegated(&server, &first, &rollout::target_path(&set)).unwrap();
        let firmware: rollout::Rollout = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (firmware.release.as_str(), firmware.wave, firmware.held),
            (set.as_str(), 2, None)
        );
        assert_eq!(rollout::named(&set), "firmware 2026.11.12");

        // Refused: another first root, a file that is not what its name
        // says, and a key the root does not name.
        let copy = |name: &str| {
            let to = dir.join(name);
            let status = std::process::Command::new("cp")
                .arg("-a")
                .arg(&maintainer)
                .arg(&to)
                .status()
                .unwrap();
            assert!(status.success());
            to
        };
        let other = Keys::create(&dir.join("other"), BUILT).unwrap();
        let forged = copy("forged");
        std::fs::write(forged.join("metadata/1.root.json"), other.root()).unwrap();
        let err = publish(&server, &forged, &secret, None, now).unwrap_err();
        assert!(err.contains("is not the first root this server published"), "{err}");
        let damaged = copy("damaged");
        std::fs::write(damaged.join("files").join("ab".repeat(32)), b"not that file").unwrap();
        let err = publish(&server, &damaged, &secret, None, now).unwrap_err();
        assert!(err.contains("is not the file its name says"), "{err}");
        let (_, wrong) = signing::Ed25519::generate().unwrap();
        let err = publish(&server, &maintainer, &wrong, None, now).unwrap_err();
        assert!(err.contains("does not name this server's online key"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The advisories of `ids`, as the tree's folder `name` of `dir` holds
    /// them.
    fn advisories(dir: &Path, name: &str, ids: &[(&str, &str)]) -> Vec<Source> {
        let list: Vec<(&str, &str, &str)> =
            ids.iter().map(|(id, modified)| (*id, *modified, "high")).collect();
        advisory::tests::folder(&dir.join(name), &list)
    }

    const FIRST: (&str, &str) = ("DKSA-2026-0001", "2026-11-15T09:30:00Z");
    const SECOND: (&str, &str) = ("DKSA-2026-0002", "2026-11-16T09:30:00Z");

    #[test]
    fn advisories_are_signed_with_their_index_and_leave_when_they_are_removed() {
        let dir = scratch("updates-advisories");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        let repo_dir = dir.join("repo");
        let now = tuf::time::now();
        let ids = |advised: &Advised| {
            (advised.added.clone(), advised.changed.clone(), advised.removed.clone())
        };
        let version = || current(&repo_dir).unwrap().unwrap().targets_version;
        let served = || {
            let targets = repo::read_targets(&repo_dir, keys.root()).unwrap();
            advisory::check_served(&targets).unwrap()
        };

        // A repository that offers no release can offer advisories: each
        // one and their index, hash-prefixed among the files, one version.
        let two = advisories(&dir, "two", &[FIRST, SECOND]);
        let first = set_advisories(&repo_dir, &keys, &two, now).unwrap();
        assert_eq!((first.signed, first.count), (true, 2));
        assert_eq!(ids(&first).0, ["DKSA-2026-0001", "DKSA-2026-0002"]);
        assert_eq!(version(), 1);
        for source in &two {
            let name = format!("{}.{}", source.sha256, source.file);
            assert_eq!(
                std::fs::read(repo_dir.join("targets/advisories").join(name)).unwrap(),
                source.bytes
            );
        }
        let held = current(&repo_dir).unwrap().unwrap();
        let paths: Vec<&str> = held.targets.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "advisories/DKSA-2026-0001.json",
                "advisories/DKSA-2026-0002.json",
                "advisories/index.json"
            ]
        );
        let entries = served();
        assert_eq!(entries, advisory::Index::of(&two).advisories);
        let index = std::fs::read_dir(repo_dir.join("targets/advisories")).unwrap().count();
        assert_eq!(index, 3);

        // The same advisories sign nothing new: not a version, not a file.
        let again = set_advisories(&repo_dir, &keys, &two, now + 60).unwrap();
        assert_eq!((again.signed, again.count, ids(&again)), (false, 2, (vec![], vec![], vec![])));
        assert_eq!(version(), 1);
        assert_eq!(std::fs::read_dir(repo_dir.join("targets/advisories")).unwrap().count(), 3);

        // One that changed is signed anew, and the other is left as it is;
        // the old file stays beside the new, which the targets do not list.
        let changed =
            advisories(&dir, "changed", &[FIRST, ("DKSA-2026-0002", "2026-11-17T00:00:00Z")]);
        let second = set_advisories(&repo_dir, &keys, &changed, now).unwrap();
        assert_eq!(
            (second.signed, ids(&second)),
            (true, (vec![], vec!["DKSA-2026-0002".to_string()], vec![]))
        );
        assert_eq!(version(), 2);
        assert_eq!(served()[1].modified, "2026-11-17T00:00:00Z");

        // One removed from the folder leaves the targets.
        let one = advisories(&dir, "one", &[FIRST]);
        let third = set_advisories(&repo_dir, &keys, &one, now).unwrap();
        assert_eq!(ids(&third), (vec![], vec![], vec!["DKSA-2026-0002".to_string()]));
        assert!(
            !current(&repo_dir)
                .unwrap()
                .unwrap()
                .targets
                .contains_key("advisories/DKSA-2026-0002.json")
        );
        assert_eq!(served().len(), 1);

        // No advisory at all is a signed, empty index: not the same as a
        // server that has none to serve.
        let none = set_advisories(&repo_dir, &keys, &[], now).unwrap();
        assert_eq!((none.count, ids(&none).2), (0, vec!["DKSA-2026-0001".to_string()]));
        assert!(served().is_empty());
        assert!(current(&repo_dir).unwrap().unwrap().targets.contains_key("advisories/index.json"));
        assert!(!set_advisories(&repo_dir, &keys, &[], now).unwrap().signed);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_channel_signs_the_advisories_in_the_same_version_of_the_targets() {
        let dir = scratch("updates-channel-advisories");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        let repo_dir = dir.join("repo");
        let now = tuf::time::now();
        add(&repo_dir, &keys, &dir.join("r1"), now).unwrap();
        firmware_set(&repo_dir, &keys, "2026.11.12", b"microcode");
        let version = || current(&repo_dir).unwrap().unwrap().targets_version;
        let before = version();
        let two = advisories(&dir, "two", &[FIRST, SECOND]);

        // The release the channel offers and the advisories are one new
        // version of the targets.
        let advised =
            set_channel_with(&repo_dir, &keys, "stable", "0.15.0", Some(&two), now).unwrap();
        assert_eq!(version(), before + 1);
        let advised = advised.unwrap();
        assert_eq!((advised.signed, advised.count, advised.added.len()), (true, 2, 2));
        let targets = repo::read_targets(&repo_dir, keys.root()).unwrap();
        let read = offered(targets, None).unwrap();
        assert_eq!(read.channels[0].version, "0.15.0");
        assert_eq!(read.advisories.len(), 2);

        // So is the firmware set's, and without advisories the channel
        // keeps those it signed.
        let one = advisories(&dir, "one", &[FIRST]);
        let advised = set_channel_firmware_with(
            &repo_dir,
            &keys,
            "stable",
            Some("2026.11.12"),
            Some(&one),
            now,
        )
        .unwrap()
        .unwrap();
        assert_eq!(version(), before + 2);
        assert_eq!(advised.removed, ["DKSA-2026-0002"]);
        set_channel(&repo_dir, &keys, "stable", "0.15.0", now).unwrap();
        assert_eq!(version(), before + 3);
        let read = offered(repo::read_targets(&repo_dir, keys.root()).unwrap(), None).unwrap();
        assert_eq!(read.advisories.len(), 1);
        assert_eq!(read.channels[0].firmware.as_deref(), Some("2026.11.12"));
        // Advisories do not stop a channel from refusing a release it lacks.
        assert!(
            set_channel_with(&repo_dir, &keys, "stable", "0.16.0", Some(&two), now)
                .unwrap_err()
                .contains("does not offer")
        );
        assert_eq!(version(), before + 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_server_publishes_the_advisories_of_a_deploy() {
        let dir = scratch("updates-server-advisories");
        let keys_dir = dir.join("keys");
        Keys::create(&keys_dir, BUILT).unwrap();
        let (online, secret) = signing::Ed25519::generate().unwrap();
        let now = tuf::time::now();
        let keys = Keys::set_online(&keys_dir, signing::Signer::key(&online), now).unwrap();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        let maintainer = dir.join("maintainer");
        add(&maintainer, &keys, &dir.join("r1"), now).unwrap();
        let two = advisories(&dir, "two", &[FIRST, SECOND]);
        set_channel_with(&maintainer, &keys, "stable", "0.15.0", Some(&two), now).unwrap();

        // The server takes targets/advisories with the other folders, and a
        // computer reads the advisories from the first root.
        let server = dir.join("server");
        let deployed = publish(&server, &maintainer, &secret, None, now).unwrap();
        assert_eq!(deployed.advisories, advisory::Index::of(&two).advisories);
        assert_eq!(std::fs::read_dir(server.join("targets/advisories")).unwrap().count(), 3);
        let first = keys.roots()[0].clone();
        let targets = repo::read_targets(&server, &first).unwrap();
        assert_eq!(advisory::check_served(&targets).unwrap().len(), 2);

        // One removed, and another deploy: the server's targets list one,
        // and it never takes a file away.
        let one = advisories(&dir, "one", &[FIRST]);
        set_advisories(&maintainer, &keys, &one, now).unwrap();
        let again = publish(&server, &maintainer, &secret, None, now).unwrap();
        assert_eq!(again.advisories.len(), 1);
        // The index is a new file; the files of before stay.
        assert_eq!(std::fs::read_dir(server.join("targets/advisories")).unwrap().count(), 4);

        // A file that is not named by its hash is not part of a deploy.
        std::fs::write(maintainer.join("targets/advisories/notes.json"), b"{}").unwrap();
        let err = publish(&server, &maintainer, &secret, None, now).unwrap_err();
        assert!(err.contains("notes.json is not part of a deploy"), "{err}");
        std::fs::remove_file(maintainer.join("targets/advisories/notes.json")).unwrap();
        // One that is not the file its name says is refused.
        let name = format!("{}.DKSA-2026-0009.json", "ab".repeat(32));
        std::fs::write(maintainer.join("targets/advisories").join(name), b"{}").unwrap();
        let err = publish(&server, &maintainer, &secret, None, now).unwrap_err();
        assert!(err.contains("is not the file its name says"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_update_file_holds_one_release_and_refuses_damage() {
        let dir = scratch("updates-pack");
        let keys = Keys::create(&dir.join("keys"), BUILT).unwrap();
        tree(&dir.join("slot"));
        made(&keys, &dir.join("slot"), "0.15.0", &dir.join("r1"));
        made(&keys, &dir.join("slot"), "0.15.1", &dir.join("r2"));
        let repo_dir = dir.join("repo");
        add(&repo_dir, &keys, &dir.join("r1"), tuf::time::now()).unwrap();
        // The repository offers two; the file holds the list of one.
        add(&repo_dir, &keys, &dir.join("r2"), tuf::time::now()).unwrap();
        let out = dir.join("dukovo-0.15.0.update");
        let packed = pack(&repo_dir, keys.root(), "0.15.0", &out).unwrap();
        assert_eq!(packed.files, 2);
        // The same bytes every time.
        let bytes = std::fs::read(&out).unwrap();
        pack(&repo_dir, keys.root(), "0.15.0", &dir.join("again.update")).unwrap();
        assert_eq!(std::fs::read(dir.join("again.update")).unwrap(), bytes);
        let (published, archive) = open_file(&out, keys.root(), None).unwrap();
        assert_eq!(published.release.version, "0.15.0");
        assert_eq!(check_archive(&archive, &published.release).unwrap().files, 2);
        // A changed byte in a file is found; a changed byte in the
        // metadata fails the signatures.
        let at = |needle: &[u8]| bytes.windows(needle.len()).position(|w| w == needle).unwrap();
        let mut damaged = bytes.clone();
        damaged[at(b"spark's bytes")] ^= 1;
        std::fs::write(dir.join("damaged.update"), &damaged).unwrap();
        let (published, archive) =
            open_file(&dir.join("damaged.update"), keys.root(), None).unwrap();
        let problems = check_archive(&archive, &published.release).unwrap_err();
        assert_eq!(problems, ["/system/commands/spark: damaged: its SHA-256 differs"]);
        let mut forged = bytes.clone();
        let version = at(b"\"0.15.0\"");
        forged[version + 4] = b'9';
        std::fs::write(dir.join("forged.update"), &forged).unwrap();
        assert!(open_file(&dir.join("forged.update"), keys.root(), None).is_err());
        // Another computer's root trusts none of it.
        let other = Keys::create(&dir.join("other"), BUILT).unwrap();
        assert!(open_file(&out, other.root(), None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
