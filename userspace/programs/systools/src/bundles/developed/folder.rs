// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folder an app runs from, as its developer's tools made it (ADR
//! 1244), and the check that bundled(8) and the app's runner each make of
//! it before the app starts.
//!
//! What is checked, each time and by both:
//!
//! - every part of the folder's path is a folder and none is a link, and the
//!   folder and all that is in it belong to the person, with nobody else
//!   allowed to change any of it;
//! - the list of its files is signed, by the key bundled finds among the
//!   person's, and bundled gives the runner the list's SHA-256 and the key,
//!   so that both checked one and the same build;
//! - the folder holds the files of that list and no others, each with the
//!   SHA-256 the list has for it: no link, device, pipe, socket or set-ID
//!   program, and no more than an install takes.
//!
//! All of it is done on descriptors: the folder is opened once, each name is
//! looked up beneath the folder above it, one part at a time, and what is
//! read is what the owner and mode were asked of. So another folder put in
//! the place of the one that was checked is not run: the app is given the
//! descriptor.
//!
//! What does not hold: a folder is not sealed, as an installed bundle's is.
//! The programs that the person runs with their own access can change a file
//! in it after it was checked, and so can an app of the person's that may
//! change that folder. The first gain nothing by it, since they can sign
//! another build as well: the developer key is the person's file too. The
//! second gains the rights of the `.dev` app, whose data and answers are apart
//! from every installed app's, or the person's own by a command that runs with
//! their access. It could have had both from the source in such a folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;

use manifest::bundle::{Arch, Manifest};

use crate::bundles::MANIFEST;
use crate::bundles::folder::{DEPTH_MAX, Dir, fd_stat};
use crate::bundles::minisign::PublicKey;
use crate::bundles::signed::{self, LIST_MAX, MANIFEST_MAX, SIGNATURE_MAX};
use crate::bundles::sums::{self, Entry, FILES_MAX, LIST, SIGNATURE};

/// The longest path of such a folder: far longer than people make them, and
/// short enough that a line of the protocol holds one beside all else.
pub const PATH_MAX: usize = 1024;
/// The most bytes a folder's files take together. An install is held to what
/// its archive brings; a file in a folder can claim any size and take no
/// room, and each start reads them all. This is several times what the
/// largest apps' unstripped builds take, and is read in seconds.
pub const BYTES_MAX: u64 = 8 << 30;

/// Checks the path of a folder an app runs from: a whole one of at most
/// [`PATH_MAX`] bytes, with no empty part, no `.` or `..` and no control
/// character.
///
/// # Errors
///
/// When `path` is none.
pub fn check_path(path: &str) -> Result<(), String> {
    let parts_ok = path
        .strip_prefix('/')
        .is_some_and(|rest| rest.split('/').all(|part| !matches!(part, "" | "." | "..")));
    if path.len() > PATH_MAX {
        return Err(format!("the folder's path is longer than {PATH_MAX} bytes"));
    }
    if !parts_ok || path.chars().any(char::is_control) {
        return Err(format!("{path:?} is not a whole path of a folder"));
    }
    Ok(())
}

/// Opens the folder at `path`, one part of the path at a time and through no
/// link, whoever could put one there.
///
/// # Errors
///
/// When a part of it is no folder, or `path` is no path of one.
pub fn open(path: &str) -> io::Result<Dir> {
    check_path(path).map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, why))?;
    let mut folder = Dir::open("/")?;
    for part in path.split('/').skip(1) {
        folder = folder.dir_at(part)?;
    }
    Ok(folder)
}

/// Checks that what `st` is of, `path` in the folder or the folder itself,
/// is `uid`'s and nobody else's to change. An access list of a file cannot
/// give more than the mode's group bits, so they say that of it too.
pub(super) fn check_theirs(st: &libc::stat, uid: u32, path: &str) -> Result<(), String> {
    if st.st_uid != uid {
        return Err(format!(
            "{path} belongs to another account: an app runs only from a folder that is yours, \
             with all in it"
        ));
    }
    if st.st_mode & 0o022 != 0 {
        return Err(format!(
            "{path} may be changed by others than you: `chmod -R go-w` on the folder ends that"
        ));
    }
    Ok(())
}

/// What a folder says it is, by the list its key signed.
#[derive(Debug)]
pub struct Signed {
    /// The key.
    pub key: PublicKey,
    /// The SHA-256 of its list of files, in hex.
    pub list: String,
    pub manifest: Manifest,
    pub listed: Vec<Entry>,
}

