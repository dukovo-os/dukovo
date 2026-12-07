// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CPU and memory node lists (ADR 0942): `linux.resources.cpu.cpus` and
//! `mems` in Linux's list form (`0-2,5`), the masks the kernel's
//! `resource_domain set_cpus` takes, and the machine's own CPUs and nodes
//! that a list is checked against.
//!
//! The machine's CPUs are the online ones of `/processes/stat`; its
//! nodes are the `nodeN_total_kib` lines of `/processes/meminfo`, or node
//! 0 alone where that file has none. When a list is refused for naming a
//! CPU or node the machine lacks, the message is Docker's, which Podman
//! and Compose users know.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;

use crate::proc;

/// The highest CPU or node number a list may name: far above any machine,
/// so that a range such as `0-4294967295` is refused rather than walked.
const NUMBER_MAX: u32 = 4095;

/// A set of CPU or node numbers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct List(BTreeSet<u32>);

impl List {
    /// The list `text` names, in Linux's list form: numbers and ranges
    /// (`3`, `0-2`) joined by commas, with no spaces.
    ///
    /// # Errors
    ///
    /// Text that is not such a list, or has a number above 4095.
    pub fn parse(text: &str) -> Result<List, ListError> {
        let bad = || ListError(text.to_string());
        let number = |part: &str| {
            let only_digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            part.parse::<u32>().ok().filter(|&n| only_digits && n <= NUMBER_MAX).ok_or_else(bad)
        };
        let mut set = BTreeSet::new();
        for item in text.split(',') {
            let (first, last) = match item.split_once('-') {
                Some((first, last)) => (number(first)?, number(last)?),
                None => (number(item)?, number(item)?),
            };
            if last < first {
                return Err(bad());
            }
            set.extend(first..=last);
        }
        Ok(List(set))
    }

    /// The list of the numbers `numbers` gives.
    pub fn of(numbers: impl IntoIterator<Item = u32>) -> List {
        List(numbers.into_iter().collect())
    }

    /// Whether the list has no number.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether every number of the list is in `other`.
    #[must_use]
    pub fn is_within(&self, other: &List) -> bool {
        self.0.is_subset(&other.0)
    }

    /// The list as the kernel's CPU mask: bit n % 8 of byte n / 8 for CPU
    /// n, as radix-process(2)'s `set_affinity` takes one.
    #[must_use]
    pub fn mask(&self) -> Vec<u8> {
        let Some(&highest) = self.0.last() else { return Vec::new() };
        let mut mask = vec![0u8; highest as usize / 8 + 1];
        for &cpu in &self.0 {
            mask[cpu as usize / 8] |= 1 << (cpu % 8);
        }
        mask
    }

    /// The list read from a kernel CPU mask.
    #[must_use]
    pub fn from_mask(mask: &[u8]) -> List {
        let numbers = mask.iter().enumerate().flat_map(|(at, byte)| {
            (0..8u32).filter(move |bit| byte & (1 << bit) != 0).map(move |bit| at as u32 * 8 + bit)
        });
        List::of(numbers)
    }

    /// The list as the memory nodes word `set_cpus` takes: bit n for node
    /// n. A node above 63 has no bit; the machine check refuses it first.
    #[must_use]
    pub fn nodes_word(&self) -> u64 {
        self.0.iter().filter(|&&node| node < 64).fold(0, |word, node| word | (1 << node))
    }

    /// The list read from a nodes word.
    #[must_use]
    pub fn from_nodes_word(word: u64) -> List {
        List::of((0..64).filter(|node| word & (1 << node) != 0))
    }
}

impl fmt::Display for List {
    /// Linux's list form, ranges joined: `0-2,5`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut numbers = self.0.iter().copied().peekable();
        let mut first = true;
        while let Some(start) = numbers.next() {
            let mut end = start;
            while numbers.next_if_eq(&(end + 1)).is_some() {
                end += 1;
            }
            if !first {
                f.write_str(",")?;
            }
            first = false;
            if start == end {
                write!(f, "{start}")?;
            } else {
                write!(f, "{start}-{end}")?;
            }
        }
        Ok(())
    }
}

