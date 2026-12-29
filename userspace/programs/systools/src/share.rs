// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! share(1): folders shared with Windows PCs, Macs and Linux machines,
//! which smbd(8) serves over SMB 3, signed and encrypted (ADR 0228), and
//! nfsd(8) over NFS 4.2 to the networks a share names (ADR 0343).
//!
//! - `share` and `share list` list the shares, and say whether sharing
//!   is on and which share's folder is not there any more.
//! - `share add NAME FOLDER [--read-only] [--comment TEXT] [--nfs
//!   NETWORK]... [--nfs-sec SEC[:SEC]...]` and `share remove NAME` change
//!   shares.toml(5), as root.
//! - `share set`, with the words of `share add`, shares a folder in place of
//!   how it was shared before, and sees to the rest: it turns on what serves
//!   it, for the networks the computer is on alone (`serving`).
//! - `share on` and `share off`, as root, start smbd and have it start
//!   at each boot, or stop it, which ends every share session.
//! - `share nfs on` and `share nfs off` do the same for nfsd.
//! - `share password [--clear] [NAME]` sets your sharing password, the
//!   one a PC signs in with, after your login password; root sets
//!   anyone's. Only its NT hash is kept, by authd, apart from the login
//!   password's, which stays Argon2id alone.
//!
//! Every person with a sharing password may sign in, and sees in each
//! share what their own permissions let them, as at their own shell.

mod serving;

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use accounts::request::{Answer, Request};
use manifest::service;
use manifest::shares::{self, Share, Shares};
use sysapi::fs::own_folder;

use crate::account::{self, Input};
use crate::args::{Arg, Args};
use crate::servicefiles;
use crate::util::{self, Fail, fail, usage};

/// smbd's service file.
const SERVICE: &str = "smbd";
/// nfsd's.
const NFS_SERVICE: &str = "nfsd";

const HELP: &str = "Usage: share [list]
       share here
       share add [--read-only] [--comment TEXT] [--nfs NETWORK]...
                 [--nfs-sec SEC[:SEC]...] NAME FOLDER
       share set [--no-smb] [the options of add] NAME FOLDER
       share remove NAME
       share on | off
       share nfs on | off
       share password [--clear] [NAME]

Shares folders with Windows PCs and other computers over SMB 3, signed
and encrypted, by smbd(8). A PC signs in with a person's name and their
sharing password, and sees in each share what that person may see.

  list      the shares, and whether sharing is on
  here      the names of the shares that computers on the network this
            one is on now can open, a line each
  add       shares FOLDER as NAME; --read-only lets no one change it;
            --nfs lets machines on NETWORK (192.168.1.0/24, or one
            address) mount it over NFS, which takes them at their word
            for who they are; --nfs-sec krb5, krb5i or krb5p has each
            caller prove it with a Kerberos ticket instead (sys, their
            word, is the default), krb5i signing and krb5p sealing each
            call too
  set       shares FOLDER as NAME in place of how it was shared, turns
            on what serves it, and has the firewall let in the networks
            this computer is on and no others; `here` stands for these
            as NETWORK; --no-smb leaves it to NFS alone
  remove    stops sharing NAME, and turns off what set turned on once no
            share needs it
  on, off   starts smbd, now and at each boot, or stops it and ends
            every session
  nfs       the same for nfsd(8), NFS 4.2's server, off at first
  password  sets your sharing password, asked after your login password;
            --clear removes it. Root sets anyone's.";

/// share(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let Some(subcommand) = args.subcommand() else {
        return match args.next()? {
            Some(Arg::Long(l)) if l == "help" => {
                println!("{HELP}");
                Ok(0)
            }
            Some(other) => Err(args.unknown(&other)),
            None => list(args),
        };
    };
    match subcommand.to_str() {
        Some("list") => list(args),
        Some("here") => here(args),
        Some("add") => add(args),
        Some("set") => set(args),
        Some("remove") => remove(args),
        Some("on") => turn(args, SERVICE, true),
        Some("off") => turn(args, SERVICE, false),
        Some("nfs") => nfs(args),
        Some("password") => password(args),
        _ => Err(usage(format!("no such command: {}\n{HELP}", subcommand.to_string_lossy()))),
    }
}