/// Reads the list, its signature and the manifest of `folder`, which is to
/// be `uid`'s. The files are not looked at: [`check_files`] does that.
///
/// # Errors
///
/// When the folder is not theirs alone, or what is read does not hold.
pub fn read_signed(folder: &Dir, uid: u32) -> Result<Signed, String> {
    check_theirs(&folder.stat().map_err(|e| format!("the folder: {e}"))?, uid, "the folder")?;
    let read = |name: &str, max: u64| {
        let (bytes, st) = folder.read(name, max).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound if name == SIGNATURE => {
                "it is not signed: `bundle sign` signs it with your developer key".to_string()
            }
            _ => format!("{name}: {e}"),
        })?;
        check_theirs(&st, uid, name)?;
        Ok::<_, String>(bytes)
    };
    let signature = read(SIGNATURE, SIGNATURE_MAX)?;
    let list = read(LIST, LIST_MAX)?;
    let (key, _, listed) = signed::check_list(&list, &signature)?;
    let manifest = signed::manifest_of(&read(MANIFEST, MANIFEST_MAX)?, &listed)?;
    Ok(Signed { key, list: sums::hex(&sums::sha256(&list)), manifest, listed })
}

/// Checks that `folder`, which is to be `uid`'s, holds the files `listed`
/// and no others, each as its list has it, and that the programs of
/// `manifest` for this kind of machine may be run: how many bytes they take.
///
/// # Errors
///
/// For the first thing that is not so.
pub fn check_files(
    folder: &Dir,
    uid: u32,
    manifest: &Manifest,
    listed: &[Entry],
) -> Result<u64, String> {
    let programs = manifest.programs.iter().flat_map(|(_, program)| program.path.iter());
    let mut walk = Walk {
        uid,
        wanted: listed.iter().map(|entry| (entry.path.as_str(), entry.sha256)).collect(),
        // A WebAssembly module is not run as a program is.
        programs: programs.filter(|(arch, _)| **arch != Arch::Wasm).map(|(_, p)| &*p.0).collect(),
        sizes: BTreeMap::new(),
        names: 0,
        bytes: 0,
    };
    walk.folder(folder, "", 0)?;
    if let Some(path) = walk.wanted.keys().next() {
        return Err(format!("{path}: in its signed list, but not in the folder"));
    }
    signed::check_skills(manifest, listed, |path| walk.sizes.get(path).copied())?;
    Ok(walk.bytes)
}

/// The walk of [`check_files`].
struct Walk<'a> {
    uid: u32,
    /// The files not met yet, with the SHA-256 of each.
    wanted: BTreeMap<&'a str, [u8; 32]>,
    /// The files that are to be programs.
    programs: BTreeSet<&'a str>,
    /// The bytes of each file met.
    sizes: BTreeMap<&'a str, u64>,
    /// How many names were met, folders' too.
    names: usize,
    bytes: u64,
}

impl Walk<'_> {
    /// Walks `folder`, which is `within` the app's, `depth` folders below it.
    fn folder(&mut self, folder: &Dir, within: &str, depth: usize) -> Result<(), String> {
        if depth > DEPTH_MAX {
            return Err(format!("{within}: its folders go too deep"));
        }
        let shown = if within.is_empty() { "the folder" } else { within };
        check_theirs(&folder.stat().map_err(|e| format!("{shown}: {e}"))?, self.uid, shown)?;
        for name in folder.names_iter().map_err(|e| format!("{shown}: {e}"))? {
            self.names += 1;
            if self.names > FILES_MAX {
                return Err(format!("it holds more than {FILES_MAX} files and folders"));
            }
            let path = if within.is_empty() { name.clone() } else { format!("{within}/{name}") };
            let st = folder.stat_at(&name).map_err(|e| format!("{path}: {e}"))?;
            let kind = st.map(|st| st.st_mode & libc::S_IFMT);
            match kind {
                Some(libc::S_IFDIR) => {
                    let inner = folder.dir_at(&name).map_err(|e| format!("{path}: {e}"))?;
                    self.folder(&inner, &path, depth + 1)?;
                }
                Some(libc::S_IFREG) => self.file(folder, &name, &path)?,
                Some(libc::S_IFLNK) => {
                    return Err(format!("{path}: a symbolic link, which a bundle may not hold"));
                }
                Some(_) => {
                    return Err(format!(
                        "{path}: a device file, pipe or socket, which a bundle may not hold"
                    ));
                }
                // A name that is not UTF-8 is not there as it was given.
                None => return Err(format!("{path}: it went as it was checked, or is not UTF-8")),
            }
        }
        Ok(())
    }

    /// Checks the file `name` of `folder`, which is `path` in the app's.
    fn file(&mut self, folder: &Dir, name: &str, path: &str) -> Result<(), String> {
        let file = folder.open_at(name, false).map_err(|e| format!("{path}: {e}"))?;
        let st = fd_stat(&file).map_err(|e| format!("{path}: {e}"))?;
        if st.st_mode & libc::S_IFMT != libc::S_IFREG {
            return Err(format!("{path}: it changed as it was checked"));
        }
        check_theirs(&st, self.uid, path)?;
        if path == LIST || path == SIGNATURE {
            return Ok(());
        }
        let Some((&path, _)) = self.wanted.get_key_value(path) else {
            return Err(format!("{path}: not in its signed list: it was added after signing"));
        };
        if st.st_mode & (libc::S_ISUID | libc::S_ISGID) != 0 {
            return Err(format!("{path}: it has set-ID bits, which a bundle's files may not have"));
        }
        if self.programs.contains(path) && st.st_mode & 0o111 == 0 {
            return Err(format!("{path}: a program that may not be run: `chmod +x` it"));
        }
        let size = u64::try_from(st.st_size).unwrap_or(u64::MAX);
        self.bytes = self.bytes.saturating_add(size);
        if self.bytes > BYTES_MAX {
            return Err(format!("its files take more than {} GiB", BYTES_MAX >> 30));
        }
        self.sizes.insert(path, size);
        let hash = hash_of(file, size).map_err(|e| format!("{path}: {e}"))?;
        if self.wanted.remove(path) != Some(hash) {
            return Err(format!("{path}: changed since it was signed"));
        }
        Ok(())
    }
}

