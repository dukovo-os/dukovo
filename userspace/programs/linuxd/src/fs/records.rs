// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the kernel says of a process, as values: its `status`, the
//! lines of its `threads` and the lines of its `files` (radix-proc(5)),
//! read once so that the text generators of [`super::task`] never meet
//! the kernel's format.
//!
//! A key the kernel leaves out (a process that is not a POSIX process
//! has no `parent`) reads as 0 or as nothing, as `ps(1)` shows it.

use super::text::{number, pairs, unescape, value, word};

/// What a process or thread is doing, as Linux's `State:` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Running or ready to run (`R`).
    Running,
    /// Waiting for something (`S`).
    Sleeping,
    /// Waiting for a disk (`D`).
    Disk,
    /// Stopped by a signal (`T`).
    Stopped,
    /// Ended, and its parent has not waited for it (`Z`).
    Zombie,
    /// A thread that has ended (`X`).
    Dead,
}

impl State {
    /// The state the kernel's `run` names: a thread that is new is
    /// ready to run.
    fn of(run: &str) -> State {
        match run {
            "running" | "new" => State::Running,
            "disk" => State::Disk,
            "stopped" => State::Stopped,
            "zombie" => State::Zombie,
            "dead" => State::Dead,
            _ => State::Sleeping,
        }
    }

    /// The letter of `/proc/<n>/stat`, and the first of `status`'s.
    pub fn letter(self) -> char {
        match self {
            State::Running => 'R',
            State::Sleeping => 'S',
            State::Disk => 'D',
            State::Stopped => 'T',
            State::Zombie => 'Z',
            State::Dead => 'X',
        }
    }

    /// The words after the letter in `status`.
    pub fn words(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Sleeping => "sleeping",
            State::Disk => "disk sleep",
            State::Stopped => "stopped",
            State::Zombie => "zombie",
            State::Dead => "dead",
        }
    }
}

/// A scheduling policy, with Linux's number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// SCHED_OTHER.
    Other,
    /// SCHED_FIFO.
    Fifo,
    /// SCHED_RR.
    RoundRobin,
    /// SCHED_BATCH.
    Batch,
    /// SCHED_IDLE.
    Idle,
}

impl Policy {
    fn of(name: &str) -> Policy {
        match name {
            "fifo" => Policy::Fifo,
            "round_robin" => Policy::RoundRobin,
            "batch" => Policy::Batch,
            "idle" => Policy::Idle,
            _ => Policy::Other,
        }
    }

    /// Linux's number for the policy (`sched.h`).
    pub fn number(self) -> u32 {
        match self {
            Policy::Other => 0,
            Policy::Fifo => 1,
            Policy::RoundRobin => 2,
            Policy::Batch => 3,
            Policy::Idle => 5,
        }
    }

    /// `/proc/<n>/stat`'s priority: 20 and the nice level for the
    /// policies of ordinary programs, and -1 less the real-time priority
    /// for the real-time ones.
    pub fn stat_priority(self, priority: u64, nice: i64) -> i64 {
        match self {
            Policy::Fifo | Policy::RoundRobin => {
                i64::try_from(priority).map_or(i64::MIN, |priority| -1 - priority)
            }
            _ => 20 + nice,
        }
    }
}

