// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CTAP2 (CTAP 2.1, 6): what a key is asked over its [`Channel`], which is
//! what it can do, to make a credential, to prove one, and about its PIN.
//!
//! Every credential is made and proven with the person checked, by the key's
//! PIN or by its own fingerprint reader. Only the question whether a key
//! knows a credential goes without ([`Key::knows`]), and it proves nothing.
//! What a key answers is read here only far enough to be passed on: whether
//! a signature is right is for whoever kept the public key.

use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::Error;
use crate::authdata::{AuthData, ID_MAX, USER_PRESENT, USER_VERIFIED};
use crate::cbor::{self, Item};
use crate::hid::{CBOR, Channel, MESSAGE_MAX, PROMPT, Reports, Waiting};
use crate::pin::{LONGEST, Point, Protocol, SHORTEST, Shared, Token};

const MAKE_CREDENTIAL: u8 = 0x01;
const GET_ASSERTION: u8 = 0x02;
const GET_INFO: u8 = 0x04;
const CLIENT_PIN: u8 = 0x06;

/// authenticatorClientPIN's subcommands.
const GET_RETRIES: i64 = 0x01;
const GET_KEY_AGREEMENT: i64 = 0x02;
const SET_PIN: i64 = 0x03;
const CHANGE_PIN: i64 = 0x04;
const GET_PIN_TOKEN: i64 = 0x05;
const GET_UV_TOKEN: i64 = 0x06;
const GET_PIN_TOKEN_WITH_PERMISSIONS: i64 = 0x09;

/// What a token may be used for (6.5.5.7).
const MAY_MAKE: i64 = 0x01;
const MAY_ASSERT: i64 = 0x02;

/// The algorithms a credential may have, by their COSE numbers, the one
/// wanted most first: ES256 and EdDSA.
const ALGORITHMS: [i64; 2] = [-7, -8];

/// How long a person has to touch the key, or to lay a finger on it.
const TOUCH: Duration = Duration::from_secs(30);

/// The size of message that every key takes.
const MESSAGE_LEAST: usize = 1024;

/// What a request takes besides its list of credentials, with room to spare.
const REQUEST_REST: usize = 512;

const NO_CREDENTIALS: u8 = 0x2e;

/// What a key says of itself.
#[derive(Clone, Debug, Default)]
pub struct Info {
    /// The versions of CTAP it speaks, such as `FIDO_2_1`.
    pub versions: Vec<String>,
    /// The extensions it has.
    pub extensions: Vec<String>,
    /// Which model it is.
    pub aaguid: [u8; 16],
    /// Whether it keeps credentials of its own.
    pub rk: bool,
    /// Whether it can tell that somebody is there.
    pub up: bool,
    /// Its fingerprint reader: none, one without a finger yet, or one ready.
    pub uv: Option<bool>,
    /// Its PIN: it takes none, none is set, or one is.
    pub client_pin: Option<bool>,
    /// Whether it gives tokens that are good for one thing only.
    pub pin_uv_auth_token: bool,
    /// The PIN/UV auth protocols it speaks.
    pub protocols: Vec<u64>,
    /// The longest message it takes.
    pub max_message: usize,
    /// The most credentials a list to it may hold.
    pub max_list: usize,
    /// The longest credential ID it takes, if it says.
    pub max_id: Option<usize>,
    /// The fewest characters its PIN may have.
    pub min_pin: usize,
    /// Whether the PIN must be changed before it is used again.
    pub force_pin_change: bool,
}

