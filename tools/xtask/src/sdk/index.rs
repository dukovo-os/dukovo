// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob sdk --index`, `--action` and `--local`: the signed index of the packages that
//! `ob sdk` packed, laid out in folders as the releases of `dukovo-os/sdk`
//! are (the `sdk-index` crate says how).
//!
//! `--index` signs with the keys in `--keys DIR`, as the release tool keeps
//! them: `root.json`, which a person signed, and `ROLE.key` for each role
//! whose secret half is a file; `--serial` adds the release key of that
//! YubiKey. The repository is `out/sdk/repository`. A folder that holds the
//! index published last keeps its packages listed, so fetch that index
//! there before signing on a machine that has not.
//!
//! `--action FOLDER` lays out `dukovo-os/setup-dukovo`, the GitHub Action,
//! which brings a job the builds of `dukovo` by their SHA-256.
//!
//! `--local FOLDER` signs with keys made for the folder, which `dukovo`
//! trusts only when its variables name them.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use app_build::kit::About;
use sdk_index::make::{self, Keys, Target};
use sdk_index::{Channel, DUKOVO, Entry, INDEX_TAG, Number, Package, Program, Rust};
use system_release::yubikey::{self, RELEASE_SLOT, YubiKey};

use super::dev;
use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result, VERSION, image};

/// The packages an SDK may have.
pub const PARTS: [&str; 3] = ["rust", "dev", "machine"];

/// The oldest `dukovo` that can read the packages packed now.
const OLDEST_DUKOVO: &str = "1.0.0-alpha.1";

/// What rustup fetches for the nightly: the archives of its minimal profile
/// with rust-src, Clippy and rustfmt, for one host.
const NIGHTLY_DOWNLOAD: u64 = 150_000_000;

/// The repository below `out/sdk`.
const REPOSITORY: &str = "repository";

/// The builds of `dukovo` and of the programs that draw its windows to put in
/// the index, below `out/sdk`, each named `NAME-SYSTEM`, such as
/// `dukovo-preview-linux-x86_64`, with `.exe` for Windows.
const PROGRAMS: &str = "programs";

/// The folder below `--local`'s that holds its keys.
const LOCAL_KEYS: &str = "keys";

/// Every archive and program below `sdk`, with what the index says of it.
fn targets(sdk: &Path, channel: Option<Channel>) -> Result<Vec<Target>> {
    let mut found = Vec::new();
    for name in names(sdk)? {
        let Ok(number) = name.parse::<Number>() else { continue };
        for part in PARTS {
            let file = sdk.join(&name).join(make::archive_name(part));
            if !file.is_file() {
                continue;
            }
            let contents = make::contents(&file).map_err(Error::new)?;
            let rust = contents
                .kit
                .filter(|_| part == "rust")
                .map(|kit| toml::from_str::<About>(&kit))
                .transpose()
                .map_err(|why| Error::new(format!("{}: {why}", file.display())))?
                .map(|about| Rust { channel: about.rust, download: NIGHTLY_DOWNLOAD });
            if part == "rust" && rust.is_none() {
                return Err(Error::new(format!("{} has no kit.toml", file.display())));
            }
            let entry = Entry::Package(Package {
                sdk: number,
                part: part.to_string(),
                channel: channel.unwrap_or_else(|| number.channel()),
                unpacked: contents.unpacked,
                dukovo: OLDEST_DUKOVO.into(),
                rust,
            });
            found.push(Target { entry, file });
        }
    }
    let programs = sdk.join(PROGRAMS);
    for file in names(&programs)? {
        let Some(program) = program(&file) else { continue };
        found.push(Target { entry: Entry::Program(program), file: programs.join(&file) });
    }
    if found.is_empty() {
        return Err(Error::new(format!("there is nothing packed in {}", sdk.display()))
            .hint("`./ob sdk` makes the packages."));
    }
    Ok(found)
}

/// The program whose build is in the file `file`: a system's name is two
/// words, `linux-x86_64`.
fn program(file: &str) -> Option<Program> {
    let words = file.strip_suffix(".exe").unwrap_or(file);
    let (rest, processor) = words.rsplit_once('-')?;
    let (name, system) = rest.rsplit_once('-')?;
    let is_ours = name == DUKOVO || name.starts_with("dukovo-");
    is_ours.then(|| Program {
        name: name.to_string(),
        version: VERSION.into(),
        system: format!("{system}-{processor}"),
    })
}

