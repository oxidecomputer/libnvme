// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::mem;

use bitfield_struct::bitfield;
use libnvme_sys::{identify::nvme_uint128_t, nvme::*};
use thiserror::Error;
use zerocopy::{FromBytes, SizeError};

use crate::{
    controller::{Controller, NvmeControllerError},
    controller_info::{ControllerInfo, NvmeVersion},
    logpage::{LogPageBytesError, LogPageName},
    temperature::Temperature,
};

/// A value from a field that NVMe version `MAJOR.MINOR` added to the log
/// page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub enum VersionGated<T, const MAJOR: u16, const MINOR: u16> {
    Supported(T),
    /// The controller's NVMe version is before `MAJOR.MINOR`.
    Unsupported,
}

impl<T, const MAJOR: u16, const MINOR: u16> VersionGated<T, MAJOR, MINOR> {
    /// The NVMe version that added the field.
    pub const ADDED_IN: NvmeVersion =
        NvmeVersion { major: MAJOR, minor: MINOR };

    /// Returns `Supported(value)` if `version` is at least
    /// [`Self::ADDED_IN`], and `Unsupported` otherwise.
    fn new(version: NvmeVersion, value: T) -> Self {
        if version >= Self::ADDED_IN {
            Self::Supported(value)
        } else {
            Self::Unsupported
        }
    }
}

/// The Critical Warning field of the SMART / Health log page. Each is `true`
/// if that warning is raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct CriticalWarnings {
    /// Available spare capacity has fallen below the threshold.
    pub available_spare_low: bool,
    /// Temperature is outside the threshold.
    pub temperature: bool,
    /// Reliability is degraded due to media errors.
    pub reliability_degraded: bool,
    /// Media has been placed in read-only mode.
    pub read_only: bool,
    /// Volatile memory backup device has failed. A controller can raise
    /// this without advertising a volatile write cache.
    pub volatile_memory_backup_failed: bool,
    /// Persistent Memory Region has become read-only or unreliable.
    pub persistent_memory_region_read_only: VersionGated<bool, 1, 4>,
    /// A change to a personality's settings did not complete and could not be
    /// reverted, leaving them in an indeterminate state.
    pub indeterminate_personality_state: VersionGated<bool, 2, 3>,
}

/// `hl_crit_warn` of the SMART / Health log page.
#[bitfield(u8)]
struct HlCritWarn {
    /// available space too low
    #[bits(1, access = RO)]
    cw_avail: u8,
    /// temperature too high
    #[bits(1, access = RO)]
    cw_temp: u8,
    /// degraded reliability
    #[bits(1, access = RO)]
    cw_reliab: u8,
    /// media is read-only
    #[bits(1, access = RO)]
    cw_readonly: u8,
    /// volatile memory backup failed
    #[bits(1, access = RO)]
    cw_volatile: u8,
    /// Persistent Memory Region R/O (1.4)
    #[bits(1, access = RO)]
    cw_pmrro: u8,
    /// Indeterminate Personality State (2.3)
    #[bits(1, access = RO)]
    cw_ips: u8,
    #[bits(1)]
    _cw_rsvd: u8,
}

/// The Endurance Group Critical Warning Summary field of the SMART / Health
/// log page (1.4). Each is `true` if that warning is raised for one or more
/// Endurance Groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct EnduranceGroupWarnings {
    /// Available spare capacity has fallen below the threshold.
    pub available_spare_low: bool,
    /// Reliability is degraded due to media or internal errors.
    pub reliability_degraded: bool,
    /// Namespaces have been placed in read-only mode, other than by a change
    /// in their write protection state.
    pub read_only: bool,
}

/// `hl_ecgcws` of the SMART / Health log page.
#[bitfield(u8)]
struct HlEcgcws {
    /// Endurance Group available spare low (1.4)
    #[bits(1, access = RO)]
    ecgws_egascbt: u8,
    #[bits(1)]
    _ecgws_rsvd1: u8,
    /// Endurance Group degraded reliability (1.4)
    #[bits(1, access = RO)]
    ecgws_egdr: u8,
    /// Endurance Group read-only (1.4)
    #[bits(1, access = RO)]
    ecgws_egro: u8,
    #[bits(4)]
    _ecgws_rsvd: u8,
}

