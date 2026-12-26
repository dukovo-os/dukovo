// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a call in the trace of an app under development says: which
//! permission would have allowed it, or which one it used.
//!
//! Programs look for much that is not there: settings under other names,
//! translations, a debugger's files. So a refused call is judged from the
//! permission's side: only what a row of the [`table`] opens is ever said,
//! a file only if it is there for the person outside the sandbox, and
//! nothing that what the app was given covers already, as then something
//! else refused it.
//!
//! The arguments, paths and addresses are the app's words. They decide
//! which row a call falls in and are shown to the app's own developer, cut
//! to a length and without control characters.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Component, Path, PathBuf};

use dkv::develop::Refused;
use manifest::bundle::{Access, Request};
use radix_abi::capability::Rights;
use radix_abi::directory::{self, OpenFlags};
use radix_abi::errors::Kernel;
use radix_abi::network::{Address, AddressFamily};
use radix_abi::startup::{SLOT_NETWORK, SLOT_ROOT};
use radix_abi::{Status, address_space, file, network};

use super::frames::{Caller, Program};
use super::lookups::{Lookups, asked_name};
use super::table::{Opens, Row};
use crate::bundles::run::Given;
use crate::reach;
use crate::rtrace::Record;

/// The most characters of a path that are said.
const SHOWN_MOST: usize = 120;

/// The port a resolver answers at.
const NAMES_PORT: u16 = 53;

/// The port that the C library connects to when it only asks which way a
/// name's address is, to put the addresses of a name in order: nothing is
/// sent, and the program connects by itself after.
const ASKS_THE_WAY: u16 = 65535;

/// The C library's functions that look a name up.
const LOOKUPS: [&str; 2] = ["getaddrinfo", "gethostbyname"];

/// What the names of the functions hold by which a Rust program makes a
/// socket to listen at: those of the standard library's type, and of the
/// types that Mio and Tokio call after it.
const LISTENER: &str = "TcpListener";

/// What a call says.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said {
    /// The app was refused this.
    Refused(Refused),
    /// The app used these permissions.
    Used(Vec<&'static str>),
}

/// Judges the calls of one run.
pub(super) struct Judge {
    pub(super) table: Vec<Row>,
    /// What the app was given.
    pub(super) given: Given,
    /// What its manifest asks for.
    pub(super) asks: Vec<(String, Request)>,
    /// The person's home.
    pub(super) home: String,
    /// The app's own folders in its view, whose missing files are its own
    /// business.
    pub(super) own: Vec<PathBuf>,
    pub(super) program: Program,
    pub(super) lookups: Lookups,
}

/// What a call needed of a permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Needs<'a> {
    /// The permission.
    It,
    /// This folder of those it names, to change with `write`.
    Folder { name: &'a str, write: bool },
    /// This port, or any with none.
    Port(Option<u16>),
}

impl Judge {
    /// What `call` says, if it says anything.
    pub(super) fn hear(&mut self, call: &Record) -> Option<Said> {
        let looks_up = self.note_lookup(call);
        let status = Status(call.status);
        if status.0 == 0 || is(status, Kernel::InProgress) {
            let used = self.used(call);
            return (!used.is_empty()).then_some(Said::Used(used));
        }
        // A stack is unwound for what is said alone, but for a socket, whose
        // way there says what it was for: most of what a program is refused
        // is nothing, and its program's names take long to read.
        let mut caller = Caller::default();
        if call.label == network::SOCKET {
            caller = self.program.caller(&call.caller);
        }
        let (permission, what, asked) = self.refused(call, status, looks_up, &caller.through)?;
        if call.label != network::SOCKET {
            caller = self.program.caller(&call.caller);
        }
        let permission = Some(permission.to_string());
        Some(Said::Refused(Refused { permission, what, asked, frames: caller.frames }))
    }

    /// Notes the name `call` asks a resolver for, if it does, and gives
    /// it.
    fn note_lookup(&mut self, call: &Record) -> Option<String> {
        let name = looked_up(call)?;
        self.lookups.note(call.thread, call.time_ns, name.clone());
        Some(name)
    }

