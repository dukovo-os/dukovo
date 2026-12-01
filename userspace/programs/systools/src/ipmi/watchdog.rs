// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Get Watchdog Timer (IPMI 2.0 section 27.4): the BMC's watchdog, which
//! resets or powers off the system when whatever started it stops
//! restarting it. Dukovo's kernel starts it (`watchdog`(8)); the answer
//! says who set it, how long it counts, what it does at zero and which
//! timer last expired.

use super::{Error, NETFN_APP, Result, Transport, command};

/// Get Watchdog Timer.
const GET_WATCHDOG_TIMER: u8 = 0x25;

/// Who the timer is for (table 27-6, byte 1 bits 2:0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimerUse {
    BiosFrb2,
    BiosPost,
    OsLoad,
    /// The system management software, the operating system's own.
    Os,
    Oem,
    /// 000b and the two values the table leaves out, by number.
    Other(u8),
}

impl TimerUse {
    fn of(code: u8) -> TimerUse {
        match code {
            1 => TimerUse::BiosFrb2,
            2 => TimerUse::BiosPost,
            3 => TimerUse::OsLoad,
            4 => TimerUse::Os,
            5 => TimerUse::Oem,
            other => TimerUse::Other(other),
        }
    }

    /// The words for the use, as the JSON has them.
    pub(crate) fn name(self) -> String {
        match self {
            TimerUse::BiosFrb2 => "BIOS FRB2".into(),
            TimerUse::BiosPost => "BIOS POST".into(),
            TimerUse::OsLoad => "OS load".into(),
            TimerUse::Os => "OS".into(),
            TimerUse::Oem => "OEM".into(),
            TimerUse::Other(code) => format!("other {code}"),
        }
    }
}

/// What the watchdog does when it counts down to zero (table 27-6, byte
/// 2 bits 2:0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    None,
    HardReset,
    PowerOff,
    PowerCycle,
    Other(u8),
}

impl Action {
    fn of(code: u8) -> Action {
        match code {
            0 => Action::None,
            1 => Action::HardReset,
            2 => Action::PowerOff,
            3 => Action::PowerCycle,
            other => Action::Other(other),
        }
    }

    /// The words for the action, as the JSON has them.
    pub(crate) fn name(self) -> String {
        match self {
            Action::None => "none".into(),
            Action::HardReset => "hard reset".into(),
            Action::PowerOff => "power off".into(),
            Action::PowerCycle => "power cycle".into(),
            Action::Other(code) => format!("other {code}"),
        }
    }
}

/// The timers whose expiration flag is set, from table 27-8, byte 5: bit
/// 1 is the BIOS FRB2 timer, up to bit 5 for the OEM's.
const EXPIRED: [(u8, &str); 5] = [
    (1, "the BIOS's FRB2 timer"),
    (2, "the BIOS's POST timer"),
    (3, "the OS loader's watchdog"),
    (4, "the OS's watchdog"),
    (5, "an OEM timer"),
];

/// What Get Watchdog Timer says (table 27-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Watchdog {
    pub used_by: TimerUse,
    pub running: bool,
    pub action: Action,
    /// The count the timer starts from, in seconds. The BMC counts in
    /// tenths of a second; a fraction is dropped.
    pub timeout_seconds: u32,
    /// What is left of the count, in seconds.
    pub remaining_seconds: u32,
    /// The timers that expired since their flags were last cleared, in
    /// words.
    pub expired: Vec<&'static str>,
}

/// Asks the BMC's watchdog timer.
///
/// # Errors
///
/// If the BMC refuses the command (one without a watchdog says invalid
/// command) or its answer is shorter than 8 bytes.
pub(crate) fn watchdog(link: &mut dyn Transport) -> Result<Watchdog> {
    let reply = command(link, NETFN_APP, GET_WATCHDOG_TIMER, &[])?;
    let [used, actions, _pre_timeout, flags, initial_low, initial_high, left_low, left_high, ..] =
        reply[..]
    else {
        return Err(Error::Malformed("the watchdog timer is cut short"));
    };
    let tenths = |low, high| u32::from(u16::from_le_bytes([low, high]));
    Ok(Watchdog {
        used_by: TimerUse::of(used & 0x07),
        running: used & 0x40 != 0,
        action: Action::of(actions & 0x07),
        timeout_seconds: tenths(initial_low, initial_high) / 10,
        remaining_seconds: tenths(left_low, left_high) / 10,
        expired: EXPIRED
            .iter()
            .filter(|(bit, _)| flags >> bit & 1 == 1)
            .map(|(_, words)| *words)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::sim::Sim;
    use super::*;

    #[test]
    fn a_running_timer_is_told_with_its_use_action_and_counts() {
        let mut bmc = Sim::new();
        // Used by the OS, running; hard reset, no pre-timeout; 30 s from
        // 300 tenths, 12.5 s left; nothing expired.
        bmc.watchdog = vec![0x44, 0x01, 0x00, 0x00, 0x2C, 0x01, 0x7D, 0x00];
        let timer = watchdog(&mut bmc).unwrap();
        assert_eq!(timer.used_by, TimerUse::Os);
        assert!(timer.running);
        assert_eq!(timer.action, Action::HardReset);
        assert_eq!((timer.timeout_seconds, timer.remaining_seconds), (30, 12));
        assert!(timer.expired.is_empty());
    }

    #[test]
    fn a_stopped_timer_that_expired_names_the_timer() {
        let mut bmc = Sim::new();
        // Not running, power cycle, the flags of the OS timer and the
        // OEM's.
        bmc.watchdog = vec![0x04, 0x03, 0x00, 0b11_0000, 0x10, 0x27, 0x00, 0x00];
        let timer = watchdog(&mut bmc).unwrap();
        assert!(!timer.running);
        assert_eq!(timer.action.name(), "power cycle");
        assert_eq!(timer.timeout_seconds, 1000);
        assert_eq!(timer.expired, ["the OS's watchdog", "an OEM timer"]);
    }

    #[test]
    fn the_other_uses_and_actions_are_named_by_number() {
        assert_eq!(TimerUse::of(1).name(), "BIOS FRB2");
        assert_eq!(TimerUse::of(2).name(), "BIOS POST");
        assert_eq!(TimerUse::of(3).name(), "OS load");
        assert_eq!(TimerUse::of(0).name(), "other 0");
        assert_eq!(Action::of(2).name(), "power off");
        assert_eq!(Action::of(7).name(), "other 7");
        assert_eq!(Action::of(0).name(), "none");
    }

    #[test]
    fn a_short_answer_and_a_bmc_without_the_command_are_refused() {
        let mut bmc = Sim::new();
        bmc.watchdog = vec![0x44, 0x01];
        assert!(matches!(watchdog(&mut bmc), Err(Error::Malformed(_))));
        bmc.watchdog.clear();
        assert!(matches!(watchdog(&mut bmc), Err(Error::Completion(0xC1))));
    }
}
