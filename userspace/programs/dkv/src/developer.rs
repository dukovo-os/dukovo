// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of a developer's own key: a minisign key without a password in
//! `developer.key`, its public half in `developer.pub`, and in
//! `developer.copied` the public half of the key that a copy was made of.
//! bundle(1) and `dukovo` keep them, each in the folder that is its own to
//! choose, and on Dukovo that is one folder.
//!
//! Who has the key can publish updates of the developer's apps, and who
//! loses it cannot. So it is made once and never replaced by itself, only
//! its owner may read it, and the one way out of its folder is a copy that
//! a password locks.
//!
//! What fails names the file, in words for the person.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::minisign::{PublicKey, SecretKey};

/// The key's file in its folder.
pub const SECRET: &str = "developer.key";
/// The public half's.
pub const PUBLIC: &str = "developer.pub";
/// Holds the public half once a copy of the key was written.
const COPIED: &str = "developer.copied";
/// The comment in the key's file.
const COMMENT: &str = "Dukovo developer key: it signs your own builds; keep it to yourself";
/// The most of a key's file that is read: minisign's are under 300 bytes.
const FILE_MAX: u64 = 4096;

/// A developer key that is in its file.
#[derive(Debug)]
pub struct Key {
    /// Its public half.
    pub public: PublicKey,
    /// The file it is in.
    pub path: PathBuf,
    /// Whether a copy of it was written.
    pub copied: bool,
    /// When its file was made, as the file system says.
    pub made: Option<SystemTime>,
    secret: SecretKey,
}

/// Why a key was not taken as the developer's.
#[derive(Debug, PartialEq, Eq)]
pub enum NotTaken {
    /// There is another, which nobody said to replace.
    Another(PublicKey),
    /// Something failed.
    Failed(String),
}

impl fmt::Display for NotTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotTaken::Another(public) => {
                write!(f, "you have a developer key already, {}", public.encoded())
            }
            NotTaken::Failed(why) => f.write_str(why),
        }
    }
}

/// `result`, whose failure is `what` of the file or folder at `path`.
fn at<T>(result: io::Result<T>, what: &str, path: &Path) -> Result<T, String> {
    result.map_err(|why| format!("{what} {}: {why}", path.display()))
}

/// The text of the file at `path`, if there is one.
///
/// # Errors
///
/// When it does not read, or is longer than a key's file.
pub fn text_of(path: &Path) -> Result<Option<String>, String> {
    let file = match fs::File::open(path) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => at(file, "reading", path)?,
    };
    let mut text = String::new();
    at(file.take(FILE_MAX + 1).read_to_string(&mut text), "reading", path)?;
    if text.len() as u64 > FILE_MAX {
        return Err(format!("{}: it is too long for a key", path.display()));
    }
    Ok(Some(text))
}

impl Key {
    /// The key in `folder`, if there is one.
    ///
    /// # Errors
    ///
    /// When there is one that does not read.
    pub fn read(folder: &Path) -> Result<Option<Key>, String> {
        let path = folder.join(SECRET);
        let Some(text) = text_of(&path)? else { return Ok(None) };
        let secret = SecretKey::read(&text).map_err(|why| format!("{}: {why}", path.display()))?;
        let public = secret.public();
        let copied = text_of(&folder.join(COPIED))?;
        let copied = copied.is_some_and(|text| text.trim() == public.encoded());
        let made = fs::metadata(&path).and_then(|meta| meta.modified()).ok();
        Ok(Some(Key { public, path, copied, made, secret }))
    }

    /// Makes a key in `folder` from random bytes: 40 for the key and 32 for
    /// its file's salt. One that another program made there first is taken
    /// instead.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn make(folder: &Path, random: &[u8; 40], salt: &[u8; 32]) -> Result<Key, String> {
        let secret = SecretKey::generate(random)?;
        make_folder(folder)?;
        let path = folder.join(SECRET);
        match write_new(&path, &secret.file(COMMENT, salt)) {
            Ok(()) => write_public(folder, &secret.public())?,
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            failed => at(failed, "writing", &path)?,
        }
        Key::read(folder)?.ok_or_else(|| format!("{} was not made", path.display()))
    }

    /// The secret half, to sign with.
    #[must_use]
    pub fn secret(&self) -> &SecretKey {
        &self.secret
    }

    /// The secret half alone.
    #[must_use]
    pub fn into_secret(self) -> SecretKey {
        self.secret
    }

    /// When a copy of it was last written, if one was.
    #[must_use]
    pub fn copied_on(&self) -> Option<SystemTime> {
        let note = self.path.with_file_name(COPIED);
        self.copied.then(|| fs::metadata(note).and_then(|found| found.modified()).ok())?
    }

    /// Writes a copy of it, locked with `password`, to `file`, which must
    /// not be there, and notes that there is one. `salt` is random.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn copy(&self, file: &Path, password: &[u8], salt: &[u8; 32]) -> Result<(), String> {
        self.copy_text(file, &self.secret.locked_file(COMMENT, salt, password)?)
    }

    /// Writes `locked`, which is a copy of it, to `file`, and notes that.
    fn copy_text(&self, file: &Path, locked: &str) -> Result<(), String> {
        at(write_new(file, locked), "writing", file)?;
        let note = self.path.with_file_name(COPIED);
        at(fs::write(&note, format!("{}\n", self.public.encoded())), "writing", &note)
    }
}