    /// The permission that would have allowed `call`, what was refused,
    /// and whether the manifest asks for it. `through` has the functions a
    /// socket was made by.
    fn refused(
        &self,
        call: &Record,
        status: Status,
        looks_up: Option<String>,
        through: &[String],
    ) -> Option<(&'static str, String, bool)> {
        let method = call.label;
        // The C library tries each slot a network can be in, in turn: the
        // first try stands for them all.
        let first = |slot: u64| slot == u64::from(SLOT_NETWORK);
        match method {
            network::SOCKET if first(call.args[0]) => self.socket_made(through),
            file::CONNECT_ADDRESS | file::SEND_TO if first(call.args[2]) => {
                let (ip, port) =
                    address(&call.data_in).filter(|&(_, port)| port != ASKS_THE_WAY)?;
                let to = match self.lookups.name(call.thread, call.time_ns) {
                    Some(name) if looks_up.is_none() => name.to_string(),
                    _ => ip.to_string(),
                };
                let what = match looks_up {
                    Some(name) => format!("look up {name}"),
                    None if method == file::CONNECT_ADDRESS => {
                        format!("connect to {to}, port {port}")
                    }
                    None => format!("send to {to}, port {port}"),
                };
                let right =
                    if missing(status, Rights::LOCAL) { Rights::LOCAL } else { Rights::SEND };
                self.network(right, Needs::It, what)
            }
            file::SOCKET_GROUP if first(call.args[2]) => {
                let (group, _) = address(&call.data_in)?;
                self.network(Rights::LOCAL, Needs::It, format!("join the group {group}"))
            }
            file::BIND_ADDRESS if first(call.args[2]) => {
                let (_, port) = address(&call.data_in)?;
                let what = format!("listen on port {port}");
                self.network(Rights::RECEIVE, Needs::Port(Some(port)), what)
            }
            file::LISTEN if missing(status, Rights::RECEIVE) => {
                self.network(Rights::RECEIVE, Needs::Port(None), "listen for connections".into())
            }
            address_space::MAP_ANONYMOUS | address_space::MAP_FILE | address_space::PROTECT
                if is(status, Kernel::InvalidArgument) =>
            {
                let permission = self.opening(&Opens::Code)?;
                let what = "make memory that is writable and executable".into();
                self.said(permission, Needs::It, what)
            }
            _ if call.args[0] == u64::from(SLOT_ROOT) => {
                let (write, makes) = on_a_path(call)?;
                let path = view_path(call)?;
                self.socket(method, &path).or_else(|| self.place(&path, write, makes))
            }
            _ => None,
        }
    }

    /// A refusal of a socket of the network's, which was made by the
    /// functions `through`: any permission of the network's would have given
    /// it, and nothing tells yet what it is for but how it was made.
    fn socket_made(&self, through: &[String]) -> Option<(&'static str, String, bool)> {
        let (right, what) = if through.iter().any(|name| LOOKUPS.contains(&name.as_str())) {
            (Rights::SEND, "look up a name on the network")
        } else if through.iter().any(|name| name.contains(LISTENER)) {
            (Rights::RECEIVE, "listen for connections")
        } else {
            (Rights::SEND, "open a network connection")
        };
        // One that a person said no to explains the refusal, whatever the
        // socket was for.
        let without = |right: &Rights| {
            let permission = self.opening(&Opens::Network(*right));
            permission.is_some_and(|name| self.given.without.iter().any(|without| without == name))
        };
        let explains = [right, Rights::SEND, Rights::LOCAL, Rights::RECEIVE];
        self.network(explains.into_iter().find(without).unwrap_or(right), Needs::It, what.into())
    }

    /// A refusal for want of `right` on the network.
    fn network(
        &self,
        right: Rights,
        needs: Needs<'_>,
        what: String,
    ) -> Option<(&'static str, String, bool)> {
        self.said(self.opening(&Opens::Network(right))?, needs, what)
    }

