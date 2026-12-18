// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The OCP SMART / Health Information Extended log page (`ocp/smart`, log
//! identifier C0h).
//!
//! This module references the OCP specification, which itself uses requirements
//! of the form "SMART-XXX". These requirements are referenced instead of
//! section numbers because they are stable across OCP versions.

use std::mem;

use libnvme_sys::ocp::{
    ocp_vul_smart_bsnb, ocp_vul_smart_bunb, ocp_vul_smart_diubnb,
    ocp_vul_smart_dssd, ocp_vul_smart_e2e, ocp_vul_smart_saefc,
    ocp_vul_smart_sapfc, ocp_vul_smart_saurc, ocp_vul_smart_t,
    ocp_vul_smart_therm, ocp_vul_smart_udec,
};
use thiserror::Error;
use zerocopy::{FromBytes, SizeError};

#[cfg(feature = "serde")]
use crate::util::u128_string;
use crate::{
    controller::{Controller, NvmeControllerError},
    logpage::{LogPageBytesError, LogPageName},
    ocp::{OcpLogPage, OcpVersion, VersionGated},
};

const SMART_LOG_LEN: usize = mem::size_of::<ocp_vul_smart_t>();

/// The Log Page GUID.
/// A device reports it in little-endian byte order.
///
/// SMART-28 defines this field. That requirement says of the Log Page GUID
/// field: "Shall be set to AFD514C97C6F4F9CA4F2BFEA2810AFC5h."
const SMART_LOG_GUID: u128 = 0xAFD514C9_7C6F4F9C_A4F2BFEA_2810AFC5;

/// The SMART / Health Information Extended log page.
///
/// This corresponds with illumos: `ocp_vul_smart_t` in `sys/nvme/ocp.h`
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct SmartLog {
    /// Log Page Version, which says which version of the specification
    /// defines the layout that the log uses (SMART-27).
    pub log_page_version: u16,
    /// Bytes written to the media, which counts user data and metadata
    /// (SMART-1).
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub physical_media_written_bytes: u128,
    /// Bytes read from the media (SMART-2).
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub physical_media_read_bytes: u128,
    /// NAND blocks that have been retired (SMART-3 and SMART-4).
    pub bad_nand_blocks: BadNandBlocks,
    /// Times that XOR was invoked to recover data in NAND (SMART-5).
    pub xor_recovery_count: u64,
    /// NAND reads that read retries, ECC, and XOR could not correct
    /// (SMART-6).
    pub uncorrectable_read_error_count: u64,
    /// NAND reads that first level ECC could not correct (SMART-7).
    pub soft_ecc_error_count: u64,
    /// Errors detected by end-to-end protection mechanisms other than NAND
    /// ECC, whether or not they were corrected (SMART-8).
    pub end_to_end_detected_errors: u32,
    /// Errors corrected by those end-to-end protection mechanisms
    /// (SMART-8).
    pub end_to_end_corrected_errors: u32,
    /// Percentage of the estimated endurance of the system area that has
    /// been used, which may exceed 100 (SMART-9).
    pub system_data_percent_used: u8,
    /// Blocks that have been re-allocated to maintain data integrity
    /// (SMART-10).
    pub refresh_count: u64,
    /// Maximum erase count across the user NAND blocks (SMART-11).
    pub max_user_data_erase_count: u32,
    /// Minimum erase count across the user NAND blocks, not including bad
    /// blocks (SMART-11).
    pub min_user_data_erase_count: u32,
    /// Number of thermal throttling events (SMART-12).
    pub thermal_throttling_events: u8,
    /// Current thermal throttling status (SMART-12).
    pub thermal_throttling_status: ThermalThrottlingStatus,
    /// Version of the specification that the device conforms to (SMART-13).
    pub dssd_version: VersionGated<DssdVersion, 2, 0>,
    /// Sum of the device's PCIe correctable error counters (SMART-14).
    pub pcie_correctable_error_count: u64,
    /// Shutdowns that did not flush all required user data and metadata
    /// (SMART-15).
    pub incomplete_shutdowns: u32,
    /// Percentage of the NAND blocks in the spare area that are erased and
    /// ready to be written (SMART-17).
    pub free_blocks_percent: u8,
    /// A percentage indicator of capacitor health, used for power loss
    /// protection (SMART-19).
    ///
    /// According to the spec, 1% is the "Minimum hold up energy needed to
    /// shutdown reliably". Okay, great, so what do other values mean? Good
    /// question! Allegedly devices ship with a percentage "greater than 100%"
    /// (weird??? but okay) and will still shutdown properly if the value
    /// decreases. As long as it's at least 1%.
    ///
    /// `None` if the device reports that it has no power loss protection.
    pub capacitor_health_percent: Option<u16>,
    /// The NVMe base spec errata revision implemented by the device (SMART-20).
    ///
    /// Corrections are assigned to letters (e.g., 2.0a, 2.0b, 2.0c, etc). Those
    /// are the "errata revisions". Conceptually this is basically an extension
    /// of the version.
    ///
    /// In reality, most errata only clarify text, but they can actually cause
    /// behavior changes which are backwards-incompatible. Since OCP
    /// specification version 2.5, this has been clarified to be the "most
    /// recent ... revision ... the device has implemented backwards
    /// incompatible changes from".
    ///
    /// `None` means that no backward incompatible changes have been adopted.
    pub nvme_base_errata: VersionGated<Option<char>, 2, 0>,
    /// The same as `nvme_base_errata`, but for the NVM Command Set
    /// Specification (SMART-32).
    pub nvm_command_set_errata: VersionGated<Option<char>, 2, 5>,
    /// The same as `nvme_base_errata`, but for the NVMe over PCIe Transport
    /// Specification (SMART-34).
    pub pcie_transport_errata: VersionGated<Option<char>, 2, 6>,
    /// The same as `nvme_base_errata`, but for the NVMe Management
    /// Interface Specification (SMART-35).
    pub management_interface_errata: VersionGated<Option<char>, 2, 6>,
    /// Write I/Os since the last power cycle that did not start aligned to
    /// the device's indirection unit size (SMART-21).
    pub unaligned_io_count: u64,
    /// Security Version Number of the running firmware image (SMART-22).
    pub security_version_number: u64,
    /// Total Namespace Utilization, which for a device with one namespace
    /// is that namespace's Namespace Utilization (NUSE) (SMART-23).
    pub total_namespace_utilization: u64,
    /// Times that the device started its power loss protection process
    /// because its supply voltage dropped (SMART-24).
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub plp_start_count: u128,
    /// Estimate of the bytes that can be written to the device over its
    /// lifetime, assuming a write amplification of 1 (SMART-25).
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub endurance_estimate_bytes: u128,
    /// PCIe link retraining events (SMART-29).
    pub pcie_link_retraining_count: VersionGated<u64, 2, 0>,
    /// NVMe power state changes, initiated by the host or by the device
    /// (SMART-31).
    pub power_state_change_count: VersionGated<u64, 2, 0>,
    /// Lowest firmware revision that the device can be rolled back to, or
    /// `None` if it can be rolled back to all prior revisions (SMART-33).
    pub lowest_permitted_firmware_revision: VersionGated<Option<String>, 2, 5>,
    /// Number of media dies in the device (SMART-36).
    pub total_media_dies: VersionGated<u16, 2, 6>,
    /// Number of media dies that can fail with the device continuing to
    /// operate (SMART-37).
    pub media_die_failure_tolerance: VersionGated<u16, 2, 6>,
    /// Number of media dies that are permanently offline (SMART-38).
    pub media_dies_offline: VersionGated<u16, 2, 6>,
    /// Highest composite temperature recorded over the life of the device,
    /// in degrees Celsius (SMART-39).
    pub max_temperature_celsius: VersionGated<u8, 2, 6>,
    /// Form Factor, as the NVMe Management Interface Specification encodes
    /// it (SMART-40).
    pub form_factor: VersionGated<u8, 2, 7>,
    /// Average erase count of all NAND blocks in the device (SMART-41).
    pub nand_average_erase_count: VersionGated<u64, 2, 6>,
    /// Times that a command with the Limited Retry bit set exceeded the
    /// Time Limited Error Recovery value (SMART-42).
    pub command_timeouts: VersionGated<u32, 2, 6>,
    /// Program failures in the system area, normalized to the percentage
    /// of allowable failures remaining (SMART-43).
    pub system_area_program_fail_count: VersionGated<NormalizedCount, 2, 6>,
    /// Uncorrectable reads in the system area, normalized as
    /// `system_area_program_fail_count` is (SMART-44).
    pub system_area_uncorrectable_read_count:
        VersionGated<NormalizedCount, 2, 6>,
    /// Erase failures in the system area, normalized as
    /// `system_area_program_fail_count` is (SMART-45).
    pub system_area_erase_fail_count: VersionGated<NormalizedCount, 2, 6>,
    /// Maximum peak power that the device is capable of drawing, in watts
    /// (SMART-46).
    pub max_peak_power_capability_watts: VersionGated<u16, 2, 6>,
    /// Average power measured over a one second window, in watts
    /// (SMART-47).
    pub current_average_power_watts: VersionGated<u16, 2, 6>,
    /// Energy that the device has consumed over its lifetime, in
    /// kilowatt-hours (SMART-48).
    pub lifetime_power_consumed_kwh: VersionGated<u64, 2, 6>,
    /// DSSD Firmware Revision (SMART-49).
    pub dssd_firmware_revision: VersionGated<String, 2, 6>,
    /// UUID of the firmware build, in the byte order that the device
    /// reports (SMART-50).
    pub dssd_firmware_build_uuid: VersionGated<[u8; 16], 2, 6>,
    /// Descriptive label of the firmware build, or `None` if the device
    /// provides none (SMART-51).
    pub dssd_firmware_build_label: VersionGated<Option<String>, 2, 6>,
    /// NAND blocks retired from the dies in use, normalized to the
    /// percentage of usable spare blocks still available (SMART-52).
    pub dies_in_use_bad_nand_blocks: VersionGated<NormalizedCount, 2, 7>,
}

