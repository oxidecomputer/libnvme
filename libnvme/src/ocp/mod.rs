// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// TODO(human): rewrite by hand.
//! Log pages defined by the Open Compute Project (OCP) Datacenter NVMe SSD
//! Specification, which devices from several vendors implement.
//!
//! Section numbers, requirement identifiers such as SMART-27, and field
//! descriptions in this module are those of version 2.8 of that
//! specification.

mod smart;

pub use smart::{
    DssdVersion, NormalizedCount, SmartLog, SmartLogError,
    ThermalThrottlingStatus,
};

#[derive(Debug, Clone, Copy)]
pub(crate) enum OcpLogPage {
    Smart,
}

/// A version of the OCP Datacenter NVMe SSD Specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct OcpVersion {
    pub major: u16,
    pub minor: u16,
}

/// A value from a field that version `MAJOR.MINOR` of the OCP specification
/// added to the log page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum VersionGated<T, const MAJOR: u16, const MINOR: u16> {
    Supported(T),
    /// The log page uses the layout of a version of the specification
    /// before `MAJOR.MINOR`.
    Unsupported,
}

impl<T, const MAJOR: u16, const MINOR: u16> VersionGated<T, MAJOR, MINOR> {
    /// The version of the specification that added the field.
    pub const ADDED_IN: OcpVersion = OcpVersion { major: MAJOR, minor: MINOR };

    /// Returns `Supported(value)` if `version` is at least
    /// [`Self::ADDED_IN`], and `Unsupported` otherwise.
    pub(crate) fn new(version: OcpVersion, value: T) -> Self {
        if version >= Self::ADDED_IN {
            Self::Supported(value)
        } else {
            Self::Unsupported
        }
    }
}
