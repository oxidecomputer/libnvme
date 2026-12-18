// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::ffi::c_uint;

/// `osh_bunb` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_bunb {
    pub bunb_raw: [u8; 6],
    pub bunb_norm: u16,
}

/// `osh_bsnb` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_bsnb {
    pub bsnb_raw: [u8; 6],
    pub bsnb_norm: u16,
}

/// `osh_e2e` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_e2e {
    pub e2e_det: u32,
    pub e2e_corr: u32,
}

/// `osh_udec` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_udec {
    pub udec_max: u32,
    pub udec_min: u32,
}

/// `osh_therm` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_therm {
    pub therm_event: u8,
    pub throt_level: u8,
}

/// `osh_dssd` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_dssd {
    pub dssd_errata: u8,
    pub dssd_point: u16,
    pub dssd_minor: u16,
    pub dssd_major: u8,
}

/// `osh_sapfc` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_sapfc {
    pub safpc_raw: u32,
    pub safpc_norm: u8,
    pub safpc_rsvd239: [u8; 3],
}

/// `osh_saurc` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_saurc {
    pub saurc_raw: u32,
    pub saurc_norm: u8,
    pub saurc_rsvd239: [u8; 3],
}

/// `osh_saefc` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_saefc {
    pub saefc_raw: u32,
    pub saefc_norm: u8,
    pub saefc_rsvd239: [u8; 3],
}

/// `osh_diubnb` of [`ocp_vul_smart_t`], which is an anonymous struct in C.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_diubnb {
    pub diunb_raw: [u8; 6],
    pub diunb_norm: u16,
}

/// OCP SMART / Health log page (`ocp/smart`), from `sys/nvme/ocp.h`.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_smart_t {
    pub osh_pmed_write: [u8; 16],
    pub osh_pmed_read: [u8; 16],
    pub osh_bunb: ocp_vul_smart_bunb,
    pub osh_bsnb: ocp_vul_smart_bsnb,
    pub osh_xor_rec: u64,
    pub osh_read_unrec: u64,
    pub osh_soft_ecc_err: u64,
    pub osh_e2e: ocp_vul_smart_e2e,
    pub osh_sys_used: u8,
    pub osh_refresh: [u8; 7],
    pub osh_udec: ocp_vul_smart_udec,
    pub osh_therm: ocp_vul_smart_therm,
    // Added in OCP 2.0
    pub osh_dssd: ocp_vul_smart_dssd,
    // Added in OCP 1.0
    pub osh_pcie_errcor: u64,
    pub osh_inc_shut: u32,
    pub osh_rsvd116: [u8; 4],
    pub osh_free: u8,
    pub osh_rsvd121: [u8; 7],
    pub osh_cap_health: u16,
    // Added in OCP 2.0
    pub osh_nvme_base_errata: u8,
    // Added in OCP 2.5
    pub osh_nvme_cmd_errata: u8,
    // Added in OCP 2.6
    pub osh_nvme_pcie_errata: u8,
    pub osh_nvme_mi_errata: u8,
    // Added in OCP 1.0
    pub osh_rsvd132: [u8; 2],
    pub osh_unaligned: u64,
    pub osh_sec_vers: u64,
    pub osh_nuse: u64,
    pub osh_plp_start: [u8; 16],
    pub osh_endurance: [u8; 16],
    // Added in OCP 2.0
    pub osh_pcie_retrain: u64,
    pub osh_ps_change: u64,
    // Added in OCP 2.5
    pub osh_min_fwrev: u64,
    // Added in OCP 2.6
    pub osh_tmd: u16,
    pub osh_mdft: u16,
    pub osh_mdo: u16,
    pub osh_max_temp: u8,
    // Added in OCP 2.7
    pub osh_ff: u8,
    // Added in OCP 2.6
    pub osh_naec: u64,
    pub osh_ct: u32,
    pub osh_sapfc: ocp_vul_smart_sapfc,
    pub osh_saurc: ocp_vul_smart_saurc,
    pub osh_saefc: ocp_vul_smart_saefc,
    pub osh_mppc: u16,
    pub osh_cap: u16,
    pub osh_lpc: [u8; 6],
    pub osh_dfr: [u8; 8],
    pub osh_dfbu: [u8; 16],
    pub osh_dfbl: [u8; 64],
    // Added in OCP 2.7
    pub osh_diubnb: ocp_vul_smart_diubnb,
    // Added in OCP 1.0
    pub osh_rsvd366: [u8; 494 - 366],
    pub osh_vers: u16,
    pub osh_guid: [u8; 16],
}

