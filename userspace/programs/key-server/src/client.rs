// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client: a server's advertisement checked, a secret bound to one of
//! its keys, and had again with the server's help.

use std::fmt;

use p521::PublicKey;
use serde_json::{Map, Value, json};
use zeroize::Zeroizing;

use crate::exchange::{self, Recovery};
use crate::jose::{self, Jwk, Signed, Use};
use crate::{Error, MESSAGE_MAX, Request};

/// What a server says its keys are.
#[derive(Clone)]
pub struct Advertisement {
    /// The keys as it wrote them, which a binding keeps.
    set: Value,
    keys: Vec<Jwk>,
    signed: Signed,
}

impl Advertisement {
    /// The request for a server's advertisement, signed with the key that
    /// goes by `trusted` if one is known.
    pub fn request(trusted: Option<&str>) -> Request {
        let path = trusted.map_or("/adv".into(), |name| format!("/adv/{name}"));
        Request { method: "GET".into(), path, body: Vec::new() }
    }

    /// Reads one. Each signing key in it has to have signed it, which shows
    /// that the sender holds them all; whether they are the right server's,
    /// a person or an older key says ([`Advertisement::is_by`]).
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] or [`Error::Unsigned`].
    pub fn read(message: &[u8]) -> Result<Advertisement, Error> {
        const WHAT: &str = "the list of its keys";
        if message.len() > MESSAGE_MAX {
            return Err(Error::Malformed(WHAT));
        }
        let message: Value = serde_json::from_slice(message).map_err(|_| Error::Malformed(WHAT))?;
        let signed = Signed::read(&message)?;
        let set: Value =
            serde_json::from_slice(&signed.payload).map_err(|_| Error::Malformed(WHAT))?;
        let keys = read_set(&set)?;
        if !keys.iter().any(|key| key.purpose == Use::Exchange) {
            return Err(Error::Malformed("it has no key for the exchange"));
        }
        let mut signers = keys.iter().filter(|key| key.purpose == Use::Signing).peekable();
        if signers.peek().is_none() || !signers.all(|key| signed.is_by(key)) {
            return Err(Error::Unsigned);
        }
        Ok(Advertisement { set, keys, signed })
    }

    /// The thumbprints of its signing keys: what a person compares with what
    /// the server itself says.
    pub fn thumbprints(&self) -> Vec<String> {
        let signers = self.keys.iter().filter(|key| key.purpose == Use::Signing);
        signers.map(Jwk::thumbprint).collect()
    }

    /// Whether a signing key that goes by `name` is among its keys.
    pub fn has(&self, name: &str) -> bool {
        self.keys.iter().any(|key| key.purpose == Use::Signing && key.is_named(name))
    }

    /// Whether `key`, which is trusted already, signed it.
    pub fn is_by(&self, key: &Jwk) -> bool {
        self.signed.is_by(key)
    }

    /// Binds `secret` to the server at `url`, whose advertisement this is.
    ///
    /// # Errors
    ///
    /// [`Error::NoRandom`].
    pub fn bind(&self, url: &str, secret: &[u8]) -> Result<Binding, Error> {
        let server = self
            .keys
            .iter()
            .find(|key| key.purpose == Use::Exchange)
            .ok_or(Error::Malformed("it has no key for the exchange"))?;
        let (client, shared) = exchange::provide(&server.public)?;
        let mut header = Map::new();
        header.insert("kid".into(), server.thumbprint().into());
        header.insert("epk".into(), jose::write_point(&client));
        let tang = json!({ "adv": self.set, "url": url });
        header.insert("clevis".into(), json!({ "pin": "tang", "tang": tang }));
        Binding::of(jose::encrypt(secret, &shared, header)?)
    }
}

/// The keys of a set, those of other kinds left out.
fn read_set(set: &Value) -> Result<Vec<Jwk>, Error> {
    let all = set["keys"].as_array().ok_or(Error::Malformed("a list of keys"))?;
    all.iter().filter_map(|key| Jwk::read(key).transpose()).collect()
}

/// A secret that a server helps to have again, as Clevis writes one into
/// the header of a LUKS2 volume.
#[derive(Clone)]
pub struct Binding {
    encrypted: Value,
    /// Where the server is.
    pub url: String,
    /// The client's public half.
    client: PublicKey,
    /// The server's key, and the name it was asked by then.
    server: PublicKey,
    name: String,
    /// The server's signing keys as they were.
    trusted: Vec<Jwk>,
}

/// The same secret, bound the same way.
impl PartialEq for Binding {
    fn eq(&self, other: &Binding) -> bool {
        self.encrypted == other.encrypted
    }
}

