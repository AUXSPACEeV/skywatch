//! The requests of MCUmgr's file group (fs_mgmt) that a download needs.
//!
//! The aurora firmware lets them read only files directly inside one of the
//! directories it exposes, and refuses everything else with `EACCESSDENIED`.

use std::time::Duration;

use mcumgr_toolkit::client::MCUmgrClientError;
use mcumgr_toolkit::commands::fs::{
    FileChecksum, FileChecksumData, FileClose, FileDownload, FileStatus,
};

use crate::{Link, LinkError};

/// The slowest rate at which a board is expected to compute a CRC32 over a
/// file. micrometer@2 manages about 1 MiB/s from its SD card; the margin is
/// for slower cards.
const CRC_MIN_BYTES_PER_SEC: u64 = 256 * 1024;

impl Link {
    /// Size of a file on the board, in bytes.
    pub(super) fn file_size(&self, path: &str) -> Result<u64, LinkError> {
        Ok(self.run(&FileStatus { name: path })?.len)
    }

    /// The bytes of `path` from `offset` on: as many as fit into one
    /// response (about 1.4 KiB), or none at the end of the file.
    pub(super) fn read_chunk(&self, path: &str, offset: u64) -> Result<Vec<u8>, LinkError> {
        let chunk = self.run(&FileDownload {
            name: path,
            off: offset,
        })?;
        if chunk.off != offset {
            return Err(LinkError::Smp(MCUmgrClientError::UnexpectedOffset));
        }
        Ok(chunk.data)
    }

    /// CRC32 (IEEE 802.3, as zlib computes it) of `len` bytes of `path`
    /// from `offset` on.
    ///
    /// The board reads the whole range from its card before it answers, so
    /// the timeout is stretched to fit. An empty range is 0 without asking:
    /// the board refuses to checksum nothing.
    pub(super) fn file_crc32(&self, path: &str, offset: u64, len: u64) -> Result<u32, LinkError> {
        if len == 0 {
            return Ok(0);
        }

        let request = FileChecksum {
            name: path,
            r#type: Some("crc32"),
            off: offset,
            len: Some(len),
        };
        let reading_time = Duration::from_secs(len.div_ceil(CRC_MIN_BYTES_PER_SEC));
        let response = self.with_timeout(self.timeout + reading_time, || self.run(&request))?;

        if response.len != len {
            // The file on the board is shorter than the range
            return Err(LinkError::Smp(MCUmgrClientError::SizeMismatch));
        }
        match response.output {
            FileChecksumData::Checksum(crc) => Ok(crc),
            // A hash, not a number: not the CRC32 that was asked for
            FileChecksumData::Hash(_) => Err(LinkError::unexpected_response()),
        }
    }

    /// Closes the file the board keeps open between download chunks.
    /// Without it, the board closes it by itself after a few seconds.
    pub(super) fn close_file(&self) -> Result<(), LinkError> {
        self.run(&FileClose).map(|_| ())
    }
}
