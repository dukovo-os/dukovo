// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What authd(8) checks before it signs someone in over SSH (ADR 0347):
//! that a public key is in the person's `~/.ssh/authorized_keys`, and
//! that the client signed its sign-in request with it (RFC 4252 7).
//!
//! sshd(8) checks the signature too, as its SSH library does, but authd
//! does not take sshd's word for it: sshd reads what the network sends
//! before anyone has signed in, and a flaw there must not let it start a
//! session as anyone whose public key is known. What was signed holds
//! the session's identifier, which sshd and the client made together in
//! their key exchange, so a signature is good for that one connection.
//!
//! The keys are those the C library's OpenSSH client makes and the
//! SSH library sshd is built on checks, and that ring verifies: Ed25519,
//! and ECDSA on P-256 and P-384; and both kinds that a security key holds
//! for `ssh-keygen -t ed25519-sk` and `ecdsa-sk` (OpenSSH's PROTOCOL.u2f),
//! whose signature says that somebody touched the key. A line with options (`command=`,
//! `from=`, `restrict` and the rest) is passed over, with a word in the
//! log, rather than taken without them: none is carried out yet.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{self, UnparsedPublicKey};

use accounts::User;
use sysapi::dir::Dir;

/// The key algorithms whose signatures authd checks.
pub const ALGORITHMS: &[&str] = accounts::request::SSH_KEY_ALGORITHMS;

/// The longest `authorized_keys` read, in bytes.
pub const FILE_MAX: u64 = 1 << 20;

/// The message a sign-in request is (RFC 4252 5).
const USERAUTH_REQUEST: u8 = 50;

/// What the application of a security key's SSH key starts with, as
/// `ssh-keygen` has it. A browser lets no web page ask for a signature with
/// such a name, so none of those a page gets is a sign-in.
const SSH_APPLICATION: &[u8] = b"ssh:";

/// The flag in a security key's signature that somebody touched it
/// (WebAuthn 6.1, UP).
const TOUCHED: u8 = 1;

/// The longest session identifier: SHA-512's.
const SESSION_ID_MAX: usize = 64;

/// SSH's encoding (RFC 4251 5), read.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let length = u32::from_be_bytes(self.0.get(..4)?.try_into().ok()?) as usize;
        let string = self.0.get(4..4usize.checked_add(length)?)?;
        self.0 = &self.0[4 + length..];
        Some(string)
    }

    fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.string()?).ok()
    }

    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

/// The algorithm's name a key, as SSH carries it, starts with.
pub fn algorithm_of(key: &[u8]) -> Option<&str> {
    Reader(key).text()
}

/// The fingerprint OpenSSH shows for a key: `SHA256:` and the base64,
/// without padding, of its SHA-256.
pub fn fingerprint(key: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, key);
    let text = STANDARD.encode(digest.as_ref());
    format!("SHA256:{}", text.trim_end_matches('='))
}

/// A sign-in request with a public key, as its client signed it.
#[derive(Debug, PartialEq, Eq)]
pub struct Signed<'a> {
    /// The session's identifier.
    pub session: &'a [u8],
    /// The account it signs in to.
    pub user: &'a str,
    /// The key, as SSH carries it.
    pub key: &'a [u8],
}

/// Reads what a client signed to sign in with a key (RFC 4252 7): the
/// session's identifier, then a `publickey` request for SSH's
/// connection service with its signature, and nothing more.
pub fn read_signed(signed: &[u8]) -> Result<Signed<'_>, &'static str> {
    let bad = "the signed sign-in request is not one";
    let mut r = Reader(signed);
    let session = r.string().filter(|s| (1..=SESSION_ID_MAX).contains(&s.len())).ok_or(bad)?;
    if r.byte() != Some(USERAUTH_REQUEST) {
        return Err(bad);
    }
    let user = r.text().ok_or(bad)?;
    if r.string() != Some(b"ssh-connection") || r.string() != Some(b"publickey") {
        return Err(bad);
    }
    // TRUE: the request carries a signature.
    if r.byte().is_none_or(|b| b == 0) {
        return Err(bad);
    }
    let algorithm = r.string().ok_or(bad)?;
    let key = r.string().ok_or(bad)?;
    r.end().ok_or(bad)?;
    // The key's own algorithm is the request's, for the keys checked.
    if algorithm_of(key).map(str::as_bytes) != Some(algorithm) {
        return Err("the sign-in request names another algorithm than its key's");
    }
    Ok(Signed { session, user, key })
}

