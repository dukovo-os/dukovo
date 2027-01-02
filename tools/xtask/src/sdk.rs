// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob sdk`: the SDK's packages, from what the tree builds (ADR 1241).
//!
//! `dukovo` builds an app with no source tree on the disk, so what a build
//! takes of the tree goes into a package: Rust's standard library, the C
//! library and its start files as the ports built them, the crates that are
//! changed for Dukovo, and the crates of the tree that an app names
//! ([`NAMED`]: DukUI, the colors of code for it, and the client for servers),
//! with the crates of the tree they are made of.
//! [`app_build::kit`] says how the package lies on the disk, and reads it
//! again on the developer's side.
//!
//! Those crates keep the places they have in the tree, below `dukui/`, since
//! they name each other, their workspace and the interface files of
//! `abi/` by relative paths. [`BESIDE`] lists what they read outside their
//! own folders: a build of an app that cannot find a file there wants a
//! line more in it.
//!
//! Beside it goes the `dev` package ([`dev`]). The third package is the test
//! machine's disk ([`machine`]), which takes a whole system to make, so
//! that `--machine` makes it alone. Each folder is packed into a file beside
//! it, `rust.tar.zst`, the same bytes for the same files, and [`index`] signs
//! the list of them.

mod dev;
mod index;
pub(crate) mod machine;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use app_build::kit::{self, About, Crate};
use sdk_index::make;
use serde_json::Value;

use self::index::Signed;
use crate::process::{self, step};
use crate::{Args, Context, Ctx, Error, Result, image, patched, ports, userspace};

/// The start files and libraries of the C library in the package, and the
/// one library of C that DukUI is linked with. The rest of what a program
/// links is Rust's.
const LIBRARIES: [&str; 14] = [
    "Scrt1.o",
    "crti.o",
    "crtn.o",
    "libc.a",
    "libdl.a",
    "libm.a",
    "libpthread.a",
    "libresolv.a",
    "librt.a",
    "libssp.a",
    "libssp_nonshared.a",
    "libunwind.a",
    "libutil.a",
    "libxkbcommon.a",
];

/// compiler-rt's helpers, by the name the target's description gives them.
const BUILTINS: &str = "libclang_rt.builtins-x86_64.a";

/// The crates of the tree that an app names in its `Cargo.toml`.
const NAMED: [&str; 3] = ["dukui", "dukui-code", "web-client"];

/// The files and folders of the tree that the crates of [`NAMED`], and those
/// they are made of, read outside their own folders.
const BESIDE: [&str; 7] = [
    "Cargo.toml",
    "kernel/Cargo.toml",
    "userspace/programs/Cargo.toml",
    "userspace/programs/dukui/interface",
    "userspace/programs/window-frame/themes",
    "userspace/wallpapers",
    "abi",
];

/// The most bytes of the packed `dev` package, which a developer fetches
/// before the first preview.
const DEV_MOST: u64 = 60 * 1000 * 1000;

/// The folders of a crate that no build of an app reads.
const NOT_BUILT: [&str; 4] = ["benches", "examples", "target", "tests"];

/// `./ob sdk [--machine | --index --keys DIR [--serial N] [--first | --renew]
/// | --local FOLDER | --action FOLDER]`.
///
/// # Errors
///
/// If the ports or the test machine's system do not build, a package cannot
/// be written, or the index cannot be signed.
pub fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    let machine = args.flag("--machine");
    let signs = args.flag("--index");
    let local = args.value("--local")?;
    let action = args.value("--action")?;
    let keys = args.value("--keys")?;
    let serial = args.value("--serial")?;
    let (first, renew) = (args.flag("--first"), args.flag("--renew"));
    args.finish()?;
    let usage = || Error::new("see `./ob help sdk`");
    let signed = match (first, renew) {
        (false, false) => Signed::Packed,
        (true, false) => Signed::First,
        (false, true) => Signed::Listed,
        (true, true) => return Err(usage()),
    };
    let plain = keys.is_none() && serial.is_none() && signed == Signed::Packed;
    if let Some(folder) = action {
        if !plain || machine || signs || local.is_some() {
            return Err(usage());
        }
        return index::action(ctx, Path::new(&folder));
    }
    match (signs, local) {
        (false, None) if plain && machine => machine::package(ctx),
        (false, None) if plain => packages(ctx),
        _ if machine => Err(usage()),
        (true, None) => {
            let keys = keys.ok_or_else(usage)?;
            index::sign(ctx, Path::new(&keys), serial.as_deref(), signed)
        }
        (false, Some(folder)) if plain => {
            if !archive(ctx, "rust").is_file() {
                packages(ctx)?;
            }
            index::local(ctx, Path::new(&folder))
        }
        _ => Err(usage()),
    }
}