impl Info {
    fn parse(body: &[u8]) -> Result<Info, Error> {
        let map = map(body)?;
        let texts = |number| -> Vec<String> {
            let Some(Item::Array(items)) = field(&map, number) else { return Vec::new() };
            let texts = items.iter().filter_map(|item| match item {
                Item::Text(text) => Some((*text).to_owned()),
                _ => None,
            });
            texts.collect()
        };
        let number = |number| match field(&map, number) {
            Some(Item::Unsigned(n)) => usize::try_from(*n).ok(),
            _ => None,
        };
        let option = |name| match field(&map, 4) {
            Some(Item::Map(options)) => match named(options, name) {
                Some(Item::Bool(value)) => Some(*value),
                _ => None,
            },
            _ => None,
        };
        let mut aaguid = [0; 16];
        match field(&map, 3) {
            Some(Item::Bytes(model)) if model.len() == aaguid.len() => {
                aaguid.copy_from_slice(model);
            }
            _ => return Err(Error::Answer),
        }
        Ok(Info {
            versions: texts(1),
            extensions: texts(2),
            aaguid,
            rk: option("rk") == Some(true),
            // The one option that is so unless the key says otherwise.
            up: option("up") != Some(false),
            uv: option("uv"),
            client_pin: option("clientPin"),
            pin_uv_auth_token: option("pinUvAuthToken") == Some(true),
            protocols: unsigned(field(&map, 6)),
            max_message: number(5).unwrap_or(MESSAGE_LEAST).min(MESSAGE_MAX),
            max_list: number(7).unwrap_or(1).max(1),
            max_id: number(8),
            min_pin: number(0x0d).unwrap_or(SHORTEST).max(SHORTEST),
            force_pin_change: matches!(field(&map, 0x0c), Some(Item::Bool(true))),
        })
    }

    fn has(&self, extension: &str) -> bool {
        self.extensions.iter().any(|have| have == extension)
    }
}

/// The unsigned integers of the array `item`.
fn unsigned(item: Option<&Item<'_>>) -> Vec<u64> {
    let Some(Item::Array(items)) = item else { return Vec::new() };
    let numbers = items.iter().filter_map(|item| match item {
        Item::Unsigned(n) => Some(*n),
        _ => None,
    });
    numbers.collect()
}

/// A credential to make.
#[derive(Clone, Copy, Debug)]
pub struct Make<'a> {
    /// The relying party it is for.
    pub rp: &'a str,
    /// The hash of the caller's challenge, which the key signs.
    pub client_hash: &'a [u8; 32],
    /// The account's handle, at most 64 bytes.
    pub user_id: &'a [u8],
    /// The account's name.
    pub user_name: &'a str,
    /// Credentials of which the key must hold none: a key is registered once.
    pub exclude: &'a [Vec<u8>],
    /// Without a PIN, whether the key's fingerprint reader is to be used.
    pub uv: bool,
}

/// A new credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// The authenticator data, which holds the public key.
    pub auth_data: Vec<u8>,
    /// The credential's ID.
    pub credential: Vec<u8>,
    /// Whether the key can derive secrets with it.
    pub hmac_secret: bool,
}

/// A proof to give.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    /// The relying party the credential is for.
    pub rp: &'a str,
    /// The hash of the caller's challenge, which the key signs.
    pub client_hash: &'a [u8; 32],
    /// The credentials of which one is wanted.
    pub allow: &'a [Vec<u8>],
    /// What a secret is to be derived from (`hmac-secret`).
    pub salt: Option<&'a [u8; 32]>,
    /// Without a PIN, whether the key's fingerprint reader is to be used.
    pub uv: bool,
}

/// A proof.
pub struct Asserted {
    /// The credential that signed.
    pub credential: Vec<u8>,
    /// The authenticator data, which is signed with the challenge's hash.
    pub auth_data: Vec<u8>,
    /// The signature.
    pub signature: Vec<u8>,
    /// The secret that the salt gave, 32 bytes, if one was asked for.
    pub secret: Option<Zeroizing<Vec<u8>>>,
}

/// Leaves the secret out.
impl std::fmt::Debug for Asserted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asserted")
            .field("credential", &self.credential)
            .field("auth_data", &self.auth_data)
            .field("signature", &self.signature)
            .finish_non_exhaustive()
    }
}

