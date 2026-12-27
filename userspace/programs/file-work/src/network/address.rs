// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Addresses of folders on other computers: what a person types, whatever
//! system they learned it on, and the path of a place in `/network`.

use std::fmt;
use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};

use crate::served::Folder;

/// How files are had from another computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Windows file sharing: SMB.
    Smb,
    /// Linux and Unix file sharing: NFS.
    Nfs,
    /// SSH's file transfer: SFTP.
    Sftp,
}

impl Kind {
    /// All of them.
    pub const ALL: [Kind; 3] = [Kind::Smb, Kind::Nfs, Kind::Sftp];

    /// The word an address of its begins with.
    #[must_use]
    pub fn scheme(self) -> &'static str {
        match self {
            Kind::Smb => "smb",
            Kind::Nfs => "nfs",
            Kind::Sftp => "sftp",
        }
    }

    /// The port it is served at if none is named.
    #[must_use]
    pub fn port(self) -> u16 {
        match self {
            Kind::Smb => 445,
            Kind::Nfs => 2049,
            Kind::Sftp => 22,
        }
    }

    fn of(scheme: &str) -> Option<Kind> {
        match scheme {
            "smb" | "cifs" => Some(Kind::Smb),
            "nfs" | "nfs4" => Some(Kind::Nfs),
            "sftp" | "ssh" => Some(Kind::Sftp),
            _ => None,
        }
    }
}

/// A folder on another computer.
///
/// It holds no password, and an address that is typed with one is refused:
/// it would be seen in the history of a shell and over a shoulder.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Address {
    /// How its files are had.
    pub kind: Kind,
    /// The computer's name or address, in small letters, without the
    /// brackets of an IPv6 address.
    pub host: String,
    /// The port, if it is not the kind's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The name to sign in with, if the address says one. NFS has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The names that lead to the folder. SMB's first is the share. SFTP's
    /// begin at the home folder there, unless [`Address::from_top`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder: Vec<String>,
    /// For SFTP, whether the folder is told from the top of the computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_top: bool,
}

/// What a person typed to connect to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Nothing yet.
    Nothing,
    /// A computer, and no word on how or which folder.
    Computer(String),
    /// A folder.
    Folder(Address),
    /// An address of a kind that is not had, by its scheme.
    Unknown(String),
    /// One with a password in it.
    Password,
    /// No address, or not one yet.
    Unclear,
}

impl Typed {
    /// Reads what was typed: `smb://nas/media`, `\\nas\media`, `//nas/media`,
    /// `nas:/srv/media`, `dana@nas:films`, `sftp://dana@nas/srv`, `nas`.
    #[must_use]
    pub fn read(text: &str) -> Typed {
        let text = text.trim();
        if text.is_empty() {
            return Typed::Nothing;
        }
        if text.len() > ADDRESS_MAX || text.chars().any(char::is_control) {
            return Typed::Unclear;
        }
        if let Some((scheme, rest)) = text.split_once("://") {
            let scheme = scheme.to_ascii_lowercase();
            return match Kind::of(&scheme) {
                Some(kind) => url(kind, rest),
                None if is_scheme(&scheme) => Typed::Unknown(scheme),
                None => Typed::Unclear,
            };
        }
        let slashes = text.replace('\\', "/");
        if let Some(rest) = slashes.strip_prefix("//") {
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            return folder(Kind::Smb, None, host, path);
        }
        if text.contains('\\') {
            return Typed::Unclear;
        }
        short(text)
    }
}

/// The longest address read.
const ADDRESS_MAX: usize = 4096;

/// The longest name of a computer (RFC 1035), and of a person.
const HOST_MAX: usize = 253;
const USER_MAX: usize = 256;

fn is_scheme(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Reads what is after a scheme: `[USER@]HOST[:PORT][/PATH]`.
fn url(kind: Kind, rest: &str) -> Typed {
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (user, host) = match server.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, server),
    };
    if user.is_some_and(|user| user.contains(':')) {
        return Typed::Password;
    }
    let Some(path) = decoded(path) else { return Typed::Unclear };
    let Some(user) = user.map(decoded).map_or(Some(None), |user| user.map(Some)) else {
        return Typed::Unclear;
    };
    folder(kind, user, host, &path)
}

