// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `browse` and `watch`: the lines that tell a client what is on the
//! networks. mdns-sd gives one listener for each type of service, so the
//! clients share it: [`Hub`] keeps what each type's listener found, and
//! each client compares that with what it was told.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use mdns_sd::{Receiver, ResolvedService, ServiceDaemon, ServiceEvent};

use super::{WORKSTATION, link_local, service_type};

/// How often a client's thread looks for what is new.
pub(super) const TICK: Duration = Duration::from_millis(100);

/// DNS-SD's question for the types of service a network has (RFC 6763,
/// section 9).
const TYPES: &str = "_services._dns-sd._udp.local.";

/// The most services, or types of service, kept of one question: the
/// network decides how many answer.
const FOUND_MAX: usize = 512;

/// What a line is about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    /// A service, by its name and type.
    Service { name: String, kind: String },
    /// A WS-Discovery device, by its endpoint.
    Device(String),
}

impl Key {
    /// The line that says it is gone.
    fn gone(&self) -> String {
        match self {
            Key::Service { name, kind } => format!("gone\tservice\t{name}\t{kind}"),
            Key::Device(endpoint) => format!("gone\tdevice\t{endpoint}"),
        }
    }
}

/// What is there, each with the line that tells of it.
pub(super) type There = BTreeMap<Key, String>;

/// What a question has been answered with: a service and its line by its
/// full name, or for [`TYPES`] the types' names alone.
type Found = BTreeMap<String, Option<(Key, String)>>;

/// A question being asked for the clients that want its answers.
struct Browsing {
    events: Receiver<ServiceEvent>,
    found: Found,
    users: usize,
}

/// The questions being asked, by the type asked for.
pub(super) struct Hub {
    daemon: ServiceDaemon,
    browsing: Mutex<BTreeMap<String, Browsing>>,
}

