// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo's accounts (ADR 0218).
//!
//! An account is a name the owner chooses, and a password, which may be
//! empty: nothing else, and never an age, a birth date or an identity
//! (ADR 0126). Each lives in three files:
//!
//! - [`PASSWD`] and [`GROUP`], `/system/settings/passwd` and `group`,
//!   in Linux's formats: names, numbers, full names, homes and shells,
//!   which every program reads (the C library's `getpwnam`, `ls -l`,
//!   `id`), and no password;
//! - [`PASSWORDS`], `/system/state/authd/passwords`: the Argon2id hash of
//!   each password ([`hash`]), which only authd(8) reads.
//!
//! authd alone changes them, when asked over its socket ([`request`]);
//! `ob image --user` makes one in an image before its first boot. An
//! administrator is an account in the [`ADMINS`] group; one also in the
//! [`WITHOUT_PASSWORD`] group elevates without typing a password.
//!
//! Lines of the files that are not entries, or that this does not read,
//! are kept as they are when a file is written again, so that an edit by
//! hand is never lost.

#![forbid(unsafe_code)]

pub mod console;
pub mod forwarding;
pub mod group;
pub mod guest;
#[cfg(feature = "hash")]
pub mod hash;
pub mod item;
pub mod lifecycle;
pub mod managed;
#[cfg(feature = "ntlm")]
pub mod ntlm;
pub mod picture;
pub mod policy;
pub mod request;
pub mod rescue;
pub mod screens;
pub mod security_keys;
pub mod signins;
pub mod sshd_config;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::PathBuf;

/// The users: Linux's `/etc/passwd`, which `/etc` links to.
pub const PASSWD: &str = "/system/settings/passwd";
/// The groups: Linux's `/etc/group`.
pub const GROUP: &str = "/system/settings/group";
/// Where authd keeps its files, which no other program's view holds.
pub const STATE: &str = "/system/state/authd";
/// The password hashes: a line `name:hash:` each, as Linux's
/// `/etc/shadow` begins, where an empty hash is an empty password and
/// [`DISABLED`] in front marks a disabled account.
pub const PASSWORDS: &str = "/system/state/authd/passwords";
/// The sharing passwords (ADR 0228): a line `name:hash:` each, read as
/// [`PASSWORDS`]'s are, where the hash is the hexadecimal NT hash of the
/// password Windows PCs sign in to shares with. It is worth the password
/// to anyone who reads it, so it is root's alone, mode 0600.
pub const SHARING: &str = "/system/state/authd/sharing";
/// The accounts' pictures (ADR 1127): a file named by the account's
/// number each, root's, mode 0644, which starts as a PNG or a JPEG. It is
/// not in [`STATE`], which only root enters, because sessiond(8) reads
/// them as its own account.
pub const PICTURES: &str = "/system/state/pictures";

