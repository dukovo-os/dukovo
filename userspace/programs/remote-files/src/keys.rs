// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's SSH keys and the computers they have met, in a process of
//! its own.
//!
//! The server of `/network` reads what other computers send, so it holds
//! nothing of the person's. `remote-files --keys` is the other half: authd(8)
//! starts it at the server's word, with `~/.ssh` and no network, and it ends
//! with the connection it was started for. It gives the keys' public halves
//! and signatures, and never a key.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Instant;

use file_work::lines;
use file_work::network::Secret;
use russh::keys::signature::Signer;
use russh::keys::ssh_encoding::Encode;
use russh::keys::ssh_key::known_hosts::HostPatterns;
use russh::keys::ssh_key::{Algorithm, PrivateKey, PublicKey};
use serde::{Deserialize, Serialize};
use sysapi::deadline::Deadline;

/// The files that ssh(1) looks for keys in, in its order, but for the kinds
/// that nothing here can sign with.
const FILES: [&str; 2] = ["id_ed25519", "id_ecdsa"];

/// The computers that all people of this computer have met.
const EVERYONES: &str = "/system/settings/ssh/ssh_known_hosts";

/// The most bytes read of a list of computers, and of a key.
const HOSTS_MAX: u64 = 8 << 20;
const KEY_MAX: u64 = 64 << 10;

/// What the server asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ask {
    /// The keys that a computer had, by its name in `known_hosts`:
    /// [`Say::Met`].
    Met(String),
    /// Writing down that a computer has this key: [`Say::Done`].
    Meet {
        /// Its name in `known_hosts`.
        name: String,
        /// The key, as `ssh-ed25519 AAAA...`.
        key: String,
    },
    /// The person's own keys: [`Say::Keys`].
    Keys,
    /// A signature of `data`: [`Say::Signed`], [`Say::Sealed`] or
    /// [`Say::Wrong`].
    Sign {
        /// The key's file, as [`Say::Keys`] has it.
        file: String,
        /// What to sign.
        data: Vec<u8>,
        /// What opens the key, if it is sealed.
        passphrase: Option<Secret>,
    },
}

/// What is answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Say {
    /// The keys of a computer.
    Met(Vec<Met>),
    /// The person's keys.
    Keys(Vec<Key>),
    /// The signature, as SSH sends it.
    Signed(Vec<u8>),
    /// The key is sealed, and no passphrase was given.
    Sealed,
    /// The passphrase does not open it.
    Wrong,
    /// It is done.
    Done,
    /// It was not done, for this reason.
    Failed(String),
}

/// A key that a computer had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Met {
    /// The key, as `ssh-ed25519 AAAA...`. Empty if the line has one that
    /// cannot be read, or of a kind that is not known here.
    pub key: String,
    /// Whether it is written down as one that nobody is to trust.
    pub is_revoked: bool,
    /// Where it is written.
    pub file: String,
    /// The line there, from 1.
    pub line: u32,
}

/// A key of the person's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// Its file.
    pub file: String,
    /// Its public half, as `ssh-ed25519 AAAA...`.
    pub public: String,
}

/// What reads the keys: `folder` is the person's `~/.ssh`.
pub struct Reader {
    folder: PathBuf,
}

/// Reads a file that is not to be longer than `max`.
fn read(path: &Path, max: u64) -> io::Result<String> {
    let mut text = String::new();
    // A FIFO there would be waited for without end.
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "no file, or too long a one"));
    }
    file.take(max).read_to_string(&mut text)?;
    Ok(text)
}

/// Whether `pattern` stands for `name`: `*` is any text, `?` any letter.
fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (
        pattern.chars().map(|c| c.to_ascii_lowercase()).collect(),
        name.chars().map(|c| c.to_ascii_lowercase()).collect(),
    );
    let (mut p, mut n) = (0, 0);
    // Where the last star was, and how much of the name it took.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => (p, n) = (p + 1, n + 1),
            _ => {
                let Some((at, took)) = star else { return false };
                star = Some((at, took + 1));
                (p, n) = (at + 1, took + 1);
            }
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// Whether the line of `patterns` is about the computer `name`.
fn is_about(patterns: &HostPatterns, name: &str) -> bool {
    match patterns {
        HostPatterns::Patterns(patterns) => {
            let excludes = |pattern: &String| {
                pattern.strip_prefix('!').is_some_and(|pattern| matches(pattern, name))
            };
            !patterns.iter().any(excludes) && patterns.iter().any(|pattern| matches(pattern, name))
        }
        HostPatterns::HashedName { salt, hash } => {
            let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, salt);
            ring::hmac::verify(&key, name.to_ascii_lowercase().as_bytes(), hash).is_ok()
        }
    }
}

