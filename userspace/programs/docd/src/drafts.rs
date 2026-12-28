// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was never saved, as each app says it: the text that is in an editor
//! and in no file. The app has it in its own folder; docd has the list, so
//! that the person finds all of it in Settings and can delete there what
//! they do not want. The app deletes that the next time it says what it has.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use file_work::plan::Moment;
use file_work::versions::{DRAFTS_MAX, Draft, Drafted};
use serde::{Deserialize, Serialize};

use crate::kept::Changed;
use crate::who::AppKey;

/// What one app has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Has {
    /// Its drafts, the one that was changed last first.
    drafts: Vec<Draft>,
    /// Those that the person deleted and the app may still have: their IDs,
    /// and when each was changed last. One that was changed since is there
    /// again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    dropped: BTreeMap<String, Moment>,
}

/// The lists of all apps. Every thread of docd that needs them has them.
#[derive(Clone, Debug)]
pub struct Drafts {
    apps: Arc<Mutex<BTreeMap<AppKey, Has>>>,
    /// Told of each app whose list is to be written down.
    changed: Sender<Changed>,
}

impl Drafts {
    /// The lists that were written `down`. `changed` hears of each that is to
    /// be written down again.
    #[must_use]
    pub fn new(down: BTreeMap<AppKey, Has>, changed: Sender<Changed>) -> Drafts {
        Drafts { apps: Arc::new(Mutex::new(down)), changed }
    }

    fn apps(&self) -> MutexGuard<'_, BTreeMap<AppKey, Has>> {
        self.apps.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is to be written down of an app; none if it has no draft.
    #[must_use]
    pub fn to_write(&self, key: &AppKey) -> Option<Has> {
        self.apps().get(key).filter(|has| **has != Has::default()).cloned()
    }

    /// Takes that the app with this key has `drafts` and no others, and gives
    /// the IDs of those among them that the person deleted.
    #[must_use]
    pub fn set(&self, key: &AppKey, mut drafts: Vec<Draft>) -> Vec<String> {
        let mut apps = self.apps();
        let has = apps.entry(key.clone()).or_default();
        let before = has.clone();
        let is_as_it_was = |draft: &Draft, seen: &Moment| draft.changed <= *seen;
        has.dropped.retain(|id, seen| {
            drafts.iter().any(|draft| draft.id == *id && is_as_it_was(draft, seen))
        });
        drafts.retain(|draft| !has.dropped.contains_key(&draft.id));
        drafts.sort_by_key(|draft| Reverse(draft.changed));
        drafts.truncate(DRAFTS_MAX);
        has.drafts = drafts;
        let dropped = has.dropped.keys().cloned().collect();
        let is_other = *has != before;
        drop(apps);
        if is_other {
            self.changed(key);
        }
        dropped
    }

    /// The drafts of all apps, the one that was changed last first.
    #[must_use]
    pub fn all(&self) -> Vec<Drafted> {
        let apps = self.apps();
        let drafts = apps.iter().flat_map(|(key, has)| {
            has.drafts.iter().map(|draft| Drafted {
                app: key.id.clone(),
                key: key.key.clone(),
                draft: draft.clone(),
            })
        });
        let mut drafts: Vec<Drafted> = drafts.collect();
        drafts.sort_by_key(|drafted| Reverse(drafted.draft.changed));
        drafts
    }

    /// Takes that the person deleted the draft `id` of the app with the ID
    /// `app` and the publisher's key `of`; of each with that ID if none is
    /// said.
    pub fn drop_one(&self, app: &str, of: Option<&str>, id: &str) {
        let is_it = |key: &AppKey| key.id == app && of.is_none_or(|of| key.key == of);
        let mut changed = Vec::new();
        for (key, has) in self.apps().iter_mut().filter(|(key, _)| is_it(key)) {
            let gone = has.drafts.extract_if(.., |draft| draft.id == id).last();
            if let Some(gone) = gone {
                has.dropped.insert(gone.id, gone.changed);
                changed.push(key.clone());
            }
        }
        changed.iter().for_each(|key| self.changed(key));
    }