/// Checks that `signature`, as SSH carries it, is the key's in `signed`
/// over all of `signed`, which [`read_signed`] reads. The request, if
/// it is.
pub fn verify<'a>(signed: &'a [u8], signature: &[u8]) -> Result<Signed<'a>, &'static str> {
    let request = read_signed(signed)?;
    check(request.key, signed, signature)?;
    Ok(request)
}

/// Checks that `signature`, as SSH carries it, is `key`'s over `message`.
fn check(key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), &'static str> {
    let wrong = "the signature is not the key's";
    let mut key = Reader(key);
    let algorithm = key.text().ok_or(wrong)?;
    let mut sig = Reader(signature);
    if sig.text() != Some(algorithm) {
        return Err("the signature is of another algorithm than the key's");
    }
    let blob = sig.string().ok_or(wrong)?;
    match algorithm {
        "ssh-ed25519" => {
            let point = ed25519_point(&mut key).ok_or(wrong)?;
            ended(&[&key, &sig]).ok_or(wrong)?;
            ed25519(point, message, blob)
        }
        "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" => {
            let curve = if algorithm.ends_with("256") { &P256 } else { &P384 };
            let point = curve.point(&mut key).ok_or(wrong)?;
            ended(&[&key, &sig]).ok_or(wrong)?;
            curve.check(point, message, blob)
        }
        "sk-ssh-ed25519@openssh.com" => {
            let point = ed25519_point(&mut key).ok_or(wrong)?;
            ed25519(point, &by_security_key(&mut key, &mut sig, message)?, blob)
        }
        "sk-ecdsa-sha2-nistp256@openssh.com" => {
            let point = P256.point(&mut key).ok_or(wrong)?;
            P256.check(point, &by_security_key(&mut key, &mut sig, message)?, blob)
        }
        _ => return Err("authd does not check signatures of this kind of key"),
    }
    .ok_or(wrong)
}

/// Whether nothing is left in any of `readers`.
fn ended(readers: &[&Reader<'_>]) -> Option<()> {
    readers.iter().try_for_each(|reader| reader.end())
}

fn ed25519_point<'a>(key: &mut Reader<'a>) -> Option<&'a [u8]> {
    key.string().filter(|point| point.len() == 32)
}

/// Whether the Ed25519 signature `blob` is the key `point`'s over `message`.
fn ed25519(point: &[u8], message: &[u8], blob: &[u8]) -> Option<()> {
    if blob.len() != 64 {
        return None;
    }
    UnparsedPublicKey::new(&signature::ED25519, point).verify(message, blob).ok()
}

/// What a security key signed in place of `message` (PROTOCOL.u2f): the
/// digest of the application, which the rest of `key` names, the flags and
/// the count, which are the rest of `sig`, and the message's digest.
fn by_security_key(
    key: &mut Reader<'_>,
    sig: &mut Reader<'_>,
    message: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let wrong = "the signature is not the key's";
    let application = application(key).ok_or("the security key's key is not one for SSH")?;
    // The flags and the four bytes of the count, which goes into what was
    // signed and is compared with nothing, as OpenSSH's server does.
    let &[flags, _, _, _, _] = sig.0 else { return Err(wrong) };
    if flags & TOUCHED == 0 {
        return Err("nobody touched the security key");
    }
    let digest = |bytes: &[u8]| ring::digest::digest(&ring::digest::SHA256, bytes);
    Ok([digest(application).as_ref(), sig.0, digest(message).as_ref()].concat())
}

/// The application of a security key's `key`, its last part, if it is SSH's.
fn application<'a>(key: &mut Reader<'a>) -> Option<&'a [u8]> {
    let application = key.string().filter(|name| name.starts_with(SSH_APPLICATION))?;
    key.end()?;
    Some(application)
}

/// A curve of ECDSA's.
struct Curve {
    name: &'static [u8],
    /// The width of its numbers, in bytes.
    size: usize,
    check: &'static signature::EcdsaVerificationAlgorithm,
}

const P256: Curve =
    Curve { name: b"nistp256", size: 32, check: &signature::ECDSA_P256_SHA256_FIXED };
const P384: Curve =
    Curve { name: b"nistp384", size: 48, check: &signature::ECDSA_P384_SHA384_FIXED };

