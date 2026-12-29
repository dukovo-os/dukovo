// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! WS-Discovery's messages (version 2005/04, which Windows speaks), for
//! discoverd(8): the Probe and what answers it, and the WS-Transfer Get
//! that asks a Windows computer for its name. Everything read here comes
//! from another computer, so each field is bounded and one with a
//! control character is refused, as the fields are printed to terminals.
//! The XML is searched for elements by their local names, which needs no
//! XML parser. The `ws-discovery` fuzz target feeds it.

use std::net::{Ipv4Addr, SocketAddrV4};

/// The most devices read from one message.
const MATCHES_MAX: usize = 32;
/// The longest endpoint, types, XAddrs and path of a description.
const ENDPOINT_MAX: usize = 256;
const TYPES_MAX: usize = 512;
const XADDRS_MAX: usize = 1024;
const PATH_MAX: usize = 256;
/// The longest computer name, in characters: a DNS label's length.
const NAME_MAX: usize = 63;

/// A device as a ProbeMatch says it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Its endpoint's address, a URN that stays the same.
    pub endpoint: String,
    /// The types it says it is, as `wsdp:Device pub:Computer`.
    pub types: String,
    /// Where it describes itself, its XAddrs, by spaces.
    pub xaddrs: String,
}

impl Match {
    /// Whether it is a Windows computer, or one that says it is.
    #[must_use]
    pub fn is_computer(&self) -> bool {
        self.types.split(' ').any(|t| t == "pub:Computer")
    }
}

/// The start of an envelope of a message to `to` of the kind `action`,
/// numbered `id`, with `more` header elements.
fn envelope(to: &str, action: &str, id: &str, more: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:wsa=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" \
         xmlns:wsd=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\">\
         <soap:Header>\
         <wsa:To>{to}</wsa:To>\
         <wsa:Action>{action}</wsa:Action>\
         <wsa:MessageID>{id}</wsa:MessageID>\
         {more}\
         </soap:Header>\
         <soap:Body>{body}</soap:Body>\
         </soap:Envelope>"
    )
}

/// The Probe for any type, numbered `id`.
#[must_use]
pub fn probe(id: &str) -> String {
    envelope(
        "urn:schemas-xmlsoap-org:ws:2005:04:discovery",
        "http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe",
        id,
        "",
        "<wsd:Probe/>",
    )
}

/// The devices of a ProbeMatches message, `text`, that answers the probe
/// numbered `id`: none for another message.
#[must_use]
pub fn probe_matches(text: &str, id: &str) -> Vec<Match> {
    if !text.contains("ProbeMatches") || element(text, "RelatesTo").map(str::trim) != Some(id) {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut rest = text;
    while let Some(at) = find_open(rest, "ProbeMatch") {
        rest = &rest[at..];
        let end = find_close(rest, "ProbeMatch").unwrap_or(rest.len());
        let one = &rest[..end];
        let field = |name, max| {
            let words = element(one, name).unwrap_or_default().split_whitespace();
            let field = words.collect::<Vec<_>>().join(" ");
            (field.len() <= max && field.chars().all(printable)).then_some(field)
        };
        if let (Some(endpoint), Some(types), Some(xaddrs)) =
            (field("Address", ENDPOINT_MAX), field("Types", TYPES_MAX), field("XAddrs", XADDRS_MAX))
            && !endpoint.is_empty()
        {
            matches.push(Match { endpoint, types, xaddrs });
        }
        if matches.len() == MATCHES_MAX {
            break;
        }
        rest = &rest[end..];
    }
    matches
}

/// Where to ask a device that answered from `from` for its description:
/// the first of `xaddrs` that is plain HTTP at that very address, and the
/// path there. None if `from` is not an address of a local network, or
/// no XAddrs is at it: what a device says must not send this machine to
/// another one.
#[must_use]
pub fn description_at(xaddrs: &str, from: Ipv4Addr) -> Option<(SocketAddrV4, &str)> {
    if !from.is_private() && !from.is_link_local() {
        return None;
    }
    xaddrs.split(' ').find_map(|url| {
        let rest = url.strip_prefix("http://")?;
        let (authority, path) = rest.find('/').map_or((rest, "/"), |slash| rest.split_at(slash));
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (authority, 80),
        };
        let fits = host.parse() == Ok(from)
            && port != 0
            && path.len() <= PATH_MAX
            && path.bytes().all(|b| b.is_ascii_graphic());
        fits.then(|| (SocketAddrV4::new(from, port), path))
    })
}

