// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of a developer's own key: a minisign key in `developer.key`,
//! with a password only if the developer sets one, its public half in
//! `developer.pub`, and in `developer.copied` the public half of the key that
//! a copy was made of.
//! bundle(1) and `dukovo` keep them, each in the folder that is its own to
//! choose, and on Dukovo that is one folder.
//!
//! Who has the key can publish updates of the developer's apps, and who
//! loses it cannot. So it is made once and never replaced by itself, only
//! its owner may read it, and the one way out of its folder is a copy that
//! a password locks. A file of a key is whole under its name or not there
//! ([`secret_file`]), and none is ever written over: the key that another
//! takes the place of is kept in a file of its own first.
//!
//! A password hides which key a file holds, so the public half beside it is
//! what says so until it is opened, and is checked then.
//!
//! What fails names the file, in words for the person.

use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zeroize::Zeroizing;

use crate::minisign::{PublicKey, SecretKey};
use crate::secret_file;

/// The key's file in its folder.
pub const SECRET: &str = "developer.key";
/// The public half's.
pub const PUBLIC: &str = "developer.pub";
/// Holds the public half once a copy of the key was written.
const COPIED: &str = "developer.copied";
/// How the name of a key begins and ends that another took the place of; its
/// ID stands between.
const KEPT: (&str, &str) = ("developer-", ".key");
/// The comment in the key's file.
const COMMENT: &str = "Dukovo developer key: it signs your own builds; keep it to yourself";
/// The most of a key's file that is read: minisign's are under 300 bytes.
const FILE_MAX: u64 = 4096;

/// A developer key that is in its file.
pub struct Key {
    /// Its public half.
    pub public: PublicKey,
    /// The file it is in.
    pub path: PathBuf,
    /// Whether a copy of it was written.
    pub copied: bool,
    /// When its file was made, as the file system says.
    pub made: Option<SystemTime>,
    half: Half,
}

/// The secret half as its file has it.
enum Half {
    Open(SecretKey),
    /// The file's text, which a password opens.
    Locked(Zeroizing<String>),
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({} in {})", self.public.encoded(), self.path.display())
    }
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

/// The text of the key's file at `path`, if there is one.
///
/// # Errors
///
/// When it does not read, or is longer than a key's file.
pub fn text_of(path: &Path) -> Result<Option<Zeroizing<String>>, String> {
    let file = match fs::File::open(path) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => at(file, "reading", path)?,
    };
    // Room for the longest, so that no part stays where it grew from.
    let mut text = Zeroizing::new(String::with_capacity(FILE_MAX as usize + 1));
    at(file.take(FILE_MAX + 1).read_to_string(&mut text), "reading", path)?;
    if text.len() as u64 > FILE_MAX {
        return Err(format!("{}: it is too long for a key", path.display()));
    }
    Ok(Some(text))
}

/// The public half of the key in the file `path`, which stands beside it.
fn public_beside(path: &Path) -> PathBuf {
    path.with_extension("pub")
}

/// The key in the file `path`, if there is one, as far as it reads without a
/// password.
fn halves(path: &Path) -> Result<Option<(PublicKey, Half)>, String> {
    let Some(text) = text_of(path)? else { return Ok(None) };
    if !SecretKey::is_locked(&text) {
        let secret = SecretKey::read(&text).map_err(|why| format!("{}: {why}", path.display()))?;
        return Ok(Some((secret.public(), Half::Open(secret))));
    }
    let beside = public_beside(path);
    let public = text_of(&beside)?.and_then(|text| PublicKey::read(&text).ok());
    let public = public.ok_or_else(|| {
        format!(
            "{} is locked with a password, and {}, which says whose key it is, does not hold a \
             public key: put it back",
            path.display(),
            beside.display()
        )
    })?;
    Ok(Some((public, Half::Locked(text))))
}