    fn changed(&self, key: &AppKey) {
        // Nobody writes any more once docd ends.
        let _ = self.changed.send(Changed::Drafts(key.clone()));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::mpsc::channel;

    use file_work::plan::Moment;
    use file_work::versions::{DRAFTS_MAX, Draft};

    use super::Drafts;
    use crate::who::AppKey;

    fn draft(id: &str, changed: i64) -> Draft {
        let title = format!("Untitled {id}");
        Draft { id: id.into(), title, detail: String::new(), changed: Moment(changed, 0) }
    }

    #[test]
    fn a_draft_that_the_person_deletes_is_the_apps_to_delete() {
        let (changed, hears) = channel();
        let drafts = Drafts::new(BTreeMap::new(), changed);
        let key = |id: &str, key: &str| AppKey { id: id.into(), key: key.into() };
        let (one, two) = (key("org.one", "k"), key("org.two", "k"));
        let none: Vec<String> = Vec::new();
        assert_eq!(drafts.set(&one, vec![draft("a", 1), draft("b", 3)]), none);
        assert_eq!(drafts.set(&two, vec![draft("a", 2)]), none);
        let all = || -> Vec<(String, String)> {
            drafts.all().into_iter().map(|one| (one.app, one.draft.id)).collect()
        };
        let named = |app: &str, id: &str| (app.to_owned(), id.to_owned());
        assert_eq!(all(), [named("org.one", "b"), named("org.two", "a"), named("org.one", "a")]);
        assert_eq!(hears.try_iter().count(), 2);
        drafts.drop_one("org.one", Some("k"), "a");
        drafts.drop_one("org.one", Some("k"), "x");
        assert_eq!(hears.try_iter().count(), 1);
        assert_eq!(all(), [named("org.one", "b"), named("org.two", "a")]);
        // The app is told as long as it still has it, and not of others'.
        let has = vec![draft("a", 1), draft("b", 3)];
        assert_eq!(drafts.set(&two, vec![draft("a", 2)]), none);
        assert_eq!(drafts.set(&one, has.clone()), ["a"]);
        assert_eq!(drafts.set(&one, has), ["a"]);
        assert_eq!(all().len(), 2);
        // The person went on with it meanwhile: it is not to go.
        assert_eq!(drafts.set(&one, vec![draft("a", 4), draft("b", 3)]), none);
        assert_eq!(all()[0], named("org.one", "a"));
        drafts.drop_one("org.one", None, "a");
        assert_eq!(drafts.set(&one, vec![draft("b", 3)]), none);
        assert_eq!(drafts.set(&one, Vec::new()), none);
        assert_eq!((drafts.to_write(&one), all().len()), (None, 1));
    }

    #[test]
    fn a_draft_of_one_app_is_not_that_of_another_with_its_id() {
        let (changed, _hears) = channel();
        let drafts = Drafts::new(BTreeMap::new(), changed);
        let [one, other] = ["k", "l"].map(|key| AppKey { id: "org.one".into(), key: key.into() });
        for key in [&one, &other] {
            assert!(drafts.set(key, vec![draft("a", 1)]).is_empty());
        }
        let keys = || drafts.all().into_iter().map(|one| one.key).collect::<Vec<_>>();
        drafts.drop_one("org.one", Some("k"), "a");
        assert_eq!(keys(), ["l"]);
        // Who names no publisher means all of them.
        drafts.drop_one("org.one", None, "a");
        assert!(keys().is_empty());
    }

    #[test]
    fn no_list_grows_for_ever() {
        let (changed, _hears) = channel();
        let drafts = Drafts::new(BTreeMap::new(), changed);
        let one = AppKey { id: "org.one".into(), key: "k".into() };
        let many = (0..DRAFTS_MAX as i64 + 9).map(|at| draft(&at.to_string(), at)).collect();
        assert!(drafts.set(&one, many).is_empty());
        let all = drafts.all();
        assert_eq!((all.len(), all.last().unwrap().draft.id.as_str()), (DRAFTS_MAX, "9"));
    }
}