impl Hub {
    pub(super) fn new(daemon: ServiceDaemon) -> Hub {
        Hub { daemon, browsing: Mutex::default() }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Browsing>> {
        self.browsing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes what has come for every question.
    fn drain(&self, browsing: &mut BTreeMap<String, Browsing>) {
        for (ty, question) in browsing {
            while let Ok(event) = question.events.try_recv() {
                take(&mut question.found, ty == TYPES, event);
            }
            // mdns-sd ends a listener that falls behind: ask anew, which
            // gives what is cached again.
            if question.events.is_disconnected()
                && let Ok(events) = self.daemon.browse(ty)
            {
                question.events = events;
                question.found.clear();
            }
        }
    }
}

/// Adds to `found`, or takes from it, what `event` says.
fn take(found: &mut Found, types: bool, event: ServiceEvent) {
    let (name, told) = match event {
        ServiceEvent::ServiceFound(_, name) if types => (service_type(&name), None),
        ServiceEvent::ServiceResolved(service) if !types => {
            (service.fullname.clone(), Some(told(&service)))
        }
        ServiceEvent::ServiceRemoved(_, name) => {
            found.remove(&if types { service_type(&name) } else { name });
            return;
        }
        _ => return,
    };
    if found.len() < FOUND_MAX || found.contains_key(&name) {
        found.insert(name, told);
    }
}

/// `text` from the network as a field of a line: without the tabs and
/// line ends that part fields, and other control characters.
fn field(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// The key and the line of `service`.
fn told(service: &ResolvedService) -> (Key, String) {
    // As `resolve` gives them: IPv4 first, without link-local IPv6 ones.
    let mut addresses: Vec<(bool, IpAddr)> = service
        .addresses
        .iter()
        .map(|a| (a.is_ipv6(), a.to_ip_addr()))
        .filter(|(_, a)| !link_local(a))
        .collect();
    addresses.sort();
    let addresses: Vec<String> = addresses.iter().map(|(_, a)| a.to_string()).collect();
    let txt: Vec<String> = service
        .txt_properties
        .iter()
        .map(|p| field(&format!("{}={}", p.key(), p.val_str())))
        .collect();
    let instance = service
        .fullname
        .strip_suffix(&format!(".{}", service.ty_domain))
        .unwrap_or(&service.fullname);
    let name = field(instance);
    let kind = field(service.ty_domain.trim_end_matches(".local."));
    let line = format!(
        "service\t{name}\t{kind}\t{}\t{}\t{}\t{}",
        field(service.host.trim_end_matches('.')),
        service.port,
        addresses.join(","),
        txt.join(";")
    );
    (Key::Service { name, kind }, line)
}

/// A client's share of the [`Hub`]'s questions, given up when dropped.
pub(super) struct Subscription<'h> {
    hub: &'h Hub,
    /// Whether every type the networks say they have is wanted.
    every: bool,
    types: BTreeSet<String>,
}

impl<'h> Subscription<'h> {
    /// A share in the questions for `types`, or for every type if none
    /// are named.
    pub(super) fn new(hub: &'h Hub, types: &[String]) -> Subscription<'h> {
        let mut this = Subscription { hub, every: types.is_empty(), types: BTreeSet::new() };
        let mut browsing = hub.lock();
        if this.every {
            this.join(&mut browsing, TYPES);
            this.join(&mut browsing, WORKSTATION);
        }
        for ty in types {
            this.join(&mut browsing, ty);
        }
        drop(browsing);
        this
    }

    /// Shares in the question for `ty`, asking it if no one does.
    fn join(&mut self, browsing: &mut BTreeMap<String, Browsing>, ty: &str) {
        if self.types.contains(ty) {
            return;
        }
        if let Some(question) = browsing.get_mut(ty) {
            question.users += 1;
        } else if let Ok(events) = self.hub.daemon.browse(ty) {
            browsing.insert(ty.into(), Browsing { events, found: Found::new(), users: 1 });
        } else {
            return;
        }
        self.types.insert(ty.into());
    }

    /// The services there are of the types wanted.
    pub(super) fn there(&mut self) -> There {
        let mut browsing = self.hub.lock();
        self.hub.drain(&mut browsing);
        if self.every
            && let Some(types) = browsing.get(TYPES)
        {
            let types: Vec<String> = types.found.keys().cloned().collect();
            for ty in types {
                self.join(&mut browsing, &ty);
            }
        }
        self.types
            .iter()
            .filter_map(|ty| browsing.get(ty))
            .flat_map(|question| question.found.values().flatten().cloned())
            .collect()
    }
}

impl Drop for Subscription<'_> {
    fn drop(&mut self) {
        let mut browsing = self.hub.lock();
        for ty in &self.types {
            let Some(question) = browsing.get_mut(ty) else { continue };
            question.users -= 1;
            if question.users == 0 {
                browsing.remove(ty);
                // Fails only as discoverd ends.
                let _ = self.hub.daemon.stop_browse(ty);
            }
        }
    }
}

/// What a client of `watch` has been told is there.
#[derive(Default)]
struct Told(There);

impl Told {
    /// The lines that bring the client from what it was told to `there`:
    /// what has gone, then what is new or changed.
    fn news(&mut self, there: There) -> Vec<String> {
        let gone = self.0.keys().filter(|key| !there.contains_key(key)).map(Key::gone);
        let mut lines: Vec<String> = gone.collect();
        let changed = there.iter().filter(|(key, line)| self.0.get(key) != Some(line));
        lines.extend(changed.map(|(_, line)| line.clone()));
        self.0 = there;
        lines
    }
}

/// Writes to `out` each change of what `there` gives, for as long as
/// `stays` says the client is there, which also waits between looks.
pub(super) fn watch(
    mut there: impl FnMut() -> There,
    mut stays: impl FnMut() -> io::Result<bool>,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut told = Told::default();
    loop {
        for line in told.news(there()) {
            writeln!(out, "{line}")?;
        }
        out.flush()?;
        if !stays()? {
            return Ok(());
        }
    }
}

/// Writes to `out` each service `there` gives until `until`, once, as it
/// is found, and then each device as it was last.
pub(super) fn browse(
    until: Instant,
    mut there: impl FnMut() -> There,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut services = BTreeSet::new();
    let mut devices = There::new();
    loop {
        for (key, line) in there() {
            if matches!(key, Key::Device(_)) {
                devices.insert(key, line);
            } else if services.insert(key) {
                writeln!(out, "{line}")?;
            }
        }
        out.flush()?;
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        thread::sleep(left.min(TICK));
    }
    for line in devices.values() {
        writeln!(out, "{line}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use mdns_sd::ServiceInfo;

    use super::*;

    fn resolved(name: &str, port: u16, txt: &[(&str, &str)]) -> ServiceEvent {
        let service = ServiceInfo::new(
            "_smb._tcp.local.",
            name,
            "nas.local.",
            "10.0.0.7,fe80::1,fd00::7",
            port,
            txt,
        )
        .unwrap()
        .as_resolved_service();
        ServiceEvent::ServiceResolved(Box::new(service))
    }

    fn there(events: Vec<ServiceEvent>) -> There {
        let mut found = Found::new();
        for event in events {
            take(&mut found, false, event);
        }
        found.into_values().flatten().collect()
    }

    fn removed(name: &str) -> ServiceEvent {
        ServiceEvent::ServiceRemoved("_smb._tcp.local.".into(), format!("{name}._smb._tcp.local."))
    }

    #[test]
    fn a_service_is_a_line_of_its_name_type_host_port_addresses_and_txt() {
        let there = there(vec![resolved("Tom's\tfiles", 445, &[("path", "a\nb")])]);
        assert_eq!(
            there.values().collect::<Vec<_>>(),
            ["service\tTom's files\t_smb._tcp\tnas.local\t445\t10.0.0.7,fd00::7\tpath=a b"]
        );
    }

    #[test]
    fn a_service_removed_is_no_longer_there() {
        assert!(there(vec![resolved("nas", 445, &[]), removed("nas")]).is_empty());
    }

    #[test]
    fn types_are_kept_and_removed_by_their_names() {
        let mut found = Found::new();
        let ty = "_http._tcp.local.".to_string();
        take(&mut found, true, ServiceEvent::ServiceFound(TYPES.into(), ty.clone()));
        assert_eq!(found.keys().collect::<Vec<_>>(), [&ty]);
        take(&mut found, true, ServiceEvent::ServiceRemoved(TYPES.into(), ty));
        assert!(found.is_empty());
    }

    #[test]
    fn no_more_is_kept_of_a_question_than_the_most() {
        let events = (0..FOUND_MAX + 10).map(|i| resolved(&format!("n{i}"), 1, &[])).collect();
        assert_eq!(there(events).len(), FOUND_MAX);
    }

    #[test]
    fn a_watch_tells_what_is_found_changed_and_gone_until_the_client_leaves() {
        let device = (Key::Device("urn:1".into()), "device\turn:1".to_string());
        let mut states = vec![
            there(vec![resolved("nas", 445, &[])]),
            there(vec![resolved("nas", 446, &[])]),
            // Found again as it was: nothing to tell.
            there(vec![resolved("nas", 446, &[])]),
            [device].into(),
            There::new(),
        ]
        .into_iter();
        let mut looks = states.len();
        let mut out = Vec::new();
        watch(
            || states.next().unwrap_or_default(),
            || {
                looks -= 1;
                Ok(looks > 0)
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "service\tnas\t_smb._tcp\tnas.local\t445\t10.0.0.7,fd00::7\t\n\
             service\tnas\t_smb._tcp\tnas.local\t446\t10.0.0.7,fd00::7\t\n\
             gone\tservice\tnas\t_smb._tcp\n\
             device\turn:1\n\
             gone\tdevice\turn:1\n"
        );
    }

    #[test]
    fn a_browse_tells_each_service_once_and_each_device_as_it_was_last() {
        let device = |name: &str| (Key::Device("urn:1".into()), format!("device\t{name}"));
        let mut first = there(vec![resolved("nas", 445, &[])]);
        first.extend([device("")]);
        let mut second = there(vec![resolved("nas", 446, &[])]);
        second.extend([device("PC")]);
        let mut states = vec![first, second].into_iter();
        let mut out = Vec::new();
        let until = Instant::now() + TICK + TICK / 2;
        browse(until, || states.next().unwrap_or_default(), &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "service\tnas\t_smb._tcp\tnas.local\t445\t10.0.0.7,fd00::7\t\ndevice\tPC\n"
        );
    }
}
