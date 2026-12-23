// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The packages of the Linux desktop the toolkit comparison runs on
//! (`ob twins`, [`crate::twins`]), and the trees unpacked from them.
//!
//! They are Ubuntu 26.04's, from the release pocket, and Electron's own
//! release, each pinned by its SHA-256. `linux_twins.pins` lists the
//! packages in the form of `linux_desktop.pins`, with `run` or `build`
//! for the files taken: a `run` package goes whole into the tree that
//! boots, and both kinds into the tree the twins are built against.
//! `ob twins --pins` makes the list again from the names in
//! `linux_twins.names` and the archive's index, which is all a move to
//! another release takes besides the suite's name here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::linux_desktop::{self, Package};
use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, baseline};

/// The pinned packages.
pub(crate) const PINS: &str = include_str!("linux_twins.pins");

/// Where the list is made from.
const NAMES: &str = include_str!("linux_twins.names");

/// The release the packages are of, and its parts that are read.
const SUITE: &str = "resolute";
const COMPONENTS: [&str; 2] = ["main", "universe"];

/// Electron's release, its zip for Linux on x86-64, and that file's
/// SHA-256 as the release's `SHASUMS256.txt` gives it.
pub(crate) const ELECTRON_VERSION: &str = "45.8.2";
const ELECTRON_SHA256: &str = "fac4e412c83c71d4fe78c098aba46486db84e76e7511bce28dfe914ee2c737a3";

/// What of a package no program reads.
const NOT_TAKEN: [&str; 8] = [
    "usr/share/doc",
    "usr/share/man",
    "usr/share/info",
    "usr/share/lintian",
    "usr/share/locale",
    "usr/share/gtk-doc",
    "usr/share/bug",
    "var",
];

/// The folders a merged `/usr` has at `/` as links.
const MERGED: [&str; 4] = ["bin", "lib", "lib64", "sbin"];

/// One package of the archive's index.
#[derive(Debug, Default, PartialEq, Eq)]
struct Indexed {
    name: String,
    sha256: String,
    pool: String,
    /// What it needs, each as the names that would do, the first first.
    needs: Vec<Vec<String>>,
    provides: Vec<String>,
    /// Its size unpacked.
    kib: u64,
}

/// The names of one relation field, such as
/// `libc6 (>= 2.43), liba | libb:any`.
fn relations(field: &str) -> impl Iterator<Item = Vec<String>> {
    let name = |one: &str| {
        let name = one.trim().split([' ', '(', ':', '[']).next().unwrap_or_default();
        (!name.is_empty()).then(|| name.to_owned())
    };
    field
        .split(',')
        .map(move |any| any.split('|').filter_map(name).collect::<Vec<_>>())
        .filter(|any| !any.is_empty())
}

/// The packages of an index (`Packages`), by name.
fn index(text: &str, into: &mut BTreeMap<String, Indexed>) {
    for stanza in text.split("\n\n") {
        let mut package = Indexed::default();
        for line in stanza.lines() {
            let Some((key, value)) = line.split_once(": ") else { continue };
            match key {
                "Package" => value.clone_into(&mut package.name),
                "SHA256" => value.clone_into(&mut package.sha256),
                "Filename" => value.clone_into(&mut package.pool),
                "Installed-Size" => package.kib = value.parse().unwrap_or(0),
                "Pre-Depends" | "Depends" => package.needs.extend(relations(value)),
                "Provides" => package.provides = relations(value).flatten().collect(),
                _ => {}
            }
        }
        if !package.name.is_empty() && !package.sha256.is_empty() {
            into.insert(package.name.clone(), package);
        }
    }
}

/// What `linux_twins.names` asks for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Names<'a> {
    run: Vec<&'a str>,
    build: Vec<&'a str>,
    skip: Vec<&'a str>,
}

impl Names<'_> {
    fn skips(&self, name: &str) -> bool {
        self.skip.iter().any(|skip| match skip.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => *skip == name,
        })
    }
}

fn names(text: &str) -> Result<Names<'_>> {
    let mut names = Names::default();
    for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
        match line.split_once(' ') {
            Some(("run", name)) => names.run.push(name),
            Some(("build", name)) => names.build.push(name),
            Some(("skip", name)) => names.skip.push(name),
            _ => crate::bail!("linux_twins.names: `{line}` is not `run`, `build` or `skip` NAME"),
        }
    }
    Ok(names)
}

