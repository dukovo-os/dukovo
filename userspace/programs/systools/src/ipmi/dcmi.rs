// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Data Center Manageability Interface (DCMI 1.5), which a server's
//! BMC may offer beside IPMI: what the whole machine draws in watts, a
//! limit on it, and the asset tag. The commands are of the group
//! extension network function, and the first byte of every request and
//! of every answer is the group's number, 0xDC (table 6-1 of the
//! specification).
//!
//! A BMC without DCMI answers each command "invalid command", 0xC1: the
//! reads here give `Ok(None)` for it, so that a caller tells a machine
//! with no DCMI from one that failed.
//!
//! The byte layouts are from DCMI 1.5, tables 6-3 (capabilities), 6-12 to
//! 6-14 (power reading), 6-15 to 6-20 (power limit) and 6-21 to 6-23
//! (asset tag). Places marked "for review" are from the specification as
//! remembered, not checked against a BMC.

use super::{Error, NETFN_GROUP_EXTENSION, Result, Transport, command, le16};

/// The group extension number of DCMI.
const GROUP: u8 = 0xDC;

/// Get DCMI Capabilities.
const GET_CAPABILITIES: u8 = 0x01;
/// Get Power Reading.
const GET_POWER_READING: u8 = 0x02;
/// Get Power Limit.
const GET_POWER_LIMIT: u8 = 0x03;
/// Set Power Limit.
const SET_POWER_LIMIT: u8 = 0x04;
/// Activate/Deactivate Power Limit.
const ACTIVATE_POWER_LIMIT: u8 = 0x05;
/// Get Asset Tag.
const GET_ASSET_TAG: u8 = 0x06;
/// Set Asset Tag.
const SET_ASSET_TAG: u8 = 0x08;

/// The parameter of Get DCMI Capabilities that lists what the BMC
/// supports.
const SUPPORTED_CAPABILITIES: u8 = 1;
/// The mode of Get Power Reading that gives the system's power
/// statistics (1), as against the enhanced statistics (2).
const SYSTEM_POWER_STATISTICS: u8 = 1;

/// Bytes of an asset tag in one Get or Set Asset Tag.
const PART: usize = 16;
/// The longest asset tag this program writes. The specification allows
/// 64 bytes; one is left for a BMC that keeps a terminator.
pub(crate) const ASSET_TAG_MAX: usize = 63;

/// Completion code of Get Power Limit when no limit was set (table 6-16).
const NO_LIMIT_SET: u8 = 0x80;

/// Sends a DCMI command, with the group number in front, and gives the
/// answer after the group number it must start with.
fn dcmi(link: &mut dyn Transport, cmd: u8, data: &[u8]) -> Result<Vec<u8>> {
    let mut request = vec![GROUP];
    request.extend_from_slice(data);
    let mut reply = command(link, NETFN_GROUP_EXTENSION, cmd, &request)?;
    if reply.first() != Some(&GROUP) {
        return Err(Error::Malformed("the DCMI answer does not start with the group number"));
    }
    reply.remove(0);
    Ok(reply)
}

/// `Ok(None)` for the answer "invalid command", which a BMC without DCMI
/// gives.
fn without_dcmi<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::Completion(0xC1)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// What Get DCMI Capabilities says of the supported capabilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Capabilities {
    /// The DCMI version, as 1.5.
    pub major: u8,
    pub minor: u8,
    /// Whether the BMC reads and limits the system's power.
    pub power_management: bool,
}

/// Asks what DCMI offers (parameter 1); `None` for a BMC without DCMI.
///
/// The answer's data is the platform's mandatory capabilities, its
/// optional ones, and the manageability access. Bit 0 of the second byte
/// is power management (for review: the byte's place is from DCMI 1.5
/// table 6-3 as remembered).
///
/// # Errors
///
/// If the BMC fails in another way than having no DCMI, or its answer is
/// cut short.
pub(crate) fn capabilities(link: &mut dyn Transport) -> Result<Option<Capabilities>> {
    let Some(reply) = without_dcmi(dcmi(link, GET_CAPABILITIES, &[SUPPORTED_CAPABILITIES]))? else {
        return Ok(None);
    };
    // The version, the revision of the parameter, and its data.
    let [major, minor, _revision, _mandatory, optional, ..] = reply[..] else {
        return Err(Error::Malformed("the DCMI capabilities are cut short"));
    };
    Ok(Some(Capabilities { major, minor, power_management: optional & 0x01 != 0 }))
}

/// What Get Power Reading says in mode 1 (table 6-14), the machine's draw
/// in watts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PowerReading {
    pub watts: u16,
    pub minimum: u16,
    pub maximum: u16,
    pub average: u16,
    /// The time the minimum, maximum and average are over, in
    /// milliseconds.
    pub period_ms: u32,
    /// Whether the BMC measures the power at all (bit 6 of the reading
    /// state byte).
    pub active: bool,
}