/// A count that the log reports as both a raw count and a normalized
/// value.
///
/// A normalized value is a percentage. 100 is the intended value when the
/// device leaves the factory, 1 is the minimum for the device to be reliable,
/// and at 0 the device is no longer considered reliable.
///
/// The actual units of these values (e.g., what does 'raw' mean? 'normalized'
/// is relative to 100% of what?) are defined at the usage site of this struct.
///
/// This is defined by requirement SLOG-4 of the OCP specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct NormalizedCount {
    pub raw: u64,
    pub normalized: u16,
}

/// The NAND blocks that a device has retired (SMART-3 and SMART-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum BadNandBlocks {
    /// The device counts its user blocks and its system blocks separately.
    Separate {
        /// User blocks, normalized to the percentage of user spare blocks
        /// still available.
        user: NormalizedCount,
        /// System blocks, normalized to the percentage of system spare
        /// blocks still available.
        system: NormalizedCount,
    },
    /// The device reports one count for all of its blocks.
    Combined(NormalizedCount),
}

/// The current thermal throttling status (SMART-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum ThermalThrottlingStatus {
    /// 00h: unthrottled.
    Unthrottled,
    /// 01h: first level throttle.
    FirstLevel,
    /// 02h: second level throttle.
    SecondLevel,
    /// 03h: third level throttle.
    ThirdLevel,
    /// A value that the specification reserves.
    Unknown(u8),
}

impl From<u8> for ThermalThrottlingStatus {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Unthrottled,
            1 => Self::FirstLevel,
            2 => Self::SecondLevel,
            3 => Self::ThirdLevel,
            status => Self::Unknown(status),
        }
    }
}

/// The DSSD Specification Version field of the log (SMART-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct DssdVersion {
    pub major: u8,
    pub minor: u16,
    pub point: u16,
    pub errata: u8,
}

