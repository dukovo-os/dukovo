// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The addresses of the pages of Settings, of the manual and of the system's
//! tools, which open as links do: `settings://apps/documents`,
//! `manual://5/service.toml` and `tool://monitor`. The
//! system starts the program that shows them, so an app needs no right to
//! start one. When no page opens, the log says whether the system has a
//! program for such links.

use file_work::apps;

use super::SettingsPage;
use crate::{Text, Url};

/// The most bytes of a page's name.
const NAME_MOST: usize = 200;

/// How many letters the person reads of a name that is no page's.
const TOLD: usize = 60;

/// The address of the page `page` of Settings, if it names one.
pub(super) fn of_settings(page: &SettingsPage) -> Option<Url> {
    let name = match page {
        SettingsPage::Permissions => "permissions",
        SettingsPage::Named(name) => name,
    };
    // The first part stands where a site has its name, and `sound@home` would
    // be one's with an account before it.
    let is_page = name.len() <= NAME_MOST
        && name.split('/').all(is_name)
        && name.split('/').next().is_some_and(is_plain);
    Url::parse(&format!("settings://{name}")).ok().filter(|_| is_page)
}

/// The address of the page `page` of the manual, if it is a name with a
/// section, as `service.toml(5)` and `File::Find(3pm)` are.
pub(super) fn of_manual(page: &str) -> Option<Url> {
    let (name, section) = page.strip_suffix(')')?.rsplit_once('(')?;
    let is_page = page.len() <= NAME_MOST && is_name(name) && is_plain(section);
    Url::parse(&format!("manual://{section}/{name}")).ok().filter(|_| is_page)
}

/// The address of the page of Help `page`: a page of the manual named with
/// its section, or a topic of Help by its name, as `backups`.
pub(crate) fn help_address(page: &str) -> Option<Url> {
    of_manual(page).or_else(|| {
        let is_topic = page.len() <= NAME_MOST && is_name(page) && !page.contains(['(', ')']);
        let section = apps::TOPIC;
        Url::parse(&format!("manual://{section}/{page}")).ok().filter(|_| is_topic)
    })
}

/// The address of the system's tool `name`, if it is one that apps open.
pub(super) fn of_tool(name: &str) -> Option<Url> {
    let is_tool = apps::TOOLS.contains(&name);
    Url::parse(&format!("tool://{name}")).ok().filter(|_| is_tool)
}

/// The page that `link` is the address of, as docd is asked for it; `None`
/// for a link that is an app's to open.
pub(crate) fn page_of(link: &str) -> Option<apps::Page> {
    if let Some(name) = link.strip_prefix("settings://") {
        return Some(apps::Page::Settings(name.to_owned()));
    }
    if let Some(name) = link.strip_prefix("tool://") {
        return Some(apps::Page::Tool(name.to_owned()));
    }
    let (section, name) = link.strip_prefix("manual://")?.split_once('/')?;
    Some(apps::Page::Manual { name: name.to_owned(), section: section.to_owned() })
}

/// What the person is told when nothing opens `link`.
pub(crate) fn unopened(link: &Url) -> Text {
    match link.scheme() {
        "settings" => Text::message("dukui-link-no-settings"),
        "manual" => Text::message("dukui-link-no-manual"),
        "tool" => Text::message("dukui-link-no-tool"),
        _ => Text::message("dukui-link-no-app").arg("site", link.host().to_owned()),
    }
}

/// What the person is told when `page` names no page of the manual: an app
/// may have the name from the person or from a file.
pub(super) fn no_manual(page: &str) -> Text {
    let mut told: String = page.chars().take(TOLD).collect();
    if told.len() < page.len() {
        told.push('…');
    }
    Text::message("dukui-link-no-page").arg("page", told)
}

/// Whether `text` can stand in the path of an address as it is, and not for
/// the folder above.
fn is_name(text: &str) -> bool {
    let is_of_name = |c: char| c.is_ascii_alphanumeric() || "-._+@:".contains(c);
    text.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && text.chars().all(is_of_name)
}

/// Whether `text` can stand where an address has a site's name.
fn is_plain(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c))
}

#[cfg(test)]
mod tests {
    use file_work::apps;