/// The keys that the lines of `text`, from `file`, have for `name`. A line
/// about it whose key cannot be read is told as well: the computer had
/// another key than the one that it shows.
fn met(text: &str, file: &str, name: &str) -> Vec<Met> {
    let about = |(at, line): (usize, &str)| {
        // ssh(1) takes any blanks between the fields.
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (marker, rest) = match line.split_once(' ') {
            Some((marker, rest)) if marker.starts_with('@') => (Some(marker), rest),
            _ => (None, line.as_str()),
        };
        let is_revoked = match marker {
            None => false,
            Some("@revoked") => true,
            // Who signs the keys of other computers has none of their keys,
            // and a line with another mark is none to ssh(1) either.
            Some(_) => return None,
        };
        let (patterns, key) = rest.split_once(' ').unwrap_or((rest, ""));
        if !is_about(&patterns.parse().ok()?, name) {
            return None;
        }
        let key = PublicKey::from_openssh(key).ok().as_ref().and_then(bare).unwrap_or_default();
        Some(Met { key, is_revoked, file: file.into(), line: u32::try_from(at + 1).ok()? })
    };
    text.lines().enumerate().filter_map(about).collect()
}

/// `key` without its comment, by which one is compared with another.
pub fn bare(key: &PublicKey) -> Option<String> {
    PublicKey::from(key.key_data().clone()).to_openssh().ok()
}

fn can_sign(key: &PublicKey) -> bool {
    matches!(key.algorithm(), Algorithm::Ed25519 | Algorithm::Ecdsa { .. })
}

impl Reader {
    /// One that reads the keys in `folder`.
    #[must_use]
    pub fn new(folder: PathBuf) -> Reader {
        Reader { folder }
    }

    fn hosts(&self) -> PathBuf {
        self.folder.join("known_hosts")
    }

    /// Answers `ask`.
    #[must_use]
    pub fn answer(&self, ask: Ask) -> Say {
        match ask {
            Ask::Met(name) => {
                let own = self.hosts();
                let in_file = |path: &Path| match read(path, HOSTS_MAX) {
                    Ok(text) => Ok(met(&text, &path.to_string_lossy(), &name)),
                    // A link that leads out of what this process sees is one
                    // that cannot be read.
                    Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
                        Ok(Vec::new())
                    }
                    Err(error) => Err(Say::Failed(format!("{}: {error}", path.display()))),
                };
                // A list that cannot be read may hold another key of that
                // computer, so nobody goes on without it.
                match (in_file(&own), in_file(Path::new(EVERYONES))) {
                    (Ok(own), Ok(everyones)) => Say::Met([own, everyones].concat()),
                    (Err(said), _) | (_, Err(said)) => said,
                }
            }
            Ask::Meet { name, key } => match self.meet(&name, &key) {
                Ok(()) => Say::Done,
                Err(error) => Say::Failed(format!("{}: {error}", self.hosts().display())),
            },
            Ask::Keys => Say::Keys(self.keys()),
            Ask::Sign { file, data, passphrase } => self.sign(&file, &data, passphrase.as_ref()),
        }
    }

    fn meet(&self, name: &str, key: &str) -> io::Result<()> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, "no name of a computer");
        let is_letter = |c: char| c.is_alphanumeric() || "-_.:[]".contains(c);
        if name.is_empty() || !name.chars().all(is_letter) {
            return Err(bad());
        }
        let key = PublicKey::from_openssh(key).ok().as_ref().and_then(bare).ok_or_else(bad)?;
        match DirBuilder::new().mode(0o700).create(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        let mut options = OpenOptions::new();
        let mut file =
            options.read(true).append(true).create(true).mode(0o600).open(self.hosts())?;
        // The last line may have been written by hand, without an end.
        let mut last = Vec::new();
        if file.metadata()?.len() > 0 {
            file.seek(SeekFrom::End(-1))?;
            file.read_to_end(&mut last)?;
        }
        let begin = if matches!(last[..], [] | [b'\n']) { "" } else { "\n" };
        file.write_all(format!("{begin}{name} {key}\n").as_bytes())
    }

    fn private(&self, name: &str) -> Option<PrivateKey> {
        let text = read(&self.folder.join(name), KEY_MAX).ok()?;
        PrivateKey::from_openssh(text).ok()
    }

    fn keys(&self) -> Vec<Key> {
        let key = |name: &&str| {
            // Its public half stands beside a sealed one in the clear.
            let public = self.private(name)?.public_key().clone();
            let file = self.folder.join(name).to_string_lossy().into_owned();
            can_sign(&public).then_some(())?;
            Some(Key { file, public: bare(&public)? })
        };
        FILES.iter().filter_map(key).collect()
    }

    fn sign(&self, file: &str, data: &[u8], passphrase: Option<&Secret>) -> Say {
        let failed = |why: &str| Say::Failed(format!("{file}: {why}"));
        let is_it = |name: &&&str| self.folder.join(name) == Path::new(file);
        let Some(name) = FILES.iter().find(is_it) else { return failed("no key of the person's") };
        let Some(mut key) = self.private(name) else { return failed("it cannot be read") };
        if key.is_encrypted() {
            let Some(passphrase) = passphrase else { return Say::Sealed };
            match key.decrypt(passphrase.0.as_bytes()) {
                Ok(open) => key = open,
                Err(_) => return Say::Wrong,
            }
        }
        let signature = key.try_sign(data).map_err(|error| error.to_string());
        let bytes = signature.and_then(|signature| {
            let mut bytes = Vec::new();
            signature.encode(&mut bytes).map_err(|error| error.to_string())?;
            Ok(bytes)
        });
        bytes.map_or_else(|why| failed(&why), Say::Signed)
    }
}

