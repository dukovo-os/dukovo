// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! npm packages for a port whose build runs npm, such as a web front end
//! built with Vite (ob(1), PORTS; ADR 0904).
//!
//! The recipe names an npm lock, a file in the port's directory. ob
//! fetches every package of it the build machine installs from npm's
//! registry, by the address the lock gives, into
//! `target/ports/sources/npm`, checks each against the lock's SHA-512, and
//! adds them to an npm cache of the build's own, so that build.sh's
//! `npm ci` runs offline and installs nothing the lock does not pin.
//!
//! The packages whose files reach what a bundle carries are listed by
//! the build in `$PORT_INFO/npm-packages.json`, each by its folder in the
//! lock; ob takes each one's license from its `package.json` and its
//! notices from the files at the top of its tarball.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use sha2::{Digest, Sha512};

use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result};

/// npm's registry: every package a lock names must come from it.
pub const REGISTRY: &str = "https://registry.npmjs.org/";

/// What the build machine is, as a lock's `os`, `cpu` and `libc` fields
/// name it: the packages of native tools for other machines are left out.
const HOST: Host = Host { os: "linux", cpu: "x64", libc: "glibc" };

/// The name the lock goes by in the source, and the list of the packages
/// a build shipped, in the port's info folder.
pub const LOCK_NAME: &str = "package-lock.json";
pub const SHIPPED_LIST: &str = "npm-packages.json";

/// How many tarballs one `npm cache add` takes.
const CACHE_ADD_BATCH: usize = 100;

/// A recipe's `[npm]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Npm {
    /// The lock, a file in the port's directory, which ob puts at the
    /// top of the patched source as `package-lock.json`.
    pub lock: String,
    /// Packages, by name, whose code a build tool writes into the output
    /// without the output's modules naming them, such as Tailwind's CSS
    /// or a translation compiler's runtime: their licenses are the
    /// bundle's too.
    #[serde(default)]
    pub generators: Vec<String>,
}

/// The machine whose packages a lock's entry is for.
struct Host {
    os: &'static str,
    cpu: &'static str,
    libc: &'static str,
}

/// A package the lock pins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    /// Its folder, the lock's key: `node_modules/a/node_modules/@b/c`.
    pub path: String,
    pub name: String,
    pub version: String,
    /// Its tarball's address on npm's registry.
    pub resolved: String,
    /// Its tarball's SHA-512, in base64, as the lock's `integrity` has
    /// it after `sha512-`.
    pub sha512: String,
}

impl Locked {
    /// Its tarball's name in the folder of fetched packages: the name,
    /// with a scope's `/` as `+`, and the version.
    pub fn file_name(&self) -> String {
        format!("{}-{}.tgz", self.name.replace('/', "+"), self.version)
    }
}

/// One entry of a lock's `packages`.
#[derive(Deserialize)]
struct Entry {
    name: Option<String>,
    version: Option<String>,
    resolved: Option<String>,
    integrity: Option<String>,
    #[serde(default)]
    link: bool,
    #[serde(default)]
    os: Vec<String>,
    #[serde(default)]
    cpu: Vec<String>,
    #[serde(default)]
    libc: Vec<String>,
}

/// A lock, version 2 or 3.
#[derive(Deserialize)]
struct Lock {
    #[serde(rename = "lockfileVersion")]
    version: u32,
    packages: std::collections::BTreeMap<String, Entry>,
}

/// Where the tarballs are fetched to.
pub fn sources(ctx: &Ctx) -> PathBuf {
    ctx.target.join("ports/sources/npm")
}

/// The packages of the lock at `path` that npm installs on the build
/// machine.
pub fn read_lock(path: &Path) -> Result<Vec<Locked>> {
    let text = std::fs::read_to_string(path).context(|| format!("reading {}", path.display()))?;
    parse_lock(&text, &path.display().to_string())
}

