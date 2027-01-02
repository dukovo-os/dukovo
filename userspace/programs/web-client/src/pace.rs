// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Kindness to servers: how long to wait before a request is made again, and
//! until when a server takes none.
//!
//! Servers say it in several ways. `Retry-After` has seconds or a date (RFC
//! 9110). Many send `X-RateLimit-Remaining` and the second since 1970 in
//! `X-RateLimit-Reset`, some without the `X-`. The IETF's draft has a length of time under that name, and its later one packs all
//! into `RateLimit: "default";r=0;t=30`. A number that is no length of time
//! anybody waits is the second since 1970.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use reqwest::header::HeaderMap;
use url::Url;

use crate::headers::only;

/// The wait before the first repeat at most. Each further one doubles it.
const FIRST_WAIT: Duration = Duration::from_millis(500);

/// No server is held for longer than this many seconds, whatever it says:
/// limits begin anew each minute, hour or day.
const LONGEST_HOLD: u64 = 24 * 60 * 60;

/// The least number of `RateLimit-Reset` that is a second since 1970, and no
/// length of time: September 2001.
const A_DATE: u64 = 1_000_000_000;

/// The wait before repeat `number`, which counts from 1, for a `share` of
/// chance from 0 to 1: between half of what is most and all of it, so that
/// each wait is longer than the one before.
pub(crate) fn backoff(number: u32, share: f64) -> Duration {
    let most = FIRST_WAIT * 2_u32.saturating_pow(number.saturating_sub(1)).min(64);
    most.mul_f64(0.5 + share.clamp(0.0, 1.0) / 2.0)
}

/// Whether the answer `status` with `headers`, which came at `now`, says that
/// the server takes no more requests, and until when if it tells.
pub(crate) fn no_more(
    status: u16,
    headers: &HeaderMap,
    now: SystemTime,
) -> Option<Option<SystemTime>> {
    let after = retry_after(headers, now);
    let used_up = used_up(headers, now);
    match status {
        429 => Some(after.or(used_up.flatten())),
        // Some refuse with 403 when the limit is reached, and for other
        // reasons too.
        403 if after.is_some() || used_up.is_some() => Some(after.or(used_up.flatten())),
        503 if after.is_some() => Some(after),
        // The last one that was allowed.
        200..=299 | 304 => used_up.filter(Option::is_some),
        _ => None,
    }
}

/// The moment that `Retry-After` names.
fn retry_after(headers: &HeaderMap, now: SystemTime) -> Option<SystemTime> {
    let value = only(headers, "retry-after")?.trim();
    match value.parse::<u64>() {
        Ok(seconds) => held(now, seconds),
        Err(_) => {
            let date = httpdate::parse_http_date(value).ok()?;
            let seconds = date.duration_since(now).map_or(0, |left| left.as_secs() + 1);
            held(now, seconds)
        }
    }
}

/// Whether no request is left in the server's count, and until when if it
/// says so.
fn used_up(headers: &HeaderMap, now: SystemTime) -> Option<Option<SystemTime>> {
    if let Some(value) = only(headers, "ratelimit")
        && let Some((left, seconds)) = packed(value)
    {
        return (left == 0).then(|| seconds.and_then(|seconds| held(now, seconds)));
    }
    let number = |name: &str| {
        let value = only(headers, &format!("x-{name}")).or_else(|| only(headers, name))?;
        value.trim().parse::<u64>().ok()
    };
    if number("ratelimit-remaining")? != 0 {
        return None;
    }
    let until = number("ratelimit-reset").and_then(|reset| {
        let since_1970 = now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
        held(now, if reset < A_DATE { reset } else { reset.saturating_sub(since_1970) + 1 })
    });
    Some(until)
}

