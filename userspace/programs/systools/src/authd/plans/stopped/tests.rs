// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::net::Shutdown;
use std::time::Duration;

use file_work::administrator::{Came, Plan, Setting, Work};

use super::super::{Job, job};
use super::*;

fn plan() -> Plan {
    let setting = |key: &str, value: &str| Setting { key: key.into(), value: value.into() };
    Plan::new(Work::Settings(vec![setting("time.zone", "UTC"), setting("time.automatic", "false")]))
}

/// A job in the screen session `client_in`, and the end that its process has.
fn job_in(client_in: Option<u64>) -> (Job, UnixStream) {
    let (link, childs) = UnixStream::pair().unwrap();
    let of = (1000, "settings".to_owned());
    let (person, came) = ("alice".to_owned(), None);
    let job = Job { of, person, plan: plan(), process: 7, link, came, client_in, waits: false };
    (job, childs)
}

/// What came of the plan where the person says `words` before its second
/// part, and the first of which come once it waits.
fn came(words: &'static [ClientsWork]) -> Came {
    let mut plans = Plans::default();
    let (job, mut link) = job_in(Some(4));
    plans.jobs.push(job);
    let mut plans = Some(plans);
    let mut says = None;
    let came = job::parts(
        &plan(),
        || goes_on(&mut link),
        |_| {
            let Some(mut plans) = plans.take() else { return Ok(()) };
            plans.hears(4, words[0]);
            says = Some(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                for word in &words[1..] {
                    plans.hears(4, *word);
                }
            }));
            Ok(())
        },
    );
    says.unwrap().join().unwrap();
    came
}

#[test]
fn a_job_waits_before_its_next_part_and_goes_on_or_ends_as_the_person_says() {
    use ClientsWork::{Ends, GoesOn, Waits};
    let ended = Came::Failed { after: 1, why: WHY.into() };
    assert_eq!(came(&[Waits, GoesOn]), Came::Done);
    assert_eq!(came(&[Waits, Ends]), ended);
    assert_eq!(came(&[Ends]), ended, "a job that did not wait yet");
    assert_eq!(came(&[Waits, GoesOn, Waits, Ends]), ended);
    // authd goes, and nobody can let it go on.
    assert_eq!(came(&[Waits]), ended);
    assert_eq!(came(&[GoesOn]), Came::Done);
}

#[test]
fn a_job_that_the_person_began_or_of_another_session_hears_nothing() {
    let mut plans = Plans::default();
    let (theirs, mut one) = job_in(None);
    let (elsewhere, mut other) = job_in(Some(5));
    plans.jobs.extend([theirs, elsewhere]);
    for work in [ClientsWork::Waits, ClientsWork::Ends] {
        assert_eq!(plans.hears(4, work), 0);
    }
    assert!(goes_on(&mut one) && goes_on(&mut other));
}

#[test]
fn a_job_is_counted_while_it_waits_and_not_told_twice() {
    let mut plans = Plans::default();
    let (job, mut link) = job_in(Some(4));
    plans.jobs.push(job);
    for _ in 0..2 {
        assert_eq!(plans.hears(4, ClientsWork::Waits), 1);
    }
    assert_eq!(plans.hears(4, ClientsWork::GoesOn), 0);
    plans.jobs[0].link.shutdown(Shutdown::Write).unwrap();
    let mut said = Vec::new();
    link.read_to_end(&mut said).unwrap();
    assert_eq!(said, b"wg");
    plans.jobs[0].came = Some((Came::Done, Instant::now()));
    assert_eq!(plans.hears(4, ClientsWork::Waits), 0, "it is over");
}