/// Fails unless the program runs as root.
fn root_only(what: &str) -> Result<(), Fail> {
    if util::own_user() == 0 {
        Ok(())
    } else {
        Err(fail(format!("only root {what}: elevate first, as `sudo share ...`")))
    }
}

/// Fails if anything is left in `args`.
fn nothing_more(args: &mut Args) -> Result<(), Fail> {
    match args.next()? {
        None => Ok(()),
        Some(other) => Err(args.unknown(&other)),
    }
}

/// The shares in shares.toml; none if it is not there.
fn read() -> Result<Shares, Fail> {
    match fs::read_to_string(shares::PATH) {
        Ok(text) => shares::from_toml(&text).map_err(|e| fail(format!("{}: {e}", shares::PATH))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Shares::default()),
        Err(e) => Err(util::failed(&shares::PATH, e)),
    }
}

/// Has `shares` be the shares.
fn keep(shares: &Shares) -> Result<(), Fail> {
    write(shares::PATH, &shares.to_toml(), 0o644)
}

/// Writes `text` to `path` whole, through a new file renamed over it,
/// with `mode`.
fn write(path: &str, text: &str, mode: u32) -> Result<(), Fail> {
    let path = Path::new(path);
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let new = path.with_file_name(format!(".{name}.new"));
    let _ = fs::remove_file(&new);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&new)
        .and_then(|mut file| file.write_all(text.as_bytes()).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&new, path));
    if let Err(e) = written {
        let _ = fs::remove_file(&new);
        return Err(util::failed(&path.display(), e));
    }
    Ok(())
}

/// Whether `service` starts at boot: smbd for sharing, nfsd for NFS.
fn is_on(service: &str) -> bool {
    servicefiles::text(service)
        .ok()
        .and_then(|text| service::from_toml(&text).ok())
        .is_some_and(|s| s.enabled)
}

/// `share` and `share list`.
fn list(args: &mut Args) -> Result<i32, Fail> {
    nothing_more(args)?;
    let shares = read()?;
    if is_on(SERVICE) {
        println!("Sharing is on: smbd(8) serves these shares on port 445.");
    } else {
        println!("Sharing is off; `share on` turns it on.");
    }
    let nfs = shares.shares.iter().any(|s| !s.nfs.is_empty());
    if is_on(NFS_SERVICE) {
        println!("NFS is on: nfsd(8) serves the shares that name networks on port 2049.");
    } else if nfs {
        println!("NFS is off; `share nfs on` turns it on.");
    }
    if shares.shares.is_empty() {
        println!("No folder is shared; `share add NAME FOLDER` shares one.");
        return Ok(0);
    }
    let width = shares.shares.iter().map(|s| s.name.chars().count()).max().unwrap_or(4).max(4);
    let folders = shares.shares.iter().map(|s| s.folder.chars().count()).max().unwrap_or(6).max(6);
    println!("{:width$}  {:folders$}  {:10}  COMMENT", "NAME", "FOLDER", "ACCESS");
    for share in &shares.shares {
        println!(
            "{:width$}  {:folders$}  {:10}  {}",
            share.name,
            share.folder,
            access(share),
            share.comment
        );
        if !share.smb {
            println!("{:width$}  Not over SMB", "");
        }
        if !share.nfs.is_empty() {
            let sec = if share.nfs_sec.is_empty() { "sys".into() } else { share.nfs_sec.join(":") };
            println!("{:width$}  NFS: {} (sec={sec})", "", share.nfs.join(", "));
        }
        if is_gone(share) {
            println!("{:width$}  Not served: the folder that was shared is not there any more", "");
        }
    }
    Ok(0)
}