/// Serializes a `u128` as a decimal string. serde can't carry a `u128`
/// through `serde_json::Value` or a flattened or tagged container, and many
/// JSON readers aren't exact above 2^53.
#[cfg(feature = "serde")]
mod u128_string {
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

/// The SMART / Health log page for an NVMe controller.
///
/// Data units are converted to bytes. A field added by an NVMe version later
/// than the controller's is [`VersionGated::Unsupported`]. A value that the
/// controller's Identify data makes meaningless is `None`. Both follow
/// `nvme_print_health_log()` in illumos `cmd/nvmeadm/nvmeadm_print.c`.
///
/// With the `serde` feature, the `u128` counters serialize as decimal
/// strings.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct HealthLogPage {
    pub critical_warnings: CriticalWarnings,
    /// Endurance Group critical warnings.
    pub endurance_group_warnings: VersionGated<EnduranceGroupWarnings, 1, 4>,
    /// Composite temperature. `None` if the controller reports 0 K, which
    /// isn't a valid reading.
    pub temperature: Option<Temperature>,
    /// Normalized percentage of remaining spare capacity.
    pub available_spare_percent: u8,
    /// Normalized percentage threshold for `available_spare_percent`.
    pub available_spare_threshold_percent: u8,
    /// Vendor estimate of the percentage of rated life used; may exceed 100.
    pub life_used_percent: u8,
    /// Bytes read by the host. The controller counts in units of 512,000
    /// bytes, rounded up.
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub data_read_bytes: u128,
    /// Bytes written by the host, counted as `data_read_bytes` is.
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub data_written_bytes: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub host_read_commands: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub host_write_commands: u128,
    /// Minutes the controller was busy with I/O commands.
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub controller_busy_minutes: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub power_cycles: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub power_on_hours: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub unsafe_shutdowns: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub media_errors: u128,
    #[cfg_attr(feature = "serde", serde(with = "u128_string"))]
    pub error_log_entries: u128,
    /// Minutes above the warning composite temperature threshold. The value
    /// is `None` if the controller reports no warning threshold.
    pub warning_temperature_minutes: VersionGated<Option<u32>, 1, 2>,
    /// Minutes above the critical composite temperature threshold. The value
    /// is `None` if the controller reports no critical threshold.
    pub critical_temperature_minutes: VersionGated<Option<u32>, 1, 2>,
    /// Temperature sensors 1 through 8, in order. A sensor is `None` if it
    /// isn't implemented.
    pub temperature_sensors: VersionGated<[Option<Temperature>; 8], 1, 2>,
    /// Thermal management statistics.
    pub thermal_management: VersionGated<ThermalManagement, 1, 3>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, derive(test_strategy::Arbitrary))]
pub struct ThermalManagement {
    /// Transitions into thermal management temperature 1.
    pub temp1_transitions: u32,
    /// Transitions into thermal management temperature 2.
    pub temp2_transitions: u32,
    /// Seconds in thermal management temperature 1.
    pub temp1_seconds: u32,
    /// Seconds in thermal management temperature 2.
    pub temp2_seconds: u32,
}

/// Controller properties that determine which health fields are meaningful.
#[derive(Debug, Clone, Copy)]
struct HealthContext {
    version: NvmeVersion,
    /// Warning Composite Temperature Threshold. `None` if the controller
    /// does not report one.
    wctemp: Option<Temperature>,
    /// Critical Composite Temperature Threshold. `None` if the controller
    /// does not report one.
    cctemp: Option<Temperature>,
}

impl HealthContext {
    fn new(info: &ControllerInfo) -> Self {
        Self {
            version: info.version(),
            wctemp: info.warning_composite_temp(),
            cctemp: info.critical_composite_temp(),
        }
    }
}

fn u128_from(v: nvme_uint128_t) -> u128 {
    (u128::from(v.hi) << 64) | u128::from(v.lo)
}

/// Data units are 1000 512-byte blocks.
fn data_units_to_bytes(units: nvme_uint128_t) -> u128 {
    u128_from(units).saturating_mul(1000 * 512)
}

