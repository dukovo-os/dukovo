// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! minisign's keys and signatures (ADR 0222): Ed25519, over the BLAKE2b-512
//! hash of what is signed, in the files minisign itself reads and writes,
//! so that `minisign -V` checks a bundle's signature as `bundle verify`
//! does.
//!
//! - A public key is `Ed`, an 8-byte key ID and the 32-byte key, in
//!   base64 (`RW...`), under an untrusted comment.
//! - A secret key is `Ed`, the KDF's name, `B2`, the KDF's salt and
//!   limits, then the key ID, the 64-byte secret key and a BLAKE2b-256
//!   checksum of the three. A key without a password (`minisign -GW`, KDF
//!   `\0\0`) is what [`SecretKey::read`] reads, as the developer key
//!   `bundle` makes has none; [`SecretKey::read_locked`] also reads one with
//!   a password (KDF `Sc`, scrypt), which hides the three behind what
//!   scrypt makes of it, and [`SecretKey::locked_file`] writes such a copy.
//! - A signature is `ED`, the key ID and the signature of the hash; then a
//!   trusted comment, and a second signature over the first and the
//!   comment, so that the comment cannot be changed either.

use blake2::digest::consts::U32;
use blake2::{Blake2b, Blake2b512, Digest};
use ed25519_compact::{KeyPair, Seed};
use zeroize::Zeroizing;

use crate::base64;

/// The prefix of the untrusted first line of each file.
const UNTRUSTED: &str = "untrusted comment: ";
/// The prefix of a signature's trusted comment.
const TRUSTED: &str = "trusted comment: ";
/// The longest comment minisign writes or reads.
const COMMENT_MAX: usize = 1024;
/// The longest trusted comment minisign reads.
const TRUSTED_MAX: usize = 8192;
/// scrypt's limits, as minisign writes them; not used without a password.
const OPSLIMIT: u64 = 1_048_576;
const MEMLIMIT: u64 = 33_554_432;
/// scrypt's limits for a key locked here: 256 MiB and a second or two, more
/// than a person notices once and much more than guessing would like.
const LOCK_OPSLIMIT: u64 = 8_388_608;
const LOCK_MEMLIMIT: u64 = 268_435_456;
/// The most a key file may ask of scrypt: what libsodium calls sensitive,
/// which minisign writes, so that a file cannot ask for all of the memory.
const OPSLIMIT_MAX: u64 = 33_554_432;
const MEMLIMIT_MAX: u64 = 1 << 30;
/// Where the KDF's salt and limits end and what a password hides begins.
const HIDDEN: std::ops::Range<usize> = 54..158;
/// A key's 8-byte ID, which a signature names its key by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyId(pub [u8; 8]);

impl std::fmt::Display for KeyId {
    /// As minisign shows it: the ID as a little-endian number, in hex.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:016X}", u64::from_le_bytes(self.0))
    }
}

/// A public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicKey {
    /// The key's ID, which its signatures name.
    pub id: KeyId,
    /// The Ed25519 public key.
    pub key: [u8; 32],
}

impl PublicKey {
    /// The key as minisign writes it on one line, `RW` and 54 more
    /// characters.
    pub fn encoded(&self) -> String {
        let mut bytes = Vec::with_capacity(42);
        bytes.extend_from_slice(b"Ed");
        bytes.extend_from_slice(&self.id.0);
        bytes.extend_from_slice(&self.key);
        base64::encode(&bytes)
    }

    /// The key a line such as `RWQf6LRC...` holds.
    pub fn decode(line: &str) -> Result<PublicKey, String> {
        let bytes = base64::decode(line.trim())
            .filter(|b| b.len() == 42 && b.starts_with(b"Ed"))
            .ok_or("not a minisign public key, which is RW and 54 more characters")?;
        Ok(PublicKey {
            id: KeyId(bytes[2..10].try_into().unwrap_or_default()),
            key: bytes[10..42].try_into().unwrap_or_default(),
        })
    }