/// The HTTP request that asks the device `endpoint` at `address` and
/// `path` for its description (WS-Transfer's Get), numbered `id`, from
/// the endpoint `sender`.
#[must_use]
pub fn get_request(
    address: SocketAddrV4,
    path: &str,
    endpoint: &str,
    id: &str,
    sender: &str,
) -> String {
    let endpoint = endpoint.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let more = format!(
        "<wsa:ReplyTo><wsa:Address>\
         http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous\
         </wsa:Address></wsa:ReplyTo>\
         <wsa:From><wsa:Address>{sender}</wsa:Address></wsa:From>"
    );
    let body =
        envelope(&endpoint, "http://schemas.xmlsoap.org/ws/2004/09/transfer/Get", id, &more, "");
    format!(
        "POST {path} HTTP/1.1\r\n\
         Host: {address}\r\n\
         Content-Type: application/soap+xml\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {body}",
        body.len()
    )
}

/// The computer's name in `answer`, a device's answer to the Get as far
/// as it has come: the NAME of
/// `<pub:Computer>NAME/Workgroup:GROUP</pub:Computer>`, or of
/// `NAME\Domain:GROUP`. None while that element has not come whole, and
/// for an answer that is not a success.
#[must_use]
pub fn computer_name(answer: &[u8]) -> Option<String> {
    let answer = String::from_utf8_lossy(answer);
    let (head, body) = answer.split_once("\r\n\r\n")?;
    if head.split_whitespace().nth(1) != Some("200") {
        return None;
    }
    let name = element(body, "Computer")?.split(['/', '\\']).next()?.trim();
    let name = name.replace("&apos;", "'").replace("&amp;", "&");
    let fits = !name.is_empty() && name.chars().count() <= NAME_MAX;
    (fits && name.chars().all(printable)).then_some(name)
}

