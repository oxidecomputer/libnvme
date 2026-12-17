// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The WDC Device Manageability log page (`wdc/devmgmt`, log identifier
//! c2h), supported by the Ultrastar DC SN840.
//!
//! The log is a sequence of identified entries, in a format WDC devices
//! share. Identifiers and their types come from `wdc_sn840_vsd_id_t` in
//! `sys/nvme/wdc_sn840.h`, whose names the fields below use.

use std::collections::BTreeSet;

use thiserror::Error;
use winnow::{
    binary::{le_u32, le_u64},
    Parser,
};

use crate::{
    controller::{Controller, NvmeControllerError},
    logpage::{LogPageBytesError, LOG_PAGE_MAX_SIZE},
    wdc::{
        devmgmt::{self, CountedBytes},
        sn840::{EolState, Sn840LogPage},
    },
};

/// The text an unset customer identifier entry holds. Some SN840 firmware
/// reports four of these (0x24 through 0x27), which neither illumos nor
/// nvme-cli interprets.
const UNSET_CUSTOMER_ID: &str = "CUSTOMER_ID_GENERIC";

/// The decoded Device Manageability log page. A field is `None` if the drive
/// didn't report that entry; if it reported one more than once, the last
/// value is kept and the identifier is listed in `repeated_identifiers`.
///
/// While the log page is a list of identifier/value entries, in practice
/// SN840s report exactly one entry for each identifier. The fields are
/// `Option`s so callers can distinguish a missing value from `Some(0)`.
/// Repeated identifiers aren't expected, so keeping the last value is a
/// simple approach that makes the decoded data easier to use than if every
/// field were a `Vec`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct DevMgmtLog {
    /// Log version (the identifier of the log header).
    pub version: u32,
    /// illumos: `WDC_SN840_VSD_ID` (0x01).
    pub id: Option<u32>,
    /// illumos: `WDC_SN840_VSD_UEFI_VER` (0x02).
    pub uefi_ver: Option<String>,
    /// illumos: `WDC_SN840_VSD_SBL_VER` (0x03).
    pub sbl_ver: Option<String>,
    /// illumos: `WDC_SN840_VSD_DEF_USER_CAP` (0x04).
    pub def_user_cap: Option<u64>,
    /// illumos: `WDC_SN840_VSD_MAX_USER_CAP` (0x05).
    pub max_user_cap: Option<u64>,
    /// illumos: `WDC_SN840_VSD_MIN_USER_CAP` (0x06).
    pub min_user_cap: Option<u64>,
    /// illumos: `WDC_SN840_VSD_NAME` (0x07).
    pub name: Option<String>,
    /// Supported log page identifiers (illumos: `WDC_SN840_VSD_LOG_SUP`, 0x08).
    pub log_sup: Option<Vec<u8>>,
    /// Supported feature identifiers (illumos: `WDC_SN840_VSD_FEAT_SUP`, 0x09).
    pub feat_sup: Option<Vec<u8>>,
    /// illumos: `WDC_SN840_VSD_FORM_FACTOR` (0x0a).
    pub form_factor: Option<u32>,
    /// illumos: `WDC_SN840_VSD_RESIZE_GRAN` (0x0b).
    pub resize_gran: Option<u64>,
    /// illumos: `WDC_SN840_VSD_NS_ALLOC_SIZE` (0x0c).
    pub ns_alloc_size: Option<u64>,
    /// illumos: `WDC_SN840_VSD_NS_REG_AVAIL` (0x0d).
    pub ns_reg_avail: Option<u64>,
    /// illumos: `WDC_SN840_VSD_RAW_NVM` (0x0e).
    pub raw_nvm: Option<u64>,
    /// illumos: `WDC_SN840_VSD_PORT_CFG_STS` (0x0f).
    pub port_cfg_sts: Option<u32>,
    /// illumos: `WDC_SN840_VSD_MPN` (0x10).
    pub mpn: Option<String>,
    /// illumos: `WDC_SN840_VSD_SN` (0x11).
    pub sn: Option<String>,
    /// illumos: `WDC_SN840_VSD_DEF_NS_ATTRS` (0x12).
    pub def_ns_attrs: Option<u32>,
    /// illumos: `WDC_SN840_VSD_GIT_DESCR` (0x13).
    pub git_descr: Option<String>,
    /// illumos: `WDC_SN840_VSD_SMB_BL` (0x14).
    pub smb_bl: Option<String>,
    /// illumos: `WDC_SN840_VSD_CUST_ID` (0x15).
    pub cust_id: Option<u32>,
    /// illumos: `WDC_SN840_VSD_PROD_DESC` (0x16).
    pub prod_desc: Option<String>,
    /// illumos: `WDC_SN840_VSD_TMM_VER` (0x17).
    pub tmm_ver: Option<String>,
    /// illumos: `WDC_SN840_VSD_THERM_THROT_STS` (0x18).
    pub therm_throt_sts: Option<ThermalThrottleStatus>,
    /// Non-zero if the drive has recorded an internal firmware assert (illumos:
    /// `WDC_SN840_VSD_ASSERT_DUMP`, 0x19).
    pub assert_dump: Option<u32>,
    /// illumos: `WDC_SN840_VSD_CUST_EOL_STS` (0x1a).
    pub cust_eol_sts: Option<u32>,
    /// illumos: `WDC_SN840_VSD_IFS_EOL_STS` (0x1b).
    pub ifs_eol_sts: Option<u32>,
    /// illumos: `WDC_SN840_VSD_CUST_EOL_STATE` (0x1c).
    pub cust_eol_state: Option<EolState>,
    /// illumos: `WDC_SN840_VSD_IFS_EOL_STATE` (0x1d).
    pub ifs_eol_state: Option<EolState>,
    /// illumos: `WDC_SN840_VSD_FCR` (0x1e).
    pub fcr: Option<u32>,
    /// illumos: `WDC_SN840_VSD_VCA_BPC_REV` (0x1f).
    pub vca_bpc_rev: Option<u32>,
    /// illumos: `WDC_SN840_VSD_VCA_BPC_MIN_REV` (0x20).
    pub vca_bpc_min_rev: Option<u32>,
    /// illumos: `WDC_SN840_VSD_VCA_BPC_RST_SEQ` (0x21).
    pub vca_bpc_rst_seq: Option<u32>,
    /// illumos: `WDC_SN840_VSD_VCA_TPC_RST_SEQ` (0x22).
    pub vca_tpc_rst_seq: Option<u32>,
    /// illumos: `WDC_SN840_VSD_VCA_TPC_FSS_SEQ` (0x23).
    pub vca_tpc_fss_seq: Option<u32>,
    /// Entries with identifiers not defined by illumos, in log order,
    /// skipping unset customer identifiers.
    pub unknown: Vec<UnknownEntry>,
    /// Identifiers that the drive reported more than once.
    ///
    /// The SN840 docs do not say that drives can repeat identifiers, and we
    /// have never observed a drive that has done so. If this set is not empty,
    /// either the drive or this parser is misbehaving, and the log should be
    /// inspected carefully before trusting the log's values.
    pub repeated_identifiers: BTreeSet<u32>,
}