    /// The key in a public key file, or on a line of its own.
    pub fn read(text: &str) -> Result<PublicKey, String> {
        let mut lines = text.lines();
        match lines.next() {
            Some(first) if first.starts_with(UNTRUSTED) => {
                PublicKey::decode(lines.next().unwrap_or_default())
            }
            Some(first) => PublicKey::decode(first),
            None => Err("an empty file, not a minisign public key".into()),
        }
    }

    /// The public key file minisign writes.
    pub fn file(&self) -> String {
        format!("{UNTRUSTED}minisign public key {}\n{}\n", self.id, self.encoded())
    }

    /// Checks `signature` over `message` with this key: the signature, then
    /// the trusted comment. Returns the trusted comment.
    pub fn verify(&self, message: &[u8], signature: &Signature) -> Result<String, String> {
        if signature.key != self.id {
            return Err(format!(
                "it was signed by key {}, and the key given is {}",
                signature.key, self.id
            ));
        }
        let key = ed25519_compact::PublicKey::new(self.key);
        let first = ed25519_compact::Signature::new(signature.signature);
        let checked = if signature.hashed {
            key.verify(Blake2b512::digest(message), &first)
        } else {
            key.verify(message, &first)
        };
        checked.map_err(|_| "the signature does not match what it signs".to_string())?;
        let mut global = signature.signature.to_vec();
        global.extend_from_slice(signature.trusted.as_bytes());
        key.verify(&global, &ed25519_compact::Signature::new(signature.global))
            .map_err(|_| "the signature's trusted comment was changed".to_string())?;
        Ok(signature.trusted.clone())
    }
}

/// A secret key, with its public half. Its bytes are wiped from memory when
/// it goes, and so is what a file of it is made and read with.
#[derive(Clone)]
pub struct SecretKey {
    /// The key's ID, which its signatures name.
    pub id: KeyId,
    pair: KeyPair,
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretKey({})", self.id)
    }
}

/// The checksum minisign keeps of a secret key: BLAKE2b-256 of its
/// algorithm, ID and key.
fn checksum(id: KeyId, secret: &[u8]) -> [u8; 32] {
    let mut hash = Blake2b::<U32>::new();
    hash.update(b"Ed");
    hash.update(id.0);
    hash.update(secret);
    hash.finalize().into()
}

impl SecretKey {
    /// A new key from 40 random bytes: 8 for its ID and 32 for its seed.
    pub fn generate(random: &[u8; 40]) -> Result<SecretKey, String> {
        let id = KeyId(random[..8].try_into().unwrap_or_default());
        let seed = Zeroizing::new(random[8..].try_into().unwrap_or_default());
        let pair = KeyPair::try_from_seed(Seed::new(*seed))
            .map_err(|_| "the random source gave only zeros".to_string())?;
        Ok(SecretKey { id, pair })
    }

    /// Its public half.
    pub fn public(&self) -> PublicKey {
        PublicKey { id: self.id, key: *self.pair.pk }
    }

    /// Its Ed25519 seed, the 32 bytes the key is made from, so that the
    /// same key can sign as Ed25519 alone does: a bundle's own update feed,
    /// a TUF repository, is signed so (ADR 0390).
    pub fn ed25519_seed(&self) -> [u8; 32] {
        *self.pair.sk.seed()
    }

    /// The key in a minisign secret key file, if it has no password.
    pub fn read(text: &str) -> Result<SecretKey, String> {
        let bytes = secret_bytes(text)?;
        match &bytes[2..4] {
            [0, 0] => SecretKey::from_bytes(&bytes),
            b"Sc" => Err("this key has a password, which bundle does not read: make a key \
                          without one with `minisign -G -W`, or sign with the developer key \
                          bundle makes"
                .into()),
            _ => Err("not a minisign secret key file".into()),
        }
    }