#[derive(Debug, Error)]
pub enum SmartLogError {
    #[error(transparent)]
    ControllerError(#[from] NvmeControllerError),
    #[error(
        "OCP SMART log is {size} bytes but it should be {SMART_LOG_LEN} bytes"
    )]
    UnexpectedSize { size: usize },
    #[error(
        "OCP SMART log has log page GUID {found:032X}h but it should have \
         {SMART_LOG_GUID:032X}h"
    )]
    UnexpectedGuid {
        /// The GUID that the log holds, read as the specification writes
        /// GUIDs.
        found: u128,
    },
    #[error("OCP SMART log has unsupported log page version {version}")]
    UnsupportedVersion { version: u16 },
}

/// Returns the version of the specification that defines the layout of a
/// log with this Log Page Version (SMART-27), or `None` if there is no
/// corresponding OCP version.
fn spec_version(log_page_version: u16) -> Option<OcpVersion> {
    match log_page_version {
        // No published version of the specification uses these.
        0 | 1 => None,
        2 => Some(OcpVersion { major: 1, minor: 0 }),
        3 => Some(OcpVersion { major: 2, minor: 0 }),
        4 => Some(OcpVersion { major: 2, minor: 5 }),
        5 => Some(OcpVersion { major: 2, minor: 6 }),
        6 => Some(OcpVersion { major: 2, minor: 7 }),
        7 => Some(OcpVersion { major: 2, minor: 8 }),
        // The specification does not promise that a later layout keeps the
        // existing fields in place.
        8.. => None,
    }
}

/// Returns the value of a little-endian integer of up to eight bytes.
fn le_uint<const N: usize>(bytes: [u8; N]) -> u64 {
    const { assert!(N <= mem::size_of::<u64>()) };
    let mut padded = [0; mem::size_of::<u64>()];
    padded[..N].copy_from_slice(&bytes);
    u64::from_le_bytes(padded)
}

/// Returns an errata revision, which a device reports as an ASCII letter,
/// or `None` if the device reports zero.
fn errata(revision: u8) -> Option<char> {
    match revision {
        0 => None,
        letter => Some(char::from(letter)),
    }
}

/// Returns the text of an ASCII field, without its trailing spaces and NULs.
fn ascii(field: &[u8]) -> String {
    let mut text = field;
    while text.ends_with(b" ") || text.ends_with(b"\0") {
        text = &text[..text.len() - 1];
    }
    String::from_utf8_lossy(text).into_owned()
}

/// Returns the text of an ASCII field, or `None` if the field is cleared to
/// zero.
fn ascii_unless_zero(field: &[u8]) -> Option<String> {
    if field.iter().all(|&byte| byte == 0) {
        None
    } else {
        Some(ascii(field))
    }
}

