//! `sensors` (command 3): the latest sample of every source.
//!
//! Values are integers in thousandths of the SI unit (mm/s^2, mrad/s, m°C);
//! the `*_m`, `*_mps2`, ... methods convert them.

use serde::{Deserialize, Serialize};

use super::id;

read_command!(
    /// `sensors` (ro)
    SensorsCmd,
    id::SENSORS,
    Sensors
);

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
    use crate::aurora::test_util::{decode, roundtrip};
    use ciborium::cbor;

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
        let s: Sensors = roundtrip(&raw);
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
        let s: Sensors = roundtrip(&raw);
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
        let imu: Imu = decode(&b);
        assert_eq!(imu.accel, [1, 2, 3]);
        assert_eq!(imu.gyro, [4, 5, 6]);
    }
}