/// Makes the SDK's packages from the tree, and packs each folder.
fn packages(ctx: &Ctx) -> Result<()> {
    userspace::install_headers(ctx)?;
    let ports = ports::build_all(ctx, &[])?;
    let sdk = folder(ctx);
    rust_package(ctx, &ports, &sdk.join("rust"))?;
    dev::package(ctx, &ports, &sdk.join("dev"))?;
    for part in ["rust", "dev"] {
        pack(ctx, part)?;
    }
    println!("\nSDK packages ready: {}", ctx.display(&sdk));
    if !archive(ctx, machine::PART).is_file() {
        println!("The test machine is not among them: `./ob sdk --machine` makes it.");
    }
    Ok(())
}

/// Packs the folder of `part` into the file beside it.
fn pack(ctx: &Ctx, part: &str) -> Result<()> {
    let archive = archive(ctx, part);
    step(&format!("Packing {}", ctx.display(&archive)));
    make::pack(&folder(ctx).join(part), &archive).map_err(Error::new)?;
    let size = std::fs::metadata(&archive).context(|| format!("reading {}", archive.display()))?;
    size_allowed(part, size.len()).inspect_err(|_| {
        // No index may list it.
        let _ = std::fs::remove_file(&archive);
    })
}

/// Says why the package `part` cannot be given out when `packed` bytes are
/// too many for it.
fn size_allowed(part: &str, packed: u64) -> Result<()> {
    if part != "dev" || packed <= DEV_MOST {
        return Ok(());
    }
    let tenths = |bytes: u64| format!("{}.{}", bytes / 1_000_000, bytes / 100_000 % 10);
    Err(Error::new(format!(
        "the package dev is {} MB packed, and it may be {} MB: look for what grew in it, such as \
         the pictures in {}/",
        tenths(packed),
        tenths(DEV_MOST),
        dev_pages::FOLDER
    )))
}

/// The folder of this tree's SDK.
fn folder(ctx: &Ctx) -> PathBuf {
    ctx.out.join("sdk").join(number())
}

/// The packed file of `part`.
fn archive(ctx: &Ctx, part: &str) -> PathBuf {
    folder(ctx).join(make::archive_name(part))
}

/// The number of the SDK of this tree, whose programs have its version.
pub(crate) fn number() -> String {
    app_build::bundle::sdk_of_this_release()
}

/// Writes the package a Rust app is built with into `folder`, which is made
/// anew.
fn rust_package(ctx: &Ctx, ports: &ports::Ports, folder: &Path) -> Result<()> {
    patched::ensure(ctx, &patched::PROGRAMS)?;
    let number = number();
    step(&format!("Making the SDK {number}'s package for Rust"));
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    process::create_dir(folder)?;
    libraries(ctx, &ports.toolchain, folder)?;
    write_target(ctx, folder)?;
    let changed = changed_crates(&ports.toolchain, folder)?;
    let given = named(ctx, folder)?;
    process::copy(&ctx.root.join(userspace::HOST_LOCK), &folder.join(kit::LOCK))?;
    let about = About { sdk: number, rust: ports::rust_channel(ctx)?, given, changed };
    dev::rust_licenses(ctx, ports, &about, folder)?;
    let text = toml::to_string(&about).map_err(|why| Error::new(why.to_string()))?;
    let path = folder.join(kit::ABOUT);
    std::fs::write(&path, text).context(|| format!("writing {}", path.display()))
}

/// Puts what a program is linked from in the package, and the C library's
/// headers.
fn libraries(ctx: &Ctx, toolchain: &ports::Toolchain, folder: &Path) -> Result<()> {
    let to = folder.join(kit::LIBRARIES);
    let std = toolchain.rust().join("lib/rustlib").join(userspace::STD_TARGET_NAME).join("lib");
    image::copy_tree(&std, &to)?;
    let system = ctx.out.join("sysroot/system");
    for name in LIBRARIES {
        process::copy(&system.join("libraries").join(name), &to.join(name))?;
    }
    process::copy(toolchain.builtins(), &to.join(BUILTINS))?;
    image::copy_tree(&system.join("include"), &folder.join(kit::HEADERS))
}

