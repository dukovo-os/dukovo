// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The golden pictures that differ: said after the tests, and taken by
//! `dukovo test --accept` (design 9, drawing 13).
//!
//! A test compares and leaves what differs, and [`app_watch::pictures`]
//! reads that. To take pictures, the tests run once more with word to leave
//! all of them and to fail for none: what is taken is what the code draws
//! at that moment, and a test that keeps several leaves every one.

use app_build::{Context, Error, Result};
use app_watch::pictures::{Change, Difference, Pictures};
use dukui_render::kept::{KEEP, PICTURES};
use serde_json::{Value, json};

use crate::Env;
use crate::cli::Given;
use crate::report;
use crate::say::{Tone, shown_path};
use crate::work;

use super::results::Outcome;
use super::{host_tests, plain, shown, tests_in_words};

/// The variable with which a test writes its golden pictures.
const BLESS: &str = "DUKUI_BLESS";
/// How many pictures are named in one line.
const NAMED_MOST: usize = 5;

/// The options that `--accept` leaves without a meaning.
const NOT_WITH_ACCEPT: [&str; 3] = ["on", "junit", "explore"];

/// `dukovo test --accept`: takes the pictures that differ and whose names
/// begin with `name`, or, after asking, all of them. In the Action, where
/// `action` says so, nobody has looked at them.
pub fn accept(env: &Env, given: &Given, name: Option<&str>, action: bool) -> Result<()> {
    if let Some(other) = NOT_WITH_ACCEPT.iter().find(|other| given.has(other)) {
        return Err(Error::new(format!("--accept and --{other} do not go together")));
    }
    if action {
        return Err(Error::new("a picture is taken by somebody who looked at it, and CI is set")
            .hint("Type this on your own computer, and commit the pictures."));
    }
    // An empty name, as of a variable that is not set, begins every picture's.
    let name = name.filter(|name| !name.is_empty());
    let ready = work::ready(env)?;
    let pictures = Pictures::of(&ready.package);
    forget(&pictures)?;
    let mut tests = ready.cargo().host("test");
    // With it the tests would write every picture themselves.
    tests.env_remove(BLESS);
    tests.envs([pictures.variable(), (PICTURES, KEEP.into())]);
    env.say.done("testing", "to see which pictures differ");
    let results = host_tests(tests, None, &given.rest, |results, line| {
        results.line(&plain(line));
    })?;
    take(env, &differing(&pictures)?, name, |question| env.say.agree(question))?;
    let failed: Vec<_> =
        results.cases.iter().filter(|case| case.outcome == Outcome::Failed).collect();
    for case in &failed {
        env.say.news(Tone::Bad, "failed", shown(&case.name), &[]);
        env.say.lines(&case.output);
    }
    match failed.len() {
        0 => Ok(()),
        some => Err(Error::new(format!(
            "{} failed for another reason than a picture",
            tests_in_words(some)
        ))),
    }
}

/// Takes those of `differing` whose names begin with `name`, or all of them
/// if the person agrees, whom `agree` asks.
fn take(
    env: &Env,
    differing: &[Difference],
    name: Option<&str>,
    agree: impl FnOnce(&str) -> Result<bool>,
) -> Result<()> {
    if differing.is_empty() {
        env.say.done("same", "every picture is as the app draws it");
        return Ok(());
    }
    let wanted = |one: &&Difference| name.is_none_or(|name| one.name.starts_with(name));
    let wanted: Vec<&Difference> = differing.iter().filter(wanted).collect();
    if let (Some(name), true) = (name, wanted.is_empty()) {
        let error = Error::new(format!("no picture that differs has a name beginning `{name}`"));
        return Err(error.hint(format!("These differ: {}.", names(differing))));
    }
    if name.is_none() {
        for one in &wanted {
            env.say.news(Tone::Notice, "differs", &in_words(one), &fields(one));
            let look = one.differs.as_ref().unwrap_or(&one.now);
            let home = std::env::home_dir();
            env.say.lines(&format!("         {}", shown_path(look, home.as_deref())));
        }
        let question = match wanted.len() {
            1 => "Take it as it is now?".to_owned(),
            some => format!("Take these {some} as they are now?"),
        };
        if !agree(&question)? {
            env.say.news(Tone::Faint, "left", "every picture is as it was", &[]);
            return Ok(());
        }
    }
    for one in wanted {
        one.take().context(|| format!("writing {}", one.before.display()))?;
        env.say.news(Tone::Good, "taken", &in_words(one), &fields(one));
    }
    Ok(())
}

