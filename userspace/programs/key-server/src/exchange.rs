// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The McCallum-Relyea exchange on the curve P-521, as Tang's README gives
//! it. With the server's key `S` and its public half `s = gS`:
//!
//! - A client that binds makes `c = gC`, takes `K = sC` as the shared
//!   point, and keeps `c` alone ([`provide`]).
//! - To have `K` again it makes `e = gE`, asks the server for `y = (c + e)S`
//!   ([`serve`]) and takes `K = y - sE` ([`Recovery`]).
//!
//! `c + e` is a random point to anyone without `E`, and so is `y`.

use p521::elliptic_curve::point::AffineCoordinates;
use p521::{ProjectivePoint, PublicKey, SecretKey};
use zeroize::Zeroizing;

use crate::Error;

/// The bytes of a coordinate.
pub const COORDINATE: usize = 66;

/// What the two sides share: the first coordinate of `K`.
pub type Shared = Zeroizing<[u8; COORDINATE]>;

/// A new key.
///
/// # Errors
///
/// [`Error::NoRandom`].
pub fn new_key() -> Result<SecretKey, Error> {
    let mut bytes = Zeroizing::new([0; COORDINATE]);
    loop {
        getrandom::fill(&mut bytes[..]).map_err(|_| Error::NoRandom)?;
        // The curve's order has 521 bits; almost every number of as many is
        // below it.
        bytes[0] &= 1;
        if let Ok(key) = SecretKey::from_slice(&bytes[..]) {
            return Ok(key);
        }
    }
}

/// Makes what is shared with the holder of `server`'s secret half, and
/// gives the public half that makes it again with the server's help.
///
/// # Errors
///
/// [`Error::NoRandom`].
pub fn provide(server: &PublicKey) -> Result<(PublicKey, Shared), Error> {
    let client = new_key()?;
    // A public key is never the curve's zero, nor is a secret one, so their
    // product is not.
    let point = server.to_projective() * *client.to_nonzero_scalar();
    Ok((client.public_key(), shared(&point)?))
}

/// The server's half: `point` times its key.
///
/// # Errors
///
/// [`Error::Malformed`] if the product is no key, which the curve's prime
/// order rules out.
pub fn serve(key: &SecretKey, point: &PublicKey) -> Result<PublicKey, Error> {
    public(&(point.to_projective() * *key.to_nonzero_scalar()))
}

/// A request for what was shared, under way.
pub struct Recovery {
    /// `E`.
    blind: SecretKey,
    /// `s`.
    server: PublicKey,
    /// `c + e`.
    request: PublicKey,
}

impl Recovery {
    /// Asks for what [`provide`] shared with the holder of `server`, with
    /// the public half it gave.
    ///
    /// # Errors
    ///
    /// [`Error::NoRandom`].
    pub fn new(client: &PublicKey, server: &PublicKey) -> Result<Recovery, Error> {
        loop {
            let blind = new_key()?;
            let point = client.to_projective() + blind.public_key().to_projective();
            // Zero once in 2^521.
            if let Ok(request) = public(&point) {
                return Ok(Recovery { blind, server: *server, request });
            }
        }
    }

    /// The point to send to the server.
    pub fn request(&self) -> &PublicKey {
        &self.request
    }

    /// What was shared, from the server's answer. A wrong answer gives
    /// something else, which opens nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for an answer that undoes the blinding to no
    /// key at all.
    pub fn finish(self, answer: &PublicKey) -> Result<Shared, Error> {
        let blinding = self.server.to_projective() * *self.blind.to_nonzero_scalar();
        shared(&(answer.to_projective() - blinding))
    }
}

/// The public key `point` is.
fn public(point: &ProjectivePoint) -> Result<PublicKey, Error> {
    PublicKey::from_affine(point.to_affine()).map_err(|_| Error::Malformed("the point is zero"))
}

/// The first coordinate of `point`, as ECDH takes it.
fn shared(point: &ProjectivePoint) -> Result<Shared, Error> {
    let x = public(point)?.as_affine().x();
    let mut shared = Zeroizing::new([0; COORDINATE]);
    shared.copy_from_slice(&x);
    Ok(shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_helps_make_what_was_shared_again() {
        let server = new_key().unwrap();
        let (client, kept) = provide(&server.public_key()).unwrap();
        for _ in 0..2 {
            let recovery = Recovery::new(&client, &server.public_key()).unwrap();
            // Neither the client's half nor its secret is in the request.
            assert_ne!(*recovery.request(), client);
            let answer = serve(&server, recovery.request()).unwrap();
            assert_ne!(answer.as_affine().x().as_slice(), &kept[..]);
            assert_eq!(recovery.finish(&answer).unwrap()[..], kept[..]);
        }
    }

    #[test]
    fn another_server_gives_something_else() {
        let (server, other) = (new_key().unwrap(), new_key().unwrap());
        let (client, kept) = provide(&server.public_key()).unwrap();
        let recovery = Recovery::new(&client, &server.public_key()).unwrap();
        let answer = serve(&other, recovery.request()).unwrap();
        assert_ne!(recovery.finish(&answer).unwrap()[..], kept[..]);
    }

    #[test]
    fn an_answer_that_is_the_blinding_itself_is_refused() {
        let server = new_key().unwrap();
        let (client, _) = provide(&server.public_key()).unwrap();
        let recovery = Recovery::new(&client, &server.public_key()).unwrap();
        let blinding = serve(&server, &recovery.blind.public_key()).unwrap();
        assert!(matches!(recovery.finish(&blinding), Err(Error::Malformed(_))));
    }
}
