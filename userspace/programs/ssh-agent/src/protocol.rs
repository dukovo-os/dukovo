// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The agent protocol's messages (draft-ietf-sshm-ssh-agent). Each is a
//! frame: four bytes that give its length, then a byte for its kind, then
//! its fields, in SSH's encoding (RFC 4251 5).

use ssh_key::encoding::Decode;
use ssh_key::private::KeypairData;
use zeroize::Zeroizing;

/// The longest frame taken, after its length, as OpenSSH's agent.
pub const FRAME_MAX: usize = 256 * 1024;

/// The flags of a signature request that choose RSA's hash.
pub const RSA_SHA2_256: u32 = 2;
/// See [`RSA_SHA2_256`].
pub const RSA_SHA2_512: u32 = 4;

/// The kinds of the answers.
pub const FAILURE: u8 = 5;
/// It was done.
pub const SUCCESS: u8 = 6;
/// The keys offered.
pub const IDENTITIES_ANSWER: u8 = 12;
/// A signature.
pub const SIGN_RESPONSE: u8 = 14;

const REQUEST_IDENTITIES: u8 = 11;
const SIGN_REQUEST: u8 = 13;
const ADD_IDENTITY: u8 = 17;
const REMOVE_IDENTITY: u8 = 18;
const REMOVE_ALL_IDENTITIES: u8 = 19;
const LOCK: u8 = 22;
const UNLOCK: u8 = 23;
const ADD_ID_CONSTRAINED: u8 = 25;

const CONSTRAIN_LIFETIME: u8 = 1;

/// What a client asks.
pub enum Request {
    /// The keys offered.
    List,
    /// A signature of `data` by the key whose public form is `key`.
    Sign {
        /// The public key, as SSH sends one.
        key: Vec<u8>,
        /// What to sign.
        data: Vec<u8>,
        /// Which hash, for RSA.
        flags: u32,
    },
    /// Hold a key in memory.
    Add {
        /// The private key.
        key: Box<KeypairData>,
        /// Its comment.
        comment: String,
        /// For how many seconds; `None` for as long as the agent runs.
        lifetime: Option<u32>,
    },
    /// Offer a key no more.
    Remove {
        /// Its public form.
        key: Vec<u8>,
    },
    /// Offer no key.
    RemoveAll,
    /// Refuse everything until unlocked with the same words.
    Lock(Zeroizing<Vec<u8>>),
    /// See [`Request::Lock`].
    Unlock(Zeroizing<Vec<u8>>),
    /// What this agent does not do: smart cards, extensions such as
    /// `session-bind@openssh.com`, a key to be confirmed at each use.
    Unsupported,
}

/// A message that does not read.
#[derive(Debug, PartialEq, Eq)]
pub struct Malformed;

/// The next `n` bytes of `from`.
fn take<'a>(from: &mut &'a [u8], n: usize) -> Result<&'a [u8], Malformed> {
    let (taken, rest) = from.split_at_checked(n).ok_or(Malformed)?;
    *from = rest;
    Ok(taken)
}

fn number(from: &mut &[u8]) -> Result<u32, Malformed> {
    let bytes = take(from, 4)?.try_into().map_err(|_| Malformed)?;
    Ok(u32::from_be_bytes(bytes))
}

fn string<'a>(from: &mut &'a [u8]) -> Result<&'a [u8], Malformed> {
    let length = usize::try_from(number(from)?).map_err(|_| Malformed)?;
    take(from, length)
}

/// An [`ADD_IDENTITY`] message's fields, or one with constraints. A key of
/// a kind this agent does not hold, and a constraint it cannot keep, are
/// refused rather than held without it.
fn add(from: &mut &[u8], constrained: bool) -> Result<Request, Malformed> {
    let Ok(key) = KeypairData::decode(from) else {
        *from = &[];
        return Ok(Request::Unsupported);
    };
    let comment = String::from_utf8_lossy(string(from)?).into_owned();
    let mut lifetime = None;
    while constrained && !from.is_empty() {
        if take(from, 1)?[0] != CONSTRAIN_LIFETIME {
            *from = &[];
            return Ok(Request::Unsupported);
        }
        lifetime = Some(number(from)?);
    }
    let held = matches!(key, KeypairData::Ed25519(_) | KeypairData::Rsa(_) | KeypairData::Ecdsa(_));
    Ok(if held {
        Request::Add { key: Box::new(key), comment, lifetime }
    } else {
        Request::Unsupported
    })
}

