//! `thresholds` (command 1) and `threshold_info` (command 2): the flight
//! thresholds of the state machine.
//!
//! Unlike the sensor values, thresholds are plain integers in the unit that
//! `threshold_info` names for each of them (m, m/s^2, ms, deg, samples).
//!
//! A write goes like this:
//! 1. [`ThresholdInfo::check`] the changes against the names and limits,
//!    so a typo is caught before anything is sent.
//! 2. [`ThresholdsWrite::predict`] shows what the running set will be.
//! 3. Send the [`ThresholdsWrite`]. The firmware checks everything again
//!    and applies all of it or nothing.

use std::collections::BTreeMap;

use mcumgr_toolkit::commands::McuMgrCommand;
use serde::{Deserialize, Serialize};

use super::id;

/// Threshold values by name, as the firmware spells the names (`T_AB`, ...)
pub type ThresholdValues = BTreeMap<String, i32>;

read_command!(
    /// `threshold_info` (ro): names, units, limits and factory defaults
    ThresholdInfoCmd,
    id::THRESHOLD_INFO,
    ThresholdInfo
);

read_command!(
    /// `thresholds` (ro): the set the state machine runs with
    ThresholdsCmd,
    id::THRESHOLDS,
    Thresholds
);

// ---------------------------------------------------------------------------
// threshold_info
// ---------------------------------------------------------------------------

/// One threshold, as `threshold_info` describes it
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThresholdField {
    /// Name, e.g. `T_M`
    pub name: String,
    /// Unit of the value, e.g. `m`
    pub unit: String,
    /// One-line description
    pub desc: String,
    /// Lowest accepted value
    pub min: i32,
    /// Highest accepted value
    pub max: i32,
    /// Factory (Kconfig) default
    pub default: i32,
}

impl ThresholdField {
    /// Whether the firmware accepts `value` for this field
    pub fn accepts(&self, value: i32) -> bool {
        (self.min..=self.max).contains(&value)
    }
}

/// Response of `threshold_info`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThresholdInfo {
    /// Every threshold, in the firmware's order
    pub fields: Vec<ThresholdField>,
}

/// A change that the firmware would reject
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThresholdError {
    /// No threshold has this name
    #[error("there is no threshold called {0}")]
    Unknown(String),
    /// The value is outside the field's limits
    #[error("{name} = {value} is outside {min}..{max} {unit}")]
    OutOfRange {
        /// Field name
        name: String,
        /// Requested value
        value: i32,
        /// Lowest accepted value
        min: i32,
        /// Highest accepted value
        max: i32,
        /// Unit of the field
        unit: String,
    },
}

