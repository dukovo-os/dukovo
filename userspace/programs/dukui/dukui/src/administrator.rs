// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An administrator's work that an app of the system's asks for (ADR 1272):
//! the plan it makes, and why one was not done.
//!
//! [`Cx::as_administrator`](crate::Cx::as_administrator) hands the plan to
//! authd(8), which writes the question from it, asks the person on the
//! trusted prompt, and does that plan and no other. The calls are in
//! `cx/administrator.rs` and their work is in `runtime/administrator.rs`.
//!
//! Which program may ask, its launcher in the sealed image says
//! (`administrator` of launchers(5)). Every other program, and so each app of
//! the Store, hears [`NotAdministered::NotAllowed`], and its log says why.

use std::fmt;
use std::sync::Arc;
#[cfg(feature = "testing")]
use std::sync::Weak;

use file_work::administrator::{Ask, Came, Doing, Led, Plan, Reply, Setting, Work};
use file_work::allow::Refused;

pub use file_work::administrator::ServiceAct;

use tokio::sync::watch;

use crate::file::service::{Closer, Lasting, OpenLink, asks_authd, asks_lasting};
use crate::recording::kept::own_variants;
use crate::{Reason, Text, log};

/// What an administrator is asked to allow, whole: the question's words are
/// made of it, and nothing else is done on the yes.
///
/// ```
/// use dukui::{AdministratorPlan, ServiceAct};
///
/// let zone = AdministratorPlan::setting("time.zone", "Europe/Berlin");
/// let both = zone.and_setting("time.automatic", "true");
/// let restart = AdministratorPlan::service("sshd", ServiceAct::Restart);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdministratorPlan(Plan);

impl AdministratorPlan {
    /// The setting `key` of the whole computer becomes `value`. authd(8) lists
    /// the settings and what each takes.
    #[must_use]
    pub fn setting(key: impl Into<String>, value: impl Into<String>) -> AdministratorPlan {
        let setting = Setting { key: key.into(), value: value.into() };
        AdministratorPlan(Plan::new(Work::Settings(vec![setting])))
    }

    /// The setting `key` becomes `value` too, by the same yes: up to four, one
    /// after another, and none after one that fails.
    ///
    /// # Panics
    ///
    /// On a plan about a service, which is about nothing else.
    #[must_use]
    pub fn and_setting(
        mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> AdministratorPlan {
        let Work::Settings(settings) = &mut self.0.work else {
            panic!("a plan about a service sets nothing");
        };
        settings.push(Setting { key: key.into(), value: value.into() });
        self
    }

    /// `act` is done with the service `name`, as service(8) lists it.
    #[must_use]
    pub fn service(name: impl Into<String>, act: ServiceAct) -> AdministratorPlan {
        AdministratorPlan(Plan::new(Work::Service { name: name.into(), act }))
    }
}

/// Why an administrator's work was not done, or not all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAdministered {
    /// The person said no, or did not answer.
    Canceled,
    /// Nobody was asked: the person did nothing in the app just now that the
    /// question could come of, or is being asked something already.
    NotNow,
    /// An AI client called for it, and the person alone can have it done: a
    /// page is unlocked for no client, and nothing is changed for one where
    /// the system would show no question that names it.
    PersonOnly,
    /// The person is no administrator. They were not asked.
    NotAdministrator,
    /// The app may not ask for this. The log says why, for its developer.
    NotAllowed,
    /// The system went before it answered. Whether the work was done,
    /// [`Cx::administrators_work`](crate::Cx::administrators_work) says.
    Gone,
    /// The person said yes, and nothing was changed: why, in the system's own
    /// words.
    Failed(String),
    /// The person said yes, and only the first of several settings changed:
    /// why the next did not.
    Partly(String),
}

/// A plan that an administrator allowed in the last minutes, as
/// [`Cx::administrators_work`](crate::Cx::administrators_work) finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdministratorsWork {
    /// The plan.
    pub plan: AdministratorPlan,
    /// What came of it; none while it is done.
    pub came: Option<Result<(), NotAdministered>>,
}

/// A page of the app that an administrator unlocked with
/// [`Cx::unlock_page`](crate::Cx::unlock_page). While the app keeps it, what
/// the person changes on that page is done without a question.
///
/// Dropping the last clone locks the page: the app keeps it with what it keeps
/// of the page, so that both go as the person leaves it. The system locks it
/// too, which [`UnlockedPage::locked`] says.
#[derive(Clone)]
pub struct UnlockedPage {
    /// What closes the connection to authd; none in a test.
    open: Arc<Option<Closer>>,
    /// Closed as the page is locked again.
    lives: watch::Receiver<()>,
}

/// The end of an [`UnlockedPage`] that hears what the system does: dropped as
/// the page is locked.
#[derive(Debug)]
pub(crate) struct Lives {
    /// Its drop tells whoever waits for the end.
    #[cfg_attr(not(feature = "testing"), expect(dead_code))]
    says: watch::Sender<()>,
    /// Alive while the app keeps the page.
    #[cfg(feature = "testing")]
    page: Weak<Option<Closer>>,
}

