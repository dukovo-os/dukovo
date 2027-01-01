// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What belongs to the computer and not to the person: where the programs
//! that say and set it are, and how one is run, as the person or through
//! elevate(8) as an administrator, whom the system asks for their password
//! at its own prompt.
//!
//! Both calls wait for the program and are not for the thread that draws.
//! A program's words are passed as a list, never through a shell. When a
//! change does not take, the page says the program's own last line.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use dukui::prelude::Secret;
use dukui::{Text, t};
use file_kit::drives::{Room, Source};
use file_kit::household;
use file_kit::network::Network;
use settings_file::desktop::AreaIcon;
use settings_file::region::formats_of_session;
use settings_file::went_out;

use crate::start::Starter;

/// The most bytes of a program's answer that are read. The longest is the
/// list of the installed apps, with half a kilobyte for each.
const HEARD_MOST: u64 = 1024 * 1024;

/// The most characters of why something was not done, as shown.
const WHY_MOST: usize = 300;

/// What elevate(8) ends with when the person closes its prompt.
const CLOSED: &str = "no password was typed";

/// The most network cards, sound outputs and power supplies that are looked
/// through: more than any machine has.
const DEVICES_MOST: usize = 64;

/// The most bytes of a file of a network card that are read: each is a word
/// or a number.
const WORD_MOST: u64 = 256;

/// Where the programs and the kernel's files of the computer are.
#[derive(Clone, Debug)]
pub struct Computer {
    /// The computer's name, as gethostname(2) gives it.
    pub host: Option<String>,
    /// The system's os-release file.
    pub release: PathBuf,
    /// The firmware's name of the computer's model.
    pub model: PathBuf,
    /// updated(8)'s list of the updates that wait.
    pub updates: PathBuf,
    /// The folder where diskhealth(8) writes what each disk says.
    pub disk_health: PathBuf,
    /// What dukovo-check(8) found last, which administrators can read.
    pub checked: PathBuf,
    /// Where the services keep how often they went to the internet: for the
    /// time, for updates, for apps, and for the apps that this person alone
    /// has.
    pub went_out: [PathBuf; 4],
    /// bundle(1).
    pub bundle: PathBuf,
    /// actions(1).
    pub actions: PathBuf,
    /// The pages of Help.
    pub help: PathBuf,
    /// elevate(8).
    pub elevate: PathBuf,
    /// session(1).
    pub session: PathBuf,
    /// timedatectl(1).
    pub timedatectl: PathBuf,
    /// The file with the process number of timed(8), while that runs.
    pub timed: PathBuf,
    /// session.toml(5), which has what the computer does when nobody uses it.
    pub session_settings: PathBuf,
    /// hardware(8).
    pub hardware: PathBuf,
    /// brightness(1).
    pub brightness: PathBuf,
    /// The kernel's folder of the backlights.
    pub backlight: PathBuf,
    /// The kernel's folder of the power supplies.
    pub power_supply: PathBuf,
    /// The kernel's list of the input devices.
    pub inputs: PathBuf,
    /// The kernel's folder of the network cards.
    pub cards: PathBuf,
    /// The folder of the sound outputs.
    pub outputs: PathBuf,
    /// The time zone database.
    pub zoneinfo: PathBuf,
    /// The link to the computer's time zone.
    pub localtime: PathBuf,
    /// The locale whose formats the session has, if it names one.
    pub formats: Option<String>,
    /// The keyboard's setting, keymap(1)'s.
    pub keyboard: PathBuf,
    /// The screen reader's reader.toml(5).
    pub reader_settings: PathBuf,
    /// The system's pictures for the wallpaper.
    pub wallpapers: PathBuf,
    /// sessiond(8)'s socket, which says and takes the power mode.
    pub sessiond: PathBuf,
    /// notifyd(8)'s socket.
    pub notifyd: PathBuf,
    /// terminal(1).
    pub terminal: PathBuf,
    /// The window server's socket.
    pub window_server: PathBuf,
    /// How long the window server has to answer.
    pub window_server_patience: Duration,
    /// What is known of the drives.
    pub drives: Source,
    /// The socket of authd(8), which ejects them.
    pub authd: PathBuf,
    /// The socket of the person's docd(8), which has the Trash.
    pub docd: PathBuf,
    /// The socket of the person's findd(8), which keeps the index of files.
    pub findd: PathBuf,
    /// The snap.toml(5) of the system.
    pub snap: PathBuf,
    /// share(1).
    pub share: PathBuf,
    /// The accounts, and what is shared with whom.
    pub household: household::Files,
    /// The places on other computers.
    pub network: Network,
    /// Who starts the programs that a page starts.
    pub starter: Starter,
}

