// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders of a person's view that a program serves
//! (`file_work::served`, ADR 1231): their place in each view that is built
//! for the person, and the start of the programs behind them.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::{Mutex, PoisonError};

use accounts::User;
use file_work::served::{CONNECTION, Folder, KEYS, LINK, LISTENER, STATE};
use radix_abi::capability::{self, Rights};
use radix_abi::directory::{self, OpenFlags};
use radix_abi::errors::File as FileError;
use radix_abi::{Status, names};

use super::{GIVEN, Late, Login, Program, launch_then};
use crate::sys::{self, SYS};

/// The roots of the served folders, by the account they are for and their
/// name in the root of its views.
///
/// Every program that authd starts as a person passes through
/// [`launch_then`], from a dozen places that know nothing of the folders,
/// so what the views hold beside the tree is kept here.
static PLACED: Mutex<BTreeMap<u32, BTreeMap<&'static str, OwnedFd>>> = Mutex::new(BTreeMap::new());

/// Puts a folder whose root is `root`, held as authd's own root, at `name`
/// in each view that is built for the account `uid` from here on.
pub fn place(uid: u32, name: &'static str, root: OwnedFd) {
    let mut placed = PLACED.lock().unwrap_or_else(PoisonError::into_inner);
    placed.entry(uid).or_default().insert(name, root);
}

/// Leaves the folder at `name` out of the views that are built for the
/// account `uid` from here on.
pub fn take_away(uid: u32, name: &str) {
    let mut placed = PLACED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(of) = placed.get_mut(&uid) {
        of.remove(name);
        if of.is_empty() {
            placed.remove(&uid);
        }
    }
}

/// How the root of a view reaches the served folders in it.
#[derive(Clone, Copy)]
pub(super) enum Acts<'a> {
    /// As the person, with these groups, by authd's names capability.
    AsPerson { names: u32, groups: &'a [u8] },
    /// As root, for a job as root that is the person's.
    AsRoot,
}

/// Attaches the served folders of `user` in `view`, which acts as `acts`
/// says. `scratch` are two empty slots. One that cannot be attached is left
/// out: what else the person starts does not depend on it.
pub(super) fn attach(user: &User, view: u32, acts: Acts<'_>, scratch: [u32; 2]) {
    let placed = PLACED.lock().unwrap_or_else(PoisonError::into_inner);
    for (name, root) in placed.get(&user.uid).into_iter().flatten() {
        if let Err(status) = attach_one(user, view, acts, scratch, (name, root)) {
            let why = sys::status_name(status.0);
            eprintln!("authd: a program of {} starts without /{name}: {why}", user.name);
        }
        for slot in scratch {
            // Empty where a step before it failed.
            let _ = capability::delete(&SYS, slot);
        }
    }
}

fn attach_one(
    user: &User,
    view: u32,
    acts: Acts<'_>,
    [named, given]: [u32; 2],
    (name, root): (&str, &OwnedFd),
) -> Result<(), Status> {
    let root = sysapi::kernel::slot_of(root);
    match acts {
        Acts::AsPerson { names, groups } => {
            names::stamp(&SYS, names, root, named, user.uid, user.gid, groups)?;
            capability::derive(&SYS, named, given, GIVEN, 0)?;
        }
        Acts::AsRoot => capability::derive(&SYS, root, given, super::ROOTS, 0)?,
    }
    directory::attach(&SYS, view, name.as_bytes(), given, false)
}

/// The places of the tree in a server's view, and whether it writes there:
/// what a program needs to run, and nothing of anybody's.
const HELD: &[(&str, bool)] = &[
    ("/system/libraries", false),
    ("/system/resources", false),
    ("/system/settings", false),
    ("/devices/null", true),
    ("/devices/zero", false),
    ("/devices/random", false),
    ("/devices/urandom", false),
];

