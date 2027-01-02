// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client of a key server reads (ADR 0983): the input as the list of
//! its keys that a server sends, and as the token of a LUKS2 header. Either
//! may be refused and never stops the reader; a token that is read is
//! written as it was, and asks its server for the key it names.

#![forbid(unsafe_code)]
#![no_main]

use key_server::{Advertisement, Binding, Error};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    if let Ok(read) = Advertisement::read(input) {
        assert!(!read.thumbprints().is_empty());
    }
    let Ok(token) = serde_json::from_slice(input) else { return };
    let Ok(Some(binding)) = Binding::read(&token) else { return };
    assert_eq!(binding.token(0)["jwe"], token["jwe"]);
    let asked = binding.recover(|request| {
        assert!(request.method == "POST" && request.path.starts_with("/rec/"));
        // Its own request is a point of the curve, though no answer.
        Ok(request.body.clone())
    });
    assert!(matches!(asked, Err(Error::Locked | Error::Malformed(_))));
});