/// The package that stands for `name`: itself, or one that provides it, of
/// those `taken` first, then the first by name.
fn provider<'a>(
    index: &'a BTreeMap<String, Indexed>,
    name: &str,
    taken: &BTreeSet<&str>,
) -> Option<&'a Indexed> {
    if let Some(package) = index.get(name) {
        return Some(package);
    }
    let mut provide =
        index.values().filter(|package| package.provides.iter().any(|given| given == name));
    let first = provide.next()?;
    std::iter::once(first)
        .chain(provide)
        .find(|package| taken.contains(package.name.as_str()))
        .or(Some(first))
}

/// `roots` and all they need, but what `names` skips, added to `taken`.
fn closure<'a>(
    index: &'a BTreeMap<String, Indexed>,
    names: &Names<'_>,
    roots: &[&str],
    taken: &mut BTreeSet<&'a str>,
) -> Result<()> {
    let mut wanted: VecDeque<&str> = roots.iter().copied().collect();
    while let Some(name) = wanted.pop_front() {
        let Some(package) = provider(index, name, taken) else {
            crate::bail!("no package of {SUITE} is or provides {name}");
        };
        if !taken.insert(&package.name) {
            continue;
        }
        for any in &package.needs {
            // Met already by one that is taken.
            let met = any.iter().any(|name| {
                provider(index, name, taken)
                    .is_some_and(|package| taken.contains(package.name.as_str()))
            });
            if !met
                && let Some(name) = any.first()
                && !names.skips(name)
            {
                wanted.push_back(name);
            }
        }
    }
    Ok(())
}

/// The first lines of the list. The license stands alone on its line here
/// too: `reuse` reads it in this file as well.
const LICENSE: &str = "\
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT
";

/// The list's text for the packages `names` asks for from `index`.
fn pin_list(index: &BTreeMap<String, Indexed>, names: &Names<'_>) -> Result<String> {
    let mut run = BTreeSet::new();
    closure(index, names, &names.run, &mut run)?;
    let mut all = run.clone();
    closure(index, names, &names.build, &mut all)?;
    let mut text = format!(
        "{LICENSE}\
         #\n\
         # Made by `ob twins --pins` from linux_twins.names and the index of Ubuntu's\n\
         # {SUITE} release pocket: do not edit. One package a line: the SHA-256 of\n\
         # its file, the file's place in the archive, and `run` for the tree that\n\
         # boots or `build` for the tree the twins are built against.\n\n"
    );
    for name in &all {
        let package = &index[*name];
        let role = if run.contains(name) { "run" } else { "build" };
        let _ = writeln!(text, "{} {} {role}", package.sha256, package.pool);
    }
    let size = |names: &BTreeSet<&str>| names.iter().map(|name| index[*name].kib).sum::<u64>();
    step(&format!(
        "{} packages to run, {} MB unpacked; {} more to build, {} MB",
        run.len(),
        size(&run) / 1000,
        all.len() - run.len(),
        (size(&all) - size(&run)) / 1000
    ));
    Ok(text)
}

/// `ob twins --pins`: makes `linux_twins.pins` again from the archive's
/// index.
pub(crate) fn pin(ctx: &Ctx) -> Result<()> {
    let cache = ctx.root.join(".cache/linux-twins/index");
    process::create_dir(&cache)?;
    let mut packages = BTreeMap::new();
    for component in COMPONENTS {
        let file = cache.join(format!("{component}.xz"));
        let url =
            format!("{}/dists/{SUITE}/{component}/binary-amd64/Packages.xz", baseline::ARCHIVES[0]);
        step(&format!("Fetching the index of {SUITE}/{component}"));
        let mut curl = Command::new("curl");
        curl.args(process::CURL_DOWNLOAD).arg("-o").arg(&file).arg(&url);
        process::run(ctx, &mut curl)?;
        let text = process::output(ctx, Command::new("xz").arg("-dc").arg(&file))?;
        index(&String::from_utf8_lossy(&text.stdout), &mut packages);
    }
    let text = pin_list(&packages, &names(NAMES)?)?;
    let pins = ctx.root.join("tools/xtask/src/linux_twins.pins");
    std::fs::write(&pins, text).context(|| format!("writing {}", pins.display()))?;
    step(&format!("Wrote {}", ctx.display(&pins)));
    Ok(())
}