/// A process: the keys of its `status` that Linux's files show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    /// Its number.
    pub number: u64,
    /// Its name.
    pub name: String,
    /// What it is doing.
    pub state: State,
    /// How many threads it has.
    pub threads: u64,
    /// The memory no file backs, in KiB.
    pub anonymous_kib: u64,
    /// The memory its page tables take, in KiB.
    pub page_tables_kib: u64,
    /// The user it acts for.
    pub user: u32,
    /// The group it acts for.
    pub group: u32,
    /// Its parent's number.
    pub parent: u64,
    /// Its process group's number.
    pub process_group: u64,
    /// Its session's number.
    pub session: u64,
    /// The number *n* of its terminal, `pts/`*n*, if it has one.
    pub terminal: Option<u32>,
    /// The number of its terminal's foreground process group.
    pub terminal_group: Option<u64>,
    /// When it started, in nanoseconds since the kernel did.
    pub started_ns: u64,
    /// The CPU time of its threads in user mode.
    pub user_ns: u64,
    /// The CPU time of its threads in the kernel.
    pub system_ns: u64,
    /// Its first thread's scheduling.
    pub policy: Policy,
    /// The real-time priority.
    pub priority: u64,
    /// The nice level.
    pub nice: i64,
    /// The memory mapped, in KiB.
    pub virtual_kib: u64,
    /// The part of the memory mapped that is in memory, in KiB.
    pub resident_kib: u64,
    /// Page faults that read no disk.
    pub minor_faults: u64,
    /// Page faults that read one.
    pub major_faults: u64,
    /// Times its threads gave up the CPU to wait.
    pub voluntary_switches: u64,
    /// Times another thread was given the CPU.
    pub involuntary_switches: u64,
    /// Its working directory, if it said.
    pub directory: Option<Vec<u8>>,
    /// The path of its program, if the kernel says.
    pub program: Option<Vec<u8>>,
    /// Its Linux credentials inside its user map, for a process in one.
    pub linux: Option<Linux>,
}

/// The Linux credentials of a process in a user map, inside the map, as
/// the kernel's `linux_` keys give them (radix-proc(5)).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Linux {
    /// Its users: real, effective, saved and file system.
    pub users: [u32; 4],
    /// Its groups, in the same order.
    pub groups: [u32; 4],
    /// Its other groups.
    pub other_groups: Vec<u32>,
    /// Its capability sets: inheritable, permitted, effective, bounding
    /// and ambient.
    pub capabilities: [u64; 5],
}

impl Linux {
    /// The keys' names of the capability sets, in the order of
    /// [`Linux::capabilities`].
    const SETS: [&'static str; 5] = [
        "linux_inheritable",
        "linux_permitted",
        "linux_effective",
        "linux_bounding",
        "linux_ambient",
    ];

    /// The credentials `status` gives, if it gives them.
    fn parse(status: &[u8]) -> Option<Linux> {
        let ids = |key: &str| -> Option<[u32; 4]> {
            let mut out = [0; 4];
            let mut words = word(status, key)?.split(' ');
            for id in &mut out {
                *id = words.next()?.parse().ok()?;
            }
            Some(out)
        };
        let mut capabilities = [0; 5];
        for (set, key) in capabilities.iter_mut().zip(Linux::SETS) {
            *set = u64::from_str_radix(word(status, key)?, 16).ok()?;
        }
        let other_groups = word(status, "linux_other_groups")
            .unwrap_or_default()
            .split(' ')
            .filter_map(|group| group.parse().ok())
            .collect();
        Some(Linux {
            users: ids("linux_users")?,
            groups: ids("linux_groups")?,
            other_groups,
            capabilities,
        })
    }
}