impl SmartLog {
    /// Returns the decoded form of a raw SMART / Health Information
    /// Extended log page.
    ///
    /// Returns an error if `buf` is not the size of the log page, if its
    /// Log Page GUID does not match the hard-coded expected value, or if its
    /// Log Page Version is not one that known specifications use.
    pub fn parse(buf: &[u8]) -> Result<Self, SmartLogError> {
        let log = ocp_vul_smart_t::read_from_bytes(buf).map_err(
            |_: SizeError<_, _>| SmartLogError::UnexpectedSize {
                size: buf.len(),
            },
        )?;
        let ocp_vul_smart_t {
            osh_pmed_write,
            osh_pmed_read,
            osh_bunb: ocp_vul_smart_bunb { bunb_raw, bunb_norm },
            osh_bsnb: ocp_vul_smart_bsnb { bsnb_raw, bsnb_norm },
            osh_xor_rec,
            osh_read_unrec,
            osh_soft_ecc_err,
            osh_e2e: ocp_vul_smart_e2e { e2e_det, e2e_corr },
            osh_sys_used,
            osh_refresh,
            osh_udec: ocp_vul_smart_udec { udec_max, udec_min },
            osh_therm: ocp_vul_smart_therm { therm_event, throt_level },
            osh_dssd:
                ocp_vul_smart_dssd {
                    dssd_errata,
                    dssd_point,
                    dssd_minor,
                    dssd_major,
                },
            osh_pcie_errcor,
            osh_inc_shut,
            osh_rsvd116: _,
            osh_free,
            osh_rsvd121: _,
            osh_cap_health,
            osh_nvme_base_errata,
            osh_nvme_cmd_errata,
            osh_nvme_pcie_errata,
            osh_nvme_mi_errata,
            osh_rsvd132: _,
            osh_unaligned,
            osh_sec_vers,
            osh_nuse,
            osh_plp_start,
            osh_endurance,
            osh_pcie_retrain,
            osh_ps_change,
            osh_min_fwrev,
            osh_tmd,
            osh_mdft,
            osh_mdo,
            osh_max_temp,
            osh_ff,
            osh_naec,
            osh_ct,
            osh_sapfc:
                ocp_vul_smart_sapfc { safpc_raw, safpc_norm, safpc_rsvd239: _ },
            osh_saurc:
                ocp_vul_smart_saurc { saurc_raw, saurc_norm, saurc_rsvd239: _ },
            osh_saefc:
                ocp_vul_smart_saefc { saefc_raw, saefc_norm, saefc_rsvd239: _ },
            osh_mppc,
            osh_cap,
            osh_lpc,
            osh_dfr,
            osh_dfbu,
            osh_dfbl,
            osh_diubnb: ocp_vul_smart_diubnb { diunb_raw, diunb_norm },
            osh_rsvd366: _,
            osh_vers,
            osh_guid,
        } = log;

        // We check the log page GUID because log identifier C0h is
        // vendor-specific, and a device that does not implement this
        // specification can return a different log page for it, as the SN840
        // does with its EOL log page (which, to be clear, uses the same log
        // page identifier as this OCP log page). The GUID is the only field of
        // the log that disambiguates which log page it is.
        let guid = u128::from_le_bytes(osh_guid);
        if guid != SMART_LOG_GUID {
            return Err(SmartLogError::UnexpectedGuid { found: guid });
        }

        let Some(version) = spec_version(osh_vers) else {
            return Err(SmartLogError::UnsupportedVersion {
                version: osh_vers,
            });
        };

        let user_blocks =
            NormalizedCount { raw: le_uint(bunb_raw), normalized: bunb_norm };
        // SMART-4: "A value of FFFF_FFFF_FFFF_FFFFh indicates that the Bad
        // User NAND block count field ... represents all blocks on the
        // device and Bad System NAND block count field is invalid."
        let bad_nand_blocks = if bsnb_raw == [0xff; 6] && bsnb_norm == 0xffff {
            BadNandBlocks::Combined(user_blocks)
        } else {
            BadNandBlocks::Separate {
                user: user_blocks,
                system: NormalizedCount {
                    raw: le_uint(bsnb_raw),
                    normalized: bsnb_norm,
                },
            }
        };

        // SMART-19: "If no PLP protection is present a value of FFFFh shall
        // be reported."
        let capacitor_health_percent = match osh_cap_health {
            0xffff => None,
            percent => Some(percent),
        };

        Ok(SmartLog {
            log_page_version: osh_vers,
            physical_media_written_bytes: u128::from_le_bytes(osh_pmed_write),
            physical_media_read_bytes: u128::from_le_bytes(osh_pmed_read),
            bad_nand_blocks,
            xor_recovery_count: osh_xor_rec,
            uncorrectable_read_error_count: osh_read_unrec,
            soft_ecc_error_count: osh_soft_ecc_err,
            end_to_end_detected_errors: e2e_det,
            end_to_end_corrected_errors: e2e_corr,
            system_data_percent_used: osh_sys_used,
            refresh_count: le_uint(osh_refresh),
            max_user_data_erase_count: udec_max,
            min_user_data_erase_count: udec_min,
            thermal_throttling_events: therm_event,
            thermal_throttling_status: throt_level.into(),
            dssd_version: VersionGated::new(
                version,
                DssdVersion {
                    major: dssd_major,
                    minor: dssd_minor,
                    point: dssd_point,
                    errata: dssd_errata,
                },
            ),
            pcie_correctable_error_count: osh_pcie_errcor,
            incomplete_shutdowns: osh_inc_shut,
            free_blocks_percent: osh_free,
            capacitor_health_percent,
            nvme_base_errata: VersionGated::new(
                version,
                errata(osh_nvme_base_errata),
            ),
            nvm_command_set_errata: VersionGated::new(
                version,
                errata(osh_nvme_cmd_errata),
            ),
            pcie_transport_errata: VersionGated::new(
                version,
                errata(osh_nvme_pcie_errata),
            ),
            management_interface_errata: VersionGated::new(
                version,
                errata(osh_nvme_mi_errata),
            ),
            unaligned_io_count: osh_unaligned,
            security_version_number: osh_sec_vers,
            total_namespace_utilization: osh_nuse,
            plp_start_count: u128::from_le_bytes(osh_plp_start),
            endurance_estimate_bytes: u128::from_le_bytes(osh_endurance),
            pcie_link_retraining_count: VersionGated::new(
                version,
                osh_pcie_retrain,
            ),
            power_state_change_count: VersionGated::new(version, osh_ps_change),
            // illumos defines `osh_min_fwrev` as an integer, but it holds
            // the bytes of a Firmware Revision string.
            lowest_permitted_firmware_revision: VersionGated::new(
                version,
                ascii_unless_zero(&osh_min_fwrev.to_ne_bytes()),
            ),
            total_media_dies: VersionGated::new(version, osh_tmd),
            media_die_failure_tolerance: VersionGated::new(version, osh_mdft),
            media_dies_offline: VersionGated::new(version, osh_mdo),
            max_temperature_celsius: VersionGated::new(version, osh_max_temp),
            form_factor: VersionGated::new(version, osh_ff),
            nand_average_erase_count: VersionGated::new(version, osh_naec),
            command_timeouts: VersionGated::new(version, osh_ct),
            system_area_program_fail_count: VersionGated::new(
                version,
                NormalizedCount {
                    raw: safpc_raw.into(),
                    normalized: safpc_norm.into(),
                },
            ),
            system_area_uncorrectable_read_count: VersionGated::new(
                version,
                NormalizedCount {
                    raw: saurc_raw.into(),
                    normalized: saurc_norm.into(),
                },
            ),
            system_area_erase_fail_count: VersionGated::new(
                version,
                NormalizedCount {
                    raw: saefc_raw.into(),
                    normalized: saefc_norm.into(),
                },
            ),
            max_peak_power_capability_watts: VersionGated::new(
                version, osh_mppc,
            ),
            current_average_power_watts: VersionGated::new(version, osh_cap),
            lifetime_power_consumed_kwh: VersionGated::new(
                version,
                le_uint(osh_lpc),
            ),
            dssd_firmware_revision: VersionGated::new(version, ascii(&osh_dfr)),
            dssd_firmware_build_uuid: VersionGated::new(version, osh_dfbu),
            dssd_firmware_build_label: VersionGated::new(
                version,
                ascii_unless_zero(&osh_dfbl),
            ),
            dies_in_use_bad_nand_blocks: VersionGated::new(
                version,
                NormalizedCount {
                    raw: le_uint(diunb_raw),
                    normalized: diunb_norm,
                },
            ),
        })
    }
}

