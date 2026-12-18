// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The OCP Error Recovery log page (`ocp/errrec`, log identifier C1h).
//!
//! This module references the OCP specification, which itself uses
//! requirements of the form "EREC-XXX". These requirements are referenced
//! instead of section numbers because they are stable across OCP versions.
//!
//! Versions of the specification before 2.7 call the condition that this log
//! describes a "panic", and later versions call it an "error". This module
//! calls it a panic to be consistent with the terminology used by illumos.

use std::{fmt, mem, num::NonZeroU64};

use libnvme_sys::ocp::{
    ocp_errrec_dra_t, ocp_errrec_pra_t, ocp_vul_errrec_t,
    OCP_LOG_ERRREC_F_DEVCAP_AEN, OCP_LOG_ERRREC_F_DEVCAP_CFS,
    OCP_LOG_ERRREC_F_DRA_DATALOSS, OCP_LOG_ERRREC_F_DRA_FMT,
    OCP_LOG_ERRREC_F_DRA_NONE, OCP_LOG_ERRREC_F_DRA_REPLACE,
    OCP_LOG_ERRREC_F_DRA_SANITIZE, OCP_LOG_ERRREC_F_DRA_VAR,
    OCP_LOG_ERRREC_F_DRA_VSC, OCP_LOG_ERRREC_F_PRA_CTRL,
    OCP_LOG_ERRREC_F_PRA_FLR, OCP_LOG_ERRREC_F_PRA_HOT,
    OCP_LOG_ERRREC_F_PRA_PERST, OCP_LOG_ERRREC_F_PRA_POWER,
    OCP_LOG_ERRREC_F_PRA_SUBSYS,
};
use thiserror::Error;
use zerocopy::{FromBytes, SizeError};

use crate::{
    controller::{Controller, NvmeControllerError},
    logpage::{LogPageBytesError, LogPageName},
    ocp::{OcpLogPage, OcpVersion, VersionGated},
};

const ERROR_RECOVERY_LOG_LEN: usize = mem::size_of::<ocp_vul_errrec_t>();

/// The Log Page GUID.
///
/// This is defined by EREC-12.
///
/// A device reports this GUID, like other OCP log page GUIDs, in
/// little-endian byte order.
const ERROR_RECOVERY_LOG_GUID: u128 = 0x5A1983BA_3DFD4DAB_AE3430FE_2131D944;

/// The Error Recovery log page.
///
/// This corresponds with illumos: `ocp_vul_errrec_t` in `sys/nvme/ocp.h`
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct ErrorRecoveryLog {
    /// Log Page Version, which says which version of the specification
    /// the log uses (EREC-11).
    pub log_page_version: u16,
    /// Time that the host should wait for the device to finish handling a
    /// panic, in milliseconds (EREC-1).
    pub panic_reset_wait_time_ms: u16,
    /// Resets that the host can use to recover the device from the panic
    /// (EREC-2).
    pub panic_reset_action: ResetActions,
    /// Recovery actions that the panic requires of the host (EREC-3).
    pub device_recovery_action_1: DeviceRecoveryActions,
    /// Identifier of the panic that the device encountered, or `None` if
    /// the device reports no panic (EREC-4).
    pub panic_id: Option<PanicId>,
    /// Ways that the device can notify the host of a panic (EREC-5).
    pub device_capabilities: DeviceCapabilities,
    /// Resets that the host may need to perform after the action in
    /// `device_recovery_action_1` (EREC-14).
    pub device_recovery_action_2: ResetActions,
    /// Time that the host should wait for the device to complete a reset in
    /// `device_recovery_action_2`, in seconds (EREC-15).
    pub device_recovery_action_2_timeout_secs: u8,
    /// Number of panics that the device has encountered over its lifetime,
    /// which stops counting at 255 (EREC-16).
    pub panic_count: VersionGated<u8, 2, 5>,
    /// Identifiers of the four most recent panics before the one in
    /// `panic_id`, newest first, each `None` if the device reports zero
    /// (EREC-17).
    pub previous_panic_ids: VersionGated<[Option<PanicId>; 4], 2, 5>,
}