/// What a packed header says is left, and in how many seconds the count
/// begins anew: `"default";r=0;t=30` or `limit=100, remaining=0, reset=30`.
fn packed(value: &str) -> Option<(u64, Option<u64>)> {
    let number = |names: [&str; 2]| {
        value.split([';', ',']).find_map(|part| {
            let (name, number) = part.split_once('=')?;
            names.contains(&name.trim()).then(|| number.trim().parse::<u64>().ok())?
        })
    };
    Some((number(["r", "remaining"])?, number(["t", "reset"])))
}

fn held(now: SystemTime, seconds: u64) -> Option<SystemTime> {
    now.checked_add(Duration::from_secs(seconds.min(LONGEST_HOLD)))
}

/// What of a server counts requests by itself: its address, the account, and
/// the first part of the path, as a server often counts a search apart from
/// the rest.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Counter {
    origin: String,
    account: Option<String>,
    part: String,
}

impl Counter {
    pub(crate) fn of(url: &Url, account: Option<&str>) -> Counter {
        Counter {
            origin: url.origin().ascii_serialization(),
            account: account.map(str::to_owned),
            part: url.path_segments().and_then(|mut parts| parts.next()).unwrap_or("").to_owned(),
        }
    }
}

/// The servers that take no requests for now.
#[derive(Default)]
pub(crate) struct Holds(Mutex<HashMap<Counter, SystemTime>>);

impl Holds {
    /// Nothing is asked of `counter` before `until`.
    pub(crate) fn hold(&self, counter: Counter, until: SystemTime, now: SystemTime) {
        let mut holds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        holds.retain(|_, until| *until > now);
        holds.insert(counter, until);
    }

    /// How long nothing is asked of `counter`.
    pub(crate) fn left(&self, counter: &Counter, now: SystemTime) -> Option<Duration> {
        let holds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let left = holds.get(counter)?.duration_since(now).ok()?;
        // More is left only when the computer's clock was set back since.
        Some(left).filter(|left| !left.is_zero() && left.as_secs() <= LONGEST_HOLD)
    }
}

#[cfg(test)]
mod tests {
    use reqwest::header::{HeaderName, HeaderValue};

    use super::*;
    use crate::chance::Chances;

