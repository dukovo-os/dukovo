// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob app`: builds an app's folder for Dukovo, packs its bundle and opens
//! it in the tree's image, as `dukui run` asks (section 5 of the DukUI
//! design).
//!
//! The folder is one `dukui new` wrote: a Cargo package and a
//! `bundle.toml` with the app's ID, name and an icon of the system's set.
//! It is built as the tree builds its programs on Rust's standard library
//! ([`userspace::std_cargo_at`]), against the same toolchain, with its own
//! `Cargo.lock`, which is brought to the versions the tree patches and
//! given only the patched crates it reaches ([`app_build::patches`]), and its own
//! target folder, `target/apps/<package>`. The
//! bundle's folder holds the program in `bin/`, the manifest `ob` writes
//! from `bundle.toml`, the icon in `resources/`, the app's `i18n/`
//! folder, which `launch` reads its translations from, and its `skills/`.
//! What the app offers AI clients is made from its `commands/` folder and
//! held to the build's rules ([`bundles::actions`]). It is signed with
//! the build's key and packed as the catalog's bundles are
//! ([`bundles::pack_app`]), into `out/apps`.
//!
//! Without `--no-open`, a FAT disk holding the bundle and a script is
//! attached to the installed system `ob run --installed` boots, with a
//! graphics card and a tablet for the desktop. A live system mounts no
//! disk but its own and has no room to install a bundle. Dukovo cannot
//! start the app by itself, so what to do at its console is printed first.
//! When the build fails, `cargo`'s output above the error says why; when
//! the machine does not show the app, look at `/devices/kmsg` for the
//! bundle's lines.

use std::path::{Path, PathBuf};

use app_build::patches::{self, Patch};
use dkv::actions::Declared;
use manifest::bundle::actions::SKILLS;

use crate::process::{self, step};
use crate::{Args, Context, Ctx, Error, Result, bundles, image, ports, qemu, userspace};

/// What `bundle.toml` and `Cargo.toml` say of an app.
#[derive(Debug, PartialEq, Eq)]
struct App {
    /// The app's folder.
    folder: PathBuf,
    /// The bundle's ID, `org.example.counter`.
    id: String,
    /// What people call the app.
    name: String,
    /// The name of an icon of the system's set.
    icon: String,
    /// The Cargo package, whose program is built.
    package: String,
    /// The package's version, which the bundle has.
    version: String,
    /// What the names of the app's tools start with, when its ID does not
    /// say.
    short_name: Option<String>,
    /// Whether what the app is run with can run code or reach its data.
    arguments_reach_data: bool,
    /// What the app is to AI clients.
    actions: Declared,
}

/// The publisher and the license the manifest of an app built here names,
/// until the app has a place to say its own.
const PUBLISHER: &str = "Built with dukui run";
const LICENSE: &str = "MIT";

/// What the display permission asks, as the desktop's tests write it.
const PERMISSIONS: &str = r#"{"display": {"need": "required"}}"#;

/// Where the system's icons are, below the tree's root.
const ICONS: &str = userspace::ICONS;

/// Where the bundle keeps its icon, and the name the manifest gives it.
const ICON_PATH: &str = "resources/app.svg";

/// The label of the disk the bundle is on.
const DISK_LABEL: &str = "DUKUIAPP";

/// The script on the disk: installs the bundle and runs the app, in the
/// desktop `desktop` starts.
const SCRIPT_NAME: &str = "dukui-run.sh";

/// The disk is at least this big, in KiB, as FAT32 needs 65525 clusters.
const DISK_MIN_KIB: u64 = 64 * 1024;

/// The machine's graphics card and tablet, as the desktop's boot tests
/// give theirs.
const CARD_AND_TABLET: [&str; 6] = [
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
];

