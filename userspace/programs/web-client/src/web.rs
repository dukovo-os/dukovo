// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Requests over the network, with reqwest: HTTP/1.1 and HTTP/2, one pool of
//! connections, and TLS by rustls on ring as in the system's own programs
//! (ADR 0192), with the authorities that the computer trusts.
//!
//! reqwest is told to do nothing by itself: no redirect, no cookie, no
//! header of its own. What failed is read from the chain of causes that its
//! error carries ([`problem_of`]); when an app says "cannot be reached" where
//! something better is known, look there.

use std::error::Error as StdError;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use std::{env, fmt};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{NoProxy, Proxy, redirect, retry};
use rustls::crypto::ring;
use rustls::pki_types::CertificateDer;
use rustls::{CertificateError, ClientConfig};
use rustls_platform_verifier::Verifier;
use tokio::sync::Mutex;

use crate::address::{host_of, is_localhost};
use crate::clock::{Clock, Pulse};
use crate::limits::{HEAD, HEADERS, Limits};
use crate::problem::{Distrust, Problem};
use crate::transport::{Arriving, Going, Heard, Outgoing};

/// What a proxy is never asked for.
const THIS_COMPUTER: &str = "localhost,127.0.0.0/8,::1";

/// The least that the computer's clock goes ahead of a steady one while the
/// computer sleeps. Less is a clock that was set right.
const SLEEP: Duration = Duration::from_secs(10);

/// The least time a server has to answer a question on HTTP/2 whether it is
/// still there.
const STILL_THERE: Duration = Duration::from_millis(500);

/// The app's connections.
pub(crate) struct Web {
    agent: String,
    limits: Limits,
    connections: Mutex<Option<Connections>>,
    #[cfg(test)]
    only: Option<ForTests>,
}

/// The connections that are open. They are made with the first request, as
/// reading the authorities that the computer trusts takes as long as some
/// frames do.
struct Connections {
    http: reqwest::Client,
    used: Moment,
}

impl Connections {
    /// What a request at `now` goes over: nothing of this after a sleep.
    /// Servers forgot the connections meanwhile, and a request would wait on
    /// one until it is given up.
    fn at(&mut self, now: Moment) -> Option<reqwest::Client> {
        if now.is_after_a_sleep_since(self.used) {
            return None;
        }
        self.used = now;
        Some(self.http.clone())
    }
}

/// A moment by a steady clock, which stands still while the computer sleeps
/// (ADR 1181), and by the one that people look at.
#[derive(Clone, Copy)]
struct Moment(Instant, SystemTime);

impl Moment {
    fn now() -> Moment {
        Moment(Instant::now(), SystemTime::now())
    }

    /// Whether the computer slept between `before` and this.
    fn is_after_a_sleep_since(self, before: Moment) -> bool {
        let passed = self.1.duration_since(before.1).unwrap_or_default();
        passed.saturating_sub(self.0 - before.0) >= SLEEP
    }
}

/// The servers there are in a test, which are all on this computer.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct ForTests {
    pub(crate) names: Vec<(String, SocketAddr)>,
    pub(crate) authority: CertificateDer<'static>,
}

