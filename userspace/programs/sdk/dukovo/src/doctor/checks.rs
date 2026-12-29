// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `doctor` checks, a function for each row. Each looks at the
//! computer and at what was found of the SDK and the app, and says in a
//! [`Row`] how it stands and what to type if something is to be done.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use sdk_index::Number;

use crate::cc;
use crate::doctor::computer::{Computer, System};
use crate::machine::qemu;
use crate::say::{printable, size_in_words};

/// How a row stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing to do.
    Good,
    /// It is not there.
    Missing,
    /// It is there and too old.
    Old,
    /// It works, slowly.
    Slow,
    /// There is little of it left.
    Low,
    /// The key has no copy.
    NoCopy,
    /// It is good for a few more days.
    Ends,
    /// It is there and cannot be read.
    Broken,
    /// Nothing needs it.
    NotUsed,
}

impl State {
    /// The word the row begins with.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            State::Good => "good",
            State::Missing => "missing",
            State::Old => "old",
            State::Slow => "slow",
            State::Low => "low",
            State::NoCopy => "no copy",
            State::Ends => "ends",
            State::Broken => "broken",
            State::NotUsed => "not used",
        }
    }

    /// Whether the row asks nothing of the person.
    #[must_use]
    pub const fn is_fine(self) -> bool {
        matches!(self, State::Good | State::NotUsed)
    }
}

/// What to type to put a row right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// The line a person reads.
    pub shown: String,
    /// What `--fix` runs, if it can do it for them.
    pub run: Option<Vec<String>>,
}

impl Fix {
    /// A command of `words`, shown as it is run.
    fn of(words: &[&str]) -> Fix {
        Fix { shown: words.join(" "), run: Some(words.iter().map(ToString::to_string).collect()) }
    }

    /// A command only the person can run.
    fn by_hand(shown: impl Into<String>) -> Fix {
        Fix { shown: shown.into(), run: None }
    }
}

/// A line of the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// How it stands.
    pub state: State,
    /// What it is about.
    pub name: String,
    /// What was found.
    pub text: String,
    /// What to type, if there is something.
    pub fix: Option<Fix>,
}

fn row(state: State, name: &str, text: impl Into<String>, fix: Option<Fix>) -> Row {
    Row { state, name: name.to_string(), text: text.into(), fix }
}

/// What a computer installs programs with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manager {
    /// Debian, Ubuntu and their kin.
    Apt,
    /// Fedora and its kin.
    Dnf,
    /// Arch and its kin.
    Pacman,
    /// openSUSE and SUSE.
    Zypper,
    /// Homebrew, on macOS.
    Brew,
    /// Windows' own.
    Winget,
}

impl Manager {
    /// The one of `computer`, if it is one that is known.
    #[must_use]
    pub fn of(computer: &dyn Computer) -> Option<Manager> {
        match computer.system() {
            System::MacOs => return Some(Manager::Brew),
            System::Windows => return Some(Manager::Winget),
            System::Dukovo => return None,
            System::Linux => {}
        }
        // The distribution says what it is, and what it is like.
        let release = release(computer);
        let kin =
            format!("{} {}", release_field(&release, "ID"), release_field(&release, "ID_LIKE"));
        kin.split_whitespace().find_map(|id| match id {
            "debian" | "ubuntu" => Some(Manager::Apt),
            "fedora" | "rhel" | "centos" => Some(Manager::Dnf),
            "arch" => Some(Manager::Pacman),
            "suse" | "opensuse" => Some(Manager::Zypper),
            _ => None,
        })
    }

    /// The command that installs `packages`.
    fn install(self, packages: &[&str]) -> Fix {
        let before: &[&str] = match self {
            Manager::Apt => &["sudo", "apt", "install"],
            Manager::Dnf => &["sudo", "dnf", "install"],
            Manager::Pacman => &["sudo", "pacman", "-S"],
            Manager::Zypper => &["sudo", "zypper", "install"],
            Manager::Brew => &["brew", "install"],
            Manager::Winget => &["winget", "install"],
        };
        Fix::of(&[before, packages].concat())
    }

    /// The command that brings a newer `package`.
    fn upgrade(self, package: &str) -> Fix {
        let before: &[&str] = match self {
            Manager::Apt => &["sudo", "apt", "install", "--only-upgrade"],
            Manager::Dnf => &["sudo", "dnf", "upgrade"],
            Manager::Pacman => &["sudo", "pacman", "-Syu"],
            Manager::Zypper => &["sudo", "zypper", "update"],
            Manager::Brew => &["brew", "upgrade"],
            Manager::Winget => &["winget", "upgrade"],
        };
        Fix::of(&[before, &[package]].concat())
    }