/// The thermal throttling status (`therm_throt_sts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum ThermalThrottleStatus {
    Off,
    On,
    Unavailable,
    Unknown(u32),
}

impl From<u32> for ThermalThrottleStatus {
    fn from(value: u32) -> Self {
        // These values are `WDC_THERMAL_THROTTLING_*` from nvme-cli's
        // `plugins/wdc/wdc-nvme.c`.
        match value {
            0 => Self::Off,
            1 => Self::On,
            2 => Self::Unavailable,
            status => Self::Unknown(status),
        }
    }
}

/// An entry with an identifier not defined by illumos.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct UnknownEntry {
    pub id: u32,
    pub value: UnknownValue,
}

/// The value of an [`UnknownEntry`]: text if it cleanly decodes as a WDC
/// counted byte string, otherwise the raw data.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum UnknownValue {
    Text(String),
    Bytes(Vec<u8>),
}

impl UnknownValue {
    /// Returns `Text` if `data` holds a counted byte string whose contents
    /// are printable ASCII text, and `Bytes` otherwise.
    fn decode(data: &[u8]) -> Self {
        let text = cbs_str(data).filter(|text| {
            !text.is_empty()
                && text.chars().all(|c| c.is_ascii_graphic() || c == ' ')
        });
        match text {
            Some(text) => Self::Text(text),
            None => Self::Bytes(data.to_vec()),
        }
    }
}