/// Writes the target's description for the package: the tree's, but for
/// the linker, which is the one that comes with Rust. It is given the
/// start files and libraries by their names, which rustc finds in the
/// target's folder.
fn write_target(ctx: &Ctx, folder: &Path) -> Result<()> {
    let path = ctx.root.join(userspace::STD_TARGET_SPEC);
    let text = std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
    let target = target(&text).map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    let path = folder.join(kit::TARGET_FILE);
    std::fs::write(&path, target).context(|| format!("writing {}", path.display()))
}

fn target(tree: &str) -> Result<String, serde_json::Error> {
    const LINKER: &str = "gnu-lld";
    let mut target: serde_json::Map<String, Value> = serde_json::from_str(tree)?;
    let program = |files: &[&str]| serde_json::json!({ "static-pic-exe": files });
    let more = [
        ("linker", Value::from("rust-lld")),
        ("linker-flavor", Value::from(LINKER)),
        ("relro-level", Value::from("full")),
        (
            "pre-link-args",
            // Dukovo's pages are 4 KiB, and a program's file is no larger
            // than it must be.
            serde_json::json!({
                LINKER: ["-z", "max-page-size=4096", "--hash-style=gnu", "--build-id=sha1"]
            }),
        ),
        ("pre-link-objects", program(&["Scrt1.o", "crti.o"])),
        ("post-link-objects", program(&["libc.a", BUILTINS, "crtn.o"])),
    ];
    target.extend(more.map(|(key, value)| (key.to_string(), value)));
    serde_json::to_string_pretty(&target)
}

/// Puts the crates the ports change in the package.
fn changed_crates(toolchain: &ports::Toolchain, folder: &Path) -> Result<Vec<Crate>> {
    let mut crates = Vec::new();
    let mut changed = userspace::port_patches(toolchain);
    changed.sort();
    for (name, version) in changed {
        let file = toolchain.crate_patches().join(format!("{name}-{version}.toml"));
        let text =
            std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
        let from = text
            .lines()
            .find_map(|line| line.strip_prefix("path = \"")?.strip_suffix('"'))
            .ok_or_else(|| Error::new(format!("{} names no path", file.display())))?;
        let below = format!("crates/{name}-{version}");
        copy_crate(Path::new(from), &folder.join(&below))?;
        crates.push(Crate { name, version, folder: below });
    }
    Ok(crates)
}

/// Puts the crates of [`NAMED`] in the package, with the crates of the tree
/// they are made of and what they read beside them, and gives those an app's
/// build names: the crates themselves, and those of others that the tree
/// changes for them.
fn named(ctx: &Ctx, folder: &Path) -> Result<Vec<Crate>> {
    let mut cmd = process::cargo(ctx);
    cmd.args(["metadata", "--format-version", "1", "--manifest-path", userspace::STD_MANIFEST])
        // The crates that DukUI is made of only when the SDK builds an app
        // for the developer's own computer go too.
        .args(["--features", &[kit::PREVIEW, kit::WINDOW].join(",")])
        .arg("--config")
        .arg(format!("resolver.lockfile-path={:?}", ctx.root.join(userspace::HOST_LOCK)));
    let metadata = process::output(ctx, &mut cmd)?;
    let metadata: Value =
        serde_json::from_slice(&metadata.stdout).map_err(|why| Error::new(why.to_string()))?;
    let below = Path::new("dukui");
    let crates = of_the_tree(&metadata, &NAMED)
        .ok_or_else(|| Error::new("`cargo metadata` of the programs is not what it was"))?;
    let changed: BTreeSet<String> =
        patched::crates(ctx, &patched::PROGRAMS)?.into_iter().map(|krate| krate.name).collect();
    let mut given = Vec::new();
    for (name, (version, manifest)) in crates {
        let inside = manifest
            .parent()
            .and_then(|dir| dir.strip_prefix(&ctx.root).ok())
            .ok_or_else(|| Error::new(format!("{} is outside the tree", manifest.display())))?;
        copy_crate(&ctx.root.join(inside), &folder.join(below).join(inside))?;
        if NAMED.contains(&&*name) || changed.contains(&name) {
            let folder = below.join(inside).display().to_string();
            given.push(Crate { name, version, folder });
        }
    }
    for path in BESIDE {
        let (from, to) = (ctx.root.join(path), folder.join(below).join(path));
        if from.is_dir() {
            image::copy_tree(&from, &to)?;
        } else {
            process::copy(&from, &to)?;
        }
    }
    Ok(given)
}