/// Reads the message `body`, a frame without its length.
///
/// # Errors
///
/// When it is not one: nothing is to be done with it.
pub fn parse(body: &[u8]) -> Result<Request, Malformed> {
    let (&kind, mut from) = body.split_first().ok_or(Malformed)?;
    let from = &mut from;
    let request = match kind {
        REQUEST_IDENTITIES => Request::List,
        SIGN_REQUEST => Request::Sign {
            key: string(from)?.to_vec(),
            data: string(from)?.to_vec(),
            flags: number(from)?,
        },
        ADD_IDENTITY => add(from, false)?,
        ADD_ID_CONSTRAINED => add(from, true)?,
        REMOVE_IDENTITY => Request::Remove { key: string(from)?.to_vec() },
        REMOVE_ALL_IDENTITIES => Request::RemoveAll,
        LOCK => Request::Lock(Zeroizing::new(string(from)?.to_vec())),
        UNLOCK => Request::Unlock(Zeroizing::new(string(from)?.to_vec())),
        // Smart cards, extensions and what a later draft adds.
        _ => return Ok(Request::Unsupported),
    };
    if from.is_empty() { Ok(request) } else { Err(Malformed) }
}

/// Appends `bytes` to `to` as a string.
pub fn put_string(to: &mut Vec<u8>, bytes: &[u8]) {
    // Nothing the agent says comes near 4 GiB.
    to.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_be_bytes());
    to.extend_from_slice(bytes);
}

/// The frame of a message of `kind` with the fields `fields`.
pub fn frame(kind: u8, fields: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(fields.len() + 5);
    let length = u32::try_from(fields.len() + 1).unwrap_or(u32::MAX);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.push(kind);
    frame.extend_from_slice(fields);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_request_is_read_as_the_draft_writes_it() {
        let body = [13, 0, 0, 0, 2, b'k', b'y', 0, 0, 0, 3, b'm', b's', b'g', 0, 0, 0, 4];
        let Ok(Request::Sign { key, data, flags }) = parse(&body) else { panic!() };
        assert_eq!((key.as_slice(), data.as_slice(), flags), (&b"ky"[..], &b"msg"[..], 4));
        // Every cut of it, and one byte more, is refused.
        for end in 0..body.len() {
            assert!(parse(&body[..end]).is_err(), "{end}");
        }
        assert!(parse(&[&body[..], &[0]].concat()).is_err());
        assert!(parse(&[13, 0xff, 0xff, 0xff, 0xff]).is_err());
    }

    /// An `ssh-ed25519` key: its public half, then both.
    fn ed25519(kind: u8) -> Vec<u8> {
        let signing = ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]);
        let mut body = vec![kind];
        put_string(&mut body, b"ssh-ed25519");
        put_string(&mut body, &signing.public.0);
        put_string(&mut body, &signing.to_bytes());
        put_string(&mut body, b"me@here");
        body
    }

    #[test]
    fn a_key_is_added_with_its_lifetime_and_never_without_a_constraint_asked_for() {
        let Ok(Request::Add { comment, lifetime: None, .. }) = parse(&ed25519(17)) else {
            panic!()
        };
        assert_eq!(comment, "me@here");
        let with = |more: &[u8]| parse(&[ed25519(25), more.to_vec()].concat());
        assert!(matches!(with(&[1, 0, 0, 0, 60]), Ok(Request::Add { lifetime: Some(60), .. })));
        // To be confirmed at each use, and an extension's.
        assert!(matches!(with(&[2]), Ok(Request::Unsupported)));
        assert!(matches!(with(&[1, 0, 0, 0, 60, 255]), Ok(Request::Unsupported)));
        assert!(with(&[1, 0]).is_err());
    }

    #[test]
    fn session_bind_and_smart_cards_are_said_to_be_unsupported() {
        let mut body = vec![27];
        put_string(&mut body, b"session-bind@openssh.com");
        assert!(matches!(parse(&body), Ok(Request::Unsupported)));
        assert!(matches!(parse(&[20]), Ok(Request::Unsupported)));
        assert!(parse(&[]).is_err());
        assert_eq!(frame(FAILURE, &[]), [0, 0, 0, 1, 5]);
        assert_eq!(frame(SUCCESS, &[]), [0, 0, 0, 1, 6]);
    }
}
