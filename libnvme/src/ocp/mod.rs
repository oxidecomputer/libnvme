// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Log pages defined by the Open Compute Project (OCP) Datacenter NVMe SSD
//! Specification.

mod error_recovery;
mod smart;

use std::{cmp::Ordering, fmt};

pub use error_recovery::{
    DeviceCapabilities, DeviceRecoveryActions, ErrorRecoveryLog,
    ErrorRecoveryLogError, PanicId, ResetActions, VendorSpecificCommand,
};
pub use smart::{
    BadNandBlocks, DssdVersion, NormalizedCount, SmartLog, SmartLogError,
    ThermalThrottlingStatus,
};

#[derive(Debug, Clone, Copy)]
pub(crate) enum OcpLogPage {
    Smart,
    ErrorRecovery,
}

/// A version of the OCP Datacenter NVMe SSD Specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct OcpVersion {
    pub major: u16,
    pub minor: u16,
}

impl Ord for OcpVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major.cmp(&other.major).then(self.minor.cmp(&other.minor))
    }
}

impl PartialOrd for OcpVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for OcpVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    const fn version(major: u16, minor: u16) -> OcpVersion {
        OcpVersion { major, minor }
    }

    #[test]
    fn versions_order_by_major_then_minor() {
        assert!(version(1, 9) < version(2, 0));
        assert!(version(2, 5) < version(2, 6));
        assert!(version(2, 9) < version(2, 10));
        assert_eq!(version(2, 5).cmp(&version(2, 5)), Ordering::Equal);
    }

    #[test]
    fn version_displays_as_major_dot_minor() {
        assert_eq!(version(2, 5).to_string(), "2.5");
    }
}