impl Key {
    /// The key in `folder`, if there is one; what a password locks is not
    /// opened.
    ///
    /// # Errors
    ///
    /// When there is one that does not read.
    pub fn read(folder: &Path) -> Result<Option<Key>, String> {
        let path = folder.join(SECRET);
        let Some((public, half)) = halves(&path)? else { return Ok(None) };
        let copied = text_of(&folder.join(COPIED))?;
        let copied = copied.is_some_and(|text| text.trim() == public.encoded());
        let made = fs::metadata(&path).and_then(|meta| meta.modified()).ok();
        Ok(Some(Key { public, path, copied, made, half }))
    }

    /// The key in `folder` whose public half `is_wanted` picks: the
    /// developer's, or one that another took the place of ([`take`]).
    ///
    /// # Errors
    ///
    /// When the developer's key does not read.
    pub fn find(
        folder: &Path,
        is_wanted: impl Fn(&PublicKey) -> bool,
    ) -> Result<Option<Key>, String> {
        if let Some(key) = Key::read(folder)?.filter(|key| is_wanted(&key.public)) {
            return Ok(Some(key));
        }
        let Ok(entries) = fs::read_dir(folder) else { return Ok(None) };
        let is_kept = |name: &str| name.starts_with(KEPT.0) && name.ends_with(KEPT.1);
        let kept =
            entries.flatten().filter(|entry| entry.file_name().to_str().is_some_and(is_kept));
        let mut kept = kept.filter_map(|entry| {
            // One that does not read is not the one looked for.
            let (public, half) = halves(&entry.path()).ok()??;
            Some(Key { public, path: entry.path(), copied: false, made: None, half })
        });
        Ok(kept.find(|key| is_wanted(&key.public)))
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
        match secret_file::write(&path, &secret.file(COMMENT, salt)) {
            Ok(()) => write_public(&path, &secret.public())?,
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            failed => at(failed, "writing", &path)?,
        }
        Key::read(folder)?.ok_or_else(|| format!("{} was not made", path.display()))
    }

    /// Whether a password locks it.
    #[must_use]
    pub fn is_locked(&self) -> bool {
        matches!(self.half, Half::Locked(_))
    }

    /// The secret half, to sign with, opened with `password` if one locks
    /// it, which takes about a second.
    ///
    /// # Errors
    ///
    /// When the password is wrong, or the file holds another key than the
    /// public half beside it says.
    pub fn secret(&self, password: &[u8]) -> Result<SecretKey, String> {
        let text = match &self.half {
            Half::Open(secret) => return Ok(secret.clone()),
            Half::Locked(text) => text,
        };
        let secret = SecretKey::read_locked(text, password)?;
        if secret.public() != self.public {
            return Err(format!(
                "{} holds the key {}, and {} says {}: put the right one there",
                self.path.display(),
                secret.public().encoded(),
                public_beside(&self.path).display(),
                self.public.encoded()
            ));
        }
        Ok(secret)
    }

    /// Writes its file again, locked with `password`, or with none for
    /// `None`. `secret` is its secret half, and `salt` is random.
    ///
    /// # Errors
    ///
    /// When it cannot be written; the file is then as it was.
    pub fn lock(
        &self,
        secret: &SecretKey,
        password: Option<&[u8]>,
        salt: &[u8; 32],
    ) -> Result<(), String> {
        let text = match password {
            Some(password) => Zeroizing::new(secret.locked_file(COMMENT, salt, password)?),
            None => secret.file(COMMENT, salt),
        };
        self.lock_text(&text)
    }

    /// Writes `text`, which is this key, as its file.
    fn lock_text(&self, text: &str) -> Result<(), String> {
        // First, as it alone says which key a locked file holds.
        write_public(&self.path, &self.public)?;
        move_over(&self.path, text)
    }

    /// When a copy of it was last written, if one was.
    #[must_use]
    pub fn copied_on(&self) -> Option<SystemTime> {
        let note = self.path.with_file_name(COPIED);
        self.copied.then(|| fs::metadata(note).and_then(|found| found.modified()).ok())?
    }