impl Eq for Binding {}

/// Where the server is: the rest says nothing to a person.
impl fmt::Debug for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Binding").field("url", &self.url).finish_non_exhaustive()
    }
}

impl Binding {
    /// Reads the token of a LUKS2 header; `None` for one of another kind, or
    /// of Clevis with something else than one key server.
    ///
    /// # Errors
    ///
    /// If it is one of a key server and does not hold together.
    pub fn read(token: &Value) -> Result<Option<Binding>, Error> {
        if token["type"] != "clevis" {
            return Ok(None);
        }
        let pin = jose::header(&token["jwe"])?["clevis"]["pin"].clone();
        if pin != "tang" {
            return Ok(None);
        }
        Binding::of(token["jwe"].clone()).map(Some)
    }

    /// The binding in an encrypted secret of Clevis.
    fn of(encrypted: Value) -> Result<Binding, Error> {
        let header = jose::header(&encrypted)?;
        let tang = &header["clevis"]["tang"];
        let url = tang["url"].as_str().ok_or(Error::Malformed("no address of a key server"))?;
        let name = header["kid"].as_str().ok_or(Error::Malformed("no name of a key"))?;
        let keys = read_set(&tang["adv"])?;
        let server = keys
            .iter()
            .find(|key| key.purpose == Use::Exchange && key.is_named(name))
            .ok_or(Error::Malformed("the server's key is not among those it had"))?
            .public;
        let client = jose::read_point(&header["epk"])?;
        let trusted = keys.into_iter().filter(|key| key.purpose == Use::Signing).collect();
        Ok(Binding {
            url: url.to_owned(),
            name: name.to_owned(),
            encrypted,
            client,
            server,
            trusted,
        })
    }

    /// The token for a header, whose secret opens `keyslot`.
    pub fn token(&self, keyslot: u32) -> Value {
        json!({ "type": "clevis", "keyslots": [keyslot.to_string()], "jwe": self.encrypted })
    }

    /// The server's signing keys at the time.
    pub fn trusted(&self) -> &[Jwk] {
        &self.trusted
    }

    /// Has the secret again: `ask` sends the request to the server at
    /// [`Binding::url`] and gives what it answered.
    ///
    /// # Errors
    ///
    /// What `ask` fails with, or [`Error::Locked`] or [`Error::Malformed`]
    /// for an answer that does not help.
    pub fn recover(
        &self,
        ask: impl FnOnce(&Request) -> Result<Vec<u8>, Error>,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let recovery = Recovery::new(&self.client, &self.server)?;
        let mut point = jose::write_point(recovery.request());
        point["alg"] = "ECMR".into();
        point["key_ops"] = json!(["deriveKey"]);
        let answer = ask(&Request {
            method: "POST".into(),
            path: format!("/rec/{}", self.name),
            body: point.to_string().into_bytes(),
        })?;
        let answer: Value =
            serde_json::from_slice(&answer).map_err(|_| Error::Malformed("its answer"))?;
        let shared = recovery.finish(&jose::read_point(&answer)?)?;
        jose::decrypt(&self.encrypted, &shared)
    }

    /// Whether the server has newer keys than the one this is bound to:
    /// `None` if it still advertises that one. The newer ones are signed
    /// with a key that was the server's when this was bound, so that nobody
    /// has to compare them again.
    ///
    /// # Errors
    ///
    /// What `ask` fails with, or [`Error::Unsigned`] if no key it had then
    /// signed them.
    pub fn newer(
        &self,
        mut ask: impl FnMut(&Request) -> Result<Vec<u8>, Error>,
    ) -> Result<Option<Advertisement>, Error> {
        let mut last = Error::Unsigned;
        for key in &self.trusted {
            let answer = match ask(&Advertisement::request(Some(&key.thumbprint()))) {
                Ok(answer) => answer,
                // It may have forgotten this one and hold another.
                Err(why @ Error::Status(_)) => {
                    last = why;
                    continue;
                }
                Err(why) => return Err(why),
            };
            let now = Advertisement::read(&answer)?;
            if !now.is_by(key) {
                return Err(Error::Unsigned);
            }
            let same = now.keys.iter().any(|key| key.public == self.server);
            return Ok((!same).then_some(now));
        }
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Keys, answer};

