// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What libtest writes, read line by line, and the JUnit XML made of it.
//!
//! libtest's lines for a person are read, which every version writes the
//! same way; its JSON is not stable. A test that writes to the terminal
//! while it runs, as with `--nocapture`, puts its result on a later line.

/// The most tests kept: an app has some hundreds at most.
const CASES_MOST: usize = 10_000;
/// How many bytes are kept of the start of what a failed test wrote, which
/// says what is wrong, and as many of its end.
const OUTPUT_KEPT: usize = 8 * 1024;
/// What stands for the lines between the two.
const LEFT_OUT: &str = "[the middle is left out]\n";

/// How a test ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It passed.
    Passed,
    /// It failed.
    Failed,
    /// It was ignored.
    Skipped,
}

impl Outcome {
    /// The word for it, as a program reads it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::Skipped => "skipped",
        }
    }
}

/// One test.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// Its name, with its modules before it.
    pub name: String,
    /// How it ended.
    pub outcome: Outcome,
    /// How long it took, where libtest said.
    pub seconds: Option<f64>,
    /// What a failed test wrote.
    pub output: String,
}

/// The tests heard of so far.
#[derive(Debug, Default)]
pub struct Results {
    /// Them, in the order they ended.
    pub cases: Vec<Case>,
    /// A test that has begun and whose result is to come.
    begun: Option<String>,
    /// The failed test whose output is being written.
    writing: Option<usize>,
}

impl Results {
    /// Takes in a line, and gives the test it ends.
    pub fn line(&mut self, line: &str) -> Option<&Case> {
        if let Some(name) =
            line.strip_prefix("---- ").and_then(|rest| rest.strip_suffix(" stdout ----"))
        {
            self.writing = self.cases.iter().rposition(|case| case.name == name);
            return None;
        }
        if line == "failures:" || line.starts_with("test result: ") {
            self.writing = None;
            return None;
        }
        if let Some(case) = self.writing {
            add(&mut self.cases[case].output, line);
            return None;
        }
        if let Some((name, said)) =
            line.strip_prefix("test ").and_then(|rest| rest.split_once(" ... "))
        {
            let name = name.strip_suffix(" - should panic").unwrap_or(name);
            let Some((outcome, seconds)) = result(said) else {
                self.begun = Some(name.to_string());
                return None;
            };
            return self.push(name.to_string(), outcome, seconds);
        }
        let (outcome, seconds) = result(line)?;
        let name = self.begun.take()?;
        self.push(name, outcome, seconds)
    }

    fn push(&mut self, name: String, outcome: Outcome, seconds: Option<f64>) -> Option<&Case> {
        self.begun = None;
        if self.cases.len() == CASES_MOST {
            return None;
        }
        self.cases.push(Case { name, outcome, seconds, output: String::new() });
        self.cases.last()
    }

    /// Forgets the tests `names`.
    pub fn forget(&mut self, names: &[String]) {
        self.writing = None;
        self.cases.retain(|case| !names.contains(&case.name));
    }

    /// How many tests ended as `outcome`.
    #[must_use]
    pub fn count(&self, outcome: Outcome) -> usize {
        self.cases.iter().filter(|case| case.outcome == outcome).count()
    }

    /// The `most` tests that took longest, the longest first. A test whose
    /// time was not said, or took no time worth the name, is left out.
    #[must_use]
    pub fn slowest(&self, most: usize) -> Vec<(&str, f64)> {
        let mut timed: Vec<(&str, f64)> = self
            .cases
            .iter()
            .filter_map(|case| Some((case.name.as_str(), case.seconds?)))
            .filter(|(_, seconds)| *seconds >= 0.005)
            .collect();
        timed.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        timed.truncate(most);
        timed
    }
}

/// Adds `line` to `output`, of which only the start and the end are kept.
fn add(output: &mut String, line: &str) {
    output.push_str(&line[..line.floor_char_boundary(OUTPUT_KEPT / 2)]);
    output.push('\n');
    if output.len() <= 2 * OUTPUT_KEPT {
        return;
    }
    let from = output.find(LEFT_OUT).unwrap_or_else(|| {
        let start = &output[..output.floor_char_boundary(OUTPUT_KEPT)];
        let from = start.rfind('\n').map_or(0, |end| end + 1);
        output.insert_str(from, LEFT_OUT);
        from
    });
    let from = from + LEFT_OUT.len();
    let over = output.floor_char_boundary(output.len() - OUTPUT_KEPT).max(from);
    // Whole lines go.
    let to = output[over..].find('\n').map_or(output.len(), |end| over + end + 1);
    output.drain(from..to);
}

/// The result `said` begins with, and the time behind it: `ok <0.012s>`,
/// `FAILED`, `ignored, needs a Dukovo`.
fn result(said: &str) -> Option<(Outcome, Option<f64>)> {
    let (word, rest) = said.split_once([' ', ',']).unwrap_or((said, ""));
    let outcome = match word {
        "ok" => Outcome::Passed,
        "FAILED" => Outcome::Failed,
        "ignored" => Outcome::Skipped,
        _ => return None,
    };
    let seconds = rest
        .trim()
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix("s>"))
        .and_then(|seconds| seconds.parse().ok())
        .filter(|seconds: &f64| seconds.is_finite() && *seconds >= 0.0);
    // A line of a test's own that only begins like a result is none.
    let alone = rest.is_empty() || seconds.is_some() || outcome == Outcome::Skipped;
    alone.then_some((outcome, seconds))
}

