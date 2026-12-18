// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chassis commands (IPMI 2.0 section 28): Chassis Identify, the
//! light or beeper that lets a person find the machine in a rack; Get
//! Chassis Status, the power state and the faults the chassis reports; and
//! Get and Set System Boot Options, which tell the next start where to
//! boot from.

use super::{Error, NETFN_CHASSIS, Result, Transport, command, committed};

/// Get Chassis Status.
const GET_CHASSIS_STATUS: u8 = 0x01;
/// Set System Boot Options.
const SET_BOOT_OPTIONS: u8 = 0x08;
/// Get System Boot Options.
const GET_BOOT_OPTIONS: u8 = 0x09;
/// Chassis Identify.
const CHASSIS_IDENTIFY: u8 = 0x04;

/// What the identify light is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Identify {
    /// On for this many seconds, 1 to 255.
    Seconds(u8),
    /// On until it is turned off. The interval is sent as 0 and the force
    /// bit, bit 0 of the second byte, says it is ignored.
    ForceOn,
    /// Off: an interval of 0.
    Off,
}

/// Sets the identify light.
///
/// # Errors
///
/// If the BMC refuses the command, as one with no identify light does.
pub(crate) fn identify(link: &mut dyn Transport, what: Identify) -> Result<()> {
    let data: &[u8] = &match what {
        Identify::Seconds(seconds) => [seconds, 0],
        Identify::ForceOn => [0, 1],
        Identify::Off => [0, 0],
    };
    // The force byte is optional and a BMC of the 1.5 specification
    // refuses it, so only the force-on request sends it.
    let data = if what == Identify::ForceOn { data } else { &data[..1] };
    command(link, NETFN_CHASSIS, CHASSIS_IDENTIFY, data).map(|_| ())
}

/// Where the identify light stands (table 28-3, byte 4, bits 5:4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IdentifyState {
    Off,
    /// On for an interval that ends by itself.
    Timed,
    /// On until it is turned off.
    On,
}

impl IdentifyState {
    /// The word for the state, as the JSON has it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            IdentifyState::Off => "off",
            IdentifyState::Timed => "timed",
            IdentifyState::On => "on",
        }
    }
}

/// What Get Chassis Status says (table 28-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChassisStatus {
    pub power_on: bool,
    /// The words for each bit set in the last power event byte, in the
    /// order of the bits; empty when the BMC reports none.
    pub last_power_event: Vec<&'static str>,
    /// `None` when the BMC does not say whether it supports the state.
    pub identify: Option<IdentifyState>,
    pub drive_fault: bool,
    pub cooling_fault: bool,
}

/// The bits of the last power event byte (table 28-3, byte 3).
const LAST_POWER_EVENTS: [&str; 5] =
    ["AC failed", "power overload", "power interlock", "power fault", "turned on by a command"];

/// Get Chassis Status: the power state is the first byte of the answer,
/// the last power event the second, the miscellaneous state the third.
///
/// # Errors
///
/// If the BMC refuses the command or its answer is shorter than three
/// bytes.
pub(crate) fn chassis_status(link: &mut dyn Transport) -> Result<ChassisStatus> {
    let reply = command(link, NETFN_CHASSIS, GET_CHASSIS_STATUS, &[])?;
    let [power, event, misc, ..] = reply[..] else {
        return Err(Error::Malformed("the chassis status is cut short"));
    };
    // Bit 6 of the third byte says the BMC reports the identify state in
    // bits 5:4: off, timed on, on until turned off. 11b is reserved.
    let identify = if misc & 0x40 == 0 {
        None
    } else {
        match misc >> 4 & 3 {
            0 => Some(IdentifyState::Off),
            1 => Some(IdentifyState::Timed),
            2 => Some(IdentifyState::On),
            _ => None,
        }
    };
    Ok(ChassisStatus {
        power_on: power & 0x01 != 0,
        last_power_event: LAST_POWER_EVENTS
            .iter()
            .enumerate()
            .filter(|(bit, _)| event >> bit & 1 == 1)
            .map(|(_, words)| *words)
            .collect(),
        identify,
        drive_fault: misc & 0x04 != 0,
        cooling_fault: misc & 0x08 != 0,
    })
}

