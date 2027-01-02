// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob bench --dukui`: what DukUI's apps cost, step by step (ADR 1050).
//!
//! The machine has one CPU and a clock that counts its instructions: a
//! nanosecond an instruction, and while nothing runs it jumps to the next
//! timer. So the CPU time a row takes is the count of its instructions, the
//! same on any host, and the 35 seconds a row waits for late work take
//! none. The random numbers and the wall clock begin the same way each time.
//!
//! Spark starts `dukui-speed` from a disk ([`kit`]) as the only program
//! beside the system's services. It starts the desktop itself, and prints
//! the numbers of each row to the kernel's log, which is read here.
//!
//! `--timed` measures the rows by the clock under KVM instead ([`timed`]),
//! and `--since` boots nothing: it says how the budgets moved since a
//! release ([`since`]), and how the numbers did that `--keep` took from the
//! lab's logs ([`kept`]).

mod budgets;
mod kept;
pub(crate) mod kit;
mod said;
mod since;
mod timed;
mod verdict;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use budgets::Budgets;
use said::Said;

use crate::config::{Firmware, Media, Profile};
use crate::process::{self, step};
use crate::qemu::{self, Machine, Serial};
use crate::test::{self, Built, TestImage};
use crate::{Args, Context, Ctx, Result, kernel, pin, userspace};

/// The clock: an instruction is a nanosecond, and rest takes no time.
const ICOUNT: &str = "shift=0,align=off,sleep=off";

/// The kernel's command line, before the rows: programs' memory in the same
/// places on every run, and the services and the program from the disk
/// ([`kit::SERVICES_FOLDER`]).
const CMDLINE: &str = "norandmaps console-sign-in=off -- \
                       --service-dir /volumes/vda/services --posix \
                       /volumes/vda/dukui-speed desktop";

/// What the program says when it has measured the last row.
const DONE: &str = "SPEED-DONE";

/// What it says when it could not begin.
const FAILED: &str = "dukui-speed: ";

/// How long the whole run may take on the host.
const PATIENCE: Duration = Duration::from_mins(90);

/// What `ob bench --dukui` was asked for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    /// Fail when a row costs more than its budget.
    gate: bool,
    /// Take what was counted as the budgets.
    bless: bool,
    /// What a raised budget is for.
    why: Option<String>,
    /// The file of main's newest counts, as a run on main left it.
    main: Option<PathBuf>,
    /// How many times the machine boots to say how far counts spread.
    runs: Option<u32>,
    /// List every frame of the rows instead.
    frames: bool,
    /// Measure the rows by the clock instead.
    timed: bool,
    /// Say how the budgets moved since this release instead.
    since: Option<String>,
    /// Keep the numbers of the lab's logs, which `rows` then names, as those
    /// of the machine with this label instead.
    keep: Option<String>,
    /// A file the report goes to as well.
    summary: Option<String>,
    /// The rows to measure; every row for none.
    rows: Vec<String>,
}

impl Asked {
    fn read(args: &mut Args) -> Result<Asked> {
        let asked = Asked {
            gate: args.flag("--gate"),
            bless: args.flag("--bless"),
            why: args.value("--why")?,
            main: args.value("--main")?.map(PathBuf::from),
            runs: runs(args.value("--runs")?)?,
            frames: args.flag("--frames"),
            timed: args.flag("--timed"),
            since: args.value("--since")?,
            keep: args.value("--keep")?,
            summary: args.value("--summary")?,
            rows: std::iter::from_fn(|| args.positional()).collect(),
        };
        args.finish()?;
        if asked.gate && asked.bless {
            crate::bail!("--gate holds the counts to the budgets that --bless would write");
        }
        if asked.why.is_some() && !asked.bless {
            crate::bail!("--why says what --bless raises a budget for");
        }
        if asked.runs.is_some() && (asked.gate || asked.bless) {
            crate::bail!("--runs says how far counts spread, and neither gates nor blesses");
        }
        if asked.frames && (asked.gate || asked.bless || asked.runs.is_some()) {
            crate::bail!("--frames lists what a step draws, and counts nothing");
        }
        let counting = asked.gate
            || asked.bless
            || asked.main.is_some()
            || asked.runs.is_some()
            || asked.frames;
        if asked.timed && counting {
            crate::bail!("--timed measures by the clock, and neither counts nor gates");
        }
        if asked.since.is_some() && (counting || asked.timed || !asked.rows.is_empty()) {
            crate::bail!("--since compares the budgets files, and measures nothing");
        }
        if asked.keep.is_some() {
            if counting || asked.timed || asked.since.is_some() || asked.summary.is_some() {
                crate::bail!("--keep only writes down what logs of the lab say");
            }
            if asked.rows.is_empty() {
                crate::bail!("--keep takes the lab's logs after the machine's label");
            }
        }
        Ok(asked)
    }
}