/// Reads an address without a scheme that is no Windows one: `HOST`,
/// `HOST:/PATH` as NFS has it, `USER@HOST` and `USER@HOST:PATH` as SSH does.
fn short(text: &str) -> Typed {
    if let Some((user, rest)) = text.split_once('@') {
        let (host, path) = split_host(rest);
        let user = Some(user.to_owned());
        return match address(Kind::Sftp, user, host, path.unwrap_or("")) {
            Some(address) => {
                let from_top = path.is_some_and(|path| path.starts_with('/'));
                Typed::Folder(Address { from_top, ..address })
            }
            None => Typed::Unclear,
        };
    }
    match split_host(text) {
        (host, Some(path)) if path.starts_with('/') => folder(Kind::Nfs, None, host, path),
        (_, Some(_)) => Typed::Unclear,
        (host, None) => read_host(host).map_or(Typed::Unclear, Typed::Computer),
    }
}

/// Splits `HOST:PATH`, where the host may be an IPv6 address in brackets, or
/// alone without them.
fn split_host(text: &str) -> (&str, Option<&str>) {
    if text.parse::<Ipv6Addr>().is_ok() {
        return (text, None);
    }
    let from = if text.starts_with('[') { text.find(']').unwrap_or(0) } else { 0 };
    match text[from..].find(':') {
        Some(colon) => (&text[..from + colon], Some(&text[from + colon + 1..])),
        None => (text, None),
    }
}

fn folder(kind: Kind, user: Option<String>, host: &str, path: &str) -> Typed {
    match address(kind, user, host, path) {
        Some(address) if kind == Kind::Sftp => {
            // `/~/` is the home folder, and so is no path at all.
            let mut address = address;
            address.from_top = !address.folder.is_empty();
            if address.folder.first().is_some_and(|name| name == "~") {
                address.folder.remove(0);
                address.from_top = false;
            }
            Typed::Folder(address)
        }
        Some(address) => Typed::Folder(address),
        None => Typed::Unclear,
    }
}

/// The address of `path` on `server`, a host with or without a port.
fn address(kind: Kind, user: Option<String>, server: &str, path: &str) -> Option<Address> {
    let (host, port) = split_host(server);
    let host = read_host(host)?;
    let port = match port {
        None => None,
        Some(port) => Some(port.parse::<u16>().ok().filter(|&port| port != 0)?),
    };
    let user = match user {
        // NFS goes by the number of who asks.
        Some(user) if kind == Kind::Nfs || !is_user(&user) => return None,
        user => user,
    };
    let folder: Vec<String> =
        path.split('/').filter(|name| !matches!(*name, "" | ".")).map(str::to_owned).collect();
    if folder.iter().any(|name| name == ".." || name.contains(char::is_control)) {
        return None;
    }
    let port = port.filter(|&port| port != kind.port());
    Some(Address { kind, host, port, user, folder, from_top: false })
}

/// A computer's name as an address holds it, if `text` can be one.
pub(super) fn read_host(text: &str) -> Option<String> {
    let bare = text.strip_prefix('[').and_then(|text| text.strip_suffix(']'));
    let bare = bare.unwrap_or(text);
    if bare.contains(':') {
        return bare.parse::<Ipv6Addr>().ok().map(|address| address.to_string());
    }
    let is_letter = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    let is_host = bare.len() == text.len()
        && !text.is_empty()
        && text.len() <= HOST_MAX
        && text.chars().all(is_letter)
        && text.split('.').all(|part| !part.is_empty() && !part.starts_with('-'));
    is_host.then(|| text.to_lowercase())
}

fn is_user(text: &str) -> bool {
    let is_bad = |c: char| c.is_control() || matches!(c, '/' | ':' | '@');
    !text.is_empty() && text.len() <= USER_MAX && !text.contains(is_bad)
}

/// `text` with each `%XX` as the byte it stands for. None where that is no
/// text, or a `/`, which would split a name in two.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        if first != b'%' {
            bytes.push(first);
            continue;
        }
        let digits = rest.get(..2).filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))?;
        let byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
        if byte == b'/' {
            return None;
        }
        bytes.push(byte);
        rest = &rest[2..];
    }
    String::from_utf8(bytes).ok()
}

/// `text` as it stands in an address, with what would end a part of one as
/// `%XX`.
fn encoded(text: &str, to: &mut impl fmt::Write) -> fmt::Result {
    for c in text.chars() {
        if matches!(c, '%' | '/' | '?' | '#' | '@' | ':' | ' ' | '\\') {
            write!(to, "%{:02X}", u32::from(c))?;
        } else {
            to.write_char(c)?;
        }
    }
    Ok(())
}