/// The programs that have such a view.
#[derive(Clone, Copy)]
pub(super) enum Serves {
    /// The server of a folder.
    Folder(Folder),
    /// The reader of the person's SSH keys, beside the server of `/network`.
    Keys,
}

impl Serves {
    /// What it needs beside [`HELD`]: to find other computers by name, or
    /// memory that it can hand to another program.
    fn held(self) -> &'static [(&'static str, bool)] {
        match self {
            Serves::Folder(Folder::Network) => {
                &[("/system/live/resolved", false), ("/system/live/netd", false)]
            }
            Serves::Folder(Folder::Phones) => &[("/devices/memory", true)],
            Serves::Keys => &[],
        }
    }

    fn program(self) -> &'static str {
        match self {
            Serves::Folder(folder) => folder.server(),
            Serves::Keys => Folder::Network.server(),
        }
    }

    /// The one folder of the person's home that it has, as the names that
    /// lead there.
    fn own(self) -> Vec<&'static str> {
        match self {
            Serves::Folder(folder) => vec![".local", "state", name(folder)],
            Serves::Keys => vec![".ssh"],
        }
    }
}

/// Where a server's own folder is in its view.
const OWN: &str = "/state";

/// The name of the server of `folder`.
fn name(folder: Folder) -> &'static str {
    let path = folder.server();
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The rights to a place that a server only reads.
const READ_ONLY: Rights =
    Rights(Rights::READ.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits());

/// Whom a program is started as.
pub struct Whom<'a> {
    /// The slot of the names capability.
    pub names: u32,
    /// The person, with these groups, in the domain in this slot.
    pub user: &'a User,
    pub groups: &'a [u32],
    pub domain: Option<u32>,
}

impl Whom<'_> {
    /// Starts `what` with `args`, the first of which is its name, `env` and
    /// `descriptors`, in the view that [`build_view`] makes for `serves`. It
    /// belongs to no login session, and says what it must in the system's
    /// log. Returns the number of its process, a child of authd's.
    fn start(
        &self,
        serves: Serves,
        args: &[&[u8]],
        env: Vec<String>,
        descriptors: &[(BorrowedFd<'_>, i32)],
        network: bool,
    ) -> Result<u64, String> {
        let null = File::open("/devices/null").map_err(|err| format!("/devices/null: {err}"))?;
        let nothing = (0..3).map(|number| (null.as_fd(), number));
        let given = descriptors.iter().map(|&(fd, number)| (fd, number.unsigned_abs()));
        let person = [
            format!("USER={}", self.user.name),
            format!("LOGNAME={}", self.user.name),
            "LANG=C.UTF-8".into(),
        ];
        let program = Program {
            what: name(Folder::Network),
            path: serves.program(),
            args,
            folder: b"/",
            env: person.into_iter().chain(env).collect(),
            descriptors: &nothing.chain(given).collect::<Vec<_>>(),
            network,
            jit: false,
            shares: None,
            domain: self.domain,
            divides: false,
            login: Login::Join(0),
        };
        launch_then(self.names, self.user, self.groups, &program, |_| {
            Ok(Late { serves: Some(serves), ..Late::default() })
        })
    }
}

/// What the server of a folder is started with.
pub struct Start<'a> {
    pub whom: Whom<'a>,
    pub folder: Folder,
    /// How many served the folder before it.
    pub before: u64,
    /// What is to be its [`CONNECTION`], its [`LISTENER`] and its [`LINK`].
    pub connection: BorrowedFd<'a>,
    pub listener: BorrowedFd<'a>,
    pub link: BorrowedFd<'a>,
}

/// Starts the server of a folder as its person, in a view that holds
/// [`HELD`], its program and a folder of its own in the person's home,
/// `~/.local/state/NAME`. It has the network of a session if other computers
/// are what it serves. Returns the number of its process.
///
/// # Errors
///
/// Why it cannot be started, in words.
pub fn start(start: &Start<'_>) -> Result<u64, String> {
    start.whom.start(
        Serves::Folder(start.folder),
        &[name(start.folder).as_bytes(), b"--serve", start.before.to_string().as_bytes()],
        vec![format!("{STATE}={OWN}"), "HOME=/".into()],
        &[(start.connection, CONNECTION), (start.listener, LISTENER), (start.link, LINK)],
        start.folder == Folder::Network,
    )
}

