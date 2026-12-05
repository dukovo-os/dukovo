// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The links in /proc that the kernel answers for a process's own (ADR
//! 0620): which paths name them. The kernel's Linux table looks at a path
//! with [`parse`] before any walk; what the link leads to is the
//! kernel's to find. Among them are the namespace links of
//! `/proc/self/ns` (ADR 0634), whose names, ids and `ioctl`s are
//! [`Namespace`]'s. The namespace links of another process, and its
//! `uid_map`, `gid_map` and `setgroups` (ADR 0639), are the kernel's too,
//! for the process's own and for any other: who may read them is for the
//! table to say.

/// A link of the calling process's own that the kernel answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Magic {
    /// The program it runs.
    Exe,
    /// Its working directory.
    Cwd,
    /// Its root.
    Root,
    /// One of its descriptors.
    Fd(u32),
    /// `/dev/stdin`, `/dev/stdout` or `/dev/stderr`, the descriptor's
    /// number: a link to `/proc/self/fd/<n>`, as runtime-spec has a
    /// container's, which a call that follows it takes to the descriptor.
    Standard(u32),
    /// One of the namespace links of a process.
    Namespace(Whose, Namespace),
    /// One of the files of a process that give or set the ids of its user
    /// namespace.
    Map(Whose, MapFile),
}

/// Whose `/proc/<n>` a path names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The caller's: `self`, `thread-self` or its own number.
    Own,
    /// The process that has this number in the caller's number space.
    Number(u32),
}

/// A file of `/proc/<n>` that gives or sets a user namespace's ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapFile {
    /// `uid_map`.
    Uid,
    /// `gid_map`.
    Gid,
    /// `setgroups`.
    Setgroups,
}

impl MapFile {
    /// The file named `name` in `/proc/<n>`.
    pub fn of(name: &[u8]) -> Option<MapFile> {
        match name {
            b"uid_map" => Some(MapFile::Uid),
            b"gid_map" => Some(MapFile::Gid),
            b"setgroups" => Some(MapFile::Setgroups),
            _ => None,
        }
    }
}

/// A namespace link of `/proc/<n>/ns`, by its name there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Namespace {
    /// `cgroup`.
    Cgroup,
    /// `ipc`.
    Ipc,
    /// `mnt`.
    Mnt,
    /// `net`.
    Net,
    /// `pid`.
    Pid,
    /// `pid_for_children`, which is `pid`'s: no process here gives its
    /// children another.
    PidForChildren,
    /// `time`.
    Time,
    /// `time_for_children`, which is `time`'s.
    TimeForChildren,
    /// `user`.
    User,
    /// `uts`.
    Uts,
}

impl Namespace {
    /// Every link, in the order Linux lists them.
    pub const ALL: [Namespace; 10] = [
        Namespace::Cgroup,
        Namespace::Ipc,
        Namespace::Mnt,
        Namespace::Net,
        Namespace::Pid,
        Namespace::PidForChildren,
        Namespace::Time,
        Namespace::TimeForChildren,
        Namespace::User,
        Namespace::Uts,
    ];

    /// The link named `name`.
    pub fn of(name: &[u8]) -> Option<Namespace> {
        Namespace::ALL.into_iter().find(|namespace| namespace.name().as_bytes() == name)
    }

