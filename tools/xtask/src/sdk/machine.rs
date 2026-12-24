// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob sdk --machine`: the disk of the SDK's test machine (ADR 1243), which
//! `dukovo machine start` starts in QEMU on a developer's computer.
//!
//! It is an installed system of this tree, as `ob image --installed` makes
//! one, that lets whoever holds the key of the developer's `dukovo` in: the
//! person `developer` is signed in at the screen with no password, and the
//! window server takes test input. No release may have any of that. So all
//! of it is here and nowhere else: [`stage`] puts it in, [`OURS`] names its
//! files, [`MARKER`] tells a running system that it is a test machine, and
//! the installer and the updater refuse a release that has the marker
//! (`system_release::list`). What each part is for is in ADR 1243.
//!
//! The disk is thin: 16 GiB to the machine, and as large on the
//! developer's computer as what is written to it. It is packed with the
//! SDK's other packages and held to [`PACKED_MOST`], which is what
//! [`LEFT_OUT`] is for.

mod picture;

use std::ffi::OsString;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use slots::about::About;
use slots::version::TEST_MACHINE as VERSION_END;
use system_release::list::TEST_MACHINE as MARKER;

use crate::account::{self, Account};
use crate::config::Profile;
use crate::image::{self, Kind, Overrides};
use crate::process::step;
use crate::rootfs::Owned;
use crate::{Context, Ctx, Error, Result, VERSION, licenses, userspace};

use super::{dev, number};

/// The package's name among the SDK's.
pub const PART: &str = "machine";

/// The disk's name in the package, which `dukovo` starts.
const DISK: &str = "disk.qcow2";

/// The size of the root's partition: with the EFI system partition's 512
/// MiB and the tables', it makes a disk of 16 GiB.
pub const ROOT_BYTES: u64 = (16 << 30) - (516 << 20);

/// The most the packed disk may take: a developer fetches it.
const PACKED_MOST: u64 = 450 << 20;

/// The person the machine belongs to. `machine-ready`, `machine-awake` and
/// `dukovo` name them too.
pub const DEVELOPER: &str = "developer";
const FULL_NAME: &str = "Developer";

/// The programs built for the image, in `/system/commands`: the window
/// server with test input in place of the release's, the driver that uses
/// it (ADR 1039), and the machine's own.
const PROGRAMS: [&str; 3] = ["windowd", "dukui-driver", "test-machine"];

/// The names the machine's own program is also run by.
const COMMANDS: [&str; 2] = ["machine-ready", "machine-awake"];

/// The machine's own service file, from the repository's top, and where the
/// system reads it.
const SERVICE: &str = "userspace/programs/sdk/test-machine/service.toml";
const SERVICE_AT: &str = "resources/default-settings/spark/services/test-machine.toml";

/// The wallpaper's name in desktop.json(5), and its place among the
/// desktop's own pictures, where desktopd(8) finds it by the name.
const WALLPAPER: &str = "test-machine";
const WALLPAPER_AT: &str = "resources/wallpapers/test-machine.svg";

/// Every file of the system that this image alone has, by its path below
/// `/system`. The window server with test input is not among them, as every
/// system has a file of that name.
pub const OURS: [&str; 7] = [
    MARKER,
    SERVICE_AT,
    WALLPAPER_AT,
    "commands/test-machine",
    "commands/machine-ready",
    "commands/machine-awake",
    "commands/dukui-driver",
];

/// What the image leaves out of a release's system, by its path below
/// `/system`, and why. A path that is not there fails the build, so that
/// the list names nothing that went.
const LEFT_OUT: [(&str, &str); 13] = [
    ("tests", "the programs and data of the tree's own boot tests"),
    ("commands/dukovo-install", "the machine is not installed anywhere"),
    ("resources/man/man8/dukovo-install.8", "its page"),
    ("commands/ipmitool", "a virtual machine has no management controller"),
    ("resources/man/man1/ipmitool.1", "its page"),
    ("commands/iperf3", "it measures networks, and the machine's is QEMU's own"),
    ("resources/man/man1/iperf3.1", "its page"),
    ("commands/mtr", "it traces routes, which end at QEMU"),
    ("commands/mtr-packet", "a part of mtr"),
    ("resources/man/man8/mtr.8", "its page"),
    ("resources/man/man8/mtr-packet.8", "its page"),
    ("commands/tcpdump", "QEMU writes the machine's packets to a file on the host"),
    ("resources/man/man1/tcpdump.1", "its page"),
];

