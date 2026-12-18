// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

pub(crate) trait FfiPtr: Sized {
    type Ptr;

    unsafe fn from_raw(ptr: Self::Ptr) -> Self;
}

/// Serializes a `u128` as a decimal string. serde can't carry a `u128`
/// through `serde_json::Value` or a flattened or tagged container, and many
/// JSON readers aren't exact above 2^53.
#[cfg(feature = "serde")]
pub(crate) mod u128_string {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        value: &u128,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<u128, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

/// Asserts that `value` survives a round trip through JSON text,
/// `serde_json::Value`, and bincode.
#[cfg(all(test, feature = "serde"))]
pub(crate) fn assert_serde_round_trip<T>(value: &T)
where
    T: serde::Serialize
        + serde::de::DeserializeOwned
        + PartialEq
        + std::fmt::Debug,
{
    use bincode::Options;

    let json = serde_json::to_string(value).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value);

    let tree = serde_json::to_value(value).unwrap();
    assert_eq!(&serde_json::from_value::<T>(tree).unwrap(), value);

    // bincode is positional and these options reject trailing bytes.
    let bytes = bincode::options().serialize(value).unwrap();
    assert_eq!(&bincode::options().deserialize::<T>(&bytes).unwrap(), value);
}