/// Where the picture of the account numbered `uid` is, whether or not it
/// has one.
#[must_use]
pub fn picture_of(uid: u32) -> PathBuf {
    PathBuf::from(format!("{PICTURES}/{uid}"))
}
/// The numbers of removed accounts, which no account gets again (ADR
/// 0220): a line `number:name:removed`, the day of the removal, each.
pub const RETIRED: &str = "/system/state/authd/retired";
/// Where the homes of removed accounts are archived, if they are: no
/// account's name starts with a dot.
pub const REMOVED: &str = "/users/.removed";
/// Where people's apps keep their data, out of each home (ADR 1099): a
/// folder for each account, named by its number, with a folder for each
/// app. It is root's alone, and so is each account's, so that none of a
/// person's programs finds the way to an app's data. It is beside the
/// homes, so that what copies those copies it too, and no account's name
/// starts with a dot.
pub const APP_DATA: &str = "/users/.app-data";
/// The socket authd answers at.
pub const SOCKET: &str = "/system/live/authd/socket";
/// What came of the session authd starts for nobody as it starts itself, to
/// see whether a person could sign in (ADR 1363): [`SIGN_IN_WORKS`], or a
/// line that says why not. Not there until the check ended.
pub const SIGN_IN_CHECK: &str = "/system/live/authd/sign-in-check";
/// What [`SIGN_IN_CHECK`] says when a session starts and ends as it should.
pub const SIGN_IN_WORKS: &str = "works\n";
/// Where homes are: `/users/<name>`.
pub const USERS: &str = "/users";
/// The shell an account gets: nukesh(1), Dukovo's own.
pub const SHELL: &str = "/system/commands/nukesh";
/// The numbers of people's accounts, as on Debian and Fedora; those below
/// are the system's (root is 0) and, from Phase 13d, services'. The last
/// thousand are the guests' ([`guest::BLOCK`]), which no account made
/// with [`add`] gets.
pub const FIRST_USER: u32 = 1000;
/// The last of them.
pub const LAST_USER: u32 = 59999;
/// The numbers of the accounts that services of bundles run as (ADR
/// 0385), below people's: authd makes one as bundled(8) installs such a
/// service, and none signs in.
pub const FIRST_SERVICE: u32 = 100;
/// The last of them.
pub const LAST_SERVICE: u32 = 999;
/// The shell of an account no one signs in to.
pub const NO_SHELL: &str = "/system/commands/false";
/// The group of the administrators, who may elevate (13b.6).
pub const ADMINS: &str = "admins";
/// Its number, as Linux's `wheel` has.
pub const ADMINS_GROUP: u32 = 10;

/// The group of administrators who elevate without typing a password, as
/// a `NOPASSWD` sudo rule lets Linux's (ADR 0328): a cloud machine's
/// account, which signs in with an SSH key and has a password no one
/// knows. Its members are named in it; a group of one's own gives none.
pub const WITHOUT_PASSWORD: &str = "elevate-without-password";

/// The [`WITHOUT_PASSWORD`] group's number, when authd makes it.
pub const WITHOUT_PASSWORD_GROUP: u32 = 11;

/// The group of the people who may sign in to the web console besides
/// the administrators (ADR 0514): what they see and do there is what
/// their own account may, as at a terminal. Its members are named in it.
pub const CONSOLE: &str = "console";

/// The [`CONSOLE`] group's number, when authd makes it.
pub const CONSOLE_GROUP: u32 = 12;

/// The service account sessiond(8) runs as (ADR 1120), numbered as a
/// service's: authd takes the requests that draw the sign-in, lock and
/// secure screens from it alone, and no person's account takes its name.
pub const SESSION: &str = "session";

/// The group that may open the display's control file and read the input
/// layer's, which are root's otherwise (radix-display(2), radix-input(2)):
/// authd makes it for [`SESSION`] alone, and sessiond's service file
/// names it (ADR 1120).
pub const DISPLAY: &str = "display";

/// The [`DISPLAY`] group's number, which the kernel gives the two control
/// files and the backlights' files.
pub const DISPLAY_GROUP: u32 = 13;

/// The group of every person with an account here, but for the guest: the
/// folder for everyone is its (ADR 1234). The group file names nobody in it
/// ([`is_member`]).
pub const EVERYONE: &str = "everyone";

/// The [`EVERYONE`] group's number, which authd makes it with.
pub const EVERYONE_GROUP: u32 = 14;
/// The folders a new home has, as the security design names them: each
/// of the user's own, with `applications` for their bundles. What their
/// apps keep is in [`APP_DATA`].
pub const HOME_FOLDERS: [&str; 8] = [
    "documents",
    "downloads",
    "desktop",
    "development",
    "music",
    "pictures",
    "videos",
    "applications",
];
/// The longest name, in bytes, as Linux's useradd takes.
pub const NAME_MAX: usize = 32;
/// The longest password, in bytes. Argon2 takes any length; this bounds
/// what authd reads.
pub const PASSWORD_MAX: usize = 1024;
/// A password shorter than this, in characters, is taken after a warning.
pub const SHORT: usize = 8;
/// The longest line of [`GROUP`], in bytes without its newline: the C
/// library, mlibc, reads the file in lines of at most 511 bytes with the
/// newline (`fgets` into 512 bytes, `options/posix/generic/grp.cpp`). A
/// longer line is cut in two, the first part read as a group whose last
/// member's name is cut short, which may be another account's name.
pub const LINE_MAX: usize = 510;
/// The longest name a line that tells of one shows: see [`shown`].
pub const SHOWN_MAX: usize = 64;