/// The resets that a Panic Reset Action field (EREC-2) or a Device Recovery
/// Action 2 field (EREC-14) lists.
///
/// These are advisory for the host, indicating one or more suggested
/// next steps to be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct ResetActions {
    /// The device suggests an NVMe Controller Reset.
    ///
    /// The host performs that reset by clearing CC.EN, the Enable bit of the
    /// Controller Configuration register. Requirement NVMeR-2 of the OCP
    /// specification identifies the reset as "CC.EN cleared to 0b". The NVM
    /// Express Base Specification says: "When [CC.EN] transitions from '1' to
    /// '0', the controller is reset (i.e., a Controller Reset). That reset
    /// deletes all I/O Submission Queues and I/O Completion Queues, resets the
    /// Admin Submission Queue and Completion Queue, and brings the hardware to
    /// an idle state."
    pub controller_reset: bool,
    /// The device suggests an NVM Subsystem Reset.
    ///
    /// The NVM Express Base Specification says of the NVM Subsystem Reset
    /// Control field of the NVM Subsystem Reset register: "A write of the
    /// value 4E564D65h ("NVMe") to this field initiates an NVM Subsystem
    /// Reset." It also says: "When an NVM Subsystem Reset occurs, the entire
    /// NVM subsystem is reset."
    pub subsystem_reset: bool,
    /// The device suggests a PCIe Function Level Reset.
    ///
    /// The NVMe over PCIe Transport Specification says of the Initiate
    /// Function Level Reset bit of the PCI Express Device Control register:
    /// "A write of '1' initiates Function Level Reset to the Function."
    pub pcie_function_level_reset: bool,
    /// The device suggests toggling the PCIe PERST# signal.
    ///
    /// Requirement PCI-5 of the OCP specification says: "The device shall
    /// perform a fundamental reset when PERST# is toggled, and main power has
    /// not been removed even if firmware is hung."
    pub perst: bool,
    /// The device suggests a main power cycle.
    pub power_cycle: bool,
    /// The device suggests a PCIe Conventional Hot Reset, which the PCI Express
    /// Base Specification defines.
    pub pcie_hot_reset: bool,
}

impl ResetActions {
    /// Returns the decoded form of a Panic Reset Action field or a Device
    /// Recovery Action 2 field, which assign the same bits.
    fn from_bits(bits: u8) -> Self {
        let bits = ocp_errrec_pra_t::from(bits);
        Self {
            controller_reset: bits & OCP_LOG_ERRREC_F_PRA_CTRL != 0,
            subsystem_reset: bits & OCP_LOG_ERRREC_F_PRA_SUBSYS != 0,
            pcie_function_level_reset: bits & OCP_LOG_ERRREC_F_PRA_FLR != 0,
            perst: bits & OCP_LOG_ERRREC_F_PRA_PERST != 0,
            power_cycle: bits & OCP_LOG_ERRREC_F_PRA_POWER != 0,
            pcie_hot_reset: bits & OCP_LOG_ERRREC_F_PRA_HOT != 0,
        }
    }
}

/// Actions for `device_recovery_action_1` of the log (EREC-3).
///
/// Since version 2.5 of the specification, EREC-3 says that the device
/// "shall not set more than one bit to one in this field". Version 2.0 has
/// no such rule, and this type does not enforce it, so more than one action
/// can be set here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct DeviceRecoveryActions {
    /// No action is required.
    ///
    /// This can be `false` with every other action also unset. The SN861
    /// reports the field that way when it reports no panic.
    pub no_action: bool,
    /// A Format NVM command is required.
    pub format_nvm: bool,
    /// The vendor specific command that is required, or `None` if none is
    /// required.
    pub vendor_specific_command: Option<VendorSpecificCommand>,
    /// Analysis by the vendor is required.
    pub vendor_analysis: bool,
    /// Replacement of the device is required.
    pub device_replacement: bool,
    /// A sanitize operation is required.
    pub sanitize: bool,
    /// The panic lost user data in some LBAs, which the device lists in its
    /// LBA Status Information log page.
    pub user_data_loss: VersionGated<bool, 2, 5>,
}