    /// Whether the secret key file `text` asks for a password.
    pub fn is_locked(text: &str) -> bool {
        secret_bytes(text).is_ok_and(|bytes| &bytes[2..4] == b"Sc")
    }

    /// The key in a minisign secret key file, with the password it may ask
    /// for.
    pub fn read_locked(text: &str, password: &[u8]) -> Result<SecretKey, String> {
        let mut bytes = secret_bytes(text)?;
        if &bytes[2..4] != b"Sc" {
            return SecretKey::read(text);
        }
        let salt: [u8; 32] = bytes[6..38].try_into().unwrap_or_default();
        let limit =
            |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default());
        let (opslimit, memlimit) = (limit(38), limit(46));
        hide(&mut bytes[HIDDEN], password, &salt, opslimit, memlimit)?;
        // minisign writes the checksum of a locked key, so that a wrong
        // password is told from a key.
        let id = KeyId(bytes[54..62].try_into().unwrap_or_default());
        if checksum(id, &bytes[62..126]) != bytes[126..158] {
            return Err("the password is wrong".into());
        }
        bytes[2..4].copy_from_slice(&[0, 0]);
        SecretKey::from_bytes(&bytes)
    }

    /// The key in the bytes of a file that no password hides.
    fn from_bytes(bytes: &[u8]) -> Result<SecretKey, String> {
        let id = KeyId(bytes[54..62].try_into().unwrap_or_default());
        let secret = &bytes[62..126];
        // minisign 0.11 leaves the checksum of a key without a password
        // as zeros; one that is there must match.
        let kept = &bytes[126..158];
        if kept.iter().any(|&b| b != 0) && checksum(id, secret) != kept {
            return Err("the key file is damaged: its checksum does not match".into());
        }
        let pair = KeyPair::from_slice(secret).map_err(|_| "the key file is damaged")?;
        // The public half is in the file too: it must be the seed's.
        let seed = Zeroizing::new(secret[..32].try_into().unwrap_or_default());
        let made =
            KeyPair::try_from_seed(Seed::new(*seed)).map_err(|_| "the key file is damaged")?;
        if made.pk != pair.pk {
            return Err("the key file is damaged: its two halves do not match".into());
        }
        Ok(SecretKey { id, pair })
    }

    /// The secret key file, without a password, as `minisign -GW` writes
    /// it; `salt` is random, as minisign's, though nothing uses it.
    pub fn file(&self, comment: &str, salt: &[u8; 32]) -> Zeroizing<String> {
        let bytes = self.bytes(*b"\0\0", salt, OPSLIMIT, MEMLIMIT);
        key_text(comment, &bytes)
    }

    /// The secret key file locked with `password`, as `minisign -G` writes
    /// it; `salt` is random.
    pub fn locked_file(
        &self,
        comment: &str,
        salt: &[u8; 32],
        password: &[u8],
    ) -> Result<String, String> {
        self.locked_with(comment, salt, password, LOCK_OPSLIMIT, LOCK_MEMLIMIT)
    }

    fn locked_with(
        &self,
        comment: &str,
        salt: &[u8; 32],
        password: &[u8],
        opslimit: u64,
        memlimit: u64,
    ) -> Result<String, String> {
        let mut bytes = self.bytes(*b"Sc", salt, opslimit, memlimit);
        hide(&mut bytes[HIDDEN], password, salt, opslimit, memlimit)?;
        Ok(key_text(comment, &bytes).to_string())
    }

    /// The bytes of the file, not yet hidden.
    fn bytes(
        &self,
        kdf: [u8; 2],
        salt: &[u8; 32],
        opslimit: u64,
        memlimit: u64,
    ) -> Zeroizing<Vec<u8>> {
        // As many as it takes, so that none stay behind where it grew from.
        let mut bytes = Zeroizing::new(Vec::with_capacity(HIDDEN.end));
        bytes.extend_from_slice(b"Ed");
        bytes.extend_from_slice(&kdf);
        bytes.extend_from_slice(b"B2");
        bytes.extend_from_slice(salt);
        bytes.extend_from_slice(&opslimit.to_le_bytes());
        bytes.extend_from_slice(&memlimit.to_le_bytes());
        bytes.extend_from_slice(&self.id.0);
        bytes.extend_from_slice(&self.pair.sk[..]);
        bytes.extend_from_slice(&checksum(self.id, &self.pair.sk[..]));
        bytes
    }

    /// Signs `message` as `minisign -S` does, with the two comments.
    pub fn sign(&self, message: &[u8], untrusted: &str, trusted: &str) -> Signature {
        let trusted = one_line(trusted, TRUSTED_MAX);
        let first = self.pair.sk.sign(Blake2b512::digest(message), None);
        let mut global = first.to_vec();
        global.extend_from_slice(trusted.as_bytes());
        let second = self.pair.sk.sign(&global, None);
        Signature {
            untrusted: one_line(untrusted, COMMENT_MAX),
            hashed: true,
            key: self.id,
            signature: *first,
            trusted,
            global: *second,
        }
    }
}

