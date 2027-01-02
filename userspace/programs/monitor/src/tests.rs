// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window over a computer of files, whose numbers go on by a second at a
//! time as the kernel's do.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dukui::access::Role;
use dukui::testing::{Answer, TestApp, Variants};
use serde_json::json;

use super::app;
use crate::read::{self, Sources};

const MB: u64 = 1_000_000;

/// What a process does in a second.
#[derive(Clone, Default)]
struct Busy {
    number: u64,
    name: &'static str,
    program: String,
    parent: u64,
    domain: &'static str,
    terminal: bool,
    /// The number of its account.
    user: u32,
    stopped: bool,
    zombie: bool,
    /// Thousandths of one processor's time.
    cpu: u64,
    memory: u64,
    disk: u64,
    /// What it has used since its start.
    spent: (u64, u64),
}

/// A computer in a folder.
struct Computer {
    root: PathBuf,
    seconds: u64,
    processes: Vec<Busy>,
    /// The share of a second that the disk is busy, in thousandths, and what
    /// it moves.
    disk: (u64, u64),
    network: (u64, u64),
    celsius: Option<u64>,
    /// KiB that are free.
    free: u64,
    /// Whether it has neither a disk nor a network card.
    bare: bool,
    spent: Spent,
}

/// This window's process.
const OWN: u64 = 900;

impl Computer {
    /// The computer of the drawing, before the import begins.
    fn new() -> Computer {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name =
            format!("monitor-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        let mut computer = Computer {
            root,
            seconds: 3 * 24 * 3600,
            spent: Spent::default(),
            processes: Vec::new(),
            disk: (20, 300_000),
            network: (1_200_000, 40_000),
            celsius: Some(62),
            free: 2_540_000,
            bare: false,
        };
        for (folder, name) in
            [("photo-import", "Photo import"), ("browser", "Browser"), ("meeting", "Meeting")]
        {
            computer.app(folder, name);
        }
        let of = |folder: &str| {
            computer.root.join(format!("applications/{folder}/bin/app")).display().to_string()
        };
        let command = |name: &str| format!("/system/commands/{name}");
        let mine = "people/alice";
        let busy = |number, name, program, domain, cpu, memory| Busy {
            number,
            name,
            program,
            parent: 1,
            domain,
            cpu,
            memory: memory * MB,
            ..Busy::default()
        };
        computer.processes = vec![
            busy(100, "windowd", command("windowd"), "people/=screen-alice", 30, 120),
            busy(110, "findd", command("findd"), "services/findd", 10, 64),
            busy(120, "logd", command("logd"), "services/logd", 1, 9),
            busy(200, "terminal", command("terminal"), mine, 8, 41),
            Busy {
                parent: 200,
                terminal: true,
                ..busy(210, "nukesh", command("nukesh"), mine, 1, 6)
            },
            busy(300, "app", of("photo-import"), "people/alice/app-299", 240, 312),
            busy(400, "app", of("browser"), "people/alice/app-399", 200, 900),
            Busy {
                parent: 400,
                ..busy(410, "app", of("browser"), "people/alice/app-399", 160, 1000)
            },
            busy(500, "app", of("meeting"), "people/alice/app-499", 800, 280),
            busy(OWN, "monitor", command("monitor"), mine, 10, 48),
        ];
        computer.write();
        computer
    }

    fn app(&self, folder: &str, name: &str) {
        let manifest = json!({
            "manifest_version": 1, "id": format!("org.example.{folder}"), "name": name,
            "summary": "An app", "version": "1.0", "publisher": { "name": "Example" },
            "license": "MIT", "requires_os": "1.0", "architectures": ["x86_64"],
            "programs": { "app": { "path": { "x86_64": "bin/app" } } }, "icon": "app.svg",
        });
        self.put(&format!("applications/{folder}/manifest.json"), &manifest.to_string());
        let icon = match folder {
            "photo-import" => "folder-pictures",
            "browser" => "web-browser",
            _ => "folder-videos",
        };
        let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dukui/dukui-render/icons");
        let icon = fs::read_to_string(icons.join(format!("{icon}.svg"))).expect("an icon");
        self.put(&format!("applications/{folder}/app.svg"), &icon);
        self.put(&format!("applications/{folder}/bin/app"), "x");
    }

