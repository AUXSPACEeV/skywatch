//! The "aurora" SMP group (group 64): state machine status and sensors.
//!
//! The message format is specified in aurora's `doc/lib/mgmt.md` and
//! `include/aurora/lib/mgmt.h`

use mcumgr_toolkit::commands::McuMgrCommand;
use serde::{Deserialize, Serialize};

/// Default SMP group of the aurora commands (`CONFIG_AURORA_MGMT_GROUP_ID`)
pub const GROUP_ID: u16 = 64;

/// Command IDs (`enum aurora_mgmt_id`).
pub mod id {
    /// State machine status
    pub const STATE: u8 = 0;
    /// Read / write the thresholds
    pub const THRESHOLDS: u8 = 1;
    /// Threshold names, units and limits
    pub const THRESHOLD_INFO: u8 = 2;
    /// Latest sample of every source
    pub const SENSORS: u8 = 3;
    /// Log directories and files
    pub const FILES: u8 = 4;
}

/// Group-specific error codes (`enum aurora_mgmt_err`), sent as
/// `err: {group: 64, rc}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuroraErr {
    /// Unspecified error
    Unknown,
    /// No threshold with this name
    FieldUnknown,
    /// Value outside the field's limits
    FieldRange,
    /// Applied, but saving to flash failed
    StoreFailed,
    /// Image test: the image is for another board
    ImageWrongBoard,
    /// Image test: the image carries no board ID
    ImageNoBoardId,
}

impl AuroraErr {
    /// Maps an `err.rc` of the aurora group
    pub fn from_rc(rc: i32) -> Option<Self> {
        Some(match rc {
            1 => Self::Unknown,
            2 => Self::FieldUnknown,
            3 => Self::FieldRange,
            4 => Self::StoreFailed,
            5 => Self::ImageWrongBoard,
            6 => Self::ImageNoBoardId,
            _ => return None,
        })
    }

    /// String Error
    pub fn describe(self) -> &'static str {
        match self {
            Self::Unknown => "unspecified error",
            Self::FieldUnknown => "no threshold with this name",
            Self::FieldRange => "value outside the field's limits",
            Self::StoreFailed => "applied, but saving to flash failed",
            Self::ImageWrongBoard => "the image is for another board",
            Self::ImageNoBoardId => "the image carries no board ID",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Empty {}

/// Weird rust macro magic
macro_rules! read_command {
    ($(#[$doc:meta])* $name:ident, $id:expr, $response:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy)]
        pub struct $name {
            /// SMP group the aurora commands are registered under
            pub group: u16,
            payload: Empty,
        }

        impl $name {
            /// The command in the given group (normally [`GROUP_ID`])
            pub fn new(group: u16) -> Self {
                Self { group, payload: Empty {} }
            }
        }

        impl McuMgrCommand for $name {
            type Payload = Empty;
            type Response = $response;
            fn is_write_operation(&self) -> bool {
                false
            }
            fn group_id(&self) -> u16 {
                self.group
            }
            fn command_id(&self) -> u8 {
                $id
            }
            fn data(&self) -> &Empty {
                &self.payload
            }
        }
    };
}

read_command!(
    /// `state` (ro)
    StateCmd,
    id::STATE,
    State
);
read_command!(
    /// `sensors` (ro)
    SensorsCmd,
    id::SENSORS,
    Sensors
);

/// Any command with an untyped payload and response:
/// for debugging and for commands this crate doesn't know yet
#[derive(Debug, Clone)]
pub struct RawCmd {
    /// false: read only
    pub write: bool,
    /// SMP group
    pub group: u16,
    /// Command ID
    pub id: u8,
    /// Request payload. An empty map for commands without arguments
    pub payload: ciborium::Value,
}

impl McuMgrCommand for RawCmd {
    type Payload = ciborium::Value;
    type Response = ciborium::Value;
    fn is_write_operation(&self) -> bool {
        self.write
    }
    fn group_id(&self) -> u16 {
        self.group
    }
    fn command_id(&self) -> u8 {
        self.id
    }
    fn data(&self) -> &ciborium::Value {
        &self.payload
    }
}

/// State machine states (`enum sm_state`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FlightState {
    /// Idle and unarmed
    Idle,
    /// Armed, waiting for liftoff
    Armed,
    /// Boost phase
    Boost,
    /// Motor burnout. TODO: rename to Coast
    Burnout,
    /// Apogee detected
    Apogee,
    /// Main descent
    Main,
    /// Recovery devices deployed or due
    Redundant,
    /// Landed
    Landed,
    /// State machine error
    Error,
}

impl FlightState {
    /// Maps `state_id`
    pub fn from_id(id: u32) -> Option<Self> {
        Some(match id {
            0 => Self::Idle,
            1 => Self::Armed,
            2 => Self::Boost,
            3 => Self::Burnout,
            4 => Self::Apogee,
            5 => Self::Main,
            6 => Self::Redundant,
            7 => Self::Landed,
            8 => Self::Error,
            _ => return None,
        })
    }
}

/// Boot status of the running firmware (`image` in `state`)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageStatus {
    /// Confirmed: the vehicle may arm
    Confirmed,
    /// Trial boot after an update, not yet confirmed
    Unconfirmed,
    /// An image is marked for test; it is swapped in at the next reset
    Pending,
    /// The boot trailer could not be read
    Unknown,
    /// A value this version of aurora-link doesn't know
    #[serde(other)]
    Other,
}

/// Response of `state`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// State name, as the firmware spells it (e.g. "IDLE")
    pub state: String,
    /// Numeric state (`enum sm_state`)
    pub state_id: u32,
    /// State machine backend (`enum sm_type`); 0 is the simple backend
    #[serde(rename = "type")]
    pub sm_type: u32,
    /// Between liftoff and landing
    pub in_flight: bool,
    /// Whether the flight lock lets SMP writes through right now
    pub writable: bool,
    /// Boot status of the running image; only on boards with MCUboot
    #[serde(default)]
    pub image: Option<ImageStatus>,
}