/// Reads the power the machine draws; `None` for a BMC without DCMI.
///
/// # Errors
///
/// If the BMC fails in another way, or its answer is cut short.
pub(crate) fn power_reading(link: &mut dyn Transport) -> Result<Option<PowerReading>> {
    let request = [SYSTEM_POWER_STATISTICS, 0, 0];
    let Some(reply) = without_dcmi(dcmi(link, GET_POWER_READING, &request))? else {
        return Ok(None);
    };
    // Four 16-bit watts, a 4-byte time stamp, the 4-byte period in
    // milliseconds, and the reading state.
    let (Some(period), Some(&state)) = (reply.get(12..16), reply.get(16)) else {
        return Err(Error::Malformed("the power reading is cut short"));
    };
    Ok(Some(PowerReading {
        watts: le16(&reply, 0)?,
        minimum: le16(&reply, 2)?,
        maximum: le16(&reply, 4)?,
        average: le16(&reply, 6)?,
        period_ms: u32::from_le_bytes([period[0], period[1], period[2], period[3]]),
        active: state & 0x40 != 0,
    }))
}

/// What the BMC does when the machine stays over its limit for the
/// correction time (table 6-17, exception actions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LimitAction {
    /// No action.
    None,
    /// A hard power off, with an entry in the log.
    PowerOff,
    /// Only an entry in the log (11h).
    Log,
    /// A number the maker defines (02h to 10h) or the table leaves out.
    Oem(u8),
}

impl LimitAction {
    fn of(code: u8) -> LimitAction {
        match code {
            0x00 => LimitAction::None,
            0x01 => LimitAction::PowerOff,
            0x11 => LimitAction::Log,
            other => LimitAction::Oem(other),
        }
    }

    fn code(self) -> u8 {
        match self {
            LimitAction::None => 0x00,
            LimitAction::PowerOff => 0x01,
            LimitAction::Log => 0x11,
            LimitAction::Oem(code) => code,
        }
    }

    /// The words for the action, as the JSON has them.
    pub(crate) fn name(self) -> String {
        match self {
            LimitAction::None => "none".into(),
            LimitAction::PowerOff => "power off".into(),
            LimitAction::Log => "log".into(),
            LimitAction::Oem(code) => format!("oem 0x{code:02X}"),
        }
    }
}

/// A limit on the machine's power (tables 6-16 and 6-18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PowerLimit {
    pub watts: u16,
    /// How long the machine may stay over the limit before the action,
    /// in milliseconds.
    pub correction_ms: u32,
    pub action: LimitAction,
    /// The period the BMC's power statistics for the limit are over, in
    /// seconds.
    pub sampling_seconds: u16,
}

impl PowerLimit {
    /// The limit a person sets with only the watts: the action is the log
    /// entry alone, never a power off, over a correction time and a
    /// sampling period of a second.
    pub(crate) fn watts(watts: u16) -> PowerLimit {
        PowerLimit { watts, correction_ms: 1000, action: LimitAction::Log, sampling_seconds: 1 }
    }
}

/// What Get Power Limit says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    /// The BMC has no limit set: completion code 0x80.
    NotSet,
    Set(PowerLimit),
}

/// Reads the power limit; `None` for a BMC without DCMI.
///
/// # Errors
///
/// If the BMC fails in another way, or its answer is cut short.
pub(crate) fn power_limit(link: &mut dyn Transport) -> Result<Option<Limit>> {
    let reply = match dcmi(link, GET_POWER_LIMIT, &[0, 0]) {
        Ok(reply) => reply,
        Err(Error::Completion(NO_LIMIT_SET)) => return Ok(Some(Limit::NotSet)),
        Err(Error::Completion(0xC1)) => return Ok(None),
        Err(error) => return Err(error),
    };
    // Two reserved bytes, the action, the watts, the 4-byte correction
    // time, two reserved bytes and the sampling period.
    let (Some(&action), Some(correction)) = (reply.get(2), reply.get(5..9)) else {
        return Err(Error::Malformed("the power limit is cut short"));
    };
    Ok(Some(Limit::Set(PowerLimit {
        watts: le16(&reply, 3)?,
        correction_ms: u32::from_le_bytes([
            correction[0],
            correction[1],
            correction[2],
            correction[3],
        ]),
        action: LimitAction::of(action),
        sampling_seconds: le16(&reply, 11)?,
    })))
}

/// Sets the power limit. It limits nothing until it is activated.
///
/// # Errors
///
/// If the BMC refuses the limit.
pub(crate) fn set_power_limit(link: &mut dyn Transport, limit: &PowerLimit) -> Result<()> {
    let mut request = vec![0, 0, limit.action.code()];
    request.extend_from_slice(&limit.watts.to_le_bytes());
    request.extend_from_slice(&limit.correction_ms.to_le_bytes());
    request.extend_from_slice(&[0, 0]);
    request.extend_from_slice(&limit.sampling_seconds.to_le_bytes());
    dcmi(link, SET_POWER_LIMIT, &request).map(|_| ())
}

