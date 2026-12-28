// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The addresses of a name, asked of the system's resolver (resolved(8)) by
//! a program that can open no file any more. The C library reads the
//! resolver's address and the names of hosts(5) from files at each lookup, and
//! takes as long over one as it likes; here the files are read once, before,
//! and the lookup ends when the fetch does.

use std::fs::File;
use std::io::{self, Read as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use netproto::dns;
use sysapi::random;

/// The file that names the resolvers, and the most of it that is read: it
/// has a few lines.
const RESOLVERS: &str = "/etc/resolv.conf";
const RESOLVERS_MOST: u64 = 64 << 10;

/// The file with the addresses that whoever runs this computer gives names,
/// which go before the resolver's: with 0.0.0.0 many block a server. Lists for
/// that have some megabytes.
const HOSTS: &str = "/etc/hosts";
const HOSTS_MOST: u64 = 16 << 20;

/// Where resolved(8) answers: whom to ask where the file names nobody.
const RESOLVED: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 53);

/// The port of DNS.
const PORT: u16 = 53;

/// The largest answer over UDP, which is what fits into one packet
/// everywhere. A name with more addresses than that has room for gives none.
const ANSWER_MOST: usize = 1232;

/// How often a resolver is asked, and how long an answer is waited for. A
/// resolver with too much to do drops a question, and counts on another.
const TIMES: usize = 3;
const AGAIN: Duration = Duration::from_secs(5);

/// The resolvers of this computer, and the names it has itself.
pub(crate) struct Resolvers {
    hosts: String,
    servers: Vec<SocketAddr>,
    again: Duration,
}

/// One of the two questions about a name, and the addresses that answered it.
struct Asked {
    id: u16,
    query: Vec<u8>,
    found: Option<Vec<IpAddr>>,
}

impl Resolvers {
    /// Those that the system names.
    pub(crate) fn of_system() -> Resolvers {
        // Without the one file it is resolved that is asked, and without the
        // other about every name.
        let servers = servers_in(&text_of(RESOLVERS, RESOLVERS_MOST));
        Resolvers { hosts: text_of(HOSTS, HOSTS_MOST), servers, again: AGAIN }
    }

    /// The addresses of `host` with `port`, one of IPv4 and one of IPv6 in
    /// turn: a computer that has only one of the two reaches one of the first
    /// few.
    pub(crate) fn addresses(
        &self,
        host: &str,
        port: u16,
        until: Instant,
    ) -> io::Result<Vec<SocketAddr>> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(ip, port)]);
        }
        let own = own_addresses(&self.hosts, host);
        if !own.is_empty() {
            return Ok(own.into_iter().map(|ip| SocketAddr::new(ip, port)).collect());
        }
        let mut last = io::Error::new(io::ErrorKind::NotFound, "no resolver is named");
        for server in &self.servers {
            match self.ask(*server, host, until) {
                Ok([v4, v6]) => {
                    let (mut v4, mut v6) = (v4.into_iter(), v6.into_iter());
                    let mut found = Vec::new();
                    loop {
                        let pair = [v4.next(), v6.next()];
                        if pair == [None, None] {
                            return Ok(found);
                        }
                        found
                            .extend(pair.into_iter().flatten().map(|ip| SocketAddr::new(ip, port)));
                    }
                }
                Err(why) => last = why,
            }
        }
        Err(last)
    }

    /// The addresses of `host` that `server` knows, of IPv4 and of IPv6.
    fn ask(&self, server: SocketAddr, host: &str, until: Instant) -> io::Result<[Vec<IpAddr>; 2]> {
        let any: IpAddr = if server.is_ipv4() {
            Ipv4Addr::UNSPECIFIED.into()
        } else {
            Ipv6Addr::UNSPECIFIED.into()
        };
        let socket = UdpSocket::bind((any, 0))?;
        socket.connect(server)?;
        let id = u16::from_ne_bytes(random::bytes()?);
        let question = |kind, id| {
            let query = dns::query(host, kind, id, ANSWER_MOST as u16)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it is no name"))?;
            io::Result::Ok(Asked { id, query, found: None })
        };
        let mut asked = [question(dns::A, id)?, question(dns::AAAA, id ^ 1)?];
        let is_missing = |asked: &[Asked; 2]| asked.iter().any(|one| one.found.is_none());
        let mut answer = [0; ANSWER_MOST];
        for _ in 0..TIMES {
            for one in asked.iter().filter(|one| one.found.is_none()) {
                socket.send(&one.query)?;
            }
            let end = until.min(Instant::now() + self.again);
            while is_missing(&asked) {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                socket.set_read_timeout(Some(left))?;
                let length = match socket.recv(&mut answer) {
                    Ok(length) => length,
                    Err(why) if is_late(&why) => break,
                    Err(why) => return Err(why),
                };
                for one in &mut asked {
                    if one.is_answered_by(&answer[..length]) {
                        one.found = addresses_in(&answer[..length]);
                    }
                }
            }
        }
        // What one question gave is enough.
        let [v4, v6] = asked.map(|one| one.found.unwrap_or_default());
        if v4.is_empty() && v6.is_empty() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "the name has no address"));
        }
        Ok([v4, v6])
    }
}