impl ThresholdInfo {
    /// The field called `name`. Case is ignored, as in the firmware
    pub fn field(&self, name: &str) -> Option<&ThresholdField> {
        self.fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// The factory defaults of every field
    pub fn defaults(&self) -> ThresholdValues {
        self.fields
            .iter()
            .map(|f| (f.name.clone(), f.default))
            .collect()
    }

    /// Checks changes the way the firmware will: every name must exist and
    /// every value must be within its limits.
    ///
    /// Returns the changes under the firmware's spelling of the names. When
    /// a name is given twice, the last value wins, as in the firmware.
    pub fn check<'a>(
        &self,
        changes: impl IntoIterator<Item = (&'a str, i32)>,
    ) -> Result<ThresholdValues, ThresholdError> {
        let mut checked = ThresholdValues::new();
        for (name, value) in changes {
            let field = self
                .field(name)
                .ok_or_else(|| ThresholdError::Unknown(name.to_owned()))?;
            if !field.accepts(value) {
                return Err(ThresholdError::OutOfRange {
                    name: field.name.clone(),
                    value,
                    min: field.min,
                    max: field.max,
                    unit: field.unit.clone(),
                });
            }
            checked.insert(field.name.clone(), value);
        }
        Ok(checked)
    }
}

// ---------------------------------------------------------------------------
// thresholds (read)
// ---------------------------------------------------------------------------

/// Response of a `thresholds` read
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thresholds {
    /// The running set
    pub values: ThresholdValues,
}

// ---------------------------------------------------------------------------
// thresholds (write)
// ---------------------------------------------------------------------------

/// Request of a `thresholds` write
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThresholdsWrite {
    /// The thresholds to change. The others keep their value
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: ThresholdValues,
    /// Start from the factory defaults instead of the running set, then
    /// apply `values` on top
    #[serde(skip_serializing_if = "is_false")]
    pub defaults: bool,
    /// Store the result in flash, so it survives a reboot. Without it, the
    /// change lasts until the next reboot
    pub save: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl ThresholdsWrite {
    /// Changes the given thresholds and saves the result
    pub fn change(values: ThresholdValues) -> Self {
        Self {
            values,
            defaults: false,
            save: true,
        }
    }

    /// Goes back to the factory defaults and saves them
    pub fn factory_defaults() -> Self {
        Self {
            values: ThresholdValues::new(),
            defaults: true,
            save: true,
        }
    }

    /// Whether to store the result in flash
    pub fn with_save(mut self, save: bool) -> Self {
        self.save = save;
        self
    }

    /// The set the firmware will run with after this write, given the
    /// running set and the factory defaults
    pub fn predict(&self, running: &ThresholdValues, info: &ThresholdInfo) -> ThresholdValues {
        let mut result = if self.defaults {
            info.defaults()
        } else {
            running.clone()
        };
        result.extend(self.values.clone());
        result
    }
}

/// Response of a `thresholds` write
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThresholdsWritten {
    /// The running set after the write
    pub values: ThresholdValues,
    /// Whether it was stored in flash. `false` if the request said not to,
    /// or the board has no threshold store
    pub saved: bool,
}

/// `thresholds` (wo): applies a [`ThresholdsWrite`]
#[derive(Debug, Clone)]
pub struct ThresholdsWriteCmd {
    /// SMP group the aurora commands are registered under
    pub group: u16,
    /// What to write
    pub request: ThresholdsWrite,
}

impl ThresholdsWriteCmd {
    /// The command in the given group (normally
    /// [`GROUP_ID`](crate::aurora::GROUP_ID))
    pub fn new(group: u16, request: ThresholdsWrite) -> Self {
        Self { group, request }
    }
}

impl McuMgrCommand for ThresholdsWriteCmd {
    type Payload = ThresholdsWrite;
    type Response = ThresholdsWritten;
    fn is_write_operation(&self) -> bool {
        true
    }
    fn group_id(&self) -> u16 {
        self.group
    }
    fn command_id(&self) -> u8 {
        id::THRESHOLDS
    }
    fn data(&self) -> &ThresholdsWrite {
        &self.request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aurora::test_util::{decode, encode, roundtrip};
    use ciborium::{Value, cbor};

    fn field(name: &str, min: i32, max: i32, default: i32) -> ThresholdField {
        ThresholdField {
            name: name.into(),
            unit: "m".into(),
            desc: String::new(),
            min,
            max,
            default,
        }
    }

    fn info() -> ThresholdInfo {
        ThresholdInfo {
            fields: vec![field("T_H", 0, 100000, 10), field("T_M", 0, 100000, 200)],
        }
    }

    fn values(pairs: &[(&str, i32)]) -> ThresholdValues {
        pairs.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    // --- decoding ----------------------------------------------------------

    #[test]
    fn decodes_threshold_info() {
        let raw = cbor!({
            "fields" => [{
                "name" => "T_M", "unit" => "m", "desc" => "APOGEE->MAIN descent height",
                "min" => 0, "max" => 100000, "default" => 25
            }]
        })
        .unwrap();
        let info: ThresholdInfo = roundtrip(&raw);
        assert_eq!(info.fields.len(), 1);
        assert_eq!(info.fields[0].default, 25);
    }

    /// A short CBOR text string (under 24 bytes)
    fn text(s: &str) -> Vec<u8> {
        [vec![0x60 + s.len() as u8], s.as_bytes().to_vec()].concat()
    }

    /// zcbor sends indefinite-length lists and maps (0x9f / 0xbf ... 0xff)
    #[test]
    fn decodes_indefinite_length_threshold_info() {
        const MAP: u8 = 0xbf;
        const LIST: u8 = 0x9f;
        const BREAK: u8 = 0xff;

        let field = [
            ("name", text("T_M")),
            ("unit", text("m")),
            ("desc", text("d")),
            ("min", vec![0x00]),
            ("max", vec![0x18, 100]), // 0x18: one byte follows
            ("default", vec![0x05]),
        ];
        let mut b = vec![MAP];
        b.extend(text("fields"));
        b.extend([LIST, MAP]);
        for (key, value) in field {
            b.extend(text(key));
            b.extend(value);
        }
        b.extend([BREAK, BREAK, BREAK]);

        let info: ThresholdInfo = decode(&b);
        assert_eq!(info.fields[0].name, "T_M");
        assert_eq!((info.fields[0].min, info.fields[0].max), (0, 100));
        assert_eq!(info.fields[0].default, 5);
    }

    #[test]
    fn decodes_write_response() {
        let raw = cbor!({"values" => {"T_H" => 10, "T_M" => 25}, "saved" => false}).unwrap();
        let w: ThresholdsWritten = roundtrip(&raw);
        assert_eq!(w.values, values(&[("T_H", 10), ("T_M", 25)]));
        assert!(!w.saved);
    }

    // --- encoding ----------------------------------------------------------

    #[test]
    fn change_request_leaves_out_defaults() {
        let req = ThresholdsWrite::change(values(&[("T_M", 25)])).with_save(false);
        let sent: Value = decode(&encode(&req));
        assert_eq!(
            sent,
            cbor!({"values" => {"T_M" => 25}, "save" => false}).unwrap()
        );
    }

    #[test]
    fn defaults_request_leaves_out_values() {
        let sent: Value = decode(&encode(&ThresholdsWrite::factory_defaults()));
        assert_eq!(sent, cbor!({"defaults" => true, "save" => true}).unwrap());
    }

    // --- checking and predicting ---------------------------------------------

    #[test]
    fn check_uses_the_firmware_spelling() {
        let checked = info().check([("t_m", 25)]).unwrap();
        assert_eq!(checked, values(&[("T_M", 25)]));
    }

    #[test]
    fn check_rejects_unknown_names() {
        assert_eq!(
            info().check([("T_X", 1)]),
            Err(ThresholdError::Unknown("T_X".into()))
        );
    }

    #[test]
    fn check_rejects_values_out_of_range() {
        let err = info().check([("T_M", -1)]).unwrap_err();
        assert!(matches!(err, ThresholdError::OutOfRange { value: -1, .. }));
        assert_eq!(err.to_string(), "T_M = -1 is outside 0..100000 m");
    }

    #[test]
    fn predict_overlays_the_running_set() {
        let running = values(&[("T_H", 30), ("T_M", 100)]);
        let req = ThresholdsWrite::change(values(&[("T_M", 25)]));
        assert_eq!(
            req.predict(&running, &info()),
            values(&[("T_H", 30), ("T_M", 25)])
        );
    }

    #[test]
    fn predict_defaults_start_from_the_factory_set() {
        let running = values(&[("T_H", 30), ("T_M", 100)]);
        let mut req = ThresholdsWrite::factory_defaults();
        req.values = values(&[("T_H", 50)]);
        assert_eq!(
            req.predict(&running, &info()),
            values(&[("T_H", 50), ("T_M", 200)])
        );
    }
}