/// `./ob app FOLDER [--no-open] [--released]`.
pub fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    let open = !args.flag("--no-open");
    let released = args.flag("--released");
    let Some(folder) = args.positional() else {
        crate::bail!("`./ob app` needs the app's folder; see `./ob help app`");
    };
    args.finish()?;
    let folder = Path::new(&folder)
        .canonicalize()
        .context(|| format!("cannot find the app's folder {folder}"))?;
    let app = App::read(&folder)?;
    let bundle = bundle_of(ctx, &app)?;
    println!("\nBundle ready: {}", ctx.display(&bundle));
    if released {
        bundles::actions::release(ctx, &app.folder, &app.version)?;
    }
    if open {
        boot(ctx, &app, &bundle)?;
    }
    Ok(())
}

/// Builds the app in `folder` for Dukovo and packs its bundle, as `./ob
/// app FOLDER --no-open` does, and gives the bundle's file. The boot test
/// of the counter takes its bundle this way.
///
/// # Errors
///
/// If the folder is no app, or the build or the packing fails.
pub fn bundle(ctx: &Ctx, folder: &Path) -> Result<PathBuf> {
    let folder = folder
        .canonicalize()
        .context(|| format!("cannot find the app's folder {}", folder.display()))?;
    bundle_of(ctx, &App::read(&folder)?)
}

fn bundle_of(ctx: &Ctx, app: &App) -> Result<PathBuf> {
    let program = build(ctx, app)?;
    pack(ctx, app, &program)
}

impl App {
    /// Reads the app in `folder`: its `bundle.toml` and `Cargo.toml`.
    fn read(folder: &Path) -> Result<App> {
        let bundle = read_table(&folder.join("bundle.toml"))?;
        let cargo = read_table(&folder.join("Cargo.toml"))?;
        let bundle_text = |key: &str| {
            bundle.get(key).and_then(toml::Value::as_str).map(str::to_string).ok_or_else(|| {
                Error::new(format!(
                    "{} has no `{key}` line with text",
                    folder.join("bundle.toml").display()
                ))
            })
        };
        let package = |key: &str| {
            cargo
                .get("package")
                .and_then(|package| package.get(key))
                .and_then(toml::Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| {
                    Error::new(format!(
                        "{} has no package `{key}` with text",
                        folder.join("Cargo.toml").display()
                    ))
                })
        };
        let wrong = |key: &str, why: &dyn std::fmt::Display| {
            Error::new(format!("{}: `{key}`: {why}", folder.join("bundle.toml").display()))
        };
        let actions = match bundle.get("actions") {
            Some(table) => table.clone().try_into().map_err(|why| wrong("actions", &why))?,
            None => Declared::default(),
        };
        let short_name = match bundle.get("short_name") {
            Some(toml::Value::String(short)) => Some(short.clone()),
            Some(_) => return Err(wrong("short_name", &"it is text")),
            None => None,
        };
        let reach = "arguments_reach_data";
        let arguments_reach_data = match bundle.get(reach) {
            Some(toml::Value::Boolean(reach)) => *reach,
            Some(_) => return Err(wrong(reach, &"it is true or false")),
            None => false,
        };
        Ok(App {
            folder: folder.to_path_buf(),
            id: bundle_text("id")?,
            name: bundle_text("name")?,
            icon: bundle_text("icon")?,
            package: package("name")?,
            version: package("version")?,
            short_name,
            arguments_reach_data,
            actions,
        })
    }

    /// The name of the program in the bundle: the last part of the ID, as
    /// the manifest's template names its program.
    fn program(&self) -> &str {
        self.id.rsplit('.').next().unwrap_or(&self.id)
    }