/// A user: a line of [`PASSWD`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// The name signed in with.
    pub name: String,
    /// Its number.
    pub uid: u32,
    /// Its group's number.
    pub gid: u32,
    /// Its full name, or whatever else its owner wrote there (GECOS).
    pub full_name: String,
    /// Its home.
    pub home: String,
    /// The shell a sign-in starts.
    pub shell: String,
}

impl User {
    /// A user from a line of [`PASSWD`]: `name:x:uid:gid:full name:home:shell`.
    pub fn parse(line: &str) -> Option<User> {
        let fields: Vec<&str> = line.split(':').collect();
        let [name, _, uid, gid, full_name, home, shell] = fields[..] else { return None };
        if name.is_empty() {
            return None;
        }
        Some(User {
            name: name.into(),
            uid: uid.parse().ok()?,
            gid: gid.parse().ok()?,
            full_name: full_name.into(),
            home: home.into(),
            shell: shell.into(),
        })
    }

    /// Whether it is a person's account, not the system's.
    pub fn is_person(&self) -> bool {
        (FIRST_USER..=LAST_USER).contains(&self.uid)
    }

    /// Whether it is the account of a bundle's service (ADR 0385).
    pub fn is_service(&self) -> bool {
        (FIRST_SERVICE..=LAST_SERVICE).contains(&self.uid)
    }
}

impl fmt::Display for User {
    /// Its line, with `x` where Linux's old files kept the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let User { name, uid, gid, full_name, home, shell } = self;
        write!(f, "{name}:x:{uid}:{gid}:{full_name}:{home}:{shell}")
    }
}

/// A group: a line of [`GROUP`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Its name.
    pub name: String,
    /// Its number.
    pub gid: u32,
    /// The users in it besides those whose own group it is.
    pub members: Vec<String>,
}

impl Group {
    /// A group from a line of [`GROUP`]: `name:x:gid:member,member`.
    pub fn parse(line: &str) -> Option<Group> {
        let fields: Vec<&str> = line.split(':').collect();
        let [name, _, gid, members] = fields[..] else { return None };
        if name.is_empty() {
            return None;
        }
        Some(Group {
            name: name.into(),
            gid: gid.parse().ok()?,
            members: members.split(',').filter(|m| !m.is_empty()).map(String::from).collect(),
        })
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:x:{}:{}", self.name, self.gid, self.members.join(","))
    }
}

/// A password's hash: a line of [`PASSWORDS`], `name:hash:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Password {
    /// The user's name.
    pub name: String,
    /// The hash, a PHC string ([`hash`]); empty for an empty password.
    pub hash: String,
}

/// The mark in front of a disabled account's hash, as Linux's `usermod
/// -L` puts it there: the password is kept, and opens nothing until the
/// mark goes (ADR 0220).
pub const DISABLED: char = '!';

impl Password {
    /// A hash from a line of [`PASSWORDS`]: `name:hash:` and any fields
    /// after, as `/etc/shadow`'s lines have.
    pub fn parse(line: &str) -> Option<Password> {
        let mut fields = line.split(':');
        let name = fields.next().filter(|n| !n.is_empty())?;
        let hash = fields.next()?;
        Some(Password { name: name.into(), hash: hash.into() })
    }

    /// Whether its account is disabled: its hash has [`DISABLED`] in
    /// front.
    pub fn is_disabled(&self) -> bool {
        self.hash.starts_with(DISABLED)
    }

    /// The password's own hash, without the mark of a disabled account.
    pub fn own_hash(&self) -> &str {
        self.hash.strip_prefix(DISABLED).unwrap_or(&self.hash)
    }

    /// Disables its account, or enables it, keeping the password.
    pub fn set_disabled(&mut self, disabled: bool) {
        let own = self.own_hash().to_string();
        self.hash = if disabled { format!("{DISABLED}{own}") } else { own };
    }
}

