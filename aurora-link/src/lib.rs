//! Link to AURORA over SMP (MCUmgr).
//!
//! [`aurora`] holds the commands and responses of the flight computer's own
//! SMP group

pub mod aurora;

pub use aurora::{AuroraErr, FlightState, ImageStatus, Sensors, State};
pub use ciborium;
pub use mcumgr_toolkit;
