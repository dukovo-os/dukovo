// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said on keysd's socket (ADR 0989).
//!
//! A request is one line of words with a space between: its name, then its
//! fields. Names of devices and numbers stand as they are; whatever else a
//! field holds, text too, is base64url without padding, or `-` if it is
//! empty. The answer is lines as well: any number of `insert` and `touch`,
//! which say what a person is waited for; the request's own lines; and last
//! `ok` with its fields, or `no`, a word for why, and a sentence for people.
//! One connection takes one request after another.

use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

/// Where keysd answers.
pub const SOCKET: &str = "/system/live/keysd/socket";

/// The longest line, either way: a certificate and a key's list of
/// credentials are far shorter.
pub const LINE_MAX: usize = 64 * 1024;

/// A card's key as requests name it: the SHA-256 of its public half, a DER
/// SubjectPublicKeyInfo.
pub type KeyId = [u8; 32];

/// How the person is checked by a security key.
#[derive(Clone, PartialEq, Eq)]
pub enum Person {
    /// By the key's PIN.
    Pin(Zeroizing<String>),
    /// By the fingerprint reader that the key has.
    Finger,
}

/// A request.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// What is plugged in: [`Line::Fido`] and [`Line::Card`] for each.
    List,
    /// A new credential on the one security key that is plugged in, or is
    /// within the time a person takes: [`Done::Made`]. Root's to ask.
    Make {
        /// The relying party.
        rp: String,
        /// The account's handle, at most 64 bytes, and its name.
        user: (Vec<u8>, String),
        /// The hash of the challenge.
        hash: [u8; 32],
        /// How the person is checked.
        person: Person,
        /// Credentials of which the key must hold none.
        exclude: Vec<Vec<u8>>,
    },
    /// A proof by whichever plugged-in security key knows one of `allow`:
    /// [`Done::Asserted`]. Root's to ask.
    Assert {
        /// The relying party.
        rp: String,
        /// The hash of the challenge.
        hash: [u8; 32],
        /// How the person is checked.
        person: Person,
        /// What a secret is to be derived from.
        salt: Option<[u8; 32]>,
        /// The credentials.
        allow: Vec<Vec<u8>>,
    },
    /// A signature of `message` by the card's key `key`, after the card took
    /// `pin` for it, whether or not it is unlocked: [`Done::Signed`].
    /// Root's to ask. An RSA or ECDSA key signs the message's SHA-256.
    Prove {
        /// The key.
        key: KeyId,
        /// What is signed.
        message: Vec<u8>,
        /// The card's PIN.
        pin: Zeroizing<String>,
    },
    /// The keys of the cards: a [`Line::Key`] for each.
    CardKeys,
    /// Has the card in the reader take its keys' work from this person until
    /// it is taken out, locked, or the person is gone.
    Unlock {
        /// The card's PIN.
        pin: Zeroizing<String>,
    },
    /// Ends that.
    Lock,
    /// What the unlocked card's `key` makes of `input`, which is what its kind
    /// takes: a padded block, a digest, or a message: [`Done::Signed`].
    Sign {
        /// The key.
        key: KeyId,
        /// What is signed.
        input: Vec<u8>,
        /// The PIN again, for a key that wants it before each signature.
        pin: Option<Zeroizing<String>>,
    },
    /// What the unlocked card's `key` decrypts `input` to, or agrees on with
    /// the point `input`: [`Done::Decrypted`].
    Decrypt {
        /// The key.
        key: KeyId,
        /// The encrypted block or the point.
        input: Vec<u8>,
        /// As in [`Request::Sign`].
        pin: Option<Zeroizing<String>>,
    },
    /// Sets the first PIN of the security key `name`.
    SetPin {
        /// The device, as [`Request::List`] names it.
        name: String,
        /// Its PIN from now on.
        new: Zeroizing<String>,
    },
    /// Changes the PIN of the security key or card `name`.
    ChangePin {
        /// The device, as [`Request::List`] names it.
        name: String,
        /// Its PIN until now.
        old: Zeroizing<String>,
        /// Its PIN from now on.
        new: Zeroizing<String>,
    },
}