#[derive(Debug, Error)]
pub enum DevMgmtError {
    #[error(transparent)]
    ControllerError(#[from] NvmeControllerError),
    #[error(
        "malformed device manageability log at offset {offset:#x}: {reason}"
    )]
    Malformed { offset: usize, reason: &'static str },
    #[error(
        "device manageability log too large (size: {size}, maximum: \
         {LOG_PAGE_MAX_SIZE})"
    )]
    TooLarge { size: usize },
}

/// Returns the value of a `uint32_t` entry, or `None` if the entry's data is
/// not exactly four bytes.
fn le_u32_value(data: &[u8]) -> Option<u32> {
    le_u32::<_, ()>.parse(data).ok()
}

/// Returns the value of a `uint64_t` entry, or `None` if the entry's data is
/// not exactly eight bytes.
fn le_u64_value(data: &[u8]) -> Option<u64> {
    le_u64::<_, ()>.parse(data).ok()
}

fn cbs_str(data: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(CountedBytes::parse(data)?.contents);
    Some(text.trim_end_matches('\0').to_string())
}

/// What storing an entry's value did.
enum SetOutcome {
    Stored,
    /// The value replaced one from an earlier entry with the same
    /// identifier.
    Replaced,
    /// The entry's data doesn't fit the identifier's type.
    Mismatched,
}

impl DevMgmtLog {
    /// Returns the decoded form of a raw Device Manageability log page.
    ///
    /// An entry with a bad length fails the log parsing because the length is
    /// what locates the next entry. An entry whose data doesn't fit its
    /// identifier's type fails the log parsing because the other values can't
    /// be relied on when this decoder's types don't describe the log.
    pub fn parse(buf: &[u8]) -> Result<Self, DevMgmtError> {
        let malformed = |devmgmt::Malformed { offset, reason }| {
            DevMgmtError::Malformed { offset, reason }
        };

        let devmgmt::Log { version, entries } =
            devmgmt::Log::parse(buf).map_err(malformed)?;
        let mut log = DevMgmtLog {
            version,
            id: None,
            uefi_ver: None,
            sbl_ver: None,
            def_user_cap: None,
            max_user_cap: None,
            min_user_cap: None,
            name: None,
            log_sup: None,
            feat_sup: None,
            form_factor: None,
            resize_gran: None,
            ns_alloc_size: None,
            ns_reg_avail: None,
            raw_nvm: None,
            port_cfg_sts: None,
            mpn: None,
            sn: None,
            def_ns_attrs: None,
            git_descr: None,
            smb_bl: None,
            cust_id: None,
            prod_desc: None,
            tmm_ver: None,
            therm_throt_sts: None,
            assert_dump: None,
            cust_eol_sts: None,
            ifs_eol_sts: None,
            cust_eol_state: None,
            ifs_eol_state: None,
            fcr: None,
            vca_bpc_rev: None,
            vca_bpc_min_rev: None,
            vca_bpc_rst_seq: None,
            vca_tpc_rst_seq: None,
            vca_tpc_fss_seq: None,
            unknown: Vec::new(),
            repeated_identifiers: BTreeSet::new(),
        };
        for entry in entries {
            let entry = entry.map_err(malformed)?;
            match log.set(entry.id, entry.data) {
                SetOutcome::Stored => {}
                SetOutcome::Replaced => {
                    log.repeated_identifiers.insert(entry.id);
                }
                SetOutcome::Mismatched => {
                    return Err(DevMgmtError::Malformed {
                        offset: entry.offset,
                        reason: "entry data doesn't fit its type",
                    });
                }
            }
        }

        Ok(log)
    }