/// Says which pictures differ after the tests ran, if any does.
pub fn say(env: &Env, pictures: &Pictures) -> Result<()> {
    let differing = differing(pictures)?;
    let new = differing.iter().filter(|one| one.change == Change::New).count();
    let count = new + pictures.count().context(|| "counting the golden pictures".to_string())?;
    if !differing.is_empty() {
        let text = format!("{} of {count} differ: {}", differing.len(), names(&differing));
        let each: Value = differing.iter().map(|one| Value::from_iter(fields(one))).collect();
        env.say.news(Tone::Notice, "pictures", &text, &[("differing", each)]);
    }
    Ok(())
}

/// How many pictures there are, and those that differ, for the report of a
/// job.
pub fn for_report(pictures: &Pictures) -> Result<(usize, Vec<report::Picture>)> {
    let differing = differing(pictures)?;
    let new = differing.iter().filter(|one| one.change == Change::New).count();
    let count = new + pictures.count().context(|| "counting the golden pictures".to_string())?;
    let differing = differing.into_iter().map(|one| report::Picture {
        is_new: one.change == Change::New,
        // One that does not read, or has only a checksum, is not shown.
        before: matches!(one.change, Change::Differs(_)).then_some(one.before),
        name: one.name,
        now: one.now,
        differs: one.differs,
    });
    Ok((count, differing.collect()))
}

/// Forgets the pictures an earlier run left.
pub fn forget(pictures: &Pictures) -> Result<()> {
    pictures.forget().context(|| "removing the pictures of the last run".to_string())
}

fn differing(pictures: &Pictures) -> Result<Vec<Difference>> {
    pictures.differing().context(|| "reading the pictures the tests left".to_string())
}

fn in_words(one: &Difference) -> String {
    format!("{}: {}", one.name, one.change)
}

/// The names of `differing`, the first few of them.
fn names(differing: &[Difference]) -> String {
    let named = differing.iter().take(NAMED_MOST).map(|one| one.name.as_str());
    let mut names = named.collect::<Vec<_>>().join(", ");
    if let Some(more @ 1..) = differing.len().checked_sub(NAMED_MOST) {
        names.push_str(&format!(" and {more} more"));
    }
    names
}

/// What a program is told of a picture that differs.
fn fields(one: &Difference) -> Vec<(&'static str, Value)> {
    let mut fields = vec![("name", json!(one.name)), ("now", json!(one.now))];
    if one.change != Change::New {
        fields.push(("before", json!(one.before)));
    }
    if let (Some(path), Change::Differs(differs)) = (&one.differs, &one.change) {
        fields.push(("differs", json!(path)));
        fields.push(("places", json!(differs.places.len())));
        fields.push(("percent", json!(differs.percent)));
    }
    fields
}

#[cfg(test)]
mod tests {
    use std::fs;

    use app_build::cargo::Package;

    use super::*;
    use crate::outside::Scratch;
    use crate::say::hold;
    use crate::test::tests::{env, given};

