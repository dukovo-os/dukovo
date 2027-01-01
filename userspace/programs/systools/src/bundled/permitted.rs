// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's apps may do, as Settings shows and changes it (ADR
//! 1270): each app with what its manifest asks for and where that stands, a
//! permission given back or taken back, and whether an app that nobody opens
//! loses what it was allowed.
//!
//! **Who may.** Settings alone, as authd(8) started it where no other program
//! of the person's can signal it ([`adds::is_settings`]). `bundle revoke`
//! takes a permission back for anybody of the person's, and `bundle grant`
//! asks at the trusted prompt. What makes an app's reach larger here takes no
//! prompt, so Settings' word is not enough for it: the window server has to
//! have seen the person press in Settings' window just now
//! ([`super::at_use::Links::person_did`]). A program that drives Settings, an
//! AI client among them, brings no such press.
//!
//! **What is given.** What the person had refused or taken back, and what the
//! manifest of the version that is installed asks for now, if that is what they
//! saw. What an app was never answered for it asks for itself, when the person
//! can tell what it is for.
//!
//! **What ends when.** What is asked for while an app runs ends at once and the
//! app goes on. What its sandbox was built with cannot be taken from an app that
//! runs, so it is closed, or keeps it until it closes ([`When`](launchers::permitted::When)).
//!
//! When Settings shows something else than `bundle info ID`, look at `log
//! bundled`: an app whose manifest does not read is named there.

use std::collections::{BTreeSet, HashMap};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use launchers::permitted::{App, Give, Permission, Permitted, Stands, Take};
use manifest::bundle::permissions::at_use::{Kind, Said as Answered};
use manifest::bundle::permissions::{self, LIST, Tier};
use manifest::bundle::{Manifest, Request as Asked};

use super::menus::{self, Following, Follows};
use super::runs::{self, Running};
use super::{
    Shared, account, adds, asked_of, at_use, now, record, shown_words, take_away, with_manifest,
};
use crate::bundles::grants::{self, Grant, Said};
use crate::bundles::minisign::PublicKey;
use crate::bundles::protocol::Answer;
use crate::bundles::registry::Installed;
use crate::bundles::run::asks_a_person;
use crate::bundles::uses;
use crate::util;

type Listed = &'static permissions::Permission;

/// What the apps ask for, by their IDs: read once for each version, as who
/// follows looks again every few seconds.
#[derive(Default)]
struct Manifests(HashMap<String, Asks>);

/// What one version of an app asks for.
struct Asks {
    /// The digest of the version's list of files.
    list: String,
    name: String,
    asks: Vec<(Listed, Asked)>,
    /// Those that no program keeps which a person runs.
    services: Vec<&'static str>,
}

impl Asks {
    /// What `manifest` asks for of what a person decides, in the order of the
    /// list. What only an administrator gives, no app has yet.
    fn of(list: &str, manifest: &Manifest) -> Asks {
        let decided = LIST.iter().filter(|its| its.tier != Tier::Admin);
        let as_it_runs = LIST.iter().filter(|p| matches!(p.tier, Tier::FirstUse | Tier::Warning));
        Asks {
            list: list.to_owned(),
            name: manifest.name.0.clone(),
            asks: decided.filter_map(|its| Some((its, asked_of(manifest, its.name)?))).collect(),
            services: as_it_runs.map(|p| p.name).filter(|p| !asks_a_person(manifest, p)).collect(),
        }
    }

    /// Whether the person is shown `permission`. What the app's services alone
    /// keep is an administrator's to set up (`bundle`'s [`asks_a_person`]), and
    /// shows only to take back what the person `said` of it.
    fn shows(&self, permission: &str, said: &[Grant]) -> bool {
        !self.services.contains(&permission) || said.iter().any(|g| g.permission == permission)
    }
}