    /// The permission whose row has `opens`.
    fn opening(&self, opens: &Opens) -> Option<&'static str> {
        self.table.iter().find(|row| row.refused.contains(opens)).map(|row| row.permission)
    }

    /// A refusal for want of `permission`, unless the app was given what
    /// it `needs` of it.
    fn said(
        &self,
        permission: &'static str,
        needs: Needs<'_>,
        what: String,
    ) -> Option<(&'static str, String, bool)> {
        (!self.has(permission, needs)).then(|| (permission, what, self.asked(permission, needs)))
    }

    /// Whether the app was given what it `needs` of `permission`.
    fn has(&self, permission: &str, needs: Needs<'_>) -> bool {
        let named = self.given.names.iter().any(|name| name == permission);
        named
            && match needs {
                Needs::It => true,
                Needs::Folder { name, write } => {
                    let shared = permission == "files.shared";
                    let folders = if shared { &self.given.shared } else { &self.given.folders };
                    folders
                        .iter()
                        .any(|(folder, may_write)| folder == name && (*may_write || !write))
                }
                Needs::Port(None) => true,
                Needs::Port(Some(port)) => {
                    let mut ports = self.given.listen.iter().map(|(ports, _)| ports);
                    ports.any(|ports| ports.first <= port && port <= ports.last)
                }
            }
    }

    /// Whether the manifest asks for what the app `needs` of `permission`,
    /// which it was not given: a person said no, or gave less than it
    /// asks. A program that its bundle keeps the permission from, by
    /// `programs.NAME.permissions`, is not one a person refused.
    fn asked(&self, permission: &str, needs: Needs<'_>) -> bool {
        let answered = |names: &[String]| names.iter().any(|name| name == permission);
        if !answered(&self.given.without) && !answered(&self.given.names) {
            return false;
        }
        let Some((_, request)) = self.asks.iter().find(|(name, _)| name == permission) else {
            return false;
        };
        match needs {
            Needs::It | Needs::Port(None) => true,
            Needs::Folder { name, write } => request
                .folders
                .iter()
                .any(|(folder, access)| folder == name && (*access == Access::ReadWrite || !write)),
            Needs::Port(Some(port)) => {
                request.ports.iter().any(|ports| ports.first <= port && port <= ports.last)
            }
        }
    }

    /// A refused connection to the socket at `path` of the view, where a
    /// permission shows it.
    fn socket(&self, method: u32, path: &Path) -> Option<(&'static str, String, bool)> {
        if method != directory::CONNECT_SOCKET {
            return None;
        }
        let row = self.table.iter().find(|row| shows_socket(&row.refused, path, true))?;
        self.said(row.permission, Needs::It, "1 notification not shown".into())
    }

    /// A refused use of the file at `path` of the view, to change it with
    /// `write`, where a permission shows the file and it is there outside
    /// the sandbox: or its folder is, for a call that `makes` it.
    fn place(&self, path: &Path, write: bool, makes: bool) -> Option<(&'static str, String, bool)> {
        let real = std::fs::canonicalize(path).ok().or_else(|| {
            let folder = path.parent().filter(|_| makes)?;
            Some(std::fs::canonicalize(folder).ok()?.join(path.file_name()?))
        })?;
        // The path the app says, and where links lead it.
        let paths = [path, real.as_path()];
        paths.into_iter().find_map(|path| self.place_at(path, write))
    }

    /// [`Judge::place`] for a file that is there.
    fn place_at(&self, path: &Path, write: bool) -> Option<(&'static str, String, bool)> {
        if self.own.iter().any(|own| path.starts_with(own)) {
            return None;
        }
        let holding = self.table.iter().flat_map(|row| {
            row.refused.iter().filter_map(move |opens| match opens {
                Opens::Place(place) if reach::holds(place, path) => {
                    Some((row.permission, place.as_str()))
                }
                _ => None,
            })
        });
        let mut nearest: Option<(&'static str, &str, bool)> = None;
        for (permission, place) in holding {
            let needs = needs_of(permission, Path::new(place), path, write);
            if self.has(permission, needs) {
                // It is in the view: what refused it is something else.
                return None;
            }
            // One that the manifest asks for and a person said no to
            // explains the refusal, before the one that gives the least.
            let asked = self.asked(permission, needs);
            let better = |&(_, now, now_asked): &(_, &str, bool)| {
                (asked, place.len()) > (now_asked, now.len())
            };
            if nearest.as_ref().is_none_or(better) {
                nearest = Some((permission, place, asked));
            }
        }
        let (permission, place, asked) = nearest?;
        Some((permission, self.words(permission, Path::new(place), path, write), asked))
    }

    /// What was refused of the file at `path`, which `permission` shows
    /// with everything in `place`: the folder it is in, as the permission
    /// is for a folder and one line says it for all of its files.
    fn words(&self, permission: &str, place: &Path, path: &Path, write: bool) -> String {
        let below = path.strip_prefix(place).ok().map(|rest| rest.components().next());
        let shown = match below {
            // Each of these folders is one a person gives by its name.
            Some(_) if permission == "files.folder" => place.to_path_buf(),
            Some(Some(first)) => place.join(first),
            Some(None) => place.to_path_buf(),
            // A serial port, whose place is the start of its name.
            None => return format!("open {}", plain(path)),
        };
        if permission == "network.local" {
            return "find what is on the local network".into();
        }
        let verb = if write { "change" } else { "read" };
        match shown.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => format!("{verb} ~"),
            Ok(rest) => format!("{verb} ~/{}", plain(rest)),
            Err(_) => format!("{verb} {}", plain(&shown)),
        }
    }

    /// The permissions that `call`, which went through, shows the app to
    /// use.
    fn used(&self, call: &Record) -> Vec<&'static str> {
        let shown = |shows: &dyn Fn(&Opens) -> bool| -> Vec<&'static str> {
            let has = |row: &&Row| self.given.names.iter().any(|name| name == row.permission);
            let used = |row: &&Row| row.used.as_ref().is_some_and(|used| used.iter().any(shows));
            self.table.iter().filter(has).filter(used).map(|row| row.permission).collect()
        };
        let on_the_network = |right: Rights| shown(&|opens| *opens == Opens::Network(right));
        match call.label {
            file::CONNECT_ADDRESS | file::SEND_TO => {
                let Some((ip, port)) = address(&call.data_in) else { return Vec::new() };
                let rights: &[Rights] = match (self.given.outbound, self.given.local) {
                    (true, true) => rights_to(ip, port),
                    // Only one can have let it through.
                    _ => &[Rights::SEND, Rights::LOCAL],
                };
                rights.iter().flat_map(|&right| on_the_network(right)).collect()
            }
            // Port 0 is any port, which takes no permission.
            file::BIND_ADDRESS if address(&call.data_in).is_none_or(|(_, port)| port == 0) => {
                Vec::new()
            }
            // Listening at a socket's name looks the same here, and counts
            // as well: better too much than too little.
            file::BIND_ADDRESS | file::LISTEN => on_the_network(Rights::RECEIVE),
            directory::CONNECT_SOCKET => {
                let Some(path) = view_path(call) else { return Vec::new() };
                shown(&|opens| match opens {
                    Opens::Place(place) => reach::holds(place, &path),
                    opens => shows_socket(std::slice::from_ref(opens), &path, false),
                })
            }
            _ => Vec::new(),
        }
    }
}