impl Curve {
    /// The point that `key` goes on with, uncompressed, after this curve's
    /// name (RFC 5656 3.1).
    fn point<'a>(&self, key: &mut Reader<'a>) -> Option<&'a [u8]> {
        key.string().filter(|name| *name == self.name)?;
        key.string().filter(|point| point.len() == 2 * self.size + 1 && point[0] == 4)
    }

    /// Whether the signature `blob` is the key `point`'s over `message`.
    fn check(&self, point: &[u8], message: &[u8], blob: &[u8]) -> Option<()> {
        // r and s, each an mpint (RFC 5656 3.1.2), made the fixed width
        // ring takes.
        let mut numbers = Reader(blob);
        let mut fixed = Vec::with_capacity(2 * self.size);
        for _ in 0..2 {
            fixed.extend_from_slice(&mpint(numbers.string()?, self.size)?);
        }
        numbers.end()?;
        UnparsedPublicKey::new(self.check, point).verify(message, &fixed).ok()
    }
}

/// A positive mpint (RFC 4251 5) as a number `size` bytes wide, big
/// end first, if it is one and fits.
fn mpint(bytes: &[u8], size: usize) -> Option<Vec<u8>> {
    // Positive: no sign bit, and a leading zero only before one.
    if bytes.first().is_some_and(|&b| b & 0x80 != 0) {
        return None;
    }
    if bytes.len() > 1 && bytes[0] == 0 && bytes[1] & 0x80 == 0 {
        return None;
    }
    let digits = bytes.strip_prefix(&[0]).unwrap_or(bytes);
    if digits.len() > size {
        return None;
    }
    let mut fixed = vec![0; size - digits.len()];
    fixed.extend_from_slice(digits);
    Some(fixed)
}

/// Whether an `authorized_keys` file's `text` names `key`. Each line is
/// a key's algorithm, its base64 and a comment; blank lines and lines
/// starting with `#` are none. A line with options before its key is
/// passed over, and `skipped` called with its number.
pub fn names(text: &str, key: &[u8], mut skipped: impl FnMut(usize)) -> bool {
    let Some(algorithm) = algorithm_of(key) else { return false };
    let mut found = false;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_ascii_whitespace();
        let Some(first) = words.next() else { continue };
        if !is_key_type(first) {
            skipped(number + 1);
            continue;
        }
        let Some(decoded) = words.next().and_then(|text| STANDARD.decode(text).ok()) else {
            continue;
        };
        // A line's key is of the kind it says.
        if first == algorithm && algorithm_of(&decoded) == Some(first) && decoded == key {
            found = true;
        }
    }
    found
}

/// Whether `key`, as SSH carries it, is whole for its algorithm: an
/// Ed25519 key's 32 bytes, or an ECDSA key's curve and its point
/// uncompressed, then the application of a security key's, and nothing after
/// (RFC 8709, RFC 5656 3.1, PROTOCOL.u2f). A key that is not would never
/// sign anyone in.
pub(crate) fn whole(key: &[u8]) -> bool {
    let mut key = Reader(key);
    let ends = match key.text() {
        Some("ssh-ed25519") => ed25519_point(&mut key).and_then(|_| key.end()),
        Some("ecdsa-sha2-nistp256") => P256.point(&mut key).and_then(|_| key.end()),
        Some("ecdsa-sha2-nistp384") => P384.point(&mut key).and_then(|_| key.end()),
        Some("sk-ssh-ed25519@openssh.com") => {
            ed25519_point(&mut key).and_then(|_| application(&mut key)).map(|_| ())
        }
        Some("sk-ecdsa-sha2-nistp256@openssh.com") => {
            P256.point(&mut key).and_then(|_| application(&mut key)).map(|_| ())
        }
        _ => None,
    };
    ends.is_some()
}

/// The key a public key's `line` holds, as `ssh-keygen` writes it in a
/// `.pub` file: its algorithm, its base64 and maybe a comment. `None` for
/// a line that holds none, or one of another kind than it says.
pub fn public_line(line: &str) -> Option<Vec<u8>> {
    let mut words = line.split_ascii_whitespace();
    let algorithm = words.next().filter(|word| is_key_type(word))?;
    let key = STANDARD.decode(words.next()?).ok()?;
    (algorithm_of(&key) == Some(algorithm)).then_some(key)
}

/// A key that a line of an `authorized_keys` file holds, for the tools
/// that list and edit the file.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// The line's number in the file, from 1.
    pub line: usize,
    /// Whether options come before the key, so that authd passes the line
    /// over (see [`names`]).
    pub options: bool,
    /// The key's algorithm, as SSH names it.
    pub algorithm: String,
    /// The key, as SSH carries it.
    pub key: Vec<u8>,
    /// What follows the key on the line.
    pub comment: String,
}