    /// The packages of QEMU for x86-64 with its UEFI firmware, the one
    /// with the program first.
    const fn qemu(self) -> &'static [&'static str] {
        match self {
            Manager::Apt => &["qemu-system-x86", "ovmf"],
            Manager::Dnf => &["qemu-system-x86", "qemu-img", "edk2-ovmf"],
            Manager::Pacman => &["qemu-desktop", "edk2-ovmf"],
            Manager::Zypper => &["qemu-x86", "qemu-ovmf-x86_64"],
            Manager::Brew => &["qemu"],
            Manager::Winget => &["SoftwareFreedomConservancy.QEMU"],
        }
    }

    const fn clang(self) -> &'static str {
        match self {
            Manager::Brew => "llvm",
            Manager::Winget => "LLVM.LLVM",
            _ => "clang",
        }
    }

    const fn rustup(self) -> &'static str {
        match self {
            Manager::Winget => "Rustlang.Rustup",
            _ => "rustup",
        }
    }
}

/// The distribution's description of itself.
fn release(computer: &dyn Computer) -> String {
    computer.read("/etc/os-release").unwrap_or_default()
}

/// The value of `name` in an os-release file, without its quotes.
fn release_field<'a>(release: &'a str, name: &str) -> &'a str {
    release
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .map_or("", |value| value.trim().trim_matches(['"', '\'']))
}

/// What the computer is called: `Ubuntu 26.04`, `macOS 15.2`.
#[must_use]
pub fn system_name(computer: &dyn Computer) -> String {
    let first_line = |program: &str, arguments: &[&str]| {
        computer.run(program, arguments).map(|said| said.trim().to_string())
    };
    match computer.system() {
        System::Linux => {
            let release = release(computer);
            let name = release_field(&release, "NAME").trim_end_matches(" Linux");
            let version = release_field(&release, "VERSION_ID");
            match (name, version) {
                ("", _) => "Linux".to_string(),
                (name, "") => name.to_string(),
                (name, version) => format!("{name} {version}"),
            }
        }
        System::MacOs => match first_line("sw_vers", &["-productVersion"]) {
            Some(version) => format!("macOS {version}"),
            None => "macOS".to_string(),
        },
        System::Windows => first_line(
            "powershell",
            &["-NoProfile", "-Command", "(Get-CimInstance Win32_OperatingSystem).Caption"],
        )
        .map_or_else(
            || "Windows".to_string(),
            |caption| caption.trim_start_matches("Microsoft ").to_string(),
        ),
        System::Dukovo => "Dukovo".to_string(),
    }
}

/// The computer's memory in bytes, if it says.
#[must_use]
pub fn memory(computer: &dyn Computer) -> Option<u64> {
    let number = |said: String| said.trim().parse::<u64>().ok();
    match computer.system() {
        System::Linux => {
            let memory = computer.read("/proc/meminfo")?;
            let line = memory.lines().find_map(|line| line.strip_prefix("MemTotal:"))?;
            let kilobytes: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
            kilobytes.checked_mul(1024)
        }
        System::MacOs => computer.run("sysctl", &["-n", "hw.memsize"]).and_then(number),
        System::Windows => computer
            .run(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
                ],
            )
            .and_then(number),
        System::Dukovo => None,
    }
}

/// The bytes left to the person on the disk that holds `folder`, which is
/// there.
#[must_use]
pub fn free_room(computer: &dyn Computer, folder: &Path) -> Option<u64> {
    let folder = folder.to_str()?;
    if computer.system() == System::Windows {
        // A quote is doubled inside PowerShell's single quotes.
        let ask = format!(
            "[System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot('{}')).AvailableFreeSpace",
            folder.replace('\'', "''")
        );
        let said = computer.run("powershell", &["-NoProfile", "-Command", &ask])?;
        return said.trim().parse().ok();
    }
    let said = computer.run("df", &["-Pk", folder])?;
    let columns: Vec<&str> = said.lines().nth(1)?.split_whitespace().collect();
    // The device's name may hold spaces; the columns after it do not, and
    // the mount point may, so the count is read before the percentage.
    let percent = columns.iter().position(|column| column.ends_with('%'))?;
    let kilobytes: u64 = columns.get(percent.checked_sub(1)?)?.parse().ok()?;
    kilobytes.checked_mul(1024)
}

/// `bytes` as a person reads a size, or that there are none.
fn size(bytes: u64) -> String {
    if bytes == 0 { "nothing".to_string() } else { size_in_words(bytes) }
}

