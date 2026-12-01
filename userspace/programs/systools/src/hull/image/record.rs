// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The record of a file's owner, mode and type that containers/storage
//! keeps in `user.containers.override_stat` when it unpacks a layer
//! without being allowed to chown or mknod. The text is read back by the
//! containers/storage patch of PR 6, so it is exactly the one `idtools`'
//! `FormatContainersOverrideXattrDevice` writes: `uid:gid:mode:type`.

/// The extended attribute that holds the record.
pub(crate) const OVERRIDE_STAT: &str = "user.containers.override_stat";

/// What kind of file the record says a file is, whatever it is on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Dir,
    Symlink,
    Pipe,
    Socket,
    Block { major: u32, minor: u32 },
    Char { major: u32, minor: u32 },
}

/// A file's owner, group, mode (with setuid, setgid and sticky) and kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub uid: u32,
    pub gid: u32,
    /// The permission bits and the three special ones, 0o7777 at most.
    pub mode: u32,
    pub kind: Kind,
}

impl Record {
    /// The attribute's value: `uid:gid:mode:type`, the mode in at least
    /// four octal digits.
    pub(crate) fn text(&self) -> String {
        let kind = match self.kind {
            Kind::File => "file".to_string(),
            Kind::Dir => "dir".to_string(),
            Kind::Symlink => "symlink".to_string(),
            Kind::Pipe => "pipe".to_string(),
            Kind::Socket => "socket".to_string(),
            Kind::Block { major, minor } => format!("block-{major}-{minor}"),
            Kind::Char { major, minor } => format!("char-{major}-{minor}"),
        };
        format!("{}:{}:{:04o}:{kind}", self.uid, self.gid, self.mode & 0o7777)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(mode: u32, kind: Kind) -> String {
        Record { uid: 1000, gid: 100, mode, kind }.text()
    }

    #[test]
    fn a_regular_file_is_written_as_containers_storage_writes_it() {
        assert_eq!(record(0o644, Kind::File), "1000:100:0644:file");
    }

    #[test]
    fn the_special_mode_bits_are_in_the_mode() {
        assert_eq!(record(0o4755, Kind::File), "1000:100:4755:file");
        assert_eq!(record(0o2755, Kind::Dir), "1000:100:2755:dir");
        assert_eq!(record(0o1777, Kind::Dir), "1000:100:1777:dir");
        assert_eq!(record(0o7000, Kind::File), "1000:100:7000:file");
    }

    #[test]
    fn a_mode_of_zero_has_four_digits() {
        assert_eq!(record(0, Kind::File), "1000:100:0000:file");
    }

    #[test]
    fn each_type_has_its_name() {
        assert_eq!(record(0o777, Kind::Symlink), "1000:100:0777:symlink");
        assert_eq!(record(0o600, Kind::Pipe), "1000:100:0600:pipe");
        assert_eq!(record(0o600, Kind::Socket), "1000:100:0600:socket");
        assert_eq!(record(0o660, Kind::Block { major: 8, minor: 1 }), "1000:100:0660:block-8-1");
        assert_eq!(
            record(0o620, Kind::Char { major: 136, minor: 300 }),
            "1000:100:0620:char-136-300"
        );
    }
}