/// The lines of `text`, an `authorized_keys` file's, that hold a key, in
/// the order they come. A blank line, a comment and a line with no key in
/// it are none.
pub fn entries(text: &str) -> Vec<Entry> {
    text.lines().enumerate().filter_map(|(at, line)| entry(at + 1, line)).collect()
}

/// The key `text`, line number `line`, holds, if any. Options come first,
/// and a quoted one may hold spaces, so the key is taken to be the first
/// word of a key's kind that a key of that kind follows.
fn entry(line: usize, text: &str) -> Option<Entry> {
    let text = text.trim();
    if text.starts_with('#') {
        return None;
    }
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    (0..words.len().saturating_sub(1)).find_map(|at| {
        // `public_line` reads the two words only, as the line it is given
        // starts with its key.
        let key = public_line(&format!("{} {}", words[at], words[at + 1]))?;
        Some(Entry {
            line,
            options: at > 0,
            algorithm: algorithm_of(&key)?.to_string(),
            key,
            comment: words[at + 2..].join(" "),
        })
    })
}

/// The fingerprint of the key a `.pub` file holds, as `ssh-keygen -l`
/// shows it: `text` is the file's, whose first line is the key. `None` for
/// a file that holds none.
pub fn file_fingerprint(text: &str) -> Option<String> {
    let key = public_line(text.lines().next()?)?;
    Some(fingerprint(&key))
}

/// Whether `word` is a key's algorithm, as an `authorized_keys` line
/// starts with, rather than options.
fn is_key_type(word: &str) -> bool {
    word.starts_with("ssh-")
        || word.starts_with("ecdsa-sha2-")
        || word.starts_with("sk-")
        || word.starts_with("rsa-sha2-")
}

/// Checks that what `fd` is open on is `user`'s or root's, and that no
/// one else may change it, as OpenSSH's StrictModes checks.
pub(crate) fn safe(fd: impl AsFd, user: &User, what: &str) -> Result<std::fs::Metadata, String> {
    let file = File::from(fd.as_fd().try_clone_to_owned().map_err(|err| format!("{what}: {err}"))?);
    let meta = file.metadata().map_err(|err| format!("{what}: {err}"))?;
    if meta.uid() != user.uid && meta.uid() != 0 {
        return Err(format!("{what} is user {}'s, not {}'s", meta.uid(), user.name));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!("{what} may be changed by others (mode {:o})", meta.mode() & 0o7777));
    }
    Ok(meta)
}