impl fmt::Display for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:", self.name, self.hash)
    }
}

/// A line of one of the files: an entry, or one kept as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line<T> {
    /// An entry.
    Entry(T),
    /// A line that is not one, or that this does not read.
    Other(String),
}

/// One of the files, as its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table<T> {
    /// Its lines, in order.
    pub lines: Vec<Line<T>>,
}

impl<T: fmt::Display> Table<T> {
    /// A file read from `text`, each line with `parse`.
    pub fn parse(text: &str, parse: impl Fn(&str) -> Option<T>) -> Table<T> {
        let lines = text
            .lines()
            .map(|line| parse(line).map_or_else(|| Line::Other(line.into()), Line::Entry))
            .collect();
        Table { lines }
    }

    /// Its entries.
    pub fn entries(&self) -> impl Iterator<Item = &T> {
        self.lines.iter().filter_map(|line| match line {
            Line::Entry(entry) => Some(entry),
            Line::Other(_) => None,
        })
    }

    /// Its entries, to change.
    pub fn entries_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.lines.iter_mut().filter_map(|line| match line {
            Line::Entry(entry) => Some(entry),
            Line::Other(_) => None,
        })
    }

    /// Keeps the entries `keep` says to, and every other line.
    pub fn retain_entries(&mut self, keep: impl Fn(&T) -> bool) {
        self.lines.retain(|line| match line {
            Line::Entry(entry) => keep(entry),
            Line::Other(_) => true,
        });
    }

    /// Adds `entry` at the end.
    pub fn push(&mut self, entry: T) {
        self.lines.push(Line::Entry(entry));
    }

    /// Its text: each line, and a newline after each.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for line in &self.lines {
            match line {
                Line::Entry(entry) => text.push_str(&entry.to_string()),
                Line::Other(other) => text.push_str(other),
            }
            text.push('\n');
        }
        text
    }
}

/// The users of [`PASSWD`]'s text.
pub fn users(text: &str) -> Table<User> {
    Table::parse(text, User::parse)
}

/// The groups of [`GROUP`]'s text.
pub fn groups(text: &str) -> Table<Group> {
    Table::parse(text, Group::parse)
}

/// The hashes of [`PASSWORDS`]'s text.
pub fn passwords(text: &str) -> Table<Password> {
    Table::parse(text, Password::parse)
}

/// Why `name` cannot be an account's name, if it cannot: from 1 to
/// [`NAME_MAX`] bytes of lowercase letters, digits, `_`, `-` and `.`,
/// starting with a letter or `_`, as Debian's adduser takes them, since
/// mail, shells and `chown name:group` misread others; and not
/// [`request::HELP_NAME`], which help sessions' helpers sign in as.
pub fn check_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first_fits = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let rest_fits = chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '.'));
    if name.is_empty() {
        Err("a name needs a letter at least".into())
    } else if name.len() > NAME_MAX {
        Err(format!("a name has at most {NAME_MAX} characters"))
    } else if !first_fits || !rest_fits {
        Err(format!(
            "`{name}` cannot be a name: use lowercase letters, digits, `_`, `-` and `.`, \
             starting with a letter"
        ))
    } else if name == request::HELP_NAME {
        Err(format!(
            "`{name}` is kept for the helpers who sign in to help sessions (help-session(1)): \
             choose another name"
        ))
    } else {
        Ok(())
    }
}