/// The number of runs `value` gives, which is 2 or more.
fn runs(value: Option<String>) -> Result<Option<u32>> {
    let Some(value) = value else { return Ok(None) };
    match value.parse::<u32>() {
        Ok(runs) if runs > 1 => Ok(Some(runs)),
        _ => crate::bail!("--runs takes a number of runs from 2, not `{value}`"),
    }
}

/// `ob bench --dukui`: counts the rows, reports them against their budgets,
/// and holds them to these with `--gate` or writes them anew with
/// `--bless`. With `--timed`, `--since` or `--keep` it does what [`timed`],
/// [`since`] or [`kept`] says.
///
/// # Errors
///
/// If the programs do not build, the machine does not finish, or the gate
/// does not hold.
pub fn command(ctx: &Ctx, args: &mut Args) -> Result<()> {
    let profile = args.profile(&ctx.config)?;
    let asked = Asked::read(args)?;
    if let Some(tag) = &asked.since {
        return since::command(ctx, tag, asked.summary.as_deref());
    }
    if let Some(label) = &asked.keep {
        return kept::command(ctx, label, &asked.rows);
    }
    if asked.timed {
        return timed::command(ctx, profile, &asked.rows, asked.summary.as_deref());
    }
    let qemu = qemu_version()?;
    let mut budgets = read_budgets(&ctx.root.join(budgets::PATH))?;
    let main = asked.main.as_deref().map(read_budgets).transpose()?;
    if asked.gate && budgets.qemu != qemu {
        crate::bail!(
            "the budgets were counted by QEMU {} and this is QEMU {qemu}, whose processor may \
             take other paths: bless them again in a change of their own",
            budgets.qemu
        );
    }

    let speed = Speed::build(ctx, profile)?;
    let dir = &speed.dir;

    if asked.frames {
        step("Listing the frames of DukUI's rows (minutes)");
        let listing = |rows: &[String]| Guest::counting(&[&["frames".to_owned()], rows].concat());
        let frames = said::frames(&speed.boot(ctx, &asked.rows, &listing)?);
        let path = dir.join("dukui-frames.txt");
        std::fs::write(&path, frames).context(|| format!("writing {}", path.display()))?;
        step(&format!("The frames are in {}", ctx.display(&path)));
        return Ok(());
    }
    step("Counting the instructions of DukUI's rows (minutes)");
    let count =
        |rows: &[String]| speed.boot(ctx, rows, &Guest::counting).map(|log| Said::read(&log));
    let mut said = count(&asked.rows)?;
    if let Some(runs) = asked.runs {
        let mut all = vec![said];
        for run in 2..=runs {
            step(&format!("Counting again: run {run} of {runs}"));
            all.push(count(&asked.rows)?);
        }
        println!("{}", verdict::spread(&all));
        return Ok(());
    }
    let over = verdict::over(&said, &budgets);
    if !over.is_empty() && !asked.bless {
        step(&format!("Counting once more what was over its budget: {}", over.join(", ")));
        verdict::keep_lower(&mut said, &count(&over)?);
    }

    let report = verdict::report(&said, &qemu, &budgets, main.as_ref());
    let path = dir.join("dukui.md");
    std::fs::write(&path, &report).context(|| format!("writing {}", path.display()))?;
    if let Some(summary) = &asked.summary {
        crate::bench::append(summary, &report)?;
    }
    eprintln!("\n{report}");

    // What this build costs, in the budgets' own form: a run on main keeps
    // the file for the changes after it.
    let whole = asked.rows.is_empty();
    let mut counts = Budgets::default();
    counts.bless(&said.numbers, &qemu, None, true).map_err(crate::Error::new)?;
    let path = dir.join("dukui-counts.toml");
    std::fs::write(&path, counts.render()).context(|| format!("writing {}", path.display()))?;

    let broken = verdict::broken(&said, &budgets, main.as_ref(), whole);
    if asked.bless {
        if !said.failures.is_empty() {
            crate::bail!("nothing is blessed: {}", broken.join("; "));
        }
        budgets
            .bless(&said.numbers, &qemu, asked.why.as_deref(), whole)
            .map_err(crate::Error::new)?;
        let path = ctx.root.join(budgets::PATH);
        std::fs::write(&path, budgets.render())
            .context(|| format!("writing {}", path.display()))?;
        step(&format!("Budgets written to {}", budgets::PATH));
    } else if asked.gate && !broken.is_empty() {
        crate::bail!("DukUI's budgets are not met: {}", broken.join("; "));
    }
    Ok(())
}