/// The state of a security key's PIN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinState {
    /// It has one.
    Set,
    /// It takes one and has none yet.
    Unset,
    /// It takes none, as it is too old.
    Never,
    /// Too many were wrong: the key must be reset.
    Blocked,
}

/// The state of a card reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    /// No card is in it.
    Empty,
    /// A card is in it that is no PIV card, or does not answer.
    Unknown,
    /// A PIV card.
    Locked,
    /// A PIV card that works for whoever asks.
    Mine,
}

/// A line of an answer before its last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Nothing that could answer is plugged in: the person is to do so.
    Insert,
    /// The security key waits to be touched.
    Touch,
    /// A security key.
    Fido {
        /// The device's name.
        name: String,
        /// Its PIN.
        pin: PinState,
        /// Whether it has a fingerprint reader that knows a finger.
        finger: bool,
    },
    /// A card reader.
    Card {
        /// The device's name.
        name: String,
        /// What is in it.
        state: CardState,
    },
    /// A key on a card.
    Key {
        /// The reader's name.
        reader: String,
        /// The key's slot, as `9a`.
        slot: String,
        /// Its kind, as `p256` or `rsa2048`.
        algorithm: String,
        /// Its public half, a DER SubjectPublicKeyInfo.
        public: Vec<u8>,
        /// Its certificate, if it has one.
        certificate: Option<Vec<u8>>,
    },
}

/// What a request that was done gives.
#[derive(Clone, PartialEq, Eq)]
pub enum Done {
    /// Nothing but that it was done.
    Nothing,
    /// A new credential.
    Made {
        /// The authenticator data, with the public key.
        auth_data: Vec<u8>,
        /// The credential's ID.
        credential: Vec<u8>,
        /// Whether the key derives secrets with it.
        secrets: bool,
    },
    /// A security key's proof.
    Asserted {
        /// The credential that signed.
        credential: Vec<u8>,
        /// The authenticator data.
        auth_data: Vec<u8>,
        /// The signature of that and the challenge's hash.
        signature: Vec<u8>,
        /// The derived secret, if a salt was given.
        secret: Option<Zeroizing<Vec<u8>>>,
    },
    /// A card's signature.
    Signed(Vec<u8>),
    /// What a card decrypted or agreed on.
    Decrypted(Zeroizing<Vec<u8>>),
}

/// Why a request was not done, for a program to act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The PIN was wrong.
    PinWrong,
    /// The PIN was wrong too often.
    PinBlocked,
    /// The security key has no PIN yet.
    PinUnset,
    /// The card must be unlocked first, or the key wants its PIN again.
    PinNeeded,
    /// Nothing plugged in has what was asked for.
    Absent,
    /// The person did not touch the key or plug it in in time.
    Timeout,
    /// Whoever asks may not.
    Refused,
    /// It is registered already.
    Registered,
    /// Somebody else's request goes on.
    Busy,
    /// Anything else.
    Failed,
}

/// The words of a small set, each with what it says.
macro_rules! words {
    ($what:ty { $($variant:ident = $word:literal),* $(,)? }) => {
        impl $what {
            /// The word for it on the socket.
            #[must_use]
            pub fn word(self) -> &'static str {
                match self { $(Self::$variant => $word),* }
            }
        }
        impl FromStr for $what {
            type Err = Malformed;
            fn from_str(word: &str) -> Result<Self, Malformed> {
                match word { $($word => Ok(Self::$variant),)* _ => Err(Malformed) }
            }
        }
    };
}

words!(PinState { Set = "set", Unset = "unset", Never = "never", Blocked = "blocked" });
words!(CardState { Empty = "empty", Unknown = "unknown", Locked = "locked", Mine = "mine" });
words!(Why {
    PinWrong = "pin-wrong",
    PinBlocked = "pin-blocked",
    PinUnset = "pin-unset",
    PinNeeded = "pin-needed",
    Absent = "absent",
    Timeout = "timeout",
    Refused = "refused",
    Registered = "registered",
    Busy = "busy",
    Failed = "failed",
});