/// How the person is checked in one request.
enum Check {
    /// A token proves it.
    Token(Token),
    /// The key's reader does, as the request is carried out.
    Reader,
}

impl Check {
    fn token(&self) -> Option<&Token> {
        match self {
            Check::Token(token) => Some(token),
            Check::Reader => None,
        }
    }
}

/// A security key that is open.
#[derive(Debug)]
pub struct Key<R> {
    channel: Channel<R>,
    info: Info,
}

impl<R: Reports> Key<R> {
    /// Opens the key behind `reports`, and asks what it is.
    ///
    /// # Errors
    ///
    /// As [`Channel::open`] and any command.
    pub fn open(reports: R) -> Result<Key<R>, Error> {
        let channel = Channel::open(reports)?;
        let mut key = Key { channel, info: Info::default() };
        key.refresh()?;
        Ok(key)
    }

    /// What the key said of itself, as of the last change of its PIN.
    #[must_use]
    pub fn info(&self) -> &Info {
        &self.info
    }

    fn refresh(&mut self) -> Result<(), Error> {
        let body = self.call(GET_INFO, None, PROMPT, &mut |_| {})?;
        self.info = Info::parse(&body)?;
        Ok(())
    }

    /// Carries out `command`, and gives what follows the status.
    fn call(
        &mut self,
        command: u8,
        parameters: Option<Vec<(i64, Item<'_>)>>,
        limit: Duration,
        waiting: &mut dyn FnMut(Waiting),
    ) -> Result<Vec<u8>, Error> {
        let mut message = vec![command];
        if let Some(parameters) = parameters {
            let pairs = parameters.into_iter().map(|(number, item)| (Item::int(number), item));
            message.extend(cbor::encode(&Item::Map(pairs.collect())));
        }
        let until = Instant::now() + limit;
        let mut answer = self.channel.command(CBOR, &message, until, waiting)?;
        match answer.first() {
            Some(0) => {
                answer.remove(0);
                Ok(answer)
            }
            Some(&status) => Err(Error::status(status)),
            None => Err(Error::Answer),
        }
    }

    fn protocol(&self) -> Result<Protocol, Error> {
        Protocol::of(&self.info.protocols).ok_or(Error::Unsupported)
    }

    /// One subcommand of authenticatorClientPIN.
    fn client_pin(
        &mut self,
        subcommand: i64,
        mut parameters: Vec<(i64, Item<'_>)>,
        limit: Duration,
        waiting: &mut dyn FnMut(Waiting),
    ) -> Result<Vec<u8>, Error> {
        parameters.push((1, Item::int(self.protocol()? as i64)));
        parameters.push((2, Item::int(subcommand)));
        self.call(CLIENT_PIN, Some(parameters), limit, waiting)
    }

    /// Agrees on a secret with the key, for what crosses the wire hidden.
    fn agree(&mut self) -> Result<(Shared, Point), Error> {
        let body = self.client_pin(GET_KEY_AGREEMENT, Vec::new(), PROMPT, &mut |_| {})?;
        let map = map(&body)?;
        let Some(Item::Map(key)) = field(&map, 1) else { return Err(Error::Answer) };
        let coordinate = |number| match field(key, number) {
            Some(&Item::Bytes(bytes)) => <[u8; 32]>::try_from(bytes).map_err(|_| Error::Answer),
            _ => Err(Error::Answer),
        };
        let theirs = Point { x: coordinate(-2)?, y: coordinate(-3)? };
        Shared::agree(self.protocol()?, &theirs)
    }

    /// How many wrong PINs the key takes before it blocks for good.
    ///
    /// # Errors
    ///
    /// As any command.
    pub fn pin_tries(&mut self) -> Result<u8, Error> {
        let body = self.client_pin(GET_RETRIES, Vec::new(), PROMPT, &mut |_| {})?;
        match field(&map(&body)?, 3) {
            Some(&Item::Unsigned(tries)) => u8::try_from(tries).map_err(|_| Error::Answer),
            _ => Err(Error::Answer),
        }
    }

    /// Says how many tries a wrong PIN has left.
    fn with_tries(&mut self, err: Error) -> Error {
        match err {
            Error::WrongPin(None) => match self.pin_tries() {
                Ok(0) => Error::PinBlocked,
                Ok(tries) => Error::WrongPin(Some(tries)),
                Err(_) => Error::WrongPin(None),
            },
            err => err,
        }
    }

    /// A token for `pin`, good for `permissions` at `rp` where the key can
    /// bound it so.
    fn pin_token(&mut self, pin: &str, permissions: i64, rp: &str) -> Result<Token, Error> {
        if self.info.client_pin != Some(true) {
            return Err(Error::PinNotSet);
        }
        if self.info.force_pin_change {
            return Err(Error::PinChangeNeeded);
        }
        // What no key can have as its PIN must not cost one of the tries.
        if pin.chars().count() < SHORTEST || pin.len() > LONGEST {
            return Err(Error::PinLength);
        }
        let (shared, ours) = self.agree()?;
        let hash = shared.pin_hash(pin)?;
        let mut parameters = vec![(3, cose(&ours)), (6, Item::Bytes(&hash))];
        let subcommand = if self.info.pin_uv_auth_token {
            parameters.push((9, Item::int(permissions)));
            parameters.push((0x0a, Item::Text(rp)));
            GET_PIN_TOKEN_WITH_PERMISSIONS
        } else {
            GET_PIN_TOKEN
        };
        match self.client_pin(subcommand, parameters, PROMPT, &mut |_| {}) {
            Ok(body) => token(&shared, &body),
            Err(err) => Err(self.with_tries(err)),
        }
    }

    /// Checks the person: by `pin`, or else by the key's reader if `uv`.
    fn check(
        &mut self,
        pin: Option<&str>,
        uv: bool,
        permissions: i64,
        rp: &str,
        waiting: &mut dyn FnMut(Waiting),
    ) -> Result<Check, Error> {
        if let Some(pin) = pin {
            return self.pin_token(pin, permissions, rp).map(Check::Token);
        }
        if !uv || self.info.uv != Some(true) {
            return Err(Error::PinNeeded);
        }
        if !self.info.pin_uv_auth_token {
            return Ok(Check::Reader);
        }
        let (shared, ours) = self.agree()?;
        let parameters =
            vec![(3, cose(&ours)), (9, Item::int(permissions)), (0x0a, Item::Text(rp))];
        // The reader waits for a finger before it answers.
        let body = self.client_pin(GET_UV_TOKEN, parameters, TOUCH, waiting)?;
        token(&shared, &body).map(Check::Token)
    }

    /// Splits `ids` into lists that the key takes, leaving out any too long
    /// to be one of its own.
    fn lists<'a>(&self, ids: &'a [Vec<u8>]) -> Vec<Vec<&'a [u8]>> {
        let longest = self.info.max_id.unwrap_or(ID_MAX).min(ID_MAX);
        let room = self.info.max_message.saturating_sub(REQUEST_REST);
        let mut lists: Vec<Vec<&[u8]>> = Vec::new();
        let mut used = 0;
        for id in ids.iter().filter(|id| !id.is_empty() && id.len() <= longest) {
            // Each entry is a map of the ID and `public-key`.
            let size = id.len() + 32;
            match lists.last_mut() {
                Some(list) if list.len() < self.info.max_list && used + size <= room => {
                    list.push(id);
                    used += size;
                }
                _ => {
                    lists.push(vec![id]);
                    used = size;
                }
            }
        }
        lists
    }