    /// Its name in `/proc/<n>/ns`.
    pub fn name(self) -> &'static str {
        match self {
            Namespace::Cgroup => "cgroup",
            Namespace::Ipc => "ipc",
            Namespace::Mnt => "mnt",
            Namespace::Net => "net",
            Namespace::Pid => "pid",
            Namespace::PidForChildren => "pid_for_children",
            Namespace::Time => "time",
            Namespace::TimeForChildren => "time_for_children",
            Namespace::User => "user",
            Namespace::Uts => "uts",
        }
    }

    /// The kind its link shows before its id: `pid` for
    /// `pid_for_children`, `time` for `time_for_children`.
    pub fn kind(self) -> &'static str {
        match self {
            Namespace::PidForChildren => "pid",
            Namespace::TimeForChildren => "time",
            other => other.name(),
        }
    }

    /// The id a Linux machine's own namespace of this kind shows: Linux's
    /// fixed `PROC_*_INIT_INO`, and for `mnt` and `net` the first two of
    /// its dynamic ids, which a Linux machine gives them as it starts.
    pub fn machine_id(self) -> u64 {
        match self {
            Namespace::Time | Namespace::TimeForChildren => 0xefff_fffa,
            Namespace::Cgroup => 0xefff_fffb,
            Namespace::Pid | Namespace::PidForChildren => 0xefff_fffc,
            Namespace::User => 0xefff_fffd,
            Namespace::Uts => 0xefff_fffe,
            Namespace::Ipc => 0xefff_ffff,
            Namespace::Mnt => FIRST_DYNAMIC_ID,
            Namespace::Net => FIRST_DYNAMIC_ID + 1,
        }
    }

    /// Its `CLONE_NEW*` flag, which `NS_GET_NSTYPE` gives and `setns`
    /// takes.
    pub fn clone_flag(self) -> u32 {
        match self {
            Namespace::Time | Namespace::TimeForChildren => 0x80,
            Namespace::Mnt => 0x0002_0000,
            Namespace::Cgroup => 0x0200_0000,
            Namespace::Uts => 0x0400_0000,
            Namespace::Ipc => 0x0800_0000,
            Namespace::User => 0x1000_0000,
            Namespace::Pid | Namespace::PidForChildren => 0x2000_0000,
            Namespace::Net => 0x4000_0000,
        }
    }
}

/// Linux's first dynamic `nsfs` inode number: a Linux machine's own `mnt`
/// and `net` namespaces take this one and the next, and the spaces a
/// container is given come after them.
pub const FIRST_DYNAMIC_ID: u64 = 0xf000_0000;

/// `ioctl` on a namespace's file: a file of the user namespace that owns
/// it.
pub const NS_GET_USERNS: u32 = 0xb701;
/// `ioctl` on a PID or user namespace's file: a file of its parent.
pub const NS_GET_PARENT: u32 = 0xb702;
/// `ioctl` on a namespace's file: its `CLONE_NEW*` flag.
pub const NS_GET_NSTYPE: u32 = 0xb703;
/// `ioctl` on a user namespace's file: its owner's user id, to the
/// `uid_t` its argument points at.
pub const NS_GET_OWNER_UID: u32 = 0xb704;

/// The most bytes [`link`] writes: `time_for_children` shows `time`, so
/// `cgroup`, the longest kind, `:[`, 20 digits and `]`.
pub const LINK_MAX: usize = 29;