/// Text that is no list of CPUs or nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListError(String);

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "is '{}', which is no list such as '0-2,5'", self.0)
    }
}

/// A list as the person wrote it, which a refusal quotes as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requested {
    /// The text given.
    pub text: String,
    /// The list it names.
    pub list: List,
}

impl Requested {
    /// The list `text` names, or `None` for no text, which leaves the
    /// domain's set as its parent's.
    ///
    /// # Errors
    ///
    /// Text that is no list.
    pub fn parse(text: &str) -> Result<Option<Requested>, ListError> {
        if text.is_empty() {
            return Ok(None);
        }
        Ok(Some(Requested { text: text.to_string(), list: List::parse(text)? }))
    }
}

/// The CPUs and memory nodes the machine has.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Machine {
    /// Its online CPUs.
    pub cpus: List,
    /// Its memory nodes.
    pub nodes: List,
}

impl Machine {
    /// What `stat` and `meminfo`, the text of `/processes/stat` and
    /// `/processes/meminfo`, say the machine has.
    #[must_use]
    pub fn from_files(stat: &[u8], meminfo: &[u8]) -> Machine {
        let cpus = List::of(proc::parse_stat(stat).cpus.iter().map(|(cpu, _)| *cpu));
        let nodes = proc::parse_meminfo(meminfo)
            .iter()
            .filter_map(|(key, _)| node_of(key))
            .collect::<Vec<_>>();
        let nodes = if nodes.is_empty() { List::of([0]) } else { List::of(nodes) };
        Machine { cpus, nodes }
    }

    /// The machine this runs on.
    ///
    /// # Errors
    ///
    /// When `/processes/stat` or `/processes/meminfo` cannot be read.
    pub fn read() -> io::Result<Machine> {
        let stat = fs::read(format!("{}/stat", proc::PROC))?;
        let meminfo = fs::read(format!("{}/meminfo", proc::PROC))?;
        Ok(Machine::from_files(&stat, &meminfo))
    }

    /// Checks the CPUs and nodes asked for against the machine's.
    ///
    /// # Errors
    ///
    /// Docker's message for a CPU or node the machine does not have.
    pub fn check(&self, cpus: Option<&Requested>, mems: Option<&Requested>) -> Result<(), String> {
        if let Some(cpus) = cpus.filter(|cpus| !cpus.list.is_within(&self.cpus)) {
            return Err(format!(
                "Requested CPUs are not available - requested {}, available: {}",
                cpus.text, self.cpus
            ));
        }
        if let Some(mems) = mems.filter(|mems| !mems.list.is_within(&self.nodes)) {
            return Err(format!(
                "Requested memory nodes are not available - requested {}, available: {}",
                mems.text, self.nodes
            ));
        }
        Ok(())
    }
}