const _: () = assert!(std::mem::size_of::<ocp_vul_smart_t>() == 512);

/// OCP Error Recovery log page (`ocp/errrec`), from `sys/nvme/ocp.h`.
#[repr(C, packed)]
#[derive(Debug, Copy, Clone)]
#[cfg_attr(
    feature = "zerocopy",
    derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable)
)]
pub struct ocp_vul_errrec_t {
    pub oer_prwt: u16,
    pub oer_pra: u8,
    pub oer_dra: u8,
    pub oer_panic_id: u64,
    pub oer_devcap: u32,
    pub oer_vsr_opcode: u8,
    pub oer_rsvd17: [u8; 3],
    pub oer_vsr_cdw12: u32,
    pub oer_vsr_cdw13: u32,
    // Added in OCP 2.0
    pub oer_vsr_to: u8,
    pub oer_dra2: u8,
    pub oer_dra2_to: u8,
    // Added in OCP 2.5
    pub oer_npanic: u8,
    pub oer_old_panics: [u64; 4],
    // Added in OCP 1.0
    pub oer_rsvd54: [u8; 430],
    pub oer_vers: u16,
    pub oer_guid: [u8; 16],
}

const _: () = assert!(std::mem::size_of::<ocp_vul_errrec_t>() == 512);

pub const OCP_LOG_ERRREC_F_PRA_CTRL: ocp_errrec_pra_t = 1 << 0;
pub const OCP_LOG_ERRREC_F_PRA_SUBSYS: ocp_errrec_pra_t = 1 << 1;
pub const OCP_LOG_ERRREC_F_PRA_FLR: ocp_errrec_pra_t = 1 << 2;
pub const OCP_LOG_ERRREC_F_PRA_PERST: ocp_errrec_pra_t = 1 << 3;
pub const OCP_LOG_ERRREC_F_PRA_POWER: ocp_errrec_pra_t = 1 << 4;
pub const OCP_LOG_ERRREC_F_PRA_HOT: ocp_errrec_pra_t = 1 << 5;
/// Bits of `oer_pra` of [`ocp_vul_errrec_t`].
pub type ocp_errrec_pra_t = c_uint;

pub const OCP_LOG_ERRREC_F_DRA_NONE: ocp_errrec_dra_t = 1 << 0;
pub const OCP_LOG_ERRREC_F_DRA_FMT: ocp_errrec_dra_t = 1 << 1;
pub const OCP_LOG_ERRREC_F_DRA_VSC: ocp_errrec_dra_t = 1 << 2;
pub const OCP_LOG_ERRREC_F_DRA_VAR: ocp_errrec_dra_t = 1 << 3;
pub const OCP_LOG_ERRREC_F_DRA_REPLACE: ocp_errrec_dra_t = 1 << 4;
pub const OCP_LOG_ERRREC_F_DRA_SANITIZE: ocp_errrec_dra_t = 1 << 5;
// Added in OCP 2.5
pub const OCP_LOG_ERRREC_F_DRA_DATALOSS: ocp_errrec_dra_t = 1 << 6;
/// Bits of `oer_dra` of [`ocp_vul_errrec_t`].
pub type ocp_errrec_dra_t = c_uint;

pub const OCP_LOG_ERRREC_F_DEVCAP_AEN: ocp_errrec_devcap_t = 1 << 0;
pub const OCP_LOG_ERRREC_F_DEVCAP_CFS: ocp_errrec_devcap_t = 1 << 1;
/// Bits of `oer_devcap` of [`ocp_vul_errrec_t`].
pub type ocp_errrec_devcap_t = c_uint;