/// Starts the reader of `whom`'s SSH keys, which is asked by `connection`:
/// the program of the server of `/network` in a view that holds [`HELD`],
/// the program and `~/.ssh`, without the network. Returns the number of its
/// process.
///
/// # Errors
///
/// Why it cannot be started, in words.
pub fn start_key_reader(whom: &Whom<'_>, connection: BorrowedFd<'_>) -> Result<u64, String> {
    whom.start(
        Serves::Keys,
        &[name(Folder::Network).as_bytes(), b"--keys"],
        vec![format!("HOME={}", whom.user.home)],
        &[(connection, KEYS)],
        false,
    )
}

/// Builds the view of `serves` in `view`, acting for `root`'s name without
/// the bypass right, for a person whose home is `home`. The places of the
/// system are opened through `stamped`, with the bypass right,
/// into `scratch`, and given without it. What is in the home is opened, and
/// made, with the person's rights alone, as they could make its folders lead
/// elsewhere.
pub(super) fn build_view(
    [root, stamped, view, scratch]: [u32; 4],
    serves: Serves,
    home: &str,
) -> Result<(), String> {
    let failed =
        |what: String| move |status: Status| format!("{what}: {}", sys::status_name(status.0));
    directory::make_view(&SYS, root, view).map_err(failed("making its view".into()))?;
    let attach = |from: u32, path: &str, at: &str, flags: OpenFlags, write: bool| {
        let rights = if write { GIVEN } else { READ_ONLY };
        let trimmed = |path: &str| path.trim_start_matches('/').as_bytes().to_vec();
        directory::open(&SYS, from, &trimmed(path), flags, rights, scratch, 0)?;
        let attached = directory::attach(&SYS, view, &trimmed(at), scratch, false);
        let _ = capability::delete(&SYS, scratch);
        attached
    };
    for &(path, write) in HELD.iter().chain(serves.held()).chain([&(serves.program(), false)]) {
        let is_folder = match fs::metadata(path) {
            Ok(meta) => meta.is_dir(),
            // Not there while the service whose folder it is does not run.
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(format!("{path}: {err}")),
        };
        let flags = if is_folder { OpenFlags::DIRECTORY } else { OpenFlags::NONE };
        attach(stamped, path, path, flags, write).map_err(failed(path.into()))?;
    }
    for folder in ["/", "/system"] {
        copy_links(view, folder);
    }
    let mut folder = home.trim_end_matches('/').to_owned();
    for part in serves.own() {
        folder = format!("{folder}/{part}");
        let path = folder.trim_start_matches('/').as_bytes();
        match directory::make_directory(&SYS, root, path, 0o700) {
            Err(status) if FileError::from_status(status) == Some(FileError::Exists) => {}
            made => made.map_err(failed(folder.clone()))?,
        }
    }
    let at = match serves {
        Serves::Folder(_) => OWN,
        // By the path that ssh(1) names a key by.
        Serves::Keys => &folder,
    };
    attach(root, &folder, at, OpenFlags::DIRECTORY, true).map_err(failed(folder.clone()))
}

/// Puts the links in `folder` of the tree in the view in slot `view`, by
/// which the C library finds its files under their names on Linux.
fn copy_links(view: u32, folder: &str) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        // What is no link is passed over.
        let Ok(target) = fs::read_link(&path) else { continue };
        let at = path.as_os_str().as_encoded_bytes();
        let at = at.strip_prefix(b"/").unwrap_or(at);
        // A name that a place of the view has already stays that place.
        let _ = directory::attach_link(&SYS, view, at, target.as_os_str().as_encoded_bytes());
    }
}