impl fmt::Display for Address {
    /// As a URL, which [`Typed::read`] reads.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://", self.kind.scheme())?;
        if let Some(user) = &self.user {
            encoded(user, f)?;
            f.write_str("@")?;
        }
        f.write_str(&self.server())?;
        if self.kind == Kind::Sftp && !self.from_top && !self.folder.is_empty() {
            f.write_str("/~")?;
        }
        for name in &self.folder {
            f.write_str("/")?;
            encoded(name, f)?;
        }
        Ok(())
    }
}

impl Address {
    /// The computer, and its port if that is not the kind's own:
    /// `nas`, `nas:1445`, `[2001:db8::1]`.
    #[must_use]
    pub fn server(&self) -> String {
        let host =
            if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match self.port {
            Some(port) => format!("{host}:{port}"),
            None => host,
        }
    }

    /// The computer's name in the file `known_hosts` of OpenSSH.
    #[must_use]
    pub fn known_name(&self) -> String {
        match self.port {
            Some(port) => format!("[{}]:{port}", self.host),
            None => self.host.clone(),
        }
    }

    /// The address of the place that this folder is in: the share for SMB,
    /// all that the computer has for the others.
    #[must_use]
    pub fn place(&self) -> Address {
        let depth = if self.kind == Kind::Smb { 1 } else { 0 };
        let folder = self.folder.iter().take(depth).cloned().collect();
        Address { folder, from_top: self.kind == Kind::Sftp, ..self.clone() }
    }

    /// The names from `/network` to the place that this folder is in:
    /// `nas/media` for SMB, `nas:` for NFS and `dana@nas:` for SFTP, so that
    /// none is ever the name of another. None for SMB without a share, and
    /// for SFTP before it is known who signs in.
    #[must_use]
    pub fn names(&self) -> Option<Vec<String>> {
        let server = self.server();
        match self.kind {
            Kind::Smb => Some(vec![server, self.folder.first()?.clone()]),
            Kind::Nfs => Some(vec![format!("{server}:")]),
            Kind::Sftp => Some(vec![format!("{}@{server}:", self.user.as_ref()?)]),
        }
    }

    /// Where the place that this folder is in is seen: `/network/nas/media`.
    /// None where it has no [`names`](Address::names).
    #[must_use]
    pub fn path(&self) -> Option<String> {
        let names = self.names()?;
        Some(names.iter().fold(Folder::Network.path(), |path, name| crate::join(&path, name)))
    }

    /// The folder with the shares of the computer, `/network/nas`, for
    /// Windows file sharing. The others have no such folder.
    #[must_use]
    pub fn computer(&self) -> Option<String> {
        let is_smb = self.kind == Kind::Smb;
        is_smb.then(|| crate::join(&Folder::Network.path(), &self.server()))
    }

    /// Whether both are in one place. SMB's shares are the same in capital
    /// and small letters.
    #[must_use]
    pub fn is_same_place(&self, other: &Address) -> bool {
        let share = |address: &Address| {
            let share = address.folder.first().filter(|_| address.kind == Kind::Smb);
            share.map(|name| name.to_lowercase())
        };
        // Who signs in to a share is no part of where it is.
        let user = |address: &Address| address.user.clone().filter(|_| address.kind == Kind::Sftp);
        self.kind == other.kind
            && self.host == other.host
            && self.port == other.port
            && user(self) == user(other)
            && share(self) == share(other)
    }
}

#[cfg(test)]
mod tests {
    use super::{Address, Kind, Typed};

