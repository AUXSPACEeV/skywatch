//! The "aurora" SMP group (group 64): state machine status, thresholds,
//! sensors and the files on the SD card.
//!
//! The message format is specified in aurora's `doc/lib/mgmt.md` and
//! `include/aurora/lib/mgmt.h`. Each submodule holds one command (or a pair
//! of commands that belong together) with its request and response types.

#[macro_use]
mod command;
mod error;
mod files;
mod sensors;
mod state;
mod thresholds;

pub use command::{Empty, RawCmd};
pub use error::AuroraErr;
pub use files::{FileDirs, FileDirsCmd, FileEntry, FileListCmd, FileListPage, FileListRequest};
pub use sensors::{Baro, Flight, Imu, Sensors, SensorsCmd, Vbat};
pub use state::{FlightState, ImageStatus, State, StateCmd};
pub use thresholds::{
    ThresholdError, ThresholdField, ThresholdInfo, ThresholdInfoCmd, ThresholdValues, Thresholds,
    ThresholdsCmd, ThresholdsWrite, ThresholdsWriteCmd, ThresholdsWritten,
};

/// Default SMP group of the aurora commands (`CONFIG_AURORA_MGMT_GROUP_ID`).
pub const GROUP_ID: u16 = 64;

/// Command IDs (`enum aurora_mgmt_id`).
pub mod id {
    /// State machine status.
    pub const STATE: u8 = 0;
    /// Read / write the thresholds.
    pub const THRESHOLDS: u8 = 1;
    /// Threshold names, units and limits.
    pub const THRESHOLD_INFO: u8 = 2;
    /// Latest sample of every source.
    pub const SENSORS: u8 = 3;
    /// Directories and files on the SD card.
    pub const FILES: u8 = 4;
}

/// Helpers for the decoding tests of the submodules.
#[cfg(test)]
mod test_util {
    use serde::Serialize;
    use serde::de::DeserializeOwned;

    /// CBOR bytes of `v`.
    pub fn encode<T: Serialize>(v: &T) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(v, &mut out).unwrap();
        out
    }

    /// Decodes CBOR bytes, panicking on errors.
    pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> T {
        ciborium::from_reader(bytes).unwrap()
    }

    /// Encodes `v` and decodes the bytes as `T`: what a response built
    /// with `cbor!` looks like to the typed decoder.
    pub fn roundtrip<T: DeserializeOwned>(v: &impl Serialize) -> T {
        decode(&encode(v))
    }
}
