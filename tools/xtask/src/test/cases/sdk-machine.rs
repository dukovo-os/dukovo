// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SDK's test machine, as a developer has it (ADR 1243): the image that
//! ob(1)'s `sdk --machine` makes, started by the `dukovo` command built for
//! this computer, whose folder is one of the test's own.
//!
//! The case's own machine boots a release's installed system. Alice signs
//! in and looks for everything that only the test machine may have: its
//! marker, its service, its wallpaper, its commands, the window server's
//! test input and the person `developer`. She finds none of it.
//!
//! Then `dukovo machine start --headless` boots the test machine for the
//! first time, waits for `machine-ready` and keeps its snapshot. Typed at
//! through `dukovo machine shell`, the same look finds everything there, and
//! the desktop is reached by `dukui-driver`, as the tests of `dukovo test`
//! have it do.
//! Ended and started twice more, it is taken up from the snapshot, each
//! time in seconds, with the clock right and with random numbers that no
//! other start gave, from `/dev/urandom` and from getrandom(2). When
//! machine-awake tells it that days have passed, it keeps its network, its
//! desktop, its session unlocked and its screen lit, and the line along the
//! top of its wallpaper says what it is. A second machine runs
//! beside it, and shares nothing with it. A file written after the snapshot
//! is gone after `dukovo machine reset`.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};

use resvg::tiny_skia::{Pixmap, PremultipliedColorU8};

use super::super::*;
use crate::config::Profile;
use crate::sdk::{self, machine};

/// The folder that is everything `dukovo` knows, from the top of the tree.
/// The machines' control sockets are below it, so its name is short.
const DIR: &str = "out/test/sdk-machine";

/// The second machine's name.
const SECOND: &str = "two";

/// The longest `dukovo machine start` may take from the snapshot, on a
/// computer with KVM: what a developer waits each time.
const TAKEN_UP_IN: Duration = Duration::from_secs(5);

/// How old the snapshot is before it is taken up again, so that a clock
/// left as it was would be seen, and how far off the clock may be.
const SNAPSHOT_AGE: Duration = Duration::from_secs(20);
const CLOCK_OFF: u64 = 2;

/// How long a shell may take: a connection, and commands that are done in
/// a minute or two. Nothing machine-ready waits for is still to come then.
const SHELL_TIME: Duration = Duration::from_secs(180);

/// Text that only a window server built with the feature `test-input` holds
/// (windowd's test_input.rs, ADR 1039).
const TEST_INPUT: &str = "the code of a key is an evdev code";

/// What a shell writes around a command's own words. It is typed as a sum,
/// so that the terminal's echo of the line does not hold it.
const MARKS: [&str; 2] = ["@42@", "@43@"];

/// What a shell writes before each thing that [`look`] finds, typed as a
/// product for the same reason.
const FOUND: &str = "42 ";

pub const CASE: Case = Case {
    name: "sdk-machine",
    about: "the SDK's test machine (ADR 1243), started by the host's own dukovo command: a release's installed system has none of what only the test machine may have (the marker, the service, the commands, the test input, the person developer), and the machine has all of it; its first start ends in a snapshot, and each start from it takes at most 5 s with KVM and finds the clock right and random numbers of its own from /dev/urandom and getrandom; told that days have passed, it keeps its network, its unlocked session and a lit screen, whose wallpaper says that it is a test machine; two machines run at once; a file written after the snapshot is gone after a reset",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: sdk_machine,
    disks: &[],
    second: None,
};

/// Makes what the test starts, before any boot: the machine's image, of the
/// system the other tests boot, the host's `dukovo`, and the folder that
/// has them where `dukovo sdk` would have put them.
pub fn make(ctx: &Ctx, profile: Profile) -> crate::Result<()> {
    let disk = machine::make(ctx, profile)?;
    process::run(ctx, &mut crate::userspace::host_cargo_of(ctx, "build", &["dukovo"])?)?;
    let dir = ctx.root.join(DIR);
    image::fresh_dir(&dir)?;
    let package = dir.join("sdk").join(sdk::number()).join(machine::PART);
    process::create_dir(&package)?;
    let link = |to: &Path, at: PathBuf| {
        symlink(to, &at).map_err(|err| Error::new(format!("linking {}: {err}", at.display())))
    };
    link(&disk, package.join("disk.qcow2"))?;
    link(&ctx.target.join("programs-host/debug/dukovo"), dir.join("dukovo"))?;
    // The hash of the packed file goes here once a package is unpacked
    // whole. This one never was packed.
    write(&package.join(".whole"), &format!("{:064}\n", 0))?;
    let key = publisher_key(0x5d).map_err(Error::new)?;
    write(&dir.join("signs.key"), &key.file("sdk-machine", &[0x5d; 32]))
}