/// The crates in folders, and not from a registry, that `roots` are built
/// with in what `cargo metadata` wrote, by name: each one's version and
/// `Cargo.toml`. None if the text is not of the shape it had.
fn of_the_tree(metadata: &Value, roots: &[&str]) -> Option<BTreeMap<String, (String, PathBuf)>> {
    let mut packages = BTreeMap::new();
    for package in metadata.get("packages")?.as_array()? {
        packages.insert(package.get("id")?.as_str()?, package);
    }
    let mut needs = BTreeMap::new();
    for node in metadata.get("resolve")?.get("nodes")?.as_array()? {
        let mut built_with = Vec::new();
        for dependency in node.get("deps")?.as_array()? {
            let kinds = dependency.get("dep_kinds")?.as_array()?;
            if kinds.iter().any(|kind| kind.get("kind").and_then(Value::as_str) != Some("dev")) {
                built_with.push(dependency.get("pkg")?.as_str()?);
            }
        }
        needs.insert(node.get("id")?.as_str()?, built_with);
    }
    let name = |id: &str| packages.get(id)?.get("name")?.as_str();
    let root = |root: &&str| packages.keys().copied().find(|id| name(id) == Some(*root));
    let mut pending = roots.iter().map(root).collect::<Option<Vec<&str>>>()?;
    let (mut seen, mut crates) = (BTreeSet::new(), BTreeMap::new());
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let package = packages.get(id)?;
        if package.get("source")?.is_null() {
            let version = package.get("version")?.as_str()?.to_string();
            let manifest = PathBuf::from(package.get("manifest_path")?.as_str()?);
            crates.insert(name(id)?.to_string(), (version, manifest));
        }
        pending.extend(needs.get(id)?);
    }
    Some(crates)
}