/// The folder Homebrew keeps rustup in without putting it on the path, if it
/// is there.
fn keg_of_rustup(computer: &dyn Computer) -> Option<&'static str> {
    if computer.system() != System::MacOs {
        return None;
    }
    ["/opt/homebrew/opt/rustup/bin", "/usr/local/opt/rustup/bin"]
        .into_iter()
        .find(|folder| computer.exists(&format!("{folder}/rustup")))
}

/// Rust: rustup, and the nightly `nightly` the SDK was built with, if the
/// SDK is there to say which.
#[must_use]
pub fn rust(computer: &dyn Computer, nightly: Option<&str>) -> Row {
    let name = "Rust";
    let Some(said) = computer.run("rustup", &["--version"]) else {
        if let Some(folder) = keg_of_rustup(computer) {
            let line = format!(
                "echo 'export PATH=\"{folder}:$PATH\"' >> ~/.zprofile, then open a new terminal"
            );
            let text = format!("rustup is in {folder}, which is not on PATH");
            return row(State::Missing, name, text, Some(Fix::by_hand(line)));
        }
        let fix = match Manager::of(computer) {
            // Fedora's package brings the program that installs rustup.
            Some(manager @ Manager::Dnf) => {
                let fix = manager.install(&[manager.rustup()]);
                Fix { shown: format!("{}, then rustup-init", fix.shown), run: fix.run }
            }
            Some(manager) => manager.install(&[manager.rustup()]),
            None => Fix::by_hand("see https://rustup.rs"),
        };
        return row(State::Missing, name, "rustup, which brings Rust's toolchains", Some(fix));
    };
    // `rustup 1.29.0 (...)`.
    let version = said.split_whitespace().nth(1).unwrap_or_default();
    let short = version.rsplit_once('.').map_or(version, |(short, _)| short);
    let rustup = format!("rustup {short}");
    let Some(nightly) = nightly else { return row(State::Good, name, rustup, None) };
    let installed = computer
        .run("rustup", &["toolchain", "list"])
        .is_some_and(|list| list.lines().any(|line| line.starts_with(&format!("{nightly}-"))));
    if installed {
        return row(State::Good, name, format!("{rustup}, {nightly} beside your own"), None);
    }
    let fix = Fix::of(&[
        "rustup",
        "toolchain",
        "install",
        nightly,
        "--profile",
        "minimal",
        "--component",
        "rust-src,clippy,rustfmt",
    ]);
    row(State::Missing, name, format!("{rustup}, without {nightly}"), Some(fix))
}

/// The SDK as it was found on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sdk {
    /// It is there, in the folder shown, built with this nightly.
    Here {
        /// Its folder, as a person writes it.
        folder: String,
        /// The Rust it was built with.
        rust: String,
    },
    /// It was never fetched.
    Missing,
    /// What is there cannot be read.
    Broken(String),
}

/// How an SDK stands beside those there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// There is a later release.
    Newer(Number),
    /// It is the newest release, and there is a beta of the next.
    Beta(Number),
    /// There is no later one.
    Newest,
}

impl News {
    /// How `number` stands beside those `offered`, oldest first, if any is.
    #[must_use]
    pub fn of(number: Number, offered: &[Number]) -> Option<News> {
        let last = *offered.last()?;
        let release = offered.iter().rfind(|offered| offered.beta.is_none());
        Some(match release {
            Some(release) if *release > number => News::Newer(*release),
            _ if last > number => News::Beta(last),
            _ => News::Newest,
        })
    }
}

/// The SDK `number`, with `news` of others when the index could be read.
#[must_use]
pub fn sdk(number: &str, found: &Sdk, news: Option<News>) -> Row {
    let name = format!("SDK {number}");
    let fetch = || Fix::of(&["dukovo", "sdk", "install", number]);
    match found {
        Sdk::Here { folder, .. } => {
            let text = match news {
                Some(News::Newer(newer)) => format!("{newer} is there: dukovo sdk use {newer}"),
                Some(News::Beta(beta)) => format!("newest. {beta} is there to try"),
                Some(News::Newest) => "newest".to_string(),
                None => format!("in {folder}"),
            };
            row(State::Good, &name, text, None)
        }
        Sdk::Missing => row(State::Missing, &name, "needed to build the app", Some(fetch())),
        Sdk::Broken(why) => row(State::Broken, &name, why.clone(), Some(fetch())),
    }
}