/// Whether `c` shows as itself: no control character, and none of those
/// that hide text or turn it around.
fn printable(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Where the first element of local name `name` (any prefix) opens in
/// `text`.
fn find_open(text: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find('<').map(|a| a + from) {
        let tag = &text[at + 1..];
        // A '<' ends a name too, so that a run of them is read once.
        let local = tag.split([' ', '\t', '\r', '\n', '>', '/', '<']).next().unwrap_or_default();
        let local = local.rsplit(':').next().unwrap_or_default();
        if local == name && !tag.starts_with('/') {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// Where the first element of local name `name` in `text` closes: past
/// its closing tag.
fn find_close(text: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find("</").map(|a| a + from) {
        let tag = &text[at + 2..];
        let end = tag.find(['>', '<'])?;
        if tag[..end].trim_end().rsplit(':').next() == Some(name) {
            return Some(at + 2 + end + 1);
        }
        from = at + 2;
    }
    None
}

/// The text of the first element of local name `name` in `text`.
fn element<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let at = find_open(text, name)?;
    let start = at + text[at..].find('>')? + 1;
    if text[..start].ends_with("/>") {
        return Some("");
    }
    let end = start + text[start..].find("</")?;
    Some(&text[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "urn:uuid:11111111-2222-4333-8444-555555555555";

    /// A ProbeMatches message answering `ID` with `matches` in it.
    fn answer(matches: &str) -> String {
        format!(
            "<s:Envelope xmlns:s=\"x\"><s:Header><a:RelatesTo>{ID}</a:RelatesTo></s:Header>\
             <s:Body><d:ProbeMatches>{matches}</d:ProbeMatches></s:Body></s:Envelope>"
        )
    }

    fn one(endpoint: &str) -> String {
        format!(
            "<d:ProbeMatch><a:EndpointReference><a:Address>{endpoint}</a:Address>\
             </a:EndpointReference><d:Types/></d:ProbeMatch>"
        )
    }

    /// A device's answer to the Get with `computer` as its element.
    fn description(computer: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/soap+xml\r\n\r\n\
             <s:Envelope><s:Body><wsdp:Relationship><wsdp:Host>\
             <wsdp:Types>pub:Computer</wsdp:Types>\
             <pub:Computer>{computer}</pub:Computer>\
             </wsdp:Host></wsdp:Relationship></s:Body></s:Envelope>"
        )
    }

    #[test]
    fn probe_matches_are_read_for_their_probe_alone() {
        assert!(probe(ID).contains(ID));
        let text = answer(&format!(
            "<d:ProbeMatch><a:EndpointReference><a:Address>urn:uuid:1234</a:Address>\
             </a:EndpointReference><d:Types>wsdp:Device\n pub:Computer</d:Types>\
             <d:XAddrs>http://10.0.0.5:5357/x</d:XAddrs></d:ProbeMatch>{}",
            one("urn:uuid:5678")
        ));
        let matches = probe_matches(&text, ID);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].endpoint, "urn:uuid:1234");
        assert_eq!(matches[0].types, "wsdp:Device pub:Computer");
        assert_eq!(matches[0].xaddrs, "http://10.0.0.5:5357/x");
        assert!(matches[0].is_computer());
        assert_eq!(
            (matches[1].endpoint.as_str(), matches[1].types.as_str()),
            ("urn:uuid:5678", "")
        );
        assert!(!matches[1].is_computer());
        assert!(probe_matches(&text, "urn:uuid:other").is_empty());
    }

    #[test]
    fn hostile_probe_matches_are_bounded_and_refused() {
        let many: String = (0..100).map(|i| one(&format!("urn:{i}"))).collect();
        assert_eq!(probe_matches(&answer(&many), ID).len(), MATCHES_MAX);
        let long = one(&"x".repeat(ENDPOINT_MAX + 1));
        assert!(probe_matches(&answer(&long), ID).is_empty());
        assert!(probe_matches(&answer(&one("urn:\u{1b}[2J")), ID).is_empty());
        let open = answer(&"<".repeat(60_000));
        assert!(probe_matches(&open, ID).is_empty());
        let whole = answer(&one("urn:1"));
        for cut in 0..whole.len() {
            assert!(probe_matches(&whole[..cut], ID).len() <= 1);
        }
    }

    #[test]
    fn only_the_address_that_answered_is_asked() {
        let from = Ipv4Addr::new(192, 168, 1, 5);
        let xaddrs = "https://192.168.1.5/a http://192.168.1.9:5357/b http://pc:5357/c \
                      http://192.168.1.5:5357/d";
        assert_eq!(description_at(xaddrs, from), Some((SocketAddrV4::new(from, 5357), "/d")));
        assert_eq!(
            description_at("http://192.168.1.5", from),
            Some((SocketAddrV4::new(from, 80), "/"))
        );
        for refused in [
            "http://192.168.1.9:5357/b",
            "http://127.0.0.1:5357/b",
            "https://192.168.1.5:5357/b",
            "http://192.168.1.5:0/b",
            "http://192.168.1.5:70000/b",
            "http://192.168.1.5/\r\nX: y",
            "",
        ] {
            assert_eq!(description_at(refused, from), None, "{refused}");
        }
        for away in ["8.8.8.8", "127.0.0.1", "0.0.0.0", "239.255.255.250"] {
            let url = format!("http://{away}/x");
            assert_eq!(description_at(&url, away.parse().unwrap()), None, "{away}");
        }
    }

    #[test]
    fn a_get_names_the_device_and_the_length_of_its_body() {
        let address = "10.0.0.5:5357".parse().unwrap();
        let request = get_request(address, "/x", "urn:a<b&c", ID, "urn:uuid:me");
        assert!(request.starts_with("POST /x HTTP/1.1\r\nHost: 10.0.0.5:5357\r\n"));
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(body.contains("<wsa:To>urn:a&lt;b&amp;c</wsa:To>"));
        assert!(body.contains("transfer/Get</wsa:Action>"));
    }

    #[test]
    fn a_computers_name_is_read_from_its_description() {
        for (computer, name) in [
            ("DESKTOP-4F/Workgroup:WORKGROUP", "DESKTOP-4F"),
            ("PC1\\Domain:example", "PC1"),
            ("Tom&apos;s &amp; Co/Workgroup:X", "Tom's & Co"),
        ] {
            assert_eq!(computer_name(description(computer).as_bytes()).as_deref(), Some(name));
        }
    }

    #[test]
    fn a_cut_or_hostile_description_names_nothing() {
        let whole = description("PC1/Workgroup:W");
        let named = whole.find("</pub:Computer>").unwrap() + 2;
        for cut in 0..named {
            assert_eq!(computer_name(&whole.as_bytes()[..cut]), None, "{cut}");
        }
        for computer in ["", "/Workgroup:W", "a\u{1b}[2J/W:x", "a\nb/W:x", "a\u{202e}b/W:x"] {
            assert_eq!(computer_name(description(computer).as_bytes()), None, "{computer:?}");
        }
        assert_eq!(computer_name(description(&"a".repeat(64)).as_bytes()), None);
        let refused = whole.replace("200 OK", "404 Not Found");
        assert_eq!(computer_name(refused.as_bytes()), None);
        assert_eq!(computer_name(&[0xff; 100]), None);
    }
}
