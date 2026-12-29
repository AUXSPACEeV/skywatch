//! `state` (command 0): flight state, flight lock and image status.

use serde::{Deserialize, Serialize};

use super::id;

read_command!(
    /// `state` (ro).
    StateCmd,
    id::STATE,
    State
);

/// State machine states (`enum sm_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FlightState {
    /// Idle and unarmed.
    Idle,
    /// Armed, waiting for liftoff.
    Armed,
    /// Boost phase: the motor is burning.
    Boost,
    /// Motor burnout: coasting up to apogee.
    // TODO: rename to Coast
    Burnout,
    /// Apogee detected.
    Apogee,
    /// Main descent.
    Main,
    /// Recovery devices deployed or due.
    Redundant,
    Landed,
    /// State machine error.
    Error,
}

impl FlightState {
    /// Maps `state_id`.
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

/// Boot status of the running firmware (`image` in `state`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageStatus {
    /// Confirmed: the vehicle may arm.
    Confirmed,
    /// Trial boot after an update, not yet confirmed.
    Unconfirmed,
    /// An image is marked for test; it is swapped in at the next reset.
    Pending,
    /// The boot trailer could not be read.
    Unknown,
    /// A value this version of aurora-link doesn't know.
    #[serde(other)]
    Other,
}

/// Response of `state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// State name, as the firmware spells it (e.g. "IDLE").
    pub state: String,
    /// Numeric state (`enum sm_state`).
    pub state_id: u32,
    /// State machine backend (`enum sm_type`); 0 is the simple backend.
    #[serde(rename = "type")]
    pub sm_type: u32,
    /// Between liftoff and landing.
    pub in_flight: bool,
    /// Whether the flight lock lets SMP writes through right now.
    pub writable: bool,
    /// Boot status of the running image; only on boards with MCUboot.
    #[serde(default)]
    pub image: Option<ImageStatus>,
}

impl State {
    /// The state as an enum, if this version knows it.
    pub fn flight_state(&self) -> Option<FlightState> {
        FlightState::from_id(self.state_id)
    }

    /// Name of the state machine backend.
    pub fn backend_name(&self) -> &'static str {
        match self.sm_type {
            0 => "simple",
            _ => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aurora::test_util::roundtrip;
    use ciborium::cbor;

    #[test]
    fn decodes_state_without_image() {
        let raw = cbor!({
            "state" => "IDLE", "state_id" => 0, "type" => 0,
            "in_flight" => false, "writable" => true
        })
        .unwrap();
        let s: State = roundtrip(&raw);
        assert_eq!(s.flight_state(), Some(FlightState::Idle));
        assert_eq!(s.image, None);
        assert!(s.writable);
    }
}