/// QEMU, which runs the test machine, and its firmware.
#[must_use]
pub fn qemu(computer: &dyn Computer) -> Row {
    let name = "QEMU";
    let manager = Manager::of(computer);
    let install = || {
        manager.map_or_else(
            || Fix::by_hand("install QEMU 8 or later with your system's package manager"),
            |manager| manager.install(manager.qemu()),
        )
    };
    let system = match computer.system() {
        System::Windows => "windows",
        System::MacOs => "macos",
        System::Linux => "linux",
        System::Dukovo => "radix",
    };
    let folders = qemu::search_folders(system, &|name| computer.variable(name).map(Into::into));
    let places = qemu::places(system, &folders);
    let run = |program: &Path| computer.run(program.to_str()?, &["--version"]);
    let bare = Path::new("qemu-system-x86_64");
    let found = run(bare)
        .map(|said| {
            // The one on the path, whose folder says where its firmware is.
            let there = |place: &&PathBuf| place.to_str().is_some_and(|p| computer.exists(p));
            (places.iter().find(there).map_or(bare, PathBuf::as_path), said)
        })
        .or_else(|| places.iter().find_map(|place| Some((place.as_path(), run(place)?))));
    let Some((program, said)) = found else {
        return row(State::Missing, name, "needed by `dukovo run`", Some(install()));
    };
    // `QEMU emulator version 9.2.0 (...)`.
    let version = said
        .split_once("version ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or_default();
    let major: u32 = version.split('.').next().and_then(|part| part.parse().ok()).unwrap_or(0);
    if major < qemu::OLDEST {
        let fix = manager.map_or_else(install, |manager| manager.upgrade(manager.qemu()[0]));
        let text = format!("QEMU {version}, and {} or later is needed", qemu::OLDEST);
        return row(State::Old, name, text, Some(fix));
    }
    let there = |path: &Path| path.to_str().is_some_and(|path| computer.exists(path));
    if qemu::firmware(system, program, &there).is_err() {
        let text = format!("QEMU {version}, without its UEFI firmware");
        return row(State::Missing, name, text, Some(install()));
    }
    row(State::Good, name, format!("QEMU {version}"), None)
}

/// What an Arm computer is told, which runs the test machine's x86-64 in
/// software.
fn arm_text(computer: &str) -> String {
    format!(
        "{computer} has an Arm chip and Dukovo runs on x86-64, so the test machine is about ten \
         times slower."
    )
}

/// The speed-up of the test machine: the processor's own virtualization.
#[must_use]
pub fn speed_up(computer: &dyn Computer) -> Row {
    if computer.arm() {
        let which = if computer.system() == System::MacOs { "This Mac" } else { "This computer" };
        return row(State::Slow, "Speed-up", arm_text(which), None);
    }
    match computer.system() {
        System::Linux | System::Dukovo => kvm(computer),
        System::Windows => whpx(computer),
        System::MacOs => hvf(computer),
    }
}

fn kvm(computer: &dyn Computer) -> Row {
    let name = "Speed-up (KVM)";
    match computer.open_device("/dev/kvm") {
        Ok(()) => row(State::Good, name, "KVM", None),
        Err(ErrorKind::PermissionDenied) => {
            let user = computer.variable("USER");
            let words = ["sudo", "usermod", "-aG", "kvm", user.as_deref().unwrap_or("$USER")];
            let fix = Fix {
                shown: format!("{}, then sign in again", words.join(" ")),
                // Without the name, only a shell can say who it is.
                run: user.as_ref().and_then(|_| Fix::of(&words).run),
            };
            row(State::Slow, name, "you may not use /dev/kvm", Some(fix))
        }
        Err(_) => row(
            State::Slow,
            name,
            "there is no /dev/kvm: virtualization is off in the firmware's settings, or this is \
             a virtual machine without it",
            None,
        ),
    }
}

fn whpx(computer: &dyn Computer) -> Row {
    let name = "Speed-up (WHPX)";
    let ask = "(Get-CimInstance Win32_OptionalFeature -Filter \
               \"Name='HypervisorPlatform'\").InstallState";
    let state = computer.run("powershell", &["-NoProfile", "-Command", ask]);
    // 1 is enabled.
    if state.is_some_and(|state| state.trim() == "1") {
        return row(State::Good, name, "the Windows Hypervisor Platform", None);
    }
    let fix = Fix::by_hand(
        "dism /online /enable-feature /featurename:HypervisorPlatform /all\n\
         as an administrator, then restart",
    );
    row(State::Slow, name, "the Windows Hypervisor Platform is off", Some(fix))
}

fn hvf(computer: &dyn Computer) -> Row {
    let name = "Speed-up (HVF)";
    let support = computer.run("sysctl", &["-n", "kern.hv_support"]);
    if support.is_some_and(|support| support.trim() == "1") {
        row(State::Good, name, "Apple's Hypervisor framework", None)
    } else {
        row(State::Slow, name, "this Mac does not offer its hypervisor", None)
    }
}

/// Less room than this is little: an SDK, a test machine and an app's
/// build take most of it.
const ROOM_LEAST: u64 = 5 << 30;

/// The room left, and what the SDK's folders take of it.
#[must_use]
pub fn room(free: Option<u64>, sdk: u64, machine: u64) -> Row {
    let used = format!("The SDK uses {},\nthe test machine {}", size(sdk), size(machine));
    let (state, text) = match free {
        Some(free) if free < ROOM_LEAST => (State::Low, format!("{} free. {used}", size(free))),
        Some(free) => (State::Good, format!("{} free. {used}", size(free))),
        None => (State::Good, used),
    };
    let fix = (state == State::Low).then(|| Fix::by_hand("dukovo sdk remove NUMBER"));
    row(state, "Room", text, fix)
}

/// Clang, which only an app with C code in it needs; `has_c` says whether
/// the app at hand has some.
#[must_use]
pub fn c_compiler(computer: &dyn Computer, has_c: bool) -> Row {
    let name = "C compiler";
    let version = |program: &Path| {
        let said = computer.run(program.to_str()?, &["-dumpversion"])?;
        cc::major(&said)
    };
    let other = computer.variable(cc::OTHER).map(Into::into);
    let old = match cc::search(other, &version) {
        Ok((_, version)) => {
            let text = format!("Clang {version}, for C code inside an app");
            return row(State::Good, name, text, None);
        }
        Err(old) => old,
    };
    let fix = Manager::of(computer).map(|manager| match (old, manager) {
        // Neither an upgrade of Apple's Clang nor one of Debian's brings a
        // newer major version: another package does.
        (Some(_), Manager::Apt) => manager.install(&[&format!("clang-{}", cc::OLDEST)]),
        (Some(_), Manager::Brew) | (None, _) => manager.install(&[manager.clang()]),
        (Some(_), _) => manager.upgrade(manager.clang()),
    });
    let found = old.map(|old| format!("Clang {old}, and {} or later is needed", cc::OLDEST));
    if has_c {
        let state = if old.is_some() { State::Old } else { State::Missing };
        let text = found.unwrap_or_else(|| "the app has C code in it".to_string());
        row(state, name, text, fix)
    } else {
        row(State::NotUsed, name, "only for C code inside an app", None)
    }
}

/// The developer's key, as the row shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeveloperKey {
    /// The start of its public half, such as `RWS4 kT9e 2Fqa`.
    pub shown: String,
    /// The day a copy of it was made, such as `December 20`.
    pub copied: Option<String>,
}

