// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the playing of a recording goes: how far, and what ended it.

use std::fmt;

use super::batch::Told;
use super::kept::Unfit;

/// What the app does while it plays a recording.
#[derive(Debug, Default)]
pub(crate) struct Player {
    /// The playing ends once this many commands ran.
    pub(crate) until: Option<usize>,
    /// The first check number the app did not come to, by the count of
    /// commands it stands after.
    pub(crate) differs: Option<usize>,
    /// The playing ended, and the app stays as it was then
    /// ([`Runtime::stand_still`](crate::runtime::Runtime::stand_still)).
    pub(crate) stands: bool,
}

/// As what an app goes on that played a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GoesOn {
    /// As the next version of the app that left the recording: it has that
    /// one's files, and hears the machine it runs on.
    AsNext,
    /// As an app of its own, for the recording may be of another computer
    /// and another day: the stored files that are there hold what the
    /// recording knows nothing of, and are never written.
    Apart,
    /// As a test's app: what surrounded the app that was recorded stays,
    /// for the test says of nothing else what it is.
    #[cfg(any(test, feature = "testing"))]
    InTest,
}

/// What of a recording does not fit the app as it is now, which ends the
/// playing before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Misfit {
    /// The command of this name is another now.
    Command(String, Unfit),
    /// The command of this name carried something of a type that no
    /// recording holds, or that these words say.
    Lost(String, String),
    /// The app has no component or model of this type where this command
    /// needs one.
    NoOne(String, String),
    /// The command of this name spawned no such task.
    NoTask(String),
    /// The app did not ask what this command answers.
    NotAsked(String),
    /// The app has no such window.
    NoWindow,
    /// All of it fits, and the app that was recorded did more than a
    /// recording holds.
    NoRoom,
}

/// The name of the command `id` in the app's code, as far as its ID tells:
/// `AddNote` of `library.add-note`.
fn in_code(id: &str) -> String {
    let words = id.rsplit('.').next().unwrap_or(id).split(['-', '_']);
    let capital = |word: &str| {
        let mut letters = word.chars();
        letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect::<String>()
        })
    };
    words.map(capital).collect()
}

impl Misfit {
    pub(crate) fn command(told: &Told, why: Unfit) -> Misfit {
        Misfit::Command(in_code(&told.id), why)
    }

    pub(crate) fn lost(told: &Told, kind: &str) -> Misfit {
        Misfit::Lost(in_code(&told.id), kind.to_owned())
    }

    pub(crate) fn no_one(kind: &str, told: Option<&Told>) -> Misfit {
        match told {
            Some(told) => Misfit::NoOne(kind.to_owned(), in_code(&told.id)),
            None => Misfit::NoOne(kind.to_owned(), String::new()),
        }
    }

    pub(crate) fn no_task(spawned: &str) -> Misfit {
        Misfit::NoTask(in_code(spawned))
    }

    pub(crate) fn not_asked(told: &Told) -> Misfit {
        Misfit::NotAsked(in_code(&told.id))
    }
}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Misfit::Command(name, Unfit::NoCommand) => write!(f, "there is no `{name}` any more"),
            Misfit::Command(name, Unfit::Missing(_)) => write!(f, "`{name}` takes one thing more"),
            Misfit::Command(name, Unfit::Other) => write!(f, "`{name}` takes something else now"),
            Misfit::Lost(name, words) if words.starts_with("a ") => {
                write!(f, "`{name}` carried {words}, which no recording holds")
            }
            Misfit::Lost(name, kind) => {
                write!(f, "`{name}` carried a `{kind}`, which no recording holds")
            }
            Misfit::NoOne(kind, name) if name.is_empty() => {
                write!(f, "there is no such `{kind}` any more")
            }
            Misfit::NoOne(kind, name) => {
                write!(f, "there is no such `{kind}` to run `{name}`")
            }
            Misfit::NoTask(name) => write!(f, "`{name}` did not spawn that task"),
            Misfit::NotAsked(name) => write!(f, "nothing asked for what `{name}` answers"),
            Misfit::NoWindow => f.write_str("there is no such window any more"),
            Misfit::NoRoom => f.write_str("the recording had no room for what came after"),
        }
    }
}

/// Says how far a [`Recording`](super::Recording) was played, and why not
/// further, in words as `dukovo run --watch` shows them: "Kept up to step 214
/// of 230: `AddNote` takes one thing more".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Played {
    pub(crate) steps: usize,
    pub(crate) of: usize,
    pub(crate) misfit: Option<Misfit>,
    pub(crate) differs: Option<usize>,
}

impl Played {
    /// How many commands ran.
    #[must_use]
    pub fn steps(&self) -> usize {
        self.steps
    }

    /// Why the rest of it was not played, in words.
    pub(crate) fn misfit(&self) -> Option<String> {
        self.misfit.as_ref().map(ToString::to_string)
    }

    /// Whether the whole recording was played, and the app went the way it
    /// went then as far as the check numbers tell.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.misfit.is_none() && self.differs.is_none() && self.steps == self.of
    }

    /// The count of commands after which the app is known to have gone
    /// another way than it did then, as one does that reads the clock or
    /// draws random numbers by itself and not through `cx`.
    #[must_use]
    pub fn differs_from(&self) -> Option<usize> {
        self.differs
    }
}

impl fmt::Display for Played {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Played { steps, of, misfit, differs } = self;
        match misfit {
            Some(why) => write!(f, "Kept up to step {steps} of {of}: {why}")?,
            None if steps == of => match steps {
                1 => f.write_str("Kept the one step")?,
                _ => write!(f, "Kept all {steps} steps")?,
            },
            None => write!(f, "At step {steps} of {of}")?,
        }
        if let Some(step) = differs {
            write!(f, ". It went another way before step {step}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_it_came_and_why_not_further() {
        let told = |id| Told {
            id: std::borrow::Cow::Borrowed(id),
            with: serde_json::Value::Null,
            lost: None,
        };
        let played =
            |steps, misfit, differs| Played { steps, of: 230, misfit, differs }.to_string();
        let missing = Misfit::command(&told("library.add-note"), Unfit::Missing("color".into()));
        assert_eq!(
            played(214, Some(missing), None),
            "Kept up to step 214 of 230: `AddNote` takes one thing more"
        );
        let gone = Misfit::command(&told("undo"), Unfit::NoCommand);
        assert_eq!(
            played(3, Some(gone), Some(100)),
            "Kept up to step 3 of 230: there is no `Undo` any more. It went another way before \
             step 100"
        );
        assert_eq!(played(230, None, None), "Kept all 230 steps");
        assert_eq!(played(118, None, None), "At step 118 of 230");
    }
}