/// The text of `user`'s `~/.ssh/authorized_keys`, if the file and the
/// folders it is in are safe to take keys from (each theirs or root's,
/// and no one else's to change), reached without following a link from
/// the home on. `None` when there is no such file: no key signs in.
pub fn read_authorized(user: &User) -> Result<Option<String>, String> {
    let absent = |err: &io::Error| err.kind() == io::ErrorKind::NotFound;
    // In Rescue, the home in the installed system's root (ADR 0540).
    let home = accounts::rescue::installed(&user.home);
    let home = home.to_str().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput));
    let home = match home.and_then(Dir::open) {
        Ok(fd) => fd,
        Err(err) if absent(&err) => return Ok(None),
        Err(err) => return Err(format!("{}: {err}", user.home)),
    };
    safe(&home, user, &user.home)?;
    let folder = match home.dir_at(".ssh") {
        Ok(fd) => fd,
        Err(err) if absent(&err) => return Ok(None),
        Err(err) => return Err(format!("{}/.ssh: {err}", user.home)),
    };
    let shown = format!("{}/.ssh/authorized_keys", user.home.trim_end_matches('/'));
    safe(&folder, user, &format!("{}/.ssh", user.home.trim_end_matches('/')))?;
    let fd = match folder.open_at("authorized_keys", false) {
        Ok(fd) => fd,
        Err(err) if absent(&err) => return Ok(None),
        Err(err) => return Err(format!("{shown}: {err}")),
    };
    let meta = safe(&fd, user, &shown)?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    let mut text = String::new();
    File::from(fd)
        .take(FILE_MAX)
        .read_to_string(&mut text)
        .map_err(|err| format!("{shown}: {err}"))?;
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    use ring::rand::SystemRandom;
    use ring::signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair};

    fn string(out: &mut Vec<u8>, bytes: &[u8]) {
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(bytes);
    }

    /// What a client signs to sign `user` in with `key` in session
    /// `session`.
    fn request(session: &[u8], user: &str, algorithm: &str, key: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        string(&mut out, session);
        out.push(USERAUTH_REQUEST);
        string(&mut out, user.as_bytes());
        string(&mut out, b"ssh-connection");
        string(&mut out, b"publickey");
        out.push(1);
        string(&mut out, algorithm.as_bytes());
        string(&mut out, key);
        out
    }

    fn ed25519(seed: u8) -> (Ed25519KeyPair, Vec<u8>) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let mut key = Vec::new();
        string(&mut key, b"ssh-ed25519");
        string(&mut key, pair.public_key().as_ref());
        (pair, key)
    }

    fn ed25519_signature(pair: &Ed25519KeyPair, signed: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        string(&mut out, b"ssh-ed25519");
        string(&mut out, pair.sign(signed).as_ref());
        out
    }

    /// r or s as an mpint: its leading zeros gone, and a zero before a
    /// top bit.
    fn as_mpint(fixed: &[u8]) -> Vec<u8> {
        let start = fixed.iter().position(|&b| b != 0).unwrap_or(fixed.len());
        let mut digits = fixed[start..].to_vec();
        if digits.first().is_some_and(|&b| b & 0x80 != 0) {
            digits.insert(0, 0);
        }
        digits
    }

    #[test]
    fn ed25519_signatures_are_checked() {
        let (pair, key) = ed25519(7);
        let signed = request(&[9; 32], "alice", "ssh-ed25519", &key);
        let signature = ed25519_signature(&pair, &signed);
        let request = verify(&signed, &signature).unwrap();
        assert_eq!(request, Signed { session: &[9; 32], user: "alice", key: &key });

        // Another key's signature, a changed request or session, and a
        // signature cut short are refused.
        let (other, _) = ed25519(8);
        assert!(verify(&signed, &ed25519_signature(&other, &signed)).is_err());
        let mut changed = signed.clone();
        changed[10] ^= 1;
        assert!(verify(&changed, &signature).is_err());
        let bob = request_for(&key, "bob");
        assert!(verify(&bob, &signature).is_err());
        assert!(verify(&signed, &signature[..signature.len() - 1]).is_err());
        assert!(verify(&signed, &[]).is_err());
    }

    fn request_for(key: &[u8], user: &str) -> Vec<u8> {
        request(&[9; 32], user, "ssh-ed25519", key)
    }

    #[test]
    fn ecdsa_signatures_are_checked() {
        let random = SystemRandom::new();
        for (name, curve, signing, size) in [
            (
                "ecdsa-sha2-nistp256",
                &b"nistp256"[..],
                &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
                32,
            ),
            ("ecdsa-sha2-nistp384", b"nistp384", &signature::ECDSA_P384_SHA384_FIXED_SIGNING, 48),
        ] {
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(signing, &random).unwrap();
            let pair = EcdsaKeyPair::from_pkcs8(signing, pkcs8.as_ref(), &random).unwrap();
            let mut key = Vec::new();
            string(&mut key, name.as_bytes());
            string(&mut key, curve);
            string(&mut key, pair.public_key().as_ref());
            let signed = request(&[3; 48], "alice", name, &key);
            // Many signatures, so that some r or s has its top bit set,
            // or a leading zero byte.
            for _ in 0..16 {
                let fixed = pair.sign(&random, &signed).unwrap();
                let (r, s) = fixed.as_ref().split_at(size);
                let mut numbers = Vec::new();
                string(&mut numbers, &as_mpint(r));
                string(&mut numbers, &as_mpint(s));
                let mut signature = Vec::new();
                string(&mut signature, name.as_bytes());
                string(&mut signature, &numbers);
                assert!(verify(&signed, &signature).is_ok(), "{name}");
                let mut wrong = signature.clone();
                let last = wrong.len() - 1;
                wrong[last] ^= 1;
                assert!(verify(&signed, &wrong).is_err(), "{name}");
            }
        }
    }

    // What OpenSSH signed with its own test keys, for `ssh-keygen -Y verify`:
    // regress/unittests/sshsig/testdata/{ed25519_sk,ecdsa_sk}.{pub,sig}.
    const ED25519_SK: &str = "AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIJsaDYXQYruc6bilCYDIK4YSOeG+zmrRO2M9t03//7LH\
        AAAABHNzaDo=";
    const ED25519_SK_SIGNED: &str = "AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAQCL7t5ONb/4tDYz6wIP4oW0fWftUUUmif9JkWzE4PJXx\
        xZOUUqPrXtizVSvlNXq5oRdCFyTysEDahAgdM8A0sg8BEjRWeA==";
    const ECDSA_SK: &str = "AAAAInNrLWVjZHNhLXNoYTItbmlzdHAyNTZAb3BlbnNzaC5jb20AAAAIbmlzdHAyNTYAAABBBKDVa5jRcT5V7E6y\
        smwVi7HJWh7p5D+hebLPakQcpnD2ajJZ6G/4WzuhlYWnclWY63JspDp299Rlhq5AT86/g8AAAAAEc3NoOg==";
    const ECDSA_SK_SIGNED: &str = "AAAAInNrLWVjZHNhLXNoYTItbmlzdHAyNTZAb3BlbnNzaC5jb20AAABIAAAAIHohGwyy8iKT3zwd1TYA9V/Ioo7h\
        /3zCJUtyq/Qigt/HAAAAIGzidTwq7D/kFa7Xjcp/KkdbIs4MfQpfAW/0OciajlpzARI0Vng=";

    /// The message of those signatures (PROTOCOL.sshsig).
    fn openssh_message() -> Vec<u8> {
        let digest =
            ring::digest::digest(&ring::digest::SHA512, b"This is a test, this is only a test");
        let mut message = b"SSHSIG".to_vec();
        for part in [&b"unittest"[..], b"", b"sha512", digest.as_ref()] {
            string(&mut message, part);
        }
        message
    }

    #[test]
    fn what_openssh_signed_with_a_security_key_is_right_and_nothing_near_it() {
        let message = openssh_message();
        for (key, signed) in [(ED25519_SK, ED25519_SK_SIGNED), (ECDSA_SK, ECDSA_SK_SIGNED)] {
            let (key, signed) = (STANDARD.decode(key).unwrap(), STANDARD.decode(signed).unwrap());
            assert!(whole(&key));
            assert!(names(
                &format!("{} {}", algorithm_of(&key).unwrap(), STANDARD.encode(&key)),
                &key,
                |_| panic!("passed over")
            ));
            assert_eq!(check(&key, &message, &signed), Ok(()));
            assert!(check(&key, b"another", &signed).is_err());
            // The flags, the count and the numbers are all signed.
            for at in signed.len() - 40..signed.len() {
                let mut other = signed.clone();
                other[at] ^= 1;
                assert!(check(&key, &message, &other).is_err(), "byte {at}");
            }
            // The application is, and is SSH's.
            let end = key.len();
            let mut other = key.clone();
            other[end - 1] = b';';
            assert!(check(&other, &message, &signed).is_err());
            assert!(!whole(&other));
            for (key, signed) in [
                (&key[..], &signed[..signed.len() - 1]),
                (&key, &[&signed[..], b"x"].concat()),
                (&[&key[..], b"x"].concat(), &signed),
                (&key[..end - 8], &signed),
            ] {
                assert!(check(key, &message, signed).is_err());
            }
        }
    }

    /// A key that a security key holds for `application`, and its signature
    /// of `message` with `flags`.
    fn by_a_security_key(application: &[u8], message: &[u8], flags: u8) -> (Vec<u8>, Vec<u8>) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[5; 32]).unwrap();
        let (mut key, mut signature) = (Vec::new(), Vec::new());
        for part in [&b"sk-ssh-ed25519@openssh.com"[..], pair.public_key().as_ref(), application] {
            string(&mut key, part);
        }
        let digest = |bytes: &[u8]| ring::digest::digest(&ring::digest::SHA256, bytes);
        let end = [flags, 0, 0, 0, 9];
        let signed = [digest(application).as_ref(), &end, digest(message).as_ref()].concat();
        string(&mut signature, b"sk-ssh-ed25519@openssh.com");
        string(&mut signature, pair.sign(&signed).as_ref());
        signature.extend_from_slice(&end);
        (key, signature)
    }

    #[test]
    fn a_security_key_signs_somebody_in_only_when_it_was_touched_for_ssh() {
        let algorithm = "sk-ssh-ed25519@openssh.com";
        let signs_in = |application: &[u8], flags| {
            let (key, _) = by_a_security_key(application, b"", flags);
            let signed = request(&[9; 32], "alice", algorithm, &key);
            let (_, signature) = by_a_security_key(application, &signed, flags);
            verify(&signed, &signature).map(|request| request.user.to_string())
        };
        assert_eq!(signs_in(b"ssh:", 1), Ok("alice".into()));
        assert_eq!(signs_in(b"ssh:work", 5), Ok("alice".into()));
        // The PIN alone is no touch.
        assert_eq!(signs_in(b"ssh:", 4), Err("nobody touched the security key"));
        assert_eq!(signs_in(b"ssh:", 0), Err("nobody touched the security key"));
        let elsewhere = Err("the security key's key is not one for SSH");
        assert_eq!(signs_in(b"example.org", 1), elsewhere);
        // A plain key's signature is not a security key's.
        let (pair, key) = ed25519(5);
        let signed = request(&[9; 32], "alice", "ssh-ed25519", &key);
        let (_, sk) = by_a_security_key(b"ssh:", &signed, 1);
        assert!(verify(&signed, &sk).is_err());
        assert!(verify(&signed, &ed25519_signature(&pair, &signed)).is_ok());
    }

    #[test]
    fn requests_are_read_strictly() {
        let (_, key) = ed25519(1);
        let good = request(&[1; 32], "alice", "ssh-ed25519", &key);
        assert!(read_signed(&good).is_ok());
        // Another algorithm than the key's, another service, no session,
        // a request with no signature, and bytes after it.
        assert!(read_signed(&request(&[1; 32], "alice", "ecdsa-sha2-nistp256", &key)).is_err());
        let mut other = Vec::new();
        string(&mut other, &[1; 32]);
        other.push(USERAUTH_REQUEST);
        string(&mut other, b"alice");
        string(&mut other, b"ssh-userauth");
        assert!(read_signed(&other).is_err());
        assert!(read_signed(&request(&[], "alice", "ssh-ed25519", &key)).is_err());
        assert!(read_signed(&request(&[1; 65], "alice", "ssh-ed25519", &key)).is_err());
        let mut probe = good.clone();
        let at = 4 + 32 + 1 + 4 + 5 + 4 + 14 + 4 + 9;
        probe[at] = 0;
        assert!(read_signed(&probe).is_err());
        let mut longer = good;
        longer.push(0);
        assert!(read_signed(&longer).is_err());
        assert!(read_signed(&[0, 0, 0, 200]).is_err());
    }

    #[test]
    fn mpints_take_the_fixed_width() {
        assert_eq!(mpint(&[1, 2], 4), Some(vec![0, 0, 1, 2]));
        assert_eq!(mpint(&[0, 0x80], 2), Some(vec![0, 0x80]));
        assert_eq!(mpint(&[], 2), Some(vec![0, 0]));
        // Negative, a needless zero, and too wide.
        assert_eq!(mpint(&[0x80], 2), None);
        assert_eq!(mpint(&[0, 1], 2), None);
        assert_eq!(mpint(&[1, 2, 3], 2), None);
    }

    #[test]
    fn authorized_keys_lines_are_read() {
        let (_, key) = ed25519(5);
        let (_, other) = ed25519(6);
        let text = STANDARD.encode(&key);
        let file = format!(
            "# alice's keys\n\n  ssh-ed25519 {text} alice@laptop\n\
             command=\"/bin/date\" ssh-ed25519 {} restricted\n",
            STANDARD.encode(&other)
        );
        let mut skipped = Vec::new();
        assert!(names(&file, &key, |n| skipped.push(n)));
        assert_eq!(skipped, [4]);
        // The key with options is not taken without them.
        assert!(!names(&file, &other, |_| {}));
        // A line whose type is not its key's, a key cut short, and no key.
        assert!(!names(&format!("ecdsa-sha2-nistp256 {text}\n"), &key, |_| {}));
        let cut = STANDARD.encode(&key[..key.len() - 1]);
        assert!(!names(&format!("ssh-ed25519 {cut}\n"), &key, |_| {}));
        assert!(!names("ssh-ed25519\n", &key, |_| {}));
        assert!(!names("", &key, |_| {}));
    }

    #[test]
    fn the_keys_of_a_file_are_listed() {
        let (_, key) = ed25519(5);
        let (_, other) = ed25519(6);
        let file = format!(
            "# alice's keys\n\n  ssh-ed25519 {} alice@laptop\n\
             command=\"ssh-keygen -y\",restrict ssh-ed25519 {} a  restricted   key\n\
             ssh-ed25519\nnot a key at all\nssh-ed25519 AAAA\necdsa-sha2-nistp256 {}\n",
            STANDARD.encode(&key),
            STANDARD.encode(&other),
            STANDARD.encode(&key)
        );
        let found = entries(&file);
        // The line with the wrong kind, the one cut short and the words
        // that are no key are none.
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].line, found[0].options), (3, false));
        assert_eq!(found[0].algorithm, "ssh-ed25519");
        assert_eq!(found[0].key, key);
        assert_eq!(found[0].comment, "alice@laptop");
        assert_eq!((found[1].line, found[1].options), (4, true));
        assert_eq!(found[1].key, other);
        assert_eq!(found[1].comment, "a restricted key");
        assert!(entries("").is_empty());
        assert!(entries("# ssh-ed25519\n").is_empty());
    }

    #[test]
    fn fingerprints_are_openssh_s() {
        // An Ed25519 key of the points 0 to 31, and its fingerprint as
        // `ssh-keygen -l` shows it, worked out apart from this code.
        let line = "AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
        let key = STANDARD.decode(line).unwrap();
        assert_eq!(fingerprint(&key), "SHA256:ZkAslGjFiUHdGf/WUL8rQvkib4PTvQatUV0OUQSncCA");
    }

    #[test]
    fn a_public_key_file_s_first_line_gives_its_fingerprint() {
        let line = "AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
        let fingerprint = "SHA256:ZkAslGjFiUHdGf/WUL8rQvkib4PTvQatUV0OUQSncCA";
        let file = format!("ssh-ed25519 {line} root@dukovo\n");
        assert_eq!(file_fingerprint(&file).as_deref(), Some(fingerprint));
        assert_eq!(file_fingerprint(&file.replace('\n', "")).as_deref(), Some(fingerprint));
        assert_eq!(file_fingerprint(""), None);
        assert_eq!(file_fingerprint("not a key\n"), None);
        assert_eq!(file_fingerprint(&format!("\n{file}")), None);
    }

    #[test]
    fn unsafe_files_give_no_keys() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("sshkeys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ssh = dir.join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        let me = sysapi::process::uid();
        let user = User {
            name: "me".into(),
            uid: me,
            gid: me,
            full_name: String::new(),
            home: dir.display().to_string(),
            shell: String::new(),
        };
        let mode = |path: &std::path::Path, mode: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(&dir, 0o700);
        mode(&ssh, 0o700);
        assert_eq!(read_authorized(&user), Ok(None));
        let file = ssh.join("authorized_keys");
        std::fs::write(&file, "ssh-ed25519 AAAA\n").unwrap();
        mode(&file, 0o600);
        assert_eq!(read_authorized(&user), Ok(Some("ssh-ed25519 AAAA\n".into())));
        // Others may write the file, or the folder; the file is a link.
        mode(&file, 0o622);
        assert!(read_authorized(&user).unwrap_err().contains("changed by others"));
        mode(&file, 0o600);
        mode(&ssh, 0o777);
        assert!(read_authorized(&user).is_err());
        mode(&ssh, 0o700);
        std::fs::rename(&file, ssh.join("real")).unwrap();
        std::os::unix::fs::symlink("real", &file).unwrap();
        assert!(read_authorized(&user).is_err());
        // Another's home.
        let theirs = User { uid: me + 1, ..user.clone() };
        if me != 0 {
            assert!(read_authorized(&theirs).unwrap_err().contains("not me's"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_key_is_whole_only_with_all_its_algorithm_needs_and_no_more() {
        let key = |parts: &[&[u8]]| {
            let mut out = Vec::new();
            for part in parts {
                string(&mut out, part);
            }
            out
        };
        let mut point = vec![4u8; 65];
        assert!(whole(&key(&[b"ssh-ed25519", &[7; 32]])));
        assert!(whole(&key(&[b"ecdsa-sha2-nistp256", b"nistp256", &point])));
        point.resize(97, 4);
        assert!(whole(&key(&[b"ecdsa-sha2-nistp384", b"nistp384", &point])));
        for short in [
            key(&[b"ssh-ed25519"]),
            key(&[b"ssh-ed25519", &[7; 31]]),
            key(&[b"ssh-ed25519", &[7; 32], b"more"]),
            key(&[b"ecdsa-sha2-nistp384", b"nistp256", &point]),
            key(&[b"ecdsa-sha2-nistp384", b"nistp384", &point[1..]]),
            key(&[b"ecdsa-sha2-nistp384", b"nistp384", &[2; 97]]),
            key(&[b"ssh-rsa", &[1; 64]]),
        ] {
            assert!(!whole(&short), "{short:?}");
        }
    }
}
