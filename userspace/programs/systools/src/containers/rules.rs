// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What containers(1) lets a container be given (ADR 1156): names it
//! takes, image references it pulls and runs, and the folders and files a
//! container may bind.
//!
//! A person's container acts for the person, and the kernel checks what
//! it opens against their rights. Root's container, made under elevate
//! for the administrator who asked, could reach anything, so it is given
//! nothing of the system's, nothing of another person's, and nothing that
//! an account other than root and the asker could make lead elsewhere:
//! Hull checks the same at each of its starts ([`layout::check_root_binds`]),
//! since Podman keeps a source's path and follows it again.

use std::io;
use std::path::Path;

use sysapi::dir::Dir;

use crate::hull::assemble::layout::{self, Step};
use crate::util::{self, Fail, fail, usage};

/// The longest name of a container, network, volume or secret: a DNS
/// name's, as Podman's names become host names.
pub const NAME_MAX: usize = 253;

/// The longest image reference taken.
pub const REFERENCE_MAX: usize = 1024;

/// The longest path of a folder or file given to a container: Linux's
/// `PATH_MAX`.
pub const PATH_MAX: usize = 4096;

/// Who runs containers(1): the account it runs as, and for root, the
/// administrator who asked through elevate (ADR 0946), whose home folder
/// is the only one root's containers may be given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    /// The account it runs as.
    pub uid: u32,
    /// The person its containers are for: itself, or for root the asker
    /// (root itself when nobody asked).
    pub asker: u32,
    /// That person's home folder, the one a container may be given.
    pub home: Option<String>,
}

impl Caller {
    /// The caller of this process.
    pub fn current() -> Caller {
        let uid = util::own_user();
        let asker = util::asker();
        // Root's own home is the system's, which no container is given.
        let home = if asker == 0 { None } else { util::user_home(asker) };
        Caller { uid, asker, home }
    }

    /// Whether it runs as root.
    pub fn is_root(&self) -> bool {
        self.uid == 0
    }

    /// The asker's name, for root's containers' [`layout::ASKER`]
    /// annotation: `None` for a person, and for root when nobody asked.
    pub fn asker_name(&self) -> Option<String> {
        (self.is_root() && self.asker != 0).then(|| util::user_name(self.asker))
    }
}

/// Checks `name`, which a `what` (container, network, volume, secret) is
/// called or named by: letters, digits, `_`, `.` and `-`, starting with a
/// letter or digit, at most [`NAME_MAX`] bytes, as Podman takes them. An
/// ID is hex digits, which this takes too. Nothing starting with `-` is
/// ever taken for an option.
///
/// # Errors
///
/// A usage failure (exit status 2) that names the rule.
pub fn check_name(what: &str, name: &str) -> Result<(), Fail> {
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let rest = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if first && rest && name.len() <= NAME_MAX {
        return Ok(());
    }
    Err(usage(format!(
        "{name:?} is no {what} name: give letters, digits, `_`, `.` and `-`, starting with a letter \
         or digit, at most {NAME_MAX} bytes"
    )))
}