fn parse_lock(text: &str, what: &str) -> Result<Vec<Locked>> {
    let lock: Lock =
        serde_json::from_str(text).map_err(|err| Error::new(format!("{what}: {err}")))?;
    if !(2..=3).contains(&lock.version) {
        crate::bail!("{what}: lockfileVersion {} is not 2 or 3", lock.version);
    }
    let mut packages = Vec::new();
    for (path, entry) in lock.packages {
        // The root, and a workspace's own folders, are the source itself.
        if path.is_empty() || entry.link {
            continue;
        }
        if !(fits(&entry.os, HOST.os) && fits(&entry.cpu, HOST.cpu) && fits(&entry.libc, HOST.libc))
        {
            continue;
        }
        let name = match entry.name {
            Some(name) => name,
            None => path.rsplit_once("node_modules/").map_or(path.as_str(), |(_, n)| n).to_string(),
        };
        let (Some(version), Some(resolved), Some(integrity)) =
            (entry.version, entry.resolved, entry.integrity)
        else {
            crate::bail!("{what}: {path} has no version, address or integrity");
        };
        // The tarball is saved by name and version (Locked::file_name).
        if name.contains("..") || version.contains('/') || version.contains("..") {
            crate::bail!("{what}: {path} is not a package name and version npm gives");
        }
        if !resolved.starts_with(REGISTRY) || resolved.contains("/../") {
            crate::bail!("{what}: {path} comes from {resolved}, not from npm's registry");
        }
        let Some(sha512) =
            integrity.split_whitespace().find_map(|hash| hash.strip_prefix("sha512-"))
        else {
            crate::bail!("{what}: {path} has no SHA-512 in its integrity ({integrity})");
        };
        packages.push(Locked { path, name, version, resolved, sha512: sha512.to_string() });
    }
    Ok(packages)
}

/// Whether a lock entry's list of systems, processors or C libraries
/// takes `host`: an empty list takes any; `!x` leaves x out; otherwise
/// the list names those it takes.
fn fits(list: &[String], host: &str) -> bool {
    if list.iter().any(|item| item.strip_prefix('!') == Some(host)) {
        return false;
    }
    let taken: Vec<&String> = list.iter().filter(|item| !item.starts_with('!')).collect();
    taken.is_empty() || taken.iter().any(|item| *item == host)
}

/// Fetches every package of `packages` that is not fetched yet into
/// [`sources`], checking each against its SHA-512. Returns the tarballs,
/// one for each name and version, in the order of `packages`. `port`
/// names the port in messages.
pub fn fetch(ctx: &Ctx, port: &str, packages: &[Locked]) -> Result<Vec<PathBuf>> {
    let dir = sources(ctx);
    let mut seen = BTreeSet::new();
    let unique: Vec<&Locked> =
        packages.iter().filter(|p| seen.insert((p.name.clone(), p.version.clone()))).collect();
    let mut missing = Vec::new();
    for package in &unique {
        let file = dir.join(package.file_name());
        if !(file.is_file() && sha512_base64(&file)? == package.sha512) {
            missing.push(*package);
        }
    }
    if !missing.is_empty() {
        step(&format!(
            "Fetching {} npm packages for port {port} from npm's registry",
            missing.len()
        ));
        process::create_dir(&dir)?;
    }
    for package in missing {
        let file = dir.join(package.file_name());
        let partial = dir.join(format!("{}.partial", package.file_name()));
        let mut cmd = Command::new("curl");
        cmd.args(["--proto", "=https", "--tlsv1.2", "-fsSL", "--retry", "3", "-o"])
            .arg(&partial)
            .arg(&package.resolved);
        process::run(ctx, &mut cmd)?;
        let sum = sha512_base64(&partial)?;
        if sum != package.sha512 {
            let _ = std::fs::remove_file(&partial);
            crate::bail!(
                "{} has SHA-512 {sum}, not the {} the lock pins; not using it",
                package.resolved,
                package.sha512
            );
        }
        std::fs::rename(&partial, &file).context(|| format!("moving it to {}", file.display()))?;
    }
    Ok(unique.iter().map(|package| dir.join(package.file_name())).collect())
}

/// The SHA-512 of the file at `path`, in base64 with padding, as npm's
/// integrity strings have it.
fn sha512_base64(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
    Ok(base64(&Sha512::digest(&bytes)))
}

/// `bytes` in standard base64 with padding (RFC 4648).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Makes `cache` an npm cache that holds the `tarballs`, in which npm
/// finds each by its SHA-512 without the network.
pub fn fill_cache(ctx: &Ctx, cache: &Path, tarballs: &[PathBuf]) -> Result<()> {
    process::create_dir(cache)?;
    for batch in tarballs.chunks(CACHE_ADD_BATCH) {
        let mut cmd = Command::new("npm");
        // A path, as `./x.tgz` or `/x.tgz`, not a name that npm would take
        // for a package on GitHub.
        cmd.args(["cache", "add", "--no-update-notifier", "--cache"]).arg(cache).args(batch);
        process::run(ctx, &mut cmd)?;
    }
    Ok(())
}