/// Answers on `stream` until it ends.
///
/// # Errors
///
/// What the stream fails with.
pub fn serve(reader: &Reader, stream: &UnixStream) -> io::Result<()> {
    let mut from = BufReader::new(stream);
    let mut to = stream;
    while let Some(ask) = lines::read::<Ask>(&mut from)? {
        lines::write(&mut to, &reader.answer(ask))?;
    }
    Ok(())
}

/// Whoever answers for the person's keys: the process that has them.
pub trait Keys {
    /// Asks it.
    ///
    /// # Errors
    ///
    /// Why it does not answer, in words for a log.
    fn ask(&mut self, ask: Ask) -> Result<Say, String>;
}

/// A connection to that process.
pub struct Connection {
    stream: UnixStream,
    until: Instant,
}

impl Connection {
    /// One by `stream`, whose other end the process has, for what is asked
    /// and answered by `until`.
    #[must_use]
    pub fn new(stream: UnixStream, until: Instant) -> Connection {
        Connection { stream, until }
    }
}

impl Keys for Connection {
    fn ask(&mut self, ask: Ask) -> Result<Say, String> {
        let failed = |error: io::Error| format!("the reader of SSH keys: {error}");
        let left = self.until.saturating_duration_since(Instant::now());
        let mut stream = Deadline::new(&self.stream, left).map_err(failed)?;
        lines::write(&mut stream, &ask).map_err(failed)?;
        // It says one line for each that it is asked, so none is left behind.
        let said = lines::read(&mut BufReader::new(stream)).map_err(failed)?;
        said.ok_or_else(|| "the reader of SSH keys ended".into())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use std::fs;

    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::ssh_key::{Cipher, Kdf, LineEnding};

    /// The key number `number` of these tests.
    pub(crate) fn key(number: u8) -> PrivateKey {
        Ed25519Keypair::from_seed(&[number; 32]).into()
    }

    /// `key` as its file has it, sealed with `passphrase` if it is any.
    pub(crate) fn file(key: &PrivateKey, passphrase: &str) -> String {
        let kdf = Kdf::Bcrypt { salt: vec![7; 16], rounds: 1 };
        let sealed = match passphrase {
            "" => key.clone(),
            _ => key.encrypt_with(Cipher::Aes256Ctr, kdf, 7, passphrase).unwrap(),
        };
        sealed.to_openssh(LineEnding::LF).unwrap().to_string()
    }

    /// A `~/.ssh` of a test, removed with it.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Folder {
            let name = format!("remote-files-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        pub(crate) fn put(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
        }

        fn reader(&self) -> Reader {
            Reader::new(self.0.clone())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn public(key: &PrivateKey) -> String {
        bare(key.public_key()).unwrap()
    }

    fn lines_about(text: &str, name: &str) -> Vec<(u32, bool)> {
        met(text, "f", name).iter().map(|met| (met.line, met.is_revoked)).collect()
    }

    #[test]
    fn a_computer_is_found_by_name_pattern_or_hash() {
        let key = public(&key(1));
        let salt = vec![7; 20];
        let hmac = ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &salt);
        let hash = ring::hmac::sign(&hmac, b"nas").as_ref().try_into().unwrap();
        let hashed = HostPatterns::HashedName { salt, hash }.to_string();
        let text = format!(
            "# mine\n\nnas,10.0.0.7 {key} dana@desk\n*.lan,!old.lan {key}\n[nas]:2222 {key}\n\
             {hashed} {key}\n@revoked nas {key}\n@cert-authority nas {key}\n"
        );
        assert_eq!(lines_about(&text, "nas"), [(3, false), (6, false), (7, true)]);
        assert_eq!(lines_about(&text, "NAS"), [(3, false), (6, false), (7, true)]);
        assert_eq!(lines_about(&text, "a.lan"), [(4, false)]);
        assert_eq!(lines_about(&text, "old.lan"), []);
        assert_eq!(lines_about(&text, "[nas]:2222"), [(5, false)]);
        assert_eq!(lines_about(&text, "nas2"), []);
    }

    #[test]
    fn a_line_is_read_as_ssh_reads_it_and_one_that_cannot_be_is_told() {
        let key = public(&key(1));
        let parted = key.replace(' ', "  ");
        let text = format!(
            "nas\t{key}\nnas  {parted}\tdana@desk\n@revoked\tnas {key}\nnas ssh-new AAAA\n\
             nas ssh-ed25519 AAAA\nother ssh-new AAAA\nnas\n@else nas {key}\n"
        );
        let met = met(&text, "f", "nas");
        let keys: Vec<_> = met.iter().map(|met| (met.line, met.key.as_str())).collect();
        let key = key.as_str();
        assert_eq!(keys, [(1, key), (2, key), (3, key), (4, ""), (5, ""), (7, "")]);
        assert!(met[2].is_revoked);
    }

    #[test]
    fn a_pattern_stands_for_the_names_it_should() {
        for (pattern, name, is_it) in [
            ("*", "", true),
            ("n?s", "nas", true),
            ("n?s", "ns", false),
            ("*a*b", "xaxbxb", true),
            ("*a*b", "xaxbx", false),
            ("nas", "nas2", false),
        ] {
            assert_eq!(matches(pattern, name), is_it, "{pattern} {name}");
        }
    }

    #[test]
    fn a_computer_that_was_met_is_known_the_next_time() {
        let folder = Folder::new("meet");
        let reader = folder.reader();
        assert_eq!(reader.answer(Ask::Met("nas".into())), Say::Met(vec![]));
        folder.put("known_hosts", "other ssh-ed25519 AAAA");
        let key = public(&key(1));
        let meet =
            |name: &str, key: &str| reader.answer(Ask::Meet { name: name.into(), key: key.into() });
        assert_eq!(meet("nas", &key), Say::Done);
        assert_eq!(meet("[::1]:2222", &key), Say::Done);
        let Say::Met(met) = reader.answer(Ask::Met("nas".into())) else { panic!() };
        assert_eq!((met.len(), met[0].line, &met[0].key), (1, 2, &key));
        for bad in ["nas other", "nas\nx", "", "*"] {
            assert!(matches!(meet(bad, &key), Say::Failed(_)), "{bad:?}");
        }
        assert!(matches!(meet("nas", "ssh-ed25519 no"), Say::Failed(_)));
        // A list that cannot be read is none that nobody is in.
        fs::remove_file(folder.0.join("known_hosts")).unwrap();
        fs::create_dir(folder.0.join("known_hosts")).unwrap();
        assert!(matches!(reader.answer(Ask::Met("nas".into())), Say::Failed(_)));
    }

    #[test]
    fn a_sealed_key_signs_once_its_passphrase_is_right() {
        let folder = Folder::new("sign");
        let reader = folder.reader();
        assert_eq!(reader.answer(Ask::Keys), Say::Keys(vec![]));
        folder.put("id_ed25519", &file(&key(2), "horse"));
        folder.put("id_ecdsa", "no key");
        let Say::Keys(keys) = reader.answer(Ask::Keys) else { panic!() };
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].public, public(&key(2)));
        let sign = |file: &str, passphrase: Option<&str>| {
            let passphrase = passphrase.map(|text| Secret(text.into()));
            reader.answer(Ask::Sign { file: file.into(), data: b"data".to_vec(), passphrase })
        };
        let sealed = keys[0].file.as_str();
        assert_eq!(sign(sealed, None), Say::Sealed);
        assert_eq!(sign(sealed, Some("mule")), Say::Wrong);
        let Say::Signed(bytes) = sign(sealed, Some("horse")) else { panic!() };
        // The kind's name, then the signature, each after its length.
        assert_eq!(bytes[..15], *b"\0\0\0\x0bssh-ed25519");
        assert_eq!(bytes.len(), 15 + 4 + 64);
        for other in ["/etc/passwd", "id_ed25519", "../id_ed25519"] {
            assert!(matches!(sign(other, None), Say::Failed(_)), "{other}");
        }
    }
}