fn write(path: &Path, text: &str) -> crate::Result<()> {
    std::fs::write(path, text).map_err(|err| Error::new(format!("{}: {err}", path.display())))
}

fn sdk_machine(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    a_release_has_none_of_it(vm)?;
    let kit = Kit::new(vm.kvm)?;
    the_test_machine(&kit).map_err(|why| kit.explained(&why))?;
    vm.press_power_button()?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// What a shell types to say each thing it finds of what the test machine
/// alone may have, on a line after [`FOUND`], and then `looked 9`.
fn look() -> String {
    let files = machine::OURS.map(|path| format!("/system/{path}")).join(" ");
    let person = machine::DEVELOPER;
    format!(
        "n=$((6 * 7)); for f in {files}; do [ -e $f ] && echo $n $f; done; \
         grep -q '{TEST_INPUT}' /system/commands/windowd && echo $n test input; \
         grep -q '^{person}:' /system/settings/passwd && echo $n {person}; echo looked $((5 + 4))"
    )
}

/// The second half of ADR 1243's rule: no release has what makes a test
/// machine.
fn a_release_has_none_of_it(vm: &mut Vm) -> Result<(), String> {
    owner_made(vm)?;
    answer_prompt(vm, "$", &format!("clear; {}", look()))?;
    vm.expect_screen(&["looked 9"])?;
    vm.expect_screen_without(FOUND)
}

fn the_test_machine(kit: &Kit) -> Result<(), String> {
    kit.dukovo(&["key", "use", "signs.key"])?;
    let said = kit.dukovo(&["machine", "start", "--headless"])?;
    let kept = Instant::now();
    if !said.contains("booting") {
        return Err(format!("the first start did not boot: {said}"));
    }
    let found = kit.shell(None, &format!("{}; machine-ready && echo and is ready", look()))?;
    let things = found.lines().filter(|line| line.starts_with(FOUND)).count();
    if things != machine::OURS.len() + 2 || !found.ends_with("and is ready") {
        return Err(format!("the machine is not whole and ready; it says:\n{found}"));
    }
    kit.watches_its_generation()?;
    kit.desktop_is_driven()?;

    std::thread::sleep(SNAPSHOT_AGE.saturating_sub(kept.elapsed()));
    let mut random = Vec::new();
    for _ in 0..2 {
        kit.dukovo(&["machine", "stop"])?;
        kit.taken_up()?;
        random.extend(kit.random(None)?);
        kit.clock_is_right()?;
    }
    days_pass(kit)?;

    kit.shell(None, "echo kept > after-the-snapshot; sync")?;
    let two =
        ["machine", "start", "--headless", "--name", SECOND, "--memory", "2048", "--cpus", "1"];
    kit.dukovo(&two)?;
    random.extend(kit.random(Some(SECOND))?);
    all_differ(&random)?;
    let running = kit.dukovo(&["machine", "list"])?;
    if running.lines().filter(|line| line.contains(" running ")).count() != 2 {
        return Err(format!("two machines do not run at once: {running}"));
    }
    kit.has_the_file(None, true)?;
    kit.has_the_file(Some(SECOND), false)?;

    kit.dukovo(&["machine", "reset"])?;
    kit.dukovo(&["machine", "start", "--headless"])?;
    kit.has_the_file(None, false)
}

/// Tells the machine that three days have passed, as if it had been taken
/// up from its snapshot after them, and finds nothing the worse for it. The
/// shell's own connection has to outlast them.
fn days_pass(kit: &Kit) -> Result<(), String> {
    // timerd(8) looks at the clock once a minute at least, and starts then
    // what fell due.
    let said = kit.shell(
        None,
        "machine-awake $(($(date +%s) + 259200)) $(printf %064d 7) && echo days passed; \
         sleep 60; machine-ready && echo ready; ip address | grep -q 10.0.2.15 && echo leased; \
         elevate session list",
    )?;
    let session = |line: &str| line.contains(" developer ") && line.contains(" front ");
    if !said.starts_with("days passed\nready\nleased\n") || !said.lines().any(session) {
        return Err(format!("three days later the machine is not as it was; it says:\n{said}"));
    }
    let shown = kit.home.join("screen.png");
    kit.dukovo(&["machine", "screen", "--png", "screen.png"])?;
    let picture = Pixmap::load_png(&shown).map_err(|err| format!("{}: {err}", shown.display()))?;
    if is_dark(&picture) {
        return Err(format!("three days later the screen is dark: {}", shown.display()));
    }
    if !has_the_line(&picture) {
        return Err(format!("no line says that it is a test machine: {}", shown.display()));
    }
    // The next that `dukovo` does there brings it back into the present.
    kit.clock_is_right()
}

/// Whether `picture` is a screen that is off: black all over but for the
/// few words QEMU may write on it.
fn is_dark(picture: &Pixmap) -> bool {
    let pixels = picture.pixels();
    let black = pixels.iter().filter(|p| p.red().max(p.green()).max(p.blue()) == 0).count();
    black * 10 > pixels.len() * 9
}

/// Whether `picture` has the words of the test machine's wallpaper along its
/// top: the rule below them is amber from edge to edge, but for what a
/// notification covers, where the rest of the drawing is blue.
fn has_the_line(picture: &Pixmap) -> bool {
    let amber = |x, y| {
        let color = picture.pixel(x, y).unwrap_or(PremultipliedColorU8::TRANSPARENT);
        color.red() > color.green() && color.green() > color.blue()
    };
    let (width, height) = (picture.width(), picture.height());
    (0..height / 20).any(|y| (0..width).filter(|&x| amber(x, y)).count() as u32 > width / 2)
}

/// That no two starts gave one number of `random`.
fn all_differ(random: &[String]) -> Result<(), String> {
    for (n, number) in random.iter().enumerate() {
        if number.len() < 8 || random[..n].contains(number) {
            return Err(format!("the machines' random numbers are not random: {random:?}"));
        }
    }
    Ok(())
}

/// The host's `dukovo` with a folder of its own, [`DIR`]. Dropped, it ends
/// the machines that still run and removes their disks, which take
/// gigabytes, and leaves their logs.
struct Kit {
    home: PathBuf,
    kvm: bool,
}

impl Kit {
    fn new(kvm: bool) -> Result<Kit, String> {
        let home = std::path::absolute(DIR).map_err(|err| format!("{DIR}: {err}"))?;
        if !home.join("dukovo").exists() {
            return Err(format!("{DIR} is not made: `./ob test boot --case sdk-machine` makes it"));
        }
        // What a run before this one left.
        for folder in ["machines", "config"] {
            match std::fs::remove_dir_all(home.join(folder)) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("removing {DIR}/{folder}: {err}"));
                }
                _ => {}
            }
        }
        Ok(Kit { home, kvm })
    }

    /// Gives `command` the folder and nothing of the developer's own.
    fn at_home<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        command
            .current_dir(&self.home)
            .env("DUKOVO_HOME", &self.home)
            .env_remove("DUKOVO_SDK_MIRROR")
            .env_remove("DUKOVO_SDK_ROOT")
    }

    /// Runs `dukovo` with `words`, and gives what it said.
    fn dukovo(&self, words: &[&str]) -> Result<String, String> {
        let mut command = Command::new(self.home.join("dukovo"));
        let said = host_tool(self.at_home(&mut command).args(words))
            .map_err(|why| format!("{}: {why}", words.join(" ")))?;
        Ok(String::from_utf8_lossy(&said).into_owned())
    }

    /// Starts the machine from its snapshot, in the time that may take.
    fn taken_up(&self) -> Result<(), String> {
        let began = Instant::now();
        let said = self.dukovo(&["machine", "start", "--headless"])?;
        let took = began.elapsed();
        if ["booting", "remaking"].iter().any(|word| said.contains(word)) {
            return Err(format!("the machine was not taken up from its snapshot: {said}"));
        }
        // Emulated, the machine takes as long as it takes.
        if self.kvm && took > TAKEN_UP_IN {
            return Err(format!("the machine took {took:.1?} to start, not {TAKEN_UP_IN:?}"));
        }
        Ok(())
    }

    /// Types `command` at `dukovo machine shell` on the machine `name`, and
    /// gives what it wrote.
    fn shell(&self, name: Option<&str>, command: &str) -> Result<String, String> {
        // The terminal of script(1) has no size of its own.
        let line = format!(
            "stty rows 24 cols 200; exec '{}' machine shell{}",
            self.home.join("dukovo").display(),
            name.map_or_default(|name| format!(" --name {name}"))
        );
        let mut script = Command::new("script");
        self.at_home(&mut script)
            .args(["-q", "-f", "-e", "-c", &line, "/dev/null"])
            // On a terminal that can do nothing, the shell reads whole
            // lines and draws nothing over them.
            .envs([("TERM", "dumb"), ("SHELL", "/bin/sh")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = script.spawn().map_err(|err| {
            format!("the test needs the host's script(1), of util-linux or bsdutils: {err}")
        })?;
        let said = typed(&mut child, command);
        if said.is_err() {
            // It may have ended by itself.
            let _ = child.kill();
        }
        let status = child.wait().map_err(|err| format!("waiting for script(1): {err}"))?;
        let said = said.map_err(|why| format!("{command:?}: {why}"))?;
        match answer(&said) {
            Some(answer) if status.success() => Ok(answer),
            _ => Err(format!("{command:?} at a shell ended with {status}:\n{said}")),
        }
    }

    /// Random numbers of the machine `name`: from the device, and from
    /// getrandom(2), which the shell's SRANDOM asks.
    fn random(&self, name: Option<&str>) -> Result<Vec<String>, String> {
        let said = self.shell(
            name,
            "head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \\n'; echo; echo $SRANDOM-$SRANDOM",
        )?;
        Ok(said.lines().map(str::to_string).collect())
    }

    /// That the machine's clock says what this computer's does.
    fn clock_is_right(&self) -> Result<(), String> {
        let before = unix_time();
        let said = self.shell(None, "date +%s")?;
        let after = unix_time();
        let time: u64 = said.parse().map_err(|_| format!("the machine's time is {said:?}"))?;
        if time + CLOCK_OFF < before || time > after + CLOCK_OFF {
            return Err(format!("the machine's clock says {time}, not {before} to {after}"));
        }
        Ok(())
    }

    /// That the kernel makes its random numbers anew by itself when the
    /// machine is taken up (ADR 1253): `machine-awake` comes after the
    /// first of them.
    fn watches_its_generation(&self) -> Result<(), String> {
        let said = self.shell(None, "elevate dmesg | grep 'Random: '")?;
        if !said.contains("seeded anew whenever this virtual machine is taken up from a snapshot") {
            return Err(format!("the kernel does not watch the VM Generation ID: {said}"));
        }
        Ok(())
    }

    /// That a program that came over SSH drives the desktop at the screen,
    /// as the tests that `dukovo test` runs there do.
    fn desktop_is_driven(&self) -> Result<(), String> {
        let said = self.shell(None, "dukui-driver windows 2>&1 && echo driven")?;
        if !said.ends_with("driven") {
            return Err(format!("the machine's desktop cannot be driven: {said}"));
        }
        Ok(())
    }

    /// That the file written after the snapshot is on the machine `name`,
    /// or is not.
    fn has_the_file(&self, name: Option<&str>, there: bool) -> Result<(), String> {
        let said = self.shell(name, "[ -e after-the-snapshot ] && echo there || echo gone")?;
        let wanted = if there { "there" } else { "gone" };
        if said != wanted {
            return Err(format!("the file written after the snapshot is {said}, not {wanted}"));
        }
        Ok(())
    }

    /// `why`, with the end of what each machine wrote to its serial port.
    fn explained(&self, why: &str) -> String {
        let mut text = why.to_string();
        for name in self.machines() {
            let log = self.home.join("machines").join(&name).join("console.log");
            let bytes = std::fs::read(&log).unwrap_or_default();
            let said = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(2000)..]);
            text.push_str(&format!("\nThe end of {}:\n{said}", log.display()));
        }
        text
    }

    /// The machines' folders, by their names.
    fn machines(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.home.join("machines")).into_iter().flatten().flatten();
        entries.filter_map(|entry| entry.file_name().into_string().ok()).collect()
    }
}