impl Process {
    /// The process `status` describes.
    pub fn parse(status: &[u8]) -> Process {
        let count = |key: &str| number(status, key).unwrap_or(0);
        let run = word(status, "run").unwrap_or("sleeping");
        let terminal = word(status, "terminal").and_then(|name| name.strip_prefix("pts/"));
        Process {
            number: count("number"),
            name: String::from_utf8_lossy(&unescape(value(status, "name").unwrap_or_default()))
                .into_owned(),
            // `run`, not `state`: a POSIX process that has exited is a
            // zombie only once its parent can wait for it (ADR 0927).
            state: State::of(run),
            threads: count("threads"),
            // The kernel counts pages of 4 KiB.
            anonymous_kib: count("anonymous_memory") * 4,
            page_tables_kib: count("page_tables") * 4,
            user: u32::try_from(count("user")).unwrap_or(0),
            group: u32::try_from(count("user_group")).unwrap_or(0),
            parent: count("parent"),
            process_group: count("group"),
            session: count("session"),
            terminal: terminal.and_then(|number| number.parse().ok()),
            terminal_group: number(status, "terminal_group"),
            started_ns: count("started_ns"),
            user_ns: count("user_ns"),
            system_ns: count("system_ns"),
            policy: Policy::of(word(status, "policy").unwrap_or("other")),
            priority: count("priority"),
            nice: word(status, "nice").and_then(|nice| nice.parse().ok()).unwrap_or(0),
            virtual_kib: count("virtual_memory"),
            resident_kib: count("resident_memory"),
            minor_faults: count("minor_faults"),
            major_faults: count("major_faults"),
            voluntary_switches: count("voluntary_switches"),
            involuntary_switches: count("involuntary_switches"),
            directory: value(status, "directory").map(unescape),
            program: value(status, "program").map(unescape),
            linux: Linux::parse(status),
        }
    }
}

/// A thread: a line of `/processes/<n>/threads`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// Its number.
    pub number: u64,
    /// What it is doing.
    pub state: State,
    /// The CPU it last ran on.
    pub cpu: u64,
    /// Its CPU time in user mode.
    pub user_ns: u64,
    /// Its CPU time in the kernel.
    pub system_ns: u64,
    /// Times it gave up the CPU to wait.
    pub voluntary_switches: u64,
    /// Times another thread was given the CPU.
    pub involuntary_switches: u64,
    /// Its scheduling policy.
    pub policy: Policy,
    /// Its real-time priority.
    pub priority: u64,
    /// Its nice level.
    pub nice: i64,
    /// Its seccomp mode, as Linux numbers it (0 off, 1 strict, 2 filter),
    /// and the filters along its chain (ADR 0623).
    pub seccomp: (u8, u32),
    /// Whether it has `no_new_privs`.
    pub no_new_privs: bool,
    /// Its name.
    pub name: String,
}

/// A thread's `seccomp` field: `off`, `strict` or `filter:<filters>`.
fn seccomp_of(field: Option<&str>) -> (u8, u32) {
    match field {
        Some("strict") => (1, 0),
        Some(filter) => match filter.strip_prefix("filter:") {
            Some(count) => (2, count.parse().unwrap_or(0)),
            None => (0, 0),
        },
        None => (0, 0),
    }
}

impl Thread {
    /// The thread `line` describes.
    pub fn parse(line: &[u8]) -> Option<Thread> {
        let (fields, name) = pairs(line, "name");
        let field = |key: &str| fields.iter().find(|(name, _)| *name == key).map(|(_, v)| *v);
        let count = |key: &str| field(key).and_then(|v| v.parse().ok()).unwrap_or(0);
        Some(Thread {
            number: field("number")?.parse().ok()?,
            state: State::of(field("run")?),
            cpu: count("cpu"),
            user_ns: count("user_ns"),
            system_ns: count("system_ns"),
            voluntary_switches: count("voluntary_switches"),
            involuntary_switches: count("involuntary_switches"),
            policy: Policy::of(field("policy").unwrap_or("other")),
            priority: count("priority"),
            nice: field("nice").and_then(|nice| nice.parse().ok()).unwrap_or(0),
            seccomp: seccomp_of(field("seccomp")),
            no_new_privs: field("no_new_privs") == Some("yes"),
            name: String::from_utf8_lossy(&name.unwrap_or_default()).into_owned(),
        })
    }
}

/// A file descriptor: a line of `/processes/<n>/files` that names one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    /// The descriptor's number.
    pub fd: u32,
    /// What it holds: `file`, `directory`, `char`, `pipe`, `socket` and
    /// the others of radix-proc(5).
    pub kind: String,
    /// The node number of its file.
    pub id: u64,
    /// Whether it reads and writes, as its link's mode shows.
    pub access: (bool, bool),
    /// The path it was opened by, or a pipe's or socket's name.
    pub path: Option<Vec<u8>>,
}

