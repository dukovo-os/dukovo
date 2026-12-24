// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull ps` (ADR 0945): a record for each process of a container, made
//! from its `/processes` files, and the three ways `ps` prints them.
//!
//! The keeper holds the container's domain, whose `/processes` lists its
//! processes alone, and its number space, so it makes the records
//! ([`Record::read`], called from `assemble/kernel.rs`) and sends them as
//! lines of JSON, a batch to each record of its answer. `hull ps` prints:
//!
//! - `--format table`: runc's `ps -ef` lines, with the machine's numbers;
//! - `--format json`: the machine's process numbers, as runc's list;
//! - `--format figures`: a line for each process in the order `figures`
//!   documents, which the Podman port's `container_top_radix.go` reads.
//!
//! A user or group is the number inside the container's user map, which
//! the kernel already gives in the `linux_users` and `linux_groups` lines
//! of a process's `status`; a process with none (it is in no map) shows
//! its machine numbers. When `podman top` shows a column wrong, run `hull
//! ps --format figures ID` and compare it with the process's files in
//! `/processes`.

use serde::{Deserialize, Serialize};

use crate::proc;

/// The most characters of a process's arguments a record keeps: a record
/// must fit the keeper's answer, whose records are 64 KiB at most.
const ARGS_MAX: usize = 4096;

/// One process of the container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Its number in the container's number space.
    pub pid: u64,
    /// Its parent's number there, 0 for a parent outside the container.
    pub ppid: u64,
    /// Its number on the machine.
    pub machine_pid: u64,
    /// Its parent's number on the machine.
    pub machine_ppid: u64,
    /// The user and group it acts for inside the container.
    pub uid: u32,
    pub gid: u32,
    /// The user and group it acts for on the machine.
    pub machine_uid: u32,
    pub machine_gid: u32,
    /// Its real user and group inside the container.
    pub real_uid: u32,
    pub real_gid: u32,
    pub nice: i64,
    /// `ps`'s state letter.
    pub state: char,
    /// When it started, in nanoseconds since the kernel did.
    pub started_ns: u64,
    /// The CPU time it has used, in nanoseconds.
    pub cpu_ns: u64,
    pub resident_kib: u64,
    pub virtual_kib: u64,
    /// Its terminal, as `pts/N`.
    pub terminal: Option<String>,
    /// Its process group's number in the container.
    pub pgid: u64,
    /// Its capability sets: inheritable, permitted, effective, bounding
    /// and ambient.
    pub capabilities: [u64; 5],
    /// Its seccomp mode: 0 off, 1 strict, 2 filter.
    pub seccomp: u8,
    /// The name of its program.
    pub comm: String,
    /// Its arguments, joined by spaces.
    pub args: String,
}

/// The files of a process that a record is made of.
#[derive(Debug, Clone, Copy)]
pub struct Files<'a> {
    /// The name of its directory: its number on the machine.
    pub number: u64,
    /// `status`.
    pub status: &'a [u8],
    /// `threads`.
    pub threads: &'a [u8],
    /// `cmdline`.
    pub cmdline: &'a [u8],
}

impl Record {
    /// The record of the process whose files are `files`, with its numbers
    /// as `local` gives them in the container's number space. `None` for a
    /// process that is not in the space.
    pub fn read(files: &Files<'_>, local: &dyn Fn(u64) -> Option<u64>) -> Option<Record> {
        let process = proc::parse_status(files.number, files.status);
        let pid = local(process.number)?;
        let ids = |key: &str, fallback: u32| {
            let numbers: Vec<u32> = value(files.status, key)
                .split_whitespace()
                .filter_map(|word| word.parse().ok())
                .collect();
            match numbers[..] {
                [real, effective, ..] => (real, effective),
                _ => (fallback, fallback),
            }
        };
        let (real_uid, uid) = ids("linux_users", process.user);
        let (real_gid, gid) = ids("linux_groups", process.user_group);
        let set = |key: &str| u64::from_str_radix(value(files.status, key).trim(), 16).unwrap_or(0);
        let mut args: String = files
            .cmdline
            .strip_suffix(b"\0")
            .unwrap_or(files.cmdline)
            .split(|&byte| byte == 0)
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        args = args.chars().take(ARGS_MAX).collect();
        Some(Record {
            pid,
            ppid: local(process.parent).unwrap_or(0),
            machine_pid: process.number,
            machine_ppid: process.parent,
            uid,
            gid,
            machine_uid: process.user,
            machine_gid: process.user_group,
            real_uid,
            real_gid,
            nice: process.nice,
            state: process.state_letter(),
            started_ns: process.started_ns,
            cpu_ns: process.cpu_ns(),
            resident_kib: process.resident_kib,
            virtual_kib: process.virtual_kib,
            terminal: process.terminal.clone(),
            pgid: local(process.group).unwrap_or(0),
            capabilities: [
                set("linux_inheritable"),
                set("linux_permitted"),
                set("linux_effective"),
                set("linux_bounding"),
                set("linux_ambient"),
            ],
            seccomp: seccomp_mode(files.threads),
            comm: process.name,
            args,
        })
    }