/// The vendor specific command that recovers the device from a panic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct VendorSpecificCommand {
    /// Opcode of the command (EREC-6).
    pub opcode: u8,
    /// Command Dword 12 of the command (EREC-8).
    pub cdw12: u32,
    /// Command Dword 13 of the command (EREC-9).
    pub cdw13: u32,
    /// Time that the host should wait for the device to complete the
    /// command, in seconds (EREC-13).
    pub timeout_secs: u8,
}

/// The Device Capabilities field of the log (EREC-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct DeviceCapabilities {
    /// The device can notify the host of a panic with an Asynchronous
    /// Event Notification.
    pub panic_aen_supported: bool,
    /// The device can notify the host of a panic by setting Controller
    /// Fatal Status.
    pub panic_cfs_supported: bool,
}

/// Identifier of a panic condition (EREC-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct PanicId(pub NonZeroU64);

impl PanicId {
    /// The panic that EREC-4 describes as "caused by flush failures or data
    /// loss during power loss handling".
    pub const POWER_LOSS_HANDLING_FAILURE: Self =
        Self(NonZeroU64::new(1).unwrap());

    /// Returns the identifier in a Panic ID field, or `None` if the field is
    /// zero, of which EREC-4 says: "A value of zero indicates no panic."
    pub fn new(id: u64) -> Option<Self> {
        NonZeroU64::new(id).map(Self)
    }
}

impl fmt::Display for PanicId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#018x}", self.0)?;
        if *self == Self::POWER_LOSS_HANDLING_FAILURE {
            f.write_str(" (power loss handling failure)")?;
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum ErrorRecoveryLogError {
    #[error(transparent)]
    ControllerError(#[from] NvmeControllerError),
    #[error(
        "OCP Error Recovery log is {size} bytes but it should be \
         {ERROR_RECOVERY_LOG_LEN} bytes"
    )]
    UnexpectedSize { size: usize },
    #[error(
        "OCP Error Recovery log has log page GUID {found:032X}h but it \
         should have {ERROR_RECOVERY_LOG_GUID:032X}h"
    )]
    UnexpectedGuid {
        /// The GUID reported by the device.
        found: u128,
    },
    #[error(
        "OCP Error Recovery log has unsupported log page version {version}"
    )]
    UnsupportedVersion { version: u16 },
}

/// Returns the earliest version of the specification that defines the
/// layout of a log with this Log Page Version (EREC-11), or `None` if this
/// module does not decode that layout.
fn spec_version(log_page_version: u16) -> Option<OcpVersion> {
    match log_page_version {
        // No published version of the specification uses this.
        0 => None,
        // TODO: Decode the layout of version 1.0 of the specification, in
        // which Device Recovery Action is an enumerated value.
        //
        // (Admittedly we can punt on this; I don't think any of our existing
        // disks use this version, and we're unlikely to add any)
        1 => None,
        2 => Some(OcpVersion { major: 2, minor: 0 }),
        // Versions 2.5, 2.6 and 2.7 of the specification all use this.
        3 => Some(OcpVersion { major: 2, minor: 5 }),
        4 => Some(OcpVersion { major: 2, minor: 8 }),
        // The specification does not promise that a later layout keeps the
        // existing fields in place.
        5.. => None,
    }
}