/// The rights that may have let an app with both of them reach `port` of
/// the machine at `ip`: which networks are this machine's own the runner
/// does not ask, so a private address stands for either.
fn rights_to(ip: IpAddr, port: u16) -> &'static [Rights] {
    let private = match ip {
        IpAddr::V4(ip) => {
            ip.is_private() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast()
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_multicast(),
    };
    if ip.is_loopback() {
        // The resolver on this computer answers for either.
        return if port == NAMES_PORT { &[] } else { &[Rights::SEND] };
    }
    if private { &[Rights::SEND, Rights::LOCAL] } else { &[Rights::SEND] }
}

/// Whether one of `opens` is a socket that shows at `path` of the view;
/// with `there`, only if it is there outside.
fn shows_socket(opens: &[Opens], path: &Path, there: bool) -> bool {
    opens.iter().any(|opens| match opens {
        Opens::Socket { at, outside } => {
            path.starts_with(Path::new("/").join(at)) && (!there || Path::new(outside).exists())
        }
        _ => false,
    })
}

/// What the use of the file at `path` needs of `permission`, which shows
/// it with everything in `place`.
fn needs_of<'a>(permission: &str, place: &'a Path, path: &'a Path, write: bool) -> Needs<'a> {
    let text = |part: Option<&'a std::ffi::OsStr>| part.and_then(|p| p.to_str()).unwrap_or("");
    let first = || {
        let below = path.strip_prefix(place).ok().and_then(|rest| rest.components().next());
        text(below.map(Component::as_os_str))
    };
    match permission {
        "files.folder" => Needs::Folder { name: text(place.file_name()), write },
        "files.shared" => Needs::Folder { name: first(), write },
        _ => Needs::It,
    }
}