/// A request that was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct No {
    /// Why.
    pub why: Why,
    /// The same for people: what happened and what to do.
    pub words: String,
}

impl No {
    /// A refusal for `why`, which `words` says. They stay on one line.
    #[must_use]
    pub fn new(why: Why, words: impl fmt::Display) -> No {
        let words = words.to_string().replace(|c: char| c.is_control(), " ");
        No { why, words }
    }
}

/// A line of an answer.
pub enum Reply {
    /// One before the last.
    Line(Line),
    /// The last: done, with the fields that [`Done::parse`] reads for the
    /// request it answers.
    Ok(Zeroizing<String>),
    /// The last: not done.
    No(No),
}

/// What is no request, or no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a line that keysd's protocol does not have")
    }
}

impl std::error::Error for Malformed {}

/// A line being written. It may hold a PIN or a secret.
struct Writer(Zeroizing<String>);

impl Writer {
    fn new(name: &str) -> Writer {
        // Room enough that a PIN is not left behind in a smaller one.
        let mut line = Zeroizing::new(String::with_capacity(1024));
        line.push_str(name);
        Writer(line)
    }

    /// Adds `word` as it is.
    fn word(mut self, word: &str) -> Writer {
        debug_assert!(!word.is_empty() && !word.contains(|c: char| c == ' ' || c.is_control()));
        self.0.push(' ');
        self.0.push_str(word);
        self
    }

    fn bytes(self, bytes: &[u8]) -> Writer {
        if bytes.is_empty() {
            return self.word("-");
        }
        self.word(&Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes)))
    }

    fn yes(self, yes: bool) -> Writer {
        self.word(if yes { "yes" } else { "no" })
    }

    /// Adds as many fields as there are `items`, which end the line.
    fn all(self, items: &[Vec<u8>]) -> Writer {
        items.iter().fold(self, |line, item| line.bytes(item))
    }

    fn done(mut self) -> Zeroizing<String> {
        self.0.push('\n');
        self.0
    }
}

/// The fields of a line.
struct Fields<'a>(std::str::Split<'a, char>);

impl<'a> Fields<'a> {
    /// The first word of `line`, and the rest.
    fn of(line: &'a str) -> Result<(&'a str, Fields<'a>), Malformed> {
        let mut words = line.strip_suffix('\n').unwrap_or(line).split(' ');
        let name = words.next().ok_or(Malformed)?;
        Ok((name, Fields(words)))
    }

    fn word(&mut self) -> Result<&'a str, Malformed> {
        self.0.next().filter(|word| !word.is_empty()).ok_or(Malformed)
    }

    fn bytes(&mut self) -> Result<Zeroizing<Vec<u8>>, Malformed> {
        decode(self.word()?)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Malformed> {
        self.bytes()?.as_slice().try_into().map_err(|_| Malformed)
    }

    fn text(&mut self) -> Result<Zeroizing<String>, Malformed> {
        let bytes = self.bytes()?;
        Ok(Zeroizing::new(std::str::from_utf8(&bytes).map_err(|_| Malformed)?.to_owned()))
    }

    fn yes(&mut self) -> Result<bool, Malformed> {
        match self.word()? {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err(Malformed),
        }
    }

    /// Every field that is left.
    fn all(self) -> Result<Vec<Vec<u8>>, Malformed> {
        self.0.map(|word| Ok(decode(word)?.to_vec())).collect()
    }

    /// `value`, if there was nothing after it.
    fn end<T>(mut self, value: T) -> Result<T, Malformed> {
        if self.0.next().is_some() { Err(Malformed) } else { Ok(value) }
    }
}