/// `share here`.
fn here(args: &mut Args) -> Result<i32, Fail> {
    nothing_more(args)?;
    for name in serving::open_here(&read()?)? {
        println!("{name}");
    }
    Ok(0)
}

/// The share that the words after `share SUBCOMMAND` describe.
fn described(args: &mut Args, subcommand: &str) -> Result<Share, Fail> {
    let (mut read_only, mut comment, mut operands) = (false, String::new(), Vec::new());
    let (mut smb, mut nfs, mut nfs_sec) = (true, Vec::new(), Vec::new());
    let is_set = subcommand == "set";
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "read-only" => read_only = true,
            Arg::Long(l) if l == "no-smb" && is_set => smb = false,
            Arg::Long(l) if l == "comment" => {
                comment = args.value()?.to_string_lossy().into_owned();
            }
            Arg::Long(l) if l == "nfs" => {
                let network = args.value()?.to_string_lossy().into_owned();
                if network == "here" && is_set {
                    let here = serving::here()?.into_iter();
                    nfs.extend(here.map(|(address, prefix)| format!("{address}/{prefix}")));
                    continue;
                }
                shares::Network::parse(&network).map_err(usage)?;
                nfs.push(network);
            }
            Arg::Long(l) if l == "nfs-sec" => {
                for sec in args.value()?.to_string_lossy().split(':') {
                    if !shares::NFS_SECURITY.contains(&sec) {
                        return Err(usage(format!(
                            "--nfs-sec takes sys, krb5, krb5i and krb5p, with colons between, \
                             not {sec}"
                        )));
                    }
                    nfs_sec.push(sec.to_string());
                }
            }
            Arg::Operand(operand) => operands.push(operand.to_string_lossy().into_owned()),
            other => return Err(args.unknown(&other)),
        }
    }
    // One that was named can be a network that the computer is on.
    let mut known = HashSet::new();
    nfs.retain(|network: &String| known.insert(network.clone()));
    let [name, folder] = <[String; 2]>::try_from(operands).map_err(|_| {
        usage(format!(
            "share {subcommand} takes a name and a folder: share {subcommand} NAME FOLDER"
        ))
    })?;
    if !smb && nfs.is_empty() {
        return Err(usage("--no-smb leaves nobody who could open it without --nfs".into()));
    }
    root_only("shares folders")?;
    let (folder, inode) = found(Path::new(&folder))?;
    Ok(Share { name, folder, inode, comment, read_only, smb, nfs, nfs_sec })
}

/// The folder at `path` as a share names it: by the path that leads to it
/// through no link, and by its number, if a share can say one that large.
fn found(path: &Path) -> Result<(String, Option<u64>), Fail> {
    let folder = fs::canonicalize(path).map_err(|e| util::failed(&path.display(), e))?;
    let is = fs::metadata(&folder).map_err(|e| util::failed(&folder.display(), e))?;
    if !is.is_dir() {
        return Err(fail(format!("{} is not a folder", folder.display())));
    }
    let inode = Some(is.ino()).filter(|&inode| i64::try_from(inode).is_ok());
    Ok((folder.to_string_lossy().into_owned(), inode))
}

/// Whether the folder that was shared is certainly not at its path any more,
/// so that nothing is served there. It is not said of one that cannot be
/// looked at.
fn is_gone(share: &Share) -> bool {
    match own_folder(Path::new(&share.folder)) {
        Ok(folder) => !share.is_of(folder.ino()),
        Err(e) => matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory),
    }
}

/// "read-only", or "read-write".
fn access(share: &Share) -> &'static str {
    if share.read_only { "read-only" } else { "read-write" }
}

/// Says that `share` is shared now, and if nobody finds its folder.
fn say_shared(share: &Share) {
    println!("Shared {} as {}, {}.", share.folder, share.name, access(share));
    if share.smb && Path::new(&share.folder).starts_with("/tmp") {
        println!(
            "Nobody finds it from a PC: each person who signs in has a /tmp of their own. Share a \
             folder that is elsewhere."
        );
    }
}

