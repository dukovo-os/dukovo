// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page is, all of it said before any of the page runs.

use window_protocols::web::messages::{Source, Start};
use window_protocols::web::{ORIGINS_MOST, RemotePictures as Remote};

use crate::{Url, log};

/// What a page that shows HTML of the app's loads from anywhere else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemotePictures {
    /// Nothing until the person says so, in a bar above the page.
    #[default]
    Ask,
    /// Everything.
    Always,
    /// Nothing, and nothing is said about it.
    Never,
}

/// What a page is and what it may do, for
/// [`WebPage::open`](crate::web::WebPage::open).
///
/// ```
/// use dukui::web::WebSource;
///
/// let source = WebSource::url("https://learn.example.org/start")
///     .sites(["https://learn.example.org", "https://help.example.org"])
///     .bridge(["https://learn.example.org"]);
/// ```
///
/// An origin is a scheme, a host and a port, as `https://learn.example.org`,
/// whose port is 443. It is matched exactly: a subdomain is another origin.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub struct WebSource(Source);

impl WebSource {
    /// The page at an `https` address. A page at any other address fails.
    pub fn url(address: impl Into<String>) -> WebSource {
        WebSource::of(Start::Address(address.into()))
    }

    /// The page `name` of the bundle's `web` folder: `"index.html"`. Its
    /// origin is the app's own, `app://` and the app's ID, and it runs only
    /// the bundle's scripts.
    pub fn asset(name: impl Into<String>) -> WebSource {
        WebSource::of(Start::Asset(name.into()))
    }

    /// A page of HTML that the app has. Its links are relative to `base`. It
    /// shares its origin with no other page, so it has no site's cookies and
    /// never the bridge, and it runs no script unless
    /// [`scripts`](WebSource::scripts) says so.
    pub fn html(text: impl Into<String>, base: Option<Url>) -> WebSource {
        let base = base.map_or_else(String::new, |base| base.as_str().to_owned());
        WebSource::of(Start::Html(text.into(), base))
    }

    fn of(start: Start) -> WebSource {
        WebSource(Source {
            start,
            sites: Vec::new(),
            bridge: Vec::new(),
            scripts_from: Vec::new(),
            is_private: false,
            runs_scripts: false,
            goes_anywhere: false,
            remote_pictures: Remote::Ask,
        })
    }

    /// The origins whose links open in the view; without any, the one the
    /// page opened at. A link to anywhere else opens in the person's browser.
    pub fn sites<O: Into<String>>(mut self, origins: impl IntoIterator<Item = O>) -> WebSource {
        self.0.sites = exact(origins);
        self
    }

    /// Has a link to any `https` address open in the view: for the window in
    /// which a person signs in, where one provider sends them on to another.
    #[cfg(any(test, feature = "shell"))]
    pub fn anywhere(mut self) -> WebSource {
        self.0.goes_anywhere = true;
        self
    }

    /// The origins whose pages may send the commands marked
    /// `#[command(bridge)]`.
    pub fn bridge<O: Into<String>>(mut self, origins: impl IntoIterator<Item = O>) -> WebSource {
        self.0.bridge = exact(origins);
        self
    }

    /// The origins from which a page of the bundle may load scripts, besides
    /// the bundle's own. On a page that has the bridge each such script needs
    /// an `integrity` hash.
    pub fn scripts_from<O: Into<String>>(
        mut self,
        origins: impl IntoIterator<Item = O>,
    ) -> WebSource {
        self.0.scripts_from = exact(origins);
        self
    }

    /// Whether a page of HTML runs its scripts. Other pages always do.
    pub fn scripts(mut self, value: bool) -> WebSource {
        self.0.runs_scripts = value;
        self
    }

    /// What a page of HTML loads from anywhere else.
    pub fn remote(mut self, pictures: RemotePictures) -> WebSource {
        self.0.remote_pictures = match pictures {
            RemotePictures::Ask => Remote::Ask,
            RemotePictures::Always => Remote::Always,
            RemotePictures::Never => Remote::Never,
        };
        self
    }

    /// Gives the page cookies and storage of its own, kept in memory and gone
    /// with it.
    pub fn private(mut self) -> WebSource {
        self.0.is_private = true;
        self
    }

    /// The address it opens at, where it is one.
    pub(super) fn address(&self) -> Option<Url> {
        match &self.0.start {
            Start::Address(address) => Url::parse(address).ok(),
            Start::Asset(_) | Start::Html(..) => None,
        }
    }

    pub(super) fn into_told(self) -> Source {
        self.0
    }
}

/// The origin that `given` writes, as the engine compares it, or `None`, with
/// the developer told, where it is none.
pub(super) fn origin(given: &str) -> Option<String> {
    match Url::parse(given) {
        Ok(url) if url.path() == "/" && !given.contains(['?', '#', '@', '*']) => {
            Some(url.origin().as_str().to_owned())
        }
        _ => {
            log::bug(format_args!(
                "{given:?} is no origin, so no page matches it. Write a scheme, a host and a \
                 port that is not the scheme's own: \"https://learn.example.org\""
            ));
            None
        }
    }
}

/// `origins` as the engine compares them. What is no origin would match
/// nothing, so it is left out and the developer told.
fn exact<O: Into<String>>(origins: impl IntoIterator<Item = O>) -> Vec<String> {
    let mut exact: Vec<String> =
        origins.into_iter().filter_map(|given| origin(&given.into())).collect();
    if exact.len() > ORIGINS_MOST {
        log::bug(format_args!(
            "a page has at most {ORIGINS_MOST} origins of a kind, not {}: the last ones are left \
             out",
            exact.len()
        ));
        exact.truncate(ORIGINS_MOST);
    }
    exact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_is_written_as_the_engine_compares_it() {
        let given = ["https://Learn.Example.org:443", "https://example.org:8443/", "app://org.a.b"];
        let told = WebSource::asset("index.html").bridge(given).into_told();
        let same = ["https://learn.example.org", "https://example.org:8443", "app://org.a.b"];
        assert_eq!(told.bridge, same);
    }

    #[test]
    fn what_is_no_origin_matches_no_page() {
        let wrong = [
            "learn.example.org",
            "https://*.example.org",
            "https://example.org/courses",
            "https://example.org?a",
            "https://someone@example.org",
            "",
        ];
        for origin in wrong {
            let taken = std::panic::catch_unwind(|| exact([origin]));
            assert!(taken.is_err(), "{origin:?} was taken");
        }
    }

    #[test]
    fn html_runs_nothing_and_asks_until_the_app_says_otherwise() {
        let told = WebSource::html("<p>Hello", None).into_told();
        assert!(!told.runs_scripts && !told.is_private);
        assert_eq!(told.remote_pictures, Remote::Ask);
        let told = WebSource::html("<p>Hello", None)
            .scripts(true)
            .remote(RemotePictures::Never)
            .private()
            .into_told();
        assert!(told.runs_scripts && told.is_private);
        assert_eq!(told.remote_pictures, Remote::Never);
    }
}