fn decode(word: &str) -> Result<Zeroizing<Vec<u8>>, Malformed> {
    match word {
        "" => Err(Malformed),
        "-" => Ok(Zeroizing::default()),
        word => URL_SAFE_NO_PAD.decode(word).map(Zeroizing::new).map_err(|_| Malformed),
    }
}

/// An empty field for none.
fn optional(pin: Option<&Zeroizing<String>>) -> &[u8] {
    pin.map_or(&[], |pin| pin.as_bytes())
}

fn some_text(text: Zeroizing<String>) -> Option<Zeroizing<String>> {
    (!text.is_empty()).then_some(text)
}

impl Person {
    fn bytes(&self) -> &[u8] {
        match self {
            Person::Pin(pin) => pin.as_bytes(),
            Person::Finger => &[],
        }
    }

    fn of(pin: Zeroizing<String>) -> Person {
        some_text(pin).map_or(Person::Finger, Person::Pin)
    }
}

impl Request {
    /// The request as its line.
    #[must_use]
    pub fn line(&self) -> Zeroizing<String> {
        let line = match self {
            Request::List => Writer::new("list"),
            Request::Make { rp, user, hash, person, exclude } => Writer::new("make")
                .bytes(rp.as_bytes())
                .bytes(&user.0)
                .bytes(user.1.as_bytes())
                .bytes(hash)
                .bytes(person.bytes())
                .all(exclude),
            Request::Assert { rp, hash, person, salt, allow } => Writer::new("assert")
                .bytes(rp.as_bytes())
                .bytes(hash)
                .bytes(person.bytes())
                .bytes(salt.as_ref().map_or(&[], |salt| &salt[..]))
                .all(allow),
            Request::Prove { key, message, pin } => {
                Writer::new("prove").bytes(key).bytes(message).bytes(pin.as_bytes())
            }
            Request::CardKeys => Writer::new("card-keys"),
            Request::Unlock { pin } => Writer::new("unlock").bytes(pin.as_bytes()),
            Request::Lock => Writer::new("lock"),
            Request::Sign { key, input, pin } => {
                Writer::new("sign").bytes(key).bytes(input).bytes(optional(pin.as_ref()))
            }
            Request::Decrypt { key, input, pin } => {
                Writer::new("decrypt").bytes(key).bytes(input).bytes(optional(pin.as_ref()))
            }
            Request::SetPin { name, new } => {
                Writer::new("set-pin").bytes(name.as_bytes()).bytes(new.as_bytes())
            }
            Request::ChangePin { name, old, new } => Writer::new("change-pin")
                .bytes(name.as_bytes())
                .bytes(old.as_bytes())
                .bytes(new.as_bytes()),
        };
        line.done()
    }

    /// Reads a request's line.
    ///
    /// # Errors
    ///
    /// [`Malformed`].
    pub fn parse(line: &str) -> Result<Request, Malformed> {
        let (name, mut fields) = Fields::of(line)?;
        let request = match name {
            "list" => Request::List,
            "make" => {
                let rp = fields.text()?.to_string();
                let user = (fields.bytes()?.to_vec(), fields.text()?.to_string());
                let (hash, person) = (fields.array()?, Person::of(fields.text()?));
                return Ok(Request::Make { rp, user, hash, person, exclude: fields.all()? });
            }
            "assert" => {
                let (rp, hash) = (fields.text()?.to_string(), fields.array()?);
                let person = Person::of(fields.text()?);
                let salt = match fields.bytes()?.as_slice() {
                    [] => None,
                    salt => Some(salt.try_into().map_err(|_| Malformed)?),
                };
                return Ok(Request::Assert { rp, hash, person, salt, allow: fields.all()? });
            }
            "prove" => Request::Prove {
                key: fields.array()?,
                message: fields.bytes()?.to_vec(),
                pin: fields.text()?,
            },
            "card-keys" => Request::CardKeys,
            "unlock" => Request::Unlock { pin: fields.text()? },
            "lock" => Request::Lock,
            "sign" => Request::Sign {
                key: fields.array()?,
                input: fields.bytes()?.to_vec(),
                pin: some_text(fields.text()?),
            },
            "decrypt" => Request::Decrypt {
                key: fields.array()?,
                input: fields.bytes()?.to_vec(),
                pin: some_text(fields.text()?),
            },
            "set-pin" => Request::SetPin { name: fields.text()?.to_string(), new: fields.text()? },
            "change-pin" => Request::ChangePin {
                name: fields.text()?.to_string(),
                old: fields.text()?,
                new: fields.text()?,
            },
            _ => return Err(Malformed),
        };
        fields.end(request)
    }
}