/// The budgets in the file at `path`; none where there is no file yet.
fn read_budgets(path: &Path) -> Result<Budgets> {
    match std::fs::read_to_string(path) {
        Ok(text) => Budgets::parse(&text).map_err(crate::Error::new),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(Budgets::default()),
        Err(why) => Err(why).context(|| format!("reading {}", path.display())),
    }
}

/// The version of the QEMU this machine has, such as `8.2.2`.
fn qemu_version() -> Result<String> {
    qemu::require_qemu()?;
    let said = Command::new("qemu-system-x86_64")
        .arg("--version")
        .output()
        .context(|| "asking QEMU for its version".to_owned())?;
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    version_in(&said)
        .map(String::from)
        .ok_or_else(|| crate::Error::new(format!("QEMU's version is not in `{}`", said.trim_end())))
}

/// The version in what `qemu-system-x86_64 --version` says.
fn version_in(said: &str) -> Option<&str> {
    said.split_once("version ")?.1.split_whitespace().next()
}

/// What every boot of the rows starts from.
struct Speed {
    /// Where the images and the reports go.
    dir: PathBuf,
    /// The test image, before its command line is set.
    image: Vec<u8>,
    /// The folder of the programs ([`kit`]).
    programs: PathBuf,
}

impl Speed {
    /// Builds the system and the programs that measure it.
    fn build(ctx: &Ctx, profile: Profile) -> Result<Speed> {
        let built = Built {
            kernel: kernel::build(ctx, profile)?,
            programs: userspace::build(ctx, profile)?,
        };
        let dir = ctx.out.join("bench");
        process::create_dir(&dir)?;
        let image = test::build_test_image(ctx, &built, &dir, TestImage::Plain, false)?;
        step("Building the programs DukUI's speed is measured with");
        let programs = dir.join("dukui-speed");
        kit::lay_out(ctx, &programs)?;
        Ok(Speed { dir, image, programs })
    }

    /// Boots what `guest` makes of `rows` with the disk of programs, as
    /// often as [`shares`] says. Returns the kernel's log, of one boot after
    /// the other.
    fn boot(
        &self,
        ctx: &Ctx,
        rows: &[String],
        guest: &dyn Fn(&[String]) -> Guest,
    ) -> Result<String> {
        shares(rows, guest).iter().map(|guest| self.boot_one(ctx, guest)).collect()
    }

    /// Boots `guest` with the disk of programs. Returns the kernel's log.
    fn boot_one(&self, ctx: &Ctx, guest: &Guest) -> Result<String> {
        let (dir, name) = (&self.dir, guest.name);
        let image = dir.join(format!("{name}.img"));
        let bytes = test::with_cmdline(&self.image, &guest.cmdline).map_err(crate::Error::new)?;
        std::fs::write(&image, bytes).context(|| format!("writing {}", image.display()))?;
        let disk = dir.join(format!("{name}.disk"));
        kit::disk(ctx, &self.programs, &disk)?;
        let mut extra = guest.devices.clone();
        extra.extend(disk_devices(&disk));
        let machine = Machine {
            firmware: Firmware::Uefi,
            media: Media::Usb,
            ovmf: Some(qemu::prepare_ovmf(ctx, Firmware::Uefi, name)?),
            image: image.clone(),
            memory: "4G".into(),
            cpus: guest.cpus,
            kvm: guest.kvm,
            cpu_model: None,
            serial: Serial::Pipe,
            display: false,
            reboot: false,
            gdb: false,
            qmp: Some(dir.join(format!("{name}.qmp"))),
            extra,
            write_log: None,
            keeps_image: false,
            direct: None,
        };
        let mut vm = pin::start(ctx, &machine, dir, name, PATIENCE)?;
        let outcome = vm.expect_first(&[DONE, FAILED]);
        let log = vm.log();
        drop(vm);
        let _ = std::fs::remove_file(&image);
        let _ = std::fs::remove_file(&disk);
        match outcome {
            Ok(0) => Ok(log),
            Ok(_) => crate::bail!("dukui-speed could not begin; see {}", ctx.display(dir)),
            Err(why) => crate::bail!("DukUI's rows did not end: {why}; see {}", ctx.display(dir)),
        }
    }
}