/// The services a release starts and the machine does not, and why. A
/// machine taken up from its snapshot finds that days have passed, and
/// starts whatever fell due meanwhile at that moment, when a developer
/// waits for it; the rest of its services take a jump of the clock well
/// (ADR 1243 has the list).
const OFF: [(&str, &str); 10] = [
    ("admind", "nobody opens its web console, which would let developer in with no password"),
    ("dukovo-canary-report", "it falls due each hour, and the machine is no canary"),
    ("dukovo-check", "it falls due each day, and finds faults that are meant"),
    ("logturn", "it falls due each hour, and the logs go with the machine"),
    ("metricsd", "it tells when a disk will be full from readings that a jump puts days apart"),
    ("serial-console", "`dukovo` keeps what the serial port says as the machine's log"),
    ("snap", "it falls due each day, and `dukovo machine reset` is the machine's way back"),
    ("timed", "machine-awake sets the clock, and its exchange with a server would be cut off"),
    ("updated", "a newer SDK has a newer machine"),
    ("website-count", "it falls due each day, and the machine serves nobody"),
];

/// The files of the machine's settings, by their paths below
/// `/system/settings`. A `settings.d` file changes the service of its name
/// and leaves the system's own file as it is.
fn settings() -> Vec<(String, String)> {
    let service = |name: &str, text: String| {
        (format!("spark/services/settings.d/{name}.toml"), format!("# {ABOUT}\n{text}"))
    };
    let mut files: Vec<(String, String)> = OFF
        .iter()
        .map(|(name, why)| service(name, format!("# Off: {why}.\nenabled = false\n")))
        .collect();
    files.extend([
        // As the installer sets up the edition for a desktop.
        service("sessiond", "enabled = true\n".into()),
        service("consoled", "arguments = [\"--graphical\", \"7\"]\n".into()),
        // test-machine puts the developer's key in place first, and who
        // asks before that would be refused.
        service(
            "sshd",
            "service_version = 2\nenabled = true\nwants = [\"test-machine\"]\n".into(),
        ),
        (
            "ssh/sshd_config".into(),
            format!("# {ABOUT}\n# Keys alone sign anybody in, as with nothing said.\nAllowUsers {DEVELOPER}\n"),
        ),
        (
            "session.toml".into(),
            format!(
                "# {ABOUT}\n# The screen never goes dark and the machine never sleeps: the clock\n\
                 # jumps when it is taken up, and nobody touches it while tests run.\n\
                 screen-off = 0\nscreen-off-on-battery = 0\nsign-in-screen-off = 0\n\
                 sleep = 0\nsleep-on-battery = 0\n"
            ),
        ),
        // JSON has no comments. The session never locks by itself.
        (
            "windowd.json".into(),
            "{\n  \"session\": { \"lock_after\": 0, \"lock_on_lid\": false }\n}\n".into(),
        ),
        // Stretched, as any other fit cuts the line at the top off, or moves
        // it, once the window has another shape than the drawing.
        (
            "desktop.json".into(),
            format!(
                "{{\n  \"wallpaper\": {{ \"picture\": \"{WALLPAPER}\", \"fit\": \"stretch\" }}\n}}\n"
            ),
        ),
        (
            "report.toml".into(),
            format!(
                "# {ABOUT}\n# A problem report stays on the machine: nothing answers here.\n\
                 server = \"https://localhost\"\nprofiles = false\n"
            ),
        ),
    ]);
    files
}

