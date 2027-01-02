// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the programs that work on a person's files say to each other, and
//! the rules that more than one of them keeps (ADR 1224).
//!
//! A piece of work begins in a window, goes to docd(8), and is done by
//! file-job(8), as the person or, after the trusted prompt, as root with a
//! plan that authd(8) checked. So a [`plan`], what is [`said`] while it
//! runs, how a [`trash`] folder is laid out, what there is to say of
//! earlier [`versions`], how files are named when a name is taken ([`names`]) and which [`places`] nobody changes by hand
//! are written once, here, and so is what programs of the system have an
//! [`administrator`] allow, and how the words go along a socket, with
//! descriptors beside them ([`wire`]). This crate opens no file and draws
//! nothing.

#![forbid(unsafe_code)]

pub mod administrator;
pub mod allow;
pub mod apps;
pub mod archive;
pub mod ask;
pub mod drives;
pub mod git_settings;
pub mod holding;
pub mod inside;
pub mod ledger;
pub mod lines;
pub mod links;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod mounts;
pub mod names;
pub mod network;
pub mod phones;
pub mod places;
pub mod plan;
pub mod said;
pub mod served;
pub mod shared;
pub mod sign_in;
pub mod snapshots;
#[cfg(all(any(target_os = "linux", target_os = "radix"), feature = "testing"))]
pub mod testing;
pub mod trash;
pub mod versions;
// Descriptors go along a socket on Dukovo and on Linux, where the tests run.
// DukUI needs the other modules on every system that previews an app.
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod wire;
pub mod write;

/// The folder a path is in and its last part. None for `/`, for a path that
/// is not absolute, and for one with an empty, `.` or `..` part: such a
/// path is written by no program that goes by these words, and could name
/// another file than it seems to.
#[must_use]
pub fn split(path: &str) -> Option<(&str, &str)> {
    if !is_plain(path) {
        return None;
    }
    let (folder, name) = path.rsplit_once('/')?;
    let folder = if folder.is_empty() { "/" } else { folder };
    (!name.is_empty()).then_some((folder, name))
}

/// Whether `path` is absolute and each of its parts is a name: `/` itself,
/// or parts that are not empty, `.` or `..`, and have no NUL.
#[must_use]
pub fn is_plain(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else { return false };
    !path.contains('\0')
        && (rest.is_empty() || rest.split('/').all(|part| !matches!(part, "" | "." | "..")))
}

/// `name` in `folder`.
#[must_use]
pub fn join(folder: &str, name: &str) -> String {
    let slash = if folder.ends_with('/') { "" } else { "/" };
    format!("{folder}{slash}{name}")
}

/// Whether `path` is `folder` or in it, however deep.
#[must_use]
pub fn is_in(path: &str, folder: &str) -> bool {
    match path.strip_prefix(folder.trim_end_matches('/')) {
        Some(rest) => rest.is_empty() || rest.starts_with('/'),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_in, is_plain, join, split};

    #[test]
    fn a_path_is_split_only_when_each_part_is_a_name() {
        assert_eq!(split("/users/dana/a.txt"), Some(("/users/dana", "a.txt")));
        assert_eq!(split("/users"), Some(("/", "users")));
        for bad in
            ["", "/", "users", "users/dana", "//a", "/a//b", "/a/", "/a/./b", "/a/../b", "/a\0"]
        {
            assert_eq!(split(bad), None, "{bad:?}");
        }
        assert!(is_plain("/"));
    }

    #[test]
    fn a_path_is_in_a_folder_by_whole_parts() {
        assert!(is_in("/users/dana/a", "/users/dana"));
        assert!(is_in("/users/dana", "/users/dana"));
        assert!(is_in("/users", "/"));
        assert!(!is_in("/users/danah", "/users/dana"));
        assert_eq!(join("/", "a"), "/a");
        assert_eq!(join("/a", "b"), "/a/b");
    }
}