/// A virtual machine the rows run in.
struct Guest {
    /// Names its files.
    name: &'static str,
    /// The kernel's command line, which ends with the words for
    /// `dukui-speed`.
    cmdline: String,
    cpus: u32,
    kvm: bool,
    /// QEMU's arguments beyond the CPUs and the disk of programs.
    devices: Vec<String>,
}

impl Guest {
    /// The machine whose clock counts instructions, which gives `words` to
    /// `dukui-speed desktop`.
    fn counting(words: &[String]) -> Guest {
        Guest {
            name: "dukui-speed",
            cmdline: cmdline(words),
            cpus: 1,
            kvm: false,
            devices: counting_devices(),
        }
    }
}

/// The machines that run `rows`, each what `guest` makes of its share of
/// them: one for all, unless their names are too long for its command line.
fn shares(rows: &[String], guest: &dyn Fn(&[String]) -> Guest) -> Vec<Guest> {
    let all = guest(rows);
    if rows.len() < 2 || all.cmdline.len() <= test::CMDLINE_SLOT {
        return vec![all];
    }
    let (first, second) = rows.split_at(rows.len() / 2);
    let mut guests = shares(first, guest);
    guests.extend(shares(second, guest));
    guests
}

/// The kernel's command line that gives `words` to `dukui-speed desktop`.
fn cmdline(words: &[String]) -> String {
    [&[CMDLINE.to_owned()], words].concat().join(" ")
}

/// The counting machine's clock, random numbers and screen.
fn counting_devices() -> Vec<String> {
    let words = ["-icount", ICOUNT, "-seed", "1", "-rtc", "base=2026-01-01T12:00:00,clock=vm"];
    let mut devices: Vec<String> = words.map(String::from).into();
    devices.extend(screen_devices(1280, 800));
    devices
}

/// A virtio screen of `width` by `height` pixels, and no other.
fn screen_devices(width: u32, height: u32) -> [String; 4] {
    let card = format!("virtio-gpu-pci,xres={width},yres={height}");
    ["-vga".into(), "none".into(), "-device".into(), card]
}