/// What each of the settings' files starts with.
const ABOUT: &str = "The SDK's test machine (ADR 1243).";

/// Makes the package of the image: the packed file of what [`make`] makes,
/// beside its folder.
///
/// # Errors
///
/// If the system does not build, or the packed disk is larger than
/// [`PACKED_MOST`].
pub fn package(ctx: &Ctx) -> Result<()> {
    let disk = make(ctx, Profile::Release)?;
    super::pack(ctx, PART)?;
    let (made, packed) = (size(&disk)?, size(&super::archive(ctx, PART))?);
    step(&format!(
        "The test machine's disk is {} MiB, and {} MiB packed, of {} MiB at most",
        made.div_ceil(1 << 20),
        packed.div_ceil(1 << 20),
        PACKED_MOST >> 20
    ));
    fits(packed)
}

/// Makes the package's folder, `out/sdk/<number>/machine`, with the image of
/// a system built with `profile`, and gives the image.
///
/// # Errors
///
/// If the system does not build, or a file cannot be written.
pub fn make(ctx: &Ctx, profile: Profile) -> Result<PathBuf> {
    let folder = folder(ctx);
    image::fresh_dir(&folder)?;
    // A virtual machine's processor has the microcode of the host's.
    let overrides = Overrides { microcode: Some(String::new()), ..Overrides::default() };
    let raw = image::build_release(ctx, profile, Kind::Machine, &overrides)?;
    // The package goes with the licenses of what is on the disk, which are
    // on its boot partition.
    let licenses = ctx.out.join(image::STAGING).join(licenses::DIR);
    image::copy_tree(&licenses, &folder.join("licenses"))?;
    let disk = folder.join(DISK);
    step(&format!("Writing the test machine's disk {}", ctx.display(&disk)));
    // Not compressed: the packed file is, and QEMU reads a plain disk
    // faster.
    let mut convert: Vec<OsString> =
        ["convert", "-q", "-f", "raw", "-O", "qcow2"].map(Into::into).into();
    convert.extend([raw.clone().into(), disk.clone().into()]);
    let converted = image::qemu_img(&convert, &disk);
    std::fs::remove_file(&raw).context(|| format!("removing {}", raw.display()))?;
    converted?;
    dev::ours(ctx, &folder)?;
    Ok(disk)
}

/// The folder of the package.
fn folder(ctx: &Ctx) -> PathBuf {
    super::folder(ctx).join(PART)
}

fn size(path: &Path) -> Result<u64> {
    Ok(std::fs::metadata(path).context(|| format!("reading {}", path.display()))?.len())
}

/// Refuses a packed disk of `packed` bytes that is more than a developer
/// is asked to fetch.
fn fits(packed: u64) -> Result<()> {
    if packed <= PACKED_MOST {
        return Ok(());
    }
    Err(Error::new(format!(
        "the test machine's packed disk is {} MiB, more than the {} MiB it is held to (ADR 1243)",
        packed.div_ceil(1 << 20),
        PACKED_MOST >> 20
    ))
    .hint("LEFT_OUT in tools/xtask/src/sdk/machine.rs names what the image goes without"))
}

/// Makes the root staged in `staging`, whose system slot is in `system`,
/// the test machine's. Gives the home of `developer`, which must be the
/// account's.
///
/// # Errors
///
/// If something of [`LEFT_OUT`] is not in the system, a program does not
/// build, or a file cannot be written.
pub fn stage(ctx: &Ctx, staging: &Path, system: &Path) -> Result<Owned> {
    leave_out(system)?;
    add_programs(ctx, system)?;
    let put = |path: &str, bytes: &[u8]| write(ctx, &system.join(path), bytes, 0o644);
    let version = version();
    put(MARKER, format!("The test machine of Dukovo's SDK {}, {version}.\n", number()).as_bytes())?;
    let service = ctx.root.join(SERVICE);
    put(SERVICE_AT, &std::fs::read(&service).context(|| format!("reading {SERVICE}"))?)?;
    put(WALLPAPER_AT, wallpaper(ctx)?.as_bytes())?;
    let settings_dir = staging.join("@settings");
    for (path, text) in settings() {
        write(ctx, &settings_dir.join(path), text.as_bytes(), 0o644)?;
    }
    let owned = add_developer(ctx, staging, system)?;
    name(ctx, system, &version)?;
    Ok(owned)
}