    /// Which of `lists` holds a credential of the key's, asking without a
    /// touch.
    fn find<'a>(
        &mut self,
        rp: &str,
        lists: &[Vec<&'a [u8]>],
        token: Option<&Token>,
    ) -> Result<Option<&'a [u8]>, Error> {
        // Nothing is signed for anybody: the key wants 32 bytes all the same.
        let hash = [0; 32];
        for list in lists {
            let proof = token.map(|token| (token.prove(&hash), token.protocol()));
            let mut parameters = vec![
                (1, Item::Text(rp)),
                (2, Item::Bytes(&hash)),
                (3, descriptors(list)),
                (5, Item::Map(vec![(Item::Text("up"), Item::Bool(false))])),
            ];
            if let Some((proof, protocol)) = &proof {
                parameters.push((6, Item::Bytes(proof)));
                parameters.push((7, Item::int(*protocol as i64)));
            }
            match self.call(GET_ASSERTION, Some(parameters), PROMPT, &mut |_| {}) {
                Ok(body) => return chosen(&map(&body)?, list).map(Some),
                Err(Error::NoCredential) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(None)
    }

    /// Which of `ids` is a credential of this key's for `rp`, by its place.
    /// The key does not blink and no PIN is asked, so the answer shows only
    /// which key to ask.
    ///
    /// # Errors
    ///
    /// As any command.
    pub fn knows(&mut self, rp: &str, ids: &[Vec<u8>]) -> Result<Option<usize>, Error> {
        let lists = self.lists(ids);
        let found = self.find(rp, &lists, None)?;
        Ok(found.and_then(|found| ids.iter().position(|id| id == found)))
    }

    /// Makes a credential, after a PIN or a finger, and a touch.
    ///
    /// # Errors
    ///
    /// [`Error::AlreadyRegistered`] if the key holds one of those excluded,
    /// [`Error::PinNeeded`] with neither PIN nor reader, what a wrong or
    /// blocked PIN gives, [`Error::NoTouch`], and as any command.
    pub fn make(
        &mut self,
        make: &Make<'_>,
        pin: Option<&str>,
        waiting: &mut dyn FnMut(Waiting),
    ) -> Result<Made, Error> {
        let check = self.check(pin, make.uv, MAY_MAKE | MAY_ASSERT, make.rp, waiting)?;
        let lists = self.lists(make.exclude);
        // One list goes along as it is. Of more, the key is asked first which
        // matters, and that one goes along for the key to refuse, which it
        // does only after a touch.
        let exclude: Vec<&[u8]> = if lists.len() > 1 {
            self.find(make.rp, &lists, check.token())?.into_iter().collect()
        } else {
            lists.into_iter().flatten().collect()
        };
        let proof = check.token().map(|token| (token.prove(make.client_hash), token.protocol()));
        let body = self.call(
            MAKE_CREDENTIAL,
            Some(make_parameters(make, &exclude, proof.as_ref(), self.info.has("hmac-secret"))),
            TOUCH,
            waiting,
        )?;
        made(make.rp, &body)
    }

    /// Proves one of the credentials allowed, after a PIN or a finger, and a
    /// touch.
    ///
    /// # Errors
    ///
    /// [`Error::NoCredential`] if the key holds none of them,
    /// [`Error::NoSecrets`] if a secret is asked of a key that derives none,
    /// and what [`Key::make`] gives for the PIN and the touch.
    pub fn assert(
        &mut self,
        ask: &Ask<'_>,
        pin: Option<&str>,
        waiting: &mut dyn FnMut(Waiting),
    ) -> Result<Asserted, Error> {
        if ask.salt.is_some() && !self.info.has("hmac-secret") {
            return Err(Error::NoSecrets);
        }
        // An empty list would ask the key for any credential it keeps.
        let lists = self.lists(ask.allow);
        if lists.is_empty() {
            return Err(Error::NoCredential);
        }
        let check = self.check(pin, ask.uv, MAY_ASSERT, ask.rp, waiting)?;
        let allow = if lists.len() > 1 {
            vec![self.find(ask.rp, &lists, check.token())?.ok_or(Error::NoCredential)?]
        } else {
            lists.into_iter().flatten().collect()
        };
        let salted = ask.salt.map(|salt| Salted::new(self, salt)).transpose()?;
        let proof = check.token().map(|token| (token.prove(ask.client_hash), token.protocol()));
        let mut parameters = vec![
            (1, Item::Text(ask.rp)),
            (2, Item::Bytes(ask.client_hash)),
            (3, descriptors(&allow)),
        ];
        if let Some(salted) = &salted {
            parameters.push((4, salted.extension()));
        }
        match &proof {
            Some((proof, protocol)) => {
                parameters.push((6, Item::Bytes(proof)));
                parameters.push((7, Item::int(*protocol as i64)));
            }
            None => parameters.push((5, Item::Map(vec![(Item::Text("uv"), Item::Bool(true))]))),
        }
        let body = self.call(GET_ASSERTION, Some(parameters), TOUCH, waiting)?;
        asserted(ask.rp, &body, &allow, salted.as_ref().map(|salted| &salted.shared))
    }

    /// Sets the key's first PIN.
    ///
    /// # Errors
    ///
    /// [`Error::PinAlreadySet`], [`Error::Unsupported`] for a key that takes
    /// no PIN, [`Error::PinLength`] and [`Error::PinShort`], and as any
    /// command.
    pub fn set_pin(&mut self, new: &str) -> Result<(), Error> {
        match self.info.client_pin {
            None => return Err(Error::Unsupported),
            Some(true) => return Err(Error::PinAlreadySet),
            Some(false) => {}
        }
        self.long_enough(new)?;
        let (shared, ours) = self.agree()?;
        let sealed = shared.new_pin(new)?;
        let proof = shared.prove(&sealed);
        let parameters =
            vec![(3, cose(&ours)), (4, Item::Bytes(&proof)), (5, Item::Bytes(&sealed))];
        self.client_pin(SET_PIN, parameters, PROMPT, &mut |_| {})?;
        self.refresh()
    }

    /// Changes the key's PIN from `old` to `new`.
    ///
    /// # Errors
    ///
    /// [`Error::WrongPin`] and what a blocked PIN gives, [`Error::PinNotSet`],
    /// and as [`Key::set_pin`] for the new one.
    pub fn change_pin(&mut self, old: &str, new: &str) -> Result<(), Error> {
        if self.info.client_pin != Some(true) {
            return Err(Error::PinNotSet);
        }
        self.long_enough(new)?;
        let (shared, ours) = self.agree()?;
        let sealed = shared.new_pin(new)?;
        let hash = shared.pin_hash(old)?;
        let proof = shared.prove(&[sealed.as_slice(), &hash].concat());
        let parameters = vec![
            (3, cose(&ours)),
            (4, Item::Bytes(&proof)),
            (5, Item::Bytes(&sealed)),
            (6, Item::Bytes(&hash)),
        ];
        match self.client_pin(CHANGE_PIN, parameters, PROMPT, &mut |_| {}) {
            Ok(_) => self.refresh(),
            Err(err) => Err(self.with_tries(err)),
        }
    }

    /// Holds a new PIN to the key's own least length, before it is sent.
    fn long_enough(&self, pin: &str) -> Result<(), Error> {
        if pin.chars().count() < self.info.min_pin {
            return Err(Error::PinShort(self.info.min_pin));
        }
        Ok(())
    }
}

/// A salt on its way to the key, and what hides the secret on its way back.
struct Salted {
    shared: Shared,
    ours: Point,
    salt: Vec<u8>,
    proof: Vec<u8>,
}

impl Salted {
    fn new<R: Reports>(key: &mut Key<R>, salt: &[u8; 32]) -> Result<Salted, Error> {
        let (shared, ours) = key.agree()?;
        let salt = shared.encrypt(salt)?;
        let proof = shared.prove(&salt);
        Ok(Salted { shared, ours, salt, proof })
    }