/// Whether `call`, a method of a folder's on a path, changes what is at
/// the path, and whether it makes it; none for any other method.
fn on_a_path(call: &Record) -> Option<(bool, bool)> {
    Some(match call.label {
        directory::OPEN => {
            // Its words after the path's address and length.
            let (flags, rights) = (call.args[4], Rights(call.args[5]));
            let has = |flag: OpenFlags| flags & u64::from(flag.bits()) != 0;
            let makes = has(OpenFlags::CREATE);
            (makes || has(OpenFlags::TRUNCATE) || rights.contains(Rights::WRITE), makes)
        }
        directory::STAT
        | directory::READ_LINK
        | directory::REAL_PATH
        | directory::CHECK_ACCESS
        | directory::GET_ATTRIBUTE
        | directory::LIST_ATTRIBUTES
        | directory::ENTER
        | directory::CONNECT_SOCKET => (false, false),
        directory::MAKE_DIRECTORY
        | directory::MAKE_LINK
        | directory::MAKE_NODE
        | directory::BIND_SOCKET => (true, true),
        directory::REMOVE
        | directory::RENAME
        | directory::LINK
        | directory::SET_TIMES
        | directory::SET_ACCESS
        | directory::SET_ATTRIBUTE
        | directory::REMOVE_ATTRIBUTE
        | directory::SET_SIZE => (true, false),
        _ => return None,
    })
}

/// The path a method of the root's was called with, its first argument,
/// from the root and without `.` and `..`; none for one that the record
/// does not hold whole, which is longer than any place a permission shows
/// needs.
fn view_path(call: &Record) -> Option<PathBuf> {
    let length = usize::try_from(call.args[3]).ok()?;
    let text = core::str::from_utf8(call.data_in.get(..length)?).ok()?;
    let mut path = PathBuf::from("/");
    for part in Path::new(text).components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::ParentDir => {
                path.pop();
            }
            _ => {}
        }
    }
    Some(path)
}

/// The name `call` asks a resolver for, if it does.
pub(in crate::bundles) fn looked_up(call: &Record) -> Option<String> {
    let (_, port) = address(&call.data_in)?;
    if call.label != file::SEND_TO || port != NAMES_PORT {
        return None;
    }
    asked_name(call.data_in.get(Address::SIZE..)?)
}

/// The address and port at the start of `data`, an Address of
/// radix-network(2): one of IPv4 as itself, not as IPv6 maps it.
pub(in crate::bundles) fn address(data: &[u8]) -> Option<(IpAddr, u16)> {
    let field = |at: usize, len: usize| data.get(..Address::SIZE)?.get(at..at + len);
    let family = u32::from_le_bytes(field(Address::OFFSET_FAMILY, 4)?.try_into().ok()?);
    let port = u16::from_le_bytes(field(Address::OFFSET_PORT, 2)?.try_into().ok()?);
    let ip: [u8; 16] = field(Address::OFFSET_IP, 16)?.try_into().ok()?;
    let ip = if family == AddressFamily::Ipv4.raw() {
        IpAddr::V4(Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3]))
    } else if family == AddressFamily::Ipv6.raw() {
        IpAddr::V6(Ipv6Addr::from(ip)).to_canonical()
    } else {
        return None;
    };
    Some((ip, port))
}

/// Whether `status` is the kernel's error `err`.
fn is(status: Status, err: Kernel) -> bool {
    status.domain() == Kernel::DOMAIN && status.code() == err as u16
}

/// Whether `status` says that `right` is missing.
fn missing(status: Status, right: Rights) -> bool {
    is(status, Kernel::MissingRights) && u64::from(status.detail()) & right.bits() != 0
}

/// `path` as it is said: no control character, and no more than
/// [`SHOWN_MOST`] characters.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mut shown: String = text
        .chars()
        .map(|c| if c.is_control() { char::REPLACEMENT_CHARACTER } else { c })
        .take(SHOWN_MOST)
        .collect();
    if text.chars().count() > SHOWN_MOST {
        shown.push('…');
    }
    shown
}

#[cfg(test)]
mod tests;