    /// The server of `keys`, asked without a network.
    fn asked(keys: &Keys) -> impl FnMut(&Request) -> Result<Vec<u8>, Error> + '_ {
        |request| match answer(keys, request) {
            reply if reply.status == 200 => Ok(reply.body),
            reply => Err(Error::Status(reply.status)),
        }
    }

    fn server(name: &str) -> (Keys, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("key-client-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut keys = Keys::open(&folder).unwrap();
        keys.make().unwrap();
        (keys, folder)
    }

    fn advertised(keys: &Keys) -> Advertisement {
        Advertisement::read(&asked(keys)(&Advertisement::request(None)).unwrap()).unwrap()
    }

    #[test]
    fn a_bound_secret_opens_while_the_server_answers() {
        let (mut keys, folder) = server("bound");
        let binding = advertised(&keys).bind("http://10.0.0.5:7500", b"a secret").unwrap();
        let binding = Binding::read(&binding.token(3)).unwrap().unwrap();
        assert_eq!(binding.url, "http://10.0.0.5:7500");
        assert_eq!(binding.recover(asked(&keys)).unwrap()[..], b"a secret"[..]);

        // After a rotation the old key answers, and the new ones are trusted
        // through it.
        assert!(binding.newer(asked(&keys)).unwrap().is_none());
        let old = advertised(&keys).thumbprints();
        keys.rotate().unwrap();
        assert_eq!(binding.recover(asked(&keys)).unwrap()[..], b"a secret"[..]);
        let newer = binding.newer(asked(&keys)).unwrap().unwrap();
        assert!(!newer.has(&old[0]) && newer.thumbprints() == advertised(&keys).thumbprints());
        let again = newer.bind(&binding.url, b"a secret").unwrap();

        // Forgotten, the old key answers no more, and the new one does.
        let gone: Vec<String> = keys
            .all()
            .iter()
            .filter(|held| !held.is_advertised)
            .map(|held| held.key.thumbprint())
            .collect();
        for name in gone {
            assert!(keys.forget(&name).unwrap());
        }
        assert_eq!(binding.recover(asked(&keys)).unwrap_err(), Error::Status(404));
        assert!(binding.newer(asked(&keys)).is_err());
        assert_eq!(again.recover(asked(&keys)).unwrap()[..], b"a secret"[..]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn another_server_neither_opens_it_nor_passes_for_the_first() {
        let (keys, folder) = server("first");
        let (other, others) = server("other");
        let binding = advertised(&keys).bind("http://a", b"a secret").unwrap();
        assert_eq!(binding.recover(asked(&other)).unwrap_err(), Error::Status(404));
        // It answers for the other's key with its own.
        let wrong = |request: &Request| {
            let own = other.advertised(Use::Exchange).next().unwrap().thumbprint();
            asked(&other)(&Request { path: format!("/rec/{own}"), ..request.clone() })
        };
        assert_eq!(binding.recover(wrong).unwrap_err(), Error::Locked);
        // It answers with its own advertisement, well signed by itself.
        let posing = |_: &Request| asked(&other)(&Advertisement::request(None));
        assert_eq!(binding.newer(posing).err(), Some(Error::Unsigned));
        for folder in [folder, others] {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn an_advertisement_with_a_key_that_did_not_sign_it_is_refused() {
        let (keys, folder) = server("unsigned");
        let (other, others) = server("unsigned-other");
        let signer = keys.advertised(Use::Signing).next().unwrap();
        let exchange = keys.advertised(Use::Exchange).next().unwrap();
        let added = other.advertised(Use::Signing).next().unwrap();
        let set = |all: &[&Jwk]| {
            let all: Vec<Value> = all.iter().map(|key| key.write()).collect();
            jose::sign(json!({ "keys": all }).to_string().as_bytes(), &[signer]).to_string()
        };
        assert!(Advertisement::read(set(&[signer, exchange]).as_bytes()).is_ok());
        let read = |text: String| Advertisement::read(text.as_bytes()).err();
        assert_eq!(read(set(&[signer, exchange, added])), Some(Error::Unsigned));
        assert_eq!(read(set(&[exchange])), Some(Error::Unsigned));
        assert!(matches!(read(set(&[signer])), Some(Error::Malformed(_))));
        for folder in [folder, others] {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn other_tokens_are_none_of_a_key_server() {
        assert!(Binding::read(&json!({ "type": "systemd-tpm2" })).unwrap().is_none());
        let other = jose::encode(br#"{"alg":"ECDH-ES","enc":"A256GCM","clevis":{"pin":"sss"}}"#);
        let token = json!({ "type": "clevis", "jwe": { "protected": other } });
        assert!(Binding::read(&token).unwrap().is_none());
        assert!(Binding::read(&json!({ "type": "clevis" })).is_err());
    }
}