impl Line {
    /// The line as it is sent.
    #[must_use]
    pub fn line(&self) -> Zeroizing<String> {
        let line = match self {
            Line::Insert => Writer::new("insert"),
            Line::Touch => Writer::new("touch"),
            Line::Fido { name, pin, finger } => {
                Writer::new("fido").word(name).word(pin.word()).yes(*finger)
            }
            Line::Card { name, state } => Writer::new("card").word(name).word(state.word()),
            Line::Key { reader, slot, algorithm, public, certificate } => Writer::new("key")
                .word(reader)
                .word(slot)
                .word(algorithm)
                .bytes(public)
                .bytes(certificate.as_deref().unwrap_or_default()),
        };
        line.done()
    }

    fn parse(name: &str, mut fields: Fields<'_>) -> Result<Line, Malformed> {
        let line = match name {
            "insert" => Line::Insert,
            "touch" => Line::Touch,
            "fido" => Line::Fido {
                name: fields.word()?.into(),
                pin: fields.word()?.parse()?,
                finger: fields.yes()?,
            },
            "card" => Line::Card { name: fields.word()?.into(), state: fields.word()?.parse()? },
            "key" => Line::Key {
                reader: fields.word()?.into(),
                slot: fields.word()?.into(),
                algorithm: fields.word()?.into(),
                public: fields.bytes()?.to_vec(),
                certificate: Some(fields.bytes()?.to_vec()).filter(|bytes| !bytes.is_empty()),
            },
            _ => return Err(Malformed),
        };
        fields.end(line)
    }
}

impl Done {
    /// The last line of the answer to a request that was done.
    #[must_use]
    pub fn line(&self) -> Zeroizing<String> {
        let line = Writer::new("ok");
        let line = match self {
            Done::Nothing => line,
            Done::Made { auth_data, credential, secrets } => {
                line.bytes(auth_data).bytes(credential).yes(*secrets)
            }
            Done::Asserted { credential, auth_data, signature, secret } => line
                .bytes(credential)
                .bytes(auth_data)
                .bytes(signature)
                .bytes(secret.as_ref().map_or(&[], |secret| secret.as_slice())),
            Done::Signed(signature) => line.bytes(signature),
            Done::Decrypted(plain) => line.bytes(plain),
        };
        line.done()
    }

    /// Reads the last line, `ok`, of the answer to `request`.
    ///
    /// # Errors
    ///
    /// [`Malformed`].
    pub fn parse(request: &Request, ok: &str) -> Result<Done, Malformed> {
        let (_, mut fields) = Fields::of(ok)?;
        let done = match request {
            Request::Make { .. } => Done::Made {
                auth_data: fields.bytes()?.to_vec(),
                credential: fields.bytes()?.to_vec(),
                secrets: fields.yes()?,
            },
            Request::Assert { .. } => Done::Asserted {
                credential: fields.bytes()?.to_vec(),
                auth_data: fields.bytes()?.to_vec(),
                signature: fields.bytes()?.to_vec(),
                secret: Some(fields.bytes()?).filter(|secret| !secret.is_empty()),
            },
            Request::Prove { .. } | Request::Sign { .. } => Done::Signed(fields.bytes()?.to_vec()),
            Request::Decrypt { .. } => Done::Decrypted(fields.bytes()?),
            _ => Done::Nothing,
        };
        fields.end(done)
    }
}

