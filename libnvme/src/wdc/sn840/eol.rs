// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The WDC EOL log page (`wdc/eol`, log identifier c0h), supported by the
//! Ultrastar DC SN840.

use std::mem;

use libnvme_sys::nvme::wdc_vul_sn840_eol_t;
use thiserror::Error;
use zerocopy::{FromBytes, SizeError};

use crate::{
    controller::{Controller, NvmeControllerError},
    logpage::{LogPageBytesError, LOG_PAGE_MAX_SIZE},
    wdc::sn840::Sn840LogPage,
};

const EOL_LOG_LEN: usize = mem::size_of::<wdc_vul_sn840_eol_t>();

/// The decoded End of Life (EOL) log page. It reports how much of the
/// drive's rated endurance is used, and counts of reallocated blocks and of
/// program and erase failures.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct EolLog {
    /// The number of NAND blocks that the drive has retired and replaced
    /// with spare blocks (illumos: `eol_rbc`).
    pub reallocated_block_count: u32,
    /// illumos: `eol_waf`.
    pub write_amplification_factor: u32,
    /// Percentage of rated endurance life remaining (illumos: `eol_plr`).
    ///
    /// A negative value is the percentage by which the drive has exceeded
    /// its rated endurance. For example, -57 means the drive is at 157% of
    /// its rated endurance.
    pub percentage_life_remaining: i32,
    /// The number of NAND program (page write) operations that have failed
    /// (illumos: `eol_pfc`).
    pub program_fail_count: u32,
    /// The number of NAND block erase operations that have failed
    /// (illumos: `eol_efc`).
    pub erase_fail_count: u32,
    /// WDC's SN840 documentation describes this field only as "Vendor Use
    /// Only" (illumos: `eol_vendor`).
    pub vendor_data: u32,
    /// Percentage of rated endurance used by the customer area, which is
    /// the flash that holds host data (illumos: `eol_cust_sts`).
    pub customer_eol_status: u16,
    /// Percentage of rated endurance used by the system area, which is the
    /// flash that the drive reserves for its own data (illumos:
    /// `eol_sys_sts`).
    pub system_area_eol_status: u16,
    /// illumos: `eol_cust_state`.
    pub customer_eol_state: EolState,
    /// illumos: `eol_sys_state`.
    pub system_area_eol_state: EolState,
}

/// An EOL state, as reported for the customer and system areas by the EOL
/// log page and the Device Manageability log page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum EolState {
    /// 00h: normal mode.
    Normal,
    /// 01h: end of life (the area's EOL status is over 100%).
    EndOfLife,
    /// 02h: read only mode. The read only critical warning in the SMART /
    /// Health log page is also set.
    ReadOnly,
    Unknown(u32),
}

impl From<u8> for EolState {
    fn from(value: u8) -> Self {
        u32::from(value).into()
    }
}

impl From<u32> for EolState {
    fn from(value: u32) -> Self {
        match value {
            0 => Self::Normal,
            1 => Self::EndOfLife,
            2 => Self::ReadOnly,
            state => Self::Unknown(state),
        }
    }
}

#[derive(Debug, Error)]
pub enum EolError {
    #[error(transparent)]
    ControllerError(#[from] NvmeControllerError),
    #[error("EOL log too small (size: {size}, expected: {EOL_LOG_LEN})")]
    TooSmall { size: usize },
    #[error("EOL log too large (size: {size}, maximum: {LOG_PAGE_MAX_SIZE})")]
    TooLarge { size: usize },
}

impl EolLog {
    /// Decode a raw EOL log page.
    pub fn parse(buf: &[u8]) -> Result<Self, EolError> {
        // The buffer can be longer than the struct because log pages are
        // read in units of 4 bytes.
        let (eol, _) = wdc_vul_sn840_eol_t::read_from_prefix(buf).map_err(
            |_: SizeError<_, _>| EolError::TooSmall { size: buf.len() },
        )?;
        let wdc_vul_sn840_eol_t {
            eol_rsvd0: _,
            eol_rbc,
            eol_rsvd1: _,
            eol_waf,
            eol_plr,
            eol_rsvd2: _,
            eol_pfc,
            eol_efc,
            eol_rss3: _,
            eol_vendor,
            eol_cust_sts,
            eol_sys_sts,
            eol_cust_state,
            eol_sys_state,
        } = eol;
        Ok(EolLog {
            reallocated_block_count: eol_rbc,
            write_amplification_factor: eol_waf,
            // illumos defines `eol_plr` as unsigned, but a drive past its
            // rated endurance reports a negative value.
            percentage_life_remaining: eol_plr.cast_signed(),
            program_fail_count: eol_pfc,
            erase_fail_count: eol_efc,
            vendor_data: eol_vendor,
            customer_eol_status: eol_cust_sts,
            system_area_eol_status: eol_sys_sts,
            customer_eol_state: eol_cust_state.into(),
            system_area_eol_state: eol_sys_state.into(),
        })
    }
}

impl<'a> Controller<'a> {
    /// Get the controller's WDC EOL log page, decoded with the SN840's
    /// layout. Only controllers that list `wdc/eol` in
    /// [`Controller::log_page_discovery`] support it; illumos defines that
    /// log page for the SN840 alone.
    pub fn get_wdc_sn840_eol_log_page(&self) -> Result<EolLog, EolError> {
        let buf =
            self.get_logpage_bytes(Sn840LogPage::Eol.into()).map_err(|e| {
                match e {
                    LogPageBytesError::Controller(e) => e.into(),
                    LogPageBytesError::TooLarge { size } => {
                        EolError::TooLarge { size }
                    }
                }
            })?;
        EolLog::parse(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `nvmeadm get-logpage nvme11 wdc/eol` from an SN840 at 157% of its
    /// rated life.
    const NVME11: &[u8] = &[
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x8c, 0x32, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x67, 0x00, 0x00, 0x00, 0xc7, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x35, 0x01, 0x00, 0x00, 0x9d, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn parses_sn840_log() {
        let log = EolLog::parse(NVME11).unwrap();
        assert_eq!(
            log,
            EolLog {
                reallocated_block_count: 0x328c,
                write_amplification_factor: 0x67,
                percentage_life_remaining: -57,
                program_fail_count: 0,
                erase_fail_count: 0,
                vendor_data: 0x135,
                customer_eol_status: 157,
                system_area_eol_status: 0,
                customer_eol_state: EolState::EndOfLife,
                system_area_eol_state: EolState::Normal,
            }
        );
    }

    #[test]
    fn eol_state_values() {
        assert_eq!(EolState::from(0u8), EolState::Normal);
        assert_eq!(EolState::from(1u8), EolState::EndOfLife);
        assert_eq!(EolState::from(2u8), EolState::ReadOnly);
        assert_eq!(EolState::from(3u8), EolState::Unknown(3));
        assert_eq!(EolState::from(0x100u32), EolState::Unknown(0x100));
    }

    #[test]
    fn rejects_short_log() {
        assert!(matches!(
            EolLog::parse(&NVME11[..117]),
            Err(EolError::TooSmall { size: 117 })
        ));
        // The unpadded structure is enough.
        assert!(EolLog::parse(&NVME11[..EOL_LOG_LEN]).is_ok());
    }

    #[cfg(feature = "serde")]
    #[test_strategy::proptest]
    fn serde_round_trip(log: EolLog) {
        crate::util::assert_serde_round_trip(&log);
    }
}
