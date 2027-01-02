// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo run FILE.dkv`: a package of somebody else, run like an app of
//! one's own (design 6).
//!
//! The package is checked as `bundle install` checks it, unpacked, and
//! signed with the developer key, since a folder runs only with a signature
//! of its developer's. Who signed it before is said, and nothing is run
//! until the person agrees.
//!
//! A package that the developer key did not sign runs apart from the
//! developer's own build of the app (`bundle develop --package`): under
//! another ID, in another folder, with no data and nothing allowed, each time.
//! Neither then finds what the other kept, wherever it runs.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use app_build::bundle::Kind;
use app_build::{Context, Error, Result};
use dkv::develop::FromFolder;
use dkv::minisign::SecretKey;
use dkv::signed::{self, Checked};
use manifest::bundle::Manifest;
use serde_json::json;

use crate::Env;
use crate::cli::Given;
use crate::key;
use crate::packages;
use crate::run::{App, Options, Where, apart, develop, making};
use crate::say::{Tone, printable};
use crate::times;

/// A name, a version or an ID in a question is cut to this.
const SHOWN_MOST: usize = 100;

/// Runs the package `file`.
pub fn run(env: &Env, given: &Given, file: &Path) -> Result<Option<u8>> {
    let sdk = packages::chosen(env)?;
    let place = Where::of(env, given, &sdk, std::env::consts::OS)?;
    let options = Options::of(env, given)?;
    let key = key::signing(env)?;
    let (making, package) = Package::unpack(env, &key, file)?;
    if package.kind == Kind::Files {
        return Err(Error::new(format!("{} holds files alone: it has nothing to run", package.id))
            .hint("`bundle install` on a Dukovo installs it."));
    }
    if package.what == FromFolder::Package && options.release_id {
        return Err(Error::new("--release-id is for a build of your own")
            .hint("A package that you did not sign runs apart from every other app."));
    }
    let shown = format!("{} {} ({})", package.name, package.version, package.id);
    let signer = signer_words(package.signer.as_deref(), &key.public().encoded());
    env.say.news(
        Tone::Notice,
        "package",
        &format!("{shown}, {signer}"),
        &[("id", json!(package.id)), ("signer", json!(package.signer))],
    );
    if package.what == FromFolder::Package {
        env.say.lines(
            "It runs apart from your own build of the app, with no data and nothing allowed, and \
             begins so each time.",
        );
    }
    if !env.say.agree(&format!("Run {shown}, {signer}, on {}?", place.name()))? {
        return Err(Error::new("nothing was run"));
    }
    signed::sign_folder(
        &package.folder,
        &key,
        i64::try_from(times::now()).unwrap_or(i64::MAX),
        &times::rfc3339(times::now()),
    )
    .map_err(|why| Error::new(format!("signing: {why}")))?;
    // Nothing is built, so the machine is all it takes.
    packages::need(env, &sdk, &place.parts(Kind::Files))?;
    let machine = place.open(env, &sdk)?;
    let app = App {
        folder: package.folder,
        id: package.id,
        name: package.name,
        version: package.version,
        sdk,
        kind: package.kind,
        program: None,
        target: package.target,
        asked: None,
        what: package.what,
    };
    Ok(develop(env, machine.as_ref(), &app, &options, making)?.code)
}

/// What is said of who signed a package, to the person whose key is `own`.
fn signer_words(signer: Option<&str>, own: &str) -> String {
    match signer {
        None => "signed by nobody".to_string(),
        Some(signer) if signer == own => "signed with your key".to_string(),
        Some(signer) => format!("signed by key {signer}"),
    }
}

/// The kind of app that `manifest` is of, as a `bundle.toml` would name it.
fn kind_of(manifest: &Manifest) -> Kind {
    if manifest.programs.is_empty() {
        Kind::Files
    } else if manifest.permissions.get("display").is_some() {
        Kind::App
    } else if manifest.commands.is_empty() {
        Kind::Service
    } else {
        Kind::Command
    }
}

/// A package that has been checked and unpacked.
#[derive(Debug)]
struct Package {
    /// Where its files are now.
    folder: PathBuf,
    /// Where reports of it are kept.
    target: PathBuf,
    id: String,
    name: String,
    version: String,
    kind: Kind,
    /// The key that signed it, if one did.
    signer: Option<String>,
    /// Whether that is the developer's own key.
    what: FromFolder,
}