    /// The `hmac-secret` extension's input.
    fn extension(&self) -> Item<'_> {
        let input = [
            cose(&self.ours),
            Item::Bytes(&self.salt),
            Item::Bytes(&self.proof),
            Item::int(self.shared.protocol() as i64),
        ];
        let input = (1..).map(Item::int).zip(input).collect();
        Item::Map(vec![(Item::Text("hmac-secret"), Item::Map(input))])
    }
}

/// `point` as the COSE key of a key agreement (6.5.6).
fn cose(point: &Point) -> Item<'_> {
    Item::Map(vec![
        // An elliptic-curve key, for ECDH with HKDF-256, on P-256.
        (Item::int(1), Item::int(2)),
        (Item::int(3), Item::int(-25)),
        (Item::int(-1), Item::int(1)),
        (Item::int(-2), Item::Bytes(&point.x)),
        (Item::int(-3), Item::Bytes(&point.y)),
    ])
}

/// A list of credentials, as a request holds one.
fn descriptors<'a>(ids: &[&'a [u8]]) -> Item<'a> {
    let entries = ids.iter().map(|id| {
        Item::Map(vec![
            (Item::Text("id"), Item::Bytes(id)),
            (Item::Text("type"), Item::Text("public-key")),
        ])
    });
    Item::Array(entries.collect())
}