    /// 2026-12-31 12:00 UTC.
    fn noon() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_hours(499_644)
    }

    fn headers(all: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in all {
            let name: HeaderName = name.parse().unwrap();
            headers.append(name, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    /// In how many seconds the server takes a request again.
    fn seconds(status: u16, all: &[(&str, &str)]) -> Option<Option<u64>> {
        let until = no_more(status, &headers(all), noon())?;
        Some(until.map(|until| until.duration_since(noon()).unwrap().as_secs()))
    }

    #[test]
    fn each_wait_is_longer_than_the_one_before_whatever_the_chance() {
        for number in 1..6 {
            assert!(backoff(number, 1.0) <= backoff(number + 1, 0.0), "{number}");
            assert!(backoff(number, 0.0) < backoff(number, 1.0));
        }
        assert_eq!(backoff(1, 1.0), Duration::from_millis(500));
        assert_eq!(backoff(4, 0.0), Duration::from_secs(2));
        assert!(backoff(u32::MAX, 9.0) < Duration::from_mins(1));
    }

    #[test]
    fn a_server_says_in_many_ways_when_it_takes_requests_again() {
        assert_eq!(seconds(429, &[]), Some(None));
        assert_eq!(seconds(429, &[("retry-after", "7")]), Some(Some(7)));
        let date = [("retry-after", "Thu, 31 Dec 2026 12:01:00 GMT")];
        assert_eq!(seconds(429, &date), Some(Some(61)));
        let past = [("retry-after", "Thu, 31 Dec 2026 11:00:00 GMT")];
        assert_eq!(seconds(429, &past), Some(Some(0)));
        let github = [("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1798718460")];
        assert_eq!(seconds(403, &github), Some(Some(61)));
        let gitlab = [("ratelimit-remaining", "0"), ("ratelimit-reset", "1798718460")];
        assert_eq!(seconds(429, &gitlab), Some(Some(61)));
        let draft = [("ratelimit-remaining", "0"), ("ratelimit-reset", "30")];
        assert_eq!(seconds(429, &draft), Some(Some(30)));
        assert_eq!(seconds(429, &[("ratelimit", "\"default\";r=0;t=30")]), Some(Some(30)));
        let old = [("ratelimit", "limit=100, remaining=0, reset=30")];
        assert_eq!(seconds(429, &old), Some(Some(30)));
        assert_eq!(seconds(503, &[("retry-after", "5")]), Some(Some(5)));
    }

    #[test]
    fn the_last_request_that_was_allowed_is_known_by_its_answer() {
        let last = [("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1798718460")];
        assert_eq!(seconds(200, &last), Some(Some(61)));
        assert_eq!(seconds(304, &last), Some(Some(61)));
        let more = [("x-ratelimit-remaining", "1"), ("x-ratelimit-reset", "1798718460")];
        assert_eq!(seconds(200, &more), None);
        assert_eq!(seconds(200, &[("x-ratelimit-remaining", "0")]), None);
    }

    #[test]
    fn an_answer_that_is_refused_for_another_reason_holds_nothing() {
        assert_eq!(seconds(403, &[("x-ratelimit-remaining", "40")]), None);
        assert_eq!(seconds(403, &[]), None);
        assert_eq!(seconds(503, &[]), None);
        assert_eq!(seconds(500, &[("retry-after", "5")]), None);
        assert_eq!(seconds(404, &[("x-ratelimit-remaining", "0")]), None);
    }

    #[test]
    fn no_server_is_held_for_longer_than_a_day() {
        let day = Some(Some(LONGEST_HOLD));
        assert_eq!(seconds(429, &[("retry-after", "18446744073709551615")]), day);
        let far = [("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "18446744073709551615")];
        assert_eq!(seconds(429, &far), day);
        let date = [("retry-after", "Fri, 31 Dec 9999 12:01:00 GMT")];
        assert_eq!(seconds(429, &date), day);
    }

    #[test]
    fn headers_by_chance_give_a_time_within_a_day_or_none() {
        let pieces = ["0", "1", "99999999999999999999", "-", " ", ",", ";", "=", "r", "t", "GMT"];
        let names = [
            "retry-after",
            "ratelimit",
            "x-ratelimit-remaining",
            "ratelimit-reset",
            "x-ratelimit-reset",
        ];
        let mut chances = Chances::new(11);
        for _ in 0..20_000 {
            let mut headers = HeaderMap::new();
            for _ in 0..chances.below(4) {
                let value: String = (0..chances.below(8)).map(|_| *chances.of(&pieces)).collect();
                let name: HeaderName = chances.of(&names).parse().unwrap();
                headers.append(name, HeaderValue::from_str(&value).unwrap());
            }
            if let Some(Some(until)) = no_more(429, &headers, noon()) {
                assert!(until <= noon() + Duration::from_secs(LONGEST_HOLD));
            }
        }
    }

    #[test]
    fn a_hold_is_for_one_account_and_one_part_of_a_server() {
        let holds = Holds::default();
        let counter = |url: &str, account| Counter::of(&Url::parse(url).unwrap(), account);
        let search = counter("https://a.example/search/code?q=x", Some("ada"));
        holds.hold(search.clone(), noon() + Duration::from_secs(9), noon());
        let left = |url, account| holds.left(&counter(url, account), noon());
        assert_eq!(
            left("https://a.example/search/issues", Some("ada")),
            Some(Duration::from_secs(9))
        );
        assert_eq!(left("https://a.example/search/issues", Some("grace")), None);
        assert_eq!(left("https://a.example/repos", Some("ada")), None);
        assert_eq!(left("https://b.example/search/code", Some("ada")), None);
        assert_eq!(holds.left(&search, noon() + Duration::from_secs(9)), None);
        let last_year = noon() - Duration::from_hours(8_760);
        assert_eq!(holds.left(&search, last_year), None, "a clock that was set back holds nobody");
    }
}