impl Package {
    /// Checks the package `file` and unpacks it below `dukovo`'s data. One
    /// that nobody signed is signed with `key` first, so that it goes
    /// through the same checks. No other run of the same app unpacks it
    /// while the file it gives is kept ([`making`]).
    fn unpack(env: &Env, key: &SecretKey, file: &Path) -> Result<(File, Package)> {
        let runs = env.home.data().join("run");
        fs::create_dir_all(&runs).context(|| format!("making {}", runs.display()))?;
        let source = File::open(file).context(|| format!("reading {}", file.display()))?;
        let refused = |why: String| Error::new(format!("{} cannot be run: {why}", file.display()));
        let (signed_file, signer) = match signed::check_archive(&source) {
            Ok(checked) => (None, Some(checked.key.encoded())),
            Err(why) if why == signed::NO_SIGNATURE => {
                let signed = runs.join(format!("signed-{}.dkv", std::process::id()));
                sign_archive(key, &source, &signed).map_err(refused)?;
                (Some(signed), None)
            }
            Err(why) => return Err(refused(why)),
        };
        let what = match &signer {
            Some(signer) if *signer == key.public().encoded() => FromFolder::Build,
            _ => FromFolder::Package,
        };
        let unpacked = match &signed_file {
            Some(signed) => File::open(signed)
                .context(|| format!("reading {}", signed.display()))
                .and_then(|source| unpack_into(env, &source, &runs, what, &refused)),
            None => unpack_into(env, &source, &runs, what, &refused),
        };
        if let Some(signed) = signed_file {
            // Left over, it is written again by the next run.
            let _ = fs::remove_file(signed);
        }
        let (making, home, checked) = unpacked?;
        let manifest = checked.manifest;
        let shown = |text: &str| printable(text, SHOWN_MOST);
        let package = Package {
            folder: home.join("package"),
            target: home.join("target"),
            id: manifest.id.0.clone(),
            name: shown(&manifest.name.0),
            version: shown(&manifest.version.0),
            kind: kind_of(&manifest),
            signer,
            what,
        };
        Ok((making, package))
    }
}

/// Signs the unsigned `source` with `key` into the file `out`.
fn sign_archive(key: &SecretKey, source: &File, out: &Path) -> Result<(), String> {
    let time = times::now();
    let file = File::create(out).map_err(|why| format!("{}: {why}", out.display()))?;
    let signed_at = i64::try_from(time).unwrap_or(i64::MAX);
    signed::sign_archive(source, key, signed_at, &times::rfc3339(time), file)?;
    Ok(())
}

/// Checks and unpacks `source`, which is `what`, into `runs/ID/package`,
/// emptied first, and gives what holds off other runs of it, `runs/ID` and
/// what the check found. ID is what tells it apart ([`apart`]).
fn unpack_into(
    env: &Env,
    source: &File,
    runs: &Path,
    what: FromFolder,
    refused: &dyn Fn(String) -> Error,
) -> Result<(File, PathBuf, Checked)> {
    let checked = signed::check_archive(source).map_err(refused)?;
    // The manifest's check lets an ID have letters, digits, `-` and `.`
    // alone, so it names a folder.
    let id = apart(&checked.manifest.id.0, what);
    let making = making(env, &id)?;
    let home = runs.join(&id);
    let folder = home.join("package");
    if folder.exists() {
        fs::remove_dir_all(&folder).context(|| format!("emptying {}", folder.display()))?;
    }
    fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    #[cfg(not(target_os = "radix"))]
    let mut target = signed::FolderTarget(&folder);
    #[cfg(target_os = "radix")]
    let mut target = OwnFolder(&folder);
    let checked = signed::unpack(source, Some(&mut target)).map_err(refused)?;
    Ok((making, home, checked))
}

/// A folder to unpack into on Dukovo, where `dkv` has none that works by
/// paths.
#[cfg(any(all(test, unix), target_os = "radix"))]
struct OwnFolder<'a>(&'a Path);

#[cfg(any(all(test, unix), target_os = "radix"))]
impl signed::Target for OwnFolder<'_> {
    fn make_folder(&mut self, path: &str) -> Result<(), String> {
        fs::create_dir(self.0.join(path)).map_err(|why| format!("{path}: {why}"))
    }

    fn write_file(
        &mut self,
        path: &str,
        executable: bool,
        fill: signed::Fill<'_>,
    ) -> Result<(), String> {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut file = File::options()
            .write(true)
            // A link in the way is not followed: it is there already.
            .create_new(true)
            .mode(if executable { 0o755 } else { 0o644 })
            .open(self.0.join(path))
            .map_err(|why| format!("{path}: {why}"))?;
        fill(&mut |bytes| file.write_all(bytes).map_err(|why| format!("{path}: {why}")))
    }

    fn free(&self, _wanted: u64) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests;