/// The node of a `nodeN_total_kib` key of `meminfo`.
fn node_of(key: &str) -> Option<u32> {
    key.strip_prefix("node")?.strip_suffix("_total_kib")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> List {
        List::parse(text).unwrap()
    }

    #[test]
    fn a_list_is_numbers_and_ranges_and_prints_with_its_ranges_joined() {
        assert_eq!(list("0-2,5").to_string(), "0-2,5");
        assert_eq!(list("5,0,1,2").to_string(), "0-2,5");
        assert_eq!(list("3").to_string(), "3");
        assert_eq!(list("2-2").to_string(), "2");
        assert_eq!(list("0,1,2,3,7-8").to_string(), "0-3,7-8");
        assert_eq!(list("1,1,1").to_string(), "1");
        assert_eq!(List::default().to_string(), "");
    }

    #[test]
    fn text_that_is_no_list_is_refused() {
        for text in [
            "",
            "a",
            "1-",
            "-1",
            "3-1",
            "1,,2",
            "1, 2",
            " 1",
            "1-2-3",
            "+1",
            "0x1",
            "4096",
            "0-4294967295",
        ] {
            assert!(List::parse(text).is_err(), "{text:?}");
        }
        assert_eq!(
            List::parse("1,x").unwrap_err().to_string(),
            "is '1,x', which is no list such as '0-2,5'"
        );
        assert!(List::parse("4095").is_ok());
    }

    #[test]
    fn a_list_goes_to_the_kernels_mask_and_back() {
        assert_eq!(list("0,2").mask(), [0b101]);
        assert_eq!(list("1,3").mask(), [0b1010]);
        assert_eq!(list("8").mask(), [0, 1]);
        assert_eq!(list("0-9").mask(), [0xff, 0b11]);
        assert_eq!(List::default().mask(), Vec::<u8>::new());
        assert_eq!(List::from_mask(&[0xff, 0b11]), list("0-9"));
        assert_eq!(List::from_mask(&[0, 0]), List::default());
    }

    #[test]
    fn nodes_go_to_a_word_with_a_bit_each_and_back() {
        assert_eq!(list("0,1").nodes_word(), 0b11);
        assert_eq!(list("5").nodes_word(), 0b10_0000);
        assert_eq!(List::default().nodes_word(), 0);
        assert_eq!(List::from_nodes_word(0b101), list("0,2"));
    }

    #[test]
    fn no_text_is_no_request() {
        assert_eq!(Requested::parse("").unwrap(), None);
        let asked = Requested::parse("2,0,1").unwrap().unwrap();
        assert_eq!((asked.text.as_str(), asked.list.to_string().as_str()), ("2,0,1", "0-2"));
        assert!(Requested::parse("two").is_err());
    }

    fn machine() -> Machine {
        let stat =
            b"cpu0: user_ns=1 system_ns=2 idle_ns=3 switches=4\ncpu1: user_ns=1 system_ns=2 \
                     idle_ns=3 switches=4\ncpu2: user_ns=1 system_ns=2 idle_ns=3 switches=4\n\
                     cpu3: user_ns=1 system_ns=2 idle_ns=3 switches=4\ncpus: 4\n";
        let meminfo =
            b"total: 2097152 KiB\nfree: 1000 KiB\nnode0_free_kib: 5\nnode0_total_kib: 1048576\n\
                        node1_free_kib: 6\nnode1_total_kib: 1048576\n";
        Machine::from_files(stat, meminfo)
    }

    #[test]
    fn the_machine_has_the_cpus_of_stat_and_the_nodes_of_meminfo() {
        let machine = machine();
        assert_eq!(machine.cpus.to_string(), "0-3");
        assert_eq!(machine.nodes.to_string(), "0-1");
    }

    #[test]
    fn a_meminfo_without_node_lines_is_one_node() {
        let machine = Machine::from_files(b"cpu0: user_ns=1\n", b"total: 1 KiB\n");
        assert_eq!(machine.nodes.to_string(), "0");
        assert_eq!(machine.cpus.to_string(), "0");
    }

    #[test]
    fn a_cpu_the_machine_lacks_fails_with_dockers_words() {
        let machine = machine();
        let ask = |text: &str| Requested::parse(text).unwrap();
        assert_eq!(machine.check(ask("0-3").as_ref(), None), Ok(()));
        assert_eq!(machine.check(ask("1,3").as_ref(), ask("1").as_ref()), Ok(()));
        assert_eq!(machine.check(None, None), Ok(()));
        assert_eq!(
            machine.check(ask("0-63").as_ref(), None),
            Err("Requested CPUs are not available - requested 0-63, available: 0-3".into())
        );
        assert_eq!(
            machine.check(ask("4").as_ref(), None),
            Err("Requested CPUs are not available - requested 4, available: 0-3".into())
        );
        assert_eq!(
            machine.check(None, ask("5").as_ref()),
            Err("Requested memory nodes are not available - requested 5, available: 0-1".into())
        );
        // The CPUs are checked first, as Docker checks them.
        assert!(machine.check(ask("9").as_ref(), ask("9").as_ref()).unwrap_err().contains("CPUs"));
    }
}
