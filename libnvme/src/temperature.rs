// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::num::NonZeroU16;

/// A temperature reported by an NVMe controller, which reports them in
/// Kelvin.
///
/// 0 K isn't a real reading. NVMe uses it to mean a temperature sensor isn't
/// implemented or a threshold isn't reported, so it can't be represented
/// here; [`Temperature::from_kelvin`] returns `None` for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct Temperature {
    kelvin: NonZeroU16,
}

impl Temperature {
    /// Returns `None` for 0 K, which NVMe uses to mean that a temperature
    /// isn't reported.
    pub const fn from_kelvin(kelvin: u16) -> Option<Self> {
        match NonZeroU16::new(kelvin) {
            Some(kelvin) => Some(Self { kelvin }),
            None => None,
        }
    }

    pub fn kelvin(&self) -> u16 {
        self.kelvin.get()
    }

    pub fn celsius(&self) -> i32 {
        i32::from(self.kelvin()) - 273
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(Temperature::from_kelvin(0), None);
        let t = Temperature::from_kelvin(308).unwrap();
        assert_eq!(t.kelvin(), 308);
        assert_eq!(t.celsius(), 35);
        assert_eq!(Temperature::from_kelvin(1).unwrap().celsius(), -272);
    }

    #[cfg(feature = "serde")]
    #[test_strategy::proptest]
    fn serde_round_trip(temperature: Temperature) {
        crate::util::assert_serde_round_trip(&temperature);
    }
}
