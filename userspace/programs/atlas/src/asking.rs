// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the drives are asked for and have not done yet: to be ejected, to
//! open, to be called something else.
//!
//! An eject may take minutes, since the drive first writes what it still has
//! to get, and may be asked for ahead, for when the work on the drive is
//! done. It goes on when the window is closed that asked for it, so all of it
//! is kept for all windows ([`Common`](crate::common::Common)). What comes
//! of it is told by the window that it was asked from, and with a
//! notification if that is closed.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

use dukui::{Text, t};
use file_kit::drives::Drive;
use file_kit::work::Jobs;
use file_work::ask::Row;
use file_work::drives::{Ask, Refused};
use file_work::is_in;

/// Tells a window that asks something of drives from the others.
#[derive(Debug, Default)]
pub struct Asker(Arc<()>);

impl Asker {
    /// What to ask by.
    #[must_use]
    pub fn by(&self) -> By {
        By(Arc::downgrade(&self.0))
    }
}

/// The window that asked, which may be closed since.
#[derive(Clone, Debug)]
pub struct By(Weak<()>);

impl By {
    /// Whether the window is still open.
    #[must_use]
    pub fn is_there(&self) -> bool {
        self.0.strong_count() > 0
    }
}

impl PartialEq for By {
    fn eq(&self, other: &By) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for By {}

impl Hash for By {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.as_ptr().hash(state);
    }
}

/// One thing asked of a drive.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// What.
    pub ask: Ask,
    /// The window it was asked from.
    pub by: By,
    /// How far it is.
    pub at: At,
}

impl Asked {
    /// Whether it ejects its drive, or will.
    fn ejects(&self) -> bool {
        matches!(self.ask, Ask::Eject { .. }) && !matches!(self.at, At::Refused(_))
    }
}

/// How far something is that a drive was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    /// It begins once no work runs in the folder with this path, the
    /// drive's.
    AfterWork(String),
    /// The drive's Trash is emptied first.
    AfterEmptying,
    /// It is being done.
    UnderWay,
    /// It was refused, which no window has said yet.
    Refused(Refused),
}

/// All that is asked, one thing for each drive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asking {
    all: Vec<Asked>,
}

/// The name of the drive that `ask` is about.
#[must_use]
pub fn name(ask: &Ask) -> &str {
    match ask {
        Ask::Eject { name }
        | Ask::Unlock { name }
        | Ask::Rename { name, .. }
        | Ask::Everyone { name, .. } => name,
    }
}

impl Asking {
    /// Notes `asked`, in place of what its drive was asked for before.
    pub fn note(&mut self, asked: Asked) {
        self.let_go(name(&asked.ask));
        self.all.push(asked);
    }

    /// What the drive `drive` is asked for.
    #[must_use]
    pub fn of(&self, drive: &str) -> Option<&Asked> {
        self.all.iter().find(|asked| name(&asked.ask) == drive)
    }

    /// Whether the drive `drive` is being ejected, or will be.
    #[must_use]
    pub fn ejects(&self, drive: &str) -> bool {
        self.of(drive).is_some_and(Asked::ejects)
    }

    /// Whether a drive is being ejected, or will be.
    #[must_use]
    pub fn any_eject(&self) -> bool {
        self.all.iter().any(Asked::ejects)
    }

    /// What to know of the drive `drive` while it is on its way out: it can
    /// be pulled out only once it is gone from the list.
    #[must_use]
    pub fn on_its_way(&self, drive: &str) -> Option<Text> {
        let asked = self.of(drive).filter(|asked| matches!(asked.ask, Ask::Eject { .. }))?;
        Some(match asked.at {
            At::AfterWork(_) => t!("atlas-eject-after-work"),
            At::AfterEmptying => t!("atlas-eject-after-emptying"),
            At::UnderWay => t!("atlas-eject-under-way"),
            At::Refused(_) => return None,
        })
    }