    fn folder(text: &str) -> Address {
        match Typed::read(text) {
            Typed::Folder(address) => address,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn an_address_is_read_as_each_system_writes_it() {
        for (text, url) in [
            (r"\\nas\media", "smb://nas/media"),
            (r"\\NAS\Media\Films 2025", "smb://nas/Media/Films%202025"),
            ("//nas/media/", "smb://nas/media"),
            ("smb://nas/media", "smb://nas/media"),
            ("CIFS://nas:445/media", "smb://nas/media"),
            ("smb://dana@nas:1445/media/a%20b", "smb://dana@nas:1445/media/a%20b"),
            ("smb://nas", "smb://nas"),
            ("nas:/srv/media", "nfs://nas/srv/media"),
            ("nfs://nas/srv//./media", "nfs://nas/srv/media"),
            ("[2001:db8::1]:/srv", "nfs://[2001:db8::1]/srv"),
            ("dana@nas", "sftp://dana@nas"),
            ("dana@nas:", "sftp://dana@nas"),
            ("dana@nas:films", "sftp://dana@nas/~/films"),
            ("dana@nas:/srv/films", "sftp://dana@nas/srv/films"),
            ("sftp://dana@nas:22/srv/films", "sftp://dana@nas/srv/films"),
            ("sftp://nas/~/films", "sftp://nas/~/films"),
            ("ssh://nas:2222", "sftp://nas:2222"),
        ] {
            let address = folder(text);
            assert_eq!(address.to_string(), url, "{text}");
            assert_eq!(folder(url), address, "{text}");
        }
    }

    #[test]
    fn a_name_alone_is_a_computer() {
        for (text, host) in [
            (" NAS ", "nas"),
            ("nas.local", "nas.local"),
            ("192.168.1.7", "192.168.1.7"),
            ("2001:DB8::1", "2001:db8::1"),
            ("[::1]", "::1"),
            ("büro-pc", "büro-pc"),
        ] {
            assert_eq!(Typed::read(text), Typed::Computer(host.into()), "{text}");
        }
        assert_eq!(Typed::read("  "), Typed::Nothing);
    }

    #[test]
    fn what_is_no_address_is_said_to_be_none() {
        for text in [
            "nas media",
            "-oProxyCommand=x",
            "nas:media",
            r"nas\media",
            "//",
            "smb:///media",
            "smb://nas:0/media",
            "smb://nas:99999/media",
            "nfs://dana@nas/srv",
            "smb://nas/../x",
            "smb://nas/a%2Fb",
            "smb://nas/a%zz",
            "smb://nas/a%00b",
            "@nas",
            "a..b",
            "[nas]",
            "smb://-x/media",
            "dana@",
            "a/b",
        ] {
            assert_eq!(Typed::read(text), Typed::Unclear, "{text}");
        }
        assert_eq!(Typed::read("afp://nas/x"), Typed::Unknown("afp".into()));
        assert_eq!(Typed::read("smb://dana:secret@nas/media"), Typed::Password);
        assert_eq!(Typed::read(&"a".repeat(5000)), Typed::Unclear);
    }

    #[test]
    fn a_place_has_names_that_no_other_has() {
        for (text, names) in [
            (r"\\nas\media\films", &["nas", "media"][..]),
            ("smb://nas:1445/media", &["nas:1445", "media"]),
            ("nas:/srv/media", &["nas:"]),
            ("nfs://nas:2050/srv", &["nas:2050:"]),
            ("dana@nas:/srv", &["dana@nas:"]),
            ("sftp://dana@[::1]:2222/", &["dana@[::1]:2222:"]),
        ] {
            assert_eq!(folder(text).names().unwrap(), names, "{text}");
        }
        assert_eq!(folder("smb://nas").names(), None);
        assert_eq!(folder("sftp://nas/srv").names(), None);
    }

    #[test]
    fn a_place_is_told_from_the_folders_in_it() {
        let films = folder("smb://dana@nas/media/films");
        assert_eq!(films.place().to_string(), "smb://dana@nas/media");
        assert_eq!(folder("nas:/srv/media").place().to_string(), "nfs://nas");
        assert_eq!(folder("dana@nas:films").place(), folder("dana@nas:/srv").place());
        assert!(films.is_same_place(&folder(r"\\NAS\MEDIA")));
        assert!(!films.is_same_place(&folder(r"\\nas\music")));
        assert!(!films.is_same_place(&folder("nas:/media")));
        assert!(!folder("dana@nas").is_same_place(&folder("alex@nas")));
        assert_eq!(folder("dana@nas").kind, Kind::Sftp);
    }

    #[test]
    fn a_computer_is_known_by_its_name_and_a_port_of_its_own() {
        assert_eq!(folder("sftp://dana@nas:22/").known_name(), "nas");
        assert_eq!(folder("sftp://dana@nas:2222/").known_name(), "[nas]:2222");
        assert_eq!(folder("sftp://dana@[::1]/").known_name(), "::1");
    }
}