    /// Store an entry's value in its field, or in `unknown` if its
    /// identifier is not defined by illumos.
    fn set(&mut self, id: u32, data: &[u8]) -> SetOutcome {
        fn put<T>(field: &mut Option<T>, value: Option<T>) -> SetOutcome {
            let Some(value) = value else {
                return SetOutcome::Mismatched;
            };
            match field.replace(value) {
                Some(_) => SetOutcome::Replaced,
                None => SetOutcome::Stored,
            }
        }
        let bytes =
            |data| CountedBytes::parse(data).map(|cbs| cbs.contents.to_vec());
        match id {
            0x01 => put(&mut self.id, le_u32_value(data)),
            0x02 => put(&mut self.uefi_ver, cbs_str(data)),
            0x03 => put(&mut self.sbl_ver, cbs_str(data)),
            0x04 => put(&mut self.def_user_cap, le_u64_value(data)),
            0x05 => put(&mut self.max_user_cap, le_u64_value(data)),
            0x06 => put(&mut self.min_user_cap, le_u64_value(data)),
            0x07 => put(&mut self.name, cbs_str(data)),
            0x08 => put(&mut self.log_sup, bytes(data)),
            0x09 => put(&mut self.feat_sup, bytes(data)),
            0x0a => put(&mut self.form_factor, le_u32_value(data)),
            0x0b => put(&mut self.resize_gran, le_u64_value(data)),
            0x0c => put(&mut self.ns_alloc_size, le_u64_value(data)),
            0x0d => put(&mut self.ns_reg_avail, le_u64_value(data)),
            0x0e => put(&mut self.raw_nvm, le_u64_value(data)),
            0x0f => put(&mut self.port_cfg_sts, le_u32_value(data)),
            0x10 => put(&mut self.mpn, cbs_str(data)),
            0x11 => put(&mut self.sn, cbs_str(data)),
            0x12 => put(&mut self.def_ns_attrs, le_u32_value(data)),
            0x13 => put(&mut self.git_descr, cbs_str(data)),
            0x14 => put(&mut self.smb_bl, cbs_str(data)),
            0x15 => put(&mut self.cust_id, le_u32_value(data)),
            0x16 => put(&mut self.prod_desc, cbs_str(data)),
            0x17 => put(&mut self.tmm_ver, cbs_str(data)),
            0x18 => put(
                &mut self.therm_throt_sts,
                le_u32_value(data).map(Into::into),
            ),
            0x19 => put(&mut self.assert_dump, le_u32_value(data)),
            0x1a => put(&mut self.cust_eol_sts, le_u32_value(data)),
            0x1b => put(&mut self.ifs_eol_sts, le_u32_value(data)),
            0x1c => put(
                &mut self.cust_eol_state,
                le_u32_value(data).map(Into::into),
            ),
            0x1d => {
                put(&mut self.ifs_eol_state, le_u32_value(data).map(Into::into))
            }
            0x1e => put(&mut self.fcr, le_u32_value(data)),
            0x1f => put(&mut self.vca_bpc_rev, le_u32_value(data)),
            0x20 => put(&mut self.vca_bpc_min_rev, le_u32_value(data)),
            0x21 => put(&mut self.vca_bpc_rst_seq, le_u32_value(data)),
            0x22 => put(&mut self.vca_tpc_rst_seq, le_u32_value(data)),
            0x23 => put(&mut self.vca_tpc_fss_seq, le_u32_value(data)),
            _ => {
                let value = UnknownValue::decode(data);
                if !matches!(&value, UnknownValue::Text(t) if t == UNSET_CUSTOMER_ID)
                {
                    self.unknown.push(UnknownEntry { id, value });
                }
                SetOutcome::Stored
            }
        }
    }
}