/// `name`, from a request or a command's arguments, as a line shows it: it
/// may hold anything, and a newline in it would start a line of its own,
/// which a log would take for another. A control character shows as `?`,
/// and only the first [`SHOWN_MAX`] characters show.
pub fn shown(name: &str) -> String {
    name.chars().take(SHOWN_MAX).map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// Why `name` cannot be a new account's name, beyond [`check_name`]: it is
/// one of the names the system keeps for its groups ([`group::RESERVED`]),
/// which an account's own group would take.
fn check_not_reserved(name: &str) -> Result<(), String> {
    if group::RESERVED.contains(&name) {
        return Err(format!("{name} is kept for the system's own groups: choose another name"));
    }
    Ok(())
}

/// Why `full_name` cannot be an account's full name, if it cannot: it
/// cannot hold a colon or a line break, which end the passwd file's
/// fields and lines.
pub fn check_full_name(full_name: &str) -> Result<(), String> {
    if full_name.contains([':', '\n', '\r']) || full_name.len() > 256 {
        Err("a full name has at most 256 bytes, and no colon or line break".into())
    } else {
        Ok(())
    }
}

/// The plain warning a password gets before it is taken, if it gets one:
/// for an empty one, and one shorter than [`SHORT`] characters. Dukovo
/// forces no rules on passwords (ADR 0218) unless an administrator turns
/// the password policy on (ADR 1116): the person warned decides.
pub fn password_warning(name: &str, password: &str) -> Option<String> {
    let length = password.chars().count();
    if length == 0 {
        Some(format!("With no password, anyone at this machine can sign in as {name}."))
    } else if length < SHORT {
        Some(format!(
            "This password has {length} characters. A longer one is harder for someone else to \
             guess."
        ))
    } else {
        None
    }
}

/// The numbers in the text of [`RETIRED`].
pub fn retired(text: &str) -> Vec<u32> {
    text.lines().filter_map(|line| line.split(':').next()?.parse().ok()).collect()
}

/// The numbers in the text of [`RETIRED`] that accounts or groups called
/// `name` had.
pub fn retired_as(text: &str, name: &str) -> Vec<u32> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let number = fields.next()?.parse().ok()?;
            (fields.next()? == name).then_some(number)
        })
        .collect()
}

/// The line of [`RETIRED`] for the number `number`, of the account or
/// group `name`, removed on `day`.
pub fn retired_line(number: u32, name: &str, day: &str) -> String {
    format!("{number}:{name}:{day}\n")
}

/// The number a new account gets: the lowest from [`FIRST_USER`], below
/// the guests' block, that no user and no group has, and that no removed
/// account had (`retired`), so that the files a removed account left are
/// never another's.
pub fn free_number(users: &Table<User>, groups: &Table<Group>, retired: &[u32]) -> Option<u32> {
    free_in(FIRST_USER..=guest::FIRST - 1, users, groups, retired)
}

/// The lowest number of `range` that no user and no group has and no
/// removed account had.
fn free_in(
    range: std::ops::RangeInclusive<u32>,
    users: &Table<User>,
    groups: &Table<Group>,
    retired: &[u32],
) -> Option<u32> {
    let taken: std::collections::HashSet<u32> = users
        .entries()
        .map(|u| u.uid)
        .chain(groups.entries().map(|g| g.gid))
        .chain(retired.iter().copied())
        .collect();
    range.into_iter().find(|n| !taken.contains(n))
}

/// Adds the account `name` to `users` and `groups`, as authd(8) and `ob
/// image --user` make one: with the lowest free number not `retired`, a
/// group of its own of that number, its home in [`USERS`] and the
/// [`SHELL`], and if `admin`, in the [`ADMINS`] group, which is made if
/// there is none. Its user, or why it cannot be made.
pub fn add(
    users: &mut Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    full_name: &str,
    admin: bool,
    retired: &[u32],
) -> Result<User, String> {
    check_name(name)?;
    check_full_name(full_name)?;
    if users.entries().any(|u| u.name == name) {
        return Err(format!("there is an account {name} already"));
    }
    if groups.entries().any(|g| g.name == name) {
        return Err(format!("there is a group {name} already"));
    }
    check_not_reserved(name)?;
    let number = free_number(users, groups, retired).ok_or("every account number is taken")?;
    if admin {
        set_admin(groups, name, true)?;
    }
    groups.push(Group { name: name.into(), gid: number, members: Vec::new() });
    let user = User {
        name: name.into(),
        uid: number,
        gid: number,
        full_name: full_name.into(),
        home: format!("{USERS}/{name}"),
        shell: SHELL.into(),
    };
    users.push(user.clone());
    Ok(user)
}