/// The 158 bytes of a secret key file's second line.
fn secret_bytes(text: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut lines = text.lines();
    let line = match lines.next() {
        Some(first) if first.starts_with(UNTRUSTED) => lines.next().unwrap_or_default(),
        _ => return Err("not a minisign secret key file".into()),
    };
    base64::decode(line.trim())
        .map(Zeroizing::new)
        .filter(|b| b.len() == HIDDEN.end && b.starts_with(b"Ed") && &b[4..6] == b"B2")
        .ok_or_else(|| "not a minisign secret key file".into())
}

/// The secret key file of `bytes`.
fn key_text(comment: &str, bytes: &[u8]) -> Zeroizing<String> {
    let comment = one_line(comment, COMMENT_MAX);
    let key = Zeroizing::new(base64::encode(bytes));
    // The two line ends are the 2, so that it does not grow either.
    let length = UNTRUSTED.len() + comment.len() + key.len() + 2;
    let mut text = Zeroizing::new(String::with_capacity(length));
    for part in [UNTRUSTED, &comment, "\n", &key, "\n"] {
        text.push_str(part);
    }
    text
}

/// XORs `hidden` with what scrypt makes of `password` under these limits,
/// which hides it and, once more, shows it.
fn hide(
    hidden: &mut [u8],
    password: &[u8],
    salt: &[u8; 32],
    opslimit: u64,
    memlimit: u64,
) -> Result<(), String> {
    let (log_n, p) = scrypt_parameters(opslimit, memlimit)?;
    let params = scrypt::Params::new(log_n, 8, p, 32).map_err(|why| why.to_string())?;
    let mut stream = Zeroizing::new(vec![0; hidden.len()]);
    scrypt::scrypt(password, salt, &params, &mut stream).map_err(|why| why.to_string())?;
    hidden.iter_mut().zip(stream.iter()).for_each(|(byte, key)| *byte ^= key);
    Ok(())
}

/// scrypt's log2(N) and p for libsodium's limits, with r of 8, as
/// `crypto_pwhash_scryptsalsa208sha256` picks them.
fn scrypt_parameters(opslimit: u64, memlimit: u64) -> Result<(u8, u32), String> {
    if opslimit > OPSLIMIT_MAX || memlimit > MEMLIMIT_MAX {
        return Err("the key file asks for more work or memory to open than a key may".into());
    }
    let opslimit = opslimit.max(32_768);
    let by_work = opslimit < memlimit / 32;
    let most = if by_work { opslimit / 32 } else { memlimit / 1024 };
    let log_n = (1..63_u8).find(|log_n| 1_u64 << log_n > most / 2).unwrap_or(1);
    let p = if by_work { 1 } else { (opslimit / 4) / (1 << log_n) / 8 };
    Ok((log_n, u32::try_from(p.max(1)).unwrap_or(1)))
}