/// The pinned packages whose line says `run`, or all of them.
fn listed<'a>(pins: &'a str, only_run: bool) -> Result<Vec<Package<'a>>> {
    let mut packages = linux_desktop::packages("linux_twins.pins", pins)?;
    for package in &packages {
        if !matches!(package.takes[..], ["run" | "build"]) {
            crate::bail!("linux_twins.pins: {} is neither `run` nor `build`", package.file());
        }
    }
    packages.retain(|package| !only_run || package.takes == ["run"]);
    Ok(packages)
}

/// Unpacks the pinned packages, those that run or all, into `tree`, with
/// `/usr` merged and no link that leads out of it.
pub(crate) fn unpack(ctx: &Ctx, only_run: bool, tree: &Path) -> Result<()> {
    let Some(dpkg_deb) = process::find_program("dpkg-deb") else {
        return Err(Error::new("unpacking Ubuntu's packages takes dpkg-deb")
            .hint("install dpkg, or run ob with --container"));
    };
    let debs = ctx.root.join(".cache/linux-twins/debs");
    process::create_dir(&debs)?;
    let packages = listed(PINS, only_run)?;
    step(&format!("Unpacking {} of Ubuntu's packages into {}", packages.len(), tree.display()));
    process::create_dir(tree)?;
    for package in &packages {
        let deb = linux_desktop::fetched(ctx, &debs, package)?;
        process::output(ctx, Command::new(&dpkg_deb).arg("-x").arg(&deb).arg(tree))?;
    }
    for folder in NOT_TAKEN {
        let folder = tree.join(folder);
        if folder.exists() {
            std::fs::remove_dir_all(&folder)
                .context(|| format!("removing {}", folder.display()))?;
        }
    }
    merge_usr(tree)?;
    relative_links(tree, tree)
}

fn link(target: &Path, at: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, at)
        .context(|| format!("linking {} to {}", at.display(), target.display()))
}

/// Makes `/bin`, `/lib`, `/lib64` and `/sbin` of `tree` links into `/usr`,
/// as the release's installer does.
fn merge_usr(tree: &Path) -> Result<()> {
    for name in MERGED {
        let at = tree.join(name);
        if at.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            crate::bail!("a package put files in /{name}, which is to be a link into /usr");
        }
        process::create_dir(&tree.join("usr").join(name))?;
        if at.symlink_metadata().is_err() {
            link(&Path::new("usr").join(name), &at)?;
        }
    }
    Ok(())
}

/// The relative path from the folder `from` to `to`, both beneath one root.
fn relative(from: &Path, to: &Path) -> PathBuf {
    let shared = from.components().zip(to.components()).take_while(|(a, b)| a == b).count();
    let up = from.components().skip(shared).map(|_| std::path::Component::ParentDir);
    up.chain(to.components().skip(shared)).collect()
}

/// Makes each link beneath `folder` that starts at `/` lead to the same
/// place from `root` instead, so that the host's linker, given `root` as
/// its system's, follows it there.
fn relative_links(root: &Path, folder: &Path) -> Result<()> {
    let listed = std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))?;
    for entry in listed {
        let entry = entry.context(|| format!("reading {}", folder.display()))?;
        let path = entry.path();
        let kind = entry.file_type().context(|| format!("reading {}", path.display()))?;
        if kind.is_dir() {
            relative_links(root, &path)?;
        } else if kind.is_symlink() {
            let target = std::fs::read_link(&path)
                .context(|| format!("reading the link {}", path.display()))?;
            if let Ok(from_root) = target.strip_prefix("/") {
                let target = relative(folder, &root.join(from_root));
                std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
                link(&target, &path)?;
            }
        }
    }
    Ok(())
}