/// The results as JUnit XML, in a suite called `suite`. A name that ends in
/// `machine_test` is written without it.
#[must_use]
pub fn junit(suite: &str, cases: &[Case], machine_test: &str) -> String {
    let count = |outcome: Outcome| cases.iter().filter(|case| case.outcome == outcome).count();
    let seconds: f64 = cases.iter().filter_map(|case| case.seconds).sum();
    let totals = format!(
        "tests=\"{}\" failures=\"{}\" skipped=\"{}\" time=\"{seconds:.3}\"",
        cases.len(),
        count(Outcome::Failed),
        count(Outcome::Skipped),
    );
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites {totals}>\n  \
         <testsuite name=\"{}\" {totals}>\n",
        escaped(suite)
    );
    for case in cases {
        let name = case.name.strip_suffix(machine_test).unwrap_or(&case.name);
        let (module, name) = name.rsplit_once("::").unwrap_or(("", name));
        let class = if module.is_empty() {
            suite.to_string()
        } else {
            format!("{suite}.{}", module.replace("::", "."))
        };
        xml.push_str(&format!(
            "    <testcase classname=\"{}\" name=\"{}\" time=\"{:.3}\"",
            escaped(&class),
            escaped(name),
            case.seconds.unwrap_or(0.0)
        ));
        match case.outcome {
            Outcome::Passed => xml.push_str("/>\n"),
            Outcome::Skipped => xml.push_str(">\n      <skipped/>\n    </testcase>\n"),
            Outcome::Failed => xml.push_str(&format!(
                ">\n      <failure message=\"failed\">{}</failure>\n    </testcase>\n",
                escaped(&case.output)
            )),
        }
    }
    xml.push_str("  </testsuite>\n</testsuites>\n");
    xml
}

/// `text` as XML holds it: its special characters named, and those XML
/// cannot hold at all left out.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' => out.push(letter),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(text: &str) -> Results {
        let mut results = Results::default();
        for line in text.lines() {
            results.line(line);
        }
        results
    }

    const SAID: &str = "\
running 4 tests
test counter::tests::counts ... ok <0.012s>
test counter::tests::breaks - should panic ... FAILED <1.500s>
test counter::on_a_dukovo ... ignored, needs a Dukovo
test noisy ... a line the test wrote
ok <0.020s>

failures:

---- counter::tests::breaks stdout ----
thread panicked at <src>
ok

failures:
    counter::tests::breaks

test result: FAILED. 2 passed; 1 failed; 1 ignored; finished in 1.53s
";

    #[test]
    fn each_test_is_read_with_its_result_time_and_what_a_failed_one_wrote() {
        let results = heard(SAID);
        let found: Vec<_> = results
            .cases
            .iter()
            .map(|case| (case.name.as_str(), case.outcome, case.seconds))
            .collect();
        assert_eq!(
            found,
            [
                ("counter::tests::counts", Outcome::Passed, Some(0.012)),
                ("counter::tests::breaks", Outcome::Failed, Some(1.5)),
                ("counter::on_a_dukovo", Outcome::Skipped, None),
                ("noisy", Outcome::Passed, Some(0.02)),
            ]
        );
        assert_eq!(results.cases[1].output, "thread panicked at <src>\nok\n\n");
        assert_eq!(results.slowest(2), [("counter::tests::breaks", 1.5), ("noisy", 0.02)]);
    }

    #[test]
    fn of_long_output_the_start_and_the_end_are_kept() {
        let mut text = "test a ... FAILED\n---- a stdout ----\nit broke\n".to_owned();
        for step in 0..2000 {
            text.push_str(&format!("step {step} é\n"));
        }
        let output = &heard(&text).cases[0].output;
        assert!(output.starts_with("it broke\nstep 0 é\n"), "{output}");
        assert!(output.ends_with("\nstep 1998 é\nstep 1999 é\n"), "{output}");
        assert_eq!(output.matches(LEFT_OUT).count(), 1);
        assert!(output.len() <= 2 * OUTPUT_KEPT + LEFT_OUT.len(), "{}", output.len());
        let whole = |line: &str| line.starts_with("step ") && line.ends_with(" é");
        let broken: Vec<&str> = output.lines().skip(1).filter(|line| !whole(line)).collect();
        assert_eq!(broken, [LEFT_OUT.trim_end()], "whole lines go");
        // One line cannot take the room of all.
        let long =
            format!("test a ... FAILED\n---- a stdout ----\n{}\nthe end", "é".repeat(90_000));
        assert!(heard(&long).cases[0].output.ends_with("é\nthe end\n"));
    }

    #[test]
    fn a_line_that_only_begins_like_a_result_is_none() {
        let results = heard("test a ... ok then\nsomething\nok <0.001s>");
        assert_eq!(results.cases.len(), 1);
        assert!(heard("ok\nFAILED").cases.is_empty(), "no test had begun");
    }

    #[test]
    fn junit_names_each_test_by_its_module_and_escapes_what_it_wrote() {
        let mut results = heard(SAID);
        results.cases[1].output.push_str("a & \"b\"\u{1b}");
        let xml = junit("counter", &results.cases, "::on_a_dukovo");
        assert!(xml.contains("tests=\"4\" failures=\"1\" skipped=\"1\" time=\"1.532\""), "{xml}");
        assert!(xml.contains("classname=\"counter.counter.tests\" name=\"counts\""), "{xml}");
        assert!(
            xml.contains(
                "classname=\"counter\" name=\"counter\" time=\"0.000\">\n      <skipped/>"
            )
        );
        assert!(
            xml.contains("thread panicked at &lt;src&gt;\nok\n\na &amp; &quot;b&quot;</failure>")
        );
        assert!(!xml.contains('\u{1b}'));
    }
}