impl Descriptor {
    /// The descriptor `line` describes: none for the line of a slot that
    /// is not one.
    pub fn parse(line: &[u8]) -> Option<Descriptor> {
        let (fields, path) = pairs(line, "path");
        let field = |key: &str| fields.iter().find(|(name, _)| *name == key).map(|(_, v)| *v);
        Some(Descriptor {
            fd: field("fd")?.parse().ok()?,
            kind: field("kind")?.to_string(),
            id: field("id").and_then(|id| id.parse().ok()).unwrap_or(0),
            access: match field("access") {
                Some("r") => (true, false),
                Some("w") => (false, true),
                Some("-") => (false, false),
                // An object that is no file has none: an event descriptor
                // or a timer, which Linux opens to read and write.
                _ => (true, true),
            },
            path,
        })
    }

    /// What `/proc/<n>/fd/<fd>` links to: the path, `pipe:[n]` or
    /// `socket:[n]` as Linux names them, and `anon_inode:[kind]` for a
    /// file that has no path.
    pub fn target(&self) -> Vec<u8> {
        match (self.kind.as_str(), &self.path) {
            ("pipe", _) => format!("pipe:[{}]", self.id).into_bytes(),
            ("socket", _) => format!("socket:[{}]", self.id).into_bytes(),
            (_, Some(path)) => path.clone(),
            (kind, None) => format!("anon_inode:[{kind}]").into_bytes(),
        }
    }
}