impl Computer {
    /// Those of the system, and of the person whose home folder is `home`.
    #[must_use]
    pub fn of_the_system(home: &Path) -> Computer {
        let person = sysapi::process::uid();
        let own = sysapi::system::host_name().unwrap_or_default();
        Computer {
            bundle: "/system/commands/bundle".into(),
            actions: "/system/commands/actions".into(),
            help: "/system/resources/help/pages.help".into(),
            elevate: "/system/commands/elevate".into(),
            session: "/system/commands/session".into(),
            timedatectl: "/system/commands/timedatectl".into(),
            timed: "/system/live/timed/pid".into(),
            session_settings: "/system/settings/session.toml".into(),
            hardware: "/system/commands/hardware".into(),
            brightness: "/system/commands/brightness".into(),
            backlight: "/kernel/class/backlight".into(),
            power_supply: "/kernel/class/power_supply".into(),
            inputs: "/kernel/class/input/state".into(),
            cards: "/kernel/class/net".into(),
            outputs: "/devices/audio".into(),
            zoneinfo: "/system/resources/zoneinfo".into(),
            localtime: "/system/settings/localtime".into(),
            formats: formats_of_session(&|name| std::env::var(name).ok()),
            keyboard: keymap::SETTING.into(),
            reader_settings: "/system/state/reader/reader.toml".into(),
            wallpapers: "/system/resources/wallpapers".into(),
            sessiond: "/system/live/sessiond/socket".into(),
            notifyd: notifications::SOCKET.into(),
            terminal: "/system/commands/terminal".into(),
            window_server: window_server_socket(),
            window_server_patience: Duration::from_secs(2),
            drives: Source::of_the_system(person),
            authd: accounts::SOCKET.into(),
            docd: file_work::allow::socket(person).into(),
            findd: finding::client::socket(person),
            snap: file_versions::SETTINGS.into(),
            share: "/system/commands/share".into(),
            household: household::Files::of(person),
            network: Network::of(person, &home.to_string_lossy(), &own),
            starter: Starter::of_this_process(Path::new(accounts::SOCKET)),
            host: sysapi::system::host_name().ok(),
            release: "/system/libraries/os-release".into(),
            model: "/kernel/class/dmi/id/product_name".into(),
            updates: "/system/state/sysupdate/updates-told".into(),
            disk_health: "/system/live/diskhealth".into(),
            checked: "/system/state/dukovo-check/last.json".into(),
            went_out: [
                went_out::TIME.into(),
                went_out::UPDATES.into(),
                went_out::APPS.into(),
                went_out::apps_of(sysapi::process::uid()),
            ],
        }
    }

    /// Ones that all lie below `folder`, for a test.
    #[must_use]
    pub fn below(folder: &Path) -> Computer {
        let at = |name: &str| folder.join("machine").join(name);
        Computer {
            bundle: at("bundle"),
            actions: at("actions"),
            help: at("pages.help"),
            elevate: at("elevate"),
            session: at("session"),
            timedatectl: at("timedatectl"),
            timed: at("timed"),
            session_settings: at("session.toml"),
            hardware: at("hardware"),
            brightness: at("brightness"),
            backlight: at("backlight"),
            power_supply: at("power_supply"),
            inputs: at("inputs"),
            cards: at("cards"),
            outputs: at("outputs"),
            zoneinfo: at("zoneinfo"),
            localtime: at("localtime"),
            formats: None,
            keyboard: at("keyboard"),
            reader_settings: at("reader.toml"),
            wallpapers: at("wallpapers"),
            sessiond: at("sessiond.sock"),
            notifyd: at("notifyd.sock"),
            terminal: at("terminal"),
            window_server: at("wayland.sock"),
            // A computer that runs many tests at once is slow at times.
            window_server_patience: Duration::from_mins(1),
            // The room is always the same, for pictures of the window, but
            // on a drive that has a file "free", which says how much it is.
            drives: Source {
                list: at("drives.json"),
                room: |path| {
                    let said = std::fs::read_to_string(path.join("free")).ok();
                    let (free, total) = if let Some(free) = said.and_then(|it| it.parse().ok()) {
                        (free, 59_600_000_000)
                    } else if path == Path::new("/") {
                        (198_000_000_000, 476_000_000_000)
                    } else {
                        (1_100_000_000, 59_600_000_000)
                    };
                    Some(Room { free, total })
                },
                ..Source::of_the_system(sysapi::process::uid())
            },
            authd: at("authd"),
            docd: at("docd"),
            findd: at("findd"),
            snap: at("snap.toml"),
            share: at("share"),
            household: household::Files {
                passwd: at("passwd"),
                group: at("group"),
                shared: at("shared.json"),
                served: at("shares.toml"),
            },
            network: Network::in_folder(&folder.join("machine")),
            starter: Starter::default(),
            host: Some("alex-laptop".to_owned()),
            release: at("os-release"),
            model: at("product_name"),
            updates: at("updates-told"),
            disk_health: at("diskhealth"),
            checked: at("last.json"),
            went_out: ["time", "updates", "apps", "own"].map(|of| at(&format!("went-out-{of}"))),
        }
    }
}