impl<'a> Controller<'a> {
    /// Returns the controller's OCP SMART / Health Information Extended log
    /// page. Only controllers that list `ocp/smart` in
    /// [`Controller::log_page_discovery`] support it.
    pub fn get_ocp_smart_log_page(&self) -> Result<SmartLog, SmartLogError> {
        let buf = self
            .get_logpage_bytes(LogPageName::Ocp(OcpLogPage::Smart))
            .map_err(|e| match e {
            LogPageBytesError::Controller(e) => SmartLogError::from(e),
            LogPageBytesError::TooLarge { size } => {
                SmartLogError::UnexpectedSize { size }
            }
        })?;
        SmartLog::parse(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerocopy::{FromZeros, IntoBytes};
    use VersionGated::{Supported, Unsupported};

    /// The first bytes of `nvmeadm get-logpage -x nvme10 ocp/smart` from a
    /// SanDisk DC SN861.
    const SN861_HEAD: &[u8] = &[
        0x00, 0xb0, 0x14, 0x97, 0x60, 0x99, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x90, 0x7a, 0x12, 0xc3, 0x66, 0x02, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x39, 0x4e,
        0x00, 0x00, 0x00, 0x00, 0x1a, 0x01, 0x00, 0x00, 0x4c, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x64, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00, 0x63, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0xbb, 0x8f, 0xfb,
        0x00, 0x00, 0x00, 0x00, 0x0b, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x90, 0x59, 0x60,
        0x7a, 0x2a, 0x13, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    /// The last bytes of the same log, which are its Log Page Version and
    /// Log Page GUID.
    const SN861_TAIL: &[u8] = &[
        0x03, 0x00, 0xc5, 0xaf, 0x10, 0x28, 0xea, 0xbf, 0xf2, 0xa4, 0x9c, 0x4f,
        0x6f, 0x7c, 0xc9, 0x14, 0xd5, 0xaf,
    ];

    /// Returns the log that `SN861_HEAD` and `SN861_TAIL` are from, in
    /// which the bytes between them are zero.
    fn sn861_log() -> [u8; SMART_LOG_LEN] {
        let mut log = [0; SMART_LOG_LEN];
        log[..SN861_HEAD.len()].copy_from_slice(SN861_HEAD);
        log[SMART_LOG_LEN - SN861_TAIL.len()..].copy_from_slice(SN861_TAIL);
        log
    }

    #[test]
    fn parses_sn861_log() {
        let log = SmartLog::parse(&sn861_log()).unwrap();
        assert_eq!(
            log,
            SmartLog {
                log_page_version: 3,
                physical_media_written_bytes: 0x0005_9960_9714_b000,
                physical_media_read_bytes: 0x0002_66c3_127a_9000,
                bad_nand_blocks: BadNandBlocks::Separate {
                    user: NormalizedCount { raw: 0, normalized: 100 },
                    system: NormalizedCount { raw: 0, normalized: 100 },
                },
                xor_recovery_count: 0,
                uncorrectable_read_error_count: 0,
                soft_ecc_error_count: 0,
                end_to_end_detected_errors: 0,
                end_to_end_corrected_errors: 0,
                system_data_percent_used: 0,
                refresh_count: 0x4e3912,
                max_user_data_erase_count: 0x11a,
                min_user_data_erase_count: 0x4c,
                thermal_throttling_events: 0,
                thermal_throttling_status: ThermalThrottlingStatus::Unthrottled,
                dssd_version: Supported(DssdVersion {
                    major: 2,
                    minor: 0,
                    point: 0,
                    errata: 0
                }),
                pcie_correctable_error_count: 0,
                incomplete_shutdowns: 0,
                free_blocks_percent: 100,
                capacitor_health_percent: Some(100),
                nvme_base_errata: Supported(Some('c')),
                nvm_command_set_errata: Unsupported,
                pcie_transport_errata: Unsupported,
                management_interface_errata: Unsupported,
                unaligned_io_count: 0,
                security_version_number: 0,
                total_namespace_utilization: 0xfb8f_bb20,
                plp_start_count: 0x30b,
                endurance_estimate_bytes: 0x0113_2a7a_6059_9000,
                pcie_link_retraining_count: Supported(0),
                power_state_change_count: Supported(0),
                lowest_permitted_firmware_revision: Unsupported,
                total_media_dies: Unsupported,
                media_die_failure_tolerance: Unsupported,
                media_dies_offline: Unsupported,
                max_temperature_celsius: Unsupported,
                form_factor: Unsupported,
                nand_average_erase_count: Unsupported,
                command_timeouts: Unsupported,
                system_area_program_fail_count: Unsupported,
                system_area_uncorrectable_read_count: Unsupported,
                system_area_erase_fail_count: Unsupported,
                max_peak_power_capability_watts: Unsupported,
                current_average_power_watts: Unsupported,
                lifetime_power_consumed_kwh: Unsupported,
                dssd_firmware_revision: Unsupported,
                dssd_firmware_build_uuid: Unsupported,
                dssd_firmware_build_label: Unsupported,
                dies_in_use_bad_nand_blocks: Unsupported,
            }
        );
    }

    /// Returns a log with the given Log Page Version in which every field
    /// holds a different value, none of them from a device.
    fn fake_log(log_page_version: u16) -> ocp_vul_smart_t {
        let mut log = ocp_vul_smart_t::new_zeroed();
        log.osh_pmed_write = 1u128.to_le_bytes();
        log.osh_pmed_read = 2u128.to_le_bytes();
        log.osh_bunb.bunb_raw = [3, 0, 0, 0, 0, 0];
        log.osh_bunb.bunb_norm = 4;
        log.osh_bsnb.bsnb_raw = [5, 0, 0, 0, 0, 0];
        log.osh_bsnb.bsnb_norm = 6;
        log.osh_xor_rec = 7;
        log.osh_read_unrec = 8;
        log.osh_soft_ecc_err = 9;
        log.osh_e2e.e2e_det = 10;
        log.osh_e2e.e2e_corr = 11;
        log.osh_sys_used = 12;
        log.osh_refresh = [13, 0, 0, 0, 0, 0, 0];
        log.osh_udec.udec_max = 14;
        log.osh_udec.udec_min = 15;
        log.osh_therm.therm_event = 16;
        log.osh_therm.throt_level = 17;
        log.osh_dssd.dssd_errata = 18;
        log.osh_dssd.dssd_point = 19;
        log.osh_dssd.dssd_minor = 20;
        log.osh_dssd.dssd_major = 21;
        log.osh_pcie_errcor = 22;
        log.osh_inc_shut = 23;
        log.osh_free = 24;
        log.osh_cap_health = 25;
        log.osh_nvme_base_errata = b'w';
        log.osh_nvme_cmd_errata = b'x';
        log.osh_nvme_pcie_errata = b'y';
        log.osh_nvme_mi_errata = b'z';
        log.osh_unaligned = 26;
        log.osh_sec_vers = 27;
        log.osh_nuse = 28;
        log.osh_plp_start = 29u128.to_le_bytes();
        log.osh_endurance = 30u128.to_le_bytes();
        log.osh_pcie_retrain = 31;
        log.osh_ps_change = 32;
        log.osh_min_fwrev = u64::from_ne_bytes(*b"FAKEMIN ");
        log.osh_tmd = 33;
        log.osh_mdft = 34;
        log.osh_mdo = 35;
        log.osh_max_temp = 36;
        log.osh_ff = 37;
        log.osh_naec = 38;
        log.osh_ct = 39;
        log.osh_sapfc.safpc_raw = 40;
        log.osh_sapfc.safpc_norm = 41;
        log.osh_saurc.saurc_raw = 42;
        log.osh_saurc.saurc_norm = 43;
        log.osh_saefc.saefc_raw = 44;
        log.osh_saefc.saefc_norm = 45;
        log.osh_mppc = 46;
        log.osh_cap = 47;
        log.osh_lpc = [48, 0, 0, 0, 0, 0];
        log.osh_dfr = *b"0.0.0   ";
        log.osh_dfbu = [0xfa; 16];
        log.osh_dfbl = [b' '; 64];
        log.osh_dfbl[..10].copy_from_slice(b"FAKE-LABEL");
        log.osh_diubnb.diunb_raw = [49, 0, 0, 0, 0, 0];
        log.osh_diubnb.diunb_norm = 50;
        log.osh_vers = log_page_version;
        log.osh_guid = SMART_LOG_GUID.to_le_bytes();
        log
    }

    /// Returns what `fake_log(6)`, an OCP 2.7 log, decodes to.
    fn fake_v2_7() -> SmartLog {
        SmartLog {
            log_page_version: 6,
            physical_media_written_bytes: 1,
            physical_media_read_bytes: 2,
            bad_nand_blocks: BadNandBlocks::Separate {
                user: NormalizedCount { raw: 3, normalized: 4 },
                system: NormalizedCount { raw: 5, normalized: 6 },
            },
            xor_recovery_count: 7,
            uncorrectable_read_error_count: 8,
            soft_ecc_error_count: 9,
            end_to_end_detected_errors: 10,
            end_to_end_corrected_errors: 11,
            system_data_percent_used: 12,
            refresh_count: 13,
            max_user_data_erase_count: 14,
            min_user_data_erase_count: 15,
            thermal_throttling_events: 16,
            thermal_throttling_status: ThermalThrottlingStatus::Unknown(17),
            dssd_version: Supported(DssdVersion {
                major: 21,
                minor: 20,
                point: 19,
                errata: 18,
            }),
            pcie_correctable_error_count: 22,
            incomplete_shutdowns: 23,
            free_blocks_percent: 24,
            capacitor_health_percent: Some(25),
            nvme_base_errata: Supported(Some('w')),
            nvm_command_set_errata: Supported(Some('x')),
            pcie_transport_errata: Supported(Some('y')),
            management_interface_errata: Supported(Some('z')),
            unaligned_io_count: 26,
            security_version_number: 27,
            total_namespace_utilization: 28,
            plp_start_count: 29,
            endurance_estimate_bytes: 30,
            pcie_link_retraining_count: Supported(31),
            power_state_change_count: Supported(32),
            lowest_permitted_firmware_revision: Supported(Some(
                "FAKEMIN".to_string(),
            )),
            total_media_dies: Supported(33),
            media_die_failure_tolerance: Supported(34),
            media_dies_offline: Supported(35),
            max_temperature_celsius: Supported(36),
            form_factor: Supported(37),
            nand_average_erase_count: Supported(38),
            command_timeouts: Supported(39),
            system_area_program_fail_count: Supported(NormalizedCount {
                raw: 40,
                normalized: 41,
            }),
            system_area_uncorrectable_read_count: Supported(NormalizedCount {
                raw: 42,
                normalized: 43,
            }),
            system_area_erase_fail_count: Supported(NormalizedCount {
                raw: 44,
                normalized: 45,
            }),
            max_peak_power_capability_watts: Supported(46),
            current_average_power_watts: Supported(47),
            lifetime_power_consumed_kwh: Supported(48),
            dssd_firmware_revision: Supported("0.0.0".to_string()),
            dssd_firmware_build_uuid: Supported([0xfa; 16]),
            dssd_firmware_build_label: Supported(Some(
                "FAKE-LABEL".to_string(),
            )),
            dies_in_use_bad_nand_blocks: Supported(NormalizedCount {
                raw: 49,
                normalized: 50,
            }),
        }
    }

    /// Returns what `fake_log(5)`, an OCP 2.6 log, decodes to.
    fn fake_v2_6() -> SmartLog {
        SmartLog {
            log_page_version: 5,
            form_factor: Unsupported,
            dies_in_use_bad_nand_blocks: Unsupported,
            ..fake_v2_7()
        }
    }

    /// Returns what `fake_log(4)`, an OCP 2.5 log, decodes to.
    fn fake_v2_5() -> SmartLog {
        SmartLog {
            log_page_version: 4,
            pcie_transport_errata: Unsupported,
            management_interface_errata: Unsupported,
            total_media_dies: Unsupported,
            media_die_failure_tolerance: Unsupported,
            media_dies_offline: Unsupported,
            max_temperature_celsius: Unsupported,
            nand_average_erase_count: Unsupported,
            command_timeouts: Unsupported,
            system_area_program_fail_count: Unsupported,
            system_area_uncorrectable_read_count: Unsupported,
            system_area_erase_fail_count: Unsupported,
            max_peak_power_capability_watts: Unsupported,
            current_average_power_watts: Unsupported,
            lifetime_power_consumed_kwh: Unsupported,
            dssd_firmware_revision: Unsupported,
            dssd_firmware_build_uuid: Unsupported,
            dssd_firmware_build_label: Unsupported,
            ..fake_v2_6()
        }
    }

    /// Returns what `fake_log(3)`, an OCP 2.0 log, decodes to.
    fn fake_v2_0() -> SmartLog {
        SmartLog {
            log_page_version: 3,
            nvm_command_set_errata: Unsupported,
            lowest_permitted_firmware_revision: Unsupported,
            ..fake_v2_5()
        }
    }

    /// Returns what `fake_log(2)`, an OCP 1.0 log, decodes to.
    fn fake_v1_0() -> SmartLog {
        SmartLog {
            log_page_version: 2,
            dssd_version: Unsupported,
            nvme_base_errata: Unsupported,
            pcie_link_retraining_count: Unsupported,
            power_state_change_count: Unsupported,
            ..fake_v2_0()
        }
    }

    // `ocp_vul_smart_t` in libnvme-sys a hand-written copy of a C struct,
    // which itself is defined against an OCP specification.
    //
    // These tests write in a byte buffer, referencing the OCP specification,
    // and validate that parsing still works end-to-end.

    /// Returns an OCP 2.7 log, as raw bytes, in which every field but the
    /// Log Page Version and the Log Page GUID is zero.
    fn empty_log_bytes() -> [u8; SMART_LOG_LEN] {
        let mut bytes = [0; SMART_LOG_LEN];
        // SMART-27: bytes 495:494 are the Log Page Version.
        bytes[494..496].copy_from_slice(&[0x06, 0x00]);
        // SMART-28: bytes 511:496 are the Log Page GUID.
        bytes[496..512].copy_from_slice(&SMART_LOG_GUID.to_le_bytes());
        bytes
    }

    #[test]
    fn bad_nand_blocks_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-3: bytes 37:32 are the raw count and 39:38 the normalized
        // value of Bad User NAND Blocks.
        bytes[32..38].copy_from_slice(&[0x06, 0x05, 0x04, 0x03, 0x02, 0x01]);
        bytes[38..40].copy_from_slice(&[0x08, 0x07]);
        // SMART-4: bytes 45:40 are the raw count and 47:46 the normalized
        // value of Bad System NAND Blocks.
        bytes[40..46].copy_from_slice(&[0x16, 0x15, 0x14, 0x13, 0x12, 0x11]);
        bytes[46..48].copy_from_slice(&[0x18, 0x17]);

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(
            log.bad_nand_blocks,
            BadNandBlocks::Separate {
                user: NormalizedCount {
                    raw: 0x0102_0304_0506,
                    normalized: 0x0708
                },
                system: NormalizedCount {
                    raw: 0x1112_1314_1516,
                    normalized: 0x1718
                },
            }
        );
    }

    #[test]
    fn end_to_end_correction_counts_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-8: bytes 75:72 are Detected Errors and 79:76 are Corrected
        // Errors.
        bytes[72..76].copy_from_slice(&[0x04, 0x03, 0x02, 0x01]);
        bytes[76..80].copy_from_slice(&[0x08, 0x07, 0x06, 0x05]);

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(log.end_to_end_detected_errors, 0x0102_0304);
        assert_eq!(log.end_to_end_corrected_errors, 0x0506_0708);
    }

    #[test]
    fn user_data_erase_counts_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-11: bytes 91:88 are the maximum and 95:92 the minimum User
        // Data Erase Count.
        bytes[88..92].copy_from_slice(&[0x04, 0x03, 0x02, 0x01]);
        bytes[92..96].copy_from_slice(&[0x08, 0x07, 0x06, 0x05]);

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(log.max_user_data_erase_count, 0x0102_0304);
        assert_eq!(log.min_user_data_erase_count, 0x0506_0708);
    }