impl State {
    /// The state as an enum, if this version knows it
    pub fn flight_state(&self) -> Option<FlightState> {
        FlightState::from_id(self.state_id)
    }

    /// Name of the state machine backend
    pub fn backend_name(&self) -> &'static str {
        match self.sm_type {
            0 => "simple",
            _ => "unknown",
        }
    }
}

/// Response of `sensors`. A source that isn't built in, or hasn't delivered
/// a sample yet, is `None`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sensors {
    /// Device uptime when the response was built, ms
    pub uptime_ms: i64,
    /// Latest IMU sample
    #[serde(default)]
    pub imu: Option<Imu>,
    /// Latest barometer sample
    #[serde(default)]
    pub baro: Option<Baro>,
    /// Latest state machine inputs
    #[serde(default)]
    pub flight: Option<Flight>,
    /// Latest battery sample
    #[serde(default)]
    pub vbat: Option<Vbat>,
}

/// Deserializes a list of exactly three items.
///
/// Rust arrays decode as CBOR tuples, and ciborium leaves the break byte of
/// an indefinite-length list (which zcbor sends) unread after a tuple.
/// A `Vec` reads it.
fn three<'de, D, T>(d: D) -> Result<[T; 3], D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    let v: Vec<T> = Vec::deserialize(d)?;
    let n = v.len();
    v.try_into()
        .map_err(|_| serde::de::Error::invalid_length(n, &"a list of 3 values"))
}

fn milli(v: i64) -> f64 {
    v as f64 / 1000.0
}

fn milli3(v: [i64; 3]) -> [f64; 3] {
    v.map(milli)
}

fn milli_opt(v: Option<i64>) -> Option<f64> {
    v.map(milli)
}

/// IMU sample, sensor frame
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Imu {
    /// Age of the sample, ms
    pub age_ms: i64,
    /// Acceleration x, y, z in mm/s^2
    #[serde(deserialize_with = "three")]
    pub accel: [i64; 3],
    /// Angular rate x, y, z in mrad/s
    #[serde(deserialize_with = "three")]
    pub gyro: [i64; 3],
}

impl Imu {
    /// Acceleration in m/s^2
    pub fn accel_mps2(&self) -> [f64; 3] {
        milli3(self.accel)
    }
    /// Angular rate in rad/s
    pub fn gyro_radps(&self) -> [f64; 3] {
        milli3(self.gyro)
    }
}

/// Barometer sample
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Baro {
    /// Age of the sample, ms
    pub age_ms: i64,
    /// Pressure in Pa (thousandths of Zephyr's kPa)
    pub pressure: i64,
    /// Temperature in m°C (milli, not meter. Dumbass)
    pub temperature: i64,
}

impl Baro {
    /// Pressure in Pa
    ///
    /// Zephyr's `SENSOR_CHAN_PRESS` is in kPa, sent in thousandths: the wire
    /// value is Pa
    pub fn pressure_pa(&self) -> f64 {
        self.pressure as f64
    }
    /// Temperature in °C
    pub fn temperature_c(&self) -> f64 {
        milli(self.temperature)
    }
}

/// State machine inputs. A value that wasn't a finite number is `None`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flight {
    /// Age of the inputs, ms
    pub age_ms: i64,
    /// Altitude above the pad, mm
    pub altitude: Option<i64>,
    /// Vertical speed, mm/s
    pub velocity: Option<i64>,
    /// Acceleration magnitude, mm/s^2
    pub acceleration: Option<i64>,
    /// Vertical acceleration without gravity, mm/s^2
    pub accel_vert: Option<i64>,
    /// Orientation in m°, as the firmware defines it (two tilt angles and a
    /// roll angle, not a compass heading)
    #[serde(deserialize_with = "three")]
    pub orientation: [Option<i64>; 3],
    /// Attitude calibration done
    pub calibrated: bool,
}

