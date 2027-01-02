// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A sign-in with another party's account, for an app, in a window of the
//! system's (ADR 1406).
//!
//! The app says at which address the person signs in, and at which address
//! the other party then sends them back to it, its *callback*. The window
//! shows the page, stops where that address comes up, and the app gets it.
//! It gets nothing else: not the page, nor what was typed there.
//!
//! What comes back lets whoever has it be the app to the other party. So a
//! callback is an address by a scheme of that app's, and never one of the
//! web, which is some site's own.

use serde::{Deserialize, Serialize};

/// The most bytes of the address of a sign-in, and of one that comes back.
pub const ADDRESS_MAX: usize = 16 << 10;

/// The most bytes of a callback.
pub const CALLBACK_MAX: usize = 1 << 10;

/// What the page to sign in at begins with.
const SECURE: &str = "https://";

/// The schemes that no app has for its own beside those of the web, which a
/// browser gives a meaning.
const TAKEN: [&str; 9] =
    ["about", "app", "blob", "data", "file", "filesystem", "javascript", "view-source", "dukovo"];

/// What an app asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    /// The page to sign in at.
    pub address: String,
    /// The address that the other party sends the person back to.
    pub callback: String,
    /// Whether the window has cookies of its own and keeps none, to sign in
    /// as someone else than the last time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// The window that asks, by the name that the window server gave it for
    /// other programs (`xdg_foreign`).
    pub window: String,
}

/// What the window of a sign-in shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signing {
    /// What was asked for.
    pub sign_in: SignIn,
    /// The ID of the app, if a confined one asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

fn is_written(text: &str, most: usize) -> bool {
    text.len() <= most && text.bytes().all(|byte| byte.is_ascii_graphic())
}

impl SignIn {
    /// The scheme of the callback, in lowercase, which has to be the app's;
    /// none if what is asked for makes no sense.
    #[must_use]
    pub fn scheme(&self) -> Option<String> {
        let begins = self.address.get(..SECURE.len())?;
        let is_page = begins.eq_ignore_ascii_case(SECURE)
            && self.address.len() > SECURE.len()
            && is_written(&self.address, ADDRESS_MAX);
        let (scheme, _) = self.callback.split_once(':')?;
        let scheme = scheme.to_ascii_lowercase();
        let is_scheme = scheme.starts_with(|first: char| first.is_ascii_lowercase())
            && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
        let is_own = !["http", "https", "ftp", "ws", "wss"].contains(&scheme.as_str())
            && !TAKEN.contains(&scheme.as_str());
        let is_sound = is_page && is_written(&self.callback, CALLBACK_MAX) && is_scheme && is_own;
        is_sound.then_some(scheme)
    }

    /// Whether `address` is the callback, with what the other party adds to
    /// it.
    #[must_use]
    pub fn is_back_at(&self, address: &str) -> bool {
        let Some((scheme, rest)) = self.callback.split_once(':') else { return false };
        let Some((theirs, came)) = address.split_once(':') else { return false };
        let Some(added) = came.strip_prefix(rest) else { return false };
        is_written(address, ADDRESS_MAX)
            && scheme.eq_ignore_ascii_case(theirs)
            && (added.is_empty() || added.starts_with(['?', '#']) || rest.ends_with('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign_in(address: &str, callback: &str) -> SignIn {
        let (address, callback) = (address.to_owned(), callback.to_owned());
        SignIn { address, callback, private: false, window: "w".into() }
    }

    #[test]
    fn a_sign_in_is_at_a_secure_page_and_comes_back_by_a_scheme_of_an_apps() {
        let page = "https://accounts.example/authorize?client_id=7";
        let scheme = |address, callback| sign_in(address, callback).scheme();
        assert_eq!(scheme(page, "org.Draw:/back").as_deref(), Some("org.draw"));
        assert_eq!(scheme("HTTPS://accounts.example/", "org.draw:/").as_deref(), Some("org.draw"));
        for (address, callback) in [
            ("http://accounts.example/", "org.draw:/back"),
            ("https://", "org.draw:/back"),
            ("https://accounts.example/a b", "org.draw:/back"),
            ("é", "org.draw:/back"),
            (page, "https://bank.example/back"),
            (page, "javascript:back"),
            (page, "back"),
            (page, "1st:/back"),
            (page, "org.draw:/back\n"),
        ] {
            assert_eq!(scheme(address, callback), None, "{address:?} {callback:?}");
        }
    }

    #[test]
    fn it_is_back_at_the_callback_with_what_is_added_to_it() {
        let back = sign_in("https://a.example/", "org.draw:/back");
        assert!(back.is_back_at("org.draw:/back"));
        assert!(back.is_back_at("ORG.draw:/back?code=7&state=x"));
        assert!(back.is_back_at("org.draw:/back#token=7"));
        for elsewhere in ["org.draw:/background", "org.draws:/back", "https://a.example/", ""] {
            assert!(!back.is_back_at(elsewhere), "{elsewhere:?}");
        }
        assert!(sign_in("https://a.example/", "org.draw:/").is_back_at("org.draw:/x?code=7"));
    }
}
