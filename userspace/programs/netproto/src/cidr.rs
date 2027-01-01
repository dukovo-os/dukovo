// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! IP addresses with the networks they are on, as `10.0.2.15/24`.

use std::net::{Ipv4Addr, Ipv6Addr};

/// An IPv4 address and the length of its network's prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr {
    /// The address.
    pub ip: Ipv4Addr,
    /// The prefix's length, up to 32.
    pub prefix: u8,
}

impl Cidr {
    /// `10.0.2.15/24`, or an address alone, which is a /32.
    pub fn parse(text: &str) -> Option<Cidr> {
        let (ip, prefix) = match text.split_once('/') {
            Some((ip, prefix)) => (ip, prefix.parse().ok().filter(|&prefix| prefix <= 32)?),
            None => (text, 32),
        };
        Some(Cidr { ip: ip.parse().ok()?, prefix })
    }

    /// The bits of its network.
    pub fn mask(self) -> u32 {
        u32::MAX.checked_shl(32 - u32::from(self.prefix)).unwrap_or(0)
    }

    /// The network's first address.
    pub fn network(self) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(self.ip) & self.mask())
    }

    /// The address that reaches every host of the network: none for a
    /// /31 or /32, which have no such address.
    pub fn broadcast(self) -> Option<Ipv4Addr> {
        (self.prefix < 31).then(|| Ipv4Addr::from(u32::from(self.ip) | !self.mask()))
    }

    /// Whether `ip` is on its network.
    pub fn contains(self, ip: Ipv4Addr) -> bool {
        u32::from(ip) & self.mask() == u32::from(self.network())
    }
}

impl std::fmt::Display for Cidr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.ip, self.prefix)
    }
}

/// An IPv6 address and the length of its network's prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr6 {
    /// The address.
    pub ip: Ipv6Addr,
    /// The prefix's length, up to 128.
    pub prefix: u8,
}

impl Cidr6 {
    /// `2001:db8::5/64`, or an address alone, which is a /128.
    pub fn parse(text: &str) -> Option<Cidr6> {
        let (ip, prefix) = match text.split_once('/') {
            Some((ip, prefix)) => (ip, prefix.parse().ok().filter(|&prefix| prefix <= 128)?),
            None => (text, 128),
        };
        Some(Cidr6 { ip: ip.parse().ok()?, prefix })
    }

    fn mask(self) -> u128 {
        u128::MAX.checked_shl(128 - u32::from(self.prefix)).unwrap_or(0)
    }

    /// The network's first address.
    pub fn network(self) -> Ipv6Addr {
        Ipv6Addr::from(u128::from(self.ip) & self.mask())
    }

    /// Whether `ip` is on its network.
    pub fn contains(self, ip: Ipv6Addr) -> bool {
        u128::from(ip) & self.mask() == u128::from(self.network())
    }
}

impl std::fmt::Display for Cidr6 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.ip, self.prefix)
    }
}