// The parameters of table 28-14 that the boot commands use.
const BOOT_SET_IN_PROGRESS: u8 = 0;
const BOOT_FLAG_VALID_CLEARING: u8 = 3;
const BOOT_FLAGS: u8 = 5;

/// The values of the "set in progress" parameter, as for the LAN
/// settings (table 28-14, parameter 0).
const SET_COMPLETE: u8 = 0;
const SET_STARTED: u8 = 1;
const COMMIT_WRITE: u8 = 2;

/// Bit 3 of parameter 3, "BMC boot flag valid bit clearing" (table
/// 28-14): the BMC does not clear the valid bit of the boot flags when no
/// Chassis Control command comes within 60 seconds. A shutdown that runs
/// longer would otherwise lose the request. This is bit 3 as the table
/// lists the five bits, in the order power-up, reset, watchdog, 60-second
/// timeout, PEF; the bit's place is from memory of the table, for review.
const KEEP_FLAGS_AFTER_TIMEOUT: u8 = 0x08;

/// The device the next start boots from (table 28-14, parameter 5, data
/// 2 bits 5:2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootDevice {
    /// No override: the firmware's own order.
    None,
    /// The network, by PXE (0001b).
    Network,
    /// The default hard drive (0010b).
    Disk,
    /// The firmware's setup screen (0110b).
    Setup,
    /// The CD or DVD drive (0101b).
    Cd,
    /// Another selector of the table, by its number.
    Other(u8),
}

impl BootDevice {
    fn of(selector: u8) -> BootDevice {
        match selector {
            0b0000 => BootDevice::None,
            0b0001 => BootDevice::Network,
            0b0010 => BootDevice::Disk,
            0b0101 => BootDevice::Cd,
            0b0110 => BootDevice::Setup,
            other => BootDevice::Other(other),
        }
    }

    fn selector(self) -> u8 {
        match self {
            BootDevice::None => 0b0000,
            BootDevice::Network => 0b0001,
            BootDevice::Disk => 0b0010,
            BootDevice::Cd => 0b0101,
            BootDevice::Setup => 0b0110,
            BootDevice::Other(selector) => selector & 0x0F,
        }
    }

    /// The word for the device, as the JSON has it.
    pub(crate) fn name(self) -> String {
        match self {
            BootDevice::None => "none".into(),
            BootDevice::Network => "network".into(),
            BootDevice::Disk => "disk".into(),
            BootDevice::Setup => "setup".into(),
            BootDevice::Cd => "cd".into(),
            BootDevice::Other(selector) => format!("other {selector}"),
        }
    }
}

/// The boot flags (table 28-14, parameter 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Boot {
    pub device: BootDevice,
    /// Whether the firmware boots in EFI mode, not as a legacy PC.
    pub efi: bool,
    /// Whether the request holds for every start, not for the next only.
    pub persistent: bool,
    /// Whether the flags are valid: when they are not, the firmware boots
    /// as it would without them.
    pub valid: bool,
}