impl Flight {
    /// Altitude above the pad, m
    pub fn altitude_m(&self) -> Option<f64> {
        milli_opt(self.altitude)
    }
    /// Vertical speed, m/s
    pub fn velocity_mps(&self) -> Option<f64> {
        milli_opt(self.velocity)
    }
    /// Acceleration magnitude, m/s^2
    pub fn acceleration_mps2(&self) -> Option<f64> {
        milli_opt(self.acceleration)
    }
    /// Vertical acceleration without gravity, m/s^2
    pub fn accel_vert_mps2(&self) -> Option<f64> {
        milli_opt(self.accel_vert)
    }
    /// Orientation in degrees
    pub fn orientation_deg(&self) -> [Option<f64>; 3] {
        self.orientation.map(milli_opt)
    }
}

/// Battery sample
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vbat {
    /// Age of the sample, ms
    pub age_ms: i64,
    /// Battery voltage, mV
    pub voltage: i64,
}

impl Vbat {
    /// Battery voltage, V
    pub fn voltage_v(&self) -> f64 {
        milli(self.voltage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ciborium::cbor;

    fn encode<T: Serialize>(v: &T) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(v, &mut out).unwrap();
        out
    }

    #[test]
    fn empty_request_is_an_empty_map() {
        assert_eq!(encode(&Empty {}), vec![0xa0]);
    }

    #[test]
    fn decodes_state_without_image() {
        let raw = cbor!({
            "state" => "IDLE", "state_id" => 0, "type" => 0,
            "in_flight" => false, "writable" => true
        })
        .unwrap();
        let s: State = ciborium::from_reader(&encode(&raw)[..]).unwrap();
        assert_eq!(s.flight_state(), Some(FlightState::Idle));
        assert_eq!(s.image, None);
        assert!(s.writable);
    }

    #[test]
    fn decodes_doc_example_sensors() {
        // The example from doc/lib/mgmt.md
        let raw = cbor!({
            "uptime_ms" => 81234,
            "imu" => {"age_ms" => 4, "accel" => [120, -40, 9806], "gyro" => [1, -2, 0]},
            "baro" => {"age_ms" => 7, "pressure" => 101325, "temperature" => 23450},
            "flight" => {
                "age_ms" => 7,
                "altitude" => 412,
                "velocity" => -20,
                "acceleration" => 9810,
                "accel_vert" => 30,
                "orientation" => [89120, 1200, -300],
                "calibrated" => true
            },
            "vbat" => {"age_ms" => 210, "voltage" => 7920}
        })
        .unwrap();
        let s: Sensors = ciborium::from_reader(&encode(&raw)[..]).unwrap();
        assert_eq!(s.baro.as_ref().unwrap().pressure_pa(), 101325.0);
        assert_eq!(s.imu.as_ref().unwrap().accel_mps2()[2], 9.806);
        assert_eq!(s.flight.as_ref().unwrap().altitude_m(), Some(0.412));
        assert_eq!(s.vbat.as_ref().unwrap().voltage_v(), 7.92);
    }

    #[test]
    fn missing_sources_and_null_values() {
        let raw = cbor!({
            "uptime_ms" => 5,
            "flight" => {
                "age_ms" => 1,
                "altitude" => null,
                "velocity" => 0,
                "acceleration" => 0,
                "accel_vert" => 0,
                "orientation" => [null, 0, 0],
                "calibrated" => false
            }
        })
        .unwrap();
        let s: Sensors = ciborium::from_reader(&encode(&raw)[..]).unwrap();
        assert!(s.imu.is_none() && s.baro.is_none() && s.vbat.is_none());
        let f = s.flight.unwrap();
        assert_eq!(f.altitude_m(), None);
        assert_eq!(f.orientation_deg()[0], None);
    }

    /// zcbor (without ZCBOR_CANONICAL) sends indefinite-length maps and
    /// lists, each closed by a break byte (0xff)
    #[test]
    fn decodes_indefinite_length_lists() {
        let mut b = vec![0xbf];
        b.push(0x66);
        b.extend_from_slice(b"age_ms");
        b.push(0x03);
        b.push(0x65);
        b.extend_from_slice(b"accel");
        b.extend_from_slice(&[0x9f, 0x01, 0x02, 0x03, 0xff]);
        b.push(0x64);
        b.extend_from_slice(b"gyro");
        b.extend_from_slice(&[0x9f, 0x04, 0x05, 0x06, 0xff]);
        b.push(0xff);
        let imu: Imu = ciborium::from_reader(&b[..]).unwrap();
        assert_eq!(imu.accel, [1, 2, 3]);
        assert_eq!(imu.gyro, [4, 5, 6]);
    }
}