impl ErrorRecoveryLog {
    /// Returns an Error Recovery log page.
    ///
    /// Returns an error if `buf` is not the size of the log page, if its
    /// Log Page GUID does not match the hard-coded expected value, or if its
    /// Log Page Version is not one that this module decodes.
    pub fn parse(buf: &[u8]) -> Result<Self, ErrorRecoveryLogError> {
        let log = ocp_vul_errrec_t::read_from_bytes(buf).map_err(
            |_: SizeError<_, _>| ErrorRecoveryLogError::UnexpectedSize {
                size: buf.len(),
            },
        )?;
        let ocp_vul_errrec_t {
            oer_prwt,
            oer_pra,
            oer_dra,
            oer_panic_id,
            oer_devcap,
            oer_vsr_opcode,
            oer_rsvd17: _,
            oer_vsr_cdw12,
            oer_vsr_cdw13,
            oer_vsr_to,
            oer_dra2,
            oer_dra2_to,
            oer_npanic,
            oer_old_panics,
            oer_rsvd54: _,
            oer_vers,
            oer_guid,
        } = log;

        // Log identifier C1h is vendor-specific, and the Log Page GUID is
        // the only field that says which log page a device returned for it.
        let guid = u128::from_le_bytes(oer_guid);
        if guid != ERROR_RECOVERY_LOG_GUID {
            return Err(ErrorRecoveryLogError::UnexpectedGuid { found: guid });
        }

        let Some(version) = spec_version(oer_vers) else {
            return Err(ErrorRecoveryLogError::UnsupportedVersion {
                version: oer_vers,
            });
        };

        let dra = ocp_errrec_dra_t::from(oer_dra);
        // Since version 2.5 of the specification, EREC-6, EREC-8 and EREC-9
        // say that these fields are valid only when this bit is set.
        let vendor_specific_command = if dra & OCP_LOG_ERRREC_F_DRA_VSC != 0 {
            Some(VendorSpecificCommand {
                opcode: oer_vsr_opcode,
                cdw12: oer_vsr_cdw12,
                cdw13: oer_vsr_cdw13,
                timeout_secs: oer_vsr_to,
            })
        } else {
            None
        };

        Ok(ErrorRecoveryLog {
            log_page_version: oer_vers,
            panic_reset_wait_time_ms: oer_prwt,
            panic_reset_action: ResetActions::from_bits(oer_pra),
            device_recovery_action_1: DeviceRecoveryActions {
                no_action: dra & OCP_LOG_ERRREC_F_DRA_NONE != 0,
                format_nvm: dra & OCP_LOG_ERRREC_F_DRA_FMT != 0,
                vendor_specific_command,
                vendor_analysis: dra & OCP_LOG_ERRREC_F_DRA_VAR != 0,
                device_replacement: dra & OCP_LOG_ERRREC_F_DRA_REPLACE != 0,
                sanitize: dra & OCP_LOG_ERRREC_F_DRA_SANITIZE != 0,
                user_data_loss: VersionGated::new(
                    version,
                    dra & OCP_LOG_ERRREC_F_DRA_DATALOSS != 0,
                ),
            },
            panic_id: PanicId::new(oer_panic_id),
            device_capabilities: DeviceCapabilities {
                panic_aen_supported: oer_devcap & OCP_LOG_ERRREC_F_DEVCAP_AEN
                    != 0,
                panic_cfs_supported: oer_devcap & OCP_LOG_ERRREC_F_DEVCAP_CFS
                    != 0,
            },
            device_recovery_action_2: ResetActions::from_bits(oer_dra2),
            device_recovery_action_2_timeout_secs: oer_dra2_to,
            panic_count: VersionGated::new(version, oer_npanic),
            previous_panic_ids: VersionGated::new(
                version,
                oer_old_panics.map(PanicId::new),
            ),
        })
    }
}