/// One boot option parameter's data, without its revision and selector
/// bytes; `None` when the BMC does not have the parameter (completion
/// code 0x80).
fn boot_parameter(link: &mut dyn Transport, number: u8) -> Result<Option<Vec<u8>>> {
    match command(link, NETFN_CHASSIS, GET_BOOT_OPTIONS, &[number, 0, 0]) {
        Ok(reply) => Ok(Some(reply.get(2..).unwrap_or(&[]).to_vec())),
        Err(Error::Completion(0x80)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn set_boot_parameter(link: &mut dyn Transport, number: u8, data: &[u8]) -> Result<()> {
    let mut request = vec![number];
    request.extend_from_slice(data);
    command(link, NETFN_CHASSIS, SET_BOOT_OPTIONS, &request).map(|_| ())
}

/// Reads the boot flags (parameter 5).
///
/// # Errors
///
/// If the BMC does not answer or keeps no boot flags.
pub(crate) fn read_boot(link: &mut dyn Transport) -> Result<Boot> {
    let data = boot_parameter(link, BOOT_FLAGS)?
        .ok_or_else(|| Error::Refused("this BMC keeps no boot flags".into()))?;
    let [first, second, ..] = data[..] else {
        return Err(Error::Malformed("the boot flags are cut short"));
    };
    Ok(Boot {
        device: BootDevice::of(second >> 2 & 0x0F),
        efi: first & 0x20 != 0,
        persistent: first & 0x40 != 0,
        valid: first & 0x80 != 0,
    })
}

/// Sets what the next start boots from, for that start only, or takes
/// the request back with [`BootDevice::None`]. The EFI bit stays as the
/// BMC has it.
///
/// The write goes between the "set in progress" and "set complete"
/// writes of parameter 0, and parameter 3 is read and written back with
/// [`KEEP_FLAGS_AFTER_TIMEOUT`] set.
///
/// # Errors
///
/// If another change is in progress, or the BMC refuses a parameter.
pub(crate) fn set_boot_next(link: &mut dyn Transport, device: BootDevice) -> Result<()> {
    let efi = read_boot(link)?.efi;
    let first = match device {
        BootDevice::None => 0x00,
        _ => 0x80 | if efi { 0x20 } else { 0x00 },
    };
    let flags = [first, device.selector() << 2, 0, 0, 0];
    // A BMC without the parameter takes the change without the marks.
    let Some(state) = boot_parameter(link, BOOT_SET_IN_PROGRESS)? else {
        return write_boot_flags(link, flags);
    };
    if state.first().is_some_and(|byte| byte & 0x03 == SET_STARTED) {
        return Err(Error::Refused(
            "another change to the BMC's boot options is in progress".into(),
        ));
    }
    set_boot_parameter(link, BOOT_SET_IN_PROGRESS, &[SET_STARTED])?;
    let changed = write_boot_flags(link, flags)
        .and_then(|()| committed(set_boot_parameter(link, BOOT_SET_IN_PROGRESS, &[COMMIT_WRITE])));
    // The state goes back to complete whether the change worked or not,
    // so that a failed change does not leave the options locked.
    let finished = set_boot_parameter(link, BOOT_SET_IN_PROGRESS, &[SET_COMPLETE]);
    changed.and(finished)
}

/// Writes the flags and keeps the BMC from clearing them while the
/// system shuts down.
fn write_boot_flags(link: &mut dyn Transport, flags: [u8; 5]) -> Result<()> {
    if let Some(&[kept, ..]) = boot_parameter(link, BOOT_FLAG_VALID_CLEARING)?.as_deref()
        && kept & KEEP_FLAGS_AFTER_TIMEOUT == 0
    {
        let data = [kept | KEEP_FLAGS_AFTER_TIMEOUT];
        set_boot_parameter(link, BOOT_FLAG_VALID_CLEARING, &data)?;
    }
    set_boot_parameter(link, BOOT_FLAGS, &flags)
}

#[cfg(test)]
mod tests {
    use super::super::sim::Sim;
    use super::*;

    #[test]
    fn identify_sends_the_interval_or_the_force_bit() {
        let mut bmc = Sim::new();
        identify(&mut bmc, Identify::Seconds(30)).unwrap();
        identify(&mut bmc, Identify::ForceOn).unwrap();
        identify(&mut bmc, Identify::Off).unwrap();
        assert_eq!(bmc.identifies, [vec![30], vec![0, 1], vec![0]]);
    }

    #[test]
    fn a_bmc_without_the_command_says_so() {
        let mut bmc = Sim::new();
        bmc.identify_refused = true;
        let error = identify(&mut bmc, Identify::Seconds(5)).unwrap_err();
        assert!(error.to_string().contains("invalid command"), "{error}");
    }

    #[test]
    fn the_chassis_status_says_the_power_the_identify_state_and_the_faults() {
        let mut bmc = Sim::new();
        let status = chassis_status(&mut bmc).unwrap();
        assert!(status.power_on);
        assert!(status.last_power_event.is_empty());
        assert_eq!(status.identify, Some(IdentifyState::Off));
        assert!(!status.drive_fault && !status.cooling_fault);
        // Power restore policy "always on" and a power fault in the first
        // byte; AC failed and a command's power up as the last event; the
        // identify state on until turned off, with a drive and a cooling
        // fault.
        bmc.chassis_status = Some(vec![0b0100_1001, 0b1_0001, 0b0110_1100]);
        let status = chassis_status(&mut bmc).unwrap();
        assert_eq!(status.last_power_event, ["AC failed", "turned on by a command"]);
        assert_eq!(status.identify, Some(IdentifyState::On));
        assert_eq!(status.identify.map(IdentifyState::name), Some("on"));
        assert!(status.drive_fault && status.cooling_fault);
    }

    #[test]
    fn the_identify_state_is_told_only_when_the_bmc_says_it_has_it() {
        let mut bmc = Sim::new();
        bmc.chassis_status = Some(vec![0x00, 0x00, 0b0001_0000]);
        assert_eq!(chassis_status(&mut bmc).unwrap().identify, None);
        bmc.chassis_status = Some(vec![0x00, 0x00, 0b0101_0000]);
        assert_eq!(chassis_status(&mut bmc).unwrap().identify, Some(IdentifyState::Timed));
        bmc.chassis_status = Some(vec![0x00, 0x00, 0b0111_0000]);
        assert_eq!(chassis_status(&mut bmc).unwrap().identify, None);
    }

    #[test]
    fn a_short_chassis_status_and_a_refusing_bmc_are_errors() {
        let mut bmc = Sim::new();
        bmc.chassis_status = Some(vec![0x01, 0x00]);
        assert!(matches!(chassis_status(&mut bmc), Err(Error::Malformed(_))));
        bmc.chassis_status = None;
        assert!(matches!(chassis_status(&mut bmc), Err(Error::Completion(0xC1))));
    }

    #[test]
    fn the_boot_flags_are_decoded() {
        let mut bmc = Sim::new();
        let boot = read_boot(&mut bmc).unwrap();
        assert_eq!(
            boot,
            Boot { device: BootDevice::None, efi: false, persistent: false, valid: false }
        );
        // Valid, persistent, EFI, boot from the CD or DVD drive.
        bmc.boot.insert(5, vec![0b1110_0000, 0b0001_0100, 0, 0, 0]);
        let boot = read_boot(&mut bmc).unwrap();
        assert_eq!(boot, Boot { device: BootDevice::Cd, efi: true, persistent: true, valid: true });
        for (code, device) in [
            (0b0001, BootDevice::Network),
            (0b0010, BootDevice::Disk),
            (0b0110, BootDevice::Setup),
            (0b0011, BootDevice::Other(3)),
        ] {
            bmc.boot.insert(5, vec![0x80, code << 2 | 0b1000_0011, 0, 0, 0]);
            assert_eq!(read_boot(&mut bmc).unwrap().device, device);
        }
        assert_eq!(BootDevice::Other(3).name(), "other 3");
        assert_eq!(BootDevice::Setup.name(), "setup");
    }

    #[test]
    fn a_bmc_with_no_boot_flags_says_so() {
        let mut bmc = Sim::new();
        bmc.boot.remove(&5);
        let error = read_boot(&mut bmc).unwrap_err();
        assert_eq!(error.to_string(), "this BMC keeps no boot flags");
    }

    #[test]
    fn the_next_boot_is_set_between_in_progress_and_complete_and_kept_past_the_timeout() {
        let mut bmc = Sim::new();
        set_boot_next(&mut bmc, BootDevice::Network).unwrap();
        assert_eq!(
            bmc.boot_sets,
            [
                (0, vec![1]),
                (3, vec![0x08]),
                (5, vec![0x80, 0b0000_0100, 0, 0, 0]),
                (0, vec![2]),
                (0, vec![0]),
            ]
        );
        assert_eq!(
            read_boot(&mut bmc).unwrap(),
            Boot { device: BootDevice::Network, efi: false, persistent: false, valid: true }
        );
    }

    #[test]
    fn the_flags_already_kept_are_not_written_again_and_other_bits_are_kept() {
        let mut bmc = Sim::new();
        bmc.boot.insert(3, vec![0b1_0001]);
        set_boot_next(&mut bmc, BootDevice::Setup).unwrap();
        assert!(bmc.boot_sets.contains(&(3, vec![0b1_1001])));
        bmc.boot_sets.clear();
        bmc.boot.insert(3, vec![0b1_1001]);
        set_boot_next(&mut bmc, BootDevice::Disk).unwrap();
        assert!(bmc.boot_sets.iter().all(|(number, _)| *number != 3), "{:?}", bmc.boot_sets);
    }

    #[test]
    fn the_efi_bit_stays_and_none_takes_the_request_back() {
        let mut bmc = Sim::new();
        bmc.boot.insert(5, vec![0x20, 0, 0, 0, 0]);
        set_boot_next(&mut bmc, BootDevice::Disk).unwrap();
        assert_eq!(bmc.boot[&5], [0xA0, 0b1000, 0, 0, 0]);
        set_boot_next(&mut bmc, BootDevice::None).unwrap();
        assert_eq!(bmc.boot[&5], [0x00, 0, 0, 0, 0]);
        assert!(!read_boot(&mut bmc).unwrap().valid);
    }

    #[test]
    fn a_change_in_progress_is_not_broken_into_and_a_refusal_still_ends_it() {
        let mut bmc = Sim::new();
        bmc.boot.insert(0, vec![0x01]);
        let error = set_boot_next(&mut bmc, BootDevice::Disk).unwrap_err();
        assert!(error.to_string().contains("in progress"), "{error}");
        assert!(bmc.boot_sets.is_empty());
        bmc.boot.insert(0, vec![0x00]);
        bmc.refuse_boot_parameter = Some(5);
        let result = set_boot_next(&mut bmc, BootDevice::Disk);
        assert!(matches!(result, Err(Error::Completion(0xCC))));
        assert_eq!(bmc.boot_sets.last(), Some(&(0, vec![0])));
    }

    #[test]
    fn a_bmc_without_the_in_progress_parameter_takes_the_flags_alone() {
        let mut bmc = Sim::new();
        bmc.boot.remove(&0);
        set_boot_next(&mut bmc, BootDevice::Network).unwrap();
        let numbers: Vec<u8> = bmc.boot_sets.iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, [3, 5]);
        bmc.boot.remove(&3);
        bmc.boot_sets.clear();
        set_boot_next(&mut bmc, BootDevice::Disk).unwrap();
        let numbers: Vec<u8> = bmc.boot_sets.iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, [5]);
    }

    #[test]
    fn a_bmc_that_has_no_commit_write_keeps_the_boot_change() {
        // As a parameter it does not support, or, as an iDRAC 9 refuses
        // it, an invalid data field; the change is then marked complete.
        for code in [0x80, 0xCC] {
            let mut bmc = Sim::new();
            bmc.commit_write_refused = Some(code);
            set_boot_next(&mut bmc, BootDevice::Setup).unwrap();
            assert_eq!(read_boot(&mut bmc).unwrap().device, BootDevice::Setup, "0x{code:02X}");
            assert_eq!(bmc.boot_sets.last(), Some(&(0, vec![0])), "0x{code:02X}");
            set_boot_next(&mut bmc, BootDevice::None).unwrap();
            assert!(!read_boot(&mut bmc).unwrap().valid, "0x{code:02X}");
        }
    }
}