#[cfg(feature = "testing")]
impl Lives {
    /// Whether the app keeps the page.
    pub(crate) fn is_kept(&self) -> bool {
        self.page.strong_count() > 0
    }

    /// How many tasks wait for the end: what hears of it and is none of the
    /// app's pages.
    pub(crate) fn awaited(&self) -> usize {
        self.says.receiver_count().saturating_sub(self.page.strong_count())
    }
}

impl UnlockedPage {
    /// One that `closer` locks, and the end that says that it is locked.
    pub(crate) fn new(closer: Option<Closer>) -> (UnlockedPage, Lives) {
        let (says, lives) = watch::channel(());
        let page = UnlockedPage { open: Arc::new(closer), lives };
        let lives = Lives {
            says,
            #[cfg(feature = "testing")]
            page: Arc::downgrade(&page.open),
        };
        (page, lives)
    }

    /// Whether the page is unlocked still.
    #[must_use]
    pub fn is_unlocked(&self) -> bool {
        self.lives.has_changed().is_ok()
    }

    /// Waits until the page is locked: by the system, five minutes after the
    /// last change or as the session locks, or as the app dropped it. It
    /// keeps nothing unlocked, so a task may wait for it for as long as it
    /// takes.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # use dukui::UnlockedPage;
    /// # #[derive(Commands)]
    /// # enum ClockCommand { #[command(internal)] Locked }
    /// # struct Clock { page: Option<UnlockedPage> }
    /// # impl Component for Clock {
    /// #     type Command = ClockCommand;
    /// #     fn view(&self) -> Element<ClockCommand> { Element::empty() }
    /// #     fn run(&mut self, _: ClockCommand, _: &mut Cx<Self>) {}
    /// # }
    /// # impl Clock {
    /// fn unlocked(&mut self, page: UnlockedPage, cx: &mut Cx<Self>) {
    ///     cx.spawn(page.locked(), |()| ClockCommand::Locked).latest("unlocked");
    ///     self.page = Some(page);
    /// }
    /// # }
    /// ```
    pub fn locked(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut lives = self.lives.clone();
        async move { while lives.changed().await.is_ok() {} }
    }
}

impl fmt::Debug for UnlockedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedPage").field("is_unlocked", &self.is_unlocked()).finish()
    }
}

/// Equal to its clones alone.
impl PartialEq for UnlockedPage {
    fn eq(&self, other: &UnlockedPage) -> bool {
        Arc::ptr_eq(&self.open, &other.open)
    }
}

own_variants!(NotAdministered {
    Canceled, NotNow, PersonOnly, NotAdministrator, NotAllowed, Gone;
    Failed(why), Partly(why)
});

impl crate::recording::kept::Own for AdministratorsWork {
    fn keep(&self) -> Result<serde_json::Value, crate::recording::kept::Unkept> {
        let came = match &self.came {
            None => serde_json::Value::Null,
            Some(Ok(())) => "done".into(),
            Some(Err(why)) => serde_json::json!({ "not": why.keep()? }),
        };
        let plan = serde_json::to_value(&self.plan.0).unwrap_or_default();
        Ok(serde_json::json!({ "plan": plan, "came": came }))
    }

    fn back(from: &serde_json::Value) -> Option<AdministratorsWork> {
        let plan = serde_json::from_value(from.get("plan")?.clone()).ok()?;
        let came = match from.get("came")? {
            serde_json::Value::Null => None,
            serde_json::Value::String(_) => Some(Ok(())),
            not => Some(Err(crate::recording::kept::Own::back(not.get("not")?)?)),
        };
        Some(AdministratorsWork { plan: AdministratorPlan(plan), came })
    }
}

impl From<Refused> for NotAdministered {
    fn from(why: Refused) -> NotAdministered {
        match why {
            Refused::Canceled => NotAdministered::Canceled,
            Refused::NoPress | Refused::Busy | Refused::NoScreen => NotAdministered::NotNow,
            Refused::PersonOnly => NotAdministered::PersonOnly,
            Refused::NotAdministrator => NotAdministered::NotAdministrator,
            Refused::NotAllowed => not_allowed(&format_args!(
                "the launcher of this program in the system's image does not name such work \
                 (`administrator` of launchers(5)), and no app of the Store can have it done"
            )),
            Refused::Unclear(why) => not_allowed(&format_args!("authd does not take it: {why}")),
            Refused::TooLong => not_allowed(&format_args!(
                "it is more than one question can show: at most four settings, with short values"
            )),
            Refused::Failed(why) => NotAdministered::Failed(why),
            Refused::Kept { .. } | Refused::Changed => {
                not_allowed(&format_args!("authd took it for a job with files"))
            }
        }
    }
}

/// What authd says came of a plan, as the app hears it.
fn came_to(came: Came) -> Result<(), NotAdministered> {
    match came {
        Came::Done => Ok(()),
        Came::Failed { after: 0, why } => Err(NotAdministered::Failed(why)),
        Came::Failed { why, .. } => Err(NotAdministered::Partly(why)),
    }
}