    /// The line `--format figures` prints: tab-separated, in this order.
    /// The container's pid and ppid, the machine's pid, the container's
    /// uid and gid, the machine's uid and gid, the real uid and gid, nice,
    /// the state letter, `started_ns`, `cpu_ns`, the resident and virtual
    /// KiB, the terminal (`?` for none), the process group, the five
    /// capability sets as 16 hexadecimal digits (inheritable, permitted,
    /// effective, bounding, ambient), the seccomp mode, the program's name
    /// and last the arguments, in which a backslash and a newline are
    /// written as `/processes` writes them (`\134`, `\012`), so that a tab
    /// inside them needs no rule.
    #[must_use]
    pub fn figures(&self) -> String {
        let [inheritable, permitted, effective, bounding, ambient] = self.capabilities;
        let terminal = self.terminal.as_deref().unwrap_or("?");
        let comm = self.comm.replace(['\t', '\n'], " ");
        let args = self.args.replace('\\', "\\134").replace('\n', "\\012");
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{terminal}\t{}\t\
             {inheritable:016x}\t{permitted:016x}\t{effective:016x}\t{bounding:016x}\t\
             {ambient:016x}\t{}\t{comm}\t{args}",
            self.pid,
            self.ppid,
            self.machine_pid,
            self.uid,
            self.gid,
            self.machine_uid,
            self.machine_gid,
            self.real_uid,
            self.real_gid,
            self.nice,
            self.state,
            self.started_ns,
            self.cpu_ns,
            self.resident_kib,
            self.virtual_kib,
            self.pgid,
            self.seccomp,
        )
    }
}

/// The text of the line `key: value` of a `status` file, empty for none.
fn value(status: &[u8], key: &str) -> String {
    sysapi::domain::value(status, key)
        .map_or_else(String::new, |found| String::from_utf8_lossy(found).into_owned())
}

/// The seccomp mode of a process from its `threads`: its first thread's,
/// as every thread of a process starts with its filters.
fn seccomp_mode(threads: &[u8]) -> u8 {
    let text = String::from_utf8_lossy(threads);
    let Some(mode) = text
        .lines()
        .next()
        .and_then(|line| line.split(' ').find_map(|field| field.strip_prefix("seccomp=")))
    else {
        return 0;
    };
    match mode {
        "strict" => 1,
        mode if mode.starts_with("filter") => 2,
        _ => 0,
    }
}

/// The process numbered `leader` on the machine, whether it is among
/// `processes` still or not, and every other of the session it leads: those
/// its terminal's end is for. One that made a session of its own, as a
/// service that puts itself in the background does, is not among them; one
/// whose parent has ended, as a shell's background program, is.
#[must_use]
pub fn session_of(processes: &[proc::Process], leader: u64) -> Vec<u64> {
    let others = processes.iter().filter(|p| p.session == leader && p.number != leader);
    std::iter::once(leader).chain(others.map(|process| process.number)).collect()
}

/// The records as batches of JSON lines, each batch of at most `limit`
/// bytes, for the keeper's records.
#[must_use]
pub fn batches(records: &[Record], limit: usize) -> Vec<String> {
    let mut batches: Vec<String> = Vec::new();
    for record in records {
        // A record is plain text and numbers, which always go into JSON.
        let line = serde_json::to_string(record).unwrap_or_default();
        match batches.last_mut() {
            Some(batch) if batch.len() + line.len() < limit => {
                batch.push('\n');
                batch.push_str(&line);
            }
            _ => batches.push(line),
        }
    }
    batches
}