/// Electron's release for Linux, fetched once and checked.
pub(crate) fn electron(ctx: &Ctx) -> Result<PathBuf> {
    let file = format!("electron-v{ELECTRON_VERSION}-linux-x64.zip");
    let cache = ctx.root.join(".cache/linux-twins");
    process::create_dir(&cache)?;
    let zip = cache.join(&file);
    if zip.exists() && process::sha256(ctx, &zip)? == ELECTRON_SHA256 {
        return Ok(zip);
    }
    let url = format!(
        "https://github.com/electron/electron/releases/download/v{ELECTRON_VERSION}/{file}"
    );
    step(&format!("Fetching Electron {ELECTRON_VERSION}"));
    let partial = zip.with_extension("partial");
    let mut curl = Command::new("curl");
    curl.args(process::CURL_DOWNLOAD).arg("-o").arg(&partial).arg(&url);
    process::run(ctx, &mut curl)?;
    let sum = process::sha256(ctx, &partial)?;
    if sum != ELECTRON_SHA256 {
        crate::bail!("{url} has SHA-256 {sum}, not the pinned {ELECTRON_SHA256}");
    }
    std::fs::rename(&partial, &zip).context(|| format!("moving it to {}", zip.display()))?;
    Ok(zip)
}

/// What a tree made from the pins and Electron is made from.
pub(crate) fn made_from() -> String {
    format!("{PINS}electron {ELECTRON_VERSION} {ELECTRON_SHA256}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = "Package: app\nVersion: 1\nPre-Depends: base (>= 2)\n\
        Depends: liba | libb:any, virtual, dbus, libb\nInstalled-Size: 10\n\
        Filename: pool/a.deb\nSHA256: aa\n\n\
        Package: base\nFilename: pool/b.deb\nSHA256: bb\n\n\
        Package: liba\nFilename: pool/c.deb\nSHA256: cc\n\n\
        Package: libb\nFilename: pool/d.deb\nSHA256: dd\n\n\
        Package: z-provider\nProvides: virtual (= 1)\nFilename: pool/e.deb\nSHA256: ee\n\n\
        Package: dev\nDepends: app, base\nFilename: pool/f.deb\nSHA256: ff\n";

    fn indexed() -> BTreeMap<String, Indexed> {
        let mut packages = BTreeMap::new();
        index(INDEX, &mut packages);
        packages
    }

    #[test]
    fn the_index_s_relations_are_read() {
        let packages = indexed();
        assert_eq!(packages.len(), 6);
        assert_eq!(packages["app"].needs[0], ["base"]);
        assert_eq!(packages["app"].needs[1], ["liba", "libb"]);
        assert_eq!(packages["z-provider"].provides, ["virtual"]);
    }

    #[test]
    fn a_list_has_what_the_names_need_and_not_what_they_skip() {
        let names = names("# x\nrun app\nbuild dev\nskip db*\n").unwrap();
        let text = pin_list(&indexed(), &names).unwrap();
        let lines: Vec<&str> =
            text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).collect();
        // `libb` is named by itself too, and so meets `liba | libb`.
        assert_eq!(
            lines,
            [
                "aa pool/a.deb run",
                "bb pool/b.deb run",
                "ff pool/f.deb build",
                "cc pool/c.deb run",
                "dd pool/d.deb run",
                "ee pool/e.deb run",
            ]
        );
        assert!(pin_list(&indexed(), &super::names("run gone\n").unwrap()).is_err());
        assert!(super::names("take app\n").is_err());
    }

    #[test]
    fn the_pinned_list_is_read_and_names_what_the_tree_runs() {
        let run = listed(PINS, true).unwrap();
        let all = listed(PINS, false).unwrap();
        assert!(run.len() < all.len());
        for name in ["/labwc_", "/libgtk-4-1_", "/libqt6widgets6_", "/libnss3_"] {
            assert!(run.iter().any(|package| package.pool.contains(name)), "{name}");
        }
        for name in ["/libgtk-4-dev_", "/qt6-base-dev_"] {
            assert!(all.iter().any(|package| package.pool.contains(name)), "{name}");
            assert!(!run.iter().any(|package| package.pool.contains(name)), "{name}");
        }
        assert!(NAMES.lines().any(|line| line == "run labwc"));
    }

    #[test]
    fn a_link_from_the_root_is_made_to_lead_there_from_its_folder() {
        let from = Path::new("/t/usr/lib/x");
        assert_eq!(relative(from, Path::new("/t/usr/lib/y/z")), Path::new("../y/z"));
        assert_eq!(relative(from, Path::new("/t/etc/a")), Path::new("../../../etc/a"));
    }
}