/// The SHA-256 of the `size` bytes of `file`, and of the one after them, if
/// it grew: of no more, so that a file that goes on growing ends.
///
/// # Errors
///
/// What reading it fails with.
pub fn hash_of(file: OwnedFd, size: u64) -> io::Result<[u8; 32]> {
    let mut file = File::from(file).take(size.saturating_add(1));
    let mut hasher = sums::Hasher::default();
    let mut buffer = vec![0u8; 64 << 10];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hasher.finish()),
            Ok(n) => hasher.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Opens the file `path` of the checked folder `folder`, one part at a time
/// and through no link.
///
/// # Errors
///
/// When it is not there.
pub fn open_file(folder: &Dir, path: &str) -> io::Result<OwnedFd> {
    let Some((within, name)) = path.rsplit_once('/') else { return folder.open_at(path, false) };
    let mut parts = within.split('/');
    let mut at = folder.dir_at(parts.next().unwrap_or_default())?;
    for part in parts {
        at = at.dir_at(part)?;
    }
    at.open_at(name, false)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::super::testing::{App, key, own_uid};
    use super::*;

    /// What checking all of `app`'s folder comes to for the account `uid`.
    fn checked(app: &App, uid: u32) -> Result<Signed, String> {
        let folder = open(app.path()).map_err(|e| e.to_string())?;
        let signed = read_signed(&folder, uid)?;
        check_files(&folder, uid, &signed.manifest, &signed.listed)?;
        Ok(signed)
    }

    fn refused(app: &App) -> String {
        checked(app, own_uid()).unwrap_err()
    }

    #[test]
    fn a_signed_folder_of_ones_own_is_what_its_list_says() {
        let app = App::new("whole", &key(1));
        let signed = checked(&app, own_uid()).unwrap();
        assert_eq!(signed.key, key(1).public());
        assert_eq!(signed.manifest.id.0, "org.example.notes");
        let list = fs::read(app.at(LIST)).unwrap();
        assert_eq!(signed.list, sums::hex(&sums::sha256(&list)));
        let folder = open(app.path()).unwrap();
        let mut text = String::new();
        let file = open_file(&folder, "data/words/list.txt").unwrap();
        File::from(file).read_to_string(&mut text).unwrap();
        assert_eq!(text, "one two\n");
        assert!(open_file(&folder, "data/words/none").is_err());
    }

    #[test]
    fn a_folder_of_another_account_is_refused() {
        let app = App::new("another", &key(1));
        let why = checked(&app, own_uid() + 1).unwrap_err();
        assert!(why.contains("the folder belongs to another account"), "{why}");
    }

    #[test]
    fn a_folder_that_others_may_change_is_refused_wherever_that_is() {
        for (at, mode) in [
            ("", 0o777),
            ("", 0o775),
            ("data/words", 0o757),
            ("bin/notes", 0o775),
            ("manifest.json", 0o664),
            (LIST, 0o646),
            (SIGNATURE, 0o664),
        ] {
            let app = App::new("writable", &key(1));
            fs::set_permissions(app.at(at), Permissions::from_mode(mode)).unwrap();
            let why = refused(&app);
            assert!(why.contains("may be changed by others than you"), "{at} {mode:o}: {why}");
        }
    }

    #[test]
    fn a_changed_file_is_refused_and_so_is_one_that_grew() {
        for text in ["one six\n", "one two\nthree\n", ""] {
            let app = App::new("changed", &key(1));
            fs::write(app.at("data/words/list.txt"), text).unwrap();
            assert_eq!(refused(&app), "data/words/list.txt: changed since it was signed");
        }
        let app = App::new("changed-manifest", &key(1));
        let manifest = fs::read_to_string(app.at(MANIFEST)).unwrap();
        fs::write(app.at(MANIFEST), manifest.replace("1.2.0", "1.3.0")).unwrap();
        assert_eq!(refused(&app), "manifest.json: changed since it was signed");
    }

    #[test]
    fn a_file_that_is_not_in_the_list_is_refused_and_so_is_one_that_is_gone() {
        let app = App::new("added", &key(1));
        fs::write(app.at("data/more"), "more").unwrap();
        assert!(refused(&app).starts_with("data/more: not in its signed list"));
        fs::remove_file(app.at("data/more")).unwrap();
        fs::remove_file(app.at("data/words/list.txt")).unwrap();
        assert_eq!(refused(&app), "data/words/list.txt: in its signed list, but not in the folder");
    }

    #[test]
    fn a_list_or_a_signature_of_something_else_is_refused() {
        let app = App::new("unsigned", &key(1));
        fs::remove_file(app.at(SIGNATURE)).unwrap();
        assert!(refused(&app).starts_with("it is not signed: `bundle sign`"));

        let app = App::new("relisted", &key(1));
        let list = fs::read_to_string(app.at(LIST)).unwrap();
        let (_, all_but_one) = list.split_once('\n').unwrap();
        fs::write(app.at(LIST), all_but_one).unwrap();
        assert!(refused(&app).starts_with("signature: "), "{}", refused(&app));
    }

    #[test]
    fn links_pipes_and_set_id_programs_are_refused() {
        let app = App::new("link", &key(1));
        symlink("/system", app.at("data/link")).unwrap();
        assert_eq!(refused(&app), "data/link: a symbolic link, which a bundle may not hold");

        let app = App::new("pipe", &key(1));
        make_pipe(&app.at("data/pipe"));
        let why = refused(&app);
        assert_eq!(why, "data/pipe: a device file, pipe or socket, which a bundle may not hold");

        let app = App::new("set-id", &key(1));
        fs::set_permissions(app.at("bin/notes"), Permissions::from_mode(0o4755)).unwrap();
        assert!(refused(&app).starts_with("bin/notes: it has set-ID bits"));
    }

    /// Makes a named pipe at `path`, as mkfifo(1) does.
    fn make_pipe(path: &std::path::Path) {
        let made = std::process::Command::new("mkfifo").args(["-m", "600"]).arg(path).status();
        assert!(made.unwrap().success());
    }

    #[test]
    fn a_program_that_may_not_be_run_says_so() {
        let app = App::new("not-a-program", &key(1));
        fs::set_permissions(app.at("bin/notes"), Permissions::from_mode(0o644)).unwrap();
        assert_eq!(refused(&app), "bin/notes: a program that may not be run: `chmod +x` it");
    }

    #[test]
    fn a_file_that_claims_more_than_a_folder_may_hold_is_not_read() {
        let app = App::new("sparse", &key(1));
        let file = File::options().write(true).open(app.at("data/words/list.txt")).unwrap();
        // Not every file system has files so long.
        if file.set_len(BYTES_MAX + 1).is_ok() {
            assert_eq!(refused(&app), "its files take more than 8 GiB");
        }
    }

    #[test]
    fn a_path_with_a_link_in_it_leads_nowhere() {
        let app = App::new("through-a-link", &key(1));
        let link = format!("{}-link", app.path());
        let _ = fs::remove_file(&link);
        symlink(app.path(), &link).unwrap();
        let (at_end, before) = (open(&link), open(&format!("{link}/data")));
        fs::remove_file(&link).unwrap();
        assert!(at_end.is_err() && before.is_err());
        assert!(open(&format!("{}/data", app.path())).is_ok());
    }

    #[test]
    fn a_path_is_a_whole_one_of_plain_parts() {
        for path in ["/users/alex/notes", "/shared/a folder/ñ"] {
            assert_eq!(check_path(path), Ok(()), "{path}");
        }
        let long = format!("/{}", "a".repeat(PATH_MAX));
        for path in ["", "/", "notes", "/a//b", "/a/", "/a/./b", "/a/../b", "/a\tb", "/a\nb", &long]
        {
            assert!(check_path(path).is_err(), "{path:?}");
        }
    }
}