/// The records in a batch of JSON lines.
///
/// # Errors
///
/// A line that is no record.
pub fn records_of(batch: &str) -> Result<Vec<Record>, String> {
    batch
        .lines()
        .map(|line| {
            serde_json::from_str(line).map_err(|error| format!("a process record: {error}"))
        })
        .collect()
}

/// What the table needs to show times and names.
pub struct Look<'a> {
    /// Nanoseconds since the kernel started, now.
    pub now_ns: u64,
    /// When the kernel started, in seconds since the epoch.
    pub boot_s: i64,
    /// A time in seconds since the epoch as a `strftime` format shows it.
    pub time: &'a dyn Fn(i64, &str) -> String,
    /// The name of a user number.
    pub user: &'a dyn Fn(u32) -> String,
}

/// `hull ps`'s table, as procps-ng's `ps -ef` prints it: the machine's
/// numbers, a start time of `HH:MM` for a process under a day old,
/// `MonDD` for one under a year, and the year after that.
#[must_use]
pub fn table(records: &[Record], look: &Look<'_>) -> String {
    let users: Vec<String> = records.iter().map(|record| (look.user)(record.machine_uid)).collect();
    let width = users.iter().map(|user| user.chars().count()).fold(8, usize::max);
    let mut text = format!(
        "{:<width$} {:>7} {:>7} {:>2} {:<5} {:<8} {:>8} CMD\n",
        "UID", "PID", "PPID", "C", "STIME", "TTY", "TIME"
    );
    for (record, user) in records.iter().zip(&users) {
        let elapsed = look.now_ns.saturating_sub(record.started_ns).max(1);
        let busy = (u128::from(record.cpu_ns) * 100 / u128::from(elapsed)).min(99);
        let started = look.boot_s + i64::try_from(record.started_ns / 1_000_000_000).unwrap_or(0);
        let now = look.boot_s + i64::try_from(look.now_ns / 1_000_000_000).unwrap_or(0);
        let start = match now - started {
            age if age < 86_400 => (look.time)(started, "%H:%M"),
            age if age < 365 * 86_400 => (look.time)(started, "%b%d"),
            _ => (look.time)(started, "%Y"),
        };
        let seconds = record.cpu_ns / 1_000_000_000;
        let clock = if seconds >= 86_400 {
            format!(
                "{}-{:02}:{:02}:{:02}",
                seconds / 86_400,
                seconds % 86_400 / 3600,
                seconds % 3600 / 60,
                seconds % 60
            )
        } else {
            format!("{:02}:{:02}:{:02}", seconds / 3600, seconds % 3600 / 60, seconds % 60)
        };
        let command =
            if record.args.is_empty() { format!("[{}]", record.comm) } else { record.args.clone() };
        // The container's programs choose both.
        let command: String =
            command.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
        text.push_str(&format!(
            "{user:<width$} {:>7} {:>7} {busy:>2} {start:<5} {:<8} {clock:>8} {command}\n",
            record.machine_pid,
            record.machine_ppid,
            record.terminal.as_deref().unwrap_or("?"),
        ));
    }
    text
}