impl Web {
    pub(crate) fn new(agent: &str, limits: Limits) -> Web {
        // A header takes no other characters.
        let agent = agent.chars().filter(|c| matches!(c, ' '..='~')).collect();
        Web {
            agent,
            limits,
            connections: Mutex::new(None),
            #[cfg(test)]
            only: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_tests(limits: Limits, only: ForTests) -> Web {
        Web { only: Some(only), ..Web::new("tests/1", limits) }
    }

    pub(crate) async fn send(
        &self,
        going: Going,
        limits: &Limits,
        clock: &Clock,
    ) -> Result<Heard, Problem> {
        let host = host_of(&going.url);
        let Some(http) = self.http().await else {
            // There are no authorities to read, so nobody can be trusted.
            return Err(Problem::NotTrusted { host, why: Distrust::Unknown });
        };
        let pulse = Pulse::new();
        let mut request = reqwest::Request::new(going.method, going.url);
        *request.headers_mut() = going.headers;
        *request.body_mut() = going
            .body
            .map(|body| reqwest::Body::wrap(Outgoing::new(body, going.on_sent, pulse.clone())));
        let sent = clock.within(limits.quiet, &pulse, http.execute(request)).await;
        let response = sent
            .ok_or_else(|| Problem::TooSlow { host: host.clone() })?
            .map_err(|error| problem_of(&error, &host))?;
        Ok(Heard {
            status: response.status().as_u16(),
            headers: response.headers().clone(),
            body: Arriving::Web(response),
        })
    }

    /// The connections, and new ones where there are none that are good.
    async fn http(&self) -> Option<reqwest::Client> {
        let mut connections = self.connections.lock().await;
        let now = Moment::now();
        if let Some(http) = connections.as_mut().and_then(|open| open.at(now)) {
            return Some(http);
        }
        let settings = self.settings();
        let http = tokio::task::spawn_blocking(move || settings.client()).await.ok().flatten()?;
        *connections = Some(Connections { http: http.clone(), used: now });
        Some(http)
    }

    fn settings(&self) -> Settings {
        Settings {
            agent: self.agent.clone(),
            limits: self.limits,
            #[cfg(test)]
            only: self.only.clone(),
        }
    }
}

/// What a client of reqwest's is made of.
struct Settings {
    agent: String,
    limits: Limits,
    #[cfg(test)]
    only: Option<ForTests>,
}

impl Settings {
    fn client(self) -> Option<reqwest::Client> {
        let authorities = Vec::new();
        #[cfg(test)]
        let authorities = match &self.only {
            Some(only) => vec![only.authority.clone()],
            None => authorities,
        };
        let builder = reqwest::Client::builder()
            .user_agent(self.agent.clone())
            .tls_backend_preconfigured(tls(authorities)?)
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .referer(false)
            .connect_timeout(self.limits.connect)
            .http1_max_headers(HEADERS)
            .http2_max_header_list_size(u32::try_from(HEAD).unwrap_or(u32::MAX))
            // A network that went away tells nobody. So a server that owes an
            // answer is asked whether it is there, and what may be made again
            // is, on another connection, before it counts as too slow.
            .http2_keep_alive_interval(self.limits.quiet / 2)
            .http2_keep_alive_timeout((self.limits.quiet / 4).max(STILL_THERE))
            .dns_resolver(Names {
                #[cfg(test)]
                only: self.only.clone(),
            })
            .no_proxy();
        // No test goes through a proxy that the computer happens to have.
        #[cfg(test)]
        let proxies = if self.only.is_some() { Vec::new() } else { proxies(variable) };
        #[cfg(not(test))]
        let proxies = proxies(variable);
        proxies.into_iter().fold(builder, reqwest::ClientBuilder::proxy).build().ok()
    }
}

/// How a server proves who it is: by the computer's own authorities, and by
/// `more` of them, which only tests have.
fn tls(more: Vec<CertificateDer<'static>>) -> Option<ClientConfig> {
    let provider = Arc::new(ring::default_provider());
    let verifier = Verifier::new_with_extra_roots(more, Arc::clone(&provider)).ok()?;
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?
        // The name of this method is a warning to those who write a verifier
        // of their own, which this one is not.
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Some(config)
}

fn variable(name: &str) -> Option<String> {
    let value = env::var(name).or_else(|_| env::var(name.to_ascii_uppercase())).ok()?;
    (!value.is_empty()).then_some(value)
}

/// The proxies that the variables of the environment name, as curl reads
/// them. An app of a bundle starts with a clean environment (ADR 0225), and
/// the system has no proxy to tell it of, so there it has none.
fn proxies(variable: impl Fn(&str) -> Option<String>) -> Vec<Proxy> {
    let all = variable("all_proxy");
    let of = |name| variable(name).or_else(|| all.clone());
    let none_for = variable("no_proxy")
        .map_or_else(|| THIS_COMPUTER.to_owned(), |named| format!("{named},{THIS_COMPUTER}"));
    let made = [
        of("https_proxy").and_then(|proxy| Proxy::https(proxy).ok()),
        of("http_proxy").and_then(|proxy| Proxy::http(proxy).ok()),
    ];
    made.into_iter()
        .flatten()
        .map(|proxy| proxy.no_proxy(NoProxy::from_string(&none_for)))
        .collect()
}

/// Finds the addresses of names.
struct Names {
    #[cfg(test)]
    only: Option<ForTests>,
}

/// That a name has no address.
#[derive(Debug)]
struct Unfound {
    /// Whether the machine has no way to ask, so that it says nothing of
    /// the name.
    alone: bool,
}

impl fmt::Display for Unfound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the name has no address")
    }
}

