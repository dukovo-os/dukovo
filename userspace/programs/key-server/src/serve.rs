// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the server answers, without the network: an advertisement of its
//! keys, and its half of an exchange.

use serde_json::{Value, json};

use crate::exchange;
use crate::jose::{self, Jwk, Use};
use crate::keys::Keys;

/// What a client asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// `GET` or `POST`.
    pub method: String,
    /// The path, from its slash.
    pub path: String,
    /// What is posted.
    pub body: Vec<u8>,
}

/// What it is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// The `Content-Type`; empty without a body.
    pub kind: &'static str,
    /// The body.
    pub body: Vec<u8>,
    /// The thumbprint of the key that helped a client, if one did.
    pub used: Option<String>,
}

impl Reply {
    fn refusal(status: u16) -> Reply {
        Reply { status, kind: "", body: Vec::new(), used: None }
    }

    fn of(kind: &'static str, body: &Value) -> Reply {
        Reply { status: 200, kind, body: body.to_string().into_bytes(), used: None }
    }
}

/// Answers `request` with `keys`. A path that names nothing is 404, a method
/// a path does not take 405, and a point that is none 400.
pub fn answer(keys: &Keys, request: &Request) -> Reply {
    let path = request.path.split('?').next().unwrap_or_default();
    let (place, name) = match path.strip_prefix('/').and_then(|rest| rest.split_once('/')) {
        Some((place, name)) => (place, Some(name).filter(|name| !name.is_empty())),
        None => (path.trim_start_matches('/'), None),
    };
    match (place, name, request.method.as_str()) {
        ("adv", None, "GET") => advertise(keys, None),
        ("adv", Some(name), "GET") => match keys.named(name, Use::Signing) {
            Some(key) => advertise(keys, Some(key)),
            None => Reply::refusal(404),
        },
        ("rec", Some(name), "POST") => match keys.named(name, Use::Exchange) {
            Some(key) => recover(key, &request.body),
            None => Reply::refusal(404),
        },
        ("adv", ..) | ("rec", Some(_), _) => Reply::refusal(405),
        _ => Reply::refusal(404),
    }
}

/// The advertised keys, signed with each that signs, and with `also`, which
/// the client trusts and which may be an older one.
fn advertise(keys: &Keys, also: Option<&Jwk>) -> Reply {
    let mut signers: Vec<&Jwk> = keys.advertised(Use::Signing).collect();
    if let Some(also) = also
        && !signers.iter().any(|key| key.public == also.public)
    {
        signers.push(also);
    }
    let all: Vec<Value> = [Use::Signing, Use::Exchange]
        .into_iter()
        .flat_map(|purpose| keys.advertised(purpose))
        .map(Jwk::write)
        .collect();
    if signers.is_empty() {
        return Reply::refusal(404);
    }
    let payload = json!({ "keys": all }).to_string();
    Reply::of("application/jose+json", &jose::sign(payload.as_bytes(), &signers))
}

/// The server's half of an exchange with `key`.
fn recover(key: &Jwk, body: &[u8]) -> Reply {
    let answered = serde_json::from_slice::<Value>(body)
        .ok()
        // Another use of the same point is no exchange.
        .filter(|asked| asked.get("alg").is_none_or(|alg| alg == "ECMR"))
        .and_then(|asked| jose::read_point(&asked).ok())
        .zip(key.secret.as_ref())
        .and_then(|(point, secret)| exchange::serve(secret, &point).ok());
    let Some(point) = answered else { return Reply::refusal(400) };
    let mut value = jose::write_point(&point);
    value["alg"] = "ECMR".into();
    value["key_ops"] = json!(["deriveKey"]);
    Reply { used: Some(key.thumbprint()), ..Reply::of("application/jwk+json", &value) }
}