impl HealthLogPage {
    fn init(logpage: nvme_health_log_t, ctx: &HealthContext) -> Self {
        let cw = HlCritWarn::from_bits(logpage.hl_crit_warn);
        let eg = HlEcgcws::from_bits(logpage.hl_ecgcws);
        let sensors = [
            logpage.hl_temp_sensor_1,
            logpage.hl_temp_sensor_2,
            logpage.hl_temp_sensor_3,
            logpage.hl_temp_sensor_4,
            logpage.hl_temp_sensor_5,
            logpage.hl_temp_sensor_6,
            logpage.hl_temp_sensor_7,
            logpage.hl_temp_sensor_8,
        ];
        Self {
            critical_warnings: CriticalWarnings {
                available_spare_low: cw.cw_avail() != 0,
                temperature: cw.cw_temp() != 0,
                reliability_degraded: cw.cw_reliab() != 0,
                read_only: cw.cw_readonly() != 0,
                volatile_memory_backup_failed: cw.cw_volatile() != 0,
                persistent_memory_region_read_only: VersionGated::new(
                    ctx.version,
                    cw.cw_pmrro() != 0,
                ),
                indeterminate_personality_state: VersionGated::new(
                    ctx.version,
                    cw.cw_ips() != 0,
                ),
            },
            endurance_group_warnings: VersionGated::new(
                ctx.version,
                EnduranceGroupWarnings {
                    available_spare_low: eg.ecgws_egascbt() != 0,
                    reliability_degraded: eg.ecgws_egdr() != 0,
                    read_only: eg.ecgws_egro() != 0,
                },
            ),
            temperature: Temperature::from_kelvin(logpage.hl_temp),
            available_spare_percent: logpage.hl_avail_spare,
            available_spare_threshold_percent: logpage.hl_avail_spare_thr,
            life_used_percent: logpage.hl_used,
            data_read_bytes: data_units_to_bytes(logpage.hl_data_read),
            data_written_bytes: data_units_to_bytes(logpage.hl_data_write),
            host_read_commands: u128_from(logpage.hl_host_read),
            host_write_commands: u128_from(logpage.hl_host_write),
            controller_busy_minutes: u128_from(logpage.hl_ctrl_busy),
            power_cycles: u128_from(logpage.hl_power_cycles),
            power_on_hours: u128_from(logpage.hl_power_on_hours),
            unsafe_shutdowns: u128_from(logpage.hl_unsafe_shutdn),
            media_errors: u128_from(logpage.hl_media_errors),
            error_log_entries: u128_from(logpage.hl_errors_logged),
            warning_temperature_minutes: VersionGated::new(
                ctx.version,
                ctx.wctemp.is_some().then_some(logpage.hl_warn_temp_time),
            ),
            critical_temperature_minutes: VersionGated::new(
                ctx.version,
                ctx.cctemp.is_some().then_some(logpage.hl_crit_temp_time),
            ),
            temperature_sensors: VersionGated::new(
                ctx.version,
                sensors.map(Temperature::from_kelvin),
            ),
            thermal_management: VersionGated::new(
                ctx.version,
                ThermalManagement {
                    temp1_transitions: logpage.hl_tmtemp_1_tc,
                    temp2_transitions: logpage.hl_tmtemp_2_tc,
                    temp1_seconds: logpage.hl_tmtemp_1_time,
                    temp2_seconds: logpage.hl_tmtemp_2_time,
                },
            ),
        }
    }
}

#[derive(Debug, Error)]
pub enum HealthLogPageError {
    #[error(transparent)]
    ControllerError(#[from] NvmeControllerError),
    #[error(
        "libnvme says the log page is {} bytes but it should be {} bytes",
        size,
        expected_size
    )]
    UnexpectedSize { size: usize, expected_size: usize },
}