/// The machine's wallpaper, an SVG drawing with the line of this SDK's
/// machine along its top.
///
/// # Errors
///
/// If the drawing or its font cannot be read.
pub fn wallpaper(ctx: &Ctx) -> Result<String> {
    picture::draw(ctx, &picture::line(&number()))
}

/// Takes [`LEFT_OUT`] out of `system`.
fn leave_out(system: &Path) -> Result<()> {
    for (path, _) in LEFT_OUT {
        let full = system.join(path);
        let gone = if full.is_dir() {
            std::fs::remove_dir_all(&full)
        } else {
            std::fs::remove_file(&full)
        };
        gone.context(|| format!("leaving {path} out of the test machine"))?;
    }
    Ok(())
}

/// Builds [`PROGRAMS`] and puts them in `system`, with [`COMMANDS`] beside
/// them.
fn add_programs(ctx: &Ctx, system: &Path) -> Result<()> {
    step("Building the test machine's programs");
    let built = userspace::with_test_input(ctx, &PROGRAMS)?;
    let commands = system.join("commands");
    for program in PROGRAMS {
        let from = built.join(program);
        let bytes = std::fs::read(&from).context(|| format!("reading {}", from.display()))?;
        write(ctx, &commands.join(program), &bytes, 0o755)?;
    }
    for command in COMMANDS {
        symlink("test-machine", commands.join(command)).context(|| format!("linking {command}"))?;
    }
    Ok(())
}

/// Makes the account and the home of `developer`: an administrator whose
/// password is empty and who elevates without typing it. SSH takes keys
/// alone, and test-machine writes the developer's into the empty file.
fn add_developer(ctx: &Ctx, staging: &Path, system: &Path) -> Result<Owned> {
    let settings = staging.join("@settings");
    let account =
        Account { name: DEVELOPER.into(), full_name: FULL_NAME.into(), hash: String::new() };
    let (owner, group) = account::add(system, &settings, &staging.join("@state"), &account)?;
    let file = settings.join("group");
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    let mut groups = accounts::groups(&text);
    accounts::set_without_password(&mut groups, DEVELOPER, true).map_err(Error::new)?;
    write(ctx, &file, groups.text().as_bytes(), 0o644)?;

    let home = staging.join("@users").join(DEVELOPER);
    let folders = accounts::HOME_FOLDERS.map(|name| (name, 0o755));
    for (name, mode) in [("", 0o700), (".ssh", 0o700)].into_iter().chain(folders) {
        let folder = home.join(name);
        crate::process::create_dir(&folder)?;
        image::set_mode(&folder, mode)?;
    }
    write(ctx, &home.join(".ssh/authorized_keys"), b"", 0o600)?;
    Ok(Owned { path: Path::new("@users").join(DEVELOPER), owner, group })
}

/// The version of the machine's system. Its slot says it, and so does the
/// startup image on its EFI system partition ([`image::ImageSpec`]).
#[must_use]
pub fn version() -> String {
    format!("{VERSION}{VERSION_END}")
}

/// Gives the slot staged in `system` the version `version`, in every place
/// a slot says it. The startup images name the slot's other files as they
/// are, so this is the last change.
fn name(ctx: &Ctx, system: &Path, version: &str) -> Result<()> {
    let about = About { version: version.into(), flags: String::new() };
    write(ctx, &system.join(slots::about::PATH), &about.encode(), 0o644)?;
    let release = userspace::OS_RELEASE.strip_prefix("system/").unwrap_or(userspace::OS_RELEASE);
    let text = userspace::os_release_text(version);
    write(ctx, &system.join(release), text.as_bytes(), 0o644)?;
    image::restage_startup(ctx, system, version, "")
}

