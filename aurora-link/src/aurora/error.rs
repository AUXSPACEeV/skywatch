//! Error codes of the aurora group.

/// Group-specific error codes (`enum aurora_mgmt_err`), sent as
/// `err: {group: 64, rc}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuroraErr {
    /// Unspecified error.
    Unknown,
    /// No threshold with this name.
    FieldUnknown,
    /// Value outside the field's limits.
    FieldRange,
    /// Applied, but saving to flash failed.
    StoreFailed,
    /// Image test: the image is for another board.
    ImageWrongBoard,
    /// Image test: the image carries no board ID.
    ImageNoBoardId,
}

impl AuroraErr {
    /// Maps an `err.rc` of the aurora group.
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

    /// What the error means, in words.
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