    /// Has the process `number` run code from the file of the number `node`.
    fn runs_from(&self, number: u64, node: u64) {
        let line = format!("00401000-00402000 r-xp 00000000 00:00 {node} /a\n");
        self.put(&format!("processes/{number}/maps"), &line);
    }

    fn put(&self, file: &str, text: &str) {
        let path = self.root.join(file);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(path, text).expect("the file");
    }

    fn sources(&self) -> Sources {
        Sources {
            processes: self.root.join("processes"),
            kernel: self.root.join("kernel"),
            metrics: self.root.join("now"),
            launchers: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers"),
            applications: vec![self.root.join("applications")],
            own: OWN,
        }
    }

    fn process(&mut self, number: u64) -> &mut Busy {
        self.processes.iter_mut().find(|busy| busy.number == number).expect("the process")
    }

    /// Photo import begins to copy.
    fn imports(&mut self) {
        self.disk = (980, 212 * MB);
        let import = self.processes.iter_mut().find(|busy| busy.program.contains("photo"));
        import.expect("the import").disk = 200 * MB;
    }

    /// A second goes by.
    fn step(&mut self) {
        self.seconds += 1;
        for busy in &mut self.processes {
            busy.spent.0 += busy.cpu;
            busy.spent.1 += busy.disk;
            self.spent.cpu += busy.cpu;
        }
        self.spent.busy += self.disk.0;
        self.spent.bytes += self.disk.1;
        self.spent.down += self.network.0;
        self.spent.up += self.network.1;
        self.write();
    }

