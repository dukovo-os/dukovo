// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards for what the web pages that an app shows ask it for.

use dukui_actions_protocol::Digest;

use super::held::{no, yes};
use super::*;
use crate::log::Answered;
use crate::samples::scanner;

const PARTNER: &str = "https://partner.example";

fn sends(site: &str, began: &str, action: &str) -> Held {
    Held::PageCommand {
        site: site.into(),
        began: began.into(),
        action: action.into(),
        shown: words("Scan a code"),
    }
}

fn opens(site: &str, address: &str) -> Held {
    Held::PageLink { site: site.into(), address: address.into() }
}

/// The scanner, which runs.
fn runs(name: &str) -> (World, Link) {
    let mut world = World::new(name);
    world.state.catalog = catalog(vec![scanner()]);
    // No client has called it: it asks for the service by itself.
    let app = scanner();
    world.calls.app_wants(&mut world.state, &app.key, world.now);
    let link = world.app_runs(&app);
    (world, link)
}

/// The app asks as `ask`, and the person answers `answer`.
fn asked(world: &mut World, link: Link, ask: u64, held: Held, answer: Answer) {
    world.app_asks(link, ask, held);
    world.person(answer);
}

#[test]
fn a_page_s_command_has_a_card_that_names_the_site_and_the_app_each_time() {
    let (mut world, link) = runs("page-command");
    for ask in 1..=2 {
        world.app_asks(link, ask, sends(PARTNER, "scanner.scan", "scanner.scan"));
        let cards = world.cards();
        let [(card, shows, false)] = &cards[..] else { panic!("{cards:?}") };
        let consent::Client::Page { app, site } = &shows.client else { panic!("{shows:?}") };
        assert_eq!((app.name.as_str(), site.as_str()), ("Scanner", PARTNER));
        let consent::Asks::Change(change) = &shows.asks else { panic!("{shows:?}") };
        assert!(!change.relaxes && change.through.is_empty());
        // A yes that the card does not offer is for this once all the same.
        world.answer(*card, Answer::Relaxed);
        assert_eq!(world.app_is_answered(link), [(ask, yes(&words("Scan a code")))]);
    }
    let (by, what, answer) = world.cards_logged().pop().unwrap();
    assert!(matches!(by, By::Client { name, .. } if name == PARTNER));
    assert_eq!((what.as_str(), answer), ("scanner.scan: Scan a code", Answered::Relaxed));
}

#[test]
fn a_stricter_command_that_a_page_s_reached_says_through_what() {
    let (mut world, link) = runs("page-reached");
    world.app_asks(link, 1, sends(PARTNER, "scanner.tidy", "scanner.erase"));
    let (_, asks) = world.card();
    let consent::Asks::Change(change) = asks else { panic!("{asks:?}") };
    assert_eq!(change.through, "scanner.tidy");
    assert!(change.lasting);
}

#[test]
fn a_page_may_send_only_what_the_manifest_lists_for_its_site() {
    let (mut world, link) = runs("page-unlisted");
    let asks = [
        sends("https://other.example", "scanner.scan", "scanner.scan"),
        sends("https://partner.example.org", "scanner.scan", "scanner.scan"),
        sends("", "scanner.scan", "scanner.scan"),
        // Clients may call it, but no page.
        sends(PARTNER, "scanner.erase", "scanner.erase"),
        sends(PARTNER, "scanner.none", "scanner.scan"),
        sends(PARTNER, "scanner.scan", "scanner.none"),
    ];
    for (ask, held) in (1..).zip(asks) {
        world.app_asks(link, ask, held);
        assert_eq!(world.app_is_answered(link), [(ask, no(&Told::NotAllowed))], "{ask}");
    }
    assert!(world.cards().is_empty());
}

#[test]
fn a_no_for_good_holds_for_the_site_and_the_command() {
    let (mut world, link) = runs("page-never");
    asked(&mut world, link, 1, sends(PARTNER, "scanner.scan", "scanner.scan"), Answer::Never);
    world.app_is_answered(link);
    world.app_asks(link, 2, sends(PARTNER, "scanner.scan", "scanner.scan"));
    assert!(world.cards().is_empty());
    assert_eq!(world.app_is_answered(link), [(2, no(&Told::NotAllowed))]);
    // It is one of the noes that the person can take back in Settings, and
    // says nothing of another command.
    assert!(world.state.grants.list().iter().any(|one| one.client == PARTNER));
    world.app_asks(link, 3, sends(PARTNER, "scanner.tidy", "scanner.erase"));
    assert_eq!(world.cards().len(), 1);
}

#[test]
fn three_refusals_in_a_row_pause_the_site_s_cards_and_a_yes_starts_anew() {
    let (mut world, link) = runs("page-paused");
    let scan = || sends(PARTNER, "scanner.scan", "scanner.scan");
    for (ask, answer) in (1..).zip([Answer::Refused, Answer::Refused, Answer::Allowed]) {
        asked(&mut world, link, ask, scan(), answer);
    }
    for ask in 4..=6 {
        asked(&mut world, link, ask, scan(), Answer::Refused);
    }
    world.app_is_answered(link);
    world.app_asks(link, 7, scan());
    // Another site's count with them, as they are the same app's pages.
    world.app_asks(link, 8, opens("https://other.example", "https://example.org/"));
    assert!(world.cards().is_empty());
    let paused = no(&Told::Paused(MINUTE));
    assert_eq!(world.app_is_answered(link), [(7, paused.clone()), (8, paused)]);
}

#[test]
fn an_address_that_a_page_opens_by_itself_is_shown_whole() {
    let (mut world, link) = runs("page-link");
    let address = "https://example.org/?q=what+it+read";
    for (ask, site, named) in [(1, PARTNER, PARTNER), (2, "null", "")] {
        world.app_asks(link, ask, opens(site, address));
        let cards = world.cards();
        let [(card, shows, false)] = &cards[..] else { panic!("{cards:?}") };
        assert!(matches!(&shows.client, consent::Client::Page { site, .. } if site == named));
        assert_eq!(shows.asks, consent::Asks::Link { address: address.into() });
        world.answer(*card, Answer::Allowed);
        let to = Digest::of_link(address);
        assert_eq!(world.app_is_answered(link), [(ask, ToldApp::Yes { to })]);
    }
}
