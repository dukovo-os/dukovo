// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The signed index of the SDK's packages, as `dukovo` reads it: from the
//! project's releases or a mirror, checked against the first root by the
//! rules of TUF (`sdk-index` says what it holds).
//!
//! What was trusted is kept in the data folder, one folder for each first
//! root, so that an index older than one seen before is refused. When an
//! index is refused, look at the computer's clock and at what the mirror
//! serves in its `index/`.

use app_build::{Context, Error, Result};
use sdk_index::{Entry, INDEX_TAG, Number, Package, Program, REPOSITORY};
use sha2::{Digest, Sha256};
use tuf::{Updater, Url};

use super::outside::Outside;
use super::store;
use crate::Env;
use crate::hash::hex;
use crate::say::Tone;

/// A file the index lists.
#[derive(Clone, Debug)]
pub(crate) struct Offer<T> {
    /// What the index says of it.
    pub about: T,
    /// The bytes of the file.
    pub length: u64,
    /// Its SHA-256, in hex.
    pub sha256: String,
    /// Where it is.
    pub url: Url,
}

/// What the index lists now.
#[derive(Debug, Default)]
pub(crate) struct Index {
    pub packages: Vec<Offer<Package>>,
    pub programs: Vec<Offer<Program>>,
}

/// The largest a package or a program may be said to be: the test machine's
/// image, the largest, stays far below.
const LENGTH_MAX: u64 = 8 << 30;

/// Where the repository is: the project's releases, or the mirror, which is
/// an address or a folder.
fn base(mirror: Option<&str>) -> Result<Url> {
    let text = mirror.unwrap_or(REPOSITORY);
    let url = if text.contains("://") {
        Url::parse(text).ok()
    } else {
        let folder = std::path::absolute(text)
            .context(|| format!("finding the folder DUKOVO_SDK_MIRROR names, {text}"))?;
        Url::from_file_path(&folder)
    };
    url.map(|url| url.base())
        .ok_or_else(|| Error::new(format!("DUKOVO_SDK_MIRROR is no address and no folder: {text}")))
}

/// The root the index is checked against, saying so when it is not the
/// project's.
fn first_root(env: &Env, outside: &Outside) -> Result<Vec<u8>> {
    let none = || {
        Error::new(
            "This build of dukovo has no index of its own; set DUKOVO_SDK_MIRROR and \
             DUKOVO_SDK_ROOT",
        )
        .hint(
            "A program of the system itself, in the tree this dukovo was built from, needs no \
             SDK: copy userspace/programs/sdk/samples/preferences for a tool, or counter for an \
             app, to userspace/programs/NAME, write its Cargo.toml as \
             userspace/programs/help/Cargo.toml is, and name it in the members of \
             userspace/programs/Cargo.toml.",
        )
    };
    let Some(path) = &outside.root_file else {
        return outside.first_root.map(|root| root.as_bytes().to_vec()).ok_or_else(none);
    };
    if outside.mirror.is_none() {
        return Err(Error::new("DUKOVO_SDK_ROOT is set and DUKOVO_SDK_MIRROR is not")
            .hint("A root of its own goes with a repository of its own: set both, or neither."));
    }
    let root = std::fs::read(path)
        .context(|| format!("reading {}, which DUKOVO_SDK_ROOT names", path.display()))?;
    env.say.news(
        Tone::Notice,
        "trusting",
        &format!("the SDK root in {}, from DUKOVO_SDK_ROOT", path.display()),
        &[("root", path.display().to_string().into())],
    );
    Ok(root)
}