/// The names in `folder`, sorted: none when it is not there.
fn names(folder: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(why) => return Err(Error::new(format!("reading {}: {why}", folder.display()))),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.context(|| format!("reading {}", folder.display()))?;
        names.extend(entry.file_name().into_string().ok());
    }
    names.sort();
    Ok(names)
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}

/// The channel `--channel` names.
///
/// # Errors
///
/// If it names none.
pub fn channel(name: Option<&str>) -> Result<Option<Channel>> {
    match name {
        None => Ok(None),
        Some("stable") => Ok(Some(Channel::Stable)),
        Some("beta") => Ok(Some(Channel::Beta)),
        Some(other) => Err(Error::new(format!("--channel is stable or beta, not `{other}`"))),
    }
}

/// `ob sdk --index`: signs the index into `out/sdk/repository`.
///
/// # Errors
///
/// If there is nothing packed, a key is missing, or a file cannot be
/// written.
pub fn sign(ctx: &Ctx, keys: &Path, serial: Option<&str>, channel: Option<Channel>) -> Result<()> {
    let sdk = ctx.out.join("sdk");
    let targets = targets(&sdk, channel)?;
    let mut keys = Keys::read(keys).map_err(Error::new)?;
    if let Some(serial) = serial {
        let serial: u64 =
            serial.parse().map_err(|_| Error::new("--serial takes a YubiKey's serial number"))?;
        let helper = ctx.root.join(crate::catalog::YUBIKEY_HELPER);
        let key = yubikey::public_key(&helper, serial, RELEASE_SLOT).map_err(Error::new)?;
        keys.signers.push(Box::new(YubiKey::new(&helper, serial, RELEASE_SLOT, key)));
    }
    let repository = sdk.join(REPOSITORY);
    step("Signing the index of the SDK's packages");
    make::write(&repository, &targets, &keys, now()).map_err(Error::new)?;
    println!("\nThe repository is in {}. Upload each folder to its release:", repository.display());
    for release in names(&repository)? {
        let folder = ctx.display(&repository.join(&release));
        println!("  gh release upload {release} {folder}/* --repo dukovo-os/sdk --clobber");
    }
    println!(
        "Upload `{INDEX_TAG}` last, when the packages it lists are there, and sign again before the \
         timestamp expires."
    );
    Ok(())
}

/// The Action's files in the tree.
const ACTION: &str = "userspace/programs/sdk/setup-dukovo";
/// Its list of the builds of `dukovo` it brings.
const ACTION_LIST: &str = "programs";
const README: &str = "README.md";

/// `ob sdk --action FOLDER`: lays the repository of the GitHub Action out in
/// `folder`, with the builds of `dukovo` in `out/sdk/programs` in its list.
///
/// # Errors
///
/// If there is no build, or a file cannot be read or written.
pub fn action(ctx: &Ctx, folder: &Path) -> Result<()> {
    let source = ctx.root.join(ACTION);
    let programs: Vec<Target> = targets(&ctx.out.join("sdk"), None)?;
    let mut list = std::fs::read_to_string(source.join(ACTION_LIST))
        .context(|| format!("reading {}", source.join(ACTION_LIST).display()))?;
    let head = list.len();
    for target in &programs {
        let Entry::Program(program) = &target.entry else { continue };
        if program.name != DUKOVO {
            continue;
        }
        let sha256 = process::sha256(ctx, &target.file)?;
        list.push_str(&format!("{} {} {sha256}\n", program.version, program.system));
    }
    if list.len() == head {
        return Err(Error::new("out/sdk/programs has no build of dukovo, which the Action brings"));
    }
    image::copy_tree(&source, folder)?;
    let write = |name: &str, text: String| {
        let path = folder.join(name);
        std::fs::write(&path, text).context(|| format!("writing {}", path.display()))
    };
    write(ACTION_LIST, list)?;
    // It says which release of the Action to name, which is this one.
    let readme = source.join(README);
    let words =
        std::fs::read_to_string(&readme).context(|| format!("reading {}", readme.display()))?;
    write(README, words.replace("{release}", VERSION))?;
    for license in dev::OURS {
        process::copy(&ctx.root.join(license), &folder.join(license))?;
    }
    println!("The Action is in {}.", ctx.display(folder));
    Ok(())
}