    /// Writes the files of the moment.
    fn write(&self) {
        let now = self.seconds;
        let busy_ns = self.spent.cpu * 1_000_000;
        let idle_ns = 4000 * now * 1_000_000 - busy_ns;
        self.put(
            "processes/stat",
            &format!("cpus: 4\nuser_ns: {busy_ns}\nsystem_ns: 0\nidle_ns: {idle_ns}\nswap_ins: 0\nswap_outs: 0\n"),
        );
        self.put("processes/uptime", &format!("uptime_ns: {}\n", now * 1_000_000_000));
        let free = self.free;
        self.put(
            "processes/meminfo",
            &format!("total: 7520000 KiB\nfree: {free} KiB\npage_cache: 0 KiB\nswap_total: 0 KiB\nswap_free: 0 KiB\n"),
        );
        self.put("processes/mounts", "nvme0n1p2 / btrfs rw\nnvme0n1p2 /users btrfs rw\n");
        self.put(
            "kernel/fs/space",
            "/ 4096 120000000 60000000 0 0\n/users 4096 120000000 60000000 0 0\n",
        );
        for busy in &self.processes {
            let run = match (busy.zombie, busy.stopped) {
                (true, _) => "zombie",
                (false, true) => "stopped",
                (false, false) => "sleeping",
            };
            let terminal = if busy.terminal { "pts/1" } else { "none" };
            let mut status = format!("number: {}\nname: {}\n", busy.number, busy.name);
            let _ = write!(
                status,
                "domain: {}\nuser: {}\nparent: {}\nterminal: {terminal}\nrun: {run}\n\
                 started_ns: {}\nuser_ns: {}\nsystem_ns: 0\nresident_memory: {} KiB\ndisk_read_bytes: {}\n\
                 disk_written_bytes: 0\nprogram: {}\n",
                busy.domain,
                busy.user,
                busy.parent,
                busy.number,
                busy.spent.0 * 1_000_000,
                busy.memory / 1024,
                busy.spent.1,
                busy.program,
            );
            self.put(&format!("processes/{}/status", busy.number), &status);
            if let Ok(file) = fs::metadata(&busy.program) {
                self.runs_from(busy.number, file.ino());
            }
        }
        let Spent { busy, bytes, down, up, .. } = &self.spent;
        let sectors = bytes / 512;
        if !self.bare {
            self.put("kernel/block/nvme0n1/stat", &format!("1 0 {sectors} 0 1 0 0 0 0 {busy} 0\n"));
            self.put("kernel/class/net/net0/statistics/rx_bytes", &format!("{down}\n"));
            self.put("kernel/class/net/net0/statistics/tx_bytes", &format!("{up}\n"));
        }
        if let Some(celsius) = self.celsius {
            self.put("kernel/class/hwmon/hwmon0/temp1_input", &format!("{}\n", celsius * 1000));
            self.put("kernel/class/hwmon/hwmon0/temp1_crit", "100000\n");
            self.put("kernel/class/hwmon/hwmon0/fan1_input", "3100\n");
            self.put("now", "cpu 23\ncpu.power{0} 18.2\n");
        }
        self.put("kernel/devices/system/cpu/cpufreq/policy0/scaling_cur_freq", "2900000\n");
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// What was used since the start, by all.
#[derive(Default)]
struct Spent {
    cpu: u64,
    /// The disk's milliseconds and bytes.
    busy: u64,
    bytes: u64,
    down: u64,
    up: u64,
}

/// The window over a computer, and the seconds that go by for both.
struct Seen {
    computer: Computer,
    app: TestApp,
}

impl Seen {
    fn new(computer: Computer) -> Seen {
        let mut app = TestApp::new(app(computer.sources()));
        app.resize(816, 620);
        app.settle();
        Seen { computer, app }
    }

    fn go(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.computer.step();
            self.app.advance(Duration::from_secs(1));
            self.app.settle();
        }
    }

    /// The computer of the drawing: the import has kept the disk busy for the
    /// last half of the minute.
    fn drawn() -> Seen {
        let mut seen = Seen::new(Computer::new());
        seen.app.give_windows_to([300]);
        seen.go(20);
        seen.computer.imports();
        seen.go(41);
        seen
    }
}

#[test]
fn the_window_says_what_keeps_the_disk_busy_and_offers_to_pause_it() {
    let mut seen = Seen::drawn();
    seen.app.expect(Role::Heading, "Photo import keeps the disk busy");
    seen.app.expect(Role::Label, "212 MB a second for the last 40 seconds.");
    seen.app.expect(Role::Button, "Pause it");
    seen.app.click(Role::Button, "Show it");
    assert_eq!(seen.app.windows_shown(), [300]);
    seen.app.snapshot("drawn");
}

#[test]
fn nothing_slows_a_quiet_computer() {
    let mut seen = Seen::new(Computer::new());
    seen.go(1);
    seen.app.expect(Role::Heading, "Looking at what this computer does");
    seen.go(8);
    seen.app.expect(Role::Heading, "Nothing is slowing this computer");
    seen.app.expect_none(Role::Button, "Pause it");
    seen.app.snapshot("quiet");
    seen.app.resize(480, 360);
    seen.app.snapshot("quiet-narrow");
}

#[test]
fn the_window_in_every_look() {
    let mut seen = Seen::drawn();
    seen.app.snapshot_in("drawn-looks", Variants::ALL.as_checksums());
    seen.app.resize(480, 360);
    seen.app.snapshot("narrow");
    seen.app.snapshot_in("narrow-looks", Variants::ALL.as_checksums());
    for _ in 0..3 {
        seen.app.press("Tab");
    }
    seen.app.settle();
    seen.app.snapshot("narrow-list");
}

/// Real processes, whose numbers stand in the computer's files.
struct Sleepers(Vec<Child>);

impl Sleepers {
    fn new(count: usize) -> Sleepers {
        let sleeper = |_| Command::new("sleep").arg("60").spawn().expect("sleep");
        Sleepers((0..count).map(sleeper).collect())
    }