    /// Forgets what the drive `drive` is asked for.
    pub fn let_go(&mut self, drive: &str) {
        self.all.retain(|asked| name(&asked.ask) != drive);
    }

    /// What was refused to the window that asks as `asker`.
    #[must_use]
    pub fn refused(&self, asker: &Asker) -> Option<(&Ask, &Refused)> {
        self.all.iter().find_map(|asked| match &asked.at {
            At::Refused(why) if asked.by == asker.by() => Some((&asked.ask, why)),
            _ => None,
        })
    }

    /// Those that waited for work which `jobs` no longer has.
    #[must_use]
    pub fn whose_work_ended(&self, jobs: &Jobs) -> Vec<Asked> {
        let ended = |asked: &&Asked| match &asked.at {
            At::AfterWork(place) => work_on(place, jobs).next().is_none(),
            _ => false,
        };
        self.all.iter().filter(ended).cloned().collect()
    }
}

/// The work under way with something in the folder at `place`.
pub fn work_on<'a>(place: &'a str, jobs: &'a Jobs) -> impl Iterator<Item = &'a Row> {
    let on_it = move |path: &Option<String>| path.as_deref().is_some_and(|path| is_in(path, place));
    jobs.under_way().filter(move |row| on_it(&row.doing.from) || on_it(&row.doing.to))
}

/// The work under way on `drive`.
pub fn work_on_drive<'a>(drive: &'a Drive, jobs: &'a Jobs) -> impl Iterator<Item = &'a Row> {
    drive.path().into_iter().flat_map(|place| work_on(place, jobs))
}

#[cfg(test)]
mod tests {
    use file_kit::work::{Jobs, JobsNews};
    use file_work::ask::{Doing, Row, State};
    use file_work::drives::{Ask, Refused};
    use file_work::plan::{Act, Moment};

    use super::{Asked, Asker, Asking, At};

    fn eject(asker: &Asker, name: &str, at: At) -> Asked {
        Asked { ask: Ask::Eject { name: name.into() }, by: asker.by(), at }
    }

    fn copy(to: &str, state: State) -> Row {
        let doing = Doing {
            id: 7,
            act: Act::Copy,
            count: 1,
            first: "a".into(),
            from: Some("/users/dana".into()),
            to: Some(to.into()),
            client: None,
        };
        Row {
            doing,
            back: false,
            administrator: false,
            check: false,
            began: Moment::default(),
            state,
            progress: None,
            left: 0,
        }
    }

    #[test]
    fn a_drive_is_asked_for_one_thing() {
        let (mut asking, asker) = (Asking::default(), Asker::default());
        asking.note(eject(&asker, "SANDISK", At::UnderWay));
        assert!(asking.ejects("SANDISK") && !asking.ejects("CARD") && asking.any_eject());
        asking.note(eject(&asker, "SANDISK", At::Refused(Refused::Gone)));
        assert!(!asking.ejects("SANDISK") && !asking.any_eject());
        assert_eq!(asking.refused(&Asker::default()), None);
        let (_, why) = asking.refused(&asker).unwrap();
        assert_eq!(*why, Refused::Gone);
        asking.let_go("SANDISK");
        assert_eq!(asking, Asking::default());
    }

    #[test]
    fn an_eject_waits_for_the_work_on_its_drive_alone() {
        let mut asking = Asking::default();
        let after = At::AfterWork("/volumes/SANDISK".into());
        asking.note(eject(&Asker::default(), "SANDISK", after));
        let mut jobs = Jobs::default();
        let rows = |to, state| JobsNews::All(vec![copy(to, state)]);
        jobs.hear(rows("/volumes/SANDISK/trips", State::Running));
        assert_eq!(asking.whose_work_ended(&jobs), []);
        jobs.hear(rows("/volumes/SANDISK 2", State::Running));
        assert_eq!(asking.whose_work_ended(&jobs).len(), 1);
        jobs.hear(rows("/volumes/SANDISK/trips", State::CutOff));
        assert_eq!(asking.whose_work_ended(&jobs).len(), 1);
    }
}