    #[test]
    fn thermal_throttling_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-12: byte 96 is the event count and byte 97 is the status,
        // where 02h is second level throttle.
        bytes[96] = 0x11;
        bytes[97] = 0x02;

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(log.thermal_throttling_events, 0x11);
        assert_eq!(
            log.thermal_throttling_status,
            ThermalThrottlingStatus::SecondLevel
        );
    }

    #[test]
    fn dssd_version_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-13: byte 98 is the errata version, bytes 100:99 the point
        // version, bytes 102:101 the minor version and byte 103 the major
        // version.
        bytes[98] = 0x01;
        bytes[99..101].copy_from_slice(&[0x03, 0x02]);
        bytes[101..103].copy_from_slice(&[0x05, 0x04]);
        bytes[103] = 0x06;

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(
            log.dssd_version,
            Supported(DssdVersion {
                major: 0x06,
                minor: 0x0405,
                point: 0x0203,
                errata: 0x01
            })
        );
    }

    #[test]
    fn system_area_program_fail_count_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-43: bytes 239:236 are the raw count and byte 240 is the
        // normalized value.
        bytes[236..240].copy_from_slice(&[0x04, 0x03, 0x02, 0x01]);
        bytes[240] = 0x05;

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(
            log.system_area_program_fail_count,
            Supported(NormalizedCount { raw: 0x0102_0304, normalized: 0x05 })
        );
    }

    #[test]
    fn system_area_uncorrectable_read_count_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-44: bytes 247:244 are the raw count and byte 248 is the
        // normalized value.
        bytes[244..248].copy_from_slice(&[0x04, 0x03, 0x02, 0x01]);
        bytes[248] = 0x05;

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(
            log.system_area_uncorrectable_read_count,
            Supported(NormalizedCount { raw: 0x0102_0304, normalized: 0x05 })
        );
    }

    #[test]
    fn system_area_erase_fail_count_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-45: bytes 255:252 are the raw count and byte 256 is the
        // normalized value.
        bytes[252..256].copy_from_slice(&[0x04, 0x03, 0x02, 0x01]);
        bytes[256] = 0x05;

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(
            log.system_area_erase_fail_count,
            Supported(NormalizedCount { raw: 0x0102_0304, normalized: 0x05 })
        );
    }

    #[test]
    fn dies_in_use_bad_nand_blocks_byte_addresses() {
        let mut bytes = empty_log_bytes();
        // SMART-52: bytes 363:358 are the raw count and 365:364 the
        // normalized value.
        bytes[358..364].copy_from_slice(&[0x06, 0x05, 0x04, 0x03, 0x02, 0x01]);
        bytes[364..366].copy_from_slice(&[0x08, 0x07]);

        let log = SmartLog::parse(&bytes).unwrap();
        assert_eq!(
            log.dies_in_use_bad_nand_blocks,
            Supported(NormalizedCount {
                raw: 0x0102_0304_0506,
                normalized: 0x0708
            })
        );
    }

    #[test]
    fn decodes_v1_0_fields() {
        let log = SmartLog::parse(fake_log(2).as_bytes()).unwrap();
        assert_eq!(log, fake_v1_0());
    }

    #[test]
    fn decodes_v2_0_fields() {
        let log = SmartLog::parse(fake_log(3).as_bytes()).unwrap();
        assert_eq!(log, fake_v2_0());
    }

    #[test]
    fn decodes_v2_5_fields() {
        let log = SmartLog::parse(fake_log(4).as_bytes()).unwrap();
        assert_eq!(log, fake_v2_5());
    }

    #[test]
    fn decodes_v2_6_fields() {
        let log = SmartLog::parse(fake_log(5).as_bytes()).unwrap();
        assert_eq!(log, fake_v2_6());
    }

    #[test]
    fn decodes_v2_7_fields() {
        let log = SmartLog::parse(fake_log(6).as_bytes()).unwrap();
        assert_eq!(log, fake_v2_7());
    }

    #[test]
    fn decodes_v2_8_log() {
        let log = SmartLog::parse(fake_log(7).as_bytes()).unwrap();
        assert_eq!(log, SmartLog { log_page_version: 7, ..fake_v2_7() });
    }

    #[test]
    fn rejects_log_page_version_after_v2_8() {
        assert!(matches!(
            SmartLog::parse(fake_log(8).as_bytes()),
            Err(SmartLogError::UnsupportedVersion { version: 8 })
        ));
    }

    #[test]
    fn rejects_log_page_version_0() {
        assert!(matches!(
            SmartLog::parse(fake_log(0).as_bytes()),
            Err(SmartLogError::UnsupportedVersion { version: 0 })
        ));
    }

    #[test]
    fn rejects_log_page_version_1() {
        assert!(matches!(
            SmartLog::parse(fake_log(1).as_bytes()),
            Err(SmartLogError::UnsupportedVersion { version: 1 })
        ));
    }

    #[test]
    fn rejects_another_log_pages_guid() {
        // The Log Page GUID of the OCP Error Recovery log page (EREC-12).
        const ERROR_RECOVERY_GUID: u128 = 0x5A1983BA_3DFD4DAB_AE3430FE_2131D944;
        let mut log = fake_log(6);
        log.osh_guid = ERROR_RECOVERY_GUID.to_le_bytes();
        let err = SmartLog::parse(log.as_bytes()).unwrap_err();
        assert!(matches!(
            err,
            SmartLogError::UnexpectedGuid { found: ERROR_RECOVERY_GUID }
        ));
        assert_eq!(
            err.to_string(),
            "OCP SMART log has log page GUID \
             5A1983BA3DFD4DABAE3430FE2131D944h but it should have \
             AFD514C97C6F4F9CA4F2BFEA2810AFC5h"
        );
    }

    #[test]
    fn rejects_wrong_size() {
        let log = sn861_log();
        assert!(matches!(
            SmartLog::parse(&log[..SMART_LOG_LEN - 1]),
            Err(SmartLogError::UnexpectedSize { size: 511 })
        ));
        let mut long = log.to_vec();
        long.push(0);
        assert!(matches!(
            SmartLog::parse(&long),
            Err(SmartLogError::UnexpectedSize { size: 513 })
        ));
    }

    #[test]
    fn invalid_bad_system_nand_block_count_is_combined() {
        let mut log = fake_log(6);
        log.osh_bsnb.bsnb_raw = [0xff; 6];
        log.osh_bsnb.bsnb_norm = 0xffff;
        let log = SmartLog::parse(log.as_bytes()).unwrap();
        assert_eq!(
            log.bad_nand_blocks,
            BadNandBlocks::Combined(NormalizedCount { raw: 3, normalized: 4 })
        );
    }

    #[test]
    fn all_ones_raw_bad_system_nand_block_count_alone_is_separate() {
        let mut log = fake_log(6);
        log.osh_bsnb.bsnb_raw = [0xff; 6];
        let log = SmartLog::parse(log.as_bytes()).unwrap();
        assert_eq!(
            log.bad_nand_blocks,
            BadNandBlocks::Separate {
                user: NormalizedCount { raw: 3, normalized: 4 },
                system: NormalizedCount {
                    raw: 0xffff_ffff_ffff,
                    normalized: 6
                },
            }
        );
    }

    #[test]
    fn no_power_loss_protection_is_none() {
        let mut log = fake_log(6);
        log.osh_cap_health = 0xffff;
        let log = SmartLog::parse(log.as_bytes()).unwrap();
        assert_eq!(log.capacitor_health_percent, None);
    }

    #[test]
    fn fields_cleared_to_zero_are_none() {
        let mut log = ocp_vul_smart_t::new_zeroed();
        log.osh_vers = 6;
        log.osh_guid = SMART_LOG_GUID.to_le_bytes();
        let log = SmartLog::parse(log.as_bytes()).unwrap();
        assert_eq!(log.nvme_base_errata, Supported(None));
        assert_eq!(log.nvm_command_set_errata, Supported(None));
        assert_eq!(log.pcie_transport_errata, Supported(None));
        assert_eq!(log.management_interface_errata, Supported(None));
        assert_eq!(log.lowest_permitted_firmware_revision, Supported(None));
        assert_eq!(log.dssd_firmware_build_label, Supported(None));
    }

    #[test]
    fn thermal_throttling_status_values() {
        use ThermalThrottlingStatus::*;
        assert_eq!(ThermalThrottlingStatus::from(0), Unthrottled);
        assert_eq!(ThermalThrottlingStatus::from(1), FirstLevel);
        assert_eq!(ThermalThrottlingStatus::from(2), SecondLevel);
        assert_eq!(ThermalThrottlingStatus::from(3), ThirdLevel);
        assert_eq!(ThermalThrottlingStatus::from(4), Unknown(4));
    }

    #[cfg(feature = "serde")]
    #[test_strategy::proptest]
    fn serde_round_trip(log: SmartLog) {
        crate::util::assert_serde_round_trip(&log);
    }
}