/// Whether `id` is an image's ID, or the start of one: 12 to 64 lowercase
/// hex digits.
pub fn is_image_id(id: &str) -> bool {
    (12..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Checks `reference`, an image to pull or run: its full name, with the
/// registry it comes from, `registry/path[:tag][@sha256:DIGEST]`, the
/// registry a host name with a dot, a port, or `localhost`. A short name
/// would be resolved through the registries' search list, whose answer
/// the caller cannot see beforehand, so it is refused; with `ids`, an
/// image's ID ([`is_image_id`]) is taken too, for an image already here.
///
/// # Errors
///
/// CTR-104, with what is wrong.
pub fn check_image(reference: &str, ids: bool) -> Result<(), Fail> {
    if ids && is_image_id(reference) {
        return Ok(());
    }
    let refused = |why: &str| fail(format!("{reference:?} {why} (CTR-104)"));
    if reference.is_empty() || reference.len() > REFERENCE_MAX {
        return Err(refused("is no image name"));
    }
    let (named, digest) = match reference.split_once('@') {
        Some((named, digest)) => (named, Some(digest)),
        None => (reference, None),
    };
    if let Some(digest) = digest {
        let hex = digest.strip_prefix("sha256:").unwrap_or("");
        let lower_hex = hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if hex.len() != 64 || !lower_hex {
            return Err(refused("has a digest that is not sha256: and 64 hex digits"));
        }
    }
    let (path, tag) = match named.rsplit_once(':') {
        Some((path, tag)) if !tag.contains('/') => (path, Some(tag)),
        _ => (named, None),
    };
    if let Some(tag) = tag {
        let mut chars = tag.chars();
        let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let rest = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
        if !first || !rest || tag.len() > 128 {
            return Err(refused("has a tag that is not letters, digits, `_`, `.` and `-`"));
        }
    }
    let mut parts = path.split('/');
    let registry = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    let names_registry =
        registry.contains('.') || registry.contains(':') || registry == "localhost";
    if rest.is_empty() || !names_registry {
        return Err(fail(format!(
            "{reference:?} is a short name: give the image's full name with its registry, such as \
             docker.io/library/alpine:3.22 (CTR-104)"
        )));
    }
    if !registry_ok(registry) || !rest.iter().all(|part| path_part_ok(part)) {
        return Err(refused("is no image name"));
    }
    Ok(())
}

/// Whether `registry` is a host name, with a port if any.
fn registry_ok(registry: &str) -> bool {
    let (host, port) = match registry.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (registry, None),
    };
    let host_ok = !host.is_empty()
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    let port_ok = port.is_none_or(|port| {
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
    });
    host_ok && port_ok
}

/// Whether `part` is one part of an image's path: lowercase letters and
/// digits, parted by single `.`, `_` or `-` (or `__`), as the reference
/// grammar of the distribution specification has it.
fn path_part_ok(part: &str) -> bool {
    let bytes = part.as_bytes();
    let alnum = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if bytes.is_empty() || !alnum(&bytes[0]) || !alnum(&bytes[bytes.len() - 1]) {
        return false;
    }
    let separators = part.split(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit());
    part.bytes().all(|b| alnum(&b) || matches!(b, b'.' | b'_' | b'-'))
        && separators.filter(|run| !run.is_empty()).all(|run| matches!(run, "." | "_" | "-" | "__"))
}

/// The clean absolute form of `path`, its parts: refused if it is not
/// absolute or has a `.` or `..` part, which a container's source would
/// then read differently from what was checked.
fn parts(path: &str) -> Result<Vec<&str>, String> {
    if !path.starts_with('/') || path.len() > PATH_MAX {
        return Err("give a full path, starting with /".into());
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| *part == "." || *part == "..") {
        return Err("give a full path with no `.` or `..`".into());
    }
    Ok(parts)
}

/// The clean path of `parts`.
fn joined(parts: &[&str]) -> String {
    format!("/{}", parts.join("/"))
}

/// The part of `step` [`layout::refused_step`] reads.
fn step_of(status: &libc::stat) -> Step {
    Step {
        owner: status.st_uid,
        mode: status.st_mode & 0o7777,
        link: status.st_mode & libc::S_IFMT == libc::S_IFLNK,
    }
}

/// The clean form of `path`, a folder or file to give a container, by its
/// words alone: absolute, with no `.` or `..` part, and not too long.
///
/// # Errors
///
/// CTR-110, as [`allowed_source`]'s.
pub fn clean_source(path: &str) -> Result<String, Fail> {
    parts(path).map(|parts| joined(&parts)).map_err(|why| not_given(path, &why))
}

/// The failure of a folder or file, `path`, that may not be given.
fn not_given(path: &str, why: &str) -> Fail {
    fail(format!("{path} may not be given to a container: {why} (CTR-110)"))
}

/// Checks `path`, a folder or file the caller asks a container to bind,
/// and gives its clean form (ADR 1156): a place [`layout::refused_place`]
/// takes for the caller's home folder, reached from `/` part by part with
/// no link at any part, which is there. For root's containers, also every
/// part on the way, itself included, is owned by root or the asker and
/// writable by neither its group nor others ([`layout::refused_step`]), so
/// that no other account can later make it lead elsewhere. A person's
/// container is checked by the kernel against the person's rights for
/// anything it opens.
///
/// # Errors
///
/// CTR-110, naming the folder and the rule.
pub fn allowed_source(caller: &Caller, path: &str) -> Result<String, Fail> {
    source_rule(caller, path).map_err(|why| not_given(path, &why))
}

/// [`allowed_source`]'s check, which a restored file's mounts meet too.
///
/// # Errors
///
/// The rule `path` breaks.
pub fn source_rule(caller: &Caller, path: &str) -> Result<String, String> {
    let parts = parts(path)?;
    let clean = joined(&parts);
    let there = |path: &str| Path::new(path).symlink_metadata().is_ok();
    let refused = layout::refused_place(&clean, caller.home.as_deref());
    if let Some(why) = refused.or_else(|| layout::refused_volume(&clean, there)) {
        return Err(why);
    }
    let cannot = |at: &str, error: io::Error| match error.raw_os_error() {
        Some(libc::ELOOP) => format!("{at} is a symbolic link: give the folder it leads to"),
        Some(libc::ENOTDIR) => format!("{at} is not a folder"),
        Some(libc::ENOENT) => format!("{at} is not there"),
        _ => format!("{at}: {}", util::strip_os_error(&error)),
    };
    let check = |at: &str, status: &libc::stat| {
        let why = caller
            .is_root()
            .then(|| layout::refused_step(at, step_of(status), caller.asker))
            .flatten();
        why.map_or(Ok(()), Err)
    };
    let mut dir = Dir::open("/").map_err(|error| cannot("/", error))?;
    check("/", &dir.stat().map_err(|error| cannot("/", error))?)?;
    for (n, part) in parts.iter().enumerate() {
        let at = joined(&parts[..=n]);
        if n + 1 < parts.len() {
            dir = folder_at(&dir, part).map_err(|error| cannot(&at, error))?;
            check(&at, &dir.stat().map_err(|error| cannot(&at, error))?)?;
            continue;
        }
        let status = dir.stat_at(part).map_err(|error| cannot(&at, error))?;
        let status = status.ok_or_else(|| format!("{at} is not there"))?;
        if status.st_mode & libc::S_IFMT == libc::S_IFLNK {
            return Err(format!("{at} is a symbolic link: give the folder it leads to"));
        }
        check(&at, &status)?;
    }
    Ok(clean)
}

/// The folder `name` in `dir`, opened without following a link: ELOOP
/// for a link, which Linux gives as ENOTDIR when a folder is asked for.
///
/// # Errors
///
/// As [`Dir::dir_at`]'s, ELOOP for a link.
pub fn folder_at(dir: &Dir, name: &str) -> io::Result<Dir> {
    dir.dir_at(name).map_err(|error| {
        let link = |status: libc::stat| status.st_mode & libc::S_IFMT == libc::S_IFLNK;
        match error.raw_os_error() {
            Some(libc::ENOTDIR) if dir.stat_at(name).ok().flatten().is_some_and(link) => {
                io::Error::from_raw_os_error(libc::ELOOP)
            }
            _ => error,
        }
    })
}

/// The clean absolute form of `path` when it has one: absolute, with no
/// `.` or `..` part, and not too long.
pub fn clean_path(path: &str) -> Option<String> {
    parts(path).ok().map(|parts| joined(&parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_podmans_and_never_an_option() {
        for good in ["web", "web-1", "a.b_c", "0abc", &"a".repeat(NAME_MAX)] {
            assert!(check_name("container", good).is_ok(), "{good}");
        }
        for bad in ["", "-rm", "_x", ".x", "a b", "a/b", "a:b", &"a".repeat(NAME_MAX + 1)] {
            let refused = check_name("container", bad).unwrap_err();
            assert!(refused.usage, "{bad}");
        }
    }

    #[test]
    fn images_are_named_in_full_or_by_id() {
        let full = [
            "docker.io/library/alpine:3.22",
            "docker.io/library/alpine",
            "quay.io/toolbx/ubuntu-toolbox:24.04",
            "localhost/web:1",
            "registry.example.com:5000/a/b__c/d-e:v1.0_rc",
            "ghcr.io/o/i@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        ];
        for reference in full {
            assert!(check_image(reference, false).is_ok(), "{reference}");
        }
        for short in ["alpine", "alpine:3.22", "library/alpine", "user/image:tag"] {
            let refused = check_image(short, false).unwrap_err().message;
            assert!(
                refused.contains("is a short name") && refused.ends_with("(CTR-104)"),
                "{refused}"
            );
        }
        for bad in [
            "docker.io/Library/alpine",
            "docker.io/library/alpine:",
            "docker.io/library/alpine:-x",
            "docker.io/library/alpine@sha256:abc",
            "docker.io/library/a..b",
            "docker.io//alpine",
            "-docker.io/a",
            "",
        ] {
            assert!(check_image(bad, false).is_err(), "{bad}");
        }
        assert!(check_image("0123456789ab", true).is_ok());
        assert!(check_image("0123456789ab", false).is_err());
        assert!(!is_image_id("0123456789a") && !is_image_id("0123456789AB"));
    }

    #[test]
    fn a_source_is_a_clean_full_path() {
        let caller = Caller { uid: 1000, asker: 1000, home: Some("/users/alice".into()) };
        for (path, why) in [
            ("data", "a full path"),
            ("/users/alice/../bob", "no `.` or `..`"),
            ("/users/alice/./x", "no `.` or `..`"),
            ("/", "holds folders that no container may be given"),
            ("/system/settings", "the system's own"),
            ("/users/bob/x", "another person's home folder"),
        ] {
            let refused = allowed_source(&caller, path).unwrap_err().message;
            assert!(refused.contains(why) && refused.ends_with("(CTR-110)"), "{path}: {refused}");
        }
    }

    #[test]
    fn a_source_is_walked_with_no_link_on_the_way() {
        let base = std::env::temp_dir().join(format!("containers-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("real/inner")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        let base = base.to_str().unwrap().to_string();
        let caller = Caller { uid: 1000, asker: 1000, home: None };
        let good = format!("{base}/real/inner");
        assert_eq!(allowed_source(&caller, &format!("{good}/")).unwrap(), good);
        for (path, why) in [
            (format!("{base}/link/inner"), "link is a symbolic link"),
            (format!("{base}/link"), "link is a symbolic link"),
            (format!("{base}/real/gone"), "gone is not there"),
        ] {
            let refused = allowed_source(&caller, &path).unwrap_err().message;
            assert!(refused.contains(why), "{path}: {refused}");
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}