impl<'a> Controller<'a> {
    /// Returns the controller's OCP Error Recovery log page. Only
    /// controllers that list `ocp/errrec` in
    /// [`Controller::log_page_discovery`] support it.
    ///
    /// Reading the log can change it. Version 2.8 of the specification
    /// (EREC-FUNC-5) says that the first read after the device recovers from
    /// a panic moves the Panic ID into the Previous Panic IDs, and then
    /// clears the Panic ID and Device Recovery Action 2.
    pub fn get_ocp_error_recovery_log_page(
        &self,
    ) -> Result<ErrorRecoveryLog, ErrorRecoveryLogError> {
        let buf = self
            .get_logpage_bytes(LogPageName::Ocp(OcpLogPage::ErrorRecovery))
            .map_err(|e| match e {
                LogPageBytesError::Controller(e) => {
                    ErrorRecoveryLogError::from(e)
                }
                LogPageBytesError::TooLarge { size } => {
                    ErrorRecoveryLogError::UnexpectedSize { size }
                }
            })?;
        ErrorRecoveryLog::parse(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use VersionGated::{Supported, Unsupported};

    const NO_RESETS: ResetActions = ResetActions {
        controller_reset: false,
        subsystem_reset: false,
        pcie_function_level_reset: false,
        perst: false,
        power_cycle: false,
        pcie_hot_reset: false,
    };

    /// Returns a log with the given Log Page Version in which every other
    /// field but the Log Page GUID is zero.
    fn empty_log(log_page_version: u16) -> [u8; ERROR_RECOVERY_LOG_LEN] {
        let mut bytes = [0; ERROR_RECOVERY_LOG_LEN];
        // EREC-11: bytes 495:494 are the Log Page Version.
        bytes[494..496].copy_from_slice(&log_page_version.to_le_bytes());
        // EREC-12: bytes 511:496 are the Log Page GUID.
        bytes[496..512].copy_from_slice(&ERROR_RECOVERY_LOG_GUID.to_le_bytes());
        bytes
    }

    /// Returns the log of `nvmeadm get-logpage -x nvme10 ocp/errrec` from a
    /// SanDisk DC SN861 that reports no panic.
    fn sn861_log() -> [u8; ERROR_RECOVERY_LOG_LEN] {
        let mut bytes = [0; ERROR_RECOVERY_LOG_LEN];
        bytes[..16].copy_from_slice(&[
            0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x03, 0x00, 0x00, 0x00,
        ]);
        bytes[494..].copy_from_slice(&[
            0x02, 0x00, 0x44, 0xd9, 0x31, 0x21, 0xfe, 0x30, 0x34, 0xae, 0xab,
            0x4d, 0xfd, 0x3d, 0xba, 0x83, 0x19, 0x5a,
        ]);
        bytes
    }

    #[test]
    fn parses_sn861_log() {
        let log = ErrorRecoveryLog::parse(&sn861_log()).unwrap();
        assert_eq!(
            log,
            ErrorRecoveryLog {
                log_page_version: 2,
                panic_reset_wait_time_ms: 0xffff,
                panic_reset_action: NO_RESETS,
                device_recovery_action_1: DeviceRecoveryActions {
                    no_action: false,
                    format_nvm: false,
                    vendor_specific_command: None,
                    vendor_analysis: false,
                    device_replacement: false,
                    sanitize: false,
                    user_data_loss: Unsupported,
                },
                panic_id: None,
                device_capabilities: DeviceCapabilities {
                    panic_aen_supported: true,
                    panic_cfs_supported: true,
                },
                device_recovery_action_2: NO_RESETS,
                device_recovery_action_2_timeout_secs: 0,
                panic_count: Unsupported,
                previous_panic_ids: Unsupported,
            }
        );
    }

    /// Returns a log with the given Log Page Version in which every field
    /// holds a different value, none of them from a device.
    fn fake_log(log_page_version: u16) -> [u8; ERROR_RECOVERY_LOG_LEN] {
        let mut bytes = empty_log(log_page_version);
        // EREC-1: bytes 1:0 are the Panic Reset Wait Time.
        bytes[0..2].copy_from_slice(&[0x02, 0x01]);
        // EREC-2: byte 2 is the Panic Reset Action, and these are its bits
        // 1 and 3.
        bytes[2] = 0b0000_1010;
        // EREC-3: byte 3 is the Device Recovery Action 1, and these are its
        // bits 2 and 6.
        bytes[3] = 0b0100_0100;
        // EREC-4: bytes 11:4 are the Panic ID.
        bytes[4..12]
            .copy_from_slice(&[0x18, 0x17, 0x16, 0x15, 0x14, 0x13, 0x12, 0x11]);
        // EREC-5: bytes 15:12 are the Device Capabilities, and this is its
        // bit 1.
        bytes[12..16].copy_from_slice(&[0b0000_0010, 0x00, 0x00, 0x00]);
        // EREC-6: byte 16 is the Vendor Specific Recovery Opcode.
        bytes[16] = 0x21;
        // EREC-8: bytes 23:20 are the Vendor Specific Command CDW12.
        bytes[20..24].copy_from_slice(&[0x34, 0x33, 0x32, 0x31]);
        // EREC-9: bytes 27:24 are the Vendor Specific Command CDW13.
        bytes[24..28].copy_from_slice(&[0x44, 0x43, 0x42, 0x41]);
        // EREC-13: byte 28 is the Vendor Specific Command Timeout.
        bytes[28] = 0x51;
        // EREC-14: byte 29 is the Device Recovery Action 2, and these are
        // its bits 0 and 5.
        bytes[29] = 0b0010_0001;
        // EREC-15: byte 30 is the Device Recovery Action 2 Timeout.
        bytes[30] = 0x61;
        // EREC-16: byte 31 is the Panic Count.
        bytes[31] = 0x71;
        // EREC-17: bytes 63:32 are the Previous Panic IDs, eight bytes
        // each, starting with the most recent.
        bytes[32..40]
            .copy_from_slice(&[0x88, 0x87, 0x86, 0x85, 0x84, 0x83, 0x82, 0x81]);
        bytes[40..48]
            .copy_from_slice(&[0x98, 0x97, 0x96, 0x95, 0x94, 0x93, 0x92, 0x91]);
        bytes[48..56]
            .copy_from_slice(&[0xa8, 0xa7, 0xa6, 0xa5, 0xa4, 0xa3, 0xa2, 0xa1]);
        bytes[56..64]
            .copy_from_slice(&[0xb8, 0xb7, 0xb6, 0xb5, 0xb4, 0xb3, 0xb2, 0xb1]);
        bytes
    }

    /// Returns what `fake_log(3)`, an OCP 2.5 log, decodes to.
    fn fake_v2_5() -> ErrorRecoveryLog {
        ErrorRecoveryLog {
            log_page_version: 3,
            panic_reset_wait_time_ms: 0x0102,
            panic_reset_action: ResetActions {
                subsystem_reset: true,
                perst: true,
                ..NO_RESETS
            },
            device_recovery_action_1: DeviceRecoveryActions {
                no_action: false,
                format_nvm: false,
                vendor_specific_command: Some(VendorSpecificCommand {
                    opcode: 0x21,
                    cdw12: 0x3132_3334,
                    cdw13: 0x4142_4344,
                    timeout_secs: 0x51,
                }),
                vendor_analysis: false,
                device_replacement: false,
                sanitize: false,
                user_data_loss: Supported(true),
            },
            panic_id: PanicId::new(0x1112_1314_1516_1718),
            device_capabilities: DeviceCapabilities {
                panic_aen_supported: false,
                panic_cfs_supported: true,
            },
            device_recovery_action_2: ResetActions {
                controller_reset: true,
                pcie_hot_reset: true,
                ..NO_RESETS
            },
            device_recovery_action_2_timeout_secs: 0x61,
            panic_count: Supported(0x71),
            previous_panic_ids: Supported([
                PanicId::new(0x8182_8384_8586_8788),
                PanicId::new(0x9192_9394_9596_9798),
                PanicId::new(0xa1a2_a3a4_a5a6_a7a8),
                PanicId::new(0xb1b2_b3b4_b5b6_b7b8),
            ]),
        }
    }

    #[test]
    fn decodes_v2_0_fields() {
        let log = ErrorRecoveryLog::parse(&fake_log(2)).unwrap();
        let v2_5 = fake_v2_5();
        assert_eq!(
            log,
            ErrorRecoveryLog {
                log_page_version: 2,
                device_recovery_action_1: DeviceRecoveryActions {
                    user_data_loss: Unsupported,
                    ..v2_5.device_recovery_action_1
                },
                panic_count: Unsupported,
                previous_panic_ids: Unsupported,
                ..v2_5
            }
        );
    }

    #[test]
    fn decodes_v2_5_fields() {
        let log = ErrorRecoveryLog::parse(&fake_log(3)).unwrap();
        assert_eq!(log, fake_v2_5());
    }

    #[test]
    fn decodes_v2_8_log() {
        let log = ErrorRecoveryLog::parse(&fake_log(4)).unwrap();
        assert_eq!(
            log,
            ErrorRecoveryLog { log_page_version: 4, ..fake_v2_5() }
        );
    }

    #[test]
    fn rejects_log_page_version_after_v2_8() {
        assert!(matches!(
            ErrorRecoveryLog::parse(&fake_log(5)),
            Err(ErrorRecoveryLogError::UnsupportedVersion { version: 5 })
        ));
    }

    #[test]
    fn rejects_log_page_version_0() {
        assert!(matches!(
            ErrorRecoveryLog::parse(&fake_log(0)),
            Err(ErrorRecoveryLogError::UnsupportedVersion { version: 0 })
        ));
    }

    #[test]
    fn rejects_v1_0_log() {
        assert!(matches!(
            ErrorRecoveryLog::parse(&fake_log(1)),
            Err(ErrorRecoveryLogError::UnsupportedVersion { version: 1 })
        ));
    }

    #[test]
    fn rejects_another_log_pages_guid() {
        // The Log Page GUID of the OCP SMART / Health Information Extended
        // log page (SMART-28).
        const SMART_GUID: u128 = 0xAFD514C9_7C6F4F9C_A4F2BFEA_2810AFC5;
        let mut log = fake_log(3);
        log[496..512].copy_from_slice(&SMART_GUID.to_le_bytes());
        let err = ErrorRecoveryLog::parse(&log).unwrap_err();
        assert!(matches!(
            err,
            ErrorRecoveryLogError::UnexpectedGuid { found: SMART_GUID }
        ));
        assert_eq!(
            err.to_string(),
            "OCP Error Recovery log has log page GUID \
             AFD514C97C6F4F9CA4F2BFEA2810AFC5h but it should have \
             5A1983BA3DFD4DABAE3430FE2131D944h"
        );
    }

    #[test]
    fn rejects_wrong_size() {
        let log = sn861_log();
        assert!(matches!(
            ErrorRecoveryLog::parse(&log[..ERROR_RECOVERY_LOG_LEN - 1]),
            Err(ErrorRecoveryLogError::UnexpectedSize { size: 511 })
        ));
        let mut long = log.to_vec();
        long.push(0);
        assert!(matches!(
            ErrorRecoveryLog::parse(&long),
            Err(ErrorRecoveryLogError::UnexpectedSize { size: 513 })
        ));
    }

    #[test]
    fn reset_actions() {
        let cases = [
            (0, NO_RESETS),
            (1 << 0, ResetActions { controller_reset: true, ..NO_RESETS }),
            (1 << 1, ResetActions { subsystem_reset: true, ..NO_RESETS }),
            (
                1 << 2,
                ResetActions { pcie_function_level_reset: true, ..NO_RESETS },
            ),
            (1 << 3, ResetActions { perst: true, ..NO_RESETS }),
            (1 << 4, ResetActions { power_cycle: true, ..NO_RESETS }),
            (1 << 5, ResetActions { pcie_hot_reset: true, ..NO_RESETS }),
            (
                (1 << 0) | (1 << 5),
                ResetActions {
                    controller_reset: true,
                    pcie_hot_reset: true,
                    ..NO_RESETS
                },
            ),
        ];
        for (bits, expected) in cases {
            let mut panic_reset_action = empty_log(3);
            panic_reset_action[2] = bits;
            let log = ErrorRecoveryLog::parse(&panic_reset_action).unwrap();
            assert_eq!(log.panic_reset_action, expected, "bits {bits:#x}");
            assert_eq!(log.device_recovery_action_2, NO_RESETS);

            let mut device_recovery_action_2 = empty_log(3);
            device_recovery_action_2[29] = bits;
            let log =
                ErrorRecoveryLog::parse(&device_recovery_action_2).unwrap();
            assert_eq!(
                log.device_recovery_action_2, expected,
                "bits {bits:#x}"
            );
            assert_eq!(log.panic_reset_action, NO_RESETS);
        }
    }

    #[test]
    fn device_recovery_actions() {
        const NONE: DeviceRecoveryActions = DeviceRecoveryActions {
            no_action: false,
            format_nvm: false,
            vendor_specific_command: None,
            vendor_analysis: false,
            device_replacement: false,
            sanitize: false,
            user_data_loss: Supported(false),
        };
        let cases = [
            (0, NONE),
            (1 << 0, DeviceRecoveryActions { no_action: true, ..NONE }),
            (1 << 1, DeviceRecoveryActions { format_nvm: true, ..NONE }),
            (
                1 << 2,
                DeviceRecoveryActions {
                    vendor_specific_command: Some(VendorSpecificCommand {
                        opcode: 0,
                        cdw12: 0,
                        cdw13: 0,
                        timeout_secs: 0,
                    }),
                    ..NONE
                },
            ),
            (1 << 3, DeviceRecoveryActions { vendor_analysis: true, ..NONE }),
            (
                1 << 4,
                DeviceRecoveryActions { device_replacement: true, ..NONE },
            ),
            (1 << 5, DeviceRecoveryActions { sanitize: true, ..NONE }),
            (
                1 << 6,
                DeviceRecoveryActions {
                    user_data_loss: Supported(true),
                    ..NONE
                },
            ),
            (
                (1 << 1) | (1 << 5),
                DeviceRecoveryActions {
                    format_nvm: true,
                    sanitize: true,
                    ..NONE
                },
            ),
        ];
        for (bits, expected) in cases {
            let mut log = empty_log(3);
            log[3] = bits;
            let log = ErrorRecoveryLog::parse(&log).unwrap();
            assert_eq!(
                log.device_recovery_action_1, expected,
                "bits {bits:#x}"
            );
        }
    }

    #[test]
    fn device_capabilities() {
        let cases = [
            (
                0,
                DeviceCapabilities {
                    panic_aen_supported: false,
                    panic_cfs_supported: false,
                },
            ),
            (
                1 << 0,
                DeviceCapabilities {
                    panic_aen_supported: true,
                    panic_cfs_supported: false,
                },
            ),
            (
                1 << 1,
                DeviceCapabilities {
                    panic_aen_supported: false,
                    panic_cfs_supported: true,
                },
            ),
            (
                (1 << 0) | (1 << 1),
                DeviceCapabilities {
                    panic_aen_supported: true,
                    panic_cfs_supported: true,
                },
            ),
        ];
        for (bits, expected) in cases {
            let mut log = empty_log(3);
            log[12] = bits;
            let log = ErrorRecoveryLog::parse(&log).unwrap();
            assert_eq!(log.device_capabilities, expected, "bits {bits:#x}");
        }
    }

    #[test]
    fn vendor_specific_command_is_none_unless_required() {
        let mut log = fake_log(3);
        // This clears bit 2 of Device Recovery Action 1 and leaves the
        // command's fields set.
        log[3] = 0b0100_0000;
        let log = ErrorRecoveryLog::parse(&log).unwrap();
        assert_eq!(log.device_recovery_action_1.vendor_specific_command, None);
    }

    #[test]
    fn zero_panic_ids_are_none() {
        let mut log = empty_log(3);
        // EREC-17: bytes 47:40 are Panic ID N-2.
        log[40] = 0x01;
        let log = ErrorRecoveryLog::parse(&log).unwrap();
        assert_eq!(log.panic_id, None);
        assert_eq!(
            log.previous_panic_ids,
            Supported([None, PanicId::new(0x01), None, None])
        );
    }

    #[test]
    fn panic_id_display_labels_power_loss_handling_failure() {
        assert_eq!(
            PanicId::POWER_LOSS_HANDLING_FAILURE.to_string(),
            "0x0000000000000001 (power loss handling failure)"
        );
        assert_eq!(
            PanicId::new(0x1112_1314_1516_1718).unwrap().to_string(),
            "0x1112131415161718"
        );
    }

    #[cfg(feature = "serde")]
    #[test_strategy::proptest]
    fn serde_round_trip(log: ErrorRecoveryLog) {
        crate::util::assert_serde_round_trip(&log);
    }
}