/// `ob sdk --local FOLDER`: makes a repository in `folder` for trying
/// things, signed with keys of its own.
///
/// # Errors
///
/// If there is nothing packed or the folder cannot be written.
pub fn local(ctx: &Ctx, folder: &Path, channel: Option<Channel>) -> Result<()> {
    let folder = std::path::absolute(folder)
        .context(|| format!("finding the folder {}", folder.display()))?;
    let root = write_local(&ctx.out.join("sdk"), &folder, channel)?;
    println!(
        "\nA repository signed with a key made for it is in {}.\nTo use it:\n  \
         export DUKOVO_SDK_MIRROR={}\n  export DUKOVO_SDK_ROOT={}",
        folder.display(),
        folder.display(),
        root.display()
    );
    Ok(())
}

/// Writes the repository of `--local`, and gives the root's file. The keys
/// of a folder stay, so that what trusted it still does.
fn write_local(sdk: &Path, folder: &Path, channel: Option<Channel>) -> Result<PathBuf> {
    let targets = targets(sdk, channel)?;
    let keys = folder.join(LOCAL_KEYS);
    let root = keys.join("root.json");
    let signers = if root.is_file() { Keys::read(&keys) } else { Keys::throwaway(&keys, now()) };
    make::write(folder, &targets, &signers.map_err(Error::new)?, now()).map_err(Error::new)?;
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn the_packed_packages_and_programs_are_what_the_index_lists() {
        let dir = std::env::temp_dir().join(format!("xtask-sdk-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sdk = dir.join("sdk");
        assert!(targets(&sdk, None).is_err(), "nothing packed is an error");
        let kit = "sdk = \"1.0\"\nrust = \"nightly-2026-10-15\"\ngiven = []\nchanged = []\n";
        put(&dir.join("rust/kit.toml"), kit);
        put(&dir.join("dev/icons/index.toml"), "icons");
        std::fs::create_dir_all(sdk.join("1.0")).unwrap();
        for part in ["rust", "dev"] {
            make::pack(&dir.join(part), &sdk.join("1.0").join(make::archive_name(part))).unwrap();
        }
        put(&sdk.join("programs/dukovo-windows-x86_64.exe"), "program");
        put(&sdk.join("programs/dukovo-preview-linux-aarch64"), "window");
        put(&sdk.join("programs/README"), "other");
        let found = targets(&sdk, None).unwrap();
        let paths: Vec<String> = found.iter().map(|target| target.entry.path()).collect();
        let window = format!("dukovo-preview/{VERSION}/linux-aarch64");
        let program = format!("dukovo/{VERSION}/windows-x86_64");
        assert_eq!(paths, ["1.0/rust.tar.zst", "1.0/dev.tar.zst", &window, &program]);
        let Entry::Package(rust) = &found[0].entry else { panic!("{found:?}") };
        assert_eq!(rust.rust.as_ref().unwrap().channel, "nightly-2026-10-15");
        assert_eq!((rust.channel, rust.unpacked), (Channel::Stable, kit.len() as u64));
        let folder = dir.join("local");
        let root = write_local(&sdk, &folder, Some(Channel::Beta)).unwrap();
        let first = std::fs::read(&root).unwrap();
        write_local(&sdk, &folder, None).unwrap();
        assert_eq!(std::fs::read(&root).unwrap(), first, "the root stays");
        assert!(folder.join("index/timestamp.json").is_file());
        assert_eq!(std::fs::read_dir(folder.join("1.0")).unwrap().count(), 2);

        // The Action brings `dukovo` alone, by its hash.
        let ctx = Ctx { out: dir.clone(), ..Ctx::load(false).unwrap() };
        let folder = dir.join("action");
        action(&ctx, &folder).unwrap();
        let list = std::fs::read_to_string(folder.join(ACTION_LIST)).unwrap();
        let line = format!("{VERSION} windows-x86_64 ");
        let lines: Vec<&str> = list.lines().filter(|line| !line.starts_with('#')).collect();
        assert!(matches!(lines[..], [one] if one.strip_prefix(&line).is_some_and(|sha256| {
            sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        })));
        for file in ["action.yml", "setup.sh", "report/action.yml", "README.md", "LICENSE-MIT"] {
            assert!(folder.join(file).is_file(), "{file}");
        }
        let words = std::fs::read_to_string(folder.join(README)).unwrap();
        assert!(words.contains(&format!("dukovo-os/setup-dukovo@v{VERSION}\n")), "{words}");
        assert!(!words.contains("{release}"), "{words}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_channel_is_stable_or_beta() {
        assert_eq!(channel(Some("beta")).unwrap(), Some(Channel::Beta));
        assert_eq!(channel(None).unwrap(), None);
        assert!(channel(Some("nightly")).is_err());
    }
}