/// Copies a crate's folder without what no build of an app reads.
fn copy_crate(from: &Path, to: &Path) -> Result<()> {
    process::create_dir(to)?;
    for entry in std::fs::read_dir(from).context(|| format!("reading {}", from.display()))? {
        let entry = entry.context(|| format!("reading {}", from.display()))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if NOT_BUILT.iter().any(|name| entry.file_name() == *name) {
            continue;
        }
        if source.is_dir() {
            image::copy_tree(&source, &target)?;
        } else {
            process::copy(&source, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packages_target_is_the_trees_with_rusts_own_linker() {
        let tree = include_str!("../../../userspace/targets/x86_64-unknown-radix.json");
        let ours: Value = serde_json::from_str(&target(tree).unwrap()).unwrap();
        let theirs: Value = serde_json::from_str(tree).unwrap();
        let changed: Vec<&str> = ours
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, value)| theirs.get(key) != Some(value))
            .map(|(key, _)| key.as_str())
            .collect();
        let expected = [
            "linker",
            "linker-flavor",
            "post-link-objects",
            "pre-link-args",
            "pre-link-objects",
            "relro-level",
        ];
        assert_eq!(changed, expected);
        for file in ours["pre-link-objects"]["static-pic-exe"].as_array().unwrap() {
            assert!(LIBRARIES.contains(&file.as_str().unwrap()), "{file} is not in the package");
        }
    }

    #[test]
    fn a_dev_package_that_is_too_large_is_not_given_out() {
        assert!(size_allowed("dev", DEV_MOST).is_ok());
        assert!(size_allowed("rust", DEV_MOST * 9).is_ok());
        let why = size_allowed("dev", 61_250_000).unwrap_err().to_string();
        assert!(why.contains("dev is 61.2 MB packed, and it may be 60.0 MB"), "{why}");
    }

    #[test]
    fn a_crates_own_needs_are_found_and_not_those_of_its_tests() {
        let package = |name: &str, source: Option<&str>| {
            serde_json::json!({
                "id": name, "name": name, "version": "1.0.0", "source": source,
                "manifest_path": format!("/t/{name}/Cargo.toml"),
            })
        };
        let needs = |name: &str, kind: Option<&str>| serde_json::json!({ "pkg": name, "dep_kinds": [{ "kind": kind }] });
        let metadata = serde_json::json!({
            "packages": [
                package("dukui", None), package("words", None), package("probe", None),
                package("codes", None), package("serde", Some("registry")), package("other", None),
            ],
            "resolve": { "nodes": [
                { "id": "dukui", "deps": [needs("serde", None), needs("probe", Some("dev"))] },
                { "id": "serde", "deps": [needs("words", None)] },
                { "id": "words", "deps": [needs("codes", Some("build"))] },
                { "id": "codes", "deps": [] },
                { "id": "other", "deps": [needs("words", None)] },
            ] },
        });
        let found = |roots: &[&str]| of_the_tree(&metadata, roots);
        let names = |roots: &[&str]| found(roots).unwrap().into_keys().collect::<Vec<_>>();
        assert_eq!(names(&["dukui"]), ["codes", "dukui", "words"]);
        assert_eq!(names(&["dukui", "other"]), ["codes", "dukui", "other", "words"]);
        assert_eq!(found(&["dukui"]).unwrap()["words"].1, Path::new("/t/words/Cargo.toml"));
        assert!(found(&["dukui", "none"]).is_none(), "one that is not there is no empty one");
    }

    /// The folders of `krate` and of the crates of the tree it is built
    /// with, whatever its features, by what their `Cargo.toml` say.
    fn folders_of(krate: &Path, found: &mut BTreeSet<PathBuf>) {
        let krate = krate.canonicalize().unwrap();
        if !found.insert(krate.clone()) {
            return;
        }
        let manifest = std::fs::read_to_string(krate.join("Cargo.toml")).unwrap();
        let manifest: toml::Value = toml::from_str(&manifest).unwrap();
        let tables = manifest
            .get("target")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(|targets| targets.values())
            .chain([&manifest]);
        for table in tables {
            for needs in ["dependencies", "build-dependencies"] {
                let needs = table.get(needs).and_then(toml::Value::as_table);
                for need in needs.into_iter().flat_map(|needs| needs.values()) {
                    if let Some(path) = need.get("path").and_then(toml::Value::as_str) {
                        folders_of(&krate.join(path), found);
                    }
                }
            }
        }
    }

    /// The Rust files below `folder`, without those of tests.
    fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.is_dir() && name != "tests" {
                sources(&path, found);
            } else if path.extension().is_some_and(|kind| kind == "rs") && name != "tests.rs" {
                found.push(path);
            }
        }
    }

    #[test]
    fn what_the_crates_read_outside_their_folders_is_in_the_package() {
        let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let mut folders = BTreeSet::new();
        folders_of(&tree.join("userspace/programs/dukui/dukui"), &mut folders);
        folders_of(&tree.join("userspace/programs/dukui/dukui-code"), &mut folders);
        folders_of(&tree.join("userspace/programs/web-client"), &mut folders);
        assert!(folders.contains(&tree.join("userspace/programs/dukui/dukui-host")));
        let mut read = 0;
        for krate in &folders {
            let mut files = Vec::new();
            sources(&krate.join("src"), &mut files);
            for file in files {
                let text = std::fs::read_to_string(&file).unwrap();
                // A module of tests is at the end of its file.
                let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                // What an example in a comment includes is an app's.
                let is_code = |line: &&str| !line.trim_start().starts_with("//");
                let code: String = text.split_inclusive('\n').filter(is_code).collect();
                for included in code.split("include_").skip(1) {
                    let Some(named) = included
                        .strip_prefix("str!(\"")
                        .or_else(|| included.strip_prefix("bytes!(\""))
                        .and_then(|rest| rest.split('"').next())
                    else {
                        continue;
                    };
                    let path = file.with_file_name(named).canonicalize().unwrap();
                    let packed = folders.iter().any(|folder| path.starts_with(folder))
                        || BESIDE.iter().any(|beside| path.starts_with(tree.join(beside)));
                    assert!(packed, "{} reads {}", file.display(), path.display());
                    read += 1;
                }
            }
        }
        assert!(read > 0, "no crate reads a file, so this looks in the wrong place");
    }
}