/// Adds the account of a bundle's service, `name`, to `users` and
/// `groups` (ADR 0385): with the lowest free number from
/// [`FIRST_SERVICE`] not `retired`, a group of its own, `home`, which is
/// the service's data folder, and [`NO_SHELL`]. `full_name` says whose
/// service it is. An account of that name that is a service's already,
/// with that home, is kept as it is. Its user, or why it cannot be made.
///
/// `returning` is the number of a removed account of this name whose data
/// folder `home` still is (ADR 0591). The account takes that number again,
/// and its group with it, when it is a service's number that no user or
/// group has now, so that the data it left is its own once more.
pub fn add_service(
    users: &mut Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    full_name: &str,
    home: &str,
    retired: &[u32],
    returning: Option<u32>,
) -> Result<User, String> {
    check_name(name)?;
    check_full_name(full_name)?;
    if let Some(user) = users.entries().find(|u| u.name == name) {
        if user.is_service() && user.home == home {
            return Ok(user.clone());
        }
        return Err(format!("there is an account {name} already"));
    }
    if groups.entries().any(|g| g.name == name) {
        return Err(format!("there is a group {name} already"));
    }
    let free = |n: &u32| {
        (FIRST_SERVICE..=LAST_SERVICE).contains(n)
            && !users.entries().any(|u| u.uid == *n)
            && !groups.entries().any(|g| g.gid == *n)
    };
    let number = match returning.filter(free) {
        Some(number) => number,
        None => free_in(FIRST_SERVICE..=LAST_SERVICE, users, groups, retired)
            .ok_or("every number of a service's account is taken")?,
    };
    groups.push(Group { name: name.into(), gid: number, members: Vec::new() });
    let user = User {
        name: name.into(),
        uid: number,
        gid: number,
        full_name: full_name.into(),
        home: home.into(),
        shell: NO_SHELL.into(),
    };
    users.push(user.clone());
    Ok(user)
}

/// What an account made for a bundle's service says in its full name
/// about whose it is.
pub fn service_full_name(whose: &str) -> String {
    format!("A service of {whose}")
}

/// The end of the name of the group a bundle's service makes for a
/// socket it offers (ADR 0477): its account's name, then this.
pub const SOCKET_GROUP_SUFFIX: &str = "-socket";

/// The group of the sockets that `user`'s service offers to others (ADR
/// 0477), if it is a service's account that has one.
pub fn socket_group_of<'a>(user: &User, groups: &'a Table<Group>) -> Option<&'a Group> {
    let socket = format!("{}{SOCKET_GROUP_SUFFIX}", user.name);
    groups.entries().find(|g| {
        user.is_service() && g.name == socket && (FIRST_SERVICE..=LAST_SERVICE).contains(&g.gid)
    })
}

/// Adds the group `name` of a socket that bundle `whose` offers to
/// others (ADR 0477) to `groups`: the name of the account of one of its
/// services, which must be there as a service's account that is
/// `whose`'s, and [`SOCKET_GROUP_SUFFIX`]. The group has the lowest free
/// number from [`FIRST_SERVICE`] not `retired`, like a service's own, and
/// no members. A group of that name that has such a number is the
/// bundle's already, from an install before, and is kept; one with a
/// person's number, or a name that is not the bundle's, is refused. Its
/// number, or why it cannot be made.
pub fn add_socket_group(
    users: &Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    whose: &str,
    retired: &[u32],
) -> Result<u32, String> {
    check_name(name)?;
    let account = name
        .strip_suffix(SOCKET_GROUP_SUFFIX)
        .ok_or_else(|| format!("{name} is not a socket's group: its name ends in -socket"))?;
    let ours = users
        .entries()
        .any(|u| u.name == account && u.is_service() && u.full_name == service_full_name(whose));
    if !ours {
        return Err(format!("{name} is not a group of a service of {whose}"));
    }
    if users.entries().any(|u| u.name == name) {
        return Err(format!("there is an account {name} already"));
    }
    if let Some(group) = groups.entries().find(|g| g.name == name) {
        if (FIRST_SERVICE..=LAST_SERVICE).contains(&group.gid) && group.members.is_empty() {
            return Ok(group.gid);
        }
        return Err(format!("there is a group {name} already, which is not {whose}'s"));
    }
    let number = free_in(FIRST_SERVICE..=LAST_SERVICE, users, groups, retired)
        .ok_or("every number of a service's account is taken")?;
    groups.push(Group { name: name.into(), gid: number, members: Vec::new() });
    Ok(number)
}