/// The disk of programs.
fn disk_devices(disk: &Path) -> [String; 4] {
    let drive = format!("if=none,id=speed,format=raw,file={}", disk.display());
    ["-drive".into(), drive, "-device".into(), "virtio-blk-pci,drive=speed".into()]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn asked(words: &str) -> Result<Asked> {
        let words = words.split_whitespace().map(String::from).collect();
        Asked::read(&mut Args::new("bench", words))
    }

    #[test]
    fn rows_and_options_are_told_apart() {
        let read = asked("typing --gate --main counts.toml hover").unwrap();
        assert!(read.gate && !read.bless);
        assert_eq!(read.main, Some("counts.toml".into()));
        assert_eq!(read.rows, ["typing", "hover"]);
        assert_eq!(asked("").unwrap(), Asked::default());
    }

    #[test]
    fn options_that_do_not_go_together_are_refused() {
        for words in [
            "--gate --bless",
            "--why because",
            "--fast",
            "--runs 1",
            "--runs 3 --gate",
            "--frames --bless",
        ] {
            assert!(asked(words).is_err(), "{words}");
        }
        assert!(asked("--bless --why because").is_ok());
    }

    #[test]
    fn the_clock_and_a_release_go_with_no_counting() {
        for words in [
            "--timed --gate",
            "--timed --runs 2",
            "--timed --frames",
            "--since v1 --bless",
            "--since v1 --timed",
            "--since v1 typing",
            "--keep office-desktop",
            "--keep office-desktop --timed serial.log",
            "--keep office-desktop --since v1 serial.log",
        ] {
            assert!(asked(words).is_err(), "{words}");
        }
        assert!(asked("--timed typing --summary out.md").unwrap().timed);
        assert_eq!(asked("--since v1").unwrap().since.as_deref(), Some("v1"));
        let keep = asked("--keep office-desktop a.log b.log").unwrap();
        assert_eq!((keep.keep.as_deref(), keep.rows.len()), (Some("office-desktop"), 2));
    }

    #[test]
    fn the_words_for_the_program_end_the_command_line() {
        let words = ["scale=2".to_owned(), "timed".to_owned()];
        assert!(cmdline(&words).ends_with("/dukui-speed desktop scale=2 timed"));
    }

    #[test]
    fn rows_whose_names_do_not_fit_one_command_line_are_shared_among_boots() {
        let rows = |count: u32| -> Vec<String> {
            (0..count).map(|number| format!("a_row_of_the_desktop_{number:02}")).collect()
        };
        let boots = |rows: &[String]| -> Vec<String> {
            let guests = shares(rows, &Guest::counting);
            assert!(guests.iter().all(|guest| guest.cmdline.len() <= test::CMDLINE_SLOT));
            guests.into_iter().map(|guest| guest.cmdline).collect()
        };
        // No name is every row, which is one boot.
        assert_eq!(boots(&[]), [cmdline(&[])]);
        assert_eq!(boots(&rows(3)), [cmdline(&rows(3))]);
        let many = rows(11);
        let names: Vec<String> = boots(&many)
            .iter()
            .flat_map(|line| line.split_whitespace().filter(|word| word.starts_with("a_row")))
            .map(String::from)
            .collect();
        assert_eq!(names, many, "each row once, in the order asked");
        assert!(boots(&many).len() > 1);
    }

    #[test]
    fn qemus_version_is_its_number_alone() {
        let said = "QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1)\nCopyright (c)\n";
        assert_eq!(version_in(said), Some("8.2.2"));
        assert_eq!(version_in("nothing"), None);
    }

    /// The folders of the crates that `crate_dir`'s program is built of,
    /// its own among them, from the tree's root.
    fn crates(root: &Path, crate_dir: &str, found: &mut BTreeSet<String>) {
        if !found.insert(crate_dir.to_owned()) {
            return;
        }
        let manifest = std::fs::read_to_string(root.join(crate_dir).join("Cargo.toml")).unwrap();
        let manifest: toml::Table = manifest.parse().unwrap();
        let dependencies = manifest.get("dependencies").and_then(toml::Value::as_table);
        for dependency in dependencies.into_iter().flatten().map(|(_, value)| value) {
            let Some(path) = dependency.get("path").and_then(toml::Value::as_str) else {
                continue;
            };
            let mut parts: Vec<&str> = crate_dir.split('/').collect();
            for part in path.split('/') {
                match part {
                    ".." => drop(parts.pop()),
                    part => parts.push(part),
                }
            }
            crates(root, &parts.join("/"), found);
        }
    }

    #[test]
    fn ci_counts_the_rows_for_a_change_to_any_crate_they_run() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        let scope = ci.lines().find_map(|line| {
            line.trim().strip_prefix("echo \"dukui-speed=$(needs '")?.strip_suffix("')\"")
        });
        let scope = scope.expect("ci.yml says when the rows are counted");
        let mut found = BTreeSet::new();
        for program in ["windowd", "dukui/dukui-speed"] {
            crates(&root, &format!("userspace/programs/{program}"), &mut found);
        }
        assert!(found.contains("userspace/programs/sysapi"), "{found:?}");
        for folder in found {
            // By grep, as the job matches it.
            let mut grep = Command::new("grep");
            grep.args(["-qE", scope]).stdin(std::process::Stdio::piped());
            let mut grep = grep.spawn().expect("grep runs");
            let file = format!("{folder}/src/lib.rs\n");
            std::io::Write::write_all(&mut grep.stdin.take().unwrap(), file.as_bytes()).unwrap();
            assert!(grep.wait().unwrap().success(), "no change to {folder} counts the rows");
        }
    }

    #[test]
    fn the_trees_budgets_are_as_bless_writes_them() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(budgets::PATH);
        let text = std::fs::read_to_string(path).unwrap();
        assert_eq!(Budgets::parse(&text).unwrap().render(), text);
    }
}