fn make_parameters<'a>(
    make: &Make<'a>,
    exclude: &[&'a [u8]],
    proof: Option<&'a (Vec<u8>, Protocol)>,
    secrets: bool,
) -> Vec<(i64, Item<'a>)> {
    let text = |key, value| (Item::Text(key), Item::Text(value));
    let algorithms = ALGORITHMS.map(|algorithm| {
        Item::Map(vec![(Item::Text("alg"), Item::int(algorithm)), text("type", "public-key")])
    });
    let user = vec![(Item::Text("id"), Item::Bytes(make.user_id)), text("name", make.user_name)];
    let mut parameters = vec![
        (1, Item::Bytes(make.client_hash)),
        (2, Item::Map(vec![text("id", make.rp), text("name", make.rp)])),
        (3, Item::Map(user)),
        (4, Item::Array(algorithms.into())),
    ];
    if !exclude.is_empty() {
        parameters.push((5, descriptors(exclude)));
    }
    if secrets {
        parameters.push((6, Item::Map(vec![(Item::Text("hmac-secret"), Item::Bool(true))])));
    }
    match proof {
        Some((proof, protocol)) => {
            parameters.push((8, Item::Bytes(proof)));
            parameters.push((9, Item::int(*protocol as i64)));
        }
        None => parameters.push((7, Item::Map(vec![(Item::Text("uv"), Item::Bool(true))]))),
    }
    parameters
}