impl No {
    /// The line that says so.
    #[must_use]
    pub fn line(&self) -> String {
        format!("no {} {}\n", self.why.word(), self.words)
    }
}

impl Reply {
    /// Reads a line of an answer.
    ///
    /// # Errors
    ///
    /// [`Malformed`].
    pub fn parse(line: &str) -> Result<Reply, Malformed> {
        let (name, fields) = Fields::of(line)?;
        match name {
            "ok" => Ok(Reply::Ok(Zeroizing::new(line.to_owned()))),
            "no" => {
                let line = line.strip_suffix('\n').unwrap_or(line);
                let (why, words) =
                    line.strip_prefix("no ").and_then(|no| no.split_once(' ')).ok_or(Malformed)?;
                Ok(Reply::No(No { why: why.parse()?, words: words.into() }))
            }
            name => Line::parse(name, fields).map(Reply::Line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Zeroizing<String> {
        Zeroizing::new(text.into())
    }

    #[test]
    fn requests_come_back_as_they_were() {
        let (key, pin) = ([8; 32], text("12 34ä"));
        let requests = [
            Request::List,
            Request::Make {
                rp: "a b".into(),
                user: (vec![0, 255], "Ana María".into()),
                hash: [1; 32],
                person: Person::Pin(pin.clone()),
                exclude: vec![vec![3; 40], vec![4]],
            },
            Request::Assert {
                rp: "x".into(),
                hash: [2; 32],
                person: Person::Finger,
                salt: Some([9; 32]),
                allow: Vec::new(),
            },
            Request::Prove { key, message: vec![5; 99], pin: pin.clone() },
            Request::CardKeys,
            Request::Unlock { pin: pin.clone() },
            Request::Lock,
            Request::Sign { key, input: vec![1], pin: None },
            Request::Decrypt { key, input: vec![2; 256], pin: Some(pin.clone()) },
            Request::SetPin { name: "fido0".into(), new: pin.clone() },
            Request::ChangePin { name: "card1".into(), old: pin.clone(), new: pin },
        ];
        for request in requests {
            let line = request.line();
            assert_eq!(line.matches('\n').count(), 1);
            assert!(Request::parse(&line) == Ok(request), "{}", line.as_str());
        }
    }

    #[test]
    fn what_is_no_request_is_refused() {
        for line in [
            "",
            "\n",
            "open\n",
            "list all\n",
            "lock \n",
            "unlock\n",
            "unlock !!\n",
            "sign AAAA AAAA -\n",
        ] {
            assert!(Request::parse(line) == Err(Malformed), "{line:?}");
        }
    }

    #[test]
    fn answers_come_back_as_they_were() {
        let lines = [
            Line::Insert,
            Line::Touch,
            Line::Fido { name: "fido3".into(), pin: PinState::Unset, finger: true },
            Line::Card { name: "card0".into(), state: CardState::Mine },
            Line::Key {
                reader: "card0".into(),
                slot: "9a".into(),
                algorithm: "p256".into(),
                public: vec![48; 91],
                certificate: None,
            },
        ];
        for line in lines {
            assert!(matches!(Reply::parse(&line.line()), Ok(Reply::Line(read)) if read == line));
        }
        let no = No::new(Why::PinWrong, "Wrong PIN.\nTwo tries are left.");
        assert_eq!(no.line(), "no pin-wrong Wrong PIN. Two tries are left.\n");
        assert!(matches!(Reply::parse(&no.line()), Ok(Reply::No(read)) if read == no));
        let request = Request::Assert {
            rp: "x".into(),
            hash: [2; 32],
            person: Person::Finger,
            salt: None,
            allow: vec![vec![1]],
        };
        let done = Done::Asserted {
            credential: vec![1],
            auth_data: vec![2; 37],
            signature: vec![3; 70],
            secret: None,
        };
        assert!(Done::parse(&request, &done.line()) == Ok(done));
        assert!(Done::parse(&request, "ok AA\n").is_err());
        assert!(Done::parse(&Request::Lock, "ok AA\n").is_err());
    }
}