impl<'a> Controller<'a> {
    /// Get the controller's SMART / Health log page.
    pub fn get_health_log_page(
        &self,
    ) -> Result<HealthLogPage, HealthLogPageError> {
        let ctx = HealthContext::new(&self.get_info()?);
        let expected_size = mem::size_of::<nvme_health_log_t>();
        let buf =
            self.get_logpage_bytes(LogPageName::Health).map_err(
                |e| match e {
                    LogPageBytesError::Controller(e) => e.into(),
                    LogPageBytesError::TooLarge { size } => {
                        HealthLogPageError::UnexpectedSize {
                            size,
                            expected_size,
                        }
                    }
                },
            )?;
        let logpage = nvme_health_log_t::read_from_bytes(&buf).map_err(
            |_: SizeError<_, _>| HealthLogPageError::UnexpectedSize {
                size: buf.len(),
                expected_size,
            },
        )?;
        Ok(HealthLogPage::init(logpage, &ctx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerocopy::FromZeros;
    use VersionGated::{Supported, Unsupported};

    const fn version(major: u16, minor: u16) -> NvmeVersion {
        NvmeVersion { major, minor }
    }

    const CTX: HealthContext = HealthContext {
        version: version(1, 4),
        wctemp: Temperature::from_kelvin(343),
        cctemp: Temperature::from_kelvin(353),
    };

    fn nvme_u128(v: u64) -> nvme_uint128_t {
        nvme_uint128_t { lo: v, hi: 0 }
    }

    /// Values from a Micron 7450.
    fn micron_sample() -> nvme_health_log_t {
        let mut log = nvme_health_log_t::new_zeroed();
        log.hl_temp = 47 + 273;
        log.hl_avail_spare = 100;
        log.hl_avail_spare_thr = 10;
        log.hl_data_read = nvme_u128(27_300);
        log.hl_data_write = nvme_u128(33_600);
        log.hl_host_read = nvme_u128(1_957_633);
        log.hl_host_write = nvme_u128(1_526_967);
        log.hl_ctrl_busy = nvme_u128(2);
        log.hl_power_cycles = nvme_u128(15);
        log.hl_power_on_hours = nvme_u128(234);
        log.hl_unsafe_shutdn = nvme_u128(14);
        log.hl_temp_sensor_1 = 61 + 273;
        log.hl_temp_sensor_2 = 53 + 273;
        log.hl_temp_sensor_3 = 43 + 273;
        log
    }

    #[test]
    fn converts_units() {
        let h = HealthLogPage::init(micron_sample(), &CTX);
        assert_eq!(h.temperature.map(|t| t.celsius()), Some(47));
        assert_eq!(h.data_read_bytes, 27_300 * 512_000);
        assert_eq!(h.data_written_bytes, 33_600 * 512_000);
        assert_eq!(h.power_on_hours, 234);
        let sensor = |celsius: u16| Temperature::from_kelvin(celsius + 273);
        assert_eq!(
            h.temperature_sensors,
            Supported([
                sensor(61),
                sensor(53),
                sensor(43),
                None,
                None,
                None,
                None,
                None
            ])
        );
        assert_eq!(h.warning_temperature_minutes, Supported(Some(0)));
        assert!(matches!(h.thermal_management, Supported(_)));
    }

    #[test]
    fn zero_kelvin_is_unreported() {
        let mut log = micron_sample();
        log.hl_temp = 0;
        assert_eq!(HealthLogPage::init(log, &CTX).temperature, None);
    }

    #[test]
    fn critical_warnings() {
        const NONE: CriticalWarnings = CriticalWarnings {
            available_spare_low: false,
            temperature: false,
            reliability_degraded: false,
            read_only: false,
            volatile_memory_backup_failed: false,
            persistent_memory_region_read_only: Supported(false),
            indeterminate_personality_state: Supported(false),
        };
        let cases = [
            (0, NONE),
            (1 << 0, CriticalWarnings { available_spare_low: true, ..NONE }),
            (1 << 1, CriticalWarnings { temperature: true, ..NONE }),
            (1 << 2, CriticalWarnings { reliability_degraded: true, ..NONE }),
            (1 << 3, CriticalWarnings { read_only: true, ..NONE }),
            (
                1 << 4,
                CriticalWarnings {
                    volatile_memory_backup_failed: true,
                    ..NONE
                },
            ),
            (
                1 << 5,
                CriticalWarnings {
                    persistent_memory_region_read_only: Supported(true),
                    ..NONE
                },
            ),
            (
                1 << 6,
                CriticalWarnings {
                    indeterminate_personality_state: Supported(true),
                    ..NONE
                },
            ),
            // Bit 7 is reserved.
            (1 << 7, NONE),
        ];
        let ctx = HealthContext { version: version(2, 3), ..CTX };
        for (bits, expected) in cases {
            let mut log = micron_sample();
            log.hl_crit_warn = bits;
            let cw = HealthLogPage::init(log, &ctx).critical_warnings;
            assert_eq!(cw, expected, "hl_crit_warn = 0x{bits:02x}");
        }
    }

    #[test]
    fn endurance_group_warnings() {
        const NONE: EnduranceGroupWarnings = EnduranceGroupWarnings {
            available_spare_low: false,
            reliability_degraded: false,
            read_only: false,
        };
        let cases = [
            (0, NONE),
            (
                1 << 0,
                EnduranceGroupWarnings { available_spare_low: true, ..NONE },
            ),
            // Bit 1 is reserved.
            (1 << 1, NONE),
            (
                1 << 2,
                EnduranceGroupWarnings { reliability_degraded: true, ..NONE },
            ),
            (1 << 3, EnduranceGroupWarnings { read_only: true, ..NONE }),
        ];
        for (bits, expected) in cases {
            let mut log = micron_sample();
            log.hl_ecgcws = bits;
            let eg = HealthLogPage::init(log, &CTX).endurance_group_warnings;
            assert_eq!(eg, Supported(expected), "hl_ecgcws = 0x{bits:02x}");
        }
    }

    #[test]
    fn version_gating() {
        let h = HealthLogPage::init(micron_sample(), &CTX);
        assert_eq!(
            h.critical_warnings.persistent_memory_region_read_only,
            Supported(false)
        );
        assert_eq!(
            h.critical_warnings.indeterminate_personality_state,
            Unsupported
        );

        let ctx = HealthContext { version: version(1, 1), ..CTX };
        let h = HealthLogPage::init(micron_sample(), &ctx);
        assert_eq!(
            h.critical_warnings.persistent_memory_region_read_only,
            Unsupported
        );
        assert_eq!(h.endurance_group_warnings, Unsupported);
        assert_eq!(h.temperature_sensors, Unsupported);
        assert_eq!(h.warning_temperature_minutes, Unsupported);
        assert_eq!(h.thermal_management, Unsupported);

        let ctx = HealthContext { version: version(1, 2), wctemp: None, ..CTX };
        let h = HealthLogPage::init(micron_sample(), &ctx);
        assert!(matches!(
            h.temperature_sensors,
            Supported(sensors) if sensors.iter().flatten().count() == 3
        ));
        assert_eq!(h.warning_temperature_minutes, Supported(None));
        assert_eq!(h.critical_temperature_minutes, Supported(Some(0)));
        assert_eq!(h.thermal_management, Unsupported);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trips_large_counters() {
        #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        struct Flattened {
            serial: String,
            #[serde(flatten)]
            health: HealthLogPage,
        }

        let mut health = HealthLogPage::init(micron_sample(), &CTX);
        health.data_read_bytes = u128::from(u64::MAX) + 1;
        health.error_log_entries = u128::MAX;

        let value = serde_json::to_value(&health).unwrap();
        assert_eq!(value["data_read_bytes"], "18446744073709551616");
        assert_eq!(value["power_on_hours"], "234");
        assert_eq!(
            serde_json::from_value::<HealthLogPage>(value).unwrap(),
            health
        );

        let flattened = Flattened { serial: "FAKE-SERIAL".to_string(), health };
        let json = serde_json::to_string(&flattened).unwrap();
        assert_eq!(
            serde_json::from_str::<Flattened>(&json).unwrap(),
            flattened
        );
    }

    #[test]
    fn data_units() {
        assert_eq!(data_units_to_bytes(nvme_u128(0)), 0);
        assert_eq!(data_units_to_bytes(nvme_u128(1)), 512_000);
        let max = nvme_uint128_t { lo: u64::MAX, hi: u64::MAX };
        assert_eq!(data_units_to_bytes(max), u128::MAX);
    }

    #[cfg(feature = "serde")]
    #[test_strategy::proptest]
    fn serde_round_trip(health: HealthLogPage) {
        crate::util::assert_serde_round_trip(&health);
    }
}