/// Whether `name` is the target of a descriptor's link that has no path
/// ([`Descriptor::target`]), which a walk that follows such a link looks
/// up in the process's `fd` folder.
pub fn pathless_target(name: &str) -> bool {
    ["pipe:[", "socket:[", "anon_inode:"].iter().any(|kind| name.starts_with(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "number: 9\nname: nu kesh\nstate: running\nthreads: 2\n\
        anonymous_memory: 212 pages\npage_tables: 11 pages\ndomain: system\n\
        kernel_memory: 40960 bytes\nuser: 1000\nuser_group: 100\nparent: 1\n\
        group: 9\nsession: 9\nterminal: pts/3\nterminal_group: 9\nrun: sleeping\n\
        started_ns: 1832004113\ncpu_ns: 41202770\nuser_ns: 30419008\n\
        system_ns: 10783762\npolicy: round_robin\npriority: 5\nnice: -3\n\
        virtual_memory: 9416 KiB\nresident_memory: 3104 KiB\nminor_faults: 811\n\
        major_faults: 37\nvoluntary_switches: 64\ninvoluntary_switches: 3\ntraced: no\n\
        directory: /home/a\\012b\n";

    #[test]
    fn a_status_is_read_by_key() {
        let process = Process::parse(STATUS.as_bytes());
        assert_eq!(process.number, 9);
        assert_eq!(process.name, "nu kesh");
        assert_eq!(process.state, State::Sleeping);
        assert_eq!((process.user, process.group), (1000, 100));
        assert_eq!(process.anonymous_kib, 848);
        assert_eq!(process.page_tables_kib, 44);
        assert_eq!(process.terminal, Some(3));
        assert_eq!(process.terminal_group, Some(9));
        assert_eq!((process.policy, process.priority, process.nice), (Policy::RoundRobin, 5, -3));
        assert_eq!(process.directory.as_deref(), Some(&b"/home/a\nb"[..]));
        assert_eq!(process.program, None);
    }

    #[test]
    fn a_status_without_posix_keys_reads_as_zeros() {
        let process = Process::parse(b"number: 2\nname: spark\nstate: running\nthreads: 1\n");
        assert_eq!((process.parent, process.process_group, process.session), (0, 0, 0));
        assert_eq!(process.terminal, None);
        assert_eq!(process.state, State::Sleeping);
    }

    #[test]
    fn an_exited_process_is_a_zombie_once_its_run_says_so() {
        let process =
            Process::parse(b"number: 5\nname: x\nstate: exited\ncode: 0x0\nrun: zombie\n");
        assert_eq!(process.state, State::Zombie);
        // Exited, and its parent not yet told: still running its end.
        let process =
            Process::parse(b"number: 5\nname: x\nstate: exited\ncode: 0x0\nrun: running\n");
        assert_eq!(process.state, State::Running);
    }

    #[test]
    fn threads_are_read_a_line_each() {
        let text = "number=9 run=running cpu=2 user_ns=5 system_ns=6 voluntary_switches=7 \
            involuntary_switches=8 policy=other priority=0 nice=0 name=main\n\
            number=10 run=sleeping cpu=1 user_ns=1 system_ns=2 voluntary_switches=3 \
            involuntary_switches=4 policy=batch priority=0 nice=5 waits=futex name=a b\n";
        let threads: Vec<Thread> =
            text.lines().filter_map(|line| Thread::parse(line.as_bytes())).collect();
        assert_eq!(threads.len(), 2);
        assert_eq!((threads[0].number, threads[0].state, threads[0].cpu), (9, State::Running, 2));
        assert_eq!(threads[1].name, "a b");
        assert_eq!((threads[1].policy, threads[1].nice), (Policy::Batch, 5));
        // A kernel before seccomp's fields: none.
        assert_eq!((threads[0].seccomp, threads[0].no_new_privs), ((0, 0), false));
    }

    #[test]
    fn a_threads_seccomp_is_read_as_linux_numbers_its_modes() {
        let line = |seccomp: &str, nnp: &str| {
            let text =
                format!("number=9 run=running seccomp={seccomp} no_new_privs={nnp} name=m\n");
            let thread = Thread::parse(text.trim_end().as_bytes()).unwrap();
            (thread.seccomp, thread.no_new_privs)
        };
        assert_eq!(line("off", "no"), ((0, 0), false));
        assert_eq!(line("strict", "yes"), ((1, 0), true));
        assert_eq!(line("filter:3", "yes"), ((2, 3), true));
    }

    #[test]
    fn descriptors_become_the_links_linux_shows() {
        let text = "slot=1 kind=thread rights=read+control\n\
            fd=0 kind=char access=rw id=30 size=0 fs=dev mount=7 rights=read offset=0 \
            path=/devices/pts/0\n\
            fd=3 kind=file access=r id=1201 size=5 fs=tmpfs mount=3 rights=read \
            path=/home/my file\n\
            fd=4 kind=pipe access=r id=77 size=0 fs=pipefs mount=2 rights=read path=pipe\n\
            fd=5 kind=socket access=rw id=78 rights=read\n\
            fd=6 kind=eventfd rights=read\n";
        let descriptors: Vec<Descriptor> =
            text.lines().filter_map(|line| Descriptor::parse(line.as_bytes())).collect();
        let targets: Vec<(u32, String)> =
            descriptors.iter().map(|d| (d.fd, String::from_utf8(d.target()).unwrap())).collect();
        assert_eq!(
            targets,
            [
                (0, "/devices/pts/0".to_string()),
                (3, "/home/my file".to_string()),
                (4, "pipe:[77]".to_string()),
                (5, "socket:[78]".to_string()),
                (6, "anon_inode:[eventfd]".to_string()),
            ]
        );
        let access: Vec<(bool, bool)> = descriptors.iter().map(|d| d.access).collect();
        let (read, both) = ((true, false), (true, true));
        assert_eq!(access, [both, read, read, both, both]);
    }

    #[test]
    fn real_time_priority_is_negative_in_stat() {
        assert_eq!(Policy::Other.stat_priority(0, 0), 20);
        assert_eq!(Policy::Batch.stat_priority(0, -5), 15);
        assert_eq!(Policy::Fifo.stat_priority(10, 0), -11);
    }
}