/// Puts `name` in the [`ADMINS`] group, made if there is none, or takes
/// it out: not as its own group, which only another `gid` changes.
pub fn set_admin(groups: &mut Table<Group>, name: &str, admin: bool) -> Result<(), String> {
    set_member(groups, ADMINS, ADMINS_GROUP, name, admin)
}

/// Puts `name` in the [`WITHOUT_PASSWORD`] group, made if there is none,
/// or takes it out.
pub fn set_without_password(
    groups: &mut Table<Group>,
    name: &str,
    without: bool,
) -> Result<(), String> {
    set_member(groups, WITHOUT_PASSWORD, WITHOUT_PASSWORD_GROUP, name, without)
}

/// Lists `name` in the [`CONSOLE`] group, made if there is none, or takes
/// it out.
pub fn set_console(groups: &mut Table<Group>, name: &str, member: bool) -> Result<(), String> {
    set_member(groups, CONSOLE, CONSOLE_GROUP, name, member)
}

/// Adds the [`EVERYONE`] group, if there is none: whether it did.
///
/// # Errors
///
/// When its name or its number is another group's.
pub fn add_everyone(groups: &mut Table<Group>) -> Result<bool, String> {
    let has = |group: &&Group| group.name == EVERYONE || group.gid == EVERYONE_GROUP;
    if let Some(group) = groups.entries().find(has) {
        if group.name == EVERYONE && group.gid == EVERYONE_GROUP {
            return Ok(false);
        }
        return Err(format!(
            "the group {} has the number {}: there is no group of everyone",
            shown(&group.name),
            group.gid
        ));
    }
    groups.push(Group { name: EVERYONE.into(), gid: EVERYONE_GROUP, members: Vec::new() });
    Ok(true)
}

/// Lists `name` in the [`DISPLAY`] group, made if there is none, or takes
/// it out.
pub fn set_display(groups: &mut Table<Group>, name: &str, member: bool) -> Result<(), String> {
    set_member(groups, DISPLAY, DISPLAY_GROUP, name, member)
}

/// Lists `name` among the members of the group `group`, made with the
/// number `gid` if there is none, or takes it out. A member is not put in
/// a group whose line would grow past [`LINE_MAX`].
fn set_member(
    groups: &mut Table<Group>,
    group: &str,
    gid: u32,
    name: &str,
    member: bool,
) -> Result<(), String> {
    if let Some(found) = groups.entries_mut().find(|g| g.name == group) {
        let listed = found.members.iter().any(|m| m == name);
        if member && !listed {
            let mut longer = found.clone();
            longer.members.push(name.into());
            group::check_line(&longer)?;
            *found = longer;
        } else if !member {
            found.members.retain(|m| m != name);
        }
        return Ok(());
    }
    if !member {
        return Ok(());
    }
    if groups.entries().any(|g| g.gid == gid) {
        return Err(format!(
            "there is no {group} group, and its number, {gid}, is another group's"
        ));
    }
    groups.push(Group { name: group.into(), gid, members: vec![name.into()] });
    Ok(())
}

/// Takes the account `name` out of `users` and `groups`: its user, its
/// own group (of its name and number) and its name in every group's
/// members, as Linux's `userdel` does. Its user, or why there is none.
/// Its home is the caller's to keep, archive or delete.
pub fn remove(
    users: &mut Table<User>,
    groups: &mut Table<Group>,
    name: &str,
) -> Result<User, String> {
    let user = users
        .entries()
        .find(|u| u.name == name)
        .cloned()
        .ok_or_else(|| format!("there is no account {name}"))?;
    users.retain_entries(|u| u.name != name);
    groups.retain_entries(|g| !(g.name == name && g.gid == user.gid));
    // A service's socket group goes with it (ADR 0477).
    if let Some(socket) = socket_group_of(&user, groups).map(|g| g.gid) {
        groups.retain_entries(|g| g.gid != socket);
    }
    for group in groups.entries_mut() {
        group.members.retain(|m| m != name);
    }
    Ok(user)
}