/// Where the session's window server listens: `WAYLAND_DISPLAY`, in
/// `XDG_RUNTIME_DIR` unless it is a whole path, as every Wayland program
/// finds it.
fn window_server_socket() -> PathBuf {
    let name = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    let folder = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    Path::new(&folder).join(name)
}

impl Computer {
    /// The icons that the notification area has on this machine, in the
    /// order it shows them: those of what desktopd(8) finds in these files.
    #[must_use]
    pub fn area_icons(&self) -> Vec<AreaIcon> {
        let there = |icon: &AreaIcon| match icon {
            AreaIcon::Network => has_cable_card(&self.cards),
            AreaIcon::Volume => has_output(&self.outputs),
            AreaIcon::Battery => has_battery(&self.power_supply),
        };
        AreaIcon::WORDS.iter().map(|(_, icon)| *icon).filter(there).collect()
    }

    /// Whether the person `uid` is an administrator of this computer, by the
    /// accounts, which are two short files.
    #[must_use]
    pub fn is_administrator(&self, uid: u32) -> bool {
        let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
        let users = accounts::users(&read(&self.household.passwd));
        let person = users.entries().find(|user| user.uid == uid);
        person.is_some_and(|person| {
            accounts::is_admin(person, &accounts::groups(&read(&self.household.group)))
        })
    }
}

/// Whether one of the network cards in `folder` takes a cable.
fn has_cable_card(folder: &Path) -> bool {
    let cable = |card: &Path| {
        let says = |name: &str| {
            let mut said = String::new();
            let file = std::fs::File::open(card.join(name));
            let read = file.and_then(|file| file.take(WORD_MOST).read_to_string(&mut said));
            read.map_or_else(|_| String::new(), |_| said.trim().to_owned())
        };
        // 772 is the loopback, and a tunnel is no cable.
        says("type") != "772"
            && !says("link").starts_with("tunnel")
            && says("ifindex").parse::<u32>().is_ok()
    };
    let cards = std::fs::read_dir(folder).into_iter().flatten().flatten();
    cards.take(DEVICES_MOST).any(|card| cable(&card.path()))
}

/// Whether the machine may have a sound output. `default` leads to one of
/// the others, and a folder that cannot be listed says nothing.
fn has_output(folder: &Path) -> bool {
    let Ok(outputs) = std::fs::read_dir(folder) else { return true };
    outputs.take(DEVICES_MOST).flatten().any(|output| output.file_name() != "default")
}

/// Whether one of the supplies in `folder` is a battery that is there.
pub fn has_battery(folder: &Path) -> bool {
    let is = |supply: &Path| {
        let says = |name: &str| std::fs::read_to_string(supply.join(name)).unwrap_or_default();
        says("type").trim() == "Battery" && says("present").trim() != "0"
    };
    let supplies = std::fs::read_dir(folder).into_iter().flatten().flatten();
    supplies.take(DEVICES_MOST).any(|supply| is(&supply.path()))
}

/// What came of a change that asked an administrator.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It was made.
    Done,
    /// The person closed the prompt, so nothing is said of it.
    Canceled,
    /// It was not made, and why.
    Failed(Text),
}

/// Why `said`, a program's standard error, says that it failed: its last
/// line, cut and without control characters.
pub(crate) fn why(said: &[u8]) -> Option<String> {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().map(str::trim).rfind(|line| !line.is_empty())?;
    Some(line.chars().filter(|letter| !letter.is_control()).take(WHY_MOST).collect())
}

/// Reads `from` as far as [`HEARD_MOST`] and passes the rest over, so that
/// the program never waits for a full pipe.
fn heard(mut from: impl Read) -> io::Result<Vec<u8>> {
    let mut heard = Vec::new();
    from.by_ref().take(HEARD_MOST).read_to_end(&mut heard)?;
    io::copy(&mut from, &mut io::sink())?;
    Ok(heard)
}

/// Starts `program`, which `types` something or not, for its answer or, if
/// not `answers`, for why it fails.
fn started(program: &Path, words: &[String], types: bool, answers: bool) -> io::Result<Child> {
    let pipe_or_null = |piped: bool| if piped { Stdio::piped() } else { Stdio::null() };
    Command::new(program)
        .args(words)
        .stdin(pipe_or_null(types))
        .stdout(pipe_or_null(answers))
        .stderr(pipe_or_null(!answers))
        .spawn()
}