/// Activates the power limit, or deactivates it.
///
/// # Errors
///
/// If the BMC refuses.
pub(crate) fn activate_power_limit(link: &mut dyn Transport, on: bool) -> Result<()> {
    dcmi(link, ACTIVATE_POWER_LIMIT, &[u8::from(on), 0, 0]).map(|_| ())
}

/// Reads the asset tag, 16 bytes at a time; `None` for a BMC without DCMI.
///
/// # Errors
///
/// If the BMC fails in another way, or reports a tag longer than DCMI
/// allows.
pub(crate) fn asset_tag(link: &mut dyn Transport) -> Result<Option<String>> {
    let mut tag = Vec::new();
    let mut total = PART;
    while tag.len() < total {
        let wanted = PART.min(total - tag.len());
        let request = [u8::try_from(tag.len()).unwrap_or(u8::MAX), wanted as u8];
        let Some(reply) = without_dcmi(dcmi(link, GET_ASSET_TAG, &request))? else {
            return Ok(None);
        };
        let [length, ref part @ ..] = reply[..] else {
            return Err(Error::Malformed("the asset tag is cut short"));
        };
        total = usize::from(length);
        if total > 64 {
            return Err(Error::Malformed("the asset tag is longer than DCMI allows"));
        }
        if part.is_empty() && total > tag.len() {
            return Err(Error::Malformed("the asset tag is cut short"));
        }
        tag.extend_from_slice(&part[..part.len().min(wanted)]);
    }
    tag.truncate(total);
    while tag.last() == Some(&0) {
        tag.pop();
    }
    Ok(Some(String::from_utf8_lossy(&tag).into_owned()))
}