/// `share set`.
fn set(args: &mut Args) -> Result<i32, Fail> {
    let share = described(args, "set")?;
    let here = serving::here()?;
    let before = read()?;
    let mut all = before.clone();
    all.shares.retain(|other| other.folder != share.folder);
    all.add(share.clone()).map_err(fail)?;
    let change = serving::Change::to(&all, Some((&share, &here)))?;
    // What a PC asks for is there before it can ask.
    keep(&all)?;
    let open = change.make().or_else(|why| {
        // The list shows nothing as shared that is not.
        keep(&before)?;
        Err(why)
    })?;
    say_shared(&share);
    for (port, networks) in open {
        let networks: Vec<String> =
            networks.iter().map(|(address, prefix)| format!("{address}/{prefix}")).collect();
        println!("Port {port} is open to {}.", networks.join(", "));
    }
    Ok(0)
}

/// `share add`.
fn add(args: &mut Args) -> Result<i32, Fail> {
    let share = described(args, "add")?;
    let mut all = read()?;
    all.add(share.clone()).map_err(fail)?;
    keep(&all)?;
    say_shared(&share);
    if !is_on(SERVICE) {
        println!("Sharing is off; `share on` turns it on.");
    }
    if !share.nfs.is_empty() {
        println!("NFS clients on {} mount it as :/{}.", share.nfs.join(", "), share.name);
        let keytab = kerberos::keytab::PATH;
        if share.nfs_sec.iter().any(|sec| sec.starts_with("krb5")) && !Path::new(keytab).exists() {
            println!(
                "Kerberos needs nfs/HOST's key in {keytab}: get it from the realm's \
                 administrator (kadmin's ktadd)."
            );
        }
        if !is_on(NFS_SERVICE) {
            println!("NFS is off; `share nfs on` turns it on.");
        }
    }
    Ok(0)
}

/// `share remove`.
fn remove(args: &mut Args) -> Result<i32, Fail> {
    let mut names = Vec::new();
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Operand(operand) => names.push(operand.to_string_lossy().into_owned()),
            other => return Err(args.unknown(&other)),
        }
    }
    let [name] = <[String; 1]>::try_from(names)
        .map_err(|_| usage("share remove takes a share's name: share remove NAME".into()))?;
    root_only("stops sharing folders")?;
    let mut all = read()?;
    // By its own name, which may differ from `name` in case.
    let Some(shared) = all.find(&name).map(|share| share.name.clone()) else {
        return Err(fail(format!("no share is called {name}")));
    };
    all.remove(&name);
    let change = serving::Change::to(&all, None)?;
    keep(&all)?;
    let made = change.make();
    // What serves the shares goes by the list, whatever became of the rest.
    println!("Stopped sharing {shared}; PCs connected to it are told so.");
    made?;
    Ok(0)
}

/// `share nfs on` and `share nfs off`.
fn nfs(args: &mut Args) -> Result<i32, Fail> {
    let Some(Arg::Operand(which)) = args.next()? else {
        return Err(usage("share nfs takes on or off: share nfs on".into()));
    };
    match which.to_str() {
        Some("on") => turn(args, NFS_SERVICE, true),
        Some("off") => turn(args, NFS_SERVICE, false),
        _ => Err(usage("share nfs takes on or off: share nfs on".into())),
    }
}