impl Drop for Kit {
    fn drop(&mut self) {
        for name in [None, Some(SECOND)] {
            let mut words = vec!["machine", "reset"];
            words.extend(name.into_iter().flat_map(|name| ["--name", name]));
            if let Err(why) = self.dukovo(&words) {
                eprintln!("          a test machine may still run: {why}");
            }
        }
    }
}

/// Unix time by this computer's clock.
fn unix_time() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_secs())
}

/// Types `command` once the shell in `child` asks for one, and gives all
/// that the terminal got until it ended.
fn typed(child: &mut Child, command: &str) -> Result<String, String> {
    let mut input = child.stdin.take().ok_or("script(1) has no input")?;
    let output = heard(child.stdout.take().ok_or("script(1) has no output")?);
    let until = Instant::now() + SHELL_TIME;
    let mut said = Vec::new();
    let mut waits = true;
    loop {
        match output.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(more) => said.extend(more),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                return Err(format!(
                    "no end after {} s:\n{}",
                    SHELL_TIME.as_secs(),
                    String::from_utf8_lossy(&said)
                ));
            }
        }
        if waits && said.ends_with(b"$ ") {
            waits = false;
            let line = format!("echo @$((40 + 2))@; {command}; echo @$((40 + 3))@; exit\n");
            input.write_all(line.as_bytes()).map_err(|err| format!("typing: {err}"))?;
        }
    }
    Ok(String::from_utf8_lossy(&said).into_owned())
}