    /// A black and a white pixel, each a PNG file.
    const BLACK: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\
        \0\0\0\rIDATx\x01\x01\x02\0\xfd\xff\0\0\0\x02\0\x01~\x05\r\xd2\0\0\0\0IEND\xaeB`\x82";
    const WHITE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0:~\x9bU\
        \0\0\0\rIDATx\x01\x01\x02\0\xfd\xff\0\xff\x01\x01\x01\0`\x87\x12\xb5\0\0\0\0IEND\xaeB`\x82";

    /// The pictures of the app in `folder`, where the tests left that
    /// `editor` is white and was black, and two of `notes` that are new.
    fn left_in(folder: &Scratch) -> Pictures {
        let write = |path: &str, picture: &[u8]| {
            let path = folder.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, picture).unwrap();
        };
        write("tests/pictures/editor.png", BLACK);
        write("tests/pictures/same.png", BLACK);
        write("target/dukovo/pictures/notes/editor.png", WHITE);
        write("target/dukovo/pictures/notes/notes.png", WHITE);
        write("target/dukovo/pictures/notes/notes-light-100-ltr.png", WHITE);
        Pictures::of(&Package {
            manifest: folder.0.join("Cargo.toml"),
            name: "notes".into(),
            program: "notes".into(),
            workspace: folder.0.clone(),
            target: folder.0.join("target"),
        })
    }

    fn there(folder: &Scratch, name: &str) -> bool {
        folder.0.join("tests/pictures").join(name).is_file()
    }

    #[test]
    fn a_name_takes_the_pictures_whose_names_begin_so_and_asks_nothing() {
        let folder = Scratch::new("accept-name");
        let pictures = left_in(&folder);
        let env = env(&folder);
        let take = |name| {
            let asked = |question: &str| panic!("{question}");
            hold(|| take(&env, &differing(&pictures).unwrap(), Some(name), asked))
        };
        let (none, said) = take("lists");
        let none = none.unwrap_err();
        assert_eq!(none.message, "no picture that differs has a name beginning `lists`");
        assert_eq!(none.hint.as_deref(), Some("These differ: editor, notes, notes-light-100-ltr."));
        assert_eq!(said, [""; 0]);
        let (took, said) = take("notes");
        took.unwrap();
        assert_eq!(
            said,
            ["taken    notes: a new picture", "taken    notes-light-100-ltr: a new picture"]
        );
        assert!(there(&folder, "notes.png") && there(&folder, "notes-light-100-ltr.png"));
        take("editor").0.unwrap();
        assert_eq!(fs::read(folder.0.join("tests/pictures/editor.png")).unwrap(), WHITE);
        let (took, said) = take("editor");
        took.unwrap();
        assert_eq!(said, ["same     every picture is as the app draws it"]);
    }

    #[test]
    fn without_a_name_nothing_is_taken_unless_somebody_agrees() {
        let folder = Scratch::new("accept-all");
        let pictures = left_in(&folder);
        let env = env(&folder);
        let take = |agrees| {
            let agree = |question: &str| {
                assert_eq!(question, "Take these 3 as they are now?");
                Ok(agrees)
            };
            let (took, said) = hold(|| take(&env, &differing(&pictures).unwrap(), None, agree));
            took.unwrap();
            said
        };
        let said = take(false);
        assert_eq!(said[0], "differs  editor: 1 place, 100 percent");
        let shown = folder.0.join("target/dukovo/pictures/notes/editor.differs.png");
        assert!(said[1].ends_with(&shown_path(&shown, std::env::home_dir().as_deref())));
        assert_eq!(said.last().unwrap(), "left     every picture is as it was");
        assert!(!there(&folder, "notes.png"));
        let said = take(true);
        assert_eq!(said.last().unwrap(), "taken    notes-light-100-ltr: a new picture");
        assert!(there(&folder, "notes.png"));
        assert_eq!(differing(&pictures).unwrap(), []);
    }

    #[test]
    fn after_the_tests_it_is_said_how_many_pictures_differ() {
        let folder = Scratch::new("accept-say");
        let pictures = left_in(&folder);
        let env = env(&folder);
        let (done, said) = hold(|| say(&env, &pictures));
        done.unwrap();
        assert_eq!(said, ["pictures 3 of 4 differ: editor, notes, notes-light-100-ltr"]);
        forget(&pictures).unwrap();
        assert_eq!(hold(|| say(&env, &pictures)).1, [""; 0]);
    }

    #[test]
    fn no_picture_is_taken_in_the_action_or_beside_another_option() {
        let folder = Scratch::new("accept-action");
        let env = env(&folder);
        let why = accept(&env, &given("test --accept"), None, true).unwrap_err();
        assert!(why.message.ends_with("CI is set"), "{why:?}");
        let why = accept(&env, &given("test --accept --junit out.xml"), None, false).unwrap_err();
        assert_eq!(why.message, "--accept and --junit do not go together");
    }
}