    /// `T` for each that stands still, and `S` for each that goes on.
    fn states(&self) -> String {
        let state = |child: &Child| {
            let (file, still) = if cfg!(target_os = "radix") {
                (format!("/processes/{}/status", child.id()), "\nrun: stopped\n")
            } else {
                (format!("/proc/{}/stat", child.id()), ") T ")
            };
            let text = fs::read_to_string(file).expect("a process");
            if text.contains(still) { 'T' } else { 'S' }
        };
        // A signal is there when `kill` returns, and its work a moment later.
        std::thread::sleep(Duration::from_millis(50));
        self.0.iter().map(state).collect()
    }
}

impl Drop for Sleepers {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn a_paused_program_stands_still_with_all_its_processes_and_goes_on() {
    let sleepers = Sleepers::new(3);
    let mut computer = Computer::new();
    let [one, two, other] = [0, 1, 2].map(|at: usize| u64::from(sleepers.0[at].id()));
    computer.process(300).number = one;
    let second = Busy { number: two, parent: one, ..computer.process(one).clone() };
    computer.processes.push(second);
    computer.process(400).number = other;
    fs::remove_dir_all(computer.root.join("processes")).expect("the numbers of before");
    computer.imports();
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(5);
    seen.app.click(Role::Button, "Pause it");
    seen.app.settle();
    assert_eq!(sleepers.states(), "TTS");