    /// The bundle's `manifest.json` without its `actions`.
    fn manifest(&self) -> Result<String> {
        let template = manifest::bundle::template(&self.id, &self.name, PUBLISHER, LICENSE);
        let summary = format!("{}, built by dukui run", self.name);
        let mut text = template
            .replace("\"version\": \"0.1.0\"", &format!("\"version\": \"{}\"", self.version))
            .replace(
                "\"permissions\": {}",
                &format!("\"icon\": \"{ICON_PATH}\",\n  \"permissions\": {PERMISSIONS}"),
            )
            .replace(
                &format!("\"summary\": \"What {} does, in a few words\"", self.name),
                &format!("\"summary\": \"{summary}\""),
            );
        if let Some(short) = &self.short_name {
            let short = serde_json::Value::from(short.as_str()).to_string();
            text = bundles::actions::with_field(&text, "short_name", &short);
        }
        if self.arguments_reach_data {
            text = bundles::actions::with_field(&text, "arguments_reach_data", "true");
        }
        dkv::signed::parse_manifest(text.as_bytes())
            .map_err(|why| Error::new(format!("the manifest of {}: {why}", self.id)))?;
        Ok(text)
    }
}

/// The table in the TOML file `path`.
fn read_table(path: &Path) -> Result<toml::Table> {
    let text = std::fs::read_to_string(path).context(|| format!("reading {}", path.display()))?;
    text.parse().map_err(|why| Error::new(format!("{}: {why}", path.display())))
}

/// Builds the app's program for Dukovo and gives its file.
fn build(ctx: &Ctx, app: &App) -> Result<PathBuf> {
    userspace::install_headers(ctx)?;
    let ports = ports::build_all(ctx, &[])?;
    let target = ctx.target.join("apps").join(&app.package);
    userspace::forget_stale_std_in(ctx, &ports.toolchain, &target)?;
    step(&format!("Building {} for Dukovo", app.id));
    seed_lock(ctx, app)?;
    let manifest = app.folder.join("Cargo.toml");
    let own_lock = app.folder.join("Cargo.lock");
    let patches = patched(ctx, &ports.toolchain)?;
    step("Resolving the app's crates");
    let used = patches::settle(&own_lock, &app.package, &patches, &step, |subcommand| {
        let mut cmd = process::cargo(ctx);
        cmd.args([subcommand, "--manifest-path"]).arg(&manifest);
        cmd
    })?;
    // The build has a lock of its own, in which Cargo puts the patched
    // crates in place of crates.io's.
    let lock = target.join("Cargo.lock");
    process::copy(&own_lock, &lock)?;
    let cargo = target.join("cargo");
    ports.toolchain.write_cargo_of(ctx, &port_crates(&used), &cargo)?;
    let mut cmd = userspace::std_cargo_with(ctx, &cargo, "build", &manifest)?;
    cmd.env("CARGO_TARGET_DIR", &target)
        .arg("--release")
        .arg("--config")
        .arg(format!("resolver.lockfile-path={:?}", lock.display().to_string()))
        .args(patches::configs(&used));
    process::run(ctx, &mut cmd)?;
    Ok(target.join(userspace::STD_TARGET_NAME).join("release").join(&app.package))
}

/// Every crate the tree builds its programs with a change of its own: from
/// the tree ([`crate::patched::PROGRAMS`]), and from the ports, whose
/// folders Cargo for Radix gives Cargo itself.
fn patched(ctx: &Ctx, toolchain: &ports::Toolchain) -> Result<Vec<Patch>> {
    let set = &crate::patched::PROGRAMS;
    let tree = crate::patched::crates(ctx, set)?.into_iter().map(|krate| Patch {
        dir: Some(crate::patched::dir(ctx, set, &krate)),
        name: krate.name,
        version: krate.version,
    });
    let ports = userspace::port_patches(toolchain).into_iter().map(|(name, version)| Patch {
        name,
        version,
        dir: None,
    });
    Ok(tree.chain(ports).collect())
}

/// Those of `patches` that are the ports', as `<name>-<version>`.
fn port_crates(patches: &[Patch]) -> Vec<String> {
    let ports = patches.iter().filter(|patch| patch.dir.is_none());
    ports.map(|patch| format!("{}-{}", patch.name, patch.version)).collect()
}