impl<'a> Controller<'a> {
    /// Get the controller's WDC Device Manageability log page, decoded with
    /// the SN840's identifiers. Only controllers that list `wdc/devmgmt` in
    /// [`Controller::log_page_discovery`] support it; illumos defines that
    /// log page for the SN840 alone.
    pub fn get_wdc_sn840_devmgmt_log_page(
        &self,
    ) -> Result<DevMgmtLog, DevMgmtError> {
        let buf = self
            .get_logpage_bytes(Sn840LogPage::DevMgmt.into())
            .map_err(|e| match e {
                LogPageBytesError::Controller(e) => e.into(),
                LogPageBytesError::TooLarge { size } => {
                    DevMgmtError::TooLarge { size }
                }
            })?;
        DevMgmtLog::parse(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `nvmeadm get-logpage nvme4 wdc/devmgmt` from an SN840 that had
    /// recorded an internal assert.
    const NVME4: &[u8] = &[
        0x14, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x0c, 0x55, 0x03, 0x04, 0x10, 0x00, 0x00, 0x00,
        0x04, 0x00, 0x00, 0x00, 0x00, 0x60, 0xe5, 0x3e, 0x7e, 0x03, 0x00, 0x00,
        0x10, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x60, 0xe5, 0x3e,
        0x7e, 0x03, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
        0x00, 0x20, 0x43, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
        0x0e, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa0, 0xac, 0xb9, 0x03, 0x00, 0x00,
        0x10, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00, 0x00, 0x00, 0xca, 0x9a, 0x3b,
        0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00,
        0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
        0x0d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x0c, 0x00, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x0c, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x20, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0x00,
        0x55, 0x6c, 0x74, 0x72, 0x61, 0x73, 0x74, 0x61, 0x72, 0x20, 0x44, 0x43,
        0x20, 0x53, 0x4e, 0x38, 0x34, 0x30, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x00,
        0x10, 0x00, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x57, 0x55, 0x53, 0x34,
        0x43, 0x36, 0x34, 0x33, 0x32, 0x44, 0x53, 0x50, 0x33, 0x58, 0x33, 0x00,
        0x14, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00,
        0x41, 0x30, 0x38, 0x34, 0x41, 0x36, 0x37, 0x43, 0x30, 0x00, 0x00, 0x00,
        0x13, 0x00, 0x00, 0x00, 0x23, 0x00, 0x00, 0x00, 0x6d, 0x61, 0x6c, 0x69,
        0x62, 0x75, 0x78, 0x2f, 0x52, 0x32, 0x32, 0x31, 0x30, 0x30, 0x31, 0x30,
        0x2e, 0x30, 0x30, 0x2d, 0x30, 0x2d, 0x67, 0x35, 0x31, 0x33, 0x61, 0x66,
        0x35, 0x66, 0x36, 0x61, 0x32, 0x64, 0x37, 0x00, 0x14, 0x00, 0x00, 0x00,
        0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x52, 0x32, 0x32, 0x31,
        0x30, 0x33, 0x30, 0x32, 0x0c, 0x00, 0x00, 0x00, 0x15, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x16, 0x00, 0x00, 0x00,
        0x1f, 0x00, 0x00, 0x00, 0x55, 0x6e, 0x6b, 0x6e, 0x6f, 0x77, 0x6e, 0x20,
        0x53, 0x46, 0x46, 0x20, 0x37, 0x6d, 0x6d, 0x20, 0x2c, 0x20, 0x49, 0x53,
        0x45, 0x20, 0x2c, 0x20, 0x47, 0x45, 0x4e, 0x45, 0x52, 0x49, 0x43, 0x00,
        0x1c, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x0e, 0x00, 0x00, 0x00,
        0x31, 0x62, 0x39, 0x36, 0x2d, 0x32, 0x37, 0x32, 0x30, 0x2d, 0x33, 0x33,
        0x30, 0x63, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0x00,
        0x19, 0x06, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
        0x05, 0x00, 0x00, 0x00, 0x30, 0x2e, 0x30, 0x2e, 0x30, 0x00, 0x00, 0x00,
        0x1c, 0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
        0x42, 0x34, 0x66, 0x5f, 0x43, 0x2e, 0x31, 0x2e, 0x30, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x19, 0x00, 0x00, 0x00,
        0x01, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x1a, 0x00, 0x00, 0x00,
        0x08, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x1b, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x1c, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x1d, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
        0x44, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x21, 0x00, 0x00, 0x00,
        0x15, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x22, 0x00, 0x00, 0x00,
        0x0f, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x23, 0x00, 0x00, 0x00,
        0x2d, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00,
        0x13, 0x00, 0x00, 0x00, 0x43, 0x55, 0x53, 0x54, 0x4f, 0x4d, 0x45, 0x52,
        0x5f, 0x49, 0x44, 0x5f, 0x47, 0x45, 0x4e, 0x45, 0x52, 0x49, 0x43, 0x00,
        0x20, 0x00, 0x00, 0x00, 0x25, 0x00, 0x00, 0x00, 0x13, 0x00, 0x00, 0x00,
        0x43, 0x55, 0x53, 0x54, 0x4f, 0x4d, 0x45, 0x52, 0x5f, 0x49, 0x44, 0x5f,
        0x47, 0x45, 0x4e, 0x45, 0x52, 0x49, 0x43, 0x00, 0x20, 0x00, 0x00, 0x00,
        0x26, 0x00, 0x00, 0x00, 0x13, 0x00, 0x00, 0x00, 0x43, 0x55, 0x53, 0x54,
        0x4f, 0x4d, 0x45, 0x52, 0x5f, 0x49, 0x44, 0x5f, 0x47, 0x45, 0x4e, 0x45,
        0x52, 0x49, 0x43, 0x00, 0x20, 0x00, 0x00, 0x00, 0x27, 0x00, 0x00, 0x00,
        0x13, 0x00, 0x00, 0x00, 0x43, 0x55, 0x53, 0x54, 0x4f, 0x4d, 0x45, 0x52,
        0x5f, 0x49, 0x44, 0x5f, 0x47, 0x45, 0x4e, 0x45, 0x52, 0x49, 0x43, 0x00,
        0x20, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0x00,
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x80, 0x81, 0xc0, 0xc2,
        0xc4, 0xc5, 0xc6, 0xca, 0xcb, 0xfa, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00,
        0x09, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04,
        0x05, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0e, 0x17, 0x7e, 0x7f, 0x80, 0x81,
        0x82, 0x83, 0xc3, 0xcb, 0xce, 0xcf, 0xd2, 0xd3,
    ];

    #[test]
    fn parses_sn840_log() {
        let log = DevMgmtLog::parse(NVME4).unwrap();
        assert_eq!(log.version, 0);
        assert_eq!(log.assert_dump, Some(1));
        assert_eq!(log.sn.as_deref(), Some("A084A67C"));
        assert_eq!(log.name.as_deref(), Some("Ultrastar DC SN840"));
        assert_eq!(log.def_user_cap, Some(3_840_755_982_336));
        assert_eq!(log.cust_eol_sts, Some(8));
        assert_eq!(log.therm_throt_sts, Some(ThermalThrottleStatus::Off));
        assert_eq!(log.cust_eol_state, Some(EolState::Normal));
        assert_eq!(log.ifs_eol_state, Some(EolState::Normal));
        assert_eq!(log.vca_tpc_fss_seq, Some(45));
        // The only unknown entries, 0x24 through 0x27, are unset customer
        // identifiers.
        assert!(log.unknown.is_empty());
        assert!(log.repeated_identifiers.is_empty());
    }

    #[test]
    fn keeps_unknown_entries() {
        // Log header plus an unknown entry holding the string "ACME".
        let mut buf = Vec::new();
        for word in [24u32, 0, 16, 0x25, 4, u32::from_le_bytes(*b"ACME")] {
            buf.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(
            DevMgmtLog::parse(&buf).unwrap().unknown,
            [UnknownEntry {
                id: 0x25,
                value: UnknownValue::Text("ACME".into())
            }]
        );
    }

    #[test]
    fn rejects_mismatched_entries() {
        // Log header and a well-formed assert_dump, then one of:
        // def_user_cap (a u64) with 4 bytes of data, id (a u32) with 8,
        // name (a counted byte string) whose count runs past its data, and
        // name whose count leaves 6 bytes of its data unused.
        for bad in [
            &[12u32, 0x04, 7][..],
            &[16, 0x01, 1, 2],
            &[16, 0x07, 9, 0],
            &[20, 0x07, 2, u32::from_le_bytes(*b"hi\0\0"), 0],
        ] {
            let mut words = vec![0u32, 0, 12, 0x19, 1];
            words.extend_from_slice(bad);
            words[0] = 4 * words.len() as u32;
            let buf: Vec<u8> =
                words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let err = DevMgmtLog::parse(&buf).unwrap_err();
            assert!(err.to_string().contains("at offset 0x14:"), "{err}");
            assert!(err.to_string().contains("doesn't fit"), "{err}");
        }
    }

    #[test]
    fn last_value_wins() {
        // Log header plus two assert_dump entries, 0 then 1.
        let mut buf = Vec::new();
        for word in [32u32, 0, 12, 0x19, 0, 12, 0x19, 1] {
            buf.extend_from_slice(&word.to_le_bytes());
        }
        let log = DevMgmtLog::parse(&buf).unwrap();
        assert_eq!(log.assert_dump, Some(1));
        assert_eq!(log.repeated_identifiers, BTreeSet::from([0x19]));
    }

    #[test]
    fn unknown_value_text_is_strict() {
        assert_eq!(
            UnknownValue::decode(b"\x02\0\0\0hi\0\0"),
            UnknownValue::Text("hi".into())
        );
        let not_text: [&[u8]; 5] = [
            // A bare u32 value.
            &7u32.to_le_bytes(),
            // Zero length.
            b"\0\0\0\0",
            // Length past the end.
            b"\x09\0\0\0hi\0\0",
            // Too much padding.
            b"\x02\0\0\0hi\0\0\0\0",
            // Non-printable text.
            b"\x02\0\0\0h\x01\0\0",
        ];
        for data in not_text {
            assert_eq!(
                UnknownValue::decode(data),
                UnknownValue::Bytes(data.to_vec()),
                "{data:?}"
            );
        }
    }

    #[test]
    fn rejects_malformed() {
        // Too short for the header.
        assert!(DevMgmtLog::parse(&NVME4[..4]).is_err());
        // Header claims more data than was read.
        assert!(DevMgmtLog::parse(&NVME4[..100]).is_err());
        // An entry length shorter than its header must not loop forever.
        let mut bad = NVME4.to_vec();
        bad[8..12].copy_from_slice(&4u32.to_le_bytes());
        let err = DevMgmtLog::parse(&bad).unwrap_err();
        assert!(err.to_string().contains("at offset 0x8:"));
        // An entry length that runs past the end of the log.
        let mut bad = NVME4.to_vec();
        bad[8..12].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
        assert!(DevMgmtLog::parse(&bad).is_err());
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip() {
        std::thread::Builder::new()
            // proptest's value tree for `DevMgmtLog` is large, and debug
            // builds copy it by value enough to overflow the default test
            // stack.
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                proptest::proptest!(|(log: DevMgmtLog)| {
                    crate::util::assert_serde_round_trip(&log);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