impl Manifests {
    /// What the version `installed` of an app of `uid`'s asks for, or none if
    /// its manifest does not read.
    fn of(&mut self, shared: &Shared, uid: u32, installed: &Installed) -> Option<&Asks> {
        let Installed { id, list, .. } = installed;
        if self.0.get(id).is_none_or(|asks| asks.list != *list) {
            // An app in the making may have been built again since it last ran.
            // It is looked at anew once that runs.
            match with_manifest(shared, uid, id) {
                Ok((_, manifest)) => {
                    self.0.insert(id.clone(), Asks::of(list, &manifest));
                }
                Err(why) => {
                    eprintln!("bundled: {id}: Settings does not show what it may do: {why}");
                    let (list, name) = (list.clone(), id.clone());
                    self.0.insert(
                        id.clone(),
                        Asks { list, name, asks: Vec::new(), services: Vec::new() },
                    );
                }
            }
        }
        self.0.get(id)
    }
}

/// The day of `seconds` since 1970 by the computer's zone; none for 0, which
/// stands for a time that is not known.
fn day(seconds: u64) -> Option<String> {
    let seconds = i64::try_from(seconds).ok().filter(|seconds| *seconds > 0)?;
    Some(util::time_text(seconds, "%Y-%m-%d", false))
}

/// Where the app `id` stands with `permission`, asked for with `asked`: by what
/// the person said for good (`grant`), and for its run (`here`).
fn stands(
    id: &str,
    permission: Listed,
    asked: &[String],
    grant: Option<&Grant>,
    here: Option<bool>,
) -> Stands {
    if let Some(given) = here {
        return if given { Stands::Once } else { Stands::Refused };
    }
    let is_kept =
        Kind::of(permission.name).is_none_or(|kind| Answered::Allow.is_for(kind.holds(id)));
    // An answer to less than it asks for now is none, as the app starts too.
    match grant.filter(|grant| grants::covers(&grant.asked, asked)).map(|grant| grant.said) {
        Some(Said::Never) => Stands::Refused,
        Some(Said::Allow) if is_kept => Stands::Allowed,
        None if matches!(permission.tier, Tier::AtInstall | Tier::Always) => Stands::Installed,
        _ => Stands::NotAsked,
    }
}

/// The app `id` with what it `asks` for, what the person `said` of it, its
/// `runs` and when it was `used`.
fn app(id: &str, asks: &Asks, said: &[Grant], runs: &[Running], used: Option<&uses::App>) -> App {
    let runs: Vec<&Running> = runs.iter().filter(|run| run.id == id).collect();
    let permission = |(listed, request): &(Listed, Asked)| {
        let name = listed.name;
        let kind = Kind::of(name);
        let grant = said.iter().find(|grant| grant.permission == name);
        let given = |run: &&Running| {
            run.here.iter().find(|(of, _)| Some(*of) == kind).map(|(_, given)| *given)
        };
        let here = runs.iter().find_map(given);
        let asked = grants::words(request);
        let stands = stands(id, listed, &asked, grant, here);
        let words = match grant {
            Some(grant) if stands == Stands::Allowed => grants::within(&grant.given, &asked),
            _ => asked,
        };
        let since = grant.filter(|_| matches!(stands, Stands::Allowed | Stands::Refused));
        let last = kind.and_then(|kind| used?.used.get(&kind));
        Permission {
            name: name.to_owned(),
            stands,
            words,
            why: request.why.as_ref().map(|why| why.0.clone()),
            since: since.and_then(|grant| day(grant.since)),
            used: last.and_then(|at| day(*at)),
            closes: !runs.is_empty() && kind.is_none() && stands.gives(),
            keeps: stands == Stands::Refused
                && runs.iter().any(|run| run.keeps.iter().any(|kept| kept == name)),
            fixed: grants::fixed(listed).map(|why| why.said().to_owned()),
        }
    };
    App {
        id: id.to_owned(),
        name: asks.name.clone(),
        runs: !runs.is_empty(),
        opened: used.and_then(|used| day(used.opened)),
        permissions: asks
            .asks
            .iter()
            .filter(|(listed, _)| asks.shows(listed.name, said))
            .map(permission)
            .collect(),
    }
}