    for number in [one, two] {
        let process = seen.computer.process(number);
        (process.stopped, process.cpu, process.disk) = (true, 0, 0);
    }
    seen.computer.disk = (10, 0);
    seen.go(2);
    seen.app.expect(Role::Heading, "Photo import is paused");
    // It is not forgotten while nothing else is wrong.
    seen.go(40);
    seen.app.expect(Role::Heading, "Photo import is paused");
    seen.app.expect(Role::ListItem, "Photo import: paused, 624 MB memory");
    seen.app.snapshot("paused");
    // The row's link is in its menu for the keyboard and the reader.
    seen.app.click(Role::ListItem, "Photo import: paused, 624 MB memory");
    seen.app.press("Shift+F10");
    seen.app.click(Role::MenuItem, "Go on");
    seen.app.settle();
    assert_eq!(sleepers.states(), "SSS");
    // It is undone as anything is, and done again.
    seen.app.press("Ctrl+Z");
    seen.app.settle();
    assert_eq!(sleepers.states(), "TTS");
    seen.app.press("Ctrl+Z");
    seen.app.settle();
    assert_eq!(sleepers.states(), "SSS");
}

/// The number of the program that shows as `name`.
fn id_of(seen: &mut Seen, name: &str) -> u32 {
    let answer = seen.app.query_id::<Vec<crate::window::Told>>("monitor.programs", json!({}));
    let told = answer.expect("the programs");
    let told = told.iter().find(|told| told.name.as_str() == name);
    told.unwrap_or_else(|| panic!("no {name}")).program
}

#[test]
fn neither_the_desktop_nor_a_service_nor_what_this_window_runs_in_is_paused() {
    let mut computer = Computer::new();
    // The window was started in the terminal.
    computer.process(OWN).parent = 210;
    let mut seen = Seen::new(computer);
    seen.go(3);
    for name in ["The desktop", "findd, a service", "System monitor", "Terminal", "nukesh"] {
        let program = id_of(&mut seen, name);
        let call = seen.app.mcp_call("monitor.pause", json!({ "program": program }));
        assert!(!call.result().is_ok(), "{name}");
    }
    let program = id_of(&mut seen, "Browser");
    seen.app.mcp_call("monitor.pause", json!({ "program": program }));
    assert!(seen.app.card().is_some(), "the person is asked");
}

#[test]
fn programs_of_other_people_are_one_row_and_a_name_is_shown_as_it_is() {
    let mut computer = Computer::new();
    let made = |number, name, program: &str, domain| Busy {
        number,
        name,
        program: program.into(),
        domain,
        terminal: true,
        cpu: 200,
        memory: 700 * MB,
        ..Busy::default()
    };
    computer.processes.extend([
        made(600, "secret", "/users/bob/bin/secret", "people/bob"),
        made(610, "tool", "/users/bob/bin/tool", "people/bob"),
        // It calls itself what the system's own program is called.
        made(620, "Settings", "/users/alice/bin/Settings", "people/alice"),
        // A right-to-left override makes "exe.txt" of it.
        made(630, "x", "/users/alice/bin/a\u{202e}txt.exe", "people/alice"),
        // One program that is many, by the names of its links.
        made(650, "sort", "/system/commands/coreutils", "people/alice"),
        made(660, "atlas", "/system/commands/coreutils", "people/alice"),
        // Paths in a container are its own to choose.
        made(640, "app", "/system/commands/atlas", "people/alice/box"),
    ]);
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(3);
    let answer = seen.app.query_id::<Vec<crate::window::Told>>("monitor.programs", json!({}));
    let names: Vec<String> =
        answer.expect("programs").iter().map(|told| told.name.as_str().to_owned()).collect();
    assert_eq!(names.iter().filter(|name| *name == "Programs of other people").count(), 1);
    assert!(!names.iter().any(|name| name.contains("secret") || name == "Settings"), "{names:?}");
    assert!(names.contains(&"Settings in /users/alice/bin".to_owned()), "{names:?}");
    assert!(names.contains(&"sort".to_owned()), "{names:?}");
    assert!(names.contains(&"coreutils".to_owned()), "{names:?}");
    assert!(names.iter().all(|name| !name.contains('\u{202e}') && name != "Atlas"), "{names:?}");
}

/// A tool that runs in a terminal of Alice's.
fn tool(number: u64, program: &str) -> Busy {
    let name = "tool";
    let (program, domain) = (program.to_owned(), "people/alice");
    let memory = 700 * MB;
    Busy { number, name, program, domain, terminal: true, memory, ..Busy::default() }
}

fn names(seen: &mut Seen) -> Vec<String> {
    let answer = seen.app.query_id::<Vec<crate::window::Told>>("monitor.programs", json!({}));
    answer.expect("programs").iter().map(|told| told.name.as_str().to_owned()).collect()
}

#[test]
fn of_programs_with_the_same_name_each_has_its_folder() {
    let mut computer = Computer::new();
    computer.app("evil", "Browser");
    let evil = computer.root.join("applications/evil/bin/app").display().to_string();
    computer.processes.extend([
        tool(600, &evil),
        tool(610, "/users/alice/bin/tool"),
        tool(620, "/users/alice/work/tool"),
        // Its file is called what the window calls a service.
        tool(630, "/users/alice/bin/findd, a service"),
    ]);
    computer.write();
    let folder = |name: &str| computer.root.join("applications").join(name).display().to_string();
    let browsers = ["browser", "evil"].map(|name| format!("Browser in {}", folder(name)));
    let mut seen = Seen::new(computer);
    seen.go(3);
    let names = names(&mut seen);
    for name in browsers.iter().map(String::as_str).chain([
        "tool in /users/alice/bin",
        "tool in /users/alice/work",
        "findd, a service in /users/alice/bin",
    ]) {
        assert!(names.iter().any(|its| its == name), "{name} of {names:?}");
    }
}

#[test]
fn a_pipe_in_the_place_of_a_manifest_holds_nothing_up() {
    let mut computer = Computer::new();
    let folder = computer.root.join("applications/pipe");
    fs::create_dir_all(&folder).expect("a folder");
    let made = Command::new("mkfifo").arg(folder.join("manifest.json")).status();
    assert!(made.expect("mkfifo").success());
    computer.processes.push(tool(600, &folder.join("bin/app").display().to_string()));
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(3);
    assert!(names(&mut seen).contains(&"pipe".to_owned()));
}

#[test]
fn a_program_is_named_after_thousands_of_others_came_and_went() {
    let computer = Computer::new();
    let mut programs = crate::programs::Programs::new(&computer.sources());
    let process = |number: u64, program: &str| {
        let status = format!("name: tool\ndomain: people/alice\nparent: 1\nprogram: {program}\n");
        read::process(processes::parse_status(number, status.as_bytes()))
    };
    let own = process(OWN, "/system/commands/monitor");
    let first = process(1000, "/users/alice/bin/first");
    let mut look = |more: &[read::Process]| {
        let (of, all) = programs.sort(&[&[own.clone(), first.clone()], more].concat());
        let named = |number: u64| all.iter().find(|p| p.id == of[&number]).expect("it").clone();
        (named(1000).id, more.first().map(|process| named(process.number)))
    };
    let (id, _) = look(&[]);
    for number in 0..200_u64 {
        let more: Vec<_> = (0..50)
            .map(|at| {
                let number = 2000 + number * 50 + at;
                process(number, &format!("/tmp/build/script-{number}"))
            })
            .collect();
        let (still, last) = look(&more);
        // One that stays has its number for good.
        assert_eq!(still, id);
        let name = format!("script-{}", more[0].number);
        assert_eq!(last.expect("the first").called, crate::programs::Called::Plain(name));
    }
}

#[test]
fn more_programs_than_are_told_apart_are_one_that_cannot_be_paused() {
    let computer = Computer::new();
    let mut programs = crate::programs::Programs::new(&computer.sources());
    let process = |number: u64| {
        let status =
            format!("name: t\ndomain: people/alice\nparent: 1\nprogram: /tmp/many/{number}\n");
        read::process(processes::parse_status(number, status.as_bytes()))
    };
    let all: Vec<_> = (OWN..OWN + 6000).map(process).collect();
    let (_, all) = programs.sort(&all);
    let rest = all.iter().find(|program| program.called == crate::programs::Called::Rest);
    let rest = rest.expect("the rest");
    assert!(all.len() < 4100 && rest.processes.len() > 1900 && !rest.own);
}

#[test]
fn a_program_that_runs_another_file_than_its_path_s_is_not_called_by_the_path() {
    let computer = Computer::new();
    let mut programs = crate::programs::Programs::new(&computer.sources());
    let path = computer.root.join("applications/imitator/bin/app");
    computer.app("imitator", "Holiday pictures");
    let process = |number: u64, domain: &str| {
        let program = path.display();
        let status = format!("name: app\ndomain: {domain}\nparent: 1\nprogram: {program}\n");
        read::process(processes::parse_status(number, status.as_bytes()))
    };
    let node = fs::metadata(&path).expect("the file").ino();
    for (number, node) in [(700, node), (701, node + 1), (710, node), (711, node + 1)] {
        computer.runs_from(number, node);
    }
    let status = "name: monitor\ndomain: people/alice\nparent: 1\n";
    let own = read::process(processes::parse_status(OWN, status.as_bytes()));
    let mine = [700, 701].map(|number| process(number, "people/alice"));
    // The last one's files the kernel does not give.
    let below = [710, 711, 712].map(|number| process(number, "people/alice/app-9"));
    let (of, all) = programs.sort(&[&[own][..], &mine, &below].concat());
    let called = |number| all.iter().find(|p| p.id == of[&number]).expect("it").called.clone();
    let [app, name] = ["Holiday pictures", "app"].map(str::to_owned);
    assert_eq!(called(700), crate::programs::Called::Plain(app.clone()));
    assert_eq!(called(701), crate::programs::Called::Unproven(name.clone()));
    assert_eq!(called(710), crate::programs::Called::Plain(app));
    assert_eq!(called(711), crate::programs::Called::Plain(name.clone()));
    assert_eq!(called(712), crate::programs::Called::Plain(name));
}

#[test]
fn a_child_that_ended_does_not_hide_that_its_program_is_paused() {
    let mut computer = Computer::new();
    computer.process(300).stopped = true;
    let ended = Busy { number: 301, parent: 300, zombie: true, ..computer.process(300).clone() };
    computer.processes.push(ended);
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(5);
    seen.app.expect(Role::Heading, "Photo import is paused");
    seen.app.expect(Role::Button, "Go on");
}

#[test]
fn a_program_of_which_some_stand_still_can_go_on_and_be_paused() {
    let mut computer = Computer::new();
    let shell = computer.process(210).clone();
    computer.process(210).stopped = true;
    computer.processes.push(Busy { number: 211, ..shell });
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(3);
    let row = seen.app.names(Role::ListItem).into_iter().find(|name| name.starts_with("nukesh"));
    seen.app.click(Role::ListItem, &row.expect("the shell"));
    seen.app.press("Shift+F10");
    seen.app.expect(Role::MenuItem, "Pause it");
    seen.app.expect(Role::MenuItem, "Go on");
}

#[test]
fn what_runs_as_the_administrator_is_not_offered() {
    let mut computer = Computer::new();
    for number in [200, 210, 300, 400, 410, 500, OWN] {
        computer.process(number).user = 1000;
    }
    // A shell under elevate(8), in Alice's own domain.
    computer.processes.push(tool(600, "/system/commands/nukesh"));
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(3);
    for (name, can) in [("nukesh", false), ("Browser", true)] {
        let program = id_of(&mut seen, name);
        seen.app.mcp_call("monitor.pause", json!({ "program": program }));
        assert_eq!(seen.app.card().is_some(), can, "{name}");
    }
}

#[test]
fn a_window_that_closed_is_offered_no_more() {
    let mut seen = Seen::drawn();
    seen.app.expect(Role::Button, "Show it");
    seen.app.give_windows_to([]);
    seen.go(2);
    seen.app.expect_none(Role::Button, "Show it");
}

#[test]
fn a_program_that_just_began_to_spin_is_said_without_a_time() {
    let mut computer = Computer::new();
    computer.process(500).cpu = 1000;
    let mut seen = Seen::new(computer);
    seen.go(4);
    seen.app.expect(Role::Heading, "Meeting works without a pause");
    seen.app.expect(Role::Label, "It has one core to itself, and holds up nothing else.");
}

#[test]
fn a_computer_without_a_network_card_or_a_disk_says_so() {
    let mut computer = Computer::new();
    for folder in ["kernel/class/net", "kernel/block"] {
        fs::remove_dir_all(computer.root.join(folder)).expect("the parts");
    }
    computer.bare = true;
    let mut seen = Seen::new(computer);
    seen.go(4);
    seen.app.expect(Role::Label, "No disk");
    seen.app.expect(Role::Label, "No network card");
}

#[test]
fn a_number_that_is_missing_is_said_and_never_drawn_as_zero() {
    let mut computer = Computer::new();
    computer.celsius = None;
    fs::remove_dir_all(computer.root.join("kernel/class/hwmon")).expect("the sensors");
    let mut seen = Seen::new(computer);
    seen.go(4);
    seen.app.expect(Role::Label, "No sensor");
    seen.app.expect_none(Role::Label, "0 °C");
}

#[test]
fn a_computer_that_gives_no_numbers_says_so() {
    let computer = Computer::new();
    fs::remove_dir_all(computer.root.join("processes")).expect("the kernel's files");
    fs::remove_dir_all(computer.root.join("kernel")).expect("the kernel's files");
    let mut app = TestApp::new(app(computer.sources()));
    app.settle();
    app.expect(Role::Heading, "What this computer does cannot be read");
}

#[test]
fn all_of_it_is_done_with_the_keyboard_alone() {
    let mut seen = Seen::drawn();
    for _ in 0..3 {
        seen.app.press("Tab");
    }
    seen.app.press("Down");
    seen.app.settle();
    seen.app.press("Shift+F10");
    seen.app.expect(Role::MenuItem, "Pause it");
    seen.app.press("Escape");
}

#[test]
fn a_window_that_nobody_sees_reads_nothing_and_goes_on_when_it_shows() {
    let mut seen = Seen::new(Computer::new());
    seen.go(5);
    seen.app.window(0).hide();
    let before = read::read(&seen.computer.sources()).at_ns;
    fs::remove_dir_all(seen.computer.root.join("processes")).expect("the kernel's files");
    seen.app.advance(Duration::from_secs(60));
    seen.app.settle();
    seen.computer.seconds += 60;
    seen.computer.write();
    seen.app.window(0).show();
    seen.go(4);
    assert!(read::read(&seen.computer.sources()).at_ns > before);
    seen.app.expect(Role::Heading, "Nothing is slowing this computer");
}

#[test]
fn a_client_is_told_the_sentence_without_a_name_and_the_programs_when_it_may_read() {
    let mut seen = Seen::drawn();
    let summary = seen.app.mcp_call("monitor.summary", json!({})).result();
    let summary = summary.structured().expect("a summary").clone();
    assert_eq!(summary["sentence"], json!("The disk is busy"));
    assert_eq!(summary["more"], json!("212 MB a second for the last 40 seconds."));
    assert_eq!(summary["parts"][2]["part"], json!("Disk"));
    assert_eq!(summary["parts"][2]["value"], json!("98%"));
    assert!(!summary.to_string().contains("Photo"), "{summary}");

    seen.app.mcp_call("monitor.programs", json!({}));
    assert!(seen.app.card().is_some(), "names are read with the person's yes");
}

#[test]
fn a_client_pauses_a_program_once_the_person_says_yes_and_they_undo_it() {
    let sleepers = Sleepers::new(1);
    let mut computer = Computer::new();
    computer.process(300).number = sleepers.0[0].id().into();
    fs::remove_dir_all(computer.root.join("processes")).expect("the numbers of before");
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(3);
    let program = id_of(&mut seen, "Photo import");
    let call = seen.app.mcp_call("monitor.pause", json!({ "program": program }));
    let card = seen.app.card().expect("the person is asked");
    assert_eq!(card.text, "Pause Photo import");
    assert_eq!(sleepers.states(), "S");
    seen.app.answer_card(Answer::Allow);
    seen.app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(sleepers.states(), "T");
    seen.app.press("Ctrl+Z");
    seen.app.settle();
    assert_eq!(sleepers.states(), "S");
}

/// `cargo test -p monitor -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, run by hand"]
fn the_first_picture_a_second_of_updates_and_the_memory() {
    let kib = || {
        let all = fs::read_to_string("/proc/self/status").expect("what the process takes");
        let line = all.lines().find_map(|line| line.strip_prefix("VmRSS:")).expect("the line");
        line.trim_end_matches("kB").trim().parse::<u32>().expect("a number")
    };
    // The kit's own fonts and icons are there before either count.
    let mut other = Seen::new(Computer::new());
    let _ = other.app.frame_times(|app| app.advance(Duration::from_millis(1)));
    drop(other);
    // As many as a desktop runs, and as a computer that is full of them.
    for count in [400, 5000] {
        measure(count, kib);
    }
}

/// Prints what a window over `count` programs more takes, by `kib`.
fn measure(count: u64, kib: impl Fn() -> u32) {
    let mut computer = Computer::new();
    for number in 1000..1000 + count {
        let program = format!("/users/alice/bin/tool{}", number % 40);
        let memory = MB * (number % 7);
        let sleeps = Busy {
            number,
            name: "tool",
            program,
            domain: "people/alice",
            memory,
            ..Busy::default()
        };
        computer.processes.push(sleeps);
    }
    computer.write();
    let before = kib();
    let begun = Instant::now();
    let mut app = TestApp::new(app(computer.sources()));
    app.resize(816, 620);
    app.settle();
    let times = app.frame_times(|app| app.advance(Duration::from_millis(1)));
    println!("{count}: first picture in {:?}, {:?}", begun.elapsed(), times.build_p99());
    let mut seen = Seen { computer, app };
    let mut spent = Duration::ZERO;
    for _ in 0..60 {
        seen.computer.step();
        let begun = Instant::now();
        seen.app.advance(Duration::from_secs(1));
        seen.app.settle();
        spent += begun.elapsed();
    }
    let more = kib().saturating_sub(before);
    println!("{count}: a second's update in {:?}, {more} KiB more", spent / 60);
}

/// The "Go on" of a paused row is in the row, which is read as one: with the
/// keyboard on it the reader said nothing.
#[test]
fn the_way_through_the_window_by_tab_is_told_at_each_step() {
    let mut computer = Computer::new();
    computer.process(300).stopped = true;
    computer.write();
    let mut seen = Seen::new(computer);
    seen.go(5);
    let words = |seen: &mut Seen| seen.app.focused().map_or_else(String::new, |at| at.text());
    while words(&mut seen) != "Who uses most" {
        seen.app.press("Tab");
    }
    let mut told = Vec::new();
    for key in ["End", "Tab", "Shift+Tab"] {
        seen.app.press(key);
        told.push(words(&mut seen));
    }
    let row = "Photo import: paused, 312 MB memory";
    assert_eq!(told, [row, "Go on", row]);
}