    /// Writes a copy of it, locked with `password`, to `file`, which must
    /// not be there, and notes that there is one. `secret` is its secret
    /// half, and `salt` is random.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn copy(
        &self,
        secret: &SecretKey,
        file: &Path,
        password: &[u8],
        salt: &[u8; 32],
    ) -> Result<(), String> {
        self.copy_text(file, &secret.locked_file(COMMENT, salt, password)?)
    }

    /// Writes `locked`, which is a copy of it, to `file`, and notes that.
    fn copy_text(&self, file: &Path, locked: &str) -> Result<(), String> {
        at(secret_file::write(file, locked), "writing", file)?;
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
            // Its public half may be missing, from a time that could not
            // write it.
            write_public(&old.path, &old.public).map_err(NotTaken::Failed)?;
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
    let kept = old.map(|old| keep(folder, old)).transpose()?;
    make_folder(folder)?;
    let path = folder.join(SECRET);
    move_over(&path, &secret.file(COMMENT, salt))?;
    write_public(&path, &secret.public())?;
    Ok(kept)
}

/// Writes `text` as the key's file `path`, in place of the one there: beside
/// it, then moved over it, so that there is a whole key at every moment.
fn move_over(path: &Path, text: &str) -> Result<(), String> {
    let fresh = path.with_extension(format!("key.{}.next", std::process::id()));
    let _ = fs::remove_file(&fresh);
    let moved = secret_file::write(&fresh, text).and_then(|()| fs::rename(&fresh, path));
    if moved.is_err() {
        // The first failure is what is told, whether or not this works.
        let _ = fs::remove_file(&fresh);
    }
    at(moved, "writing", path)
}

/// Keeps `old`, the key in `folder`, in a file of its own there, which it
/// gives. One that is there already is that file only if this key is in it.
fn keep(folder: &Path, old: &Key) -> Result<PathBuf, String> {
    let beside = folder.join(format!("{}{}{}", KEPT.0, old.public.id, KEPT.1));
    let text = text_of(&old.path)?.unwrap_or_default();
    if old.is_locked() {
        write_public(&beside, &old.public)?;
    }
    match secret_file::write(&beside, &text) {
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {
            let found = halves(&beside).ok().flatten();
            if found.is_none_or(|(found, _)| found != old.public) {
                return Err(format!(
                    "{} is there and does not hold the key you have, which would be lost: move \
                     that file elsewhere, and run this again",
                    beside.display()
                ));
            }
        }
        written => at(written, "writing", &beside)?,
    }
    Ok(beside)
}

