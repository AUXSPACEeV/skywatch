//! Error codes of MCUmgr's file group.

/// SMP group of MCUmgr's file management (fs_mgmt)
pub const FS_GROUP: u16 = 8;

/// Group-specific error codes of the file group (`enum fs_mgmt_err_code_t`),
/// sent as `err: {group: 8, rc}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsErr {
    /// Unspecified file system error
    Unknown,
    /// The file name is not valid
    InvalidName,
    /// The file does not exist
    NotFound,
    /// The path is a directory
    IsDirectory,
    /// Opening the file failed
    OpenFailed,
    /// Seeking in the file failed
    SeekFailed,
    /// Reading the file failed
    ReadFailed,
    /// Truncating the file failed
    TruncateFailed,
    /// Deleting the file failed
    DeleteFailed,
    /// Writing the file failed
    WriteFailed,
    /// The offset is not valid for this request
    OffsetNotValid,
    /// The offset lies beyond the end of the file
    OffsetBeyondEnd,
    /// The board doesn't support this checksum type
    ChecksumNotSupported,
    /// The file system is not mounted
    NotMounted,
    /// The file system is read-only
    ReadOnly,
    /// The file is empty
    FileEmpty,
    /// Closing the file failed
    CloseFailed,
}

impl FsErr {
    /// Maps an `err.rc` of the file group
    pub fn from_rc(rc: i32) -> Option<Self> {
        Some(match rc {
            1 => Self::Unknown,
            2 => Self::InvalidName,
            3 => Self::NotFound,
            4 => Self::IsDirectory,
            5 => Self::OpenFailed,
            6 => Self::SeekFailed,
            7 => Self::ReadFailed,
            8 => Self::TruncateFailed,
            9 => Self::DeleteFailed,
            10 => Self::WriteFailed,
            11 => Self::OffsetNotValid,
            12 => Self::OffsetBeyondEnd,
            13 => Self::ChecksumNotSupported,
            14 => Self::NotMounted,
            15 => Self::ReadOnly,
            16 => Self::FileEmpty,
            17 => Self::CloseFailed,
            _ => return None,
        })
    }

    /// What the error means, in words
    pub fn describe(self) -> &'static str {
        match self {
            Self::Unknown => "file system error",
            Self::InvalidName => "not a valid file name",
            Self::NotFound => "no such file",
            Self::IsDirectory => "this is a directory, not a file",
            Self::OpenFailed => "the file could not be opened",
            Self::SeekFailed => "seeking in the file failed",
            Self::ReadFailed => "reading the file failed",
            Self::TruncateFailed => "truncating the file failed",
            Self::DeleteFailed => "deleting the file failed",
            Self::WriteFailed => "writing the file failed",
            Self::OffsetNotValid => "offset not valid",
            Self::OffsetBeyondEnd => "offset beyond the end of the file",
            Self::ChecksumNotSupported => "the board can't compute this checksum",
            Self::NotMounted => "the SD card is not mounted (no card inserted?)",
            Self::ReadOnly => "the file system is read-only",
            Self::FileEmpty => "the file is empty",
            Self::CloseFailed => "closing the file failed",
        }
    }
}
