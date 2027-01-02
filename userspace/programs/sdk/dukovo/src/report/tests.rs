// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::home::Home;
use crate::outside::Scratch;
use crate::say::{Form, Say};

/// The Notes app of the design's drawing 16, whose files are in `folder`.
fn job(folder: &Path) -> Job {
    fn step<T>(seconds: f64, found: T) -> Step<T> {
        Step { ended: Some(Ended { seconds, error: None }), found: Some(found) }
    }
    let picture = |name: &str| folder.join(name);
    Job {
        app: App { name: "Notes".into(), version: "1.3.0".into(), sdk: "1.1".into() },
        check: step(12.2, Checked { previews: 14, ..Checked::default() }),
        test: step(
            64.4,
            Tested {
                passed: 62,
                on_a_dukovo: 9,
                failed: Vec::new(),
                pictures: 31,
                differing: vec![Picture {
                    name: "notes-dark-100-ltr".into(),
                    is_new: false,
                    before: Some(picture("before.png")),
                    now: picture("now.png"),
                    differs: Some(picture("differs.png")),
                }],
                is_fast: true,
            },
        ),
        pack: step(
            35.0,
            Packed {
                file: folder.join("notes-1.3.0.dkv"),
                pictures: folder.join("page"),
                bytes: 6_100_000,
                before: Some(5_800_000),
                is_compared: true,
                asks: vec![("notifications".into(), "Reminds you of a note on its day.".into())],
            },
        ),
    }
}

const LINKS: summary::Links<'_> = summary::Links {
    package: Some("https://example.org/artifacts/1"),
    pictures: Some("https://example.org/artifacts/2"),
    than: Some("on main"),
    mark: Some("pr12"),
};

#[test]
fn the_report_is_the_drawing_s() {
    let text = summary::markdown(&job(Path::new("")), &LINKS);
    let row = |mark: &str, name: &str, text: &str, time: &str| {
        format!("<tr><td>{mark}</td><td><b>{name}</b></td><td>{text}</td><td>{time}</td></tr>\n")
    };
    let table = [
        row("🟢", "Tests", "62 passed, 9 of them on a Dukovo", "1 min 4 s"),
        row("🟢", "Check", "Nothing found in 14 previews", "12 s"),
        row("🟠", "Pictures", "1 of 31 differs, below", ""),
        row(
            "🟢",
            "Permissions",
            "Asks for one thing more: <b>notifications</b>, \
             \"Reminds you of a note on its day.\"",
            "",
        ),
        row("🟢", "Size", "6.1 MB, 300 KB more than on main", ""),
    ];
    assert_eq!(
        text,
        format!(
            "<h2>Notes 1.3.0 on Dukovo SDK 1.1</h2>\n\n\
             One thing to look at. 1 min 52 s, on a machine with KVM.\n\n<table>\n{}</table>\n\
             \n<h3>Pictures that differ</h3>\n\n<ul>\n<li>notes-dark-100-ltr</li>\n</ul>\n\n\
             <p><a href=\"https://example.org/artifacts/2\"><b>See them beside those before</b></a><br>\
             If it is meant to be so: <code>dukovo test --accept notes-dark-100-ltr</code> and push.</p>\n\
             \n<p>📦 <a href=\"https://example.org/artifacts/1\"><b>notes-1.3.0-pr12.dkv</b></a>, \
             6.1 MB<br>To try it: <code>dukovo run notes-1.3.0-pr12.dkv</code></p>\n",
            table.concat()
        )
    );
}

#[test]
fn a_job_that_stopped_says_where_and_why() {
    let mut job = job(Path::new(""));
    job.pack = Step { ended: None, found: None };
    job.check = Step {
        ended: Some(Ended { seconds: 3.0, error: Some("the app does not build".into()) }),
        found: None,
    };
    let failed = |name: &str, output: &str| FailedTest { name: name.into(), output: output.into() };
    let tested = job.test.found.as_mut().unwrap();
    tested.failed = vec![failed("sorts", "one\n\ntwo </pre> <img src=x>\n")];
    tested.on_a_dukovo = 0;
    let text = summary::markdown(&job, &summary::Links::default());
    for wanted in [
        "2 things to put right. 1 min 7 s.\n",
        "<td>🔴</td><td><b>Tests</b></td><td>1 of 63 failed, below</td>",
        "<td>🔴</td><td><b>Check</b></td><td>the app does not build</td><td>3 s</td>",
        "<td>⚪</td><td><b>Package</b></td><td>Did not run to its end</td><td></td>",
        "<summary><code>sorts</code></summary>\n\n<pre>\none\n\n\
         two &lt;/pre&gt; &lt;img src=x&gt;\n</pre>\n",
    ] {
        assert!(text.contains(wanted), "{wanted} is not in {text}");
    }
    assert!(!text.contains("📦"));
}