/// What the apps that `uid` can run may do.
fn collect(shared: &Shared, uid: u32, manifests: &mut Manifests) -> Permitted {
    let installed: Vec<Installed> = {
        let registry = shared.lock();
        let made = registry.developing.apps_of(uid).map(|one| &one.app.id);
        let ids: BTreeSet<&String> =
            registry.installed.iter().map(|installed| &installed.id).chain(made).collect();
        ids.into_iter().filter_map(|id| registry.runs(uid, id).cloned()).collect()
    };
    let runs = runs::running(shared, uid);
    let uses = shared.uses.of(uid);
    let mut apps = Vec::new();
    for one in &installed {
        let Some(asks) = manifests.of(shared, uid, one) else { continue };
        let said = shared.grants().of(uid, &one.id, &one.key);
        apps.push(app(&one.id, asks, &said, &runs, uses.app_of(&one.id)));
    }
    Permitted { apps, takes_back_idle: uses.takes_back_idle() }
}

/// The document of what the apps that `uid` can run may do.
fn document(shared: &Shared, uid: u32, manifests: &mut Manifests) -> Answer {
    let (text, left_out) = collect(shared, uid, manifests).document();
    if left_out > 0 {
        eprintln!("bundled: Settings has no room for what {left_out} apps of user {uid} may do");
    }
    Answer::Document(text)
}

/// Why a program that is not Settings is refused what it asks.
fn not_settings(does: &str) -> String {
    format!("only Settings, opened from the desktop, {does} what the apps may do")
}

/// `app-permissions`: what the apps of `asker`'s may do.
///
/// # Errors
///
/// When it is not the person's Settings that asks.
pub(super) fn list(shared: &Shared, stream: &UnixStream, asker: u32) -> Result<Answer, String> {
    if !adds::is_settings(stream, asker) {
        return Err(not_settings("reads"));
    }
    Ok(document(shared, asker, &mut Manifests::default()))
}

/// The page of the permissions, which hears of each change.
pub(super) struct Page {
    following: Following,
    uid: u32,
}

/// `app-permissions follow`: keeps the connection `stream` for the page, to be
/// run once it no longer holds a request's place.
///
/// # Errors
///
/// As [`list`], and when too many follow already.
pub(super) fn follow(shared: &Shared, stream: &UnixStream, asker: u32) -> Result<Page, String> {
    if !adds::is_settings(stream, asker) {
        return Err(not_settings("reads"));
    }
    let following = menus::follows(shared, asker, Follows::Permissions, stream)?;
    Ok(Page { following, uid: asker })
}

impl Page {
    /// Sends what the apps may do, and again each time it is another, until
    /// Settings closes its side. An answer and a use are told at once. That an
    /// app closed is seen within seconds, as nothing tells bundled of it.
    pub(super) fn run(self, shared: &Arc<Shared>) {
        let Page { following, uid } = self;
        let mut manifests = Manifests::default();
        following.run_with(shared, || (document(shared, uid, &mut manifests).bytes(), None));
    }
}

/// `give-permission`: gives an app back what the person had refused it.
pub(super) fn give(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    give: &Give,
) -> Result<String, String> {
    let settings = adds::settings_process(stream, asker).ok_or_else(|| not_settings("changes"))?;
    given(shared, asker, give, || shared.links.person_did(asker, settings, give.serial))
        .inspect_err(|why| {
            let Give { id, permission, .. } = give;
            eprintln!("bundled: {id}: Settings does not give it {permission}: {why}");
        })
}