/// Reads the index.
///
/// # Errors
///
/// If it cannot be fetched, or fails a check.
pub(crate) fn open(env: &Env, outside: &Outside) -> Result<Index> {
    let root = first_root(env, outside)?;
    let base = base(outside.mirror.as_deref())?;
    // A root of its own has a memory of its own.
    let name = hex(&Sha256::digest(&root)[..8]);
    let kept = env.home.data().join("index").join(name);
    let failed = |why: tuf::Error| {
        let error = Error::new(format!("the index of the SDK's packages: {why}"));
        if why.is_expiry() {
            error.hint(
                "Is this computer's clock right? A mirror that was not brought up to date \
                 does this too.",
            )
        } else if matches!(why, tuf::Error::Fetch(..)) {
            error.hint(
                "Is this computer on the network? HTTPS_PROXY names a proxy, and \
                 DUKOVO_SDK_MIRROR another place for the index.",
            )
        } else {
            error
        }
    };
    // Another `dukovo` may read an index now, which `sdk list` does without
    // the lock on the whole data folder.
    let _lock = store::lock(&kept, || {})?;
    if !kept.join("root.json").is_file() {
        tuf::init(&kept, &root).map_err(failed)?;
    }
    let metadata = base
        .resolve(&format!("{INDEX_TAG}/"))
        .context(|| format!("naming the index below {base}"))?;
    let mut updater = Updater::new(&kept, &metadata, None).map_err(failed)?;
    updater.refresh().map_err(failed)?;
    let targets = updater.trusted().targets("targets");
    let mut index = Index::default();
    for (path, target) in targets.into_iter().flat_map(|targets| &targets.signed.targets) {
        // What an index of a later `dukovo` adds is not an error here.
        let Some(entry) =
            target.custom.clone().and_then(|custom| serde_json::from_value::<Entry>(custom).ok())
        else {
            continue;
        };
        let sha256 = target.hashes.0.iter().find(|(algorithm, _)| algorithm == "sha256");
        let Some((_, sha256)) = sha256 else { continue };
        let hex = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        if !hex || entry.path() != *path || target.length > LENGTH_MAX {
            continue;
        }
        let Some((release, file)) = entry.file(sha256) else { continue };
        let url = base
            .resolve(&format!("{release}/{file}"))
            .context(|| format!("naming {path} below {base}"))?;
        let (length, sha256) = (target.length, sha256.to_ascii_lowercase());
        match entry {
            Entry::Package(about) => index.packages.push(Offer { about, length, sha256, url }),
            Entry::Program(about) => index.programs.push(Offer { about, length, sha256, url }),
        }
    }
    index.packages.sort_by(|a, b| (a.about.sdk, &a.about.part).cmp(&(b.about.sdk, &b.about.part)));
    Ok(index)
}

impl Index {
    /// The numbers of the SDKs it offers, oldest first.
    pub(crate) fn sdks(&self) -> Vec<Number> {
        let mut numbers: Vec<Number> = self.packages.iter().map(|offer| offer.about.sdk).collect();
        numbers.dedup();
        numbers
    }

    /// The package `part` of the SDK `sdk`, which `dukovo` of the version
    /// `version` can read.
    pub(crate) fn package(
        &self,
        sdk: Number,
        part: &str,
        version: &str,
    ) -> Result<&Offer<Package>> {
        let found =
            self.packages.iter().find(|offer| offer.about.sdk == sdk && offer.about.part == part);
        let Some(offer) = found else {
            let why = if self.sdks().contains(&sdk) {
                format!("SDK {sdk} has no package `{part}`")
            } else {
                format!("there is no SDK {sdk}")
            };
            return Err(Error::new(why).hint("`dukovo sdk list` shows those there are."));
        };
        let needed = &offer.about.dukovo;
        if older(version, needed) {
            return Err(Error::new(format!(
                "SDK {sdk} needs dukovo {needed} or later, and this is {version}"
            ))
            .hint("`dukovo sdk update`, or install a newer dukovo the way this one came."));
        }
        Ok(offer)
    }
}

/// Whether the version `version` is older than `than`. A text that is no
/// version is older than every one.
pub(crate) fn older(version: &str, than: &str) -> bool {
    let parse = |text: &str| semver::Version::parse(text).ok();
    parse(version) < parse(than)
}