/// `text` without line breaks or other control characters but tabs, cut
/// to `max` bytes: a comment is one line, and minisign's trusted comments
/// have tabs between their fields.
fn one_line(text: &str, max: usize) -> String {
    let mut line: String =
        text.chars().map(|c| if c.is_control() && c != '\t' { ' ' } else { c }).collect();
    while line.len() > max {
        line.pop();
    }
    line
}

/// A minisign signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// The first line's comment, which nothing signs.
    pub untrusted: String,
    /// Whether it signs the BLAKE2b-512 hash (`ED`, minisign's way since
    /// 0.8) or the message itself (`Ed`).
    pub hashed: bool,
    /// The ID of the key that made it.
    pub key: KeyId,
    /// The Ed25519 signature of the file's BLAKE2b-512 hash.
    pub signature: [u8; 64],
    /// The trusted comment, which the second signature covers.
    pub trusted: String,
    /// The signature over the first and the trusted comment.
    pub global: [u8; 64],
}

impl Signature {
    /// The signature file minisign writes, four lines.
    pub fn file(&self) -> String {
        let mut first = Vec::with_capacity(74);
        first.extend_from_slice(if self.hashed { b"ED" } else { b"Ed" });
        first.extend_from_slice(&self.key.0);
        first.extend_from_slice(&self.signature);
        format!(
            "{UNTRUSTED}{}\n{}\n{TRUSTED}{}\n{}\n",
            self.untrusted,
            base64::encode(&first),
            self.trusted,
            base64::encode(&self.global)
        )
    }