/// The map that an answer is.
fn map(body: &[u8]) -> Result<Vec<(Item<'_>, Item<'_>)>, Error> {
    match cbor::decode_whole(body) {
        Ok(Item::Map(pairs)) => Ok(pairs),
        _ => Err(Error::Answer),
    }
}

/// The value under the number `number`.
fn field<'m, 'a>(map: &'m [(Item<'a>, Item<'a>)], number: i64) -> Option<&'m Item<'a>> {
    let number = Item::int(number);
    map.iter().find(|(key, _)| *key == number).map(|(_, value)| value)
}

/// The value under the name `name`.
fn named<'m, 'a>(map: &'m [(Item<'a>, Item<'a>)], name: &str) -> Option<&'m Item<'a>> {
    map.iter().find(|(key, _)| matches!(key, Item::Text(text) if *text == name)).map(|(_, v)| v)
}

/// The token of a clientPIN answer.
fn token(shared: &Shared, body: &[u8]) -> Result<Token, Error> {
    match field(&map(body)?, 2) {
        Some(Item::Bytes(sealed)) => shared.token(sealed),
        _ => Err(Error::Answer),
    }
}

/// Which credential of `list` an assertion is by.
fn chosen<'a>(answer: &[(Item<'_>, Item<'_>)], list: &[&'a [u8]]) -> Result<&'a [u8], Error> {
    let id = match field(answer, 1) {
        Some(Item::Map(credential)) => match named(credential, "id") {
            Some(&Item::Bytes(id)) => id,
            _ => return Err(Error::Answer),
        },
        // CTAP 2.0 lets a key leave out which, when it was asked for one.
        None if list.len() == 1 => return Ok(list[0]),
        _ => return Err(Error::Answer),
    };
    list.iter().copied().find(|asked| *asked == id).ok_or(Error::Answer)
}

