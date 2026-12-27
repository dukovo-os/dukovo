// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The addresses of the pages of Settings and of the manual, which open as
//! links do: `settings://apps/documents` and `manual://5/service.toml`. The
//! system starts the program that shows them, so an app needs no right to
//! start one. When no page opens, the log says whether the system has a
//! program for such links.

use super::SettingsPage;
use crate::{Text, Url};

/// The most bytes of a page's name.
const NAME_MOST: usize = 200;

/// The address of the page `page` of Settings, if it names one.
pub(super) fn of_settings(page: SettingsPage) -> Option<Url> {
    let name = match page {
        SettingsPage::Permissions => "permissions",
        SettingsPage::Named(name) => name,
    };
    let is_page = name.len() <= NAME_MOST && name.split('/').all(is_name);
    Url::parse(&format!("settings://{name}")).ok().filter(|_| is_page)
}

/// The address of the page `page` of the manual, if it is a name with a
/// section, as `service.toml(5)` is.
pub(super) fn of_manual(page: &str) -> Option<Url> {
    let (name, section) = page.strip_suffix(')')?.rsplit_once('(')?;
    let is_page = page.len() <= NAME_MOST && is_name(name) && is_name(section);
    Url::parse(&format!("manual://{section}/{name}")).ok().filter(|_| is_page)
}

/// What the person is told when nothing opens `link`.
pub(crate) fn unopened(link: &Url) -> Text {
    match link.scheme() {
        "settings" => Text::message("dukui-link-no-settings"),
        "manual" => Text::message("dukui-link-no-manual"),
        _ => Text::message("dukui-link-no-app").arg("site", link.host().to_owned()),
    }
}

/// Whether `text` can stand in an address as it is, and not for the folder
/// above.
fn is_name(text: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-._+@".contains(c);
    text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.chars().all(is_plain)
}

#[cfg(test)]
mod tests {
    use super::{SettingsPage, of_manual, of_settings, unopened};
    use crate::{Text, Url};

    fn settings(name: &'static str) -> Option<String> {
        of_settings(name.into()).map(|url| url.as_str().to_owned())
    }

    fn manual(name: &str) -> Option<String> {
        of_manual(name).map(|url| url.as_str().to_owned())
    }

    #[test]
    fn a_page_has_an_address_by_its_name() {
        assert_eq!(settings("sound").as_deref(), Some("settings://sound"));
        assert_eq!(settings("apps/documents").as_deref(), Some("settings://apps/documents"));
        let permissions = of_settings(SettingsPage::Permissions);
        assert_eq!(permissions.map(|url| url.host().to_owned()).as_deref(), Some("permissions"));
        assert_eq!(manual("service.toml(5)").as_deref(), Some("manual://5/service.toml"));
        assert_eq!(manual("useradd(8)").as_deref(), Some("manual://8/useradd"));
    }

    #[test]
    fn a_page_that_nothing_opens_is_not_called_a_site() {
        let said = |link: &str| unopened(&Url::parse(link).expect("an address"));
        assert_eq!(said("settings://apps/documents"), Text::message("dukui-link-no-settings"));
        assert_eq!(said("manual://5/service.toml"), Text::message("dukui-link-no-manual"));
        let site = Text::message("dukui-link-no-app").arg("site", "example.org".to_owned());
        assert_eq!(said("https://example.org/a"), site);
    }

    #[test]
    fn what_names_no_page_has_none() {
        for name in ["", "/apps", "apps/", "apps/../users", "apps documents", "a?b", "a@b:1"] {
            assert_eq!(settings(name), None, "{name:?}");
        }
        for name in
            ["", "useradd", "(5)", "useradd()", "../passwd(5)", "a/b(5)", "useradd(8", "a b(1)"]
        {
            assert_eq!(manual(name), None, "{name:?}");
        }
        assert_eq!(manual(&format!("{}(1)", "a".repeat(300))), None);
    }
}
