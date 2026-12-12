// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who began a chain of commands (sections 8.4 and 42.3 of the design).

use std::fmt;
use std::sync::Arc;

use crate::Url;

/// Who began the chain a command belongs to. Every command a chain sends,
/// every task it starts and every command a task's result makes carries
/// it, so what a client or a page set going is held to what the person
/// allowed it, however many steps away.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Origin {
    /// The person, with the keyboard, the pointer, a touch or the screen
    /// reader.
    Person,
    /// Work nobody asked for: `start`, a timer, a system event, and
    /// `cx.run_apart`.
    App,
    /// A client that the actions service names.
    Client(ClientName),
    /// A web page, by its origin: its scheme, host and port.
    Page(Url),
}

impl Origin {
    /// Whether the person began the chain.
    #[must_use]
    pub fn is_person(&self) -> bool {
        *self == Origin::Person
    }

    /// The origin of a client named `name`, as tests make one; a running
    /// app's clients are named by the actions service.
    #[must_use]
    pub fn client(name: &str) -> Origin {
        Origin::Client(ClientName(name.into()))
    }

    /// The origin of a page at `url`, which keeps only the address's
    /// origin.
    #[must_use]
    pub fn page(url: &Url) -> Origin {
        Origin::Page(url.origin())
    }
}

/// A client's name, as the actions service's cards show it: "Terminal",
/// as in "Terminal's client asked Mail to ...".
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ClientName(Arc<str>);

impl ClientName {
    /// The name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ClientName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::Origin;
    use crate::Url;

    #[test]
    fn only_the_person_is_the_person() {
        assert!(Origin::Person.is_person());
        assert!(!Origin::App.is_person());
        assert!(!Origin::client("Terminal").is_person());
    }

    #[test]
    fn a_client_keeps_its_name() {
        let Origin::Client(name) = Origin::client("Terminal") else { panic!("not a client") };
        assert_eq!(name.name(), "Terminal");
        assert_eq!(format!("{name:?}"), "\"Terminal\"");
    }

    #[test]
    fn a_page_keeps_its_origin_alone() {
        let page = Origin::page(&Url::parse("https://example.org/notes?id=4").unwrap());
        assert_eq!(page, Origin::Page(Url::parse("https://example.org").unwrap()));
    }
}