/// What comes from `output`, piece by piece, until it ends.
fn heard(mut output: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(n @ 1..) = output.read(&mut buffer) {
            if send.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    receive
}

/// What a command wrote between the [`MARKS`] in `said`, all that a
/// terminal got.
fn answer(said: &str) -> Option<String> {
    let said = said.replace('\r', "");
    let (_, rest) = said.split_once(MARKS[0])?;
    let (answer, _) = rest.split_once(MARKS[1])?;
    Some(answer.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_s_words_are_told_from_the_line_that_was_typed() {
        let said = "$ echo @$((40 + 2))@; date +%s; echo @$((40 + 3))@; exit\r\n\
                    @42@\r\n1782000000\r\n@43@\r\nexit\r\n";
        assert_eq!(answer(said).as_deref(), Some("1782000000"));
        // The connection was lost before the end.
        assert_eq!(answer("$ echo @$((40 + 2))@; date\r\n@42@\r\n17820"), None);
    }

    #[test]
    fn a_shell_is_typed_at_once_it_asks_and_heard_to_its_end() {
        let asks = "printf 'welcome\\r\\n$ '; read -r line; eval \"$line\"";
        let mut shell = Command::new("sh");
        let mut child =
            shell.args(["-c", asks]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let said = typed(&mut child, "echo one; echo two");
        assert!(child.wait().unwrap().success());
        assert_eq!(answer(&said.unwrap()).as_deref(), Some("one\ntwo"));
    }

    #[test]
    fn numbers_that_come_twice_or_are_short_are_not_random() {
        let numbers = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(all_differ(&numbers(&["0123456789", "1123456789"])).is_ok());
        assert!(all_differ(&numbers(&["0123456789", "1123456789", "0123456789"])).is_err());
        assert!(all_differ(&numbers(&["0123456789", ""])).is_err());
    }

    #[test]
    fn a_black_screen_with_a_few_words_is_dark_and_a_desktop_is_not() {
        let mut picture = Pixmap::new(100, 100).unwrap();
        assert!(is_dark(&picture));
        for pixel in &mut picture.data_mut()[..100 * 4 * 5] {
            *pixel = 0xff;
        }
        assert!(is_dark(&picture));
        for pixel in picture.data_mut() {
            *pixel = 0xff;
        }
        assert!(!is_dark(&picture));
    }

    #[test]
    fn the_line_is_found_on_the_machines_wallpaper_and_on_no_other() {
        use resvg::tiny_skia::Transform;
        use resvg::usvg::{Options, Tree};

        let ctx = Ctx::load(false).unwrap();
        // As desktopd lays them over a screen: stretched to it.
        let shown = |drawing: &str, (width, height): (u16, u16)| {
            let tree = Tree::from_str(drawing, &Options::default()).unwrap();
            let mut picture = Pixmap::new(width.into(), height.into()).unwrap();
            let by = Transform::from_scale(
                f32::from(width) / tree.size().width(),
                f32::from(height) / tree.size().height(),
            );
            resvg::render(&tree, by, &mut picture.as_mut());
            has_the_line(&picture)
        };
        let ours = machine::wallpaper(&ctx).unwrap();
        for size in [(1600, 1000), (1920, 1080), (2560, 1440), (1024, 768)] {
            assert!(shown(&ours, size), "{size:?}");
        }
        for entry in std::fs::read_dir(ctx.root.join(crate::userspace::WALLPAPERS)).unwrap() {
            let path = entry.unwrap().path();
            let drawing = std::fs::read_to_string(&path).unwrap();
            assert!(!shown(&drawing, (1600, 1000)), "{}", path.display());
        }
    }

    /// The look would find nothing on any machine if windowd's text
    /// changed.
    #[test]
    fn the_window_server_s_test_input_says_what_the_look_reads() {
        let ctx = Ctx::load(false).unwrap();
        let folder = ctx.root.join("userspace/programs/windowd/src");
        let input = std::fs::read_to_string(folder.join("test_input.rs")).unwrap();
        assert!(input.contains(TEST_INPUT));
        let main = std::fs::read_to_string(folder.join("main.rs")).unwrap();
        assert!(main.contains("#[cfg(feature = \"test-input\")]\nmod test_input;"));
    }
}