/// Writes `public` beside the key's file `key`.
fn write_public(key: &Path, public: &PublicKey) -> Result<(), String> {
    let path = public_beside(key);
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
        let [first, second] =
            [[1; 40], [2; 40]].map(|random| SecretKey::generate(&random).unwrap());
        assert_eq!(take(&folder.0, &first, &SALT, false), Ok(None));
        assert_eq!(take(&folder.0, &first, &SALT, false), Ok(None), "the same key is no other");
        let refused = take(&folder.0, &second, &SALT, false).unwrap_err();
        assert_eq!(refused, NotTaken::Another(first.public()));
        assert!(refused.to_string().contains(&first.public().encoded()));
        assert_eq!(Key::read(&folder.0).unwrap().unwrap().public, first.public());
        let kept = take(&folder.0, &second, &SALT, true).unwrap().unwrap();
        assert_eq!(Key::read(&folder.0).unwrap().unwrap().public, second.public());
        let found = SecretKey::read(&fs::read_to_string(&kept).unwrap()).unwrap();
        assert_eq!(found.public(), first.public());
        // The one that was replaced still signs the apps published with it.
        let find = |wanted: PublicKey| Key::find(&folder.0, |key| *key == wanted).unwrap();
        assert_eq!(find(first.public()).unwrap().path, kept);
        assert_eq!(find(second.public()).unwrap().path, folder.0.join(SECRET));
        assert!(find(SecretKey::generate(&[3; 40]).unwrap().public()).is_none());
    }

    #[test]
    fn a_key_is_never_lost_to_the_one_that_takes_its_place() {
        let folder = scratch("lost");
        let old = made(&folder.0);
        let other = SecretKey::generate(&[7; 40]).unwrap();
        let beside = folder.0.join(format!("developer-{}.key", old.public.id));
        // Half a key, as a full disk leaves one, and another whole one.
        let whole = other.file(COMMENT, &SALT);
        for text in ["", &whole[..200], &whole] {
            fs::write(&beside, text).unwrap();
            let said = take(&folder.0, &other, &SALT, true).unwrap_err().to_string();
            assert!(said.contains(&beside.display().to_string()), "{said}");
            assert_eq!(Key::read(&folder.0).unwrap().unwrap().public, old.public);
        }
        // The key itself, kept before, is as good as kept now.
        fs::copy(folder.0.join(SECRET), &beside).unwrap();
        assert_eq!(take(&folder.0, &other, &SALT, true), Ok(Some(beside)));
        assert_eq!(Key::read(&folder.0).unwrap().unwrap().public, other.public());
        let mut names: Vec<_> = fs::read_dir(&folder.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let kept = format!("developer-{}.key", old.public.id);
        assert_eq!(names, [&kept, SECRET, PUBLIC], "nothing else is left of the writing");
    }

    #[test]
    fn a_locked_key_says_whose_it_is_and_signs_only_with_its_password() {
        let folder = scratch("locked");
        let key = made(&folder.0);
        let secret = key.secret(&[]).unwrap();
        // With limits that are quick; `lock` itself only sets higher ones.
        let text = secret.locked_with(COMMENT, &SALT, b"open up", 32_768, 16 << 20).unwrap();
        key.lock_text(&text).unwrap();
        let locked = Key::read(&folder.0).unwrap().unwrap();
        assert!(locked.is_locked() && !key.is_locked());
        assert_eq!(locked.public, key.public);
        assert!(locked.secret(b"let me in").unwrap_err().contains("wrong"));
        assert_eq!(locked.secret(b"open up").unwrap().public(), key.public);

        // Another takes its place: it is kept locked, and still found.
        let other = SecretKey::generate(&[7; 40]).unwrap();
        let kept = take(&folder.0, &other, &SALT, true).unwrap().unwrap();
        assert_eq!(fs::read_to_string(&kept).unwrap(), text);
        let found = Key::find(&folder.0, |public| *public == key.public).unwrap().unwrap();
        assert!(found.is_locked() && found.path == kept);

        // The public half of another key, or none, is not taken for its own.
        fs::write(kept.with_extension("pub"), other.public().file()).unwrap();
        let swapped = Key::find(&folder.0, |public| *public == other.public()).unwrap().unwrap();
        assert!(!swapped.is_locked(), "the developer key comes first");
        fs::rename(&kept, folder.0.join(SECRET)).unwrap();
        let swapped = Key::read(&folder.0).unwrap().unwrap();
        assert!(swapped.secret(b"open up").unwrap_err().contains("holds the key"));
        fs::remove_file(folder.0.join(PUBLIC)).unwrap();
        assert!(Key::read(&folder.0).unwrap_err().contains(PUBLIC));

        // Without a password again.
        fs::write(folder.0.join(PUBLIC), key.public.file()).unwrap();
        let locked = Key::read(&folder.0).unwrap().unwrap();
        locked.lock(&secret, None, &SALT).unwrap();
        assert!(!Key::read(&folder.0).unwrap().unwrap().is_locked());
    }

    #[test]
    fn taking_the_same_key_again_puts_its_public_half_right() {
        let folder = scratch("public");
        let key = made(&folder.0);
        fs::write(folder.0.join(PUBLIC), "another").unwrap();
        assert_eq!(take(&folder.0, &key.secret(&[]).unwrap(), &SALT, false), Ok(None));
        let public = fs::read_to_string(folder.0.join(PUBLIC)).unwrap();
        assert_eq!(PublicKey::read(&public).unwrap(), key.public);
    }
}