/// Authenticator data for `rp` that says the person was checked and there.
fn checked<'a>(rp: &str, auth_data: &'a [u8]) -> Result<AuthData<'a>, Error> {
    let data = AuthData::parse(auth_data).ok_or(Error::Answer)?;
    let both = USER_PRESENT | USER_VERIFIED;
    if !data.is_for(rp) || data.flags & both != both {
        return Err(Error::Answer);
    }
    Ok(data)
}

/// What authenticatorMakeCredential answered.
fn made(rp: &str, body: &[u8]) -> Result<Made, Error> {
    let answer = map(body)?;
    let Some(&Item::Bytes(auth_data)) = field(&answer, 2) else { return Err(Error::Answer) };
    let data = checked(rp, auth_data)?;
    let Some((credential, Item::Map(key))) = &data.attested else { return Err(Error::Answer) };
    let algorithm = field(key, 3).and_then(Item::integer);
    if !algorithm.is_some_and(|algorithm| ALGORITHMS.contains(&algorithm)) {
        return Err(Error::Answer);
    }
    let hmac_secret = matches!(
        &data.extensions,
        Some(Item::Map(answers)) if named(answers, "hmac-secret") == Some(&Item::Bool(true))
    );
    Ok(Made { auth_data: auth_data.to_vec(), credential: credential.to_vec(), hmac_secret })
}

/// What authenticatorGetAssertion answered to the list `allow`, with the
/// secret opened by `shared` if one was asked for.
fn asserted(
    rp: &str,
    body: &[u8],
    allow: &[&[u8]],
    shared: Option<&Shared>,
) -> Result<Asserted, Error> {
    let answer = map(body)?;
    let (Some(&Item::Bytes(auth_data)), Some(&Item::Bytes(signature))) =
        (field(&answer, 2), field(&answer, 3))
    else {
        return Err(Error::Answer);
    };
    let data = checked(rp, auth_data)?;
    let secret = match shared {
        None => None,
        Some(shared) => {
            let Some(Item::Map(answers)) = &data.extensions else { return Err(Error::Answer) };
            let Some(Item::Bytes(sealed)) = named(answers, "hmac-secret") else {
                return Err(Error::Answer);
            };
            let secret = shared.decrypt(sealed)?;
            if secret.len() != 32 {
                return Err(Error::Answer);
            }
            Some(secret)
        }
    };
    Ok(Asserted {
        credential: chosen(&answer, allow)?.to_vec(),
        auth_data: auth_data.to_vec(),
        signature: signature.to_vec(),
        secret,
    })
}

impl Error {
    /// What a status other than success means (6.3).
    fn status(status: u8) -> Error {
        match status {
            0x19 => Error::AlreadyRegistered,
            0x26 => Error::Unsupported,
            0x27 => Error::Refused,
            0x28 => Error::Full,
            0x2d => Error::Cancelled,
            NO_CREDENTIALS => Error::NoCredential,
            0x2f | 0x3a => Error::NoTouch,
            0x31 => Error::WrongPin(None),
            0x32 => Error::PinBlocked,
            0x34 => Error::PinReplug,
            0x35 => Error::PinNotSet,
            0x36 => Error::PinNeeded,
            0x37 => Error::PinPolicy,
            0x39 => Error::TooLarge,
            0x3c => Error::FingerprintBlocked,
            0x3f => Error::Fingerprint,
            other => Error::Status(other),
        }
    }
}

#[cfg(test)]
mod tests;