/// Writes what namespace link `namespace` of id `id` reads, `kind:[id]`,
/// into `out`, and returns how many bytes it wrote.
pub fn link(namespace: Namespace, id: u64, out: &mut [u8; LINK_MAX]) -> usize {
    let kind = namespace.kind().as_bytes();
    let mut at = kind.len();
    out[..at].copy_from_slice(kind);
    out[at..at + 2].copy_from_slice(b":[");
    at += 2;
    let mut digits = [0u8; 20];
    let mut start = digits.len();
    let mut n = id;
    loop {
        start -= 1;
        digits[start] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let len = digits.len() - start;
    out[at..at + len].copy_from_slice(&digits[start..]);
    at += len;
    out[at] = b']';
    at + 1
}

/// The link or file `path` names, if it is one of the calling process's
/// own and `own` is its number: `/proc/self/`, `/proc/thread-self/` or
/// `/proc/<own>/`, then `exe`, `cwd`, `root`, `fd/<n>`, `ns/<name>`,
/// `uid_map`, `gid_map` or `setgroups`; or `/dev/fd/<n>` and
/// `/dev/std{in,out,err}`; or the `ns/<name>`, `uid_map`, `gid_map` or
/// `setgroups` of `/proc/<n>/` for another number. Only an absolute path,
/// with nothing after the link's name but, for `cwd` and `root`, slashes;
/// a number is decimal, without leading zeros, as Linux's /proc reads it.
pub fn parse(path: &[u8], own: u64) -> Option<Magic> {
    if path.first() != Some(&b'/') {
        return None;
    }
    let slash_after = path.last() == Some(&b'/');
    let mut parts = path.split(|&b| b == b'/').filter(|part| !part.is_empty());
    let found = match parts.next()? {
        b"proc" => {
            let named = parts.next()?;
            let whose = if named == b"self" || named == b"thread-self" {
                Whose::Own
            } else {
                match number(named)? {
                    n if u64::from(n) == own => Whose::Own,
                    n => Whose::Number(n),
                }
            };
            match (parts.next()?, whose) {
                (b"exe", Whose::Own) => Magic::Exe,
                (b"cwd", Whose::Own) => Magic::Cwd,
                (b"root", Whose::Own) => Magic::Root,
                (b"fd", Whose::Own) => Magic::Fd(number(parts.next()?)?),
                (b"ns", whose) => Magic::Namespace(whose, Namespace::of(parts.next()?)?),
                (name, whose) => Magic::Map(whose, MapFile::of(name)?),
            }
        }
        b"dev" => match parts.next()? {
            b"fd" => Magic::Fd(number(parts.next()?)?),
            b"stdin" => Magic::Standard(0),
            b"stdout" => Magic::Standard(1),
            b"stderr" => Magic::Standard(2),
            _ => return None,
        },
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    // A slash after a name the walk would take as a directory: the
    // working directory and the root are, and the rest go to the walk.
    if slash_after && !matches!(found, Magic::Cwd | Magic::Root) {
        return None;
    }
    Some(found)
}

/// `bytes` as a decimal number that fits a descriptor, without leading
/// zeros.
fn number(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 10 || (bytes.len() > 1 && bytes[0] == b'0') {
        return None;
    }
    let mut n: u32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_links_are_the_kernels() {
        assert_eq!(parse(b"/proc/self/exe", 7), Some(Magic::Exe));
        assert_eq!(parse(b"/proc/thread-self/cwd", 7), Some(Magic::Cwd));
        assert_eq!(parse(b"/proc/7/root", 7), Some(Magic::Root));
        assert_eq!(parse(b"//proc//self//fd//12", 7), Some(Magic::Fd(12)));
        assert_eq!(parse(b"/proc/self/cwd/", 7), Some(Magic::Cwd));
        assert_eq!(parse(b"/dev/fd/63", 7), Some(Magic::Fd(63)));
        assert_eq!(parse(b"/dev/stdin", 7), Some(Magic::Standard(0)));
        assert_eq!(parse(b"/dev/stdout", 7), Some(Magic::Standard(1)));
        assert_eq!(parse(b"/dev/stderr", 7), Some(Magic::Standard(2)));
        assert_eq!(parse(b"/proc/self/fd/0", 7), Some(Magic::Fd(0)));
        assert_eq!(
            parse(b"/proc/self/ns/pid", 7),
            Some(Magic::Namespace(Whose::Own, Namespace::Pid))
        );
        assert_eq!(
            parse(b"/proc/7/ns/time_for_children", 7),
            Some(Magic::Namespace(Whose::Own, Namespace::TimeForChildren))
        );
        assert_eq!(parse(b"/proc/self/uid_map", 7), Some(Magic::Map(Whose::Own, MapFile::Uid)));
        assert_eq!(parse(b"/proc/7/gid_map", 7), Some(Magic::Map(Whose::Own, MapFile::Gid)));
        assert_eq!(
            parse(b"/proc/thread-self/setgroups", 7),
            Some(Magic::Map(Whose::Own, MapFile::Setgroups))
        );
    }

    #[test]
    fn other_processes_have_their_namespace_links_and_maps() {
        assert_eq!(
            parse(b"/proc/8/ns/net", 7),
            Some(Magic::Namespace(Whose::Number(8), Namespace::Net))
        );
        assert_eq!(parse(b"/proc/8/uid_map", 7), Some(Magic::Map(Whose::Number(8), MapFile::Uid)));
        assert_eq!(
            parse(b"//proc//1//setgroups", 7),
            Some(Magic::Map(Whose::Number(1), MapFile::Setgroups))
        );
        // Their executables, directories and descriptors are linuxd's.
        assert_eq!(parse(b"/proc/8/exe", 7), None);
        assert_eq!(parse(b"/proc/8/cwd", 7), None);
        assert_eq!(parse(b"/proc/8/fd/0", 7), None);
        assert_eq!(parse(b"/proc/8/ns", 7), None);
        assert_eq!(parse(b"/proc/8/ns/pidns", 7), None);
        assert_eq!(parse(b"/proc/08/uid_map", 7), None);
        assert_eq!(parse(b"/proc/8/uid_map/", 7), None);
        assert_eq!(parse(b"/proc/8/projid_map", 7), None);
        assert_eq!(parse(b"/proc/thread-self/ns/net/", 7), None);
    }

    #[test]
    fn namespace_links_read_as_linuxs() {
        for namespace in Namespace::ALL {
            assert_eq!(Namespace::of(namespace.name().as_bytes()), Some(namespace));
        }
        assert_eq!(Namespace::of(b"pidns"), None);
        // Linux's fixed ids, as /proc/1/ns on a Linux machine shows them.
        let fixed = [
            (Namespace::Time, 4_026_531_834),
            (Namespace::Cgroup, 4_026_531_835),
            (Namespace::Pid, 4_026_531_836),
            (Namespace::User, 4_026_531_837),
            (Namespace::Uts, 4_026_531_838),
            (Namespace::Ipc, 4_026_531_839),
            (Namespace::Mnt, 4_026_531_840),
            (Namespace::Net, 4_026_531_841),
        ];
        for (namespace, id) in fixed {
            assert_eq!(namespace.machine_id(), id, "{}", namespace.name());
        }
        assert_eq!(Namespace::PidForChildren.machine_id(), Namespace::Pid.machine_id());
        let mut out = [0; LINK_MAX];
        let len = link(Namespace::PidForChildren, 4_026_531_836, &mut out);
        assert_eq!(&out[..len], b"pid:[4026531836]");
        let len = link(Namespace::Cgroup, u64::MAX, &mut out);
        assert_eq!(&out[..len], b"cgroup:[18446744073709551615]");
        assert_eq!(len, LINK_MAX);
        assert_eq!(Namespace::User.clone_flag(), 0x1000_0000);
        assert_eq!(Namespace::Time.clone_flag(), 0x80);
        assert_eq!(
            [NS_GET_USERNS, NS_GET_PARENT, NS_GET_NSTYPE, NS_GET_OWNER_UID],
            [0xb701, 0xb702, 0xb703, 0xb704]
        );
    }

    #[test]
    fn others_go_to_the_walk() {
        // Another process's, a relative path, more after the link, a
        // slash after a file's link, numbers Linux would not read.
        assert_eq!(parse(b"proc/self/exe", 7), None);
        assert_eq!(parse(b"/proc/self/cwd/file", 7), None);
        assert_eq!(parse(b"/proc/self/exe/", 7), None);
        assert_eq!(parse(b"/proc/self/fd/01", 7), None);
        assert_eq!(parse(b"/proc/self/fd/", 7), None);
        assert_eq!(parse(b"/proc/self/fd/1x", 7), None);
        assert_eq!(parse(b"/proc/self/fd/99999999999", 7), None);
        assert_eq!(parse(b"/proc/self/maps", 7), None);
        assert_eq!(parse(b"/proc/self/ns/pidns", 7), None);
        assert_eq!(parse(b"/proc/self/ns/pid/", 7), None);
        assert_eq!(parse(b"/proc/self/ns", 7), None);
        assert_eq!(parse(b"/proc/self", 7), None);
        assert_eq!(parse(b"/dev/null", 7), None);
        assert_eq!(parse(b"/dev/fd", 7), None);
        assert_eq!(parse(b"/", 7), None);
        assert_eq!(parse(b"", 7), None);
    }

    #[test]
    fn numbers_are_decimal_descriptors() {
        assert_eq!(number(b"0"), Some(0));
        assert_eq!(number(b"4294967295"), Some(u32::MAX));
        assert_eq!(number(b"4294967296"), None);
        assert_eq!(number(b"007"), None);
        assert_eq!(number(b"-1"), None);
    }
}