impl StdError for Unfound {}

impl Resolve for Names {
    fn resolve(&self, name: Name) -> Resolving {
        #[cfg(test)]
        if let Some(only) = &self.only {
            let named = only.names.iter().find(|(known, _)| known == name.as_str());
            let found = named.map(|(_, address)| Box::new([*address].into_iter()) as Addrs);
            return Box::pin(async { found.ok_or_else(|| Unfound { alone: false }.into()) });
        }
        Box::pin(async move {
            if is_localhost(name.as_str()) {
                let here = [Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()];
                return Ok(Box::new(here.map(|ip| SocketAddr::new(ip, 0)).into_iter()) as Addrs);
            }
            match tokio::net::lookup_host((name.as_str(), 0)).await {
                Ok(found) => Ok(Box::new(found.collect::<Vec<_>>().into_iter()) as Addrs),
                Err(_) => Err(Unfound { alone: !has_a_way_out() }.into()),
            }
        })
    }
}

/// Whether the machine knows a way to other networks. A UDP socket that is
/// connected sends nothing: the kernel only looks for the way. The addresses
/// are those that documents use (RFC 5737, RFC 3849).
fn has_a_way_out() -> bool {
    let way = |from: SocketAddr, to: &str| {
        let socket = UdpSocket::bind(from)?;
        socket.connect((to, 9))
    };
    let missing = |way: io::Result<()>| {
        way.is_err_and(|error| error.kind() == io::ErrorKind::NetworkUnreachable)
    };
    !(missing(way((Ipv4Addr::UNSPECIFIED, 0).into(), "192.0.2.1"))
        && way((Ipv6Addr::UNSPECIFIED, 0).into(), "2001:db8::1").is_err())
}