/// The environment of a build.sh that runs npm: its cache, offline, and
/// no install scripts, audit, funding notes or update notice.
pub fn build_env(cache: &Path) -> Vec<(&'static str, std::ffi::OsString)> {
    vec![
        ("NPM_CONFIG_CACHE", cache.as_os_str().to_owned()),
        ("NPM_CONFIG_OFFLINE", "true".into()),
        ("NPM_CONFIG_IGNORE_SCRIPTS", "true".into()),
        ("NPM_CONFIG_AUDIT", "false".into()),
        ("NPM_CONFIG_FUND", "false".into()),
        ("NPM_CONFIG_UPDATE_NOTIFIER", "false".into()),
    ]
}

/// Fails unless the build machine has a Node that runs the build tools of
/// the catalog's npm ports, [`crate::doctor::NODE_MINIMUM`] or later;
/// `port` names the port in the error.
pub fn check_node(port: &str) -> Result<()> {
    let found = match crate::doctor::node_installed() {
        None => "node is not installed".to_string(),
        Some(version) if !crate::doctor::node_is_new_enough(&version) => {
            format!("this node is {}", version.trim())
        }
        Some(_) => return Ok(()),
    };
    Err(Error::new(format!(
        "port {port} builds with npm, which needs Node {} or later, and {found}",
        crate::doctor::node_minimum()
    ))
    .hint(crate::doctor::NODE_HINT))
}

/// One entry of the list a build writes of the packages it shipped.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    /// Its folder, as the lock's key.
    path: String,
    name: String,
    version: String,
}

/// The packages of the lock `packages` whose files the port's output
/// holds, from the list in its info folder, `info`, and the recipe's
/// `generators`; None when the build wrote no list. Each is checked to
/// be the lock's.
pub fn shipped(
    info: &Path,
    npm: &Npm,
    packages: &[Locked],
    port: &str,
) -> Result<Option<Vec<Locked>>> {
    let list = info.join(SHIPPED_LIST);
    if !list.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&list).context(|| format!("reading {}", list.display()))?;
    let listed: Vec<Shipped> = serde_json::from_str(&text)
        .map_err(|err| Error::new(format!("{}: {err}", list.display())))?;
    let mut out: Vec<Locked> = Vec::new();
    let mut add = |path: &str, name: &str, version: Option<&str>| -> Result<()> {
        let Some(package) = packages.iter().find(|p| p.path == path) else {
            crate::bail!("port {port}: {name} ({path}) is not a package of its npm lock");
        };
        if package.name != name || version.is_some_and(|v| v != package.version) {
            crate::bail!(
                "port {port}: its build shipped {name} {} from {path}, where the lock has {} {}",
                version.unwrap_or("?"),
                package.name,
                package.version
            );
        }
        if !out.iter().any(|p| p.path == package.path) {
            out.push(package.clone());
        }
        Ok(())
    };
    for entry in &listed {
        add(&entry.path, &entry.name, Some(&entry.version))?;
    }
    for name in &npm.generators {
        add(&format!("node_modules/{name}"), name, None)?;
    }
    Ok(Some(out))
}

/// The license `package.json` gives, as an SPDX expression: its
/// `license`, a string or the old `{ "type": ... }`; None when it gives
/// none, or the old list `licenses`, which a recipe must then state.
fn manifest_license(manifest: &serde_json::Value) -> Option<String> {
    let license = manifest.get("license")?;
    let text = license.as_str().or_else(|| license.get("type")?.as_str())?.trim();
    // npm's words for "no license given" and "see the file", which name no
    // license.
    if text.is_empty() || text == "UNLICENSED" || text.starts_with("SEE LICENSE") {
        return None;
    }
    Some(text.to_string())
}