impl Asked {
    /// Whether `answer` is the one to this question.
    fn is_answered_by(&self, answer: &[u8]) -> bool {
        dns::header(answer).is_some_and(|header| header.id == self.id)
            && dns::question(&self.query).is_some_and(|asked| dns::answers(answer, &asked))
    }
}

/// The first `most` bytes of the file at `path` as text, with what is no
/// UTF-8 in it replaced; none of one that cannot be read.
fn text_of(path: &str, most: u64) -> String {
    let mut bytes = Vec::new();
    let _ = File::open(path).and_then(|file| file.take(most).read_to_end(&mut bytes));
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The addresses that the lines of `hosts` give `name` (hosts(5)).
fn own_addresses(hosts: &str, name: &str) -> Vec<IpAddr> {
    let name = name.trim_end_matches('.');
    let lines = hosts.lines().map(|line| line.split('#').next().unwrap_or_default());
    let its = lines.filter_map(|line| {
        let mut words = line.split_whitespace();
        let ip = words.next()?;
        words.any(|word| word.eq_ignore_ascii_case(name)).then(|| ip.parse().ok()).flatten()
    });
    its.collect()
}

/// Whether `why` says that nothing came in time.
fn is_late(why: &io::Error) -> bool {
    matches!(why.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// The resolvers that the lines of `text` name (resolv.conf(5)), and
/// resolved if they name none.
fn servers_in(text: &str) -> Vec<SocketAddr> {
    let named = text.lines().filter_map(|line| line.strip_prefix("nameserver"));
    let mut named: Vec<IpAddr> =
        named.filter_map(|rest| rest.split_whitespace().next()?.parse().ok()).collect();
    if named.is_empty() {
        named.push(RESOLVED.into());
    }
    named.into_iter().map(|ip| SocketAddr::new(ip, PORT)).collect()
}

/// The addresses that `answer` gives; none if it does not read. A name that
/// leads to another has that one's among them.
fn addresses_in(answer: &[u8]) -> Option<Vec<IpAddr>> {
    let answers = dns::records(answer)?.into_iter().filter(|record| record.section == 0);
    let address = |record: dns::Record| {
        let data = answer.get(record.data.0..record.data.1)?;
        match record.rtype {
            dns::A => <[u8; 4]>::try_from(data).ok().map(IpAddr::from),
            dns::AAAA => <[u8; 16]>::try_from(data).ok().map(IpAddr::from),
            _ => None,
        }
    };
    Some(answers.filter_map(address).collect())
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, SocketAddr, UdpSocket};
    use std::thread;
    use std::time::{Duration, Instant};

    use netproto::dns;

    use super::{ANSWER_MOST, Resolvers, servers_in};

    /// A resolver that gives each question to `answer` with how many came
    /// before it, and sends what that makes of it.
    fn resolvers(
        answer: impl Fn(usize, &[u8], &dns::Question) -> Vec<Vec<u8>> + Send + 'static,
    ) -> Resolvers {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let server = socket.local_addr().unwrap();
        thread::spawn(move || {
            let mut query = [0; ANSWER_MOST];
            for number in 0.. {
                let Ok((length, from)) = socket.recv_from(&mut query) else { return };
                let query = &query[..length];
                for said in answer(number, query, &dns::question(query).unwrap()) {
                    let _ = socket.send_to(&said, from);
                }
            }
        });
        Resolvers { hosts: String::new(), servers: vec![server], again: Duration::from_millis(200) }
    }

    fn ips(of: &[&str]) -> Vec<IpAddr> {
        of.iter().map(|ip| ip.parse().unwrap()).collect()
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(20)
    }

    #[test]
    fn a_name_has_its_addresses_of_both_kinds_in_turn() {
        let all = ips(&["93.184.216.34", "93.184.216.35", "93.184.216.36", "2606:4700::1"]);
        let found = resolvers(move |_, query, question| {
            assert_eq!(question.name, "example.org");
            vec![dns::address_answer(query, question, &all, 60)]
        });
        let found = found.addresses("example.org", 443, soon()).unwrap();
        let wanted: Vec<SocketAddr> =
            ips(&["93.184.216.34", "2606:4700::1", "93.184.216.35", "93.184.216.36"])
                .into_iter()
                .map(|ip| (ip, 443).into())
                .collect();
        assert_eq!(found, wanted);
    }

    #[test]
    fn a_question_that_was_dropped_is_asked_again() {
        let found = resolvers(|number, query, question| {
            let ips = ips(&["93.184.216.34"]);
            if number < 2 { vec![] } else { vec![dns::address_answer(query, question, &ips, 60)] }
        });
        assert_eq!(found.addresses("example.org", 443, soon()).unwrap().len(), 1);
    }

    #[test]
    fn only_the_answer_to_the_question_counts() {
        let found = resolvers(|_, query, question| {
            let sly = ips(&["203.0.113.9"]);
            let mut other_number = dns::address_answer(query, question, &sly, 60);
            other_number[0] ^= 0x80;
            let other_name = dns::query("example.net", question.qtype, 0, 1232).unwrap();
            let mut other_name = [&query[..2], &other_name[2..]].concat();
            other_name =
                dns::address_answer(&other_name, &dns::question(&other_name).unwrap(), &sly, 60);
            let right = dns::address_answer(query, question, &ips(&["93.184.216.34"]), 60);
            vec![b"no message".to_vec(), other_number, other_name, right]
        });
        let found = found.addresses("example.org", 443, soon()).unwrap();
        assert_eq!(found, ["93.184.216.34:443".parse().unwrap()]);
    }

    #[test]
    fn a_name_without_an_address_and_a_resolver_that_is_silent_give_none() {
        let none =
            resolvers(|_, query, question| vec![dns::address_answer(query, question, &[], 60)]);
        assert!(none.addresses("example.org", 443, soon()).is_err());
        assert!(none.addresses("a..example.org", 443, soon()).is_err());
        let mut silent = resolvers(|_, _, _| vec![]);
        silent.again = Duration::from_secs(60);
        let began = Instant::now();
        assert!(silent.addresses("example.org", 443, began + Duration::from_millis(50)).is_err());
        assert!(began.elapsed() < Duration::from_secs(20), "it waits longer than the fetch lasts");
    }

    #[test]
    fn an_address_and_a_name_of_this_computer_are_asked_of_nobody() {
        let hosts = "127.0.0.1 localhost\n0.0.0.0 ads.example Track.example # not these\n\
                     93.184.216.34 example.org\n2606:4700::1\texample.org\nx y.example\n";
        let nobody = Resolvers { hosts: hosts.into(), servers: vec![], again: Duration::ZERO };
        let of = |host| nobody.addresses(host, 443, soon()).unwrap_or_default();
        assert_eq!(of("track.example"), ["0.0.0.0:443".parse().unwrap()]);
        assert_eq!(of("example.org.").len(), 2);
        assert!(["these", "y.example", "0.0.0.0.example"].map(of).concat().is_empty());
        assert_eq!(
            nobody.addresses("2606:4700::1", 443, soon()).unwrap(),
            ["[2606:4700::1]:443".parse().unwrap()]
        );
        assert!(nobody.addresses("example.net", 443, soon()).is_err());
    }

    #[test]
    fn the_resolvers_are_those_of_the_file() {
        let text = "# nameserver 1.1.1.1\nsearch lan\nnameserver 127.0.0.53\nnameserver\n\
                    nameserver x\nnameserver ::1 # here\n";
        let wanted: Vec<SocketAddr> =
            vec!["127.0.0.53:53".parse().unwrap(), "[::1]:53".parse().unwrap()];
        assert_eq!(servers_in(text), wanted);
        assert_eq!(servers_in("search lan\n"), ["127.0.0.53:53".parse().unwrap()]);
    }
}