/// Gives an app that has no `Cargo.lock` that of the programs' host builds,
/// as `dukui new` does, so that it is built with the tree's versions of its
/// crates and not the newest ones crates.io has. Cargo keeps the entries
/// the app uses, adds its own package and drops the rest.
fn seed_lock(ctx: &Ctx, app: &App) -> Result<()> {
    let lock = app.folder.join("Cargo.lock");
    if lock.exists() {
        return Ok(());
    }
    process::copy(&ctx.root.join(userspace::HOST_LOCK), &lock)
}

/// A program of the tree that a boot test installs as an app of its own.
pub(crate) struct OfTheTree<'a> {
    /// The crate's folder, whose `commands/`, `skills/` and `i18n/` say
    /// what the app offers.
    pub(crate) folder: &'a Path,
    /// The bundle's ID.
    pub(crate) id: &'a str,
    /// What people call the app.
    pub(crate) name: &'a str,
    /// The name of an icon of the system's set.
    pub(crate) icon: &'a str,
    /// What the app is to AI clients, as a `bundle.toml`'s `[actions]`.
    pub(crate) actions: Declared,
}

/// Packs `of` as [`bundle`] packs an app's folder, and gives the bundle's
/// file. Its command is the script `entry`, which runs `program`, copied
/// beside it under the program's own file name.
///
/// # Errors
///
/// If the app breaks a rule of the bundle build, or the packing fails.
pub(crate) fn bundle_of_the_tree(
    ctx: &Ctx,
    of: OfTheTree<'_>,
    entry: &Path,
    program: &Path,
) -> Result<PathBuf> {
    let package = program.file_name().map(|name| name.to_string_lossy().into_owned());
    let app = App {
        folder: of.folder.to_path_buf(),
        id: of.id.to_owned(),
        name: of.name.to_owned(),
        icon: of.icon.to_owned(),
        package: package.unwrap_or_default(),
        version: "0.1.0".to_owned(),
        short_name: None,
        arguments_reach_data: false,
        actions: of.actions,
    };
    let folder = ctx.target.join("apps").join(&app.package).join("bundle");
    stage(ctx, &app, entry, &folder)?;
    let held = folder.join("bin").join(&app.package);
    process::copy(program, &held)?;
    std::fs::set_permissions(&held, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .context(|| format!("writing {}", held.display()))?;
    step(&format!("Packing {} {}", app.id, app.version));
    bundles::pack_app(ctx, &folder, &app.id, &app.version)
}

/// Makes the bundle's folder from the built `program` and packs it.
fn pack(ctx: &Ctx, app: &App, program: &Path) -> Result<PathBuf> {
    let folder = ctx.target.join("apps").join(&app.package).join("bundle");
    stage(ctx, app, program, &folder)?;
    step(&format!("Packing {} {}", app.id, app.version));
    bundles::pack_app(ctx, &folder, &app.id, &app.version)
}

/// Puts what the bundle holds in `folder`, which is made afresh.
fn stage(ctx: &Ctx, app: &App, program: &Path, folder: &Path) -> Result<()> {
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    process::create_dir(folder)?;
    let manifest = folder.join(dkv::MANIFEST);
    let programs = [program.to_path_buf()];
    let text = bundles::actions::add(&app.folder, &app.manifest()?, &app.actions, &programs)?;
    std::fs::write(&manifest, text).context(|| format!("writing {}", manifest.display()))?;
    let installed = folder.join("bin").join(app.program());
    process::copy(program, &installed)?;
    std::fs::set_permissions(&installed, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .context(|| format!("writing {}", installed.display()))?;
    let icon = ctx.root.join(ICONS).join(format!("{}.svg", app.icon));
    if !icon.is_file() {
        crate::bail!(
            "the icon `{}` of {} is not in the system's set (the files of {ICONS}); name one \
             of them in bundle.toml",
            app.icon,
            app.folder.join("bundle.toml").display()
        );
    }
    process::copy(&icon, &folder.join(ICON_PATH))?;
    for name in ["i18n", SKILLS] {
        let from = app.folder.join(name);
        if from.is_dir() {
            image::copy_tree(&from, &folder.join(name))?;
        }
    }
    Ok(())
}

/// The script on the disk: installs the bundle that is beside it and runs
/// the app, which the desktop's command does.
fn script(app: &App, bundle: &Path) -> String {
    let file = bundle.file_name().map(|name| name.to_string_lossy().into_owned());
    format!(
        "here=$(dirname \"$0\")\nbundle install --yes \"$here/{}\" || exit 1\nexec bundle run {}\n",
        file.unwrap_or_default(),
        app.id
    )
}

/// The command to type at the booted system's console, as the disk's
/// folder is named there: the disk is the only one `ob run` adds, so it is
/// the one whose script exists.
fn console_command() -> String {
    format!("desktop sh /volumes/*/{SCRIPT_NAME}")
}

/// What the person does once the system has started. An installed system
/// keeps the accounts, and a new image has none, so the first sign-in
/// makes one.
fn instructions() -> String {
    format!(
        "    The desktop needs QEMU's window: a serial line has none.\n\
         \x20   When the system has started, in that window:\n\
         \x20   1. Sign in. The system has no account yet, so it first asks you to make one:\n\
         \x20      a name, a full name, and a password, twice.\n\
         \x20   2. Type:  {}\n\
         \x20   What the system writes is gone when QEMU ends.",
        console_command()
    )
}

/// The arguments for `ob run`: an installed system, and after `--` the
/// card, the tablet and the disk at `disk`.
fn run_arguments(disk: &Path) -> Vec<String> {
    let mut arguments = vec!["--installed".to_string(), "--".to_string()];
    arguments.extend(CARD_AND_TABLET.iter().map(ToString::to_string));
    arguments.extend([
        "-drive".to_string(),
        format!("file={},format=raw,if=none,id=app", qemu::option_value(disk)),
        "-device".to_string(),
        "virtio-blk-pci,drive=app".to_string(),
    ]);
    arguments
}

/// Makes the disk with the bundle and the script, and boots the tree's
/// image with it.
fn boot(ctx: &Ctx, app: &App, bundle: &Path) -> Result<()> {
    let staging = ctx.target.join("apps").join(&app.package).join("disk");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).context(|| format!("removing {}", staging.display()))?;
    }
    process::create_dir(&staging)?;
    let file = bundle.file_name().ok_or_else(|| Error::new("the bundle has no name"))?;
    process::copy(bundle, &staging.join(file))?;
    let script_file = staging.join(SCRIPT_NAME);
    std::fs::write(&script_file, script(app, bundle))
        .context(|| format!("writing {}", script_file.display()))?;
    let size = std::fs::metadata(bundle).context(|| format!("reading {}", bundle.display()))?.len();
    let kib = (size * 2 / 1024 + 1024).max(DISK_MIN_KIB);
    let disk = ctx.out.join("apps").join(format!("{}.img", app.id));
    image::make_fat_disk(&disk, kib, DISK_LABEL, &staging, image::image_time(ctx))?;
    eprintln!("{}", instructions());
    qemu::run_command(ctx, &mut Args::new("run", run_arguments(&disk)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time the other tests of the build tool give the host's filesystem
    /// clock, which keeps the first time it is given.
    const EPOCH: u64 = 1_793_592_777;

    fn scratch(name: &str) -> Ctx {
        let root = std::env::temp_dir().join(format!("ob-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    /// An app folder as `dukui new counter` writes it.
    fn counter(ctx: &Ctx) -> App {
        let folder = ctx.root.join("counter");
        std::fs::create_dir_all(folder.join("i18n/en-US")).unwrap();
        std::fs::write(
            folder.join("Cargo.toml"),
            "[package]\nname = \"counter\"\nversion = \"0.2.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        std::fs::write(
            folder.join("bundle.toml"),
            "id = \"org.example.counter\"\nname = \"Counter\"\nicon = \"accessories-calculator\"\n",
        )
        .unwrap();
        std::fs::write(folder.join("i18n/en-US/main.ftl"), "app-name = Counter\n").unwrap();
        App::read(&folder).unwrap()
    }

    /// A tree with the icon the counter names, as the tree holds it.
    fn tree_with_icon(ctx: &Ctx) {
        let icons = ctx.root.join(ICONS);
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("accessories-calculator.svg"), "<svg/>").unwrap();
    }

    #[test]
    fn an_app_is_read_from_its_bundle_toml_and_its_package() {
        let ctx = scratch("read");
        let app = counter(&ctx);
        assert_eq!(app.id, "org.example.counter");
        assert_eq!(app.name, "Counter");
        assert_eq!(app.icon, "accessories-calculator");
        assert_eq!(app.package, "counter");
        assert_eq!(app.version, "0.2.0");
        assert_eq!(app.program(), "counter");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn what_the_app_is_to_clients_is_read_from_its_bundle_toml() {
        let ctx = scratch("actions");
        let app = counter(&ctx);
        let path = app.folder.join("bundle.toml");
        let base = std::fs::read_to_string(&path).unwrap();
        let read = |more: &str| {
            std::fs::write(&path, format!("{base}{more}")).unwrap();
            App::read(&app.folder)
        };
        let app = read(
            "short_name = \"count\"\narguments_reach_data = true\n[actions]\nkinds = [\"tasks\"]\n",
        )
        .unwrap();
        assert_eq!(app.actions.kinds, ["tasks"]);
        let parsed = manifest::bundle::from_json(&app.manifest().unwrap()).unwrap();
        assert_eq!(parsed.short_name(), Some("count"));
        assert!(parsed.arguments_reach_data);
        for (more, part) in [
            ("short_name = 1\n", "`short_name`: it is text"),
            ("arguments_reach_data = 1\n", "`arguments_reach_data`: it is true or false"),
            ("[actions]\nkind = []\n", "`actions`: unknown field `kind`"),
        ] {
            let said = read(more).unwrap_err().to_string();
            assert!(said.contains(part), "{part}: {said}");
        }
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn a_folder_without_the_files_or_the_lines_is_refused_with_what_is_missing() {
        let ctx = scratch("refused");
        let app = counter(&ctx);
        std::fs::write(app.folder.join("bundle.toml"), "id = \"org.example.counter\"\n").unwrap();
        let said = App::read(&app.folder).unwrap_err().to_string();
        assert!(said.contains("`name`"), "{said}");
        std::fs::remove_file(app.folder.join("Cargo.toml")).unwrap();
        let said = App::read(&app.folder).unwrap_err().to_string();
        assert!(said.contains("Cargo.toml"), "{said}");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_manifest_is_valid_and_has_the_apps_id_version_icon_and_a_window() {
        let ctx = scratch("manifest");
        let app = counter(&ctx);
        let text = app.manifest().unwrap();
        let parsed = manifest::bundle::from_json(&text).unwrap();
        assert_eq!(parsed.id, *"org.example.counter");
        assert!(text.contains("\"version\": \"0.2.0\""), "{text}");
        assert!(text.contains("\"icon\": \"resources/app.svg\""), "{text}");
        assert!(text.contains("\"display\""), "{text}");
        assert!(text.contains("Counter, built by dukui run"), "{text}");
        assert!(text.contains("\"path\": { \"x86_64\": \"bin/counter\" }"), "{text}");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn an_app_without_a_lock_takes_the_programs_and_one_with_its_own_keeps_it() {
        let ctx = scratch("lock");
        let app = counter(&ctx);
        let programs = ctx.root.join(userspace::HOST_LOCK);
        std::fs::create_dir_all(programs.parent().unwrap()).unwrap();
        std::fs::write(&programs, "version = 4\n").unwrap();
        seed_lock(&ctx, &app).unwrap();
        let lock = app.folder.join("Cargo.lock");
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), "version = 4\n");
        std::fs::write(&lock, "version = 3\n").unwrap();
        seed_lock(&ctx, &app).unwrap();
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), "version = 3\n");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_bundle_holds_the_program_the_manifest_the_icon_and_the_translations() {
        let ctx = scratch("stage");
        tree_with_icon(&ctx);
        let app = counter(&ctx);
        let program = ctx.root.join("built");
        std::fs::write(&program, "program").unwrap();
        let folder = ctx.root.join("bundle");
        std::fs::create_dir_all(folder.join("stale")).unwrap();
        stage(&ctx, &app, &program, &folder).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("bin/counter")).unwrap(), "program");
        assert_eq!(std::fs::read_to_string(folder.join("resources/app.svg")).unwrap(), "<svg/>");
        assert_eq!(
            std::fs::read_to_string(folder.join("i18n/en-US/main.ftl")).unwrap(),
            "app-name = Counter\n"
        );
        assert_eq!(
            std::fs::read_to_string(folder.join("manifest.json")).unwrap(),
            app.manifest().unwrap()
        );
        assert!(!folder.join("stale").exists(), "the folder is made afresh");
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(folder.join("bin/counter")).unwrap().permissions(),
        );
        assert_eq!(mode & 0o111, 0o111);
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_bundle_holds_the_skills_and_offers_the_commands() {
        let ctx = scratch("offers");
        tree_with_icon(&ctx);
        let app = counter(&ctx);
        let program = ctx.root.join("built");
        std::fs::write(&program, "program").unwrap();
        let commands = app.folder.join("commands");
        std::fs::create_dir_all(&commands).unwrap();
        let text = "prefix = \"counter\"\n\n[commands.increment]\ndescription = \"Adds one.\"\n";
        std::fs::write(commands.join("counter.toml"), text).unwrap();
        let skill = app.folder.join("skills/counter-tally");
        std::fs::create_dir_all(&skill).unwrap();
        let head = "---\nname: counter-tally\ndescription: Counts.\n\
                    allowed-tools: counter_increment\n---\n";
        std::fs::write(skill.join("SKILL.md"), head).unwrap();
        pack(&ctx, &app, &program).unwrap();
        let folder = ctx.target.join("apps/counter/bundle");
        let manifest = dkv::signed::check_folder(&folder).unwrap().manifest;
        let actions = manifest.actions.unwrap();
        assert_eq!(actions.list[0].name, *"increment");
        assert_eq!(actions.skills[0].files.len(), 1);
        assert!(folder.join("skills/counter-tally/SKILL.md").is_file());
        assert!(!folder.join("commands").exists(), "the manifest has what it says");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn an_app_of_the_tree_runs_its_script_with_the_program_beside_it() {
        let ctx = scratch("tree");
        tree_with_icon(&ctx);
        let folder = counter(&ctx).folder;
        let (entry, program) = (ctx.root.join("entry"), ctx.root.join("dukui-test"));
        std::fs::write(&entry, "#!/bin/sh\n").unwrap();
        std::fs::write(&program, "program").unwrap();
        let of = OfTheTree {
            folder: &folder,
            id: "org.example.notes",
            name: "Notes",
            icon: "accessories-calculator",
            actions: Declared::default(),
        };
        let file = bundle_of_the_tree(&ctx, of, &entry, &program).unwrap();
        assert_eq!(file, ctx.out.join("apps/org.example.notes-0.1.0.dkv"));
        let bundle = ctx.target.join("apps/dukui-test/bundle");
        dkv::signed::check_folder(&bundle).unwrap();
        assert_eq!(std::fs::read_to_string(bundle.join("bin/notes")).unwrap(), "#!/bin/sh\n");
        assert_eq!(std::fs::read_to_string(bundle.join("bin/dukui-test")).unwrap(), "program");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn an_icon_the_set_lacks_is_refused_with_where_the_set_is() {
        let ctx = scratch("icon");
        let app = counter(&ctx);
        let program = ctx.root.join("built");
        std::fs::write(&program, "program").unwrap();
        let said = stage(&ctx, &app, &program, &ctx.root.join("bundle")).unwrap_err().to_string();
        assert!(said.contains("accessories-calculator") && said.contains(ICONS), "{said}");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_bundle_packs_signed_into_out_apps() {
        let ctx = scratch("pack");
        tree_with_icon(&ctx);
        let app = counter(&ctx);
        let program = ctx.root.join("built");
        std::fs::write(&program, "program").unwrap();
        let file = pack(&ctx, &app, &program).unwrap();
        assert_eq!(file, ctx.out.join("apps/org.example.counter-0.2.0.dkv"));
        let bytes = std::fs::read(&file).unwrap();
        assert!(bytes.starts_with(b"PK"), "a .dkv file is a zip archive");
        let folder = ctx.target.join("apps/counter/bundle");
        assert!(folder.join(dkv::MANIFEST).is_file());
        dkv::signed::check_folder(&folder).unwrap();
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_script_installs_the_bundle_beside_it_and_runs_the_app() {
        let ctx = scratch("script");
        let app = counter(&ctx);
        let text = script(&app, Path::new("/x/org.example.counter-0.2.0.dkv"));
        assert_eq!(
            text,
            "here=$(dirname \"$0\")\nbundle install --yes \"$here/org.example.counter-0.2.0.dkv\" \
             || exit 1\nexec bundle run org.example.counter\n"
        );
        assert_eq!(console_command(), "desktop sh /volumes/*/dukui-run.sh");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }

    #[test]
    fn the_machine_is_an_installed_system_with_a_card_a_tablet_and_the_disk() {
        let said = run_arguments(Path::new("/out/apps/x.img"));
        let mut run = Args::new("run", said.clone());
        assert!(run.flag("--installed"), "a live system mounts no disk of the app's");
        assert!(run.take_passthrough().starts_with(&["-vga".to_string()]));
        run.finish().unwrap();
        assert!(said.windows(2).any(|pair| pair == ["-device", "virtio-tablet-pci,display=gpu0"]));
        assert!(said.contains(&"file=/out/apps/x.img,format=raw,if=none,id=app".to_string()));
        assert!(said.windows(2).any(|pair| pair == ["-device", "virtio-blk-pci,drive=app"]));
    }

    #[test]
    fn the_person_is_told_to_make_an_account_and_type_the_command_in_the_window() {
        let said = instructions();
        for part in ["window", "no account yet", "password, twice", &console_command()] {
            assert!(said.contains(part), "{part}: {said}");
        }
    }

    #[test]
    fn the_disk_is_a_fat32_volume_with_the_apps_files_in_it() {
        let ctx = scratch("disk");
        let from = ctx.root.join("files");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join(SCRIPT_NAME), "echo marker-of-the-script\n").unwrap();
        let disk = ctx.root.join("app.img");
        image::make_fat_disk(&disk, DISK_MIN_KIB, DISK_LABEL, &from, EPOCH).unwrap();
        let bytes = std::fs::read(&disk).unwrap();
        assert_eq!(bytes.len() as u64, DISK_MIN_KIB * 1024);
        // FAT32's boot sector names its type at 82 and the label at 71.
        assert_eq!(&bytes[82..90], b"FAT32   ");
        assert_eq!(&bytes[71..71 + DISK_LABEL.len()], DISK_LABEL.as_bytes());
        let marker = b"marker-of-the-script";
        assert!(bytes.windows(marker.len()).any(|window| window == marker));
        let again = ctx.root.join("again.img");
        image::make_fat_disk(&again, DISK_MIN_KIB, DISK_LABEL, &from, EPOCH).unwrap();
        assert_eq!(std::fs::read(&again).unwrap(), bytes, "the same files make the same disk");
        let _ = std::fs::remove_dir_all(&ctx.root);
    }
}