/// The developer's key and whether there is a copy of it.
#[must_use]
pub fn key(key: Option<&DeveloperKey>) -> Row {
    let Some(DeveloperKey { shown, copied }) = key else {
        return row(State::NotUsed, "Key", "none yet: the first `dukovo pack` makes one", None);
    };
    match copied {
        Some(day) => row(State::Good, shown, format!("copied on {day}"), None),
        None => row(
            State::NoCopy,
            shown,
            "signs what you publish. Without it nobody\ngets your updates.",
            Some(Fix::by_hand("dukovo key copy FILE")),
        ),
    }
}

/// An app published from here whose feed ends soon: on the day `ends`, or
/// before now if `is_over`. Its project is in `folder`.
#[must_use]
pub fn feed(app: &str, ends: &str, is_over: bool, folder: &str) -> Row {
    let text = if is_over {
        format!("computers take no update of it since {ends}")
    } else {
        format!("computers take no update of it after {ends}")
    };
    let fix = Fix::by_hand(format!("cd {folder}\ndukovo publish --renew"));
    row(State::Ends, &printable(app, NAME_MOST), text, Some(fix))
}

/// The longest name of an app that a row begins with.
const NAME_MOST: usize = 17;

/// The app's `bundle.toml`: what it asks for, or what is wrong with it.
#[must_use]
pub fn bundle(asks: &app_build::Result<Vec<String>>) -> Row {
    let name = "bundle.toml";
    match asks {
        Ok(asks) if asks.is_empty() => row(State::Good, name, "asks for nothing", None),
        Ok(asks) => row(State::Good, name, format!("asks for {}", asks.join(", ")), None),
        Err(why) => {
            // The words may be the file's own.
            let text = printable(&why.message, PROBLEM_MOST);
            let hint = why.hint.as_ref().map(|hint| Fix::by_hand(printable(hint, PROBLEM_MOST)));
            row(State::Broken, name, text, hint)
        }
    }
}

/// Longer than what is said of one thing wrong with `bundle.toml`.
const PROBLEM_MOST: usize = 1000;