#[test]
fn what_a_stranger_named_leads_nowhere() {
    let mut job = job(Path::new(""));
    let bad = "[a](https://example.net) <a href=\"https://example.net\">\n\n# x";
    job.check.found = Some(Checked { errors: vec![bad.into()], ..Checked::default() });
    job.test.found.as_mut().unwrap().differing[0].name = bad.into();
    job.pack.found.as_mut().unwrap().asks[0].1 = bad.into();
    let text = summary::markdown(&job, &LINKS);
    assert!(!text.contains("<a href=\"https://example.net\""), "{text}");
    assert!(!text.contains("\n# x"), "{text}");
    // Markdown is read again after an empty line, and never in an element's
    // first line.
    for line in text.lines().filter(|line| line.contains("[a](")) {
        assert!(line.starts_with('<'), "{line}");
    }
}

#[test]
fn github_takes_the_whole_report_however_much_a_job_left() {
    let mut job = job(Path::new(""));
    // The letter that is longest as HTML.
    let long = "\"".repeat(100_000);
    let many = |count: usize| vec![long.clone(); count];
    job.app.name.clone_from(&long);
    job.check.found = Some(Checked { errors: many(99), advice: many(99), ..Checked::default() });
    let tested = job.test.found.as_mut().unwrap();
    let output = format!("the first line{long}the last line\n");
    tested.failed = vec![FailedTest { name: long.clone(), output }; 99];
    tested.differing = vec![Picture { name: long.clone(), ..tested.differing[0].clone() }; 99];
    job.pack.found.as_mut().unwrap().asks = vec![(long.clone(), long.clone()); 99];
    let text = summary::markdown(&job, &LINKS);
    assert!(text.len() < 1 << 20, "{}", text.len());
    // Of what a test wrote, its end says what went wrong.
    assert!(text.contains("the last line\n</pre>") && !text.contains("the first line"));
    assert!(text.contains("; and 59 more, in the log"), "of the permissions");
}

#[test]
fn an_app_whose_files_are_wrong_is_reported_as_far_as_they_say() {
    let scratch = Scratch::new("report-wrong");
    let folder = scratch.0.join("notes");
    let read = || App::read(&folder);
    let app = |name: &str, version: &str, sdk: &str| App {
        name: name.into(),
        version: version.into(),
        sdk: sdk.into(),
    };
    scratch.write("notes/bundle.toml", "name = \"Notes\"\nsdk = \"1.1\"\nicon = 7\n");
    scratch.write("notes/Cargo.toml", "[package]\nname = \"a-notes\"\nversion = \"1.3.0\"\n");
    assert_eq!(read(), app("Notes", "1.3.0", "1.1"));
    scratch.write("notes/bundle.toml", "name = ");
    assert_eq!(read(), app("a-notes", "1.3.0", ""));
    scratch.write("notes/Cargo.toml", "[package");
    assert_eq!(read(), app("notes", "", ""));
    let job = Job { app: read(), ..job(Path::new("")) };
    let text = summary::markdown(&job, &LINKS);
    assert!(text.starts_with("<h2>notes</h2>\n"), "{text}");
}

#[test]
fn what_people_may_want_is_gathered_under_the_job_s_name() {
    let scratch = Scratch::new("report-gather");
    let env = Env {
        say: Say::uncolored(Form::Quiet),
        home: Home::in_folder(&scratch.0.join("home")),
        here: scratch.0.clone(),
        package: None,
        confined: None,
    };
    let job = job(&scratch.0);
    for file in ["before.png", "now.png", "differs.png", "notes-1.3.0.dkv"] {
        scratch.write(file, file);
    }
    let to = scratch.0.join("to");
    gather(&env, &job, &to, Some("pr12")).unwrap();
    assert_eq!(std::fs::read(to.join("notes-1.3.0-pr12.dkv")).unwrap(), b"notes-1.3.0.dkv");
    let page = std::fs::read_to_string(to.join("what-differs-pr12.html")).unwrap();
    assert_eq!(page.matches("<img src=\"data:image/png;base64,").count(), 3, "{page}");
    assert!(page.contains("dukovo test --accept notes-dark-100-ltr"), "{page}");
    assert!(gather(&env, &job, &to, Some("../x")).is_err());
}

#[test]
fn what_an_earlier_run_left_is_forgotten() {
    let scratch = Scratch::new("report-left");
    leave_in(&scratch.0, "check", &Checked { previews: 3, ..Checked::default() }).unwrap();
    assert_eq!(left_in::<Checked>(&scratch.0, "check").unwrap().unwrap().previews, 3);
    begin_in(&scratch.0, "check").unwrap();
    assert_eq!(left_in::<Checked>(&scratch.0, "check").unwrap(), None);
    std::fs::write(scratch.0.join("check.json"), "{").unwrap();
    assert!(left_in::<Checked>(&scratch.0, "check").is_err());
}