/// What `program` prints when it is run with `words` as the person.
///
/// # Errors
///
/// Why it did not answer.
pub fn ask(program: &Path, words: &[&str]) -> Result<String, Text> {
    let words: Vec<String> = words.iter().map(|&word| word.to_owned()).collect();
    let failed = |why: io::Error| t!("computer-silent", why = why.to_string());
    let mut child = started(program, &words, false, true).map_err(failed)?;
    let said = child.stdout.take().map_or(Ok(Vec::new()), heard).map_err(failed)?;
    if !child.wait().map_err(failed)?.success() {
        let name = program.file_name().map(|name| name.to_string_lossy().into_owned());
        return Err(t!("computer-failed", program = name.unwrap_or_default()));
    }
    Ok(String::from_utf8_lossy(&said).into_owned())
}

/// Runs the system's command `words` as an administrator, through
/// `elevate`. The command is named by its name alone, which elevate looks
/// up among the system's.
#[must_use]
pub fn as_administrator(elevate: &Path, words: &[String]) -> Outcome {
    as_the_person(elevate, words, None)
}

/// Has `program` do `words` as the person. A password that it asks for is
/// `typed` on its input, and stands never among the words, which any
/// program can see.
#[must_use]
pub fn as_the_person(program: &Path, words: &[String], typed: Option<&Secret>) -> Outcome {
    match came_of(program, words, typed) {
        Ok(outcome) => outcome,
        Err(why) => Outcome::Failed(t!("computer-silent", why = why.to_string())),
    }
}

fn came_of(program: &Path, words: &[String], typed: Option<&Secret>) -> io::Result<Outcome> {
    let mut child = started(program, words, typed.is_some(), false)?;
    if let (Some(typed), Some(mut input)) = (typed, child.stdin.take()) {
        // A program that asked for nothing has closed its input.
        let _ = input.write_all(typed.expose_secret().as_bytes());
        let _ = input.write_all(b"\n");
    }
    let said = child.stderr.take().map_or(Ok(Vec::new()), heard)?;
    if child.wait()?.success() {
        return Ok(Outcome::Done);
    }
    Ok(match why(&said) {
        Some(line) if line.ends_with(CLOSED) => Outcome::Canceled,
        Some(line) => Outcome::Failed(Text::data(&line)),
        None => Outcome::Failed(t!("computer-refused")),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use super::*;

    /// Writes the program `body`, a shell script, at `path`. A shell does
    /// so, as a file that this process has open while another thread starts
    /// a program does not run (ETXTBSY).
    pub(crate) fn program(path: &Path, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let script = r#"printf '#!/bin/sh\n%s\n' "$2" > "$1" && chmod 755 "$1""#;
        let written = Command::new("sh").args(["-c", script, "sh"]).arg(path).arg(body).status();
        assert!(written.unwrap().success());
    }

    /// An empty folder of the test's own, called after `name`.
    pub(crate) fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("computer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_closed_prompt_says_nothing_and_a_failure_says_the_last_line() {
        let folder = folder("outcomes");
        let elevate = folder.join("elevate");
        let asked = |body: &str| {
            program(&elevate, body);
            as_administrator(&elevate, &["session".into()])
        };
        assert_eq!(asked("exit 0"), Outcome::Done);
        assert_eq!(asked("echo 'elevate: no password was typed' >&2; exit 1"), Outcome::Canceled);
        assert_eq!(
            asked("echo first >&2; echo 'it is so' >&2; exit 1"),
            Outcome::Failed(Text::data("it is so"))
        );
        assert!(matches!(asked("exit 1"), Outcome::Failed(_)));
        let none = as_administrator(&folder.join("none"), &[]);
        assert!(matches!(none, Outcome::Failed(_)));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_password_is_typed_and_is_no_word_of_the_program_s() {
        let folder = folder("typed");
        let (says, heard) = (folder.join("says"), folder.join("heard"));
        program(&says, &format!("read -r line; echo \"$line|$*\" > '{}'", heard.display()));
        let words = ["key".to_owned(), "copy".to_owned()];
        assert_eq!(as_the_person(&says, &words, Some(&Secret::new("a b"))), Outcome::Done);
        assert_eq!(fs::read_to_string(&heard).unwrap(), "a b|key copy\n");
        // Without one the program has an input that is at its end.
        assert_eq!(as_the_person(&says, &words, None), Outcome::Done);
        assert_eq!(fs::read_to_string(&heard).unwrap(), "|key copy\n");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_words_reach_the_program_as_they_are_and_no_shell_reads_them() {
        let folder = folder("words");
        let echo = folder.join("echo");
        program(&echo, "for word; do echo \"$word\"; done");
        assert_eq!(ask(&echo, &["a b", "$(id)", ";x"]).unwrap(), "a b\n$(id)\n;x\n");
        program(&echo, "exit 3");
        assert!(ask(&echo, &[]).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