/// [`give`], for a program that is Settings. `press` says whether the person
/// pressed for it, and is asked last, as that spends the press.
fn given(
    shared: &Shared,
    asker: u32,
    give: &Give,
    press: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    let Give { id, permission, words, .. } = give;
    let listed = permissions::find(permission).ok_or("no such permission")?;
    grants::givable(listed).map_err(|why| format!("{permission}, {why}"))?;
    let (installed, manifest) = with_manifest(shared, asker, id)?;
    let request = asked_of(&manifest, permission)
        .ok_or_else(|| format!("{id} does not ask for {permission} any more"))?;
    let asked = grants::words(&request);
    if asked != *words {
        return Err(format!("{id} asks for something else since an update: look at it again"));
    }
    if stands_now(shared, asker, (id, &installed.key), listed, &asked) != Stands::Refused {
        return Err(format!("{id} was not refused {permission}: it asks for it as it needs it"));
    }
    press()?;
    runs::keep_no_more(shared, asker, id, permission);
    let user = account(asker).map_or_else(|_| format!("user {asker}"), |user| user.name);
    if at_use::may_ask_again(shared, asker, id, permission)? {
        audit!("{user} lets {id} ask for {permission} again, in Settings");
        return Ok(format!("{id} may ask for {permission} again: it is not given for good"));
    }
    let shown = shown_words(&asked);
    let grant = Grant {
        permission: permission.clone(),
        said: Said::Allow,
        since: now(),
        given: asked.clone(),
        asked,
    };
    at_use::end_here(shared, asker, id, permission);
    record(shared, asker, id, installed.key, grant)?;
    audit!("{user} gave {id} {permission}{shown}, in Settings");
    Ok(format!("gave {id} {permission}{shown}"))
}

/// Where the app `id` of `uid`'s, signed by `key`, stands with `permission`.
fn stands_now(
    shared: &Shared,
    uid: u32,
    (id, key): (&str, &PublicKey),
    permission: Listed,
    asked: &[String],
) -> Stands {
    let said = shared.grants().of(uid, id, key);
    let grant = said.iter().find(|grant| grant.permission == permission.name);
    let kind = Kind::of(permission.name);
    let runs = runs::running(shared, uid);
    let mut here = runs.iter().filter(|run| run.id == id).flat_map(|run| &run.here);
    let here = here.find(|(of, _)| Some(*of) == kind).map(|(_, given)| *given);
    stands(id, permission, asked, grant, here)
}

/// `take-permission`: takes a permission back from one app, or from each that
/// has it.
pub(super) fn take(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    take: &Take,
) -> Result<String, String> {
    if !adds::is_settings(stream, asker) {
        return Err(not_settings("changes"));
    }
    taken(shared, asker, take)
}

/// [`take`], for a program that is Settings.
fn taken(shared: &Shared, asker: u32, take: &Take) -> Result<String, String> {
    let Take { permission, when, id } = take;
    if let Some(id) = id {
        return take_away(shared, asker, id, permission, *when);
    }
    let has =
        |app: &App| app.permissions.iter().any(|its| its.name == *permission && its.stands.gives());
    let apps = collect(shared, asker, &mut Manifests::default()).apps;
    let (mut count, mut failed) = (0, Vec::new());
    for app in apps.iter().filter(|app| has(app)) {
        match take_away(shared, asker, &app.id, permission, *when) {
            Ok(_) => count += 1,
            Err(why) => failed.push(format!("{}: {why}", app.name)),
        }
    }
    if failed.is_empty() {
        Ok(format!("took {permission} away from {count} apps"))
    } else {
        Err(failed.join("; "))
    }
}

/// `take-back-idle`: whether an app that nobody opened for
/// [`uses::IDLE`] loses what it was allowed while it ran. That it keeps it
/// takes the person's press, as a permission does.
pub(super) fn idle(
    shared: &Shared,
    stream: &UnixStream,
    asker: u32,
    (on, serial): (bool, u32),
) -> Result<String, String> {
    let settings = adds::settings_process(stream, asker).ok_or_else(|| not_settings("changes"))?;
    if !on {
        shared.links.person_did(asker, settings, serial)?;
    }
    at_use::set_takes_back_idle(shared, asker, on);
    let user = account(asker).map_or_else(|_| format!("user {asker}"), |user| user.name);
    let lose = if on { "lose" } else { "keep" };
    audit!("{user}'s apps that nobody opens {lose} what they were allowed, by Settings");
    Ok(format!("apps that nobody opens {lose} what they were allowed"))
}

#[cfg(test)]
mod tests;