/// `hull ps --format json`: the machine's process numbers, as runc's list.
#[must_use]
pub fn json(records: &[Record]) -> String {
    let numbers: Vec<u64> = records.iter().map(|record| record.machine_pid).collect();
    format!("{}\n", serde_json::to_string(&numbers).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &[u8] = b"number: 212\nname: sh\nstate: running\nthreads: 1\n\
        domain: people/alice/web\nuser: 1000\nuser_group: 1000\n\
        linux_users: 0 5 0 0\nlinux_groups: 0 6 0 0\nlinux_other_groups: 6\n\
        linux_inheritable: 0000000000000000\nlinux_permitted: 00000000a80425fb\n\
        linux_effective: 00000000a80425fb\nlinux_bounding: 00000000a80425fb\n\
        linux_ambient: 0000000000000001\nparent: 210\ngroup: 212\nsession: 212\n\
        terminal: pts/3\nrun: sleeping\nstarted_ns: 2000000000\ncpu_ns: 1500000000\n\
        user_ns: 1000000000\nsystem_ns: 500000000\nnice: -5\n\
        virtual_memory: 4096 KiB\nresident_memory: 800 KiB\n";

    const THREADS: &[u8] =
        b"number=212 run=sleeping cpu=0 seccomp=filter:2 no_new_privs=yes name=sh\n";

    #[test]
    fn a_session_is_its_leader_and_whoever_stayed_in_it_whatever_their_parent() {
        let process = |number, parent, session| proc::Process {
            number,
            parent,
            session,
            ..proc::Process::default()
        };
        let processes = [
            process(210, 200, 200),
            // The shell, a pipeline it runs and that one's child.
            process(300, 200, 300),
            process(301, 300, 300),
            process(302, 300, 300),
            process(303, 302, 300),
            // One the shell started in a session of its own, and its child.
            process(304, 300, 304),
            process(305, 304, 304),
            // One in the background whose parent has ended.
            process(306, 210, 300),
            // Another `exec`'s.
            process(310, 200, 310),
        ];
        assert_eq!(session_of(&processes, 300), [300, 301, 302, 303, 306]);
        // The leader has been waited for, or no list could be read.
        assert_eq!(session_of(&processes[2..], 300), [300, 301, 302, 303, 306]);
        assert_eq!(session_of(&[], 300), [300]);
    }

    /// The container's numbers: its process 1 is machine process 210.
    fn local(machine: u64) -> Option<u64> {
        match machine {
            210 => Some(1),
            212 => Some(3),
            _ => None,
        }
    }

    fn record() -> Record {
        let files =
            Files { number: 212, status: STATUS, threads: THREADS, cmdline: b"sh\0-c\0echo hi\0" };
        Record::read(&files, &local).unwrap()
    }

    #[test]
    fn a_record_has_the_containers_numbers_and_the_machines() {
        let record = record();
        assert_eq!((record.pid, record.ppid, record.pgid), (3, 1, 3));
        assert_eq!((record.machine_pid, record.machine_ppid), (212, 210));
        assert_eq!((record.uid, record.gid, record.real_uid, record.real_gid), (5, 6, 0, 0));
        assert_eq!((record.machine_uid, record.machine_gid), (1000, 1000));
        assert_eq!((record.nice, record.state, record.seccomp), (-5, 'S', 2));
        assert_eq!((record.started_ns, record.cpu_ns), (2_000_000_000, 1_500_000_000));
        assert_eq!((record.resident_kib, record.virtual_kib), (800, 4096));
        assert_eq!(record.terminal.as_deref(), Some("pts/3"));
        assert_eq!(record.capabilities, [0, 0xa804_25fb, 0xa804_25fb, 0xa804_25fb, 1]);
        assert_eq!((record.comm.as_str(), record.args.as_str()), ("sh", "sh -c echo hi"));
    }

    #[test]
    fn a_process_outside_the_container_has_no_record_and_a_parent_outside_is_0() {
        let files =
            Files { number: 99, status: b"name: x\nrun: running\n", threads: b"", cmdline: b"" };
        assert_eq!(Record::read(&files, &local), None);
        let orphan = Files {
            number: 212,
            status: b"number: 212\nname: x\nparent: 1\nrun: running\n",
            threads: b"",
            cmdline: b"",
        };
        assert_eq!(Record::read(&orphan, &local).unwrap().ppid, 0);
    }

    #[test]
    fn a_process_in_no_user_map_shows_its_machine_ids() {
        let files = Files {
            number: 212,
            status: b"number: 212\nname: x\nuser: 1000\nuser_group: 100\nrun: running\n",
            threads: b"",
            cmdline: b"",
        };
        let record = Record::read(&files, &local).unwrap();
        assert_eq!(
            (record.uid, record.gid, record.real_uid, record.real_gid),
            (1000, 100, 1000, 100)
        );
        assert_eq!((record.capabilities, record.seccomp, record.terminal), ([0; 5], 0, None));
    }

    #[test]
    fn the_figures_line_has_the_fields_the_podman_port_reads_in_order() {
        // The line of this test is the text the Podman port's figures
        // fixture holds: a field moved on one side fails a test on the other.
        assert_eq!(
            record().figures(),
            "3\t1\t212\t5\t6\t1000\t1000\t0\t0\t-5\tS\t2000000000\t1500000000\t800\t4096\tpts/3\t3\t\
             0000000000000000\t00000000a80425fb\t00000000a80425fb\t00000000a80425fb\t0000000000000001\t\
             2\tsh\tsh -c echo hi"
        );
        assert_eq!(record().figures().split('\t').count(), 25);
    }

    #[test]
    fn a_process_with_no_terminal_has_a_question_mark_and_arguments_are_escaped() {
        let record =
            Record { terminal: None, args: "a\\b\nc\td".into(), comm: "x\ty".into(), ..record() };
        let line = record.figures();
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields[15], "?");
        assert_eq!(fields[23], "x y");
        // The arguments are last, and a tab inside them is another field of the line.
        assert_eq!(fields[24..].join("\t"), "a\\134b\\012c\td");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn the_seccomp_mode_is_the_first_threads() {
        assert_eq!(seccomp_mode(b"number=1 run=running seccomp=off no_new_privs=no name=x\n"), 0);
        assert_eq!(
            seccomp_mode(b"number=1 run=running seccomp=strict no_new_privs=no name=x\n"),
            1
        );
        assert_eq!(
            seccomp_mode(b"number=1 seccomp=filter:1 name=x\nnumber=2 seccomp=off name=x\n"),
            2
        );
        assert_eq!(seccomp_mode(b""), 0);
        assert_eq!(seccomp_mode(b"number=1 name=seccomp=filter\n"), 0);
    }

    #[test]
    fn records_go_in_batches_of_json_lines_and_come_back_the_same() {
        let records = vec![record(), Record { pid: 4, args: "a b".into(), ..record() }];
        let whole = batches(&records, 1 << 20);
        assert_eq!(whole.len(), 1);
        assert_eq!(records_of(&whole[0]).unwrap(), records);
        let line = serde_json::to_string(&records[0]).unwrap().len();
        let split = batches(&records, line + 5);
        assert_eq!(split.len(), 2);
        assert_eq!(
            split.iter().flat_map(|batch| records_of(batch).unwrap()).collect::<Vec<_>>(),
            records
        );
        assert!(batches(&[], 100).is_empty());
        assert!(records_of("{}").is_err());
    }

    fn at_utc(seconds: i64, format: &str) -> String {
        crate::util::time_text(seconds, format, true)
    }

    fn name_of(uid: u32) -> String {
        match uid {
            0 => "root".into(),
            1000 => "alice".into(),
            other => other.to_string(),
        }
    }

    #[test]
    fn the_table_is_runcs_ps_ef_with_the_machines_numbers() {
        let look =
            Look { now_ns: 10_000_000_000, boot_s: 1_800_000_000, time: &at_utc, user: &name_of };
        let init = Record {
            machine_pid: 210,
            machine_ppid: 1,
            machine_uid: 0,
            started_ns: 1_000_000_000,
            cpu_ns: 3_000_000_000,
            terminal: None,
            args: "/sbin/init".into(),
            ..record()
        };
        let shell = Record { cpu_ns: 4_500_000_000, ..record() };
        let kernel = Record {
            args: String::new(),
            comm: "k\u{1b}[2J".into(),
            cpu_ns: 0,
            machine_uid: 7,
            ..record()
        };
        assert_eq!(
            table(&[init, shell, kernel], &look),
            "UID          PID    PPID  C STIME TTY          TIME CMD\n\
             root         210       1 33 08:00 ?        00:00:03 /sbin/init\n\
             alice        212     210 56 08:00 pts/3    00:00:04 sh -c echo hi\n\
             7            212     210  0 08:00 pts/3    00:00:00 [k?[2J]\n"
        );
    }

    #[test]
    fn a_long_user_name_widens_the_first_column_and_old_processes_show_a_date_or_a_year() {
        let look = Look {
            now_ns: 400 * 86_400 * 1_000_000_000,
            boot_s: 0,
            time: &at_utc,
            user: &|_| "a-very-long-name".into(),
        };
        let old = Record { started_ns: 0, cpu_ns: 90_000 * 1_000_000_000, ..record() };
        let newer = Record { started_ns: 100 * 86_400 * 1_000_000_000, ..record() };
        let table = table(&[old, newer], &look);
        let lines: Vec<&str> = table.lines().collect();
        assert!(lines[0].starts_with(&format!("{:<16} {:>7}", "UID", "PID")), "{}", lines[0]);
        assert!(lines[1].contains(" 1970 ") && lines[1].contains("1-01:00:00"), "{}", lines[1]);
        assert!(lines[2].contains(" Apr11 "), "{}", lines[2]);
    }

    #[test]
    fn json_is_the_machines_process_numbers() {
        assert_eq!(json(&[Record { machine_pid: 7, ..record() }, record()]), "[7,212]\n");
        assert_eq!(json(&[]), "[]\n");
    }
}
