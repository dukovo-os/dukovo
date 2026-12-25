// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One build of an app, as a watch begins with, for what looks at the
//! programs and ends (`dukovo check`).

use std::path::PathBuf;

use crate::previews::Stop;
use crate::problem::Problem;
use crate::steps::{self, Commands, Outcome, Sdk};
use crate::watch::is_progress;
use crate::{News, Project, Wanted};

/// What [`build_once`] gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    /// The programs, where Cargo leaves them: the next build writes over
    /// them.
    pub programs: Vec<PathBuf>,
    /// What the compiler says to look at, in the developer's own code.
    pub warnings: Vec<Problem>,
}

/// Builds `what` of `project`, and tells `news` of each [`News::Moved`] and
/// [`News::Said`] there is. None if it was stopped.
///
/// # Errors
///
/// What is wrong, if the code does not build or the project cannot be read:
/// the errors, then the warnings.
pub fn build_once(
    project: &Project,
    what: Wanted,
    stop: &Stop,
    news: &(dyn Fn(News) + Sync),
) -> Result<Option<Built>, Vec<Problem>> {
    build(&Sdk::new(project.clone(), what), stop, news).transpose()
}

fn build(
    commands: &dyn Commands,
    stop: &Stop,
    news: &(dyn Fn(News) + Sync),
) -> Option<Outcome<Built>> {
    let said = |line: &str| {
        if is_progress(line) {
            news(News::Said(line.to_owned()));
        }
    };
    let moved = |what: &str| news(News::Moved(what.to_owned()));
    let packages = match steps::settle(commands, &stop.next()?, said, &moved)? {
        Ok(packages) => packages,
        Err(problems) => return Some(Err(problems)),
    };
    let followed = packages.followed(commands.package());
    let compiled = steps::compile(commands, &packages, &followed, None, &stop.next()?, said)?;
    Some(compiled.map(|built| Built { programs: built.programs, warnings: built.warnings }))
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::Mutex;

    use super::*;
    use crate::testing::{Plain, Scratch, package_of};

    #[test]
    fn one_build_gives_the_programs_that_cargo_made_or_what_is_wrong() {
        let folder = Scratch::new("once");
        folder.write(
            "Cargo.toml",
            "[package]\nname = \"notes\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n",
        );
        folder.write("src/lib.rs", "pub fn one() { let unused = 1; }\n");
        folder.write("src/main.rs", "fn main() { println!(\"one\"); }\n");
        let commands = Plain(package_of(&folder));
        let told = Mutex::new(Vec::new());
        let news = |news| told.lock().unwrap().push(news);
        let built = build(&commands, &Stop::default(), &news).unwrap().unwrap();
        let [program] = &built.programs[..] else { panic!("{built:?}") };
        assert!(program.starts_with(folder.at("target/debug")), "{program:?} is no copy");
        assert_eq!(Command::new(program).output().unwrap().stdout.trim_ascii(), b"one");
        assert_eq!(built.warnings[0].code.as_deref(), Some("unused_variables"));
        let compiles = |news: &News| matches!(news, News::Said(line) if line.contains("Compiling"));
        assert!(told.lock().unwrap().iter().any(compiles), "{told:?}");

        folder.write("src/main.rs", "fn main() { word(); }\n");
        let problems = build(&commands, &Stop::default(), &news).unwrap().unwrap_err();
        assert_eq!(problems[0].code.as_deref(), Some("E0425"));

        let stop = Stop::default();
        stop.stop();
        assert!(build(&commands, &stop, &news).is_none());
    }
}