/// Says to the developer why the app may not have it done.
pub(crate) fn not_allowed(why: &dyn fmt::Display) -> NotAdministered {
    log::info(format_args!("an administrator's work was not asked for: {why}"));
    NotAdministered::NotAllowed
}

/// Has authd ask for `plan` after what `led` says, and waits until it is
/// done. `link` takes the question away when nobody waits for the answer.
pub(crate) fn done(
    plan: &AdministratorPlan,
    led: Led,
    link: &OpenLink,
) -> Result<(), NotAdministered> {
    match reply(&Ask::Do { plan: plan.0.clone(), led }, link)? {
        Reply::Came(came) => came_to(came),
        Reply::Work(_) | Reply::Unlocked => Err(gone(&"it answered another question")),
    }
}

/// Has authd ask for the lease of `page` after the person's act `serial`: the
/// page, and what waits until it is locked.
pub(crate) fn unlocked(
    page: &str,
    serial: u32,
    link: &OpenLink,
) -> Result<(UnlockedPage, impl FnOnce() + use<>), NotAdministered> {
    let ask = Ask::Unlock { page: page.to_owned(), led: Led::Press(serial) };
    let (said, lasting) = asks_lasting(&ask.request(), link).map_err(|error| gone(&error))?;
    match Reply::read(&said)? {
        Reply::Unlocked => {
            // Whoever canceled it wants no page unlocked.
            let closer = link.lasts().ok_or(NotAdministered::Canceled)?;
            let (page, lives) = UnlockedPage::new(Some(closer));
            Ok((page, move || waits(lasting, lives)))
        }
        Reply::Came(_) | Reply::Work(_) => Err(gone(&"it answered another question")),
    }
}

/// Waits until authd or the app ends the lease `lasting`, which `lives` says
/// then.
fn waits(lasting: Lasting, lives: Lives) {
    lasting.wait();
    drop(lives);
}

/// The plans of this app that authd does or did in the last minutes.
pub(crate) fn work(link: &OpenLink) -> Result<Vec<AdministratorsWork>, NotAdministered> {
    let found = |Doing { plan, came }| AdministratorsWork {
        plan: AdministratorPlan(plan),
        came: came.map(came_to),
    };
    match reply(&Ask::Look, link)? {
        Reply::Work(work) => Ok(work.into_iter().map(found).collect()),
        Reply::Came(_) | Reply::Unlocked => Err(gone(&"it answered another question")),
    }
}

fn reply(ask: &Ask, link: &OpenLink) -> Result<Reply, NotAdministered> {
    let line = asks_authd(&ask.request(), link).map_err(|error| gone(&error))?;
    Reply::read(&line).map_err(NotAdministered::from)
}

fn gone(why: &dyn fmt::Display) -> NotAdministered {
    log::info(format_args!("authd did not say what came of an administrator's work: {why}"));
    NotAdministered::Gone
}

impl Reason for NotAdministered {
    fn reason(&self) -> Text {
        let with = |message, why: &String| Text::message(message).arg("why", why.clone());
        Text::message(match self {
            NotAdministered::Canceled => "dukui-administrator-canceled",
            NotAdministered::NotNow => "dukui-administrator-not-now",
            NotAdministered::PersonOnly => "dukui-administrator-person-only",
            NotAdministered::NotAdministrator => "dukui-administrator-none",
            NotAdministered::NotAllowed => "dukui-administrator-not-allowed",
            NotAdministered::Gone => "dukui-administrator-gone",
            NotAdministered::Failed(why) => return with("dukui-administrator-failed", why),
            NotAdministered::Partly(why) => return with("dukui-administrator-partly", why),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::kept::Own;

    #[test]
    fn each_refusal_of_authds_is_one_that_the_app_can_say() {
        for (refused, not) in [
            (Refused::Canceled, NotAdministered::Canceled),
            (Refused::NoPress, NotAdministered::NotNow),
            (Refused::Busy, NotAdministered::NotNow),
            (Refused::NoScreen, NotAdministered::NotNow),
            (Refused::PersonOnly, NotAdministered::PersonOnly),
            (Refused::NotAdministrator, NotAdministered::NotAdministrator),
            (Refused::NotAllowed, NotAdministered::NotAllowed),
            (Refused::Unclear("x".into()), NotAdministered::NotAllowed),
            (Refused::TooLong, NotAdministered::NotAllowed),
            (Refused::Failed("x".into()), NotAdministered::Failed("x".into())),
        ] {
            assert_eq!(NotAdministered::from(refused), not);
            assert_eq!(NotAdministered::back(&not.keep().unwrap()), Some(not));
        }
        let half = came_to(Came::Failed { after: 1, why: "x".into() });
        assert_eq!(half, Err(NotAdministered::Partly("x".into())));
    }

    #[test]
    fn work_that_is_found_is_the_same_in_a_recording() {
        let plan = AdministratorPlan::setting("time.zone", "UTC");
        let gone = NotAdministered::Gone;
        for came in [None, Some(Ok(())), Some(Err(gone))] {
            let work = AdministratorsWork { plan: plan.clone(), came };
            assert_eq!(AdministratorsWork::back(&work.keep().unwrap()), Some(work));
        }
    }
}