/// Writes the asset tag, 16 bytes at a time: printable ASCII, up to
/// [`ASSET_TAG_MAX`] bytes, and none at all clears it.
///
/// # Errors
///
/// If `tag` is not what DCMI takes, or the BMC refuses it.
pub(crate) fn set_asset_tag(link: &mut dyn Transport, tag: &str) -> Result<()> {
    if tag.len() > ASSET_TAG_MAX || !tag.bytes().all(|byte| (0x20..=0x7E).contains(&byte)) {
        return Err(Error::Refused(format!(
            "an asset tag is up to {ASSET_TAG_MAX} printable ASCII characters"
        )));
    }
    let bytes = tag.as_bytes();
    // A tag of no bytes is one write of zero bytes, which sets the length
    // to zero.
    let mut parts: Vec<&[u8]> = bytes.chunks(PART).collect();
    if parts.is_empty() {
        parts.push(&[]);
    }
    let mut offset = 0;
    for part in parts {
        let mut request = vec![offset as u8, part.len() as u8];
        request.extend_from_slice(part);
        let reply = dcmi(link, SET_ASSET_TAG, &request)?;
        offset += part.len();
        if reply.first().is_some_and(|written| usize::from(*written) != offset) {
            return Err(Error::Malformed("the BMC kept an asset tag of another length"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::sim::Sim;
    use super::*;

    fn dcmi_bmc() -> Sim {
        let mut bmc = Sim::new();
        bmc.dcmi = true;
        bmc
    }

    #[test]
    fn a_bmc_without_dcmi_gives_none_for_every_read() {
        let mut bmc = Sim::new();
        assert_eq!(capabilities(&mut bmc).unwrap(), None);
        assert_eq!(power_reading(&mut bmc).unwrap(), None);
        assert_eq!(power_limit(&mut bmc).unwrap(), None);
        assert_eq!(asset_tag(&mut bmc).unwrap(), None);
    }

    #[test]
    fn the_capabilities_say_the_version_and_whether_power_is_managed() {
        let mut bmc = dcmi_bmc();
        let found = capabilities(&mut bmc).unwrap().unwrap();
        assert_eq!((found.major, found.minor), (1, 5));
        assert!(found.power_management);
        bmc.power_management = false;
        assert!(!capabilities(&mut bmc).unwrap().unwrap().power_management);
    }

    #[test]
    fn every_request_starts_with_the_group_number_and_every_answer_is_checked() {
        let mut bmc = dcmi_bmc();
        power_reading(&mut bmc).unwrap();
        assert_eq!(bmc.dcmi_requests, [(0x02, vec![0xDC, 1, 0, 0])]);
        bmc.dcmi_group = 0x00;
        let error = power_reading(&mut bmc).unwrap_err();
        assert!(matches!(error, Error::Malformed(_)), "{error}");
        assert!(error.to_string().contains("group number"), "{error}");
    }

    #[test]
    fn the_power_reading_has_the_draw_its_range_and_its_period() {
        let mut bmc = dcmi_bmc();
        let reading = power_reading(&mut bmc).unwrap().unwrap();
        assert_eq!(
            reading,
            PowerReading {
                watts: 312,
                minimum: 288,
                maximum: 388,
                average: 319,
                period_ms: 86_400_000,
                active: true,
            }
        );
        bmc.measuring = false;
        assert!(!power_reading(&mut bmc).unwrap().unwrap().active);
    }

    #[test]
    fn a_limit_that_was_never_set_is_not_set_and_a_set_one_is_read() {
        let mut bmc = dcmi_bmc();
        assert_eq!(power_limit(&mut bmc).unwrap(), Some(Limit::NotSet));
        let limit = PowerLimit {
            watts: 350,
            correction_ms: 6000,
            action: LimitAction::PowerOff,
            sampling_seconds: 30,
        };
        set_power_limit(&mut bmc, &limit).unwrap();
        assert_eq!(power_limit(&mut bmc).unwrap(), Some(Limit::Set(limit)));
        assert_eq!(bmc.dcmi_requests.last(), Some(&(0x03, vec![0xDC, 0, 0])));
    }

    #[test]
    fn a_limit_is_sent_in_the_layout_of_the_table() {
        let mut bmc = dcmi_bmc();
        set_power_limit(&mut bmc, &PowerLimit::watts(0x0123)).unwrap();
        assert_eq!(
            bmc.dcmi_requests,
            [(0x04, vec![0xDC, 0, 0, 0x11, 0x23, 0x01, 0xE8, 0x03, 0, 0, 0, 0, 1, 0])]
        );
    }

    #[test]
    fn a_limit_is_activated_and_deactivated() {
        let mut bmc = dcmi_bmc();
        activate_power_limit(&mut bmc, true).unwrap();
        activate_power_limit(&mut bmc, false).unwrap();
        assert_eq!(bmc.activations, [true, false]);
        assert_eq!(bmc.dcmi_requests[0], (0x05, vec![0xDC, 1, 0, 0]));
    }

    #[test]
    fn the_actions_are_named() {
        assert_eq!(LimitAction::of(0x11).name(), "log");
        assert_eq!(LimitAction::of(0x01).name(), "power off");
        assert_eq!(LimitAction::of(0x00).name(), "none");
        assert_eq!(LimitAction::of(0x05).name(), "oem 0x05");
        assert_eq!(LimitAction::Oem(0x05).code(), 0x05);
    }

    #[test]
    fn an_asset_tag_of_two_parts_is_written_and_read_back_whole() {
        let mut bmc = dcmi_bmc();
        let tag = "rack 12, row 3, slot 07 (spare)";
        set_asset_tag(&mut bmc, tag).unwrap();
        assert_eq!(bmc.asset_tag, tag.as_bytes());
        let writes: Vec<(u8, usize)> =
            bmc.dcmi_requests.iter().map(|(_, data)| (data[1], usize::from(data[2]))).collect();
        assert_eq!(writes, [(0, 16), (16, 15)]);
        assert_eq!(asset_tag(&mut bmc).unwrap().as_deref(), Some(tag));
    }

    #[test]
    fn a_short_tag_and_no_tag_are_one_part() {
        let mut bmc = dcmi_bmc();
        set_asset_tag(&mut bmc, "A7").unwrap();
        assert_eq!(asset_tag(&mut bmc).unwrap().as_deref(), Some("A7"));
        set_asset_tag(&mut bmc, "").unwrap();
        assert_eq!(asset_tag(&mut bmc).unwrap().as_deref(), Some(""));
        assert!(bmc.asset_tag.is_empty());
    }

    #[test]
    fn a_tag_of_sixty_three_characters_is_the_most() {
        let mut bmc = dcmi_bmc();
        let longest = "x".repeat(ASSET_TAG_MAX);
        set_asset_tag(&mut bmc, &longest).unwrap();
        assert_eq!(asset_tag(&mut bmc).unwrap().as_deref(), Some(longest.as_str()));
        let sent = bmc.dcmi_requests.len();
        for wrong in [&"x".repeat(ASSET_TAG_MAX + 1)[..], "tab\there", "caf\u{e9}", "line\n"] {
            let error = set_asset_tag(&mut bmc, wrong).unwrap_err();
            assert!(error.to_string().contains("printable ASCII"), "{error}");
        }
        assert_eq!(bmc.dcmi_requests.len(), sent, "nothing is sent for a tag that is refused");
    }

    #[test]
    fn a_tag_longer_than_dcmi_allows_is_not_read() {
        let mut bmc = dcmi_bmc();
        bmc.asset_tag = vec![b'x'; 70];
        assert!(matches!(asset_tag(&mut bmc), Err(Error::Malformed(_))));
    }
}