/// The license and notice files of the package whose tarball is
/// `tarball`, which are unpacked once beside it: its `package.json`'s
/// license, if it gives one, and the files at the top of the package
/// whose names begin with one of `prefixes`.
pub fn license_and_notices(
    ctx: &Ctx,
    tarball: &Path,
    prefixes: &[&str],
) -> Result<(Option<String>, Vec<PathBuf>)> {
    let stem = tarball.file_name().unwrap_or_default().to_string_lossy();
    let stem = stem.strip_suffix(".tgz").unwrap_or(&stem);
    let dir = tarball.with_file_name(format!("{stem}.notices"));
    if !dir.join("package.json").is_file() {
        let listing = process::output(ctx, Command::new("tar").arg("-tzf").arg(tarball))?;
        let listing = String::from_utf8_lossy(&listing.stdout);
        let wanted = top_files(&listing, prefixes);
        let Some(top) = wanted.iter().find_map(|path| path.strip_suffix("/package.json")) else {
            crate::bail!("{} holds no package.json at its top", tarball.display());
        };
        let partial = tarball.with_file_name(format!("{stem}.notices.partial"));
        if partial.exists() {
            std::fs::remove_dir_all(&partial)
                .context(|| format!("removing {}", partial.display()))?;
        }
        process::create_dir(&partial)?;
        let mut cmd = Command::new("tar");
        cmd.arg("-xzf")
            .arg(tarball)
            .arg("-C")
            .arg(&partial)
            .arg("--no-same-owner")
            .arg("--strip-components=1")
            .args(wanted.iter().filter(|path| path.starts_with(&format!("{top}/"))));
        process::run(ctx, &mut cmd)?;
        if dir.exists() {
            std::fs::remove_dir_all(&dir).context(|| format!("removing {}", dir.display()))?;
        }
        std::fs::rename(&partial, &dir).context(|| format!("moving it to {}", dir.display()))?;
    }
    let path = dir.join("package.json");
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    let manifest: serde_json::Value = serde_json::from_str(&text)
        .map_err(|err| Error::new(format!("{}: {err}", tarball.display())))?;
    let mut notices: Vec<PathBuf> = std::fs::read_dir(&dir)
        .context(|| format!("reading {}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name != "package.json"))
        .collect();
    notices.sort();
    Ok((manifest_license(&manifest), notices))
}

/// Of the paths a tarball's listing gives, one a line, those of one folder
/// down (`package/LICENSE`) that are its `package.json` or whose names,
/// in upper case, begin with one of `prefixes`.
fn top_files(listing: &str, prefixes: &[&str]) -> Vec<String> {
    listing
        .lines()
        .filter(|path| {
            let mut parts = path.split('/');
            let (Some(top), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
                return false;
            };
            let upper = name.to_ascii_uppercase();
            !top.is_empty()
                && !name.is_empty()
                && (name == "package.json" || prefixes.iter().any(|p| upper.starts_with(p)))
        })
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"{
        "name": "app", "lockfileVersion": 3, "requires": true,
        "packages": {
            "": { "name": "app", "devDependencies": { "svelte": "^5" } },
            "node_modules/svelte": {
                "version": "5.57.1",
                "resolved": "https://registry.npmjs.org/svelte/-/svelte-5.57.1.tgz",
                "integrity": "sha512-AAAA",
                "dev": true, "license": "MIT"
            },
            "node_modules/a/node_modules/@scope/b": {
                "version": "1.0.0",
                "resolved": "https://registry.npmjs.org/@scope/b/-/b-1.0.0.tgz",
                "integrity": "sha1-xx sha512-BBBB"
            },
            "node_modules/@rolldown/binding-darwin-arm64": {
                "version": "1.0.0", "os": ["darwin"], "cpu": ["arm64"],
                "resolved": "https://registry.npmjs.org/@rolldown/binding-darwin-arm64/-/x.tgz",
                "integrity": "sha512-CCCC"
            },
            "node_modules/lightningcss-linux-x64-musl": {
                "version": "1.0.0", "os": ["linux"], "cpu": ["x64"], "libc": ["musl"],
                "resolved": "https://registry.npmjs.org/lightningcss-linux-x64-musl/-/x.tgz",
                "integrity": "sha512-DDDD"
            },
            "node_modules/not-windows": {
                "version": "2.0.0", "os": ["!win32"],
                "resolved": "https://registry.npmjs.org/not-windows/-/not-windows-2.0.0.tgz",
                "integrity": "sha512-EEEE"
            },
            "packages/own": { "version": "0.0.0", "link": true }
        }
    }"#;

    #[test]
    fn a_lock_gives_the_packages_this_machine_installs() {
        let packages = parse_lock(LOCK, "lock").unwrap();
        let paths: Vec<&str> = packages.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "node_modules/a/node_modules/@scope/b",
                "node_modules/not-windows",
                "node_modules/svelte"
            ]
        );
        let scoped = &packages[0];
        assert_eq!(scoped.name, "@scope/b");
        assert_eq!(scoped.sha512, "BBBB");
        assert_eq!(scoped.file_name(), "@scope+b-1.0.0.tgz");
    }

    #[test]
    fn a_package_from_elsewhere_or_without_sha_512_is_refused() {
        let elsewhere = LOCK.replace(
            "https://registry.npmjs.org/svelte/-/svelte-5.57.1.tgz",
            "https://example.com/svelte.tgz",
        );
        let err = parse_lock(&elsewhere, "lock").unwrap_err().to_string();
        assert!(err.contains("not from npm's registry"), "{err}");
        let sha1 = LOCK.replace("sha512-AAAA", "sha1-AAAA");
        let err = parse_lock(&sha1, "lock").unwrap_err().to_string();
        assert!(err.contains("no SHA-512"), "{err}");
        let old = LOCK.replace("\"lockfileVersion\": 3", "\"lockfileVersion\": 1");
        assert!(parse_lock(&old, "lock").is_err());
    }

    #[test]
    fn lists_of_systems_take_or_leave_out_the_host() {
        let list = |items: &[&str]| items.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(fits(&[], "linux"));
        assert!(fits(&list(&["linux", "darwin"]), "linux"));
        assert!(!fits(&list(&["darwin"]), "linux"));
        assert!(fits(&list(&["!win32"]), "linux"));
        assert!(!fits(&list(&["!linux"]), "linux"));
    }

    #[test]
    fn base64_is_rfc_4648s() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // sha512 of "abc", as `openssl dgst -sha512 -binary | base64` gives it.
        assert_eq!(
            base64(&Sha512::digest(b"abc")),
            "3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw=="
        );
    }

    #[test]
    fn the_license_is_the_manifests_unless_it_names_none() {
        let license = |json: &str| manifest_license(&serde_json::from_str(json).unwrap());
        assert_eq!(license(r#"{"license":"MIT"}"#).as_deref(), Some("MIT"));
        assert_eq!(
            license(r#"{"license":"(MIT OR Apache-2.0)"}"#).as_deref(),
            Some("(MIT OR Apache-2.0)")
        );
        assert_eq!(license(r#"{"license":{"type":"ISC"}}"#).as_deref(), Some("ISC"));
        assert_eq!(license(r#"{"license":"SEE LICENSE IN LICENSE.md"}"#), None);
        assert_eq!(license(r#"{"license":"UNLICENSED"}"#), None);
        assert_eq!(license(r#"{"licenses":[{"type":"MIT"}]}"#), None);
    }

    #[test]
    fn the_notices_are_the_top_files_of_the_package() {
        let listing = "package/package.json\npackage/LICENSE\npackage/license.md\n\
                       package/README.md\npackage/dist/LICENSE\npackage/NOTICE\n";
        assert_eq!(
            top_files(listing, &["LICENSE", "NOTICE"]),
            ["package/package.json", "package/LICENSE", "package/license.md", "package/NOTICE"]
        );
    }

    #[test]
    fn the_shipped_list_must_name_packages_of_the_lock() {
        let dir = std::env::temp_dir().join(format!("ob-npm-shipped-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let packages = parse_lock(LOCK, "lock").unwrap();
        let npm = Npm { lock: "package-lock.json".into(), generators: vec!["not-windows".into()] };
        assert!(shipped(&dir, &npm, &packages, "app").unwrap().is_none());
        std::fs::write(
            dir.join(SHIPPED_LIST),
            r#"[{"path":"node_modules/svelte","name":"svelte","version":"5.57.1"}]"#,
        )
        .unwrap();
        let names: Vec<String> = shipped(&dir, &npm, &packages, "app")
            .unwrap()
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["svelte", "not-windows"]);
        std::fs::write(
            dir.join(SHIPPED_LIST),
            r#"[{"path":"node_modules/svelte","name":"svelte","version":"4.0.0"}]"#,
        )
        .unwrap();
        let err = shipped(&dir, &npm, &packages, "app").unwrap_err().to_string();
        assert!(err.contains("where the lock has svelte 5.57.1"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