/// Writes `bytes` to `path` with the mode `mode`, dated as the image's other
/// files are, and makes the folders it is in that are not there.
fn write(ctx: &Ctx, path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let missing: Vec<&Path> =
        path.ancestors().skip(1).take_while(|folder| !folder.exists()).collect();
    for folder in missing.into_iter().rev() {
        crate::process::create_dir(folder)?;
        image::set_mode(folder, 0o755)?;
    }
    image::write_dated(path, bytes, mode, image::image_time(ctx))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use manifest::service::{self, Override, Service};
    use settings_file::desktop::{Desktop, Fit, Picture, Whose};

    use super::*;

    /// A folder of a test's own.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-machine-{name}-{}", std::process::id()));
        // A run that was stopped may have left it.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The release's service `name`, with the change the machine makes to it.
    fn both(ctx: &Ctx, name: &str) -> (Service, Service) {
        let file = ctx.root.join(userspace::DEFAULTS).join(format!("spark/services/{name}.toml"));
        let release = std::fs::read_to_string(file).unwrap();
        let change = format!("spark/services/settings.d/{name}.toml");
        let (_, change) = settings().into_iter().find(|(path, _)| *path == change).unwrap();
        let change = Override::from_toml(&change).unwrap();
        let ours = service::from_toml_over(&release, Some(&change)).unwrap();
        (service::from_toml(&release).unwrap(), ours)
    }

    #[test]
    fn what_falls_due_at_a_jump_of_the_clock_is_off() {
        let ctx = Ctx::load(false).unwrap();
        for (name, _) in OFF {
            let (release, ours) = both(&ctx, name);
            assert!(release.enabled, "{name} is off in a release already");
            assert!(!ours.enabled, "{name}");
        }
    }

    #[test]
    fn the_desktop_starts_and_sshd_waits_for_the_key() {
        let ctx = Ctx::load(false).unwrap();
        let (_, sessiond) = both(&ctx, "sessiond");
        assert!(sessiond.enabled);
        let (_, consoled) = both(&ctx, "consoled");
        assert_eq!(consoled.arguments, ["--graphical", "7"]);
        let (_, sshd) = both(&ctx, "sshd");
        assert!(sshd.enabled);
        assert_eq!(sshd.wants, ["test-machine"]);
        assert!(
            service::from_toml(&std::fs::read_to_string(ctx.root.join(SERVICE)).unwrap()).is_ok()
        );
    }

    #[test]
    fn the_settings_that_are_json_or_toml_read_as_such() {
        for (path, text) in settings() {
            match path.rsplit_once('.').map(|(_, form)| form) {
                Some("json") => drop(serde_json::from_str::<serde_json::Value>(&text).unwrap()),
                Some("toml") => drop(text.parse::<toml::Table>().unwrap()),
                _ => assert_eq!(path, "ssh/sshd_config"),
            }
        }
    }

    #[test]
    fn the_desktop_shows_the_machines_own_picture_whole() {
        let (_, text) = settings().into_iter().find(|(path, _)| path == "desktop.json").unwrap();
        let mut desktop = Desktop::default();
        assert_eq!(desktop.lay("desktop.json", &text, Whose::System), Vec::<String>::new());
        assert_eq!(desktop.wallpaper.picture, Picture::Named(WALLPAPER.into()));
        assert_eq!(desktop.wallpaper.fit, Fit::Stretch, "the line stays at the top");
        // desktopd looks for a named picture there.
        let folder = userspace::WALLPAPERS_DIR.strip_prefix("system/").unwrap();
        assert_eq!(WALLPAPER_AT, format!("{folder}/{WALLPAPER}.svg"));
    }

    #[test]
    fn a_release_has_nothing_of_the_machine() {
        let ctx = Ctx::load(false).unwrap();
        let archive = userspace::STD_ARCHIVE.iter().chain(userspace::STD_LINKS);
        let commands: Vec<&str> = archive.map(|(path, _)| *path).collect();
        for path in OURS {
            assert!(!commands.contains(&format!("system/{path}").as_str()), "{path}");
        }
        let defaults = ctx.root.join(userspace::DEFAULTS);
        assert!(!defaults.join("spark/services/test-machine.toml").exists());
        let pictures = ctx.root.join(userspace::WALLPAPERS);
        assert!(!pictures.join(format!("{WALLPAPER}.svg")).exists());
        let people = std::fs::read_to_string(defaults.join("passwd")).unwrap();
        assert!(accounts::users(&people).entries().all(|user| user.name != DEVELOPER));
        assert!(!slots::version::is_test_machine(VERSION));
    }

    #[test]
    fn what_is_left_out_is_in_a_release() {
        let ctx = Ctx::load(false).unwrap();
        let mut held: Vec<String> =
            userspace::STD_ARCHIVE.iter().map(|(path, _)| (*path).to_string()).collect();
        for (recipe, _) in crate::ports::recipes(&ctx).unwrap() {
            held.extend(recipe.image);
        }
        for (path, _) in LEFT_OUT {
            let page = path.strip_prefix("resources/man/").and_then(|page| page.split_once('/'));
            let ours = page.is_some_and(|(_, page)| {
                ctx.root.join("docs/man").join(format!("{page}.scd")).exists()
            });
            let found = ours
                || held.iter().any(|file| {
                    file.strip_prefix("system/")
                        .is_some_and(|file| Path::new(file).starts_with(path))
                });
            assert!(found, "{path} is in no release");
        }
    }

    #[test]
    fn leaving_out_what_is_not_there_fails() {
        let dir = scratch("left-out");
        let why = leave_out(&dir).unwrap_err().to_string();
        assert!(why.contains("leaving tests out of the test machine"), "{why}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_developer_is_an_administrator_whom_only_a_key_lets_in_from_afar() {
        let ctx = Ctx::load(false).unwrap();
        let dir = scratch("developer");
        let system = dir.join("@system.a");
        let defaults = userspace::DEFAULTS_DIR.strip_prefix("system/").unwrap();
        for file in ["passwd", "group"] {
            let from = ctx.root.join(userspace::DEFAULTS).join(file);
            crate::process::copy(&from, &system.join(defaults).join(file)).unwrap();
        }
        for subvolume in ["@settings", "@state"] {
            std::fs::create_dir(dir.join(subvolume)).unwrap();
        }
        let owned = add_developer(&ctx, &dir, &system).unwrap();
        assert_eq!(owned.path, Path::new("@users/developer"));

        let read = |path: &str| std::fs::read_to_string(dir.join(path)).unwrap();
        let users = accounts::users(&read("@settings/passwd"));
        let user = users.entries().find(|user| user.name == DEVELOPER).unwrap();
        assert_eq!((user.uid, user.gid), (owned.owner, owned.group));
        let groups = accounts::groups(&read("@settings/group"));
        for group in [accounts::ADMINS, accounts::WITHOUT_PASSWORD] {
            let group = groups.entries().find(|found| found.name == group).unwrap();
            assert_eq!(group.members, [DEVELOPER], "{}", group.name);
        }
        let mode = |path: &str| dir.join(path).metadata().unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("@users/developer"), 0o700);
        assert_eq!(mode("@users/developer/.ssh"), 0o700);
        // authd takes no key from a file that others may write.
        assert_eq!(mode("@users/developer/.ssh/authorized_keys"), 0o600);
        assert_eq!(read("@users/developer/.ssh/authorized_keys"), "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_packed_disk_that_is_too_large_is_refused() {
        assert!(fits(PACKED_MOST).is_ok());
        let why = fits(PACKED_MOST + 1).unwrap_err().to_string();
        assert!(why.contains("451 MiB, more than the 450 MiB"), "{why}");
    }
}