/// `share on` and `share off`, and `share nfs on` and `off`: `service`
/// starts or stops, now and at each boot.
fn turn(args: &mut Args, service: &str, on: bool) -> Result<i32, Fail> {
    nothing_more(args)?;
    let what = if service == NFS_SERVICE { "NFS" } else { "sharing" };
    root_only(&format!("turns {what} {}", if on { "on" } else { "off" }))?;
    servicefiles::turn(service, on)?;
    if !on {
        serving::forget(service)?;
    }
    if service == NFS_SERVICE {
        if !on {
            println!("NFS is off; its clients' mounts stop answering.");
            return Ok(0);
        }
        println!("NFS is on: nfsd(8) serves on port 2049, and starts at each boot.");
        if !read()?.shares.iter().any(|s| !s.nfs.is_empty()) {
            println!(
                "No share names a network yet; `share add --nfs NETWORK NAME FOLDER` adds one."
            );
        }
        return Ok(0);
    }
    if on {
        println!("Sharing is on: smbd(8) serves the shares on port 445, and starts at each boot.");
        if read()?.shares.is_empty() {
            println!("No folder is shared yet; `share add NAME FOLDER` shares one.");
        }
        println!("Each person signs in with their sharing password: `share password`.");
        return Ok(0);
    }
    // smbd ends them as it stops; this ends any it could not.
    let ended = match account::ask(&Request::EndShares)? {
        Answer::Done(count) => count,
        Answer::Refused(why) => return Err(fail(why)),
    };
    println!(
        "Sharing is off; {} share sessions ended.",
        if ended.is_empty() { "0" } else { &ended }
    );
    Ok(0)
}

/// `share password`.
fn password(args: &mut Args) -> Result<i32, Fail> {
    let (mut clear, mut name) = (false, None);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(l) if l == "clear" => clear = true,
            Arg::Operand(operand) if name.is_none() => {
                name = Some(operand.to_string_lossy().into_owned());
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let name = match name {
        Some(name) => name,
        None => account::own_name()?,
    };
    let root = util::own_user() == 0;
    let mut input = Input::new();
    if let Input::Terminal = input {
        if clear {
            eprintln!(
                "Clearing the sharing password of {name}: PCs can no longer sign in as {name}."
            );
        } else {
            eprintln!(
                "Setting the sharing password of {name}, which PCs sign in to the shares with."
            );
        }
    }
    // Root sets anyone's without theirs.
    let current = if root { Vec::new() } else { input.password("Your login password: ")? };
    let new = if clear { None } else { Some(input.new_password(&name)?) };
    match account::ask(&Request::SharePassword { name: name.clone(), current, new })? {
        Answer::Done(_) if clear => eprintln!("The sharing password of {name} is cleared."),
        Answer::Done(_) => eprintln!("The sharing password of {name} is set."),
        Answer::Refused(why) => return Err(fail(why)),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_notes_its_folder_and_misses_it_when_it_is_gone() {
        let place = std::env::temp_dir().canonicalize().unwrap();
        let place = place.join(format!("share-folder-{}", std::process::id()));
        let _ = fs::remove_dir_all(&place);
        let at = |name: &str| place.join(name);
        fs::create_dir_all(at("lake")).unwrap();
        std::os::unix::fs::symlink("lake", at("link")).unwrap();
        // By a link the folder that it leads to is shared.
        let (folder, inode) = found(&at("link")).unwrap();
        assert_eq!(Path::new(&folder), at("lake"));
        assert_eq!(inode, Some(fs::metadata(at("lake")).unwrap().ino()));
        assert!(found(&at("missing")).is_err());
        let share = |inode| {
            let text = format!("[[share]]\nname = \"Lake\"\nfolder = \"{folder}\"\n");
            let share = shares::from_toml(&text).unwrap().shares.remove(0);
            Share { inode, ..share }
        };
        let (noted, of_its_path) = (share(inode), share(None));
        assert!(!is_gone(&noted) && !is_gone(&of_its_path));
        fs::rename(at("lake"), at("moved")).unwrap();
        assert!(is_gone(&noted) && is_gone(&of_its_path));
        // Another folder in its place is not the shared one.
        fs::create_dir(at("lake")).unwrap();
        assert!(is_gone(&noted) && !is_gone(&of_its_path));
        fs::remove_dir(at("lake")).unwrap();
        std::os::unix::fs::symlink("moved", at("lake")).unwrap();
        assert!(is_gone(&noted) && is_gone(&of_its_path));
        fs::remove_dir_all(&place).unwrap();
    }
}