/// What `error` of an exchange with `host` means to a person.
pub(crate) fn problem_of(error: &reqwest::Error, host: &str) -> Problem {
    let host = host.to_owned();
    let connects = error.is_connect();
    let mut cause: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(now) = cause {
        if let Some(problem) = problem_in(now, &host, connects) {
            return problem;
        }
        // An I/O error that wraps another says the other's cause as its own.
        let inner = now.downcast_ref::<io::Error>().and_then(io::Error::get_ref);
        cause = inner.map(|inner| inner as &(dyn StdError + 'static)).or_else(|| now.source());
    }
    if error.is_timeout() {
        Problem::TooSlow { host }
    } else if connects {
        Problem::NotReached { host }
    } else {
        Problem::BrokenOff { host }
    }
}

/// What one of the causes alone says.
fn problem_in(cause: &(dyn StdError + 'static), host: &str, connects: bool) -> Option<Problem> {
    let host = host.to_owned();
    if let Some(unfound) = cause.downcast_ref::<Unfound>() {
        return Some(if unfound.alone {
            Problem::NoNetwork
        } else {
            Problem::NameNotFound { host }
        });
    }
    if let Some(tls) = cause.downcast_ref::<rustls::Error>() {
        return match tls {
            rustls::Error::InvalidCertificate(why) => {
                Some(Problem::NotTrusted { host, why: distrust(why) })
            }
            rustls::Error::NoCertificatesPresented => {
                Some(Problem::NotTrusted { host, why: Distrust::Other })
            }
            _ => None,
        };
    }
    if let Some(http) = cause.downcast_ref::<hyper::Error>() {
        return if http.is_parse() {
            // What came may be anything, so nothing of it is told.
            Some(Problem::Unreadable { host, what: "it is not HTTP".to_owned() })
        } else if http.is_incomplete_message() || http.is_timeout() {
            // The one time it keeps is that of a server that is not there.
            Some(Problem::BrokenOff { host })
        } else {
            None
        };
    }
    let io = cause.downcast_ref::<io::Error>()?;
    match io.kind() {
        io::ErrorKind::TimedOut => Some(Problem::TooSlow { host }),
        io::ErrorKind::NetworkUnreachable | io::ErrorKind::NetworkDown => Some(Problem::NoNetwork),
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput
            if io.get_ref().is_none_or(|inner| !inner.is::<rustls::Error>()) =>
        {
            Some(Problem::Unreadable { host, what: "its body is not as HTTP has it".to_owned() })
        }
        _ if connects => None,
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => Some(Problem::BrokenOff { host }),
        _ => None,
    }
}

fn distrust(why: &CertificateError) -> Distrust {
    match why {
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            Distrust::OtherName
        }
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => Distrust::Expired,
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            Distrust::NotYet
        }
        CertificateError::UnknownIssuer => Distrust::Unknown,
        CertificateError::Revoked => Distrust::Revoked,
        _ => Distrust::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_names_the_proxies_and_never_one_for_this_computer() {
        let count = |set: &[(&str, &str)]| {
            let variable = |name: &str| {
                set.iter().find(|(known, _)| *known == name).map(|(_, value)| value.to_string())
            };
            proxies(variable)
        };
        assert!(count(&[]).is_empty());
        assert!(count(&[("no_proxy", "a.example")]).is_empty());
        assert_eq!(count(&[("https_proxy", "http://proxy.example:3128")]).len(), 1);
        let all = count(&[("all_proxy", "http://proxy.example:3128")]);
        assert_eq!(all.len(), 2);
        assert!(
            format!("{all:?}").contains("127.0.0.0/8") || format!("{all:?}").contains("localhost")
        );
    }

    #[test]
    fn a_sleep_is_told_from_a_wait_and_from_a_clock_that_was_set() {
        let before = Moment::now();
        let after = |steady, clock| {
            let (steady, clock) = (Duration::from_secs(steady), Duration::from_secs(clock));
            Moment(before.0 + steady, before.1 + clock).is_after_a_sleep_since(before)
        };
        assert!(after(5, 3_600));
        assert!(!after(3_600, 3_600));
        assert!(!after(5, 7), "the clock was set right");
        let back = Moment(before.0, before.1 - Duration::from_secs(3_600));
        assert!(!back.is_after_a_sleep_since(before));
    }

    #[test]
    fn connections_are_used_until_the_computer_slept() {
        let http = Web::new("tests/1", Limits::default()).settings().client().unwrap();
        let used = Moment::now();
        let mut open = Connections { http, used };
        let (minute, hour) = (Duration::from_mins(1), Duration::from_hours(1));
        for waited in [minute, 2 * hour] {
            assert!(open.at(Moment(used.0 + waited, used.1 + waited)).is_some());
        }
        assert!(open.at(Moment(used.0 + 2 * hour, used.1 + 3 * hour)).is_none());
    }

    #[tokio::test]
    async fn this_computer_s_names_are_not_looked_up() {
        let names = Names { only: None };
        for name in ["localhost", "app.localhost", "localhost."] {
            let found = names.resolve(name.parse().unwrap()).await.unwrap();
            assert!(found.into_iter().all(|address| address.ip().is_loopback()), "{name}");
        }
    }
}