/// Renames the account `name` to `new` in `users` and `groups`: its user,
/// its own group, its name in every group's members, and its home if it
/// is `/users/<name>`, as Linux's `usermod -l new -d /users/new -m`
/// does. The user as it was and as it is, or why it cannot be renamed.
/// Moving the home is the caller's.
pub fn rename(
    users: &mut Table<User>,
    groups: &mut Table<Group>,
    name: &str,
    new: &str,
) -> Result<(User, User), String> {
    check_name(new)?;
    if users.entries().any(|u| u.name == new) {
        return Err(format!("there is an account {new} already"));
    }
    if groups.entries().any(|g| g.name == new) {
        return Err(format!("there is a group {new} already"));
    }
    check_not_reserved(new)?;
    let user = users
        .entries_mut()
        .find(|u| u.name == name)
        .ok_or_else(|| format!("there is no account {name}"))?;
    let before = user.clone();
    user.name = new.into();
    if user.home == format!("{USERS}/{name}") {
        user.home = format!("{USERS}/{new}");
    }
    let after = user.clone();
    for group in groups.entries_mut() {
        if group.name == name && group.gid == before.gid {
            group.name = new.into();
        }
        for member in &mut group.members {
            if member == name {
                *member = new.into();
            }
        }
    }
    Ok((before, after))
}

/// Whether the user `name` is an administrator: in the [`ADMINS`] group,
/// or root.
pub fn is_admin(user: &User, groups: &Table<Group>) -> bool {
    user.uid == 0
        || groups
            .entries()
            .any(|g| g.name == ADMINS && (g.gid == user.gid || g.members.contains(&user.name)))
}

/// Whether the administrator `user` elevates without typing a password:
/// listed in the [`WITHOUT_PASSWORD`] group. Root elevates without one
/// anyway; anyone else is no administrator, and does not elevate.
pub fn elevates_without_password(user: &User, groups: &Table<Group>) -> bool {
    is_admin(user, groups)
        && groups.entries().any(|g| g.name == WITHOUT_PASSWORD && g.members.contains(&user.name))
}

/// Whether `user` may sign in to the web console: a person who is an
/// administrator or is named in the [`CONSOLE`] group. Root never does.
pub fn may_use_console(user: &User, groups: &Table<Group>) -> bool {
    user.is_person()
        && (is_admin(user, groups)
            || groups.entries().any(|g| g.name == CONSOLE && g.members.contains(&user.name)))
}

/// Whether `user` is in `group` without its being their own: the group lists
/// them, or it is the one of every person.
pub fn is_member(user: &User, group: &Group) -> bool {
    let is_everyone = group.gid == EVERYONE_GROUP && group.name == EVERYONE;
    group.members.contains(&user.name)
        || is_everyone && user.is_person() && !guest::BLOCK.contains(&user.uid)
}

/// The groups `user` is in besides its own, as initgroups(3) finds
/// them: each that it is a member of ([`is_member`]), once, without its own
/// group, and at most `max`.
pub fn other_groups(user: &User, groups: &Table<Group>, max: usize) -> Vec<u32> {
    let mut found: Vec<u32> = Vec::new();
    for group in groups.entries() {
        if group.gid != user.gid && is_member(user, group) && !found.contains(&group.gid) {
            found.push(group.gid);
        }
    }
    found.truncate(max);
    found
}

/// Overwrites `secret`'s bytes with zeros before it goes, so that a
/// password lasts in memory no longer than it is used.
pub fn wipe(secret: &mut Vec<u8>) {
    secret.fill(0);
    std::hint::black_box(&secret);
    secret.clear();
}