    use super::{SettingsPage, no_manual, of_manual, of_settings, of_tool, page_of, unopened};
    use crate::{Text, Url};

    fn settings(name: &'static str) -> Option<String> {
        of_settings(&name.into()).map(|url| url.as_str().to_owned())
    }

    fn manual(name: &str) -> Option<String> {
        of_manual(name).map(|url| url.as_str().to_owned())
    }

    #[test]
    fn a_page_has_an_address_by_its_name() {
        assert_eq!(settings("sound").as_deref(), Some("settings://sound"));
        assert_eq!(settings("apps/documents").as_deref(), Some("settings://apps/documents"));
        let app = "settings://apps/installed/org.example.water@2/general";
        assert_eq!(settings(&app["settings://".len()..]).as_deref(), Some(app));
        let permissions = of_settings(&SettingsPage::Permissions);
        assert_eq!(permissions.map(|url| url.host().to_owned()).as_deref(), Some("permissions"));
        assert_eq!(manual("service.toml(5)").as_deref(), Some("manual://5/service.toml"));
        assert_eq!(manual("useradd(8)").as_deref(), Some("manual://8/useradd"));
        assert_eq!(manual("getty@.service(8)").as_deref(), Some("manual://8/getty@.service"));
        assert_eq!(manual("_exit(2)").as_deref(), Some("manual://2/_exit"));
        assert_eq!(manual("File::Find(3pm)").as_deref(), Some("manual://3pm/File::Find"));
    }

    #[test]
    fn a_name_made_at_run_time_is_held_to_the_same_rule() {
        let made = |name: &str| of_settings(&name.to_owned().into());
        assert_eq!(
            made("storage").map(|url| url.as_str().to_owned()).as_deref(),
            Some("settings://storage")
        );
        assert_eq!(made("../users"), None);
        assert_eq!(made("sound@home"), None);
    }

    #[test]
    fn a_tool_has_an_address_when_it_is_one_that_apps_open() {
        let monitor = of_tool("monitor").expect("a tool");
        assert_eq!(monitor.as_str(), "tool://monitor");
        assert_eq!(page_of("tool://monitor"), Some(apps::Page::Tool("monitor".into())));
        assert_eq!(of_tool("terminal"), None);
        assert_eq!(of_tool("monitor/x"), None);
    }

    #[test]
    fn a_page_that_nothing_opens_is_not_called_a_site() {
        let said = |link: &str| unopened(&Url::parse(link).expect("an address"));
        assert_eq!(said("settings://apps/documents"), Text::message("dukui-link-no-settings"));
        assert_eq!(said("manual://5/service.toml"), Text::message("dukui-link-no-manual"));
        assert_eq!(said("tool://monitor"), Text::message("dukui-link-no-tool"));
        let site = Text::message("dukui-link-no-app").arg("site", "example.org".to_owned());
        assert_eq!(said("https://example.org/a"), site);
    }

    #[test]
    fn what_names_no_page_has_none() {
        for name in [
            "",
            "/apps",
            "apps/",
            "apps/../users",
            "apps documents",
            "a?b",
            "a@b:1",
            "a@b",
            "a:1",
            "apps%2f..",
            "apps\n",
        ] {
            assert_eq!(settings(name), None, "{name:?}");
        }
        for name in [
            "",
            "useradd",
            "(5)",
            "useradd()",
            "../passwd(5)",
            "a/b(5)",
            "useradd(8",
            "a b(1)",
            "a%2fb(5)",
            "a\n(5)",
            "a(5@b)",
            "a(5:1)",
        ] {
            assert_eq!(manual(name), None, "{name:?}");
        }
        assert_eq!(manual(&format!("{}(1)", "a".repeat(10_000))), None);
    }

    #[test]
    fn a_long_name_that_is_no_page_s_is_told_in_short() {
        let told = |page: &str| no_manual(page);
        let of = |page: &str| Text::message("dukui-link-no-page").arg("page", page.to_owned());
        assert_eq!(told("useradd"), of("useradd"));
        assert_eq!(told(&"ä".repeat(10_000)), of(&format!("{}…", "ä".repeat(60))));
    }
}
