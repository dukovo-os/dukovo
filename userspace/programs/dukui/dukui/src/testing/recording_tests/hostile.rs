// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Recordings that no app wrote: anyone may hand a developer a file. What
//! does not fit ends the playing, and the app runs on.

use super::*;
use crate::recording::play::GoesOn;

/// The text of an app's recording with something of each kind in it.
fn genuine() -> String {
    let mut app = TestApp::new(ledger());
    app.click(Role::TextField, "Note");
    app.type_text("Rent");
    app.run(DeskCommand::Add);
    app.run(DeskCommand::Load { fails: false });
    app.settle();
    app.run(DeskCommand::Look(true));
    app.advance(Duration::from_secs(2));
    app.run(DeskCommand::Locate);
    app.answer_permission(PermissionState::Denied);
    app.run(DeskCommand::Another("second".to_owned()));
    app.press("Ctrl+Z");
    app.recording().text().unwrap()
}

/// Has an app begin with `text`, which is still a recording, and go on for
/// three seconds.
#[track_caller]
fn endures(what: &str, text: &str) {
    let recording = Recording::parse(text).unwrap_or_else(|why| panic!("{what}: {why}"));
    let mut app = TestApp::new(ledger());
    app.goes_on = GoesOn::Apart;
    let _ = app.replay(&recording);
    // The developer's clock says another time than the recording's last.
    app.clock.set(DateTime::UNIX_EPOCH);
    assert!(app.windows() > 0, "{what}");
    app.advance(Duration::from_secs(3));
    app.run(DeskCommand::Look(false));
    app.run(DeskCommand::Draw);
    let _ = app.recording();
}

#[test]
fn times_that_no_clock_told_do_no_harm() {
    let text = genuine();
    let last = "\"at\":\"2026-12-12T12:00:02Z\"";
    let first = "\"at\":\"2026-12-12T12:00:00Z\"";
    assert!(text.contains(last) && text.contains(first));
    for time in [
        "-009999-01-02T01:59:59Z",
        "9999-12-30T22:00:00.999999999Z",
        "1969-12-31T23:59:59.999999999Z",
    ] {
        let at = format!("\"at\":\"{time}\"");
        endures(time, &text.replace(last, &at));
        endures(time, &text.replace(first, &at));
        endures(time, &text.replace("2026-12-12T12:00:01Z", time));
    }
}

#[test]
fn numbers_of_what_the_app_never_had_do_no_harm() {
    let text = genuine();
    for number in ["7", "4294967295", "18446744073709551615"] {
        let window = format!("\"window\":{number}");
        assert!(text.contains("\"window\":0"));
        endures("a window", &text.replace("\"window\":0", &window));
        endures(
            "a window that is left",
            &text.replace("{\"left\":{\"0\"", &format!("{{\"left\":{{\"{number}\"")),
        );
        for input in [
            format!("{{\"close\":{number}}}"),
            format!("{{\"use\":{number}}}"),
            format!("{{\"picked\":{number}}}"),
            format!("{{\"undo\":{{\"window\":{number}}}}}"),
            format!("{{\"hide\":{{\"window\":{number},\"hidden\":true}}}}"),
            format!(
                "{{\"card\":{{\"nth\":{number},\"answer\":{{\"answer\":\"no\",\"why\":\"\"}}}}}}"
            ),
            "\"open-asked\"".to_owned(),
            "{\"open\":{\"again\":{\"window\":\"no table\"}}}".to_owned(),
            "{\"close\":0}".to_owned(),
        ] {
            endures(&input, &with_line(&text, &input));
        }
    }
}

/// `text` with `input` in a batch of its own, before what is left.
fn with_line(text: &str, input: &str) -> String {
    let line = format!("{{\"at\":\"2026-12-12T12:00:02Z\",\"before\":[{input}]}}\n{{\"left\":");
    assert!(text.contains("{\"left\":"));
    text.replace("{\"left\":", &line)
}

#[test]
fn values_of_the_system_s_that_it_never_has_do_no_harm() {
    let text = genuine();
    let changes = [
        "\"power\":{\"charge\":1e308}",
        "\"network\":7,\"time\":[],\"language\":\"\"",
        "\"language\":\"xx-Latn-ZZ\",\"clipboard\":[\"\",\"a/b\"]",
        "\"accessibility\":{\"text\":-1e308}",
        "\"permissions\":{\"Camera\":\"Perhaps\"}",
    ];
    for change in changes {
        let around =
            format!("\"at\":\"2026-12-12T12:00:02Z\",\"around\":{{{change}}},\"random\":\"zz\"");
        endures(change, &text.replacen("\"at\":\"2026-12-12T12:00:02Z\"", &around, 1));
    }
    for scroll in ["1e308", "-1e308", "-0.0"] {
        endures("a scroll", &text.replace("\"down\":0.0", &format!("\"down\":{scroll}")));
    }
    let far = text.replace("\"cursor\":0", "\"cursor\":9223372036854775807");
    endures("a caret", &far.replace("\"anchor\":0", "\"anchor\":-9223372036854775808"));
}

#[test]
fn what_is_no_recording_is_refused_with_a_reason() {
    let text = genuine();
    let refused = |text: &str| Recording::parse(text).unwrap_err();
    assert_eq!(refused(""), "the file is no recording");
    assert_eq!(refused("{}"), "the file is no recording");
    let half = &text[..text.len() / 2];
    assert!(refused(half).starts_with("line "), "{}", refused(half));
    let deep = format!("{{\"at\":{}", "[".repeat(100_000));
    let nested = refused(&text.replacen("{\"at\":", &deep, 1));
    assert!(nested.starts_with("line 2 of the recording is damaged"), "{nested}");
}