    /// The signature in a minisign signature file.
    pub fn read(text: &str) -> Result<Signature, String> {
        let bad = || "not a minisign signature file".to_string();
        let mut lines = text.lines();
        let untrusted = lines.next().and_then(|l| l.strip_prefix(UNTRUSTED)).ok_or_else(bad)?;
        let first = lines.next().and_then(base64::decode).filter(|b| b.len() == 74);
        let first = first.ok_or_else(bad)?;
        let hashed = match &first[..2] {
            b"ED" => true,
            b"Ed" => false,
            _ => return Err("a signature of an algorithm minisign does not have".into()),
        };
        let trusted = lines.next().and_then(|l| l.strip_prefix(TRUSTED)).ok_or_else(bad)?;
        let global = lines.next().and_then(base64::decode).filter(|b| b.len() == 64);
        let global = global.ok_or_else(bad)?;
        if lines.any(|line| !line.is_empty())
            || untrusted.len() > COMMENT_MAX
            || trusted.len() > TRUSTED_MAX
        {
            return Err(bad());
        }
        Ok(Signature {
            untrusted: untrusted.into(),
            hashed,
            key: KeyId(first[2..10].try_into().unwrap_or_default()),
            signature: first[10..74].try_into().unwrap_or([0; 64]),
            trusted: trusted.into(),
            global: global.try_into().unwrap_or([0; 64]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test key `minisign -G -W` (0.11) made, and what it signed with
    /// it: `minisign -Sm hello.txt -t 'timestamp:1761868800<TAB>file:hello.txt<TAB>hashed'`
    /// and, the legacy way, `minisign -S -l -t legacy`.
    const MINISIGN_PUBLIC: &str = "untrusted comment: minisign public key 1541115D5CDE228C\n\
        RWSMIt5cXRFBFS8RVW7FVftienboF5JP7k2c+ms0yzLzk/ZH+6UwB5II\n";
    const MINISIGN_SECRET: &str = "untrusted comment: minisign encrypted secret key\n\
        RWQAAEIyAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAjCLeXF0R\
        QRWfo0TD2AZTq5Gldx0W3dNajH/JOXWR2LSAsSA9Y/z6ki8RVW7FVftienboF5JP7k2c+ms0yzLzk/ZH\
        +6UwB5IIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n";
    const MINISIGN_SIGNATURE: &str = "untrusted comment: signature from minisign secret key\n\
        RUSMIt5cXRFBFcY7muPcOQvmVzNd9TVSorzteqwbc9AlpG7x+SMQ5EKooUXOeHAQX/r+hXNFSIw82+vHAwSu4HhRwqdBreZ1mgM=\n\
        trusted comment: timestamp:1761868800\tfile:hello.txt\thashed\n\
        IQFx7qhaFozuP5Ub4thJHZp1qMY0kDDTg8gzCMEb1dxe0OFvy540XF0r5CY5PZl9OMn+rhWkP0ZQBHneN4orAQ==\n";
    const MINISIGN_LEGACY: &str = "untrusted comment: signature from minisign secret key\n\
        RWSMIt5cXRFBFY6gBY5hsNUuz0XDTANIBqqlk6NY9iQcCYsXY++nDaizseC5UUlFqE2tVsOWAJdeN7qrQvLpn09jh2z1yODkwwA=\n\
        trusted comment: legacy\n\
        AeKyWLPrZ8hUTDzVNoLhk294mk1w7u27huvfYYnQaKZdpf0+l1HRHc8pw66xYPfSPTXfnakMstn4+TYh9No7CQ==\n";

    fn key() -> SecretKey {
        let mut random = [0u8; 40];
        for (i, b) in random.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(1);
        }
        SecretKey::generate(&random).unwrap()
    }

    #[test]
    fn keys_are_written_and_read_as_minisign_writes_them() {
        let secret = key();
        let public = secret.public();
        let line = public.encoded();
        assert!(line.starts_with("RW") && line.len() == 56, "{line}");
        assert_eq!(PublicKey::decode(&line).unwrap(), public);
        assert_eq!(PublicKey::read(&public.file()).unwrap(), public);
        assert!(public.file().starts_with("untrusted comment: minisign public key "));
        assert_eq!(public.id.to_string().len(), 16);
        let file = secret.file("Dukovo developer key", &[9; 32]);
        assert_eq!(file.capacity(), file.len(), "no copy of it is left where it grew from");
        let read = SecretKey::read(&file).unwrap();
        assert_eq!(read.public(), public);
        assert_eq!(read.id, secret.id);
        // A damaged byte fails the checksum.
        let lines: Vec<&str> = file.lines().collect();
        let mut bytes = base64::decode(lines[1]).unwrap();
        bytes[100] ^= 1;
        let damaged = format!("{}\n{}\n", lines[0], base64::encode(&bytes));
        assert!(SecretKey::read(&damaged).unwrap_err().contains("checksum"));
        // A key with a password is not read.
        let mut bytes = base64::decode(lines[1]).unwrap();
        bytes[2..4].copy_from_slice(b"Sc");
        let locked = format!("{}\n{}\n", lines[0], base64::encode(&bytes));
        assert!(SecretKey::read(&locked).unwrap_err().contains("password"));
        assert!(PublicKey::decode("RWQ").is_err());
    }

    #[test]
    fn signatures_check_what_they_sign_and_their_comment() {
        let secret = key();
        let public = secret.public();
        let message = b"0123  manifest.json\n";
        let signature = secret.sign(message, "key RW...", "timestamp:0\tfile:files.sha256\thashed");
        let file = signature.file();
        let read = Signature::read(&file).unwrap();
        assert_eq!(read, signature);
        assert_eq!(
            public.verify(message, &read).unwrap(),
            "timestamp:0\tfile:files.sha256\thashed"
        );
        assert!(public.verify(b"another", &read).unwrap_err().contains("does not match"));
        let mut changed = read.clone();
        changed.trusted.push('!');
        assert!(public.verify(message, &changed).unwrap_err().contains("trusted comment"));
        let mut random = [3u8; 40];
        random[0] = 99;
        let other = SecretKey::generate(&random).unwrap().public();
        assert!(other.verify(message, &read).unwrap_err().contains("signed by key"));
        // A comment is one line, whatever it is given.
        let odd = secret.sign(message, "two\nlines", "a\nb");
        assert_eq!(odd.untrusted, "two lines");
        assert_eq!(public.verify(message, &Signature::read(&odd.file()).unwrap()).unwrap(), "a b");
        for bad in ["", "untrusted comment: x\n", "trusted comment: x\nAAAA\n"] {
            assert!(Signature::read(bad).is_err(), "{bad}");
        }
    }

    /// A file with a password, made by Python's `hashlib.scrypt` and
    /// `blake2b` with libsodium's interactive limits, of the key `key()`.
    const LOCKED_ELSEWHERE: &str = "untrusted comment: minisign encrypted secret key\nRWRTY0IyBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUAAAgAAAAAAAAAAAEAAAAAWpyH216t/4EAK25cwDs6v+ufxLhG92g+otacVU/WCuECPAJy4GMjc/quY6rSjmEt0Ti9WOZyYAQKTFawWVOXHnVX15Et+VNp6vqt0wBZlcqjtNLdrGyj6F64zl/vv1ZDPGjsCNO6RVk=\n";

    #[test]
    fn a_key_with_a_password_is_read_with_it_and_not_without() {
        let secret = key();
        let file = secret.locked_with("copy", &[4; 32], b"hunter two", 32_768, 16 << 20).unwrap();
        assert!(SecretKey::is_locked(&file));
        assert!(!SecretKey::is_locked(&secret.file("plain", &[4; 32])));
        assert!(SecretKey::read(&file).unwrap_err().contains("password"));
        let read = SecretKey::read_locked(&file, b"hunter two").unwrap();
        assert_eq!(read.public(), secret.public());
        let why = SecretKey::read_locked(&file, b"hunter three").unwrap_err();
        assert_eq!(why, "the password is wrong");
        // One made without this code opens the same.
        let read = SecretKey::read_locked(LOCKED_ELSEWHERE, b"correct horse").unwrap();
        assert_eq!(read.public(), secret.public());
    }

    #[test]
    fn a_locked_key_asks_scrypt_what_libsodium_would_and_no_more() {
        assert_eq!(scrypt_parameters(LOCK_OPSLIMIT, LOCK_MEMLIMIT), Ok((18, 1)));
        assert_eq!(scrypt_parameters(OPSLIMIT_MAX, MEMLIMIT_MAX), Ok((20, 1)));
        assert_eq!(scrypt_parameters(524_288, 16 << 20), Ok((14, 1)));
        assert!(scrypt_parameters(OPSLIMIT_MAX + 1, 1 << 20).is_err());
        assert!(scrypt_parameters(1 << 20, MEMLIMIT_MAX + 1).is_err());
    }

    /// minisign 0.11's files read here, and what is signed here with its
    /// key is what it signed: Ed25519 is deterministic.
    #[test]
    fn reads_and_writes_what_minisign_does() {
        let public = PublicKey::read(MINISIGN_PUBLIC).unwrap();
        assert_eq!(public.id.to_string(), "1541115D5CDE228C");
        assert_eq!(public.file(), MINISIGN_PUBLIC);
        let signature = Signature::read(MINISIGN_SIGNATURE).unwrap();
        assert!(signature.hashed);
        let trusted = "timestamp:1761868800\tfile:hello.txt\thashed";
        assert_eq!(public.verify(b"hello\n", &signature).unwrap(), trusted);
        let legacy = Signature::read(MINISIGN_LEGACY).unwrap();
        assert!(!legacy.hashed);
        assert_eq!(public.verify(b"hello\n", &legacy).unwrap(), "legacy");
        let secret = SecretKey::read(MINISIGN_SECRET).unwrap();
        assert_eq!(secret.public(), public);
        let ours = secret.sign(b"hello\n", "signature from minisign secret key", trusted);
        assert_eq!(ours.file(), MINISIGN_SIGNATURE);
    }
}