/// Makes `secret` the key in `folder`, in place of another only when
/// `replace` says so, and gives where the one it replaced is kept. `salt` is
/// random.
///
/// # Errors
///
/// When there is another, or it cannot be written.
pub fn take(
    folder: &Path,
    secret: &SecretKey,
    salt: &[u8; 32],
    replace: bool,
) -> Result<Option<PathBuf>, NotTaken> {
    let old = Key::read(folder).map_err(NotTaken::Failed)?;
    if let Some(old) = &old {
        if old.public == secret.public() {
            return Ok(None);
        }
        if !replace {
            return Err(NotTaken::Another(old.public));
        }
    }
    put(folder, secret, salt, old.as_ref()).map_err(NotTaken::Failed)
}

/// Writes `secret` as the key in `folder`, and `old`, which it replaces,
/// beside it.
fn put(
    folder: &Path,
    secret: &SecretKey,
    salt: &[u8; 32],
    old: Option<&Key>,
) -> Result<Option<PathBuf>, String> {
    let mut kept = None;
    if let Some(old) = old {
        let beside = folder.join(format!("developer-{}.key", old.public.id));
        match write_new(&beside, &text_of(&old.path)?.unwrap_or_default()) {
            // It was kept before.
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            written => at(written, "writing", &beside)?,
        }
        kept = Some(beside);
    }
    make_folder(folder)?;
    // Written beside the old one and moved over it, so that there is a
    // whole key at every moment.
    let fresh = folder.join(format!("{SECRET}.new"));
    match fs::remove_file(&fresh) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => {}
        removed => at(removed, "removing", &fresh)?,
    }
    at(write_new(&fresh, &secret.file(COMMENT, salt)), "writing", &fresh)?;
    let path = folder.join(SECRET);
    at(fs::rename(&fresh, &path), "writing", &path)?;
    write_public(folder, &secret.public())?;
    Ok(kept)
}

fn write_public(folder: &Path, public: &PublicKey) -> Result<(), String> {
    let path = folder.join(PUBLIC);
    at(fs::write(&path, public.file()), "writing", &path)
}

/// Makes the folder of keys, which on Unix only its owner may open.
fn make_folder(folder: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    at(builder.create(folder), "making", folder)
}

/// Makes the file `path`, which must not be there, and which on Unix only
/// its owner may read.
fn write_new(path: &Path, text: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: [u8; 32] = [3; 32];

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let folder =
            std::env::temp_dir().join(format!("dkv-developer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Scratch(folder)
    }

    fn made(folder: &Path) -> Key {
        Key::make(folder, &[5; 40], &SALT).unwrap()
    }

    #[test]
    fn a_key_is_made_once_and_never_replaced() {
        let folder = scratch("made");
        assert!(Key::read(&folder.0).unwrap().is_none());
        let key = made(&folder.0);
        let text = fs::read_to_string(&key.path).unwrap();
        assert!(SecretKey::read(&text).is_ok());
        let public = fs::read_to_string(folder.0.join(PUBLIC)).unwrap();
        assert_eq!(PublicKey::read(&public).unwrap(), key.public);
        let again = Key::make(&folder.0, &[6; 40], &SALT).unwrap();
        assert_eq!(again.public, key.public);
        assert_eq!(fs::read_to_string(&key.path).unwrap(), text);
        assert!(!key.copied && key.copied_on().is_none() && key.made.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn only_its_owner_may_read_the_key() {
        use std::os::unix::fs::PermissionsExt;
        let folder = scratch("mode");
        let key = made(&folder.0);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&key.path), 0o600);
        assert_eq!(mode(&folder.0), 0o700);
    }

    #[test]
    fn a_file_that_is_no_key_is_an_error_and_not_a_missing_key() {
        let folder = scratch("broken");
        fs::create_dir_all(&folder.0).unwrap();
        fs::write(folder.0.join(SECRET), "x").unwrap();
        assert!(Key::read(&folder.0).unwrap_err().contains(SECRET));
        assert!(Key::make(&folder.0, &[5; 40], &SALT).is_err());
        fs::write(folder.0.join(SECRET), "x".repeat(5000)).unwrap();
        assert!(Key::read(&folder.0).unwrap_err().contains("too long"));
    }

    #[test]
    fn a_copy_is_noted_and_never_overwrites_a_file() {
        let folder = scratch("copy");
        let key = made(&folder.0.join("here"));
        let file = folder.0.join("copy.key");
        // Locking a key is minisign's to test: it is slow on purpose.
        key.copy_text(&file, "locked").unwrap();
        let key = Key::read(&folder.0.join("here")).unwrap().unwrap();
        assert!(key.copied && key.copied_on().is_some());
        assert!(key.copy_text(&file, "another").unwrap_err().contains("copy.key"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "locked");
    }

    #[test]
    fn another_key_takes_the_place_of_one_only_when_asked_and_that_is_kept() {
        let folder = scratch("take");
        let [first, second] = [[1; 40], [2; 40]].map(|random| SecretKey::generate(&random).unwrap());
        assert_eq!(take(&folder.0, &first, &SALT, false), Ok(None));
        assert_eq!(take(&folder.0, &first, &SALT, false), Ok(None), "the same key is no other");
        let refused = take(&folder.0, &second, &SALT, false).unwrap_err();
        assert_eq!(refused, NotTaken::Another(first.public()));
        assert!(refused.to_string().contains(&first.public().encoded()));
        assert_eq!(Key::read(&folder.0).unwrap().unwrap().public, first.public());
        let kept = take(&folder.0, &second, &SALT, true).unwrap().unwrap();
        assert_eq!(Key::read(&folder.0).unwrap().unwrap().public, second.public());
        let kept = SecretKey::read(&fs::read_to_string(kept).unwrap()).unwrap();
        assert_eq!(kept.public(), first.public());
    }
}
